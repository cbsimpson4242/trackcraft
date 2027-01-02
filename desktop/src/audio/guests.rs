// SPDX-License-Identifier: GPL-3.0-or-later
//! Notes of another track in the chain of this one.
//!
//! A receiver does not wait for the other track. Whoever holds one plays the
//! notes of that track once more for itself, with its clips, its launches and
//! its note effects, but without any sound. What comes out is the same as over
//! there, on the same frames, whichever thread gets to which track first, and
//! devices that look ahead find it as early as they need it.
//!
//! What only the other track can know does not come along: modulators there
//! that follow its sound stand still here, and note plug-ins are left out.
use super::{
    automation::{self, Owner, Param},
    live, modulation, notes, session, Source,
};
use anyhow::Result;
use session::{notefx::Post, Session};
use std::sync::Arc;

/// The other track, as far as its notes go.
pub(super) struct Guest {
    pub track: usize,
    /// The receiver that lets it in.
    post: Post,
    pub source: Box<Source>,
}
/// A track with nothing but its notes and what moves their effects.
fn bare(s: &Session, track: usize, written: bool) -> Session {
    let mut s = s.clone();
    let l = &mut s.tracks[track].lane;
    l.sound = Default::default();
    l.modular = Default::default();
    (l.plugin, l.rig, l.feed) = (None, None, None);
    l.players.clear();
    l.midi.output = None;
    if written {
        l.modulation = Default::default();
        if let Some(q) = &mut l.sequence {
            q.fx = Default::default();
        }
    } else {
        let notes = |p: &Param| matches!(p, Param::Notes { .. } | Param::NoteNode { .. });
        l.modulation = l.modulation.leading(notes);
    }
    s
}
impl Guest {
    fn new(
        s: &Session,
        post: Post,
        when: super::deck::When,
        map: &Arc<[session::Section]>,
    ) -> Result<Option<Self>> {
        let mut all = s.tracks.iter();
        let track = all.position(|t| t.lane.routing.id == post.from && t.sequence().is_ok());
        let Some(track) = track else {
            return Ok(None);
        };
        let s = bare(s, track, post.written);
        let owner = Owner::Track(track);
        let mut lines = automation::lines(&s, owner);
        let modulation = modulation::run::Engine::new(&s, owner, &mut lines);
        let mut source = Source::made(&s, track, when.on(&s), map, (lines, modulation), true)?;
        let mut notes = notes::Notes::telling(&s, &s.tracks[track], map.clone())?;
        let mut lines = automation::lines(&s, owner);
        notes.dial(automation::note_lines(&s, track, &mut lines));
        source.notes = Some(notes);
        Ok(Some(Self {
            track,
            post,
            source,
        }))
    }
    /// Those that the note effects of track `i` ask for.
    pub fn all(
        s: &Session,
        i: usize,
        when: super::deck::When,
        map: &Arc<[session::Section]>,
    ) -> Result<Vec<Self>> {
        let q = s.tracks[i].lane.sequence.as_ref();
        let posts = q.map(|q| q.fx.posts()).unwrap_or_default();
        let made = posts.into_iter().map(|p| Self::new(s, p, when, map));
        made.filter_map(Result::transpose).collect()
    }
}
impl Source {
    /// It only tells its notes.
    pub(super) fn tells(&self) -> bool {
        self.notes.as_ref().is_some_and(|n| n.told.is_some())
    }
    /// Let the receivers have what the other tracks play in a stretch of the
    /// timeline.
    pub(super) fn welcome(&mut self, span: std::ops::Range<i64>) -> Result<()> {
        let shift = self.deck.shift;
        if let Some(notes) = self.notes.as_mut().filter(|_| !self.given.is_empty()) {
            // What lies in a later part of the block stays for that.
            let end = span.end as u64 + shift;
            self.given.retain(|t| {
                let now = t.frame < end;
                if now {
                    notes.give(None, t);
                }
                !now
            });
        }
        self.follow_hand(&span);
        let mut nothing = [0f32; super::BLOCK * 2];
        let nothing = &mut nothing[..(span.end - span.start) as usize * 2];
        let Some(notes) = &mut self.notes else {
            return Ok(());
        };
        for g in &mut self.guests {
            g.source.deck.shift = shift;
            g.source.read(span.clone(), nothing)?;
            let told = g.source.notes.iter().flat_map(|n| &n.told).flatten();
            told.for_each(|t| notes.give(Some(g.post.place), t));
        }
        Ok(())
    }
    /// What a hand does besides notes, once those are told.
    fn follow_hand(&mut self, span: &std::ops::Range<i64>) {
        if self.moved.is_empty() {
            return;
        }
        let end = span.end as u64 + self.deck.shift;
        let (start, notes) = (span.start as u64 + self.deck.shift, &mut self.notes);
        let (instrument, heard, synth) = (self.instrument, &mut self.heard, &mut self.synth);
        self.moved.retain(|m| {
            let now = m.frame < end;
            if let Some(notes) = notes.as_mut().filter(|_| now) {
                notes.move_hand(m);
                if let live::hands::Move::Control(cc, value) = m.what {
                    let at = m.frame.saturating_sub(start) as u16;
                    if instrument {
                        heard.hand(at, [0xb0 | m.channel & 15, cc, value]);
                    }
                    synth.control(at, m.channel, cc, value);
                }
            }
            !now
        });
    }
    /// Every copy of a track in here, in guests of guests as well.
    pub(super) fn copies(&mut self, track: usize, f: &mut dyn FnMut(&mut Source)) {
        for c in self.inner() {
            c.source.copies(track, f);
        }
        for g in &mut self.guests {
            if g.track == track {
                f(&mut g.source);
            }
            g.source.copies(track, f);
        }
    }
    /// Go on where those before were.
    pub(super) fn keep_guests(&mut self, old: &mut Source) {
        for g in &mut self.guests {
            let same = |o: &&mut Guest| (o.track, o.post) == (g.track, g.post);
            let mut near = old.guests.iter_mut();
            if let Some(o) = near.find(same) {
                g.source.adopt(&mut o.source);
            }
        }
    }
}
#[cfg(test)]
mod tests;
