// SPDX-License-Identifier: GPL-3.0-or-later
//! Lines and recordings that several modules share, and effects made of short
//! delays, second part.
use super::{
    filters::{quarter, QUARTER},
    *,
};

/// Frames until a change of time has arrived: as a tape head would.
const HEAD: f64 = 0.0005;

impl Reel {
    /// A frame `back` frames before the one that is now, counted from where
    /// playback began. Silent where nothing was written.
    #[inline(always)]
    fn ago(&self, now: u64, back: usize, ch: usize) -> f32 {
        let len = self.data.len();
        let Some(gone) = (self.stamp + back as u64).checked_sub(now) else {
            return 0.;
        };
        if gone == 0 || gone as usize > self.used {
            return 0.;
        }
        self.data[(self.at + len - gone as usize) & (len - 1)][ch]
    }
    /// A place in a recording, between its frames.
    #[inline(always)]
    fn at(&self, at: f64, ch: usize) -> f32 {
        let whole = dsp::floor64(at);
        let get = |k: i64| {
            let i = whole as i64 + k;
            match usize::try_from(i).ok().filter(|i| *i < self.used) {
                Some(i) => self.data[i][ch],
                None => 0.,
            }
        };
        hermite(get(-1), get(0), get(1), get(2), (at - whole) as f32)
    }
}
/// A line of one voice, read between its frames.
#[inline(always)]
fn read_line(line: &[Frame], at: usize, back: f32, ch: usize) -> f32 {
    recall(line, at, back.clamp(2., (line.len() - 4) as f32), ch)
}
/// Move a point on the way to another.
#[inline(always)]
fn near(now: &mut f64, goal: f64, by: f64) -> f64 {
    *now = if *now == 0. {
        goal
    } else {
        *now + (goal - *now) * by
    };
    if (*now - goal).abs() < 1e-3 {
        *now = goal;
    }
    *now
}

impl Work<'_> {
    pub(super) fn echo(&mut self, io: &Io, out: &mut [Buf]) {
        let r = io.a..io.b;
        let x = io.x;
        let p = &self.p;
        let c = &mut self.cells[io.slot];
        let (times, long) = (io.now.times(), io.now.long());
        match (self.kind, &mut *self.space) {
            (Kind::LineIn, Space::Reel(reel)) => {
                let len = reel.data.len();
                if reel.stamp != io.now.since + r.start as u64 {
                    reel.stamp = io.now.since + r.start as u64;
                }
                for i in r {
                    let f = [x[0][0][i], x[0][io.chans - 1][i]];
                    reel.data[reel.at] = f.map(|y| flush(y.clamp(-64., 64.)));
                    reel.at = (reel.at + 1) & (len - 1);
                    reel.used = (reel.used + 1).min(len);
                    reel.stamp += 1;
                    for ch in 0..io.chans {
                        out[ch][i] = x[0][ch][i];
                    }
                }
            }
            (Kind::LineOut, Space::Reel(reel)) => {
                let base = if p[1] > 0. {
                    p[3] as f64 / io.now.tempo * times
                } else {
                    p[2] as f64
                };
                let most = (reel.data.len() - 4) as f64;
                let by = if p[4] > 0. { 1. } else { HEAD / long };
                for i in r {
                    let bend = if io.on & 1 != 0 {
                        exp2(x[0][0][i]) as f64
                    } else {
                        1.
                    };
                    let goal = (base * bend).clamp(1., most);
                    let back = near(&mut c.d[0], goal, by);
                    let whole = back as usize;
                    let part = (back - whole as f64) as f32;
                    let now = io.now.since + i as u64;
                    for ch in 0..io.chans {
                        let a = reel.ago(now, whole, ch);
                        let b = if part > 0. {
                            reel.ago(now, whole + 1, ch)
                        } else {
                            0.
                        };
                        out[ch][i] = a + (b - a) * part;
                    }
                }
            }
            (Kind::Recorder, Space::Reel(reel)) => {
                let most = (p[2] as usize).clamp(16, reel.data.len());
                let mode = p[1] as u8;
                for i in r {
                    if x[2][0][i] > GATE {
                        (reel.at, reel.used, c.attack) = (0, 0, false);
                    }
                    if c.opened(x[1][0][i]) {
                        if mode == 0 {
                            (reel.at, reel.used) = (0, 0);
                        }
                        c.attack = true;
                    }
                    c.attack &= c.gate;
                    if c.attack && reel.at >= most {
                        if mode == 2 {
                            reel.at = 0;
                        } else {
                            c.attack = false;
                        }
                    }
                    if c.attack {
                        let old = if reel.at < reel.used {
                            reel.data[reel.at]
                        } else {
                            [0.; 2]
                        };
                        for ch in 0..2 {
                            let new = x[0][ch.min(io.chans - 1)][i];
                            reel.data[reel.at][ch] = flush((new + old[ch] * p[3]).clamp(-64., 64.));
                        }
                        reel.at += 1;
                        reel.used = reel.used.max(reel.at);
                    }
                    for ch in 0..io.chans {
                        out[ch][i] = x[0][ch][i];
                    }
                    out[2][i] = fract(reel.at as f32 / most as f32);
                    out[4][i] = gate(c.attack);
                }
            }
            (Kind::TakeOut, Space::Reel(reel)) => {
                let tune = p[1] / 12. + p[2] / 1200.;
                let (loops, back) = (p[5] > 0., p[6] > 0.);
                let end_fade = 64. * long;
                let fall = io.now.rate.keep(0.95);
                for i in r {
                    let used = reel.used as f64;
                    let (low, high) = (p[3].min(p[4]) as f64 * used, p[3].max(p[4]) as f64 * used);
                    if io.on & 4 != 0 {
                        // Read by a phase, wherever that is.
                        let t = fract(x[2][0][i]) as f64;
                        for ch in 0..io.chans {
                            let y = reel.at(low + t * (high - low), ch);
                            out[ch][i] = y * p[7] * x[3][ch][i];
                        }
                        out[2][i] = 0.;
                        continue;
                    }
                    if c.opened(x[0][0][i]) {
                        // The last sound fades under the new one.
                        c.hold = c.svf[0];
                        c.phase = if back { high - 1. } else { low };
                        (c.attack, c.n[1]) = (high - low >= 2., 1);
                    }
                    let left = if back {
                        c.phase - low + 1.
                    } else {
                        high - c.phase
                    };
                    let fade = if loops {
                        1.
                    } else {
                        (left / end_fade).clamp(0., 1.) as f32
                    };
                    for ch in 0..io.chans {
                        let y = if c.attack {
                            reel.at(c.phase, ch) * fade
                        } else {
                            0.
                        };
                        c.hold[ch] = flush(c.hold[ch] * fall);
                        let y = y + c.hold[ch];
                        c.svf[0][ch] = y;
                        out[ch][i] = y * p[7] * x[3][ch][i];
                    }
                    if c.attack {
                        let by = exp2(x[1][0][i] + tune) as f64;
                        c.phase += if back { -by } else { by };
                        let size = (high - low).max(1.);
                        let over = if back { c.phase < low } else { c.phase >= high };
                        if over && loops {
                            c.phase = low + (c.phase - low).rem_euclid(size);
                        } else if over {
                            c.attack = false;
                        }
                    }
                    out[2][i] = gate(c.n[1] == 1 && !c.attack);
                }
            }
            (Kind::Phaser, _) => {
                let count = [4, 6, 8, 12][p[0] as usize];
                for i in r {
                    let t = c.phase as f32;
                    advance(&mut c.phase, p[1] / io.rate);
                    for ch in 0..2 {
                        let side = if ch > 0 { p[5] * 0.5 } else { 0. };
                        let sweep = dsp::sin(t + side) + x[1][0][i];
                        let hz = (p[2] * exp2(sweep * p[3] * 2.5)).clamp(16., 20000.);
                        let g = warp(hz / io.rate);
                        let a = (g - 1.) / (g + 1.);
                        let s = &mut c.s[ch];
                        let dry = x[0][ch][i];
                        let mut y = dry + s[13] * p[4];
                        for s in &mut s[..count] {
                            let v = a * y + *s;
                            *s = flush(y - a * v);
                            y = v;
                        }
                        s[13] = flush(y.clamp(-64., 64.));
                        out[ch][i] = dry + (y - dry) * p[6];
                    }
                }
            }
            (kind, Space::Tape(tape)) => {
                let len = tape.len;
                let mut at = c.n[0] as usize;
                let line = tape.line(io.slot, (at + io.b - io.a - 1).min(len - 1));
                match kind {
                    Kind::Chorus => {
                        // Milliseconds, turns apart and turns for each cycle of
                        // the first.
                        const VOICES: [[(f32, f32, f32); 3]; 2] = [
                            [(7., 0., 1.), (11., 0.5, 1.), (0., 0., 0.)],
                            [(6., 0., 1.), (9.5, 0.333, 1.), (14., 0.667, 9.7)],
                        ];
                        let style = p[0] as usize;
                        let (set, count) = [(0, 1), (0, 2), (1, 3), (0, 1)][style];
                        let ms = io.rate / 1000.;
                        for i in r {
                            let t = c.phase;
                            let by = p[1] / io.rate * exp2(x[1][0][i]);
                            c.phase = (c.phase + by as f64) % 1000.;
                            let dry = [x[0][0][i], x[0][1][i]];
                            line[at] = dry.map(|y| flush(y.clamp(-64., 64.)));
                            for ch in 0..2 {
                                let side = if ch > 0 { p[3] * 0.25 } else { 0. };
                                let mut wet = 0.;
                                for &(base, apart, turns) in &VOICES[set][..count] {
                                    let u = (t * turns as f64).fract() as f32;
                                    let y = dsp::sin(u + apart + side);
                                    // Fast ones move less, or they would warble.
                                    let deep = p[2] * 4.5 / turns.sqrt();
                                    let back = (base + deep * y) * ms;
                                    wet += read_line(line, at, back, ch);
                                }
                                wet /= (count as f32).sqrt();
                                let mix = if style == 3 { 1. } else { p[4] };
                                out[ch][i] = dry[ch] + (wet - dry[ch]) * mix;
                            }
                            at = (at + 1) & (len - 1);
                        }
                    }
                    Kind::Flanger => {
                        let style = p[0] as u8;
                        let sign = if style == 1 { -1. } else { 1. };
                        for i in r {
                            let t = c.phase as f32;
                            advance(&mut c.phase, p[1] / io.rate);
                            let dry = [x[0][0][i], x[0][1][i]];
                            let mut wet = [0.; 2];
                            for (ch, wet) in wet.iter_mut().enumerate() {
                                let side = if ch > 0 { p[5] * 0.5 } else { 0. };
                                let sweep = dsp::sin(t + side) + x[1][0][i];
                                let sweep = (sweep * p[3]).clamp(-1., 4.);
                                *wet = read_line(line, at, p[2] * (1. + sweep), ch);
                            }
                            for ch in 0..2 {
                                let from = if style == 3 { 1 - ch } else { ch };
                                let y = dry[ch] + sign * p[4] * wet[from];
                                line[at][ch] = flush(y.clamp(-64., 64.));
                            }
                            for ch in 0..2 {
                                // Through zero, the dry sound waits halfway.
                                let dry = if style == 2 {
                                    read_line(line, at, p[2], ch)
                                } else {
                                    dry[ch]
                                };
                                out[ch][i] = dry + (sign * wet[ch] - dry) * p[6];
                            }
                            at = (at + 1) & (len - 1);
                        }
                    }
                    Kind::PitchShift => {
                        let tune = p[0] / 12. + p[1] / 1200.;
                        for i in r {
                            let ratio = exp2((tune + x[1][0][i]).clamp(-5., 5.));
                            let grain = p[2] * exp2(x[2][0][i]);
                            // How far the head moves within a grain.
                            let span = grain.max(8.) * (1. - ratio).abs();
                            let wide = span.min((len - 16) as f32);
                            let by = if wide < 1e-3 { 0. } else { (1. - ratio) / wide };
                            let t = c.phase as f32;
                            advance(&mut c.phase, by);
                            let edge = 0.5 * p[3];
                            for ch in 0..io.chans {
                                let dry = x[0][ch][i];
                                line[at][ch] = flush(dry.clamp(-64., 64.));
                                let mut wet = 0.;
                                for head in [t, fract(t + 0.5)] {
                                    let mid = 0.5 - (head - 0.5).abs();
                                    let open = ((mid - 0.25) / edge + 0.5).clamp(0., 1.);
                                    let open = 0.5 - 0.5 * dsp::sin(0.5 * open + 0.25);
                                    if open > 0. {
                                        let back = 2. + head * wide;
                                        wet += open * read_line(line, at, back, ch);
                                    }
                                }
                                out[ch][i] = dry + (wet - dry) * p[4];
                            }
                            at = (at + 1) & (len - 1);
                        }
                    }
                    _ => {
                        // Shifts of frequency.
                        let hz = [10., 100., 1000., 10000.].get(p[1] as usize);
                        let most = match hz {
                            Some(hz) => hz / io.rate as f64,
                            None => io.now.tempo / times / p[2] as f64,
                        };
                        // What the two copies need fits into the cell.
                        let mut turns = [0, 1].map(|ch| {
                            let mut all = [0.; QUARTER];
                            all[..14].copy_from_slice(&c.s[ch]);
                            all[14..].copy_from_slice(&c.k[ch * 8..][..QUARTER - 14]);
                            all
                        });
                        for i in r {
                            let t = c.phase as f32 + x[2][0][i];
                            let by = (p[0] + x[1][0][i]) as f64 * most;
                            advance(&mut c.phase, by.clamp(-0.45, 0.45) as f32);
                            for ch in 0..io.chans {
                                let dry = x[0][ch][i];
                                let late = read_line(line, at, p[4], ch);
                                let u = dry + p[3] * late;
                                let (a, b) = quarter(&mut turns[ch], u, &self.fixed.turns);
                                let turn = t + if ch > 0 { p[5] * 0.5 } else { 0. };
                                let (sin, cos) = (dsp::sin(turn), dsp::sin(turn + 0.25));
                                let (up, down) = (a * cos + b * sin, a * cos - b * sin);
                                line[at][ch] = flush(up.clamp(-64., 64.));
                                out[ch][i] = dry + (up - dry) * p[6];
                                out[2 + ch][i] = dry + (down - dry) * p[6];
                            }
                            at = (at + 1) & (len - 1);
                        }
                        for (ch, all) in turns.iter().enumerate() {
                            c.s[ch].copy_from_slice(&all[..14]);
                            c.k[ch * 8..][..QUARTER - 14].copy_from_slice(&all[14..]);
                        }
                    }
                }
                c.n[0] = at as i32;
            }
            // A reader whose number nobody writes.
            _ => out.iter_mut().for_each(|y| y[r.clone()].fill(0.)),
        }
    }
}
