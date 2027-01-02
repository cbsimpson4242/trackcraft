// SPDX-License-Identifier: GPL-3.0-or-later
//! Devices in the loop of a delay that keep the repeats on time. Those in the
//! loop of a reverb are in `rooms.rs`, which takes the same halves from here.
//!
//! What stands in the place called Feedback is met by every repeat once more.
//! Devices need time, and plug-ins, receivers and hardware work on whole
//! blocks. So a delay goes over its frames twice. First it reads what goes
//! round, as much sooner as the devices take, and hands all of it to them at
//! once. Then it writes what came back to the tape, and only then reads what is
//! heard, at the very time that is set. The first repeat is therefore the same
//! to the bit as without anything in the loop, and the later ones are as far
//! apart as the delay says.
//!
//! That works for as long as a round takes longer than the devices and the
//! frames that they are given at once. A shorter one is held at the least that
//! is possible, and the page of the device says so.
//!
//! A limiter behind the devices holds the loop at 0 dBFS, whatever they add.
//! Below that it changes nothing.
//!
//! Projects of older builds keep a loop that is late by what its devices take
//! and has no limiter: a file with devices in the loop that does not mention the
//! setting "In time" has it switched off.
use super::*;

pub(super) const TIMELY: Spec = lin("In time", 0., 1., 1., Switch).fixed().later();
/// How many frames more than those that are worked out at once the tape has to
/// be read behind its end, as a place between two frames is made from six.
const SPARE: usize = 4;
/// What a loop is held to.
pub const CEILING: f32 = 1.;

/// Which of its places is in the loop of a device, for one that has a loop.
pub fn place(kind: Kind) -> Option<usize> {
    kind.slots().iter().position(|s| matches!(*s, "Feedback" | "Loop"))
}
/// Whether this is a delay with a loop that devices can stand in.
pub fn loops(kind: Kind) -> bool {
    timely(kind).is_some()
}
/// Whether this is a reverb with such a loop; see `rooms.rs`.
pub fn roams(kind: Kind) -> bool {
    place(kind).is_some() && !loops(kind)
}
/// What stands in its loop.
fn inside(kind: Kind, chains: &[Vec<Module>]) -> &[Module] {
    place(kind).and_then(|n| chains.get(n)).map_or(&[], |c| c)
}
/// Where the setting stands. Reverbs had nothing in their loops before it came,
/// so they have none and always keep their time.
pub(super) fn timely(kind: Kind) -> Option<usize> {
    let specs = kind.specs();
    let last = specs.len().checked_sub(1)?;
    (specs[last] == TIMELY).then_some(last)
}
/// What it is if a file does not say.
pub(super) fn unsaid(kind: Kind, chains: &[Vec<Module>]) -> Option<(usize, f32)> {
    let used = !inside(kind, chains).is_empty();
    timely(kind).map(|at| (at, f32::from(!used)))
}
/// The same by name, for presets. They have what is inside elsewhere.
pub fn unsaid_name(kind: Kind, used: bool) -> Option<(&'static str, f32)> {
    (used && loops(kind)).then_some((TIMELY.name, 0.))
}
impl Module {
    /// Whether this is the setting "In time" and there is nothing to keep in it.
    pub(super) fn rests_in_time(&self, n: usize) -> bool {
        let empty = || !inside(self.kind, &self.chains).iter().any(|m| m.on && !m.off);
        timely(self.kind) == Some(n) && empty()
    }
    /// A loop that has nothing in it any more is as it was from the start.
    pub(super) fn rest_loop(&mut self) {
        if inside(self.kind, &self.chains).is_empty() {
            if let Some(v) = timely(self.kind).and_then(|at| self.params.get_mut(at)) {
                *v = 1.;
            }
        }
    }
    /// The devices in its loop, if there are any and it keeps its time.
    fn in_time(&self) -> bool {
        timely(self.kind).is_none_or(|at| self.params.get(at).is_some_and(|v| *v >= 0.5))
    }
    /// The loop has a limiter at its end.
    pub fn held(&self) -> bool {
        in_halves(self).is_some()
    }
    /// The shortest round that the devices in its loop allow, in milliseconds.
    /// None without any, and none for the loops of older projects.
    pub fn least_round(&self, rate: Rate) -> Option<f64> {
        let trip = Trip::of(self, rate)?;
        Some(trip.least() as f64 * 1000. / rate.f64())
    }
    /// That, if one of the times that are set is shorter.
    pub fn too_short(&self, bpm: f64, rate: Rate) -> Option<f64> {
        if !loops(self.kind) {
            return None;
        }
        let least = self.least_round(rate)?;
        let times = echoes::times(self.kind, &self.params, bpm);
        let mut round = times.into_iter().enumerate();
        // What is set in milliseconds may be off by its last bit.
        round
            .any(|(i, ms)| echoes::late::turns(self.kind, &self.params, i) && ms < least - 1e-3)
            .then_some(least)
    }
    /// The times of a delay in milliseconds as they are kept to.
    pub(super) fn rounds(&self, bpm: f64, rate: Rate) -> Vec<f64> {
        let mut times = echoes::times(self.kind, &self.params, bpm);
        if let Some(least) = self.least_round(rate) {
            for (i, ms) in times.iter_mut().enumerate() {
                if echoes::late::turns(self.kind, &self.params, i) {
                    *ms = ms.max(least);
                }
            }
        }
        times
    }
}

/// Whether the loop is gone through in two halves, and then whether a device in
/// it works on whole blocks.
fn in_halves(m: &Module) -> Option<bool> {
    let mut on = inside(m.kind, &m.chains).iter().filter(|m| m.on).peekable();
    on.peek()?;
    let blocks = on.any(Module::hosts);
    (blocks || m.in_time()).then_some(blocks)
}
/// How a loop with devices in it goes round.
#[derive(Clone, Copy, Debug)]
pub(super) struct Trip {
    /// Frames that the devices take.
    pub early: usize,
    /// Frames that they are given at once.
    pub room: usize,
    pub rate: Rate,
}
impl Trip {
    /// None if there is nothing in the loop, or if it is one of an older build.
    pub fn of(m: &Module, rate: Rate) -> Option<Self> {
        let blocks = in_halves(m)?;
        let chain = Some(inside(m.kind, &m.chains)).filter(|_| m.in_time());
        Some(Self {
            early: chain.map_or(0, |c| latency(c, rate)),
            room: if blocks { crate::audio::BLOCK } else { TICK },
            rate,
        })
    }
    /// How far behind its end the tape is read at least.
    pub fn nearest(&self) -> usize {
        self.room + SPARE
    }
    /// The shortest round.
    pub fn least(&self) -> usize {
        self.early + self.nearest()
    }
}
/// Latency ahead of the first device in chain `n` of a module, itself `lag`
/// frames late. What goes round in a loop is that much ahead of its time as the
/// devices take, as far as anything can be.
pub(super) fn lag(m: &Module, n: usize, lag: usize, rate: Rate) -> usize {
    match Trip::of(m, rate).filter(|_| place(m.kind) == Some(n)) {
        Some(trip) => lag.saturating_sub(trip.early),
        None => lag,
    }
}

/// A delay or reverb whose loop is gone through in two halves.
pub(super) trait Trips {
    /// What comes in for the frames of one tick, or of a part of it. They stay
    /// as they are until `give`.
    fn send(&mut self, p: &Ramp, buf: &[f32]);
    /// All that goes round since the last `give`, for the devices in the loop.
    fn under_way(&mut self) -> &mut [f32];
    /// What is heard of all these frames.
    fn give(&mut self, buf: &mut [f32]);
}

/// One call of `send`.
#[derive(Clone, Copy)]
pub(super) struct Take {
    pub at: usize,
    pub from: usize,
    pub frames: usize,
    /// The tick that began with it.
    pub tick: Option<Tick>,
}
/// What `give` has to know of the calls before it.
pub(super) struct Takes {
    list: Vec<Take>,
    /// Settings at both ends of the tick, for each of them.
    values: Box<[f32]>,
    width: usize,
    next: Option<Tick>,
    rate: Rate,
    /// Frames that are under way, and room for them.
    pub count: usize,
    pub pcm: Box<[f32]>,
}
impl Takes {
    pub fn new(kind: Kind, trip: Trip) -> Self {
        let (most, width) = (trip.room / TICK + 2, kind.specs().len());
        Self {
            list: Vec::with_capacity(most),
            values: vec![0.; most * 2 * width].into(),
            width,
            next: None,
            rate: trip.rate,
            count: 0,
            pcm: vec![0.; trip.room * 2].into(),
        }
    }
    pub fn tick(&mut self, t: &Tick) {
        self.next = Some(*t);
    }
    pub fn begin(&mut self, p: &Ramp, frames: usize) {
        let k = self.list.len();
        let values = self.values[k * 2 * self.width..][..2 * self.width].split_at_mut(self.width);
        values.0.copy_from_slice(p.from);
        values.1.copy_from_slice(p.to);
        self.list.push(Take {
            at: p.at,
            from: self.count,
            frames,
            tick: self.next.take(),
        });
        self.count += frames;
    }
    pub fn all(&self) -> impl Iterator<Item = (Take, Ramp<'_>)> {
        let values = self.values.chunks_exact(2 * self.width);
        self.list.iter().zip(values).map(|(take, v)| {
            let (from, to) = v.split_at(self.width);
            let ramp = Ramp {
                from,
                to,
                at: take.at,
                rate: self.rate,
            };
            (*take, ramp)
        })
    }
    pub fn clear(&mut self) {
        self.list.clear();
        self.count = 0;
    }
}

/// The limiter at the end of a loop. It works at once and lets go slowly.
pub(super) struct Hold {
    level: f32,
    keep: f32,
}
impl Hold {
    pub fn new(rate: Rate) -> Self {
        Self {
            level: 0.,
            keep: 1. - rate.ease(1.4e-4),
        }
    }
    #[inline]
    pub fn run(&mut self, x: [f32; 2]) -> [f32; 2] {
        // A plug-in may give anything back, and here it would stay.
        let x = x.map(|x| if x.is_finite() { x } else { 0. });
        let peak = x[0].abs().max(x[1].abs());
        self.level = flush(peak.max(self.level * self.keep));
        if self.level <= CEILING {
            return x;
        }
        x.map(|x| x * (CEILING / self.level))
    }
}
