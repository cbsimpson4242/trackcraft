// SPDX-License-Identifier: GPL-3.0-or-later
//! The bar with pinned commands. What it does is in `studio/pins.rs`.
use super::*;
use crate::studio::{commands::registry, pins::Part};

/// Height of the bar, more where fingers work it.
pub const PINS: f32 = 30.;

/// How a button is wide with this name on it.
fn wide(d: &Draw<'_>, name: impl Show) -> f32 {
    let name = &name.said();
    let least = room::or(44., room::LEAST + 10.);
    (d.measure(name, 11.) + 20.).clamp(least, 168.).ceil()
}
pub(super) fn draw(d: &mut Draw<'_>, v: &View<'_>, w: f32, y: f32) {
    let h = v.studio.pins_room();
    let bar = &v.desk.pins;
    d.rect(0., y, w, h, 0., BASE);
    d.rect(0., y, w, 1., 0., EDGE);
    d.hit(Action::Pins(Part::Ground), 0., y, w, h);
    let (ky, kh) = (y + room::or(4., 2.), h - room::or(7., 3.));
    let small = room::or(24., room::LEAST);
    let all = bar.commands();
    let names: Vec<_> = all.iter().map(|i| registry().list[*i].name.text()).collect();
    let widths: Vec<f32> = names.iter().map(|n| wide(d, n) + 4.).collect();
    // The button that adds others is always there, at the end of the row.
    let (left, right) = (8., w - 8. - small);
    let whole = widths.iter().sum::<f32>() <= right - left - 4.;
    let (from, to) = match whole {
        true => (left, right),
        false => (left + small + 4., right - small - 8.),
    };
    let fits = |first: usize| {
        let mut x = from;
        let ends = widths[first..].iter().take_while(|n| {
            x += **n;
            x <= to
        });
        ends.count().max(1)
    };
    let mut first = 0;
    if !whole {
        first = bar.first.get().min(all.len() - 1);
        if let Some(at) = bar.focus.map(|at| at.min(all.len() - 1)) {
            first = first.min(at);
            while first + fits(first) <= at {
                first += 1;
            }
        }
        // No room stays empty at the end.
        while first > 0 && first - 1 + fits(first - 1) >= all.len() {
            first -= 1;
        }
    }
    bar.first.set(first);
    let shown = if whole { all.len() } else { fits(first).min(all.len() - first) };
    let point = v.studio.pins_point();
    let mut x = from;
    for k in first..first + shown {
        let part = Part::Button(all[k] as u16);
        let a = Action::Pins(part);
        let bw = widths[k] - 4.;
        if point == Some(part) {
            ring(d, x, ky, bw, kh);
        }
        let held = v.studio.pins_held() == Some(all[k] as u16);
        key(d, x, ky, bw, kh, held, LIT, heat(v, a));
        let name = fit(d, lang::own(&names[k]), 11., bw - 12.);
        let off = v.studio.command_blocked(all[k]).is_some();
        let ink = if held { HOT } else if off { DIM } else { TEXT };
        d.center(x + bw / 2., ky + kh / 2., 11., &name, ink);
        d.hit(a, x, ky, bw, kh);
        x += widths[k];
    }
    if !whole {
        let last = first + shown == all.len();
        for (on, bx, end) in [(false, left, first == 0), (true, right - small - 4., last)] {
            let a = Action::Pins(Part::More(on));
            key(d, bx, ky, small, kh, false, LIT, heat(v, a));
            let (cx, cy) = (d.px(bx + small / 2.), d.py(ky + kh / 2.));
            let way = if on { 3. } else { -3. };
            let ink = if end { DIM } else { TEXT };
            d.poly(&[(cx - way, cy - 5.), (cx + way, cy), (cx - way, cy + 5.)], ink);
            d.hit(a, bx, ky, small, kh);
        }
    }
    if all.is_empty() {
        let text = fit(d, "No commands are pinned yet. Choose + for a list of all", 11., right - left - 12.);
        d.text(left + 4., ky + kh / 2., 11., &text, MID);
    }
    let a = Action::Pins(Part::Add);
    if point == Some(Part::Add) {
        ring(d, right, ky, small, kh);
    }
    key(d, right, ky, small, kh, false, LIT, heat(v, a));
    let (cx, cy) = (d.px(right + small / 2.), d.py(ky + kh / 2.));
    let (ux, uy) = d.unit();
    d.rect(cx - 4., cy, 8. + ux, uy, 0., TEXT);
    d.rect(cx, cy - 4., ux, 8. + uy, 0., TEXT);
    d.hit(a, right, ky, small, kh);
}
/// Around the button with the keys.
fn ring(d: &mut Draw<'_>, x: f32, y: f32, w: f32, h: f32) {
    d.rect(x - 2., y - 2., w + 4., h + 4., 5., TEXT);
    d.rect(x - 1., y - 1., w + 2., h + 2., 4., INK);
}
/// A small pin in a row of a list: whether its command is on the bar.
pub(super) fn mark(d: &mut Draw<'_>, v: &View<'_>, a: Action, (x, y, w, h): (f32, f32, f32, f32), on: bool) {
    let hot = heat(v, a);
    let ink = match on {
        true => HOT,
        false => mix(FAINT, TEXT, hot),
    };
    let (cx, cy) = (d.px(x + w / 2.), d.py(y + h / 2.));
    d.rect(cx - 3., cy - 7., 7., 6., 1., ink);
    if !on {
        d.rect(cx - 2., cy - 6., 5., 4., 0., mix(PANEL, RAISED, hot));
    }
    d.rect(cx - 5., cy - 1., 11., 2., 0., ink);
    d.rect(cx, cy + 1., 1., 6., 0., ink);
    d.hit(a, x, y, w, h);
}
