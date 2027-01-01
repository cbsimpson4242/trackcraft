// SPDX-License-Identifier: GPL-3.0-or-later
//! What the rest hands to the live part, a block at a time. Parcels go round:
//! whoever has read one gives it back to be filled again.
use crate::audio::routing::seam::WIDE;
use std::collections::VecDeque;

/// One block of every strand.
pub(in crate::audio) struct Parcel {
    /// Performance frame of its first one, and how many there are.
    pub at: u64,
    pub frames: usize,
    /// The strands one after another, each with room for a whole block.
    pub pcm: Box<[f32]>,
}
impl Parcel {
    pub fn new(strands: usize) -> Box<Self> {
        Box::new(Self {
            at: 0,
            frames: 0,
            pcm: vec![0.; strands * WIDE].into(),
        })
    }
}

/// The parcels around the place where the live part is.
#[derive(Default)]
pub(in crate::audio) struct Window {
    all: VecDeque<Box<Parcel>>,
}
impl Window {
    /// With room for this many without asking for more.
    pub fn new(room: usize) -> Self {
        Self {
            all: VecDeque::with_capacity(room),
        }
    }
    pub fn push(&mut self, p: Box<Parcel>) {
        self.all.push_back(p);
    }
    pub fn full(&self) -> bool {
        self.all.len() == self.all.capacity()
    }
    /// The frame behind the last one that is there.
    pub fn end(&self) -> Option<u64> {
        self.all.back().map(|p| p.at + p.frames as u64)
    }
    /// A parcel that ends at this frame or before, which nobody needs then.
    pub fn done(&mut self, at: i64) -> Option<Box<Parcel>> {
        let first = self.all.front()?;
        let over = (first.at + first.frames as u64) as i64 <= at;
        over.then(|| self.all.pop_front()).flatten()
    }
    /// The frames of a strand from `at` on. What is not there is silent.
    pub fn read(&self, strand: usize, at: i64, to: &mut [f32]) {
        let end = at + to.len() as i64 / 2;
        let mut done = at;
        for p in &self.all {
            let (from, last) = (p.at as i64, p.at as i64 + p.frames as i64);
            if last <= done {
                continue;
            }
            if from >= end {
                break;
            }
            let start = from.max(done);
            to[(done - at) as usize * 2..(start - at) as usize * 2].fill(0.);
            let stop = last.min(end);
            let own = &p.pcm[strand * WIDE..][(start - from) as usize * 2..];
            let n = (stop - start) as usize * 2;
            to[(start - at) as usize * 2..][..n].copy_from_slice(&own[..n]);
            done = stop;
        }
        to[(done - at) as usize * 2..].fill(0.);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_gives_any_stretch_and_silence_where_nothing_is() {
        let mut w = Window::new(4);
        let mut at = 100u64;
        for frames in [256usize, 40, 256] {
            let mut p = Parcel::new(2);
            (p.at, p.frames) = (at, frames);
            for i in 0..frames * 2 {
                p.pcm[i] = (at as usize * 2 + i) as f32;
                p.pcm[WIDE + i] = -p.pcm[i];
            }
            at += frames as u64;
            w.push(p);
        }
        assert_eq!(w.end(), Some(652));
        let mut buf = [9f32; 700 * 2];
        for (from, n) in [(0, 700), (90, 20), (350, 60), (640, 30), (-20, 300)] {
            for strand in 0..2 {
                let to = &mut buf[..n * 2];
                w.read(strand, from, to);
                for (i, x) in to.iter().enumerate() {
                    let at = from * 2 + i as i64;
                    let there = (200..1304).contains(&at);
                    let sign = if strand == 0 { 1. } else { -1. };
                    assert_eq!(*x, if there { at as f32 * sign } else { 0. }, "{from} {i}");
                }
            }
        }
        assert!(w.done(355).is_none());
        assert_eq!(w.done(356).map(|p| p.at), Some(100));
        assert!(w.done(356).is_none());
    }
}
