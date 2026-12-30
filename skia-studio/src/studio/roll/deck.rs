// SPDX-License-Identifier: GPL-3.0-or-later
//! Notes of several clips on one roll. Each note carries the number of its
//! clip, so that it stays there whatever a tool does to it.
//!
//! Drums have lanes of their own above the keys, one for each pad, where there
//! are notes of other tracks as well. A hit there has the number of its lane,
//! counted on from the highest key, instead of a key. So whatever works on keys
//! works on lanes. Up and down moves notes over keys and hits over the pads of
//! their track, whichever the pointer holds. The others stay on their rows.
use super::*;
use crate::session::notefx::Operators;
use std::collections::{BTreeMap, HashSet};

/// The number of the first lane, right after the last key.
pub const LANES: u8 = 128;
/// Lanes at most.
pub const MOST_LANES: usize = 96;

/// One drum of a track.
#[derive(Clone, Debug, PartialEq)]
pub struct Lane {
    pub track: usize,
    pub key: u8,
    pub name: String,
}
/// A clip on the roll.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Card {
    pub track: usize,
    pub clip: usize,
    /// Its notes can be edited.
    pub open: bool,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Deck {
    /// The clips by their numbers less one. Empty in a roll that shows only one
    /// clip or one track. The notes there have no number.
    pub cards: Vec<Card>,
    /// The number of the clip that gets new notes.
    pub own: u16,
    /// From the lowest row up.
    pub lanes: Vec<Lane>,
    /// There are only drums, and no keys to show.
    pub drums: bool,
}
impl Deck {
    pub fn card(&self, layer: u16) -> Option<&Card> {
        self.cards.get(usize::from(layer).checked_sub(1)?)
    }
    fn open(&self, layer: u16) -> Option<usize> {
        self.card(layer).filter(|c| c.open).map(|c| c.track)
    }
    pub fn lane(&self, key: u8) -> Option<&Lane> {
        self.lanes.get(usize::from(key.checked_sub(LANES)?))
    }
    /// The row for a key of a track.
    pub fn laid(&self, track: usize, key: u8) -> u8 {
        let mut lanes = self.lanes.iter();
        let found = lanes.position(|l| l.track == track && l.key == key);
        found.map_or(key, |i| LANES + i as u8)
    }
    /// The key that a row stands for on its track.
    pub fn real(&self, key: u8) -> u8 {
        self.lane(key).map_or(key.min(LANES - 1), |l| l.key)
    }
}
/// Order of notes on the roll. Two clips may have the same note.
pub fn order(n: &Note) -> (u32, u8, u16) {
    (n.tick, n.key, n.ops.layer)
}
/// Whether a row belongs to a drum.
pub fn is_hit(n: &Note) -> bool {
    n.key >= LANES
}
/// Notes as they are kept in their clip.
pub fn plain(n: &Note, deck: &Deck) -> Note {
    let mut n = *n;
    n.key = deck.real(n.key);
    n.ops.layer = 0;
    n
}
/// What tells a note from the others whatever numbers the clips have now.
type Mark = (u32, u8, Option<(usize, usize)>);

impl Roll {
    pub fn deck(&self) -> &Deck {
        &self.deck
    }
    /// The name of a row: a drum, or a key as it is called at a tick.
    pub fn row_name(&self, key: u8, tick: u32) -> String {
        match self.deck.lane(key) {
            Some(l) => l.name.clone(),
            None => crate::session::key::note_name(key, self.key_at(tick)),
        }
    }
    /// The lane that is heard now.
    pub fn lane_sounding(&self) -> Option<u8> {
        self.at_hand().filter(|k| *k >= LANES)
    }
    pub fn layered(&self) -> bool {
        !self.deck.cards.is_empty()
    }
    /// Notes at most.
    pub(super) fn most(&self) -> usize {
        MAX_NOTES * self.deck.cards.len().max(1)
    }
    /// The clip that a place on the roll belongs to. That is the active one if
    /// it has this row, and the first with it otherwise.
    fn spot(&self, key: u8) -> Option<u16> {
        let deck = &self.deck;
        let fits = |t: usize| match deck.lane(key) {
            Some(l) => l.track == t,
            None => !deck.lanes.iter().any(|l| l.track == t),
        };
        // Nothing is drawn while the active clip is locked.
        deck.open(deck.own)?;
        let all = 1..=deck.cards.len() as u16;
        let mut all = [deck.own].into_iter().chain(all);
        all.find(|l| deck.open(*l).is_some_and(fits))
    }
    /// What a new note on a row begins with.
    pub(super) fn blank(&self, key: u8) -> Result<Operators> {
        let mut ops = Operators::default();
        if self.layered() {
            let layer = self.spot(key);
            ops.layer = layer.context("The active layer is locked or hidden")?;
        }
        Ok(ops)
    }
    /// Whether notes from elsewhere can go to the active clip.
    pub(super) fn open(&self) -> Result<()> {
        let closed = self.layered() && self.deck.open(self.deck.own).is_none();
        ensure!(!closed, "The active layer is locked or hidden");
        Ok(())
    }
    /// Notes that come from elsewhere go to the active clip, and hits to their
    /// lanes there.
    pub(super) fn number(&self, all: &mut [(Note, bool)]) {
        let Some(own) = self.deck.card(self.deck.own) else {
            return;
        };
        for (n, _) in all.iter_mut().filter(|n| n.0.ops.layer == 0) {
            n.ops.layer = self.deck.own;
            n.key = self.deck.laid(own.track, n.key);
        }
    }
    /// The row that a played key has on the active clip.
    pub(super) fn row_of(&self, key: u8) -> u8 {
        let own = self.deck.card(self.deck.own);
        own.map_or(key, |c| self.deck.laid(c.track, key))
    }
    /// The key of a note after a move up or down: over keys, or over lanes if
    /// `hits` go. The others stay.
    pub(super) fn raised(&self, n: &Note, steps: i32, keys: i32, hits: bool) -> u8 {
        if is_hit(n) != hits {
            return n.key;
        }
        if !hits {
            return self.carried(n, steps, keys);
        }
        let (low, high) = self.headroom(n, true);
        (i32::from(n.key) + (steps + keys).clamp(-low, high)) as u8
    }
    /// Rows below and above a note that it can move over.
    pub(super) fn headroom(&self, n: &Note, hits: bool) -> (i32, i32) {
        if is_hit(n) != hits {
            return (i32::from(u8::MAX), i32::from(u8::MAX));
        }
        if !hits {
            return (n.key.into(), 127 - i32::from(n.key));
        }
        let i = usize::from(n.key - LANES);
        let Some(own) = self.deck.lanes.get(i) else {
            return (0, 0);
        };
        let mine = |l: &&Lane| l.track == own.track;
        let below = self.deck.lanes[..i].iter().rev().take_while(mine).count();
        let above = self.deck.lanes[i + 1..].iter().take_while(mine).count();
        (below as i32, above as i32)
    }
    /// Whether the selection has hits only, so that keys move those.
    pub(super) fn only_hits(&self) -> bool {
        let mut picked = self
            .notes
            .iter()
            .zip(&self.picked)
            .filter(|n| *n.1)
            .peekable();
        picked.peek().is_some() && picked.all(|n| is_hit(n.0))
    }
    /// Some notes, those of each clip on their own, for tools that look at what
    /// comes before or after.
    pub(super) fn by_clip(&self, of: &[usize]) -> Vec<Vec<usize>> {
        let mut out: BTreeMap<u16, Vec<usize>> = Default::default();
        for i in of {
            out.entry(self.notes[*i].ops.layer).or_default().push(*i);
        }
        out.into_values().collect()
    }
    /// The clip whose note was chosen last, if that is not the active one.
    pub fn take_wanted(&mut self) -> Option<u16> {
        self.wanted.take().filter(|w| *w != self.deck.own && *w > 0)
    }
    fn mark(&self, n: &Note) -> Mark {
        let card = self.deck.card(n.ops.layer);
        (
            n.tick,
            self.deck.real(n.key),
            card.map(|c| (c.track, c.clip)),
        )
    }
    /// Take other clips, rows or another active clip. What is on the roll until
    /// it is loaded again goes to its new rows.
    pub fn set_deck(&mut self, deck: Deck) {
        if deck == self.deck {
            return;
        }
        let (old, here) = (std::mem::replace(&mut self.deck, deck), self.cursor.1);
        let track = |d: &Deck, layer: u16| d.card(layer).map(|c| c.track);
        let moved = |deck: &Deck, key: u8, layer: u16| {
            let own = old.lane(key).map(|l| l.track).or(track(&old, layer));
            own.map_or(old.real(key), |t| deck.laid(t, old.real(key)))
        };
        if old.lanes != self.deck.lanes || old.cards != self.deck.cards {
            self.held = None;
            self.hover = None;
            let mut all: Vec<(Note, bool)> = vec![];
            for (n, on) in self.notes.iter().zip(&self.picked) {
                let mut n = *n;
                n.key = moved(&self.deck, n.key, n.ops.layer);
                let card = old.card(n.ops.layer).map(|c| (c.track, c.clip));
                let mut cards = self.deck.cards.iter();
                let now = cards.position(|c| Some((c.track, c.clip)) == card);
                n.ops.layer = now.map_or(0, |i| i as u16 + 1);
                all.push((n, *on));
            }
            all.sort_by_key(|n| order(&n.0));
            (self.notes, self.picked) = all.into_iter().unzip();
            self.cursor.1 = moved(&self.deck, here, old.own);
        }
        self.refold();
    }
    /// The selection, to find it again when the clips on the roll change.
    pub fn selection(&self) -> HashSet<Mark> {
        let picked = self.notes.iter().zip(&self.picked).filter(|n| *n.1);
        picked.map(|n| self.mark(n.0)).collect()
    }
    pub fn select_again(&mut self, wanted: &HashSet<Mark>) {
        let picked = self.notes.iter().map(|n| wanted.contains(&self.mark(n)));
        self.picked = picked.collect();
    }
    /// A copy of notes for a roll that may show other clips.
    pub(super) fn copied(&self) -> Vec<Note> {
        let (copy, deck) = &self.clipboard;
        let same = deck.cards == self.deck.cards && deck.lanes == self.deck.lanes;
        match same {
            true => copy.clone(),
            false => copy.iter().map(|n| plain(n, deck)).collect(),
        }
    }
    /// Look at some ticks, with a little room on both sides.
    pub fn show_ticks(&mut self, from: f64, to: f64) {
        let len = (to - from).max(1.);
        self.span = (len * 1.04).clamp(MIN_SPAN, self.longest());
        self.start = from - (self.span - len) / 2.;
        self.follow = false;
        self.clamp();
    }
}
