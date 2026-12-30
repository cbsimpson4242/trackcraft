// SPDX-License-Identifier: GPL-3.0-or-later
//! A clip that plays from a slot while somebody works on it: it starts again
//! where it is asked to, and what was changed can wait for its next round.
//!
//! A change that waits is kept beside the source and laid under it on the very
//! frame where the round begins, so that what was changed is heard whole or not
//! at all. A launch, a stop or a next action before that brings it forward,
//! because whatever plays from then on is the newest version.
use super::*;

/// A bank that waits for a round of the clip that plays.
pub(in crate::audio) struct Held {
    bank: Box<Bank>,
    /// The performance frame where that round begins.
    at: u64,
    /// The count of transitions when it was put here.
    turns: u64,
}
impl Playback {
    /// Start the clip that plays on a track again, from a frame in it or where
    /// a launch would. Without `now`, that waits for its launch point.
    #[allow(dead_code)] // Classic starts clips anew by launching them.
    pub fn again(&self, track: usize, from: Option<u64>, now: bool) -> Result<()> {
        self.command(Command::Again { track, from, now })
    }
    /// Like `bank`, but what plays goes on as it is until its next round.
    #[allow(dead_code)] // Classic has every edit heard at once.
    pub fn bank_later(
        &self,
        track: usize,
        old: &session::Track,
        new: &session::Track,
        s: &Session,
    ) -> Result<()> {
        let mut bank = Bank::new(track, Some(old), new, s)?;
        bank.later = true;
        self.install(track, new, bank)
    }
}
impl Bank {
    #[cfg(test)]
    pub(in crate::audio) fn wait(&mut self) {
        self.later = true;
    }
    /// Nothing in it has to be there at once.
    fn patient(&self) -> bool {
        self.take.is_none() && self.patch.is_none() && self.inner.iter().all(Self::patient)
    }
    /// It takes the place of another one that was never laid. What that one
    /// did not keep of the sound before is not there now either.
    fn instead(&mut self, old: &Self) {
        self.same &= old.same;
        for (new, old) in self.inner.iter_mut().zip(&old.inner) {
            new.instead(old);
        }
    }
}
impl Graph {
    pub(super) fn again(
        &mut self,
        track: usize,
        from: Option<u64>,
        now: bool,
        tx: &mpsc::Sender<Launch>,
    ) {
        let after = self.now + self.delay();
        let Some(source) = self.sources.get_mut(track) else {
            return;
        };
        let deck = &mut source.deck;
        let Some(slot) = deck.playing() else { return };
        let q = match now {
            true => Quantum::Off,
            false => deck.quantum_of(Some(slot)),
        };
        let frame = deck.boundary(after, q);
        if deck.lap.is_none() && frame >= MAX_FRAMES {
            return;
        }
        deck.report = Some(tx.clone());
        source.all(&mut |s| s.deck.again(from, frame));
        self.copies(track, &mut |s| s.deck.again(from, frame));
    }
}
impl Source {
    /// Keep a bank until the clip that plays begins its next round. One that
    /// has nothing to wait for comes back.
    pub(super) fn hold(&mut self, mut bank: Bank) -> Option<Bank> {
        let live = |n: &Option<notes::Notes>| n.as_ref().map(notes::Notes::live);
        if let Some(old) = &self.held {
            bank.instead(&old.bank);
        }
        let waits = bank.patient() && live(&self.notes) == live(&bank.notes);
        let at = self.deck.next_round(&bank.slots).filter(|_| waits);
        let Some(at) = at else {
            self.held = None;
            return Some(bank);
        };
        // Chains inside read at a time of their own.
        for (c, b) in self.inner().zip(std::mem::take(&mut bank.inner)) {
            if let Some(b) = c.source.hold(b) {
                c.source.renew(b);
            }
        }
        // The clip goes on as it is, and all other slots are new already.
        self.deck.restock(&bank.slots, bank.follow);
        self.held = Some(Held {
            bank: Box::new(bank),
            at,
            turns: self.deck.turns,
        });
        None
    }
    /// Lay the bank that waits under what plays, if this is the frame for it.
    /// Returns how far there is nothing to do after that, `limit` at most.
    pub(super) fn held_until(&mut self, now: u64, limit: u64) -> u64 {
        let Some(held) = &self.held else { return limit };
        if self.deck.decided(now) {
            // Another graph reads this for the second time.
            return limit;
        }
        let turned = held.turns != self.deck.turns;
        let next = self.deck.next_turn().map_or(held.at, |at| at.min(held.at));
        if next > now && !turned {
            return limit.min(next);
        }
        // What happens on this frame anyway comes first. Frames that were
        // never read are no beginning of a round either.
        let turns = self.deck.next_turn().is_some_and(|at| at <= now);
        let fresh = held.at == now && !turned && !turns;
        if let Some(held) = self.held.take() {
            self.deck.waited = Some(fresh);
            self.renew(*held.bank);
            self.deck.waited = None;
            if let Some(notes) = &mut self.notes {
                notes.settle(now);
                if fresh {
                    notes.transition(now, notes::Next::New);
                }
            }
        }
        limit
    }
}
