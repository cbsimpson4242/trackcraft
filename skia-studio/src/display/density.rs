// SPDX-License-Identifier: GPL-3.0-or-later
//! Pixels, points and the units of the interface.
//!
//! A *point* is what the desktop calls a pixel at 100%. Wayland counts windows
//! in points and gives them more pixels; X11 counts pixels, and the density
//! that the desktop states says how many make a point. The interface scale of
//! the settings comes on top of either.
use crate::Viewport;

/// Wayland counts scales in parts of this.
const PARTS: f32 = 120.;
/// From here on a display of X11 without a stated density is drawn at twice
/// the size, as desktops do. Below it, everything else on the screen is drawn
/// at 100% too.
const DENSE: f32 = 192.;

/// The scale behind a size in pixels that was rounded, `points` long.
pub fn tidy(ratio: f32, points: i32) -> f32 {
    let near = (ratio * PARTS).round() / PARTS;
    // The rounding is off by half a pixel at most, over the whole length.
    match (near - ratio).abs() * points as f32 <= 0.51 {
        true => near,
        false => ratio,
    }
}
/// The density that a desktop on X11 has in its resources, such as
/// `Xft.dpi: 144`. Less than 100% is not made smaller: such values come from
/// old defaults, and the interface scale can do it.
pub fn stated(resources: &str) -> Option<f32> {
    let line = resources.lines().rev().find_map(|l| {
        let (name, value) = l.split_once(':')?;
        matches!(name.trim(), "Xft.dpi" | "Xft*dpi" | "*dpi").then_some(value)
    })?;
    let dpi: f32 = line.trim().parse().ok()?;
    let scale = (dpi / 96. * PARTS).round() / PARTS;
    (0.5..=8.).contains(&scale).then_some(scale.max(1.))
}
/// The same guessed from the size of a display: `dpi` along its diagonal of
/// so many pixels. Projectors and some televisions make their size up.
pub fn guessed(dpi: f32, diagonal: f32) -> f32 {
    let inches = diagonal / dpi.max(1.);
    match dpi.is_finite() && dpi >= DENSE && inches >= 7.9 {
        true => 2.,
        false => 1.,
    }
}

/// Turns positions as SDL gives them into those of the interface. Everything
/// that points goes through here.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    x: f32,
    y: f32,
    /// Height of a title bar that the program draws itself, in the units of SDL.
    top: f32,
}
impl Spot {
    pub fn at(&self, x: f32, y: f32) -> (f32, f32) {
        (x / self.x, (y - self.top) / self.y)
    }
    /// Units of SDL for one of the interface.
    pub fn scale(&self) -> f32 {
        self.x
    }
}

impl Viewport {
    /// The view of a window of this size in units of SDL, with so many pixels.
    /// `unit` is how many units make a point, and `top` what a title bar takes.
    /// Returns the pixels of that bar, and those of one point, as well.
    pub fn on(
        window: (u32, u32),
        drawable: (u32, u32),
        unit: f32,
        fixed: Option<f32>,
        least: (f32, f32),
        top: f32,
    ) -> (Self, Spot, f32) {
        let ratio = drawable.0 as f32 / window.0.max(1) as f32;
        let dense = tidy(ratio, window.0 as i32) * unit;
        let bar = (top * dense).round();
        let high = (drawable.1 as f32 - bar).max(1.);
        // Points, from the pixels, so that the scale below is exact and every
        // unit of the interface has the same number of them.
        let points = (drawable.0 as f32 / dense, high / dense);
        let scale = Self::room(points, fixed, least);
        let s = scale * dense;
        let view = Self {
            width: drawable.0 as f32 / s,
            height: high / s,
            scale,
            sx: s,
            sy: s,
        };
        let down = drawable.1 as f32 / window.1.max(1) as f32;
        let spot = Spot {
            x: s / ratio.max(0.01),
            y: s / down.max(0.01),
            top: bar / down.max(0.01),
        };
        (view, spot, dense)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{studio::settings::SCALES, LEAST};

    const ALL: [f32; 6] = [1., 1.25, 1.5, 1.75, 2., 2.5];
    fn pixels((w, h): (u32, u32), s: f32) -> (u32, u32) {
        let n = |x: u32| (x as f32 * s).round() as u32;
        (n(w), n(h))
    }

    /// At 100% it is what it always was.
    #[test]
    fn nothing_changes_at_one_hundred_percent() {
        for w in [
            (1440, 900),
            (1160, 740),
            (860, 560),
            (1896, 1030),
            (3840, 2160),
        ] {
            for fixed in SCALES.map(|s| (s > 0).then_some(s as f32 / 100.)) {
                for many in [1, 2] {
                    let size = (w.0 * many, w.1 * many);
                    let old = Viewport::scaled(w, size, fixed);
                    let (new, spot, dense) = Viewport::on(w, size, 1., fixed, LEAST, 0.);
                    assert_eq!(dense, many as f32);
                    let near = |a: f32, b: f32| assert!((a - b).abs() < 1e-3, "{a} {b}");
                    near(old.width, new.width);
                    near(old.height, new.height);
                    near(old.scale, new.scale);
                    near(old.sx, new.sx);
                    near(old.sy, new.sy);
                    let (x, y) = spot.at(300., 200.);
                    near(x, 300. / old.scale);
                    near(y, 200. / old.scale);
                }
            }
        }
    }
    /// The same window in points on Wayland and in pixels on X11 looks the
    /// same, and the interface has the room it needs.
    #[test]
    fn both_systems_give_the_same_picture_at_every_density() {
        for s in ALL {
            for points in [(1160, 740), (1440, 900), (1281, 803)] {
                let size = pixels(points, s);
                let (a, on_a, da) = Viewport::on(points, size, 1., None, LEAST, 0.);
                let (b, on_b, db) = Viewport::on(size, size, s, None, LEAST, 0.);
                assert!(
                    (da - s).abs() < 1e-4 && (db - s).abs() < 1e-4,
                    "{s}: {da} {db}"
                );
                assert!((a.sx - b.sx).abs() < 2e-3 && a.sx == a.sy);
                assert!(a.width >= LEAST.0 - 0.5 && a.height >= LEAST.1 - 0.5);
                assert!((a.width * a.sx - size.0 as f32).abs() < 1e-2);
                // The lower right corner is there for the pointer as well.
                let (x, y) = on_a.at(points.0 as f32, points.1 as f32);
                assert!((x - a.width).abs() < 1e-2 && (y - a.height).abs() < 1e-2);
                let (x, y) = on_b.at(size.0 as f32 / 2., size.1 as f32 / 2.);
                assert!((x - b.width / 2.).abs() < 1e-2 && (y - b.height / 2.).abs() < 1e-2);
            }
        }
    }
    /// The interface scale multiplies what the display has.
    #[test]
    fn the_chosen_scale_comes_on_top() {
        for s in ALL {
            let points = (2400, 1500);
            let (v, _, _) = Viewport::on(points, pixels(points, s), 1., Some(1.5), LEAST, 0.);
            assert!((v.scale - 1.5).abs() < 1e-4 && (v.sx - 1.5 * s).abs() < 1e-3);
            // Where there is no room for it, nothing falls off the edge.
            let points = (1160, 740);
            let (v, _, _) = Viewport::on(points, pixels(points, s), 1., Some(3.), LEAST, 0.);
            assert!(v.width >= LEAST.0 - 1. && v.scale < 1.01);
        }
    }
    #[test]
    fn a_title_bar_of_its_own_leaves_the_rest_to_the_page() {
        let (v, spot, _) = Viewport::on((1440, 930), (1800, 1163), 1., None, LEAST, 30.);
        assert!((v.height * v.sy - (1163. - 38.)).abs() < 0.01);
        let (_, y) = spot.at(0., 30.4);
        assert!(y.abs() < 0.1, "{y}");
        assert!(spot.at(0., 10.).1 < 0.);
    }
    #[test]
    fn rounded_sizes_give_their_scale_back() {
        for s in ALL {
            for w in [860u32, 1160, 1281, 1537, 2559] {
                let size = (w as f32 * s).round();
                let got = tidy(size / w as f32, w as i32);
                assert!((got - s).abs() < 1e-5, "{w} at {s}: {got}");
            }
        }
    }
    #[test]
    fn the_density_of_a_desktop_is_read_and_doubted() {
        let has = |t: &str| stated(t);
        assert_eq!(has("Xft.dpi:\t144\nXft.antialias:\t1\n"), Some(1.5));
        assert_eq!(has("*background: #fff\nXft.dpi: 120"), Some(1.25));
        assert_eq!(has("Xft.dpi: 240"), Some(2.5));
        assert_eq!(has("Xft.dpi: 96"), Some(1.));
        assert_eq!(has("Xft.dpi: 72"), Some(1.));
        assert_eq!(has("Xft.dpi: plenty"), None);
        assert_eq!(has("Xft.dpi: 0"), None);
        assert_eq!(has("Xft.dpi: 90000"), None);
        assert_eq!(has(""), None);
        // Small dense panels, ordinary ones, and a projector.
        let diagonal = |w: f32, h: f32| w.hypot(h);
        assert_eq!(guessed(227., diagonal(2560., 1600.)), 2.);
        assert_eq!(guessed(282., diagonal(3840., 2160.)), 2.);
        assert_eq!(guessed(163., diagonal(3840., 2160.)), 1.);
        assert_eq!(guessed(96., diagonal(1920., 1080.)), 1.);
        assert_eq!(guessed(305., diagonal(1920., 1080.)), 1.);
        assert_eq!(guessed(0., 0.), 1.);
        assert_eq!(guessed(f32::INFINITY, 1.), 1.);
    }
}
