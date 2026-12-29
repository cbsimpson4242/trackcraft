// SPDX-License-Identifier: GPL-3.0-or-later
//! How far a clip is on its way to stems.
use super::*;

/// A bar along the lower edge of the part of a clip in view, and what it is
/// about. `done` is in percent, or None while the clip waits for others.
pub(super) fn progress(
    d: &mut Draw<'_>,
    done: Option<u64>,
    (l, r): (f32, f32),
    (y, h): (f32, f32),
) {
    let w = r - l;
    if w < 6. || h < 6. {
        return;
    }
    let (x, low, w, thick) = d.snap(l + 2., y + h - 5., w - 4., 4.);
    d.rect(x, low, w, thick, 0., EDGE);
    if let Some(done) = done {
        let part = d.px(x + w * done as f32 / 100.) - x;
        d.rect(x, low, part, thick, 0., AMBER);
    }
    let says = match done {
        Some(done) => format!("Splitting {done}%"),
        None => "Waits to be split".into(),
    };
    // On a plate, so that it is read over any wave.
    let wide = d.measure_bold(&says, 10.) + 10.;
    if w < wide || h < 26. {
        return;
    }
    let (px, py, pw, ph) = d.snap(x, low - 17., wide, 15.);
    d.rect(px, py, pw, ph, 2., INK);
    d.bold(px + 5., py + ph / 2., 10., &says, TEXT);
}
