// SPDX-License-Identifier: GPL-3.0-or-later
//! What the rest hands to the live part, a block at a time. Parcels go round:
//! whoever has read one gives it back to be filled again.
use crate::audio::{
    io::bay::Crane,
    routing::seam::{Seam, WIDE},
    BLOCK,
};
use std::{collections::VecDeque, sync::Arc};
use trackcraft_native::glide::rounded;

/// One block of every strand.
pub(in crate::audio) struct Parcel {
    /// Performance frame of its first one, and how many there are.
    pub at: u64,
    pub frames: usize,
    /// Where the song would end for the rest, as it was by then.
    pub end: u64,
    /// What its strands are. They change with the project.
    pub seam: Arc<Seam>,
    /// The strands one after another, each with room for a whole block.
    pub pcm: Box<[f32]>,
}
impl Parcel {
    pub fn new(strands: usize) -> Self {
        Self {
            at: 0,
            frames: 0,
            end: 0,
            seam: Default::default(),
            pcm: vec![0.; strands * WIDE].into(),
        }
    }
    /// Take along what was sent to hardware with the last step of so many
    /// frames.
    pub fn load(&mut self, crane: &Crane, frames: usize) {
        for (k, feed) in self.seam.gear() {
            let mut own = [[0.; 2]; BLOCK];
            crane.feed(feed, frames, &mut own);
            self.pcm[k * WIDE..][..WIDE].copy_from_slice(own.as_flattened());
        }
    }
}

/// The parcels around the place where the live part is.
#[derive(Default)]
pub(in crate::audio) struct Window {
    pub all: VecDeque<Parcel>,
    /// From this frame of the performance on the rest fades away.
    pub rests: Option<u64>,
    /// From this one on it comes in.
    pub rises: Option<u64>,
}
impl Window {
    /// Go on with what another one holds, in the room of whichever has more.
    pub fn take(&mut self, old: &mut Self) {
        if self.all.capacity() < old.all.capacity() {
            std::mem::swap(&mut self.all, &mut old.all);
        }
        self.all.extend(old.all.drain(..));
    }
    /// How loud the rest is at a frame of the performance.
    #[inline]
    pub fn level(&self, at: u64) -> f32 {
        let way = |from: u64| rounded(at.saturating_sub(from).min(BLOCK as u64) as f32 / BLOCK as f32);
        self.rises.map_or(1., way) * self.fades(at)
    }
    /// The same but for its beginning.
    #[inline]
    pub fn fades(&self, at: u64) -> f32 {
        let gone = |from: u64| rounded(at.saturating_sub(from).min(BLOCK as u64) as f32 / BLOCK as f32);
        1. - self.rests.map_or(0., gone)
    }
    /// Nothing of the rest is heard any more.
    pub fn silent(&self, at: u64) -> bool {
        self.rests.is_some_and(|r| at >= r + BLOCK as u64)
    }
    /// With room for this many without asking for more.
    pub fn new(room: usize) -> Self {
        Self {
            all: VecDeque::with_capacity(room),
            rests: None,
            rises: None,
        }
    }
    pub fn push(&mut self, p: Parcel) {
        self.all.push_back(p);
    }
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.all.len()
    }
    pub fn full(&self) -> bool {
        self.all.len() == self.all.capacity()
    }
    /// The frame behind the last one that is there.
    pub fn end(&self) -> Option<u64> {
        self.all.back().map(|p| p.at + p.frames as u64)
    }
    /// Where the song ends for the rest, as of this frame.
    pub fn song(&self, at: u64) -> u64 {
        let known = self.all.iter().rev().find(|p| p.at <= at);
        known.or(self.all.front()).map_or(0, |p| p.end)
    }
    /// A parcel that ends at this frame or before, which nobody needs then.
    pub fn done(&mut self, at: i64) -> Option<Parcel> {
        let first = self.all.front()?;
        let over = (first.at + first.frames as u64) as i64 <= at;
        over.then(|| self.all.pop_front()).flatten()
    }
    /// What the first and the last parcel were made for.
    pub fn ends(&self) -> Option<[&Arc<Seam>; 2]> {
        Some([&self.all.front()?.seam, &self.all.back()?.seam])
    }
    /// The frames of a strand from `at` on. What is not there is silent. `place`
    /// finds the strand among those of a parcel, and how many frames later than
    /// at `at` it is there. What two parcels have is taken from the first one.
    pub fn read(
        &self,
        place: impl Fn(&Arc<Seam>) -> (Option<usize>, i64),
        at: i64,
        to: &mut [f32],
    ) {
        let end = at + to.len() as i64 / 2;
        let mut done = at;
        for p in &self.all {
            let (strand, later) = place(&p.seam);
            let from = p.at as i64 - later;
            let last = from + p.frames as i64;
            if last <= done {
                continue;
            }
            if from >= end {
                break;
            }
            let start = from.max(done);
            to[(done - at) as usize * 2..(start - at) as usize * 2].fill(0.);
            let stop = last.min(end);
            let n = (stop - start) as usize * 2;
            let to = &mut to[(start - at) as usize * 2..][..n];
            match strand {
                Some(strand) => {
                    let own = &p.pcm[strand * WIDE..][(start - from) as usize * 2..];
                    to.copy_from_slice(&own[..n]);
                }
                None => to.fill(0.),
            }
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
                w.read(|_| (Some(strand), 0), from, to);
                for (i, x) in to.iter().enumerate() {
                    let at = from * 2 + i as i64;
                    let there = (200..1304).contains(&at);
                    let sign = if strand == 0 { 1. } else { -1. };
                    assert_eq!(*x, if there { at as f32 * sign } else { 0. }, "{from} {i}");
                }
            }
        }
        // What the last one has is later in there. What both have comes from the
        // one before, and nothing is left out.
        let (late, buf) = (w.all[2].seam.clone(), &mut buf[..500 * 2]);
        let place = |s: &Arc<Seam>| (Some(0), if Arc::ptr_eq(s, &late) { 50 } else { 0 });
        w.read(place, 100, buf);
        for (i, x) in buf.iter().enumerate() {
            let more = if i < 296 * 2 { 0 } else { 100 };
            assert_eq!(*x, (200 + i + more) as f32, "{i}");
        }
        assert!(w.done(355).is_none());
        assert_eq!(w.done(356).map(|p| p.at), Some(100));
        assert!(w.done(356).is_none());
    }
}
