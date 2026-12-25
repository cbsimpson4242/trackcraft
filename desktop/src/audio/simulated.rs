// SPDX-License-Identifier: GPL-3.0-or-later
//! Playback and recording without devices, for tests. The test calls both
//! callbacks and says when they happen, so results do not depend on the load
//! of the machine.
use super::*;
use std::time::Instant;

/// The output callback, with a clock of its own.
pub struct Output(Speaker);
/// The input callback.
pub struct Input(Capture);

impl Playback {
    pub fn simulated(s: &Session, start: u64, cycle: bool, rate: u32) -> Result<(Self, Output)> {
        Self::simulated_with(s, start, cycle, rate, None)
    }
    pub fn simulated_with(
        s: &Session,
        start: u64,
        cycle: bool,
        rate: u32,
        opening: performance::Opening,
    ) -> Result<(Self, Output)> {
        let (p, speaker) = Self::prime(s, start, cycle, rate, 512, opening)?;
        Ok((p, Output(speaker)))
    }
}
impl Output {
    /// Wait until the renderer has nothing left to do.
    pub fn settle(&self) {
        let deadline = Instant::now() + Duration::from_secs(20);
        let rx = &self.0.rx;
        while !rx.is_abandoned() && rx.buffer().capacity() - rx.slots() >= BLOCK {
            assert!(Instant::now() < deadline, "the renderer never caught up");
            thread::yield_now();
        }
    }
    /// One callback for `frames` device frames at some moment. Waits for the
    /// renderer, which runs as fast as it can. Returns the left channel.
    pub fn play(&mut self, frames: usize, at: Instant) -> Vec<f32> {
        let deadline = Instant::now() + Duration::from_secs(20);
        while self.0.rx.slots() < frames && !self.0.rx.is_abandoned() {
            assert!(Instant::now() < deadline, "the queue never filled");
            thread::yield_now();
        }
        let total = self.0.stats.frames.load(Relaxed);
        let mut data = vec![0f32; frames * 2];
        self.0.fill(&mut data);
        self.0.stats.pulse.set(total, at);
        self.settle();
        data.chunks_exact(2).map(|f| f[0]).collect()
    }
}
impl Recording {
    /// A stereo take that `Input` feeds.
    pub fn simulated(dir: &Path, rate: u32) -> Result<(Self, Input)> {
        let (capture, receivers) = Self::capture(rate, 0, 2, None);
        let stats = capture.stats.clone();
        let (paths, workers) = Self::write(dir, receivers, rate, &stats)?;
        let take = Self {
            rate,
            monitor: None,
            start: 0,
            path: paths[0].clone(),
            paths,
            stream: None,
            workers,
            stats,
        };
        Ok((take, Input(capture)))
    }
}
impl Input {
    /// One callback with interleaved stereo at some moment.
    pub fn record(&mut self, data: &[f32], at: Instant) {
        self.0.take(data);
        let total = self.0.stats.frames.load(Relaxed);
        self.0.stats.pulse.set(total, at);
    }
    /// Frames received so far, in the file as well.
    pub fn settle(&self) {
        let deadline = Instant::now() + Duration::from_secs(20);
        let waits = |q: &Producer<Frame>| !q.is_abandoned() && q.slots() < q.buffer().capacity();
        while self.0.tx.iter().any(waits) {
            assert!(Instant::now() < deadline, "the take writer never caught up");
            thread::yield_now();
        }
    }
}
