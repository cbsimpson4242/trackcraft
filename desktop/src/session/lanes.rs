// SPDX-License-Identifier: GPL-3.0-or-later
//! Automation lanes: which curves of a track, a bus or the project are on show
//! below it, and which of its curves are listened to at all. The curves
//! themselves are where they always were, see `audio/automation.rs`. A lane
//! only names one, so that a lane can go and its curve stays.
//!
//! What is not listened to reaches the engine as a curve without points, and
//! its setting then stands where its knob is. `awake` sees to that, so that
//! playback, exports and bounces agree about it.
use super::*;
use crate::audio::automation::{self as auto, Curve, Owner, Param};
use std::borrow::Cow;

mod along;
mod carry;
pub mod draw;
pub mod groups;
pub mod rules;
pub mod stretch;
#[cfg(test)]
mod along_tests;
#[cfg(test)]
mod groups_tests;
#[cfg(test)]
mod mixed_tests;
#[cfg(test)]
mod rules_tests;
#[cfg(test)]
mod tests;
#[allow(unused_imports)]
pub use carry::{rest, Bundle, Went};
pub use along::Turn as Reshape;
pub(in crate::session) use along::placed;

/// Heights of a lane: small, medium and large.
pub const HEIGHTS: [u16; 3] = [30, 58, 116];
pub const LOWEST: u16 = 24;
pub const HIGHEST: u16 = 400;

fn medium() -> u16 {
    HEIGHTS[1]
}
fn is_medium(h: &u16) -> bool {
    *h == medium()
}

/// One lane, by the setting whose curve it shows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub param: Param,
    #[serde(default = "medium", skip_serializing_if = "is_medium")]
    pub height: u16,
    /// Only its name is left.
    #[serde(default, skip_serializing_if = "sequence::is_false")]
    pub folded: bool,
    /// Its tools take hold of automation clips, not of points.
    #[serde(default, skip_serializing_if = "sequence::is_false")]
    pub blocks: bool,
}
impl Row {
    pub fn new(param: Param) -> Self {
        Self {
            param,
            height: medium(),
            folded: false,
            blocks: false,
        }
    }
}

/// Everything about the automation of one owner that is not a curve.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Shelf {
    /// Lanes from top to bottom.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rows: Vec<Row>,
    /// They are put away for now.
    #[serde(skip_serializing_if = "sequence::is_false")]
    pub shut: bool,
    /// The setting whose curve lies over the clips.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cover: Option<Param>,
    /// Curves that are switched off.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub off: Vec<Param>,
    /// None of its curves is read.
    #[serde(skip_serializing_if = "sequence::is_false")]
    pub deaf: bool,
    /// Settings that were moved by hand while their curve was on, and stay
    /// there until they are handed back. Belongs to the running program.
    #[serde(skip)]
    pub held: Vec<Param>,
    /// Pages of remote controls for the whole track or bus.
    #[serde(skip_serializing_if = "control::Book::is_empty")]
    pub remotes: control::Book,
    /// Settings that pages of folders and of the project name, while the devices
    /// of this track are taken elsewhere. See `Session::lend_slots`.
    #[serde(skip)]
    pub guests: Vec<Option<Param>>,
    /// Lanes with automation clips, and what else their curves are made of.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub clips: Vec<autoclips::Held>,
    /// What curves do when clips or time move, where that is not what the
    /// project wants for all of them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<(Param, rules::Rule)>,
}
static BARE: Shelf = Shelf {
    rows: vec![],
    shut: false,
    cover: None,
    off: vec![],
    deaf: false,
    held: vec![],
    remotes: control::Book(vec![]),
    guests: vec![],
    clips: vec![],
    rules: vec![],
};
fn once(all: &[Param]) -> bool {
    all.iter().enumerate().all(|(i, p)| !all[..i].contains(p))
}
impl Shelf {
    /// There is nothing to save.
    pub fn is_default(&self) -> bool {
        let states = self.shut || self.deaf || self.cover.is_some() || !self.off.is_empty();
        let bare = self.rows.is_empty() && self.clips.is_empty() && self.rules.is_empty();
        bare && !states && self.remotes.is_empty()
    }
    pub fn valid(&self) -> bool {
        let rows = &self.rows;
        rows.len() <= auto::MAX_CURVES
            && self.off.len() <= auto::MAX_CURVES
            && once(&self.off)
            && self.remotes.valid()
            && self.rules.len() <= auto::MAX_CURVES
            && (self.rules.iter().enumerate())
                .all(|(i, r)| self.rules[..i].iter().all(|x| x.0 != r.0))
            && self.clips.iter().all(autoclips::Held::valid)
            && self.clips.iter().enumerate().all(|(i, c)| {
                self.clips[..i].iter().all(|x| x.param != c.param)
            })
            && rows.iter().enumerate().all(|(i, r)| {
                (LOWEST..=HIGHEST).contains(&r.height)
                    && rows[..i].iter().all(|x| x.param != r.param)
            })
    }
    pub fn at(&self, param: &Param) -> Option<usize> {
        self.rows.iter().position(|r| r.param == *param)
    }
    /// Lanes that take up room now.
    pub fn shown(&self) -> &[Row] {
        match self.shut {
            true => &[],
            false => &self.rows,
        }
    }
    /// Some curve is not listened to.
    pub fn hushes(&self) -> bool {
        self.deaf || !self.off.is_empty() || !self.held.is_empty()
    }
    pub fn reads(&self, param: &Param) -> bool {
        !(self.deaf || self.off.contains(param) || self.held.contains(param))
    }
    /// Add a lane, or bring the one that is there back into view. Returns its
    /// place.
    pub fn open(&mut self, param: &Param) -> usize {
        self.shut = false;
        match self.at(param) {
            Some(i) => {
                self.rows[i].folded = false;
                i
            }
            None => {
                self.rows.push(Row::new(param.clone()));
                self.rows.len() - 1
            }
        }
    }
    /// Take a lane away. Its curve stays and is heard.
    pub fn close(&mut self, param: &Param) -> bool {
        let before = self.rows.len();
        self.rows.retain(|r| r.param != *param);
        self.shut &= !self.rows.is_empty();
        self.rows.len() < before
    }
    /// Move a lane to another place. Returns where it is then.
    pub fn shift(&mut self, param: &Param, to: usize) -> Option<usize> {
        let from = self.at(param)?;
        let row = self.rows.remove(from);
        let to = to.min(self.rows.len());
        self.rows.insert(to, row);
        Some(to)
    }
    /// Settings under other names, as when buses get new numbers. One that is
    /// lost takes its lane along.
    pub fn rename(&mut self, mut f: impl FnMut(&mut Param) -> bool) {
        self.rename_lanes(&mut f);
        self.rename_slots(f);
    }
    /// The same without the pages of remote controls, for those that see to
    /// these with `Session::repage`.
    pub fn rename_lanes(&mut self, mut f: impl FnMut(&mut Param) -> bool) {
        self.rows.retain_mut(|r| f(&mut r.param));
        self.off.retain_mut(&mut f);
        self.held.retain_mut(&mut f);
        self.clips.retain_mut(|c| f(&mut c.param));
        self.rules.retain_mut(|r| f(&mut r.0));
        if self.cover.as_mut().is_some_and(|p| !f(p)) {
            self.cover = None;
        }
    }
    /// Take back what has become of the lanes of one chain in a container, where
    /// they go by shorter addresses. Those that were there keep their places.
    pub(in crate::session) fn unlead(&mut self, id: u16, inner: Self) {
        let way = rig::Way::new(&[id]);
        let mine = |p: &Param| matches!(p.base(), Param::Within { cell, .. } if *cell == id);
        fn put<T: PartialEq>(all: &mut Vec<T>, new: Vec<T>, own: impl Fn(&T, Option<&T>) -> bool) {
            let mut new = new;
            all.retain_mut(|x| match own(x, None) {
                false => true,
                true => {
                    let at = new.iter().position(|n| own(x, Some(n)));
                    at.map(|i| *x = new.remove(i)).is_some()
                }
            });
            all.extend(new);
        }
        let under = |all: Vec<Param>| all.into_iter().map(|p| p.under(way)).collect::<Vec<_>>();
        let same = |x: &Param, n: Option<&Param>| n.map_or(mine(x), |n| n == x);
        let rows = inner.rows.into_iter().map(|r| Row {
            param: r.param.under(way),
            ..r
        });
        put(&mut self.rows, rows.collect(), |x, n| {
            n.map_or(mine(&x.param), |n| n.param == x.param)
        });
        let clips = inner.clips.into_iter().map(|c| autoclips::Held {
            param: c.param.under(way),
            ..c
        });
        put(&mut self.clips, clips.collect(), |x, n| {
            n.map_or(mine(&x.param), |n| n.param == x.param)
        });
        let rules = inner.rules.into_iter().map(|r| (r.0.under(way), r.1));
        put(&mut self.rules, rules.collect(), |x, n| {
            n.map_or(mine(&x.0), |n| n.0 == x.0)
        });
        put(&mut self.off, under(inner.off), same);
        put(&mut self.held, under(inner.held), same);
        match inner.cover {
            Some(p) => self.cover = Some(p.under(way)),
            None if self.cover.as_ref().is_some_and(mine) => self.cover = None,
            None => {}
        }
        self.unlead_slots(way, inner.remotes, inner.guests);
        (self.shut, self.deaf) = (inner.shut, inner.deaf);
    }
    pub fn params(&self) -> impl Iterator<Item = &Param> {
        let rows = self.rows.iter().map(|r| &r.param);
        let clips = self.clips.iter().map(|c| &c.param);
        let rules = self.rules.iter().map(|r| &r.0);
        rows.chain(&self.off)
            .chain(&self.cover)
            .chain(clips)
            .chain(rules)
            .chain(self.slots())
    }
    fn hush<'a>(&self, curves: impl Iterator<Item = &'a mut Curve>) {
        for c in curves.filter(|c| !self.reads(&c.param)) {
            c.points.clear();
        }
    }
}

/// The same for buses and the project, and what counts for all of it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Shared {
    /// Curves go along with the clips above them, but for those with a rule of
    /// their own, see `rules`.
    #[serde(skip_serializing_if = "sequence::is_false")]
    pub follow: bool,
    /// The lane of tempo and meter, shown or hidden by hand.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tempo: Option<bool>,
    /// By number of the bus. The project itself has number zero.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub buses: Vec<(u16, Shelf)>,
    /// Some clip repeats and has curves of its own, which repeat with it. Only
    /// files say so: builds that played such curves once refuse them.
    #[serde(skip_serializing_if = "sequence::is_false")]
    pub(super) rounds: bool,
    /// Settings whose curves could not go along with the clips above them in
    /// the last edit. Whoever made it says so and takes them.
    #[serde(skip)]
    pub left: Vec<String>,
    /// Settings whose lanes are locked and would have been changed by it.
    #[serde(skip)]
    pub kept: Vec<String>,
}
impl Shared {
    pub fn is_default(&self) -> bool {
        let bare = self.buses.iter().all(|b| b.1.is_default());
        !self.follow && !self.rounds && self.tempo.is_none() && bare
    }
    pub fn valid(&self) -> bool {
        let known = |i: usize| self.buses[..i].iter().all(|b| b.0 != self.buses[i].0);
        self.buses.len() <= usize::from(u16::MAX)
            && (0..self.buses.len()).all(known)
            && self.buses.iter().all(|b| b.1.valid())
    }
    pub fn of(&self, id: u16) -> &Shelf {
        let mine = self.buses.iter().find(|b| b.0 == id);
        mine.map_or(&BARE, |b| &b.1)
    }
}

impl Lane {
    /// Leave out what is not listened to, in the lane, its clips and slots.
    fn hush(&mut self) {
        let shelf = std::mem::take(&mut self.strands);
        shelf.hush(self.curves.iter_mut());
        if !shelf.reads(&Param::Gain) {
            self.automation.clear();
        }
        if !shelf.reads(&Param::Pan) {
            self.pan_curve.clear();
        }
        let slots = self.slots.iter_mut().flatten().flatten();
        for c in self.clips.iter_mut().chain(slots) {
            shelf.hush(c.curves.iter_mut());
        }
        shelf.hush(launcher::sweeps::curves_mut(&mut self.sweeps));
        self.strands = shelf;
    }
}
impl Track {
    /// The track without the curves that nobody listens to.
    pub(super) fn heard(track: Cow<'_, Self>) -> Cow<'_, Self> {
        if !track.lane.strands.hushes() {
            return track;
        }
        let mut t = track.into_owned();
        t.lane.hush();
        Cow::Owned(t)
    }
}
impl Session {
    /// The project without the curves that nobody listens to.
    pub(super) fn heard(session: Cow<'_, Self>) -> Cow<'_, Self> {
        let buses = session.strands.buses.iter().any(|b| b.1.hushes());
        let hushed = |t: &Track| t.lane.strands.hushes();
        if !buses && !session.tracks.iter().any(hushed) {
            return session;
        }
        let mut s = session.into_owned();
        for t in s.tracks.iter_mut().filter(|t| hushed(t)) {
            t.lane.hush();
        }
        for (id, shelf) in s.strands.buses.iter().filter(|b| b.1.hushes()) {
            match s.routing.index(*id) {
                _ if *id == 0 => {
                    let own = s.routing.master.curves.iter_mut();
                    shelf.hush(own.chain(&mut s.globals.curves));
                }
                Some(i) => {
                    let b = &mut s.routing.buses[i];
                    shelf.hush(b.curves.iter_mut());
                    shelf.hush(launcher::sweeps::curves_mut(&mut b.sweeps));
                }
                None => {}
            }
        }
        Cow::Owned(s)
    }
    /// Lanes and states of an owner. A clip has those of its track.
    pub fn shelf(&self, owner: Owner) -> &Shelf {
        match owner.host() {
            Owner::Track(i) => self.tracks.get(i).map_or(&BARE, |t| &t.lane.strands),
            Owner::Bus(id) => self.strands.of(id),
            Owner::Clip(..) | Owner::Slot(..) => &BARE,
        }
    }
    /// Change them. What says nothing any more is not kept.
    pub fn with_shelf<T>(&mut self, owner: Owner, f: impl FnOnce(&mut Shelf) -> T) -> Option<T> {
        match owner.host() {
            Owner::Track(i) => Some(f(&mut self.tracks.get_mut(i)?.lane.strands)),
            Owner::Bus(id) => {
                if id != 0 {
                    self.routing.index(id)?;
                }
                let all = &mut self.strands.buses;
                let at = all.iter().position(|b| b.0 == id).unwrap_or_else(|| {
                    all.push((id, Shelf::default()));
                    all.len() - 1
                });
                let out = f(&mut all[at].1);
                let known = |id: u16| id == 0 || self.routing.index(id).is_some();
                self.strands.buses.retain(|b| b.1 != BARE && known(b.0));
                Some(out)
            }
            Owner::Clip(..) | Owner::Slot(..) => None,
        }
    }
    /// The curve of a setting is on: it is listened to wherever it has points.
    pub fn reads(&self, owner: Owner, param: &Param) -> bool {
        *param == Param::Tempo || self.shelf(owner).reads(param)
    }
    /// It is on and has something to say.
    pub fn steers(&self, owner: Owner, param: &Param) -> bool {
        let some = |c: &Curve| c.param == *param && !c.points.is_empty();
        let older = |l: &Lane| match param {
            Param::Gain => !l.automation.is_empty(),
            Param::Pan => !l.pan_curve.is_empty(),
            _ => false,
        };
        let own = auto::curves(self, owner).iter().any(some)
            || matches!(owner, Owner::Track(i) if self.tracks.get(i).is_some_and(|t| older(&t.lane)));
        own && self.reads(owner, param) && auto::fixed(self, owner, param).is_none()
    }
    /// Every owner of curves: tracks, buses and the project.
    pub fn owners(&self) -> Vec<Owner> {
        let tracks = (0..self.tracks.len()).map(Owner::Track);
        let buses = self.routing.buses.iter().map(|b| Owner::Bus(b.id));
        tracks.chain(buses).chain([Owner::PROJECT]).collect()
    }
    /// Settings of an owner that have a curve with points, in the order in
    /// which they are listed.
    pub fn drawn(&self, owner: Owner) -> Vec<Param> {
        let mut out: Vec<Param> = vec![];
        if let Owner::Track(i) = owner {
            if let Some(t) = self.tracks.get(i) {
                out.extend((!t.lane.automation.is_empty()).then_some(Param::Gain));
                out.extend((!t.lane.pan_curve.is_empty()).then_some(Param::Pan));
            }
        }
        let some = auto::curves(self, owner).iter();
        for c in some.filter(|c| !c.points.is_empty()) {
            if !out.contains(&c.param) {
                out.push(c.param.clone());
            }
        }
        if owner == Owner::PROJECT && self.points().len() > 1 {
            out.insert(0, Param::Tempo);
        }
        out
    }
    /// Curves that no lane in view shows.
    pub fn hidden(&self, owner: Owner) -> usize {
        let shelf = self.shelf(owner);
        let seen = |p: &Param| {
            shelf.cover.as_ref() == Some(p)
                || shelf.shown().iter().any(|r| r.param == *p && !r.folded)
        };
        let all = self.drawn(owner);
        let mine = all.iter().filter(|p| **p != Param::Tempo);
        mine.filter(|p| !seen(p)).count()
    }
}
