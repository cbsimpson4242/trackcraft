// SPDX-License-Identifier: GPL-3.0-or-later
//! What notes begin with, made ahead of them.
//!
//! In Stretch a machine works out most of a part before the first frame that is
//! not the source itself, and a chord would want all of that at once. So the
//! first frames are made for every key before it is struck. That takes its time
//! and its room where there are many keys and slices, which nobody should wait
//! for: the threads that write stretched clips do it when they have nothing to
//! write, for what is played alone, and the keys next to the recording first. A
//! note that comes before its beginning makes it by itself, and the same bits.
use super::*;
use std::sync::{
    atomic::{AtomicBool, AtomicUsize},
    OnceLock,
};

/// Most pitches and speeds of one recording whose beginnings are kept.
const HEADS: usize = 512;
/// How many are made in a row.
const TURN: usize = 4;
/// Bytes of all beginnings together.
const MOST: usize = 128 << 20;
static HELD: AtomicUsize = AtomicUsize::new(0);

#[derive(Default)]
pub(super) struct Heads {
    /// By speed, and then by pitch.
    all: Vec<OnceLock<Vec<f32>>>,
    /// Those that are made, the nearest pitches first.
    order: Vec<u32>,
    next: AtomicUsize,
    made: AtomicUsize,
    bytes: AtomicUsize,
    /// Somebody is at it or will be.
    queued: AtomicBool,
}
impl Drop for Heads {
    fn drop(&mut self) {
        HELD.fetch_sub(self.bytes(), Relaxed);
    }
}
impl Heads {
    pub fn new(spec: &Spec) -> Self {
        if spec.style.mode != Mode::Stretch {
            return Self::default();
        }
        let (keys, count) = (spec.cents.len(), spec.cents.len() * spec.ratios.len());
        let mut order: Vec<u32> = (0..count as u32).collect();
        order.sort_by_key(|i| (spec.cents[*i as usize % keys].abs(), *i));
        order.truncate(HEADS);
        let mut own = Self::default();
        own.all.resize_with(count, OnceLock::new);
        own.order = order;
        own
    }
    pub fn get(&self, i: usize) -> Option<&[f32]> {
        self.all.get(i)?.get().map(|h| &h[..])
    }
    pub fn bytes(&self) -> usize {
        self.bytes.load(Relaxed)
    }
    fn whole(&self) -> bool {
        self.made.load(Relaxed) >= self.order.len()
    }
}
impl Kit {
    /// Whether it is to be made ready, which is then up to the one who asked.
    pub(in super::super) fn wants_heads(&self) -> bool {
        !self.heads.whole() && !self.heads.queued.swap(true, Relaxed)
    }
    /// Nothing more will be made for now.
    pub(in super::super) fn has_heads(&self) -> bool {
        self.heads.whole() || !self.heads.queued.load(Relaxed)
    }
    /// Take the next ones to be made, and say whether there are others. Only who
    /// holds the list of the threads may call this.
    pub(in super::super) fn claim(self: &Arc<Self>) -> Option<(std::ops::Range<usize>, bool)> {
        let h = &self.heads;
        let from = h.next.load(Relaxed);
        let to = (from + TURN).min(h.order.len());
        // The list of all kits keeps it at most, and the one who asks.
        let idle = Arc::strong_count(self) <= 2;
        let size = AHEAD * 2 * size_of::<f32>();
        if from >= to || idle || HELD.load(Relaxed) + TURN * size > MOST {
            h.queued.store(false, Relaxed);
            return None;
        }
        h.next.store(to, Relaxed);
        Some((from..to, to < h.order.len()))
    }
    pub(in super::super) fn make_heads(&self, which: std::ops::Range<usize>) {
        let (mut machine, mut raw) = (Machine::new(&self.room), Out::new(CHUNK));
        for i in &self.heads.order[which] {
            let i = *i as usize;
            // Whoever plays the note finds out what is wrong.
            if let Ok(head) = self.head(i, &mut machine, &mut raw) {
                let size = head.len() * size_of::<f32>();
                if self.heads.all[i].set(head).is_ok() {
                    self.heads.bytes.fetch_add(size, Relaxed);
                    HELD.fetch_add(size, Relaxed);
                }
            }
            self.heads.made.fetch_add(1, Relaxed);
        }
    }
    fn head(&self, i: usize, machine: &mut Machine, raw: &mut Out) -> Result<Vec<f32>> {
        let leg = self.tunes[i][WAY].as_ref().context("Missing leg")?;
        let most = (leg.len() as usize - 1).min(AHEAD) * 2;
        let (mut out, mut part) = (Vec::with_capacity(most), 0);
        let mut feed = Feed::over(&*self.ground, false, self.region);
        while out.len() < most {
            raw.clear();
            machine.begin(&leg.score, part, 0)?;
            let long = (leg.at[part + 1] - leg.at[part]) as usize * 2;
            let end = (out.len() + long).min(most);
            while out.len() < end {
                machine.step(&leg.score, &mut feed, raw)?;
                let n = raw.all().len().min(end - out.len());
                out.extend_from_slice(&raw.all()[..n]);
                raw.take(n / 2);
            }
            part += 1;
        }
        Ok(out)
    }
}
