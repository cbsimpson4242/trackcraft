// SPDX-License-Identifier: GPL-3.0-or-later
//! When which frame is at the speakers, from what the device tells.
//!
//! A device plays its frames at a steady rate, but it is known only by its
//! callbacks, and on a busy machine these come late: by a little most of the
//! time, by much at times, and through some sound servers in bursts. They never
//! come early, so an average of them moves with the load while their lower edge
//! does not. A straight line along that edge is what counts here. It is laid
//! through the frames of the device alone. The song hangs on it at the last
//! callback, with the speed it is corrected by, so no correction disturbs what
//! it is measured with.
use crate::{audio::performance::Heard, session::RATE};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

/// Seconds of callbacks that the line goes along, and in which the earliest one
/// counts.
const SPAN: f64 = 8.;
const GRAIN: f64 = 0.05;
/// How many of them may lie below the line, as a part of all.
const EDGE: f64 = 0.2;
/// Seconds of callbacks that say how fast the device is. Before, it is taken to
/// be as fast as it says.
const RATED: f64 = 4.;
/// The most that it can be off by.
const DRIFT: f64 = 0.001;
/// When all of the last so many seconds are off by more than so much, the
/// device has left something out or stood still, and what was before is over.
const TURNS: [(f64, f64); 2] = [(0.3, 0.05), (1.5, 0.002)];

#[derive(Clone)]
pub(super) struct Rail {
    base: Instant,
    /// Frame of the device at `base`.
    first: f64,
    /// Seconds after `base`, and how much later than counted by its frames the
    /// device was heard: the least in each grain.
    marks: VecDeque<(f64, f64)>,
    /// Where the line is at some moment, and how much later it gets by second.
    line: (f64, f64),
    slope: f64,
    device: f64,
    pub frame: f64,
    pace: f64,
    told: Instant,
}
impl Rail {
    pub fn new(h: Heard) -> Self {
        Self {
            base: h.at,
            first: h.device,
            marks: VecDeque::from([(0., 0.)]),
            line: (0., 0.),
            slope: 0.,
            device: h.device,
            frame: h.frame,
            pace: h.pace,
            told: h.at,
        }
    }
    fn since(&self, at: Instant) -> f64 {
        let before = self.base.saturating_duration_since(at).as_secs_f64();
        at.saturating_duration_since(self.base).as_secs_f64() - before
    }
    pub fn update(&mut self, h: Heard) {
        (self.frame, self.pace) = (h.frame, h.pace);
        if h.device == self.device {
            return;
        }
        if h.device < self.device {
            // Another device.
            *self = Self::new(h);
            return;
        }
        (self.device, self.told) = (h.device, h.at);
        let t = self.since(h.at);
        let late = t - (h.device - self.first) / RATE as f64;
        let grain = |t: f64| (t / GRAIN).floor();
        match self.marks.back_mut().filter(|m| grain(m.0) == grain(t)) {
            Some(last) => last.1 = last.1.min(late),
            None => self.marks.push_back((t, late)),
        }
        while self.marks.front().is_some_and(|m| m.0 < t - SPAN) {
            self.marks.pop_front();
        }
        self.turn(t);
        self.fit();
    }
    fn at(&self, t: f64) -> f64 {
        self.line.1 + (t - self.line.0) * self.slope
    }
    /// Forget what the device has left behind.
    fn turn(&mut self, now: f64) {
        for (span, by) in TURNS {
            let from = self.marks.partition_point(|m| m.0 < now - span);
            let enough = (self.marks.len() - from) as f64 * GRAIN >= span / 3.;
            if from == 0 || !enough {
                continue;
            }
            let off = |m: &(f64, f64)| m.1 - self.at(m.0);
            let last = self.marks.range(from..);
            if last.clone().all(|m| off(m) > by) || last.clone().all(|m| off(m) < -by) {
                self.marks.drain(..from);
                return;
            }
        }
    }
    fn fit(&mut self) {
        let (Some(first), Some(last)) = (self.marks.front(), self.marks.back()) else {
            return;
        };
        let (from, to) = (first.0, last.0);
        // Along the lower edge of some marks, on a line with a slope.
        let edge = |range: std::ops::Range<usize>, slope: f64| {
            let mut late: Vec<_> = self
                .marks
                .range(range)
                .map(|m| m.1 - (m.0 - to) * slope)
                .collect();
            late.sort_by(f64::total_cmp);
            late[(late.len() as f64 * EDGE) as usize]
        };
        let n = self.marks.len();
        let mut slope = self.slope;
        if to - from >= RATED && n >= 8 {
            let half = self.marks.partition_point(|m| m.0 < (from + to) / 2.);
            if (1..n).contains(&half) {
                let middle = |r: std::ops::Range<usize>| {
                    let n = r.len() as f64;
                    self.marks.range(r).map(|m| m.0).sum::<f64>() / n
                };
                // What is left of the slope once the last one is taken out.
                let more = edge(half..n, slope) - edge(0..half, slope);
                slope += more / (middle(half..n) - middle(0..half));
                slope = slope.clamp(-DRIFT, DRIFT);
            }
        }
        self.line = (to, edge(0..n, slope));
        self.slope = slope;
    }
    /// When a frame of the song is at the speakers, as fast as it plays now.
    pub fn when(&self, frame: f64) -> Instant {
        let device = self.device + (frame - self.frame) / self.pace;
        let due = (device - self.first) / RATE as f64;
        // The same as `frame_at`, solved for the moment.
        let t = (due + self.line.1 - self.line.0 * self.slope) / (1. - self.slope);
        let by = Duration::from_secs_f64(t.abs());
        match t < 0. {
            true => self.base.checked_sub(by).unwrap_or(self.base),
            false => self.base + by,
        }
    }
    /// The frame of the song that is at the speakers at some moment.
    pub fn frame_at(&self, at: Instant) -> f64 {
        let t = self.since(at);
        let device = self.first + (t - self.at(t)) * RATE as f64;
        self.frame + (device - self.device) * self.pace
    }
    /// The device still asks for audio.
    pub fn alive(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.told).as_millis() < 250
    }
}

#[cfg(test)]
#[path = "rail_tests.rs"]
mod tests;
