// SPDX-License-Identifier: GPL-3.0-or-later
//! The groove while its settings move along curves of the song.
//!
//! Notes lean on it in pairs of steps, and a pair stays what it is once it has
//! begun: the size of the steps is read where a pair of the largest ones
//! begins, every half bar of four, the amount where a pair of the steps in use
//! begins, and accents where a note is heard. So notes keep their order, no
//! step is shuffled halfway, and a change on a beat counts from that very beat
//! on. The pairs count from the start of the clip's notes, as they always did.
use super::*;
use crate::audio::automation::{dice::Pass as Throws, lilt::Beat, lilt::Lilt};

/// Where a pass lies in the song for the curves of the project.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Spot {
    pub song: Song,
    /// How far the performance is ahead of the timeline there. Every round of
    /// its loop throws random ranges anew.
    pub ahead: u64,
}
impl Spot {
    /// Of something that starts at this frame of the arrangement.
    pub fn at(start: i64) -> Self {
        Self {
            song: Song::new(start, None),
            ahead: 0,
        }
    }
    pub fn ahead(self, frames: u64) -> Self {
        Self {
            ahead: self.ahead + frames,
            ..self
        }
    }
}

/// The curves, and how to get from a tick to a frame of them.
#[derive(Clone, Debug)]
struct Moved {
    lines: Arc<Lilt>,
    /// Frames in a tick at the rate of files, and how the engine counts them.
    scale: f64,
    grid: Grid,
    flow: Option<Flow>,
    spot: Spot,
    /// First tape frame of the pass.
    from: u64,
}
impl Moved {
    fn look(&self, b: Beat, frame: u64) -> Option<f64> {
        let after = (frame + Groove::near(self.grid.rate())) as i64 - self.from as i64;
        let at = self.spot.song.frame(after);
        let round = (self.spot.song.at + after - at as i64).max(0) as u64;
        let pass = Throws::heard(self.spot.ahead + round, self.grid.rate());
        self.lines.at(b, at, pass)
    }
    /// The same at a tick that no groove has moved.
    fn at(&self, b: Beat, tick: f64) -> Option<f64> {
        let tick = tick.max(0.);
        let frame = match &self.flow {
            Some(f) => f.frame(tick),
            None => self.grid.to((tick * self.scale).round() as u64),
        };
        self.look(b, frame)
    }
}
/// The groove as one clip plays it.
#[derive(Clone, Debug)]
pub struct Lean {
    groove: Groove,
    moved: Option<Moved>,
}
impl Groove {
    /// Whoever changes something this shortly after a beat means the beat, as
    /// places are rounded in more than one way.
    const NEAR: u64 = 8;
    /// The same in frames of an engine.
    pub(crate) fn near(rate: Rate) -> u64 {
        rate.long(Self::NEAR)
    }
    /// A pair of the largest steps.
    const PAIR: f64 = 960.;
}
impl Lean {
    /// None if nothing of it would be heard. `scale` is frames in one tick,
    /// at the rate of files.
    pub(super) fn new(groove: Groove, lines: Option<&Arc<Lilt>>, scale: f64) -> Option<Self> {
        let moves = |b| lines.is_some_and(|l| l.moves(b));
        let some = groove.shuffle > 0 || groove.accent > 0;
        if !groove.on || !(some || moves(Beat::Shuffle) || moves(Beat::Accent)) {
            return None;
        }
        let moved = lines.map(|l| Moved {
            lines: l.clone(),
            scale,
            grid: Grid::default(),
            flow: None,
            spot: Spot::default(),
            from: 0,
        });
        Some(Self { groove, moved })
    }
    fn moves(&self, b: Beat) -> bool {
        self.moved.as_ref().is_some_and(|m| m.lines.moves(b))
    }
    pub(super) fn shuffles(&self) -> bool {
        self.groove.shuffle > 0 || self.moves(Beat::Shuffle)
    }
    pub(super) fn accents(&self) -> bool {
        self.groove.accent > 0 || self.moves(Beat::Accent)
    }
    pub(super) fn along(&self, flow: Option<&Flow>) -> Self {
        let mut out = self.clone();
        if let Some(m) = &mut out.moved {
            m.flow = flow.cloned();
        }
        out
    }
    /// For a pass whose tape frame `from` lies there.
    pub fn on(mut self, from: u64, spot: Spot, grid: Grid) -> Self {
        if let Some(m) = &mut self.moved {
            (m.from, m.spot, m.grid) = (from, spot, grid);
        }
        self
    }
    /// Half of the pair that a tick lies in, and how late its second step is.
    pub fn pair(&self, tick: f64) -> (f64, f64) {
        let still = (self.groove.rate as f64, self.groove.shuffle as f64 / 100.);
        let Some(m) = &self.moved else {
            return still;
        };
        let begin = |pair: f64| (tick / pair).floor() * pair;
        let step = m.at(Beat::Step, begin(Groove::PAIR));
        let step = step.map_or(still.0, |k| Groove::STEPS[(k as usize).min(3)].0 as f64);
        let share = m.at(Beat::Shuffle, begin(step * 2.));
        let most = Groove::MAX_SHUFFLE as f64 / 100.;
        (step, share.map_or(still.1, |s| s.clamp(0., most)))
    }
    /// Where a straight tick lands.
    pub fn shift(&self, tick: f64) -> f64 {
        let (half, share) = self.pair(tick);
        stretch(tick, half, share)
    }
    pub fn unshift(&self, tick: f64) -> f64 {
        // A pair begins and ends where it would without any shuffle.
        let (half, share) = self.pair(tick);
        unstretch(tick, half, share)
    }
    /// The velocity of a note that begins at a tick and is heard at a tape
    /// frame.
    pub(super) fn velocity(&self, tick: f64, frame: u64, velocity: u8) -> u8 {
        let g = &self.groove;
        let Some(m) = &self.moved else {
            return g.velocity(tick, velocity);
        };
        let every = m.look(Beat::Every, frame);
        let every = every.map_or(g.accent_rate, |k| Groove::ACCENTS[(k as usize).min(4)].0);
        let phase = m.look(Beat::Phase, frame).unwrap_or(g.phase as f64 / 100.);
        let amount = m.look(Beat::Accent, frame);
        let amount = amount.map_or(g.accent as f32, |a| (a * 100.) as f32);
        lift(tick / every as f64 - phase, amount, velocity)
    }
}
/// What an accent of `amount` percent makes of a velocity, by how many of the
/// distances between two of them have gone by.
pub(super) fn lift(turn: f64, amount: f32, velocity: u8) -> u8 {
    let wave = (turn * std::f64::consts::TAU).xcos() as f32;
    loud(velocity as f32 * (1. + wave * amount / 200.))
}
impl Session {
    /// The groove that a clip plays with, if any, where it lies now. A clip in
    /// a slot has it as it would be at the start of the song.
    pub fn lean(&self, t: &Track, c: &Clip) -> Option<Lean> {
        let straight = c.straight || t.lane.sequence.as_ref().is_some_and(|s| s.straight);
        if straight || !self.play.groove.on {
            return None;
        }
        let bpm = t.lane.sequence.as_ref().map_or(self.bpm, |s| s.bpm);
        let scale = Timing::pace(bpm);
        let lean = Lean::new(self.play.groove, Lilt::of(self).as_ref(), scale)?;
        let from = Spot::at(c.start as i64);
        Some(lean.along(c.flow.as_ref()).on(c.offset, from, c.grid))
    }
}
