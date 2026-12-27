// SPDX-License-Identifier: GPL-3.0-or-later
//! Notes that slide in, come later, or go by their MIDI channel.
use super::{more::*, *};

pub(super) const BEND: &[Spec] = &[
    pitch("From", 48, -12),
    spec("Cents", (-100, 100), 0, 5, Show::Signed),
    choice("Timing", &["Time", "Beats"]),
    spec("Time", (0, 5000), 80, 10, Show::Milliseconds),
    rate("Length", SLOWEST, SIXTEENTH),
    spec("Curve", (-100, 100), 0, 10, Show::Signed),
    spec("Wait", (0, 2000), 0, 10, Show::Milliseconds),
];
/// How far from the note it begins, in cents.
fn start(d: &Device) -> i16 {
    d.get(0) * 100 + d.get(1)
}
/// The bend a device gives to every note.
pub fn bend_of(d: &Device, bpm: u32) -> Shade {
    bend(d, unit(bpm))
}
fn bend(d: &Device, unit: f64) -> Shade {
    let time = if d.get(2) == 0 {
        (d.get(3) as f64 * unit) as Time
    } else {
        RATES[d.get(4) as usize].0 as Time * SUB
    };
    Shade {
        from: start(d),
        wait: (d.get(6) as f64 * unit) as u32,
        time: time.max(1) as u32,
        curve: d.get(5) as i8,
        ..Shade::default()
    }
}
pub(super) struct Bend(Shade);
impl Bend {
    pub fn new(m: &Make) -> Self {
        Self(bend(m.d, m.unit))
    }
}
impl Extra for Bend {
    fn take(&mut self, mut e: Event, _: &Now, out: &mut Vec<Event>) {
        if e.act == Act::On && self.0.from != 0 {
            let s = &mut e.shade;
            (s.from, s.wait) = (self.0.from, self.0.wait);
            (s.time, s.curve) = (self.0.time, self.0.curve);
        }
        out.push(e);
    }
    fn due(&self) -> Option<Time> {
        None
    }
    fn play(&mut self, _: Time, _: &Now, _: &mut Vec<Event>) {}
    fn idle(&self) -> bool {
        true
    }
    fn reset(&mut self) {}
    fn turn(&mut self, m: &Make) {
        *self = Self::new(m);
    }
}

pub(super) const DELAY: &[Spec] = &[
    choice("Timing", TIMING),
    rate("Length", SLOWEST, EIGHTH),
    spec("Time", (0, 5000), 100, 5, Show::Milliseconds),
    spec("Repeats", (0, 16), 0, 1, Show::Named("None")),
    percent("Velocity", (5, 100), 70),
    choice("Note ends", &["Delayed", "At once"]),
    choice("Original", OFF_ON),
];
/// One note on its way: how many copies it has, and whether each began.
struct Late {
    id: u64,
    at: Time,
    copies: u64,
    /// The time between two of them.
    by: Time,
    /// The note as it came went on, too.
    dry: bool,
}
/// Plays notes later, and then again if it should. The note as it came is left
/// out unless it is asked for, which sets this apart from the echo.
pub(super) struct Delay {
    by: Time,
    copies: u64,
    fall: f32,
    /// Releases are not delayed.
    now: bool,
    dry: bool,
    place: u64,
    held: Vec<Late>,
    later: Later,
}
impl Delay {
    pub fn new(m: &Make) -> Self {
        Self {
            by: m.time(0, 1, 2),
            copies: 1 + m.d.get(3) as u64,
            fall: m.share(4) as f32,
            now: m.on(5),
            dry: m.on(6),
            place: m.place,
            held: Vec::with_capacity(HELD),
            later: Later::new(),
        }
    }
}
impl Extra for Delay {
    fn take(&mut self, e: Event, _: &Now, out: &mut Vec<Event>) {
        match e.act {
            Act::Close => out.push(e),
            Act::On => {
                if self.dry {
                    out.push(e);
                }
                if self.held.len() == HELD {
                    return;
                }
                let mut copies = 0;
                for k in 0..self.copies {
                    let velocity = e.velocity as f32 * self.fall.powi(k as i32);
                    if velocity < 1. || !self.later.room() {
                        break;
                    }
                    let note = Event {
                        at: e.at + self.by * (k as Time + 1),
                        id: child(self.place, e.id, k),
                        velocity: loud(velocity),
                        ..e
                    };
                    self.later.on(note);
                    copies += 1;
                }
                self.held.push(Late {
                    id: e.id,
                    at: e.at,
                    copies,
                    by: self.by,
                    dry: self.dry,
                });
            }
            Act::Off => {
                let known = self.held.iter().position(|h| h.id == e.id);
                if known.map_or(self.dry, |i| self.held[i].dry) {
                    out.push(e);
                }
                let Some(i) = known else {
                    return;
                };
                let h = self.held.swap_remove(i);
                for k in 0..h.copies {
                    let by = h.by * (k as Time + 1);
                    // An early end comes one moment after the attack at least,
                    // so that the note is let go in any case.
                    let at = if self.now {
                        e.at.max(h.at + by + 1)
                    } else {
                        e.at + by
                    };
                    self.later.off(at, child(self.place, e.id, k));
                }
            }
            Act::Control | Act::Shape => {}
        }
    }
    fn aside(&mut self, e: Event, out: &mut Vec<Event>) {
        if self.dry || e.act == Act::Control {
            out.push(e);
        }
        if let Some(h) = self
            .held
            .iter()
            .find(|h| h.id == e.id && e.act == Act::Shape)
        {
            for k in 0..h.copies {
                self.later.pass(Event {
                    at: e.at + h.by * (k as Time + 1),
                    id: child(self.place, e.id, k),
                    ..e
                });
            }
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
        self.by = m.time(0, 1, 2);
        self.copies = 1 + m.d.get(3) as u64;
        self.fall = m.share(4) as f32;
        (self.now, self.dry) = (m.on(5), m.on(6));
    }
}

const fn open(name: &'static str) -> Spec {
    spec(name, (0, 1), 1, 1, Show::Choice(OFF_ON))
}
pub(super) const PASS: &[Spec] = &[
    open("Channel 1"),
    open("Channel 2"),
    open("Channel 3"),
    open("Channel 4"),
    open("Channel 5"),
    open("Channel 6"),
    open("Channel 7"),
    open("Channel 8"),
    open("Channel 9"),
    open("Channel 10"),
    open("Channel 11"),
    open("Channel 12"),
    open("Channel 13"),
    open("Channel 14"),
    open("Channel 15"),
    open("Channel 16"),
];
pub(super) const SEND: &[Spec] = &[
    spec("From channel", (0, 16), 0, 1, Show::Named("All")),
    spec("To channel", (1, 16), 1, 1, Show::Number),
];
/// Lets notes of some channels pass, or sends them to another one.
pub(super) enum Channels {
    Pass(u16),
    Send(i16, u8),
}
impl Channels {
    pub fn new(m: &Make) -> Self {
        match m.d.kind {
            Kind::ChannelMap => Self::Send(m.d.get(0) - 1, m.d.get(1) as u8 - 1),
            _ => Self::Pass((0..16).map(|i| (m.d.get(i) as u16) << i).sum()),
        }
    }
}
impl Extra for Channels {
    fn take(&mut self, mut e: Event, _: &Now, out: &mut Vec<Event>) {
        if e.act == Act::On {
            let channel = e.channel & 15;
            match *self {
                Self::Pass(open) if open >> channel & 1 == 0 => return,
                Self::Pass(_) => {}
                Self::Send(from, to) if from < 0 || from == channel as i16 => e.channel = to,
                Self::Send(..) => {}
            }
        }
        // A release of a note that was left out finds nothing to release.
        out.push(e);
    }
    fn due(&self) -> Option<Time> {
        None
    }
    fn play(&mut self, _: Time, _: &Now, _: &mut Vec<Event>) {}
    fn idle(&self) -> bool {
        true
    }
    fn reset(&mut self) {}
    fn turn(&mut self, m: &Make) {
        *self = Self::new(m);
    }
}
