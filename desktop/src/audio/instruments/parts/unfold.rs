// SPDX-License-Identifier: GPL-3.0-or-later
//! The same within a project: the track's instrument becomes a patch, and all
//! that moved its settings moves those of the modules.
use super::canvas::{convert, Heir};
use crate::{
    audio::{
        automation::{self as auto, Curve, Layer, Owner, Param, Point, Shape},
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
use std::borrow::Cow;

/// What is not the same afterwards.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Unfolded {
    /// The patch has fewer voices.
    pub fewer: bool,
    /// Curves and routes to settings that a patch does not have.
    pub left: usize,
    /// Modulators and event curves that went by single notes, and now move all
    /// of them alike.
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
    /// The points of a curve for the setting itself, or of one that is laid
    /// over it. Those say how far it goes, which cannot be told for a module
    /// that has its range divided in another way.
    fn laid(&self, layer: Option<Layer>, from: &[Point]) -> Option<Vec<Point>> {
        let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
        let zero = |spec: &dyn Fn(f32) -> f32| match near(spec(0.), -spec(1.)) {
            true => 0.5,
            false => 0.,
        };
        match layer {
            None => Some(self.points(from)),
            Some(_) if !self.even() => None,
            Some(Layer::Add) => {
                let to = |p: &Point| 0.5 + (p.value - 0.5) * self.share();
                Some(from.iter().map(|p| Point { value: to(p), ..*p }).collect())
            }
            Some(Layer::Scale) => {
                let old = Kind::Parts.layout();
                let old = old.param(old.find(&self.id)?);
                let new = &self.kind.info().params[self.param as usize];
                let (a, b) = (zero(&|n| old.plain(n)), zero(&|n| new.value(n)));
                near(self.norm(a), b).then(|| from.to_vec())
            }
        }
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
    let mut found = |p: Option<Cow<Param>>| {
        if let Some(Param::Patch { id, .. }) = p.as_deref().map(Param::base).filter(|p| own(p)) {
            moved.push(id.clone());
        }
    };
    new.carried().iter().for_each(|p| found(p.past(way)));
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
    let sung = fits(modulation::carried::refusal);
    let mut link = s.new_link();
    let whole = &mut s.tracks[track].lane;
    // A curve, or a lane with automation clips, that is for the instrument.
    let turned = |p: &Param| -> Option<Option<(&Heir, Option<Layer>, Param)>> {
        let own = p.past(way).filter(|p| own(p.base()))?;
        let new = heir(&curved, own.base());
        Some(new.map(|h| (h, p.layer(), address(h).under(way).kind(p.layer()))))
    };
    for c in curves(whole) {
        let Some(new) = turned(&c.param) else {
            continue;
        };
        let new = new.and_then(|(h, layer, p)| Some((h.laid(layer, &c.points)?, p)));
        match new {
            Some(new) => (c.points, c.param) = new,
            None => out.left += !c.points.is_empty() as usize,
        }
    }
    let mut blocks = false;
    for held in &mut whole.strands.clips {
        let Some(Some((h, layer, p))) = turned(&held.param) else {
            continue;
        };
        let Some(under) = h.laid(layer, &held.under) else {
            continue;
        };
        (held.under, held.param, blocks) = (under, p, true);
        // Clips elsewhere that these are linked with do not become others.
        let mut links = vec![];
        for b in &mut held.blocks {
            b.points = h.laid(layer, &b.points).unwrap_or_default();
            if b.link != 0 {
                let known = links.iter().find(|x: &&(u32, u32)| x.0 == b.link);
                let new = known.map_or(link, |x| x.1);
                if known.is_none() {
                    links.push((b.link, new));
                    link += 1;
                }
                b.link = new;
            }
        }
    }
    let known: Vec<Param> = curves(whole).map(|c| c.param.clone()).collect();
    let name = |p: &mut Param| {
        let new = turned(p).flatten().map(|x| x.2).filter(|p| known.contains(p));
        *p = new.unwrap_or_else(|| p.clone());
        true
    };
    // Lanes whose curves have moved go along.
    let clips = std::mem::take(&mut whole.strands.clips);
    whole.strands.rename_lanes(name);
    whole.strands.clips = clips;
    let mut lost = 0;
    let mut alike: Vec<Param> = vec![];
    whole.turn_carried(&mut |c| {
        let mut all = c.traces().to_vec();
        for t in &mut all {
            let to = t.to.past(way);
            let Some(to) = to.filter(|p| own(p) || matches!(**p, Param::Voice(_))) else {
                continue;
            };
            match heir(&sung, &to) {
                Some(h) => {
                    t.to = address(h).under(way);
                    // An instrument moves only the note that carries it.
                    if !alike.contains(&t.to) {
                        alike.push(t.to.clone());
                    }
                    t.amount = (t.amount * h.share()).clamp(-1., 1.);
                }
                None => lost += 1,
            }
        }
        c.with(all, c.steady()).unwrap_or(c)
    });
    out.left += lost;
    out.together += alike.len();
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
                let Some(to) = to.filter(|p| own(p) || matches!(**p, Param::Voice(_))) else {
                    continue;
                };
                let Some(h) = heir(&routed, &to) else {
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
                    let new = heir(&made.heirs, &p).map(|h| address(h).under(rest));
                    *slot = slot.take().zip(new).map(|(mut s, p)| {
                        s.param = p;
                        s
                    });
                }
            }
        }
    });
    // What scales an amount does so with the new one as well.
    let shorter = |to: &Param, points: &mut Vec<Point>| {
        let by = amounts.iter().find(|a| a.0 == *to.base()).map(|a| a.1);
        let by = by.filter(|_| to.layer() != Some(Layer::Scale));
        for p in by.map(|_| points).into_iter().flatten() {
            p.value = (0.5 + (p.value - 0.5) * by.unwrap_or(1.)).clamp(0., 1.);
        }
        by.is_some()
    };
    for c in curves(whole) {
        shorter(&c.param, &mut c.points);
    }
    for held in &mut whole.strands.clips {
        blocks |= shorter(&held.param, &mut held.under);
        for b in &mut held.blocks {
            shorter(&held.param, &mut b.points);
        }
    }
    // Pages of remote controls and controllers that were learned for this track
    // go on with the modules.
    let id = whole.routing.id;
    s.repage(owner, &|p| {
        let own = p.past(way).filter(|p| own(p));
        let new = own.map(|p| heir(&made.heirs, &p).map(|h| address(h).under(way)));
        new.unwrap_or_else(|| Some(p.clone()))
    });
    for m in &mut s.mappings {
        let Goal::Track(track, p) = &mut m.to else {
            continue;
        };
        let own = p.past(way).filter(|_| id != 0 && *track == id);
        if let Some(h) = own.and_then(|p| heir(&made.heirs, &p)) {
            *p = address(h).under(way);
            (m.low, m.high) = (h.norm(m.low), h.norm(m.high));
        }
    }
    if blocks {
        s.bake_all(&[owner])?;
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
