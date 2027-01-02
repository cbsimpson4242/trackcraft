// SPDX-License-Identifier: GPL-3.0-or-later
//! Filters, second part.
use super::*;

/// Numbers that `quarter` keeps for one side.
pub(super) const QUARTER: usize = 21;
/// The coefficients of both chains in `quarter`.
pub(super) type Turns = [[f32; 4]; 2];
/// Those found by Olli Niemitalo, for 44.1 and 48 kHz.
pub(super) const TURNS: Turns = {
    const A: [f32; 4] = [0.692_387_8, 0.936_065_4, 0.988_229_5, 0.998_748_84];
    const B: [f32; 4] = [0.402_192_1, 0.856_171_1, 0.972_290_95, 0.995_288_5];
    let mut out = [A, B];
    let mut i = 0;
    while i < 8 {
        out[i / 4][i % 4] *= out[i / 4][i % 4];
        i += 1;
    }
    out
};
/// At higher rates they would only be right from higher up on. There a design
/// is worked out that begins at 48 Hz as they do.
pub(super) fn turns(rate: Rate, times: usize) -> Turns {
    if rate.fold() == 1 {
        return TURNS;
    }
    let [ahead, behind] = crate::audio::sound::fx::quarters(48. / (rate.f64() * times as f64), 4);
    [behind, ahead].map(|all| std::array::from_fn(|i| all[i]))
}
/// Two copies of a signal, the second a quarter turn behind the first at every
/// frequency that can be heard. Two chains of all-passes.
#[inline(always)]
pub(super) fn quarter(s: &mut [f32], x: f32, turns: &Turns) -> (f32, f32) {
    #[inline(always)]
    fn chain(s: &mut [f32], x: f32, coefs: [f32; 4]) -> f32 {
        let mut y = x;
        for (k, a) in coefs.into_iter().enumerate() {
            // What came in two frames ago, and what went out: the output of
            // one stage is the input of the next.
            let (x2, y2) = (s[k * 2 + 1], s[k * 2 + 3]);
            let z = a * (y + y2) - x2;
            (s[k * 2 + 1], s[k * 2]) = (s[k * 2], flush(y));
            y = z;
        }
        (s[9], s[8]) = (s[8], flush(y));
        y
    }
    let (one, rest) = s.split_at_mut(10);
    let (two, rest) = rest.split_at_mut(10);
    let a = chain(one, x, turns[0]);
    let b = chain(two, x, turns[1]);
    let real = rest[0];
    rest[0] = flush(a);
    (real, b)
}
/// Weights of the input and the four stages behind it.
const MIXES: [[f32; 5]; 15] = [
    [0., 1., 0., 0., 0.],
    [0., 0., 1., 0., 0.],
    [0., 0., 0., 1., 0.],
    [0., 0., 0., 0., 1.],
    [1., -1., 0., 0., 0.],
    [1., -2., 1., 0., 0.],
    [1., -3., 3., -1., 0.],
    [1., -4., 6., -4., 1.],
    [0., 2., -2., 0., 0.],
    [0., 0., 4., -8., 4.],
    [0., 0., 0., 3., -3.],
    [0., 3., -9., 9., -3.],
    [1., -2., 2., 0., 0.],
    [0., 1., -2., 2., 0.],
    [1., -3., 6., -4., 0.],
];
/// Damping of the two-pole parts of a Butterworth filter, and whether there is
/// a single pole, too.
const PARTS: [(&[f32], bool); 6] = [
    (&[], true),
    (&[std::f32::consts::SQRT_2], false),
    (&[1.], true),
    (&[1.847_759, 0.765_366_9], false),
    (&[1.931_851_7, std::f32::consts::SQRT_2, 0.517_638_1], false),
    (
        &[1.961_570_6, 1.662_939_2, 1.111_140_5, 0.390_180_64],
        false,
    ),
];
/// Warped cutoffs for a setting in hertz and the input that moves it. Without
/// a cable there one number does for all frames.
#[inline(always)]
pub(super) fn corners(io: &Io, hz: f32, input: usize) -> Buf {
    if io.on & 1 << input == 0 {
        return [warp(hz.clamp(16., 20000.) / io.rate); N];
    }
    cutoffs(io, hz, &io.x[input][0])
}
/// Bounds a state without bending small ones much.
#[inline(always)]
fn tame(x: f32) -> f32 {
    3. * dsp::soft(x * (1. / 3.))
}
/// Two poles around one amplifier, the low-pass or the high-pass one first.
/// Gives what comes out behind the first, which is the filter's own kind, and
/// behind both, which is a band-pass.
#[inline(always)]
fn around(s: &mut [f32], x: f32, g: f32, k: f32, high: bool, clip: u8) -> (f32, f32) {
    let (part, rest) = (g / (1. + g), 1. / (1. + g));
    // What the states alone put into the way back.
    let held = rest
        * if high {
            s[1] - part * s[0]
        } else {
            rest * s[0] - s[1]
        };
    let u = (x + k * held) / (1. - k * part * rest);
    let u = match clip {
        0 => tame(u),
        1 => u.clamp(-1.5, 1.5),
        _ if u > 0. => dsp::soft(u),
        _ => u.max(-8.),
    };
    let mut pole = |n: usize, x: f32| {
        let v = (x - s[n]) * part;
        let low = v + s[n];
        s[n] = flush(low + v);
        low
    };
    if high {
        let first = u - pole(0, u);
        (first, pole(1, first))
    } else {
        let first = pole(0, u);
        (first, first - pole(1, first))
    }
}

impl Work<'_> {
    pub(super) fn tone(&mut self, io: &Io, out: &mut [Buf]) {
        let r = io.a..io.b;
        let x = io.x;
        let p = &self.p;
        let c = &mut self.cells[io.slot];
        match self.kind {
            Kind::Quadrature => {
                let Space::Numbers(all) = &mut *self.space else {
                    return;
                };
                let s = all.of(io.slot);
                for (ch, s) in s.chunks_exact_mut(QUARTER).enumerate().take(io.chans) {
                    for i in r.clone() {
                        let (a, b) = quarter(s, x[0][ch][i], &self.fixed.turns);
                        out[ch][i] = a;
                        out[2 + ch][i] = b;
                        out[4 + ch][i] = (a * a + b * b).sqrt();
                        out[6 + ch][i] = if a == 0. && b == 0. {
                            0.
                        } else {
                            fract(b.xatan2(a) / TAU + 1.)
                        };
                    }
                }
            }
            Kind::PassGate => {
                let up = reach(p[1] * 2.);
                let down = -6.9 / p[2].max(1.);
                for i in r {
                    let to = x[1][0][i].clamp(0., 1.);
                    if c.opened(to) {
                        c.attack = io.lane.open;
                    }
                    // Light goes out fast at first, then lingers.
                    let k = if to > c.level {
                        up
                    } else {
                        1. - dsp::exp(down * (0.5 + c.level))
                    };
                    c.level += (to - c.level) * k;
                    if c.level < 1e-4 && to == 0. {
                        c.level = 0.;
                    }
                    let light = c.level;
                    let octaves = if p[0] == 1. {
                        0.
                    } else {
                        (1. - light) * (3. + 6. * p[3])
                    };
                    let g = warp(18000. * exp2(-octaves) / io.rate);
                    let part = g / (1. + g);
                    let gain = if p[0] == 2. { 1. } else { light };
                    for ch in 0..io.chans {
                        let s = &mut c.s[ch];
                        let mut y = x[0][ch][i];
                        for s in &mut s[..2] {
                            let v = (y - *s) * part;
                            y = v + *s;
                            *s = flush(y + v);
                        }
                        out[ch][i] = y * gain;
                    }
                    out[2][i] = light;
                }
            }
            Kind::Smear => {
                let Space::Numbers(all) = &mut *self.space else {
                    return;
                };
                let s = all.of(io.slot);
                let count = p[1] as usize;
                let k = 1. / p[2];
                let g = corners(io, p[0], 1);
                let mut last = f32::NAN;
                let mut a = [0.; 3];
                for i in r {
                    if g[i] != last {
                        (last, a) = (g[i], simper(g[i], k));
                    }
                    for ch in 0..io.chans {
                        let dry = x[0][ch][i];
                        let mut y = dry;
                        for s in s[ch * 128..][..count * 2].chunks_exact_mut(2) {
                            y -= 2. * k * svf(s, y, &a).0;
                        }
                        out[ch][i] = dry + (y - dry) * p[3];
                    }
                }
            }
            Kind::Slopes => {
                let (parts, single) = PARTS[p[2] as usize];
                let high = p[1] > 0.;
                let g = corners(io, p[0], 1);
                let mut a = [[0.; 3]; 4];
                let mut last = f32::NAN;
                for i in r {
                    if g[i] != last {
                        last = g[i];
                        for (a, k) in a.iter_mut().zip(parts) {
                            *a = simper(last, *k);
                        }
                    }
                    for ch in 0..io.chans {
                        let s = &mut c.s[ch];
                        let mut y = x[0][ch][i];
                        if single {
                            let v = (y - s[8]) * (last / (1. + last));
                            let low = v + s[8];
                            s[8] = flush(low + v);
                            y = if high { y - low } else { low };
                        }
                        for (n, k) in parts.iter().enumerate() {
                            let (band, low) = svf(&mut s[n * 2..n * 2 + 2], y, &a[n]);
                            y = if high { y - k * band - low } else { low };
                        }
                        out[ch][i] = y;
                    }
                }
            }
            Kind::WarmLadder => {
                let rates = &mut self.fast[io.slot * 2..][..2];
                let hz = corners(io, p[0], 1);
                let mut last = (f32::NAN, 0.);
                for i in r {
                    // From the warped cutoff back to an angle at twice the rate.
                    let g = if hz[i] == last.0 {
                        last.1
                    } else {
                        last = (hz[i], 1. - dsp::exp(-hz[i].min(4.).xatan()));
                        last.1
                    };
                    let k = 4.4 * (p[1] + x[2][0][i]).clamp(0., 1.);
                    let warm = p[3];
                    for ch in 0..io.chans {
                        let mut raw = [0.; 2];
                        rates[ch].up(x[0][ch][i] * p[2], &mut raw);
                        let s = &mut c.s[ch];
                        for y in &mut raw {
                            // Half a frame of delay in the loop, not a whole one.
                            let back = 0.5 * (s[3] + s[4]);
                            s[4] = s[3];
                            let mut wave = dsp::soft(*y - k * (back - 0.3 * *y));
                            for s in &mut s[..4] {
                                *s = flush(*s + g * (wave - dsp::soft(*s)));
                                wave = dsp::soft(*s);
                            }
                            // A little of the second harmonic, as from a desk.
                            let m = s[3];
                            *y = m + warm * (dsp::soft(m * (1. + warm) + 0.15 * m * m) - m);
                        }
                        out[ch][i] = rates[ch].down(&raw);
                    }
                }
            }
            _ => {
                let g = corners(io, p[0], 1);
                let third = &x[2][0];
                match self.kind {
                    Kind::PoleMix => {
                        let mix = MIXES[p[3] as usize];
                        for i in r {
                            let k = 4.2 * (p[1] + third[i]).clamp(0., 1.);
                            let a = g[i] / (1. + g[i]);
                            let turn = 1. / (1. + k * a * a * a * a);
                            for ch in 0..io.chans {
                                let s = &mut c.s[ch];
                                let rest = (((a * s[0] + s[1]) * a + s[2]) * a + s[3]) * (1. - a);
                                let mut y = tame((x[0][ch][i] * p[2] - k * rest) * turn);
                                let mut sum = y * mix[0];
                                for (s, m) in s[..4].iter_mut().zip(&mix[1..]) {
                                    let v = (y - *s) * a;
                                    y = v + *s;
                                    *s = flush(y + v);
                                    sum += y * m;
                                }
                                out[ch][i] = sum;
                            }
                        }
                    }
                    Kind::SallenKey => {
                        let (model, clip) = (p[3] as u8, p[4] as u8);
                        let rounds = 1 + model as usize % 2;
                        let (high, band) = (model / 2 == 1, model / 2 == 2);
                        // Flat without resonance, singing with all of it.
                        let still = match model {
                            0 | 2 => 0.585_786,
                            1 | 3 => 1.234_633,
                            _ => 0.,
                        };
                        for i in r {
                            let q = (p[1] + third[i]).clamp(0., 1.);
                            let k = still + (2.03 - still) * q;
                            let part = g[i] / (1. + g[i]);
                            for ch in 0..io.chans {
                                let mut y = x[0][ch][i] * p[2];
                                let s = c.s[ch][..rounds * 3].chunks_exact_mut(3);
                                for (n, s) in s.enumerate() {
                                    // Of two rounds the first has the gentler
                                    // corner.
                                    let k = if !band && n + 1 < rounds {
                                        0.152_241
                                    } else {
                                        k
                                    };
                                    let v = (y - s[2]) * part;
                                    let low = v + s[2];
                                    s[2] = flush(low + v);
                                    let into = match (band, high) {
                                        (true, _) => y,
                                        (_, true) => y - low,
                                        _ => low,
                                    };
                                    let (own, both) = around(s, into, g[i], k, high, clip);
                                    y = if band { 2. * both } else { own };
                                }
                                out[ch][i] = y;
                            }
                        }
                    }
                    Kind::DriveSvf => {
                        let firm = io.now.rate.step(1.);
                        for i in r {
                            let k = 1.414 - 1.44 * (p[1] + third[i]).clamp(0., 1.);
                            let a = simper(g[i], k);
                            for ch in 0..io.chans {
                                let s = &mut c.s[ch];
                                let x = x[0][ch][i] * p[2];
                                let v3 = x - s[1];
                                let v1 = a[0] * s[0] + a[1] * v3;
                                let v2 = s[1] + a[1] * s[0] + a[2] * v3;
                                // Both states run into the rails, softly.
                                s[0] = flush(rough::held(2. * v1 - s[0], firm));
                                s[1] = flush(rough::held(2. * v2 - s[1], firm));
                                out[ch][i] = v2;
                                out[2 + ch][i] = v1;
                                out[4 + ch][i] = x - k * v1 - v2;
                                out[6 + ch][i] = x - k * v1;
                            }
                        }
                    }
                    Kind::Nodes => {
                        let even = f32::from(u8::from(p[5] > 0.));
                        for i in r {
                            let wide = (p[4] + third[i]).clamp(-1., 1.);
                            if !c.moved([g[i], wide, p[3] + even * 4.]) {
                                // As on the frame before.
                            } else {
                                c.k[12..15].copy_from_slice(&simper(g[i], 1.2));
                                for n in 0..3 {
                                    let odd = 2. * n as f32 + 1. + even;
                                    let g = g[i] * exp2(odd.xlog2() * wide * 1.5);
                                    // Turned, some of the peaks push where the
                                    // others pull.
                                    let sign = dsp::sin(0.25 + p[3] * (n as f32 + 1.) * 0.25);
                                    c.k[n * 4..n * 4 + 3]
                                        .copy_from_slice(&simper(g.min(20.), 0.18));
                                    c.k[n * 4 + 3] = sign;
                                }
                            }
                            let (peaks, outer) = c.k.split_at(12);
                            for ch in 0..io.chans {
                                let s = &mut c.s[ch];
                                let u = dsp::soft(x[0][ch][i] * p[1] + p[2] * 0.9 * s[12]);
                                let low = svf(&mut s[..2], u, outer).1;
                                let mut ring = 0.;
                                for (n, a) in peaks.chunks_exact(4).enumerate() {
                                    let s = &mut s[2 + n * 2..4 + n * 2];
                                    ring += 0.18 * svf(s, low, a).0 * a[3];
                                }
                                s[12] = flush(tame(ring * 2.));
                                out[ch][i] = low + ring;
                            }
                        }
                    }
                    Kind::Peaks => {
                        for i in r {
                            let bright = (p[4] + third[i]).clamp(-1., 1.);
                            if c.moved([g[i], bright, p[1] + p[5] * 4.]) {
                                c.k[9..12].copy_from_slice(&simper(g[i], 1.));
                                let k = 0.35 * exp2(-5. * p[1]);
                                c.k[12] = p[1] * k.sqrt();
                                for m in 0..3 {
                                    let n = m as f32;
                                    let slide = bright * (n + 1.) * 0.8;
                                    let pull = (n - 1.) * (1. - bright) * 0.8;
                                    let by = match p[5] as u8 {
                                        0 => slide,
                                        1 => pull,
                                        _ => slide + pull,
                                    };
                                    let a = simper((g[i] * exp2(by)).clamp(1e-3, 20.), k);
                                    c.k[m * 3..m * 3 + 3].copy_from_slice(&a);
                                }
                            }
                            let (peaks, outer) = c.k.split_at(9);
                            for ch in 0..io.chans {
                                let s = &mut c.s[ch];
                                let u = tame(x[0][ch][i] * p[2]);
                                let (band, low) = svf(&mut s[..2], u, outer);
                                let mut y = if p[3] > 0. { band } else { low };
                                for (n, a) in peaks.chunks_exact(3).enumerate() {
                                    let s = &mut s[2 + n * 2..4 + n * 2];
                                    y += outer[3] * svf(s, u, a).0;
                                }
                                out[ch][i] = tame(y);
                            }
                        }
                    }
                    _ => {
                        // A second filter in the way back.
                        let nature = p[4] as u8;
                        let hz = corners(io, p[3], 2);
                        let slow = io.now.rate.ease(0.002);
                        // Half of it rings, and all of it howls.
                        let back = 3.2 * p[2] * p[2].abs();
                        for i in r {
                            let outer = simper(g[i], 0.9);
                            let part = hz[i] / (1. + hz[i]);
                            let inner = simper(hz[i], if nature == 1 { 0.25 } else { 1.2 });
                            for ch in 0..io.chans {
                                let s = &mut c.s[ch];
                                let u = tame(x[0][ch][i] * p[1] + back * s[12]);
                                let low = svf(&mut s[..2], u, &outer).1;
                                let ring = match nature {
                                    0 => {
                                        let v = (low - s[2]) * part;
                                        let y = v + s[2];
                                        s[2] = flush(y + v);
                                        // Without a steady part to run away with.
                                        s[3] = flush(s[3] + (y - s[3]) * slow);
                                        y - s[3]
                                    }
                                    1 => 0.25 * svf(&mut s[4..6], low, &inner).0,
                                    _ => {
                                        let y = 1.2 * svf(&mut s[4..6], low, &inner).0;
                                        dsp::sin(y * 0.6)
                                    }
                                };
                                s[12] = flush(dsp::soft(ring));
                                out[ch][i] = low;
                            }
                        }
                    }
                }
            }
        }
    }
}
