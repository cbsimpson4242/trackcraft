// SPDX-License-Identifier: GPL-3.0-or-later
//! Humanized notes that may come before their written time. To be able to do
//! that, the effect holds every note back by the most that one may be early.
//! Whoever plays it makes the notes that much ahead, so in a song nothing is
//! late, and only keys that are played live wait for it.
//!
//! A note lands anywhere between so many milliseconds before its time and so
//! many after it, by chance. Where none may be early, nothing waits and every
//! number is the one that it was before there was such a setting.
use super::*;

pub(super) const SPECS: &[Spec] = &[
    spec("Timing", (0, 200), 10, 2, Show::Milliseconds),
    spec("Velocity", (0, 100), 10, 2, Show::Number),
    percent("Chance", (0, 100), 100),
    spec("Seed", (0, 999), 0, 1, Show::Number),
    spec("May be early", (0, 200), 0, 2, Show::Milliseconds),
];
pub(super) const EARLY: usize = 4;
/// Settings that the first of these effects had. The others are written down
/// only where they are used.
pub(super) const FIRST: usize = 4;

/// Places to begin from: how late, how much louder or softer and how early.
pub const SHAPES: [(&str, [i16; 3]); 3] = [
    ("Rushed", [4, 8, 18]),
    ("Laid back", [26, 8, 0]),
    ("Loose", [16, 14, 16]),
];
const MOVES: [usize; 3] = [0, 1, EARLY];
impl Device {
    /// The shape that its settings are those of.
    pub fn shape(&self) -> Option<usize> {
        let same = |s: &(&str, [i16; 3])| MOVES.iter().zip(s.1).all(|(i, v)| self.get(*i) == v);
        SHAPES.iter().position(same)
    }
    /// The same effect with the settings of a shape. Chance and seed stay.
    pub fn shaped(self, i: usize) -> Self {
        let to = SHAPES[i % SHAPES.len()].1;
        MOVES.iter().zip(to).fold(self, |d, (i, v)| d.with(*i, v))
    }
}

/// How long notes are held back, for the most engine time that a millisecond
/// can take.
pub(super) fn wait(d: &Device, unit: f64) -> Time {
    (d.get(EARLY) as f64 * unit).ceil() as Time
}
pub(super) fn tail(d: &Device, unit: f64) -> Time {
    wait(d, unit) + (d.get(0) as f64 * unit) as Time
}
impl Stage {
    /// Hold a note back until its time has come. `share` says how far it is
    /// from the earliest to the latest one.
    pub(super) fn hasten(&mut self, e: Event, share: f64) {
        if self.held.len() == HELD || !self.room(2) {
            return;
        }
        let (late, early) = (self.v[0] as f64, self.v[EARLY] as f64);
        // Milliseconds are longer or shorter on the other side of a change of
        // the tempo.
        let by = self.clock.span(e.at, share * (late + early) - early);
        // At a tempo above all that it knew of, none can be earlier than now.
        let by = (self.wait + by).max(0);
        let mut h = Held::new(e);
        h.n = by;
        self.held.push(h);
        self.delay(Event { at: e.at + by, ..e });
    }
    /// The end of a note that was held back.
    pub(super) fn hastened(&mut self, e: Event) {
        // Those that chance left out end without a word.
        if let Some(h) = self.drop_held(e.id) {
            self.follow(e.at + h.n, e.id);
        }
    }
    /// Everything else that comes along waits as well: movements with their
    /// note, the rest for as long as any note could.
    pub(super) fn beside(&mut self, e: Event) {
        let by = match e.act {
            Act::Shape => self.held.iter().find(|h| h.note.id == e.id).map(|h| h.n),
            _ => Some(self.wait),
        };
        if let Some(by) = by.filter(|_| self.room(1)) {
            self.queue.push(Reverse(Event { at: e.at + by, ..e }));
        }
    }
}
#[cfg(test)]
#[path = "early_tests.rs"]
mod tests;
