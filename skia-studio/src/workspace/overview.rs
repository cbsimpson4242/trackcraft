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
    // Where many tracks share one row of pixels, only the last of them is seen.
    let deep = step(v, h) < d.unit().1 / 2.;
    let sheet = deep.then(|| Sheet::new(d, at(0.), y, wide, h));
    rows(d, v, (y, h, wide), at, sheet);
}
/// Height of a track.
fn step(v: &View<'_>, h: f32) -> f32 {
    let n = v.session.tracks.len().max(1) as f32;
    ((h - 1. - 2. * EDGE) / n).min(ROW)
}
fn rows(
    d: &mut Draw<'_>,
    v: &View<'_>,
    (y, h, wide): (f32, f32, f32),
    at: &dyn Fn(f64) -> f32,
    mut sheet: Option<Sheet>,
) {
    let n = v.session.tracks.len().max(1) as f32;
    let room = h - 1. - 2. * EDGE;
    let step = step(v, h);
    let top = y + EDGE + (room - step * n) / 2.;
    let any = v.session.tracks.iter().any(|t| t.lane.solo);
    for (i, t) in v.session.tracks.iter().enumerate() {
        let free = t.lane.solo || t.lane.routing.safe || !any;
        let heard = !t.lane.mute && free;
        let c = mix(BASE, hue(v, i), if heard { 0.85 } else { 0.4 });
        // Whole pixels, so that all rows are equally clear.
        let row = d.py(top + i as f32 * step);
        let gap = if step >= ROW { d.unit().1 } else { 0. };
        let tall = (d.py(top + (i + 1) as f32 * step) - row - gap).max(d.unit().1);
        let mut run: Option<(f32, f32)> = None;
        let mut put = |(l, r): (f32, f32)| {
            let w = (r - l - 0.5).max(0.75);
            match &mut sheet {
                Some(s) => s.fill(d.snapped(l, row, w, tall), c),
                None => d.rect(l, row, w, tall, 0., c),
            }
        };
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
    if let Some(s) = sheet {
        s.draw(d);
    }
}
/// The pixels of the strip before they are drawn. A thousand tracks lie a
/// hundred deep on its few rows, and drawing them all took longer than the rest
/// of the window.
struct Sheet {
    /// Its first pixel, and how many there are.
    from: (i32, i32),
    wide: usize,
    cells: Vec<Option<u32>>,
}
impl Sheet {
    fn new(d: &Draw<'_>, x: f32, y: f32, w: f32, h: f32) -> Self {
        let [l, t, r, b] = d.snapped(x, y, w, h);
        let size = |a: i32, b: i32| (b - a).max(0) as usize;
        Self {
            from: (l, t),
            wide: size(l, r),
            cells: vec![None; size(l, r) * size(t, b)],
        }
    }
    fn fill(&mut self, [l, t, r, b]: [i32; 4], c: u32) {
        let place = |x: i32| ((x - self.from.0).max(0) as usize).min(self.wide);
        let (l, r) = (place(l), place(r));
        for y in (t - self.from.1).max(0)..b - self.from.1 {
            let row = y as usize * self.wide;
            if let Some(cells) = self.cells.get_mut(row + l..row + r) {
                cells.fill(Some(c));
            }
        }
    }
    /// Neighbours of one colour go in one piece.
    fn draw(self, d: &mut Draw<'_>) {
        let (sx, sy) = (d.sx, d.sy);
        for (y, row) in self.cells.chunks(self.wide.max(1)).enumerate() {
            let mut x = 0;
            for same in row.chunk_by(|a, b| a == b) {
                if let Some(c) = same[0] {
                    let (l, t) = (self.from.0 + x, self.from.1 + y as i32);
                    d.rect(l as f32 / sx, t as f32 / sy, same.len() as f32 / sx, 1. / sy, 0., c);
                }
                x += same.len() as i32;
            }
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

#[cfg(test)]
#[path = "overview_tests.rs"]
mod tests;
