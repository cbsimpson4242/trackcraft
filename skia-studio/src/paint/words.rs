// SPDX-License-Identifier: GPL-3.0-or-later
//! What was written in a window and where, for those who cannot see it. It is
//! kept only while somebody listens, see `studio/access/words.rs`. A text that
//! had no room is kept as a whole.
use skia_safe::{Canvas, Font, Rect};
use std::cell::{Cell, RefCell};

/// A text in the points of its window.
#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub text: String,
    /// Left, top, width and height of what can be seen of it.
    pub area: [f32; 4],
}
enum Mark {
    Word(Word),
    /// A solid area that is drawn over what was there.
    Fill([f32; 4]),
}
/// All of one picture, in the order of drawing.
#[derive(Default)]
pub struct Page {
    marks: Vec<Mark>,
    /// Texts that got shorter, and what became of them.
    short: Vec<(String, String)>,
}
/// Less than this cannot cover a text, in pixels.
const SMALL: f32 = 6.;
/// The part of a text that has to be in sight.
const ENOUGH: f32 = 0.5;
/// How much of it may lie under what was drawn later.
const UNDER: f32 = 0.2;

thread_local!(static ON: Cell<bool> = const { Cell::new(false) });
thread_local!(static PAGE: RefCell<Page> = RefCell::new(Page::default()));

/// Begin with a new picture, if `on`.
pub fn watch(on: bool) {
    ON.set(on);
    if on {
        PAGE.take();
    }
}
/// What was written since, and no more is kept.
pub fn taken() -> Page {
    ON.set(false);
    PAGE.take()
}
/// Draw something that says nothing new, such as the same once more in the
/// glass. Returns what to give to `go_on`.
pub fn pause() -> bool {
    ON.replace(false)
}
pub fn go_on(on: bool) {
    ON.set(on);
}
fn seen(canvas: &Canvas, r: Rect) -> Rect {
    let mut on = canvas.local_to_device_as_3x3().map_rect(r).0;
    let clip = Rect::from(canvas.device_clip_bounds().unwrap_or_default());
    match on.intersect(clip) {
        true => on,
        false => Rect::default(),
    }
}
fn points(r: Rect, (sx, sy): (f32, f32)) -> [f32; 4] {
    [r.left / sx, r.top / sy, r.width() / sx, r.height() / sy]
}
pub fn fill(canvas: &Canvas, r: Rect, scale: (f32, f32)) {
    if !ON.get() || r.width() < SMALL || r.height() < SMALL {
        return;
    }
    let on = seen(canvas, r);
    if on.width() >= SMALL && on.height() >= SMALL {
        PAGE.with_borrow_mut(|p| p.marks.push(Mark::Fill(points(on, scale))));
    }
}
pub fn text(canvas: &Canvas, font: &Font, at: (f32, f32), text: &str, scale: (f32, f32)) {
    if !ON.get() || !text.contains(char::is_alphanumeric) {
        return;
    }
    let ink = font.measure_str(text, None).1.with_offset(at);
    let all = canvas.local_to_device_as_3x3().map_rect(ink).0;
    let on = seen(canvas, ink);
    if on.width() < all.width() * ENOUGH || on.height() < all.height() * ENOUGH {
        return;
    }
    PAGE.with_borrow_mut(|p| {
        let whole = p.short.iter().rev().find(|s| s.1 == text);
        let text = whole.map_or(text, |s| s.0.as_str()).to_string();
        let area = points(on, scale);
        p.marks.push(Mark::Word(Word { text, area }));
    });
}
pub fn short(whole: &str, rest: &str) {
    if ON.get() {
        PAGE.with_borrow_mut(|p| p.short.push((whole.into(), rest.into())));
    }
}
impl Page {
    /// The texts that nothing was drawn over, in the order of drawing.
    pub fn words(&self) -> Vec<Word> {
        let mut out: Vec<Word> = vec![];
        for m in &self.marks {
            match m {
                Mark::Word(w) => out.push(w.clone()),
                Mark::Fill(f) => out.retain(|w| {
                    let [x, y, wide, high] = w.area;
                    let over = |a: f32, b: f32, c: f32, d: f32| ((a + b).min(c + d) - a.max(c)).max(0.);
                    let hidden = over(x, wide, f[0], f[2]) * over(y, high, f[1], f[3]);
                    hidden < wide * high * UNDER
                }),
            }
        }
        out
    }
}
