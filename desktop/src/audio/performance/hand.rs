// SPDX-License-Identifier: GPL-3.0-or-later
//! Letting go of what launched a clip, and where clips stopped that were heard
//! before this playback.
use super::{
    deck::{Deck, Left},
    *,
};
use session::launcher::Rail;

/// Where clips were when they stopped: the track or row, the slot, the frame of
/// the clip in the project, and the rounds before that one.
pub type Places = Vec<((usize, usize), (u64, u32))>;

impl Graph {
    pub(super) fn let_go(&mut self, track: usize, slot: usize, tx: &Report) {
        if self.let_go_mover(track, slot, tx) {
            return;
        }
        let after = self.now + self.delay();
        let Some(s) = self.sources.get_mut(track) else {
            return;
        };
        if s.away && s.scout.is_none() {
            return;
        }
        let Some(how) = s.deck.holding(slot).filter(|h| h.held()) else {
            return;
        };
        s.deck.report = Some(tx.clone()).filter(|_| !s.away);
        if !how.gate {
            s.all(&mut |s| s.deck.let_go(slot, after));
            self.copies(track, &mut |s| s.deck.let_go(slot, after));
            return;
        }
        // Let go before it began: it never plays.
        s.all(&mut |s| s.deck.cancel(None));
        self.copies(track, &mut |s| s.deck.cancel(None));
        if let Some(second) = self.sources[track].deck.held_by(slot) {
            self.launch(Some(track), None, (true, second), tx);
        }
    }
    /// Let the slots know where their clips stopped before.
    pub(in crate::audio) fn put_places(&mut self, places: &Places) {
        let rate = self.rate;
        for &((row, slot), (pos, cycle)) in places {
            let pos = rate.long(pos);
            let put = |d: &mut Deck| d.put_place(slot, Left { pos, cycle });
            if Rail::numbered(row).is_some() {
                let mut all = self.movers.iter_mut();
                if let Some(m) = all.find(|m| m.rail.number() == row) {
                    put(&mut m.deck);
                }
                continue;
            }
            if let Some(s) = self.sources.get_mut(row) {
                s.all(&mut |s| put(&mut s.deck));
            }
            self.copies(row, &mut |s| put(&mut s.deck));
        }
    }
}
