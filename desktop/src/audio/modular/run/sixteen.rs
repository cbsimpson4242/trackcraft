// SPDX-License-Identifier: GPL-3.0-or-later
//! A filter of two poles, or twice that, that can be any of the sixteen usual
//! ones. All of them are made from the same trapezoidal integrators, whose
//! states cannot grow while the settings move, however fast they do.
use super::*;

pub const TYPES: &[&str] = &[
    "Low 12 dB",
    "Low 24 dB",
    "High 12 dB",
    "High 24 dB",
    "Band 6 dB",
    "Band 12 dB",
    "Notch",
    "Wide notch",
    "Peak",
    "Low shelf",
    "High shelf",
    "Tilt",
    "All-pass 180",
    "All-pass 360",
    "Low 6 dB",
    "High 6 dB",
];
/// What the types are called in code.
pub mod sort {
    pub const LOW: usize = 0;
    pub const LOW_STEEP: usize = 1;
    pub const HIGH: usize = 2;
    pub const HIGH_STEEP: usize = 3;
    pub const BAND: usize = 4;
    pub const BAND_STEEP: usize = 5;
    pub const NOTCH: usize = 6;
    pub const NOTCH_WIDE: usize = 7;
    pub const PEAK: usize = 8;
    pub const LOW_SHELF: usize = 9;
    pub const HIGH_SHELF: usize = 10;
    pub const TILT: usize = 11;
    #[cfg(test)]
    pub const PASS: usize = 12;
    pub const PASS_TWICE: usize = 13;
    pub const LOW_SINGLE: usize = 14;
    pub const HIGH_SINGLE: usize = 15;
}
use sort::*;

/// Damping of both stages: flat without resonance, and close to ringing with
/// all of it. Steep ones are a Butterworth filter of four poles.
fn damping(kind: usize, resonance: f32) -> [f32; 2] {
    let open = 1. - 0.99 * resonance.clamp(0., 1.);
    match kind {
        LOW_STEEP | HIGH_STEEP => [1.847_759 * open, 0.765_366_9 * open],
        _ => [std::f32::consts::SQRT_2 * open; 2],
    }
}
/// Weights of the input, the band and the low output of a stage, and what the
/// cutoff is multiplied by. `boost` is the square root of the gain.
#[inline(always)]
fn weights(kind: usize, k: f32, boost: f32) -> ([f32; 3], f32, f32) {
    match kind {
        LOW | LOW_STEEP => ([0., 0., 1.], 1., k),
        HIGH | HIGH_STEEP => ([1., -k, -1.], 1., k),
        BAND | BAND_STEEP => ([0., k, 0.], 1., k),
        NOTCH | NOTCH_WIDE => ([1., -k, 0.], 1., k),
        PEAK => {
            let k = k / boost;
            ([1., k * (boost * boost - 1.), 0.], 1., k)
        }
        LOW_SHELF => (
            [1., k * (boost - 1.), boost * boost - 1.],
            1. / boost.sqrt(),
            k,
        ),
        HIGH_SHELF => (
            [boost * boost, k * (1. - boost) * boost, 1. - boost * boost],
            boost.sqrt(),
            k,
        ),
        _ => ([1., -2. * k, 0.], 1., k),
    }
}
fn twice(kind: usize) -> bool {
    matches!(
        kind,
        LOW_STEEP | HIGH_STEEP | BAND_STEEP | NOTCH_WIDE | PASS_TWICE
    )
}
/// Those with a single pole.
fn single(kind: usize) -> bool {
    matches!(kind, TILT | LOW_SINGLE | HIGH_SINGLE)
}

impl Work<'_> {
    /// Cutoff, Resonance, Gain and Type. Inputs are the sound, octaves of the
    /// cutoff, resonance and gain.
    pub(super) fn sixteen(&mut self, io: &Io, out: &mut [Buf]) {
        let (c, p) = (&mut self.cells[io.slot], &self.p);
        let kind = (p[3] as usize).min(TYPES.len() - 1);
        let moves = io.on & 14 != 0;
        let base = p[2].max(1e-4).xlog2();
        let key = [p[0], p[1], p[2] + 64. * kind as f32];
        if moves {
            c.mark[0] = f32::NAN;
        } else if c.moved(key) {
            c.n[0] = 0;
        }
        for i in io.a..io.b {
            if moves || c.n[0] == 0 {
                c.n[0] = 1;
                let hz = (p[0] * exp2(io.x[1][0][i])).clamp(16., 20000.);
                let g = warp(hz / io.rate);
                // A full signal is worth 24 dB.
                let gain = base + io.x[3][0][i] * 3.986_313_7;
                let boost = exp2(gain.clamp(-6., 6.) * 0.5);
                let k = damping(kind, p[1] + io.x[2][0][i]);
                for (n, k) in k.into_iter().enumerate() {
                    let at = &mut c.k[n * 6..n * 6 + 6];
                    if single(kind) {
                        let a = g / (1. + g);
                        let (low, high) = match kind {
                            LOW_SINGLE => (1., 0.),
                            HIGH_SINGLE => (0., 1.),
                            _ => (1. / boost, boost),
                        };
                        at.copy_from_slice(&[a, low, high, 0., 0., 0.]);
                    } else {
                        let (mix, by, k) = weights(kind, k, boost);
                        at[..3].copy_from_slice(&simper(g * by, k));
                        at[3..].copy_from_slice(&mix);
                    }
                }
            }
            for ch in 0..io.chans {
                let s = &mut c.s[ch];
                let x = io.x[0][ch][i];
                out[ch][i] = if single(kind) {
                    let v = (x - s[0]) * c.k[0];
                    let low = v + s[0];
                    s[0] = flush(low + v);
                    low * c.k[1] + (x - low) * c.k[2]
                } else {
                    let mut y = x;
                    for n in 0..1 + usize::from(twice(kind)) {
                        let k = &c.k[n * 6..n * 6 + 6];
                        let (band, low) = svf(&mut s[n * 2..n * 2 + 2], y, &k[..3]);
                        y = y * k[3] + band * k[4] + low * k[5];
                    }
                    y
                };
            }
        }
    }
}

/// How loud a frequency comes out, as a factor. `gain` is in decibels.
pub fn response(kind: usize, hz: f32, set: [f32; 3], rate: f32) -> f32 {
    let [cutoff, resonance, gain] = set;
    let g = |hz: f32| (std::f64::consts::PI * (hz / rate).clamp(1e-5, 0.49) as f64).xtan();
    // Where it is on the axis of the filter it was modelled on.
    let w = g(hz) / g(cutoff);
    let boost = 10f64.xpowf(gain as f64 / 40.);
    if single(kind) {
        let (low, high) = match kind {
            LOW_SINGLE => (1., 0.),
            HIGH_SINGLE => (0., 1.),
            _ => (1. / boost, boost),
        };
        return ((low * low + high * high * w * w) / (1. + w * w)).sqrt() as f32;
    }
    let mut out = 1.;
    let k = damping(kind, resonance);
    for k in &k[..1 + usize::from(twice(kind))] {
        let (mix, by, k) = weights(kind, *k, boost as f32);
        let (w, k) = (w / by as f64, k as f64);
        let [m0, m1, m2] = mix.map(f64::from);
        // (m0 (1 - w²) + m2) + j w (m0 k + m1), over 1 - w² + j w k
        let near = 1. - w * w;
        let up = (m0 * near + m2).xhypot(w * (m0 * k + m1));
        out *= up / near.xhypot(w * k).max(1e-12);
    }
    out as f32
}
