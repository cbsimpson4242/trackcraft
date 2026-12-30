// SPDX-License-Identifier: GPL-3.0-or-later
//! Note effects with files of their own, and what they share. Each keeps its
//! own memory, all of it taken when it is made.
use super::*;
use std::sync::atomic::{AtomicI64, AtomicU32, Ordering::Relaxed};

/// A running effect. Its events come out in the order of time, whichever way
/// time is divided.
pub(super) trait Extra: Send {
    /// A note comes in, at `e.at`. What it starts right away goes to `out`.
    fn take(&mut self, e: Event, now: &Now, out: &mut Vec<Event>);
    /// A controller or a movement of a note that sounds, which a patch before
    /// it has sent. They go on as they are, unless the notes come later.
    fn aside(&mut self, e: Event, out: &mut Vec<Event>) {
        out.push(e);
    }
    /// The next moment when it does something by itself.
    fn due(&self) -> Option<Time>;
    /// Do what is due at `t`.
    fn play(&mut self, t: Time, now: &Now, out: &mut Vec<Event>);
    fn idle(&self) -> bool;
    fn reset(&mut self);
    /// Its settings have moved. What it was given before stays as it is.
    fn turn(&mut self, m: &Make);
    /// Chords of another track, by the time they begin.
    fn chords(&mut self, _: &[(Time, u16)]) {}
    /// A note from elsewhere, for the one that takes them.
    fn give(&mut self, _: Event) {}
    /// A clip begins at this time. True if notes may come without any key.
    fn open(&mut self, _: Time) -> bool {
        false
    }
    /// The steps that its rows are at, for the picture.
    fn heads(&self) -> Option<rows::Heads> {
        None
    }
}
/// What an effect may know about the moment.
pub(super) struct Now<'a> {
    /// Add this to a time to get the place on the grid of the song: devices
    /// before this one may have held the notes back, and live keys count from
    /// any moment.
    pub grid: Time,
    pub board: Option<&'a Board>,
    pub keys: &'a Keys,
    /// How far ahead the song is of the grid, by the time from which that is
    /// so. None at all where both are the same.
    pub songs: &'a [(Time, Time)],
    /// Where moving settings are.
    pub turn: Option<Reading<'a>>,
}
impl Now<'_> {
    /// The key of the project for something that comes at `at`.
    pub fn key(&self, at: Time) -> Option<key::Key> {
        if let Some(board) = self.board {
            return board.key();
        }
        let i = self.keys.partition_point(|k| k.0 <= at + self.grid);
        self.keys.get(i.max(1) - 1).and_then(|k| k.1)
    }
    /// What has to be added to a time to get the place in the song, and the
    /// time at which that changes.
    pub fn song(&self, at: Time) -> (Time, Time) {
        let i = self.songs.partition_point(|s| s.0 <= at + self.grid);
        let by = self.songs.get(i.max(1) - 1).map_or(0, |s| s.1);
        let until = self.songs.get(i.max(1)).map(|s| s.0 - self.grid);
        (self.grid + by, until.unwrap_or(Time::MAX))
    }
}
/// What an effect is made from.
pub(super) struct Make<'a> {
    pub d: &'a Device,
    pub place: u64,
    pub seed: u64,
    /// How milliseconds become engine time.
    pub clock: &'a Clock,
    /// How long it holds notes back, whatever its settings come to.
    pub wait: Time,
    /// Its settings may move while it plays.
    pub moves: bool,
    /// It strums in a pattern, or may come to do so.
    pub strums: bool,
    /// The time from which on they hold.
    pub at: Time,
}
impl Make<'_> {
    pub fn on(&self, i: usize) -> bool {
        self.d.get(i) != 0
    }
    pub fn share(&self, i: usize) -> f64 {
        self.d.get(i) as f64 / 100.
    }
    /// A time that is set as a note value or in milliseconds.
    pub fn time(&self, how: usize, rate: usize, ms: usize) -> Lasting {
        match self.d.get(how) {
            0 => Lasting::Beats(RATES[self.d.get(rate) as usize].0 as Time * SUB),
            _ => Lasting::Time(self.d.get(ms) as f64),
        }
    }
}
/// A length that keeps to the beat, or so many milliseconds.
#[derive(Clone, Copy)]
pub(super) enum Lasting {
    Beats(Time),
    Time(f64),
}
impl Lasting {
    /// So many of it after a time.
    pub fn from(self, at: Time, count: Time, clock: &Clock) -> Time {
        match self {
            Self::Beats(t) => t * count,
            Self::Time(ms) if clock.winds() => clock.span(at, ms * count as f64),
            // Each of them is a whole number.
            Self::Time(ms) => clock.span(at, ms) * count,
        }
    }
}
pub(super) fn length(d: &Device, unit: f64, how: usize, rate: usize, ms: usize) -> Time {
    if d.get(how) == 0 {
        RATES[d.get(rate) as usize].0 as Time * SUB
    } else {
        (d.get(ms) as f64 * unit) as Time
    }
}
pub(super) const TIMING: &[&str] = &["Beats", "Time"];
/// What steps in pitch count.
pub(super) const COUNTS: &[&str] = &["Semitones", "Key notes"];

/// What the interface tells the effects of live keys: the chord on another
/// track and the key of the project at this moment, and where the song is. Read by the audio callback, so
/// neither side ever waits.
#[derive(Default)]
pub struct Board {
    /// A bit for each pitch class that is held.
    chord: AtomicU32,
    key: AtomicU32,
    /// Added to the clock of the effects to get the time of the song.
    shift: AtomicI64,
    now: AtomicI64,
}
impl Board {
    pub fn hold(&self, chord: u16) {
        self.chord.store(chord as u32, Relaxed);
    }
    pub(super) fn chord(&self) -> u16 {
        self.chord.load(Relaxed) as u16
    }
    /// The key of the project from now on.
    pub fn tune(&self, key: Option<key::Key>) {
        self.key.store(key::Key::pack(key), Relaxed);
    }
    pub fn key(&self) -> Option<key::Key> {
        key::Key::unpack(self.key.load(Relaxed))
    }
    /// The song is at this time now. Both clocks are read in blocks, so small
    /// differences are only followed slowly.
    pub fn sync(&self, song: Time, bpm: impl Into<Bpm>) {
        let (old, new) = (self.shift.load(Relaxed), song - self.now.load(Relaxed));
        let near = (new - old).abs() as f64 <= 25. * unit(bpm.into());
        let next = if near { old + (new - old) / 16 } else { new };
        self.shift.store(next, Relaxed);
    }
    pub(super) fn tick(&self, now: Time) {
        self.now.store(now, Relaxed);
    }
    pub(super) fn shift(&self) -> Time {
        self.shift.load(Relaxed)
    }
}

/// Events that wait for their time.
pub(super) struct Later {
    heap: BinaryHeap<Reverse<Event>>,
    /// Releases that still have to fit.
    owed: usize,
}
impl Later {
    pub fn new() -> Self {
        Self {
            heap: BinaryHeap::with_capacity(QUEUE),
            owed: 0,
        }
    }
    pub fn clear(&mut self) {
        self.heap.clear();
        self.owed = 0;
    }
    pub fn empty(&self) -> bool {
        self.heap.is_empty()
    }
    pub fn due(&self) -> Option<Time> {
        self.heap.peek().map(|e| e.0.at)
    }
    /// Whether a whole note still fits.
    pub fn room(&self) -> bool {
        self.heap.len() + self.owed + 2 <= QUEUE
    }
    /// A note whose release is not known yet.
    pub fn on(&mut self, e: Event) {
        self.heap.push(Reverse(e));
        self.owed += 1;
    }
    pub fn off(&mut self, at: Time, id: u64) {
        self.heap.push(Reverse(Event::off(at, id)));
        self.owed = self.owed.saturating_sub(1);
    }
    /// Something else than an attack that comes later as well.
    pub fn pass(&mut self, e: Event) {
        if self.heap.len() + self.owed < QUEUE {
            self.heap.push(Reverse(e));
        }
    }
    /// A note that ends by itself. Its attack goes out now.
    pub fn whole(&mut self, e: Event, len: Time, out: &mut Vec<Event>) {
        let len = len.max(1);
        out.push(e.lasting(len));
        self.heap.push(Reverse(Event::off(e.at + len, e.id)));
    }
    /// Releases that will be told of later, and how many there are in all.
    pub fn owe(&mut self, n: usize) {
        self.owed += n;
    }
    pub fn owes(&mut self, n: usize) {
        self.owed = n;
    }
    /// Whether this note still has to begin.
    pub fn begins(&self, id: u64) -> bool {
        self.heap.iter().any(|e| e.0.act == Act::On && e.0.id == id)
    }
    /// A note does not come after all. `open` says that its release was not
    /// known yet.
    pub fn cancel(&mut self, id: u64, open: bool) {
        self.heap.retain(|e| e.0.id != id);
        self.owed = self.owed.saturating_sub(open.into());
    }
    /// Notes that have not begun do not come.
    pub fn hush(&mut self) {
        self.heap.retain(|e| e.0.act != Act::On);
    }
    /// The note has ended before its time.
    pub fn cut(&mut self, id: u64) {
        self.heap.retain(|e| e.0.act != Act::Off || e.0.id != id);
    }
    pub fn play(&mut self, t: Time, out: &mut Vec<Event>) {
        while self.heap.peek().is_some_and(|e| e.0.at <= t) {
            out.extend(self.heap.pop().map(|e| e.0));
        }
    }
}

pub(super) fn build(m: &Make) -> Option<Box<dyn Extra>> {
    Some(match m.d.kind {
        Kind::Chord => Box::new(many::Many::new(m)),
        Kind::Echo => Box::new(again::Echo::new(m)),
        Kind::Repeats => Box::new(again::Repeats::new(m)),
        Kind::Transpose | Kind::Scale | Kind::Random => Box::new(shift::Shift::new(m)),
        Kind::Length => Box::new(keep::Length::new(m)),
        Kind::Latch => Box::new(keep::Latch::new(m)),
        Kind::Bend => Box::new(moves::Bend::new(m)),
        Kind::Bounce | Kind::Reflect => Box::new(hits::Hits::new(m)),
        Kind::Quantize => Box::new(grid::Quantize::new(m)),
        Kind::StepPlayer => Box::new(grid::Steps::new(m)),
        Kind::ChordFit => Box::new(chords::ChordFit::new(m)),
        Kind::NoteMap | Kind::Retune => Box::new(tuning::Tuning::new(m)),
        Kind::Delay => Box::new(moves::Delay::new(m)),
        Kind::ChannelFilter | Kind::ChannelMap => Box::new(moves::Channels::new(m)),
        Kind::Receiver => Box::new(receive::Receiver::new(m)),
        Kind::Rows => Box::new(rows::Rows::new(m)),
        Kind::Strum if m.strums => Box::new(strokes::Strokes::new(m)),
        _ => return None,
    })
}
pub(super) fn specs(kind: Kind) -> &'static [Spec] {
    match kind {
        Kind::Chord => many::SPECS,
        Kind::Echo => again::ECHO,
        Kind::Repeats => again::REPEATS,
        Kind::Transpose => shift::TRANSPOSE,
        Kind::Scale => shift::SCALE,
        Kind::Random => shift::RANDOM,
        Kind::Length => keep::LENGTH,
        Kind::Latch => keep::LATCH,
        Kind::Bend => moves::BEND,
        Kind::Bounce => hits::BOUNCE,
        Kind::Reflect => hits::REFLECT,
        Kind::Quantize => grid::QUANTIZE,
        Kind::StepPlayer => grid::STEPS,
        Kind::ChordFit => chords::SPECS,
        Kind::NoteMap => tuning::MAP,
        Kind::Retune => tuning::RETUNE,
        Kind::Delay => moves::DELAY,
        Kind::ChannelFilter => moves::PASS,
        Kind::ChannelMap => moves::SEND,
        Kind::Receiver => receive::SPECS,
        Kind::Rows => rows::SPECS,
        kind => nest::specs(kind),
    }
}
/// Whether a device takes the key of the project.
pub(super) fn follows(d: &Device) -> bool {
    match d.kind {
        Kind::Chord => many::follows(d),
        Kind::Echo => d.get(again::echo::KEY) != 0,
        Kind::Transpose | Kind::Scale | Kind::Random => shift::follows(d),
        Kind::Reflect => d.get(hits::KEY) != 0,
        Kind::StepPlayer => d.get(grid::steps::KEY) != 0,
        Kind::ChordFit => d.get(0) == chords::KEY || d.get(4) == chords::STAY,
        Kind::NoteMap => d.get(tuning::MAP_FOLLOW) != 0,
        Kind::Retune => d.get(tuning::FOLLOW) != 0,
        Kind::Rows => d.get(rows::all::KEY) != 0,
        _ => false,
    }
}
/// How long a device holds every note back to be able to play some earlier.
/// `unit` is the most engine time that a millisecond can take.
pub(super) fn wait(d: &Device, unit: f64) -> Time {
    match d.kind {
        Kind::Quantize => grid::wait(d),
        Kind::Humanize => early::wait(d, unit),
        _ => 0,
    }
}
/// Longest time by which a device can outlast what it was given.
pub(super) fn tail(d: &Device, unit: f64) -> Time {
    match d.kind {
        Kind::Chord => many::tail(d, unit),
        Kind::Echo => again::tail(d, unit),
        Kind::Bounce | Kind::Reflect => hits::tail(d, unit),
        Kind::Quantize => grid::reach(d),
        Kind::Delay => {
            let one = length(d, unit, 0, 1, 2);
            one * (1 + d.get(3) as Time)
        }
        _ => 0,
    }
}
