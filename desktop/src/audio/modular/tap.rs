// SPDX-License-Identifier: GPL-3.0-or-later
//! What the editor sees of a running patch: a level and a short trace for
//! every node of one track. The engine only stores numbers, so a slow reader
//! never holds it up. A trace may mix two moments, which does not show.
use super::{engine::N, Kind, Signal, MAX_NODES};
use std::sync::atomic::{
    AtomicU32, AtomicUsize,
    Ordering::{Acquire, Relaxed, Release},
};

/// Points in a trace.
pub const TRACE: usize = 96;
/// Frames between the points of a slow trace: about a second in all.
const SLOW: u32 = 512;
/// Frames between two pictures of a sound.
const REST: u32 = 1200;
/// Longest wait for a good place to start one.
const PATIENCE: u32 = 2400;

struct Lane {
    /// Address of the node plus one.
    id: AtomicU32,
    peak: AtomicU32,
    now: AtomicU32,
    /// Two pictures. The one at `front` is complete.
    points: [[AtomicU32; TRACE]; 2],
    front: AtomicUsize,
}
pub struct Tap {
    /// The track whose patch is on show.
    track: AtomicUsize,
    lanes: Vec<Lane>,
}
impl Default for Tap {
    fn default() -> Self {
        let zero = || AtomicU32::new(0);
        let lane = || Lane {
            id: zero(),
            peak: zero(),
            now: zero(),
            points: [(); 2].map(|_| [(); TRACE].map(|_| zero())),
            front: AtomicUsize::new(0),
        };
        Self {
            track: AtomicUsize::new(usize::MAX),
            lanes: (0..MAX_NODES).map(|_| lane()).collect(),
        }
    }
}
/// A copy for drawing.
#[derive(Clone, Debug, PartialEq)]
pub struct Trace {
    /// Highest level since the last look, and the value now.
    pub peak: f32,
    pub now: f32,
    pub points: [f32; TRACE],
}
impl Tap {
    /// Show this track from now on, or none.
    pub fn watch(&self, track: Option<usize>) {
        let track = track.unwrap_or(usize::MAX);
        if self.track.swap(track, Relaxed) != track {
            for l in &self.lanes {
                l.id.store(0, Relaxed);
            }
        }
    }
    pub(super) fn shows(&self, track: usize) -> bool {
        self.track.load(Relaxed) == track
    }
    /// The node at a position of the patch, if the engine has written about it.
    pub fn read(&self, i: usize, id: u16) -> Option<Trace> {
        let l = self.lanes.get(i)?;
        if l.id.load(Relaxed) != id as u32 + 1 {
            return None;
        }
        let points = &l.points[l.front.load(Acquire) & 1];
        let get = |x: &AtomicU32| f32::from_bits(x.load(Relaxed));
        Some(Trace {
            peak: f32::from_bits(l.peak.swap(0, Relaxed)),
            now: get(&l.now),
            points: std::array::from_fn(|k| get(&points[k])),
        })
    }
}

/// The engine's side of one lane.
#[derive(Clone, Copy)]
pub(super) struct Probe {
    /// Position in the patch, where the editor looks for it.
    pub lane: usize,
    id: u16,
    /// A window of sound rather than a slow curve.
    fast: bool,
    at: usize,
    /// Frames until the next picture or point.
    wait: u32,
    last: f32,
    ring: [f32; TRACE],
}
impl Probe {
    pub fn new(lane: usize, id: u16, kind: Kind) -> Self {
        let signal = kind.info().outs.first().map_or(Signal::Audio, |o| o.signal);
        Self {
            lane,
            id,
            fast: signal == Signal::Audio || kind.family() == super::Family::Phase,
            at: 0,
            wait: 0,
            last: 0.,
            ring: [0.; TRACE],
        }
    }
    pub fn write(&mut self, tap: &Tap, x: &[f32; N], n: usize) {
        let Some(l) = tap.lanes.get(self.lane) else {
            return;
        };
        l.id.store(self.id as u32 + 1, Relaxed);
        let x = &x[..n];
        let peak = x.iter().fold(0f32, |a, x| a.max(x.abs()));
        if peak > f32::from_bits(l.peak.load(Relaxed)) {
            l.peak.store(peak.to_bits(), Relaxed);
        }
        l.now.store(x.last().map_or(0, |x| x.to_bits()), Relaxed);
        let back = (l.front.load(Relaxed) + 1) & 1;
        if self.fast {
            if self.at == 0 && self.wait > PATIENCE {
                self.wait = self.wait.saturating_sub(n as u32).max(PATIENCE);
                self.last = x.last().copied().unwrap_or(0.);
                return;
            }
            for &y in x {
                if self.at == 0 {
                    // Start where the wave rises through its middle.
                    self.wait = self.wait.saturating_sub(1);
                    let rises = self.last < 0. && y >= 0.;
                    self.last = y;
                    if !rises && self.wait > 0 {
                        continue;
                    }
                }
                l.points[back][self.at].store(y.to_bits(), Relaxed);
                self.at += 1;
                if self.at == TRACE {
                    l.front.store(back, Release);
                    (self.at, self.wait) = (0, REST + PATIENCE);
                    break;
                }
            }
        } else {
            let after = self.wait + n as u32;
            self.wait = after % SLOW;
            if after < SLOW {
                return;
            }
            self.ring[self.at] = x.last().copied().unwrap_or(0.);
            self.at = (self.at + 1) % TRACE;
            for (k, p) in l.points[back].iter().enumerate() {
                p.store(self.ring[(self.at + k) % TRACE].to_bits(), Relaxed);
            }
            l.front.store(back, Release);
        }
    }
}
