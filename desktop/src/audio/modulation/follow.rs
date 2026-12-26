// SPDX-License-Identifier: GPL-3.0-or-later
//! What followers hear. A device or a track writes the peaks of its sound,
//! and the follower reads them a fixed time later. How the song is divided
//! into blocks therefore makes no difference, and nobody waits for anybody.
use crate::audio::BLOCK;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};

/// Peaks of the latest frames, from whoever plays them.
pub struct Ear {
    peaks: Box<[AtomicU32]>,
    head: AtomicUsize,
}
impl Ear {
    pub fn new() -> Self {
        Self {
            peaks: (0..BLOCK * 8).map(|_| AtomicU32::new(0)).collect(),
            head: AtomicUsize::new(0),
        }
    }
    /// Take in interleaved stereo.
    pub fn write(&self, pcm: &[f32]) {
        let mut head = self.head.load(Relaxed);
        let mask = self.peaks.len() - 1;
        for f in pcm.chunks_exact(2) {
            let peak = f[0].abs().max(f[1].abs());
            let peak = if peak.is_finite() { peak } else { 0. };
            self.peaks[head & mask].store(peak.to_bits(), Relaxed);
            head = head.wrapping_add(1);
        }
        self.head.store(head, Relaxed);
    }
    fn at(&self, place: usize) -> f32 {
        let mask = self.peaks.len() - 1;
        f32::from_bits(self.peaks[place & mask].load(Relaxed))
    }
}
/// One follower's place in what it hears.
pub(super) struct Listener {
    pub ear: std::sync::Arc<Ear>,
    /// The track that plays it, if it is another one's sound.
    pub key: Option<usize>,
    /// Next frame to read.
    at: usize,
    /// Peaks of the frames at hand.
    pub now: Box<[f32; BLOCK]>,
}
impl Listener {
    pub fn new(ear: std::sync::Arc<Ear>, key: Option<usize>) -> Self {
        Self {
            ear,
            key,
            at: 0usize.wrapping_sub(BLOCK),
            now: Box::new([0.; BLOCK]),
        }
    }
    /// Another track has played a block, which is what is heard next.
    pub fn hear(&mut self, stem: &[f32]) {
        self.at = self.ear.head.load(Relaxed);
        self.ear.write(stem);
    }
    /// Peaks for the next frames. Of a sound close by they are a block old.
    pub fn listen(&mut self, frames: usize) {
        let head = self.ear.head.load(Relaxed);
        for x in &mut self.now[..frames] {
            // Of another track there is no more than the last block.
            let known = head.wrapping_sub(self.at) as isize > 0;
            *x = if known { self.ear.at(self.at) } else { 0. };
            self.at = self.at.wrapping_add(usize::from(known));
        }
    }
    /// Where the listener before this one was.
    pub fn follow(&mut self, old: &Self) {
        for i in 1..=BLOCK * 2 {
            let peak = old.ear.at(old.ear.head.load(Relaxed).wrapping_sub(i));
            let head = self.ear.head.load(Relaxed);
            let mask = self.ear.peaks.len() - 1;
            self.ear.peaks[head.wrapping_sub(i) & mask].store(peak.to_bits(), Relaxed);
        }
    }
}
