// SPDX-License-Identifier: GPL-3.0-or-later
//! What the colours of notes stand for, in a line above the piano roll.
use super::*;
use crate::studio::{
    notelook::{leveled, numbered},
    roll::{tools::Act, Area, Key, Part},
};

pub(super) const HEIGHT: f32 = 15.;
/// Notes that are asked for their colour at most.
const MOST: usize = 20_000;

/// Colours in use with their names, in the order of their numbers.
pub(super) fn entries(v: &View<'_>, c: u32) -> Vec<(u32, String)> {
    let roll = v.roll;
    let tint = v.studio.note_look().tint;
    if tint == Tint::Pitch {
        let key = roll.key_in_view();
        let name = |k: u8| match key {
            Some(m) => m.letter(k.into()).to_string(),
            None => crate::session::key::note_name(k, None)
                .trim_end_matches(|c: char| c.is_ascii_digit() || c == '-')
                .into(),
        };
        return (0..12).map(|k| (numbered(k.into()), name(k))).collect();
    }
    let inks = layers::Inks::new(v, c);
    // Those of several tracks may have the same number and mean another thing.
    let mut seen: Vec<(Option<u16>, u32, String)> = vec![];
    let mut known: std::collections::HashSet<(Option<u16>, u16, u8)> = Default::default();
    for n in roll.notes().iter().take(MOST) {
        let (ink, real) = inks.at(n);
        let sort = ink.sort(&real);
        let key = if tint == Tint::Layer { real.key } else { 0 };
        if known.insert((sort, n.ops.layer, key)) {
            let entry = (sort, ink.of(&real), ink.name(&real));
            if !entry.2.is_empty() && !seen.contains(&entry) {
                seen.push(entry);
            }
        }
    }
    seen.sort_by_key(|e| (e.0.is_none(), e.0));
    seen.into_iter().map(|e| (e.1, e.2)).collect()
}
pub(super) fn draw(d: &mut Draw<'_>, v: &View<'_>, a: Area, c: u32) {
    let tint = v.studio.note_look().tint;
    let act = Action::Roll(Part::Do(Key::Desk(Act::Tint, 1)));
    let mid = a.y + a.h / 2.;
    d.rect(a.x, a.y, a.w, a.h, 0., mix(PANEL, RAISED, heat(v, act)));
    let end = a.x + a.w - 6.;
    d.clip(a.x, a.y, a.w, a.h);
    d.text(a.x + 6., mid, 9., tint.name(), MID);
    let mut x = a.x + 14. + d.measure(tint.name(), 9.);
    let chip = |d: &mut Draw<'_>, x: f32, ink: u32| {
        d.rect(x, d.py(mid - 4.), 8., 8., 1., mix(ink, TEXT, 0.4));
        d.rect(x + 1., d.py(mid - 4.) + 1., 6., 6., 0., ink);
    };
    if tint == Tint::Velocity {
        for level in [1u8, 32, 64, 96, 127] {
            chip(d, x, leveled(level));
            let word = level.to_string();
            d.text(x + 12., mid, 9., &word, TEXT);
            x += 22. + d.measure(&word, 9.);
        }
    } else {
        let all = entries(v, c);
        for (i, (ink, name)) in all.iter().enumerate() {
            let name = fit(d, name, 9., 90.);
            let w = 22. + d.measure(&name, 9.);
            let left = all.len() - i;
            let more = told!("{left} more", left);
            let need = if left > 1 {
                d.measure(&more, 9.) + 10.
            } else {
                0.
            };
            if x + w - 10. + need > end {
                d.text(x, mid, 9., &more, MID);
                break;
            }
            chip(d, x, *ink);
            d.text(x + 12., mid, 9., &name, TEXT);
            x += w;
        }
    }
    d.restore();
    d.hit(act, a.x, a.y, a.w, a.h);
}
