// SPDX-License-Identifier: GPL-3.0-or-later
//! The start page: templates and copies as cards, and all projects as a list.
//! Its state is in `studio/start.rs`.
use super::*;
use crate::{
    session::{
        catalog::{Found, Order},
        library::day,
    },
    studio::{
        comment,
        projects::ago,
        start::{length, At, Key, Part},
    },
};

pub(super) fn describe(part: Part) -> &'static str {
    match part {
        Part::Panel => "Everything that you can begin with",
        Part::Field => "Type to search names, folders and comments",
        Part::New(0) => "Start an empty project",
        Part::New(_) => "Start a new project from this template",
        Part::Copy(_) => "Open this copy in a tab of its own. Your files stay as they are",
        Part::Row(_) => "Open this project. A right click only chooses it",
        _ => "Use this control",
    }
}

const ROW: f32 = 30.;
const CARD: f32 = 148.;
const CARD_HIGH: f32 = 40.;
const COPY: f32 = 186.;
/// Buttons at the end of a row.
const TOOLS: [(&str, f32); 3] = [("Inside", 46.), ("Folder", 48.), ("Remove", 54.)];

/// Where the columns of the list begin, from the left edge. The comment takes
/// what is left.
struct Columns {
    name: f32,
    folder: f32,
    date: f32,
    length: f32,
    tempo: f32,
    tracks: f32,
    comment: f32,
    tools: f32,
}
impl Columns {
    fn new(x: f32, w: f32) -> Self {
        let tools = x + w - TOOLS.iter().map(|t| t.1 + 4.).sum::<f32>() - 8.;
        // Names, folders and comments share what the numbers leave.
        let fixed = 84. + 62. + 96. + 52.;
        let room = tools - x - 30. - fixed;
        let name = x + 30.;
        let folder = name + room * 0.36;
        let date = folder + room * 0.3;
        let length = date + 84.;
        let tempo = length + 62.;
        let tracks = tempo + 96.;
        Self {
            name,
            folder,
            date,
            length,
            tempo,
            tracks,
            comment: tracks + 52.,
            tools,
        }
    }
}

pub(super) fn draw(d: &mut Draw<'_>, v: &View<'_>, w: f32, y: f32, h: f32) {
    let s = &v.studio.front;
    let keys = v.studio.starting();
    d.hit(Action::Start(Part::Panel), 0., y, w, h);
    let (x, width) = (14., w - 28.);
    let mut at = y + 10.;
    head(d, v, x, at, width, keys);
    at += 40.;

    d.bold(x, at + 7., 11., "New project", TEXT);
    let focus = |f: fn(usize) -> At, n: usize| keys && s.at == Some(f(n));
    let names = std::iter::once("Empty").chain(s.cards.iter().map(String::as_str));
    let here = match s.at {
        Some(At::New(n)) => n,
        _ => 0,
    };
    let fits = ((width + 8.) / (CARD + 8.)).floor().max(1.) as usize;
    let first = (here + 1).saturating_sub(fits);
    for (k, (n, name)) in names.enumerate().skip(first).take(fits).enumerate() {
        let a = Action::Start(Part::New(n as u16));
        let cx = d.px(x + k as f32 * (CARD + 8.));
        card(d, v, a, (cx, at + 18., CARD, CARD_HIGH), focus(At::New, n));
        let title = fit(d, known(name), 11., CARD - 20.);
        d.text(cx + 10., at + 18. + 13., 11., &title, TEXT);
        let own = v.studio.stock.named(name).filter(|_| n > 0);
        let about = match own.map(|t| t.about.text.as_str()) {
            _ if n == 0 => lang::Name::Word("No tracks"),
            Some("") | None => lang::Name::Word("Template"),
            Some(text) => lang::Name::Own(text),
        };
        let about = fit(d, about, 9., CARD - 20.);
        d.text(cx + 10., at + 18. + 28., 9., &about, MID);
    }
    more(d, x + width, at + 7., s.cards.len() + 1, fits);
    at += 18. + CARD_HIGH + 12.;

    if !s.copies.is_empty() {
        d.bold(x, at + 7., 11., "Recovery copies", TEXT);
        let after = d.measure_bold("Recovery copies", 11.) + 12.;
        let about =
            "Work that was not saved. The program kept it, and opening it leaves your files alone";
        let about = fit(d, about, 11., width - after - 80.);
        d.text(x + after, at + 7., 11., &about, MID);
        let here = match s.at {
            Some(At::Copy(n)) => n,
            _ => 0,
        };
        let fits = ((width + 8.) / (COPY + 8.)).floor().max(1.) as usize;
        let first = (here + 1).saturating_sub(fits);
        for (k, (n, c)) in s
            .copies
            .iter()
            .enumerate()
            .skip(first)
            .take(fits)
            .enumerate()
        {
            let a = Action::Start(Part::Copy(n as u16));
            let cx = d.px(x + k as f32 * (COPY + 8.));
            card(d, v, a, (cx, at + 18., COPY, CARD_HIGH), focus(At::Copy, n));
            d.rect(cx + 1., at + 23., 3., CARD_HIGH - 10., 0., AMBER);
            let title = fit(d, &c.title, 11., COPY - 24.);
            d.text(cx + 12., at + 18. + 13., 11., &title, TEXT);
            d.text(
                cx + 12.,
                at + 18. + 28.,
                9.,
                &told!("Kept {ago}", ago = ago(c.time)),
                MID,
            );
        }
        more(d, x + width, at + 7., s.copies.len(), fits);
        at += 18. + CARD_HIGH + 12.;
    }
    projects(d, v, (x, at, width, y + h - at - 6.), keys);
}
/// Says how many cards there are if not all of them fit.
fn more(d: &mut Draw<'_>, right: f32, y: f32, count: usize, fits: usize) {
    if count > fits {
        d.right(right, y, 10., &told!("{fits} of {count}", fits, count), DIM);
    }
}
fn card(d: &mut Draw<'_>, v: &View<'_>, a: Action, at: (f32, f32, f32, f32), on: bool) {
    let (x, y, w, h) = at;
    if on {
        d.rect(x - 2., y - 2., w + 4., h + 4., 6., TEXT);
        d.rect(x - 0.5, y - 0.5, w + 1., h + 1., 5., INK);
    }
    let hot = heat(v, a);
    d.bezel(x, y, w, h, 4., EDGE, mix(RAISED, LIFT, hot * 0.12));
    d.hit(a, x, y, w, h);
}
/// A small button. Returns its left edge.
fn small(d: &mut Draw<'_>, v: &View<'_>, k: Key, right: f32, y: f32, label: impl Show) -> f32 {
    let label = &label.said();
    let w = d.measure(label, 11.) + 18.;
    let (x, a) = (d.px(right - w), Action::Start(Part::Do(k)));
    key(d, x, y, w, 25., false, LIT, heat(v, a));
    d.center(x + w / 2., y + 13., 11., label, TEXT);
    d.hit(a, x, y, w, 26.);
    x - 6.
}
/// The search, and what concerns the whole list.
fn head(d: &mut Draw<'_>, v: &View<'_>, x: f32, y: f32, w: f32, keys: bool) {
    let s = &v.studio.front;
    let mut right = x + w;
    right = small(d, v, Key::Close, right, y, "Back to project");
    right = small(d, v, Key::AddFolder, right, y, "Add folder");
    right = small(d, v, Key::Templates, right, y, "Templates");
    if v.studio.start_hidden() > 0 {
        let label = told!("List {list} removed", list = v.studio.start_hidden());
        right = small(d, v, Key::Restore, right, y, &label);
    }
    let order = match v.studio.start_order() {
        Order::Date => "Latest first",
        Order::Name => "By name",
    };
    right = small(d, v, Key::Sort, right, y, order);
    right = small(d, v, Key::Again, right, y, "Look again");
    let fw = (right - x - 6.).min(420.);
    browser::field(
        d,
        x,
        y,
        fw,
        26.,
        &s.text,
        "Search projects, folders and comments",
        keys,
    );
    d.hit(Action::Start(Part::Field), x, y, fw, 26.);
}

fn projects(d: &mut Draw<'_>, v: &View<'_>, at: (f32, f32, f32, f32), keys: bool) {
    let s = &v.studio.front;
    let (x, y, w, h) = at;
    let c = Columns::new(x, w);
    let shown = ((h - 38.) / ROW).max(1.) as usize;
    s.see(shown);
    let title = match (s.rows.len(), s.known) {
        (n, all) if n == all => told!("Projects   {all}", all),
        (n, all) => told!("Projects   {n} of {all}", n, all),
    };
    d.bold(x, y + 7., 11., &title, TEXT);
    let after = x + d.measure_bold(&title, 11.) + 14.;
    let (note, ink) = match s.trouble() {
        _ if s.busy() => (say("Looking for more…").to_string(), MID),
        Some(why) => (why, HOT),
        None => (String::new(), MID),
    };
    let note = fit(d, &note, 11., x + w - after);
    d.text(after, y + 7., 11., &note, ink);

    let top = y + 34.;
    for (at, right, label) in [
        (c.name, false, "Name"),
        (c.folder, false, "Folder"),
        (c.date, false, "Changed"),
        (c.length + 46., true, "Length"),
        (c.tempo + 82., true, "Tempo"),
        (c.tracks + 40., true, "Tracks"),
        (c.comment, false, "Comment"),
    ] {
        match right {
            true => d.right(at, y + 25., 10., label, DIM),
            false => d.text(at, y + 25., 10., label, DIM),
        }
    }
    d.rect(x, top - 2., w, 1., 0., RULE);
    if s.rows.is_empty() {
        let text = match (s.busy(), s.text.is_empty()) {
            (true, _) => "Looking for projects…",
            (_, true) => "No project was saved yet. “Add folder” looks for them somewhere else",
            _ => "Nothing fits. Try fewer letters, or part of another word",
        };
        d.text(x, top + 20., 12., text, MID);
        return;
    }
    for (n, f) in s.rows.iter().skip(s.top).take(shown).enumerate() {
        let on = s.at == Some(At::Row(s.top + n));
        row(d, v, &c, (x, top + n as f32 * ROW, w - 8.), n, f, on, keys);
        if s.pinned > 0 && s.top + n + 1 == s.pinned && s.rows.len() > s.pinned {
            // Below the last one that is pinned.
            d.rect(x, top + (n + 1) as f32 * ROW - 1., w - 8., 1., 0., RULE);
        }
    }
    let count = s.rows.len();
    if count > shown {
        let high = shown as f32 * ROW;
        let size = (high * shown as f32 / count as f32).max(24.);
        let from = (high - size) * s.top as f32 / (count - shown) as f32;
        d.rect(x + w - 4., top, 4., high, 2., WELL);
        d.rect(x + w - 4., top + from, 4., size, 2., FAINT);
    }
}
#[allow(clippy::too_many_arguments)]
fn row(
    d: &mut Draw<'_>,
    v: &View<'_>,
    c: &Columns,
    (x, y, w): (f32, f32, f32),
    n: usize,
    f: &Found,
    on: bool,
    keys: bool,
) {
    let (a, h) = (Action::Start(Part::Row(n as u16)), ROW - 2.);
    if on {
        d.bezel(x, y, w, h, 4., mix(RED, INK, 0.35), TINT);
        if keys {
            d.rect(x + 1., y + 5., 3., h - 10., 1., RED);
        }
    } else if heat(v, a) > 0. {
        d.rect(x, y, w, h, 4., RAISED);
    }
    d.hit(a, x, y, w, h);
    let cy = y + h / 2.;
    // A pin: a head with a needle. It is filled once the project is pinned.
    let (p, pinned) = (Action::Start(Part::Pin(n as u16)), v.studio.start_pinned(f));
    let ink = match (pinned, heat(v, p) > 0.) {
        (true, _) => RED,
        (_, true) => TEXT,
        _ => FAINT,
    };
    let px = d.px(x + 16.);
    d.circle(px, cy - 3., 4.5, ink);
    if !pinned {
        let face = if on { TINT } else { BASE };
        d.circle(px, cy - 3., 3., face);
    }
    d.line(px, cy + 1.5, px, cy + 7., 1.5, ink);
    d.hit(p, x + 4., y, 24., h);

    let mut name = f.name();
    let open = v.studio.start_is_open(f);
    let room = c.folder - c.name - 10. - if open { 40. } else { 0. };
    name = fit_bold(d, &name, 12., room);
    d.bold(c.name, cy, 12., &name, if f.gone { MID } else { TEXT });
    if open {
        let nx = c.name + d.measure_bold(&name, 12.) + 8.;
        d.text(nx, cy + 0.5, 10., "Open", HOT);
    }
    let folder = short(d, &f.folder().to_string_lossy(), c.date - c.folder - 10.);
    d.text(c.folder, cy, 11., &folder, MID);

    let mut end = c.tools;
    for (k, (label, bw)) in TOOLS.iter().enumerate() {
        let part = match k {
            0 => Part::Inside(n as u16),
            1 => Part::Folder(n as u16),
            _ => Part::Remove(n as u16),
        };
        text_button(d, v, part, (end, y, *bw, h), label, on);
        end += bw + 4.;
    }
    if f.gone {
        d.text(c.date, cy, 11., "Moved, renamed or deleted", HOT);
        let bx = c.date + d.measure("Moved, renamed or deleted", 11.) + 12.;
        let label = "Find it";
        let bw = d.measure(label, 11.) + 18.;
        let a = Action::Start(Part::Find(n as u16));
        key(d, bx, y + 3., bw, h - 7., false, LIT, heat(v, a));
        d.center(bx + bw / 2., cy, 11., label, TEXT);
        d.hit(a, bx, y + 1., bw, h - 2.);
        return;
    }
    d.text(c.date, cy, 11., day(f.stamp.0 / 1_000_000_000), MID);
    let Some(g) = &f.seen else {
        let why = fit(d, &f.trouble, 11., c.tools - c.length - 16.);
        d.text(c.length + 8., cy, 11., &why, HOT);
        return;
    };
    d.right(c.length + 46., cy, 11., length(g.frames), TEXT);
    let bpm = (g.bpm().f64() * 100.).round() / 100.;
    let tempo = match g.moves {
        true => told!("from {bpm} BPM", bpm),
        false => told!("{bpm} BPM", bpm),
    };
    d.right(c.tempo + 82., cy, 11., &tempo, TEXT);
    d.right(c.tracks + 40., cy, 11., g.tracks.to_string(), TEXT);
    let mut said = comment::brief(&g.comment).to_string();
    if said.is_empty() && g.title != f.name() {
        said = g.title.clone();
    }
    if let Some(rate) = g.rate_name() {
        said = match said.is_empty() {
            true => rate,
            false => told!("{rate}  •  {said}", rate, said),
        };
    }
    let said = fit(d, &said, 11., c.tools - c.comment - 12.);
    d.text(c.comment, cy, 11., &said, MID);
}
/// Words that act like a button once the pointer is on them.
fn text_button(
    d: &mut Draw<'_>,
    v: &View<'_>,
    part: Part,
    (x, y, w, h): (f32, f32, f32, f32),
    label: impl Show,
    on: bool,
) {
    let label = &label.said();
    let a = Action::Start(part);
    let hot = heat(v, a);
    if hot > 0. {
        key(d, x, y + 3., w, h - 7., false, LIT, hot);
    }
    let ink = match (hot > 0., on) {
        (true, _) => TEXT,
        (_, true) => MID,
        _ => DIM,
    };
    d.center(x + w / 2., y + h / 2., 10., label, ink);
    d.hit(a, x, y, w, h);
}
/// The end of a path says more than its beginning.
fn short(d: &Draw<'_>, path: &str, room: f32) -> String {
    if d.measure(own(path), 11.) <= room {
        return path.into();
    }
    let mut rest = path;
    while let Some((_, after)) = rest.trim_start_matches('/').split_once('/') {
        rest = after;
        let text = format!("…/{rest}");
        if d.measure(&text, 11.) <= room {
            return text;
        }
    }
    fit(d, own(rest), 11., room)
}
