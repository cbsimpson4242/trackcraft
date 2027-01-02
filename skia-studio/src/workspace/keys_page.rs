// SPDX-License-Identifier: GPL-3.0-or-later
//! The page with keys and pads for ten fingers. `studio/touch/board.rs` knows
//! where every key lies and what a finger on it does.
use super::*;
use crate::studio::{
    piano::{name, Part as Keys},
    settings::Board as Shape,
    touch::{
        board::{Board, Cell},
        Part,
    },
};

const BAR: f32 = 42.;
/// A label with a button at each side.
fn stepper(d: &mut Draw<'_>, v: &View<'_>, (x, y, h): (f32, f32, f32), text: impl Show, parts: [Action; 2]) -> f32 {
    let text = &text.said();
    let (bw, wide) = (room::LEAST, (d.measure(own(text), 11.) + 8.).ceil().max(66.));
    for (k, a) in parts.into_iter().enumerate() {
        let kx = x + k as f32 * (bw + wide);
        key(d, kx, y, bw, h, false, LIT, heat(v, a));
        let (cx, cy, (ux, uy)) = (d.px(kx + bw / 2.), d.py(y + h / 2.), d.unit());
        d.rect(cx - 5., cy, 10. + ux, uy, 0., TEXT);
        if k == 1 {
            d.rect(cx, cy - 5., ux, 10. + uy, 0., TEXT);
        }
        d.hit(a, kx, y, bw, h);
    }
    d.center(x + bw + wide / 2., y + h / 2., 11., text, TEXT);
    x + 2. * bw + wide + 10.
}
fn switch(d: &mut Draw<'_>, v: &View<'_>, a: Action, (x, y, w, h): (f32, f32, f32, f32), label: &str, on: bool) -> f32 {
    key(d, x, y, w, h, on, LIT, heat(v, a));
    if on {
        d.rect(x + 6., y + h - 5., w - 12., 2., 0., HOT);
    }
    let label = fit(d, known(label), 11., w - 10.);
    d.center(x + w / 2., y + h / 2. - 1., 11., &label, if on { HOT } else { TEXT });
    d.hit(a, x, y, w, h);
    x + w + 4.
}
pub(super) fn draw(d: &mut Draw<'_>, v: &View<'_>, w: f32, y: f32, h: f32) {
    d.rect(0., y, w, h, 0., BASE);
    let (s, ky, kh) = (v.settings, y + 4., BAR - 8.);
    let mut x = 12.;
    for shape in Shape::ALL {
        let a = Action::Touch(Part::Shape(*shape));
        x = switch(d, v, a, (x, ky, 104., kh), shape.name(), s.board == *shape);
    }
    let bank = v.studio.pad_bank().filter(|_| s.board == Shape::Kit);
    let (low, parts) = match bank {
        Some(n) => (told!("{from} to {to}", from = n * 16 + 1, to = n * 16 + 16), ["keys.bank-previous", "keys.bank-next"].map(hands::command)),
        None => (told!("From C{what}", what = s.low as i32 - 1), [-1, 1].map(|n| Action::Piano(Keys::Low(n)))),
    };
    x = stepper(d, v, (x + 6., ky, kh), &low, parts);
    if s.board == Shape::Piano {
        let count = arrange::count(s.octaves as usize, "octave");
        x = stepper(d, v, (x, ky, kh), &count, [-1, 1].map(|n| Action::Piano(Keys::Wide(n))));
    }
    let end = switch(d, v, Action::Piano(Keys::Latch), (x, ky, 60., kh), "Latch", v.piano.latch);
    let end = switch(d, v, hands::command("keys.slides"), (end, ky, 60., kh), "Slides", s.slides);
    let end = switch(d, v, hands::command("keys.strike"), (end, ky, 96., kh), s.strike.name(), false);
    let scale = v.studio.board_scale().told();
    use lang::Name::{Own, Word};
    let said: &[lang::Name<'_>] = match (s.board, s.slides) {
        (Shape::Scale, _) => &[Own(&scale)],
        (_, true) => &[
            Word("Lower is louder. Slide along the keys to bend, up and down for the timbre"),
            Word("Lower is louder. Slide to bend, up and down for the timbre"),
            Word("Lower is louder. Slide to bend"),
        ],
        (_, false) => &[Word("Lower is louder. Slide to play the keys on the way"), Word("Lower is louder")],
    };
    let (said, size) = told(d, said, 11., w - end - 20.);
    d.text(end + 6., ky + kh / 2., size, said, MID);

    let (x, top, w, h) = (12., y + BAR, w - 24., (h - BAR - 8.).max(40.));
    d.rect(x - 2., top - 2., w + 4., h + 4., 4., INK);
    match v.studio.board(x, top, w, h) {
        Board::Piano(keys) => piano::keyboard(d, v, &keys),
        Board::Pads(all, _) => all.iter().for_each(|c| pad(d, v, c)),
    }
    d.hit(Action::Touch(Part::Board), x, top, w, h);
    for m in v.studio.board_marks() {
        // Where a finger went down, and where it is: it covers its own key.
        let (fx, fy) = m.from;
        if (m.cents, m.timbre) != (0, 0) {
            d.path(&[(fx, fy), m.at], 2., HOT);
            let text = told!("{what:+.1} st   {with:+.0}%", what = m.cents as f32 / 100., with = m.timbre as f32 / 10.);
            let tw = d.measure(&text, 11.) + 16.;
            let tx = (m.at.0 - tw / 2.).clamp(x, x + w - tw);
            let ty = (m.at.1 - 62.).max(top);
            d.bezel(tx, ty, tw, 20., 4., HOT, PANEL);
            d.center(tx + tw / 2., ty + 10., 11., &text, TEXT);
        }
        d.arc(m.at.0, m.at.1, 17., 0., 360., 2., HOT);
    }
}
fn pad(d: &mut Draw<'_>, v: &View<'_>, c: &Cell) {
    let hue = current(v).map_or(RED, |(i, _)| hue(v, i));
    let kit = v.settings.board == Shape::Kit;
    let own = if kit { v.studio.board_name(c.key) } else { None };
    let lit = v.piano.lit(c.key);
    // The root stands out, and notes outside the key step back.
    let share = match (kit, c.root, c.inside) {
        (true, ..) if own.is_some() => 0.3,
        (true, ..) => 0.,
        (_, true, _) => 0.45,
        (_, _, true) => 0.16,
        _ => 0.,
    };
    let base = if share > 0. { mix(PANEL, hue, share) } else { WELL };
    let face = if lit { hue } else { base };
    d.bezel(c.x, c.y, c.w, c.h, 5., if lit { TEXT } else { EDGE }, face);
    let ink = ink_on(face);
    let note = name(c.key);
    let label = own.unwrap_or_else(|| note.clone());
    let label = fit(d, &label, 12., c.w - 10.);
    let mid = c.y + c.h / 2.;
    if kit && label != note {
        d.center(c.x + c.w / 2., mid - 7., 12., &label, ink);
        d.center(c.x + c.w / 2., mid + 8., 10., &note, ink);
    } else {
        d.center(c.x + c.w / 2., mid, 12., &label, ink);
    }
}
