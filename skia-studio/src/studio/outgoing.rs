// SPDX-License-Identifier: GPL-3.0-or-later
//! Things that leave for other programs: which ones, by which gesture, and what
//! became of them. Nothing of a display system is known here. What it has to do
//! stands in a line of `Order`s that `carry.rs` works off, and what it tells comes
//! back as `News`. So all of this can be tried without a display.
//!
//! `outgoing/worker.rs` writes the files on a thread of its own, `folder.rs` keeps
//! them, and `page.rs` is the page with every way out by hand.
use super::{arrange::count, *};
use crate::{
    audio::mastering::names::Facts,
    display::outgoing::{picture::Sort, End, News},
};
use session::{
    folders::Row,
    interchange::outgoing::{Piece, Shape},
    mixed::Kind,
    preset::{content::Content, rack::Which},
    takes::Place,
    Clip, Session, Track,
};
use std::{collections::VecDeque, sync::Arc};

#[path = "outgoing/folder.rs"]
pub mod folder;
#[path = "outgoing/page.rs"]
pub mod page;
#[path = "outgoing/worker.rs"]
mod worker;
use worker::{Job, Then};

/// What `carry.rs` has to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Order {
    /// Something that could go out is dragged. Say when it leaves.
    Watch,
    /// It goes out. The files follow. With `held` it stays so over the windows of
    /// the program.
    Begin {
        name: String,
        count: usize,
        sort: Sort,
        held: bool,
    },
    Files(Vec<PathBuf>),
    /// They will not come.
    Failed,
    Cancel,
    /// Nothing is dragged any more.
    Idle,
    /// Put them on the clipboard.
    Copy(Vec<PathBuf>),
}
/// One thing on its way out.
#[derive(Clone)]
pub enum Item {
    Piece(Piece),
    Preset(String, Arc<Content>),
    /// A file that is there already. It goes out as it is.
    File(PathBuf),
}
/// Things that go out together, one file each.
#[derive(Clone)]
pub struct Freight {
    items: Vec<Item>,
    /// The project that the pieces are places in, if it is not the one on show.
    session: Option<Session>,
    name: String,
    sort: Sort,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Phase {
    #[default]
    Idle,
    /// Something that can go out is dragged inside of the program.
    Watched,
    /// It is outside, or taken for that by the keys.
    Outside,
    /// The button is up and the drag goes on without this program.
    Flying,
}
/// How things go out, kept with the settings of the program.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Wishes {
    /// Fades, gain and stretch are in the audio.
    pub printed: bool,
    /// Notes as the note effects play them.
    pub effects: bool,
    /// What the files are called. Without a text, `folder::USUAL`.
    pub names: String,
    /// Megabytes for the folder. Zero is without a limit.
    pub limit: u32,
}
impl Default for Wishes {
    fn default() -> Self {
        Self {
            printed: false,
            effects: false,
            names: String::new(),
            limit: 2_000,
        }
    }
}
/// A press on a row of the page that can be dragged.
#[derive(Clone, Copy)]
struct Press {
    tool: usize,
    from: (f32, f32),
    begun: bool,
}
/// This many files that exports and bounces have made are remembered.
const MADE: usize = 24;
/// Escape may come from the display system and from the keyboard, one a little
/// after the other.
const ECHO: std::time::Duration = std::time::Duration::from_millis(400);

#[derive(Default)]
pub struct Out {
    pub(super) page: bool,
    /// The user's cache folder of this program.
    cache: Option<PathBuf>,
    orders: VecDeque<Order>,
    phase: Phase,
    /// The display system has been told about what is dragged now.
    begun: bool,
    /// What the arrangement showed before it scrolled along on the way out.
    view: Option<(u64, usize)>,
    /// Tells the drags apart that files are written for.
    number: u32,
    job: Option<Job>,
    /// Files that somebody may still ask for, by a drag or from the clipboard. A
    /// tidy-up leaves them.
    lent: [Vec<PathBuf>; 2],
    /// What exports and bounces have made, the newest first.
    made: Vec<PathBuf>,
    press: Option<Press>,
    /// The desktop has the keyboard while something is outside.
    mute: bool,
    ended: Option<Instant>,
    /// The folder is emptied by the second press. This was the first one.
    sure: Option<Instant>,
    counting: Option<page::Counting>,
    /// Files and bytes in the folder, once they were counted.
    count: Option<(usize, u64)>,
    /// What a copy leaves out.
    missing: String,
}
impl Out {
    /// The pointer is somewhere else, and nothing in the windows follows it.
    pub fn away(&self) -> bool {
        self.phase == Phase::Outside
    }
    /// Going to another window must not end what is dragged.
    pub fn holds(&self) -> bool {
        self.phase != Phase::Idle
    }
    fn hint(&self) -> &'static str {
        match self.mute {
            true => "Drag it to another program",
            false => "Drag it to another program   •   Esc cancels",
        }
    }
    /// A row of the page is held.
    pub(super) fn pressed(&self) -> bool {
        self.press.is_some()
    }
    pub(super) fn busy(&self) -> bool {
        self.job.is_some() || self.counting.is_some()
    }
    fn order(&mut self, order: Order) {
        self.orders.push_back(order);
    }
}
impl Freight {
    fn new(items: Vec<Item>, name: String, sort: Sort) -> Self {
        Self {
            items,
            session: None,
            name,
            sort,
        }
    }
    fn file(path: PathBuf) -> Self {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let name = name.into_owned();
        let sort = match session::library::what_of(&path) {
            Some(session::library::What::Sample) => Sort::Sound,
            Some(session::library::What::Midi) => Sort::Notes,
            _ => Sort::Sheet,
        };
        Self::new(vec![Item::File(path)], name, sort)
    }
}
fn sort_of(kind: Kind) -> Sort {
    match kind {
        Kind::Notes => Sort::Notes,
        Kind::Audio => Sort::Sound,
    }
}
/// What a clip holds, wherever it is.
fn held(s: &Session, (i, p): (usize, Place)) -> Option<Kind> {
    let t = s.tracks.get(i)?;
    Some(t.kind(t.lane.at_place(p)?))
}
/// The kinds of clips of a track that are heard between two frames. Each gets a
/// file of its own.
fn kinds(t: &Track, (from, to): (u64, u64)) -> Vec<Kind> {
    let mut all = t.lane.clips.iter();
    let there = |c: &Clip| c.heard() && !c.is_blank() && c.start < to && c.end() > from;
    let has = |k| all.clone().any(|c| there(c) && t.kind(c) == k);
    let found: Vec<Kind> = Kind::ALL.into_iter().filter(|k| has(*k)).collect();
    match found.is_empty() {
        // Whoever asks for its file hears why there is none.
        true => vec![all.next().map_or(Kind::Audio, |c| t.kind(c))],
        false => found,
    }
}

impl Studio {
    /// Where files go while a project has no folder of its own.
    pub fn load_outgoing(&mut self, cache: Option<PathBuf>) {
        self.out.cache = cache.map(|d| d.join("trackcraft").join("dragged-out"));
    }
    pub(super) fn wishes(&self) -> &Wishes {
        &self.shelf.settings.outgoing
    }
    fn shape_out(&self) -> Shape {
        let w = self.wishes();
        Shape {
            printed: w.printed,
            effects: w.effects,
        }
    }
    /// The next thing for the display system to do.
    pub fn out_order(&mut self) -> Option<Order> {
        self.out.orders.pop_front()
    }

    // ---------------------------------------------------- what can go out

    /// Clips by their places, in the project given.
    fn clips_out(&self, s: &Session, clips: &[(usize, Place)]) -> Option<Freight> {
        let first = clips.first()?;
        let name = match clips {
            [(i, p)] => {
                let t = s.tracks.get(*i)?;
                match t.lane.at_place(*p)?.name() {
                    "" => t.lane.name.clone(),
                    own => own.into(),
                }
            }
            all => count(all.len(), "clip"),
        };
        let items = clips.iter().map(|(i, p)| Item::Piece(Piece::Clip(*i, *p)));
        let sort = sort_of(held(s, *first)?);
        Some(Freight::new(items.collect(), name, sort))
    }
    /// The clips of tracks, one file for each track.
    fn tracks_out(&self, tracks: &[usize]) -> Result<Freight> {
        let s = &self.now.session;
        let full = |i: &&usize| {
            let lane = s.tracks.get(**i).map(|t| &t.lane);
            lane.is_some_and(|l| l.clips.iter().any(|c| c.heard() && !c.is_blank()))
        };
        let tracks: Vec<usize> = tracks.iter().filter(full).copied().collect();
        let first = tracks.first();
        let first = *first.context("There are no clips to be heard on this track")?;
        let name = match tracks[..] {
            [i] => s.tracks[i].lane.name.clone(),
            _ => count(tracks.len(), "track"),
        };
        let all = |i: usize| kinds(&s.tracks[i], (0, u64::MAX));
        let sort = sort_of(all(first)[0]);
        let items = tracks.iter().flat_map(|&i| {
            let own = all(i).into_iter();
            own.map(move |k| Item::Piece(Piece::Track(i, k)))
        });
        Ok(Freight::new(items.collect(), name, sort))
    }
    /// Where the loop begins and ends.
    fn loop_out(&self) -> (u64, u64) {
        let whole = (0, self.now.session.end());
        self.arrange.cycle.unwrap_or(whole)
    }
    fn span_out(&self) -> Result<Freight> {
        let s = &self.now.session;
        let span = self.loop_out();
        ensure!(span.0 < span.1, "There is nothing in the loop");
        let tracks = self.reached();
        let first = *tracks.first().context(commands::NO_TRACKS)?;
        let name = match tracks[..] {
            [i] => format!("Loop of {}", s.tracks[i].lane.name),
            _ => format!("Loop of {}", count(tracks.len(), "track")),
        };
        let all = |i: usize| kinds(&s.tracks[i], span);
        let sort = sort_of(all(first)[0]);
        let items = tracks.iter().flat_map(|&i| {
            let own = all(i).into_iter();
            own.map(move |k| Item::Piece(Piece::Span(i, span, k)))
        });
        Ok(Freight::new(items.collect(), name, sort))
    }
    /// The slot with the focus in the launcher, or the selected clips.
    fn selected_out(&self) -> Result<Freight> {
        let s = &self.now.session;
        const NONE: &str = "Select a clip first";
        if self.grid_ready() && !self.live.head {
            let j = self.live.slot;
            let i = self.now.track;
            let slot = s.tracks[i].lane.slot(j).filter(|c| !c.is_blank());
            slot.context("Select a filled slot")?;
            return self.clips_out(s, &[(i, Place::Slot(j))]).context(NONE);
        }
        let clips: Vec<_> = self
            .picked()
            .iter()
            .map(|c| (c.0, Place::Clip(c.1)))
            .collect();
        self.clips_out(s, &clips).context(NONE)
    }
    fn take_out(&self) -> Result<Freight> {
        let at = (self.now.track, self.now.clip);
        let s = &self.now.session;
        let place = Place::Clip(at.1);
        let takes = s.takes(at.0, place)?;
        let k = self
            .arrange
            .lanes_of
            .take
            .min(takes.takes.len().saturating_sub(1));
        let take = takes.takes.get(k).context("This clip has no takes")?;
        let item = Item::Piece(Piece::Take(at.0, place, k));
        let sort = sort_of(held(s, (at.0, place)).context("Select a clip first")?);
        Ok(Freight::new(vec![item], take.name.clone(), sort))
    }
    /// The slice with the mark in the sampler, or the sample of the pad.
    fn slice_out(&self) -> Result<Freight> {
        let (sample, part, name) = self.slice_here()?;
        let track = self.now.track;
        let item = Item::Piece(Piece::Slice {
            track,
            sample,
            part,
            name: name.clone(),
        });
        Ok(Freight::new(vec![item], name, Sort::Sound))
    }
    /// The device that the page is about, or the whole chain if there is none.
    fn preset_out(&self) -> Result<Freight> {
        let site = self.site_here().context(commands::NO_TRACKS)?;
        let device = self.device_here().map(|here| self.device_content(here));
        let (content, name) = match device {
            Some(Ok(found)) => found,
            _ => self.device_content((site, Which::All))?,
        };
        let item = Item::Preset(name.clone(), Arc::new(content));
        Ok(Freight::new(vec![item], name, Sort::Sheet))
    }
    /// A card of the row of devices, as a preset like those above.
    fn card_freight(&self, track: usize, row: &nest::tree::Row) -> Result<Freight> {
        let (content, name) = self.device_content(self.row_device(track, row)?)?;
        let item = Item::Preset(name.clone(), Arc::new(content));
        Ok(Freight::new(vec![item], name, Sort::Sheet))
    }
    fn library_out(&self) -> Result<Freight> {
        let item = self
            .browser
            .item()
            .context("Choose something in the browser first")?;
        let path = item
            .path()
            .context("This comes with the program and has no file")?;
        Ok(Freight::file(path.to_owned()))
    }
    /// Whatever has the focus.
    pub(super) fn focus_out(&self) -> Result<Freight> {
        if self.browser.shown.is_some() && self.browser.keys {
            return self.library_out();
        }
        if self.sheet() == Some(controls::Sheet::Outgoing) {
            if let Some(row) = self.panel.focus.and_then(|k| self.row_out(k)) {
                return self.row_freight(row);
            }
        }
        if self.lanes_ready() {
            return self.take_out();
        }
        if self.inst().is_some() {
            return self.slice_out();
        }
        let rows = self.arrange.on == arrange::On::Tracks || self.arrange.folder.is_some();
        if rows && self.arrange.focus {
            return self.tracks_out(&self.reached());
        }
        self.selected_out()
    }
    pub(super) fn out_refusal(&self) -> Option<&'static str> {
        let writes = self.out.job.is_some();
        writes.then_some("Files are being written. Wait for them, or cancel that")
    }

    // -------------------------------------------------------- the gesture

    /// Something that could go out is dragged. Asked with every move, so this
    /// does no more than look.
    fn out_carries(&self) -> bool {
        if let Some(p) = &self.out.press {
            return p.begun;
        }
        if let Some(c) = &self.browser.carry {
            return c.begun && c.item.path().is_some();
        }
        if let Some(g) = &self.live.grab {
            return g.moved && matches!(g.part, launch::Part::Cell(..) | launch::Part::Scene(_));
        }
        if let Some(d) = &self.drag {
            return d.changed && matches!(d.hit.action, Action::Clip(..));
        }
        if self.nest.carry.is_some() {
            return self.carried_device().is_some();
        }
        self.arrange.carries_row()
    }
    fn out_carried(&self) -> Option<Freight> {
        if let Some(p) = &self.out.press {
            return self.row_freight(self.row_out(p.tool)?).ok();
        }
        if let Some(c) = &self.browser.carry {
            return Some(Freight::file(c.item.path()?.to_owned()));
        }
        let s = &self.now.session;
        if let Some(g) = &self.live.grab {
            let filled = |i: usize, j: usize| {
                let slot = s.tracks.get(i).and_then(|t| t.lane.slot(j));
                slot.is_some_and(|c| !c.is_blank())
            };
            let slots: Vec<_> = match g.part {
                launch::Part::Cell(i, j) if filled(i, j) => vec![(i, Place::Slot(j))],
                launch::Part::Scene(j) => (0..s.tracks.len())
                    .filter(|i| filled(*i, j))
                    .map(|i| (i, Place::Slot(j)))
                    .collect(),
                _ => vec![],
            };
            return self.clips_out(s, &slots);
        }
        if let Some(d) = &self.drag {
            let Action::Clip(i, j) = d.hit.action else {
                return None;
            };
            // While it is dragged the clips stand somewhere else.
            let clips = match self.arrange.clips.contains(&(i, j)) {
                true => self.arrange.clips.clone(),
                false => vec![(i, j)],
            };
            let clips: Vec<_> = clips.iter().map(|c| (c.0, Place::Clip(c.1))).collect();
            let mut all = self.clips_out(&d.base.session, &clips)?;
            all.session = Some(d.base.session.clone());
            return Some(all);
        }
        if let Some((track, row)) = self.carried_device() {
            return self.card_freight(track, row).ok();
        }
        match self.arrange.grab()? {
            arrange::Grab::Row(Row::Track(i)) => {
                let picked = &self.arrange.tracks;
                match picked.contains(&i) {
                    true => self.tracks_out(picked).ok(),
                    false => self.tracks_out(&[i]).ok(),
                }
            }
            arrange::Grab::Row(Row::Folder(k)) => {
                let id = s.folders.get(k)?.id;
                self.tracks_out(&s.folder_tracks(id).collect::<Vec<_>>())
                    .ok()
            }
            _ => None,
        }
    }
    /// After every move of the pointer. `outside` says that it is known to be
    /// outside of the window it was pressed in.
    pub fn out_follow(&mut self, outside: bool) {
        match (self.out.phase, self.out_carries()) {
            (Phase::Idle, true) => {
                self.out.phase = Phase::Watched;
                self.out.begun = false;
                self.out.view = Some((self.start, self.first));
                self.out.order(Order::Watch);
            }
            (Phase::Watched, false) => return self.out_idle(),
            _ => {}
        }
        if self.out.phase == Phase::Watched && !self.out.begun {
            let mods = self.midi.roll.mods;
            let held = mods.ctrl && mods.alt && !mods.shift;
            if outside || held {
                self.out_leave(held);
            }
        }
    }
    fn out_idle(&mut self) {
        if self.out.phase != Phase::Idle {
            self.out.phase = Phase::Idle;
            self.out.begun = false;
            self.out.order(Order::Idle);
        }
    }
    /// What is dragged goes out: other programs may have it from now on.
    fn out_leave(&mut self, held: bool) {
        let Some(freight) = self.out_carried() else {
            return self.out_idle();
        };
        (self.out.phase, self.out.begun) = (Phase::Outside, true);
        self.out.number = self.out.number.wrapping_add(1);
        self.out.order(Order::Begin {
            name: freight.name.clone(),
            count: freight.items.len(),
            sort: freight.sort,
            held,
        });
        self.out_rest();
        if let Err(e) = self.out_write(freight, Then::Drag(self.out.number)) {
            self.out.order(Order::Failed);
            self.status = format!("{e:#}");
        }
    }
    /// Clips lie where they were while the pointer is elsewhere.
    fn out_rest(&mut self) {
        let clip = |d: &&mut Drag| matches!(d.hit.action, Action::Clip(..));
        if let Some(d) = self.drag.as_mut().filter(clip) {
            self.now = d.base.clone();
            d.changed = false;
            self.arrange.ghost = None;
        }
        self.arrange.drop = None;
        // Else what comes back would lie beside the pointer.
        if let Some(view) = self.out.view {
            (self.start, self.first) = view;
        }
    }
    /// The button came up outside. The drag is no longer about anything here.
    pub fn out_alone(&mut self) {
        if !self.out.begun {
            self.out_leave(false);
        }
        if self.out.phase != Phase::Idle {
            self.out.phase = Phase::Flying;
        }
        self.window_abandon();
    }
    #[cfg(test)]
    pub fn undo_steps(&self) -> usize {
        self.undo.len()
    }
    /// In which half of a second the playhead is.
    #[cfg(test)]
    pub fn half(&self) -> u64 {
        self.cursor / (session::RATE as u64 / 2)
    }
    /// Escape may not get here while something is outside.
    pub fn out_mute(&mut self) {
        self.out.mute = true;
    }
    pub fn out_holds(&self) -> bool {
        self.out.holds()
    }
    pub fn out_away(&self) -> bool {
        self.out.away()
    }
    pub fn out_abandon(&mut self) {
        self.window_abandon();
        self.status = "Not handed over. It was let go over another window of the program".into();
    }
    /// The button came up inside, and what was dragged is where it belongs.
    pub fn out_home(&mut self) {
        self.out_idle();
    }
    /// Let go of whatever is dragged, as if it had never been.
    pub(super) fn out_let_go(&mut self) {
        self.out.press = None;
        self.browser.carry = None;
        self.live.grab = None;
        self.nest.carry = None;
        if self.arrange_cancel() {
            // It has only looked different, so nothing has to be heard anew.
            self.arrange_refresh();
        }
    }
    /// What the display system tells. True if the button came up over a window
    /// of the program and what is dragged is to be let go there.
    pub fn out_news(&mut self, news: News) -> bool {
        match news {
            News::Left if !self.out.begun => {
                if self.out.phase == Phase::Watched {
                    self.out_leave(false);
                }
            }
            News::Left => {
                if self.out.phase == Phase::Watched {
                    self.out.phase = Phase::Outside;
                    self.out_rest();
                }
            }
            News::Back(_) => {
                if self.out.phase == Phase::Outside {
                    self.out.phase = Phase::Watched;
                }
            }
            News::Over(true) => self.status = "Let go to hand it over".into(),
            News::Over(false) if self.out.away() => self.status = self.out.hint().into(),
            News::Over(false) | News::Press => {}
            News::End(end) => return self.out_ended(end),
        }
        false
    }
    fn out_ended(&mut self, end: End) -> bool {
        let phase = std::mem::take(&mut self.out.phase);
        self.out.begun = false;
        if phase == Phase::Idle {
            // Let go here already.
            return false;
        }
        self.out.ended = Some(Instant::now());
        self.out.order(Order::Idle);
        let ours = |j: &Job| j.then == Then::Drag(self.out.number);
        if end == End::Home {
            self.out.job.take_if(|j| ours(j)).inspect(Job::cancel);
            return phase != Phase::Flying;
        }
        // The reason stands there already if the files were the trouble.
        let failed = end == End::Failed && self.out.job.is_none();
        if end != End::Taken {
            self.out.job.take_if(|j| ours(j)).inspect(Job::cancel);
        }
        if phase != Phase::Flying {
            self.window_abandon();
        }
        let n = count(self.out.lent[0].len(), "file");
        let say = match end {
            End::Taken => format!("Handed over {n}"),
            End::Refused => {
                "Not handed over. Nothing there takes files, or it was cancelled".into()
            }
            End::Cancelled => "Cancelled. The project stays as it was".into(),
            End::Vanished => "Not handed over. The other program went away".into(),
            End::Silent => "Not handed over. The other program gives no answer".into(),
            End::Failed if failed => return false,
            End::Failed | End::Home => "Not handed over. The display system ended the drag".into(),
        };
        self.status = say;
        false
    }
    /// Escape belongs to what is on its way out.
    pub(super) fn out_escape(&mut self) -> bool {
        match self.out.phase {
            Phase::Outside | Phase::Flying => {
                self.out.order(Order::Cancel);
                true
            }
            _ => self.out.ended.take().is_some_and(|t| t.elapsed() < ECHO),
        }
    }

    // --------------------------------------------------------- by keyboard

    pub(super) fn out_copy(&mut self, what: Result<Freight>) -> Result<()> {
        self.out_write(what?, Then::Copy)
    }
    /// Write it and open the folder that it lies in.
    pub(super) fn out_show(&mut self, what: Result<Freight>) -> Result<()> {
        self.out_write(what?, Then::Show)
    }
    /// What became of the copy.
    pub fn out_copied(&mut self, done: bool, files: usize) {
        self.status = match done {
            true => format!(
                "{} on the clipboard. Paste in a file manager",
                count(files, "file")
            ),
            false => "This display system took no files for the clipboard".into(),
        };
        self.status += &std::mem::take(&mut self.out.missing);
    }
    /// Exports and bounces tell what they have made.
    pub(super) fn out_made(&mut self, files: impl IntoIterator<Item = PathBuf>) {
        let mut all = vec![];
        for f in files {
            // Stems lie in a folder of their own.
            match f.is_dir() {
                false => all.push(f),
                true => {
                    let inside = std::fs::read_dir(&f).into_iter().flatten().flatten();
                    let mut inside: Vec<_> = inside.map(|e| e.path()).collect();
                    inside.retain(|p| p.is_file());
                    inside.sort();
                    all.extend(inside.into_iter().rev());
                }
            }
        }
        for f in all {
            self.out.made.retain(|m| *m != f);
            self.out.made.insert(0, f);
        }
        self.out.made.truncate(MADE);
    }
    fn facts_out(&self) -> Facts {
        let now = session::library::now();
        let here = trackcraft_native::util::ahead_of_utc(now as i64);
        Facts {
            project: self.title.clone(),
            date: session::library::day(now.saturating_add_signed(here)),
            ..Facts::default()
        }
    }
    /// The folders for new files, the best one first.
    fn folders_out(&self) -> Vec<PathBuf> {
        let own = self.file.as_ref().and_then(|f| {
            let name = f.file_stem()?.to_string_lossy();
            Some(f.with_file_name(format!("{name} dragged out")))
        });
        own.into_iter().chain(self.out.cache.clone()).collect()
    }
}

#[cfg(test)]
#[path = "outgoing/tests.rs"]
mod tests;
