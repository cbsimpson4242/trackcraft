// SPDX-License-Identifier: GPL-3.0-or-later
//! Drawing for the command palette, the shortcuts page and the card that
//! explains a control. Their state lives in `studio/palette.rs`.
use super::*;
use crate::{
    bridge::Spot,
    studio::{
        commands::{explain, registry, Help},
        keymap::{locked, Chord},
        lists::Scope,
        palette::{Editor, Mode, Palette, BUTTONS},
    },
};

const HEADER: f32 = 52.;
const FOOTER: f32 = 28.;
const LINE: f32 = 38.;
const LIST: f32 = 34.;
/// The pin at the end of a row, as wide as a finger needs it.
const PIN: f32 = room::LEAST;
/// Title and search field, then buttons and the message line.
const ABOVE: f32 = 86.;
const BELOW: f32 = 76.;
const COLUMN: f32 = 188.;
/// A row of the categories, and where the first of them is.
const SHELF: f32 = 22.;
const UNDER: f32 = 42.;
const LEAST: f32 = 560.;

fn palette_height(h: f32) -> f32 {
    (h - 96.).min(HEADER + FOOTER + 13. * LINE + 8.)
}
fn editor_height(h: f32) -> f32 {
    (h - 48.).min(800.)
}
/// Before the first drawing nobody knows how high the window is.
fn known(h: f32) -> f32 {
    if h < 300. {
        LEAST
    } else {
        h
    }
}
/// Rows of the palette in view in a window this high.
pub fn palette_rows(h: f32) -> usize {
    let h = palette_height(known(h));
    ((h - HEADER - FOOTER - 8.) / LINE).max(1.) as usize
}
pub fn editor_rows(h: f32) -> usize {
    let h = editor_height(known(h));
    ((h - ABOVE - BELOW) / LIST).max(1.) as usize
}
/// Categories of the shortcuts page in view at once.
pub fn editor_shelf(h: f32) -> usize {
    let h = editor_height(known(h));
    ((h - UNDER - BELOW - 6.) / SHELF).max(1.) as usize
}

/// Everything above the workspace, drawn last so its hits come first.
pub(super) fn draw(d: &mut Draw<'_>, v: &View<'_>, w: f32, h: f32) {
    if let Some(p) = &v.desk.palette {
        cover(d, w, h);
        palette(d, v, p, w, h);
    } else if let Some(e) = &v.desk.editor {
        cover(d, w, h);
        editor(d, v, e, w, h);
    } else if v.desk.explain || v.studio.touch_asks() {
        card(d, v, w, h);
    }
}
fn cover(d: &mut Draw<'_>, w: f32, h: f32) {
    d.veil(0., 0., w, h, 150);
    d.hit(Action::Overlay(Spot::Backdrop), 0., 0., w, h);
}
fn panel(d: &mut Draw<'_>, x: f32, y: f32, w: f32, h: f32) {
    d.bezel(x - 1., y - 1., w + 2., h + 2., 9., INK, INK);
    d.bezel(x, y, w, h, 8., FRAME, PANEL);
    d.hit(Action::Overlay(Spot::Panel), x, y, w, h);
}
/// Key caps, right-aligned. Returns the left edge.
pub(super) fn caps(d: &mut Draw<'_>, keys: &[String], right: f32, y: f32, ink: u32) -> f32 {
    let mut x = right;
    for key in keys.iter().rev() {
        let w = (d.measure(key, 10.) + 12.).max(20.);
        x -= w;
        d.bezel(x, y, w, 18., 3., FAINT, WELL);
        d.center(x + w / 2., y + 9., 10., key, ink);
        x -= 4.;
    }
    if keys.is_empty() {
        right
    } else {
        x + 4.
    }
}
/// Search field with a caret at the end of the text.
#[allow(clippy::too_many_arguments)]
pub(super) fn field(
    d: &mut Draw<'_>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    text: &str,
    empty: &str,
    on: bool,
) {
    d.bezel(x, y, w, h, 4., if on { MID } else { EDGE }, WELL);
    let cy = y + h / 2.;
    d.arc(x + 15., cy - 1., 4.5, 0., 360., 1.5, DIM);
    d.line(x + 18.5, cy + 2.5, x + 22., cy + 6., 1.5, DIM);
    let left = x + 32.;
    let room = w - 44.;
    // The end being typed stays in view.
    let mut shown: String = text.into();
    while d.measure(&shown, 13.) > room && !shown.is_empty() {
        shown.remove(0);
    }
    if text.is_empty() {
        let empty = fit(d, lang::known(empty), 13., room);
        d.text(left + 4., cy, 13., &empty, DIM);
    } else {
        d.text(left, cy, 13., &shown, TEXT);
    }
    if on {
        let end = d.px(left + d.measure(&shown, 13.) + 1.);
        d.caret(end, cy - 8., 16.);
    }
}
pub(super) fn thumb(
    d: &mut Draw<'_>,
    x: f32,
    y: f32,
    h: f32,
    top: usize,
    shown: usize,
    count: usize,
) {
    if count <= shown {
        return;
    }
    let size = (h * shown as f32 / count as f32).max(24.);
    let at = (h - size) * top as f32 / (count - shown) as f32;
    d.rect(x, y, 4., h, 2., WELL);
    d.rect(x, y + at, 4., size, 2., FAINT);
}
/// Background of a list row.
#[allow(clippy::too_many_arguments)]
fn row(d: &mut Draw<'_>, v: &View<'_>, spot: Spot, x: f32, y: f32, w: f32, h: f32, on: bool) {
    let a = Action::Overlay(spot);
    let hot = heat(v, a);
    if on {
        d.bezel(x, y, w, h, 4., mix(RED, INK, 0.35), TINT);
        d.rect(x + 1., y + 5., 3., h - 10., 1., RED);
    } else if hot > 0. {
        d.rect(x, y, w, h, 4., RAISED);
    }
    d.hit(a, x, y, w, h);
}

fn palette(d: &mut Draw<'_>, v: &View<'_>, p: &Palette, w: f32, h: f32) {
    let (pw, ph) = ((w - 80.).min(720.), palette_height(h));
    let (x, y) = (d.px((w - pw) / 2.), d.py((h - ph) / 2.));
    panel(d, x, y, pw, ph);
    let empty = p.scope.hint();
    field(d, x + 10., y + 10., pw - 20., 32., &p.query, empty, true);
    let shown = palette_rows(h);
    let (left, width) = (x + 10., pw - 32.);
    let top = y + HEADER;
    for (n, e) in p.rows.iter().skip(p.top).take(shown).enumerate() {
        let ry = top + n as f32 * LINE;
        let on = p.top + n == p.at;
        row(d, v, Spot::Row(n as u16), left, ry, width, LINE - 2., on);
        let dim = e.why.is_some();
        // A command can go on the bar of pinned ones from here.
        let right = match v.studio.palette_command(p.top + n) {
            Some(i) => {
                let at = (left + width - PIN, ry, PIN, LINE - 2.);
                let a = Action::Overlay(Spot::Pin(n as u16));
                pins::mark(d, v, a, at, v.desk.pins.has(i));
                left + width - PIN - 2.
            }
            None => left + width - 10.,
        };
        let keys: Vec<_> = Some(e.keys.clone())
            .filter(|k| !k.is_empty())
            .into_iter()
            .collect();
        let end = caps(d, &keys, right, ry + 3., if dim { DIM } else { TEXT });
        let name = fit(d, &e.name, 12., end - left - 26.);
        d.text(
            left + 14.,
            ry + 11.5,
            12.,
            &name,
            if dim { DIM } else { TEXT },
        );
        d.right(right, ry + 27., 10., &e.category, DIM);
        let room = right - left - 34. - d.measure(&e.category, 10.);
        // Words as well as colour say that a row cannot run.
        let (about, ink) = match e.why {
            Some(why) => (told!("Not now: {why}", why), HOT),
            None => (e.about.clone(), MID),
        };
        let about = fit(d, &about, 10., room);
        d.text(left + 14., ry + 27., 10., &about, ink);
    }
    if p.rows.is_empty() {
        let cy = top + LINE * 2.;
        d.center(x + pw / 2., cy, 13., "Nothing matches", TEXT);
        d.center(x + pw / 2., cy + 20., 11., p.scope.none(), MID);
    }
    let tall = shown as f32 * LINE;
    thumb(d, x + pw - 14., top, tall, p.top, shown, p.rows.len());
    let fy = y + ph - FOOTER / 2.;
    d.rect(x + 1., y + ph - FOOTER, pw - 2., 1., 0., RULE);
    let help = if p.scope != Scope::All {
        "Enter chooses   •   Esc closes   •   Type to search this list"
    } else if p.query.is_empty() {
        "Enter runs   •   Insert pins to the bar   •   Esc closes   •   Type to search every page"
    } else {
        "Enter runs   •   Shift+Enter lowers a control   •   Esc closes"
    };
    d.text(x + 14., fy, 10., help, MID);
    let at = (p.at + 1).min(p.rows.len());
    d.right(
        x + pw - 14.,
        fy,
        10.,
        &told!("{at} of {rows}", at, rows = p.rows.len()),
        MID,
    );
}

#[allow(clippy::too_many_arguments)]
fn press(
    d: &mut Draw<'_>,
    v: &View<'_>,
    spot: Spot,
    x: f32,
    y: f32,
    w: f32,
    label: impl Show,
    on: bool,
) {
    let a = Action::Overlay(spot);
    if on {
        d.rect(x - 3., y - 3., w + 6., 32., 6., TEXT);
        d.rect(x - 1., y - 1., w + 2., 28., 5., INK);
    }
    key(d, x, y, w, 25., false, RED, heat(v, a));
    let (label, size) = snug(d, label, 11., w - 6.);
    d.center(x + w / 2., y + 13., size, &label, TEXT);
    d.hit(a, x, y, w, 26.);
}
fn editor(d: &mut Draw<'_>, v: &View<'_>, e: &Editor, w: f32, h: f32) {
    let (reg, map) = (registry(), &v.desk.map);
    let (pw, ph) = ((w - 48.).min(1080.), editor_height(h));
    let (x, y) = (d.px((w - pw) / 2.), d.py((h - ph) / 2.));
    panel(d, x, y, pw, ph);
    d.bold(x + 16., y + 21., 14., "Shortcuts", TEXT);
    let changed = match (map.set(), map.changes()) {
        (None, 0) => say("All defaults").into(),
        (None, n) => told!("{n} changed", n),
        (Some(name), n) => told!("{name}   •   {n} changed", name = own(name), n),
    };
    d.right(x + pw - 16., y + 21., 11., &changed, MID);

    // Categories, as many as fit. The others come with the arrows or the wheel.
    let names = reg.categories();
    let count = names.len() + 1;
    let (top, foot) = (y + ABOVE, y + ph - BELOW);
    let (first, tall) = (y + UNDER, foot - y - UNDER);
    d.hit(
        Action::Overlay(Spot::Shelf),
        x + 1.,
        first,
        COLUMN - 1.,
        tall,
    );
    let shown = editor_shelf(h);
    let shelf = e.shelf.min(count.saturating_sub(shown));
    let names = std::iter::once("Everything").chain(names).enumerate();
    for (n, (i, name)) in names.skip(shelf).take(shown).enumerate() {
        let on = e.category == i && e.chord.is_none();
        let ry = first + n as f32 * SHELF;
        let spot = Spot::Category(i as u16);
        row(d, v, spot, x + 10., ry, COLUMN - 24., SHELF - 1., on);
        let ink = if on { TEXT } else { MID };
        let name = fit(d, name, 11., COLUMN - 42.);
        d.text(x + 22., ry + SHELF / 2. - 0.5, 11., &name, ink);
    }
    let along = shown as f32 * SHELF - 1.;
    thumb(d, x + COLUMN - 10., first, along, shelf, shown, count);
    d.rect(x + COLUMN, first, 1., tall, 0., RULE);

    let (left, width) = (x + COLUMN + 10., pw - COLUMN - 32.);
    let found = e.chord.map_or(String::new(), |c| told!("Key {c}", c));
    let text = if e.chord.is_some() { &found } else { &e.query };
    let on = e.focus == 0 && e.typing();
    let empty = "Search by action, page or key";
    field(d, left, y + 42., width + 12., 32., text, empty, on);
    d.hit(
        Action::Overlay(Spot::Field),
        left,
        y + 42.,
        width + 12.,
        32.,
    );
    let shown = editor_rows(h);
    for (n, &i) in e.rows.iter().skip(e.top).take(shown).enumerate() {
        let c = &reg.list[i];
        let ry = top + n as f32 * LIST;
        let on = e.top + n == e.at;
        row(d, v, Spot::Row(n as u16), left, ry, width, LIST - 2., on);
        let right = left + width - 10.;
        let fixed = locked(c).is_some();
        let keys: Vec<_> = map.keys(i).iter().take(3).map(Chord::label).collect();
        let end = caps(d, &keys, right, ry + 1.5, if fixed { DIM } else { TEXT });
        if keys.is_empty() {
            d.right(right, ry + 10., 10., "No key", DIM);
        }
        let name = fit(d, &c.name, 12., end.min(right - 50.) - left - 40.);
        d.text(left + 14., ry + 10., 12., &name, TEXT);
        if map.changed(i) {
            let end = left + 14. + d.measure(&name, 12.);
            d.circle(end + 9., ry + 10., 2.5, RED);
        }
        let place = if fixed {
            told!("{context}, fixed", context = c.context.name())
        } else {
            say(c.context.name()).into()
        };
        d.right(right, ry + 24.5, 10., &place, DIM);
        // Without a key it is good to know what else does it.
        let about = match keys.is_empty() {
            true => crate::studio::whereis::told(i),
            false => c.about.to_string(),
        };
        let about = fit(d, &about, 10., width - 44. - d.measure(&place, 10.));
        d.text(left + 14., ry + 24.5, 10., &about, MID);
    }
    if e.rows.is_empty() {
        let (cx, cy) = (left + width / 2., top + 60.);
        let title = match e.chord {
            Some(c) => told!("{c} does nothing yet", c),
            None => say("Nothing matches").into(),
        };
        d.center(cx, cy, 13., &title, TEXT);
        d.center(cx, cy + 20., 11., "Backspace clears the search", MID);
    }
    let tall = shown as f32 * LIST;
    thumb(d, x + pw - 14., top, tall, e.top, shown, e.rows.len());

    d.rect(x + 1., foot, pw - 2., 1., 0., RULE);
    let gap = 8.;
    let bw = (pw - 28. - gap * (BUTTONS.len() - 1) as f32) / BUTTONS.len() as f32;
    for (i, label) in BUTTONS.iter().enumerate() {
        let bx = d.px(x + 14. + i as f32 * (bw + gap));
        let on = e.focus == i + 1 && e.typing();
        press(d, v, Spot::Button(i as u8), bx, foot + 12., bw, label, on);
    }
    let line = if e.note.is_empty() {
        say("Enter changes the key   •   Delete removes it   •   Ctrl+Delete resets it   •   Ctrl+F finds a key   •   Left and Right change category")
    } else {
        &e.note
    };
    let line = fit(d, own(line), 11., pw - 32.);
    let ink = if e.note.is_empty() { MID } else { TEXT };
    d.text(x + 16., y + ph - 18., 11., &line, ink);
    question(d, v, e, (x, y, pw, ph));
}
/// Box over the list that waits for a key or an answer.
fn question(d: &mut Draw<'_>, v: &View<'_>, e: &Editor, (x, y, pw, ph): (f32, f32, f32, f32)) {
    let (reg, map) = (registry(), &v.desk.map);
    let name = |i: usize| reg.list[i].name.text();
    let choices = e.choices(map);
    let (title, body, at) = match e.mode {
        Mode::Browse => return,
        Mode::Capture { command, add } => (
            told!("Press the new keys for {what}", what = name(command)),
            if add {
                say("Its other keys stay. Esc cancels").to_string()
            } else if map.keys(command).is_empty() {
                say("Hold Ctrl, Alt or Shift with another key if you like. Esc cancels").into()
            } else {
                let old: Vec<_> = map.keys(command).iter().map(Chord::label).collect();
                told!("They replace {old}. Esc cancels", old = old.join(", "))
            },
            0,
        ),
        Mode::Find => (
            say("Press the keys to look up").into(),
            say("The list then shows what they do on every page").into(),
            0,
        ),
        Mode::Ask {
            command,
            chord,
            other,
            at,
            ..
        } => {
            let place = match reg.list[command].context {
                commands::Context::Global => String::new(),
                place => told!("{place}: ", place = place.name()),
            };
            match chord {
                Some(k) => {
                    let old = map.keys(command).first();
                    let swap = old
                        .filter(|_| choices.len() == 3)
                        .map_or(String::new(), |o| {
                            told!("Swap keys gives {o} to the other. ", o)
                        });
                    (
                        told!("{k} already runs {what}", k, what = name(other)),
                        told!("{place}{swap}Use it here takes it from the other", place, swap),
                        at,
                    )
                }
                None => (
                    told!("A default key of {what} is in use", what = name(command)),
                    told!("{place}it runs {what} now", place, what = name(other)),
                    at,
                ),
            }
        }
        Mode::ResetAll { at } => (
            say("Reset every shortcut?").into(),
            match map.changes() {
                _ if map.set().is_some() => {
                    told!("The set {set_name} stays, and can be chosen again", set_name = map.set_name())
                }
                1 => say("The changed action goes back to its default keys").into(),
                n => told!("{n} changed actions go back to their default keys", n),
            },
            at,
        ),
    };
    d.veil(x + 1., y + 1., pw - 2., ph - 2., 150);
    d.hit(Action::Overlay(Spot::Field), x, y, pw, ph);
    let (w, h) = (560., if choices.is_empty() { 86. } else { 126. });
    let (bx, by) = (d.px(x + (pw - w) / 2.), d.py(y + (ph - h) / 2.));
    panel(d, bx, by, w, h);
    let title = fit_bold(d, &title, 14., w - 40.);
    let tx = bx + (w - d.measure_bold(&title, 14.)) / 2.;
    d.bold(tx, by + 30., 14., &title, TEXT);
    let body = fit(d, &body, 11., w - 30.);
    d.center(bx + w / 2., by + 54., 11., &body, MID);
    let n = choices.len() as f32;
    let cw = 130.;
    let left = bx + (w - n * cw - (n - 1.) * 14.) / 2.;
    for (i, label) in choices.iter().enumerate() {
        let cx = d.px(left + i as f32 * (cw + 14.));
        press(
            d,
            v,
            Spot::Choice(i as u8),
            cx,
            by + 82.,
            cw,
            label,
            i == at,
        );
    }
}

// ------------------------------------------------------------------ hints

/// Lines no wider than `room`, broken between words.
pub(super) fn wrap(d: &Draw<'_>, text: impl Show, size: f32, room: f32) -> Vec<String> {
    broken(&text.show(), room, |t| d.measure(own(t), size))
}
fn broken(text: &str, room: f32, wide: impl Fn(&str) -> f32) -> Vec<String> {
    let mut lines: Vec<String> = vec![];
    for word in text.split_whitespace() {
        match lines.last_mut() {
            Some(l) if wide(&format!("{l} {word}")) <= room => {
                l.push(' ');
                l.push_str(word);
            }
            _ => lines.push(word.into()),
        }
        // A path may be longer than a line. It goes on in the next one.
        while let Some(l) = lines.last_mut().filter(|l| wide(l) > room) {
            let fits = |n: &usize| wide(&l[..*n]) <= room;
            let ends = l.char_indices().map(|c| c.0).skip(1);
            let Some(at) = ends.take_while(fits).last() else {
                break;
            };
            let rest = l.split_off(at);
            lines.push(rest);
        }
    }
    lines
}
/// Card beside the control under the pointer, or the one with the focus.
fn card(d: &mut Draw<'_>, v: &View<'_>, w: f32, h: f32) {
    let page = matches!(v.tab, Tab::Tools(_));
    let focus = v.focus.filter(|_| page).map(Action::Tool);
    let Some(a) = v.hover.or(focus).filter(|_| v.active.is_none()) else {
        return;
    };
    let Some(hit) = d.hits.iter().rev().find(|h| h.action == a).copied() else {
        return;
    };
    let help = explain(v, a).unwrap_or_else(|| Help {
        title: spoken(v, a),
        about: String::new(),
        extra: vec![],
        keys: String::new(),
    });
    if help.title.is_empty() {
        return;
    }
    let room = 296.;
    let mut lines = wrap(d, &help.about, 11., room);
    if let Action::Tool(i) = a {
        if let Some(t) = v.tools.get(i).filter(|t| !t.value.is_empty()) {
            lines.push(told!("Shows {fit}", fit = fit(d, &t.value, 11., room - 50.)));
        }
        lines.push(lang::say(if v.studio.touch_asks() { "A tap uses it" } else { "Click or Enter uses it" }).into());
    }
    lines.extend(help.extra.iter().flat_map(|t| wrap(d, t, 11., room)));
    if !help.keys.is_empty() {
        lines.push(told!("Keys: {keys}", keys = help.keys));
    }
    let titles = broken(&help.title, room - 10., |t| d.measure_bold(own(t), 12.));
    let (cw, ch) = (room + 24., 16. + (titles.len() + lines.len()) as f32 * 16.);
    let x = (hit.x + hit.w / 2. - cw / 2.).min(w - cw - 8.).max(8.);
    // Over the arrangement rather than over the controls next to this one.
    let dock = h - FOOT - dock(h, v.dock_height, v.layout.least());
    let above = hit.y.min(if hit.y > dock { dock } else { h }) - ch - 8.;
    let y = if above >= 8. {
        above
    } else {
        (hit.y + hit.h + 8.).min(h - ch - 8.)
    };
    let (x, y) = (d.px(x), d.py(y));
    d.bezel(x - 1., y - 1., cw + 2., ch + 2., 6., INK, INK);
    d.bezel(x, y, cw, ch, 5., HOT, PANEL);
    let mut at = y + 16.;
    for t in &titles {
        d.bold(x + 12., at, 12., t, TEXT);
        at += 16.;
    }
    for l in &lines {
        d.text(x + 12., at, 11., l, MID);
        at += 16.;
    }
}
