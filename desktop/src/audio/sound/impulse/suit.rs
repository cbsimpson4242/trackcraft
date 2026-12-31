// SPDX-License-Identifier: GPL-3.0-or-later
//! Impulses are worked out and kept at the rate of files, so that a space is the
//! same one in every project. Here one becomes what does the same at another
//! rate.
//!
//! An impulse often begins with its loudest frame. A filter that is even around
//! its middle would need what lies before that, or be late. So this one answers
//! as soon as its response allows, which turns the last octave a little and
//! leaves the level of everything up to twenty kilohertz as it was.
use super::super::fft::Fft;
use crate::{audio::exact::Exact, session::Rate};

/// Up to there nothing is lost, as a share of what the lower rate can hold.
const PASS: f64 = 20_000. / 22_050.;
/// Logarithm of what is left beyond it: 120 decibels less.
const STOP: f64 = -13.815_510_557_964_274;
/// Length of the filter in frames at the rate of files, and of its soft end.
const TAPS: usize = 384;
const END: usize = 96;

fn gcd(a: usize, b: usize) -> usize {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}
/// The low-pass between both rates, in steps of which `up` are a frame at the
/// rate of files. Its sum is one.
fn filter(rate: Rate, up: usize) -> Vec<f32> {
    let taps = TAPS * up;
    let n = (taps * 4).next_power_of_two();
    let stop = Rate::FILE.f64().min(rate.f64()) / 2.;
    let hz = Rate::FILE.f64() * up as f64 / n as f64;
    let mut re: Vec<f32> = (0..n)
        .map(|k| {
            let at = k.min(n - k) as f64 * hz / stop;
            let t = ((at - PASS) / (1. - PASS)).clamp(0., 1.);
            (STOP * (t * t * (3. - 2. * t))) as f32
        })
        .collect();
    let mut im = vec![0.; n];
    let fft = Fft::new(n);
    fft.back(&mut re, &mut im);
    for (i, x) in re.iter_mut().enumerate() {
        // What comes before zero goes onto what comes after.
        let fold = match i {
            0 => 1.,
            i if i < n / 2 => 2.,
            i if i == n / 2 => 1.,
            _ => 0.,
        };
        *x *= fold / n as f32;
    }
    im.fill(0.);
    fft.run(&mut re, &mut im);
    for (r, i) in re.iter_mut().zip(&mut im) {
        let (size, (sin, cos)) = (r.xexp(), i.xsin_cos());
        (*r, *i) = (size * cos, size * sin);
    }
    fft.back(&mut re, &mut im);
    re.truncate(taps);
    let end = END * up;
    for (i, x) in re.iter_mut().rev().take(end).enumerate() {
        *x *= i as f32 / end as f32;
    }
    let sum: f64 = re.iter().map(|x| f64::from(*x)).sum();
    re.iter_mut().for_each(|x| *x = (f64::from(*x) / sum) as f32);
    re
}
/// An impulse in interleaved stereo at the rate of files, for an engine at
/// another one. What goes through it is as loud as it would be there.
pub(super) fn suited(h: Vec<f32>, rate: Rate) -> Vec<f32> {
    if rate == Rate::FILE || h.is_empty() {
        return h;
    }
    let (from, to) = (Rate::FILE.usize(), rate.usize());
    let common = gcd(from, to);
    let (up, down) = (to / common, from / common);
    let filter = filter(rate, up);
    let frames = h.len() / 2;
    let n = ((frames + TAPS) * up).div_ceil(down);
    let mut out = Vec::with_capacity(n * 2);
    for i in 0..n {
        let at = i * down;
        let last = (at / up).min(frames - 1);
        let first = (at + 1).saturating_sub(filter.len()).div_ceil(up);
        let mut sum = [0f64; 2];
        for k in first..=last {
            let g = f64::from(filter[at - k * up]);
            sum[0] += g * f64::from(h[k * 2]);
            sum[1] += g * f64::from(h[k * 2 + 1]);
        }
        // `up` for the frames put between, and less for each as there are more.
        out.extend(sum.map(|v| (v * down as f64) as f32));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Gain of an impulse at a frequency, in decibels.
    fn db(h: &[f32], rate: Rate, hz: f64) -> f64 {
        let w = std::f64::consts::TAU * hz / rate.f64();
        let (mut re, mut im) = (0., 0.);
        for (i, f) in h.chunks(2).enumerate() {
            re += f64::from(f[0]) * (w * i as f64).cos();
            im -= f64::from(f[0]) * (w * i as f64).sin();
        }
        20. * re.hypot(im).log10()
    }

    #[test]
    fn an_impulse_does_the_same_at_every_rate_and_begins_as_soon() {
        // A click, and an echo that is a third as loud.
        let mut h = vec![0f32; 2000];
        (h[0], h[1]) = (1., -1.);
        h[600] = 0.33;
        for rate in Rate::ALL {
            let y = suited(h.clone(), rate);
            for hz in [40., 55., 440., 1000., 5000., 10_000., 15_000., 19_500.] {
                let (a, b) = (db(&h, Rate::FILE, hz), db(&y, rate, hz));
                assert!((a - b).abs() < 0.05, "{rate:?} {hz} Hz: {a} and {b}");
            }
            // The loudest frame of the click and of the echo.
            let peak = |from: usize, to: usize| {
                let all = (rate.of(from)..rate.of(to)).map(|i| (y[i * 2].abs(), i));
                all.max_by(|a, b| a.0.total_cmp(&b.0)).unwrap().1
            };
            let (first, echo) = (peak(0, 200), peak(200, 900));
            assert!(first as f64 / rate.f64() < 0.000_1, "{rate:?} {first}");
            assert!((echo - first).abs_diff(rate.of(300)) <= 1, "{rate:?} {echo}");
            assert!(y.chunks(2).all(|f| f[1].is_finite()));
        }
    }
}
