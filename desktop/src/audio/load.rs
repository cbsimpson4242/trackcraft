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
        }
    }
    pub fn grow(&self, buses: usize) {
        self.buses.grow(buses);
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
    pub fn read(&self) -> Reading {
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
        self.tracks.get(i).map_or(0., get)
    }
    pub fn bus(&self, i: usize) -> f32 {
        self.buses.get(i).map_or(0., get)
    }
    pub fn reset(&self) {
        self.forget.store(true, Relaxed);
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
        let lasts = self.load.lasts;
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

#[cfg(test)]
mod tests {
    use super::*;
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
