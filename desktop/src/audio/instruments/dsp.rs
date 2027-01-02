// SPDX-License-Identifier: GPL-3.0-or-later
//! Building blocks of the instruments: band-limited tables, a resonant filter,
//! envelopes, slow oscillators and noise. Tables are built once, before any
//! voice exists. Nothing else here allocates, locks or fails.
use crate::audio::exact::Exact;
use crate::{
    audio::{
        even::{self, Grain},
        modulation::rush::runs,
    },
    session::rate::Rate,
};
use std::{
    f32::consts::{PI, TAU},
    sync::OnceLock,
};

#[cfg(test)]
pub const FS: f32 = Rate::FILE.f32();
/// Frames between two looks at slow changes, counted from a voice's start.
/// Most unison lines of an oscillator.
pub const WIDE: usize = 8;
pub const TICK: usize = 16;

pub fn hash(a: u32, b: u32) -> u32 {
    let mut x = (a ^ b.rotate_left(16)).wrapping_mul(0x9E37_79B1);
    x = (x ^ x >> 15 ^ b).wrapping_mul(0x85EB_CA77);
    x = (x ^ x >> 13).wrapping_mul(0xC2B2_AE3D);
    x ^ x >> 16
}
/// From -1 to 1.
pub fn spread(x: u32) -> f32 {
    x as i32 as f32 / i32::MAX as f32
}
pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
/// Pitch in semitones as a share of the sample rate.
pub fn increment(pitch: f32, rate: Rate) -> f32 {
    440. / rate.f32() * ((pitch - 69.) / 12.).xexp2()
}
/// A share of the sample rate as a step of a 32-bit phase.
pub fn step(share: f32) -> u32 {
    (share.clamp(0., 0.5) as f64 * 4294967296.) as u32
}
/// Smooth limiter, close to `tanh`.
pub fn soften(x: f32) -> f32 {
    let x = x.clamp(-3., 3.);
    x * (27. + x * x) / (27. + 9. * x * x)
}

// ---------------------------------------------------------------- tables

const BITS: u32 = 11;
/// Samples in one cycle of a table.
pub const SIZE: usize = 1 << BITS;
const FRACTION: u32 = 32 - BITS;
/// Harmonics of the fullest table.
pub const FULL: usize = 512;
/// Tables in an octave of pitch. The next one takes over before the highest
/// harmonic of this one would pass half of the sample rate.
const PER_OCTAVE: f32 = 3.;
/// Enough to end with a table that only holds the fundamental.
pub const LEVELS: usize = 28;

/// Read between two samples of a table.
#[inline(always)]
pub fn read(table: &[f32; SIZE + 1], phase: u32) -> f32 {
    let i = (phase >> FRACTION) as usize;
    let f = (phase << BITS) as f32 * (1. / 4294967296.);
    table[i] + (table[i + 1] - table[i]) * f
}
/// Highest harmonic kept in a table.
pub fn harmonics(level: usize) -> usize {
    (FULL as f32 / (level as f32 / PER_OCTAVE).xexp2() + 1e-3).floor() as usize
}
/// The table for a pitch, as a share of the sample rate.
fn level_of(share: f32) -> usize {
    let octaves = (share * (2 * FULL) as f32).max(1e-9).xlog2();
    ((octaves * PER_OCTAVE).ceil().max(0.) as usize).min(LEVELS - 1)
}
/// The highest share that each table is for.
fn tops() -> [f32; LEVELS] {
    std::array::from_fn(|level| {
        // Numbers above zero are in the order of their bits.
        let (mut low, mut high) = (0, f32::MAX.to_bits());
        while low < high {
            let middle = low + (high - low).div_ceil(2);
            if level_of(f32::from_bits(middle)) <= level {
                low = middle;
            } else {
                high = middle - 1;
            }
        }
        f32::from_bits(low)
    })
}
/// The same as `level_of`, which would take longer than the rest of a frame.
#[inline]
pub fn level(share: f32) -> usize {
    let tops = &tables().tops;
    // The bits of a number grow about as its logarithm does.
    let octaves = (share.max(0.).to_bits() as f32) * (1. / (1u32 << 23) as f32) - 117.;
    let mut level = ((octaves * PER_OCTAVE).max(0.) as usize).min(LEVELS - 1);
    while level > 0 && share <= tops[level - 1] {
        level -= 1;
    }
    while level < LEVELS - 1 && share > tops[level] {
        level += 1;
    }
    level
}

/// One waveform with fewer harmonics at each level.
pub struct Mip(Vec<[f32; SIZE + 1]>, f32);
impl Mip {
    /// From sine and cosine amplitudes of each harmonic, starting at the first.
    pub fn new(sine: &[f32; SIZE + 1], part: impl Fn(usize) -> (f32, f32)) -> Self {
        let mut out = vec![[0.; SIZE + 1]; LEVELS];
        let (mut sum, mut have) = ([0f32; SIZE], 0);
        // From the emptiest level up, so that each harmonic is made once.
        for level in (0..LEVELS).rev() {
            for k in have + 1..=harmonics(level) {
                let (a, b) = part(k);
                if a == 0. && b == 0. {
                    continue;
                }
                for (i, y) in sum.iter_mut().enumerate() {
                    let at = i * k % SIZE;
                    *y += a * sine[at] + b * sine[(at + SIZE / 4) % SIZE];
                }
            }
            have = have.max(harmonics(level));
            out[level][..SIZE].copy_from_slice(&sum);
            out[level][SIZE] = sum[0];
        }
        Self(out, 1.)
    }
    /// What it was scaled by.
    pub fn gain(&self) -> f32 {
        self.1
    }
    pub fn at(&self, level: usize) -> &[f32; SIZE + 1] {
        &self.0[level]
    }
    /// Scale every level by the same amount.
    pub fn scale(&mut self, gain: f32) {
        self.1 *= gain;
        self.0.iter_mut().flatten().for_each(|x| *x *= gain);
    }
    pub fn peak(&self) -> f32 {
        self.0[0].iter().fold(0., |p, x| p.max(x.abs()))
    }
}

/// Half the width of the step correction, in samples.
pub const EDGE: usize = 12;
/// Places between two samples where a step can fall.
const PLACES: usize = 64;
/// Zero crossings of the sample interpolator on each side.
pub const REACH: usize = 12;
/// Table steps between two zero crossings.
const FINE: usize = 512;
/// Places between two samples with a filter of their own.
const ROWS: usize = 256;

pub struct Tables {
    pub sine: [f32; SIZE + 1],
    pub saw: Mip,
    pub triangle: Mip,
    /// What a sudden step lacks to be band-limited.
    edge: Vec<f32>,
    /// Windowed sinc from its centre outwards.
    sinc: Vec<f32>,
    /// The same, ready to use between two samples.
    rows: Vec<[f32; 2 * REACH]>,
    tops: [f32; LEVELS],
}
/// Kaiser window. The higher `beta`, the wider the slope and the deeper the
/// rejection.
fn kaiser(x: f64, beta: f64) -> f64 {
    let bessel = |x: f64| {
        let (mut sum, mut term) = (1., 1.);
        for n in 1..40 {
            term *= (x / (2. * n as f64)).powi(2);
            sum += term;
        }
        sum
    };
    if x.abs() >= 1. {
        return 0.;
    }
    bessel(beta * (1. - x * x).sqrt()) / bessel(beta)
}
pub fn tables() -> &'static Tables {
    static TABLES: OnceLock<Tables> = OnceLock::new();
    TABLES.get_or_init(|| {
        let mut sine = [0f32; SIZE + 1];
        for (i, y) in sine.iter_mut().enumerate() {
            *y = (std::f64::consts::TAU * (i % SIZE) as f64 / SIZE as f64).xsin() as f32;
        }
        let sinc = |x: f64| {
            let x = std::f64::consts::PI * x;
            if x == 0. {
                1.
            } else {
                x.xsin() / x
            }
        };
        // Integrate a slightly narrower sinc to get a step without ripple
        // above half the sample rate.
        let n = 2 * EDGE * PLACES;
        let mut sum = 0.;
        let mut edge = vec![0f64];
        for i in 0..n {
            let t = (i as f64 + 0.5) / PLACES as f64 - EDGE as f64;
            sum += sinc(t * 0.9) * kaiser(t / EDGE as f64, 5.65);
            edge.push(sum);
        }
        let edge = edge
            .iter()
            .enumerate()
            .map(|(i, x)| (x / sum - if i >= n / 2 { 1. } else { 0. }) as f32)
            .collect();
        let kernel = |t: f64| (sinc(t) * kaiser(t / REACH as f64, 7.3)) as f32;
        Tables {
            saw: Mip::new(&sine, |k| (2. / PI / k as f32, 0.)),
            triangle: Mip::new(&sine, |k| {
                let k = k as i32;
                let sign = if k % 4 == 1 { 1. } else { -1. };
                (
                    if k % 2 == 1 {
                        sign * 8. / (PI * PI * (k * k) as f32)
                    } else {
                        0.
                    },
                    0.,
                )
            }),
            sine,
            edge,
            sinc: (0..REACH * FINE + 2)
                .map(|i| kernel(i as f64 / FINE as f64))
                .collect(),
            rows: (0..=ROWS)
                .map(|r| {
                    std::array::from_fn(|k| {
                        let x = (k * ROWS) as f64 - ((REACH - 1) * ROWS + r) as f64;
                        kernel(x / ROWS as f64)
                    })
                })
                .collect(),
            tops: tops(),
        }
    })
}
impl Tables {
    /// Add a corrected step of height `jump` that happened `ago` samples (0 to
    /// one) before the newest one. `ring` holds the coming output, which runs
    /// `EDGE` samples late.
    #[inline]
    pub fn correct(&self, ring: &mut [f32; 2 * EDGE], at: usize, jump: f32, ago: f32) {
        let x = ago.clamp(0., 0.999) * PLACES as f32;
        let (k, f) = (x as usize, x.fract());
        for j in 0..2 * EDGE {
            let i = j * PLACES + k;
            let (a, mut b) = (self.edge[i], self.edge[i + 1]);
            // The table steps down at its centre. Do not blend across that.
            if i + 1 == EDGE * PLACES {
                b += 1.;
            }
            ring[(at + j) % (2 * EDGE)] += jump * (a + (b - a) * f);
        }
    }
    /// Weights of the samples around a place between two of them. The one
    /// just before it is at `REACH - 1`.
    #[inline(always)]
    pub fn between(&self, place: f32) -> [f32; 2 * REACH] {
        let x = place * ROWS as f32;
        let i = (x as usize).min(ROWS - 1);
        let f = x - i as f32;
        let (a, b) = (&self.rows[i], &self.rows[i + 1]);
        std::array::from_fn(|k| a[k] + (b[k] - a[k]) * f)
    }
    /// The same for a row of places, `step` samples from one to the next.
    #[inline]
    pub fn kernel(&self, from: f32, step: f32, out: &mut [f32]) {
        const LAST: usize = REACH * FINE;
        let (from, step) = (from * FINE as f32, step * FINE as f32);
        for (k, w) in out.iter_mut().enumerate() {
            let x = (from + step * k as f32).abs();
            let i = (x as usize).min(LAST);
            let (a, b) = (self.sinc[i], self.sinc[i + 1]);
            *w = a + (b - a) * (x - i as f32).min(1.);
        }
    }
    /// Interpolation weight `x` samples from the wanted instant.
    #[inline(always)]
    pub fn weight(&self, x: f32) -> f32 {
        let x = x.abs() * FINE as f32;
        let i = x as usize;
        if i >= REACH * FINE {
            return 0.;
        }
        self.sinc[i] + (self.sinc[i + 1] - self.sinc[i]) * x.fract()
    }
}

// ---------------------------------------------------------------- filter

pub const FILTERS: &[&str] = &["Low 12", "Low 24", "Band", "High", "Notch"];

#[derive(Clone, Copy, Default, Debug)]
struct Coefficients {
    a: [f32; 3],
    /// How much of the input and both states goes out.
    m: [f32; 3],
}
impl Coefficients {
    fn new(mode: usize, cutoff: f32, k: f32, rate: Rate) -> Self {
        let g = (PI * (cutoff / rate.f32()).clamp(rate.step(0.0002), rate.step(0.42))).xtan();
        let a1 = 1. / (1. + g * (g + k));
        Self {
            a: [a1, g * a1, g * g * a1],
            m: match mode {
                0 | 1 => [0., 0., 1.],
                2 => [0., k, 0.],
                3 => [1., -k, -1.],
                _ => [1., -k, 0.],
            },
        }
    }
}
/// Damping of the first and second stage. Without resonance the slope is
/// flat up to the cutoff, and full resonance rings for a while but always ends.
fn damping(mode: usize, resonance: f32) -> [f32; 2] {
    let k = |flat: f32| flat * (0.05 / flat).xpowf(resonance.clamp(0., 1.));
    if mode == 1 {
        [1.8478, k(0.7654)]
    } else {
        [k(std::f32::consts::SQRT_2), 1.]
    }
}
/// Gain of the filter at a frequency, from the same prototype.
pub fn response(mode: usize, cutoff: f32, resonance: f32, freq: f32, rate: Rate) -> f32 {
    let warp = |f: f32| (PI * (f / rate.f32()).clamp(rate.step(0.0002), 0.4999)).xtan() as f64;
    let w = warp(freq) / warp(cutoff.min(rate.step(0.42) * rate.f32()));
    let k = damping(mode, resonance).map(f64::from);
    // One stage at s = jw: denominator 1 - w^2 + jkw.
    let stage = |k: f64| {
        let low = 1. / (1. - w * w).xhypot(k * w);
        match mode {
            0 | 1 => low,
            2 => k * w * low,
            3 => w * w * low,
            _ => (1. - w * w).abs() * low,
        }
    };
    (stage(k[0]) * if mode == 1 { stage(k[1]) } else { 1. }) as f32
}

/// Two-pole state variable filter, twice for the steep slope. Stereo.
#[derive(Clone)]
#[cfg_attr(test, derive(Default))]
pub struct Filter {
    rate: Rate,
    now: [Coefficients; 2],
    /// Change of `a` in each frame.
    step: [[f32; 3]; 2],
    state: [[[f32; 2]; 2]; 2],
    drive: f32,
    steep: bool,
    begun: bool,
    /// A low pass above hearing is left out, so a sound can pass untouched.
    open: bool,
    /// It was moved by itself since the settings were looked at.
    hurried: bool,
    /// What a kind and resonance come to, as they were needed last.
    damped: Option<((usize, f32), [f32; 2])>,
}
/// Kind, cutoff and resonance, as the last look has them.
pub type Aim = (usize, f32, f32);
impl Filter {
    pub fn new(rate: Rate) -> Self {
        Self {
            rate,
            now: Default::default(),
            step: Default::default(),
            state: Default::default(),
            drive: 0.,
            steep: false,
            begun: false,
            open: false,
            hurried: false,
            damped: None,
        }
    }
    /// Head for these settings over the next `TICK` frames. `drive` is 0 to 1.
    pub fn tune(&mut self, mode: usize, cutoff: f32, resonance: f32, drive: f32) {
        self.steep = mode == 1;
        self.hurried = false;
        self.drive = if drive > 0. {
            1. + drive * drive * 15.
        } else {
            0.
        };
        self.open = mode <= 1 && cutoff >= 20_000.;
        if self.open {
            self.begun = false;
            return;
        }
        let k = damping(mode, resonance);
        for (i, k) in k.into_iter().enumerate().take(1 + usize::from(self.steep)) {
            let next = Coefficients::new(mode, cutoff, k, self.rate);
            if !self.begun {
                self.now[i] = next;
            }
            self.now[i].m = next.m;
            for ((step, a), b) in self.step[i].iter_mut().zip(next.a).zip(self.now[i].a) {
                *step = (a - b) / TICK as f32;
            }
        }
        self.begun = true;
    }
    /// Be so many octaves above a cutoff on the next frame, whatever the way
    /// there was. The settings are those of the last `tune`.
    pub fn hurry(&mut self, (mode, cutoff, resonance): Aim, octaves: f32) {
        if octaves == 0. && !self.hurried {
            return;
        }
        let cutoff = (cutoff * octaves.xexp2()).clamp(16., 19_900.);
        let known = self.damped.filter(|d| d.0 == (mode, resonance));
        let (_, k) = *self
            .damped
            .insert(known.unwrap_or_else(|| ((mode, resonance), damping(mode, resonance))));
        let stages = self.now.iter_mut().zip(k);
        for (now, k) in stages.take(1 + usize::from(self.steep)) {
            *now = Coefficients::new(mode, cutoff, k, self.rate);
        }
        self.step = [[0.; 3]; 2];
        (self.begun, self.open, self.hurried) = (true, false, true);
    }
    /// Run frames that are so many octaves away each.
    pub fn rush<const N: usize>(
        &mut self,
        aim: Aim,
        octaves: Option<&[f32]>,
        out: &mut [[f32; N]],
    ) {
        runs(octaves, out.len(), |part, by| {
            if let Some(by) = by {
                self.hurry(aim, by);
            }
            self.pass::<N>(&mut out[part]);
        });
    }
    pub fn run(&mut self, out: &mut [[f32; 2]]) {
        self.pass::<2>(out);
    }
    #[inline(always)]
    fn pass<const N: usize>(&mut self, out: &mut [[f32; N]]) {
        if self.drive > 0. {
            // Loud signals bend, and quiet ones gain some level.
            let (g, back) = (self.drive, 1. / self.drive.sqrt());
            for y in out.iter_mut() {
                *y = y.map(|x| soften(x * g) * back);
            }
        }
        if self.open {
            return;
        }
        for i in 0..=usize::from(self.steep) {
            let ([mut a, mut b, mut c], [da, db, dc]) = (self.now[i].a, self.step[i]);
            let [dry, band, low] = self.now[i].m;
            let mut state = self.state[i];
            for y in out.iter_mut() {
                for (y, s) in y.iter_mut().zip(state.iter_mut()) {
                    let v3 = *y - s[1];
                    let v1 = a * s[0] + b * v3;
                    let v2 = s[1] + b * s[0] + c * v3;
                    *s = [2. * v1 - s[0], 2. * v2 - s[1]];
                    *y = dry * *y + band * v1 + low * v2;
                }
                (a, b, c) = (a + da, b + db, c + dc);
            }
            if N == 1 {
                state[1] = state[0];
            }
            // Numbers too small to hear are also slow to work with.
            for x in state.iter_mut().flatten().filter(|x| x.abs() < 1e-18) {
                *x = 0.;
            }
            self.state[i] = state;
            self.now[i].a = [a, b, c];
        }
    }
}

// ------------------------------------------------------------- envelopes

/// Times in frames, and the level held by a key.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Adsr {
    pub rate: Rate,
    pub attack: f32,
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,
    /// Whole frames at the top before it falls.
    pub hold: f32,
    /// Bends of the way up and of both ways down, from -1 to 1. Above zero most
    /// of the way is made early.
    pub rise: f32,
    pub bend: f32,
}
impl Adsr {
    /// Shortest rise and fall that do not click.
    const RISE: usize = 24;
    const FALL: usize = 96;
    pub fn ms(attack: f32, decay: f32, sustain: f32, release: f32, rate: Rate) -> Self {
        let frames = |ms: f32, least: usize| rate.ms(ms).round().max(rate.of(least) as f32);
        Self {
            rate,
            attack: frames(attack, Self::RISE),
            decay: frames(decay, Self::FALL),
            sustain,
            release: frames(release, Self::FALL),
            hold: 0.,
            ..Self::default()
        }
    }
    /// The same with other times, by factors for the attack and the rest.
    pub fn scaled(&self, attack: f32, rest: f32) -> Self {
        let least = |n: usize| self.rate.of(n) as f32;
        let frames = |x: f32, by: f32, n: usize| (x * by).round().max(least(n));
        Self {
            attack: frames(self.attack, attack, Self::RISE),
            decay: frames(self.decay, rest, Self::FALL),
            release: frames(self.release, rest, Self::FALL),
            hold: (self.hold * rest).round(),
            ..*self
        }
    }
    /// Share of the attack that is climbed after a share of its time.
    fn climbed(&self, x: f32) -> f32 {
        if self.rise == 0. {
            return x;
        }
        let k = -4. * self.rise;
        (k * x).xexp_m1() / k.xexp_m1()
    }
    /// Speed of its falls.
    fn speed(&self) -> f32 {
        CURVE * 4f32.xpowf(self.bend)
    }
    /// What is left of a fall after a share of its time.
    pub fn fallen(&self, x: f32) -> f32 {
        if self.bend == 0. {
            return fall(x);
        }
        let c = self.speed();
        let end = (-c).xexp();
        ((-c * x.clamp(0., 1.)).xexp() - end) / (1. - end)
    }
    /// Level `at` frames after the key went down, for drawing.
    pub fn level(&self, at: f32) -> f32 {
        if at < self.attack {
            return self.climbed(at / self.attack);
        }
        let at = (at - self.attack - self.hold).max(0.);
        lerp(self.sustain, 1., self.fallen(at / self.decay))
    }
}
/// Speed of the exponential falls.
const CURVE: f32 = 5.;
/// An exponential fall from 1 that does reach 0, at `x` = 1.
pub fn fall(x: f32) -> f32 {
    let end = (-CURVE).xexp();
    ((-CURVE * x.clamp(0., 1.)).xexp() - end) / (1. - end)
}
#[derive(Clone, Copy, Default, PartialEq, Debug)]
enum Stage {
    #[default]
    Attack,
    Decay,
    Sustain,
    Release,
    Done,
}
#[derive(Clone, Default, Debug)]
pub struct Env {
    stage: Stage,
    /// Frames spent in this stage.
    at: f32,
    from: f32,
    /// Raw exponential of the running fall.
    run: f32,
    level: f32,
}
impl Env {
    pub fn level(&self) -> f32 {
        self.level
    }
    fn enter(&mut self, stage: Stage) {
        (self.stage, self.at, self.from, self.run) = (stage, 0., self.level, 1.);
    }
    /// Start over from the present level.
    pub fn strike(&mut self) {
        self.enter(Stage::Attack);
    }
    pub fn release(&mut self) {
        if !matches!(self.stage, Stage::Release | Stage::Done) {
            self.enter(Stage::Release);
        }
    }
    /// Write the level of each frame.
    #[inline]
    pub fn fill(&mut self, p: &Adsr, out: &mut [f32]) {
        let (curve, end) = match p.bend {
            0. => (CURVE, 0.006_737_947),
            _ => (p.speed(), (-p.speed()).xexp()),
        };
        let decayed = |len: f32| (-curve / len).xexp();
        let mut i = 0;
        while i < out.len() {
            match self.stage {
                Stage::Attack => {
                    let slope = 1. / p.attack;
                    while i < out.len() && self.at < p.attack {
                        self.at += 1.;
                        let up = (self.at * slope).min(1.);
                        let up = if p.rise == 0. { up } else { p.climbed(up) };
                        out[i] = self.from + (1. - self.from) * up;
                        i += 1;
                    }
                    self.level = if self.at >= p.attack {
                        self.enter(Stage::Decay);
                        self.at = -p.hold;
                        1.
                    } else {
                        out[i - 1]
                    };
                }
                Stage::Decay | Stage::Release => {
                    let (low, high, len) = if self.stage == Stage::Decay {
                        (p.sustain, 1., p.decay)
                    } else {
                        (0., self.from, p.release)
                    };
                    while i < out.len() && self.at < 0. {
                        self.at += 1.;
                        out[i] = 1.;
                        i += 1;
                    }
                    let c = decayed(len);
                    let scale = (high - low) / (1. - end);
                    while i < out.len() && self.at < len {
                        self.at += 1.;
                        self.run *= c;
                        out[i] = low + (self.run - end).max(0.) * scale;
                        i += 1;
                    }
                    if i > 0 {
                        self.level = out[i - 1];
                    }
                    if self.at >= len {
                        self.level = low;
                        self.enter(if self.stage == Stage::Decay {
                            Stage::Sustain
                        } else {
                            Stage::Done
                        });
                    }
                }
                Stage::Sustain => {
                    // Follow a turned knob without a step.
                    let near = match self.level == p.sustain {
                        true => 0.01,
                        false => p.rate.ease(0.01),
                    };
                    for y in &mut out[i..] {
                        self.level += (p.sustain - self.level) * near;
                        if (p.sustain - self.level).abs() < 1e-5 {
                            self.level = p.sustain;
                        }
                        *y = self.level;
                    }
                    return;
                }
                Stage::Done => {
                    self.level = 0.;
                    out[i..].fill(0.);
                    return;
                }
            }
        }
    }
    /// Move on without making anything.
    pub fn skip(&mut self, p: &Adsr, mut frames: f32) {
        while frames > 0. {
            let len = match self.stage {
                Stage::Attack => p.attack,
                Stage::Decay => p.decay,
                Stage::Release => p.release,
                _ => return,
            };
            let n = frames.min(len - self.at);
            self.at += n;
            frames -= n;
            let x = (self.at / len).max(0.);
            self.run = (-p.speed() * x).xexp();
            self.level = match self.stage {
                Stage::Attack => lerp(self.from, 1., p.climbed(x)),
                Stage::Decay => lerp(p.sustain, 1., p.fallen(x)),
                _ => self.from * p.fallen(x),
            };
            if self.at >= len {
                let peak = self.stage == Stage::Attack;
                self.enter(match self.stage {
                    Stage::Attack => Stage::Decay,
                    Stage::Decay => Stage::Sustain,
                    _ => Stage::Done,
                });
                if peak {
                    self.at = -p.hold;
                }
            }
        }
    }
}

// ------------------------------------------------------ slow oscillators

pub const WAVES: &[&str] = &[
    "Sine", "Triangle", "Rise", "Fall", "Square", "Steps", "Drift",
];
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Slow {
    pub shape: usize,
    /// Turns per frame.
    pub rate: f32,
    pub restart: bool,
    /// Frames until it reaches its full depth.
    pub fade: f32,
    /// Quarter notes a turn takes, if it keeps to them.
    pub beats: f32,
    /// How many looks at it take as long as one at the rate of files. Only every
    /// such one counts, and the others lie on the line between two of them, or a
    /// jump would be a harder one at a higher rate.
    pub fold: usize,
}
impl Slow {
    /// The wave after some turns, for its picture.
    pub fn at(&self, turns: f32) -> f32 {
        self.wave(turns.fract(), turns as u32, 1)
    }
    fn wave(&self, phase: f32, turn: u32, seed: u32) -> f32 {
        let random = |k: u32| spread(hash(seed, k));
        match self.shape {
            0 => (TAU * phase).xsin(),
            1 => 1. - 4. * ((phase + 0.25).fract() - 0.5).abs(),
            2 => 2. * phase - 1.,
            3 => 1. - 2. * phase,
            4 => (if phase < 0.5 { 1. } else { -1. }) as f32,
            5 => random(turn),
            _ => {
                let t = phase * phase * (3. - 2. * phase);
                lerp(random(turn), random(turn.wrapping_add(1)), t)
            }
        }
    }
}
#[derive(Clone, Default)]
pub struct Lfo {
    phase: f64,
    turn: u32,
    seed: u32,
    age: f32,
    looks: u8,
}
impl Lfo {
    /// `time` is the frame of the material a voice starts at, so that a free
    /// running oscillator does the same on every play. Under a changing tempo
    /// that is so many quarter notes, too.
    pub fn new(p: &Slow, (time, beats): (u64, Option<f64>), seed: u32) -> Self {
        let turns = if p.restart {
            0.
        } else if let Some(beats) = beats.filter(|_| p.beats > 0.) {
            (beats / p.beats as f64).max(0.)
        } else {
            time as f64 * p.rate as f64
        };
        Self {
            phase: turns.fract(),
            turn: turns as u64 as u32,
            // Free running ones agree between voices.
            seed: if p.restart { seed } else { 0x51F0 },
            age: 0.,
            looks: 0,
        }
    }
    /// What it was so many frames ago.
    fn back(&self, p: &Slow, ago: f32) -> f32 {
        let depth = if p.fade > 0. {
            ((self.age - ago) / p.fade).min(1.)
        } else {
            1.
        };
        let at = self.phase - p.rate as f64 * ago as f64;
        let turn = self.turn.wrapping_add(at.floor() as i64 as u32);
        p.wave((at - at.floor()) as f32, turn, self.seed) * depth
    }
    /// The value now, then move on.
    pub fn next(&mut self, p: &Slow, frames: f32) -> f32 {
        let y = match p.fold {
            0 | 1 => self.back(p, 0.),
            all => {
                // Not to before it began.
                let n = self.looks as usize;
                let [a, b] = [n + all, n].map(|k| self.back(p, (k as f32 * frames).min(self.age)));
                self.looks = ((n + 1) % all) as u8;
                even::between(a, b, n + 1, all)
            }
        };
        self.age += frames;
        self.phase += p.rate as f64 * frames as f64;
        let whole = self.phase.floor();
        self.phase -= whole;
        self.turn = self.turn.wrapping_add(whole as u32);
        y
    }
}

/// White noise through a gentle tilt: dark at -1, bright at 1.
#[derive(Clone)]
pub struct Noise {
    state: u32,
    low: f32,
    /// Level that puts as much into every part of the band at any rate, and
    /// what the dark side takes on with every frame.
    level: f32,
    near: f32,
    /// Above the rate of files numbers are drawn for every so many frames, for
    /// each of the lines that it may be asked for.
    fold: usize,
    lines: [Grain; 2],
}
impl Noise {
    #[cfg(test)]
    pub fn new(seed: u32) -> Self {
        Self::at(seed, Rate::FILE)
    }
    pub fn at(seed: u32, rate: Rate) -> Self {
        Self {
            state: hash(seed, 0xA5) | 1,
            low: 0.,
            level: rate.noise(),
            near: rate.ease(0.1),
            fold: rate.fold(),
            lines: [Grain::NEW; 2],
        }
    }
    #[inline(always)]
    pub fn white(&mut self) -> f32 {
        self.line(0)
    }
    /// The same for what asks twice in a frame, or for a second time in a block:
    /// a line of its own.
    #[inline(always)]
    pub fn white_too(&mut self) -> f32 {
        self.line(1)
    }
    #[inline(always)]
    fn line(&mut self, n: usize) -> f32 {
        self.made(n, |x| x) * self.level
    }
    /// What `make` leaves of numbers from -1 to 1, in one of the lines. It is as
    /// loud in every part of the band as if it were done with every frame.
    #[inline(always)]
    fn made(&mut self, n: usize, make: impl Fn(f32) -> f32) -> f32 {
        if self.fold == 1 {
            return make(self.draw());
        }
        let mut line = self.lines[n];
        let y = line.next(self.fold, || make(self.draw()));
        self.lines[n] = line;
        y
    }
    /// Single hits that `make` leaves, as often and as loud as at the rate of
    /// files.
    #[inline(always)]
    pub fn hits(&mut self, n: usize, make: impl Fn(f32) -> f32) -> f32 {
        match self.fold {
            1 => make(self.draw()),
            fold => self.made(n, make) * (fold as f32).sqrt(),
        }
    }
    /// The noise of a number that was drawn and decides about something, too.
    #[inline(always)]
    pub fn hiss(&mut self, drawn: f32) -> f32 {
        match self.fold {
            1 => drawn * self.level,
            _ => self.line(0),
        }
    }
    /// A number from -1 to 1.
    #[inline(always)]
    pub fn draw(&mut self) -> f32 {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 17;
        self.state ^= self.state << 5;
        spread(self.state)
    }
    #[inline(always)]
    pub fn next(&mut self, tilt: f32) -> f32 {
        let x = self.white();
        self.low += (x - self.low) * self.near;
        if tilt < 0. {
            lerp(x, self.low * 3., -tilt)
        } else {
            lerp(x, x - self.low, tilt)
        }
    }
}
/// Numbers that stay for as long as a frame at the rate of files, for noise that
/// moves something else and does not get louder with the rate.
#[derive(Clone, Copy, Debug)]
pub struct Held {
    by: f32,
    turn: f32,
    now: f32,
}
impl Held {
    pub fn new(rate: Rate) -> Self {
        Self {
            by: rate.step(1.).min(1.),
            turn: 1.,
            now: 0.,
        }
    }
    #[inline(always)]
    pub fn next(&mut self, x: f32) -> f32 {
        if self.turn >= 1. {
            (self.now, self.turn) = (x, self.turn - 1.);
        }
        self.turn += self.by;
        self.now
    }
}
/// Decaying level for percussion: 1 at the start, about -60 dB at `frames`.
#[derive(Clone, Copy, Default, Debug)]
pub struct Decay {
    level: f32,
    rate: f32,
}
impl Decay {
    pub fn new(frames: f32) -> Self {
        Self {
            level: 1.,
            rate: (-6.907_755 / frames.max(1.)).xexp(),
        }
    }
    #[inline(always)]
    pub fn next(&mut self) -> f32 {
        let y = self.level;
        self.level *= self.rate;
        y
    }
    /// Numbers too small to hear are slow to work with.
    pub fn rest(&mut self) {
        if self.level < 1e-18 {
            self.level = 0.;
        }
    }
    #[cfg(test)]
    pub fn level(&self) -> f32 {
        self.level
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_table_for_a_pitch_is_found_quickly_and_exactly() {
        let near = tops().into_iter().flat_map(|x| {
            let x = x.to_bits();
            (x.saturating_sub(3)..x.saturating_add(4)).map(f32::from_bits)
        });
        let all = (0..200_000).map(|i| f32::from_bits(i * 5_300));
        for x in near.chain(all).chain([0., -1., 0.5, f32::MAX]) {
            assert_eq!(level(x), level_of(x), "{x}");
        }
    }
}
