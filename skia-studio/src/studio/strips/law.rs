// SPDX-License-Identifier: GPL-3.0-or-later
//! How the height of a meter goes with the level it shows. The level itself is
//! the same with every law. One is chosen in the settings, for all meters of
//! tracks, buses and the master.
use crate::studio::settings::Law;

/// Decibels at the top of every meter.
pub const TOP: f32 = 6.;
/// Of the law that is wide at the top: decibels, and the height there.
const BENDS: [(f32, f32); 7] = [
    (-70., 0.),
    (-60., 0.02),
    (-50., 0.06),
    (-40., 0.13),
    (-30., 0.26),
    (-20., 0.43),
    (TOP, 1.),
];
impl Law {
    /// Decibels at the foot of the meter.
    pub fn low(self) -> f32 {
        match self {
            Self::Even => -54.,
            Self::Deep => -90.,
            Self::Upper => BENDS[0].0,
            Self::Twenty => -60.,
        }
    }
    /// Height of a level in decibels of full scale, from zero to one.
    pub fn at(self, db: f32) -> f32 {
        if self != Self::Upper {
            return ((db - self.low()) / (TOP - self.low())).clamp(0., 1.);
        }
        let Some(k) = BENDS.iter().position(|b| db < b.0) else {
            return 1.;
        };
        let Some(from) = k.checked_sub(1).map(|k| BENDS[k]) else {
            return 0.;
        };
        let to = BENDS[k];
        from.1 + (db - from.0) / (to.0 - from.0) * (to.1 - from.1)
    }
    /// The same for a linear gain.
    pub fn gain(self, x: f32) -> f32 {
        self.at(20. * x.max(1e-6).log10())
    }
    /// Marks of a low meter that lies on its side, which are fewer.
    pub fn few(self) -> &'static [(f32, &'static str)] {
        match self {
            Self::Even => &[(-36., "-36"), (-18., "-18"), (-6., "-6"), (0., "0")],
            Self::Deep => &[(-60., "-60"), (-40., "-40"), (-20., "-20"), (0., "0")],
            Self::Upper => &[(-40., "-40"), (-20., "-20"), (-10., "-10"), (0., "0")],
            Self::Twenty => &[(-40., "-20"), (-20., "0"), (0., "+20")],
        }
    }
    /// Levels with a mark, from the top, and what stands beside them.
    pub fn marks(self) -> &'static [(f32, &'static str)] {
        match self {
            Self::Even => &[
                (6., "+6"),
                (0., "0"),
                (-6., "6"),
                (-12., "12"),
                (-18., "18"),
                (-24., "24"),
                (-36., "36"),
                (-48., "48"),
            ],
            Self::Deep => &[
                (0., "0"),
                (-10., "10"),
                (-20., "20"),
                (-30., "30"),
                (-40., "40"),
                (-50., "50"),
                (-60., "60"),
                (-70., "70"),
                (-80., "80"),
            ],
            Self::Upper => &[
                (6., "+6"),
                (0., "0"),
                (-5., "5"),
                (-10., "10"),
                (-15., "15"),
                (-20., "20"),
                (-30., "30"),
                (-40., "40"),
                (-60., "60"),
            ],
            Self::Twenty => &[
                (0., "+20"),
                (-10., "+10"),
                (-20., "0"),
                (-30., "-10"),
                (-40., "-20"),
                (-50., "-30"),
            ],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_law_rises_from_its_foot_to_six_above_full_scale() {
        for law in Law::ALL.iter().copied() {
            assert_eq!((law.at(-200.), law.at(law.low())), (0., 0.), "{law:?}");
            assert_eq!((law.at(TOP), law.at(40.)), (1., 1.), "{law:?}");
            let all: Vec<f32> = (0..=960).map(|n| law.at(n as f32 / 10. - 90.)).collect();
            assert!(all.windows(2).all(|w| w[1] >= w[0]), "{law:?}");
            // No steps, so a rising tone never jumps.
            assert!(all.windows(2).all(|w| w[1] - w[0] < 0.004), "{law:?}");
            let marks = law.marks();
            assert!(marks.windows(2).all(|w| w[1].0 < w[0].0), "{law:?}");
            assert!(marks.iter().all(|m| law.at(m.0) > 0.), "{law:?}");
        }
    }
    /// The numbers that the help gives.
    #[test]
    fn levels_stand_where_the_law_says() {
        let near = |a: f32, b: f32| assert!((a - b).abs() < 1e-3, "{a} {b}");
        near(Law::Even.gain(1.), 0.9);
        near(Law::Even.gain(0.5), (54. - 6.0206) / 60.);
        near(Law::Deep.gain(1.), 90. / 96.);
        near(Law::Deep.gain(0.001), 30. / 96.);
        near(Law::Upper.at(-20.), 0.43);
        near(Law::Upper.at(-7.), 0.715);
        near(Law::Twenty.gain(0.1), 40. / 66.);
        // As every meter was before there was a choice.
        for x in [0f32, 1e-4, 0.01, 0.3, 0.7, 1., 1.6, 4.] {
            let old = ((20. * x.max(1e-6).log10() + 54.) / 60.).clamp(0., 1.);
            near(Law::default().gain(x), old);
        }
    }
}
