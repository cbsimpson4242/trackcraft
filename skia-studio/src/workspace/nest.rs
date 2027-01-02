// SPDX-License-Identifier: GPL-3.0-or-later
//! The list of every device of a track beside the row of devices, the page of
//! an instrument container, and the small mixer and pad that containers of all
//! kinds share. What they show comes from `studio/nest`.
use super::{instrument::frame, *};
use crate::studio::nest::{
    page::{Knob, Strip},
    panel::{Button, Side},
    tree::{Item, Row},
    Part,
};

type Area = (f32, f32, f32, f32);
const LINE: f32 = 19.;
const STEP: f32 = 11.;
const TITLE: f32 = 26.;
const FOOT: f32 = 26.;

fn act(part: Part) -> Action {
    Action::Nest(part)
}
/// How much of the Devices tab the list takes.
pub(super) fn width(w: f32) -> f32 {
    (w * 0.24).clamp(230., 330.).round()
}

/// The list. It is always there, so that it can be used with the pointer too.
pub(super) fn panel(d: &mut Draw<'_>, v: &View<'_>, w: f32, y: f32, h: f32) {
    let s = v.studio;
    let list = s.nested();
    let focus = list.focus && !v.arrange.focus && !v.inspector.focus;
    let rows = s.tree();
    let accent = hue(v, v.selected);
    d.shade(0., y, w, h, STRIP_TOP, STRIP_LOW);
    d.rect(w, y, 1., h, 0., INK);
    d.hit(act(Part::List), 0., y, w, h);
    if focus {
        // Which panel has the keys shows in a line at its top.
        d.rect(0., y, w, 2., 0., HOT);
    }
    d.bold(12., y + 14., 11., "Devices", TEXT);
    let count = match rows.len() {
        0 => say("None yet").into(),
        1 => say("1 row").into(),
        n => told!("{n} rows", n),
    };
    d.right(w - 12., y + 14., 10., &count, DIM);
    let (top, room) = (y + TITLE, h - TITLE - FOOT - 2.);
    let fits = ((room / LINE).floor() as usize).max(1);
    list.fits.set(fits);
    let last = rows.len().saturating_sub(fits);
    let first = list.scroll.min(last);
    let (at, picked) = (s.tree_at(&rows), s.tree_picked(&rows));
    d.clip(0., top, w, room);
    for (n, (i, r)) in rows.iter().enumerate().skip(first).take(fits).enumerate() {
        let area = (6., top + n as f32 * LINE, w - 12., LINE);
        let state = (i == at, picked.contains(&i), focus);
        line(d, v, i, r, area, state, accent);
    }
    if let Some((i, side)) = s.tree_drop().filter(|t| t.0 >= first && t.0 < first + fits) {
        let ry = top + (i - first) as f32 * LINE;
        let x = 12. + rows[i].depth as f32 * STEP;
        match side {
            Side::Inside => {
                let c = HOT;
                for (x, y, w, h) in [
                    (6., ry, w - 12., 1.5),
                    (6., ry + LINE - 1.5, w - 12., 1.5),
                    (6., ry, 1.5, LINE),
                    (w - 7.5, ry, 1.5, LINE),
                ] {
                    d.rect(x, y, w, h, 0., c);
                }
            }
            _ => {
                let ry = if side == Side::Before { ry } else { ry + LINE };
                d.circle(x, ry, 3., HOT);
                d.rect(x, ry - 1., w - x - 8., 2., 0., HOT);
            }
        }
    }
    d.restore();
    if rows.is_empty() {
        d.text(12., top + 12., 11., "Add puts the first device here.", MID);
    }
    if rows.len() > fits {
        let all = rows.len() as f32;
        d.rect(w - 4., top, 3., room, 1., WELL);
        let (from, part) = (first as f32 / all, fits as f32 / all);
        d.rect(w - 4., top + from * room, 3., part * room, 1., FAINT);
    }
    // Keys at the bottom, as wide as their words.
    let by = y + h - FOOT;
    let gap = 4.;
    let bw = (w - 16. - gap * 4.) / 5.;
    for (n, b) in Button::ALL.into_iter().enumerate() {
        let a = act(Part::Do(b));
        let x = 8. + n as f32 * (bw + gap);
        key(d, x, by, bw, 20., false, RED, heat(v, a));
        let name = fit(d, b.name(), 10., bw - 6.);
        d.center(x + bw / 2., by + 10., 10., &name, TEXT);
        d.hit(a, x, by - 2., bw, 24.);
    }
}
/// One device: an arrow where it holds something, its switch, and its name.
fn line(
    d: &mut Draw<'_>,
    v: &View<'_>,
    i: usize,
    r: &Row,
    (x, y, w, h): Area,
    (at, picked, focus): (bool, bool, bool),
    accent: u32,
) {
    let a = act(Part::Row(i));
    let ground = match (at || picked, focus) {
        (true, true) => mix(PANEL, accent, 0.34),
        (true, false) => mix(PANEL, accent, 0.2),
        _ => mix(PANEL, LIFT, heat(v, a) * 0.1),
    };
    if at || picked || heat(v, a) > 0. {
        d.rect(x, y + 0.5, w, h - 1., 3., ground);
    }
    if at {
        d.rect(x, y + 2.5, 2.5, h - 5., 1., accent);
    }
    d.hit(a, x, y, w, h);
    // Lines down from every container around it.
    let mid = d.py(y + h / 2.);
    for k in 0..r.depth.min(24) {
        let lx = d.px(x + 12. + k as f32 * STEP);
        d.rect(lx, y, 1., h, 0., RULE);
    }
    // Deep down the names still need some room.
    let from = x + 8. + (r.depth as f32 * STEP).min(w * 0.5);
    if let Some(folded) = r.folded {
        let a = act(Part::Fold(i));
        let ink = mix(MID, TEXT, heat(v, a) * 2.);
        let (cx, cy) = (from + 4., mid);
        let arrow = match folded {
            true => [(cx - 3., cy - 5.), (cx + 4.5, cy), (cx - 3., cy + 5.)],
            false => [(cx - 5., cy - 3.), (cx + 5., cy - 3.), (cx, cy + 4.5)],
        };
        d.poly(&arrow, ink);
        d.hit(a, from - 4., y, 16., h);
    }
    let sx = from + 18.;
    if r.power {
        lamp(d, sx, mid, r.on && !r.off && !r.rests);
        d.hit(act(Part::Power(i)), sx - 7., y, 14., h);
    } else {
        d.circle(sx, mid, 2., if r.on && !r.off { MID } else { FAINT });
    }
    let (tx, end) = (sx + 10., x + w - 8.);
    let live = r.on && !r.off && !r.rests;
    let ink = if live { TEXT } else { DIM };
    let container = matches!(r.item, Item::Rig | Item::Cell(_)) || r.folded.is_some();
    let wide = |d: &Draw<'_>, s: &str, size: f32| match container {
        true => d.measure_bold(own(s), size),
        false => d.measure(own(s), size),
    };
    let name = trim(&r.name, 11., end - tx, |s, size| wide(d, s, size));
    match container {
        true => d.bold(tx, mid, 11., &name, ink),
        false => d.text(tx, mid, 11., &name, ink),
    }
    let long = wide(d, &name, 11.).min(end - tx);
    let used = tx + long + 10.;
    if r.off {
        rows::struck(d, tx, mid, long);
    }
    let note = if r.off { say("Deactivated") } else { &r.note };
    if !note.is_empty() && end - used > 28. {
        let note = fit(d, own(note), 9., end - used);
        d.right(end, mid, 9., &note, DIM);
    }
}

/// What plays a pad of the drum machine, beside the strips of the pad mixer.
pub(super) fn pad(d: &mut Draw<'_>, v: &View<'_>, pad: usize, area: Area, accent: u32) {
    let rows = v.studio.pad_rows(pad);
    let chained = v.studio.pad_cell(pad).is_some();
    let note = if chained { "Chain" } else { "Own sound" };
    let (x, y, w, h) = frame(d, area, &told!("Pad {pad}", pad = pad + 1), note);
    let room = h - 26.;
    let fits = ((room / LINE).floor() as usize).max(1);
    let hidden = rows.len().saturating_sub(fits);
    for (n, (i, r)) in rows.iter().take(fits - usize::from(hidden > 0)).enumerate() {
        let area = (x, y + n as f32 * LINE, w, LINE);
        line(d, v, *i, r, area, (false, false, false), accent);
    }
    if hidden > 0 {
        let text = told!("and {hidden} more on the Devices tab", hidden = hidden + 1);
        d.text(x + 8., y + room - LINE / 2., 9., &text, DIM);
    }
    if rows.is_empty() {
        let text = match chained {
            true => "Folded on the Devices tab",
            false => "A chain lets any instrument play it",
        };
        let text = fit(d, text, 10., w - 12.);
        d.text(x + 6., y + 12., 10., &text, MID);
    }
    let a = act(Part::PadAdd);
    let by = y + h - 21.;
    key(d, x + 4., by, w - 8., 19., false, RED, heat(v, a));
    d.center(x + w / 2., by + 9.5, 10., "Add device", TEXT);
    d.hit(a, x + 4., by - 2., w - 8., 23.);
}

/// The page of an instrument container: cards of controls, and beside them the
/// mixer of its layers, or the pad above it.
pub(super) fn container(d: &mut Draw<'_>, v: &View<'_>, w: f32, y: f32, h: f32) {
    let accent = hue(v, v.selected);
    let strips = v.studio.strips();
    let pad = v.studio.corners().is_some();
    let share = match strips.len() {
        0..=4 => 0.3,
        5..=8 => 0.38,
        _ => 0.46,
    };
    let side = ((w - 24.) * share).round();
    let left = w - side - 10.;
    cards(d, v, left, y, h);
    let (x, y, h) = (left - 2., y + 8., h - 16.);
    if !pad {
        return mixer(d, v, (x, y, side, h), accent);
    }
    // Side by side, as both need the height.
    let half = ((side - 6.) * 0.42).min(h + 20.);
    corners(d, v, (x, y, half, h), accent);
    mixer(d, v, (x + half + 6., y, side - half - 6., h), accent);
}

/// Four corners and the point between them.
pub(super) fn corners(d: &mut Draw<'_>, v: &View<'_>, area: Area, accent: u32) {
    let Some([across, up]) = v.studio.corners() else {
        return;
    };
    let (px, py) = (v.studio.nest_value(&across), v.studio.nest_value(&up));
    let note = told!("{px:.0} / {py:.0}", px = px * 100., py = py * 100.);
    let (x, y, w, h) = frame(d, area, "Pad", &note);
    for i in 0..=4 {
        let t = i as f32 / 4.;
        d.rect(d.px(x + w * t), y, 1., h, 0., LINE_LOW);
        d.rect(x, d.py(y + h * t), w, 1., 0., LINE_LOW);
    }
    let (cx, cy) = (x + w * px, y + h * (1. - py));
    d.rect(d.px(cx), y, 1., h, 0., mix(WELL, accent, 0.7));
    d.rect(x, d.py(cy), w, 1., 0., mix(WELL, accent, 0.7));
    let names = v.studio.strips();
    for (i, s) in names.iter().take(4).enumerate() {
        let ty = if i < 2 { y + h - 9. } else { y + 9. };
        let ink = if s.on && !s.off { TEXT } else { DIM };
        let most = w / 2. - 8.;
        let whole = d.measure(&s.name, 9.) <= most;
        let parts = match s.name.split_once(' ').filter(|_| !whole) {
            Some((a, b)) if i < 2 => vec![(a, ty - 11.), (b, ty)],
            Some((a, b)) => vec![(a, ty), (b, ty + 11.)],
            None => vec![(&*s.name, ty)],
        };
        for (name, ty) in parts {
            let (name, size) = snug(d, own(name), 10., most);
            match i % 2 {
                0 => d.text(x + 4., ty, size, &name, ink),
                _ => d.right(x + w - 4., ty, size, &name, ink),
            }
        }
    }
    let hot = heat(v, act(Part::Pad));
    d.circle(cx, cy, 6.5, WELL);
    d.circle(cx, cy, 5., mix(accent, HOT, hot));
    d.hit(act(Part::Pad), x, y, w, h);
}

/// Level, pan, mute and solo of every layer beside each other.
pub(super) fn mixer(d: &mut Draw<'_>, v: &View<'_>, area: Area, accent: u32) {
    let (x, y, w, h) = area;
    screen(d, x, y, w, h);
    let all = v.studio.strips();
    if all.is_empty() {
        let (cx, cy) = (x + w / 2., y + h / 2.);
        // Notes have no way past a container of note effects.
        let text = match v.tab {
            Tab::Tools(MIDI) => "No layers yet, so no note is heard",
            _ => "No layers yet",
        };
        d.center(cx, cy - 8., 12., text, MID);
        return d.center(cx, cy + 9., 10., "Alt+Shift+Insert adds one", DIM);
    }
    // As many as fit, around the chosen one.
    let least = 44.;
    let room = w - 12.;
    let fits = ((room / least) as usize).clamp(1, all.len());
    let at = all.iter().position(|s| s.chosen).unwrap_or(0);
    let first = (at + 1).saturating_sub(fits).min(all.len() - fits);
    let sw = (room / fits as f32).min(74.);
    d.clip(x + 1., y + 1., w - 2., h - 2.);
    for (n, (i, s)) in all.iter().enumerate().skip(first).take(fits).enumerate() {
        let area = (x + 6. + n as f32 * sw, y + 6., sw - 4., h - 12.);
        strip(d, v, i, s, area, accent);
    }
    d.restore();
    if all.len() > fits {
        let text = told!("{first} to {first2} of {all}", first = first + 1, first2 = first + fits, all = all.len());
        d.right(x + w - 8., y + h + 7., 9., &text, DIM);
    }
}
fn strip(d: &mut Draw<'_>, v: &View<'_>, i: usize, s: &Strip, (x, y, w, h): Area, c: u32) {
    let part = |k: Knob| act(Part::Strip(i, k));
    let rim = if s.chosen { TEXT } else { EDGE };
    d.bezel(x, y, w, h, 3., rim, PANEL);
    let a = part(Knob::Name);
    let ink = if s.on && !s.off { TEXT } else { DIM };
    let ink = mix(ink, HOT, heat(v, a));
    // A narrow strip has the two halves of a name below each other.
    let whole = d.measure(&s.name, 9.) <= w - 6.;
    let lines = match s.name.split_once(' ').filter(|_| !whole) {
        // Signs above and below letters need some more between them.
        Some((a, b)) if !s.name.is_ascii() => vec![(a, 8., 4.5), (b, 8., 14.)],
        Some((a, b)) => vec![(a, 8., 5.5), (b, 8., 13.5)],
        None => vec![(&*s.name, 9., 9.)],
    };
    for (name, size, down) in lines {
        let name = fit(d, own(name), size, w - 6.);
        d.center(x + w / 2., y + down, size, &name, ink);
        if s.off {
            let long = d.measure(&name, size);
            rows::struck(d, x + (w - long) / 2., y + down, long);
        }
    }
    d.hit(a, x, y, w, 17.);
    let value = |p: &crate::audio::automation::Param| v.studio.nest_value(p);
    // Pan above, level below, then both buttons.
    let middle = x + w / 2.;
    if let Some(p) = &s.pan {
        let bar = w - 10.;
        let (dot, by) = (middle + (value(p) - 0.5) * bar, y + 23.);
        d.rect(x + 5., by, bar, 3., 1., EDGE);
        d.rect(dot.min(middle), by, (dot - middle).abs(), 3., 0., c);
        let a = part(Knob::Pan);
        d.circle(dot, by + 1.5, 3.5, mix(TEXT, HOT, heat(v, a)));
        d.hit(a, x + 1., by - 6., w - 2., 15.);
    }
    if let Some(p) = &s.level {
        let (ly, lh) = (y + 36., (h - 76.).max(8.));
        let lx = d.px(middle);
        let ky = ly + lh * (1. - value(p));
        d.rect(lx - 1.5, ly, 3., lh, 1., EDGE);
        d.rect(lx - 1.5, ky, 3., ly + lh - ky, 1., mix(WELL, c, 0.8));
        let a = part(Knob::Level);
        let wide = (w - 8.).min(24.);
        let face = mix(TEXT, HOT, heat(v, a));
        d.rect(lx - wide / 2., ky - 3.5, wide, 7., 2., face);
        d.hit(a, x + 1., ly - 4., w - 2., lh + 8.);
        let text = v.studio.nest_shown(p);
        let text = fit(d, &text, 9., w - 4.);
        d.center(middle, y + h - 31., 9., &text, MID);
    }
    let bw = (w - 9.) / 2.;
    let muted = s.mute.as_ref().is_some_and(|p| value(p) >= 0.5);
    for (n, (k, lit, letter)) in [(Knob::Mute, muted, "M"), (Knob::Solo, s.soloed, "S")]
        .into_iter()
        .enumerate()
    {
        let (a, bx) = (part(k), x + 3. + n as f32 * (bw + 3.));
        let accent = if k == Knob::Mute { RED } else { c };
        key(d, bx, y + h - 22., bw, 17., lit, accent, heat(v, a));
        let ink = if lit { ink_on(accent) } else { TEXT };
        d.center(bx + bw / 2., y + h - 13., 10., letter, ink);
        d.hit(a, bx, y + h - 23., bw, 19.);
    }
}
