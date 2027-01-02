// SPDX-License-Identifier: GPL-3.0-or-later
//! The automation page on an automation clip of the launcher. Such a clip has a
//! time of its own: the graph shows all of it, from its beginning to its end,
//! on a grid of the first tempo of the project, which slots are laid out at.
use super::*;
use crate::session::{launcher::sweeps::Rail, ranges::Step, Section};

/// The time of the clip on show, in frames from its beginning.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Whole {
    pub len: u64,
    /// What goes round, if anything does, and where a launch starts.
    pub round: Option<(u64, u64)>,
    pub entry: u64,
    /// What is heard now, or the place of the playhead in it.
    pub at: u64,
    /// The one tempo and meter that it is laid out at.
    pub map: Section,
}

impl Studio {
    /// Show the curves of an automation clip in a slot, and the list to choose
    /// a setting from if it has none.
    pub(in crate::studio) fn curve_of_slot(&mut self, rail: Rail, slot: usize) -> Result<()> {
        self.rail_focus(rail, slot);
        self.finish_write();
        if self.tab != Tab::Tools(10) {
            self.action(Action::Tab(Tab::Tools(10)))?;
        }
        (self.envelope.bus, self.envelope.clip, self.envelope.slot) = (None, false, true);
        self.envelope.selected.clear();
        self.envelope.finder = None;
        self.envelope.focus = None;
        let first = self.now.session.sweep(rail, slot);
        let first = first.and_then(|x| x.named().next()).cloned();
        match first {
            Some(p) => {
                self.curve_select(p);
                self.status = say("Curves of this automation clip   •   Click adds a point").into();
            }
            None => self.finder_open(),
        }
        Ok(())
    }
    /// Whether the page shows an automation clip of the launcher.
    pub(in crate::studio) fn curve_slot(&self) -> Option<(Rail, usize)> {
        match self.curve_owner() {
            Owner::Slot(rail, j) => Some((rail, j)),
            _ => None,
        }
    }
    pub(in crate::studio) fn curve_whole(&self) -> Option<Whole> {
        let (rail, j) = self.curve_slot()?;
        let s = &self.now.session;
        let clip = s.sweep(rail, j)?.clip((s.bpm, s.rate));
        let row = rail.number();
        let heard = self.live.progress(row);
        let heard = heard.filter(|_| self.live.sounding(row) == Some(j));
        let first = s.section(0);
        Some(Whole {
            len: clip.len,
            round: clip.cue().looped.then(|| clip.loop_range()),
            entry: clip.cue().entry.min(clip.len),
            at: heard.unwrap_or(self.cursor % clip.len.max(1)).min(clip.len),
            map: Section {
                bpm: s.bpm,
                to: s.bpm,
                meter: first.meter,
                under: first.under,
                ..Section::START
            },
        })
    }
    /// The first frame that the graph shows, and how many of them.
    pub(in crate::studio) fn curve_view(&self) -> (u64, u64) {
        match self.curve_whole() {
            Some(w) => (0, w.len.max(1)),
            None => (self.start, self.span.max(1)),
        }
    }
    /// Where keys put something.
    pub(super) fn curve_cursor(&self) -> u64 {
        self.curve_whole().map_or(self.cursor, |w| w.at)
    }
    /// The last place that a point can have.
    pub(in crate::studio) fn curve_end(&self) -> u64 {
        match self.curve_whole() {
            Some(w) => w.len,
            None => self.now.session.end(),
        }
    }
    fn curve_step(&self, w: &Whole) -> Step {
        let wide = self.ruler().map_or(960., |h| h.w.max(1.)) as f64;
        match self.hands.snap.value {
            0 => {
                let quarters = tempo::beat(&[w.map], w.len as f64).max(1e-6);
                self.hands.snap.step(wide / quarters)
            }
            _ => self.hands.snap.step(0.),
        }
    }
    /// The nearest place that the pointer can put something.
    pub(super) fn curve_grid(&self, frame: f64) -> u64 {
        let Some(w) = self.curve_whole() else {
            return self.grid(frame);
        };
        let x = frame.clamp(0., w.len as f64);
        if !self.snap || self.tool_free() {
            return x.round() as u64;
        }
        let map = [w.map];
        let (bar, by) = (w.map.measure(), self.curve_step(&w).quarters(&w.map));
        let at = tempo::beat(&map, x);
        // The grid begins again with every bar.
        let from = (at / bar + 1e-9).floor() * bar;
        let next = from + bar;
        let line = (from + ((at - from) / by).round() * by).min(next);
        let line = if next - at < (line - at).abs() { next } else { line };
        tempo::frame(&map, line).min(w.len)
    }
    /// The lines of that grid between two places.
    pub(super) fn curve_lines(&self, (a, b): (u64, u64)) -> Vec<u64> {
        let Some(w) = self.curve_whole() else {
            return self.now.session.step_lines((a, b), self.snap_step());
        };
        let map = [w.map];
        let (bar, by) = (w.map.measure(), self.curve_step(&w).quarters(&w.map));
        let per = (bar / by - 1e-6).ceil().max(1.) as u64;
        let first = (tempo::beat(&map, a as f64) / bar).floor() as u64;
        let lines = (first..).flat_map(|n| {
            (0..per).map(move |k| tempo::frame(&map, n as f64 * bar + k as f64 * by))
        });
        lines
            .skip_while(|t| *t <= a)
            .take_while(|t| *t < b)
            .take(crate::session::ranges::MOST_CUTS)
            .collect()
    }
    /// Frames from a place on that so many quarters last.
    pub(super) fn curve_wide(&self, at: u64, quarters: f64) -> f64 {
        match self.curve_whole() {
            Some(w) => tempo::frame(&[w.map], quarters) as f64,
            None => self.now.session.stretch_of(at, quarters),
        }
    }
    pub(super) fn curve_map(&self) -> Vec<Section> {
        match self.curve_whole() {
            Some(w) => vec![w.map],
            None => self.now.session.sections(),
        }
    }
    /// One undo step for what was done to the shown curves. A performance goes
    /// on with those of a slot, and hears them as it hears other edits of it.
    pub(super) fn curve_commit(&mut self, base: Revision) {
        match self.live.running && self.curve_slot().is_some() {
            true => self.commit_step(base),
            false => self.commit(base),
        }
    }
    /// Let a performance hear other curves of a slot.
    pub(super) fn curve_settle(&mut self) -> Result<()> {
        match self.curve_slot() {
            Some(_) if self.play.is_some() => self.rebuild(),
            _ => Ok(()),
        }
    }
    /// Hands go on writing while curves of a slot are edited.
    pub(super) fn curve_hands_off(&mut self) {
        if !self.live.running || self.curve_slot().is_none() {
            self.finish_write();
        }
    }
}
