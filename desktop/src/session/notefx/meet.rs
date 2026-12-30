// SPDX-License-Identifier: GPL-3.0-or-later
//! Balls that share one room: where two of them meet, both bounce back and
//! both notes are struck. Which way a ball goes then depends on every other
//! one, so nothing is worked out ahead but the next wall or meeting. Chance has
//! a part only in the way each ball is thrown, and that comes from a seed.
use super::{hits::*, more::*, *};
use crate::audio::exact::Exact;

/// Balls that can meet. Any above that number fly through the others.
const MEET: usize = 32;

/// What the settings ask for.
#[derive(Clone)]
struct Rules {
    hits: usize,
    deep: f64,
    start: f64,
    angle: f64,
    /// Widths between two centres that touch.
    size: f64,
    scatter: f64,
    /// Speed and level that are left after a strike.
    keep: [f64; 2],
    pan: f64,
    pitch: f64,
    /// Time for one width.
    long: Lasting,
    seed: u64,
    gate: f64,
    ring: bool,
    first: bool,
    keyed: bool,
}
impl Rules {
    fn new(d: &Device, seed: u64) -> Self {
        let share = |i: usize| d.get(i) as f64 / 100.;
        Self {
            hits: d.get(0) as usize,
            deep: share(5),
            start: share(6),
            angle: (d.get(4) as f64).to_radians(),
            // The room is two wide, from -1 to 1.
            size: 2. * share(SIZE),
            scatter: share(SCATTER) * std::f64::consts::PI,
            keep: [1. - share(7), 1. - share(8)],
            pan: share(9),
            pitch: d.get(10) as f64,
            long: match d.get(1) {
                0 => Lasting::Beats(RATES[d.get(2) as usize].0 as Time * SUB),
                _ => Lasting::Time(d.get(3) as f64),
            },
            seed: hash(seed, d.get(SEED) as u64),
            gate: share(11),
            ring: d.get(13) != 0,
            first: d.get(12) == 0,
            keyed: d.get(KEY) != 0,
        }
    }
}
/// A ball on its way.
#[derive(Clone, Debug)]
struct Fly {
    /// Where it was at a time, and the way it takes from there.
    at: f64,
    place: [f64; 2],
    way: [f64; 2],
    /// Widths in one unit of time.
    speed: f64,
    /// The share of its first speed that it has left, and of its level.
    left: [f64; 2],
    born: f64,
    /// Strikes that are to come, when the next one is by now, and the last gap
    /// between two.
    hits: usize,
    next: f64,
    gap: f64,
}
impl Fly {
    fn put(&self, t: f64) -> [f64; 2] {
        let far = (t - self.at) * self.speed;
        [
            self.place[0] + self.way[0] * far,
            self.place[1] + self.way[1] * far,
        ]
    }
    fn go(&mut self, t: f64) {
        (self.place, self.at) = (self.put(t), t);
    }
    /// When it gets to a wall.
    fn wall(&self, deep: f64) -> f64 {
        let far = |p: f64, v: f64, wall: f64| match v {
            v if v.abs() < 1e-9 => f64::INFINITY,
            v => ((wall.copysign(v) - p) / v).max(0.),
        };
        let a = far(self.place[0], self.way[0], 1.);
        let b = far(self.place[1], self.way[1], deep);
        self.at + a.min(b) / self.speed
    }
    /// When two that come closer get as close as `size`.
    fn meets(&self, other: &Self, size: f64) -> f64 {
        let from = self.at.max(other.at);
        let (a, b) = (self.put(from), other.put(from));
        let p = [b[0] - a[0], b[1] - a[1]];
        let v = [0, 1].map(|i| other.way[i] * other.speed - self.way[i] * self.speed);
        let nearer = p[0] * v[0] + p[1] * v[1];
        let apart = p[0] * p[0] + p[1] * p[1] - size * size;
        let fast = v[0] * v[0] + v[1] * v[1];
        let hits = nearer * nearer - fast * apart;
        // What lies upon each other has to part first.
        if nearer >= 0. || apart <= 0. || hits <= 0. {
            return f64::INFINITY;
        }
        from + (-nearer - hits.sqrt()) / fast
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum What {
    Wall(usize),
    Meeting(usize, usize),
}
/// All balls that are in the air.
struct Table {
    rules: Rules,
    clock: Clock,
    all: Vec<Fly>,
    /// What comes next, unless nothing flies.
    next: Option<(f64, What)>,
}
impl Table {
    fn speed(&self, t: f64) -> f64 {
        // One crossing is the way from wall to wall, two in these units.
        2. / (self.rules.long.from(t as Time, 1, &self.clock) as f64).max(1.)
    }
    fn throw(&mut self, t: f64, id: u64) {
        let r = &self.rules;
        let chance = below(hash(hash(r.seed, id), 7), 1 << 21) as f64 / (1 << 20) as f64 - 1.;
        let angle = r.angle + r.scatter * chance;
        self.all.push(Fly {
            at: t,
            place: [r.start, 0.],
            way: [angle.xcos(), angle.xsin()],
            speed: self.speed(t),
            left: [1., 1.],
            born: t,
            hits: r.hits,
            next: t,
            gap: (480 * SUB) as f64,
        });
        self.look();
    }
    /// Find what comes next. Whoever another one has kept from a meeting may
    /// have too far to go now, and is out of it.
    fn look(&mut self) {
        loop {
            self.find();
            let mut lost = false;
            for a in self.all.iter_mut().filter(|a| a.hits > 0) {
                if a.next - a.born > LONGEST {
                    (a.hits, lost) = (0, true);
                }
            }
            if !lost {
                return;
            }
        }
    }
    fn find(&mut self) {
        let mut best: Option<(f64, What)> = None;
        let mut add = |t: f64, what| {
            if t.is_finite() && best.is_none_or(|b| t < b.0) {
                best = Some((t, what));
            }
        };
        for (i, a) in self.all.iter_mut().enumerate().filter(|a| a.1.hits > 0) {
            a.next = a.wall(self.rules.deep);
            add(a.next, What::Wall(i));
        }
        let near = self.all.len().min(MEET);
        for j in 1..near {
            let (before, b) = self.all.split_at_mut(j);
            let b = &mut b[0];
            for (i, a) in before.iter_mut().enumerate() {
                if a.hits > 0 && b.hits > 0 {
                    let t = a.meets(b, self.rules.size);
                    a.next = a.next.min(t);
                    b.next = b.next.min(t);
                    add(t, What::Meeting(i, j));
                }
            }
        }
        self.next = best;
    }
    /// Let that happen, and say whom it struck.
    fn step(&mut self) -> [Option<usize>; 2] {
        let Some((t, what)) = self.next else {
            return [None; 2];
        };
        let deep = self.rules.deep;
        let who = match what {
            What::Wall(i) => {
                let a = &mut self.all[i];
                // In a corner it meets both walls at once.
                let end = a.put(t);
                for (k, wall) in [1., deep].into_iter().enumerate() {
                    a.place[k] = end[k].clamp(-wall, wall);
                    if a.place[k] * a.way[k] > 0. && wall - end[k].abs() < 1e-9 {
                        a.way[k] = -a.way[k];
                    }
                }
                a.at = t;
                [Some(i), None]
            }
            What::Meeting(i, j) => {
                let (a, b) = self.all.split_at_mut(j);
                let (a, b) = (&mut a[i], &mut b[0]);
                a.go(t);
                b.go(t);
                let line = [b.place[0] - a.place[0], b.place[1] - a.place[1]];
                let long = line[0].xhypot(line[1]).max(1e-12);
                let line = line.map(|x| x / long);
                // Each goes away from the other as from a wall between them.
                for (fly, side) in [(a, -1.), (b, 1.)] {
                    let to = (fly.way[0] * line[0] + fly.way[1] * line[1]) * side;
                    if to < 0. {
                        (0..2).for_each(|k| fly.way[k] -= 2. * to * side * line[k]);
                    }
                }
                [Some(i), Some(j)]
            }
        };
        let pace = self.speed(t);
        for i in who.into_iter().flatten() {
            let keep = self.rules.keep;
            let a = &mut self.all[i];
            a.left = [a.left[0] * keep[0], a.left[1] * keep[1]];
            a.speed = pace * a.left[0];
            a.hits -= 1;
        }
        self.look();
        for i in who.into_iter().flatten() {
            let a = &mut self.all[i];
            if a.hits > 0 {
                a.gap = (a.next - t).max(1.);
            }
        }
        who
    }
    /// How a ball sounds where it is now.
    fn hit(&self, i: usize, t: f64) -> Hit {
        let (a, r) = (&self.all[i], &self.rules);
        let [x, y] = a.place;
        Hit {
            at: t,
            gap: a.gap,
            level: a.left[1] as f32,
            pan: (x * r.pan) as f32,
            pitch: (y / r.deep * r.pitch).round() as i8,
            place: (x as f32, (y / r.deep) as f32),
        }
    }
    /// The first strike, when it is thrown. It has no pitch of its own.
    fn start(&mut self, t: f64, id: u64) -> Hit {
        self.throw(t, id);
        let i = self.all.len() - 1;
        let a = &mut self.all[i];
        if a.hits > 0 {
            a.gap = (a.next - t).max(1.);
        }
        self.hit(i, t)
    }
}

/// Two balls for the picture, the second one thrown a little later, with all
/// that they strike.
pub fn meeting(d: &Device, bpm: impl Into<Bpm>) -> [Vec<Hit>; 2] {
    let bpm = bpm.into();
    let clock = Clock {
        unit: unit(bpm),
        flow: None,
        live: None,
        late: 0,
    };
    let mut table = Table {
        rules: Rules::new(d, 0),
        clock,
        all: Vec::with_capacity(2),
        next: None,
    };
    let mut out = [vec![table.start(0., 1)], vec![]];
    let second = 0.6 / table.speed(0.);
    loop {
        let next = table.next.map_or(f64::INFINITY, |n| n.0);
        if out[1].is_empty() && next >= second {
            out[1].push(table.start(second, 2));
            continue;
        }
        if !next.is_finite() {
            return out;
        }
        for i in table.step().into_iter().flatten() {
            let hit = table.hit(i, next);
            out[i].push(hit);
        }
    }
}

struct Held {
    note: Event,
    /// Strikes so far.
    k: u64,
    /// The last one and its end.
    sounds: Option<(u64, Time)>,
    down: bool,
}
/// The notes whose balls are in the room, in the order of the table.
pub(super) struct Room {
    pub on: bool,
    table: Table,
    held: Vec<Held>,
    place: u64,
    later: Later,
}
impl Room {
    pub fn new(m: &Make) -> Self {
        Self {
            on: m.on(MEETS),
            table: Table {
                rules: Rules::new(m.d, m.seed),
                clock: m.clock.clone(),
                all: Vec::with_capacity(HELD),
                next: None,
            },
            held: Vec::with_capacity(HELD),
            place: m.place,
            later: Later::new(),
        }
    }
    pub fn turn(&mut self, m: &Make) {
        self.on = m.on(MEETS);
        self.table.rules = Rules::new(m.d, m.seed);
        // The walls may have come closer.
        let deep = self.table.rules.deep;
        for a in &mut self.table.all {
            a.place[1] = a.place[1].clamp(-deep, deep);
        }
        self.table.look();
        self.sweep();
    }
    fn sound(&mut self, i: usize, h: Hit, t: Time, now: &Now, out: &mut Vec<Event>) {
        let rules = &self.table.rules;
        let b = &mut self.held[i];
        let k = b.k;
        b.k += 1;
        let velocity = b.note.velocity as f32 * h.level;
        let by = if k == 0 { 0 } else { h.pitch as i32 };
        let of = now.key(t).filter(|_| rules.keyed);
        let key = b.note.key as i32;
        let key = of.map_or(key + by, |of| of.step(key, by));
        if k == 0 && !rules.first || velocity < 0.5 || !self.later.room() {
            return;
        }
        let Ok(key @ 0..=127) = u8::try_from(key) else {
            return;
        };
        let mut note = Event {
            at: t,
            key,
            id: child(self.place, b.note.id, k),
            velocity: loud(velocity),
            ..b.note
        };
        let pan = note.shade.pan as f32 + h.pan * 1000.;
        note.shade.pan = pan.clamp(-1000., 1000.) as i16;
        let len = ((h.gap * rules.gate) as Time).max(1);
        b.sounds = Some((note.id, t + len));
        self.later.whole(note, len, out);
    }
    fn drop(&mut self, i: usize) {
        self.held.swap_remove(i);
        self.table.all.swap_remove(i);
        self.table.look();
    }
    /// Take out who has struck for the last time. While its key is down, that
    /// strike can still be cut short.
    fn sweep(&mut self) {
        let done = |r: &Self, i: usize| r.table.all[i].hits == 0 && !r.held[i].down;
        while let Some(i) = (0..self.held.len()).find(|i| done(self, *i)) {
            self.drop(i);
        }
    }
    /// The note of a key that is thrown in.
    pub fn throw(&mut self, e: Event, now: &Now, out: &mut Vec<Event>) {
        if self.held.len() == HELD {
            return;
        }
        self.held.push(Held {
            note: e,
            k: 0,
            sounds: None,
            down: true,
        });
        let hit = self.table.start(e.at as f64, e.id);
        self.sound(self.held.len() - 1, hit, e.at, now, out);
    }
    /// Whether the note is in here, whose key comes up then.
    pub fn lift(&mut self, e: Event, out: &mut Vec<Event>) -> bool {
        let Some(i) = self.held.iter().position(|b| b.note.id == e.id) else {
            return false;
        };
        let ring = self.table.rules.ring;
        let b = &mut self.held[i];
        b.down = false;
        if let Some((id, _)) = b.sounds.filter(|s| s.1 > e.at && !ring) {
            out.push(Event::off(e.at, id));
            self.later.cut(id);
        }
        if !ring {
            self.drop(i);
        }
        self.sweep();
        true
    }
    /// The strike of a note that sounds at this time.
    pub fn sounds(&self, e: &Event) -> Option<u64> {
        let b = self.held.iter().find(|b| b.note.id == e.id);
        let now = b.and_then(|b| b.sounds).filter(|s| s.1 > e.at);
        now.map(|s| s.0)
    }
    pub fn due(&self) -> Option<Time> {
        let next = self.table.next.map(|n| n.0.round() as Time);
        [next, self.later.due()].into_iter().flatten().min()
    }
    pub fn play(&mut self, t: Time, now: &Now, out: &mut Vec<Event>) {
        self.later.play(t, out);
        while let Some((at, _)) = self.table.next.filter(|n| n.0.round() as Time <= t) {
            for i in self.table.step().into_iter().flatten() {
                let hit = self.table.hit(i, at);
                self.sound(i, hit, t, now, out);
            }
            self.sweep();
        }
    }
    pub fn idle(&self) -> bool {
        self.held.is_empty() && self.later.empty()
    }
    pub fn reset(&mut self) {
        self.held.clear();
        self.table.all.clear();
        self.table.next = None;
        self.later.clear();
    }
}
