// SPDX-License-Identifier: GPL-3.0-or-later
//! Note effects, per-note operators and groove.
//!
//! One engine turns the notes of a sequence into the notes an instrument
//! plays. It takes and returns events in time order and never looks ahead, so
//! the same code serves the built-in instruments, hosted and modular
//! instruments, sampled renders and live MIDI input.
//!
//! A `Pass` is one play of a clip's window. Everything in it follows from the
//! sequence, the seeds and the number of plays before it, never from what the
//! transport did earlier. Playback, export, stems, bounces and a playhead that
//! lands in the middle therefore agree on every note.
use super::flow::Flow;
use super::sequence::{Expression, Note, Sequence, BAR, PPQ, STEP};
use super::{control::Book, key::in_scale, tempo::QUARTER, *};
use std::{
    cmp::Reverse,
    collections::BinaryHeap,
    sync::atomic::{AtomicU64, Ordering::Relaxed},
};

mod chords;
mod grid;
mod hits;
mod more;
mod moves;
mod moving;
mod pass;
mod patch;
mod shade;
mod tuning;
pub use chords::{source, Chords};
pub use grid::steps;
pub use more::Board;
#[allow(unused_imports)] // Classic has no page for steps.
pub use moving::{Dial, Look, Moving, What, FIELDS, PATTERN};
use moving::{Dials, Reading};
pub use pass::Pass;
use pass::Setup;
pub use patch::Program;
use patch::Speaker;
pub use shade::Shade;
pub use tuning::{pitch_of, ScaleFile, FILE, NOTES, OWN, TUNINGS};
// Classic has no pages for these.
#[allow(unused_imports)]
pub use {
    hits::{hits, Hit},
    moves::bend_of,
    tuning::{pitch_from, preset, root_of, twelve},
};

/// Musical time in the engine, in `SUB`ths of a tick from the first note.
pub type Time = i64;
pub const SUB: Time = 64;
/// Engine time in one quarter note.
pub const PPQ_TIME: Time = PPQ as Time * SUB;
pub const MAX_DEVICES: usize = 32;
pub const STEPS: usize = 16;
/// Steps of the longest pattern.
pub const LONG: usize = 64;
const VALUES: usize = 17;
/// Events one device may keep waiting, and notes it may hold.
const QUEUE: usize = 4096;
const HELD: usize = 512;
/// Notes one device may start at the same instant.
const BURST: usize = 512;
/// Attacks this close together belong to one chord.
const CHORD: Time = 24 * SUB;

/// Lengths that fit the beat, shortest first.
pub const RATES: [(u32, &str); 20] = [
    (30, "1/64"),
    (40, "1/32 T"),
    (60, "1/32"),
    (80, "1/16 T"),
    (90, "1/32 D"),
    (120, "1/16"),
    (160, "1/8 T"),
    (180, "1/16 D"),
    (240, "1/8"),
    (320, "1/4 T"),
    (360, "1/8 D"),
    (480, "1/4"),
    (640, "1/2 T"),
    (720, "1/4 D"),
    (960, "1/2"),
    (1440, "1/2 D"),
    (BAR, "1 bar"),
    (BAR * 2, "2 bars"),
    (BAR * 4, "4 bars"),
    (BAR * 8, "8 bars"),
];
const SIXTEENTH: i16 = 5;
const EIGHTH: i16 = 8;
/// Slowest rate for repeating devices, one bar.
const SLOWEST: i16 = 16;

const KEYS: [&str; 12] = key::SHARPS;
/// The scales that projects could name before they had keys.
#[cfg(test)]
const SCALES: [(&str, u16); 14] = {
    let mut out = [("", 0); 14];
    let mut i = 0;
    while i < 14 {
        out[i] = (key::SCALES[i].short, key::SCALES[i].steps);
        i += 1;
    }
    out
};
const SCALE_NAMES: [&str; key::SCALES.len()] = key::SHORT;
/// Setting of the scale effect that takes the key of the project, and that of
/// the random pitches.
pub const FOLLOW: usize = 3;
const RANDOM_FOLLOW: usize = 6;
/// Where a device takes a key from.
const FROM: &[&str] = &["This effect", "Project"];
/// Keys by the time from which they hold.
type Keys = Arc<[(Time, Option<key::Key>)]>;

/// Mixes two numbers into one that looks random and always comes out the same.
pub fn hash(a: u64, b: u64) -> u64 {
    let mut x = a.rotate_left(23) ^ b.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ x >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ x >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ x >> 31
}
/// An even pick from `0..n`.
fn below(h: u64, n: u64) -> u64 {
    ((h >> 32) * n) >> 32
}
/// Level at `f` of the way through a run that fades in or out by `r` percent.
fn ramp(r: i16, f: f32) -> f32 {
    let r = r as f32 / 100.;
    if r < 0. {
        1. + r * f
    } else {
        1. - r * (1. - f)
    }
}
fn loud(v: f32) -> u8 {
    v.round().clamp(1., 127.) as u8
}

// -------------------------------------------------------------- operators

/// Which plays of a note are heard.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum Occurrence {
    #[default]
    Always,
    /// Only the first play of a loop, or every play but the first.
    First,
    NotFirst,
    /// Only while the project plays a fill, or only outside fills.
    Fill,
    NotFill,
    /// Only if the notes before it in this play were heard, or were not.
    Previous,
    NotPrevious,
}
impl Occurrence {
    pub const ALL: [Self; 7] = [
        Self::Always,
        Self::First,
        Self::NotFirst,
        Self::Fill,
        Self::NotFill,
        Self::Previous,
        Self::NotPrevious,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Always => "Always",
            Self::First => "First play",
            Self::NotFirst => "Not first",
            Self::Fill => "On fill",
            Self::NotFill => "No fill",
            Self::Previous => "Prev played",
            Self::NotPrevious => "Prev silent",
        }
    }
}

/// Playback conditions stored on one note.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Operators {
    pub mute: bool,
    /// Percent.
    pub chance: u8,
    /// Attacks that share the length of the note.
    pub repeats: u8,
    /// Above zero the attacks speed up, below zero they slow down.
    pub curve: i8,
    /// Above zero the attacks grow louder, below zero they fade.
    pub ramp: i8,
    pub occurrence: Occurrence,
    /// Loops in one recurrence, and a bit for each one that plays.
    pub cycles: u8,
    pub mask: u8,
    /// Ticks from one attack to the next, in place of a number of them. Zero
    /// for that.
    #[serde(skip_serializing_if = "steady")]
    pub rate: u16,
    /// The clip that the note belongs to while a roll shows several of them.
    /// Zero, and never saved, anywhere else.
    #[serde(skip)]
    pub layer: u16,
}
fn steady(rate: &u16) -> bool {
    *rate == 0
}
impl Default for Operators {
    fn default() -> Self {
        Self {
            mute: false,
            chance: 100,
            repeats: 1,
            curve: 0,
            ramp: 0,
            occurrence: Occurrence::Always,
            cycles: 1,
            mask: u8::MAX,
            rate: 0,
            layer: 0,
        }
    }
}
impl Operators {
    pub const MAX_REPEATS: u8 = 32;
    /// Most attacks that a rate makes. The last of them lasts to the end.
    pub const MAX_RATED: u16 = 256;
    pub fn is_default(&self) -> bool {
        let layer = self.layer;
        *self
            == Self {
                layer,
                ..Self::default()
            }
    }
    pub(super) fn valid(&self) -> bool {
        self.chance <= 100
            && (1..=Self::MAX_REPEATS).contains(&self.repeats)
            && self.curve.unsigned_abs() <= 100
            && self.ramp.unsigned_abs() <= 100
            && (1..=8).contains(&self.cycles)
            && (self.rate == 0 || RATES.iter().any(|r| r.0 == self.rate as u32))
    }
    /// Whether play number `cycle` is one of the chosen ones.
    pub fn recurs(&self, cycle: u32) -> bool {
        self.mask >> (cycle % self.cycles.max(1) as u32) & 1 != 0
    }
    /// Where attack `i` of the repeats begins, as a share of the note.
    pub fn share(&self, i: u8) -> f64 {
        self.bent(i as f64 / self.repeats.max(1) as f64)
    }
    fn bent(&self, x: f64) -> f64 {
        x.powf(2f64.powf(-(self.curve as f64) / 50.))
    }
    /// How many attacks something of so many ticks has.
    pub fn attacks(&self, ticks: f64) -> u16 {
        match self.rate {
            0 => self.repeats.max(1) as u16,
            // What rounding adds to a length is not another one.
            rate => ((ticks / rate as f64 - 1e-3).ceil() as u16).clamp(1, Self::MAX_RATED),
        }
    }
    /// Go through the attacks of something that lasts `ticks`, or `len` in the
    /// unit it is asked for. `place` says where a share of it is. Every attack
    /// comes with its start, its end and its level.
    pub fn each_attack(
        &self,
        ticks: f64,
        len: i64,
        place: impl Fn(f64) -> i64,
        mut f: impl FnMut(u16, (i64, i64), f32),
    ) {
        let count = self.attacks(ticks);
        if count <= 1 {
            return f(0, (0, len), 1.);
        }
        let share = |i: u16| match self.rate {
            0 => self.share(i as u8),
            _ if i == count => 1.,
            rate => self.bent((i as f64 * rate as f64 / ticks).min(1.)),
        };
        let mut from = 0;
        for i in 0..count {
            let left = (count - 1 - i) as i64;
            let to = place(share(i + 1)).clamp(from + 1, (len - left).max(from + 1));
            let level = ramp(self.ramp as i16, i as f32 / (count - 1) as f32);
            f(i, (from, to), level);
            from = to;
        }
    }
    /// Whether one that random choices know as `id` plays in a pass, which has
    /// a seed and a number. `previous` and `fill` are only asked if it matters.
    pub fn plays(
        &self,
        (seed, cycle): (u64, u32),
        id: u64,
        previous: impl FnOnce() -> bool,
        fill: impl FnOnce() -> bool,
    ) -> bool {
        below(hash(hash(seed, 0xC4A2), id), 100) < self.chance as u64
            && self.recurs(cycle)
            && match self.occurrence {
                Occurrence::Always => true,
                Occurrence::First => cycle == 0,
                Occurrence::NotFirst => cycle > 0,
                Occurrence::Fill => fill(),
                Occurrence::NotFill => !fill(),
                Occurrence::Previous => previous(),
                Occurrence::NotPrevious => !previous(),
            }
    }
    /// Short text for each operator in use.
    pub fn summary(&self) -> String {
        let mut out: Vec<String> = vec![];
        if self.mute {
            out.push("Muted".into());
        }
        if self.chance < 100 {
            out.push(format!("{}%", self.chance));
        }
        if let Some(rate) = RATES.iter().find(|r| self.rate > 0 && r.0 == self.rate as u32) {
            out.push(format!("every {}", rate.1));
        } else if self.repeats > 1 {
            out.push(format!("x{}", self.repeats));
        }
        if self.occurrence != Occurrence::Always {
            out.push(self.occurrence.name().into());
        }
        if self.cycles > 1 && (0..self.cycles as u32).any(|i| !self.recurs(i)) {
            let on: Vec<_> = (0..self.cycles as u32)
                .filter(|i| self.recurs(*i))
                .map(|i| (i + 1).to_string())
                .collect();
            let on = if on.is_empty() {
                "0".into()
            } else {
                on.join("+")
            };
            out.push(format!("{on}/{}", self.cycles));
        }
        out.join(", ")
    }
}

// ----------------------------------------------------------------- groove

/// Swing and accents over the whole project, added while notes play.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Groove {
    pub on: bool,
    /// How late every second step is, in percent of a step.
    pub shuffle: u8,
    /// Ticks in one step.
    pub rate: u32,
    /// How far accents raise and lower velocity, in percent.
    pub accent: u8,
    /// Ticks between accents, and how far the first one is moved, in percent.
    pub accent_rate: u32,
    pub phase: u8,
}
impl Default for Groove {
    fn default() -> Self {
        Self {
            on: false,
            shuffle: 33,
            rate: STEP,
            accent: 0,
            accent_rate: PPQ,
            phase: 0,
        }
    }
}
impl Groove {
    pub const MAX_SHUFFLE: u8 = 75;
    pub const STEPS: [(u32, &'static str); 4] =
        [(60, "1/32"), (120, "1/16"), (240, "1/8"), (480, "1/4")];
    pub const ACCENTS: [(u32, &'static str); 5] = [
        (120, "1/16"),
        (240, "1/8"),
        (480, "1/4"),
        (960, "1/2"),
        (BAR, "1 bar"),
    ];
    fn valid(&self) -> bool {
        self.shuffle <= Self::MAX_SHUFFLE
            && self.accent <= 100
            && self.phase < 100
            && Self::STEPS.iter().any(|x| x.0 == self.rate)
            && Self::ACCENTS.iter().any(|x| x.0 == self.accent_rate)
    }
    fn audible(&self) -> bool {
        self.on && (self.shuffle > 0 || self.accent > 0)
    }
    /// Where a straight tick lands.
    pub fn shift(&self, tick: f64) -> f64 {
        stretch(tick, self.rate as f64, self.shuffle as f64 / 100.)
    }
    pub fn unshift(&self, tick: f64) -> f64 {
        unstretch(tick, self.rate as f64, self.shuffle as f64 / 100.)
    }
    fn velocity(&self, tick: f64, velocity: u8) -> u8 {
        let turn = tick / self.accent_rate as f64 - self.phase as f64 / 100.;
        let wave = (turn * std::f64::consts::TAU).cos() as f32;
        loud(velocity as f32 * (1. + wave * self.accent as f32 / 200.))
    }
}

/// Delay every second step of `half` ticks by a share `s` of a step. Time
/// between the steps stretches with them, so notes keep their order.
pub(super) fn stretch(t: f64, half: f64, s: f64) -> f64 {
    let base = (t / (half * 2.)).floor() * half * 2.;
    let p = t - base;
    base + if p < half {
        p * (1. + s)
    } else {
        half * (1. + s) + (p - half) * (1. - s)
    }
}
pub(super) fn unstretch(t: f64, half: f64, s: f64) -> f64 {
    let base = (t / (half * 2.)).floor() * half * 2.;
    let p = t - base;
    let late = half * (1. + s);
    base + if p < late {
        p / (1. + s)
    } else {
        half + (p - late) / (1. - s)
    }
}

/// Playback settings shared by every note track.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Play {
    /// Start of every random choice in the project.
    pub seed: u32,
    /// When notes marked for fills play: 0 never, 1 always, otherwise in the
    /// last of every so many bars.
    pub fill: u8,
    pub groove: Groove,
}
impl Play {
    pub const FILLS: [(u8, &'static str); 6] = [
        (0, "Off"),
        (1, "On"),
        (2, "Bar 2 of 2"),
        (4, "Bar 4 of 4"),
        (8, "Bar 8 of 8"),
        (16, "Bar 16 of 16"),
    ];
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
    pub(super) fn valid(&self) -> bool {
        self.groove.valid() && Self::FILLS.iter().any(|f| f.0 == self.fill)
    }
    /// The groove a clip plays with, if any.
    pub fn groove_of(&self, t: &Track, c: &Clip) -> Option<Groove> {
        let straight = c.straight || t.lane.sequence.as_ref().is_some_and(|s| s.straight);
        Some(self.groove).filter(|g| g.audible() && !straight)
    }
    pub(super) fn fills(&self, sections: &[Section], frame: u64) -> bool {
        if self.fill < 2 {
            return self.fill == 1;
        }
        // A frame late, as attacks are rounded.
        let bar = tempo::at(sections, frame).count(frame + 1).0;
        bar.is_multiple_of(self.fill as u64)
    }
}

// ------------------------------------------------------------- the device list

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Arpeggiator,
    Chord,
    Echo,
    Repeats,
    Transpose,
    Scale,
    Velocity,
    Humanize,
    Length,
    Latch,
    Strum,
    Filter,
    Random,
    Bend,
    Bounce,
    Reflect,
    Quantize,
    StepPlayer,
    ChordFit,
    NoteMap,
    Retune,
    Delay,
    ChannelFilter,
    ChannelMap,
    /// A modular patch that takes notes and gives other ones.
    Patch,
}

/// How a value reads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Show {
    Number,
    Signed,
    Percent,
    Milliseconds,
    Rate,
    Key,
    Choice(&'static [&'static str]),
    /// A number whose zero has a name.
    Named(&'static str),
    /// Tenths of a cent.
    Tenths,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spec {
    pub name: &'static str,
    pub min: i16,
    pub max: i16,
    pub default: i16,
    pub step: i16,
    show: Show,
}
impl Spec {
    pub fn show(&self, value: i16) -> String {
        match self.show {
            Show::Number => value.to_string(),
            Show::Signed if value == 0 => "0".into(),
            Show::Signed => format!("{value:+}"),
            Show::Percent => format!("{value}%"),
            Show::Milliseconds => format!("{value} ms"),
            Show::Rate => RATES[value as usize % RATES.len()].1.into(),
            Show::Key => format!("{}{}", KEYS[value as usize % 12], value / 12 - 1),
            Show::Choice(all) => all[value as usize % all.len()].into(),
            Show::Named(zero) if value == 0 => zero.into(),
            Show::Named(_) => value.to_string(),
            Show::Tenths if value == 0 => "0 c".into(),
            Show::Tenths => format!("{:+.1} c", value as f32 / 10.),
        }
    }
    /// One click up or down. Lists wrap, numbers stop at their ends.
    pub fn turn(&self, value: i16, d: i32) -> i16 {
        let (low, high) = (self.min as i32, self.max as i32);
        let next = value as i32 + d.signum() * self.step as i32;
        (match self.show {
            Show::Choice(_) => (next - low).rem_euclid(high - low + 1) + low,
            _ => next.clamp(low, high),
        }) as i16
    }
}
const fn spec(
    name: &'static str,
    (min, max): (i16, i16),
    default: i16,
    step: i16,
    show: Show,
) -> Spec {
    Spec {
        name,
        min,
        max,
        default,
        step,
        show,
    }
}
const fn choice(name: &'static str, all: &'static [&'static str]) -> Spec {
    spec(name, (0, all.len() as i16 - 1), 0, 1, Show::Choice(all))
}
const fn rate(name: &'static str, max: i16, default: i16) -> Spec {
    spec(name, (0, max), default, 1, Show::Rate)
}
const fn pitch(name: &'static str, limit: i16, default: i16) -> Spec {
    spec(name, (-limit, limit), default, 1, Show::Signed)
}
const fn percent(name: &'static str, range: (i16, i16), default: i16) -> Spec {
    spec(name, range, default, 5, Show::Percent)
}
const OFF_ON: &[&str] = &["Off", "On"];

pub mod arp {
    pub const MODE: usize = 0;
    pub const RATE: usize = 1;
    pub const GATE: usize = 2;
    pub const OCTAVES: usize = 3;
    pub const HOLD: usize = 4;
    pub const START: usize = 5;
    pub const LENGTH: usize = 6;
}

impl Kind {
    pub const ALL: [Self; 25] = [
        Self::Arpeggiator,
        Self::Chord,
        Self::Echo,
        Self::Repeats,
        Self::Transpose,
        Self::Scale,
        Self::Velocity,
        Self::Humanize,
        Self::Length,
        Self::Latch,
        Self::Strum,
        Self::Filter,
        Self::Random,
        Self::Bend,
        Self::Bounce,
        Self::Reflect,
        Self::Quantize,
        Self::StepPlayer,
        Self::ChordFit,
        Self::NoteMap,
        Self::Retune,
        Self::Delay,
        Self::ChannelFilter,
        Self::ChannelMap,
        Self::Patch,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Arpeggiator => "Arpeggiator",
            Self::Chord => "Multi-note",
            Self::Echo => "Note echo",
            Self::Repeats => "Note repeats",
            Self::Transpose => "Transpose",
            Self::Scale => "Key / scale",
            Self::Velocity => "Velocity",
            Self::Humanize => "Humanize",
            Self::Length => "Note length",
            Self::Latch => "Latch",
            Self::Strum => "Strum",
            Self::Filter => "Note filter",
            Self::Random => "Random pitch",
            Self::Bend => "Bend in",
            Self::Bounce => "Bounce",
            Self::Reflect => "Room ball",
            Self::Quantize => "Quantize",
            Self::StepPlayer => "Step player",
            Self::ChordFit => "Fit to chord",
            Self::NoteMap => "Note map",
            Self::Retune => "Retune",
            Self::Delay => "Note delay",
            Self::ChannelFilter => "Channels",
            Self::ChannelMap => "To channel",
            Self::Patch => "Note patch",
        }
    }
    pub fn specs(self) -> &'static [Spec] {
        const VOICE: (i16, i16) = (0, 200);
        match self {
            Self::Arpeggiator => {
                const {
                    &[
                        choice(
                            "Order",
                            &[
                                "Up",
                                "Down",
                                "Up-down",
                                "Up-down +",
                                "As played",
                                "Random",
                                "Chord",
                            ],
                        ),
                        rate("Rate", SLOWEST, SIXTEENTH),
                        percent("Gate", (5, 200), 80),
                        spec("Octaves", (1, 4), 1, 1, Show::Number),
                        choice("Hold", OFF_ON),
                        choice("Start", &["On key", "On grid"]),
                        spec("Pattern steps", (1, STEPS as i16), 8, 1, Show::Number),
                    ]
                }
            }
            Self::Chord => {
                const {
                    &[
                        pitch("1 pitch", 48, 4),
                        percent("1 velocity", VOICE, 100),
                        pitch("2 pitch", 48, 7),
                        percent("2 velocity", VOICE, 100),
                        pitch("3 pitch", 48, 12),
                        percent("3 velocity", VOICE, 0),
                        pitch("4 pitch", 48, 16),
                        percent("4 velocity", VOICE, 0),
                        pitch("5 pitch", 48, 19),
                        percent("5 velocity", VOICE, 0),
                        pitch("6 pitch", 48, 24),
                        percent("6 velocity", VOICE, 0),
                        pitch("7 pitch", 48, -12),
                        percent("7 velocity", VOICE, 0),
                        pitch("8 pitch", 48, -24),
                        percent("8 velocity", VOICE, 0),
                        spec("Played note", (0, 1), 1, 1, Show::Choice(OFF_ON)),
                    ]
                }
            }
            Self::Echo => {
                const {
                    &[
                        spec("Repeats", (1, 16), 3, 1, Show::Number),
                        rate("Time", SLOWEST, EIGHTH),
                        percent("Feedback", (5, 100), 70),
                        spec("Velocity step", (-60, 60), 0, 2, Show::Signed),
                        pitch("Pitch step", 24, 0),
                    ]
                }
            }
            Self::Repeats => {
                const {
                    &[
                        rate("Rate", SLOWEST, SIXTEENTH),
                        spec("Hits", (1, STEPS as i16), 4, 1, Show::Number),
                        spec("Steps", (1, STEPS as i16), 4, 1, Show::Number),
                        spec("Rotate", (0, STEPS as i16 - 1), 0, 1, Show::Number),
                        percent("Gate", (5, 100), 60),
                        spec("Velocity curve", (-100, 100), 0, 10, Show::Signed),
                        spec("Stop after", (0, 64), 0, 1, Show::Named("Held")),
                    ]
                }
            }
            Self::Transpose => const { &[pitch("Semitones", 48, 0), pitch("Octaves", 4, 0)] },
            Self::Scale => {
                const {
                    &[
                        choice("Root", &KEYS),
                        choice("Scale", &SCALE_NAMES),
                        choice("Other notes", &["Nearest", "Up", "Down", "Remove"]),
                        choice("Key from", FROM),
                    ]
                }
            }
            Self::Velocity => {
                const {
                    &[
                        spec("Curve", (-100, 100), 0, 10, Show::Signed),
                        spec("Lowest", (1, 127), 1, 4, Show::Number),
                        spec("Highest", (1, 127), 127, 4, Show::Number),
                        spec("Fixed", (0, 127), 0, 4, Show::Named("Off")),
                    ]
                }
            }
            Self::Humanize => {
                const {
                    &[
                        spec("Timing", (0, 200), 10, 2, Show::Milliseconds),
                        spec("Velocity", (0, 100), 10, 2, Show::Number),
                        percent("Chance", (0, 100), 100),
                        spec("Seed", (0, 999), 0, 1, Show::Number),
                    ]
                }
            }
            Self::Length => {
                const {
                    &[
                        choice("Mode", &["Fixed", "Scaled", "Legato"]),
                        rate("Length", RATES.len() as i16 - 1, SIXTEENTH),
                        percent("Scale", (5, 400), 50),
                    ]
                }
            }
            Self::Latch => const { &[choice("Mode", &["Simple", "Toggle"])] },
            Self::Strum => {
                const {
                    &[
                        spec("Time per note", (0, 200), 20, 5, Show::Milliseconds),
                        choice("Direction", &["Up", "Down", "Alternate", "As played"]),
                    ]
                }
            }
            Self::Filter => {
                const {
                    &[
                        spec("Lowest key", (0, 127), 0, 1, Show::Key),
                        spec("Highest key", (0, 127), 127, 1, Show::Key),
                        spec("Lowest vel", (1, 127), 1, 4, Show::Number),
                        spec("Highest vel", (1, 127), 127, 4, Show::Number),
                        choice("Keep", &["Inside", "Outside"]),
                    ]
                }
            }
            Self::Random => {
                const {
                    &[
                        spec("Range", (0, 48), 12, 1, Show::Number),
                        choice("Direction", &["Both", "Up", "Down"]),
                        choice("Root", &KEYS),
                        choice("Scale", &SCALE_NAMES),
                        percent("Chance", (0, 100), 100),
                        spec("Seed", (0, 999), 0, 1, Show::Number),
                        choice("Key from", FROM),
                    ]
                }
            }
            kind => more::specs(kind),
        }
    }
    /// Steps in the longest pattern of a device that has one.
    pub fn pattern(self) -> usize {
        match self {
            Self::Arpeggiator => STEPS,
            Self::StepPlayer => LONG,
            _ => 0,
        }
    }
}

fn always(chance: &u8) -> bool {
    *chance == 100
}
fn surely() -> u8 {
    100
}
/// One step of a pattern.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    /// Percent of the played velocity. Zero is a rest.
    pub velocity: u8,
    /// Percent of the arpeggiator's gate.
    pub gate: u8,
    pub pitch: i8,
    /// How often it plays, in percent. The arpeggiator always plays.
    #[serde(default = "surely", skip_serializing_if = "always")]
    pub chance: u8,
}
impl Default for Step {
    fn default() -> Self {
        Self {
            velocity: 100,
            gate: 100,
            pitch: 0,
            chance: 100,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Device {
    /// Lasting identity for modulators. Zero until one belongs to it.
    #[serde(default, skip_serializing_if = "unused")]
    pub id: u16,
    pub kind: Kind,
    pub on: bool,
    /// In the order of the kind's specs. Missing ones keep their default.
    pub values: Vec<i16>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<Step>,
    /// The scale of a file, for a tuning.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<ScaleFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub patch: Option<Program>,
    /// Pages of remote controls, unless they are the ones made for it.
    #[serde(default, skip_serializing_if = "Book::is_empty")]
    pub remotes: Book,
    /// Deactivated.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub off: bool,
}
fn unused(id: &u16) -> bool {
    *id == 0
}
impl Device {
    pub fn new(kind: Kind) -> Self {
        Self {
            id: 0,
            kind,
            on: true,
            values: kind.specs().iter().map(|s| s.default).collect(),
            steps: vec![],
            scale: None,
            patch: (kind == Kind::Patch).then(Program::default),
            remotes: Book::default(),
            off: false,
        }
    }
    /// Neither bypassed nor deactivated.
    pub fn plays(&self) -> bool {
        self.on && !self.off
    }
    pub fn with(mut self, i: usize, value: i16) -> Self {
        self.values[i] = value;
        self
    }
    pub fn get(&self, i: usize) -> i16 {
        let default = || self.kind.specs().get(i).map_or(0, |s| s.default);
        self.values.get(i).copied().unwrap_or_else(default)
    }
    pub fn step(&self, i: usize) -> Step {
        self.steps.get(i).copied().unwrap_or_default()
    }
    /// All steps of the pattern, for editing.
    pub fn pattern(&mut self) -> &mut [Step] {
        self.steps.resize(self.kind.pattern(), Step::default());
        &mut self.steps
    }
    fn valid(&self) -> bool {
        self.values.len() <= self.kind.specs().len()
            && self
                .values
                .iter()
                .zip(self.kind.specs())
                .all(|(v, s)| (s.min..=s.max).contains(v))
            && self.steps.len() <= self.kind.pattern()
            && (self.scale.is_none() || self.kind == Kind::Retune)
            && self.scale.iter().all(ScaleFile::valid)
            && self.patch.is_some() == (self.kind == Kind::Patch)
            && self.remotes.valid()
            && self.steps.iter().all(|s| {
                s.velocity <= 200
                    && (5..=200).contains(&s.gate)
                    && s.pitch.unsigned_abs() <= 24
                    && s.chance <= 100
                    && (s.chance == 100 || self.kind == Kind::StepPlayer)
            })
    }
    /// Takes the key of the project.
    fn follows(&self) -> bool {
        match self.kind {
            Kind::Scale => self.get(FOLLOW) != 0,
            Kind::Random => self.get(RANDOM_FOLLOW) != 0,
            Kind::Patch => {
                let mut nodes = self.patch.iter().flat_map(|p| &p.patch().nodes);
                nodes.any(|n| n.tonal)
            }
            _ => more::follows(self),
        }
    }
    /// Longest time by which this device can outlast what it was given.
    fn tail(&self, longest: Time, unit: f64) -> Time {
        let rate = |i| RATES[self.get(i) as usize].0 as Time * SUB;
        match self.kind {
            Kind::Echo => self.get(0) as Time * rate(1),
            Kind::Humanize => (self.get(0) as f64 * unit) as Time,
            // A strummed chord has at most one note for each key.
            Kind::Strum => (self.get(0) as f64 * unit) as Time * 128,
            Kind::Length => match self.get(0) {
                0 => rate(1),
                1 => longest * (self.get(2) as Time - 100).max(0) / 100,
                _ => 0,
            },
            Kind::Patch => patch::TAIL,
            _ => more::tail(self, unit),
        }
    }
}

/// Note effects in the order notes pass through them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Chain(pub Vec<Device>);
impl Chain {
    pub const FACTORY: [&'static str; 14] = [
        "Rising arp",
        "Octave bounce",
        "Strummed triad",
        "Fading echo",
        "Uneven hats",
        "Loose hands",
        "Minor wander",
        "Held drone",
        "Scoop",
        "Dropped ball",
        "Ball in a room",
        "Bass line",
        "Quarter tones",
        "Tight hands",
    ];
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn active(&self) -> bool {
        self.0.iter().any(Device::plays)
    }
    /// A device takes the key of the project.
    pub fn follows(&self) -> bool {
        self.follows_with(&Moving::default())
    }
    pub fn valid(&self) -> bool {
        self.0.len() <= MAX_DEVICES && self.0.iter().all(Device::valid)
    }
    pub fn factory(i: usize) -> Self {
        let new = Device::new;
        Self(match i {
            0 => vec![new(Kind::Arpeggiator).with(arp::OCTAVES, 2)],
            1 => {
                let mut d = new(Kind::Arpeggiator)
                    .with(arp::MODE, 2)
                    .with(arp::RATE, EIGHTH)
                    .with(arp::GATE, 60)
                    .with(arp::LENGTH, 4);
                for (i, s) in d.pattern()[..4].iter_mut().enumerate() {
                    s.pitch = if i % 2 == 1 { 12 } else { 0 };
                    s.velocity = [110, 75, 95, 75][i];
                }
                vec![d]
            }
            2 => vec![new(Kind::Chord).with(5, 80), new(Kind::Strum)],
            3 => vec![new(Kind::Echo).with(0, 5).with(1, 10).with(2, 65)],
            4 => vec![new(Kind::Repeats).with(1, 5).with(2, 8).with(5, -40)],
            5 => vec![new(Kind::Humanize).with(0, 14).with(1, 14)],
            6 => vec![
                new(Kind::Random).with(0, 7).with(3, 10),
                new(Kind::Scale).with(1, 1),
            ],
            8 => vec![new(Kind::Bend).with(0, -3).with(3, 120).with(5, -30)],
            9 => vec![new(Kind::Bounce).with(9, 1)],
            10 => vec![new(Kind::Reflect).with(0, 12).with(10, 7).with(13, 1)],
            11 => {
                let mut d = new(Kind::StepPlayer).with(steps::LENGTH, 8);
                let line = [
                    (110, 0),
                    (0, 0),
                    (80, 12),
                    (95, 0),
                    (0, 0),
                    (90, 7),
                    (75, 12),
                    (90, 10),
                ];
                for (s, (velocity, pitch)) in d.pattern().iter_mut().zip(line) {
                    (s.velocity, s.pitch) = (velocity, pitch);
                }
                d.pattern()[6].chance = 60;
                vec![d]
            }
            12 => vec![new(Kind::Retune).with(0, 5)],
            13 => vec![new(Kind::Quantize).with(1, 85).with(2, 10)],
            _ => vec![new(Kind::Latch), new(Kind::Chord).with(1, 0)],
        })
    }
    /// Milliseconds that live keys wait, so that some notes can be moved to an
    /// earlier place. In a song every note is made that much ahead of time.
    pub fn wait_ms(&self, bpm: impl Into<Bpm>) -> f64 {
        self.wait() as f64 / unit(bpm.into())
    }
    fn wait(&self) -> Time {
        self.wait_with(&Moving::default())
    }
    pub fn to_json(&self) -> Result<Vec<u8>> {
        ensure!(self.valid(), "Invalid note effects");
        Ok(serde_json::to_vec_pretty(self)?)
    }
    pub fn from_json(data: &[u8]) -> Result<Self> {
        ensure!(data.len() <= 1 << 20, "Note effect file is too large");
        let chain: Self = serde_json::from_slice(data).context("Not a note effect chain")?;
        ensure!(chain.valid(), "Note effect file has values out of range");
        Ok(chain)
    }
}

// ----------------------------------------------------------------- the engine

/// Releases come first at any instant, so a key can be struck again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Act {
    Off,
    /// Nothing more comes from the clip. What is held by an effect lets go.
    Close,
    /// A controller moves: `key` is its number and `velocity` its value.
    Control,
    On,
    /// A lane of a note that sounds moves: `key` is its place in `Lane::ALL`,
    /// and `len` holds the value in the lane's unit.
    Shape,
}
/// A note starting or ending. The order of the fields is the playing order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Event {
    pub at: Time,
    pub act: Act,
    pub key: u8,
    /// Ties a release to its attack.
    pub id: u64,
    pub velocity: u8,
    pub channel: u8,
    pub expression: Expression,
    /// How long the note will last, if that is known. Zero if not.
    pub len: u32,
    /// How long a slide in the expression takes.
    pub glide: u32,
    /// What effects add to its expression.
    pub shade: Shade,
}
impl Event {
    pub fn on(at: Time, id: u64, key: u8, velocity: u8, len: Time) -> Self {
        let len = len.clamp(0, u32::MAX as Time) as u32;
        Self {
            at,
            act: Act::On,
            key,
            id,
            velocity,
            channel: 0,
            expression: Expression::default(),
            len,
            glide: len,
            shade: Shade::default(),
        }
    }
    pub fn off(at: Time, id: u64) -> Self {
        Self {
            act: Act::Off,
            ..Self::on(at, id, 0, 0, 0)
        }
    }
    pub fn control(at: Time, channel: u8, cc: u8, value: u8) -> Self {
        Self {
            act: Act::Control,
            channel,
            ..Self::on(at, 0, cc, value, 0)
        }
    }
    fn close(at: Time) -> Self {
        Self {
            act: Act::Close,
            ..Self::on(at, 0, 0, 0, 0)
        }
    }
    fn lasting(self, len: Time) -> Self {
        let len = len.clamp(0, u32::MAX as Time) as u32;
        Self {
            len,
            glide: len.max(1),
            ..self
        }
    }
}

#[derive(Clone, Copy)]
struct Held {
    note: Event,
    /// Its key is still down.
    down: bool,
    /// Repeats sent, the delay this note was given, or the notes of a chord.
    n: Time,
    /// Next repeat, and the end of the last one. For an echo, the time
    /// between two.
    next: Time,
    end: Time,
}
impl Held {
    fn new(note: Event) -> Self {
        Self {
            note,
            down: true,
            n: 0,
            next: note.at,
            end: 0,
        }
    }
}

/// One running device. Its memory is set aside when it is made, so a live
/// chain can run inside the audio callback.
struct Stage {
    kind: Kind,
    /// Position in the chain, from one.
    place: u64,
    v: [i16; VALUES],
    steps: [Step; STEPS],
    seed: u64,
    /// What the seed is made from, besides a setting.
    root: u64,
    /// How milliseconds become engine time here.
    clock: Clock,
    /// The longest this device can hold notes back.
    wait: Time,
    /// Settings that move.
    dials: Option<Box<Dials>>,
    queue: BinaryHeap<Reverse<Event>>,
    /// Releases that still have to fit in the queue.
    owed: usize,
    held: Vec<Held>,
    closed: bool,
    /// Arpeggiator and strum: next step, its number, and notes in key order.
    next: Option<Time>,
    count: u64,
    serial: u64,
    order: Vec<u16>,
    sounding: Vec<(Time, u64)>,
    chord: Time,
    flip: bool,
    /// How late notes are when they get here.
    late: Time,
    /// The effects with files of their own.
    extra: Option<Box<dyn more::Extra>>,
    patch: Option<Box<Speaker>>,
}
/// Name for note `k` made from another one. `place` keeps devices apart, so
/// that a chord note and an echo of the same note never share a name.
fn child(place: u64, id: u64, k: u64) -> u64 {
    hash(hash(id, place), k)
}
/// Two effects draw other notes for another number.
fn seeded(d: &Device, seed: u64) -> u64 {
    let own = match d.kind {
        Kind::Humanize => d.get(3),
        Kind::Random => d.get(5),
        _ => 0,
    };
    hash(seed, own as u64)
}
impl Stage {
    /// The device at `at` of a chain.
    fn new(d: &Device, at: usize, seed: u64, bpm: Bpm, clock: Clock, moving: &Moving) -> Self {
        use Kind::*;
        let place = at as u64 + 1;
        let wait = d.most(&moving.of(at), more::wait);
        let dials = Dials::new(d, at, moving);
        let mut v = [0; VALUES];
        for (i, v) in v.iter_mut().enumerate().take(d.kind.specs().len()) {
            *v = d.get(i);
        }
        let extra = more::build(&more::Make {
            d,
            place,
            seed,
            clock: &clock,
            wait,
            moves: dials.is_some(),
        });
        let waits = matches!(
            d.kind,
            Arpeggiator | Echo | Repeats | Humanize | Length | Strum
        );
        let keeps = waits || matches!(d.kind, Latch | Chord);
        let arp = d.kind == Arpeggiator;
        Self {
            kind: d.kind,
            place,
            v,
            steps: std::array::from_fn(|i| d.step(i)),
            seed: seeded(d, seed),
            root: seed,
            late: clock.late,
            clock: clock.clone(),
            wait,
            dials,
            queue: BinaryHeap::with_capacity(if waits { QUEUE } else { 0 }),
            owed: 0,
            held: Vec::with_capacity(if keeps { HELD } else { 0 }),
            closed: false,
            next: None,
            count: 0,
            serial: 0,
            order: Vec::with_capacity(if arp { HELD } else { 0 }),
            sounding: Vec::with_capacity(if arp { HELD } else { 0 }),
            chord: Time::MIN / 2,
            flip: false,
            extra,
            patch: d
                .patch
                .as_ref()
                .and_then(|p| Speaker::new(p, place, seed, bpm, &clock))
                .map(|p| Box::new(p.moving(at, moving))),
        }
    }
    /// Take over moving settings as they are at a time of this device.
    fn turn(&mut self, t: Time, now: &more::Now) {
        let Some(turn) = now.turn else {
            return;
        };
        let Some(mut dials) = self.dials.take() else {
            return;
        };
        if dials.look(t - self.late, turn) {
            self.settle(t, &dials.device);
        }
        self.dials = Some(dials);
    }
    /// Go on as this device, which differs in its settings alone.
    fn settle(&mut self, t: Time, d: &Device) {
        let (mode, held) = (self.v[0], self.v[arp::HOLD] != 0);
        let own = d.kind.specs().len();
        for (i, v) in self.v.iter_mut().enumerate().take(own) {
            *v = d.get(i);
        }
        for (i, s) in self.steps.iter_mut().enumerate() {
            *s = d.step(i);
        }
        if self.kind == Kind::Length && self.v[0] != mode {
            if mode == 2 {
                // The next chord ends nothing any more, so keys that are up
                // let go now.
                for h in self.held.iter().filter(|h| !h.down) {
                    self.queue.push(Reverse(Event::off(t, h.note.id)));
                }
                self.held.retain(|h| h.down);
            }
            self.owed = self.held.len();
        }
        if self.kind == Kind::Arpeggiator && held && self.v[arp::HOLD] == 0 {
            self.held.retain(|h| h.down);
            self.arrange();
            if self.held.is_empty() {
                self.next = None;
                for (end, id) in self.sounding.drain(..) {
                    if end > t {
                        self.queue.push(Reverse(Event::off(t, id)));
                    }
                }
            }
        }
        self.seed = seeded(d, self.root);
        if let Some(x) = &mut self.extra {
            x.turn(&more::Make {
                d,
                place: self.place,
                seed: self.root,
                clock: &self.clock,
                wait: self.wait,
                moves: true,
            });
        }
    }
    /// The next step after the one at `t`, which stays on the grid if the first
    /// one was, and its number.
    fn stride(&self, t: Time, rate: Time, grid: Option<Time>) -> (Time, Option<u64>) {
        match grid.filter(|_| self.dials.is_some()) {
            Some(grid) => {
                let k = (t + grid).div_euclid(rate) + 1;
                (k * rate - grid, Some(k.max(0) as u64))
            }
            None => (t + rate, None),
        }
    }
    fn reset(&mut self) {
        if let Some(x) = &mut self.extra {
            x.reset();
        }
        if let Some(p) = &mut self.patch {
            p.reset();
        }
        self.queue.clear();
        self.held.clear();
        self.order.clear();
        self.sounding.clear();
        self.owed = 0;
        self.closed = false;
        self.next = None;
        (self.count, self.serial) = (0, 0);
        self.chord = Time::MIN / 2;
        self.flip = false;
    }
    fn idle(&self) -> bool {
        self.queue.is_empty()
            && self.held.is_empty()
            && self.extra.as_ref().is_none_or(|x| x.idle())
            && self.patch.as_ref().is_none_or(|p| p.idle())
    }
    fn rate(&self, i: usize) -> Time {
        RATES[self.v[i] as usize].0 as Time * SUB
    }
    fn room(&self, n: usize) -> bool {
        self.queue.len() + self.owed + n <= QUEUE
    }
    /// Send a delayed attack. Its release follows once it is known.
    fn delay(&mut self, e: Event) {
        self.queue.push(Reverse(e));
        self.owed += 1;
    }
    fn follow(&mut self, at: Time, id: u64) {
        self.queue.push(Reverse(Event::off(at, id)));
        self.owed = self.owed.saturating_sub(1);
    }
    fn drop_held(&mut self, id: u64) -> Option<Held> {
        let i = self.held.iter().position(|h| h.note.id == id)?;
        Some(self.held.remove(i))
    }
    fn release_all(&mut self, at: Time, out: &mut Vec<Event>) {
        for h in self.held.drain(..) {
            out.push(Event::off(at, h.note.id));
        }
    }
    /// Time of the next event this device makes on its own.
    fn due(&self) -> Option<Time> {
        if let Some(x) = &self.extra {
            return x.due();
        }
        match self.kind {
            Kind::Repeats => self.held.iter().map(|h| h.next).min(),
            _ => self.next,
        }
        .filter(|t| *t < Time::MAX)
    }

    /// Handle all input before `until`, and add the result to `out` in order.
    fn run(&mut self, input: &[Event], until: Time, out: &mut Vec<Event>, now: &more::Now) {
        let now = more::Now {
            grid: now.grid - self.late,
            ..*now
        };
        if let Some(p) = &mut self.patch {
            if let Some(board) = now.board {
                p.hold(board.key());
            }
            return p.run(input, until, out, now.turn);
        }
        let mut input = input.iter().copied().peekable();
        loop {
            let queued = self.queue.peek().map(|e| e.0.at);
            let given = input.peek().map(|e| e.at);
            let next = [queued, given, self.due()].into_iter().flatten().min();
            let Some(t) = next.filter(|t| *t < until) else {
                return;
            };
            self.turn(t, &now);
            let mark = out.len();
            self.flush(t, out);
            while let Some(e) = input.next_if(|e| e.at <= t) {
                match &mut self.extra {
                    Some(x) if matches!(e.act, Act::Control | Act::Shape) => x.aside(e, out),
                    Some(x) => x.take(e, &now, out),
                    None => self.take(e, out, &now),
                }
            }
            if self.due().is_some_and(|d| d <= t) {
                match &mut self.extra {
                    Some(x) => x.play(t, &now, out),
                    None => self.play(t, out, now.grid),
                }
            }
            self.flush(t, out);
            out[mark..].sort_unstable();
            // Releases sort first, so only attacks are ever left out.
            out.truncate(mark + self.limit(&out[mark..]));
        }
    }
    fn limit(&self, now: &[Event]) -> usize {
        now.partition_point(|e| e.act < Act::On) + BURST
    }
    fn flush(&mut self, t: Time, out: &mut Vec<Event>) {
        while self.queue.peek().is_some_and(|e| e.0.at <= t) {
            out.extend(self.queue.pop().map(|e| e.0));
        }
    }

    fn take(&mut self, e: Event, out: &mut Vec<Event>, now: &more::Now) {
        if matches!(e.act, Act::Control | Act::Shape) {
            return out.push(e);
        }
        let v = self.v;
        if e.act == Act::Close {
            self.closed = true;
            match self.kind {
                Kind::Latch => self.release_all(e.at, out),
                Kind::Length if v[0] == 2 => self.release_all(e.at, out),
                Kind::Arpeggiator => {
                    self.held.retain(|h| h.down);
                    self.arrange();
                    if self.held.is_empty() {
                        self.hush(e.at, out);
                    }
                }
                _ => {}
            }
            return out.push(e);
        }
        let on = e.act == Act::On;
        match self.kind {
            Kind::Transpose => {
                let key = e.key as i32 + v[0] as i32 + 12 * v[1] as i32;
                self.pitched(e, key, out)
            }
            Kind::Scale if on => {
                let key = now.key(e.at);
                // Without a key in the project every note belongs.
                let fits = |k: &i32| {
                    let inside = match v[FOLLOW] {
                        0 => in_scale(*k, v[0], v[1]),
                        _ => key.is_none_or(|key| key.has(*k)),
                    };
                    (0..128).contains(k) && inside
                };
                let key = e.key as i32;
                let found = match v[2] {
                    0 => (0..12).flat_map(|d| [key - d, key + d]).find(fits),
                    1 => (key..key + 12).find(fits),
                    2 => (key - 11..=key).rev().find(fits),
                    _ => Some(key).filter(fits),
                };
                if let Some(key) = found {
                    self.pitched(e, key, out);
                }
            }
            Kind::Random if on => {
                let h = hash(self.seed, e.id);
                if below(hash(h, 1), 100) >= v[4] as u64 {
                    return out.push(e);
                }
                let (key, range) = (e.key as i32, v[0] as i32);
                let low = (key - if v[1] == 1 { 0 } else { range }).max(0);
                let high = (key + if v[1] == 2 { 0 } else { range }).min(127);
                let of = now.key(e.at);
                let fits = |k: &i32| match v[RANDOM_FOLLOW] {
                    0 => in_scale(*k, v[2], v[3]),
                    _ => of.is_none_or(|of| of.has(*k)),
                };
                let count = (low..=high).filter(fits).count() as u64;
                let pick = below(h, count.max(1)) as usize;
                let key = (low..=high).filter(fits).nth(pick).unwrap_or(key);
                self.pitched(e, key, out)
            }
            Kind::Velocity if on => {
                let velocity = if v[3] > 0 {
                    v[3] as u8
                } else {
                    let x = (e.velocity as f32 - 1.) / 126.;
                    let y = x.powf(2f32.powf(-v[0] as f32 / 50.));
                    loud(v[1] as f32 + y * (v[2] - v[1]) as f32)
                };
                out.push(Event { velocity, ..e })
            }
            Kind::Filter if on => {
                let (key, velocity) = (e.key as i16, e.velocity as i16);
                let inside = (v[0]..=v[1]).contains(&key) && (v[2]..=v[3]).contains(&velocity);
                if inside == (v[4] == 0) {
                    out.push(e);
                }
            }
            Kind::Chord => {
                // Releases of notes that were left out must not multiply, and
                // go to the notes that were struck.
                let sounds = if on && self.held.len() < HELD {
                    let all = (0..8).filter(|k| v[k * 2 + 1] != 0).map(|k| 1 << k);
                    let all = all.sum::<Time>() | Time::from(v[16] != 0) << 8;
                    let mut h = Held::new(e);
                    h.n = all;
                    self.held.push(h);
                    all
                } else if let Some(h) = (!on).then(|| self.drop_held(e.id)).flatten() {
                    h.n
                } else {
                    return;
                };
                if sounds >> 8 & 1 != 0 {
                    out.push(e);
                }
                for k in 0..8 {
                    let (shift, level) = (v[k * 2] as i32, v[k * 2 + 1] as f32);
                    if sounds >> k & 1 == 0 {
                        continue;
                    }
                    let id = child(self.place, e.id, k as u64);
                    let velocity = loud(e.velocity as f32 * level / 100.);
                    let e = Event { id, velocity, ..e };
                    self.pitched(e, e.key as i32 + shift, out);
                }
            }
            Kind::Echo if on => {
                out.push(e);
                if self.held.len() == HELD {
                    return;
                }
                let mut h = Held::new(e);
                h.next = self.rate(1);
                for k in 1..=v[0] as i32 {
                    let level = (v[2] as f32 / 100.).powi(k);
                    let velocity = e.velocity as f32 * level + (v[3] as i32 * k) as f32;
                    let key = e.key as i32 + v[4] as i32 * k;
                    if velocity < 1. || !(0..128).contains(&key) || !self.room(2) {
                        break;
                    }
                    self.delay(Event {
                        at: e.at + k as Time * self.rate(1),
                        id: child(self.place, e.id, k as u64),
                        key: key as u8,
                        velocity: loud(velocity),
                        ..e
                    });
                    h.n = k as Time;
                }
                self.held.push(h);
            }
            Kind::Echo => {
                out.push(e);
                if let Some(h) = self.drop_held(e.id) {
                    for k in 1..=h.n {
                        let at = e.at + k * h.next;
                        self.follow(at, child(self.place, e.id, k as u64));
                    }
                }
            }
            Kind::Humanize if on => {
                let h = hash(self.seed, e.id);
                if below(hash(h, 1), 100) >= v[2] as u64 {
                    return;
                }
                let late = below(hash(h, 2), 1 << 20) as f64 / (1 << 20) as f64;
                let swing = v[1] as i32;
                let louder = below(hash(h, 3), 2 * swing as u64 + 1) as i32 - swing;
                let velocity = loud((e.velocity as i32 + louder) as f32);
                let late = (late * v[0] as f64 * self.clock.unit(e.at)) as Time;
                self.shift(Event { velocity, ..e }, late, out);
            }
            Kind::Strum if on => {
                if self.held.len() < HELD {
                    let mut h = Held::new(e);
                    // Waits for the rest of its chord.
                    h.n = -1;
                    self.held.push(h);
                    self.next = Some(e.at);
                }
            }
            Kind::Humanize | Kind::Strum => match self.drop_held(e.id) {
                Some(h) if h.n > 0 => self.follow(e.at + h.n, e.id),
                _ => out.push(e),
            },
            Kind::Length => self.length(e, out),
            Kind::Latch => self.latch(e, out),
            Kind::Arpeggiator => self.arpeggiate(e, out, now.grid),
            Kind::Repeats if on => {
                if self.held.len() < HELD {
                    self.held.push(Held::new(e));
                }
            }
            Kind::Repeats => {
                if let Some(h) = self.drop_held(e.id) {
                    if h.end > e.at {
                        out.push(Event::off(e.at, child(self.place, e.id, h.n as u64)));
                    }
                }
            }
            // The others have files of their own, and never get here, except for
            // a patch that says nothing yet and leaves the notes as they are.
            _ => out.push(e),
        }
    }
    fn pitched(&self, e: Event, key: i32, out: &mut Vec<Event>) {
        if e.act == Act::Off {
            out.push(e);
        } else if let Ok(key @ 0..=127) = u8::try_from(key) {
            out.push(Event { key, ..e });
        }
    }
    /// Play a note later, and remember by how much for its release.
    fn shift(&mut self, e: Event, by: Time, out: &mut Vec<Event>) {
        if by <= 0 {
            return out.push(e);
        }
        if self.held.len() == HELD || !self.room(2) {
            return;
        }
        let mut h = Held::new(e);
        h.n = by;
        self.held.push(h);
        self.delay(Event { at: e.at + by, ..e });
    }
    fn length(&mut self, e: Event, out: &mut Vec<Event>) {
        let v = self.v;
        let on = e.act == Act::On;
        let scaled = |len: Time| (len * v[2] as Time / 100).max(1);
        if v[0] == 2 {
            if on && !self.closed {
                self.held.retain(|h| {
                    let chord = h.note.at + CHORD >= e.at;
                    if !chord {
                        out.push(Event::off(e.at, h.note.id));
                    }
                    chord
                });
                if self.held.len() == HELD {
                    return;
                }
                self.held.push(Held::new(e));
                out.push(Event { len: 0, ..e });
            } else if on || self.closed {
                self.drop_held(e.id);
                out.push(e);
            } else {
                match self.held.iter_mut().find(|h| h.note.id == e.id) {
                    Some(h) => h.down = false,
                    None => out.push(e),
                }
            }
            return;
        }
        if on {
            let len = match v[0] {
                0 => self.rate(1),
                _ if e.len > 0 => scaled(e.len as Time),
                // A live key decides the length when it comes up.
                _ => {
                    if self.held.len() < HELD && self.room(1) {
                        self.owed += 1;
                        self.held.push(Held::new(e));
                        out.push(e);
                    }
                    return;
                }
            };
            if self.room(1) {
                self.owed += 1;
                self.follow(e.at + len, e.id);
                out.push(e.lasting(len));
            }
        } else if let Some(h) = self.drop_held(e.id) {
            let end = h.note.at + scaled(e.at - h.note.at);
            self.follow(end.max(e.at), e.id);
        }
    }
    fn latch(&mut self, e: Event, out: &mut Vec<Event>) {
        let known = self.held.iter().position(|h| h.note.id == e.id);
        if e.act == Act::Off {
            match known {
                Some(i) => self.held[i].down = false,
                None => out.push(e),
            }
            return;
        }
        if self.closed {
            return out.push(e);
        }
        let same = self.held.iter().position(|h| h.note.key == e.key);
        let toggle = self.v[0] == 1;
        if !toggle && !self.held.iter().any(|h| h.down) {
            self.release_all(e.at, out);
        } else if let Some(i) = same {
            out.push(Event::off(e.at, self.held.remove(i).note.id));
            if toggle {
                return;
            }
        }
        if self.held.len() < HELD {
            self.held.push(Held::new(e));
            out.push(Event { len: 0, ..e });
        }
    }

    fn arpeggiate(&mut self, e: Event, out: &mut Vec<Event>, grid: Time) {
        let hold = self.v[arp::HOLD] != 0 && !self.closed;
        if e.act == Act::Off {
            let Some(i) = self.held.iter().position(|h| h.note.id == e.id) else {
                return;
            };
            if hold {
                self.held[i].down = false;
                return;
            }
            self.held.remove(i);
            self.arrange();
            if self.held.is_empty() {
                self.hush(e.at, out);
            }
            return;
        }
        if hold && !self.held.iter().any(|h| h.down) {
            self.held.clear();
            self.hush(e.at, out);
        }
        if self.held.len() == HELD {
            return;
        }
        if self.held.is_empty() {
            if self.v[arp::START] == 0 {
                (self.count, self.next) = (0, Some(e.at));
            } else {
                let rate = self.rate(arp::RATE);
                let k = (e.at + grid + rate - 1).div_euclid(rate);
                (self.count, self.next) = (k.max(0) as u64, Some(k * rate - grid));
            }
        }
        self.held.push(Held::new(e));
        self.arrange();
    }
    fn arrange(&mut self) {
        self.order.clear();
        self.order.extend(0..self.held.len() as u16);
        if self.v[arp::MODE] != 4 {
            let held = &self.held;
            let key = |i: &u16| (held[*i as usize].note.key, *i);
            self.order.sort_unstable_by_key(key);
        }
    }
    /// Stop stepping, and end what still sounds.
    fn hush(&mut self, at: Time, out: &mut Vec<Event>) {
        self.next = None;
        for (end, id) in self.sounding.drain(..) {
            if end > at {
                out.push(Event::off(at, id));
            }
        }
    }

    /// Steps this device takes by itself.
    fn play(&mut self, t: Time, out: &mut Vec<Event>, grid: Time) {
        match self.kind {
            Kind::Arpeggiator => self.arpeggio(t, out, grid),
            Kind::Repeats => self.repeat(t, out),
            Kind::Strum => self.strum(t, out),
            _ => self.next = None,
        }
    }
    fn arpeggio(&mut self, t: Time, out: &mut Vec<Event>, grid: Time) {
        let v = self.v;
        let rate = self.rate(arp::RATE);
        let grid = Some(grid).filter(|_| v[arp::START] != 0);
        let (next, number) = self.stride(t, rate, grid);
        self.next = Some(next);
        let count = self.count;
        self.count = number.unwrap_or(count + 1);
        self.serial += 1;
        self.sounding.retain(|s| s.0 > t);
        let step = self.steps[count as usize % v[arp::LENGTH].max(1) as usize];
        let (keys, octaves) = (self.order.len() as u64, v[arp::OCTAVES] as u64);
        let all = keys * octaves;
        if all == 0 || step.velocity == 0 {
            return;
        }
        let there = |n: u64, edge: u64| {
            // Up and back down, with the outer notes once or twice.
            let lap = (2 * n - 2 + 2 * edge).max(1);
            let i = count % lap;
            if i < n {
                i
            } else {
                lap - 1 + (1 - edge) - i
            }
        };
        let seed = hash(self.seed, self.serial);
        let (first, voices) = match v[arp::MODE] {
            1 => (all - 1 - count % all, 1),
            2 => (there(all, 0), 1),
            3 => (there(all, 1), 1),
            5 => (below(seed, all), 1),
            6 => (count % octaves * keys, keys),
            _ => (count % all, 1),
        };
        let gate = rate * v[arp::GATE] as Time * step.gate as Time / 10_000;
        let gate = gate.max(1);
        for i in first..first + voices {
            let source = self.held[self.order[(i % keys) as usize] as usize].note;
            let key = source.key as i32 + 12 * (i / keys) as i32 + step.pitch as i32;
            let Ok(key @ 0..=127) = u8::try_from(key) else {
                continue;
            };
            if !self.room(1) || self.sounding.len() == HELD {
                return;
            }
            let id = child(self.place, seed, i - first);
            let velocity = loud(source.velocity as f32 * step.velocity as f32 / 100.);
            let note = Event {
                at: t,
                id,
                key,
                velocity,
                ..source
            };
            out.push(note.lasting(gate));
            self.queue.push(Reverse(Event::off(t + gate, id)));
            self.sounding.push((t + gate, id));
        }
    }
    fn repeat(&mut self, t: Time, out: &mut Vec<Event>) {
        let v = self.v;
        let rate = self.rate(0);
        let steps = v[2].max(1) as Time;
        let hits = (v[1] as Time).min(steps);
        let gate = (rate * v[4] as Time / 100).max(1);
        for i in 0..self.held.len() {
            let h = self.held[i];
            if h.next > t {
                continue;
            }
            let n = h.n;
            let h = &mut self.held[i];
            h.n += 1;
            h.next = if v[6] > 0 && h.n >= v[6] as Time {
                Time::MAX
            } else {
                t + rate
            };
            // Hits spread as evenly as whole steps allow.
            if (n + v[3] as Time) * hits % steps >= hits || !self.room(1) {
                continue;
            }
            let along = (n % steps) as f32 / (steps - 1).max(1) as f32;
            let h = &mut self.held[i];
            h.end = t + gate;
            let (note, id) = (h.note, child(self.place, h.note.id, h.n as u64));
            let velocity = loud(note.velocity as f32 * ramp(v[5], along));
            let note = Event {
                at: t,
                id,
                velocity,
                ..note
            };
            out.push(note.lasting(gate));
            self.queue.push(Reverse(Event::off(t + gate, id)));
        }
    }
    fn strum(&mut self, t: Time, out: &mut Vec<Event>) {
        self.next = None;
        if t > self.chord + CHORD {
            self.chord = t;
            self.count = 0;
            self.flip = !self.flip;
        }
        let down = match self.v[1] {
            1 => true,
            2 => !self.flip,
            _ => false,
        };
        // Waiting notes arrived in key order. Settled ones stay behind them.
        if down {
            let place = |h: &Held| (h.n >= 0, Reverse(h.note.key), h.note.id);
            self.held.sort_unstable_by_key(place);
        }
        let step = self.v[0] as f64 * self.clock.unit(t);
        let mut i = 0;
        while i < self.held.len() {
            if self.held[i].n >= 0 {
                i += 1;
                continue;
            }
            let late = (self.count as f64 * step) as Time;
            let note = self.held[i].note;
            self.count += 1;
            if late > 0 && !self.room(2) {
                self.held.remove(i);
                continue;
            }
            self.held[i].n = late;
            i += 1;
            if late > 0 {
                self.delay(Event {
                    at: t + late,
                    ..note
                });
            } else {
                out.push(note);
            }
        }
    }
}

/// Engine time in one millisecond at a tempo.
fn unit(bpm: Bpm) -> f64 {
    bpm.f64() * PPQ as f64 * SUB as f64 / 60_000.
}

/// How milliseconds become engine time for one device: at one tempo, or along
/// the tempo that a clip has at every tick.
#[derive(Clone, Default)]
pub(super) struct Clock {
    /// Engine time in one millisecond, at the tempo of the sequence.
    unit: f64,
    flow: Option<Flow>,
    /// Under live keys: the unit at the tempo of this moment.
    live: Option<Arc<AtomicU64>>,
    /// How late notes are when they get to the device.
    late: Time,
}
impl Clock {
    fn tick(&self, at: Time) -> f64 {
        (at - self.late) as f64 / SUB as f64
    }
    /// Whether the tempo may change on the way.
    pub fn winds(&self) -> bool {
        self.flow.is_some() || self.live.is_some()
    }
    /// The unit where the tempo is the same all over, or is what it is now.
    fn here(&self) -> f64 {
        let live = self.live.as_ref();
        live.map_or(self.unit, |u| f64::from_bits(u.load(Relaxed)))
    }
    /// Engine time in one millisecond at some time.
    fn unit(&self, at: Time) -> f64 {
        match &self.flow {
            Some(f) => unit(f.speed(self.tick(at)).into()),
            None => self.here(),
        }
    }
    /// The least engine time that a millisecond takes anywhere.
    pub fn least(&self) -> f64 {
        if self.live.is_some() {
            return unit(Bpm::MIN).min(self.unit);
        }
        let flow = self.flow.as_ref();
        flow.map_or(self.unit, |f| unit(f.range().0.into()).min(self.unit))
    }
    /// How long so many milliseconds from `at` on are.
    pub fn span(&self, at: Time, ms: f64) -> Time {
        match &self.flow {
            Some(f) => {
                let from = self.tick(at);
                let to = f.tick(f.place(from) + ms * RATE as f64 / 1000.);
                ((to - from) * SUB as f64) as Time
            }
            None => (ms * self.here()) as Time,
        }
    }
    /// Milliseconds that a stretch of engine time from `at` on takes.
    pub fn ms(&self, at: Time, len: f64) -> f64 {
        match &self.flow {
            Some(f) => {
                let from = self.tick(at);
                (f.place(from + len / SUB as f64) - f.place(from)) * 1000. / RATE as f64
            }
            None => len / self.here(),
        }
    }
}

/// A running chain.
pub struct Engine {
    stages: Vec<Stage>,
    from: Vec<Event>,
    to: Vec<Event>,
    /// All of its output comes this much late.
    wait: Time,
    board: Option<Arc<Board>>,
    /// Settings of its devices move.
    moves: bool,
    /// For each stage, the track whose chords it asks for.
    sources: Vec<Option<u16>>,
    /// The keys of the project, for the devices that follow them.
    keys: Keys,
    /// What milliseconds are under live keys, for all stages.
    live: Option<Arc<AtomicU64>>,
}
impl Engine {
    pub fn new(chain: &Chain, seed: u64, bpm: impl Into<Bpm>) -> Self {
        Self::moving(chain, seed, bpm.into(), &Moving::default(), None)
    }
    /// The same for live keys, under a tempo that `pace` changes at any time.
    pub fn live(chain: &Chain, seed: u64, bpm: Bpm) -> Self {
        let live = Arc::new(AtomicU64::new(unit(bpm).to_bits()));
        Self::built(chain, seed, bpm, &Moving::default(), (None, Some(live)))
    }
    /// Live keys go on at another tempo. Allocates nothing.
    pub fn pace(&mut self, bpm: Bpm) {
        if let Some(live) = &self.live {
            live.store(unit(bpm).to_bits(), Relaxed);
            self.patches().for_each(|p| p.pace(bpm));
        }
    }
    /// The same with settings that move, and for a clip that runs along the
    /// tempo map.
    pub(super) fn moving(
        chain: &Chain,
        seed: u64,
        bpm: Bpm,
        moving: &Moving,
        flow: Option<&Flow>,
    ) -> Self {
        Self::built(chain, seed, bpm, moving, (flow, None))
    }
    fn built(
        chain: &Chain,
        seed: u64,
        bpm: Bpm,
        moving: &Moving,
        (flow, live): (Option<&Flow>, Option<Arc<AtomicU64>>),
    ) -> Self {
        // Seeds follow places in the chain, so a bypass changes nothing else.
        let mut late = 0;
        let stage = |(i, d): (usize, &Device)| {
            let clock = Clock {
                unit: unit(bpm),
                flow: flow.cloned(),
                live: live.clone(),
                late,
            };
            let stage = Stage::new(d, i, hash(seed, i as u64), bpm, clock, moving);
            late += stage.wait;
            stage
        };
        let all = chain.0.iter().enumerate();
        let on = chain.0.iter().filter(|d| d.plays());
        Self {
            wait: chain.wait_with(moving),
            moves: !moving.0.is_empty(),
            board: None,
            sources: on.map(source).collect(),
            keys: Arc::from([]),
            stages: all.filter(|(_, d)| d.plays()).map(stage).collect(),
            from: Vec::with_capacity(QUEUE),
            to: Vec::with_capacity(QUEUE),
            live,
        }
    }
    /// Give the keys of the project to the devices that follow them.
    fn keyed(mut self, keys: Keys) -> Self {
        self.patches().for_each(|p| p.keyed(&keys));
        self.keys = keys;
        self
    }
    /// Start over, as if nothing had been played. Frees and allocates nothing.
    pub fn reset(&mut self) {
        self.stages.iter_mut().for_each(Stage::reset);
    }
    /// Follow what the interface knows about the song, for live keys.
    pub fn listen(&mut self, board: Arc<Board>) {
        self.board = Some(board);
    }
    /// The chords of a track for everything that asks for them.
    fn chords(&mut self, track: u16, list: &[(Time, u16)]) {
        for (stage, source) in self.stages.iter_mut().zip(&self.sources) {
            if let Some(x) = stage.extra.as_mut().filter(|_| *source == Some(track)) {
                x.chords(list);
            }
        }
    }
    fn idle(&self) -> bool {
        self.stages.iter().all(Stage::idle)
    }
    /// The patches among the effects, which make notes by themselves.
    fn patches(&mut self) -> impl Iterator<Item = &mut Speaker> {
        self.stages
            .iter_mut()
            .filter_map(|s| s.patch.as_deref_mut())
    }
    /// Whether an effect listens to controllers.
    pub fn hears(&self) -> bool {
        self.stages.iter().any(|s| s.patch.is_some())
    }
    /// Give all input before `until`, in order, and get everything that sounds
    /// before then. The result does not depend on how time is divided.
    pub fn run(&mut self, input: &[Event], until: Time) -> &[Event] {
        self.run_with(input, until, None)
    }
    /// The same with what tells where moving settings are.
    pub(super) fn run_with(
        &mut self,
        input: &[Event],
        until: Time,
        turn: Option<Reading>,
    ) -> &[Event] {
        if let Some(board) = &self.board {
            board.tick(until);
        }
        let now = more::Now {
            grid: self.board.as_ref().map_or(0, |b| b.shift()),
            board: self.board.as_deref(),
            keys: &self.keys,
            turn: turn.filter(|_| self.moves),
        };
        self.to.clear();
        self.to.extend_from_slice(input);
        for stage in &mut self.stages {
            std::mem::swap(&mut self.from, &mut self.to);
            self.to.clear();
            stage.run(&self.from, until, &mut self.to, &now);
        }
        &self.to
    }
}

// ------------------------------------------------------------- playing a clip

/// Converts engine time to frames of the sequence's own audio.
#[derive(Clone, Debug)]
pub struct Timing {
    scale: f64,
    swing: f64,
    groove: Option<Groove>,
    /// Along the tempo map, instead of at one tempo.
    flow: Option<Flow>,
}
impl Timing {
    pub fn new(bpm: impl Into<Bpm>, swing: u8, groove: Option<Groove>) -> Self {
        Self {
            scale: RATE as f64 * 60. / (bpm.into().f64() * PPQ as f64),
            swing: swing as f64 / 100.,
            groove: groove.filter(|g| g.shuffle > 0),
            flow: None,
        }
    }
    /// The same for a clip that runs along the tempo map.
    pub fn along(&self, flow: Option<&Flow>) -> Self {
        Self {
            flow: flow.cloned(),
            ..self.clone()
        }
    }
    /// Ticks at a frame, as swing and groove left them.
    fn swung(&self, frame: u64) -> f64 {
        match &self.flow {
            Some(f) => f.tick(frame as f64),
            None => frame as f64 / self.scale,
        }
    }
    pub fn frame(&self, t: Time) -> u64 {
        // Swing delays each odd sixteenth, exactly as the classic bar does.
        let tick = stretch(t as f64 / SUB as f64, STEP as f64, self.swing);
        let tick = self.groove.map_or(tick, |g| g.shift(tick));
        match &self.flow {
            Some(f) => f.frame(tick),
            None => (tick * self.scale).round() as u64,
        }
    }
    /// The tick that sounds at `frame`, between ticks. Notes recorded there
    /// are heard where they were played.
    #[allow(dead_code)] // Classic records no notes into slots.
    pub fn tick(&self, frame: u64) -> f64 {
        let tick = self.swung(frame);
        let tick = self.groove.map_or(tick, |g| g.unshift(tick));
        unstretch(tick, STEP as f64, self.swing)
    }
    /// First time that falls on `frame` or later.
    fn time(&self, frame: u64) -> Time {
        let tick = self.swung(frame);
        let tick = self.groove.map_or(tick, |g| g.unshift(tick));
        let mut t = (unstretch(tick, STEP as f64, self.swing) * SUB as f64) as Time;
        while t > 0 && self.frame(t - 1) >= frame {
            t -= 1;
        }
        while self.frame(t) < frame {
            t += 1;
        }
        t
    }
}

/// What an instrument is told, in timeline frames.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cue {
    pub frame: u64,
    pub id: u64,
    pub on: bool,
    pub key: u8,
    pub velocity: u8,
    /// MIDI channel, from zero. Only effects set another one.
    pub channel: u8,
    pub expression: Expression,
    /// When the release is due, if that is known.
    pub until: Option<u64>,
    /// Frames a slide takes.
    pub glide: u64,
}

/// What a patch says besides notes, in timeline frames.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aside {
    pub frame: u64,
    pub event: Event,
}

/// Everything about a track that its passes share.
pub struct Plan {
    notes: Vec<Note>,
    /// Which of them belong together, for clips with notes of their own.
    phrases: Vec<clips::Phrase>,
    fx: Chain,
    play: Play,
    sections: Arc<[Section]>,
    seed: u64,
    bpm: Bpm,
    straight: Timing,
    groovy: Option<Timing>,
    /// The slowest and fastest tempo of clips along the tempo map.
    range: Option<(f64, f64)>,
    /// The keys of the project, if an effect follows them.
    tonal: Box<key::Tonal>,
    /// Chords of other tracks that its effects ask for.
    chords: Vec<(u16, Chords)>,
    /// Settings of the effects that move.
    moving: Moving,
    /// What `ahead` says.
    early: u64,
}
/// One play of part of a sequence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    /// Frame where it starts, on whatever clock the notes are asked for.
    pub start: u64,
    /// Source frames it plays.
    pub from: u64,
    pub to: u64,
    /// Plays of the same material before this one, without a gap.
    pub cycle: u32,
    /// Leave the project's groove out.
    pub straight: bool,
    pub song: Song,
}
impl Span {
    pub fn end(&self) -> u64 {
        self.start + self.to - self.from
    }
}
/// Where a pass lies in the song, which decides about fills.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Song {
    /// Timeline frame where the pass starts. A clip that takes over the
    /// position of another may have started before the timeline, in theory.
    pub at: i64,
    /// Length of the loop the timeline runs in, or zero.
    pub lap: u64,
    /// Where that loop begins, unless it is the whole song.
    #[serde(default, skip_serializing_if = "zero")]
    pub from: u64,
}
fn zero(x: &u64) -> bool {
    *x == 0
}
impl Song {
    pub fn new(at: i64, lap: Option<launcher::Lap>) -> Self {
        Self {
            at,
            lap: lap.map_or(0, |l| l.len()),
            from: lap.map_or(0, |l| l.from),
        }
    }
    pub(super) fn frame(self, after: i64) -> u64 {
        let at = self.at + after;
        let from = self.from as i64;
        if self.lap > 0 && (from == 0 || at >= from) {
            (from + (at - from).rem_euclid(self.lap as i64)) as u64
        } else {
            at.max(0) as u64
        }
    }
}

/// Which play of its notes a printed clip holds. The arrangement works this
/// out from what lies next to each other, but a launched clip counts from its
/// launch, may begin in the middle and may end early. Like fades, this belongs
/// to the source and survives moves, trims and splits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Turn {
    /// Source frames of the whole play.
    pub from: u64,
    pub to: u64,
    pub cycle: u32,
    /// Set if fills came from another place in the song than the clip's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub song: Option<Song>,
    /// Frames after the start of the play when all of it fell silent, tails
    /// included, because something else took over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hush: Option<u64>,
}
impl Turn {
    pub(super) fn valid(&self) -> bool {
        self.from < self.to
            && self.to <= MAX_FRAMES
            && self.hush.is_none_or(|h| h <= 2 * MAX_FRAMES)
            && self.song.is_none_or(|s| {
                s.at.unsigned_abs() <= 2 * MAX_FRAMES && s.lap <= MAX_FRAMES && s.from <= MAX_FRAMES
            })
    }
    /// A clip that was made longer than its play is a clip like any other.
    pub(super) fn covers(&self, c: &Clip) -> bool {
        self.from <= c.offset && c.offset + c.len <= self.to
    }
}

/// Counts how often the same material has played, for clips in order of their
/// start. What follows without a gap counts on. `K` tells material apart that
/// has the same frames.
pub(super) struct Tally<K> {
    /// Source ranges played since the last gap, with their count.
    seen: Vec<(K, (u64, u64), u32)>,
    end: u64,
}
impl<K: PartialEq> Tally<K> {
    const GAP: u64 = RATE as u64 / 100;
    pub fn new() -> Self {
        Self {
            seen: vec![],
            end: 0,
        }
    }
    /// The next clip lies here.
    pub fn at(&mut self, c: &Clip) {
        if c.start > self.end + Self::GAP {
            self.seen.clear();
        }
        self.end = self.end.max(c.end());
    }
    /// The number that a play of some material has.
    pub fn next(&self, key: &K, (from, to): (u64, u64)) -> u32 {
        let before = self.seen.iter().filter(|(k, s, _)| s.0 < to && from < s.1 && k == key);
        before.map(|s| s.2 + 1).max().unwrap_or(0)
    }
    pub fn played(&mut self, key: K, range: (u64, u64), cycle: u32) {
        self.seen.retain(|(k, s, _)| *s != range || *k != key);
        self.seen.push((key, range, cycle));
    }
    /// The last play goes on up to here.
    pub fn goes_on(&mut self, to: u64) {
        if let Some(s) = self.seen.last_mut() {
            s.1 .1 = to;
        }
    }
}

/// One play of a sequence in an arrangement.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    /// Timeline frame where the play starts, heard or not.
    pub start: i64,
    pub turn: Turn,
    pub straight: bool,
    pub silent: bool,
    /// The frames its clips cover. Notes end with the last one.
    pub begin: u64,
    pub end: u64,
    pub clips: Vec<Clip>,
    /// Its place was printed, not worked out.
    printed: bool,
}
impl Part {
    /// How it runs along the tempo map.
    pub fn flow(&self) -> Option<&Flow> {
        self.clips[0].flow.as_ref()
    }
    /// Whether what it holds at its end rings on.
    pub fn rings(&self) -> bool {
        self.clips.last().is_some_and(Clip::rings)
    }
    /// The span on a clock that is `shift` ahead of the timeline.
    pub fn span(&self, shift: u64) -> Span {
        Span {
            start: (self.start + shift as i64) as u64,
            from: self.turn.from,
            to: self.turn.to,
            cycle: self.turn.cycle,
            straight: self.straight,
            song: self.song(),
        }
    }
    fn song(&self) -> Song {
        self.turn.song.unwrap_or(Song::new(self.start, None))
    }
}

/// Something needs the sound of a track that only live play makes. Whoever can
/// bounce it may offer that.
#[derive(Clone, Debug)]
pub struct Unplayed(pub String, pub &'static str);
impl std::fmt::Display for Unplayed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Bounce {} first. {}", self.0, self.1)
    }
}
impl std::error::Error for Unplayed {}

impl Session {
    /// Edits that process a track's stored audio need notes that play just as
    /// they are written, with instrument settings that stand still. Everything
    /// else has to be bounced first.
    pub fn written(&self, track: usize) -> Result<()> {
        let t = self.tracks.get(track).context("Select a track")?;
        match self.played(t) {
            None => Ok(()),
            Some(why) => bail!(Unplayed("this track".into(), why)),
        }
    }
    /// Why a track's stored audio is not what is heard of its notes, if so. This
    /// holds alike for every instrument.
    pub fn played(&self, t: &Track) -> Option<&'static str> {
        let l = &t.lane;
        let notes = t.sequence().is_ok();
        let plugin = l.plugin.as_ref().filter(|_| !l.bypass);
        if plugin.is_some_and(|p| p.instrument()) {
            Some("A plug-in plays its notes")
        } else if l.modular.active() && notes {
            Some("Its modular patch plays its notes")
        } else if t.flows() {
            Some("Its notes follow a changing tempo")
        } else if t.sequence().is_ok_and(|q| Plan::used(self, t, &q)) {
            Some("Its note effects, operators or groove play live")
        } else if crate::audio::automation::moves(l) {
            Some("Its instrument automation plays live")
        } else if l.sound.follows() && notes {
            Some("Its devices follow its notes")
        } else {
            None
        }
    }
}

impl Plan {
    /// The plan of a track whose notes need the engine, or None if they play
    /// just as they are written.
    pub fn of(s: &Session, t: &Track, sections: Arc<[Section]>) -> Option<Self> {
        let seq = t.sequence().ok()?;
        if !Self::used(s, t, &seq) {
            return None;
        }
        let chords = Self::listen(s, t, &seq.fx, &sections);
        Some(Self {
            chords,
            ..Self::within(s, t, &seq, sections)
        })
    }
    /// With what the notes of a track take from the project besides chords.
    fn within(s: &Session, t: &Track, seq: &Sequence, sections: Arc<[Section]>) -> Self {
        let mut plan = Self::new(seq, t.lane.swing, s.play, sections);
        plan.moving = crate::audio::automation::note_dials(&t.lane);
        if plan.fx.follows_with(&plan.moving) {
            plan.tonal = s.tonal.clone();
        }
        let flows = t.lane.clips.iter().filter_map(|c| c.flow.as_ref());
        let range = flows.map(Flow::range);
        plan.range = range.reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)));
        plan.early = plan.look_ahead();
        plan
    }
    /// Whether the notes of a track need the engine.
    fn used(s: &Session, t: &Track, seq: &Sequence) -> bool {
        let groove = s.play.groove.audible() && !seq.straight;
        seq.fx.active()
            || seq.notes.iter().any(|n| !n.ops.is_default())
            // Rendered audio cannot follow modulators.
            || crate::audio::modulation::plays_live(&t.lane)
            || groove && t.lane.clips.iter().any(|c| !c.straight)
            || groove && t.lane.slots.iter().flatten().flatten().any(|c| !c.straight)
            || t.flows()
            // The audio of a clip ends with it.
            || t.lane.all_clips().any(Clip::rings)
    }
    pub(crate) fn new(seq: &Sequence, swing: u8, play: Play, sections: Arc<[Section]>) -> Self {
        let groove = Some(play.groove).filter(|g| g.audible() && !seq.straight);
        // Which knobs move them outside is nothing that can be heard.
        let bare = |d: &Device| Device {
            remotes: Book::default(),
            ..d.clone()
        };
        if seq.fx.active() {
            crate::session::expression::stock();
        }
        let mut plan = Self {
            notes: seq.notes.clone(),
            phrases: seq.phrases.clone(),
            fx: Chain(seq.fx.0.iter().map(bare).collect()),
            play,
            sections,
            seed: hash(play.seed as u64, seq.seed as u64),
            bpm: seq.bpm,
            straight: Timing::new(seq.bpm, swing, None),
            groovy: groove.map(|g| Timing::new(seq.bpm, swing, Some(g))),
            range: None,
            tonal: Default::default(),
            chords: vec![],
            moving: Moving::default(),
            early: 0,
        };
        plan.early = plan.look_ahead();
        plan
    }
    /// Settings of its effects that move, in the order a `Look` counts them.
    pub fn moving(&self) -> &Moving {
        &self.moving
    }
    /// Frames that its effects look ahead at most, with room for what swing
    /// and groove do to them.
    pub fn ahead(&self) -> u64 {
        self.early
    }
    fn look_ahead(&self) -> u64 {
        match self.fx.wait_with(&self.moving) {
            0 => 0,
            wait => self.longest(wait + 2 * PPQ as Time * SUB),
        }
    }
    /// The most frames that a stretch of engine time can take.
    fn longest(&self, time: Time) -> u64 {
        let frames = self.straight.frame(time);
        match self.range {
            Some((slow, _)) => (frames as f64 * (self.bpm.f64() / slow).max(1.)).ceil() as u64,
            None => frames,
        }
    }
    /// Just the notes, for the audio kept with a track.
    pub(super) fn written(seq: &Sequence, swing: u8, sections: Arc<[Section]>) -> Self {
        let mut seq = seq.clone();
        seq.fx = Chain::default();
        seq.notes
            .iter_mut()
            .for_each(|n| n.ops = Operators::default());
        Self::new(&seq, swing, Play::default(), sections)
    }
    /// The tempo map, if notes run along more than one tempo.
    pub(crate) fn winds(&self) -> Option<&Arc<[Section]>> {
        let winds = self.range.is_some() && !flow::even_map(&self.sections);
        winds.then_some(&self.sections)
    }
    /// Whether both play the same notes the same way.
    pub fn same(&self, other: &Self) -> bool {
        let swing = |p: &Self| p.straight.swing;
        (&self.notes, &self.fx, self.play, self.seed, self.bpm)
            == (&other.notes, &other.fx, other.play, other.seed, other.bpm)
            && self.phrases == other.phrases
            && swing(self) == swing(other)
            && self.groovy.is_some() == other.groovy.is_some()
            && self.sections == other.sections
            && self.tonal == other.tonal
            && self.chords == other.chords
            && self.moving == other.moving
    }
    /// Whether it matters where in the song a pass lies.
    pub fn fills(&self) -> bool {
        let fill = |n: &Note| matches!(n.ops.occurrence, Occurrence::Fill | Occurrence::NotFill);
        self.play.fill >= 2 && self.notes.iter().any(fill)
    }
    /// Frames a pass can go on after its last source frame.
    pub fn tail(&self) -> u64 {
        let longest = self.notes.iter().map(|n| n.len).max().unwrap_or(0) as Time * SUB;
        // Milliseconds are the most ticks where the tempo is highest, but a ball
        // comes to rest later where it is slow.
        let all = self.range.map_or([self.bpm; 2], |r| {
            [self.bpm.min(r.0.into()), self.bpm.max(r.1.into())]
        });
        let tail = |bpm| self.fx.tail_with(&self.moving, longest, unit(bpm));
        let tail = tail(all[0]).max(tail(all[1]));
        // Swing and groove move notes by less than two steps.
        self.longest(tail + 4 * PPQ as Time * SUB)
    }
    /// Groups the clips of a lane into passes. A split clip stays one pass.
    /// Repeats that follow each other without a gap count up, and printed clips
    /// say for themselves which play they are.
    pub fn parts(clips: &[Clip]) -> Vec<Part> {
        Self::places(clips).0
    }
    /// The same, with the part of each clip. Silent clips keep their turn. The
    /// end of a printed hand-over has no notes and belongs to no part.
    pub fn places(clips: &[Clip]) -> (Vec<Part>, Vec<Option<usize>>) {
        let mut order: Vec<_> = (0..clips.len())
            .filter(|&i| clips[i].sounds_notes())
            .collect();
        order.sort_by_key(|&i| (clips[i].start, clips[i].offset));
        let mut out: Vec<Part> = vec![];
        let mut places = vec![None; clips.len()];
        let mut tally = Tally::new();
        for i in order {
            let c = &clips[i];
            tally.at(c);
            let (from, to) = (c.offset, c.offset + c.len);
            let turn = c.turn.filter(|t| t.covers(c));
            let start = c.start as i64 - c.offset as i64;
            let joins = out.last().is_some_and(|p| {
                (p.end, p.straight, p.silent) == (c.start, c.straight, c.silent)
                    && p.clips[0].flow == c.flow
                    && p.start - p.turn.from as i64 == start
                    && match turn {
                        Some(t) => {
                            // Rounds that keep a tempo differ by a frame.
                            p.printed
                                && p.turn.to.abs_diff(t.to) <= 1
                                && (p.turn.from, p.turn.cycle, p.turn.song)
                                    == (t.from, t.cycle, t.song)
                        }
                        None => !p.printed,
                    }
            });
            if joins {
                places[i] = Some(out.len() - 1);
                let p = out.last_mut().unwrap();
                p.end = c.end();
                match turn {
                    Some(t) => p.turn.hush = p.turn.hush.or(t.hush),
                    None => p.turn.to = to,
                }
                p.clips.push(c.clone());
                tally.goes_on(to);
                continue;
            }
            let turn = turn.unwrap_or_else(|| Turn {
                from,
                to,
                cycle: tally.next(&(), (from, to)),
                song: None,
                hush: None,
            });
            tally.played((), (from, to), turn.cycle);
            places[i] = Some(out.len());
            out.push(Part {
                start: start + turn.from as i64,
                turn,
                straight: c.straight,
                silent: c.silent,
                begin: c.start,
                end: c.end(),
                clips: vec![c.clone()],
                printed: c.turn.is_some_and(|t| t.covers(c)),
            });
        }
        (out, places)
    }
    /// The keys that a span goes through, wherever it lies in the song.
    fn keys(&self, span: &Span, timing: &Timing) -> Keys {
        let mut out: Vec<(Time, Option<key::Key>)> = vec![];
        let mut at = span.from;
        while !self.tonal.is_default() && at < span.to {
            let place = span.song.frame((at - span.from) as i64);
            let key = self.tonal.at(place);
            if out.last().is_none_or(|k| k.1 != key) {
                out.push((timing.time(at), key));
            }
            // Up to the next change, or to the end of a loop around it all.
            let lap = Some(span.song.from + span.song.lap).filter(|e| *e > place);
            let next = self.tonal.next(place).into_iter().chain(lap).min();
            match next {
                Some(next) => at += next - place,
                None => break,
            }
        }
        out.into()
    }
    pub fn pass(&self, span: Span) -> Pass {
        self.pass_along(span, None)
    }
    /// The same for a clip that runs along the tempo map.
    pub fn pass_along(&self, span: Span, flow: Option<&Flow>) -> Pass {
        self.pass_over(span, flow, false)
    }
    /// Frames that a note can go on after the end of a clip that lets it ring.
    pub fn longest_note(&self) -> u64 {
        let longest = self.notes.iter().map(|n| n.len).max().unwrap_or(0);
        self.longest((longest + 2 * PPQ) as Time * SUB)
    }
    /// The notes of the phrases that a stretch of the tape lies in, from the
    /// number of the first on. Nothing outside of them can be told in it.
    fn own_notes(&self, first: Time, last: Time) -> std::ops::Range<usize> {
        if self.phrases.is_empty() {
            return 0..self.notes.len();
        }
        let at = |t: Time| {
            let k = self
                .phrases
                .partition_point(|p| p.start() as Time * SUB <= t);
            &self.phrases[k.max(1) - 1]
        };
        let (from, to) = (at(first).start(), at((last - 1).max(first)).end());
        self.notes.partition_point(|n| n.tick < from)..self.notes.partition_point(|n| n.tick < to)
    }
    /// What random choices know the start of a note by.
    fn mark(&self, tick: u32) -> u64 {
        let k = self.phrases.partition_point(|p| p.start() <= tick);
        match k.checked_sub(1).map(|k| &self.phrases[k]) {
            Some(p) => (tick as i64 - p.start() as i64 + p.base as i64) as u64,
            None => tick as u64,
        }
    }
    /// The same, where notes that are held at the end may ring on.
    pub fn pass_over(&self, span: Span, flow: Option<&Flow>, ring: bool) -> Pass {
        let timing = self.groovy.as_ref().filter(|_| !span.straight);
        let accent = timing.is_some() && self.play.groove.accent > 0;
        let timing = timing.unwrap_or(&self.straight).along(flow);
        let seed = hash(self.seed, span.cycle as u64);
        let mut input = vec![];
        let first = timing.time(span.from);
        let last = {
            let t = timing.time(span.to);
            if timing.frame(t) > span.to {
                t - 1
            } else {
                t
            }
        };
        let mut end = last;
        let mut note = |a: Time, b: Time, id: u64, velocity: u8, n: &Note| {
            let (on, off) = (timing.frame(a), timing.frame(b));
            if on >= span.to || off <= span.from {
                return;
            }
            let whole = (a, b);
            let a = if on < span.from { first } else { a };
            let b = if off > span.to && !ring { last } else { b }.max(a + 1);
            end = end.max(b);
            // A note that comes in late or ends early keeps its place on
            // the curves.
            let share = |t: Time| (t - whole.0) as f64 / (whole.1 - whole.0).max(1) as f64;
            let mut expression = n.expression.part(share(a), share(b));
            if !expression.carry.is_empty() {
                // Its curves count from its attack, or from the first of all if
                // they go on through repeats.
                let from = match expression.carry.steady() {
                    true => n.tick as Time * SUB,
                    false => whole.0,
                };
                let frames = on.max(span.from) - timing.frame(from).min(on);
                let beats = (a - from).max(0) as u64 * (QUARTER / (PPQ as u64 * SUB as u64));
                expression.carry = expression.carry.later(beats, frames);
            }
            input.push(Event {
                expression,
                ..Event::on(a, id, n.key, velocity, b - a)
            });
            input.push(Event::off(b, id));
        };
        // Whether anything played at the last attack, and at this one.
        let (mut previous, mut now, mut tick) = (false, None, 0);
        for n in &self.notes[self.own_notes(first, last)] {
            if n.tick != tick {
                previous = now.take().unwrap_or(previous);
                tick = n.tick;
            }
            let o = &n.ops;
            if o.mute {
                continue;
            }
            let id = hash(self.mark(n.tick), n.key as u64);
            let fill = || {
                let at = timing.frame(n.tick as Time * SUB) as i64;
                let at = span.song.frame(at - span.from as i64);
                self.play.fills(&self.sections, at)
            };
            let on = o.plays((seed, span.cycle), id, || previous, fill);
            now = Some(now.unwrap_or(false) || on);
            if !on {
                continue;
            }
            let (at, len) = (n.tick as Time * SUB, n.len as Time * SUB);
            if o.attacks(n.len as f64) <= 1 {
                note(at, at + len, id, n.velocity, n);
                continue;
            }
            let place = |share: f64| (share * len as f64).round() as Time;
            o.each_attack(n.len as f64, len, place, |i, (from, to), level| {
                let velocity = loud(n.velocity as f32 * level);
                note(at + from, at + to, child(0, id, i as u64), velocity, n);
            });
        }
        input.push(Event::close(end));
        input.sort_unstable();
        let chords = self.chords.iter();
        let chords = chords.map(|(id, list)| (*id, self.chords(list, &span, &timing)));
        let setup = Setup {
            fx: self.fx.clone(),
            moving: self.moving.clone(),
            seed: hash(seed, 0xF0),
            bpm: self.bpm,
            flow: flow.cloned(),
            chords: chords.collect(),
            keys: self.keys(&span, &timing),
            first,
            skip: None,
        };
        let accent = accent.then_some(self.play.groove);
        let limit = match ring {
            true => span.to.max(timing.frame(end)),
            false => span.to,
        };
        Pass::new(input, setup, timing, accent, span, (end, limit))
    }
}

#[cfg(test)]
mod joint_tests;
#[cfg(test)]
mod more_tests;
#[cfg(test)]
mod moving_tests;
#[cfg(test)]
mod tests {
    use super::*;
    use Kind::*;

    /// Start tick, end tick, key and velocity.
    pub(super) type Plain = (i64, i64, u8, u8);

    pub(super) fn events(notes: &[Plain], known: bool) -> Vec<Event> {
        let mut out = vec![];
        for (i, &(on, off, key, velocity)) in notes.iter().enumerate() {
            let len = if known { off - on } else { 0 };
            let id = i as u64 + 1;
            out.push(Event::on(on * SUB, id, key, velocity, len * SUB));
            out.push(Event::off(off * SUB, id));
        }
        out
    }
    pub(super) fn drive(
        chain: &[Device],
        mut input: Vec<Event>,
        end: i64,
        chunk: Time,
    ) -> Vec<Event> {
        let chain = Chain(chain.to_vec());
        assert!(chain.valid());
        input.push(Event::close(end * SUB));
        input.sort_unstable();
        let mut engine = Engine::new(&chain, 7, 120);
        // Every effect says how long it can go on for, and none may be heard
        // for longer. What it still has to forget takes sixteen bars at most.
        let of = |act: Act| input.iter().filter(move |e| e.act == act);
        let length = |on: &Event| Some(of(Act::Off).find(|e| e.id == on.id)?.at - on.at);
        let longest = of(Act::On).filter_map(length).max().unwrap_or(0);
        let last = input.last().map_or(0, |e| e.at) + chain.wait();
        let ends = chain.0.iter().fold(last, |at, d| {
            at + d.tail(longest + at - last, unit(120.into()))
        });
        let mut out = vec![];
        let (mut now, mut next) = (0, 0);
        while next < input.len() || !engine.idle() {
            now += chunk;
            let n = next + input[next..].partition_point(|e| e.at < now);
            out.extend_from_slice(engine.run(&input[next..n], now));
            next = n;
            let most = ends + chunk + 16 * BAR as Time * SUB;
            assert!(now <= most, "never ends: {chain:?}");
        }
        let mut open = vec![];
        for e in &out {
            let known = open.iter().position(|id| *id == e.id);
            match (e.act, known) {
                (Act::On, _) => open.push(e.id),
                (Act::Off, Some(i)) => drop(open.swap_remove(i)),
                _ => continue,
            }
            assert!(e.at <= ends + SUB, "goes on for too long: {chain:?}");
        }
        out
    }
    /// Pair attacks with releases, and check that every note ends.
    pub(super) fn pairs(events: &[Event]) -> Vec<Plain> {
        let mut out: Vec<(u64, Plain)> = vec![];
        for e in events {
            let at = e.at / SUB;
            match e.act {
                Act::On => out.push((e.id, (at, -1, e.key, e.velocity))),
                Act::Off => {
                    if let Some(n) = out.iter_mut().rfind(|n| n.0 == e.id && n.1 .1 < 0) {
                        n.1 .1 = at;
                    }
                }
                Act::Close | Act::Control | Act::Shape => {}
            }
        }
        assert!(out.iter().all(|n| n.1 .1 >= n.1 .0), "{out:?}");
        out.into_iter().map(|n| n.1).collect()
    }
    /// What a chain makes of some notes. However time is divided, and whether
    /// or not the lengths are known in advance, the answer is the same.
    pub(super) fn play(chain: &[Device], notes: &[Plain], end: i64) -> Vec<Plain> {
        let whole = drive(chain, events(notes, true), end, 50_000 * SUB);
        for chunk in [SUB, 7 * SUB + 5, 480 * SUB] {
            assert_eq!(drive(chain, events(notes, true), end, chunk), whole);
        }
        let all = pairs(&whole);
        let live = drive(chain, events(notes, false), end, 16 * SUB);
        assert_eq!(pairs(&live), all, "live input differs");
        all
    }
    pub(super) fn keys(notes: &[Plain]) -> Vec<u8> {
        notes.iter().map(|n| n.2).collect()
    }
    const TRIAD: [Plain; 3] = [(0, 960, 60, 100), (0, 960, 64, 90), (0, 960, 67, 80)];

    #[test]
    fn arpeggiator_orders_and_gate() {
        let arp = |mode| Device::new(Arpeggiator).with(arp::MODE, mode);
        let up = play(&[arp(0)], &TRIAD, 960);
        assert_eq!(
            up[..4],
            [
                (0, 96, 60, 100),
                (120, 216, 64, 90),
                (240, 336, 67, 80),
                (360, 456, 60, 100)
            ]
        );
        assert_eq!(up.len(), 8);
        let line = |mode| keys(&play(&[arp(mode)], &TRIAD, 960));
        assert_eq!(line(1), [67, 64, 60, 67, 64, 60, 67, 64]);
        // The outer notes once, then twice.
        assert_eq!(line(2), [60, 64, 67, 64, 60, 64, 67, 64]);
        assert_eq!(line(3), [60, 64, 67, 67, 64, 60, 60, 64]);
        let two = arp(2).with(arp::OCTAVES, 2);
        let wide = keys(&play(&[two], &TRIAD, 960));
        assert_eq!(wide, [60, 64, 67, 72, 76, 79, 76, 72]);
        // Played high to low, a grid step apart.
        let rolled = [(0, 960, 67, 90), (10, 960, 60, 90), (20, 960, 64, 90)];
        let played = keys(&play(&[arp(4)], &rolled, 960));
        assert_eq!(played[..7], [67, 60, 64, 67, 60, 64, 67]);
        let random = line(5);
        assert_eq!(random, line(5));
        assert!(random.iter().all(|k| [60, 64, 67].contains(k)));
        assert!((1..8).any(|i| random[i] != random[0]));
        let chord = play(&[arp(6).with(arp::RATE, 11)], &TRIAD, 960);
        assert_eq!(keys(&chord), [60, 64, 67, 60, 64, 67]);
        assert_eq!((chord[3].0, chord[3].1), (480, 480 + 384));
        // One key repeats, in every order.
        for mode in 0..7 {
            let one = keys(&play(&[arp(mode)], &TRIAD[..1], 960));
            assert_eq!(one, [60; 8]);
        }
        // Dotted and triplet rates.
        for (rate, ticks) in [(4, 90), (3, 80), (6, 160), (10, 360)] {
            let steps = play(&[arp(0).with(arp::RATE, rate)], &TRIAD, 960);
            assert_eq!(steps[1].0, ticks);
        }
    }

    #[test]
    fn arpeggiator_pattern_hold_and_start() {
        let mut d = Device::new(Arpeggiator).with(arp::LENGTH, 3);
        d.pattern()[1] = Step {
            velocity: 50,
            gate: 50,
            pitch: 12,
            ..Step::default()
        };
        d.pattern()[2].velocity = 0;
        let out = play(&[d.clone()], &TRIAD[..1], 960);
        assert_eq!(
            out[..3],
            [(0, 96, 60, 100), (120, 168, 72, 50), (360, 456, 60, 100)]
        );
        // Without hold the last note stops with its key, with hold the chord
        // goes on until another one is played.
        let plain = Device::new(Arpeggiator).with(arp::GATE, 200);
        let short = [(0, 130, 60, 100), (480, 500, 70, 100)];
        let out = play(std::slice::from_ref(&plain), &short, 960);
        assert_eq!(
            out,
            [(0, 130, 60, 100), (120, 130, 60, 100), (480, 500, 70, 100)]
        );
        let held = plain.with(arp::HOLD, 1).with(arp::GATE, 100);
        let out = play(&[held], &short, 960);
        assert_eq!(keys(&out), [60, 60, 60, 60, 70, 70, 70, 70]);
        assert_eq!(out.last().unwrap().1, 960);
        // Steps lie on the grid, or start with the key.
        let late = [(50, 960, 60, 100)];
        for (start, at) in [(0, 50), (1, 120)] {
            let d = Device::new(Arpeggiator).with(arp::START, start);
            assert_eq!(play(&[d], &late, 960)[0].0, at);
        }
        // On the grid, the pattern keeps its place between chords.
        let mut d = Device::new(Arpeggiator)
            .with(arp::START, 1)
            .with(arp::LENGTH, 4);
        d.pattern()[2].pitch = 7;
        let out = play(&[d], &[(0, 100, 60, 90), (240, 360, 60, 90)], 960);
        assert_eq!(keys(&out), [60, 67]);
    }

    #[test]
    fn multi_note_transpose_scale_and_filter() {
        let one = [(0, 100, 60, 100)];
        let chord = Device::new(Chord).with(3, 50);
        let out = play(std::slice::from_ref(&chord), &one, 200);
        assert_eq!(
            out,
            [(0, 100, 60, 100), (0, 100, 64, 100), (0, 100, 67, 50)]
        );
        let bare = play(&[chord.with(16, 0)], &[(0, 9, 126, 100)], 20);
        assert_eq!(bare, []);
        let up = Device::new(Transpose).with(0, -3).with(1, 1);
        assert_eq!(keys(&play(&[up], &one, 200)), [69]);
        let top = Device::new(Transpose).with(1, 4);
        assert_eq!(
            keys(&play(&[top], &[(0, 9, 79, 1), (0, 9, 80, 1)], 20)),
            [127]
        );
        // C# to F# against C major.
        let run: Vec<_> = (61..=66).map(|k| (k as i64, k as i64 + 5, k, 90)).collect();
        for (mode, want) in [
            (0, vec![60, 62, 62, 64, 65, 65]),
            (1, vec![62, 62, 64, 64, 65, 67]),
            (2, vec![60, 62, 62, 64, 65, 65]),
            (3, vec![62, 64, 65]),
        ] {
            let d = Device::new(Scale).with(2, mode);
            assert_eq!(keys(&play(&[d], &run, 200)), want, "mode {mode}");
        }
        for (i, (name, _)) in SCALES.iter().enumerate() {
            let count = (0..12).filter(|k| in_scale(*k, 0, i as i16)).count();
            let want = match *name {
                "Major penta" | "Minor penta" => 5,
                "Blues" | "Whole tone" => 6,
                "Chromatic" => 12,
                _ => 7,
            };
            assert_eq!(count, want, "{name}");
            assert!(name.len() <= 12 && in_scale(62, 2, i as i16));
        }
        let mixed = [(0, 9, 40, 90), (1, 9, 50, 20), (2, 9, 50, 90)];
        let d = Device::new(Filter).with(0, 45).with(2, 30);
        assert_eq!(play(std::slice::from_ref(&d), &mixed, 20), [mixed[2]]);
        assert_eq!(play(&[d.with(4, 1)], &mixed, 20), mixed[..2]);
    }

    #[test]
    fn echo_and_repeats() {
        let one = [(0, 100, 60, 100)];
        let d = Device::new(Echo).with(2, 50).with(4, 3);
        assert_eq!(
            play(std::slice::from_ref(&d), &one, 200),
            [
                (0, 100, 60, 100),
                (240, 340, 63, 50),
                (480, 580, 66, 25),
                (720, 820, 69, 13)
            ]
        );
        // A steady loss ends the echoes early.
        let d = d.with(0, 16).with(2, 100).with(3, -40);
        assert_eq!(play(&[d], &one, 200).len(), 3);
        let long = [(0, 960, 60, 100)];
        let d = Device::new(Repeats).with(5, -90).with(4, 50);
        let out = play(std::slice::from_ref(&d), &long, 960);
        let first = [(0, 60, 60, 100), (120, 180, 60, 70), (240, 300, 60, 40)];
        assert_eq!((out.len(), &out[..3]), (8, &first[..]));
        // Three hits over eight steps, then turned by one.
        let at = |d: Device| -> Vec<_> {
            let out = play(&[d], &long, 960);
            out.iter().map(|n| n.0 / 120).collect()
        };
        let d = Device::new(Repeats).with(1, 3).with(2, 8);
        assert_eq!(at(d.clone()), [0, 3, 6]);
        assert_eq!(at(d.clone().with(3, 1)), [2, 5, 7]);
        assert_eq!(at(d.with(6, 4)), [0, 3]);
        // The key cuts a hit it ends in.
        let out = play(&[Device::new(Repeats)], &[(0, 150, 60, 90)], 960);
        assert_eq!(out, [(0, 72, 60, 90), (120, 150, 60, 90)]);
    }

    #[test]
    fn velocity_and_humanize() {
        let one = |v| [(0i64, 100i64, 60u8, v)];
        let through = |d: &Device, v| play(std::slice::from_ref(d), &one(v), 200)[0].3;
        let d = Device::new(Velocity);
        assert_eq!([1, 64, 127].map(|v| through(&d, v)), [1, 64, 127]);
        let soft = d.clone().with(0, 50);
        assert!(through(&soft, 64) > 85 && through(&soft, 127) == 127);
        assert!(through(&d.clone().with(0, -50), 64) < 40);
        let range = d.clone().with(1, 40).with(2, 60);
        assert_eq!([1, 64, 127].map(|v| through(&range, v)), [40, 50, 60]);
        assert_eq!(through(&d.with(3, 33), 100), 33);

        let run: Vec<_> = (0..200).map(|i| (i * 100, i * 100 + 50, 60, 64)).collect();
        let d = Device::new(Humanize).with(0, 20).with(1, 10).with(2, 50);
        let out = play(std::slice::from_ref(&d), &run, 20_000);
        assert!((70..130).contains(&out.len()), "{}", out.len());
        // Twenty milliseconds are 19.2 ticks at this tempo. Lengths stay.
        assert!(out.iter().all(|n| n.0 % 100 < 20 && n.1 - n.0 == 50));
        assert!(out.iter().all(|n| (54..=74).contains(&n.3)));
        assert!(out.iter().any(|n| n.0 % 100 > 12) && out.iter().any(|n| n.3 > 70));
        assert_eq!(out, play(std::slice::from_ref(&d), &run, 20_000));
        assert_ne!(out, play(&[d.with(3, 1)], &run, 20_000));
    }

    #[test]
    fn length_latch_and_strum() {
        let two = [(0, 200, 60, 90), (480, 500, 62, 90)];
        let d = Device::new(Length);
        let spans = |out: Vec<Plain>| -> Vec<_> { out.iter().map(|n| (n.0, n.1)).collect() };
        assert_eq!(
            spans(play(std::slice::from_ref(&d), &two, 960)),
            [(0, 120), (480, 600)]
        );
        let scaled = d.clone().with(0, 1);
        let double = scaled.clone().with(2, 200);
        assert_eq!(spans(play(&[double], &two, 960)), [(0, 400), (480, 520)]);
        // Shortening needs the length in advance, which a live key cannot give.
        let half = drive(&[scaled], events(&two, true), 960, 480 * SUB);
        assert_eq!(spans(pairs(&half)), [(0, 100), (480, 490)]);
        let chord = [
            (0, 200, 60, 90),
            (5, 20, 64, 90),
            (480, 500, 62, 90),
            (490, 510, 65, 90),
        ];
        assert_eq!(
            spans(play(&[d.with(0, 2)], &chord, 960)),
            [(0, 480), (5, 480), (480, 960), (490, 960)]
        );

        let d = Device::new(Latch);
        assert_eq!(
            spans(play(std::slice::from_ref(&d), &chord, 960)),
            [(0, 480), (5, 480), (480, 960), (490, 960)]
        );
        // Every second press of a key turns it off.
        let taps: Vec<_> = (0..3).map(|i| (i * 100, i * 100 + 10, 60, 90)).collect();
        assert_eq!(
            spans(play(&[d.with(0, 1)], &taps, 960)),
            [(0, 100), (200, 960)]
        );

        let d = Device::new(Strum).with(0, 25);
        let out = play(std::slice::from_ref(&d), &TRIAD, 960);
        assert_eq!(
            out,
            [(0, 960, 60, 100), (24, 984, 64, 90), (48, 1008, 67, 80)]
        );
        let down = play(&[d.clone().with(1, 1)], &TRIAD, 960);
        assert_eq!(keys(&down), [67, 64, 60]);
        let mut twice = TRIAD.to_vec();
        twice.extend(TRIAD.map(|n| (n.0 + 1000, n.1 + 1000, n.2, n.3)));
        let turns = play(&[d.with(1, 2)], &twice, 2000);
        assert_eq!(keys(&turns), [60, 64, 67, 67, 64, 60]);
    }

    #[test]
    fn random_pitch_stays_in_scale_and_range() {
        let run: Vec<_> = (0..300).map(|i| (i * 10, i * 10 + 5, 60, 64)).collect();
        let d = Device::new(Random).with(2, 9).with(3, 10);
        let out = play(std::slice::from_ref(&d), &run, 4000);
        assert!(out.iter().all(|n| (48..=72).contains(&n.2)));
        assert!(out.iter().all(|n| in_scale(n.2 as i32, 9, 10)));
        let mut seen = keys(&out);
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), 11);
        let up = play(&[d.clone().with(1, 1)], &run, 4000);
        assert!(up.iter().all(|n| n.2 >= 60));
        let some = play(&[d.with(1, 2).with(4, 50).with(0, 5)], &run, 4000);
        let still = some.iter().filter(|n| n.2 == 60).count();
        assert!((120..260).contains(&still), "{still}");
    }

    #[test]
    fn devices_run_in_order_and_can_repeat_or_be_bypassed() {
        let one = [(0, 480, 60, 100)];
        let chord = Device::new(Chord);
        let mut octave = Device::new(Transpose).with(1, 1);
        let arp = Device::new(Arpeggiator);
        let out = play(&[chord.clone(), arp.clone()], &one, 480);
        assert_eq!(keys(&out), [60, 64, 67, 60]);
        // The other way round every step is a chord.
        let out = play(&[arp.clone(), chord.clone()], &one, 480);
        assert_eq!(out.len(), 12);
        assert_eq!(keys(&out[..3]), [60, 64, 67]);
        let twice = [octave.clone(), octave.clone()];
        assert_eq!(keys(&play(&twice, &one, 480)), [84]);
        octave.on = false;
        assert_eq!(keys(&play(&[octave.clone(), octave], &one, 480)), [60]);
        // Every note keeps a name of its own through all of them.
        let d = [chord, Device::new(Echo), Device::new(Chord), arp];
        let all = drive(&d, events(&one, true), 480, 480 * SUB);
        let mut ids: Vec<_> = all.iter().filter(|e| e.act == Act::On).collect();
        let count = ids.len();
        ids.sort_unstable_by_key(|e| e.id);
        ids.dedup_by_key(|e| e.id);
        assert_eq!(ids.len(), count);
        // A bypass leaves the choices of the devices after it alone.
        let run: Vec<_> = (0..40).map(|i| (i * 10, i * 10 + 5, 60, 64)).collect();
        let mut chain = [Device::new(Velocity).with(3, 64), Device::new(Random)];
        let before = play(&chain, &run, 480);
        chain[0].on = false;
        assert_eq!(before, play(&chain, &run, 480));
    }

    #[test]
    fn every_chain_ends_and_stays_within_its_limits() {
        // Each kind before each other kind, with values at both ends.
        let mut notes = TRIAD.to_vec();
        notes.extend((0..30).map(|i| (i * 31, i * 31 + 200, 40 + i as u8, 100)));
        let variants = |kind: Kind| {
            let ends: [fn(&Spec) -> i16; 3] = [|s| s.min, |s| s.max, |s| s.default];
            ends.map(|end| Device {
                values: kind.specs().iter().map(end).collect(),
                ..Device::new(kind)
            })
        };
        for a in Kind::ALL {
            for b in Kind::ALL {
                for (x, y) in variants(a).iter().zip(variants(b)) {
                    let chain = [x.clone(), y];
                    pairs(&drive(&chain, events(&notes, true), 1200, 4800 * SUB));
                }
            }
        }
        // A pile of chords is cut off instead of growing without end.
        let full = Device {
            values: vec![1; 17],
            ..Device::new(Chord)
        };
        let out = drive(&vec![full; 6], events(&notes, true), 1200, 4800 * SUB);
        assert!(out.len() < 200_000);
    }

    fn plan(seq: &Sequence, play: Play) -> Plan {
        Plan::new(seq, 0, play, Session::default().sections().into())
    }
    fn span(cycle: u32) -> Span {
        Span {
            start: 96_000 * cycle as u64,
            from: 0,
            to: 96_000,
            cycle,
            straight: false,
            song: Song::new(96_000 * cycle as i64, None),
        }
    }
    /// Attacks of one pass as (tick, key, velocity), at 120 BPM.
    fn heard(plan: &Plan, span: Span) -> Vec<(u64, u8, u8)> {
        let mut out = vec![];
        plan.pass(span).advance(u64::MAX / 4, |c| {
            if c.on {
                out.push(((c.frame - span.start) / 50, c.key, c.velocity));
            }
        });
        out
    }
    fn bar(notes: &[(u32, u8, Operators)]) -> Sequence {
        let mut seq = Sequence::new(120, 1);
        seq.notes = notes
            .iter()
            .map(|&(tick, key, ops)| Note {
                tick,
                key,
                len: 240.min(BAR - tick),
                velocity: 100,
                expression: Default::default(),
                ops,
            })
            .collect();
        assert!(seq.valid());
        seq
    }
    fn ops(change: impl FnOnce(&mut Operators)) -> Operators {
        let mut o = Operators::default();
        change(&mut o);
        o
    }

    #[test]
    fn operators_decide_what_each_play_sounds() {
        let on = |s: &Sequence, play: Play, cycle| -> Vec<u8> {
            let out = heard(&plan(s, play), span(cycle));
            out.iter().map(|n| n.1).collect()
        };
        let still = Play::default();
        let when = |x| ops(|o| o.occurrence = x);
        let s = bar(&[
            (0, 60, ops(|o| o.mute = true)),
            (0, 61, when(Occurrence::First)),
            (0, 62, when(Occurrence::NotFirst)),
            (0, 63, ops(|o| (o.cycles, o.mask) = (3, 0b101))),
        ]);
        assert_eq!(on(&s, still, 0), [61, 63]);
        assert_eq!(on(&s, still, 1), [62]);
        assert_eq!(on(&s, still, 2), [62, 63]);
        assert_eq!(on(&s, still, 3), [62, 63]);
        // Fills: always, or in the last of every two bars.
        let s = bar(&[
            (0, 60, when(Occurrence::Fill)),
            (0, 61, when(Occurrence::NotFill)),
        ]);
        assert_eq!(on(&s, still, 0), [61]);
        assert_eq!(on(&s, Play { fill: 1, ..still }, 0), [60]);
        let every = Play { fill: 2, ..still };
        for cycle in 0..4 {
            assert_eq!(on(&s, every, cycle), [if cycle % 2 == 1 { 60 } else { 61 }]);
        }
        // Conditions on the attack before. Muted notes are not there at all.
        let s = bar(&[
            (0, 60, when(Occurrence::First)),
            (240, 61, when(Occurrence::Previous)),
            (240, 71, when(Occurrence::NotPrevious)),
            (480, 62, ops(|o| o.mute = true)),
            (720, 63, when(Occurrence::NotPrevious)),
            (960, 64, when(Occurrence::NotPrevious)),
        ]);
        assert_eq!(on(&s, still, 0), [60, 61, 64]);
        assert_eq!(on(&s, still, 1), [71, 64]);
        // Chance is fair, and settled by the seed.
        let half: Vec<_> = (0..16)
            .map(|i| (i * 120, 60, ops(|o| o.chance = 50)))
            .collect();
        let s = bar(&half);
        let count = |play| (0..50).map(|c| on(&s, play, c).len()).sum::<usize>();
        assert!((340..460).contains(&count(still)));
        assert_eq!(on(&s, still, 3), on(&s, still, 3));
        assert_ne!(on(&s, still, 3), on(&s, still, 4));
        assert_ne!(
            heard(&plan(&s, still), span(3)),
            heard(&plan(&s, Play { seed: 1, ..still }), span(3))
        );
        let mut other = s.clone();
        other.seed = 5;
        assert_ne!(on(&s, still, 3), on(&other, still, 3));
        for (chance, n) in [(0, 0), (100, 16)] {
            let mut s = s.clone();
            s.notes.iter_mut().for_each(|n| n.ops.chance = chance);
            assert_eq!(on(&s, still, 9).len(), n);
        }
    }
    #[test]
    fn repeats_divide_a_note() {
        let split = |curve, ramp| {
            let o = ops(|o| (o.repeats, o.curve, o.ramp) = (4, curve, ramp));
            heard(&plan(&bar(&[(0, 60, o)]), Play::default()), span(0))
        };
        assert_eq!(
            split(0, -60),
            [(0, 60, 100), (60, 60, 80), (120, 60, 60), (180, 60, 40)]
        );
        let at = |curve| -> Vec<_> { split(curve, 60).iter().map(|n| n.0).collect() };
        assert_eq!(at(50), [0, 120, 169, 207]);
        assert_eq!(at(-50), [0, 15, 60, 135]);
        assert_eq!(split(0, 60)[0].2, 40);
        // Even the shortest note keeps each part in order.
        let mut s = bar(&[(0, 60, ops(|o| (o.repeats, o.curve) = (32, 100)))]);
        s.notes[0].len = 1;
        let mut last = None;
        plan(&s, Play::default())
            .pass(span(0))
            .advance(96_000, |c| last = Some(c));
        assert!(last.is_some_and(|c| !c.on && c.frame <= 50));
    }

    #[test]
    fn groove_moves_and_accents_what_effects_play() {
        let steps: Vec<_> = (0..16).map(|i| (i * 120, 60, ops(|_| ()))).collect();
        let s = bar(&steps);
        let groove = Groove {
            on: true,
            shuffle: 50,
            accent: 40,
            ..Groove::default()
        };
        let mut play = Play {
            groove,
            ..Play::default()
        };
        let out = heard(&plan(&s, play), span(0));
        assert_eq!(
            out[..5],
            [
                (0, 60, 120),
                (180, 60, 100),
                (240, 60, 80),
                (420, 60, 100),
                (480, 60, 120)
            ]
        );
        play.groove.phase = 50;
        assert_eq!(heard(&plan(&s, play), span(0))[0].2, 80);
        play.groove.phase = 0;
        play.groove.rate = 240;
        assert_eq!(heard(&plan(&s, play), span(0))[2].0, 360);
        // An arpeggio over a held chord moves the same way.
        play.groove.rate = 120;
        let mut held = bar(&[(0, 60, ops(|_| ()))]);
        held.notes[0].len = BAR;
        held.fx = Chain(vec![Device::new(Arpeggiator)]);
        assert_eq!(heard(&plan(&held, play), span(0)), out);
        // Clips and tracks can stay straight.
        let straight = Span {
            straight: true,
            ..span(0)
        };
        let plain = heard(&plan(&s, Play::default()), span(0));
        assert_eq!(heard(&plan(&s, play), straight), plain);
        let mut opted = s.clone();
        opted.straight = true;
        assert_eq!(heard(&plan(&opted, play), span(0)), plain);
        for t in (0..4000).map(|t| t as f64 * 0.7) {
            assert!((play.groove.unshift(play.groove.shift(t)) - t).abs() < 1e-6);
        }
    }

    #[test]
    fn times_and_frames_agree() {
        let groove = Groove {
            on: true,
            shuffle: 60,
            ..Groove::default()
        };
        for (bpm, swing, groove) in [(30, 0, None), (127, 45, None), (300, 13, Some(groove))] {
            let t = Timing::new(bpm, swing, groove);
            for frame in (0..200_000).step_by(37) {
                let at = t.time(frame);
                assert!(t.frame(at) >= frame);
                assert!(at == 0 || t.frame(at - 1) < frame);
            }
        }
    }

    #[test]
    fn spans_join_split_clips_and_count_repeats() {
        let clip = |start, offset, len| Clip {
            start,
            offset,
            len,
            ..Clip::default()
        };
        let list = |clips: &[Clip]| -> Vec<_> {
            let all = Plan::parts(clips);
            all.iter()
                .filter(|p| !p.silent)
                .map(|p| (p.start, p.end, p.turn.cycle))
                .collect()
        };
        // Twice in a row with the first one split, a gap, then once more.
        let mut clips = [
            clip(100, 0, 40),
            clip(140, 40, 60),
            clip(200, 0, 100),
            clip(5000, 0, 100),
        ];
        assert_eq!(
            list(&clips),
            [(100, 200, 0), (200, 300, 1), (5000, 5100, 0)]
        );
        // A silent clip keeps its turn. A trimmed one is still the next play.
        clips[2].silent = true;
        clips[3] = clip(300, 50, 50);
        assert_eq!(list(&clips), [(100, 200, 0), (300, 350, 2)]);
        // Halves that alternate count separately.
        let halves = [
            clip(0, 0, 50),
            clip(50, 100, 50),
            clip(100, 0, 50),
            clip(150, 100, 50),
        ];
        let cycles: Vec<_> = list(&halves).iter().map(|s| s.2).collect();
        assert_eq!(cycles, [0, 0, 1, 1]);
    }

    #[test]
    fn a_seek_or_an_early_stop_leaves_the_right_notes() {
        let mut s = bar(&[
            (0, 60, ops(|o| o.repeats = 3)),
            (480, 64, ops(|_| ())),
            (1000, 67, ops(|o| o.chance = 60)),
        ]);
        s.notes[1].len = 1000;
        s.fx = Chain(vec![
            Device::new(Chord),
            Device::new(Arpeggiator).with(arp::HOLD, 1),
            Device::new(Echo),
        ]);
        let plan = plan(&s, Play::default());
        let all = |blocks: &[u64]| {
            let mut out = vec![];
            let mut pass = plan.pass(span(1));
            for at in blocks {
                pass.advance(*at, |c| out.push(c));
            }
            out
        };
        let whole = all(&[u64::MAX / 4]);
        assert!(whole.iter().any(|c| c.frame > 192_000), "no echo tail");
        assert!(whole.is_sorted_by_key(|c| c.frame));
        let blocks: Vec<u64> = (0..2000).map(|i| 96_000 + i * 233).collect();
        let parts = all(&blocks);
        for (a, b) in parts.iter().zip(&whole) {
            assert_eq!(a, b);
        }
        assert_eq!(parts.len(), whole.len());
        // Closing keeps what came before and lets every note go.
        let mut pass = plan.pass(span(1));
        let mut cut = vec![];
        pass.advance(120_000, |c| cut.push(c));
        let early = |c: &&Cue| c.frame < 120_000;
        assert_eq!(cut, whole.iter().filter(early).copied().collect::<Vec<_>>());
        pass.close(120_100);
        pass.advance(u64::MAX / 4, |c| cut.push(c));
        assert!(pass.done());
        let mut open = std::collections::HashSet::new();
        for c in &cut {
            if c.on {
                assert!(open.insert(c.id));
            } else {
                open.remove(&c.id);
            }
        }
        assert!(open.is_empty());
        // Only echoes may start after it.
        assert!(cut.iter().any(|c| c.on && c.frame > 121_000));
        assert!(cut.last().unwrap().frame < 170_000);
    }

    #[test]
    fn chains_are_checked_and_survive_json() -> Result<()> {
        for i in 0..Chain::FACTORY.len() {
            let chain = Chain::factory(i);
            assert!(chain.active() && chain.valid(), "{}", Chain::FACTORY[i]);
            assert_eq!(Chain::from_json(&chain.to_json()?)?, chain);
            assert!(!play(&chain.0, &TRIAD, 960).is_empty());
        }
        let mut names = vec![];
        for kind in Kind::ALL {
            assert!(kind.name().len() <= 12);
            for s in kind.specs() {
                assert!(s.name.len() <= 16);
                assert!((s.min..=s.max).contains(&s.default));
                for v in [s.min, s.default, s.max] {
                    assert!(s.show(v).len() <= 12, "{}", s.show(v));
                    assert!((s.min..=s.max).contains(&s.turn(v, 1)));
                    assert!((s.min..=s.max).contains(&s.turn(v, -1)));
                }
            }
            names.push(kind.name());
        }
        names.dedup();
        assert_eq!(names.len(), Kind::ALL.len());
        let bad: [fn(&mut Chain); 5] = [
            |c| c.0[0].values[0] = 99,
            |c| c.0[0].values.push(0),
            |c| c.0 = vec![c.0[0].clone(); MAX_DEVICES + 1],
            |c| c.0[0].pattern()[3].gate = 0,
            |c| c.0[0].steps = vec![Step::default(); STEPS + 1],
        ];
        for break_it in bad {
            let mut c = Chain::factory(0);
            break_it(&mut c);
            assert!(!c.valid() && c.to_json().is_err());
        }
        assert!(Chain::from_json(b"[1]").is_err());
        // A device saved before it gained a value keeps the default.
        let short = br#"[{"kind":"Echo","on":true,"values":[2]}]"#;
        assert_eq!(Chain::from_json(short)?.0[0].get(2), 70);
        Ok(())
    }
}
