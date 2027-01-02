// SPDX-License-Identifier: GPL-3.0-or-later
//! How launches are made: from where a clip starts, the first way or the second
//! one, what is done once it is let go, and how a clip stays in step with the
//! song.
use super::*;
use session::launcher::{manner::LEAST, step, Manner, Release};

/// What a track plays apart from how far it has got: a slot, silence with
/// `stop`, or else the arrangement.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Before {
    pub slot: Option<usize>,
    pub stop: bool,
}
/// How far a clip had got when it stopped last, and after how many rounds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Left {
    pub pos: u64,
    pub cycle: u32,
}
/// The slots of a track with what the engine remembers of each. Whoever makes
/// one makes room for that, so that the engine asks for no memory.
#[derive(Clone, Default)]
pub struct Slots {
    clips: Vec<Option<Arc<Clip>>>,
    left: Vec<Option<Left>>,
}
impl std::ops::Deref for Slots {
    type Target = [Option<Arc<Clip>>];
    fn deref(&self) -> &Self::Target {
        &self.clips
    }
}
impl From<Vec<Option<Arc<Clip>>>> for Slots {
    fn from(clips: Vec<Option<Arc<Clip>>>) -> Self {
        let left = vec![None; clips.len()];
        Self { clips, left }
    }
}
impl FromIterator<Option<Arc<Clip>>> for Slots {
    fn from_iter<T: IntoIterator<Item = Option<Arc<Clip>>>>(all: T) -> Self {
        all.into_iter().collect::<Vec<_>>().into()
    }
}

impl Deck {
    /// How a clip is launched here, the first way or the second.
    pub(super) fn manner(&self, cue: &session::launcher::Cue, second: bool) -> Manner {
        self.habits.manner(cue, second, self.quantum)
    }
    /// Quantization of a launch, or of leaving what plays now.
    pub fn quantum_by(&self, slot: Option<usize>, second: bool) -> Quantum {
        let clip = match (slot, &self.state) {
            (Some(j), _) => self.slot(j),
            (None, State::Playing(v)) => Some(&v.clip),
            _ => None,
        };
        clip.map_or(self.quantum, |c| self.manner(c.cue(), second).quantum)
    }
    /// How far a clip had got when it stopped, as it was heard before this
    /// playback.
    pub fn put_place(&mut self, slot: usize, left: Left) {
        if let Some(x) = self.bank.left.get_mut(slot) {
            *x = Some(left);
        }
    }
    /// The clip that plays ends at a frame. One that is over starts anew.
    pub(super) fn keep_place(&mut self, frame: u64) {
        let State::Playing(v) = &self.state else { return };
        let left = v.position(frame).map(|at| Left {
            pos: at.pos,
            cycle: at.cycle,
        });
        if let Some(x) = self.bank.left.get_mut(v.slot) {
            *x = left;
        }
    }
    /// Take over what was remembered of other slots, where their clips still
    /// play the same material.
    pub(super) fn remember(&mut self, old: &Slots) {
        for (k, left) in old.left.iter().enumerate() {
            let (Some(left), Some(clip)) = (left, &old[k]) else {
                continue;
            };
            let j = self.home(old, k, clip);
            let same = self.slot(j).is_some_and(|c| (c.offset, c.audio) == (clip.offset, clip.audio));
            if same {
                self.put_place(j, *left);
            }
        }
    }
    /// Say where the clip of a launch starts. `replaced` is how far the one
    /// before it has got by then.
    pub(super) fn aim(&self, e: &mut Launch, start: Start, replaced: Option<At>) {
        let Some(c) = e.clip.clone() else { return };
        let at = self.timeline(e.frame);
        e.bpm = tempo::at(&self.sections, at).bpm_at(at);
        let motion = Motion::new(&c, e.bpm, self.rate);
        (e.start, e.from, e.open) = (start, motion.entry(), motion.entry());
        (e.cycle, e.first, e.joins) = (0, e.frame, false);
        match start {
            Start::Beginning => {}
            Start::Legato => {
                if let Some(at) = replaced {
                    e.join(&motion, at);
                }
            }
            Start::Stopped => match &self.state {
                // It has not stopped, so it just plays on.
                State::Playing(v) if Some(v.slot) == e.slot => {
                    if let Some(at) = v.position(e.frame) {
                        e.join(&motion, at);
                    }
                }
                _ => {
                    let left = e.slot.and_then(|j| *self.bank.left.get(j)?);
                    if let Some(left) = left {
                        e.from = motion.adopt(left.pos);
                        e.open = motion.open(e.from, left.cycle);
                        e.cycle = left.cycle;
                    }
                }
            },
            Start::Step => {
                let spot = step::spot(&self.road, &c, e.bpm, e.frame);
                (e.from, e.first, e.bpm) = (spot.from, spot.first, spot.bpm);
                // Launched again where it is already, it just plays on, with the
                // notes that are down.
                if let State::Playing(v) = &self.state {
                    let motion = Motion::new(&c, e.bpm, self.rate);
                    let there = reached(&motion, e.turn(), 0).map(|x| x.pos);
                    let here = v.position(e.frame).map(|x| x.pos);
                    e.joins = Some(v.slot) == e.slot
                        && (v.first, v.bpm) == (e.first, e.bpm)
                        && here.is_some()
                        && here == there;
                }
            }
        }
    }
    /// What waits for its launch point, with the slots as they are now.
    pub(super) fn renewed(&self, e: &Launch, slot: usize) -> Launch {
        let at = self.position(e.frame);
        let mut new = self.event_by(Some(slot), false, e.frame, at, e.second);
        if e.sought {
            new.seek(e.from);
        }
        (new.gone, new.back) = (e.gone, e.back);
        if e.back {
            new.under = e.under;
        }
        new
    }
    /// What a launch of `slot` at a frame takes the place of, and what that did.
    pub(super) fn under(&self, slot: Option<usize>, frame: u64) -> [Before; 2] {
        let waits = self.pending.iter().rev().find(|e| e.frame < frame && !e.next);
        let (now, under) = match (waits, &self.state) {
            (Some(e), _) => (Before { slot: e.slot, stop: e.stop }, e.under),
            (None, State::Arrangement) => Default::default(),
            (None, State::Stopped) => (Before { slot: None, stop: true }, Default::default()),
            (None, State::Playing(v)) => {
                // One that is over is as good as silence.
                let slot = v.position(frame).map(|_| v.slot);
                let stop = slot.is_none();
                (Before { slot, stop }, v.under)
            }
        };
        let again = match &self.state {
            State::Playing(v) if waits.is_none() => slot == Some(v.slot),
            _ => slot.is_some() && slot == now.slot,
        };
        match again {
            // Launched twice, it still took the place of the same one.
            true => under,
            false => [now, under[0]],
        }
    }

    /// Whether a slot was launched the second way, while it is the one that
    /// plays once everything has happened.
    pub fn held_by(&self, slot: usize) -> Option<bool> {
        if self.destined() != Some(slot) {
            return None;
        }
        match (self.pending.back(), &self.state) {
            (Some(e), _) => Some(e.second),
            (None, State::Playing(v)) => Some(v.second),
            _ => None,
        }
    }
    /// How such a slot was launched.
    pub fn holding(&self, slot: usize) -> Option<Manner> {
        let second = self.held_by(slot)?;
        Some(self.manner(self.slot(slot)?.cue(), second))
    }
    /// A slot was let go, at a time when everything before frame `after` may
    /// have been decided. Before its clip has begun this waits for it.
    pub fn let_go(&mut self, slot: usize, after: u64) {
        if self.destined() != Some(slot) {
            return;
        }
        match self.pending.back_mut() {
            Some(e) => {
                e.gone = Some(after);
                let e = e.clone();
                self.tell(&e);
            }
            None => self.release(after),
        }
    }
    /// The first launch point at which something may follow the clip that plays
    /// now that it was let go: not before the least time is over for which each
    /// clip is heard.
    fn after_least(&self, began: u64, after: u64, q: Quantum) -> u64 {
        let least = self.road.gauge.own(self.road.told(began) + LEAST);
        match q {
            Quantum::Off => after.max(least),
            q if least > after => self.boundary(least - 1, q),
            q => self.boundary(after, q),
        }
    }
    /// Do what the clip that plays has in store for being let go, unless
    /// something else comes after it already.
    pub(super) fn release(&mut self, after: u64) {
        let State::Playing(v) = &self.state else { return };
        if !self.pending.is_empty() {
            return;
        }
        let m = self.manner(v.clip.cue(), v.second);
        let frame = self.after_least(v.began, after, m.quantum);
        if self.lap.is_none() && frame >= self.rate.most() {
            return;
        }
        let e = match m.release {
            Release::Nothing => return,
            Release::Stop => self.event(None, true, frame, None),
            Release::Back => {
                let [to, under] = v.under;
                let there = to.slot.is_none_or(|j| self.slot(j).is_some());
                let stop = to.stop || !there;
                let slot = to.slot.filter(|_| there);
                let at = self.position(frame);
                Launch {
                    back: true,
                    under: [under; 2],
                    ..self.event(slot, stop, frame, at)
                }
            }
            Release::Next if v.clip.cue().next.is_none() && self.follow == 0 => return,
            Release::Next => Launch {
                next: true,
                ..self.event(None, false, frame, None)
            },
        };
        self.tell(&e);
        self.pending.push_back(e);
    }
    /// The next action of a clip that was let go.
    pub(super) fn go_on(&mut self, e: Launch) -> bool {
        let at = e.frame;
        let Some((slot, stop)) = self.successor() else {
            // It lets the clip go on, which counts from here.
            self.tell(&Launch { void: true, ..e });
            self.wait_on(at);
            self.freshen(at);
            return false;
        };
        let new = self.event(slot, stop, at, self.position(at));
        self.tell(&new);
        self.enter(new, at)
    }
    /// The next action came by itself before the one of letting go.
    pub(super) fn forget_next(&mut self, at: u64) {
        while self.pending.back().is_some_and(|e| e.next) {
            self.drop_last(Some(at));
        }
    }

    /// Where it has to be looked at next whether a clip is in step.
    pub(super) fn align(&self, v: &Voice, at: u64) -> Option<u64> {
        (v.start == Start::Step).then(|| step::next(&self.road, &v.clip, v.bpm, at))?
    }
    /// A clip that plays in step is not where it should be at a frame. It goes
    /// on from there, and counts its rounds as if nothing had happened.
    pub(super) fn out_of_step(&mut self, at: u64) -> Option<Launch> {
        let State::Playing(v) = &self.state else {
            return None;
        };
        v.align.filter(|a| *a <= at)?;
        let mut e = self.event(Some(v.slot), false, at, None);
        self.aim(&mut e, Start::Step, None);
        let near = self.rate.long(step::NEAR);
        let clip = e.clip.as_ref()?;
        let motion = Motion::new(clip, e.bpm, self.rate);
        let there = motion.at(e.from, 0).map(|s| s.pos);
        let here = v.motion.at(v.from, at.saturating_sub(v.at)).map(|s| s.pos);
        let right = match (here, there) {
            (Some(a), Some(b)) => {
                let (from, to) = clip.loop_range();
                let off = a.abs_diff(b);
                let round = to - from;
                let both = clip.cue().looped && a.min(b) >= from;
                off <= near || both && round.saturating_sub(off) <= near
            }
            (a, b) => a == b,
        };
        if right {
            let align = self.align(v, at);
            if let State::Playing(v) = &mut self.state {
                v.align = align;
            }
            return None;
        }
        let count = v.wait().count(v.clip.cue(), &v.motion, v.due, at);
        (e.second, e.under) = (v.second, v.under);
        e.on = Some(On {
            before: count.round - 1,
            due: v.due,
        });
        Some(e)
    }
}
