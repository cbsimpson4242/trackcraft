// SPDX-License-Identifier: GPL-3.0-or-later
//! Drawing of the note tools: their page beside the piano roll, the lane of
//! release velocities, hits on drum pads, ghosts of other tracks, and what a
//! tool is about to do. The model lives in `studio/roll/tools.rs`.
use super::*;
use crate::{
    session::key::Key as ProjectKey,
    studio::roll::{
        tools::{
            desk::{item_of, rows, Look, PAGES, QUANTIZE},
            level_of, Act, Ghost, Tool as Pick,
        },
        Area, Frame, Key, Part, Roll,
    },
};

pub(super) const WIDTH: f32 = 262.;
const LINE: f32 = 17.;

/// Name of a note as the key has it where it is heard.
pub(super) fn named(roll: &Roll, n: &Note) -> String {
    roll.row_name(n.key, n.tick)
}
/// Stretches of time with one key, in pixels up to `end`. One without a key if
/// the project has none, or does not show it.
pub(super) fn spans(roll: &Roll, f: &Frame, end: f32) -> Vec<(f32, f32, Option<ProjectKey>)> {
    let left = f.area.x;
    let all = &roll.tools.keys;
    if !roll.tools.shade || roll.drumming() || all.iter().all(|k| k.1.is_none()) {
        return vec![(left, end, None)];
    }
    let place = |i: usize| all.get(i).map_or(end, |k| f.x(k.0 as f64).clamp(left, end));
    let span = |(i, k): (usize, &(u32, Option<ProjectKey>))| {
        let from = if i == 0 { left } else { place(i) };
        (from, place(i + 1), k.1)
    };
    let spans = all.iter().enumerate().map(span);
    spans.filter(|s| s.1 > s.0).collect()
}
/// The face of a row, by whether its key belongs.
pub(super) fn face(key: ProjectKey, row: i32) -> u32 {
    if key.is_root(row) {
        mix(mix(PANEL, RAISED, 0.7), HOT, 0.2)
    } else if key.has(row) {
        mix(PANEL, RAISED, 0.85)
    } else {
        mix(INK, WELL, 0.8)
    }
}
/// Lines where the key changes, with their names if there is room.
pub(super) fn changes(d: &mut Draw<'_>, roll: &Roll, f: &Frame) {
    let a = f.area;
    for (x, ..) in spans(roll, f, a.x + a.w).into_iter().skip(1) {
        d.rect(x, a.y, 1., a.h, 0., mix(WELL, HOT, 0.6));
    }
}
/// Their names, which go over the notes: a high one would hide them.
pub(super) fn key_names(d: &mut Draw<'_>, roll: &Roll, f: &Frame) {
    let a = f.area;
    let mut spans = spans(roll, f, a.x + a.w).into_iter().skip(1).peekable();
    while let Some((x, _, key)) = spans.next() {
        let next = spans.peek().map_or(a.x + a.w, |n| n.0);
        let label = key.map_or(say("No key").into(), |k| k.told());
        let label = fit(d, &label, 9., next - x - 10.);
        if !label.is_empty() {
            let w = d.measure(&label, 9.) + 8.;
            d.rect(x + 1., a.y, w, 12., 0., mix(WELL, HOT, 0.3));
            d.text(x + 5., a.y + 6., 9., &label, TEXT);
        }
    }
}
/// Notes of other tracks, faint enough to lie behind.
pub(super) fn ghosts(d: &mut Draw<'_>, v: &View<'_>, f: &Frame, all: &[Ghost]) {
    let a = f.area;
    let (ux, uy) = d.unit();
    d.clip(a.x, a.y, a.w, a.h);
    for g in all {
        let (l, r) = (d.px(f.x(g.tick)), d.px(f.x(g.tick + g.len)));
        if r < a.x || l > a.x + a.w || !f.rows.has(g.key) {
            continue;
        }
        let (t, b) = (d.py(f.y(g.key.into())), d.py(f.y(g.key.into()) + f.row));
        let c = hue(v, g.track);
        let (w, h) = ((r - l - ux).max(2. * ux), (b - t - uy).max(uy));
        d.wash(l, t, w, h, c, 46);
        d.wash(l, t, w, uy, c, 90);
        d.wash(l, t, ux, h, c, 90);
    }
    d.restore();
}
/// A hit on a drum: when matters, and not how long.
pub(super) fn hit(d: &mut Draw<'_>, f: &Frame, n: &Note, c: u32, on: bool, hot: bool) {
    let r = f.radius();
    let x = d.px(f.x(n.tick as f64));
    let y = d.py(f.y(n.key.into()) + f.row / 2.);
    let around = |r: f32| [(x, y - r), (x + r, y), (x, y + r), (x - r, y)];
    let face = mix(
        mix(WELL, c, 0.38),
        mix(c, TEXT, 0.22),
        n.velocity as f32 / 127.,
    );
    let face = if hot { mix(face, TEXT, 0.2) } else { face };
    let rim = if on { TEXT } else { mix(face, TEXT, 0.4) };
    d.poly(&around(r), rim);
    if on {
        d.poly(&around(r - 2.), INK);
    }
    let inner = r - if on { 3. } else { 1.2 };
    let inside = if n.ops.mute {
        mix(WELL, face, 0.14)
    } else {
        face
    };
    d.poly(&around(inner.max(1.)), inside);
}
/// What the running drag does to a note: it goes, or is joined.
pub(super) fn touched(d: &mut Draw<'_>, roll: &Roll, f: &Frame, i: usize, n: &Note) {
    let Some(tool) = roll.touched(i) else { return };
    let (x, w) = f.bar(n);
    let y = f.y(n.key.into());
    if tool == Pick::Eraser {
        d.wash(x, y, w, f.row, INK, 170);
        let m = y + f.row / 2.;
        d.line(x, m, x + w, m, 1.5, HOT);
    } else {
        d.wash(x, y, w, f.row, TEXT, 90);
    }
}
/// Over the notes: the knife, a chord on its way, where quantizing would take
/// the notes, and the step that is written next.
pub(super) fn plans(d: &mut Draw<'_>, roll: &Roll, f: &Frame, c: u32) {
    let a = f.area;
    let (ux, uy) = d.unit();
    d.clip(a.x, a.y, a.w, a.h);
    let steps = &roll.tools.steps;
    if steps.on {
        let at = roll.step_at() as f64;
        let (l, r) = (f.x(at), f.x(at + roll.step_length() as f64));
        d.wash(l, a.y, r - l, a.h, HOT, 24);
        d.rect(d.px(l), a.y, 2. * ux, a.h, 0., HOT);
        for (key, _) in &steps.chord {
            let y = f.y((*key).into());
            d.wash(l, y, r - l, f.row, HOT, 120);
        }
    }
    let frame = |d: &mut Draw<'_>, n: &Note, ink: u32| {
        let (x, w) = f.bar(n);
        let (l, r) = (d.px(x), d.px(x + w));
        let (t, b) = (
            d.py(f.y(n.key.into())),
            d.py(f.y(n.key.into()) + f.row) - uy,
        );
        for (x, y, w, h) in [
            (l, t, r - l, uy),
            (l, b - uy, r - l, uy),
            (l, t, ux, b - t),
            (r - ux, t, ux, b - t),
        ] {
            d.rect(x, y, w, h, 0., ink);
        }
    };
    for n in roll.preview() {
        if n.tick as f64 <= f.start + f.span && (n.tick + n.len) as f64 >= f.start {
            frame(d, &n, HOT);
        }
    }
    for n in roll.stamps() {
        let (x, w) = f.bar(n);
        let y = f.y(n.key.into());
        d.rect(x, y, w, f.row, 0., mix(WELL, c, 0.8));
        frame(d, n, TEXT);
    }
    if let Some(([p, q], cuts)) = roll.blade() {
        let place = |(tick, row): (f64, f32)| (f.x(tick), a.y + (f.top as f32 - row) * f.row);
        let (p, q) = (place(p), place(q));
        d.line(p.0, p.1, q.0, q.1, 1.5, TEXT);
        for (i, tick) in cuts {
            let y = f.y(roll.notes()[i].key.into());
            d.rect(d.px(f.x(tick as f64)) - ux, y, 3. * ux, f.row, 0., HOT);
        }
    }
    d.restore();
}

/// How fast the keys of the notes come up, as bars like those of velocity.
pub(super) fn releases(d: &mut Draw<'_>, roll: &Roll, f: &Frame, a: Area, c: u32) {
    let (ux, uy) = d.unit();
    d.text(14., a.y + 8., 10., "Release", MID);
    if let Some(n) = roll.focus().filter(|_| roll.lifting()) {
        d.text(14., a.y + 22., 11., level_of(&n, true).to_string(), TEXT);
    }
    d.clip(a.x, a.y, a.w, a.h);
    d.rect(a.x, a.y, a.w, a.h, 0., INK);
    let end = f.x(roll.ticks() as f64).min(a.x + a.w);
    d.rect(a.x, a.y, end - a.x, a.h, 0., mix(BASE, PANEL, 0.8));
    let middle = a.y + a.h - crate::studio::roll::level(&a, 64);
    d.rect(a.x, middle, end - a.x, 1., 0., RULE);
    let base = d.py(a.y + a.h);
    // Selected notes go on top.
    for on in [false, true] {
        for i in (0..roll.notes().len()).filter(|i| roll.picked(*i) == on) {
            let n = roll.shown(i);
            let x = d.px(f.x(n.tick as f64));
            if x < a.x - 8. || x > a.x + a.w {
                continue;
            }
            let said = n.expression.lift.is_some();
            let v = level_of(&n, true);
            let top = d.py(base - crate::studio::roll::level(&a, v));
            let ink = match (on, said) {
                (true, _) => TEXT,
                (_, true) => mix(mix(WELL, c, 0.45), c, v as f32 / 127.),
                _ => FAINT,
            };
            if said {
                d.rect(x, top, 2. * ux, base - top, 0., ink);
                d.rect(x, top, 6. * ux, 3. * uy, 0., ink);
            } else {
                // Nobody said, so it is only a mark at the usual speed.
                d.rect(x, top, 6. * ux, uy, 0., ink);
            }
        }
    }
    if let Some((p, q)) = roll.line().filter(|_| roll.lifting()) {
        let at = |(tick, v): (f64, i32)| {
            let v = v.clamp(1, 127) as u8;
            (f.x(tick), base - crate::studio::roll::level(&a, v))
        };
        let (p, q) = (at(p), at(q));
        d.line(p.0, p.1, q.0, q.1, 1.5, HOT);
    }
    d.restore();
}
/// The mute of a row of drums, at the left of its name.
pub(super) fn row_mute(d: &mut Draw<'_>, v: &View<'_>, f: &Frame, key: u8, right: f32) {
    if f.row < 11. || !d.whole(f.y(key.into()) + f.row / 2., 8.) {
        return;
    }
    let part = Part::RowMute(key);
    let action = Action::Roll(part);
    let (y, w) = (f.y(key.into()), 11.);
    let on = v.roll.row_muted(key);
    let face = match on {
        true => RED,
        false => mix(RAISED, TEXT, heat(v, action) * 0.4),
    };
    let x = right - w;
    d.rect(x, y + 1., w - 1., f.row - 3., 0., face);
    d.center(
        x + w / 2.,
        y + f.row / 2.,
        8.,
        "M",
        if on { INK } else { MID },
    );
    d.hit(action, x, y, w, f.row);
}

/// The page of note tools, in place of what is said about the notes.
pub(super) fn page(d: &mut Draw<'_>, v: &View<'_>, (x, y, w, h): (f32, f32, f32, f32)) {
    let roll = v.roll;
    let t = &roll.tools;
    let focus = t.focus && !v.studio.away_from_panel();
    d.hit(Action::Roll(Part::Panel), x, y, w, h);
    let rim = if focus { HOT } else { EDGE };
    d.bezel(x, y + 2., w, h - 6., 3., rim, PANEL);
    // Pages, as wide as their names.
    let close = 18.;
    let names: Vec<f32> = PAGES.iter().map(|p| d.measure(p, 10.)).collect();
    let spare = (w - 8. - close - names.iter().sum::<f32>()) / PAGES.len() as f32;
    let mut at = x + 4.;
    for (i, name) in PAGES.iter().enumerate() {
        let wide = names[i] + spare;
        let action = Action::Roll(Part::Tools(i as u8));
        let on = i == t.page;
        let hot = heat(v, action);
        if on || hot > 0. {
            let back = mix(PANEL, ROW_ON, if on { 1. } else { hot });
            d.rect(at, y + 5., wide - 1., 17., 2., back);
        }
        if on {
            d.rect(at, y + 20., wide - 1., 2., 0., HOT);
        }
        d.center(
            at + wide / 2.,
            y + 13.5,
            10.,
            name,
            if on { TEXT } else { MID },
        );
        d.hit(action, at, y + 4., wide, 19.);
        at += wide;
    }
    let leave = Action::Roll(Part::Do(Key::Desk(Act::Close, 1)));
    let hot = heat(v, leave);
    super::rows::cross(d, x + w - 12., y + 13.5, mix(MID, TEXT, hot));
    d.hit(leave, x + w - close - 2., y + 4., close, 19.);
    d.rect(x + 4., y + 23., w - 8., 1., 0., RULE);

    // The foot says what the marked row does, and what is chosen or sounds.
    let foot = if h >= 230. { 50. } else { 16. };
    let top = y + 26.;
    let room = ((h - 32. - foot) / LINE).floor().max(1.) as usize;
    let first = roll.desk_top(room);
    let count = rows(t.page).count();
    for (n, item) in rows(t.page).enumerate().skip(first).take(room) {
        let ry = top + (n - first) as f32 * LINE;
        let action = Action::Roll(Part::Do(Key::Desk(item.act, item.way)));
        let (hot, marked) = (heat(v, action), n == t.row);
        let why = roll.desk_refusal(item.act, item.way);
        if marked {
            let back = if focus { mix(PANEL, HOT, 0.28) } else { RAISED };
            d.rect(x + 3., ry, w - 6., LINE - 1., 2., back);
        } else if hot > 0. {
            d.rect(x + 3., ry, w - 6., LINE - 1., 2., mix(PANEL, ROW_ON, hot));
        }
        let cy = ry + LINE / 2. - 0.5;
        let keys = key_of(v, action);
        let value = roll.desk_value(item.act);
        let value = if item.look == Look::Do {
            String::new()
        } else {
            value
        };
        let on = item.look == Look::Switch && value == say("On");
        // Long keys go on into the empty place of the value.
        let left = d.measure(item.label, 11.) + 25.;
        let most = if value.is_empty() { (w - 9. - left).max(48.) } else { 48. };
        let keys = fit(d, &keys, 9., most);
        d.right(x + w - 9., cy, 9., &keys, if marked { MID } else { DIM });
        let edge = x + w - 10. - d.measure(&keys, 9.).max(48.);
        let value = fit(d, &value, 10., 92.);
        d.right(edge, cy, 10., &value, if on { HOT } else { TEXT });
        let wide = edge - x - 16. - d.measure(&value, 10.);
        let label = fit(d, item.label, 11., wide);
        let ink = if why.is_some() { FAINT } else { TEXT };
        d.text(x + 9., cy, 11., &label, ink);
        d.hit(action, x + 3., ry, w - 6., LINE);
    }
    if count > room {
        let all = room as f32 * LINE;
        let (from, high) = (first as f32 / count as f32, room as f32 / count as f32);
        d.rect(x + w - 5., top + from * all, 2., high * all, 0., MID);
    }
    let fy = y + h - 6. - foot;
    d.rect(x + 4., fy, w - 8., 1., 0., RULE);
    let key = t.here.map_or(say("No key").into(), |k| k.told());
    let sound = roll.chord_name(v.playing).unwrap_or_default();
    let sound = fit(d, &sound, 10., w / 2.);
    d.right(x + w - 9., fy + 9., 10., &sound, HOT);
    let key = fit(d, &key, 10., w - 26. - d.measure(&sound, 10.));
    d.text(x + 9., fy + 9., 10., &key, MID);
    let Some(item) = roll.desk_row().filter(|_| foot > 40.) else {
        return;
    };
    let why = roll.desk_refusal(item.act, item.way);
    let words = why.unwrap_or(item.about);
    let mut lines = vec![String::new()];
    for word in words.split(' ') {
        let last = lines.last_mut().unwrap();
        let longer = told!("{last} {word}", last, word);
        if d.measure(own(longer.trim()), 9.) <= w - 18. {
            *last = longer.trim().into();
        } else {
            lines.push(word.into());
        }
    }
    for (i, line) in lines.iter().take(3).enumerate() {
        d.text(
            x + 9.,
            fy + 21. + i as f32 * 11.,
            9.,
            line,
            if why.is_some() { HOT } else { DIM },
        );
    }
}
/// The way to the page from the controls beside the notes, which say if
/// something there is on.
pub(super) fn state(roll: &Roll) -> Option<&'static str> {
    let t = &roll.tools;
    Some(match t.tool {
        _ if t.steps.on => "Step input",
        Pick::Time => "Time",
        Pick::Knife => "Knife",
        Pick::Glue => "Glue",
        Pick::Eraser => "Eraser",
        Pick::Stretch => "Stretch",
        Pick::Stamp => "Chord stamp",
        Pick::Pitch => "Pitch pen",
        Pick::Vibrato => "Vibrato pen",
        Pick::Audition => "Audition",
        Pick::Spray => "Spray",
        Pick::Plain if t.brush => "Brush",
        Pick::Plain if t.in_key => "In key",
        Pick::Plain => return None,
    })
}
/// What a pen does among the notes.
pub(super) fn hand(roll: &Roll) -> &'static str {
    match roll.tools.tool {
        Pick::Vibrato => "Drag along a note for a vibrato, or with Alt for a straight line",
        _ => "Click a chosen note to add a point, drag points, right-click removes, Alt+drag to a later note glides",
    }
}
/// Status line text for what belongs to the tools.
pub(super) fn describe(roll: &Roll, act: Act, way: i8) -> String {
    match act {
        Act::Open => say("Knife, chords, quantize, key, step input and more").into(),
        Act::Close => say("Close the note tools").into(),
        act => {
            let Some(item) = item_of(act, way) else {
                return say("Use this control").into();
            };
            let more = match item.look {
                Look::Value => ", right-click lowers it",
                _ if item.page == QUANTIZE && roll.first().is_none() => "",
                _ => "",
            };
            told!("{about}{more}", about = item.about, more)
        }
    }
}
