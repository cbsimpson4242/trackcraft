// SPDX-License-Identifier: GPL-3.0-or-later
//! Clip launcher matrix. Tracks run down, sixteen scenes run across.
use super::*;

const SCENES: usize = 16;
const LABEL: f32 = 176.;
const BACK: f32 = 78.;
const TOP_ROW: f32 = 30.;

/// Clip that an empty slot on track `i` would pin.
fn pinnable(v: &View<'_>, i: usize) -> bool {
    i == v.selected
        && v.session
            .tracks
            .get(i)
            .is_some_and(|t| v.clip < t.lane.clips.len())
}
fn sounding(v: &View<'_>, i: usize) -> Option<usize> {
    v.launched.get(i).copied().flatten()
}
/// Slot length in bars under the tempo and meter where the clip was made.
fn bars_long(v: &View<'_>, c: &Clip) -> String {
    let s = v.session.section(c.start);
    let n = c.len as f64 / beat(&s) / s.meter.max(1) as f64;
    let n = (n * 100.).round() / 100.;
    if n < 0.01 {
        "<0.01".into()
    } else {
        n.to_string()
    }
}
fn play_mark(d: &mut Draw<'_>, x: f32, y: f32, c: u32) {
    d.poly(&[(x - 3., y - 4.), (x + 4., y), (x - 3., y + 4.)], c);
}

pub(super) fn draw(d: &mut Draw<'_>, v: &View<'_>, w: f32, y: f32, h: f32) {
    let tracks = &v.session.tracks;
    if tracks.is_empty() {
        empty(d, w, y, h, "No clips to launch yet", START);
        return;
    }
    let first = v.first.min(tracks.len() - 1);
    let chosen = v.launch_slot.min(SCENES - 1);
    let gx = 12. + LABEL + 6.;
    let cw = (w - gx - 6. - BACK - 12.) / SCENES as f32;
    let top = y + 8.;
    let gy = top + TOP_ROW;
    let row = ((h - 16. - TOP_ROW) / ROWS as f32).min(46.);
    let shown = (tracks.len() - first).min(ROWS);

    // The chosen scene keeps one quiet column behind its key and slots.
    let wash = TOP_ROW + shown as f32 * row;
    let cx = gx + chosen as f32 * cw;
    d.rect(cx - 1., top - 3., cw + 1., wash + 3., 4., 0x2A2A2F);

    banks(d, v, chosen, top);
    for s in 0..SCENES {
        scene(d, v, s, s == chosen, gx + s as f32 * cw, top, cw - 2.);
    }
    let bx = w - 12. - BACK;
    d.center(bx + BACK / 2., top + 12., 10., "Arrangement", DIM);
    for (r, t) in tracks.iter().enumerate().skip(first).take(ROWS) {
        let ry = gy + (r - first) as f32 * row;
        label(d, v, r, t, ry, row - 3.);
        for s in 0..SCENES {
            let x = gx + s as f32 * cw;
            slot(d, v, (r, s), t, x, ry, cw - 2., row - 3.);
        }
        back(d, v, r, bx, ry, row - 3.);
    }
}
/// Chosen scene with a key on either side to step through all sixteen.
fn banks(d: &mut Draw<'_>, v: &View<'_>, chosen: usize, y: f32) {
    let text = format!("Scene {} of {SCENES}", chosen + 1);
    d.bold(14., y + 12., 12., &text, TEXT);
    for (step, glyph, x) in [
        (-1, Action::Previous, 12. + LABEL - 54.),
        (1, Action::Next, 12. + LABEL - 26.),
    ] {
        let a = Action::Bank(step);
        key(d, x, y, 26., 24., false, RED, heat(v, a));
        icon(d, glyph, x + 13., y + 12., TEXT);
        d.hit(a, x, y, 26., 24.);
    }
}
fn scene(d: &mut Draw<'_>, v: &View<'_>, s: usize, chosen: bool, x: f32, y: f32, w: f32) {
    let a = Action::Scene(s);
    let tracks = &v.session.tracks;
    let filled = tracks.iter().any(|t| t.lane.slot(s).is_some());
    let live = v.launched.iter().take(tracks.len()).any(|n| *n == Some(s));
    let hot = if filled { heat(v, a) } else { 0. };
    key(d, x, y, w, 24., live, RED, hot);
    let ink = match (live, filled, chosen) {
        (true, ..) => 0x1A0806,
        (_, true, _) => TEXT,
        (.., true) => DIM,
        _ => FAINT,
    };
    let number = (s + 1).to_string();
    let half = d.measure(&number, 11.) / 2.;
    // An empty scene keeps its number but offers nothing to launch.
    let shift = if filled { 6. } else { 0. };
    d.center(x + w / 2. + shift, y + 12.5, 11., &number, ink);
    if filled {
        play_mark(d, x + w / 2. + shift - half - 9., y + 12.5, ink);
        d.hit(a, x, y, w, 24.);
    }
}
fn label(d: &mut Draw<'_>, v: &View<'_>, i: usize, t: &Track, y: f32, h: f32) {
    let (a, c, on) = (Action::Select(i), color(i), i == v.selected);
    let base = if on { mix(RAISED, c, 0.16) } else { PANEL };
    let face = mix(base, 0xFFFFFF, heat(v, a) * 0.1);
    d.bezel(12., y, LABEL, h, 3., if on { c } else { RULE }, face);
    d.rect(13., y + 1., if on { 6. } else { 4. }, h - 2., 0., c);
    let ink = if audible(v, t) { TEXT } else { DIM };
    let cy = y + h / 2.;
    let mut room = LABEL - 26.;
    if let Some(s) = sounding(v, i) {
        // Names the sounding scene, so colour is never the only signal.
        let n = (s + 1).to_string();
        let end = 12. + LABEL - 9.;
        d.right(end, cy, 11., &n, HOT);
        play_mark(d, end - d.measure(&n, 11.) - 8., cy, HOT);
        room -= 34.;
    }
    if on {
        let name = fit_bold(d, &t.lane.name, 11., room);
        d.bold(26., cy, 11., &name, ink);
    } else {
        let name = fit(d, &t.lane.name, 11., room);
        d.text(26., cy, 11., &name, ink);
    }
    d.hit(a, 12., y, LABEL, h);
}
#[allow(clippy::too_many_arguments)]
fn slot(
    d: &mut Draw<'_>,
    v: &View<'_>,
    (i, s): (usize, usize),
    t: &Track,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
) {
    let a = Action::Matrix(i, s);
    let hot = heat(v, a);
    let (sx, sy, sw, sh) = d.snap(x, y, w, h);
    let (ux, uy) = d.unit();
    let cursor = i == v.selected && s == v.launch_slot.min(SCENES - 1);
    let border = |c: u32| if cursor { TEXT } else { c };
    let edge = if cursor { 2. } else { 1. };
    let (bx, by) = (ux * edge, uy * edge);
    let cy = y + h / 2.;
    d.hit(a, x, y, w, h);
    let mut frame = |rim: u32, face: u32| {
        d.rect(sx, sy, sw, sh, 3., border(rim));
        d.rect(sx + bx, sy + by, sw - 2. * bx, sh - 2. * by, 2., face);
    };
    let Some(c) = t.lane.slot(s) else {
        let pin = pinnable(v, i);
        let lift = if pin { hot * 0.3 } else { hot * 0.1 };
        frame(RULE, mix(WELL, FAINT, lift));
        if pin {
            let ink = if hot > 0. { TEXT } else { FAINT };
            let (px, py) = (d.px(x + w / 2.), d.py(cy));
            d.rect(px - 4., py, 8. + ux, uy, 0., ink);
            d.rect(px, py - 4., ux, 8. + uy, 0., ink);
        }
        return;
    };
    let live = sounding(v, i) == Some(s);
    let hue = if audible(v, t) && !c.silent {
        color(i)
    } else {
        mix(color(i), 0x4A4A4F, 0.72)
    };
    let face = if live {
        mix(hue, 0xFFFFFF, hot * 0.2)
    } else {
        mix(WELL, hue, 0.24 + hot * 0.16)
    };
    frame(mix(INK, hue, if live { 1. } else { 0.6 }), face);
    let ink = if live { ink_on(face) } else { TEXT };
    play_mark(d, x + 10., cy, ink);

    // Whole slot at a glance, under its length where the row has room.
    let (l, r) = (x + 19., x + w - 5.);
    let tall = h >= 27.;
    let (wy, wh) = if tall {
        (y + 15., h - 19.)
    } else {
        (y + 4., h - 8.)
    };
    let axis = Axis {
        x: l,
        w: (r - l).max(1.),
        start: c.start as f64,
        span: c.len.max(1) as f64,
    };
    let wave = mix(face, if live { ink } else { hue }, 0.7);
    waveform(d, &axis, t, c, (l, r), wy, wh, wave, true);
    if tall {
        let n = bars_long(v, c);
        let unit = if n == "1" { "bar" } else { "bars" };
        let text = [format!("{n} {unit}"), n]
            .into_iter()
            .find(|s| d.measure(s, 9.) <= r - l);
        if let Some(text) = text {
            d.text(l, y + 9.5, 9., &text, ink);
        }
    }
}
/// Hands a launched track back to the arrangement.
fn back(d: &mut Draw<'_>, v: &View<'_>, i: usize, x: f32, y: f32, h: f32) {
    let cy = y + h / 2.;
    if sounding(v, i).is_none() {
        d.center(x + BACK / 2., cy, 10., "Following", DIM);
        return;
    }
    let a = Action::Return(i);
    key(d, x, y, BACK, h - 1., false, RED, heat(v, a));
    icon(d, Action::Previous, x + 13., cy, HOT);
    d.text(x + 25., cy, 11., "Return", TEXT);
    d.hit(a, x, y, BACK, h);
}
/// Status line text for one slot: what a click does right now.
pub(super) fn describe(v: &View<'_>, i: usize, s: usize) -> String {
    let Some(t) = v.session.tracks.get(i) else {
        return String::new();
    };
    let does = if t.lane.slot(s).is_some() {
        "click to launch, right-click to clear"
    } else if pinnable(v, i) {
        "click to pin the selected clip"
    } else {
        "empty, select a clip on this track to pin it"
    };
    format!("Scene {}, {}: {does}", s + 1, t.lane.name)
}
