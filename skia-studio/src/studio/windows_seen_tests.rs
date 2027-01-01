// SPDX-License-Identifier: GPL-3.0-or-later
//! Whether eyes that see less can use what a window shows: the contrast of
//! every text with what it stands on, and of every control with what is around
//! it, on every page and panel in every theme.
//!
//! What is asked for is the contrast ratio after WCAG 2.
//!
//! - Text has at least 4.5 to 1, and 7 to 1 in the high contrast theme. What
//!   cannot be used now steps back, to no less than 3 to 1.
//! - The edge of a control, or the field or sign by which it is seen, has at
//!   least 2 to 1. In the high contrast theme, and in the others with “Strong”
//!   for the contrast, it has at least 3 to 1. Its text does not count for that.
//! - A control that is nothing but text has no edge, and its text is measured.
//! - The mark of the focus has at least 4.5 to 1 and is never a colour alone.
use super::{small::*, *};
use crate::{
    paint::audit,
    studio::access::holes::{texts, Judge},
    theme::{self, Theme, FAINT},
};
use skia_safe::{AlphaType, Bitmap, ColorType, ImageInfo, Rect};
use std::collections::BTreeMap;

const BACK: f32 = 3.;
/// Less than this is no edge, but the ground under a text.
const NONE: f32 = 1.2;
fn edge(t: Theme, contrast: i8) -> f32 {
    match t {
        _ if contrast >= 2 => 3.,
        Theme::HighContrast => 3.,
        _ => 2.,
    }
}
fn least(t: Theme) -> f32 {
    match t {
        Theme::HighContrast => 7.,
        _ => 4.5,
    }
}
fn shot(a: &mut Studio, id: u32) -> Bitmap {
    thread_local!(static FONTS: crate::paint::Fonts = fonts());
    let (w, h) = (SIZES[1].0 as i32, SIZES[1].1 as i32);
    let info = ImageInfo::new((w, h), ColorType::BGRA8888, AlphaType::Premul, None);
    let mut surface = surfaces::raster(&info, None, None).unwrap();
    let size = (w as f32, h as f32);
    FONTS.with(|f| a.window_paint(id, surface.canvas(), f, (1., 1.), size));
    let mut out = Bitmap::new();
    out.alloc_pixels_flags(&info);
    assert!(surface.read_pixels_to_bitmap(&out, (0, 0)));
    out
}
struct Look<'a>(&'a [u8], usize, (i32, i32));
impl Look<'_> {
    fn at(&self, x: i32, y: i32) -> Option<u32> {
        let on = (0..self.2 .0).contains(&x) && (0..self.2 .1).contains(&y);
        on.then(|| {
            let i = y as usize * self.1 + x as usize * 4;
            u32::from_le_bytes(self.0[i..i + 4].try_into().unwrap()) & 0xFF_FFFF
        })
    }
    /// The best contrast of anything in this area with what lies beside it.
    fn mark(&self, h: &crate::bridge::Hit) -> Option<f32> {
        let (x, y) = (h.x.floor() as i32, h.y.floor() as i32);
        let (r, b) = ((h.x + h.w).ceil() as i32, (h.y + h.h).ceil() as i32);
        let (mx, my) = ((x + r) / 2, (y + b) / 2);
        let around = [(mx, y - 2), (mx, b + 1), (x - 2, my), (r + 1, my)];
        let mut grounds: Vec<u32> = around.iter().filter_map(|p| self.at(p.0, p.1)).collect();
        grounds.sort_unstable();
        // What most sides have, or else the first.
        let most = |c: &u32| grounds.iter().filter(|d| *d == c).count();
        let ground = *grounds.iter().max_by_key(|c| most(c))?;
        let mut known: BTreeMap<u32, f32> = BTreeMap::new();
        for y in y..b {
            for x in x..r {
                if let Some(c) = self.at(x, y) {
                    known.entry(c).or_insert_with(|| theme::ratio(c, ground));
                }
            }
        }
        known.into_values().reduce(f32::max)
    }
}
#[derive(Default)]
struct Found {
    poor: BTreeMap<String, (f32, String)>,
    texts: usize,
    marks: usize,
}
impl Found {
    fn keep(&mut self, what: String, r: f32, at: &str) {
        let e = self.poor.entry(what).or_insert((r, at.into()));
        if r < e.0 {
            *e = (r, at.into());
        }
    }
    fn look(&mut self, a: &mut Studio, (theme, contrast): (Theme, i8), what: &str) {
        a.dress(theme, contrast);
        let _ = a.tick();
        for (w, id) in a.window_ids().into_iter().enumerate() {
            shot(a, id);
            audit::begin();
            shot(a, id);
            for (text, color, r) in audit::end() {
                self.texts += 1;
                let need = if color == FAINT { BACK } else { least(theme) };
                if r < need {
                    let plain: String = text.chars().filter(|c| !c.is_ascii_digit()).collect();
                    self.keep(format!("text {plain:?} {color:x}"), r, what);
                }
            }
            audit::leave_out(true);
            let bare = shot(a, id);
            audit::leave_out(false);
            let pixels = bare.pixmap().bytes().unwrap().to_vec();
            let look = Look(&pixels, bare.row_bytes(), (bare.width(), bare.height()));
            let texts: Vec<_> = texts(&marked(a, id, 1.)).into_iter().map(|t| t.at).collect();
            for (name, role, h) in Judge::new(a).controls(w) {
                self.marks += 1;
                let Some(r) = look.mark(&h) else { continue };
                let on = |t: &Rect| {
                    let (x, y) = (t.center_x(), t.center_y());
                    x >= h.x && x < h.x + h.w && y >= h.y && y < h.y + h.h
                };
                // A name is enough for what has no edge.
                if r < NONE && texts.iter().any(on) {
                    continue;
                }
                if r < edge(theme, contrast) {
                    let at = format!("{role}, at {:.0} {:.0}, {what}", h.x, h.y);
                    self.keep(format!("control {name}"), r, &at);
                }
            }
        }
    }
    fn none(self) -> Result<()> {
        println!("{} texts, {} controls", self.texts, self.marks);
        let all: Vec<_> = self.poor.iter().map(|(k, v)| format!("{:.2} {k}, {}", v.0, v.1)).collect();
        ensure!(all.is_empty(), "{} are hard to see\n{}", all.len(), all.join("\n"));
        ensure!(self.texts > 2_000 && self.marks > 2_000, "{} {}", self.texts, self.marks);
        Ok(())
    }
}
macro_rules! themes {
    ($($pages:ident $panels:ident $theme:ident $contrast:literal)*) => { $(
        #[test]
        fn $pages() -> Result<()> {
            let mut found = Found::default();
            every_place(PROFILES[0], &mut |a, what| {
                found.look(a, (Theme::$theme, $contrast), what);
                Ok(())
            })?;
            found.none()
        }
        #[test]
        fn $panels() -> Result<()> {
            let mut found = Found::default();
            every_panel(PROFILES[0], &mut |a, what| {
                found.look(a, (Theme::$theme, $contrast), what);
                Ok(())
            })?;
            found.none()
        }
    )* };
}
themes! {
    pages_are_seen_in_the_dark_theme panels_are_seen_in_the_dark_theme Dark 0
    pages_are_seen_in_the_light_theme panels_are_seen_in_the_light_theme Light 0
    pages_are_seen_in_high_contrast panels_are_seen_in_high_contrast HighContrast 0
    pages_are_seen_in_the_dark_theme_made_strong panels_are_seen_in_the_dark_theme_made_strong Dark 2
    pages_are_seen_in_the_light_theme_made_strong panels_are_seen_in_the_light_theme_made_strong Light 2
}
