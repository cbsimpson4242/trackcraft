// SPDX-License-Identifier: GPL-3.0-or-later
//! The second form of the crusher: a clock that can follow the notes, a gate,
//! a bend in front of the steps, and other ways to round.
use super::{deep::Form, *};
use crate::audio::sound::kit::choice;

pub(super) const CLOCKS: &[&str] = &["Rate", "Notes"];
pub(super) const SHAPES: &[&str] = &["Off", "Round", "Clip", crate::lang::twice::WAVE_FOLD, crate::lang::twice::MATHS_WRAP, "Half wave"];
pub(super) const ROUNDS: &[&str] = &["Nearest", "Down", "To zero"];
pub(in crate::audio::sound) const CLOCK: usize = 5;
pub(in crate::audio::sound) const CYCLE: usize = 6;
pub(in crate::audio::sound) const GATE: usize = 7;
pub(in crate::audio::sound) const SHAPE: usize = 8;
pub(in crate::audio::sound) const DRIVE: usize = 9;
const ROUND: usize = 10;
const DITHER: usize = 11;
/// A gate this low is open for good.
pub(in crate::audio::sound) const OPEN: f32 = -90.;

/// The highest setting of the clock takes every frame, at every rate.
pub(super) const EVERY: f32 = Rate::FILE.f32();
/// Steps of the clock in a frame, for a setting in hertz. In a first form that
/// ran slower than its clock, more than one of them are due at once.
pub(super) fn step(rate: Rate, hz: f32) -> f32 {
    match hz >= EVERY {
        true => 1.,
        false => hz / rate.f32(),
    }
}
/// Whether the clock needs the notes of the track.
pub(in crate::audio::sound) fn follows(p: &[f32]) -> bool {
    choice(p[CLOCK]) == 1
}
/// What becomes of a level, without the output gain. `noise` is in steps.
#[inline]
pub(in crate::audio::sound) fn level(p: &[f32], x: f32, noise: f32) -> f32 {
    let v = x * amp(p[DRIVE]);
    let v = match choice(p[SHAPE]) {
        0 => x,
        1 => v.xtanh(),
        2 => v.clamp(-1., 1.),
        3 => 1. - 4. * ((v * 0.25 + 0.25).rem_euclid(1.) - 0.5).abs(),
        // Past the top it goes on from the bottom, like a counter.
        4 => (v + 1.).rem_euclid(2.) - 1.,
        _ => v.max(0.),
    };
    let levels = (p[1] - 1.).xexp2();
    let v = v * levels + noise;
    let v = match choice(p[ROUND]) {
        0 => v.round(),
        1 => v.floor(),
        _ => v.trunc(),
    };
    v / levels
}

pub(super) struct Crush {
    held: [f32; 2],
    last: [f32; 2],
    clock: f32,
    seed: u32,
    envelope: f32,
    open: bool,
    gain: f32,
}
impl Crush {
    pub fn new() -> Self {
        Self {
            held: [0.; 2],
            last: [0.; 2],
            clock: 1.,
            seed: 0x9e37_79b9,
            envelope: 0.,
            open: true,
            gain: 1.,
        }
    }
    /// From -1 to 1, repeatable.
    fn roll(&mut self) -> f32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        (self.seed >> 8) as f32 / (1u32 << 23) as f32 - 1.
    }
}
impl Form for Crush {
    fn wanted(&self, p: &[f32]) -> usize {
        // How many samples a cycle has and how hard a bend is driven do nothing
        // by themselves.
        let used = follows(p)
            || p[GATE] > OPEN
            || choice(p[SHAPE]) > 0
            || choice(p[ROUND]) > 0
            || p[DITHER] > 0.;
        used as usize
    }
    fn lead(&self) -> f32 {
        0.
    }
    fn begin(&mut self, _: usize) {
        *self = Self::new();
    }
    fn tick(&mut self, _: &[f32], _: &Tick) {}
    fn run(&mut self, p: &Ramp, buf: &mut [f32], key: u8) {
        let keyed = follows(p.to) && key > 0;
        let hz = 440. * ((key as f32 - 69.) / 12.).xexp2();
        let (fall, swift) = (pole(p.rate, 20.), pole(p.rate, 1.));
        for (i, f) in buf.chunks_exact_mut(2).enumerate() {
            let x = [f[0], f[1]];
            let random = self.roll();
            let own = if keyed {
                hz * p.get(CYCLE, i) / p.rate.f32()
            } else {
                step(p.rate, p.get(2, i))
            };
            let step = own.min(1.) * (1. + p.get(3, i) * random);
            let mut y = self.held;
            if self.clock >= 1. {
                self.clock -= self.clock.floor();
                // A clock in tune has its beats between two frames, so the new
                // step gets its share of this one only.
                let late = if keyed {
                    (self.clock / step.max(1e-6)).min(1.)
                } else {
                    1.
                };
                let amount = if self.envelope > 1e-6 {
                    p.get(DITHER, i)
                } else {
                    0.
                };
                let noise = 0.5 * amount * (self.roll() + self.roll());
                for ch in 0..2 {
                    let x = match keyed {
                        true => x[ch] + (self.last[ch] - x[ch]) * late,
                        false => x[ch],
                    };
                    let new = level(p.to, x, noise);
                    y[ch] += (new - y[ch]) * late;
                    self.held[ch] = new;
                }
            }
            self.clock += step;
            self.last = x;
            let peak = x[0].abs().max(x[1].abs());
            self.envelope = peak.max(flush(self.envelope * (1. - fall)));
            let gate = p.get(GATE, i);
            let heard = 20. * self.envelope.max(1e-6).xlog10();
            if gate <= OPEN || heard >= gate {
                self.open = true;
            } else if heard < gate - 3. {
                self.open = false;
            }
            glide(&mut self.gain, self.open as u8 as f32, swift);
            let gain = self.gain * p.amp(4, i);
            (f[0], f[1]) = (y[0] * gain, y[1] * gain);
        }
    }
}
