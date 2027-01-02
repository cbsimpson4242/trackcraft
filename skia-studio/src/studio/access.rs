// SPDX-License-Identifier: GPL-3.0-or-later
//! For screen readers and other programs that show or use this one in another
//! way. `bus.rs` has the thread that talks to them, `model.rs` makes the tree
//! that they are shown, `act.rs` does what they ask for and `news.rs` is what
//! is said by itself. While nobody listens, none of that is made.
use super::*;
use std::{
    cell::RefCell,
    collections::HashMap,
    sync::{mpsc, Arc},
    time::Duration,
};

#[path = "access/answers.rs"]
mod answers;
#[path = "access/act.rs"]
mod act;
#[path = "access/bands.rs"]
mod bands;
#[path = "access/bus.rs"]
pub mod bus;
#[path = "access/cuts.rs"]
mod cuts;
#[path = "access/front.rs"]
mod front;
#[path = "access/grid.rs"]
mod grid;
#[path = "access/hands.rs"]
mod hands;
#[path = "access/model.rs"]
mod model;
#[path = "access/movers.rs"]
mod movers;
#[path = "access/names.rs"]
mod names;
#[path = "access/meters.rs"]
mod meters;
#[path = "access/near.rs"]
mod near;
#[path = "access/news.rs"]
mod news;
#[path = "access/order.rs"]
mod order;
#[path = "access/pictures.rs"]
mod pictures;
#[path = "access/spots.rs"]
mod spots;
#[path = "access/say.rs"]
pub(in crate::studio) mod say;
#[path = "access/serve.rs"]
mod serve;
#[path = "access/speech.rs"]
mod speech;
#[path = "access/steps.rs"]
mod steps;
#[path = "access/things.rs"]
mod things;
#[path = "access/tree.rs"]
pub mod tree;
#[path = "access/wire.rs"]
mod wire;
#[path = "access/wires.rs"]
mod wires;
#[path = "access/words.rs"]
mod words;
#[path = "access/zones.rs"]
mod zones;

use bus::{Bus, Standing, Wake};
use tree::Tree;

/// Of the time that passes, the part that making trees may take while things
/// move by themselves.
const PART: u32 = 8;
const LATEST: Duration = Duration::from_millis(100);
const MUTE: &str = "There is no speech service on this computer";

/// Texts of the help about a topic, or about a row of it.
type Words = HashMap<(String, Option<String>), String>;

/// Goes from project to project, like the settings.
#[derive(Default)]
pub struct Access {
    bus: Option<Bus>,
    /// Wakes the main loop. None in a program without a window.
    wake: Option<Wake>,
    address: Option<String>,
    mode: settings::Reader,
    /// What was shown last.
    tree: Option<Arc<Tree>>,
    made: Option<Instant>,
    took: Duration,
    /// Something changed since, and no tree was made for it yet.
    owed: bool,
    /// What was done, and how it went. Told after the tree that shows it.
    done: Vec<(u64, Result<(), String>)>,
    news: news::News,
    /// The time by which news are told, where a test keeps it.
    #[cfg(test)]
    clock: Option<Instant>,
    /// Steps that could be undone then.
    edits: usize,
    /// Where the speech service is, whether it may be started, and what comes
    /// of the last words.
    voice: Option<std::path::PathBuf>,
    calls: bool,
    spoken: Option<mpsc::Receiver<Result<()>>>,
    /// Made with the language and the keys of this stamp.
    about: RefCell<(u64, Words)>,
    search: RefCell<Vec<things::Search>>,
    shown: model::Shown,
    /// Somebody listens, and what is written in the windows is kept.
    reading: bool,
    near: near::Near,
    wires: RefCell<wires::Wires>,
    /// The rows of the launcher, for the tree that is being made.
    lines: RefCell<Option<Vec<launch::groups::Row>>>,
    /// How often a tree was made.
    #[cfg(test)]
    pub(super) makes: usize,
}

impl Studio {
    /// Begin to look for screen readers, as the settings have it.
    pub fn access_start(&mut self, address: Option<String>, wake: Wake) {
        self.access.address = address;
        self.access.wake = Some(wake);
        (self.access.voice, self.access.calls) = (speech::place(), true);
        self.access_settle(true);
    }
    /// Go by the settings.
    pub(super) fn access_settle(&mut self, anew: bool) {
        let (a, mode) = (&mut self.access, self.prefs.set.reader);
        let Some(wake) = a.wake.clone() else { return };
        if !anew && a.mode == mode {
            return;
        }
        a.mode = mode;
        (a.bus, a.tree) = (None, None);
        a.done.clear();
        a.news.rest();
        if mode != settings::Reader::Off {
            let always = mode == settings::Reader::On;
            a.bus = Bus::start(a.address.clone(), always, wake).ok();
        }
    }
    pub(super) fn access_standing(&self) -> Standing {
        let bus = self.access.bus.as_ref();
        bus.map_or(Standing::Off, Bus::standing)
    }
    /// Whether anything listens, for the settings page.
    pub(super) fn access_line(&self) -> &'static str {
        match self.access_standing() {
            Standing::Off => "Off",
            Standing::Alone => "No bus",
            Standing::Waiting => "No reader",
            Standing::Failed => "No answer",
            Standing::Ready => "Nobody yet",
            Standing::Listening => "Yes",
        }
    }
    /// What works with a screen reader, and why nothing listens.
    pub(super) fn access_help(&mut self) -> Result<()> {
        self.status = match self.access_standing() {
            Standing::Off => "Screen reader support is off",
            Standing::Alone => "There is no message bus here that a screen reader could use",
            Standing::Waiting => "No screen reader has started yet",
            Standing::Failed => "The service that screen readers use does not answer",
            Standing::Ready => "Ready for a screen reader. Nothing listens yet",
            Standing::Listening => "A screen reader or another program listens",
        }
        .into();
        self.help_open(help::Place::topic("guide.screen-reader"));
        Ok(())
    }
    /// Why nothing can be said aloud.
    pub(super) fn access_mute(&self) -> Option<&'static str> {
        self.access.voice.is_none().then_some(MUTE)
    }
    /// Say what has the focus, for those without a screen reader.
    pub(super) fn access_speak(&mut self) -> Result<()> {
        let voice = self.access.voice.clone().context(MUTE)?;
        let (tree, _) = self.access_tree(true);
        let i = tree.focus().context("Nothing has the focus")?;
        let n = &tree.nodes[i];
        let on = match (n.role, n.state.has(tree::State::PRESSED)) {
            (tree::Role::Toggle, true) => "on",
            (tree::Role::Toggle, false) => "off",
            _ => "",
        };
        let what = say::list([n.name.as_str(), on, &n.value]);
        let text = format!("{what}.\n{}", n.about);
        let wake = self.access.wake.clone();
        let wake = move || {
            if let Some(w) = &wake {
                w();
            }
        };
        self.access.spoken = Some(speech::say(voice, self.access.calls, text, wake));
        self.status = format!("Said: {what}");
        Ok(())
    }
    /// Do what was asked for, one thing for each picture, as the next one may
    /// be about what this one brings on the screen. True if there was any.
    pub fn access_tick(&mut self) -> bool {
        let spoken = self.access.spoken.as_ref();
        match spoken.map(mpsc::Receiver::try_recv) {
            None | Some(Err(mpsc::TryRecvError::Empty)) => {}
            Some(how) => {
                self.access.spoken = None;
                if let Ok(Err(e)) = how {
                    self.status = format!("{e:#}");
                    self.access_fail(&format!("{e:#}"));
                    return true;
                }
            }
        }
        let live = self.access.bus.as_ref().is_some_and(Bus::live);
        if std::mem::replace(&mut self.access.reading, live) != live && live {
            // The next picture is made for those who listen as well.
            return true;
        }
        let Some(bus) = &self.access.bus else {
            return false;
        };
        if !self.access.done.is_empty() {
            return true;
        }
        let Some(ask) = bus.asks.try_iter().find(|a| !a.stale()) else {
            return false;
        };
        let done = self.access_do(ask.id, ask.deed);
        let done = done.map_err(|e| format!("{e:#}"));
        if let Err(e) = &done {
            self.status = e.clone();
            self.access_fail(e);
        }
        self.access.done.push((ask.ticket, done));
        true
    }
    /// Something was refused or went wrong.
    pub fn access_fail(&mut self, text: &str) {
        if self.access.bus.as_ref().is_some_and(Bus::live) {
            self.access.news.fail(text);
        }
    }
    /// Whether what is drawn is told to somebody.
    pub(super) fn access_reading(&self) -> bool {
        self.access.reading
    }
    /// Show how things are now, if somebody looks. `active` says that this
    /// program has the keyboard, and `drawn` that there is a new picture.
    pub fn access_show(&mut self, active: bool, drawn: bool) {
        let live = self.access.bus.as_ref().is_some_and(Bus::live);
        if !live {
            if self.access.tree.take().is_some() {
                self.access.news.rest();
            }
            if let Some(bus) = &self.access.bus {
                for (ticket, how) in self.access.done.drain(..) {
                    bus.done(ticket, how);
                }
            }
            return;
        }
        let a = &self.access;
        let new = a.tree.is_none() || !a.done.is_empty();
        if new || drawn || a.owed {
            let since = a.made.map_or(Duration::MAX, |t| t.elapsed());
            let rest = (a.took * PART).min(LATEST);
            if !new && self.animating() && since < rest {
                self.access.owed = true;
            } else {
                self.access_make(active);
            }
        }
        let a = &mut self.access;
        let Some(bus) = &a.bus else { return };
        let now = Instant::now();
        #[cfg(test)]
        let now = a.clock.unwrap_or(now);
        while let Some((text, hard)) = a.news.next(now) {
            bus.say(text, hard);
        }
        for (ticket, how) in a.done.drain(..) {
            bus.done(ticket, how);
        }
    }
    fn access_make(&mut self, active: bool) {
        let begin = Instant::now();
        let tree = Arc::new(self.access_tree(active).0);
        let now = [
            self.transport().to_string(),
            self.access_found(),
            self.access_status(),
        ];
        let (clipped, gaps, works) = (self.clipped(), self.gaps(), self.works());
        let says = self.prefs.set.says;
        let a = &mut self.access;
        a.news.says(says);
        a.news.look(now, &tree, works);
        a.news.cross(clipped, gaps, begin);
        #[cfg(test)]
        {
            a.makes += 1;
        }
        // While the song plays, a curve can turn them as well.
        let turned = a.edits != self.undo.len() || self.play.is_none();
        a.edits = self.undo.len();
        let old = a.tree.as_deref().filter(|_| turned);
        if let Some(text) = old.and_then(|old| news::switched(old, &tree)) {
            a.news.switch(text);
        }
        a.owed = false;
        a.made = Some(begin);
        if a.tree.as_ref() != Some(&tree) {
            if let Some(bus) = &a.bus {
                bus.show(tree.clone());
            }
            a.tree = Some(tree);
        }
        a.took = begin.elapsed();
    }
    /// The status line as it is said. How far a piece of work has come can be
    /// asked for, and is not counted aloud.
    fn access_status(&self) -> String {
        let share = meters::share(&self.status).filter(|_| self.works());
        share.map_or_else(|| say::status(&self.status), |s| s.0)
    }
    /// What the search that is on finds, or what the tour says now.
    fn access_found(&self) -> String {
        let d = &self.desk;
        let found = |text: &str, n: usize, first: Option<String>| match (text, n) {
            ("", _) => String::new(),
            (_, 0) => "Nothing found".into(),
            (_, n) => format!(
                "{}, {}",
                say::count(n, "result"),
                say::line(&first.unwrap_or_default())
            ),
        };
        if let Some((text, n, first)) = self.choices_found() {
            return found(text, n, first);
        }
        if let Some(p) = &d.palette {
            let first = p.rows.first().map(|e| e.name.to_string());
            return found(&p.query, p.rows.len(), first);
        }
        if let Some(e) = d.editor.as_ref().filter(|e| e.typing()) {
            let list = &commands::registry().list;
            let first = e.rows.first().map(|i| list[*i].name.to_string());
            return found(&e.query, e.rows.len(), first);
        }
        if let Some(m) = &d.help.manual {
            use help::book::Entry;
            let hits = m.rows.iter().filter_map(|r| match r {
                Entry::Found(f) => Some(f.title.clone()),
                Entry::Command(i) => Some(commands::registry().list[*i].name.to_string()),
                _ => None,
            });
            let hits: Vec<String> = hits.collect();
            return found(&m.query, hits.len(), hits.first().cloned());
        }
        if self.browsing() {
            let b = &self.browser;
            let first = b.found.as_ref().and_then(|f| f.item(0));
            return found(
                &b.filter.text,
                b.count(),
                first.map(|x| x.about.name.clone()),
            );
        }
        if let Some(p) = &self.patch.popup {
            return found(&p.text, p.rows.len(), p.row(0).map(|r| r.label.clone()));
        }
        d.help
            .tour
            .as_ref()
            .map_or(String::new(), |t| self.tour_words(t))
    }
}

#[cfg(test)]
#[path = "access/holes.rs"]
pub mod holes;
#[cfg(test)]
#[path = "access/reader.rs"]
pub(in crate::studio) mod reader;
#[cfg(test)]
#[path = "access/tests.rs"]
mod tests;
