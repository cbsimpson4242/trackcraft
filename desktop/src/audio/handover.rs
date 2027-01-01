// SPDX-License-Identifier: GPL-3.0-or-later
//! Beginning at an exact moment, and going on with another playback on the
//! same device without a gap.
//!
//! A playback that has to stay with others outside of the program cannot just
//! start whenever a device is ready. The output callback itself holds it back
//! until its moment has come, or leaves out what came too late. When the song
//! goes on at another tempo or place, the next playback is made ready beside
//! the one that is heard and handed to the callback, which changes over from
//! one to the other within a hundredth of a second.
//!
//! The callback neither allocates nor waits for any of this. What it has done
//! with goes back through a queue, to be taken apart somewhere else.
use super::*;
use crate::audio::exact::Exact;
use std::time::{Duration, Instant};

/// When a playback begins.
#[derive(Clone, Copy, Debug)]
pub enum Begin {
    /// Its first frame is heard at this moment, as far as the device tells how
    /// long that takes.
    At(Instant),
    /// Its first frame is heard no sooner than this after the device begins.
    After(Duration),
    /// With this device frame of the playback before it.
    With(u64),
}
/// Holds a playback back.
pub(super) struct Gate {
    begin: Begin,
    /// The first callback, and how many frames were asked for since.
    first: Option<Instant>,
    asked: u64,
    /// By how many seconds the last callbacks were heard later than counted
    /// from the first. They come late at times, but never early, so the least
    /// of them is right. Older ones do not count, because a device may take a
    /// while to get going.
    late: [f64; RECENT],
    calls: usize,
}
const RECENT: usize = 12;
impl Gate {
    pub fn new(begin: Begin) -> Self {
        Self {
            begin,
            first: None,
            asked: 0,
            late: [f64::INFINITY; RECENT],
            calls: 0,
        }
    }
    /// Frames until it begins, and the moment from when that counts. Negative
    /// when it has passed.
    fn left(&mut self, now: Instant, rate: u32, played: u64, late: u32) -> (i64, Instant) {
        match self.begin {
            Begin::With(frame) => (frame as i64 - played as i64, now),
            Begin::At(_) | Begin::After(_) => {
                // Everything in seconds after the first callback.
                let first = *self.first.get_or_insert(now);
                let since = |t: Instant| {
                    let behind = first.saturating_duration_since(t).as_secs_f64();
                    t.saturating_duration_since(first).as_secs_f64() - behind
                };
                let delay = late as f64 / rate as f64;
                let due = self.asked as f64 / rate as f64;
                self.late[self.calls % RECENT] = since(now) + delay - due;
                self.calls += 1;
                // When the first frame of this callback is at the speakers.
                let heard = due + self.late.iter().copied().fold(f64::INFINITY, f64::min);
                let at = match self.begin {
                    Begin::At(at) => since(at),
                    // Nothing of it is left out if that has passed already.
                    Begin::After(wait) => heard.max(wait.as_secs_f64()),
                    Begin::With(_) => heard,
                };
                // The moment this callback should have come.
                let late = (since(now) + delay - heard).max(0.);
                let called = now.checked_sub(Duration::from_secs_f64(late));
                let left = ((at - heard) * rate as f64).round() as i64;
                (left, called.unwrap_or(now))
            }
        }
    }
}
/// The callback's end of the queues.
pub(super) struct Relay {
    rate: u32,
    inbox: Consumer<Box<Speaker>>,
    outbox: Producer<Box<Speaker>>,
    next: Option<Box<Speaker>>,
    /// What is still faded out, and for how many frames that has been so.
    old: Option<(Box<Speaker>, usize)>,
}
/// The other end, with the playback that is heard.
pub(super) struct Hand {
    pub to: Producer<Box<Speaker>>,
    pub from: Consumer<Box<Speaker>>,
    pub buffer: usize,
    /// The strand that notes played by hand and previews join.
    pub cue: usize,
}
/// What is heard on its way out, under what follows it.
pub(super) struct Fade<'a> {
    old: &'a mut Speaker,
    at: &'a mut usize,
    most: usize,
    moved: usize,
    /// The frame of the device that is next.
    sat: u64,
}
impl Fade<'_> {
    /// Under the next frame of every strand.
    pub fn mix(&mut self, new: &mut [Frame]) {
        if *self.at >= self.most {
            return;
        }
        let x = (*self.at as f32 + 0.5) / self.most as f32;
        let up = 0.5 - 0.5 * (std::f32::consts::PI * x).xcos();
        *self.at += 1;
        let mut old = [[0.; 2]; io::wiring::STRANDS];
        let speed = self.old.speed();
        self.old.make(speed, self.most - *self.at + 1, self.sat);
        self.sat += 1;
        if let Some(by) = self.old.pull(speed, &mut old[..new.len()]) {
            self.moved += by;
        }
        let pairs = new.as_flattened_mut().iter_mut().zip(old.as_flattened());
        for (new, old) in pairs {
            *new = *new * up + old * (1. - up);
        }
    }
    pub fn end(self) {
        self.old.stats.advance(self.moved, 0.);
    }
}
/// Frames that one fades into the other for.
fn blend(rate: u32) -> usize {
    rate as usize / 100
}
/// The same in frames of the timeline. What takes over begins so much before
/// the moment it is meant for, so that nothing of that is faded.
pub const BLEND: u64 = Rate::FILE.u64() / 100;

impl Speaker {
    /// Let others follow this one on its device.
    pub(super) fn relayed(&mut self, rate: u32, buffer: usize) -> Hand {
        // One is on its way at a time, and a few may wait to be fetched.
        let (to, inbox) = RingBuffer::new(4);
        let (outbox, from) = RingBuffer::new(16);
        self.relay = Some(Box::new(Relay {
            rate,
            inbox,
            outbox,
            next: None,
            old: None,
        }));
        Hand {
            to,
            from,
            buffer,
            cue: self.cue,
        }
    }
    /// One callback for so many frames. `each` gets every strand of one after
    /// another. The first of them is frame `sat` of a shared device. True if a
    /// queue ran dry.
    pub(super) fn turn(
        &mut self,
        frames: usize,
        at: Instant,
        sat: Option<u64>,
        each: &mut dyn FnMut(&[Frame]),
    ) -> bool {
        let reported = self.stats.late.load(Relaxed);
        let call = self.counter.call(frames, at, reported);
        self.stats.pulse.tell(call);
        let sat = sat.unwrap_or(call.asked);
        if self.gate.is_none() && self.relay.as_ref().is_none_or(|r| r.quiet()) {
            return self.sound(frames, at, sat, None, each);
        }
        let Some(mut relay) = self.relay.take() else {
            // Nothing is told about the rate without one.
            return self.sound(frames, at, sat, None, each);
        };
        let dry = self.relay_on(&mut relay, frames, call, sat, each);
        self.relay = Some(relay);
        dry
    }
    /// Nothing but what is played by hand or listened to, for so many frames.
    fn idle(&mut self, frames: usize, each: &mut dyn FnMut(&[Frame])) {
        let total = self.stats.frames.load(Relaxed);
        self.attend(total);
        let mut strands = [[0f32; 2]; io::wiring::STRANDS];
        let width = self.steer.width();
        for _ in 0..frames {
            strands[..=width].fill([0.; 2]);
            self.join(total, &mut strands);
            each(&strands[..=width]);
        }
    }
    fn relay_on(
        &mut self,
        relay: &mut Relay,
        frames: usize,
        mut call: super::pulse::Call,
        sat: u64,
        each: &mut dyn FnMut(&[Frame]),
    ) -> bool {
        let rate = relay.rate;
        // The very first one of a device waits for itself.
        let waited = self.wait(&mut call, rate, frames, sat);
        let at = call.at;
        let later = |frames: usize| at + Duration::from_secs_f64(frames as f64 / rate as f64);
        let mut from = match waited {
            Some(from) => {
                self.gate = None;
                from
            }
            None => {
                self.idle(frames, each);
                return false;
            }
        };
        if from > 0 {
            self.idle(from, each);
        }
        if relay.old.is_none() && relay.next.is_none() {
            relay.next = relay.inbox.pop().ok();
        }
        if let Some(next) = &relay.next {
            next.stats.pulse.tell(call);
        }
        let mut dry = false;
        while from < frames {
            let mut to = frames;
            let most = blend(rate);
            if relay.old.as_ref().is_some_and(|o| o.1 >= most) && !relay.outbox.is_full() {
                if let Some((gone, _)) = relay.old.take() {
                    let _ = relay.outbox.push(gone);
                }
            }
            if let Some((old, done)) = relay.old.as_mut().filter(|o| o.1 < most) {
                to = to.min(from + most - *done);
                let sat = sat + from as u64;
                let fade = Fade {
                    old,
                    at: done,
                    most,
                    moved: 0,
                    sat,
                };
                dry |= self.sound(to - from, later(from), sat, Some(fade), each);
                from = to;
                continue;
            }
            let mut turn = false;
            if let Some(next) = &mut relay.next {
                // One that is over does not get any further.
                let over = self.stats.finished.load(Relaxed);
                let played = self.stats.frames.load(Relaxed);
                let played = if over { None } else { Some(played) };
                let sat = sat + from as u64;
                match next.follow(played, later(from), rate, frames - from, sat) {
                    Some(0) => turn = true,
                    Some(n) => to = to.min(from + n),
                    None => {}
                }
            }
            if turn {
                if let Some(mut next) = relay.next.take() {
                    let late = self.stats.late.load(Relaxed);
                    next.stats.late.store(late, Relaxed);
                    next.gate = None;
                    // Who plays on the keys or listens to something does not
                    // notice.
                    std::mem::swap(&mut self.keys, &mut next.keys);
                    std::mem::swap(&mut self.guest, &mut next.guest);
                    std::mem::swap(&mut self.counter, &mut next.counter);
                    let count = |s: &Speaker| s.stats.frames.load(Relaxed);
                    let (was, is) = (count(self), count(&next));
                    if let Some(guest) = &mut next.guest {
                        guest.recount(was, is);
                    }
                    let late = std::mem::take(&mut next.late);
                    if late > 0 {
                        // Its first frame would have been so much earlier.
                        next.stats.sit(sat + from as u64, late as u64);
                    }
                    let joined = self.join_live(&mut next);
                    std::mem::swap(self, &mut *next);
                    relay.old = Some((next, if joined { most } else { 0 }));
                    self.skip(late, sat + from as u64);
                }
                continue;
            }
            let sat = sat + from as u64;
            dry |= self.sound(to - from, later(from), sat, None, each);
            from = to;
        }
        dry
    }
    /// Go on with the live part of the one before, if this is made for that.
    fn join_live(&mut self, next: &mut Self) -> bool {
        let Some(front) = next.front.as_mut().filter(|f| f.joins()) else {
            return false;
        };
        let Some(old) = self.front.take() else {
            return false;
        };
        front.follow(old, &mut self.rx);
        if self.steer.width() == next.steer.width() {
            std::mem::swap(&mut self.steer, &mut next.steer);
        }
        true
    }
    /// Work out so many frames that nobody hears any more.
    fn skip(&mut self, frames: usize, sat: u64) {
        let (speed, width) = (self.speed(), self.steer.width());
        let mut strands = [[0f32; 2]; io::wiring::STRANDS];
        let mut moved = 0;
        for i in 0..frames {
            self.make(speed, frames - i, sat);
            match self.pull(speed, &mut strands[..width]) {
                Some(by) => moved += by,
                None => break,
            }
        }
        if moved > 0 {
            self.stats.advance(moved, 0.);
        }
    }
    /// Leave out what should have been heard already by frame `sat` of the
    /// device, of `late` frames since the beginning. False as long as not all
    /// of it is there, with some more to go on with.
    fn drop_late(&mut self, late: usize, at: Instant, sat: u64) -> bool {
        // What hardware gives back counts from the first look, so the frame
        // that is due has to do so as well.
        self.stats.sit(sat, late as u64);
        let born = self.stats.born().unwrap_or(sat as i64);
        let late = (sat as i64 - born).max(0) as usize;
        self.stats.pulse.set(late as u64, at);
        let done = self.stats.frames.load(Relaxed) as usize;
        let width = self.steer.width();
        let n = late.saturating_sub(done).min(self.rx.slots() / width);
        for _ in 0..n * width {
            let _ = self.rx.pop();
        }
        self.stats.advance(n, 0.);
        let enough = self.rx.slots() >= self.rx.buffer().capacity() / 2;
        done + n >= late && enough || self.rx.is_abandoned()
    }
    /// The frame of this callback that a playback without one before it begins
    /// with. None if that comes later.
    /// Knows better than the callback itself when that should have come.
    fn wait(
        &mut self,
        call: &mut super::pulse::Call,
        rate: u32,
        frames: usize,
        sat: u64,
    ) -> Option<usize> {
        let Some(gate) = &mut self.gate else {
            return Some(0);
        };
        let (left, at) = gate.left(call.at, rate, 0, call.ahead);
        call.at = at;
        self.stats.pulse.tell(*call);
        gate.asked += frames as u64;
        self.ready(left, at, rate, frames, sat)
    }
    /// How many frames of the one before it are to be heard before this one
    /// follows. None if it does not within the next ones.
    fn follow(
        &mut self,
        played: Option<u64>,
        at: Instant,
        rate: u32,
        frames: usize,
        sat: u64,
    ) -> Option<usize> {
        let (left, at) = match (&mut self.gate, played) {
            (Some(gate), Some(played)) => match gate.begin {
                Begin::With(_) => gate.left(at, rate, played, 0),
                Begin::At(due) => {
                    // The device has been running for long.
                    let late = self.stats.late.load(Relaxed);
                    let heard = at + Duration::from_secs_f64(late as f64 / rate as f64);
                    let ahead = due.saturating_duration_since(heard).as_secs_f64();
                    let behind = heard.saturating_duration_since(due).as_secs_f64();
                    (((ahead - behind) * rate as f64).round() as i64, at)
                }
                Begin::After(_) => (0, at),
            },
            _ => (0, at),
        };
        self.ready(left, at, rate, frames, sat)
    }
    fn ready(
        &mut self,
        left: i64,
        at: Instant,
        rate: u32,
        frames: usize,
        sat: u64,
    ) -> Option<usize> {
        if left > 0 {
            let ahead = Duration::from_secs_f64(left as f64 / rate as f64);
            self.stats.pulse.set(0, at + ahead);
            return Some(left as usize).filter(|n| *n < frames);
        }
        if self.front.is_some() {
            // It is made in the callback, so that is where it catches up.
            (self.late, self.gate) = (-left as usize, None);
            self.stats.pulse.set(-left as u64, at);
            return Some(0);
        }
        self.drop_late(-left as usize, at, sat).then_some(0)
    }
}
impl Relay {
    fn quiet(&self) -> bool {
        self.old.is_none() && self.next.is_none() && self.inbox.is_empty()
    }
    /// The queue of the one that comes next.
    #[cfg(test)]
    pub fn waiting(&self) -> Option<&Consumer<Frame>> {
        self.next.as_ref().map(|n| &n.rx)
    }
}

impl Playback {
    /// The device frame of this playback that is current with a performance
    /// frame, which may not have been reached.
    fn device_frame(&self, count: f64) -> u64 {
        let count = self.board.gauge().own_at(count);
        let frames = count - self.first as f64 + self.intro as f64;
        (frames.max(0.) * self.rate as f64 / self.own.f64()).round() as u64
    }
    /// Another playback of `s`, that goes on in place of this one when this
    /// one reaches the performance frame `count`. `start` is where it begins
    /// by then. From now on the other one has the device. This one is heard
    /// until then and has to be kept until `faded` counts it.
    ///
    /// Gives nothing if this one has no device to hand on, or if the other one
    /// cannot go on with what this one has there.
    pub fn hand_over(
        &mut self,
        s: &Session,
        start: u64,
        cycle: bool,
        opening: performance::Opening,
        roll: takes::Roll,
        count: f64,
    ) -> Result<Option<Self>> {
        self.go_over(s, start, cycle, opening, roll, Some(count))
    }
    /// The same as soon as it is ready, or when `roll` says so. This is how the
    /// song starts and stops while something is played live: that sounds on.
    pub fn change_over(
        &mut self,
        s: &Session,
        start: u64,
        cycle: bool,
        opening: performance::Opening,
        roll: takes::Roll,
    ) -> Result<Option<Self>> {
        self.go_over(s, start, cycle, opening, roll, None)
    }
    /// Another playback of this project can go on in place of this one. What
    /// sounds cannot go on at another rate.
    pub fn hands_on(&self, s: &Session) -> bool {
        let free = self.hand.as_ref().is_some_and(|h| !h.to.is_full());
        let hardware = !self.desk.bound() || self.lives();
        let fits = self.own == s.chosen && self.desk.carries(s);
        free && (!self.done() || self.lives()) && hardware && fits
    }
    /// Something is played live here.
    pub fn lives(&self) -> bool {
        self.keys.open()
    }
    fn go_over(
        &mut self,
        s: &Session,
        start: u64,
        cycle: bool,
        opening: performance::Opening,
        roll: takes::Roll,
        count: Option<f64>,
    ) -> Result<Option<Self>> {
        let Some(hand) = self.hand.as_ref().filter(|_| self.hands_on(s)) else {
            return Ok(None);
        };
        // Hardware that takes part in two songs at once is in step with neither.
        if count.is_some() && self.desk.bound() {
            return Ok(None);
        }
        // What is played live in both sounds on.
        let on = self.lives() && !roll.live.is_empty();
        // Other connectors need another queue.
        let Some(desk) = self.desk.twin(s, on) else {
            return Ok(None);
        };
        let mut roll = roll;
        if count.is_some() {
            roll.begin = None;
        }
        roll.carried = count.and_then(|count| self.carried(count, roll.slip));
        roll.tenant = on.then_some(self.tenant);
        let (rate, buffer) = (self.rate, hand.buffer);
        let (mut p, mut speaker) =
            Self::prime_on(s, start, cycle, rate, buffer, opening, roll, desk)?;
        if let Some(count) = count {
            speaker.gate = Some(Gate::new(Begin::With(self.device_frame(count))));
        }
        if on {
            // Keys go where they went, whoever plays them.
            p.keys = self.keys.clone();
        }
        speaker
            .stats
            .late
            .store(self.stats.late.load(Relaxed), Relaxed);
        // What the device tells is told to the first one on it.
        p.origin = self.origin.clone().or_else(|| Some(self.stats.clone()));
        p.stream = self.stream.take();
        p.plug = self.plug.take();
        p.hand = self.hand.take();
        std::mem::swap(&mut p.cue, &mut self.cue);
        std::mem::swap(&mut p.preview, &mut self.preview);
        speaker.holes = p.desk.holes();
        if let Some(hand) = &mut p.hand {
            speaker.cue = hand.cue;
            let _ = hand.to.push(Box::new(speaker));
        }
        plugins::live::lead(p.tenant);
        Ok(Some(p))
    }
    /// Take apart what the callback is done with. Gives the number of
    /// playbacks before this one that are not heard any more, oldest first.
    pub fn faded(&mut self) -> usize {
        let hand = self.hand.as_mut();
        hand.map_or(0, |h| std::iter::from_fn(|| h.from.pop().ok()).count())
    }
}

#[cfg(test)]
#[path = "handover_tests.rs"]
mod tests;
