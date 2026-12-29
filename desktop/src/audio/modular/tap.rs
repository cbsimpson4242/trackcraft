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

/// Large pictures at a time, signals in one, and points of each signal.
pub const PICTURES: usize = 8;
const SIGNALS: usize = 4;
pub const WIDE: usize = 2048;
/// Frames between two large pictures.
const PAUSE: u32 = 1600;

/// Several signals over the same stretch of time.
struct Large {
    points: [Vec<AtomicU32>; 2],
    /// Points in each of the two versions.
    count: [AtomicUsize; 2],
    front: AtomicUsize,
}
/// A copy of a large picture: so many points of each signal.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Picture {
    pub count: usize,
    pub points: [Vec<f32>; SIGNALS],
}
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
    large: Vec<Large>,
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
            large: (0..PICTURES)
                .map(|_| Large {
                    points: [(); 2].map(|_| (0..WIDE * SIGNALS).map(|_| zero()).collect()),
                    count: [(); 2].map(|_| AtomicUsize::new(0)),
                    front: AtomicUsize::new(0),
                })
                .collect(),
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
            for l in &self.large {
                l.count.iter().for_each(|c| c.store(0, Relaxed));
            }
        }
    }
    pub(super) fn shows(&self, track: usize) -> bool {
        self.track.load(Relaxed) == track
    }
    /// One of the large pictures, once it is there. See `Patch::picture`.
    pub fn picture(&self, k: usize) -> Option<Picture> {
        let l = self.large.get(k)?;
        let front = l.front.load(Acquire) & 1;
        let count = l.count[front].load(Relaxed).min(WIDE);
        let get = |x: &AtomicU32| f32::from_bits(x.load(Relaxed));
        (count > 0).then(|| Picture {
            count,
            points: std::array::from_fn(|c| {
                l.points[front][c * WIDE..][..count]
                    .iter()
                    .map(get)
                    .collect()
            }),
        })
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

/// Level in dB of every frequency in a stretch of sound, from the lowest to
/// half the sample rate. A full-level sine reads 0.
pub fn spectrum(x: &[f32]) -> Vec<f32> {
    let size = if x.len().is_power_of_two() {
        x.len()
    } else {
        x.len().next_power_of_two() / 2
    };
    if size < 4 {
        return vec![];
    }
    let (mut re, mut im) = (vec![0.; size], vec![0.; size]);
    for (i, r) in re.iter_mut().enumerate() {
        let t = std::f64::consts::TAU * i as f64 / size as f64;
        *r = x[i] as f64 * (0.5 - 0.5 * t.cos());
    }
    super::dsp::fft(&mut re, &mut im, -1.);
    let level = |k: usize| 20. * (re[k].hypot(im[k]) * 4. / size as f64).max(1e-9).log10();
    (0..size / 2).map(|k| level(k) as f32).collect()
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
    wide: Wide,
}
/// Where a node is in its large picture.
#[derive(Clone, Copy, Default)]
struct Wide {
    at: usize,
    wait: u32,
    next: f32,
    last: f32,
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
            wide: Wide::default(),
        }
    }
    /// Add to a large picture. `time` is what it covers in frames, or zero for
    /// every frame. Short stretches start where the first signal rises.
    pub fn picture(&mut self, tap: &Tap, k: usize, x: &[[f32; N]], n: usize, time: f32) {
        let Some(l) = tap.large.get(k) else {
            return;
        };
        let w = &mut self.wide;
        // At least two frames for every point on the screen.
        let every = (time / (WIDE / 4) as f32).max(1.);
        let most = if time > 0. {
            ((time / every) as usize).clamp(16, WIDE)
        } else {
            WIDE
        };
        let back = (l.front.load(Relaxed) + 1) & 1;
        for i in 0..n {
            if w.at == 0 {
                w.wait = w.wait.saturating_sub(1);
                let rises = w.last < 0. && x[0][i] >= 0.;
                w.last = x[0][i];
                // After its pause, a scope waits a little for a good place.
                let ready = w.wait <= PATIENCE && (rises || time == 0.);
                if w.wait > 0 && !ready {
                    continue;
                }
                w.next = 0.;
            }
            w.next -= 1.;
            if w.next > 0. {
                continue;
            }
            w.next += every;
            for (c, x) in x.iter().enumerate() {
                l.points[back][c * WIDE + w.at].store(x[i].to_bits(), Relaxed);
            }
            w.at += 1;
            if w.at >= most {
                l.count[back].store(w.at, Relaxed);
                l.front.store(back, Release);
                (w.at, w.wait) = (0, PAUSE + PATIENCE);
                return;
            }
        }
    }
    /// A picture of a few numbers, one for each signal.
    pub fn numbers(&mut self, tap: &Tap, k: usize, x: [f32; 3]) {
        let Some(l) = tap.large.get(k) else {
            return;
        };
        let back = (l.front.load(Relaxed) + 1) & 1;
        for (c, x) in x.into_iter().enumerate() {
            l.points[back][c * WIDE].store(x.to_bits(), Relaxed);
        }
        l.count[back].store(1, Relaxed);
        l.front.store(back, Release);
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
