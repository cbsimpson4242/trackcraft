// SPDX-License-Identifier: GPL-3.0-or-later
//! What is drawn for fingers: heads of rows with keys of nine millimetres, and
//! a glass that enlarges a place where controls are too close to each other.
//! The state is in `studio/touch.rs`.
use super::*;
use crate::{
    studio::touch::{held, ring, Part},
    touch::room::LEAST,
};

/// Name in the upper half and keys in the lower one, or the name alone in a
/// low row. Returns the middle of the name and the top of the keys.
fn halves(y: f32, h: f32) -> (f32, Option<f32>) {
    match h >= 2. * LEAST {
        true => (y + LEAST / 2., Some(y + LEAST)),
        false => (y + (h - 1.) / 2., None),
    }
}
/// Keys and level of a track, over a head that has its ground already. Returns
/// how much room the name has, and its middle.
pub(super) fn head(
    d: &mut Draw<'_>,
    v: &View<'_>,
    i: usize,
    (x, y, right, h): (f32, f32, f32, f32),
    lanes: bool,
) -> (f32, f32) {
    let (mid, keys) = halves(y, h);
    let mut end = right - 8.;
    if lanes && h >= LEAST {
        end -= LEAST;
        let (kh, owner) = (LEAST - 4., auto::Owner::Track(i));
        strands::switch(d, v, owner, end + 1., mid - kh / 2., LEAST - 2., kh);
    }
    if let Some(top) = keys {
        // The edge of the inspector reaches this far.
        let left = x.max(right - HEAD + 9.) + 9.;
        let each = (right - 7. - left) / 4.;
        let kh = LEAST - 3.;
        let at = |k: f32| left + k * each;
        takes::arm(d, v, i, at(0.), top, each - 3., kh);
        latch(d, v, Action::Mute(i), at(1.), top, each - 3., kh);
        latch(d, v, Action::Solo(i), at(2.), top, each - 3., kh);
        let vol = Action::Volume(i);
        let (hot, gain) = (heat(v, vol), level_of(v, i));
        let (cx, cy) = (at(3.5) - 1., top + kh / 2.);
        dial(d, cx, cy, 11., gain[0] as f32 / 2., 0., hue(v, i), 0, hot);
        d.hit(vol, at(3.), top, each, kh);
        // A higher row has the balance as well.
        if h >= 3. * LEAST {
            let cy = top + LEAST * 1.5;
            let a = Action::Pan(i);
            pan(d, v, i, left + 6., cy, right - left - 62., hue(v, i));
            d.right(right - 9., cy, 10., &pan_text(gain[1]), MID);
            d.hit(a, left, cy - LEAST / 2., right - left - 8., LEAST);
        }
    }
    (end - x - 18., mid)
}
/// Two or three keys of a folder. The arrow before its name is a target too.
pub(super) fn folder(
    d: &mut Draw<'_>,
    v: &View<'_>,
    r: usize,
    (x, y, right, h): (f32, f32, f32, f32),
) -> f32 {
    let (mid, keys) = halves(y, h);
    // The edge of the inspector takes the first half of it.
    d.hit(
        Action::Arrange(arrange::Part::Fold(r)),
        x,
        mid - LEAST / 2.,
        LEAST * 1.5,
        LEAST.min(h - 1.),
    );
    let strip = v.mixer.strips.get(r).filter(|s| s.sounds());
    let (Some(top), Some(s)) = (keys, strip) else {
        return mid;
    };
    let (left, kh) = (x.max(right - HEAD + 9.) + 9., LEAST - 3.);
    let each = (right - 7. - left) / 4.;
    let solo = v.studio.solo_lit(s.solo, s.cue);
    for (k, part, label, lit, accent) in [
        (1., strips::Part::Mute(r as u16), "M", s.mute, RED),
        (2., strips::Part::Solo(r as u16), "S", solo, AMBER),
    ] {
        let (a, kx) = (Action::Strip(part), left + k * each);
        key(d, kx, top, each - 3., kh, lit, accent, heat(v, a));
        let ink = if lit { ON_AMBER } else { MID };
        d.center(kx + (each - 3.) / 2., top + kh / 2., 11., label, ink);
        if label == "S" && s.safe {
            safe(d, kx, top, each - 3., lit);
        }
        d.hit(a, kx, top, each - 3., kh);
    }
    mid
}

/// The same window once more, larger, where a finger could not tell two things
/// apart.
pub fn glass(d: &mut Draw<'_>, v: &View<'_>, again: impl FnOnce(&mut Draw<'_>)) {
    if let Some(g) = v.studio.touch_glass().filter(|_| v.studio.touch_here()) {
        lens(d, g, again);
    }
}
/// The glass around what `again` draws.
pub fn lens(d: &mut Draw<'_>, g: &crate::studio::touch::Glass, again: impl FnOnce(&mut Draw<'_>)) {
    let (x, y, gw, gh) = d.snap(g.x, g.y, g.w, g.h);
    d.rect(x - 3., y - 3., gw + 6., gh + 6., 8., INK);
    d.rect(x - 2., y - 2., gw + 4., gh + 4., 7., HOT);
    d.clip(x, y, gw, gh);
    // Whole pixels, so that everything in it stays sharp.
    let (dx, dy) = (d.px(x - g.from.0 * g.wide), d.py(y - g.from.1 * g.wide));
    d.canvas.translate((dx, dy));
    d.canvas.scale((g.wide, g.wide));
    let mut hits = vec![];
    let mut inner = Draw {
        canvas: d.canvas,
        fonts: d.fonts,
        hits: &mut hits,
        sx: d.sx * g.wide,
        sy: d.sy * g.wide,
    };
    again(&mut inner);
    d.restore();
}
pub(super) fn describe(part: Part) -> &'static str {
    match part {
        Part::Board => "Play with up to ten fingers. Lower on a key is louder",
        Part::Shape(_) => "Show these keys or pads",
        Part::Mod(held::Mod::Free) => "Leave the grid for the next gesture. Tap twice to keep it off",
        Part::Mod(_) => "Hold this key for the next gesture. Tap twice to keep it, or hold it with a finger",
        Part::Escape => "What Esc does: end or close what is open, or choose nothing",
        Part::Ring(n) if usize::from(n) < ring::AROUND => "Run this action",
        Part::Ring(_) => "Show the other actions",
        Part::Around => "Close the ring",
    }
}
/// The file that a finger carries out of the library, above that finger.
pub(super) fn carried(d: &mut Draw<'_>, v: &View<'_>, w: f32) {
    let Some(c) = v.studio.touch_carries().filter(|_| v.studio.touch_here()) else {
        return;
    };
    let name = c.path.file_name().unwrap_or_default().to_string_lossy();
    let name = fit(d, &name, 12., 260.);
    let tw = d.measure(&name, 12.) + 24.;
    let x = d.px((c.at.0 - tw / 2.).clamp(8., (w - tw - 8.).max(8.)));
    let y = d.py((c.at.1 - 64.).max(8.));
    d.bezel(x - 1., y - 1., tw + 2., 32., 6., INK, INK);
    d.bezel(x, y, tw, 30., 5., HOT, PANEL);
    d.center(x + tw / 2., y + 15., 12., &name, TEXT);
}
