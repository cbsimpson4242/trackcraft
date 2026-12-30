// SPDX-License-Identifier: GPL-3.0-or-later
//! How the modulator Stack position lays a value over the stacked voices of a
//! note. The first three ways are those it had from the start. The others are
//! a setting of their own that goes before them, so automation of the older
//! choice reads as before, and pages show one control for both.
use super::{
    kernel::{lined, shape},
    kinds::{POINTS, POINT_EACH, SIDES, STACK_HEAD, STACK_POINTS},
    Kind,
};
use crate::audio::exact::Exact;

/// Names of all ways, in the order that pages show them.
pub const NAMES: [&str; 12] = [
    "Even",
    "Random",
    "Drawn",
    "From the middle",
    "Alternating",
    "Powers",
    "Fixed steps",
    "Sine",
    "Triangle",
    "First voice",
    "Last voice",
    "Drawn curve",
];
/// What the older setting chooses among, and the later one.
pub const FIRST: &[&str] = &["Even", "Random", "Drawn"];
pub const MORE: &[&str] = &[
    "Off",
    "From the middle",
    "Alternating",
    "Powers",
    "Fixed steps",
    "Sine",
    "Triangle",
    "First voice",
    "Last voice",
    "Drawn curve",
];
pub const RANDOM: usize = 1;
/// The one with an amount for each voice, and the one with a curve.
pub const AMOUNTS: usize = 2;
pub const CURVE: usize = 11;

/// Where the settings of the later ways stand.
pub const LATER: usize = STACK_HEAD + SIDES;

/// Which of the ways the two settings name.
pub fn way(p: &[f32]) -> usize {
    match p[LATER] as usize {
        0 => p[0] as usize,
        n => FIRST.len() - 1 + n,
    }
}
/// Set both of them.
pub fn choose(p: &mut [f32], way: usize) {
    let last = FIRST.len() - 1;
    p[LATER] = way.saturating_sub(last) as f32;
    if way <= last {
        p[0] = way as f32;
    }
}

/// The value of voice `at` out of `count`, from -1 to 1. `p` are the settings
/// with the ways of the curve's lines behind them, and `chance` is a number
/// from 0 to 1 that is drawn for this voice.
pub fn value(p: &[f32], at: usize, count: usize, chance: impl FnOnce() -> f32) -> f32 {
    if count == 0 {
        return 0.;
    }
    let [power, each, rounds, phase] = [1, 2, 3, 4].map(|i| p[LATER + i]);
    // From one end to the other. One voice by itself is in the middle.
    let even = match count {
        1 => 0.,
        n => 2. * at as f32 / (n - 1) as f32 - 1.,
    };
    let round = |kind: usize| {
        // The voice behind the last one would be the first one again.
        let cycles = at as f64 / count as f64 * rounds as f64 + phase as f64;
        shape(kind, cycles, 0.5, 0)
    };
    match way(p) {
        0 => even,
        RANDOM => chance() * 2. - 1.,
        AMOUNTS => p[STACK_HEAD + at.min(SIDES - 1)],
        3 => even.abs(),
        4 => {
            // The first one stays, and pairs lie further and further out.
            let far = at.div_ceil(2) as f32 / (count / 2).max(1) as f32;
            if at % 2 == 1 {
                far
            } else {
                -far + 0.
            }
        }
        5 => even.abs().xpowf(power).copysign(even),
        6 => (at as f32 * each).clamp(-1., 1.),
        7 => round(0),
        8 => round(1),
        9 => f32::from(at == 0),
        10 => f32::from(at + 1 == count),
        _ => {
            let end = STACK_POINTS + POINTS * POINT_EACH;
            let points = p[STACK_POINTS - 1] as usize + 1 + p[end] as usize;
            let ways = &p[Kind::Stack.specs().len()..];
            let v = lined(&p[STACK_POINTS..end], ways, points, (even + 1.) / 2.);
            2. * v - 1.
        }
    }
}
/// The same for a picture, with the numbers that this modulator draws where
/// every note has the same ones.
pub fn picture(p: &[f32], own: u32, count: usize) -> Vec<f32> {
    let one = |at| value(p, at, count, || super::kernel::chance(p, own, 0, at));
    (0..count).map(one).collect()
}
