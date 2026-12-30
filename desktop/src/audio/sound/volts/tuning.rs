// SPDX-License-Identifier: GPL-3.0-or-later
//! From keys to volts, and what an oscillator needs instead of the volts that
//! it should need. No oscillator and no converter is exact, but what is wrong
//! with them is much the same tomorrow. `io::calibrate` measures it.
use super::*;
use crate::audio::exact::Exact;

/// How a pitch is told with a voltage.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scale {
    /// Twice the voltage is an octave, instead of one volt more.
    pub hertz: bool,
    /// The key at zero volts, or at one volt with `hertz`.
    pub base: f32,
    pub cents: f32,
    pub stretch: f32,
}
impl Scale {
    pub fn volts(&self, key: f32) -> f32 {
        let octaves = ((key - self.base) * self.stretch + self.cents / 100.) / 12.;
        match self.hertz {
            true => octaves.clamp(-20., 20.).xexp2(),
            false => octaves,
        }
    }
    /// The key that belongs to a voltage.
    pub fn key(&self, volts: f32) -> f32 {
        let octaves = match self.hertz {
            true => volts.max(1e-6).xlog2(),
            false => volts,
        };
        (octaves * 12. - self.cents / 100.) / self.stretch + self.base
    }
}

/// A measured correction, by the name that the user gave it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tuning {
    pub name: String,
    /// Volts that a pitch should take, and those that it does take.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<[f32; 2]>,
}
impl Tuning {
    pub const LONGEST: usize = 40;
    pub const MOST: usize = 64;
    pub fn valid(&self) -> bool {
        let fine = |x: &[f32; 2]| x.iter().all(|v| v.abs() <= 100.);
        let up = |w: &[[f32; 2]]| w[0][0] < w[1][0] && w[0][1] < w[1][1];
        self.name.chars().count() <= Self::LONGEST
            && self.points.len() <= Self::MOST
            && self.points.iter().all(fine)
            && self.points.windows(2).all(up)
    }
    /// The volts to send for a pitch that should take `volts`. Beyond what was
    /// measured it goes on as it was going.
    pub fn correct(&self, volts: f32) -> f32 {
        let all = &self.points;
        if all.len() < 2 {
            return volts;
        }
        let i = all.partition_point(|x| x[0] <= volts);
        let i = i.clamp(1, all.len() - 1);
        let ([a, x], [b, y]) = (all[i - 1], all[i]);
        x + (y - x) * (volts - a) / (b - a)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_become_volts_on_both_scales_and_back() {
        let mut s = Scale {
            hertz: false,
            base: 36.,
            cents: 0.,
            stretch: 1.,
        };
        assert_eq!(
            [36., 48., 60., 42., 24.].map(|k| s.volts(k)),
            [0., 1., 2., 0.5, -1.]
        );
        s.cents = 50.;
        assert!((s.volts(36.) - 0.5 / 12.).abs() < 1e-6);
        s.stretch = 1.02;
        assert!((s.volts(48.) - s.volts(36.) - 1.02).abs() < 1e-6);
        for hertz in [false, true] {
            let s = Scale { hertz, ..s };
            for k in [20., 36., 61.5, 90.] {
                assert!((s.key(s.volts(k)) - k).abs() < 1e-3);
            }
        }
        let s = Scale {
            hertz: true,
            base: 36.,
            cents: 0.,
            stretch: 1.,
        };
        let all = [36., 48., 60., 24.].map(|k| s.volts(k));
        for (x, want) in all.into_iter().zip([1., 2., 4., 0.5]) {
            assert!((x - want).abs() < 1e-5);
        }
    }
    #[test]
    fn a_correction_is_straight_between_what_was_measured() {
        let t = Tuning {
            name: "Low".into(),
            points: vec![[0., 0.1], [1., 1.2], [3., 3.0]],
        };
        assert!(t.valid());
        for (x, y) in [
            (0., 0.1),
            (0.5, 0.65),
            (1., 1.2),
            (2., 2.1),
            (4., 3.9),
            (-1., -1.),
        ] {
            assert!((t.correct(x) - y).abs() < 1e-6, "{x}");
        }
        assert_eq!(Tuning::default().correct(0.7), 0.7);
        let falls = Tuning {
            points: vec![[0., 0.], [1., -1.]],
            ..t
        };
        assert!(!falls.valid());
    }
}
