// SPDX-License-Identifier: GPL-3.0-or-later
//! Phases, sequences, slow waves and drawn envelopes, second part.
use super::{curve::*, *};

/// The largest number below one, where a phase waits.
const END: f32 = 0.999_999_94;

/// How far a slow wave has come, in cycles. Settings begin with Clock, Rate and
/// Length, and inputs with Reset and Rate.
#[inline(always)]
fn cycles(c: &mut Cell, io: &Io, i: usize, p: &[f32]) -> f64 {
    let tempo = p[0] > 0.;
    if io.on & 3 != 0 {
        if c.opened(io.x[0][0][i]) {
            c.phase = 0.;
        }
        let rate = if tempo {
            io.now.tempo / p[2] as f64
        } else {
            p[1] as f64 / io.now.rate.f64()
        };
        let at = c.phase;
        let bend = if io.on & 2 != 0 {
            exp2(io.x[1][0][i]) as f64
        } else {
            1.
        };
        c.phase += (rate / io.now.times() * bend).min(0.5);
        at
    } else if tempo {
        io.now.beat(i) / p[2] as f64
    } else {
        io.now.at(i) * (p[1] as f64 / io.now.rate.f64())
    }
}
/// Position in a cycle: the patched phase, or so many beats of the song.
#[inline(always)]
fn within(io: &Io, i: usize, beats: f32) -> f32 {
    if io.on & 1 != 0 {
        fract(io.x[0][0][i])
    } else {
        let t = io.now.beat(i) / beats as f64 + 1e-9;
        fract((t - dsp::floor64(t)) as f32)
    }
}
impl Work<'_> {
    pub(super) fn guide(&mut self, io: &Io, out: &mut [Buf]) {
        let r = io.a..io.b;
        let x = io.x;
        if self.kind == Kind::DrawnEnv {
            return self.drawn(io, out);
        }
        if self.kind == Kind::AccentSteps {
            for i in r {
                let (n, t, _) = self.place(io, i);
                let open = t < self.p[2];
                let step = self.p[STEP_HEAD + n];
                out[0][i] = gate(open && step == 1.);
                out[2][i] = gate(open && step == 2.);
                out[4][i] = t;
            }
            return;
        }
        let p = &self.p;
        let c = &mut self.cells[io.slot];
        match self.kind {
            // --------------------------------------------------- phase
            Kind::StepRange => {
                let (steps, length) = (p[0], p[1] as f64);
                for i in r {
                    let beat = io.now.beat(i) / p[3] as f64 + 1e-9;
                    let at = beat - dsp::floor64(beat / length) * length;
                    let shift = (p[2] + x[0][0][i]).round();
                    out[0][i] = fract((at as f32 + shift) / steps + 1e-6);
                    out[2][i] = gate(fract(at as f32) < 0.5);
                }
            }
            Kind::PhaseCurve => two(io, out, |t, b| {
                let power = exp2(-3. * (p[0] + b).clamp(-1., 1.));
                fract(t).xpowf(power).min(END)
            }),
            Kind::PhaseRate => {
                let (times, over) = (p[0] as f64, p[1] as i32);
                for i in r {
                    let t = fract(x[0][0][i]);
                    if c.attack && t < c.level - 0.5 {
                        c.n[0] += 1;
                    } else if c.attack && t > c.level + 0.5 {
                        c.n[0] -= 1;
                    }
                    if c.opened(x[1][0][i]) {
                        c.n[0] = 0;
                    }
                    c.n[0] = c.n[0].rem_euclid(over);
                    (c.level, c.attack) = (t, true);
                    let y = (c.n[0] as f64 + t as f64) * times / over as f64;
                    out[0][i] = fract((y - dsp::floor64(y)) as f32);
                }
            }
            Kind::PhaseFocus => two(io, out, |t, z| {
                ((fract(t) - 0.5) * (p[0] + z).max(0.) + 0.5).clamp(0., END)
            }),
            Kind::PhaseLag => {
                let k = reach(p[0]);
                for i in r {
                    let t = fract(x[0][0][i]);
                    if !std::mem::replace(&mut c.attack, true) {
                        c.level = t;
                    }
                    let off = t - c.level;
                    // The shorter way round.
                    let off = off - (off + 0.5).floor();
                    let step = off * k;
                    c.level = fract(c.level + if step.abs() < 1e-9 { off } else { step });
                    out[0][i] = c.level;
                }
            }
            Kind::PhaseMirror => two(io, out, |t, s| {
                let y = fract(t) * (p[0] + s).max(0.);
                let y = y - 2. * dsp::floor(y * 0.5);
                if y > 1. { 2. - y } else { y }.min(END)
            }),
            Kind::PhaseWave => two(io, out, |t, d| {
                let t = fract(t);
                fract(t + (p[0] + d) * dsp::sin(t * p[1] + p[2]))
            }),
            Kind::PhaseSplit => {
                let count = p[0] as usize;
                let after = if p[1] > 0. { END } else { 0. };
                for i in r {
                    let y = fract(x[0][0][i]) * p[0];
                    let n = (y as usize).min(count - 1);
                    for k in 0..8 {
                        out[k * 2][i] = match k.cmp(&n) {
                            std::cmp::Ordering::Less => after,
                            std::cmp::Ordering::Equal => (y - n as f32).min(END),
                            std::cmp::Ordering::Greater => 0.,
                        };
                    }
                }
            }

            // ----------------------------------------------- sequences
            Kind::DrawnPhase => {
                let curve = Curve::of(self.kind, p);
                for i in r {
                    let y = curve.read(within(io, i, p[0]));
                    out[0][i] = if p[1] > 0. { (y + 1.) / 2. } else { y };
                }
            }
            Kind::Pulses => {
                for i in r {
                    let count = (p[0] + x[1][0][i]).round().clamp(1., 256.);
                    let y = within(io, i, p[2]) * count;
                    let t = fract(y);
                    out[0][i] = gate(t < p[1]);
                    out[2][i] = t;
                }
            }
            Kind::Spread => {
                let steps = p[0] as i64;
                for i in r {
                    let (n, t) = if io.on & 1 != 0 {
                        let y = fract(x[0][0][i]) * p[0];
                        (
                            (y as i64).min(steps - 1),
                            y - (y as i64).min(steps - 1) as f32,
                        )
                    } else {
                        let y = io.now.beat(i) / p[3] as f64 + 1e-9;
                        let n = dsp::floor64(y);
                        ((n as i64).rem_euclid(steps), (y - n) as f32)
                    };
                    let hits = (p[1] + x[1][0][i]).round().clamp(0., p[0]) as i64;
                    let hit = (n + p[2] as i64) * hits % steps < hits;
                    let open = t < p[4];
                    out[0][i] = gate(open && hit);
                    out[2][i] = gate(open && !hit);
                    out[4][i] = fract(t);
                }
            }
            Kind::TableWrite => {
                let Space::Numbers(all) = &mut *self.space else {
                    return;
                };
                let cells = all.of(io.slot);
                let size = 16usize << p[0] as usize;
                let place = |t: f32| ((fract(t) * size as f32) as usize).min(size - 1);
                for i in r {
                    let open = x[3][0][i] > GATE && io.on & 2 != 0;
                    if open {
                        let to = place(x[1][0][i]);
                        let from = if c.attack { c.n[0] as usize } else { to };
                        // A phase that skips places leaves no holes behind it.
                        let gone = (to + size - from) % size;
                        let gone = if gone > size / 2 { 0 } else { gone };
                        for k in 0..=gone.saturating_sub(1) {
                            cells[(to + size - k) % size] = x[2][0][i];
                        }
                        c.n[0] = to as i32;
                    }
                    c.attack = open;
                    let y = fract(x[0][0][i]) * size as f32;
                    let n = (y as usize).min(size - 1);
                    let (a, b) = (cells[n], cells[(n + 1) % size]);
                    out[0][i] = if p[1] > 0. {
                        a + (b - a) * (y - n as f32)
                    } else {
                        a
                    };
                }
            }

            // ----------------------------------------------- slow waves
            Kind::DrawnLfo => {
                let curve = Curve::of(self.kind, p);
                let k = if p[5] > 0.1 * io.rate / 1000. {
                    reach(p[5])
                } else {
                    1.
                };
                for i in r {
                    let t = cycles(c, io, i, p) + (p[3] + x[2][0][i]) as f64;
                    let y = curve.read(fract((t - dsp::floor64(t)) as f32));
                    let y = if p[4] > 0. { (y + 1.) / 2. } else { y };
                    c.level = if c.attack {
                        flush(c.level + (y - c.level) * k)
                    } else {
                        y
                    };
                    c.attack = true;
                    out[0][i] = c.level;
                }
            }
            _ => {
                // Out of a wavetable, with all of its harmonics.
                let (own, how) = (self.table, dsp::Blend::of(p[7]));
                let table = own.unwrap_or_else(|| dsp::table(p[5] as usize));
                let top = table.top(1e-6);
                for i in r {
                    let t = cycles(c, io, i, p) + p[3] as f64;
                    let t = fract((t - dsp::floor64(t)) as f32);
                    let y = table.blend(how, p[6] + x[2][0][i], t, top);
                    out[0][i] = if p[4] > 0. { (y + 1.) / 2. } else { y };
                }
            }
        }
    }

    /// Stages are those of the other envelopes: `RISE` on the way to the point
    /// that holds, `STAY` there or in the loop, and `LEAVE` after it.
    fn drawn(&mut self, io: &Io, out: &mut [Buf]) {
        let p = &self.p;
        let c = &mut self.cells[io.slot];
        let r = io.a..io.b;
        let gates = &io.x[0][0];
        if c.n[0] == IDLE && gates[r.clone()].iter().all(|x| (*x > GATE) == c.gate) {
            out[0][r.clone()].fill(c.level);
            return out[2][r].fill(gate(c.n[2] == 1));
        }
        let curve = Curve::of(self.kind, p);
        let step = if p[0] > 0. {
            io.now.tempo / io.now.times() / p[2] as f64
        } else {
            1. / p[1].max(1.) as f64
        };
        let mode = p[3] as u8;
        let last = curve.count() - 1;
        let [more, later] = [0, 1].map(|i| p[6 + 1 + POINTS * POINT + 1 + i] as usize);
        let hold = (p[4] as usize - 1 + more).min(last);
        let from = (p[5] as usize - 1 + later).min(hold);
        let (hold, from) = (curve.place(hold).0 as f64, curve.place(from).0 as f64);
        // What a jump leaves behind fades within 5 ms.
        let fade = 1. / (240. * io.now.long() as f32);
        for i in r {
            let open = gates[i] > GATE;
            let mut to = None;
            if open && !c.gate {
                c.attack = io.lane.open;
                (c.n[0], c.n[2], c.n[3]) = (if mode == 0 { LEAVE } else { RISE }, 1, 0);
                to = Some(0.);
            } else if !open && c.gate && matches!(c.n[0], RISE | STAY) {
                c.n[0] = LEAVE;
                // The rest begins at the point that holds.
                to = Some(hold);
            }
            c.gate = open;
            if let Some(to) = to {
                let now = c.level;
                c.d[0] = to;
                c.hold = [now - curve.read(to as f32), 1.];
                if c.hold[0].abs() < 1e-6 {
                    c.hold[0] = 0.;
                }
            }
            if c.n[0] != IDLE && c.d[0] >= 1. - 1e-9 && matches!(c.n[0], LEAVE) {
                (c.n[0], c.d[0]) = (IDLE, 1.);
            }
            let y = curve.read(c.d[0] as f32);
            c.level = y + c.hold[0] * c.hold[1];
            c.hold[1] = (c.hold[1] - fade).max(0.);
            out[0][i] = c.level;
            out[2][i] = gate(c.n[0] == IDLE && c.n[2] == 1);
            if c.n[0] == IDLE {
                c.hold = [0.; 2];
                c.level = y;
                continue;
            }
            let back = c.n[3] == 1;
            match c.n[0] {
                STAY if mode == 1 => {}
                STAY if back => {
                    c.d[0] -= step;
                    if c.d[0] <= from {
                        (c.d[0], c.n[3]) = ((2. * from - c.d[0]).min(hold), 0);
                    }
                }
                _ => c.d[0] += step,
            }
            if c.n[0] != LEAVE && c.d[0] >= hold && !back {
                c.n[0] = STAY;
                let wide = hold - from;
                match mode {
                    2 if wide > 0. => c.d[0] = from + (c.d[0] - hold) % wide,
                    3 if wide > 0. => (c.d[0], c.n[3]) = ((2. * hold - c.d[0]).max(from), 1),
                    _ => c.d[0] = hold,
                }
            }
        }
    }
}
