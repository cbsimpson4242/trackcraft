// SPDX-License-Identifier: GPL-3.0-or-later
//! A small form over the workspace. Its state is in `studio/dialog.rs`.
use super::{
    entry::{cover, panel, press},
    *,
};
use crate::{
    bridge::Spot,
    studio::dialog::{Dialog, Field, Live, Press},
};

const ROW: f32 = 34.;
const LINE: f32 = 17.;
/// Most lines of text that are shown before the fields.
const LINES: usize = 9;
/// Height of a form that shows what the program is now. What it says comes and
/// goes, and its controls stay where they are.
const TALL: f32 = 456.;
/// The mark before a sentence about what was found.
const MARK: f32 = 14.;

pub(super) fn draw(d: &mut Draw<'_>, v: &View<'_>, w: f32, h: f32) {
    let Some(f) = &v.desk.dialog else {
        return;
    };
    cover(d, w, h, 150);
    let pw = (w - 60.).min(600.);
    let (left, width) = (20., pw - 40.);
    let labels = f.items.iter().map(|i| d.measure(&i.label, 11.) + 18.);
    let first = labels.fold(80_f32, f32::max).min(width * 0.45);
    let mut lines: Vec<String> = vec![];
    for l in &f.lines {
        lines.extend(palette::wrap(d, l, 12., width));
    }
    let more = lines.len().saturating_sub(LINES);
    if more > 0 {
        lines.truncate(LINES - 1);
        lines.push(format!("and {} more", more + 1));
    }
    let top = 46. + lines.len() as f32 * LINE + if lines.is_empty() { 0. } else { 8. };
    let below = top + f.items.len() as f32 * ROW + 8.;
    let mut finds: Vec<(String, bool, bool)> = vec![];
    for (text, bad) in &f.finds {
        let all = palette::wrap(d, text, 12., width - MARK).into_iter().enumerate();
        finds.extend(all.map(|(n, l)| (l, *bad, n == 0)));
    }
    let shown = (f.shows.len() + finds.len()) as f32 * LINE;
    let least = if f.purpose.live() { TALL.min(h - 8.) } else { 0. };
    let ph = (below + shown + 12. + 50.).max(least);
    let (x, y) = (d.px((w - pw) / 2.), d.py(((h - ph) / 2.).max(4.)));
    panel(d, x, y, pw, ph);
    let left = x + left;
    let steps = d.measure(&f.step, 11.);
    let title = fit_bold(d, &f.title, 14., width - steps - 12.);
    d.bold(left, y + 24., 14., &title, TEXT);
    d.text(left + width - steps, y + 24., 11., &f.step, MID);
    for (n, line) in lines.iter().enumerate() {
        d.text(left, y + 50. + n as f32 * LINE, 12., line, MID);
    }
    for (n, i) in f.items.iter().enumerate() {
        let fy = y + top + n as f32 * ROW;
        let on = n == f.at;
        let a = Action::Overlay(Spot::Row(n as u16));
        let label = fit(d, &i.label, 11., first - 10.);
        d.text(left, fy + 14., 11., &label, if on { TEXT } else { MID });
        let at = (left + first, fy, width - first);
        item(d, v, a, &i.field, i.about, at, on);
        d.hit(a, left, fy, width, ROW - 4.);
    }
    for (n, (text, clash)) in f.shows.iter().enumerate() {
        let text = fit(d, text, 12., width);
        let ink = if *clash { HOT } else { MID };
        d.text(left, y + below + (n as f32 + 0.5) * LINE, 12., &text, ink);
    }
    for (n, (text, bad, first)) in finds.iter().enumerate() {
        let cy = y + below + (f.shows.len() as f32 + n as f32 + 0.5) * LINE;
        if *first {
            d.circle(left + 4., cy, 2.5, if *bad { HOT } else { DIM });
        }
        let ink = if *bad { TEXT } else { MID };
        d.text(left + MARK, cy, 12., text, ink);
    }
    let by = y + ph - 40.;
    // From the right, so that the last one stays in its corner.
    let mut at = left + width;
    for (n, (_, label)) in f.buttons().iter().enumerate().rev() {
        let bw = (d.measure(label, 11.) + 32.).max(82.);
        at -= bw;
        press(d, v, n as u8, at, by, bw, label, f.at == f.items.len() + n);
        at -= 10.;
    }
    note(d, f, left, by, at - left - 2.);
}
fn note(d: &mut Draw<'_>, f: &Dialog, x: f32, y: f32, room: f32) {
    let ink = if f.note.is_empty() { DIM } else { HOT };
    let text = match f.note.as_str() {
        "" if f.purpose.live() => "Tab goes on   •   Enter uses it   •   Esc leaves",
        "" => "Tab goes on   •   Enter uses it   •   Esc cancels",
        why => why,
    };
    let lines = palette::wrap(d, text, 10., room);
    let from = y + 13. - (lines.len().min(3) - 1) as f32 * 7.;
    for (n, l) in lines.iter().take(3).enumerate() {
        d.text(x, from + n as f32 * 14., 10., l, ink);
    }
}
fn item(
    d: &mut Draw<'_>,
    v: &View<'_>,
    a: Action,
    field: &Field,
    about: &str,
    (x, y, w): (f32, f32, f32),
    on: bool,
) {
    let cy = y + 14.;
    match field {
        Field::Text {
            text, hint, fresh, ..
        } => {
            browser::field(d, x, y, w, 28., text, hint, on);
            if on && *fresh && !text.is_empty() {
                // Typing takes its place.
                let tw = d.measure(text, 12.).min(w - 20.);
                d.wash(x + 8., cy - 9., tw + 4., 18., PICKED, 110);
            }
        }
        Field::Switch(set) => {
            if on {
                d.rect(x - 2., cy - 11., 38., 22., 6., TEXT);
                d.rect(x - 0.5, cy - 9.5, 35., 19., 5., INK);
            }
            key(d, x, cy - 8., 34., 16., *set, LIT, heat(v, a));
            d.center(
                x + 17.,
                cy + 0.5,
                10.,
                if *set { "Yes" } else { "No" },
                TEXT,
            );
            let about = fit(d, about, 11., w - 46.);
            d.text(x + 44., cy, 11., &about, MID);
        }
        Field::Pick { choices, at } => {
            let widest = choices.iter().map(|c| d.measure(c, 11.)).fold(0., f32::max);
            let kw = (widest + 40.).min(w);
            if on {
                d.rect(x - 2., cy - 13., kw + 4., 28., 6., TEXT);
                d.rect(x - 0.5, cy - 11.5, kw + 1., 25., 5., INK);
            }
            key(d, x, cy - 11., kw, 23., false, LIT, heat(v, a));
            let text = choices.get(*at).map_or("", |c| c);
            let text = fit(d, text, 11., kw - 32.);
            d.center(x + kw / 2., cy + 1., 11., &text, TEXT);
            for way in [-1., 1.] {
                let cx = x + kw / 2. + way * (kw / 2. - 9.);
                let ink = if on { TEXT } else { DIM };
                d.poly(
                    &[
                        (cx + 3. * way, cy + 0.5),
                        (cx - 2. * way, cy - 3.),
                        (cx - 2. * way, cy + 4.),
                    ],
                    ink,
                );
            }
            let about = fit(d, about, 11., w - kw - 12.);
            d.text(x + kw + 12., cy, 11., &about, MID);
        }
        Field::Live(l) => live(d, v, a, l, about, (x, cy, w), on),
    }
}
/// A control of a page with its value, and the levels that belong to it.
fn live(
    d: &mut Draw<'_>,
    v: &View<'_>,
    a: Action,
    l: &Live,
    about: &str,
    (x, cy, w): (f32, f32, f32),
    on: bool,
) {
    const METER: f32 = 130.;
    let lists = l.press == Press::Choose;
    let meters = if l.levels.is_empty() { 0. } else { METER + 12. };
    let room = w - meters;
    let arrow = if lists { 22. } else { 0. };
    let kw = (d.measure(&l.value, 11.) + 24. + arrow).max(82.).min(room);
    if on {
        d.rect(x - 2., cy - 13., kw + 4., 28., 6., TEXT);
        d.rect(x - 0.5, cy - 11.5, kw + 1., 25., 5., INK);
    }
    key(d, x, cy - 11., kw, 23., l.press == Press::Flip(true), LIT, heat(v, a));
    // The name of a card may be of any length.
    let text = fit(d, &l.value, 11., kw - 16. - arrow);
    d.center(x + (kw - arrow) / 2., cy + 1., 11., &text, TEXT);
    if lists {
        let cx = x + kw - 14.;
        let ink = if on { TEXT } else { DIM };
        d.poly(&[(cx - 4., cy - 1.5), (cx + 4., cy - 1.5), (cx, cy + 3.)], ink);
    }
    let left = room - kw - 12.;
    if d.measure(about, 11.) <= left {
        d.text(x + kw + 12., cy, 11., about, MID);
    }
    for (n, (_, x0)) in l.levels.iter().enumerate() {
        let (mx, all) = (x + w - METER, l.levels.len() as f32);
        let my = cy - 4. * all + n as f32 * 8. + 1.;
        d.rect(mx, my, METER, 6., 1., WELL);
        // From 60 decibels below full scale on.
        let part = ((20. * x0.max(1e-5).log10() + 60.) / 60.).clamp(0., 1.);
        d.rect(mx, my, METER * part, 6., 1., GREEN);
    }
}
