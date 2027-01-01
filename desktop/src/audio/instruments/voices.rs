// SPDX-License-Identifier: GPL-3.0-or-later
//! Voice allocation and the part of a voice that all instruments share.
use super::{
    analog, classic, drums,
    dsp::{hash, lerp, TICK},
    operators, organ, parts, sampler, single, Program, Set,
};
use crate::session::rate::Rate;
pub use crate::session::expression::Lane;
use crate::{
    audio::{
        modulation::{
            kernel::Struck,
            rush::{Rush, Rushes},
            voices::{Crew, Guide},
        },
        within, BLOCK,
    },
    session::{carried::Carry, expression::Line, notefx::Cue, sequence::Expression, CHANNELS},
};

/// Most notes an instrument sounds at once.
pub const MAX_VOICES: usize = 64;
/// Most voices that one note can start of each of its layers.
pub const MAX_STACK: usize = 16;
/// Voices with room for those that are fading out after losing their place.
pub const POOL: usize = 128;
/// Samples or pads one key can start.
pub const LAYERS: usize = 8;
/// Notes a mono instrument remembers while their keys are down.
const STACK: usize = 64;
/// Fade of a voice that is stolen or choked, in frames.
const STEAL: u32 = 96;
const CHOKE: u32 = 240;
/// A voice that goes from one pass to the next takes on its level this slowly.
const TURN: u32 = 128;
/// What does not go on with another key without a step does so this slowly.
const NEAR: u32 = 64;
/// These are frames at the rate of files.
fn long(rate: Rate, n: u32) -> u32 {
    rate.of(n as usize) as u32
}
/// Every voice is brought to zero over the last frames before its end.
pub const fn last(rate: Rate) -> u64 {
    rate.long(48)
}

/// Lanes in their order. Pitch is in semitones, pressure from 0 to 1, timbre
/// and pan from -1 to 1, and gain a factor.
pub const LANES: usize = 5;
/// A line from one value to another. It stays at the second.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Curve {
    pub from: f32,
    pub to: f32,
    pub frames: u32,
    /// The way there, if it is not straight.
    pub path: Option<(Lane, &'static Line)>,
}
impl Curve {
    pub fn flat(x: f32) -> Self {
        Self {
            from: x,
            to: x,
            frames: 0,
            path: None,
        }
    }
    /// The lowest value on the way.
    fn lowest(&self) -> f32 {
        let ends = self.from.min(self.to);
        let path = self.path.map(|(lane, l)| lane.plain(l.lowest() as f32));
        path.map_or(ends, |x| x.min(ends))
    }
}
pub type Curves = [Curve; LANES];
const REST: [f32; LANES] = [0., 0., 0., 1., 0.];
pub fn still() -> Curves {
    REST.map(Curve::flat)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    On {
        key: u8,
        velocity: u8,
        /// Frame of the material, which free running movement follows.
        time: u64,
        curves: Curves,
        /// Curves that move settings of its voices.
        carry: Carry,
    },
    Off,
    /// How fast the key of a note is going to come up, 0 to 1.
    Expect(f32),
    /// Move one lane of one note.
    Shape(Lane, Curve),
    /// Move one lane of a whole channel, on top of its notes.
    Channel(Lane, f32),
    /// Let go of every key.
    #[cfg(test)]
    Release,
    /// Silence at once.
    Cut,
    /// Everything with this tag ends within so many frames. Whoever renders it
    /// shapes the way down.
    Drop(u32),
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Event {
    pub at: u64,
    pub act: Act,
    pub channel: u8,
    /// Sets passes apart that use the same note ids.
    pub tag: u32,
    pub id: u64,
}
impl Event {
    /// From the note engine. `time` is the frame of the material.
    pub(crate) fn of(cue: &Cue, tag: u32, time: u64) -> Self {
        Self {
            at: cue.frame,
            act: if cue.on {
                Act::On {
                    key: cue.key,
                    velocity: cue.velocity,
                    time,
                    curves: curves(&cue.expression, cue.glide),
                    carry: cue.expression.carry,
                }
            } else {
                Act::Off
            },
            channel: cue.channel,
            tag,
            id: cue.id,
        }
    }
    /// What goes with the attack of a note that says how it ends.
    pub(crate) fn ending(cue: &Cue, tag: u32) -> Option<Self> {
        let speed = cue.expression.lift.filter(|_| cue.on)?;
        Some(Self {
            at: cue.frame,
            act: Act::Expect(speed as f32 / 127.),
            channel: 0,
            tag,
            id: cue.id,
        })
    }
    /// Releases come first, so that a key can be struck again.
    pub fn order(&self) -> (u64, bool, u8, u32, u64) {
        let (on, key) = match self.act {
            Act::On { key, .. } => (true, key),
            // After every attack on its frame.
            Act::Expect(_) => (true, u8::MAX),
            _ => (false, 0),
        };
        (self.at, on, key, self.tag, self.id)
    }
}

/// How notes share voices.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rules {
    /// Every note a voice of its own, or one voice that is struck again, or
    /// one that only moves while keys overlap.
    pub mode: usize,
    pub voices: usize,
    /// Frames.
    pub glide: f32,
    /// Semitones for a full bend.
    pub bend: f32,
    /// Voices that each note starts, one or more.
    pub stack: usize,
}
impl Rules {
    /// Voices that can sound at once. Whole stacks count, so that a stack
    /// never takes more than there are.
    pub fn most(&self) -> usize {
        match (self.voices, self.stack.max(1)) {
            (0, 1) => POOL,
            (0, _) => MAX_VOICES,
            (n, stack) => (n.min(MAX_VOICES) * stack).min(MAX_VOICES),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Start {
    pub key: u8,
    pub channel: u8,
    pub layer: u16,
    pub part: u16,
    pub hushed: f32,
    pub tag: u32,
    pub velocity: f32,
    pub seed: u32,
    pub time: u64,
    /// The same in quarter notes, under a changing tempo.
    pub beats: Option<f64>,
    /// Where the pitch comes from, and how long it takes.
    pub from: f32,
    pub glide: f32,
    /// No other key was down.
    pub alone: bool,
    pub curves: Curves,
    pub carry: Carry,
    pub wheels: [f32; LANES],
    /// Frames until it is silent, if that is known already.
    pub left: u64,
    /// Its place in the stack of its note, and how many there are.
    pub place: [u8; 2],
}
impl Start {
    pub fn when(&self) -> (u64, Option<f64>) {
        (self.time, self.beats)
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(clippy::large_enum_variant)]
pub enum Order {
    Start(Start),
    /// Go on with another key.
    Move {
        key: u8,
        /// The pass that plays the voice from here on.
        tag: u32,
        velocity: f32,
        glide: f32,
        strike: bool,
        curves: Curves,
        carry: Carry,
    },
    /// The key is up. Silent in so many frames.
    Release(u64),
    /// Fade out quickly.
    Fade(u32),
    /// End in so many frames, already faded by someone else.
    Stop(u32),
    /// End now, and give back what it plays with before anything else begins.
    Cut,
    Shape(Lane, Curve),
    Wheel(Lane, f32),
    /// Only modulators ask for it.
    Expect(f32),
}

#[derive(Clone, Copy)]
struct Held {
    serial: u64,
    /// The first voice of the same stack.
    strike: u64,
    tag: u32,
    id: u64,
    channel: u8,
    /// Group that ends it.
    choke: u8,
    down: bool,
    /// Plays to its own end whatever the key does.
    once: bool,
    fading: bool,
    /// Frame from which it is silent.
    until: u64,
    /// Frames it rings after the key, and whether that is its own.
    ring: u64,
    fixed: bool,
    /// Group of zones whose settings it has.
    group: u8,
    heavy: u8,
}
/// A key that is down, for sounds that start when it comes up.
#[derive(Clone, Copy)]
struct Down {
    tag: u32,
    id: u64,
    key: u8,
    velocity: f32,
    /// When it went down, on the clock and in the material.
    at: u64,
    time: u64,
    curves: Curves,
    carry: Carry,
}
#[derive(Clone, Copy)]
struct Key {
    tag: u32,
    id: u64,
    key: u8,
    velocity: f32,
    curves: Curves,
    carry: Carry,
}
/// How one layer of a note plays out.
#[derive(Clone, Copy, Default)]
pub struct Layer {
    pub index: u16,
    /// Slice of a zone, or zero for all of it.
    pub part: u16,
    /// Group of zones whose settings it has, and what share of its level that
    /// group takes.
    pub group: u8,
    pub hushed: f32,
    /// Group it belongs to, and the group that ends it.
    pub choke: u8,
    pub choked_by: u8,
    pub once: bool,
    /// Longest it can sound, or `u64::MAX`.
    pub most: u64,
    /// Frames after the key comes up.
    pub ring: u64,
    /// That is its own, and the instrument's setting does not count.
    pub fixed: bool,
    /// How many it counts as among those that take a lot to play, of which
    /// there can be fewer.
    pub heavy: u8,
}

pub struct Allocator {
    rate: Rate,
    list: Vec<Held>,
    stack: Vec<Key>,
    /// Keys that something waits for.
    down: Vec<Down>,
    serial: u64,
    last: Option<f32>,
    wheels: [[f32; LANES]; CHANNELS],
    /// Counts strikes of each key, for samples that take turns.
    turns: [u32; 128],
    /// The same for each zone, for slices that do.
    picks: Vec<u32>,
}
impl Allocator {
    pub fn new(rate: Rate) -> Self {
        Self {
            rate,
            list: Vec::with_capacity(POOL),
            stack: Vec::with_capacity(STACK),
            down: Vec::with_capacity(POOL),
            serial: 0,
            last: None,
            wheels: [REST; CHANNELS],
            turns: [0; 128],
            picks: vec![0; sampler::MAX_ZONES],
        }
    }
    fn clear(&mut self) {
        self.list.clear();
        self.stack.clear();
        self.down.clear();
        self.last = None;
        self.wheels = [REST; CHANNELS];
        self.turns = [0; 128];
        self.picks.fill(0);
    }
    /// Voices that sound at a frame.
    fn ringing(&self, now: u64) -> Vec<u64> {
        let all = self.list.iter().filter(|h| h.until > now);
        all.map(|h| h.serial).collect()
    }
    /// Take events in order. `sink` gets orders with the serial of the voice.
    pub fn event(&mut self, p: &Program, e: &Event, sink: &mut impl FnMut(u64, Order)) {
        self.list.retain(|h| h.until > e.at);
        let channel = e.channel % CHANNELS as u8;
        match e.act {
            Act::On {
                key,
                velocity,
                time,
                curves,
                carry,
            } => self.strike(p, e, (key, velocity, time, curves, carry), sink),
            Act::Off => self.lift(p, e, sink),
            Act::Shape(lane, curve) => {
                if p.rules().mode > 0 && self.stack.last().is_some_and(|k| k.id != e.id) {
                    return;
                }
                for h in &self.list {
                    if (h.tag, h.id) == (e.tag, e.id) && !h.fading {
                        sink(h.serial, Order::Shape(lane, curve));
                    }
                }
            }
            Act::Expect(speed) => {
                for h in &self.list {
                    if (h.tag, h.id) == (e.tag, e.id) && !h.fading {
                        sink(h.serial, Order::Expect(speed));
                    }
                }
            }
            Act::Channel(lane, value) => {
                self.wheels[channel as usize][lane as usize] = value;
                for h in self.list.iter().filter(|h| h.channel == channel) {
                    sink(h.serial, Order::Wheel(lane, value));
                }
            }
            #[cfg(test)]
            Act::Release => {
                self.stack.clear();
                self.down.clear();
                for h in &mut self.list {
                    h.release(e.at, sink);
                }
            }
            Act::Cut => {
                self.stack.clear();
                self.down.clear();
                for h in &mut self.list {
                    h.fade(e.at, long(self.rate, STEAL), sink);
                }
            }
            Act::Drop(frames) => {
                self.stack.retain(|k| k.tag != e.tag);
                self.down.retain(|k| k.tag != e.tag);
                let mine = self.list.iter_mut().filter(|h| h.tag == e.tag);
                for h in mine.filter(|h| !h.fading) {
                    (h.fading, h.down) = (true, false);
                    h.until = h.until.min(e.at + frames as u64);
                    sink(h.serial, Order::Stop(frames));
                }
            }
        }
    }
    fn strike(
        &mut self,
        p: &Program,
        e: &Event,
        (key, velocity, time, curves, carry): (u8, u8, u64, Curves, Carry),
        sink: &mut impl FnMut(u64, Order),
    ) {
        let rules = p.rules();
        let velocity = velocity.min(127) as f32 / 127.;
        let alone = !self.list.iter().any(|h| h.down);
        let mut glide = rules.glide;
        if rules.mode > 0 {
            let overlap = !self.stack.is_empty();
            if rules.mode == 2 && !overlap {
                glide = 0.;
            }
            if self.stack.len() == STACK {
                self.stack.remove(0);
            }
            self.stack.push(Key {
                tag: e.tag,
                id: e.id,
                key,
                velocity,
                curves,
                carry,
            });
            let going = self.list.iter().find(|h| !h.fading).map(|h| h.strike);
            if let Some(strike) = going.filter(|_| p.fluid()) {
                let again = !(rules.mode == 2 && overlap);
                self.last = Some(key as f32);
                let mine = |h: &&mut Held| h.strike == strike && !h.fading;
                for h in self.list.iter_mut().filter(mine) {
                    (h.tag, h.id, h.down, h.until) = (e.tag, e.id, true, u64::MAX);
                    sink(
                        h.serial,
                        Order::Move {
                            key,
                            tag: e.tag,
                            velocity,
                            glide,
                            strike: again,
                            curves,
                            carry,
                        },
                    );
                }
                return;
            }
        }
        let seed = hash(hash(p.seed, e.id as u32), (e.id >> 32) as u32);
        let mut layers = [Layer::default(); LAYERS];
        let turns = (&mut self.turns[key as usize & 127], &mut self.picks[..]);
        let count = p.layers((key, velocity), turns, seed, &curves, false, &mut layers);
        if p.late() {
            if self.down.len() == POOL {
                self.down.remove(0);
            }
            self.down.push(Down {
                tag: e.tag,
                id: e.id,
                key,
                velocity,
                at: e.at,
                time,
                curves,
                carry,
            });
        }
        let limit = match rules.mode {
            _ if rules.voices == 0 => rules.most(),
            0 => rules.most(),
            _ => (count.max(1) * rules.stack).min(MAX_VOICES),
        };
        let from = self.last.replace(key as f32).filter(|_| glide > 0.);
        let start = Start {
            key,
            channel: e.channel % CHANNELS as u8,
            layer: 0,
            part: 0,
            hushed: 0.,
            tag: e.tag,
            velocity,
            seed,
            time,
            beats: p.beats(e.at, time),
            from: from.unwrap_or(key as f32),
            glide,
            alone,
            curves,
            carry,
            wheels: self.wheels[e.channel as usize % CHANNELS],
            left: 0,
            place: [0, rules.stack as u8],
        };
        self.begin(e, &layers[..count], limit, start, true, sink);
    }
    /// Start the voices of a note, and end those that make way for them.
    fn begin(
        &mut self,
        e: &Event,
        layers: &[Layer],
        limit: usize,
        start: Start,
        down: bool,
        sink: &mut impl FnMut(u64, Order),
    ) {
        for h in &mut self.list {
            let choked = |l: &Layer| l.choke > 0 && l.choke == h.choke;
            if layers.iter().any(choked) {
                h.fade(e.at, long(self.rate, CHOKE), sink);
            }
        }
        // As many of a stack as fit when several samples share it.
        let fit = (limit / layers.len().max(1)).clamp(1, start.place[1].max(1) as usize);
        let first = self.serial + 1;
        if fit > 1 {
            self.clear_for(e.at, layers.len() * fit, limit, sink);
        }
        for copy in 0..fit {
            for layer in layers {
                if fit == 1 {
                    self.clear_for(e.at, 1, limit, sink);
                }
                if layer.heavy > 0 {
                    self.clear_heavy(e.at, layer.heavy, sink);
                }
                if self.list.len() == POOL {
                    let gone = self.list.iter().position(|h| h.fading).unwrap_or(0);
                    sink(self.list.remove(gone).serial, Order::Fade(0));
                }
                self.serial += 1;
                self.list.push(Held {
                    serial: self.serial,
                    // Layers of one voice each make way one by one.
                    strike: if fit > 1 { first } else { self.serial },
                    tag: e.tag,
                    id: e.id,
                    channel: start.channel,
                    choke: layer.choked_by,
                    down,
                    once: layer.once,
                    fading: false,
                    until: e.at.saturating_add(layer.most),
                    ring: layer.ring,
                    fixed: layer.fixed,
                    group: layer.group,
                    heavy: layer.heavy,
                });
                let seed = match copy {
                    0 => start.seed,
                    n => hash(start.seed, 0x57AC + n as u32),
                };
                sink(
                    self.serial,
                    Order::Start(Start {
                        layer: layer.index,
                        part: layer.part,
                        hushed: layer.hushed,
                        left: layer.most,
                        place: [copy as u8, fit as u8],
                        seed,
                        ..start
                    }),
                );
            }
        }
    }
    /// End voices until `count` more fit under the limit. A stack goes as a
    /// whole.
    fn clear_for(
        &mut self,
        at: u64,
        count: usize,
        limit: usize,
        sink: &mut impl FnMut(u64, Order),
    ) {
        while self.list.iter().filter(|h| !h.fading).count() + count > limit {
            // The one released longest ago, or else the oldest.
            let free = self.list.iter().find(|h| !h.fading && !h.down);
            let victim = free.or_else(|| self.list.iter().find(|h| !h.fading));
            let Some(strike) = victim.map(|h| h.strike) else {
                break;
            };
            for h in self.list.iter_mut().filter(|h| h.strike == strike) {
                h.fade(at, long(self.rate, STEAL), sink);
            }
        }
    }
    /// The same among voices that take a lot, for one more of them. There is room
    /// for as many again that fade out. Where still more begin within that time,
    /// the one that is nearest to its end stops at once.
    fn clear_heavy(&mut self, at: u64, more: u8, sink: &mut impl FnMut(u64, Order)) {
        let heavy = |h: &&mut Held| h.heavy > 0 && !h.fading;
        let most = super::stretched::VOICES - more as usize;
        let sum = |list: &mut Vec<Held>| -> usize {
            list.iter_mut().filter(heavy).map(|h| h.heavy as usize).sum()
        };
        while sum(&mut self.list) > most {
            let free = self.list.iter_mut().filter(heavy).find(|h| !h.down);
            let fade = long(self.rate, STEAL);
            match free {
                Some(h) => h.fade(at, fade, sink),
                None => match self.list.iter_mut().find(heavy) {
                    Some(h) => h.fade(at, fade, sink),
                    None => break,
                },
            }
        }
        let all = |list: &[Held]| list.iter().map(|h| h.heavy as usize).sum::<usize>();
        while all(&self.list) + more as usize > 2 * super::stretched::VOICES {
            let fading = self.list.iter().enumerate();
            let fading = fading.filter(|(_, h)| h.heavy > 0 && h.fading);
            let Some((i, _)) = fading.min_by_key(|(_, h)| h.until) else {
                break;
            };
            sink(self.list.remove(i).serial, Order::Cut);
        }
    }
    /// A key has come up that something waited for.
    fn after(&mut self, p: &Program, e: &Event, sink: &mut impl FnMut(u64, Order)) {
        let mine = |k: &Down| (k.tag, k.id) == (e.tag, e.id);
        let Some(i) = self.down.iter().position(mine) else {
            return;
        };
        let k = self.down.remove(i);
        // Apart from what was drawn for the attack.
        let seed = hash(p.seed ^ 0x0FF, k.id as u32);
        let mut layers = [Layer::default(); LAYERS];
        let turns = (&mut self.turns[k.key as usize & 127], &mut self.picks[..]);
        let note = (k.key, k.velocity);
        let count = p.layers(note, turns, seed, &k.curves, true, &mut layers);
        let rules = p.rules();
        let limit = rules.most();
        let time = k.time + (e.at - k.at.min(e.at));
        let start = Start {
            key: k.key,
            channel: e.channel % CHANNELS as u8,
            layer: 0,
            part: 0,
            hushed: 0.,
            tag: e.tag,
            velocity: k.velocity,
            seed,
            time,
            beats: p.beats(e.at, time),
            from: k.key as f32,
            glide: 0.,
            alone: false,
            // Bends stay where the note left them.
            curves: k.curves.map(|c| Curve::flat(c.to)),
            carry: k.carry.past(p.rate.back(e.at - k.at.min(e.at)), p.tempo()),
            wheels: self.wheels[e.channel as usize % CHANNELS],
            left: 0,
            place: [0, rules.stack as u8],
        };
        self.begin(e, &layers[..count], limit, start, false, sink);
    }
    fn lift(&mut self, p: &Program, e: &Event, sink: &mut impl FnMut(u64, Order)) {
        let rules = p.rules();
        let mine = |tag, id| (tag, id) == (e.tag, e.id);
        if rules.mode > 0 {
            self.stack.retain(|k| !mine(k.tag, k.id));
        }
        for h in self.list.iter_mut().filter(|h| mine(h.tag, h.id)) {
            // The release may have moved since the note began.
            h.ring = p.ring(h.group).filter(|_| !h.fixed).unwrap_or(h.ring);
            if let Some(k) = self.stack.last().filter(|_| p.fluid() && !h.fading) {
                // Back to the key that is still down.
                (h.tag, h.id) = (k.tag, k.id);
                self.last = Some(k.key as f32);
                sink(
                    h.serial,
                    Order::Move {
                        key: k.key,
                        tag: k.tag,
                        velocity: k.velocity,
                        glide: rules.glide,
                        strike: false,
                        curves: k.curves,
                        carry: k.carry,
                    },
                );
            } else {
                h.release(e.at, sink);
            }
        }
        self.after(p, e, sink);
    }
}
impl Held {
    fn release(&mut self, at: u64, sink: &mut impl FnMut(u64, Order)) {
        if !std::mem::take(&mut self.down) || self.once || self.fading {
            return;
        }
        self.until = self.until.min(at.saturating_add(self.ring));
        sink(self.serial, Order::Release(self.until - at));
    }
    fn fade(&mut self, at: u64, frames: u32, sink: &mut impl FnMut(u64, Order)) {
        if !self.fading {
            (self.fading, self.down) = (true, false);
            self.until = self.until.min(at + frames as u64);
            sink(self.serial, Order::Fade(frames));
        }
    }
}

/// A value on its way along a curve.
#[derive(Clone, Copy, Default)]
struct Ramp {
    now: f32,
    to: f32,
    left: f32,
    /// The curve it follows, and frames in all. `left` counts down on it.
    path: Option<(Lane, &'static Line, f32)>,
    /// Distance from the curve where a voice was taken over, and the frames
    /// it takes to close.
    lead: (f32, f32),
}
impl Ramp {
    fn new(c: Curve) -> Self {
        Self {
            now: if c.frames == 0 { c.to } else { c.from },
            to: c.to,
            left: c.frames as f32,
            path: c.path.map(|(lane, l)| (lane, l, c.frames as f32)),
            lead: (0., 0.),
        }
    }
    /// The value half a tick from now, then move a whole one.
    fn middle(&mut self) -> f32 {
        let a = self.now;
        (a + self.end()) / 2.
    }
    /// Move a tick and return the value there.
    fn end(&mut self) -> f32 {
        self.skip(TICK as f32);
        self.now
    }
    fn skip(&mut self, frames: f32) {
        if let Some((lane, line, all)) = self.path {
            self.left = (self.left - frames).max(0.);
            let t = 1. - self.left as f64 / all.max(1.) as f64;
            self.now = lane.plain(line.at(t));
            let (off, left) = self.lead;
            if left > 0. {
                let rest = (left - frames).max(0.);
                self.lead = (off * rest / left, rest);
                self.now += self.lead.0;
            }
            return;
        }
        self.now = if self.left <= frames {
            self.left = 0.;
            self.to
        } else {
            let share = frames / self.left;
            self.left -= frames;
            lerp(self.now, self.to, share)
        };
    }
    fn head(&mut self, to: f32, frames: f32) {
        (self.to, self.left, self.path) = (to, frames, None);
    }
}
/// What an instrument sees of a note at each look.
#[derive(Clone, Copy, Default)]
pub struct Mods {
    /// Semitones, with every bend.
    pub pitch: f32,
    pub pressure: f32,
    pub timbre: f32,
    pub key: u8,
}
/// The part of a voice that differs between instruments.
pub trait Sound: Sized {
    type Set;
    fn new(set: &Self::Set, p: &Program, s: &Start) -> Self;
    /// Struck again while it sounds, as mono instruments do.
    fn strike(&mut self, _velocity: f32) {}
    /// Goes on with another key, at once or in a glide. Only instruments that
    /// `Program::slides` names do so themselves.
    fn slide(&mut self, _key: f32, _jump: bool) {}
    fn release(&mut self, _set: &Self::Set, _p: &Program) {}
    /// Look at slow changes, once every `TICK` frames.
    fn look(&mut self, set: &Self::Set, p: &Program, m: &Mods);
    /// Add up to `TICK` frames. An instrument has this one or the next.
    fn render(&mut self, set: &Self::Set, p: &Program, out: &mut [[f32; 2]]) {
        self.rush(set, p, out, Rushes::default());
    }
    /// The same, with each frame so many semitones, and its filter so many
    /// octaves, away from where the last look has put it. Instruments that
    /// cannot do so stay.
    fn rush(&mut self, set: &Self::Set, p: &Program, out: &mut [[f32; 2]], _: Rushes) {
        self.render(set, p, out);
    }
    /// Move on by whole ticks without making anything.
    fn skip(&mut self, _set: &Self::Set, _p: &Program, _frames: u64) {}
}
/// The next look of one instrument, and its next frames. Each has a function of
/// its own: where all of them stand in one, compilers begin to work with the
/// settings of one before they ask which one it is, and take what another has
/// there, such as a length, for a number below the normal range.
#[inline(never)]
fn look_at<S: Sound>(x: &mut S, set: &S::Set, p: &Program, m: &Mods) {
    x.look(set, p, m);
}
#[inline(never)]
fn rush_on<S: Sound>(x: &mut S, set: &S::Set, p: &Program, out: &mut [[f32; 2]], by: Rushes) {
    x.rush(set, p, out, by);
}
#[derive(Clone)]
#[allow(clippy::large_enum_variant)]
enum Core {
    Analog(analog::Sound),
    Operators(operators::Sound),
    Organ(organ::Sound),
    Sampler(sampler::Sound),
    Drums(drums::Sound),
    Single(single::Sound),
    Classic(classic::Sound),
    Parts(parts::Sound),
}
macro_rules! core {
    ($core:expr, $set:expr, $x:ident, $s:ident => $do:expr) => {
        match (&mut $core, $set) {
            (Core::Analog($x), Set::Analog($s)) => $do,
            (Core::Operators($x), Set::Operators($s)) => $do,
            (Core::Organ($x), Set::Organ($s)) => $do,
            (Core::Sampler($x), Set::Sampler($s)) => $do,
            (Core::Drums($x), Set::Drums($s)) => $do,
            (Core::Single($x), Set::Single($s)) => $do,
            (Core::Classic($x), Set::Classic($s)) => $do,
            (Core::Parts($x), Set::Parts($s)) => $do,
            _ => {}
        }
    };
}
impl Core {
    fn new(p: &Program, s: &Start) -> Self {
        match &p.set {
            Set::Analog(x) => Self::Analog(Sound::new(x, p, s)),
            Set::Operators(x) => Self::Operators(Sound::new(x, p, s)),
            Set::Organ(x) => Self::Organ(Sound::new(x, p, s)),
            Set::Sampler(x) => Self::Sampler(Sound::new(x, p, s)),
            Set::Drums(x) => Self::Drums(Sound::new(&**x, p, s)),
            Set::Single(x) => Self::Single(Sound::new(x, p, s)),
            Set::Classic(x) => Self::Classic(Sound::new(&**x, p, s)),
            Set::Parts(x) => Self::Parts(Sound::new(&**x, p, s)),
        }
    }
}
impl Program {
    /// Voices of one program can go on under the other.
    fn follows(&self, o: &Self) -> bool {
        let sizes = |p: &Self| match &p.set {
            Set::Sampler(s) => s.zones.len(),
            _ => 0,
        };
        self.kind.is_some()
            && self.kind == o.kind
            && self.rate == o.rate
            && self.waves.len() == o.waves.len()
            && self
                .waves
                .iter()
                .zip(&o.waves)
                .all(|(a, b)| a.len() == b.len())
            && sizes(self) == sizes(o)
    }
    /// Frames every note rings after its key, if that is one setting.
    fn ring(&self, group: u8) -> Option<u64> {
        match &self.set {
            Set::Sampler(s) => Some(s.ring(group)),
            Set::Drums(_) | Set::Single(_) | Set::Classic(_) => None,
            _ => Some(self.tail()),
        }
    }
    /// Its voices glide by themselves, and are told the keys only.
    fn slides(&self) -> bool {
        matches!(self.set, Set::Parts(_))
    }
    /// One voice can carry a whole phrase.
    fn fluid(&self) -> bool {
        !matches!(
            self.set,
            Set::Sampler(_) | Set::Drums(_) | Set::Single(_) | Set::Classic(_)
        )
    }
    /// Something can start when a key comes up.
    fn late(&self) -> bool {
        matches!(&self.set, Set::Sampler(s) if s.late())
    }
    /// What a key starts when it goes down, or when it comes up if `late`.
    fn layers(
        &self,
        (key, velocity): (u8, f32),
        (turn, picks): (&mut u32, &mut [u32]),
        seed: u32,
        curves: &Curves,
        late: bool,
        out: &mut [Layer; LAYERS],
    ) -> usize {
        let lowest = curves[0].lowest();
        match &self.set {
            Set::Sampler(s) => {
                let chance = hash(seed, 0xD1CE) as f32 / 4294967296.;
                let chance = chance.min(0.999_999_9);
                let lot = sampler::Lot {
                    turn,
                    picks,
                    chance,
                    draw: hash(seed, 0x51CE),
                };
                s.layers(&self.waves, (key, velocity), lot, lowest, late, out)
            }
            Set::Drums(s) => {
                let lot = (turn, hash(seed, 0x7A4E));
                s.layers(&self.waves, key, lot, lowest, out)
            }
            Set::Single(s) => s.layers(out),
            Set::Classic(s) => {
                out[0] = s.layer(&self.waves[0], key);
                1
            }
            _ => {
                out[0] = Layer {
                    most: u64::MAX,
                    ring: self.tail(),
                    ..Layer::default()
                };
                1
            }
        }
    }
}

/// Level of both channels for a pass, at a frame of what is rendered.
pub type Shape<'a> = &'a dyn Fn(u32, usize) -> [f32; 2];
#[derive(Clone)]
pub struct Voice {
    pub tag: u32,
    /// The pass that played it before, and frames until its level is left.
    was: Option<(u32, u32)>,
    age: u64,
    left: u64,
    /// Frames left and in all of a quick fade.
    fade: Option<(u32, u32)>,
    key: Ramp,
    note: u8,
    velocity: f32,
    /// Its place in the stack of its note.
    place: [u8; 2],
    /// Free values of the slice it plays.
    slice: [f32; 3],
    lanes: [Ramp; LANES],
    wheels: [Ramp; LANES],
    /// Level and pan at both ends of this tick.
    level: [f32; 2],
    pan: [f32; 2],
    /// Pitch, level and place that modulators add, now and a tick ago.
    whole: [[f32; 3]; 2],
    core: Core,
}
impl Voice {
    pub fn new(p: &Program, s: &Start) -> Self {
        let glide = Curve {
            from: s.from,
            to: s.key as f32,
            frames: if s.from == s.key as f32 || p.slides() {
                0
            } else {
                s.glide as u32
            },
            path: None,
        };
        Self {
            tag: s.tag,
            was: None,
            age: 0,
            left: s.left,
            fade: None,
            key: Ramp::new(glide),
            note: s.key,
            velocity: s.velocity,
            place: s.place,
            slice: p.worth(s),
            lanes: s.curves.map(Ramp::new),
            wheels: s.wheels.map(|x| Ramp::new(Curve::flat(x))),
            level: [0.; 2],
            pan: [0.; 2],
            whole: [[0., 1., 0.]; 2],
            core: Core::new(p, s),
        }
    }
    pub fn done(&self) -> bool {
        self.left == 0
    }
    pub fn order(&mut self, p: &Program, order: &Order) {
        match *order {
            Order::Start(_) | Order::Expect(_) => {}
            Order::Move {
                key,
                tag,
                velocity,
                glide,
                strike,
                curves,
                ..
            } => {
                if tag != self.tag {
                    self.was = Some((self.tag, long(p.rate, TURN)));
                    self.tag = tag;
                }
                if p.slides() {
                    self.key = Ramp::new(Curve::flat(key as f32));
                    core!(self.core, &p.set, x, _s => x.slide(key as f32, glide <= 0.));
                } else {
                    self.key.head(key as f32, glide);
                }
                self.note = key;
                self.left = u64::MAX;
                let soon = long(p.rate, NEAR) as f32;
                for (lane, c) in self.lanes.iter_mut().zip(curves) {
                    // Pitch jumps with the key. Anything else must not click.
                    let near = (lane.now - c.from).abs() < 1e-6;
                    *lane = Ramp {
                        now: if near { c.from } else { lane.now },
                        to: c.to,
                        left: (c.frames as f32).max(if near { 0. } else { soon }),
                        lead: (lane.now - c.from, soon),
                        ..Ramp::new(c)
                    };
                }
                self.lanes[0] = Ramp::new(curves[0]);
                if strike {
                    self.velocity = velocity;
                    core!(self.core, &p.set, x, _s => x.strike(velocity));
                }
            }
            Order::Release(left) => {
                self.left = self.left.min(left);
                core!(self.core, &p.set, x, s => x.release(s, p));
            }
            Order::Fade(frames) => {
                self.fade = Some((frames, frames.max(1)));
                self.left = self.left.min(frames as u64);
            }
            Order::Stop(frames) => self.left = self.left.min(frames as u64),
            Order::Cut => self.left = 0,
            Order::Shape(lane, c) => {
                let ramp = &mut self.lanes[lane as usize];
                ramp.head(c.to, (c.frames as f32).max(TICK as f32));
            }
            Order::Wheel(lane, x) => self.wheels[lane as usize].head(x, long(p.rate, 2 * TICK as u32) as f32),
        }
    }
    fn look(&mut self, p: &Program) {
        let [a, b, c, gain, pan] = &mut self.lanes;
        let [d, e, f, wheel, side] = &mut self.wheels;
        let bend = p.rules().bend.max(0.);
        let [now, was] = self.whole;
        let mods = Mods {
            pitch: self.key.middle() + a.middle() + d.middle() * bend + now[0],
            pressure: (b.middle() + e.middle()).clamp(0., 1.),
            timbre: (c.middle() + f.middle()).clamp(-1., 1.),
            key: self.note,
        };
        let limit = |x: f32| x.clamp(-1., 1.);
        self.level[0] = gain.now * wheel.now * was[1];
        self.pan[0] = limit(pan.now + side.now + was[2]);
        self.level[1] = gain.end() * wheel.end() * now[1];
        self.pan[1] = limit(pan.end() + side.end() + now[2]);
        core!(self.core, &p.set, x, s => look_at(x, s, p, &mods));
    }
    /// Add the next frames. `shape` scales single frames, counted from the
    /// start of `out`.
    pub fn render(&mut self, p: &Program, out: &mut [[f32; 2]], shape: Option<Shape>) {
        self.play(p, out, shape, None);
    }
    /// The same. With a `rush` every frame has a pitch, filter, level and place
    /// of its own.
    fn play(
        &mut self,
        p: &Program,
        out: &mut [[f32; 2]],
        shape: Option<Shape>,
        rush: Option<&[Rush]>,
    ) {
        let exact = matches!(self.core, Core::Classic(_));
        let (last, turn) = (last(p.rate), long(p.rate, TURN));
        let mut i = 0;
        while i < out.len() && self.left > 0 {
            let phase = (self.age % TICK as u64) as usize;
            if phase == 0 {
                self.look(p);
            }
            let n = (TICK - phase).min(out.len() - i);
            let n = n.min(self.left.min(TICK as u64) as usize);
            let fast = rush.map(|r| &r[i..i + n]);
            let (mut pitch, mut cutoff) = ([0f32; TICK], [0f32; TICK]);
            let mut position = [[0f32; TICK]; 2];
            let moves = fast.map_or(Rushes::default(), |r| {
                for ((r, p), c) in r.iter().zip(&mut pitch).zip(&mut cutoff) {
                    (*p, *c) = (r.pitch, r.cutoff);
                }
                for (o, own) in position.iter_mut().enumerate() {
                    for (y, r) in own.iter_mut().zip(r) {
                        *y = r.position[o];
                    }
                }
                let moved = |own: &&[f32]| own.iter().any(|y| *y != 0.);
                let own = |o: usize| Some(&position[o][..n]).filter(moved);
                Rushes {
                    pitch: Some(&pitch[..n]),
                    cutoff: Some(&cutoff[..n]),
                    position: [own(0), own(1)],
                }
            });
            let mut block = [[0f32; 2]; TICK];
            let block = &mut block[..n];
            core!(self.core, &p.set, x, s => rush_on(x, s, p, block, moves));
            let ([a, b], [l, r]) = (self.level, self.pan);
            for (j, (y, x)) in out[i..i + n].iter_mut().zip(block).enumerate() {
                let t = (phase + j) as f32 / TICK as f32;
                let own = fast.map_or((1., 0.), |r| (r[j].level, r[j].pan));
                let mut gain = lerp(a, b, t) * own.0;
                if !exact && self.left - (j as u64) < last {
                    gain *= (self.left - j as u64) as f32 / last as f32;
                }
                if let Some((left, all)) = &mut self.fade {
                    gain *= *left as f32 / *all as f32;
                    *left = left.saturating_sub(1);
                }
                let mut sides = [1.; 2];
                if let Some(shape) = shape {
                    sides = shape(self.tag, i + j);
                    if let Some((tag, left)) = self.was {
                        let (t, was) = (left as f32 / turn as f32, shape(tag, i + j));
                        sides = [0, 1].map(|c| lerp(sides[c], was[c], t));
                    }
                }
                self.was = match self.was {
                    Some((tag, left)) if left > 1 => Some((tag, left - 1)),
                    _ => None,
                };
                let pan = (lerp(l, r, t) + own.1).clamp(-1., 1.);
                y[0] += x[0] * (gain * sides[0]) * (1. - pan.max(0.));
                y[1] += x[1] * (gain * sides[1]) * (1. + pan.min(0.));
            }
            i += n;
            self.age += n as u64;
            if self.left != u64::MAX {
                self.left -= n as u64;
            }
        }
    }
    /// Pass over `frames` nobody hears. A long wait is estimated, and the
    /// last seconds before the end of it are played out, so that filters and
    /// envelopes are where they should be.
    pub fn pass(&mut self, p: &Program, mut frames: u64) {
        let mut waste = [[0f32; 2]; 256];
        let played = played(p.rate);
        while frames > 0 && !self.done() {
            if frames > played * 5 && self.age.is_multiple_of(TICK as u64) {
                let n = ((frames - played).min(self.left) / TICK as u64) * TICK as u64;
                if n > 0 {
                    self.key.skip(n as f32);
                    for lane in self.lanes.iter_mut().chain(&mut self.wheels) {
                        lane.skip(n as f32);
                    }
                    core!(self.core, &p.set, x, s => x.skip(s, p, n));
                    self.age += n;
                    if self.left != u64::MAX {
                        self.left -= n;
                    }
                    frames -= n;
                    continue;
                }
            }
            let to_tick = TICK as u64 - self.age % TICK as u64;
            let n = if to_tick == TICK as u64 { 256 } else { to_tick };
            let n = n.min(frames);
            self.render(p, &mut waste[..n as usize], None);
            frames -= n;
        }
    }
}

impl Voice {
    /// The pad that was struck.
    pub(super) fn pad(&self) -> Option<usize> {
        match &self.core {
            Core::Drums(x) => Some(x.pad),
            _ => None,
        }
    }
    /// Pressure and timbre, of the note itself and of its channel.
    fn touch(&self) -> [f32; 2] {
        [Lane::Pressure, Lane::Timbre]
            .map(|l| self.lanes[l as usize].now + self.wheels[l as usize].now)
    }
}
/// Play one voice whose settings are moved for itself.
fn guided(
    v: &mut Voice,
    slot: usize,
    crew: &mut Crew,
    program: &Program,
    out: &mut [[f32; 2]],
    shape: Option<Shape>,
) {
    let mut at = 0;
    while at < out.len() && !v.done() {
        let phase = (v.age % TICK as u64) as usize;
        let n = (TICK - phase).min(out.len() - at);
        if phase == 0 {
            crew.feel(slot, v.touch());
        }
        crew.turn(slot, v.age, at, phase == 0, program);
        if phase == 0 {
            let now = crew.whole(slot);
            v.whole = [now, if v.age == 0 { now } else { v.whole[0] }];
        }
        let part = |tag: u32, i: usize| shape.map_or([1.; 2], |s| s(tag, at + i));
        let part: Shape = &part;
        let part = shape.is_some().then_some(part);
        let mut rush = [Rush::default(); TICK];
        let rush = &mut rush[..n];
        let rush = crew.rush(slot, at, phase, rush).then_some(&*rush);
        v.play(crew.program(), &mut out[at..at + n], part, rush);
        at += n;
    }
}
/// What a voice's own modulators hear of an order. Leaves the program where
/// the voice has its settings.
fn heard(crew: &mut Crew, slot: usize, v: &Voice, order: &Order, program: &Program) {
    match *order {
        Order::Move {
            key,
            velocity,
            strike,
            carry,
            ..
        } => {
            let key = key as f32;
            if strike {
                let seed = match v.place[0] {
                    0 => hash(v.age as u32, key as u32),
                    n => hash(hash(v.age as u32, key as u32), 0x57AC + n as u32),
                };
                let note = Struck {
                    key,
                    velocity,
                    seed,
                    touch: v.touch(),
                    lift: None,
                    stack: v.place,
                    slice: v.slice,
                    carry,
                };
                crew.again(slot, v.age, note);
            } else {
                crew.slide(slot, key);
                crew.carry(slot, v.age, &carry);
            }
        }
        Order::Release(_) => crew.lift(slot, v.age),
        Order::Expect(speed) => crew.expect(slot, speed),
        _ => {}
    }
    crew.turn(slot, v.age, 0, false, program);
}
/// A voice that was struck before it is heard, in the state it has at `now`
/// after these orders.
fn follow(
    g: &mut Guide,
    slot: usize,
    p: &mut Program,
    orders: &[(u64, u64, Order)],
    now: u64,
    turn: Turn,
) -> Voice {
    const STEP: u64 = TICK as u64;
    let (mut at, Order::Start(start)) = (orders[0].1, &orders[0].2) else {
        unreachable!("voices begin with their start");
    };
    let played = played(p.rate);
    g.place(at, p);
    begin(&mut g.crew, slot, at, start, p);
    let mut v = Voice::new(g.crew.program(), start);
    let mut waste = [[0f32; 2]; TICK];
    let ends = orders[1..].iter().map(|o| (o.1, Some(&o.2)));
    for (to, order) in ends.chain([(now, None)]) {
        let pose = |g: &mut Guide, p: &mut Program, at: u64| {
            if let Some(turn) = turn {
                turn(p, at);
            }
            g.place(at, p);
        };
        if to.saturating_sub(at) > played * 6 {
            // What nobody hears of a long wait is estimated in one go.
            pose(g, p, at);
            p.keep_over(at, to - played);
            let next = v.age.is_multiple_of(STEP);
            g.crew.turn(slot, v.age, 0, next, p);
            v.pass(g.crew.program(), to - played - at);
            at = to - played;
        }
        while at < to && !v.done() {
            let next = (at / STEP * STEP + STEP).min(to);
            pose(g, p, at);
            let part = &mut waste[..(next - at) as usize];
            guided(&mut v, slot, &mut g.crew, p, part, None);
            at = next;
        }
        at = at.max(to);
        if let Some(order) = order {
            pose(g, p, at);
            heard(&mut g.crew, slot, &v, order, p);
            v.order(g.crew.program(), order);
        }
    }
    v
}
/// Strike the modulators of a voice. A knob that they move may choose another
/// slice than it does at rest, whose values they then go by.
fn begin(crew: &mut Crew, slot: usize, at: u64, s: &Start, p: &Program) {
    let worth = p.worth(s);
    crew.strike(slot, at, struck(s, worth), p);
    let moved = crew.program().worth(s);
    if moved != worth {
        crew.strike(slot, at, struck(s, moved), p);
    }
}
fn struck(s: &Start, slice: [f32; 3]) -> Struck {
    Struck {
        slice,
        key: s.key as f32,
        velocity: s.velocity,
        seed: s.seed,
        lift: None,
        stack: s.place,
        carry: s.carry,
        touch: [Lane::Pressure, Lane::Timbre]
            .map(|l| s.curves[l as usize].from + s.wheels[l as usize]),
    }
}

/// Frames of a wait that are always played out.
fn played(rate: Rate) -> u64 {
    rate.u64() * 4
}
/// Puts moving settings where they are at a frame.
pub type Turn<'a> = Option<&'a dyn Fn(&mut Program, u64)>;
/// Plays an instrument from events as they come.
pub struct Host {
    pub program: Box<Program>,
    allocator: Allocator,
    slots: Vec<Option<(u64, Voice)>>,
    /// Slots in use, in the order their voices began. Adding them up in the
    /// same order everywhere gives the same rounding everywhere.
    order: Vec<u8>,
    /// Gives each voice movement of its own.
    guide: Option<Box<Guide>>,
    /// Pads tell what they play while somebody looks.
    pub(crate) pads: Option<within::Pads>,
}
impl Host {
    pub fn new(program: Program) -> Self {
        let rate = program.rate;
        Self {
            program: Box::new(program),
            allocator: Allocator::new(rate),
            slots: vec![None; POOL],
            order: Vec::with_capacity(POOL),
            guide: None,
            pads: None,
        }
    }
    /// Give each voice movement of its own.
    pub(crate) fn guided(mut self, guide: Option<Box<Guide>>) -> Self {
        self.guide = guide;
        self
    }
    /// Voices are over, and another host may use what moved them.
    pub(crate) fn unguided(&mut self) -> Option<Box<Guide>> {
        self.guide.take()
    }
    /// The clock that events use is so far ahead of the performance from now on.
    pub(crate) fn move_to(&mut self, ahead: i64) {
        self.guide.iter_mut().for_each(|g| g.move_to(ahead));
    }
    /// What comes next is at this frame of the clock that events use.
    pub(crate) fn place(&mut self, clock: u64) {
        if let Some(g) = &mut self.guide {
            g.place(clock, &self.program);
        }
    }
    /// The event happens on the frame that is rendered next.
    pub fn event(&mut self, e: &Event) {
        let (p, slots, order) = (&*self.program, &mut self.slots, &mut self.order);
        let (rules, mut crew) = match self.guide.as_deref_mut() {
            Some(Guide { wide, crew }) => (&*wide, Some(crew)),
            None => (p, None),
        };
        self.allocator.event(rules, e, &mut |serial, o| {
            if let Order::Start(s) = &o {
                let free = slots.iter().position(Option::is_none);
                let Some(i) = free.filter(|_| order.len() < order.capacity()) else {
                    return;
                };
                let p = match crew.as_deref_mut() {
                    Some(crew) => {
                        begin(crew, i, e.at, s, p);
                        crew.program()
                    }
                    None => p,
                };
                slots[i] = Some((serial, Voice::new(p, s)));
                order.push(i as u8);
                return;
            }
            let mut all = slots.iter_mut().enumerate();
            let mine = |x: &(u64, Voice)| x.0 == serial;
            let found = all.find_map(|(i, x)| x.as_mut().filter(|x| mine(x)).map(|x| (i, x)));
            if let Some((i, (_, v))) = found {
                let p = match crew.as_deref_mut() {
                    Some(crew) => {
                        heard(crew, i, v, &o, p);
                        crew.program()
                    }
                    None => p,
                };
                v.order(p, &o);
                if matches!(o, Order::Cut) {
                    slots[i] = None;
                    order.retain(|x| *x as usize != i);
                }
            }
        });
        self.sweep();
    }
    fn sweep(&mut self) {
        let slots = &mut self.slots;
        self.order.retain(|&i| {
            let slot = &mut slots[i as usize];
            let keep = slot.as_ref().is_some_and(|(_, v)| !v.done());
            if !keep {
                *slot = None;
            }
            keep
        });
    }
    /// Voices that sound now.
    pub fn sounding(&self) -> usize {
        self.order.len()
    }
    /// Whether a pass still sounds.
    pub fn rings(&self, tag: u32) -> bool {
        let mut all = self.slots.iter().flatten();
        all.any(|(_, v)| v.tag == tag || v.was.is_some_and(|w| w.0 == tag))
    }
    /// Add what all voices play, before `Program::finish`.
    pub fn render(&mut self, out: &mut [[f32; 2]], shape: Option<Shape>) {
        self.pads.take_if(|p| !p.wanted());
        let mut desk = self.pads.as_ref().map(|_| within::Desk::new());
        for &i in &self.order {
            if let Some((_, v)) = &mut self.slots[i as usize] {
                let looked = self.pads.as_mut().zip(desk.as_mut());
                let looked = looked.filter(|_| out.len() <= BLOCK);
                if let Some(((pads, desk), pad)) = looked.zip(v.pad()) {
                    // By itself first, and then into the mix as ever.
                    let mut own = [[0.; 2]; BLOCK];
                    let own = &mut own[..out.len()];
                    match &mut self.guide {
                        None => v.render(&self.program, own, shape),
                        Some(g) => guided(v, i as usize, &mut g.crew, &self.program, own, shape),
                    }
                    desk.add(pads, pad, own);
                    for (y, x) in out.iter_mut().zip(own) {
                        y[0] += x[0];
                        y[1] += x[1];
                    }
                    continue;
                }
                match &mut self.guide {
                    None => v.render(&self.program, out, shape),
                    Some(g) => guided(v, i as usize, &mut g.crew, &self.program, out, shape),
                }
            }
        }
        if let Some((pads, desk)) = self.pads.as_mut().zip(desk) {
            desk.tell(pads);
        }
        self.sweep();
    }
    /// Forget everything that happened.
    pub fn reset(&mut self) {
        self.allocator.clear();
        self.slots.fill(None);
        self.order.clear();
    }
    /// Take events from before frame `now` in order, after a seek. Voices
    /// that still ring are played up to there.
    #[cfg(test)]
    pub fn chase(&mut self, events: &[Event], now: u64) {
        self.catch_up(events, now, None);
    }
    /// The same while settings move: `turn` puts them where they were at a
    /// frame.
    pub fn catch_up(&mut self, events: &[Event], now: u64, turn: Turn) {
        // As often as while they are heard, so nothing ends up elsewhere.
        const STEP: u64 = TICK as u64;
        let played = played(self.program.rate);
        let p = &mut self.program;
        let mut told: Vec<(u64, u64, Order)> = vec![];
        for e in events {
            if let Some(turn) = turn {
                turn(p, e.at);
            }
            let rules = match &mut self.guide {
                Some(g) => {
                    g.place(e.at, p);
                    &g.wide
                }
                None => &**p,
            };
            let sink = &mut |serial, order| told.push((serial, e.at, order));
            self.allocator.event(rules, e, sink);
        }
        let ringing = self.allocator.ringing(now);
        told.retain(|x| ringing.binary_search(&x.0).is_ok());
        told.sort_by_key(|x| x.0);
        for orders in told.chunk_by(|a, b| a.0 == b.0) {
            let (serial, mut at, Order::Start(start)) = orders[0] else {
                continue;
            };
            if let Some(turn) = turn {
                turn(p, at);
            }
            let free = self.slots.iter().position(Option::is_none);
            if let Some(g) = &mut self.guide {
                let Some(i) = free.filter(|_| self.order.len() < POOL) else {
                    continue;
                };
                let v = follow(g, i, p, orders, now, turn);
                self.slots[i] = Some((serial, v));
                self.order.push(i as u8);
                continue;
            }
            let mut v = Voice::new(p, &start);
            let pass = |v: &mut Voice, p: &mut Program, mut at: u64, to: u64| {
                let Some(turn) = turn else {
                    return v.pass(p, to.saturating_sub(at));
                };
                // What nobody hears of a long wait is estimated in one go.
                if to.saturating_sub(at) > played * 6 {
                    p.keep_over(at, to - played);
                    v.pass(p, to - played - at);
                    at = to - played;
                }
                while at < to && !v.done() {
                    let next = (at / STEP * STEP + STEP).min(to);
                    turn(p, at);
                    v.pass(p, next - at);
                    at = next;
                }
            };
            for (_, next, order) in &orders[1..] {
                pass(&mut v, p, at, *next);
                v.order(p, order);
                at = *next;
            }
            pass(&mut v, p, at, now);
            if let Some(i) = free.filter(|_| self.order.len() < POOL) {
                self.slots[i] = Some((serial, v));
                self.order.push(i as u8);
            }
        }
        if let Some(turn) = turn {
            turn(&mut self.program, now);
        }
        self.sweep();
    }
    /// Take on other settings of the same instrument. False if these voices
    /// cannot go on with them.
    pub fn tune(&mut self, program: &Program) -> bool {
        let same = self.program.follows(program);
        if same {
            *self.program = program.clone();
            if let Some(g) = &mut self.guide {
                g.tune(program);
            }
        }
        same
    }
    /// Go on under other settings of the same instrument. Voices that sound
    /// keep sounding, and the old settings are returned through `next`.
    pub fn swap(&mut self, next: &mut Host) -> bool {
        let same = self.program.follows(&next.program);
        if same {
            std::mem::swap(&mut self.program, &mut next.program);
            self.program.succeed(&mut next.program);
            if let (Some(own), Some(next)) = (&mut self.guide, &mut next.guide) {
                own.trade(next);
            }
        } else {
            std::mem::swap(self, next);
        }
        same
    }
}

/// Curves for a note as a sequence writes it.
pub fn curves(x: &Expression, glide: u64) -> Curves {
    let frames = glide.min(u32::MAX as u64) as u32;
    let line = |from: f32, to: f32| Curve {
        from,
        to,
        frames: if from == to { 0 } else { frames },
        path: None,
    };
    let tuning = x.cents as f32 / 100.;
    let mut out = [
        line(tuning, tuning + x.slide as f32 / 100.),
        line(0., x.touch as f32 / 100.),
        line(x.timbre as f32 / 100., x.timbre as f32 / 100.),
        line(1., 1. + x.pressure as f32 / 100.),
        line(x.pan as f32 / 100., x.pan as f32 / 100.),
    ];
    if x.curves.is_empty() {
        return out;
    }
    if x.curves.line(Lane::Pressure).is_some() {
        out[Lane::Gain as usize] = Curve::flat(1.);
    }
    for lane in Lane::ALL {
        if let Some(l) = x.curves.line(lane) {
            out[lane as usize] = Curve {
                from: lane.plain(l.at(0.)),
                to: lane.plain(l.at(1.)),
                frames: frames.max(1),
                path: Some((lane, l)),
            };
        }
    }
    out
}
