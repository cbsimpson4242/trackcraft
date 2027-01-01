// SPDX-License-Identifier: GPL-3.0-or-later
//! Curves of notes and events at work. What they are is in `session/carried.rs`.
//!
//! Every setting that some note or event of a track moves gets a modulator of
//! the kind `Carried`, which nobody sees in the list of the track and which is
//! never stored. It has one route, all the way, to that setting. So a curve acts
//! where every modulator does: on top of the knob, its automation and other
//! modulators, at the same rate, and in the same order on any number of threads.
//!
//! **Notes on instruments with voices.** Settings that a voice can have for
//! itself, see `voices::Seat`, are moved in the voice of the note alone. Its
//! curves begin on the frame it is struck, and run until the voice is silent. A
//! voice that goes on with another key, as mono instruments have it, takes on the
//! curves of that key from there.
//!
//! **Everything else** is moved for the whole track. All curves for one setting
//! that count at a moment are added up, and the setting stops at the ends of its
//! range. A note counts from its attack until its key has been up for as long as
//! the instrument rings, as it is set. What a plug-in, a patch or an instrument
//! outside does after the key nobody knows, so there it ends with the key. An
//! event of audio counts from its first frame to its last one, or each of its
//! attacks does.
//!
//! **Beats** are those of the song, along its tempo map. Events in a launched
//! clip keep the tempo they were launched at.
use super::{kernel::State, run::Plan, Home, Kind, Modulator, Modulators, Route};
use crate::{
    audio::{
        automation::{self, Owner, Param},
        rig, BLOCK,
    },
    session::{
        carried::{Carry, Place, MAX_SETTINGS, MAX_TRACES},
        tempo, Lane, Rate, Section, Session,
    },
};
use std::borrow::Cow;

/// Why a note or event cannot carry a curve for a setting.
pub fn refusal(s: &Session, owner: Owner, to: &Param) -> Option<&'static str> {
    if to.layer().is_some() {
        return super::refusal(s, owner, to);
    }
    match to.inmost() {
        Param::Notes { .. } | Param::NoteNode { .. } => {
            Some("Note effects are done with a note before it sounds. A modulator moves them")
        }
        Param::Edge { .. } => Some(CHOSEN),
        Param::Rig(k) if rig::chooses(super::lane_in(s, owner, to.split().0), *k) => Some(CHOSEN),
        _ => super::refusal(s, owner, to),
    }
}
/// The gate of a container is a note effect as well.
const CHOSEN: &str =
    "The container has chosen before a note sounds in a chain. A modulator moves this";
/// Settings of a lane that its notes and events move, apart from what they
/// cannot.
pub(super) fn moved(l: &Lane) -> impl Iterator<Item = &'static Param> {
    let all = l.carried().into_iter();
    all.filter(|p| !matches!(p, Param::Notes { .. } | Param::NoteNode { .. }))
        .take(MAX_SETTINGS)
}
/// The furthest that anything on a lane moves a setting.
fn reach(l: &Lane, to: &Param) -> f32 {
    let traces = l.carries().filter_map(|c| c.trace(to));
    traces.map(|t| t.reach()).fold(0., f32::max)
}
/// Whether an engine that was made for `old` has what the notes and events of
/// `new` need, so that they can take over while it plays.
pub fn fits(old: &Lane, new: &Lane) -> bool {
    let mut all = moved(new).peekable();
    if all.peek().is_none() {
        return true;
    }
    let known: Vec<_> = moved(old).collect();
    all.all(|p| known.contains(&p) && reach(new, p) <= reach(old, p))
}
/// The modulators of a track or bus, with one behind them for every setting
/// that curves of notes and events move.
pub fn extended(s: &Session, owner: Owner) -> Option<Cow<'_, Modulators>> {
    let own = super::all(s, owner)?;
    let Owner::Track(i) = owner.host() else {
        return Some(Cow::Borrowed(own));
    };
    let l = &s.tracks.get(i)?.lane;
    let there = |p: &&Param| {
        automation::info(s, owner, p).is_some() && refusal(s, owner, p).is_none()
    };
    let to: Vec<_> = moved(l).filter(there).collect();
    if to.is_empty() {
        return Some(Cow::Borrowed(own));
    }
    let mut all = own.clone();
    let mut free = (1..=u16::MAX).rev().filter(|id| own.get(*id).is_none());
    for to in to {
        let mut m = Modulator::new(Kind::Carried, Home::Track);
        m.id = free.next()?;
        m.params[0] = reach(l, to);
        m.routes.push(Route {
            id: 1,
            to: to.clone(),
            amount: 1.,
            on: true,
            output: 0,
            label: String::new(),
            // Like automation it stops at the ends. Only a route of its own
            // leads around them, and that goes on from what this comes to.
            around: false,
            down: false,
            eased: false,
        });
        all.list.push(m);
    }
    Some(Cow::Owned(all))
}

/// The settings that notes and events of a track move, in the order in which
/// the engine shows them behind its own modulators, and how far they go.
pub fn settings(s: &Session, owner: Owner) -> Vec<(Param, f32)> {
    let own = super::all(s, owner).map_or(0, |all| all.list.len());
    let all = extended(s, owner);
    let new = all.iter().flat_map(|all| all.list.iter().skip(own));
    new.filter_map(|m| Some((m.routes.first()?.to.clone(), m.params[0]))).collect()
}

/// An event of audio, or one attack of it, between two performance frames.
#[derive(Clone, Copy, Debug)]
pub struct Sounding {
    pub from: u64,
    pub to: u64,
    /// Where it began.
    pub since: i64,
    pub carry: Carry,
    /// Beats in a frame where it is on its own, and otherwise the beat of the
    /// song where it began.
    pub clock: Clock,
}
#[derive(Clone, Copy, Debug)]
pub enum Clock {
    Own(f64),
    Song(f64),
}
/// A note that is about to be struck: its place in the block, its key, and how
/// much of it has passed already, in frames and in beats.
#[derive(Clone, Copy, Debug)]
pub struct Coming {
    pub at: u16,
    pub key: u8,
    pub carry: Carry,
    pub gone: u64,
    pub beats: f64,
}
impl Coming {
    /// Its curves from where they are when it is struck.
    pub fn whole(&self, rate: Rate) -> Carry {
        let beats = (self.beats.max(0.) * tempo::QUARTER as f64).round() as u64;
        self.carry.later(beats, rate.back(self.gone))
    }
    /// Find out how many beats of it have passed, if it is struck late.
    pub fn count(&mut self, base: u64, shift: u64, map: &[Section]) {
        if self.gone > 0 {
            let at = (base + self.at as u64) as f64 - shift as f64;
            self.beats = tempo::beat(map, at) - tempo::beat(map, at - self.gone as f64);
        }
    }
}
/// A note of the track with curves.
#[derive(Clone, Copy)]
struct Note {
    key: u8,
    carry: Carry,
    /// Performance frame and beat where its curves begin.
    since: f64,
    beat: f64,
    /// It counts up to here once its key is up.
    until: Option<u64>,
    /// The units its curves go to, in their order.
    to: [u8; MAX_TRACES],
}
/// Nobody.
const NONE: u8 = u8::MAX;
/// Most notes and events of one track that are followed at a time.
const MOST: usize = 256;

/// Adds up what the notes and events of a track carry.
pub(super) struct Choir {
    /// How many times as many frames there are as at the rate of files, at which
    /// curves in seconds count.
    fold: f64,
    /// The number of the setting of each unit, and its place in the plan.
    units: Vec<(u32, u16)>,
    sums: Vec<f32>,
    notes: Vec<Note>,
    coming: Vec<Coming>,
    events: Vec<Sounding>,
    /// How long notes count after their keys.
    ring: u64,
    /// The beat that follows on what has been worked out.
    next: Option<f64>,
}
impl Choir {
    /// None if nothing is carried.
    pub fn new(s: &Session, owner: Owner, plan: &Plan) -> Option<Box<Self>> {
        let all = plan.units.iter().enumerate();
        let all = all.filter(|(_, u)| u.kind == Kind::Carried);
        let units: Vec<_> = all.map(|(n, u)| (u.seed, n as u16)).collect();
        if units.is_empty() {
            return None;
        }
        let ring = match owner.host() {
            Owner::Track(i) => s.tracks.get(i).map_or(0, |t| t.rings_on()),
            _ => 0,
        };
        Some(Box::new(Self {
            fold: plan.rate.times(),
            sums: vec![0.; units.len()],
            units,
            notes: Vec::with_capacity(MOST),
            coming: Vec::with_capacity(MOST),
            events: Vec::with_capacity(MOST),
            ring,
            next: None,
        }))
    }
    fn places(&self, c: &Carry) -> [u8; MAX_TRACES] {
        let mut out = [NONE; MAX_TRACES];
        for (to, mark) in out.iter_mut().zip(c.marks()) {
            let at = self.units.iter().position(|u| u.0 == *mark);
            *to = at.map_or(NONE, |i| i as u8);
        }
        out
    }
    /// What is about to begin. Takes the place of what was told before.
    pub fn expect(
        &mut self,
        notes: &[Coming],
        events: &[Sounding],
        (base, shift, map): (u64, u64, &[Section]),
    ) {
        self.coming.clear();
        self.coming.extend(notes.iter().take(MOST));
        self.coming.iter_mut().for_each(|c| c.count(base, shift, map));
        self.events.clear();
        self.events.extend(events.iter().take(MOST));
    }
    pub fn clear(&mut self) {
        self.notes.clear();
        self.next = None;
    }
    /// The song is at another beat than the one that comes next, as where a
    /// loop starts over under something that goes on.
    pub fn moved(&mut self, beat: f64) {
        if let Some(by) = self.next.map(|b| beat - b).filter(|by| by.abs() > 1e-6) {
            self.notes.iter_mut().for_each(|n| n.beat += by);
        }
    }
    pub fn done(&mut self, beat: f64) {
        self.next = Some(beat);
    }
    /// A key goes down at a performance frame, `offset` into the block, on a
    /// beat of the song.
    pub fn strike(&mut self, key: u8, offset: u16, at: u64, beat: f64) {
        // Whatever had the key is done with it.
        self.lift(key, at);
        let mine = |c: &Coming| (c.at, c.key) == (offset, key);
        let Some(c) = self.coming.iter().rev().copied().find(mine) else {
            return;
        };
        if self.notes.len() == MOST {
            // The first one that was let go, or else the oldest.
            let gone = self.notes.iter().position(|n| n.until.is_some());
            self.notes.remove(gone.unwrap_or(0));
        }
        let begun = c.carry.place();
        self.notes.push(Note {
            key,
            carry: c.carry,
            since: at as f64 - c.gone as f64 - begun.frames * self.fold,
            beat: beat - c.beats - begun.beats,
            until: None,
            to: self.places(&c.carry),
        });
    }
    pub fn lift(&mut self, key: u8, at: u64) {
        let ring = self.ring;
        let mut held = self.notes.iter_mut().filter(|n| n.until.is_none());
        if let Some(n) = held.find(|n| n.key == key) {
            n.until = Some(at + ring);
        }
    }
    /// Give every unit its sum at a performance frame.
    pub fn give(&mut self, states: &mut [State], frame: u64, beat: f64) {
        self.notes.retain(|n| n.until.is_none_or(|to| frame < to));
        self.sums.fill(0.);
        for n in &self.notes {
            let at = Place {
                beats: beat - n.beat,
                frames: (frame as f64 - n.since) / self.fold,
            };
            for (t, to) in n.carry.traces().iter().zip(n.to) {
                if to != NONE {
                    self.sums[to as usize] += t.at(at);
                }
            }
        }
        let here = |e: &&Sounding| (e.from..e.to).contains(&frame);
        for e in self.events.iter().filter(here) {
            let gone = (frame as i64 - e.since) as f64;
            let begun = e.carry.place();
            let beats = match e.clock {
                Clock::Own(tempo) => gone * tempo,
                Clock::Song(since) => beat - since,
            };
            let at = Place {
                beats: beats + begun.beats,
                frames: gone / self.fold + begun.frames,
            };
            let to = self.places(&e.carry);
            for (t, to) in e.carry.traces().iter().zip(to) {
                if to != NONE {
                    self.sums[to as usize] += t.at(at);
                }
            }
        }
        for ((_, unit), v) in self.units.iter().zip(&self.sums) {
            states[*unit as usize].supply(*v);
        }
    }
    /// Go on with the notes of another one.
    pub fn follow(&mut self, old: &Self) {
        self.notes.clear();
        for n in &old.notes {
            let to = self.places(&n.carry);
            self.notes.push(Note { to, ..*n });
        }
        self.next = old.next;
    }
}

// What a block can bring at most is far below what is kept.
const _: () = assert!(MOST >= BLOCK / 2);
