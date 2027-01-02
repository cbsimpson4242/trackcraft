// SPDX-License-Identifier: GPL-3.0-or-later
//! Oscillators, second part.
use super::{curve::*, *};
use std::sync::{Arc, Mutex};

/// Work at this many times the rate, for edges that tables cannot hold.
const TIMES: usize = 4;
/// Waves cut from one recording, and their harmonics.
const CUTS: usize = 32;
const HIGHEST: usize = 256;

/// A recording as a row of band-limited cycles. The last few are kept, as every
/// edit of a patch prepares it again.
pub(super) fn cut(s: &Sample, size: usize) -> Arc<Vec<dsp::Bank>> {
    type Kept = Vec<(Sample, usize, Arc<Vec<dsp::Bank>>)>;
    static KEPT: Mutex<Kept> = Mutex::new(vec![]);
    // Nothing here can be left half done.
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(k) = kept.iter().position(|k| k.1 == size && k.0 == *s) {
        let k = kept.remove(k);
        let waves = k.2.clone();
        kept.push(k);
        return waves;
    }
    let count = (s.frames() / size).clamp(1, CUTS);
    let room = s.frames().saturating_sub(size) as f64 / (count.max(2) - 1) as f64;
    let mut all: Vec<(Vec<f64>, Vec<f64>)> = vec![];
    let mut loud = 0f64;
    for n in 0..count {
        let from = (room * n as f64) as i64;
        let (mut re, mut im) = (vec![0.; size], vec![0.; size]);
        for (i, x) in re.iter_mut().enumerate() {
            let sides = if s.stereo { 2 } else { 1 };
            let at = |ch| s.at(from + i as i64, ch) as f64;
            *x = (0..sides).map(at).sum::<f64>() / sides as f64;
        }
        let mean = re.iter().sum::<f64>() / size as f64;
        re.iter_mut().for_each(|x| *x -= mean);
        loud = re.iter().fold(loud, |a, x| a.max(x.abs()));
        dsp::fft(&mut re, &mut im, -1.);
        let scale = 2. / size as f64;
        let part = |x: &[f64], sign: f64| -> Vec<f64> {
            (0..=HIGHEST)
                .map(|h| {
                    let there = h > 0 && h < size / 2;
                    if there {
                        x[h] * scale * sign
                    } else {
                        0.
                    }
                })
                .collect()
        };
        all.push((part(&im, -1.), part(&re, 1.)));
    }
    let gain = 1. / loud.max(1e-9);
    let banks = all.into_iter().map(|(mut sines, mut cosines)| {
        let both = sines.iter_mut().chain(&mut cosines);
        both.for_each(|x| *x *= gain);
        dsp::Bank::new(&sines, &cosines, false)
    });
    let waves = Arc::new(banks.collect::<Vec<_>>());
    if kept.len() >= 8 {
        kept.remove(0);
    }
    kept.push((s.clone(), size, waves.clone()));
    waves
}

const SINE: u8 = 0;
const TRIANGLE: u8 = 1;
const SAW: u8 = 2;
/// A plain wave without a mean.
#[inline(always)]
fn plain(shape: u8, t: f64, wide: f64) -> f32 {
    let t = t as f32;
    match shape {
        SINE => dsp::sin(t),
        TRIANGLE => 1. - 4. * (fract(t + 0.25) - 0.5).abs(),
        SAW => 2. * t - 1.,
        _ => {
            let w = 2. * wide as f32;
            if (t as f64) < wide {
                2. - w
            } else {
                -w
            }
        }
    }
}
/// One step of a plain wave with its edges rounded off: the value at the end,
/// what the value before it has to be corrected by, the same for this one, and
/// how much of the step was left when a cycle ended.
struct Moved {
    y: f32,
    before: f32,
    after: f32,
    round: Option<f64>,
}
#[inline(always)]
fn walk(shape: u8, t: &mut f64, step: f64, wide: f64, mut sync: Option<f64>) -> Moved {
    let mut m = Moved {
        y: 0.,
        before: 0.,
        after: 0.,
        round: None,
    };
    let edge = if shape > SAW && *t < wide { wide } else { 1. };
    if sync.is_none() && *t + step < edge {
        // Most steps meet nothing.
        *t += step;
        m.y = plain(shape, *t, wide);
        return m;
    }
    let mut left = 1f64;
    let step = step.max(1e-12);
    // At most a sync, two edges of a pulse and the end of the cycle.
    for _ in 0..6 {
        let pulse = shape > SAW && *t < wide;
        let edge = if pulse { wide } else { 1. };
        let need = (edge - *t) / step;
        let wait = sync.map_or(f64::MAX, |s| left - s);
        let mut jump = |from: f32, to: f32, left: f64| {
            let (d, f) = (to - from, left as f32);
            m.before += d * f * f * 0.5;
            m.after -= d * (1. - f) * (1. - f) * 0.5;
        };
        if wait <= need && wait <= left {
            let from = plain(shape, (*t + step * wait).min(0.999_999), wide);
            left -= wait;
            jump(from, plain(shape, 0., wide), left);
            (*t, sync) = (0., None);
        } else if need > left {
            *t += step * left;
            break;
        } else {
            left -= need;
            if pulse {
                jump(2. - 2. * wide as f32, -2. * wide as f32, left);
                *t = wide;
            } else {
                jump(
                    plain(shape, 0.999_999_9, wide),
                    plain(shape, 0., wide),
                    left,
                );
                *t = 0.;
                m.round = Some(left);
            }
        }
    }
    if *t >= 1. {
        *t = 0.;
    }
    m.y = plain(shape, *t, wide);
    m
}

/// Phase of a sine that runs unevenly. `least` is the shortest stretch that the
/// sample rate can follow.
#[inline(always)]
fn warped<const WAY: u8>(t: f32, a: f32, least: f32) -> f32 {
    match WAY {
        0 => {
            let k = (0.5 - 0.49 * a).max(1.1 * least).min(0.5);
            let u = if t < k {
                0.5 * t / k
            } else {
                0.5 + 0.5 * (t - k) / (1. - k)
            };
            dsp::sin(u)
        }
        1 => {
            // Each half hurries to its peak, waits there and hurries on.
            let half = if t < 0.5 { 0. } else { 1. };
            let u = 2. * t - half;
            let q = (1. - 0.97 * a).max(least * 2.2).min(1.);
            let v = if u < q * 0.5 {
                u / q
            } else if u > 1. - q * 0.5 {
                1. - (1. - u) / q
            } else {
                0.5
            };
            dsp::sin((half + v) * 0.5)
        }
        2 => {
            let q = (1. - 0.95 * a).max(least * 2.2).min(1.);
            dsp::sin((t / q).min(1.))
        }
        3 => dsp::sin(t + 0.25 * a * dsp::sin(2. * t)),
        4 => {
            // A higher sine that dies away within every cycle.
            let fall = (a * 4.).min(1.);
            let turns = (1. + (a - 0.25).max(0.) * 20.)
                .min(0.18 / least.max(1e-6))
                .max(1.);
            dsp::sin(turns * t) * (1. - fall * t)
        }
        _ => dsp::sin(t - a * dsp::sin(4. * t) * (1. / (4. * TAU))),
    }
}

/// Warped sines at `TIMES` places on the way to each phase. The way is fixed
/// beforehand, so that several places can be worked on at once.
fn warp_all<const WAY: u8>(
    r: std::ops::Range<usize>,
    (t, by, more): (&Buf, &Buf, &Buf),
    a: f32,
    out: &mut [[f32; TIMES]; N],
) {
    for i in r {
        let a = (a + more[i]).clamp(0., 1.);
        let from = t[i] - by[i] + 1.;
        for (j, y) in out[i].iter_mut().enumerate() {
            let t = fract(from + by[i] * (j + 1) as f32 * (1. / TIMES as f32));
            *y = warped::<WAY>(t, a, by[i].abs());
        }
    }
}

impl Work<'_> {
    pub(super) fn wave(&mut self, io: &Io, out: &mut [Buf]) {
        let r = io.a..io.b;
        let x = io.x;
        let seed = self.seed << 8 | io.slot as u64;
        match self.kind {
            Kind::Trio => self.trio(io, out),
            Kind::Duo => self.duo(io, out),
            Kind::PhaseTri => self.follow(io, out, Tone::Bank(dsp::triangle()), 0.),
            Kind::PhaseWarp | Kind::DrawnWave => {
                let mut inc = [0.; N];
                steps(io, self.p[0], self.p[1], &mut inc);
                let mut t = [0.; N];
                let plain = inc;
                self.turns(io, &mut t, &mut inc);
                // How far each phase has come, the shorter way.
                let c = &mut self.cells[io.slot];
                let mut by = [0.; N];
                for i in r.clone() {
                    by[i] = if c.n[3] == 0 {
                        plain[i]
                    } else {
                        let d = t[i] - c.svf[0][0];
                        d - dsp::floor(d + 0.5)
                    };
                    (c.svf[0][0], c.n[3]) = (t[i], 1);
                }
                let mut raw = [[0.; TIMES]; N];
                if self.kind == Kind::DrawnWave {
                    let cycle = Cycle::new(Curve::of(self.kind, self.p));
                    for i in r.clone() {
                        cycle.sweep((t[i] - by[i]) as f64, by[i] as f64, &mut raw[i]);
                    }
                } else {
                    let a = self.p[5];
                    let part = (&t, &by, &x[5][0]);
                    match self.p[4] as u8 {
                        0 => warp_all::<0>(r.clone(), part, a, &mut raw),
                        1 => warp_all::<1>(r.clone(), part, a, &mut raw),
                        2 => warp_all::<2>(r.clone(), part, a, &mut raw),
                        3 => warp_all::<3>(r.clone(), part, a, &mut raw),
                        4 => warp_all::<4>(r.clone(), part, a, &mut raw),
                        _ => warp_all::<5>(r.clone(), part, a, &mut raw),
                    }
                }
                let rates = &mut self.fast[io.slot * 2];
                let mut y = [0.; N];
                for i in r {
                    y[i] = rates.down(&raw[i]);
                }
                level(io, out, &y, self.p[2], 4);
            }
            Kind::TableScan => {
                let mut inc = [0.; N];
                steps(io, self.p[0], self.p[1], &mut inc);
                let mut t = [0.; N];
                self.turns(io, &mut t, &mut inc);
                let mut y = [0.; N];
                if let Space::Waves(all) = &*self.space {
                    let last = all.len() - 1;
                    for i in r {
                        let at = (self.p[5] + x[5][0][i]).clamp(0., 1.) * last as f32;
                        let k = (at as usize).min(last.saturating_sub(1));
                        let part = at - k as f32;
                        let a = all[k].at(inc[i]).read(t[i]);
                        let b = all[(k + 1).min(last)].at(inc[i]).read(t[i]);
                        y[i] = a + (b - a) * part;
                    }
                }
                level(io, out, &y, self.p[2], 4);
            }
            Kind::Burst => {
                let (c, p) = (&mut self.cells[io.slot], &self.p);
                let dark = self.fixed.damped.dull(1. - p[2] * 0.98);
                let loud = io.now.rate.noise();
                let length = p[1].round().max(1.);
                let (mut y, mut drawn) = ([0.; N], [0.; N]);
                if p[0] as u8 == 0 {
                    io.now.noise(r.start, &mut drawn[r.clone()], seed);
                }
                for i in r {
                    if c.opened(x[0][0][i]) {
                        (c.n[0], c.level, c.phase) = (1, 0., 0.);
                    }
                    if c.n[0] == 0 {
                        continue;
                    }
                    let at = (c.n[0] - 1) as f32 / length;
                    if at >= 1. {
                        c.n[0] = 0;
                        continue;
                    }
                    c.n[0] += 1;
                    let raw = match p[0] as u8 {
                        0 => drawn[i] * loud,
                        1 => 1.,
                        _ => {
                            let y = dsp::sin(c.phase as f32);
                            // From 8 kHz down to 60 Hz.
                            let hz = 8000. * exp2(-7. * at);
                            advance(&mut c.phase, hz / io.rate);
                            y
                        }
                    };
                    // It begins as if it had been there before.
                    let now = match c.n[0] == 2 {
                        true => dark.begin(&mut c.level, raw),
                        false => dark.next(&mut c.level, raw),
                    };
                    y[i] = now * (1. - p[3] * at);
                }
                level(io, out, &y, p[4], 1);
            }
            _ => {
                // The window of a phase.
                let p = &self.p;
                let edge = p[2];
                let mut y = [0.; N];
                for i in r {
                    let t = fract(x[0][0][i]);
                    let near = 1. - (2. * t - 1.).abs();
                    y[i] = match p[1] as u8 {
                        0 => 0.5 - 0.5 * dsp::sin(t + 0.25),
                        1 => near,
                        2 => 0.5 - 0.5 * dsp::sin((near / edge).min(1.) * 0.5 + 0.25),
                        _ => {
                            let v = (t - 0.5) / (0.05 + 0.25 * edge);
                            dsp::exp(-0.5 * v * v)
                        }
                    };
                }
                level(io, out, &y, p[0], 1);
            }
        }
    }
    fn trio(&mut self, io: &Io, out: &mut [Buf]) {
        let mut inc = [0.; N];
        steps(io, self.p[0], self.p[1], &mut inc);
        if self.p[8] > 0. {
            // The pitch wanders by a few cents, each voice on its own.
            let seed = (self.seed << 8 | io.slot as u64) ^ 0x5a5a;
            let c = &mut self.cells[io.slot];
            // How long it takes from one place to the next.
            let long = (io.now.rate.of(1 << 13) as f64 * io.now.times()) as u64;
            for (i, inc) in inc.iter_mut().enumerate().take(io.b).skip(io.a) {
                let tick = io.now.tick(i);
                let n = tick / long;
                if c.n[3] != n as i32 || c.n[2] == 0 {
                    (c.n[3], c.n[2]) = (n as i32, 1);
                    c.svf[1] = [random(seed, n), random(seed, n + 1)];
                }
                let t = (tick % long) as f32 / long as f32;
                let y = c.svf[1][0] + (c.svf[1][1] - c.svf[1][0]) * t * t * (3. - 2. * t);
                *inc = (*inc * exp2(y * self.p[8] * 0.01)).min(0.45);
            }
        }
        let mut t = [0.; N];
        self.turns(io, &mut t, &mut inc);
        let (saw, triangle) = (dsp::saw(), dsp::triangle());
        let p = &self.p;
        let mut y = [0.; N];
        for i in io.a..io.b {
            let wave = saw.at(inc[i]);
            let here = wave.read(t[i]);
            if p[5] > 0. {
                let w = (p[4] + io.x[5][0][i]).clamp(0.02, 0.98);
                y[i] += (wave.read(fract(t[i] + 1. - w)) - here) * p[5];
            }
            y[i] += here * p[6];
            if p[7] > 0. {
                y[i] += triangle.at(inc[i]).read(t[i]) * p[7];
            }
        }
        level(io, out, &y, p[2], 4);
    }
    fn duo(&mut self, io: &Io, out: &mut [Buf]) {
        let p = &self.p;
        let mut inc = [0.; N];
        steps(io, p[0], p[1], &mut inc);
        let rates = &mut self.fast[io.slot * 2];
        let c = &mut self.cells[io.slot];
        let (sa, sb, sync) = (p[4] as u8, p[5] as u8, p[7] > 0.);
        let mut y = [0.; N];
        for i in io.a..io.b {
            let up = exp2(p[6] / 12. + io.x[3][0][i]);
            let bend = p[8] + io.x[1][0][i];
            let widen = p[9] + io.x[2][0][i];
            let step = inc[i] / TIMES as f32;
            let mut raw = [0.; TIMES];
            for raw in &mut raw {
                // `hold` has what both put out last, `svf` the same uncorrected.
                let wide = (0.5 + 0.45 * widen * c.hold[1]).clamp(0.05, 0.95) as f64;
                let a = walk(sa, &mut c.phase, step as f64, wide, None);
                let by = if bend == 0. {
                    step * up
                } else {
                    step * up * exp2(bend * c.hold[0])
                };
                let by = by.min(0.24);
                let b = walk(sb, &mut c.d[0], by as f64, 0.5, a.round.filter(|_| sync));
                let last = [c.svf[0][0] + a.before, c.svf[0][1] + b.before];
                c.svf[0] = [a.y + a.after, b.y + b.after];
                c.hold = last;
                *raw = last[0] * p[10] + last[1] * p[11] + last[0] * last[1] * p[12];
            }
            y[i] = rates.down(&raw);
        }
        level(io, out, &y, p[2], 4);
    }
}
