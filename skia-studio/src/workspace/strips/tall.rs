// SPDX-License-Identifier: GPL-3.0-or-later
//! A strip whose meter takes most of its height: the peak with the highest one
//! held, the average, the loudness of the last seconds, the true peak, and the
//! gain reduction of the first dynamics device. The levels are measured in
//! `audio/levels.rs` and `audio/ears.rs`; how high they stand is the law that
//! is chosen in the settings, see `studio/strips/law.rs`.
use super::super::*;
use crate::studio::mixer::{Level, Part};

/// Where the columns begin, from the left of a strip, and how wide they are.
const FROM: f32 = 88.;
const PEAK: f32 = 14.;
const THIN: f32 = 7.;
/// Decibels that the column of the gain reduction goes down to.
const DEEP: f32 = 24.;
/// Room above the columns, and below them for their letters.
const HEAD: f32 = 40.;
const FOOT: f32 = 14.;

/// A number that may be missing, or below everything that can be told.
fn told(x: Option<f32>) -> String {
    match x {
        None => "–".into(),
        Some(x) if x < -99. => "-inf".into(),
        Some(x) => format!("{x:.1}"),
    }
}
fn db(x: f32) -> f32 {
    20. * x.max(1e-9).log10()
}
/// Draw the meter of strip `n` between `y` and `foot`. Returns where its fader
/// goes.
pub(in crate::workspace) fn draw(
    d: &mut Draw<'_>,
    v: &View<'_>,
    n: usize,
    l: &Level,
    accent: u32,
    (x, y, w, foot): (f32, f32, f32, f32),
) -> (f32, f32) {
    let law = v.studio.law();
    let (ux, uy) = d.unit();
    // The highest peak, the true peak and the loudness in numbers.
    let a = Action::Strip(Part::Clip(n as u16));
    let hot = heat(v, a);
    let face = if l.clip {
        RED
    } else {
        mix(WELL, FAINT, hot * 0.4)
    };
    let (hx, hw) = (x + w - 46., 40.);
    d.bezel(hx, y, hw, 16., 2., if l.clip { RED } else { KEY_EDGE }, face);
    let ink = if l.clip { ON_RED } else { MID };
    d.center(hx + hw / 2., y + 8., 10., &told(Some(db(l.hold))), ink);
    d.hit(a, hx, y, hw, 18.);
    let over = l.top.is_some_and(|t| t > 1.);
    let line = y + 26.;
    d.text(x + 8., line, 10., "True", DIM);
    let ink = if over { RED } else { TEXT };
    d.text(x + 34., line, 10., &told(l.top.map(db)), ink);
    d.right(x + w - 8., line, 10., &told(l.short), TEXT);
    let used = d.measure(&told(l.short), 10.);
    d.right(x + w - 12. - used, line, 10., "Short", DIM);

    // The columns, over the marks of the law.
    let top = d.py(y + HEAD);
    let h = (d.py(foot - FOOT) - top).max(1.);
    let from = d.px(x + FROM);
    let place = |d: &Draw<'_>, db: f32| d.py(top + h * (1. - law.at(db)));
    let columns = [
        (from, PEAK, "P"),
        (from + PEAK + 1., THIN, "A"),
        (from + PEAK + THIN + 2., THIN, "S"),
    ];
    let end = columns[2].0 + THIN;
    d.rect(from - 1., top - 1., end - from + 2., h + 2., 2., INK);
    for (cx, cw, _) in columns {
        d.rect(cx, top, cw, h, 0., METER_WELL);
    }
    let mut last = f32::NEG_INFINITY;
    for (level, name) in law.marks() {
        let ty = place(d, *level);
        let full = *level == 0.;
        let c = if full { MID } else { FAINT };
        d.rect(
            from - 5.,
            ty,
            end - from + 5.,
            uy,
            0.,
            mix(METER_WELL, c, 0.8),
        );
        // Low meters have no room for every number.
        if ty - last >= 11. {
            d.right(
                from - 7.,
                ty + 0.5,
                10.,
                name,
                if full { TEXT } else { DIM },
            );
            last = ty;
        }
    }
    let levels = [
        (l.peak > 0.002).then(|| db(l.peak)),
        (l.rms > 0.002).then(|| db(l.rms)),
        l.short,
    ];
    let inks = [accent, mix(accent, LIFT, 0.45), GREEN];
    for (((cx, cw, name), level), c) in columns.into_iter().zip(levels).zip(inks) {
        if let Some(level) = level.filter(|x| *x > law.low()) {
            let at = place(d, level);
            d.rect(cx, at, cw, top + h - at, 0., mix(c, INK, 0.2));
            // The last six decibels stand out.
            let red = place(d, -6.) - at;
            if red > 0. {
                d.rect(cx, at, cw, red, 0., mix(c, TEXT, 0.55));
            }
        }
        d.center(cx + cw / 2., top + h + 8., 9., name, DIM);
    }
    if l.hold > 0.002 {
        let c = if l.hold > 1. { RED } else { TEXT };
        d.rect(from, place(d, db(l.hold)), PEAK, uy, 0., c);
    }
    if let Some(t) = l.top.filter(|t| *t > 0.002) {
        // The true peak reaches over the edge of its column.
        let ty = place(d, db(t));
        let c = if over { RED } else { HOT };
        d.rect(from - 3., ty, PEAK + 3., uy, 0., c);
        d.rect(from - 3., ty - uy, 2. * ux, 3. * uy, 0., c);
    }
    // The gain reduction comes down from the top.
    if let Some(cut) = l.cut {
        let cx = d.px(end + 7.);
        d.rect(cx - 1., top - 1., THIN + 2., h + 2., 2., INK);
        d.rect(cx, top, THIN, h, 0., METER_WELL);
        for k in 1..4 {
            let ty = d.py(top + h * k as f32 / 4.);
            d.rect(cx, ty, THIN + 3., uy, 0., FAINT);
        }
        let deep = d.py(top + h * (cut / DEEP).clamp(0., 1.));
        d.rect(cx, top, THIN, deep - top, 0., HOT);
        d.center(cx + THIN / 2., top + h + 8., 9., "R", DIM);
    }
    d.hit(a, from - 24., top - 2., x + w - from + 22., foot - top);
    (top + 8., (h - 12.).max(24.))
}
