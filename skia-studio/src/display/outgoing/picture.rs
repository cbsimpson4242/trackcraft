// SPDX-License-Identifier: GPL-3.0-or-later
//! The small picture that goes along with the pointer: what is dragged, and
//! how many files that makes.
use crate::{
    paint::{Draw, Fonts},
    theme::{EDGE, MID, PANEL, RED, TEXT},
};
use skia_safe::{AlphaType, ColorType, ImageInfo};

/// What kind of thing goes out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Sound,
    Notes,
    /// A preset, or any other file.
    Sheet,
}
/// Pixels row by row: blue, green, red and how much covers what is below. All
/// of them cover it whole, as X11 shows no others without help.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    /// Pixels for one point.
    pub scale: f32,
    pub pixels: Vec<u8>,
}
const HIGH: f32 = 30.;
/// The longest name that is shown whole.
const ROOM: f32 = 190.;

impl Picture {
    pub fn draw(fonts: &Fonts, sort: Sort, name: &str, count: usize, scale: f32) -> Option<Self> {
        let mut surface = skia_safe::surfaces::raster_n32_premul((8, 8))?;
        let mut hits = vec![];
        let d = Draw {
            canvas: surface.canvas(),
            fonts,
            hits: &mut hits,
            sx: scale,
            sy: scale,
        };
        let mut shown = name.to_string();
        if d.measure(&shown, 12.) > ROOM {
            while d.measure(&shown, 12.) > ROOM - 12. && shown.pop().is_some() {}
            shown.push('…');
        }
        let more = if count > 1 {
            count.to_string()
        } else {
            String::new()
        };
        let badge = match count > 1 {
            true => d.measure_bold(&more, 11.).ceil() + 14.,
            false => 0.,
        };
        let wide = (34. + d.measure(&shown, 12.).ceil() + 12. + badge).ceil();
        // Whole pixels, and on Wayland whole points besides.
        let (w, h) = ((wide * scale).round() as i32, (HIGH * scale).round() as i32);
        let mut surface = skia_safe::surfaces::raster_n32_premul((w, h))?;
        let canvas = surface.canvas();
        canvas.scale((scale, scale));
        let mut d = Draw {
            canvas,
            fonts,
            hits: &mut hits,
            sx: scale,
            sy: scale,
        };
        let (line, _) = d.unit();
        d.rect(0., 0., wide, HIGH, 0., EDGE);
        d.rect(line, line, wide - 2. * line, HIGH - 2. * line, 0., PANEL);
        glyph(&mut d, sort);
        d.text(34., HIGH / 2., 12., &shown, TEXT);
        if count > 1 {
            d.rect(wide - badge - 3., 6., badge - 3., HIGH - 12., 4., RED);
            let c = crate::theme::ON_RED;
            let x = wide - badge - 3. + (badge - 3. - d.measure_bold(&more, 11.)) / 2.;
            d.bold(x, HIGH / 2., 11., &more, c);
        }
        let info = ImageInfo::new((w, h), ColorType::BGRA8888, AlphaType::Premul, None);
        let row = w as usize * 4;
        let mut pixels = vec![0; row * h as usize];
        surface
            .read_pixels(&info, &mut pixels, row, (0, 0))
            .then_some(Self {
                width: w as usize,
                height: h as usize,
                scale,
                pixels,
            })
    }
}
fn glyph(d: &mut Draw<'_>, sort: Sort) {
    let (x, y) = (10., HIGH / 2.);
    match sort {
        Sort::Sound => {
            for (k, h) in [4., 10., 14., 6., 11., 5.].into_iter().enumerate() {
                d.rect(x + k as f32 * 3., y - h / 2., 2., h, 0., MID);
            }
        }
        Sort::Notes => {
            for (dx, dy, w) in [(0., 3., 7.), (5., -2., 8.), (10., -7., 7.)] {
                d.rect(x + dx, y + dy, w, 4., 0., MID);
            }
        }
        Sort::Sheet => {
            d.rect(x + 1., y - 8., 14., 16., 0., MID);
            for k in 0..3 {
                d.rect(x + 4., y - 4. + k as f32 * 4., 8., 1., 0., PANEL);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_opaque_and_grows_with_the_scale() -> anyhow::Result<()> {
        let fonts = Fonts::new()?;
        for sort in [Sort::Sound, Sort::Notes, Sort::Sheet] {
            let one = Picture::draw(&fonts, sort, "Lead", 1, 1.).unwrap();
            let two = Picture::draw(&fonts, sort, "Lead", 1, 2.).unwrap();
            assert_eq!(two.height, one.height * 2);
            assert_eq!(two.width % 2, 0);
            assert_eq!(one.pixels.len(), one.width * one.height * 4);
            assert!(one.pixels.chunks(4).all(|p| p[3] == 255));
            // Something is on it besides the ground.
            let kinds: std::collections::BTreeSet<_> = one.pixels.chunks(4).collect();
            assert!(kinds.len() > 3);
            // The number of files makes room for itself, a long name does not.
            let many = Picture::draw(&fonts, sort, "Lead", 12, 1.).unwrap();
            assert!(many.width > one.width);
            let long = Picture::draw(&fonts, sort, &"Lead ".repeat(200), 12, 1.).unwrap();
            assert!(long.width < 300, "{}", long.width);
        }
        Ok(())
    }
}
