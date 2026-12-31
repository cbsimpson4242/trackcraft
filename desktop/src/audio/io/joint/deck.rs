// SPDX-License-Identifier: GPL-3.0-or-later
//! What the callbacks of several devices share, and what each of them does.
//!
//! One stream leads. Its callback works through a `Core`: it takes the inputs of
//! all devices, gives sound for the outputs of all of them, and leaves that on
//! tapes. Every other stream reads or writes its tape at its own pace. It knows
//! from two lines which frame is heard from the leading device at a moment, and
//! steers to have the same one heard from its own, whatever each needs from the
//! callback to the cable. So all outputs sound together and all inputs lie where
//! they were played, and the latency of the slowest is that of all.
//!
//! When the leader goes away the core changes hands: it is left on a table and
//! the next leader takes it with its next callback.
use super::{
    line::{Board, Line, Smooth, OFF},
    rig::{Health, Home, Intake, Outlet},
    tape::{Reader, Tape, Went, MOST},
    *,
};
use std::sync::atomic::{AtomicPtr, AtomicUsize, Ordering::*};

/// Seconds that a stream runs silently before anything depends on it, and how
/// long the others wait for one that is slow.
const WARM: f64 = 0.3;
const COLD: f64 = 1.;
/// Seconds after which a stream has to be in step within `LIMIT`.
pub const SETTLED: f64 = 10.;
/// How far streams that follow may be off, in seconds. See the tests.
#[cfg(test)]
pub const LIMIT: f64 = 0.000_1;
/// Further off than that nobody waits for it to come nearer. It is taken there
/// at once, with a short fade.
const FAR: f64 = 0.002;
/// Seconds in which most of a difference is made up for.
const EASE: f64 = 1.;
/// Seconds that callbacks may be late without anything being missed, beside
/// half a block.
const SPARE: f64 = 0.002;
/// The leader has stopped if it says nothing for so many seconds.
const STILL: f64 = 0.25;

/// One side of one device.
pub struct Side {
    pub tape: Tape,
    /// Of the open stream. Zero while there is none.
    pub rate: AtomicU32,
    pub block: AtomicU32,
    /// Frames of the device between the callback and the cable, and those that
    /// it does not tell of, as somebody has measured.
    late: AtomicU32,
    extra: f64,
    /// Frames that a reader has to look ahead.
    ahead: AtomicU32,
    ready: AtomicBool,
    /// Callbacks of the open stream.
    pub turns: AtomicU64,
    board: Board,
    pub broken: AtomicBool,
    /// Nanoseconds that it is off now, and the most since it has settled.
    pub off: AtomicI32,
    pub worst: AtomicU32,
    /// Parts in a thousand million that its clock is faster than it says.
    pub drift: AtomicI32,
    /// Times that it had nothing to play or to hear, and that it was taken to
    /// another place.
    pub dry: AtomicU32,
    pub moved: AtomicU32,
}
impl Side {
    pub fn new(channels: usize, frames: usize, extra: f64) -> Self {
        Self {
            tape: Tape::new(channels, frames),
            rate: Default::default(),
            block: Default::default(),
            late: Default::default(),
            extra,
            ahead: Default::default(),
            ready: Default::default(),
            turns: Default::default(),
            board: Default::default(),
            broken: Default::default(),
            off: Default::default(),
            worst: Default::default(),
            drift: Default::default(),
            dry: Default::default(),
            moved: Default::default(),
        }
    }
    pub fn open(&self) -> bool {
        self.rate.load(Relaxed) > 0
    }
    pub fn runs(&self) -> bool {
        self.open() && self.ready.load(Relaxed)
    }
    /// Frames of the device from the callback to the cable.
    pub fn late(&self) -> f32 {
        f32::from_bits(self.late.load(Relaxed))
    }
    fn seconds(&self, frames: f64) -> f64 {
        frames / f64::from(self.rate.load(Relaxed).max(1))
    }
    /// A stream is new.
    fn begin(&self, rate: u32) {
        self.ready.store(false, Relaxed);
        self.board.clear();
        for x in [&self.block, &self.late, &self.worst] {
            x.store(0, Relaxed);
        }
        self.off.store(0, Relaxed);
        self.turns.store(0, Relaxed);
        self.rate.store(rate, Release);
    }
    fn end(&self) {
        self.rate.store(0, Relaxed);
        self.ready.store(false, Relaxed);
        self.board.clear();
    }
    fn told(&self, smooth: &Smooth, rate: f64, late: f64, frames: usize) {
        self.turns.fetch_add(1, Relaxed);
        // Callbacks that come late would make it flicker.
        let was = f64::from(self.late());
        let late = match smooth.age() < 0.1 {
            true => late,
            false => was + (late - was) / 32.,
        };
        self.late.store((late as f32).max(0.).to_bits(), Relaxed);
        if smooth.age() < 0.1 {
            self.block.store(frames as u32, Relaxed);
        } else {
            self.block.fetch_max(frames as u32, Relaxed);
        }
        let drift = (smooth.line().speed / rate - 1.) * 1e9;
        self.drift.store(drift as i32, Relaxed);
        self.ready.store(smooth.age() >= WARM, Release);
    }
    fn off_by(&self, seconds: f64, settled: bool) {
        let nanos = (seconds * 1e9).clamp(-1e9, 1e9) as i32;
        self.off.store(nanos, Relaxed);
        if settled {
            self.worst.fetch_max(nanos.unsigned_abs(), Relaxed);
        }
    }
}

/// The place of a stream in the set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seat {
    Out(usize),
    In(usize),
}
impl Seat {
    fn code(self) -> usize {
        match self {
            Seat::Out(n) => n * 2,
            Seat::In(n) => n * 2 + 1,
        }
    }
    fn of(code: usize) -> Self {
        match code & 1 {
            0 => Seat::Out(code / 2),
            _ => Seat::In(code / 2),
        }
    }
}

pub struct Deck {
    pub outs: Vec<Side>,
    pub inns: Vec<Side>,
    /// Frames a second of the set, which are those of the first leader.
    pub rate: AtomicU32,
    lead: AtomicUsize,
    /// Which frame is heard from the leader, once anything is.
    line: Board,
    table: AtomicPtr<Core>,
    health: Arc<Health>,
    /// Counts what the leader has made, to see whether it goes on.
    pub made: AtomicU64,
    /// Frames from the core to every output, and from every input to it.
    pub late_out: AtomicU32,
    pub late_in: AtomicU32,
    pub started: AtomicBool,
    /// A device needs more time than there was when all of them were lined up.
    pub short: AtomicBool,
}
impl Deck {
    pub fn new(outs: Vec<Side>, inns: Vec<Side>, health: Arc<Health>) -> Self {
        Self {
            outs,
            inns,
            rate: Default::default(),
            lead: AtomicUsize::new(usize::MAX),
            line: Default::default(),
            table: Default::default(),
            health,
            made: Default::default(),
            late_out: Default::default(),
            late_in: Default::default(),
            started: Default::default(),
            short: Default::default(),
        }
    }
    pub fn side(&self, seat: Seat) -> &Side {
        match seat {
            Seat::Out(n) => &self.outs[n],
            Seat::In(n) => &self.inns[n],
        }
    }
    pub fn lead(&self) -> Option<Seat> {
        let code = self.lead.load(Relaxed);
        (code != usize::MAX).then(|| Seat::of(code))
    }
    /// Who has the core from its next callback on.
    pub fn choose(&self, seat: Seat) {
        self.lead.store(seat.code(), Release);
    }
    /// Leave the core for whoever leads. There is only one, so nothing is ever
    /// freed here.
    pub fn put(&self, core: Box<Core>) {
        let old = self.table.swap(Box::into_raw(core), AcqRel);
        debug_assert!(old.is_null());
    }
    pub fn take(&self) -> Option<Box<Core>> {
        let core = self.table.swap(std::ptr::null_mut(), AcqRel);
        // SAFETY: only `put` writes anything but null, from a box, and whoever
        // swaps it out is the only one to have it.
        (!core.is_null()).then(|| unsafe { Box::from_raw(core) })
    }
}
impl Drop for Deck {
    fn drop(&mut self) {
        drop(self.take());
    }
}

/// Follows a line with a reader.
struct Follow {
    reader: Reader,
    /// It has read well since the last gap.
    well: bool,
    placed: bool,
}
/// Where a reader has to be, and how fast it would go by itself.
#[derive(Clone, Copy)]
struct Goal {
    place: f64,
    step: f64,
    /// Frames of the tape a second, and of what is read.
    rates: (f64, f64),
    /// It leads, so there is nothing to follow.
    firm: bool,
    settled: bool,
}
impl Follow {
    fn new(step: f64) -> Self {
        Self {
            reader: Reader::new(step),
            well: false,
            placed: false,
        }
    }
    /// Go away softly. There is nothing to read any more.
    fn leave(&mut self, tape: &Tape, out: &mut [f32], place: (usize, usize)) {
        if self.reader.silent() {
            self.placed = false;
            return;
        }
        self.reader.read(tape, out, place, 1., false);
    }
    fn go(&mut self, side: &Side, out: &mut [f32], place: (usize, usize), goal: Goal, h: &Health) {
        let (rate, to) = goal.rates;
        let mut off = goal.place - self.reader.place();
        let far = match goal.firm {
            true => off.abs() > 1.,
            false => off.abs() > FAR * rate,
        };
        let mut on = true;
        if !self.placed && goal.place <= 0. {
            self.reader.start(goal.place);
            (self.placed, off) = (true, 0.);
        } else if far || !self.placed {
            on = self.reader.silent();
            if on {
                if self.placed {
                    side.moved.fetch_add(1, Relaxed);
                    h.drop_out();
                }
                self.reader.go(goal.place);
                (self.placed, off) = (true, 0.);
            }
        } else if goal.firm {
            self.reader.go(goal.place);
        }
        let mut step = goal.step;
        if !goal.firm {
            let most = step * OFF;
            step += (off / (EASE * to)).clamp(-most, most);
            side.off_by(off / rate, goal.settled);
        } else {
            side.off_by(0., false);
        }
        match self.reader.read(&side.tape, out, place, step, on) {
            Went::Well => self.well = true,
            Went::Dry if std::mem::take(&mut self.well) => {
                side.dry.fetch_add(1, Relaxed);
                h.drop_out();
            }
            Went::Dry => {}
        }
    }
}

/// The work of all devices, in the hands of whoever leads.
pub struct Core {
    outlet: Home<Outlet>,
    intake: Option<Home<Intake>>,
    ears: Vec<Follow>,
    out: Vec<f32>,
    heard: Vec<f32>,
    made: u64,
    late: (f64, f64),
    started: bool,
}
impl Core {
    /// Made once all streams that can be opened are, so that their rates are
    /// known.
    pub fn new(deck: &Deck, outlet: Home<Outlet>, intake: Option<Home<Intake>>) -> Self {
        let rate = deck.rate.load(Relaxed);
        let ear = |s: &Side| {
            let own = match s.rate.load(Relaxed) {
                0 => rate,
                n => n,
            };
            let ear = Follow::new(f64::from(own) / f64::from(rate));
            s.ahead.store(ear.reader.ahead() as u32, Relaxed);
            ear
        };
        Self {
            ears: deck.inns.iter().map(ear).collect(),
            out: vec![0.; MOST * outlet.channels],
            heard: vec![0.; MOST * intake.as_ref().map_or(0, |i| i.channels)],
            outlet,
            intake,
            made: 0,
            late: (0., 0.),
            started: false,
        }
    }
    /// Line everybody up, once they have run for a moment.
    fn begin(&mut self, deck: &Deck, lead: Seat, age: f64) -> bool {
        if self.started {
            return true;
        }
        let all = deck.outs.iter().chain(&deck.inns).filter(|s| s.open());
        if age < WARM || age < COLD && all.clone().any(|s| !s.runs()) {
            return false;
        }
        let several = all.count() > 1;
        let mut late = (0f64, 0f64);
        for (n, _) in deck.outs.iter().enumerate().filter(|s| s.1.runs()) {
            late.0 = late.0.max(need(deck, lead, Seat::Out(n)));
        }
        for (n, _) in deck.inns.iter().enumerate().filter(|s| s.1.runs()) {
            late.1 = late.1.max(need(deck, lead, Seat::In(n)));
        }
        // So that a round trip is the same the next time.
        let round = |x: f64| match several {
            true => (x / 32.).ceil() * 32.,
            false => x.ceil(),
        };
        self.late = (round(late.0), round(late.1));
        deck.late_out.store(self.late.0 as u32, Relaxed);
        deck.late_in.store(self.late.1 as u32, Relaxed);
        deck.health.late_out.store(self.late.0 as u32, Relaxed);
        deck.health.late_in.store(self.late.1 as u32, Relaxed);
        self.started = true;
        deck.started.store(true, Release);
        true
    }
    /// Make frames up to frame `end`, while the leader is on this line.
    fn work(&mut self, deck: &Deck, end: f64, line: Line, settled: bool) {
        while (self.made as f64) < end {
            let n = ((end - self.made as f64).ceil() as usize).min(MOST);
            self.turn(deck, n, line, settled);
        }
    }
    fn turn(&mut self, deck: &Deck, frames: usize, line: Line, settled: bool) {
        let out = &mut self.out[..frames * self.outlet.channels];
        self.outlet.fill(out);
        let mut first = 0;
        for s in &deck.outs {
            s.tape.write(out, self.outlet.channels, first);
            first += s.tape.channels;
        }
        if let Some(intake) = &mut self.intake {
            let width = intake.channels;
            let heard = &mut self.heard[..frames * width];
            heard.fill(0.);
            // When the first of these frames was played, as the player hears it.
            let when = line.when(self.made as f64 - self.late.0 - self.late.1);
            let mut first = 0;
            for (side, ear) in deck.inns.iter().zip(&mut self.ears) {
                let place = (width, first);
                first += side.tape.channels;
                match side.board.read().filter(|_| side.runs()) {
                    Some(own) => {
                        let goal = Goal {
                            place: own.at(when),
                            step: own.speed / line.speed,
                            rates: (own.speed, line.speed),
                            firm: false,
                            settled: settled && own.at(when) > SETTLED * own.speed,
                        };
                        ear.go(side, heard, place, goal, &deck.health);
                    }
                    None => ear.leave(&side.tape, heard, place),
                }
            }
            intake.take(heard, Some(self.late.1 as u64));
        }
        self.made += frames as u64;
        deck.made.store(self.made, Relaxed);
    }
}
/// Frames of the core that a stream needs from the leader to its cable, or from
/// there back.
fn need(deck: &Deck, lead: Seat, seat: Seat) -> f64 {
    let rate = f64::from(deck.rate.load(Relaxed).max(1));
    let (side, first) = (deck.side(seat), deck.side(lead));
    let own = f64::from(side.block.load(Relaxed));
    let late = f64::from(side.late());
    let ahead = f64::from(side.ahead.load(Relaxed));
    let block = first.seconds(f64::from(first.block.load(Relaxed)));
    let spare = SPARE + block / 2.;
    match seat {
        Seat::Out(_) if lead == seat => {
            let through = side.rate.load(Relaxed) == deck.rate.load(Relaxed);
            side.seconds(late) * rate + if through { 0. } else { ahead }
        }
        Seat::Out(_) => (side.seconds(late + own) + block + spare) * rate + ahead,
        Seat::In(_) => {
            // Its last block may be nearly as old as the next one is long.
            let own = side.seconds(late + own * 1.5 + ahead) + side.extra;
            (own + block + SPARE) * rate
        }
    }
}

/// What a stream is to the set, whichever way it goes.
struct Post {
    deck: Arc<Deck>,
    seat: Seat,
    rate: f64,
    /// Frames of the set for one of the device, as both say.
    ratio: f64,
    smooth: Smooth,
    core: Option<Box<Core>>,
    /// It has just got the core.
    fresh: bool,
    /// It was looked at whether there is time enough for it.
    judged: bool,
}
impl Post {
    #[cfg(test)]
    fn rate(&self) -> u32 {
        self.rate as u32
    }
    fn new(deck: Arc<Deck>, seat: Seat, rate: u32) -> Self {
        let _ = deck.rate.compare_exchange(0, rate, Relaxed, Relaxed);
        deck.side(seat).begin(rate);
        Self {
            ratio: f64::from(deck.rate.load(Relaxed)) / f64::from(rate),
            smooth: Smooth::new(f64::from(rate)),
            rate: f64::from(rate),
            core: None,
            fresh: false,
            judged: false,
            deck,
            seat,
        }
    }
    fn side(&self) -> &Side {
        self.deck.side(self.seat)
    }
    /// Take the core or leave it, as it was decided.
    fn attend(&mut self) {
        let lead = self.deck.lead.load(Acquire) == self.seat.code();
        match (lead, self.core.is_some()) {
            (true, false) => {
                self.core = self.deck.take();
                self.fresh = self.core.is_some();
            }
            (false, true) => {
                if let Some(core) = self.core.take() {
                    self.deck.put(core);
                }
            }
            _ => {}
        }
        // Whoever comes later may need more time than there is.
        let settled = !self.judged && self.side().runs();
        if settled && self.deck.started.load(Acquire) {
            self.judged = true;
            let Some(lead) = self.deck.lead().filter(|l| *l != self.seat) else {
                return;
            };
            let all = match self.seat {
                Seat::Out(_) => &self.deck.late_out,
                Seat::In(_) => &self.deck.late_in,
            };
            let spare = SPARE * f64::from(self.deck.rate.load(Relaxed)) / 2.;
            if need(&self.deck, lead, self.seat) - spare > f64::from(all.load(Relaxed)) {
                self.deck.short.store(true, Relaxed);
            }
        }
    }
    fn settled(&self) -> bool {
        self.smooth.age() > SETTLED
    }
}
impl Drop for Post {
    fn drop(&mut self) {
        self.side().end();
        if let Some(core) = self.core.take() {
            self.deck.put(core);
        }
    }
}

/// The callback of an output.
pub struct Speaks {
    post: Post,
    follow: Follow,
    channels: usize,
    /// Frames that the device was given.
    sent: u64,
    /// Which frame comes next while it leads, and how far ahead of it the core
    /// has to be.
    due: f64,
    depth: f64,
}
impl Speaks {
    #[cfg(test)]
    pub fn rate(&self) -> u32 {
        self.post.rate()
    }
    pub fn new(deck: Arc<Deck>, n: usize, channels: usize, rate: u32) -> Self {
        let post = Post::new(deck, Seat::Out(n), rate);
        let follow = Follow::new(post.ratio);
        let ahead = follow.reader.ahead() as u32;
        post.side().ahead.store(ahead, Relaxed);
        Self {
            post,
            follow,
            channels,
            sent: 0,
            due: 0.,
            depth: 0.,
        }
    }
    /// Interleaved frames of all channels of the device. The first of them is
    /// heard `late` frames after `now`, as far as the device tells.
    pub fn fill(&mut self, out: &mut [f32], late: f64, now: f64) {
        for (i, part) in out.chunks_mut(MOST * self.channels).enumerate() {
            self.part(part, late + (i * MOST) as f64, now);
        }
    }
    fn part(&mut self, out: &mut [f32], late: f64, now: f64) {
        out.fill(0.);
        let frames = out.len() / self.channels;
        let p = &mut self.post;
        p.smooth.look(now, self.sent as f64 - late);
        let own = p.smooth.line();
        // As it is on average, not in this callback.
        let late = self.sent as f64 - own.at(now);
        p.side().told(&p.smooth, p.rate, late, frames);
        p.attend();
        self.sent += frames as u64;
        let deck = p.deck.clone();
        let settled = p.settled();
        let goal = if let Some(core) = &mut p.core {
            if !core.begin(&deck, p.seat, p.smooth.age()) {
                return;
            }
            if std::mem::take(&mut p.fresh) {
                let least = match p.ratio == 1. {
                    true => 0.,
                    false => self.follow.reader.ahead() as f64,
                };
                self.depth = (core.late.0 - late * p.ratio).round().max(least);
                self.due = core.made as f64 - self.depth;
            }
            let line = Line {
                time: now,
                frame: self.due - late * p.ratio,
                speed: own.speed * p.ratio,
            };
            deck.line.write(line);
            let place = self.due;
            self.due += frames as f64 * p.ratio;
            core.work(&deck, self.due.ceil() + self.depth, line, settled);
            Goal {
                place,
                step: p.ratio,
                rates: (p.rate * p.ratio, p.rate),
                firm: true,
                settled,
            }
        } else {
            let line = deck.line.read();
            let Some(line) = line.filter(|l| now - l.time < STILL) else {
                let side = deck.side(p.seat);
                self.follow.leave(&side.tape, out, (self.channels, 0));
                return;
            };
            if !p.side().runs() {
                return;
            }
            Goal {
                place: line.at(now + late / own.speed),
                step: line.speed / own.speed,
                rates: (line.speed, own.speed),
                firm: false,
                settled,
            }
        };
        let side = deck.side(p.seat);
        self.follow
            .go(side, out, (self.channels, 0), goal, &deck.health);
    }
}

/// The callback of an input.
pub struct Hears {
    post: Post,
    channels: usize,
    /// What has to be added to the frames of the device to get those of the set,
    /// while it leads.
    base: f64,
}
impl Hears {
    #[cfg(test)]
    pub fn rate(&self) -> u32 {
        self.post.rate()
    }
    pub fn new(deck: Arc<Deck>, n: usize, channels: usize, rate: u32) -> Self {
        Self {
            post: Post::new(deck, Seat::In(n), rate),
            channels,
            base: 0.,
        }
    }
    /// Interleaved frames. The last of them was heard `late` frames before
    /// `now`, as far as the device tells. None for all but the last part of a
    /// block that comes in several.
    pub fn take(&mut self, data: &[f32], late: Option<f64>, now: f64) {
        let p = &mut self.post;
        let frames = data.len() / self.channels;
        let deck = p.deck.clone();
        let side = deck.side(p.seat);
        side.tape.write(data, self.channels, 0);
        let Some(late) = late else { return };
        let end = side.tape.written() as f64;
        p.smooth.look(now, end + late);
        let mut own = p.smooth.line();
        side.told(&p.smooth, p.rate, own.at(now) - end, frames);
        p.attend();
        let settled = p.settled();
        if let Some(core) = &mut p.core {
            if core.begin(&deck, p.seat, p.smooth.age()) {
                let here = own.at(now) * p.ratio;
                if std::mem::take(&mut p.fresh) {
                    self.base = core.made as f64 - here;
                }
                let goal = self.base + here;
                let line = Line {
                    time: now,
                    frame: goal - core.late.0,
                    speed: own.speed * p.ratio,
                };
                deck.line.write(line);
                core.work(&deck, goal.floor(), line, settled);
            }
        }
        // What nobody can know of but whoever has measured it.
        own.frame += side.extra * p.rate;
        side.board.write(own);
    }
}
