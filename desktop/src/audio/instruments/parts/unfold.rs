// SPDX-License-Identifier: GPL-3.0-or-later
//! The same within a project: the track's instrument becomes a patch, and all
//! that moved its settings moves those of the modules.
use super::canvas::{convert, Heir};
use crate::{
    audio::{
        automation::{self as auto, Curve, Owner, Param, Point, Shape},
        instruments::{room, Kind},
        modulation::{self, Home, Route},
    },
    session::{
        control::{Book, Goal},
        Instrument, Session,
    },
};
use anyhow::{ensure, Context, Result};

/// What is not the same afterwards.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Unfolded {
    /// The patch has fewer voices.
    pub fewer: bool,
    /// Curves and routes to settings that a patch does not have.
    pub left: usize,
    /// Modulators that went by single notes, and now move all of them alike.
    pub together: usize,
}

/// Straight pieces for one way between two points whose places do not lie on a
/// line for the module.
const PIECES: u64 = 16;

fn heir<'a>(heirs: &'a [Heir], p: &Param) -> Option<&'a Heir> {
    match p {
        Param::Patch { kind, id } if *kind == Kind::Parts => heirs.iter().find(|h| h.id == *id),
        _ => None,
    }
}
fn address(h: &Heir) -> Param {
    Param::Node {
        node: h.node,
        kind: h.kind,
        param: h.param,
    }
}
fn own(p: &Param) -> bool {
    matches!(p, Param::Patch { kind, .. } if *kind == Kind::Parts)
}
impl Heir {
    /// Halfway for one is halfway for the other.
    fn even(&self) -> bool {
        let (low, all) = (self.norm(0.), self.share());
        (1..8).all(|i| {
            let x = i as f32 / 8.;
            (self.norm(x) - low - all * x).abs() < 1e-3
        })
    }
    fn points(&self, from: &[Point]) -> Vec<Point> {
        let to = |p: &Point| Point::new(p.at, self.norm(p.value), p.shape);
        if self.even() {
            return from.iter().map(to).collect();
        }
        let mut out = vec![];
        for (i, p) in from.iter().enumerate() {
            out.push(to(p));
            let Some(next) = from.get(i + 1) else { break };
            if p.shape == Shape::Hold || p.value == next.value {
                continue;
            }
            out.last_mut().unwrap().shape = Shape::Linear;
            let long = next.at - p.at;
            for at in (1..PIECES).map(|k| p.at + long * k / PIECES) {
                if out.last().is_some_and(|l| l.at < at) {
                    let here = auto::value(from, at).unwrap_or(p.value);
                    out.push(Point::new(at, self.norm(here), Shape::Linear));
                }
            }
        }
        out
    }
    fn curve(&self, c: &mut Curve) {
        c.points = self.points(&c.points);
        c.param = address(self);
    }
}

/// A patch has a stack of its own, whose voices are no louder together than
/// one, and which no modulator tells apart.
pub const STACKED: &str = "A patch has no such voice stack. Set Stacked voices to 1 first";

/// Put a patch that sounds the same in the place of the track's synth of
/// parts. The settings of the instrument stay with the notes and are heard
/// again once the patch is off.
pub fn unfold(s: &mut Session, track: usize) -> Result<Unfolded> {
    let l = &s.tracks.get(track).context("Select a track first")?.lane;
    let played = l
        .sequence
        .as_ref()
        .filter(|q| q.instrument == Instrument::Patch);
    let patch = played.and_then(|q| q.patch.as_ref());
    let patch = patch.context("This track has no instrument of the collection")?;
    ensure!(
        l.modular.nodes.is_empty(),
        "This track has a patch already. Delete its modules first"
    );
    ensure!(room(patch).1 == 1, STACKED);
    let owner = Owner::Track(track);
    let clips = l.clips.iter().chain(l.slots.iter().flatten().flatten());
    let curves = l.curves.iter().chain(clips.flat_map(|c| &c.curves));
    let routes = l.modulation.list.iter().flat_map(|m| &m.routes);
    let all = curves.map(|c| &c.param).chain(routes.map(|r| &r.to));
    let moved: Vec<&str> = all
        .filter_map(|p| match p {
            Param::Patch { kind, id } if *kind == Kind::Parts => Some(id.as_str()),
            _ => None,
        })
        .collect();
    let made = convert(patch, |id| moved.contains(&id))?;
    let mut out = Unfolded {
        fewer: made.fewer,
        ..Default::default()
    };
    let mut next = made.patch;
    next.remotes = pages(&patch.remotes, &made.heirs);
    s.tracks[track].lane.modular = next;

    // What can be moved is known now that the modules are there.
    let fits = |s: &Session, h: &Heir, how: fn(&Session, Owner, &Param) -> Option<&'static str>| {
        how(s, owner, &address(h)).is_none()
    };
    let curved: Vec<Heir> = made
        .heirs
        .iter()
        .filter(|h| fits(s, h, auto::fixed))
        .cloned()
        .collect();
    let routed: Vec<Heir> = made
        .heirs
        .iter()
        .filter(|h| fits(s, h, modulation::refusal))
        .cloned()
        .collect();
    let l = &mut s.tracks[track].lane;
    let clips = l
        .clips
        .iter_mut()
        .chain(l.slots.iter_mut().flatten().flatten());
    let curves = l.curves.iter_mut().chain(clips.flat_map(|c| &mut c.curves));
    for c in curves.filter(|c| own(&c.param)) {
        match heir(&curved, &c.param) {
            Some(h) => h.curve(c),
            None => out.left += !c.points.is_empty() as usize,
        }
    }
    // The amount of a route may have a curve of its own.
    let mut amounts: Vec<(u16, u16, f32)> = vec![];
    let turn = |r: &mut Route, h: &Heir| {
        r.to = address(h);
        r.amount = (r.amount * h.share()).clamp(-1., 1.);
    };
    for m in &mut l.modulation.list {
        if m.home == Home::Instrument {
            m.home = Home::Patch;
        }
        let single = m.hears_notes();
        let mut any = false;
        for r in m
            .routes
            .iter_mut()
            .filter(|r| own(&r.to) || matches!(r.to, Param::Voice(_)))
        {
            match heir(&routed, &r.to) {
                Some(h) => {
                    turn(r, h);
                    any = true;
                    amounts.push((m.id, r.id, h.share()));
                }
                None => out.left += 1,
            }
        }
        out.together += (single && any) as usize;
    }
    let clips = l
        .clips
        .iter_mut()
        .chain(l.slots.iter_mut().flatten().flatten());
    for c in l.curves.iter_mut().chain(clips.flat_map(|c| &mut c.curves)) {
        let Param::Route { modulator, route } = c.param else {
            continue;
        };
        let by = amounts.iter().find(|a| (a.0, a.1) == (modulator, route));
        for p in by.map(|_| &mut c.points).into_iter().flatten() {
            p.value = (0.5 + (p.value - 0.5) * by.unwrap().2).clamp(0., 1.);
        }
    }
    // Controllers that were learned for this track go on with the modules.
    let id = l.routing.id;
    for m in &mut s.mappings {
        let Goal::Track(track, p) = &mut m.to else {
            continue;
        };
        if let Some(h) = heir(&made.heirs, p).filter(|_| id != 0 && *track == id) {
            *p = address(h);
            (m.low, m.high) = (h.norm(m.low), h.norm(m.high));
        }
    }
    Ok(out)
}
/// Pages of remote controls with what the patch has.
fn pages(from: &Book, heirs: &[Heir]) -> Book {
    let mut book = from.clone();
    for slot in book.0.iter_mut().flat_map(|p| &mut p.slots) {
        *slot = slot.take().and_then(|mut s| {
            s.param = address(heir(heirs, &s.param)?);
            Some(s)
        });
    }
    book.0.retain(|p| p.slots.iter().any(Option::is_some));
    book
}
