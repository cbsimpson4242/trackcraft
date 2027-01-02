// SPDX-License-Identifier: GPL-3.0-or-later
//! Notes that strike again: a ball that is dropped and comes to rest, and a
//! ball that flies about in a room and sounds wherever it meets a wall. Both
//! are worked out once, as a list of strikes that every note then goes through.
use super::{more::*, *};

pub(super) const BOUNCE: &[Spec] = &[
    choice("Timing", TIMING),
    rate("First gap", SLOWEST, EIGHTH),
    spec("First time", (20, 4000), 300, 10, Show::Milliseconds),
    percent(crate::lang::twice::BALL_BOUNCE, (10, 95), 70),
    percent("Velocity loss", (0, 100), 100),
    spec("Shortest gap", (5, 500), 30, 5, Show::Milliseconds),
    spec("Most bounces", (1, 64), 32, 1, Show::Number),
    percent("Gate", (5, 100), 60),
    percent("Soft is short", (0, 100), 0),
    choice("After release", &["Stop", "Ring out"]),
    choice("Hold last", OFF_ON),
];
pub(super) const REFLECT: &[Spec] = &[
    spec("Hits", (1, 64), 8, 1, Show::Number),
    choice("Timing", TIMING),
    rate("Crossing", SLOWEST, EIGHTH),
    spec("Crossing time", (20, 4000), 250, 10, Show::Milliseconds),
    spec("Angle", (0, 355), 35, 5, Show::Number),
    percent("Room depth", (25, 400), 100),
    spec("Start", (-95, 95), 0, 5, Show::Signed),
    percent("Slow down", (0, 90), 0),
    percent("Velocity loss", (0, 90), 15),
    percent("Pan spread", (0, 100), 80),
    spec("Pitch spread", (0, 24), 0, 1, Show::Number),
    percent("Gate", (5, 100), 60),
    choice("Played note", &["On", "Off"]),
    choice("After release", &["Stop", "Ring out"]),
    choice("Pitch counts", COUNTS),
    choice("Collisions", OFF_ON),
    percent("Ball size", (1, 50), 10),
    percent("Scatter", (0, 100), 25),
    spec("Seed", (0, 999), 0, 1, Show::Number),
];
/// The pitch spread counts notes of the project's key.
pub(super) const KEY: usize = 14;
/// Balls of different notes meet, how large they are, and how they are thrown.
pub const MEETS: usize = 15;
pub(super) const SIZE: usize = 16;
pub(super) const SCATTER: usize = 17;
pub(super) const SEED: usize = 18;

/// One strike after the played note.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// Engine time since the played note.
    pub at: f64,
    /// Until the next one.
    pub gap: f64,
    /// Share of the played velocity.
    pub level: f32,
    /// From -1 to 1, and semitones.
    pub pan: f32,
    pub pitch: i8,
    /// Where in the room it is, from -1 to 1 either way.
    pub place: (f32, f32),
}
/// What takes longer than sixteen bars is over for any ear, and a ball that
/// loses most of its speed at every wall would never stop.
pub(super) const LONGEST: f64 = (16 * BAR as Time * SUB) as f64;
/// All strikes of a device, the played note first.
pub fn hits(d: &Device, bpm: impl Into<Bpm>) -> Vec<Hit> {
    list(d, unit(bpm.into()))
}
/// Most strikes of one note, with itself.
const MOST: usize = 65;
fn list(d: &Device, unit: f64) -> Vec<Hit> {
    let mut out = Vec::with_capacity(MOST);
    fill(&mut out, d, unit, unit);
    out
}
/// Whether its gaps are milliseconds.
fn timed(d: &Device) -> bool {
    d.get(if d.kind == Kind::Bounce { 0 } else { 1 }) != 0
}
/// Takes no memory if there is room for `MOST`. The shortest gap may count in
/// a unit of its own.
fn fill(out: &mut Vec<Hit>, d: &Device, unit: f64, least: f64) {
    out.clear();
    let share = |i: usize| d.get(i) as f64 / 100.;
    if d.kind == Kind::Bounce {
        let mut gap = length(d, unit, 0, 1, 2) as f64;
        let shortest = d.get(5) as f64 * least;
        let mut at = 0.;
        // The first strike is the note itself, and stands for no bounce.
        for k in 0..=d.get(6) {
            let last = gap < shortest;
            let level = share(3).xpowf(k as f64 * share(4));
            out.push(Hit {
                at,
                gap: gap.max(1.),
                level: level as f32,
                pan: 0.,
                pitch: 0,
                place: (0., 0.),
            });
            if last || at + gap > LONGEST {
                break;
            }
            at += gap;
            gap *= share(3);
        }
        return;
    }
    let deep = share(5);
    let angle = (d.get(4) as f64).to_radians();
    let (mut dx, mut dy) = (angle.xcos(), angle.xsin());
    let (mut x, mut y) = (share(6), 0f64);
    // Widths of the room in one unit of engine time.
    let mut speed = 2. / (length(d, unit, 1, 2, 3) as f64).max(1.);
    let (mut at, mut level) = (0., 1.);
    let hit = |at: f64, level: f64, x: f64, y: f64| Hit {
        at,
        gap: 0.,
        level: level as f32,
        pan: (x * share(9)) as f32,
        pitch: (y / deep * d.get(10) as f64).round() as i8,
        place: (x as f32, (y / deep) as f32),
    };
    out.push(Hit {
        pitch: 0,
        ..hit(0., 1., x, y)
    });
    for _ in 0..d.get(0) {
        let far = |p: f64, v: f64, wall: f64| match v {
            v if v.abs() < 1e-9 => f64::INFINITY,
            v => (wall.copysign(v) - p) / v,
        };
        let (a, b) = (far(x, dx, 1.), far(y, dy, deep));
        let t = a.min(b).max(0.);
        x = (x + dx * t).clamp(-1., 1.);
        y = (y + dy * t).clamp(-deep, deep);
        // In a corner it meets both walls at once.
        if a <= t + 1e-9 {
            dx = -dx;
        }
        if b <= t + 1e-9 {
            dy = -dy;
        }
        at += t / speed;
        if at > LONGEST {
            break;
        }
        speed *= 1. - share(7);
        level *= 1. - share(8);
        out.push(hit(at, level, x, y));
    }
    for i in 0..out.len() {
        let next = out.get(i + 1).map(|n| n.at - out[i].at);
        let same = if i > 0 {
            out[i - 1].gap
        } else {
            480. * SUB as f64
        };
        out[i].gap = next.unwrap_or(same).max(1.);
    }
}
pub(super) fn tail(d: &Device, unit: f64) -> Time {
    let ring = d.get(if d.kind == Kind::Bounce { 9 } else { 13 }) != 0;
    if !ring {
        return 0;
    }
    if d.kind == Kind::Reflect && d.get(MEETS) != 0 {
        // Nobody can tell when one meets another.
        return bound(d, unit);
    }
    let all = list(d, unit);
    all.last().map_or(0, |h| (h.at + h.gap) as Time + 1)
}

/// No less than any tail between settings that all move. How far it is to the
/// next wall depends on angle and start by leaps, so every way counts as the
/// longest there is, from corner to corner.
pub(super) fn bound(d: &Device, unit: f64) -> Time {
    if d.kind == Kind::Bounce {
        return tail(d, unit);
    }
    if d.get(13) == 0 {
        return 0;
    }
    let mut gap = length(d, unit, 1, 2, 3) as f64 * (d.get(5) as f64 / 100.).xhypot(1.);
    let slower = 1. / (1. - d.get(7) as f64 / 100.);
    let mut all = 0.;
    for _ in 0..d.get(0) {
        all += gap;
        if all > LONGEST {
            break;
        }
        gap *= slower;
    }
    // The last strike sounds as long as the one before.
    (all.min(LONGEST) + gap.min(LONGEST)) as Time + 1
}

struct Ball {
    note: Event,
    /// Its list of strikes.
    list: usize,
    /// The next strike, and how the times are scaled for this note.
    k: usize,
    next: Time,
    scale: f64,
    /// The last strike and its end, which is open while a key holds it.
    sounds: Option<(u64, Time)>,
    down: bool,
}
/// Lists that balls still go through while settings move. If all of them are
/// in use, new notes go the way of those before.
const WAYS: usize = 32;
pub(super) struct Hits {
    /// The lists, and the one that new notes take.
    lists: Vec<Vec<Hit>>,
    now: usize,
    clock: Clock,
    /// Gaps of these lists are milliseconds.
    timed: [bool; WAYS],
    /// Milliseconds of the shortest gap, where the tempo of each decides.
    shortest: Option<f64>,
    gate: f64,
    soft: f64,
    ring: bool,
    keep: bool,
    first: bool,
    keyed: bool,
    place: u64,
    balls: Vec<Ball>,
    later: Later,
    /// Where balls of other notes are in the way.
    room: Option<Box<meet::Room>>,
}
/// The unit of the shortest gap. Where the tempo changes, a list has every gap
/// that could be long enough.
fn least(m: &Make) -> f64 {
    match timed(m.d) {
        true => m.clock.unit,
        false => m.clock.least(),
    }
}
fn shortest(m: &Make) -> Option<f64> {
    let own = m.d.kind == Kind::Bounce && !timed(m.d) && m.clock.winds();
    own.then(|| m.d.get(5) as f64)
}
/// So much of a list after a time.
fn after(clock: &Clock, timed: bool, at: Time, x: f64) -> f64 {
    match timed && clock.winds() {
        true => clock.span(at, x / clock.unit) as f64,
        false => x,
    }
}
impl Hits {
    pub fn new(m: &Make) -> Self {
        let bounce = m.d.kind == Kind::Bounce;
        let ways = if m.moves { WAYS } else { 1 };
        let mut lists: Vec<_> = (1..ways).map(|_| Vec::with_capacity(MOST)).collect();
        lists.insert(0, Vec::with_capacity(MOST));
        fill(&mut lists[0], m.d, m.clock.unit, least(m));
        Self {
            lists,
            now: 0,
            clock: m.clock.clone(),
            timed: [timed(m.d); WAYS],
            shortest: shortest(m),
            gate: m.share(if bounce { 7 } else { 11 }),
            soft: if bounce { m.share(8) } else { 0. },
            ring: m.on(if bounce { 9 } else { 13 }),
            keep: bounce && m.on(10),
            first: bounce || !m.on(12),
            keyed: !bounce && m.on(KEY),
            place: m.place,
            balls: Vec::with_capacity(HELD),
            later: Later::new(),
            room: (!bounce).then(|| Box::new(meet::Room::new(m))),
        }
    }
    fn strike(&mut self, i: usize, t: Time, now: &Now, out: &mut Vec<Event>) {
        let b = &mut self.balls[i];
        let (k, list) = (b.k, &self.lists[b.list]);
        let h = list[k];
        b.k += 1;
        let (clock, timed) = (&self.clock, self.timed[b.list]);
        let short = |ms: f64| clock.ms(t, h.gap) < ms;
        b.next = match list.get(b.k) {
            _ if self.shortest.is_some_and(short) => Time::MAX,
            Some(n) => {
                let by = after(clock, timed, b.note.at, n.at * b.scale);
                b.note.at + by.round() as Time
            }
            None => Time::MAX,
        };
        let velocity = b.note.velocity as f32 * h.level;
        let (key, by) = (b.note.key as i32, h.pitch as i32);
        let of = now.key(t).filter(|_| self.keyed);
        let key = of.map_or(key + by, |of| of.step(key, by));
        if k == 0 && !self.first || velocity < 0.5 || !self.later.room() {
            return;
        }
        let Ok(key @ 0..=127) = u8::try_from(key) else {
            return;
        };
        let mut note = Event {
            at: t,
            key,
            id: child(self.place, b.note.id, k as u64),
            velocity: loud(velocity),
            ..b.note
        };
        let pan = note.shade.pan as f32 + h.pan * 1000.;
        note.shade.pan = pan.clamp(-1000., 1000.) as i16;
        if self.keep && b.down && b.next == Time::MAX {
            // The last one lies there until the key comes up.
            b.sounds = Some((note.id, Time::MAX));
            return out.push(Event { len: 0, ..note });
        }
        let len = after(clock, timed, t, h.gap * b.scale * self.gate);
        let len = (len as Time).max(1);
        b.sounds = Some((note.id, t + len));
        self.later.whole(note, len, out);
    }
}
impl Extra for Hits {
    fn take(&mut self, e: Event, now: &Now, out: &mut Vec<Event>) {
        match e.act {
            Act::Close => out.push(e),
            Act::On => {
                if let Some(room) = self.room.as_mut().filter(|r| r.on) {
                    return room.throw(e, now, out);
                }
                if self.balls.len() == HELD {
                    return;
                }
                let soft = 1. - e.velocity as f64 / 127.;
                self.balls.push(Ball {
                    note: e,
                    list: self.now,
                    k: 0,
                    next: e.at,
                    scale: 1. - self.soft * soft,
                    sounds: None,
                    down: true,
                });
                self.strike(self.balls.len() - 1, e.at, now, out);
            }
            Act::Off => {
                if self.room.as_mut().is_some_and(|r| r.lift(e, out)) {
                    return;
                }
                let Some(i) = self.balls.iter().position(|b| b.note.id == e.id) else {
                    return;
                };
                let b = &mut self.balls[i];
                b.down = false;
                if let Some((id, end)) = b.sounds.filter(|s| s.1 > e.at) {
                    if end == Time::MAX || !self.ring {
                        out.push(Event::off(e.at, id));
                        self.later.cut(id);
                    }
                }
                if !self.ring || b.next == Time::MAX {
                    self.balls.swap_remove(i);
                }
            }
            Act::Control | Act::Shape => {}
        }
    }
    fn aside(&mut self, e: Event, out: &mut Vec<Event>) {
        if e.act == Act::Control {
            return out.push(e);
        }
        if let Some(id) = self.room.as_ref().and_then(|r| r.sounds(&e)) {
            return out.push(Event { id, ..e });
        }
        // The strike that sounds now moves in place of the note.
        let ball = self.balls.iter().find(|b| b.note.id == e.id);
        if let Some((id, _)) = ball.and_then(|b| b.sounds).filter(|s| s.1 > e.at) {
            out.push(Event { id, ..e });
        }
    }
    fn due(&self) -> Option<Time> {
        let next = self.balls.iter().map(|b| b.next).min();
        let next = next.filter(|t| *t < Time::MAX);
        let room = self.room.as_ref().and_then(|r| r.due());
        [next, self.later.due(), room].into_iter().flatten().min()
    }
    fn play(&mut self, t: Time, now: &Now, out: &mut Vec<Event>) {
        if let Some(room) = &mut self.room {
            room.play(t, now, out);
        }
        self.later.play(t, out);
        let mut i = 0;
        while i < self.balls.len() {
            if self.balls[i].next <= t {
                self.strike(i, t, now, out);
                let b = &self.balls[i];
                // While its key is down, the last one can still be cut short.
                if b.next == Time::MAX && !b.down {
                    self.balls.swap_remove(i);
                    continue;
                }
            }
            i += 1;
        }
    }
    fn idle(&self) -> bool {
        let room = self.room.as_ref().is_none_or(|r| r.idle());
        self.balls.is_empty() && self.later.empty() && room
    }
    fn reset(&mut self) {
        self.balls.clear();
        self.later.clear();
        if let Some(room) = &mut self.room {
            room.reset();
        }
    }
    fn turn(&mut self, m: &Make) {
        let bounce = m.d.kind == Kind::Bounce;
        self.gate = m.share(if bounce { 7 } else { 11 });
        self.soft = if bounce { m.share(8) } else { 0. };
        self.ring = m.on(if bounce { 9 } else { 13 });
        self.keep = bounce && m.on(10);
        self.first = bounce || !m.on(12);
        self.shortest = shortest(m);
        self.keyed = !bounce && m.on(KEY);
        if let Some(room) = &mut self.room {
            room.turn(m);
        }
        let used = |n: usize| self.balls.iter().any(|b| b.list == n);
        if let Some(free) = (0..self.lists.len()).find(|n| !used(*n)) {
            fill(&mut self.lists[free], m.d, m.clock.unit, least(m));
            (self.now, self.timed[free]) = (free, timed(m.d));
        }
    }
}
