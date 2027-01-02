// SPDX-License-Identifier: GPL-3.0-or-later
//! The window for drawn curves: the curve with its points, the buttons for
//! whatever the keys do, and pictures of the curves to choose from. Its state
//! is in `studio/curves.rs`.
use super::*;
use crate::{
    audio::curves::{Drawing, Line},
    bridge::Hit,
    session::library::Origin,
    studio::curves::{Board, Frame, Key as Do, Part, COLUMNS, RIM},
};

/// A picture with the name below it.
const CELL: f32 = 62.;
const PICTURE: f32 = 40.;

fn put(d: &mut Draw<'_>, part: Part, x: f32, y: f32, w: f32, h: f32) {
    d.hit(Action::Curves(part), x, y, w, h);
}
pub(super) fn describe(v: &View<'_>, part: Part) -> String {
    match part {
        Part::Back => String::new(),
        Part::Panel | Part::Canvas => {
            let point = v.studio.curves_point().unwrap_or_default();
            let hint = match part {
                Part::Canvas => {
                    "Click adds or moves a point, Ctrl+drag bends, Shift leaves the grid, right click removes"
                }
                _ => "",
            };
            told!("{hint}   •   {point}", hint, point)
        }
        Part::Row(n) => {
            let all = v.studio.curves_list();
            let top = v.desk.board.as_ref().map_or(0, |b| b.top.get());
            let one = all.get(top * COLUMNS + n as usize);
            one.map_or(String::new(), |i| {
                told!("{name}, {category}. Click uses it", name = i.called(), category = known(&i.about.category))
            })
        }
        Part::Do(k) => {
            let list = commands::registry().list.iter();
            let same = |c: &&commands::Command| matches!(c.run, commands::Run::Board(x) if x == k);
            match (k, list.clone().find(same)) {
                (Do::Kind(k), _) => told!("Line to the next point: {what}", what = Line::NAMES[k as usize]),
                (_, Some(c)) => c.about.to_string(),
                _ => String::new(),
            }
        }
    }
}
/// The keys of a button, for its label.
fn letter(v: &View<'_>, k: Do) -> String {
    let mut list = commands::registry().list.iter();
    let i = list.position(|c| matches!(c.run, commands::Run::Board(x) if x == k));
    letter_of(v, i)
}
/// The key of a command, if it is a single letter.
pub(super) fn letter_of(v: &View<'_>, i: Option<usize>) -> String {
    let key = i.and_then(|i| v.desk.map.keys(i).first());
    let key = key.map_or(String::new(), |c| c.to_string());
    if key.chars().count() == 1 {
        key
    } else {
        String::new()
    }
}
fn press(d: &mut Draw<'_>, v: &View<'_>, k: Do, (x, y): (f32, f32), label: impl Show, lit: bool) -> f32 {
    button(d, v, Action::Curves(Part::Do(k)), &letter(v, k), (x, y), label, lit)
}
fn lead(d: &Draw<'_>, key: &str) -> f32 {
    match key.is_empty() {
        true => 0.,
        false => d.measure(own(key), 9.) + 6.,
    }
}
/// How wide such a button is.
pub(super) fn wide(d: &Draw<'_>, key: &str, label: impl Show) -> f32 {
    (lead(d, key) + d.measure(label, 11.) + 18.).ceil()
}
/// A button with its key before the label. Returns where the next one begins,
/// seen from its own place.
pub(super) fn button(
    d: &mut Draw<'_>,
    v: &View<'_>,
    a: Action,
    key: &str,
    (x, y): (f32, f32),
    label: impl Show,
    lit: bool,
) -> f32 {
    let label = &label.said();
    let (lead, w) = (lead(d, key), wide(d, key, label));
    super::key(d, x, y, w, 22., lit, LIT, heat(v, a));
    let ink = if lit { HOT } else { TEXT };
    if lead > 0. {
        d.text(x + 9., y + 11., 9., own(key), if lit { HOT } else { DIM });
    }
    d.text(x + 9. + lead, y + 11., 11., label, ink);
    d.hit(a, x, y, w, 23.);
    w + 6.
}
/// A setting with a button on either side.
fn stepper(
    d: &mut Draw<'_>,
    v: &View<'_>,
    (less, more): (Do, Do),
    (x, y): (f32, f32),
    w: f32,
    text: &str,
) -> f32 {
    for (k, at, label) in [(less, x, "-"), (more, x + w - 22., "+")] {
        let a = Action::Curves(Part::Do(k));
        super::key(d, at, y, 22., 22., false, LIT, heat(v, a));
        d.center(at + 11., y + 11., 12., label, TEXT);
        d.hit(a, at, y, 22., 23.);
    }
    let text = fit(d, known(text), 11., w - 52.);
    d.center(x + w / 2., y + 11., 11., &text, MID);
    w + 6.
}
/// The button on a page that has a curve, which ends at `right`. Returns where
/// it begins.
pub(super) fn opener(d: &mut Draw<'_>, v: &View<'_>, right: f32, y: f32) -> f32 {
    open_by(d, v, "shape.edit", "Edit curve", right, y)
}
/// The same for another window, by its command.
pub(super) fn open_by(
    d: &mut Draw<'_>,
    v: &View<'_>,
    id: &str,
    label: &'static str,
    right: f32,
    y: f32,
) -> f32 {
    let w = (d.measure(label, 10.) + 16.).ceil();
    let (x, a) = (
        d.px(right - w),
        Action::Command(commands::index(id) as u16),
    );
    super::key(d, x, y, w, 18., false, LIT, heat(v, a));
    d.center(x + w / 2., y + 9., 10., label, TEXT);
    d.hit(a, x, y, w, 19.);
    x
}

/// A line with slopes and steps. Level and upright stretches are crisp, and
/// slopes stay where they are, as whole pixels would make them uneven.
fn drawn(d: &mut Draw<'_>, line: &[(f32, f32)], w: f32, c: u32) {
    const LONG: f32 = 6.;
    let flat = |a: (f32, f32), b: (f32, f32)| {
        let (x, y) = ((a.0 - b.0).abs(), (a.1 - b.1).abs());
        x.min(y) < 0.01 && x.max(y) >= LONG
    };
    // Pictures say the same height again and again, which is one stretch.
    let mut whole: Vec<(f32, f32)> = Vec::with_capacity(line.len());
    for p in line {
        if let [.., a, b] = &whole[..] {
            if a.1 == b.1 && b.1 == p.1 {
                whole.pop();
            }
        }
        whole.push(*p);
    }
    let line = &whole[..];
    let mut from = 0;
    while from + 1 < line.len() {
        let kind = flat(line[from], line[from + 1]);
        let more = line[from + 1..].windows(2);
        let to = from + 1 + more.take_while(|p| flat(p[0], p[1]) == kind).count();
        if kind {
            d.elbow(&line[from..=to], w, c);
        } else {
            d.path(&line[from..=to], w, c);
        }
        from = to;
    }
}
/// The curve itself, as a line.
fn trace(d: &mut Draw<'_>, f: &Frame, curve: &Drawing) -> Vec<(f32, f32)> {
    let (ux, _) = d.unit();
    let step = ux.max(0.5) as f64;
    let count = (f.w as f64 / step) as usize;
    let mut out: Vec<(f32, f32)> = Vec::with_capacity(count + curve.points.len() * 2);
    let first = curve.points.first().map_or(0., |p| p.level);
    out.push(f.spot(0., first));
    for (i, p) in curve.points.iter().enumerate() {
        // The corner, and whatever jumps there.
        if let Some(q) = i.checked_sub(1).map(|j| curve.points[j]) {
            if q.line == Line::Hold {
                out.push(f.spot(p.at, q.level));
            }
        }
        out.push(f.spot(p.at, p.level));
        let end = curve.points.get(i + 1).map_or(1., |q| q.at);
        let straight = matches!(p.line, Line::Hold | Line::Straight);
        if straight || i + 1 == curve.points.len() {
            continue;
        }
        let n = (((end - p.at) * f.w as f64) / step / 2.).ceil().max(1.) as usize;
        out.extend((1..n).map(|k| {
            let at = p.at + (end - p.at) * k as f64 / n as f64;
            f.spot(at, curve.read(at))
        }));
    }
    let last = curve.points.last();
    out.push(f.spot(1., last.map_or(0., |p| p.level)));
    out
}
fn canvas(d: &mut Draw<'_>, v: &View<'_>, b: &Board, (x, y, w, h): (f32, f32, f32, f32)) {
    let Some((curve, limits)) = v.studio.curves_shown() else {
        return;
    };
    screen(d, x, y, w, h);
    let hit = Hit {
        action: Action::Curves(Part::Canvas),
        x,
        y,
        w,
        h,
    };
    d.hits.push(hit);
    let f = Frame::of(hit, curve.low());
    d.clip(x + 1., y + 1., w - 2., h - 2.);
    // The grid, with every fourth line a little clearer.
    let ruled = |n: usize, room: f32| n > 0 && room / n as f32 >= 4.;
    let across = if limits.even { 0 } else { b.grid.across };
    if ruled(across, f.w) {
        for i in 0..=across {
            let ink = if i % 4 == 0 { GRID_BAR } else { GRID_BEAT };
            let at = d.px(f.x + f.w * i as f32 / across as f32);
            d.rect(at, f.y, d.unit().0, f.h, 0., ink);
        }
    }
    let up = if ruled(b.grid.up, f.h) { b.grid.up } else { 4 };
    for i in 0..=up {
        let at = d.py(f.y + f.h * i as f32 / up as f32);
        let ink = if b.grid.up > 0 && i % 4 == 0 {
            GRID_BAR
        } else {
            GRID_BEAT
        };
        d.rect(f.x, at, f.w, d.unit().1, 0., ink);
    }
    let zero = if curve.both {
        Some(0.)
    } else {
        limits.both.then_some(0.5)
    };
    if let Some(zero) = zero {
        let at = d.py(f.spot(0., zero).1);
        d.rect(f.x, at, f.w, d.unit().1, 0., LINE_HIGH);
    }
    let line = trace(d, &f, &curve);
    let rest = d.py(f.spot(0., zero.unwrap_or(0.)).1);
    let mut area = vec![(f.x, rest)];
    area.extend(&line);
    area.push((f.x + f.w, rest));
    d.glaze(&area, VIOLET, 0.16);
    drawn(d, &line, 2., VIOLET);
    let keyed = !b.listing;
    let at = b.at.min(curve.points.len().saturating_sub(1));
    // Many steps need smaller points.
    let gap = f.w / curve.points.len().max(1) as f32;
    let r = (gap * 0.35).clamp(2., 4.5);
    for (i, p) in curve.points.iter().enumerate() {
        let (mut px, py) = f.spot(p.at, p.level);
        if limits.steps {
            px += gap / 2.;
        }
        if i == at {
            continue;
        }
        d.circle(px, py, r + 1.5, INK);
        d.circle(px, py, r, VIOLET);
    }
    if let Some(p) = curve.points.get(at) {
        let (mut px, py) = f.spot(p.at, p.level);
        if limits.steps {
            px += gap / 2.;
        }
        // The one with the keys has a ring, and not only another colour.
        d.circle(px, py, r + 5., if keyed { TEXT } else { FAINT });
        d.circle(px, py, r + 3.5, INK);
        d.circle(px, py, r + 1., HOT);
    }
    d.restore();
}
/// Heights of a small picture, from the lowest at 0 to the highest at 255.
pub(super) fn picture(
    d: &mut Draw<'_>,
    heights: &[u8],
    (x, y, w, h): (f32, f32, f32, f32),
    c: u32,
) {
    if heights.len() < 2 || w < 4. || h < 4. {
        return;
    }
    let to = |(i, v): (usize, &u8)| {
        (
            x + w * i as f32 / (heights.len() - 1) as f32,
            y + h * (1. - *v as f32 / 255.),
        )
    };
    let line: Vec<_> = heights.iter().enumerate().map(to).collect();
    // Its sides and its foot lie on the page, and not under the line.
    let (left, right, foot) = (d.px(x), d.px(x + w), d.py(y + h));
    let mut area = vec![(left, foot)];
    area.extend(line.iter().map(|p| (p.0.clamp(left, right), p.1)));
    area.push((right, foot));
    d.glaze(&area, c, 0.2);
    drawn(d, &line, 1.4, c);
}
fn list(d: &mut Draw<'_>, v: &View<'_>, b: &Board, (x, y, w, h): (f32, f32, f32, f32)) {
    let sorts = Board::sorts();
    let name = sorts.get(b.sort).copied().unwrap_or_default();
    stepper(d, v, (Do::Category(-1), Do::Category(1)), (x, y), w, name);
    let (top, room) = (y + 30., h - 30.);
    let all = v.studio.curves_list();
    let shown = ((room / CELL).floor() as usize).max(1);
    b.shown.set(shown);
    let rows = all.len().div_ceil(COLUMNS);
    let first = b.top.get().min(rows.saturating_sub(shown));
    b.top.set(first);
    let wide = (w - 8.) / COLUMNS as f32;
    for n in 0..shown * COLUMNS {
        let at = first * COLUMNS + n;
        let Some(i) = all.get(at) else { break };
        let (cx, cy) = (
            d.px(x + (n % COLUMNS) as f32 * wide),
            d.py(top + (n / COLUMNS) as f32 * CELL),
        );
        let (cw, ch) = (wide - 4., CELL - 4.);
        let part = Part::Row(n as u16);
        let on = at == b.pick;
        let edge = match (on, b.listing) {
            (true, true) => TEXT,
            (true, false) => MID,
            _ => RULE,
        };
        let warm = heat(v, Action::Curves(part)) > 0.;
        d.bezel(cx, cy, cw, ch, 4., edge, if warm { RAISED } else { WELL });
        let own = !matches!(i.origin, Origin::Factory(_));
        let hue = if own { TEAL } else { VIOLET };
        let inner = (cx + 6., cy + 5., cw - 12., PICTURE - 7.);
        picture(d, &i.facts.picture, inner, hue);
        let ink = if i.trouble.is_some() { DIM } else { TEXT };
        let text = fit(d, i.called(), 10., cw - 10.);
        d.center(cx + cw / 2., cy + ch - 10., 10., &text, ink);
        put(d, part, cx, cy, wide - 1., CELL - 1.);
    }
    if all.is_empty() {
        let (cx, cy) = (x + w / 2., top + 40.);
        let title = if b.sort == 1 {
            "None saved yet"
        } else {
            "No curves"
        };
        d.center(cx, cy, 12., title, TEXT);
        let body = fit(d, "Save keeps this one here", 10., w - 8.);
        d.center(cx, cy + 18., 10., &body, MID);
    }
    let tall = shown as f32 * CELL;
    browser::thumb(d, (x + w - 4., top, tall), first, shown, rows, b.listing);
}
pub(super) fn draw(d: &mut Draw<'_>, v: &View<'_>, w: f32, h: f32) {
    let Some(b) = v.desk.board.as_ref().filter(|_| v.studio.drawing()) else {
        return;
    };
    let Some((curve, limits)) = v.studio.curves_shown() else {
        return;
    };
    d.veil(0., 0., w, h, 90);
    put(d, Part::Back, 0., 0., w, h);
    let (pw, ph) = ((w - 32.).min(1120.), (h - FOOT - 24.).min(640.));
    let (x, y) = (d.px((w - pw) / 2.), d.py((h - FOOT - ph) / 2.));
    d.bezel(x - 1., y - 1., pw + 2., ph + 2., 9., INK, INK);
    d.bezel(x, y, pw, ph, 8., FRAME, PANEL);
    put(d, Part::Panel, x, y, pw, ph);
    let side = (pw * 0.26).clamp(200., 270.).round();
    let (left, inner) = (x + 14., pw - 28.);
    let wide = inner - side - 12.;
    let mut right = x + pw - 14.;
    for (k, label) in [(Do::Close, "Close  Esc"), (Do::Save, "Save")] {
        right -= self::wide(d, &letter(v, k), label);
        press(d, v, k, (right, y + 9.), label, false);
        right -= 6.;
    }
    let count = curve.points.len();
    let note = match limits.steps {
        true => lang::count(count, "step"),
        false => lang::count(count, "point"),
    };
    let title = fit_bold(d, &b.title, 13., right - left - 100.);
    d.bold(left, y + 20., 13., &title, TEXT);
    let used = d.measure_bold(&title, 13.);
    d.text(left + used + 12., y + 20., 11., &note, DIM);

    // The buttons take one row each for the point and for the whole curve.
    let foot = 90.;
    let top = y + 40.;
    canvas(d, v, b, (left, top, wide, ph - 40. - foot));
    let mut ty = y + ph - foot + 8.;
    let say = v.studio.curves_point().unwrap_or_default();
    let say = fit(d, &say, 11., wide);
    d.text(left, ty + 6., 11., &say, MID);
    ty += 18.;
    let at = b.at.min(count.saturating_sub(1));
    let point = curve.points.get(at).copied().unwrap_or_default();
    let mut bx = left;
    if !limits.even {
        for (k, name) in Line::NAMES.iter().enumerate() {
            let on = at + 1 < count && point.line.choice() == k;
            bx += press(d, v, Do::Kind(k as u8), (bx, ty), name, on);
        }
        bx += 6.;
        let early = match point.line {
            Line::Curved => -point.bend,
            _ => point.bend,
        };
        let text = told!("Bend {early:+.0}%", early = early * 100.);
        bx += stepper(
            d,
            v,
            (Do::Bend(-1, false), Do::Bend(1, false)),
            (bx, ty),
            126.,
            &text,
        );
    }
    if !limits.even || limits.steps {
        bx += 6.;
        let names = match limits.steps {
            true => ["Add step", "Remove step"],
            false => ["Add point", "Remove"],
        };
        bx += press(d, v, Do::Add, (bx, ty), names[0], false);
        press(d, v, Do::Remove, (bx, ty), names[1], false);
    }
    ty += 28.;
    let mut bx = left;
    if !limits.even {
        let text = match b.grid.across {
            0 => lang::say("Time grid off").to_string(),
            n => told!("Time grid {parts}", parts = format!("1/{n}")),
        };
        let pair = (Do::Time(-1), Do::Time(1));
        bx += stepper(d, v, pair, (bx, ty), 146., &text);
    }
    let text = match b.grid.up {
        0 => lang::say("Level grid off").to_string(),
        n => told!("Level grid {parts}", parts = format!("1/{n}")),
    };
    let pair = (Do::Level(-1), Do::Level(1));
    bx += stepper(d, v, pair, (bx, ty), 146., &text) + 6.;
    bx += press(d, v, Do::Backward, (bx, ty), "Backwards", false);
    bx += press(d, v, Do::Turned, (bx, ty), "Upside down", false);
    if v.studio.curves_two() {
        press(d, v, Do::Other, (bx, ty), "Other curve", false);
    }
    let lx = left + wide + 12.;
    list(d, v, b, (lx, top, side, ph - 40. - 12.));
}
const _: () = assert!(RIM >= 8.);
