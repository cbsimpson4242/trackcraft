// SPDX-License-Identifier: GPL-3.0-or-later
//! The list of what a control can be, at the control. What it holds and where
//! it lies is worked out in `studio/choices.rs`. Only lines in view are drawn.
use super::{palette, *};
use crate::{
    bridge::Spot,
    studio::choices::{Choices, Line, PAD},
};

/// Left of the names, where the tick stands.
const GUTTER: f32 = 24.;
const MARGIN: f32 = 8.;
const LEAST: f32 = 120.;
const MOST: f32 = 440.;

pub(super) fn draw(d: &mut Draw<'_>, v: &View<'_>, w: f32, h: f32) {
    let Some(c) = &v.desk.choices else {
        return;
    };
    d.hit(Action::Overlay(Spot::Backdrop), 0., 0., w, h);
    let (x, wide) = across(d, c, w);
    let (y, high) = c.place(h);
    let (x, y) = (d.px(x), d.py(y));
    d.bezel(x - 1., y - 1., wide + 2., high + 2., 7., INK, INK);
    d.bezel(x, y, wide, high, 6., FRAME, PANEL);
    d.hit(Action::Overlay(Spot::Panel), x, y, wide, high);
    let mut top = y;
    if c.spot.is_none() {
        let title = fit_bold(d, &c.title, 12., wide - 24.);
        d.bold(x + 12., y + 15., 12., &title, TEXT);
        top += 24.;
    }
    if c.field() {
        let (fx, fy, fw) = (x + PAD, top + PAD, wide - 2. * PAD);
        palette::field(d, fx, fy, fw, 28., &c.query, "Type to narrow", true);
        d.hit(Action::Overlay(Spot::Field), fx, fy, fw, 28.);
    }
    if c.found.is_empty() {
        let cy = y + c.above() + 15.;
        d.center(x + wide / 2., cy, 12., "Nothing matches", MID);
        return;
    }
    let first = y + c.above();
    let room = c.room(h);
    let seen = c.seen(room);
    let bar = seen.len() < c.lines.len();
    let (left, width) = (x + PAD, wide - 2. * PAD - if bar { 8. } else { 0. });
    lines(d, v, c, seen.clone(), (left, first, width));
    if bar {
        let (top, shown, all) = (seen.start, seen.len(), c.lines.len());
        palette::thumb(d, x + wide - PAD - 4., first, room, top, shown, all);
    }
}
/// From where to where it goes: as wide as its longest text, at the control.
fn across(d: &Draw<'_>, c: &Choices, w: f32) -> (f32, f32) {
    let texts = c.wide.iter().map(|t| d.measure(t, 12.));
    let hues = c.rows.iter().any(|r| r.hue.is_some());
    let more = GUTTER + 2. * PAD + 20. + if hues { 18. } else { 0. };
    let most = MOST.min(w - 2. * MARGIN);
    let want = texts.fold(0., f32::max) + more;
    let want = want.max(c.spot.map_or(0., |s| s[2]));
    let least = if c.field() { 190. } else { LEAST };
    let wide = want.ceil().clamp(least, most.max(least));
    let x = c.spot.map_or((w - wide) / 2., |s| s[0]);
    (x.clamp(MARGIN, (w - MARGIN - wide).max(MARGIN)), wide)
}
fn lines(
    d: &mut Draw<'_>,
    v: &View<'_>,
    c: &Choices,
    seen: std::ops::Range<usize>,
    (x, top, w): (f32, f32, f32),
) {
    let mut y = top;
    for n in seen.clone() {
        let line = c.lines[n];
        let high = Choices::height(line);
        let cy = y + high / 2.;
        match line {
            Line::Head(k) => {
                let group = &c.rows[c.found[k]].group;
                let group = fit_bold(d, group, 10., w - 16.);
                d.bold(x + 7., cy + 2., 10., &group, MID);
            }
            Line::Row(k) => {
                let i = c.found[k];
                let r = &c.rows[i];
                // The reason below belongs to the row.
                let whys = c.lines[n + 1..seen.end].iter();
                let more = whys.take_while(|l| matches!(l, Line::Why(..))).count();
                let all = high + more as f32 * Choices::height(Line::Why(0, 0));
                let a = Action::Overlay(Spot::Row((n - seen.start) as u16));
                if k == c.at {
                    d.bezel(x, y, w, all, 4., mix(RED, INK, 0.35), TINT);
                    d.rect(x + 1., y + 4., 3., all - 8., 1., RED);
                } else if heat(v, a) > 0. {
                    d.rect(x, y, w, all, 4., RAISED);
                }
                d.hit(a, x, y, w, all);
                let ink = if r.why.is_some() { DIM } else { TEXT };
                if c.now == Some(i) {
                    let (tx, ty) = (d.px(x + 9.), d.py(cy));
                    d.path(&[(tx, ty), (tx + 3., ty + 3.5), (tx + 9., ty - 4.)], 1.8, ink);
                }
                let mut left = x + GUTTER;
                if let Some(hue) = r.hue {
                    d.rect(left, cy - 5., 10., 10., 2., tint(hue, i));
                    left += 18.;
                }
                let name = fit(d, &r.name, 12., x + w - 8. - left);
                d.text(left, cy, 12., &name, ink);
            }
            Line::Why(k, part) => {
                let text = c.why(c.found[k], part);
                d.text(x + GUTTER, cy - 2., 10., text, HOT);
                if n == seen.start {
                    let a = Action::Overlay(Spot::Row(0));
                    d.hit(a, x, y, w, high);
                }
            }
        }
        y += high;
    }
}
