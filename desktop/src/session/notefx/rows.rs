// SPDX-License-Identifier: GPL-3.0-or-later
//! A generator: up to eight rows of steps, each with a length, a rate and a
//! direction of its own, so that rows of different lengths drift against each
//! other and meet again.
//!
//! Which step a row is at follows from the place in the song, or from the time
//! since a key was struck, and from nothing that happened before. A row stands
//! on step `k` from `k` times its rate on, a swung one a little later for
//! every odd `k`. A loop around the song, a jump or another tempo therefore
//! leads to the same step as playing all the way up to it.
use super::{more::*, *};

/// The step that each row has played last.
pub type Heads = [Option<u8>; ROWS];
/// Rows of one device, and most repeats in one step.
pub const ROWS: usize = 8;
pub const MOST: u8 = 16;
/// Settings of the whole device.
pub mod all {
    pub const START: usize = 0;
    pub const PLAYS: usize = 1;
    pub const HOLD: usize = 2;
    pub const KEY: usize = 3;
    pub const VELOCITY: usize = 4;
    pub const LENGTH: usize = 5;
    pub const SEED: usize = 6;
    pub const COUNT: usize = 7;
}
/// Settings of one row, behind those of the whole device. See `at`.
pub mod own {
    pub const MUTE: usize = 0;
    pub const PLAYS: usize = 1;
    pub const KEY: usize = 2;
    pub const MOVED: usize = 3;
    pub const STEPS: usize = 4;
    pub const RATE: usize = 5;
    pub const WAY: usize = 6;
    pub const SWING: usize = 7;
    pub const SEED: usize = 8;
    pub const CHANNEL: usize = 9;
    pub const COUNT: usize = 10;
}
/// Where a setting of a row stands among those of the device.
pub const fn at(row: usize, own: usize) -> usize {
    all::COUNT + row * own::COUNT + own
}
const STARTS: &[&str] = &["With song", "First key", "Every key"];
const PLAYS: &[&str] = &["Held keys", "All the time"];
const TAKES: &[&str] = &["Own key", "All held", "Lowest", "Highest", "Latest"];
const WAYS: &[&str] = &["Forward", "Backward", "There and back", "Random"];
macro_rules! row {
    ($n:literal, $key:literal) => {
        [
            choice(concat!("Row ", $n, " mute"), OFF_ON),
            choice(concat!("Row ", $n, " plays"), TAKES),
            spec(concat!("Row ", $n, " key"), (0, 127), $key, 1, Show::Key),
            pitch(concat!("Row ", $n, " moved by"), 48, 0),
            spec(
                concat!("Row ", $n, " steps"),
                (1, LONG as i16),
                16,
                1,
                Show::Number,
            ),
            rate(concat!("Row ", $n, " rate"), SLOWEST, SIXTEENTH),
            choice(concat!("Row ", $n, " direction"), WAYS),
            percent(concat!("Row ", $n, " swing"), (0, 75), 0),
            spec(concat!("Row ", $n, " seed"), (0, 999), 0, 1, Show::Number),
            spec(
                concat!("Row ", $n, " channel"),
                (0, 16),
                0,
                1,
                Show::Named("As played"),
            ),
        ]
    };
}
const WHOLE: [Spec; all::COUNT] = [
    choice("Start", STARTS),
    choice("Plays", PLAYS),
    choice("Hold", OFF_ON),
    choice("Into the key", OFF_ON),
    percent("Velocity", (1, 200), 100),
    percent("Length", (5, 200), 100),
    spec("Seed", (0, 999), 0, 1, Show::Number),
];
pub(super) const SPECS: &[Spec] = {
    const EACH: [[Spec; own::COUNT]; ROWS] = [
        row!("1", 36),
        row!("2", 38),
        row!("3", 42),
        row!("4", 46),
        row!("5", 39),
        row!("6", 41),
        row!("7", 45),
        row!("8", 49),
    ];
    const ALL: [Spec; all::COUNT + ROWS * own::COUNT] = {
        let mut out = [WHOLE[0]; all::COUNT + ROWS * own::COUNT];
        let mut i = 0;
        while i < out.len() {
            out[i] = if i < all::COUNT {
                WHOLE[i]
            } else {
                EACH[(i - all::COUNT) / own::COUNT][(i - all::COUNT) % own::COUNT]
            };
            i += 1;
        }
        out
    };
    &ALL
};

// ------------------------------------------------------------------- the steps

fn no(x: &bool) -> bool {
    !x
}
fn whole(x: &u8) -> bool {
    *x == 100
}
fn once(x: &u8) -> bool {
    *x == 1
}
fn usual(x: &u8) -> bool {
    *x == GATE
}
const GATE: u8 = 80;
/// One step of a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Cell {
    #[serde(skip_serializing_if = "no")]
    pub on: bool,
    /// Percent of what is held.
    #[serde(skip_serializing_if = "whole")]
    pub velocity: u8,
    #[serde(skip_serializing_if = "whole")]
    pub chance: u8,
    /// Attacks that share the time of the step.
    #[serde(skip_serializing_if = "once")]
    pub repeats: u8,
    /// Percent of the step, or of each of its repeats.
    #[serde(skip_serializing_if = "usual")]
    pub gate: u8,
    /// It lasts up to the next step, and through it if that one is on.
    #[serde(skip_serializing_if = "no")]
    pub tie: bool,
}
impl Default for Cell {
    fn default() -> Self {
        Self {
            on: false,
            velocity: 100,
            chance: 100,
            repeats: 1,
            gate: GATE,
            tie: false,
        }
    }
}
/// Where the steps begin among the addresses of a device. Each row takes
/// `SPAN` of them and each step `EACH`, and `CELL` names what is there.
pub const CELLS: u16 = 1024;
const SPAN: u16 = EACH * LONG as u16;
const EACH: u16 = 8;
pub const CELL: [Spec; 6] = [
    choice("on", OFF_ON),
    percent("velocity", (1, 200), 100),
    percent("chance", (0, 100), 100),
    spec("repeats", (1, MOST as i16), 1, 1, Show::Number),
    percent("gate", (5, 100), GATE as i16),
    choice("tie", OFF_ON),
];
impl Cell {
    pub fn get(&self, field: usize) -> i16 {
        match field {
            0 => self.on.into(),
            1 => self.velocity.into(),
            2 => self.chance.into(),
            3 => self.repeats.into(),
            4 => self.gate.into(),
            _ => self.tie.into(),
        }
    }
    pub fn set(&mut self, field: usize, value: i16) {
        let Some(s) = CELL.get(field) else { return };
        let v = value.clamp(s.min, s.max);
        match field {
            0 => self.on = v != 0,
            1 => self.velocity = v as u8,
            2 => self.chance = v as u8,
            3 => self.repeats = v as u8,
            4 => self.gate = v as u8,
            _ => self.tie = v != 0,
        }
    }
    fn valid(&self) -> bool {
        CELL.iter()
            .enumerate()
            .all(|(i, s)| (s.min..=s.max).contains(&self.get(i)))
    }
}
/// The address of a part of a step.
pub fn address(row: usize, step: usize, field: usize) -> u16 {
    CELLS + row as u16 * SPAN + step as u16 * EACH + field as u16
}
/// The row, the step and the part that an address names.
pub fn named(param: u16) -> Option<(usize, usize, usize)> {
    let k = param.checked_sub(CELLS)?;
    let (row, step, field) = (k / SPAN, k % SPAN / EACH, k % EACH);
    ((row as usize) < ROWS && (field as usize) < CELL.len()).then_some((
        row as usize,
        step as usize,
        field as usize,
    ))
}
/// What a new one begins with, so that it can be heard.
pub(super) fn fresh() -> Vec<Vec<Cell>> {
    let beat = |i: usize| Cell {
        on: i.is_multiple_of(4),
        ..Cell::default()
    };
    vec![(0..16).map(beat).collect()]
}
pub(super) fn valid(d: &Device) -> bool {
    (d.rows.is_empty() || d.kind == Kind::Rows)
        && d.rows.len() <= ROWS
        && d.rows
            .iter()
            .all(|r| r.len() <= LONG && r.iter().all(Cell::valid))
}
impl Device {
    /// A step of a row. Those that were never touched are off.
    pub fn cell(&self, row: usize, step: usize) -> Cell {
        let of = self.rows.get(row).and_then(|r| r.get(step));
        of.copied().unwrap_or_default()
    }
    /// The same for editing.
    pub fn cell_mut(&mut self, row: usize, step: usize) -> &mut Cell {
        let (row, step) = (row.min(ROWS - 1), step.min(LONG - 1));
        if self.rows.len() <= row {
            self.rows.resize(row + 1, vec![]);
        }
        let list = &mut self.rows[row];
        if list.len() <= step {
            list.resize(step + 1, Cell::default());
        }
        &mut list[step]
    }
    /// Leave out what is as if it had never been touched.
    pub fn trim_rows(&mut self) {
        let still = Cell::default();
        for r in &mut self.rows {
            let used = r.iter().rposition(|c| *c != still).map_or(0, |i| i + 1);
            r.truncate(used);
        }
        let used = self.rows.iter().rposition(|r| !r.is_empty());
        self.rows.truncate(used.map_or(0, |i| i + 1));
    }
    /// Room for every step, so that changing one takes no memory.
    pub(super) fn fill_rows(&mut self) {
        self.rows.resize(ROWS, vec![]);
        for r in &mut self.rows {
            r.resize(LONG, Cell::default());
        }
    }
    /// How many steps a row has.
    pub fn row_steps(&self, row: usize) -> usize {
        (self.get(at(row, own::STEPS)) as usize).clamp(1, LONG)
    }
    /// Turn a row by so many steps. What leaves it comes back at its other end.
    pub fn shift_row(&mut self, row: usize, by: i32) {
        let n = self.row_steps(row);
        let old: Vec<Cell> = (0..n).map(|i| self.cell(row, i)).collect();
        for (i, c) in old.into_iter().enumerate() {
            let to = (i as i64 + by as i64).rem_euclid(n as i64) as usize;
            *self.cell_mut(row, to) = c;
        }
        self.trim_rows();
    }
    /// Other steps for a row, always the same for one seed: about two of five
    /// are on, a few of those only now and then or more than once.
    pub fn shake_row(&mut self, row: usize, seed: u64) {
        let n = self.row_steps(row);
        for i in 0..n {
            let dice = |k: u64, n: u64| below(hash(hash(seed, i as u64), k), n);
            let cell = Cell {
                on: dice(1, 100) < 42,
                velocity: 55 + dice(2, 14) as u8 * 5,
                chance: match dice(3, 8) {
                    0 => 50,
                    1 => 75,
                    _ => 100,
                },
                repeats: match dice(4, 12) {
                    0 => 2,
                    1 => 3,
                    _ => 1,
                },
                gate: 30 + dice(5, 13) as u8 * 5,
                tie: dice(6, 12) == 0,
            };
            *self.cell_mut(row, i) = cell;
        }
        if (0..n).all(|i| !self.cell(row, i).on) {
            self.cell_mut(row, 0).on = true;
        }
        self.trim_rows();
    }
}

// ------------------------------------------------------------------ the clock

/// How a row goes through its steps.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Walk {
    rate: Time,
    swing: Time,
    count: u64,
    way: i16,
    seed: u64,
}
impl Walk {
    fn new(d: &Device, row: usize, seed: u64) -> Self {
        let q = |i: usize| d.get(at(row, i));
        let rate = RATES[q(own::RATE) as usize].0 as Time * SUB;
        Self {
            rate,
            swing: rate * q(own::SWING) as Time / 100,
            count: d.row_steps(row) as u64,
            way: q(own::WAY),
            seed: hash(hash(seed, row as u64 + 1), q(own::SEED) as u64),
        }
    }
    /// When step `k` begins.
    fn line(&self, k: i64) -> Time {
        k * self.rate + self.swing * k.rem_euclid(2)
    }
    /// The first step at a place or after it.
    fn seek(&self, place: Time) -> i64 {
        let k = place.div_euclid(self.rate);
        if self.line(k) >= place {
            k
        } else {
            k + 1
        }
    }
    /// The step of the row that is played as number `k`.
    fn index(&self, k: i64) -> usize {
        let n = self.count as i64;
        (match self.way {
            1 => n - 1 - k.rem_euclid(n),
            2 => {
                let lap = (2 * n - 2).max(1);
                let i = k.rem_euclid(lap);
                if i < n {
                    i
                } else {
                    lap - i
                }
            }
            3 => below(hash(self.seed, hash(k as u64, 0x57E9)), n as u64) as i64,
            _ => k.rem_euclid(n),
        }) as usize
    }
}

struct Row {
    walk: Walk,
    /// The settings of the row, as they are.
    v: [i16; own::COUNT],
    cells: [Cell; LONG],
    /// When something happens next: step `k`, or only a look at the clock.
    next: Option<Time>,
    k: Option<i64>,
    /// The step it has played last, for the picture.
    last: Option<usize>,
    /// The last step that a tie has taken in.
    tied: Option<i64>,
}
#[derive(Clone, Copy)]
struct Sounding {
    from: Time,
    to: Time,
    id: u64,
}
pub(super) struct Rows {
    place: u64,
    v: [i16; all::COUNT],
    rows: Vec<Row>,
    held: Vec<(Event, bool)>,
    /// Where time began for steps that count from a key.
    origin: Time,
    runs: bool,
    /// The clip has begun, and rows may play without any key.
    open: Option<Time>,
    closed: bool,
    moves: bool,
    /// Look at whether it should run.
    wake: Option<Time>,
    sounding: Vec<Sounding>,
    later: Later,
}
/// Most notes that wait or sound at once.
const FULL: usize = QUEUE / 2;
/// Events that a chain can say in one block. Eight rows that strike everything
/// under both hands many times in a step say more than any other effect.
pub(super) fn room(chain: &Chain) -> usize {
    match chain.all().iter().any(|d| d.kind == Kind::Rows) {
        true => QUEUE * 4,
        false => QUEUE,
    }
}
/// Whether there are rows in a chain or anywhere inside of it.
fn within(chain: &Chain) -> bool {
    let own = |d: &&Device| d.kind == Kind::Rows || d.chains.iter().any(within);
    chain.all().iter().any(own)
}
impl Plan {
    /// Events that whatever plays the notes needs room for in one block, as it
    /// takes nothing from the heap while it plays.
    pub fn crowd(&self) -> usize {
        match within(&self.fx) {
            true => QUEUE * 4,
            false => QUEUE,
        }
    }
}

impl Rows {
    pub fn new(m: &Make) -> Self {
        let row = |r: usize| Row {
            walk: Walk::new(m.d, r, Self::seed(m)),
            v: std::array::from_fn(|i| m.d.get(at(r, i))),
            cells: std::array::from_fn(|i| m.d.cell(r, i)),
            next: None,
            k: None,
            last: None,
            tied: None,
        };
        Self {
            place: m.place,
            v: std::array::from_fn(|i| m.d.get(i)),
            rows: (0..ROWS).map(row).collect(),
            held: Vec::with_capacity(HELD),
            origin: 0,
            runs: false,
            open: None,
            closed: false,
            moves: m.moves,
            wake: None,
            sounding: Vec::with_capacity(FULL),
            later: Later::new(),
        }
    }
    fn seed(m: &Make) -> u64 {
        hash(m.seed, m.d.get(all::SEED) as u64)
    }
    fn always(&self) -> bool {
        self.open.is_some() && !self.closed && self.v[all::PLAYS] != 0
    }
    /// What has to be added to a time to get the place that steps are counted
    /// from, and the time up to which that holds.
    fn clock(&self, t: Time, now: &Now) -> (Time, Time) {
        match self.v[all::START] {
            0 => now.song(t),
            _ => (-self.origin, Time::MAX),
        }
    }
    /// Go on from a time, whatever was before it.
    fn seek(&mut self, t: Time, now: &Now) {
        for r in 0..self.rows.len() {
            self.rows[r].tied = None;
            self.aim(r, t, now);
        }
        self.runs = true;
    }
    /// The first step of a row at a time or after it.
    fn aim(&mut self, r: usize, t: Time, now: &Now) {
        let (by, until) = self.clock(t, now);
        let row = &mut self.rows[r];
        let k = row.walk.seek(t + by);
        let at = row.walk.line(k) - by;
        (row.next, row.k) = match at < until {
            true => (Some(at), Some(k)),
            false => (Some(until), None),
        };
    }
    fn start(&mut self, t: Time, now: &Now, out: &mut Vec<Event>) {
        if self.v[all::START] != 0 {
            self.hush(t, out);
            self.origin = t;
        }
        self.seek(t, now);
    }
    fn stop(&mut self, t: Time, out: &mut Vec<Event>) {
        self.runs = false;
        for r in &mut self.rows {
            (r.next, r.k, r.tied) = (None, None, None);
        }
        self.hush(t, out);
    }
    /// What sounds ends now, and what was still to come does not.
    fn hush(&mut self, t: Time, out: &mut Vec<Event>) {
        for s in self.sounding.drain(..) {
            let begun = s.from < t || s.from == t && !self.later.begins(s.id);
            if begun && s.to >= t {
                out.push(Event::off(t, s.id));
            }
        }
        self.later.clear();
    }
    /// Whether it should run now, after something has changed.
    fn check(&mut self, t: Time, now: &Now, out: &mut Vec<Event>) {
        if self.v[all::HOLD] == 0 || self.closed {
            self.held.retain(|h| h.1);
        }
        match (self.runs, self.always() || !self.held.is_empty()) {
            (false, true) => self.start(t, now, out),
            (true, false) => self.stop(t, out),
            _ => {}
        }
    }
    /// Row `r` has something to do.
    fn step(&mut self, r: usize, t: Time, now: &Now, out: &mut Vec<Event>) {
        let Some(k) = self.rows[r].k else {
            // Behind a jump all is counted anew, and a step may begin here.
            self.rows[r].tied = None;
            return self.aim(r, t, now);
        };
        self.rows[r].last = Some(self.rows[r].walk.index(k));
        if self.rows[r]
            .tied
            .is_none_or(|to| k > to || k < to - 2 * LONG as i64)
        {
            self.rows[r].tied = None;
            self.strike(r, k, t, now, out);
        }
        // The next one, if it still is where it was going to be. The rate may
        // have changed, or live keys follow a song that has jumped.
        let (by, until) = self.clock(t, now);
        let row = &mut self.rows[r];
        let (next, place) = (row.walk.line(k + 1), t + by);
        if next > place && next - place <= 2 * row.walk.rate {
            (row.next, row.k) = match next - by < until {
                true => (Some(next - by), Some(k + 1)),
                false => (Some(until), None),
            };
            return;
        }
        row.tied = None;
        self.aim(r, t + 1, now);
    }
    fn strike(&mut self, r: usize, k: i64, t: Time, now: &Now, out: &mut Vec<Event>) {
        let (row, v) = (&self.rows[r], self.v);
        let (walk, q) = (row.walk, row.v);
        let cell = |k: i64| row.cells[walk.index(k)];
        let first = cell(k);
        let luck = below(hash(walk.seed, hash(k as u64, 0xC4A2)), 100);
        if !first.on || q[own::MUTE] != 0 || luck >= first.chance as u64 {
            return;
        }
        // How far ties go. Steps that they take in are not struck again.
        let mut last = k;
        while cell(last).tie && cell(last + 1).on && last - k < LONG as i64 {
            last += 1;
        }
        let begin = walk.line(k);
        let long = |k: i64| walk.line(k + 1) - walk.line(k);
        let part = |time: Time, gate: u8| {
            let gate = gate as Time * v[all::LENGTH] as Time;
            (time * gate / 10_000).clamp(1, time.max(1))
        };
        let end = match cell(last) {
            c if c.tie => walk.line(last + 1) - begin,
            c if last > k => walk.line(last) - begin + part(long(last), c.gate),
            _ => 0,
        };
        let count = first.repeats.max(1) as Time;
        let step = long(k);
        let from = |i: Time| step * i / count;
        let held = self.held.len();
        let list = match q[own::PLAYS] {
            0 => 0..1,
            1 => 0..held,
            2 => 0..held.min(1),
            3 => held.max(1) - 1..held,
            _ => {
                let place = |i: &usize| (self.held[*i].0.at, *i);
                let latest = (0..held).max_by_key(place);
                latest.map_or(0..0, |i| i..i + 1)
            }
        };
        let of = now.key(t).filter(|_| v[all::KEY] != 0);
        let mut before = None;
        for i in list {
            // A row with a key of its own is as loud as the key struck last.
            let source = match q[own::PLAYS] {
                0 => {
                    let latest = self.held.iter().max_by_key(|h| (h.0.at, h.0.key));
                    Event {
                        channel: latest.map_or(0, |h| h.0.channel),
                        ..Event::on(
                            t,
                            0,
                            q[own::KEY] as u8,
                            latest.map_or(100, |h| h.0.velocity),
                            0,
                        )
                    }
                }
                _ => {
                    let e = self.held[i].0;
                    let Ok(key @ 0..=127) = u8::try_from(e.key as i16 + q[own::MOVED]) else {
                        continue;
                    };
                    Event { key, ..e }
                }
            };
            let key = of.map_or(source.key, |of| of.snap(source.key, key::Pull::Nearest));
            // Two that are pulled to the same key are one.
            if before.replace(key) == Some(key) {
                continue;
            }
            let name = hash(hash(t as u64, r as u64), source.id);
            let level = first.velocity as f32 * v[all::VELOCITY] as f32 / 1e4;
            let velocity = loud(source.velocity as f32 * level);
            for n in 0..count {
                if !self.later.room() || self.sounding.len() == FULL {
                    return;
                }
                let at = t + from(n);
                let len = match end {
                    end if end > 0 && n == count - 1 => end - from(n),
                    _ => part(from(n + 1) - from(n), first.gate),
                };
                let len = len.max(1);
                let id = child(self.place, name, n as u64);
                let note = Event {
                    at,
                    id,
                    key,
                    velocity,
                    channel: match q[own::CHANNEL] {
                        0 => source.channel,
                        c => c as u8 - 1,
                    },
                    ..source
                };
                if n == 0 {
                    self.later.whole(note, len, out);
                } else {
                    self.later.on(note.lasting(len));
                    self.later.off(at + len, id);
                }
                self.sounding.push(Sounding {
                    from: at,
                    to: at + len,
                    id,
                });
            }
        }
        if last > k {
            self.rows[r].tied = Some(last);
        }
    }
}
impl Extra for Rows {
    fn take(&mut self, e: Event, now: &Now, out: &mut Vec<Event>) {
        match e.act {
            Act::Close => {
                self.closed = true;
                self.held.clear();
                if self.runs {
                    self.stop(e.at, out);
                }
                out.push(e);
            }
            Act::On => {
                if self.v[all::HOLD] != 0 && !self.held.iter().any(|h| h.1) {
                    // A new hand takes the place of what was held.
                    self.held.clear();
                }
                if self.held.len() == HELD {
                    return;
                }
                let first = self.held.is_empty();
                let place = |h: &(Event, bool)| (h.0.key, h.0.at) <= (e.key, e.at);
                let at = self.held.partition_point(place);
                self.held.insert(at, (e, true));
                let again = match self.v[all::START] {
                    0 => false,
                    1 => first,
                    _ => true,
                };
                if again || !self.runs {
                    self.start(e.at, now, out);
                }
            }
            Act::Off => {
                let Some(i) = self.held.iter().position(|h| h.0.id == e.id) else {
                    return;
                };
                if self.v[all::HOLD] != 0 && !self.closed {
                    self.held[i].1 = false;
                    return;
                }
                self.held.remove(i);
                if self.held.is_empty() && !self.always() && self.runs {
                    self.stop(e.at, out);
                }
            }
            Act::Control | Act::Shape => {}
        }
    }
    fn due(&self) -> Option<Time> {
        let rows = self.rows.iter().filter_map(|r| r.next);
        rows.chain(self.wake).chain(self.later.due()).min()
    }
    fn play(&mut self, t: Time, now: &Now, out: &mut Vec<Event>) {
        if self.wake.is_some_and(|w| w <= t) {
            self.wake = None;
            self.check(t, now, out);
        }
        self.later.play(t, out);
        self.sounding.retain(|s| s.to > t);
        for r in 0..self.rows.len() {
            while self.rows[r].next.is_some_and(|n| n <= t) {
                self.step(r, t, now, out);
            }
        }
    }
    fn idle(&self) -> bool {
        let waits = self.open.is_some() && !self.closed && (self.moves || self.always());
        self.held.is_empty() && self.later.empty() && !waits
    }
    fn reset(&mut self) {
        self.held.clear();
        self.sounding.clear();
        self.later.clear();
        for r in &mut self.rows {
            (r.next, r.k, r.last, r.tied) = (None, None, None, None);
        }
        (self.runs, self.closed, self.origin) = (false, false, 0);
        self.wake = self.open;
    }
    fn open(&mut self, at: Time) -> bool {
        self.open = Some(at);
        self.wake = Some(at);
        self.moves || self.v[all::PLAYS] != 0
    }
    fn heads(&self) -> Option<Heads> {
        let mut out = [None; ROWS];
        for (to, r) in out.iter_mut().zip(&self.rows) {
            *to = r.last.filter(|_| self.runs).map(|i| i as u8);
        }
        Some(out)
    }
    fn turn(&mut self, m: &Make) {
        let seed = Self::seed(m);
        for (i, v) in self.v.iter_mut().enumerate() {
            *v = m.d.get(i);
        }
        for (r, row) in self.rows.iter_mut().enumerate() {
            row.walk = Walk::new(m.d, r, seed);
            for (i, v) in row.v.iter_mut().enumerate() {
                *v = m.d.get(at(r, i));
            }
            for (i, c) in row.cells.iter_mut().enumerate() {
                *c = m.d.cell(r, i);
            }
        }
        self.wake = Some(m.at);
    }
}

impl Plan {
    /// How far the song is ahead of the notes of a span, by the time from which
    /// that is so: a loop around the song goes back in the middle of it.
    pub(super) fn songs(&self, span: &Span, timing: &Timing) -> Arc<[(Time, Time)]> {
        /// Rounds of a loop that are told apart.
        const LAPS: usize = 4096;
        let mut out = vec![];
        if !self.counts() {
            return out.into();
        }
        let (song, mut at) = (span.song, span.from);
        while at < span.to && out.len() < LAPS {
            let after = (at - span.from) as i64;
            // Within a loop or not, a clip may have begun ahead of the song.
            let place = match song.lap {
                0 => song.at + after,
                _ => song.frame(after) as i64,
            };
            let beat = tempo::beat(&self.sections, place as f64);
            let time = timing.time(at);
            // Clips begin on whole frames, and steps on whole ticks.
            let tick = beat * PPQ as f64 - time as f64 / SUB as f64;
            out.push((time, tick.round() as Time * SUB));
            let edge = (song.from + song.lap) as i64;
            if song.lap == 0 || edge <= place {
                break;
            }
            at += (edge - place) as u64;
        }
        out.into()
    }
}
#[cfg(test)]
#[path = "rows_tests.rs"]
mod tests;
