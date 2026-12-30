// SPDX-License-Identifier: GPL-3.0-or-later
//! Clips of notes as things of their own.
//!
//! A track keeps all of its notes on one tape, its `Sequence`, whose ticks say
//! nothing about the timeline. What a clip plays is a `Phrase`: a stretch of
//! whole bars of that tape with nobody else's notes in it. The clip looks at
//! its phrase through a `View`, which says which phrase that is, what of it
//! repeats, and whether the clip shares it on purpose. Clips in the arrangement
//! and in slots are the same thing. A slot has launch settings besides, and
//! those travel along when the clip visits the arrangement.
//!
//! A phrase may have several clips. Those with the same `link` are linked: an
//! edit in one is an edit in all. The others only save room. The first edit of
//! such a clip gives it, and those linked to it, a phrase of their own. So
//! copies are independent, cost nothing until they differ, and are rendered
//! and stored once.
//!
//! Frames of a clip's source count on through its repeats as if these had been
//! written out. Moves, trims, splits, fades, envelopes and tempo curves work on
//! a looped clip as on any other. Only whoever plays it needs to know what
//! sounds there, and asks `Track::laid`, which gives plain stretches of the
//! tape: repeats one after another, and overlaps settled. That and
//! `Track::notes_of` are the only two places that know how a clip goes through
//! its phrase.
//!
//! Tracks of older projects have none of this. `Track::adopt` gives it to them
//! with the first edit, without moving or changing a note.
#![allow(dead_code)] // Classic plays clips of notes but does not edit them.
use super::{
    flow::{Axis, Flow},
    sequence::is_false,
    *,
};
use crate::audio::automation as auto;

mod adopt;
mod carry;
mod edit;
mod laid;
mod patterns;
mod room;
mod rounds;
pub use carry::Carry;
pub use edit::*;
pub(super) use laid::apart;
pub use laid::Struck;
#[allow(unused_imports)] // Classic has no list of them.
pub use patterns::{Pattern, Spot};
pub use room::OWN_BARS;
pub(crate) use rounds::Cycle;

/// Bars that the tape of a track may have.
pub const MAX_TAPE: u32 = 8192;
/// Shortest repeat, a 1/64.
pub const LEAST: u32 = PPQ / 16;
/// Most repeats of one clip.
pub const MAX_ROUNDS: u64 = 65_536;

fn zero(x: &u32) -> bool {
    *x == 0
}
fn nothing(x: &i32) -> bool {
    *x == 0
}

/// Whole bars of a track's tape that belong together.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Phrase {
    pub id: u32,
    /// The bar of the tape where it begins, and how many it has.
    pub at: u32,
    pub bars: u32,
    /// The tick that random choices take its first one for. They stay what they
    /// are when a phrase finds another place.
    #[serde(default, skip_serializing_if = "nothing")]
    pub base: i32,
}
impl Phrase {
    pub fn start(&self) -> u32 {
        self.at * BAR
    }
    pub fn ticks(&self) -> u32 {
        self.bars * BAR
    }
    pub fn end(&self) -> u32 {
        self.start() + self.ticks()
    }
    pub(super) fn holds(&self, from: u32, to: u32) -> bool {
        self.start() <= from && to <= self.end()
    }
}

/// The part of a phrase that repeats, in ticks from its start.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Repeat {
    pub from: u32,
    pub len: u32,
}
impl Repeat {
    pub fn end(&self) -> u32 {
        self.from + self.len
    }
}

/// How a clip looks at its phrase.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct View {
    pub phrase: u32,
    /// Clips of one phrase with the same number are linked. Zero is none.
    #[serde(default, skip_serializing_if = "zero")]
    pub link: u32,
    /// Slots keep theirs with their launch settings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat: Option<Repeat>,
    /// Ticks ahead of this clip that it has when it goes back to a slot, where
    /// it is launched behind them.
    #[serde(default, skip_serializing_if = "zero")]
    pub lead: u32,
    /// Notes that are held at the end of the clip ring on to their own end.
    #[serde(default, skip_serializing_if = "is_false")]
    pub ring: bool,
    /// It sounds together with a clip that it lies on, as clips of older
    /// projects do.
    #[serde(default, skip_serializing_if = "is_false")]
    pub over: bool,
}

impl Sequence {
    pub fn phrase(&self, id: u32) -> Option<&Phrase> {
        self.phrases.iter().find(|p| p.id == id)
    }
    /// The notes between two ticks of the tape.
    pub(super) fn between(&self, from: u32, to: u32) -> std::ops::Range<usize> {
        self.notes.partition_point(|n| n.tick < from)..self.notes.partition_point(|n| n.tick < to)
    }
    /// Notes of a phrase, on the tape.
    pub fn notes_in(&self, p: &Phrase) -> &[Note] {
        &self.notes[self.between(p.start(), p.end())]
    }
    /// Phrases in order, apart from each other, on the tape and numbered.
    pub(super) fn valid_phrases(&self) -> bool {
        let numbers: std::collections::HashSet<_> = self.phrases.iter().map(|p| p.id).collect();
        numbers.len() == self.phrases.len()
            && !numbers.contains(&0)
            && self
                .phrases
                .iter()
                .all(|p| p.bars > 0 && p.at.checked_add(p.bars).is_some_and(|end| end <= self.bars))
            && self
                .phrases
                .windows(2)
                .all(|w| w[0].at + w[0].bars <= w[1].at)
    }
}

impl Clip {
    /// Its name, which it shares with the slot it may come from.
    pub fn name(&self) -> &str {
        &self.cue().name
    }
    pub fn color(&self) -> u8 {
        self.cue().color
    }
    /// Take on the name and the colour of another one.
    pub(super) fn called_like(&mut self, other: &Self) {
        if let Some(old) = &other.launch {
            self.set_cue(|new| (new.name, new.color) = (old.name.clone(), old.color));
        }
    }
    pub fn repeat(&self) -> Option<Repeat> {
        self.notes.as_ref()?.repeat
    }
    pub fn linked(&self) -> bool {
        self.link() != 0
    }
    /// The number that it shares with clips that are linked to it, or zero.
    pub fn link(&self) -> u32 {
        match (&self.notes, &self.reel) {
            (Some(v), _) => v.link,
            (_, Some(r)) => r.link,
            _ => 0,
        }
    }
    pub(super) fn set_link(&mut self, link: u32) {
        if let Some(v) = &mut self.notes {
            v.link = link;
        }
        if let Some(r) = &mut self.reel {
            r.link = link;
        }
    }
    /// Whether it looks at the same notes as another one on purpose.
    pub fn linked_to(&self, other: &Self) -> bool {
        match (&self.notes, &other.notes) {
            (Some(a), Some(b)) => a.link != 0 && (a.phrase, a.link) == (b.phrase, b.link),
            _ => match (&self.reel, &other.reel) {
                (Some(a), Some(b)) => a.link != 0 && a.link == b.link,
                _ => false,
            },
        }
    }
    /// Whether it looks at the same notes as another one, linked or not.
    pub fn shares(&self, other: &Self) -> bool {
        let phrase = |c: &Self| c.notes.as_ref().map(|v| v.phrase);
        phrase(self).is_some() && phrase(self) == phrase(other)
    }
    /// Give a copy its own place among the clips.
    pub(super) fn unlinked(mut self) -> Self {
        self.set_link(0);
        self
    }
    /// Whether its view fits the phrases of a track.
    pub(super) fn valid_view(&self, seq: Option<&Sequence>, swing: u8) -> bool {
        let Some(v) = &self.notes else {
            return true;
        };
        let Some((seq, p)) = seq.and_then(|s| Some((s, s.phrase(v.phrase)?))) else {
            return false;
        };
        let first = Axis::of(seq.bpm, self.flow.as_ref()).whole(self.offset, swing);
        let repeats = v.repeat.is_none_or(|r| {
            r.len >= LEAST
                && r.from
                    .checked_add(r.len)
                    .is_some_and(|end| end <= p.ticks())
        });
        repeats && first >= p.start() as f64 - 1.
    }
}

impl Lane {
    /// Clips of the arrangement and of slots.
    pub fn all_clips(&self) -> impl Iterator<Item = &Clip> {
        self.clips
            .iter()
            .chain(self.slots.iter().flatten().flatten())
    }
    pub(crate) fn all_clips_mut(&mut self) -> impl Iterator<Item = &mut Clip> {
        self.clips
            .iter_mut()
            .chain(self.slots.iter_mut().flatten().flatten())
    }
    /// Whether its notes are kept in phrases.
    pub fn phrased(&self) -> bool {
        self.sequence
            .as_ref()
            .is_some_and(|s| !s.phrases.is_empty())
    }
    /// Whether a clip is linked, or will be once this older track is edited.
    pub fn linked_at(&self, p: takes::Place) -> bool {
        let p = match p {
            takes::Place::Slot(j) if self.slots.is_none() => takes::Place::Clip(j),
            p => p,
        };
        let Some(c) = self.at_place(p).filter(|c| !c.is_blank()) else {
            return false;
        };
        let same = |x: &Clip| {
            let ends = x.offset < c.offset + c.len && c.offset < x.offset + x.len;
            !x.is_blank() && ends
        };
        c.linked() || !self.phrased() && self.others(p).any(same)
    }
    /// The other clips that are linked to one.
    pub fn links(&self, p: takes::Place) -> usize {
        let Some(c) = self.at_place(p) else { return 0 };
        let all = self.all_clips().filter(|x| x.linked_to(c)).count();
        all.saturating_sub(1)
    }
}

impl Session {
    /// Whether it says anything that earlier versions cannot read.
    pub(super) fn has_phrases(&self) -> bool {
        self.tracks.iter().any(|t| t.lane.phrased())
    }
}

#[cfg(test)]
mod tests;
