// SPDX-License-Identifier: GPL-3.0-or-later
//! Movement of its own for every note of a hosted instrument.
//!
//! Some plug-ins let a host move a parameter for one note and leave its value
//! alone. What follows a note is then worked out here for each of them, as it
//! is for the voices of a built-in instrument, and sent as the distance from
//! the value that the plug-in has. The same is where a note becomes a stack:
//! it is struck several times, and each time has a number of its own.
use super::{Own, Seat};
use crate::{
    audio::{
        automation::{plugin_scale, Scale, TICK},
        instruments::{Lane, MAX_STACK, MAX_VOICES},
        modulation::{
            carried::Coming,
            kernel::Struck,
            run::{Plan, Voiced},
        },
        notes::Touch,
        plugins::{Midi, Nudge, Opened, Param, MAX_NOTES},
    },
    session::{carried::Carry, notefx::hash, rate::Rate},
};
use std::sync::Arc;

/// Notes that are moved, with those that ring on.
const POOL: usize = MAX_VOICES * 2;
/// Notes that are known by their number.
const KNOWN: usize = 1024;
/// Seconds that a note is taken to ring on, unless the plug-in says that it
/// ended.
const RINGS: i64 = 10;
/// Most movements in one block.
pub const MOST: usize = 1 << 15;
/// For notes that have no number.
const ANY: i32 = -1;

/// A parameter that is moved.
struct Seated {
    target: usize,
    id: u32,
    scale: Scale,
    /// The plug-in cannot tell two notes on one key apart.
    keyed: bool,
    /// Its value at the start of the block, 0 to 1, and the way it goes there.
    rest: f32,
    turns: Vec<(u16, f32)>,
}
impl Seated {
    fn at(&self, offset: u16) -> f32 {
        let last = self.turns.iter().rev().find(|t| t.0 <= offset);
        last.map_or(self.rest, |t| t.1)
    }
}
struct Guide {
    plan: Arc<Plan>,
    tide: Arc<crate::audio::modulation::run::Tide>,
    seats: Vec<Seated>,
    voices: Vec<Own>,
    /// What each voice was sent last, for each seat.
    sent: Vec<f64>,
    free: Vec<u16>,
}
#[derive(Clone, Copy)]
struct Guest {
    key: u8,
    channel: u8,
    /// Its number, or `ANY` if another plug-in plays it.
    id: i32,
    /// Performance frames of its attack and of the key coming up.
    began: i64,
    up: Option<i64>,
    /// Where its modulators are, if there was room.
    voice: Option<u16>,
    note: Struck,
}
/// A key goes down.
struct On {
    at: u16,
    key: u8,
    velocity: u8,
    /// The channel, if another plug-in plays it.
    midi: Option<u8>,
    /// How fast it will come up, if that is known.
    lift: Option<f32>,
    /// Curves for parameters, if it has any.
    carry: Carry,
    /// Events that are still to come in this block.
    left: usize,
}
/// The notes of one hosted instrument.
pub struct Guests {
    rate: Rate,
    /// `RINGS` in frames.
    rings: i64,
    stack: u8,
    guide: Option<Guide>,
    notes: Vec<Guest>,
    /// The number of the last note.
    last: i32,
    /// Notes of the block that are sent, with the number of each.
    pub events: Vec<(u16, u8, u8)>,
    pub ids: Vec<i32>,
    pub nudges: Vec<Nudge>,
}
/// What a block brings.
pub struct Fed<'a> {
    pub events: &'a [(u16, u8, u8)],
    pub touches: &'a [Touch],
    pub midi: &'a [Midi],
    /// How fast the keys of its attacks will come up, by place and key.
    pub lifts: &'a [(u16, u8, u8)],
    /// The curves that its attacks bring along.
    pub brings: &'a [Coming],
    /// Performance frame of the first frame.
    pub now: i64,
    pub frames: usize,
}
impl Guests {
    /// None if notes go to the plug-in as they are.
    pub fn new(
        voiced: Option<Voiced>,
        has: &Opened,
        params: &[Param],
        stack: u8,
        rate: Rate,
    ) -> Option<Box<Self>> {
        let stack = if has.voices > 0 { stack.max(1) } else { 1 };
        let stack = stack.min(MAX_STACK as u8);
        let guide = voiced.and_then(|(plan, tide)| {
            let all = plan.targets.iter().enumerate();
            let seats: Vec<_> = all
                .filter_map(|(target, t)| {
                    let Some(Seat::Plug(id)) = t.seat else {
                        return None;
                    };
                    let p = params.iter().find(|p| p.id == id)?;
                    let scale = plugin_scale(0, p);
                    Some(Seated {
                        target,
                        id,
                        rest: scale.norm(p.value),
                        scale,
                        keyed: !has.noted.contains(&id),
                        turns: Vec::with_capacity(256),
                    })
                })
                .collect();
            (!seats.is_empty()).then(|| Guide {
                // A plug-in has its own way from one value to the next.
                voices: vec![Own::new(&plan).plain(); POOL],
                sent: vec![0.; POOL * seats.len()],
                free: (0..POOL as u16).rev().collect(),
                seats,
                plan,
                tide,
            })
        });
        if guide.is_none() && stack == 1 {
            return None;
        }
        let moves = guide.as_ref().map_or(0, |g| g.seats.len());
        Some(Box::new(Self {
            rate,
            rings: rate.u64() as i64 * RINGS,
            stack,
            guide,
            notes: Vec::with_capacity(KNOWN),
            last: 0,
            events: Vec::with_capacity(KNOWN),
            ids: Vec::with_capacity(KNOWN),
            nudges: Vec::with_capacity((moves * POOL * 17).min(MOST)),
        }))
    }
    /// Whether it was made for these modulators.
    pub fn serves(&self, voiced: &Option<Voiced>) -> bool {
        match (&self.guide, voiced) {
            (Some(g), Some((plan, _))) => Arc::ptr_eq(&g.plan, plan),
            // Without a parameter that is moved here, there is none to serve.
            (None, Some((plan, _))) => !plan.hosts(),
            (guide, None) => guide.is_none(),
        }
    }
    /// All notes have ended at once.
    pub fn reset(&mut self) {
        while let Some(n) = self.notes.pop() {
            self.release(n.voice);
        }
    }
    fn release(&mut self, voice: Option<u16>) {
        if let (Some(g), Some(v)) = (&mut self.guide, voice) {
            g.free.push(v);
        }
    }
    /// A parameter goes to this value, in its own unit, at a frame of the next
    /// block.
    pub fn turned(&mut self, at: u16, id: u32, value: f64) {
        let Some(g) = &mut self.guide else { return };
        if let Some(s) = g.seats.iter_mut().find(|s| s.id == id) {
            let norm = s.scale.norm(value);
            if at == 0 {
                (s.rest, _) = (norm, s.turns.clear());
            } else if s.turns.len() < s.turns.capacity() {
                s.turns.push((at, norm));
            }
        }
    }
    /// The plug-in says that these notes have ended.
    pub fn ended(&mut self, ids: &[i32]) {
        for id in ids.iter().filter(|id| **id != ANY) {
            if let Some(i) = self.notes.iter().position(|n| n.id == *id) {
                let n = self.notes.swap_remove(i);
                self.release(n.voice);
            }
        }
    }
    /// Room for one more note.
    fn admit(&mut self) -> Option<u16> {
        self.guide.as_ref()?;
        let free = |s: &mut Self| s.guide.as_mut().and_then(|g| g.free.pop());
        if let Some(v) = free(self) {
            return Some(v);
        }
        // Whichever was let go first is the least heard.
        let all = self.notes.iter().enumerate();
        let ringing = all.filter(|(_, n)| n.voice.is_some() && n.up.is_some());
        let (i, _) = ringing.min_by_key(|(_, n)| n.up)?;
        let gone = self.notes.swap_remove(i);
        self.release(gone.voice);
        free(self)
    }
    fn strike(&mut self, on: On, now: i64) {
        let On {
            at,
            key,
            velocity,
            midi,
            lift,
            carry,
            left,
        } = on;
        let numbered = midi.is_none();
        let room = MAX_NOTES.saturating_sub(self.events.len() + left);
        let copies = match numbered && self.stack as usize <= room {
            true => self.stack,
            false => 1,
        };
        let began = now + at as i64;
        let seed = hash(began as u64, key as u64) as u32;
        for copy in 0..copies {
            let id = if numbered && self.notes.len() < KNOWN {
                self.last = self.last.checked_add(1).unwrap_or(1);
                self.last
            } else {
                ANY
            };
            if numbered {
                self.events.push((at, key, velocity));
                self.ids.push(id);
            }
            if self.notes.len() == KNOWN {
                continue;
            }
            let note = Struck {
                touch: [0.; 2],
                lift,
                carry,
                stack: [copy, copies],
                slice: [0.; 3],
                key: key as f32,
                velocity: velocity.min(127) as f32 / 127.,
                seed: match copy {
                    0 => seed,
                    n => hash(seed as u64, 0x57AC + n as u64) as u32,
                },
            };
            let mut new = Guest {
                key,
                channel: midi.unwrap_or(0),
                id,
                began,
                up: None,
                voice: self.admit(),
                note,
            };
            if let (Some(g), Some(v)) = (&mut self.guide, new.voice) {
                g.strike(v, &new);
            } else {
                new.voice = None;
            }
            self.notes.push(new);
        }
    }
    /// Work out a block.
    pub fn run(&mut self, fed: &Fed<'_>) {
        self.events.clear();
        self.ids.clear();
        self.nudges.clear();
        let rings = self.rings;
        let long = |n: &Guest| n.up.is_some_and(|up| fed.now - up > rings);
        while let Some(i) = self.notes.iter().position(long) {
            let n = self.notes.swap_remove(i);
            self.release(n.voice);
        }
        // Notes and what is done to them, in time order. Between two of them
        // every note is moved on.
        let mut from = 0u16;
        let (mut e, mut t, mut m) = (0, 0, 0);
        loop {
            let next = [
                fed.midi.get(m).map(|x| x.at),
                fed.events.get(e).map(|x| x.0),
                fed.touches.get(t).map(|x| x.at),
            ];
            let Some(at) = next.iter().flatten().min().copied() else {
                break;
            };
            let at = at.max(from);
            self.advance(fed.now, from, at);
            from = at;
            if next[0].is_some_and(|x| x <= at) {
                let [status, key, velocity] = fed.midi[m].data;
                m += 1;
                let channel = status & 15;
                match status >> 4 {
                    9 if velocity > 0 => {
                        let on = On {
                            at,
                            key,
                            velocity,
                            midi: Some(channel),
                            lift: None,
                            carry: Carry::default(),
                            left: 0,
                        };
                        self.strike(on, fed.now);
                    }
                    8 | 9 => {
                        let mine = |n: &Guest| {
                            n.id == ANY && (n.key, n.channel) == (key, channel) && n.up.is_none()
                        };
                        self.lift(fed.now + at as i64, mine);
                    }
                    _ => {}
                }
            } else if next[1].is_some_and(|x| x <= at) {
                let (_, key, velocity) = fed.events[e];
                e += 1;
                if velocity > 0 {
                    let lift = fed.lifts.iter().find(|l| (l.0, l.1) == (at, key));
                    let brought = fed.brings.iter().rev().find(|c| (c.at, c.key) == (at, key));
                    let on = On {
                        at,
                        key,
                        velocity,
                        midi: None,
                        lift: lift.map(|l| l.2 as f32 / 127.),
                        carry: brought.map_or(Carry::default(), |c| c.whole(self.rate)),
                        left: fed.events.len() - e,
                    };
                    self.strike(on, fed.now);
                    continue;
                }
                // Each voice of a stack by its number, or whoever has the key.
                let sent = self.events.len();
                for n in &self.notes {
                    if n.key == key
                        && n.up.is_none()
                        && n.id != ANY
                        && self.events.len() < MAX_NOTES
                    {
                        self.events.push((at, key, 0));
                        self.ids.push(n.id);
                    }
                }
                if self.events.len() == sent {
                    self.events.push((at, key, 0));
                    self.ids.push(ANY);
                }
                let mine = |n: &Guest| n.key == key && n.id != ANY && n.up.is_none();
                self.lift(fed.now + at as i64, mine);
            } else {
                let x = fed.touches[t];
                t += 1;
                self.feel(&x);
            }
        }
        self.advance(fed.now, from, fed.frames as u16);
        self.nudges
            .sort_unstable_by_key(|n| (n.at, n.note, n.key, n.id));
        if let Some(g) = &mut self.guide {
            for s in &mut g.seats {
                s.rest = s.at(u16::MAX);
                s.turns.clear();
            }
        }
    }
    fn lift(&mut self, at: i64, mine: impl Fn(&Guest) -> bool) {
        for n in self.notes.iter_mut().filter(|n| mine(n)) {
            n.up = Some(at);
            if let (Some(g), Some(v)) = (&mut self.guide, n.voice) {
                let own = &mut g.voices[v as usize];
                own.pass(&g.plan, (at - n.began) as u64);
                own.cells.lift(&g.plan, &g.plan.noted, None);
            }
        }
    }
    fn feel(&mut self, t: &Touch) {
        let i = match t.lane {
            Lane::Pressure => 0,
            Lane::Timbre => 1,
            _ => return,
        };
        let held = |n: &&mut Guest| n.key == t.key && n.up.is_none() && n.id != ANY;
        for n in self.notes.iter_mut().filter(held) {
            n.note.touch[i] = t.value;
            if let (Some(g), Some(v)) = (&mut self.guide, n.voice) {
                let states = &mut g.voices[v as usize].cells.states;
                states.iter_mut().for_each(|s| s.feel(n.note.touch));
            }
        }
    }
    /// Look at every note on the ticks of its life that lie in a part of the
    /// block.
    fn advance(&mut self, now: i64, from: u16, to: u16) {
        let Some(g) = &mut self.guide else { return };
        for n in &self.notes {
            let Some(v) = n.voice else { continue };
            let age = now + from as i64 - n.began;
            let mut at = from as i64 + (TICK as i64 - age % TICK as i64) % TICK as i64;
            while at < to as i64 {
                let frame = now + at;
                let own = &mut g.voices[v as usize];
                own.look(&g.plan, &g.tide, frame, (frame - n.began) as u64);
                for (s, seat) in g.seats.iter().enumerate() {
                    let rest = seat.at(at as u16);
                    let moved = (rest + own.shifts[seat.target]).clamp(0., 1.);
                    let amount = seat.scale.plain(moved) - seat.scale.plain(rest);
                    let last = &mut g.sent[v as usize * g.seats.len() + s];
                    if *last == amount || self.nudges.len() == self.nudges.capacity() {
                        continue;
                    }
                    *last = amount;
                    self.nudges.push(Nudge {
                        at: at as u16,
                        id: seat.id,
                        note: if seat.keyed { ANY } else { n.id },
                        key: n.key,
                        channel: n.channel,
                        amount,
                    });
                }
                at += TICK as i64;
            }
        }
    }
}
impl Guide {
    fn strike(&mut self, v: u16, n: &Guest) {
        let (plan, tide) = (&*self.plan, &*self.tide);
        let own = &mut self.voices[v as usize];
        own.reset();
        own.take(plan, tide, tide.near(n.began.div_euclid(TICK as i64)));
        own.cells.strike(plan, &plan.noted, &n.note);
        own.tell(tide, n.began, n.note.key);
        let first = v as usize * self.seats.len();
        self.sent[first..first + self.seats.len()].fill(0.);
    }
}
