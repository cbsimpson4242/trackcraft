// SPDX-License-Identifier: GPL-3.0-or-later
//! How the values of many things lie together, and three ways to change that:
//! move all of them, draw them together or apart, and shake them. It works on
//! plain numbers and knows nothing about what they belong to.
//!
//! With `c` the average of the old values, every value `v` goes to
//!
//! ```text
//! c + shift + (v - c) * width + chaos * r
//! ```
//!
//! where `r` lies between -1 and 1 and depends only on the seed and on the
//! place of the value in the list. If the farthest value would pass a limit,
//! all values on that side of the new centre are drawn together evenly until it
//! fits. So nothing changes places with anything else, and values only become
//! equal where the centre itself is at the limit.

/// Lowest and highest value, and whether only whole ones are allowed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range {
    pub low: f64,
    pub high: f64,
    pub whole: bool,
}
/// What is done to all values.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    /// How far the centre moves.
    pub shift: f64,
    /// Distances from the centre. 1 leaves them, 0 makes all values equal.
    pub width: f64,
    /// The farthest that a value is shaken, either way.
    pub chaos: f64,
    pub seed: u32,
}
impl Shape {
    pub fn still(seed: u32) -> Self {
        Self {
            shift: 0.,
            width: 1.,
            chaos: 0.,
            seed,
        }
    }
    /// Whether it leaves everything as it is.
    pub fn rests(&self) -> bool {
        (self.shift, self.width, self.chaos) == (0., 1., 0.)
    }
}

/// The average, or nothing without values.
pub fn centre(values: &[f64]) -> Option<f64> {
    let n = values.len();
    (n > 0).then(|| values.iter().sum::<f64>() / n as f64)
}
/// The lowest and the highest.
pub fn ends(values: &[f64]) -> Option<(f64, f64)> {
    let first = *values.first()?;
    let far = |(a, b): (f64, f64), v: &f64| (a.min(*v), b.max(*v));
    Some(values.iter().fold((first, first), far))
}
/// A number from -1 to 1 for a place in the list.
fn shake(seed: u32, at: usize) -> f64 {
    let mut x = (u64::from(seed) << 32 | 0x9e37) ^ (at as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    for by in [0xbf58_476d_1ce4_e5b9u64, 0x94d0_49bb_1331_11eb] {
        x = (x ^ (x >> 30)).wrapping_mul(by);
    }
    x ^= x >> 31;
    (x >> 11) as f64 / (1u64 << 52) as f64 - 1.
}
/// The new values. Old ones are taken to lie in the range.
pub fn spread(old: &[f64], shape: &Shape, range: &Range) -> Vec<f64> {
    let Some(c) = centre(old).filter(|_| !shape.rests()) else {
        return old.to_vec();
    };
    let mid = (c + shape.shift).clamp(range.low, range.high);
    // Whole steps stay exact where only the centre moves.
    let (shift, more) = (shape.shift, shape.width - 1.);
    let mut out: Vec<f64> = old
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let shaken = match shape.chaos == 0. {
                true => 0.,
                false => shape.chaos * shake(shape.seed, i),
            };
            v + shift + (v - c) * more + shaken
        })
        .collect();
    let (least, most) = ends(&out).unwrap_or((mid, mid));
    // What is left of the distances on either side.
    let share = |far: f64, limit: f64| ((limit - mid) / (far - mid)).clamp(0., 1.);
    let below = (least < range.low).then(|| share(least, range.low));
    let above = (most > range.high).then(|| share(most, range.high));
    for v in &mut out {
        let by = if *v < mid { below } else { above };
        if let Some(by) = by {
            *v = mid + (*v - mid) * by;
        }
        if range.whole {
            *v = v.round();
        }
        *v = v.clamp(range.low, range.high);
    }
    out
}
/// How many values fall into each of `bins` equal parts of a stretch. Those
/// outside count at its ends.
pub fn histogram(values: &[f64], (a, b): (f64, f64), bins: usize) -> Vec<u32> {
    let mut out = vec![0; bins];
    if bins == 0 {
        return out;
    }
    let scale = bins as f64 / (b - a).max(f64::MIN_POSITIVE);
    for v in values {
        let at = ((v - a) * scale).max(0.) as usize;
        out[at.min(bins - 1)] += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOUD: Range = Range {
        low: 1.,
        high: 127.,
        whole: true,
    };
    const FREE: Range = Range {
        low: -1000.,
        high: 1000.,
        whole: false,
    };
    fn shape(shift: f64, width: f64, chaos: f64) -> Shape {
        Shape {
            shift,
            width,
            chaos,
            seed: 7,
        }
    }
    #[test]
    fn the_centre_moves_all_values_alike() {
        let old = [60., 70., 80., 90.];
        assert_eq!(centre(&old), Some(75.));
        assert_eq!(ends(&old), Some((60., 90.)));
        assert_eq!(
            spread(&old, &shape(10., 1., 0.), &LOUD),
            [70., 80., 90., 100.]
        );
        assert_eq!(
            spread(&old, &shape(-12., 1., 0.), &LOUD),
            [48., 58., 68., 78.]
        );
    }
    #[test]
    fn the_width_draws_them_together_or_apart() {
        let old = [60., 70., 80., 90.];
        assert_eq!(
            spread(&old, &shape(0., 0.5, 0.), &FREE),
            [67.5, 72.5, 77.5, 82.5]
        );
        assert_eq!(
            spread(&old, &shape(0., 2., 0.), &LOUD),
            [45., 65., 85., 105.]
        );
        assert_eq!(spread(&old, &shape(0., 0., 0.), &LOUD), [75.; 4]);
        // Both at once, counted from the old average.
        assert_eq!(spread(&old, &shape(5., 0., 0.), &LOUD), [80.; 4]);
    }
    #[test]
    fn the_way_back_ends_at_the_very_same_values() {
        let old = [0.1, 0.30000000000000004, -7.7, 1e-9];
        assert!(Shape::still(9).rests());
        assert_eq!(spread(&old, &Shape::still(9), &FREE), old);
        assert!(spread(&[], &shape(1., 2., 3.), &LOUD).is_empty());
        assert_eq!((centre(&[]), ends(&[])), (None, None));
    }
    #[test]
    fn chaos_is_the_same_for_a_seed_and_stays_in_its_bounds() {
        let old = vec![64.; 5000];
        let a = spread(&old, &shape(0., 1., 12.), &FREE);
        assert_eq!(a, spread(&old, &shape(0., 1., 12.), &FREE));
        let other = Shape {
            seed: 8,
            ..shape(0., 1., 12.)
        };
        assert_ne!(a, spread(&old, &other, &FREE));
        let (low, high) = ends(&a).unwrap();
        assert!((52. ..52.2).contains(&low) && (75.8..=76.).contains(&high));
        // Even over the whole width, and around the old centre.
        assert!((centre(&a).unwrap() - 64.).abs() < 0.4);
        for n in histogram(&a, (52., 76.), 10) {
            assert!((400..600).contains(&n), "{n}");
        }
        // Twice the chaos moves every value twice as far.
        let b = spread(&old, &shape(0., 1., 24.), &FREE);
        assert!(a
            .iter()
            .zip(&b)
            .all(|(a, b)| (2. * a - b - 64.).abs() < 1e-9));
    }
    #[test]
    fn limits_draw_a_side_together_and_keep_the_order() {
        // The centre goes from 100 to 110. The upper side has 17 of the 30
        // steps that it wants, and the lower side is left alone.
        let old = [80., 90., 100., 110., 120.];
        let new = spread(&old, &shape(10., 1.5, 0.), &LOUD);
        assert_eq!(new, [80., 95., 110., 119., 127.]);
        let new = spread(&old, &shape(-90., 1., 0.), &LOUD);
        assert_eq!(new, [1., 6., 10., 20., 30.]);
        // Only a centre at the limit makes them equal.
        assert_eq!(spread(&old, &shape(60., 1., 0.), &LOUD), [127.; 5]);
        // Whatever is asked for, nothing overtakes and nothing leaves.
        let old: Vec<f64> = (0..500).map(|i| 1. + (i * i % 127) as f64).collect();
        for s in [-200., -30., 0., 3., 77., 400.] {
            for w in [0., 0.3, 1., 1.7, 9.] {
                let new = spread(&old, &shape(s, w, 0.), &LOUD);
                for (i, a) in old.iter().enumerate() {
                    assert!((1. ..=127.).contains(&new[i]) && new[i].fract() == 0.);
                    for (j, b) in old.iter().enumerate().take(i) {
                        assert!(a > b || new[i] <= new[j], "{s} {w}");
                    }
                }
            }
        }
        // In numbers with fractions different values stay different.
        let new = spread(&[1., 2., 3.], &shape(997.5, 1., 0.), &FREE);
        assert_eq!(new, [998.5, 999.5, 1000.]);
    }
    #[test]
    fn the_histogram_counts_every_value_once() {
        let v = [0., 0.9, 1., 5., 9.99, 10., 12., -3.];
        assert_eq!(histogram(&v, (0., 10.), 10), [3, 1, 0, 0, 0, 1, 0, 0, 0, 3]);
        assert_eq!(histogram(&v, (4., 4.), 2), [4, 4]);
        assert!(histogram(&v, (0., 1.), 0).is_empty());
    }
    #[test]
    fn two_hundred_thousand_values_take_little_time() {
        let old: Vec<f64> = (0..200_000).map(|i| (i * 7919 % 127 + 1) as f64).collect();
        let s = shape(9., 1.3, 20.);
        let best = (0..5)
            .map(|_| {
                let t = std::time::Instant::now();
                let new = spread(&old, &s, &LOUD);
                let bins = histogram(&new, (1., 128.), 64);
                assert_eq!(bins.iter().sum::<u32>(), 200_000);
                t.elapsed()
            })
            .min()
            .unwrap();
        eprintln!("spread of 200000 values: {best:?}");
        // A debug build is many times slower.
        let most = if cfg!(debug_assertions) { 400 } else { 15 };
        assert!(best.as_millis() < most, "{best:?}");
    }
}
