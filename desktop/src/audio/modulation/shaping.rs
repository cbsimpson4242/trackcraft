// SPDX-License-Identifier: GPL-3.0-or-later
//! Two modulators that are formulas: the crossfader, which gives two values
//! that make way for each other, and the polynomial, which bends another one.
use super::{lin, pick, share, Spec, Unit};
use crate::audio::exact::Exact;

pub const LAWS: [&str; 3] = ["Linear", "Equal power", "Switch"];
pub const FADE_OUTS: [&str; 3] = ["First", "Second", "Centre"];
pub(super) const FADER: &[Spec] = &[share("Position", 0.5), pick("Law", &LAWS, 0), super::ONE];
/// What the first side, the second one and the middle get, from 0 to 1.
pub fn faded(law: usize, position: f32) -> [f32; 3] {
    let x = position.clamp(0., 1.);
    let on = |x: bool| f32::from(x);
    match law {
        0 => [1. - x, x, 1. - (2. * x - 1.).abs()],
        // The squares of the two sides add up to one everywhere.
        1 => {
            let (second, first) = (x * std::f32::consts::FRAC_PI_2).xsin_cos();
            let middle = 2. * first * second;
            [first, second, middle].map(|v| v.clamp(0., 1.))
        }
        // The middle is on in the middle third, whichever side is.
        _ => [on(x < 0.5), on(x >= 0.5), on((x - 0.5).abs() < 1. / 6.)],
    }
}

/// Where the numbers in front of the powers begin.
pub const FACTORS: usize = 3;
pub const ORDERS: usize = 6;
/// The largest number in front of a power.
const MOST: f32 = 32.;
const fn factor(name: &'static str, default: f32) -> Spec {
    lin(name, -MOST, MOST, default, Unit::Number)
}
pub(super) const FORMULA: &[Spec] = &[
    pick("Take in", &["Another modulator", "The key", "Velocity"], 0).fixed(),
    pick("Reads", &["Both sides", "One side"], 0),
    super::BOTH,
    factor("Constant", 0.),
    factor("Linear", 1.),
    factor("Square", 0.),
    factor("Cube", 0.),
    factor("Fourth power", 0.),
    factor("Fifth power", 0.),
];
/// The value of the polynomial, before anything is cut off.
pub fn formula(p: &[f32], x: f32) -> f32 {
    let all = p[FACTORS..FACTORS + ORDERS].iter();
    all.rev().fold(0., |sum, k| sum * x + k)
}
/// What it gives for an input, which goes from -1 to 1.
pub fn formed(p: &[f32], x: f32) -> f32 {
    let x = x.clamp(-1., 1.);
    let x = if p[1] >= 0.5 { x.max(0.) } else { x };
    let least = if p[2] >= 0.5 { 0. } else { -1. };
    formula(p, x).clamp(least, 1.)
}
