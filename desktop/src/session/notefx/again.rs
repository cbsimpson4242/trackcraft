// SPDX-License-Identifier: GPL-3.0-or-later
//! Notes that are heard again: echoes that follow a note, and strikes for as
//! long as its key is down.
use super::{hits::Hit, more::*, *};

pub mod echo {
    pub const REPEATS: usize = 0;
    pub const TIME: usize = 1;
    pub const FEEDBACK: usize = 2;
    pub const LOUDER: usize = 3;
    pub const PITCH: usize = 4;
    pub const PACE: usize = 5;
    pub const VARY_TIME: usize = 6;
    pub const VARY_VELOCITY: usize = 7;
    pub const SEED: usize = 8;
    pub const KEY: usize = 9;
    pub const ENDLESS: usize = 10;
}
pub(super) const ECHO: &[Spec] = &[
    spec("Repeats", (1, 16), 3, 1, Show::Number),
    rate("Time", SLOWEST, EIGHTH),
    percent("Feedback", (5, 100), 70),
    spec("Velocity step", (-60, 60), 0, 2, Show::Signed),
    pitch("Pitch step", 24, 0),
    percent("Next gap", (25, 200), 100),
    percent("Vary time", (0, 100), 0),
    spec("Vary velocity", (0, 100), 0, 2, Show::Number),
    spec("Seed", (0, 999), 0, 1, Show::Number),
    choice("Pitch counts", COUNTS),
    choice("Endless", &["Off", "To next note", "Till stopped"]),
];
/// Echoes that can be told ahead.
const MOST: usize = 16;
/// The furthest that two echoes come apart as they slow down.
const WIDEST: Time = 4 * BAR as Time * SUB;
/// Milliseconds between two that come closer as they speed up.
const CLOSEST: f64 = 10.;
/// A number from -1 to 1.
fn spread(h: u64) -> f64 {
    below(h, 1 << 21) as f64 / (1 << 20) as f64 - 1.
}

/// The gaps between echoes, one after the other.
#[derive(Clone, Copy)]
struct Pace {
    /// Without what chance adds.
    at: Time,
    gap: Time,
    factor: Time,
    /// The first gap. Echoes that start out closer than others may come stay
    /// that close.
    first: Time,
    vary: f64,
}
impl Pace {
    fn new(d: &Device) -> Self {
        let gap = RATES[d.get(echo::TIME) as usize].0 as Time * SUB;
        Self {
            at: 0,
            gap,
            factor: d.get(echo::PACE) as Time,
            first: gap,
            vary: d.get(echo::VARY_TIME) as f64 / 200.,
        }
    }
    /// The time of the next one since the note, and the gap before it. `least`
    /// tells how close echoes may come to one at some time, since that is a
    /// time in milliseconds and the tempo may change on the way.
    fn next(&mut self, dice: u64, least: impl Fn(Time) -> Time) -> (Time, Time) {
        let gap = self.gap;
        self.at += gap;
        if self.factor != 100 {
            let next = gap * self.factor / 100;
            // One that starts out wider or closer than that stays there.
            let least = least(self.at).min(self.first);
            self.gap = next.clamp(least, WIDEST.max(gap));
        }
        let off = match self.vary {
            0. => 0.,
            vary => spread(dice) * vary * gap as f64,
        };
        ((self.at + off as Time).max(1), gap)
    }
}
/// The longest time from the release of a note to that of its last echo.
pub(super) fn tail(d: &Device, unit: f64) -> Time {
    let mut pace = Pace::new(d);
    let mut furthest = 0;
    for _ in 0..d.get(echo::REPEATS) {
        let (_, gap) = pace.next(0, |_| (CLOSEST * unit) as Time);
        let late = match pace.vary {
            0. => 0,
            vary => (gap as f64 * vary) as Time + 1,
        };
        furthest = furthest.max(pace.at + late);
    }
    if d.get(echo::ENDLESS) != 0 {
        // The last one may sound until the next would have come.
        let gap = if pace.factor > 100 {
            WIDEST.max(pace.gap)
        } else {
            pace.gap
        };
        furthest = furthest.max(2 * gap);
    }
    furthest
}

struct Source {
    id: u64,
    at: Time,
    count: usize,
    late: [Time; MOST],
}
/// The last echo of a note, which comes again and again.
struct Ring {
    note: Event,
    pace: Pace,
    next: Time,
    k: u64,
    /// How long the note was held, once that is known.
    len: Option<Time>,
    /// The echo that sounds until the next, and when it began.
    open: Option<(u64, Time)>,
}
pub(super) struct Echo {
    v: [i16; ECHO.len()],
    pace: Pace,
    seed: u64,
    place: u64,
    clock: Clock,
    held: Vec<Source>,
    rings: Vec<Ring>,
    closed: bool,
    later: Later,
}
impl Echo {
    pub fn new(m: &Make) -> Self {
        Self {
            v: std::array::from_fn(|i| m.d.get(i)),
            pace: Pace::new(m.d),
            seed: hash(m.seed, m.d.get(echo::SEED) as u64),
            place: m.place,
            clock: m.clock.clone(),
            held: Vec::with_capacity(HELD),
            rings: Vec::with_capacity(HELD),
            closed: false,
            later: Later::new(),
        }
    }
    fn vary(&self, velocity: f32, dice: u64) -> u8 {
        let by = self.v[echo::VARY_VELOCITY] as i32;
        let off = below(hash(dice, 2), 2 * by as u64 + 1) as i32 - by;
        loud(velocity + off as f32)
    }
    fn on(&mut self, e: Event, now: &Now, out: &mut Vec<Event>) {
        out.push(e);
        let v = self.v;
        if v[echo::ENDLESS] == 1 && self.held.is_empty() && !self.rings.is_empty() {
            // Every key is up, so all that sounds knows its end.
            self.rings.clear();
            self.later.hush();
        }
        if self.held.len() == HELD {
            return;
        }
        let mut s = Source {
            id: e.id,
            at: e.at,
            count: 0,
            late: [0; MOST],
        };
        let mut pace = self.pace;
        let clock = &self.clock;
        let least = |late: Time| clock.span(e.at + late, CLOSEST);
        let mut last = None;
        for k in 1..=v[echo::REPEATS] as i32 {
            let level = (v[echo::FEEDBACK] as f32 / 100.).powi(k);
            let velocity = e.velocity as f32 * level + (v[echo::LOUDER] as i32 * k) as f32;
            let dice = hash(hash(self.seed, e.id), k as u64);
            let (late, _) = pace.next(dice, least);
            let by = v[echo::PITCH] as i32 * k;
            let of = now
                .key(e.at + late)
                .filter(|_| v[echo::KEY] != 0 && by != 0);
            let key = e.key as i32;
            let key = of.map_or(key + by, |of| of.step(key, by));
            if velocity < 1. || !(0..128).contains(&key) || !self.later.room() {
                break;
            }
            let note = Event {
                at: e.at + late,
                id: child(self.place, e.id, k as u64),
                key: key as u8,
                velocity: self.vary(velocity, dice),
                ..e
            };
            self.later.on(note);
            s.late[s.count] = late;
            s.count += 1;
            last = Some(Event {
                velocity: loud(velocity),
                ..note
            });
        }
        let (k, note) = (s.count as u64 + 1, last);
        self.held.push(s);
        let Some(note) = note.filter(|_| v[echo::ENDLESS] != 0 && !self.closed) else {
            return;
        };
        if self.rings.len() < HELD {
            let (next, _) = pace.next(hash(hash(self.seed, e.id), k), least);
            self.rings.push(Ring {
                note: Event { id: e.id, ..note },
                next: (e.at + next).max(note.at + 1),
                pace: Pace {
                    at: pace.at + e.at,
                    ..pace
                },
                k,
                len: None,
                open: None,
            });
        }
    }
    fn off(&mut self, e: Event, out: &mut Vec<Event>) {
        out.push(e);
        let Some(i) = self.held.iter().position(|h| h.id == e.id) else {
            return;
        };
        let s = self.held.remove(i);
        for (k, late) in s.late[..s.count].iter().enumerate() {
            let id = child(self.place, e.id, k as u64 + 1);
            self.later.off(e.at + late, id);
        }
        if let Some(r) = self.rings.iter_mut().find(|r| r.note.id == e.id) {
            let len = (e.at - s.at).max(1);
            r.len = Some(len);
            if let Some((id, since)) = r.open.take() {
                let at = (since + len).min(r.next).max(e.at);
                self.later.pass(Event::off(at, id));
            }
        }
    }
    fn ring(&mut self, i: usize, t: Time, out: &mut Vec<Event>) {
        let velocity = self.rings[i].note.velocity as f32;
        let dice = hash(hash(self.seed, self.rings[i].note.id), self.rings[i].k);
        let velocity = self.vary(velocity, hash(dice, 3));
        let r = &mut self.rings[i];
        if let Some((id, _)) = r.open.take() {
            out.push(Event::off(t, id));
        }
        let id = child(self.place, r.note.id, r.k);
        r.k += 1;
        let clock = &self.clock;
        let (next, _) = r.pace.next(hash(dice, 4), |at| clock.span(at, CLOSEST));
        r.next = next.max(t + 1);
        let note = Event {
            at: t,
            id,
            velocity,
            len: 0,
            ..r.note
        };
        match r.len {
            Some(len) if self.later.room() => {
                self.later.whole(note, len.min(r.next - t), out);
            }
            Some(_) => {}
            None => {
                r.open = Some((id, t));
                out.push(note);
            }
        }
    }
}
impl Extra for Echo {
    fn take(&mut self, e: Event, now: &Now, out: &mut Vec<Event>) {
        match e.act {
            Act::On => self.on(e, now, out),
            Act::Off => self.off(e, out),
            Act::Close => {
                self.closed = true;
                for r in self.rings.drain(..) {
                    if let Some((id, _)) = r.open {
                        out.push(Event::off(e.at, id));
                    }
                }
                out.push(e);
            }
            Act::Control | Act::Shape => {}
        }
    }
    fn due(&self) -> Option<Time> {
        let next = self.rings.iter().map(|r| r.next).min();
        [next, self.later.due()].into_iter().flatten().min()
    }
    fn play(&mut self, t: Time, _: &Now, out: &mut Vec<Event>) {
        self.later.play(t, out);
        let mut i = 0;
        while i < self.rings.len() {
            if self.rings[i].next > t {
                i += 1;
            } else if self.v[echo::ENDLESS] == 0 {
                // It has been switched off since.
                if let Some((id, _)) = self.rings.remove(i).open {
                    out.push(Event::off(t, id));
                }
            } else {
                self.ring(i, t, out);
                i += 1;
            }
        }
    }
    fn idle(&self) -> bool {
        self.held.is_empty() && self.rings.is_empty() && self.later.empty()
    }
    fn reset(&mut self) {
        self.held.clear();
        self.rings.clear();
        self.closed = false;
        self.later.clear();
    }
    fn turn(&mut self, m: &Make) {
        self.v = std::array::from_fn(|i| m.d.get(i));
        self.pace = Pace::new(m.d);
        self.seed = hash(m.seed, m.d.get(echo::SEED) as u64);
    }
}

pub mod repeats {
    pub const RATE: usize = 0;
    pub const HITS: usize = 1;
    pub const STEPS: usize = 2;
    pub const TURN: usize = 3;
    pub const GATE: usize = 4;
    pub const CURVE: usize = 5;
    pub const STOP: usize = 6;
    pub const TIMING: usize = 7;
    pub const TIME: usize = 8;
    pub const CHANCE: usize = 9;
    pub const SEED: usize = 10;
    pub const ACCENTS: usize = 11;
    pub const COUNT: usize = 12;
    pub const LENGTH: usize = 13;
    pub const SHIFT: usize = 14;
    pub const STRONG: usize = 15;
    pub const WEAK: usize = 16;
    /// A switch for each of sixteen steps.
    pub const LIST: usize = 17;
}
const fn strong(name: &'static str, on: i16) -> Spec {
    spec(name, (0, 1), on, 1, Show::Choice(OFF_ON))
}
pub(super) const REPEATS: &[Spec] = &[
    rate("Rate", SLOWEST, SIXTEENTH),
    spec("Hits", (1, STEPS as i16), 4, 1, Show::Number),
    spec("Steps", (1, STEPS as i16), 4, 1, Show::Number),
    spec("Rotate", (0, STEPS as i16 - 1), 0, 1, Show::Number),
    percent("Gate", (5, 100), 60),
    spec("Velocity curve", (-100, 100), 0, 10, Show::Signed),
    spec("Stop after", (0, 64), 0, 1, Show::Named("Held")),
    choice("Timing", TIMING),
    spec("Step time", (10, 5000), 125, 5, Show::Milliseconds),
    percent("Chance", (0, 100), 100),
    spec("Seed", (0, 999), 0, 1, Show::Number),
    choice("Accents", &["Off", "Even", "By step"]),
    spec("Accent count", (1, STEPS as i16), 3, 1, Show::Number),
    spec("Accent steps", (1, STEPS as i16), 8, 1, Show::Number),
    spec("Accent rotate", (0, STEPS as i16 - 1), 0, 1, Show::Number),
    percent("Accented", (0, 200), 130),
    percent("Not accented", (0, 200), 80),
    strong("Accent 1", 1),
    strong("Accent 2", 0),
    strong("Accent 3", 0),
    strong("Accent 4", 0),
    strong("Accent 5", 1),
    strong("Accent 6", 0),
    strong("Accent 7", 0),
    strong("Accent 8", 0),
    strong("Accent 9", 1),
    strong("Accent 10", 0),
    strong("Accent 11", 0),
    strong("Accent 12", 0),
    strong("Accent 13", 1),
    strong("Accent 14", 0),
    strong("Accent 15", 0),
    strong("Accent 16", 0),
];
/// Whether step `n` of a run is accented, if some are.
pub(super) fn accented(d: &Device, n: usize) -> Option<bool> {
    let v = |i: usize| d.get(i).max(0) as usize;
    accent(&v, n as Time)
}
fn accent(v: &dyn Fn(usize) -> usize, n: Time) -> Option<bool> {
    use repeats::*;
    let steps = v(LENGTH).max(1);
    let n = (n as usize + v(SHIFT)) % steps;
    match v(ACCENTS) {
        0 => None,
        1 => Some(n * v(COUNT).min(steps) % steps < v(COUNT).min(steps)),
        _ => Some(v(LIST + n) != 0),
    }
}
/// Share of the played velocity for step `n`, for the picture.
pub(super) fn strike(d: &Device, n: usize) -> Option<f32> {
    let steps = d.get(repeats::STEPS).max(1) as usize;
    let hits = (d.get(repeats::HITS) as usize).min(steps);
    if (n + d.get(repeats::TURN) as usize) * hits % steps >= hits {
        return None;
    }
    let along = (n % steps) as f32 / (steps - 1).max(1) as f32;
    let level = match accented(d, n) {
        None => 100,
        Some(true) => d.get(repeats::STRONG),
        Some(false) => d.get(repeats::WEAK),
    };
    Some(ramp(d.get(repeats::CURVE), along) * level as f32 / 100.)
}

/// A picture of what a note becomes, without what chance does to it.
#[allow(dead_code)] // Classic draws none.
pub fn echoes(d: &Device, bpm: impl Into<Bpm>) -> Vec<Hit> {
    let mut pace = Pace::new(d);
    let least = (CLOSEST * unit(bpm.into())) as Time;
    let mut out = vec![drawn(0., pace.gap as f64, 1., 0)];
    let last = d.get(echo::REPEATS) as i32;
    // A few of those that never end.
    let more = if d.get(echo::ENDLESS) != 0 { 8 } else { 0 };
    for k in 1..=last + more {
        let k = k.min(last);
        let level = (d.get(echo::FEEDBACK) as f32 / 100.).powi(k);
        let level = level + (d.get(echo::LOUDER) as i32 * k) as f32 / 100.;
        if level * 100. < 1. {
            break;
        }
        pace.vary = 0.;
        let (at, _) = pace.next(0, |_| least);
        let pitch = d.get(echo::PITCH) as i32 * k;
        out.push(drawn(at as f64, pace.gap as f64, level.min(1.27), pitch));
    }
    out
}
/// The same for the first sixteen steps of a note that is held.
#[allow(dead_code)]
pub fn struck(d: &Device, bpm: impl Into<Bpm>) -> Vec<Hit> {
    use repeats::*;
    let rate = length(d, unit(bpm.into()), TIMING, RATE, TIME).max(1) as f64;
    let steps = match d.get(STOP) {
        0 => STEPS_SHOWN,
        n => (n as usize).min(STEPS_SHOWN),
    };
    let on = (0..steps).filter_map(|n| Some((n, strike(d, n)?)));
    let mut out: Vec<Hit> = on
        .map(|(n, level)| drawn(n as f64 * rate, rate, level.min(1.27), 0))
        .collect();
    if let Some(h) = out.last_mut() {
        h.gap = steps as f64 * rate - h.at;
    }
    out
}
const STEPS_SHOWN: usize = 16;
fn drawn(at: f64, gap: f64, level: f32, pitch: i32) -> Hit {
    Hit {
        at,
        gap,
        level,
        pan: 0.,
        pitch: pitch.clamp(-127, 127) as i8,
        place: (0., 0.),
    }
}

struct Struck {
    note: Event,
    n: Time,
    next: Time,
    /// The end of the last strike.
    end: Time,
}
pub(super) struct Repeats {
    v: [i16; REPEATS.len()],
    rate: Lasting,
    clock: Clock,
    seed: u64,
    place: u64,
    held: Vec<Struck>,
    later: Later,
}
impl Repeats {
    pub fn new(m: &Make) -> Self {
        Self {
            v: std::array::from_fn(|i| m.d.get(i)),
            rate: m.time(repeats::TIMING, repeats::RATE, repeats::TIME),
            clock: m.clock.clone(),
            seed: hash(m.seed, m.d.get(repeats::SEED) as u64),
            place: m.place,
            held: Vec::with_capacity(HELD),
            later: Later::new(),
        }
    }
    fn strike(&mut self, i: usize, t: Time, out: &mut Vec<Event>) {
        use repeats::*;
        let v = &self.v;
        let steps = v[STEPS].max(1) as Time;
        let hits = (v[HITS] as Time).min(steps);
        // Where the tempo changes, every step has a length of its own.
        let rate = self.rate.from(t, 1, &self.clock);
        let gate = (rate * v[GATE] as Time / 100).max(1);
        let h = &mut self.held[i];
        let n = h.n;
        h.n += 1;
        h.next = if v[STOP] > 0 && h.n >= v[STOP] as Time {
            Time::MAX
        } else {
            t + rate
        };
        // Hits spread as evenly as whole steps allow.
        let dice = hash(hash(self.seed, h.note.id), n as u64);
        if (n + v[TURN] as Time) * hits % steps >= hits
            || below(dice, 100) >= v[CHANCE] as u64
            || !self.later.room()
        {
            return;
        }
        let along = (n % steps) as f32 / (steps - 1).max(1) as f32;
        let level = match accent(&|i| v[i].max(0) as usize, n) {
            None => 100,
            Some(true) => v[STRONG],
            Some(false) => v[WEAK],
        };
        if level == 0 {
            return;
        }
        h.end = t + gate;
        let (note, id) = (h.note, child(self.place, h.note.id, h.n as u64));
        let velocity = note.velocity as f32 * ramp(v[CURVE], along);
        let velocity = match level {
            100 => velocity,
            level => velocity * level as f32 / 100.,
        };
        let note = Event {
            at: t,
            id,
            velocity: loud(velocity),
            ..note
        };
        self.later.whole(note, gate, out);
    }
}
impl Extra for Repeats {
    fn take(&mut self, e: Event, _: &Now, out: &mut Vec<Event>) {
        match e.act {
            Act::Close => out.push(e),
            Act::On if self.held.len() < HELD => self.held.push(Struck {
                note: e,
                n: 0,
                next: e.at,
                end: 0,
            }),
            Act::Off => {
                if let Some(i) = self.held.iter().position(|h| h.note.id == e.id) {
                    let h = self.held.remove(i);
                    if h.end > e.at {
                        out.push(Event::off(e.at, child(self.place, e.id, h.n as u64)));
                    }
                }
            }
            _ => {}
        }
    }
    fn due(&self) -> Option<Time> {
        let next = self.held.iter().map(|h| h.next).min();
        let next = next.filter(|t| *t < Time::MAX);
        [next, self.later.due()].into_iter().flatten().min()
    }
    fn play(&mut self, t: Time, _: &Now, out: &mut Vec<Event>) {
        self.later.play(t, out);
        for i in 0..self.held.len() {
            if self.held[i].next <= t {
                self.strike(i, t, out);
            }
        }
    }
    fn idle(&self) -> bool {
        self.held.is_empty() && self.later.empty()
    }
    fn reset(&mut self) {
        self.held.clear();
        self.later.clear();
    }
    fn turn(&mut self, m: &Make) {
        self.v = std::array::from_fn(|i| m.d.get(i));
        self.rate = m.time(repeats::TIMING, repeats::RATE, repeats::TIME);
        self.seed = hash(m.seed, m.d.get(repeats::SEED) as u64);
    }
}
