// SPDX-License-Identifier: GPL-3.0-or-later
//! Choosing what a clip plays among the patterns of the project, linking clips
//! that are equal, and the names of new clips. What a pattern is stands in
//! `session/clips/patterns.rs`.
use super::*;
use crate::session::clips::{Pattern, Spot};
use crate::studio::{
    lists::Scope,
    palette::{Entry, Pick},
};

/// The clips that a command about patterns is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aim {
    /// Those selected in the arrangement.
    Clips,
    /// The slot with the focus.
    Slot,
    /// The one in the piano roll.
    Roll,
}

const GONE: &str = "This is no longer available";

impl Studio {
    fn pattern_aims(&self, to: Aim) -> std::result::Result<Vec<Spot>, &'static str> {
        let i = self.now.track;
        let spots: Vec<Spot> = match to {
            Aim::Clips => {
                let picked = self.picked().into_iter();
                picked.map(|(i, j)| (i, Place::Clip(j))).collect()
            }
            Aim::Slot if self.live.head || self.now.session.tracks.get(i).is_none() => {
                return Err("Choose a slot first")
            }
            Aim::Slot if self.sweep_here().is_some() => return Err("This slot holds automation"),
            Aim::Slot => vec![(i, Place::Slot(self.live.slot))],
            Aim::Roll if !self.roll_ready() => {
                return Err(commands::Context::Notes.how())
            }
            Aim::Roll => {
                let place = self.sheet_place().ok_or("There is no clip here")?;
                vec![(i, place)]
            }
        };
        match spots.is_empty() {
            true => Err("Select a clip first"),
            false => Ok(spots),
        }
    }
    /// Why nothing can be chosen for them now.
    pub(in crate::studio) fn pattern_refusal(&self, to: Aim) -> Option<&'static str> {
        let taking = self.capturing().then_some(commands::TAKING);
        let live = self.live.running && to != Aim::Slot;
        let live = live.then_some(commands::LIVE);
        taking.or(live).or(self.pattern_aims(to).err())
    }
    /// The same for linking them with clips that are equal.
    pub(in crate::studio) fn equal_refusal(&self, to: Aim) -> Option<&'static str> {
        let empty = || {
            let spots = self.pattern_aims(to).ok()?;
            let clip = |x: &Spot| self.clip_there(*x).is_some();
            (!spots.iter().any(clip)).then_some("This slot is empty")
        };
        self.pattern_refusal(to).or_else(empty)
    }
    pub(super) fn clip_there(&self, (i, p): Spot) -> Option<&session::Clip> {
        let lane = &self.now.session.tracks.get(i)?.lane;
        match p {
            Place::Slot(j) => lane.slot(j),
            p => lane.at_place(p),
        }
    }
    pub(in crate::studio) fn pattern_choose(&mut self, to: Aim) -> Result<()> {
        if let Some(why) = self.pattern_refusal(to) {
            bail!(why);
        }
        self.show_list(Scope::Patterns(to))
    }
    /// What a pattern is called in the list: by the first clip that plays it.
    fn pattern_name(&self, p: &Pattern) -> String {
        let (i, place) = p.at;
        let name = self.clip_there(p.at).map_or("", |c| c.name());
        match name.is_empty() {
            false => name.into(),
            true => {
                let track = &self.now.session.tracks[i].lane.name;
                told!("{track} {spot_text}", track, spot_text = self.spot_text(place, i))
            }
        }
    }
    fn spot_text(&self, place: Place, track: usize) -> String {
        match place {
            Place::Slot(j) => told!("in scene {number}", number = j + 1),
            Place::Clip(_) => {
                let at = self.clip_there((track, place)).map_or(0, |c| c.start);
                told!("at {position}", position = self.now.session.position(at))
            }
        }
    }
    /// Every pattern of the project, those of the clip's own track first.
    pub(in crate::studio) fn pattern_entries(&self, to: Aim) -> Vec<Entry> {
        let s = &self.now.session;
        let (Ok(aims), Ok(all)) = (self.pattern_aims(to), s.patterns()) else {
            return vec![];
        };
        let first = aims[0].0;
        let mut rows: Vec<(usize, &Pattern)> = all.iter().enumerate().collect();
        rows.sort_by_key(|(n, p)| (p.at.0 != first, *n));
        let line = |(n, p): (usize, &Pattern)| {
            let t = &s.tracks[p.at.0];
            let parts = match t.lane.keys_at(p.at.1) {
                true => arrange::count(p.parts, "note"),
                false => arrange::count(p.parts, "event"),
            };
            let section = s.section(0);
            let len = launch::span_text(p.len, section.bpm, section.measure());
            let used = match p.clips {
                1 => told!("One clip, {spot_text}", spot_text = self.spot_text(p.at.1, p.at.0)),
                n => told!("{n} clips, the first {spot_text}", n, spot_text = self.spot_text(p.at.1, p.at.0)),
            };
            let why = |x: &Spot| s.pattern_refusal(p.at, *x);
            let able = aims.iter().any(|x| why(x).is_none());
            Entry {
                name: self.pattern_name(p),
                category: t.lane.name.clone(),
                about: told!("{len}   •   {parts}   •   {used}", len, parts, used),
                keys: String::new(),
                why: match able {
                    true => self.pattern_refusal(to),
                    false => why(&aims[0]),
                },
                pick: Pick::Listed(Scope::Patterns(to), n),
            }
        };
        rows.into_iter().map(line).collect()
    }
    /// The row of the pattern that the clip plays now.
    pub(in crate::studio) fn pattern_start(&self, to: Aim) -> usize {
        let rows = self.pattern_entries(to);
        let s = &self.now.session;
        let (Ok(aims), Ok(all)) = (self.pattern_aims(to), s.patterns()) else {
            return 0;
        };
        let plays = |e: &Entry| match e.pick {
            Pick::Listed(_, n) => all.get(n).is_some_and(|p| s.same_pattern(p.at, aims[0])),
            _ => false,
        };
        rows.iter().position(plays).unwrap_or(0)
    }
    /// Put one of them into the clips.
    pub(in crate::studio) fn pattern_run(&mut self, to: Aim, n: usize, name: &str) -> Result<()> {
        if let Some(why) = self.pattern_refusal(to) {
            bail!(why);
        }
        let mut aims = self.pattern_aims(to).map_err(anyhow::Error::msg)?;
        let s = &self.now.session;
        let all = s.patterns()?;
        let p = all.get(n).filter(|p| self.pattern_name(p) == name);
        let from = p.context(GONE)?.at;
        aims.retain(|x| s.pattern_refusal(from, *x).is_none());
        ensure!(!aims.is_empty(), "This clip plays it already");
        let mut linked = true;
        let put = |s: &mut Session| {
            for x in &aims {
                linked &= s.put_pattern(from, *x)?;
            }
            Ok(())
        };
        let label = match aims.len() {
            1 => told!("Clip plays {name}", name = own(name)),
            n => told!("{n} clips play {name}", n, name = own(name)),
        };
        match aims[0].1 {
            Place::Slot(_) => self.grid_change(&label, put)?,
            Place::Clip(_) => self.arrange_change(&label, put)?,
        }
        self.status = match linked {
            true => said!("{label}   •   Linked: an edit in one is an edit in all", label),
            false => said!("{label}   •   A copy, since it is from another track", label),
        };
        Ok(())
    }
    /// Link the clips that are equal. One clip looks for others on its track.
    pub(in crate::studio) fn equal_link(&mut self, to: Aim) -> Result<()> {
        if let Some(why) = self.equal_refusal(to) {
            bail!(why);
        }
        let aims = self.pattern_aims(to).map_err(anyhow::Error::msg)?;
        let none = match aims.len() {
            1 => "No other clip of this track is equal to it",
            _ => "No two of these clips on one track are equal and not linked yet",
        };
        // Only looking finds out, and then nothing has gone wrong.
        let mut tried = self.now.session.clone();
        if tried.link_equal(&aims)? == 0 {
            let linked = |x: &Spot| tried.tracks[x.0].lane.linked_at(x.1);
            self.status = match aims.iter().any(linked) {
                true => "Every clip that is equal is linked already",
                false => none,
            }
            .into();
            return Ok(());
        }
        let mut n = 0;
        let link = |s: &mut Session| {
            n = s.link_equal(&aims)?;
            Ok(())
        };
        match aims[0].1 {
            Place::Slot(_) => self.grid_change("Equal clips linked", link)?,
            Place::Clip(_) => self.arrange_change("Equal clips linked", link)?,
        }
        self.status = said!(
            "{what} linked   •   An edit in one is an edit in all",
            what = arrange::count(n, "equal clip")
        );
        Ok(())
    }
    /// How a clip is linked, for its settings.
    pub(in crate::studio) fn link_text(&self, x: Spot) -> String {
        if self.clip_there(x).is_none() {
            return say("Choose").into();
        }
        let lane = &self.now.session.tracks[x.0].lane;
        match lane.links(x.1) {
            // Clips of an older project are linked without a mark of it.
            0 if lane.linked_at(x.1) => say("Linked").into(),
            0 => say("Its own").into(),
            n => told!("Linked, {number}", number = n + 1),
        }
    }

    // --------------------------------------------------------------- names

    /// Whether new clips get names.
    pub(in crate::studio) fn names_clips(&self) -> bool {
        self.prefs.set.names
    }
}

/// Name clips that were not there before a change of the arrangement. `old` is
/// the project ahead of it.
pub(in crate::studio) fn name_fresh(s: &mut Session, old: &Session, clips: &[(usize, usize)]) {
    let fresh = |&(i, j): &(usize, usize)| {
        let c = s.clip_at(i, Place::Clip(j))?;
        // Notes and audio beside each other are never one clip.
        let kind = s.tracks[i].kind(c);
        let there = |x: &session::Clip| x.start < c.end() && c.start < x.end();
        let same = |t: &session::Track, x: &session::Clip| !x.is_blank() && t.kind(x) == kind;
        let before = |t: &session::Track| t.lane.clips.iter().any(|x| same(t, x) && there(x));
        let known = old.tracks.get(i).is_some_and(before);
        (!known).then_some((i, Place::Clip(j)))
    };
    let new: Vec<Spot> = clips.iter().filter_map(fresh).collect();
    s.name_new(&new);
}
