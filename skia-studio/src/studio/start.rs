// SPDX-License-Identifier: GPL-3.0-or-later
//! The start page: every project that the program knows, with a search over all
//! of them, templates to begin with, and copies of work that was never saved.
//!
//! What there is comes from the index in `session/catalog`, which reads on a
//! thread of its own. Nothing here ever deletes or changes a project file.
use super::{
    entry::{Ask, Matter, What},
    projects::{bytes, plain, stem, Version},
    *,
};
use session::catalog::{words, Found, Index, Order, Wish};
use std::{fs, sync::Arc, time::Duration};

/// While the page is on show, the folders are looked at again this often. Large
/// ones are given more time than it took to read them.
const AGAIN: Duration = Duration::from_secs(5);
const REST: u32 = 30;
/// Copies of unsaved work that have a card.
const COPIES: usize = 12;
/// Projects that can be pinned, and that can be off the list.
const PINNED: usize = 200;
const HIDDEN: usize = 1000;
pub const MAX_FOLDERS: usize = 32;
pub const INTRO: &str = "Type to search   •   Enter opens   •   Esc goes back";

/// What the keys are on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    /// An empty project, then the templates.
    New(usize),
    Copy(usize),
    Row(usize),
}
/// Parts of the page. Rows and cards count from the first in view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Panel,
    Field,
    New(u16),
    Copy(u16),
    Row(u16),
    Pin(u16),
    Find(u16),
    Folder(u16),
    Inside(u16),
    Remove(u16),
    Do(Key),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Use,
    Close,
    Move(i32),
    Leaf(i32),
    Edge(bool),
    Across(i32),
    Side(i32),
    Erase,
    Wipe,
    Pin,
    Remove,
    Restore,
    Find,
    Folder,
    /// Look into it in the browser.
    Inside,
    Sort,
    Again,
    AddFolder,
    Templates,
}
impl Part {
    /// The action that a click gives, where it has a name.
    pub fn command(self) -> Option<&'static str> {
        Some(match self {
            Self::Panel | Self::Field => return None,
            Self::New(_) | Self::Copy(_) | Self::Row(_) => "start.use",
            Self::Pin(_) => "start.pin",
            Self::Find(_) => "start.find",
            Self::Folder(_) => "start.folder",
            Self::Inside(_) => "start.inside",
            Self::Remove(_) => "start.remove",
            Self::Do(k) => match k {
                Key::Sort => "start.sort",
                Key::Again => "start.again",
                Key::Restore => "start.restore",
                Key::AddFolder => "start.add-folder",
                Key::Templates => "start.templates",
                Key::Close => "start.close",
                _ => return None,
            },
        })
    }
}

#[derive(Default)]
pub struct Start {
    /// It is on show in place of the Session page.
    pub open: bool,
    pub text: String,
    pub at: Option<At>,
    /// First row in view, how many fit, and the first card of each kind.
    pub top: usize,
    pub(super) room: std::cell::Cell<usize>,
    /// The projects that fit the search, pinned ones first.
    pub rows: Vec<Arc<Found>>,
    pub pinned: usize,
    /// All that are known, before the search.
    pub known: usize,
    /// Names of the templates.
    pub cards: Vec<String>,
    pub copies: Vec<Version>,
    index: Option<Index>,
    /// Where the index is remembered. None forgets it, as in tests.
    cache: Option<PathBuf>,
    /// The program that shows folders.
    pub(super) opener: Option<PathBuf>,
    /// The list that `rows` was made from, and when it was asked for.
    number: u64,
    asked: Option<Instant>,
    /// The page to go back to.
    back: Option<Tab>,
    /// The keys go to the first project, or to this one, as soon as it is
    /// found, unless the user chose something meanwhile.
    first: bool,
    seek: Option<PathBuf>,
    /// The user went to what is chosen. Else the search has the focus of a
    /// screen reader, whatever comes and goes below it.
    pub(super) own: bool,
}
impl Start {
    /// It goes on with another project.
    pub fn moved_on(&mut self) {
        self.open = false;
        self.back = None;
    }
    /// So many rows were drawn.
    pub fn see(&self, room: usize) {
        self.room.set(room);
    }
    pub fn busy(&self) -> bool {
        self.index.as_ref().is_some_and(Index::busy)
    }
    /// Folders that could not be read, and whether there are too many files.
    pub fn trouble(&self) -> Option<String> {
        let list = self.index.as_ref()?.list();
        if list.full {
            return Some(say("There are more projects than the list holds").into());
        }
        let (path, why) = list.trouble.first()?;
        Some(told!("{path} was not read: {why}", path = path.display(), why))
    }
}

/// How long a project is, in minutes and seconds.
pub fn length(frames: u64) -> String {
    let s = frames.div_ceil(RATE as u64);
    match s / 3600 {
        0 => told!("{number}:{what:02}", number = s / 60, what = s % 60),
        h => told!("{h}:{what:02}:{with:02}", h, what = s / 60 % 60, with = s % 60),
    }
}

impl Studio {
    /// What the page needs from the program. Only the program itself calls
    /// this, so tests remember nothing and start nothing.
    pub fn load_start(&mut self, cache: Option<PathBuf>) {
        self.front.cache = cache.map(|d| d.join("trackcraft").join("projects-index"));
        self.front.opener = trackcraft_native::util::which("xdg-open");
    }
    pub fn open_start(&mut self) -> Result<()> {
        ensure!(!self.capturing(), "Stop recording first");
        let back = Some(self.tab).filter(|t| !self.front.open && *t != Tab::Tools(0));
        self.action(Action::Tab(Tab::Tools(0)))?;
        self.front.back = back.or(self.front.back);
        self.front.open = true;
        self.front.text.clear();
        self.front.top = 0;
        (self.front.first, self.front.seek) = (true, None);
        self.front.own = false;
        self.start_look();
        self.stock_look();
        self.start_fill();
        self.status = INTRO.into();
        Ok(())
    }
    /// The program starts without a project.
    pub(super) fn start_first(&mut self) {
        if self.shelf.settings.no_start {
            return;
        }
        let said = std::mem::take(&mut self.status);
        match self.open_start() {
            Ok(()) => {}
            Err(_) => self.status = said,
        }
    }
    /// Back to the project.
    pub(super) fn start_leave(&mut self) -> Result<()> {
        let back = self.front.back.take().unwrap_or(Tab::Devices);
        self.action(Action::Tab(back))?;
        self.status = said!("{title}   •   Space to play", title = self.title);
        Ok(())
    }
    /// The page is drawn, and not the list of files that it may ask for.
    pub fn start_shown(&self) -> bool {
        self.front.open
            && self.tab == Tab::Tools(0)
            && self.panel.browser.is_none()
    }
    /// Letters go to its search.
    pub fn starting(&self) -> bool {
        self.start_shown() && !self.arrange.focus && !self.inspector.focus
    }

    // ------------------------------------------------------------ the list

    /// The folder that projects are looked for in unless others are chosen.
    fn start_usual(&self) -> Option<PathBuf> {
        match &self.shelf.root {
            Some(root) => Some(root.clone()),
            // Tests without a folder of their own never look at the user's.
            None if cfg!(test) => None,
            None => Some(home().ok()?.join("Music/TrackCraft")),
        }
    }
    pub(super) fn start_folders(&self) -> Vec<PathBuf> {
        let chosen = self.shelf.settings.folders.clone();
        chosen.unwrap_or_else(|| self.start_usual().into_iter().collect())
    }
    fn start_wish(&self) -> Wish {
        let s = &self.shelf.settings;
        // Copies and templates are no projects of the user.
        let own = |name: &str| self.start_usual().map(|d| d.join(name));
        Wish {
            folders: self.start_folders(),
            skip: ["Templates", "Recovery"]
                .iter()
                .filter_map(|n| own(n))
                .collect(),
            files: s.pinned.iter().chain(&s.recent).cloned().collect(),
        }
    }
    /// Look for projects, in the background.
    fn start_look(&mut self) {
        let wish = self.start_wish();
        let cache = self.front.cache.clone();
        let index = self.front.index.get_or_insert_with(|| Index::open(cache));
        index.ask(wish);
        self.front.asked = Some(Instant::now());
    }
    /// Make the lists again from what is known now.
    pub(super) fn start_fill(&mut self) {
        let list = match &self.front.index {
            Some(i) => {
                self.front.number = i.number();
                i.list()
            }
            None => Default::default(),
        };
        let was = match self.front.at {
            Some(At::Row(n)) => self.front.rows.get(n).map(|f| f.path.clone()),
            _ => None,
        };
        let was = self.front.seek.clone().or(was);
        let s = &self.shelf.settings;
        let known = |f: &&Arc<Found>| {
            let own = s.recent.contains(&f.path) || s.pinned.contains(&f.path);
            own || !f.gone && !s.hidden.contains(&f.path)
        };
        let known: Vec<_> = list.all.iter().filter(known).cloned().collect();
        self.front.known = known.len();
        let wanted = words(&self.front.text);
        let (mut first, mut rest): (Vec<_>, Vec<_>) = known
            .iter()
            .filter(|f| f.fits(&wanted))
            .cloned()
            .partition(|f| s.pinned.contains(&f.path));
        self.sort_projects(&mut first);
        self.sort_projects(&mut rest);
        self.front.pinned = first.len();
        first.extend(rest);
        self.front.rows = first;

        // Whoever searches for a project looks for a template of it, too.
        let fits = |t: &str| {
            let t = t.to_lowercase();
            wanted.iter().all(|w| t.contains(w))
        };
        let cards = self.templates().into_iter().map(|t| t.0);
        self.front.cards = cards.filter(|t| fits(t)).collect();
        // Work that was saved later is in its project.
        let saved = |v: &Version| {
            known.iter().any(|f| {
                let at = UNIX_EPOCH + Duration::from_nanos(f.stamp.0);
                !f.gone && plain(&f.name()) == v.title && at >= v.time
            })
        };
        let mut copies: Vec<Version> = vec![];
        for v in self.versions() {
            let twin = copies.iter().any(|c| c.title == v.title);
            if !twin && !saved(&v) && fits(&v.title) && copies.len() < COPIES {
                copies.push(v);
            }
        }
        self.front.copies = copies;
        // The keys stay on the project that they were on.
        let there = |path: PathBuf| self.front.rows.iter().position(|f| f.path == path);
        if let Some(n) = was.and_then(there) {
            self.front.at = Some(At::Row(n));
            self.front.seek = None;
        } else if self.front.first {
            self.front.at = Some(match self.front.rows.is_empty() {
                true => At::New(0),
                false => At::Row(0),
            });
            self.front.first = self.front.rows.is_empty();
        }
        self.start_settle();
    }
    fn sort_projects(&self, all: &mut [Arc<Found>]) {
        self.shelf.settings.order.sort(all);
    }
    /// Keep the focus on something that is there, and in view.
    fn start_settle(&mut self) {
        let s = &mut self.front;
        let last = |n: usize, of: usize| n.min(of.saturating_sub(1));
        s.at = Some(match s.at.unwrap_or(At::Row(0)) {
            At::Copy(n) if !s.copies.is_empty() => At::Copy(last(n, s.copies.len())),
            At::Row(n) if !s.rows.is_empty() => At::Row(last(n, s.rows.len())),
            At::New(n) => At::New(n.min(s.cards.len())),
            _ => At::New(0),
        });
        let room = s.room.get().max(1);
        if let Some(At::Row(n)) = s.at {
            s.top = s.top.clamp((n + 1).saturating_sub(room), n);
        }
        s.top = s.top.min(s.rows.len().saturating_sub(room));
    }
    /// Look at the folders again from time to time, and take what was found.
    pub(super) fn start_tick(&mut self) {
        if !self.start_shown() {
            return;
        }
        let Some(index) = &self.front.index else {
            // It was kept with the window, from the last time.
            self.start_look();
            return self.start_fill();
        };
        let took = index.list().took;
        let pause = AGAIN.max(took * REST);
        let late = self.front.asked.is_none_or(|t| t.elapsed() > pause);
        if index.number() != self.front.number {
            self.start_fill();
        } else if late && !index.busy() {
            self.start_look();
        }
    }
    /// Something is on its way that the page has yet to show.
    pub(super) fn start_active(&self) -> bool {
        let news = |i: &Index| i.busy() || i.number() != self.front.number;
        self.start_shown() && self.front.index.as_ref().is_some_and(news)
    }
    /// Look again at once, as the settings or files are others now.
    fn start_changed(&mut self) {
        if self.front.index.is_some() {
            self.start_look();
            self.start_fill();
        }
    }

    // ------------------------------------------------------- pointer and keys

    pub(super) fn start_type(&mut self, text: &str) {
        let new = text.chars().filter(|c| !c.is_control());
        let room = 200usize.saturating_sub(self.front.text.chars().count());
        self.front.text.extend(new.take(room));
        self.start_searched();
    }
    /// The best result is chosen while the search is typed.
    fn start_searched(&mut self) {
        self.start_chosen();
        self.front.own = false;
        self.front.at = Some(At::Row(0));
        self.front.top = 0;
        self.start_fill();
        let s = &mut self.front;
        if s.rows.is_empty() && !s.text.is_empty() {
            s.at = match (s.cards.is_empty(), s.copies.is_empty()) {
                (false, _) => Some(At::New(1)),
                (_, false) => Some(At::Copy(0)),
                _ => s.at,
            };
        }
        self.front.at.get_or_insert(At::New(0));
    }
    /// The user chose something, so nothing is chosen for them any more.
    fn start_chosen(&mut self) {
        (self.front.first, self.front.seek) = (false, None);
        self.front.own = true;
    }
    pub(super) fn start_press(&mut self, part: Part) -> Result<()> {
        let row = |a: &Self, n: u16| At::Row(a.front.top + n as usize);
        let (at, key) = match part {
            Part::Panel | Part::Field => return Ok(()),
            Part::Do(k) => return self.start_key(k),
            Part::New(n) => (At::New(n as usize), Key::Use),
            Part::Copy(n) => (At::Copy(n as usize), Key::Use),
            Part::Row(n) => (row(self, n), Key::Use),
            Part::Pin(n) => (row(self, n), Key::Pin),
            Part::Find(n) => (row(self, n), Key::Find),
            Part::Folder(n) => (row(self, n), Key::Folder),
            Part::Inside(n) => (row(self, n), Key::Inside),
            Part::Remove(n) => (row(self, n), Key::Remove),
        };
        self.front.at = Some(at);
        self.start_key(key)
    }
    /// The keys go there and nothing else happens.
    pub(super) fn start_go(&mut self, at: At) {
        self.start_chosen();
        self.front.at = Some(at);
        self.start_settle();
        self.start_say();
    }
    /// A right click only chooses, and says all there is to say.
    pub(super) fn start_secondary(&mut self, part: Part) {
        let at = match part {
            Part::New(n) => At::New(n as usize),
            Part::Copy(n) => At::Copy(n as usize),
            Part::Row(n) => At::Row(self.front.top + n as usize),
            _ => return,
        };
        self.start_chosen();
        self.front.at = Some(at);
        self.start_say();
    }
    fn start_say(&mut self) {
        let s = &self.front;
        self.status = match s.at {
            Some(At::Row(n)) => match s.rows.get(n) {
                Some(f) if f.gone => said!("{path} is not there", path = f.path.display()),
                Some(f) if f.seen.is_none() => said!("{what}: {trouble}", what = f.name(), trouble = f.trouble),
                Some(f) => said!("{path}   •   {bytes}", path = f.path.display(), bytes = bytes(f.stamp.1)),
                None => return,
            },
            Some(At::Copy(n)) => match s.copies.get(n) {
                Some(c) => said!("{path}   •   {bytes}", path = c.path.display(), bytes = bytes(c.bytes)),
                None => return,
            },
            _ => INTRO.into(),
        };
    }
    pub(super) fn start_wheel(&mut self, x: f32, y: f32, up: f32) -> bool {
        let on = |h: Hit| matches!(h.action, Action::Start(_));
        if !self.hit(x, y).is_some_and(on) {
            return false;
        }
        let s = &mut self.front;
        let most = s.rows.len().saturating_sub(s.room.get());
        let by = (up.abs() * 3.).ceil() as usize;
        s.top = match up > 0. {
            true => s.top.saturating_sub(by),
            false => (s.top + by).min(most),
        };
        true
    }
    /// The part of the page that the keys are on.
    pub(super) fn start_spot(&self) -> Part {
        match self.front.at {
            Some(At::New(n)) => Part::New(n as u16),
            Some(At::Copy(n)) => Part::Copy(n as u16),
            Some(At::Row(n)) if n >= self.front.top => Part::Row((n - self.front.top) as u16),
            _ => Part::Field,
        }
    }
    /// The project that the keys are on.
    pub(super) fn start_row(&self) -> Option<&Arc<Found>> {
        match self.front.at {
            Some(At::Row(n)) => self.front.rows.get(n),
            _ => None,
        }
    }
    fn start_file(&self) -> Result<PathBuf> {
        let f = self.start_row().context("Choose a project first")?;
        Ok(f.path.clone())
    }
    pub(super) fn start_key(&mut self, k: Key) -> Result<()> {
        ensure!(self.start_shown(), "Open the start page first");
        self.start_chosen();
        match k {
            Key::Use => return self.start_use(),
            Key::Close => {
                if !self.front.text.is_empty() {
                    self.front.text.clear();
                    self.start_searched();
                    return Ok(());
                }
                self.start_leave()?;
            }
            Key::Move(d) => self.start_move(d),
            Key::Leaf(d) => {
                let n = self.front.room.get().max(1) as i32;
                let at = match self.front.at {
                    Some(At::Row(at)) => at as i32,
                    _ => 0,
                };
                self.front.at = Some(At::Row((at + d * n).max(0) as usize));
                self.start_settle();
            }
            Key::Edge(last) => {
                self.front.at = Some(At::Row(if last { usize::MAX - 1 } else { 0 }));
                self.start_settle();
            }
            Key::Across(d) => {
                let by = |n: usize| (n as i32 + d).max(0) as usize;
                self.front.at = self.front.at.map(|at| match at {
                    At::New(n) => At::New(by(n)),
                    At::Copy(n) => At::Copy(by(n)),
                    row => row,
                });
                self.start_settle();
            }
            Key::Side(d) => {
                let s = &self.front;
                let mut all = vec![At::New(0)];
                all.extend((!s.copies.is_empty()).then_some(At::Copy(0)));
                all.extend((!s.rows.is_empty()).then_some(At::Row(s.top)));
                let kind = |a: At| std::mem::discriminant(&a);
                let now = s.at.map(kind);
                let at = all.iter().position(|a| Some(kind(*a)) == now).unwrap_or(0);
                let next = (at as i32 + d).rem_euclid(all.len() as i32);
                self.front.at = Some(all[next as usize]);
                self.start_settle();
            }
            Key::Erase => {
                if self.front.text.pop().is_some() {
                    self.start_searched();
                }
            }
            Key::Wipe => {
                self.front.text.clear();
                self.start_searched();
            }
            Key::Pin => return self.start_pin(),
            Key::Remove => return self.start_remove(),
            Key::Restore => {
                let n = std::mem::take(&mut self.shelf.settings.hidden).len();
                ensure!(n > 0, "Nothing was removed from the list");
                self.keep_settings();
                self.start_fill();
                self.status = said!("{what} in the list again", what = arrange::count(n, "project"));
            }
            Key::Find => return self.start_find(),
            Key::Folder => return self.start_folder(),
            Key::Inside => {
                let path = self.start_file()?;
                ensure!(path.is_file(), "This project is not there. Find it first");
                self.start_leave()?;
                return self.inside_open(path);
            }
            Key::Sort => {
                let s = &mut self.shelf.settings;
                s.order = match s.order {
                    Order::Date => Order::Name,
                    Order::Name => Order::Date,
                };
                self.status = match s.order {
                    Order::Date => "The latest projects come first",
                    Order::Name => "Projects are sorted by name",
                }
                .into();
                self.keep_settings();
                self.start_fill();
            }
            Key::Again => {
                self.start_look();
                self.status = say("Looking for projects").into();
            }
            Key::AddFolder => return self.start_ask_folder(),
            Key::Templates => return self.open_stock(),
        }
        Ok(())
    }
    /// Up and down, from the cards into the list and back.
    fn start_move(&mut self, d: i32) {
        let s = &self.front;
        let copies = !s.copies.is_empty();
        let next = match (s.at.unwrap_or(At::New(0)), d > 0) {
            (At::New(_), true) if copies => At::Copy(0),
            (At::New(_), true) if s.rows.is_empty() => return,
            (At::New(_) | At::Copy(_), true) => At::Row(0),
            (At::New(n), false) => At::New(n),
            (At::Copy(_), false) => At::New(0),
            (At::Row(0), false) if copies => At::Copy(0),
            (At::Row(0), false) => At::New(0),
            (At::Row(n), true) => At::Row(n + 1),
            (At::Row(n), false) => At::Row(n - 1),
        };
        self.front.at = Some(next);
        self.start_settle();
    }

    // ------------------------------------------------------------ projects

    fn start_use(&mut self) -> Result<()> {
        let gone = "This is no longer available";
        match self.front.at.context("Choose a project first")? {
            At::New(0) => self.new_blank(),
            At::New(n) => {
                let name = self.front.cards.get(n - 1).context(gone)?.clone();
                self.template_open(&name)
            }
            At::Copy(n) => {
                let path = self.front.copies.get(n).context(gone)?.path.clone();
                self.restore(&path)
            }
            At::Row(_) => {
                let path = self.start_file()?;
                if !path.is_file() {
                    return self.start_find();
                }
                self.open_project(&path)?;
                if self.front.open {
                    // It was behind this page all the time.
                    self.start_leave()?;
                }
                Ok(())
            }
        }
    }
    fn start_pin(&mut self) -> Result<()> {
        let path = self.start_file()?;
        let s = &mut self.shelf.settings;
        let on = !s.pinned.contains(&path);
        ensure!(
            !on || s.pinned.len() < PINNED,
            "Up to {PINNED} projects can be pinned",
            PINNED);
        match on {
            true => s.pinned.push(path.clone()),
            false => s.pinned.retain(|p| *p != path),
        }
        self.keep_settings();
        self.start_fill();
        self.status = match on {
            true => said!("{stem} stays at the top of the list", stem = stem(&path)),
            false => said!("{stem} is no longer pinned", stem = stem(&path)),
        };
        Ok(())
    }
    /// Take a project off the list. Its file is not touched.
    fn start_remove(&mut self) -> Result<()> {
        let path = self.start_file()?;
        let s = &mut self.shelf.settings;
        s.recent.retain(|p| *p != path);
        s.pinned.retain(|p| *p != path);
        if path.exists() && !s.hidden.contains(&path) {
            s.hidden.push(path.clone());
            let more = s.hidden.len().saturating_sub(HIDDEN);
            s.hidden.drain(..more);
        }
        self.keep_settings();
        self.start_fill();
        self.status = said!("{stem} is off the list. The file stays", stem = stem(&path));
        Ok(())
    }
    fn start_folder(&mut self) -> Result<()> {
        let path = self.start_file()?;
        self.folder_show(nearest(&path))
    }
    /// Let the program for folders open one.
    pub(super) fn folder_show(&mut self, dir: PathBuf) -> Result<()> {
        let Some(opener) = self.front.opener.clone() else {
            return self.browse(dir);
        };
        // A folder and nothing else is given to another program.
        ensure!(dir.is_dir(), "{dir} is not there", dir = dir.display());
        let started = std::process::Command::new(&opener)
            .arg(&dir)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
        match started {
            Ok(mut child) => {
                std::thread::spawn(move || child.wait());
                self.status = said!("Opened {dir}", dir = dir.display());
                Ok(())
            }
            Err(_) => self.browse(dir),
        }
    }

    // ---------------------------------------------------- missing projects

    /// Look for a project that was moved. One of the same name and size in the
    /// folders is offered first, then the user points at it.
    fn start_find(&mut self) -> Result<()> {
        let f = self.start_row().context("Choose a project first")?.clone();
        ensure!(!f.path.is_file(), "{what} is where it was", what = f.name());
        let name = f.path.file_name();
        let index = self.front.index.as_ref();
        let all = index.map(|i| i.list()).unwrap_or_default();
        let same = |o: &&Arc<Found>| {
            !o.gone
                && o.path.file_name() == name
                && (f.stamp.1 == 0 || o.stamp.1 == f.stamp.1)
                && o.path.is_file()
        };
        match all.all.iter().find(same) {
            Some(o) => {
                self.ask(Ask {
                    title: told!("Is this {what}?", what = f.name()),
                    lines: vec![
                        told!("It is not in {folder} any more.", folder = f.folder().display()),
                        told!("One of the same name is in {folder}.", folder = o.folder().display()),
                    ],
                    matter: Matter::Moved(f.path.clone(), o.path.clone()),
                    choices: vec!["Yes, use it", "Choose another file", "Cancel"],
                    at: 0,
                });
                Ok(())
            }
            None => self.start_point(f.path.clone()),
        }
    }
    /// Let the user point at the file, in the list of files.
    fn start_point(&mut self, was: PathBuf) -> Result<()> {
        self.files_find(nearest(&was), Some(was.clone()))?;
        self.panel.focus = Some(4);
        self.status = said!("Where is {stem} now? Choose its file", stem = stem(&was));
        Ok(())
    }
    pub(super) fn moved_answer(&mut self, was: PathBuf, to: PathBuf, n: usize) -> Result<()> {
        match n {
            0 => self.start_moved(&was, &to),
            1 => self.start_point(was),
            _ => {
                self.status = say("Cancelled").into();
                Ok(())
            }
        }
    }
    /// A project is somewhere else by now. It keeps its place in the lists.
    pub(super) fn start_moved(&mut self, was: &Path, to: &Path) -> Result<()> {
        ensure!(
            to.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("tcs")),
            "Choose a project file. Its name ends with .tcs"
        );
        let to = fs::canonicalize(to)?;
        session::catalog::glance(&to).with_context(|| told!("{stem} is no project", stem = stem(&to)))?;
        let s = &mut self.shelf.settings;
        for list in [&mut s.recent, &mut s.pinned] {
            let there = list.contains(&to);
            for p in list.iter_mut().filter(|p| *p == was) {
                *p = to.clone();
            }
            if there {
                // It was in the list under its new place already.
                let mut once = false;
                list.retain(|p| *p != to || !std::mem::replace(&mut once, true));
            }
        }
        s.hidden.retain(|p| *p != to);
        self.keep_settings();
        self.panel.browser = None;
        self.front.open = true;
        self.front.seek = Some(to.clone());
        self.start_changed();
        self.status = said!("{stem} is in {nearest} now", stem = stem(&to), nearest = nearest(&to).display());
        Ok(())
    }

    // ------------------------------------------------------------- folders

    pub(super) fn start_ask_folder(&mut self) -> Result<()> {
        ensure!(
            self.start_folders().len() < MAX_FOLDERS,
            "Up to {MAX_FOLDERS} folders can be looked through",
            MAX_FOLDERS);
        let note = "A whole path. Projects in it and in its folders are listed";
        self.enter(
            What::ProjectFolder,
            "Folder with projects",
            String::new(),
            note,
        );
        Ok(())
    }
    pub(super) fn start_add_folder(&mut self, text: &str) -> Result<()> {
        let path = Self::folder_of(text)?;
        ensure!(path.is_dir(), "There is no folder {path}", path = path.display());
        let path = fs::canonicalize(path)?;
        let mut all = self.start_folders();
        ensure!(
            !all.contains(&path),
            "This folder is looked through already"
        );
        all.push(path.clone());
        self.shelf.settings.folders = Some(all);
        self.keep_settings();
        self.start_changed();
        self.status = said!("Projects in {path} are listed", path = path.display());
        Ok(())
    }
    /// Stop looking through the folder that was added last.
    pub(super) fn start_drop_folder(&mut self) -> Result<()> {
        let mut all = self.start_folders();
        let last = all.pop().context("No folder is looked through")?;
        self.shelf.settings.folders = Some(all);
        self.keep_settings();
        self.start_changed();
        self.status = said!(
            "{last} is no longer looked through. Its files stay",
            last = last.display()
        );
        Ok(())
    }
    pub(super) fn start_toggle(&mut self) {
        let s = &mut self.shelf.settings;
        s.no_start ^= true;
        self.status = match s.no_start {
            true => "The program starts with a new project",
            false => "The program starts with the start page",
        }
        .into();
        self.keep_settings();
    }
    pub fn start_hidden(&self) -> usize {
        self.shelf.settings.hidden.len()
    }
    pub fn start_order(&self) -> Order {
        self.shelf.settings.order
    }
    pub fn start_pinned(&self, f: &Found) -> bool {
        self.shelf.settings.pinned.contains(&f.path)
    }
    /// The place of a row in the tabs, if the project is open.
    pub fn start_is_open(&self, f: &Found) -> bool {
        self.tab_of(Some(&f.path), "").is_some()
    }
}
/// The folder of a file, or the one around that if it is gone as well.
fn nearest(path: &Path) -> PathBuf {
    let mut around = path.ancestors().skip(1);
    around
        .find(|p| p.is_dir())
        .unwrap_or(Path::new("/"))
        .to_owned()
}

#[cfg(test)]
#[path = "start/tests.rs"]
mod tests;
