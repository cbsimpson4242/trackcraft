// SPDX-License-Identifier: GPL-3.0-or-later
//! Launching clips while the transport runs, and reading each track's audio.
use super::{
    deck::{bank, Launch, Reel, Take},
    live::report::Report,
    modulation::run::Tap,
    *,
};
use session::{
    launcher::{
        road::{Gauge, Road},
        rounds::line_after,
        Lap, Mode, Quantum,
    },
    sequence::Moving,
    Section,
};
use std::{
    cell::RefCell,
    collections::VecDeque,
    sync::{Arc, Mutex},
};

pub(super) mod again;
mod hand;
pub use hand::Places;

/// Transitions another thread may miss before the oldest are forgotten.
const TAPPED: usize = 4 * crate::session::MAX_TRACKS;

// The worker has rendered ahead of the speakers. Only expose transitions
// once the device has consumed audio on the far side of the boundary.
pub(super) struct Feedback {
    rx: mpsc::Receiver<Launch>,
    pending: RefCell<Waiting>,
    /// The last one of every track that was heard.
    pub last: RefCell<super::carry::Heard>,
    /// Tracks that got new slots since somebody asked.
    pub banked: RefCell<Vec<usize>>,
}
/// Announced transitions in order of their frames.
#[derive(Default)]
pub struct Waiting(VecDeque<Launch>);
impl Waiting {
    pub fn push(&mut self, event: Launch) {
        self.0
            .retain(|e| e.frame != event.frame || e.track != event.track);
        if !event.void {
            let at = self.0.partition_point(|e| e.frame <= event.frame);
            self.0.insert(at, event);
        }
    }
    /// Take what happened before frame `at`.
    pub fn take(&mut self, at: u64) -> impl Iterator<Item = Launch> + '_ {
        let n = self.0.partition_point(|e| e.frame < at);
        self.0.drain(..n)
    }
    pub fn iter(&self) -> impl Iterator<Item = &Launch> {
        self.0.iter()
    }
}

impl Feedback {
    pub fn new(rx: mpsc::Receiver<Launch>) -> Self {
        Self {
            rx,
            pending: RefCell::default(),
            last: RefCell::default(),
            banked: RefCell::default(),
        }
    }
    fn heard(&self, at: u64) -> Vec<Launch> {
        let all: Vec<_> = self.waiting().take(at).collect();
        let mut last = self.last.borrow_mut();
        for e in &all {
            last.insert(e.track, e.clone());
        }
        all
    }
    /// What has been told and not heard yet.
    pub fn waiting(&self) -> std::cell::RefMut<'_, Waiting> {
        let mut pending = self.pending.borrow_mut();
        self.rx.try_iter().for_each(|e| pending.push(e));
        pending
    }
}

/// Shared by the worker, the editor and the MIDI clock.
#[derive(Default)]
pub struct Board {
    /// How the engine counts. Everybody else counts as the project does, and
    /// what leaves here is told in frames of it.
    road: Road,
    /// Frames of the engine and of the project for launches that were asked for
    /// at some frame.
    plans: Mutex<VecDeque<(u64, u64)>>,
    /// Performance frame of the engine up to which audio is rendered.
    horizon: AtomicU64,
    /// The scene that was launched last, if one was, with its frame.
    scene: AtomicU64,
    /// Rendering ends, also while a device or a test still holds the queue.
    pub(super) halted: AtomicBool,
    tap: Mutex<VecDeque<Launch>>,
    /// Notes for instruments outside.
    pub(super) midi: Mutex<VecDeque<midiout::Pulse>>,
    /// Messages of devices in the chains.
    pub(super) letters: Mutex<VecDeque<(midiout::letters::Seat, midiout::letters::Letter)>>,
    /// What plug-ins sent, for a recording of it.
    pub(super) heard: Mutex<VecDeque<hosted::Sent>>,
    pub recording: AtomicBool,
}
/// Launches at chosen frames that are remembered.
const PLANS: usize = 256;
impl Board {
    pub(super) fn new(road: Road) -> Self {
        Self {
            road,
            ..Self::default()
        }
    }
    pub(super) fn gauge(&self) -> &Gauge {
        &self.road.gauge
    }
    pub fn horizon(&self) -> u64 {
        self.gauge().over(self.horizon.load(Relaxed))
    }
    /// The frame of the engine for a launch at a frame of the project.
    fn planned(&self, frame: u64) -> u64 {
        let own = self.gauge().own(frame);
        if self.gauge().back(own) != frame {
            if let Ok(mut all) = self.plans.lock() {
                all.retain(|p| p.0 != own);
                if all.len() == PLANS {
                    all.pop_front();
                }
                all.push_back((own, frame));
            }
        }
        own
    }
    /// The frame of the project that one of the engine stands for.
    pub(super) fn told(&self, at: u64) -> u64 {
        let plans = self.plans.lock().ok();
        let plan = plans.and_then(|all| all.iter().find(|p| p.0 == at).map(|p| p.1));
        plan.unwrap_or_else(|| self.road.told(at))
    }
    /// A launch as the project has it.
    pub(super) fn tell(&self, mut e: Launch) -> Launch {
        let rate = e.rate;
        if rate != Rate::FILE {
            (e.frame, e.first) = (self.told(e.frame), self.told(e.first));
            (e.from, e.open) = (rate.back(e.from), rate.back(e.open));
            let due = e.on.as_mut().and_then(|on| on.due.as_mut());
            for at in due.into_iter().chain(&mut e.gone) {
                *at = self.told(*at);
            }
            e.rate = Rate::FILE;
            let kept = e.clip.as_ref().and_then(|c| c.cue().kept.clone());
            e.clip = kept.or(e.clip);
        }
        e
    }
    /// The scene that was launched last, and the frame that it began on.
    pub(super) fn scene(&self) -> Option<(usize, u64)> {
        let (scene, at) = super::scenes::Scenes::heard(self.scene.load(Relaxed))?;
        Some((scene, self.told(at)))
    }
    /// Pass on what the last block announced.
    pub(super) fn publish(
        &self,
        graph: &Graph,
        news: &mpsc::Receiver<Launch>,
        tx: &mpsc::Sender<Launch>,
    ) {
        self.horizon.store(graph.now, Relaxed);
        self.scene.store(graph.scenes.told(), Relaxed);
        let mut fresh: Vec<_> = news.try_iter().collect();
        if graph.pool.is_some() {
            // Tracks that mix at the same time announce in any order.
            fresh.sort_by_key(|e| e.track);
        }
        fresh.into_iter().for_each(|e| self.announce(e, tx));
    }
    pub(super) fn announce(&self, e: Launch, tx: &mpsc::Sender<Launch>) {
        let e = self.tell(e);
        if let Ok(mut tap) = self.tap.lock() {
            if tap.len() == TAPPED {
                tap.pop_front();
            }
            tap.push_back(e.clone());
        }
        let _ = tx.send(e);
    }
    /// Announcements for the one thread that follows along.
    pub fn drain(&self) -> Vec<Launch> {
        self.tap
            .lock()
            .map(|mut t| t.drain(..).collect())
            .unwrap_or_default()
    }
}

/// New slots for one track that keeps playing. `same` promises that whatever
/// the old file held is still in the new one.
pub struct Bank {
    track: usize,
    slots: deck::Slots,
    clips: Vec<session::Clip>,
    follow: u8,
    reel: Option<Reel>,
    /// How the track plays its notes now, unless it has none.
    notes: Option<notes::Notes>,
    take: Option<Take>,
    play: session::notefx::Play,
    same: bool,
    /// The patch again, if the new notes ask for more of it than the old ones.
    patch: Option<patching::Change>,
    /// The same for every chain in a container, in the order of its engine.
    inner: Vec<Bank>,
    /// What plays goes on as it is until its next round.
    later: bool,
}
impl Bank {
    /// The same for a scout of the track, which only reads.
    pub(super) fn scout(&mut self) -> Self {
        let played = self.notes.as_ref().is_some_and(notes::Notes::live);
        Self {
            track: self.track,
            slots: self.slots.clone(),
            clips: self.clips.clone(),
            follow: self.follow,
            reel: self.reel.as_mut().map(|r| r.scout(played)),
            notes: None,
            take: self.take.clone(),
            play: self.play,
            same: self.same,
            patch: None,
            inner: vec![],
            later: self.later,
        }
    }
    pub(super) fn track(&self) -> usize {
        self.track
    }
    pub(super) fn play_live(&mut self, haste: &session::stretch::Haste) -> Result<()> {
        if let Some(reel) = &mut self.reel {
            reel.play_live(haste)?;
        }
        self.inner.iter_mut().try_for_each(|b| b.play_live(haste))
    }
    /// See `carry.rs`.
    pub(super) fn prepare(
        &mut self,
        place: Option<super::carry::Place>,
        until: std::time::Instant,
    ) -> Result<()> {
        if let (Some(reel), Some(place)) = (&mut self.reel, place) {
            deck::prepare(place, (&self.slots, &self.clips), reel, until)?;
        }
        let mut inner = self.inner.iter_mut();
        inner.try_for_each(|b| b.prepare(place, until))
    }
    /// Its notes come from elsewhere, on every level.
    pub(super) fn open(&mut self) {
        self.notes.iter_mut().for_each(|n| n.open());
        self.inner.iter_mut().for_each(Self::open);
    }
    /// Opens the track's file again only where it is another one. `s` has the
    /// settings that all tracks share.
    pub(super) fn new(
        track: usize,
        old: Option<&session::Track>,
        new: &session::Track,
        s: &Session,
    ) -> Result<Self> {
        let (s, new) = (&*s.awake(), &*new.awake());
        let kept = old.is_some_and(|t| t.same_audio(new));
        let plugin = new.lane.plugin.as_ref().filter(|_| !new.lane.bypass);
        let outside = !midiout::Tap::outboard(track, new, s.rate).is_empty();
        let external = new.lane.midi.output.is_some() || outside;
        let plays = plugin.is_some_and(plugins::Plugin::instrument);
        let rigged = new.lane.rig_played().is_some_and(|r| !r.kind.beside());
        let hosted = plays || external || rigged || new.lane.hollow();
        let mut notes = notes::Notes::prepare(s, new, hosted, s.sections().into())?;
        if let Some(notes) = notes.as_mut().filter(|_| external) {
            notes.whole = true;
        }
        if let Some(notes) = notes.as_mut() {
            notes.ends =
                sound::volts::score::asked(&new.lane.sound).then(|| Vec::with_capacity(1024));
        }
        // `s` may have another state of this track. Its settings are what
        // moves, so they come from the one that is about to play.
        let mut own;
        let s = match s.tracks.get(track) {
            Some(t) if std::ptr::eq(t, new) || t.lane == new.lane => s,
            _ => {
                own = s.clone();
                *own.tracks.get_mut(track).context("Choose a track")? = new.clone();
                &own
            }
        };
        let mut lines = automation::lines(s, automation::Owner::Track(track));
        let live = moving(s, track, hosted, &mut notes, &mut lines)?;
        let inner = rig::banks(s, track, old, new)?;
        let was = old.is_some_and(|t| automation::moves(&t.lane));
        let fresh = !kept || live.is_some() || was;
        let reel = fresh.then(|| new.media.reader_at(s.rate)).transpose()?;
        let tape = new.tape.as_ref().filter(|_| fresh);
        let tape = tape.map(|m| m.reader_at(s.rate)).transpose()?;
        let reel = reel.map(|media| Reel::new(media, live).with(tape));
        let wider =
            new.lane.modular.active() && patching::pans(new) && !old.is_some_and(patching::pans);
        let patch = wider.then(|| patching::Change::of(s, track)).transpose()?;
        Ok(Self {
            track,
            slots: bank(&new.lane),
            clips: s.spelled(new).laid().into_owned(),
            follow: new.lane.follow,
            reel,
            notes,
            take: None,
            play: s.play,
            same: old.is_some_and(|t| new.continues(t)),
            patch,
            inner,
            later: false,
        })
    }
}
/// Let the settings of a track's own instrument move. Notes that are played
/// live take them along, unless a plug-in plays them. Others sound as they are
/// written, which is what this returns a player for.
pub(super) fn moving(
    s: &Session,
    track: usize,
    hosted: bool,
    notes: &mut Option<notes::Notes>,
    lines: &mut Vec<automation::Line>,
) -> Result<Option<session::Live>> {
    let dials = automation::note_lines(s, track, lines);
    if let Some(notes) = notes {
        notes.dial(dials);
    }
    let mut mine = automation::take(lines, automation::Param::played);
    if mine.is_empty() || hosted {
        return Ok(None);
    }
    let t = &s.tracks[track];
    let collected = matches!(&t.lane.sequence, Some(s) if s.patch.is_some());
    let moving = if collected {
        let dials = automation::dials(s, track, mine);
        let patch = t.lane.sequence.as_ref().and_then(|q| q.patch.as_ref());
        if patch.is_some_and(|p| instruments::chooses_tables(p.kind, dials.iter().map(|d| d.1))) {
            // Playing notes must not be the first to use one.
            instruments::warm();
        }
        Moving::dials(dials, s.rate)
    } else {
        Moving::new(automation::tone_lines(s, track, &mut mine), s.rate)
    };
    match notes.as_mut().filter(|n| n.turns()) {
        Some(notes) => {
            notes.steer(moving);
            Ok(None)
        }
        None => session::Live::new(t, moving).map(Some),
    }
}
pub enum Command {
    Launch(Option<usize>, Option<usize>),
    /// The same for a slot the second way.
    Second(Option<usize>, usize),
    /// A slot was pressed, or let go.
    Press(usize, usize),
    /// Pressed for the second way to launch.
    Other(usize, usize),
    Release(usize, usize),
    /// Back to the arrangement, or silent, on one track or every launched one.
    Return(Option<usize>),
    Halt(Option<usize>),
    /// The same for tracks from one to another: a slot, silence with `stop`, or
    /// the arrangement.
    Among {
        tracks: (usize, usize),
        slot: Option<usize>,
        stop: bool,
        /// The same for the automation clips of a bus.
        bus: Option<u16>,
        second: bool,
    },
    /// One transition on a frame that was chosen before.
    Plan {
        track: usize,
        slot: Option<usize>,
        stop: bool,
        frame: u64,
    },
    Cancel(usize),
    /// The clip that plays starts again, see `Playback::again`.
    Again {
        track: usize,
        from: Option<u64>,
        now: bool,
    },
    Quantum(Quantum),
    /// What the project says of launches besides.
    Habits(session::launcher::Habits),
    /// What follows each scene.
    Scenes(Vec<Option<session::follow::Follow>>),
    Bank(Box<Bank>),
    /// Other automation clips for one row.
    Sweep(Box<movers::Stock>),
}

/// A slot to launch together with the transport, on one track or on all.
pub type Opening = Option<(Option<usize>, usize)>;

impl Playback {
    #[allow(dead_code)] // Only Classic plays without a shared device.
    pub fn configured(s: &Session, start: u64, cycle: bool, config: &AudioConfig) -> Result<Self> {
        Self::opened(s, start, cycle, config, None)
    }
    #[cfg(test)]
    pub(super) fn prepare(
        s: &Session,
        start: u64,
        cycle: bool,
        rate: u32,
        buffer: usize,
    ) -> Result<(Self, Speaker)> {
        Self::prime(s, start, cycle, rate, buffer, None, Default::default())
    }
    pub(super) fn command(&self, c: Command) -> Result<()> {
        ensure!(!self.done(), "Playback has stopped");
        self.changes
            .send(Update::Live(c))
            .map_err(|_| anyhow!("Playback already rendered"))
    }
    fn filled(&self, track: Option<usize>, slot: usize) -> bool {
        let slots = self.slots.borrow();
        let mut banks = slots.iter().enumerate();
        banks.any(|(i, bank)| track.is_none_or(|t| t == i) && bank.get(slot) == Some(&true))
            || self.sweeps_at(track, slot)
    }
    pub fn launch(&self, track: Option<usize>, slot: Option<usize>) -> Result<()> {
        ensure!(slot.is_none_or(|j| self.filled(track, j)), "Empty slot");
        self.command(Command::Launch(track, slot))
    }
    /// Launch a slot the second way.
    pub fn second(&self, track: Option<usize>, slot: usize) -> Result<()> {
        ensure!(self.filled(track, slot), "Empty slot");
        self.command(Command::Second(track, slot))
    }
    /// Press a slot for the second way to launch. It is let go like any other.
    pub fn press_second(&self, track: usize, slot: usize) -> Result<()> {
        ensure!(self.filled(Some(track), slot), "Empty slot");
        self.command(Command::Other(track, slot))
    }
    /// Press or let go of one slot, as its launch mode has it.
    pub fn press(&self, track: usize, slot: usize, down: bool) -> Result<()> {
        ensure!(self.filled(Some(track), slot), "Empty slot");
        self.command(if down {
            Command::Press(track, slot)
        } else {
            Command::Release(track, slot)
        })
    }
    pub fn give_back(&self, track: Option<usize>) -> Result<()> {
        self.command(Command::Return(track))
    }
    pub fn halt(&self, track: Option<usize>) -> Result<()> {
        self.command(Command::Halt(track))
    }
    /// Launch a slot on the tracks from one to another that have it, or stop
    /// what is launched there, or give them back. They all go together.
    pub fn among(
        &self,
        tracks: (usize, usize),
        bus: Option<u16>,
        slot: Option<usize>,
        stop: bool,
        second: bool,
    ) -> Result<()> {
        let any = |j: usize| {
            let row = bus.map(|id| session::launcher::Rail::Bus(id).number());
            let mut rows = (tracks.0..=tracks.1).chain(row);
            rows.any(|i| self.filled(Some(i), j))
        };
        ensure!(slot.is_none_or(any), "Empty slots");
        self.command(Command::Among {
            tracks,
            slot,
            stop,
            bus,
            second,
        })
    }
    pub fn cancel(&self, track: usize) -> Result<()> {
        self.command(Command::Cancel(track))
    }
    pub fn plan(&self, track: usize, slot: Option<usize>, stop: bool, frame: u64) -> Result<()> {
        let frame = self.board.planned(frame);
        self.command(Command::Plan {
            track,
            slot,
            stop,
            frame,
        })
    }
    pub fn set_quantum(&self, q: Quantum) -> Result<()> {
        self.command(Command::Quantum(q))
    }
    pub fn set_habits(&self, h: session::launcher::Habits) -> Result<()> {
        self.command(Command::Habits(h))
    }
    /// What follows each scene, from now on.
    pub fn follow_scenes(&self, s: &Session) -> Result<()> {
        self.command(Command::Scenes(scenes::follows(s)))
    }
    /// The next launch point at least `ahead` frames past what is rendered.
    pub fn next_boundary(&self, q: Quantum, ahead: u64) -> u64 {
        let done = self.board.gauge().over(self.board.horizon.load(Relaxed));
        let from = done.max(self.start) + ahead;
        self.boundary_after(from, q)
    }
    /// The next launch point after a chosen frame.
    pub fn boundary_after(&self, frame: u64, q: Quantum) -> u64 {
        line_after(&self.sections, self.lap(), frame, q)
    }
    /// The frame a number of whole bars after another one. From a bar line that
    /// is a bar line, and from anywhere else as many beats as the bars have. A
    /// new tempo or meter on the way counts.
    pub fn bars_after(&self, frame: u64, bars: u8) -> u64 {
        let line = |at| self.boundary_after(at, Quantum::Bar);
        if frame == 0 || line(frame - 1) == frame {
            return (0..bars).fold(frame, |at, _| line(at));
        }
        session::follow::after(&self.sections, self.lap(), frame, bars.into(), 0)
    }
    /// Whether the song gets so short that it would be over here, or nearly.
    pub(super) fn cut_short(&self, s: &Session) -> bool {
        let made = self.board.gauge().back(self.board.horizon.load(Relaxed));
        let end = s.end();
        end < self.end.get() && end < made + session::RATE as u64
    }
    /// Whether another state of the session can take over without a restart.
    pub fn carries(&self, s: &Session) -> bool {
        !self.done()
            && self.end.get() == s.end()
            && self.own == s.chosen
            && self.bpm == s.bpm
            && (!self.cycle || self.range == s.cycle_range())
            && self.slots.borrow().len() == s.tracks.len()
            && self.sections == s.sections()
    }
    /// Give a track new slots, clips, notes and audio without interrupting it.
    pub fn bank(
        &self,
        track: usize,
        old: &session::Track,
        new: &session::Track,
        s: &Session,
    ) -> Result<()> {
        let bank = match self.own == Rate::FILE {
            true => Bank::new(track, Some(old), new, s)?,
            false => Self::recast(track, old, new, s)?,
        };
        self.install(track, new, bank)
    }
    /// The same for a recording that is a scratch file of its own.
    pub fn bank_tape(
        &self,
        track: usize,
        t: &session::Track,
        slot: usize,
        tape: &session::takes::Tape,
        skip: i64,
        s: &Session,
    ) -> Result<()> {
        let clip = t.lane.launched(slot).context("Empty slot")?;
        let mut bank = match self.own == Rate::FILE {
            true => Bank::new(track, Some(t), t, s)?,
            false => Self::recast(track, t, t, s)?,
        };
        let file = tape.original()?.filter(|_| tape.rate() == self.own);
        let file = file.map_or_else(|| tape.file(), Ok)?;
        let (offset, skip) = (self.own.long(clip.offset), self.own.signed(skip));
        bank.take = Some(Take::raw(file, slot, offset, skip));
        self.install(track, t, bank)
    }
    /// New slots at the rate of the engine, for one state of a track in place of
    /// another.
    fn recast(track: usize, old: &session::Track, new: &session::Track, s: &Session) -> Result<Bank> {
        let with = |t: &session::Track| -> Result<Session> {
            let mut s = s.clone();
            *s.tracks.get_mut(track).context("Choose a track")? = t.clone();
            Ok(s.at_own().into_owned())
        };
        let (old, s) = (with(old)?, with(new)?);
        Bank::new(track, Some(&old.tracks[track]), &s.tracks[track], &s)
    }
    fn install(&self, track: usize, t: &session::Track, mut bank: Bank) -> Result<()> {
        self.prepare_bank(track, &mut bank)?;
        let filled = filled_slots(&t.lane);
        *self
            .slots
            .borrow_mut()
            .get_mut(track)
            .context("Choose a track")? = filled;
        self.feedback.banked.borrow_mut().push(track);
        self.command(Command::Bank(Box::new(bank)))
    }
    /// What goes on from another playback. It is told once, as it was heard
    /// before.
    pub fn resumed(&self) -> Vec<Launch> {
        self.feedback.heard(self.start + 1)
    }
    pub fn drain_launches(&self) -> Vec<Launch> {
        self.feedback.heard(self.performed())
    }
    /// Tracks whose slots have changed under what plays there since the last
    /// call, and the frame from which that counts.
    pub fn drain_banked(&self) -> (Vec<usize>, u64) {
        let all = self.feedback.banked.take();
        (all, self.next_boundary(Quantum::Off, 0))
    }
    /// What has been announced but not heard yet, in order.
    pub fn queued(&self) -> Vec<Launch> {
        self.feedback.pending.borrow().iter().cloned().collect()
    }
    /// Frames played, counting on over loops and past the arrangement's end.
    /// Starts at the frame where playback began.
    pub fn performed(&self) -> u64 {
        self.limited(self.begun())
    }
    pub(super) fn limited(&self, at: u64) -> u64 {
        if self.cycle {
            at
        } else {
            let done = self.board.gauge().back(self.board.horizon.load(Relaxed));
            at.min(self.end.get().max(done))
        }
    }
    /// What repeats, when playback runs in a loop.
    pub fn lap(&self) -> Option<Lap> {
        let (from, to) = self.range;
        self.cycle.then_some(Lap { from, to })
    }
    /// A handle on the running clock for other threads.
    pub fn clock(&self) -> Clock {
        Clock {
            own: self.own,
            stats: self.stats.clone(),
            board: self.board.clone(),
            sections: self.sections.clone().into(),
            rate: self.rate,
            start: self.start,
            first: self.first,
            intro: self.intro,
            lap: self.lap(),
        }
    }
}
pub(super) fn filled_slots(lane: &session::Lane) -> Vec<bool> {
    (0..lane.slot_count())
        .map(|j| !lane.rest.track && lane.slot(j).is_some_and(|c| !c.off))
        .collect()
}

/// A frame, and when it is at the speakers.
#[derive(Clone, Copy, Debug)]
pub struct Heard {
    /// Performance frame. Keeps its fraction at any device rate.
    pub frame: f64,
    /// All that the device has asked for until then, whoever played, in frames
    /// at the rate of files. Nothing but the device moves this.
    pub device: f64,
    pub at: std::time::Instant,
    /// Performance frames for each frame of the device.
    pub pace: f64,
}

/// The frames a device has consumed, with the moment it asked for them.
#[derive(Clone)]
pub struct Clock {
    stats: Arc<Stats>,
    pub board: Arc<Board>,
    pub sections: Arc<[Section]>,
    rate: u32,
    /// The rate of the engine, and the frame at which it began there, behind
    /// so many of a count-in. All that is told is in frames of the project.
    own: Rate,
    pub start: u64,
    first: u64,
    intro: u64,
    pub lap: Option<Lap>,
}
impl Clock {
    /// The place in the project after so many frames of the engine.
    fn place(&self, frames: f64) -> f64 {
        // Before the start during a count-in.
        let at = self.first as f64 + frames - self.intro as f64;
        self.board.gauge().back_at(at)
    }
    /// Performance frame and when it was current. None before the first
    /// callback. The frame keeps its fraction at any device rate.
    pub fn read(&self) -> Option<(f64, std::time::Instant)> {
        let (frames, at) = self.stats.pulse.read()?;
        let frames = frames as f64 * self.own.f64() / self.rate as f64;
        Some((self.place(frames), at))
    }
    /// The one that was played as frame `at` of a shared device. Fails unless
    /// the playback is on one.
    pub(super) fn beside(&self, at: i64, rate: u32) -> Option<f64> {
        let zero = self.stats.zero().filter(|_| self.rate == rate)?;
        let frames = (at - zero) as f64 * self.own.f64() / rate as f64;
        Some(self.place(frames))
    }
    /// The same frame, and when it is at the speakers, as the device tells.
    pub fn heard(&self) -> Option<Heard> {
        let (frames, at, call) = self.stats.pulse.read_call()?;
        let (rate, own) = (self.rate as f64, self.own.f64());
        let since = at.saturating_duration_since(call.at).as_secs_f64();
        Some(Heard {
            frame: self.place(frames as f64 * own / rate),
            device: call.asked as f64 * Rate::FILE.f64() / rate + since * Rate::FILE.f64(),
            at: at + std::time::Duration::from_secs_f64(call.ahead as f64 / rate),
            pace: 1. + self.stats.steer.load(Relaxed) as f64 * 1e-9,
        })
    }
    /// Seconds of sound that the device has got already, but not played.
    pub fn ahead(&self) -> f64 {
        let call = self.stats.pulse.read_call();
        call.map_or(0., |(_, _, c)| c.ahead as f64 / self.rate as f64)
    }
    /// The same at some moment near now, also before the start.
    pub fn count_at(&self, at: std::time::Instant) -> Option<f64> {
        let (frame, then) = self.read()?;
        let ahead = at.saturating_duration_since(then).as_secs_f64();
        let behind = then.saturating_duration_since(at).as_secs_f64();
        Some(frame + (ahead.min(0.25) - behind) * Rate::FILE.f64())
    }
    /// The performance frame at some moment near now.
    pub fn frame_at(&self, at: std::time::Instant) -> Option<f64> {
        let (frame, then) = self.read()?;
        let ahead = at.saturating_duration_since(then).as_secs_f64();
        let behind = then.saturating_duration_since(at).as_secs_f64();
        // A device that stopped asking does not run on for long.
        Some((frame + (ahead.min(0.25) - behind) * Rate::FILE.f64()).max(self.start as f64))
    }
    /// Performance frames that the device has taken. Before the start during a
    /// count-in, as far as that can be told.
    pub(super) fn performed(&self) -> u64 {
        let taken = elapsed(self.stats.frames.load(Relaxed), self.rate, self.own.hz());
        let at = (self.first + taken).saturating_sub(self.intro);
        self.board.gauge().back(at)
    }
    /// The frame of the output at which a performance frame is heard.
    pub(super) fn output_frame(&self, frame: u64) -> u64 {
        let ahead = self.board.gauge().own(frame).saturating_sub(self.first) + self.intro;
        let (from, to) = (u128::from(self.own.hz()), u128::from(self.rate));
        (u128::from(ahead) * to).div_ceil(from) as u64
    }
    /// Timeline frame of a performance frame.
    pub fn timeline(&self, frame: u64) -> u64 {
        self.lap.map_or(frame, |lap| lap.timeline(frame))
    }
}

/// Tells tracks which lap of the loop a span belongs to.
pub(super) struct Laps {
    at: u64,
    last: Option<(usize, u64)>,
}
impl Laps {
    pub fn new(at: u64) -> Self {
        Self { at, last: None }
    }
    /// Performance minus timeline frames. Spans come in order, each for every
    /// audible track in turn.
    pub fn shift(&mut self, track: usize, span: &std::ops::Range<i64>) -> u64 {
        if let Some((_, len)) = self.last.filter(|(t, _)| track <= *t) {
            self.at += len;
        }
        self.last = Some((track, (span.end - span.start) as u64));
        self.at - span.start as u64
    }
}
/// Count a finished block, also for tracks that did not render.
pub(super) fn finish_block(now: &mut u64, frames: usize, sources: &mut [Source]) {
    *now += frames as u64;
    for s in sources {
        s.catch_up(*now);
    }
}

impl Graph {
    pub(super) fn delay(&self) -> u64 {
        let own = self.sources.iter().map(Source::foremost).max();
        let other = self.joint.as_ref().map_or(0, |j| j.delay);
        own.unwrap_or(0).max(other)
    }
    /// Launch on the very first frame, before anything is rendered.
    pub(super) fn open_with(&mut self, opening: Opening, tx: impl Into<Report>) {
        self.open_by(opening, false, tx);
    }
    /// The same the second way.
    pub(super) fn open_by(&mut self, opening: Opening, second: bool, tx: impl Into<Report>) {
        let tx = &tx.into();
        let Some((track, slot)) = opening else { return };
        if let (None, Some(first)) = (track, self.sources.first()) {
            let begin = first.deck.begin;
            self.scenes.start(slot, begin, Some(&first.deck), tx);
        }
        self.open_movers(opening, second, tx);
        for i in 0..self.sources.len() {
            let s = &mut self.sources[i];
            let deck = &mut s.deck;
            if track.is_none_or(|t| t == i) && deck.mode(slot).is_some() {
                deck.report = Some(tx.clone()).filter(|_| !s.away);
                let go = |d: &mut deck::Deck| d.queue_by(Some(slot), false, d.begin, second);
                go(deck);
                s.follow_decks(&mut |d| go(d));
                self.copies(i, &mut |s| go(&mut s.deck));
            }
        }
    }
    /// The same on some tracks that lie together. No scene begins with that.
    pub(super) fn open_among(
        &mut self,
        ((first, last), bus): ((usize, usize), Option<u16>),
        slot: usize,
        second: bool,
        tx: impl Into<Report>,
    ) {
        let tx = &tx.into();
        for i in first..=last {
            self.open_by(Some((Some(i), slot)), second, tx);
        }
        let row = bus.map(|id| session::launcher::Rail::Bus(id).number());
        if row.is_some() {
            self.open_movers(Some((row, slot)), second, tx);
        }
    }
    /// Seed the random next actions.
    pub(super) fn seed(&mut self, seed: u64) {
        for i in 0..self.sources.len() {
            let s = &mut self.sources[i];
            s.deck.seed = seed.wrapping_add((i as u64).wrapping_mul(0xA076_1D64_78BD_642F));
            let seed = s.deck.seed;
            s.follow_decks(&mut |d| d.seed = seed);
            self.copies(i, &mut |s| s.deck.seed = seed);
        }
        for m in &mut self.movers {
            let n = m.rail.number() as u64;
            m.deck.seed = seed.wrapping_add(n.wrapping_mul(0xA076_1D64_78BD_642F));
        }
        self.scenes.seed(!seed);
    }
    /// Run on past the arrangement while clips are launched, and end with it
    /// once every track is back.
    pub(super) fn open_end(&mut self) {
        let busy = self.busy();
        let end = self.end + self.tail;
        let most = self.rate.most();
        let apart = self.joint.is_some();
        if !busy && self.limit == end && !apart || self.sources.iter().any(|s| s.deck.lap.is_some()) {
            return;
        }
        let limit = self
            .decks()
            .map(|deck| match deck.busy() {
                true => deck.needs().unwrap_or(most),
                // Devices with a latency have it read some time before.
                false => deck.turned(),
            })
            .fold(end, u64::max)
            .min(most);
        // The other part is told when the song ends, and not where this one is.
        let (limit, busy) = match &mut self.joint {
            Some(j) => j.agree(self.now, most, (limit, busy)),
            None => (limit, busy),
        };
        // Blocks may have been run past the end already to get buses in time.
        let past = if busy { self.ahead.past } else { 0 };
        let at = (self.cursor.position() + past) as u64;
        let limit = limit.max(at).min(most);
        if limit != self.limit {
            if busy {
                self.ahead.go_on();
            }
            self.limit = limit;
            self.cursor = Transport::new(0..limit as i64).unwrap();
            self.cursor.seek(at as i64).unwrap();
        }
    }
    #[cfg(test)]
    pub(super) fn queue(
        &mut self,
        track: Option<usize>,
        slot: Option<usize>,
        tx: impl Into<Report>,
    ) {
        let tx = &tx.into();
        self.launch(track, slot, (false, false), tx);
    }
    /// The last two say whether a track falls silent without a slot, and
    /// whether this is the second way.
    fn launch(
        &mut self,
        track: Option<usize>,
        slot: Option<usize>,
        (stop, second): (bool, bool),
        tx: &Report,
    ) {
        let after = self.now + self.delay();
        for i in 0..self.sources.len() {
            let source = &mut self.sources[i];
            if source.away && source.scout.is_none() {
                continue;
            }
            let silent = source.away;
            let deck = &mut source.deck;
            if track.is_some_and(|t| t != i) || slot.is_some_and(|j| deck.mode(j).is_none()) {
                continue;
            }
            let frame = deck.boundary(after, deck.quantum_by(slot, second));
            if deck.lap.is_none() && frame >= self.rate.most() {
                continue;
            }
            deck.report = Some(tx.clone()).filter(|_| !silent);
            deck.queue_by(slot, stop, frame, second);
            source.follow_decks(&mut |d| d.queue_by(slot, stop, frame, second));
            self.copies(i, &mut |s| s.deck.queue_by(slot, stop, frame, second));
        }
        if slot.is_some() {
            self.launch_movers(track, slot, (stop, second), tx);
        }
        if let (None, Some(j), Some(first)) = (track, slot, self.sources.first()) {
            let at = first.deck.boundary(after, first.deck.quantum);
            self.scenes.start(j, at, Some(&first.deck), tx);
        }
    }
    /// A track again, wherever others take its notes.
    pub(super) fn copies(&mut self, track: usize, f: &mut dyn FnMut(&mut Source)) {
        self.sources.iter_mut().for_each(|s| s.copies(track, f));
    }
    pub(super) fn command(&mut self, c: Command, tx: impl Into<Report>) {
        let tx = &tx.into();
        match c {
            Command::Launch(track, slot) => self.launch(track, slot, (false, false), tx),
            Command::Second(track, slot) => self.launch(track, Some(slot), (false, true), tx),
            Command::Return(track) | Command::Halt(track) => {
                let stop = matches!(c, Command::Halt(_));
                if track.is_none() {
                    self.scenes.end();
                }
                for i in 0..self.sources.len() {
                    let wanted = track.is_none_or(|t| t == i);
                    if wanted && self.sources[i].deck.busy() {
                        self.launch(Some(i), None, (stop, false), tx);
                    }
                }
                self.launch_movers(track, None, (stop, false), tx);
            }
            Command::Among {
                tracks,
                slot,
                stop,
                bus,
                second,
            } => {
                let way = (stop && slot.is_none(), second);
                for i in tracks.0..=tracks.1 {
                    let busy = self.sources.get(i).is_some_and(|s| s.deck.busy());
                    if slot.is_some() || busy {
                        self.launch(Some(i), slot, way, tx);
                    }
                    if slot.is_none() {
                        self.launch_movers(Some(i), None, way, tx);
                    }
                }
                if let Some(id) = bus {
                    let row = Some(session::launcher::Rail::Bus(id).number());
                    self.launch_movers(row, slot, way, tx);
                }
            }
            Command::Press(i, j) | Command::Other(i, j) => {
                let second = matches!(c, Command::Other(..));
                if self.press_mover(i, j, second, tx) {
                    return;
                }
                let Some(deck) = self.sources.get(i).map(|s| &s.deck) else {
                    return;
                };
                let on = deck.destined() == Some(j);
                match on && deck.mode(j) == Some(Mode::Toggle) {
                    true => self.launch(Some(i), None, (true, second), tx),
                    false => self.launch(Some(i), Some(j), (false, second), tx),
                }
            }
            Command::Release(i, j) => self.let_go(i, j, tx),
            Command::Plan {
                track,
                slot,
                stop,
                frame,
            } => {
                let here = |s: &&mut Source| !s.away || s.scout.is_some();
                if let Some(s) = self.sources.get_mut(track).filter(here) {
                    s.deck.report = Some(tx.clone()).filter(|_| !s.away);
                    s.all(&mut |s| s.deck.plan(slot, stop, frame));
                }
                self.copies(track, &mut |s| s.deck.plan(slot, stop, frame));
            }
            Command::Cancel(i) => {
                if let Some(s) = self.sources.get_mut(i) {
                    s.all(&mut |s| s.deck.cancel(None));
                }
                self.copies(i, &mut |s| s.deck.cancel(None));
                self.cancel_movers(i);
            }
            Command::Quantum(q) => {
                self.quantize_movers(q);
                (0..self.sources.len()).for_each(|i| self.copies(i, &mut |s| s.deck.quantum = q));
                let sources = self.sources.iter_mut();
                sources.for_each(|s| s.all(&mut |s| s.deck.quantum = q));
            }
            Command::Habits(h) => {
                self.movers.iter_mut().for_each(|m| m.deck.habits = h);
                (0..self.sources.len()).for_each(|i| self.copies(i, &mut |s| s.deck.habits = h));
                let sources = self.sources.iter_mut();
                sources.for_each(|s| s.all(&mut |s| s.deck.habits = h));
            }
            Command::Scenes(follows) => {
                let deck = self.sources.first().map(|s| &s.deck);
                self.scenes.change(follows, deck, self.now + self.delay());
            }
            Command::Again { track, from, now } => {
                match session::launcher::Rail::numbered(track) {
                    Some(_) => self.again_mover(track, from, now, tx),
                    None => self.again(track, from, now, tx),
                }
            }
            Command::Sweep(new) => self.stock(*new, tx),
            Command::Bank(b) => {
                let b = *b;
                let Some(s) = self.sources.get_mut(b.track) else {
                    return;
                };
                let track = b.track;
                s.deck.report = Some(tx.clone()).filter(|_| !s.away);
                let b = match b.later {
                    true => s.hold(b),
                    false => {
                        // It holds whatever an earlier one waited with.
                        s.all(&mut |s| s.held = None);
                        Some(b)
                    }
                };
                let Some(b) = b else { return };
                if let Some(change) = s.renew(b) {
                    self.patch(track, Way::default(), change);
                }
            }
        }
    }
    /// Go on from another graph of the same tracks. True if clips are launched
    /// and the cursor may lie past the arrangement.
    pub(super) fn adopt(&mut self, old: &mut Graph) -> bool {
        self.now = old.now;
        // Whoever listens to other tracks takes their last block along.
        old.overhear();
        (self.heard, old.heard) = (true, true);
        let pairs = self.sources.iter_mut().zip(&mut old.sources);
        // What one of them does not play has nothing to go on with.
        for (new, old) in pairs {
            if !new.away && !old.away {
                new.adopt(old);
            } else if new.away && (!old.away || old.scout.is_some()) {
                new.shadow(old);
            }
        }
        self.adopt_movers(old);
        let deck = self.sources.first().map(|s| &s.deck);
        self.scenes
            .adopt(&old.scenes, deck, self.now + self.delay());
        self.open_end();
        self.limit > self.end + self.tail
    }
}

/// Points joined by lines, or held. The gain envelope of a clip reads this,
/// and so did the older envelopes of a track.
pub fn automation(points: &[(u64, f32)], frame: u64, stepped: bool) -> f32 {
    let i = points.partition_point(|&(x, _)| x <= frame);
    if stepped && i > 0 {
        return points[i - 1].1;
    }
    match (i.checked_sub(1).map(|j| points[j]), points.get(i)) {
        (Some((x, a)), Some(&(y, b))) => a + (b - a) * ((frame - x) as f32 / (y - x) as f32),
        (Some((_, a)), _) => a,
        (_, Some(&(_, b))) => b,
        _ => 1.,
    }
}

impl Source {
    /// The same for the decks of every chain inside.
    pub(super) fn follow_decks(&mut self, f: &mut dyn FnMut(&mut deck::Deck)) {
        for c in self.inner() {
            c.source.all(&mut |s| f(&mut s.deck));
        }
    }
    /// Play other slots, clips and notes. Returns a patch that they need.
    fn renew(&mut self, b: Bank) -> Option<patching::Change> {
        let old = b.reel.map(|mut new| {
            new.follow(&mut self.reel);
            std::mem::replace(&mut self.reel, new)
        });
        self.clips = b.clips;
        match (&mut self.notes, b.notes) {
            (Some(now), Some(new)) => now.follow(new),
            (now, new) => *now = new,
        }
        self.deck.play = b.play;
        self.deck.install(b.slots, b.follow, b.take, old, b.same);
        self.told = None;
        self.tie_again();
        for (c, b) in self.inner().zip(b.inner) {
            if let Some(change) = c.source.renew(b) {
                c.source.change(change);
            }
        }
        b.patch
    }
    /// Tell what automation follows from performance frame `at` on.
    fn tell(&mut self, at: u64) {
        if self.deck.again {
            // What played here is known already.
            return;
        }
        let shift = self.deck.shift;
        let now = (self.deck.turns, shift);
        if self.told == Some(now) {
            return;
        }
        self.told = Some(now);
        let scene = self.deck.scene();
        self.visit(&mut |l| l.enter(at, shift, &scene));
    }
    /// Frames of media read before they are heard: the latency of a hosted
    /// plug-in and of the sound devices.
    pub(super) fn ahead(&self) -> u64 {
        if let Some(scout) = &self.scout {
            return scout.ahead;
        }
        if self.feed.is_some() || self.prompt {
            return 0;
        }
        let host = self.host.as_ref().map_or(0, plugins::Host::latency);
        let lag = if self.rack.free() { self.lag() } else { 0 };
        host as u64 + (self.rack.ahead() + lag) as u64
    }
    /// Tell the connectors that the next frames are only a run-up.
    fn run_up(&self, frames: u64) {
        self.hubs.iter().for_each(|h| h.run_up(frames));
        self.gauges.iter().for_each(|l| l.run_up(frames));
    }
    pub(super) fn read(&mut self, span: std::ops::Range<i64>, dst: &mut [f32]) -> Result<()> {
        let delay = self.ahead() as i64;
        let hosted = self.scout.as_ref().map_or(self.host.is_some(), |s| s.hosted);
        if delay > 0 && !hosted {
            return self.read_on(span, delay as u64, dst);
        }
        let was = self.played;
        let jump = self.jumps(&span);
        let soft = jump && self.softly(was);
        if jump && !soft {
            // Prime with exactly the declared latency at startup, seeks and loop wraps.
            let mut at = span.start;
            let mut scratch = [0f32; BLOCK * 2];
            self.run_up(delay as u64);
            self.rack.run_up(delay as usize);
            while at < span.start + delay {
                let n = (span.start + delay - at).min(BLOCK as i64);
                let buf = &mut scratch[..n as usize * 2];
                buf.fill(0.);
                self.process(at..at + n, buf, at == span.start)?;
                at += n;
            }
            self.rack.rewind(delay as usize);
        }
        self.process(
            span.start + delay..span.end + delay,
            dst,
            jump && delay == 0 && !soft,
        )
    }
    /// As `read` for sound devices with a latency. They hear the timeline just
    /// as it will be played, also over the point where a loop starts over, so
    /// the arrangement and whatever is launched on it stay exact. Only the
    /// start and a new graph need a run-up.
    fn read_on(&mut self, span: std::ops::Range<i64>, delay: u64, dst: &mut [f32]) -> Result<()> {
        let from = span.start as u64 + self.deck.shift;
        if self.played != Some(from + delay) {
            let mut scratch = [0f32; BLOCK * 2];
            let mut at = 0;
            self.run_up(delay);
            self.rack.run_up(delay as usize);
            (self.next, self.played) = (None, None);
            while at < delay {
                let n = (delay - at).min(BLOCK as u64);
                let buf = &mut scratch[..n as usize * 2];
                buf.fill(0.);
                self.follow(from + at, span.start as u64, buf)?;
                at += n;
            }
            self.rack.rewind(delay as usize);
        }
        self.follow(from + delay, span.start as u64, dst)
    }
    /// Read on from performance frame `from`, while the cursor is at timeline
    /// frame `cursor`.
    fn follow(&mut self, mut from: u64, cursor: u64, dst: &mut [f32]) -> Result<()> {
        let shift = self.deck.shift;
        let lap = self.deck.lap;
        let lap = lap.filter(|lap| lap.timeline(cursor + shift) == cursor);
        let mut rest = dst;
        while !rest.is_empty() {
            let (at, room) = match lap {
                Some(lap) => (lap.timeline(from), lap.wrap(from) - from),
                None => (from - shift, u64::MAX),
            };
            let n = room.min(rest.len() as u64 / 2);
            let (part, tail) = std::mem::take(&mut rest).split_at_mut(n as usize * 2);
            rest = tail;
            self.deck.shift = from - at;
            let span = at as i64..(at + n) as i64;
            let was = self.played;
            let jump = self.jumps(&span);
            let soft = jump && self.softly(was);
            self.process(span, part, jump && !soft)?;
            from += n;
        }
        self.deck.shift = shift;
        Ok(())
    }
    /// Whether what a hand holds sounds on over a jump, which then is none for
    /// whatever plays it. The frames before the jump ended at `was`.
    fn softly(&mut self, was: Option<u64>) -> bool {
        let holds = self.notes.as_ref().is_some_and(notes::Notes::holds);
        let (Some(was), true) = (was, holds) else {
            return false;
        };
        // What counts the frames of the song is still told that they changed.
        self.lapped = true;
        self.moved_on = Some(was);
        true
    }
    /// Whether these frames do not follow the last ones. A launched clip runs
    /// on when the arrangement below it loops.
    fn jumps(&mut self, span: &std::ops::Range<i64>) -> bool {
        let (from, to) = (
            span.start as u64 + self.deck.shift,
            span.end as u64 + self.deck.shift,
        );
        let follows = self.next == Some(span.start);
        self.lapped = !follows && self.played == Some(from) && self.deck.launched();
        self.next = Some(span.end);
        self.played = Some(to);
        !follows && !self.lapped
    }

    fn process(&mut self, span: std::ops::Range<i64>, dst: &mut [f32], jump: bool) -> Result<()> {
        if let Some(audio) = self.scout.as_ref().map(|s| s.audio) {
            return self.scan(span, audio, dst);
        }
        if jump {
            self.synth.reset();
        }
        let mut at = span.start;
        while at < span.end {
            let section =
                self.sections[self.sections.partition_point(|s| s.frame <= at as u64) - 1];
            let end = if section.end > self.rate.most() {
                span.end
            } else {
                span.end.min(section.end as i64)
            };
            let buf = &mut dst[(at - span.start) as usize * 2..(end - span.start) as usize * 2];
            if let Some(m) = &mut self.modulation {
                m.open(at as u64 + self.deck.shift, self.deck.shift, &section);
            }
            if let Some(notes) = &mut self.notes {
                notes.shift = self.deck.shift;
                if let Some(was) = self.moved_on.take() {
                    notes.move_on(was, at as u64 + self.deck.shift);
                }
                notes.begin(at as u64 + self.deck.shift, jump && at == span.start);
                if jump && at == span.start {
                    let taps = self.external.iter_mut().chain(&mut self.outboard);
                    taps.for_each(|tap| tap.jump(at as u64 + self.deck.shift));
                }
            }
            let first = at == span.start;
            let lapped = first && std::mem::take(&mut self.lapped);
            if let Some(host) = self.host.as_mut().filter(|_| self.instrument) {
                if (jump && first) || at as u64 == section.frame || lapped || !section.steady() {
                    host.timing(at as u64, section, jump && first)?;
                }
            }
            let begins = jump && first;
            self.lead_in(at as u64, section, begins, lapped);
            self.input(at..end, buf, section, begins)?;
            if !self.instrument {
                self.effect(at as u64, buf, jump && first, lapped)?;
            }
            self.whole(buf);
            at = end;
        }
        Ok(())
    }
    /// Add the clips of audio that come in behind what plays the notes.
    fn come_in(&mut self, dst: &mut [f32]) {
        if let Some(aside) = &mut self.aside {
            aside.join(dst);
        }
    }
    /// What followers hear of the track is all of it, also what comes in
    /// behind the devices.
    fn whole(&mut self, buf: &[f32]) {
        let own = self.aside.as_mut().and_then(|a| a.keep(buf.len()));
        let Some(own) = own else {
            return self.hear(Tap::Whole, buf);
        };
        let mut all = [0.; BLOCK * 2];
        let all = &mut all[..buf.len()];
        for ((y, a), b) in all.iter_mut().zip(buf).zip(own) {
            *y = a + b;
        }
        self.hear(Tap::Whole, all);
    }
    /// Run a hosted effect on frames read from `at` on. Behind devices with a
    /// latency they are some way into the past, and so is the song for it.
    fn effect(&mut self, mut at: u64, buf: &mut [f32], jump: bool, lapped: bool) -> Result<()> {
        let Some(host) = &mut self.host else {
            return Ok(());
        };
        let late = self.rack.delay() as u64;
        let mut first = true;
        let mut rest = buf;
        while !rest.is_empty() {
            let here = at.saturating_sub(late);
            let section = self.sections[self.sections.partition_point(|s| s.frame <= here) - 1];
            let left = if section.end > self.rate.most() {
                u64::MAX
            } else {
                section.end + late - at
            };
            let n = left.min(rest.len() as u64 / 2);
            let (part, tail) = std::mem::take(&mut rest).split_at_mut(n as usize * 2);
            rest = tail;
            let turns = here == section.frame || !section.steady();
            if (first && (jump || lapped)) || turns && at >= late {
                host.moved(at, here, section, first && jump)?;
            }
            if let Some(m) = &self.modulation {
                m.hear(Tap::Hosted, part);
            }
            host.process(part)?;
            first = false;
            at += n;
        }
        Ok(())
    }
    /// Whether clips on the main way are heard. Hosted instruments and notes
    /// played live leave the stored audio out.
    pub(super) fn plays_clips(&self) -> bool {
        !self.notes.as_ref().is_some_and(notes::Notes::live) && self.may_play_clips()
    }
    /// The same if the notes were not played live.
    pub(super) fn may_play_clips(&self) -> bool {
        let audio = !self.instrument && self.external.is_none() && !self.hollow;
        audio && self.rig.as_ref().is_none_or(|r| r.beside)
    }
    fn input(
        &mut self,
        span: std::ops::Range<i64>,
        dst: &mut [f32],
        section: session::Section,
        jump: bool,
    ) -> Result<()> {
        let (start, end, shift) = (span.start as u64, span.end as u64, self.deck.shift);
        let audio = self.plays_clips();
        let mut at = start;
        if let Some(aside) = &mut self.aside {
            aside.begin(dst.len());
        }
        while at < end {
            let range = (at + shift, self.held_until(at + shift, end + shift));
            let until = self.deck.advance(range.0, range.1, self.notes.as_mut());
            self.tell(range.0);
            self.reel.begin((range.0, until), shift);
            let to = until - shift;
            let first = (at - start) as usize * 2;
            let dst = &mut dst[first..(to - start) as usize * 2];
            self.deck.mix(
                (range.0, until),
                &self.clips,
                &mut self.reel,
                self.notes.as_mut(),
                (audio, first),
                self.aside.as_deref_mut(),
                dst,
            )?;
            at = to;
        }
        self.deck.look_ahead(end + shift, &self.clips, &mut self.reel)?;
        if let Some(outside) = self.outside.as_mut().filter(|o| o.on) {
            match self.aside.as_mut().filter(|_| outside.behind) {
                Some(aside) => outside.add(aside.beside.part(0..dst.len())),
                None => outside.add(dst),
            }
        }
        if let Some(feed) = &mut self.feed {
            feed.run(dst);
        }
        self.welcome(span.clone())?;
        if let Some(notes) = &mut self.notes {
            notes.finish(end + shift);
        }
        // Ahead of the note effects, whose settings it moves as well.
        self.sway((start + shift, end + shift), shift, &section, jump);
        if self.tells() {
            return Ok(());
        }
        if let Some(notes) = &mut self.notes {
            for p in &mut self.players {
                p.run(notes, (end - start) as usize)?;
            }
            for tap in self.external.iter_mut().chain(&mut self.outboard) {
                tap.take(start + shift, end + shift, shift, notes);
            }
            self.note_players(start + shift);
            let notes = self.notes.as_mut().context("Missing notes")?;
            if self.instrument {
                dst.fill(0.);
                let (midi, long) = self.heard.take(start, end, &self.players);
                let host = self.host.as_mut().context("Missing instrument host")?;
                let feed = plugins::Feed {
                    midi,
                    long,
                    lifts: &notes.lifts,
                    brings: &notes.brings,
                    now: (start + shift) as i64,
                    sides: match &mut self.sides {
                        Some(sides) => sides.take(dst.len() / 2),
                        None => Default::default(),
                    },
                };
                host.process_fed(dst, &notes.events, &notes.touches, feed)?;
                if let Some(outs) = &mut self.outs {
                    outs.take(host, dst.len() / 2);
                }
                self.heard.note(host, start + shift);
            } else if self.external.is_none() && !self.hollow {
                notes.render(dst);
            }
        }
        // A container that hears what the track plays is an effect to that.
        let patched = self.patched();
        let effect = self.rig.as_ref().is_some_and(|r| r.beside);
        if effect && !patched {
            self.come_in(dst);
        }
        if let Some(rig) = &mut self.rig {
            rig.play(span.clone(), shift, dst, self.notes.as_ref())?;
        }
        if let Some(notes) = &self.notes {
            self.cut.run(&notes.cuts, dst, self.rate);
        }
        if !effect && !patched {
            self.come_in(dst);
        }
        self.hear(Tap::Played, dst);
        if let Some(ear) = &mut self.ear {
            ear.hear(false, start + shift, dst);
        }
        self.synth.section(section);
        if let Some(notes) = &self.notes {
            for &(key, channel) in &notes.channels {
                self.synth.channel(key, channel);
            }
            for &(key, touch) in &notes.tells {
                self.synth.touch(key, touch);
            }
            self.synth.follow(&notes.touches);
        }
        self.synth.process(
            dst,
            self.notes.as_ref().map_or(&[], |n| n.events.as_slice()),
            span.start as u64,
        );
        if patched {
            self.come_in(dst);
        }
        // Whoever listens to a side input hears that alone, without the clips of
        // audio of the track.
        if let (Some(over), Some(sides)) = (&mut self.over, &self.sides) {
            sides.show(over, self.rate, dst);
        }
        for p in &mut self.players {
            if let Some(over) = &mut p.over {
                p.sides.show(over, self.rate, dst);
            }
        }
        self.hear(Tap::Patched, dst);
        if let Some(ear) = &mut self.ear {
            ear.hear(true, start + shift, dst);
        }
        if self.instrument && self.envelope.late() > 0 {
            // The plug-in's sound comes late, and may be in an earlier tempo.
            let late = self.envelope.late();
            let mut at = start;
            while at < end {
                let here = at.saturating_sub(late);
                let old = self.sections[self.sections.partition_point(|s| s.frame <= here) - 1];
                let to = end.min(old.end.saturating_add(late));
                let part = (at - start) as usize * 2..(to - start) as usize * 2;
                self.envelope.process(&mut dst[part], at, old);
                at = to;
            }
        } else {
            self.envelope.process(dst, start, section);
        }
        if let Some(raw) = &mut self.raw {
            raw.write(dst);
        }
        self.spouts().iter_mut().for_each(|s| s.write(dst.len()));
        self.hear(Tap::Came, dst);
        self.rack.section(section);
        if let Some(notes) = &self.notes {
            self.rack.play(&notes.events);
            self.rack.score(notes);
        }
        self.rack.stamp(start + shift);
        self.rack.process(dst, start);
        self.rack.trouble()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn feedback_only_reports_the_last_choice_after_audio_passes_the_boundary() {
        let (tx, rx) = mpsc::channel();
        let feedback = Feedback::new(rx);
        let event = |slot| Launch {
            frame: 123,
            slot,
            ..Launch::default()
        };
        for slot in [Some(0), Some(1), None] {
            tx.send(event(slot)).unwrap();
        }
        assert!(feedback.heard(123).is_empty());
        assert_eq!(feedback.heard(124), vec![event(None)]);
        assert!(feedback.heard(125).is_empty());
        // A launch that was taken back is never heard.
        tx.send(event(Some(2))).unwrap();
        tx.send(Launch {
            void: true,
            ..event(Some(2))
        })
        .unwrap();
        assert!(feedback.heard(200).is_empty());
    }
    #[test]
    fn beat_grid_does_not_drift() {
        use session::launcher::grid_after;
        for bpm in 30..=300 {
            for n in [1, 2, 7, 100, 10000] {
                let beat = |i: u64| (i * 60 * RATE as u64 + bpm as u64 / 2) / bpm as u64;
                assert_eq!(grid_after(beat(n) - 1, bpm, 4, Rate::FILE), beat(n));
                assert_eq!(grid_after(beat(n), bpm, 4, Rate::FILE), beat(n + 1));
            }
        }
    }
}
