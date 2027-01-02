// SPDX-License-Identifier: GPL-3.0-or-later
//! Help inside the program: a panel for whatever has the focus, the manual and
//! the key reference, hints, and a tour for the first start.
//!
//! The texts are plain files under `src/help`, one topic after the other, named
//! after the entries of the program's own tables. Ranges, units, keys and the
//! controls of a page are not in them: `things.rs` and `article.rs` take those
//! from the tables. `text_tests.rs` walks every table and fails where a text is
//! missing or left over. `workspace/help.rs` draws all of it.
//!
//! A new device, module, modulator, note effect or instrument needs a topic
//! with its id and a line for each setting and port. A new command needs a `!`
//! line in one topic. A new page needs a topic and its line in `pages.rs`.
use super::*;
use crate::bridge::Tab as Page;
use keymap::Chord;
use std::{
    cell::{Cell, RefCell},
    hash::{DefaultHasher, Hash, Hasher},
    rc::Rc,
};

#[path = "help/article.rs"]
pub mod article;
#[path = "help/book.rs"]
pub mod book;
#[path = "help/export.rs"]
mod export;
#[path = "help/focus.rs"]
mod focus;
#[path = "help/hints.rs"]
mod hints;
#[path = "help/line.rs"]
mod line;
#[path = "help/pages.rs"]
pub mod pages;
#[path = "help/pictures.rs"]
pub mod pictures;
#[path = "help/search.rs"]
pub(super) mod search;
#[path = "help/show.rs"]
mod show;
#[path = "help/text.rs"]
pub mod text;
#[path = "help/things.rs"]
pub mod things;
#[path = "help/tour.rs"]
pub mod tour;

pub use article::{Article, Piece, Texts};
pub use book::{Entry, Manual};
pub use hints::Hint;
use settings::Side;
pub use show::target;

/// A topic, and a row of it to bring into view.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Place {
    pub topic: String,
    pub row: Option<String>,
}
impl Place {
    pub fn topic(id: impl Into<String>) -> Self {
        Self {
            topic: id.into(),
            row: None,
        }
    }
    pub fn row(id: impl Into<String>, row: impl Into<String>) -> Self {
        Self {
            topic: id.into(),
            row: Some(row.into()),
        }
    }
}

/// Parts of the help on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The panel or the manual where nothing else is, and what lies behind.
    Panel,
    Shade,
    /// The edge that sets the width of the panel.
    Edge,
    /// A link, by its place in the text.
    Link(u16),
    /// A row of the list in the manual, from the first in view.
    Row(u16),
    Do(Key),
    /// The card of the tour, and the note about the control under the pointer.
    Card,
}
impl Part {
    /// The pointer over it, by its place in the program's list.
    pub fn pointer(self) -> usize {
        match self {
            Self::Panel | Self::Shade | Self::Card => 0,
            Self::Edge => 2,
            Self::Link(_) | Self::Row(_) | Self::Do(_) => 1,
        }
    }
}
/// What keys and buttons of the help do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Link(i32),
    Follow,
    Back,
    Forward,
    Scroll(i32),
    Leaf(i32),
    Top,
    End,
    Close,
    Pin,
    Side,
    Wider(i32),
    Show,
    // The list of the manual, and its two pages.
    Move(i32),
    First,
    Last,
    Fold(bool),
    Erase,
    Wipe,
    Keys(bool),
    Here,
    // The tour.
    Step(i32),
    Leave,
}

/// An article on show, where it is scrolled to, and the way there.
#[derive(Default)]
pub struct Reader {
    pub place: Place,
    pub article: Option<Rc<Article>>,
    back: Vec<(Place, f32)>,
    forward: Vec<(Place, f32)>,
    /// The link with the focus, by its place in the text.
    pub link: Option<usize>,
    pub scroll: Cell<f32>,
    /// What the next drawing brings into view.
    pub reveal: Cell<Option<Reveal>>,
    /// Found out by the drawing: how far it can scroll, and the height.
    pub limit: Cell<f32>,
    pub page: Cell<f32>,
    /// The article as it was laid out last.
    pub laid: RefCell<Option<crate::workspace::help::Laid>>,
    /// Texts and keys that the article was made with.
    stamp: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reveal {
    Link,
    Row,
}
/// How far one press scrolls.
const LINE: f32 = 40.;
const LONGEST: usize = 64;
impl Reader {
    fn at(place: Place) -> Self {
        let mut r = Self::default();
        r.show(place);
        r
    }
    /// Another article, without a way back.
    fn show(&mut self, place: Place) {
        self.reveal.set(place.row.is_some().then_some(Reveal::Row));
        self.scroll.set(0.);
        (self.place, self.link, self.article) = (place, None, None);
    }
    fn go(&mut self, place: Place) {
        if place == self.place {
            return;
        }
        self.back.push((self.place.clone(), self.scroll.get()));
        if self.back.len() > LONGEST {
            self.back.remove(0);
        }
        self.forward.clear();
        self.show(place);
    }
    /// Through the articles that were open. False at the end of them.
    fn turn(&mut self, back: bool) -> bool {
        let (from, to) = match back {
            true => (&mut self.back, &mut self.forward),
            false => (&mut self.forward, &mut self.back),
        };
        let Some((place, scroll)) = from.pop() else {
            return false;
        };
        to.push((self.place.clone(), self.scroll.get()));
        self.show(place);
        self.reveal.set(None);
        self.scroll.set(scroll);
        true
    }
    pub fn can(&self, back: bool) -> bool {
        !match back {
            true => self.back.is_empty(),
            false => self.forward.is_empty(),
        }
    }
    pub fn links(&self) -> Vec<String> {
        let all = self.article.iter().flat_map(|a| &a.pieces);
        all.flat_map(|p| p.1.links()).collect()
    }
    fn step(&mut self, d: i32) {
        let n = self.links().len() as i32;
        if n == 0 {
            return self.move_by(d as f32 * LINE);
        }
        let next = match self.link {
            None if d > 0 => 0,
            None => n - 1,
            Some(i) => (i as i32 + d).rem_euclid(n),
        };
        self.link = Some(next as usize);
        self.reveal.set(Some(Reveal::Link));
    }
    pub fn move_by(&self, by: f32) {
        let to = self.scroll.get() + by;
        self.scroll.set(to.clamp(0., self.limit.get().max(0.)));
    }
    /// A key that works on the text alone. True if it was one.
    fn key(&mut self, k: Key) -> bool {
        match k {
            Key::Link(d) => self.step(d),
            Key::Scroll(d) => self.move_by(d as f32 * LINE),
            Key::Leaf(d) => self.move_by(d as f32 * (self.page.get() - LINE).max(LINE)),
            Key::Top => self.scroll.set(0.),
            Key::End => self.scroll.set(self.limit.get().max(0.)),
            Key::Back => return self.turn(true),
            Key::Forward => return self.turn(false),
            Key::Follow => {
                let to = self.link.and_then(|i| self.links().into_iter().nth(i));
                match to {
                    Some(id) => self.go(Place::topic(id)),
                    None => return false,
                }
            }
            _ => return false,
        }
        true
    }
}

/// The panel beside the workspace.
#[derive(Default)]
pub struct Panel {
    pub reader: Reader,
    /// It has the keys.
    pub focus: bool,
    /// It stays, and follows the focus.
    pub pinned: bool,
    /// At the right edge of the window, or at the left.
    pub right: bool,
    /// What it was opened for, or followed last.
    seen: Place,
}
impl Panel {
    /// For the settings of the program, and back.
    pub(super) fn kept(&self) -> displays::Reading {
        displays::Reading {
            topic: self.reader.place.topic.clone(),
            pinned: self.pinned,
            right: self.right,
        }
    }
    pub(super) fn again(r: &displays::Reading) -> Self {
        let place = Place::topic(r.topic.clone());
        Self {
            reader: Reader::at(place.clone()),
            pinned: r.pinned,
            right: r.right,
            seen: place,
            ..Self::default()
        }
    }
    /// Go on to what has the focus, if it is pinned and nobody reads in it.
    fn follow(&mut self, place: &Place) {
        if self.pinned && !self.focus && self.seen != *place && !place.topic.is_empty() {
            self.seen = place.clone();
            self.reader.show(place.clone());
        }
    }
}

/// Everything the help remembers. It belongs to the program, like the
/// shortcuts, and goes from tab to tab with them.
#[derive(Default)]
pub struct Guide {
    pub texts: Texts,
    pub panel: Option<Panel>,
    pub manual: Option<Manual>,
    pub tour: Option<tour::Tour>,
    pub hint: Hint,
    /// The latest input was a key, so the focus counts and not the pointer.
    pub(super) keyed: bool,
    /// The program runs for somebody, so hints appear.
    pub live: bool,
    /// There were no settings yet when it started.
    first: bool,
    /// A control that was asked for. It stands out until the next input.
    pub mark: Option<Action>,
    /// Folder with other languages, and what was found there.
    folder: Option<PathBuf>,
    pub languages: Vec<String>,
    /// Counts every change of the language.
    turn: u64,
    /// Where the edge of the panel was taken, and its width then.
    grab: Option<(f32, u16)>,
}

impl Guide {
    /// The latest input was a key.
    pub(super) fn keys_last(&self) -> bool {
        self.keyed
    }
}
pub const WIDTHS: std::ops::RangeInclusive<u16> = 300..=640;
/// Width of the panel at first.
pub const WIDTH: u16 = 380;

/// Changes with the language and with the keys, which are in the texts.
fn stamp(g: &Guide, map: &keymap::Keymap) -> u64 {
    let mut hash = DefaultHasher::new();
    g.turn.hash(&mut hash);
    for i in 0..commands::registry().list.len() {
        map.keys(i).hash(&mut hash);
    }
    hash.finish()
}

impl Studio {
    // ------------------------------------------------------------ the panel

    /// Explain what has the focus or is under the pointer. Again, it closes.
    pub(super) fn help_here(&mut self) -> Result<()> {
        let place = self.windows_pointed(|a| a.help_place());
        if self.desk.help.manual.is_some() {
            // The manual has the text on show already.
            return Ok(());
        }
        let asked = self.desk.ask.is_some() || self.desk.dialog.is_some();
        ensure!(!asked, "Answer the question first");
        // The panel lies below these lists, so they have to go.
        (self.desk.palette, self.desk.editor) = (None, None);
        self.desk.choices = None;
        self.desk.board = None;
        self.desk.bench = None;
        let known = self.desk.help.panel.as_ref();
        let had = known.is_some_and(|p| p.focus);
        let same = known.is_some_and(|p| p.seen == place);
        if had && (same || self.desk.help.keyed) {
            self.desk.help.panel = None;
            self.status = "Help closed".into();
            return Ok(());
        }
        let right = self.help_side(true);
        let pinned = known.is_some_and(|p| p.pinned);
        let old = self.desk.help.panel.take();
        let mut reader = old.map_or_else(|| Reader::at(place.clone()), |p| p.reader);
        if reader.place != place {
            reader.go(place.clone());
        }
        self.desk.help.panel = Some(Panel {
            reader,
            focus: true,
            pinned,
            right,
            seen: place,
        });
        self.desk.explain = false;
        self.desk.help.hint.rest();
        self.help_refresh();
        self.status = "Tab goes through the links, Enter follows one, Esc closes".into();
        Ok(())
    }
    /// The side with room, away from the control that is asked about.
    fn help_side(&self, right: bool) -> bool {
        match self.prefs.set.help_side {
            Side::Right => return true,
            Side::Left => return false,
            Side::Free => {}
        }
        let whole = self.hits.iter().fold(0f32, |w, h| w.max(h.x + h.w));
        let wide = self.prefs.set.help_width as f32;
        let Some(h) = self.help_spot() else {
            return right;
        };
        // At the right it goes beside the browser.
        let edge = whole - self.browser_side();
        let at_right = h.x < edge && h.x + h.w > edge - wide;
        let at_left = h.x < wide;
        match (at_right, at_left) {
            (true, false) => false,
            (false, true) => true,
            _ => right,
        }
    }
    /// Open the panel on a topic, as links elsewhere do.
    pub(super) fn help_open(&mut self, place: Place) {
        let mut p = Panel {
            reader: Reader::at(place.clone()),
            focus: true,
            right: true,
            seen: place,
            ..Panel::default()
        };
        p.reader.stamp = 0;
        self.desk.help.panel = Some(p);
        self.help_refresh();
    }
    pub(super) fn help_key(&mut self, k: Key) -> Result<()> {
        match k {
            Key::Step(d) => return self.tour_step(d),
            Key::Leave => return self.tour_leave(),
            Key::Show => return self.help_show(),
            _ => {}
        }
        if self.desk.help.manual.is_some() {
            return self.book_key(k);
        }
        let width = self.prefs.set.help_width as i32;
        let g = &mut self.desk.help;
        let Some(p) = &mut g.panel else {
            return Ok(());
        };
        if p.reader.key(k) {
            self.help_refresh();
            return Ok(());
        }
        match k {
            Key::Close => {
                g.panel = None;
                self.status = "Help closed".into();
            }
            Key::Pin => {
                p.pinned = !p.pinned;
                // It goes on beside the work, which takes the keys back.
                p.focus = !p.pinned;
                self.status = match p.pinned {
                    true => "Help follows the focus   •   Its key takes it back to the keyboard",
                    false => "Help stays on this topic",
                }
                .into();
            }
            Key::Side => {
                let right = !p.right;
                p.right = right;
                let side = if right { Side::Right } else { Side::Left };
                self.prefer(|s| s.help_side = side);
                self.status = "The settings page says where help goes".into();
            }
            Key::Wider(d) => {
                let (low, high) = (*WIDTHS.start() as i32, *WIDTHS.end() as i32);
                let next = (width + d * 20).clamp(low, high) as u16;
                self.prefer(|s| s.help_width = next);
            }
            Key::Follow => self.status = "Choose a link with Tab first".into(),
            Key::Back => self.status = "This was the first topic".into(),
            Key::Forward => self.status = "This was the last topic".into(),
            _ => {}
        }
        Ok(())
    }
    pub(super) fn help_press(&mut self, part: Part, x: f32) -> Result<()> {
        let g = &mut self.desk.help;
        match part {
            Part::Edge => g.grab = Some((x, self.prefs.set.help_width)),
            Part::Do(k) => return self.help_key(k),
            Part::Shade => return self.help_key(Key::Close),
            Part::Row(i) => return self.book_press(i as usize),
            Part::Link(i) => {
                let reader = match (&mut g.manual, &mut g.panel) {
                    (Some(m), _) => &mut m.reader,
                    (_, Some(p)) => &mut p.reader,
                    _ => return Ok(()),
                };
                reader.link = Some(i as usize);
                reader.key(Key::Follow);
                self.help_refresh();
            }
            Part::Panel => {
                if let (None, Some(p)) = (&g.manual, &mut g.panel) {
                    p.focus = true;
                }
            }
            Part::Card => {}
        }
        Ok(())
    }
    /// The pointer moved. True while it sizes the panel.
    pub(super) fn help_motion(&mut self, x: f32) -> bool {
        let g = &mut self.desk.help;
        g.keyed = false;
        let (Some((from, width)), Some(p)) = (g.grab, &g.panel) else {
            return false;
        };
        let by = if p.right { from - x } else { x - from };
        let next = (width as f32 + by).round().clamp(0., 9999.) as u16;
        // It is kept once the button is up.
        self.prefs.set.help_width = next.clamp(*WIDTHS.start(), *WIDTHS.end());
        true
    }
    pub(super) fn help_release(&mut self) {
        if self.desk.help.grab.take().is_some() {
            self.store_settings();
        }
    }
    /// The wheel over the help. False where something else is.
    pub fn help_wheel(&mut self, x: f32, y: f32, up: f32) -> bool {
        let over = |h: Hit| matches!(h.action, Action::Help(_));
        if !self.hit(x, y).is_some_and(over) {
            return false;
        }
        let list = matches!(
            self.hit(x, y).map(|h| h.action),
            Some(Action::Help(Part::Row(_)))
        );
        let g = &mut self.desk.help;
        match (&mut g.manual, &g.panel) {
            (Some(m), _) if list || m.keys => m.wheel(up),
            (Some(m), _) => m.reader.move_by(-up * LINE * 1.5),
            (_, Some(p)) => p.reader.move_by(-up * LINE * 1.5),
            _ => {}
        }
        true
    }

    // --------------------------------------------------------------- state

    /// Keys go to the help, before the page below.
    pub(super) fn help_layer(&self) -> Option<commands::Context> {
        if self.entering() {
            // A line of text that is asked for lies on top.
            return None;
        }
        let g = &self.desk.help;
        match (&g.manual, &g.panel) {
            (Some(_), _) => Some(commands::Context::Manual),
            (_, Some(p)) if p.focus => Some(commands::Context::Help),
            _ => None,
        }
    }
    pub(super) fn help_typing(&self) -> bool {
        self.desk.help.manual.is_some()
    }
    /// A key was pressed, on any page.
    pub(super) fn help_keyed(&mut self) {
        let g = &mut self.desk.help;
        (g.keyed, g.mark) = (true, None);
        g.hint.rest();
    }
    /// Follow the focus, and tell when a hint is due.
    pub(super) fn help_tick(&mut self) {
        // One that stays on its topic gets out of the way of the focus, too.
        let keyed = self.desk.help.keyed;
        let apart = |p: &Panel| keyed && !p.pinned && !p.focus;
        if self.desk.help.panel.as_ref().is_some_and(apart) && self.drag.is_none() {
            let side = self.help_side(self.desk.help.panel.as_ref().is_some_and(|p| p.right));
            if let Some(p) = &mut self.desk.help.panel {
                p.right = side;
            }
        }
        if self.desk.help.panel.as_ref().is_some_and(|p| p.pinned) && self.drag.is_none() {
            let place = self.windows_pointed(|a| a.help_place());
            let right = self.desk.help.panel.as_ref().is_some_and(|p| p.right);
            let side = self.help_side(right);
            if let Some(p) = &mut self.desk.help.panel {
                p.follow(&place);
                p.right = side;
            }
        }
        self.help_refresh();
        self.tour_tick();
        self.windows_pointed(Self::hint_tick);
    }
    /// The same for the help of another window, which is in place of this one's
    /// for a moment.
    pub(super) fn help_beside(&mut self, place: Option<&Place>) {
        if let (Some(p), Some(place)) = (&mut self.desk.help.panel, place) {
            p.follow(place);
        }
        self.help_refresh();
    }
    /// Put together what is on show, if its texts or keys have changed.
    fn help_refresh(&mut self) {
        let (g, map) = (&mut self.desk.help, &self.desk.map);
        if g.panel.is_none() && g.manual.is_none() {
            return;
        }
        let stamp = stamp(g, map);
        let readers = [
            g.panel.as_mut().map(|p| &mut p.reader),
            g.manual.as_mut().map(|m| &mut m.reader),
        ];
        for r in readers.into_iter().flatten() {
            if r.article.is_none() || r.stamp != stamp {
                r.article = Some(Rc::new(g.texts.article(&r.place)));
                r.stamp = stamp;
                *r.laid.borrow_mut() = None;
            }
        }
    }
    pub(super) fn help_stamp(&self) -> u64 {
        stamp(&self.desk.help, &self.desk.map)
    }
    pub(super) fn help_moves(&self) -> bool {
        self.hint_due() || self.tour_waits()
    }

    // ----------------------------------------------------------- languages

    /// What the program tells about itself when it starts: the folder of its
    /// settings, and whether it is there for the first time.
    pub(super) fn help_begin(&mut self, folder: Option<&Path>, first: bool) {
        let g = &mut self.desk.help;
        g.live = true;
        g.first = first;
        g.folder = folder.map(|f| f.join("languages"));
        self.help_language();
    }
    /// The window is about to open. The first time the first steps come up, or the
    /// tour where a device was chosen before.
    pub fn help_welcome(&mut self) {
        if self.first_steps_offer(self.desk.help.first) {
            return;
        }
        if self.desk.help.first && !self.prefs.set.toured && !self.overlay() {
            self.desk.help.tour = Some(tour::Tour::offer());
        }
    }
    /// Look for languages, and read the one that is chosen.
    pub(super) fn help_language(&mut self) {
        let g = &mut self.desk.help;
        g.languages = g
            .folder
            .as_deref()
            .map(export::languages)
            .unwrap_or_default();
        let name = &self.prefs.set.language;
        g.texts.own = None;
        g.turn += 1;
        if name.is_empty() {
            return;
        }
        let read = match (&g.folder, g.languages.contains(name)) {
            (Some(f), true) => export::read(&f.join(name)),
            _ => Err(anyhow::anyhow!("it is not in the folder languages")),
        };
        match read {
            Ok(book) => {
                if let Some(first) = book.bad.first() {
                    self.status = format!("{} lines of the help not read: {first}", book.bad.len());
                }
                self.desk.help.texts.own = Some(book);
            }
            Err(e) => self.status = format!("Help in {name} not read, {e:#}"),
        }
    }
    pub(super) fn language_step(&mut self, d: i32) -> Result<()> {
        self.help_language();
        let mut all = vec![String::new()];
        all.extend(self.desk.help.languages.iter().cloned());
        let name = |l: &String| match l.as_str() {
            "" => "English".to_string(),
            name => name.to_string(),
        };
        let next = choices::turn(&all, &self.prefs.set.language, d, name)?;
        self.prefer(|s| s.language = next);
        self.help_language();
        self.status = match self.desk.help.languages.is_empty() {
            true => "Other languages go into the folder languages beside the settings".into(),
            false => format!("Help in {}", self.language_name()),
        };
        self.help_refresh();
        Ok(())
    }
    pub(super) fn language_name(&self) -> &str {
        match self.prefs.set.language.as_str() {
            "" => "English",
            name => name,
        }
    }
}

#[cfg(test)]
#[path = "help/number_tests.rs"]
mod number_tests;
#[cfg(test)]
#[path = "help/figure_tests.rs"]
mod figure_tests;
#[cfg(test)]
#[path = "help/key_tests.rs"]
mod key_tests;
#[cfg(test)]
#[path = "help/text_tests.rs"]
mod text_tests;
#[cfg(test)]
#[path = "help/use_tests.rs"]
pub(super) mod use_tests;
