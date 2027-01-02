// SPDX-License-Identifier: GPL-3.0-or-later
//! What a device does, small enough for a strip of the mixer.
use super::super::{device, instrument, *};
use crate::studio::{
    device::pool::{reports, Seen, CUTS},
    strips::pictures::Pic,
};
use crate::theme::{SCREEN_GRID as GRID, ZERO_LINE as ZERO};

/// Lines of a strip that a picture takes below the name of its device.
pub(in crate::workspace) fn lines(line: f32) -> usize {
    (34. / line).ceil() as usize
}
/// Decibels from the top of a history to its foot.
const DEEP: f32 = 18.;

pub(in crate::workspace) fn draw(
    d: &mut Draw<'_>,
    v: &View<'_>,
    (n, pic): (usize, Pic),
    on: bool,
    (x, y, w, h): (f32, f32, f32, f32),
    rim: u32,
) {
    let (x, y, w, h) = d.snap(x, y, w, h);
    match pic {
        Pic::Module(..) => {
            let which = v.studio.strip_device(n, pic);
            match which.and_then(|w| v.mixer.pool.find(w)) {
                Some(s) if reports(s.shown.module.kind).is_some() => {
                    history(d, s, on, (x, y, w, h));
                }
                Some(s) => device::graph(d, v, &s.shown, x, y, w, h, true),
                // It is there with the next picture.
                None => d.rect(x, y, w, h, 2., WELL),
            }
        }
        Pic::Notes(way) => {
            d.rect(x, y, w, h, 2., WELL);
            if let Some(l) = v.studio.strip_channel(n, way) {
                let accent = if on { RED } else { IDLE };
                instrument::small(d, l, (x + 3., y + 4., w - 6., h - 7.), accent);
            }
        }
    }
    let u = 1. / d.sx;
    d.rect(x, y, w, u, 0., rim);
    d.rect(x, y + h - u, w, u, 0., rim);
    d.rect(x, y, u, h, 0., rim);
    d.rect(x + w - u, y, u, h, 0., rim);
}
/// How far a device has turned down, from the left up to now at the right.
fn history(d: &mut Draw<'_>, s: &Seen, on: bool, (x, y, w, h): (f32, f32, f32, f32)) {
    d.rect(x, y, w, h, 2., WELL);
    let (left, top, wide, tall) = (x + 2., y + 3., w - 4., h - 5.);
    for db in [6., 12.] {
        let at = d.py(top + tall * db / DEEP);
        d.rect(left, at, wide, 1., 0., GRID);
    }
    d.rect(left, d.py(top), wide, 1., 0., ZERO);
    if !on {
        return;
    }
    let each = wide / CUTS as f32;
    let first = CUTS - s.cuts.len().min(CUTS);
    for (k, cut) in s.cuts.iter().enumerate() {
        let (a, b) = (
            left + (first + k) as f32 * each,
            left + (first + k + 1) as f32 * each,
        );
        let (a, b) = (d.px(a), d.px(b));
        let deep = d.py(top + tall * (cut / DEEP).clamp(0., 1.)) - d.py(top);
        if b > a && deep > 0. {
            d.rect(a, d.py(top), b - a, deep, 0., HOT);
        }
    }
    let now = s.cut();
    if now >= 0.1 {
        d.right(x + w - 4., y + h - 8., 9., &told!("-{now:.1}", now), TEXT);
    }
}
