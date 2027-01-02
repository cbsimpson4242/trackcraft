// SPDX-License-Identifier: GPL-3.0-or-later
//! Automation clips in their lanes: a body behind the curve, and above it a
//! title with the name and small signs for what is special about each.
use super::{curve::Envelope, *};
use crate::{
    audio::automation::{Layer, Owner, Param},
    session::autoclips::Block,
    studio::strands::{
        blocks::{Deed, Grip, BUTTONS},
        How, Seen,
    },
};

fn color(own: u32, b: &Block) -> u32 {
    match b.color {
        0 => own,
        n => launcher::swatch(n),
    }
}
/// What a title is written on: as much of the colour as leaves it readable.
fn ground(ink: u32) -> u32 {
    let steps = (9..20).map(|k| mix(ink, PANEL, k as f32 / 20.));
    let mut good = steps.filter(|c| crate::theme::ratio(TEXT, *c) >= 7.1);
    good.next().unwrap_or(PANEL)
}
/// The blocks that are in view, with their edges on the screen.
fn seen<'a>(axis: &'a Axis, all: &'a [Block]) -> impl Iterator<Item = (&'a Block, f32, f32)> {
    let to = (axis.start + axis.span).max(0.) as u64 + 1;
    let first = all.partition_point(|b| (b.end() as f64) < axis.start);
    let all = all[first..].iter().take_while(move |b| b.at < to);
    all.map(|b| (b, axis.at(b.at as f64), axis.at(b.end() as f64)))
}
/// The buttons that there is room for. If that is not all of them, the last one
/// goes on to the others.
pub(super) fn buttons(d: &Draw<'_>, room: f32, page: usize) -> Vec<Deed> {
    let mut all = pages(room, |b| (d.measure(b.name(), 10.) + 14.).round() + 3.);
    all.swap_remove(page % all.len())
}
fn pages(room: f32, wide: impl Fn(Deed) -> f32) -> Vec<Vec<Deed>> {
    if BUTTONS.iter().map(|b| wide(*b)).sum::<f32>() - 3. <= room {
        return vec![BUTTONS.to_vec()];
    }
    let room = room + 3. - wide(Deed::More);
    let (mut out, mut used): (Vec<Vec<Deed>>, _) = (vec![vec![]], 0.);
    for b in BUTTONS {
        if used + wide(b) > room && used > 0. {
            out.push(vec![]);
            used = 0.;
        }
        used += wide(b);
        out.last_mut().unwrap().push(b);
    }
    out.iter_mut().for_each(|p| p.push(Deed::More));
    out
}
#[test]
fn every_button_is_on_some_page() {
    let wide = |b: Deed| 17. + 5. * b.name().len() as f32;
    for room in [100., 200., 420., 700., 2_000.] {
        let all = pages(room, wide);
        let shown: Vec<Deed> = all.concat();
        assert!(BUTTONS.iter().all(|b| shown.contains(b)), "{room}");
        for p in &all {
            assert!(p.iter().map(|b| wide(*b)).sum::<f32>() - 3. <= room);
        }
        assert_eq!(all.len() > 1, shown.contains(&Deed::More));
    }
}
/// What lies behind the curve.
pub(super) fn under(d: &mut Draw<'_>, v: &View<'_>, axis: &Axis, (s, own): (&Seen, u32), y: f32) {
    let all = v.session.blocks(s.place.owner, &s.place.param);
    let about = v.studio.blocky(&s.place);
    let h = s.h - 1.;
    for (b, l, r) in seen(axis, all) {
        let (l, r) = (l.max(axis.x - 4.), r.min(axis.x + axis.w + 4.));
        let ink = color(own, b);
        let deep = match (b.muted, about) {
            (true, _) => 0.06,
            (_, true) => 0.26,
            _ => 0.14,
        };
        d.rect(l, y, (r - l).max(1.), h, 0., mix(WELL, ink, deep));
    }
}
/// Titles, edges and signs, over the curve.
pub(super) fn over(
    d: &mut Draw<'_>,
    v: &View<'_>,
    axis: &Axis,
    sections: &[Section],
    e: &Envelope<'_>,
    (n, s, own): (usize, &Seen, u32),
    y: f32,
) {
    let (owner, param): (Owner, &Param) = (s.place.owner, &s.place.param);
    let all = v.session.blocks(owner, param);
    let blocks = &v.arrange.strands.blocks;
    let about = v.studio.blocky(&s.place);
    let h = s.h - 1.;
    let top = v.studio.strand_title(s);
    let (ux, uy) = d.unit();
    for (b, l, r) in seen(axis, all) {
        let w = r - l;
        let ink = color(own, b);
        let picked = blocks.has(owner, param, b.at);
        let edge = match (picked, b.muted) {
            (true, _) => TEXT,
            (_, true) => FAINT,
            _ => mix(ink, INK, 0.25),
        };
        // Where a repeat begins, a line across.
        for at in b.turns(sections, (w / 6.) as usize) {
            let x = d.px(axis.at(at as f64));
            if x > axis.x && x < axis.x + axis.w {
                d.rect(x, y + top, ux, h - top, 0., mix(WELL, ink, 0.6));
                if top > 0. {
                    d.poly(
                        &[(x - 3., y + top), (x + 3., y + top), (x, y + top + 4.)],
                        edge,
                    );
                }
            }
        }
        if b.muted {
            // What it would do, faintly.
            let points = b.heard(sections);
            let part = curve::cut_axis(axis, l, r);
            if part.w > 0. {
                let line = Envelope {
                    points: &points,
                    ..*e
                }
                .trace(&part, d.sx);
                d.path(&line, 1.2, FAINT);
            }
        }
        for x in [l, r - ux] {
            d.rect(x, y, ux, h, 0., edge);
        }
        d.rect(l, y + h - uy, w, uy, 0., edge);
        if top > 0. {
            let base = match (b.muted, about) {
                (true, _) => mix(PANEL, INK, 0.3),
                (_, true) => ground(ink),
                _ => mix(PANEL, ink, 0.3),
            };
            d.rect(l, y, w, top, 0., base);
            // The title stays in view with a part of its block.
            let from = l.max(axis.x) + 4.;
            let mut end = r.min(axis.x + axis.w) - 3.;
            let cy = y + top / 2. + 0.5;
            let mut sign = |d: &mut Draw<'_>, text: lang::Own<'_>| {
                let w = d.measure(text, 9.);
                if end - w > from {
                    d.right(end, cy, 9., text, TEXT);
                    end -= w + 5.;
                }
            };
            if b.muted {
                sign(d, lang::own(lang::say("Muted")));
            }
            if b.pace != crate::session::autoclips::EVEN {
                let pace = 1e11 / b.pace as f64;
                sign(d, lang::own(&told!("{pace:.0}%", pace)));
            }
            if b.cycle.is_some() {
                sign(d, lang::own(lang::say("Loop")));
            }
            if v.session.links_of(b) > 1 {
                // Two rings of a chain.
                if end - 11. > from {
                    for x in [end - 7.5, end - 3.5] {
                        d.circle(x, cy, 3.2, TEXT);
                        d.circle(x, cy, 1.8, base);
                    }
                    end -= 15.;
                }
            }
            let name = match b.name.is_empty() {
                true => match param.layer() {
                    None => say("Value"),
                    Some(Layer::Add) => say("Offset"),
                    Some(Layer::Scale) => say("Scale"),
                },
                false => &b.name,
            };
            let text = fit(d, lang::own(name), 9., (end - from).max(0.));
            d.text(from, cy, 9., &text, if b.muted { DIM } else { TEXT });
        }
        if picked {
            rows::frame(d, l, y, w, h, TEXT);
            for x in [l, r - 3.] {
                d.rect(x, y + h / 2. - 6., 3., 12., 0., TEXT);
            }
        }
    }
    // What the pointer would take hold of.
    let l = &v.arrange.strands;
    let over = l.blocks.over.filter(|o| o.0 == n && l.how().is_none());
    let b = over.and_then(|o| all.iter().find(|b| b.at == o.1).map(|b| (b, o.2)));
    if let Some((b, grip)) = b {
        let (left, right) = (axis.at(b.at as f64), axis.at(b.end() as f64));
        let ink = match grip {
            Grip::Loop | Grip::Pace => AMBER_INK,
            _ => HOT,
        };
        match grip {
            Grip::Start => d.rect(left, y, 3., h, 0., ink),
            Grip::End | Grip::Loop | Grip::Pace => d.rect(right - 3., y, 3., h, 0., ink),
            _ => d.rect(left, y, right - left, 2. * uy, 0., ink),
        }
    }
    if let (Some(How::Block(_)), true) = (l.how(), l.at.as_ref() == Some(&s.place)) {
        // The snapped edges of what is held.
        for p in l
            .blocks
            .picked
            .iter()
            .filter(|p| p.owner == owner && p.param == *param)
        {
            let x = d.px(axis.at(p.at as f64));
            d.rect(x, y, ux, h, 0., HOT);
        }
    }
}
