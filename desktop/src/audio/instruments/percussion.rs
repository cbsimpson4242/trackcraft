// SPDX-License-Identifier: GPL-3.0-or-later
//! Drum voices, each a small model of what is struck: oscillators, noise,
//! ringing modes, envelopes and filters behind six knobs of its own. Pads of
//! the drum machine and the drum voice instrument both play them from here.
//!
//! A hit falls 60 dB over its decay. Every model starts from silence, so none
//! of them clicks unless one of its knobs asks for it.
use super::dsp::{
    hash, lerp, level, read, soften, step, tables, Aim, Decay, Filter, Held, Noise, SIZE, TICK,
};
use crate::session::rate::Rate;
use crate::audio::exact::Exact;
use crate::audio::modulation::rush::runs;
use std::array::from_fn;

pub mod flavours;
pub mod heavy;

/// Names in the order that projects count them. New ones go to the end.
pub const NAMES: &[&str] = &[
    "None",
    "Sweep kick",
    "Bridge kick",
    "FM kick",
    "Tone snare",
    "Bridge snare",
    "FM snare",
    "Rimshot",
    "Burst clap",
    "Closed hat",
    "Open hat",
    "Ride",
    "Crash",
    "Twin cowbell",
    "Claves",
    "Low tom",
    "Mid tom",
    "High tom",
    "Low conga",
    "High conga",
    "Shaker",
    "Tambourine",
    "Zap",
    "Alloy bell",
    "Air sweep",
    "Struck tube",
    "Wood block",
    "Two-band clap",
    "FM clap",
    "Ring rimshot",
    "FM rimshot",
    "Struck cowbell",
    "FM cowbell",
    "Bridge tom",
    "FM tom",
    "Rod closed hat",
    "Rod open hat",
    "FM closed hat",
    "FM open hat",
    "Split cymbal",
    "FM cymbal",
    "Fold kick",
];
/// The same without the first, for an instrument that is always one of them.
pub const ALONE: &[&str] = match FIRST_NAMES {
    [_, rest @ ..] => rest,
    [] => &[],
};
/// How many of them a project counts in the first of its two settings. The rest
/// have one of their own, so that a curve on the first reads as it always did.
pub const EARLY: usize = flavours::FIRST;
/// The second round, with nothing in front.
pub const LATER: &[&str] = &{
    let mut out = ["-"; heavy::FIRST - EARLY + 1];
    let mut i = 1;
    while i < out.len() {
        out[i] = NAMES[EARLY - 1 + i];
        i += 1;
    }
    out
};
/// The third round, for the same reason in a third setting.
pub const LATEST: &[&str] = &{
    let mut out = ["-"; NAMES.len() - heavy::FIRST + 1];
    let mut i = 1;
    while i < out.len() {
        out[i] = NAMES[heavy::FIRST - 1 + i];
        i += 1;
    }
    out
};
/// The names that the first setting knows.
pub const FIRST_NAMES: &[&str] = NAMES.split_at(EARLY).0;
/// The model that the three settings stand for together. The last one that is
/// in use counts.
pub fn chosen(early: usize, later: usize, latest: usize) -> usize {
    match (later, latest) {
        (0, 0) => early.min(EARLY - 1),
        (n, 0) => (EARLY - 1 + n).min(heavy::FIRST - 1),
        (_, n) => (heavy::FIRST - 1 + n).min(NAMES.len() - 1),
    }
}
/// The three settings of a model.
pub fn settings_of(model: usize) -> [f32; 3] {
    if model < EARLY {
        [model as f32, 0., 0.]
    } else if model < heavy::FIRST {
        [0., (model - EARLY) as f32 + 1., 0.]
    } else {
        [0., 0., (model - heavy::FIRST) as f32 + 1.]
    }
}
/// What a model is like before its knobs are turned.
#[derive(Clone, Copy)]
pub struct Model {
    /// Pitch it settles at, in hertz. Zero if it has none.
    pub root: f32,
    /// Milliseconds.
    pub decay: f32,
    /// Knobs, with where they usually stand in percent. `-` is not used.
    pub knobs: [(&'static str, f32); 6],
    /// Brings every model to about the same peak.
    level: f32,
}
const OFF: (&str, f32) = ("-", 0.);
const fn model(root: f32, decay: f32, level: f32, knobs: [(&'static str, f32); 6]) -> Model {
    Model {
        root,
        decay,
        knobs,
        level,
    }
}
#[rustfmt::skip]
const OLD: [Model; EARLY] = [
    model(0., 400., 0., [OFF; 6]),
    model(50., 420., 1.34, [("Sweep", 55.), ("Sweep time", 35.), ("Click", 30.), ("Drive", 15.), ("Hold", 10.), ("Harmonics", 10.)]),
    model(49., 600., 1.27, [("Attack", 45.), ("Tone", 50.), ("Bend", 35.), ("Drive", 10.), ("Overtone", 10.), OFF]),
    model(52., 380., 1.25, [("Sweep", 45.), ("Index", 35.), ("Ratio", 30.), ("Drive", 10.), ("Index time", 25.), ("Click", 20.)]),
    model(185., 240., 1.23, [(crate::lang::twice::DRUM_SNAP, 55.), ("Snap tone", 50.), ("Snap length", 60.), ("Drive", 10.), ("Interval", 45.), ("Bend", 25.)]),
    model(172., 260., 1.22, [(crate::lang::twice::DRUM_SNAP, 55.), ("Snap tone", 50.), ("Snap length", 60.), ("Drive", 10.), ("Upper mode", 40.), ("Strike", 40.)]),
    model(200., 280., 1.34, [("Index", 50.), ("Ratio", 35.), ("Noise", 50.), ("Drive", 15.), ("Index time", 30.), ("Tone", 60.)]),
    model(470., 70., 1.76, [("Click", 50.), ("Interval", 50.), ("Body", 50.), ("Drive", 35.), ("Tone", 50.), OFF]),
    model(0., 260., 1.30, [("Hands", 35.), ("Spacing", 40.), ("Room", 50.), ("Drive", 10.), ("Tone", 50.), ("Width", 40.)]),
    model(420., 70., 1.73, [("Metal", 65.), ("Tone", 55.), ("Density", 50.), ("Width", 25.), ("Strike", 40.), ("Drive", 0.)]),
    model(420., 650., 1.22, [("Metal", 65.), ("Tone", 50.), ("Density", 50.), ("Width", 35.), ("Strike", 35.), ("Drive", 0.)]),
    model(320., 1_800., 0.82, [("Bell", 45.), ("Tone", 45.), ("Shimmer", 35.), ("Width", 40.), ("Strike", 45.), ("Density", 50.)]),
    model(290., 2_200., 0.84, [("Metal", 40.), ("Tone", 40.), ("Wash", 25.), ("Width", 60.), ("Strike", 40.), ("Density", 60.)]),
    model(555., 320., 1.36, [("Interval", 50.), ("Tone", 50.), ("Strike", 45.), ("Drive", 15.), ("Ring", 40.), OFF]),
    model(2_480., 60., 1.10, [("Click", 35.), ("Overtone", 25.), ("Tone", 80.), ("Drive", 5.), OFF, OFF]),
    model(80., 480., 1.22, [("Bend", 35.), ("Bend time", 40.), ("Skin", 35.), ("Drive", 10.), ("Overtone", 30.), ("Tone", 60.)]),
    model(120., 400., 1.22, [("Bend", 35.), ("Bend time", 40.), ("Skin", 35.), ("Drive", 10.), ("Overtone", 30.), ("Tone", 60.)]),
    model(165., 330., 1.22, [("Bend", 35.), ("Bend time", 40.), ("Skin", 35.), ("Drive", 10.), ("Overtone", 30.), ("Tone", 60.)]),
    model(195., 300., 1.10, [("Slap", 20.), ("Overtone", 40.), ("Skin", 30.), ("Drive", 5.), ("Bend", 20.), ("Tone", 60.)]),
    model(290., 240., 1.11, [("Slap", 20.), ("Overtone", 40.), ("Skin", 30.), ("Drive", 5.), ("Bend", 20.), ("Tone", 65.)]),
    model(0., 90., 0.56, [("Grain", 40.), ("Tone", 55.), ("Swing", 35.), ("Drive", 0.), ("Width", 30.), ("Back stroke", 25.)]),
    model(4_700., 280., 0.70, [("Jingle", 65.), ("Tone", 50.), ("Shake", 35.), ("Width", 40.), ("Skin", 25.), OFF]),
    model(90., 260., 1.25, [("Range", 65.), ("Fall time", 40.), ("Feedback", 25.), ("Drive", 10.), ("Pulse", 20.), ("Noise", 10.)]),
    model(440., 1_400., 0.57, [("Index", 45.), ("Ratio", 40.), ("Strike", 25.), ("Width", 30.), ("Index time", 50.), ("Beating", 25.)]),
    model(0., 700., 1.48, [("Range", 60.), ("Sweep time", 50.), ("Resonance", 45.), ("Width", 40.), ("Upwards", 0.), ("Rise", 10.)]),
    model(220., 900., 0.60, [("Material", 40.), ("Brightness", 50.), ("Damping", 45.), ("Drive", 0.), ("Strike", 40.), ("Width", 20.)]),
    model(820., 110., 1.07, [("Interval", 45.), ("Strike", 40.), ("Hollow", 50.), ("Drive", 5.), ("Tone", 65.), OFF]),
];
const COUNT: usize = heavy::FIRST + heavy::NEW.len();
pub const MODELS: [Model; COUNT] = {
    let mut out = [const { model(0., 0., 0., [OFF; 6]) }; COUNT];
    let mut i = 0;
    while i < out.len() {
        out[i] = if i < EARLY {
            OLD[i]
        } else if i < heavy::FIRST {
            flavours::NEW[i - EARLY]
        } else {
            heavy::NEW[i - heavy::FIRST]
        };
        i += 1;
    }
    out
};
const _: () = assert!(NAMES.len() == MODELS.len());
/// Names of the knobs of a model.
pub const fn knobs(model: usize) -> [&'static str; 6] {
    let k = &MODELS[model].knobs;
    [k[0].0, k[1].0, k[2].0, k[3].0, k[4].0, k[5].0]
}

/// How it is struck, and with which knobs.
#[derive(Clone, Copy, Debug, Default)]
pub struct Strike {
    pub model: usize,
    /// Milliseconds.
    pub decay: f32,
    pub knobs: [f32; 6],
}
impl Strike {
    /// Frames until it has fallen by 72 dB.
    pub fn length(&self, rate: Rate) -> u64 {
        let more = match self.model {
            0 => return 0,
            // Up to its last hand, its hold, its second stroke or its rise.
            8 => 0.125,
            1 => 0.13,
            20 => 0.21,
            24 => 0.45,
            n => flavours::more(n),
        };
        ((self.decay.max(5.) / 1000. * 1.2 + more) * rate.f32()) as u64
    }
}

/// A mode that rings: a point that turns, and falls towards the middle.
#[derive(Clone, Copy, Debug)]
struct Mode {
    rate: Rate,
    now: [f32; 2],
    by: [f32; 2],
    /// Where the last look has put it: its pitch in hertz, and what is left of
    /// it after a frame.
    aim: [f32; 2],
}
impl Mode {
    fn new(rate: Rate) -> Self {
        Self {
            rate,
            now: [0.; 2],
            by: [0.; 2],
            aim: [0.; 2],
        }
    }
    /// `frames` is the time over which it falls by 60 dB.
    fn tune(&mut self, hertz: f32, frames: f32) {
        self.aim = [hertz, (-6.907_755 / frames.max(1.)).xexp()];
        self.turn(1.);
    }
    /// Ring at so many times its pitch.
    fn turn(&mut self, factor: f32) {
        let [hertz, fall] = self.aim;
        let (s, c) = (std::f32::consts::TAU * (hertz * factor / self.rate.f32()).min(0.47)).xsin_cos();
        self.by = [c * fall, s * fall];
    }
    /// Push it with `x`, and move on by a frame.
    #[inline(always)]
    fn next(&mut self, x: f32) -> f32 {
        let ([a, b], [c, s]) = (self.now, self.by);
        self.now = [a * c - b * s + x, a * s + b * c];
        self.now[1]
    }
    /// Numbers too small to hear are slow to work with.
    fn rest(&mut self) {
        for x in self.now.iter_mut().filter(|x| x.abs() < 1e-18) {
            *x = 0.;
        }
    }
}
/// Partials of struck metal, as ratios.
const METAL: [f32; 6] = [1., 1.283, 1.589, 1.941, 2.377, 2.719];
/// Partials of a bar that is free at both ends, and of a string.
const BAR: [f32; 5] = [1., 2.756, 5.404, 8.933, 13.34];
/// Frames over which everything rises from silence.
const SOFT: usize = 20;
/// Frames of the push that sets modes ringing, for a mode of `hertz`. Longer
/// ones would only move it slowly and leave it at rest.
fn push_of(hertz: f32, rate: Rate) -> u64 {
    let ends = [6, 40].map(|n| rate.of(n) as f32);
    (rate.f32() / hertz.max(20.) * 0.12).clamp(ends[0], ends[1]) as u64
}

/// A filter that remembers where the last look has put it.
#[derive(Clone)]
struct Tone {
    filter: Filter,
    aim: Aim,
}
impl Tone {
    fn new(rate: Rate) -> Self {
        Self {
            filter: Filter::new(rate),
            aim: Aim::default(),
        }
    }
    fn tune(&mut self, mode: usize, cutoff: f32, resonance: f32) {
        self.aim = (mode, cutoff, resonance);
        self.filter.tune(mode, cutoff, resonance, 0.);
    }
    fn hurry(&mut self, octaves: f32) {
        self.filter.hurry(self.aim, octaves);
    }
    fn run(&mut self, out: &mut [[f32; 2]]) {
        self.filter.run(out);
    }
}
/// Which of its two filters go up and down with the pitch of a model.
fn pitched(model: usize) -> [bool; 2] {
    match model {
        8 | 13 | 24 => [true, false],
        6 | 18 | 19 => [false, true],
        20 | flavours::TWO_BAND_CLAP => [true, true],
        flavours::BRIDGE_TOM => [false, true],
        flavours::RING_RIM => [true, false],
        _ => [false; 2],
    }
}

#[derive(Clone)]
pub struct Hit {
    rate: Rate,
    model: usize,
    at: u64,
    phase: [u32; 6],
    noise: Noise,
    /// Noise that bends a sine.
    held: Held,
    /// What falls, with a meaning of its own for each model.
    fall: [Decay; 4],
    modes: [Mode; 5],
    filter: [Tone; 2],
    /// Pitch against the usual one, and the same as it was looked at last.
    ratio: f32,
    base: f32,
    /// Partials of struck metal, as they were looked at last.
    metal: [f32; 6],
    /// The last output, for feedback.
    last: f32,
    push: u64,
}

/// From one to the other, even to the ear.
fn between(low: f32, high: f32, t: f32) -> f32 {
    low * (high / low).xpowf(t)
}
fn drive(x: f32, d: f32) -> f32 {
    if d > 0. {
        soften(x * (1. + d * 8.)) / (1. + d * 8.).sqrt()
    } else {
        x
    }
}
/// A pulse without its harmonics above hearing.
#[inline(always)]
fn pulse(table: &[f32; SIZE + 1], phase: u32) -> f32 {
    read(table, phase) - read(table, phase.wrapping_add(1 << 31))
}
/// A push of one in all over `wide` frames, which rises and falls without a
/// corner.
fn pushed(t: u64, wide: u64) -> f32 {
    if t >= wide {
        return 0.;
    }
    let x = read(&tables().sine, (((t + 1) << 31) / (wide + 1)) as u32);
    x * x * 2. / (wide + 1) as f32
}
/// Noise of which only the loudest is heard, as single hits.
struct Beads {
    over: f32,
    /// The same for as many hits in a second as at the rate of files, and how
    /// much louder each of them is, as it is over sooner.
    rare: f32,
    level: f32,
}
impl Beads {
    fn new(over: f32, rate: Rate) -> Self {
        let part = 1. - over;
        let rarer = rate.step(part).min(1.);
        let times = rate.times() as f32;
        Self {
            over,
            rare: 1. - rarer,
            level: (times * part / rarer).sqrt(),
        }
    }
    #[inline(always)]
    fn of(&self, x: f32) -> f32 {
        if self.level == 1. {
            return if x.abs() > self.over { x } else { 0. };
        }
        if x.abs() <= self.rare {
            return 0.;
        }
        let into = (x.abs() - self.rare) / (1. - self.rare);
        lerp(self.over, 1., into).copysign(x) * self.level
    }
}
/// Turns as a phase, from any number.
#[inline(always)]
fn turns(x: f32) -> u32 {
    ((x * 65536.) as i32 as u32) << 16
}
/// Whether a model is made of struck metal.
fn metal(model: usize) -> bool {
    (9..=12).contains(&model) || model == flavours::SPLIT_CYMBAL
}
impl Hit {
    pub fn new(s: &Strike, seed: u32, rate: Rate) -> Self {
        let k = s.knobs;
        let long = rate.ms(s.decay.max(5.));
        let part = |t: f32| long * lerp(0.15, 1., t);
        let fall = match s.model {
            1 => [long, rate.ms(5.), rate.ms(between(8., 250., k[1])), 1.],
            2 => [long, rate.ms(45.), 1., 1.],
            3 => [
                long,
                rate.ms(60.),
                rate.ms(between(8., 400., k[4])),
                rate.ms(5.),
            ],
            4 => [long * 0.8, part(k[2]), rate.ms(35.), 1.],
            5 => [long, part(k[2]), rate.ms(3.), 1.],
            6 => [long, long * 0.8, rate.ms(between(10., 500., k[4])), 1.],
            7 => [rate.ms(4.), long, 1., 1.],
            8 => [long, 1., 1., 1.],
            9..=12 => [long, rate.ms(8.), long * 0.7, long * 0.85],
            13 => [long, rate.ms(25.), 1., 1.],
            14 => [rate.ms(3.), long, 1., 1.],
            15..=17 => [
                long,
                rate.ms(25.),
                rate.ms(between(15., 300., k[1])),
                long * 0.45,
            ],
            18 | 19 => [rate.ms(30.), rate.ms(18.), rate.ms(50.), 1.],
            20 => [long, rate.ms(4.), 1., 1.],
            21 => [rate.ms(between(15., 300., k[2])), rate.ms(20.), 1., 1.],
            22 => [long, rate.ms(between(20., 900., k[1])), long * 0.6, 1.],
            23 => [
                long,
                long * 0.6,
                rate.ms(between(30., 2_500., k[4])),
                rate.ms(5.),
            ],
            24 => [long, rate.ms(between(40., 2_000., k[1])), 1., 1.],
            25 => [rate.ms(6.), 1., 1., 1.],
            26 => [rate.ms(5.), 1., 1., 1.],
            heavy::FIRST.. => heavy::falls(s, long, rate),
            _ => flavours::falls(s, long, rate),
        };
        Self {
            rate,
            model: s.model,
            at: 0,
            // Struck metal never starts in step.
            phase: from_fn(|i| match metal(s.model) || flavours::loose(s.model) {
                true => hash(seed, i as u32 + 1),
                false => 0,
            }),
            noise: Noise::at(seed, rate),
            held: Held::new(rate),
            fall: fall.map(Decay::new),
            modes: [Mode::new(rate); 5],
            filter: from_fn(|_| Tone::new(rate)),
            ratio: 1.,
            base: 1.,
            metal: METAL,
            last: 0.,
            push: rate.of(40) as u64,
        }
    }
    /// Something in it is so small that it takes long to work with.
    #[cfg(test)]
    pub fn tiny(&self) -> bool {
        let modes = self.modes.iter().flat_map(|m| m.now);
        let fall = self.fall.iter().map(Decay::level);
        modes.chain(fall).any(|x| x.is_subnormal())
    }
    /// Pitch in semitones from the usual one, and how much brighter it is in
    /// octaves. Once every tick.
    pub fn look(&mut self, s: &Strike, pitch: f32, bright: f32) {
        let (k, rate) = (s.knobs, self.rate);
        self.ratio = (pitch / 12.).xexp2();
        self.base = self.ratio;
        let (hz, lift) = (MODELS[self.model].root * self.ratio, bright.xexp2());
        if self.at == 0 {
            self.push = push_of(if self.model == 11 { hz * 5. } else { hz }, rate);
        }
        let long = rate.ms(s.decay.max(5.));
        let up = |low: f32, high: f32, t: f32| (between(low, high, t) * lift).clamp(20., 19_000.);
        // Seconds into the hit, for what bends as it rings.
        let t = self.at as f32 / rate.f32();
        let [one, two] = &mut self.filter;
        let m = &mut self.modes;
        m.iter_mut().for_each(Mode::rest);
        self.fall.iter_mut().for_each(Decay::rest);
        if metal(self.model) {
            // How far its partials lie apart.
            let dense = lerp(0.6, 1.5, if self.model < 11 { k[2] } else { k[5] });
            self.metal = METAL.map(|m| m.xpowf(dense));
        }
        match self.model {
            1 | 3 => one.tune(0, up(1_200., 7_000., 0.5), 0.),
            2 => {
                let bend = 1. + k[2] * 1.4 * (-t / 0.006).xexp();
                m[0].tune(hz * bend, long);
                m[1].tune(hz * 2.9 * bend, long * 0.25);
                one.tune(0, up(150., 12_000., k[1]), 0.);
            }
            4 => one.tune(3, up(600., 8_000., k[1]), 0.1),
            5 => {
                m[0].tune(hz, long);
                m[1].tune(hz * 1.87, long * 0.6);
                one.tune(3, up(600., 8_000., k[1]), 0.1);
            }
            6 => {
                one.tune(0, up(900., 16_000., k[5]), 0.);
                two.tune(3, 120. * self.ratio, 0.);
            }
            7 => {
                m[0].tune(hz, long);
                m[1].tune(hz * lerp(2.2, 4.4, k[1]), long * 0.7);
                m[2].tune(hz * 5.9, long * 0.35);
                one.tune(3, up(120., 1_800., k[4]), 0.1);
            }
            8 => {
                let centre = up(600., 2_800., k[4]) * self.ratio;
                one.tune(2, centre.min(12_000.), 0.35);
                two.tune(3, 300., 0.);
            }
            9 | 10 => one.tune(3, up(2_500., 12_000., k[1]), 0.15),
            11 => {
                one.tune(3, up(1_800., 9_000., k[1]), 0.1);
                for (m, r) in m.iter_mut().zip([2.93, 4.61, 7.07]) {
                    m.tune(hz * r, long * 0.8);
                }
            }
            12 => one.tune(3, up(900., 7_000., k[1]), 0.05),
            13 => one.tune(
                2,
                up(500., 5_000., k[1]) * self.ratio.min(3.),
                lerp(0.1, 0.6, k[4]),
            ),
            14 => {
                m[0].tune(hz, long);
                m[1].tune(hz * 1.51, long * 0.6);
                one.tune(0, up(1_500., 19_000., k[2]), 0.);
            }
            15..=17 => one.tune(0, up(400., 12_000., k[5]), 0.),
            18 | 19 => {
                let bend = 1. + k[4] * 0.5 * (-t / 0.015).xexp();
                let short = lerp(1., 0.5, k[0]);
                m[0].tune(hz * bend, long * short);
                m[1].tune(hz * 1.53 * bend, long * 0.5);
                m[2].tune(hz * 2.18 * bend, long * 0.35);
                m[3].tune(hz * 3.41, long * 0.25);
                one.tune(0, up(500., 14_000., k[5]), 0.);
                two.tune(2, 1_900. * self.ratio.min(4.), 0.3);
            }
            20 => {
                let centre = up(2_500., 11_000., k[1]) * self.ratio;
                one.tune(2, centre.min(18_000.), 0.2);
                two.tune(3, centre.min(18_000.) * 0.5, 0.);
            }
            21 => {
                for (i, r) in [1., 1.171, 1.433, 1.724, 2.051].into_iter().enumerate() {
                    m[i].tune(hz * r, long * (1. - 0.1 * i as f32));
                }
                // Below the jingles, or there would be nothing left.
                let floor = up(1_500., 9_000., k[1]).min(hz.max(400.) * 1.1);
                one.tune(3, floor, 0.1);
                two.tune(0, 700., 0.);
            }
            22 => one.tune(0, 16_000., 0.),
            23 => one.tune(0, up(3_000., 19_000., 0.8), 0.),
            24 => {
                let way = if k[4] >= 0.5 { -1. } else { 1. };
                let span = k[0] * 5.;
                let start = if way < 0. { 0. } else { span };
                let end = span - start;
                // The filter moves as far as the envelope has fallen.
                let left =
                    (-6.907_755 * self.at as f32 / rate.ms(between(40., 2_000., k[1]))).xexp();
                let octaves = lerp(end, start, left);
                let centre = 260. * self.ratio * octaves.xexp2() * lift;
                one.tune(2, centre.clamp(40., 18_000.), lerp(0.1, 0.85, k[2]));
            }
            25 => {
                for (i, mode) in m.iter_mut().enumerate() {
                    let r = lerp(i as f32 + 1., BAR[i], k[0]);
                    let damp = 1. / (1. + k[2] * 1.5 * i as f32);
                    mode.tune(hz * r, long * damp);
                }
            }
            26 => {
                m[0].tune(hz, long);
                m[1].tune(hz * lerp(1.25, 1.75, k[0]), long * 0.8);
                m[2].tune(hz * 2.6, long * 0.3);
                one.tune(0, up(800., 16_000., k[4]), 0.);
            }
            heavy::FIRST.. => self.look_heavy(lift),
            flavours::FIRST.. => self.look_new(s, hz, long, lift),
            _ => {}
        }
    }
    /// Write frames that are so many semitones away each.
    pub fn rush(&mut self, s: &Strike, pitch: Option<&[f32]>, out: &mut [[f32; 2]]) {
        runs(pitch, out.len(), |part, by| {
            if let Some(by) = by {
                self.hurry(by);
            }
            self.render(s, &mut out[part]);
        });
    }
    /// Take the next frames so many semitones away from where the last look has
    /// put it.
    fn hurry(&mut self, pitch: f32) {
        let factor = (pitch / 12.).xexp2();
        let ratio = self.base * factor;
        if ratio == self.ratio {
            return;
        }
        self.ratio = ratio;
        // Those that this model has no use for were never put anywhere.
        let modes = self.modes.iter_mut().filter(|m| m.aim[1] > 0.);
        modes.for_each(|m| m.turn(factor));
        for (tone, own) in self.filter.iter_mut().zip(pitched(self.model)) {
            if own {
                tone.hurry(pitch / 12.);
            }
        }
    }
    /// Add the bank of struck metal to both sides.
    fn bank(&mut self, wide: f32, out: &mut [[f32; 2]]) {
        let t = tables();
        let hz = MODELS[self.model].root * self.ratio;
        let rate = self.rate.f32();
        let shares = self.metal.map(|m| hz * m / rate);
        let steps = shares.map(step);
        let saws = shares.map(|x| t.saw.at(level(x)));
        for y in out.iter_mut() {
            for i in 0..6 {
                let z = pulse(saws[i], self.phase[i]);
                self.phase[i] = self.phase[i].wrapping_add(steps[i]);
                // Partials lean to both sides in turn.
                let side = if i % 2 == 0 { wide } else { -wide } * 0.6;
                y[0] += z * (1. - side) * 0.3;
                y[1] += z * (1. + side) * 0.3;
            }
        }
    }
    /// Write up to a tick of frames over what is in `out`.
    pub fn render(&mut self, s: &Strike, out: &mut [[f32; 2]]) {
        let (k, rate) = (s.knobs, self.rate);
        let sine = &tables().sine;
        let hz = MODELS[self.model].root * self.ratio;
        let share = hz / rate.f32();
        let at = self.at;
        let wide = self.push;
        let push = |i: usize| pushed(at + i as u64, wide);
        out.fill([0.; 2]);
        let mut side = [[0f32; 2]; TICK];
        let side = &mut side[..out.len()];
        match self.model {
            1 => {
                let amount = (k[0] * 5.5).xexp2() - 1.;
                let hold = rate.ms(k[4] * 120.) as u64;
                let shape = 1. + k[5] * 5.;
                for y in side.iter_mut() {
                    *y = [self.noise.white() * self.fall[1].next(); 2];
                }
                self.filter[0].run(side);
                for (i, (y, hit)) in out.iter_mut().zip(side).enumerate() {
                    let level = match at + i as u64 >= hold {
                        true => self.fall[0].next(),
                        false => 1.,
                    };
                    let x = read(sine, self.phase[0]);
                    let x = lerp(x, soften(x * shape) / soften(shape), (k[5] * 4.).min(1.));
                    let bend = 1. + amount * self.fall[2].next();
                    self.phase[0] = self.phase[0].wrapping_add(step(share * bend));
                    *y = [drive(x * level + hit[0] * k[2] * 1.6, k[3]); 2];
                }
            }
            2 => {
                for (i, y) in out.iter_mut().enumerate() {
                    let p = push(i);
                    let body = self.modes[0].next(p);
                    let over = self.modes[1].next(p) * k[4] * 0.8;
                    let knock = p * wide as f32 * 0.35 * k[0];
                    let grit = self.noise.white() * self.fall[1].next() * k[0] * 0.06;
                    *y = [body + over + knock + grit; 2];
                }
                self.filter[0].run(out);
                out.iter_mut().for_each(|y| *y = y.map(|x| drive(x, k[3])));
            }
            3 => {
                let amount = (k[0] * 5.5).xexp2() - 1.;
                let ratio = between(0.5, 8., k[2]);
                for y in side.iter_mut() {
                    *y = [self.noise.white() * self.fall[3].next(); 2];
                }
                self.filter[0].run(side);
                for (y, hit) in out.iter_mut().zip(side) {
                    let bend = 1. + amount * self.fall[1].next();
                    let index = k[1] * k[1] * 1.6 * self.fall[2].next();
                    let by = read(sine, self.phase[1]) * index;
                    let x = read(sine, self.phase[0].wrapping_add(turns(by)));
                    let add = share * bend;
                    self.phase[0] = self.phase[0].wrapping_add(step(add));
                    self.phase[1] = self.phase[1].wrapping_add(step(add * ratio));
                    let x = x * self.fall[0].next() + hit[0] * k[5] * 1.4;
                    *y = [drive(x, k[3]); 2];
                }
            }
            4 => {
                let ratio = lerp(1.2, 2.4, k[4]);
                for y in side.iter_mut() {
                    *y = [self.noise.white() * self.fall[1].next(); 2];
                }
                self.filter[0].run(side);
                for (y, snap) in out.iter_mut().zip(side) {
                    let bend = 1. + k[5] * 1.6 * self.fall[2].next();
                    let a = read(sine, self.phase[0]);
                    let b = read(sine, self.phase[1]);
                    self.phase[0] = self.phase[0].wrapping_add(step(share * bend));
                    self.phase[1] = self.phase[1].wrapping_add(step(share * ratio * bend));
                    let body = (a + 0.55 * b) * self.fall[0].next() * (1. - 0.75 * k[0]);
                    *y = [drive(body * 0.75 + snap[0] * k[0] * 1.2, k[3]); 2];
                }
            }
            5 => {
                for y in side.iter_mut() {
                    *y = [self.noise.white() * self.fall[1].next(); 2];
                }
                self.filter[0].run(side);
                for (i, (y, snap)) in out.iter_mut().zip(side).enumerate() {
                    let p = push(i);
                    let low = self.modes[0].next(p) * (1. - 0.6 * k[4]);
                    let high = self.modes[1].next(p) * k[4] * 1.3;
                    let knock = p * wide as f32 * 0.3 * k[5];
                    let body = (low + high + knock) * (1. - 0.75 * k[0]);
                    *y = [drive(body * 0.95 + snap[0] * k[0] * 1.2, k[3]); 2];
                }
            }
            6 => {
                let ratio = between(0.7, 7., k[1]);
                for y in out.iter_mut() {
                    let drawn = self.noise.draw();
                    let hiss = drawn * self.noise.level();
                    let held = self.held.next(drawn);
                    let index = k[0] * k[0] * 2.2 * self.fall[2].next();
                    let by = (read(sine, self.phase[1]) + held * k[2] * 0.7) * index;
                    let x = read(sine, self.phase[0].wrapping_add(turns(by)));
                    self.phase[0] = self.phase[0].wrapping_add(step(share));
                    self.phase[1] = self.phase[1].wrapping_add(step(share * ratio));
                    let x = x * self.fall[0].next() * (1. - 0.5 * k[2]);
                    *y = [x + hiss * k[2] * 0.7 * self.fall[1].next(); 2];
                }
                self.filter[0].run(out);
                self.filter[1].run(out);
                out.iter_mut().for_each(|y| *y = y.map(|x| drive(x, k[3])));
            }
            7 => {
                for (i, y) in out.iter_mut().enumerate() {
                    let p = push(i);
                    let low = self.modes[0].next(p) * k[2] * 1.4;
                    let high = self.modes[1].next(p) * (1. - 0.4 * k[2]) * 1.3;
                    let top = self.modes[2].next(p) * k[0];
                    let click = self.noise.white() * self.fall[0].next() * k[0] * 0.8;
                    *y = [low + high + top + click; 2];
                }
                self.filter[0].run(out);
                out.iter_mut().for_each(|y| *y = y.map(|x| drive(x, k[3])));
            }
            8 => {
                let hands = 2. + (k[0] * 4.).round();
                let gap = rate.ms(lerp(4., 20., k[1]));
                let open = rate.of(12) as f32;
                for (i, y) in out.iter_mut().enumerate() {
                    let t = (at + i as u64) as f32;
                    let hand = (t / gap).floor().min(hands - 1.);
                    let since = t - hand * gap;
                    let rise = (since / open).min(1.);
                    let burst = rise * (-since / rate.ms(2.4)).xexp();
                    let tail = match hand >= hands - 1. {
                        true => self.fall[0].next() * lerp(0.15, 1., k[2]),
                        false => 0.,
                    };
                    let (l, r) = (self.noise.white(), self.noise.white());
                    let level = burst + tail;
                    *y = [l * level, lerp(l, r, k[5]) * level];
                }
                self.filter[0].run(out);
                self.filter[1].run(out);
                out.iter_mut()
                    .for_each(|y| *y = y.map(|x| drive(x * 1.8, k[3])));
            }
            9 | 10 => {
                self.bank(k[3], out);
                for y in out.iter_mut() {
                    let hiss = self.noise.white();
                    let (fall, tick) = (self.fall[0].next(), self.fall[1].next() * k[4]);
                    *y = y.map(|m| lerp(hiss * 0.8, m, k[0]) * fall + hiss * tick * 0.7);
                }
                self.filter[0].run(out);
                out.iter_mut().for_each(|y| *y = y.map(|x| drive(x, k[5])));
            }
            11 => {
                self.bank(k[3], out);
                for y in out.iter_mut() {
                    let hiss = self.noise.white();
                    let (wash, long) = (self.fall[2].next(), self.fall[3].next());
                    let tick = self.fall[1].next() * k[4];
                    *y = y.map(|m| m * wash * 0.7 + hiss * (long * k[2] * 0.4 + tick * 0.6));
                }
                self.filter[0].run(out);
                for (i, y) in out.iter_mut().enumerate() {
                    let p = push(i);
                    let [a, b, c] = from_fn(|i| self.modes[i].next(p));
                    let bell = (a + 0.7 * b + 0.4 * c) * k[0] * 0.8;
                    *y = [y[0] + bell, y[1] + bell];
                }
            }
            12 => {
                self.bank(k[3], out);
                let rise = rate.ms(between(0.5, 90., k[2]));
                for (i, y) in out.iter_mut().enumerate() {
                    let (a, b) = (self.noise.white(), self.noise.white());
                    let hiss = [a, lerp(a, b, k[3])];
                    let up = 1. - (-(((at + i as u64) as f32) / rise)).xexp();
                    let (long, short) = (self.fall[0].next() * up, self.fall[2].next());
                    let tick = self.fall[1].next() * k[4];
                    for (y, h) in y.iter_mut().zip(hiss) {
                        *y = *y * k[0] * short * 1.1 + h * (long * 0.6 + tick * 0.6);
                    }
                }
                self.filter[0].run(out);
            }
            13 => {
                let t = tables();
                let shares = [share, share * lerp(1.32, 1.68, k[0])];
                let steps = shares.map(step);
                let saws = shares.map(|x| t.saw.at(level(x)));
                for y in out.iter_mut() {
                    let mut z = 0.;
                    for i in 0..2 {
                        z += pulse(saws[i], self.phase[i]) * 0.6;
                        self.phase[i] = self.phase[i].wrapping_add(steps[i]);
                    }
                    let long = self.fall[0].next() * lerp(1., 0.4, k[2]);
                    *y = [z * (long + self.fall[1].next() * k[2]); 2];
                }
                self.filter[0].run(out);
                out.iter_mut()
                    .for_each(|y| *y = y.map(|x| drive(x * 1.3, k[3])));
            }
            14 | 26 => {
                for (i, y) in out.iter_mut().enumerate() {
                    let p = push(i);
                    let click = self.noise.white() * self.fall[0].next();
                    let [a, b, c] = from_fn(|i| self.modes[i].next(p));
                    let x = match self.model {
                        14 => a + b * k[1] * 0.8 + click * k[0] * 0.4,
                        _ => a * (1.1 - 0.5 * k[2]) + b * k[2] + c * 0.4 + click * k[1] * 0.4,
                    };
                    *y = [x * 1.4; 2];
                }
                self.filter[0].run(out);
                out.iter_mut().for_each(|y| *y = y.map(|x| drive(x, k[3])));
            }
            15..=17 => {
                let amount = (k[0] * 2.5).xexp2() - 1.;
                for y in out.iter_mut() {
                    let bend = 1. + amount * self.fall[2].next();
                    let a = read(sine, self.phase[0]) * self.fall[0].next();
                    let b = read(sine, self.phase[1]) * self.fall[3].next();
                    self.phase[0] = self.phase[0].wrapping_add(step(share * bend));
                    self.phase[1] = self.phase[1].wrapping_add(step(share * 1.504 * bend));
                    let skin = self.noise.next(-0.4) * self.fall[1].next() * k[2] * 0.6;
                    *y = [a + b * k[4] * 0.7 + skin; 2];
                }
                self.filter[0].run(out);
                out.iter_mut().for_each(|y| *y = y.map(|x| drive(x, k[3])));
            }
            18 | 19 => {
                for y in side.iter_mut() {
                    *y = [self.noise.white(); 2];
                }
                self.filter[1].run(side);
                for (i, (y, hiss)) in out.iter_mut().zip(side).enumerate() {
                    let p = push(i);
                    let [a, b, c, d] = from_fn(|i| self.modes[i].next(p));
                    let slap = hiss[0] * self.fall[0].next() * k[0] * 2.;
                    let skin = hiss[0] * self.fall[1].next() * k[2] * 0.8;
                    let over = (b * 0.8 + c * 0.5) * k[1] + d * k[0] * 0.8;
                    *y = [a * (1. - 0.4 * k[0]) + over + slap + skin; 2];
                }
                self.filter[0].run(out);
                out.iter_mut().for_each(|y| *y = y.map(|x| drive(x, k[3])));
            }
            20 => {
                let rise = rate.ms(lerp(1., 60., k[2]));
                let again = rate.ms(lerp(1., 60., k[2]) + 70.);
                let long = rate.ms(s.decay.max(5.));
                let stroke = |t: f32| match t {
                    t if t < 0. => 0.,
                    t if t < rise => t / rise,
                    t if t > rise + 5. * long => 0.,
                    t => (-6.907_755 * (t - rise) / long).xexp(),
                };
                let beads = Beads::new(lerp(0., 0.94, k[0]), rate);
                for (i, y) in out.iter_mut().enumerate() {
                    let t = (at + i as u64) as f32;
                    let level = stroke(t) + k[5] * stroke(t - again);
                    let (a, b) = (self.noise.draw(), self.noise.draw());
                    // Beads that hit now and then instead of all the time.
                    let bead = |x: f32| beads.of(x) * lerp(1., 2.4, k[0]);
                    let (a, b) = (bead(a), bead(b));
                    *y = [a * level, lerp(a, b, k[4]) * level];
                }
                self.filter[0].run(out);
                self.filter[1].run(out);
                out.iter_mut()
                    .for_each(|y| *y = y.map(|x| drive(x * 1.6, k[3])));
            }
            21 => {
                let seldom = rate.seldom(0.985);
                for (i, (y, skin)) in out.iter_mut().zip(side.iter_mut()).enumerate() {
                    let (a, drawn) = (self.noise.draw(), self.noise.draw());
                    let hiss = drawn * self.noise.level();
                    let shake = self.fall[0].next();
                    // Jingles meet at random while it is shaken.
                    let hit = if a > seldom { shake * 0.5 } else { 0. };
                    let x = push(i) * 0.4 + hit * drawn;
                    let mut sides = [0f32; 2];
                    for (i, m) in self.modes.iter_mut().enumerate() {
                        let z = m.next(x) * 0.6;
                        let lean = if i % 2 == 0 { k[3] } else { -k[3] } * 0.7;
                        sides[0] += z * (1. - lean);
                        sides[1] += z * (1. + lean);
                    }
                    let air = hiss * shake * 0.35 * (1. - k[0] * 0.7);
                    *y = sides.map(|z| z * k[0] * 1.5 + air);
                    *skin = [hiss * self.fall[1].next() * k[4]; 2];
                }
                self.filter[0].run(out);
                self.filter[1].run(side);
                for (y, skin) in out.iter_mut().zip(side) {
                    *y = [y[0] + skin[0] * 2., y[1] + skin[1] * 2.];
                }
            }
            22 => {
                let amount = (k[0] * 7.).xexp2() - 1.;
                // What comes back is as late at every rate, or nearly.
                let keep = rate.keep(0.5);
                for y in out.iter_mut() {
                    let bend = share * (1. + amount * self.fall[1].next());
                    let by = self.last * k[2] * 0.35;
                    let x = read(sine, self.phase[0].wrapping_add(turns(by)));
                    self.phase[0] = self.phase[0].wrapping_add(step(bend));
                    // Near its last value, so that high notes stay clean.
                    self.last = self.last * keep + x * (1. - keep);
                    let square = soften(x * 6.);
                    let x = lerp(x, square, k[4]) * self.fall[0].next();
                    let hiss = self.noise.white() * self.fall[2].next() * k[5] * 0.5;
                    *y = [x + hiss; 2];
                }
                self.filter[0].run(out);
                out.iter_mut().for_each(|y| *y = y.map(|x| drive(x, k[3])));
            }
            23 => {
                let ratio = between(1.37, 5.43, k[1]);
                let apart = 1. + k[5] * 0.012;
                let adds = [1., 2.003 * apart, ratio, ratio * 1.71].map(|r| step(share * r));
                for y in out.iter_mut() {
                    let index = k[0] * k[0] * 1.3 * self.fall[2].next();
                    let by = [2, 3].map(|i| read(sine, self.phase[i]) * index);
                    let a = read(sine, self.phase[0].wrapping_add(turns(by[0])));
                    let b = read(sine, self.phase[1].wrapping_add(turns(by[1])));
                    for (p, add) in self.phase.iter_mut().zip(adds) {
                        *p = p.wrapping_add(add);
                    }
                    let (a, b) = (a * self.fall[0].next(), b * self.fall[1].next() * 0.5);
                    let tick = self.noise.white() * self.fall[3].next() * k[2] * 0.8;
                    let lean = k[3] * 0.6;
                    *y = [
                        a * (1. - lean * 0.3) + b * (1. + lean) + tick,
                        a * (1. + lean * 0.3) + b * (1. - lean) + tick,
                    ];
                }
                self.filter[0].run(out);
            }
            24 => {
                let rise = rate.ms(between(1., 400., k[5]));
                for (i, y) in out.iter_mut().enumerate() {
                    let t = (at + i as u64) as f32;
                    let level = match t < rise {
                        true => t / rise,
                        false => self.fall[0].next(),
                    };
                    let (a, b) = (self.noise.white(), self.noise.white());
                    *y = [a * level, lerp(a, b, k[3]) * level];
                }
                self.filter[0].run(out);
                let more = lerp(2.2, 1.6, k[2]);
                out.iter_mut().for_each(|y| *y = y.map(|x| x * more));
            }
            25 => {
                for (i, y) in out.iter_mut().enumerate() {
                    let hit = self.noise.white() * self.fall[0].next() * k[4];
                    // What rings adds up all that it is pushed with.
                    let p = push(i) + hit * rate.step(0.06);
                    let (mut level, mut sides) = (1., [0f32; 2]);
                    for (i, m) in self.modes.iter_mut().enumerate() {
                        let z = m.next(p) * level;
                        let lean = if i % 2 == 0 { k[5] } else { -k[5] } * 0.6;
                        sides[0] += z * (1. - lean);
                        sides[1] += z * (1. + lean);
                        level *= lerp(0.15, 0.85, k[1]);
                    }
                    *y = sides.map(|x| drive(x + hit * 0.25, k[3]));
                }
            }
            heavy::FIRST.. => self.render_heavy(s, share, out, side),
            flavours::FIRST.. => self.render_new(s, share, out, side),
            _ => {}
        }
        let level = MODELS[self.model].level;
        let rise = rate.of(SOFT) as f32;
        for (i, y) in out.iter_mut().enumerate() {
            let soft = ((at + i as u64) as f32 / rise).min(1.);
            *y = y.map(|x| x * level * soft);
        }
        self.at += out.len() as u64;
    }
}
