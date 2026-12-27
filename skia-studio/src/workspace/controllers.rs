// SPDX-License-Identifier: GPL-3.0-or-later
//! Controllers with scripts and network control: the tools on the left, and
//! beside them what goes in and out, with errors above it.
use super::*;
use crate::studio::control::station_pages::{Mark, Panel, Row as Told};

const LINE: f32 = 16.;
const TAG: f32 = 74.;
/// Cards share a column when they would be narrower than this.
const LEAST: f32 = 190.;

fn color(m: Mark) -> (u32, u32) {
    // The word beside it says the same, for whoever sees no difference.
    match m {
        Mark::Wrong => (RED, HOT),
        Mark::In => (YELLOW, TEXT),
        Mark::Out => (FAINT, MID),
        Mark::Said => (TEXT, TEXT),
        Mark::Plain => (EDGE, MID),
    }
}
/// One entry from `y` on, over as many lines as it needs. Returns its height.
fn row(d: &mut Draw<'_>, r: &Told, text: &[String], x: f32, y: f32) -> f32 {
    let (mark, ink) = color(r.mark);
    let tall = text.len() as f32 * LINE;
    d.rect(x, y + 1., 3., tall - 4., 1., mark);
    let tag = fit(d, &r.tag, 10., TAG - 8.);
    d.text(x + 9., y + 6., 10., &tag, DIM);
    for (i, line) in text.iter().enumerate() {
        d.text(x + 9. + TAG, y + 6. + i as f32 * LINE, 11., line, ink);
    }
    tall
}
pub(super) fn draw(d: &mut Draw<'_>, v: &View<'_>, p: &Panel, w: f32, y: f32, h: f32) {
    let side = (w * 0.3).clamp(300., 560.).min(w * 0.5);
    let left = w - side;
    tiles(d, v, left, y, h, LEAST, true);
    let (x, y, w, h) = (left - 2., y + 8., side - 10., h - 16.);
    card(d, x, y, w, h, &fit(d, &p.title, 11., w - 24.));
    let (x, room, end) = (x + 12., w - TAG - 34., y + h - 8.);
    let mut at = y + 28.;
    let lines = |d: &Draw<'_>, r: &Told, most: usize| -> Vec<String> {
        let mut all = exchange::wrap(d, &r.text, room);
        let cut = all.len() > most;
        all.truncate(most);
        if let Some(last) = all.last_mut() {
            if cut {
                last.push_str(" …");
            }
            *last = fit(d, last, 11., room);
        }
        all
    };
    for r in &p.fixed {
        let text = lines(d, r, 3);
        if at + text.len() as f32 * LINE > end {
            return;
        }
        at += row(d, r, &text, x, at) + 2.;
    }
    if !p.fixed.is_empty() {
        let uy = d.unit().1;
        let line = d.py(at + 2.);
        d.rect(x, line, w - 24., uy, 0., EDGE);
        at += 8.;
    }
    if p.rows.is_empty() {
        if at + LINE <= end {
            d.text(x, at + 6., 11., "No messages yet", MID);
        }
        return;
    }
    // The latest stands at the foot, as far up as there is room.
    let mut shown = vec![];
    let mut tall = 0.;
    for r in p.rows.iter().rev() {
        let text = lines(d, r, 2);
        let more = text.len() as f32 * LINE;
        if at + tall + more > end {
            break;
        }
        tall += more;
        shown.push((r, text));
    }
    for (r, text) in shown.iter().rev() {
        at += row(d, r, text, x, at);
    }
}
