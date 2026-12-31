// SPDX-License-Identifier: GPL-3.0-or-later
//! Operators on events of audio: chance, repeats, conditions and recurrence,
//! by the rules of notes. What they mean is in `session/notefx.rs`. This file
//! says what an event is to them.
//!
//! **Passes.** The pass in which a clip begins is number zero, and every return
//! to the start of its loop is the next one. A clip that follows without a gap
//! and plays the same content counts on, as clips of notes do, and one that was
//! cut in two goes on with its pass. A launched clip counts from its launch.
//! One that was printed from a performance says for itself where it was.
//!
//! **Choices.** An event with operators has a number of its own in its clip, and
//! a clip has a seed. Both stay through moves, trims and changes of tempo. The
//! project's seed, the clip's, the pass and the number decide, and nothing else
//! does. Copies of a clip choose alike until one gets another seed.
//!
//! **Crossfades.** Where an event does not play, a neighbour does not fade over
//! into the silence: the fade that belongs to their crossfade is left out, and
//! a short edge is all that remains against a click. A neighbour that is muted
//! by hand changes nothing. Fades that no other event shares stay.
//!
//! **Repeats.** Every attack plays the event from its start, for as long as its
//! share of the length lasts. The first one has the fade in and the last one the
//! fade out. Between them there are short edges.
//!
//! All of it turns events into plain stretches with fades and a gain, in one
//! place for the arrangement, for launched clips and for writing them out. So
//! what is written out is what was heard.
use super::*;
use crate::session::{
    carried::Carry,
    notefx::{self, hash, Occurrence, Operators, Play, Song, Tally},
    takes::Place,
    sequence::PPQ,
    tempo::{self, Section, QUARTER},
};
use std::{borrow::Cow, cell::Cell};

/// Rounds of a slot that are written out at most.
const MAX_WRITTEN: u64 = 32;
/// Frames of a fade that only keeps a cut from clicking.
pub const EDGE: u64 = 64;

/// What decides about the events of a clip, and where it is in the song.
#[derive(Clone, Copy)]
pub struct Pass<'a> {
    pub play: Play,
    pub sections: &'a [Section],
    /// A content frame, the number of the pass that it lies in, and its round.
    pub from: u64,
    pub cycle: u32,
    pub round: u64,
    /// Where that frame lies on the timeline.
    pub at: i64,
    /// The same as fills see it, in a loop or where it was heard first.
    pub song: Song,
    /// The tempo that a launched clip keeps. Others follow the tempo map.
    pub bpm: Option<Bpm>,
}

/// Part of an event as it sounds once its operators have been asked.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heard {
    pub event: usize,
    /// Content frame, media frame and length.
    pub at: u64,
    pub offset: u64,
    pub len: u64,
    pub round: u64,
    /// The attack it belongs to, and the content frame where that begins.
    pub attack: u16,
    pub begins: u64,
    /// The same for the first of its attacks.
    pub first: u64,
    pub look: Look,
}
/// What takes the place of an event's own level: its gain and fades.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub gain: f32,
    pub fade_in: Option<(u64, u64)>,
    pub fade_out: Option<(u64, u64)>,
}
impl Look {
    pub fn of(e: &Clip) -> Self {
        Self {
            gain: e.level.gain,
            fade_in: e.fade_in,
            fade_out: e.fade_out,
        }
    }
}
impl Heard {
    /// A plain event that sounds like this one.
    pub fn plain(&self, e: &Clip, pass: &Pass) -> Clip {
        let mut out = Clip {
            start: self.at,
            offset: self.offset,
            len: self.len,
            fade_in: self.look.fade_in,
            fade_out: self.look.fade_out,
            ..e.clone()
        };
        out.level.gain = self.look.gain;
        let tag = out.tag_mut();
        (tag.ops, tag.number) = (Operators::default(), 0);
        if !tag.carry.is_empty() {
            let from = self.curves_from(&tag.carry);
            let beats = pass.ticks(pass.at + from as i64 - pass.from as i64, self.at - from);
            let beats = beats * (QUARTER / PPQ as u64) as f64;
            tag.carry = tag.carry.later(beats.round() as u64, self.at - from);
        }
        out
    }
    /// The content frame where the curves that it carries begin.
    fn curves_from(&self, c: &Carry) -> u64 {
        match c.steady() {
            true => self.first,
            false => self.begins,
        }
    }
}

impl Clip {
    /// The operators of an event.
    pub fn acts(&self) -> Operators {
        self.tag.as_ref().map_or(Operators::default(), |t| t.ops)
    }
    /// Whether some of its events have operators.
    pub fn acting(&self) -> bool {
        self.reel.as_ref().is_some_and(|r| r.acting())
    }
    /// Whether an event is there for others to follow.
    fn counts(&self) -> bool {
        !self.silent
    }
}
impl List {
    pub(super) fn acting(&self) -> bool {
        self.0.acting
    }
}
/// Give every event with operators a number that no other one has. Those that
/// have one keep it. Copies come behind and get another.
pub(super) fn number(events: &mut [Clip]) -> bool {
    let mut known = std::collections::HashSet::new();
    let mut open = vec![];
    for (k, e) in events.iter_mut().enumerate() {
        let Some(t) = &mut e.tag else { continue };
        if t.ops.is_default() {
            t.number = 0;
        } else if t.number == 0 || !known.insert(t.number) {
            open.push(k);
        }
    }
    let mut next = known.iter().max().copied().unwrap_or(0);
    for k in &open {
        next = match next.checked_add(1) {
            Some(n) => n,
            None => (1..).find(|n| !known.contains(n)).unwrap_or(1),
        };
        known.insert(next);
        if let Some(t) = &mut events[*k].tag {
            t.number = next;
        }
    }
    !known.is_empty()
}

/// Asks the operators of the events of one round.
struct Judge<'a> {
    list: &'a List,
    pass: &'a Pass<'a>,
    /// Seed and number of the round.
    turn: (u64, u32),
    /// Content frames that this round is ahead of the list.
    by: u64,
    /// Where a group of events starts that a condition asked about, and whether
    /// anything played before it.
    known: Cell<Option<(usize, bool)>>,
}
impl Judge<'_> {
    fn plays(&self, k: usize) -> bool {
        self.decide(k, |g| self.before(g))
    }
    /// `before` says whether anything played ahead of the group at an index.
    fn decide(&self, k: usize, before: impl FnOnce(usize) -> bool) -> bool {
        let e = &self.list[k];
        let o = e.acts();
        if o.is_default() {
            return true;
        }
        let number = e.tag.as_ref().map_or(0, |t| t.number);
        let fill = || {
            let after = (e.start + self.by) as i64 - self.pass.from as i64;
            let at = self.pass.song.frame(after);
            self.pass.play.fills(self.pass.sections, at)
        };
        let id = hash(number as u64, 0xE7E4);
        o.plays(self.turn, id, || before(self.group(k)), fill)
    }
    /// The first event that starts together with one.
    fn group(&self, k: usize) -> usize {
        let at = self.list[k].start;
        (0..k).rev().take_while(|&i| self.list[i].start == at).last().unwrap_or(k)
    }
    /// The group before the one at `g`, if anybody can be heard in it. Muted
    /// events leave the word to those before them, as muted notes do.
    fn last(&self, g: usize) -> Option<(usize, usize)> {
        let mut end = g;
        while end > 0 {
            let first = self.group(end - 1);
            if self.list[first..end].iter().any(Clip::counts) {
                return Some((first, end));
            }
            end = first;
        }
        None
    }
    /// Whether anything played in the group before the one at `g`. Goes back to
    /// where that can be told, and forward again from there.
    fn before(&self, g: usize) -> bool {
        let asks = |k: usize| {
            use Occurrence::{NotPrevious, Previous};
            matches!(self.list[k].acts().occurrence, Previous | NotPrevious)
        };
        // Back.
        let (mut at, mut played) = (g, false);
        loop {
            if let Some((_, was)) = self.known.get().filter(|k| k.0 == at) {
                played = was;
                break;
            }
            let Some((first, end)) = self.last(at) else {
                break;
            };
            let own = (first..end).filter(|&k| self.list[k].counts());
            if own.clone().any(|k| !asks(k) && self.decide(k, |_| false)) {
                played = true;
                break;
            }
            if !own.clone().any(asks) {
                break;
            }
            at = first;
        }
        // And forward, up to the group before this one.
        while at < g {
            let at_start = self.list[at].start;
            let end = at + self.list[at..].iter().take_while(|e| e.start == at_start).count();
            let mut own = (at..end).filter(|&k| self.list[k].counts()).peekable();
            if own.peek().is_some() {
                let was = played;
                played = own.any(|k| self.decide(k, |_| was));
            }
            at = end;
        }
        self.known.set(Some((g, played)));
        played
    }
    /// What fades an event has now that its neighbours were asked.
    fn look(&self, k: usize) -> Look {
        let e = &self.list[k];
        let mut look = Look::of(e);
        let content = |c: &Clip, f: (u64, u64)| {
            let at = |x: u64| c.start as i64 + x as i64 - c.offset as i64;
            (at(f.0), at(f.1))
        };
        let meets = |a: (i64, i64), b: (i64, i64)| a.0 < b.1 && b.0 < a.1;
        // Whether a crossfade is left with nobody on the other side.
        let alone = |own: (i64, i64), others: &mut dyn Iterator<Item = (usize, (i64, i64))>| {
            let (mut any, mut here) = (false, false);
            for (j, other) in others {
                if meets(own, other) {
                    any = true;
                    here |= self.list[j].silent || self.plays(j);
                }
            }
            any && !here
        };
        if let Some(f) = e.fade_in {
            let mut before = self
                .list
                .near(e.start, e.start + 1)
                .filter(|&j| j < k && self.list[j].end() > e.start)
                .filter_map(|j| Some((j, content(&self.list[j], self.list[j].fade_out?))));
            if alone(content(e, f), &mut before) {
                look.fade_in = Some((e.offset, e.offset + EDGE.min(e.len)));
            }
        }
        if let Some(f) = e.fade_out {
            let mut after = self
                .list
                .near(e.end() - 1, e.end())
                .filter(|&j| j > k)
                .filter_map(|j| Some((j, content(&self.list[j], self.list[j].fade_in?))));
            if alone(content(e, f), &mut after) {
                let end = e.offset + e.len;
                look.fade_out = Some((end - EDGE.min(e.len), end));
            }
        }
        look
    }
}
impl Look {
    /// The same for one attack of an event with several, which lasts `len`.
    fn attack(self, e: &Clip, (i, last): (u16, bool), len: u64, level: f32) -> Self {
        let edge = EDGE.min(len);
        let end = e.offset + len;
        let fade_in = match (i, self.fade_in) {
            (0, f) => f,
            // A short edge, if it began with a fade at all.
            (_, Some((a, b))) if b > e.offset => {
                let own = b - a.max(e.offset);
                Some((e.offset, e.offset + own.min(edge)))
            }
            _ => None,
        };
        let fade_out = match last {
            false => Some((end - edge, end)),
            true => self.fade_out.and_then(|(a, b)| {
                // As far from the end as it was.
                let by = e.len - len;
                let (a, b) = (a.saturating_sub(by).max(e.offset), b.saturating_sub(by));
                (a < b).then_some((a, b))
            }),
        };
        Self {
            gain: self.gain * level,
            fade_in,
            fade_out,
        }
    }
}

impl Pass<'_> {
    /// Ticks that something lasts which starts at a content frame.
    fn ticks(&self, start: i64, len: u64) -> f64 {
        let even = |bpm: Bpm| len as f64 / bpm.beat() * PPQ as f64;
        match self.bpm {
            Some(bpm) => even(bpm),
            None => match self.even(start, len) {
                Some(bpm) => even(bpm),
                None => {
                    let beat = |at: i64| tempo::beat(self.sections, at as f64);
                    (beat(start + len as i64) - beat(start)) * PPQ as f64
                }
            },
        }
    }
    /// The tempo of a stretch of the timeline, if it has a single one.
    fn even(&self, start: i64, len: u64) -> Option<Bpm> {
        if start < 0 {
            return Some(self.sections[0].bpm);
        }
        let s = tempo::at(self.sections, start as u64);
        (s.steady() && start as u64 + len <= s.end).then_some(s.bpm)
    }
    /// Where a share of the beats of an event is, in frames from its start.
    fn place(&self, start: i64, len: u64, share: f64) -> i64 {
        if self.bpm.is_some() || self.even(start, len).is_some() {
            return (share * len as f64).round() as i64;
        }
        let beat = |at: i64| tempo::beat(self.sections, at as f64);
        let (a, b) = (beat(start), beat(start + len as i64));
        (tempo::place(self.sections, a + share * (b - a)) - start as f64).round() as i64
    }
}

impl Reel {
    pub fn acting(&self) -> bool {
        self.list.as_ref().is_some_and(List::acting)
    }
    /// Whether it matters to it where in the song it plays.
    pub fn fills(&self) -> bool {
        use Occurrence::{Fill, NotFill};
        let fills = |e: &Clip| matches!(e.acts().occurrence, Fill | NotFill);
        self.acting() && self.list().iter().any(fills)
    }
    /// What `each` finds once the operators have been asked. Takes nothing from
    /// the heap.
    pub fn each_heard<E>(
        &self,
        pass: &Pass,
        range: (u64, u64),
        mut f: impl FnMut(Heard) -> Result<(), E>,
    ) -> Result<(), E> {
        let Some(list) = &self.list else {
            return Ok(());
        };
        let seed = hash(pass.play.seed as u64, self.seed as u64);
        let judge = |round: u64| {
            let gone = round as i64 - pass.round as i64;
            let cycle = (pass.cycle as i64 + gone).max(0) as u32;
            Judge {
                list,
                pass,
                turn: (hash(seed, cycle as u64), cycle),
                by: self.repeat.map_or(0, |t| t.begins(round) - t.from),
                known: Cell::new(None),
            }
        };
        let mut now: Option<(u64, Judge)> = None;
        self.each(range, |p| {
            if now.as_ref().is_none_or(|n| n.0 != p.round) {
                now = Some((p.round, judge(p.round)));
            }
            let Some((_, judge)) = &now else {
                return Ok(());
            };
            let e = &list[p.event];
            if e.silent || !judge.plays(p.event) {
                return Ok(());
            }
            let look = judge.look(p.event);
            // Frames of the event that this is, from its start.
            let (a, b) = (p.offset - e.offset, p.offset - e.offset + p.len);
            let heard = |attack: u16, (from, to): (u64, u64), look: Look| {
                let (x, y) = (a.max(from), b.min(to));
                (x < y).then(|| Heard {
                    event: p.event,
                    at: p.at + x - a,
                    offset: e.offset + x - from,
                    len: y - x,
                    round: p.round,
                    attack,
                    begins: e.start + judge.by + from,
                    first: e.start + judge.by,
                    look,
                })
            };
            let o = e.acts();
            let start = pass.at + (e.start + judge.by) as i64 - pass.from as i64;
            let ticks = if o.rate > 0 { pass.ticks(start, e.len) } else { 0. };
            let count = o.attacks(ticks);
            if count <= 1 {
                return match heard(0, (0, e.len), look) {
                    Some(h) => f(h),
                    None => Ok(()),
                };
            }
            let mut result = Ok(());
            let place = |share: f64| pass.place(start, e.len, share);
            o.each_attack(ticks, e.len as i64, place, |i, (from, to), level| {
                let (from, to) = (from as u64, to as u64);
                if result.is_err() || from >= b || to <= a {
                    return;
                }
                let last = i + 1 == count;
                let look = look.attack(e, (i, last), to - from, level);
                if let Some(h) = heard(i, (from, to), look) {
                    result = f(h);
                }
            });
            result
        })
    }
}

impl Reel {
    /// The events that carry curves between two content frames: from where to
    /// where they sound, where their curves begin, and those. By their operators
    /// in a pass, or as they are.
    pub fn each_carried(
        &self,
        pass: Option<&Pass>,
        range: (u64, u64),
        mut f: impl FnMut((u64, u64), u64, Carry),
    ) {
        if !self.carrying() {
            return;
        }
        let list = self.list();
        let carry = |k: usize| Some(list[k].carry()).filter(|c| !c.is_empty());
        let done: Result<(), ()> = match pass {
            Some(pass) => self.each_heard(pass, range, |h| {
                if let Some(c) = carry(h.event) {
                    f((h.at, h.at + h.len), h.curves_from(&c), c);
                }
                Ok(())
            }),
            None => self.each(range, |p| {
                if let Some(c) = carry(p.event).filter(|_| !list[p.event].silent) {
                    let gone = p.offset - list[p.event].offset;
                    f((p.at, p.at + p.len), p.at - gone, c);
                }
                Ok(())
            }),
        };
        let _ = done;
    }
    /// Where the later attacks of an event begin in its own round, if it plays:
    /// for showing them, whatever is chosen.
    pub fn attacks(&self, pass: &Pass, k: usize, mut f: impl FnMut(u64)) {
        let Some(e) = self.list().get(k) else { return };
        let start = pass.at + e.start as i64 - pass.from as i64;
        let ticks = pass.ticks(start, e.len);
        let place = |share: f64| pass.place(start, e.len, share);
        e.acts().each_attack(ticks, e.len as i64, place, |i, (from, _), _| {
            if i > 0 {
                f(e.start + from as u64);
            }
        });
    }
}

impl Clip {
    /// The same clip with everything it plays as plain events, once each. What
    /// it repeats is written out. None if that takes more than `most` events.
    pub(in crate::session) fn spelled(&self, pass: &Pass, most: usize) -> Option<Clip> {
        let mut c = self.clone();
        let r = self.reel.as_ref()?;
        let mut events = vec![];
        r.each_heard(pass, (self.offset, self.offset + self.len), |h| {
            if events.len() == most {
                return Err(());
            }
            events.push(h.plain(&r.list()[h.event], pass).settled());
            Ok(())
        })
        .ok()?;
        c.unrolled(events);
        Some(c)
    }
}
/// Clips play the same if their events are, and are chosen alike.
struct Content<'a>(&'a Reel);
impl PartialEq for Content<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.0.seed == other.0.seed && self.0.list == other.0.list
    }
}
impl Session {
    /// What the operators of the arrangement's clips on a track go by, for each
    /// clip that has any.
    pub fn passes<'a>(&self, clips: &[Clip], sections: &'a [Section]) -> Vec<Option<Pass<'a>>> {
        let mut out = vec![None; clips.len()];
        let mut order: Vec<usize> = (0..clips.len()).collect();
        order.sort_by_key(|&i| (clips[i].start, clips[i].offset));
        let mut tally: Tally<Content> = Tally::new(self.rate);
        // The clip before, with the number of its first pass.
        let mut last: Option<(&Clip, &Reel, u32)> = None;
        for i in order {
            let c = &clips[i];
            tally.at(c);
            let Some(r) = c.reel.as_ref().filter(|r| r.acting()) else {
                continue;
            };
            let round = |at: u64| r.repeat.map_or(0, |t| t.round(at));
            let end = c.offset + c.len;
            let first = round(c.offset);
            let rounds = (round(end - 1) - first) as u32;
            // What it plays of its content, whatever the round.
            let range = match r.repeat {
                Some(t) if rounds > 0 => (t.from.min(c.offset), t.end()),
                _ => (r.fold(c.offset), r.fold(end - 1) + 1),
            };
            let turn = c.turn.filter(|t| t.covers(c));
            let goes_on = last.filter(|(p, own, _)| {
                p.end() == c.start
                    && p.offset + p.len == c.offset
                    && own.repeat == r.repeat
                    && Content(own) == Content(r)
            });
            let key = Content(r);
            let cycle = match (turn, goes_on) {
                (Some(t), _) => t.cycle + (first - round(t.from).min(first)) as u32,
                (None, Some((p, _, cycle))) => cycle + (first - round(p.offset)) as u32,
                _ => tally.next(&key, range),
            };
            tally.played(key, range, cycle + rounds);
            last = Some((c, r, cycle));
            let at = c.start as i64;
            let song = match turn.and_then(|t| Some((t.from, t.song?))) {
                Some((from, song)) => Song {
                    at: song.at + (c.offset - from) as i64,
                    ..song
                },
                None => Song::new(at, None),
            };
            out[i] = Some(Pass {
                play: self.play,
                sections,
                from: c.offset,
                cycle,
                round: first,
                at,
                song,
                bpm: None,
            });
        }
        out
    }
    /// The same clips with the pass of each kept in it, so that parts of them
    /// stay in it wherever they go.
    pub(in crate::session) fn turned<'c>(&self, clips: &'c [Clip]) -> Cow<'c, [Clip]> {
        if !clips.iter().any(Clip::acting) {
            return Cow::Borrowed(clips);
        }
        let sections = self.sections();
        let passes = self.passes(clips, &sections);
        let all = clips.iter().zip(&passes).map(|(c, pass)| {
            let mut c = c.clone();
            if let Some(pass) = pass.filter(|_| c.turn.is_none_or(|t| !t.covers(&c))) {
                c.turn = Some(pass.turn(&c));
            }
            c
        });
        Cow::Owned(all.collect())
    }
    /// Keep the passes of some clips on a track in them, before they are cut or
    /// moved in a way that they could not be told from their places again.
    pub(in crate::session) fn keep_passes(&mut self, track: usize, some: impl Fn(&Clip) -> bool) {
        let clips = &self.tracks[track].lane.clips;
        if !clips.iter().any(|c| c.acting() && some(c)) {
            return;
        }
        let kept = self.turned(clips).into_owned();
        let clips = &mut self.tracks[track].lane.clips;
        for (c, kept) in clips.iter_mut().zip(kept) {
            if c.acting() && some(c) {
                c.turn = kept.turn;
            }
        }
    }
    /// A track with what operators make of its arrangement written out, if
    /// there are any.
    pub fn spelled<'t>(&self, t: &'t Track) -> Cow<'t, Track> {
        if !t.lane.clips.iter().any(Clip::acting) {
            return Cow::Borrowed(t);
        }
        let sections = self.sections();
        let passes = self.passes(&t.lane.clips, &sections);
        let mut out = t.clone();
        for (c, pass) in out.lane.clips.iter_mut().zip(&passes) {
            let spelled = pass.as_ref().and_then(|p| c.spelled(p, usize::MAX));
            if let Some(new) = spelled {
                *c = new;
            }
        }
        Cow::Owned(out)
    }
    /// What the events of one clip go by. Clips in slots are asked as they play
    /// at the tempo of the project once they are launched.
    pub fn pass_of<'a>(&self, track: usize, p: Place, sections: &'a [Section]) -> Option<Pass<'a>> {
        let lane = &self.tracks.get(track)?.lane;
        match p {
            Place::Clip(k) => self.passes(&lane.clips, sections).get(k).copied()?,
            Place::Slot(j) => {
                let c = lane.slot(j).filter(|c| c.acting())?;
                Some(self.first_pass(c, sections))
            }
        }
    }
    fn first_pass<'a>(&self, c: &Clip, sections: &'a [Section]) -> Pass<'a> {
        Pass {
            play: self.play,
            sections,
            from: c.offset,
            cycle: 0,
            round: 0,
            at: 0,
            song: Song::default(),
            bpm: Some(self.bpm),
        }
    }
    /// A seed for the choices of a clip that no other one has.
    pub(in crate::session) fn new_seed(&self) -> u32 {
        let all = self.tracks.iter().flat_map(|t| t.lane.all_clips());
        let used = all.filter_map(|c| Some(c.reel.as_ref()?.seed));
        used.max().unwrap_or(0) % 999_999 + 1
    }
    /// Write out what the operators of a clip do, so that its events are plain
    /// and can be changed one by one. Between two frames of the timeline only
    /// that part of the clip becomes one of its own, and the rest goes on as it
    /// was. A clip in a slot gets as many rounds as its longest recurrence
    /// takes, and repeats those. Returns where the clip is then.
    pub fn write_out(&mut self, track: usize, p: Place, range: Option<(u64, u64)>) -> Result<Place> {
        if let Some(at) = self.halved(track, p) {
            let done = self.at_half(track, at, |s, p| s.write_out(track, p, range))?;
            return self.whole_place(track, (at.0, done));
        }
        let mut next = self.clone();
        if let Place::Slot(_) = p {
            next.bank(track)?;
        }
        let t = next.tracks.get(track).context("Select a clip")?;
        let c = t.lane.at_place(p).context("Select a clip")?.clone();
        ensure!(c.acting(), "No event of this clip has operators");
        let sections = next.sections();
        const MANY: &str = "This would be too many events. Choose a shorter stretch";
        let (p, new) = match p {
            Place::Slot(_) => (p, c.written_round(&next, &sections).context(MANY)?),
            Place::Clip(k) => {
                let (a, b) = range.unwrap_or((c.start, c.end()));
                let (a, b) = (a.max(c.start), b.min(c.end()));
                ensure!(a < b, "The marked stretch does not touch this clip");
                // What is left on both sides stays in its pass.
                let clips = next.turned(&next.tracks[track].lane.clips).into_owned();
                let inner = |x: &u64| (c.start + 1..c.end()).contains(x);
                let cuts: Vec<u64> = [a, b].into_iter().filter(inner).collect();
                if !cuts.is_empty() {
                    next.tracks[track].lane.clips[k] = clips[k].clone();
                    next.slice(track, k, &cuts)?;
                }
                let k = k + usize::from(a > c.start);
                let lane = &next.tracks[track].lane;
                let pass = next.passes(&lane.clips, &sections)[k];
                let pass = pass.context("Select a clip")?;
                let new = lane.clips[k].spelled(&pass, MAX_EVENTS).context(MANY)?;
                (Place::Clip(k), new)
            }
        };
        let t = &mut next.tracks[track];
        let mut new = Clip { turn: None, ..new };
        // Takes that it was put together from stay with it, below what it is.
        let (a, b) = (new.offset, new.offset + new.len);
        new.takes = new.takes.filter(|t| t.at <= a && b <= t.at + t.len);
        if let Some(t) = &mut new.takes {
            t.flat = true;
        }
        ensure!(new.valid_reel(t.media.frames), "This would leave an event without audio");
        *t.lane.at_place_mut(p).context("Select a clip")? = new;
        *self = next;
        Ok(p)
    }
}
impl Pass<'_> {
    /// What a clip keeps of it when it is printed or cut out.
    fn turn(&self, c: &Clip) -> notefx::Turn {
        notefx::Turn {
            from: c.offset,
            to: c.offset + c.len,
            cycle: self.cycle,
            song: None,
            hush: None,
            pass: 0,
        }
    }
}
impl Clip {
    /// One for a slot with its rounds written out, up to where they repeat.
    fn written_round(&self, s: &Session, sections: &[Section]) -> Option<Clip> {
        let mut c = self.clone();
        let events = self.events()?;
        let cue = self.cue().clone();
        let (a, b) = self.loop_range();
        if cue.looped {
            let common = |a: u64, b: u64| {
                let (mut x, mut y) = (a, b);
                while y > 0 {
                    (x, y) = (y, x % y);
                }
                a / x * b
            };
            let cycles = events.iter().map(|e| e.acts().cycles as u64);
            let rounds = cycles.fold(1, common).min(MAX_WRITTEN);
            c.len = a + rounds * (b - a);
            if let Some(r) = &mut c.reel {
                r.repeat = Some(Turn {
                    from: self.offset + a,
                    len: b - a,
                    part: 0,
                });
            }
        }
        let mut c = c.spelled(&s.first_pass(&c, sections), MAX_EVENTS)?;
        if cue.looped {
            c.set_cue(|cue| (cue.loop_start, cue.loop_len) = (a, 0));
        }
        Some(c)
    }
}
