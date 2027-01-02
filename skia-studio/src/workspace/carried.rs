// SPDX-License-Identifier: GPL-3.0-or-later
//! Drawing of the curves that notes and events carry for settings of their
//! track: in the expression area of the piano roll and over the events of a
//! clip, with the page of their values beside both, and the list of settings.
//! The model is in `studio/carried.rs`. Its `Canvas` says where things are, here
//! and for the hand.
use super::*;
use crate::{
    audio::automation as auto,
    session::carried::Trace,
    studio::{
        carried::{
            amount_name, figure_name, full, length_name, shape_name, time_name, Canvas, Dial, Holder,
            Key, Part, Shown,
        },
        roll::{Area, Frame, Roll},
    },
};

/// Height of a setting in the list, and the least width of a column.
const LINE: f32 = 20.;
const COLUMN: f32 = 250.;
/// Most curves that are drawn beside the one that is edited.
const MOST: usize = 200;

/// Key list, shown over the notes or events. Keys come from the registry.
const KEYS: [roll::Line; 28] = [
    (&["curves.choose"], "Curve for a setting"),
    (&["curves.learn"], "For a moved control"),
    (&["curves.next", "curves.previous"], "Next setting with a curve"),
    (&["curves.next-point", "curves.previous-point"], "Next point"),
    (&["curves.extend-next", "curves.extend-previous"], "Choose one more"),
    (&["curves.all"], "Choose all points"),
    (&["curves.add"], "Add a point"),
    (&["curves.delete"], "Remove points"),
    (&["curves.up", "curves.down"], "Raise or lower points"),
    (&["curves.up-fine", "curves.down-fine"], "By a small step"),
    (&["curves.later", "curves.earlier"], "Move points by the grid"),
    (&["curves.later-fine", "curves.earlier-fine"], "Move by a small step"),
    (&["curves.shape", "curves.shape-previous"], "Shape behind points"),
    (&["curves.bend-up", "curves.bend-down"], "Bend"),
    (&["curves.figure", "curves.figure-previous"], "Ready-made curves"),
    (&["curves.more", "curves.less"], "How far it moves"),
    (&["curves.more-fine", "curves.less-fine"], "By 1%"),
    (&["curves.longer", "curves.shorter"], "Length of the curve"),
    (&["curves.longer-fine", "curves.shorter-fine"], "By a small step"),
    (&["curves.clock"], "Beats or seconds"),
    (&["curves.loop"], "Loop, or hold the end"),
    (&["curves.repeats"], "Over repeats"),
    (&["curves.same"], "Same on all"),
    (&["curves.copy", "curves.paste"], "Copy, paste"),
    (&["curves.remove", "curves.clear"], "Remove it, all"),
    (&["curves.leave"], "Cancel, leave"),
    (&[], "Drag with Ctrl draws, Shift marks, Alt bends"),
    (&[], "Here these come before the keys of the song"),
];

/// The button that shows the curves.
pub(super) const OPEN: Part = Part::Do(Key::Open);

fn act(part: Part) -> Action {
    Action::Carried(part)
}
fn run(k: Key) -> Action {
    act(Part::Do(k))
}

/// The list of keys, if it is open. It takes the place of everything.
pub(super) fn help(d: &mut Draw<'_>, v: &View<'_>, w: f32, y: f32, h: f32) -> bool {
    let on = v.studio.carried_shown() && v.studio.carried_desk().help;
    if on {
        let close = (run(Key::Help), ["curves.help", "curves.leave"]);
        roll::key_list(d, v, "Keys for event curves", &KEYS, close, (0., w, y, h));
    }
    on
}

// ------------------------------------------------------------------- curves

/// The part of the piano roll where the curves of the selected notes are.
pub(super) fn lane(d: &mut Draw<'_>, v: &View<'_>, roll: &Roll, f: &Frame, a: Area, c: u32) {
    let shown = v.studio.carried();
    let g = Canvas {
        area: a,
        start: f.start,
        span: f.span,
    };
    let ux = d.unit().0;
    let (name, ends) = match &shown.trace {
        Some(t) => {
            let info = v.studio.carried_name(&t.to, &t.label).1;
            let name = info.map_or(t.label.clone(), |i| i.name);
            (name, v.studio.carried_ends(t))
        }
        None => (say("Setting").into(), None),
    };
    let room = a.x - 18.;
    let text = fit(d, &name, 10., room);
    d.text(14., a.y + 8., 10., &text, TEXT);
    if let Some([low, high]) = ends.filter(|_| a.h >= 56.) {
        for (text, y) in [(high, a.y + 22.), (low, a.y + a.h - 6.)] {
            let text = fit(d, &text, 9., room);
            d.right(a.x - 4., y, 9., &text, MID);
        }
    }
    d.clip(a.x, a.y, a.w, a.h);
    d.rect(a.x, a.y, a.w, a.h, 0., VOID);
    let end = f.x(roll.ticks() as f64).min(a.x + a.w);
    d.rect(a.x, a.y, end - a.x, a.h, 0., LANE);
    roll::each_line(roll, f, |tick, x| {
        if roll.meters.is_beat(tick) {
            d.rect(x, a.y, 1., a.h, 0., mix(roll::line_ink(roll, tick), WELL, 0.35));
        }
    });
    for h in &shown.all {
        let (l, r) = (d.px(g.x(h.from)), d.px(g.x(h.to)));
        d.rect(l, a.y, r - l, a.h, 0., mix(LANE, c, 0.14));
        d.rect(l, a.y, ux, a.h, 0., mix(LANE, c, 0.5));
        d.rect(r - ux, a.y, ux, a.h, 0., mix(LANE, c, 0.3));
    }
    roll::playhead(d, roll, f, a, v.playing);
    curves(d, v, &g, &shown);
    d.restore();
    d.hit(act(Part::Area), a.x, a.y, a.w, a.h);
    focus(d, v, a);
}
/// The curves of the chosen events, over them.
pub(super) fn over(d: &mut Draw<'_>, v: &View<'_>, a: Area) {
    let shown = v.studio.carried();
    let Some(g) = v.studio.carried_canvas() else { return };
    // The place that the last frame had it at may be another one.
    let g = Canvas { area: a, ..g };
    for h in &shown.all {
        let (l, r) = (g.x(h.from).max(a.x), g.x(h.to).min(a.x + a.w));
        if r > l {
            d.wash(l, a.y, r - l, a.h, WELL, 90);
            d.hit(act(Part::Area), l, a.y, r - l, a.h);
        }
    }
    curves(d, v, &g, &shown);
}
/// The curves have the keys.
pub(super) fn focus(d: &mut Draw<'_>, v: &View<'_>, a: Area) {
    if v.studio.carried_desk().focus {
        let (ux, uy) = d.unit();
        d.rect(a.x, a.y, a.w, uy, 0., HOT);
        d.rect(a.x, a.y + a.h - uy, a.w, uy, 0., HOT);
        d.rect(a.x, a.y, ux, a.h, 0., HOT);
        d.rect(a.x + a.w - ux, a.y, ux, a.h, 0., HOT);
    }
}
fn curves(d: &mut Draw<'_>, v: &View<'_>, g: &Canvas, s: &Shown) {
    let a = g.area;
    let uy = d.unit().1;
    let desk = v.studio.carried_desk();
    d.rect(a.x, d.py(g.y(0.5)), a.w, uy, 0., LINE_BEAT_ROLL);
    if s.trace.is_none() {
        let text = match s.all.is_empty() {
            true => "Select notes or events to see and draw what they move",
            false => "No event curves yet. Add one for a setting of the track",
        };
        let text = fit(d, text, 11., a.w - 20.);
        let w = d.measure(&text, 11.) + 12.;
        let (x, y) = (a.x + a.w / 2., a.y + a.h / 2.);
        d.rect(x - w / 2., y - 9., w, 18., 2., LANE);
        d.center(x, y, 11., &text, MID);
        return;
    }
    let seen = |h: &Holder| g.x(h.to) >= a.x && g.x(h.from) <= a.x + a.w;
    let others = (0..s.all.len()).filter(|k| !s.same.contains(k) && seen(&s.all[*k]));
    for k in others.take(MOST) {
        if let Some(t) = s.of(k) {
            trace(d, g, &s.all[k], t, mix(LANE, CARRIED, 0.45), 1.);
        }
    }
    let Some(t) = &s.trace else { return };
    // The one that leads comes last, over the others.
    let own: Vec<_> = s.same.iter().filter(|k| seen(&s.all[**k])).take(MOST).collect();
    for (n, k) in own.iter().enumerate().rev() {
        let h = &s.all[**k];
        trace(d, g, h, t, CARRIED, 1.5);
        end(d, g, h, t);
        points(d, g, h, t, &desk.chosen, n == 0);
    }
    if let Some([p, q]) = desk.frame() {
        let (l, r) = (d.px(p.0.min(q.0)), d.px(p.0.max(q.0)));
        let (t, b) = (d.py(p.1.min(q.1)), d.py(p.1.max(q.1)));
        let ux = d.unit().0;
        for (x, y, w, h) in [
            (l, t, r - l, uy),
            (l, b - uy, r - l, uy),
            (l, t, ux, b - t),
            (r - ux, t, ux, b - t),
        ] {
            d.rect(x, y, w, h, 0., TEXT);
        }
    }
}
/// One curve as the engine reads it, over the note or event that carries it.
/// What it holds or plays again behind its end is thinner.
fn trace(d: &mut Draw<'_>, g: &Canvas, h: &Holder, t: &Trace, ink: u32, wide: f32) {
    let a = g.area;
    let (l, r) = (g.x(h.from).max(a.x - 2.), g.x(h.to).min(a.x + a.w + 2.));
    if r <= l {
        return;
    }
    let value = |time: f64, before: bool| {
        let len = t.len as f64;
        let time = match t.loops {
            // The last value of a round belongs to its end.
            true if before && time > 0. && time % len < 1e-6 => len,
            true => time % len,
            false => time.min(len),
        };
        auto::value_at(&t.points, time).unwrap_or(0.5)
    };
    // The curve is looked at every other pixel and at its points. A step of the
    // value goes straight up or down.
    let step: f32 = 2. / d.sx.max(1.);
    let count = ((r - l) / step).ceil().max(1.) as usize;
    let time = |x: f32| h.time(t, g.at(x)).max(0.);
    let over = g.x(h.place(t, t.len as f64));
    let mut line: Vec<(f32, f32)> = Vec::with_capacity(count + 8);
    let mut last = value(time(l), false);
    line.push((l, g.y(last)));
    let mut parts = vec![];
    let mut all: Vec<f32> = (1..count).map(|i| l + i as f32 * step).collect();
    all.extend(t.points.iter().map(|p| g.x(h.place(t, p.at as f64))));
    all.retain(|x| *x > l && *x < r);
    all.push(r);
    all.sort_by(f32::total_cmp);
    let mut from = l;
    for x in all {
        let v = value(time(x), x >= r);
        // Half of the way has half of a slope, and all or nothing of a step.
        let mut part = (from, x, last, v);
        for _ in 0..5 {
            let mid = (part.0 + part.1) / 2.;
            let m = value(time(mid), false);
            part = match (m - part.2).abs() > (part.3 - m).abs() {
                true => (part.0, mid, part.2, m),
                false => (mid, part.1, m, part.3),
            };
        }
        if (part.3 - part.2).abs() > (v - last).abs() * 0.4 && v != last {
            line.push((part.1, line[line.len() - 1].1));
            line.push((part.1, g.y(part.3)));
        }
        line.push((x, g.y(v)));
        (last, from) = (v, x);
        if x >= over && parts.is_empty() {
            parts = std::mem::replace(&mut line, vec![(x, g.y(v))]);
        }
    }
    let (first, rest) = match parts.is_empty() {
        true => (line, vec![]),
        false => (parts, line),
    };
    let (first, wide) = d.level(first, wide);
    d.path(&first, wide, ink);
    if rest.len() > 1 {
        let (rest, thin) = d.level(rest, 1.);
        d.path(&rest, thin, mix(LANE, ink, 0.6));
    }
}
/// Where a curve ends, with a flag to hold it by.
fn end(d: &mut Draw<'_>, g: &Canvas, h: &Holder, t: &Trace) {
    let a = g.area;
    let at = h.place(t, t.len as f64);
    if at < h.from || at > h.to + 1. {
        return;
    }
    let ux = d.unit().0;
    let x = d.px(g.x(at)) - ux;
    d.wash(x, a.y, ux, a.h, CARRIED, 150);
    let y = a.y + a.h;
    d.poly(&[(x - 6., y - 1.), (x + ux, y - 1.), (x + ux, y - 8.)], CARRIED);
}
/// The first chosen point has its values beside it, if this is to `tell` them.
fn points(d: &mut Draw<'_>, g: &Canvas, h: &Holder, t: &Trace, chosen: &[u64], mut tell: bool) {
    let a = g.area;
    let (ux, uy) = d.unit();
    let room = (g.x(h.to) - g.x(h.from)) / t.points.len() as f32;
    for p in &t.points {
        let at = h.place(t, p.at as f64);
        let on = chosen.contains(&p.at);
        if at < h.from - 1e-6 || at > h.to + 1e-6 || room < 5. && !on {
            continue;
        }
        let (x, y) = (d.px(g.x(at)), d.py(g.y(p.value)));
        if x < a.x - 8. || x > a.x + a.w + 8. {
            continue;
        }
        let size = if on { 4. } else { 3. };
        let (w, h) = (2. * size * ux, 2. * size * uy);
        d.rect(x - w / 2., y - h / 2., w, h, 0., if on { HOT } else { TEXT });
        d.rect(x - w / 2. + ux, y - h / 2. + uy, w - 2. * ux, h - 2. * uy, 0., INK);
        if !on {
            continue;
        }
        d.rect(x - ux, y - uy, 2. * ux, 2. * uy, 0., HOT);
        if std::mem::take(&mut tell) {
            let label = told!("{amount_name}  {time_name}", amount_name = amount_name((p.value * 2. - 1.) * t.amount), time_name = time_name(t, p.at));
            let w = d.measure(&label, 10.) + 10.;
            let x = match x + 9. + w < a.x + a.w {
                true => x + 9.,
                false => x - 9. - w,
            };
            let y = match y - 20. > a.y {
                true => y - 20.,
                false => (y + 6.).min(a.y + a.h - 17.),
            };
            d.bezel(x, y, w, 16., 3., FAINT, WELL);
            d.text(x + 5., y + 8., 10., &label, TEXT);
        }
    }
}
/// A small wave in the corner of what carries curves. `x` and `y` are its lower
/// right end.
pub(super) fn sign(d: &mut Draw<'_>, x: f32, y: f32) {
    let (x, y) = (d.px(x - 11.), d.py(y - 8.));
    d.rect(x, y, 11., 8., 0., INK);
    d.path(
        &[(x + 1.5, y + 5.5), (x + 4., y + 2.), (x + 7., y + 6.), (x + 9.5, y + 2.5)],
        1.2,
        CARRIED,
    );
}

// --------------------------------------------------------------------- page

/// One control of the page: what it is, its name and value, whether it is on.
pub(crate) type Cell = (Part, &'static str, String, bool);

/// Everything that can be done to the curves of what is chosen.
pub(crate) fn cells(v: &View<'_>, s: &Shown) -> [Cell; 18] {
    let desk = v.studio.carried_desk();
    let t = s.trace.as_ref();
    let dash = || "-".to_string();
    let of = |f: &dyn Fn(&Trace) -> String| t.map_or_else(dash, f);
    let point = t.and_then(|t| t.points.iter().find(|p| desk.chosen.contains(&p.at)));
    let shape = point.or(t.and_then(|t| t.points.first())).map(|p| p.shape);
    let steady = s.lead().or(s.all.iter().find(|h| !h.carry.is_empty()));
    let steady = steady.is_some_and(|h| h.carry.steady());
    let any = s.all.iter().any(|h| !h.carry.is_empty());
    let key = |k: Key, name: &'static str, on: bool| (Part::Do(k), name, String::new(), on);
    let same = match s.all.len() {
        n if n > 1 && t.is_some() => told!("{same} of {n}", same = s.same.len(), n),
        _ => String::new(),
    };
    let copied = match desk.copies() {
        0 => String::new(),
        n => n.to_string(),
    };
    [
        key(Key::Choose, "Add", desk.finder.is_some()),
        key(Key::Learn, "Move a control", desk.learning()),
        key(Key::Drop, "Remove", false),
        (Part::Knob(Dial::Amount), "Amount", of(&|t| amount_name(t.amount)), false),
        (Part::Knob(Dial::Length), "Length", of(&length_name), false),
        (Part::Do(Key::Clock), "Time", of(&|t| lang::say(if t.seconds { "Seconds" } else { "Beats" }).into()), t.is_some_and(|t| t.seconds)),
        (Part::Do(Key::Loop), "At its end", of(&|t| lang::say(if t.loops { "Loops" } else { "Holds" }).into()), t.is_some_and(|t| t.loops)),
        (Part::Do(Key::Steady), "Repeats", if !any { dash() } else if steady { say("Go on").into() } else { say("Restart").into() }, steady),
        (Part::Do(Key::Figure(1)), "Curve", of(&|t| say(figure_name(t)).into()), false),
        (Part::Do(Key::Shape(1)), "Shape", shape.map_or_else(dash, |s| say(shape_name(s)).into()), false),
        (Part::Knob(Dial::Bend), "Bend", point.map_or_else(dash, |p| told!("{shape:+.0}%", shape = p.shape.amount() * 100. + 0.)), false),
        (Part::Knob(Dial::Value), "Point", point.zip(t).map_or_else(dash, |(p, t)| amount_name((p.value * 2. - 1.) * t.amount)), false),
        key(Key::Add, "Add point", false),
        (Part::Do(Key::Same), "Same on all", same, false),
        key(Key::Copy, "Copy", false),
        (Part::Do(Key::Paste), "Paste", copied, false),
        key(Key::Clear, "Remove all", false),
        key(Key::Help, "Keys", false),
    ]
}

/// The curves of what is chosen, and everything that can be done to them.
pub(super) fn page(d: &mut Draw<'_>, v: &View<'_>, (x, y, w, h): (f32, f32, f32, f32)) {
    let s = v.studio.carried();
    let desk = v.studio.carried_desk();
    let columns = if w >= 330. { 3 } else { 2 };
    let t = s.trace.as_ref();
    let cw = (w - 4. * (columns - 1) as f32) / columns as f32;
    let mut cells = cells(v, &s);
    for (part, name, value, _) in &mut cells {
        // What only does something shows its keys, if there is room.
        use Key::{Add, Choose, Clear, Copy, Drop, Help, Learn};
        if let Part::Do(k @ (Choose | Learn | Drop | Add | Copy | Clear | Help)) = *part {
            let chord = key_of(v, run(k));
            if d.measure(name, 11.) + d.measure(&chord, 10.) + 18. <= cw {
                *value = chord;
            }
        }
    }
    let chips = s.list.len().div_ceil(2).max(1);
    let count = chips + cells.len().div_ceil(columns);
    let gap = 4.;
    let row = ((h - 10.) / count as f32).min(crate::touch::room::or(28., 37.));
    let mut cy = y + 5.;
    if s.list.is_empty() {
        let text = match s.all.len() {
            0 => "Select notes or events first",
            _ => "No event curves yet",
        };
        let text = fit(d, text, 11., w - 8.);
        d.text(x + 7., cy + (row - 3.) / 2., 11., &text, MID);
    }
    let half = (w - gap) / 2.;
    for (n, to) in s.list.iter().enumerate() {
        let on = t.is_some_and(|t| t.to == *to);
        let part = Part::Trace(n as u8);
        let label = s.all.iter().find_map(|h| h.carry.trace(to)).map_or("", |t| &t.label);
        let (name, info) = v.studio.carried_name(to, label);
        let (cx, cy) = (x + (n % 2) as f32 * (half + gap), cy + (n / 2) as f32 * row);
        key(d, cx, cy, half, row - 3., on, LIT, heat(v, act(part)));
        let mid = cy + (row - 3.) / 2.;
        // The name of the setting comes first if there is little room.
        let short = info.as_ref().map_or(name.clone(), |i| i.name.clone());
        let name = if d.measure(&name, 10.) <= half - 20. { name } else { short };
        let name = fit(d, &name, 10., half - 20.);
        d.circle(cx + 8., mid, 3., if on { CARRIED } else { FAINT });
        let ink = match (info.is_some(), on) {
            (false, _) => DIM,
            (_, true) => TEXT,
            _ => MID,
        };
        d.text(cx + 15., mid, 10., &name, ink);
        d.hit(act(part), cx, cy, half, row - 3.);
    }
    cy += chips as f32 * row;
    let dim = t.is_none();
    for (n, (part, label, value, on)) in cells.into_iter().enumerate() {
        let cx = x + (n % columns) as f32 * (cw + gap);
        let (cy, ch) = (cy + (n / columns) as f32 * row, row - 3.);
        let hot = heat(v, act(part));
        match part {
            Part::Knob(_) => {
                let rim = if hot > 0. { FAINT } else { EDGE };
                d.bezel(cx, cy, cw, ch, 3., rim, mix(WELL, RAISED, hot));
            }
            _ => key(d, cx, cy, cw, ch, on, LIT, hot),
        }
        let mid = cy + ch / 2.;
        let value = fit(d, &value, 10., cw * 0.55);
        let label = fit(d, label, 11., cw - 18. - d.measure(&value, 10.));
        let idle = match part {
            Part::Do(Key::Choose | Key::Learn) => s.all.is_empty() || full(&s),
            Part::Do(Key::Paste) => desk.copies() == 0,
            Part::Do(Key::Help) => false,
            _ => dim,
        };
        d.text(cx + 7., mid, 11., &label, if idle { DIM } else { TEXT });
        d.right(cx + cw - 7., mid, 10., &value, if on { HOT } else { MID });
        d.hit(act(part), cx, cy, cw, ch);
    }
}

// --------------------------------------------------------------------- list

/// Every setting that can have a curve, over the notes or events. `w` is where
/// the page beside them begins, and a little more.
pub(super) fn chooser(d: &mut Draw<'_>, v: &View<'_>, w: f32, y: f32, h: f32) {
    let Some(f) = &v.studio.carried_desk().finder else { return };
    let list = v.studio.carried_found();
    let w = w - 24.;
    let (x, y, h) = (d.px(12.), d.py(y + 4.), h - 8.);
    d.rect(x - 1., y - 1., w + 2., h + 2., 7., INK);
    d.bezel(x, y, w, h, 6., FRAME, PANEL);
    d.hit(act(Part::List), x, y, w, h);
    let field = 220f32.min(w * 0.4);
    d.bezel(x + 8., y + 7., field, 22., 3., HOT, WELL);
    let typed = fit(d, &f.filter, 12., field - 24.);
    let cy = y + 18.;
    match typed.is_empty() {
        true => d.text(x + 24., cy, 11., "Type to filter", DIM),
        false => d.text(x + 16., cy, 12., &typed, TEXT),
    }
    let caret = x + 17. + d.measure(&typed, 12.);
    d.rect(d.px(caret), y + 11., 1., 14., 0., HOT);
    let columns = (w / COLUMN).floor().max(1.) as usize;
    let top = y + 34.;
    let rows = ((h - 40.) / LINE).floor().max(2.) as usize;
    let (count, page) = (list.len(), rows * columns);
    let at = f.at.min(count.saturating_sub(1));
    let first = at / page * page;
    let mut right = x + w - 8.;
    if count > page {
        for (n, icon_) in [(1, Action::Next), (-1, Action::Previous)] {
            let a = act(Part::Turn(n * page as i16));
            right -= 26.;
            key(d, right, y + 7., 26., 22., false, RED, heat(v, a));
            icon(d, icon_, right + 13., cy, TEXT);
            d.hit(a, right, y + 7., 26., 22.);
            right -= 4.;
        }
        let text = format!("{}/{}", at / page + 1, count.div_ceil(page));
        d.right(right - 4., cy, 10., &text, DIM);
        right -= 14. + d.measure(&text, 10.);
    }
    let voices = list.iter().any(|i| i.alone);
    let text = match voices {
        true => told!("{what}   •   A dot: every note moves it on its own", what = arrange::count(count, "setting")),
        false => arrange::count(count, "setting"),
    };
    let text = fit(d, &text, 11., right - x - field - 26.);
    d.text(x + field + 18., cy, 11., &text, MID);
    let cw = (w - 6.) / columns as f32;
    let mut group = "";
    for (n, item) in list.iter().enumerate().skip(first).take(page) {
        let n = n - first;
        let (ix, iy) = (x + 8. + (n / rows) as f32 * cw, top + (n % rows) as f32 * LINE);
        let (iw, k) = (cw - 10., first + n);
        let (on, a) = (k == at, act(Part::Pick(k as u16)));
        match on {
            true => d.bezel(ix, iy, iw, LINE - 1., 3., HOT, LIT),
            false if heat(v, a) > 0. => d.rect(ix, iy, iw, LINE - 1., 3., RAISED),
            _ => {}
        }
        let cy = iy + (LINE - 1.) / 2.;
        let wide = iw * 0.38;
        if item.group != group || n % rows == 0 {
            let name = fit(d, &item.group, 11., wide - 18.);
            d.text(ix + 8., cy, 11., &name, if on { TEXT } else { DIM });
        }
        let value = fit(d, &item.value, 10., iw * 0.25);
        let used = d.measure(&value, 10.);
        d.right(ix + iw - 8., cy, 10., &value, if on { TEXT } else { DIM });
        let name = fit(d, &item.name, 11., iw - wide - used - 20.);
        d.text(ix + wide, cy, 11., &name, if item.used { HOT } else { TEXT });
        if item.alone {
            d.circle(ix + wide - 7., cy, 2.5, CARRIED);
        }
        d.hit(a, ix, iy, iw, LINE);
        group = &item.group;
    }
    if count == 0 {
        let cy = top + rows as f32 * LINE / 2.;
        d.center(x + w / 2., cy - 9., 13., "Nothing has this name here", TEXT);
        let short = "Backspace makes the filter shorter. Escape closes the list.";
        // Somebody may look for what no curve can reach.
        let ahead = crate::studio::stretch::looked_for(&f.filter);
        let body = if ahead { crate::studio::stretch::AHEAD } else { short };
        let body = fit(d, body, 11., w - 20.);
        d.center(x + w / 2., cy + 11., 11., &body, MID);
    }
}

/// Status line text for the part under the pointer.
pub(super) fn describe(v: &View<'_>, part: Part) -> String {
    let text = match part {
        Part::Area => {
            "Click adds a point, drag moves it, right-click removes it. Ctrl draws, Shift marks, Alt bends"
        }
        Part::Trace(n) => {
            let s = v.studio.carried();
            let to = s.list.get(usize::from(n));
            let name = to.map(|to| {
                let label = s.all.iter().find_map(|h| h.carry.trace(to)).map_or("", |t| &t.label);
                v.studio.carried_name(to, label).0
            });
            return told!("Show the curve for {name}", name = name.unwrap_or_default());
        }
        Part::Knob(k) => match k {
            Dial::Amount => "How far the curve moves its setting, as a share of the range: drag up or down",
            Dial::Length => "Where the curve holds its last value or starts over: drag up or down",
            Dial::Value => "Where the chosen points move the setting to: drag up or down",
            Dial::Bend => "Bend of the way behind the chosen points: drag up or down",
        },
        Part::Pick(_) => "Give this setting a curve",
        Part::Turn(_) => "More settings",
        Part::List | Part::Do(_) => "",
    };
    say(text).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::commands;
    #[test]
    fn the_key_list_names_every_command_of_the_curves() {
        let map = crate::studio::keymap::Keymap::default();
        for (ids, label) in KEYS.iter().filter(|k| !k.0.is_empty()) {
            assert!(ids.iter().all(|id| !map.label(id).is_empty()), "{label}");
        }
        for c in &commands::registry().list {
            let here = c.context == commands::Context::Carried;
            let shown = KEYS.iter().any(|k| k.0.contains(&c.id.as_ref()));
            assert!(!here || shown || c.id == "curves.help", "{}", c.id);
        }
    }
}
