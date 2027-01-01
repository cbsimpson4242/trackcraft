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
/// Less than this is no edge.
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
pub fn shot(a: &mut Studio, id: u32) -> Bitmap {
    shot_at(a, id, 1.)
}
fn shot_at(a: &mut Studio, id: u32, scale: f32) -> Bitmap {
    thread_local!(static FONTS: crate::paint::Fonts = fonts());
    let size = (SIZES[1].0 as f32, SIZES[1].1 as f32);
    let (w, h) = ((size.0 * scale) as i32, (size.1 * scale) as i32);
    let info = ImageInfo::new((w, h), ColorType::BGRA8888, AlphaType::Premul, None);
    let mut surface = surfaces::raster(&info, None, None).unwrap();
    surface.canvas().scale((scale, scale));
    FONTS.with(|f| a.window_paint(id, surface.canvas(), f, (scale, scale), size));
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
    /// Whether it has a frame or a field: something changes at its left and
    /// at its right, halfway down.
    fn framed(&self, h: &crate::bridge::Hit) -> bool {
        let y = (h.y + h.h / 2.) as i32;
        let (l, r) = (h.x.floor() as i32, (h.x + h.w).ceil() as i32);
        let row: Vec<u32> = (l..r).filter_map(|x| self.at(x, y)).collect();
        let (a, b) = row.split_at(row.len() / 2);
        let changes = |s: &[u32]| s.windows(2).any(|w| theme::ratio(w[0], w[1]) > NONE);
        changes(a) && changes(b)
    }
    /// The best contrast of anything in this area with what lies beside it.
    fn mark(&self, h: &crate::bridge::Hit) -> Option<f32> {
        let (x, y) = (h.x.floor() as i32, h.y.floor() as i32);
        let (r, b) = ((h.x + h.w).ceil() as i32, (h.y + h.h).ceil() as i32);
        let (mx, my) = ((x + r) / 2, (y + b) / 2);
        let around = [
            (mx, y - 2),
            (mx, b + 1),
            (x - 2, my),
            (r + 1, my),
            (x - 2, y - 2),
            (r + 1, y - 2),
            (x - 2, b + 1),
            (r + 1, b + 1),
        ];
        let mut grounds: Vec<u32> = around.iter().filter_map(|p| self.at(p.0, p.1)).collect();
        grounds.sort_unstable();
        // What most sides have, or else what is most like the page.
        let base = theme::lookup(theme::BASE);
        let most = |c: &u32| {
            let like = (theme::ratio(*c, base) * -100.) as i32;
            (grounds.iter().filter(|d| *d == c).count(), like)
        };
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
        // What lights up below the pointer is no edge that anybody finds.
        a.hover = None;
        let dir = std::env::var("SEEN_DIR").ok();
        for (w, id) in a.window_ids().into_iter().enumerate() {
            let whole = shot(a, id);
            audit::begin();
            shot(a, id);
            let spots = texts(&marked(a, id, 1.));
            for (text, color, r) in audit::end() {
                self.texts += 1;
                let need = if color == FAINT { BACK } else { least(theme) };
                if r < need {
                    let plain: String = text.chars().filter(|c| !c.is_ascii_digit()).collect();
                    let t = spots.iter().find(|t| t.text == text).map(|t| t.at);
                    if let (Some(d), Some(t)) = (&dir, t) {
                        let data = whole.as_image().encode(None, skia_safe::EncodedImageFormat::PNG, None).unwrap();
                        std::fs::write(format!("{d}/T{text}-{}-{}-{}-{}.png", t.left, t.top, t.width(), t.height()).replace(' ', ""), data.as_bytes()).unwrap();
                    }
                    self.keep(format!("text {plain:?} {color:x}"), r, what);
                }
            }
            audit::leave_out(true);
            let bare = shot(a, id);
            audit::leave_out(false);
            let pixels = bare.pixmap().bytes().unwrap().to_vec();
            let look = Look(&pixels, bare.row_bytes(), (bare.width(), bare.height()));
            let texts: Vec<_> = spots.iter().map(|t| t.at).collect();
            for (name, role, h) in Judge::new(a).controls(w) {
                self.marks += 1;
                let Some(r) = look.mark(&h) else { continue };
                let on = |t: &Rect| {
                    let (x, y) = (t.center_x(), t.center_y());
                    x >= h.x && x < h.x + h.w && y >= h.y && y < h.y + h.h
                };
                // A name is enough for what has no edge.
                if !look.framed(&h) && texts.iter().any(on) {
                    continue;
                }
                if r < edge(theme, contrast) {
                    let at = format!("{role}, at {:.0} {:.0}, {what}", h.x, h.y);
                    if let (Some(d), false) = (&dir, self.poor.contains_key(&format!("control {name}"))) {
                        let i = bare.as_image();
                        let data = i.encode(None, skia_safe::EncodedImageFormat::PNG, None).unwrap();
                        let f: String = name.chars().filter(|c| c.is_alphanumeric()).collect();
                        std::fs::write(format!("{d}/{f}-{}-{}-{}-{}.png", h.x, h.y, h.w, h.h), data.as_bytes()).unwrap();
                    }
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

/// Where the keys go is seen wherever they go: what gets the focus changes by
/// the ratio for a mark, over as much as a caret is at least.
#[derive(Default)]
struct Walk {
    poor: BTreeMap<String, String>,
    moves: usize,
    turn: usize,
}
impl Walk {
    fn go(&mut self, a: &mut Studio, theme: Theme, what: &str) -> Result<()> {
        use crate::studio::shell_tests::key;
        const SCALES: [f32; 4] = [1., 1.25, 1.5, 2.];
        let scale = SCALES[self.turn % SCALES.len()];
        self.turn += 1;
        a.dress(theme, 0);
        a.access_listen();
        let look = |a: &mut Studio| {
            let _ = a.tick();
            a.hover = None;
            let id = a.window_ids()[0];
            let image = shot_at(a, id, scale);
            let j = Judge::new(a);
            (image, j.place(), j.spot())
        };
        let mut old = look(a);
        for k in ["Tab", "Tab", "Shift+Tab", "Shift+Tab"] {
            let _ = key(a, k);
            let new = look(a);
            if let (Some(p), Some([x, y, w, h])) = (&new.1, new.2) {
                let moved = old.1.as_ref().is_some_and(|o| o.0 != p.0);
                let whole = w * h > (SIZES[1].0 * SIZES[1].1) as i32 / 8;
                if moved && !whole {
                    self.moves += 1;
                    let n = differs(&old.0, &new.0, [x, y, w, h], scale);
                    if n < 12 {
                        if let Ok(d) = std::env::var("SEEN_DIR") {
                            for (k, i) in [("a", &old.0), ("b", &new.0)] {
                                let png = i.as_image().encode(None, skia_safe::EncodedImageFormat::PNG, None).unwrap();
                                std::fs::write(format!("{d}/f{}-{k}.png", self.moves), png.as_bytes())?;
                            }
                            println!("f{}: {}, {x} {y} {w} {h} at {scale}", self.moves, p.1);
                        }
                        let at = format!("{n} points, {x} {y} {w} {h} at {scale}, {k}, {what}");
                        self.poor.entry(p.1.clone()).or_insert(at);
                    }
                }
            }
            old = new;
        }
        Ok(())
    }
    fn none(self) -> Result<()> {
        println!("{} moves", self.moves);
        let all: Vec<_> = self.poor.iter().map(|(k, v)| format!("{k}: {v}")).collect();
        ensure!(all.is_empty(), "{} are not seen\n{}", all.len(), all.join("\n"));
        ensure!(self.moves > 50, "only {} moves", self.moves);
        Ok(())
    }
}
/// How many pixels in and around this place differ by three to one.
fn differs(a: &Bitmap, b: &Bitmap, [x, y, w, h]: [i32; 4], scale: f32) -> usize {
    let (pa, pb) = (a.pixmap(), b.pixmap());
    let (pa, pb) = (pa.bytes().unwrap(), pb.bytes().unwrap());
    let size = (a.width(), a.height());
    let (a, b) = (Look(pa, a.row_bytes(), size), Look(pb, b.row_bytes(), size));
    let at = |v: i32| (v as f32 * scale) as i32;
    let (rows, columns) = (at(y - 5)..at(y + h + 5), at(x - 5)..at(x + w + 5));
    let mut all = rows.flat_map(|y| columns.clone().map(move |x| (x, y)));
    let far = |(x, y): &(i32, i32)| match (a.at(*x, *y), b.at(*x, *y)) {
        (Some(p), Some(q)) => p != q && theme::ratio(p, q) >= 3.,
        _ => false,
    };
    all.by_ref().filter(far).take(100).count()
}
macro_rules! walks {
    ($($name:ident $theme:ident)*) => { $(
        #[test]
        fn $name() -> Result<()> {
            let mut walk = Walk::default();
            every_place(PROFILES[0], &mut |a, what| walk.go(a, Theme::$theme, what))?;
            every_panel(PROFILES[0], &mut |a, what| walk.go(a, Theme::$theme, what))?;
            walk.none()
        }
    )* };
}
walks! {
    the_focus_is_seen_in_the_dark_theme Dark
    the_focus_is_seen_in_the_light_theme Light
    the_focus_is_seen_in_high_contrast HighContrast
}

/// What is on, chosen or open is not told by a colour alone: something of it
/// changes by three to one, which is seen without colours as well.
#[derive(Default)]
struct Signs {
    known: std::collections::BTreeSet<String>,
    tried: BTreeMap<String, usize>,
    poor: BTreeMap<String, String>,
}
impl Signs {
    fn go(&mut self, a: &mut Studio, theme: Theme, what: &str) -> Result<()> {
        a.dress(theme, 0);
        a.access_listen();
        let look = |a: &mut Studio| {
            let _ = a.tick();
            a.hover = None;
            let id = a.window_ids()[0];
            let image = shot(a, id);
            (image, Judge::new(a).switches(0))
        };
        let mut old = look(a);
        for n in 0..old.1.len() {
            let Some((name, was, h)) = old.1.get(n).cloned() else { break };
            let kind: String = name.chars().filter(|c| !c.is_ascii_digit()).collect();
            let tried = self.tried.entry(kind.clone()).or_default();
            *tried += 1;
            if *tried > 3 || self.known.contains(&kind) {
                continue;
            }
            let (x, y) = (h.x + h.w / 2., h.y + h.h / 2.);
            let _ = a.press(x, y).and_then(|()| a.release());
            let new = look(a);
            let now = new.1.iter().find(|s| s.0 == name && s.2.x == h.x && s.2.y == h.y);
            if let Some(now) = now.filter(|s| s.1 != was) {
                let at = [h.x, h.y, h.w, h.h].map(|v| v as i32);
                let count = differs(&old.0, &new.0, at, 1.);
                self.known.insert(kind.clone());
                if count < 12 {
                    self.poor.insert(kind, format!("{count} points, {at:?}, {was:?} to {:?}, {what}", now.1));
                }
            }
            old = new;
        }
        Ok(())
    }
    fn none(self) -> Result<()> {
        println!("{} switches: {:?}", self.known.len(), self.known);
        let all: Vec<_> = self.poor.iter().map(|(k, v)| format!("{k}: {v}")).collect();
        ensure!(all.is_empty(), "{} are told by colour alone\n{}", all.len(), all.join("\n"));
        ensure!(self.known.len() > 40, "only {} switches", self.known.len());
        Ok(())
    }
}
macro_rules! signs {
    ($($name:ident $theme:ident)*) => { $(
        #[test]
        fn $name() -> Result<()> {
            let mut signs = Signs::default();
            // The other pages are one program that goes from one to the next.
            every_place(PROFILES[0], &mut |a, what| match what.starts_with("go.") {
                true => signs.go(a, Theme::$theme, what),
                false => Ok(()),
            })?;
            every_panel(PROFILES[0], &mut |a, what| signs.go(a, Theme::$theme, what))?;
            signs.none()
        }
    )* };
}
signs! {
    no_colour_alone_tells_what_is_on_in_the_dark_theme Dark
    no_colour_alone_tells_what_is_on_in_the_light_theme Light
    no_colour_alone_tells_what_is_on_in_high_contrast HighContrast
}
