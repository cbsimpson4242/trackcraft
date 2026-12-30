// SPDX-License-Identifier: GPL-3.0-or-later
//! A wavetable out of a recording. The sound is measured at places that are
//! evenly far apart: how loud each harmonic of its pitch is there, and where
//! in its swing. Each place becomes a cycle.
use super::*;
use crate::session::{
    analysis::{self, hertz, Pitch},
    RATE,
};

/// Samples of a cycle that is made here.
const SIZE: usize = 2048;
/// Sound that the pitch of one place is found in, in frames.
const NEAR: usize = 8192;
/// Periods that one place is measured over. A period more or less would do
/// for a steady sound, and more would smear one that moves.
const PERIODS: f64 = 4.;
/// Cycles that are made when nobody says how many.
#[allow(dead_code)] // Classic cuts none.
pub const CYCLES: usize = 64;

/// Cut interleaved stereo frames into at most `count` cycles at the pitch they
/// have. That is returned too, in semitones as keys are counted.
pub fn cut(name: &str, frames: &[f32], count: usize) -> Result<(Own, f64)> {
    ensure!(frames.iter().all(|x| x.is_finite()), "Damaged audio");
    let pitch = analysis::pitch(frames).filter(|p| p.certainty >= Pitch::LEAST);
    let key = pitch
        .context("No steady pitch was found. Mark a part that holds one note")?
        .key;
    let mono: Vec<f32> = frames
        .chunks_exact(2)
        .map(|f| (f[0] + f[1]) * 0.5)
        .collect();
    let len = mono.len() as f64;
    let whole = RATE as f64 / hertz(key);
    ensure!(len >= whole * 2., "This part is shorter than two periods");
    // More cycles than the sound has periods would say nothing new.
    let count = count.clamp(1, MOST).min((len / whole) as usize);
    let mut pcm = Vec::with_capacity(count * SIZE);
    // How the last cycle stood, for those without a fundamental to go by.
    let mut last: Option<Harmonics> = None;
    for i in 0..count {
        // The middle of equal parts, but never so close to an end that the
        // window reaches past it.
        let mut period = whole;
        let middle = (i as f64 + 0.5) / count as f64 * len;
        if frames.len() / 2 > NEAR {
            let from = (middle - NEAR as f64 / 2.).clamp(0., len - NEAR as f64) as usize;
            // A sound may bend, but not leap to something else.
            let here = analysis::pitch(&frames[from * 2..(from + NEAR) * 2]);
            if let Some(p) = here.filter(|p| (p.key - key).abs() < 2. && p.certainty > 0.8) {
                period = RATE as f64 / hertz(p.key);
            }
        }
        let wide = (period * PERIODS).min(len);
        let wide = (wide / period).floor().max(1.) * period;
        let middle = middle.clamp(wide / 2., (len - wide / 2.).max(wide / 2.));
        let mut h = measure(&mono, middle, wide, period);
        turn(&mut h, last.as_ref());
        pcm.extend(cycle(&h));
        last = Some(h);
    }
    Ok((Own::new(name, &pcm, SIZE)?, key))
}

/// The harmonics around one place, through a window that has no share of any
/// other harmonic as long as the sound repeats itself.
fn measure(x: &[f32], middle: f64, wide: f64, period: f64) -> Harmonics {
    let top = ((period / 2. * 0.98) as usize).clamp(1, RICH);
    let from = (middle - wide / 2.).max(0.);
    let range = from.ceil() as usize..((from + wide).ceil() as usize).min(x.len());
    let window: Vec<f64> = range
        .clone()
        .map(|i| 1. - (TAU * (i as f64 - from) / wide).xcos())
        .collect();
    let all: f64 = window.iter().sum();
    let heard: Vec<f64> = x[range.clone()]
        .iter()
        .zip(&window)
        .map(|(x, w)| *x as f64 * w * 2. / all.max(1e-9))
        .collect();
    let (mut s, mut c) = (vec![0.; top + 1], vec![0.; top + 1]);
    for h in 1..=top {
        let step = TAU * h as f64 / period;
        let (sin, cos) = step.xsin_cos();
        let (mut b, mut a) = (step * (range.start as f64 - from)).xsin_cos();
        for y in &heard {
            s[h] += y * b;
            c[h] += y * a;
            (a, b) = (a * cos - b * sin, b * cos + a * sin);
        }
    }
    (s, c)
}
/// Turn a cycle so that its fundamental starts at zero and rises. Without one
/// that is worth it, turn it to where it is most like the one before.
fn turn(now: &mut Harmonics, last: Option<&Harmonics>) {
    let size = |h: usize| now.0[h].xhypot(now.1[h]);
    let all = (1..now.0.len()).map(size).fold(0f64, f64::max);
    let by = match last {
        Some(last) if size(1) < all * 0.05 => {
            let top = now.0.len().min(last.0.len()).min(64);
            let like = |by: f64| -> f64 {
                let each = (1..top).map(|h| {
                    let (sin, cos) = (h as f64 * by).xsin_cos();
                    let s = now.0[h] * cos - now.1[h] * sin;
                    let c = now.1[h] * cos + now.0[h] * sin;
                    s * last.0[h] + c * last.1[h]
                });
                each.sum()
            };
            let steps = (0..512).map(|i| i as f64 / 512. * TAU);
            steps
                .map(|by| (by, like(by)))
                .fold((0., f64::MIN), |a, b| if b.1 > a.1 { b } else { a })
                .0
        }
        _ => -now.1[1].xatan2(now.0[1]),
    };
    for h in 1..now.0.len() {
        let (sin, cos) = (h as f64 * by).xsin_cos();
        let (s, c) = (now.0[h], now.1[h]);
        (now.0[h], now.1[h]) = (s * cos - c * sin, c * cos + s * sin);
    }
}
/// One cycle of these harmonics.
fn cycle((s, c): &Harmonics) -> Vec<f32> {
    let (mut re, mut im) = (vec![0.; SIZE], vec![0.; SIZE]);
    for h in 1..s.len().min(SIZE / 2) {
        (re[h], im[h]) = (c[h], -s[h]);
    }
    dsp::fft(&mut re, &mut im, 1.);
    re.iter().map(|x| *x as f32).collect()
}
