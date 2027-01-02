// SPDX-License-Identifier: GPL-3.0-or-later
//! The panel with piano keys along the lower edge of the window. What is held
//! is in `studio/piano.rs`, which also knows where every key lies.
use super::*;
use crate::studio::piano::{black, name, shape, Part};

pub(super) fn describe(part: Part) -> &'static str {
    match part {
        Part::Keys => "Click or drag to play. Lower on a key is louder",
        Part::Letters => "Letters of the computer keyboard play notes, or are shortcuts",
        Part::Latch => "Notes go on until they are played again",
        Part::Low(1..) => "Show higher keys",
        Part::Low(_) => "Show lower keys",
        Part::Wide(1..) => "Show one more octave",
        Part::Wide(_) => "Show one octave less, with wider keys",
        Part::Octave(1..) => "Let the letters play an octave higher (X)",
        Part::Octave(_) => "Let the letters play an octave lower (Z)",
        Part::Loud(1..) => "Let the letters play louder (V)",
        Part::Loud(_) => "Let the letters play softer (C)",
        Part::Close => "Hide the piano keys",
    }
}
/// A value with a key to lower and one to raise it.
#[allow(clippy::too_many_arguments)]
fn stepper(
    d: &mut Draw<'_>,
    v: &View<'_>,
    x: f32,
    y: f32,
    w: f32,
    label: impl Show,
    value: impl Show,
    parts: [Part; 2],
) {
    let label = &label.said();
    let value = &value.said();
    d.text(x, y + 9., 10., label, DIM);
    let at = x + w - 78.;
    for (k, part) in parts.into_iter().enumerate() {
        let a = Action::Piano(part);
        let kx = at + k as f32 * 58.;
        key(d, kx, y, 20., 18., false, LIT, heat(v, a));
        let (cx, cy) = (d.px(kx + 10.), d.py(y + 9.));
        let (ux, uy) = d.unit();
        d.rect(cx - 4., cy, 8. + ux, uy, 0., TEXT);
        if k == 1 {
            d.rect(cx, cy - 4., ux, 8. + uy, 0., TEXT);
        }
        d.hit(a, kx, y - 1., 20., 20.);
    }
    d.center(at + 39., y + 9., 11., value, TEXT);
}
pub(super) fn draw(d: &mut Draw<'_>, v: &View<'_>, x: f32, y: f32, w: f32, h: f32) {
    let p = v.piano;
    d.shade(x, y, w, h, BAR_HIGH, BAR_LOW);
    d.rect(x, y, w, 1., 0., INK);
    d.rect(x, y + 1., w, 1., 0., BAR_EDGE);
    // Switches and ranges at the left, in two columns.
    let (cx, top) = (x + 12., y + 10.);
    for (k, (part, label, lit)) in [
        (Part::Letters, "Computer keys", p.on),
        (Part::Latch, "Latch", p.latch),
        (Part::Close, "Hide", false),
    ]
    .into_iter()
    .enumerate()
    {
        let a = Action::Piano(part);
        let ry = top + k as f32 * 25.;
        key(d, cx, ry, 104., 21., lit, LIT, heat(v, a));
        if lit {
            d.rect(cx + 4., ry + 5., 3., 11., 1., HOT);
        }
        let ink = if lit { HOT } else { TEXT };
        d.text(cx + 13., ry + 10.5, 11., label, ink);
        d.hit(a, cx, ry, 104., 22.);
    }
    let s = v.settings;
    let sx = cx + 116.;
    let range = told!("C{what}", what = s.low as i32 - 1);
    let octaves = s.octaves.to_string();
    let loud = p.velocity.to_string();
    for (k, (label, value, parts)) in [
        ("Shown from", &range, [Part::Low(-1), Part::Low(1)]),
        ("Octaves", &octaves, [Part::Wide(-1), Part::Wide(1)]),
        (
            "Letters from",
            &p.octave_name(),
            [Part::Octave(-1), Part::Octave(1)],
        ),
        ("Velocity", &loud, [Part::Loud(-1), Part::Loud(1)]),
    ]
    .into_iter()
    .enumerate()
    {
        stepper(
            d,
            v,
            sx,
            top - 2. + k as f32 * 19.5,
            146.,
            label,
            value,
            parts,
        );
    }
    let kx = sx + 146. + 14.;
    let (ky, kw, kh) = (y + 7., x + w - 10. - kx, h - 13.);
    d.rect(kx - 2., ky - 2., kw + 4., kh + 4., 3., INK);
    keyboard(d, v, &shape(s, kx, ky, kw, kh));
    d.hit(Action::Piano(Part::Keys), kx, ky, kw, kh);
}
/// The keys themselves, here and on their page.
pub(super) fn keyboard(d: &mut Draw<'_>, v: &View<'_>, keys: &crate::studio::piano::Keys) {
    let (p, ky) = (v.piano, keys.y);
    let accent = current(v).map_or(RED, |(i, _)| hue(v, i));
    let (ux, uy) = d.unit();
    let all = keys.low..=keys.last();
    for k in all.clone().filter(|k| !black(*k)) {
        let (px, pw, ph) = keys.place(k);
        let lit = p.lit(k);
        let (l, r) = (d.px(px), d.px(px + pw));
        let face = if lit { accent } else { WHITE_KEY };
        d.rect(l, ky, r - l - ux, ph, 2., face);
        d.rect(l, ky + ph - 5., r - l - ux, 5., 2., mix(face, SHADOW, 0.35));
        // The far end of the keys lies in the shade of what is above them.
        d.rect(l, ky, r - l - ux, 2. * uy, 0., mix(face, SHADOW, 0.5));
        let ink = ink_on(face);
        let letter = p.letter(k);
        if let Some(t) = letter.filter(|_| pw >= 11.) {
            d.center(px + pw / 2., ky + ph - 27., 10., t, ink);
        }
        if k % 12 == 0 && pw >= 16. {
            d.center(px + pw / 2., ky + ph - 13., 9., name(k), ink);
        }
    }
    for k in all.filter(|k| black(*k)) {
        let (px, pw, ph) = keys.place(k);
        let (l, r) = (d.px(px), d.px(px + pw));
        let lit = p.lit(k);
        let face = if lit { accent } else { BLACK_KEY };
        d.rect(l - ux, ky, r - l + 2. * ux, ph + uy, 2., INK_KEY);
        d.rect(l, ky, r - l, ph, 2., face);
        d.rect(
            l + 2. * ux,
            ky,
            r - l - 4. * ux,
            ph - 5.,
            1.,
            mix(face, WHITE_KEY, 0.12),
        );
        if let Some(t) = p.letter(k).filter(|_| pw >= 9.) {
            d.center(
                px + pw / 2.,
                ky + ph - 13.,
                10.,
                t,
                ink_on(mix(face, WHITE_KEY, 0.12)),
            );
        }
    }
}
