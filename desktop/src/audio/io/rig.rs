// SPDX-License-Identifier: GPL-3.0-or-later
//! One open device that playback, monitors, recordings, hardware devices and
//! the test signal share, with all of its channels.
//!
//! A sound system calls two halves of this from its callbacks: the `Outlet`
//! fills a block of every output channel, the `Intake` takes a block of every
//! input channel. Whoever wants to play or to listen is boxed on another thread
//! and handed over through a queue, and comes back through another one to be
//! freed, so the callbacks never allocate, lock or wait.
//!
//! Both halves count the frames of the device. On a system that gives and takes
//! them in the same callback one number is one moment. Elsewhere the distance
//! between the two counts is measured once, from the moments of many callbacks,
//! and then stays as long as the device is open.
use super::{
    ports::MOST,
    wiring::{ways, Feed, Section, Way, STRANDS},
    *,
};
use std::{
    sync::{atomic::AtomicI64, Mutex, MutexGuard, Weak},
    time::Instant,
};

/// Players and listeners at one time.
const SLOTS: usize = 8;
/// Frames that are worked on at a time, however many a device asks for.
pub const CHUNK: usize = 512;
/// How long a device that nobody uses stays open.
const REST: Duration = Duration::from_secs(3);
/// How often to look whether a device has come back.
const RETRY: Duration = Duration::from_secs(2);
/// How far a gain moves in one frame.
const RAMP: f32 = 1. / 480.;

// -------------------------------------------------------------------- health

/// What the callbacks tell about themselves and the device.
pub struct Health {
    /// Frames before the current block, and when it was asked for.
    pub(super) played: pulse::Pulse,
    pub(super) heard: pulse::Pulse,
    /// Output frame minus input frame of one moment.
    gap: AtomicI64,
    /// Since the program started, on any device.
    dropouts: AtomicU64,
    callbacks: AtomicU64,
    /// Share of the time between callbacks that they take, and the worst.
    load: AtomicU32,
    worst: AtomicU32,
    /// Frames the device tells about each way.
    pub(super) late_out: AtomicU32,
    pub(super) late_in: AtomicU32,
    /// Frames of one callback, as it is now.
    pub(super) block: AtomicU32,
    /// A stream, by its side, does not go on. The device may still be there.
    trouble: [AtomicBool; 2],
}
const UNKNOWN: i64 = i64::MIN;
impl Default for Health {
    fn default() -> Self {
        Self {
            played: Default::default(),
            heard: Default::default(),
            gap: AtomicI64::new(UNKNOWN),
            dropouts: Default::default(),
            callbacks: Default::default(),
            load: Default::default(),
            worst: Default::default(),
            late_out: Default::default(),
            late_in: Default::default(),
            block: Default::default(),
            trouble: Default::default(),
        }
    }
}
impl Health {
    pub fn gap(&self) -> Option<i64> {
        Some(self.gap.load(Relaxed)).filter(|g| *g != UNKNOWN)
    }
    /// Tell that one side has stopped.
    pub(super) fn stumble(&self, side: To) {
        self.trouble[side as usize].store(true, Relaxed);
    }
    pub(super) fn drop_out(&self) {
        self.dropouts.fetch_add(1, Relaxed);
    }
    fn worked(&self, took: Duration, frames: usize, rate: u32) {
        let share = took.as_secs_f32() * rate as f32 / frames.max(1) as f32;
        let old = f32::from_bits(self.load.load(Relaxed));
        self.load
            .store((old + (share - old) * 0.05).to_bits(), Relaxed);
        self.worst.fetch_max(share.to_bits(), Relaxed);
        self.callbacks.fetch_add(1, Relaxed);
    }
}

// ------------------------------------------------------------------- the way out

/// The first frame of a gap in the queue, and how many are missing.
pub(in crate::audio) type Hole = (u64, u64);
pub(in crate::audio) type Holes = Producer<Hole>;

struct Route {
    way: Way,
    now: f32,
}
/// Something that plays: the engine, a monitor or a test signal.
pub(in crate::audio) struct Player {
    speaker: Speaker,
    /// Strands side by side in its queue.
    width: usize,
    /// The strand that notes played by hand and previews join.
    cue: usize,
    routes: Vec<Route>,
    /// Tells hardware returns where silence took the place of the queue.
    holes: Vec<Holes>,
    /// An empty queue is a dropout.
    strict: bool,
}
impl Player {
    /// With the ways that its strands take on a device with so many channels.
    pub fn new(
        speaker: Speaker,
        feeds: &mut Vec<Feed>,
        section: &Section,
        channels: usize,
        holes: Vec<Holes>,
        strict: bool,
    ) -> Result<(Self, Vec<Way>)> {
        let width = feeds.len();
        let cue = feeds.iter().position(|f| *f == Feed::Cue);
        // Without a strand of its own the preview gets the one behind the last.
        if cue.is_none() {
            feeds.push(Feed::Cue);
        }
        ensure!(feeds.len() < STRANDS, "Too many outputs are in use");
        let all = ways(section, feeds, channels);
        let route = |way: &Way| Route {
            way: *way,
            now: way.gain,
        };
        let player = Self {
            speaker,
            width,
            cue: cue.unwrap_or(width),
            routes: all.iter().map(route).collect(),
            holes,
            strict,
        };
        Ok((player, all))
    }
    #[cfg(test)]
    pub fn speaker(&self) -> &Speaker {
        &self.speaker
    }
    #[cfg(test)]
    pub fn width(&self) -> usize {
        self.width
    }
    /// One callback of a device that nobody else plays on.
    #[cfg(test)]
    pub fn turn(&mut self, out: &mut [f32], channels: usize) {
        let stats = self.speaker.stats.clone();
        stats.pulse.beat(stats.frames.load(Relaxed));
        out.fill(0.);
        let frames = out.len() / channels;
        let n = self.add(out, channels, 0);
        self.settle(0, frames, n, &Health::default());
        out.iter_mut().for_each(|x| *x = x.clamp(-1., 1.));
    }
    fn rewire(&mut self, mut routes: Vec<Route>) -> Vec<Route> {
        for new in &mut routes {
            let same = |r: &&Route| {
                (r.way.mark, r.way.strand, r.way.channels)
                    == (new.way.mark, new.way.strand, new.way.channels)
            };
            // A way that was not there fades in.
            new.now = self.routes.iter().find(same).map_or(0., |r| r.now);
        }
        std::mem::replace(&mut self.routes, routes)
    }
    /// Add the next frames to a block of all channels, which begins with frame
    /// `at` of the device. Returns how many of them came from the queue.
    pub fn add(&mut self, out: &mut [f32], channels: usize, at: u64) -> usize {
        let stats = self.speaker.stats.clone();
        stats.sit(at);
        if let Some(k) = &mut self.speaker.keys {
            k.drain();
        }
        // A preview begins on a beat of the song, so it counts the frames that
        // the queue has given.
        let total = stats.frames.load(Relaxed);
        if let Some(g) = &mut self.speaker.guest {
            g.drain(total);
        }
        // Hardware gives back what it was sent frame by frame, so the song stays
        // at the speed of the device then.
        let speed = match self.holes.is_empty() {
            true => f64::from(stats.steer.load(Relaxed)) * 1e-9,
            false => 0.,
        };
        let mut strands = [[0f32; 2]; STRANDS];
        let (mut n, mut moved, mut dry) = (0, 0, false);
        let mut peak = 0f32;
        let width = self.width;
        for frame in out.chunks_exact_mut(channels) {
            strands[..=width].fill([0.; 2]);
            let now = total + moved as u64;
            // What arrives in the middle of a block that ran dry is for the next.
            if !dry {
                match self.speaker.pull(speed, &mut strands[..width]) {
                    Some(by) => (n, moved) = (n + 1, moved + by),
                    None => dry = true,
                }
            }
            let keys = self.speaker.keys.as_mut().map(|k| k.frame());
            let guest = self.speaker.guest.as_mut().map(|g| g.frame(now));
            for own in keys.into_iter().chain(guest) {
                let s = &mut strands[self.cue];
                *s = [s[0] + own[0], s[1] + own[1]];
            }
            let [l, r] = strands[0];
            peak = peak.max(l.abs()).max(r.abs());
            for r in &mut self.routes {
                let goal = r.way.gain;
                if r.now != goal {
                    r.now = match (goal - r.now).abs() <= RAMP {
                        true => goal,
                        false => r.now + RAMP.copysign(goal - r.now),
                    };
                } else if goal == 0. {
                    continue;
                }
                let [a, b] = strands[r.way.strand];
                let [left, right] = r.way.channels;
                if r.way.sum {
                    let x = (a + b) * 0.5 * r.now;
                    frame[left] += x;
                    if right != left {
                        frame[right] += x;
                    }
                } else {
                    frame[left] += a * r.now;
                    frame[right] += b * r.now;
                }
            }
        }
        stats.advance(moved, peak);
        n
    }
    /// What is left to say once a block is done, of which `n` frames came from
    /// the queue.
    fn settle(&mut self, at: u64, frames: usize, n: usize, health: &Health) {
        let s = &mut self.speaker;
        if n >= frames {
            return;
        }
        if s.rx.is_abandoned() && s.rx.slots() < self.width {
            if s.drained {
                s.stats.finished.store(true, Relaxed);
            }
            s.drained = true;
            return;
        }
        s.stats.underruns.fetch_add(1, Relaxed);
        let missing = (frames - n) as u64;
        // Everything after it is heard so much later.
        s.stats.zero.fetch_add(missing, Relaxed);
        for hole in &mut self.holes {
            let _ = hole.push((at + n as u64, missing));
        }
        if self.strict {
            health.drop_out();
        }
    }
}

enum Job<T> {
    Put(usize, Box<T>),
    Take(usize),
    Wire(usize, Vec<Route>),
}
enum Old<T> {
    Seat(#[allow(dead_code)] Box<T>),
    Wire(#[allow(dead_code)] Vec<Route>),
}
/// The half of the callback that gives sound to the device.
pub struct Outlet {
    seats: [Option<Box<Player>>; SLOTS],
    news: Consumer<Job<Player>>,
    old: Producer<Old<Player>>,
    pub channels: usize,
    pub rate: u32,
    at: u64,
    health: Arc<Health>,
    /// Longest time between two callbacks that the device can bridge, where it
    /// does not tell about dropouts itself.
    bridge: Option<Duration>,
    last: Option<Instant>,
}
impl Outlet {
    fn news(&mut self) {
        while self.old.slots() > 0 {
            let Ok(job) = self.news.pop() else { break };
            let old = match job {
                Job::Put(i, p) => self.seats[i].replace(p).map(Old::Seat),
                Job::Take(i) => self.seats[i].take().map(Old::Seat),
                Job::Wire(i, routes) => Some(Old::Wire(match &mut self.seats[i] {
                    Some(p) => p.rewire(routes),
                    None => routes,
                })),
            };
            if let Some(old) = old {
                let _ = self.old.push(old);
            }
        }
    }
    /// Whether everyone has so many frames, or nothing more to come.
    #[cfg(test)]
    pub fn ready(&mut self, frames: usize) -> bool {
        self.news();
        let full = |p: &Player| {
            let rx = &p.speaker.rx;
            // Playing faster takes more, and the filter looks ahead.
            let more = match p.speaker.stats.steer.load(Relaxed) {
                0 => 0,
                _ => 64,
            };
            rx.is_abandoned() || rx.slots() >= (frames + more) * p.width
        };
        self.seats.iter().flatten().all(|p| full(p))
    }
    /// One callback: interleaved frames of all channels.
    pub fn fill(&mut self, out: &mut [f32]) {
        let began = Instant::now();
        let ch = self.channels;
        let frames = out.len() / ch;
        out.fill(0.);
        self.news();
        let h = self.health.clone();
        h.played.set(self.at, began);
        h.block.store(frames as u32, Relaxed);
        if let (Some(bridge), Some(last)) = (self.bridge, self.last.replace(began)) {
            if began.duration_since(last) > bridge {
                h.drop_out();
            }
        }
        let late = h.late_out.load(Relaxed);
        for p in self.seats.iter_mut().flatten() {
            let stats = p.speaker.stats.clone();
            let total = stats.frames.load(Relaxed);
            stats.pulse.set(total, began);
            stats.late.store(late, Relaxed);
            let mut n = 0;
            for (i, part) in out.chunks_mut(CHUNK * ch).enumerate() {
                n += p.add(part, ch, self.at + (i * CHUNK) as u64);
            }
            p.settle(self.at, frames, n, &h);
        }
        for x in out {
            *x = x.clamp(-1., 1.);
        }
        self.at += frames as u64;
        h.worked(began.elapsed(), frames, self.rate);
    }
}

// -------------------------------------------------------------------- the way in

/// What comes back from a piece of hardware, put in step with what was sent.
pub(in crate::audio) struct Lane {
    picks: [usize; 2],
    /// Device frames from a block going out to its return.
    late: i64,
    tx: Producer<Frame>,
    stats: Arc<Stats>,
    holes: Consumer<Hole>,
    zero: Option<i64>,
    next: i64,
    lost: Arc<AtomicU64>,
}
impl Lane {
    /// `at` is the output frame that went out as the first one here came in.
    fn hear(&mut self, data: &[f32], channels: usize, at: i64) {
        if self.zero.is_none() {
            // Where the queue began, before anything was missing in it.
            self.zero = self.stats.born().map(|z| z as i64);
        }
        let Some(mut zero) = self.zero else { return };
        for (i, f) in data.chunks_exact(channels).enumerate() {
            let sent = at + i as i64 - self.late;
            let mut gone = false;
            while let Ok(&(from, count)) = self.holes.peek() {
                if sent < from as i64 {
                    break;
                }
                if sent < (from + count) as i64 {
                    gone = true;
                    break;
                }
                zero += count as i64;
                let _ = self.holes.pop();
            }
            let place = sent - zero;
            if gone || place < self.next {
                continue;
            }
            while self.next < place && self.tx.push([0.; 2]).is_ok() {
                self.next += 1;
            }
            let x = self.picks.map(|c| f.get(c).copied().unwrap_or(0.));
            let x = x.map(|x| if x.is_finite() { x } else { 0. });
            if self.next == place && self.tx.push(x).is_ok() {
                self.next += 1;
            } else {
                self.lost.fetch_add(1, Relaxed);
            }
        }
        self.zero = Some(zero);
    }
}
pub(in crate::audio) enum Listener {
    Ear(takes::Ear),
    Lane(Lane),
}
/// Finds the distance between two counts of frames from many moments.
struct Meet {
    seen: [f64; Self::LOOKS],
    count: usize,
}
impl Meet {
    const LOOKS: usize = 48;
    fn look(&mut self, h: &Health, at: u64, now: Instant, rate: u32) {
        let Some((frames, then)) = h.played.read() else {
            return;
        };
        let since = now.saturating_duration_since(then);
        if self.count >= Self::LOOKS || since > Duration::from_millis(250) {
            return;
        }
        let out = frames as f64 + since.as_secs_f64() * rate as f64;
        self.seen[self.count] = out - at as f64;
        self.count += 1;
        if self.count == Self::LOOKS {
            self.seen.sort_unstable_by(f64::total_cmp);
            let gap = self.seen[Self::LOOKS / 2].round() as i64;
            h.gap.store(gap, Relaxed);
        }
    }
}
/// The half of the callback that takes sound from the device.
pub struct Intake {
    seats: [Option<Box<Listener>>; SLOTS],
    news: Consumer<Job<Listener>>,
    old: Producer<Old<Listener>>,
    pub channels: usize,
    pub rate: u32,
    at: u64,
    health: Arc<Health>,
    /// None where one callback does both ways.
    meet: Option<Meet>,
    /// The stream before this one has stopped a moment ago.
    resumed: bool,
}
/// Longest silence that stands for what a broken stream has missed.
const MISSED: Duration = Duration::from_secs(5);
impl Intake {
    fn news(&mut self) {
        while self.old.slots() > 0 {
            let Ok(job) = self.news.pop() else { break };
            let old = match job {
                Job::Put(i, p) => self.seats[i].replace(p),
                Job::Take(i) => self.seats[i].take(),
                Job::Wire(..) => None,
            };
            if let Some(old) = old {
                let _ = self.old.push(Old::Seat(old));
            }
        }
    }
    /// Silence for as long as nothing was heard, so that a recording goes on
    /// where it should, as near as the clock of the computer can tell.
    fn skip(&mut self, now: Instant, frames: usize) {
        static NOTHING: [f32; CHUNK * MOST] = [0.; CHUNK * MOST];
        let Some((end, then)) = self.health.heard.read().filter(|h| h.0 == self.at) else {
            return;
        };
        let gone = now.saturating_duration_since(then).min(MISSED);
        let gone = (gone.as_secs_f64() * self.rate as f64) as u64;
        let mut left = gone.saturating_sub(frames as u64);
        self.at = end + left;
        while left > 0 {
            let n = (left as usize).min(NOTHING.len() / self.channels);
            for seat in self.seats.iter_mut().flatten() {
                if let Listener::Ear(ear) = &mut **seat {
                    ear.hear(&NOTHING[..n * self.channels], None);
                }
            }
            left -= n as u64;
        }
    }
    /// One callback: interleaved frames of all channels. `late` is how many
    /// frames before the end of the block its last one was heard, as far as the
    /// device tells.
    pub fn take(&mut self, data: &[f32], late: Option<u64>) {
        let now = Instant::now();
        let ch = self.channels;
        let frames = data.len() / ch;
        self.news();
        let h = self.health.clone();
        if let Some(late) = late {
            h.late_in.store(late.min(u32::MAX as u64) as u32, Relaxed);
        }
        if std::mem::take(&mut self.resumed) {
            self.skip(now, frames);
        }
        let end = self.at + frames as u64;
        if let Some(meet) = &mut self.meet {
            meet.look(&h, end, now, self.rate);
        }
        let gap = h.gap();
        for seat in self.seats.iter_mut().flatten() {
            match &mut **seat {
                Listener::Ear(ear) => {
                    ear.stats.sit(self.at);
                    let last = frames.div_ceil(CHUNK).max(1) - 1;
                    for (i, part) in data.chunks(CHUNK * ch).enumerate() {
                        let n = (part.len() / ch) as u64;
                        ear.hear(part, late.filter(|_| i == last).map(|l| l + n));
                    }
                }
                Listener::Lane(lane) => {
                    if let Some(gap) = gap {
                        lane.hear(data, ch, self.at as i64 + gap);
                    }
                }
            }
        }
        self.at = end;
        h.heard.set(end, now);
    }
}

// ------------------------------------------------------------------ the system

/// What an open device turned out to be.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shape {
    pub channels: usize,
    pub rate: u32,
    /// Frames of one callback.
    pub block: u32,
}
/// Streams that run until this is dropped.
pub struct Open {
    pub output: Option<Shape>,
    pub input: Option<Shape>,
    pub hold: Box<dyn Send>,
}
/// One side of a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum To {
    Out,
    In,
}
/// A way to reach sound cards. The program knows nothing else about it.
pub trait System: Send {
    fn name(&self) -> String;
    /// One callback gives and takes, so both sides are opened together.
    fn duplex(&self) -> bool;
    /// Open one side, or both on a duplex system. The halves come from `parts`
    /// and run on whatever thread the system has for them.
    fn open(&mut self, config: &AudioConfig, side: To, parts: &mut Parts) -> Result<Open>;
    /// Whether to stay connected while nobody plays, so that others see the
    /// program there.
    fn stays(&self) -> bool {
        false
    }
    /// Whether the transport of the server rolls, and at which frame of the
    /// timeline it is. None where there is no such thing.
    fn transport(&self) -> Option<(bool, u64)> {
        None
    }
    fn roll(&self, _on: bool, _at: Option<u64>) {}
    /// Something that happened since the last look and that the user may want
    /// to know, such as a new buffer size.
    fn news(&mut self) -> Option<String> {
        None
    }
}

/// Sends a half back when a stream is closed, so that another stream can go on
/// with everyone who is on it.
pub struct Home<T>(Option<T>, mpsc::Sender<T>);
impl<T> std::ops::Deref for Home<T> {
    type Target = T;
    fn deref(&self) -> &T {
        self.0.as_ref().expect("taken only when dropped")
    }
}
impl<T> std::ops::DerefMut for Home<T> {
    fn deref_mut(&mut self) -> &mut T {
        self.0.as_mut().expect("taken only when dropped")
    }
}
impl<T> Drop for Home<T> {
    fn drop(&mut self) {
        if let Some(half) = self.0.take() {
            let _ = self.1.send(half);
        }
    }
}

/// Work for a half, and what it has done with.
type Talk<S> = (Producer<Job<S>>, Consumer<Old<S>>);
/// The other end of a half, on the thread of the window: who sits on it, and
/// where it comes back to when its stream is closed.
struct Ends<H, S> {
    jobs: Option<Talk<S>>,
    seats: [Option<Weak<Stats>>; SLOTS],
    back: (mpsc::Sender<H>, mpsc::Receiver<H>),
}
impl<H, S> Ends<H, S> {
    fn new() -> Self {
        Self {
            jobs: None,
            seats: Default::default(),
            back: mpsc::channel(),
        }
    }
    fn sweep(&mut self) {
        if let Some((_, old)) = &mut self.jobs {
            while old.pop().is_ok() {}
        }
    }
    /// Nobody on it is heard any more, and all of them are told.
    fn lose(&mut self) {
        for seat in self.seats.iter_mut().filter_map(Option::take) {
            if let Some(stats) = seat.upgrade() {
                stats.failed.store(true, Relaxed);
            }
        }
        self.jobs = None;
        while self.back.1.try_recv().is_ok() {}
    }
    fn send(&mut self, job: Job<S>) -> Result<()> {
        self.sweep();
        let (jobs, _) = self.jobs.as_mut().context("The device is closed")?;
        jobs.push(job)
            .map_err(|_| anyhow!("The audio device does not answer"))
    }
    fn seat(&mut self, stats: &Arc<Stats>, make: impl FnOnce(usize) -> Job<S>) -> Result<usize> {
        let gone = |s: &Option<Weak<Stats>>| s.is_none();
        let free = self.seats.iter().position(gone);
        let free = free.context("Too much is played at once")?;
        self.send(make(free))?;
        self.seats[free] = Some(Arc::downgrade(stats));
        Ok(free)
    }
    fn busy(&self) -> bool {
        self.seats.iter().any(Option::is_some)
    }
}

/// Makes the halves of a callback, or gives back those of the stream before.
pub struct Parts<'a> {
    out: &'a mut Ends<Outlet, Player>,
    inn: &'a mut Ends<Intake, Listener>,
    pub health: Arc<Health>,
    /// Names of the channels, for whoever can show them.
    pub outputs: &'a Side,
    pub inputs: &'a Side,
    duplex: bool,
}
impl Parts<'_> {
    /// `bridge` is how long the device goes on by itself, if it does not say
    /// when it ran dry.
    pub fn outlet(
        &mut self,
        channels: usize,
        rate: u32,
        block: u32,
        bridge: Option<Duration>,
    ) -> Home<Outlet> {
        self.health.block.store(block, Relaxed);
        let old = self.out.back.1.try_iter().last();
        let fits = |o: &Outlet| (o.channels, o.rate) == (channels, rate);
        let outlet = match old.filter(fits) {
            Some(old) => Outlet {
                bridge,
                last: None,
                ..old
            },
            None => {
                self.out.lose();
                let (jobs, news) = RingBuffer::new(32);
                let (old, spent) = RingBuffer::new(32);
                self.out.jobs = Some((jobs, spent));
                Outlet {
                    seats: Default::default(),
                    news,
                    old,
                    channels,
                    rate,
                    at: 0,
                    health: self.health.clone(),
                    bridge,
                    last: None,
                }
            }
        };
        self.meet();
        Home(Some(outlet), self.out.back.0.clone())
    }
    pub fn intake(&mut self, channels: usize, rate: u32) -> Home<Intake> {
        let old = self.inn.back.1.try_iter().last();
        let fits = |o: &Intake| (o.channels, o.rate) == (channels, rate);
        let meet = (!self.duplex).then_some(Meet {
            seen: [0.; Meet::LOOKS],
            count: 0,
        });
        let intake = match old.filter(fits) {
            Some(old) => Intake {
                meet,
                resumed: true,
                ..old
            },
            None => {
                self.inn.lose();
                let (jobs, news) = RingBuffer::new(32);
                let (old, spent) = RingBuffer::new(32);
                self.inn.jobs = Some((jobs, spent));
                Intake {
                    seats: Default::default(),
                    news,
                    old,
                    channels,
                    rate,
                    at: 0,
                    health: self.health.clone(),
                    meet,
                    resumed: false,
                }
            }
        };
        self.meet();
        Home(Some(intake), self.inn.back.0.clone())
    }
    /// The counts have to find each other again.
    fn meet(&self) {
        let gap = if self.duplex { 0 } else { UNKNOWN };
        self.health.gap.store(gap, Relaxed);
    }
}

// --------------------------------------------------------------------- the rig

/// How the device is doing, for the audio page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub system: String,
    pub output: Option<Shape>,
    pub input: Option<Shape>,
    /// Device frames.
    pub late_out: u32,
    pub late_in: u32,
    pub dropouts: u64,
    pub load: f32,
    pub worst: f32,
    /// Why there is no device, if it was there before or could not be opened.
    pub lost: Option<String>,
    /// Both ways are counted by one callback.
    pub duplex: bool,
}
impl Report {
    /// Milliseconds from an input through the program's buffers to an output.
    pub fn round_trip(&self) -> f64 {
        let ms = |frames: u32, s: Option<Shape>| {
            s.map_or(0., |s| frames as f64 * 1000. / s.rate.max(1) as f64)
        };
        ms(self.late_out, self.output) + ms(self.late_in, self.input.or(self.output))
    }
}
/// What `tick` has to tell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    /// The device is gone, and whatever used it has ended.
    Lost(String),
    /// It is there again.
    Back(String),
    Told(String),
}

struct Inner {
    system: Box<dyn System>,
    config: AudioConfig,
    section: Section,
    /// Of the inputs and the outputs.
    names: (Side, Side),
    out: Ends<Outlet, Player>,
    inn: Ends<Intake, Listener>,
    /// Feeds of whoever plays, to wire them again.
    feeds: [Vec<Feed>; SLOTS],
    known: [Vec<Way>; SLOTS],
    opened: [Option<Open>; 2],
    health: Arc<Health>,
    used: Instant,
    /// Why a side went away, and when to look for it again.
    lost: [Option<(String, Instant)>; 2],
}
/// The audio device of the program. Clones are the same one.
#[derive(Clone)]
pub struct Rig(Arc<Mutex<Inner>>);
/// Someone's place on the device, until dropped.
pub struct Plug {
    rig: Weak<Mutex<Inner>>,
    side: To,
    seat: usize,
    stats: Weak<Stats>,
    /// Keeps the identity of someone who has no numbers to show.
    #[allow(dead_code)]
    own: Option<Arc<Stats>>,
}
impl Drop for Plug {
    fn drop(&mut self) {
        let Some(rig) = self.rig.upgrade() else {
            return;
        };
        let mut rig = locked(&rig);
        rig.used = Instant::now();
        let seat = self.seat;
        let seats = match self.side {
            To::Out => &mut rig.out.seats,
            To::In => &mut rig.inn.seats,
        };
        // Somebody else may sit there since the device was lost.
        let mine = |s: &Weak<Stats>| Weak::ptr_eq(s, &self.stats);
        if !seats[seat].as_ref().is_some_and(mine) {
            return;
        }
        seats[seat] = None;
        let _ = match self.side {
            To::Out => rig.out.send(Job::Take(seat)),
            To::In => rig.inn.send(Job::Take(seat)),
        };
    }
}
fn locked(rig: &Mutex<Inner>) -> MutexGuard<'_, Inner> {
    rig.lock().unwrap_or_else(|e| e.into_inner())
}

impl Inner {
    fn open(&mut self, side: To) -> Result<()> {
        let duplex = self.system.duplex();
        let at = if duplex { 0 } else { side as usize };
        if self.opened[at].is_some() {
            return Ok(());
        }
        let mut parts = Parts {
            out: &mut self.out,
            inn: &mut self.inn,
            health: self.health.clone(),
            outputs: &self.names.1,
            inputs: &self.names.0,
            duplex,
        };
        let open = self.system.open(&self.config, side, &mut parts)?;
        self.health.trouble[side as usize].store(false, Relaxed);
        self.opened[at] = Some(open);
        self.lost[side as usize] = None;
        if duplex {
            self.lost = [None, None];
        }
        Ok(())
    }
    fn shape(&self, side: To) -> Option<Shape> {
        self.opened.iter().flatten().find_map(|o| match side {
            To::Out => o.output,
            To::In => o.input,
        })
    }
    /// Close the streams. Who is on them stays, for the next ones.
    fn close(&mut self) {
        self.opened = [None, None];
    }
    /// Tell everyone on one side that it is gone, or on both if they are one.
    fn lose(&mut self, side: To, why: String) {
        let both = self.system.duplex();
        let when = Instant::now() + RETRY;
        if both || side == To::Out {
            self.out.lose();
            self.opened[0] = None;
        }
        if both || side == To::In {
            self.inn.lose();
            self.opened[1] = None;
        }
        self.lost[side as usize] = Some((why, when));
    }
    /// Open again what was open, with everyone who was there, or only one side.
    /// What cannot be opened is lost.
    fn again(&mut self, only: Option<To>) -> Result<()> {
        let only = only.filter(|_| !self.system.duplex());
        let mine = |s: &To| only.is_none_or(|o| o == *s);
        let mut sides = vec![To::Out, To::In];
        sides.retain(|s| mine(s) && self.shape(*s).is_some());
        for side in &sides {
            self.opened[*side as usize] = None;
        }
        let mut done = Ok(());
        for side in sides {
            if let Err(e) = self.open(side) {
                self.lose(side, format!("{e:#}"));
                done = done.and(Err(e));
            }
        }
        // The channels may be others now.
        self.wire()?;
        done
    }
    fn wire(&mut self) -> Result<()> {
        let Some(shape) = self.shape(To::Out) else {
            return Ok(());
        };
        for i in 0..SLOTS {
            if self.out.seats[i].is_none() {
                continue;
            }
            let ways = ways(&self.section, &self.feeds[i], shape.channels);
            let old = std::mem::replace(&mut self.known[i], ways.clone());
            if old == ways {
                continue;
            }
            let there = |w: &Way| {
                let place = |w: &Way| (w.mark, w.strand, w.channels);
                ways.iter().any(|n| place(n) == place(w))
            };
            // What is gone fades out where it was.
            let gone = old.iter().filter(|w| !there(w) && w.gain != 0.);
            let gone = gone.map(|w| Way { gain: 0., ..*w });
            let routes = ways.iter().copied().chain(gone);
            let routes = routes.filter(|w| w.channels[1] < shape.channels);
            let routes = routes.map(|way| Route { way, now: 0. }).collect();
            self.out.send(Job::Wire(i, routes))?;
        }
        Ok(())
    }
}

impl Rig {
    pub fn new(system: Box<dyn System>, config: AudioConfig) -> Self {
        Self(Arc::new(Mutex::new(Inner {
            system,
            config,
            section: Section::default(),
            names: Default::default(),
            out: Ends::new(),
            inn: Ends::new(),
            feeds: Default::default(),
            known: Default::default(),
            opened: [None, None],
            health: Default::default(),
            used: Instant::now(),
            lost: [None, None],
        })))
    }
    /// Use other settings from now on. Whoever plays goes on if the new device
    /// has the same channels and rate, and is told to stop otherwise.
    pub fn configure(
        &self,
        config: &AudioConfig,
        system: impl FnOnce() -> Box<dyn System>,
    ) -> Result<()> {
        let mut rig = locked(&self.0);
        if rig.config == *config {
            return Ok(());
        }
        let other = rig.config.system != config.system;
        let running = rig.opened.iter().any(Option::is_some);
        rig.config = config.clone();
        rig.lost = [None, None];
        if other {
            rig.close();
            rig.out.lose();
            rig.inn.lose();
            rig.system = system();
            return Ok(());
        }
        if running && (rig.out.busy() || rig.inn.busy()) {
            return rig.again(None);
        }
        rig.close();
        Ok(())
    }
    pub fn config(&self) -> AudioConfig {
        locked(&self.0).config.clone()
    }
    pub fn wire(&self, section: Section) {
        let mut rig = locked(&self.0);
        if rig.section != section {
            rig.section = section;
            let _ = rig.wire();
        }
    }
    /// Names for the inputs and the outputs, from the next connection on.
    pub fn call(&self, inputs: Side, outputs: Side) {
        locked(&self.0).names = (inputs, outputs);
    }
    pub fn transport(&self) -> Option<(bool, u64)> {
        locked(&self.0).system.transport()
    }
    pub fn roll(&self, on: bool, at: Option<u64>) {
        locked(&self.0).system.roll(on, at);
    }
    /// Open the output if it is not, and tell what it is like.
    pub fn output(&self) -> Result<Shape> {
        let mut rig = locked(&self.0);
        rig.used = Instant::now();
        rig.open(To::Out)?;
        rig.shape(To::Out).context("The device has no outputs")
    }
    pub fn input(&self) -> Result<Shape> {
        let mut rig = locked(&self.0);
        rig.used = Instant::now();
        rig.open(To::In)?;
        rig.shape(To::In).context("The device has no inputs")
    }
    /// Play what comes out of a queue: a strand for each feed, side by side.
    pub(in crate::audio) fn play(
        &self,
        speaker: Speaker,
        mut feeds: Vec<Feed>,
        strict: bool,
        holes: Vec<Holes>,
    ) -> Result<Plug> {
        let shape = self.output()?;
        let mut rig = locked(&self.0);
        let stats = speaker.stats.clone();
        let (player, all) = Player::new(
            speaker,
            &mut feeds,
            &rig.section,
            shape.channels,
            holes,
            strict,
        )?;
        let seat = rig
            .out
            .seat(&stats, |i| Job::Put(i, Box::new(player)))
            .context("Playback cannot start")?;
        rig.feeds[seat] = feeds;
        rig.known[seat] = all;
        Ok(self.plug(To::Out, seat, &stats))
    }
    fn plug(&self, side: To, seat: usize, stats: &Arc<Stats>) -> Plug {
        Plug {
            rig: Arc::downgrade(&self.0),
            side,
            seat,
            stats: Arc::downgrade(stats),
            own: None,
        }
    }
    /// Hear every channel of the input.
    pub(in crate::audio) fn hear(&self, ear: takes::Ear) -> Result<Plug> {
        self.input()?;
        let stats = ear.stats.clone();
        let mut rig = locked(&self.0);
        let seat = Listener::Ear(ear);
        let seat = rig
            .inn
            .seat(&stats, |i| Job::Put(i, Box::new(seat)))
            .context("The input cannot be opened")?;
        Ok(self.plug(To::In, seat, &stats))
    }
    /// Take back what a hardware device was sent by `player`, `late` device
    /// frames after it went out. Returns the queue it arrives in, in step with
    /// the one that is played, and where the player tells about gaps.
    pub(in crate::audio) fn give_back(
        &self,
        picks: [usize; 2],
        late: usize,
        room: usize,
        player: &Arc<Stats>,
        lost: Arc<AtomicU64>,
    ) -> Result<(Plug, Consumer<Frame>, Holes)> {
        self.input()?;
        let (tx, rx) = RingBuffer::new(room);
        let (tell, holes) = RingBuffer::new(1024);
        let lane = Lane {
            picks,
            late: late as i64,
            tx,
            stats: player.clone(),
            holes,
            zero: None,
            next: 0,
            lost,
        };
        let mut rig = locked(&self.0);
        // Told apart from the player, which has a place of its own.
        let own: Arc<Stats> = Default::default();
        let seat = Box::new(Listener::Lane(lane));
        let seat = rig.inn.seat(&own, |i| Job::Put(i, seat))?;
        let mut plug = self.plug(To::In, seat, &own);
        plug.own = Some(own);
        Ok((plug, rx, tell))
    }
    /// Look after the device. Call this a few times a second.
    pub fn tick(&self) -> Option<News> {
        let mut rig = locked(&self.0);
        let now = Instant::now();
        rig.out.sweep();
        rig.inn.sweep();
        for side in [To::Out, To::In] {
            let trouble = rig.health.trouble[side as usize].swap(false, Relaxed);
            if !trouble || rig.shape(side).is_none() {
                continue;
            }
            rig.health.drop_out();
            // It may only have run dry. Whoever is on it goes on then.
            if let Err(e) = rig.again(Some(side)) {
                return Some(News::Lost(format!("{e:#}")));
            }
        }
        if let Some(text) = rig.system.news() {
            return Some(News::Told(text));
        }
        let closed = rig.opened.iter().all(Option::is_none);
        if rig.system.stays() && closed && rig.lost.iter().all(Option::is_none) {
            rig.lost[0] = Some((String::new(), now));
        }
        for side in [To::Out, To::In] {
            let due = |l: &(String, Instant)| l.1 <= now;
            if !rig.lost[side as usize].as_ref().is_some_and(due) {
                continue;
            }
            let first = rig.lost[side as usize].as_ref().map(|l| l.0.is_empty());
            match rig.open(side) {
                Ok(()) => {
                    rig.used = now;
                    let name = rig.system.name();
                    return Some(match first {
                        Some(true) => News::Told(format!("Connected to {name}")),
                        _ => News::Back(name),
                    });
                }
                Err(e) => rig.lost[side as usize] = Some((format!("{e:#}"), now + RETRY)),
            }
        }
        let idle = !rig.out.busy() && !rig.inn.busy();
        if idle && !rig.system.stays() && now.duration_since(rig.used) > REST {
            rig.close();
        }
        None
    }
    pub fn report(&self) -> Report {
        let rig = locked(&self.0);
        let h = &rig.health;
        Report {
            system: rig.system.name(),
            output: rig.shape(To::Out).map(|s| Shape {
                block: h.block.load(Relaxed),
                ..s
            }),
            input: rig.shape(To::In),
            late_out: h.late_out.load(Relaxed),
            late_in: h.late_in.load(Relaxed),
            dropouts: h.dropouts.load(Relaxed),
            load: f32::from_bits(h.load.load(Relaxed)),
            worst: f32::from_bits(h.worst.load(Relaxed)),
            lost: rig
                .lost
                .iter()
                .flatten()
                .map(|l| l.0.clone())
                .find(|l| !l.is_empty()),
            duplex: rig.system.duplex(),
        }
    }
    pub fn forget_worst(&self) {
        locked(&self.0).health.worst.store(0, Relaxed);
    }
    pub fn health(&self) -> Arc<Health> {
        locked(&self.0).health.clone()
    }
}
