// SPDX-License-Identifier: GPL-3.0-or-later
//! Rows of steps as lanes. A step is as wide in every row, so that rows of
//! other lengths can be told apart at a glance. The strokes of a strum are one
//! high row of the same kind.
use super::*;
use crate::{
    session::notefx::{
        rows::{at, own, CELL, ROWS},
        strokes::{strum, Strings, Way, STROKE},
        Device,
    },
    studio::rows::{field_name, Part, Sight},
};

/// What the pointer is on, in words.
pub(in crate::workspace) fn describe(v: &View<'_>, part: Part) -> String {
    let strum = v
        .note
        .as_ref()
        .is_some_and(|n| n.device.kind == Kind::Strum);
    match part {
        Part::Cell(_, s) if strum => told!(
            "Stroke {number}: click goes on to the next kind, drag up or down for its value, right click makes it a rest",
            number = s + 1
        ),
        Part::Cell(r, s) => told!(
            "Row {number}, step {number2}: click changes it, drag up or down for its value, right click clears it",
            number = r + 1,
            number2 = s + 1
        ),
        Part::Row(r) => told!("Row {number}: click chooses it, right click mutes it", number = r + 1),
        Part::Mute(r) => told!("Row {number}: mute it or let it play", number = r + 1),
    }
}
/// Height of the numbers above the lanes.
const HEAD: f32 = 14.;
const NAME: f32 = 92.;
/// The least steps that share the width.
const LEAST: usize = 16;

/// The page: its controls at the left, and the lanes in the rest of it.
pub(super) fn page(
    d: &mut Draw<'_>,
    v: &View<'_>,
    n: &Device,
    sight: Sight,
    (w, y, h): (f32, f32, f32),
) {
    let left = d.px((w * 0.46).clamp((w * 0.5).min(540.), 680.));
    tiles(d, v, left, y, h, NARROW, 3);
    let (x, y, h) = (left - 2., y + 8., h - 16.);
    let side = w - left - 10.;
    screen(d, x, y, side, h);
    let accent = match n.on && !n.off {
        true => hue(v, v.selected),
        false => DIM,
    };
    d.clip(x + 1., y + 1., side - 2., h - 2.);
    let area = (x + 8., y + 5., side - 16., h - 9.);
    match n.kind {
        Kind::Strum => strokes(d, v, n, Some(sight), area, accent),
        _ => draw(d, v, n, Some(sight), area, accent),
    }
    d.restore();
}

/// The lanes. Without `sight` it is a picture on another page.
pub(super) fn draw(
    d: &mut Draw<'_>,
    v: &View<'_>,
    n: &Device,
    sight: Option<Sight>,
    (x, y, w, h): Area,
    accent: u32,
) {
    let track = v.session.tracks.get(v.selected);
    let field = sight.map_or(1, |s| s.field);
    let name = if sight.is_some() { NAME } else { 20. };
    let (left, wide) = (d.px(x + name), w - name);
    let most = (0..ROWS).map(|r| n.row_steps(r)).max().unwrap_or(LEAST);
    let count = most.max(LEAST);
    let edge = |d: &Draw<'_>, i: usize| d.px(left + wide * i as f32 / count as f32);
    // As many numbers as there is room for.
    let each = wide / count as f32;
    let every = [1, 4, 8, 16]
        .into_iter()
        .find(|k| *k as f32 * each >= 22.)
        .unwrap_or(16);
    for i in (0..count).step_by(every) {
        let at = edge(d, i);
        d.text(at + 1., y + 5., 9., (i + 1).to_string(), DIM);
    }
    if let Some(s) = sight {
        d.text(x, y + 5., 9., field_name(n, s.field), MID);
    }
    let tall = ((h - HEAD) / ROWS as f32).max(8.);
    let (ux, uy) = d.unit();
    for r in 0..ROWS {
        let top = d.py(y + HEAD + r as f32 * tall);
        let low = d.py(y + HEAD + (r + 1) as f32 * tall) - 2. * uy;
        let high = low - top;
        let mid = d.py((top + low) / 2.);
        let q = |k: usize| n.get(at(r, k));
        let mute = q(own::MUTE) != 0;
        let chosen = sight.is_some_and(|s| s.row == r);
        if sight.is_some() {
            let part = Action::Rows(Part::Row(r as u8));
            let face = match (chosen, heat(v, part) > 0.) {
                (true, _) => RAISED,
                (_, true) => PANEL,
                _ => WELL,
            };
            d.rect(x, top, name - 4., high, 2., face);
            if chosen {
                d.rect(x, top, 3., high, 1., HOT);
            }
            let ink = if chosen { TEXT } else { MID };
            d.text(x + 5., mid, 10., (r + 1).to_string(), DIM);
            let says = match q(own::PLAYS) {
                0 => {
                    let key = q(own::KEY);
                    let pad = track.and_then(|t| hit_name(t, key as u8));
                    pad.unwrap_or_else(|| n.kind.specs()[at(r, own::KEY)].show(key))
                }
                how => n.kind.specs()[at(r, own::PLAYS)].show(how),
            };
            let says = fit(d, &says, 10., name - 40.);
            d.text(x + 15., mid, 10., &says, ink);
            d.hit(part, x, top, name - 4., high);
            // Lit while it plays.
            let lamp = Action::Rows(Part::Mute(r as u8));
            let at = x + name - 14.;
            let hot = heat(v, lamp) > 0.;
            d.circle(at, mid, 4.5, if hot { LIFT } else { INK });
            match mute {
                true => hollow(d, at, mid, 4.),
                false => d.circle(at, mid, 4., accent),
            }
            d.hit(lamp, x + name - 23., top, 19., high);
        } else {
            d.text(x, mid, 9., (r + 1).to_string(), DIM);
        }
        let steps = n.row_steps(r);
        let head = sight.and_then(|s| s.heads).and_then(|h| h[r]);
        for i in 0..count {
            let (from, to) = (edge(d, i), edge(d, i + 1));
            let (cw, own_) = (to - from - ux, i < steps);
            let back = match (own_, i / 4 % 2 == 0) {
                (false, _) => WELL,
                (_, true) => PANEL,
                _ => BASE,
            };
            d.rect(from, top, cw, high, 0., back);
            if !own_ {
                continue;
            }
            let c = n.cell(r, i);
            let under = head == Some(i as u8);
            if under {
                d.rect(from, top, cw, high, 0., FAINT);
            }
            if c.on {
                let spec = &CELL[field];
                let share = match field {
                    0 | 5 => 1.,
                    f => {
                        let (low, high) = (spec.min as f32, spec.max as f32);
                        (c.get(f) as f32 - low) / (high - low)
                    }
                };
                let room = high - 2. * uy;
                let bar = d.py(low - uy - (room * share).max(2. * uy));
                let long = match c.tie {
                    true => 1.,
                    false => c.gate as f32 / 100.,
                };
                let ink = match (mute, under) {
                    (true, _) => DIM,
                    (_, true) => LIFT,
                    _ => mix(BASE, accent, 0.35 + 0.65 * c.chance as f32 / 100.),
                };
                let whole = d.px(from + (cw * long).max(2. * ux)) - from;
                d.rect(from, bar, whole.min(cw), low - uy - bar, 0., ink);
                // Every repeat has a gap ahead of it, where there is room.
                let times = c.repeats as usize;
                if times > 1 && cw / times as f32 >= 2. * ux {
                    for k in 1..times {
                        let at = d.px(from + cw * k as f32 / times as f32);
                        d.rect(at, bar, ux, low - uy - bar, 0., back);
                    }
                }
                if c.tie {
                    // A bridge to the next step.
                    d.rect(from, low - 2. * uy, to - from + 2. * ux, 2. * uy, 0., TEXT);
                }
            } else if field != 0 && c.velocity != 100 {
                // It remembers what it had.
                d.rect(from + ux, mid, (cw - 2. * ux).max(ux), uy, 0., FAINT);
            }
            if let Some(s) = sight {
                let a = Action::Rows(Part::Cell(r as u8, i as u8));
                let hot = heat(v, a) > 0.;
                if chosen && s.step == i {
                    match s.focus {
                        true => ring(d, (from, top, cw, high), TEXT),
                        false => corners(d, (from, top, cw, high), MID),
                    }
                } else if hot {
                    ring(d, (from, top, cw, high), DIM);
                }
                d.hit(a, from, top, to - from, high + 2. * uy);
            }
        }
    }
}
/// The pattern of a strum: the way of the hand, the value on the page as a bar
/// and the strings that it meets. Without `sight` it is a picture elsewhere.
pub(super) fn strokes(
    d: &mut Draw<'_>,
    v: &View<'_>,
    n: &Device,
    sight: Option<Sight>,
    (x, y, w, h): Area,
    accent: u32,
) {
    let count = n.stroke_count();
    // A few strokes are not drawn out over the whole width.
    let places = count.max(8);
    let edge = |d: &Draw<'_>, i: usize| d.px(x + w * i as f32 / places as f32);
    let field = sight.map_or(1, |s| s.field % STROKE.len());
    let used = n.get(strum::PATTERN) != 0;
    let (ux, uy) = d.unit();
    if let Some(s) = sight {
        let mut text = say(field_name(n, s.field)).to_string();
        if !used {
            text += lang::say("   •   No pattern is used. Change a stroke to turn it on");
        }
        let text = fit(d, &text, 10., w);
        d.text(x, y + 6., 10., &text, MID);
    }
    let top = d.py(y + if sight.is_some() { 14. } else { 0. });
    let low = d.py(y + h) - uy;
    let every = if w / places as f32 >= 18. { 1 } else { 4 };
    // The number, the way of the hand, the bar, and four strings below.
    let hand = d.py(top + 12.);
    let bars = d.py(hand + ((low - hand) * 0.22).clamp(14., 34.));
    let strings = d.py(low - ((low - hand) * 0.2).clamp(12., 28.));
    for i in 0..count {
        let (from, to) = (edge(d, i), edge(d, i + 1));
        let cw = to - from - ux;
        let s = n.stroke(i);
        let under = sight.and_then(|s| s.heads).and_then(|h| h[0]) == Some(i as u8);
        let back = match (under, i / 4 % 2 == 0) {
            (true, _) => FAINT,
            (_, true) => PANEL,
            _ => BASE,
        };
        d.rect(from, top, cw, low - top, 0., back);
        if i % every == 0 {
            let ink = if under { LIFT } else { DIM };
            d.center(from + cw / 2., top + 6., 9., (i + 1).to_string(), ink);
        }
        let ink = match (used, under, s.way) {
            (false, ..) => DIM,
            (_, true, _) => LIFT,
            (.., Way::Muted) => ORANGE,
            _ => accent,
        };
        // The way of the hand.
        let (cx, a, b) = (d.px(from + cw / 2.), hand + 3., bars - 3.);
        let r = ((b - a) * 0.4).min(cw * 0.32).max(2.);
        match s.way {
            Way::Down | Way::Up => {
                let (tail, tip) = match s.way {
                    Way::Down => (a, b),
                    _ => (b, a),
                };
                let to = if tip > tail { -r } else { r };
                d.line(cx, tail, cx, tip, 2., ink);
                d.line(cx - r, tip + to, cx, tip, 2., ink);
                d.line(cx + r, tip + to, cx, tip, 2., ink);
            }
            Way::Muted => {
                let m = (a + b) / 2.;
                d.line(cx - r, m - r, cx + r, m + r, 2., ink);
                d.line(cx - r, m + r, cx + r, m - r, 2., ink);
            }
            Way::Rest => d.rect(cx - r, d.py((a + b) / 2.), 2. * r, uy, 0., DIM),
        }
        let sounds = s.way != Way::Rest;
        // A choice fills the bar, as there is nothing to measure.
        let spec = &STROKE[field];
        let share = match field {
            1 | 2 => {
                let (low, high) = (spec.min as f32, spec.max as f32);
                (s.get(field) as f32 - low) / (high - low)
            }
            _ => 1.,
        };
        let room = strings - bars - 4. * uy;
        let bar = d.py(strings - 2. * uy - (room * share).max(2. * uy));
        d.rect(from + 2. * ux, bars, cw - 4. * ux, room + 2. * uy, 0., WELL);
        if sounds {
            let high = strings - 2. * uy - bar;
            let tone = mix(WELL, ink, if matches!(field, 0 | 3) { 0.35 } else { 0.9 });
            d.rect(from + 2. * ux, bar, cw - 4. * ux, high, 0., tone);
            if sight.is_some() && cw >= 26. {
                let text = spec.show(s.get(field));
                let text = fit(d, &text, 9., cw - 4.);
                let ink = if share > 0.6 && !matches!(field, 0 | 3) {
                    INK
                } else {
                    TEXT
                };
                let at = if share > 0.6 { bar + 7. } else { bar - 7. };
                d.center(cx, at.max(bars + 7.), 9., &text, ink);
            }
        }
        // The highest string is the upper one.
        for k in 0..4 {
            let at = d.py(strings + 3. + (low - strings - 6.) * k as f32 / 3.);
            let meets = match s.strings {
                Strings::All => true,
                Strings::Upper => k < 2,
                Strings::Lower => k > 1,
            };
            let ink = if meets && sounds { ink } else { FAINT };
            d.rect(from + 2. * ux, at, cw - 4. * ux, uy, 0., ink);
        }
        if let Some(s) = sight {
            let a = Action::Rows(Part::Cell(0, i as u8));
            if s.step == i {
                match s.focus {
                    true => ring(d, (from, top, cw, low - top), TEXT),
                    false => corners(d, (from, top, cw, low - top), MID),
                }
            } else if heat(v, a) > 0. {
                ring(d, (from, top, cw, low - top), DIM);
            }
            d.hit(a, from, top, to - from, low - top);
        }
    }
}
/// A frame of one pixel on the inside.
fn ring(d: &mut Draw<'_>, (x, y, w, h): Area, ink: u32) {
    let (ux, uy) = d.unit();
    d.rect(x, y, w, uy, 0., ink);
    d.rect(x, y + h - uy, w, uy, 0., ink);
    d.rect(x, y, ux, h, 0., ink);
    d.rect(x + w - ux, y, ux, h, 0., ink);
}
