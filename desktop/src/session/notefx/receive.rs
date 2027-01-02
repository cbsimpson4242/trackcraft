// SPDX-License-Identifier: GPL-3.0-or-later
//! Notes that reach a chain from elsewhere while it plays: those of another
//! track, or those that the engine finds in a sound.
//!
//! Such notes belong to no clip, so a pass of their own takes them, which goes
//! on for as long as the track plays. The engine plays the other track's notes
//! once more beside this one, so they are in time to the frame, and nobody
//! waits for another thread. See `audio::guests`.
use super::{more::*, pass::Setup, *};

pub(super) const TRACK: usize = 0;
pub(super) const FROM: usize = 1;
const VELOCITY: usize = 2;
const OWN: usize = 3;
pub(super) const SPECS: &[Spec] = &[
    spec("Track", (0, i16::MAX), 0, 1, Show::Named("None")),
    choice("Take them", &["As played", "As written"]),
    percent("Velocity", (0, 200), 100),
    choice("Notes here", &["Play too", "Leave out"]),
];
pub const LOOP: &str = "These tracks would play each other's notes in a circle";

/// A device that takes the notes of another track.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Post {
    /// Its place in the chain, as the engine counts them.
    pub place: usize,
    /// The routing identity of the other track.
    pub from: u16,
    /// Without the note effects of that one.
    pub written: bool,
}
impl Chain {
    /// Every receiver that is on, with all that is around it.
    pub fn posts(&self) -> Vec<Post> {
        fn walk(c: &Chain, first: usize, out: &mut Vec<Post>) {
            for (place, d) in c.placed(first).filter(|x| x.1.plays()) {
                if d.kind == Kind::Receiver && d.get(TRACK) > 0 {
                    out.push(Post {
                        place,
                        from: d.get(TRACK) as u16,
                        written: d.get(FROM) != 0,
                    });
                }
                d.chains.iter().for_each(|c| walk(c, place + 1, out));
            }
        }
        let mut out = vec![];
        walk(self, 0, &mut out);
        out
    }
}
impl Session {
    /// What the receivers of a track listen to, on every level of it, and
    /// whether they want the notes as they are written.
    pub fn posts(&self, track: usize) -> Vec<(usize, bool)> {
        let lanes = self.tracks.get(track).map(|t| t.lane.lanes());
        let chains = lanes
            .into_iter()
            .flatten()
            .filter_map(|l| l.sequence.as_ref());
        let posts = chains.flat_map(|q| q.fx.posts());
        let at = |p: Post| {
            let mut all = self.tracks.iter();
            Some((all.position(|t| t.lane.routing.id == p.from)?, p.written))
        };
        posts.filter_map(at).collect()
    }
    /// Whether the notes of a track come from that track alone.
    #[allow(dead_code)] // Classic has no list of tracks to hear.
    pub fn posts_alone(&self, track: usize) -> bool {
        self.posts(track).is_empty()
    }
    /// Reject receivers that would hear their own notes again.
    pub fn check_posts(&self) -> Result<()> {
        // One that takes notes as they are written hears nothing further.
        let all: Vec<_> = (0..self.tracks.len()).map(|i| self.posts(i)).collect();
        if all.iter().all(Vec::is_empty) {
            return Ok(());
        }
        let mut free: Vec<bool> = vec![false; all.len()];
        for _ in 0..all.len() {
            for i in 0..all.len() {
                free[i] |= all[i]
                    .iter()
                    .all(|(k, written)| *written && *k != i || free[*k]);
            }
        }
        ensure!(free.iter().all(|x| *x), LOOP);
        Ok(())
    }
}

/// A note from elsewhere, or its end, by the frame on which it is due.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Told {
    pub frame: u64,
    /// Ties the end to the attack.
    pub id: u64,
    pub on: bool,
    pub key: u8,
    pub velocity: u8,
    pub channel: u8,
    pub expression: Expression,
    /// Frames a slide in the expression takes.
    pub glide: u64,
}

/// The device itself.
pub(super) struct Receiver {
    given: Vec<Event>,
    /// Those of its notes that sound.
    held: Vec<u64>,
    own: bool,
    velocity: i16,
    /// Notes of the chain that were let through.
    through: Vec<u64>,
}
impl Receiver {
    pub fn new(m: &Make) -> Self {
        let mut out = Self {
            given: Vec::with_capacity(QUEUE),
            held: Vec::with_capacity(HELD),
            own: true,
            velocity: 100,
            through: Vec::with_capacity(HELD),
        };
        out.turn(m);
        out
    }
}
impl Extra for Receiver {
    fn take(&mut self, e: Event, _: &Now, out: &mut Vec<Event>) {
        match e.act {
            Act::On => {
                if self.own && self.through.len() < HELD {
                    self.through.push(e.id);
                    out.push(e);
                }
            }
            Act::Off => {
                if let Some(i) = self.through.iter().position(|id| *id == e.id) {
                    self.through.swap_remove(i);
                    out.push(e);
                }
            }
            _ => out.push(e),
        }
    }
    fn due(&self) -> Option<Time> {
        self.given.first().map(|e| e.at)
    }
    fn play(&mut self, t: Time, _: &Now, out: &mut Vec<Event>) {
        let n = self.given.partition_point(|e| e.at <= t);
        for e in self.given.drain(..n) {
            match e.act {
                Act::On => {
                    let velocity = e.velocity as f32 * self.velocity as f32 / 100.;
                    if velocity >= 0.5 && self.held.len() < HELD {
                        self.held.push(e.id);
                        out.push(Event {
                            velocity: loud(velocity),
                            ..e
                        });
                    }
                }
                _ => {
                    if let Some(i) = self.held.iter().position(|id| *id == e.id) {
                        self.held.swap_remove(i);
                        out.push(e);
                    }
                }
            }
        }
    }
    fn idle(&self) -> bool {
        self.given.is_empty()
    }
    fn reset(&mut self) {
        self.given.clear();
        self.held.clear();
        self.through.clear();
    }
    fn turn(&mut self, m: &Make) {
        self.velocity = m.d.get(VELOCITY);
        self.own = m.d.get(OWN) == 0;
    }
    fn give(&mut self, e: Event) {
        if self.given.len() < QUEUE {
            let at = self.given.partition_point(|x| *x <= e);
            self.given.insert(at, e);
        }
    }
}

/// Frames that the times of a pass stand for, where notes came from elsewhere.
/// A time is coarser than a frame in slow songs.
pub(super) struct Exact(Vec<(Time, u64, bool, u64)>);
impl Exact {
    const MOST: usize = 512;
    pub fn new() -> Self {
        Self(Vec::with_capacity(Self::MOST))
    }
    fn note(&mut self, e: &Event, frame: u64) {
        if self.0.len() == Self::MOST {
            self.0.drain(..Self::MOST / 2);
        }
        self.0.push((e.at, e.id, e.act == Act::On, frame));
    }
    pub fn frame(&self, e: &Event) -> Option<u64> {
        let near = || self.0.iter().rev().filter(|x| x.0 == e.at);
        let own = near().find(|x| (x.1, x.2) == (e.id, e.act == Act::On));
        let kind = || near().find(|x| x.2 == (e.act == Act::On));
        own.or_else(kind).map(|x| x.3)
    }
}
impl Plan {
    /// Whether a device takes notes from another track.
    pub fn receives(&self) -> bool {
        !self.fx.posts().is_empty()
    }
    /// The plan of notes that are always played, whatever is done to them.
    pub fn always(s: &Session, t: &Track, sections: Arc<[Section]>) -> Result<Self> {
        let seq = t.sequence()?;
        Ok(Self {
            chords: Self::listen(s, t, &seq.fx, &sections),
            ..Self::within(s, t, &seq, sections)
        })
    }
    /// A pass without notes that takes them from elsewhere and never ends. The
    /// song begins at frame `zero` of the clock, and it is `now`.
    pub fn open(&self, zero: u64, now: u64) -> Pass {
        self.opened(zero, now, hash(self.seed, 0x0FE2))
    }
    /// The same for what is played by hand. Its dice are those that a clip has
    /// when it plays for the first time.
    pub fn by_hand(&self, zero: u64, now: u64) -> Pass {
        self.opened(zero, now, hash(hash(self.seed, 0), 0xF0))
    }
    fn opened(&self, zero: u64, now: u64, seed: u64) -> Pass {
        // Its notes lie anywhere on the timeline, so it runs along all of it.
        let flow = Flow::whole(&self.sections);
        let timing = self.straight.along(flow.as_ref());
        let span = Span {
            start: zero,
            from: 0,
            to: 2 * self.rate().most(),
            cycle: 0,
            straight: true,
            song: Song::default(),
            pass: 0,
            spot: Spot::default(),
            grid: self.rate().into(),
        };
        let first = timing.time(now.saturating_sub(zero));
        let chords = self.chords.iter();
        let chords = chords.map(|(id, list)| (*id, self.chords(list, &span, &timing)));
        let setup = Setup {
            fx: self.fx.clone(),
            moving: self.moving.clone(),
            seed,
            bpm: self.bpm,
            rate: self.rate(),
            flow,
            chords: chords.collect(),
            keys: self.keys(&span, &timing),
            songs: Arc::from([]),
            opens: false,
            first,
            skip: Some(first),
        };
        Pass::opened(setup, timing, span, first)
    }
}
impl Engine {
    /// A note for the receiver at this place.
    pub(super) fn give(&mut self, place: usize, e: Event) {
        let to = place as u64 + 1;
        self.stages.iter_mut().for_each(|s| s.give(to, e));
    }
}
impl Stage {
    fn give(&mut self, place: u64, e: Event) {
        if self.place == place {
            self.extra.iter_mut().for_each(|x| x.give(e));
        }
        let inside = self.nest.iter_mut().flat_map(|n| n.stages());
        inside.for_each(|s| s.give(place, e));
    }
}
impl Pass {
    /// The tick at which a recording would have a note that begins at this
    /// frame of the clock.
    pub fn tick(&self, frame: u64) -> u64 {
        let local = (frame + self.span.from).saturating_sub(self.span.start);
        (self.timing.time(local).max(0) as u64 + SUB as u64 / 2) / SUB as u64
    }
    /// Hand it a note that comes in at a receiver, or ahead of all devices. It
    /// must not lie before what has been played.
    pub fn give(&mut self, place: Option<usize>, t: &Told) {
        let Some(exact) = &mut self.exact else {
            return;
        };
        let local = (t.frame + self.span.from).saturating_sub(self.span.start);
        let mut at = self.timing.time(local);
        if self.timing.frame(at) > local {
            at -= 1;
        }
        let at = at.max(self.now);
        let scale = SUB as f64 / self.timing.scale;
        let e = match t.on {
            true => Event {
                channel: t.channel,
                expression: t.expression,
                glide: ((t.glide as f64 * scale) as u32).max(1),
                ..Event::on(at, t.id, t.key, t.velocity, 0)
            },
            false => Event::off(at, t.id),
        };
        exact.note(&e, t.frame);
        match place {
            Some(place) => self.engine.give(place, e),
            None => {
                self.input.drain(..self.next);
                self.next = 0;
                // Every attack that finds room leaves some for its end.
                let room = if t.on { QUEUE - HELD } else { QUEUE };
                if self.input.len() < room {
                    let i = self.input.partition_point(|x| *x <= e);
                    self.input.insert(i, e);
                }
            }
        }
    }
}
