// SPDX-License-Identifier: GPL-3.0-or-later
//! The page of templates: what new projects can begin with, each with a
//! picture and what is said about it, and those that were deleted. The files
//! are looked after in `session/catalog/shelf.rs`.
use super::{
    dialog::{Dialog, Item, Purpose},
    entry::{Ask, Matter},
    projects::{plain, stem},
    *,
};
use session::{
    catalog::{
        shelf::{self, About, Template},
        usual::{self, Kind},
        words,
    },
    piece::Keep,
};
use std::cell::Cell;
use std::sync::{mpsc, Arc};
use std::time::Duration;

pub const INTRO: &str = "Type to search   •   Enter starts a project   •   Esc goes back";
/// The folder is looked at again this often while the page is on show.
const AGAIN: Duration = Duration::from_secs(3);

/// What the keys are on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    /// An empty project, then the templates that fit the search.
    Card(usize),
    /// What new tracks of a kind begin like.
    Usual(usize),
    /// One that was deleted.
    Gone(usize),
}
impl Default for At {
    fn default() -> Self {
        Self::Card(0)
    }
}
/// Parts of the page. Cards and rows count from the first in view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Panel,
    Field,
    Card(u16),
    Usual(u8),
    /// Let new ones of this kind be plain again.
    Plain(u8),
    Gone(u16),
    Restore(u16),
    Do(Key),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Use,
    Close,
    Move(i32),
    Across(i32),
    Leaf(i32),
    Edge(bool),
    Side,
    Erase,
    Wipe,
    Edit,
    Copy,
    Base,
    Discard,
    Restore,
    Empty,
    Save,
}
impl Key {
    pub fn command(self) -> &'static str {
        match self {
            Self::Use => "stock.use",
            Self::Close => "stock.close",
            Self::Move(d) if d < 0 => "stock.up",
            Self::Move(_) => "stock.down",
            Self::Across(d) if d < 0 => "stock.left",
            Self::Across(_) => "stock.right",
            Self::Leaf(d) if d < 0 => "stock.page-up",
            Self::Leaf(_) => "stock.page-down",
            Self::Edge(false) => "stock.first",
            Self::Edge(true) => "stock.last",
            Self::Side => "stock.side",
            Self::Erase => "stock.erase",
            Self::Wipe => "stock.wipe",
            Self::Edit => "stock.edit",
            Self::Copy => "stock.duplicate",
            Self::Base => "stock.base",
            Self::Discard => "stock.discard",
            Self::Restore => "stock.restore",
            Self::Empty => "stock.empty",
            Self::Save => "stock.save",
        }
    }
}
impl Part {
    /// The action that a click gives, where it has a name.
    pub fn command(self) -> Option<&'static str> {
        Some(match self {
            Self::Panel | Self::Field => return None,
            Self::Card(_) | Self::Usual(_) => "stock.use",
            Self::Plain(_) => "stock.discard",
            Self::Gone(_) | Self::Restore(_) => "stock.restore",
            Self::Do(k) => k.command(),
        })
    }
}
struct Seen {
    all: Vec<Arc<Template>>,
    usual: Vec<Arc<Template>>,
    gone: Vec<Arc<Template>>,
}
#[derive(Default)]
pub struct Stock {
    /// It is on show in place of the Session page.
    pub open: bool,
    pub text: String,
    pub at: At,
    all: Vec<Arc<Template>>,
    /// The templates that fit the search, and all that were deleted.
    pub cards: Vec<Arc<Template>>,
    pub gone: Vec<Arc<Template>>,
    /// The files of what new tracks begin like.
    usual: Vec<Arc<Template>>,
    /// The first row of cards in view, and the first deleted one.
    pub top: usize,
    pub under: usize,
    /// Cards in a row, rows of them, and deleted ones that there is room for.
    room: Cell<(usize, usize, usize)>,
    work: Option<mpsc::Receiver<Seen>>,
    asked: Option<Instant>,
    /// The keys go to this one as soon as it is there.
    seek: Option<PathBuf>,
    back: Option<Tab>,
    /// The user went to what is chosen, as on the start page.
    pub(super) own: bool,
}
impl Stock {
    pub fn moved_on(&mut self) {
        self.open = false;
        self.back = None;
    }
    pub fn see(&self, across: usize, rows: usize, under: usize) {
        self.room.set((across.max(1), rows.max(1), under.max(1)));
    }
    pub fn known(&self) -> usize {
        self.all.len()
    }
    /// One of this name, as far as they have been read.
    pub fn named(&self, name: &str) -> Option<&Arc<Template>> {
        self.all.iter().find(|t| t.name == name)
    }
    pub fn stock_reads(&self) -> bool {
        self.work.is_some()
    }
    /// What new tracks of a kind begin like, unless they are plain.
    pub fn usual(&self, k: usize) -> Option<&Arc<Template>> {
        let kind = Kind::ALL.get(k)?;
        self.usual.iter().find(|t| t.name == kind.name())
    }
    /// The template that the keys are on.
    pub fn card(&self) -> Option<&Arc<Template>> {
        match self.at {
            At::Card(n) => self.cards.get(n.checked_sub(1)?),
            _ => None,
        }
    }
    fn settle(&mut self) {
        let (across, rows, under) = self.room.get();
        let (across, rows, under) = (across.max(1), rows.max(1), under.max(1));
        self.at = match self.at {
            At::Gone(n) if !self.gone.is_empty() => At::Gone(n.min(self.gone.len() - 1)),
            At::Gone(_) => At::Usual(0),
            At::Usual(n) => At::Usual(n.min(Kind::ALL.len() - 1)),
            At::Card(n) => At::Card(n.min(self.cards.len())),
        };
        match self.at {
            At::Card(n) => {
                let row = n / across;
                self.top = self.top.clamp((row + 1).saturating_sub(rows), row);
            }
            At::Gone(n) => {
                self.under = self.under.clamp((n + 1).saturating_sub(under), n);
            }
            At::Usual(_) => {}
        }
        let all = self.cards.len() / across + 1;
        self.top = self.top.min(all.saturating_sub(rows));
        self.under = self.under.min(self.gone.len().saturating_sub(under));
    }
}

impl Studio {
    pub fn open_stock(&mut self) -> Result<()> {
        ensure!(!self.capturing(), "Stop recording first");
        let back = Some(self.tab).filter(|t| !self.stock.open && *t != Tab::Tools(0));
        self.action(Action::Tab(Tab::Tools(0)))?;
        self.stock.back = back.or(self.stock.back);
        self.stock.open = true;
        self.stock.text.clear();
        self.stock.at = At::Card(0);
        self.stock.top = 0;
        self.stock.own = false;
        // They begin where new projects do now.
        let own = self.shelf.settings.template.as_ref();
        let dir = self.place("Templates")?;
        self.stock.seek = own.map(|n| dir.join(format!("{n}.tcs")));
        self.stock_look();
        self.stock_fill();
        self.status = INTRO.into();
        Ok(())
    }
    /// The page is drawn, and not the list of files or the browser.
    pub fn stock_shown(&self) -> bool {
        self.stock.open
            && self.tab == Tab::Tools(0)
            && self.panel.browser.is_none()
    }
    /// Letters go to its search.
    pub fn stocking(&self) -> bool {
        self.stock_shown() && !self.arrange.focus && !self.inspector.focus
    }
    /// Read the folder, on a thread of its own.
    pub(super) fn stock_look(&mut self) {
        let Some(dir) = self.template_dir() else {
            return;
        };
        let s = &self.stock;
        let known = s.all.iter().chain(&s.gone).chain(&s.usual);
        let known: Vec<_> = known.cloned().collect();
        let (send, get) = mpsc::channel();
        std::thread::spawn(move || {
            let all = shelf::read(&dir, &known);
            let gone = shelf::read(&dir.join(shelf::TRASH), &known);
            // Nobody waits if the page was left.
            let usual = shelf::read(&dir.join(usual::SHELF), &known);
            let _ = send.send(Seen { all, usual, gone });
        });
        self.stock.work = Some(get);
        self.stock.asked = Some(Instant::now());
    }
    fn stock_fill(&mut self) {
        let s = &mut self.stock;
        let was = s.seek.clone().or(s.card().map(|t| t.path.clone()));
        let wanted = words(&s.text);
        s.cards = s.all.iter().filter(|t| t.fits(&wanted)).cloned().collect();
        let at = was.and_then(|p| s.cards.iter().position(|t| t.path == p));
        if let Some(n) = at {
            s.at = At::Card(n + 1);
            s.seek = None;
        }
        s.settle();
    }
    pub(super) fn stock_tick(&mut self) {
        if let Some(seen) = self.stock.work.as_ref().map(|w| w.try_recv()) {
            match seen {
                Ok(seen) => {
                    (self.stock.all, self.stock.gone) = (seen.all, seen.gone);
                    self.stock.usual = seen.usual;
                    self.stock.work = None;
                    self.stock_fill();
                }
                Err(mpsc::TryRecvError::Disconnected) => self.stock.work = None,
                Err(_) => {}
            }
        }
        let late = self.stock.asked.is_none_or(|t| t.elapsed() > AGAIN);
        if self.stock_shown() && late && self.stock.work.is_none() {
            self.stock_look();
        }
    }
    /// Something is on its way that the page has yet to show.
    pub(super) fn stock_active(&self) -> bool {
        self.stock.work.is_some()
    }
    /// The folder is another now. The keys go to this file.
    fn stock_changed(&mut self, seek: Option<PathBuf>) {
        self.stock.seek = seek;
        self.stock_look();
    }

    // ------------------------------------------------------- pointer and keys

    pub(super) fn stock_type(&mut self, text: &str) {
        let new = text.chars().filter(|c| !c.is_control());
        let room = 200usize.saturating_sub(self.stock.text.chars().count());
        self.stock.text.extend(new.take(room));
        self.stock_searched();
    }
    fn stock_searched(&mut self) {
        let s = &mut self.stock;
        (s.seek, s.top, s.own) = (None, 0, false);
        s.at = At::Card(0);
        self.stock_fill();
        let s = &mut self.stock;
        if !s.text.is_empty() && !s.cards.is_empty() {
            s.at = At::Card(1);
        }
        s.settle();
    }
    pub(super) fn stock_press(&mut self, part: Part) -> Result<()> {
        match part {
            Part::Panel | Part::Field => Ok(()),
            Part::Do(k) => self.stock_key(k),
            // The first click chooses, as the buttons are about the chosen one.
            Part::Card(_) if self.stock_at(part) == Some(self.stock.at) => self.stock_key(Key::Use),
            Part::Restore(_) => {
                self.stock_secondary(part);
                self.stock_key(Key::Restore)
            }
            Part::Plain(_) => {
                self.stock_secondary(part);
                self.stock_key(Key::Discard)
            }
            _ => {
                self.stock_secondary(part);
                Ok(())
            }
        }
    }
    pub(super) fn stock_at(&self, part: Part) -> Option<At> {
        let s = &self.stock;
        match part {
            Part::Card(n) => Some(At::Card(s.top * s.room.get().0.max(1) + n as usize)),
            Part::Usual(n) | Part::Plain(n) => Some(At::Usual(n as usize)),
            Part::Gone(n) | Part::Restore(n) => Some(At::Gone(s.under + n as usize)),
            _ => None,
        }
    }
    /// Choose something without using it.
    pub(super) fn stock_secondary(&mut self, part: Part) {
        let Some(at) = self.stock_at(part) else {
            return;
        };
        (self.stock.seek, self.stock.own) = (None, true);
        self.stock.at = at;
        self.stock.settle();
        self.stock_say();
    }
    /// The keys go there and nothing else happens.
    pub(super) fn stock_go(&mut self, at: At) {
        (self.stock.seek, self.stock.own) = (None, true);
        self.stock.at = at;
        self.stock.settle();
        self.stock_say();
    }
    fn stock_say(&mut self) {
        let s = &self.stock;
        self.status = match s.at {
            At::Card(0) => say("An empty project   •   Enter starts one").into(),
            At::Card(_) => match s.card() {
                Some(t) if t.sketch.is_none() => said!("{name}: {trouble}", name = t.name, trouble = t.trouble),
                Some(t) if t.about.text.is_empty() => t.path.display().to_string().into(),
                Some(t) => t.about.text.clone().into(),
                None => return,
            },
            At::Usual(k) => match s.usual(k) {
                Some(t) if t.sketch.is_none() => said!("{name}: {trouble}", name = t.name, trouble = t.trouble),
                Some(_) => say("New ones begin like this   •   Enter adds one to the project").into(),
                None => say("New ones are plain. \"Use as default for new tracks\" on one of yours changes that").into(),
            },
            At::Gone(n) => match s.gone.get(n) {
                Some(t) => said!("{name} was deleted   •   Enter brings it back", name = t.name),
                None => return,
            },
        };
    }
    pub(super) fn stock_wheel(&mut self, x: f32, y: f32, up: f32) -> bool {
        let Some(Action::Stock(part)) = self.hit(x, y).map(|h| h.action) else {
            return false;
        };
        let s = &mut self.stock;
        let (across, rows, under) = s.room.get();
        let (at, most, by) = match part {
            Part::Gone(_) | Part::Restore(_) => {
                (&mut s.under, s.gone.len().saturating_sub(under), 3.)
            }
            _ => {
                let all = s.cards.len() / across.max(1) + 1;
                (&mut s.top, all.saturating_sub(rows), 1.)
            }
        };
        let by = (up.abs() * by).ceil() as usize;
        *at = match up > 0. {
            true => at.saturating_sub(by),
            false => (*at + by).min(most),
        };
        true
    }
    /// The part of the page that the keys are on.
    pub(super) fn stock_spot(&self) -> Part {
        let s = &self.stock;
        let first = s.top * s.room.get().0.max(1);
        match s.at {
            At::Card(n) if n >= first => Part::Card((n - first) as u16),
            At::Gone(n) if n >= s.under => Part::Gone((n - s.under) as u16),
            At::Usual(k) => Part::Usual(k as u8),
            _ => Part::Field,
        }
    }
    pub(super) fn stock_key(&mut self, k: Key) -> Result<()> {
        ensure!(self.stock_shown(), "Open the templates page first");
        self.stock.own = true;
        let (across, rows, under) = self.stock.room.get();
        let across = across.max(1) as i32;
        let step = |at: At, d: i32, down: i32| match at {
            At::Card(n) => At::Card((n as i32 + d * across + down).max(0) as usize),
            At::Gone(0) if d + down < 0 => At::Usual(Kind::ALL.len() - 1),
            At::Gone(n) => At::Gone((n as i32 + d + down).max(0) as usize),
            // The trash is below the defaults.
            At::Usual(n) if n as i32 + d + down >= Kind::ALL.len() as i32 => At::Gone(0),
            At::Usual(n) => At::Usual((n as i32 + d + down).max(0) as usize),
        };
        let s = &mut self.stock;
        match k {
            Key::Use => return self.stock_use(),
            Key::Close => {
                if !self.stock.text.is_empty() {
                    self.stock.text.clear();
                    self.stock_searched();
                    return Ok(());
                }
                let back = self.stock.back.take().unwrap_or(Tab::Devices);
                self.action(Action::Tab(back))?;
                self.status = said!("{title}   •   Space to play", title = self.title);
                return Ok(());
            }
            Key::Move(d) => {
                // Above the first row there is nothing else.
                if !matches!(s.at, At::Card(n) if d < 0 && (n as i32) < across) {
                    s.at = step(s.at, d, 0);
                }
            }
            Key::Across(d) => s.at = step(s.at, 0, d),
            Key::Leaf(d) => {
                let by = match s.at {
                    At::Card(_) => rows,
                    At::Gone(_) | At::Usual(_) => under,
                };
                s.at = step(s.at, d * by.max(1) as i32, 0);
            }
            Key::Edge(last) => {
                let n = if last { usize::MAX >> 1 } else { 0 };
                s.at = match s.at {
                    At::Card(_) => At::Card(n),
                    At::Gone(_) if !last => At::Usual(0),
                    At::Gone(_) | At::Usual(_) if s.gone.is_empty() => At::Usual(n),
                    _ => At::Gone(n),
                };
            }
            Key::Side => {
                s.at = match s.at {
                    At::Card(_) => At::Usual(0),
                    At::Usual(_) if !s.gone.is_empty() => At::Gone(s.under),
                    _ => At::Card(s.top * across as usize),
                };
            }
            Key::Erase => {
                if self.stock.text.pop().is_some() {
                    self.stock_searched();
                }
                return Ok(());
            }
            Key::Wipe => {
                self.stock.text.clear();
                self.stock_searched();
                return Ok(());
            }
            Key::Edit => return self.stock_edit(),
            Key::Copy => {
                let to = shelf::duplicate(&self.stock_file()?)?;
                self.status = said!("{stem} was made", stem = stem(&to));
                self.stock_changed(Some(to));
                return Ok(());
            }
            Key::Base => return self.stock_base(),
            Key::Discard => return self.stock_discard(),
            Key::Restore => {
                let at = match self.stock.at {
                    At::Gone(n) => self.stock.gone.get(n),
                    _ => None,
                };
                let t = at.context("Choose a deleted template first")?;
                let to = shelf::restore(&t.path)?;
                self.status = said!("{stem} is back", stem = stem(&to));
                self.stock_changed(Some(to));
                return Ok(());
            }
            Key::Empty => {
                let n = self.stock.gone.len();
                ensure!(n > 0, "No template was deleted");
                self.ask(Ask {
                    matter: Matter::EmptyTrash,
                    title: told!("Delete {what} for good?", what = arrange::count(n, "template")),
                    lines: vec![
                        say("Their files are removed from the trash folder of the templates.").into(),
                        say("This cannot be undone.").into(),
                    ],
                    choices: vec!["Delete for good", "Cancel"],
                    at: 1,
                });
                return Ok(());
            }
            Key::Save => return self.template_ask(),
        }
        self.stock.seek = None;
        self.stock.settle();
        self.stock_say();
        Ok(())
    }

    // ------------------------------------------------------------ templates

    fn stock_file(&self) -> Result<PathBuf> {
        let t = self.stock.card().context("Choose a template first")?;
        Ok(t.path.clone())
    }
    fn stock_use(&mut self) -> Result<()> {
        match self.stock.at {
            At::Card(0) => self.new_blank(),
            At::Card(_) => {
                let path = self.stock_file()?;
                self.template_start(&path)
            }
            At::Gone(_) => self.stock_key(Key::Restore),
            At::Usual(k) => {
                let kind = Kind::ALL.get(k).context("Choose a kind first")?;
                self.stock_key(Key::Close)?;
                self.new_track(*kind, false)
            }
        }
    }
    fn stock_edit(&mut self) -> Result<()> {
        let t = self
            .stock
            .card()
            .context("Choose a template first")?
            .clone();
        let items = vec![
            Item::text("Name", t.name.clone(), "", shelf::MAX_NAME),
            Item::text(
                "What it is for",
                t.about.text.clone(),
                "A few words",
                shelf::MAX_TEXT,
            ),
            Item::text(
                "Tags",
                t.about.tags.join(", "),
                "Words with commas between them",
                400,
            ),
        ];
        let title = told!("About {name}", name = t.name);
        self.dialog(Dialog::new(
            Purpose::About(t.path.clone()),
            &title,
            items,
            "Save",
        ));
        Ok(())
    }
    /// The form about a template was filled in.
    pub(super) fn template_told(&mut self, path: &Path, f: &mut Dialog) -> Result<bool> {
        let name = f.said(0);
        ensure!(!name.is_empty(), "Type a name first");
        let was = stem(path);
        // A name that the program did not choose itself may stay.
        let name = if name == was {
            was.clone()
        } else {
            plain(name)
        };
        let to = shelf::rename(path, &name)?;
        let about = About {
            text: f.said(1).into(),
            tags: About::tagged(f.said(2)),
            ..About::read(&to)
        };
        about.write(&to)?;
        self.template_follow(&was, Some(&name));
        self.status = said!("{name} saved", name);
        self.stock_changed(Some(to));
        Ok(true)
    }
    /// New projects still begin with it under its new name, or are empty again.
    fn template_follow(&mut self, was: &str, now: Option<&str>) {
        let own = &mut self.shelf.settings.template;
        if own.as_deref() == Some(was) && now != Some(was) {
            *own = now.map(String::from);
            self.keep_settings();
        }
    }
    /// The name of the template that new projects begin with.
    pub fn template_base(&self) -> Option<&str> {
        self.shelf.settings.template.as_deref()
    }
    fn stock_base(&mut self) -> Result<()> {
        let own = match self.stock.at {
            At::Card(0) => None,
            _ => {
                let t = self.stock.card().context("Choose a template first")?;
                ensure!(t.sketch.is_some(), "{name} cannot be opened", name = t.name);
                Some(t.name.clone())
            }
        };
        self.status = match &own {
            Some(n) => said!("New projects start from {n}", n),
            None => say("New projects start empty").into(),
        };
        self.shelf.settings.template = own;
        self.keep_settings();
        Ok(())
    }
    fn stock_discard(&mut self) -> Result<()> {
        if let At::Usual(k) = self.stock.at {
            ensure!(self.stock.usual(k).is_some(), "New ones are plain already");
            let what = lang::lower(Kind::ALL[k].name());
            self.ask(Ask {
                matter: Matter::Plain(k),
                title: told!("Let every new {what} be plain?", what),
                lines: vec![
                    say("The default goes to the trash on this page, and can be brought back.").into(),
                ],
                choices: vec!["Make them plain", "Cancel"],
                at: 0,
            });
            return Ok(());
        }
        let t = self.stock.card().context("Choose a template first")?;
        let mut lines = vec![say("It goes to the trash on this page, and can be brought back.").into()];
        if self.shelf.settings.template.as_ref() == Some(&t.name) {
            lines.push(say("New projects start from it now. They will be empty again.").into());
        }
        let ask = Ask {
            title: told!("Delete {name}?", name = t.name),
            matter: Matter::Discard(t.path.clone()),
            lines,
            choices: vec!["Delete", "Cancel"],
            at: 0,
        };
        self.ask(ask);
        Ok(())
    }
    pub(super) fn discard_answer(&mut self, path: &Path, n: usize) -> Result<()> {
        if n != 0 {
            self.status = say("Cancelled").into();
            return Ok(());
        }
        shelf::discard(path)?;
        let name = stem(path);
        self.template_follow(&name, None);
        self.status = said!("{name} is in the trash", name);
        self.stock_changed(None);
        Ok(())
    }
    pub(super) fn plain_answer(&mut self, k: usize, n: usize) -> Result<()> {
        let kind = *Kind::ALL.get(k).context("Choose a kind first")?;
        if n != 0 {
            self.status = say("Cancelled").into();
            return Ok(());
        }
        shelf::discard_usual(&self.place("Templates")?, kind)?;
        self.status = said!("Every new {kind} is plain now", kind = lang::lower(kind.name()));
        self.stock_changed(None);
        Ok(())
    }
    pub(super) fn trash_answer(&mut self, n: usize) -> Result<()> {
        if n != 0 {
            self.status = say("Cancelled").into();
            return Ok(());
        }
        let n = shelf::empty(&self.place("Templates")?)?;
        self.status = said!("{what} deleted for good", what = arrange::count(n, "template"));
        self.stock_changed(None);
        Ok(())
    }

    // ------------------------------------------------- saving and beginning

    /// Ask what a template of this project keeps.
    pub fn template_ask(&mut self) -> Result<()> {
        ensure!(!self.busy(), "Wait for the current file to finish");
        let keep = self.shelf.settings.keep;
        let mut items = vec![
            Item::text("Name", plain(&self.title), "", shelf::MAX_NAME),
            Item::text(
                "What it is for",
                String::new(),
                "A few words",
                shelf::MAX_TEXT,
            ),
            Item::text("Tags", String::new(), "Words with commas between them", 400),
        ];
        items.extend(keeps(keep));
        let told = "Devices, routing, colours and scenes are always kept. Channels and names of \
                    this machine’s ports are not.";
        self.dialog(
            Dialog::new(Purpose::Template, "Save as template", items, "Save")
                .told(vec![say(told).into()]),
        );
        Ok(())
    }
    pub(super) fn template_done(&mut self, f: &mut Dialog) -> Result<bool> {
        ensure!(!f.said(0).is_empty(), "Type a name first");
        let name = plain(f.said(0));
        let path = self.place("Templates")?.join(format!("{name}.tcs"));
        if path.symlink_metadata().is_ok() && !f.sure {
            f.note = told!("There is a template {name}. Enter again puts this in its place, and the old one in the trash.", name);
            f.sure = true;
            return Ok(false);
        }
        let keep = kept(f, 3);
        self.shelf.settings.keep = keep;
        self.keep_settings();
        let about = About {
            text: f.said(1).into(),
            tags: About::tagged(f.said(2)),
            ..About::default()
        };
        self.template_write(&path, about, keep)?;
        Ok(true)
    }
    /// Keep the project under this name, with everything that is in it.
    #[cfg(test)]
    pub(super) fn template_save(&mut self, name: &str) -> Result<()> {
        ensure!(!name.is_empty(), "Type a name first");
        let path = self.place("Templates")?;
        let path = path.join(format!("{}.tcs", plain(name)));
        self.template_write(&path, About::default(), Keep::ALL)
    }
    fn template_write(&mut self, path: &Path, mut about: About, keep: Keep) -> Result<()> {
        ensure!(!self.busy(), "Wait for the current file to finish");
        self.hosted_flush();
        let mut s = self.now.session.clone();
        s.thin(keep)?;
        about.ports = self.uproot(&mut s);
        // One that is there already is not lost.
        if path.symlink_metadata().is_ok() {
            shelf::discard(path)?;
        }
        s.save(path, false)?;
        about.write(path)?;
        self.status = said!("Template {stem} saved", stem = stem(path));
        self.stock_changed(Some(path.into()));
        Ok(())
    }
    /// A new project that begins like a template. The template stays as it is.
    pub(super) fn template_open(&mut self, name: &str) -> Result<()> {
        let all = self.templates();
        let (_, path) = all
            .iter()
            .find(|t| t.0 == name)
            .with_context(|| told!("There is no template {name}", name = own(name)))?;
        self.template_start(&path.clone())
    }
    fn template_start(&mut self, path: &Path) -> Result<()> {
        let mut s = Session::open(path)?;
        let lost = self.replant(&mut s, &About::read(path).ports);
        self.tab_open(Self::from_session(s, say("Untitled").into()))?;
        self.status = said!("New project from {stem}", stem = stem(path));
        if !lost.is_empty() {
            let lost = lost.join(", ");
            self.status += &told!("   •   Not connected, as this machine has no {lost}", lost);
        }
        Ok(())
    }
}
/// The switches for what is kept.
pub(super) fn keeps(keep: Keep) -> [Item; 3] {
    [
        Item::switch(
            "Note clips",
            keep.clips,
            "Notes in the arrangement and the launcher",
        ),
        Item::switch("Audio clips", keep.audio, "Recordings and samples in clips"),
        Item::switch(
            "Automation",
            keep.automation,
            "Automation curves of tracks, clips and buses",
        ),
    ]
}
pub(super) fn kept(f: &Dialog, first: usize) -> Keep {
    Keep {
        clips: f.on(first),
        audio: f.on(first + 1),
        automation: f.on(first + 2),
    }
}

#[cfg(test)]
#[path = "templates/tests.rs"]
mod tests;
