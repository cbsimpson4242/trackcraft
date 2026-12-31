// SPDX-License-Identifier: GPL-3.0-or-later
//! Further forms of the chorus, the flanger and the phaser: other characters,
//! a place held by hand, sweeps that rise or fall without end, and vowels.
use super::{deep::Form, *};
use crate::audio::sound::kit::choice;

pub(super) const CHORUS: &[&str] = &["Modern", "Ensemble", "Vintage", "Drift"];
pub(super) const FLANGER: &[&str] = &["Studio", "Through zero", "Jet", "Glass"];
pub(super) const PHASER: &[&str] = &["Even", "Soft four", "Lamp", "Deep twelve"];
pub(super) const SWEEPS: &[&str] = &["Wave", "Held", "Rising", "Falling"];
pub(super) const VOWELS: &[&str] = &["Wave", "Held", "Rising", "Falling", "Vowels"];
pub(in crate::audio::sound) const HELD: usize = 1;
const FALLING: usize = 3;
pub(in crate::audio::sound) const VOWEL: usize = 4;
pub(in crate::audio::sound) fn endless(sweep: usize) -> bool {
    (2..=FALLING).contains(&sweep)
}
/// Voices of an endless chorus, each at another place of the sweep. They fade in
/// at one end and out at the other, so that the seam is never heard.
const LANES: usize = 4;

/// Where character, sweep and position are.
pub(in crate::audio::sound) fn places(kind: Kind) -> [usize; 3] {
    let at = kind.first();
    [at, at + 1, at + 2]
}
fn of(kind: Kind, p: &[f32]) -> (usize, usize) {
    let [character, sweep, _] = places(kind);
    (choice(p[character]).min(3), choice(p[sweep]).min(VOWEL))
}

/// Shapes of the slow movement, from -1 to 1 over a turn.
#[derive(Clone, Copy, PartialEq)]
pub(in crate::audio::sound) enum Shape {
    Sine,
    Triangle,
    /// Quick up and slow down, as a small lamp gets bright and dim.
    Lamp,
    /// Three slow waves that never meet again.
    Wander,
}
impl Shape {
    fn of(kind: Kind, character: usize) -> Self {
        match (kind, character) {
            (Kind::Chorus, 2) | (Kind::Flanger, 2) | (Kind::Phaser, 1) => Self::Triangle,
            (Kind::Flanger, 3) | (Kind::Phaser, 2) => Self::Lamp,
            (Kind::Chorus, 3) => Self::Wander,
            _ => Self::Sine,
        }
    }
    /// `turns` are three phases with nothing in common.
    fn at(self, turns: [f64; 3], offset: f32) -> f32 {
        let one = (turns[0] as f32 + offset).rem_euclid(1.);
        match self {
            Self::Sine => (TAU * one).xsin(),
            Self::Triangle => 1. - 4. * ((one + 0.25).fract() - 0.5).abs(),
            Self::Lamp => {
                let bent = if one < 0.3 {
                    one / 0.6
                } else {
                    0.5 + (one - 0.3) / 1.4
                };
                -(TAU * bent).xcos()
            }
            Self::Wander => {
                let more = |i: usize, k: f32| (TAU * (turns[i] as f32 + offset * k)).xsin();
                0.45 * (TAU * one).xsin() + 0.35 * more(1, 3.) + 0.2 * more(2, 7.)
            }
        }
    }
}
/// The movement of a device as curves over its turns, for the picture: both
/// sides, or every copy of an endless one.
pub(in crate::audio::sound) fn movement(kind: Kind, p: &[f32], side: f32) -> Vec<Movement> {
    let (character, sweep) = of(kind, p);
    let shape = Shape::of(kind, character);
    let place = p[places(kind)[2]];
    match sweep {
        HELD => vec![Movement::Still(place)],
        2 | FALLING => {
            let up = if sweep == FALLING { -1. } else { 1. };
            let lanes = 0..LANES;
            lanes
                .map(|i| Movement::Endless(up, i as f32 / LANES as f32))
                .collect()
        }
        _ => vec![Movement::Wave(shape, 0.), Movement::Wave(shape, side)],
    }
}
pub(in crate::audio::sound) enum Movement {
    Still(f32),
    Wave(Shape, f32),
    Endless(f32, f32),
}
impl Movement {
    pub fn at(&self, t: f32) -> f32 {
        let turns = [1., 0.618, 0.367].map(|r| t as f64 * r);
        match self {
            Self::Still(v) => *v,
            Self::Wave(shape, offset) => shape.at(turns, *offset),
            Self::Endless(up, offset) => up * (2. * (t + offset).fract() - 1.),
        }
    }
}

/// Gain of the vowels.
const LOUD: f32 = 1.8;
/// Formants of oo, oh, ah, eh and ee, in hertz.
const SPOKEN: [[f32; 3]; 5] = [
    [320., 800., 2240.],
    [480., 880., 2500.],
    [780., 1150., 2700.],
    [560., 1800., 2550.],
    [290., 2250., 3000.],
];
/// Frequencies of the phaser's stages over its centre. None are all alike.
fn spread(character: usize) -> Option<&'static [f32]> {
    match character {
        1 => Some(&[0.6, 0.85, 1.2, 1.7]),
        2 => Some(&[0.15, 0.6, 1.8, 6.]),
        3 => Some(&[
            0.7, 0.75, 0.8, 0.85, 0.9, 0.96, 1.04, 1.1, 1.17, 1.25, 1.33, 1.43,
        ]),
        _ => None,
    }
}
fn stages(rate: Rate, hz: f32) -> f32 {
    let g = (PI * hz.clamp(10., rate.f32() * 0.45) / rate.f32()).xtan();
    (g - 1.) / (g + 1.)
}

pub(super) struct Swirl {
    kind: Kind,
    character: usize,
    sweep: usize,
    line: Delay,
    turns: [f64; 3],
    steps: [f64; 3],
    lag: [f32; LANES * 2],
    cells: [[f32; STAGES]; 2],
    last: [f32; 2],
    /// Turn every partial by the same angle, for the endless sweeps.
    nets: Box<[Hilbert; 2]>,
    /// One pole for each side of what is heard, or of what goes round.
    tone: [f32; 2],
    formants: [[[f32; 2]; 2]; 3],
    fresh: bool,
    rate: Rate,
}
impl Swirl {
    pub fn new(kind: Kind, rate: Rate) -> Self {
        let line = if kind == Kind::Phaser { 1 } else { 100 };
        Self {
            kind,
            character: 0,
            sweep: 0,
            line: Delay::new(line * rate.usize() / 1000 + 8),
            turns: [0.; 3],
            steps: [0.; 3],
            lag: [0.; LANES * 2],
            cells: [[0.; STAGES]; 2],
            last: [0.; 2],
            nets: Box::new([Hilbert::new(rate); 2]),
            tone: [0.; 2],
            formants: [[[0.; 2]; 2]; 3],
            fresh: true,
            rate,
        }
    }
    /// Place and level of copy `v` of `n`.
    #[inline]
    fn sweep(&mut self, v: usize, n: usize, ch: usize, side: f32, hold: f32) -> (f32, f32) {
        let slot = v * 2 + ch;
        let rate = if self.fresh { 1. } else { pole(self.rate, 3.) };
        match self.sweep {
            HELD => {
                // Several voices stand a little apart from each other.
                let apart = if n > 1 {
                    (v as f32 / (n - 1) as f32 - 0.5) * 0.6
                } else {
                    0.
                };
                (glide(&mut self.lag[slot], hold + apart, rate), 1.)
            }
            2 | FALLING => {
                let at = (self.turns[0] as f32 + (v as f32 + side * ch as f32) / n as f32).fract();
                let up = if self.sweep == FALLING { -1. } else { 1. };
                (up * (2. * at - 1.), 2. * (PI * at).xsin().powi(2))
            }
            _ => {
                let shape = Shape::of(self.kind, self.character);
                let offset = v as f32 / n as f32 + side * ch as f32;
                let at = shape.at(self.turns, offset);
                (glide(&mut self.lag[slot], at, rate), 1.)
            }
        }
    }
    fn endless(&self) -> bool {
        endless(self.sweep)
    }
    /// Turning a copy round and round moves the notches it makes with the
    /// untouched sound in one direction for good.
    #[inline]
    fn turned(&mut self, y: f32, ch: usize, side: f32) -> f32 {
        let up = if self.sweep == FALLING { -1. } else { 1. };
        let [a, b] = self.nets[ch].run(y);
        let turn = self.turns[0] as f32 + side * ch as f32;
        let (sin, cos) = (TAU * turn * up).xsin_cos();
        a * cos - b * sin
    }
    fn chorus(&mut self, p: &Ramp, i: usize, x: [f32; 2]) -> [f32; 2] {
        let hold = p.get(places(self.kind)[2], i);
        let (depth, delay, stereo) = (p.get(2, i), p.get(3, i), p.get(5, i));
        // Voices, their share of the delay, how far they move in milliseconds,
        // how far the sides are apart and where the treble ends.
        let (count, short, far, apart, top) = match self.character {
            1 => (3., 0.6, 2.2, 1. / 6., 20_000.),
            2 => (1., 0.35, 2.2, 0.5, 6500.),
            3 => (4., 1.3, 7., 0.37, 14_000.),
            _ => (p.get(4, i), 1., 4.5, 0.25, 20_000.),
        };
        let count = if self.endless() { LANES as f32 } else { count };
        let voices = count.ceil() as usize;
        let around = if self.character == 0 { VOICES } else { voices };
        let around = if self.sweep == HELD { voices } else { around };
        let mut y = [0.; 2];
        for (ch, y) in y.iter_mut().enumerate() {
            for v in 0..voices {
                let (at, level) = self.sweep(v, around, ch, stereo * apart, hold);
                // A shorter delay is a higher pitch.
                let at = if self.endless() { -at } else { at };
                let mut ms = delay * short + far * depth * at;
                if self.character == 1 && self.sweep == 0 {
                    // Strings tremble quickly on top of the slow movement.
                    let quick = TAU * (self.turns[2] as f32 + v as f32 / 3.);
                    ms += 0.22 * depth * quick.xsin();
                }
                let own = (count - v as f32).clamp(0., 1.);
                let mut pan = 1.;
                if self.character == 3 {
                    // Neighbours lean to different sides.
                    let side = if (v + ch) % 2 == 0 { 1. } else { -1. };
                    pan = 1. + 0.7 * stereo * side;
                }
                let read = self.line.read(ms.max(0.1) * self.rate.f32() / 1000., ch);
                *y += read * own * level * pan / count;
            }
        }
        self.line.write(x);
        self.dull(y, top)
    }
    fn dull(&mut self, y: [f32; 2], hz: f32) -> [f32; 2] {
        if hz >= 20_000. {
            return y;
        }
        let g = 1. - (-TAU * hz / self.rate.f32()).xexp();
        [0, 1].map(|ch| {
            self.tone[ch] = flush(self.tone[ch] + (y[ch] - self.tone[ch]) * g);
            self.tone[ch]
        })
    }
    fn flanger(&mut self, p: &Ramp, i: usize, x: [f32; 2]) -> [f32; 2] {
        let hold = p.get(places(self.kind)[2], i);
        let (depth, delay, back) = (p.get(2, i), p.get(3, i), p.get(4, i));
        let side = p.get(5, i) * 0.5;
        let endless = self.endless();
        // Turning is not quite exact at the edges, so less may go round.
        let back = if endless { back * 0.7 } else { back };
        let level = (1. - back.abs()).sqrt();
        let mut y = [0f32; 2];
        for (ch, y) in y.iter_mut().enumerate() {
            let at = match endless {
                true => 0.,
                false => self.sweep(0, 1, ch, side, hold).0,
            };
            let ms = match self.character {
                1 if endless => delay * 2.,
                // From nothing to twice the delay, across the fixed one.
                1 => delay * (1. + depth * at),
                2 => delay * 1.5 * (2. * depth * at).xexp2(),
                3 => delay * 0.4 * (1.2 * depth * at).xexp2(),
                _ => delay * (1. + 0.9 * depth * at),
            };
            let d = ms.min(48.) * self.rate.f32() / 1000. + if self.character == 1 { 2. } else { 0. };
            *y = self.line.read(d, ch);
            if self.character == 3 {
                // The octave of the comb, turned over.
                *y = (*y - 0.5 * self.line.read(d * 2., ch)) * 0.8;
            }
            if endless {
                *y = self.turned(*y, ch, side);
            }
        }
        let mut round = y;
        match self.character {
            2 => round = [-y[1], -y[0]],
            3 => {
                // Only the treble goes round.
                let low = self.dull(y, 900.);
                round = [y[0] - low[0], y[1] - low[1]];
            }
            _ => {}
        }
        if self.character == 1 {
            // The still copy, which the moving one passes.
            let d = delay * self.rate.f32() / 1000. + 2.;
            y = [0, 1].map(|ch| (y[ch] + self.line.read(d, ch)) * 0.5);
        }
        self.line.write([0, 1].map(|ch| x[ch] + round[ch] * back));
        y.map(|y| y * level)
    }
    fn phaser(&mut self, p: &Ramp, i: usize, x: [f32; 2]) -> [f32; 2] {
        let hold = p.get(places(self.kind)[2], i);
        let (centre, depth, back) = (p.get(4, i), p.get(5, i), p.get(7, i));
        let side = p.get(8, i) * 0.5;
        if self.sweep == VOWEL {
            return self.vowel(x, centre, depth, back, side);
        }
        let endless = self.endless();
        let back = if endless { back * 0.7 } else { back };
        let ratios = spread(self.character);
        let count = match ratios {
            Some(r) => r.len(),
            None => ((p.get(6, i) / 2.).round() as usize * 2).clamp(2, STAGES),
        };
        // Where the feedback is taken, how much of it, and its level.
        let (tap, back) = match self.character {
            1 => (count, back * 0.6),
            2 => (count, back * 0.3),
            3 => (8, back),
            _ => (count, back),
        };
        let level = (1. - back.abs()).sqrt();
        let mut out = [0f32; 2];
        for ch in 0..2 {
            let at = match endless {
                true => 0.,
                false => self.sweep(0, 1, ch, side, hold).0,
            };
            let hz = centre * (2. * depth * at).xexp2();
            let mut y = self.last[ch] * back;
            if self.character == 1 {
                y = y.xtanh();
            }
            y = (x[ch] + y).clamp(-RAIL, RAIL);
            let mut c = stages(self.rate, hz);
            for n in 0..count {
                if let Some(r) = ratios {
                    c = stages(self.rate, hz * r[n]);
                }
                let z = &mut self.cells[ch][n];
                let next = c * y + *z;
                *z = flush(y - c * next);
                y = next;
                if n + 1 == tap {
                    self.last[ch] = y;
                }
            }
            if endless {
                y = self.turned(y, ch, side);
                self.last[ch] = y;
            }
            let dim = if self.character == 2 && !endless {
                // The lamp dims a little of the sound as well.
                1. - 0.2 * depth * (0.5 - 0.5 * at)
            } else {
                1.
            };
            out[ch] = y * dim * level;
        }
        out
    }
    /// Three stages that turn the wave right round at a formant each. Against
    /// the untouched sound, upside down, that makes a peak at every one.
    fn vowel(&mut self, x: [f32; 2], centre: f32, depth: f32, back: f32, side: f32) -> [f32; 2] {
        let mut y = x;
        for (ch, y) in y.iter_mut().enumerate() {
            let (at, _) = self.sweep(0, 1, ch, side, 0.);
            let at = (2. + 2. * depth * at).clamp(0., 3.999);
            let (n, t) = (at as usize, at.fract());
            for (k, state) in self.formants.iter_mut().enumerate() {
                let (a, b) = (SPOKEN[n][k].xln(), SPOKEN[n + 1][k].xln());
                let hz = (a + (b - a) * t).xexp() * centre / 800.;
                let (sin, cos) = (TAU * hz.clamp(60., 18_000.) / self.rate.f32()).xsin_cos();
                let wide = sin / (2. * (3. + 7. * back.abs()));
                let top = 1. / (1. + wide);
                let (b0, b1) = ((1. - wide) * top, -2. * cos * top);
                let s = &mut state[ch];
                let out = b0 * *y + s[0];
                s[0] = flush(b1 * *y - b1 * out + s[1]);
                s[1] = flush(*y - b0 * out);
                *y = out;
            }
            // Louder than what it is taken from, as the peaks are all that stays.
            *y = (LOUD - 1.) * x[ch] - LOUD * *y;
        }
        y
    }
}
impl Form for Swirl {
    fn wanted(&self, p: &[f32]) -> usize {
        let (character, sweep) = of(self.kind, p);
        character + 4 * sweep
    }
    fn lead(&self) -> f32 {
        match self.kind {
            Kind::Phaser => 0.,
            Kind::Flanger => 50.,
            _ => 65.,
        }
    }
    fn begin(&mut self, form: usize) {
        (self.character, self.sweep) = (form % 4, form / 4);
        self.line.data.fill([0.; 2]);
        self.cells = [[0.; STAGES]; 2];
        self.last = [0.; 2];
        self.nets.iter_mut().for_each(Hilbert::clear);
        self.tone = [0.; 2];
        self.formants = [[[0.; 2]; 2]; 3];
        self.fresh = true;
    }
    fn tick(&mut self, p: &[f32], t: &Tick) {
        let rate = t.rate.f64();
        let beats = (self.kind == Kind::Phaser).then(|| synced(p)).flatten();
        let step = match beats {
            Some(beats) => t.bpm / (60. * rate * beats as f64),
            None => p[1] as f64 / rate,
        };
        // Strings tremble nine times as fast, and what wanders goes slower.
        let quick = if self.character == 1 { 9.3 } else { 0.367 };
        self.steps = [step, step * 0.618, step * quick];
        let from = if beats.is_some() { t.origin } else { 0. };
        if beats.is_some() || t.jumped || self.fresh {
            self.turns = self
                .steps
                .map(|s| ((t.frame as f64 + from) * s).rem_euclid(1.));
        }
    }
    fn run(&mut self, p: &Ramp, buf: &mut [f32], _: u8) {
        for (i, f) in buf.chunks_exact_mut(2).enumerate() {
            let x = [f[0], f[1]];
            let y = match self.kind {
                Kind::Chorus => self.chorus(p, i, x),
                Kind::Flanger => self.flanger(p, i, x),
                _ => self.phaser(p, i, x),
            };
            (f[0], f[1]) = (y[0], y[1]);
            for (turn, step) in self.turns.iter_mut().zip(self.steps) {
                *turn = (*turn + step).rem_euclid(1.);
            }
            self.fresh = false;
        }
    }
}
