// SPDX-License-Identifier: GPL-3.0-or-later
//! One track's side of the launcher: what it plays now, what waits for its
//! launch point, and the short hand-over between the two.
//!
//! A deck counts performance frames. They run on without end, while the
//! timeline below them may loop or be over. `shift` is the distance between
//! the two. Transitions happen on exact frames, also inside a block, and also
//! while the track is muted, so nothing depends on what can be heard.
mod ahead;
mod hand;
mod resume;
pub use ahead::prepare;
pub use hand::{Before as Under, Left, Slots};
pub use resume::{Before, On};
use super::{
    aside::{Aside, Entry},
    live::{pages, report::Report},
    modulation::carried::{Clock, Sounding},
    notes::Next,
    *,
};
use session::{
    alike::alike,
    carried::Carry,
    events::Pass,
    launcher::{
        road::Road,
        rounds::{Wait, Ways},
        After, Edge, Habits, Lap, Mode, Motion, Quantum, Round, Start, BLEND,
    },
    notefx::{Play, Song},
    Clip, Section,
};
use std::collections::VecDeque;

/// One transition of one track. Without a slot the track stops when `stop` is
/// set, and otherwise returns to the arrangement.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Launch {
    pub track: usize,
    pub slot: Option<usize>,
    pub frame: u64,
    pub stop: bool,
    /// Where the clip starts to play, and the tempo it keeps.
    pub from: u64,
    pub bpm: Bpm,
    /// At which its frames are counted.
    pub rate: Rate,
    /// Where in the clip the current play of its notes began, and the plays
    /// before that one. A launch starts to count from nothing.
    pub open: u64,
    pub cycle: u32,
    /// Where the first of all launches was that this one goes on with. The
    /// notes throw their dice by it.
    pub first: u64,
    /// Takes the place of the clip before it, as if it had been playing in its
    /// stead. That one's notes and their tails are not heard any more.
    pub joins: bool,
    /// Nothing was playing before, so there is nothing to fade from.
    pub hard: bool,
    /// Takes back an earlier announcement for the same frame.
    pub void: bool,
    /// Somebody chose where it starts, so it takes over no position.
    pub sought: bool,
    /// It was playing already, before the tempo of the song changed or before it
    /// was set right again in step with the song.
    pub on: Option<On>,
    pub clip: Option<Arc<Clip>>,
    /// Launched the second way, and from where it starts.
    pub second: bool,
    pub start: Start,
    /// What played on the track before it, and before that.
    pub under: [Under; 2],
    /// It was let go before it began, at a time when everything before this
    /// frame had been decided.
    pub gone: Option<u64>,
    /// It comes back because what took its place was let go.
    pub back: bool,
    /// Nothing is launched here: the clip that plays was let go, and its next
    /// action comes now.
    pub next: bool,
}
impl Launch {
    pub fn turn(&self) -> (u64, u64, u32) {
        (self.from, self.open, self.cycle)
    }
    /// The frame that the curves of the clip throw their dice by.
    pub fn thrown(&self) -> u64 {
        match self.start {
            Start::Step => self.first,
            _ => self.frame,
        }
    }
    /// Start from another place in the clip.
    fn seek(&mut self, from: u64) {
        let Some(clip) = &self.clip else { return };
        let motion = Motion::new(clip, self.bpm, self.rate);
        self.from = motion.adopt(from);
        self.open = motion.open(self.from, 0);
        (self.cycle, self.joins, self.sought) = (0, false, true);
        self.start = Start::Beginning;
    }
    /// Go on from a position that another clip has reached.
    fn join(&mut self, motion: &Motion, at: At) {
        self.from = motion.adopt(at.pos);
        self.open = motion.open(self.from, at.cycle);
        (self.cycle, self.joins) = (at.cycle, true);
        self.first = at.first;
    }
}
/// How far a clip has got: the position in it, and how often it had played.
#[derive(Clone, Copy)]
pub struct At {
    pub pos: u64,
    pub cycle: u32,
    pub open: u64,
    /// See `Launch`.
    pub first: u64,
}
pub fn reached(motion: &Motion, turn: (u64, u64, u32), age: u64) -> Option<At> {
    let step = motion.at(turn.0, age)?;
    let round = motion.turn(turn, age);
    Some(At {
        pos: step.pos,
        cycle: round.cycle,
        open: round.from,
        first: 0,
    })
}

/// What a track's clips play from: its stored audio, or its notes as they are
/// written while settings of its instrument move.
pub(super) struct Reel {
    /// None once another graph has taken it over.
    media: Option<session::Reader>,
    /// The audio of clips on a track that has notes as well.
    tape: Option<session::Reader>,
    live: Option<session::Live>,
}
/// Only what it reads from files, and nothing that makes stretched sound. That
/// goes to one of them alone, see `mirror`.
impl Clone for Reel {
    fn clone(&self) -> Self {
        let media = self.media.as_ref().filter(|_| self.live.is_none());
        Self {
            media: media.map(session::Reader::copy),
            tape: self.tape.as_ref().map(session::Reader::copy),
            live: None,
        }
    }
}
impl Reel {
    /// How often the notes of a clip were opened. See `Notes::passes`.
    #[cfg(test)]
    pub fn opened(&self) -> Option<usize> {
        self.live.as_ref().map(|l| l.opened())
    }
    pub fn new(media: session::Reader, live: Option<session::Live>) -> Self {
        Self {
            media: Some(media),
            tape: None,
            live,
        }
    }
    pub fn with(self, tape: Option<session::Reader>) -> Self {
        Self { tape, ..self }
    }
    /// What another one reads that goes along with this one.
    pub fn mirror(&mut self) -> Self {
        // Notes that are played as they are written need no file.
        let media = self.media.as_mut().filter(|_| self.live.is_none());
        Self {
            media: media.map(session::Reader::scout),
            tape: self.tape.as_mut().map(session::Reader::scout),
            live: None,
        }
    }
    /// The same, without the stored audio of notes that are played live.
    pub fn scout(&mut self, played: bool) -> Self {
        let mut new = self.mirror();
        new.media.take_if(|_| played);
        new
    }
    /// Whether a clip finds the same sound here as in another one, between two
    /// frames of its source.
    pub fn same(&self, other: &Self, clip: &Clip, from: u64, to: u64) -> bool {
        let pair = match clip.audio {
            true => (&self.tape, &other.tape),
            false => (&self.media, &other.media),
        };
        match pair {
            (Some(a), Some(b)) => a.same(b, from, to),
            (a, b) => a.is_none() && b.is_none(),
        }
    }
    /// The same, for a hand-over away from it. Nothing is left here.
    pub fn leave(&mut self) -> Self {
        Self {
            media: self.media.take(),
            tape: self.tape.take(),
            live: self.live.take(),
        }
    }
    pub fn visit(&mut self, f: automation::Visit) {
        if let Some(live) = &mut self.live {
            live.visit(f);
        }
    }
    /// Go on from the settings of another one.
    pub fn follow(&mut self, old: &mut Self) {
        if let (Some(new), Some(old)) = (&mut self.live, &mut old.live) {
            new.follow(old);
        }
    }
    /// The settings that everything laid until the next call takes.
    pub fn begin(&mut self, (from, to): (u64, u64), shift: u64) {
        if let Some(live) = &mut self.live {
            live.begin(from, shift, (to - from) as usize);
        }
    }
    /// Add a clip from source frame `offset` on, which is performance frame
    /// `at`, through its own level and up to two ramps. Its events play as
    /// their operators have it in a `pass`.
    fn lay(
        &mut self,
        clip: &Clip,
        pass: Option<&Pass>,
        at: u64,
        offset: u64,
        dst: &mut [f32],
        ramps: Ramps,
    ) -> Result<()> {
        let mut scratch = [0.; BLOCK * 2];
        for (i, dst) in dst.chunks_mut(BLOCK * 2).enumerate() {
            let done = (i * BLOCK) as u64;
            let shape = |i: u64, gain: f32| faded(ramps, done + i, gain);
            let live = self.live.as_mut().filter(|_| !clip.audio);
            if live.is_some_and(|l| l.lay(clip, at + done, offset + done, dst, shape)) {
                continue;
            }
            // Another graph may have taken it over.
            let file = match clip.audio {
                true => &mut self.tape,
                false => &mut self.media,
            };
            let Some(media) = file else {
                continue;
            };
            let at = offset + done;
            match pass {
                Some(pass) => clip.lay_heard(pass, media, at, dst, &mut scratch, shape)?,
                None => clip.lay(media, at, dst, &mut scratch, shape)?,
            }
        }
        Ok(())
    }
}
fn faded(ramps: Ramps, i: u64, gain: f32) -> f32 {
    ramps.iter().flatten().fold(gain, |g, r| g * r.gain(i))
}

/// Part of a hand-over, `age` frames after it began.
#[derive(Clone, Copy)]
pub(super) struct Ramp {
    pub age: u64,
    pub out: bool,
    /// For two versions of the same sound, which add up in amplitude.
    pub even: bool,
    pub rate: Rate,
}
type Ramps = [Option<Ramp>; 2];
impl Ramp {
    pub fn gain(self, i: u64) -> f32 {
        let frame = self.age + i;
        if !self.even {
            return Edge {
                at: 0,
                out: self.out,
                rate: self.rate,
            }
            .gain(frame);
        }
        let x = ((frame as f32 + 0.5) / self.rate.long(BLEND) as f32).min(1.);
        if self.out {
            1. - x
        } else {
            x
        }
    }
}

/// A recording that is still being written, played before it joins the track.
#[derive(Clone)]
pub(super) struct Take {
    pub slot: usize,
    file: Arc<File>,
    /// See `pages`.
    id: u64,
    /// Byte where the samples start.
    data: u64,
    /// Source frame of the clip that frame `skip` of the file belongs to.
    base: u64,
    skip: i64,
}
impl Take {
    /// Frames without a header.
    pub fn raw(file: File, slot: usize, base: u64, skip: i64) -> Self {
        Self {
            slot,
            file: Arc::new(file),
            id: pages::number(),
            data: 0,
            base,
            skip,
        }
    }
    /// Like `Reel::lay`.
    fn lay(&mut self, clip: &Clip, offset: u64, dst: &mut [f32], ramps: Ramps) -> Result<()> {
        let mut scratch = [0.; BLOCK * 2];
        for (i, dst) in dst.chunks_mut(BLOCK * 2).enumerate() {
            let done = (i * BLOCK) as u64;
            let shape = |i: u64, gain: f32| faded(ramps, done + i, gain);
            clip.lay(self, offset + done, dst, &mut scratch, shape)?;
        }
        Ok(())
    }
}
/// Frames that are not in the file yet are silent.
impl session::Frames for Take {
    fn read(&mut self, at: u64, out: &mut [f32]) -> Result<()> {
        out.fill(0.);
        let first = at as i64 - self.base as i64 + self.skip;
        let lead = (-first).clamp(0, out.len() as i64 / 2) as usize;
        let mut from = self.data + (first + lead as i64) as u64 * 8;
        for out in out[lead * 2..].chunks_mut(BLOCK * 2) {
            let mut bytes = [0; BLOCK * 8];
            let bytes = &mut bytes[..out.len() * 4];
            let mut got = 0;
            while got < bytes.len() {
                match pages::read_at(&self.file, self.id, &mut bytes[got..], from + got as u64)? {
                    0 => break,
                    n => got += n,
                }
            }
            for (x, b) in out.iter_mut().zip(bytes.as_chunks::<4>().0) {
                *x = f32::from_le_bytes(*b);
            }
            from += got as u64;
        }
        Ok(())
    }
}

#[derive(Clone)]
struct Voice {
    slot: usize,
    clip: Arc<Clip>,
    motion: Motion,
    /// Launched on this frame, from this position.
    at: u64,
    from: u64,
    /// See `Launch`.
    open: u64,
    cycle: u32,
    bpm: Bpm,
    joined: bool,
    first: u64,
    /// When its next action comes, if it has one.
    due: Option<u64>,
    /// See `Wait`.
    passed: u64,
    since: u64,
    before: u64,
    /// See `Launch`.
    second: bool,
    start: Start,
    under: [Under; 2],
    /// Where somebody launched it.
    began: u64,
    /// Where it is looked at whether it is still in step with the song.
    align: Option<u64>,
}
impl Voice {
    fn turn(&self) -> (u64, u64, u32) {
        (self.from, self.open, self.cycle)
    }
    fn wait(&self) -> Wait {
        Wait {
            at: self.at,
            from: self.from,
            passed: self.passed,
            since: self.since,
            before: self.before,
        }
    }
    fn position(&self, frame: u64) -> Option<At> {
        let at = reached(&self.motion, self.turn(), frame.saturating_sub(self.at))?;
        let first = self.first;
        Some(At { first, ..at })
    }
    /// The play of its notes that sounds at `frame`, with the frame where it
    /// started, and those before it back to the launch.
    fn rounds(&self, frame: u64) -> impl Iterator<Item = (i64, Round)> + '_ {
        let at = |age| (age, self.motion.turn(self.turn(), age));
        let all = std::iter::successors(Some(at(frame - self.at)), move |(age, r)| {
            Some(at(age.checked_sub(r.since + 1)?))
        });
        all.map(|(age, r)| ((self.at + age) as i64 - r.since as i64, r))
    }
    /// What the operators of its events go by at `frame`.
    fn pass<'a>(
        &self,
        frame: u64,
        (play, sections, lap): (Play, &'a [Section], Option<Lap>),
    ) -> Option<Pass<'a>> {
        if !self.clip.acting() {
            return None;
        }
        let (start, round) = self.rounds(frame.max(self.at)).next()?;
        Some(Pass {
            play,
            sections,
            from: self.clip.offset + round.from,
            cycle: round.cycle,
            round: 0,
            at: start,
            song: Song::new(start, lap),
            bpm: Some(self.bpm),
        })
    }
}
#[derive(Clone)]
#[allow(clippy::large_enum_variant)] // A box would be made and given back by the audio thread.
enum State {
    Arrangement,
    Stopped,
    Playing(Voice),
}
/// How many tails that are over wait for the next graph.
const SPENT: usize = 16;
/// The most that fade out at once.
const TAILS: usize = 8;
#[derive(Clone)]
struct Tail {
    state: State,
    since: u64,
    rise: Option<u64>,
    /// The file it reads, where the track has a new one.
    reel: Option<Reel>,
    /// The clips it played from that, where the arrangement has others now.
    clips: Option<Vec<Clip>>,
    even: bool,
}

#[derive(Clone)]
pub(super) struct Deck {
    track: usize,
    rate: Rate,
    /// Performance frames minus timeline frames.
    pub shift: u64,
    /// Everything before this frame has been decided.
    time: u64,
    /// The first frame of this playback.
    pub begin: u64,
    /// The loop the timeline runs in.
    pub lap: Option<Lap>,
    bank: Slots,
    follow: u8,
    pub quantum: Quantum,
    /// What the project says of launches besides.
    pub habits: Habits,
    /// What random choices and fills of its events go by.
    pub play: Play,
    sections: Arc<[Section]>,
    /// The beats that launches wait for.
    pub road: Road,
    state: State,
    rise: Option<u64>,
    even: bool,
    tails: Vec<Tail>,
    /// Those that are over. They hold files and lists of clips, which are given
    /// back with the graph that this deck leaves and not by the audio thread.
    spent: Vec<Tail>,
    /// What was playing before the last transitions, with the frames they came
    /// on. Another graph reads some frames again to get devices in time.
    past: VecDeque<(u64, State)>,
    /// The last frames asked for had been decided before.
    pub again: bool,
    pending: VecDeque<Launch>,
    take: Option<Take>,
    /// The file read before a change, for the hand-over away from it.
    spare: Option<Reel>,
    pub seed: u64,
    /// Counts what has played.
    pub turns: u64,
    /// Events with curves for settings of the track in this block.
    sounding: Vec<Sounding>,
    pub report: Option<Report>,
    /// The bank that comes now has waited, and whether a round begins here.
    pub waited: Option<bool>,
    /// The clip that plays has a newer version, but was about to end when that
    /// came.
    stale: bool,
    /// See `deck/resume.rs`.
    late: u64,
}
/// Slots as the engine keeps them.
pub(super) fn bank(lane: &session::Lane) -> Slots {
    (0..lane.slot_count().min(session::launcher::MAX_SCENES))
        .map(|j| lane.launched(j).map(|c| Arc::new(c.into_owned())))
        .collect()
}
/// Where a graph begins and what it repeats. The length of the song is looked
/// for once: to ask every clip of every track again for each deck took most of
/// the time that a large song needed before it played.
#[derive(Clone, Copy)]
pub struct When {
    start: u64,
    cycle: bool,
    lap: Lap,
}
impl When {
    pub fn of(s: &Session, start: u64, cycle: bool) -> Self {
        let lap = s.lap();
        Self { start, cycle, lap }
    }
    /// The same moment in another song.
    pub fn on(self, s: &Session) -> Self {
        Self::of(s, self.start, self.cycle)
    }
}

impl Deck {
    /// One that does the same from here on, and tells nobody.
    pub fn mirror(&mut self) -> Self {
        let mut deck = self.clone();
        deck.spent = Vec::with_capacity(SPENT);
        // A copy of a list has room for what is in it and no more.
        deck.tails.reserve_exact(self.tails.capacity().max(TAILS) - self.tails.len());
        for (new, old) in deck.tails.iter_mut().zip(&mut self.tails) {
            new.reel = old.reel.as_mut().map(Reel::mirror);
        }
        deck.report = None;
        deck
    }
    pub fn new(track: usize, s: &Session, when: When, map: Arc<[Section]>) -> Self {
        let lane = &s.tracks[track].lane;
        Self::alone(track, (bank(lane), lane.follow), s, when, map)
    }
    /// One with these slots, which need not be those of a track.
    pub fn alone(
        track: usize,
        (bank, follow): (Slots, u8),
        s: &Session,
        when: When,
        map: Arc<[Section]>,
    ) -> Self {
        let When { start, cycle, lap } = when;
        Self {
            track,
            rate: s.rate,
            shift: 0,
            time: start,
            begin: start,
            lap: cycle.then_some(lap),
            bank,
            follow,
            quantum: s.launch_quantum(),
            habits: s.launcher.habits(),
            play: s.play,
            road: Road::within(s, cycle.then_some(lap), &map),
            sections: map,
            state: State::Arrangement,
            rise: None,
            even: false,
            tails: Vec::with_capacity(TAILS),
            spent: Vec::with_capacity(SPENT),
            past: VecDeque::with_capacity(8),
            again: false,
            pending: VecDeque::with_capacity(8),
            take: None,
            spare: None,
            seed: track as u64,
            turns: 0,
            sounding: Vec::with_capacity(256),
            report: None,
            waited: None,
            stale: false,
            late: 0,
        }
    }
    /// Everything before this frame has been decided.
    pub fn settled(&self) -> u64 {
        self.time
    }
    fn tell(&self, e: &Launch) {
        if let Some(tx) = &self.report {
            tx.send(e);
        }
    }
    /// Timeline frame of a performance frame.
    fn timeline(&self, frame: u64) -> u64 {
        self.lap.map_or(frame, |lap| lap.timeline(frame))
    }
    /// The next launch point after a performance frame. The loop point counts
    /// as one, since the bars start over there.
    pub fn boundary(&self, after: u64, q: Quantum) -> u64 {
        self.road.line_after(after, q)
    }
    /// The performance frame so many bars and beats after another.
    pub fn after(&self, at: u64, bars: u16, beats: u8) -> u64 {
        self.road.after(at, bars, beats)
    }
    /// Whether something waits for this frame or a later one.
    pub fn claimed(&self, frame: u64) -> bool {
        self.pending.back().is_some_and(|e| e.frame >= frame)
    }
    pub fn launched(&self) -> bool {
        !matches!(self.state, State::Arrangement)
    }
    /// What automation has to follow now. It changes with `turns`.
    pub fn scene(&self) -> automation::Scene {
        match &self.state {
            State::Arrangement => automation::Scene::Arrangement,
            State::Playing(v) => automation::Scene::Clip {
                clip: v.clip.clone(),
                motion: v.motion,
                at: v.at,
                entry: v.from,
                first: if v.start == Start::Step { v.first } else { v.at },
            },
            State::Stopped => automation::Scene::Rest,
        }
    }
    fn slot(&self, i: usize) -> Option<&Arc<Clip>> {
        self.bank.get(i)?.as_ref()
    }
    pub fn mode(&self, i: usize) -> Option<Mode> {
        self.slot(i).map(|c| c.cue().mode)
    }
    /// Quantization of a launch, or of leaving what plays now.
    pub fn quantum_of(&self, slot: Option<usize>) -> Quantum {
        self.quantum_by(slot, false)
    }
    /// The slot that plays once everything queued has happened.
    pub fn destined(&self) -> Option<usize> {
        match (self.pending.back(), &self.state) {
            (Some(e), _) => e.slot,
            (None, State::Playing(v)) => Some(v.slot),
            _ => None,
        }
    }
    /// The frame of the last transition, which may not have been heard yet.
    pub fn turned(&self) -> u64 {
        self.past.back().map_or(0, |p| p.0)
    }
    /// Whether anything is queued or launched on this track.
    pub fn busy(&self) -> bool {
        self.launched() || !self.pending.is_empty()
    }
    /// Until when this track needs the transport, if it knows an end.
    pub fn needs(&self) -> Option<u64> {
        let returns = |e: &Launch| e.slot.is_none() && !e.stop && !e.next;
        match self.pending.back() {
            Some(e) if returns(e) => Some(e.frame),
            Some(_) => None,
            None if self.launched() => None,
            None => Some(0),
        }
    }
    /// Where the clip that plays at `frame` has got to by then.
    fn position(&self, frame: u64) -> Option<At> {
        if let Some(e) = self.pending.iter().rev().find(|e| e.frame < frame) {
            let motion = Motion::new(e.clip.as_ref()?, e.bpm, e.rate);
            return reached(&motion, e.turn(), frame - e.frame);
        }
        match &self.state {
            State::Playing(v) => v.position(frame),
            _ => None,
        }
    }
    /// The event for a transition, with everything needed to print it.
    fn event(&self, slot: Option<usize>, stop: bool, frame: u64, replaced: Option<At>) -> Launch {
        self.event_by(slot, stop, frame, replaced, false)
    }
    /// The same the second way.
    fn event_by(
        &self,
        slot: Option<usize>,
        stop: bool,
        frame: u64,
        replaced: Option<At>,
        second: bool,
    ) -> Launch {
        let clip = slot.and_then(|j| self.slot(j)).cloned();
        let at = self.timeline(frame);
        let bpm = tempo::at(&self.sections, at).bpm_at(at);
        let mut e = Launch {
            track: self.track,
            slot,
            frame,
            first: frame,
            stop,
            bpm,
            rate: self.rate,
            hard: frame <= self.begin,
            second: second && clip.is_some(),
            under: self.under(slot, frame),
            ..Launch::default()
        };
        if let Some(c) = clip {
            let start = self.manner(c.cue(), second).start;
            e.clip = Some(c);
            self.aim(&mut e, start, replaced);
        }
        e
    }
    /// Replace whatever is queued by one transition.
    pub fn queue(&mut self, slot: Option<usize>, stop: bool, frame: u64) {
        self.queue_by(slot, stop, frame, false);
    }
    /// The same the second way.
    pub fn queue_by(&mut self, slot: Option<usize>, stop: bool, frame: u64, second: bool) {
        self.cancel(Some(frame));
        let e = self.event_by(slot, stop, frame, self.position(frame), second);
        self.tell(&e);
        self.pending.push_back(e);
    }
    /// Queue behind what already waits, for a recording that knows its plan.
    /// What was recorded goes on from its beginning.
    pub fn plan(&mut self, slot: Option<usize>, stop: bool, frame: u64) {
        while self.pending.back().is_some_and(|e| e.frame >= frame) {
            self.drop_last(Some(frame));
        }
        let mut e = self.event(slot, stop, frame, self.position(frame));
        if matches!(e.start, Start::Stopped | Start::Step) {
            self.aim(&mut e, Start::Beginning, None);
            e.sought = true;
        }
        self.tell(&e);
        self.pending.push_back(e);
    }
    fn drop_last(&mut self, except: Option<u64>) {
        if let Some(mut e) = self.pending.pop_back() {
            if Some(e.frame) != except {
                e.void = true;
                self.tell(&e);
            }
        }
    }
    /// The slot that plays now.
    pub fn playing(&self) -> Option<usize> {
        match &self.state {
            State::Playing(v) => Some(v.slot),
            _ => None,
        }
    }
    /// Queue the clip that plays once more, from this frame in it or where a
    /// launch would start.
    pub fn again(&mut self, from: Option<u64>, frame: u64) {
        let Some(slot) = self.playing().filter(|j| self.slot(*j).is_some()) else {
            return;
        };
        self.cancel(Some(frame));
        let mut e = self.event(Some(slot), false, frame, None);
        if e.start != Start::Legato {
            self.aim(&mut e, Start::Beginning, None);
        }
        e.sought = true;
        if let Some(from) = from {
            e.seek(from);
        }
        self.tell(&e);
        self.pending.push_back(e);
    }
    /// Whether the frames from here on were asked for before.
    pub fn decided(&self, frame: u64) -> bool {
        frame < self.time
    }
    /// The next frame where something else may play than now.
    pub fn next_turn(&self) -> Option<u64> {
        let (due, align) = match &self.state {
            State::Playing(v) => (v.due, v.align),
            _ => (None, None),
        };
        let queued = self.pending.front().map(|e| e.frame);
        due.into_iter().chain(align).chain(queued).min()
    }
    /// Where the next round of the clip that plays begins, if these slots have
    /// something else in store for it than settings of its launch.
    pub fn next_round(&self, slots: &[Option<Arc<Clip>>]) -> Option<u64> {
        let State::Playing(v) = &self.state else {
            return None;
        };
        let new = slots.get(v.slot)?.as_ref()?;
        let bare = |c: &Clip| Clip {
            launch: None,
            comment: String::new(),
            ..c.clone()
        };
        let motion = Motion::new(new, v.bpm, self.rate);
        if motion == v.motion && bare(new) == bare(&v.clip) {
            return None;
        }
        let round = v.motion.round(v.from, self.time.saturating_sub(v.at));
        let at = v.at + v.motion.plays(v.from, round);
        // A clip that is over has no more rounds.
        (at > self.time).then_some(at)
    }
    /// Other slots, while the one that plays keeps its clip for now.
    pub fn restock(&mut self, slots: &Slots, follow: u8) {
        let old = std::mem::replace(&mut self.bank, slots.clone());
        self.follow = follow;
        self.remember(&old);
        for i in 0..self.pending.len() {
            let Some(j) = self.pending[i].slot else {
                continue;
            };
            let e = self.renewed(&self.pending[i], j);
            if e != self.pending[i] && e.clip.is_some() {
                self.tell(&e);
                self.pending[i] = e;
            }
        }
    }
    /// Another version of the clip that plays, from the start of a round on.
    fn renew_round(&mut self, clip: Arc<Clip>, motion: Motion, bpm: Bpm, old: Option<Reel>) {
        let at = self.time;
        let State::Playing(v) = &self.state else {
            return;
        };
        let before = v.motion.turn(v.turn(), at - v.at);
        let from = clip.loop_range().0;
        let mut e = self.event(Some(v.slot), false, at, None);
        (e.second, e.start, e.under) = (v.second, v.start, v.under);
        // Nothing is faded, as between any two rounds.
        (e.hard, e.sought) = (true, true);
        (e.from, e.open, e.cycle) = (from, from, before.cycle.max(1));
        let same = motion == v.motion && (clip.offset, clip.len) == (v.clip.offset, v.clip.len);
        let mut v = v.clone();
        let waits = v.clip.cue() == clip.cue() && v.passed > 0 && v.due.is_some_and(|d| d > at);
        v.clip = clip;
        if same {
            // The plays that a next action waits for are counted on.
            e.bpm = v.bpm;
            if !waits {
                v.due = self.due_after(&mut v, at);
            }
        } else {
            (v.at, v.since, v.passed, v.bpm) = (at, at, 0, bpm);
            (v.from, v.open, v.cycle) = (e.from, e.open, e.cycle);
            (v.motion, v.joined) = (motion, false);
            v.due = self.due(&v);
            v.align = self.align(&v, at);
        }
        self.tell(&e);
        if self.past.len() == self.past.capacity() {
            self.past.pop_front();
        }
        self.past.push_back((at, self.state.clone()));
        self.turns += 1;
        // The hand-over away from an older version may still need its file.
        if let (Some(old), Some(t)) = (old, self.tails.last_mut()) {
            t.reel.get_or_insert(old);
        }
        self.state = State::Playing(v);
    }
    /// Forget everything queued. An event for frame `except` follows, so its
    /// predecessor there needs no word of its own.
    pub fn cancel(&mut self, except: Option<u64>) {
        while !self.pending.is_empty() {
            self.drop_last(except);
        }
    }

    /// Another one that plays the same from now on, for a chain that joins.
    pub fn beside(&self) -> Self {
        Self {
            sections: self.sections.clone(),
            road: self.road.clone(),
            bank: self.bank.clone(),
            state: self.state.clone(),
            tails: Vec::with_capacity(TAILS),
            spent: Vec::with_capacity(SPENT),
            past: self.past.clone(),
            pending: self.pending.clone(),
            take: None,
            spare: None,
            sounding: Vec::with_capacity(256),
            report: None,
            ..*self
        }
    }
    /// Give up the slots of a deck that never played.
    pub fn surrender(&mut self) -> (Slots, u8) {
        (std::mem::take(&mut self.bank), self.follow)
    }
    /// Keep only some of the tails.
    fn clear_tails(&mut self, on: impl Fn(&Tail) -> bool) {
        while let Some(k) = self.tails.iter().position(|t| !on(t)) {
            let over = self.tails.remove(k);
            self.spend(over);
        }
    }
    fn spend(&mut self, tail: Tail) {
        // Only what holds something, and no more than there is room for.
        if (tail.reel.is_some() || tail.clips.is_some()) && self.spent.len() < SPENT {
            self.spent.push(tail);
        }
    }
    /// Leave what is over to a deck that goes away.
    pub fn give_back(&mut self, old: &mut Self) {
        std::mem::swap(&mut self.spent, &mut old.spent);
    }
    fn begin_tail(&mut self, at: u64, reel: Option<Reel>, even: bool) {
        if self.tails.len() == self.tails.capacity() {
            let first = self.tails.remove(0);
            self.spend(first);
        }
        self.tails.push(Tail {
            state: self.state.clone(),
            since: at,
            rise: self.rise.filter(|_| !self.even),
            reel,
            clips: None,
            even,
        });
        self.rise = Some(at);
        self.even = even;
    }
    /// Make one transition. False if it changes nothing.
    fn enter(&mut self, mut e: Launch, frame: u64) -> bool {
        if e.next {
            return self.go_on(e);
        }
        let reel = self.spare.take();
        self.stale = false;
        self.keep_place(e.frame.max(frame));
        let same = |s: &State| match s {
            State::Arrangement => e.slot.is_none() && !e.stop,
            State::Stopped => e.stop,
            State::Playing(_) => false,
        };
        if same(&self.state) {
            return false;
        }
        let was = (e.turn(), e.frame, e.first, e.under, e.joins);
        if e.on.is_none() && !e.back {
            e.under = self.under(e.slot, e.frame);
        }
        if let Some(c) = e.clip.clone().filter(|_| e.slot.is_some()) {
            if matches!(e.start, Start::Stopped | Start::Step) && !e.sought {
                // The same where another clip came between queueing and now.
                let start = e.start;
                self.aim(&mut e, start, None);
            }
            let motion = Motion::new(&c, e.bpm, e.rate);
            let entry = motion.entry();
            if e.start == Start::Legato && !e.sought {
                // A next action may have come between queueing and now.
                if let State::Playing(v) = &self.state {
                    match v.position(e.frame) {
                        Some(at) => e.join(&motion, at),
                        None => {
                            (e.from, e.open, e.cycle, e.joins) = (entry, entry, 0, false);
                            e.first = e.frame;
                        }
                    }
                }
            }
            if e.frame < frame {
                // Announced too late. Join in where it would be by now.
                (e.from, e.open, e.cycle) = reached(&motion, e.turn(), frame - e.frame)
                    .map_or((entry, entry, 0), |at| (at.pos, at.open, at.cycle));
            }
        }
        e.frame = e.frame.max(frame);
        if was != (e.turn(), e.frame, e.first, e.under, e.joins) {
            if was.1 != e.frame {
                self.tell(&Launch {
                    void: true,
                    frame: was.1,
                    ..e.clone()
                });
            }
            self.tell(&e);
        }
        if e.hard {
            self.rise = None;
        } else {
            self.begin_tail(e.frame, reel, false);
        }
        self.turns += 1;
        if self.past.len() == self.past.capacity() {
            self.past.pop_front();
        }
        self.past.push_back((e.frame, self.state.clone()));
        let gone = e.gone;
        self.state = match (e.slot, e.clip) {
            (Some(slot), Some(clip)) => {
                let motion = Motion::new(&clip, e.bpm, e.rate);
                let mut v = Voice {
                    slot,
                    motion,
                    at: e.frame,
                    from: e.from,
                    open: e.open,
                    cycle: e.cycle,
                    bpm: e.bpm,
                    joined: e.joins,
                    first: e.first,
                    due: None,
                    passed: 0,
                    since: e.frame,
                    before: e.on.map_or(0, |on| on.before),
                    second: e.second,
                    start: e.start,
                    under: e.under,
                    began: match &self.state {
                        State::Playing(old) if e.on.is_some() => old.began,
                        _ => e.frame,
                    },
                    align: None,
                    clip,
                };
                v.align = self.align(&v, e.frame);
                v.due = match e.on {
                    Some(on) => on.due,
                    None => self.due(&v),
                };
                State::Playing(v)
            }
            (Some(_), None) => State::Stopped,
            _ if e.stop => State::Stopped,
            _ => State::Arrangement,
        };
        if let Some(after) = gone {
            self.release(after);
        }
        true
    }
    /// What its waits go by.
    fn ways(&self) -> Ways<'_> {
        Ways {
            road: &self.road,
            quantum: self.quantum,
            follow: self.follow,
        }
    }
    fn due(&self, v: &Voice) -> Option<u64> {
        self.ways().due(v.clip.cue(), &v.motion, v.wait())
    }
    fn due_after(&self, v: &mut Voice, at: u64) -> Option<u64> {
        let mut w = v.wait();
        let due = self.ways().due_after(v.clip.cue(), &v.motion, &mut w, at);
        (v.passed, v.since) = (w.passed, w.since);
        due
    }
    fn random(&mut self, n: usize) -> usize {
        draw(&mut self.seed, n)
    }
    /// Resolve the next action of the clip that has played long enough. None
    /// lets it go on.
    fn successor(&mut self) -> Option<(Option<usize>, bool)> {
        let State::Playing(v) = &self.state else {
            return None;
        };
        let j = v.slot;
        let (first, second, chance) = {
            let cue = v.clip.cue();
            (cue.next, cue.second, cue.chance)
        };
        // Drawn only where there is a choice, as every number is used up.
        let next = match first {
            Some(_) if chance < 100 && self.random(100) >= chance as usize => {
                // None of the two happens: it goes on for another while.
                Some(second?)
            }
            next => next,
        };
        let Some(next) = next else {
            // The older track setting: the next filled slot, then return.
            let later = (j + 1)..self.bank.len();
            let slot = (self.follow == 2)
                .then(|| later.into_iter().find(|&n| self.slot(n).is_some()))
                .flatten();
            return Some((slot, false));
        };
        let filled = |i: &usize| self.slot(*i).is_some();
        let lo = (0..j).rev().take_while(filled).last().unwrap_or(j);
        let hi = (j + 1..self.bank.len()).take_while(filled).last();
        let hi = hi.unwrap_or(j);
        let slot = match next {
            After::Stop => return Some((None, true)),
            After::Return => return Some((None, false)),
            After::Again => j,
            After::Next => (j < hi).then_some(j + 1)?,
            After::Previous => (j > lo).then(|| j - 1)?,
            After::First => lo,
            After::Last => hi,
            After::RoundRobin if j == hi => lo,
            After::RoundRobin => j + 1,
            After::Random => lo + self.random(hi - lo + 1),
            After::Other if lo == hi => return None,
            After::Other => {
                let pick = lo + self.random(hi - lo);
                pick + usize::from(pick >= j)
            }
        };
        Some((Some(slot), false))
    }
    /// Make every transition up to frame `at`, and return the next one or
    /// `limit`. Explicit launches win over next actions on the same frame.
    pub fn advance(&mut self, at: u64, limit: u64, mut notes: Option<&mut notes::Notes>) -> u64 {
        self.again = at < self.time && self.past.back().is_some_and(|p| p.0 >= at);
        if self.again {
            // All of this was decided before. Only the notes are new to it.
            let last = self.past.back().is_some_and(|p| p.0 == at);
            if let Some(notes) = notes.filter(|_| self.past.iter().any(|p| p.0 == at)) {
                let next = if last { self.following(at) } else { Next::New };
                notes.transition(at, next);
            }
            let turns = self.past.iter().map(|p| p.0).filter(|f| *f > at);
            return turns.fold(limit.min(self.time), u64::min);
        }
        loop {
            let (mut turned, mut changed) = (false, false);
            while self.pending.front().is_some_and(|e| e.frame <= at) {
                let e = self.pending.pop_front().unwrap();
                changed |= self.enter(e, at);
                turned = true;
            }
            let due = match &self.state {
                State::Playing(v) => v.due,
                _ => None,
            };
            if due.is_some_and(|d| d <= at) {
                match self.successor() {
                    Some((slot, stop)) => {
                        // Nothing queued lies between, so this is what plays.
                        let old = match &self.state {
                            State::Playing(v) => v.position(at),
                            _ => None,
                        };
                        let mut e = self.event(slot, stop, at, old);
                        self.make_up(&mut e);
                        self.forget_next(at);
                        self.tell(&e);
                        changed |= self.enter(e, at);
                        turned = true;
                    }
                    None => {
                        self.wait_on(at);
                        self.freshen(at);
                    }
                }
            }
            if !turned {
                if let Some(e) = self.out_of_step(at) {
                    self.tell(&e);
                    changed |= self.enter(e, at);
                    turned = true;
                }
            }
            if turned {
                if let Some(notes) = notes.as_deref_mut().filter(|_| changed) {
                    notes.transition(at, self.following(at));
                }
                continue;
            }
            let due = due.filter(|d| *d > at);
            let next = self.pending.front().map(|e| e.frame);
            let align = match &self.state {
                State::Playing(v) => v.align,
                _ => None,
            };
            let until = due.into_iter().chain(next).chain(align).fold(limit, u64::min);
            self.time = self.time.max(until);
            return until.max(at + 1).min(limit);
        }
    }
    /// Nothing came of a next action. Where that was up to chance, or the
    /// action itself may turn out otherwise, there is another one later.
    fn wait_on(&mut self, at: u64) {
        let State::Playing(v) = &self.state else {
            return;
        };
        let mut v = v.clone();
        let mut w = v.wait();
        v.due = self.ways().passed(v.clip.cue(), &v.motion, &mut w, at);
        (v.passed, v.since) = (w.passed, w.since);
        self.state = State::Playing(v);
    }
    /// It goes on after all, in its newest version.
    fn freshen(&mut self, at: u64) {
        if !std::mem::take(&mut self.stale) {
            return;
        }
        let State::Playing(v) = &self.state else {
            return;
        };
        self.time = self.time.max(at);
        self.waited = Some(v.motion.turn(v.turn(), at - v.at).since == 0);
        let (bank, take) = (self.bank.clone(), self.take.take());
        self.install(bank, self.follow, take, None, true);
        self.waited = None;
    }
    /// What the notes go on with after a transition at `at`.
    fn following(&self, at: u64) -> Next<'_> {
        let v = match &self.state {
            State::Arrangement => return Next::Back(self.shift),
            State::Playing(v) if v.joined && v.at == at => v,
            _ => return Next::New,
        };
        if v.clip.audio {
            return Next::New;
        }
        v.rounds(at)
            .next()
            .map_or(Next::New, |r| Next::Joins(&v.clip, r, v.first))
    }
    /// Go through the transitions of frames that were not rendered.
    pub fn catch_up(&mut self, end: u64) {
        while self.time < end {
            let at = self.time;
            self.time = self.advance(at, end, None).max(at + 1);
        }
        let blend = self.rate.long(BLEND);
        self.clear_tails(|t| t.since + blend > end);
    }
    /// Add frames `from..to` to `dst`. No transition lies between them.
    #[allow(clippy::too_many_arguments)]
    pub fn mix(
        &mut self,
        (from, to): (u64, u64),
        clips: &[Clip],
        reel: &mut Reel,
        notes: Option<&mut notes::Notes>,
        (audio, first): (bool, usize),
        aside: Option<&mut Aside>,
        dst: &mut [f32],
    ) -> Result<()> {
        let back = self.past.iter().find(|p| p.0 > from);
        let state = back.map_or(&self.state, |p| &p.1);
        let rise = self.rise.map(|at| (at, self.even));
        let rise = rise.filter(|r| r.0 <= from);
        let (rate, blend) = (self.rate, self.rate.long(BLEND));
        if rise.is_some_and(|(at, _)| at + blend <= from) {
            self.rise = None;
        }
        let ramps = |at: u64| -> Ramps {
            let ramp = rise.filter(|(since, _)| at < since + blend);
            [
                ramp.map(|(since, even)| Ramp {
                    age: at.saturating_sub(since),
                    out: false,
                    even,
                    rate,
                }),
                None,
            ]
        };
        let mut span = Span {
            range: (from, to),
            shift: self.shift,
            lap: self.lap,
            song: (self.play, &self.sections),
            clips,
            sounding: Some(&mut self.sounding),
            reel,
            take: self.take.as_mut(),
            audio,
            aside,
            first,
            dst,
        };
        span.lay(state, notes, ramps)?;
        for tail in &mut self.tails {
            let end = (tail.since + blend).min(to);
            let yet = tail.since > from;
            if end <= from || yet || matches!(tail.state, State::Stopped) {
                continue;
            }
            let ramps = |at: u64| -> Ramps {
                [
                    tail.rise.map(|since| Ramp {
                        age: at.saturating_sub(since),
                        out: false,
                        even: false,
                        rate,
                    }),
                    Some(Ramp {
                        age: at.saturating_sub(tail.since),
                        out: true,
                        even: tail.even,
                        rate,
                    }),
                ]
            };
            let old = tail.reel.is_some();
            Span {
                range: (from, end),
                shift: self.shift,
                lap: self.lap,
                song: (self.play, &self.sections),
                clips: tail.clips.as_deref().unwrap_or(clips),
                sounding: None,
                reel: tail.reel.as_mut().unwrap_or(&mut *span.reel),
                take: if old { None } else { span.take.as_deref_mut() },
                audio,
                aside: span.aside.as_deref_mut(),
                first,
                dst: &mut span.dst[..(end - from) as usize * 2],
            }
            .lay(&tail.state, None, ramps)?;
        }
        self.clear_tails(|t| t.since + blend > to);
        Ok(())
    }

    /// Where a clip of the old bank is now. Scenes may have been added, moved
    /// or removed around it, and a playing clip goes with its slot.
    fn home(&self, old: &[Option<Arc<Clip>>], slot: usize, clip: &Clip) -> usize {
        let holds = |c: Option<&Arc<Clip>>| c.is_some_and(|c| **c == *clip);
        if holds(self.slot(slot)) {
            return slot;
        }
        let before = |k: usize| old.get(k).and_then(Option::as_ref);
        // Only a place where it is new. A copy that was there is another clip.
        (0..self.bank.len())
            .filter(|&k| holds(self.slot(k)) && !holds(before(k)))
            .min_by_key(|k| k.abs_diff(slot))
            .unwrap_or(slot)
    }
    /// Change the slots as `install` does, and hand over from the clips and the
    /// file of another graph where the stretch of a sound has changed, or where
    /// an edit of the arrangement is heard right now.
    pub fn restretch(
        &mut self,
        bank: Slots,
        follow: u8,
        (reel, next): (&mut Reel, &Reel),
        clips: (&mut Vec<Clip>, &[Clip]),
    ) {
        let other = |a: &Clip, b: &Clip| {
            let (a, b) = (a.pieces(), b.pieces());
            if a.len() == b.len() {
                return a.iter().zip(b).any(|(a, b)| a.elastic != b.elastic);
            }
            // Longer or shorter, an event with a rate has another number of
            // attacks, which all play the same sound.
            fn runs(p: &[Clip]) -> impl Iterator<Item = &Option<session::elastic::Warp>> {
                p.chunk_by(|a, b| a.elastic == b.elastic).map(|c| &c[0].elastic)
            }
            runs(a).count() == runs(b).count() && runs(a).ne(runs(b))
        };
        let slots = self.bank.iter().zip(bank.iter());
        let changed = clips.0.len() == clips.1.len()
            && clips.0.iter().zip(clips.1).any(|(a, b)| other(a, b))
            || slots.flat_map(|(a, b)| a.as_ref().zip(b.as_ref())).any(|(a, b)| other(a, b));
        let edited = matches!(self.state, State::Arrangement) && {
            let from = self.time.saturating_sub(self.shift);
            let range = (from, from + self.rate.long(BLEND));
            !alike(clips.0, clips.1, range, |c, (a, b)| next.same(reel, c, a, b))
        };
        if !changed && !edited {
            return self.install(bank, follow, None, None, false);
        }
        let at = self.time;
        self.install(bank, follow, None, Some(reel.leave()), false);
        let last = self.tails.last_mut();
        if let Some(t) = last.filter(|t| t.since == at && t.reel.is_some()) {
            t.clips = Some(std::mem::take(clips.0));
        }
    }
    /// Two changes may come before the next frame is played. Then the clip has
    /// not gone on in the first version yet, and goes over to the second one
    /// from what still plays. Returns the file that this is read from.
    fn retract(&mut self) -> Option<Reel> {
        let State::Playing(v) = &self.state else {
            return None;
        };
        let e = self.pending.front()?;
        if !(e.joins && e.slot == Some(v.slot) && e.frame == self.time) {
            return None;
        }
        let mut e = self.pending.pop_front()?;
        e.void = true;
        self.tell(&e);
        self.spare.take()
    }
    /// Change the slots under whatever plays. `old` is the file that was read
    /// until now, if there is a new one. `same` promises that the new one still
    /// holds the same audio in the same place.
    pub fn install(
        &mut self,
        bank: Slots,
        follow: u8,
        take: Option<Take>,
        old: Option<Reel>,
        same: bool,
    ) {
        // A take that joins its track goes on with the same samples, and the
        // old file never held them.
        let taken = self.take.as_ref().map(|t| t.slot);
        let joins = matches!(&self.state, State::Playing(v) if Some(v.slot) == taken);
        let (old, same) = (old.filter(|_| !joins), same || joins);
        if old.is_some() && !same {
            // A hand-over still under way may need what the new file lacks.
            self.clear_tails(|t| t.reel.is_some());
        }
        let old = self.retract().or(old);
        let bank = std::mem::replace(&mut self.bank, bank);
        self.follow = follow;
        self.take = take;
        self.remember(&bank);
        for mut e in std::mem::take(&mut self.pending) {
            if let (Some(j), Some(clip)) = (e.slot, &e.clip) {
                let j = self.home(&bank, j, clip);
                if self.slot(j).is_none() {
                    e.void = true;
                    self.tell(&e);
                    continue;
                }
                let new = self.renewed(&e, j);
                if new != e {
                    self.tell(&new);
                    e = new;
                }
            }
            self.pending.push_back(e);
        }
        let at = self.time;
        let State::Playing(v) = &self.state else {
            if old.is_some() && !same && at > self.begin {
                self.begin_tail(at, old, true);
            }
            return;
        };
        if self.waited.is_some() && self.next_turn().is_some_and(|next| next <= at) {
            // It is over here, unless its next action lets it go on.
            (self.spare, self.stale) = (old, true);
            return;
        }
        let mut v = v.clone();
        let home = self.home(&bank, v.slot, &v.clip);
        let moved = home != v.slot;
        if moved {
            // The same sound under another number, for whoever shows it.
            let mut e = self.event(Some(home), false, at, None);
            (e.second, e.start, e.under) = (v.second, v.start, v.under);
            match v.position(at) {
                Some(p) => (v.from, v.open, v.cycle) = (p.pos, p.open, p.cycle),
                None => v.from = v.clip.len,
            }
            // For the notes nothing begins here: it is still the same play.
            (v.at, v.slot, v.joined) = (at, home, false);
            (e.from, e.open, e.cycle, e.hard) = (v.from, v.open, v.cycle, true);
            e.first = v.first;
            self.tell(&e);
        }
        let Some(clip) = self.slot(v.slot).cloned() else {
            let e = self.event(None, true, at, None);
            self.tell(&e);
            self.pending.push_front(e);
            self.spare = old;
            return;
        };
        let bpm = {
            let at = self.timeline(v.at);
            tempo::at(&self.sections, at).bpm_at(at)
        };
        let motion = Motion::new(&clip, bpm, self.rate);
        if self.waited == Some(true) {
            return self.renew_round(clip, motion, bpm, old);
        }
        let region = |c: &Clip| {
            let level = c.level.clone();
            (c.offset, c.len, c.fade_in, c.fade_out, c.silent, level)
        };
        if region(&clip) == region(&v.clip) && motion == v.motion {
            if old.is_some() && !same {
                self.begin_tail(at, old, true);
            }
            let same = v.clip.cue() == clip.cue() && v.passed > 0;
            v.motion = motion;
            v.clip = clip;
            let waits = same && v.due.is_some_and(|d| d > at);
            if !moved && !waits {
                // Changed next actions count from the launch, and one whose
                // time has passed comes with the end of this round.
                v.due = self.due_after(&mut v, at);
            }
            self.state = State::Playing(v);
            return;
        }
        // Another part of the audio. Go on from the same position in it.
        let position = v.position(at);
        let mut e = self.event(Some(v.slot), false, at, None);
        (e.second, e.under) = (v.second, v.under);
        match (v.start, position) {
            (Start::Step, _) => self.aim(&mut e, Start::Step, None),
            (start, Some(position)) => {
                self.aim(&mut e, start, None);
                e.join(&motion, position);
                // It keeps its place, wherever a launch would start now.
                e.sought = start == Start::Stopped;
            }
            (start, None) => e.start = start,
        }
        self.tell(&e);
        self.pending.push_front(e);
        self.spare = old;
    }
}
/// The next number below `n`.
pub(super) fn draw(seed: &mut u64, n: usize) -> usize {
    // SplitMix64: any seed will do, and tests can repeat it.
    *seed = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut x = *seed;
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    ((x ^ (x >> 31)) % n as u64) as usize
}

/// One stretch of frames and what it can read from.
struct Span<'a> {
    range: (u64, u64),
    shift: u64,
    /// The loop the timeline runs in.
    lap: Option<Lap>,
    song: (Play, &'a [Section]),
    clips: &'a [Clip],
    /// Where events with curves are told, by whoever plays them now.
    sounding: Option<&'a mut Vec<Sounding>>,
    reel: &'a mut Reel,
    take: Option<&'a mut Take>,
    /// Whether clips on the main way are heard: not where something plays the
    /// notes instead.
    audio: bool,
    /// Where the others go, whose first sample for this stretch is `first`.
    aside: Option<&'a mut Aside>,
    first: usize,
    dst: &'a mut [f32],
}
impl Span<'_> {
    /// Where a clip is added, for some samples of the stretch. None if nobody
    /// hears it.
    fn room(&mut self, c: &Clip, part: std::ops::Range<usize>) -> Option<(&mut [f32], &mut Reel)> {
        let there = self.first + part.start..self.first + part.end;
        let dst = match (Entry::of(c), &mut self.aside) {
            (Entry::Main, _) => self.audio.then(|| &mut self.dst[part])?,
            (Entry::Beside, Some(aside)) => aside.beside.part(there),
            (Entry::Past, Some(aside)) => aside.past.part(there),
            (_, None) => return None,
        };
        Some((dst, &mut *self.reel))
    }
    fn lay(
        &mut self,
        state: &State,
        mut notes: Option<&mut notes::Notes>,
        ramps: impl Fn(u64) -> Ramps,
    ) -> Result<()> {
        let (from, to) = self.range;
        let part = |a: u64, b: u64| (a - from) as usize * 2..(b - from) as usize * 2;
        if let Some(notes) = notes.as_deref_mut() {
            notes.arranged(matches!(state, State::Arrangement).then_some(self.shift));
        }
        match state {
            State::Stopped => {}
            State::Arrangement => {
                for c in self.clips.iter().filter(|c| !c.silent) {
                    let (start, end) = (c.start + self.shift, c.end() + self.shift);
                    let (a, b) = (from.max(start), to.min(end));
                    if a >= b {
                        continue;
                    }
                    let offset = c.offset + a - start;
                    if let Some(notes) = notes.as_deref_mut() {
                        if c.sounds_notes() {
                            notes.clip(c, a, b, offset, self.shift)?;
                        }
                    }
                    if let Some(t) = c.tag.as_ref().filter(|t| !t.carry.is_empty()) {
                        tell(&mut self.sounding, (a, b), start as i64 - t.gone as i64, t.carry, None);
                    }
                    if let Some((dst, reel)) = self.room(c, part(a, b)) {
                        reel.lay(c, None, a, offset, dst, ramps(a))?;
                    }
                }
            }
            State::Playing(v) if !v.clip.silent => {
                let mut at = from;
                while at < to {
                    let age = at.saturating_sub(v.at);
                    let Some(step) = v.motion.at(v.from, age) else {
                        break;
                    };
                    let end = to.min(at + step.run);
                    let offset = v.clip.offset + step.pos;
                    if let Some(notes) = notes.as_deref_mut().filter(|_| !step.held && !v.clip.audio)
                    {
                        if notes.live() {
                            let since = (v.first, self.lap);
                            notes.play(&v.clip, v.rounds(at.max(v.at)), at, since);
                            at = end;
                            continue;
                        }
                        if step.wrapped {
                            notes.transition(at, Next::New);
                        }
                        let (a, b) = step.bounds;
                        let bounds = (v.clip.offset + a, v.clip.offset + b);
                        notes.span(bounds, at, end, offset)?;
                    }
                    let mut take = self.take.take();
                    let mine = take.as_mut().filter(|t| t.slot == v.slot);
                    match (mine, self.room(&v.clip, part(at, end))) {
                        (_, None) => {}
                        (Some(take), Some((dst, _))) => {
                            take.lay(&v.clip, offset, dst, ramps(at))?
                        }
                        (None, Some(_)) => {
                            let pass = v.pass(at, (self.song.0, self.song.1, self.lap));
                            let pass = pass.as_ref();
                            if let Some(r) = v.clip.reel.as_ref().filter(|r| r.carrying()) {
                                let by = at as i64 - offset as i64;
                                let range = (offset, offset + end - at);
                                let tempo = 1. / v.bpm.beat_at(self.song.1[0].rate);
                                r.each_carried(pass, range, |(a, b), since, carry| {
                                    let here = |x: u64| (x as i64 + by) as u64;
                                    let since = since as i64 + by;
                                    let range = (here(a), here(b));
                                    tell(&mut self.sounding, range, since, carry, Some(tempo));
                                });
                            }
                            if let Some((dst, reel)) = self.room(&v.clip, part(at, end)) {
                                reel.lay(&v.clip, pass, at, offset, dst, ramps(at))?;
                            }
                        }
                    }
                    self.take = take;
                    at = end;
                }
            }
            State::Playing(_) => {}
        }
        Ok(())
    }
}
/// Take down an event that carries curves, which plays between two performance
/// frames and began at `since`. `tempo` is its own, or that of the song.
fn tell(
    all: &mut Option<&mut Vec<Sounding>>,
    (from, to): (u64, u64),
    since: i64,
    carry: Carry,
    tempo: Option<f64>,
) {
    if let Some(all) = all.as_mut().filter(|all| all.len() < all.capacity()) {
        all.push(Sounding {
            from,
            to,
            since,
            carry,
            clock: tempo.map_or(Clock::Song(0.), Clock::Own),
        });
    }
}
impl Deck {
    /// The events with curves of what was played since this was forgotten. The
    /// song is `shift` frames behind the performance.
    pub fn sounding(&mut self, map: &[Section], shift: u64) -> &[Sounding] {
        for e in &mut self.sounding {
            if let Clock::Song(beat) = &mut e.clock {
                *beat = session::tempo::beat(map, (e.since - shift as i64) as f64);
            }
        }
        &self.sounding
    }
    pub fn forget(&mut self) {
        self.sounding.clear();
    }
}
