// SPDX-License-Identifier: GPL-3.0-or-later
//! The ring of actions and the strip with modifier keys. What they do is in
//! `studio/touch/ring.rs` and `studio/touch/held.rs`.
use super::*;
use crate::studio::touch::{
    held::{Mod, Stays},
    ring::{AROUND, PILL},
    Part,
};

/// Height of the strip. Its keys have nine millimetres.
pub const STRIP_KEYS: f32 = 38.;

pub(super) fn ring(d: &mut Draw<'_>, v: &View<'_>, w: f32, h: f32) {
    let Some(r) = v.studio.ring().filter(|_| v.studio.touch_here()) else {
        return;
    };
    // What is behind it steps back, and closes it.
    d.wash(0., 0., w, h, INK, 120);
    d.hit(Action::Touch(Part::Around), 0., 0., w, h);
    let (pw, ph) = (PILL.0 * r.wide, PILL.1 * r.wide);
    let (cx, cy) = (d.px(r.at.0), d.py(r.at.1));
    let hover = match v.hover {
        Some(Action::Touch(Part::Ring(n))) => Some(usize::from(n)),
        _ => None,
    };
    let picked = r.pick.or(hover);
    if let Some(n) = picked.filter(|n| *n < AROUND) {
        d.path(&[(cx, cy), r.place(n)], 3., HOT);
    }
    for (n, item) in v.studio.ring_items().iter().enumerate() {
        let (px, py) = r.place(n);
        let (x, y) = (px - pw / 2., py - ph / 2.);
        let (on, off) = (picked == Some(n), item.why.is_some());
        let edge = match (on, off) {
            (true, _) => HOT,
            (_, true) => FAINT,
            _ => EDGE,
        };
        d.rect(x - 2., y - 2., pw + 4., ph + 4., 9., INK);
        let face = if on && !off { mix(PANEL, HOT, 0.25) } else { PANEL };
        d.bezel(x, y, pw, ph, 7., edge, face);
        let ink = if off { DIM } else { TEXT };
        let (size, lines) = halves(item.name, pw - 12., |s, size| d.measure(s, size));
        for (n, line) in lines.iter().enumerate() {
            let dy = (n as f32 * 2. - (lines.len() - 1) as f32) * 7.;
            let line = fit(d, line, size, pw - 12.);
            d.center(px, py + dy, size, &line, ink);
        }
        d.hit(Action::Touch(Part::Ring(n as u8)), x, y, pw, ph);
    }
    let rad = 27. * r.wide;
    let middle = Action::Touch(Part::Ring(AROUND as u8));
    d.circle(cx, cy, rad + 2., INK);
    d.circle(cx, cy, rad, EDGE);
    let lit = heat(v, middle) > 0.;
    d.circle(cx, cy, rad - 1., if lit { mix(PANEL, HOT, 0.25) } else { PANEL });
    d.center(cx, cy - 5., 11., if r.more { "Back" } else { "More" }, TEXT);
    // Which half is on show.
    for (n, on) in [(-1., !r.more), (1., r.more)] {
        d.circle(cx + n * 5., cy + 9., 2.5, if on { HOT } else { FAINT });
    }
    d.hit(middle, cx - rad, cy - rad, 2. * rad, 2. * rad);
}

/// A long name on two lines, as even as its words allow, and a little smaller
/// where that is still too wide.
fn halves(name: &str, most: f32, measure: impl Fn(&str, f32) -> f32) -> (f32, Vec<&str>) {
    if measure(name, 12.) <= most {
        return (12., vec![name]);
    }
    let wider = |n: usize, size| measure(&name[..n], size).max(measure(&name[n + 1..], size));
    let cuts = name.match_indices(' ').map(|m| m.0);
    let Some(n) = cuts.min_by(|a, b| wider(*a, 12.).total_cmp(&wider(*b, 12.))) else {
        return (12., vec![name]);
    };
    let size = [12., 11., 10.].into_iter().find(|s| wider(n, *s) <= most);
    (size.unwrap_or(10.), vec![&name[..n], &name[n + 1..]])
}
/// Below a modifier: a short line for one gesture, and a long one until it is
/// let go.
pub(super) fn stays(d: &mut Draw<'_>, stays: Stays, x: f32, y: f32) {
    match stays {
        Stays::Not => {}
        Stays::Once => d.rect(x - 6., y, 12., 2., 0., HOT),
        Stays::Locked => d.rect(x - 30., y, 60., 2., 0., HOT),
    }
}
pub(super) fn strip(d: &mut Draw<'_>, v: &View<'_>, w: f32, y: f32) {
    d.rect(0., y, w, STRIP_KEYS, 0., BASE);
    d.rect(0., y, w, 1., 0., EDGE);
    let (ky, kh) = (y + 2., room::LEAST);
    let mut x = 8.;
    for a in [Action::Undo, Action::Redo] {
        let can = match a {
            Action::Undo => v.can_undo,
            _ => v.can_redo,
        };
        let label = if a == Action::Undo { "Undo" } else { "Redo" };
        button(d, v, a, x, ky, 76., kh, label, false, can);
        x += 80.;
    }
    x += 12.;
    for m in Mod::ALL {
        let a = Action::Touch(Part::Mod(m));
        let (on, stays) = v.studio.touch_held(m);
        key(d, x, ky, 76., kh, on, LIT, heat(v, a));
        d.center(x + 38., ky + kh / 2. - 1., 12., m.name(), if on { HOT } else { TEXT });
        self::stays(d, stays, x + 38., ky + kh - 6.);
        d.hit(a, x, ky, 76., kh);
        x += 80.;
    }
    x += 12.;
    let last = [
        (Action::Touch(Part::Escape), "Esc", 60.),
        (hands::command("go.keys"), "Keys page", 92.),
        (hands::command("help.palette"), "Commands", 92.),
        (hands::command("go.touch"), "Touch settings", 116.),
    ];
    for (a, label, kw) in last {
        if x + kw > w - 8. {
            break;
        }
        key(d, x, ky, kw, kh, false, LIT, heat(v, a));
        d.center(x + kw / 2., ky + kh / 2. - 1., 12., label, TEXT);
        d.hit(a, x, ky, kw, kh);
        x += kw + 4.;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::{commands, touch::ring::Under};
    /// At the smallest ring, for all that the settings may put in it.
    #[test]
    fn every_name_in_a_ring_is_whole() {
        let mut surface = skia_safe::surfaces::raster_n32_premul((8, 8)).unwrap();
        let d = Draw {
            canvas: surface.canvas(),
            fonts: &crate::paint::Fonts::new().unwrap(),
            hits: &mut vec![],
            sx: 1.,
            sy: 1.,
        };
        let most = PILL.0 - 12.;
        let mut cut = vec![];
        for c in &commands::registry().list {
            let (size, lines) = halves(&c.name, most, |s, size| d.measure(s, size));
            assert_eq!(lines.join(" "), c.name);
            if lines.iter().any(|l| d.measure(l, size) > most) {
                cut.push((c.id.as_ref(), c.name.as_ref()));
            }
        }
        for u in Under::ALL {
            for id in u.usual() {
                assert!(!cut.iter().any(|c| c.0 == id), "{id} in {}", u.name());
            }
        }
        assert!(cut.is_empty(), "{cut:?}");
    }
}
