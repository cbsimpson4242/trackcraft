// SPDX-License-Identifier: GPL-3.0-or-later
//! Multi-bar polyphonic sequences. Like the classic one-bar pattern, a sequence
//! is rendered to the lane's own WAV, so playback, export and older controls
//! need no knowledge of notes. Only note effects, operators, groove and moving
//! instrument settings make the engine play the notes itself, with the same
//! `Tone`. A sampler's source follows the rendered part of that WAV and is
//! never reachable from outside the session file.
use super::{
    bank::{self, Bank},
    carried::Carry,
    expression::{self, Curves, Lane, LIFE},
    notefx::{Chain, Cue, Operators, Plan, Span},
    *,
};
use crate::audio::instruments::{self, Patch, Program, Score};
use std::{
    collections::HashMap,
    io::{Seek, SeekFrom},
};

mod live;
mod pads;
mod tape;
pub use live::Live;
#[allow(unused_imports)] // Classic does not show it.
pub use pads::PadLevels;
pub(crate) use live::{Alone, Moving, Second};

pub const PPQ: u32 = 480;
pub const BAR: u32 = PPQ * 4;
/// Ticks in one sixteenth-note grid step.
pub const STEP: u32 = PPQ / 4;
pub const MAX_BARS: u32 = 1024;
pub const MAX_NOTES: usize = 16384;
/// All clips of a track together.
pub const MAX_TAPE_NOTES: usize = MAX_NOTES * 4;
pub const MAX_SAMPLE: u64 = RATE as u64 * 30;
// Total voice time a single render may use. Keeps edits responsive.
const MAX_WORK: u64 = RATE as u64 * 7200;
const BLOCK: u64 = 4096;
// Frames one thread renders at a time.
const PART: u64 = BLOCK * 32;

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Expression {
    pub pan: i8,
    pub cents: i16,
    pub slide: i16,
    pub pressure: i8,
    /// Brightness for instruments that have one, and how hard the key is
    /// leaned on by the end. Omitted when unused, like the operators.
    #[serde(default, skip_serializing_if = "nothing")]
    pub timbre: i8,
    #[serde(default, skip_serializing_if = "nothing")]
    pub touch: i8,
    /// Movement over the note's life. Takes the place of the end points of
    /// the lanes it has. Omitted when unused.
    #[serde(default, skip_serializing_if = "Curves::is_empty")]
    pub curves: Curves,
    /// How fast the key comes up, 1 to 127, if anybody knows. Omitted
    /// otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lift: Option<u8>,
    /// Curves that move settings of the track while the note sounds. See
    /// `session/carried.rs`. Omitted when unused.
    #[serde(default, skip_serializing_if = "Carry::is_empty")]
    pub carry: Carry,
}
fn nothing(x: &i8) -> bool {
    *x == 0
}
impl Expression {
    /// First and last value of a lane without a curve, in the lane's unit. An
    /// end level that was recorded together with a curve of pressure is the
    /// older reading of the same movement, and does not count twice.
    pub fn ends(&self, lane: Lane) -> (i16, i16) {
        match lane {
            Lane::Pitch => (self.cents, self.cents + self.slide),
            Lane::Pressure => (0, self.touch as i16 * 10),
            Lane::Timbre => (self.timbre as i16 * 10, self.timbre as i16 * 10),
            Lane::Gain if self.curves.line(Lane::Pressure).is_some() => (1000, 1000),
            Lane::Gain => (1000, 1000 + self.pressure as i16 * 10),
            Lane::Pan => (self.pan as i16 * 10, self.pan as i16 * 10),
        }
    }
    /// The points a lane has, from its curve or its ends.
    pub fn points(&self, lane: Lane) -> Vec<expression::Point> {
        match (self.curves.points(lane), self.ends(lane)) {
            (Some(p), _) => p.to_vec(),
            (None, (a, b)) if a != b => vec![(0, a), (LIFE, b)],
            (None, (a, _)) if a != lane.rest() => vec![(0, a)],
            _ => vec![],
        }
    }
    /// The same without the heap.
    pub(super) fn sketch(&self, lane: Lane) -> expression::Sketch {
        let mut out = expression::Sketch::default();
        match (self.curves.points(lane), self.ends(lane)) {
            (Some(p), _) => p.iter().for_each(|&p| out.push(p)),
            (None, (a, b)) if a != b => {
                out.push((0, a));
                out.push((LIFE, b));
            }
            (None, (a, _)) if a != lane.rest() => out.push((0, a)),
            _ => {}
        }
        out
    }
    /// Give the lanes points while the song plays, if any are there for them,
    /// in the order of `Lane::ALL`. They are in order of time, one at a time
    /// and in range.
    pub(super) fn redraw(&mut self, new: [Option<&expression::Sketch>; 5]) {
        let given = |l: Lane| new[l as usize].is_some();
        if given(Lane::Pitch) {
            (self.cents, self.slide) = (0, 0);
        }
        if given(Lane::Pan) {
            self.pan = 0;
        }
        if given(Lane::Timbre) {
            self.timbre = 0;
        }
        if given(Lane::Pressure) {
            self.touch = 0;
        }
        if given(Lane::Gain) {
            self.pressure = 0;
        }
        self.curves = self.curves.redrawn(new);
    }
    /// Give a lane these points. The older fields of that lane are cleared, so
    /// no points leave it at rest.
    pub fn draw(&mut self, lane: Lane, points: Vec<expression::Point>) {
        if lane == Lane::Pressure && self.curves.line(Lane::Gain).is_none() {
            // An end level of its own stays what it is.
            let gain = self.points(Lane::Gain);
            self.curves = self.curves.with(Lane::Gain, gain);
        }
        match lane {
            Lane::Pitch => (self.cents, self.slide) = (0, 0),
            Lane::Pressure => self.touch = 0,
            Lane::Timbre => self.timbre = 0,
            Lane::Gain => self.pressure = 0,
            Lane::Pan => self.pan = 0,
        }
        if lane == Lane::Pressure {
            self.pressure = 0;
        }
        self.curves = self.curves.with(lane, points);
    }
    /// The value of a lane at a share of the note's life.
    pub fn at(&self, lane: Lane, t: f64) -> f32 {
        match self.curves.line(lane) {
            Some(line) => line.at(t),
            None => {
                let (a, b) = self.ends(lane);
                a as f32 + (b - a) as f32 * t.clamp(0., 1.) as f32
            }
        }
    }
    /// What is left of the curves on a part of the note.
    pub fn part(mut self, from: f64, to: f64) -> Self {
        self.curves = self.curves.cut(from, to);
        self
    }
    /// The same for a note that begins `gone` ticks later than it did.
    pub fn since(mut self, gone: u32, bpm: Bpm) -> Self {
        self.carry = self.carry.after(gone, bpm);
        self
    }
    pub(super) fn valid(self) -> bool {
        self.pan.unsigned_abs() <= 100
            && self.cents.unsigned_abs() <= 200
            && self.slide.unsigned_abs() <= 1200
            && self.pressure.unsigned_abs() <= 100
            && self.timbre.unsigned_abs() <= 100
            && (0..=100).contains(&self.touch)
            && self.lift.is_none_or(|v| (1..=127).contains(&v))
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Note {
    pub tick: u32,
    pub key: u8,
    pub len: u32,
    pub velocity: u8,
    #[serde(default)]
    pub expression: Expression,
    /// Conditions for playing. Omitted when unused so older builds can read it.
    #[serde(default, skip_serializing_if = "Operators::is_default")]
    pub ops: Operators,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Instrument {
    #[default]
    Synth,
    Drums,
    Sampler,
    /// One of the collection, with its settings in `Sequence::patch`.
    Patch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sample {
    /// Frames stored directly after the rendered sequence.
    pub len: u64,
    /// Key that plays the source at its original pitch.
    pub root: u8,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sequence {
    #[serde(default)]
    pub osc_mix: u8,
    #[serde(default)]
    pub osc_interval: i8,
    #[serde(default)]
    pub fm: u8,
    pub bpm: Bpm,
    pub bars: u32,
    pub notes: Vec<Note>,
    #[serde(default)]
    pub instrument: Instrument,
    /// Milliseconds. Release also scales the decay of drums.
    pub attack: u16,
    pub release: u16,
    /// Fade out inside the note instead of after it, as one-bar patterns do.
    #[serde(default, skip_serializing_if = "is_false")]
    pub inside: bool,
    #[serde(default)]
    pub sample: Option<Sample>,
    /// Parts of a sampler's source as (first frame, frames), one per key from
    /// its root up, each at its own pitch. Empty for one sound across the keys.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pads: Vec<(u32, u32)>,
    /// Effects between the notes and any instrument.
    #[serde(default, skip_serializing_if = "Chain::is_empty")]
    pub fx: Chain,
    /// Sets this track's random choices apart from other tracks.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub seed: u32,
    /// Leave the project's groove out.
    #[serde(default, skip_serializing_if = "is_false")]
    pub straight: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub patch: Option<Box<Patch>>,
    /// Pages of remote controls for the older instruments. The others keep
    /// them in their patch.
    #[serde(default, skip_serializing_if = "control::Book::is_empty")]
    pub remotes: control::Book,
    /// The program a MIDI file asked for, from zero. Written back on export.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<u8>,
    /// Which bars belong to one phrase, for clips with notes of their own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub phrases: Vec<clips::Phrase>,
}
/// Longest source that is cut into pads.
pub const MAX_KIT: u64 = RATE as u64 * 240;
/// Overlap between neighbouring pads, which fade into each other.
pub const SEAM: u64 = 48;

pub(super) fn is_false(x: &bool) -> bool {
    !x
}
fn is_zero(x: &u32) -> bool {
    *x == 0
}

impl Sequence {
    pub fn new(bpm: impl Into<Bpm>, bars: u32) -> Self {
        Self {
            osc_mix: 0,
            osc_interval: 0,
            fm: 0,
            bpm: bpm.into(),
            bars,
            notes: vec![],
            instrument: Instrument::Synth,
            attack: 2,
            release: 40,
            inside: false,
            sample: None,
            pads: vec![],
            fx: Chain::default(),
            seed: 0,
            straight: false,
            patch: None,
            remotes: Default::default(),
            program: None,
            phrases: vec![],
        }
    }
    /// Notes are hits on pads or drum keys.
    pub fn percussive(&self) -> bool {
        let kit = |p: &Patch| p.kind == instruments::Kind::Drums;
        self.instrument == Instrument::Drums || self.patch.as_deref().is_some_and(kit)
    }
    /// Play these notes with another instrument.
    pub fn play_with(&mut self, patch: Patch) {
        self.instrument = Instrument::Patch;
        self.patch = Some(Box::new(patch));
    }
    /// The program that plays this track, or None for the older instruments.
    pub(crate) fn program(&self, bank: &Bank, rate: Rate) -> Result<Option<Program>> {
        let Some(patch) = self.patch.as_deref().filter(|_| self.collected()) else {
            return Ok(None);
        };
        Program::at_rate(patch, bank::waves(bank)?, self.seed, self.bpm, rate).map(Some)
    }
    /// How long a note of this track's instrument can ring after its key, and
    /// whether that instrument recalls notes that are silent already.
    pub(super) fn ring(&self, voice: Voice, bank: &Bank) -> Result<(u64, bool)> {
        Ok(match self.program(bank, Rate::FILE)? {
            Some(p) => (p.tail(), p.recalls()),
            // Only the settings count. No sampler rings on past its source.
            None => (Tone::new(self, voice, &[], Rate::FILE).ring(), false),
        })
    }
    /// The longest an older instrument can ring while its settings move.
    pub(crate) fn reach(&self, rate: Rate) -> u64 {
        match self.instrument {
            Instrument::Drums => rate.u64() * 7 + 1,
            _ => Moving::longest_release(rate),
        }
    }
    fn collected(&self) -> bool {
        self.instrument == Instrument::Patch
    }
    /// The pad on a key, as (first frame, frames).
    fn pad(&self, key: u8) -> Option<(u64, u64)> {
        let i = key.checked_sub(self.sample?.root)?;
        let p = self.pads.get(i as usize)?;
        Some((p.0 as u64, p.1 as u64))
    }
    /// A one-bar pattern as a sequence that sounds the same.
    pub fn from_bar(bpm: impl Into<Bpm>, notes: &[(u8, u8, u8)]) -> Self {
        let mut s = Self::new(bpm, 1);
        (s.inside, s.release) = (true, 10);
        s.notes = notes
            .iter()
            .map(|&(step, key, velocity)| Note {
                expression: Default::default(),
                ops: Default::default(),
                tick: step as u32 * STEP,
                key,
                len: STEP,
                velocity,
            })
            .collect();
        s.tidy();
        s
    }
    pub fn ticks(&self) -> u32 {
        self.bars * BAR
    }
    /// Leave the instrument alone. Bars of phrases go with their notes.
    pub fn clear_notes(&mut self) {
        self.notes.clear();
        if !self.phrases.is_empty() {
            self.phrases.clear();
            self.bars = 1;
        }
    }
    /// Bars it may have. Phrases of many clips lie one after the other.
    pub fn most_bars(&self) -> u32 {
        match self.phrases.is_empty() {
            true => MAX_BARS,
            false => clips::MAX_TAPE,
        }
    }
    /// Refuse more notes than it may have.
    pub(super) fn holds(&self, more: usize) -> Result<()> {
        let most = self.most_notes();
        ensure!(
            self.notes.len() + more <= most,
            "This track holds {most} notes"
        );
        Ok(())
    }
    /// Notes it may have, in one clip or in all of them.
    pub fn most_notes(&self) -> usize {
        match self.phrases.is_empty() {
            true => MAX_NOTES,
            false => MAX_TAPE_NOTES,
        }
    }
    pub fn frames(&self) -> u64 {
        self.frames_at(Rate::FILE)
    }
    pub(crate) fn frames_at(&self, rate: Rate) -> u64 {
        let bpm = self.bpm.micros() as u128;
        let bars = self.bars as u128 * rate.hz() as u128 * 240_000_000;
        ((bars + bpm / 2) / bpm) as u64
    }
    pub(super) fn valid(&self) -> bool {
        self.bpm.playable()
            && (1..=self.most_bars()).contains(&self.bars)
            && self.valid_phrases()
            && self.frames() + self.sample.map_or(0, |s| s.len.min(MAX_MEDIA)) <= MAX_MEDIA
            && self.osc_mix <= 100
            && self.osc_interval.unsigned_abs() <= 24
            && self.fm <= 100
            && self.notes.len() <= self.most_notes()
            && self
                .notes
                .windows(2)
                .all(|w| (w[0].tick, w[0].key) < (w[1].tick, w[1].key))
            && self.notes.iter().all(|n| {
                n.expression.valid()
                    && n.ops.valid()
                    && n.key < 128
                    && (1..128).contains(&n.velocity)
                    && n.len > 0
                    && n.tick as u64 + n.len as u64 <= self.ticks() as u64
            })
            && self.attack <= 2000
            && self.release <= 5000
            && self.sample.is_none_or(|s| {
                let most = if self.pads.is_empty() {
                    MAX_SAMPLE
                } else {
                    MAX_KIT
                };
                let inside = |p: &(u32, u32)| p.1 > 0 && p.0 as u64 + p.1 as u64 <= s.len;
                (1..=most).contains(&s.len)
                    && s.root as usize + self.pads.len() <= 128
                    && s.root < 128
                    && self.pads.iter().all(inside)
            })
            && (self.instrument != Instrument::Sampler || self.sample.is_some())
            && self.collected() == self.patch.is_some()
            && self.program.is_none_or(|p| p < 128)
            && self.fx.valid()
            && self.remotes.valid()
    }
    /// Sort, and fold notes that attack the same key at the same time.
    pub fn tidy(&mut self) {
        self.notes.sort_unstable();
        self.notes.dedup_by(|b, a| {
            let same = (a.tick, a.key) == (b.tick, b.key);
            if same {
                a.len = a.len.max(b.len);
                a.velocity = a.velocity.max(b.velocity);
            }
            same
        });
    }
    /// Shortening drops notes past the new end and trims ones that cross it.
    pub fn resize(&mut self, bars: u32) {
        self.bars = bars.clamp(1, MAX_BARS);
        let end = self.ticks();
        self.notes.retain(|n| n.tick < end);
        for n in &mut self.notes {
            let len = n.len.min(end - n.tick);
            n.expression = n.expression.part(0., len as f64 / n.len.max(1) as f64);
            n.len = len;
        }
    }
    /// Move attacks to the nearest grid line and keep note lengths.
    pub fn quantize(&mut self, grid: u32) {
        let grid = grid.clamp(1, BAR);
        self.quantize_to(grid, |tick| (tick + grid / 2) / grid * grid);
    }
    /// The same with lines of any kind that are so far apart at most.
    pub fn quantize_to(&mut self, grid: u32, line: impl Fn(u32) -> u32) {
        let end = self.ticks();
        for n in &mut self.notes {
            let line = line(n.tick);
            n.tick = if line < end { line } else { end - grid };
            let len = n.len.min(end - n.tick);
            n.expression = n.expression.part(0., len as f64 / n.len.max(1) as f64);
            n.len = len;
        }
        self.tidy();
    }
    /// Remove what sounds in this sixteenth-note cell, or add a note there.
    pub fn toggle(&mut self, tick: u32, key: u8, len: u32, velocity: u8) -> Result<bool> {
        ensure!(
            tick < self.ticks() && key < 128 && (1..128).contains(&velocity) && len > 0,
            "Note is outside this sequence"
        );
        let before = self.notes.len();
        self.notes
            .retain(|n| n.key != key || n.tick >= tick + STEP || n.tick + n.len <= tick);
        if self.notes.len() < before {
            return Ok(false);
        }
        ensure!(before < MAX_NOTES, "This sequence is full");
        self.notes.push(Note {
            expression: Default::default(),
            ops: Default::default(),
            tick,
            key,
            len: len.min(self.ticks() - tick),
            velocity,
        });
        self.tidy();
        Ok(true)
    }
    /// Notes visible in one bar as (start step, length in steps, key, velocity),
    /// clipped to the bar. Steps are fractional sixteenths from 0 to 16.
    pub fn cells(&self, bar: u32) -> impl Iterator<Item = (f32, f32, u8, u8)> + '_ {
        let from = bar.min(MAX_BARS) * BAR;
        let to = from + BAR;
        self.notes.iter().filter_map(move |n| {
            let a = n.tick.max(from);
            let b = (n.tick + n.len).min(to);
            (a < b).then(|| {
                let step = STEP as f32;
                (
                    (a - from) as f32 / step,
                    (b - a) as f32 / step,
                    n.key,
                    n.velocity,
                )
            })
        })
    }
    pub(crate) fn frame(&self, tick: u32, swing: u8) -> u64 {
        self.frame_at(tick, swing, Rate::FILE)
    }
    /// The same in frames of another rate.
    pub(crate) fn frame_at(&self, tick: u32, swing: u8, rate: Rate) -> u64 {
        let timing = notefx::Timing::new(self.bpm, swing, None, rate);
        timing.frame(tick as notefx::Time * notefx::SUB)
    }
    /// The inverse of `frame`, between ticks.
    pub(crate) fn tick_at(&self, frame: u64, swing: u8) -> f64 {
        let scale = RATE as f64 * 60. / (self.bpm.f64() * PPQ as f64);
        let (at, half) = (frame as f64 / scale, STEP as f64);
        let s = swing as f64 / 100.;
        let p = at % (half * 2.);
        let late = half * (1. + s);
        let even = if p < late {
            p / (1. + s)
        } else {
            half + (p - late) / (1. - s)
        };
        at - p + even
    }
    /// Notes that sound between two ticks, counted from the first one.
    pub(super) fn part(&self, from: u32, to: u32) -> Vec<Note> {
        let sounding = |n: &&Note| n.tick < to && n.tick + n.len > from;
        self.notes
            .iter()
            .filter(sounding)
            .map(|n| {
                let (start, end) = (n.tick.max(from), (n.tick + n.len).min(to));
                let share = |tick: u32| (tick - n.tick) as f64 / n.len as f64;
                Note {
                    tick: start - from,
                    len: end - start,
                    expression: n
                        .expression
                        .part(share(start), share(end))
                        .since(start - n.tick, self.bpm),
                    ..*n
                }
            })
            .collect()
    }
}

/// A sounding note, in frames.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Strike {
    expression: Expression,
    pub start: u64,
    /// The key comes up. `u64::MAX` until that is known.
    gate: u64,
    /// Silent from here on.
    pub stop: u64,
    /// Frames the expression takes to slide.
    glide: u64,
    inside: bool,
    pub key: u8,
    gain: f32,
    /// A live bend: frames gained so far, more per frame, and since when.
    bend: (f64, f64, u64),
    /// The instrument's settings as this note takes them: attack and decay
    /// when it is struck, release when its key comes up. In frames, the decay
    /// as a factor.
    attack: f32,
    release: u64,
    stretch: f32,
}
impl Strike {
    /// What the note does, from which frame on, and over how many.
    pub fn feel(&self) -> (Expression, u64, u64) {
        (self.expression, self.start, self.glide)
    }
    /// Bend by so many semitones from a frame on.
    pub fn bend(&mut self, at: u64, semitones: f32) {
        let (gained, rate, since) = self.bend;
        let gained = gained + (at - since) as f64 * rate;
        self.bend = (gained, 2f64.xpowf(semitones as f64 / 12.) - 1., at);
    }
}

impl Strike {
    /// What the note says beyond its key, and the frames its slide takes.
    pub fn expression(&self) -> Option<(Expression, u64)> {
        (self.expression != Expression::default()).then_some((self.expression, self.glide))
    }
}

fn noise(i: u64, key: u8) -> f32 {
    let mut x = (i as u32 ^ (key as u32) << 24).wrapping_mul(0x9E37_79B1);
    x = (x ^ x >> 15).wrapping_mul(0x85EB_CA77);
    x = (x ^ x >> 13).wrapping_mul(0xC2B2_AE3D);
    ((x ^ x >> 16) as i32) as f32 / i32::MAX as f32
}

// Exponential decay rate per second for General MIDI percussion keys.
pub(crate) fn decay(key: u8) -> f32 {
    match key {
        35 | 36 => 11.,
        37 | 42 | 44 => 60.,
        38..=40 => 18.,
        46 => 11.,
        49 | 51 | 52 | 53 | 55 | 57 | 59 => 4.,
        _ => 9.,
    }
}
/// Frames until a drum has died away.
fn ringing(key: u8, stretch: f32, rate: Rate) -> u64 {
    (rate.f32() * 7. / decay(key) * stretch) as u64
}
/// The noise of a drum is that of the rate of files. Elsewhere it is read
/// between its frames, so that it has the same colour and the same dice.
pub(crate) fn drum(key: u8, i: u64, rate: Rate) -> f32 {
    use std::f32::consts::TAU;
    let t = i as f32 / rate.f32();
    let noise = |ahead: u64, key: u8| {
        if rate == Rate::FILE {
            return noise(i + ahead, key);
        }
        let all = i as u128 * Rate::FILE.hz() as u128;
        let at = (all / rate.hz() as u128) as u64 + ahead;
        let past = (all % rate.hz() as u128) as f32 / rate.f32();
        let from = noise(at, key);
        from + (noise(at + 1, key) - from) * past
    };
    let hiss = || (noise(1, key) - noise(0, key)) * 0.5;
    match key {
        35 | 36 => (TAU * (49. * t + 2.4 * (1. - (-52. * t).xexp()))).xsin() * 1.4,
        38 | 40 => (TAU * 185. * t).xsin() * (-14. * t).xexp() * 0.6 + noise(0, key) * 0.55,
        37 | 39 => noise(0, key) * 0.8,
        42 | 44 | 46 | 49 | 51 | 52 | 53 | 55 | 57 | 59 => hiss() * 0.8,
        _ => {
            // Toms and other pads follow the key.
            let hz = 110. * 2f32.xpowf((key as f32 - 45.) / 12.);
            (TAU * hz * (t + 0.012 * (1. - (-40. * t).xexp()))).xsin()
        }
    }
}

fn milliseconds(x: u16, rate: Rate) -> u64 {
    x as u64 * rate.u64() / 1000
}
/// What one strike keeps from its attack to its end.
struct Pitch {
    /// Cycles per frame.
    delta: f64,
    /// Source frames per frame for a sampler, from its first one.
    ratio: f64,
    skip: f64,
    tuning: f64,
    bend: f64,
    duration: f64,
    pan: f32,
    /// A curve in place of the tuning and the slide.
    line: Option<&'static expression::Line>,
}
impl Pitch {
    fn new(s: &Strike, (ratio, skip): (f64, f64), rate: Rate) -> Self {
        Self {
            delta: 440. * 2f64.xpowf((s.key as f64 - 69.) / 12.) / rate.f64(),
            ratio,
            skip,
            tuning: 2f64.xpowf(s.expression.cents as f64 / 1200.),
            bend: 2f64.xpowf(s.expression.slide as f64 / 1200.) - 1.,
            duration: s.glide.max(1) as f64,
            pan: s.expression.pan as f32 / 100.,
            line: s.expression.curves.line(Lane::Pitch),
        }
    }
    /// How far through the slide frame `i` is, and the time it has reached.
    fn time(&self, i: u64) -> (f64, f64) {
        let t = (i as f64 / self.duration).min(1.);
        if let Some(line) = self.line {
            return (t, line.gained(self.duration, i as f64).0);
        }
        // Integral of a linear frequency ramp. Sustain the final pitch on release.
        let slide = i as f64 * (1. + self.bend * t) - 0.5 * self.duration * self.bend * t * t;
        (t, self.tuning * slide)
    }
    /// Cycles per frame at a share of the slide.
    fn rate(&self, t: f64) -> f64 {
        match self.line {
            Some(line) => self.delta * line.gained(self.duration, t * self.duration).1,
            None => self.delta * self.tuning * (1. + self.bend * t),
        }
    }
}
/// How a built-in instrument sounds. Sampled renders and notes played live by
/// the engine share this, and any stretch of a note comes out the same.
pub(crate) struct Tone<'a> {
    rate: Rate,
    /// Frames in which a note ends at the least.
    soft: f32,
    kind: Instrument,
    voice: Voice,
    source: &'a [f32],
    /// The sequence has the sampler's pads.
    seq: &'a Sequence,
    attack: f32,
    release: u64,
    inside: bool,
    /// Scales the decay of drums.
    stretch: f32,
    root: f64,
    interval: f64,
    mix: f32,
    /// In hundredths of a cycle.
    fm: f32,
    /// Settings that are automated, in place of those above.
    moving: Option<&'a Moving>,
    /// Timeline frame of the frame that notes count from.
    place: i64,
    /// Settings of the one note that is played.
    own: Option<&'a Alone>,
}
impl<'a> Tone<'a> {
    pub fn new(seq: &'a Sequence, voice: Voice, source: &'a [f32], rate: Rate) -> Self {
        Self {
            rate,
            soft: rate.of(48) as f32,
            kind: seq.instrument,
            voice,
            source,
            seq,
            attack: milliseconds(seq.attack, rate).max(rate.long(48)) as f32,
            release: milliseconds(seq.release, rate).max(rate.long(240)),
            inside: seq.inside,
            stretch: (seq.release as f32 / 40.).clamp(0.25, 4.),
            root: seq.sample.map_or(60, |s| s.root) as f64,
            interval: 2f64.xpowf(seq.osc_interval as f64 / 12.),
            mix: seq.osc_mix as f32 / 100.,
            fm: seq.fm as f32,
            moving: None,
            place: 0,
            own: None,
        }
    }
    /// Follow these settings along the timeline. Frame zero of the notes is
    /// at timeline frame `place`.
    pub fn moving(mut self, moving: Option<&'a Moving>, place: i64) -> Self {
        (self.moving, self.place) = (moving, place);
        self
    }
    /// Play a note with settings of its own.
    pub fn alone(mut self, own: &'a Alone) -> Self {
        self.own = Some(own);
        self
    }
    /// A sampler whose keys play parts of a recording.
    fn kit(&self) -> bool {
        self.kind == Instrument::Sampler && !self.seq.pads.is_empty()
    }
    /// Speed and first frame of a sampler's source for a key.
    fn cue(&self, key: u8) -> (f64, f64) {
        match self.seq.pad(key).filter(|_| self.kit()) {
            Some(p) => (1., p.0 as f64),
            None => (2f64.xpowf((key as f64 - self.root) / 12.), 0.),
        }
    }
    /// Bound what the notes add up to. Pads add up to the recording they were
    /// cut from, and stay as they are.
    pub fn bound(&self, x: f32) -> f32 {
        if self.kit() {
            x
        } else {
            x.xtanh()
        }
    }
    /// Longest time a note can ring after its gate.
    pub fn ring(&self) -> u64 {
        match (self.kind, self.moving) {
            (_, Some(_)) => self.seq.reach(self.rate),
            (Instrument::Drums, _) => (self.rate.f32() * 7. / 4. * self.stretch) as u64 + 1,
            _ => self.release,
        }
    }
    /// Take the settings of the frame where a note is struck.
    fn onset(&self, s: &mut Strike) {
        self.onset_by(s, &[0.; 5]);
    }
    /// The same for a note that moves them by some shares of their ranges.
    pub(super) fn onset_by(&self, s: &mut Strike, by: &[f32; 5]) {
        (s.attack, s.stretch) = match self.moving {
            Some(m) => m.onset(self.place + s.start as i64, by),
            None => (self.attack, self.stretch),
        };
    }
    /// Take settings that modulators move again for frames `from..to`, where
    /// they are known now.
    pub fn again(&self, s: &mut Strike, from: u64, to: u64) {
        let struck = (from..to).contains(&s.start);
        if struck {
            self.onset(s);
        }
        if struck || (from..to).contains(&s.gate) && !s.inside {
            self.gate(s);
        }
    }
    /// Take the settings of the frame where its key comes up.
    fn gate(&self, s: &mut Strike) {
        self.gate_by(s, &[0.; 5]);
    }
    pub(super) fn gate_by(&self, s: &mut Strike, by: &[f32; 5]) {
        s.release = match self.moving {
            Some(m) if s.gate < u64::MAX => {
                // A fade inside the note begins before its key comes up.
                let known = if s.inside { s.start } else { s.gate };
                m.release(self.place + s.gate as i64, self.place + known as i64, by)
            }
            _ => self.release,
        };
        s.stop = self.stop(s);
    }
    fn stop(&self, s: &Strike) -> u64 {
        let end = s.gate.saturating_add(if s.inside { 0 } else { s.release });
        match self.kind {
            Instrument::Synth | Instrument::Patch => end,
            Instrument::Drums => s.start + ringing(s.key, s.stretch, self.rate),
            Instrument::Sampler if self.kit() => {
                end.min(s.start + self.seq.pad(s.key).map_or(0, |p| p.1))
            }
            Instrument::Sampler => {
                let frames = (self.source.len() / 2) as f64;
                // Bent down, it lasts longer.
                let line = s.expression.curves.line(Lane::Pitch);
                let low = line.map_or(1., |l| (l.lowest() as f64 / 1200.).xexp2().min(1.));
                end.min(s.start + (frames / self.cue(s.key).0 / low).ceil() as u64)
            }
        }
    }
    pub fn strike(&self, cue: &Cue) -> Strike {
        let mut s = Strike {
            expression: cue.expression,
            start: cue.frame,
            gate: u64::MAX,
            stop: 0,
            glide: cue.glide,
            inside: self.inside && self.kind != Instrument::Drums && cue.until.is_some(),
            key: cue.key,
            gain: cue.velocity as f32 / 127.,
            bend: (0., 0., cue.frame),
            attack: 0.,
            release: 0,
            stretch: 1.,
        };
        // A fade inside the note has to know where the note will end.
        if let Some(until) = cue.until.filter(|_| s.inside) {
            s.gate = until;
        }
        self.onset(&mut s);
        self.gate(&mut s);
        s
    }
    /// The key comes up at `frame`.
    pub fn release(&self, s: &mut Strike, frame: u64) {
        if s.gate != frame {
            // Cut short, or held past its end. Fade from here instead.
            (s.gate, s.inside) = (frame, false);
        }
        self.gate(s);
    }
    /// Add the part of a note between `pos` and the end of `out`.
    pub fn add(&self, s: &Strike, pos: u64, out: &mut [[f32; 2]]) {
        self.carry(s, pos, out, &mut None);
    }
    /// As `add`, keeping the second oscillator from one part to the next.
    /// Without it, or anywhere else in the note, its phase is worked out anew.
    pub fn carry(&self, s: &Strike, pos: u64, out: &mut [[f32; 2]], second: &mut Option<Second>) {
        let (from, to) = (s.start.max(pos), s.stop.min(pos + out.len() as u64));
        if from >= to {
            return;
        }
        let p = Pitch::new(s, self.cue(s.key), self.rate);
        let out = &mut out[(from - pos) as usize..(to - pos) as usize];
        let Some(m) = self.moving else {
            for (at, y) in (from..to).zip(out) {
                let x = self.sound(s, &p, at, [self.mix, self.fm], |phase| {
                    phase * self.interval
                });
                y[0] += x[0];
                y[1] += x[1];
            }
            return;
        };
        let mut x = (self.kind == Instrument::Synth && m.turning()).then(|| {
            let kept = second.take().filter(|x| x.next == from);
            kept.unwrap_or_else(|| m.enter(s, &p, self.place, from))
        });
        for (at, y) in (from..to).zip(out) {
            let frame = self.place + at as i64;
            let (values, rate) = match self.own {
                Some(own) => own.here(frame),
                None => m.here(frame),
            };
            if let Some(x) = x.as_mut().filter(|_| at > s.start) {
                x.turn(frame, rate, || p.time(at - s.start).1 * p.delta);
            }
            let sound = self.sound(s, &p, at, values, |phase| match &x {
                Some(x) => x.base + (phase - x.from) * x.rate,
                None => phase * rate,
            });
            y[0] += sound[0];
            y[1] += sound[1];
        }
        if let Some(mut x) = x {
            x.next = to;
            *second = Some(x);
        }
    }
    /// One frame of one note. `second` turns the main oscillator's phase into
    /// the second one's, and is only asked while that can be heard.
    #[inline(always)]
    fn sound(
        &self,
        s: &Strike,
        p: &Pitch,
        at: u64,
        [mix, fm]: [f32; 2],
        second: impl FnOnce(f64) -> f64,
    ) -> [f32; 2] {
        let i = at - s.start;
        let (t, time) = p.time(i);
        let time = match s.bend {
            (0., 0., _) => time,
            (gained, rate, since) => time + gained + (at - since) as f64 * rate,
        };
        let mut env = s.gain;
        if !s.inside || s.stop < s.gate {
            env *= ((s.stop - at) as f32 / self.soft).min(1.);
        }
        let mut pan = p.pan;
        if s.expression.curves.is_empty() {
            env *= 1. + t as f32 * s.expression.pressure as f32 / 100.;
        } else {
            let lane = |l: Lane| l.plain(s.expression.at(l, t));
            env *= lane(Lane::Gain) * (1. + lane(Lane::Pressure));
            pan = lane(Lane::Pan);
        }
        let x = match self.kind {
            Instrument::Drums => {
                let t = i as f32 / self.rate.f32();
                env *= (-decay(s.key) / s.stretch * t).xexp() * 0.7;
                [drum(s.key, i, self.rate); 2]
            }
            kind => {
                env *= (i as f32 / s.attack).min(1.);
                if s.inside {
                    env *= ((s.gate - at - 1) as f32 / s.release as f32).min(1.);
                } else if at >= s.gate {
                    env *= 1. - (at - s.gate) as f32 / s.release as f32;
                }
                if kind == Instrument::Synth {
                    let phase = time * p.delta;
                    let aux = if fm > 0. || mix > 0. {
                        (second(phase) * std::f64::consts::TAU).xsin() as f32
                    } else {
                        0.
                    };
                    let turn = (phase.fract() as f32 + aux * fm / 100.).rem_euclid(1.);
                    let main = studio::oscillator(self.voice, turn, p.rate(t).min(0.49) as f32);
                    [(main * (1. - mix) + aux * mix) * 127. / 400.; 2]
                } else {
                    let p = p.skip + time * p.ratio;
                    let (j, f) = (p as usize * 2, p.fract() as f32);
                    let get = |k: usize| self.source.get(k).copied().unwrap_or(0.);
                    [0, 1].map(|c| get(j + c) * (1. - f) + get(j + c + 2) * f)
                }
            }
        };
        [
            x[0] * env * (1. - pan.max(0.)),
            x[1] * env * (1. + pan.min(0.)),
        ]
    }
}
/// Notes that ring past the last bar must still end in silence.
fn tail(seq: &Sequence, at: u64, rate: Rate) -> f32 {
    if seq.inside {
        1.
    } else {
        ((seq.frames_at(rate) - at - 1) as f32 / rate.of(480) as f32).min(1.)
    }
}

/// When each note sounds as written, in order of attack. Tracks with note
/// effects, operators or groove play live, so the audio needs none of them.
fn strikes(
    seq: &Sequence,
    voice: Voice,
    swing: u8,
    source: &[f32],
    rate: Rate,
) -> Result<Vec<Strike>> {
    ensure!(
        seq.valid() && swing <= 60 && source.len() as u64 == seq.sample.map_or(0, |s| s.len) * 2,
        "Choose valid sequence settings"
    );
    let total = seq.frames_at(rate);
    let tone = Tone::new(seq, voice, source, rate);
    let mut strikes: Vec<Strike> = vec![];
    let mut held = HashMap::new();
    let sections = plain(rate);
    Plan::written(seq, swing, sections)
        .pass(Span {
            start: 0,
            from: 0,
            to: total,
            cycle: 0,
            straight: true,
            song: Default::default(),
            pass: 0,
            spot: Default::default(),
        })
        .advance(total, |cue| {
            if cue.on {
                held.insert(cue.id, strikes.len());
                strikes.push(tone.strike(&cue));
            } else if let Some(i) = held.remove(&cue.id) {
                tone.release(&mut strikes[i], cue.frame);
            }
        });
    for s in &mut strikes {
        if s.gate > total {
            tone.release(s, total);
        }
        s.stop = s.stop.min(total);
    }
    strikes.sort_by_key(|s| (s.start, s.key));
    ensure!(
        strikes.iter().map(|s| s.stop - s.start).sum::<u64>() <= rate.long(MAX_WORK),
        "Too many long notes for one track. Split them over several tracks"
    );
    Ok(strikes)
}
/// The map of a project without any tempo of its own.
fn plain(rate: Rate) -> Arc<[Section]> {
    let empty = Session {
        rate,
        ..Session::default()
    };
    empty.sections().into()
}
/// Render between two frames on a few threads, writing samples in order. Uses
/// at most half of the processors, so playback keeps its share.
fn synthesize(
    seq: &Sequence,
    voice: Voice,
    source: &[f32],
    strikes: &[Strike],
    rate: Rate,
    (from, to): (u64, u64),
    mut write: impl FnMut(f32) -> Result<()>,
) -> Result<()> {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get() / 2);
    let threads = threads.clamp(1, 8) as u64;
    let mut pos = from;
    while pos < to {
        let parts: Vec<_> = (0..threads)
            .map(|k| pos + k * PART)
            .filter(|&a| a < to)
            .map(|a| (a, (a + PART).min(to)))
            .collect();
        let work = |span| blocks(seq, voice, source, strikes, rate, span);
        let done = std::thread::scope(|s| {
            // This thread takes the first part, so small edits start no other.
            let rest: Vec<_> = parts[1..]
                .iter()
                .map(|&p| s.spawn(move || work(p)))
                .collect();
            let first = std::iter::once(Ok(work(parts[0])));
            first
                .chain(rest.into_iter().map(|h| h.join()))
                .collect::<std::thread::Result<Vec<_>>>()
        })
        .map_err(|_| anyhow::anyhow!("Note renderer stopped"))?;
        for x in done.into_iter().flatten() {
            write(x)?;
        }
        pos += threads * PART;
    }
    Ok(())
}
/// Render whole blocks between two frames. `from` must start a block. The
/// result does not depend on where a render starts.
fn blocks(
    seq: &Sequence,
    voice: Voice,
    source: &[f32],
    strikes: &[Strike],
    rate: Rate,
    (from, to): (u64, u64),
) -> Vec<f32> {
    let mut out = Vec::with_capacity((to - from) as usize * 2);
    let total = seq.frames_at(rate);
    let tone = Tone::new(seq, voice, source, rate);
    let mut block = vec![[0f32; 2]; BLOCK as usize];
    let mut next = strikes.partition_point(|s| s.start < from);
    let mut active: Vec<usize> = (0..next).filter(|&k| strikes[k].stop > from).collect();
    let mut pos = from;
    while pos < to {
        let end = (pos + BLOCK).min(total);
        let block = &mut block[..(end - pos) as usize];
        block.fill([0.; 2]);
        while next < strikes.len() && strikes[next].start < end {
            active.push(next);
            next += 1;
        }
        active.retain(|&k| {
            tone.add(&strikes[k], pos, block);
            strikes[k].stop > end
        });
        for (n, y) in block.iter().enumerate() {
            let tail = tail(seq, pos + n as u64, rate);
            out.push(tone.bound(y[0]) * tail);
            out.push(tone.bound(y[1]) * tail);
        }
        pos = end;
    }
    out
}

/// What a sequence renders: strikes of the older instruments, or a score.
enum Part {
    Classic(Vec<Strike>),
    Score(Box<Program>, Score),
}
struct Work<'a> {
    seq: &'a Sequence,
    voice: Voice,
    source: &'a [f32],
    rate: Rate,
    part: Part,
}
impl<'a> Work<'a> {
    fn new(
        seq: &'a Sequence,
        voice: Voice,
        swing: u8,
        source: &'a [f32],
        bank: &Bank,
        rate: Rate,
    ) -> Result<Self> {
        let part = match seq.program(bank, rate)? {
            None => Part::Classic(strikes(seq, voice, swing, source, rate)?),
            Some(p) => {
                ensure!(
                    seq.valid()
                        && swing <= 60
                        && source.len() as u64 == seq.sample.map_or(0, |s| s.len) * 2,
                    "Choose valid sequence settings"
                );
                let score = Score::new(&p, &events(seq, swing, rate), seq.frames_at(rate));
                ensure!(
                    score.work() <= rate.long(MAX_WORK),
                    "Too many long notes for one track. Split them over several tracks"
                );
                Part::Score(Box::new(p), score)
            }
        };
        Ok(Self {
            seq,
            voice,
            source,
            rate,
            part,
        })
    }
    /// Render between two frames, writing samples in order.
    fn run(&self, span: (u64, u64), mut write: impl FnMut(f32) -> Result<()>) -> Result<()> {
        match &self.part {
            Part::Classic(all) => {
                let (seq, voice, source) = (self.seq, self.voice, self.source);
                synthesize(seq, voice, source, all, self.rate, span, write)
            }
            Part::Score(p, score) => score.render(p, span, |block| {
                block.iter().flatten().try_for_each(|x| write(*x))
            }),
        }
    }
    /// The stretch where two of the same kind can differ.
    fn change(&self, next: &Self) -> Option<(u64, u64)> {
        match (&self.part, &next.part) {
            (Part::Score(_, a), Part::Score(_, b)) => a.change(b),
            (Part::Classic(a), Part::Classic(b)) => changed(a, b),
            _ => Some((0, next.seq.frames_at(next.rate))),
        }
    }
}
/// The notes as written, for an instrument of the collection.
fn events(seq: &Sequence, swing: u8, rate: Rate) -> Vec<instruments::Event> {
    let mut out = vec![];
    let total = seq.frames_at(rate);
    let sections = plain(rate);
    Plan::written(seq, swing, sections)
        .pass(Span {
            start: 0,
            from: 0,
            to: total,
            cycle: 0,
            straight: true,
            song: Default::default(),
            pass: 0,
            spot: Default::default(),
        })
        .advance(total, |cue| {
            out.push(instruments::Event::of(&cue, 0, cue.frame))
        });
    out.sort_by_key(instruments::Event::order);
    out
}

fn render(
    name: String,
    seq: Sequence,
    voice: Voice,
    swing: u8,
    source: &[f32],
    bank: Bank,
) -> Result<Track> {
    let work = Work::new(&seq, voice, swing, source, &bank, Rate::FILE)?;
    let total = seq.frames();
    let mut t = create(name, |out| {
        work.run((0, total), |x| Ok(out.write_sample(x)?))?;
        for &x in source {
            out.write_sample(x)?;
        }
        Ok(())
    })?;
    t.lane.clips[0].len = total;
    t.lane.voice = voice;
    t.lane.swing = swing;
    t.lane.sequence = Some(seq);
    t.bank = bank;
    Ok(t)
}
/// The audio of notes under some settings.
pub(super) fn rendered(
    seq: Sequence,
    voice: Voice,
    swing: u8,
    source: &[f32],
    bank: Bank,
) -> Result<Arc<Media>> {
    Ok(render("Notes".into(), seq, voice, swing, source, bank)?.media)
}
/// Where two lists in order of attack differ.
fn changed(was: &[Strike], now: &[Strike]) -> Option<(u64, u64)> {
    let (mut i, mut j) = (0, 0);
    let (mut from, mut to) = (u64::MAX, 0);
    let order = |s: &Strike| (s.start, s.key);
    while i < was.len() || j < now.len() {
        let s = match (was.get(i), now.get(j)) {
            (Some(a), Some(b)) if a == b => {
                (i, j) = (i + 1, j + 1);
                continue;
            }
            (Some(a), b) if b.is_none_or(|b| order(a) <= order(b)) => {
                i += 1;
                a
            }
            (_, Some(b)) => {
                j += 1;
                b
            }
            _ => break,
        };
        (from, to) = (from.min(s.start), to.max(s.stop));
    }
    (from < to).then_some((from, to))
}

/// Media for changed notes under the same settings: a copy of the old render
/// with only the affected blocks rendered again. The samples are the same as
/// from a full render. None if no change can be heard.
fn patch(
    old: &Media,
    before: &Sequence,
    after: &Sequence,
    voice: Voice,
    swing: u8,
    source: &[f32],
    bank: &Bank,
) -> Result<Option<Media>> {
    let total = after.frames();
    let was = Work::new(before, voice, swing, source, bank, Rate::FILE)?;
    let now = Work::new(after, voice, swing, source, bank, Rate::FILE)?;
    let Some((from, to)) = was.change(&now) else {
        return Ok(None);
    };
    let from = from / BLOCK * BLOCK;
    let to = to.next_multiple_of(BLOCK).min(total);
    if to <= from {
        return Ok(None);
    }
    let wave::Opened { data, frames, .. } = wave::open(&old.path)?;
    ensure!(frames == old.frames, "Sequence audio changed on disk");
    let temp = NamedTempFile::new()?;
    std::fs::copy(&old.path, temp.path())?;
    let mut out = BufWriter::new(File::options().write(true).open(temp.path())?);
    out.seek(SeekFrom::Start(data + from * 8))?;
    let mut peaks = old.peaks.clone();
    const { assert!(BLOCK.is_multiple_of(PEAK as u64)) };
    let (mut at, mut peak) = (from as usize * 2, 0f32);
    now.run((from, to), |x| {
        ensure!(x.is_finite(), "Non-finite sample in audio");
        out.write_all(&x.to_le_bytes())?;
        peak = peak.max(x.abs());
        at += 1;
        if at % (PEAK * 2) == 0 {
            peaks[at / (PEAK * 2) - 1] = peak;
            peak = 0.;
        }
        Ok(())
    })?;
    if at % (PEAK * 2) != 0 {
        // The last window may run on into a sampler's stored source.
        let k = at / (PEAK * 2);
        let rest = source.iter().take(PEAK * 2 - at % (PEAK * 2));
        peaks[k] = rest.fold(peak, |p, x| p.max(x.abs()));
    }
    out.flush()?;
    drop(out);
    let path = temp.path().to_owned();
    Ok(Some(Media {
        rate: old.rate,
        bytes: path.metadata()?.len(),
        path,
        frames: old.frames,
        peaks,
        layout: Default::default(),
        _scratch: Some(temp.into_temp_path()),
        loaded: Default::default(),
    }))
}

impl Track {
    /// Add bars behind the last one with notes counted from their start, and
    /// return the first new frame. Clips keep their place and sound the same.
    /// Only the new part is rendered, to the samples a full render would give.
    pub(super) fn extend(&mut self, bars: u32, notes: Vec<Note>) -> Result<u64> {
        ensure!(!self.lane.phrased(), "Give these notes a clip of their own");
        let before = self.sequence()?;
        let mut after = before.clone();
        after.bars += bars;
        ensure!(after.bars <= MAX_BARS, "This track holds {MAX_BARS} bars");
        let base = before.ticks();
        after.notes.extend(notes.into_iter().map(|n| Note {
            tick: base + n.tick,
            ..n
        }));
        after.tidy();
        let (voice, swing) = (self.lane.voice, self.lane.swing);
        let source = match before.sample {
            Some(s) => self.media.samples(before.frames(), s.len)?,
            None => vec![],
        };
        let old = before.frames();
        if self.lane.sequence.is_none() {
            // A classic pattern becomes a sequence, as with any longer edit.
            let name = self.lane.name.clone();
            self.media = render(name, after.clone(), voice, swing, &source, vec![])?.media;
        } else {
            let work = Work::new(&after, voice, swing, &source, &self.bank, self.media.rate)?;
            // Notes that rang into the old end may now ring on past it.
            let cut = old.saturating_sub(480) / BLOCK * BLOCK;
            let span = (cut, after.frames());
            let media = launcher::splice(&self.media, cut, |write| {
                work.run(span, &mut *write)?;
                source.iter().try_for_each(|x| write(*x))
            })?;
            self.media = Arc::new(media);
        }
        self.lane.sequence = Some(after);
        self.lane.notes.clear();
        Ok(old)
    }
}

/// `source` is interleaved 48 kHz stereo and must match `seq.sample`.
pub fn sequence_track(
    name: String,
    seq: Sequence,
    voice: Voice,
    swing: u8,
    source: &[f32],
) -> Result<Track> {
    render(name, seq, voice, swing, source, vec![])
}
/// A track for an instrument of the collection, with its samples.
pub fn instrument_track(name: String, seq: Sequence, swing: u8, bank: Bank) -> Result<Track> {
    ensure!(seq.collected(), "Choose an instrument first");
    render(name, seq, Voice::Sine, swing, &[], bank)
}

/// A track for these notes with everything that its instrument needs.
pub(super) fn blank_track(
    seq: Sequence,
    (voice, swing): (Voice, u8),
    source: &[f32],
    bank: Bank,
) -> Result<Track> {
    render(String::new(), seq, voice, swing, source, bank)
}

pub(crate) fn read_frames(path: &Path, from: u64, len: u64) -> Result<Vec<f32>> {
    let mut wav = WavReader::open(path)?;
    wav.seek(from as u32)?;
    let data = wav
        .samples::<f32>()
        .take(len as usize * 2)
        .collect::<std::result::Result<Vec<_>, _>>()?;
    ensure!(data.len() as u64 == len * 2, "Missing source audio");
    Ok(data)
}

// Follow a changed render length without covering later clips.
fn refit(c: &Clip, old: u64, new: u64, room: u64) -> Option<Clip> {
    if c.offset >= new {
        return None;
    }
    let mut c = c.clone();
    if new > old && c.offset + c.len == old {
        let grown = (new - old).min(room);
        c.len += grown;
        c.fade_out = c.fade_out.map(|(a, b)| {
            if b == old {
                (a + grown, b + grown)
            } else {
                (a, b)
            }
        });
    }
    c.len = c.len.min(new - c.offset);
    c.fade_in = c.fade_in.filter(|f| f.1 <= new);
    c.fade_out = c.fade_out.filter(|f| f.1 <= new);
    Some(c)
}

impl Track {
    /// Frames a clip should expose. Leaves out a sampler's stored source.
    pub fn source_frames(&self) -> u64 {
        match &self.lane.sequence {
            Some(s) if s.sample.is_some() && !self.lane.has_appended_audio => {
                s.frames().min(self.media.frames)
            }
            _ => self.media.frames,
        }
    }
    /// The editable notes. A classic one-bar pattern converts without loss.
    pub fn sequence(&self) -> Result<Sequence> {
        ensure!(
            !self.lane.has_appended_audio && self.lane.effect_print.is_none(),
            "Notes are printed to audio on this track"
        );
        if let Some(s) = &self.lane.sequence {
            return Ok(s.clone());
        }
        ensure!(
            !self.lane.notes.is_empty(),
            "Select a synth or sequence track"
        );
        let bpm = (RATE as f64 * 240. / self.media.frames as f64).round();
        Ok(Sequence::from_bar(bpm, &self.lane.notes))
    }
    /// Left channel of part of the track's audio.
    #[cfg(test)]
    pub fn excerpt_frames(&self, from: u64, len: u64) -> Result<Vec<f32>> {
        let data = self.media.samples(from, len)?;
        Ok(data.into_iter().step_by(2).collect())
    }
    /// Copy a clip as sampler source, including its fades.
    pub fn excerpt(&self, clip: usize) -> Result<Vec<f32>> {
        let c = self.lane.clips.get(clip).context("Select a clip")?;
        ensure!(!c.silent, "Select a clip that is not silenced");
        let mut data = vec![0.; c.len.min(MAX_SAMPLE) as usize * 2];
        let mut scratch = data.clone();
        c.mix(&mut self.media_of(c).reader()?, c.offset, &mut data, &mut scratch)?;
        Ok(data)
    }
}

impl Session {
    /// Render new notes or settings into an existing synth or sequence lane.
    /// Leaves the lane untouched on any error.
    pub fn resequence(
        &mut self,
        track: usize,
        seq: Sequence,
        voice: Voice,
        swing: u8,
    ) -> Result<()> {
        self.rewrite(track, seq, voice, swing, None)
    }
    /// Change the instrument together with its samples. Samples that nothing
    /// plays any more are left out.
    pub fn reinstrument(&mut self, track: usize, mut seq: Sequence, mut bank: Bank) -> Result<()> {
        let t = self.tracks.get(track).context("Select a sequence track")?;
        let (voice, swing) = (t.lane.voice, t.lane.swing);
        if t.lane.rig.is_some() {
            // The chains of its container play samples of the same bank.
            let mut all = t.clone();
            all.bank = bank;
            all.lane.sequence = Some(seq);
            all.compact_bank()?;
            let before = std::mem::replace(&mut self.tracks[track].lane.rig, all.lane.rig);
            let seq = all.lane.sequence.context("Missing notes")?;
            let done = self.rewrite(track, seq, voice, swing, Some(all.bank));
            if done.is_err() {
                self.tracks[track].lane.rig = before;
            }
            return done;
        }
        match &mut seq.patch {
            Some(p) => {
                let used = p.compact();
                bank = used
                    .iter()
                    .map(|&i| bank.get(i as usize).cloned().context("Missing sample"))
                    .collect::<Result<_>>()?;
            }
            None => bank.clear(),
        }
        self.rewrite(track, seq, voice, swing, Some(bank))
    }
    /// Devices of a track were changed in place. Put the notes of its lane on
    /// disk again where they are played from there. `old` is how it was.
    #[allow(dead_code)] // Only the default editor changes devices so.
    pub fn reprint(&mut self, track: usize, old: &Track) -> Result<()> {
        let t = self.tracks.get_mut(track).context("Select a track")?;
        let same = t.lane.rigged().is_some() == old.lane.rigged().is_some()
            && t.lane.sequence == old.lane.sequence;
        // The chains of a container are never played from disk.
        if same || t.lane.rigged().is_some() {
            return Ok(());
        }
        let Some(seq) = t.lane.sequence.clone() else {
            return Ok(());
        };
        if old.lane.rigged().is_none() {
            let bank = std::mem::replace(&mut t.bank, old.bank.clone());
            t.lane.sequence = old.lane.sequence.clone();
            t.lane.notes = old.lane.notes.clone();
            return self.reinstrument(track, seq, bank);
        }
        let (voice, swing) = (t.lane.voice, t.lane.swing);
        let next = render(t.lane.name.clone(), seq, voice, swing, &[], t.bank.clone())?;
        (t.media, t.bank, t.lane.sequence) = (next.media, next.bank, next.lane.sequence);
        Ok(())
    }
    fn rewrite(
        &mut self,
        track: usize,
        seq: Sequence,
        voice: Voice,
        swing: u8,
        bank: Option<Bank>,
    ) -> Result<()> {
        let t = self
            .tracks
            .get_mut(track)
            .context("Select a sequence track")?;
        let previous = t.sequence()?;
        let same = |b: &Bank| {
            b.len() == t.bank.len() && b.iter().zip(&t.bank).all(|(a, b)| Arc::ptr_eq(a, b))
        };
        let bank = bank.filter(|b| !same(b));
        let fresh = bank.is_some();
        let bank = bank.unwrap_or_else(|| t.bank.clone());
        ensure!(
            seq.sample.map(|s| s.len) == previous.sample.map(|s| s.len),
            "Create a new sampler track to change its source"
        );
        let source = match previous.sample {
            Some(s) => t.media.samples(previous.frames(), s.len)?,
            None => vec![],
        };
        if t.lane.sequence.is_some()
            && !fresh
            && (t.lane.voice, t.lane.swing) == (voice, swing)
            && (t.lane.phrased() || t.media.pieced())
            && previous.sounds_like(&seq)
            && seq.bars >= previous.bars
        {
            return t.retape(seq);
        }
        // Editing a few notes of a long sequence only renders around them.
        // These never change the rendered audio.
        let settings = |s: &Sequence| Sequence {
            notes: vec![],
            fx: Chain::default(),
            // Only instruments of the collection make use of the seed.
            seed: if s.collected() { s.seed } else { 0 },
            straight: false,
            ..s.clone()
        };
        if t.lane.sequence.is_some()
            && !fresh
            && (t.lane.voice, t.lane.swing) == (voice, swing)
            && settings(&previous) == settings(&seq)
        {
            if let Some(media) = patch(&t.media, &previous, &seq, voice, swing, &source, &bank)? {
                t.media = Arc::new(media);
            }
            t.lane.sequence = Some(seq);
            return Ok(());
        }
        let old = t.source_frames();
        let ticks = (previous.ticks(), seq.ticks());
        let next = render(t.lane.name.clone(), seq, voice, swing, &source, bank)?;
        let new = next.lane.clips[0].len;
        if !next
            .lane
            .sequence
            .as_ref()
            .is_some_and(|s| s.phrases.is_empty())
        {
            // Clips with phrases of their own do not follow the tape.
            t.media = next.media;
            t.bank = next.bank;
            t.lane.sequence = next.lane.sequence;
            (t.lane.voice, t.lane.swing) = (voice, swing);
            return Ok(());
        }
        let mut starts: Vec<_> = t.lane.clips.iter().map(|c| c.start).collect();
        starts.sort_unstable();
        let mut clips: Vec<Clip> = t
            .lane
            .clips
            .iter()
            .filter_map(|c| {
                let limit = starts
                    .get(starts.partition_point(|&x| x < c.end()))
                    .copied()
                    .unwrap_or(MAX_FRAMES);
                let (old, new) = match &c.flow {
                    Some(f) => (f.frame(ticks.0 as f64), f.frame(ticks.1 as f64)),
                    None => (old, new),
                };
                refit(c, old, new, limit.saturating_sub(c.end()))
            })
            .collect();
        if clips.is_empty() {
            let start = t.lane.clips.first().map_or(0, |c| c.start);
            clips.push(Clip {
                start: start.min(MAX_FRAMES - new),
                len: new,
                ..Clip::default()
            });
        }
        t.lane.clips = clips;
        for slot in t.lane.slots.iter_mut().flatten() {
            *slot = slot
                .as_ref()
                .and_then(|c| refit(c, old, new, MAX_FRAMES - c.end()));
        }
        t.media = next.media;
        t.bank = next.bank;
        t.lane.sequence = next.lane.sequence;
        t.lane.notes.clear();
        t.lane.voice = voice;
        t.lane.swing = swing;
        Ok(())
    }
}

#[cfg(test)]
mod compat;
#[cfg(test)]
mod tests {
    use super::*;
    fn note(tick: u32, key: u8, len: u32) -> Note {
        Note {
            expression: Default::default(),
            ops: Default::default(),
            tick,
            key,
            len,
            velocity: 100,
        }
    }
    fn audio(t: &Track) -> Result<Vec<f32>> {
        read_frames(&t.media.path, 0, t.media.frames)
    }
    fn energy(x: &[f32]) -> f32 {
        x.iter().map(|v| v * v).sum()
    }

    #[test]
    fn long_chords_cross_bars_and_survive_a_project() -> Result<()> {
        let mut seq = Sequence::new(120, 3);
        seq.notes = vec![note(0, 60, BAR * 2), note(0, 67, STEP), note(500, 72, 77)];
        let t = sequence_track("Seq".into(), seq.clone(), Voice::Saw, 20, &[])?;
        assert_eq!(t.media.frames, 288000);
        let x = audio(&t)?;
        // The held key still sounds late in bar two, and bar three is silent.
        assert!(energy(&x[2 * 180000..2 * 181000]) > 1.);
        assert_eq!(energy(&x[2 * 200000..]), 0.);
        let mut s = Session::default();
        s.tracks.push(t);
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("a.tcs");
        s.save(&path, false)?;
        let opened = Session::open(&path)?;
        assert_eq!(opened.tracks[0].lane, s.tracks[0].lane);
        assert_eq!(audio(&opened.tracks[0])?, x);
        let damage: [fn(&mut Sequence); 7] = [
            |q| q.notes[0].len = u32::MAX,
            |q| q.notes[0].velocity = 0,
            |q| q.notes[0].key = 128,
            |q| q.bars = u32::MAX,
            |q| q.bpm = 0.into(),
            |q| q.instrument = Instrument::Sampler,
            |q| {
                q.sample = Some(Sample {
                    len: u64::MAX,
                    root: 60,
                })
            },
        ];
        for (i, damage) in damage.into_iter().enumerate() {
            let mut bad = s.clone();
            damage(bad.tracks[0].lane.sequence.as_mut().unwrap());
            let path = dir.path().join(format!("bad{i}.tcs"));
            bad.save(&path, false)?;
            assert!(Session::open(&path).is_err(), "case {i}");
        }
        Ok(())
    }

    #[test]
    fn classic_bar_converts_and_resizes_around_clips() -> Result<()> {
        let mut s = Session::default();
        let bar = vec![(0, 60, 90), (3, 64, 80)];
        s.tracks.push(synth(127, bar.clone(), Voice::Sine, 30)?);
        let old = s.tracks[0].media.frames;
        let mut seq = s.tracks[0].sequence()?;
        assert_eq!((seq.bpm, seq.frames()), (127.into(), old));
        let mut second = s.tracks[0].lane.clips[0].clone();
        second.start = old;
        second.fade_out = Some((old - 100, old));
        s.tracks[0].lane.clips.push(second);
        seq.resize(2);
        let new = seq.frames();
        s.resequence(0, seq.clone(), Voice::Sine, 30)?;
        let lane = &s.tracks[0].lane;
        assert!(lane.notes.is_empty());
        assert_eq!((lane.clips[0].len, lane.clips[1].len), (old, new));
        assert_eq!(lane.clips[1].fade_out, Some((new - 100, new)));
        seq.resize(1);
        s.resequence(0, seq.clone(), Voice::Sine, 30)?;
        assert!(s.tracks[0].lane.clips.iter().all(|c| c.len == old));
        // Classic rendering refuses a sequence instead of replacing it.
        assert!(s.revoice(0, bar, Voice::Sine, 0).is_err());
        seq.bpm = 0.into();
        let before = s.tracks[0].lane.clone();
        assert!(s.resequence(0, seq, Voice::Sine, 0).is_err());
        assert_eq!(s.tracks[0].lane, before);
        Ok(())
    }

    #[test]
    fn quantize_swing_and_cells() -> Result<()> {
        let mut s = Sequence::new(120, 2);
        s.notes = vec![
            note(55, 60, 100),
            note(110, 60, 300),
            note(BAR * 2 - 10, 64, 10),
        ];
        s.quantize(STEP);
        assert_eq!(
            s.notes,
            [
                note(0, 60, 100),
                note(120, 60, 300),
                note(BAR * 2 - STEP, 64, 10)
            ]
        );
        assert_eq!(s.frame(STEP, 50), 9000);
        assert_eq!(s.frame(STEP * 2, 50), 12000);
        assert!(s.frame(STEP + 60, 50) < s.frame(STEP * 2, 50));
        assert!(s.toggle(BAR - STEP, 70, STEP * 4, 90)?);
        assert_eq!(
            s.cells(1).filter(|c| c.2 == 70).collect::<Vec<_>>(),
            [(0., 3., 70, 90)]
        );
        // The held part can be removed from the bar where it is seen.
        assert!(!s.toggle(BAR + STEP, 70, STEP, 90)?);
        assert_eq!(s.cells(0).filter(|c| c.2 == 70).count(), 0);
        Ok(())
    }

    #[test]
    fn sampler_keeps_its_source_and_drums_sound() -> Result<()> {
        let source: Vec<f32> = (0..9600)
            .flat_map(|i| [(i as f32 * 0.05).sin() * 0.5, 0.])
            .collect();
        let mut seq = Sequence::new(120, 1);
        seq.instrument = Instrument::Sampler;
        seq.sample = Some(Sample {
            len: 9600,
            root: 60,
        });
        seq.notes = vec![note(0, 72, BAR)];
        let t = sequence_track("Pad".into(), seq.clone(), Voice::Sine, 0, &source)?;
        assert_eq!(t.source_frames(), 96000);
        let x = audio(&t)?;
        assert_eq!(&x[96000 * 2..], &source);
        // One octave up lasts half as long. The empty side stays empty.
        assert!(energy(&x[2 * 4000..2 * 4700]) > 1.);
        assert_eq!(energy(&x[2 * 4801..96000 * 2]), 0.);
        assert!(x.chunks_exact(2).all(|f| f[1] == 0.));
        let mut s = Session::default();
        s.tracks.push(t);
        seq.resize(2);
        s.resequence(0, seq.clone(), Voice::Sine, 0)?;
        assert_eq!(&audio(&s.tracks[0])?[192000 * 2..], &source);
        seq.instrument = Instrument::Drums;
        for key in [36, 38, 42, 45, 49] {
            seq.notes = vec![note(0, key, STEP)];
            s.resequence(0, seq.clone(), Voice::Sine, 0)?;
            let x = audio(&s.tracks[0])?;
            assert!(energy(&x[..9600]) > 1. && x.iter().all(|v| v.abs() <= 1.));
        }
        Ok(())
    }

    #[test]
    fn small_edits_render_exactly_like_a_full_render() -> Result<()> {
        let bytes = |t: &Track| std::fs::read(&t.media.path);
        let ramp: Vec<f32> = (0..9000).map(|i| (i % 200) as f32 / 400.).collect();
        for kind in [Instrument::Synth, Instrument::Drums, Instrument::Sampler] {
            let mut seq = Sequence::new(97, 24);
            seq.instrument = kind;
            seq.release = 350;
            let source: &[f32] = if kind == Instrument::Sampler {
                seq.sample = Some(Sample {
                    len: 4500,
                    root: 60,
                });
                &ramp
            } else {
                &[]
            };
            seq.notes = (0..300)
                .map(|i| note(i * 150, 36 + (i * 7 % 40) as u8, 40 + i % 7 * 90))
                .collect();
            let t = sequence_track("Seq".into(), seq.clone(), Voice::Saw, 35, source)?;
            let first = bytes(&t)?;
            let mut s = Session::default();
            s.tracks.push(t.clone());
            // Move, delete, add, and reach into the last block.
            let edits: [&dyn Fn(&mut Sequence); 5] = [
                &|s| s.notes[120].tick += 77,
                &|s| {
                    s.notes.remove(121);
                },
                &|s| s.notes.push(note(20001, 90, 700)),
                &|s| s.notes.last_mut().unwrap().velocity = 20,
                &|s| s.notes.push(note(BAR * 24 - 5, 30, 5)),
            ];
            for edit in edits {
                edit(&mut seq);
                seq.tidy();
                let before = s.tracks[0].sequence()?;
                let old = &s.tracks[0].media;
                assert!(patch(old, &before, &seq, Voice::Saw, 35, source, &vec![])?.is_some());
                s.resequence(0, seq.clone(), Voice::Saw, 35)?;
                let full = sequence_track("Seq".into(), seq.clone(), Voice::Saw, 35, source)?;
                assert!(bytes(&s.tracks[0])? == bytes(&full)?, "{kind:?}");
                assert_eq!(s.tracks[0].media.peaks, full.media.peaks);
                assert_eq!(s.tracks[0].media.bytes, full.media.bytes);
                assert_eq!(s.tracks[0].lane, full.lane);
            }
            // Earlier revisions keep their own audio for undo.
            assert!(bytes(&t)? == first);
        }
        Ok(())
    }
}
