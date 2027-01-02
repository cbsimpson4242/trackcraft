// SPDX-License-Identifier: GPL-3.0-or-later
//! The browser: one list of everything that can be put into a project, as a
//! panel beside the arrangement or as a window over it. What there is and what
//! a search finds is worked out by threads of `session/library`. Here is what
//! is chosen, and what its keys and buttons do. `workspace/browser.rs` draws it.
//!
//! `take.rs` puts a result to use, `hear.rs` lets it be heard before, `parade.rs`
//! plays all of them in turn with the notes of `phrases.rs`, `keep.rs`
//! saves presets and describes them, and `slots.rs` takes over the numbered
//! slots of earlier versions.
use super::{nest::seat::Opening, *};
use crate::workspace::browser::{panel_rows, popup_rows, value_rows};
use session::{
    library::{
        self as lib,
        book::{Book, Collection},
        query::{Ask, Facet, Filter, Finder, Found, Order, FAVOURITES, RECENT},
        scan::{Library, Places},
        Item, Origin, What,
    },
    preset::{self, About, Kind, Preset},
};
use std::{
    collections::{BTreeSet, HashMap},
    sync::Arc,
    time::Duration,
};
#[path = "browser/files.rs"]
pub(super) mod files;
#[path = "browser/hear.rs"]
pub(super) mod hear;
#[path = "browser/inside.rs"]
pub mod inside;
#[path = "browser/keep.rs"]
pub mod keep;
#[path = "browser/phrases.rs"]
mod phrases;
#[path = "browser/slots.rs"]
pub(super) mod slots;
#[path = "browser/take.rs"]
pub(super) mod take;
#[path = "browser/parade.rs"]
pub mod parade;
#[cfg(test)]
#[path = "browser/tests.rs"]
pub mod tests;
#[cfg(test)]
#[path = "browser/inside_tests.rs"]
mod inside_tests;
pub use keep::Form;
pub use take::{Goal, Target};

/// What the settings file has about the browser.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Wishes {
    /// The user's own folder. None is the usual place.
    pub library: Option<PathBuf>,
    pub folders: Vec<PathBuf>,
    /// Who is named in new presets.
    pub creator: String,
    /// Level of previews in percent.
    pub level: u8,
    /// Hear whatever is selected.
    pub hear: bool,
    /// Samples follow the tempo, and begin on a beat.
    pub fit: bool,
    /// What moves the settings of a device goes on with the one that replaces
    /// it.
    pub keep: bool,
    /// Written by a later version, and kept.
    #[serde(flatten)]
    other: serde_json::Map<String, serde_json::Value>,
}
impl Default for Wishes {
    fn default() -> Self {
        Self {
            library: None,
            folders: vec![],
            creator: String::new(),
            level: 80,
            hear: true,
            fit: true,
            keep: true,
            other: Default::default(),
        }
    }
}
impl Wishes {
    pub fn valid(&self) -> bool {
        self.level <= LOUDEST && self.folders.len() <= MAX_FOLDERS && self.creator.len() <= 400
    }
}
pub const LOUDEST: u8 = 150;
pub const MAX_FOLDERS: usize = 64;

/// Where it is on show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// At the right of the arrangement, beside the work.
    Panel,
    /// Over everything, until something is chosen.
    Popup,
}
/// Parts that the pointer finds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// Outside the window, and where nothing else is in it.
    Backdrop,
    Panel,
    Field,
    /// The heading of a column, and a value by its place in view.
    Column(u8),
    Value(u8, u16),
    /// A result, by its place in view, and the star at its end.
    Row(u16),
    Star(u16),
    /// Look into the project of a row.
    Look(u16),
    /// The scroll bar beside the results.
    Bar,
    Do(Key),
    /// A field of the form, and one of its buttons.
    Input(u8),
    Turn(u8, i32),
}
impl Part {
    /// The action that a button stands for.
    pub(super) fn command(self) -> Option<&'static str> {
        let Self::Do(k) = self else {
            return match self {
                Self::Star(_) => Some("browse.favorite"),
                Self::Look(_) => Some("browse.inside"),
                _ => None,
            };
        };
        Some(match k {
            Key::Move(d) if d < 0 => "browse.up",
            Key::Move(_) => "browse.down",
            Key::Leaf(d) if d < 0 => "browse.page-up",
            Key::Leaf(_) => "browse.page-down",
            Key::Edge(false) => "browse.first",
            Key::Edge(true) => "browse.last",
            Key::Across(d) if d < 0 => "browse.left",
            Key::Across(_) => "browse.right",
            Key::Side(d) if d < 0 => "browse.side-back",
            Key::Side(_) => "browse.side",
            Key::Use(false) => "browse.use",
            Key::Use(true) => "browse.use-new",
            Key::Close => "browse.close",
            Key::Erase => "browse.erase",
            Key::Wipe => "browse.wipe",
            Key::Hear => "browse.hear",
            Key::All => "browse.all",
            Key::Mark => "browse.mark",
            Key::Favorite => "browse.favorite",
            Key::Describe => "browse.describe",
            Key::Order(d) if d < 0 => "browse.sort-back",
            Key::Order(_) => "browse.sort",
            Key::Auto => "browse.auto",
            Key::Fit => "browse.fit",
            Key::Level(d) if d < 0 => "browse.quieter",
            Key::Level(_) => "browse.louder",
            Key::Keep => "browse.keep",
            Key::Swap => "browse.swap",
            Key::Search => "browse.search",
            Key::Collect => "browse.collect",
            Key::Delete => "browse.delete",
            Key::Inside => "browse.inside",
        })
    }
}
/// What its keys and buttons do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Move(i32),
    Leaf(i32),
    Edge(bool),
    /// Between the columns and the results, or through the values of a field.
    Across(i32),
    Side(i32),
    /// Take the result, with true beside what is there.
    Use(bool),
    Close,
    Erase,
    Wipe,
    Hear,
    /// All results in turn.
    All,
    Mark,
    Favorite,
    Describe,
    Order(i32),
    Auto,
    Fit,
    Level(i32),
    Keep,
    /// From the panel to the window and back.
    Swap,
    Search,
    Collect,
    Delete,
    /// Look into a project.
    Inside,
}
/// The place behind the ten columns.
pub const RESULTS: usize = Facet::ALL.len();
const LONGEST: usize = 200;

/// A result under the pointer, on its way to somewhere.
pub struct Carry {
    pub item: Arc<Item>,
    from: (f32, f32),
    pub at: (f32, f32),
    pub begun: bool,
    /// Where it would go, with the place on the screen to show it.
    pub goal: Option<(Target, Hit)>,
}

pub struct Browser {
    pub shown: Option<Place>,
    /// The panel has the keys. The window always does.
    pub keys: bool,
    pub filter: Filter,
    /// The search was typed earlier. The next letter begins a new one.
    pub fresh: bool,
    pub order: Order,
    pub found: Option<Found>,
    /// The chosen result and the first one in view.
    pub at: usize,
    pub top: usize,
    /// The column with the keys, or `RESULTS`, and the place in each column.
    pub focus: usize,
    pub values: [(usize, usize); RESULTS],
    /// Several results that are changed together, by identity.
    pub marked: BTreeSet<String>,
    /// What a result will be put in place of.
    pub goal: Option<Goal>,
    /// The gap in the row of devices that a result will be put into.
    pub seat: Option<Opening>,
    pub form: Option<Form>,
    pub carry: Option<Carry>,
    /// The project that is looked into, in the place of the results.
    pub inside: Option<inside::Inside>,
    /// Asked twice before a file is deleted.
    sure: Option<String>,
    pub(super) book: Arc<Book>,
    /// Where notes are kept. None keeps them in memory, and so does a file
    /// that could not be read.
    notes: Option<PathBuf>,
    unsaved: bool,
    saver: Option<JoinHandle<Result<()>>>,
    /// The usual place of the user's own folder, and the index beside it.
    usual: Option<PathBuf>,
    cache: Option<PathBuf>,
    plugins: bool,
    library: Option<Library>,
    finder: Option<Finder>,
    /// Number of the last question, and of the list it was about.
    asked: u64,
    listed: u64,
    /// The result to stay on when the next answer comes.
    stay: Option<String>,
    /// The result was chosen by somebody who is not here, over the network. No
    /// plug-in starts for it.
    pub(super) far: bool,
    /// The result that was heard or tried last.
    pub(super) heard: Option<String>,
    settled: Option<Instant>,
    pressed: Option<(String, Instant)>,
    pub(super) take: take::Taking,
    pub(super) hear: hear::Hearing,
    pub(super) keep: keep::Keeping,
    pub(super) slots: slots::Slots,
}
fn opened(place: Place) -> &'static str {
    match place {
        Place::Panel => {
            "Browser   •   Type to search, Enter uses a result, Esc gives the keys back"
        }
        Place::Popup => "Type to search, arrows choose, Enter confirms, Esc cancels",
    }
}
impl Default for Browser {
    fn default() -> Self {
        Self {
            shown: None,
            keys: false,
            filter: Default::default(),
            fresh: false,
            order: Default::default(),
            found: None,
            at: 0,
            top: 0,
            focus: RESULTS,
            values: [(0, 0); RESULTS],
            marked: Default::default(),
            goal: None,
            seat: None,
            form: None,
            carry: None,
            inside: None,
            sure: None,
            book: Default::default(),
            notes: None,
            unsaved: false,
            saver: None,
            usual: None,
            cache: None,
            plugins: false,
            library: None,
            finder: None,
            asked: 0,
            listed: 0,
            stay: None,
            heard: None,
            settled: None,
            pressed: None,
            take: Default::default(),
            hear: Default::default(),
            keep: Default::default(),
            slots: Default::default(),
            far: false,
        }
    }
}
impl Browser {
    pub fn item(&self) -> Option<&Arc<Item>> {
        self.found.as_ref()?.item(self.at)
    }
    /// The values of a column with how many results each would leave.
    pub fn column(&self, k: usize) -> &[(String, u32)] {
        let found = self.found.as_ref();
        match (found, Facet::ALL.get(k)) {
            (Some(found), Some(f)) => found.facet(*f),
            _ => &[],
        }
    }
    pub fn count(&self) -> usize {
        self.found.as_ref().map_or(0, Found::len)
    }
    /// The same in words, beside all that there are.
    pub fn total(&self) -> String {
        let from = self.found.as_ref().map(|f| &f.from);
        let text = match (self.count(), from.map_or(0, |f| f.items.len())) {
            (n, all) if n == all => super::arrange::count(n, "result"),
            (n, all) => format!("{n} of {all}"),
        };
        let text = match from.is_some_and(|f| f.limited) {
            true => text + ", more files are not listed",
            false => text,
        };
        match from.map_or(0, |f| f.skipped) {
            0 => text,
            1 => text + ", 1 folder was left out",
            n => format!("{text}, {n} folders were left out"),
        }
    }
    /// Folders are still being read.
    pub fn busy(&self) -> bool {
        let found = self.found.as_ref();
        found.is_none_or(|f| f.from.busy)
    }
    pub(super) fn catalogue(&self) -> Arc<lib::Catalogue> {
        let library = self.library.as_ref();
        library.map(Library::catalogue).unwrap_or_default()
    }
    /// Whatever is marked, or the chosen result.
    fn subjects(&self) -> Vec<Arc<Item>> {
        if self.marked.is_empty() {
            return self.item().cloned().into_iter().collect();
        }
        let all = self.catalogue();
        let mine = all.items.iter().filter(|i| self.marked.contains(&i.id));
        mine.cloned().collect()
    }
    /// Change the user's notes. They are written by a thread.
    pub(super) fn note<T>(&mut self, change: impl FnOnce(&mut Book) -> T) -> T {
        let out = change(Arc::make_mut(&mut self.book));
        self.unsaved = true;
        if let Some(l) = &self.library {
            l.book(self.book.clone());
        }
        out
    }
    fn write_notes(&mut self, wait: bool) -> Result<()> {
        let mut done = Ok(());
        if wait || self.saver.as_ref().is_some_and(|s| s.is_finished()) {
            if let Some(s) = self.saver.take() {
                done = s.join().unwrap_or_else(|_| Ok(()));
            }
        }
        if self.saver.is_none() && std::mem::take(&mut self.unsaved) {
            if let Some(path) = self.notes.clone() {
                let book = self.book.clone();
                let write = move || book.save(&path).context("Library notes were not saved");
                match wait {
                    true => write()?,
                    false => self.saver = Some(std::thread::spawn(write)),
                }
            }
        }
        done
    }
    /// A project is being read, to show what is in it.
    #[cfg(test)]
    pub(super) fn inside_reads(&self) -> bool {
        self.inside.as_ref().is_some_and(inside::Inside::active)
    }
    /// The panel or the window is waiting for something that is on its way.
    pub(super) fn active(&self) -> bool {
        let asked = self.found.as_ref().map_or(0, |f| f.number) != self.asked;
        let shown = self.shown.is_some() && (asked || self.settled.is_some());
        shown
            || self.slots.active()
            || self.take.active()
            || self.hear.active()
            || self.keep.active()
            || self.inside.as_ref().is_some_and(inside::Inside::active)
    }
}
impl Drop for Browser {
    fn drop(&mut self) {
        let _ = self.write_notes(true);
    }
}

/// Text at the end of a field, without what cannot be typed.
fn append(to: &mut String, text: &str, limit: usize) {
    let room = limit.saturating_sub(to.chars().count());
    to.extend(text.chars().filter(|c| !c.is_control()).take(room));
}
fn follow(top: &mut usize, at: usize, shown: usize, count: usize) {
    *top = (*top)
        .clamp((at + 1).saturating_sub(shown), at)
        .min(count.saturating_sub(shown));
}
fn moved(at: usize, d: i32, count: usize) -> usize {
    (at as i64 + d as i64).clamp(0, count.saturating_sub(1) as i64) as usize
}

impl Studio {
    /// Tell the browser where the user's things are: its notes, the usual
    /// library, its index, and what earlier versions saved. Only the program itself
    /// calls this, so tests never touch a real folder.
    pub fn open_browser(
        &mut self,
        config: Option<PathBuf>,
        data: Option<PathBuf>,
        cache: Option<PathBuf>,
        old: Option<PathBuf>,
    ) {
        self.browser.usual = data.map(|d| d.join("trackcraft").join("library"));
        self.browser.cache = cache.map(|d| d.join("trackcraft").join("library-index.json"));
        self.browser.plugins = true;
        let listed = config.as_ref().map(|d| d.join("library.json"));
        if let Some(path) = config.map(|d| d.join("library-notes.json")) {
            match Book::load(&path) {
                Ok(book) => {
                    self.browser.book = Arc::new(book);
                    self.browser.notes = Some(path);
                }
                // Nothing is written over it, and it goes on in memory.
                Err(e) => self.status = format!("{e:#}"),
            }
        }
        self.browser_start();
        // Without notes nobody would know what was taken over already.
        if self.browser.notes.is_some() {
            self.slots_import(old, listed);
        }
    }
    /// The user's own folder, where presets are saved.
    pub(super) fn library_folder(&self) -> Option<PathBuf> {
        let chosen = self.prefs.set.browser.library.clone();
        chosen.or_else(|| self.browser.usual.clone())
    }
    fn browser_places(&self) -> Places {
        Places {
            own: self.library_folder(),
            more: self.prefs.set.browser.folders.clone(),
            cache: self.browser.cache.clone(),
            plugins: self.browser.plugins,
        }
    }
    /// The threads that know what there is. They start with the first use.
    pub(super) fn browser_start(&mut self) {
        if self.browser.library.is_none() {
            let places = self.browser_places();
            let library = Library::open(places, self.browser.book.clone());
            self.browser.library = Some(library);
            self.patch.library = self.library_folder();
            self.defaults_read();
        }
        if self.browser.finder.is_none() {
            self.browser.finder = Some(Finder::default());
        }
    }
    /// The folders in the settings are others now.
    pub(super) fn browser_moved(&mut self) {
        let places = self.browser_places();
        if let Some(l) = &self.browser.library {
            l.places(places);
        }
        self.patch.library = self.library_folder();
        self.defaults_read();
    }
    /// These files were written just now.
    pub(super) fn library_look(&mut self, files: Vec<PathBuf>) {
        if let Some(l) = &self.browser.library {
            l.look(files);
        }
    }

    // ------------------------------------------------------------- settings

    pub(super) fn folder_text(folder: Option<&PathBuf>) -> String {
        folder.map_or("None".into(), |p| lib::stem(p))
    }
    /// The controls on the settings page.
    pub(super) fn library_wish(&mut self, name: &str, d: i32) -> Result<()> {
        use entry::What as Ask;
        let set = self.prefs.set.browser.clone();
        let path = |p: Option<PathBuf>| p.map_or(String::new(), |p| p.display().to_string());
        let (note, there) = (
            "A whole path. Enter takes it, Esc cancels",
            "It is made if it is missing",
        );
        match name {
            "Library folder" if d < 0 => return self.library_choose(""),
            "Library folder" => {
                let now = path(self.library_folder());
                self.enter(Ask::LibraryFolder, "Folder for your presets", now, there);
            }
            "Other folders" => {
                ensure!(
                    set.folders.len() < MAX_FOLDERS,
                    "There are too many folders"
                );
                self.enter(
                    Ask::MoreFolder,
                    "Folder for the browser",
                    String::new(),
                    note,
                );
            }
            "Remove folder" => {
                let last = set.folders.last().context("No folder was added")?;
                self.prefer(|s| {
                    s.browser.folders.pop();
                });
                self.browser_moved();
                self.status = format!("{} is no part of the browser now", lib::stem(last));
            }
            "Creator" => {
                let note = "It is written into presets that you save. Nothing leaves it out";
                self.enter(Ask::Creator, "Creator of new presets", set.creator, note);
            }
            "Preview level" => return self.wish(Key::Level(d)),
            "Hear at once" => return self.wish(Key::Auto),
            "Samples in tempo" => return self.wish(Key::Fit),
            "Keep mappings" => return self.wish(Key::Keep),
            _ => anyhow::bail!("Control changed"),
        }
        Ok(())
    }
    /// What was typed for a folder, as a whole path.
    pub(super) fn folder_of(text: &str) -> Result<PathBuf> {
        let text = text.trim();
        let path = match text.strip_prefix("~/") {
            Some(rest) => {
                let home = std::env::var_os("HOME").context("Missing home directory")?;
                PathBuf::from(home).join(rest)
            }
            None => PathBuf::from(text),
        };
        ensure!(
            path.is_absolute(),
            "Type a whole path, from the first slash on"
        );
        Ok(path)
    }
    pub(super) fn library_choose(&mut self, text: &str) -> Result<()> {
        let folder = match text.trim() {
            "" => None,
            text => Some(Self::folder_of(text)?),
        };
        let folder = folder.filter(|f| Some(f) != self.browser.usual.as_ref());
        if let Some(f) = &folder {
            std::fs::create_dir_all(f)
                .with_context(|| format!("{} cannot be used", f.display()))?;
        }
        self.prefer(|s| s.browser.library = folder);
        self.browser_moved();
        self.status = match self.library_folder() {
            Some(f) => format!("Presets are kept in {}", f.display()),
            None => "Presets have no folder now".into(),
        };
        Ok(())
    }
    pub(super) fn folder_add(&mut self, text: &str) -> Result<()> {
        let folder = Self::folder_of(text)?;
        ensure!(
            folder.is_dir(),
            "There is no folder at {}",
            folder.display()
        );
        let set = &self.prefs.set.browser;
        ensure!(
            !set.folders.contains(&folder),
            "This folder is there already"
        );
        self.status = format!("{} added to the browser", folder.display());
        self.prefer(|s| s.browser.folders.push(folder));
        self.browser_moved();
        Ok(())
    }
    pub(super) fn creator_set(&mut self, text: &str) -> Result<()> {
        self.prefer(|s| s.browser.creator = text.trim().into());
        self.status = match text.trim() {
            "" => "New presets name nobody".into(),
            name => format!("New presets are by {name}"),
        };
        Ok(())
    }

    // ------------------------------------------------------- open and close

    /// The panel or the window has the keys and takes the text.
    pub fn browsing(&self) -> bool {
        let b = &self.browser;
        b.form.is_some() || b.shown == Some(Place::Popup) || b.shown.is_some() && b.keys
    }
    /// The next key is for the browser, and not for something that lies on it.
    pub fn browser_keyed(&self) -> bool {
        let free = self.help_layer().is_none() && !self.entering();
        self.browsing() && free && !self.overlay()
    }
    /// What its keys are on.
    pub(super) fn browser_spot(&self) -> Part {
        let b = &self.browser;
        if let Some(form) = &b.form {
            return Part::Input(form.at as u8);
        }
        if let Some(i) = &b.inside {
            return Part::Row(i.at.saturating_sub(i.top) as u16);
        }
        if b.focus < RESULTS {
            let (at, top) = b.values[b.focus];
            return match b.column(b.focus).is_empty() {
                true => Part::Column(b.focus as u8),
                false => Part::Value(b.focus as u8, at.saturating_sub(top) as u16),
            };
        }
        match b.item() {
            Some(_) => Part::Row(b.at.saturating_sub(b.top) as u16),
            None => Part::Field,
        }
    }
    /// The help beside it gives the keys back.
    pub(super) fn browser_takes_keys(&mut self) {
        if let Some(p) = &mut self.desk.help.panel {
            p.focus = false;
        }
    }
    /// Close whatever of the browser covers the window, for something behind it.
    pub(super) fn browser_make_way(&mut self) -> Result<()> {
        self.browser.form = None;
        match self.browser.shown {
            Some(Place::Popup) => self.browser_close(),
            _ => Ok(()),
        }
    }
    /// Nothing behind it can be used meanwhile.
    pub fn browser_over(&self) -> bool {
        self.browser.form.is_some() || self.browser.shown == Some(Place::Popup)
    }
    /// Width that the panel takes at the right.
    pub fn browser_width(&self) -> f32 {
        match self.browser.shown {
            Some(Place::Panel) if self.windows.works() => crate::workspace::browser::PANEL,
            _ => 0.,
        }
    }
    /// The panel: show it, give it the keys, or close it.
    pub fn browser_panel(&mut self) -> Result<()> {
        // While the help has the keys, they come back first.
        if self.browser.shown == Some(Place::Panel) && self.browser_keyed() {
            return self.browser_close();
        }
        self.browser_show(Place::Panel, None)
    }
    /// The window, for something new.
    pub fn browser_popup(&mut self) -> Result<()> {
        self.browser_show(Place::Popup, None)
    }
    pub(super) fn browser_show(&mut self, place: Place, goal: Option<Goal>) -> Result<()> {
        self.release()?;
        if place == Place::Popup {
            // Nobody could stop them from here.
            ensure!(!self.live.running, commands::LIVE);
            ensure!(!self.capturing(), commands::TAKING);
        }
        self.trial_end();
        self.desk.palette = None;
        self.desk.editor = None;
        let place = self.browser_seat(place);
        self.browser_takes_keys();
        self.browser_start();
        let b = &mut self.browser;
        b.shown = Some(place);
        b.keys = true;
        b.focus = RESULTS;
        b.sure = None;
        b.carry = None;
        if place == Place::Popup || b.goal.is_some() || b.seat.is_some() {
            // What was looked for last is no help with something else.
            b.filter = Default::default();
            b.marked.clear();
            (b.at, b.top) = (0, 0);
            b.stay = None;
        }
        if let Some(g) = &goal {
            g.narrow(&mut b.filter);
        }
        if goal.is_some() {
            b.inside = None;
        }
        (b.goal, b.seat) = (goal, None);
        b.fresh = !b.filter.text.is_empty();
        self.browser_ask();
        self.status = opened(place).into();
        Ok(())
    }
    /// The window over everything, for a gap in the row of devices.
    pub(super) fn browser_show_for(&mut self, open: Opening) -> Result<()> {
        self.browser_show(Place::Popup, None)?;
        open.narrow(&mut self.browser.filter);
        self.browser.inside = None;
        self.browser.seat = Some(open);
        self.browser_ask();
        Ok(())
    }
    pub(super) fn browser_close(&mut self) -> Result<()> {
        self.trial_end();
        self.hear_stop();
        let b = &mut self.browser;
        if b.goal.is_some() || b.seat.is_some() {
            // What fits one place would hide everything else the next time.
            b.filter = Default::default();
            b.marked.clear();
            (b.at, b.top, b.stay) = (0, 0, None);
        }
        (b.shown, b.keys, b.goal, b.carry) = (None, false, None, None);
        b.seat = None;
        b.inside = None;
        self.status = "Browser closed".into();
        Ok(())
    }
    /// Another project comes on show, or the program ends.
    pub(super) fn browser_leave(&mut self) {
        self.trial_end();
        self.hear_stop();
        self.browser.take.forget();
        self.browser.form = None;
        self.browser.carry = None;
        self.inside_forget();
        if self.browser.shown == Some(Place::Popup) {
            self.browser.shown = None;
        }
        (self.browser.goal, self.browser.seat) = (None, None);
    }

    // -------------------------------------------------------------- queries

    pub(super) fn browser_ask(&mut self) {
        let b = &mut self.browser;
        let (Some(l), Some(f)) = (&b.library, &b.finder) else {
            return;
        };
        b.asked += 1;
        b.listed = l.number();
        f.ask(Ask {
            number: b.asked,
            from: l.catalogue(),
            filter: b.filter.clone(),
            order: b.order,
            book: Arc::new(b.book.collections.clone()),
        });
    }
    /// The question is another one, so the first result is the one to see.
    fn browser_asks_anew(&mut self) {
        self.browser.stay = None;
        (self.browser.at, self.browser.top) = (0, 0);
        self.browser_ask();
    }
    /// The same question about a list that has changed.
    fn browser_again(&mut self) {
        let id = self.browser.item().map(|i| i.id.clone());
        self.browser.stay = self.browser.stay.take().or(id);
        self.browser_ask();
    }
    fn browser_shown_rows(&self) -> usize {
        let h = self.over_height();
        match self.browser.shown {
            Some(Place::Popup) => popup_rows(h),
            _ => panel_rows(self.panel_height()),
        }
    }
    /// Height of the panel at the right.
    pub fn panel_height(&self) -> f32 {
        use crate::workspace::{FOOT, TOP};
        let h = self.desk.height - self.piano_room();
        let below = match self.layout.mixing() {
            true => 0.,
            false => self.panel.effective,
        };
        (h - FOOT - TOP - below).max(0.)
    }
    pub(super) fn browser_tick(&mut self) -> Result<()> {
        if let Some(l) = &self.browser.library {
            l.quiet(self.play.is_some() || self.busy());
            let shown = self.browser.shown.is_some() || self.windows.browses();
            if shown && self.browser.listed != l.number() {
                self.browser_again();
            }
        }
        let answer = self.browser.finder.as_ref().and_then(Finder::answer);
        if let Some(found) = answer {
            let shown = self.browser_shown_rows();
            let b = &mut self.browser;
            if found.number == b.asked {
                let stay = b.stay.take().and_then(|id| found.find(&id));
                b.at = stay.unwrap_or(b.at).min(found.len().saturating_sub(1));
                follow(&mut b.top, b.at, shown, found.len());
                b.found = Some(found);
                for k in 0..RESULTS {
                    let n = b.column(k).len();
                    b.values[k].0 = b.values[k].0.min(n.saturating_sub(1));
                    b.values[k].1 = b.values[k].1.min(b.values[k].0);
                }
            }
        }
        // A result is heard once the keys rest on it.
        let rest = Duration::from_millis(120);
        if self.browser.settled.is_some_and(|t| t.elapsed() > rest) {
            self.browser.settled = None;
            self.browser_chosen()?;
        }
        let kept = self.browser.write_notes(false);
        self.offers_note();
        self.keep_tick()?;
        self.hear_tick();
        self.parade_tick()?;
        self.listen_tick();
        self.tools_return();
        self.slots_tick();
        self.inside_tick()?;
        self.take_ready()?;
        kept
    }
    /// The chosen result is another one.
    pub(super) fn browser_step(&mut self) {
        self.browser.sure = None;
        let shown = self.browser_shown_rows();
        let b = &mut self.browser;
        let count = b.count();
        follow(&mut b.top, b.at, shown, count);
        let id = b.item().map(|i| i.id.clone());
        b.settled = (id.is_some() && id != b.heard).then(Instant::now);
    }
    /// Try it on the device that the window was opened for, and hear it.
    fn browser_chosen(&mut self) -> Result<()> {
        let Some(item) = self.browser.item().cloned() else {
            return Ok(());
        };
        let tries = self.browser_tries();
        if !tries && !self.prefs.set.browser.hear {
            return Ok(());
        }
        ensure!(!self.browser.far || take::harmless(&item), take::HERE);
        if item.what == What::Project {
            // It may be long, so it is read when somebody asks for it.
            self.hear_stop();
            self.browser.heard = Some(item.id.clone());
            self.status = format!("{}   •   A key or its button plays the beginning", item.about.name);
            return Ok(());
        }
        match tries {
            true => {
                self.browser.heard = Some(item.id.clone());
                self.trial_begin(item)
            }
            false => self.hear_item(item),
        }
    }
    /// Whether what is chosen sits in place of a device for a try.
    fn browser_tries(&self) -> bool {
        self.browser.shown == Some(Place::Popup) && self.browser.goal.is_some()
    }

    // ---------------------------------------------- from scripts and clients

    /// Have it on show for a controller, which leaves the keys to whoever
    /// types. `far` is for somebody who is not here.
    pub(super) fn browser_reach(&mut self, far: bool) -> Result<()> {
        ensure!(
            self.browser.form.is_none(),
            "Finish what is being typed in the browser first"
        );
        ensure!(
            self.browser.inside.is_none(),
            "The browser shows what is in a project. Go back to the results first"
        );
        if self.browser.shown.is_none() {
            self.browser_show(Place::Panel, None)?;
            self.browser.keys = false;
        }
        self.browser.far = far;
        Ok(())
    }
    /// Search for a text in place of what was searched for.
    pub(super) fn browser_look_for(&mut self, text: &str) {
        let new: String = text.chars().filter(|c| !c.is_control()).collect();
        let new: String = new.trim().chars().take(LONGEST).collect();
        self.browser.fresh = false;
        self.browser.focus = RESULTS;
        if new != self.browser.filter.text {
            self.browser.filter.text = new;
            self.browser_asks_anew();
        }
    }
    /// Choose a result by its place in the list.
    pub(super) fn browser_choose(&mut self, at: usize) {
        self.browser.focus = RESULTS;
        let last = self.browser.count().saturating_sub(1);
        if at.min(last) != self.browser.at {
            self.browser.at = at.min(last);
            self.browser_step();
        }
    }
    /// Hear the chosen result, or have it in place of the device that the window
    /// was opened for.
    pub(super) fn browser_try(&mut self) -> Result<()> {
        let item = self.browser.item().cloned();
        let item = item.context("Choose a result first")?;
        ensure!(!self.browser.far || take::harmless(&item), take::HERE);
        self.browser.settled = None;
        self.browser.heard = Some(item.id.clone());
        match self.browser_tries() {
            true => self.trial_begin(item),
            false => self.hear_item(item),
        }
    }
    /// Use it. The panel stays.
    pub(super) fn browser_commit(&mut self) -> Result<()> {
        let item = self.browser.item();
        let safe = item.is_none_or(|i| take::harmless(i));
        ensure!(!self.browser.far || safe, take::HERE);
        self.browser_use(false)
    }
    /// Put back what was there, or stop what is heard.
    pub(super) fn browser_cancel(&mut self) -> Result<()> {
        match self.browser.shown {
            Some(Place::Popup) => self.browser_key(Key::Close),
            _ => {
                self.hear_stop();
                Ok(())
            }
        }
    }

    // ----------------------------------------------------------------- keys

    pub fn browser_type(&mut self, text: &str) -> Result<()> {
        if self.browser.form.is_some() {
            self.form_type(text);
            return Ok(());
        }
        self.browser.far = false;
        if self.browser.inside.is_some() {
            self.inside_type(text);
            return Ok(());
        }
        let before = self.browser.filter.text.clone();
        if std::mem::take(&mut self.browser.fresh) {
            self.browser.filter.text.clear();
        }
        append(&mut self.browser.filter.text, text, LONGEST);
        if before != self.browser.filter.text {
            self.browser.focus = RESULTS;
            self.browser_asks_anew();
        }
        Ok(())
    }
    /// The browser has to be open for its keys.
    pub fn browser_key(&mut self, k: Key) -> Result<()> {
        if self.browser.form.is_some() {
            return self.form_key(k);
        }
        ensure!(self.browser.shown.is_some(), "Open the browser first");
        self.browser.far = false;
        if self.browser.inside.is_some() && self.inside_key(k)? {
            return Ok(());
        }
        let fresh = std::mem::take(&mut self.browser.fresh);
        let page = self.browser_shown_rows().max(2) as i32 - 1;
        let columns = self.browser.focus < RESULTS;
        let count = match columns {
            true => self.browser.column(self.browser.focus).len(),
            false => self.browser.count(),
        };
        let to = |at: usize| match k {
            Key::Move(d) => moved(at, d, count),
            Key::Leaf(d) => moved(at, d * page, count),
            Key::Edge(true) => count.saturating_sub(1),
            _ => 0,
        };
        match k {
            Key::Move(_) | Key::Leaf(_) | Key::Edge(_) if columns => {
                let shown = match self.browser.shown {
                    Some(Place::Popup) => value_rows(),
                    _ => self.browser_shown_rows(),
                };
                let v = &mut self.browser.values[self.browser.focus];
                v.0 = to(v.0);
                follow(&mut v.1, v.0, shown, count);
            }
            Key::Move(_) | Key::Leaf(_) | Key::Edge(_) => {
                self.browser.at = to(self.browser.at);
                self.browser_step();
            }
            Key::Across(d) => {
                self.browser.focus = moved(self.browser.focus, d, RESULTS + 1);
            }
            Key::Side(_) => {
                self.browser.focus = match columns {
                    true => RESULTS,
                    // Back to the first column that is in use.
                    false => (0..RESULTS)
                        .find(|k| !self.browser.filter.chosen(Facet::ALL[*k]).is_empty())
                        .unwrap_or(1),
                };
            }
            Key::Use(_) if columns => {
                let at = self.browser.values[self.browser.focus].0;
                return self.browser_value(self.browser.focus, at);
            }
            Key::Use(beside) => return self.browser_use(beside),
            Key::Close if self.browser.shown == Some(Place::Popup) => {
                let tried = self.trial_on();
                self.browser_close()?;
                self.status = match tried {
                    true => "Cancelled   •   The device is as it was".into(),
                    false => "Cancelled".into(),
                };
            }
            Key::Close => {
                self.browser.keys = false;
                self.hear_stop();
                self.status = "Keys go to the project   •   The browser stays open".into();
            }
            Key::Erase => {
                if fresh {
                    self.browser.filter.text.clear();
                    self.browser_asks_anew();
                } else if self.browser.filter.text.pop().is_some() {
                    self.browser_asks_anew();
                }
            }
            Key::Wipe => {
                self.browser.filter = Filter::default();
                if let Some(g) = &self.browser.goal {
                    g.narrow(&mut self.browser.filter);
                }
                if let Some(o) = &self.browser.seat {
                    o.narrow(&mut self.browser.filter);
                }
                self.browser_asks_anew();
                self.status = "The search and all filters are cleared".into();
            }
            Key::Hear => return self.hear_toggle(),
            Key::All => return self.parade_toggle(),
            Key::Mark => {
                let item = self.browser.item().context("Choose a result first")?;
                let id = item.id.clone();
                if !self.browser.marked.remove(&id) {
                    self.browser.marked.insert(id);
                }
                let n = self.browser.marked.len();
                self.browser.at = moved(self.browser.at, 1, self.browser.count());
                self.browser_step();
                self.browser.settled = None;
                self.status =
                    format!("{n} marked   •   Descriptions and collections change together");
            }
            Key::Favorite => return self.browser_favorite(),
            Key::Describe if columns && self.browser.focus == 0 => return self.collection_rename(),
            Key::Describe => return self.describe_open(),
            Key::Order(d) => {
                let all = Order::ALL;
                let at = all.iter().position(|o| *o == self.browser.order);
                let at = at.unwrap_or(0) as i32 + d;
                self.browser.order = all[at.rem_euclid(all.len() as i32) as usize];
                self.browser_asks_anew();
                self.status = format!("Sorted by {}", self.browser.order.name().to_lowercase());
            }
            Key::Auto | Key::Fit | Key::Level(_) | Key::Keep => return self.wish(k),
            Key::Swap => {
                let place = match self.browser.shown {
                    Some(Place::Popup) => Place::Panel,
                    _ => Place::Popup,
                };
                if place == Place::Popup {
                    ensure!(!self.live.running, commands::LIVE);
                    ensure!(!self.capturing(), commands::TAKING);
                }
                self.trial_end();
                let place = self.browser_seat(place);
                (self.browser.goal, self.browser.seat) = (None, None);
                (self.browser.shown, self.browser.keys) = (Some(place), true);
                self.status = opened(place).into();
                self.browser_step();
                self.browser.settled = None;
            }
            Key::Search => return self.search_save(),
            Key::Collect => return self.collect_open(),
            Key::Delete if columns && self.browser.focus == 0 => return self.collection_delete(),
            Key::Delete => return self.browser_delete(),
            Key::Inside => return self.browser_inside(),
        }
        Ok(())
    }
    /// The switches, which are settings of the program.
    fn wish(&mut self, k: Key) -> Result<()> {
        match k {
            Key::Auto => {
                self.prefer(|s| s.browser.hear = !s.browser.hear);
                let on = self.prefs.set.browser.hear;
                if !on {
                    self.hear_stop();
                }
                self.status = match on {
                    true => "Results are heard as they are chosen",
                    false => "Results stay silent. Ctrl+Space plays one",
                }
                .into();
            }
            Key::Fit => {
                self.prefer(|s| s.browser.fit = !s.browser.fit);
                self.status = match self.prefs.set.browser.fit {
                    true => "Samples follow the tempo and begin on a beat",
                    false => "Samples are heard and used as they are",
                }
                .into();
            }
            Key::Level(d) => {
                self.prefer(|s| {
                    let next = s.browser.level as i32 + d * 5;
                    s.browser.level = next.clamp(0, LOUDEST as i32) as u8;
                });
                self.hear_level();
                self.status = format!("Preview level {}%", self.prefs.set.browser.level);
            }
            Key::Keep => {
                self.prefer(|s| s.browser.keep = !s.browser.keep);
                self.status = match self.prefs.set.browser.keep {
                    true => {
                        "Curves, mappings and modulation stay where a setting has the same name"
                    }
                    false => "Curves, mappings and modulation go with the replaced device",
                }
                .into();
                self.trial_again()?;
            }
            _ => {}
        }
        Ok(())
    }
    /// Choose a value of a column, or let go of it.
    pub(super) fn browser_value(&mut self, k: usize, at: usize) -> Result<()> {
        let name = self.browser.column(k).get(at).map(|v| v.0.clone());
        let name = name.context("Nothing to choose here")?;
        self.browser.filter.toggle(Facet::ALL[k], &name);
        self.browser_asks_anew();
        self.status = match self.browser.filter.count() {
            0 => "No filters".into(),
            n => arrange::count(n, "filter"),
        };
        Ok(())
    }
    fn browser_favorite(&mut self) -> Result<()> {
        let all = self.browser.subjects();
        ensure!(!all.is_empty(), "Choose a result first");
        let on = !all.iter().all(|i| i.favourite);
        self.browser.note(|book| {
            for i in &all {
                book.mark(&i.id).favourite = on;
                book.tidy(&i.id);
            }
        });
        let name = match &all[..] {
            [one] => one.about.name.clone(),
            all => arrange::count(all.len(), "result"),
        };
        self.status = match on {
            true => format!("{name} added to favorites"),
            false => format!("{name} removed from favorites"),
        };
        Ok(())
    }
    /// Delete a preset of the user. The first time only says so.
    fn browser_delete(&mut self) -> Result<()> {
        let item = self
            .browser
            .item()
            .context("Choose a result first")?
            .clone();
        let own = self.library_folder();
        let path = item.path().filter(|_| item.describes_itself());
        let path = path.filter(|p| own.is_some_and(|o| p.starts_with(o)));
        let path = path.context("Only presets in your own library can be deleted here")?;
        if self.browser.sure.take().as_ref() != Some(&item.id) {
            self.browser.sure = Some(item.id.clone());
            self.status = format!(
                "Delete {} for good? The same again does it",
                item.about.name
            );
            return Ok(());
        }
        std::fs::remove_file(path)
            .with_context(|| format!("{} is still there", item.about.name))?;
        self.browser.note(|book| {
            book.marks.remove(&item.id);
            book.collections.iter_mut().for_each(|c| {
                c.items.remove(&item.id);
            });
            book.slots.retain(|_, id| *id != item.id);
        });
        self.library_look(vec![path.to_owned()]);
        self.defaults_read();
        self.status = format!("{} deleted", item.about.name);
        Ok(())
    }

    // -------------------------------------------------------------- pointer

    pub(super) fn browser_press(&mut self, part: Part, hit: Hit, x: f32, y: f32) -> Result<()> {
        self.browser_takes_keys();
        self.browser.far = false;
        if self.browser.form.is_some() {
            return self.form_press(part);
        }
        if self.browser.shown == Some(Place::Panel) {
            self.browser.keys = true;
        }
        self.browser.fresh = false;
        if self.browser.inside.is_some() {
            return self.inside_press(part, hit, x, y);
        }
        let twice = Duration::from_millis(400);
        match part {
            Part::Backdrop => return self.browser_key(Key::Close),
            Part::Panel | Part::Field | Part::Input(_) | Part::Turn(..) => {}
            Part::Column(k) => {
                let k = k as usize;
                let same = self.browser.focus == k;
                self.browser.focus = k;
                if same && !self.browser.filter.chosen(Facet::ALL[k]).is_empty() {
                    self.browser.filter.clear(Facet::ALL[k]);
                    self.browser_asks_anew();
                }
            }
            Part::Value(k, n) => {
                let k = k as usize;
                self.browser.focus = k;
                let at = self.browser.values[k].1 + n as usize;
                self.browser.values[k].0 = at;
                return self.browser_value(k, at);
            }
            Part::Look(n) => {
                self.browser.at = self.browser.top + n as usize;
                self.browser.focus = RESULTS;
                return self.browser_inside();
            }
            Part::Star(n) => {
                self.browser.at = self.browser.top + n as usize;
                let marked = std::mem::take(&mut self.browser.marked);
                let done = self.browser_favorite();
                self.browser.marked = marked;
                return done;
            }
            Part::Row(n) => {
                self.browser.focus = RESULTS;
                let at = self.browser.top + n as usize;
                let Some(item) = self.browser.found.as_ref().and_then(|f| f.item(at)) else {
                    return Ok(());
                };
                let item = item.clone();
                let mods = self.midi.roll.mods;
                self.browser.at = at;
                if mods.ctrl {
                    let id = item.id.clone();
                    if !self.browser.marked.remove(&id) {
                        self.browser.marked.insert(id);
                    }
                    return Ok(());
                }
                let last = self
                    .browser
                    .pressed
                    .replace((item.id.clone(), Instant::now()));
                if last.is_some_and(|(id, t)| id == item.id && t.elapsed() < twice) {
                    self.browser.pressed = None;
                    return self.browser_use(mods.shift);
                }
                // The same again is heard again.
                self.browser.heard = self.browser.heard.take().filter(|id| *id != item.id);
                self.browser_step();
                self.browser.carry = Some(Carry {
                    item,
                    from: (x, y),
                    at: (x, y),
                    begun: false,
                    goal: None,
                });
            }
            Part::Bar => {
                let (shown, count) = (self.browser_shown_rows(), self.browser.count());
                let part = ((y - hit.y) / hit.h.max(1.)).clamp(0., 1.);
                let last = count.saturating_sub(shown);
                self.browser.top = (part * last as f32).round() as usize;
                let b = &mut self.browser;
                b.at =
                    b.at.clamp(b.top, (b.top + shown).saturating_sub(1).max(b.top));
            }
            Part::Do(k) => return self.browser_key(k),
        }
        Ok(())
    }
    /// True while a result is carried.
    pub(super) fn browser_motion(&mut self, x: f32, y: f32) -> bool {
        let Some(c) = &mut self.browser.carry else {
            return self.inside_motion(x, y);
        };
        c.at = (x, y);
        c.begun |= (x - c.from.0).abs().max((y - c.from.1).abs()) > 6.;
        if c.begun {
            // A press right after a drag is not a double click.
            self.browser.pressed = None;
            // A wavetable or a sound goes to what reads one below the pointer.
            let item = self.browser.carry.as_ref().map(|c| c.item.clone());
            let sound = item.is_some_and(|i| {
                i.what == What::Sample || i.sort() == Some(session::preset::Kind::Table)
            });
            let wave = sound.then(|| self.waves_under(x, y)).flatten();
            let goal = match wave {
                Some((goal, hit)) => Some((Target::Wave(goal), hit)),
                None => self.drop_target(x, y),
            };
            if let Some(c) = &mut self.browser.carry {
                c.goal = goal;
            }
        }
        true
    }
    pub(super) fn browser_release(&mut self) -> Result<()> {
        let Some(c) = self.browser.carry.take() else {
            return self.inside_release();
        };
        if !c.begun {
            return Ok(());
        }
        let (target, _) = c
            .goal
            .context("Drop it on a track, a clip slot, a device or below the tracks")?;
        self.take_item(c.item, target)
    }
    /// A right click goes back where a left one goes on.
    pub(super) fn browser_secondary(&mut self, part: Part) -> Result<()> {
        self.browser_takes_keys();
        if self.browser.form.is_none() && self.browser.inside.is_some() {
            return self.inside_secondary(part);
        }
        match part {
            Part::Turn(k, d) => self.form_press(Part::Turn(k, -d)),
            Part::Do(Key::Order(d)) => self.browser_key(Key::Order(-d)),
            Part::Row(n) if self.browser.form.is_none() => {
                self.browser.at = self.browser.top + n as usize;
                self.browser.focus = RESULTS;
                self.browser.keys = true;
                self.browser_key(Key::Mark)
            }
            _ => Ok(()),
        }
    }
    /// The wheel over the browser. False if it is somewhere else.
    pub fn browser_wheel(&mut self, x: f32, y: f32, up: f32) -> bool {
        let over = self.browser_over();
        let hit = self.hit(x, y).map(|h| h.action);
        let part = match hit {
            Some(Action::Library(part)) => Some(part),
            _ => None,
        };
        if part.is_none() && !over {
            return false;
        }
        if self.browser.form.is_some() {
            return true;
        }
        let lines = (up * 3.) as i64;
        if self.browser.inside.is_some() {
            self.inside_wheel(lines);
            return true;
        }
        let to = |top: usize, shown: usize, count: usize| {
            (top as i64 - lines).clamp(0, count.saturating_sub(shown) as i64) as usize
        };
        let popup = self.browser.shown == Some(Place::Popup);
        let columns = self.browser.focus < RESULTS && !popup;
        let shown = self.browser_shown_rows();
        let column = match part {
            Some(Part::Column(k) | Part::Value(k, _)) => Some(k as usize),
            _ if columns => Some(self.browser.focus),
            _ => None,
        };
        match column {
            Some(k) => {
                let shown = if popup { value_rows() } else { shown };
                let count = self.browser.column(k).len();
                let top = &mut self.browser.values[k].1;
                *top = to(*top, shown, count);
            }
            None => self.browser.top = to(self.browser.top, shown, self.browser.count()),
        }
        true
    }
}
