// SPDX-License-Identifier: GPL-3.0-or-later
//! A strum that goes on: a row of strokes in time with the song, for as long
//! as a chord is held. Every key that is down is a string. A string rings until
//! it is struck again, damped or let go, and a rest lets all of them ring.
//!
//! A hand that moves down meets the lowest string first, one that moves up the
//! highest. Without a pattern the effect is the one that it always was, and
//! none of this is made.
use super::{more::*, *};

/// Most strokes in a pattern.
pub const MOST: usize = 32;
pub mod strum {
    pub const TIME: usize = 0;
    pub const ORDER: usize = 1;
    pub const PATTERN: usize = 2;
    pub const COUNT: usize = 3;
    pub const RATE: usize = 4;
    pub const SWING: usize = 5;
    pub const START: usize = 6;
}
use strum::{COUNT, ORDER, PATTERN, RATE, START, SWING, TIME};
pub(super) const SPECS: &[Spec] = &[
    spec("Time per note", (0, 200), 20, 5, Show::Milliseconds),
    choice("Direction", &["Up", "Down", "Alternate", "As played"]),
    choice("Pattern", OFF_ON),
    spec("Strokes", (1, MOST as i16), 8, 1, Show::Number),
    rate("Stroke rate", SLOWEST, EIGHTH),
    percent("Stroke swing", (0, 75), 0),
    choice("Pattern start", &["With song", "First key"]),
];
/// Settings that the first of these effects had.
pub(super) const FIRST: usize = 2;
const LAST: usize = SPECS.len();

/// How a hand goes over the strings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Way {
    #[default]
    Down,
    Up,
    /// Short and quiet, and everything that rang is over.
    Muted,
    Rest,
}
impl Way {
    pub const ALL: [Self; 4] = [Self::Down, Self::Up, Self::Muted, Self::Rest];
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Strings {
    #[default]
    All,
    /// The higher half, with the one in the middle.
    Upper,
    /// The lower half, with the one in the middle.
    Lower,
}
impl Strings {
    pub const ALL: [Self; 3] = [Self::All, Self::Upper, Self::Lower];
}
fn whole(x: &u8) -> bool {
    *x == 100
}
fn plain<T: Default + PartialEq>(x: &T) -> bool {
    *x == T::default()
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Stroke {
    #[serde(skip_serializing_if = "plain")]
    pub way: Way,
    /// Percent of what is held.
    #[serde(skip_serializing_if = "whole")]
    pub velocity: u8,
    /// Percent of the speed that `Time per note` gives.
    #[serde(skip_serializing_if = "whole")]
    pub speed: u8,
    #[serde(skip_serializing_if = "plain")]
    pub strings: Strings,
}
impl Default for Stroke {
    fn default() -> Self {
        Self {
            way: Way::Down,
            velocity: 100,
            speed: 100,
            strings: Strings::All,
        }
    }
}
/// What a stroke has, in the order of its addresses.
pub const STROKE: [Spec; 4] = [
    choice("way", &["Down", "Up", "Muted", "Rest"]),
    percent("velocity", (1, 200), 100),
    percent("speed", (25, 250), 100),
    choice("strings", &["All", "Upper", "Lower"]),
];
/// Where the strokes begin among the addresses of a device, behind the rows of
/// a generator.
pub const STROKES: u16 = 8192;
const EACH: u16 = 8;
pub fn address(stroke: usize, field: usize) -> u16 {
    STROKES + stroke as u16 * EACH + field as u16
}
pub fn named(param: u16) -> Option<(usize, usize)> {
    let k = param.checked_sub(STROKES)?;
    let (stroke, field) = ((k / EACH) as usize, (k % EACH) as usize);
    (stroke < MOST && field < STROKE.len()).then_some((stroke, field))
}
impl Stroke {
    pub fn get(&self, field: usize) -> i16 {
        match field {
            0 => self.way as i16,
            1 => self.velocity.into(),
            2 => self.speed.into(),
            _ => self.strings as i16,
        }
    }
    pub fn set(&mut self, field: usize, value: i16) {
        let Some(s) = STROKE.get(field) else { return };
        let v = value.clamp(s.min, s.max);
        match field {
            0 => self.way = Way::ALL[v as usize],
            1 => self.velocity = v as u8,
            2 => self.speed = v as u8,
            _ => self.strings = Strings::ALL[v as usize],
        }
    }
    fn valid(&self) -> bool {
        let all = STROKE.iter().enumerate();
        let mut all = all.map(|(i, s)| (s.min..=s.max).contains(&self.get(i)));
        all.all(|x| x)
    }
}
pub(super) fn valid(d: &Device) -> bool {
    (d.strokes.is_empty() || d.kind == Kind::Strum)
        && d.strokes.len() <= MOST
        && d.strokes.iter().all(Stroke::valid)
}

/// Patterns to begin from: the rate and a sign for every stroke. See `read`.
pub const PATTERNS: [(&str, i16, &str); 10] = [
    ("Even downs", EIGHTH, "DdDdDdDd"),
    ("Down and up", EIGHTH, "DuDuDuDu"),
    ("Campfire", EIGHTH, "D.dU.udu"),
    ("Slow song", EIGHTH, "D...d.du"),
    ("Off the beat", EIGHTH, ".U.U.U.U"),
    ("Muted backbeat", EIGHTH, "DuxuDuxu"),
    ("Bass and chord", EIGHTH, "b.tub.tu"),
    ("Three beats", EIGHTH, "b.t.tu"),
    ("Gallop", SIXTEENTH, "D.duD.duD.duD.du"),
    ("Busy sixteens", SIXTEENTH, "DuduxuduDuduxudu"),
];
/// Capitals are strong. A bass stroke takes the lower strings, a top one the
/// upper ones, and light strokes up do not reach the low ones either.
fn read(sign: char) -> Stroke {
    let of = |way, velocity, speed, strings| Stroke {
        way,
        velocity,
        speed,
        strings,
    };
    match sign {
        'D' => Stroke::default(),
        'd' => of(Way::Down, 75, 100, Strings::All),
        'U' => of(Way::Up, 95, 120, Strings::All),
        'u' => of(Way::Up, 65, 140, Strings::Upper),
        'b' => of(Way::Down, 100, 100, Strings::Lower),
        't' => of(Way::Down, 80, 130, Strings::Upper),
        'x' => of(Way::Muted, 100, 160, Strings::All),
        _ => of(Way::Rest, 100, 100, Strings::All),
    }
}
impl Device {
    /// A stroke of the pattern. Those that were never touched go down.
    pub fn stroke(&self, i: usize) -> Stroke {
        self.strokes.get(i).copied().unwrap_or_default()
    }
    pub fn stroke_mut(&mut self, i: usize) -> &mut Stroke {
        let i = i.min(MOST - 1);
        if self.strokes.len() <= i {
            self.strokes.resize(i + 1, Stroke::default());
        }
        &mut self.strokes[i]
    }
    pub fn stroke_count(&self) -> usize {
        (self.get(COUNT) as usize).clamp(1, MOST)
    }
    /// Leave out what is as if it had never been touched.
    pub fn trim_strokes(&mut self) {
        let still = Stroke::default();
        let used = self.strokes.iter().rposition(|s| *s != still);
        self.strokes.truncate(used.map_or(0, |i| i + 1));
    }
    /// One of the patterns to begin from, turned on.
    pub fn strummed(mut self, i: usize) -> Self {
        let (_, rate, signs) = PATTERNS[i % PATTERNS.len()];
        self.strokes = signs.chars().map(read).collect();
        self.trim_strokes();
        let count = signs.len() as i16;
        self.with(PATTERN, 1).with(COUNT, count).with(RATE, rate)
    }
    /// Other strokes, always the same for one seed: strong ones on the beat,
    /// and something of everything between them.
    pub fn shake_strokes(&mut self, seed: u64) {
        for i in 0..self.stroke_count() {
            let dice = |k: u64, n: u64| below(hash(hash(seed, i as u64), k), n) as usize;
            let signs = match (i, i % 2) {
                (0, _) => "Db",
                (_, 0) => "DddttxbD",
                _ => "UuuuU..x",
            };
            let pick = signs.as_bytes()[dice(1, signs.len() as u64)] as char;
            *self.stroke_mut(i) = Stroke {
                velocity: (read(pick).velocity as usize - 10 + 5 * dice(2, 4)) as u8,
                ..read(pick)
            };
        }
        self.trim_strokes();
    }
    /// Which of them it has.
    pub fn strum_pattern(&self) -> Option<usize> {
        let n = self.stroke_count();
        let same = |p: &(&str, i16, &str)| {
            (n, self.get(RATE)) == (p.2.len(), p.1)
                && p.2
                    .chars()
                    .enumerate()
                    .all(|(i, c)| self.stroke(i) == read(c))
        };
        PATTERNS.iter().position(same)
    }
}
/// Whether a pattern plays, or may come to do so while these settings move.
pub(super) fn may(d: &Device, moving: &[u16]) -> bool {
    d.kind == Kind::Strum && d.most(moving, |d| d.get(PATTERN)) != 0
}
/// Longest time by which it can outlast what it was given.
pub(super) fn tail(d: &Device, unit: f64) -> Time {
    // A strummed chord has at most one note for each key.
    let all = (d.get(TIME) as f64 * unit) as Time * 128;
    // The slowest stroke takes four times as long, but ends with its keys.
    match d.get(PATTERN) {
        0 => all,
        _ => all.min((MUTED * unit) as Time + 1),
    }
}

/// Milliseconds that a muted string is heard for, and how loud it is.
const MUTED: f64 = 40.;
const QUIET: f32 = 0.45;

/// A note of a string.
struct Rings {
    /// The key that it belongs to.
    key: u64,
    id: u64,
    from: Time,
    /// When it ends, if that is known.
    to: Option<Time>,
    /// How far it was behind its key when no pattern played. It keeps its
    /// length then, and so ends as much later than the key.
    late: Option<Time>,
}
/// The stroke that was the last one, for keys that come a moment later.
#[derive(Clone, Copy)]
struct Swept {
    at: Time,
    gap: f64,
    count: usize,
    stroke: Stroke,
}
pub(super) struct Strokes {
    place: u64,
    clock: Clock,
    v: [i16; LAST],
    list: [Stroke; MOST],
    held: Vec<Event>,
    /// Those that have come without a pattern and are still to be struck.
    fresh: usize,
    flip: bool,
    chord: Time,
    count: usize,
    rings: Vec<Rings>,
    origin: Time,
    next: Option<Time>,
    k: Option<i64>,
    last: Option<usize>,
    swept: Option<Swept>,
    later: Later,
}
impl Strokes {
    pub fn new(m: &Make) -> Self {
        Self {
            place: m.place,
            clock: m.clock.clone(),
            v: std::array::from_fn(|i| m.d.get(i)),
            list: std::array::from_fn(|i| m.d.stroke(i)),
            held: Vec::with_capacity(HELD),
            fresh: 0,
            flip: false,
            chord: Time::MIN / 2,
            count: 0,
            rings: Vec::with_capacity(QUEUE / 2),
            origin: 0,
            next: None,
            k: None,
            last: None,
            swept: None,
            later: Later::new(),
        }
    }
    fn on(&self) -> bool {
        self.v[PATTERN] != 0
    }
    fn rate(&self) -> Time {
        RATES[self.v[RATE] as usize].0 as Time * SUB
    }
    /// When stroke `k` begins, on the clock of the pattern.
    fn line(&self, k: i64) -> Time {
        let rate = self.rate();
        k * rate + rate * self.v[SWING] as Time / 100 * k.rem_euclid(2)
    }
    fn clock(&self, t: Time, now: &Now) -> (Time, Time) {
        match self.v[START] {
            0 => now.song(t),
            _ => (-self.origin, Time::MAX),
        }
    }
    /// The first stroke at a time or after it.
    fn aim(&mut self, t: Time, now: &Now) {
        let (by, until) = self.clock(t, now);
        let mut k = (t + by).div_euclid(self.rate());
        while self.line(k) < t + by {
            k += 1;
        }
        let at = self.line(k) - by;
        (self.next, self.k) = match at < until {
            true => (Some(at), Some(k)),
            false => (Some(until), None),
        };
    }
    /// A hand begins to play.
    fn start(&mut self, t: Time, now: &Now) {
        self.origin = t;
        self.swept = None;
        self.aim(t, now);
        // A chord that comes a moment too late still gets its stroke.
        let (by, _) = self.clock(t, now);
        let Some(k) = self.k else { return };
        let late = t + by - self.line(k - 1);
        if self.next.is_some_and(|n| n > t) && late <= CHORD {
            (self.next, self.k) = (Some(t), Some(k - 1));
        }
    }
    fn stop(&mut self) {
        (self.next, self.k, self.swept) = (None, None, None);
    }
    /// Notes of a key end at a time, and those that have not begun never do.
    /// All of them without a key.
    fn end(&mut self, key: Option<u64>, at: Time, now: Time, out: &mut Vec<Event>) {
        let later = &mut self.later;
        self.rings.retain_mut(|r| {
            if key.is_some_and(|k| k != r.key) {
                return true;
            }
            if r.from > now || r.from == now && later.begins(r.id) {
                later.cancel(r.id, r.to.is_none());
                return false;
            }
            match r.to {
                Some(to) if to <= at => {}
                Some(_) => {
                    later.cut(r.id);
                    later.owe(1);
                    later.off(at, r.id);
                }
                None => later.off(at, r.id),
            }
            r.to = Some(r.to.map_or(at, |to| to.min(at)));
            true
        });
        if at <= now {
            later.play(now, out);
        }
    }
    /// Which of the held keys a stroke meets.
    fn part(strings: Strings, n: usize) -> std::ops::Range<usize> {
        match strings {
            Strings::All => 0..n,
            Strings::Upper => n / 2..n,
            Strings::Lower => 0..n.div_ceil(2),
        }
    }
    /// Strike the string of one key, `i` strings behind the first one.
    fn pluck(&mut self, key: usize, t: Time, now: Time, stroke: Stroke, out: &mut Vec<Event>) {
        let source = self.held[key];
        if !self.later.room() || self.rings.len() == self.rings.capacity() {
            return;
        }
        self.end(Some(source.id), t, now, out);
        let muted = stroke.way == Way::Muted;
        let level = stroke.velocity as f32 / 100. * if muted { QUIET } else { 1. };
        let id = child(self.place, source.id, t as u64);
        let note = Event {
            at: t,
            id,
            velocity: loud(source.velocity as f32 * level),
            len: 0,
            ..source
        };
        let to = muted.then(|| {
            let most = self.rate() / 2;
            t + self.clock.span(t, MUTED).clamp(1, most.max(1))
        });
        match (to, t <= now) {
            (Some(to), true) => self.later.whole(note, to - t, out),
            (Some(to), false) => {
                self.later.on(note.lasting(to - t));
                self.later.off(to, id);
            }
            (None, true) => {
                self.later.owe(1);
                out.push(note);
            }
            (None, false) => self.later.on(note),
        }
        self.rings.push(Rings {
            key: source.id,
            id,
            from: t,
            to,
            late: None,
        });
    }
    fn sweep(&mut self, stroke: Stroke, t: Time, out: &mut Vec<Event>) {
        if stroke.way == Way::Rest {
            self.swept = None;
            return;
        }
        if stroke.way == Way::Muted {
            self.end(None, t, t, out);
        }
        let gap = self.v[TIME] as f64 * 100. / stroke.speed.max(1) as f64 * self.clock.unit(t);
        let part = Self::part(stroke.strings, self.held.len());
        let count = part.len();
        for i in 0..count {
            let key = match stroke.way {
                Way::Up => part.end - 1 - i,
                _ => part.start + i,
            };
            self.pluck(key, t + (i as f64 * gap) as Time, t, stroke, out);
        }
        self.swept = Some(Swept {
            at: t,
            gap,
            count,
            stroke,
        });
    }
    /// A key that came a moment after the others of its chord.
    fn join(&mut self, key: usize, t: Time, out: &mut Vec<Event>) {
        let near = |s: &Swept| t > s.at && t - s.at <= CHORD;
        // A stroke that comes right now takes it along.
        let own = self.next.is_none_or(|n| n > t);
        let Some(s) = self.swept.filter(|s| own && near(s)) else {
            return;
        };
        if Self::part(s.stroke.strings, self.held.len()).contains(&key) {
            let at = s.at + (s.count as f64 * s.gap) as Time;
            self.pluck(key, at.max(t), t, s.stroke, out);
            self.swept = Some(Swept {
                count: s.count + 1,
                ..s
            });
        }
    }
    /// What has come without a pattern gets one stroke, and rings.
    fn single(&mut self, t: Time, out: &mut Vec<Event>) {
        if t > self.chord + CHORD {
            (self.chord, self.count) = (t, 0);
            self.flip = !self.flip;
        }
        let down = match self.v[ORDER] {
            1 => true,
            2 => !self.flip,
            _ => false,
        };
        let new = |r: &Self, i: &usize| !r.rings.iter().any(|x| x.key == r.held[*i].id);
        let gap = self.v[TIME] as f64 * self.clock.unit(t);
        for k in 0..self.held.len() {
            let i = if down { self.held.len() - 1 - k } else { k };
            if new(self, &i) {
                let at = t + (self.count as f64 * gap) as Time;
                self.count += 1;
                let some = self.rings.len();
                self.pluck(i, at, t, Stroke::default(), out);
                // `pluck` leaves it out if there is no room for it.
                if let Some(r) = self.rings.get_mut(some) {
                    r.late = Some(at - t);
                }
            }
        }
        self.fresh = 0;
    }
}
impl Extra for Strokes {
    fn take(&mut self, e: Event, now: &Now, out: &mut Vec<Event>) {
        match e.act {
            Act::Close => {
                self.held.clear();
                self.stop();
                self.end(None, e.at, e.at, out);
                out.push(e);
            }
            Act::On => {
                if self.held.len() == HELD {
                    return;
                }
                let first = self.held.is_empty();
                let i = self
                    .held
                    .partition_point(|h| (h.key, h.at) <= (e.key, e.at));
                self.held.insert(i, e);
                if !self.on() {
                    self.fresh += 1;
                    self.next = Some(e.at);
                } else if first {
                    self.start(e.at, now);
                } else {
                    self.join(i, e.at, out);
                }
            }
            Act::Off => {
                let Some(i) = self.held.iter().position(|h| h.id == e.id) else {
                    return;
                };
                self.held.remove(i);
                let mut rings = self.rings.iter_mut();
                let single = rings.find(|r| r.key == e.id && r.late > Some(0) && r.to.is_none());
                if let Some(r) = single {
                    let to = e.at + r.late.unwrap_or(0);
                    r.to = Some(to);
                    self.later.off(to, r.id);
                } else {
                    self.end(Some(e.id), e.at, e.at, out);
                }
                if self.held.is_empty() {
                    self.stop();
                }
            }
            Act::Control | Act::Shape => {}
        }
    }
    fn due(&self) -> Option<Time> {
        self.next.into_iter().chain(self.later.due()).min()
    }
    fn play(&mut self, t: Time, now: &Now, out: &mut Vec<Event>) {
        self.later.play(t, out);
        self.rings.retain(|r| r.to.is_none_or(|to| to > t));
        while self.next.is_some_and(|n| n <= t) {
            if !self.on() {
                (self.next, self.k) = (None, None);
                if self.fresh > 0 {
                    self.single(t, out);
                }
                return;
            }
            let Some(k) = self.k else {
                // Behind a jump all is counted anew.
                self.aim(t, now);
                continue;
            };
            let i = k.rem_euclid((self.v[COUNT] as i64).max(1)) as usize;
            self.last = Some(i);
            self.sweep(self.list[i], t, out);
            let (by, until) = self.clock(t, now);
            let (next, place) = (self.line(k + 1), t + by);
            if next > place && next - place <= 2 * self.rate() {
                (self.next, self.k) = match next - by < until {
                    true => (Some(next - by), Some(k + 1)),
                    false => (Some(until), None),
                };
            } else {
                self.aim(t + 1, now);
            }
        }
    }
    fn idle(&self) -> bool {
        self.held.is_empty() && self.later.empty()
    }
    fn reset(&mut self) {
        self.stop();
        self.held.clear();
        self.rings.clear();
        self.later.clear();
        (self.fresh, self.count, self.last) = (0, 0, None);
        (self.chord, self.flip, self.origin) = (Time::MIN / 2, false, 0);
    }
    fn heads(&self) -> Option<rows::Heads> {
        let mut out = [None; rows::ROWS];
        let runs = self.k.is_some() && self.on();
        out[0] = self.last.filter(|_| runs).map(|i| i as u8);
        Some(out)
    }
    fn turn(&mut self, m: &Make) {
        let was = self.on();
        for (i, v) in self.v.iter_mut().enumerate() {
            *v = m.d.get(i);
        }
        for (i, s) in self.list.iter_mut().enumerate() {
            *s = m.d.stroke(i);
        }
        if self.on() && !was && !self.held.is_empty() {
            // Counted from here, or from the song at its next stroke.
            self.origin = m.at;
            (self.next, self.k, self.fresh) = (Some(m.at), None, 0);
        }
    }
}
#[cfg(test)]
#[path = "strokes_tests.rs"]
mod tests;
