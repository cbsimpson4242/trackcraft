// SPDX-License-Identifier: GPL-3.0-or-later
//! Shapers, second part.
use super::{curve::*, *};
use std::f32::consts::LOG2_10;

/// Two diodes in both directions, as current for voltage: `LEAK` times the
/// hyperbolic sine of the voltage over `KNEE`.
const LEAK: f32 = 0.01;
const KNEE: f32 = 0.25;
/// Solves v + g (v + LEAK sinh(v / KNEE)) = rhs. Both bounds that start it lie
/// beyond the answer, from where each step comes closer and none goes past it.
#[inline(always)]
fn diodes(rhs: f32, g: f32) -> f32 {
    let r = rhs.abs();
    let line = r / (1. + g);
    let mut v = line;
    if line > 2. * KNEE {
        let z = r / (g * LEAK);
        v = line.min(KNEE * (z + (z * z + 1.).sqrt()).ln());
    }
    for _ in 0..2 {
        let e = dsp::exp(v / KNEE);
        let (sinh, cosh) = (0.5 * (e - 1. / e), 0.5 * (e + 1. / e));
        let miss = v + g * (v + LEAK * sinh) - r;
        // Halley's step, which looks at the bend as well.
        let slope = 1. + g * (1. + LEAK / KNEE * cosh);
        let bend = g * (LEAK / KNEE / KNEE) * sinh;
        v -= 2. * miss * slope / (2. * slope * slope - miss * bend);
    }
    v.max(0.).copysign(rhs)
}
/// Factor for so much of a drive input, at most 60 dB either way.
#[inline(always)]
fn boost(x: f32, db: f32) -> f32 {
    exp2((x * db).clamp(-60., 60.) * (LOG2_10 / 20.))
}
/// One of five drives, `d` from 0 to 1. All of them keep silence silent.
#[inline(always)]
fn colour(kind: u8, x: f32, d: f32) -> f32 {
    let g = exp2(6. * d);
    match kind {
        0 => {
            let v = x * g;
            // Straight for longer than a tangent, then round.
            v / (1. + v * v * v.abs().sqrt()).powf(0.4)
        }
        1 => {
            let v = x * g;
            tanh(v + 0.8 * v * v * v)
        }
        2 => {
            // The angle grows fast for small levels and turns back for large.
            let v = (x * g * 1.5).atan();
            dsp::sin(v * (1. + 1.5 * d) / TAU)
        }
        3 => {
            let v = x * g;
            dsp::sin(v * (2.4 / TAU)) / (1. + 0.12 * v * v).sqrt()
        }
        _ => {
            let fold = |v: f32| 1. - 4. * (fract(v * 0.25 + 0.25) - 0.5).abs();
            let v = x * g;
            fold(v + 0.6 * d * fold(2.7 * v))
        }
    }
}

impl Proc {
    pub(super) fn bend(&mut self, io: &Io, out: &mut [Buf]) {
        let r = io.a..io.b;
        let x = io.x;
        let p = &self.p;
        let c = &mut self.cells[io.slot];
        match self.kind {
            Kind::DiodeClip => {
                let g = warp(p[2] / io.rate);
                for i in r {
                    let gain = if io.on & 2 != 0 {
                        p[0] * boost(x[1][0][i], 48.)
                    } else {
                        p[0]
                    };
                    let bias = p[1] + x[2][0][i];
                    if c.moved([bias, 0., 0.]) {
                        // Where a steady bias alone would leave it.
                        c.k[0] = if bias == 0. {
                            0.
                        } else {
                            diodes(bias * 1e6, 1e6)
                        };
                    }
                    for ch in 0..io.chans {
                        let dry = x[0][ch][i];
                        let u = dry * gain + bias;
                        let v = diodes(c.s[ch][0] + g * u, g);
                        // The current in the capacitor follows from both.
                        c.s[ch][0] = flush(2. * v - c.s[ch][0]);
                        let y = (v - c.k[0]) * p[3];
                        out[ch][i] = dry + (y - dry) * p[4];
                    }
                }
            }
            Kind::Halves => three(io, out, |x, up, down| {
                if x > 0. {
                    x * (p[0] + up)
                } else {
                    x * (p[1] + down)
                }
            }),
            Kind::Knees => {
                // Tops and floors as levels.
                let (loud, quiet) = (p[1], p[3].min(p[1]));
                let room = (1. - loud).max(1e-3);
                let skew = |amount: f32, skew: f32, up: bool| {
                    let by = if up { skew } else { -skew };
                    amount * (1. + by).min(1.)
                };
                let sides = [true, false].map(|up| {
                    let low = skew(p[4], p[6], up);
                    (
                        skew(p[2], p[5], up),
                        if low > 0. { -0.8 * low } else { -3. * low },
                    )
                });
                let moves = io.on & 2 != 0;
                for ch in 0..io.chans {
                    for i in r.clone() {
                        let dry = x[0][ch][i];
                        let gain = if moves {
                            p[0] * boost(x[1][0][i], 48.)
                        } else {
                            p[0]
                        };
                        let a = (dry * gain).abs();
                        let (top, low) = sides[usize::from(dry < 0.)];
                        let y = if a > loud {
                            let round = loud + room * tanh((a - loud) / room);
                            a + (round - a) * top
                        } else if a < quiet && a > 0. && low != 0. {
                            quiet * exp2((1. + low) * (a / quiet).log2())
                        } else {
                            a
                        };
                        out[ch][i] = dry + (y.copysign(dry) - dry) * p[7];
                    }
                }
            }
            _ => {
                let drawn = self.kind == Kind::DrawnShape;
                let Space::Fast(fast) = &mut self.space else {
                    return;
                };
                let rates = &mut fast[io.slot];
                let curve = drawn.then(|| Curve::new(&p[4..]));
                let below = p[1] as u8;
                let rest = curve.map_or(0., |c| match below {
                    0 => c.read(0.5),
                    _ => c.read(0.),
                });
                let (smooth, mix) = if drawn {
                    (p[2] > 0., p[3])
                } else {
                    (p[2] > 0., p[4])
                };
                let moves = io.on & 2 != 0;
                for i in r {
                    let more = if moves { x[1][0][i] } else { 0. };
                    let gain = if drawn && moves {
                        p[0] * boost(more, 24.)
                    } else {
                        p[0]
                    };
                    let shape = |dry: f32| {
                        let y = match &curve {
                            Some(c) => {
                                let v = dry * gain;
                                match below {
                                    0 => c.read((v * 0.5 + 0.5).clamp(0., 1.)) - rest,
                                    1 => (c.read(v.abs().min(1.)) - rest) * v.signum(),
                                    _ => c.read(v.clamp(0., 1.)) - rest,
                                }
                            }
                            None => colour(p[0] as u8, dry, (p[1] + more).clamp(0., 1.)) * p[3],
                        };
                        dry + (y - dry) * mix
                    };
                    for ch in 0..io.chans {
                        let dry = x[0][ch][i];
                        out[ch][i] = if smooth {
                            let mut raw = [0.; 4];
                            rates[ch].up(dry, &mut raw);
                            rates[ch].down(&raw.map(shape))
                        } else {
                            shape(dry)
                        };
                    }
                }
            }
        }
    }
}
