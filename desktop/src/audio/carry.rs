// SPDX-License-Identifier: GPL-3.0-or-later
//! What plays, by what the thread that plays has told, for whoever makes
//! something that goes on with it: a graph or a bank of slots that takes over
//! in the middle of stretched sound has to be ready for that place.
use super::{
    deck::{At, Launch},
    performance::{Bank, Feedback},
    *,
};
use session::launcher::Motion;
use std::{collections::BTreeMap, time::Instant};

/// How long an edit may take to get ready. What is not done by then is made
/// while it plays. Without optimization everything takes many times as long.
const PATIENCE: Duration = Duration::from_millis(if cfg!(debug_assertions) { 400 } else { 40 });
/// Until when a graph may take to get ready.
fn patience() -> Instant {
    // Where a test compares stretched sound to the bit, nothing may stand in for
    // it, however busy the machine is.
    #[cfg(test)]
    if crate::session::stretch::Hold::on() {
        return Instant::now() + Duration::from_secs(20);
    }
    Instant::now() + PATIENCE
}

/// The last transition of every track and row with automation.
pub(super) type Heard = BTreeMap<usize, Launch>;
impl Feedback {
    /// The same as of a performance frame.
    pub fn playing(&self, frame: u64) -> Heard {
        let mut all = self.last.borrow().clone();
        for e in self.waiting().iter().filter(|e| e.frame <= frame) {
            all.insert(e.track, e.clone());
        }
        all
    }
}
impl Launch {
    /// How far its clip has got by a performance frame, unless it is over.
    pub fn reached(&self, frame: u64) -> Option<At> {
        let motion = Motion::new(self.clip.as_ref()?, self.bpm, self.rate);
        let at = deck::reached(&motion, self.turn(), frame.saturating_sub(self.frame))?;
        Some(At {
            first: self.first,
            ..at
        })
    }
}
impl Playback {
    /// Have a graph ready that takes over about now.
    pub(super) fn prepare_graph(&self, next: &mut Graph) -> Result<()> {
        let now = self.board.horizon();
        let heard = self.feedback.playing(now);
        let until = patience();
        for (i, s) in next.sources.iter_mut().enumerate() {
            let place = self.place(heard.get(&i), now);
            s.prepare(place, until)?;
        }
        Ok(())
    }
    /// The same for the slots of one track.
    pub(super) fn prepare_bank(&self, track: usize, bank: &mut Bank) -> Result<()> {
        bank.play_live(&self.haste)?;
        let now = self.board.horizon();
        let heard = self.feedback.playing(now);
        let place = self.place(heard.get(&track), now);
        bank.prepare(place, patience())
    }
    /// For the engine, by what was told in frames of the project.
    fn place(&self, last: Option<&Launch>, now: u64) -> Option<Place> {
        let own = |at| self.own.long(at);
        match last {
            Some(e) if e.stop => None,
            Some(e) if e.slot.is_some() => Some(Place::Slot(e.slot?, own(e.reached(now)?.pos))),
            _ => Some(Place::Timeline(own(match self.lap() {
                Some(lap) => lap.timeline(now),
                None => now,
            }))),
        }
    }
}
/// What a playback that takes over goes on with, and where it was. All of it
/// counts as the project does.
pub struct Carried {
    /// What each track and row played last, and what waits.
    on: Heard,
    waiting: Vec<Launch>,
    scene: Option<(usize, u64)>,
    map: Vec<session::Section>,
    lap: Option<session::launcher::Lap>,
    at: u64,
    known: u64,
}
impl Playback {
    /// All that was launched and goes on once this one is at a performance
    /// frame, or None if there is nothing. It goes on `slip` beats further than
    /// where it has got to.
    pub(super) fn carried(&self, count: f64, slip: f64) -> Option<Carried> {
        let place = count.max(0.) as u64;
        let place = self.lap().map_or(place, |lap| lap.timeline(place));
        let bpm = session::tempo::at(&self.sections, place).bpm_at(place);
        let slip = slip * 60. / bpm.f64() * Rate::FILE.f64();
        let at = (count + slip).max(0.).round() as u64;
        let on: Heard = self.feedback.playing(at);
        let waiting: Vec<_> = {
            let all = self.feedback.waiting();
            all.iter().filter(|e| e.frame > at).cloned().collect()
        };
        let plays = |e: &Launch| e.slot.is_some() || e.stop;
        (on.values().any(plays) || !waiting.is_empty()).then(|| Carried {
            on,
            waiting,
            scene: self.board.scene(),
            map: self.sections.to_vec(),
            lap: self.lap(),
            at,
            known: self.board.horizon(),
        })
    }
}
impl Graph {
    /// Go on with them from the first frame on.
    pub(super) fn carry_on(&mut self, c: &Carried, tx: &live::report::Report) {
        let old = deck::Before {
            map: &c.map,
            lap: c.lap,
            at: c.at,
            known: c.known,
        };
        if let (Some(scene), Some(first)) = (c.scene, self.sources.first()) {
            self.scenes.resume(scene, &old, &first.deck, tx);
        }
        let on = c.on.values().map(|e| (e, false));
        for (e, waits) in on.chain(c.waiting.iter().map(|e| (e, true))) {
            let go = |d: &mut deck::Deck| match waits {
                true => d.resume_waiting(e, &old),
                false => d.resume(e, &old),
            };
            let mut rows = self.movers.iter_mut();
            if let Some(m) = rows.find(|m| m.rail.number() == e.track) {
                m.deck.report = Some(tx.clone());
                go(&mut m.deck);
                continue;
            }
            let Some(s) = self.sources.get_mut(e.track) else {
                continue;
            };
            if s.away && s.scout.is_none() {
                continue;
            }
            // The other part tells what its tracks do.
            s.deck.report = Some(tx.clone()).filter(|_| !s.away);
            s.all(&mut |s| go(&mut s.deck));
            self.copies(e.track, &mut |s| go(&mut s.deck));
        }
    }
}
/// Where a track has got to.
#[derive(Clone, Copy)]
pub(super) enum Place {
    /// A slot, and the frame in its clip.
    Slot(usize, u64),
    Timeline(u64),
}
impl Source {
    pub(super) fn prepare(&mut self, place: Option<Place>, until: Instant) -> Result<()> {
        let Some(place) = place else { return Ok(()) };
        self.deck
            .prepare(place, &self.clips, &mut self.reel, until)?;
        let mut inner = self.inner();
        inner.try_for_each(|c| c.source.prepare(Some(place), until))
    }
}

#[cfg(test)]
#[path = "carry_tests.rs"]
mod tests;
