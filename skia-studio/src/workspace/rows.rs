// SPDX-License-Identifier: GPL-3.0-or-later
//! The arrangement: rows of tracks and folders with their clips, the ruler's
//! strips for markers and marked time, and what is dragged over them.
use super::*;
use crate::studio::arrange::Part;

pub(super) fn describe(part: Part) -> &'static str {
    match part {
        Part::Field => {
            "Click moves the playhead, drag frames clips, Alt+drag marks time on some tracks"
        }
        Part::Time => "Drag marks time, Shift+click stretches it, right-click clears it",
        Part::Edge(_) => "Drag to change where the marked time begins or ends",
        Part::Flags => "Double-click adds a marker",
        Part::Flag(_) => {
            "Click goes there, drag moves it, double-click renames it, right-click removes it"
        }
        Part::KeyMark(_) => {
            "Click goes to this key, drag moves the change, double-click chooses, right-click removes"
        }
        Part::Height(_) => "Drag to change the height of this row, right-click resets it",
        Part::Fold(_) => "Fold or unfold this folder",
        Part::Folder(_) => "Click selects this folder, double-click folds it, drag moves it",
        Part::Block(..) => {
            "All clips of this folder here: drag moves them, Ctrl+drag copies, double-click opens the folder"
        }
        Part::Clear => "Show all tracks again",
        Part::Takes(p) => takes::describe(p),
        Part::Strand(p) => strands::describe(p),
    }
}

pub(super) fn arrangement(d: &mut Draw<'_>, v: &View<'_>, x: f32, y: f32, w: f32, h: f32) {
    let axis = Axis {
        x: x + HEAD,
        w: w - HEAD,
        start: v.start as f64,
        span: v.span.max(1) as f64,
    };
    toolbar(d, v, x, y, w);
    overview::strip(d, v, x, y + TOOLS, w);
    let top = y + TOOLS + scroll_h();
    // Below the ruler: tempo, and lanes of what has no row of its own.
    let pinned = v.tempo.height().max(v.arrange.strands.head);
    let lanes = top + ruler_h() + pinned;
    let tall = (h - TOOLS - ruler_h() - scroll_h() - pinned).max(1.);
    let bottom = lanes + tall;
    let sections = v.session.sections();
    ruler(d, v, &axis, &sections, x, top);
    if v.tempo.shown {
        tempo_lane::lane(d, v, &axis, &sections, top + ruler_h());
    }
    let from = top + ruler_h() + v.tempo.height();
    if lanes > from {
        let hits = d.hits.len();
        d.clip(x, from, w, lanes - from);
        let y = from - v.arrange.strands.slid;
        strands::below(d, v, &axis, &sections, None, y, (from, lanes));
        d.restore();
        within(d, hits, from, lanes);
    }

    let a = v.arrange;
    d.rect(axis.x, lanes, axis.w, tall, 0., WELL);
    // Every row in view with its place. The last one may be cut off.
    let mut places: Vec<(usize, f32, f32)> = vec![];
    let mut at = lanes - a.strands.inside(v.first);
    for (r, height) in a.heights.iter().enumerate().skip(v.first) {
        if at >= bottom - 1. {
            break;
        }
        places.push((r, at, *height));
        at += height;
    }
    let below = at.min(bottom);
    // Everything about rows stays below the ruler.
    d.clip(x, lanes, w, tall);
    for &(r, ry, rh) in &places {
        let wash = match a.rows[r].row {
            Row::Track(i) if a.folder.is_none() && i == v.selected => Some(hue(v, i)),
            Row::Track(i) if a.tracks.contains(&i) => Some(hue(v, i)),
            Row::Folder(k) => {
                let f = &v.session.folders[k];
                let on = a.folder == Some(f.id);
                let c = folder_hue(v, k);
                d.rect(axis.x, ry, axis.w, rh - 1., 0., mix(WELL, c, 0.05));
                on.then_some(c)
            }
            _ => None,
        };
        if let Some(c) = wash {
            d.rect(axis.x, ry, axis.w, rh - 1., 0., mix(WELL, c, 0.1));
        }
    }
    d.restore();
    d.clip(axis.x, top + flag_h(), axis.w, bottom - top - flag_h());
    hands::grid(d, v, &axis, &sections, lanes, tall);
    d.restore();
    // Empty lane space and ruler share one horizontal scale.
    d.hit(Action::Arrange(Part::Field), axis.x, lanes, axis.w, tall);
    d.clip(x, lanes, w, tall);
    let hits = d.hits.len();
    for &(r, ry, rh) in &places {
        d.rect(axis.x, ry + rh - 1., axis.w, 1., 0., INK);
        let line = a.rows[r];
        let own = a.own.get(r).map_or(rh, |h| h.min(rh));
        // Where the lanes with automation begin.
        let bar = a.strands.bars.iter().find(|b| b.row == Some(r));
        let end = bar.map_or(rh, |b| b.top);
        match line.row {
            Row::Track(i) => {
                let t = &v.session.tracks[i];
                head(d, v, (r, i), line.depth, t, (x, ry, own));
                d.clip(axis.x, ry, axis.w, rh);
                let score = score(t, v.studio.note_look().tint);
                let ends = t.clip_ends();
                let picked = |k| match v.arrange.clips.is_empty() {
                    true => (i, k) == (v.selected, v.clip),
                    false => v.arrange.picked(i, k),
                };
                for k in clips::order(t, picked) {
                    let c = (&t.lane.clips[k], ends[k]);
                    clip(d, v, &axis, (i, k), t, c, score.as_ref(), ry + 2., own - 5.);
                    let c = c.0;
                    takes::badge(d, v, &axis, (i, k), c, (ry + 2., own - 5.));
                }
                audio::extent(d, v, &axis, i, (ry, own - 1.));
                takes::taping(d, v, &axis, i, ry, own - 1.);
                d.restore();
                if end > own {
                    takes::lanes(d, v, &axis, i, (x, ry + own, end - own));
                }
            }
            Row::Folder(k) => {
                folder(d, v, (r, k), line.depth, (x, ry, own));
                d.clip(axis.x, ry, axis.w, own);
                blocks::summary(d, v, &axis, (r, k), ry, own);
                d.restore();
            }
        }
        strands::cover(d, v, &axis, &sections, r, ry);
        strands::below(d, v, &axis, &sections, Some(r), ry, (lanes, bottom));
        // The edge of a row sets its height.
        let edge = Action::Arrange(Part::Height(r));
        let hot = heat(v, edge);
        // With lanes below it, a row ends where its own part does.
        let rh = if bar.is_some() { own } else { rh };
        if hot > 0. {
            d.rect(x, ry + rh - 3., HEAD, 3., 0., mix(FAINT, TEXT, hot));
        }
        // Two fingers do that where the edge is too thin for one.
        if !room::on() {
            d.hit(edge, x, ry + rh - 4., HEAD - 60., 5.);
        }
    }
    whole(d, hits, lanes, bottom);
    within(d, hits, lanes, bottom);
    if below < bottom {
        d.rect(x, below, HEAD, bottom - below, 0., BASE);
    }
    over(d, v, &axis, &places, lanes, tall);
    hands::lanes(d, v, &axis, &places);
    d.restore();
    d.clip(x, top + ruler_h(), w, bottom - top - ruler_h());
    let tempo = top + ruler_h();
    strands::over(d, v, &axis, |n| {
        let s = &a.strands.seen[n];
        match s.row {
            Some(r) => {
                let row = places.iter().find(|p| p.0 == r);
                row.map_or(-100., |p| p.1 + s.top)
            }
            None => tempo + v.tempo.height() + s.top - a.strands.slid,
        }
    });
    d.restore();
    d.rect(axis.x - 1., top, 1., bottom - top, 0., INK);
    if v.session.tracks.is_empty() {
        welcome(d, v, axis.x + axis.w / 2., (lanes, bottom));
    } else if a.rows.is_empty() {
        let mid = (lanes + bottom) / 2.;
        d.center(
            axis.x + axis.w / 2.,
            mid,
            13.,
            "No track has this name",
            TEXT,
        );
    }
    playhead(d, v, &axis, top + flag_h(), bottom);
    strands::chooser(d, v, axis.x, top, axis.w, bottom - top);
}
/// A finger gets a whole key or none, and scrolls to the others, as with the
/// ends of clips. The divider reaches up over the last row.
fn whole(d: &mut Draw<'_>, first: usize, top: f32, bottom: f32) {
    let bottom = bottom - (room::LEAST - grip_h());
    let mut n = 0;
    d.hits.retain(|h| {
        n += 1;
        let rest = (h.y + h.h).min(bottom) - h.y.max(top);
        let end = matches!(h.action, Action::Left(..) | Action::Right(..));
        let key = h.h >= 28. && h.h < 40. || end && rest < room::LEAST;
        n <= first || !room::on() || !key || rest >= h.h - 1.
    });
}
/// What is cut off by an edge cannot be pointed at there.
fn within(d: &mut Draw<'_>, first: usize, top: f32, bottom: f32) {
    for h in &mut d.hits[first..] {
        let end = (h.y + h.h).min(bottom);
        h.y = h.y.max(top);
        h.h = end - h.y;
    }
    d.hits.retain(|h| h.h > 0.);
}
pub(super) fn folder_hue(v: &View<'_>, k: usize) -> u32 {
    let f = &v.session.folders[k];
    match f.look.color {
        // Folders without a colour of their own stay neutral.
        0 => NEUTRAL,
        n => tint(n, k),
    }
}
fn playhead(d: &mut Draw<'_>, v: &View<'_>, axis: &Axis, top: f32, bottom: f32) {
    let at = axis.at(v.cursor as f64);
    if at < axis.x || at > axis.x + axis.w {
        return;
    }
    let px = d.px(at);
    let ux = d.unit().0;
    d.rect(px - ux, top + 10., 3. * ux, bottom - top - 10., 0., INK);
    d.rect(px, top + 10., ux, bottom - top - 10., 0., HOT);
    // The marker is centred on the hairline.
    let m = px + ux / 2.;
    d.poly(
        &[
            (m - 6., top + 3.),
            (m + 6., top + 3.),
            (m + 6., top + 8.),
            (m, top + 14.),
            (m - 6., top + 8.),
        ],
        INK,
    );
    d.poly(
        &[
            (m - 5., top + 4.),
            (m + 5., top + 4.),
            (m + 5., top + 7.5),
            (m, top + 12.5),
            (m - 5., top + 7.5),
        ],
        HOT,
    );
}
/// Marked time, frames, ghosts and drop marks, over the clips.
fn over(
    d: &mut Draw<'_>,
    v: &View<'_>,
    axis: &Axis,
    places: &[(usize, f32, f32)],
    lanes: f32,
    tall: f32,
) {
    let a = v.arrange;
    let (ux, uy) = d.unit();
    if let Some((from, to)) = a.range {
        let (l, r) = (axis.at(from as f64), axis.at(to as f64));
        let (l, r) = (l.max(axis.x), r.min(axis.x + axis.w));
        if r > l {
            for &(n, ry, rh) in places {
                let on = match a.rows[n].row {
                    Row::Track(i) => a.lanes.as_ref().is_none_or(|x| x.contains(&i)),
                    // The row of a folder stands for all of its tracks.
                    Row::Folder(k) => a.lanes.as_ref().is_none_or(|x| {
                        let mut own = v.session.folder_tracks(v.session.folders[k].id);
                        !own.is_empty() && own.all(|i| x.contains(&i))
                    }),
                };
                if on {
                    let own = a.own.get(n).map_or(rh, |h| h.min(rh));
                    d.wash(l, ry, r - l, own - 1., LIFT, 26);
                }
            }
            // Lanes that are meant as well: those that were marked, and all of
            // these tracks where curves go along with clips.
            let folders = a.lanes.as_deref().map_or(vec![], |l| v.session.folder_lanes(l));
            for s in a.strands.seen.iter().filter(|s| !s.place.cover) {
                let row = s.row.and_then(|r| places.iter().find(|p| p.0 == r));
                let Some(&(_, ry, _)) = row else { continue };
                let (owner, param) = (s.place.owner, &s.place.param);
                let track = match owner {
                    auto::Owner::Track(i) => a.lanes.as_ref().is_none_or(|x| x.contains(&i)),
                    _ => a.lanes.is_none(),
                };
                let mut meant = a.curves.iter().chain(&folders);
                let marked = meant.any(|c| c.0 == owner && c.1 == *param);
                if marked || track && v.session.follows(owner, param) {
                    d.wash(l, ry + s.top, r - l, s.h - 1., LIFT, 26);
                }
            }
            d.rect(l, lanes, ux, tall, 0., MID);
            d.rect(r - ux, lanes, ux, tall, 0., MID);
        }
    }
    let top = a.above(v.first) + a.strands.inside(v.first);
    if let Some((p, q)) = a.band() {
        let (l, r) = (axis.at(p.0), axis.at(q.0));
        let (l, r) = (l.max(axis.x), r.min(axis.x + axis.w));
        let (t, b) = (lanes + p.1 - top, lanes + q.1 - top);
        let (t, b) = (t.max(lanes), b.min(lanes + tall));
        if r > l && b > t {
            d.wash(l, t, r - l, b - t, LIFT, 22);
            frame(d, l, t, r - l, b - t, TEXT);
        }
    }
    if let Some(arrange::Grab::Draw { from, to, row }) = a.grab() {
        let (l, r) = (axis.at(from.min(to) as f64), axis.at(from.max(to) as f64));
        let (l, r) = (l.max(axis.x), r.min(axis.x + axis.w));
        if let Some(&(_, ry, rh)) = places.iter().find(|p| p.0 == row).filter(|_| r > l) {
            d.wash(l, ry + 2., r - l, rh - 5., LIFT, 40);
            frame(d, l, ry + 2., r - l, rh - 5., TEXT);
        }
    }
    if let Some(g) = &a.ghost {
        for &(i, j, to) in &g.clips {
            let c = &v.session.tracks[i].lane.clips[j];
            let row = places.iter().find(|p| a.rows[p.0].row == Row::Track(to));
            let Some(&(r, ry, rh)) = row else { continue };
            let rh = a.own.get(r).map_or(rh, |h| h.min(rh));
            let start = c.start as f64 + g.dt as f64;
            let (l, r) = (axis.at(start), axis.at(start + c.len as f64));
            let (l, r) = (l.max(axis.x), r.min(axis.x + axis.w));
            if r <= l {
                continue;
            }
            let (ink, c) = (TEXT, clip_hue(v, i, c));
            d.wash(
                l,
                ry + 2.,
                r - l,
                rh - 5.,
                c,
                120,
            );
            frame(d, l, ry + 2., r - l, rh - 5., ink);
            if g.copy && r - l > 16. {
                // Shape as well as colour says that these are copies.
                let (cx, cy) = (d.px(l + 9.), d.py(ry + 11.));
                d.rect(cx - 4., cy, 9., uy, 0., ink);
                d.rect(cx, cy - 4., ux, 9., 0., ink);
                if g.linked && r - l > 44. {
                    clips::link(d, l + 20., ry + 11.5, 11., ink, mix(WELL, c, 0.5));
                }
            }
        }
    }
    blocks::ghosts(d, v, axis, places);
    if let Some(p) = a.drop {
        let x = axis.x - HEAD;
        if let Some(&(_, ry, rh)) = p.into.and_then(|r| places.iter().find(|q| q.0 == r)) {
            frame(d, x + 1., ry, HEAD - 2., rh - 1., HOT);
        }
        let y = lanes + p.y - top;
        let left = x + p.depth as f32 * STEP_IN;
        d.rect(left, y - 1., axis.x + axis.w - left, 2., 0., HOT);
    }
}
pub(super) fn frame(d: &mut Draw<'_>, x: f32, y: f32, w: f32, h: f32, c: u32) {
    let ((x, y, w, h), (ux, uy)) = (d.snap(x, y, w, h), d.unit());
    d.rect(x, y, w, uy, 0., c);
    d.rect(x, y + h - uy, w, uy, 0., c);
    d.rect(x, y, ux, h, 0., c);
    d.rect(x + w - ux, y, ux, h, 0., c);
}

// ------------------------------------------------------------------- ruler

/// Above the names: how many tracks there are, and the filter.
pub(super) fn corner(d: &mut Draw<'_>, v: &View<'_>, x: f32, y: f32) {
    d.rect(x, y, HEAD, ruler_h(), 0., PANEL);
    d.rect(x, y + ruler_h() - 1., HEAD, 1., 0., INK);
    let rows = v.arrange.rows.len();
    let first = v.first.min(rows.saturating_sub(1));
    let last = (first + v.arrange.shown(first).max(1)).min(rows);
    let clear = Action::Arrange(Part::Clear);
    if v.arrange.filter.is_empty() {
        d.text(x + 12., y + 17., 11., "Tracks", TEXT);
        let add = Action::Command(commands::index("track.new") as u16);
        let w = room::or(22., 28.);
        let bx = x + HEAD - 90. - w;
        button(d, v, add, bx, y + 8., w, 18., "", false, true);
        d.center(bx + w / 2., y + 17., 13., "+", TEXT);
    } else {
        // The filter in force, which a click takes away.
        let label = fit(d, &told!("“{filter}”", filter = v.arrange.filter), 11., HEAD - 118.);
        let w = d.measure(&label, 11.) + 26.;
        let hot = heat(v, clear);
        d.bezel(x + 8., y + 8., w, 18., 3., HOT, mix(TINT, FAINT, hot * 0.5));
        d.text(x + 14., y + 17., 11., &label, TEXT);
        cross(d, x + w - 1., y + 17., TEXT);
        d.hit(clear, x + 8., y + 6., w, 22.);
    }
    let count = match rows {
        0 => say("None yet").into(),
        _ => told!("{first} to {last} of {rows}", first = first + 1, last, rows),
    };
    let count = fit(d, &count, 10., HEAD - 74.);
    d.text(x + 12., y + 35., 10., &count, DIM);
    strands::switch(d, v, auto::Owner::PROJECT, x + HEAD - 85., y + 8., 22., 18.);
    for (a, bx, on) in [
        (Action::ScrollUp, 58., first > 0),
        (Action::ScrollDown, 32., last < rows),
    ] {
        button(d, v, a, x + HEAD - bx, y + 14., 24., 21., "", false, on);
    }
}
pub(super) fn cross(d: &mut Draw<'_>, x: f32, y: f32, c: u32) {
    let (x, y) = (d.px(x), d.py(y));
    d.line(x - 3., y - 3., x + 3., y + 3., 1.3, c);
    d.line(x - 3., y + 3., x + 3., y - 3., 1.3, c);
}
/// The strip with named markers.
pub(super) fn flags(d: &mut Draw<'_>, v: &View<'_>, axis: &Axis, y: f32) {
    let strip = Action::Arrange(Part::Flags);
    let hot = heat(v, strip);
    d.rect(
        axis.x,
        y,
        axis.w,
        flag_h(),
        0.,
        mix(HEAD_CORNER, LIFT, hot * 0.04),
    );
    d.rect(axis.x, y + flag_h() - 1., axis.w, 1., 0., INK);
    d.hit(strip, axis.x, y, axis.w, flag_h());
    let cues = &v.session.cues;
    let tonal = &v.session.tonal;
    if cues.is_empty() && tonal.is_default() && hot > 0. {
        let text = "Double-click adds a marker here";
        d.text(axis.x + 8., y + 7.5, 10., text, MID);
    }
    d.clip(axis.x, y, axis.w, flag_h());
    for (i, f) in cues.iter().enumerate() {
        let x = d.px(axis.at(f.frame as f64));
        if x > axis.x + axis.w {
            break;
        }
        let next = cues.get(i + 1);
        let end = next.map_or(axis.x + axis.w, |n| axis.at(n.frame as f64));
        let a = Action::Arrange(Part::Flag(i));
        let on = v.arrange.flag == Some(f.frame);
        let hot = heat(v, a);
        let label = fit(d, &f.name, 10., (end - x - 14.).min(160.));
        let w = match label.is_empty() {
            true => 7.,
            false => d.measure(&label, 10.) + 12.,
        };
        if x + w < axis.x {
            continue;
        }
        let face = if on { HOT } else { mix(FLAG, TEXT, hot * 0.4) };
        d.rect(x, y + 1., w, flag_h() - 3., 2., face);
        d.rect(x, y + 1., 2., flag_h() - 1., 0., mix(face, LIFT, 0.4));
        d.text(x + 6., y + 7., 10., &label, ink_on(face));
        comment::corner(d, &f.comment, x + w, y + 1., ink_on(face));
        let ahead = (end - x - w - 14.).min(220.);
        comment::beside(d, &f.comment, x + w + 6., y + 7., ahead, MID);
        let l = x.max(axis.x);
        d.hit(a, l, y, x + w - l, flag_h() - 1.);
    }
    keys(d, v, axis, y);
    d.restore();
}
/// The key of the project and its changes, on the strip of the markers. They
/// are outlined, so that nobody takes them for markers.
fn keys(d: &mut Draw<'_>, v: &View<'_>, axis: &Axis, y: f32) {
    let tonal = &v.session.tonal;
    let first = (0, tonal.key);
    let changes = tonal.marks.iter().map(|m| (m.frame, m.key));
    let all: Vec<_> = [first].into_iter().chain(changes).collect();
    let cues = &v.session.cues;
    for (i, &(frame, key)) in all.iter().enumerate() {
        if i == 0 && key.is_none() {
            continue;
        }
        let mut x = d.px(axis.at(frame as f64));
        // A marker on the same place comes first.
        if let Some(f) = cues.iter().find(|f| f.frame == frame) {
            x += d.measure(fit(d, &f.name, 10., 60.), 10.) + 13.;
        }
        let next = all.get(i + 1).map(|n| n.0);
        let cue = cues.iter().map(|c| c.frame).find(|c| *c > frame);
        let end = next.into_iter().chain(cue).min();
        let end = end.map_or(axis.x + axis.w, |n| axis.at(n as f64));
        // The start is a key even where it lies far to the left.
        if x > axis.x + axis.w || end < axis.x {
            continue;
        }
        let x = x.max(axis.x);
        let label = key.map_or(say("No key").into(), |k| k.told());
        let label = fit(d, &label, 10., (end - x - 14.).min(170.));
        let w = match label.is_empty() {
            true => 7.,
            false => d.measure(&label, 10.) + 12.,
        };
        let a = Action::Arrange(Part::KeyMark(i));
        let hot = heat(v, a);
        d.bezel(
            x,
            y + 1.,
            w,
            flag_h() - 3.,
            2.,
            HOT,
            mix(TINT, FAINT, hot * 0.5),
        );
        d.text(x + 6., y + 7., 10., &label, TEXT);
        d.hit(a, x, y, w, flag_h() - 1.);
    }
}
/// The key at the playhead, beside the tools for clips. Returns the width it
/// took, or none where there is no room.
pub(super) fn key_button(d: &mut Draw<'_>, v: &View<'_>, x: f32, y: f32, h: f32, room: f32) -> f32 {
    let a = Action::Command(commands::index("key.choose") as u16);
    let here = v.studio.key_here();
    let label = here.map_or(say("No key").into(), |k| k.told());
    let name = lang::twice::arm::TONALITY;
    let left = if lang::now().is_some() { (d.measure(name, 10.) + 15.).ceil() } else { 34. };
    let all = d.measure(&label, 11.) + left + 12.;
    // Of a long name the end may be missing, but no more.
    if room < all.clamp(60., 84.) {
        return 0.;
    }
    let w = all.min(170.).min(room);
    key(d, x, y, w, h, false, RED, heat(v, a));
    d.text(x + 9., y + h / 2., 10., name, MID);
    let label = fit(d, &label, 11., w - left - 10.);
    d.text(
        x + left,
        y + h / 2.,
        11.,
        &label,
        if here.is_some() { TEXT } else { DIM },
    );
    d.hit(a, x, y, w, h);
    w + 8.
}
/// The strip that marks time, with the looped part.
pub(super) fn marked(d: &mut Draw<'_>, v: &View<'_>, axis: &Axis, y: f32, h: f32) {
    let end = axis.x + axis.w;
    let strip = Action::Arrange(Part::Time);
    let hot = heat(v, strip);
    if hot > 0. {
        d.rect(axis.x, y, axis.w, h - 1., 0., mix(BASE, LIFT, 0.05));
    }
    // Pointing at the bars still seeks, and lies below this.
    d.hit(Action::Seek, axis.x, y - BARS, axis.w, h + BARS);
    d.hit(strip, axis.x, y, axis.w, h);
    d.clip(axis.x, y, axis.w, h);
    if let Some((a, b)) = v.arrange.cycle {
        let (l, r) = (axis.at(a as f64), axis.at(b as f64));
        let c = if v.looping { HOT } else { FAINT };
        d.rect(l, y, r - l, 3., 0., c);
        d.rect(l, y, 2., h - 1., 0., c);
        d.rect(r - 2., y, 2., h - 1., 0., c);
    }
    takes::punch(d, v, axis, y, h - 1.);
    if let Some((a, b)) = v.arrange.range {
        let (l, r) = (axis.at(a as f64), axis.at(b as f64));
        d.wash(
            l.max(axis.x),
            y,
            r.min(end) - l.max(axis.x),
            h - 1.,
            LIFT,
            24,
        );
        // A bar below the times shows it more clearly than a wash could.
        d.rect(l, y + h - 3., r - l, 2., 0., MID);
    }
    d.restore();
    if let Some((a, b)) = v.arrange.range {
        for (late, at) in [(false, a), (true, b)] {
            let x = d.px(axis.at(at as f64));
            if x < axis.x || x > end {
                continue;
            }
            let e = Action::Arrange(Part::Edge(late));
            let hot = heat(v, e);
            d.rect(x - 1., y, 3., h - 1., 0., mix(MID, LIFT, hot));
            let l = (x - 4.).max(axis.x);
            d.hit(e, l, y, (x + 5.).min(end) - l, h);
        }
    }
}
// ------------------------------------------------------------------- heads

/// Folders without a colour of their own.
pub(super) const NEUTRAL: u32 = NEUTRAL_HUE;
/// How far the names in a folder are moved in.
const STEP_IN: f32 = 9.;
/// The bands that show in which folders a row lies. Returns the left edge.
fn nest(d: &mut Draw<'_>, v: &View<'_>, inside: u16, depth: u8, x: f32, y: f32, h: f32) -> f32 {
    let path = v.session.folder_path(inside);
    for (n, id) in path.iter().enumerate().take(6) {
        let k = v.session.folders.iter().position(|f| f.id == *id);
        let c = mix(INK, folder_hue(v, k.unwrap_or(0)), 0.55);
        d.rect(x + n as f32 * STEP_IN, y, STEP_IN - 2., h, 0., c);
        d.rect(x + (n + 1) as f32 * STEP_IN - 2., y, 2., h, 0., INK);
    }
    x + depth.min(6) as f32 * STEP_IN
}
fn head(
    d: &mut Draw<'_>,
    v: &View<'_>,
    (r, i): (usize, usize),
    depth: u8,
    t: &Track,
    (x0, y, h): (f32, f32, f32),
) {
    let a = v.arrange;
    let main = i == v.selected && a.folder.is_none();
    let (c, on) = (hue(v, i), main || a.tracks.contains(&i));
    let x = nest(d, v, t.lane.folder, depth, x0, y, h - 1.);
    let w = HEAD - (x - x0);
    let base = if on { mix(RAISED, c, 0.14) } else { PANEL };
    let hot = heat(v, Action::Select(i));
    let lift = mix(base, LIFT, 0.05 + hot * 0.06);
    d.shade(x, y, w, h - 1., lift, base);
    d.rect(x0, y + h - 1., HEAD, 1., 0., INK);
    d.rect(x, y, if on { 6. } else { 4. }, h - 1., 0., c);
    d.hit(Action::Select(i), x0, y, HEAD, h - 1.);
    // A low row keeps its name and switches only.
    let tall = h >= 36. && !room::on();
    let (p, q) = if tall {
        let line = (h * 0.29).min(20.);
        (y + line, y + (h * 0.71).min(line + 24.))
    } else {
        (y + (h - 1.) / 2., 0.)
    };
    // Deep in folders the name needs all the room that there is.
    let owner = auto::Owner::Track(i);
    let lanes = w >= 150. && (on || strands::marked(v, owner));
    let sign = v.mixer.strips.get(r).and_then(|s| s.stem.as_ref());
    let mut room = w - if lanes { 123. } else { 103. };
    let mut edge = x + room + 22.;
    let mut p = p;
    if room::on() {
        (room, p) = fingers::head(d, v, i, (x, y, x0 + HEAD, h), lanes);
        edge = x + room + 18.;
    }
    // The inspector has the type of the selected track, so its name goes first.
    let sign = sign.filter(|_| {
        !(on && lanes) || d.measure_bold(&t.lane.name, 12.) <= room - stems::SIGN - 3.
    });
    let more = if sign.is_some() { stems::SIGN + 3. } else { 0. };
    let room = room - more;
    let off = t.lane.rest.track;
    let ink = if audible(v, t) && !off { TEXT } else { DIM };
    let name = if on { fit_bold } else { fit }(d, &t.lane.name, 12., room);
    // A row at the edge of the view has its name once all of it is in sight.
    let whole = d.whole(p, 12.);
    let long = if on {
        if whole {
            d.bold(x + 14., p, 12., &name, ink);
        }
        d.measure_bold(&name, 12.)
    } else {
        if whole {
            d.text(x + 14., p, 12., &name, ink);
        }
        d.measure(&name, 12.)
    };
    if off && whole {
        struck(d, x + 14., p, long);
    }
    let left = room - long - 10.;
    comment::beside(d, &t.lane.comment, x + 24. + long, p, left, DIM);
    comment::corner(d, &t.lane.comment, x0 + HEAD, y, MID);
    let right = x0 + HEAD;
    let kh = 18f32.min(h - 5.);
    stems::sign(d, sign, edge - more, p);
    if !room::on() {
        if lanes {
            strands::switch(d, v, owner, right - 101., p - kh / 2., 17., kh);
        }
        takes::arm(d, v, i, right - 81., p - kh / 2., 22., kh);
        latch(d, v, Action::Mute(i), right - 56., p - kh / 2., 22., kh);
        latch(d, v, Action::Solo(i), right - 31., p - kh / 2., 22., kh);
    }
    // Loudness beside the name, as a thin bar.
    let level = v.studio.law().gain(peak(v, i)) * (h - 5.);
    d.rect(right - 5., y + 2., 3., h - 5., 0., INK);
    d.rect(
        right - 5.,
        y + h - 3. - level,
        3.,
        level,
        0.,
        mix(c, LIFT, 0.2),
    );
    if !tall {
        return;
    }
    let vol = Action::Volume(i);
    let gain = level_of(v, i);
    dial(
        d,
        x + 23.,
        q,
        8.5,
        gain[0] as f32 / 2.,
        0.,
        c,
        0,
        heat(v, vol),
    );
    let lit = if heat(v, vol) > 0. { TEXT } else { MID };
    if w > 150. && d.whole(q, 11.) {
        // In folders of folders there is less room before the pan.
        let said = db(gain[0]);
        let room = right - 84. - 5. - (x + 38.);
        let said = match d.measure(&said, 11.) <= room {
            true => &said[..],
            false => said.trim_end_matches(" dB"),
        };
        d.text(x + 38., q, 11., own(said), lit);
    }
    d.hit(vol, x + 10., q - 12., if w > 150. { 74. } else { 28. }, 24.);
    let px = right - 84.;
    pan(d, v, i, px, q, 38., c);
    if d.whole(q, 10.) {
        d.right(right - 9., q, 10., pan_text(gain[1]), MID);
    }
}
fn folder(
    d: &mut Draw<'_>,
    v: &View<'_>,
    (r, k): (usize, usize),
    depth: u8,
    (x0, y, h): (f32, f32, f32),
) {
    let f = &v.session.folders[k];
    let on = v.arrange.folder == Some(f.id);
    let c = folder_hue(v, k);
    let x = nest(d, v, f.parent, depth, x0, y, h - 1.);
    let w = HEAD - (x - x0);
    let me = Action::Arrange(Part::Folder(r));
    let hot = heat(v, me);
    let base = mix(
        if on { FOLDER_ON } else { FOLDER },
        c,
        if on { 0.2 } else { 0.08 },
    );
    d.shade(x, y, w, h - 1., mix(base, LIFT, 0.06 + hot * 0.06), base);
    d.rect(x0, y + h - 1., HEAD, 1., 0., INK);
    d.rect(x, y, if on { 6. } else { 4. }, h - 1., 0., c);
    d.hit(me, x0, y, HEAD, h - 1.);
    let tall = h >= 36.;
    let p = if tall {
        y + (h * 0.29).min(20.)
    } else {
        y + (h - 1.) / 2.
    };
    let fold = Action::Arrange(Part::Fold(r));
    let p = match room::on() {
        true => fingers::folder(d, v, r, (x, y, x0 + HEAD, h)),
        false => p,
    };
    let ink = mix(MID, TEXT, heat(v, fold) * 2.);
    let (tx, ty) = (d.px(x + 16.), d.py(p));
    // Down while it is open, to the right while it is folded.
    if f.folded {
        d.poly(
            &[(tx - 3., ty - 5.), (tx + 5., ty), (tx - 3., ty + 5.)],
            ink,
        );
    } else {
        d.poly(
            &[(tx - 5., ty - 3.), (tx + 5., ty - 3.), (tx, ty + 5.)],
            ink,
        );
    }
    let owner = auto::Owner::Bus(f.bus);
    let sounds = v.session.routing.index(f.bus).is_some();
    let lanes = sounds && (on || strands::marked(v, owner));
    let sign = v.mixer.strips.get(r).and_then(|s| s.stem.as_ref());
    let more = if sign.is_some() { stems::SIGN + 3. } else { 0. };
    let less = if lanes { 110. } else { 90. } + more;
    let name = fit_bold(d, &f.name, 12., w - less);
    let bus = v.session.routing.bus(f.bus);
    let off = bus.is_some_and(|b| b.off);
    let whole = d.whole(p, 12.);
    if whole {
        d.bold(x + 26., p, 12., &name, if off { DIM } else { TEXT });
    }
    let long = d.measure_bold(&name, 12.);
    if off && whole {
        struck(d, x + 26., p, long);
    }
    if let Some(b) = bus {
        comment::beside(d, &b.comment, x + 36. + long, p, w - 10. - less - long, DIM);
        comment::corner(d, &b.comment, x0 + HEAD, y, MID);
    }
    let right = x0 + HEAD;
    let edge = right - if lanes { 76. } else { 56. };
    stems::sign(d, sign, edge - more, p);
    if lanes {
        let kh = 18f32.min(h - 5.);
        strands::switch(d, v, owner, right - 76., p - kh / 2., 17., kh);
    }
    // Strips of the mixer follow the rows, so its controls serve here too.
    let strip = v.mixer.strips.get(r).filter(|s| s.sounds());
    if let Some(s) = strip {
        let kh = 18f32.min(h - 5.);
        for (a, bx, label, lit, accent) in [
            (strips::Part::Mute(r as u16), 56., "M", s.mute, RED),
            (
                strips::Part::Solo(r as u16),
                31.,
                "S",
                v.studio.solo_lit(s.solo, s.cue),
                AMBER,
            ),
        ]
        .into_iter()
        .filter(|_| !room::on())
        {
            let a = Action::Strip(a);
            key(d, right - bx, p - kh / 2., 22., kh, lit, accent, heat(v, a));
            let ink = if lit { ON_AMBER } else { MID };
            d.center(right - bx + 11., p, 11., label, ink);
            if label == "S" && s.safe {
                safe(d, right - bx, p - kh / 2., 22., lit);
            }
            d.hit(a, right - bx, p - kh / 2., 22., kh);
        }
        let l = v.mixer.level(s.lane);
        let level = v.studio.law().gain(l.peak) * (h - 5.);
        d.rect(right - 5., y + 2., 3., h - 5., 0., INK);
        d.rect(
            right - 5.,
            y + h - 3. - level,
            3.,
            level,
            0.,
            mix(c, LIFT, 0.2),
        );
    }
    if !room::on() {
        d.hit(fold, x + 4., p - 11., 23., 22.);
    }
    if tall && !room::on() {
        let n = v.session.folder_tracks(f.id).len();
        let q = y + (h * 0.71).min((h * 0.29).min(20.) + 24.);
        let mut text = counted!(n, "{n} track", "{n} tracks");
        if let Some(s) = strip {
            text += &told!("   {db}", db = db(s.gain));
        }
        let text = fit(d, &text, 10., w - 36.);
        d.text(x + 26., q, 10., &text, MID);
    }
}
/// The line through the name of something that is deactivated.
pub(super) fn struck(d: &mut Draw<'_>, x: f32, cy: f32, w: f32) {
    let ((x, y, w, _), (_, uy)) = (d.snap(x - 2., cy, w + 4., 1.), d.unit());
    d.rect(x, y, w, uy, 0., MID);
}
