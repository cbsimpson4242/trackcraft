// SPDX-License-Identifier: GPL-3.0-or-later
//! Slices of a zone as sounds of their own, and which of them a note plays.
//!
//! A slice is the zone again with less of the recording in it, so that every
//! way to play works on it. Slices are counted from one, in the order they are
//! heard; zero stands for the whole zone.
use super::{sampler::Zone, voices::Start};
use serde::{Deserialize, Serialize};
use std::ops::Deref;

/// What of a zone a note plays. Projects name these.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Pick {
    /// All of it, slices or not.
    #[default]
    Whole,
    /// The lowest key plays the first slice as it was recorded, the next key
    /// the second, and so on, over and over.
    Key,
    /// The softest notes play the first slice, the loudest the last.
    Velocity,
    /// A knob, wherever it is when the note begins.
    Knob,
    /// One after the other.
    Turn,
    /// Any, drawn from a seed.
    Random,
}
impl Pick {
    pub const ALL: [Self; 6] = [
        Self::Whole,
        Self::Key,
        Self::Velocity,
        Self::Knob,
        Self::Turn,
        Self::Random,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Whole => "Whole zone",
            Self::Key => "By key",
            Self::Velocity => "By velocity",
            Self::Knob => "By knob",
            Self::Turn => "In turn",
            Self::Random => "At random",
        }
    }
}
/// The slice that the knob chooses once the voice begins, since each voice can
/// have the knob elsewhere.
pub const KNOB: u16 = u16::MAX;
/// Cents of the highest key.
pub const HIGHEST: u16 = 12_700;

/// One slice, as far as it differs from its zone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    start: u64,
    end: u64,
    repeat: Option<(u64, u64)>,
    fade: u64,
    beats: f32,
    /// The key that plays it as it is, and cents on top of the zone's.
    root: u8,
    cents: i16,
}
/// Slices of a zone, whose places in the view are known.
pub fn parts(z: &Zone, cuts: &[i64]) -> Vec<Part> {
    if z.pick == Pick::Whole || cuts.len() < 2 {
        return vec![];
    }
    let len = (z.end - z.start) as i64;
    let ends = cuts[1..].iter().copied().chain([len]);
    let part = |(a, b): (i64, i64)| {
        let (start, end) = match z.turned {
            true => (z.end - b as u64, z.end - a as u64),
            false => (z.start + a as u64, z.start + b as u64),
        };
        let repeat = z.repeat.filter(|r| start <= r.0 && r.1 <= end);
        let room = repeat.map_or(0, |(a, b)| Zone::room(start, a, b));
        let tone = z.tone(start, end).filter(|_| z.tuned);
        let root = tone.map_or(z.root, |c| ((c + 50) / 100).min(127) as u8);
        Part {
            start,
            end,
            repeat,
            fade: z.fade.min(room),
            beats: z.beats * (b - a) as f32 / len as f32,
            root,
            cents: tone.map_or(0, |c| root as i16 * 100 - c as i16),
        }
    };
    cuts.iter().copied().zip(ends).map(part).collect()
}
/// A zone as a voice plays it. It is made while the sound plays, where nothing
/// may be put on the heap.
#[allow(clippy::large_enum_variant)]
pub enum Piece<'a> {
    Whole(&'a Zone),
    Part(Zone),
}
impl Deref for Piece<'_> {
    type Target = Zone;
    fn deref(&self) -> &Zone {
        match self {
            Self::Whole(z) => z,
            Self::Part(z) => z,
        }
    }
}
impl<'a> Piece<'a> {
    pub fn new(z: &'a Zone, part: Option<&Part>) -> Self {
        let Some(p) = part else {
            return Self::Whole(z);
        };
        // None of the empty lists takes memory of its own.
        Self::Part(Zone {
            name: String::new(),
            marks: vec![],
            tones: vec![],
            values: vec![],
            start: p.start,
            end: p.end,
            repeat: p.repeat,
            fade: p.fade,
            beats: p.beats,
            root: p.root,
            cents: z.cents + p.cents,
            ..*z
        })
    }
}
impl Zone {
    /// Pitch of most of what lies between two frames, in cents above key 0, if
    /// one was found.
    pub fn tone(&self, a: u64, b: u64) -> Option<u16> {
        let mut best = (0, 0);
        let first = self.tones.partition_point(|t| t.0 <= a).saturating_sub(1);
        for (i, t) in self.tones.iter().enumerate().skip(first) {
            if t.0 >= b {
                break;
            }
            let to = self.tones.get(i + 1).map_or(b, |n| n.0.min(b));
            let long = to.saturating_sub(t.0.max(a));
            if long > best.0 {
                best = (long, t.1);
            }
        }
        Some(best.1).filter(|c| *c > 0)
    }
    /// Frames of the file where each slice begins and ends, in the order they
    /// lie there.
    pub fn slices(&self) -> Vec<(u64, u64)> {
        let inside = |m: &&u64| self.start < **m && **m < self.end;
        let starts: Vec<u64> = std::iter::once(self.start)
            .chain(self.marks.iter().filter(inside).copied())
            .collect();
        let ends = starts[1..].iter().copied().chain([self.end]);
        starts.iter().copied().zip(ends).collect()
    }
    /// Which of `count` slices a note plays, from one. `place` is where the
    /// knob is, `turn` how often the zone was played before, and `draw` any
    /// number.
    pub fn choose(
        &self,
        count: usize,
        (key, velocity): (u8, u8),
        place: f32,
        (turn, draw): (u32, u32),
    ) -> u16 {
        if count == 0 {
            return 0;
        }
        let n = count as u32;
        let share = |i: u32, all: u32| (i * n / all.max(1)).min(n - 1);
        let i = match self.pick {
            Pick::Whole => return 0,
            Pick::Key => key.saturating_sub(self.low) as u32 % n,
            Pick::Velocity => {
                let all = self.loud.saturating_sub(self.soft) as u32 + 1;
                share(velocity.saturating_sub(self.soft) as u32, all)
            }
            Pick::Knob => ((place.clamp(0., 1.) * n as f32) as u32).min(n - 1),
            Pick::Turn => turn % n,
            // The upper bits are the better ones.
            Pick::Random => ((draw as u64 * n as u64) >> 32) as u32,
        };
        i as u16 + 1
    }
    /// Whether a key only stands for one of the slices, which then plays as it
    /// was recorded, or at the note closest to that.
    pub fn stays(&self, part: u16) -> bool {
        part > 0 && self.pick == Pick::Key
    }
}
/// The slice of a voice that begins now.
pub fn part_of(z: &Zone, count: usize, place: f32, s: &Start) -> u16 {
    match s.part {
        KNOB => z.choose(count, (s.key, 0), place, (0, 0)),
        n => n,
    }
}
