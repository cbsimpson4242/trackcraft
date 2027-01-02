// SPDX-License-Identifier: GPL-3.0-or-later
//! The takes of the chosen slot in lanes below the grid. They are worked with
//! the keys and the swipes of the lanes in the arrangement, see `takes.rs`.
//! What is said here is only where a slot differs from a clip on the timeline.
use super::*;
use session::takes::Place;
use takes::{Lanes, LANE, SHOWN};

/// The line with the name of the slot above its lanes.
pub const TITLE: f32 = 20.;

/// Which of so many takes are in view, in lanes that are so high together.
pub fn shown(h: f32, takes: usize) -> usize {
    ((h / LANE) as usize).clamp(1, SHOWN).min(takes.max(1))
}
/// Room that the takes of the chosen slot get below a grid of this height.
pub fn room(h: f32, takes: usize) -> f32 {
    // One row of the grid stays whole above them, with its scene and settings.
    let grid = 16. + Layout::HEAD + Layout::BAR + Layout::CHIPS + crate::touch::room::or(28., 38.);
    let most = ((h * 0.5).min(h - grid) - TITLE) / LANE;
    TITLE + most.floor().clamp(1., shown(f32::MAX, takes) as f32) * LANE
}

impl Live {
    /// Where the clip of a slot is, in frames from its start, if it plays.
    pub fn within(&self, track: usize, slot: usize) -> Option<u64> {
        let on = self.sounding(track) == Some(slot);
        self.progress(track).filter(|_| on)
    }
}
impl Studio {
    /// Why nothing can be done with the takes of a slot now.
    pub(in crate::studio) fn slot_lanes_refusal(&self) -> Option<&'static str> {
        if self.capturing() || self.live.take.is_some() {
            return Some(commands::TAKING);
        }
        if self.live.head {
            return Some("Choose a slot first");
        }
        let (i, j) = (self.now.track, self.live.slot);
        match self.now.session.takes(i, Place::Slot(j)) {
            Ok(_) => None,
            Err(_) => Some("Record into this slot more than once first"),
        }
    }
    /// Show the takes of the slot below the grid and give them the keys, or
    /// hide them.
    pub(in crate::studio) fn slot_lanes_toggle(&mut self) -> Result<()> {
        if self.live.comp && self.live.lanes.focus {
            self.live.comp = false;
            return self.slot_lanes_leave();
        }
        if let Some(why) = self.slot_lanes_refusal() {
            // Those that are open can always be hidden.
            ensure!(std::mem::take(&mut self.live.comp), why);
            self.status = say("Takes hidden").into();
            return Ok(());
        }
        self.live.comp = true;
        self.slot_lanes_enter()
    }
    /// Give the lanes of the slot the keys.
    pub(in crate::studio) fn slot_lanes_enter(&mut self) -> Result<()> {
        let (i, j) = (self.now.track, self.live.slot);
        let t = self.now.session.takes(i, Place::Slot(j))?;
        let at = self.live.within(i, j).unwrap_or(0);
        let region = t.region_at(at.min(t.len - 1));
        let take = t.comp[region].take.map_or(0, usize::from);
        self.arrange.focus = false;
        self.inspector.focus = false;
        self.live.chip = None;
        let l = &mut self.live.lanes;
        (l.focus, l.region, l.take) = (true, region, take);
        self.lanes_tidy();
        self.lanes_say();
        Ok(())
    }
    pub(in crate::studio) fn slot_lanes_leave(&mut self) -> Result<()> {
        self.lanes_alone(None)?;
        self.live.lanes.focus = false;
        self.status = match self.live.comp {
            true => "Keys go to the slots",
            false => "Takes hidden",
        }
        .into();
        Ok(())
    }
    /// Sixteenths of a slot: the one nearest to a frame, or `d` of them on.
    pub(in crate::studio) fn slot_line(&self, at: f64, d: i32) -> u64 {
        let c = self.now.session.tracks.get(self.now.track);
        let c = c.and_then(|t| t.lane.slot(self.live.slot));
        let start = c.map_or(0, |c| c.start);
        let step = self.now.session.section(start).bpm_at(start).beat() / 4.;
        let k = at / step;
        let k = match d.signum() {
            0 => k.round(),
            1 => (k + 1e-3).floor() + d as f64,
            _ => (k - 1e-3).ceil() + d as f64,
        };
        (k.max(0.) * step).round() as u64
    }
    /// Where the lanes are drawn, and how much of the clip they show: all.
    pub(in crate::studio) fn slot_lanes_view(&self) -> Option<(f32, f32, u64, u64)> {
        let h = self.hits.iter().find(|h| h.action == Grid(Part::Lanes))?;
        let t = self.now.session.tracks.get(self.now.track)?;
        let c = t.lane.slot(self.live.slot)?;
        Some((h.x, h.w, 0, c.len.max(1)))
    }
    /// Takes that are in view at once.
    pub(in crate::studio) fn slot_lanes_shown(&self) -> usize {
        let h = self.hits.iter().find(|h| h.action == Grid(Part::Lanes));
        h.map_or(SHOWN, |h| shown(h.h, SHOWN))
    }
    pub(super) fn comp_press(&mut self, part: takes::Part, x: f32) -> Result<()> {
        let (takes::Part::Take(i, j, _) | takes::Part::Alone(i, j, _) | takes::Part::Mark(i, j, _)) =
            part
        else {
            return Ok(());
        };
        if (i, j) != (self.now.track, self.live.slot) {
            return Ok(());
        }
        self.live.chip = None;
        self.live.lanes.focus = true;
        self.lanes_press(part, x)
    }
    /// The project as it is heard while one take of a slot plays in place of
    /// its comp. It is never saved, printed or exported like this.
    pub(in crate::studio) fn slot_heard(&self) -> Result<Option<Session>> {
        let Some((i, j, k)) = self.live.lanes.alone else {
            return Ok(None);
        };
        let p = Place::Slot(j);
        let there = self.now.session.takes(i, p);
        if there.map_or(true, |t| k >= t.takes.len() || t.whole() == Some(k)) {
            return Ok(None);
        }
        let mut s = self.now.session.clone();
        s.edit_takes(i, p, |t| {
            t.choose(0, t.len, Some(k))?;
            Ok(vec![(0, t.len)])
        })?;
        Ok(Some(s))
    }
    /// The chosen slot has changed: its takes lie in the same lanes now.
    pub(super) fn slot_lanes_follow(&mut self) {
        let here = (self.now.track, self.live.slot);
        let l: &mut Lanes = &mut self.live.lanes;
        if l.alone.is_some_and(|a| (a.0, a.1) != here) {
            l.alone = None;
        }
        if l.focus && self.now.session.takes(here.0, Place::Slot(here.1)).is_err() {
            l.focus = false;
        }
    }
}
#[cfg(test)]
impl Studio {
    /// The launcher with three takes in a slot of the first audio track.
    pub(in crate::studio) fn slot_with_takes(&mut self) -> Result<()> {
        let s = &mut self.now.session;
        let i = s.tracks.iter().position(|t| !t.takes_notes() && t.media.frames >= 48_000);
        let i = i.context("No audio")?;
        let len = (s.tracks[i].media.frames / 2).min(48_000);
        let pass = |k: u64| session::takes::Pass {
            start: 0,
            len,
            take: session::takes::Take {
                from: Some(k * len / 2),
                file: "a.wav".into(),
                ..Default::default()
            },
            over: false,
        };
        s.put_slot(i, 0, None)?;
        s.lay_rounds(i, 0, &[pass(0), pass(1), pass(2)], Some(1), false)?;
        self.tab = Tab::Tools(9);
        self.arrange.focus = false;
        self.grid_focus(i, 0);
        Ok(())
    }
}
