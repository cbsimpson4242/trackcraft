// SPDX-License-Identifier: GPL-3.0-or-later
//! Mixing, levels and displays, second part.
use super::*;

/// One of several places in a row, and how far it is to the next one.
#[inline(always)]
fn row(count: usize, at: f32, round: bool) -> (usize, usize, f32) {
    if round {
        let y = fract(at) * count as f32;
        let n = (y as usize).min(count - 1);
        (n, (n + 1) % count, y - n as f32)
    } else {
        let y = at.clamp(0., 1.) * (count - 1) as f32;
        let n = (y as usize).min(count - 2);
        (n, n + 1, y - n as f32)
    }
}
/// Gains on both sides of a fade.
#[inline(always)]
fn fade(t: f32, even: bool) -> (f32, f32) {
    if even {
        (dsp::sin(0.25 - t * 0.25), dsp::sin(t * 0.25))
    } else {
        (1. - t, t)
    }
}
/// Bends 0 to 1 early for positive values and late for negative ones.
#[inline(always)]
fn bow(x: f32, bend: f32) -> f32 {
    x.xpowf(exp2(-3. * bend.clamp(-1., 1.)))
}
/// One of the two halves of a sound at a crossover of 24 dB an octave.
#[inline(always)]
fn half(s: &mut [f32], x: f32, a: &[f32; 3]) -> (f32, f32) {
    const K: f32 = std::f32::consts::SQRT_2;
    let (band, low) = svf(&mut s[..2], x, a);
    let high = x - K * band - low;
    let low = svf(&mut s[2..4], low, a).1;
    let (band, rest) = svf(&mut s[4..6], high, a);
    (low, high - K * band - rest)
}

impl Work<'_> {
    pub(super) fn mix(&mut self, io: &Io, out: &mut [Buf]) {
        let r = io.a..io.b;
        let x = io.x;
        let p = &self.p;
        let c = &mut self.cells[io.slot];
        match self.kind {
            // -------------------------------------------------- mixing
            Kind::TwoBands => {
                let g = filters::corners(io, p[0], 1);
                for i in r {
                    let a = simper(g[i], std::f32::consts::SQRT_2);
                    for ch in 0..io.chans {
                        let (low, high) = half(&mut c.s[ch], x[0][ch][i], &a);
                        (out[ch][i], out[2 + ch][i]) = (low, high);
                    }
                }
            }
            Kind::ThreeBands => {
                const K: f32 = std::f32::consts::SQRT_2;
                let one = filters::corners(io, p[0], 1);
                let two = filters::corners(io, p[1], 2);
                for i in r {
                    let a = simper(one[i].min(two[i]), K);
                    let b = simper(one[i].max(two[i]), K);
                    for ch in 0..io.chans {
                        let s = &mut c.s[ch];
                        let (low, rest) = half(&mut s[..6], x[0][ch][i], &a);
                        let (mid, high) = half(&mut s[6..12], rest, &b);
                        // The upper split turns the phase of what passes it, so
                        // the low band is turned as well.
                        let (band, _) = svf(&mut s[12..14], low, &b);
                        out[ch][i] = low - 2. * K * band;
                        out[2 + ch][i] = mid;
                        out[4 + ch][i] = high;
                    }
                }
            }
            Kind::ScanIn => {
                let (count, round, even) = (p[0] as usize, p[2] > 0., p[3] > 0.);
                for i in r {
                    let (a, b, t) = row(count, p[1] + x[8][0][i], round);
                    let (ga, gb) = fade(t, even);
                    for ch in 0..io.chans {
                        out[ch][i] = x[a][ch][i] * ga + x[b][ch][i] * gb;
                    }
                }
            }
            Kind::ScanOut => {
                let (count, round, even) = (p[0] as usize, p[2] > 0., p[3] > 0.);
                for y in out.iter_mut() {
                    y[r.clone()].fill(0.);
                }
                for i in r {
                    let (a, b, t) = row(count, p[1] + x[1][0][i], round);
                    let (ga, gb) = fade(t, even);
                    for ch in 0..io.chans {
                        out[a * 2 + ch][i] = x[0][ch][i] * ga;
                        out[b * 2 + ch][i] += x[0][ch][i] * gb;
                    }
                }
            }
            Kind::SideGains => {
                for ch in 0..2 {
                    for i in r.clone() {
                        out[ch][i] = x[0][ch][i] * (p[ch] + x[1 + ch][0][i]).max(0.);
                    }
                }
            }
            Kind::StackMix => {
                let (copy, copies) = (io.lane.copy.min(7), io.lane.copies.min(8));
                let state = |k: usize| p[16 + k] as u8;
                let alone = (0..copies).any(|k| state(k) == 2);
                let on = if alone {
                    state(copy) == 2
                } else {
                    state(copy) == 0
                };
                let pan = p[8 + copy];
                let gain = if on { p[copy] } else { 0. };
                for ch in 0..2 {
                    let side = if ch > 0 { 1. + pan } else { 1. - pan };
                    let to = gain * side.min(1.);
                    for i in r.clone() {
                        c.hold[ch] = glide(c.hold[ch], to, c.attack, io);
                        out[ch][i] = x[0][ch][i] * c.hold[ch];
                    }
                }
                c.attack = true;
            }
            Kind::StackGate => {
                let copy = io.lane.copy.min(7);
                for i in r {
                    let open = if io.on & 2 != 0 {
                        x[1][0][i].round() == copy as f32 + 1.
                    } else {
                        p[copy] == 0.
                    };
                    c.level = glide(c.level, gate(open), c.attack, io);
                    c.attack = true;
                    for ch in 0..io.chans {
                        out[ch][i] = x[0][ch][i] * c.level;
                    }
                    out[2][i] = gate(open);
                }
            }
            Kind::Flatten => {
                for ch in 0..io.chans {
                    out[ch][r.clone()].copy_from_slice(&x[0][ch][r.clone()]);
                }
                // Counted by the engine, which knows the voices.
                out[2][r.clone()].copy_from_slice(&x[1][0][r]);
            }
            Kind::OnSwitch => {
                let step = 1. / p[1].max(1.);
                for i in r {
                    if c.opened(x[1][0][i]) {
                        c.n[0] ^= 1;
                    }
                    let to = gate((p[0] == 0.) != (c.n[0] == 1));
                    c.level = if c.attack {
                        c.level + (to - c.level).clamp(-step, step)
                    } else {
                        to
                    };
                    c.attack = true;
                    for ch in 0..io.chans {
                        out[ch][i] = x[0][ch][i] * c.level;
                    }
                }
            }

            // --------------------------------------------------- level
            Kind::DbValue => flat(io, out, p[0]),
            Kind::VeloGain => {
                let v = io.lane.velocity.xpowf(exp2(-2. * p[1]));
                let gain = 1. - p[0] + p[0] * v;
                one(io, out, |x| x * gain);
            }
            Kind::Average => {
                let Space::Tape(tape) = &mut *self.space else {
                    return;
                };
                let len = tape.len;
                let most = (p[0].round() as i32).clamp(1, len as i32 - 2);
                let power = p[1] > 0.;
                let mut at = c.n[0] as usize;
                let line = tape.line(io.slot, (at + io.b - io.a - 1).min(len - 1));
                for i in r {
                    let mut quiet = true;
                    for ch in 0..io.chans {
                        let y = x[0][ch][i];
                        let y = flush(if power { y * y } else { y });
                        quiet &= y == 0.;
                        line[at][ch] = y;
                        c.d[ch] += y as f64;
                    }
                    c.n[1] += 1;
                    // A longer stretch fills up; a shorter one lets go of what
                    // is too old, a few frames at a time.
                    for _ in 0..16 {
                        if c.n[1] <= most {
                            break;
                        }
                        c.n[1] -= 1;
                        let old = line[(at + len - c.n[1] as usize) & (len - 1)];
                        for ch in 0..io.chans {
                            c.d[ch] -= old[ch] as f64;
                        }
                    }
                    c.n[2] = if quiet { c.n[2].saturating_add(1) } else { 0 };
                    if c.n[2] >= c.n[1] {
                        // Nothing is left but what rounding made.
                        c.d = [0.; 4];
                    }
                    for ch in 0..io.chans {
                        let y = (c.d[ch] / most as f64) as f32;
                        out[ch][i] = if power { y.max(0.).sqrt() } else { y };
                    }
                    at = (at + 1) & (len - 1);
                }
                c.n[0] = at as i32;
            }
            Kind::Bender => {
                let ways = p[1] > 0.;
                two(io, out, |x, b| {
                    if ways {
                        bow(x.abs(), p[0] + b).copysign(x)
                    } else {
                        bow(x.max(0.), p[0] + b)
                    }
                });
            }
            Kind::SCurve => {
                let ways = p[1] > 0.;
                two(io, out, |x, b| {
                    let power = exp2(2.5 * (p[0] + b).clamp(-1., 1.));
                    let v = if ways { x } else { 2. * x - 1. }.clamp(-1., 1.);
                    let v = v.abs().xpowf(power).copysign(v);
                    if ways {
                        v
                    } else {
                        0.5 + 0.5 * v
                    }
                });
            }
            Kind::DbRange => {
                let (from, to) = (p[0].xlog2(), p[1].xlog2());
                one(io, out, |x| exp2(from + (to - from) * x.clamp(0., 1.)));
            }
            Kind::PeakHold => {
                let k = reach(p[1]);
                let wait = p[0].round() as i32;
                let size = p[2] > 0.;
                for i in r {
                    let clear = x[1][0][i] > GATE;
                    for ch in 0..io.chans {
                        let v = x[0][ch][i];
                        let v = if size { v.abs() } else { v };
                        let left = &mut c.n[ch];
                        if v >= c.hold[ch] || clear || (!c.attack) {
                            (c.hold[ch], *left) = (v, wait);
                        } else if *left > 0 {
                            *left -= 1;
                        } else {
                            c.hold[ch] = flush(c.hold[ch] + (v - c.hold[ch]) * k);
                        }
                        out[ch][i] = c.hold[ch];
                    }
                    c.attack = true;
                }
            }
            Kind::ShiftLine => {
                let length = p[0] as usize;
                let round = p[1] > 0.;
                for i in r {
                    let clear = x[2][0][i] > GATE;
                    let on = c.opened(x[1][0][i]);
                    for ch in 0..io.chans {
                        let s = &mut c.s[ch];
                        if clear {
                            s[..8].fill(0.);
                        } else if on {
                            let back = if round { s[length - 1] } else { 0. };
                            s.copy_within(0..7, 1);
                            s[0] = flush(x[0][ch][i] + back);
                        }
                        for k in 0..8 {
                            out[k * 2 + ch][i] = if k < length { s[k] } else { 0. };
                        }
                    }
                }
            }
            Kind::Polarity if p[0] > 0. => one(io, out, |x| x * 2. - 1.),
            Kind::Polarity => one(io, out, |x| (x + 1.) * 0.5),

            // ------------------------------------------------ displays
            Kind::Pad => {
                let k = reach(p[3]);
                for i in r {
                    for ch in 0..2 {
                        let to = if p[2] > 0. { p[ch] * 2. - 1. } else { p[ch] };
                        let now = &mut c.hold[ch];
                        *now = if c.attack { *now + (to - *now) * k } else { to };
                        if (to - *now).abs() < 1e-6 {
                            *now = to;
                        }
                        out[ch * 2][i] = *now;
                    }
                    c.attack = true;
                }
            }
            kind => {
                // Whatever is shown goes on as it came.
                let count = kind.info().ins.len();
                for k in 0..count {
                    for ch in 0..io.chans {
                        out[k * 2 + ch][r.clone()].copy_from_slice(&x[k][ch][r.clone()]);
                    }
                }
            }
        }
    }
}
/// A switch moves in a millisecond, and is where it is on the first frame.
#[inline(always)]
fn glide(now: f32, to: f32, begun: bool, io: &Io) -> f32 {
    let step = 1000. / io.rate;
    if begun {
        now + (to - now).clamp(-step, step)
    } else {
        to
    }
}
