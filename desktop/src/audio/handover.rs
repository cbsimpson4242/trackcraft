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
use std::time::{Duration, Instant};

/// When a playback begins.
#[derive(Clone, Copy, Debug)]
#[allow(dead_code)]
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
    pub channels: usize,
    pub buffer: usize,
    /// Where the outputs of the cue begin, if it has its own.
    pub second: Option<usize>,
}
/// What is heard on its way out, under what follows it.
pub(super) struct Fade<'a> {
    old: &'a mut Speaker,
    at: &'a mut usize,
    most: usize,
    moved: usize,
    speed: f64,
}
impl Fade<'_> {
    pub fn mix(&mut self, mix: &mut Frame, cue: &mut Frame) {
        if *self.at >= self.most {
            return;
        }
        let x = (*self.at as f32 + 0.5) / self.most as f32;
        let up = 0.5 - 0.5 * (std::f32::consts::PI * x).cos();
        *self.at += 1;
        let (mut a, mut b) = ([0.; 2], [0.; 2]);
        if let Some((frame, by)) = self.old.next(self.speed) {
            self.moved += by;
            a = frame;
            let second = self.old.second.as_mut();
            b = second.map_or(b, |s| s.next(self.speed, &self.old.steer));
        }
        for (new, old) in mix.iter_mut().zip(a).chain(cue.iter_mut().zip(b)) {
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
#[allow(dead_code)]
pub const BLEND: u64 = RATE as u64 / 100;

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
            channels: self.channels,
            buffer,
            second: self.second.as_ref().map(|s| s.at),
        }
    }
    /// One callback.
    pub(super) fn fill<T: SizedSample + FromSample<f32>>(&mut self, data: &mut [T]) {
        self.fill_at(data, Instant::now());
    }
    pub(super) fn fill_at<T: SizedSample + FromSample<f32>>(
        &mut self,
        data: &mut [T],
        at: Instant,
    ) {
        let frames = data.len() / self.channels;
        let reported = self.stats.late.load(Relaxed);
        let call = self.counter.call(frames, at, reported);
        self.stats.pulse.tell(call);
        if self.gate.is_none() && self.relay.as_ref().is_none_or(|r| r.quiet()) {
            return self.sound(data, at, None);
        }
        let Some(mut relay) = self.relay.take() else {
            // Nothing is told about the rate without one.
            return self.sound(data, at, None);
        };
        self.relay_on(&mut relay, data, call);
        self.relay = Some(relay);
    }
    fn relay_on<T: SizedSample + FromSample<f32>>(
        &mut self,
        relay: &mut Relay,
        data: &mut [T],
        mut call: super::pulse::Call,
    ) {
        let (rate, channels) = (relay.rate, self.channels);
        let frames = data.len() / channels;
        // The very first one of a device waits for itself.
        let waited = self.wait(&mut call, rate, frames);
        let at = call.at;
        let later = |frames: usize| at + Duration::from_secs_f64(frames as f64 / rate as f64);
        let mut from = match waited {
            Some(from) => {
                self.gate = None;
                from
            }
            None => {
                data.fill(T::from_sample(0f32));
                return;
            }
        };
        data[..from * channels].fill(T::from_sample(0f32));
        if relay.old.is_none() && relay.next.is_none() {
            relay.next = relay.inbox.pop().ok();
        }
        if let Some(next) = &relay.next {
            next.stats.pulse.tell(call);
        }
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
                let speed = f64::from(self.stats.steer.load(Relaxed)) * 1e-9;
                let fade = Fade {
                    old,
                    at: done,
                    most,
                    moved: 0,
                    speed,
                };
                let part = &mut data[from * channels..to * channels];
                self.sound(part, later(from), Some(fade));
                from = to;
                continue;
            }
            let mut turn = false;
            if let Some(next) = &mut relay.next {
                // One that is over does not get any further.
                let over = self.stats.finished.load(Relaxed);
                let played = self.stats.frames.load(Relaxed);
                let played = if over { None } else { Some(played) };
                match next.follow(played, later(from), rate, frames - from) {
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
                    // Who plays on the keys does not notice.
                    std::mem::swap(&mut self.keys, &mut next.keys);
                    std::mem::swap(&mut self.counter, &mut next.counter);
                    std::mem::swap(self, &mut *next);
                    relay.old = Some((next, 0));
                }
                continue;
            }
            self.sound(&mut data[from * channels..to * channels], later(from), None);
            from = to;
        }
    }
    /// Leave out what should have been heard already, of `late` frames since
    /// the beginning. False as long as not all of it is there, with some more
    /// to go on with.
    fn drop_late(&mut self, late: usize, at: Instant) -> bool {
        self.stats.pulse.set(late as u64, at);
        let done = self.stats.frames.load(Relaxed) as usize;
        let n = late.saturating_sub(done).min(self.rx.slots());
        for _ in 0..n {
            let _ = self.rx.pop();
            if let Some(second) = &mut self.second {
                let _ = second.rx.pop();
            }
        }
        self.stats.advance(n, 0.);
        let enough = self.rx.slots() >= self.rx.buffer().capacity() / 2;
        done + n >= late && enough || self.rx.is_abandoned()
    }
    /// The frame of this callback that a playback without one before it begins
    /// with. None if that comes later.
    /// Knows better than the callback itself when that should have come.
    fn wait(&mut self, call: &mut super::pulse::Call, rate: u32, frames: usize) -> Option<usize> {
        let Some(gate) = &mut self.gate else {
            return Some(0);
        };
        let (left, at) = gate.left(call.at, rate, 0, call.ahead);
        call.at = at;
        self.stats.pulse.tell(*call);
        gate.asked += frames as u64;
        self.ready(left, at, rate, frames)
    }
    /// How many frames of the one before it are to be heard before this one
    /// follows. None if it does not within the next ones.
    fn follow(
        &mut self,
        played: Option<u64>,
        at: Instant,
        rate: u32,
        frames: usize,
    ) -> Option<usize> {
        let (left, at) = match (&mut self.gate, played) {
            (Some(gate), Some(played)) => gate.left(at, rate, played, 0),
            _ => (0, at),
        };
        self.ready(left, at, rate, frames)
    }
    fn ready(&mut self, left: i64, at: Instant, rate: u32, frames: usize) -> Option<usize> {
        if left > 0 {
            let ahead = Duration::from_secs_f64(left as f64 / rate as f64);
            self.stats.pulse.set(0, at + ahead);
            return Some(left as usize).filter(|n| *n < frames);
        }
        self.drop_late(-left as usize, at).then_some(0)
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
    #[allow(dead_code)]
    fn device_frame(&self, count: f64) -> u64 {
        let frames = count - self.start as f64 + self.intro as f64;
        (frames.max(0.) * self.rate as f64 / RATE as f64).round() as u64
    }
    /// Another playback of `s`, that goes on in place of this one when this
    /// one reaches the performance frame `count`. `start` is where it begins
    /// by then. From now on the other one has the device. This one is heard
    /// until then and has to be kept until `faded` counts it.
    ///
    /// Gives nothing if this one has no device to hand on.
    #[allow(dead_code)]
    pub fn hand_over(
        &mut self,
        s: &Session,
        start: u64,
        cycle: bool,
        opening: performance::Opening,
        roll: takes::Roll,
        count: f64,
    ) -> Result<Option<Self>> {
        let Some(hand) = self.hand.as_ref().filter(|h| !h.to.is_full()) else {
            return Ok(None);
        };
        if self.done() {
            return Ok(None);
        }
        let roll = takes::Roll {
            phones: phones::Setup {
                apart: hand.second.is_some(),
                ..roll.phones
            },
            begin: None,
            ..roll
        };
        let (rate, buffer) = (self.rate, hand.buffer);
        let (mut p, mut speaker) = Self::prime(s, start, cycle, rate, buffer, opening, roll)?;
        speaker.channels = hand.channels;
        if let (Some(second), Some(at)) = (&mut speaker.second, hand.second) {
            second.at = at;
        }
        speaker.gate = Some(Gate::new(Begin::With(self.device_frame(count))));
        speaker
            .stats
            .late
            .store(self.stats.late.load(Relaxed), Relaxed);
        // What the device tells is told to the first one on it.
        p.origin = self.origin.clone().or_else(|| Some(self.stats.clone()));
        p.stream = self.stream.take();
        p.hand = self.hand.take();
        std::mem::swap(&mut p.cue, &mut self.cue);
        if let Some(hand) = &mut p.hand {
            let _ = hand.to.push(Box::new(speaker));
        }
        plugins::live::lead(p.tenant);
        Ok(Some(p))
    }
    /// Take apart what the callback is done with. Gives the number of
    /// playbacks before this one that are not heard any more, oldest first.
    #[allow(dead_code)]
    pub fn faded(&mut self) -> usize {
        let hand = self.hand.as_mut();
        hand.map_or(0, |h| std::iter::from_fn(|| h.from.pop().ok()).count())
    }
}

#[cfg(test)]
#[path = "handover_tests.rs"]
mod tests;
