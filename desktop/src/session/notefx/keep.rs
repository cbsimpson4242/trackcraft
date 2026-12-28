// SPDX-License-Identifier: GPL-3.0-or-later
//! How long notes sound: for a set time, or after their keys are up.
use super::{more::*, *};

pub mod length {
    pub const MODE: usize = 0;
    pub const RATE: usize = 1;
    pub const SCALE: usize = 2;
    pub const START: usize = 3;
    pub const FIXED: usize = 4;
}
pub(super) const LENGTH: &[Spec] = &[
    choice("Mode", &["Fixed", "Scaled", "Legato"]),
    rate("Length", RATES.len() as i16 - 1, SIXTEENTH),
    percent("Scale", (5, 400), 50),
    choice("Start", &["Key down", "Key up"]),
    spec("Fixed velocity", (0, 127), 0, 4, Show::Named("Off")),
];
/// How long a note can go on for after it was let go.
pub(super) fn tail(d: &Device, longest: Time) -> Time {
    let share = d.get(length::SCALE) as Time;
    let late = d.get(length::START) != 0;
    match d.get(length::MODE) {
        0 => RATES[d.get(length::RATE) as usize].0 as Time * SUB,
        1 if late => longest * share / 100 + 1,
        1 => longest * (share - 100).max(0) / 100,
        _ => Time::from(late),
    }
}
struct Sounding {
    note: Event,
    /// Its key is still down.
    down: bool,
}
pub(super) struct Length {
    v: [i16; LENGTH.len()],
    held: Vec<Sounding>,
    /// Notes that begin when their keys come up.
    waits: Vec<Event>,
    closed: bool,
    later: Later,
}
impl Length {
    pub fn new(m: &Make) -> Self {
        Self {
            v: std::array::from_fn(|i| m.d.get(i)),
            held: Vec::with_capacity(HELD),
            waits: Vec::with_capacity(HELD),
            closed: false,
            later: Later::new(),
        }
    }
    fn legato(&self) -> bool {
        self.v[length::MODE] == 2
    }
    fn scaled(&self, len: Time) -> Time {
        (len * self.v[length::SCALE] as Time / 100).max(1)
    }
    /// A note ends all that began before its chord.
    fn join(&mut self, e: Event, down: bool, out: &mut Vec<Event>) {
        self.held.retain(|h| {
            let chord = h.note.at + CHORD >= e.at;
            if !chord {
                out.push(Event::off(e.at, h.note.id));
            }
            chord
        });
        if self.held.len() == HELD {
            return;
        }
        self.held.push(Sounding { note: e, down });
        out.push(Event { len: 0, ..e });
    }
    fn on(&mut self, e: Event, out: &mut Vec<Event>) {
        if self.v[length::START] != 0 && !self.closed {
            if self.waits.len() < HELD {
                self.waits.push(e);
            }
            return;
        }
        if self.legato() {
            if self.closed {
                self.held.retain(|h| h.note.id != e.id);
                return out.push(e);
            }
            return self.join(e, true, out);
        }
        let len = match self.v[length::MODE] {
            0 => RATES[self.v[length::RATE] as usize].0 as Time * SUB,
            _ if e.len > 0 => self.scaled(e.len as Time),
            // A live key decides the length when it comes up.
            _ => {
                if self.held.len() < HELD && self.later.room() {
                    self.later.owe(1);
                    self.held.push(Sounding {
                        note: e,
                        down: true,
                    });
                    out.push(e);
                }
                return;
            }
        };
        if self.later.room() {
            self.later.whole(e, len, out);
        }
    }
    fn off(&mut self, e: Event, out: &mut Vec<Event>) {
        if let Some(i) = self.waits.iter().position(|w| w.id == e.id) {
            let key = self.waits.remove(i);
            let note = Event { at: e.at, ..key };
            let len = match self.v[length::MODE] {
                0 => RATES[self.v[length::RATE] as usize].0 as Time * SUB,
                1 => self.scaled(e.at - key.at),
                // Nothing comes any more that could end it.
                _ if self.closed => return,
                _ => return self.join(note, false, out),
            };
            if self.later.room() {
                self.later.whole(note, len, out);
            }
            return;
        }
        let known = self.held.iter().position(|h| h.note.id == e.id);
        if self.legato() && !self.closed {
            match known {
                Some(i) => self.held[i].down = false,
                None => out.push(e),
            }
            return;
        }
        let gone = known.map(|i| self.held.remove(i));
        if self.legato() {
            return out.push(e);
        }
        if let Some(h) = gone {
            let end = h.note.at + self.scaled(e.at - h.note.at);
            self.later.off(end.max(e.at), e.id);
        }
    }
}
impl Extra for Length {
    fn take(&mut self, mut e: Event, _: &Now, out: &mut Vec<Event>) {
        match e.act {
            Act::Close => {
                self.closed = true;
                if self.legato() {
                    for h in self.held.drain(..) {
                        // One that began just now has to sound first.
                        if h.note.at >= e.at {
                            self.later.pass(Event::off(e.at + 1, h.note.id));
                        } else {
                            out.push(Event::off(e.at, h.note.id));
                        }
                    }
                }
                out.push(e);
            }
            Act::On => {
                if self.v[length::FIXED] > 0 {
                    e.velocity = self.v[length::FIXED] as u8;
                }
                self.on(e, out);
            }
            Act::Off => self.off(e, out),
            Act::Control | Act::Shape => {}
        }
    }
    fn due(&self) -> Option<Time> {
        self.later.due()
    }
    fn play(&mut self, t: Time, _: &Now, out: &mut Vec<Event>) {
        self.later.play(t, out);
    }
    fn idle(&self) -> bool {
        self.held.is_empty() && self.waits.is_empty() && self.later.empty()
    }
    fn reset(&mut self) {
        self.held.clear();
        self.waits.clear();
        self.closed = false;
        self.later.clear();
    }
    fn turn(&mut self, m: &Make) {
        let legato = self.legato();
        let mode = self.v[length::MODE];
        self.v = std::array::from_fn(|i| m.d.get(i));
        if self.v[length::MODE] == mode {
            return;
        }
        if legato {
            // The next chord ends nothing any more, so keys that are up let go
            // now.
            for h in self.held.iter().filter(|h| !h.down) {
                self.later.pass(Event::off(m.at, h.note.id));
            }
            self.held.retain(|h| h.down);
        }
        self.later.owes(self.held.len());
    }
}

pub(super) const LATCH: &[Spec] = &[
    choice("Mode", &["Simple", "Toggle"]),
    spec("Hold from vel", (1, 127), 1, 4, Show::Number),
    choice("One at a time", OFF_ON),
];
pub(super) struct Latch {
    toggle: bool,
    /// Softer notes are not held.
    least: u8,
    single: bool,
    held: Vec<Sounding>,
    closed: bool,
}
impl Latch {
    pub fn new(m: &Make) -> Self {
        Self {
            toggle: m.d.get(0) == 1,
            least: m.d.get(1) as u8,
            single: m.on(2),
            held: Vec::with_capacity(HELD),
            closed: false,
        }
    }
    fn release(&mut self, at: Time, out: &mut Vec<Event>) {
        for h in self.held.drain(..) {
            out.push(Event::off(at, h.note.id));
        }
    }
}
impl Extra for Latch {
    fn take(&mut self, e: Event, _: &Now, out: &mut Vec<Event>) {
        match e.act {
            Act::Off => match self.held.iter_mut().find(|h| h.note.id == e.id) {
                Some(h) => h.down = false,
                None => out.push(e),
            },
            Act::Close => {
                self.closed = true;
                self.release(e.at, out);
                out.push(e);
            }
            Act::On if self.closed || e.velocity < self.least => out.push(e),
            Act::On => {
                let same = self.held.iter().position(|h| h.note.key == e.key);
                if !self.toggle && !self.held.iter().any(|h| h.down) {
                    self.release(e.at, out);
                } else if let Some(i) = same {
                    out.push(Event::off(e.at, self.held.remove(i).note.id));
                    if self.toggle {
                        return;
                    }
                }
                if self.single {
                    self.release(e.at, out);
                }
                if self.held.len() < HELD {
                    self.held.push(Sounding {
                        note: e,
                        down: true,
                    });
                    out.push(Event { len: 0, ..e });
                }
            }
            Act::Control | Act::Shape => {}
        }
    }
    fn due(&self) -> Option<Time> {
        None
    }
    fn play(&mut self, _: Time, _: &Now, _: &mut Vec<Event>) {}
    fn idle(&self) -> bool {
        self.held.is_empty()
    }
    fn reset(&mut self) {
        self.held.clear();
        self.closed = false;
    }
    fn turn(&mut self, m: &Make) {
        self.toggle = m.d.get(0) == 1;
        self.least = m.d.get(1) as u8;
        self.single = m.on(2);
    }
}
