// SPDX-License-Identifier: GPL-3.0-or-later
//! An instrument outside that is played with voltages: one voice with a pitch,
//! a gate, the velocity and one more expression, and what it plays back in.
//!
//! The device works a little behind the notes, by the shortest pause between two
//! of them. So it knows of a note before that is due, and lets the gate fall
//! ahead of it: the note begins in time, and the one before it gives way.
use super::{
    super::outboard::Outboard,
    score::Say,
    tuning::{Scale, Tuning},
    *,
};
use crate::{audio::io::bay, session::expression::Lane};
use std::collections::VecDeque;

const SCALES: &[&str] = &["V per octave", "Hz per volt"];
const EXTRAS: &[&str] = &["Pressure", "Timbre", "Pan"];
const PRIORITIES: &[&str] = &["Last", "Lowest", "Highest"];
static VOLTS: Grid = Grid {
    coarse: 0.5,
    fine: 0.05,
    digits: 2,
    suffix: "V",
};
static CENTS: Grid = Grid {
    coarse: 10.,
    fine: 0.1,
    digits: 1,
    suffix: "ct",
};
static GAPS: Grid = Grid {
    coarse: 0.5,
    fine: 0.1,
    digits: 1,
    suffix: "ms",
};
const fn volts(name: &'static str, min: f32, default: f32) -> Spec {
    lin(name, min, 12., default, Unit::Steps(&VOLTS))
}
pub(in crate::audio::sound) const SPECS: &[Spec] = &[
    lin("Level", -60., 24., 0., Db),
    lin("Layer", 0., 1., 0., Percent),
    lin("Return", 0., Jack::CODES, 0., Unit::Jack).fixed(),
    outlet("Pitch to"),
    outlet("Gate to"),
    outlet("Velocity to"),
    outlet("Extra to"),
    pick("Extra is", EXTRAS, 0),
    pick("Scale", SCALES, 0),
    volts("Full scale", 1., 10.),
    lin("Base key", 0., 127., 36., Unit::Key),
    lin("Tune", -1200., 1200., 0., Unit::Steps(&CENTS)),
    lin("Stretch", 0.9, 1.1, 1., Percent),
    volts("Gate volts", -12., 5.),
    volts("Velo volts", -12., 5.),
    volts("Extra volts", -12., 5.),
    lin("Retrigger", 0., 20., 2., Unit::Steps(&GAPS)).fixed(),
    log("Glide", 1., 5000., 1., Ms),
    pick("Priority", PRIORITIES, 0),
    outboard::DELAY,
];
const RETURN: usize = 2;
const EXTRA: usize = 7;
const SCALE: usize = 8;
const FULL: usize = 9;
const BASE: usize = 10;
const TUNE: usize = 11;
const STRETCH: usize = 12;
const LEVELS: [usize; 3] = [13, 14, 15];
const RETRIGGER: usize = 16;
const GLIDE: usize = 17;
const PRIORITY: usize = 18;
const DELAY: usize = 19;

/// Whether a device hears its instrument.
pub fn hears(p: &[f32]) -> bool {
    Jack::of_code(p[RETURN]).is_some()
}
/// Frames between two notes, which it is behind by.
pub fn gap(p: &[f32], rate: Rate) -> usize {
    kit::whole((p[RETRIGGER] * rate.f32() / 1000.).round().max(0.) as usize)
}
pub(in crate::audio::sound) fn latency(p: &[f32], rate: Rate) -> usize {
    let back = match hears(p) {
        true => bay::latency(p[DELAY].round().max(0.) as usize, rate),
        false => 0,
    };
    gap(p, rate) + back
}
/// Settings that make no difference as the others stand.
pub(in crate::audio::sound) fn idle(p: &[f32], n: usize) -> bool {
    match n {
        0 | DELAY => !hears(p),
        13 => p[4] == 0.,
        14 => p[5] == 0.,
        EXTRA | 15 => p[6] == 0.,
        SCALE | BASE | TUNE | STRETCH | GLIDE => p[3] == 0.,
        _ => false,
    }
}
/// The voltage of every key, as a share of the full range.
pub(in crate::audio::sound) fn drawn(m: &Module, points: usize) -> Vec<f32> {
    let (scale, tuning) = (scale(&m.params), m.tuning.clone().unwrap_or_default());
    let one = |i: usize| {
        let key = 127. * i as f32 / (points - 1) as f32;
        (tuning.correct(scale.volts(key)) / full(&m.params)).clamp(-1., 1.)
    };
    (0..points).map(one).collect()
}
/// How a key becomes a voltage, as these settings have it.
pub fn scale(p: &[f32]) -> Scale {
    Scale {
        hertz: kit::choice(p[SCALE]) == 1,
        base: p[BASE],
        cents: p[TUNE],
        stretch: p[STRETCH],
    }
}
pub fn full(p: &[f32]) -> f32 {
    p[FULL]
}
/// Volts of the gate, for a measurement.
pub fn gate(p: &[f32]) -> f32 {
    p[LEVELS[0]]
}

/// A key that is down.
#[derive(Clone, Copy, Debug)]
struct Held {
    key: u8,
    velocity: u8,
    bend: f32,
    extra: f32,
    /// It was struck on the frame that is looked at.
    fresh: bool,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Act {
    Fall,
    /// Semitones, bend, velocity and the other expression of a note.
    Strike(f32, f32, f32, f32),
    /// To another key that is still held, without a new attack.
    Move(f32, f32, f32),
    Bend(f32),
    Extra(f32),
}
/// Most keys that are kept in mind, and most changes on their way.
const HELD: usize = 32;
const PLANNED: usize = 512;

/// Which note sounds, and what the gear is told about it. Frames are those of
/// the notes, which this is ahead of its outputs by the gap.
struct Player {
    gap: i64,
    held: Vec<Held>,
    /// The frame whose notes are still coming in.
    group: Option<i64>,
    /// The key that sounds at the end of what is planned, with its gate.
    key: Option<u8>,
    high: bool,
    rose: i64,
    fell: i64,
    /// It goes on from another one, whose note may still be held.
    soft: bool,
    plan: VecDeque<(i64, Act)>,
    now: Now,
}
/// The outputs on some frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Now {
    gate: bool,
    /// None before the first note.
    pitch: Option<f32>,
    target: f32,
    left: u32,
    bend: f32,
    velocity: f32,
    extra: f32,
}
impl Player {
    fn new(gap: usize) -> Self {
        Self {
            gap: gap as i64,
            held: Vec::with_capacity(HELD),
            group: None,
            key: None,
            high: false,
            rose: i64::MIN / 4,
            fell: i64::MIN / 4,
            soft: false,
            plan: VecDeque::with_capacity(PLANNED),
            now: Now::default(),
        }
    }
    fn plan(&mut self, at: i64, act: Act) {
        if self.plan.len() < PLANNED {
            let i = self.plan.partition_point(|x| x.0 <= at);
            self.plan.insert(i, (at, act));
        }
    }
    fn hear(&mut self, at: i64, say: Say, lane: Lane, priority: usize) {
        if self.group.is_some_and(|g| g != at) {
            self.settle(priority);
        }
        self.group = Some(at);
        match say {
            Say::Clear => self.held.clear(),
            Say::Again => {
                self.held.clear();
                self.soft = self.high;
            }
            Say::On { key, velocity } => {
                self.held.retain(|h| h.key != key);
                if self.held.len() == HELD {
                    self.held.remove(0);
                }
                self.held.push(Held {
                    key,
                    velocity,
                    bend: 0.,
                    extra: 0.,
                    fresh: true,
                });
            }
            Say::Off { key } => self.held.retain(|h| h.key != key),
            Say::Feel {
                key,
                lane: l,
                value,
            } => {
                let Some(h) = self.held.iter_mut().find(|h| h.key == key) else {
                    return;
                };
                let act = if l == Lane::Pitch {
                    h.bend = value;
                    Act::Bend(value)
                } else if l == lane {
                    h.extra = value;
                    Act::Extra(value)
                } else {
                    return;
                };
                if !h.fresh && self.key == Some(key) {
                    self.plan(at, act);
                }
            }
        }
    }
    /// All notes of a frame are there, and one of them has the voice.
    fn settle(&mut self, priority: usize) {
        let Some(at) = self.group.take() else { return };
        let soft = std::mem::take(&mut self.soft);
        let best = match priority {
            1 => self.held.iter().min_by_key(|h| h.key),
            2 => self.held.iter().max_by_key(|h| h.key),
            _ => self.held.last(),
        };
        let best = best.copied();
        self.held.iter_mut().for_each(|h| h.fresh = false);
        let Some(h) = best else {
            self.key = None;
            if std::mem::take(&mut self.high) {
                self.fell = at;
                self.plan(at, Act::Fall);
            }
            return;
        };
        let same = self.key.replace(h.key) == Some(h.key);
        let on = soft && same && self.high;
        let pitch = h.key as f32;
        if on {
            self.plan(at, Act::Bend(h.bend));
            self.plan(at, Act::Extra(h.extra));
        } else if h.fresh || !self.high {
            // A pause that the gear can see, but never more than half of the
            // note before.
            let end = if self.high { at } else { self.fell };
            if self.gap > 0 && end > at - self.gap {
                let middle = self.rose + (end - self.rose) / 2;
                self.plan((at - self.gap).max(middle), Act::Fall);
            }
            (self.high, self.rose) = (true, at);
            let velocity = h.velocity as f32 / 127.;
            self.plan(at, Act::Strike(pitch, h.bend, velocity, h.extra));
        } else if !same {
            self.plan(at, Act::Move(pitch, h.bend, h.extra));
        }
    }
    /// The outputs `gap` frames before frame `at` of the notes.
    fn next(&mut self, at: i64, glide: u32) -> Now {
        let n = &mut self.now;
        while let Some((_, act)) = self.plan.pop_front_if(|x| x.0 <= at - self.gap) {
            let mut go = |key: f32| {
                n.target = key;
                n.left = if n.pitch.is_some() { glide } else { 0 };
            };
            match act {
                Act::Fall => n.gate = false,
                Act::Strike(key, bend, velocity, extra) => {
                    go(key);
                    (n.gate, n.bend, n.velocity, n.extra) = (true, bend, velocity, extra);
                }
                Act::Move(key, bend, extra) => {
                    go(key);
                    (n.bend, n.extra) = (bend, extra);
                }
                Act::Bend(x) => n.bend = x,
                Act::Extra(x) => n.extra = x,
            }
        }
        let from = n.pitch.unwrap_or(n.target);
        n.pitch = Some(match n.left {
            0 => n.target,
            left => from + (n.target - from) / left as f32,
        })
        .filter(|_| n.gate || n.pitch.is_some());
        n.left = n.left.saturating_sub(1);
        *n
    }
}

pub(in crate::audio::sound) struct Synth {
    line: Line,
    back: Outboard,
    tuning: Tuning,
    player: Player,
    /// Entries of the notes that were read.
    seen: u64,
}
impl Synth {
    pub fn new(m: &Module, rate: Rate) -> Self {
        Self {
            line: Line::default(),
            back: Outboard::laid(latency(&m.params, rate)),
            tuning: m.tuning.clone().unwrap_or_default(),
            player: Player::new(gap(&m.params, rate)),
            seen: 0,
        }
    }
}
fn both(a: f32, b: f32) -> u64 {
    (a.to_bits() as u64) << 32 | b.to_bits() as u64
}
fn apart(x: u64) -> (f32, f32) {
    (f32::from_bits((x >> 32) as u32), f32::from_bits(x as u32))
}
impl Device for Synth {
    fn tick(&mut self, _: &[f32], _: &Tick) {}
    fn run(&mut self, p: &Ramp, buf: &mut [f32], cue: &Cue) {
        self.back.run(p, buf, cue);
        let frames = buf.len() / 2;
        let lane = [Lane::Pressure, Lane::Timbre, Lane::Pan][kit::choice(p.to[EXTRA]).min(2)];
        let priority = kit::choice(p.to[PRIORITY]);
        let hub = self.line.open(frames);
        if let Some((hub, ..)) = hub.as_ref().filter(|h| h.2 && self.line.takes_over) {
            // Another version of the project goes on with the note it finds.
            let n = &mut self.player.now;
            let (pitch, bend) = apart(hub.left(0));
            let (velocity, extra) = apart(hub.left(1));
            let state = hub.left(2);
            if state & 1 != 0 {
                (n.pitch, n.target) = (Some(pitch), pitch);
                (n.bend, n.velocity, n.extra) = (bend, velocity, extra);
            }
            n.gate = state & 2 != 0;
            self.player.high = n.gate;
            self.player.key = n.gate.then_some((state >> 8) as u8);
            self.player.soft = n.gate;
        }
        let first = cue.moment();
        while let Some((at, say)) = cue.heard(&mut self.seen, first + frames as i64) {
            self.player.hear(at, say, lane, priority);
        }
        if self.player.soft && self.player.group.is_none() && first >= 0 {
            // Nothing is held any more.
            self.player.group = Some(first);
        }
        self.player.settle(priority);
        let Some((hub, at, _)) = hub else { return };
        // The shortest glide is none.
        let ms = if p.to[GLIDE] < 1.01 { 0. } else { p.to[GLIDE] };
        let glide = (ms * p.rate.f32() / 1000.) as u32;
        for i in 0..frames {
            let n = self.player.next(first + i as i64, glide);
            let full = p.get(FULL, i).max(1.);
            let scale = Scale {
                cents: p.get(TUNE, i),
                stretch: p.get(STRETCH, i),
                ..scale(p.to)
            };
            let pitch = n.pitch.map_or(0., |key| {
                self.tuning.correct(scale.volts(key + n.bend)) / full
            });
            let [gate, velocity, extra] = LEVELS.map(|l| p.get(l, i) / full);
            let gate = if n.gate { gate } else { 0. };
            let all = [pitch, gate, velocity * n.velocity, extra * n.extra];
            for (slot, x) in all.into_iter().enumerate() {
                hub.send(slot, at + i as u64, x);
            }
        }
        let n = &self.player.now;
        let key = self.player.key.unwrap_or(0) as u64;
        hub.leave(0, both(n.target, n.bend));
        hub.leave(1, both(n.velocity, n.extra));
        hub.leave(
            2,
            u64::from(n.pitch.is_some()) | u64::from(self.player.high) << 1 | key << 8,
        );
        self.line.close(&hub, frames);
    }
    fn plug(&mut self, way: &Arc<bay::Loop>) {
        self.back.plug(way);
    }
    fn wire(&mut self, hub: &Arc<Hub>) {
        self.line.plug(hub);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: Lane = Lane::Pressure;
    fn on(key: u8) -> Say {
        Say::On { key, velocity: 127 }
    }
    /// The frames at which the gate rises and falls, and the pitch then.
    fn played(gap: usize, priority: usize, notes: &[(i64, Say)]) -> Vec<(i64, bool, f32)> {
        let mut p = Player::new(gap);
        for &(at, say) in notes {
            p.hear(at, say, P, priority);
        }
        p.settle(priority);
        let (mut all, mut was) = (vec![], Now::default());
        for at in 0..2000 {
            let n = p.next(at, 0);
            if (n.gate, n.pitch) != (was.gate, was.pitch) {
                all.push((at - gap as i64, n.gate, n.pitch.unwrap_or(-1.)));
            }
            was = n;
        }
        all
    }

    #[test]
    fn a_note_begins_in_time_and_the_one_before_gives_way() {
        let notes = [
            (100, on(60)),
            (500, Say::Off { key: 60 }),
            (500, on(62)),
            (520, on(64)),
            (900, Say::Off { key: 64 }),
            (1000, Say::Off { key: 62 }),
        ];
        let want = [
            (100, true, 60.),
            // Ninety-six frames of pause, but only half of a short note.
            (404, false, 60.),
            (500, true, 62.),
            (510, false, 62.),
            (520, true, 64.),
            // A key that is still held comes back without an attack.
            (900, true, 62.),
            (1000, false, 62.),
        ];
        assert_eq!(played(96, 0, &notes), want);
        // Without a gap the gate stays up from note to note.
        let gates: Vec<_> = played(0, 0, &notes).iter().map(|x| (x.0, x.1)).collect();
        assert_eq!(
            gates,
            [
                (100, true),
                (500, true),
                (520, true),
                (900, true),
                (1000, false)
            ]
        );
    }
    #[test]
    fn one_of_several_keys_has_the_voice() {
        let notes = [
            (100, on(60)),
            (300, on(55)),
            (500, on(70)),
            (700, Say::Off { key: 70 }),
            (800, Say::Off { key: 55 }),
            (900, Say::Clear),
        ];
        let keys = |priority| -> Vec<(i64, f32)> {
            let all = played(0, priority, &notes);
            all.iter().filter(|x| x.1).map(|x| (x.0, x.2)).collect()
        };
        assert_eq!(
            keys(0),
            [(100, 60.), (300, 55.), (500, 70.), (700, 55.), (800, 60.)]
        );
        assert_eq!(keys(1), [(100, 60.), (300, 55.), (800, 60.)]);
        assert_eq!(keys(2), [(100, 60.), (500, 70.), (700, 60.)]);
        // A jump lets go of everything.
        assert_eq!(played(0, 0, &notes).last(), Some(&(900, false, 60.)));
    }
}
