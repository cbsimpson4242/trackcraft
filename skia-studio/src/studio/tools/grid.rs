// SPDX-License-Identifier: GPL-3.0-or-later
//! Where things land: one grid for every editor, and the edges, markers and
//! the playhead beside it. Whether anything snaps at all is `Studio::snap`,
//! and Shift lets go of the grid for one gesture.
use super::*;
use crate::session::ranges::Step;

/// Pointer reach around edges, markers and the playhead.
const REACH: f64 = 8.;
/// Closest that lines of the grid that follows the zoom come to each other.
const ROOM: f64 = 9.;
/// The grid that every editor begins with, a sixteenth.
const USUAL: usize = 6;

/// Note values of the grid: ticks and a name. The first follows the zoom, and
/// the second is a bar in whatever meter.
pub const VALUES: [(u32, &str); 9] = [
    (0, "Auto"),
    (0, "Bar"),
    (1920, "1/1"),
    (960, "1/2"),
    (480, "1/4"),
    (240, "1/8"),
    (120, "1/16"),
    (60, "1/32"),
    (30, "1/64"),
];
/// How note values are divided: by a ratio of two numbers.
pub const DIVISIONS: [(u32, u32, &str, &str); 4] = [
    (1, 1, "", "Straight"),
    (2, 3, " T", "Triplet"),
    (3, 2, " D", "Dotted"),
    (4, 5, " Q", "Quintuplet"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Snap {
    /// Places in `VALUES` and `DIVISIONS`.
    pub value: usize,
    pub division: usize,
    /// Moves go by whole steps, and what lies beside the grid stays so.
    pub relative: bool,
    /// Edges of clips and events, and markers and the playhead, hold things too.
    pub edges: bool,
    pub marks: bool,
}
impl Default for Snap {
    fn default() -> Self {
        Self {
            value: USUAL,
            division: 0,
            relative: false,
            edges: false,
            marks: false,
        }
    }
}
impl Snap {
    /// Ticks of a value in this division. None for a bar.
    fn ticks(self, value: usize) -> Option<u32> {
        let (a, b, ..) = DIVISIONS[self.division];
        (value > 1).then(|| VALUES[value].0 * a / b)
    }
    /// The finest step with enough room, where a quarter note is `wide` pixels.
    pub fn step(self, wide: f64) -> Step {
        let beats = |t: u32| Step::Beats(t as f64 / session::PPQ as f64);
        match self.value {
            0 => {
                let fits = |t: &u32| *t as f64 / session::PPQ as f64 * wide >= ROOM;
                let mut all = (2..VALUES.len()).rev().filter_map(|v| self.ticks(v));
                all.find(fits).map_or(Step::Bar, beats)
            }
            v => self.ticks(v).map_or(Step::Bar, beats),
        }
    }
    pub fn name(self) -> String {
        match self.value {
            v @ 0..2 => say(VALUES[v].1).into(),
            v => told!("{what}{with}", what = VALUES[v].1, with = DIVISIONS[self.division].2),
        }
    }
}
/// The name of a step that was worked out from the zoom.
pub fn step_name(step: Step) -> String {
    let Step::Beats(b) = step else {
        return say("Bar").into();
    };
    let ticks = (b * session::PPQ as f64).round() as u32;
    let all = VALUES[2..].iter().flat_map(|v| {
        let of = |d: &(u32, u32, &str, &str)| (v.0 * d.0 / d.1, told!("{what}{with}", what = known(v.1), with = known(d.2)));
        DIVISIONS.iter().map(of)
    });
    let found = all.into_iter().find(|x| x.0 == ticks);
    found.map_or_else(|| told!("{b:.2} beats", b), |x| x.1)
}

/// Something that a key or a button changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    /// A finer or coarser value.
    Value(i32),
    Division(i32),
    Relative,
    Edges,
    Marks,
}

impl Studio {
    /// Pixels of a quarter note in the arrangement, near its left edge.
    fn quarter_wide(&self) -> f64 {
        let wide = self.ruler().map_or(960., |h| h.w.max(1.)) as f64;
        let quarter = self.now.session.stretch_of(self.start, 1.);
        quarter * wide / self.span.max(1) as f64
    }
    /// The step of the grid in the arrangement.
    pub fn snap_step(&self) -> Step {
        match self.hands.snap.value {
            0 => self.hands.snap.step(self.quarter_wide()),
            _ => self.hands.snap.step(0.),
        }
    }
    /// Quarter notes of it from a frame on.
    pub(in crate::studio) fn snap_beats(&self, at: u64) -> f64 {
        match self.snap_step() {
            Step::Beats(b) => b,
            step => step.quarters(tempo::at(&self.now.session.sections(), at)),
        }
    }
    pub fn snap_name(&self) -> String {
        match self.hands.snap.value {
            0 => told!("Auto {step_name}", step_name = step_name(self.snap_step())),
            _ => self.hands.snap.name(),
        }
    }
    pub fn snap_settings(&self) -> Snap {
        self.hands.snap
    }
    /// The nearest place in the arrangement that holds something.
    pub(in crate::studio) fn snap_to(&self, x: f64) -> u64 {
        let session = &self.now.session;
        let step = self.snap_step();
        let line = match step {
            // The grid that was always there.
            Step::Beats(b) if b == 0.25 => session.grid_line(x, b),
            _ => session.step_line(x, step),
        };
        self.held_near(x, line).min(MAX_FRAMES)
    }
    /// The same for something that was at `origin` and follows the pointer.
    pub(in crate::studio) fn snap_from(&self, origin: u64, x: f64) -> u64 {
        if !self.snap || self.tool_free() || !self.hands.snap.relative {
            return self.grid(x);
        }
        let to = self.now.session.step_from(origin, x, self.snap_step());
        self.held_near(x, to).min(MAX_FRAMES)
    }
    /// One step of the grid from a place, for the keys. What lies beside the
    /// grid goes to the next line first, unless the grid is relative.
    pub(in crate::studio) fn snap_beside(&self, at: u64, d: i32) -> u64 {
        let near = if d < 0 { at.max(1) - 1 } else { at };
        let step = self.now.session.stretch_of(near, self.snap_beats(near));
        let next = (at as f64 + d as f64 * step).max(0.);
        if self.snap && self.hands.snap.relative {
            return self.snap_from(at, next);
        }
        let line = self.grid(at as f64);
        match line.cmp(&at) {
            std::cmp::Ordering::Greater if d > 0 => line,
            std::cmp::Ordering::Less if d < 0 => line,
            _ => self.grid(next),
        }
    }
    /// One step of the grid from a place in a lane, for the keys. Whether
    /// anything snaps or not, they go from line to line.
    pub(in crate::studio) fn snap_line(&self, at: u64, d: i32) -> u64 {
        let s = &self.now.session;
        let near = if d < 0 { at.max(1) - 1 } else { at };
        let step = s.stretch_of(near, self.snap_beats(near));
        let next = (at as f64 + f64::from(d) * step).max(0.);
        if self.hands.snap.relative {
            return s.step_from(at, next, self.snap_step()).min(MAX_FRAMES);
        }
        let on = |x: f64| match self.snap_step() {
            Step::Beats(b) if b == 0.25 => s.grid_line(x, b),
            step => s.step_line(x, step),
        };
        let line = on(at as f64);
        match line.cmp(&at) {
            // The first step of something loose goes to the grid.
            std::cmp::Ordering::Greater if d > 0 => line,
            std::cmp::Ordering::Less if d < 0 => line,
            _ => on(next),
        }
        .min(MAX_FRAMES)
    }
    fn held_near(&self, x: f64, line: u64) -> u64 {
        let wide = self.ruler().map_or(960., |h| h.w.max(1.)) as f64;
        self.held_in(x, line, self.span as f64 / wide)
    }
    /// Whichever is closest: a line of the grid, or in reach of the pointer an
    /// edge, a marker or the playhead. `per` is the frames in a pixel.
    pub(in crate::studio) fn held_in(&self, x: f64, line: u64, per: f64) -> u64 {
        let snap = self.hands.snap;
        let marking = self.hands_mark_time();
        let edges = snap.edges || marking;
        if !edges && !snap.marks {
            return line;
        }
        let reach = REACH * per;
        let far = |at: u64| (at as f64 - x).abs();
        let mut best = (far(line), line);
        let mut see = |at: u64| {
            if far(at) <= reach && far(at) < best.0 {
                best = (far(at), at);
            }
        };
        // What moves now is not what it moves to.
        let s = match &self.drag {
            Some(d) => &d.base.session,
            None => &self.now.session,
        };
        if edges {
            let (from, to) = (x - reach, x + reach);
            for t in &s.tracks {
                for c in t.lane.clips.iter().filter(|c| !c.is_blank()) {
                    if (c.start as f64) > to || (c.end() as f64) < from {
                        continue;
                    }
                    see(c.start);
                    see(c.end());
                    // Events count from the content that the clip shows, and
                    // come again in every round of a loop.
                    let shown = c.offset..=c.offset + c.len;
                    let turn = c.reel.as_ref().and_then(|r| r.repeat);
                    let here = (x - c.start as f64).max(0.) as u64 + c.offset;
                    let rounds = turn.map_or(0..=0, |t| {
                        let n = t.round(here);
                        n.saturating_sub(1)..=n + 1
                    });
                    for n in rounds {
                        for e in c.events().unwrap_or(&[]) {
                            for at in [e.start, e.end()] {
                                let at = match turn {
                                    Some(t) if at > t.end() || n > 0 && at < t.from => continue,
                                    Some(t) => at + t.begins(n) - t.from,
                                    None => at,
                                };
                                if shown.contains(&at) {
                                    see(c.start + at - c.offset);
                                }
                            }
                        }
                    }
                }
            }
        }
        if edges && self.lane_in_use() {
            self.strand_hold_on((x - reach, x + reach), &mut see);
        }
        if snap.marks {
            s.cues.iter().for_each(|f| see(f.frame));
            let seeks = |d: &Drag| matches!(d.hit.action, Seek);
            if !self.drag.as_ref().is_some_and(seeks) {
                see(self.cursor);
            }
        }
        best.1
    }

    /// A lane with automation is what the pointer or the keys work in.
    fn lane_in_use(&self) -> bool {
        self.arrange.strands.how().is_some() || self.strands_ready()
    }

    /// Keep up with the zoom, and tell the piano roll what holds its notes.
    pub(in crate::studio) fn snap_tick(&mut self) {
        self.snap_share(false);
        self.views_tick();
        let snap = self.hands.snap;
        let area = self.roll_grid();
        let roll = &mut self.midi.roll;
        roll.hold.reach = REACH * roll.frame(area).span / area.w.max(1.) as f64;
        (roll.relative, roll.hold.edges, roll.hold.on) = (snap.relative, snap.edges, snap.marks);
    }

    // ----------------------------------------------------------- settings

    pub fn snap_turn(&mut self, turn: Turn) -> Result<()> {
        let snap = &mut self.hands.snap;
        let round = |at: usize, d: i32, n: usize| (at as i32 + d).rem_euclid(n as i32) as usize;
        match turn {
            Turn::Value(d) => {
                snap.value = (snap.value as i32 + d).clamp(0, VALUES.len() as i32 - 1) as usize;
            }
            Turn::Division(d) => {
                snap.division = round(snap.division, d, DIVISIONS.len());
                if snap.value == 1 {
                    // A bar has no divisions, so begin with the usual value.
                    snap.value = USUAL;
                }
            }
            Turn::Relative => snap.relative = !snap.relative,
            Turn::Edges => snap.edges = !snap.edges,
            Turn::Marks => snap.marks = !snap.marks,
        }
        let snap = *snap;
        self.status = match turn {
            Turn::Value(_) | Turn::Division(_) => {
                self.snap = true;
                said!("Grid {snap_name} in all editors", snap_name = self.snap_name())
            }
            Turn::Relative if snap.relative => say("Moves keep their distance from the grid").into(),
            Turn::Relative => say("Moves end on the grid").into(),
            Turn::Edges if snap.edges => say("Edges of clips and events hold what comes near").into(),
            Turn::Edges => say("Edges hold nothing").into(),
            Turn::Marks if snap.marks => say("Markers and the playhead hold what comes near").into(),
            Turn::Marks => say("Markers hold nothing").into(),
        };
        self.snap_share(true);
        Ok(())
    }
    /// Give the grid to the piano roll and the audio editor. One that follows
    /// the zoom goes by the zoom of each.
    pub(in crate::studio) fn snap_share(&mut self, chosen: bool) {
        let snap = self.hands.snap;
        if (snap.value != 0 && !chosen) || self.drag.is_some() {
            return;
        }
        let ticks = |step: Step, bar: f64| match step {
            Step::Bar => (bar * session::PPQ as f64).round() as u32,
            Step::Beats(b) => (b * session::PPQ as f64).round() as u32,
        };
        let meter = tempo::at(&self.now.session.sections(), self.cursor).measure();
        let area = self.roll_grid();
        let roll = &mut self.midi.roll;
        let f = roll.frame(area);
        let quarter = f.x(f.start + session::PPQ as f64) - f.x(f.start);
        let grid = ticks(snap.step(quarter as f64), meter).clamp(1, session::BAR);
        roll.grid = grid;
        self.midi.step = Some(grid);
        let same = |g: &(u32, &str)| g.0 == grid;
        self.midi.grid = midi::GRIDS.iter().position(same).unwrap_or(self.midi.grid);
        let quarter = self.now.session.stretch_of(self.cursor, 1.);
        let area = self.wave_area();
        let wide = quarter / self.wave.frame(area).span * area.w as f64;
        self.wave.grid_take(snap.step(wide).quarters_or(meter));
    }
    /// The piano roll or the audio editor chose a grid of its own keys. All the
    /// others follow.
    pub(in crate::studio) fn snap_follow(&mut self, ticks: u32) {
        let snap = &mut self.hands.snap;
        for value in 2..VALUES.len() {
            for division in 0..DIVISIONS.len() {
                let one = Snap {
                    value,
                    division,
                    ..*snap
                };
                if one.ticks(value) == Some(ticks) {
                    *snap = one;
                    return self.snap_share(true);
                }
            }
        }
    }
}
