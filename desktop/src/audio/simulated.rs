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
    /// The same on a device whose cue has outputs of its own, so that the first
    /// two have the mix alone.
    pub fn simulated_mix(s: &Session, start: u64, cycle: bool) -> Result<(Self, Output)> {
        Self::simulated_apart(s, start, cycle, Default::default())
    }
    pub fn simulated_apart(
        s: &Session,
        start: u64,
        cycle: bool,
        roll: takes::Roll,
    ) -> Result<(Self, Output)> {
        let roll = takes::Roll {
            phones: phones::Setup {
                apart: true,
                preview: false,
            },
            ..roll
        };
        let (p, mut out) = Self::simulated_roll(s, start, cycle, RATE, None, roll)?;
        out.0.channels = 2;
        Ok((p, out))
    }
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
        Self::simulated_roll(s, start, cycle, rate, opening, Default::default())
    }
    pub fn simulated_roll(
        s: &Session,
        start: u64,
        cycle: bool,
        rate: u32,
        opening: performance::Opening,
        roll: takes::Roll,
    ) -> Result<(Self, Output)> {
        let (mut p, mut speaker) = Self::prime(s, start, cycle, rate, 512, opening, roll)?;
        p.hand = Some(speaker.relayed(rate, 512));
        Ok((p, Output(speaker)))
    }
}
/// The input callback of a line.
pub struct Mouth(takes::Ear);
impl takes::Line {
    pub fn simulated(rate: u32, channels: usize) -> (Self, Mouth) {
        let (line, ear) = Self::new(rate, channels);
        (line, Mouth(ear))
    }
}
impl Mouth {
    /// One callback with interleaved samples at some moment. `late` is how many
    /// frames before the end of the block its last one was heard.
    pub fn hear(&mut self, data: &[f32], channels: usize, late: u64, at: Instant) {
        self.0
            .hear(data, Some(late + (data.len() / channels) as u64));
        let total = self.0.stats.frames.load(Relaxed);
        self.0.stats.pulse.set(total, at);
    }
}
impl Output {
    /// What the device tells about its delay, in its own frames.
    pub fn delay(&self, late: u32) {
        self.0.stats.late.store(late, Relaxed);
    }
    pub(super) fn of(speaker: Speaker) -> Self {
        Self(speaker)
    }
    /// Wait for so many frames.
    pub fn waits(&self, frames: usize) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while self.0.rx.slots() < frames && !self.0.rx.is_abandoned() {
            assert!(Instant::now() < deadline, "the queue never filled");
            thread::yield_now();
        }
    }
    /// One callback into memory that is there already.
    pub fn fill(&mut self, data: &mut [f32]) {
        self.0.fill(data);
    }
    /// Frames from here to the speakers, as a device would tell.
    pub fn late(&self, frames: u32) {
        self.0.stats.late.store(frames, Relaxed);
    }
    /// The same at some moment.
    pub fn fill_at(&mut self, data: &mut [f32], at: Instant) {
        self.0.fill_at(data, at);
    }
    /// One callback with both channels, whatever is there.
    pub fn frames(&mut self, frames: usize) -> Vec<Frame> {
        let mut data = vec![0f32; frames * 2];
        self.0.fill(&mut data);
        data.as_chunks::<2>().0.to_vec()
    }
    /// One callback of a device with so many outputs, once it can be filled.
    pub fn wide(&mut self, frames: usize, outputs: usize) -> Vec<f32> {
        self.waits(frames);
        self.0.channels = outputs;
        let mut data = vec![0f32; frames * outputs];
        self.0.fill(&mut data);
        self.settle();
        data
    }
    /// Wait until the renderer has nothing left to do.
    pub fn settle(&self) {
        let deadline = Instant::now() + Duration::from_secs(20);
        let next = self.0.relay.as_ref().and_then(|r| r.waiting());
        for rx in [Some(&self.0.rx), next].into_iter().flatten() {
            while !rx.is_abandoned() && rx.buffer().capacity() - rx.slots() >= BLOCK {
                assert!(Instant::now() < deadline, "the renderer never caught up");
                thread::yield_now();
            }
        }
    }
    /// The device itself, for the playback that follows on it. This one stays
    /// behind with nothing to call.
    pub fn take(&mut self) -> Self {
        let none = Speaker::new(RingBuffer::new(1).1, Default::default());
        Self(std::mem::replace(&mut self.0, none))
    }
    /// One callback for `frames` device frames at some moment. Waits for the
    /// renderer, which runs as fast as it can. Returns the left channel.
    pub fn play(&mut self, frames: usize, at: Instant) -> Vec<f32> {
        let deadline = Instant::now() + Duration::from_secs(20);
        while self.0.rx.slots() < frames && !self.0.rx.is_abandoned() {
            assert!(Instant::now() < deadline, "the queue never filled");
            thread::yield_now();
        }
        let mut data = vec![0f32; frames * 2];
        self.0.fill_at(&mut data, at);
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
