// SPDX-License-Identifier: GPL-3.0-or-later
//! The window for wavetables: all cycles in a row, one of them as a wave, its
//! harmonics as bars, the buttons for whatever the keys do, and pictures of the
//! tables to choose from. Its state is in `studio/tables.rs`.
use super::*;
use crate::{
    audio::wavetable::sheet::Fill,
    bridge::Hit,
    session::library::Origin,
    studio::{
        curves::COLUMNS,
        tables::{tall, Bench, Face, Frame, Key as Do, Part, SPOTS},
    },
};

/// A picture with the name below it.
const CELL: f32 = 62.;
const PICTURE: f32 = 40.;
/// Room of one cycle in the row of all.
const SMALL: f32 = 34.;
/// From one row of buttons to the next.
const ROW: f32 = 28.;

type Area = (f32, f32, f32, f32);

fn put(d: &mut Draw<'_>, part: Part, (x, y, w, h): Area) {
    d.hit(Action::Tables(part), x, y, w, h);
}
pub(super) fn describe(v: &View<'_>, part: Part) -> String {
    let hint = match part {
        Part::Back => return String::new(),
        Part::Panel => "",
        Part::Strip => "Click shows a cycle, Shift+click marks up to it, right click marks it",
        Part::Wave => "Drag draws the wave of this cycle. The wheel goes to another one",
        Part::Level => "Drag sets how loud each harmonic is. Right click silences one",
        Part::Phase => "Drag sets where each harmonic begins. Right click begins it like a sine",
        Part::Row(n) => {
            let all = v.studio.tables_list();
            let top = v.desk.bench.as_ref().map_or(0, |b| b.top.get());
            return all
                .get(top * COLUMNS + n as usize)
                .map_or(String::new(), |i| {
                    told!("{name}, {category}. Click uses it", name = i.about.name, category = lang::known(&i.about.category))
                });
        }
        Part::Do(k) => {
            let mut list = commands::registry().list.iter();
            let same = |c: &&commands::Command| matches!(c.run, commands::Run::Bench(x) if x == k);
            return list
                .find(same)
                .map_or(String::new(), |c| c.about.to_string());
        }
    };
    let point = v.studio.tables_point().unwrap_or_default();
    told!("{hint}   •   {point}", hint, point)
}
/// The key of a button, for its label.
fn letter(v: &View<'_>, k: Do) -> String {
    let mut list = commands::registry().list.iter();
    let i = list.position(|c| matches!(c.run, commands::Run::Bench(x) if x == k));
    curves::letter_of(v, i)
}
/// What stands in the rows of buttons.
enum Item {
    Press(Do, &'static str, bool),
    Step(Do, Do, f32, String),
}
/// Put them side by side, and go on in the next row where there is no more
/// room. Gives the place of each, and how many rows there are.
fn flow(
    d: &mut Draw<'_>,
    v: &View<'_>,
    groups: &[Vec<Item>],
    wide: f32,
) -> (Vec<(f32, usize)>, usize) {
    let (mut out, mut row) = (vec![], 0);
    for (n, group) in groups.iter().enumerate() {
        row += usize::from(n > 0);
        let mut x = 0.;
        for i in group {
            let w = match i {
                Item::Press(k, label, _) => curves::wide(d, &letter(v, *k), label),
                Item::Step(_, _, w, _) => *w,
            };
            if x > 0. && x + w > wide {
                (x, row) = (0., row + 1);
            }
            out.push((x, row));
            x += w + 6.;
        }
    }
    (out, row + 1)
}
fn buttons(v: &View<'_>, b: &Bench) -> Vec<Vec<Item>> {
    use Item::{Press, Step};
    let (clip, count) = v.studio.tables_source();
    let marked = b.mark.is_some();
    vec![
        vec![
            Press(Do::More, "Add", false),
            Press(Do::Less, "Remove", false),
            Press(Do::Mark, "Mark", marked),
            Press(Do::Fill(Fill::Crossfade), "Fill by fade", false),
            Press(Do::Fill(Fill::Spectrum), "Fill by spectrum", false),
            Press(Do::Zero, "Zero", false),
            Press(Do::Listen, "Listen", false),
        ],
        vec![
            Press(Do::Even, "Normalize", false),
            Press(Do::Centre, "No constant", false),
            Press(Do::Start, "Begin alike", false),
            Press(Do::Agree, "Align phases", false),
            Press(Do::New, "New", false),
            Press(Do::Formula, "Expression", false),
        ],
        vec![
            Step(Do::Clip(-1), Do::Clip(1), 196., clip),
            Press(Do::Pitch, "Cut by pitch", false),
            Press(Do::Spectra, "By spectrum", false),
            Step(Do::Count(-1), Do::Count(1), 130., told!("{count} cycles", count)),
        ],
    ]
}
fn stepper(
    d: &mut Draw<'_>,
    v: &View<'_>,
    (less, more): (Do, Do),
    (x, y): (f32, f32),
    w: f32,
    text: impl Show,
) {
    for (k, at, label) in [(less, x, "-"), (more, x + w - 22., "+")] {
        let a = Action::Tables(Part::Do(k));
        super::key(d, at, y, 22., 22., false, LIT, heat(v, a));
        d.center(at + 11., y + 11., 12., label, TEXT);
        d.hit(a, at, y, 22., 23.);
    }
    let text = fit(d, text, 11., w - 52.);
    d.center(x + w / 2., y + 11., 11., &text, MID);
}
/// The button on a page with something that reads a table, which ends at
/// `right`. Returns where it begins.
pub(super) fn opener(d: &mut Draw<'_>, v: &View<'_>, right: f32, y: f32) -> f32 {
    curves::open_by(d, v, "table.edit", "Edit table", right, y)
}
/// The ground of a picture, with its name. The one with the keys has an edge
/// and not only another colour.
fn ground(d: &mut Draw<'_>, part: Part, area: Area, on: bool) -> Frame {
    let (x, y, w, h) = area;
    screen(d, x, y, w, h);
    if on {
        let ((x, y, w, h), (ux, uy)) = (d.snap(x, y, w, h), d.unit());
        d.rect(x, y, w, uy, 0., TEXT);
        d.rect(x, y + h - uy, w, uy, 0., TEXT);
        d.rect(x, y, ux, h, 0., TEXT);
        d.rect(x + w - ux, y, ux, h, 0., TEXT);
    }
    let hit = Hit {
        action: Action::Tables(part),
        x,
        y,
        w,
        h,
    };
    d.hits.push(hit);
    Frame::of(hit)
}
/// So many values as a line from left to right, each with a place of its own.
/// Where there are more than pixels, the highest and lowest of each pixel.
fn line(wave: &[f32], (x, y, w, h): Area, step: f32) -> Vec<(f32, f32)> {
    let n = wave.len();
    let up = |v: f32| y + h * (1. - v.clamp(-1., 1.)) / 2.;
    let count = ((w / step) as usize).max(2);
    if n <= count {
        let across = |i: usize| x + w * i as f32 / (n - 1).max(1) as f32;
        return (0..n).map(|i| (across(i), up(wave[i]))).collect();
    }
    let mut out = Vec::with_capacity(count * 2);
    for c in 0..count {
        let part = &wave[c * n / count..((c + 1) * n / count).max(c * n / count + 1)];
        let low = part.iter().fold(f32::MAX, |a, v| a.min(*v));
        let high = part.iter().fold(f32::MIN, |a, v| a.max(*v));
        let at = x + w * c as f32 / (count - 1) as f32;
        // In the order in which they come.
        let rises = part.first() <= part.last();
        let (a, b) = if rises { (low, high) } else { (high, low) };
        out.push((at, up(a)));
        if up(a) != up(b) {
            out.push((at, up(b)));
        }
    }
    out
}
/// All cycles in a row. Of many, some are drawn, evenly far apart.
fn strip(d: &mut Draw<'_>, v: &View<'_>, b: &Bench, area: Area) {
    let (x, y, w, h) = area;
    screen(d, x, y, w, h);
    put(d, Part::Strip, area);
    let Some(own) = v.studio.tables_own().filter(|o| o.cycles() > 0) else {
        return;
    };
    let count = own.cycles();
    let each = w / count as f32;
    let place = |d: &Draw<'_>, a: usize, z: usize| {
        let (from, to) = (d.px(x + a as f32 * each), d.px(x + (z + 1) as f32 * each));
        (from, (to - from).max(d.unit().0 * 2.))
    };
    if let Some((a, z)) = b.range() {
        let (from, wide) = place(d, a, z);
        d.rect(from, y + 1., wide, h - 2., 0., LIT);
    }
    let shown = count.min((w / SMALL).floor().max(1.) as usize);
    let wide = (w / shown as f32).min(SMALL * 3.);
    for k in 0..shown {
        let i = match shown {
            1 => 0,
            _ => k * (count - 1) / (shown - 1),
        };
        let middle = match shown == count {
            true => x + (i as f32 + 0.5) * each,
            false => x + (k as f32 + 0.5) * w / shown as f32,
        };
        let room = (middle - wide / 2. + 3., y + 8., wide - 6., h - 16.);
        let ink = if i == b.at { HOT } else { VIOLET };
        d.path(&line(&own.cycle(i), room, 1.), 1.2, ink);
    }
    // Where the one on show is, and the one that is marked.
    let (from, wide) = place(d, b.at, b.at);
    let foot = d.py(y + h - 4.);
    d.rect(from, foot, wide, 3., 0., HOT);
    if let Some(m) = b.mark {
        let (from, wide) = place(d, m, m);
        d.rect(from, d.py(y + 1.), wide, 3., 0., TEAL);
    }
}
fn name(d: &mut Draw<'_>, (x, y, ..): Area, text: &'static str, on: bool) {
    d.text(x + 8., y + 11., 9., text, if on { TEXT } else { DIM });
}
fn wave(d: &mut Draw<'_>, v: &View<'_>, b: &Bench, area: Area) {
    let on = b.face == Face::Wave;
    let f = ground(d, Part::Wave, area, on);
    let middle = d.py(f.y + f.h / 2.);
    for i in 0..=8 {
        let at = d.px(f.x + f.w * i as f32 / 8.);
        let ink = if i % 4 == 0 { GRID_BAR } else { GRID_BEAT };
        d.rect(at, f.y, d.unit().0, f.h, 0., ink);
    }
    d.rect(f.x, middle, f.w, d.unit().1, 0., LINE_HIGH);
    let Some(now) = v.studio.tables_wave() else {
        let (cx, cy) = (area.0 + area.2 / 2., area.1 + area.3 / 2.);
        let damaged = v.studio.tables_own().is_some();
        let (title, body) = match damaged {
            true => (v.studio.tables_point().unwrap_or_default(), ""),
            false => (
                say("A built-in table plays here").into(),
                "Draw, choose a table on the right, or begin with New",
            ),
        };
        let title = fit(d, &title, 13., area.2 - 20.);
        d.center(cx, cy - 12., 13., &title, TEXT);
        d.center(cx, cy + 12., 11., body, MID);
        name(d, area, "Wave", on);
        return;
    };
    let points = line(&now, (f.x, f.y, f.w, f.h), d.unit().0.max(0.5));
    let rest = middle;
    let mut shape = vec![(f.x, rest)];
    shape.extend(&points);
    shape.push((f.x + f.w, rest));
    d.glaze(&shape, VIOLET, 0.16);
    d.path(&points, 1.8, VIOLET);
    if on {
        let at = b.spot * now.len() / SPOTS;
        let x = f.x + f.w * at as f32 / (now.len() - 1).max(1) as f32;
        let y = f.y + f.h * (1. - now[at].clamp(-1., 1.)) / 2.;
        d.circle(x, y, 7., TEXT);
        d.circle(x, y, 5.5, INK);
        d.circle(x, y, 4., HOT);
    }
    name(d, area, "Wave", on);
}
fn bars(d: &mut Draw<'_>, v: &View<'_>, b: &Bench, area: Area, face: Face) {
    let on = b.face == face;
    let (part, title) = match face {
        Face::Level => (Part::Level, "Levels of harmonics"),
        _ => (Part::Phase, "Phases"),
    };
    let f = ground(d, part, area, on);
    let all = v.studio.tables_bars();
    let most = all.len().max(1) as f32;
    let (middle, foot) = (d.py(f.y + f.h / 2.), d.py(f.y + f.h));
    if face == Face::Phase {
        d.rect(f.x, middle, f.w, d.unit().1, 0., LINE_HIGH);
    }
    let gap = if f.w / most >= 4. { d.unit().0 } else { 0. };
    for (i, (level, phase)) in all.iter().enumerate() {
        let (from, to) = (
            d.px(f.x + f.w * i as f32 / most),
            d.px(f.x + f.w * (i + 1) as f32 / most),
        );
        let wide = (to - from - gap).max(d.unit().0);
        let keyed = i + 1 == b.bar;
        if keyed {
            d.rect(
                from,
                f.y,
                wide,
                foot - f.y,
                0.,
                if on { LIT } else { RAISED },
            );
        }
        if *level < 1e-5 {
            continue;
        }
        let ink = if keyed { HOT } else { VIOLET };
        if face == Face::Level {
            let top = d.py(f.y + f.h * (1. - tall(*level) as f32));
            let high = (foot - top).max(d.unit().1);
            d.rect(from, foot - high, wide, high, 0., ink);
        } else {
            // Up to half a turn later or earlier than a sine.
            let turn = if *phase > 0.5 { phase - 1. } else { *phase } as f32;
            let end = d.py(f.y + f.h * (0.5 - turn));
            let high = (end - middle).abs().max(d.unit().1);
            d.rect(from, end.min(middle), wide, high, 0., ink);
        }
    }
    name(d, area, title, on);
}
fn list(d: &mut Draw<'_>, v: &View<'_>, b: &Bench, (x, y, w, h): Area) {
    let sorts = Bench::sorts();
    let name = sorts.get(b.sort).copied().unwrap_or_default();
    stepper(d, v, (Do::Category(-1), Do::Category(1)), (x, y), w, name);
    let (top, room) = (y + 30., h - 30.);
    let all = v.studio.tables_list();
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
        let (picked, keys) = (at == b.pick, b.listing());
        let edge = if picked && keys { TEXT } else { RULE };
        let warm = heat(v, Action::Tables(part)) > 0.;
        d.bezel(cx, cy, cw, ch, 4., edge, if warm { RAISED } else { WELL });
        if picked && !keys {
            corners(d, (cx, cy, cw, ch), MID);
        }
        let own = !matches!(i.origin, Origin::Factory(_));
        let hue = if own { TEAL } else { VIOLET };
        let inner = (cx + 6., cy + 5., cw - 12., PICTURE - 7.);
        curves::picture(d, &i.facts.picture, inner, hue);
        let ink = if i.trouble.is_some() { DIM } else { TEXT };
        let text = fit(d, &i.about.name, 10., cw - 10.);
        d.center(cx + cw / 2., cy + ch - 10., 10., &text, ink);
        put(d, part, (cx, cy, wide - 1., CELL - 1.));
    }
    if all.is_empty() {
        let (cx, cy) = (x + w / 2., top + 40.);
        let title = match b.sort {
            1 => "None saved yet",
            _ => "No wavetables",
        };
        d.center(cx, cy, 12., title, TEXT);
        d.center(cx, cy + 18., 10., "Save keeps this one here", MID);
    }
    let tall = shown as f32 * CELL;
    browser::thumb(d, (x + w - 4., top, tall), first, shown, rows, b.listing());
}
pub(super) fn draw(d: &mut Draw<'_>, v: &View<'_>, w: f32, h: f32) {
    let Some(b) = v.desk.bench.as_ref().filter(|_| v.studio.milling()) else {
        return;
    };
    d.veil(0., 0., w, h, 90);
    put(d, Part::Back, (0., 0., w, h));
    let (pw, ph) = ((w - 32.).min(1120.), (h - FOOT - 24.).min(660.));
    let (x, y) = (d.px((w - pw) / 2.), d.py((h - FOOT - ph) / 2.));
    d.bezel(x - 1., y - 1., pw + 2., ph + 2., 9., INK, INK);
    d.bezel(x, y, pw, ph, 8., FRAME, PANEL);
    put(d, Part::Panel, (x, y, pw, ph));
    let side = (pw * 0.26).clamp(200., 270.).round();
    let (left, inner) = (x + 14., pw - 28.);
    let wide = inner - side - 12.;
    let mut right = x + pw - 14.;
    for (k, label) in [(Do::Close, "Close  Esc"), (Do::Save, "Save")] {
        let key = letter(v, k);
        right -= curves::wide(d, &key, label);
        let a = Action::Tables(Part::Do(k));
        curves::button(d, v, a, &key, (right, y + 9.), label, false);
        right -= 6.;
    }
    let own = v.studio.tables_own();
    let note = own.map_or(say("Built in").into(), |o| {
        let cycles = lang::count(o.cycles(), "cycle");
        told!("{name}   •   {cycles} of {size} samples", name = o.name, cycles, size = o.size())
    });
    let title = fit_bold(d, &b.title, 13., (right - left) * 0.5);
    d.bold(left, y + 20., 13., &title, TEXT);
    let used = d.measure_bold(&title, 13.);
    let note = fit(d, &note, 11., right - left - used - 24.);
    d.text(left + used + 12., y + 20., 11., &note, DIM);

    let groups = buttons(v, b);
    let (places, rows) = flow(d, v, &groups, wide);
    let foot = 26. + rows as f32 * ROW + 6.;
    let top = y + 40.;
    // The row of cycles, the wave, and the bars below it.
    let room = ph - 40. - foot;
    let row = 48f32.min(room * 0.15);
    let high = room - row - 18.;
    let heights = [high * 0.48, high * 0.3, high * 0.22];
    strip(d, v, b, (left, top, wide, row));
    let mut at = d.py(top + row + 6.);
    wave(d, v, b, (left, at, wide, heights[0]));
    at = d.py(at + heights[0] + 6.);
    bars(d, v, b, (left, at, wide, heights[1]), Face::Level);
    at = d.py(at + heights[1] + 6.);
    bars(d, v, b, (left, at, wide, heights[2]), Face::Phase);
    let ty = y + ph - foot + 8.;
    let say = v.studio.tables_point().unwrap_or_default();
    let say = fit(d, &say, 11., wide);
    d.text(left, ty + 6., 11., &say, MID);
    for (i, (bx, row)) in groups.iter().flatten().zip(places) {
        let at = (left + bx, ty + 18. + row as f32 * ROW);
        match i {
            Item::Press(k, label, lit) => {
                let (key, a) = (letter(v, *k), Action::Tables(Part::Do(*k)));
                curves::button(d, v, a, &key, at, label, *lit);
            }
            Item::Step(less, more, w, text) => stepper(d, v, (*less, *more), at, *w, text),
        }
    }
    let lx = left + wide + 12.;
    list(d, v, b, (lx, top, side, ph - 40. - 12.));
}
