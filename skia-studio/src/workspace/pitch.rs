// SPDX-License-Identifier: GPL-3.0-or-later
//! Pitch on the notes: the line that a note follows, and with one of the pens
//! in hand its points. The model lives in `studio/roll/pitch.rs`.
use super::*;
use super::roll::spread;
use crate::{
    session::expression::Lane,
    studio::roll::{Frame, Roll},
};

/// What a note does with its pitch, over the rows it goes through. A semitone
/// is a row. With a pen in hand a note at hand has its line even while it is
/// straight.
pub(super) fn bend(d: &mut Draw<'_>, roll: &Roll, f: &Frame, i: usize, n: &Note, hand: bool) {
    let points = roll.feel_pitch(i);
    if points.iter().all(|p| p.1 == 0) && !hand {
        return;
    }
    let (x, w) = f.bar(n);
    let place = |p: &(u16, i16)| {
        let t = p.0 as f32 / u16::MAX as f32;
        (x + t * w, f.pitch_y(n.key as f32 + p.1 as f32 / 100.))
    };
    let of = |p: Option<&(u16, i16)>| p.map_or(0, |p| p.1);
    let ends = [(0, of(points.first())), (u16::MAX, of(points.last()))];
    let first = ends.iter().take(1);
    let way = first.chain(&points).chain(ends.iter().skip(1));
    let way: Vec<_> = way.map(place).collect();
    for (ink, wide) in [(INK, 3.5), (HOT, 1.5)] {
        for s in way.windows(2) {
            d.line(s[0].0, s[0].1, s[1].0, s[1].1, wide, ink);
        }
    }
}
/// One point of a curve. Chosen ones are larger and have a dot, so that no
/// colour has to tell.
pub(super) fn point(d: &mut Draw<'_>, x: f32, y: f32, on: bool) {
    let (ux, uy) = d.unit();
    let (x, y) = (d.px(x), d.py(y));
    let size = if on { 4. } else { 3. };
    let (w, h) = ((2. * size) * ux, (2. * size) * uy);
    let rim = if on { HOT } else { TEXT };
    d.rect(x - w / 2., y - h / 2., w, h, 0., rim);
    d.rect(
        x - w / 2. + ux,
        y - h / 2. + uy,
        w - 2. * ux,
        h - 2. * uy,
        0.,
        INK,
    );
    if on {
        d.rect(x - ux, y - uy, 2. * ux, 2. * uy, 0., HOT);
    }
}
/// A frame that catches things, between two corners.
pub(super) fn frame(d: &mut Draw<'_>, [p, q]: [(f32, f32); 2]) {
    let (ux, uy) = d.unit();
    let (l, r) = (d.px(p.0.min(q.0)), d.px(p.0.max(q.0)));
    let (t, b) = (d.py(p.1.min(q.1)), d.py(p.1.max(q.1)));
    for (x, y, w, h) in [
        (l, t, r - l, uy),
        (l, b - uy, r - l, uy),
        (l, t, ux, b - t),
        (r - ux, t, ux, b - t),
    ] {
        d.rect(x, y, w, h, 0., TEXT);
    }
}
/// The points of the notes at hand.
pub(super) fn points(d: &mut Draw<'_>, roll: &Roll, f: &Frame, hand: &[usize]) {
    for &i in hand {
        let points = roll.feel_pitch(i);
        let wide = f.bar(&roll.notes()[i]).1;
        let chosen = |t| roll.feel_chosen((i, t));
        let place = |p| roll.pitch_spot(f, i, p);
        spread(d, roll, Lane::Pitch, (i, &points), HOT, chosen, place);
        // Crowded points stay a line until there is room.
        let room = wide / points.len().max(1) as f32;
        for p in &points {
            let on = roll.feel_chosen((i, p.0));
            if room >= 5. || on {
                let (x, y) = roll.pitch_spot(f, i, *p);
                point(d, x, y, on);
            }
        }
    }
    if let Some(corners) = roll.feel.frame_over() {
        frame(d, corners);
    }
}
