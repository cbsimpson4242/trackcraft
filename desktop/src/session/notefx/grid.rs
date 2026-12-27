// SPDX-License-Identifier: GPL-3.0-or-later
//! Notes on the grid of the song: played there, or moved there as they come.
use super::{more::*, *};

pub(super) const QUANTIZE: &[Spec] = &[
    rate("Grid", SLOWEST, SIXTEENTH),
    percent("Strength", (0, 100), 100),
    percent("Swing", (0, 75), 0),
    choice("Move to", &["Nearest step", "Next step"]),
    percent("Let pass", (0, 50), 0),
    choice("Note ends", &["Same length", "On the grid"]),
];
fn step(d: &Device) -> Time {
    RATES[d.get(0) as usize].0 as Time * SUB
}
/// Half of the widest gap between two steps, as far as notes are moved: the
/// nearest step can be that far back.
pub(super) fn wait(d: &Device) -> Time {
    if d.get(3) != 0 {
        return 0;
    }
    let wide = step(d) * (100 + d.get(2) as Time) / 200;
    (wide * d.get(1) as Time + 99) / 100
}
/// Furthest a note can go.
pub(super) fn reach(d: &Device) -> Time {
    wait(d) + step(d) * 2
}
struct Shift {
    id: u64,
    out: Time,
    by: Time,
}
pub(super) struct Quantize {
    step: Time,
    strength: Time,
    /// How late every second step is.
    swing: Time,
    next: bool,
    /// Notes this much after a step are on it already.
    pass: Time,
    ends: bool,
    wait: Time,
    held: Vec<Shift>,
    later: Later,
}
impl Quantize {
    pub fn new(m: &Make) -> Self {
        let step = step(m.d);
        Self {
            step,
            strength: m.d.get(1) as Time,
            swing: step * m.d.get(2) as Time / 100,
            next: m.on(3),
            pass: step * m.d.get(4) as Time / 100,
            ends: m.on(5),
            wait: m.wait,
            held: Vec::with_capacity(HELD),
            later: Later::new(),
        }
    }
    /// The step a note belongs to, for a place on the grid.
    fn aim(&self, t: Time) -> Time {
        let line = |k: Time| k * self.step + self.swing * k.rem_euclid(2);
        let mut k = t.div_euclid(self.step);
        if line(k) > t {
            k -= 1;
        }
        let (before, after) = (line(k), line(k + 1));
        let early = if self.next {
            t - before <= self.pass
        } else {
            t - before <= after - t
        };
        if early {
            before
        } else {
            after
        }
    }
    /// When something that comes at `t` goes out.
    fn moved(&self, t: Time, now: &Now) -> Time {
        let far = self.aim(t + now.grid) - (t + now.grid);
        // A note that is let pass is not pulled back in time.
        let far = if self.next { far.max(0) } else { far };
        t + self.wait + far * self.strength / 100
    }
}
impl Extra for Quantize {
    fn take(&mut self, e: Event, now: &Now, out: &mut Vec<Event>) {
        match e.act {
            // Notes still wait here, and the end waits with them.
            Act::Close if self.wait > 0 => self.later.pass(Event {
                at: e.at + self.wait,
                ..e
            }),
            Act::Close => out.push(e),
            Act::On => {
                if self.held.len() == HELD || !self.later.room() {
                    return;
                }
                let at = self.moved(e.at, now).max(e.at);
                self.held.push(Shift {
                    id: e.id,
                    out: at,
                    by: at - e.at,
                });
                self.later.on(Event { at, ..e });
            }
            Act::Off => {
                let Some(i) = self.held.iter().position(|h| h.id == e.id) else {
                    return;
                };
                let h = self.held.swap_remove(i);
                let at = if self.ends {
                    // Never shorter than half a step.
                    self.moved(e.at, now).max(h.out + self.step / 2)
                } else {
                    e.at + h.by
                };
                self.later.off(at.max(e.at), e.id);
            }
            Act::Control | Act::Shape => {}
        }
    }
    fn aside(&mut self, e: Event, out: &mut Vec<Event>) {
        let by = match e.act {
            Act::Shape => self.held.iter().find(|h| h.id == e.id).map(|h| h.by),
            _ => Some(self.wait),
        };
        match by {
            Some(0) => out.push(e),
            Some(by) => self.later.pass(Event { at: e.at + by, ..e }),
            None => {}
        }
    }
    fn due(&self) -> Option<Time> {
        self.later.due()
    }
    fn play(&mut self, t: Time, _: &Now, out: &mut Vec<Event>) {
        self.later.play(t, out);
    }
    fn idle(&self) -> bool {
        self.held.is_empty() && self.later.empty()
    }
    fn reset(&mut self) {
        self.held.clear();
        self.later.clear();
    }
    fn turn(&mut self, m: &Make) {
        let step = step(m.d);
        self.step = step;
        self.strength = m.d.get(1) as Time;
        self.swing = step * m.d.get(2) as Time / 100;
        self.next = m.on(3);
        self.pass = step * m.d.get(4) as Time / 100;
        self.ends = m.on(5);
    }
}

pub mod steps {
    pub const RATE: usize = 0;
    pub const LENGTH: usize = 1;
    pub const WAY: usize = 2;
    pub const GATE: usize = 3;
    pub const START: usize = 4;
    pub const PLAY: usize = 5;
    pub const SEED: usize = 6;
    pub const KEY: usize = 7;
}
pub(super) const STEPS: &[Spec] = &[
    rate("Rate", SLOWEST, SIXTEENTH),
    spec("Steps", (1, LONG as i16), 16, 1, Show::Number),
    choice(
        "Direction",
        &["Forward", "Backward", "Up and down", "Random", "Wander"],
    ),
    percent("Gate", (5, 200), 80),
    choice("Start", &["On key", "On grid"]),
    choice("Play", &["All notes", "Lowest", "Highest", "One by one"]),
    spec("Seed", (0, 999), 0, 1, Show::Number),
    choice("Pitch counts", &["Semitones", "Key notes"]),
];
/// Plays the notes that are held through a pattern of steps.
pub(super) struct Steps {
    rate: Time,
    count: u64,
    way: i16,
    gate: Time,
    grid: bool,
    /// Its settings move, so that steps have to find back to the grid.
    moves: bool,
    /// Pitches of the steps count notes of the project's key.
    keyed: bool,
    play: i16,
    seed: u64,
    place: u64,
    steps: Vec<Step>,
    held: Vec<Event>,
    /// The next step, how many there were, and where the wanderer is.
    next: Option<Time>,
    at: u64,
    walk: u64,
    serial: u64,
    sounding: Vec<(Time, u64)>,
    later: Later,
}
impl Steps {
    pub fn new(m: &Make) -> Self {
        Self {
            rate: RATES[m.d.get(steps::RATE) as usize].0 as Time * SUB,
            count: m.d.get(steps::LENGTH) as u64,
            way: m.d.get(steps::WAY),
            gate: m.d.get(steps::GATE) as Time,
            grid: m.on(steps::START),
            moves: m.moves,
            keyed: m.on(steps::KEY),
            play: m.d.get(steps::PLAY),
            seed: hash(m.seed, m.d.get(steps::SEED) as u64),
            place: m.place,
            steps: (0..LONG).map(|i| m.d.step(i)).collect(),
            held: Vec::with_capacity(HELD),
            next: None,
            at: 0,
            walk: 0,
            serial: 0,
            sounding: Vec::with_capacity(HELD),
            later: Later::new(),
        }
    }
    /// The step of the pattern for turn `at`.
    fn step(&mut self) -> usize {
        let (n, k) = (self.count, self.at);
        let dice = hash(self.seed, hash(self.serial, 0x57E9));
        (match self.way {
            1 => n - 1 - k % n,
            2 => {
                let lap = (2 * n - 2).max(1);
                let i = k % lap;
                if i < n {
                    i
                } else {
                    lap - i
                }
            }
            3 => below(dice, n),
            4 => {
                // One step on, back, or the same again.
                if k > 0 {
                    self.walk = (self.walk + n + [1, 1, n - 1, 0][below(dice, 4) as usize]) % n;
                }
                self.walk
            }
            _ => k % n,
        }) as usize
    }
    fn hush(&mut self, at: Time, out: &mut Vec<Event>) {
        self.next = None;
        for (end, id) in self.sounding.drain(..) {
            if end > at {
                out.push(Event::off(at, id));
            }
        }
    }
    fn strike(&mut self, t: Time, now: &Now, out: &mut Vec<Event>) {
        let index = self.step();
        let turn = self.at;
        (self.next, self.at) = (Some(t + self.rate), turn + 1);
        if self.moves && self.grid {
            let k = (t + now.grid).div_euclid(self.rate) + 1;
            self.next = Some(k * self.rate - now.grid);
            self.at = k.max(0) as u64;
        }
        self.serial += 1;
        self.sounding.retain(|s| s.0 > t);
        let step = self.steps[index];
        let luck = below(hash(self.seed, hash(self.serial, 0xC4A2)), 100);
        if step.velocity == 0 || luck >= step.chance as u64 || self.held.is_empty() {
            return;
        }
        let of = now.key(t).filter(|_| self.keyed);
        let gate = (self.rate * self.gate * step.gate as Time / 10_000).max(1);
        // Keys in order, the ones struck first ahead of others alike.
        let mut one = |i: usize| {
            let source = self.held[i];
            let (key, by) = (source.key as i32, step.pitch as i32);
            let key = of.map_or(key + by, |of| of.step(key, by));
            let Ok(key @ 0..=127) = u8::try_from(key) else {
                return;
            };
            if !self.later.room() || self.sounding.len() == HELD {
                return;
            }
            let id = child(self.place, hash(source.id, self.serial), 0);
            let velocity = loud(source.velocity as f32 * step.velocity as f32 / 100.);
            let note = Event {
                at: t,
                id,
                key,
                velocity,
                ..source
            };
            self.later.whole(note, gate, out);
            self.sounding.push((t + gate, id));
        };
        let count = self.held.len();
        match self.play {
            1 => one(0),
            2 => one(count - 1),
            3 => one((turn % count as u64) as usize),
            _ => (0..count).for_each(one),
        }
    }
}
impl Extra for Steps {
    fn take(&mut self, e: Event, now: &Now, out: &mut Vec<Event>) {
        match e.act {
            Act::Close => out.push(e),
            Act::On => {
                if self.held.len() == HELD {
                    return;
                }
                if self.held.is_empty() {
                    if self.grid {
                        let place = e.at + now.grid;
                        let k = (place + self.rate - 1).div_euclid(self.rate);
                        self.at = k.max(0) as u64;
                        self.next = Some(k * self.rate - now.grid);
                    } else {
                        (self.at, self.next) = (0, Some(e.at));
                    }
                }
                let at = self
                    .held
                    .partition_point(|h| (h.key, h.at) <= (e.key, e.at));
                self.held.insert(at, e);
            }
            Act::Off => {
                if let Some(i) = self.held.iter().position(|h| h.id == e.id) {
                    self.held.remove(i);
                    if self.held.is_empty() {
                        self.hush(e.at, out);
                    }
                }
            }
            Act::Control | Act::Shape => {}
        }
    }
    fn due(&self) -> Option<Time> {
        [self.next, self.later.due()].into_iter().flatten().min()
    }
    fn play(&mut self, t: Time, now: &Now, out: &mut Vec<Event>) {
        self.later.play(t, out);
        if self.next.is_some_and(|n| n <= t) {
            self.strike(t, now, out);
        }
    }
    fn idle(&self) -> bool {
        self.held.is_empty() && self.later.empty()
    }
    fn reset(&mut self) {
        self.held.clear();
        self.sounding.clear();
        self.later.clear();
        self.next = None;
        (self.at, self.walk, self.serial) = (0, 0, 0);
    }
    fn turn(&mut self, m: &Make) {
        self.rate = RATES[m.d.get(steps::RATE) as usize].0 as Time * SUB;
        self.count = m.d.get(steps::LENGTH) as u64;
        self.way = m.d.get(steps::WAY);
        self.gate = m.d.get(steps::GATE) as Time;
        self.grid = m.on(steps::START);
        self.keyed = m.on(steps::KEY);
        self.play = m.d.get(steps::PLAY);
        self.seed = hash(m.seed, m.d.get(steps::SEED) as u64);
        for (i, s) in self.steps.iter_mut().enumerate() {
            *s = m.d.step(i);
        }
    }
}
