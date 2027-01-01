// SPDX-License-Identifier: GPL-3.0-or-later
//! How hard the engine works: the time a block takes against the time it
//! lasts, and which tracks and buses it goes to. The threads that mix only
//! read a clock and add to atomics. The window reads others whenever it likes.
use super::{cells::Row, routing::MAX_BUSES, BLOCK};
use crate::session::Rate;
use std::{
    sync::{
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed},
        Arc,
    },
    time::{Duration, Instant},
};

/// How long one block lasts.
fn block(rate: Rate) -> Duration {
    Duration::from_secs_f64(BLOCK as f64 / rate.f64())
}
/// The highest load stays on show this long.
const HOLD: Duration = Duration::from_secs(3);
/// How fast the plain reading follows, in seconds.
const EASE: f32 = 0.3;

/// Nanoseconds spent on each track, then on each bus, since the last reading.
pub struct Costs(Row<AtomicU64>);
impl Costs {
    pub fn new(tracks: usize, buses: usize) -> Self {
        Self(Row::new(tracks + buses, tracks + MAX_BUSES))
    }
    /// Another graph is about to have this many of both.
    pub fn grow(&self, nodes: usize) {
        self.0.grow(nodes);
    }
    pub fn add(&self, node: usize, began: Instant) {
        self.count(node, began.elapsed());
    }
    pub fn count(&self, node: usize, time: Duration) {
        if let Some(sum) = self.0.get(node) {
            sum.fetch_add(time.as_nanos() as u64, Relaxed);
        }
    }
    fn take(&self, node: usize) -> f32 {
        self.0.get(node).map_or(0., |s| s.swap(0, Relaxed) as f32)
    }
}

/// The readings. One is always the whole time that a block lasts.
pub struct Load {
    lasts: Duration,
    now: AtomicU32,
    peak: AtomicU32,
    late: AtomicU64,
    /// The window has asked to forget the peak and the count.
    forget: AtomicBool,
    threads: AtomicU32,
    tracks: Row<AtomicU32>,
    buses: Row<AtomicU32>,
    /// The same of the part that is played live, in the callback of the device.
    hand: Option<Arc<Load>>,
}
impl Load {
    pub fn new(tracks: usize, buses: usize, rate: Rate) -> Self {
        Self {
            lasts: block(rate),
            now: AtomicU32::new(0),
            peak: AtomicU32::new(0),
            late: AtomicU64::new(0),
            forget: AtomicBool::new(false),
            threads: AtomicU32::new(1),
            tracks: Row::new(tracks, tracks),
            buses: Row::new(buses, MAX_BUSES),
            hand: None,
        }
    }
    /// One that counts what is played live as well.
    pub fn both(tracks: usize, buses: usize, rate: Rate) -> Self {
        let hand = Some(Arc::new(Self::new(tracks, buses, rate)));
        Self {
            hand,
            ..Self::new(tracks, buses, rate)
        }
    }
    pub(super) fn hand(&self) -> Option<Arc<Load>> {
        self.hand.clone()
    }
    pub fn grow(&self, buses: usize) {
        self.buses.grow(buses);
        if let Some(hand) = &self.hand {
            hand.grow(buses);
        }
    }
}
/// What the engine as a whole does.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Reading {
    pub now: f32,
    pub peak: f32,
    /// Blocks that took longer than they last.
    pub late: u64,
    pub threads: usize,
    /// How long one lasts.
    pub lasts: Duration,
}
fn get(cell: &AtomicU32) -> f32 {
    f32::from_bits(cell.load(Relaxed))
}
impl Load {
    /// Of two threads the one that is nearer to its limit counts, since each has
    /// its own time to keep.
    pub fn read(&self) -> Reading {
        let own = self.own();
        let Some(hand) = self.hand.as_ref().map(|h| h.own()) else {
            return own;
        };
        Reading {
            now: own.now.max(hand.now),
            peak: own.peak.max(hand.peak),
            late: own.late + hand.late,
            ..own
        }
    }
    fn own(&self) -> Reading {
        Reading {
            now: get(&self.now),
            peak: get(&self.peak),
            late: self.late.load(Relaxed),
            threads: self.threads.load(Relaxed) as usize,
            lasts: self.lasts,
        }
    }
    /// Processor time of a track, of which there can be more than one block
    /// lasts when several cores mix.
    pub fn track(&self, i: usize) -> f32 {
        let hand = self.hand.as_ref().map_or(0., |h| h.track(i));
        self.tracks.get(i).map_or(0., get) + hand
    }
    pub fn bus(&self, i: usize) -> f32 {
        let hand = self.hand.as_ref().map_or(0., |h| h.bus(i));
        self.buses.get(i).map_or(0., get) + hand
    }
    pub fn reset(&self) {
        self.forget.store(true, Relaxed);
        if let Some(hand) = &self.hand {
            hand.reset();
        }
    }
}

/// The audio thread's end.
pub(super) struct Gauge {
    load: Arc<Load>,
    now: f32,
    peak: f32,
    /// Audio rendered since the peak was reached.
    age: Duration,
    late: u64,
}
impl Gauge {
    pub fn new(load: Arc<Load>) -> Self {
        Self {
            load,
            now: 0.,
            peak: 0.,
            age: Duration::ZERO,
            late: 0,
        }
    }
    /// One block is done. `tracks` says where the buses begin in the costs.
    pub fn block(&mut self, took: Duration, costs: Option<&Costs>, tracks: usize, threads: usize) {
        self.took(took, self.load.lasts, costs, (tracks, threads));
    }
    /// The same for a stretch of another length.
    pub fn took(
        &mut self,
        took: Duration,
        lasts: Duration,
        costs: Option<&Costs>,
        (tracks, threads): (usize, usize),
    ) {
        if lasts.is_zero() {
            return;
        }
        let nanos = lasts.as_nanos() as f32;
        let load = took.as_nanos() as f32 / nanos;
        let ease = 1. - (-lasts.as_secs_f32() / EASE).exp();
        if self.load.forget.swap(false, Relaxed) {
            (self.peak, self.late) = (0., 0);
        }
        self.now += (load - self.now) * ease;
        self.age += lasts;
        if load >= self.peak {
            (self.peak, self.age) = (load, Duration::ZERO);
        } else if self.age > HOLD {
            self.peak = self.peak + (self.now - self.peak) * ease;
        }
        self.late += (took > lasts) as u64;
        let l = &self.load;
        l.now.store(self.now.to_bits(), Relaxed);
        l.peak.store(self.peak.max(self.now).to_bits(), Relaxed);
        l.late.store(self.late, Relaxed);
        l.threads.store(threads as u32, Relaxed);
        let Some(costs) = costs else { return };
        let cells = l.tracks.iter().take(tracks).chain(l.buses.iter());
        for (i, cell) in cells.enumerate() {
            let share = get(cell);
            let share = share + (costs.take(i) / nanos - share) * ease;
            // Never ends in denormals.
            let share = if share < 1e-6 { 0f32 } else { share };
            cell.store(share.to_bits(), Relaxed);
        }
    }
}

/// What is played live takes its time in the callback of the device, which asks
/// for stretches of any length.
pub(super) struct Hand {
    gauge: Gauge,
    pub costs: Arc<Costs>,
    tracks: usize,
    /// How long the last one lasts, and what has gone into it so far.
    lasts: Duration,
    spent: Duration,
}
impl Hand {
    pub fn new(load: Arc<Load>, costs: Arc<Costs>, tracks: usize) -> Self {
        Self {
            gauge: Gauge::new(load),
            costs,
            tracks,
            lasts: Duration::ZERO,
            spent: Duration::ZERO,
        }
    }
    /// The device asks for the next one.
    pub fn next(&mut self, lasts: Duration) {
        let took = std::mem::take(&mut self.spent);
        let was = std::mem::replace(&mut self.lasts, lasts);
        let costs = Some(&*self.costs);
        self.gauge.took(took, was, costs, (self.tracks, 1));
    }
    pub fn add(&mut self, began: Instant) {
        self.spent += began.elapsed();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn what_is_played_live_counts_beside_the_mix() {
        let load = Arc::new(Load::both(2, 1, Rate::FILE));
        let costs = Arc::new(Costs::new(2, 1));
        let mut hand = Hand::new(load.hand().unwrap(), costs.clone(), 2);
        let mut g = Gauge::new(load.clone());
        let mix = Costs::new(2, 1);
        let lasts = Duration::from_millis(4);
        for k in 0..2000 {
            // Calls of two lengths, each half full.
            let lasts = lasts * (1 + k % 2);
            hand.next(lasts);
            hand.spent = lasts / 2;
            costs.count(1, lasts / 4);
            mix.count(0, block(Rate::FILE) / 10);
            g.block(block(Rate::FILE) / 5, Some(&mix), 2, 2);
        }
        let r = load.read();
        assert!((r.now - 0.5).abs() < 0.01, "{r:?}");
        assert_eq!((r.late, r.threads), (0, 2));
        assert!((load.track(0) - 0.1).abs() < 0.01);
        // What was counted belongs to the call before, which had half the time
        // or twice as much.
        assert!(load.track(1) > 0.1 && load.track(1) < 0.6, "{}", load.track(1));
        hand.next(lasts);
        hand.spent = lasts * 2;
        hand.next(lasts);
        assert_eq!(load.read().late, 1);
        load.reset();
        hand.next(lasts);
        g.block(lasts, None, 2, 2);
        assert!(load.read().late <= 1);
    }
    #[test]
    fn the_peak_is_held_and_late_blocks_are_counted() {
        let load = Arc::new(Load::new(2, 1, Rate::FILE));
        let mut g = Gauge::new(load.clone());
        let lasts = block(Rate::FILE);
        let costs = Costs::new(2, 1);
        let second = Rate::FILE.usize() / BLOCK;
        for _ in 0..second * 3 {
            costs.count(0, lasts / 4);
            costs.count(2, lasts / 2);
            g.block(lasts / 2, Some(&costs), 2, 4);
        }
        let r = load.read();
        assert!((r.now - 0.5).abs() < 0.01 && (r.peak - 0.5).abs() < 0.01);
        assert_eq!((r.late, r.threads), (0, 4));
        assert!((load.track(0) - 0.25).abs() < 0.01);
        assert_eq!(load.track(1), 0.);
        assert!((load.bus(0) - 0.5).abs() < 0.01);
        assert_eq!((load.track(9999), load.bus(9999)), (0., 0.));
        // One late block shows for a while in the peak, and for good in the
        // count.
        g.block(lasts * 2, Some(&costs), 2, 4);
        for _ in 0..second * 2 {
            g.block(lasts / 10, None, 2, 4);
        }
        assert!((load.read().peak - 2.).abs() < 0.01);
        assert_eq!(load.read().late, 1);
        for _ in 0..second * 4 {
            g.block(lasts / 10, None, 2, 4);
        }
        let r = load.read();
        assert!(r.peak < 0.15 && r.late == 1, "{r:?}");
        load.reset();
        g.block(lasts / 10, None, 2, 4);
        assert_eq!(load.read().late, 0);
    }
}
