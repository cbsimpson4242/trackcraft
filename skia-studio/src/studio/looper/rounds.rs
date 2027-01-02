// SPDX-License-Identifier: GPL-3.0-or-later
//! A slot that is recorded round after round. Each round is as long as the
//! first one and becomes a take of its own. Pressed once, it ends with the
//! round that runs. Pressed again, it ends at the next launch point.
use super::*;
use session::takes::rounds::{cut, room, Plays, Rounds, MARKS};

/// A round that lasted less was hardly begun.
const LEAST: u64 = RATE as u64 / 4;

/// How a recording goes round.
#[derive(Clone, Debug, Default)]
pub(in crate::studio) struct Round {
    set: Rounds,
    /// Frames of each, once that is known.
    len: Option<u64>,
    /// As many as there is room for.
    most: usize,
    /// How good each of them was said to be.
    marks: Vec<u8>,
}
impl Round {
    pub fn many(&self) -> bool {
        !self.set.is_one()
    }
    /// Rounds that are made if nobody stops it.
    fn count(&self) -> u64 {
        self.set.count().unwrap_or(self.most).min(self.most) as u64
    }
    /// The first one ends here. Returns where the last one does.
    pub fn set(&mut self, start: u64, end: u64) -> u64 {
        let len = end - start;
        self.len = Some(len);
        let fits = (MAX_FRAMES - 1 - start) / len.max(1);
        start + len * self.count().min(fits).max(1)
    }
    /// The recording is asked to end. `soon` is the earliest frame that can
    /// still be met, and `next` the next launch point. Returns the new end.
    pub fn finish(
        &mut self,
        start: u64,
        end: Option<u64>,
        (soon, next): (u64, u64),
    ) -> Option<(u64, &'static str)> {
        let Some(len) = self.len else {
            let says = "That is one round. It goes on with the next   •   Press again to end it";
            return Some((self.set(start, next), says));
        };
        let line = start + soon.saturating_sub(start).div_ceil(len).max(1) * len;
        if end.is_some_and(|e| e <= line) {
            // Asked before, or it is the last one anyway.
            return None;
        }
        Some((line, "Ends with this round   •   Press again to end it sooner"))
    }
    /// The first frame and the length of each round.
    pub fn cuts(&self, long: u64) -> Vec<(u64, u64)> {
        match self.len.filter(|_| self.many()) {
            Some(len) => cut(long, len, LEAST),
            None => vec![(0, long)],
        }
    }
    /// Whether at least one round is complete and another one begun.
    pub fn over(&self, long: u64) -> bool {
        self.many() && self.len.is_some_and(|len| long > len)
    }
    pub fn mark(&self, k: usize) -> u8 {
        self.marks.get(k).copied().unwrap_or(0)
    }
    /// The round that plays on, and where it lies.
    pub fn plays(&self, long: u64, plan: Plays) -> (usize, (u64, u64)) {
        let cuts = self.cuts(long);
        let whole = cuts.iter().filter(|c| c.1 == cuts[0].1).count();
        let marks: Vec<u8> = (0..whole).map(|k| self.mark(k)).collect();
        let k = plan.choose(&marks);
        (k, cuts[k])
    }
    /// What the status line says as it begins.
    pub fn says(&self, open: bool) -> String {
        let how = match (open, self.set.count()) {
            (true, _) => say("press the slot to end the first round, and again to end the last").into(),
            (_, None) => say("press the slot again to end with the round that runs").into(),
            (_, Some(_)) => told!("{set}, each a take", set = self.set.name()),
        };
        told!("Recording from the next launch point • {how}", how)
    }
}

impl Studio {
    /// How often these slots go round, from the settings and from the room for
    /// more takes.
    pub(super) fn take_round(&self, items: &[Item]) -> Result<Round> {
        let s = &self.now.session;
        let have = items.iter().map(|i| {
            let c = s.tracks[i.track].lane.slot(i.slot);
            room(c.and_then(|c| c.takes.as_deref()), c.is_some())
        });
        let most = have.min().unwrap_or(1);
        ensure!(
            most > 0,
            "A clip keeps up to {what} takes. Remove some first",
            what = session::takes::MAX_TAKES
        );
        Ok(Round {
            set: s.launcher.rounds,
            most,
            ..Round::default()
        })
    }
    /// Why no take can be marked now.
    pub(in crate::studio) fn mark_refusal(&self) -> Option<&'static str> {
        if let Some(t) = &self.live.take {
            return (self.live.now < t.start).then_some("The recording has not begun yet");
        }
        let (i, j) = (self.now.track, self.live.slot);
        match self.now.session.takes(i, Place::Slot(j)) {
            _ if self.live.head => Some("Choose a slot first"),
            Err(_) => Some("Record into this slot first"),
            Ok(t) => t
                .whole()
                .is_none()
                .then_some("A comp of several takes plays. Choose one in the take lanes"),
        }
    }
    /// Say how good the round is that is being recorded, or the take that plays
    /// in the chosen slot. Past the best mark there is none again.
    pub(in crate::studio) fn take_mark(&mut self, d: i32) -> Result<()> {
        if let Some(why) = self.mark_refusal() {
            bail!(why);
        }
        let turn = |m: u8| (m as i32 + d).rem_euclid(MARKS as i32 + 1) as u8;
        let now = self.live.now;
        if let Some(take) = &mut self.live.take {
            let k = take.round.running(now - take.start);
            if take.round.marks.len() <= k {
                take.round.marks.resize(k + 1, 0);
            }
            let m = &mut take.round.marks[k];
            *m = turn(*m);
            self.status = said!("Round {number}: {marks_text}", number = k + 1, marks_text = marks_text(*m));
            return Ok(());
        }
        let (i, j) = (self.now.track, self.live.slot);
        let t = self.now.session.takes(i, Place::Slot(j))?;
        let k = t.whole().context("Choose one of the takes")?;
        self.mark_at(i, Place::Slot(j), k, turn(t.takes[k].mark))
    }
    /// One undoable mark on a take of a clip or slot.
    pub(in crate::studio) fn mark_at(
        &mut self,
        i: usize,
        p: Place,
        k: usize,
        mark: u8,
    ) -> Result<()> {
        let t = self.now.session.takes(i, p)?;
        let name = t.takes.get(k).context("Choose one of the takes")?.name.clone();
        let text = told!("{name}: {marks_text}", name, marks_text = marks_text(mark));
        let change = |s: &mut Session| s.mark_take(i, p, k, mark);
        match p {
            Place::Slot(_) => self.grid_change(&text, change),
            Place::Clip(_) => {
                self.arrange_change("Mark a take", change)?;
                self.status = text.into();
                Ok(())
            }
        }
    }
    /// The take with the best mark plays throughout the chosen slot.
    pub(in crate::studio) fn take_best(&mut self) -> Result<()> {
        let (i, j) = (self.now.track, self.live.slot);
        ensure!(!self.live.head, "Choose a slot first");
        let t = self.now.session.takes(i, Place::Slot(j))?;
        let k = t.best().context("No take of this slot has a mark yet")?;
        ensure!(t.whole() != Some(k), "The best take is playing already");
        let name = t.takes[k].name.clone();
        self.grid_change(&told!("{name} plays in this slot", name), |s| {
            s.edit_takes(i, Place::Slot(j), |t| {
                t.choose(0, t.len, Some(k))?;
                Ok(vec![(0, t.len)])
            })
        })
    }
}
/// A mark in words.
pub(in crate::studio) fn marks_text(n: u8) -> String {
    match n {
        0 => say("no mark").into(),
        1 => say("1 mark").into(),
        n => told!("{n} marks", n),
    }
}
/// The same on a key: a dot for each.
pub(in crate::studio) fn marks_short(n: u8) -> String {
    match n {
        0 => say("None").into(),
        n => told!("{n} of {MARKS}", n, MARKS),
    }
}
impl Round {
    /// The round that a mark is for. Whoever presses just after a round has
    /// ended means the one that is over.
    fn running(&self, age: u64) -> usize {
        let Some(len) = self.len.filter(|_| self.many()) else {
            return 0;
        };
        let late = (len / 8).min(RATE as u64 / 2);
        (age.saturating_sub(late) / len) as usize
    }
}
impl Take {
    /// The mark of the round that one would be for now.
    pub fn mark_at(&self, now: u64) -> Option<u8> {
        let age = now.checked_sub(self.start)?;
        Some(self.round.mark(self.round.running(age)))
    }
    /// The round that is being recorded, counted from one, how many there will
    /// be, and how much of it is over. None while it is only one.
    pub fn turn(&self, now: u64) -> Option<(u64, Option<u64>, f64)> {
        let age = now.checked_sub(self.start)?;
        let len = self.round.len.filter(|_| self.round.many())?;
        let of = self.end.map(|e| (e - self.start).div_ceil(len));
        // Until somebody stops it, their number says nothing.
        let of = of.filter(|n| self.round.set.count().is_some() || *n < self.round.count());
        let k = age / len;
        let k = of.map_or(k, |n| k.min(n - 1));
        let part = (age - k * len) as f64 / len as f64;
        Some((k + 1, of, part.min(1.)))
    }
}
