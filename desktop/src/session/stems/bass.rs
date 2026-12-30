// SPDX-License-Identifier: GPL-3.0-or-later
//! The bass: the lowest strong row of harmonics in what holds on.
//!
//! No fixed frequency parts it from the rest. A track follows the lowest row
//! from step to step, everything that is held below it and a little above it is
//! bass, and of its overtones as much as fits a row that gets weaker. What a
//! kick drum has down there does not hold on, so it is not in the picture that
//! this looks at.
use super::spectrum::{rise, Grid, Sizes};
use crate::audio::exact::Exact;

/// Candidates in an octave.
const FINE: f64 = 48.;
/// Lowest and highest pitch that is looked for, and where a pitch begins to
/// count for less, in Hz.
const LOW: f64 = 28.;
const HIGH: f64 = 260.;
const SURE: f64 = 110.;
/// Overtones that belong to it, and where they end.
const TONES: usize = 12;
const TOP: f64 = 1200.;

/// The way through a table of scores that is best as a whole: big jumps cost as
/// much as leaving and coming back.
pub fn path(score: &Grid, step: f32, jump: f32) -> Vec<usize> {
    let (steps, n) = (score.steps(), score.bins);
    if steps == 0 || n == 0 {
        return vec![];
    }
    let mut best = score.row(0).to_vec();
    let mut from = vec![0u32; steps * n];
    let reach = (jump / step) as usize;
    for t in 1..steps {
        let top = (0..n).fold(0, |a, b| if best[b] > best[a] { b } else { a });
        let mut next = vec![0f32; n];
        for (j, y) in next.iter_mut().enumerate() {
            let (mut value, mut at) = (best[top] - jump, top);
            let near = best.iter().enumerate().take(j + reach + 1);
            for (i, was) in near.skip(j.saturating_sub(reach)) {
                let v = was - step * i.abs_diff(j) as f32;
                if v > value {
                    (value, at) = (v, i);
                }
            }
            from[t * n + j] = at as u32;
            *y = value + score.row(t)[j];
        }
        best = next;
    }
    let mut at = (0..n).fold(0, |a, b| if best[b] > best[a] { b } else { a });
    let mut out = vec![0; steps];
    for t in (0..steps).rev() {
        out[t] = at;
        at = from[t * n + at] as usize;
    }
    out
}
/// The strongest value close to a place between bins.
pub fn near(row: &[f32], at: f64) -> f32 {
    let k = at.round().max(0.) as usize;
    let all = k.saturating_sub(1)..(k + 2).min(row.len());
    row.get(all)
        .map_or(0., |r| r.iter().fold(0., |a: f32, b| a.max(*b)))
}
/// The top of the peak close to a place between bins.
pub fn peak(row: &[f32], at: f64) -> f64 {
    let k = at.round().max(1.) as usize;
    let all = k.saturating_sub(1).max(1)..(k + 2).min(row.len() - 1);
    let Some(k) = all.max_by(|a, b| row[*a].total_cmp(&row[*b])) else {
        return at;
    };
    let ln = |x: f32| (x as f64).max(1e-12).xln();
    let (a, b, c) = (ln(row[k - 1]), ln(row[k]), ln(row[k + 1]));
    let bend = a - 2. * b + c;
    match bend < -1e-9 {
        true => k as f64 + (0.5 * (a - c) / bend).clamp(-0.5, 0.5),
        false => k as f64,
    }
}

/// The pitch at every step, or none, and how sure it is.
pub fn track(x: &Grid, s: &Sizes, n: usize) -> Vec<Option<(f64, f32)>> {
    let count = ((HIGH / LOW).xlog2() * FINE) as usize + 1;
    let pitch = |c: usize| LOW * (c as f64 / FINE).xexp2();
    let mut score = Grid::new(x.steps(), count);
    for t in 0..x.steps() {
        let row = x.row(t);
        for (c, y) in score.row_mut(t).iter_mut().enumerate() {
            let hz = pitch(c);
            let tones = [(1., 1.), (2., 0.45), (3., 0.3), (4., 0.2)];
            let sum: f32 = tones
                .iter()
                .map(|(k, w)| w * near(row, s.bin(hz * k, n)).sqrt())
                .sum();
            // The higher it lies, the more likely it is the bottom of a chord.
            let low = 1. - rise(hz as f32, SURE as f32, HIGH as f32);
            *y = sum * low;
        }
    }
    let most = score.data.iter().fold(0f32, |a, b| a.max(*b));
    if most <= 0. {
        return vec![None; x.steps()];
    }
    score.data.iter_mut().for_each(|v| *v /= most);
    let way = path(&score, 0.02, 0.3);
    way.iter()
        .enumerate()
        .map(|(t, &c)| {
            let sure = rise(score.row(t)[c], 0.12, 0.3);
            let at = peak(x.row(t), s.bin(pitch(c), n));
            (sure > 0.).then_some((at, sure))
        })
        .collect()
}
/// The share of every bin that is bass, of what holds on.
pub fn mask(x: &Grid, s: &Sizes, n: usize) -> Grid {
    let mut out = Grid::new(x.steps(), x.bins);
    for (t, found) in track(x, s, n).into_iter().enumerate() {
        let Some((at, sure)) = found else { continue };
        let row = x.row(t);
        let y = out.row_mut(t);
        // All that is held up to a little over the lowest tone.
        let wide = (at * 0.45).clamp(2.5, 8.);
        for (k, y) in y.iter_mut().enumerate() {
            let over = k as f64 - at;
            if over > wide * 1.5 {
                break;
            }
            *y = sure * (1. - rise(over as f32, wide as f32, wide as f32 * 1.5));
        }
        let mut most = near(row, at);
        for tone in 2..=TONES {
            let middle = at * tone as f64;
            let hz = middle * s.rate / n as f64;
            if hz > TOP {
                break;
            }
            // An overtone that is louder than the one below it has company.
            let here = near(row, middle);
            let own = here.min(most * 0.8);
            most = own.max(most * 0.3);
            let share = if here > 0. { own / here } else { 0. };
            let share = share * share * (1. - rise(hz as f32, 500., TOP as f32));
            let from = (middle - 3.5).max(0.) as usize;
            for k in from..(middle as usize + 5).min(y.len()) {
                let off = (k as f64 - middle).abs() as f32;
                let gain = sure * share * (1. - rise(off, 1.8, 3.4));
                y[k] = y[k].max(gain);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_ignores_one_step_that_leads_astray_and_follows_a_note() {
        let mut g = Grid::new(20, 100);
        for t in 0..20 {
            g.row_mut(t)[if t < 10 { 30 } else { 70 }] = 1.;
        }
        g.row_mut(5)[30] = 0.;
        g.row_mut(5)[90] = 0.4;
        let way = path(&g, 0.02, 0.3);
        assert!(way[..10].iter().all(|c| *c == 30) && way[10..].iter().all(|c| *c == 70));
        assert!(path(&Grid::default(), 0.02, 0.3).is_empty());
    }
    #[test]
    fn a_peak_between_two_bins_is_found() {
        let row: Vec<f32> = (0..32)
            .map(|k| (-(k as f32 - 12.3).powi(2) / 2.).exp())
            .collect();
        assert!((peak(&row, 12.) - 12.3).abs() < 0.01);
        assert!((peak(&row, 13.) - 12.3).abs() < 0.01);
    }
}
