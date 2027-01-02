// SPDX-License-Identifier: GPL-3.0-or-later
//! Drawing for the help: the panel beside the workspace, the manual with the
//! key reference, notes about controls and the card of the tour. What they say
//! and do is in `studio/help.rs`.
use super::{
    palette::{caps, field, thumb, wrap},
    *,
};
use crate::paint::fitting;
use crate::studio::{
    commands::registry,
    help::{
        article::{key_name, keys, plain},
        text::{spans, Span},
        Entry, Key, Manual, Part, Piece, Reader, Reveal, Texts,
    },
    keymap::Keymap,
};
use std::collections::HashMap;

/// Text and its lines.
const SIZE: f32 = 12.;
const STEP_Y: f32 = 18.;
/// Buttons, and rows of the lists.
const BUTTON: f32 = 24.;
const ROW: f32 = 24.;
/// Width and height of a small picture beside a text.
const PICTURE: (f32, f32) = (76., 38.);
/// The manual: title and field, the buttons, and the line at the bottom.
const ABOVE: f32 = 92.;
const BELOW: f32 = 30.;
const COLUMN: f32 = 290.;

fn put(d: &mut Draw<'_>, part: Part, x: f32, y: f32, w: f32, h: f32) {
    d.hit(Action::Help(part), x, y, w, h);
}
fn book_size(w: f32, h: f32) -> (f32, f32) {
    ((w - 48.).min(1100.), (h - 40.).min(860.))
}
/// Rows of the lists that a window this high has room for.
pub fn book_rows(h: f32) -> usize {
    // Before the first drawing nobody knows how high the window is.
    let (_, h) = book_size(1160., if h < 300. { 560. } else { h });
    ((h - ABOVE - BELOW - 8.) / ROW).max(1.) as usize
}
pub fn key_rows(h: f32) -> usize {
    book_rows(h)
}

// ---------------------------------------------------------------- articles

#[derive(Clone, Copy, PartialEq)]
enum Style {
    Body,
    Quiet,
    Bold,
    Head,
    Cap,
}
struct Word {
    x: f32,
    y: f32,
    w: f32,
    text: String,
    style: Style,
    link: Option<usize>,
}
/// An article cut into words at their places.
pub struct Laid {
    /// Width and scale that it was made for.
    key: [u32; 3],
    words: Vec<Word>,
    /// Upper edge and height of every link, and upper edges of named rows.
    links: Vec<(f32, f32)>,
    /// Small pictures, with their upper edges.
    pictures: Vec<(f32, Vec<f32>)>,
    rows: HashMap<String, (f32, f32)>,
    height: f32,
}
struct Flow<'a, 'b> {
    d: &'a Draw<'b>,
    laid: Laid,
    width: f32,
    x: f32,
    y: f32,
    left: f32,
    link: usize,
}
impl Flow<'_, '_> {
    fn measure(&self, text: impl Show, style: Style) -> f32 {
        let text = &text.said();
        match style {
            Style::Bold | Style::Head => self.d.measure_bold(text, SIZE),
            Style::Quiet => self.d.measure(text, 11.),
            Style::Cap => self.d.measure(text, 10.) + 12.,
            Style::Body => self.d.measure(text, SIZE),
        }
    }
    /// Words one after the other, on to the next line where one is full.
    fn text(&mut self, text: &str, style: Style, link: Option<usize>) {
        let gap = self.d.measure(" ", SIZE);
        if text.starts_with(' ') && self.x > self.left {
            self.x += gap;
        }
        let mut first = true;
        for word in text.split_whitespace() {
            if !first {
                self.x += gap;
            }
            first = false;
            let w = self.measure(own(word), style);
            // A mark after a link or key stays with it.
            let mark = word.len() == 1 && ".,:;)".contains(word);
            if self.x + w > self.width && self.x > self.left && !mark {
                self.line();
            }
            self.push(word.into(), w, style, link);
        }
        if !first && text.ends_with(' ') {
            self.x += gap;
        }
    }
    fn push(&mut self, text: String, w: f32, style: Style, link: Option<usize>) {
        if let Some(l) = link.and_then(|i| self.laid.links.get_mut(i)) {
            l.1 = self.y + STEP_Y - l.0;
        }
        let (x, y) = (self.x, self.y);
        self.laid.words.push(Word {
            x,
            y,
            w,
            text,
            style,
            link,
        });
        self.x += w;
    }
    fn line(&mut self) {
        (self.x, self.y) = (self.left, self.y + STEP_Y);
    }
    fn spans(&mut self, texts: &Texts, map: &Keymap, all: &[Span], style: Style) {
        for s in all {
            match s {
                Span::Text(t) => self.text(t, style, None),
                Span::Key(id) => {
                    let key = key_name(texts, map, id);
                    let w = self.measure(&key, Style::Cap);
                    if self.x + w > self.width && self.x > self.left {
                        self.line();
                    }
                    // Without a key it is only the name of the action.
                    match map.label(id).is_empty() {
                        true => self.text(&key, Style::Bold, None),
                        false => self.push(key, w, Style::Cap, None),
                    }
                }
                Span::Link(_, words) => self.anchor(words, style),
            }
        }
    }
    fn anchor(&mut self, words: &str, style: Style) {
        let i = self.link;
        self.link += 1;
        self.laid.links.push((self.y, STEP_Y));
        let lines = self.laid.words.len();
        self.text(words, style, Some(i));
        // It may have begun on the next line.
        if let Some(w) = self.laid.words.get(lines) {
            let top = w.y;
            self.laid.links[i] = (top, self.y + STEP_Y - top);
        }
    }
    /// Name at the left and its keys at the right, below it if there is no room.
    fn title(&mut self, name: &str, key: &str) {
        self.text(name, Style::Bold, None);
        if key.is_empty() {
            return self.line();
        }
        let w = self.measure(own(key), Style::Cap).min(self.width - self.left);
        if self.x + 12. + w > self.width {
            self.line();
        }
        self.x = self.width - w;
        self.push(key.into(), w, Style::Cap, None);
        self.line();
    }
}
fn lay(d: &Draw<'_>, v: &View<'_>, r: &Reader, width: f32) -> Laid {
    let (texts, map) = (&v.desk.help.texts, &v.desk.map);
    let mut f = Flow {
        d,
        laid: Laid {
            key: [width, d.sx, d.sy].map(f32::to_bits),
            words: vec![],
            links: vec![],
            pictures: vec![],
            rows: HashMap::new(),
            height: 0.,
        },
        width,
        x: 0.,
        y: 0.,
        left: 0.,
        link: 0,
    };
    let pieces = r.article.iter().flat_map(|a| &a.pieces);
    for (row, piece) in pieces {
        (f.x, f.left) = (0., 0.);
        let top = f.y;
        match piece {
            Piece::Text(all) => {
                f.spans(texts, map, all, Style::Body);
                f.line();
                f.y += 6.;
            }
            Piece::Item(all) => {
                f.push("•".into(), 8., Style::Body, None);
                (f.x, f.left) = (14., 14.);
                f.spans(texts, map, all, Style::Body);
                f.line();
                f.y += 3.;
            }
            Piece::Picture {
                title,
                values,
                about,
            } => {
                f.laid.pictures.push((f.y, values.clone()));
                (f.x, f.left) = (PICTURE.0 + 12., PICTURE.0 + 12.);
                f.text(say(title), Style::Bold, None);
                f.line();
                f.spans(texts, map, about, Style::Body);
                f.line();
                f.y = f.y.max(top + PICTURE.1) + 7.;
            }
            Piece::Heading(h) => {
                f.y += if f.y > 0. { 10. } else { 0. };
                f.text(h, Style::Head, None);
                f.line();
                f.y += 5.;
            }
            Piece::Setting { name, range, about } => {
                f.text(name, Style::Bold, None);
                f.line();
                if !range.is_empty() {
                    f.text(range, Style::Quiet, None);
                    f.line();
                }
                if !about.is_empty() {
                    f.spans(texts, map, about, Style::Body);
                    f.line();
                }
                f.y += 7.;
            }
            Piece::Command { at, about } => {
                f.title(&registry().list[*at].name.text(), &keys(map, *at));
                f.text(about, Style::Body, None);
                f.line();
                f.y += 7.;
            }
            Piece::Control { control, at } => {
                let key = at.map(|i| keys(map, i)).unwrap_or_default();
                match control.named() {
                    true => f.title(say(control.label), &key),
                    false => f.title(&texts.word("each"), &key),
                }
                let about = match (control.about(), at) {
                    ("", Some(i)) => registry().list[*i].about.to_string(),
                    (text, _) => say(text).into(),
                };
                f.text(&about, Style::Body, None);
                f.line();
                if let Some(right) = control.right() {
                    f.text(&right, Style::Quiet, None);
                    f.line();
                }
                f.y += 7.;
            }
            Piece::Link(id) => {
                f.anchor(&texts.title(id), Style::Body);
                f.line();
                f.y += 2.;
            }
        }
        if let Some(row) = row {
            f.laid.rows.insert(row.clone(), (top, f.y - top));
        }
    }
    f.laid.height = f.y;
    f.laid
}
/// The text of an article in a field that it scrolls through.
#[allow(clippy::too_many_arguments)]
fn article(d: &mut Draw<'_>, v: &View<'_>, r: &Reader, x: f32, y: f32, w: f32, h: f32, on: bool) {
    // Clear of the bar at the side.
    let width = (w - 20.).max(80.);
    let key = [width, d.sx, d.sy].map(f32::to_bits);
    let known = r.laid.borrow().as_ref().is_some_and(|l| l.key == key);
    if !known {
        let laid = lay(d, v, r, width);
        *r.laid.borrow_mut() = Some(laid);
    }
    let laid = r.laid.borrow();
    let Some(laid) = laid.as_ref() else { return };
    r.limit.set((laid.height + 12. - h).max(0.));
    r.page.set(h);
    let row = r.place.row.as_ref().and_then(|row| laid.rows.get(row));
    let wanted = match r.reveal.take() {
        Some(Reveal::Row) => row.map(|r| (r.0, r.1.max(h * 0.5))),
        Some(Reveal::Link) => r.link.and_then(|i| laid.links.get(i)).copied(),
        None => None,
    };
    if let Some((top, tall)) = wanted {
        let now = r.scroll.get();
        if top < now + 10. || top + tall > now + h - 10. {
            r.scroll.set((top - h * 0.2).max(0.));
        }
    }
    r.move_by(0.);
    // Whole pixels, so that text stays sharp while it scrolls.
    let from = d.py(r.scroll.get());
    d.clip(x, y, w, h);
    if let Some((top, tall)) = row {
        d.rect(x, y + top - from - 4., width + 10., *tall, 3., TINT);
        d.rect(x, y + top - from - 4., 2., *tall, 0., RED);
    }
    let left = x + 8.;
    for (top, values) in &laid.pictures {
        let top = y + top - from;
        if top + PICTURE.1 >= y && top <= y + h {
            levels(d, values, left, top + 2.);
        }
    }
    let mut hits: Vec<(usize, f32, f32, f32)> = vec![];
    for word in &laid.words {
        let top = y + word.y - from;
        let (at, cy) = (left + word.x, top + STEP_Y / 2.);
        if !d.whole(cy, SIZE) {
            continue;
        }
        match word.style {
            Style::Body => d.text(at, cy, SIZE, &word.text, TEXT),
            Style::Quiet => d.text(at, cy, 11., &word.text, MID),
            Style::Bold | Style::Head => d.bold(at, cy, SIZE, &word.text, TEXT),
            Style::Cap => {
                d.bezel(at, top + 1., word.w, 16., 3., FAINT, WELL);
                d.center(at + word.w / 2., cy, 10., &word.text, TEXT);
            }
        }
        if word.style == Style::Head {
            // A heading stands out by more than its weight.
            d.rect(left, top + STEP_Y + 1., width, 1., 0., RULE);
        }
        if let Some(i) = word.link {
            match hits.last_mut() {
                // Words of a link on one line belong together.
                Some(l) if l.0 == i && l.2 == top => l.3 = at + word.w - l.1,
                _ => hits.push((i, at, top, word.w)),
            }
        }
    }
    for (i, at, top, wide) in hits {
        let hot = heat(v, Action::Help(Part::Link(i as u16)));
        d.rect(
            at,
            top + STEP_Y - 2.,
            wide,
            1.,
            0.,
            if hot > 0. { TEXT } else { HOT },
        );
        if on && r.link == Some(i) {
            frame(d, at - 3., top, wide + 6., STEP_Y, TEXT);
        }
        let (a, b) = (top.max(y), (top + STEP_Y).min(y + h));
        put(d, Part::Link(i as u16), at, a, wide, b - a);
    }
    d.restore();
    let whole = laid.height + 12.;
    if whole > h {
        let steps = |v: f32| (v / 10.) as usize;
        let shown = steps(h);
        let top = steps(from).min(steps(whole) - shown);
        thumb(d, x + w - 5., y, h, top, shown, steps(whole));
    }
}
/// Values from -1 to 1, up and down from the line in the middle.
fn levels(d: &mut Draw<'_>, all: &[f32], x: f32, y: f32) {
    let (w, h) = (PICTURE.0, PICTURE.1 - 2.);
    let ((x, y, w, h), (_, unit)) = (d.snap(x, y, w, h), d.unit());
    d.rect(x, y, w, h, 0., WELL);
    let middle = d.py(y + h / 2.);
    d.rect(x, middle, w, unit, 0., RULE);
    let each = (w - 4.) / all.len().max(1) as f32;
    for (i, v) in all.iter().enumerate() {
        let left = d.px(x + 2. + i as f32 * each);
        let wide = d.px(x + 2. + (i + 1) as f32 * each) - left - 2.;
        let tall = d.py(v.abs() * (h / 2. - 2.)).max(unit);
        let top = if *v > 0. { middle - tall } else { middle };
        d.rect(left, top, wide, tall, 0., HOT);
    }
}
/// An outline of whole pixels that covers nothing.
fn frame(d: &mut Draw<'_>, x: f32, y: f32, w: f32, h: f32, c: u32) {
    let ((x, y, w, h), (ux, uy)) = (d.snap(x, y, w, h), d.unit());
    d.rect(x, y, w, uy, 0., c);
    d.rect(x, y + h - uy, w, uy, 0., c);
    d.rect(x, y + uy, ux, h - 2. * uy, 0., c);
    d.rect(x + w - ux, y + uy, ux, h - 2. * uy, 0., c);
}
/// A button with a word on it. Returns where the next one goes.
#[allow(clippy::too_many_arguments)]
fn button(
    d: &mut Draw<'_>,
    v: &View<'_>,
    k: Key,
    label: impl Show,
    x: f32,
    y: f32,
    on: bool,
    can: bool,
) -> f32 {
    let label = &label.said();
    let a = Action::Help(Part::Do(k));
    let w = d.measure(label, 11.) + 16.;
    key(
        d,
        x,
        y,
        w,
        BUTTON - 2.,
        on,
        RED,
        if can { heat(v, a) } else { 0. },
    );
    let ink = match (can, on) {
        (_, true) => ink_on(RED),
        (true, _) => TEXT,
        _ => DIM,
    };
    d.center(x + w / 2., y + (BUTTON - 2.) / 2., 11., label, ink);
    d.hit(a, x, y, w, BUTTON - 1.);
    x + w + 5.
}

// ------------------------------------------------------------------- panel

fn width(v: &View<'_>, w: f32) -> f32 {
    (v.settings.help_width as f32).min(w * 0.5)
}
/// Where a window over the workspace has room beside the panel: its left edge
/// and its width. In a small window it goes below the panel.
pub(super) fn beside_panel(v: &View<'_>, w: f32) -> (f32, f32) {
    let g = &v.desk.help;
    let Some(p) = g.panel.as_ref().filter(|_| g.manual.is_none()) else {
        return (0., w);
    };
    let wide = width(v, w);
    match (w - wide >= 720., p.right) {
        (false, _) => (0., w),
        (_, true) => (0., w - wide),
        (_, false) => (wide, w - wide),
    }
}
/// Where a panel at the right begins, over work that ends at `end`.
pub(super) fn begins(v: &View<'_>, end: f32) -> Option<f32> {
    let open = v.desk.help.panel.as_ref().is_some_and(|p| p.right);
    let w = end + v.studio.browser_side();
    open.then(|| (end - width(v, w)).max(0.))
}
/// A finger gets a tab of a page that the panel leaves enough of, or none.
fn whole_tabs(d: &mut Draw<'_>, from: f32, to: f32) {
    d.hits.retain(|h| {
        let rest = (from - h.x).max(h.x + h.w - to);
        !matches!(h.action, Action::Tab(_)) || rest >= room::LEAST.min(h.w)
    });
}
fn panel(d: &mut Draw<'_>, v: &View<'_>, w: f32, h: f32) {
    let g = &v.desk.help;
    let Some(p) = &g.panel else { return };
    let texts = &g.texts;
    let wide = width(v, w);
    // The browser at the right stays in view.
    let right = w - v.studio.browser_side() - wide;
    let x = d.px(if p.right { right.max(0.) } else { 0. });
    let (y, tall) = match v.studio.touch_layout() {
        true => (window::ABOVE, h - window::ABOVE),
        false => (TOP, h - TOP - FOOT),
    };
    d.rect(x, y, wide, tall, 0., PANEL);
    if room::on() {
        whole_tabs(d, x, x + wide);
    }
    put(d, Part::Panel, x, y, wide, tall);
    let edge = if p.right { x } else { x + wide - 1. };
    let hot = heat(v, Action::Help(Part::Edge));
    d.rect(edge, y, 1., tall, 0., mix(FRAME, TEXT, hot));
    if p.focus {
        frame(d, x, y, wide, tall, HOT);
    }
    let (left, room) = (x + 14., wide - 28.);
    let r = &p.reader;
    let (title, kind) = match &r.article {
        Some(a) => (a.title.as_str(), a.kind.as_str()),
        None => ("", ""),
    };
    let kind = fit(d, own(kind), 10., room);
    d.text(left, y + 15., 10., &kind, MID);
    let title = fit_bold(d, own(title), 15., room);
    d.bold(left, y + 34., 15., &title, TEXT);
    // Two rows of buttons where one is too narrow.
    let mut at = (left, y + 50.);
    let can = v
        .studio
        .help_shown()
        .and_then(crate::studio::help::target)
        .is_some();
    let follow = if p.pinned { "following" } else { "follow" };
    for (k, word, on, can) in [
        (Key::Back, "back", false, r.can(true)),
        (Key::Forward, "forward", false, r.can(false)),
        (Key::Show, "show", false, can),
        (Key::Pin, follow, p.pinned, true),
        (Key::Side, "side", false, true),
        (Key::Keys(false), "manual", false, true),
        (Key::Close, "close", false, true),
    ] {
        let label = texts.word(word);
        if at.0 + d.measure(&label, 11.) + 16. > left + room {
            at = (left, at.1 + BUTTON + 2.);
        }
        at.0 = button(d, v, k, &label, at.0, at.1, on, can);
    }
    let top = at.1 + BUTTON + 6.;
    d.rect(x + 1., top, wide - 2., 1., 0., RULE);
    let foot = 24.;
    article(
        d,
        v,
        r,
        left - 8.,
        top + 8.,
        room + 16.,
        y + tall - foot - top - 10.,
        p.focus,
    );
    let line = y + tall - foot;
    d.rect(x + 1., line, wide - 2., 1., 0., RULE);
    let own = v.desk.map.label("help.focus");
    let words = match p.focus {
        true => plain(texts, &v.desk.map, &spans(&texts.word("panel-keys"))),
        false => texts.say("panel-rest", &[&own]),
    };
    let words = fit(d, &words, 10., room);
    d.text(left, line + foot / 2., 10., &words, MID);
    // Reaches past the line, as the pointer needs.
    put(d, Part::Edge, edge - 3., y, 7., tall);
}

// ------------------------------------------------------------------ manual

fn manual(d: &mut Draw<'_>, v: &View<'_>, m: &Manual, w: f32, h: f32) {
    let texts = &v.desk.help.texts;
    d.veil(0., 0., w, h, 150);
    put(d, Part::Shade, 0., 0., w, h);
    let (pw, ph) = book_size(w, h);
    let (x, y) = (d.px((w - pw) / 2.), d.py((h - ph) / 2.));
    d.bezel(x - 1., y - 1., pw + 2., ph + 2., 9., INK, INK);
    d.bezel(x, y, pw, ph, 8., FRAME, PANEL);
    put(d, Part::Panel, x, y, pw, ph);
    // The two pages, then what can be done here.
    let mut at = x + 14.;
    let line = y + 12.;
    at = button(
        d,
        v,
        Key::Keys(false),
        texts.word("manual"),
        at,
        line,
        !m.keys,
        true,
    );
    at = button(
        d,
        v,
        Key::Keys(true),
        texts.word("reference"),
        at,
        line,
        m.keys,
        true,
    ) + 14.;
    if m.keys {
        at = button(d, v, Key::Here, texts.word("here"), at, line, m.here, true);
    } else {
        at = button(
            d,
            v,
            Key::Back,
            texts.word("back"),
            at,
            line,
            false,
            m.reader.can(true),
        );
        at = button(
            d,
            v,
            Key::Forward,
            texts.word("forward"),
            at,
            line,
            false,
            m.reader.can(false),
        );
    }
    let can = m.keys
        || v.studio
            .help_shown()
            .and_then(crate::studio::help::target)
            .is_some();
    button(d, v, Key::Show, texts.word("show"), at, line, false, can);
    let close = texts.word("close");
    let cw = d.measure(&close, 11.) + 16.;
    button(
        d,
        v,
        Key::Close,
        &close,
        x + pw - 14. - cw,
        line,
        false,
        true,
    );
    let empty = texts.word(if m.keys { "find-keys" } else { "find" });
    let wide = if m.keys { pw - 28. } else { COLUMN - 14. };
    field(d, x + 14., y + 46., wide, 32., &m.query, &empty, true);
    let (top, rows) = (y + ABOVE, if m.keys { key_rows(h) } else { book_rows(h) });
    let list = if m.keys { pw - 28. } else { COLUMN - 22. };
    for (n, e) in m.rows.iter().skip(m.top).take(rows).enumerate() {
        let ry = top + n as f32 * ROW;
        entry(d, v, m, e, n, x + 14., ry, list);
    }
    if m.rows.is_empty() {
        let (cx, cy) = (x + 14. + list / 2., top + 30.);
        d.center(cx, cy, 12., texts.word("nothing"), TEXT);
    }
    let end = if m.keys {
        x + pw - 10.
    } else {
        x + COLUMN - 4.
    };
    thumb(d, end, top, rows as f32 * ROW, m.top, rows, m.rows.len());
    if !m.keys {
        let left = x + COLUMN + 14.;
        d.rect(x + COLUMN + 4., y + 46., 1., ph - 46. - BELOW, 0., RULE);
        let room = pw - COLUMN - 30.;
        if let Some(a) = &m.reader.article {
            let kind = fit(d, &a.kind, 10., room);
            d.text(left, y + 52., 10., &kind, MID);
            let title = fit_bold(d, &a.title, 16., room);
            d.bold(left, y + 71., 16., &title, TEXT);
        }
        let tall = ph - ABOVE - BELOW - 6.;
        article(d, v, &m.reader, left - 8., top, room + 16., tall, true);
    }
    let foot = y + ph - BELOW;
    d.rect(x + 1., foot, pw - 2., 1., 0., RULE);
    let words = texts.word(if m.keys { "keys-keys" } else { "manual-keys" });
    let words = plain(texts, &v.desk.map, &spans(&words));
    let count = m
        .rows
        .iter()
        .filter(|r| !matches!(r, Entry::Group(_) | Entry::Area(_)))
        .count();
    let count = texts.say("count", &[&count.to_string()]);
    let words = fit(d, &words, 10., pw - 48. - d.measure(&count, 10.));
    d.text(x + 14., foot + BELOW / 2., 10., &words, MID);
    d.right(x + pw - 14., foot + BELOW / 2., 10., &count, MID);
}
#[allow(clippy::too_many_arguments)]
fn entry(d: &mut Draw<'_>, v: &View<'_>, m: &Manual, e: &Entry, n: usize, x: f32, y: f32, w: f32) {
    let cy = y + ROW / 2.;
    let a = Action::Help(Part::Row(n as u16));
    if let Entry::Group(name) = e {
        let name = fit_bold(d, name, 12., w - 8.);
        d.bold(x + 2., cy + 2., 12., &name, TEXT);
        return d.rect(x, y + ROW - 1., w, 1., 0., RULE);
    }
    if m.top + n == m.at {
        d.bezel(x, y, w, ROW - 2., 4., mix(RED, INK, 0.35), TINT);
        d.rect(x + 1., y + 4., 3., ROW - 10., 1., RED);
    } else if heat(v, a) > 0. {
        d.rect(x, y, w, ROW - 2., 4., RAISED);
    }
    let cy = cy - 1.;
    match e {
        Entry::Area(name) => {
            let open = m.open.as_ref() == Some(name);
            // A small arrow, down while it is open.
            let (ax, r) = (x + 14., 3.5);
            match open {
                true => d.poly(
                    &[(ax - r, cy - r / 2.), (ax + r, cy - r / 2.), (ax, cy + r)],
                    TEXT,
                ),
                false => d.poly(
                    &[(ax - r / 2., cy - r), (ax + r, cy), (ax - r / 2., cy + r)],
                    TEXT,
                ),
            }
            let name = fit_bold(d, known(name), 12., w - 34.);
            d.bold(x + 24., cy, 12., &name, TEXT);
        }
        Entry::Found(f) => {
            let left = if m.query.trim().is_empty() { 28. } else { 12. };
            // Only the area, where there is no room for the family as well.
            let mut side = f.side.as_str();
            if d.measure(own(side), 10.) > w * 0.42 {
                side = side.split("   •").next().unwrap_or(side);
            }
            let side = fit(d, own(side), 10., w * 0.42);
            let room = w - left - 16. - d.measure(&side, 10.);
            let title = fit(d, &f.title, 12., room);
            d.text(x + left, cy, 12., &title, TEXT);
            d.right(x + w - 6., cy, 10., &side, MID);
        }
        Entry::Command(i) => {
            let c = &registry().list[*i];
            let (one, two) = (d.px(x + w * 0.27), d.px(x + w * 0.46));
            let name = fit(d, &c.name, 12., one - x - 20.);
            d.text(x + 12., cy, 12., &name, TEXT);
            let all: Vec<String> = v.desk.map.keys(*i).iter().map(|k| k.to_string()).collect();
            // As many as there is room for.
            let mut shown = all.len();
            let wide = |d: &Draw<'_>, n: usize| -> f32 {
                all[..n]
                    .iter()
                    .map(|k| (d.measure(k, 10.) + 12.).max(20.) + 4.)
                    .sum()
            };
            while shown > 1 && wide(d, shown) > two - one - 10. {
                shown -= 1;
            }
            caps(d, &all[..shown], one + wide(d, shown), y + 2., TEXT);
            let about = fit(d, &c.about, 11., x + w - two - 6.);
            d.text(two, cy, 11., &about, MID);
        }
        Entry::Group(_) => {}
    }
    d.hit(a, x, y, w, ROW);
}

// --------------------------------------------------- notes and the tour card

fn clear(a: (f32, f32, f32, f32), h: &crate::bridge::Hit) -> bool {
    a.0 + a.2 <= h.x || h.x + h.w <= a.0 || a.1 + a.3 <= h.y || h.y + h.h <= a.1
}
/// A place for a card beside a control, and never over it.
fn beside(h: &crate::bridge::Hit, cw: f32, ch: f32, w: f32, tall: f32) -> Option<(f32, f32)> {
    let across = (h.x + h.w / 2. - cw / 2.).clamp(8., (w - cw - 8.).max(8.));
    let down = (h.y + h.h / 2. - ch / 2.).clamp(8., (tall - ch - 8.).max(8.));
    let gap = 10.;
    let spots = [
        (across, h.y - ch - gap),
        (across, h.y + h.h + gap),
        (h.x + h.w + gap, down),
        (h.x - cw - gap, down),
    ];
    let inside = |(x, y): &(f32, f32)| {
        *x >= 4.
            && *y >= 4.
            && x + cw <= w - 4.
            && y + ch <= tall - 4.
            && clear((*x, *y, cw, ch), h)
    };
    spots.into_iter().find(inside)
}
fn card(d: &mut Draw<'_>, x: f32, y: f32, w: f32, h: f32) -> (f32, f32) {
    let (x, y) = (d.px(x), d.py(y));
    d.over();
    d.bezel(x - 1., y - 1., w + 2., h + 2., 5., INK, INK);
    d.bezel(x, y, w, h, 4., FRAME, PANEL);
    (x, y)
}
/// All of a text that had no room, where the pointer rests on it.
fn whole(d: &mut Draw<'_>, v: &View<'_>, w: f32, h: f32) {
    let Some((x, y)) = v.desk.help.hint.bare else { return };
    let Some((text, at)) = fitting::whole_at(d, x, y) else { return };
    let lines = wrap(d, &text, 11., 250.);
    let widest = lines.iter().map(|t| d.measure(t, 11.)).fold(0., f32::max);
    let (cw, ch) = (widest + 20., 11. + lines.len() as f32 * 15.);
    let at = crate::bridge::Hit {
        action: Action::Help(Part::Panel),
        x: at.left,
        y: at.top,
        w: at.width(),
        h: at.height(),
    };
    let Some((x, y)) = beside(&at, cw, ch, w, h) else { return };
    let (x, y) = card(d, x, y, cw, ch);
    for (n, t) in lines.iter().enumerate() {
        d.text(x + 10., y + 13. + n as f32 * 15., 11., t, TEXT);
    }
}
/// What the note about a control says: its heading and the lines below.
pub fn note_words(v: &View<'_>, a: Action) -> Option<(String, Vec<String>)> {
    let g = &v.desk.help;
    let help = commands::explain(v, a);
    let row = v.studio.row_words(a);
    let mut lines = vec![];
    let title = match (&help, row) {
        (Some(h), _) => h.title.clone(),
        // The rows of the inspector are all handled in one way, which says
        // nothing about what one of them is.
        (None, Some((name, about))) => {
            lines.extend([about, spoken(v, a)].into_iter().filter(|l| !l.is_empty()));
            name
        }
        // A knob is called what its curve is called.
        (None, None) => {
            let about = || hands::use_of(v, a).map_or_else(|| spoken(v, a), Into::into);
            v.studio.name_of(a).unwrap_or_else(about)
        }
    };
    if title.is_empty() {
        return None;
    }
    let value = v.studio.value_of(a);
    lines.extend(value.map(|t| g.texts.say("value", &[&t])));
    let key = help.map(|h| h.keys).unwrap_or_default();
    if !key.is_empty() {
        lines.push(g.texts.say("key", &[&key]));
    }
    let more = v.desk.map.label("help.focus");
    if !more.is_empty() {
        lines.push(g.texts.say("more", &[&more]));
    }
    Some((title, lines))
}
fn hint(d: &mut Draw<'_>, v: &View<'_>, w: f32, h: f32) {
    let Some(a) = v.desk.help.hint.shown else { return whole(d, v, w, h) };
    let Some(hit) = d.hits.iter().rev().find(|h| h.action == a).copied() else {
        return;
    };
    let Some((title, mut lines)) = note_words(v, a) else {
        return;
    };
    // What had no room on it, unless it stands here already.
    let area = skia_safe::Rect::from_xywh(hit.x, hit.y, hit.w, hit.h);
    let cut = fitting::whole_in(d, area).into_iter();
    let cut = cut.filter(|t| *t != title && !lines.iter().any(|l| l.contains(t.as_str())));
    let cut: Vec<_> = cut.take(4).collect();
    lines.splice(0..0, cut);
    const ROOM: f32 = 250.;
    let titles = wrap(d, &title, 11., ROOM);
    let lines: Vec<String> = lines.iter().flat_map(|l| wrap(d, l, 10., ROOM)).collect();
    let widths = titles.iter().map(|t| d.measure_bold(t, 11.));
    let widest = widths
        .chain(lines.iter().map(|t| d.measure(t, 10.)))
        .fold(0., f32::max);
    let (cw, ch) = (
        widest + 20.,
        12. + (titles.len() + lines.len()) as f32 * 15.,
    );
    // It would rather say nothing than lie over the control.
    let Some((x, y)) = beside(&hit, cw, ch, w, h) else {
        return;
    };
    let (x, y) = card(d, x, y, cw, ch);
    let mut at = y + 13.;
    for t in &titles {
        d.bold(x + 10., at, 11., t, TEXT);
        at += 15.;
    }
    for t in &lines {
        d.text(x + 10., at, 10., t, MID);
        at += 15.;
    }
}
fn tour(d: &mut Draw<'_>, v: &View<'_>, w: f32, h: f32) {
    let g = &v.desk.help;
    let Some(t) = &g.tour else { return };
    let (texts, map) = (&g.texts, &v.desk.map);
    const ROOM: f32 = 330.;
    let said = texts.article(&crate::studio::help::Place::topic(t.id()));
    let mut lines: Vec<(String, bool)> = vec![];
    // Lines that begin a paragraph have some space above.
    let mut breaks = vec![];
    for (_, piece) in &said.pieces {
        if let Piece::Text(all) | Piece::Item(all) = piece {
            let text = plain(texts, map, all);
            if !lines.is_empty() {
                breaks.push(lines.len());
            }
            lines.extend(wrap(d, &text, 12., ROOM).into_iter().map(|l| (l, false)));
        }
    }
    if t.is_done() || !t.note.is_empty() {
        breaks.push(lines.len());
    }
    if t.is_done() {
        lines.push((texts.word(t.done_word()), true));
    } else if !t.note.is_empty() {
        lines.extend(wrap(d, &t.note, 11., ROOM).into_iter().map(|l| (l, true)));
    }
    let steps = crate::studio::help::tour::count() - 1;
    let named = |word: &str, id: &str| match map.label(id) {
        k if k.is_empty() => texts.word(word),
        k => told!("{word}  {k}", word = texts.word(word), k),
    };
    let next = match t.at {
        0 => "begin",
        n if n == steps => "finish",
        _ => "next",
    };
    let leave = if t.at == 0 { "not-now" } else { "leave" };
    let mut row = vec![(Key::Step(1), named(next, "help.tour-next"), true)];
    if t.at > 0 {
        row.push((Key::Step(-1), named("before", "help.tour-back"), false));
    }
    row.push((Key::Leave, named(leave, "help.tour-leave"), false));
    let wide: f32 = row.iter().map(|b| d.measure(&b.1, 11.) + 21.).sum();
    let target = v.studio.tour_target(d.hits);
    let (cw, ch) = (
        ROOM.max(wide) + 28.,
        74. + lines.len() as f32 * 17. + breaks.len() as f32 * 6.,
    );
    let low = h - FOOT;
    let side = v.studio.browser_side();
    let about = target.map(|h| match t.browses() && side > 0. {
        true => crate::bridge::Hit {
            x: w - side,
            y: TOP,
            w: side,
            h: low - TOP,
            ..h
        },
        false => h,
    });
    let spot = about.and_then(|t| beside(&t, cw, ch, w, low));
    // In the middle for what has no place, or fills all of it.
    let middle = ((w - cw) / 2., (low - ch) / 2.);
    let corner = (w - cw - 24., TOP + 60.);
    let (x, y) = spot.unwrap_or(if target.is_some() { corner } else { middle });
    let (x, y) = (d.px(x), d.py(y));
    if let Some(t) = target {
        frame(d, t.x - 2., t.y - 2., t.w + 4., t.h + 4., HOT);
        frame(d, t.x - 3., t.y - 3., t.w + 6., t.h + 6., HOT);
    }
    d.bezel(x - 1., y - 1., cw + 2., ch + 2., 7., INK, INK);
    d.bezel(x, y, cw, ch, 6., HOT, PANEL);
    put(d, Part::Card, x, y, cw, ch);
    d.bold(x + 14., y + 18., 14., &said.title, TEXT);
    if t.at > 0 {
        let of = texts.say("step", &[&t.at.to_string(), &steps.to_string()]);
        d.right(x + cw - 14., y + 18., 10., &of, MID);
    }
    let mut at = y + 42.;
    for (i, (l, note)) in lines.iter().enumerate() {
        if breaks.contains(&i) {
            at += 6.;
        }
        if *note {
            d.bold(x + 14., at, 11., l, TEXT);
        } else {
            d.text(x + 14., at, 12., l, TEXT);
        }
        at += 17.;
    }
    let mut bx = x + 14.;
    for (k, label, on) in row {
        bx = button(d, v, k, &label, bx, y + ch - 32., on, true);
    }
}

/// Everything of the help over the finished workspace. Lists and questions are
/// drawn after it and lie on top.
pub(super) fn draw(d: &mut Draw<'_>, v: &View<'_>, w: f32, h: f32) {
    let g = &v.desk.help;
    if let Some(a) = g.mark {
        if let Some(t) = d.hits.iter().rev().find(|h| h.action == a).copied() {
            frame(d, t.x - 2., t.y - 2., t.w + 4., t.h + 4., HOT);
        }
    }
    let low = h - v.studio.touch_strip() - v.studio.pins_room() - if v.piano.panel { PIANO } else { 0. };
    if g.panel.is_some() {
        panel(d, v, w, low);
    }
    hint(d, v, w, h);
    // The card of the tour waits while the window of the browser is open.
    if !v.studio.browser_over() {
        tour(d, v, w, low);
    }
    if let Some(m) = &g.manual {
        manual(d, v, m, w, h - v.studio.touch_floor());
    }
}
