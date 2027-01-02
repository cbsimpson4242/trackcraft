// SPDX-License-Identifier: GPL-3.0-or-later
//! Pictures of modulators whose values come from a formula.
use super::*;
use crate::audio::modulation::{keyed, shaping};

/// Whether this one has a picture here.
pub(super) fn shows(m: &Modulator) -> bool {
    m.drawn() && !m.kind.drawn() || formed(m)
}
/// What the status line says about it.
pub(super) fn describe(m: Option<&Modulator>) -> &'static str {
    match m {
        Some(m) if m.drawn() => {
            "Click for a point and drag it, right click removes it, Ctrl bends the line"
        }
        Some(m) if m.kind == Kind::Key => "What every key gives, from the lowest to the highest",
        _ => "The value of each stacked voice, from the first to the last",
    }
}
pub(super) fn picture(
    d: &mut Draw<'_>,
    v: &View<'_>,
    m: &Modulator,
    at: (f32, f32, f32, f32),
    c: u32,
) {
    if m.kind == Kind::Key {
        return keys(d, m, at, c);
    }
    spread(d, &stacked(m, v.studio.sway_stack()), at, c);
}
/// The value of each voice of a stack, up or down from the middle.
fn spread(d: &mut Draw<'_>, all: &[f32], (l, t, w, h): (f32, f32, f32, f32), c: u32) {
    let each = w / all.len().max(1) as f32;
    let middle = d.py(t + h / 2.);
    for (i, v) in all.iter().enumerate() {
        let x = d.px(l + i as f32 * each);
        let wide = d.px(l + (i + 1) as f32 * each) - x - 1.;
        let far = v.clamp(-1., 1.) * (h / 2. - 1.);
        let tall = far.abs().max(2.);
        let y = if far > 0. { middle - tall } else { middle };
        d.rect(x, y, wide, tall, 0., mix(WELL, c, 0.7));
        if each > 13. {
            let text = (i + 1).to_string();
            plated(d, x + wide / 2., t + h - 7., 9., &text, DIM);
        }
    }
}
/// What every key gives by its distance from the centre.
fn keys(d: &mut Draw<'_>, m: &Modulator, (l, t, w, h): (f32, f32, f32, f32), c: u32) {
    octaves(d, (l, t, w, h));
    let place = |key: f32| {
        let v = keyed::value(&m.params, key);
        (l + w * key / keyed::LAST, t + h * (0.5 - v / 2.))
    };
    let line: Vec<_> = (0..=keyed::LAST as i32).map(|k| place(k as f32)).collect();
    let mut body = line.clone();
    body.extend([(l + w, t + h / 2.), (l, t + h / 2.)]);
    d.poly(&body, mix(WELL, c, 0.2));
    d.path(&line, 1.8, c);
}
/// A line at every C, and its name where there is room.
pub(super) fn octaves(d: &mut Draw<'_>, (l, t, w, h): (f32, f32, f32, f32)) {
    let spec = &Kind::Key.specs()[0];
    let each = w * 12. / keyed::LAST;
    for i in 1..=10 {
        let x = d.px(l + each * i as f32);
        d.rect(x, t, 1., h, 0., RAISED);
        if each > 24. || i % 2 == 1 && each > 13. {
            d.center(x, t + h - 7., 9., &spec.show(i as f32 * 12.), DIM);
        }
    }
    d.rect(l, d.py(t + h / 2.), w, 1., 0., RAISED);
}
/// What a follower hears and what it gives, side by side. Says how much of
/// the picture that takes.
pub(super) fn meter(
    d: &mut Draw<'_>,
    v: &View<'_>,
    m: &Modulator,
    (l, t, w, h): (f32, f32, f32, f32),
    c: u32,
) -> f32 {
    if m.kind != Kind::Follower || w < 120. {
        return 0.;
    }
    let [heard, gives] = match v.playing {
        true => [v.studio.sway_outs()[1], v.studio.sway_now()[0]],
        false => [0.; 2],
    };
    let (each, tall) = (24., d.py(h - 14.));
    for (i, (name, level)) in [("In", heard), ("Out", gives)].into_iter().enumerate() {
        let x = d.px(l + i as f32 * (each + 4.));
        d.rect(x, t, each, tall, 1., RAISED);
        let up = (tall * level.clamp(0., 1.)).round();
        // More than it can follow lights the whole bar.
        let c = if i == 0 && level > 1. { RED } else { c };
        d.rect(x, t + tall - up, each, up, 1., mix(WELL, c, 0.8));
        for quarter in 1..4 {
            d.rect(
                x,
                d.py(t + tall * quarter as f32 / 4.),
                4.,
                1.,
                0.,
                LINE_HIGH,
            );
        }
        d.center(x + each / 2., t + h - 5., 9., name, DIM);
    }
    2. * each + 16.
}
/// What both sides and the middle of a crossfader get at every position, and
/// where it stands.
pub(super) fn fader(d: &mut Draw<'_>, m: &Modulator, (l, t, w, h): (f32, f32, f32, f32), c: u32) {
    for i in 1..4 {
        d.rect(d.px(l + w * i as f32 / 4.), t, 1., h, 0., RAISED);
    }
    let law = m.param(1) as usize;
    let steps = (w as usize).max(2);
    let place = |x: f32, y: f32| (l + w * x, t + 2. + (h - 4.) * (1. - y));
    let at = m.param(0);
    let now = shaping::faded(law, at);
    let colours = [c, TEXT, mix(WELL, MID, 0.8)];
    // The middle lies behind the two sides.
    for i in [2, 1, 0] {
        let line: Vec<_> = (0..=steps)
            .map(|k| k as f32 / steps as f32)
            .map(|x| place(x, shaping::faded(law, x)[i]))
            .collect();
        d.path(&line, 1.6, colours[i]);
    }
    // Halfway up at the edges, where no line comes by.
    d.text(l + 4., t + h / 2., 9., shaping::FADE_OUTS[0], c);
    d.right(l + w - 4., t + h / 2., 9., shaping::FADE_OUTS[1], TEXT);
    let x = l + w * at;
    d.rect(d.px(x).min(l + w - 1.), t, 1., h, 0., mix(WELL, c, 0.6));
    for i in [2, 1, 0] {
        let (x, y) = place(at, now[i]);
        d.circle(x, y, 5., INK);
        d.circle(x, y, 4., colours[i]);
    }
}
/// What a polynomial gives for everything that can go in.
pub(super) fn formula(d: &mut Draw<'_>, m: &Modulator, (l, t, w, h): (f32, f32, f32, f32), c: u32) {
    for i in 1..4 {
        let k = i as f32 / 4.;
        d.rect(d.px(l + w * k), t, 1., h, 0., RAISED);
        d.rect(l, d.py(t + h * k), w, 1., 0., RAISED);
    }
    let from = if m.param(1) >= 0.5 { 0. } else { -1. };
    let zero = if m.both() { 0.5 } else { 0. };
    let steps = (w as usize).max(2);
    let line: Vec<_> = (0..=steps)
        .map(|i| i as f32 / steps as f32)
        .map(|k| {
            let v = shaping::formed(&m.params, from + (1. - from) * k);
            (l + w * k, t + h * (1. - zero - v * (1. - zero)))
        })
        .collect();
    let mut body = line.clone();
    let root = t + h * (1. - zero);
    body.extend([(l + w, root), (l, root)]);
    d.poly(&body, mix(WELL, c, 0.2));
    d.path(&line, 1.8, c);
}
