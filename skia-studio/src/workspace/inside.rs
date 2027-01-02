// SPDX-License-Identifier: GPL-3.0-or-later
//! What is in a project that is not open, in the place of the browser's
//! results. Its state is in `studio/browser/inside.rs`.
use super::*;
use crate::{
    session::catalog::{
        inside::{Entry, Part as Thing},
        Sort,
    },
    studio::{
        browser::inside::{Inside, Row},
        start::length,
    },
};

/// What lies above the list, and in the window below it.
const HEAD: f32 = 122.;
const HEAD_POPUP: f32 = 132.;
const DETAILS: f32 = 84.;

fn details(h: f32) -> f32 {
    if h >= HEAD + DETAILS + 5. * ROW {
        DETAILS
    } else {
        0.
    }
}
/// Lines in view, in the panel of this height or in the window over a
/// workspace of it.
pub fn rows(popup: bool, h: f32) -> usize {
    let room = match popup {
        true => popup_height(h).min(h - 8.) - HEAD_POPUP - DETAILS - FOOT_POPUP - 6.,
        false => h - HEAD - details(h) - 2.,
    };
    (room / ROW).max(1.) as usize
}
/// The panel, below its title.
pub(super) fn panel(
    d: &mut Draw<'_>,
    v: &View<'_>,
    i: &Inside,
    (x, y, w, h): (f32, f32, f32, f32),
    keys: bool,
) {
    let (left, width) = (x + 9., w - 18.);
    search(d, i, (left, y + 32., width, 28.), keys);
    title(d, v, i, (left, y + 66., width));
    let shown = rows(false, h);
    list(d, v, i, (left, y + HEAD, width), shown, keys);
    let low = details(h);
    if low > 0. {
        let ly = y + h - low;
        d.rect(x + 1., ly, w - 1., 1., 0., RULE);
        chosen(d, v, i, (left, ly + 8., width, low - 14.));
    }
}
/// The window, below its title.
pub(super) fn popup(
    d: &mut Draw<'_>,
    v: &View<'_>,
    i: &Inside,
    (x, y, w, ph, h): (f32, f32, f32, f32, f32),
    keys: bool,
) {
    let (left, width) = (x + 14., w - 28.);
    search(d, i, (left, y + 42., width, 32.), keys);
    title(d, v, i, (left, y + 82., width));
    list(d, v, i, (left, y + HEAD_POPUP, width), rows(true, h), keys);
    let ly = y + ph - FOOT_POPUP - DETAILS;
    d.rect(x + 1., ly, w - 2., 1., 0., RULE);
    chosen(d, v, i, (left, ly + 8., width, DETAILS - 14.));
    let fy = y + ph - FOOT_POPUP;
    d.rect(x + 1., fy, w - 2., 1., 0., RULE);
    let help = "Tab: next group   •   Ctrl+Space: hear   •   Enter: bring in   •   Esc: back";
    let hw = d.measure(help, 10.);
    d.right(left + width, fy + 18., 10., help, MID);
    let status = fit(d, own(v.status), 11., width - hw - 20.);
    d.text(left, fy + 18., 11., &status, TEXT);
}
fn search(d: &mut Draw<'_>, i: &Inside, (x, y, w, h): (f32, f32, f32, f32), keys: bool) {
    let hint = "Search in this project";
    field(d, x, y, w, h, &i.text, hint, keys);
    d.hit(Action::Library(Part::Field), x, y, w, h);
}
/// Which project it is, and what it is like.
fn title(d: &mut Draw<'_>, v: &View<'_>, i: &Inside, (x, y, w): (f32, f32, f32)) {
    let bw = d.measure("Back", 10.) + 16.;
    small(d, v, Key::Close, x, y + 1., bw, "Back", false);
    let name = fit_bold(d, &i.name, 12., w - bw - 12.);
    d.bold(x + bw + 10., y + 11., 12., &name, TEXT);
    let (text, ink) = match (&i.trouble, &i.contents) {
        (Some(why), _) => (why.clone(), HOT),
        (_, Some(c)) => {
            let g = &c.glance;
            let bpm = round(g.bpm().f64());
            let mut all = vec![
                count(g.tracks, "track"),
                length(g.frames),
                match g.moves {
                    true => told!("from {bpm} BPM", bpm),
                    false => told!("{bpm} BPM", bpm),
                },
            ];
            all.extend(g.rate_name());
            if !g.comment.is_empty() {
                all.push(g.comment.clone());
            }
            (all.join("  •  "), MID)
        }
        _ => (say("One moment, it is being read").to_string(), MID),
    };
    let text = match i.marked.len() {
        0 => text,
        n => told!("{n} marked", n),
    };
    let text = fit(d, &text, 11., w - 2.);
    d.text(x + 1., y + 38., 11., &text, ink);
}
fn sort_name(e: &Entry) -> &'static str {
    match (e.part, e.sort) {
        (Thing::Scene(_), _) => "Scene",
        (Thing::Clip(..) | Thing::Slot(..), Sort::Notes) => "Notes",
        (Thing::Clip(..) | Thing::Slot(..), _) => "Audio",
        (_, Sort::Notes) => "Instrument track",
        (_, Sort::Audio) => "Audio track",
        (_, Sort::Folder) => "Folder",
        (_, Sort::Bus) => "Bus",
    }
}
fn hue(e: &Entry) -> u32 {
    let plain = matches!(e.part, Thing::Bus(_) | Thing::Folder(_) | Thing::Scene(_));
    match e.color {
        (0, _) if plain => rows::NEUTRAL,
        (n, _) if plain => launcher::swatch(n),
        (n, _) if n > 0 && matches!(e.part, Thing::Clip(..) | Thing::Slot(..)) => {
            launcher::swatch(n)
        }
        (n, k) => tint(n, k),
    }
}
fn list(
    d: &mut Draw<'_>,
    v: &View<'_>,
    i: &Inside,
    (x, y, w): (f32, f32, f32),
    shown: usize,
    keys: bool,
) {
    let all = i.rows.len();
    let room = w - if all > shown { 8. } else { 0. };
    let heard = v.studio.hearing().map(|h| h.0);
    for n in 0..shown.min(all.saturating_sub(i.top)) {
        let ry = y + n as f32 * ROW;
        let Some(e) = i.entry_at(i.top + n) else {
            if let Some(Row::Head(name, count)) = i.rows.get(i.top + n) {
                d.bold(x + 2., ry + 21., 11., name, TEXT);
                d.right(x + room - 6., ry + 21., 10., count.to_string(), MID);
                d.rect(x, ry + ROW - 5., room, 1., 0., RULE);
            }
            continue;
        };
        let a = Action::Library(Part::Row(n as u16));
        let (h, on, marked) = (ROW - 2., i.top + n == i.at, i.marked.contains(&e.part));
        if on {
            d.bezel(x, ry, room, h, 4., mix(RED, INK, 0.35), TINT);
            if keys {
                d.rect(x + 1., ry + 5., 3., h - 10., 1., RED);
            }
        } else if heat(v, a) > 0. || marked {
            d.rect(x, ry, room, h, 4., RAISED);
        }
        d.hit(a, x, ry, room, ROW);
        let ink = hue(e);
        let inner = e.depth.min(6) as f32 * 12.;
        let left = x + 8. + inner;
        match marked {
            true => d.elbow(
                &[
                    (left, ry + 11.),
                    (left + 3., ry + 14.),
                    (left + 8., ry + 7.),
                ],
                1.8,
                TEXT,
            ),
            false if heard == Some(e.name.as_str()) => d.poly(
                &[
                    (left + 1., ry + 6.5),
                    (left + 8., ry + 11.),
                    (left + 1., ry + 15.5),
                ],
                ink,
            ),
            false => d.rect(left + 2., ry + 6., 4., h - 12., 1., ink),
        }
        let tx = left + 15.;
        let name = fit(d, &e.name, 12., x + room - tx - 8.);
        d.text(tx, ry + 11., 12., &name, TEXT);
        let mut about = vec![say(sort_name(e)).to_string()];
        if !e.about.is_empty() {
            about.push(e.about.clone());
        }
        let about = fit(d, about.join("  •  "), 10., x + room - tx - 8.);
        d.text(tx, ry + 25., 10., &about, MID);
    }
    if all == 0 {
        let (title, body) = match (i.reading(), &i.trouble, i.text.is_empty()) {
            (true, ..) => ("One moment", "The project is being read"),
            (_, Some(_), _) => ("It cannot be read", "Esc goes back to the results"),
            (_, _, false) => ("Nothing matches", "Ctrl+Backspace clears the search"),
            _ => ("Nothing in it", "The project has no tracks"),
        };
        d.center(x + w / 2., y + 40., 13., title, TEXT);
        d.center(x + w / 2., y + 60., 11., body, MID);
    }
    let tall = shown as f32 * ROW;
    thumb(d, (x + w - 4., y, tall), i.top, shown, all, true);
}
fn size(bytes: u64) -> String {
    match bytes >> 20 {
        0 => say("Less than 1 MB of audio").into(),
        n => told!("{n} MB of audio", n),
    }
}
/// What comes along with the chosen one, and what can be done with it.
fn chosen(d: &mut Draw<'_>, v: &View<'_>, i: &Inside, (x, y, w, h): (f32, f32, f32, f32)) {
    let Some(e) = i.entry() else {
        return;
    };
    let name = fit_bold(d, &e.name, 12., w - 4.);
    d.bold(x, y + 7., 12., &name, TEXT);
    let mut all = vec![say(sort_name(e)).to_string()];
    if e.len > 0 {
        all.push(length(e.len));
    }
    if e.audio > 0 {
        all.push(size(e.audio));
    }
    if e.plugins > 0 {
        all.push(count(e.plugins, "plug-in"));
    }
    let text = fit(d, all.join("  •  "), 10., w - 4.);
    d.text(x, y + 25., 10., &text, MID);
    let hearing = v.studio.hearing().is_some();
    let use_ = match (i.loading(), i.marked.len()) {
        (true, _) => "Reading",
        (_, n) if n > 1 => "Bring them in",
        _ => "Bring in",
    };
    let mut bx = x;
    for (k, label) in [
        (Key::Use(false), use_),
        (Key::Hear, if hearing { "Stop" } else { "Hear" }),
        (Key::Mark, "Mark"),
    ] {
        let kw = d.measure(label, 10.) + 20.;
        let lit = k == Key::Hear && hearing;
        small(d, v, k, bx, y + h - 20., kw, label, lit);
        bx += kw + 5.;
    }
}
/// One on its way to the project.
pub(super) fn carried(d: &mut Draw<'_>, i: &Inside) {
    let Some((name, at, goal)) = i.carried() else {
        return;
    };
    if let Some(h) = goal {
        d.rect(h.x, h.y, h.w, 2., 0., RED);
        d.rect(h.x, h.y + h.h - 2., h.w, 2., 0., RED);
        d.rect(h.x, h.y, 2., h.h, 0., RED);
        d.rect(h.x + h.w - 2., h.y, 2., h.h, 0., RED);
    }
    let name = fit(d, own(name), 11., 200.);
    let nw = d.measure(&name, 11.) + 20.;
    let (x, y) = (d.px(at.0 + 12.), d.py(at.1 + 10.));
    d.bezel(x, y, nw, 22., 4., EDGE, RAISED);
    d.text(x + 10., y + 11., 11., &name, TEXT);
}
