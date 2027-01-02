// SPDX-License-Identifier: GPL-3.0-or-later
//! The slices of a zone: a list with the three free values of each, and the
//! same values as bars on the waveform. Both are set by dragging.
use super::{
    instrument::{frame, Area},
    sampler, *,
};
use crate::{
    audio::instruments::{Zone, VALUES},
    studio::{sampler::Part, variants, Shown},
};

const ROW: f32 = 15.;

/// The waveform above the list.
pub(super) fn page(d: &mut Draw<'_>, v: &View<'_>, s: &Shown<'_>, area: Area, c: u32) {
    let (x, y, w, h) = area;
    let Some(z) = s.patch.zones.get(s.zone) else {
        return sampler::wave(d, v, s, area, c, false);
    };
    // The list has room for a few rows at least, and never more than it needs.
    let count = z.slices().len();
    let wants = 26. + ROW * (count + 1) as f32 + 4.;
    let list = wants.min((h * 0.5).max(26. + ROW * 4.)).round();
    sampler::wave(d, v, s, (x, y, w, h - list - 6.), c, false);
    table(d, v, s, z, (x, y + h - list, w, list), c);
}
fn hue(i: usize, c: u32) -> u32 {
    [c, HOT, MID][i % VALUES]
}
fn table(d: &mut Draw<'_>, v: &View<'_>, s: &Shown<'_>, z: &Zone, area: Area, c: u32) {
    let all = z.slices();
    let cut = s.sight.cut;
    let chosen = cut.slice.min(all.len().saturating_sub(1));
    let (x, y, w, h) = frame(d, area, "Slices", "Drag a value. Right-click sets 0");
    let rows = (((h - ROW) / ROW).floor().max(1.) as usize).min(all.len());
    let last = all.len() - rows;
    let top = cut
        .top
        .clamp((chosen + 1).saturating_sub(rows), chosen)
        .min(last);
    // Number, where it begins, its pitch, and the values.
    let fine = w >= 250.;
    let head = if fine { 118. } else { 28. };
    let gap = 4.;
    let wide = ((w - head) / VALUES as f32 - gap).max(20.);
    let left = |i: usize| (x + head + i as f32 * (wide + gap)).round();
    if fine {
        d.text(x + 28., y + 7., 9., "Begins", DIM);
        d.text(x + 78., y + 7., 9., "Pitch", DIM);
    }
    for i in 0..VALUES {
        let on = cut.which % VALUES == i;
        let name = match wide >= 44. {
            true => told!("Value {number}", number = i + 1),
            false => (i + 1).to_string(),
        };
        d.text(left(i), y + 7., 9., &name, if on { TEXT } else { DIM });
    }
    for (row, i) in (top..top + rows).enumerate() {
        let ty = y + ROW * (row + 1) as f32;
        let (from, to) = all[i];
        if i == chosen {
            d.rect(x - 3., ty, w + 6., ROW - 1., 2., mix(WELL, c, 0.22));
            // And a line, which needs no colour to be seen.
            let (_, thin) = d.unit();
            d.rect(x - 3., ty + ROW - 1., w + 6., thin, 0., MID);
        }
        let ink = if i == chosen { TEXT } else { MID };
        d.text(x + 2., ty + 7., 9., (i + 1).to_string(), ink);
        if fine {
            let at = told!("{what:.3} s", what = from as f64 / RATE as f64);
            d.text(x + 28., ty + 7., 9., &at, DIM);
            let tone = z.tone(from, to);
            let tone = tone.map_or("-".into(), |t| key_name((((t + 50) / 100).min(127)) as u8));
            d.text(x + 78., ty + 7., 9., &tone, DIM);
        }
        for (k, value) in z.worth(i).into_iter().enumerate() {
            let a = Action::Sampler(Part::Worth(i as u16, k as u8));
            let (l, tall) = (left(k), ROW - 3.);
            let face = mix(mix(WELL, GROOVE, 0.3), TEXT, heat(v, a) * 0.1);
            d.rect(l, ty + 1., wide, tall, 2., face);
            bar(d, (l, ty + 1., wide, tall), value, face, hue(k, c));
            let text = variants::shown(value);
            let ink = if value == 0. { MID } else { TEXT };
            d.center(l + wide / 2., ty + 7., 9., &text, ink);
            d.hit(a, l, ty, wide, ROW);
        }
    }
}
/// A bar from the middle to one side, faint enough for the text over it, and
/// with a clear end.
fn bar(d: &mut Draw<'_>, (x, y, w, h): Area, value: f32, face: u32, ink: u32) {
    let middle = x + (w / 2.).round();
    let long = (value * w / 2.).round();
    let (l, wide) = if long < 0. {
        (middle + long, -long)
    } else {
        (middle, long)
    };
    d.rect(l, y, wide, h, 0., mix(face, ink, 0.14));
    if wide > 0. {
        let end = (middle + long).clamp(x, x + w - 2.);
        d.rect(end, y, 2., h, 0., ink);
    }
}
/// The value that the pointer sets, as a bar over each slice of the waveform.
/// `at` gives the place of a frame.
pub(super) fn on_wave(
    d: &mut Draw<'_>,
    v: &View<'_>,
    s: &Shown<'_>,
    (x, y, w, h): Area,
    at: &dyn Fn(u64) -> f32,
    c: u32,
) {
    let Some(z) = s.patch.zones.get(s.zone) else {
        return;
    };
    let which = s.sight.cut.which % VALUES;
    let chosen = s.sight.cut.slice;
    let middle = (y + h / 2.).round();
    for (i, (from, to)) in z.slices().into_iter().enumerate() {
        let (l, r) = (at(from).max(x).round(), at(to).min(x + w).round());
        if r <= l {
            continue;
        }
        let a = Action::Sampler(Part::Cut(i as u16));
        let warm = heat(v, a);
        if i == chosen || warm > 0. {
            let share = if i == chosen { 0.14 } else { 0.08 * warm };
            d.rect(l, y, r - l, h, 0., mix(WELL, c, share));
        }
        let value = z.worth(i)[which];
        let to = middle - (value * h / 2.).round();
        let (top, tall) = (to.min(middle), (to - middle).abs());
        d.rect(l, top, r - l, tall, 0., mix(WELL, hue(which, c), 0.35));
        d.rect(l, to.min(y + h - 2.), r - l, 2., 0., hue(which, c));
        if i == chosen {
            corners(d, (l, y, r - l, h), TEXT);
        }
        d.hit(a, l, y, r - l, h);
    }
}
