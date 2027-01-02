// SPDX-License-Identifier: GPL-3.0-or-later
//! A message of a script, above everything at the foot of a window. It has no
//! hits: a click goes to what lies below. What it says is in
//! `studio/control/notice.rs`.
use super::*;

const TALL: f32 = 34.;
const SIZE: f32 = 13.;

/// `foot` is where the panels of the window end.
pub(super) fn draw(d: &mut Draw<'_>, v: &View<'_>, w: f32, foot: f32) {
    let Some(text) = v.studio.notice() else {
        return;
    };
    let text = fit_bold(d, own(text), SIZE, (w - 100.).min(640.));
    let wide = (d.measure_bold(&text, SIZE) + 44.).ceil();
    let (x, y) = (d.px((w - wide) / 2.), d.py(foot - TALL - 16.));
    d.bezel(x - 1., y - 1., wide + 2., TALL + 2., 7., INK, INK);
    d.bezel(x, y, wide, TALL, 6., MID, PANEL);
    d.rect(x + 12., y + 10., 3., TALL - 20., 0., HOT);
    d.bold(x + 26., y + TALL / 2., SIZE, &text, TEXT);
}
