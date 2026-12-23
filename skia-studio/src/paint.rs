// SPDX-License-Identifier: GPL-3.0-or-later
//! All coordinates are logical. Skia handles text rasterization at display density.
use crate::bridge::{Action, Hit};
use skia_safe::{
    paint::Cap, Canvas, Color, Font, FontMgr, FontStyle, Paint, PathBuilder, Rect, Typeface,
};

pub struct Fonts(Typeface, Typeface);
impl Fonts {
    pub fn new() -> anyhow::Result<Self> {
        let mgr = FontMgr::new();
        let find = |style| {
            ["DejaVu Sans", "Liberation Sans", "sans-serif"]
                .iter()
                .find_map(|name| mgr.match_family_style(*name, style))
                .ok_or_else(|| anyhow::anyhow!("No sans serif font available"))
        };
        Ok(Self(find(FontStyle::normal())?, find(FontStyle::bold())?))
    }
}
pub struct Draw<'a> {
    pub canvas: &'a Canvas,
    pub fonts: &'a Fonts,
    pub hits: &'a mut Vec<Hit>,
}
fn fill(c: u32) -> Paint {
    let mut p = Paint::default();
    p.set_color(Color::from_argb(
        255,
        (c >> 16) as u8,
        (c >> 8) as u8,
        c as u8,
    ))
    .set_anti_alias(true);
    p
}
fn stroke(c: u32, w: f32) -> Paint {
    let mut p = fill(c);
    p.set_stroke(true)
        .set_stroke_width(w)
        .set_stroke_cap(Cap::Round);
    p
}
#[allow(dead_code, clippy::too_many_arguments)]
impl Draw<'_> {
    pub fn hit(&mut self, action: Action, x: f32, y: f32, w: f32, h: f32) {
        if w > 0. && h > 0. {
            self.hits.push(Hit { action, x, y, w, h });
        }
    }
    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, c: u32) {
        if w <= 0. || h <= 0. {
            return;
        }
        let rect = Rect::from_xywh(x, y, w, h);
        if r > 0. {
            self.canvas.draw_round_rect(rect, r, r, &fill(c));
        } else {
            self.canvas.draw_rect(rect, &fill(c));
        }
    }
    pub fn circle(&mut self, x: f32, y: f32, r: f32, c: u32) {
        self.canvas.draw_circle((x, y), r, &fill(c));
    }
    pub fn line(&mut self, x: f32, y: f32, x2: f32, y2: f32, w: f32, c: u32) {
        self.canvas.draw_line((x, y), (x2, y2), &stroke(c, w));
    }
    pub fn arc(&mut self, x: f32, y: f32, r: f32, from: f32, sweep: f32, w: f32, c: u32) {
        self.canvas.draw_arc(
            Rect::from_xywh(x - r, y - r, r * 2., r * 2.),
            from,
            sweep,
            false,
            &stroke(c, w),
        );
    }
    fn shape(&mut self, pts: &[(f32, f32)], p: Paint, closed: bool) {
        if let Some((point, rest)) = pts.split_first() {
            let mut path = PathBuilder::new();
            path.move_to(*point);
            for q in rest {
                path.line_to(*q);
            }
            if closed {
                path.close();
            }
            self.canvas.draw_path(&path.detach(None), &p);
        }
    }
    pub fn path(&mut self, pts: &[(f32, f32)], w: f32, c: u32) {
        self.shape(pts, stroke(c, w), false)
    }
    pub fn poly(&mut self, pts: &[(f32, f32)], c: u32) {
        self.shape(pts, fill(c), true)
    }
    pub fn clip(&mut self, x: f32, y: f32, w: f32, h: f32) {
        self.canvas.save();
        self.canvas
            .clip_rect(Rect::from_xywh(x, y, w, h), None, false);
    }
    pub fn restore(&mut self) {
        self.canvas.restore();
    }
    fn font(&self, size: f32, bold: bool) -> Font {
        let face = if bold { &self.fonts.1 } else { &self.fonts.0 };
        let mut font = Font::new(face.clone(), size);
        font.set_subpixel(true);
        font
    }
    pub fn measure(&self, label: &str, size: f32) -> f32 {
        self.font(size, false).measure_str(label, None).0
    }
    fn label(&self, x: f32, y: f32, size: f32, label: &str, color: u32, anchor: f32, bold: bool) {
        let font = self.font(size, bold);
        let m = font.metrics().1;
        let x = if anchor == 0. {
            x
        } else {
            x - anchor * font.measure_str(label, None).0
        };
        self.canvas.draw_str(
            label,
            (x, y - (m.ascent + m.descent) * 0.5),
            &font,
            &fill(color),
        );
    }
    pub fn text(&mut self, x: f32, y: f32, size: f32, t: &str, c: u32) {
        self.label(x, y, size, t, c, 0., false)
    }
    pub fn center(&mut self, x: f32, y: f32, size: f32, t: &str, c: u32) {
        self.label(x, y, size, t, c, 0.5, false)
    }
    pub fn right(&mut self, x: f32, y: f32, size: f32, t: &str, c: u32) {
        self.label(x, y, size, t, c, 1., false)
    }
    pub fn bold(&mut self, x: f32, y: f32, size: f32, t: &str, c: u32) {
        self.label(x, y, size, t, c, 0., true)
    }
}
