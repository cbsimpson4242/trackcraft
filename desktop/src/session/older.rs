// SPDX-License-Identifier: GPL-3.0-or-later
//! What earlier releases made mixes of, turned into what does the same now.
//!
//! Older projects open unchanged and are saved as they were. Their old parts
//! play on in the engine until somebody changes one of them, or asks to bring
//! the project up to date. Then the old part is turned into its successor, in
//! the same step of the history as the change, and everything that named it,
//! curves, automation clips, routes, controllers and pages of remote controls,
//! names the successor from there on.
//!
//! What would sound otherwise afterwards stays as it is. `Report::kept` says
//! what that was and why.
//!
//! - `sine`: tremolo and auto pan become an LFO of the track.
//! - `comp`: takes on tracks of their own become the takes of a clip.
//! - `sheet`: the modulation that a sound had for itself becomes modulators.
//! - `mix`: numbered groups become buses, ducking becomes the dynamics of a
//!   channel with a key, and the room of each track a send to a bus, or a
//!   device of the track where it was ahead of the fader.
use super::*;
use crate::audio::automation::{self as auto, Curve, Owner, Param, Point};
use control::Goal;

mod comp;
mod mix;
mod sheet;
mod sine;

/// What became of the old parts of a project.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    /// What stands where now, a line for each.
    pub done: Vec<String>,
    /// What plays on as before, each with the reason.
    pub kept: Vec<(String, String)>,
    /// Tracks that became one, by their places at that moment. The first one of
    /// each is left.
    pub merged: Vec<Vec<usize>>,
    /// The sum of several signals is rounded in another order now.
    pub rounded: bool,
}
impl Report {
    pub fn is_empty(&self) -> bool {
        self.done.is_empty() && self.kept.is_empty()
    }
    fn keep(&mut self, what: impl Into<String>, why: impl crate::lang::Show) {
        self.kept.push((what.into(), why.show().into_owned()));
    }
    /// One line for the status bar.
    pub fn line(&self) -> String {
        let count = |n: usize| counted!(n, "{n} older part", "{n} older parts");
        match (self.done.len(), self.kept.len()) {
            (0, 0) => say("Nothing in this project is from an older release").into(),
            (n, 0) if self.rounded => told!("{count} brought up to date. Only the last bits of the sound are rounded in another way", count = count(n)),
            (n, 0) => told!("{count} brought up to date. It sounds the same to the bit", count = count(n)),
            (0, 1) => told!("{count} stayed as before: {what}", count = count(1), what = self.kept[0].1),
            (0, k) => told!("{count} stayed as before. “Import and export results” says why", count = count(k)),
            (n, k) => told!("{count} brought up to date, {k} stayed as before. “Import and export results” says why", count = count(n), k),
        }
    }
    /// A line for each part, with the reason where it stayed.
    pub fn results(&self) -> interchange::Report {
        let mut all = interchange::Report::default();
        self.done.iter().for_each(|x| all.turned(x));
        self.kept.iter().for_each(|(what, why)| all.stayed(format!("{what}: {why}")));
        all
    }
}

pub use sheet::split as split_sheet;
pub(in crate::session) use sheet::{arrived, settle, uses as sheeted};

/// Settings of tracks that belong to old parts.
pub fn is_old(p: &Param) -> bool {
    matches!(p.base(), Param::Room | Param::Tremolo | Param::AutoPan)
}

/// A setting that gets another address and another range. What stood at `v`, as
/// a share of its range, stands at `low + v * part` from then on.
struct Move {
    from: Param,
    to: Param,
    low: f32,
    part: f32,
}
impl Move {
    fn value(&self, v: f32) -> f32 {
        (self.low + v * self.part).clamp(0., 1.)
    }
    fn point(&self, p: &mut Point) {
        p.value = self.value(p.value);
        p.dice = p.dice.scaled(self.part);
    }
    fn curve(&self, c: &mut Curve) {
        if c.param == self.from {
            c.points.iter_mut().for_each(|p| self.point(p));
            c.label.clear();
        }
    }
    fn address(&self, p: &Param) -> Param {
        match *p == self.from {
            true => self.to.clone(),
            false => p.clone(),
        }
    }
}

/// Why a setting cannot simply get another range. The ends of the old one held
/// back what went beyond them, and those of the new one are elsewhere.
fn stuck(s: &Session, track: usize, param: &Param) -> Option<&'static str> {
    let l = &s.tracks[track].lane;
    let over = |p: &Param| p.layer().is_some() && p.base() == param;
    let swept = launcher::sweeps::curves(&l.sweeps);
    if auto::params(l).into_iter().any(over)
        || swept.map(|c| &c.param).any(over)
        || l.strands.params().any(over)
    {
        return Some("a relative curve lies over it");
    }
    if l.carried().iter().any(|p| p.base() == param) {
        return Some("notes or events carry curves for it");
    }
    let mut top = auto::read(s, Owner::Track(track), param).unwrap_or(0.);
    let mut low = top;
    let mut wide = false;
    let slots = l.slots.iter().flatten().flatten();
    let clips = l.clips.iter().chain(slots).flat_map(|c| &c.curves);
    let all = l.curves.iter().chain(clips).chain(launcher::sweeps::curves(&l.sweeps));
    for p in all.filter(|c| c.param == *param).flat_map(|c| &c.points) {
        (low, top) = (low.min(p.value), top.max(p.value));
        let reach = p.dice.reach();
        wide |= p.value - reach < 0. || p.value + reach > 1.;
    }
    if wide {
        return Some("the random range of a point goes beyond its ends");
    }
    let list = &l.modulation.list;
    let mut more = 0.;
    for (m, r) in list.iter().flat_map(|m| m.routes.iter().map(move |r| (m, r))) {
        if r.to != *param {
            continue;
        }
        let own = Param::Route {
            modulator: m.id,
            route: r.id,
        };
        let led = list.iter().flat_map(|m| &m.routes).any(|x| x.to == own);
        if led || auto::params(l).contains(&&own) || l.strands.params().any(|p| *p == own) {
            return Some("the amount of a modulator that moves it is moved itself");
        }
        // Sums can go twice as far as everything else.
        more += r.amount.abs() * if m.kind == crate::audio::modulation::Kind::Maths { 2. } else { 1. };
    }
    (more > 0. && (low - more < 0. || top + more > 1.))
        .then_some("a modulator pushes it against its ends")
}
/// Whether anything but the knob names a setting of a track.
fn named(s: &Session, track: usize, param: &Param) -> bool {
    let l = &s.tracks[track].lane;
    let is = |p: &Param| p.base() == param;
    let mut swept = launcher::sweeps::curves(&l.sweeps);
    let id = l.routing.id;
    auto::params(l).into_iter().any(is)
        || swept.any(|c| is(&c.param))
        || l.strands.params().any(is)
        || l.strands.slots().any(is)
        || l.carried().into_iter().any(is)
        || l.modulation.list.iter().flat_map(|m| &m.routes).any(|r| is(&r.to))
        || id != 0
            && (s.mappings.iter().any(|m| matches!(&m.to, Goal::Track(t, p) if *t == id && is(p)))
                || s.is_paged_for(id, param))
}
/// Give a setting of a track its new address wherever something names it.
fn shift(s: &mut Session, track: usize, m: &Move) {
    let l = &mut s.tracks[track].lane;
    l.curve_lists().flatten().for_each(|c| m.curve(c));
    for held in l.strands.clips.iter_mut().filter(|h| h.param == m.from) {
        let blocks = held.blocks.iter_mut().flat_map(|b| &mut b.points);
        held.under.iter_mut().chain(blocks).for_each(|p| m.point(p));
    }
    for r in l.modulation.list.iter_mut().flat_map(|m| &mut m.routes) {
        if r.to == m.from {
            r.amount *= m.part;
            r.label.clear();
        }
    }
    let turn = |p: &Param| Some(m.address(p));
    l.readdress(&turn);
    let id = l.routing.id;
    for map in &mut s.mappings {
        if let Goal::Track(t, p) = &mut map.to {
            if *t == id && id != 0 && *p == m.from {
                *p = m.to.clone();
                (map.low, map.high) = (m.value(map.low), m.value(map.high));
                map.label.clear();
            }
        }
    }
    s.repage(Owner::Track(track), &turn);
}

impl Session {
    /// Whether something here is from an older release and has a successor.
    pub fn has_old_parts(&self) -> bool {
        (0..self.tracks.len()).any(|i| uses(self, i))
            || self.routing.buses.iter().any(|b| sheet::uses(self, Owner::Bus(b.id)))
    }
    /// Turn all old parts into what does the same now. A project without any
    /// stays as it is.
    pub fn bring_up_to_date(&mut self) -> Report {
        let mut out = Report::default();
        // Tracks are still alike before the others give them parts of their own.
        comp::renew(self, &mut out);
        (0..self.tracks.len()).for_each(|i| sine::renew(self, i, &mut out));
        mix::renew(self, &mut out);
        // A bus that has just been made has no sheet.
        let owners = (0..self.tracks.len()).map(Owner::Track);
        let owners: Vec<_> = owners.chain(self.routing.buses.iter().map(|b| Owner::Bus(b.id))).collect();
        owners.into_iter().for_each(|o| sheet::renew(self, o, &mut out));
        out
    }
    /// The same for an edit that changed an old part. Every other edit leaves
    /// them alone.
    pub fn follow_old_parts(&mut self, before: &Session) -> Report {
        match touched(before, self) {
            true => self.bring_up_to_date(),
            false => Report::default(),
        }
    }
}

/// Whether a track has any old part.
fn uses(s: &Session, i: usize) -> bool {
    comp::uses(s, i) || sine::uses(s, i) || mix::uses(s, i) || sheet::uses(s, Owner::Track(i))
}

/// Everything about the old parts of a track.
fn print(s: &Session, i: usize) -> impl PartialEq + '_ {
    let l = &s.tracks[i].lane;
    let old = |p: &&Curve| is_old(&p.param);
    let slots = l.slots.iter().flatten().flatten();
    let clips = l.clips.iter().chain(slots).flat_map(|c| &c.curves);
    let curves: Vec<_> = l.curves.iter().chain(clips).filter(old).map(|c| (&c.param, &c.points)).collect();
    let routes = l.modulation.list.iter().flat_map(|m| m.routes.iter().map(move |r| (m.id, r)));
    let routes: Vec<_> = routes.filter(|r| is_old(&r.1.to)).collect();
    let grouped = l.bus || l.duck;
    (
        (l.send, l.depth, l.pan_depth, l.period),
        (l.bus, l.duck, if grouped { (l.group, s.group_gain(l.group)) } else { (0, 1.) }),
        curves,
        routes,
        comp::chosen(l),
        sheet::print(s, Owner::Track(i)),
    )
}
/// Whether an edit changed an old part of a project, or brought one in.
fn touched(old: &Session, new: &Session) -> bool {
    let before: Vec<usize> = (0..old.tracks.len()).filter(|i| uses(old, *i)).collect();
    let now: Vec<usize> = (0..new.tracks.len()).filter(|i| uses(new, *i)).collect();
    let buses = |s: &Session| -> Vec<Owner> {
        let all = s.routing.buses.iter().map(|b| Owner::Bus(b.id));
        all.filter(|o| sheet::uses(s, *o)).collect()
    };
    let (were, are) = (buses(old), buses(new));
    let like = |o: &Owner| were.iter().any(|w| sheet::print(old, *w) == sheet::print(new, *o));
    if are.len() > were.len() || !are.iter().all(like) {
        return true;
    }
    if now.is_empty() {
        return false;
    }
    // Tracks may have moved, gone or been copied. Each one that is here has to
    // be as one was.
    let same = |i: &usize| {
        let mine = print(new, *i);
        let here = before.contains(i) && print(old, *i) == mine;
        here || before.iter().any(|j| print(old, *j) == mine)
    };
    now.len() > before.len() || !now.iter().all(same)
}

/// Where a setting of an older project went. A place `v` of it is
/// `low + v * part` of the new one.
pub struct Successor {
    pub to: Param,
    low: f32,
    part: f32,
}
impl Successor {
    pub fn there(&self, v: f32) -> f32 {
        (self.low + v * self.part).clamp(0., 1.)
    }
    pub fn back(&self, v: f32) -> f32 {
        ((v - self.low) / self.part).clamp(0., 1.)
    }
}
#[allow(dead_code)] // Only the default editor moves settings by these names.
impl Session {
    /// Whether a sound in this chain of a track or bus is moved by a sheet.
    pub fn has_sheet(&self, owner: Owner, way: rig::Way) -> bool {
        sheet::at(self, owner, way)
    }
    /// Macros of a sound that a modulator stands in for now.
    pub fn older_macros(&self, owner: Owner) -> Vec<Param> {
        sheet::macros(self, owner)
    }
    /// The setting that stands in for one of an older project. None if that is
    /// still in use there, or has none.
    pub fn successor(&self, owner: Owner, param: &Param) -> Option<Successor> {
        if let Some(to) = sheet::successor(self, owner, param) {
            return Some(Successor { to, low: 0., part: 1. });
        }
        let Owner::Track(i) = owner else { return None };
        let l = &self.tracks.get(i)?.lane;
        if !is_old(param) || param.layer().is_some() {
            return None;
        }
        if l.send != 0. && *param == Param::Room {
            return None;
        }
        let (to, low, part) = match param {
            Param::Room => {
                let mut all = l.routing.sends.iter();
                match all.find(|x| mix::is_room(self, x.bus)) {
                    Some(send) => (Param::Send(send.bus), 0., mix::ROOM),
                    None => (mix::inside(l)?, 0., 1.),
                }
            }
            Param::Tremolo if l.depth == 0. => (sine::route(l, true)?, 0.5, 0.5),
            Param::AutoPan if l.pan_depth == 0. => (sine::route(l, false)?, 0.5, 0.25),
            _ => return None,
        };
        Some(Successor { to, low, part })
    }
    /// A setting as it is called now, with the place in its range.
    pub fn of_today(&self, owner: Owner, param: Param, v: f32) -> (Param, f32) {
        match self.successor(owner, &param) {
            Some(m) => (m.to.clone(), m.there(v)),
            None => (param, v),
        }
    }
}
