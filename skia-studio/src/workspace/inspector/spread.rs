// SPDX-License-Identifier: GPL-3.0-or-later
//! A histogram of the inspector with its three controls. While one of them is
//! turned, the values as they were stand behind the new ones.
use super::super::*;
use crate::studio::inspector::{
    spread::{Dial, Of, Value, BINS},
    Part,
};

/// Room for the bars, for the controls below them, and between two rows.
const BARS: f32 = 24.;
const DIALS: f32 = 28.;
const GAP: f32 = 6.;
/// What a row has besides its line of text.
pub(super) const MORE: f32 = BARS + 3. + DIALS + GAP;

pub(super) fn describe(dial: Dial) -> &'static str {
    match dial {
        Dial::Centre => {
            "Drag to move all values together, double-click to type where their average goes"
        }
        Dial::Width => {
            "Drag to draw the values together or apart, double-click to type a percentage"
        }
        Dial::Chaos => "Drag to let chance move each value, double-click to type how far",
    }
}
pub(super) fn draw(
    d: &mut Draw<'_>,
    v: &View<'_>,
    k: usize,
    (of, value): (Of, Value),
    y: f32,
    w: f32,
) {
    let s = &v.inspector.spread;
    let Some(line) = s.line(of, value) else {
        return;
    };
    let (x, wide) = (12., w - 26.);
    // The bars stand on whole pixels, and none is lost between two others.
    let (l, r) = (d.px(x), d.px(x + wide));
    let (t, b) = (d.py(y), d.py(y + BARS));
    let (ux, uy) = d.unit();
    d.rect(l, t, r - l, b - t, 0., WELL);
    let trial = s.trial(of, value);
    let most = |bins: &[u32]| bins.iter().copied().max().unwrap_or(0);
    let most = most(&line.bins).max(trial.map_or(0, most)).max(1) as f32;
    let room = b - t - 3. * uy;
    let bars = |d: &mut Draw<'_>, bins: &[u32], ink: u32| {
        for (i, n) in bins.iter().enumerate().filter(|n| *n.1 > 0) {
            let edge = |i: usize| d.px(l + (r - l) * i as f32 / BINS as f32);
            let (from, to) = (edge(i), edge(i + 1));
            // A root shows a few values beside many.
            let high = d.py(b - uy - room * (*n as f32 / most).sqrt());
            let high = high.min(b - 3. * uy);
            d.rect(from, high, (to - from - ux).max(ux), b - uy - high, 0., ink);
        }
    };
    match trial {
        Some(new) => {
            bars(d, &line.bins, FAINT);
            bars(d, new, HOT);
        }
        None => bars(d, &line.bins, MID),
    }
    d.rect(l, b - uy, r - l, uy, 0., RULE);
    let own = v.inspector.focus && v.inspector.at == k;
    let cell = ((wide - 8.) / 3.).floor();
    let y = y + BARS + 3.;
    for (i, dial) in Dial::ALL.into_iter().enumerate() {
        let x = x + i as f32 * (cell + 4.);
        let a = Action::Inspect(Part::Dial(k, dial));
        let hot = heat(v, a);
        let face = mix(FIELD, FIELD_ON, if own { 1. } else { hot });
        d.bezel(
            x,
            y,
            cell,
            DIALS,
            3.,
            if hot > 0. { MID } else { EDGE },
            face,
        );
        d.text(x + 5., y + 8.5, 10., dial.name(), MID);
        let says = s.says(of, value, dial);
        let says = fit(d, &says, 11., cell - 8.);
        d.text(x + 5., y + 20., 11., &says, TEXT);
        d.hit(a, x, y, cell, DIALS);
    }
}
