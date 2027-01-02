// SPDX-License-Identifier: GPL-3.0-or-later
//! How far a clip is on its way to stems, and the sign of a stem type.
use super::*;
use crate::session::stemtypes::Type;

/// Width of the sign that says what part of the music a strip is.
pub(super) const SIGN: f32 = 19.;
/// Two letters in a frame. One that a strip has from what it is in is dimmer.
pub(super) fn sign(d: &mut Draw<'_>, of: Option<&(Type, bool)>, x: f32, mid: f32) {
    let Some((of, own)) = of else { return };
    let (x, y, w, h) = d.snap(x, mid - 7., SIGN, 14.);
    let (edge, ink) = if *own { (MID, TEXT) } else { (FAINT, MID) };
    d.rect(x, y, w, h, 0., WELL);
    rows::frame(d, x, y, w, h, edge);
    d.center(x + w / 2., y + h / 2., 9.5, of.sign(), ink);
}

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
        Some(done) => told!("Splitting {done}%", done),
        None => say("Waits to be split").into(),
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
