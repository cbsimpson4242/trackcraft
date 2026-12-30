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
        rig::Way,
        Instrument, Lane, Session,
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
    }
}

/// A patch has a stack of its own, whose voices are no louder together than
/// one, and which no modulator tells apart.
pub const STACKED: &str = "A patch has no such voice stack. Set Stacked voices to 1 first";

/// The lanes from the track to the chain at the end of a way, that one last,
/// each with the rest of the way from there.
fn along(l: &mut Lane, way: Way, f: &mut dyn FnMut(&mut Lane, Way)) {
    let path = way.path();
    for n in 0..=path.len() {
        if let Some(l) = l.within_mut(&path[..n]) {
            f(l, Way::new(&path[n..]));
        }
    }
}
/// Every curve of a track, also those of its clips.
fn curves(l: &mut Lane) -> impl Iterator<Item = &mut Curve> {
    let slots = l.slots.iter_mut().flatten().flatten();
    let clips = l.clips.iter_mut().chain(slots);
    l.curves.iter_mut().chain(clips.flat_map(|c| &mut c.curves))
}

/// Put a patch that sounds the same in the place of the synth of parts of a
/// track, or of the chain at the end of a way through its containers. All
/// that is around the chain stays, and moves the modules from there. The
/// settings of the instrument stay with the notes and are heard again once
/// the patch is off.
pub fn unfold(s: &mut Session, track: usize, way: Way) -> Result<Unfolded> {
    let whole = &s.tracks.get(track).context("Select a track first")?.lane;
    let l = whole.within(way.path()).context("This layer is gone")?;
    let played = l
        .sequence
        .as_ref()
        .filter(|q| q.instrument == Instrument::Patch && l.rigged().is_none());
    let patch = played.and_then(|q| q.patch.as_ref());
    let patch = patch.context("This track has no instrument of the collection")?;
    ensure!(
        l.modular.nodes.is_empty(),
        "There is a patch here already. Delete its modules first"
    );
    ensure!(room(patch).1 == 1, STACKED);
    let owner = Owner::Track(track);
    let mut new = whole.clone();
    let mut moved: Vec<String> = vec![];
    let mut found = |p: Option<&Param>| {
        if let Some(Param::Patch { id, .. }) = p.filter(|p| own(p)) {
            moved.push(id.clone());
        }
    };
    curves(&mut new).for_each(|c| found(c.param.past(way)));
    along(&mut new, way, &mut |l, rest| {
        let routes = l.modulation.list.iter().flat_map(|m| &m.routes);
        routes.for_each(|r| found(r.to.past(rest)));
    });
    let made = convert(patch, |id| moved.iter().any(|m| m == id))?;
    let mut out = Unfolded {
        fewer: made.fewer,
        ..Default::default()
    };
    let mut next = made.patch;
    next.remotes = pages(&patch.remotes, &made.heirs);
    let whole = &mut s.tracks[track].lane;
    let l = whole.within_mut(way.path());
    l.context("This layer is gone")?.modular = next;

    // What can be moved is known now that the modules are there.
    let fits = |how: fn(&Session, Owner, &Param) -> Option<&'static str>| -> Vec<Heir> {
        let all = made.heirs.iter();
        let fit = all.filter(|h| how(s, owner, &address(h).under(way)).is_none());
        fit.cloned().collect()
    };
    let (curved, routed) = (fits(auto::fixed), fits(modulation::refusal));
    let whole = &mut s.tracks[track].lane;
    for c in curves(whole) {
        let Some(p) = c.param.past(way).filter(|p| own(p)) else {
            continue;
        };
        match heir(&curved, p) {
            Some(h) => {
                h.curve(c);
                c.param = address(h).under(way);
            }
            None => out.left += !c.points.is_empty() as usize,
        }
    }
    // The amount of a route may have a curve of its own.
    let mut amounts: Vec<(Param, f32)> = vec![];
    let path = way.path();
    along(whole, way, &mut |l, rest| {
        let here = Way::new(&path[..path.len() - rest.path().len()]);
        for m in &mut l.modulation.list {
            if m.home == Home::Instrument && rest.path().is_empty() {
                m.home = Home::Patch;
            }
            let single = m.hears_notes();
            let mut any = false;
            for r in &mut m.routes {
                let to = r.to.past(rest);
                let Some(to) = to.filter(|p| own(p) || matches!(p, Param::Voice(_))) else {
                    continue;
                };
                let Some(h) = heir(&routed, to) else {
                    out.left += 1;
                    continue;
                };
                turn(r, h, rest);
                any = true;
                let route = Param::Route {
                    modulator: m.id,
                    route: r.id,
                };
                amounts.push((route.under(here), h.share()));
            }
            out.together += (single && any) as usize;
        }
        // Pages of the containers around it.
        if !rest.path().is_empty() {
            let books = l.rig.iter_mut().map(|r| &mut r.remotes);
            let books = books.chain(l.sequence.iter_mut().map(|q| &mut q.remotes));
            for slot in books.flat_map(|b| &mut b.0).flat_map(|p| &mut p.slots) {
                let there = slot.as_ref().and_then(|s| s.param.past(rest));
                if let Some(p) = there.filter(|p| own(p)) {
                    let new = heir(&made.heirs, p).map(|h| address(h).under(rest));
                    *slot = slot.take().zip(new).map(|(mut s, p)| {
                        s.param = p;
                        s
                    });
                }
            }
        }
    });
    for c in curves(whole) {
        let by = amounts.iter().find(|a| a.0 == c.param).map(|a| a.1);
        for p in by.map(|_| &mut c.points).into_iter().flatten() {
            p.value = (0.5 + (p.value - 0.5) * by.unwrap_or(1.)).clamp(0., 1.);
        }
    }
    // Pages of remote controls and controllers that were learned for this track
    // go on with the modules.
    let id = whole.routing.id;
    s.repage(owner, &|p| {
        let own = p.past(way).filter(|p| own(p));
        let new = own.map(|p| heir(&made.heirs, p).map(|h| address(h).under(way)));
        new.unwrap_or_else(|| Some(p.clone()))
    });
    for m in &mut s.mappings {
        let Goal::Track(track, p) = &mut m.to else {
            continue;
        };
        let own = p.past(way).filter(|_| id != 0 && *track == id);
        if let Some(h) = own.and_then(|p| heir(&made.heirs, p)) {
            *p = address(h).under(way);
            (m.low, m.high) = (h.norm(m.low), h.norm(m.high));
        }
    }
    Ok(out)
}
fn turn(r: &mut Route, h: &Heir, rest: Way) {
    r.to = address(h).under(rest);
    r.amount = (r.amount * h.share()).clamp(-1., 1.);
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
