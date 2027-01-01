// SPDX-License-Identifier: GPL-3.0-or-later
//! Levels of the layers and pads inside of an instrument, for their strips in
//! the mixer.
//!
//! There may be very many of them, so only those that a window shows are told.
//! What they play is found on the way as it is: the peak of a layer is worked
//! out anyway, and of the rest nothing is done unless somebody looks.
use super::{exact::Exact, instruments::PADS, levels::WINDOW, Source, BLOCK};
use crate::session::{notefx::nest::DEEP, rig::Way, Rate};
use std::sync::atomic::{
    AtomicU16, AtomicU32, AtomicU8,
    Ordering::{Acquire, Relaxed, Release},
};

/// Layers and pads that are told at once.
pub const INNER: usize = 256;
/// Blocks that a drum machine goes on telling its pads after the last look.
const LOOKS: u16 = 64;
const NONE: u8 = u8::MAX;

/// A layer by its way into the track's instrument, or a pad of the drum
/// machine at the end of that way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Inner {
    pub track: usize,
    pub way: Way,
    pub pad: Option<u8>,
}
#[derive(Default)]
struct Slot {
    /// Another number with every other layer, and zero for nobody.
    serial: AtomicU32,
    track: AtomicU32,
    path: [AtomicU16; DEEP],
    deep: AtomicU8,
    pad: AtomicU8,
    /// Whose readings these are.
    of: AtomicU32,
    peak: AtomicU32,
    square: AtomicU32,
}
impl Slot {
    fn who(&self) -> Option<(u32, Inner)> {
        let serial = self.serial.load(Acquire);
        if serial == 0 {
            return None;
        }
        let mut path = [0; DEEP];
        for (to, from) in path.iter_mut().zip(&self.path) {
            *to = from.load(Acquire);
        }
        let deep = self.deep.load(Acquire) as usize;
        let who = Inner {
            track: self.track.load(Acquire) as usize,
            way: Way::new(path.get(..deep)?),
            pad: Some(self.pad.load(Acquire)).filter(|p| *p != NONE),
        };
        // Unless a window writes another one here just now.
        (self.serial.load(Relaxed) == serial).then_some((serial, who))
    }
}
/// What windows see of them.
pub struct Within {
    slots: Box<[Slot]>,
    last: AtomicU32,
}
impl Default for Within {
    fn default() -> Self {
        Self {
            slots: (0..INNER).map(|_| Slot::default()).collect(),
            last: AtomicU32::new(0),
        }
    }
}
impl Within {
    /// Tell these from now on, and no others. For the main thread.
    pub fn want(&self, all: &[Inner]) {
        let all = &all[..all.len().min(INNER)];
        let mut there = vec![false; all.len()];
        for s in &self.slots {
            let Some((_, who)) = s.who() else { continue };
            match all.iter().position(|a| *a == who) {
                Some(i) if !there[i] => there[i] = true,
                _ => s.serial.store(0, Release),
            }
        }
        let mut free = self.slots.iter().filter(|s| s.serial.load(Relaxed) == 0);
        for (i, a) in all.iter().enumerate().filter(|(i, _)| !there[*i]) {
            // Nobody is told twice.
            if all[..i].contains(a) {
                continue;
            }
            let Some(s) = free.next() else { break };
            s.track.store(a.track as u32, Release);
            for (to, from) in s.path.iter().zip(a.way.path()) {
                to.store(*from, Release);
            }
            s.deep.store(a.way.path().len() as u8, Release);
            s.pad.store(a.pad.unwrap_or(NONE), Release);
            let serial = self.last.load(Relaxed).wrapping_add(1).max(1);
            self.last.store(serial, Relaxed);
            s.serial.store(serial, Release);
        }
    }
    /// The highest level since the last call and the average as linear gain,
    /// or nothing before it was heard.
    pub fn told(&self, who: Inner) -> Option<(f32, f32)> {
        self.slots.iter().find_map(|s| {
            let (serial, own) = s.who()?;
            (own == who && s.of.load(Acquire) == serial).then(|| {
                let peak = f32::from_bits(s.peak.swap(0, Relaxed));
                (peak, f32::from_bits(s.square.load(Relaxed)).sqrt())
            })
        })
    }
    /// The renderer passes on what was played in a block of `n` frames.
    pub(super) fn hear(
        &self,
        sources: &mut [Source],
        n: usize,
        rate: Rate,
        here: impl Fn(usize) -> bool,
    ) {
        let k = 1. - (-(n as f32) / (rate.f32() * WINDOW)).xexp();
        for s in &self.slots {
            let Some((serial, who)) = s.who() else {
                continue;
            };
            if !here(who.track) {
                continue;
            }
            let source = sources.get_mut(who.track);
            let found = source.and_then(|s| s.look(&who, n));
            // Nothing here plays the pads of a drum track that was rendered.
            if found.is_none() && who.pad.is_some() {
                s.of.store(0, Release);
                continue;
            }
            let (peak, square) = found.unwrap_or_default();
            // The first reading is of a time when nobody looked.
            if s.of.load(Relaxed) != serial {
                s.peak.store(0, Relaxed);
                s.square.store(0, Relaxed);
                s.of.store(serial, Release);
                continue;
            }
            s.peak.fetch_max(peak.to_bits(), Relaxed);
            let old = f32::from_bits(s.square.load(Relaxed));
            let next = old + (square - old) * k;
            let next: f32 = if next < 1e-10 { 0. } else { next };
            s.square.store(next.to_bits(), Relaxed);
        }
    }
}

/// What the pads of a drum machine have played since somebody looked.
#[derive(Clone, Copy)]
pub struct Pads {
    /// The sum of squares of the sound of each side, and its peak.
    all: [([f32; 2], f32); PADS],
    left: u16,
}
impl Pads {
    pub(super) fn new() -> Self {
        Self {
            all: [([0.; 2], 0.); PADS],
            left: LOOKS,
        }
    }
    /// A block begins. Whether anybody has looked lately.
    pub fn wanted(&mut self) -> bool {
        self.left = self.left.saturating_sub(1);
        self.left > 0
    }
    /// What a pad has played in a part of a block.
    fn hear(&mut self, pad: usize, sound: &[[f32; 2]]) {
        let Some((sum, peak)) = self.all.get_mut(pad) else {
            return;
        };
        for f in sound {
            for c in 0..2 {
                sum[c] += f[c] * f[c];
                *peak = peak.max(f[c].abs());
            }
        }
    }
    pub(super) fn take(&mut self, pad: usize) -> (f32, [f32; 2]) {
        self.left = LOOKS;
        let own = self.all.get_mut(pad).map(std::mem::take);
        own.map_or_else(Default::default, |(sum, peak)| (peak, sum))
    }
}
/// Pads that are told exactly while they sound at the same time. The strokes on
/// each of any others are taken one by one.
const DESK: usize = 16;
/// The sound of single pads in a part of a block, where strokes on one ring
/// over each other.
pub struct Desk {
    sums: [[[f32; 2]; BLOCK]; DESK],
    /// Whose they are, and how long.
    pads: [(usize, usize); DESK],
    used: usize,
}
impl Desk {
    pub fn new() -> Self {
        Self {
            sums: [[[0.; 2]; BLOCK]; DESK],
            pads: [(0, 0); DESK],
            used: 0,
        }
    }
    pub fn add(&mut self, pads: &mut Pads, pad: usize, sound: &[[f32; 2]]) {
        let known = self.pads[..self.used].iter().position(|p| p.0 == pad);
        let at = match known {
            Some(at) => at,
            None if self.used < DESK => {
                self.pads[self.used] = (pad, sound.len());
                self.used += 1;
                self.used - 1
            }
            None => return pads.hear(pad, sound),
        };
        for (y, x) in self.sums[at].iter_mut().zip(sound) {
            y[0] += x[0];
            y[1] += x[1];
        }
    }
    pub fn tell(self, pads: &mut Pads) {
        for (sum, (pad, len)) in self.sums.iter().zip(&self.pads[..self.used]) {
            pads.hear(*pad, &sum[..*len]);
        }
    }
}
/// The average of a block, of the louder side.
pub(super) fn mean(sum: [f32; 2], n: usize) -> f32 {
    sum[0].max(sum[1]) / n.max(1) as f32
}
