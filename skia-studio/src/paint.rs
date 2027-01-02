// SPDX-License-Identifier: GPL-3.0-or-later
//! All coordinates are logical. Straight edges, rules and text baselines land on
//! physical pixels. Curves and diagonals stay anti-aliased.
use crate::{
    bridge::{Action, Hit},
    lang::{own, Show},
    theme::{lookup, BASE, HOT, INK, TEXT, WELL},
};
use skia_safe::{
    canvas::SrcRectConstraint, gradient_shader, images, paint::Cap, AlphaType, Canvas, Color,
    ColorType, Data, FilterMode, Font, FontHinting, FontMgr, FontStyle, ImageInfo, Paint,
    PathBuilder, Rect, TileMode, Typeface,
};
use std::cell::Cell;

#[path = "paint/fitting.rs"]
pub mod fitting;

pub struct Fonts(Typeface, Typeface);
impl Fonts {
    pub fn new() -> anyhow::Result<Self> {
        let mgr = FontMgr::new();
        let find = |style| {
            ["DejaVu Sans", "Liberation Sans", "sans-serif"]
                .iter()
                .find_map(|name| mgr.match_family_style(*name, style))
                .ok_or_else(|| anyhow!("No sans serif font available"))
        };
        Ok(Self(find(FontStyle::normal())?, find(FontStyle::bold())?))
    }
}
pub struct Draw<'a> {
    pub canvas: &'a Canvas,
    pub fonts: &'a Fonts,
    pub hits: &'a mut Vec<Hit>,
    /// Physical pixels per logical unit.
    pub sx: f32,
    pub sy: f32,
}
/// Absorbs float noise so equal logical edges always pick the same pixel.
const SLOP: f32 = 1e-3;
/// Nearest physical edge.
fn edge(v: f32, s: f32) -> f32 {
    (v * s + SLOP).round()
}
/// Whole pixels for a rule or type size. Ties go down, so a hairline at 150% stays one pixel.
fn weight(v: f32, s: f32) -> f32 {
    (v * s - 0.5 - SLOP).ceil().max(1.)
}
/// Physical start and end of a fill. Neighbours share edges. Rules keep a constant weight.
fn span(v: f32, len: f32, s: f32, rule: bool) -> (f32, f32) {
    let a = edge(v, s);
    let b = if rule && len <= 2. {
        a + weight(len, s)
    } else {
        edge(v + len, s).max(a + 1.)
    };
    (a, b)
}
fn argb(c: u32) -> Color {
    let c = lookup(c);
    #[cfg(test)]
    audit::filled(c);
    Color::from_argb(255, (c >> 16) as u8, (c >> 8) as u8, c as u8)
}
fn fill(c: u32) -> Paint {
    let mut p = Paint::default();
    p.set_color(argb(c)).set_anti_alias(true);
    p
}
fn stroke(c: u32, w: f32) -> Paint {
    let mut p = fill(c);
    p.set_stroke(true)
        .set_stroke_width(w)
        .set_stroke_cap(Cap::Round);
    p
}
/// What a line through these points covers.
fn around(pts: &[(f32, f32)], w: f32) -> Rect {
    let mut all = Rect::from_xywh(pts[0].0, pts[0].1, 0., 0.);
    for p in pts {
        all = Rect::new(all.left.min(p.0), all.top.min(p.1), all.right.max(p.0), all.bottom.max(p.1));
    }
    all.with_outset((w / 2. + 0.5, w / 2. + 0.5))
}
#[allow(clippy::too_many_arguments)]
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
        let rect = self.pixels(x, y, w, h, r <= 0.);
        fitting::solid(self, rect);
        #[cfg(test)]
        marks::fill(self.canvas, rect);
        words::fill(self.canvas, rect, (self.sx, self.sy));
        let mut p = fill(c);
        if r > 0. {
            self.canvas.draw_round_rect(rect, r, r, &p);
        } else {
            p.set_anti_alias(false);
            self.canvas.draw_rect(rect, &p);
        }
    }
    /// Darken what is already drawn. 255 is black.
    pub fn veil(&mut self, x: f32, y: f32, w: f32, h: f32, strength: u8) {
        fitting::touch(self, self.pixels(x, y, w, h, false));
        let mut p = fill(0);
        p.set_alpha(strength).set_anti_alias(false);
        self.canvas.draw_rect(self.pixels(x, y, w, h, false), &p);
    }
    /// Lay some of the panel's dark over what is there.
    pub fn haze(&mut self, x: f32, y: f32, w: f32, h: f32, alpha: f32) {
        if w <= 0. || h <= 0. {
            return;
        }
        let rect = self.pixels(x, y, w, h, false);
        fitting::touch(self, rect);
        let mut p = fill(BASE);
        p.set_alpha_f(alpha).set_anti_alias(false);
        self.canvas.draw_rect(rect, &p);
    }
    /// Lay a colour over what is already drawn. 255 covers it.
    pub fn wash(&mut self, x: f32, y: f32, w: f32, h: f32, c: u32, strength: u8) {
        if w <= 0. || h <= 0. {
            return;
        }
        fitting::touch(self, self.pixels(x, y, w, h, false));
        let mut p = fill(c);
        p.set_alpha(strength).set_anti_alias(false);
        self.canvas.draw_rect(self.pixels(x, y, w, h, false), &p);
    }
    /// Continuous vertical gradient.
    pub fn shade(&mut self, x: f32, y: f32, w: f32, h: f32, top: u32, bottom: u32) {
        if w <= 0. || h <= 0. {
            return;
        }
        let rect = self.pixels(x, y, w, h, false);
        fitting::solid(self, rect);
        #[cfg(test)]
        marks::fill(self.canvas, rect);
        words::fill(self.canvas, rect, (self.sx, self.sy));
        let colors = [argb(top), argb(bottom)];
        let mut p = fill(top);
        p.set_anti_alias(false)
            .set_dither(true)
            .set_shader(gradient_shader::linear(
                ((rect.left, rect.top), (rect.left, rect.bottom)),
                &colors[..],
                None,
                TileMode::Clamp,
                None,
                None,
            ));
        self.canvas.draw_rect(rect, &p);
    }
    fn pixels(&self, x: f32, y: f32, w: f32, h: f32, rule: bool) -> Rect {
        let (l, r) = span(x, w, self.sx, rule);
        let (t, b) = span(y, h, self.sy, rule);
        Rect::new(l / self.sx, t / self.sy, r / self.sx, b / self.sy)
    }
    /// The pixels that `rect` fills for these bounds: left, top, right, bottom.
    pub fn snapped(&self, x: f32, y: f32, w: f32, h: f32) -> [i32; 4] {
        let ((l, r), (t, b)) = (span(x, w, self.sx, true), span(y, h, self.sy, true));
        [l, t, r, b].map(|v| v as i32)
    }
    /// Logical position of the nearest physical column.
    pub fn px(&self, x: f32) -> f32 {
        edge(x, self.sx) / self.sx
    }
    /// Logical position of the nearest physical row.
    pub fn py(&self, y: f32) -> f32 {
        edge(y, self.sy) / self.sy
    }
    /// Logical size of a hairline, always whole pixels.
    pub fn unit(&self) -> (f32, f32) {
        (weight(1., self.sx) / self.sx, weight(1., self.sy) / self.sy)
    }
    /// Snapped bounds, so insets by `unit` give borders of equal weight.
    pub fn snap(&self, x: f32, y: f32, w: f32, h: f32) -> (f32, f32, f32, f32) {
        let r = self.pixels(x, y, w, h, false);
        (r.left, r.top, r.right - r.left, r.bottom - r.top)
    }
    /// Bordered panel with an even hairline on all sides.
    pub fn bezel(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, border: u32, face: u32) {
        let ((x, y, w, h), (ux, uy)) = (self.snap(x, y, w, h), self.unit());
        self.rect(x, y, w, h, r, border);
        self.rect(x + ux, y + uy, w - 2. * ux, h - 2. * uy, r - 1., face);
    }
    pub fn circle(&mut self, x: f32, y: f32, r: f32, c: u32) {
        fitting::touch(self, Rect::from_xywh(x - r, y - r, 2. * r, 2. * r));
        self.canvas.draw_circle((x, y), r, &fill(c));
    }
    pub fn line(&mut self, x: f32, y: f32, x2: f32, y2: f32, w: f32, c: u32) {
        if (x == x2 || y == y2) && self.sx != 1. {
            // Between whole pixels a straight line would be a blurred one.
            return self.elbow(&[(x, y), (x2, y2)], w, c);
        }
        fitting::touch(self, around(&[(x, y), (x2, y2)], w));
        self.canvas.draw_line((x, y), (x2, y2), &stroke(c, w));
    }
    pub fn arc(&mut self, x: f32, y: f32, r: f32, from: f32, sweep: f32, w: f32, c: u32) {
        fitting::touch(self, Rect::from_xywh(x - r, y - r, r * 2., r * 2.));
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
            fitting::touch(self, around(pts, p.stroke_width()));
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
    /// A curve and its weight, so that where it is level it is as crisp as a
    /// rule between whole scales. It moves by half a pixel at most.
    pub fn level(&self, mut pts: Vec<(f32, f32)>, w: f32) -> (Vec<(f32, f32)>, f32) {
        if self.sx == 1. {
            return (pts, w);
        }
        let t = weight(w, self.sx);
        let half = (t % 2.) / 2.;
        let was: Vec<f32> = pts.iter().map(|p| p.1).collect();
        for (i, two) in was.windows(2).enumerate() {
            if (two[0] - two[1]).abs() < SLOP {
                let y = ((two[0] * self.sy - half + SLOP).round() + half) / self.sy;
                (pts[i].1, pts[i + 1].1) = (y, y);
            }
        }
        (pts, t / self.sx)
    }
    /// A line with a dark rim around it. Level stretches of both are crisp.
    pub fn rimmed(&mut self, line: Vec<(f32, f32)>, w: f32, rim: f32, c: u32) {
        let (line, wide) = self.level(line, w);
        let rim = if self.sx == 1. { rim } else { self.unit().0 };
        self.path(&line, wide + 2. * rim, INK);
        self.path(&line, wide, c);
    }
    /// Horizontal and vertical strokes only. Whole pixel weight, crisp on both sides.
    pub fn elbow(&mut self, pts: &[(f32, f32)], w: f32, c: u32) {
        let t = weight(w, self.sx);
        let fit = |v: f32, s: f32| {
            if t % 2. == 1. {
                ((v * s + SLOP).floor() + 0.5) / s
            } else {
                edge(v, s) / s
            }
        };
        let pts: Vec<_> = pts
            .iter()
            .map(|&(x, y)| (fit(x, self.sx), fit(y, self.sy)))
            .collect();
        let mut p = stroke(c, t / self.sx);
        p.set_stroke_cap(Cap::Square);
        self.shape(&pts, p, false)
    }
    pub fn poly(&mut self, pts: &[(f32, f32)], c: u32) {
        self.shape(pts, fill(c), true)
    }
    /// A filled shape that lets what lies below show through.
    pub fn glaze(&mut self, pts: &[(f32, f32)], c: u32, alpha: f32) {
        let mut p = fill(c);
        p.set_alpha_f(alpha);
        self.shape(pts, p, true)
    }
    /// A picture of cells that let what lies below show through, 255 not at all.
    /// They are in rows of the same length, for which `rows` has the upper edge
    /// and the height. Every cell is as wide as the others, in whole pixels.
    pub fn cells(&mut self, (x, w): (f32, f32), rows: &[(f32, f32)], cells: &[u8], c: u32) {
        let wide = cells.len() / rows.len().max(1);
        let size = (wide as i32, rows.len() as i32);
        let info = ImageInfo::new(size, ColorType::Alpha8, AlphaType::Premul, None);
        let data = Data::new_copy(cells);
        let Some(image) = images::raster_from_data(&info, data, wide) else {
            return;
        };
        let mut p = fill(c);
        p.set_anti_alias(false);
        for (i, &(y, h)) in rows.iter().enumerate() {
            fitting::touch(self, self.pixels(x, y, w, h, false));
            let from = Rect::from_xywh(0., i as f32, wide as f32, 1.);
            self.canvas.draw_image_rect_with_sampling_options(
                &image,
                Some((&from, SrcRectConstraint::Strict)),
                self.pixels(x, y, w, h, false),
                FilterMode::Nearest,
                &p,
            );
        }
    }
    pub fn clip(&mut self, x: f32, y: f32, w: f32, h: f32) {
        self.canvas.save();
        let rect = Rect::new(self.px(x), self.py(y), self.px(x + w), self.py(y + h));
        self.canvas.clip_rect(rect, None, false);
        fitting::clip(rect);
    }
    pub fn restore(&mut self) {
        fitting::restore();
        self.canvas.restore();
    }
    fn font(&self, size: f32, bold: bool) -> Font {
        let face = if bold { &self.fonts.1 } else { &self.fonts.0 };
        // Whole pixel sizes, with vertical hinting only so spacing stays even.
        let mut font = Font::new(face.clone(), weight(size, self.sy) / self.sy);
        font.set_subpixel(true).set_hinting(FontHinting::Slight);
        font
    }
    pub fn measure(&self, label: impl Show, size: f32) -> f32 {
        self.font(size, false).measure_str(label.show(), None).0
    }
    pub fn measure_bold(&self, label: impl Show, size: f32) -> f32 {
        self.font(size, true).measure_str(label.show(), None).0
    }
    #[cfg_attr(test, track_caller)]
    #[allow(clippy::too_many_arguments)]
    fn label(&self, x: f32, y: f32, size: f32, label: &str, color: u32, anchor: f32, bold: bool) {
        // What has no room at all, see `told` in `workspace.rs`.
        if size <= 0. {
            return;
        }
        let line = fitting::Line {
            x,
            y,
            size,
            label: label.into(),
            color,
            anchor,
            bold,
            #[cfg(test)]
            from: std::panic::Location::caller(),
        };
        // In another language it waits until it is known how much room it has.
        if !fitting::put(self, &line) {
            self.ink(&line);
        }
    }
    /// The font of a text, where it begins and stands, and its letters in the
    /// order of drawing.
    fn place<'t>(&self, l: &'t fitting::Line) -> (Font, f32, f32, std::borrow::Cow<'t, str>) {
        let font = self.font(l.size, l.bold);
        // What is read from right to left is still drawn from the left.
        let label = crate::lang::turn::line(&l.label);
        let x = if l.anchor == 0. {
            l.x
        } else {
            l.x - l.anchor * font.measure_str(&*label, None).0
        };
        // Centre capitals and digits on `y`, then sit them on a physical row.
        let cap = match font.metrics().1.cap_height {
            h if h > 0. => h,
            _ => font.size() * 0.73,
        };
        let cap = (cap * self.sy).round();
        let base = (l.y * self.sy - cap / 2. + SLOP).round() + cap;
        (font, self.px(x), base / self.sy, label)
    }
    fn ink(&self, l: &fitting::Line) {
        let (font, x, base, label) = self.place(l);
        #[cfg(test)]
        audit::text(self.canvas, &font, (x, base), &label, l.color);
        #[cfg(test)]
        marks::text(self.canvas, &font, (x, base), &l.label, l.from);
        #[cfg(test)]
        if audit::blank() {
            return;
        }
        words::text(self.canvas, &font, (x, base), &l.label, (self.sx, self.sy));
        self.canvas.draw_str(&*label, (x, base), &font, &fill(l.color));
    }
    #[cfg_attr(test, track_caller)]
    pub fn text(&mut self, x: f32, y: f32, size: f32, t: impl Show, c: u32) {
        self.label(x, y, size, &t.show(), c, 0., false)
    }
    #[cfg_attr(test, track_caller)]
    pub fn center(&mut self, x: f32, y: f32, size: f32, t: impl Show, c: u32) {
        self.label(x, y, size, &t.show(), c, 0.5, false)
    }
    #[cfg_attr(test, track_caller)]
    pub fn right(&mut self, x: f32, y: f32, size: f32, t: impl Show, c: u32) {
        self.label(x, y, size, &t.show(), c, 1., false)
    }
    #[cfg_attr(test, track_caller)]
    pub fn bold(&mut self, x: f32, y: f32, size: f32, t: impl Show, c: u32) {
        self.label(x, y, size, &t.show(), c, 0., true)
    }
    /// Whether a line of text at this height is in view as a whole. Half a
    /// line at the edge of what scrolls is of no use.
    pub fn whole(&self, y: f32, size: f32) -> bool {
        let half = size * 0.55;
        let seen = self.canvas.local_clip_bounds();
        seen.is_some_and(|r| y - half >= r.top && y + half <= r.bottom)
    }
    /// What comes next may lie over all that is drawn so far, as a list or a
    /// question does.
    pub fn over(&mut self) {
        fitting::settle(self);
        #[cfg(test)]
        marks::over();
    }
    /// The line where typed text goes. An input method opens beside it.
    pub fn caret(&mut self, x: f32, y: f32, h: f32) {
        self.rect(x, y, 1., h, 0., HOT);
        let rect = Rect::from_xywh(self.px(x), y, 1., h);
        let matrix = self.canvas.local_to_device_as_3x3();
        CARET.set(Some(matrix.map_rect(rect).0));
    }
}
thread_local!(static CARET: Cell<Option<Rect>> = const { Cell::new(None) });
/// Before a window is drawn.
pub fn forget_caret() {
    CARET.set(None);
}
/// Draws what an input method has put together so far at the caret, over the
/// page of width `w`. Returns where the caret is, in pixels, if there is one.
pub fn draft(
    canvas: &Canvas,
    fonts: &Fonts,
    (sx, sy): (f32, f32),
    w: f32,
    text: &str,
) -> Option<Rect> {
    let caret = CARET.get()?;
    if text.is_empty() {
        return Some(caret);
    }
    let back = canvas.local_to_device_as_3x3().invert()?;
    let (at, _) = back.map_rect(caret);
    let mut d = Draw {
        canvas,
        fonts,
        hits: &mut vec![],
        sx,
        sy,
    };
    let (wide, h) = (d.measure(own(text), 13.) + 10., at.height() + 6.);
    let x = d.px(at.left.min(w - wide - 4.).max(4.));
    let y = d.py(at.top - 3.);
    d.bezel(x, y, wide, h, 3., HOT, WELL);
    d.text(x + 5., y + h / 2., 13., own(text), TEXT);
    let (_, line) = d.unit();
    d.rect(x + 4., y + h - 4., wide - 8., line, 0., HOT);
    Some(caret)
}

#[path = "paint/words.rs"]
pub mod words;
#[cfg(test)]
#[path = "paint/marks.rs"]
pub mod marks;
/// Lets a test see how readable every text is where it was really drawn.
#[cfg(test)]
pub mod audit {
    use crate::theme::ratio;
    use skia_safe::{AlphaType, Canvas, ColorType, Font, ImageInfo};
    use std::{cell::RefCell, collections::BTreeSet};

    /// A text, its colour by name, and its contrast with what was below it.
    pub type Seen = (String, u32, f32);
    thread_local!(static SEEN: RefCell<Option<Vec<Seen>>> = const { RefCell::new(None) });
    thread_local!(static FILLS: RefCell<Option<BTreeSet<u32>>> = const { RefCell::new(None) });
    thread_local!(static BLANK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
    /// Leave out every text from now on, to see what else there is.
    pub fn leave_out(on: bool) {
        BLANK.set(on);
    }
    pub fn blank() -> bool {
        BLANK.get()
    }
    /// Remember every colour from now on.
    pub fn watch_fills() {
        FILLS.with(|s| *s.borrow_mut() = Some(BTreeSet::new()));
    }
    pub fn fills() -> BTreeSet<u32> {
        FILLS.with(|s| s.borrow_mut().take()).unwrap_or_default()
    }
    pub fn filled(c: u32) {
        FILLS.with(|s| s.borrow_mut().as_mut().map(|s| s.insert(c & 0xFF_FFFF)));
    }
    pub fn begin() {
        SEEN.with(|s| *s.borrow_mut() = Some(vec![]));
    }
    pub fn end() -> Vec<Seen> {
        SEEN.with(|s| s.borrow_mut().take()).unwrap_or_default()
    }
    pub fn text(canvas: &Canvas, font: &Font, at: (f32, f32), label: &str, color: u32) {
        let on = SEEN.with(|s| s.borrow().is_some());
        if !on || label.trim().is_empty() {
            return;
        }
        // The middle of the text, before it is drawn.
        let (w, h) = (font.measure_str(label, None).0, font.size() * 0.35);
        let p = canvas
            .local_to_device_as_3x3()
            .map_point((at.0 + w / 2., at.1 - h));
        let clip = canvas.device_clip_bounds().unwrap_or_default();
        let inside = |v: f32, a: i32, b: i32| (a..b).contains(&(v as i32));
        if !inside(p.x, clip.left, clip.right) || !inside(p.y, clip.top, clip.bottom) {
            return;
        }
        let info = ImageInfo::new((1, 1), ColorType::BGRA8888, AlphaType::Unpremul, None);
        let mut px = [0u8; 4];
        if canvas.read_pixels(&info, &mut px, 4, (p.x as i32, p.y as i32)) {
            let ground = (px[2] as u32) << 16 | (px[1] as u32) << 8 | px[0] as u32;
            let seen = (label.to_string(), color, ratio(color, ground));
            SEEN.with(|s| s.borrow_mut().as_mut().map(|s| s.push(seen)));
        }
    }
}
