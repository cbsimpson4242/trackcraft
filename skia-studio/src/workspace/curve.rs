// SPDX-License-Identifier: GPL-3.0-or-later
//! Automation page: the curves of a track or bus on the left, the chosen one
//! on the arrangement's time axis on the right, so points line up with the
//! clips above, and the list that finds a parameter in its place.
use super::*;
pub use crate::studio::envelope::MODES;
use crate::{
    audio::automation::{self as auto, Point},
    studio::envelope::{hint, Chooser, Control, Page, Part},
};

/// Bar numbers above the graph, and clearance for points on its lower edge.
const HEADING: f32 = 20.;
const MARGIN: f32 = 9.;
/// Height of one curve in the list, and of one parameter in the chooser.
const LINE: f32 = 20.;
/// Narrowest column of the chooser.
const COLUMN: f32 = 250.;

/// Key list, shown over the graph. Keys come from the registry.
const KEYS: [roll::Line; 27] = [
    (
        &["automation.previous-point", "automation.next-point"],
        "Previous or next point",
    ),
    (
        &["automation.extend-previous", "automation.extend-next"],
        "Add it to the selection",
    ),
    (
        &["automation.all", "automation.none"],
        "Select all, or none",
    ),
    (&["automation.insert"], "Add a point at the playhead"),
    (&["automation.remove"], "Remove points"),
    (
        &["automation.up", "automation.down"],
        "Raise or lower points",
    ),
    (
        &["automation.up-fine", "automation.down-fine"],
        "By a small step",
    ),
    (
        &["automation.earlier", "automation.later"],
        "Move by a sixteenth",
    ),
    (
        &["automation.earlier-fine", "automation.later-fine"],
        "Move by a millisecond",
    ),
    (
        &["automation.spread", "automation.gather"],
        "Spread or gather values",
    ),
    (
        &["automation.longer", "automation.shorter"],
        "Stretch or squeeze times",
    ),
    (
        &["automation.bend-up", "automation.bend-down"],
        "Bend the line",
    ),
    (
        &["automation.range-wider", "automation.range-narrower"],
        "Wider or narrower random range",
    ),
    (&["automation.range-dice"], "New dice for random ranges"),
    (
        &["automation.copy", "automation.cut", "automation.paste"],
        "Copy, cut, paste at the playhead",
    ),
    (&["automation.choose"], "Add a curve for any parameter"),
    (
        &["automation.previous", "automation.next"],
        "Previous or next curve",
    ),
    (
        &["automation.owner-previous", "automation.owner-next"],
        "Track, clip, slot, bus or song",
    ),
    (
        &["automation.focus-next", "automation.focus-previous"],
        "Next or previous control",
    ),
    (
        &["automation.raise", "automation.lower"],
        "Raise or lower the control",
    ),
    (
        &["automation.scroll-left", "automation.scroll-right"],
        "Scroll in time",
    ),
    (&["edit.snap"], "Snap to grid"),
    (&[], "Click adds a point, drag moves it"),
    (&[], "Shift+drag selects, Alt+drag bends"),
    (&[], "Ctrl+Alt+drag sets a random range"),
    (&[], "Right-click removes a point"),
    (&[], "Ctrl or Alt+click a knob anywhere"),
];

pub(super) fn describe(part: Part) -> &'static str {
    match part {
        Part::Do(c) => hint(c),
        Part::Lane(_) => "Show this curve",
        Part::Pick(_) => "Automate this parameter",
        Part::Turn(_) => "More parameters",
        Part::Focused => "Automate the focused control",
    }
}

/// One curve with the graph's vertical scale.
pub(super) struct Envelope<'a> {
    pub points: &'a [Point],
    pub rest: f32,
    pub y: f32,
    pub h: f32,
    /// Values at the bottom and at the top.
    pub range: (f32, f32),
    /// For a curve of tempo, the map that its lines are straight in.
    pub map: Option<&'a [Section]>,
}
impl Envelope<'_> {
    /// Value at a frame, matching the audio engine.
    fn value(&self, frame: u64) -> f32 {
        let found = match self.map {
            Some(map) => auto::song::along(map, self.points, frame),
            None => auto::value(self.points, frame),
        };
        found.unwrap_or(self.rest)
    }
    pub fn at(&self, value: f32) -> f32 {
        let (low, high) = self.range;
        let up = (value - low) / (high - low);
        self.y + self.h * (1. - up.clamp(0., 1.))
    }
    /// Points in view.
    pub fn seen(&self, axis: &Axis) -> &[Point] {
        let end = axis.start + axis.span;
        let a = self.points.partition_point(|p| (p.at as f64) < axis.start);
        let b = self.points.partition_point(|p| p.at as f64 <= end);
        &self.points[a..b.max(a)]
    }
    /// Visible outline, read once per physical column. Points in between add
    /// their extremes, so the cost follows the width and no peak is lost.
    pub fn trace(&self, axis: &Axis, density: f32) -> Vec<(f32, f32)> {
        let columns = (axis.w * density).ceil().max(1.) as usize;
        let mut out: Vec<(f32, f32)> = Vec::with_capacity(columns / 2);
        let mut add = |x: f32, y: f32| {
            // One line for as long as nothing changes.
            if let [.., a, b] = &out[..] {
                if a.1 == y && b.1 == y {
                    out.pop();
                }
            }
            out.push((x, y));
        };
        let mut rest = self.seen(axis);
        for c in 0..=columns {
            let x = (axis.x + c as f32 / density).min(axis.x + axis.w);
            let frame = axis.frame(x).max(0.) as u64;
            let n = rest.partition_point(|p| p.at <= frame);
            let (group, more) = rest.split_at(n);
            if let Some(first) = group.first() {
                if first.at > 0 {
                    // The way in, which is flat or steep before a step.
                    add(x, self.at(self.value(first.at - 1)));
                }
                let (low, high) = group
                    .iter()
                    .fold((1f32, 0f32), |(a, b), p| (a.min(p.value), b.max(p.value)));
                add(x, self.at(first.value));
                if group.len() > 1 {
                    add(x, self.at(low));
                    add(x, self.at(high));
                }
            }
            rest = more;
            add(x, self.at(self.value(frame)));
        }
        out
    }
}

pub(super) fn draw(d: &mut Draw<'_>, v: &View<'_>, w: f32, y: f32, h: f32) {
    let Some((i, t)) = current(v) else {
        empty(d, w, y, h, "No track to automate yet", START);
        return;
    };
    let p = v.auto;
    // In line with the arrangement, unless the inspector is hidden.
    let x = v.layout.left().max(168.) + 1. + HEAD;
    panel(d, v, p, y, x - 58., h);
    if let Some(c) = &p.chooser {
        chooser(d, v, p, c, x - 50., y, w - x + 50., h);
        return;
    }
    if p.help {
        let close = (
            Action::Command(commands::index("automation.help") as u16),
            ["automation.help", "automation.none"],
        );
        let area = (x - 50., w - x + 50., y, h);
        roll::key_list(d, v, "Keys for curves", &KEYS, close, area);
        return;
    }
    if p.name.is_empty() {
        let body = "Click Add curve to choose a parameter.";
        let title = match (&p.whole, p.bus) {
            (Some(_), _) => say("This automation clip has no curves yet"),
            (_, true) => say("This bus has no curves yet"),
            _ => say("This clip has no curves of its own yet"),
        };
        empty_at(d, x, w - x, y, h, title, body);
        return;
    }
    // A clip in a slot has a time of its own, and is always seen whole.
    let sections = match &p.whole {
        Some(w) => vec![w.map],
        None => v.session.sections(),
    };
    let e = Envelope {
        points: &p.points,
        rest: p.rest,
        y: y + HEADING + MARGIN,
        h: h - HEADING - 2. * MARGIN,
        range: p.range.unwrap_or((0., 1.)),
        map: p.range.is_some().then_some(&sections[..]),
    };
    let axis = Axis {
        x,
        w: w - x,
        start: p.whole.map_or(v.start as f64, |_| 0.),
        span: p.whole.map_or(v.span, |w| w.len).max(1) as f64,
    };
    graph(d, v, p, &e, &axis, (i, t), y, h);
}
fn empty_at(d: &mut Draw<'_>, x: f32, w: f32, y: f32, h: f32, title: impl Show, body: impl Show) {
    let title = &title.said();
    let body = &body.said();
    d.rect(x, y, w, h, 0., WELL);
    d.center(x + w / 2., y + h / 2. - 9., 14., title, TEXT);
    d.center(x + w / 2., y + h / 2. + 12., 11., body, MID);
}

// ---------------------------------------------------------------- controls

/// Ring around whatever Enter adjusts, outside the control's own border.
fn ring(d: &mut Draw<'_>, p: &Page, c: Control, (x, y, w, h): (f32, f32, f32, f32)) {
    if p.focus == Some(c) {
        d.rect(x - 3., y - 2., w + 6., h + 5., 5., TEXT);
        d.rect(x - 1., y - 0.5, w + 2., h + 2., 4., INK);
    }
}
/// A key with a name and a value.
#[allow(clippy::too_many_arguments)]
fn cap(
    d: &mut Draw<'_>,
    v: &View<'_>,
    c: Control,
    title: &str,
    value: &str,
    lit: bool,
    enabled: bool,
    (x, y, w, h): (f32, f32, f32, f32),
) {
    let a = Action::Auto(Part::Do(c));
    ring(d, v.auto, c, (x, y, w, h));
    let hot = if enabled { heat(v, a) } else { 0. };
    key(d, x, y, w, h, lit, LIT, hot);
    if lit {
        d.rect(x + 4., y + 5., 3., h - 9., 1., HOT);
    }
    let (cy, left, inner) = (y + h / 2., x + 11., w - 19.);
    let value = fit(d, known(value), 11., inner - 8.);
    let used = d.measure(&value, 11.);
    let title = fit(d, known(title), 11., (inner - used - 8.).max(0.));
    let ink = match (enabled, lit) {
        (false, _) => FAINT,
        (true, true) => HOT,
        (true, false) => TEXT,
    };
    d.text(left, cy, 11., &title, ink);
    let ink = if enabled {
        if lit {
            HOT
        } else {
            MID
        }
    } else {
        FAINT
    };
    d.right(left + inner, cy, 11., &value, ink);
    d.hit(a, x, y, w, h);
}

fn panel(d: &mut Draw<'_>, v: &View<'_>, p: &Page, y: f32, right: f32, h: f32) {
    let (x, w) = (12., right - 12.);
    let kh = ((h - 65.) / 8.4).clamp(19., 25.);
    let half = (w - 6.) / 2.;
    let top = y + 7.;
    let rows = [
        (
            Control::Add,
            "Add curve",
            key_of(v, Action::Auto(Part::Do(Control::Add))),
            Control::Remove,
            "Remove",
            String::new(),
        ),
        (
            Control::Shape,
            "Shape",
            p.shape.clone(),
            Control::Bend,
            "Bend",
            p.bend.clone(),
        ),
        (
            Control::Value,
            "Value",
            p.value.clone(),
            Control::Scale,
            "Spread",
            told!("±{number}%", number = 10),
        ),
        (
            Control::Mode,
            "Mode",
            say(MODES[p.mode.min(MODES.len() - 1)]).into(),
            Control::Learn,
            "MIDI",
            p.learn.clone(),
        ),
        (
            Control::Kind,
            "Kind",
            say(crate::session::layers::kind_name(p.kind)).into(),
            Control::Flatten,
            "Flatten",
            String::new(),
        ),
        (
            Control::Range,
            "Range",
            p.random.clone(),
            Control::Dice,
            "New dice",
            String::new(),
        ),
    ];
    let step = kh + 5.;
    let keys = y + h - 4. - rows.len() as f32 * step;
    let owner = Control::Owner;
    cap(d, v, owner, &p.owner, "›", false, true, (x, top, w, kh));

    let list = top + kh + 7.;
    lanes(d, v, p, (x, list, w, keys - 6. - list));

    let some = !p.name.is_empty();
    let steps = p.scale.is_some_and(|s| s.steps() > 0);
    let points = !p.points.is_empty();
    for (r, (a, title, value, b, other, more)) in rows.into_iter().enumerate() {
        let ry = keys + r as f32 * step;
        let on = |c: Control| match c {
            Control::Add | Control::Mode => true,
            Control::Shape | Control::Bend => points && !steps,
            Control::Scale => points,
            Control::Range => points && p.range.is_none(),
            Control::Dice => p.points.iter().any(|p| p.dice.some()),
            _ => some,
        };
        let lit = |c: Control| match c {
            Control::Mode => p.mode > 0,
            Control::Learn => p.learning,
            Control::Kind => p.kind.is_some(),
            Control::Add => p.chooser.is_some(),
            _ => false,
        };
        cap(d, v, a, title, &value, lit(a), on(a), (x, ry, half, kh));
        cap(
            d,
            v,
            b,
            other,
            &more,
            lit(b),
            on(b),
            (x + half + 6., ry, half, kh),
        );
    }
}
/// The curves of the track or bus. Scrolls to keep the shown one in view.
fn lanes(d: &mut Draw<'_>, v: &View<'_>, p: &Page, (x, y, w, h): (f32, f32, f32, f32)) {
    ring(d, p, Control::Lanes, (x, y, w, h));
    d.bezel(x, y, w, h, 3., EDGE, WELL);
    let fits = ((h - 4.) / LINE).floor().max(1.) as usize;
    let row = ((h - 4.) / fits as f32).min(LINE + 5.);
    let most = p.rows.len().saturating_sub(fits);
    let first = (p.lane + 1).saturating_sub(fits.div_ceil(2)).min(most);
    d.clip(x + 1., y + 1., w - 2., h - 2.);
    for (n, r) in p.rows.iter().enumerate().skip(first).take(fits) {
        let ry = y + 2. + (n - first) as f32 * row;
        let (on, a) = (n == p.lane, Action::Auto(Part::Lane(n)));
        let hot = heat(v, a);
        if on || hot > 0. {
            let face = if on { ROW_ON } else { ROW };
            d.rect(x + 2., ry, w - 4., row, 2., face);
        }
        if on {
            d.rect(x + 2., ry, 3., row, 0., HOT);
        }
        let cy = ry + row / 2.;
        // Shape as well as colour: written, with points, without, missing.
        match (r.writing, r.stale, r.points) {
            (true, ..) => d.circle(x + 14., cy, 4.5, RED),
            (_, true, _) => d.center(x + 14., cy, 11., "!", HOT),
            (_, _, 0) => {
                d.circle(x + 14., cy, 3.5, FAINT);
                d.circle(x + 14., cy, 2., if on { ROW_ON } else { WELL });
            }
            _ => d.circle(x + 14., cy, 3.5, MID),
        }
        let value = fit(d, &r.value, 11., w * 0.4);
        let used = d.measure(&value, 11.);
        let ink = match (r.stale, on) {
            (true, _) => DIM,
            (_, true) => TEXT,
            _ => MID,
        };
        let name = fit(d, &r.name, 11., w - 46. - used);
        d.text(x + 25., cy, 11., &name, ink);
        d.right(x + w - 9., cy, 11., &value, if r.stale { HOT } else { ink });
        d.hit(a, x, ry, w, row);
    }
    d.restore();
    if p.rows.is_empty() {
        d.center(x + w / 2., y + h / 2., 11., "No curves", DIM);
    }
    if most > 0 {
        // How much of the list this is.
        let tall = h - 6.;
        let part = fits as f32 / p.rows.len() as f32;
        let at = first as f32 / p.rows.len() as f32;
        d.rect(x + w - 5., y + 3. + tall * at, 2., tall * part, 1., FAINT);
    }
}

// ----------------------------------------------------------------- chooser

#[allow(clippy::too_many_arguments)]
fn chooser(d: &mut Draw<'_>, v: &View<'_>, p: &Page, c: &Chooser, x: f32, y: f32, w: f32, h: f32) {
    d.rect(x, y, w, h, 0., BASE);
    let (x, w) = (x + 8., w - 20.);
    let field = 250f32.min(w * 0.5);
    d.bezel(x, y + 7., field, 24., 3., HOT, WELL);
    let typed = fit(d, &c.filter, 12., field - 30.);
    let cy = y + 19.;
    if typed.is_empty() {
        d.text(x + 16., cy, 11., "Type to filter", DIM);
    } else {
        d.text(x + 10., cy, 12., &typed, TEXT);
    }
    let caret = x + 11. + d.measure(&typed, 12.);
    d.caret(d.px(caret), y + 12., 14.);
    let count = c.items.len();
    let text = told!("{count} parameters of {owner}", count, owner = p.owner);
    let room = w - field - 14. - 92.;
    let text = fit(d, &text, 11., room);
    d.text(x + field + 14., cy, 11., &text, MID);

    let top = y + 39.;
    let rows = ((h - 45.) / LINE).floor().max(1.) as usize;
    let columns = (w / COLUMN).floor().max(1.) as usize;
    let cw = (w + 10.) / columns as f32;
    let page = rows * columns;
    let first = c.at / page * page;
    if count > page {
        let button = |d: &mut Draw<'_>, n: i32, x: f32| {
            let a = Action::Auto(Part::Turn(n * page as i32));
            key(d, x, y + 7., 26., 24., false, RED, heat(v, a));
            let icon_ = if n < 0 {
                Action::Previous
            } else {
                Action::Next
            };
            icon(d, icon_, x + 13., cy, TEXT);
            d.hit(a, x, y + 7., 26., 24.);
        };
        button(d, -1, x + w - 58.);
        button(d, 1, x + w - 28.);
        let text = format!("{}/{}", c.at / page + 1, count.div_ceil(page));
        d.right(x + w - 64., cy, 10., &text, DIM);
    }
    let mut group = "";
    for (n, item) in c.items.iter().enumerate().skip(first).take(page) {
        let (col, row) = ((n - first) / rows, (n - first) % rows);
        let (ix, iy) = (x + col as f32 * cw, top + row as f32 * LINE);
        let iw = cw - 10.;
        let (on, a) = (n == c.at, Action::Auto(Part::Pick(n)));
        let hot = heat(v, a);
        if on {
            d.bezel(ix, iy, iw, LINE - 1., 3., HOT, LIT);
        } else if hot > 0. {
            d.rect(ix, iy, iw, LINE - 1., 3., RAISED);
        }
        let cy = iy + (LINE - 1.) / 2.;
        // A device is named where it begins, in every column.
        let head = item.group != group || row == 0;
        group = &item.group;
        let wide = iw * 0.4;
        if head {
            let name = fit(d, &item.group, 11., wide - 14.);
            d.text(ix + 8., cy, 11., &name, if on { TEXT } else { DIM });
        }
        let value = fit(d, &item.value, 10., iw * 0.25);
        let used = d.measure(&value, 10.);
        d.right(ix + iw - 8., cy, 10., &value, if on { TEXT } else { DIM });
        let name = fit(d, &item.name, 11., iw - wide - used - 20.);
        let color = if item.fixed { DIM } else { TEXT };
        d.text(ix + wide, cy, 11., &name, color);
        if item.used {
            d.circle(ix + wide - 7., cy, 2.5, HOT);
        }
        d.hit(a, ix, iy, iw, LINE);
    }
    if count == 0 {
        let body = "Backspace makes the filter shorter. Escape closes the list.";
        empty_at(d, x, w, top, h - 45., "Nothing has this name here", body);
    }
}

// ------------------------------------------------------------------- graph

#[allow(clippy::too_many_arguments)]
fn graph(
    d: &mut Draw<'_>,
    v: &View<'_>,
    p: &Page,
    e: &Envelope<'_>,
    axis: &Axis,
    (i, t): (usize, &Track),
    y: f32,
    h: f32,
) {
    // A bus has no clips of its own, and no track's colour.
    let hue = if p.bus { MID } else { hue(v, i) };
    let (x, w) = (axis.x, axis.w);
    let (top, tall) = (y + HEADING, h - HEADING);
    let hot = heat(v, Action::Curve);
    if p.focus == Some(Control::Graph) {
        d.rect(x - 1., y, w + 1., 2., 0., TEXT);
    }
    d.rect(x, y + 2., w, HEADING - 2., 0., PANEL);
    d.rect(x, top, w, tall, 0., WELL);

    // The lane's own clips sit behind the curve for timing.
    d.clip(x, top, w, tall);
    for (c, end) in t.lane.clips.iter().zip(t.clip_ends()).filter(|_| !p.bus && p.whole.is_none()) {
        let (l, r) = (axis.at(c.start as f64), axis.at(c.end() as f64));
        let (l, r) = (l.max(x), r.min(x + w));
        if r <= l {
            continue;
        }
        let body = mix(WELL, hue, 0.09);
        d.rect(l, top, r - l, tall, 0., body);
        let ink = mix(body, hue, 0.13);
        clips::ghost(d, axis, t, (c, end), (l, r), (e.y, e.h), ink);
    }
    let own;
    let sections: &[Section] = match &p.whole {
        Some(w) => std::slice::from_ref(&w.map),
        None => {
            own = v.session.sections();
            &own
        }
    };
    grid(d, axis, sections, top, tall);
    if let Some((a, b)) = p.whole.and_then(|w| w.round) {
        // Only what goes round is on the full ground.
        let (l, r) = (axis.at(a as f64), axis.at(b as f64));
        for (from, to) in [(x, l), (r, x + w)] {
            if to > from {
                d.wash(from, top, to - from, tall, BASE, 150);
            }
        }
    }
    d.restore();

    let steps = p.scale.map_or(0, |s| s.steps());
    let marks = if (1..=4).contains(&steps) { steps } else { 4 };
    let mut last = String::new();
    for n in 0..=marks {
        let share = 1. - n as f32 / marks as f32;
        let value = e.range.0 + share * (e.range.1 - e.range.0);
        let ly = d.py(e.at(value));
        let middle = n * 2 == marks;
        d.rect(x, ly, w, 1., 0., if middle { LINE_BEAT } else { LINE_THIN });
        d.rect(x - 5., ly, 5., 1., 0., FAINT);
        let text = p.show(value);
        if text != last {
            // Long numbers give up their space before anything else.
            let wide = d.measure(&text, 10.) > 48.;
            let text = if text == say("No change") {
                "±0".into()
            } else if wide {
                text.trim_end_matches(" BPM").replace(' ', "")
            } else {
                text.clone()
            };
            let text = fit(d, &text, 10., 50.);
            d.right(
                x - 8.,
                ly + 0.5,
                10.,
                &text,
                if middle { TEXT } else { DIM },
            );
        }
        last = text;
    }
    heading(d, axis, sections, y);
    if let Some(w) = &p.whole {
        marks_of(d, axis, w, y);
    }
    d.rect(x - 1., y, 1., h, 0., INK);

    d.clip(x, top, w, tall);
    let cursor = p.whole.map_or(v.cursor, |w| w.at);
    let at = axis.at(cursor as f64);
    if at >= x && at <= x + w {
        d.rect(d.px(at), top, 1., tall, 0., HOT);
    }
    let bright = mix(hue, LIFT, 0.25 + hot * 0.25);
    // A clip's curve ends with the clip.
    let part = p.clip.map(|(a, b)| {
        let (l, r) = (axis.at(a as f64).max(x), axis.at(b as f64).min(x + w));
        for (from, to) in [(x, l.min(x + w)), (r.max(x), x + w)] {
            d.rect(from, top, to - from, tall, 0., BASE);
        }
        Axis {
            x: l,
            w: r - l,
            start: axis.frame(l),
            span: axis.frame(r) - axis.frame(l),
        }
    });
    let ink = if e.points.is_empty() || p.stale {
        MID
    } else {
        bright
    };
    let own = match (&part, &p.heard) {
        (Some(part), Some(all)) if !e.points.is_empty() => {
            repeats(d, all, e, part, mix(WELL, hue, 0.6), (top, tall));
            until_again(part, all)
        }
        (Some(part), _) => part.clone(),
        (None, _) => axis.clone(),
    };
    if own.w > 0. {
        ranges(d, e, &own, &p.selected, ink);
        let line = e.trace(&own, d.sx);
        d.rimmed(line, 2., 1.25, ink);
    }
    // Dense writes read as a plain line. Handles return on zooming in.
    let seen = e.seen(axis);
    let near = |a: usize, b: usize| axis.px((seen[b].at - seen[a].at) as f64) < 8.;
    for (n, q) in seen.iter().enumerate() {
        let (px, here) = (axis.at(q.at as f64), q.at == cursor);
        let chosen = p.selected.contains(&q.at);
        let crowded = n > 0 && near(n - 1, n) && (n + 1 == seen.len() || near(n, n + 1));
        if crowded && !here && !chosen {
            continue;
        }
        let py = e.at(q.value);
        d.circle(px, py, if chosen { 8. } else { 6.5 }, INK);
        if chosen {
            // Filled and larger, so that it does not rest on colour.
            d.circle(px, py, 6.5, TEXT);
            continue;
        }
        d.circle(px, py, 5., if here { TEXT } else { ink });
        d.circle(px, py, 2.5, INK);
    }
    if let Some([(a, va), (b, vb)]) = p.frame {
        let (l, r) = (axis.at(a.min(b) as f64), axis.at(a.max(b) as f64));
        let (t, u) = (e.at(va.max(vb)), e.at(va.min(vb)));
        let (ux, uy) = d.unit();
        for (fx, fy, fw, fh) in [
            (l, t, r - l, uy),
            (l, u, r - l + ux, uy),
            (l, t, ux, u - t),
            (r, t, ux, u - t),
        ] {
            d.rect(fx, fy, fw, fh, 0., TEXT);
        }
    }
    d.restore();
    // What is shown, clear of the bar numbers.
    let gone = part.is_some_and(|p| p.w <= 0.);
    let state = match (p.stale, p.points.is_empty()) {
        _ if gone => "   The clip is out of view",
        (true, _) => "   No longer here. Kept, but without effect",
        (_, true) => "   No points yet",
        _ => "",
    };
    let text = fit(d, &told!("{name}{state}", name = p.name, state), 11., w * 0.6);
    let tw = d.measure(&text, 11.) + 18.;
    d.bezel(
        x + 8.,
        top + 6.,
        tw,
        20.,
        4.,
        if p.stale { HOT } else { EDGE },
        PANEL,
    );
    d.text(x + 17., top + 16., 11., &text, TEXT);
    if e.points.is_empty() && !p.stale {
        let text = "Click to add a point, then drag to shape the curve";
        let tw = d.measure(text, 11.) + 20.;
        let (cx, cy) = (x + w / 2., d.py(e.y + e.h * 0.75));
        d.bezel(cx - tw / 2., cy - 11., tw, 22., 4., EDGE, PANEL);
        d.center(cx, cy, 11., text, TEXT);
    }
    d.hit(Action::Curve, x, e.y, w, e.h);
}
/// Where a curve may be, as a band around it, and how far each point may land.
/// The ends of the selected ones are handles.
pub(super) fn ranges(d: &mut Draw<'_>, e: &Envelope<'_>, axis: &Axis, chosen: &[u64], ink: u32) {
    if !band(d, e, axis, ink, 0.26) {
        return;
    }
    let (ux, uy) = d.unit();
    let mut last = f32::MIN;
    for p in e.seen(axis).iter().filter(|p| p.dice.some()) {
        let x = d.px(axis.at(p.at as f64));
        let on = chosen.contains(&p.at);
        // Dense ones are a band and nothing more.
        if !on && x - last < 9. {
            continue;
        }
        last = x;
        let (low, high) = p.reach();
        let (top, foot) = (d.py(e.at(high)), d.py(e.at(low)));
        whisker(d, (x, top, foot), if on { TEXT } else { mix(WELL, ink, 0.7) }, on, (ux, uy));
    }
}
/// A line from the highest to the lowest place, with a bar at both ends.
pub(super) fn whisker(
    d: &mut Draw<'_>,
    (x, top, foot): (f32, f32, f32),
    ink: u32,
    on: bool,
    (ux, uy): (f32, f32),
) {
    let half = if on { crate::studio::strands::dice::CAP } else { 3. };
    let wide = d.px(x + half) - d.px(x - half);
    let thick = if on { 2. * uy } else { uy };
    d.rect(x, top, ux, foot - top, 0., ink);
    for y in [top, foot - thick] {
        if on {
            d.rect(d.px(x - half) - ux, y - uy, wide + 2. * ux, thick + 2. * uy, 0., INK);
        }
        d.rect(d.px(x - half), y, wide, thick, 0., ink);
    }
}
/// The band alone. False if there is none.
pub(super) fn band(
    d: &mut Draw<'_>,
    e: &Envelope<'_>,
    axis: &Axis,
    ink: u32,
    strength: f32,
) -> bool {
    // Those beside the view reach into it.
    let end = axis.start + axis.span;
    let a = e.points.partition_point(|p| (p.at as f64) < axis.start);
    let b = e.points.partition_point(|p| p.at as f64 <= end);
    let near = &e.points[a.saturating_sub(1)..(b + 1).min(e.points.len())];
    if !near.iter().any(|p| p.dice.some()) {
        return false;
    }
    let edge = |up: bool| {
        let to = |p: &Point| {
            let (low, high) = p.reach();
            Point::new(p.at, if up { high } else { low }, p.shape)
        };
        let points: Vec<Point> = near.iter().map(to).collect();
        Envelope {
            points: &points,
            ..*e
        }
        .trace(axis, d.sx)
    };
    let mut area = edge(true);
    let mut lower = edge(false);
    lower.reverse();
    area.extend(lower);
    d.glaze(&area, ink, strength);
    true
}
/// The part of a clip that is not a repeat of something before it.
pub(super) fn until_again(part: &Axis, all: &auto::Heard) -> Axis {
    let end = all.again.map_or(part.x + part.w, |at| part.at(at as f64));
    cut_axis(part, part.x, end)
}
/// The same scale between two places of it.
pub(super) fn cut_axis(axis: &Axis, from: f32, to: f32) -> Axis {
    let from = from.max(axis.x);
    let to = to.min(axis.x + axis.w).max(from);
    Axis {
        x: from,
        w: to - from,
        start: axis.frame(from),
        span: axis.frame(to) - axis.frame(from),
    }
}
/// The curve of a clip in the repeats of its loop, with a mark where each one
/// begins. Its points are in the first round.
fn repeats(
    d: &mut Draw<'_>,
    all: &auto::Heard,
    e: &Envelope<'_>,
    part: &Axis,
    ink: u32,
    (top, tall): (f32, f32),
) {
    let Some(again) = all.again.filter(|_| part.w > 0.) else {
        return;
    };
    let rest = cut_axis(part, part.at(again as f64), part.x + part.w);
    if rest.w <= 0. {
        return;
    }
    match &all.points {
        Some(points) => {
            let line = Envelope { points, ..*e }.trace(&rest, d.sx);
            d.rimmed(line, 1.4, 1.05, ink);
        }
        // Rounds too short to tell apart: a band as high as the curve goes.
        None => {
            let ys = e.points.iter().map(|p| e.at(p.value));
            let (a, b) = ys.fold((f32::MAX, f32::MIN), |(a, b), y| (a.min(y), b.max(y)));
            d.wash(rest.x, a - 1., rest.w, b - a + 2., ink, 90);
        }
    }
    let ux = d.unit().0;
    for at in all.turns.iter().take(400) {
        let x = d.px(part.at(*at as f64));
        if x < part.x || x > part.x + part.w {
            continue;
        }
        d.rect(x, top, ux, tall, 0., mix(WELL, ink, 0.6));
        let y = top + tall;
        d.poly(&[(x - 4., y), (x + 4. + ux, y), (x + ux / 2., y - 4.)], ink);
    }
}
/// Where a launch starts in a clip of the launcher, and what goes round.
fn marks_of(d: &mut Draw<'_>, axis: &Axis, w: &crate::studio::envelope::Whole, y: f32) {
    let foot = y + HEADING;
    if let Some((a, b)) = w.round {
        let (l, r) = (axis.at(a as f64), axis.at(b as f64));
        d.rect(l, foot - 3., r - l, 2., 0., HOT);
    }
    let at = d.px(axis.at(w.entry as f64));
    d.poly(&[(at, foot - 10.), (at + 6., foot - 6.5), (at, foot - 3.)], TEXT);
}
/// Bar numbers, clear of each other and of the next section.
fn heading(d: &mut Draw<'_>, axis: &Axis, sections: &[Section], y: f32) {
    d.clip(axis.x, y, axis.w, HEADING);
    let mut clear = f32::NEG_INFINITY;
    lines(axis, sections, |i, l| {
        let whole = l.beat % l.bar == 0.;
        let t = if whole { HEADING } else { 4. };
        d.rect(l.x, y + HEADING - t, 1., t, 0., FAINT);
        if whole && l.x + 5. >= clear {
            let s = &sections[i];
            let bar = (s.bar + l.beat as u64 / s.meter.max(1) as u64).to_string();
            let end = l.x + 5. + d.measure(&bar, 10.);
            if end + 2. <= axis.at(until(sections, i)) {
                d.text(l.x + 5., y + 9., 10., &bar, MID);
                clear = end + 6.;
            }
        }
    });
    d.restore();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::automation::Shape;
    #[test]
    fn the_key_list_names_real_actions_and_leaves_none_out() {
        let map = crate::studio::keymap::Keymap::default();
        for (ids, label) in KEYS.iter().filter(|k| !k.0.is_empty()) {
            assert!(ids.iter().all(|id| !map.label(id).is_empty()), "{label}");
        }
        for (i, c) in commands::registry().list.iter().enumerate() {
            let here = c.context == commands::Context::Curve;
            let shown = KEYS.iter().any(|k| k.0.contains(&c.id.as_ref()));
            // Controls without a key are on the page itself.
            let minor = map.keys(i).is_empty() || c.id == "automation.help";
            assert!(!here || shown || minor, "{}", c.id);
        }
    }
    fn lane(points: &[Point]) -> Envelope<'_> {
        Envelope {
            points,
            rest: 0.5,
            y: 10.,
            h: 100.,
            range: (0., 1.),
            map: None,
        }
    }
    const AXIS: Axis = Axis {
        x: 0.,
        w: 100.,
        start: 0.,
        span: 1000.,
    };
    #[test]
    fn values_follow_the_engine_and_the_scale_puts_the_maximum_on_top() {
        let points = [(100, 0.25), (300, 0.75)].map(|(t, v)| Point::new(t, v, Shape::Linear));
        let e = lane(&points);
        assert_eq!([0, 200, 900].map(|f| e.value(f)), [0.25, 0.5, 0.75]);
        assert_eq!([1., 0.5, 0.].map(|g| e.at(g)), [10., 60., 110.]);
        assert_eq!(lane(&[]).value(5), 0.5);
    }
    #[test]
    fn outline_spans_the_view_holds_steps_and_keeps_dense_peaks() {
        let points = [(500, 1.), (600, 0.)].map(|(t, v)| Point::new(t, v, Shape::Hold));
        let line = lane(&points).trace(&AXIS, 1.);
        assert_eq!(line.first(), Some(&(0., 10.)));
        assert!(line.contains(&(60., 10.)) && line.contains(&(60., 110.)));
        assert_eq!(line.last(), Some(&(100., 110.)));
        // Level parts are one line each.
        assert!(line.len() <= 6, "{line:?}");
        let mut dense: Vec<_> = (0..1000)
            .map(|n| Point::new(n, 0.5, Shape::Linear))
            .collect();
        dense[555].value = 1.;
        let line = lane(&dense).trace(&AXIS, 1.);
        assert!(line.len() <= 505);
        assert!(line.iter().any(|p| p.1 == 10.));
        // A bend is followed column by column.
        let bent = [(0, 0., 0.8), (1000, 1., 0.)].map(|(t, v, c)| Point::new(t, v, Shape::bent(c)));
        let line = lane(&bent).trace(&AXIS, 1.);
        assert!(line.len() > 90 && line[50].1 > 90.);
    }
}
