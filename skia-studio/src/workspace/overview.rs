// SPDX-License-Identifier: GPL-3.0-or-later
//! The strip above the arrangement with the whole song, and the part of it
//! that is in view. The gestures live in `studio/tools/views.rs`.
use super::*;
use crate::studio::tools::Part;

pub(super) const ABOUT: &str =
    "The whole song: drag the part in view, or its ends to zoom. Double-click shows everything";
/// Space at the top and the bottom of the picture, and a row while there are
/// few enough of them.
const EDGE: f32 = 2.;
const ROW: f32 = 2.;
/// Least width of the part in view.
const THUMB: f32 = 7.;
/// Material of one row that lies this close is drawn in one piece.
const JOIN: f32 = 0.75;

pub(super) fn strip(d: &mut Draw<'_>, v: &View<'_>, x: f32, y: f32, w: f32) {
    let (left, wide, h) = (x + HEAD, w - HEAD, scroll_h());
    d.rect(x, y, w, h, 0., BASE);
    head(d, v, x, y, h);
    let end = v.studio.strip_end() as f64;
    let at = |f: f64| left + (f / end) as f32 * wide;
    let a = Action::Hand(Part::Strip);
    let hot = heat(v, a);
    let (from, to) = (at(v.start as f64), at((v.start + v.span) as f64));
    let mid = (from + to) / 2.;
    let half = ((to - from) / 2.).max(THUMB / 2.);
    let from = (mid - half).clamp(left, left + wide - THUMB);
    let to = (mid + half).clamp(from + THUMB, left + wide);
    d.clip(left, y, wide, h);
    let face = mix(VIEW_THUMB, LIFT, 0.05 + hot * 0.08);
    d.rect(from, y + 1., to - from, h - 3., 0., face);
    material(d, v, y, h, wide, &at);
    let lanes = v.arrange.strands.mark.filter(|_| v.studio.strands_ready());
    if let Some((p, q)) = v.arrange.range.or(lanes) {
        let (l, r) = (at(p as f64), at(q as f64));
        d.wash(l, y + 1., (r - l).max(1.), h - 3., LIFT, 60);
    }
    // The ends are handles, and reach over the whole height.
    let edge = mix(MID, TEXT, hot);
    for l in [from, to - 2.] {
        d.rect(l, y + 1., 2., h - 3., 0., edge);
    }
    d.rect(from, y + 1., to - from, 1., 0., edge);
    d.rect(from, y + h - 3., to - from, 1., 0., edge);
    let now = d.px(at(v.cursor as f64).min(left + wide - 1.));
    d.rect(now, y, 1., h - 1., 0., HOT);
    d.restore();
    d.rect(x, y + h - 1., w, 1., 0., INK);
    d.rect(left - 1., y, 1., h, 0., INK);
    d.hit(a, left, y, wide, h - 1.);
}
/// Every track of the song in the colour of its clips, one above the other.
fn material(d: &mut Draw<'_>, v: &View<'_>, y: f32, h: f32, wide: f32, at: &dyn Fn(f64) -> f32) {
    let n = v.session.tracks.len().max(1) as f32;
    let room = h - 1. - 2. * EDGE;
    let step = (room / n).min(ROW);
    let top = y + EDGE + (room - step * n) / 2.;
    for (i, t) in v.session.tracks.iter().enumerate() {
        let c = mix(BASE, hue(v, i), if audible(v, t) { 0.85 } else { 0.4 });
        // Whole pixels, so that all rows are equally clear.
        let row = d.py(top + i as f32 * step);
        let gap = if step >= ROW { d.unit().1 } else { 0. };
        let tall = (d.py(top + (i + 1) as f32 * step) - row - gap).max(d.unit().1);
        let mut run: Option<(f32, f32)> = None;
        let mut put = |(l, r): (f32, f32)| d.rect(l, row, (r - l - 0.5).max(0.75), tall, 0., c);
        for k in t.lane.clips.iter().filter(|c| !c.is_blank()) {
            let (l, r) = (at(k.start as f64), at(k.end() as f64));
            match &mut run {
                // Many short clips are one line at this size.
                Some(b) if wide > 0. && l >= b.0 && r - b.1 < JOIN * 2. && l - b.1 < JOIN => {
                    b.1 = b.1.max(r)
                }
                _ => {
                    if let Some(b) = run.replace((l, r)) {
                        put(b);
                    }
                }
            }
        }
        if let Some(b) = run {
            put(b);
        }
    }
}
/// The name of the strip, the way back and the switch for the playhead.
fn head(d: &mut Draw<'_>, v: &View<'_>, x: f32, y: f32, h: f32) {
    let cy = y + (h - 1.) / 2.;
    d.text(x + 12., cy, 10., "Overview", DIM);
    let (w, tall) = (room::or(22., 34.), h - 2.);
    let back = Action::Hand(Part::Back);
    let on = v.studio.view_ready();
    let at = x + HEAD - 2. * (w + 2.) - 4.;
    let hot = if on { heat(v, back) } else { 0. };
    key(d, at, y, w, tall, false, LIT, hot);
    if on {
        d.hit(back, at, y, w, tall);
    }
    let c = if on { TEXT } else { FAINT };
    let (mx, my) = (d.px(at + w / 2.), d.py(cy));
    // An arrow that turns back to the left.
    d.poly(
        &[(mx - 6., my - 2.), (mx - 1., my - 6.), (mx - 1., my + 2.)],
        c,
    );
    d.line(mx - 1., my - 2., mx + 3., my - 2., 1.4, c);
    d.line(mx + 3., my - 2., mx + 5., my + 1., 1.4, c);
    d.line(mx + 5., my + 1., mx + 3., my + 4., 1.4, c);
    let at = at + w + 2.;
    let follow = v.studio.keeping_up();
    let c = hands::small(
        d,
        v,
        hands::command("view.follow"),
        (at, y, w, tall),
        follow,
    );
    let mx = d.px(at + w / 2.);
    // The playhead with a view that goes along.
    d.rect(mx - 0.5, my - 5., 1.5, 10., 0., c);
    d.poly(&[(mx + 3., my - 3.), (mx + 7., my), (mx + 3., my + 3.)], c);
    d.rect(mx - 7., my - 4., 1., 8., 0., c);
    if follow {
        d.rect(at + 5., y + tall - 2., w - 10., 1., 0., HOT);
    }
}
