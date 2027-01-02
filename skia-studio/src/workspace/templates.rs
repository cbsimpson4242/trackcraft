// SPDX-License-Identifier: GPL-3.0-or-later
//! The page of templates: a card for each with a picture of its tracks, and
//! what was deleted at the right. Its state is in `studio/templates.rs`.
use super::{rows::NEUTRAL, *};
use crate::{
    session::catalog::{shelf::Template, usual::Kind, Sketch, Sort},
    studio::{
        start::length,
        templates::{At, Key, Part},
    },
};

pub(super) fn describe(part: Part) -> &'static str {
    match part {
        Part::Panel => "What new projects can begin with",
        Part::Field => "Type to search names, descriptions and tags",
        Part::Card(_) => "Choose this template. Another click starts a project from it",
        Part::Usual(_) => "What new ones begin like. Another click adds one to the project",
        Part::Plain(_) => "Let new ones be plain again",
        Part::Gone(_) => "This template was deleted. Its button brings it back",
        _ => "Use this control",
    }
}
const CARD: f32 = 196.;
const HIGH: f32 = 156.;
const PICTURE: f32 = 84.;
const GAP: f32 = 10.;
const SIDE: f32 = 268.;
const ROW: f32 = 28.;
/// A row with two lines, and all of them with their title.
const WIDE: f32 = 38.;
const USUAL: f32 = 28. + 4. * WIDE + 14.;

pub(super) fn draw(d: &mut Draw<'_>, v: &View<'_>, w: f32, y: f32, h: f32) {
    let s = &v.studio.stock;
    let keys = v.studio.stocking();
    d.hit(Action::Stock(Part::Panel), 0., y, w, h);
    let (x, width) = (14., w - 28.);
    let top = y + 10.;
    let mut right = x + width;
    right = small(d, v, Key::Close, right, top, "Back to project", true);
    right = small(
        d,
        v,
        Key::Save,
        right,
        top,
        "Save this project as template",
        true,
    );
    let fw = (right - x - 6.).min(420.);
    let hint = "Search names, descriptions and tags";
    browser::field(d, x, top, fw, 26., &s.text, hint, keys);
    d.hit(Action::Stock(Part::Field), x, top, fw, 26.);

    let side = d.px(x + width - SIDE);
    let left = side - 18. - x;
    cards(d, v, (x, top + 40., left, y + h - top - 46.), keys);
    d.rect(side - 10., top + 40., 1., y + h - top - 52., 0., RULE);
    usual(d, v, (side, top + 40., SIDE), keys);
    let below = top + 40. + USUAL;
    trash(d, v, (side, below, SIDE, y + h - below - 6.), keys);
}
/// What new tracks begin like, one row for each kind.
fn usual(d: &mut Draw<'_>, v: &View<'_>, (x, y, w): (f32, f32, f32), keys: bool) {
    let s = &v.studio.stock;
    d.bold(x, y + 13., 11., "New tracks begin like", TEXT);
    for (k, kind) in Kind::ALL.into_iter().enumerate() {
        let ry = y + 28. + k as f32 * WIDE;
        let (a, on) = (Action::Stock(Part::Usual(k as u8)), s.at == At::Usual(k));
        row(d, v, a, (x, ry, w, WIDE - 2.), on, keys);
        d.text(x + 10., ry + 11., 10., kind.name(), MID);
        let t = s.usual(k);
        let bw = d.measure("Make plain", 10.) + 16.;
        let (text, ink) = match t.map(|t| (&t.sketch, &t.trouble)) {
            None => (say("Plain").to_string(), DIM),
            Some((None, why)) => (why.clone(), HOT),
            Some((Some(s), _)) => {
                let first = s.lines.first().map_or(String::new(), |l| l.name.clone());
                let more = s.lines.len().saturating_sub(1);
                match kind {
                    Kind::Folder if more > 0 => (told!("{first}, with {more} in it", first, more), TEXT),
                    _ => (first.to_string(), TEXT),
                }
            }
        };
        let text = fit(d, &text, 11., w - bw - 24.);
        d.text(x + 10., ry + 27., 11., &text, ink);
        if t.is_some() {
            let b = Action::Stock(Part::Plain(k as u8));
            let bx = d.px(x + w - bw - 4.);
            key(d, bx, ry + 8., bw, 20., false, LIT, heat(v, b));
            d.center(bx + bw / 2., ry + 18., 10., "Make plain", TEXT);
            d.hit(b, bx, ry, bw, WIDE - 2.);
        }
    }
}
fn row(
    d: &mut Draw<'_>,
    v: &View<'_>,
    a: Action,
    (x, y, w, h): (f32, f32, f32, f32),
    on: bool,
    keys: bool,
) {
    if on {
        d.bezel(x, y, w, h, 4., mix(RED, INK, 0.35), TINT);
        if keys {
            d.rect(x + 1., y + 5., 3., h - 10., 1., RED);
        }
    } else if heat(v, a) > 0. {
        d.rect(x, y, w, h, 4., RAISED);
    }
    d.hit(a, x, y, w, h);
}
/// A button. Returns its left edge.
fn small(
    d: &mut Draw<'_>,
    v: &View<'_>,
    k: Key,
    right: f32,
    y: f32,
    label: impl Show,
    can: bool,
) -> f32 {
    let label = &label.said();
    let w = d.measure(label, 11.) + 18.;
    let (x, a) = (d.px(right - w), Action::Stock(Part::Do(k)));
    key(
        d,
        x,
        y,
        w,
        25.,
        false,
        LIT,
        if can { heat(v, a) } else { 0. },
    );
    let ink = if can { TEXT } else { FAINT };
    d.center(x + w / 2., y + 13., 11., label, ink);
    d.hit(a, x, y, w, 26.);
    x - 6.
}
fn cards(d: &mut Draw<'_>, v: &View<'_>, (x, y, w, h): (f32, f32, f32, f32), keys: bool) {
    let s = &v.studio.stock;
    let title = match (s.cards.len(), s.known()) {
        (n, all) if n == all => told!("Templates   {all}", all),
        (n, all) => told!("Templates   {n} of {all}", n, all),
    };
    d.bold(x, y + 13., 11., &title, TEXT);
    // What can be done with the chosen one, beside the title.
    let chosen = matches!(s.at, At::Card(n) if n > 0);
    let any = matches!(s.at, At::Card(_));
    let mut right = x + w;
    for (k, label, can) in [
        (Key::Discard, "Delete", chosen),
        (Key::Copy, "Duplicate", chosen),
        (Key::Edit, "Describe", chosen),
        (Key::Base, "Start new projects with it", any),
        (Key::Use, "New project", any),
    ] {
        right = small(d, v, k, right, y, label, can);
    }
    let (top, room) = (y + 38., h - 38.);
    let across = ((w + GAP) / (CARD + GAP)).floor().max(1.);
    let cw = ((w + GAP) / across - GAP).floor();
    let rows = ((room + GAP) / (HIGH + GAP)).floor().max(1.);
    s.see(across as usize, rows as usize, trash_rows(h - USUAL));
    let (across, rows) = (across as usize, rows as usize);
    let first = s.top * across;
    let all = std::iter::once(None).chain(s.cards.iter().map(Some));
    for (k, (n, t)) in all.enumerate().skip(first).take(across * rows).enumerate() {
        let cx = d.px(x + (k % across) as f32 * (cw + GAP));
        let cy = d.py(top + (k / across) as f32 * (HIGH + GAP));
        let on = s.at == At::Card(n);
        card(d, v, (k, t.map(|t| &**t)), (cx, cy, cw), (on, on && keys));
    }
    if s.cards.is_empty() {
        let text = match (s.stock_reads(), s.known()) {
            (true, 0) => "Reading the templates…",
            (_, 0) => "Nothing was kept as a template yet. “Save this project as template” makes the first one",
            _ => "Nothing fits. Try fewer letters",
        };
        let from = x + cw + GAP + 4.;
        for (n, l) in palette::wrap(d, text, 12., x + w - from).iter().enumerate() {
            d.text(from, top + 14. + n as f32 * 18., 12., l, MID);
        }
    }
    let lines = (s.cards.len() + 1).div_ceil(across);
    if lines > rows {
        let high = rows as f32 * (HIGH + GAP) - GAP;
        let size = (high * rows as f32 / lines as f32).max(24.);
        let from = (high - size) * s.top as f32 / (lines - rows) as f32;
        d.rect(x + w + 3., top, 4., high, 2., WELL);
        d.rect(x + w + 3., top + from, 4., size, 2., FAINT);
    }
}
fn card(
    d: &mut Draw<'_>,
    v: &View<'_>,
    (k, t): (usize, Option<&Template>),
    (x, y, w): (f32, f32, f32),
    (on, keys): (bool, bool),
) {
    let a = Action::Stock(Part::Card(k as u16));
    if keys {
        d.rect(x - 2., y - 2., w + 4., HIGH + 4., 6., TEXT);
        d.rect(x - 0.5, y - 0.5, w + 1., HIGH + 1., 5., INK);
    }
    let face = if on {
        TINT
    } else {
        mix(RAISED, LIFT, heat(v, a) * 0.12)
    };
    let edge = if on { mix(RED, INK, 0.35) } else { EDGE };
    d.bezel(x, y, w, HIGH, 4., edge, face);
    let (px, py, pw) = (x + 6., y + 6., w - 12.);
    d.rect(px, py, pw, PICTURE, 2., WELL);
    let room = w - 20.;
    let left = x + 10.;
    let name = t.map_or(lang::Name::Word("Empty project"), |t| lang::Name::Own(&t.name));
    match t {
        None => d.center(px + pw / 2., py + PICTURE / 2., 11., "No tracks", DIM),
        Some(t) => match &t.sketch {
            Some(s) => picture(d, s, (px, py, pw, PICTURE)),
            None => {
                let why = palette::wrap(d, &t.trouble, 10., pw - 16.);
                for (n, l) in why.iter().take(4).enumerate() {
                    d.text(px + 8., py + 14. + n as f32 * 14., 10., l, HOT);
                }
            }
        },
    }
    let ty = y + 6. + PICTURE + 14.;
    let own = v.studio.template_base();
    let begins = own == t.map(|t| t.name.as_str());
    let title = fit_bold(d, name, 12., room - if begins { 16. } else { 0. });
    d.bold(left, ty, 12., &title, TEXT);
    if begins {
        // The one that new projects begin with.
        d.circle(x + w - 15., ty, 4., RED);
    }
    let told = match t {
        None => "",
        Some(t) => &t.about.text,
    };
    let counts = t.and_then(|t| t.sketch.as_ref()).map(counts);
    let line = match told {
        "" => counts.clone().unwrap_or_default(),
        text => text.to_string(),
    };
    let line = fit(d, &line, 10., room);
    d.text(left, ty + 18., 10., &line, MID);
    let tags = t.map(|t| t.about.tags.join("  ")).unwrap_or_default();
    let (last, ink) = match (begins, tags.is_empty()) {
        (true, _) => (say("New projects start here").to_string(), HOT),
        (_, false) => (tags, DIM),
        _ if told.is_empty() => (String::new(), DIM),
        _ => (counts.unwrap_or_default(), DIM),
    };
    let last = fit(d, &last, 10., room);
    d.text(left, ty + 34., 10., &last, ink);
    d.hit(a, x, y, w, HIGH);
}
/// How much there is in a project, in few words.
pub fn counts(s: &Sketch) -> String {
    let some = |n: usize, one: &'static str| match n {
        0 => None,
        n => Some(match one {
            "bus" => counted!(n, "{n} bus", "{n} buses"),
            _ => lang::count(n, one),
        }),
    };
    let mut all: Vec<String> = [
        some(s.glance.tracks, "track"),
        some(s.folders, "folder"),
        some(s.buses, "bus"),
    ]
    .into_iter()
    .flatten()
    .collect();
    if s.glance.frames > 0 {
        all.push(length(s.glance.frames));
    }
    all.extend(s.glance.rate_name());
    match all.is_empty() {
        true => say("No tracks").into(),
        false => all.join("  •  "),
    }
}
/// A small picture of the track list, made from what is in the file: a line for
/// each track in its colour, moved in below its folders, and its clips.
pub(super) fn picture(d: &mut Draw<'_>, s: &Sketch, (x, y, w, h): (f32, f32, f32, f32)) {
    if s.lines.is_empty() {
        return d.center(x + w / 2., y + h / 2., 11., "No tracks", DIM);
    }
    const LINE: f32 = 9.;
    let shown = s.lines.len().min(((h - 8.) / LINE) as usize);
    let names = (w * 0.42).min(110.);
    d.clip(x, y, w, h);
    for (n, l) in s.lines.iter().take(shown).enumerate() {
        let at = y + 4. + n as f32 * LINE;
        let ink = match l.sort {
            Sort::Bus => NEUTRAL,
            Sort::Folder if l.color.0 == 0 => NEUTRAL,
            _ => tint(l.color.0, l.color.1),
        };
        let inner = l.depth.min(4) as f32 * 5.;
        d.rect(x + 5. + inner, at + 1., 3., LINE - 2., 0., ink);
        let name = fit(d, &l.name, 7., names - inner - 14.);
        let tone = if l.sort == Sort::Folder { TEXT } else { MID };
        d.text(x + 11. + inner, at + LINE / 2., 7., &name, tone);
        let (from, room) = (x + names, w - names - 5.);
        if l.sort == Sort::Bus {
            // A bus has no clips. A line stands for it.
            d.rect(from, at + LINE / 2., room, 1., 0., RULE);
            continue;
        }
        d.rect(from, at + 1., room, LINE - 2., 0., RAISED);
        for (a, b) in &l.clips {
            let cw = ((b - a) * room).max(2.);
            let cx = (from + a * room).min(from + room - 2.);
            let high = if l.sort == Sort::Notes { 3. } else { LINE - 4. };
            d.rect(cx, at + (LINE - high) / 2., cw - 0.5, high, 0., ink);
        }
    }
    d.restore();
    if s.lines.len() > shown {
        d.right(x + w - 4., y + h - 6., 7., "…", MID);
    }
}
fn trash_rows(h: f32) -> usize {
    ((h - 56.) / ROW).max(1.) as usize
}
fn trash(d: &mut Draw<'_>, v: &View<'_>, (x, y, w, h): (f32, f32, f32, f32), keys: bool) {
    let s = &v.studio.stock;
    let title = told!("Trash   {gone}", gone = s.gone.len());
    d.bold(x, y + 13., 11., &title, TEXT);
    if !s.gone.is_empty() {
        small(d, v, Key::Empty, x + w, y, "Empty trash", true);
    }
    let about = match s.gone.is_empty() {
        true => "Deleted templates wait here",
        false => "They stay until you empty the trash",
    };
    d.text(x, y + 34., 10., about, MID);
    let top = y + 48.;
    for (k, (n, t)) in s
        .gone
        .iter()
        .enumerate()
        .skip(s.under)
        .take(trash_rows(h))
        .enumerate()
    {
        let ry = top + k as f32 * ROW;
        let (a, on) = (Action::Stock(Part::Gone(k as u16)), s.at == At::Gone(n));
        row(d, v, a, (x, ry, w, ROW - 2.), on, keys);
        let label = "Bring back";
        let bw = d.measure(label, 10.) + 16.;
        let name = fit(d, &t.name, 11., w - bw - 24.);
        d.text(x + 10., ry + 13., 11., &name, TEXT);
        let b = Action::Stock(Part::Restore(k as u16));
        let bx = d.px(x + w - bw - 4.);
        key(d, bx, ry + 3., bw, ROW - 9., false, LIT, heat(v, b));
        d.center(bx + bw / 2., ry + 13., 10., label, TEXT);
        d.hit(b, bx, ry, bw, ROW - 2.);
    }
}
