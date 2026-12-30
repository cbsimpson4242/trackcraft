// SPDX-License-Identifier: GPL-3.0-or-later
//! Pitch, maths and logic, second part.
use super::*;
use std::f32::consts::{LOG2_10, LOG2_E};

/// Pure ratios within an octave, in octaves.
fn ratios(kind: usize) -> &'static [f32] {
    use std::sync::OnceLock;
    static ALL: OnceLock<[Vec<f32>; 5]> = OnceLock::new();
    let all = ALL.get_or_init(|| {
        let of = |all: &[(f64, f64)]| -> Vec<f32> {
            let mut out: Vec<f32> = all.iter().map(|(a, b)| (a / b).xlog2() as f32).collect();
            out.push(1.);
            out
        };
        let fifths = (0..12).map(|k| (1.5f64.powi(k).xlog2()).fract() as f32);
        let mut fifths: Vec<f32> = fifths.collect();
        fifths.sort_by(f32::total_cmp);
        fifths.push(1.);
        [
            of(&[
                (1., 1.),
                (9., 8.),
                (5., 4.),
                (4., 3.),
                (3., 2.),
                (5., 3.),
                (15., 8.),
            ]),
            of(&[
                (1., 1.),
                (9., 8.),
                (6., 5.),
                (4., 3.),
                (3., 2.),
                (8., 5.),
                (9., 5.),
            ]),
            of(&[
                (1., 1.),
                (16., 15.),
                (9., 8.),
                (6., 5.),
                (5., 4.),
                (4., 3.),
                (45., 32.),
                (3., 2.),
                (8., 5.),
                (5., 3.),
                (9., 5.),
                (15., 8.),
            ]),
            fifths,
            of(&[
                (1., 1.),
                (8., 7.),
                (7., 6.),
                (5., 4.),
                (4., 3.),
                (7., 5.),
                (3., 2.),
                (7., 4.),
            ]),
        ]
    });
    &all[kind.min(4)]
}
/// The table is made while the patch is prepared.
pub(super) fn prepare() {
    ratios(0);
}
/// Harmonics count from two octaves below the root next to middle C.
const DEEP: f32 = 2.;
fn snap(pitch: f32, root: f32, kind: usize) -> f32 {
    let x = pitch - root / 12.;
    if kind == 4 {
        let n = exp2(x + DEEP).max(1.);
        // Nearest as a pitch, not as a number.
        let low = dsp::floor(n);
        let high = low + 1.;
        let (a, b) = (low.xlog2(), high.xlog2());
        let y = if x + DEEP - a <= b - x - DEEP { a } else { b };
        return y - DEEP + root / 12.;
    }
    let kind = if kind > 4 { 4 } else { kind };
    let whole = dsp::floor(x);
    let part = x - whole;
    let (mut best, mut off) = (0., f32::MAX);
    for r in ratios(kind) {
        let miss = (r - part).abs();
        if miss < off - 1e-6 {
            (best, off) = (*r, miss);
        }
    }
    whole + best + root / 12.
}
/// Hertz for a level of one.
fn unit(p: f32) -> f32 {
    [1000., 100., 1.][p as usize]
}
fn base(p: f32) -> f32 {
    [1., LOG2_E, LOG2_10][p as usize]
}
/// Edges on their way through a gate delay, as frames in the bits of a cell.
const WAITING: usize = 14;

impl Work<'_> {
    pub(super) fn reckon(&mut self, io: &Io, out: &mut [Buf]) {
        let r = io.a..io.b;
        let x = io.x;
        let seed = self.seed << 8 | io.slot as u64;
        let p = &self.p;
        let c = &mut self.cells[io.slot];
        match self.kind {
            // --------------------------------------------------- pitch
            Kind::FixedPitch => flat(io, out, (p[0] - 60.) / 12. + p[1] / 1200.),
            Kind::NotePick => {
                let mut notes = 0u16;
                if self.tonal {
                    notes = io.board.tonal.map_or(0xFFF, |key| key.classes());
                } else if p[0] > 0. {
                    for (key, v) in io.board.velocity.iter().enumerate() {
                        notes |= u16::from(*v > 0) << (key % 12);
                    }
                } else {
                    for k in 0..12 {
                        notes |= u16::from(p[1 + k] == 0.) << k;
                    }
                }
                for i in r {
                    let v = x[0][0][i];
                    if c.moved([v, notes as f32, 0.]) {
                        // Without any, all pitches stay as they are.
                        let y = match notes {
                            0 => v,
                            _ => nearest(v, 0., notes),
                        };
                        if c.attack && y != c.level {
                            c.n[0] = (io.rate * 0.001) as i32;
                        }
                        (c.level, c.attack) = (y, true);
                    }
                    out[0][i] = c.level;
                    out[2][i] = gate(c.n[0] > 0);
                    c.n[0] = (c.n[0] - 1).max(0);
                }
            }
            Kind::RatioSnap => {
                // Only the root comes from the project.
                let of = io.board.tonal.filter(|_| self.tonal);
                let root = of.map_or(p[0], |key| key.root as f32);
                for i in r {
                    let v = x[0][0][i];
                    if c.moved([v, root, p[1]]) {
                        // Sevenths come last in the list.
                        let kind = p[1] as usize;
                        c.level = snap(v, root, kind);
                    }
                    out[0][i] = c.level;
                }
            }
            Kind::PitchSum => {
                out[0][r.clone()].fill(0.);
                for k in (0..6).filter(|k| io.on & 1 << k != 0) {
                    let gain = p[k] / 12.;
                    for i in r.clone() {
                        out[0][i] += x[k][0][i] * gain;
                    }
                }
            }
            Kind::PitchFind => {
                let (low, high) = (p[0].min(p[1]), p[0].max(p[1]));
                // Two gentle filters leave little but the fundamental.
                let top = warp(low * 2. / io.rate);
                let (top, floor) = (top / (1. + top), warp(low * 0.5 / io.rate));
                let floor = floor / (1. + floor);
                let (least, most) = (io.rate / high, io.rate / low);
                let fall = reach(io.rate * 0.05);
                for i in r {
                    let v = x[0][0][i];
                    let s = &mut c.s[0];
                    s[0] = flush(s[0] + (v - s[0]) * top);
                    s[1] = flush(s[1] + (s[0] - s[1]) * top);
                    s[2] = flush(s[2] + (s[1] - s[2]) * floor);
                    let y = s[1] - s[2];
                    let size = v.abs();
                    s[3] = if size > s[3] {
                        size
                    } else {
                        flush(s[3] + (size - s[3]) * fall)
                    };
                    s[4] = if y.abs() > s[4] {
                        y.abs()
                    } else {
                        flush(s[4] + (y.abs() - s[4]) * fall)
                    };
                    s[5] += 1.;
                    let loud = s[3] > p[2];
                    // Armed well below zero, so that small wiggles do not count.
                    if y < -0.2 * s[4] {
                        c.attack = true;
                    }
                    if c.attack && s[6] < 0. && y >= 0. {
                        c.attack = false;
                        let part = s[6] / (s[6] - y);
                        // The last crossing lay this far before the last frame.
                        let period = s[5] - 1. + part;
                        s[5] = 1. - part;
                        if (least..=most).contains(&period) && loud {
                            let same = (period - s[7]).abs() < 0.06 * period;
                            s[7] = period;
                            if same || c.n[1] == 0 {
                                s[8] = if c.n[1] > 1 && (s[8] - period).abs() < 0.06 * period {
                                    s[8] + (period - s[8]) * 0.35
                                } else {
                                    period
                                };
                                c.n[1] = (c.n[1] + 1).min(9);
                                c.level = (io.rate / s[8] / MIDDLE_C).xlog2();
                            }
                        }
                    }
                    if !loud || s[5] > most * 2. {
                        c.n[1] = 0;
                        s[5] = s[5].min(most * 4.);
                    }
                    s[6] = y;
                    out[0][i] = c.level;
                    out[2][i] = gate(c.n[1] > 1);
                }
            }
            Kind::HzToPitch | Kind::PitchToHz => {
                let scale = unit(p[0]);
                for ch in 0..io.chans {
                    let side = if ch > 0 { p[1] } else { -p[1] };
                    let side = if io.chans > 1 { side } else { 0. };
                    for i in r.clone() {
                        let v = x[0][ch][i];
                        out[ch][i] = if self.kind == Kind::HzToPitch {
                            ((v * scale + side).abs().max(0.01) / MIDDLE_C).xlog2()
                        } else {
                            (MIDDLE_C * exp2(v) + side) / scale
                        };
                    }
                }
            }
            Kind::PitchToDc => {
                let from = (p[1] - 60.) / 12. - p[2] / 1200.;
                one(io, out, |x| (x - from) / p[0]);
            }
            Kind::DcToPitch => {
                let k = if p[2] > 0.1 * io.rate / 1000. {
                    reach(p[2])
                } else {
                    1.
                };
                let from = (p[1] - 60.) / 12.;
                for i in r {
                    let to = x[0][0][i] * p[0] + from;
                    c.level = if c.attack {
                        flush(c.level + (to - c.level) * k)
                    } else {
                        to
                    };
                    c.attack = true;
                    out[0][i] = if p[3] > 0. {
                        (c.level * 12.).round() / 12.
                    } else {
                        c.level
                    };
                }
            }

            // --------------------------------------------------- maths
            Kind::Reciprocal => one(io, out, |x| if x.abs() < 1e-9 { 0. } else { 1. / x }),
            Kind::SignOf => {
                for ch in 0..io.chans {
                    for i in r.clone() {
                        let v = x[0][ch][i];
                        out[ch][i] = v.abs();
                        out[2 + ch][i] = if v == 0. { 0. } else { v.signum() };
                    }
                }
            }
            Kind::Product => {
                for ch in 0..io.chans {
                    let y = &mut out[ch];
                    y[r.clone()].fill(gate(io.on & 255 != 0));
                    for k in (0..8).filter(|k| io.on & 1 << k != 0) {
                        for i in r.clone() {
                            y[i] *= x[k][ch][i];
                        }
                    }
                }
            }
            Kind::ExpBase => {
                let by = base(p[0]);
                one(io, out, |x| exp2(x * by));
            }
            Kind::LogBase => {
                let by = 1. / base(p[0]);
                one(io, out, |x| x.abs().max(1e-7).xlog2() * by);
            }
            Kind::ToDb => one(io, out, |x| 20. / LOG2_10 * x.abs().max(1e-6).xlog2()),
            Kind::FromDb => one(io, out, |x| exp2(x * (LOG2_10 / 20.))),
            Kind::WholePower => {
                let n = p[0] as i32;
                one(io, out, |x| {
                    if n < 0 && x.abs() < 1e-9 {
                        0.
                    } else {
                        x.powi(n)
                    }
                });
            }
            Kind::Root => match p[0] as u8 {
                1 => one(io, out, |x| x),
                2 => one(io, out, |x| x.abs().sqrt().copysign(x)),
                3 => one(io, out, f32::xcbrt),
                n => {
                    let by = 1. / n as f32;
                    one(io, out, |x| x.abs().xpowf(by).copysign(x));
                }
            },

            // --------------------------------------------------- logic
            Kind::Button => {
                let on = p[0] > 0.;
                // The first frame only takes note of where the switch is.
                if c.attack && on && c.n[1] == 0 {
                    c.n[0] = p[2].round().max(1.) as i32;
                }
                (c.attack, c.n[1]) = (true, i32::from(on));
                for i in r {
                    out[0][i] = gate(if p[1] > 0. { c.n[0] > 0 } else { on });
                    c.n[0] = (c.n[0] - 1).max(0);
                }
            }
            Kind::ClockWait => {
                for i in r {
                    let clock = if p[0] > 0. {
                        let t = io.now.beat(i) / p[1] as f64 + 1e-9;
                        gate(t - dsp::floor64(t) < 0.5)
                    } else {
                        x[1][0][i]
                    };
                    let ask = x[0][0][i] > GATE;
                    if ask && c.n[0] == 0 {
                        c.n[1] = 1;
                    }
                    c.n[0] = i32::from(ask);
                    if c.opened(clock) {
                        (c.attack, c.n[1]) = (c.n[1] == 1, 0);
                    }
                    c.attack &= c.gate;
                    out[0][i] = gate(c.attack);
                }
            }
            Kind::GateRepeat => {
                let rate = if p[0] > 0. {
                    io.now.tempo / io.now.times() / p[2] as f64
                } else {
                    p[1] as f64 / io.rate as f64
                };
                for i in r {
                    if c.opened(x[0][0][i]) {
                        c.d[0] = 0.;
                    }
                    let t = c.d[0] + 1e-9;
                    let t = (t - dsp::floor64(t)) as f32;
                    out[0][i] = gate(c.gate && t < p[3]);
                    out[2][i] = if c.gate { fract(t) } else { 0. };
                    let bend = if io.on & 2 != 0 {
                        exp2(x[1][0][i]) as f64
                    } else {
                        1.
                    };
                    c.d[0] += (rate * bend).min(0.5);
                }
            }
            Kind::GateDelay => {
                // `n` has the clock, the first edge in line, how many there
                // are, and what goes out now.
                for i in r {
                    let open = x[0][0][i] > GATE;
                    if open != c.gate {
                        c.gate = open;
                        if open {
                            c.attack = io.lane.open;
                        }
                        let wait = p[usize::from(!open)].round() as i32;
                        let mut at = c.n[0].wrapping_add(wait.max(0));
                        let last = (c.n[1] + c.n[2] - 1) as usize % WAITING;
                        if c.n[2] > 0 {
                            // Edges stay in order, a frame apart at least.
                            let before = c.k[last].to_bits() as i32;
                            at = at.max(before.wrapping_add(1));
                        }
                        if c.n[2] < WAITING as i32 {
                            let k = (c.n[1] + c.n[2]) as usize % WAITING;
                            c.k[k] = f32::from_bits(at as u32);
                            c.n[2] += 1;
                        } else {
                            // Too many at once: this edge and the one before it
                            // cancel out.
                            c.n[2] -= 1;
                        }
                    }
                    while c.n[2] > 0 {
                        let at = c.k[c.n[1] as usize].to_bits() as i32;
                        if c.n[0].wrapping_sub(at) < 0 {
                            break;
                        }
                        c.n[3] ^= 1;
                        c.n[1] = (c.n[1] + 1) % WAITING as i32;
                        c.n[2] -= 1;
                    }
                    out[0][i] = gate(c.n[3] == 1);
                    c.n[0] = c.n[0].wrapping_add(1) & 0x3fff_ffff;
                    if c.n[0] == 0 {
                        // Hours later, what waits is counted from here again.
                        for k in 0..WAITING {
                            let at = c.k[k].to_bits() as i32;
                            let left = (at - 0x3fff_ffff - 1).max(0);
                            c.k[k] = f32::from_bits(left as u32);
                        }
                    }
                }
            }
            Kind::Turns => {
                let count = p[0] as i32;
                for i in r {
                    if x[1][0][i] > GATE {
                        (c.n[0], c.n[1]) = (0, 0);
                    }
                    if c.opened(x[0][0][i]) && x[1][0][i] <= GATE {
                        c.n[0] = match (c.n[1], p[1] as u8) {
                            (0, 0) => 0,
                            (0, 1) => count - 1,
                            (_, 0) => (c.n[0] + 1) % count,
                            (_, 1) => (c.n[0] - 1).rem_euclid(count),
                            _ => {
                                let v = (random(seed, io.now.moment(i)) + 1.) / 2.;
                                ((v * p[0]) as i32).min(count - 1)
                            }
                        };
                        c.n[1] = 1;
                    }
                    let shift = if io.on & 4 != 0 {
                        x[2][0][i].round() as i32
                    } else {
                        0
                    };
                    let now = (c.n[0] + shift).rem_euclid(count);
                    let open = c.n[1] == 1;
                    for k in 0..8 {
                        out[k as usize * 2][i] = gate(open && k == now);
                    }
                }
            }
            Kind::Nand => two(io, out, |a, b| gate(!(a > GATE && b > GATE))),
            Kind::Nor => two(io, out, |a, b| gate(!(a > GATE || b > GATE))),
            _ => two(io, out, |a, b| gate((a > GATE) == (b > GATE))),
        }
    }
}
