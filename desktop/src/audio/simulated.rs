// SPDX-License-Identifier: GPL-3.0-or-later
//! Playback without a device, for tests. The test calls the callback and says
//! when it happens, so results do not depend on the load of the machine.
use super::*;
use std::time::Instant;

/// The output callback, with a clock of its own.
pub struct Output(Way);
enum Way {
    Plain(Box<Speaker>),
    /// Four outputs, of which the last two are for the cue.
    Wide(Box<io::rig::Player>, Vec<f32>),
}
const WIDE: usize = 4;

impl Playback {
    /// The same on a device whose cue has outputs of its own, so that the first
    /// two have the mix alone. `Output::play` and `frames` return those.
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
            },
            ..roll
        };
        Self::simulated_roll(s, start, cycle, s.rate.hz(), None, roll)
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
        let wide = roll.phones.apart;
        let (mut p, mut speaker) = Self::prime(s, start, cycle, rate, 512, opening, roll)?;
        let mut feeds = p.desk.feeds.clone();
        speaker.cue = if wide { io::rig::Player::joins(&feeds) } else { 0 };
        p.hand = Some(speaker.relayed(rate, 512));
        if !wide {
            return Ok((p, Output(Way::Plain(Box::new(speaker)))));
        }
        let section = io::Section {
            cue: Some(io::Jack::Pair(2)),
            ..Default::default()
        };
        let (player, _) = io::rig::Player::new(speaker, &mut feeds, &section, WIDE, vec![], false)?;
        Ok((p, Output(Way::Wide(Box::new(player), vec![0.; 1 << 16]))))
    }
}
/// The input callback of a line.
pub struct Mouth(takes::Ear);
impl takes::Line {
    pub fn simulated(rate: u32, channels: usize) -> (Self, Mouth) {
        Self::simulated_at(rate, channels, Rate::FILE)
    }
    /// The same for a timeline at the rate `own`.
    pub fn simulated_at(rate: u32, channels: usize, own: Rate) -> (Self, Mouth) {
        let (line, ear) = Self::new(rate, channels, own);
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
    fn speaker(&self) -> &Speaker {
        match &self.0 {
            Way::Plain(s) => s,
            Way::Wide(p, _) => p.speaker(),
        }
    }
    /// The live part, also one that the next callback begins with.
    pub(super) fn front(&self) -> Option<&live::front::Front> {
        let s = self.speaker();
        let next = || s.fronts.as_ref()?.peek().ok();
        s.front.as_ref().or_else(next).map(|f| &**f)
    }
    /// Strands in the queue.
    fn width(&self) -> usize {
        match &self.0 {
            Way::Plain(s) => s.steer.width(),
            Way::Wide(p, _) => p.speaker().steer.width(),
        }
    }
    /// What the device tells about its delay, in its own frames.
    pub fn delay(&self, late: u32) {
        self.speaker().stats.late.store(late, Relaxed);
    }
    /// Wait for so many frames.
    pub fn waits(&self, frames: usize) {
        self.queue(frames);
        if let Some(guest) = &self.speaker().guest {
            guest.waits(frames);
        }
    }
    fn queue(&self, frames: usize) {
        let deadline = Instant::now() + Duration::from_secs(20);
        let (rx, width) = (&self.speaker().rx, self.width());
        loop {
            let ready = match self.front() {
                Some(front) => front.ready(frames),
                None => rx.slots() >= frames * width || rx.is_abandoned(),
            };
            if ready {
                break;
            }
            assert!(Instant::now() < deadline, "the queue never filled");
            thread::sleep(Duration::from_micros(50));
        }
    }
    /// One callback for the first two outputs, into memory that is there
    /// already.
    pub fn fill(&mut self, data: &mut [f32]) {
        self.fill_at(data, Instant::now());
    }
    /// The same at some moment.
    pub fn fill_at(&mut self, data: &mut [f32], at: Instant) {
        match &mut self.0 {
            Way::Plain(s) => s.fill_at(data, at),
            Way::Wide(p, room) => {
                let all = &mut room[..data.len() / 2 * WIDE];
                p.turn(all, WIDE, at);
                let frames = all.chunks_exact(WIDE);
                let pairs = data.chunks_exact_mut(2);
                pairs
                    .zip(frames)
                    .for_each(|(y, x)| y.copy_from_slice(&x[..2]));
            }
        }
    }
    /// One callback with both channels, whatever is there.
    pub fn frames(&mut self, frames: usize) -> Vec<Frame> {
        let mut data = vec![0f32; frames * 2];
        self.fill(&mut data);
        data.as_chunks::<2>().0.to_vec()
    }
    /// One callback of a device with so many outputs, once it can be filled.
    pub fn wide(&mut self, frames: usize, outputs: usize) -> Vec<f32> {
        self.waits(frames);
        let mut data = vec![0f32; frames * outputs];
        match &mut self.0 {
            Way::Wide(p, _) => {
                assert_eq!(outputs, WIDE);
                p.turn(&mut data, WIDE, Instant::now());
            }
            Way::Plain(_) => {
                assert_eq!(outputs, 2);
                self.fill(&mut data);
            }
        }
        self.settle();
        data
    }
    /// These tracks, by their numbers, are played by now. True as well while
    /// that is for another playback to do, which has to be heard first.
    pub fn plays(&self, tracks: &[u16]) -> bool {
        let next = self.speaker().relay.as_ref().and_then(|r| r.waiting());
        next.is_some() || self.front().is_none_or(|f| f.plays(tracks))
    }
    /// The same, or the next block of the device goes on with it.
    pub fn told(&self, tracks: &[u16]) -> bool {
        let next = self.speaker().relay.as_ref().and_then(|r| r.waiting());
        next.is_some() || self.front().is_none_or(|f| f.told(tracks))
    }
    /// Wait until the renderer has nothing left to do.
    pub fn settle(&self) {
        let deadline = Instant::now() + Duration::from_secs(20);
        let (speaker, width) = (self.speaker(), self.width());
        let next = speaker.relay.as_ref().and_then(|r| r.waiting());
        for rx in [Some(&speaker.rx), next].into_iter().flatten() {
            loop {
                let done = match self.front() {
                    Some(front) => front.settled(),
                    None => {
                        let free = rx.buffer().capacity() - rx.slots();
                        rx.is_abandoned() || free < BLOCK * width
                    }
                };
                if done {
                    break;
                }
                assert!(Instant::now() < deadline, "the renderer never caught up");
                thread::sleep(Duration::from_micros(50));
            }
        }
    }
    /// The device itself, for the playback that follows on it. This one stays
    /// behind with nothing to call.
    pub fn take(&mut self) -> Self {
        let none = Speaker::new(RingBuffer::new(1).1, Default::default(), 1);
        Self(std::mem::replace(&mut self.0, Way::Plain(Box::new(none))))
    }
    /// One callback for `frames` device frames at some moment. Waits for the
    /// renderer, which runs as fast as it can. Returns the left channel.
    pub fn play(&mut self, frames: usize, at: Instant) -> Vec<f32> {
        self.queue(frames);
        let mut data = vec![0f32; frames * 2];
        self.fill_at(&mut data, at);
        self.settle();
        data.chunks_exact(2).map(|f| f[0]).collect()
    }
}
