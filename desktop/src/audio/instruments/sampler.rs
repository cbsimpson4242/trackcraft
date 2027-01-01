// SPDX-License-Identifier: GPL-3.0-or-later
//! Plays samples: zones over keys and velocities that can take turns, loops
//! with a crossfade, and band-limited interpolation at any speed. The other
//! ways a zone can play are in `motion.rs`.
use super::{
    bins, character,
    dsp::{hash, lerp, tables, Adsr, Env, Filter, Lfo, REACH, TICK},
    groups::{self, Groups},
    motion::{self, Bending, Cutting, Cycling, Grains, Lease, Motion, Pool, View, Way},
    params::*,
    partials::{Partials, PARTIALS},
    stretched,
    pieces::{self, Part, Pick, Piece, HIGHEST, KNOB},
    voices::{Layer, Mods, Rules, Sound as Voice, Start, LAYERS, POOL},
    Program, Wave, MAX_VOICES,
};
use crate::session::rate::Rate;
use crate::audio::exact::Exact;
use crate::{
    audio::modulation::rush::{runs, Rushes},
    session::key::Key,
};
use crate::session::stretch::{voice::Kit, Style};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub const MAX_ZONES: usize = 1024;
/// Places where a zone can be cut.
pub const MAX_MARKS: usize = 1024;
/// Zones can wait for so many others to have their turn.
pub const TURNS: u8 = 64;
/// Notes that are struck at the same time, as far as room is made for them.
const CHORD: usize = 8;

/// Where and how one sample plays. Positions are frames of the sample.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Zone {
    #[serde(default)]
    pub name: String,
    /// Stable automation address. Zero until something in it is automated.
    #[serde(default, skip_serializing_if = "unused")]
    pub id: u16,
    /// Position in the track's bank.
    pub sample: u16,
    pub low: u8,
    pub high: u8,
    /// Velocities it answers to.
    pub soft: u8,
    pub loud: u8,
    /// Zones with numbers from 1 take turns. Zero always plays.
    #[serde(default)]
    pub turn: u8,
    /// Key that plays it as it is.
    pub root: u8,
    #[serde(default)]
    pub cents: i16,
    pub start: u64,
    pub end: u64,
    /// Repeats between these while the key is down and while it rings.
    #[serde(default)]
    pub repeat: Option<(u64, u64)>,
    /// Frames before the end of the loop that blend into its beginning.
    #[serde(default)]
    pub fade: u64,
    /// Decibels.
    #[serde(default)]
    pub gain: f32,
    #[serde(default)]
    pub pan: f32,
    /// Plays to its end whatever the key does.
    #[serde(default)]
    pub once: bool,
    /// How it follows the key.
    #[serde(default, skip_serializing_if = "usual")]
    pub way: Way,
    /// Plays backwards.
    #[serde(default, skip_serializing_if = "usual")]
    pub turned: bool,
    /// The loop goes back and forth.
    #[serde(default, skip_serializing_if = "usual")]
    pub bounce: bool,
    /// The loop ends with the key, and what follows it is heard.
    #[serde(default, skip_serializing_if = "usual")]
    pub leave: bool,
    /// Starts when the key comes up.
    #[serde(default, skip_serializing_if = "usual")]
    pub late: bool,
    /// Zones of one number cut each other off, or only those of `choked_by`
    /// if there is one.
    #[serde(default, skip_serializing_if = "usual")]
    pub choke: u8,
    #[serde(default, skip_serializing_if = "usual")]
    pub choked_by: u8,
    /// Keys or velocities over which it fades in and out: from the lowest key,
    /// to the highest, from the softest and to the loudest.
    #[serde(default, skip_serializing_if = "usual")]
    pub fades: [u8; 4],
    /// Plays by chance: only if a number drawn for the note lies between
    /// these, from 0 to 1.
    #[serde(default, skip_serializing_if = "usual")]
    pub chance: Option<(f32, f32)>,
    /// Its length in quarter notes, or zero.
    #[serde(default, skip_serializing_if = "usual")]
    pub beats: f32,
    /// Where slices begin, in order.
    #[serde(default, skip_serializing_if = "usual")]
    pub marks: Vec<u64>,
    /// Its own envelope and cutoff, as imported sounds have them.
    #[serde(default, skip_serializing_if = "usual")]
    pub own: Option<Own>,
    /// Which of its slices a note plays.
    #[serde(default, skip_serializing_if = "usual")]
    pub pick: Pick,
    /// Slices whose pitch is known play in tune.
    #[serde(default, skip_serializing_if = "usual")]
    pub tuned: bool,
    /// Pitch from some frames on, in cents above key 0, or zero where there is
    /// none.
    #[serde(default, skip_serializing_if = "usual")]
    pub tones: Vec<(u64, u16)>,
    /// Number of the group whose settings it shares, or zero.
    #[serde(default, skip_serializing_if = "usual")]
    pub group: u8,
    /// Free values of its slices, for modulators.
    #[serde(default, skip_serializing_if = "usual")]
    pub values: super::worth::Worth,
    /// How it is stretched where it plays as clips do, if it is not said yet.
    #[serde(default, skip_serializing_if = "usual")]
    pub stretch: Option<Style>,
}
fn unused(id: &u16) -> bool {
    *id == 0
}
fn usual<T: PartialEq + Default>(x: &T) -> bool {
    *x == T::default()
}
/// Times in milliseconds, in place of the sampler's own.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Own {
    #[serde(default, skip_serializing_if = "usual")]
    pub delay: f32,
    pub attack: f32,
    #[serde(default, skip_serializing_if = "usual")]
    pub hold: f32,
    pub decay: f32,
    /// In hundredths.
    pub sustain: f32,
    pub release: f32,
    /// In hertz. The sampler's own cutoff lowers it further.
    #[serde(default, skip_serializing_if = "usual")]
    pub cutoff: Option<f32>,
}
impl Default for Own {
    fn default() -> Self {
        Self {
            delay: 0.,
            attack: 0.,
            hold: 0.,
            decay: 500.,
            sustain: 100.,
            release: 120.,
            cutoff: None,
        }
    }
}
impl Own {
    pub const LONGEST: f32 = 60_000.;
    fn valid(&self) -> bool {
        let times = [self.delay, self.attack, self.hold, self.decay, self.release];
        times.iter().all(|t| (0. ..=Self::LONGEST).contains(t))
            && (0. ..=100.).contains(&self.sustain)
            && self.cutoff.is_none_or(|c| (20. ..=20_000.).contains(&c))
    }
    fn envelope(&self, rate: Rate) -> Adsr {
        let sustain = self.sustain / 100.;
        let e = Adsr::ms(self.attack, self.decay, sustain, self.release, rate);
        Adsr {
            hold: rate.ms(self.hold).round(),
            ..e
        }
    }
    /// Whole ticks, so that everything in a voice begins on one.
    fn wait(&self, rate: Rate) -> u64 {
        rate.ms(self.delay) as u64 / TICK as u64 * TICK as u64
    }
}
impl Zone {
    pub fn new(name: String, sample: u16, frames: u64, root: u8) -> Self {
        Self {
            name,
            id: 0,
            sample,
            low: 0,
            high: 127,
            soft: 1,
            loud: 127,
            turn: 0,
            root,
            cents: 0,
            start: 0,
            end: frames,
            repeat: None,
            fade: 0,
            gain: 0.,
            pan: 0.,
            once: false,
            way: Way::default(),
            turned: false,
            bounce: false,
            leave: false,
            late: false,
            choke: 0,
            choked_by: 0,
            fades: [0; 4],
            chance: None,
            beats: 0.,
            marks: vec![],
            own: None,
            pick: Pick::default(),
            tuned: false,
            tones: vec![],
            group: 0,
            values: vec![],
            stretch: None,
        }
    }
    pub fn valid(&self) -> bool {
        self.name.chars().count() <= 200
            && self.low <= self.high
            && self.high < 128
            && (1..=self.loud).contains(&self.soft)
            && self.loud < 128
            && self.turn <= TURNS
            && self.root < 128
            && self.cents.unsigned_abs() <= 1200
            && self.start < self.end
            && self.repeat.is_none_or(|(a, b)| {
                self.start <= a
                    && a < b
                    && b <= self.end
                    && self.fade <= Self::room(self.start, a, b)
            })
            && (-60.0..=24.).contains(&self.gain)
            && (-1.0..=1.).contains(&self.pan)
            && self.choke <= CHOKES
            && self.choked_by <= UNCHOKED
            && self.fades.iter().all(|f| *f < 128)
            && self.chance.is_none_or(|(a, b)| 0. <= a && a < b && b <= 1.)
            && (0. ..=100_000.).contains(&self.beats)
            && self.marks.len() <= MAX_MARKS
            && self.marks.windows(2).all(|w| w[0] < w[1])
            && self.own.as_ref().is_none_or(Own::valid)
            && self.tones.len() <= MAX_MARKS + 1
            && self.tones.windows(2).all(|w| w[0].0 < w[1].0)
            && self.tones.iter().all(|t| t.1 <= HIGHEST)
            && self.group as usize <= groups::COUNT
            && self.worth_valid()
            && self.stretch.is_none_or(|s| s.sounds_in_voices())
    }
    /// How it is stretched where it plays as clips do.
    pub fn style(&self) -> Style {
        self.stretch.unwrap_or(Style::fresh())
    }
    /// Longest crossfade of a loop.
    pub fn room(start: u64, a: u64, b: u64) -> u64 {
        (b - a).min(a - start)
    }
    pub fn holds(&self, key: u8, velocity: u8) -> bool {
        (self.low..=self.high).contains(&key) && (self.soft..=self.loud).contains(&velocity)
    }
    /// Level of a note between its edges. Two zones that fade into each other
    /// over the same keys are as loud together as one.
    pub fn blend(&self, key: u8, velocity: u8) -> f32 {
        let [a, b, c, d] = self.fades;
        let part = |fade: u8, inside: i32| match fade {
            0 => 1.,
            n => ((inside as f32 + 1.) / (n as f32 + 1.)).clamp(0., 1.),
        };
        let (key, velocity) = (key as i32, velocity as i32);
        let share = part(a, key - self.low as i32)
            * part(b, self.high as i32 - key)
            * part(c, velocity - self.soft as i32)
            * part(d, self.loud as i32 - velocity);
        share.sqrt()
    }
    /// It plays as the sampler always did.
    fn plain(&self) -> bool {
        !(self.turned || self.bounce || self.leave)
    }
}

/// Highest choke group, and the number that stands for being cut by none.
pub const CHOKES: u8 = 32;
pub const UNCHOKED: u8 = CHOKES + 1;

/// MIDI key of a note name such as `A3`, `f#2` or `Bb-1`, or of a number.
/// Middle C is C4.
pub fn key_of(text: &str) -> Option<u8> {
    let text = text.trim();
    if let Ok(n) = text.parse::<u8>() {
        return (n < 128).then_some(n);
    }
    let mut chars = text.chars();
    let note = "c d ef g a b".find(chars.next()?.to_ascii_lowercase())? as i32;
    let rest = chars.as_str();
    let (shift, rest) = match rest.chars().next()? {
        '#' | 's' | 'S' => (1, &rest[1..]),
        'b' => (-1, &rest[1..]),
        _ => (0, rest),
    };
    let digits = rest.strip_prefix('-').unwrap_or(rest);
    if digits.len() != 1 || !digits.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let octave: i32 = rest.parse().ok()?;
    u8::try_from((octave + 1) * 12 + note + shift)
        .ok()
        .filter(|k| *k < 128)
}

// ------------------------------------------------------------ playing back

/// Frames of a recording for each one that is heard, at its own speed. The
/// recordings of a bank are at the rate of files. They are read as they are and
/// not converted first, so that loops and slices begin on whole frames of them
/// at any rate, and a loop of one cycle stays in tune.
pub fn pace(rate: Rate) -> f64 {
    Rate::FILE.f64() / rate.f64()
}

/// A place in a sample and how it moves on.
#[derive(Clone, Copy, Default)]
pub struct Tape {
    pub at: f64,
    /// It has come around at least once.
    around: bool,
}
/// Part of a sample to play.
#[derive(Clone, Copy)]
pub struct Reel {
    pub start: u64,
    pub end: u64,
    pub repeat: Option<(u64, u64)>,
    pub fade: u64,
}
/// The kernel grows with speed up to this many frames on each side.
const WIDEST: f32 = 48.;
/// Leaves room for the slope below half the rate when reading faster.
const ROOM: f32 = 0.92;
impl Tape {
    /// One frame as it is heard, with the loop unrolled.
    pub fn frame(&self, x: &[f32], r: &Reel, i: i64) -> [f32; 2] {
        let get = |i: i64| {
            let k = i.max(0) as usize * 2;
            match x.get(k..k + 2) {
                Some(f) if i >= 0 => [f[0], f[1]],
                _ => [0.; 2],
            }
        };
        let Some((a, b)) = r.repeat.map(|(a, b)| (a as i64, b as i64)) else {
            let inside = (r.start as i64..r.end as i64).contains(&i);
            return if inside { get(i) } else { [0.; 2] };
        };
        if i < r.start as i64 {
            return [0.; 2];
        }
        let len = b - a;
        let i = if i >= b || (self.around && i < a) {
            a + (i - a).rem_euclid(len)
        } else {
            i
        };
        let into = i - (b - r.fade as i64);
        if into < 0 || r.fade == 0 {
            return get(i);
        }
        let t = into as f32 / r.fade as f32;
        let (p, q) = (get(i), get(i - len));
        [lerp(p[0], q[0], t), lerp(p[1], q[1], t)]
    }
    /// Add frames at `speed` times the pace of the recording.
    pub fn play(&mut self, x: &[f32], r: &Reel, speed: f64, out: &mut [[f32; 2]]) {
        let t = tables();
        let speed = speed.clamp(0., 256.);
        // Reading faster moves the top of the spectrum up. Cut it first.
        let wide = (speed as f32).max(1.);
        let half = if wide == 1. {
            REACH as i64
        } else {
            (REACH as f32 * wide / ROOM).min(WIDEST).ceil() as i64
        };
        let plain = match r.repeat {
            Some((a, b)) => (if self.around { a } else { r.start }, b - r.fade),
            None => (r.start, r.end),
        };
        for y in out {
            let base = self.at.floor();
            let place = (self.at - base) as f32;
            let i = base as i64;
            let mut sum = [0f32; 2];
            let (first, last) = (i - half + 1, i + half);
            let near = first >= plain.0 as i64 && last < plain.1 as i64;
            if wide == 1. {
                let w = t.between(place);
                let from = first.max(0) as usize * 2;
                match x.get(from..from + 4 * REACH).filter(|_| near) {
                    Some(x) => {
                        for (w, f) in w.iter().zip(x.chunks_exact(2)) {
                            sum[0] += w * f[0];
                            sum[1] += w * f[1];
                        }
                    }
                    None => {
                        for (k, w) in w.iter().enumerate() {
                            let f = self.frame(x, r, first + k as i64);
                            sum[0] += w * f[0];
                            sum[1] += w * f[1];
                        }
                    }
                }
            } else {
                // Squeezed into the widest kernel, the slope gets softer.
                let narrow = ROOM / wide;
                let full = REACH as f32 * wide / ROOM <= WIDEST;
                let mut all = 0.;
                for k in first..=last {
                    let d = (k - i) as f32 - place;
                    let w = if full {
                        t.weight(d * narrow)
                    } else {
                        let x = std::f32::consts::PI * d * narrow;
                        let s = if x.abs() < 1e-4 { 1. } else { x.xsin() / x };
                        let c = (std::f32::consts::FRAC_PI_2 * d / half as f32).xcos();
                        s * c.max(0.) * c.max(0.)
                    };
                    let f = if near {
                        let k = k as usize * 2;
                        x.get(k..k + 2).map_or([0.; 2], |f| [f[0], f[1]])
                    } else {
                        self.frame(x, r, k)
                    };
                    all += w;
                    sum[0] += w * f[0];
                    sum[1] += w * f[1];
                }
                let level = if all > 0.1 { 1. / all } else { 0. };
                sum = sum.map(|x| x * level);
            }
            y[0] += sum[0];
            y[1] += sum[1];
            self.advance(r, speed);
        }
    }
    pub fn advance(&mut self, r: &Reel, frames: f64) {
        self.at += frames;
        if let Some((a, b)) = r.repeat {
            if self.at >= b as f64 {
                self.at = a as f64 + (self.at - a as f64) % (b - a) as f64;
                self.around = true;
            }
        }
    }
}

// -------------------------------------------------------------- instrument

const PLAY: &[Param] = &[
    semitones("tune", "Tune", 48., 0.),
    cents("fine", "Fine"),
    percent("start", "Start offset", 0.),
    percent("start_velocity", "Soft starts late", 0.),
    decibels("level", "Output", 0.),
];
const FILTER: &[Param] = &[
    choice("mode", "Type", super::dsp::FILTERS, 1),
    hertz("cutoff", "Cutoff", 20., 20_000., 20_000.),
    percent("resonance", "Resonance", 0.),
    percent("drive", "Drive", 0.),
    percent("track", "Key track", 0.),
    octaves("envelope", "Envelope", 0.),
];
const AMP: &[Param] = &[
    time("attack", "Attack", 10_000., 0.),
    time("decay", "Decay", 20_000., 500.),
    percent("sustain", "Sustain", 100.),
    time("release", "Release", 20_000., 120.),
    percent("velocity", "Velocity", 80.),
];
/// The playhead of every way to play that has one of its own.
const MOTION: &[Param] = &[
    Param {
        id: "speed",
        name: "Speed",
        min: -400.,
        max: 400.,
        default: 100.,
        unit: Unit::Percent,
    },
    choice("tempo", "Follows", &["Recording", "Song tempo"], 0),
    percent("position", "Position", 0.),
];
const CYCLE: &[Param] = &[
    choice("length", "Length", motion::LENGTHS, 1),
    semitones("formant", "Formant", 24., 0.),
    choice("between", "Between", &["Steps", "Smooth"], 1),
];
const GRAINS: &[Param] = &[
    Param {
        id: "size",
        name: "Grain size",
        min: 2.,
        max: 1_000.,
        default: 80.,
        unit: Unit::Milliseconds,
    },
    hertz("density", "Density", 1., 200., 40.),
    percent("scatter", "Scatter", 20.),
    choice("window", "Window", motion::WINDOWS, 0),
    choice("direction", "Direction", motion::DIRECTIONS, 0),
];
const SPRAY: &[Param] = &[
    time("position", "Place", 2_000., 15.),
    Param {
        id: "pitch",
        name: "Pitch",
        min: 0.,
        max: 24.,
        default: 0.,
        unit: Unit::Semitones,
    },
    percent("spread", "Width", 30.),
];
const FRAGMENTS: &[Param] = &[
    choice("every", "Begin at", motion::CUTS, 0),
    choice("tail", "Gaps", motion::TAILS, 0),
    percent("hold", "Gate", 100.),
    time("fade", "Fade", 500., 10.),
];
const SPECTRAL: &[Param] = &[
    choice("window", "Window", bins::SIZES, 1),
    semitones("formant", "Formant", 24., 0.),
    percent("follow", "Follow key", 0.),
    choice("attacks", "Attacks", &["Stretched", "Kept"], 1),
];
const PITCH: &[Param] = &[
    semitones("depth", "Depth", 48., 0.),
    time("attack", "Attack", 10_000., 0.),
    time("decay", "Decay", 20_000., 120.),
    percent("sustain", "Sustain", 0.),
    time("release", "Release", 20_000., 120.),
];
const MORE: &[Param] = &[
    time("hold", "Hold", 10_000., 0.),
    // As many as there always were, since more would change older projects.
    count("layers", "Layers", LAYERS, 4),
];
/// Which slice plays, where zones choose one of them.
const SLICES: &[Param] = &[
    percent("place", "Slice", 0.),
    Param {
        id: "seed",
        name: "Seed",
        min: 0.,
        max: 999.,
        default: 0.,
        unit: Unit::Count,
    },
];
const CHARACTER: &[Param] = &[
    choice("repitch", "Repitch", character::TONES, 0),
    choice("cycle", "Cycle", character::TONES, 0),
    choice("window", "Cycle window", character::SEAMS, 0),
];
/// Groups from here on came later. Files that number the settings of a device
/// have them at the end.
pub const FIRST: usize = 8;
pub const GROUPS: &[(&str, &str, &[Param])] = &[
    ("play", "Playback", PLAY),
    ("filter", "Filter", FILTER),
    ("filter_env", "Filter envelope", SHAPER),
    ("amp_env", "Amp envelope", AMP),
    ("lfo1", "LFO 1", LFO),
    ("lfo1_to", "LFO 1 to", &[LFO_TO[0], LFO_TO[1], LFO_TO[3]]),
    ("voice", "Voices", VOICE),
    ("touch", "Expression", &[TOUCH[0], TOUCH[1], TOUCH[2]]),
    ("motion", "Motion", MOTION),
    ("cycle", "Cycle", CYCLE),
    ("grains", "Grains", GRAINS),
    ("spray", "Spray", SPRAY),
    ("fragments", "Fragments", FRAGMENTS),
    ("spectral", "Spectral", SPECTRAL),
    ("pitch_env", "Pitch envelope", PITCH),
    ("more", "More", MORE),
    ("slices", "Slices", SLICES),
    ("character", "Tone character", CHARACTER),
    ("partials", "Partials", PARTIALS),
    ("groups", "Zone groups", groups::SELECT),
    ("group1", "Group 1", groups::GROUP),
    ("group1_env", "Group 1 envelope", groups::ENVELOPE),
    ("group2", "Group 2", groups::GROUP),
    ("group2_env", "Group 2 envelope", groups::ENVELOPE),
    ("group3", "Group 3", groups::GROUP),
    ("group3_env", "Group 3 envelope", groups::ENVELOPE),
    ("group4", "Group 4", groups::GROUP),
    ("group4_env", "Group 4 envelope", groups::ENVELOPE),
    ("group5", "Group 5", groups::GROUP),
    ("group5_env", "Group 5 envelope", groups::ENVELOPE),
    ("group6", "Group 6", groups::GROUP),
    ("group6_env", "Group 6 envelope", groups::ENVELOPE),
    ("group7", "Group 7", groups::GROUP),
    ("group7_env", "Group 7 envelope", groups::ENVELOPE),
    ("group8", "Group 8", groups::GROUP),
    ("group8_env", "Group 8 envelope", groups::ENVELOPE),
];
#[derive(Clone, Default)]
pub struct Set {
    pub zones: Vec<Zone>,
    /// Slices of each zone, as it plays.
    cuts: Arc<[Arc<[i64]>]>,
    /// The same as sounds of their own, for zones that play one at a time.
    parts: Arc<[Vec<Part>]>,
    /// Room for voices with a playhead of their own, if some zone has them.
    pool: Option<Arc<Pool>>,
    /// What zones and their slices are made from where they are stretched as
    /// clips are. All of a zone comes first. And the room for that.
    kits: Arc<[Vec<Option<Arc<Kit>>>]>,
    clips: Option<Arc<Pool>>,
    tune: f32,
    start: f32,
    start_velocity: f32,
    level: f32,
    tone: Tone,
    shaper: (Adsr, f32),
    amp: (Adsr, f32),
    slow: super::dsp::Slow,
    to_pitch: f32,
    to_cutoff: f32,
    to_level: f32,
    pub rules: Rules,
    pressure_cutoff: f32,
    pressure_level: f32,
    timbre_cutoff: f32,
    motion: Motion,
    /// Semitones that the pitch envelope reaches.
    depth: f32,
    bend: Adsr,
    layers: usize,
    /// Where the knob for slices is, and what sets their chances apart.
    pub(super) place: f32,
    draw: u32,
    /// The free values of slices, by zone and in the order they are heard.
    pub(super) worths: Arc<[Vec<super::worth::Values>]>,
    /// How a tape is read.
    character: usize,
    groups: Groups,
    /// The project's, for partials that go to its notes.
    key: Option<Key>,
    rate: Rate,
}
/// What a note brings along for the choice of its zones and slices.
pub struct Lot<'a> {
    pub turn: &'a mut u32,
    /// How often each zone has played one of its slices.
    pub picks: &'a mut [u32],
    /// A share from 0 to 1, for zones that play by chance.
    pub chance: f32,
    pub draw: u32,
}
impl Set {
    pub fn new(zones: &[Zone]) -> Self {
        let cuts: Arc<[Arc<[i64]>]> = zones.iter().map(motion::slices).collect();
        let all = zones.iter().zip(&*cuts);
        Self {
            zones: zones.to_vec(),
            parts: all.map(|(z, cuts)| pieces::parts(z, cuts)).collect(),
            worths: super::worth::heard(zones),
            cuts,
            ..Self::default()
        }
    }
    /// Make what voices need, once the settings are known. Each note starts
    /// `stack` voices for every zone it plays.
    pub fn prepare(&mut self, stack: usize) {
        let uses = |way: Way| self.zones.iter().any(|z| z.way == way);
        let kits: Vec<_> = self.kits.iter().flatten().flatten().cloned().collect();
        if !kits.is_empty() {
            // As many again fade out while others begin.
            self.clips = Some(Pool::of_clips(2 * stretched::VOICES, kits.into()));
        }
        if self.zones.iter().all(|z| matches!(z.way, Way::Repitch | Way::Stretched)) {
            return;
        }
        let bins = uses(Way::Spectral).then(|| {
            bins::warm();
            // The longest window, as the setting may move while notes play.
            bins::length(2)
        });
        // As many as can sound. The chord before may still fade out, and one
        // that is struck at once starts all of its layers before it ends any.
        let voices = (self.rules.voices * stack).clamp(8, MAX_VOICES);
        let chord = CHORD * self.overlap() * stack;
        // A host never has more than its pool at once.
        let count = (voices + voices.max(chord)).min(POOL) + CHORD;
        self.pool = Some(Pool::new(count, bins));
    }
    /// Work out what zones sound like that are stretched as clips are, at these
    /// tempos.
    pub fn stretch(&mut self, waves: &[Wave], tempos: &[f32]) -> anyhow::Result<()> {
        if self.zones.iter().all(|z| z.way != Way::Stretched) {
            return Ok(());
        }
        let one = |i: usize, part: u16| -> anyhow::Result<Option<Arc<Kit>>> {
            let Some(z) = self.piece(i, part) else {
                return Ok(None);
            };
            let tune = self.tuning(&z);
            let keys = match z.stays(part) {
                true => z.root..=z.root,
                false => z.low..=z.high,
            };
            let wave = &waves[z.sample as usize];
            stretched::kit(&z, z.style(), wave, (tune, keys), tempos).map(Some)
        };
        let all = self.zones.iter().enumerate();
        let all = all.map(|(i, z)| match (z.way, self.slices(i).len() as u16) {
            (Way::Stretched, 0) => Ok(vec![one(i, 0)?]),
            (Way::Stretched, n) => (0..=n).map(|k| if k == 0 { Ok(None) } else { one(i, k) }).collect(),
            _ => Ok(vec![]),
        });
        self.kits = all.collect::<anyhow::Result<Vec<_>>>()?.into();
        Ok(())
    }
    fn kit(&self, zone: usize, part: u16) -> Option<&Arc<Kit>> {
        self.kits.get(zone)?.get(part as usize)?.as_ref()
    }
    /// How much longer than its recording a stretched zone is to be.
    fn ratio(&self, z: &Zone) -> f64 {
        match self.motion.tempo && z.beats > 0. {
            true => stretched::ratio(z.beats, self.motion.bpm, z.end - z.start),
            false => 1.,
        }
    }
    /// Semitones that the instrument and a group add to a zone.
    fn tuning(&self, z: &Zone) -> f32 {
        self.tune + self.groups.of(z.group).map_or(0., |g| g.tune)
    }
    /// Have what was made for more voices.
    pub fn take_room(&mut self, wide: &mut Self) {
        self.pool = wide.pool.take();
        self.clips = wide.clips.take();
    }
    /// Most zones that one key can start.
    fn overlap(&self) -> usize {
        let mut all = [0usize; 128];
        for z in &self.zones {
            let keys = all[z.low as usize & 127..=z.high as usize & 127].iter_mut();
            keys.for_each(|n| *n += 1);
        }
        let most = all.into_iter().max().unwrap_or(0);
        most.min(self.layers).min(LAYERS)
    }
    /// Go on after a set whose voices still sound. Their desks belong to its
    /// pool, which stays, so that the last of them does not have to take it
    /// apart while others play.
    pub fn succeed(&mut self, old: &mut Self) {
        Pool::hand(&mut self.pool, &mut old.pool);
        Pool::hand(&mut self.clips, &mut old.clips);
    }
    pub fn read(&mut self, r: &mut Reader) {
        self.rate = r.rate();
        self.tune = r.raw() + r.share();
        self.start = r.share();
        self.start_velocity = r.share();
        self.level = r.gain();
        self.tone = r.tone();
        self.shaper = r.envelope();
        self.amp = r.envelope();
        self.slow = r.slow();
        self.to_pitch = r.raw();
        self.to_cutoff = r.raw();
        self.to_level = r.share();
        self.rules = r.rules();
        self.pressure_cutoff = r.raw();
        self.pressure_level = r.share();
        self.timbre_cutoff = r.raw();
        self.motion = Motion {
            rate: r.rate(),
            speed: r.share(),
            tempo: r.index() == 1,
            bpm: r.bpm(),
            winds: r.winds(),
            position: r.share(),
            cycle: Cycling {
                length: r.index(),
                formant: r.raw(),
                smooth: r.index() == 1,
                ..Cycling::default()
            },
            grains: Grains {
                size: r.frames(),
                density: r.raw(),
                scatter: r.share(),
                window: r.index(),
                direction: r.index(),
                spray: r.frames(),
                detune: r.raw(),
                spread: r.share(),
            },
            cuts: Cutting {
                every: r.index(),
                tail: r.index(),
                hold: r.share(),
                fade: r.frames(),
            },
            bins: Bending {
                size: r.index(),
                formant: r.raw(),
                follow: r.share(),
                attacks: r.index() == 1,
                partials: Partials::default(),
            },
        };
        self.depth = r.raw();
        let (a, d, s, l) = (r.raw(), r.raw(), r.share(), r.raw());
        self.bend = Adsr::ms(a, d, s, l, r.rate());
        self.amp.0.hold = r.frames().round();
        self.layers = r.index();
        self.place = r.share();
        self.draw = r.index() as u32;
        self.character = r.index();
        (self.motion.cycle.tone, self.motion.cycle.seam) = (r.index(), r.index());
        let key = self.key;
        self.motion.bins.partials = Partials {
            key,
            ..Partials::read(r)
        };
        self.groups = Groups::read(r);
    }
    /// The project's key from now on.
    pub fn tune(&mut self, key: Option<Key>) {
        self.key = key;
        self.motion.bins.partials.key = key;
    }
    pub fn key(&self) -> Option<Key> {
        self.key
    }
    /// A zone, or one of its slices.
    fn piece(&self, zone: usize, part: u16) -> Option<Piece<'_>> {
        let z = self.zones.get(zone)?;
        let part = match part {
            0 => None,
            n => self.parts.get(zone)?.get(n as usize - 1),
        };
        Some(Piece::new(z, part))
    }
    pub(super) fn slices(&self, zone: usize) -> &[Part] {
        self.parts.get(zone).map_or(&[], |p| p)
    }
    /// Where fragments begin.
    fn cuts(&self, zone: usize, part: u16) -> &[i64] {
        match part {
            0 => self.cuts.get(zone).map_or(&[], |c| c),
            _ => &[0],
        }
    }
    fn amp(&self, z: &Zone) -> Adsr {
        let shared = || self.groups.of(z.group).and_then(|g| g.amp);
        let own = z.own.map(|o| o.envelope(self.rate)).or_else(shared);
        own.unwrap_or(self.amp.0)
    }
    /// Whether zones play their slices in turn.
    pub fn counts(&self) -> bool {
        let turns = |z: &Zone| z.pick == Pick::Turn && !z.marks.is_empty();
        self.zones.iter().any(turns)
    }
    pub fn lower(&mut self, semitones: f32) {
        self.tune -= semitones;
    }
    /// Frames that a stretched zone lasts, or what is left once it may end.
    fn stretched(&self, z: &Zone, kit: &Kit, key: u8, lowest: f32) -> u64 {
        let low = lowest.min(0.) - self.to_pitch.abs() - self.rules.bend - self.depth.abs();
        let up = stretched::up(z, key as f32, self.tuning(z));
        let most = stretched::length(kit, (up, low), self.rate);
        most.map_or(u64::MAX, |n| n + self.rate.of(REACH) as u64)
    }
    fn speed(&self, z: &Zone, pitch: f32) -> f64 {
        let mut up = pitch - z.root as f32 + z.cents as f32 / 100. + self.tune;
        if let Some(g) = self.groups.of(z.group) {
            up += g.tune;
        }
        (up as f64 / 12.).xexp2() * pace(self.rate)
    }
    /// Frames a zone lasts at the lowest pitch it can be bent to.
    fn length(&self, (z, kit): (&Zone, Option<&Arc<Kit>>), key: u8, lowest: f32) -> u64 {
        let wait = z.own.map_or(0, |o| o.wait(self.rate));
        if let Some(kit) = kit {
            return match (self.stretched(z, kit, key, lowest), z.late) {
                // One pass of the loop, as the others do.
                (u64::MAX, true) => wait + self.travels(z),
                (n, _) => n.saturating_add(wait),
            };
        }
        if z.repeat.is_some() && !z.late {
            return u64::MAX;
        }
        if z.way != Way::Repitch {
            return match z.once || z.late {
                true => wait + self.travels(z),
                false => u64::MAX,
            };
        }
        let low =
            key as f32 + lowest.min(0.) - self.to_pitch.abs() - self.rules.bend - self.depth.abs();
        wait + ((z.end - z.start) as f64 / self.speed(z, low)).ceil() as u64 + self.rate.of(REACH) as u64
    }
    /// Frames until a playhead of its own has passed a zone, or has stood
    /// still for as long as anybody waits for it.
    fn travels(&self, z: &Zone) -> u64 {
        let all = (z.end - z.start) as f64;
        let slowest = self.motion.rate(z).abs().max(0.02 * pace(self.rate));
        let after = self.motion.grains.size as f64 + self.rate.of(bins::length(2)) as f64;
        (all / slowest).ceil() as u64 + after as u64
    }
    /// Zones and slices that a note plays.
    pub fn layers(
        &self,
        waves: &[Wave],
        (key, velocity): (u8, f32),
        lot: Lot,
        lowest: f32,
        late: bool,
        out: &mut [Layer; LAYERS],
    ) -> usize {
        let (turn, chance) = (lot.turn, lot.chance);
        let velocity = (velocity * 127.).round().clamp(1., 127.) as u8;
        let mine = || {
            let all = self.zones.iter().enumerate();
            all.filter(move |(_, z)| {
                z.late == late
                    && z.holds(key, velocity)
                    && (z.sample as usize) < waves.len()
                    && z.chance.is_none_or(|(a, b)| a <= chance && chance < b)
                    && (z.group == 0 || self.groups.follows || self.groups.weight(z.group) > 0.)
            })
        };
        let turns = mine().map(|(_, z)| z.turn as u32).max().unwrap_or(0);
        let now = if turns > 0 && !late {
            *turn = turn.wrapping_add(1);
            (turn.wrapping_sub(1) % turns + 1) as u8
        } else if turns > 0 {
            // With what the key played when it went down.
            (turn.wrapping_sub(1) % turns + 1) as u8
        } else {
            0
        };
        let mut n = 0;
        for (i, z) in mine().filter(|(_, z)| z.turn == 0 || z.turn == now) {
            if n == self.layers.min(LAYERS) {
                break;
            }
            let all = self.slices(i);
            let part = match z.pick {
                Pick::Whole => 0,
                Pick::Knob if !all.is_empty() => KNOB,
                _ => {
                    let times = lot.picks.get_mut(i);
                    let was = times.map_or(0, |n| {
                        *n = n.wrapping_add(1);
                        *n - 1
                    });
                    let draw = hash(lot.draw, self.draw);
                    z.choose(all.len(), (key, velocity), self.place, (was, draw))
                }
            };
            let most = match part {
                0 => self.length((z, self.kit(i, 0)), key, lowest),
                // Any of them, wherever the knob is by then.
                KNOB => self.furthest(i, key, lowest),
                n => (self.piece(i, n)).map_or(0, |p| self.lasts((&p, self.kit(i, n)), n, key, lowest)),
            };
            out[n] = Layer {
                index: i as u16,
                part,
                group: z.group,
                hushed: 1. - self.groups.weight(z.group),
                choke: z.choke,
                choked_by: if z.choked_by > 0 {
                    z.choked_by
                } else {
                    z.choke
                },
                // A loop would never end by itself.
                once: (z.once && z.repeat.is_none()) || late,
                most,
                ring: match &z.own {
                    Some(own) => own.envelope(self.rate).release as u64 + 1,
                    None => self.ring(z.group),
                },
                fixed: z.own.is_some(),
                heavy: if z.way == Way::Stretched { z.style().weight() } else { 0 },
            };
            n += 1;
        }
        n
    }
    /// Frames that a slice lasts for a key.
    fn lasts(&self, of: (&Zone, Option<&Arc<Kit>>), part: u16, key: u8, lowest: f32) -> u64 {
        let key = if of.0.stays(part) { of.0.root } else { key };
        self.length(of, key, lowest)
    }
    /// The same for the slice of a zone that lasts longest.
    fn furthest(&self, zone: usize, key: u8, lowest: f32) -> u64 {
        let all = 1..=self.slices(zone).len() as u16;
        let last = |n| Some(self.lasts((&*self.piece(zone, n)?, self.kit(zone, n)), n, key, lowest));
        all.filter_map(last).max().unwrap_or(0)
    }
    /// Frames a note rings after its key, in a group or in none.
    pub fn ring(&self, group: u8) -> u64 {
        let shared = self.groups.of(group).and_then(|g| g.amp);
        shared.unwrap_or(self.amp.0).release as u64 + 1
    }
    /// Whether some zones take turns.
    pub fn turns(&self) -> bool {
        self.zones.iter().any(|z| z.turn > 0)
    }
    /// Whether some zones wait for keys to come up.
    pub fn late(&self) -> bool {
        self.zones.iter().any(|z| z.late)
    }
    pub fn tail(&self, _: &[Wave]) -> u64 {
        let once = self.zones.iter().enumerate();
        let once = once.filter(|(_, z)| z.late || (z.once && z.repeat.is_none()));
        let long = |(i, z): (usize, &Zone)| {
            let whole = self.length((z, self.kit(i, 0)), z.low, 0.);
            whole.max(self.furthest(i, z.low, 0.))
        };
        let longest = once.map(long).max().unwrap_or(0);
        let own = self.zones.iter().filter_map(|z| z.own.as_ref());
        let own = own.map(|o| o.envelope(self.rate).release as u64 + 1).max();
        let shared = self.zones.iter().map(|z| self.ring(z.group)).max();
        let longest = longest.max(shared.unwrap_or(0)).max(self.ring(0));
        longest.max(own.unwrap_or(0))
    }
}

#[derive(Clone)]
pub struct Sound {
    zone: usize,
    /// Its slice, or zero for all of it.
    part: u16,
    /// Semitones from the key to what it plays.
    shift: f32,
    /// Share of the level that its group took when the note began.
    hushed: f32,
    tape: Tape,
    /// Another way to play than the plain one.
    path: Path,
    /// Pitch it should sound at, for ways that need it.
    pitch: f32,
    /// Frames until it starts.
    wait: u32,
    /// Level between zones that fade into each other.
    blend: f32,
    bend: Env,
    amp: Env,
    shaper: Env,
    lfo: Lfo,
    filter: Filter,
    velocity: f32,
    speed: f64,
    /// Speed, pitch and cutoff as they were looked at last, and how much faster
    /// the next frames are.
    base: (f64, f32, f32),
    rush: f64,
    gain: [f32; 2],
    /// Level and pan of the zone at both ends of this tick.
    side: [[f32; 2]; 2],
    frame: usize,
}
#[derive(Clone)]
enum Path {
    Tape,
    /// A place in the recording, backwards or with other loops.
    View(View, f64),
    Desk(Lease),
}
impl Path {
    /// Where it is stretched as clips are.
    fn clip(&mut self) -> Option<&mut Lease> {
        match self {
            Self::Desk(desk) if desk.is_clip() => Some(desk),
            _ => None,
        }
    }
}
impl Voice for Sound {
    type Set = Set;
    fn new(set: &Set, p: &Program, s: &Start) -> Self {
        let zone = s.layer as usize;
        let mut tape = Tape::default();
        let mut side = [1.; 2];
        let (mut path, mut blend, mut wait) = (Path::Tape, 1., 0);
        let (mut part, mut shift) = (0, 0.);
        if let Some(z) = set.zones.get(zone) {
            part = pieces::part_of(z, set.slices(zone).len(), set.place, s);
        }
        if let Some(z) = &set.piece(zone, part) {
            if z.stays(part) {
                shift = z.root as f32 - s.key as f32;
            }
            let late = set.start + set.start_velocity * (1. - s.velocity) * 0.25;
            let late = late.min(0.99);
            let room = z.repeat.map_or(z.end, |r| r.0) - z.start;
            tape.at = z.start as f64 + (room as f64 * late as f64).floor();
            side = z.side();
            let velocity = (s.velocity * 127.).round().clamp(1., 127.) as u8;
            blend = z.blend(s.key, velocity);
            side = side.map(|x| x * blend);
            side = set.groups.sides(z.group, 1. - s.hushed, side);
            wait = z.own.map_or(0, |o| o.wait(p.rate) as u32);
            let clip = set.clips.as_ref().zip(set.kit(zone, part));
            path = match &set.pool {
                _ if z.way == Way::Stretched => match clip {
                    Some((pool, kit)) => {
                        let mut desk = pool.lease();
                        let up = stretched::up(z, s.key as f32 + shift, set.tuning(z));
                        desk.begin_clip(kit, (up * 100., set.ratio(z)), late);
                        desk.look_clip(up, set.ratio(z), p.rate);
                        Path::Desk(desk)
                    }
                    // Nothing was made ready for it.
                    None => Path::Tape,
                },
                Some(pool) if z.way != Way::Repitch => {
                    let mut desk = pool.lease();
                    desk.begin(z, &set.motion, late, s.seed);
                    Path::Desk(desk)
                }
                _ if z.plain() => Path::Tape,
                _ => {
                    let v = View::of(z);
                    Path::View(v, (v.len() as f64 * late as f64).floor())
                }
            };
        }
        Self {
            zone,
            part,
            shift,
            hushed: s.hushed,
            tape,
            path,
            pitch: s.key as f32 + shift,
            wait,
            blend,
            bend: Env::default(),
            amp: Env::default(),
            shaper: Env::default(),
            lfo: Lfo::new(&set.slow, s.when(), hash(s.seed, 100)),
            filter: Filter::new(p.rate),
            velocity: s.velocity,
            speed: 1.,
            base: (1., 0., 0.),
            rush: 1.,
            gain: [0.; 2],
            side: [side; 2],
            frame: 0,
        }
    }
    fn release(&mut self, set: &Set, _: &Program) {
        self.amp.release();
        self.shaper.release();
        self.bend.release();
        if set.zones.get(self.zone).is_some_and(|z| z.leave) {
            match &mut self.path {
                Path::Tape => {}
                Path::View(v, at) => v.go_on(at.ceil() as i64),
                Path::Desk(desk) => desk.go_on(),
            }
        }
    }
    fn skip(&mut self, set: &Set, _: &Program, frames: u64) {
        let n = frames as f32;
        let z = set.piece(self.zone, self.part);
        let amp = z.as_ref().map_or(set.amp.0, |z| set.amp(z));
        let waits = (self.wait as u64).min(frames);
        self.wait -= waits as u32;
        self.amp.skip(&amp, (frames - waits) as f32);
        self.shaper.skip(&set.shaper.0, n);
        self.bend.skip(&set.bend, n);
        self.lfo.next(&set.slow, n);
        if let Some(z) = &z {
            let frames = frames - waits;
            match &mut self.path {
                Path::Tape => self.tape.advance(&z.reel(), frames as f64 * self.speed),
                Path::View(_, at) => *at += frames as f64 * self.speed,
                Path::Desk(desk) if desk.is_clip() => desk.skip_clip(frames),
                Path::Desk(desk) => desk.skip(z, &set.motion, self.pitch, frames),
            }
        }
    }
    fn look(&mut self, set: &Set, p: &Program, m: &Mods) {
        let Some(z) = &set.piece(self.zone, self.part) else {
            return;
        };
        let mut waste = [0f32; TICK];
        let lfo = self.lfo.next(&set.slow, TICK as f32);
        let env = self.shaper.level() * lerp(1., self.velocity, set.shaper.1);
        self.shaper.fill(&set.shaper.0, &mut waste);
        let mut pitch = m.pitch + lfo * set.to_pitch;
        if set.depth != 0. {
            pitch += self.bend.level() * set.depth;
            self.bend.fill(&set.bend, &mut waste);
        }
        self.speed = set.speed(z, pitch + self.shift);
        self.pitch = pitch + self.shift + set.tune;
        if let Some(g) = set.groups.of(z.group) {
            self.pitch += g.tune;
        }
        if let Some(desk) = self.path.clip() {
            let up = stretched::up(z, pitch + self.shift, set.tuning(z));
            desk.look_clip(up, set.ratio(z), p.rate);
        } else if let (Path::Desk(desk), 0) = (&mut self.path, self.wait) {
            if let Some(wave) = p.waves.get(z.sample as usize) {
                let cuts = set.cuts(self.zone, self.part);
                desk.look(wave, z, cuts, &set.motion, self.speed);
            }
        }
        let octaves = env * set.tone.envelope
            + lfo * set.to_cutoff
            + m.pressure * set.pressure_cutoff
            + m.timbre * set.timbre_cutoff
            + (pitch - 60.) / 12. * set.tone.track;
        let own = z.own.and_then(|o| o.cutoff).map_or(1., |c| c / 20_000.);
        let cutoff = (set.tone.cutoff * own * octaves.xexp2()).clamp(16., 20_000.);
        let tone = &set.tone;
        self.filter
            .tune(tone.mode, cutoff, tone.resonance, tone.drive);
        (self.base, self.rush) = ((self.speed, self.pitch, cutoff), 1.);
        let gain = set.level
            * lerp(1., self.velocity, set.amp.1)
            * (1. + m.pressure * set.pressure_level)
            * (1. - set.to_level * (0.5 - 0.5 * lfo));
        self.gain = [if self.frame == 0 { gain } else { self.gain[1] }, gain];
        let side = z.side().map(|x| x * self.blend);
        let side = set.groups.sides(z.group, 1. - self.hushed, side);
        self.side = [self.side[1], side];
        self.frame = 0;
    }
    fn rush(&mut self, set: &Set, p: &Program, out: &mut [[f32; 2]], rush: Rushes) {
        let z = set.piece(self.zone, self.part);
        let Some((z, wave)) = z.and_then(|z| {
            let wave = p.waves.get(z.sample as usize)?;
            Some((z, wave))
        }) else {
            return;
        };
        let waits = (self.wait as usize).min(out.len());
        self.wait -= waits as u32;
        let bends = rush.pitch.map(|all| &all[waits..]);
        runs(bends, out.len() - waits, |part, by| {
            if let Some(by) = by {
                self.rush = (by as f64 / 12.).xexp2();
                self.speed = self.base.0 * self.rush;
                self.pitch = self.base.1 + by;
            }
            let part = part.start + waits..part.end + waits;
            self.source(set, &z, wave, &mut out[part]);
        });
        let aim = (set.tone.mode, self.base.2, set.tone.resonance);
        self.filter.rush(aim, rush.cutoff, out);
        let mut env = [0f32; TICK];
        let amp = set.amp(&z);
        self.amp.fill(&amp, &mut env[waits..out.len()]);
        let [a, b] = self.gain;
        for (i, (y, e)) in out.iter_mut().zip(env).enumerate() {
            let gain = e * lerp(a, b, (self.frame + i) as f32 / TICK as f32);
            let t = (self.frame + i) as f32 / TICK as f32;
            let side = [0, 1].map(|c| lerp(self.side[0][c], self.side[1][c], t));
            *y = [y[0] * gain * side[0], y[1] * gain * side[1]];
        }
        self.frame += out.len();
    }
}
impl Sound {
    /// Add what is read of the sample.
    fn source(&mut self, set: &Set, z: &Zone, wave: &Wave, out: &mut [[f32; 2]]) {
        match &mut self.path {
            Path::Tape if set.character == character::CLEAN => {
                self.tape.play(wave, &z.reel(), self.speed, out)
            }
            Path::Tape => {
                let (reel, tone) = (z.reel(), set.character);
                character::play(&mut self.tape, tone, wave, &reel, self.speed, out)
            }
            Path::View(v, at) => {
                let tone = set.character;
                let lens = character::lens(tone, self.speed);
                for y in out {
                    let f = match character::steps(tone) {
                        true => {
                            let i = character::held(tone, at.floor() as i64);
                            character::coarse(tone, v.frame(wave, i))
                        }
                        false => lens.read(wave, v, *at),
                    };
                    *y = [y[0] + f[0], y[1] + f[1]];
                    *at += self.speed;
                }
            }
            Path::Desk(desk) => {
                let cuts = set.cuts(self.zone, self.part);
                let now = (self.pitch, self.speed, self.rush);
                desk.render(wave, z, cuts, &set.motion, now, out);
            }
        }
    }
}
impl Zone {
    /// Factors for the left and right channel.
    pub(in crate::audio) fn side(&self) -> [f32; 2] {
        let gain = 10f32.xpowf(self.gain / 20.);
        [
            gain * (1. - self.pan.max(0.)),
            gain * (1. + self.pan.min(0.)),
        ]
    }
    pub fn reel(&self) -> Reel {
        Reel {
            start: self.start,
            end: self.end,
            repeat: self.repeat,
            fade: self.fade,
        }
    }
}

#[cfg(test)]
#[path = "before_sampler.rs"]
mod before;
