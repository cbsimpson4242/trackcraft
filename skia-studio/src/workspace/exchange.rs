// SPDX-License-Identifier: GPL-3.0-or-later
//! What an import or export kept, approximated and dropped, beside the
//! controls that scroll it.
use super::*;
use crate::session::interchange::Fate;

const SIDE: f32 = 236.;
const LINE: f32 = 16.;
const TAG: f32 = 104.;

/// Words in lines of a width. A word that is too long gets a line of its own.
pub(super) fn wrap(d: &Draw<'_>, text: impl Show, width: f32) -> Vec<String> {
    let text = text.show();
    let mut out = vec![String::new()];
    for word in text.split_whitespace() {
        let last = out.last_mut().unwrap();
        let longer = match last.is_empty() {
            true => word.to_string(),
            false => told!("{last} {word}", last = own(last), word = own(word)),
        };
        if last.is_empty() || d.measure(&longer, 11.) <= width {
            *last = longer;
        } else {
            out.push(word.to_string());
        }
    }
    out
}

pub(super) fn draw(d: &mut Draw<'_>, v: &View<'_>, w: f32, y: f32, h: f32) {
    cards(d, v, SIDE, y, h);
    let Some((title, lines)) = v.results else {
        return;
    };
    // As tall as the cards beside it, or to the end of a panel that is much
    // taller than they are.
    let (room, cards) = (h - 20., row_height(v, h).1);
    let tall = if room > cards + 60. { room } else { cards };
    let (x, y, w, h) = (SIDE - 2., y + 8., w - SIDE - 10., tall);
    let title = match title {
        "" => say("Results").into(),
        t => told!("Results: {t}", t = own(t)),
    };
    card(d, x, y, w, h, &title);
    let (top, end) = (y + 34., y + h - 8.);
    let room = w - TAG - 36.;
    let mut at = top;
    if lines.is_empty() {
        d.text(x + 14., at + 6., 11., "Nothing to report", MID);
    }
    for (i, (fate, text)) in lines.iter().enumerate() {
        let rows = wrap(d, text, room);
        let tall = rows.len() as f32 * LINE;
        if at + tall > end && i > 0 {
            let more = told!("{lines} more below", lines = lines.len() - i);
            d.right(x + w - 14., y + 13., 11., &more, MID);
            break;
        }
        // The word says it, and the mark beside it only helps to find it.
        let (mark, color) = match fate {
            Fate::Kept | Fate::Turned => (FAINT, DIM),
            Fate::Approximated | Fate::Stayed => (YELLOW, TEXT),
            Fate::Dropped => (RED, HOT),
        };
        d.rect(x + 14., at, 3., tall - 4., 1., mark);
        d.text(x + 24., at + 6., 11., fate.name(), color);
        for (r, row) in rows.iter().enumerate() {
            let row = fit(d, row, 11., room);
            d.text(x + 24. + TAG, at + 6. + r as f32 * LINE, 11., &row, TEXT);
        }
        at += tall + 6.;
    }
}
