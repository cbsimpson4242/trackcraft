// SPDX-License-Identifier: GPL-3.0-or-later
//! Other parts for a song that goes on, after an edit or when one more track is
//! played live.
//!
//! Both parts change at the same frame of the song. The rest gets there first
//! and says so, and hands its old graph over to the callback, in which the new
//! live part takes what it goes on with from both old ones. So the state of a
//! track is never anywhere but in one place, on whichever side it was.
//!
//! What is live stays so while the song plays, and nothing gets any earlier:
//! the rest has gone ahead of it, and what it has done by then cannot be had at
//! an earlier moment. A song that was mixed as a whole so far keeps every delay
//! that it had until it is started again.
use super::{
    pages::{Reading, Sheet, Trail},
    report::Report,
    Part, Split,
};
use crate::{
    audio::{
        notes::Notes,
        performance::{Bank, Command},
        rest::Turning,
        Graph, Playback, Source, Update, BLOCK,
    },
    session::{rig::Way, Session},
};
use anyhow::{Context, Result};
use std::sync::Arc;

/// What the next graphs of a playback have to keep of those before.
#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::audio) struct Hold {
    /// Frames that the rest and the live part are behind the cursor at least.
    /// The rest may have to go further ahead for what it hands over, which
    /// makes nothing later that is played live.
    pub lead: [usize; 2],
    /// How late each bus takes its input at least, by its number. The rest may
    /// have what it gives to a live bus at another moment than that one takes
    /// it, and sticks to that.
    pub buses: [Vec<(u16, usize)>; 2],
    /// How much further behind than it has to be the rest begins.
    pub spare: usize,
    /// What is live already: tracks by their place, and buses.
    pub live: (Vec<usize>, Vec<u16>),
    /// It may begin behind the end of the song, where launched clips go on.
    pub past: bool,
}
impl Hold {
    /// As the rest and the live part have it, which may be one graph.
    pub fn of(rest: &Graph, live: &Graph) -> Self {
        let (a, b) = (rest.router.as_ref(), live.router.as_ref());
        let own = a.map_or(vec![], |r| r.inputs().collect());
        // A bus that gets live goes on as it was in the rest.
        let other = |(id, late)| match b {
            Some(r) if r.gone(id) => own.iter().find(|x| x.0 == id).copied(),
            _ => Some((id, late)),
        };
        let other = b.map_or(vec![], |r| r.inputs().filter_map(other).collect());
        Self {
            lead: [rest.lead(), live.lead()],
            buses: [own, other],
            ..Self::default()
        }
    }
}
impl Split {
    /// What is live, as `Hold` has it. `buses` are their numbers in order.
    pub fn held(&self, buses: impl Iterator<Item = u16>) -> (Vec<usize>, Vec<u16>) {
        let (tracks, rest) = self.live.split_at(self.tracks);
        let tracks = tracks.iter().enumerate().filter(|t| *t.1);
        let buses = buses.zip(rest).filter(|b| *b.1);
        (tracks.map(|t| t.0).collect(), buses.map(|b| b.0).collect())
    }
}

/// How far a change has got within its last block.
pub(in crate::audio) fn part([from, to]: [f32; 2], at: usize, n: usize) -> [f32; 2] {
    let x = |frames: usize| from + (to - from) * (frames as f32 / BLOCK as f32);
    [x(at), x(at + n)]
}

impl Playback {
    /// Whether effects that are late are left out behind live tracks.
    pub fn lean(&self) -> bool {
        self.lean
    }
    /// Both parts of another version of the song that plays, which comes here as
    /// the engine counts it.
    pub(in crate::audio) fn parts(
        &self,
        s: &Session,
        cycle: bool,
        played: &[usize],
    ) -> Result<Option<(Graph, Graph)>> {
        let lean = match self.lean {
            true => s.without_late(played, &self.hold.borrow())?,
            false => std::borrow::Cow::Borrowed(s),
        };
        let s = &*lean;
        let wires = match self.desk.bound() {
            true => self.desk.rewire(&Part::sides(s, played, &self.hold.borrow())?)?,
            false => None,
        };
        if wires.is_none() && self.desk.bound() {
            // Hardware that is in step with the mix cannot come along.
            return Ok(None);
        }
        let stage = wires.as_ref().map(|w| self.desk.stage(w));
        let [mut rest, mut live] = Graph::parted(s, 0, cycle, played, &self.hold.borrow())?;
        drop(stage);
        if self.desk.ahead() && rest.lead() != self.hold.borrow().lead[0] {
            // It is that far ahead already.
            return Ok(None);
        }
        if let Some(mut wires) = wires {
            let [a, b] = std::mem::take(&mut wires.cranes);
            (rest.crane, live.crane) = (a, b);
            self.desk.take(wires);
        }
        *self.hold.borrow_mut() = Hold {
            live: live.held(s),
            ..Hold::of(&rest, &live)
        };
        Ok(Some((rest, live)))
    }
    /// What tells the thread behind about them.
    pub(in crate::audio) fn parted(
        &self,
        s: Session,
        [rest, live]: [Graph; 2],
        played: &[usize],
    ) -> Update {
        let first = !self.keys.open();
        let door = first.then(|| {
            let (keys, door) = super::front::Keys::new();
            self.keys.set(keys);
            door
        });
        *self.live.borrow_mut() = super::board::numbers(&s, played);
        Update::Parts(Box::new(super::worker::Parts {
            rest,
            live: Box::new(live),
            media: Arc::new(s),
            played: played.to_vec(),
            door,
        }))
    }
}
impl Graph {
    /// What is live in both parts that this one belongs to.
    pub(in crate::audio) fn held(&self, s: &Session) -> (Vec<usize>, Vec<u16>) {
        let buses = s.routing.buses.iter().map(|b| b.id);
        let split = self.joint.as_ref().map(|j| j.split.held(buses));
        split.unwrap_or_default()
    }
    /// Go on in place of `old` with everything that is played in both. False if
    /// the song is over and nothing changes any more. `on` if it goes on for
    /// someone else.
    pub(in crate::audio) fn succeed(&mut self, old: &mut Graph, on: bool) -> Result<bool> {
        let frame = old.cursor.position();
        // The last moments of a song are left as they are.
        let within = on || frame < self.end as i64;
        if !within && !old.busy() {
            return Ok(false);
        }
        let on = self.adopt(old);
        if !within && !on {
            return Ok(false);
        }
        if let Some((new, old)) = self.crane.as_mut().zip(old.crane.as_mut()) {
            new.take_over(old);
        }
        self.cursor
            .seek(frame)
            .ok()
            .context("Replacement cursor outside project")?;
        self.adopt_router(old);
        self.inherit(old);
        if old.costs.is_some() {
            self.crew_from(old);
        }
        for i in 0..self.sources.len().min(old.sources.len()) {
            if !self.sources[i].away && !old.sources[i].away {
                self.follow_strip(i, old);
                self.sources[i].handed = false;
                self.mixer.follow_sound(i, &mut old.mixer);
            }
        }
        Ok(true)
    }
    /// Notes of a hand are held somewhere.
    pub(in crate::audio) fn held_by_hand(&self) -> bool {
        self.sources.iter().any(|s| s.notes.as_ref().is_some_and(Notes::holds))
    }
    /// Wheels stand where they stood in another graph.
    pub(in crate::audio) fn take_wheels(&mut self, old: &mut Graph) {
        for (new, old) in self.sources.iter_mut().zip(&old.sources) {
            if let Some((new, old)) = new.notes.as_mut().zip(old.notes.as_ref()) {
                new.take_wheels(old);
            }
        }
    }
    /// Launches are told here from now on.
    pub(in crate::audio) fn tell_to(&mut self, report: &Report) {
        let tell = |deck: &mut crate::audio::deck::Deck| {
            if let Some(r) = &mut deck.report {
                *r = report.clone();
            }
        };
        for s in &mut self.sources {
            s.each(Way::default(), &mut |_, s| tell(&mut s.deck));
        }
        for m in &mut self.movers {
            tell(&mut m.deck);
        }
        self.scenes.tell_to(report);
    }
    /// As `veil`, for a step that begins `at` frames into the block for which
    /// that is meant.
    pub(in crate::audio) fn veil_part(
        &mut self,
        turning: &Turning,
        gains: [f32; 2],
        (at, n): (usize, usize),
    ) {
        self.veil_for(turning, part(gains, at, n), n);
    }
}
impl Graph {
    /// How many instruments of the program play here.
    pub(super) fn instruments(&mut self) -> usize {
        let mut count = 0;
        for s in self.sources.iter_mut().filter(|s| !s.away) {
            s.all(&mut |s| count += usize::from(s.notes.as_ref().is_some_and(Notes::live)));
        }
        count
    }
}
/// What a source needs that goes ahead of another one, see `pages`.
pub(in crate::audio) struct Scout {
    pub trail: Trail,
    /// How far ahead the other one reads.
    pub ahead: u64,
    /// It is a hosted plug-in that reads ahead.
    pub hosted: bool,
    /// Its clips are heard, and not its notes instead.
    pub audio: bool,
}
impl Graph {
    /// Give the scout of a track what the track gets.
    pub(super) fn stock_scout(&mut self, b: &mut Bank) {
        let there = self.sources.get(b.track()).is_some_and(|s| s.scout.is_some());
        if there {
            let (none, _) = std::sync::mpsc::channel();
            self.command(Command::Bank(Box::new(b.scout())), &none);
        }
    }
    /// The pages that scouts have come across since the last time.
    pub(super) fn scouted(&mut self, f: &mut dyn FnMut(Sheet)) {
        for scout in self.sources.iter_mut().filter_map(|s| s.scout.as_mut()) {
            scout.trail.news.drain(..).for_each(&mut *f);
        }
    }
}
impl Source {
    /// Become the scout of another one, if that reads files.
    pub(super) fn scout_for(&mut self, other: &mut Self) {
        if !self.away || other.away {
            return;
        }
        self.scout = Some(Box::new(Scout {
            trail: Trail::default(),
            ahead: other.ahead(),
            hosted: other.host.is_some(),
            audio: other.may_play_clips(),
        }));
        self.reel = other.reel.scout(!other.plays_clips());
        self.deck = other.deck.mirror();
        self.clips = other.clips.clone();
    }
    /// Go on where another one is, which may be a scout as well. That one stays
    /// as it is, except that it makes no stretched sound any more.
    pub(in crate::audio) fn shadow(&mut self, old: &mut Self) {
        if self.scout.is_none() {
            return;
        }
        let mut fresh = std::mem::replace(&mut self.deck, old.deck.mirror());
        let (slots, follow) = fresh.surrender();
        (self.deck.quantum, self.deck.play) = (fresh.quantum, fresh.play);
        self.deck.habits = fresh.habits;
        let (mut reel, mut clips) = (old.reel.mirror(), old.clips.clone());
        let reels = (&mut reel, &self.reel);
        self.deck.restretch(slots, follow, reels, (&mut clips, &self.clips));
    }
    /// Read what the other one will read for these frames.
    pub(in crate::audio) fn scout_on(&mut self, span: std::ops::Range<i64>) -> Result<()> {
        let Some(scout) = &mut self.scout else {
            return Ok(());
        };
        let mut trail = std::mem::take(&mut scout.trail);
        trail.at(span.start as u64 + self.deck.shift);
        let mut buf = [0.; BLOCK * 2];
        let buf = &mut buf[..(span.end - span.start) as usize * 2];
        let on = Reading::along(&mut trail);
        let done = self.read(span, buf);
        drop(on);
        if let Some(scout) = &mut self.scout {
            scout.trail = trail;
        }
        done
    }
    /// The part of `process` that a scout has.
    pub(in crate::audio) fn scan(
        &mut self,
        span: std::ops::Range<i64>,
        audio: bool,
        dst: &mut [f32],
    ) -> Result<()> {
        let (start, end, shift) = (span.start as u64, span.end as u64, self.deck.shift);
        if let Some(aside) = &mut self.aside {
            aside.begin(dst.len());
        }
        let mut at = start;
        while at < end {
            let limit = self.held_until(at + shift, end + shift);
            let until = self.deck.advance(at + shift, limit, None);
            let first = (at - start) as usize * 2;
            self.deck.mix(
                (at + shift, until),
                &self.clips,
                &mut self.reel,
                None,
                (audio, first),
                self.aside.as_deref_mut(),
                &mut dst[first..(until - shift - start) as usize * 2],
            )?;
            at = until - shift;
        }
        self.deck.look_ahead(end + shift, &self.clips, &mut self.reel)
    }
    /// Whether an edit somewhere else has left this one as it was, as far as it
    /// plays clips: the same ones, and nothing in front of it that is late and
    /// has to be filled again. What follows then is no jump for it.
    fn unmoved(&self, old: &Self) -> bool {
        let wired = |s: &Self| s.external.is_some() || !s.outboard.is_empty();
        let alike = match (&self.notes, &old.notes) {
            (Some(new), Some(old)) => new.alike(old),
            (None, None) => true,
            _ => false,
        };
        let filled = self.rack.ahead() == 0 || self.rack.as_it_was(&old.rack) && self.rack.stands(&old.rack);
        let steady = filled && self.rack.recalls(&old.rack);
        let scouts = self.scout.is_some() || old.scout.is_some();
        alike && steady && !scouts && !wired(self) && !wired(old) && self.clips == old.clips
    }
    /// Where a hand plays here and did so before, its notes sound on, and
    /// nothing begins anew. The same goes for a track that was not touched.
    pub(in crate::audio) fn keep_hand(&mut self, old: &mut Self, anew: Option<super::carry::Anew>) {
        let played = |s: &Self| s.notes.as_ref().is_some_and(Notes::by_hand);
        let hand = played(self) && played(old);
        if self.ahead() != old.ahead() || !hand && (anew.is_some() || !self.unmoved(old)) {
            return;
        }
        let same = match (&mut self.host, &mut old.host) {
            (Some(new), Some(old)) => new.go_on(old),
            (None, None) => true,
            _ => false,
        };
        if !same {
            return;
        }
        std::mem::swap(&mut self.notes, &mut old.notes);
        if let (Some(now), Some(new)) = (&mut self.notes, old.notes.take()) {
            now.follow(new);
        }
        self.given.append(&mut old.given);
        self.moved.append(&mut old.moved);
        if let Some(anew) = anew {
            let notes = self.given.iter_mut().map(|t| &mut t.frame);
            let moves = self.moved.iter_mut().map(|m| &mut m.frame);
            notes.chain(moves).for_each(|at| *at = anew.at(*at));
            self.notes.iter_mut().for_each(Notes::carry);
            // The next frame is a jump, over which it all sounds on.
            (self.next, self.played) = (None, old.played);
        } else {
            (self.next, self.played, self.lapped) = (old.next, old.played, old.lapped);
        }
        // What its automation follows is known here as well.
        self.told = None;
        self.handed = hand || self.rack.as_it_was(&old.rack);
    }
}
