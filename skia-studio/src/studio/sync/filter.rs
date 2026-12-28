// SPDX-License-Identifier: GPL-3.0-or-later
//! What another device's messages say about its clock, once the time that they
//! were held up on the way is taken out.
//!
//! A line is laid through the last messages. How many depends on how well they
//! keep to it: a steady clock is taken from its last beat or two, so that
//! nothing of it is missed, and a wobbly one from up to eight beats, so that
//! its wobble does not get through. The same measure decides how quickly this
//! program makes up for a distance.
use std::{collections::VecDeque, time::Instant};

/// Messages that miss their place by less than this, in seconds, are steady,
/// and by more than that wobbly.
pub(crate) const STEADY: f64 = 0.0005;
pub(crate) const WOBBLY: f64 = 0.003;
/// Seconds in which a distance is made up for, from one and from the other.
const QUICK: f64 = 1.;
const CALM: f64 = 5.;

/// How many messages count.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Kind {
    /// From a wobbly clock, and from a steady one.
    most: usize,
    least: usize,
    /// A change of tempo shows in this many.
    recent: usize,
    /// Before there are this many, nothing is known.
    enough: usize,
}
/// Ticks of a clock. Eight beats of them give the tempo two decimals.
pub(crate) const TICKS: Kind = Kind {
    most: 193,
    least: 49,
    recent: 12,
    enough: 8,
};
/// Quarter frames of time code, over about the same time.
pub(crate) const CODE: Kind = Kind {
    most: 400,
    least: 100,
    recent: 16,
    enough: 16,
};

/// Moments of a count that goes on evenly.
pub(crate) struct Line {
    kind: Kind,
    all: VecDeque<(Instant, f64)>,
    /// Seconds from one to the next, as long as there are too few.
    guess: Option<f64>,
    noise: f64,
    /// Where the count was at the last message, and seconds for one more.
    fit: Option<(f64, f64)>,
    /// Seconds for one more over all that is known, which tells a tempo best.
    long: Option<f64>,
}
impl Line {
    pub fn new(kind: Kind) -> Self {
        Self {
            kind,
            all: VecDeque::with_capacity(kind.most + 1),
            guess: None,
            noise: 0.,
            fit: None,
            long: None,
        }
    }
    pub fn len(&self) -> usize {
        self.all.len()
    }
    pub fn clear(&mut self) {
        self.all.clear();
        (self.guess, self.noise) = (None, 0.);
        (self.fit, self.long) = (None, None);
    }
    /// Begin with one message and what is known of the time between two.
    pub fn start(&mut self, at: Instant, count: f64, period: f64) {
        self.clear();
        self.guess = Some(period);
        self.add(at, count);
    }
    pub fn last(&self) -> Option<Instant> {
        self.all.back().map(|p| p.0)
    }
    /// One more message. True if the tempo is another one from now on.
    pub fn add(&mut self, at: Instant, count: f64) -> bool {
        if self.all.len() == self.kind.most {
            self.all.pop_front();
        }
        self.all.push_back((at, count));
        let turned = self.turned();
        if turned {
            // What was before says nothing about it.
            self.all.drain(..self.all.len() - self.kind.recent);
        }
        self.settle();
        turned
    }
    /// Work out what is asked for between two messages.
    fn settle(&mut self) {
        let n = self.all.len();
        let Some(whole) = self.through(0, n) else {
            (self.fit, self.long) = (self.guess.map(|p| (0., p)), None);
            return;
        };
        self.long = Some(whole.1);
        self.noise = self.miss(whole, 0, n);
        let wobble = ((self.noise - STEADY) / (WOBBLY - STEADY)).clamp(0., 1.);
        let (least, most) = (self.kind.least as f64, self.kind.most as f64);
        let want = (least + (most - least) * wobble).round() as usize;
        self.fit = match n.checked_sub(want) {
            None | Some(0) => Some(whole),
            Some(from) => self.through(from, n).or(Some(whole)),
        };
    }
    /// Seconds of a message after the last one, which is not above zero.
    fn second(&self, i: usize) -> f64 {
        let last = self.all[self.all.len() - 1].0;
        -last.saturating_duration_since(self.all[i].0).as_secs_f64()
    }
    fn count(&self, i: usize) -> f64 {
        self.all[i].1 - self.all[self.all.len() - 1].1
    }
    /// Least squares through some of them: seconds at the count of the last
    /// one of all, and seconds for one more.
    fn through(&self, from: usize, to: usize) -> Option<(f64, f64)> {
        let n = to.saturating_sub(from);
        if n < self.kind.enough {
            return None;
        }
        let part = || (from..to).map(|i| (self.count(i), self.second(i)));
        let (mut mx, mut my) = (0., 0.);
        for (x, y) in part() {
            (mx, my) = (mx + x / n as f64, my + y / n as f64);
        }
        let (mut xy, mut xx) = (0., 0.);
        for (x, y) in part() {
            xy += (x - mx) * (y - my);
            xx += (x - mx) * (x - mx);
        }
        let slope = xy / xx;
        (slope > 0.).then_some((my - slope * mx, slope))
    }
    /// How far some of them are from a line, as a root mean square.
    fn miss(&self, (at, slope): (f64, f64), from: usize, to: usize) -> f64 {
        let off = |i: usize| self.second(i) - at - slope * self.count(i);
        let sum: f64 = (from..to).map(|i| off(i).powi(2)).sum();
        (sum / (to - from).max(1) as f64).sqrt()
    }
    /// Whether the last ones have left the line of those before them.
    fn turned(&self) -> bool {
        let n = self.all.len().saturating_sub(self.kind.recent);
        if n < self.kind.recent * 2 {
            return false;
        }
        let Some(line) = self.through(0, n) else {
            return false;
        };
        let noise = self.miss(line, 0, n);
        let (at, slope) = line;
        let off = |i: usize| self.second(i) - at - slope * self.count(i);
        let recent = (n..self.all.len()).map(off).sum::<f64>() / self.kind.recent as f64;
        // Those that all come late by a millisecond are noise too.
        recent.abs() > (noise * 2.).max(0.001)
    }
    /// The count at some moment, and seconds since the last message.
    pub fn at(&self, at: Instant) -> Option<(f64, f64)> {
        let (off, period) = self.fit?;
        let &(last, count) = self.all.back()?;
        let since = at.saturating_duration_since(last).as_secs_f64()
            - last.saturating_duration_since(at).as_secs_f64();
        Some((count + (since - off) / period, since))
    }
    /// Seconds from one to the next, once that has been measured.
    pub fn period(&self) -> Option<f64> {
        let known = self.all.len() >= self.kind.enough;
        self.fit.filter(|_| known).map(|f| f.1)
    }
    /// The same over the longest time, for a tempo that is written down.
    pub fn tempo(&self) -> Option<f64> {
        self.long
    }
    /// Root mean square of what single messages miss their place by.
    pub fn jitter(&self) -> f64 {
        self.noise
    }
}
/// Seconds in which a distance from a clock with this jitter is made up for.
pub(crate) fn catch(jitter: f64) -> f64 {
    let wobble = ((jitter - STEADY) / (WOBBLY - STEADY)).clamp(0., 1.);
    QUICK + (CALM - QUICK) * wobble
}

#[cfg(test)]
#[path = "filter_tests.rs"]
mod tests;
