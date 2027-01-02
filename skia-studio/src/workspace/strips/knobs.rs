// SPDX-License-Identifier: GPL-3.0-or-later
//! The eight remote controls on a strip: the name of their page between two
//! arrows, and a line for each, as long as it is turned up.
use super::super::{mixer::line_h, *};
use crate::session::control::SLOTS;
use crate::studio::{
    mixer::{Part, Spot, Strip},
    strips::knobs::Leaf,
};

/// Lines that all of it takes.
pub const LINES: usize = SLOTS + 1;
/// Fewer than these are of no use.
pub const LEAST: usize = 3;

pub fn describe(leaf: Leaf) -> &'static str {
    match leaf {
        Leaf::Back => "Previous page of remote controls. Right-click takes the next one",
        Leaf::On => "Next page of remote controls. Right-click goes back one",
        Leaf::Name => "Page of the remote controls. Click lists the others, double-click opens the page that sets them up",
        Leaf::Rest(_) => "Remote controls that are out of sight here. Click shows the next ones",
    }
}
/// `focus` is what has the focus on this strip, and `keys` whether it is seen.
pub fn draw(
    d: &mut Draw<'_>,
    v: &View<'_>,
    (n, s): (usize, &Strip),
    (x, y, w): (f32, f32, f32),
    lines: usize,
    (focus, keys): (Option<Spot>, bool),
) {
    let id = n as u16;
    let part = Action::Strip;
    let Some(head) = v.studio.knobs_head(s.lane) else {
        d.text(
            x + 4.,
            y + 7.5,
            10.,
            &fit(d, "No remotes", 10., w - 8.),
            DIM,
        );
        return;
    };
    let on = keys && focus == Some(Spot::Page);
    let rim = if on { TEXT } else { EDGE };
    d.bezel(x, y, w, line_h() - 2., 2., rim, PANEL);
    let wide = room::or(15., room::LEAST);
    let mid = y + (line_h() - 2.) / 2.;
    let many = head.count > 1 || matches!(s.lane, crate::studio::mixer::Lane::Track(_));
    for (leaf, left, tip) in [(Leaf::Back, x, -1.), (Leaf::On, x + w - wide, 1.)] {
        if !many {
            continue;
        }
        let a = part(Part::Page(id, leaf));
        let ink = mix(MID, TEXT, heat(v, a) * 2.);
        let (cx, cy) = (d.px(left + wide / 2.), d.py(mid));
        let shape = [
            (cx - 2. * tip, cy - 4.),
            (cx + 3. * tip, cy),
            (cx - 2. * tip, cy + 4.),
        ];
        d.poly(&shape, ink);
    }
    let name = match head.name.as_str() {
        "" => format!("Page {}", head.at + 1),
        name => name.to_string(),
    };
    let a = part(Part::Page(id, Leaf::Name));
    let text = fit(d, &name, 10., w - 2. * wide - 2.);
    d.center(x + w / 2., mid, 10., &text, mix(MID, TEXT, heat(v, a) * 2.));
    d.hit(a, x + wide, y - 1., w - 2. * wide, line_h());
    if many {
        d.hit(part(Part::Page(id, Leaf::Back)), x, y - 1., wide, line_h());
        d.hit(
            part(Part::Page(id, Leaf::On)),
            x + w - wide,
            y - 1.,
            wide,
            line_h(),
        );
    }
    // As many as there is room for, with a line that goes on to the others.
    let room = lines - 1;
    let all = room >= SLOTS;
    let size = if all { SLOTS } else { room - 1 };
    let at = match focus {
        Some(Spot::Knob(k)) => k.min(SLOTS - 1),
        _ => 0,
    };
    let first = at / size * size;
    let shown = size.min(SLOTS - first);
    for i in 0..shown {
        let k = first + i;
        let ly = y + (i + 1) as f32 * line_h();
        let on = keys && focus == Some(Spot::Knob(k));
        let Some(knob) = v.studio.strip_knob(s.lane, k) else {
            let rim = if on { TEXT } else { EDGE };
            d.bezel(x, ly, w, line_h() - 2., 2., rim, PANEL);
            continue;
        };
        let a = part(Part::Knob(id, k as u8));
        let hot = heat(v, a);
        let rim = if on { TEXT } else { mix(EDGE, FAINT, hot) };
        let high = line_h() - 2.;
        d.bezel(x, ly, w, high, 2., rim, WELL);
        let long = (w - 2.) * knob.value.clamp(0., 1.);
        d.rect(x + 1., ly + 1., long, high - 2., 1., SEND_BAR);
        // Its value takes the place of the name while it is turned or chosen.
        let moving = hot > 0.4 || on;
        let text = if moving { &knob.text } else { &knob.name };
        let sign = v.studio.strip_sign(a);
        let text = fit(d, text, 10., w - if sign.is_some() { 22. } else { 8. });
        d.text(x + 4., ly + high / 2., 10., &text, TEXT);
        if let Some((sign, wants)) = sign {
            super::bar_mark(d, x + 1., ly + 1., w - 2., line_h() - 4., wants);
            super::lamp(d, x + w - 7., ly + high / 2., sign);
        }
        d.hit(a, x, ly - 1., w, line_h());
    }
    if !all {
        let next = (first + size) % SLOTS;
        let next = if next < first { 0 } else { next };
        let a = part(Part::Page(id, Leaf::Rest(next as u8)));
        let ly = y + room as f32 * line_h();
        let ink = mix(DIM, TEXT, heat(v, a) * 2.);
        d.text(
            x + 4.,
            ly + 7.5,
            10.,
            &format!("{} more", SLOTS - shown),
            ink,
        );
        d.hit(a, x, ly - 1., w, line_h());
    }
}
