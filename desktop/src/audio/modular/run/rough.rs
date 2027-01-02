// SPDX-License-Identifier: GPL-3.0-or-later
//! Three low-passes with a character of their own, for the patch canvas and
//! for the pair of filters: one whose resonance breaks up into fizz, one with
//! a driven way back, and one whose pass band is full of ripples.
//!
//! All run at twice the rate. What is quiet goes through as through a plain
//! filter, whose loops always lose a little, so each falls silent once nothing
//! comes in. What is loud meets a limit in every loop, so none can run away.
use super::{dsp, dsp::flush, simper, svf};
use crate::{audio::exact::Exact, session::Rate};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    Fizz,
    Grit,
    Ripple,
}
pub const MODELS: [Model; 3] = [Model::Fizz, Model::Grit, Model::Ripple];
/// Numbers that one side keeps.
pub const STATE: usize = 10;
/// Ripples below the cutoff.
const RIPPLES: usize = 4;
/// What a frame does by itself, whatever comes in.
#[derive(Clone, Copy, Debug)]
pub struct Pace {
    /// How fast the middle goes back to zero: at some two hertz.
    leak: f32,
    /// How much of a limit each frame gives to what goes round.
    firm: f32,
}
impl Pace {
    pub(super) const FILE: Self = Self {
        leak: 1.5e-4,
        firm: 1.,
    };
    pub fn at(rate: Rate) -> Self {
        Self {
            leak: rate.ease(Self::FILE.leak),
            firm: rate.step(1.),
        }
    }
}

/// Keeps a value within three of zero without bending small ones much.
#[inline(always)]
fn tame(x: f32) -> f32 {
    3. * dsp::soft(x * (1. / 3.))
}
/// The same for what goes round in a loop, where every frame limits it again.
/// The share makes that as much in the same time at any rate.
#[inline(always)]
pub(super) fn held(x: f32, firm: f32) -> f32 {
    match firm == 1. {
        true => tame(x),
        false => x + (tame(x) - x) * firm,
    }
}
/// The warped cutoff at twice the rate, from the one at the plain rate.
#[inline(always)]
pub fn doubled(g: f32) -> f32 {
    g / (1. + (1. + g * g).sqrt())
}

/// All that depends on the settings.
#[derive(Clone, Copy, Debug)]
pub struct Tune {
    model: Model,
    /// The filter at the cutoff, with its damping.
    outer: [f32; 3],
    damp: f32,
    /// Part of a one-pole filter there, and what is left of it.
    part: [f32; 2],
    /// How much goes back, how hard it is driven, and how much of it is heard.
    back: f32,
    hard: f32,
    heard: f32,
    /// The all-passes that make ripples, each with its damping.
    turns: [[f32; 4]; RIPPLES],
    /// What a frame leaves of the loop around them.
    whole: f32,
    pace: Pace,
}
impl Tune {
    /// `g` is the warped cutoff at twice the rate. Resonance goes from 0 to 1,
    /// and so does the edge, which for ripples goes from -1 to 1.
    pub fn new(model: Model, g: f32, resonance: f32, edge: f32, pace: Pace) -> Self {
        let r = resonance.clamp(0., 1.);
        let mut t = Self {
            model,
            outer: [0.; 3],
            damp: 0.,
            part: [g / (1. + g), 1. / (1. + g)],
            back: 0.,
            hard: 1.,
            heard: 0.,
            turns: [[0.; 4]; RIPPLES],
            whole: 1.,
            pace,
        };
        match model {
            Model::Fizz => {
                t.damp = 1.414 * dsp::exp2(-6. * r);
                t.hard = 1. + 5. * edge.clamp(0., 1.);
                t.heard = 0.2 + 0.4 * r;
            }
            Model::Grit => {
                // At two it would sing on its own.
                t.back = 0.4 + 1.56 * r;
                let bite = edge.clamp(0., 1.);
                t.hard = 1. + 15. * bite * bite;
                t.heard = 0.3 * bite;
            }
            Model::Ripple => {
                t.damp = 1.2;
                t.back = 0.93 * r;
                let bend = dsp::exp2(-edge.clamp(-1., 1.));
                for (m, turn) in t.turns.iter_mut().enumerate() {
                    let at = m as f32 + 0.5;
                    let place = dsp::exp2((at / RIPPLES as f32).xlog2() * bend);
                    // As wide as the way to the next one.
                    let k = bend / at;
                    let [a, b, c] = simper(g * place, k);
                    *turn = [a, b, c, k];
                    t.whole *= 1. - 2. * k * b;
                }
            }
        }
        t.outer = simper(g, t.damp);
        t
    }
    /// The way back after its drive. It never gives more than it was given.
    #[inline(always)]
    fn gnarl(&self, x: f32) -> f32 {
        let z = x * self.hard;
        // One side meets a wall, the other leans on a cushion.
        let z = if z > 0. {
            z.min(1.)
        } else {
            z / (1. - 0.5 * z)
        };
        z / self.hard
    }
    /// One frame at twice the rate.
    #[inline(always)]
    pub fn run(&self, s: &mut [f32], x: f32) -> f32 {
        match self.model {
            Model::Fizz => {
                let (band, low) = svf(s, tame(x), &self.outer);
                s[0] = held(s[0], self.pace.firm);
                s[1] = held(s[1], self.pace.firm);
                // A sine folds the resonance over as soon as it gets loud.
                let folded = dsp::sin(band * self.hard * (0.5 / std::f32::consts::PI));
                low + self.heard * folded / self.hard.sqrt()
            }
            Model::Grit => {
                let [part, rest] = self.part;
                let held = rest * (rest * s[0] - s[1]);
                let all = (x + self.back * held) / (1. - self.back * part * rest);
                let back = self.gnarl(all - x);
                let u = tame(x + back);
                let v = (u - s[0]) * part;
                let low = v + s[0];
                s[0] = flush(low + v);
                let v = (low - s[1]) * part;
                s[1] = flush(s[1] + 2. * v);
                let y = low + self.heard * back * self.hard.sqrt();
                // Both sides are bent in different ways, which moves the middle.
                s[2] = flush(s[2] + (y - s[2]) * self.pace.leak);
                y - s[2]
            }
            Model::Ripple => {
                let (chain, last) = s.split_at_mut(RIPPLES * 2);
                // What the all-passes would give without an input.
                let mut held = 0.;
                for (turn, s) in self.turns.iter().zip(chain.chunks_exact(2)) {
                    let [a, b, _, k] = *turn;
                    held = held * (1. - 2. * k * b) - 2. * k * (a * s[0] - b * s[1]);
                }
                let into = (x - self.back * held) / (1. + self.back * self.whole);
                let into = tame(into);
                let mut y = into;
                for (turn, s) in self.turns.iter().zip(chain.chunks_exact_mut(2)) {
                    y -= 2. * turn[3] * svf(s, y, &turn[..3]).0;
                }
                svf(last, into, &self.outer).1 * (1. - 0.6 * self.back)
            }
        }
    }
    /// What becomes of a quiet tone, as a complex number without the short
    /// delay of the doubled rate. `at` is its warped frequency at that rate.
    pub fn answer(&self, at: f32) -> [f32; 2] {
        let g = self.part[0] / self.part[1];
        // A band-pass and a low-pass around `g` with a damping.
        let two = |g: f32, k: f32| {
            let t = at / g;
            let (re, im) = (1. - t * t, k * t);
            let size = (re * re + im * im).max(1e-12);
            ([im * t / size, re * t / size], [re / size, -im / size])
        };
        let over = |[a, b]: [f32; 2], [c, d]: [f32; 2]| {
            let size = (c * c + d * d).max(1e-12);
            [(a * c + b * d) / size, (b * c - a * d) / size]
        };
        match self.model {
            Model::Fizz => {
                let (band, low) = two(g, self.damp);
                let by = self.heard * self.hard.sqrt();
                [low[0] + by * band[0], low[1] + by * band[1]]
            }
            Model::Grit => {
                // One pole, and the band-pass of two equal ones in the loop.
                let (band, _) = two(g, 2.);
                let t = at / g;
                let low = [1. / (1. + t * t), -t / (1. + t * t)];
                let rest = [1. - self.back * band[0], -self.back * band[1]];
                let by = self.heard * self.back * self.hard.sqrt();
                let y = over([low[0] + by * band[0], low[1] + by * band[1]], rest);
                // Without what stands still.
                let slow = self.pace.leak / 2. / at;
                over(y, [1., -slow])
            }
            Model::Ripple => {
                let mut turned = [1f32, 0.];
                for turn in &self.turns {
                    let (band, _) = two(turn[1] / turn[0], turn[3]);
                    let one = [1. - 2. * turn[3] * band[0], -2. * turn[3] * band[1]];
                    turned = [
                        turned[0] * one[0] - turned[1] * one[1],
                        turned[0] * one[1] + turned[1] * one[0],
                    ];
                }
                let loops = [1. + self.back * turned[0], self.back * turned[1]];
                let (_, low) = two(g, self.damp);
                over(low.map(|x| x * (1. - 0.6 * self.back)), loops)
            }
        }
    }
}
/// What a filter makes of a quiet tone, for the pictures.
pub fn response(model: Model, hz: f32, [cutoff, resonance, edge]: [f32; 3], rate: Rate) -> [f32; 2] {
    let tune = Tune::new(model, place(cutoff, rate.f32()), resonance, edge, Pace::at(rate));
    tune.answer(place(hz, rate.f32()))
}
/// A frequency as a warped number at twice the rate.
pub fn place(hz: f32, rate: f32) -> f32 {
    doubled(dsp::warp(hz.clamp(16., 20000.) / rate))
}

/// One of them for a single side, with the change of rate around it.
#[derive(Clone)]
pub struct Side {
    s: [f32; STATE],
    rates: dsp::Rates,
}
impl Side {
    pub fn new() -> Self {
        Self {
            s: [0.; STATE],
            rates: dsp::Rates::new(),
        }
    }
    pub fn clear(&mut self) {
        self.s = [0.; STATE];
        self.rates.reset();
    }
    #[inline]
    pub fn run(&mut self, tune: &Tune, x: f32) -> f32 {
        frame(&mut self.rates, &mut self.s, tune, x)
    }
}
/// One frame at the plain rate.
#[inline(always)]
pub fn frame(rates: &mut dsp::Rates, s: &mut [f32], tune: &Tune, x: f32) -> f32 {
    let mut raw = [0.; 2];
    rates.up(x, &mut raw);
    for y in &mut raw {
        *y = tune.run(s, *y);
    }
    rates.down(&raw)
}

impl super::Work<'_> {
    pub(super) fn rough(&mut self, io: &super::Io, out: &mut [super::Buf], model: Model) {
        let (p, x) = (self.p, io.x);
        let s = &mut self.cells[io.slot].s;
        let rates = &mut self.fast[io.slot * 2..][..2];
        let g = super::filters::corners(io, p[0], 1);
        let mut last = [f32::NAN; 3];
        let mut tune = None;
        for i in io.a..io.b {
            let now = [g[i], p[1] + x[2][0][i], p[3] + x[3][0][i]];
            let tune = match &mut tune {
                Some(tune) if now == last => tune,
                old => {
                    last = now;
                    old.insert(Tune::new(model, doubled(now[0]), now[1], now[2], self.fixed.pace))
                }
            };
            for ch in 0..io.chans {
                out[ch][i] = frame(&mut rates[ch], &mut s[ch], tune, x[0][ch][i] * p[2]);
            }
        }
    }
}
