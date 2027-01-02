// SPDX-License-Identifier: GPL-3.0-or-later
//! Room for the words of other languages.
//!
//! Every place on show was made for the English words, and those of another
//! language may be longer. So while the program speaks another language, a text
//! is not drawn at once. It waits until something is drawn over it or the
//! window is done, and by then it is known what stands around it: the box that
//! it is on, what is clipped, the next text and the next button. One that has
//! no room gets a smaller size, then the shorter wording that a language may
//! have for it, then ends in three dots. What it says as a whole is kept for the
//! note that appears where the pointer rests.
//!
//! In English nothing waits, and every text is drawn as it always was.
use super::*;
use crate::lang::{own, say};
use skia_safe::{IRect, Matrix};
use std::cell::RefCell;

/// Sizes for a text that has little room, down to the smallest in use.
const SIZES: [f32; 5] = [11., 10.5, 10., 9.5, 9.];
/// Between two texts, and between a text and a button.
const GAP: f32 = 4.;
/// Between a text and the edge of the box that it is on. Words that are the same
/// in English stand as near to it as they do there.
const EDGE: f32 = 3.;
/// Letters may be drawn a little wider than they count.
const SLACK: f32 = 1.;

/// A text as somebody asked for it.
#[derive(Clone)]
pub(super) struct Line {
    pub x: f32,
    pub y: f32,
    pub size: f32,
    pub label: String,
    pub color: u32,
    pub anchor: f32,
    pub bold: bool,
    #[cfg(test)]
    pub from: marks::From,
}
/// One that waits.
struct Waits {
    line: Line,
    /// What it says without being cut.
    whole: Option<String>,
    matrix: Matrix,
    clip: IRect,
    /// What its letters cover, in pixels.
    ink: Rect,
}
/// What was cut, and where it stands in the window, in pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct Cut {
    pub at: Rect,
    pub whole: String,
}
#[derive(Default)]
struct Page {
    waits: Vec<Waits>,
    /// Solid areas of this layer, in the order of drawing.
    fills: Vec<Rect>,
    /// Clips of `Draw::clip` that are open.
    clips: Vec<Rect>,
    /// Texts that were cut before they came here, and what they were.
    cut: Vec<(String, String)>,
    /// Texts that come with the room that they have, in points.
    rooms: Vec<(String, f32)>,
    /// The same of those that may reach over the box that they are on.
    free: Vec<(String, f32)>,
    cuts: Vec<Cut>,
}
thread_local! {
    static PAGES: RefCell<Vec<Page>> = const { RefCell::new(vec![]) };
    /// What was cut in the panes of this window that are done.
    static DONE: RefCell<Vec<Cut>> = const { RefCell::new(vec![]) };
}
/// Before a window is drawn.
pub fn begin() {
    DONE.with(|d| d.borrow_mut().clear());
}

/// If texts wait at all.
pub fn waits() -> bool {
    PAGES.with(|p| !p.borrow().is_empty())
}
fn page<T>(what: impl FnOnce(&mut Page) -> T) -> Option<T> {
    PAGES.with(|p| p.borrow_mut().last_mut().map(what))
}
/// Draw a window, or a part of it that has a scale of its own.
pub fn within(d: &mut Draw<'_>, what: impl FnOnce(&mut Draw<'_>)) {
    if crate::lang::now().is_none() {
        return what(d);
    }
    // What waits outside lies below. Its clips are for the outside as well.
    settle(d);
    PAGES.with(|p| p.borrow_mut().push(Page::default()));
    what(d);
    settle(d);
    let done = PAGES.with(|p| p.borrow_mut().pop());
    let cuts = done.map(|p| p.cuts).unwrap_or_default();
    let left = page(|p| p.cuts.extend_from_slice(&cuts)).is_none();
    if left {
        DONE.with(|d| d.borrow_mut().extend(cuts));
    }
}
/// Draw a part of the window with a scale or a place of its own.
pub fn apart(d: &mut Draw<'_>, what: impl FnOnce(&mut Draw<'_>)) {
    // Clips that are open now lie outside of that.
    let open = page(|p| !p.clips.is_empty()).unwrap_or(false);
    if open {
        settle(d);
    }
    let clips = page(|p| std::mem::take(&mut p.clips));
    what(d);
    if open {
        settle(d);
    }
    page(|p| p.clips = clips.unwrap_or_default());
}
/// What was cut so far in this window.
pub fn cuts() -> Vec<Cut> {
    let mut all = DONE.with(|d| d.borrow().clone());
    all.extend(page(|p| p.cuts.clone()).unwrap_or_default());
    all
}
/// This was cut by whoever knew how much room there is.
pub fn cut(whole: &str, rest: &str) {
    page(|p| {
        if p.cut.len() > 100 {
            p.cut.remove(0);
        }
        p.cut.push((rest.into(), whole.into()));
    });
}
/// Whether a text fits a room at a smaller size. Then it is drawn at that one.
pub fn smaller_fits(text: &str, size: f32, room: f32, wide: impl Fn(&str, f32) -> f32) -> bool {
    // English that comes by the way of a file is the same picture as without.
    let english = crate::lang::now().is_none_or(|t| t.code.starts_with("en"));
    if english || !waits() || !sizes(size).any(|s| wide(text, s) <= room) {
        return false;
    }
    page(|p| {
        if p.rooms.len() > 100 {
            p.rooms.remove(0);
        }
        p.rooms.push((text.into(), room));
    });
    true
}
/// The caption of a picture that is narrower than its words has this much room,
/// whatever it is drawn on.
pub fn caption(text: &'static str, room: f32) {
    page(|p| {
        if p.free.len() > 100 {
            p.free.remove(0);
        }
        p.free.push((say(text).into(), room));
    });
}
/// Smaller ones than this that can still be read beside it.
fn sizes(first: f32) -> impl Iterator<Item = f32> {
    SIZES.into_iter().filter(move |s| *s < first && *s >= first - 2.)
}
fn common(a: &Rect, b: &Rect) -> Option<Rect> {
    let mut c = *a;
    c.intersect(*b).then_some(c)
}
impl Waits {
    /// What of it can be seen.
    fn seen(&self) -> Rect {
        common(&self.ink, &Rect::from(self.clip)).unwrap_or_default()
    }
    /// Pixels of a point.
    fn scale(&self) -> f32 {
        self.matrix.scale_x()
    }
    fn measure(&mut self, d: &Draw<'_>) {
        self.ink = self.matrix.map_rect(d.covers(&self.line)).0;
    }
    /// Give it no more than so many pixels.
    fn squeeze(&mut self, d: &Draw<'_>, most: f32) {
        if self.smaller(d, most) {
            return;
        }
        let most = most / self.scale();
        let wide = |l: &Line| d.width(&l.label, l.size, l.bold);
        self.line.size = sizes(self.line.size).last().unwrap_or(self.line.size);
        let whole = self.whole.get_or_insert_with(|| self.line.label.clone());
        let mut chars: Vec<char> = whole.trim_end_matches('…').chars().collect();
        while chars.pop().is_some() {
            self.line.label = chars.iter().collect::<String>().trim_end().to_string() + "…";
            if wide(&self.line) <= most + SLACK {
                break;
            }
        }
        self.measure(d);
    }
    /// The same without cutting anything. If that is not enough, it stays as it is.
    fn smaller(&mut self, d: &Draw<'_>, most: f32) -> bool {
        let most = most / self.scale();
        let wide = |l: &Line| d.width(&l.label, l.size, l.bold);
        if wide(&self.line) <= most + SLACK {
            return true;
        }
        let first = self.line.size;
        let sizes = || sizes(first);
        for size in sizes() {
            self.line.size = size;
            if wide(&self.line) <= most + SLACK {
                self.measure(d);
                return true;
            }
        }
        let whole = self.whole.clone().unwrap_or_else(|| self.line.label.clone());
        if let Some(short) = crate::lang::shorter(&whole) {
            let label = std::mem::replace(&mut self.line.label, short.into());
            for size in [first].into_iter().chain(sizes()) {
                self.line.size = size;
                if wide(&self.line) <= most + SLACK {
                    self.whole = Some(whole);
                    self.measure(d);
                    return true;
                }
            }
            self.line.label = label;
        }
        self.line.size = first;
        false
    }
}
/// The room from one side to the other that the box, the clip and the window
/// leave around a text.
fn bounds(p: &Page, w: &Waits) -> (f32, f32) {
    let (s, clip) = (w.scale(), Rect::from(w.clip));
    let (mut low, mut high) = (clip.left, clip.right);
    let y = (w.ink.top + w.ink.bottom) / 2.;
    let x = match w.line.anchor {
        0. => w.ink.left + 1.,
        1. => w.ink.right - 1.,
        _ => (w.ink.left + w.ink.right) / 2.,
    };
    let has = |r: &Rect| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
    let fills = || p.fills.iter().rev().filter(|f| f.width() > 8. * s && f.height() > 4. * s);
    if let Some(f) = fills().find(|f| has(f)) {
        // Those beside it that are as high go on with it.
        let mut row = *f;
        for g in fills().take(400) {
            let same = (g.top - f.top).abs() < 3. * s && (g.bottom - f.bottom).abs() < 3. * s;
            if same && g.left <= row.right + 3. * s && g.right >= row.left - 3. * s {
                row.join(*g);
            }
        }
        (low, high) = (low.max(row.left), high.min(row.right));
    }
    (low, high)
}
/// How wide it may be between two sides.
fn between(w: &Waits, low: f32, high: f32) -> f32 {
    match w.line.anchor {
        0. => high - w.ink.left,
        1. => w.ink.right - low,
        _ => {
            let middle = (w.ink.left + w.ink.right) / 2.;
            2. * (high - middle).min(middle - low)
        }
    }
}
/// Two texts that would lie over each other.
fn part(d: &Draw<'_>, a: &mut Waits, b: &mut Waits) {
    let s = a.scale();
    let Some(c) = common(&a.seen(), &b.seen()) else { return };
    if c.width() <= SLACK * s || c.height() <= 1.5 * s || a.line.label == b.line.label {
        return;
    }
    // A long value may even begin before the label that it belongs to.
    let first = match (a.line.anchor, b.line.anchor) {
        (l, r) if l == 0. && r == 1. => true,
        (r, l) if l == 0. && r == 1. => false,
        _ => a.ink.left <= b.ink.left,
    };
    let (l, r) = if first { (a, b) } else { (b, a) };
    let gap = GAP * s;
    let least = 14. * s;
    let (wl, wr) = (l.ink.width(), r.ink.width());
    if l.line.anchor == 0. && r.line.anchor == 1. {
        let all = r.ink.right - l.ink.left - gap;
        if all < 2. * least {
            return;
        }
        // The shorter one is left whole while it takes no more than half.
        let half = all / 2.;
        let (most_l, most_r) = match (wl <= half, wr <= half) {
            (true, _) => (wl, all - wl),
            (_, true) => (all - wr, wr),
            _ => (half, half),
        };
        l.squeeze(d, most_l);
        r.squeeze(d, most_r);
        return;
    }
    // The one that ends towards the other gives way.
    let low = l.ink.right + gap;
    let high = r.ink.left - gap;
    let left = between(l, f32::MIN / 4., high);
    let right = between(r, low, f32::MAX / 4.);
    let gives = |w: &Waits, most: f32, end: f32| w.line.anchor != end && most >= least;
    match (gives(l, left, 1.), gives(r, right, 0.)) {
        (true, false) => l.squeeze(d, left),
        (false, true) => r.squeeze(d, right),
        (true, true) if left / wl >= right / wr => l.squeeze(d, left),
        (true, true) => r.squeeze(d, right),
        _ => {}
    }
}
/// A text comes. False if it is to be drawn at once.
pub(super) fn put(d: &Draw<'_>, line: &Line) -> bool {
    if !waits() || line.label.trim().is_empty() {
        return false;
    }
    let matrix = d.canvas.local_to_device_as_3x3();
    let clip = d.canvas.device_clip_bounds().unwrap_or_default();
    let mut new = Waits {
        line: line.clone(),
        whole: None,
        matrix,
        clip,
        ink: Rect::default(),
    };
    new.measure(d);
    page(|p| {
        let was = p.cut.iter().rposition(|c| c.0 == new.line.label);
        new.whole = was.map(|i| p.cut.remove(i).1);
        let room = p.rooms.iter().rposition(|r| r.0 == new.line.label);
        if let Some((_, room)) = room.map(|i| p.rooms.remove(i)) {
            new.smaller(d, room * new.scale());
        }
        let seen = new.seen();
        // What is out of view, or comes in from outside as it scrolls, stays.
        let s = new.scale();
        let begins = match new.line.anchor {
            1. => new.ink.right <= clip.right as f32 + SLACK * s,
            _ => new.ink.left >= clip.left as f32 - SLACK * s,
        };
        let free = p.free.iter().rposition(|r| r.0 == new.line.label);
        if let Some((_, room)) = free.map(|i| p.free.remove(i)) {
            if !new.smaller(d, room * s) {
                new.squeeze(d, room * s);
            }
        } else if seen.width() > 0. && seen.height() > 0. && begins {
            let (low, high) = bounds(p, &new);
            let most = between(&new, low, high);
            let edge = if crate::lang::english(&new.line.label).is_some() { EDGE } else { 0. };
            let fits = new.smaller(d, most - edge * s);
            if most > 6. * s && !fits {
                new.squeeze(d, most);
            }
            for w in &mut p.waits {
                part(d, w, &mut new);
            }
        }
        p.waits.push(new);
    });
    true
}
/// Something solid comes. A small thing such as a button takes its room from
/// the text beside it, anything else lies over it.
pub(super) fn solid(d: &Draw<'_>, r: Rect) {
    if !waits() {
        return;
    }
    let r = d.canvas.local_to_device_as_3x3().map_rect(r).0;
    let clip = Rect::from(d.canvas.device_clip_bounds().unwrap_or_default());
    let Some(r) = common(&r, &clip) else { return };
    page(|p| {
        for w in &mut p.waits {
            let s = w.scale();
            let Some(c) = common(&w.seen(), &r) else { continue };
            let thin = r.width() <= 3. * s || r.height() <= 3. * s;
            if thin || c.width() <= SLACK * s || c.height() <= 1.5 * s {
                continue;
            }
            let gap = GAP * s;
            // Only where the text begins outside of it.
            let most = match w.line.anchor {
                a if a == 0. && w.ink.left + 8. * s < r.left => r.left - gap - w.ink.left,
                a if a == 1. && w.ink.right - 8. * s > r.right => w.ink.right - gap - r.right,
                _ => continue,
            };
            w.squeeze(d, most);
        }
    });
    over(d, r);
    page(|p| p.fills.push(r));
}
/// Something is drawn here, in points. What waits below is drawn first.
pub(super) fn touch(d: &Draw<'_>, r: Rect) {
    if waits() {
        over(d, d.canvas.local_to_device_as_3x3().map_rect(r).0);
    }
}
fn over(d: &Draw<'_>, r: Rect) {
    let below = page(|p| {
        let hit = |w: &Waits| common(&w.seen(), &r).is_some();
        if !p.waits.iter().any(hit) {
            return vec![];
        }
        let all = std::mem::take(&mut p.waits);
        let (below, rest) = all.into_iter().partition(hit);
        p.waits = rest;
        below
    });
    paint(d, below.unwrap_or_default());
}
/// Draw all that waits.
pub(super) fn settle(d: &Draw<'_>) {
    let all = page(|p| {
        p.fills.clear();
        std::mem::take(&mut p.waits)
    });
    paint(d, all.unwrap_or_default());
}
/// Outside of all clips that were opened since, and within its own.
fn paint(d: &Draw<'_>, all: Vec<Waits>) {
    if all.is_empty() {
        return;
    }
    let clips = page(|p| p.clips.clone()).unwrap_or_default();
    for _ in &clips {
        d.canvas.restore();
    }
    for w in all {
        if let Some(whole) = &w.whole {
            super::words::short(whole, &w.line.label);
            #[cfg(test)]
            marks::short_from(whole, &w.line.label, w.line.from);
        }
        d.canvas.save();
        d.canvas.reset_matrix();
        d.canvas.clip_rect(Rect::from(w.clip), None, false);
        d.canvas.concat(&w.matrix);
        d.ink(&w.line);
        d.canvas.restore();
        if let Some(whole) = w.whole.clone() {
            let at = w.seen();
            if !at.is_empty() {
                page(|p| p.cuts.push(Cut { at, whole }));
            }
        }
    }
    for c in clips {
        d.canvas.save();
        d.canvas.clip_rect(c, None, false);
    }
}
pub(super) fn clip(r: Rect) {
    page(|p| p.clips.push(r));
}
pub(super) fn restore() {
    page(|p| p.clips.pop());
}
/// The whole texts of what was cut within an area, in points.
pub fn whole_in(d: &Draw<'_>, r: Rect) -> Vec<String> {
    let r = d.canvas.local_to_device_as_3x3().map_rect(r).0;
    let mut out: Vec<String> = vec![];
    for c in cuts() {
        let (x, y) = ((c.at.left + c.at.right) / 2., (c.at.top + c.at.bottom) / 2.);
        let inside = x >= r.left && x < r.right && y >= r.top && y < r.bottom;
        if inside && !out.contains(&c.whole) {
            out.push(c.whole);
        }
    }
    out
}
/// The text that was cut below a place, in points, and where it stands.
pub fn whole_at(d: &Draw<'_>, x: f32, y: f32) -> Option<(String, Rect)> {
    let m = d.canvas.local_to_device_as_3x3();
    let (at, back) = (m.map_point((x, y)), m.invert()?);
    let near = |c: &&Cut| {
        let r = c.at.with_outset((2., 4.));
        at.x >= r.left && at.x < r.right && at.y >= r.top && at.y < r.bottom
    };
    let all = cuts();
    all.iter().rev().find(near).map(|c| (c.whole.clone(), back.map_rect(c.at).0))
}
/// The width of a text in points, and what its letters cover.
impl Draw<'_> {
    fn width(&self, label: &str, size: f32, bold: bool) -> f32 {
        match bold {
            true => self.measure_bold(own(label), size),
            false => self.measure(own(label), size),
        }
    }
    fn covers(&self, l: &Line) -> Rect {
        let (font, x, base, label) = self.place(l);
        font.measure_str(&*label, None).1.with_offset((x, base))
    }
}
