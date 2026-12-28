// SPDX-License-Identifier: GPL-3.0-or-later
//! When a device last asked for audio, or delivered some, and how much in all.
//! The callback writes three atomics. Readers retry if they catch it halfway,
//! so nobody ever waits for anybody.
use std::{
    sync::{
        atomic::{fence, AtomicU64, Ordering::*},
        OnceLock,
    },
    time::{Duration, Instant},
};

/// Moments are kept in nanoseconds after this one.
fn epoch() -> Instant {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    *EPOCH.get_or_init(Instant::now)
}

/// What a device says about one callback, for whoever wants to know when its
/// sound is heard.
#[derive(Clone, Copy, Debug)]
pub(super) struct Call {
    /// Device frames it has asked for before this callback.
    pub asked: u64,
    pub at: Instant,
    /// Frames from here to the speakers.
    pub ahead: u32,
}
/// Counts what a device asks for, whoever plays on it.
#[derive(Clone, Copy, Default)]
pub(super) struct Counter {
    asked: u64,
    most: usize,
}
impl Counter {
    /// One callback for so many frames, on a device that reports a latency.
    ///
    /// Some report none at all. A callback that has to fill whatever is free
    /// still shows it: the less there is to fill, the more is waiting to be
    /// played. A late one has more to fill, by just as much as it is late.
    pub fn call(&mut self, frames: usize, at: Instant, reported: u32) -> Call {
        self.most = self.most.max(frames);
        let call = Call {
            asked: self.asked,
            at,
            ahead: reported.max((self.most - frames) as u32),
        };
        self.asked += frames as u64;
        call
    }
}

pub(super) struct Pulse {
    /// Odd while the others change, but for what the next beat takes along.
    turn: AtomicU64,
    frames: AtomicU64,
    nanos: AtomicU64,
    told: [AtomicU64; 3],
    call: [AtomicU64; 3],
}
impl Default for Pulse {
    fn default() -> Self {
        // Settled here, so that no callback is the first to ask.
        epoch();
        Self {
            turn: AtomicU64::new(0),
            frames: AtomicU64::new(0),
            nanos: AtomicU64::new(0),
            told: Default::default(),
            call: Default::default(),
        }
    }
}
fn nanos(at: Instant) -> u64 {
    at.saturating_duration_since(epoch()).as_nanos() as u64
}
impl Pulse {
    /// What the device says about the callback that the next beats are in.
    pub fn tell(&self, call: Call) {
        for (to, x) in (self.told.iter()).zip([call.asked, nanos(call.at), call.ahead.into()]) {
            to.store(x, Relaxed);
        }
    }
    /// The last beat, with what the device said about its callback.
    pub fn read_call(&self) -> Option<(u64, Instant, Call)> {
        self.settled(|| {
            let [asked, at, ahead] = [0, 1, 2].map(|k| self.call[k].load(Relaxed));
            Call {
                asked,
                at: epoch() + Duration::from_nanos(at),
                ahead: ahead as u32,
            }
        })
        .map(|((frames, at), call)| (frames, at, call))
    }
    /// Called by one callback thread, with the total before this callback.
    pub fn beat(&self, frames: u64) {
        self.set(frames, Instant::now());
    }
    pub fn set(&self, frames: u64, at: Instant) {
        let turn = self.turn.load(Relaxed);
        self.turn.store(turn + 1, Relaxed);
        fence(Release);
        self.frames.store(frames, Relaxed);
        self.nanos.store(nanos(at), Relaxed);
        for (to, from) in self.call.iter().zip(&self.told) {
            to.store(from.load(Relaxed), Relaxed);
        }
        self.turn.store(turn + 2, Release);
    }
    /// The last total and its moment. None before the first callback.
    pub fn read(&self) -> Option<(u64, Instant)> {
        self.settled(|| ()).map(|(beat, ())| beat)
    }
    /// The same, with something else that was written at the same time.
    fn settled<T>(&self, more: impl Fn() -> T) -> Option<((u64, Instant), T)> {
        loop {
            let turn = self.turn.load(Acquire);
            if turn == 0 {
                return None;
            }
            let (frames, nanos) = (self.frames.load(Relaxed), self.nanos.load(Relaxed));
            let more = more();
            fence(Acquire);
            if turn & 1 == 0 && self.turn.load(Relaxed) == turn {
                return Some(((frames, epoch() + Duration::from_nanos(nanos)), more));
            }
            std::hint::spin_loop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{atomic::AtomicBool, Arc};
    #[test]
    fn readers_never_see_half_an_update() {
        let pulse = Arc::new(Pulse::default());
        assert!(pulse.read().is_none());
        let stop = Arc::new(AtomicBool::new(false));
        let (p, s) = (pulse.clone(), stop.clone());
        let base = Instant::now();
        let writer = std::thread::spawn(move || {
            let mut n = 0;
            while !s.load(Relaxed) {
                n += 1;
                p.set(n, base + Duration::from_nanos(n * 7));
            }
        });
        for _ in 0..200_000 {
            if let Some((n, at)) = pulse.read() {
                assert_eq!(at, base + Duration::from_nanos(n * 7));
            }
        }
        stop.store(true, Relaxed);
        writer.join().unwrap();
    }
}
