// SPDX-License-Identifier: GPL-3.0-or-later
//! Tones against hits. In a picture of the spectrum over time a held tone is a
//! line along time and a hit a line along frequency. A median along one of the
//! two keeps the lines that run that way and drops those that cross them.
use super::spectrum::{Grid, Power};

/// Medians of `half` values on each side of every one, fewer at both ends.
pub fn median(x: &[f32], half: usize, sorted: &mut Vec<f32>, out: &mut [f32]) {
    let place = |s: &[f32], v: f32| s.partition_point(|x| x.total_cmp(&v).is_lt());
    sorted.clear();
    for &v in x.iter().take(half) {
        sorted.insert(place(sorted, v), v);
    }
    for (i, y) in out.iter_mut().enumerate().take(x.len()) {
        if let Some(&v) = x.get(i + half) {
            sorted.insert(place(sorted, v), v);
        }
        if i > half {
            sorted.remove(place(sorted, x[i - half - 1]));
        }
        let n = sorted.len();
        *y = (sorted[(n - 1) / 2] + sorted[n / 2]) / 2.;
    }
}
pub fn along_time(x: &Grid, half: usize) -> Grid {
    let (steps, bins) = (x.steps(), x.bins);
    let mut out = Grid::new(steps, bins);
    let (mut line, mut done) = (vec![0.; steps], vec![0.; steps]);
    let mut sorted = Vec::with_capacity(2 * half + 2);
    for k in 0..bins {
        for (t, v) in line.iter_mut().enumerate() {
            *v = x.data[t * bins + k];
        }
        median(&line, half, &mut sorted, &mut done);
        for (t, v) in done.iter().enumerate() {
            out.data[t * bins + k] = *v;
        }
    }
    out
}
pub fn along_frequency(x: &Grid, half: usize) -> Grid {
    let mut out = Grid::new(x.steps(), x.bins);
    let mut sorted = Vec::with_capacity(2 * half + 2);
    for t in 0..x.steps() {
        median(x.row(t), half, &mut sorted, out.row_mut(t));
    }
    out
}
/// Level of every bin over both channels.
pub fn level(p: &Power) -> Grid {
    let pairs = p.mid.data.iter().zip(&p.side.data);
    Grid {
        bins: p.mid.bins,
        data: pairs.map(|(m, s)| (m + s).sqrt()).collect(),
    }
}
/// How much what has just come counts against a tone.
const SUDDEN: f32 = 1.5;
/// The share of every bin that holds on: 1 for a tone, 0 for a hit. What is
/// louder than the median along time has just come and will soon be gone, so it
/// counts against the tone. That tells a kick drum from the bass under it.
pub fn held(x: &Grid, (time, bins): (usize, usize)) -> Grid {
    let mut out = along_time(x, time);
    let across = along_frequency(x, bins);
    for ((h, v), x) in out.data.iter_mut().zip(&across.data).zip(&x.data) {
        let extra = (x - *h).max(0.) * SUDDEN;
        let (own, other) = (*h * *h, v * v + extra * extra);
        // Silence is held.
        *h = if own + other > 0. {
            own / (own + other)
        } else {
            1.
        };
    }
    out
}
/// Even out a mask a little in both directions, so that single bins that go on
/// and off do not ring.
pub fn soften(m: &mut Grid) {
    let (steps, bins) = (m.steps(), m.bins);
    let old = m.data.clone();
    let at = |t: usize, k: usize| old[t * bins + k];
    for t in 0..steps {
        let (a, b) = (t.saturating_sub(1), (t + 1).min(steps - 1));
        for k in 0..bins {
            let (i, j) = (k.saturating_sub(1), (k + 1).min(bins - 1));
            let beside = at(a, k) + at(b, k) + at(t, i) + at(t, j);
            m.data[t * bins + k] = at(t, k) * 0.5 + beside * 0.125;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_running_median_is_the_one_of_each_window() {
        let mut seed = 7u32;
        let x: Vec<f32> = (0..200)
            .map(|_| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                (seed >> 24) as f32
            })
            .collect();
        for half in [1, 2, 5, 30, 250] {
            let mut out = vec![0.; x.len()];
            median(&x, half, &mut vec![], &mut out);
            for (i, got) in out.iter().enumerate() {
                let mut all = x[i.saturating_sub(half)..(i + half + 1).min(x.len())].to_vec();
                all.sort_by(f32::total_cmp);
                let n = all.len();
                assert_eq!(*got, (all[(n - 1) / 2] + all[n / 2]) / 2., "{half} {i}");
            }
        }
    }
    #[test]
    fn a_line_along_time_is_held_and_one_along_frequency_is_not() {
        let mut x = Grid::new(60, 80);
        for t in 0..60 {
            for k in 0..80 {
                x.data[t * 80 + k] = if k == 20 || t == 30 { 1. } else { 0.01 };
            }
        }
        let m = held(&x, (5, 9));
        assert!(m.row(10)[20] > 0.99 && m.row(30)[60] < 0.01);
        // Where they cross, both have a share.
        assert!((0.3..0.7).contains(&m.row(30)[20]));
        assert_eq!(held(&Grid::new(9, 9), (2, 2)).data, vec![1.; 81]);
    }
}
