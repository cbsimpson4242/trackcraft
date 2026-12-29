// SPDX-License-Identifier: GPL-3.0-or-later
//! The picture of the program for title bars and lists of windows, as in
//! `assets/trackcraft.svg`.
use crate::theme::{lookup, MARK_BARS, MARK_HIGH, MARK_LOW, MARK_RIM, MARK_WAVE};
use skia_safe::{
    gradient_shader, paint, AlphaType, Color, ColorType, ImageInfo, Paint, PathBuilder, RRect,
    Rect, TileMode,
};

/// Large enough for every list of windows, and desktops make it smaller.
const SIDE: i32 = 128;

fn color(c: u32) -> Color {
    let c = lookup(c);
    Color::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}
/// Its pixels, row by row: red, green, blue and how much covers what is below.
fn pixels() -> Option<Vec<u8>> {
    let mut surface = skia_safe::surfaces::raster_n32_premul((SIDE, SIDE))?;
    let canvas = surface.canvas();
    canvas.clear(Color::TRANSPARENT);
    let s = SIDE as f32 / 64.;
    canvas.scale((s, s));
    let mut p = Paint::default();
    p.set_anti_alias(true);
    let round = |x, y, w, h, r| RRect::new_rect_xy(Rect::from_xywh(x, y, w, h), r, r);
    let mut tile = p.clone();
    tile.set_shader(gradient_shader::linear(
        ((0., 2.), (0., 62.)),
        &[color(MARK_HIGH), color(MARK_LOW)][..],
        None,
        TileMode::Clamp,
        None,
        None,
    ));
    canvas.draw_rrect(round(2., 2., 60., 60., 14.), &tile);
    let mut rim = p.clone();
    rim.set_stroke(true)
        .set_stroke_width(1.5)
        .set_color(color(MARK_RIM))
        .set_alpha_f(0.7);
    canvas.draw_rrect(round(2.75, 2.75, 58.5, 58.5, 13.25), &rim);
    for (x, y, w, alpha) in [
        (11., 35., 15., 1.),
        (38., 35., 15., 1.),
        (15., 43., 11., 0.75),
        (38., 43., 11., 0.75),
        (19., 51., 7., 0.5),
        (38., 51., 7., 0.5),
    ] {
        p.set_color(color(MARK_BARS)).set_alpha_f(alpha);
        canvas.draw_rrect(round(x, y, w, 5., 2.5), &p);
    }
    p.set_color(color(MARK_WAVE));
    let mut path = PathBuilder::new();
    path.move_to((10., 20.));
    for (x, y) in [
        (15., 20.),
        (18.5, 13.),
        (23., 27.),
        (27.5, 10.),
        (32., 26.),
        (36.5, 10.),
        (41., 27.),
        (45.5, 13.),
        (49., 20.),
        (54., 20.),
    ] {
        path.line_to((x, y));
    }
    let mut wave = p.clone();
    wave.set_stroke(true)
        .set_stroke_width(4.5)
        .set_stroke_cap(paint::Cap::Round)
        .set_stroke_join(paint::Join::Round);
    canvas.draw_path(&path.detach(None), &wave);
    canvas.draw_rrect(round(29., 24., 6., 32., 3.), &p);
    let info = ImageInfo::new((SIDE, SIDE), ColorType::RGBA8888, AlphaType::Unpremul, None);
    let row = SIDE as usize * 4;
    let mut out = vec![0; row * SIDE as usize];
    surface
        .read_pixels(&info, &mut out, row, (0, 0))
        .then_some(out)
}
/// Without one, desktops show the picture of the menu entry or a plain one.
pub fn give(window: &mut sdl2::video::Window) {
    let Some(mut pixels) = pixels() else { return };
    let format = sdl2::pixels::PixelFormatEnum::RGBA32;
    let side = SIDE as u32;
    let made = sdl2::surface::Surface::from_data(&mut pixels, side, side, side * 4, format);
    if let Ok(s) = made {
        window.set_icon(s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picture_has_its_parts_and_clear_corners() {
        let all = pixels().unwrap();
        let at = |x: i32, y: i32| {
            let k = ((y * SIDE + x) * 4) as usize;
            [all[k], all[k + 1], all[k + 2], all[k + 3]]
        };
        assert_eq!(at(0, 0)[3], 0);
        assert_eq!(at(64, 80), [0xff, 0xae, 0x52, 0xff]);
        assert_eq!(at(36, 75), [0x56, 0xd6, 0xc9, 0xff]);
        let tile = at(64, 118);
        assert!(tile[0] < 0x20 && tile[3] == 0xff, "{tile:?}");
    }
}
