// SPDX-License-Identifier: GPL-3.0-or-later
//! The voice: one pitch that moves, with its row of overtones, in the middle.
//!
//! Three things speak for a voice. It is a comb: strong at every multiple of
//! one pitch and weak in between. Its pitch is never still, as that of a string
//! or an oscillator is. And in most stereo mixes it is the same on both sides.
//! A mono source says nothing about the third, so only the comb is left there,
//! and whatever shares its overtones comes along.
//!
//! Consonants have no pitch. They are taken from what sounds like noise, close
//! ahead of and behind a voice, where it comes up slowly. Hits do not.
use super::{
    bass::{near, path, peak},
    spectrum::{rise, Grid, Power, Sizes},
};
use crate::audio::exact::Exact;

const FINE: f64 = 72.;
const LOW: f64 = 75.;
const HIGH: f64 = 1000.;
/// Overtones that speak for a pitch, and how much less each does than the one
/// before it.
const TONES: usize = 14;
const LESS: f32 = 0.86;
/// Where the row ends.
const TOP: f64 = 10_000.;
/// Cents per second that a pitch moves by, on average: still, and sung.
const STILL: (f32, f32) = (130., 420.);
/// How much louder than its neighbours one overtone may be.
const ODD: f32 = 2.6;
/// Bins around an overtone that are all its own, and those behind them.
const WIDE: (f64, f64) = (0.9, 1.4);
/// What the sides have against each other, as a share of what they have in
/// common, where a bin begins to leave the middle and where it has left it.
const APART: (f32, f32) = (0.06, 0.36);

/// How much of each bin is the same on both sides, from the levels of what they
/// have in common and of what they do not. One everywhere for mono.
pub fn middle(p: &Power) -> Grid {
    let pairs = p.mid.data.iter().zip(&p.side.data);
    let share = |(m, s): (&f32, &f32)| match *m > 0. {
        true => {
            let r = (s / m).sqrt();
            1. - rise(r, APART.0, APART.1)
        }
        false => 0.,
    };
    Grid {
        bins: p.mid.bins,
        data: pairs.map(share).collect(),
    }
}
/// Whether the sides differ at all.
pub fn wide(p: &Power) -> bool {
    let sum = |g: &Grid| g.data.iter().map(|x| *x as f64).sum::<f64>();
    sum(&p.side) > sum(&p.mid) * 1e-5
}

/// A pitch at one step, as a place between bins, and how sure it is a voice.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sung {
    pub at: f64,
    pub sure: f32,
    /// How much of its pitch passes while the window looks, as a share.
    pub slide: f64,
}

/// Follow the strongest row that lies in the middle.
pub fn track(x: &Grid, middle: &Grid, s: &Sizes) -> Vec<Sung> {
    let (n, hop) = s.sung;
    let count = ((HIGH / LOW).xlog2() * FINE) as usize + 1;
    let pitch = |c: usize| LOW * (c as f64 / FINE).xexp2();
    // Weak overtones count as well, so that a loud one does not decide alone.
    let mut seen = x.clone();
    for (v, m) in seen.data.iter_mut().zip(&middle.data) {
        *v = (*v * m).sqrt();
    }
    let mut score = Grid::new(x.steps(), count);
    for t in 0..x.steps() {
        let row = seen.row(t);
        for (c, y) in score.row_mut(t).iter_mut().enumerate() {
            let one = s.bin(pitch(c), n);
            let (mut sum, mut weight) = (0., 1.);
            for k in 1..=TONES {
                let at = one * k as f64;
                if at * s.rate / n as f64 > TOP {
                    break;
                }
                let between = near(row, at - one / 2.) + near(row, at + one / 2.);
                sum += weight * (near(row, at) - 0.5 * between);
                weight *= LESS;
            }
            *y = sum.max(0.);
        }
    }
    let most = score.data.iter().fold(0f32, |a, b| a.max(*b));
    let mut out = vec![Sung::default(); x.steps()];
    if most <= 0. {
        return out;
    }
    score.data.iter_mut().for_each(|v| *v /= most);
    let way = path(&score, 0.012, 0.25);
    for (t, &c) in way.iter().enumerate() {
        // The overtones tell the pitch more exactly than the lowest tone.
        let (row, one) = (x.row(t), s.bin(pitch(c), n));
        let (mut sum, mut weight) = (0., 0.);
        for k in 1..=6 {
            let at = one * k as f64;
            let w = (near(row, at) * near(middle.row(t), at)) as f64 * k as f64;
            sum += w * peak(row, at) / k as f64;
            weight += w;
        }
        out[t].at = if weight > 0. { sum / weight } else { one };
        out[t].sure = rise(score.row(t)[c], 0.1, 0.28);
    }
    // Cents that it has moved by since the step before, but for jumps.
    let moved: Vec<Option<f32>> = (0..out.len())
        .map(|t| {
            let (a, b) = (out[t.checked_sub(1)?], out[t]);
            let cents = 1200. * (b.at / a.at).xlog2() as f32;
            (a.sure > 0. && b.sure > 0. && cents.abs() < 90.).then_some(cents)
        })
        .collect();
    let per = s.rate as f32 / hop as f32;
    let half = (0.22 * per).round() as usize;
    let sure: Vec<f32> = (0..out.len())
        .map(|t| {
            let near = &moved[t.saturating_sub(half)..(t + half + 1).min(moved.len())];
            let known: Vec<f32> = near.iter().flatten().map(|c| c.abs()).collect();
            if known.len() * 4 < near.len() {
                return 0.;
            }
            let speed = known.iter().sum::<f32>() / known.len() as f32 * per;
            rise(speed, STILL.0, STILL.1)
        })
        .collect();
    // Whoever has begun to sing goes on through a moment that is still.
    let reach = (0.25 * per).round() as usize;
    for t in 0..out.len() {
        let near = &sure[t.saturating_sub(reach)..(t + reach + 1).min(sure.len())];
        let near = near.iter().fold(0f32, |a, b| a.max(*b));
        out[t].sure *= near;
        let c = moved[t]
            .unwrap_or(0.)
            .abs()
            .max(moved.get(t + 1).copied().flatten().unwrap_or(0.).abs());
        out[t].slide = (c as f64 / 1200.).xexp2() - 1.;
    }
    out
}
/// The share of every bin that is voiced.
pub fn mask(x: &Grid, middle: &Grid, sung: &[Sung], s: &Sizes) -> Grid {
    let (n, hop) = s.sung;
    let mut out = Grid::new(x.steps(), x.bins);
    for (t, v) in sung.iter().enumerate().filter(|v| v.1.sure > 0.) {
        let (row, centre) = (x.row(t), middle.row(t));
        let top = s.bin(TOP, n).min(x.bins as f64 - 6.);
        let count = (top / v.at) as usize;
        let tones: Vec<f32> = (1..=count).map(|k| near(row, v.at * k as f64)).collect();
        let y = out.row_mut(t);
        for k in 1..=count {
            let at = v.at * k as f64;
            // One that stands out from its neighbours is not only the voice's.
            let mut around: Vec<f32> = tones[k.saturating_sub(3)..(k + 2).min(count)].to_vec();
            around.sort_by(f32::total_cmp);
            let usual = around[around.len() / 2] * ODD;
            let here = tones[k - 1];
            let share = if here > usual { usual / here } else { 1. };
            // A pitch that slides makes its higher overtones broad.
            let slide = v.slide * at * (n as f64 / hop as f64) * 0.35;
            let flat = (WIDE.0 + slide).min(v.at * 0.4);
            let edge = (flat + WIDE.1).min(v.at * 0.55);
            for j in (at - edge).max(0.) as usize..((at + edge) as usize + 2).min(y.len()) {
                let off = (j as f64 - at).abs() as f32;
                let gain = 1. - rise(off, flat as f32, edge as f32);
                y[j] = y[j].max(gain * share * v.sure * centre[j]);
            }
        }
    }
    out
}

/// The share of every bin of the short window that is a consonant. `x` is what
/// has no pitch, `voiced` how sure a voice is at each step of its own window.
pub fn breath(x: &[[f32; 2]], voiced: &[Sung], centre: &Grid, s: &Sizes) -> Grid {
    let (n, hop) = s.short;
    let bins = n / 2 + 1;
    let steps = x.len().div_ceil(hop) + 1;
    let mut out = Grid::new(steps, bins);
    // Level of what is high, in steps of a millisecond. Two differences leave
    // little of what is low.
    let small = (s.rate / 1000.).round() as usize;
    let mut bright = vec![0f32; x.len().div_ceil(small)];
    for i in 2..x.len() {
        let y = |i: usize| x[i][0] + x[i][1];
        let d = y(i) - 2. * y(i - 1) + y(i - 2);
        bright[i / small] += d * d;
    }
    bright.iter_mut().for_each(|b| *b = b.sqrt());
    let loudest = bright.iter().fold(0f32, |a, b| a.max(*b));
    if loudest <= 0. {
        return out;
    }
    // How long it takes to come up to each of its peaks.
    let smooth: Vec<f32> = (0..bright.len())
        .map(|i| {
            let near = &bright[i.saturating_sub(2)..(i + 3).min(bright.len())];
            near.iter().sum::<f32>() / near.len() as f32
        })
        .collect();
    let mut slow = vec![0f32; smooth.len()];
    let mut i = 0;
    while i < smooth.len() {
        let floor = loudest * 0.02;
        if smooth[i] < floor {
            i += 1;
            continue;
        }
        let from = i;
        while i < smooth.len() && smooth[i] >= floor {
            i += 1;
        }
        let part = &smooth[from..i];
        let top = part.iter().fold(0f32, |a, b| a.max(*b));
        // The steepest way up anywhere in it: a hit is there within a few
        // milliseconds.
        let step = 6.min(part.len());
        let steep = (0..part.len())
            .map(|j| part[j] - if j >= step { part[j - step] } else { 0. })
            .fold(0f32, f32::max);
        let share = 1. - rise(steep / top, 0.42, 0.72);
        let long = rise(part.len() as f32, 25., 45.) * (1. - rise(part.len() as f32, 260., 420.));
        slow[from..i].fill(share * long);
    }
    let reach = 0.17 * s.rate / s.sung.1 as f64;
    let low = s.bin(1800., n) as f32;
    let full = s.bin(3200., n) as f32;
    for t in 0..steps {
        let at = t * hop;
        let here = at as f64 / s.sung.1 as f64;
        let from = (here - reach).max(0.) as usize;
        let to = ((here + reach) as usize + 1).min(voiced.len());
        let beside = voiced[from.min(to)..to]
            .iter()
            .fold(0f32, |a, v| a.max(v.sure));
        let own = slow[(at / small).min(slow.len() - 1)];
        let gain = beside * own;
        if gain <= 0. {
            continue;
        }
        let centre = centre.row(t);
        for (k, y) in out.row_mut(t).iter_mut().enumerate() {
            *y = gain * rise(k as f32, low, full) * centre[k];
        }
    }
    out
}
