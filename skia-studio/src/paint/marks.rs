// SPDX-License-Identifier: GPL-3.0-or-later
//! Lets a test see where every text went, how much of it is on show, and what
//! it lies on. Nothing is painted for it: where things go does not depend on
//! the picture.
use skia_safe::{Canvas, Font, Rect};
use std::cell::RefCell;

/// In the order of drawing, in pixels of the window.
#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    /// A solid area, as far as it is on show.
    Fill(Rect),
    /// A text: what its letters cover, and the part of the window that they
    /// can be seen in.
    Text {
        text: String,
        ink: Rect,
        seen: Rect,
        from: From,
    },
    /// A text that got shorter as it had no room, and what became of it.
    Short(String, String, From),
    /// What comes next may lie over all that is there.
    Over,
}
/// The line of the program that draws it.
pub type From = &'static std::panic::Location<'static>;
thread_local!(static MARKS: RefCell<Option<Vec<Mark>>> = const { RefCell::new(None) });

pub fn watch() {
    MARKS.with(|m| *m.borrow_mut() = Some(vec![]));
}
pub fn taken() -> Vec<Mark> {
    MARKS.with(|m| m.borrow_mut().take()).unwrap_or_default()
}
fn put(mark: impl FnOnce() -> Mark) {
    MARKS.with(|m| {
        if let Some(all) = m.borrow_mut().as_mut() {
            all.push(mark());
        }
    });
}
fn seen(canvas: &Canvas) -> Rect {
    Rect::from(canvas.device_clip_bounds().unwrap_or_default())
}
pub fn fill(canvas: &Canvas, r: Rect) {
    put(|| {
        let r = canvas.local_to_device_as_3x3().map_rect(r).0;
        let mut on = seen(canvas);
        if !on.intersect(r) {
            on = Rect::default();
        }
        Mark::Fill(on)
    });
}
pub fn text(canvas: &Canvas, font: &Font, at: (f32, f32), text: &str, from: From) {
    if text.trim().is_empty() {
        return;
    }
    put(|| {
        let ink = font.measure_str(text, None).1.with_offset(at);
        Mark::Text {
            text: text.into(),
            ink: canvas.local_to_device_as_3x3().map_rect(ink).0,
            seen: seen(canvas),
            from,
        }
    });
}
#[track_caller]
pub fn short(whole: &str, rest: &str) {
    short_from(whole, rest, std::panic::Location::caller());
}
/// The same for one that waited until it was known how much room there is.
pub fn short_from(whole: &str, rest: &str, from: From) {
    if !whole.trim().is_empty() {
        put(|| Mark::Short(whole.into(), rest.into(), from));
    }
}
pub fn over() {
    put(|| Mark::Over);
}
