// SPDX-License-Identifier: GPL-3.0-or-later
//! Drawing of the stretch page in place of the values beside an audio clip,
//! and of the marks on clips that tell their mode and that audio is awaited.
//! The model lives in `studio/stretch.rs`.
use super::*;
use crate::{
    touch::room,
    session::{elastic::Warp, stretch::Mode},
    studio::stretch::{mode_of, sign, Row, Setting},
};

const LINE: f32 = 17.;
/// Space for each of the two arrows beside a value, and for it.
fn arrow() -> f32 {
    room::or(18., room::LEAST)
}
const VALUE: f32 = 76.;

/// The key that opens the page, at the right end of where the mode is told.
/// Gives the width it takes.
pub(super) fn opener(d: &mut Draw<'_>, v: &View<'_>, (right, y, h): (f32, f32, f32)) -> f32 {
    const WIDE: f32 = 20.;
    let (x, action) = (right - WIDE, run("stretch.page"));
    let hot = heat(v, action);
    key(d, x, y, WIDE, h, false, LIT, hot);
    // A list, in whole pixels.
    let (_, uy) = d.unit();
    let mid = d.py(y + h / 2.);
    for line in [-3., 0., 3.] {
        d.rect(
            d.px(x + 6.),
            d.py(mid + line),
            8.,
            uy,
            0.,
            mix(MID, TEXT, hot),
        );
    }
    d.hit(action, x, y, WIDE, h);
    WIDE + 2.
}
pub(super) fn run(id: &str) -> Action {
    Action::Command(commands::index(id) as u16)
}
/// Width of what stands beside a clip that is usually `pane` wide. A page that
/// is too low for all of its rows has two columns.
pub(super) fn width(v: &View<'_>, pane: f32, h: f32) -> f32 {
    match v.studio.stretch_shown() {
        true if !tall(h) => pane.max(268.) + second(),
        _ => pane,
    }
}
fn second() -> f32 {
    room::or(214., 244.)
}
fn tall(h: f32) -> bool {
    // For the mode with the most, so that nothing moves from mode to mode.
    let own = Mode::ALL.iter().map(|m| Setting::of(*m).len()).max();
    h >= 34. + LINE * (Mode::ALL.len() + own.unwrap_or(0) + 1) as f32
}
/// Every mode, the settings of the one in use, and what new clips get.
pub(super) fn page(d: &mut Draw<'_>, v: &View<'_>, (x, y, w, h): (f32, f32, f32, f32)) {
    let a = v.studio;
    let focus = a.stretch_page().focus && !a.away_from_panel();
    d.bezel(
        x,
        y + 2.,
        w,
        h - 6.,
        3.,
        if focus { HOT } else { EDGE },
        PANEL,
    );
    // The way to its keys, and what it is about.
    let title = run("stretch.page");
    let hot = heat(v, title);
    let scope = fit(d, a.stretch_scope(), 10., w * 0.4);
    d.bold(x + 9., y + 13.5, 11., "Stretch", mix(TEXT, HOT, hot * 0.5));
    d.right(x + w - 26., y + 13.5, 10., &scope, HOT);
    d.hit(title, x, y + 4., w - 22., 19.);
    let shut = run("stretch.close");
    let ink = mix(MID, TEXT, heat(v, shut));
    super::rows::cross(d, x + w - 12., y + 13.5, ink);
    d.hit(shut, x + w - 21., y + 4., 18., 19.);
    d.rect(x + 4., y + 23., w - 8., 1., 0., RULE);

    let rows = a.stretch_rows();
    let map = a.stretch_map();
    let now = map.as_ref().map(|w| w.style().mode);
    let marked = a.stretch_row();
    let one = tall(h);
    let modes = Mode::ALL.len();
    // Two columns, or all below each other.
    let left = if one { w } else { w - second() };
    let most = if one {
        rows.len()
    } else {
        modes.max(rows.len() - modes)
    };
    // Rows for fingers take all the room that there is.
    let line = match room::on() {
        true => ((h - 34.) / most as f32).clamp(LINE, room::LEAST).floor(),
        false => LINE,
    };
    // The foot says more about the marked row, if there is room.
    let foot = if h >= 66. + line * most as f32 {
        32.
    } else {
        0.
    };
    let top = y + 26.;
    if !one {
        d.rect(x + left, top, 1., line * most as f32, 0., RULE);
    }
    // The names stand in a column, as wide as those of another language need.
    let names = rows.iter().filter_map(|r| match r {
        Row::Mode(m) => Some(d.measure(m.name(), 11.) + 25.),
        _ => None,
    });
    let names = names.fold(66f32, f32::max).min(left * 0.4).ceil();
    let names = if lang::now().is_some() { names } else { 66. };
    for (n, row) in rows.iter().enumerate() {
        let (x, w, k) = match n < modes || one {
            true => (x, left, n),
            false => (x + left, second(), n - modes),
        };
        let ry = top + k as f32 * line;
        if ry + line > y + h - 6. - foot {
            break;
        }
        let cy = ry + line / 2. - 0.5;
        let action = run(row.id());
        let hot = heat(v, action);
        if n == marked {
            let back = if focus { mix(PANEL, HOT, 0.28) } else { RAISED };
            d.rect(x + 3., ry, w - 6., line - 1., 2., back);
        } else if hot > 0. {
            d.rect(x + 3., ry, w - 6., line - 1., 2., mix(PANEL, ROW_ON, hot));
        }
        // Another kind of row has a line above it.
        if k > 0 && (n == modes || n + 1 == rows.len()) {
            d.rect(x + 4., ry - 1., w - 8., 1., 0., RULE);
        }
        match *row {
            Row::Mode(m) => {
                let on = now == Some(m);
                if on {
                    d.rect(x + 6., cy - 3., 6., 6., 3., HOT);
                }
                // On its own ground the accent is too faint to read.
                let ink = if on && n != marked { HOT } else { TEXT };
                d.text(x + 17., cy, 11., m.name(), ink);
                let about = fit(d, m.about(), 10., w - names - 12.);
                d.text(x + names, cy, 10., &about, MID);
                d.hit(action, x + 3., ry, w - 6., line);
            }
            Row::Setting(s) => {
                let Some(map) = &map else { continue };
                let what = (s.name(), s.value(map), s.lit(map));
                setting(d, v, row.id(), what, (x, ry, w, line));
            }
            Row::Usual => {
                let mode = v.session.usual_mode();
                let own = v.session.stretching.is_some();
                let what = ("New clips", say(mode.name()).into(), own);
                setting(d, v, row.id(), what, (x, ry, w, line));
            }
        }
    }
    if foot > 0. {
        let fy = y + h - 6. - foot;
        d.rect(x + 4., fy, w - 8., 1., 0., RULE);
        let about = rows.get(marked).map_or("", |r| r.about());
        for (i, line) in wrap(d, about, 10., w - 18.).iter().take(2).enumerate() {
            d.text(x + 9., fy + 10. + i as f32 * 12., 10., line, MID);
        }
    }
}
/// A value between two arrows. The name and the value raise it as well.
fn setting(
    d: &mut Draw<'_>,
    v: &View<'_>,
    id: &str,
    (name, value, on): (&'static str, String, bool),
    (x, y, w, h): (f32, f32, f32, f32),
) {
    let (up, down) = (run(id), run(&format!("{id}.lower")));
    let arrow = arrow();
    let cy = y + h / 2. - 0.5;
    let edge = x + w - 9.;
    d.text(x + 17., cy, 11., name, TEXT);
    let (l, r) = (edge - VALUE - 2. * arrow, edge - arrow);
    d.center(l + arrow / 2., cy, 11., "‹", mix(MID, TEXT, heat(v, down)));
    d.center(r + arrow / 2., cy, 11., "›", mix(MID, TEXT, heat(v, up)));
    let value = fit(d, &value, 10., r - l - arrow - 4.);
    let ink = if on { HOT } else { TEXT };
    d.center((l + arrow + r) / 2., cy, 10., &value, ink);
    d.hit(up, x + 3., y, l - x - 3., h);
    d.hit(down, l, y, arrow, h);
    d.hit(up, l + arrow, y, x + w - 3. - l - arrow, h);
}
fn wrap(d: &Draw<'_>, words: impl Show, size: f32, w: f32) -> Vec<String> {
    let words = words.show();
    let mut lines = vec![String::new()];
    for word in words.split(' ') {
        let last = lines.last_mut().unwrap();
        let longer = told!("{last} {word}", last = own(last), word = own(word));
        if d.measure(own(longer.trim()), size) <= w {
            *last = longer.trim().into();
        } else {
            lines.push(word.into());
        }
    }
    lines
}
/// The setting that one key of the editors changes: name, value and whether it
/// stands out.
pub(super) fn option(w: Option<&Warp>) -> (&'static str, String, bool) {
    let own = w.and_then(|w| Some((Setting::main(w.style().mode)?, w)));
    own.map_or(("Option", "-".into(), false), |(s, w)| {
        (s.name(), s.value(w), s.lit(w))
    })
}
/// How a clip is stretched, in as many letters as there is room for, and the
/// space to keep for them in a title that is `whole` wide.
pub(super) fn tag(d: &Draw<'_>, c: &Clip, room: f32, whole: f32) -> (&'static str, f32) {
    let Some(mode) = mode_of(c).filter(|_| whole >= 48.) else {
        return ("", 0.);
    };
    let (name, short) = mode.map_or(("Several modes", "··"), |m| (m.name(), sign(m)));
    let name = say(name);
    let wide = |t: &str| d.measure(own(t), 10.) + 17.;
    match wide(name) <= room {
        true => (name, wide(name)),
        false => (short, wide(short)),
    }
}
/// Over a clip whose stretched audio is not ready: it still plays as before.
pub(super) fn waiting(d: &mut Draw<'_>, v: &View<'_>, (i, c): (usize, &Clip), b: &clips::Body) {
    if !v.wave.waits(i, c) {
        return;
    }
    let (doing, percent) = v.wave.progress().unwrap_or(("Stretching", 0));
    let w = b.r - b.l;
    d.wash(b.l, b.y, w, b.h, WELL, 110);
    let (high, low) = (d.py(b.y + b.h - 4.), 3.);
    d.rect(b.l, high, w, low, 0., EDGE);
    d.rect(b.l, high, w * percent as f32 / 100., low, 0., HOT);
    let label = told!("{doing}  {percent}%", doing, percent);
    let label = fit(d, &label, 10., w - 12.);
    if b.h >= 22. && !label.is_empty() {
        let wide = d.measure(&label, 10.) + 8.;
        d.rect(b.l + 3., b.y + 3., wide, 14., 2., PANEL);
        d.text(b.l + 7., b.y + 10., 10., &label, TEXT);
    }
}
