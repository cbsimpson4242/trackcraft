// SPDX-License-Identifier: GPL-3.0-or-later
//! What is in a folder, on its own row: blocks of clips, with a thin line for
//! every track, and what is dragged there.
use super::*;
use crate::{
    session::{folders::Row, ranges::groups::covered},
    studio::arrange::Part,
};

/// The blocks of a folder's row, which can be pointed at.
pub(super) fn summary(
    d: &mut Draw<'_>,
    v: &View<'_>,
    axis: &Axis,
    (row, k): (usize, usize),
    y: f32,
    h: f32,
) {
    let f = &v.session.folders[k];
    let tracks = v.session.folder_tracks(f.id);
    if tracks.is_empty() {
        let text = "Empty. Drag tracks here, or paste them below";
        d.text(axis.x + 10., y + h / 2., 10., text, DIM);
        return;
    }
    let (left, right) = (axis.x, axis.x + axis.w);
    let c = rows::folder_hue(v, k);
    let (_, uy) = d.unit();
    let (top, tall) = (y + 2., h - 5.);
    let mut frames = vec![];
    for (n, &(a, b)) in v.session.folder_blocks(f.id).iter().enumerate() {
        let (l, r) = (axis.at(a as f64), axis.at(b as f64));
        if r < left || l > right {
            continue;
        }
        let me = Action::Arrange(Part::Block(row, n));
        let on = v.studio.block_picked(f.id, (a, b));
        let deep = if f.folded { 0.2 } else { 0.1 };
        let base = mix(WELL, c, deep + heat(v, me) * 0.1);
        let w = (r - l - 1.).max(1.);
        d.rect(l, top, w, tall, if w > 6. { 2. } else { 0. }, base);
        if w > 6. {
            d.rect(l + 1., top, w - 2., uy, 0., mix(base, c, 0.35));
        }
        let (l, r) = (l.max(left), r.min(right));
        d.hit(me, l, top, (r - l).max(4.), tall);
        if on {
            frames.push((l, r));
        }
    }
    let count = tracks.len() as f32;
    let (top, room) = (y + 6., h - 13.);
    // More tracks than lines share them. A few stay thin enough to read as a
    // summary and not as clips.
    let pitch = (room / count).min(12.);
    let line = pitch.max(2.);
    let top = top + ((room - pitch * count) / 2.).floor().max(0.);
    let shade = if f.folded { 0.85 } else { 0.4 };
    for (r, i) in tracks.enumerate() {
        let t = &v.session.tracks[i];
        let at = top + (r as f32 * pitch).min((room - line).max(0.));
        let live = audible(v, t);
        let mut last = f32::NEG_INFINITY;
        for c in t.lane.clips.iter().filter(|c| !c.is_blank()) {
            let (l, r) = (axis.at(c.start as f64), axis.at(c.end() as f64));
            // Many clips in one pixel are drawn once.
            let same = r - l < 2. && (r - last).abs() < 1.;
            if r < left || l > right || same {
                continue;
            }
            last = r;
            let ink = match live && c.heard() {
                true => clip_hue(v, i, c),
                false => OFF_ICON_SOFT,
            };
            let ink = mix(WELL, ink, shade);
            d.rect(l, at, (r - l - 1.).max(1.), (line - 1.).max(1.), 0., ink);
        }
    }
    for (l, r) in frames {
        rows::frame(d, l, y + 2., r - l - 1., tall, TEXT);
    }
}

/// Clips of a folded folder on their way elsewhere: where they would go on
/// its row.
pub(super) fn ghosts(d: &mut Draw<'_>, v: &View<'_>, axis: &Axis, places: &[(usize, f32, f32)]) {
    let Some(g) = &v.arrange.ghost else { return };
    for &(n, y, h) in places {
        let Row::Folder(k) = v.arrange.rows[n].row else {
            continue;
        };
        let f = &v.session.folders[k];
        if !f.folded {
            continue;
        }
        let tracks = v.session.folder_tracks(f.id);
        let to = |c: &&(usize, usize, usize)| tracks.contains(&c.2);
        let spans = g.clips.iter().filter(to).map(|&(i, j, _)| {
            let c = &v.session.tracks[i].lane.clips[j];
            let at = |frame: u64| frame.saturating_add_signed(g.dt);
            (at(c.start), at(c.end()))
        });
        for (a, b) in covered(spans) {
            let (l, r) = (axis.at(a as f64), axis.at(b as f64));
            let (l, r) = (l.max(axis.x), r.min(axis.x + axis.w));
            if r <= l {
                continue;
            }
            let (ink, wash) = match g.fits {
                true => (TEXT, LIFT),
                false => (RED, RED),
            };
            d.wash(l, y + 2., r - l, h - 5., wash, 40);
            rows::frame(d, l, y + 2., r - l, h - 5., ink);
            if g.copy && r - l > 16. {
                let ((cx, cy), (ux, uy)) = ((d.px(l + 9.), d.py(y + 11.)), d.unit());
                d.rect(cx - 4., cy, 9., uy, 0., ink);
                d.rect(cx, cy - 4., ux, 9., 0., ink);
            }
        }
    }
}
