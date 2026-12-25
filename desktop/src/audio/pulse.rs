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

pub(super) struct Pulse {
    /// Odd while the other two change.
    turn: AtomicU64,
    frames: AtomicU64,
    nanos: AtomicU64,
}
impl Default for Pulse {
    fn default() -> Self {
        // Settled here, so that no callback is the first to ask.
        epoch();
        Self {
            turn: AtomicU64::new(0),
            frames: AtomicU64::new(0),
            nanos: AtomicU64::new(0),
        }
    }
}
impl Pulse {
    /// Called by one callback thread, with the total before this callback.
    pub fn beat(&self, frames: u64) {
        self.set(frames, Instant::now());
    }
    pub fn set(&self, frames: u64, at: Instant) {
        let turn = self.turn.load(Relaxed);
        self.turn.store(turn + 1, Relaxed);
        fence(Release);
        self.frames.store(frames, Relaxed);
        let nanos = at.saturating_duration_since(epoch()).as_nanos() as u64;
        self.nanos.store(nanos, Relaxed);
        self.turn.store(turn + 2, Release);
    }
    /// The last total and its moment. None before the first callback.
    pub fn read(&self) -> Option<(u64, Instant)> {
        loop {
            let turn = self.turn.load(Acquire);
            if turn == 0 {
                return None;
            }
            let (frames, nanos) = (self.frames.load(Relaxed), self.nanos.load(Relaxed));
            fence(Acquire);
            if turn & 1 == 0 && self.turn.load(Relaxed) == turn {
                return Some((frames, epoch() + Duration::from_nanos(nanos)));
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
