// SPDX-License-Identifier: GPL-3.0-or-later
//! Modulation frame by frame.
//!
//! Modulators are worked out once in 16 frames, and what they move goes in a
//! straight line in between. The sound of a track or device can move some
//! settings as fast as it is. Its frames are kept as they are, and whoever
//! reads such a setting takes them times the amount of the route, which itself
//! moves as everything else does.
//!
//! `reach` knows the settings that can follow: those that are read on every
//! frame anyway, pitch, filter, level and place of the voices of the
//! instruments, and pitch, filter and level of some sound devices. All others
//! get the frame on each tick.
use crate::{
    audio::{
        automation::{Param, Place, Tone},
        instruments::Kind,
        sound,
    },
    session::Lane,
};
use std::{
    ops::Range,
    sync::atomic::{AtomicI64, AtomicU32, Ordering::Relaxed},
};

/// Where a setting takes in single frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// The line that everybody reads.
    Line,
    /// Each voice of the instrument: its pitch, filter, level or place.
    Pitch,
    Cutoff,
    Level,
    Pan,
    /// The place in the wavetable of one of its oscillators.
    Position(u8),
}
/// None for a setting that is only looked at on ticks. `lane` is the track, if
/// it belongs to one.
pub fn reach(lane: Option<&Lane>, to: &Param) -> Option<Reach> {
    match to {
        Param::Volume | Param::Balance | Param::Send(_) => Some(Reach::Line),
        Param::Room | Param::Gain | Param::Pan => lane.map(|_| Reach::Line),
        Param::Tremolo | Param::AutoPan => lane.map(|_| Reach::Line),
        Param::Instrument(Tone::SecondSine | Tone::PhaseMod) => lane.map(|_| Reach::Line),
        Param::Voice(Place::Tune) => lane.map(|_| Reach::Pitch),
        Param::Voice(Place::Gain) => lane.map(|_| Reach::Level),
        Param::Voice(Place::Pan) => lane.map(|_| Reach::Pan),
        Param::Patch { kind, id } if id == "filter.cutoff" => matches!(
            kind,
            Kind::Polysynth
                | Kind::Wavetable
                | Kind::Fm
                | Kind::Phase
                | Kind::Sampler
                | Kind::Drum
                | Kind::Parts
        )
        .then_some(Reach::Cutoff),
        Param::Patch { kind, id } => match (kind, id.as_str()) {
            (Kind::Wavetable, "osc1.position") => Some(Reach::Position(0)),
            (Kind::Wavetable, "osc2.position") => Some(Reach::Position(1)),
            (Kind::Parts, "wave.position") => Some(Reach::Position(0)),
            _ => None,
        },
        Param::Module { kind, param, .. } => sounds(*kind)
            .any(|n| n == *param as usize)
            .then_some(Reach::Line),
        _ => None,
    }
}
/// The settings of a sound device that follow on every frame, by position. A
/// device is here if it does nothing on a tick but look at its settings, so
/// that it can have as many ticks as frames. Older devices stay as they are,
/// since songs may have been made with them.
pub fn sounds(kind: sound::Kind) -> impl Iterator<Item = usize> {
    use sound::Kind::*;
    let names: &[&str] = match kind {
        Ladder => &["Cutoff", "Output"],
        FilterPair => &["Move both", "1 Cutoff", "2 Cutoff", "Output"],
        Emphasis => &["Frequency", "Gain", "Output"],
        Tilt => &["Tilt", "Pivot", "Output"],
        Isolator => &["Low", "Mid", "High", "Output"],
        PitchFollower => &["Interval", "Cents", "Output"],
        // Its pitch takes its time in any case.
        Comb => &["Feedback", "Output"],
        Contour => &["Output"],
        Blur => &["Feedback", "Output"],
        Offset => &["Left", "Right"],
        VoltOut => &["Value", "Offset"],
        Clipper => &[
            "Input",
            "Low ceiling",
            "Mid ceiling",
            "High ceiling",
            "Output",
        ],
        // Their frequencies glide from one place of the list to the next.
        Passive => &["Low boost", "Low cut", "Peak boost", "High cut", "Output"],
        Mids => &["Low boost", "Dip", "High boost", "Output"],
        _ => &[],
    };
    let specs = kind.specs().iter().enumerate();
    specs.filter_map(move |(i, s)| names.contains(&s.name).then_some(i))
}

/// What one voice adds on one frame: semitones, octaves of its filter, a factor
/// for its level, and how far it goes aside.
#[derive(Clone, Copy, Debug)]
pub struct Rush {
    pub pitch: f32,
    pub cutoff: f32,
    pub level: f32,
    pub pan: f32,
    /// Shares of the wavetables.
    pub position: [f32; 2],
}
impl Default for Rush {
    fn default() -> Self {
        Self {
            pitch: 0.,
            cutoff: 0.,
            level: 1.,
            pan: 0.,
            position: [0.; 2],
        }
    }
}

/// Those of these for a few frames in a row that a part of a voice takes in.
/// Nothing moves without them.
#[derive(Clone, Copy, Default)]
pub struct Rushes<'a> {
    pub pitch: Option<&'a [f32]>,
    pub cutoff: Option<&'a [f32]>,
    pub position: [Option<&'a [f32]>; 2],
}
/// Go through frames, as many at a time as are in the same place. Most of what
/// a voice does on a frame is getting ready for it.
#[inline(always)]
pub fn runs(all: Option<&[f32]>, frames: usize, mut f: impl FnMut(Range<usize>, Option<f32>)) {
    let Some(all) = all else {
        return f(0..frames, None);
    };
    let mut from = 0;
    while from < frames {
        let mut to = from + 1;
        while to < frames && all[to] == all[from] {
            to += 1;
        }
        f(from..to, Some(all[from]));
        from = to;
    }
}

/// The latest frames of every sound that moves something, by performance
/// frame. Its own track writes and reads them.
pub(super) struct Waves {
    cells: Box<[AtomicU32]>,
    lanes: usize,
    /// The first frame that was ever written, and the one behind the last.
    first: AtomicI64,
    end: AtomicI64,
}
impl Waves {
    pub fn new(lanes: usize, frames: usize) -> Self {
        let depth = if lanes == 0 {
            0
        } else {
            (frames + 4 * crate::audio::BLOCK).next_power_of_two()
        };
        Self {
            cells: (0..lanes * depth).map(|_| AtomicU32::new(0)).collect(),
            lanes,
            first: AtomicI64::new(0),
            end: AtomicI64::new(0),
        }
    }
    fn depth(&self) -> i64 {
        (self.cells.len() / self.lanes.max(1)) as i64
    }
    fn cell(&self, lane: usize, frame: i64) -> &AtomicU32 {
        let depth = self.depth();
        &self.cells[lane * depth as usize + (frame & (depth - 1)) as usize]
    }
    pub fn put(&self, lane: usize, frame: i64, x: f32) {
        self.cell(lane, frame).store(x.to_bits(), Relaxed);
    }
    /// Frames up to this one are there.
    pub fn done(&self, end: i64) {
        self.end.store(end, Relaxed);
    }
    pub fn begin(&self, first: i64) {
        self.first.store(first, Relaxed);
        self.end.store(first, Relaxed);
    }
    /// Time is counted anew and goes on at this frame. Whoever is late and looks
    /// back from there finds the last value in the lanes that `holds` names, and
    /// silence in all others.
    pub fn stand(&self, now: i64, holds: impl Fn(usize) -> bool) {
        let (end, first) = (self.end.load(Relaxed), now - self.depth() / 2);
        for lane in 0..self.lanes {
            let last = if holds(lane) { self.at(lane, end - 1) } else { 0. };
            (first..now).for_each(|frame| self.put(lane, frame, last));
        }
        self.first.store(first, Relaxed);
        self.end.store(now, Relaxed);
    }
    /// Silence where nothing is known.
    pub fn at(&self, lane: usize, frame: i64) -> f32 {
        let end = self.end.load(Relaxed);
        let first = self.first.load(Relaxed).max(end - self.depth());
        if frame < first || frame >= end {
            return 0.;
        }
        f32::from_bits(self.cell(lane, frame).load(Relaxed))
    }
    /// The same for a writer that says nothing about where it has come to.
    pub fn raw(&self, lane: usize, frame: i64) -> f32 {
        f32::from_bits(self.cell(lane, frame).load(Relaxed))
    }
    /// What was heard last stands for all that came before, where time is counted
    /// anew. The cells of both counts are the same ones, so nothing is moved.
    pub fn hold(&self, lane: usize, was: i64, now: i64) {
        let last = self.raw(lane, was - 1);
        (now - self.depth()..now).for_each(|frame| self.put(lane, frame, last));
    }
    pub fn wipe(&self, lane: usize) {
        (0..self.depth()).for_each(|frame| self.put(lane, frame, 0.));
    }
    /// All that both have room for, up to a frame.
    pub fn copy(&self, (to, end): (usize, i64), old: &Self, from: usize) {
        let first = end - self.depth().min(old.depth());
        (first..end).for_each(|frame| self.put(to, frame, old.raw(from, frame)));
    }
    /// Go on from another one, whose lanes are known by `from`.
    pub fn follow(&self, old: &Self, from: impl Fn(usize) -> Option<usize>) {
        if self.lanes == 0 || old.lanes == 0 {
            return;
        }
        let end = old.end.load(Relaxed);
        let first = old.first.load(Relaxed).max(end - old.depth());
        let first = first.max(end - self.depth());
        for lane in 0..self.lanes {
            let was = from(lane);
            for frame in first..end {
                self.put(lane, frame, was.map_or(0., |l| old.at(l, frame)));
            }
        }
        self.first.store(first, Relaxed);
        self.end.store(end, Relaxed);
    }
    /// Take the frames of one lane over, after `follow`.
    pub fn lend(&self, old: &Self, (to, from): (usize, usize)) {
        let (first, end) = (self.first.load(Relaxed), self.end.load(Relaxed));
        (first..end).for_each(|frame| self.put(to, frame, old.at(from, frame)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A track that is late reads what was written some time ago. Where time is
    /// counted anew, a wave that turns it down must not let go for that long.
    #[test]
    fn where_time_is_counted_anew_a_wave_keeps_its_last_value() {
        let waves = Waves::new(2, 2_048);
        waves.begin(0);
        for frame in 0..5_000 {
            waves.put(0, frame, -0.5 - frame as f32 * 1e-5);
            waves.put(1, frame, 1.);
        }
        waves.done(5_000);
        let last = waves.at(0, 4_999);
        for now in [70_000, 64] {
            waves.stand(now, |lane| lane == 0);
            for back in 1..=2_048 {
                assert_eq!((waves.at(0, now - back), waves.at(1, now - back)), (last, 0.), "{back}");
            }
            // Nothing is known of what is still to come.
            assert_eq!(waves.at(0, now), 0.);
            waves.put(0, now, -0.25);
            waves.put(1, now, 0.75);
            waves.done(now + 1);
            assert_eq!((waves.at(0, now), waves.at(0, now - 1), waves.at(1, now)), (-0.25, last, 0.75));
            waves.put(0, now, last);
        }
    }
    #[test]
    fn what_was_heard_last_stands_where_time_is_counted_anew() {
        let waves = Waves::new(2, 2_048);
        for frame in 0..9_000 {
            waves.put(0, frame, frame as f32);
            waves.put(1, frame, 7.);
        }
        waves.hold(0, 9_000, 100);
        for back in 1..=2_048 {
            assert_eq!((waves.raw(0, 100 - back), waves.raw(1, 100 - back)), (8_999., 7.), "{back}");
        }
    }
}
