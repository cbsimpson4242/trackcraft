// SPDX-License-Identifier: GPL-3.0-or-later
//! One play of a clip on its way through the effects: what the engine makes of
//! its notes, handed out in timeline frames.
use super::*;
use std::{cell::RefCell, collections::VecDeque};

/// Work in short stretches, however far a seek jumps.
const STRIDE: Time = PPQ as Time * SUB;
/// Controllers that wait for an engine that runs behind.
const DIALS: usize = 256;
/// Values of moving settings that are kept in case a pass has to come all the
/// way again.
const KEPT: usize = 4096;

/// Everything the engine of a pass is made from.
pub(super) struct Setup {
    pub fx: Chain,
    pub moving: Moving,
    pub seed: u64,
    pub bpm: Bpm,
    pub rate: Rate,
    /// How the clip runs along the tempo map.
    pub flow: Option<Flow>,
    pub chords: Vec<(u16, Vec<(Time, u16)>)>,
    pub keys: Keys,
    pub songs: Arc<[(Time, Time)]>,
    /// It is a clip that begins and ends, so generators may run in it.
    pub opens: bool,
    /// When patches begin to play, and from when on all of it counts.
    pub first: Time,
    pub skip: Option<Time>,
}
impl Setup {
    /// Patches and generators play from the first frame on, with or without
    /// notes.
    fn start(&self, engine: &Engine) -> Time {
        if engine.hears() || engine.opens {
            self.first
        } else {
            Time::MIN
        }
    }
    fn engine(&self) -> Engine {
        let flow = self.flow.as_ref();
        let pace = (self.bpm, self.rate);
        let engine = Engine::moving(&self.fx, self.seed, pace, &self.moving, flow);
        let mut engine = engine.keyed(self.keys.clone());
        for (track, list) in &self.chords {
            engine.chords(*track, list);
        }
        engine.songs = self.songs.clone();
        if self.opens {
            engine.opens = engine.open(self.first);
        }
        engine.patches(|p| p.start(self.first));
        if let Some(to) = self.skip {
            engine.patches(|p| p.skip(to));
        }
        engine
    }
}
/// The same engine once more, held back by as much as the first one looks
/// ahead. It has never heard of a note that may still be called off, so when
/// a pass is closed early, it takes over.
struct Trail {
    engine: Engine,
    next: usize,
    now: Time,
    /// Controllers it has not got to yet.
    dials: VecDeque<Event>,
}
impl Trail {
    fn new(setup: &Setup, now: Time) -> Self {
        Self {
            engine: setup.engine(),
            next: 0,
            now,
            dials: VecDeque::with_capacity(DIALS),
        }
    }
    fn run(
        &mut self,
        input: &[Event],
        until: Time,
        turn: Option<Reading>,
        mut heard: impl FnMut(&Event),
    ) {
        while self.now < until {
            if self.engine.idle() {
                // Nothing happens before the next note.
                let first = input.get(self.next).map_or(until, |e| e.at);
                self.now = self.now.max(first.min(until));
            }
            let mut to = self.now.saturating_add(STRIDE).min(until);
            while let Some(d) = self.dials.front().copied() {
                if d.at > self.now {
                    to = to.min(d.at);
                    break;
                }
                self.dials.pop_front();
                self.engine.control(d);
            }
            let given = &input[self.next..];
            let given = &given[..given.partition_point(|e| e.at < to)];
            self.next += given.len();
            self.now = to;
            let said = self.engine.run_with(given, to, turn);
            said.iter().for_each(&mut heard);
        }
    }
}
/// A note that sounds, by what effects do to its pitch and place.
#[derive(Clone, Copy)]
struct Sounding {
    id: u64,
    since: Time,
    shade: Shade,
}

/// Expressions with what effects have added, as they were drawn. Most notes of
/// a chain get one of a few, and drawing one takes a while.
struct Drawn(Vec<(Added, (Expression, u32))>);
/// The expression of a note, how long it takes, and what was added.
type Added = (Expression, u32, Shade);
impl Drawn {
    const MOST: usize = 128;
    fn of(&mut self, e: &Event) -> (Expression, u32) {
        if e.shade.plain() {
            return e.shaded();
        }
        let what = (e.expression, e.glide, e.shade);
        if let Some(known) = self.0.iter().find(|d| d.0 == what) {
            return known.1;
        }
        let new = e.shaded();
        if self.0.len() < Self::MOST {
            self.0.push((what, new));
        }
        new
    }
}

/// The notes of one span, made as they are needed.
pub struct Pass {
    pub(super) input: Vec<Event>,
    pub(super) next: usize,
    pub(super) engine: Engine,
    setup: Setup,
    /// Only a pass that looks ahead has one.
    trail: Option<Trail>,
    pub(super) timing: Timing,
    pub(super) accent: Option<Lean>,
    pub(super) span: Span,
    /// When the clip ends and only effects still sound.
    end: Time,
    /// The source frame where that is.
    limit: u64,
    pub(super) now: Time,
    sounding: Vec<Sounding>,
    drawn: Drawn,
    /// Notes that would not have come or would be over if the end had been
    /// known, and when they are let go.
    stray: Vec<u64>,
    cut: Time,
    /// What moving settings were found to be, by dial and time, for a pass that
    /// looks ahead. Modulators do not remember that for long.
    known: RefCell<Vec<(usize, Time, f32)>>,
    /// It takes notes from elsewhere, and knows on which frames they came.
    pub(super) exact: Option<receive::Exact>,
}
/// Reads dials by the time of the engine.
fn turned<'a>(look: Look<'a>, span: Span, timing: &'a Timing) -> impl Fn(usize, Time) -> f32 + 'a {
    move |k, t| {
        let at = timing.frame(t.max(0)) + span.start;
        look(k, at.saturating_sub(span.from))
    }
}
/// Leave out the notes from `at` on, and end the others there.
fn shorten(input: &mut Vec<Event>, at: Time) {
    input.retain(|e| e.act != Act::On || e.at < at);
    for e in input.iter_mut() {
        e.at = e.at.min(at);
    }
    input.sort_unstable();
}
impl Pass {
    pub(super) fn new(
        input: Vec<Event>,
        setup: Setup,
        timing: Timing,
        accent: Option<Lean>,
        span: Span,
        (end, limit): (Time, u64),
    ) -> Self {
        let engine = setup.engine();
        let now = setup.start(&engine);
        let ahead = engine.wait > 0 && !setup.moving.0.is_empty();
        let fx = setup.fx.0.iter().any(|d| d.plays());
        Self {
            known: RefCell::new(Vec::with_capacity(if ahead { KEPT } else { 0 })),
            input,
            next: 0,
            trail: (engine.wait > 0).then(|| Trail::new(&setup, now)),
            engine,
            setup,
            timing,
            accent,
            span,
            end,
            limit,
            now,
            sounding: Vec::with_capacity(HELD),
            drawn: Drawn(Vec::with_capacity(if fx { Drawn::MOST } else { 0 })),
            stray: vec![],
            cut: 0,
            exact: None,
        }
    }
    /// One that is given its notes, from time `now` on.
    pub(super) fn opened(setup: Setup, timing: Timing, span: Span, now: Time) -> Self {
        let engine = setup.engine();
        let fx = setup.fx.0.iter().any(|d| d.plays());
        Self {
            known: RefCell::new(vec![]),
            input: Vec::with_capacity(QUEUE),
            next: 0,
            trail: None,
            engine,
            setup,
            timing,
            accent: None,
            span,
            end: Time::MAX / 4,
            limit: u64::MAX,
            now,
            sounding: Vec::with_capacity(HELD),
            drawn: Drawn(Vec::with_capacity(if fx { Drawn::MOST } else { 0 })),
            stray: vec![],
            cut: 0,
            exact: Some(receive::Exact::new()),
        }
    }
    fn local(&self, frame: u64) -> u64 {
        (frame + self.span.from).saturating_sub(self.span.start)
    }
    /// Hand over everything that happens before timeline frame `before`.
    pub fn advance(&mut self, before: u64, sink: impl FnMut(Cue)) {
        self.follow(before, sink, |_| {});
    }
    /// The rest of the way to a timeline frame has to be made up for. What a
    /// patch did long before it is left out, as nobody could hear it.
    pub fn catch_up(&mut self, to: u64) {
        let to = self.timing.time(self.local(to));
        self.setup.skip = Some(to);
        self.engine.patches(|p| p.skip(to));
        if let Some(t) = &mut self.trail {
            t.engine.patches(|p| p.skip(to));
        }
    }
    /// A controller that arrives while the pass plays.
    pub fn control(&mut self, channel: u8, cc: u8, value: u8) {
        let e = Event::control(self.now, channel, cc, value);
        self.engine.control(e);
        if let Some(t) = self.trail.as_mut().filter(|t| t.dials.len() < DIALS) {
            t.dials.push_back(e);
        }
    }
    /// The same, with controllers and movements of notes that patches make.
    pub fn follow(&mut self, before: u64, sink: impl FnMut(Cue), also: impl FnMut(Aside)) {
        self.led(before, None, sink, also);
    }
    /// The same, with what tells where moving settings are. Without that they
    /// stand where their knobs are.
    pub fn led(
        &mut self,
        before: u64,
        look: Option<Look>,
        mut sink: impl FnMut(Cue),
        mut also: impl FnMut(Aside),
    ) {
        let read = look.map(|look| turned(look, self.span, &self.timing));
        let known = &self.known;
        let noted = read.as_ref().map(|read| {
            move |k: usize, t: Time| {
                let v = read(k, t);
                let mut known = known.borrow_mut();
                if known.len() < known.capacity() {
                    known.push((k, t, v));
                }
                v
            }
        });
        let turn = noted.as_ref().map(|f| f as Reading);
        let behind = read.as_ref().map(|f| f as Reading);
        // Effects that wait are run that much ahead, and come out in time. What
        // nobody can know ahead comes as late as they need.
        let wait = match self.exact {
            Some(_) => 0,
            None => self.engine.wait,
        };
        let until = self.timing.time(self.local(before)) + wait;
        let (span, timing, end) = (self.span, &self.timing, self.end);
        let limit = self.limit;
        let place = |t: Time| {
            let at = timing.frame(t).max(span.from);
            let at = if t <= end { at.min(limit) } else { at };
            span.start + at - span.from
        };
        for id in self.stray.drain(..) {
            sink(Cue {
                frame: place(self.cut),
                id,
                on: false,
                key: 0,
                velocity: 0,
                channel: 0,
                expression: Expression::default(),
                until: None,
                glide: 1,
            });
        }
        if self.engine.idle() {
            // Nothing happens before the next note.
            let first = self.input.get(self.next).map_or(until, |e| e.at);
            self.now = self.now.max(first.min(until));
        }
        while self.now < until && !self.done() {
            let to = (self.now + STRIDE).min(until);
            let given = &self.input[self.next..];
            let given = &given[..given.partition_point(|e| e.at < to)];
            self.next += given.len();
            self.now = to;
            for e in self.engine.run_with(given, to, turn) {
                let mut e = Event {
                    at: e.at - wait,
                    ..*e
                };
                let mine = self.sounding.iter().position(|s| s.id == e.id);
                let exact = self.exact.as_ref().and_then(|x| x.frame(&e));
                let frame = exact.unwrap_or_else(|| place(e.at));
                match e.act {
                    Act::Close => continue,
                    Act::Control => {
                        also(Aside { frame, event: e });
                        continue;
                    }
                    Act::Shape => {
                        if let Some((s, moved)) = mine.zip(e.moved()) {
                            let s = &self.sounding[s];
                            let to = s.shade.join(moved, e.at - s.since);
                            e.len = to as i32 as u32;
                        }
                        also(Aside { frame, event: e });
                        continue;
                    }
                    Act::On if self.sounding.len() < HELD => self.sounding.push(Sounding {
                        id: e.id,
                        since: e.at,
                        shade: e.shade,
                    }),
                    Act::Off => drop(mine.map(|i| self.sounding.swap_remove(i))),
                    Act::On => {}
                }
                let (expression, glide) = self.drawn.of(&e);
                let tick = e.at as f64 / SUB as f64;
                let own = frame - span.start + span.from;
                sink(Cue {
                    frame,
                    id: e.id,
                    on: e.act == Act::On,
                    key: e.key,
                    velocity: self
                        .accent
                        .as_ref()
                        .map_or(e.velocity, |g| g.velocity(tick, own, e.velocity)),
                    channel: e.channel,
                    expression,
                    until: (e.len > 0).then(|| place(e.at + e.len as Time)),
                    glide: (place(e.at + glide as Time) - frame).max(1),
                });
            }
        }
        if let Some(t) = &mut self.trail {
            t.run(&self.input, self.now.saturating_sub(wait), behind, |_| {});
        }
    }
    /// Stop taking notes at a timeline frame that has not been reached yet.
    pub fn close(&mut self, at: u64) {
        self.close_led(at, None);
    }
    /// The same while settings move.
    pub fn close_led(&mut self, at: u64, look: Option<Look>) {
        let read = look.map(|look| turned(look, self.span, &self.timing));
        let known = &self.known;
        let again = read.as_ref().map(|read| {
            move |k: usize, t: Time| {
                let known = known.borrow();
                let found = known.iter().find(|x| (x.0, x.1) == (k, t));
                found.map_or_else(|| read(k, t), |x| x.2)
            }
        });
        let turn = again.as_ref().map(|f| f as Reading);
        let wait = self.engine.wait;
        let mut at = self.timing.time(self.local(at));
        if wait == 0 {
            at = at.max(self.now);
        }
        if at >= self.end {
            return;
        }
        if wait == 0 {
            self.input.drain(..self.next);
            (self.next, self.end) = (0, at);
            return shorten(&mut self.input, at);
        }
        // It has looked at notes that will not come now. The other engine has
        // not, and goes on from where it is. A pass that is closed for the
        // second time while it plays has to come all the way again.
        let start = self.setup.start(&self.engine);
        if self.now == start {
            shorten(&mut self.input, at);
            self.end = at;
            return;
        }
        let mut t = self.trail.take().unwrap_or_else(|| {
            let mut t = Trail::new(&self.setup, start);
            let done = self.now.saturating_sub(wait);
            t.run(&self.input, done, turn, |_| {});
            t
        });
        shorten(&mut self.input, at);
        let from = t.now;
        let (mut begun, mut over) = (vec![], vec![]);
        t.run(&self.input, self.now, turn, |e| match e.act {
            Act::On => begun.push(e.id),
            Act::Off => over.push(e.id),
            _ => {}
        });
        // What came out so far is the same, but for notes that were moved
        // forward: some from behind the end do not come, and others end
        // sooner.
        let stray =
            |s: &Sounding| s.since + wait >= from && !begun.contains(&s.id) || over.contains(&s.id);
        let all = self.sounding.iter().filter(|s| stray(s)).map(|s| s.id);
        self.stray.extend(all);
        self.sounding.retain(|s| !stray(s));
        self.cut = at;
        (self.engine, self.next, self.end) = (t.engine, t.next, at);
    }
    /// Nothing is left to play.
    pub fn done(&self) -> bool {
        self.next == self.input.len() && self.engine.idle()
    }
}
