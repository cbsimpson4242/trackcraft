// SPDX-License-Identifier: GPL-3.0-or-later
//! Random ranges of the points in the expression lane: every note that plays
//! throws each of them once, when it begins.
use super::*;
use crate::{
    session::expression::Lane,
    studio::{dice::chance, roll::feel::Way},
};

/// One step of a range by key.
pub fn range_step(lane: Lane) -> i16 {
    match lane {
        Lane::Pitch => 10,
        _ => 50,
    }
}
impl Roll {
    /// How far a point may land from its value, where points are at hand: in
    /// the lane, or on the notes with a pen.
    pub fn feel_wide(&self, note: usize, t: u16) -> i16 {
        self.wide_in(self.feel_lane().unwrap_or(Lane::Pitch), note, t)
    }
    /// The same for a lane, whether or not its points are at hand.
    pub fn wide_in(&self, lane: Lane, note: usize, t: u16) -> i16 {
        let own = self.feel_lane().unwrap_or(Lane::Pitch) == lane;
        if let Some(d) = self.feel.drafted(note).filter(|_| own) {
            return d.iter().find(|w| w.0 == t).map_or(0, |w| w.1);
        }
        let line = self.notes.get(note);
        let line = line.and_then(|n| n.expression.curves.line(lane));
        let at = line.and_then(|l| Some((l, l.points().iter().position(|p| p.0 == t)?)));
        at.map_or(0, |(l, i)| l.spread(i))
    }
    /// The ranges of the chosen points, while there are points at hand.
    pub fn feel_picked(&self) -> Option<Vec<i16>> {
        self.feel_lane()?;
        let all = self.feel_picks();
        Some(all.iter().map(|s| self.feel_wide(s.0, s.1)).collect())
    }
    /// Why ranges cannot be changed. `wants` some that are there.
    pub(super) fn feel_range_refusal(&self, wants: bool) -> Option<&'static str> {
        let picks = self.feel_picks();
        if !wants {
            return picks.is_empty().then_some("Choose a point first");
        }
        let lane = self.feel_lane().unwrap_or(Lane::Pitch);
        let shown = self.feel_notes();
        let some = |i: &usize| {
            let line = self.notes[*i].expression.curves.line(lane);
            line.is_some_and(|l| !l.spreads().is_empty())
        };
        (!shown.iter().any(some)).then_some(super::super::dice::NONE)
    }
    /// Other ranges for the chosen points: so far, or so much more.
    pub fn feel_spread(&mut self, (by, more): (i16, bool)) -> Result<Option<Edit>> {
        let lane = self.feel_lane().context("Show the expression lane first")?;
        let picks = self.feel_picks();
        ensure!(!picks.is_empty(), "Choose a point first");
        let set = |old: i16| {
            let to = if more { old.saturating_add(by) } else { by };
            to.clamp(0, lane.widest())
        };
        let mut notes = self.notes.clone();
        for i in self.feel_notes() {
            let points = self.feel_curve(i);
            let ranged = points.iter().map(|p| {
                let old = self.feel_wide(i, p.0);
                let on = picks.contains(&(i, p.0));
                (*p, if on { set(old) } else { old })
            });
            let ranged: Vec<_> = ranged.collect();
            if ranged.iter().any(|r| r.1 != self.feel_wide(i, r.0 .0)) {
                // A bend or a slide of the older kind becomes a curve first.
                notes[i].expression.draw(lane, points);
                let c = &mut notes[i].expression.curves;
                *c = c.with_ranges(lane, ranged);
            }
        }
        Ok(self.feel_edit(notes, "Random range"))
    }
    /// New dice for the notes whose curves are shown.
    pub(super) fn feel_dice(&mut self) -> Result<Option<Edit>> {
        let lane = self.feel_lane().context("Show the expression lane first")?;
        if let Some(why) = self.feel_range_refusal(true) {
            anyhow::bail!(why);
        }
        let mut notes = self.notes.clone();
        let chance = chance();
        for i in self.feel_notes() {
            let c = &mut notes[i].expression.curves;
            let old = c.dice(lane);
            let new = crate::audio::automation::dice::number(old, chance);
            *c = c.with_dice(lane, if new == 0 || new == old { old ^ 1 | 2 } else { new });
        }
        Ok(self.feel_edit(notes, "New dice"))
    }
    fn feel_edit(&self, notes: Vec<Note>, label: &str) -> Option<Edit> {
        (notes != self.notes).then(|| Edit {
            notes,
            picked: self.picked.clone(),
            bars: self.ticks / BAR,
            cursor: self.cursor,
            label: label.into(),
        })
    }
    pub(super) fn feel_range_key(&mut self, way: Way) -> Result<Option<Edit>> {
        let lane = self.feel_lane().context("Show the expression lane first")?;
        match way {
            Way::Range(0) => self.feel_spread((0, false)),
            Way::Range(d) => self.feel_spread((i16::from(d) * range_step(lane), true)),
            _ => self.feel_dice(),
        }
    }
}
