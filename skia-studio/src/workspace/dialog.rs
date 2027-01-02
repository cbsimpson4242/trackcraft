// SPDX-License-Identifier: GPL-3.0-or-later
//! A small form over the workspace. Its state is in `studio/dialog.rs`.
use super::{
    entry::{cover, panel, press},
    *,
};
use crate::{
    bridge::Spot,
    studio::dialog::{Dialog, Field},
};

const ROW: f32 = 34.;
const LINE: f32 = 17.;
/// Most lines of text that are shown before the fields.
const LINES: usize = 9;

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
        lines.push(told!("and {more} more", more = more + 1));
    }
    let top = 46. + lines.len() as f32 * LINE + if lines.is_empty() { 0. } else { 8. };
    let below = top + f.items.len() as f32 * ROW + 8.;
    let shown = f.shows.len() as f32 * LINE;
    let ph = below + shown + 12. + 50.;
    let (x, y) = (d.px((w - pw) / 2.), d.py(((h - ph) / 2.).max(4.)));
    panel(d, x, y, pw, ph);
    let left = x + left;
    let title = fit_bold(d, &f.title, 14., width);
    d.bold(left, y + 24., 14., &title, TEXT);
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
    let by = y + ph - 40.;
    let ok = (d.measure(f.action, 11.) + 32.).max(82.);
    let right = left + width;
    let count = f.items.len();
    press(d, v, 1, right - 82., by, 82., "Cancel", f.at > count);
    let ok_x = right - 82. - 10. - ok;
    press(d, v, 0, ok_x, by, ok, f.action, f.at == count);
    note(d, f, left, by, ok_x - left - 12.);
}
fn note(d: &mut Draw<'_>, f: &Dialog, x: f32, y: f32, room: f32) {
    let ink = if f.note.is_empty() { DIM } else { HOT };
    let text = match f.note.as_str() {
        "" => say("Tab goes on   •   Enter uses it   •   Esc cancels"),
        why => why,
    };
    let lines = palette::wrap(d, own(text), 10., room);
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
            let about = fit(d, known(about), 11., w - 46.);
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
            let text = known(choices.get(*at).map_or("", |c| c));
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
            let about = fit(d, known(about), 11., w - kw - 12.);
            d.text(x + kw + 12., cy, 11., &about, MID);
        }
    }
}
