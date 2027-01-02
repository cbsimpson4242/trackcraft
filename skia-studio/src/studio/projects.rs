// SPDX-License-Identifier: GPL-3.0-or-later
//! Several open projects, one of them on show. The one on show is the
//! `Studio` everything else works with. The others lie here whole, with their
//! undo history, selection and view, but without any device, plug-in process
//! or decoded audio. What belongs to the program rather than to a project
//! moves along to whichever is shown: shortcuts, the library, audio devices,
//! controllers and everything that was copied.
//!
//! Also here: recent projects, templates, snapshots of unsaved work, notes
//! about a project, and self-contained copies that are read back to check them.
use super::{
    arrange::{count, Copied},
    entry::{Ask, Matter, What},
    lists::Scope,
    *,
};
use crate::bridge::Tool;
use std::{
    fs,
    sync::{
        atomic::{AtomicU64, Ordering::Relaxed},
        Arc, Mutex,
    },
};

#[path = "projects/rate.rs"]
mod rate;

pub const MOST_TABS: usize = 16;
const RECENT: usize = 20;
/// Recent projects that have a row on the project page.
const SHOWN: usize = 5;
/// Snapshots kept of one project, and the room they may take together.
pub(super) const VERSIONS: usize = 24;
const VERSION_BYTES: u64 = 4 << 30;
/// The latest snapshots are kept as they come. Older ones lie this far apart.
const LATEST: usize = 4;
const APART: u64 = 300;

/// Parts of the row of tabs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Tab(usize),
    Close(usize),
    New,
    Recent,
}
/// One tab as it is drawn.
pub struct Label {
    pub title: String,
    pub dirty: bool,
    pub shown: bool,
}
enum Slot {
    /// The project on show.
    Here,
    Open(Box<Studio>),
    /// Not read yet. Projects of the last session start like this.
    File(PathBuf),
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Latest first.
    pub recent: Vec<PathBuf>,
    /// Projects that were open when the program was closed.
    open: Vec<PathBuf>,
    shown: usize,
    /// Open those again on the next start.
    pub reopen: bool,
    /// Template of new projects, by name.
    pub template: Option<String>,
    /// How takes are recorded and kept.
    pub(super) record: record::Settings,
    /// How bounces are made, and where files and recordings go.
    pub(super) bounce: bounce::Settings,
    /// Files for other programs.
    pub(super) outgoing: outgoing::Wishes,
    /// How clips are split into stems.
    pub(super) stems: stems::Settings,
    /// Names and tags of exported files.
    pub(super) export: mastering::Files,
    /// Folders with projects, once others than the usual one were chosen.
    pub(super) folders: Option<Vec<PathBuf>>,
    /// Projects at the top of the start page, and those off its list.
    pub(super) pinned: Vec<PathBuf>,
    pub(super) hidden: Vec<PathBuf>,
    pub(super) order: session::catalog::Order,
    /// Begin with a new project in place of the start page.
    pub(super) no_start: bool,
    /// What the last template kept.
    pub(super) keep: session::piece::Keep,
}
impl Settings {
    fn load(path: &Path) -> Result<Self> {
        ensure!(path.metadata()?.len() < 8 << 20, "File too large");
        let mut s: Self = serde_json::from_slice(&fs::read(path)?)?;
        s.recent.retain(|p| p.is_absolute());
        s.recent.truncate(RECENT);
        s.open.retain(|p| p.is_absolute());
        s.open.truncate(MOST_TABS);
        for list in [&mut s.pinned, &mut s.hidden] {
            list.retain(|p| p.is_absolute());
        }
        if let Some(all) = &mut s.folders {
            all.retain(|p| p.is_absolute());
            all.truncate(start::MAX_FOLDERS);
        }
        Ok(s)
    }
}

struct Backup {
    /// The project it is of, and what is noted about its unsaved work.
    of: (u64, Result<recovery::Lost>),
    work: std::thread::JoinHandle<Result<()>>,
}
pub struct Shelf {
    slots: Vec<Slot>,
    pub at: usize,
    /// Copied from the arrangement, with the project it is from.
    pub(super) copied: Option<(u64, Copied)>,
    pub settings: Settings,
    /// Where the settings are kept. None keeps them in memory, as tests do.
    config: Option<PathBuf>,
    /// Folder for templates and snapshots, in place of the music folder.
    pub(super) root: Option<PathBuf>,
    /// While somebody on the network has something done. Defaults of the user
    /// are files, and may have plug-ins in them, so they are left alone.
    pub(super) guest: bool,
    /// Files of closed tabs, latest last.
    closed: Vec<PathBuf>,
    /// A tab that is dragged, and where the pointer went down.
    grab: Option<(usize, f32, bool)>,
    /// The tab whose project is being worked on in another.
    lifted: usize,
    /// What checking a self-contained copy has found.
    report: Option<Arc<Mutex<Option<String>>>>,
    /// Snapshots of projects that went out of sight, still being written.
    backups: Vec<Backup>,
    /// Notes and templates are shown in place of the session page.
    pub page: bool,
    /// Size of the last file written or read, for the page.
    pub size: Option<u64>,
}
impl Default for Shelf {
    fn default() -> Self {
        Self {
            slots: vec![Slot::Here],
            at: 0,
            copied: None,
            settings: Settings::default(),
            config: None,
            root: None,
            guest: false,
            closed: vec![],
            grab: None,
            lifted: 0,
            report: None,
            backups: vec![],
            page: false,
            size: None,
        }
    }
}
/// Tells the projects of this session apart.
pub(super) fn new_key() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Relaxed)
}
pub(super) fn stem(path: &Path) -> String {
    let name = path.file_stem().unwrap_or_default();
    name.to_string_lossy().into_owned()
}
pub(super) fn bytes(n: u64) -> String {
    match n {
        n if n >= 1 << 30 => told!("{what:.2} GB", what = n as f64 / (1u64 << 30) as f64),
        n if n >= 1 << 20 => told!("{what:.1} MB", what = n as f64 / (1 << 20) as f64),
        n => told!("{size} kB", size = n.div_ceil(1024)),
    }
}
pub fn ago(at: SystemTime) -> String {
    let secs = SystemTime::now().duration_since(at).unwrap_or_default();
    match secs.as_secs() {
        0..=59 => say("just now").into(),
        s @ 60..=3599 => told!("{number} min ago", number = s / 60),
        s @ 3600..=86_399 => told!("{number} h ago", number = s / 3600),
        s => told!("{count} ago", count = count((s / 86_400) as usize, "day")),
    }
}
/// The title of a project whose file name carries the time it was saved.
pub(super) fn unstamped(name: &str) -> &str {
    // Copies are saved as "Name-1700000000".
    match name.rsplit_once('-') {
        Some((title, n))
            if !title.is_empty() && n.len() >= 9 && n.bytes().all(|b| b.is_ascii_digit()) =>
        {
            title
        }
        _ => name,
    }
}
/// A project's name as part of a file name.
pub(super) fn plain(title: &str) -> String {
    let ok = |c: char| c.is_alphanumeric() || " -_.()".contains(c);
    let s: String = title.chars().filter(|c| ok(*c)).take(60).collect();
    match s.trim().trim_start_matches('.') {
        "" => say("Untitled").into(),
        s => s.into(),
    }
}
/// The project a snapshot is of: "Skia-1700000000-Name.tcs".
fn version_of(path: &Path) -> Option<(u64, String)> {
    let name = stem(path);
    let rest = name.strip_prefix("Skia-")?;
    let (time, title) = rest.split_once('-').unwrap_or((rest, ""));
    Some((time.parse().ok()?, title.to_string()))
}
pub struct Version {
    pub path: PathBuf,
    pub title: String,
    pub time: SystemTime,
    pub bytes: u64,
}

impl Studio {
    // --------------------------------------------------------------- tabs

    pub fn tabs(&self) -> Vec<Label> {
        let one = |(i, s): (usize, &Slot)| match s {
            Slot::Here => Label {
                title: self.title.clone(),
                dirty: self.dirty(),
                shown: i == self.shelf.at,
            },
            Slot::Open(a) => Label {
                title: a.title.clone(),
                dirty: a.dirty(),
                shown: false,
            },
            Slot::File(p) => Label {
                title: stem(p),
                dirty: false,
                shown: false,
            },
        };
        self.shelf.slots.iter().enumerate().map(one).collect()
    }
    pub fn tab_count(&self) -> usize {
        self.shelf.slots.len()
    }
    /// Stop everything that needs a device or a process of its own.
    fn leave(&mut self) -> Result<()> {
        ensure!(!self.live.running, "Stop the performance first");
        ensure!(!self.capturing(), "Stop recording first");
        ensure!(
            self.bounce.is_none()
                && !self.mastering_busy()
                && self.mix.pending.is_none()
                && !self.writes(),
            "Wait for the current work to finish"
        );
        self.browser_leave();
        self.release()?;
        self.finish_write();
        self.envelope.mode = 0;
        // A control that is being learned was meant for this project.
        self.control_cancel_learn();
        self.pause()?;
        self.hand_close();
        self.elastic.active = false;
        self.sway.assign = false;
        self.peaks.iter_mut().for_each(|p| *p = 0.);
        self.master_peak = 0.;
        Ok(())
    }
    /// The tab of a project by its file, or by its name if it has none.
    pub(super) fn tab_of(&self, file: Option<&Path>, title: &str) -> Option<usize> {
        let same = |f: Option<&Path>, t: &str| match file {
            Some(_) => f == file,
            None => f.is_none() && t == title,
        };
        let mut slots = self.shelf.slots.iter();
        slots.position(|s| match s {
            Slot::Here => same(self.file.as_deref(), &self.title),
            Slot::Open(a) => same(a.file.as_deref(), &a.title),
            Slot::File(p) => file == Some(p),
        })
    }
    /// The file belongs to a project in another tab.
    pub(super) fn open_elsewhere(&self, path: &Path) -> bool {
        self.shelf.slots.iter().any(|s| match s {
            Slot::Here => false,
            Slot::Open(a) => a.file.as_deref() == Some(path),
            Slot::File(p) => p == path,
        })
    }
    /// Close other tabs of the same file that hold nothing of their own.
    pub(super) fn drop_twins(&mut self) {
        let Some(file) = self.file.clone() else {
            return;
        };
        let twin = |s: &Slot| match s {
            Slot::Here => false,
            Slot::Open(a) => a.file.as_ref() == Some(&file) && !a.dirty(),
            Slot::File(p) => *p == file,
        };
        while let Some(k) = self.shelf.slots.iter().position(twin) {
            self.shelf.slots.remove(k);
            self.shelf.at -= usize::from(k < self.shelf.at);
        }
        self.note_open();
    }
    /// Let go of whatever can be made again.
    fn rest(&mut self) {
        self.hosted_rest();
        self.hits = vec![];
        self.hover = None;
        self.panel.tools.clear();
        self.wave.rest();
        self.viewer.rest();
        self.patch.rest();
        self.nest.rest();
        self.desk = Default::default();
        for t in &self.now.session.tracks {
            t.rest();
        }
        self.undo.rest();
        self.redo.rest();
    }
    /// Hand over what belongs to the program and not to one project.
    pub(super) fn pass_to(&mut self, next: &mut Self) {
        self.windows_pass(next);
        next.shelf = std::mem::take(&mut self.shelf);
        next.front = std::mem::take(&mut self.front);
        next.front.moved_on();
        next.stock = std::mem::take(&mut self.stock);
        next.stock.moved_on();
        next.browser = std::mem::take(&mut self.browser);
        // Ports stay open, with everything that has been learned for all
        // projects. The mappings of a project are in the project.
        next.control = std::mem::take(&mut self.control);
        next.control.moved_on();
        next.sync = std::mem::take(&mut self.sync);
        // Imports and exports go on, whichever project is on show.
        next.exchange = std::mem::take(&mut self.exchange);
        next.exchange.leave();
        next.tape = std::mem::take(&mut self.tape);
        next.tape.moved_on();
        next.printer = std::mem::take(&mut self.printer);
        next.printer.page = false;
        next.desk = std::mem::take(&mut self.desk);
        self.engine.pass_on(&mut next.engine);
        next.wires = std::mem::take(&mut self.wires);
        next.wires.moved_on();
        next.desk.palette = None;
        next.desk.editor = None;
        next.desk.comment = None;
        next.desk.board = None;
        next.desk.bench = None;
        self.phones.pass_on(&mut next.phones);
        next.out = std::mem::take(&mut self.out);
        next.out.page = false;
        next.desk.help.manual = None;
        next.panel.io = self.panel.io.clone();
        // A device that follows the project is asked again for another rate.
        let paced = next.now.session.chosen == self.now.session.chosen;
        next.panel.output_rate = self.panel.output_rate.filter(|_| paced);
        next.panel.listen = self.panel.listen;
        next.midi.take_over(&mut self.midi);
        next.hands.take_over(&self.hands);
        next.arrange.strands.take_over(&self.arrange.strands);
        next.sway.wheels = std::mem::take(&mut self.sway.wheels);
        next.prefs = std::mem::take(&mut self.prefs);
        next.playing = std::mem::take(&mut self.playing);
        next.access = std::mem::take(&mut self.access);
        next.touch = std::mem::take(&mut self.touch);
        // What was on show has a view of its own by now.
        self.keep.settled = true;
        next.settle_prefs(false);
        next.live.clipboard = self.live.clipboard.take();
        next.sound.copied = self.sound.copied.take();
        next.modular.copied = self.modular.copied.take();
        next.patch.take_copied(&mut self.patch);
        next.closing = self.closing;
    }
    /// Show a project in place of this one, which is kept in its tab.
    fn swap(&mut self, mut next: Self) {
        self.hosted_flush();
        self.pass_to(&mut next);
        let mut old = std::mem::replace(self, next);
        self.back_up(&mut old);
        old.rest();
        let at = self.shelf.at;
        self.shelf.slots[at] = Slot::Open(Box::new(old));
    }
    pub fn tab_show(&mut self, k: usize) -> Result<()> {
        ensure!(k < self.shelf.slots.len(), "This tab is gone");
        if k == self.shelf.at {
            return Ok(());
        }
        // A file is read first, so a damaged one changes nothing.
        let next = match &self.shelf.slots[k] {
            Slot::File(p) => {
                let p = p.clone();
                let next = Self::new(Some(&p));
                if next.is_err() {
                    self.shelf.slots.remove(k);
                    self.shelf.at -= usize::from(k < self.shelf.at);
                }
                Some(next.with_context(|| told!("{what} was not opened", what = p.display()))?)
            }
            _ => None,
        };
        self.leave()?;
        let slot = std::mem::replace(&mut self.shelf.slots[k], Slot::Here);
        let next = match (next, slot) {
            (Some(next), _) => next,
            (None, Slot::Open(next)) => *next,
            _ => bail!("This tab is gone"),
        };
        self.swap(next);
        self.shelf.at = k;
        self.arrive();
        self.status = said!("{title}   •   Space to play", title = self.title);
        Ok(())
    }
    /// The project now on show has been away, or is new.
    fn arrive(&mut self) {
        self.windows_arrive();
        self.tidy();
        self.arrange_refresh();
        self.meter_time = Instant::now();
        self.shelf.page &= self.tab == Tab::Tools(0);
        self.note_open();
    }
    pub fn tab_step(&mut self, d: i32) -> Result<()> {
        let n = self.shelf.slots.len();
        ensure!(n > 1, "No other project is open");
        self.tab_show((self.shelf.at as i32 + d).rem_euclid(n as i32) as usize)
    }
    /// Move the tab on show among the others.
    pub fn tab_carry(&mut self, d: i32) -> Result<()> {
        let to = self.shelf.at as i32 + d;
        ensure!(
            (0..self.shelf.slots.len() as i32).contains(&to),
            "Already at the end"
        );
        self.tab_place(to as usize);
        Ok(())
    }
    fn tab_place(&mut self, to: usize) {
        let s = &mut self.shelf;
        let slot = s.slots.remove(s.at);
        s.slots.insert(to, slot);
        s.at = to;
        self.note_open();
    }
    /// Nothing was done here that would be lost, and nothing is on its way.
    fn untouched(&self) -> bool {
        !self.dirty()
            && self.file.is_none()
            && self.undo.is_empty()
            && self.redo.is_empty()
            && !self.exchange.holds(self.key)
    }
    /// Another project can be opened.
    pub(super) fn tab_room(&self) -> Result<()> {
        ensure!(
            self.untouched() || self.shelf.slots.len() < MOST_TABS,
            "Up to {MOST_TABS} projects can be open. Close one first",
            MOST_TABS);
        Ok(())
    }
    /// An open project, on show or not.
    pub(super) fn project_of(&self, key: u64) -> Option<&Self> {
        let kept = self.shelf.slots.iter().find_map(|s| match s {
            Slot::Open(a) if a.key == key => Some(&**a),
            _ => None,
        });
        kept.or_else(|| (self.key == key).then_some(self))
    }
    /// Take a project that is not on show out of its tab, to work on it.
    /// `return_tab` has to follow.
    pub(super) fn lift_tab(&mut self, key: u64) -> Option<Box<Self>> {
        let slots = &mut self.shelf.slots;
        let mine = |s: &Slot| matches!(s, Slot::Open(a) if a.key == key);
        let k = slots.iter().position(mine)?;
        self.shelf.lifted = k;
        match std::mem::replace(&mut slots[k], Slot::Here) {
            Slot::Open(a) => Some(a),
            _ => None,
        }
    }
    pub(super) fn return_tab(&mut self, mut a: Box<Self>) {
        self.back_up(&mut a);
        a.rest();
        let k = self.shelf.lifted;
        self.shelf.slots[k] = Slot::Open(a);
    }
    /// Show another project: in a tab of its own, or here if this one is new.
    pub(super) fn tab_open(&mut self, next: Self) -> Result<()> {
        if self.untouched() {
            self.leave()?;
            let mut next = next;
            self.pass_to(&mut next);
            next.layout = self.layout.clone();
            next.panel.dock = self.panel.dock;
            *self = next;
        } else {
            self.tab_room()?;
            self.leave()?;
            let mut next = next;
            next.layout = self.layout.clone();
            next.panel.dock = self.panel.dock;
            let at = self.shelf.at + 1;
            self.shelf.slots.insert(at, Slot::Here);
            self.swap(next);
            self.shelf.at = at;
        }
        self.arrive();
        Ok(())
    }
    /// Show the tab that a project file is open in. False if there is none.
    pub(super) fn show_open(&mut self, path: &Path) -> Result<bool> {
        let path = fs::canonicalize(path).with_context(|| told!("No file {path}", path = path.display()))?;
        let same = |s: &Slot| match s {
            Slot::Here => self.file.as_ref() == Some(&path),
            Slot::Open(a) => a.file.as_ref() == Some(&path),
            Slot::File(p) => *p == path,
        };
        if let Some(k) = self.shelf.slots.iter().position(same) {
            self.tab_show(k)?;
            self.status = said!("{title} is open already", title = self.title);
            return Ok(true);
        }
        Ok(false)
    }
    /// Open a project file, or show the tab it is open in.
    pub fn open_project(&mut self, path: &Path) -> Result<()> {
        if self.show_open(path)? {
            return Ok(());
        }
        let next = Self::new(Some(path))?;
        self.show_read(next, path)
    }
    /// Show a project that was read from its file.
    pub(super) fn show_read(&mut self, mut next: Self, path: &Path) -> Result<()> {
        let path = fs::canonicalize(path)?;
        let now = session::saving::Stamp::of(&path);
        next.keep.disk = next.keep.disk.or(now);
        next.title = unstamped(&stem(&path)).to_string();
        next.file = Some(path.clone());
        self.tab_open(next)?;
        self.shelf.size = path.metadata().ok().map(|m| m.len());
        self.remember(&path);
        self.status = said!("Opened {path}", path = path.display());
        Ok(())
    }
    /// Close a tab. One with changes asks first.
    pub fn tab_close(&mut self, k: usize) -> Result<()> {
        let tab = self.tabs().swap_remove(k.min(self.tab_count() - 1));
        if k == self.shelf.at {
            ensure!(!self.live.running, "Stop the performance first");
            ensure!(!self.capturing(), "Stop recording first");
        }
        if tab.dirty {
            let lines = vec![match self.tab_file(k) {
                Some(p) => told!("It has changes that are not in {what} yet.", what = saving::short(&p)),
                None => say("It has never been saved.").to_string(),
            }];
            self.ask(Ask {
                matter: Matter::Close(k),
                title: told!("Close {title}?", title = tab.title),
                lines,
                choices: vec!["Save", "Discard changes", "Cancel"],
                at: 0,
            });
            return Ok(());
        }
        self.tab_drop(k)
    }
    fn tab_file(&self, k: usize) -> Option<PathBuf> {
        match self.shelf.slots.get(k)? {
            Slot::Here => self.file.clone(),
            Slot::Open(a) => a.file.clone(),
            Slot::File(p) => Some(p.clone()),
        }
    }
    fn tab_drop(&mut self, k: usize) -> Result<()> {
        ensure!(k < self.shelf.slots.len(), "This tab is gone");
        let key = match &self.shelf.slots[k] {
            Slot::Here => Some(self.key),
            Slot::Open(a) => Some(a.key),
            Slot::File(_) => None,
        };
        if k == self.shelf.at {
            self.leave()?;
        }
        if let Some(key) = key {
            self.exchange_orphan(key);
            self.journal_forget(key);
        }
        if k == self.shelf.at {
            if self.shelf.slots.len() == 1 {
                // There is always a project. The last one makes room for a new.
                if let Some(p) = self.file.take() {
                    self.shelf.closed.push(p);
                }
                let mut next = Self::from_session(Session::default(), say("Untitled").into());
                self.pass_to(&mut next);
                next.layout = self.layout.clone();
                next.panel.dock = self.panel.dock;
                *self = next;
                self.arrive();
                self.status = say("Closed. This is a new project").into();
                return Ok(());
            }
            let near = if k + 1 < self.shelf.slots.len() {
                k + 1
            } else {
                k - 1
            };
            self.tab_show(near)?;
        }
        let gone = match self.shelf.slots.remove(k) {
            Slot::Open(a) => a.file.clone(),
            Slot::File(p) => Some(p),
            Slot::Here => None,
        };
        self.shelf.at -= usize::from(k < self.shelf.at);
        self.shelf.closed.extend(gone);
        self.note_open();
        self.status = say("Project closed").into();
        Ok(())
    }
    pub(super) fn close_answer(&mut self, k: usize, n: usize) -> Result<()> {
        match n {
            0 => {
                self.tab_show(k)?;
                self.save()?;
                self.leaving = true;
                Ok(())
            }
            1 => {
                // Marked as saved, so nothing asks again.
                match &mut self.shelf.slots[k] {
                    Slot::Here => self.saved = self.now.id,
                    Slot::Open(a) => a.saved = a.now.id,
                    Slot::File(_) => {}
                }
                if self.closing {
                    return self.quit().map(|_| ());
                }
                self.tab_drop(k)
            }
            _ => {
                self.closing = false;
                self.status = say("Still open").into();
                Ok(())
            }
        }
    }
    /// Open the tab that was closed last.
    pub fn tab_reopen(&mut self) -> Result<()> {
        let path = self
            .shelf
            .closed
            .pop()
            .context("No closed project with a file")?;
        self.open_project(&path)
    }
    /// The window is about to close. True once nothing would be lost.
    pub fn quit(&mut self) -> Result<bool> {
        self.browser_leave();
        self.release()?;
        self.closing = false;
        ensure!(
            !self.live.running,
            "Press Space to finish the performance before closing"
        );
        ensure!(!self.capturing(), "Stop recording with R before closing");
        if self.master_rolling() {
            self.pause()?;
        }
        self.master_file()?;
        if self.busy() || self.master_ending() {
            // Everything in the background ends by itself.
            self.quit_soon();
            return Ok(false);
        }
        if let Some(k) = self.tabs().iter().position(|t| t.dirty) {
            self.tab_close(k)?;
            self.closing = true;
            return Ok(false);
        }
        // Nothing is unsaved by now, so a failed snapshot loses no work.
        let _ = self.backups_tick(true);
        self.exchange_quit();
        self.journal_close();
        self.note_open();
        self.windows_keep();
        self.done = true;
        Ok(true)
    }
    /// The system wants the program to end, and nobody may be there to answer.
    /// Unsaved work gets a snapshot, and the next start offers it as after a
    /// crash. True once nothing is being written any more.
    pub fn stop(&mut self) -> Result<bool> {
        self.release()?;
        if self.writes() || self.panel.recovery.is_some() {
            return Ok(false);
        }
        self.backups_tick(true)?;
        let mut open = std::mem::take(&mut self.shelf.slots);
        let mut kept = Ok(self.dirty() || self.capturing());
        if self.dirty() && !self.panel.is_copied(self.now.id) {
            kept = self.snapshot_now().map(|()| true);
        }
        for s in &mut open {
            if let Slot::Open(old) = s {
                self.back_up_always(old);
                kept = kept.map(|k| k || old.dirty());
            }
        }
        self.shelf.slots = open;
        let kept = self.backups_tick(true).and(kept)?;
        self.exchange_quit();
        if !kept {
            self.journal_close();
        }
        self.note_open();
        Ok(true)
    }
    /// Everything is settled and the window can go.
    pub fn finished(&self) -> bool {
        self.done
    }
    /// A save that a closing tab was waiting for, and other quiet work.
    pub(super) fn projects_tick(&mut self) -> Result<()> {
        for s in &mut self.shelf.slots {
            if let Slot::Open(a) = s {
                // A snapshot that was being written when the tab went away.
                if a.panel.recovery.as_ref().is_some_and(|w| w.is_finished()) {
                    let _ = a.panel.recovery.take().unwrap().join();
                }
            }
        }
        self.backups_tick(false)?;
        if self.writes() || self.leaving && self.save_waits() {
            return Ok(());
        }
        if let Some(r) = self.shelf.report.take() {
            let text = r.lock().ok().and_then(|mut r| r.take());
            if let Some(text) = text {
                self.status = text.into();
            }
        }
        if std::mem::take(&mut self.leaving) {
            if self.dirty() {
                self.closing = false;
            } else if self.closing {
                self.quit()?;
            } else {
                self.tab_drop(self.shelf.at)?;
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------ pointer

    pub(super) fn tab_press(&mut self, part: Part, x: f32) -> Result<()> {
        match part {
            Part::Tab(k) => {
                self.tab_show(k)?;
                self.shelf.grab = Some((k, x, false));
                Ok(())
            }
            Part::Close(k) => self.tab_close(k),
            Part::New => self.new_session(),
            Part::Recent => self.show_list(Scope::Recent),
        }
    }
    /// Drag the tab on show past its neighbours.
    pub(super) fn tab_motion(&mut self, x: f32, y: f32) -> bool {
        let Some((_, from, moved)) = self.shelf.grab else {
            return false;
        };
        if !moved && (x - from).abs() < 6. {
            return true;
        }
        self.shelf.grab = Some((self.shelf.at, from, true));
        let over = self.hits.iter().find_map(|h| match h.action {
            Action::Project(Part::Tab(k)) if x >= h.x && x < h.x + h.w => Some((k, *h)),
            _ => None,
        });
        let _ = y;
        if let Some((k, h)) = over.filter(|(k, _)| *k != self.shelf.at) {
            // Past the middle, so that tabs of any width do not flicker.
            let past = if k > self.shelf.at {
                x > h.x + h.w / 2.
            } else {
                x < h.x + h.w / 2.
            };
            if past {
                self.tab_place(k);
                // Until the next frame the old places would send it back.
                self.hits
                    .retain(|h| !matches!(h.action, Action::Project(_)));
            }
        }
        true
    }
    pub(super) fn tab_release(&mut self) {
        self.shelf.grab = None;
    }

    // ----------------------------------------------------- files and lists

    /// Read the settings of the program, and open the projects of the last
    /// session again if that is wanted. Only the program itself calls this, so
    /// tests never touch a real settings folder.
    pub fn open_shelf(&mut self, config: Option<PathBuf>, fresh: bool) {
        let Some(path) = config else { return };
        match Settings::load(&path) {
            Ok(s) => self.shelf.settings = s,
            Err(_) if !path.exists() => {}
            Err(e) => {
                // Kept as it is, for whoever wants to repair it.
                self.status = said!("{path} unreadable: {e:#}", path = path.display(), e);
                return;
            }
        }
        self.shelf.config = Some(path);
        self.takes_left();
        let s = &self.shelf.settings;
        if s.reopen && !s.open.is_empty() {
            let there = s.open.iter().filter(|p| p.is_file()).cloned();
            let files: Vec<PathBuf> = there.collect();
            let shown = s.open.get(s.shown).cloned();
            if files.is_empty() {
                return;
            }
            let last = files.iter().position(|p| Some(p) == shown.as_ref());
            self.shelf.slots.extend(files.into_iter().map(Slot::File));
            if fresh {
                // The demo song makes room for them.
                let k = 1 + last.unwrap_or(0);
                let done = self.tab_show(k).and_then(|()| self.tab_drop(0));
                match done {
                    Ok(()) => self.status = say("Opened the projects of the last session").into(),
                    Err(e) => self.status = said!("{e:#}", e),
                }
            }
        } else if let (true, Some(name)) = (fresh, s.template.clone()) {
            if let Err(e) = self.template_open(&name) {
                self.status = said!("{e:#}", e);
            }
            self.start_first();
        } else if fresh {
            self.start_first();
        }
    }
    pub(super) fn keep_settings(&mut self) {
        let Some(path) = &self.shelf.config else {
            return;
        };
        let write = || -> Result<()> {
            fs::create_dir_all(path.parent().context("Missing settings folder")?)?;
            session::swap_file(path, |file| {
                Ok(serde_json::to_writer_pretty(file, &self.shelf.settings)?)
            })
        };
        if let Err(e) = write() {
            self.status = said!("Settings not saved: {e:#}", e);
        }
    }
    /// Remember which files are open.
    fn note_open(&mut self) {
        let file = |s: &Slot| match s {
            Slot::Here => self.file.clone(),
            Slot::Open(a) => a.file.clone(),
            Slot::File(p) => Some(p.clone()),
        };
        let open: Vec<PathBuf> = self.shelf.slots.iter().filter_map(file).collect();
        let shown = open.iter().position(|p| Some(p) == self.file.as_ref());
        let s = &mut self.shelf.settings;
        let shown = shown.unwrap_or(0);
        if (&s.open, s.shown) != (&open, shown) {
            (s.open, s.shown) = (open, shown);
            self.keep_settings();
        }
    }
    pub(super) fn remember(&mut self, path: &Path) {
        let s = &mut self.shelf.settings;
        s.recent.retain(|p| p != path);
        s.recent.insert(0, path.into());
        s.recent.truncate(RECENT);
        s.hidden.retain(|p| p != path);
        self.keep_settings();
        self.note_open();
    }
    /// A new file for a copy of this project, named after it and the time.
    pub(super) fn next_file(&self) -> Result<PathBuf> {
        let dir = self.place("Skia")?;
        let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
        let title = plain(unstamped(&self.title));
        let name = |n: u64| dir.join(format!("{title}-{n}.tcs"));
        let free = (now..now + 1000).map(name).find(|p| !p.exists());
        free.context("No free file name")
    }
    /// A file of this project was written.
    pub(super) fn wrote(&mut self, path: &Path) {
        self.file = Some(path.into());
        self.shelf.size = path.metadata().ok().map(|m| m.len());
        self.remember(path);
    }
    pub fn toggle_reopen(&mut self) -> Result<()> {
        let s = &mut self.shelf.settings;
        s.reopen = !s.reopen;
        self.status = match s.reopen {
            true => "The next start opens these projects again",
            false => "The next start begins with a new project",
        }
        .into();
        self.keep_settings();
        Ok(())
    }
    /// A folder of the program: below the music folder, or where a test says.
    pub(super) fn place(&self, name: &str) -> Result<PathBuf> {
        match &self.shelf.root {
            Some(root) => {
                let dir = root.join(name);
                fs::create_dir_all(&dir)?;
                Ok(dir)
            }
            None => folder(name),
        }
    }

    // ---------------------------------------------------------- templates

    pub(super) fn templates(&self) -> Vec<(String, PathBuf)> {
        let files = self.place("Templates").and_then(|d| Ok(fs::read_dir(d)?));
        let mut out: Vec<_> = files
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("tcs")))
            .map(|p| (stem(&p), p))
            .collect();
        out.sort_by_cached_key(|t| lang::order(&t.0));
        out
    }
    /// Which template new projects begin with: the next one, or none.
    pub(super) fn template_step(&mut self, d: i32) -> Result<()> {
        let all = self.templates();
        ensure!(!all.is_empty(), "Save a template first");
        let now = self.shelf.settings.template.as_ref();
        let at = now
            .and_then(|n| all.iter().position(|t| t.0 == *n))
            .map_or(0, |i| i + 1);
        let next = (at as i32 + d).rem_euclid(all.len() as i32 + 1) as usize;
        self.shelf.settings.template = next.checked_sub(1).map(|i| all[i].0.clone());
        self.status = match &self.shelf.settings.template {
            Some(n) => said!("New projects start from {n}", n),
            None => say("New projects start empty").into(),
        };
        self.keep_settings();
        Ok(())
    }

    // ---------------------------------------------------------- snapshots

    /// Snapshots of unsaved work, latest first.
    pub(super) fn versions(&self) -> Vec<Version> {
        let files = self.place("Recovery").and_then(|d| Ok(fs::read_dir(d)?));
        let mut out: Vec<Version> = files
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let path = e.path();
                let tcs = path.extension()?.eq_ignore_ascii_case("tcs");
                let m = e.metadata().ok().filter(|m| m.is_file() && tcs)?;
                let title = version_of(&path).map_or(stem(&path), |v| v.1);
                Some(Version {
                    title: if title.is_empty() {
                        say("Untitled").into()
                    } else {
                        title
                    },
                    time: m.modified().ok()?,
                    bytes: m.len(),
                    path,
                })
            })
            .collect();
        out.sort_by(|a, b| (b.time, &b.path).cmp(&(a.time, &a.path)));
        out
    }
    /// The file of the next snapshot of this project.
    pub(super) fn next_version(&self) -> Result<PathBuf> {
        self.version_path(&self.title)
    }
    fn version_path(&self, title: &str) -> Result<PathBuf> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let name = format!("Skia-{now}-{}.tcs", plain(title));
        Ok(self.place("Recovery")?.join(name))
    }
    /// Which snapshots of one project to let go: old ones that lie close
    /// together, and the oldest beyond a number and size.
    fn stale(all: &[Version], title: &str) -> Vec<PathBuf> {
        let own = all
            .iter()
            .filter(|v| v.title == title && version_of(&v.path).is_some_and(|x| !x.1.is_empty()));
        let (mut kept, mut size, mut last) = (0, 0, None::<SystemTime>);
        let mut gone = vec![];
        for v in own {
            let near = last
                .is_some_and(|l| l.duration_since(v.time).unwrap_or_default().as_secs() < APART);
            size += v.bytes;
            if kept >= LATEST && near || kept >= VERSIONS || kept > 0 && size > VERSION_BYTES {
                size -= v.bytes;
                gone.push(v.path.clone());
                continue;
            }
            kept += 1;
            last = Some(v.time);
        }
        gone
    }
    /// Once a project has a file, the copies of its earlier work go by the name
    /// of that file, or the start page takes them for work that was lost.
    pub(super) fn copies_named(&mut self) {
        let Some(name) = self.file.as_deref().map(stem).map(|n| plain(&n)) else {
            return;
        };
        for old in std::mem::take(&mut self.keep.copies) {
            let Some((time, title)) = version_of(&old) else {
                continue;
            };
            let new = old.with_file_name(format!("Skia-{time}-{name}.tcs"));
            // One that cannot be renamed stays as it is, which loses nothing.
            if title != name && !new.exists() && fs::rename(&old, &new).is_err() && old.exists() {
                self.keep.copies.push(old);
            }
        }
        self.prune_titled(&name);
    }
    /// Called once a snapshot has been written.
    pub(super) fn prune_versions(&self) {
        self.prune_titled(&self.title);
    }
    /// What is noted about unsaved work whose copy is at `copy`.
    pub(super) fn lost(&self, copy: PathBuf) -> recovery::Lost {
        recovery::Lost {
            copy,
            title: self.title.clone(),
            file: self.file.clone(),
            version: self.keep.disk,
        }
    }
    fn prune_titled(&self, title: &str) {
        for path in Self::stale(&self.versions(), &plain(title)) {
            if self.prefs.journal.holds(&path) {
                continue;
            }
            let _ = fs::remove_file(path);
        }
    }
    /// Write a snapshot now instead of waiting for the timer.
    pub fn snapshot(&mut self) -> Result<()> {
        ensure!(!self.busy(), "Wait for the current file to finish");
        ensure!(!self.capturing(), "Stop recording first");
        self.snapshot_now()?;
        self.status = say("Snapshot written   •   Snapshots lists them all").into();
        Ok(())
    }
    fn snapshot_now(&mut self) -> Result<()> {
        let path = self.next_version()?;
        self.hosted_flush();
        self.now.session.save(&path, true)?;
        self.panel.copied(self.now.id);
        self.keep.copies.push(path.clone());
        self.journal_note(self.key, self.lost(path));
        self.takes_settled(Some(self.key));
        self.prune_versions();
        Ok(())
    }
    /// The timer only looks after the project on show, so unsaved work gets a
    /// snapshot before it goes out of sight.
    fn back_up(&mut self, old: &mut Self) {
        // Tests without a folder of their own never write to the user's.
        let nowhere = cfg!(test) && self.shelf.root.is_none();
        if !nowhere && self.prefs.set.autosave != 0 {
            self.back_up_always(old);
        }
    }
    fn back_up_always(&mut self, old: &mut Self) {
        if !old.dirty() || old.panel.is_copied(old.now.id) {
            return;
        }
        let (title, snapshot) = (old.title.clone(), old.with_splits(old.now.session.clone()));
        let path = self.version_path(&title);
        old.panel.copied(old.now.id);
        let (note, work) = match path {
            Ok(p) => {
                let write = p.clone();
                old.keep.copies.push(p.clone());
                let work = std::thread::spawn(move || snapshot.save(&write, true));
                (Ok(old.lost(p)), work)
            }
            Err(e) => (
                Err(anyhow!("{title}", title)),
                std::thread::spawn(|| Err(e)),
            ),
        };
        self.shelf.backups.push(Backup {
            of: (old.key, note),
            work,
        });
    }
    #[cfg(test)]
    pub(super) fn backing_up(&self) -> bool {
        !self.shelf.backups.is_empty()
    }
    /// Look after the snapshots under way, and wait for them if asked to.
    fn backups_tick(&mut self, wait: bool) -> Result<()> {
        let mut result = Ok(());
        for b in std::mem::take(&mut self.shelf.backups) {
            if !wait && !b.work.is_finished() {
                self.shelf.backups.push(b);
                continue;
            }
            let (key, note) = b.of;
            let title = match &note {
                Ok(l) => l.title.clone(),
                Err(e) => e.to_string(),
            };
            let done = b.work.join();
            if let Err(e) = done.unwrap_or_else(|_| Err(anyhow!("The writer stopped"))) {
                // It is tried again when the project is next shown or left.
                if self.key == key {
                    self.panel.uncopied();
                }
                for s in &mut self.shelf.slots {
                    if let Slot::Open(a) = s {
                        if a.key == key {
                            a.panel.uncopied();
                        }
                    }
                }
                result = Err(e.context(told!("No snapshot of {title}", title)));
            } else {
                // It may have been saved or closed meanwhile.
                let unsaved = self.project_of(key).is_some_and(|a| a.dirty());
                if let (Ok(lost), true) = (note, unsaved) {
                    self.journal_note(key, lost);
                    self.takes_settled(Some(key));
                }
                self.prune_titled(&title);
            }
        }
        result
    }
    /// Open a snapshot beside whatever is open now.
    pub(super) fn restore(&mut self, path: &Path) -> Result<()> {
        let mut next = Self::new(Some(path))?;
        next.title = version_of(path)
            .map(|v| v.1)
            .filter(|t| !t.is_empty())
            .unwrap_or(say("Untitled").into());
        // It is in no file of its own yet.
        next.file = None;
        next.saved = u64::MAX;
        next.keep.copies.push(path.into());
        self.tab_open(next)?;
        self.status = said!("Recovered {path}   •   Save As keeps it", path = path.display());
        Ok(())
    }

    // --------------------------------------------------- notes and copies

    pub fn open_project_page(&mut self) -> Result<()> {
        ensure!(!self.capturing(), "Stop recording first");
        self.action(Action::Tab(Tab::Tools(0)))?;
        self.shelf.page = true;
        self.status = say("Notes, templates and snapshots   •   F1 returns to Session").into();
        Ok(())
    }
    pub(super) fn info_set(&mut self, n: usize, text: &str) -> Result<()> {
        self.arrange_mark("Project notes", |s| {
            let text = text.to_string();
            match n {
                0 => s.info.title = text,
                _ => s.info.author = text,
            }
            Ok(())
        })
    }
    pub fn collect_ask(&mut self) -> Result<()> {
        ensure!(!self.busy(), "Wait for the current file to finish");
        let name = told!("{plain} collected", plain = plain(&self.title));
        let note = "Writes one file with all audio in it, and reads it back to check";
        self.enter(What::Collect, "Collect and save as", name, note);
        Ok(())
    }
    pub(super) fn collect(&mut self, text: &str) -> Result<()> {
        ensure!(!self.busy(), "Wait for the current file to finish");
        let path = names::target(text, || self.place("Skia"))?;
        let (s, id) = (self.now.session.clone(), self.now.id);
        let report = Arc::<Mutex<Option<String>>>::default();
        self.shelf.report = Some(report.clone());
        self.status = say("Collecting…").into();
        self.job = Some(std::thread::spawn(move || {
            s.save(&path, false)?;
            let text = verify(&s, &path)?;
            if let Ok(mut r) = report.lock() {
                *r = Some(text);
            }
            Ok(saving::Written {
                path,
                id,
                purpose: saving::Purpose::Collected,
                stamp: None,
            })
        }));
        Ok(())
    }

    pub(super) fn project_tools(&self) -> Vec<Tool> {
        let i = &self.now.session.info;
        let set = |t: &str| {
            if t.is_empty() {
                say("Type").into()
            } else {
                t.to_string()
            }
        };
        let s = &self.shelf.settings;
        let outside = outside(&self.now.session);
        let key = |id: &str| self.key_text(id);
        vec![
            tool("Notes", "Title", set(&i.title), !i.title.is_empty()),
            tool("Notes", "Author", set(&i.author), !i.author.is_empty()),
            tool(
                "Notes",
                "Comments",
                set(comment::brief(&i.comments)),
                !i.comments.is_empty(),
            ),
            tool("Notes", "Back to session", key("go.session"), false),
            tool("Files", "Collect and save", key("project.collect"), false),
            tool(
                "Files",
                "Size on disk",
                self.shelf.size.map_or(say("Not saved").into(), bytes),
                false,
            ),
            tool(
                "Files",
                "Plug-ins outside",
                match outside.len() {
                    0 => say("None").into(),
                    n => n.to_string(),
                },
                !outside.is_empty(),
            ),
            tool("Files", "Recent projects", s.recent.len(), false),
            tool(
                "Templates",
                "Save as template",
                key("project.save-template"),
                false,
            ),
            tool(
                "Templates",
                "New from template",
                self.templates().len(),
                false,
            ),
            tool(
                "Templates",
                "New projects start",
                s.template.clone().unwrap_or(say("Empty").into()),
                s.template.is_some(),
            ),
            tool(
                "Templates",
                "Open last projects",
                if s.reopen { "On start" } else { "Off" },
                s.reopen,
            ),
            tool("Going back", "Undo history", self.undo.len(), false),
            tool("Going back", "Snapshots", key("project.versions"), false),
            tool("Going back", "Snapshot now", key("project.snapshot"), false),
            tool(
                "Going back",
                "Reopen closed",
                self.shelf.closed.len(),
                false,
            ),
            tool(
                "Sound",
                "Sample rate",
                crate::audio::khz(self.now.session.chosen.hz()),
                self.now.session.chosen != session::Rate::FILE,
            ),
        ]
        .into_iter()
        .chain(s.recent.iter().take(SHOWN).map(|p| {
            let gone = !p.is_file();
            let value = if gone { "Missing" } else { crate::lang::twice::arm::IS_OPEN };
            tool("Recent", stem(p), value, false)
        }))
        .collect()
    }
    pub(super) fn project_tool(&mut self, k: usize, d: i32) -> Result<()> {
        match k {
            2 => self.comment_open(comment::About::Project),
            0..=1 => {
                let i = &self.now.session.info;
                let (title, text) = match k {
                    0 => ("Title of this project", &i.title),
                    _ => ("Author", &i.author),
                };
                let text = text.clone();
                self.enter(What::Info(k), title, text, "Stored in the project");
                Ok(())
            }
            3 => {
                self.shelf.page = false;
                Ok(())
            }
            4 => self.collect_ask(),
            5 => {
                self.status = match &self.file {
                    Some(p) => p.display().to_string().into(),
                    None => say("This project is not in a file yet").into(),
                };
                Ok(())
            }
            6 => {
                let all = outside(&self.now.session);
                self.status = match all.is_empty() {
                    true => say("Everything this project needs is in its file").into(),
                    false => said!("Needed besides the file: {all}", all = all.join(", ")),
                };
                Ok(())
            }
            7 => self.show_list(Scope::Recent),
            8 => self.template_ask(),
            9 => self.show_list(Scope::Templates),
            10 => self.template_step(d),
            11 => self.toggle_reopen(),
            12 => self.show_list(Scope::History),
            13 => self.show_list(Scope::Versions),
            14 => self.snapshot(),
            15 => self.tab_reopen(),
            16 => self.project_rate_step(d),
            _ => {
                let recent = &self.shelf.settings.recent;
                let path = recent.get(k - 17).context("This list has changed")?.clone();
                if d < 0 {
                    self.forget_recent(&path);
                    self.status = said!("{stem} is off the list. The file stays", stem = stem(&path));
                    return Ok(());
                }
                self.open_recent(&path)
            }
        }
    }
    fn forget_recent(&mut self, path: &Path) {
        self.shelf.settings.recent.retain(|p| p != path);
        self.keep_settings();
    }
    pub(super) fn open_recent(&mut self, path: &Path) -> Result<()> {
        ensure!(
            path.is_file(),
            "{path} is missing. It was moved, renamed or deleted",
            path = path.display()
        );
        self.open_project(path)
    }
    pub(super) fn recent_files(&self) -> &[PathBuf] {
        &self.shelf.settings.recent
    }
    pub(super) fn closed_files(&self) -> usize {
        self.shelf.closed.len()
    }
}
/// Plug-ins that the project needs from this computer.
fn outside(s: &Session) -> Vec<String> {
    let all = s.seats().into_iter();
    let mut all: Vec<String> = all.map(|(_, _, p)| p.name()).collect();
    all.sort();
    all.dedup();
    all
}
/// Read a project file back and compare every sample with what was saved.
fn verify(s: &Session, path: &Path) -> Result<String> {
    let t = Session::open(path).context("The copy could not be read back")?;
    ensure!(t.tracks.len() == s.tracks.len(), "The copy lacks tracks");
    let (mut files, mut seconds) = (0, 0.);
    let equal = |a: &session::Media, b: &session::Media| -> Result<()> {
        ensure!(a.frames == b.frames, "The copy lacks audio");
        let (mut x, mut y) = (a.reader()?, b.reader()?);
        let (mut p, mut q) = (vec![0f32; 1 << 16], vec![0f32; 1 << 16]);
        let step = p.len() as u64 / 2;
        for at in (0..a.frames).step_by(step as usize) {
            let n = (a.frames - at).min(step) as usize * 2;
            x.read(at, &mut p[..n])?;
            y.read(at, &mut q[..n])?;
            ensure!(p[..n] == q[..n], "Audio in the copy differs");
        }
        Ok(())
    };
    for (a, b) in s.tracks.iter().zip(&t.tracks) {
        ensure!(
            a.lane == b.lane,
            "Settings of {name} differ in the copy",
            name = a.lane.name
        );
        ensure!(a.bank.len() == b.bank.len(), "The copy lacks samples");
        let samples = a.bank.iter().zip(&b.bank);
        for (x, y) in samples.chain([(&a.media, &b.media)]).chain(a.tape.iter().zip(&b.tape)) {
            equal(x, y).with_context(|| a.lane.name.clone())?;
            files += 1;
            seconds += x.frames as f64 / RATE as f64;
        }
    }
    let size = bytes(path.metadata()?.len());
    let all = outside(s);
    let rest = match all.is_empty() {
        true => say("nothing else is needed").into(),
        false => told!("plug-ins stay outside: {all}", all = all.join(", ")),
    };
    Ok(told!(
        "Collected and checked   •   {size}, {count} with {seconds:.0} s of audio   •   {rest}",
        size,
        count = count(files, "sound"),
        seconds,
        rest
    ))
}

#[cfg(test)]
#[path = "project_tests.rs"]
mod tests;
