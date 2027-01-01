// SPDX-License-Identifier: GPL-3.0-or-later
//! Bouncing: what is selected becomes audio, on a new track, in its own place or
//! as files. The page with its settings lies behind the Clip page. `master.rs`
//! in the folder of this file records the master.
//!
//! The render runs on a thread of its own and changes nothing. What it gives
//! goes into the project in one step, if that is still as it was.
use super::{arrange::On, *};
use crate::{
    audio::{
        bounce::{save, Point},
        mastering::Progress,
        takes::mix::unused,
    },
    bridge::Tool,
};
use session::{
    bounce::{Order, Source, Spot, Tail, Take, What, MAX_BARS},
    join::{Joined, Pieces},
    takes::Place,
    notefx::Unplayed,
    stretch, Clip, Track,
};
use std::sync::Arc;

#[path = "bounce/master.rs"]
mod master;

pub const INTRO: &str = "Bounce clips, time, tracks or slots to audio   •   F3 returns to Clip";
const CHANGED: &str = "The project changed meanwhile. Bounce again";
/// What a song with a modulator that goes by its length is told.
const TAIL: &str = "   •   Its tail does not count for modulators that follow the song";

/// What the page is about.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum From {
    /// Whatever was selected last.
    #[default]
    Focus,
    Clips,
    Time,
    Tracks,
    Slots,
}
impl From {
    const ALL: [Self; 5] = [
        Self::Focus,
        Self::Clips,
        Self::Time,
        Self::Tracks,
        Self::Slots,
    ];
}
/// How this user bounces. Kept with the settings of the program.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Settings {
    from: From,
    point: Point,
    tail: Tail,
    /// Folders and buses with what they send to others.
    returns: bool,
    source: Source,
    /// A clip that is bounced in place stays beside the new one, switched off.
    keep: bool,
    /// The file of a recorded master leaves out the silence ahead of it.
    pub(super) from_sound: bool,
    /// What one file of a recorded master holds.
    holds: master::Holds,
    /// For files and recordings. None is a folder with the other music.
    pub folder: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// Onto new tracks below their sources.
    Tracks,
    /// In the place of the source.
    Inside,
    Files,
}
type Print = Option<Arc<audio::io::bay::Print>>;
type Again = Box<dyn FnOnce(&mut Studio) -> Result<()>>;
enum Then {
    Done,
    /// The edit that could not do without it.
    Again(Again),
}
enum Made {
    Tracks(Vec<Take>, Source),
    Inside(Vec<Take>),
    Files(Files),
    Joined(Vec<Joined>),
}
#[derive(Clone)]
enum Gauge {
    Render(Arc<Progress>),
    Edit(Arc<stretch::Progress>),
}
impl Gauge {
    fn cancel(&self) {
        match self {
            Self::Render(p) => p.cancel(),
            Self::Edit(p) => p.cancel(),
        }
    }
    fn cancelled(&self) -> bool {
        match self {
            Self::Render(p) => p.cancelled(),
            Self::Edit(p) => p.cancelled(),
        }
    }
}
impl std::fmt::Display for Gauge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Render(p) => p.fmt(f),
            Self::Edit(p) => write!(f, "{}%", p.percent()),
        }
    }
}
/// A bounce on its way.
pub(super) struct Worker {
    /// The state of the project that it is of.
    id: u64,
    handle: JoinHandle<Result<Made>>,
    gauge: Gauge,
    doing: String,
    then: Then,
    /// The last progress shown, so that newer messages are left alone.
    status: String,
}
/// Where the focus was when the Bounce page was opened, and the bus.
pub(super) type Meant = Option<(From, Option<Spot>)>;
#[derive(Default)]
pub(super) struct Printer {
    /// The page is shown in place of the Clip page.
    pub page: bool,
    /// Waits for the answer whether to bounce first.
    again: Option<Again>,
    /// Waits for hardware, or for the answer whether that is to play.
    held: Option<Held>,
    /// What hardware has played ends before it was silent.
    short: bool,
    /// A slot or bus that had the focus when the page was opened.
    pub(super) about: Meant,
    pub(super) master: master::Master,
}

/// A bounce that has to wait until hardware has played the song.
struct Held {
    order: Order,
    way: Way,
    source: Source,
    name: String,
    then: Then,
}
/// Seconds behind the end in which hardware may ring on, for a bounce that
/// goes on until it is silent.
const RING: u32 = 10;

/// The entry before or after one of a list whose ends meet.
fn turn<T: Copy + PartialEq>(all: &[T], now: T, d: i32) -> T {
    let at = all.iter().position(|x| *x == now).unwrap_or(0) as i32;
    all[(at + d).rem_euclid(all.len() as i32) as usize]
}
/// Files that go away again unless everything has worked.
struct Files(Vec<PathBuf>);
impl Drop for Files {
    fn drop(&mut self) {
        for f in &self.0 {
            let _ = std::fs::remove_file(f);
        }
    }
}

impl Studio {
    fn bouncer(&self) -> &Settings {
        &self.shelf.settings.bounce
    }
    fn bouncer_set(&mut self, change: impl FnOnce(&mut Settings)) {
        change(&mut self.shelf.settings.bounce);
        self.keep_settings();
    }
    /// Where files and recordings go.
    pub(super) fn bounce_folder(&self) -> Result<PathBuf> {
        match &self.bouncer().folder {
            Some(dir) => {
                ensure!(dir.is_dir(), "{} is not there any more", dir.display());
                Ok(dir.clone())
            }
            None => self.place("Bounces"),
        }
    }

    // ------------------------------------------------------ what is bounced

    /// What was selected last, in the terms of the page.
    fn bounce_focus(&self) -> From {
        if let Some((from, _)) = self.bounce_about() {
            return from;
        }
        let panel = !self.arrange.focus;
        let slots = matches!(self.tab, Tab::Tools(4 | 9)) && panel;
        let filled = |t: &Track| t.lane.slot(self.live.slot).is_some();
        let here = self.now.session.tracks.get(self.now.track);
        let whole = self.live.head && self.live.bus.is_none();
        if slots && (whole || !self.live.head && here.is_some_and(filled)) {
            From::Slots
        } else if self.arrange.on == On::Time && self.arrange.range.is_some() {
            From::Time
        } else if self.bounce_bus().is_some()
            || self.arrange.folder.is_some()
            || self.arrange.on == On::Tracks
            || self.picked().is_empty()
        {
            From::Tracks
        } else {
            From::Clips
        }
    }
    /// What the page was opened for, as long as nothing else was selected.
    fn bounce_about(&self) -> Option<(From, Option<Spot>)> {
        let shown = self.printer.page && self.tab == Tab::Tools(2);
        self.printer.about.filter(|_| shown && !self.arrange.focus)
    }
    /// Whoever goes to the arranger while the page is there means what is
    /// chosen there, also after a click on the page.
    pub(super) fn bounce_refresh(&mut self) {
        if self.printer.page && self.tab == Tab::Tools(2) && self.arrange.focus {
            self.printer.about = None;
        }
    }
    /// The bus with the focus in the mixer.
    fn bounce_bus(&self) -> Option<Spot> {
        if let Some((_, bus)) = self.bounce_about() {
            return bus;
        }
        if self.tab == Tab::Tools(9) && self.live.head && !self.arrange.focus {
            return self.live.bus.map(Spot::Bus);
        }
        if self.tab != Tab::Mixer || self.arrange.focus {
            return None;
        }
        match self.mixer.strips.get(self.mixer.at)?.lane {
            mixer::Lane::Bus(id) => Some(Spot::Bus(id)),
            _ => None,
        }
    }
    fn bounce_spots(&self) -> Vec<Spot> {
        if let Some(bus) = self.bounce_bus() {
            return vec![bus];
        }
        let (tracks, folders) = self.chosen();
        match folders.first() {
            Some(id) => vec![Spot::Folder(*id)],
            None => tracks.into_iter().map(Spot::Track).collect(),
        }
    }
    /// What the settings choose here, and what to call it.
    fn bounce_what(&self) -> Result<(What, String)> {
        let s = &self.now.session;
        let from = match self.bouncer().from {
            From::Focus => self.bounce_focus(),
            other => other,
        };
        let name = |spots: &[Spot]| match spots {
            [Spot::Track(i)] => s.tracks[*i].lane.name.clone(),
            [Spot::Bus(id)] => s.routing.bus(*id).map_or("Bus".into(), |b| b.name.clone()),
            [Spot::Folder(id)] => s.folder(*id).map_or("Folder".into(), |f| f.name.clone()),
            all => arrange::count(all.len(), "track"),
        };
        ensure!(!s.tracks.is_empty(), commands::NO_TRACKS);
        Ok(match from {
            From::Slots => {
                let j = self.live.slot;
                let filled = |i: &usize| {
                    let c = s.tracks[*i].lane.slot(j);
                    c.is_some_and(Clip::heard)
                };
                let here = match self.live.head {
                    true => self.grid_tracks(),
                    false => self.now.track..self.now.track + 1,
                };
                let slots: Vec<_> = here.filter(filled).map(|i| (i, j)).collect();
                ensure!(!slots.is_empty(), "Select a filled slot");
                let folder = self.live.folder.and_then(|id| s.folder(id));
                let text = match self.live.head {
                    true if folder.is_some() => {
                        let name = folder.map_or("", |f| f.name.as_str());
                        format!("{name}, scene {}", j + 1)
                    }
                    true => format!("Scene {}", j + 1),
                    false => format!("Slot {}", j + 1),
                };
                (What::Slots(slots), text)
            }
            From::Time => {
                let range = self.arrange.range;
                let range = range.context("Mark some time on the ruler first")?;
                let spots = match &self.arrange.lanes {
                    Some(tracks) => tracks.iter().copied().map(Spot::Track).collect(),
                    None if self.arrange.folder.is_some() || !self.arrange.tracks.is_empty() => {
                        self.bounce_spots()
                    }
                    None => (0..s.tracks.len()).map(Spot::Track).collect(),
                };
                let text = format!("{}, marked time", name(&spots));
                (What::Spots(spots, Some(range)), text)
            }
            From::Tracks | From::Focus => {
                let spots = self.bounce_spots();
                let text = name(&spots);
                (What::Spots(spots, None), text)
            }
            From::Clips => {
                let clips = self.picked();
                ensure!(!clips.is_empty(), "Select a clip");
                let text = arrange::count(clips.len(), "clip");
                (What::Clips(clips), text)
            }
        })
    }

    // --------------------------------------------------------------- actions

    /// Why nothing can be bounced now, as the palette tells it.
    pub(super) fn bounce_refusal(&self) -> Option<&'static str> {
        let lanes = || self.lanes_only().then_some(tools::NO_CLIPS);
        self.print_refusal().or_else(lanes)
    }
    /// The same for clips that are selected, whatever is marked.
    fn print_refusal(&self) -> Option<&'static str> {
        if self.live.running {
            return Some(commands::LIVE);
        }
        if self.capturing() {
            return Some(commands::TAKING);
        }
        if self.passing() {
            return Some("Wait for the real-time pass to end");
        }
        if self.now.session.tracks.is_empty() {
            return Some(commands::NO_TRACKS);
        }
        self.busy().then_some(commands::BUSY)
    }
    fn bounce_ready(&mut self) -> Result<()> {
        if let Some(why) = self.print_refusal() {
            anyhow::bail!(why);
        }
        self.release()?;
        self.finish_write();
        self.hosted_flush();
        Ok(())
    }
    /// Bounce what is selected with the settings of the page.
    pub(super) fn bounce_go(&mut self, way: Way) -> Result<()> {
        ensure!(!self.lanes_only(), tools::NO_CLIPS);
        if self.stretch_first(move |a| a.bounce_go(way))? {
            return Ok(());
        }
        self.bounce_ready()?;
        let (what, name) = self.bounce_what()?;
        let set = self.bouncer();
        let order = Order {
            what,
            point: set.point,
            tail: set.tail,
            returns: set.returns,
        };
        let source = set.source;
        self.bounce_start(order, way, source, name, Then::Done)
    }
    /// The slot with the focus, whatever the page says about the source.
    pub(super) fn bounce_slot(&mut self, way: Way) -> Result<()> {
        if self.stretch_first(move |a| a.bounce_slot(way))? {
            return Ok(());
        }
        self.bounce_ready()?;
        let (i, j) = (self.now.track, self.live.slot);
        let set = self.bouncer();
        let order = Order {
            what: What::Slots(vec![(i, j)]),
            point: set.point,
            tail: set.tail,
            returns: false,
        };
        let source = set.source;
        self.bounce_start(order, way, source, format!("slot {}", j + 1), Then::Done)
    }
    /// The whole selected track with all it goes through, whatever the page
    /// says, as this key has always done.
    pub fn bounce_track(&mut self) -> Result<()> {
        if self.stretch_first(Self::bounce_track)? {
            return Ok(());
        }
        self.bounce_ready()?;
        let (order, name) = self.bounce_whole();
        self.bounce_start(order, Way::Tracks, Source::Mute, name, Then::Done)
    }
    /// The same with its hardware, which plays the song for it right away.
    pub(super) fn bounce_live(&mut self) -> Result<()> {
        self.bounce_ready()?;
        let (order, name) = self.bounce_whole();
        let s = &self.now.session;
        ensure!(
            !s.bounce_needs(&order, false)?.is_empty(),
            "{name} uses no hardware, so nothing has to play in real time   •   {} bounces it",
            self.key_text("track.bounce")
        );
        s.moves_along(&order)?;
        self.printer.held = Some(Held {
            order,
            way: Way::Tracks,
            source: Source::Mute,
            name,
            then: Then::Done,
        });
        self.bounce_pass()
    }
    fn bounce_whole(&self) -> (Order, String) {
        let i = self.now.track;
        let name = self.now.session.tracks[i].lane.name.clone();
        let mut order = Order {
            what: What::Spots(vec![Spot::Track(i)], None),
            point: Point::Devices,
            tail: Tail::Silent,
            returns: false,
        };
        if self.now.session.moves_along(&order).is_err() {
            // Its fader is moved by its notes, so that goes into the sound.
            order.point = Point::Strip;
        }
        (order, name)
    }
    /// Seconds behind the song that a bounce may want to hear of hardware.
    fn bounce_tail(&self, order: &Order) -> u32 {
        match order.tail {
            Tail::None => 0,
            Tail::Bars(n) => {
                let end = self.now.session.end();
                let bars = f64::from(n + 1) * self.now.session.section(end).measure();
                (self.now.session.stretch_of(end, bars) / RATE as f64).ceil() as u32
            }
            Tail::Silent => RING,
        }
    }
    /// What hardware has played for this order. None if that is still to be
    /// heard, and the user is asked about it.
    fn bounce_heard(&mut self, held: Held) -> Result<Option<(Held, Print)>> {
        let s = &self.now.session;
        let names = s.bounce_needs(&held.order, held.way == Way::Inside)?;
        self.printer.short = false;
        if names.is_empty() {
            return Ok(Some((held, None)));
        }
        let enough = self.bounce_tail(&held.order) <= self.printed_tail();
        // Until it is silent can only mean as far as it was heard, if the song
        // has just been played for an export. A number of bars is a wish.
        let silent = held.order.tail == Tail::Silent;
        if let (true, Ok(print)) = (enough || silent, self.printed()) {
            self.printer.short = !enough && print.as_ref().is_some_and(|p| p.rings());
            return Ok(Some((held, print)));
        }
        let uses = if names.len() == 1 { "uses" } else { "use" };
        self.ask(entry::Ask {
            matter: entry::Matter::Bounce,
            title: format!("Play the song for {}?", held.name),
            lines: vec![
                format!("{} {uses} hardware,", names.join(", ")),
                "which only plays in real time. The song plays once from start to".into(),
                "end, and the bounce goes on after that with what came back.".into(),
            ],
            choices: vec!["Play and bounce", "Cancel"],
            at: 0,
        });
        self.printer.held = Some(held);
        Ok(None)
    }
    fn bounce_pass(&mut self) -> Result<()> {
        let held = self.printer.held.as_ref().context("Nothing to bounce")?;
        let tail = self.bounce_tail(&held.order);
        let done = self.pass_bounce(tail);
        if done.is_err() {
            self.printer.held = None;
        }
        done
    }
    /// The hardware has played the song, or did not get to the end of it.
    pub(super) fn bounce_passed(&mut self, heard: bool) -> Result<()> {
        match self.printer.held.take().filter(|_| heard) {
            Some(h) => {
                self.bounce_ready()?;
                self.bounce_start(h.order, h.way, h.source, h.name, h.then)
            }
            None => Ok(()),
        }
    }
    fn bounce_start(
        &mut self,
        order: Order,
        way: Way,
        source: Source,
        name: String,
        then: Then,
    ) -> Result<()> {
        // Say what is wrong with it right away.
        self.now.session.bounce_length(&order, way == Way::Inside)?;
        if way == Way::Tracks {
            self.now.session.moves_along(&order)?;
        }
        let held = Held {
            order,
            way,
            source,
            name,
            then,
        };
        let Some((held, print)) = self.bounce_heard(held)? else {
            return Ok(());
        };
        let Held {
            order, name, then, ..
        } = held;
        let dir = self.place("Takes")?;
        let files = match way {
            Way::Files => Some((self.bounce_folder()?, self.mastering_spec())),
            _ => None,
        };
        let title = self.title.clone();
        let session = self.now.session.phrased()?;
        let progress = Arc::new(Progress::default());
        let gauge = Gauge::Render(progress.clone());
        let work = move || {
            let takes = || session.print(&order, way == Way::Inside, &dir, &progress);
            let takes = audio::io::bay::printed(print, takes)?;
            let Some((folder, spec)) = files else {
                return Ok(match way {
                    Way::Inside => Made::Inside(takes),
                    _ => Made::Tracks(takes, source),
                });
            };
            let mut all = Files(vec![]);
            for t in &takes {
                let name = format!("{title} {}", session.spot_name(t.spot));
                for print in &t.printed.prints {
                    let path = unused(&folder, &name, spec.format.extension())?;
                    save(&t.printed, print, &path, spec, &progress)?;
                    all.0.push(path);
                }
            }
            Ok(Made::Files(all))
        };
        self.bounce_spawn(work, gauge, format!("Bouncing {name}"), then)
    }
    fn bounce_spawn(
        &mut self,
        work: impl FnOnce() -> Result<Made> + Send + 'static,
        gauge: Gauge,
        doing: String,
        then: Then,
    ) -> Result<()> {
        ensure!(self.bounce.is_none(), commands::BUSY);
        let handle = std::thread::Builder::new()
            .name("bounce".into())
            .spawn(work)?;
        self.status.clone_from(&doing);
        self.bounce = Some(Worker {
            id: self.now.id,
            handle,
            gauge,
            status: doing.clone(),
            doing,
            then,
        });
        Ok(())
    }
    pub(super) fn bounce_cancel(&mut self) -> Result<()> {
        if let Some(w) = &self.bounce {
            w.gauge.cancel();
        } else {
            self.master_cancel()?;
        }
        self.status = "Cancelling…".into();
        Ok(())
    }
    /// Join the selected clips, or what plays in the marked time, into one clip
    /// on every track. A single clip goes the way of its editor.
    pub(super) fn consolidate(&mut self) -> Result<()> {
        ensure!(!self.lanes_only(), tools::NO_CLIPS);
        self.join_clips()
    }
    /// The same for clips that are named as such, also while time is marked in
    /// lanes.
    pub(super) fn join_clips(&mut self) -> Result<()> {
        let time = self.arrange.on == On::Time;
        let range = self.arrange.range.filter(|_| time);
        let clips = self.picked();
        if range.is_none() && clips.len() < 2 {
            return self.wave_consolidate();
        }
        self.bounce_ready()?;
        let s = &self.now.session;
        let todo: Vec<(usize, Pieces)> = match range {
            Some((a, b)) => {
                let all = || (0..s.tracks.len()).collect();
                let tracks: Vec<usize> = self.arrange.lanes.clone().unwrap_or_else(all);
                let plays = |i: &usize| {
                    let mut clips = s.tracks[*i].lane.clips.iter();
                    clips.any(|c| c.heard() && c.start < b && c.end() > a)
                };
                let tracks = tracks.into_iter().filter(plays);
                tracks.map(|i| (i, Pieces::Range(a, b))).collect()
            }
            None => clips
                .chunk_by(|a, b| a.0 == b.0)
                .map(|c| (c[0].0, Pieces::Clips(c.iter().map(|c| c.1).collect())))
                .collect(),
        };
        ensure!(!todo.is_empty(), "No clips in this range");
        for (i, what) in &todo {
            let t = &s.tracks[*i];
            let meant = |(j, c): (usize, &Clip)| match what {
                Pieces::Clips(all) => all.contains(&j),
                Pieces::Range(a, b) => c.start < *b && c.end() > *a,
            };
            let mut keys = t.lane.clips.iter().enumerate();
            if keys.any(|(j, c)| t.keys(c) && meant((j, c))) {
                s.joinable(*i)?;
            }
        }
        let session = s.phrased()?;
        let progress = Arc::new(stretch::Progress::default());
        let gauge = Gauge::Edit(progress.clone());
        let work = move || {
            let join = |(i, what): &(usize, Pieces)| session.join(*i, what, &progress);
            Ok(Made::Joined(todo.iter().map(join).collect::<Result<_>>()?))
        };
        self.bounce_spawn(work, gauge, "Consolidating".into(), Then::Done)
    }

    // --------------------------------------------------- "bounce this first"

    /// The clips of notes that an edit of the selected clip, or of the marked
    /// ones around it, would take the sound of.
    fn first_clips(&self, i: usize) -> Vec<(usize, usize)> {
        let t = &self.now.session.tracks[i];
        let extent = self.wave.extent.filter(|e| e.0 == i);
        let clips = t.lane.clips.iter().enumerate();
        let meant = |(j, c): &(usize, &Clip)| match extent {
            Some((_, from, to)) => c.start < to && c.end() > from,
            None => *j == self.now.clip,
        };
        let meant = clips.filter(meant).filter(|c| t.keys(c.1) && c.1.heard());
        meant.map(|c| (i, c.0)).collect()
    }
    /// Some edits need the sound of notes that only play live. Offers to bounce
    /// the clip, and to go on with the edit after that. True if it did.
    pub(super) fn print_first(
        &mut self,
        again: impl FnOnce(&mut Studio) -> Result<()> + 'static,
    ) -> Result<bool> {
        let i = self.now.track;
        let Err(why) = self.now.session.flat(i) else {
            return Ok(false);
        };
        if self.now.session.tracks[i].sound_at(self.now.clip) && self.first_clips(i).is_empty() {
            // It is audio already, whatever plays the notes beside it.
            return Ok(false);
        }
        if !why.is::<Unplayed>() || self.bounce_refusal().is_some() {
            return Err(why);
        }
        // Say it now if it cannot be done.
        self.first_order(i)?;
        let name = self.now.session.tracks[i].lane.name.clone();
        self.printer.held = None;
        self.printer.again = Some(Box::new(again));
        self.ask(entry::Ask {
            matter: entry::Matter::Bounce,
            title: format!("Bounce this clip of {name} first?"),
            lines: vec![
                match self.now.session.written(i) {
                    Ok(()) => "This edit works on audio. Clips repeat or cover others here.",
                    Err(_) => "This edit works on audio. The notes of this track play live.",
                }
                .into(),
                "The clip becomes audio, and the edit goes on. The other clips".into(),
                "stay as they are, and undo brings the notes back.".into(),
            ],
            choices: vec!["Bounce and go on", "Cancel"],
            at: 0,
        });
        self.status = why.to_string();
        Ok(true)
    }
    /// A bounce in place that takes as little as possible away from the clips.
    fn first_order(&self, i: usize) -> Result<Order> {
        let mut last = None;
        for point in Point::ALL {
            let order = Order {
                what: What::Clips(self.first_clips(i)),
                point,
                tail: Tail::None,
                returns: false,
            };
            match self.now.session.bounce_length(&order, true) {
                Ok(_) => return Ok(order),
                Err(e) => last = last.or(Some(e)),
            }
        }
        Err(last.unwrap_or_else(|| anyhow::anyhow!("Nothing plays here to bounce")))
    }
    pub(super) fn bounce_answer(&mut self, n: usize) -> Result<()> {
        if self.printer.held.is_some() {
            if n == 0 {
                return self.bounce_pass();
            }
            self.printer.held = None;
            self.status = "Nothing changed".into();
            return Ok(());
        }
        let again = self.printer.again.take();
        let Some(again) = again.filter(|_| n == 0) else {
            self.status = "Nothing changed".into();
            return Ok(());
        };
        self.bounce_ready()?;
        let i = self.now.track;
        let order = self.first_order(i)?;
        let name = self.now.session.tracks[i].lane.name.clone();
        self.bounce_start(order, Way::Inside, Source::Mute, name, Then::Again(again))
    }
    // ------------------------------------------------------------ its result

    pub(super) fn bounce_tick(&mut self) -> Result<()> {
        self.master_tick()?;
        if let Some(w) = &mut self.bounce {
            if self.status == w.status && !w.gauge.cancelled() {
                w.status = format!("{} • {}", w.doing, w.gauge);
                self.status.clone_from(&w.status);
            }
        }
        let (held, live) = (self.drag.is_some(), self.live.running);
        let taking = self.capturing();
        let ready = |w: &mut Worker| w.handle.is_finished() && !held && !taking && !live;
        let Some(w) = self.bounce.take_if(ready) else {
            return Ok(());
        };
        let gone = |_| Err(anyhow::anyhow!("The bounce stopped"));
        let done = w.handle.join().unwrap_or_else(gone);
        if w.gauge.cancelled() {
            self.status = "Cancelled. Nothing changed".into();
            return Ok(());
        }
        let done = done?;
        let whole = matches!(done, Made::Tracks(..) | Made::Inside(_) | Made::Files(_));
        let short = std::mem::take(&mut self.printer.short) && whole;
        if !matches!(done, Made::Files(_)) {
            self.release()?;
            self.finish_write();
            ensure!(w.id == self.now.id, CHANGED);
        }
        let tails = self.now.session.tails();
        match done {
            Made::Tracks(takes, source) => {
                let new =
                    self.arrange_change("Bounce to new track", |s| s.onto_tracks(&takes, source))?;
                self.pick_none();
                (self.now.track, self.now.clip) = (new.first().copied().unwrap_or(0), 0);
                self.reveal_row(session::folders::Row::Track(self.now.track));
                self.status = format!(
                    "Bounced to {}   •   Original {}   •   Ctrl+Z to undo",
                    if new.len() == 1 {
                        "a new track"
                    } else {
                        "new tracks"
                    },
                    match source {
                        Source::Mute => "muted",
                        Source::Keep => "still plays",
                    }
                );
            }
            Made::Inside(takes) => {
                let track = self.now.track;
                let start = |s: &Session, clip: usize| {
                    let t = s.tracks.get(track)?;
                    Some(t.lane.clips.get(clip)?.start)
                };
                let at = start(&self.now.session, self.now.clip);
                // An edit that waits for it wants the clip gone.
                let keep = self.bouncer().keep && !matches!(w.then, Then::Again(_));
                let made =
                    self.arrange_change("Bounce in place", |s| s.take_place(&takes, keep))?;
                // The clip that has the sound of the one selected before.
                if let (Some(at), Some(t)) = (at, self.now.session.tracks.get(track)) {
                    let own = made.iter().filter(|m| m.0 == track);
                    let own = own.filter_map(|m| match m.1 {
                        Place::Clip(j) => Some(j),
                        _ => None,
                    });
                    let covers = |j: &usize| {
                        let c = t.lane.clips.get(*j);
                        c.is_some_and(|c| c.start <= at && at < c.end() && c.heard())
                    };
                    let all = || 0..t.lane.clips.len();
                    let new = own.chain(all()).find(covers);
                    self.now.clip = new.unwrap_or(self.now.clip);
                }
                self.arrange.clips.clear();
                self.status = match (made.is_empty(), keep) {
                    (false, true) => "Bounced in place   •   What it was made of is kept, switched off",
                    _ => "Bounced in place   •   Ctrl+Z brings the original back",
                }
                .into();
            }
            Made::Files(mut files) => {
                // They stay from here on.
                let files = std::mem::take(&mut files.0);
                self.out_made(files.iter().cloned());
                let folder = files.first().and_then(|f| f.parent());
                let folder = folder.map_or(String::new(), |f| f.display().to_string());
                self.status = match &files[..] {
                    [one] => format!("Bounced to {} in {folder}", saving::short(one)),
                    all => format!("Bounced to {} files in {folder}", all.len()),
                };
            }
            Made::Joined(all) => {
                let here = all.iter().find(|j| j.track() == self.now.track);
                let clip = here.map(|j| j.clip);
                let n = all.len();
                self.arrange_change("Consolidate", |s| {
                    all.into_iter().try_for_each(|j| s.place_joined(j))
                })?;
                self.arrange.clips.clear();
                self.now.clip = clip.unwrap_or(self.now.clip);
                self.status = match n {
                    1 => "Consolidated into one clip   •   Ctrl+Z to undo".into(),
                    n => format!("Consolidated on {n} tracks   •   Ctrl+Z to undo"),
                };
            }
        }
        if self.now.session.tails() > tails {
            self.status += TAIL;
        }
        if short {
            self.status += "   •   Its hardware was heard to the end of the pass only";
        }
        match w.then {
            Then::Again(again) => again(self),
            _ => Ok(()),
        }
    }

    // ------------------------------------------------------------------ page

    pub fn open_bounce(&mut self) -> Result<()> {
        ensure!(!self.capturing(), commands::TAKING);
        // Slots and buses lose the focus to the page, and are still meant.
        let (focus, bus) = (self.bounce_focus(), self.bounce_bus());
        let about = (focus == From::Slots || bus.is_some()).then_some((focus, bus));
        self.action(Action::Tab(Tab::Tools(2)))?;
        self.printer.page = true;
        self.printer.about = about;
        self.status = INTRO.into();
        Ok(())
    }
    pub(super) fn bounce_folder_ask(&mut self) {
        let now = self.bouncer().folder.clone();
        let text = now.map_or(String::new(), |p| p.display().to_string());
        self.enter(
            entry::What::Bounces,
            "Folder for bounces and recordings",
            text,
            "A full path. Nothing takes the usual folder",
        );
    }
    pub(super) fn bounce_folder_set(&mut self, text: &str) -> Result<()> {
        let folder = match text {
            "" => None,
            text => {
                let dir = match (text.strip_prefix("~/"), std::env::var_os("HOME")) {
                    (Some(rest), Some(home)) => PathBuf::from(home).join(rest),
                    _ => PathBuf::from(text),
                };
                ensure!(dir.is_absolute(), "Type the whole path, from / on");
                ensure!(dir.is_dir(), "There is no folder {}", dir.display());
                Some(dir)
            }
        };
        self.bouncer_set(|s| s.folder = folder);
        self.status = format!("Files go to {}", self.bounce_folder()?.display());
        Ok(())
    }
    /// The rows for the Clip page that lead here.
    pub(super) fn bounce_rows(&self) -> [Tool; 4] {
        let g = "Bounce";
        [
            tool(g, "More settings", "Open", false),
            tool(g, "To new track", self.key_text("bounce.new-track"), false),
            tool(g, "In place", self.key_text("bounce.in-place"), false),
            tool(g, "Join selected", self.key_text("bounce.join"), false),
        ]
    }
    pub(super) fn bounce_row(&mut self, k: usize) -> Result<()> {
        match k {
            0 => self.open_bounce(),
            1 => self.bounce_go(Way::Tracks),
            2 => self.bounce_go(Way::Inside),
            _ => self.consolidate(),
        }
    }
    pub(super) fn bounce_tools(&self) -> Vec<Tool> {
        let set = self.bouncer();
        let running = self.bounce.as_ref().map(|w| w.gauge.to_string());
        let what = self.bounce_what();
        let source = match (set.from, &what) {
            (From::Focus, Ok((_, name))) => format!("Selected: {name}"),
            (_, Ok((_, name))) => name.clone(),
            (From::Clips, _) => "No clip".into(),
            (From::Time, _) => "No time marked".into(),
            (From::Slots, _) => "Empty slot".into(),
            _ => "Nothing".into(),
        };
        let tail = match set.tail {
            Tail::None => "None".into(),
            Tail::Bars(n) => arrange::count(n as usize, "bar"),
            Tail::Silent => "Until silent".to_string(),
        };
        let keep = set.source == Source::Keep;
        let g = "Bounce";
        let mut all = vec![
            tool(g, "To new track", self.key_text("bounce.new-track"), false),
            tool(g, "In place", self.key_text("bounce.in-place"), false),
            tool(g, "To files", self.key_text("bounce.files"), false),
            tool(
                g,
                "Cancel",
                running.unwrap_or(if self.master_ending() { "Stop" } else { "Idle" }.into()),
                self.bounce.is_some(),
            ),
            tool("Sound", "Source", source, set.from != From::Focus),
            tool("Sound", "Tap point", set.point.name(), false),
            tool("Sound", "Tail", tail, set.tail != Tail::None),
            tool(
                "Sound",
                "Folder sends",
                if set.returns { "With returns" } else { "Off" },
                set.returns,
            ),
            tool("Clips", "Back to clip", "‹", false),
            tool(
                "Clips",
                "Original",
                if keep { "Plays on" } else { "Muted" },
                keep,
            ),
            tool(
                "Clips",
                "Join selected",
                self.key_text("bounce.join"),
                false,
            ),
            tool(
                "Clips",
                "Old clip",
                if set.keep { "Kept, off" } else { "Removed" },
                set.keep,
            ),
        ];
        // The format is the one of the Export page, with its limits.
        let export = self.mastering_tools();
        all.extend(export.into_iter().skip(4).take(3).map(|t| Tool {
            group: "Files",
            ..t
        }));
        let folder = match &set.folder {
            Some(p) => saving::short(p),
            None => "Bounces".into(),
        };
        all.push(tool("Files", "Folder", folder, set.folder.is_some()));
        all.extend(self.master_rows());
        all.extend(self.split_rows());
        all
    }
    pub(super) fn bounce_tool(&mut self, k: usize, d: i32) -> Result<()> {
        match k {
            0 => self.bounce_go(Way::Tracks)?,
            1 => self.bounce_go(Way::Inside)?,
            2 => self.bounce_go(Way::Files)?,
            3 => self.bounce_cancel()?,
            4 => {
                self.bouncer_set(|s| s.from = turn(&From::ALL, s.from, d));
                self.status = match self.bounce_what() {
                    Ok((_, name)) => format!("Bounces {name}"),
                    Err(why) => why.to_string(),
                };
            }
            5 => {
                self.bouncer_set(|s| s.point = turn(&Point::ALL, s.point, d));
                self.status = match self.bouncer().point {
                    Point::Raw => "The clip itself, or what the instrument makes of its notes",
                    Point::Devices => "With every device, ahead of volume, pan and sends",
                    Point::Strip => "As the track leaves its fader, with volume and pan",
                }
                .into();
            }
            6 => self.bouncer_set(|s| {
                // Silent, none, then more and more bars.
                let most = MAX_BARS as i32;
                let now = match s.tail {
                    Tail::Silent => -1,
                    Tail::None => 0,
                    Tail::Bars(n) => n as i32,
                };
                s.tail = match (now + d).clamp(-1, most) {
                    -1 => Tail::Silent,
                    0 => Tail::None,
                    n => Tail::Bars(n as u32),
                }
            }),
            7 => {
                self.bouncer_set(|s| s.returns ^= true);
                self.status = "For folders and buses after their fader".into();
            }
            8 => {
                self.printer.page = false;
                self.panel.focus = None;
            }
            9 => self.bouncer_set(|s| {
                s.source = match s.source {
                    Source::Mute => Source::Keep,
                    Source::Keep => Source::Mute,
                }
            }),
            10 => self.consolidate()?,
            11 => {
                self.bouncer_set(|s| s.keep ^= true);
                self.status = match self.bouncer().keep {
                    true => "Clips bounced in place leave what they were made of beside them",
                    false => "Clips bounced in place are replaced",
                }
                .into();
            }
            12..=14 => self.mastering_tool(k - 8, d)?,
            15 => self.bounce_folder_ask(),
            16..=19 => self.master_tool(k - 16, d)?,
            k => self.split_row(k - 20, d)?,
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "bounce/tests.rs"]
mod tests;
