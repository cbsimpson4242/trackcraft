// SPDX-License-Identifier: GPL-3.0-or-later
//! Clips that go on in another playback, as after a change of the tempo while
//! a performance runs. Everything keeps its place in the music: how far each
//! clip is in its round, which round that is, when something follows it, and
//! what waits for its launch point.
use super::*;
use session::launcher::rounds::{beyond, quarters, Wait, Ways};

/// Next actions in a row that may have let a clip go on.
const PASSED: usize = 1024;
/// Frames of a project that rounding may be off a launch point.
const NEAR: u64 = 3;

/// What a clip brings along that goes on in the middle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct On {
    /// Rounds of it that are over and count for its next action.
    pub before: u64,
    /// When that comes.
    pub due: Option<u64>,
}
/// The playback before, in frames of the project.
pub struct Before<'a> {
    pub map: &'a [Section],
    pub lap: Option<Lap>,
    /// Its frame at which the other one begins.
    pub at: u64,
    /// What happens before this frame has been told.
    pub known: u64,
}
impl Before<'_> {
    /// The frame of a deck that has the place in the music which `frame` had.
    /// How much too late something comes that should have been there already is
    /// told apart.
    pub fn frame(&self, frame: u64, deck: &Deck) -> (u64, u64) {
        let count = quarters(self.map, self.lap, self.at, frame);
        let road = &deck.road;
        let begin = road.told(deck.begin);
        let to = |count| road.gauge.own(beyond(&road.map, road.lap, begin, count)).max(deck.begin);
        match count < 0. {
            true => (deck.begin, to(-count) - deck.begin),
            false => (to(count), 0),
        }
    }
}
/// A position in a clip that is longer or shorter now, for an engine at some
/// rate. Its loop stays its loop.
fn moved(pos: u64, was: &Clip, now: &Clip, rate: Rate) -> u64 {
    // What the project says of it, as `was` is told too.
    let now = now.cue().kept.as_deref().unwrap_or(now);
    rate.long(shifted(pos, was, now))
}
fn shifted(pos: u64, was: &Clip, now: &Clip) -> u64 {
    let ends = |c: &Clip| {
        let (a, b) = c.loop_range();
        [0, a, b, c.len]
    };
    let (from, to) = (ends(was), ends(now));
    if from == to {
        return pos;
    }
    let i = (1..3).find(|i| pos < from[*i]).unwrap_or(3);
    let (a, b) = (from[i - 1], from[i].max(from[i - 1] + 1));
    let share = (pos - a) as f64 / (b - a) as f64;
    to[i - 1] + (share * (to[i] - to[i - 1]) as f64).round() as u64
}

impl Deck {
    /// Go on with what a track has played last, as `old` had it.
    pub fn resume(&mut self, e: &Launch, old: &Before) {
        let clip = e.slot.and_then(|j| self.slot(j)).cloned();
        let (Some(j), Some(was), Some(now)) = (e.slot, &e.clip, clip) else {
            if e.slot.is_some() || e.stop {
                self.resumed(Launch {
                    joins: true,
                    ..self.event(None, true, self.begin, None)
                });
            }
            return;
        };
        let then = Motion::new(was, e.bpm, e.rate);
        let mut new = self.event(Some(j), false, self.begin, None);
        (new.second, new.under) = (e.second, e.under);
        self.aim(&mut new, e.start, None);
        let motion = Motion::new(&now, new.bpm, self.rate);
        let place = e.reached(old.at).unwrap_or(At {
            pos: was.len,
            cycle: e.cycle,
            open: e.open,
            first: e.first,
        });
        if e.start != Start::Step {
            new.from = match moved(place.pos, was, &now, self.rate) {
                pos if now.cue().looped => motion.adopt(pos),
                // It may be over.
                pos => pos,
            };
            new.open = moved(place.open, was, &now, self.rate).min(new.from);
            (new.cycle, new.first) = (place.cycle, place.first);
        }
        (new.joins, new.sought) = (true, true);
        // When something follows, by the time before.
        let road = Road::plain(old.map.into(), old.lap);
        let ways = Ways {
            road: &road,
            ..self.ways()
        };
        let on = e.on.unwrap_or_default();
        let mut wait = Wait {
            at: e.frame,
            from: e.from,
            passed: 0,
            since: e.frame,
            before: on.before,
        };
        let cue = was.cue();
        let mut due = match e.on {
            Some(on) => on.due,
            None => ways.due(cue, &then, wait),
        };
        for _ in 0..PASSED {
            let Some(d) = due.filter(|d| *d < old.known.min(old.at)) else {
                break;
            };
            due = ways.passed(cue, &then, &mut wait, d);
        }
        let count = wait.count(cue, &then, due, old.at);
        let due = due.map(|d| {
            let (at, late) = old.frame(d, self);
            self.late = late;
            let at = match cue.timed() {
                true => at,
                false => self.road.settle(at),
            };
            match now.cue() {
                c if c.next.is_some() && c.grid => {
                    self.near_line(at, c.quantum.unwrap_or(self.quantum))
                }
                _ => at,
            }
        });
        new.on = Some(On {
            before: count.round - 1,
            due,
        });
        self.resumed(new);
    }
    fn resumed(&mut self, e: Launch) {
        let e = Launch { hard: true, ..e };
        self.tell(&e);
        self.pending.push_back(e);
    }
    /// The launch point that rounding may have missed.
    pub fn near_line(&self, at: u64, q: Quantum) -> u64 {
        let near = self.rate.long(NEAR);
        match self.road.line_after(at.saturating_sub(near), q) {
            line if line.abs_diff(at) < near => line,
            _ => at,
        }
    }
    /// Something that waits for its launch point.
    pub fn resume_waiting(&mut self, e: &Launch, old: &Before) {
        let q = self.quantum_by(e.slot, e.second);
        let (at, _) = old.frame(e.frame, self);
        let at = self.near_line(at, q);
        if e.slot.is_some_and(|j| self.slot(j).is_none()) {
            return;
        }
        let mut new = self.event_by(e.slot, e.stop, at, self.position(at), e.second);
        // What was let go before counts from the start of this one.
        new.gone = e.gone.map(|_| self.begin);
        (new.next, new.back, new.under) = (e.next, e.back, e.under);
        if let (true, Some(was), Some(now)) = (e.sought, &e.clip, &new.clip) {
            let from = moved(e.from, was, now, self.rate);
            new.seek(from);
        }
        self.tell(&new);
        self.pending.push_back(new);
    }
    /// A next action that came while one playback followed the other is late,
    /// and its clip begins as far in as it would be by now.
    pub(super) fn make_up(&mut self, e: &mut Launch) {
        let late = std::mem::take(&mut self.late);
        if late == 0 || e.frame != self.begin || e.start == Start::Step {
            return;
        }
        if let Some(c) = &e.clip {
            let motion = Motion::new(c, e.bpm, e.rate);
            if let Some(at) = reached(&motion, e.turn(), late) {
                (e.from, e.open, e.cycle) = (at.pos, at.open, at.cycle);
            }
        }
    }
}
