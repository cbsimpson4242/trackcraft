// SPDX-License-Identifier: GPL-3.0-or-later
//! What followers hear. A device or a track writes the peaks of its sound,
//! and the follower reads them a fixed time later. How the song is divided
//! into blocks therefore makes no difference, and nobody waits for anybody.
use super::sift::Sift;
use crate::audio::{
    before::{Heard, Inlet},
    io::Jack,
    BLOCK,
};
use crate::session::rate::Rate;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};

/// Peaks of the latest frames, from whoever plays them, and the sound itself
/// where somebody asks for it.
pub struct Ear {
    peaks: Box<[AtomicU32]>,
    /// Both sides together, or nothing.
    waves: Box<[AtomicU32]>,
    /// The left and the right one in one number, or nothing.
    sides: Box<[AtomicU64]>,
    head: AtomicUsize,
}
impl Ear {
    pub fn new(waves: bool) -> Self {
        Self::made(waves, false)
    }
    /// With both sides apart as well, for whoever filters them.
    pub fn made(waves: bool, sides: bool) -> Self {
        let both = if sides { BLOCK * 8 } else { 0 };
        let cells = |n: usize| (0..n).map(|_| AtomicU32::new(0)).collect();
        Self {
            peaks: cells(BLOCK * 8),
            waves: cells(if waves { BLOCK * 8 } else { 0 }),
            sides: (0..both).map(|_| AtomicU64::new(0)).collect(),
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
            if let Some(cell) = self.waves.get(head & mask) {
                let both = (f[0] + f[1]) / 2.;
                let both = if both.is_finite() { both } else { 0. };
                cell.store(both.to_bits(), Relaxed);
            }
            if let Some(cell) = self.sides.get(head & mask) {
                let [l, r] = [f[0], f[1]].map(|x| if x.is_finite() { x } else { 0. });
                let two = (l.to_bits() as u64) << 32 | r.to_bits() as u64;
                cell.store(two, Relaxed);
            }
            head = head.wrapping_add(1);
        }
        self.head.store(head, Relaxed);
    }
    fn at(&self, place: usize) -> f32 {
        let mask = self.peaks.len() - 1;
        f32::from_bits(self.peaks[place & mask].load(Relaxed))
    }
    fn wave(&self, place: usize) -> f32 {
        let mask = self.peaks.len() - 1;
        let cell = self.waves.get(place & mask);
        cell.map_or(0., |x| f32::from_bits(x.load(Relaxed)))
    }
    fn pair(&self, place: usize) -> [f32; 2] {
        let mask = self.peaks.len() - 1;
        let two = self.sides.get(place & mask).map_or(0, |x| x.load(Relaxed));
        [(two >> 32) as u32, two as u32].map(f32::from_bits)
    }
    /// One number for the next frame.
    pub(crate) fn push(&self, x: f32) {
        let head = self.head.load(Relaxed);
        self.peaks[head & (self.peaks.len() - 1)].store(x.to_bits(), Relaxed);
        self.head.store(head.wrapping_add(1), Relaxed);
    }
    /// The last frames, oldest first.
    pub(super) fn latest(&self, frames: usize) -> impl Iterator<Item = f32> + '_ {
        let head = self.head.load(Relaxed);
        (0..frames).map(move |i| self.at(head.wrapping_sub(frames - i)))
    }
}
/// One follower's place in what it hears.
pub(super) struct Listener {
    pub ear: std::sync::Arc<Ear>,
    /// Where it comes from, if it is another one's sound.
    pub heard: Option<Heard>,
    /// The track whose notes it follows.
    pub key: Option<usize>,
    /// Next frame to read.
    at: usize,
    /// Peaks of the frames at hand, or the sound itself.
    pub now: Box<[f32; BLOCK]>,
    waves: bool,
    /// Both sides of the frames at hand, and what is taken out of them.
    pairs: Box<[[f32; 2]]>,
    sift: Sift,
    /// What it heard last goes on where nothing is known, as a held key does.
    keeps: Option<f32>,
    /// It hears an input of the audio device instead.
    gauge: Option<super::volts::Gauge>,
    /// Or the sound of one.
    pub inlet: Option<(Jack, Inlet)>,
}
impl Listener {
    pub fn new(ear: std::sync::Arc<Ear>, heard: Option<Heard>, waves: bool) -> Self {
        Self {
            inlet: None,
            key: None,
            heard,
            waves,
            keeps: None,
            pairs: vec![[0.; 2]; if ear.sides.is_empty() { 0 } else { BLOCK }].into(),
            sift: Sift::default(),
            gauge: None,
            ear,
            at: 0usize.wrapping_sub(BLOCK),
            now: Box::new([0.; BLOCK]),
        }
    }
    /// Another track has played a block, which is what is heard next.
    pub fn hear(&mut self, stem: &[f32]) {
        self.at = self.ear.head.load(Relaxed);
        self.ear.write(stem);
    }
    /// For the notes of another track.
    pub fn of_notes(key: Option<usize>) -> Self {
        Self {
            key,
            keeps: Some(0.),
            ..Self::new(std::sync::Arc::new(Ear::new(false)), None, false)
        }
    }
    /// For what gear sends to the modulator `id`.
    pub fn of_gear(id: u16) -> Self {
        Self {
            gauge: Some(super::volts::Gauge::new(id)),
            ..Self::new(std::sync::Arc::new(Ear::new(false)), None, false)
        }
    }
    pub fn gauge(&mut self) -> Option<&mut super::volts::Gauge> {
        self.gauge.as_mut()
    }
    pub fn hears_notes(&self) -> bool {
        self.keeps.is_some()
    }
    /// The same for its notes.
    pub fn learn(&mut self, words: impl Iterator<Item = f32>) {
        self.at = self.ear.head.load(Relaxed);
        words.for_each(|x| self.ear.push(x));
    }
    /// Peaks for the next frames. Of a sound close by they are a block old.
    pub fn listen(&mut self, frames: usize) {
        if let Some(gauge) = &mut self.gauge {
            return gauge.read(&mut self.now[..frames]);
        }
        if let Some((_, inlet)) = &mut self.inlet {
            self.at = self.ear.head.load(Relaxed);
            let ear = &self.ear;
            inlet.read(frames, |_, x| ear.write(&x));
        }
        let head = self.ear.head.load(Relaxed);
        for (i, x) in self.now[..frames].iter_mut().enumerate() {
            // Of another track there is no more than the last block.
            let known = head.wrapping_sub(self.at) as isize > 0;
            *x = match known {
                true if self.waves => self.ear.wave(self.at),
                true => self.ear.at(self.at),
                false => self.keeps.unwrap_or(0.),
            };
            if let Some(pair) = self.pairs.get_mut(i) {
                *pair = if known {
                    self.ear.pair(self.at)
                } else {
                    [0.; 2]
                };
            }
            if let Some(last) = &mut self.keeps {
                *last = *x;
            }
            self.at = self.at.wrapping_add(usize::from(known));
        }
    }
    /// Frames at hand with only what lies between two cutoffs.
    pub fn between(&mut self, cuts: [f32; 2], rate: Rate, from: usize, to: usize) {
        if !Sift::idle(cuts) && !self.pairs.is_empty() {
            let (sound, out) = (&self.pairs[from..to], &mut self.now[from..to]);
            self.sift.run((cuts, rate), sound, out);
        }
    }
    /// Nothing was heard before this.
    pub fn forget(&mut self) {
        self.sift = Sift::default();
    }
    /// Where the listener before this one was.
    pub fn follow(&mut self, old: &Self) {
        self.sift = old.sift;
        self.keeps = self.keeps.and(old.keeps);
        for i in 1..=BLOCK * 2 {
            let peak = old.ear.at(old.ear.head.load(Relaxed).wrapping_sub(i));
            let head = self.ear.head.load(Relaxed);
            let mask = self.ear.peaks.len() - 1;
            self.ear.peaks[head.wrapping_sub(i) & mask].store(peak.to_bits(), Relaxed);
            let wave = old.ear.wave(old.ear.head.load(Relaxed).wrapping_sub(i));
            if let Some(cell) = self.ear.waves.get(head.wrapping_sub(i) & mask) {
                cell.store(wave.to_bits(), Relaxed);
            }
            let place = old.ear.head.load(Relaxed).wrapping_sub(i);
            let cell = self.ear.sides.get(head.wrapping_sub(i) & mask);
            if let Some((cell, two)) = cell.zip(old.ear.sides.get(place & mask)) {
                cell.store(two.load(Relaxed), Relaxed);
            }
        }
    }
}
