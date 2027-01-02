// SPDX-License-Identifier: GPL-3.0-or-later
//! A line of text being typed, or a question with a few answers, over the
//! workspace. Their state is in `studio/entry.rs`.
use super::*;
use crate::bridge::Spot;

pub(super) fn cover(d: &mut Draw<'_>, w: f32, h: f32, dark: u8) {
    d.veil(0., 0., w, h, dark);
    d.hit(Action::Overlay(Spot::Backdrop), 0., 0., w, h);
}
pub(super) fn panel(d: &mut Draw<'_>, x: f32, y: f32, w: f32, h: f32) {
    d.bezel(x - 1., y - 1., w + 2., h + 2., 9., INK, INK);
    d.bezel(x, y, w, h, 8., FRAME, PANEL);
    d.hit(Action::Overlay(Spot::Panel), x, y, w, h);
}
#[allow(clippy::too_many_arguments)]
pub(super) fn press(
    d: &mut Draw<'_>,
    v: &View<'_>,
    n: u8,
    x: f32,
    y: f32,
    w: f32,
    label: impl Show,
    on: bool,
) {
    let label = &label.said();
    let a = Action::Overlay(Spot::Choice(n));
    if on {
        d.rect(x - 2., y - 2., w + 4., 30., 5., TEXT);
        d.rect(x - 0.5, y - 0.5, w + 1., 27., 4., INK);
    }
    key(d, x, y, w, 26., on, LIT, heat(v, a));
    d.center(x + w / 2., y + 13., 11., label, TEXT);
    d.hit(a, x, y, w, 26.);
}
pub(super) fn draw(d: &mut Draw<'_>, v: &View<'_>, w: f32, h: f32) {
    if let Some(a) = &v.desk.ask {
        cover(d, w, h, 150);
        let widths: Vec<f32> = a.choices.iter().map(|c| d.measure(c, 11.) + 32.).collect();
        let sum = widths.iter().sum::<f32>() + 10. * (widths.len() - 1) as f32;
        let pw = (sum + 40.).max(420.);
        // A name may be of any length, so lines go on below.
        let lines = a.lines.iter().flat_map(|l| palette::wrap(d, l, 12., pw - 40.));
        let lines: Vec<String> = lines.collect();
        // So does a title with a name in it.
        let title = palette::wrap_bold(d, &a.title, 14., pw - 40.);
        let more = (title.len().max(1) - 1) as f32 * 20.;
        let ph = 104. + lines.len() as f32 * 18. + more;
        let (x, y) = (d.px((w - pw) / 2.), d.py((h - ph) / 2.));
        panel(d, x, y, pw, ph);
        for (n, line) in title.iter().enumerate() {
            d.bold(x + 20., y + 26. + n as f32 * 20., 14., line, TEXT);
        }
        let top = y + more;
        for (n, line) in lines.iter().enumerate() {
            d.text(x + 20., top + 52. + n as f32 * 18., 12., line, MID);
        }
        let mut at = x + pw - 20. - sum;
        for (n, (c, cw)) in a.choices.iter().zip(widths).enumerate() {
            press(d, v, n as u8, at, y + ph - 42., cw, c, n == a.at);
            at += cw + 10.;
        }
    } else if let Some(e) = &v.desk.entry {
        // The workspace stays readable, as a filter works while it is typed.
        cover(d, w, h, 60);
        let pw = (w - 80.).min(520.);
        let notes = match e.note.is_empty() {
            true => vec![],
            false => palette::wrap(d, &e.note, 11., pw - 32.),
        };
        let title = palette::wrap_bold(d, &e.title, 13., pw - 32.);
        let more = (title.len().max(1) - 1) as f32 * 18.;
        let ph = 112. + (notes.len() * 18) as f32 + more;
        let (x, y) = (d.px((w - pw) / 2.), d.py(TOP + 40.));
        panel(d, x, y, pw, ph);
        for (n, line) in title.iter().enumerate() {
            d.bold(x + 16., y + 22. + n as f32 * 18., 13., line, TEXT);
        }
        let (y, ph) = (y + more, ph - more);
        let (fx, fy, fw) = (x + 14., y + 38., pw - 28.);
        d.bezel(fx, fy, fw, 28., 4., MID, WELL);
        let cy = fy + 14.;
        // The end being typed stays in view.
        let mut shown = e.text.clone();
        while d.measure(&shown, 13.) > fw - 22. && !shown.is_empty() {
            shown.remove(0);
        }
        crate::paint::words::short(&e.text, &shown);
        let tw = d.measure(&shown, 13.);
        if e.fresh && !shown.is_empty() {
            // Suggested text is marked, as typing replaces it.
            d.rect(fx + 8., cy - 9., tw + 4., 18., 2., PICKED);
        }
        d.text(fx + 10., cy, 13., &shown, TEXT);
        let end = d.px(fx + 11. + tw);
        d.caret(end, cy - 8., 16.);
        for (n, note) in notes.iter().enumerate() {
            d.text(x + 16., y + 82. + n as f32 * 18., 11., note, MID);
        }
        let by = y + ph - 36.;
        if e.adds {
            let label = "Add to each   Ctrl+Enter";
            let wide = d.measure(label, 11.) + 24.;
            press(d, v, 2, x + pw - 14. - 182. - wide, by, wide, label, false);
        }
        press(d, v, 0, x + pw - 14. - 172., by, 82., "Enter", false);
        press(d, v, 1, x + pw - 14. - 82., by, 82., "Esc", false);
    }
}
