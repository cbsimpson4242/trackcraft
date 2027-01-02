// SPDX-License-Identifier: GPL-3.0-or-later
//! How far a clip in a slot has got, which round it is in, and when one that
//! waits begins. The engine tells what was launched and when. The rest is
//! worked out here by the arithmetic that the engine itself goes by, so nothing
//! of this costs the audio thread anything.
use super::*;
use session::{
    launcher::{
        road::Road,
        rounds::{quarters, Count, Wait, Ways},
    },
};
use std::sync::Arc;

/// What plays on a track, and what comes after it.
#[derive(Clone)]
pub(super) struct Turn {
    slot: usize,
    clip: Arc<Region>,
    motion: Motion,
    wait: Wait,
    /// See `Launch`.
    open: u64,
    due: Option<u64>,
    /// Rounds before `wait` began, where the clip went to another slot.
    gone: u64,
    /// The frame that its curves throw their dice by.
    thrown: u64,
}
/// The time that playback runs in. It stays the same until it stops.
#[derive(Default)]
pub(super) struct Ground {
    road: Road,
}
impl Ground {
    /// The place on the timeline of a performance frame.
    pub fn timeline(&self, frame: u64) -> u64 {
        self.road.lap.map_or(frame, |lap| lap.timeline(frame))
    }
}
impl Turn {
    fn of(e: &Launch, slot: usize, clip: Arc<Region>) -> Self {
        Self {
            slot,
            motion: Motion::new(&clip, e.bpm, e.rate),
            clip,
            wait: Wait {
                at: e.frame,
                from: e.from,
                passed: 0,
                since: e.frame,
                before: e.on.map_or(0, |on| on.before),
            },
            open: e.open,
            due: e.on.and_then(|on| on.due),
            gone: 0,
            thrown: e.thrown(),
        }
    }
    fn count(&self, now: u64) -> Count {
        let c = self.wait.count(self.clip.cue(), &self.motion, self.due, now);
        Count {
            round: c.round + self.gone,
            of: c.of.map(|of| of + self.gone),
        }
    }
}

impl Live {
    fn ways<'a>(ground: &'a Ground, base: &Session, track: usize) -> Ways<'a> {
        Ways {
            road: &ground.road,
            quantum: base.launch_quantum(),
            follow: sweeps::follow_of(base, track),
        }
    }
    /// A clip begins, or a track lets go of one.
    pub(super) fn turn_to(&mut self, e: &Launch) {
        let old = self.turns.remove(&e.track);
        let (Some(slot), Some(clip)) = (e.slot, e.clip.clone()) else {
            return;
        };
        let mut t = Turn::of(e, slot, clip);
        if e.on.is_some() {
            self.turns.insert(e.track, t);
            return;
        }
        // Other notes since the start of a round. The plays are counted on.
        let on = old.as_ref().filter(|old| {
            let bounds = |t: &Turn| (t.slot, t.clip.offset, t.clip.len);
            e.hard && e.sought && bounds(old) == bounds(&t) && old.motion == t.motion
        });
        if let (Some(old), Some(base)) = (on, &self.base) {
            let waits = old.clip.cue() == t.clip.cue() && old.wait.passed > 0;
            let mut now = Turn {
                clip: t.clip,
                ..old.clone()
            };
            if !(waits && now.due.is_some_and(|due| due > e.frame)) {
                let ways = Self::ways(&self.ground, base, e.track);
                now.due = ways.due_after(now.clip.cue(), &now.motion, &mut now.wait, e.frame);
            }
            self.turns.insert(e.track, now);
            return;
        }
        // The same sound under another number: the clip went to another slot.
        let moved = old.filter(|old| e.hard && old.slot != slot && old.clip == t.clip);
        if let Some(old) = moved {
            let round = old.count(e.frame).round;
            (t.motion, t.due) = (old.motion, old.due);
            t.gone = round - t.motion.round(t.wait.from, 0).min(round);
            (t.wait.passed, t.wait.since) = (old.wait.passed, old.wait.since);
        } else if let Some(base) = &self.base {
            let ways = Self::ways(&self.ground, base, e.track);
            t.due = ways.due(t.clip.cue(), &t.motion, t.wait);
        }
        self.turns.insert(e.track, t);
    }
    /// The time that this playback runs in.
    pub(super) fn ground_on(&mut self, play: &Playback) {
        if !self.ground.road.map.is_empty() {
            return;
        }
        if let Some(s) = &self.base {
            self.ground = Ground {
                road: Road::plain(s.sections().into(), play.lap()),
            };
        }
    }
    /// Tracks got new slots, and what plays there goes on with them.
    pub(super) fn turn_with(&mut self, tracks: Vec<usize>, at: u64) {
        let Some(base) = &self.base else { return };
        let mut others = vec![];
        for i in tracks {
            let Some(t) = self.turns.get_mut(&i) else {
                continue;
            };
            let Some(clip) = sweeps::played(base, i, t.slot) else {
                continue;
            };
            let motion = Motion::new(&clip, 120, base.rate);
            let old = Motion::new(&t.clip, 120, base.rate);
            if (clip.offset, clip.len) != (t.clip.offset, t.clip.len) || motion != old {
                // The engine reports this as a launch of its own.
                continue;
            }
            let same = t.clip.cue() == clip.cue() && t.wait.passed > 0;
            t.clip = Arc::new(clip);
            if !(same && t.due.is_some_and(|due| due > at)) {
                let ways = Self::ways(&self.ground, base, i);
                let at = at.max(t.wait.at);
                t.due = ways.due_after(t.clip.cue(), &t.motion, &mut t.wait, at);
            }
            if let Some(rail) = Rail::numbered(i) {
                let began = (t.wait.at, t.wait.from, t.thrown);
                others.push((rail, at.max(t.wait.at), t.clip.clone(), t.motion, began));
            }
        }
        for (rail, from, clip, motion, began) in others {
            self.leave_with(rail, from, &clip, motion, began);
        }
    }
    /// Next actions whose time has come, but let their clip go on.
    pub(super) fn turn_on(&mut self) {
        let Some(base) = &self.base else { return };
        for (&i, t) in &mut self.turns {
            // A chance may have been missed more than once while nothing was
            // drawn, but not forever.
            // What is announced for the next frame is still to come.
            let coming = self.announced.iter().any(|e| e.track == i && e.frame == self.now);
            for _ in 0..64 {
                let gone = |due: &u64| *due < self.now || *due == self.now && !coming;
                let Some(due) = t.due.filter(gone) else {
                    break;
                };
                let ways = Self::ways(&self.ground, base, i);
                t.due = ways.passed(t.clip.cue(), &t.motion, &mut t.wait, due);
                t.gone = 0;
            }
        }
    }
    /// Another playback goes on with all that plays, at another tempo.
    pub(in crate::studio) fn turn_over(&mut self, play: &Playback, s: &Session) {
        self.turns_end();
        self.heard.clear();
        self.left_at.clear();
        self.base = Some(s.clone());
        self.listen(play);
        for e in play.resumed() {
            self.hear(e);
        }
        self.announced = play.queued();
    }
    pub(super) fn turns_end(&mut self) {
        self.turns.clear();
        self.ground = Ground::default();
    }

    fn turn(&self, track: usize) -> Option<&Turn> {
        self.progress(track)?;
        self.turns.get(&track)
    }
    /// The round that is heard on a track, and the last one before something
    /// follows, if that counts them. None where nothing goes round.
    pub fn count(&self, track: usize) -> Option<Count> {
        let t = self.turn(track)?;
        let c = t.count(self.now);
        (t.clip.cue().looped || c.of.is_some()).then_some(c)
    }
    /// The round that is being recorded into a slot, and how much of it is over.
    /// None while there is only one.
    pub fn taken(&self, track: usize, slot: usize) -> Option<(Count, f64)> {
        let take = self.take.as_ref().filter(|t| t.is(track, slot))?;
        let (round, of, part) = take.turn(self.now)?;
        (self.state(track, slot) == Now::Recording).then_some((Count { round, of }, part))
    }
    /// How much of this round has been heard, 0 to 1.
    pub fn part(&self, track: usize) -> Option<f64> {
        let t = self.turn(track)?;
        let age = self.now.saturating_sub(t.wait.at);
        let r = t.motion.turn((t.wait.from, t.open, 0), age);
        let whole = (r.to - r.from).max(1) as f64;
        Some((r.since as f64 / whole).min(1.))
    }
    /// Whether what ends a clip is the next action that its rounds lead to. The
    /// engine tells of that a moment ahead, and the last round is still heard.
    fn counted_out(&self, track: usize, slot: usize) -> bool {
        let track = self.seat(track, slot);
        let due = self.turn(track).and_then(|t| t.due);
        self.state(track, slot) == Now::Stopping
            && due.is_some()
            && self.waiting(track).map(|e| e.frame) == due
    }
    /// Quarter notes until what is announced for a slot happens: it begins,
    /// ends, or starts to record.
    pub fn until(&self, track: usize, slot: usize) -> Option<f64> {
        let track = self.seat(track, slot);
        let at = match self.state(track, slot) {
            _ if self.counted_out(track, slot) => return None,
            Now::Armed => self.take.as_ref()?.start,
            Now::Queued | Now::Stopping => self.waiting(track)?.frame,
            _ => return None,
        };
        if self.ground.road.map.is_empty() {
            return None;
        }
        let g = &self.ground;
        Some(quarters(&g.road.map, g.road.lap, self.now, at.max(self.now)))
    }
    /// The slot that a track is on: the one that plays, or else the one that
    /// waits or records. Music comes before automation.
    pub fn column(&self, track: usize) -> Option<usize> {
        let row = sweeps::beside(track);
        let own = |i: usize| self.sounding(i).filter(|_| self.progress(i).is_some());
        let plays = own(track).or_else(|| own(row));
        let next = |i: usize| self.waiting(i).and_then(|e| e.slot);
        let waits = || next(track).or_else(|| next(row));
        let take = || {
            let take = self.take.as_ref();
            take.and_then(|t| t.slots().find(|s| s.0 == track))
        };
        plays.or_else(waits).or_else(|| take().map(|s| s.1))
    }
    /// The same in beats of the meter, each begun one counting whole, and how
    /// many of them make a bar.
    pub fn beats(&self, track: usize, slot: usize) -> Option<(u64, u64)> {
        let left = self.until(track, slot)?;
        let g = &self.ground;
        let at = g.road.lap.map_or(self.now, |lap| lap.timeline(self.now));
        let s = session::tempo::at(&g.road.map, at);
        // A frame is as close to a beat as rounding leaves anything.
        let beats = (left / s.unit() - 1e-3).ceil().max(0.) as u64;
        Some((beats, u64::from(s.meter.max(1))))
    }
    /// A slot in a few words, the longest first: which round it is in, or when
    /// it begins or ends.
    pub fn told(&self, track: usize, slot: usize) -> Option<[String; 2]> {
        if let Some((beats, bar)) = self.beats(track, slot) {
            return Some(match beats {
                n if n >= 4 * bar => {
                    let bars = n.div_ceil(bar);
                    [format!("in {bars} bars"), format!("{bars} bars")]
                }
                1 => ["in 1 beat".into(), "1".into()],
                n => [format!("in {n} beats"), n.to_string()],
            });
        }
        let c = match self.taken(track, slot) {
            Some((c, _)) => c,
            None if self.state(track, slot) != Now::Playing && !self.counted_out(track, slot) => {
                return None;
            }
            None => self.count(self.seat(track, slot))?,
        };
        Some(match c.of {
            Some(of) => [
                format!("{} of {of}", c.round),
                format!("{}/{of}", c.round),
            ],
            None => [format!("Round {}", c.round), c.round.to_string()],
        })
    }
    /// The same for a screen reader. What changes with every beat would be
    /// spoken without end, so a clip that waits has the place where it begins.
    pub fn read_out(&self, track: usize, slot: usize) -> Option<String> {
        let how = self.how(track, slot).and_then(|h| h.told());
        let all: Vec<String> = self.read_turn(track, slot).into_iter().chain(how).collect();
        (!all.is_empty()).then(|| all.join(", "))
    }
    fn read_turn(&self, track: usize, slot: usize) -> Option<String> {
        if let Some((c, _)) = self.taken(track, slot) {
            return Some(match c.of {
                Some(of) => format!("Records round {} of {of}", c.round),
                None => format!("Records round {}", c.round),
            });
        }
        let track = self.seat(track, slot);
        let (word, at) = match self.state(track, slot) {
            Now::Armed => ("Records from", self.take.as_ref()?.start),
            Now::Queued => ("Starts at", self.waiting(track)?.frame),
            Now::Stopping if !self.counted_out(track, slot) => {
                ("Ends at", self.waiting(track)?.frame)
            }
            Now::Playing | Now::Stopping => {
                let c = self.count(track)?;
                return Some(match c.of {
                    Some(of) => format!("Round {} of {of}", c.round),
                    None => format!("Round {}", c.round),
                });
            }
            _ => return None,
        };
        let g = &self.ground;
        if g.road.map.is_empty() {
            return None;
        }
        let at = g.road.lap.map_or(at, |lap| lap.timeline(at));
        let (bar, beat, _) = session::tempo::at(&g.road.map, at).spell(at);
        Some(match beat {
            1 => format!("{word} bar {bar}"),
            _ => format!("{word} bar {bar}, beat {beat}"),
        })
    }
    /// The first of these rows that has something to say about a scene.
    pub fn read_first(
        &self,
        rows: impl IntoIterator<Item = usize>,
        slot: usize,
    ) -> Option<String> {
        rows.into_iter().find_map(|i| self.read_out(i, slot))
    }
    /// The same as part of a sentence, for the status line.
    pub fn told_fully(&self, track: usize, slot: usize) -> Option<String> {
        let how = self.how(track, slot).and_then(|h| h.told());
        let all: Vec<String> = self.told_turn(track, slot).into_iter().chain(how).collect();
        (!all.is_empty()).then(|| all.join(", "))
    }
    fn told_turn(&self, track: usize, slot: usize) -> Option<String> {
        let [text, _] = self.told(track, slot)?;
        Some(match self.state(track, slot) {
            _ if self.counted_out(track, slot) => format!("round {text}"),
            Now::Queued => format!("starts {text}"),
            Now::Armed => format!("records {text}"),
            Now::Recording => match text.strip_prefix("Round ") {
                Some(n) => format!("records round {n}"),
                None => format!("records round {text}"),
            },
            Now::Stopping => format!("ends {text}"),
            _ => match text.strip_prefix("Round ") {
                Some(n) => format!("round {n}"),
                None => format!("round {text}"),
            },
        })
    }
}
