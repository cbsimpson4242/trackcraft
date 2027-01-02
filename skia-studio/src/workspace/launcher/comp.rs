// SPDX-License-Identifier: GPL-3.0-or-later
//! The takes of the chosen slot, in lanes below the grid. They look and work
//! like those below a track in the arrangement, see `workspace/takes.rs`, but
//! show the whole clip on a line of its own, counted from its first bar.
use super::*;
use crate::session::takes::Takes;
use crate::studio::{
    launch::comp::{shown, TITLE},
    takes::LANE,
};
use takes::Stage;

fn action(p: crate::studio::takes::Part) -> Action {
    Action::Grid(Part::Comp(p))
}
fn chosen<'a>(v: &View<'a>) -> Option<(&'a Track, &'a Clip, &'a Takes)> {
    let t = v.session.tracks.get(v.selected).filter(|_| !v.live.head)?;
    let c = t.lane.slot(v.live.slot)?;
    Some((t, c, c.comp().ok()?))
}
/// Room that the lanes take away from the grid, if they are open.
pub fn room(v: &View<'_>, h: f32) -> f32 {
    if !v.live.comp {
        return 0.;
    }
    let count = chosen(v).map_or(1, |c| c.2.takes.len());
    crate::studio::launch::comp::room(h, count) + 6.
}
pub fn draw(d: &mut Draw<'_>, v: &View<'_>, (x, y, w, h): (f32, f32, f32, f32)) {
    let live = v.live;
    let head = Layout::LABEL - 6.;
    let y = d.py(y);
    d.rect(x, y, w, h, 3., WELL);
    let mid = y + TITLE / 2.;
    let Some((track, c, t)) = chosen(v) else {
        let text = match live.head {
            true => "Choose a slot to see its takes",
            false => "This slot has no takes. Record into it more than once",
        };
        let text = fit(d, text, 11., w - 20.);
        d.text(x + 10., mid + 2., 11., &text, DIM);
        return;
    };
    let (i, j) = (v.selected, live.slot);
    let own = &c.cue().name;
    let name = match own.is_empty() {
        true => told!("{name} {number}", name = track.lane.name, number = j + 1),
        false => own.clone(),
    };
    let title = fit_bold(d, &told!("Takes of {name}", name), 11., head - 16.);
    d.bold(x + 10., mid, 11., &title, TEXT);
    let axis = Axis {
        x: x + head + 6.,
        w: w - head - 10.,
        start: 0.,
        span: c.len.max(1) as f64,
    };
    let (ux, _) = d.unit();
    // Bars of the clip, as far apart as their numbers need.
    let s = v.session.section(c.start);
    let bar = s.bpm_at(c.start).beat() * s.measure();
    let bars = (c.len as f64 / bar).ceil().max(1.) as usize;
    let near = (axis.px(bar) / 34.).max(1e-3);
    let each = [1, 2, 4, 8, 16, 32, 64, 128, 256].into_iter();
    let each = each.into_iter().find(|n| near * *n as f32 >= 1.).unwrap_or(512);
    for n in (0..bars).step_by(each) {
        let bx = d.px(axis.at(n as f64 * bar));
        d.rect(bx, y + 4., ux, h - 4., 0., mix(WELL, FAINT, 0.45));
        d.text(bx + 4., mid, 9., (n + 1).to_string(), DIM);
    }
    let stage = Stage {
        lanes: &live.lanes,
        action,
        at: (i, j),
        zero: t.at as i64 - c.offset as i64,
        ends: (0, c.len),
        focus: live.lanes.focus,
    };
    let top = y + TITLE;
    let count = shown(h - TITLE, t.takes.len());
    put(d, Part::Lanes, axis.x, top, axis.w, count as f32 * LANE);
    let one = (stage, t);
    for n in 0..count {
        let (k, y) = (live.lanes.top + n, top + n as f32 * LANE);
        let Some(take) = t.takes.get(k) else { break };
        let on = k == live.lanes.take;
        takes::name(
            d,
            v,
            Some(&one),
            k,
            hue_of(v, c.cue().color, i),
            (on && live.lanes.focus, true),
            (x, y, head),
        );
        d.rect(axis.x, y, axis.w, LANE - 1., 0., mix(WELL, INK, 0.45));
        d.clip(axis.x, y, axis.w, LANE);
        takes::lane(d, v, &axis, &one.0, k, (track, c, t, take), y);
        d.restore();
    }
    let zero = one.0.zero;
    let at = |f: u64| axis.at((zero + f as i64) as f64);
    let tall = count as f32 * LANE - 1.;
    d.clip(axis.x, top, axis.w, tall);
    for r in &t.comp[1..] {
        d.rect(d.px(at(r.from)), top, ux, tall, 0., mix(MID, TEXT, 0.4));
    }
    if let Some((_, _, to)) = live.lanes.seam().filter(|s| s.0 == (i, j)) {
        d.rect(d.px(at(to)) - ux, top, 3. * ux, tall, 0., HOT);
    }
    // Where the slot plays.
    if let Some(pos) = live.within(i, j) {
        d.rect(d.px(axis.at(pos as f64)), top, ux, tall, 0., HOT);
    }
    d.restore();
}
