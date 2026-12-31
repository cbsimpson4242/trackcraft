// SPDX-License-Identifier: GPL-3.0-or-later
//! A window on a running module. The engine writes, the screen reads, and
//! neither ever waits for the other: samples go through a ring that is far
//! longer than what is read from it, and a reader that was overtaken notices.
use crate::session::Rate;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::*};

/// Frames kept, a little over half a second, and as many times more as a
/// window at a higher rate is longer.
const LEN: usize = 1 << 15;
/// Values a device can show beside its signal.
pub const LEVELS: usize = 8;

pub struct Tap {
    rate: Rate,
    /// Left and right before the module, then after it.
    data: Box<[[AtomicU32; 4]]>,
    head: AtomicU64,
    levels: [AtomicU32; LEVELS],
}
#[cfg(test)]
impl Default for Tap {
    fn default() -> Self {
        Self::new(Rate::FILE)
    }
}
impl Tap {
    pub fn new(rate: Rate) -> Self {
        let len = LEN * rate.fold();
        Self {
            rate,
            data: (0..len).map(|_| Default::default()).collect(),
            head: AtomicU64::new(0),
            levels: Default::default(),
        }
    }
    /// The rate of what goes through.
    pub fn rate(&self) -> Rate {
        self.rate
    }
    /// Most frames read at once.
    pub fn view(&self) -> usize {
        self.data.len() / 2
    }
    pub(super) fn write(&self, before: &[f32], after: &[f32]) {
        let mut at = self.head.load(Relaxed);
        for (a, b) in before.chunks_exact(2).zip(after.chunks_exact(2)) {
            let cell = &self.data[at as usize % self.data.len()];
            for (slot, x) in cell.iter().zip([a[0], a[1], b[0], b[1]]) {
                slot.store(x.to_bits(), Relaxed);
            }
            at += 1;
        }
        self.head.store(at, Release);
    }
    /// Set a level. The screen eases it, so this is the momentary value.
    pub(super) fn level(&self, i: usize, value: f32) {
        self.levels[i].store(value.to_bits(), Relaxed);
    }
    pub fn read_level(&self, i: usize) -> f32 {
        f32::from_bits(self.levels[i].load(Relaxed))
    }
    /// Frames written so far. Standing still means nothing is playing.
    pub fn count(&self) -> u64 {
        self.head.load(Acquire)
    }
    /// Copy the latest frames, oldest first. False if there are not that many
    /// yet, or if the engine overtook the copy.
    pub fn read(&self, out: &mut [[f32; 4]]) -> bool {
        let len = self.data.len();
        let n = out.len().min(len / 2) as u64;
        let head = self.head.load(Acquire);
        if head < n {
            return false;
        }
        for (i, frame) in out.iter_mut().take(n as usize).enumerate() {
            let cell = &self.data[(head - n + i as u64) as usize % len];
            for (x, slot) in frame.iter_mut().zip(cell) {
                *x = f32::from_bits(slot.load(Relaxed));
            }
        }
        std::sync::atomic::fence(Acquire);
        self.head.load(Relaxed) - head < (len / 2 - 64) as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        sync::{atomic::AtomicBool, Arc},
        time::Instant,
    };

    #[test]
    fn readers_see_the_latest_frames_in_order() {
        let tap = Tap::default();
        let mut out = vec![[0.; 4]; 1000];
        assert!(!tap.read(&mut out));
        for block in 0..200 {
            let x: Vec<f32> = (0..512).map(|i| (block * 256 + i / 2) as f32).collect();
            let y: Vec<f32> = x.iter().map(|v| -v).collect();
            tap.write(&x, &y);
        }
        assert!(tap.read(&mut out));
        for (i, f) in out.iter().enumerate() {
            let v = (200 * 256 - 1000 + i) as f32;
            assert_eq!(*f, [v, v, -v, -v]);
        }
        tap.level(3, -6.);
        assert_eq!((tap.read_level(3), tap.count()), (-6., 51_200));
    }

    #[test]
    fn a_running_writer_never_tears_what_is_read() {
        let tap = Arc::new(Tap::default());
        // The writer goes on until enough was read, however the two threads
        // happen to share the processor.
        let done = Arc::new(AtomicBool::new(false));
        let (writer, enough) = (tap.clone(), done.clone());
        let thread = std::thread::spawn(move || {
            for n in (0..4096u32).cycle() {
                if enough.load(Relaxed) {
                    break;
                }
                let x: Vec<f32> = (0..32)
                    .map(|i| ((n * 16 + i / 2) % 65_536) as f32)
                    .collect();
                writer.write(&x, &x);
            }
        });
        let mut out = vec![[0.; 4]; 2048];
        let mut seen = 0;
        let began = Instant::now();
        while seen < 50 && began.elapsed().as_secs() < 30 {
            if tap.read(&mut out) {
                seen += 1;
                for w in out.windows(2) {
                    assert_eq!((w[0][0] + 1.) % 65_536., w[1][0]);
                    assert_eq!(w[1][0], w[1][3]);
                }
            }
        }
        done.store(true, Relaxed);
        thread.join().unwrap();
        assert_eq!(seen, 50);
    }
}
