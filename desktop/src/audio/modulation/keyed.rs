// SPDX-License-Identifier: GPL-3.0-or-later
//! What the modulator Keys makes of a key: how far it lies from a centre, or
//! what a curve of a few points over the whole keyboard says.
use crate::audio::curves::Way;

use super::{
    kernel::lined,
    kinds::{KEY_POINTS, KEY_POINT_MOST, POINT_EACH},
    Kind, Modulator,
};

/// The highest key, at the right end of the curve.
pub const LAST: f32 = 127.;
/// Curves to begin with.
pub const LAYOUTS: [&str; 3] = ["Straight line", "Split at centre", "Octave steps"];
/// The key of the second step of the last one: C at the left of a keyboard
/// with 88 keys. There is a step for each octave from there on.
const FIRST_C: usize = 24;

/// From -1 to 1, by the settings with the ways of the curve's lines behind
/// them.
pub fn value(p: &[f32], key: f32) -> f32 {
    if p[2] < 0.5 {
        return ((key - p[0]) / p[1]).clamp(-1., 1.);
    }
    let end = KEY_POINTS + KEY_POINT_MOST * POINT_EACH;
    let count = p[KEY_POINTS - 1] as usize + 1;
    let ways = &p[Kind::Key.specs().len()..];
    2. * lined(&p[KEY_POINTS..end], ways, count, key / LAST) - 1.
}
/// The place of the key nearest to a place on the curve.
pub fn snapped(place: f32) -> f32 {
    (place.clamp(0., 1.) * LAST).round() / LAST
}

/// Place, level and the way to the next point.
fn points(centre: f32, layout: usize) -> Vec<(f32, f32, Way)> {
    let at = |key: f32| key / LAST;
    match layout {
        0 => vec![(0., 0., Way::Own), (1., 1., Way::Own)],
        1 => vec![
            (0., 0., Way::Hold),
            // At the lowest key there would be nothing to its left.
            (at(centre.round().clamp(1., LAST)), 1., Way::Own),
        ],
        _ => (0..KEY_POINT_MOST)
            .map(|i| {
                let key = match i {
                    0 => 0,
                    i => FIRST_C + 12 * (i - 1),
                };
                let level = i as f32 / (KEY_POINT_MOST - 1) as f32;
                (at(key as f32), level, Way::Hold)
            })
            .collect(),
    }
}
/// Draw one of the curves to begin with, and follow it.
pub fn lay(m: &mut Modulator, layout: usize) {
    let all = points(m.param(0), layout);
    m.params[2] = 1.;
    m.use_points(all.len());
    m.ways = Default::default();
    for (i, (place, level, way)) in all.into_iter().enumerate() {
        let at = KEY_POINTS + i * POINT_EACH;
        m.params[at..at + POINT_EACH].copy_from_slice(&[place, level, 0.]);
        m.ways.set(i, way);
    }
}
/// Which of them it has now, if nothing was changed since.
pub fn laid(m: &Modulator) -> Option<usize> {
    let mut own = m.clone();
    (0..LAYOUTS.len()).find(|&i| {
        lay(&mut own, i);
        m.drawn() && own == *m
    })
}
