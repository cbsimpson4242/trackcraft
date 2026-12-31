// SPDX-License-Identifier: GPL-3.0-or-later
//! Curves that a note or an audio event carries along, each of which moves one
//! setting of its own track while that note or event sounds.
//!
//! A `Trace` is one such curve: the setting by the address that automation
//! uses, points over time, and how far they reach. Time is in beats, so that it
//! stretches with the tempo, or in seconds. Halfway up nothing moves, and the
//! ends are the amount down and up, as a share of the setting's range. A curve
//! that is shorter than what carries it holds its last value or starts over.
//!
//! Equal sets of curves are one block of memory that lives as long as the
//! program, and a `Carry` is a reference to it. So notes stay plain values, and
//! the audio thread copies them without the heap.
//!
//! **Cuts.** A note or event that was cut, or that is joined on its way, goes on
//! in its curves: a `Carry` knows how far behind their start it is.
//!
//! **Turned around.** Where the sound of an event is played backwards, so are its
//! curves: what they reached at its end comes first.
//!
//! What the engine does with this is in `audio/modulation/carried.rs`.
#![allow(dead_code)] // Classic plays the curves but has no page for them.
use super::{sequence::PPQ, tempo::QUARTER, *};
use crate::audio::automation::{self, Param, Point, Shape};
use std::{
    cmp::Ordering,
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, Ordering::Relaxed},
        Mutex, OnceLock,
    },
};

/// Most curves of one note or event, and most points of one of them.
pub const MAX_TRACES: usize = 8;
pub const MAX_POINTS: usize = 512;
/// Most settings that the notes and events of one track move together.
pub const MAX_SETTINGS: usize = 64;
/// Longest curve, in ticks or frames.
pub const MAX_LEN: u64 = 1 << 31;

/// Why several events cannot become one piece of sound.
pub const STUCK: &str = "These carry different curves for the track. Remove their event curves first";

/// One curve for one setting.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Trace {
    pub to: Param,
    /// What the setting was called last, for one that is gone.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// How far the top of the curve moves the setting, as a share of its range.
    /// The bottom moves it as far the other way.
    pub amount: f32,
    /// In ticks or frames from the attack.
    pub points: Vec<Point>,
    /// Where it holds or starts over, in the same unit.
    pub len: u64,
    /// Time is in frames instead of ticks.
    #[serde(default, skip_serializing_if = "off")]
    pub seconds: bool,
    #[serde(default, skip_serializing_if = "off")]
    pub loops: bool,
}
fn off(x: &bool) -> bool {
    !*x
}
/// How far something has come since its attack, on both clocks.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Place {
    pub beats: f64,
    pub frames: f64,
}
impl Trace {
    /// A curve that does nothing yet, over a beat or half a second.
    pub fn new(to: Param, label: String) -> Self {
        Self {
            to,
            label,
            amount: 0.5,
            points: vec![Point::new(0, 0.5, Shape::Linear)],
            len: PPQ as u64,
            seconds: false,
            loops: false,
        }
    }
    /// The place on its own clock.
    pub fn time(&self, p: Place) -> f64 {
        match self.seconds {
            true => p.frames,
            false => p.beats * PPQ as f64,
        }
    }
    /// What it adds to its setting there, as a share of the range.
    pub fn at(&self, p: Place) -> f32 {
        self.read(self.time(p))
    }
    /// The same for a time on its own clock.
    pub fn read(&self, t: f64) -> f32 {
        let (t, len) = (t.max(0.), self.len as f64);
        let t = match self.loops {
            // Clocks are sums, and may be a hair short of the end.
            true => (t + 1e-6) % len,
            false => t.min(len),
        };
        let v = automation::value_at(&self.points, t).unwrap_or(0.5);
        (v * 2. - 1.) * self.amount
    }
    /// The furthest it can go either way, wherever its points are: these may
    /// move while the engine plays, which gets ready for this much.
    pub fn reach(&self) -> f32 {
        self.amount.abs()
    }
    /// What it does between two of its times, from the later one back. A curve
    /// that starts over still does, in rounds as long as they were.
    fn turned(&self, from: u64, len: u64) -> Result<Self> {
        let mut points = self.points.clone();
        let end = from + len.max(1);
        let span = match self.loops {
            false => (from, end),
            true => {
                // The round that ends there, out of two after each other.
                let round = automation::within(&points, (0, self.len));
                points = round.clone();
                points.extend(round.iter().map(|p| Point {
                    at: p.at + self.len,
                    ..*p
                }));
                automation::unmet(&mut points);
                let first = end % self.len;
                (first, first + self.len)
            }
        };
        let points = automation::within(&points, span);
        let points = automation::turned(&points, |at| span.1 - at);
        ensure!(
            points.len() <= MAX_POINTS,
            "An event curve has too many points to be turned around"
        );
        Ok(Self {
            points,
            len: (span.1 - span.0).min(MAX_LEN),
            ..self.clone()
        })
    }
    pub fn valid(&self) -> bool {
        let curve = [automation::Curve {
            param: self.to.clone(),
            label: self.label.clone(),
            points: vec![],
        }];
        (-1. ..=1.).contains(&self.amount)
            && self.to.layer().is_none()
            && (1..=MAX_LEN).contains(&self.len)
            && (1..=MAX_POINTS).contains(&self.points.len())
            && automation::valid(&curve)
            && automation::valid_points(self.len, &self.points)
            // Many voices read it at once, each at a time of its own.
            && !automation::dice::diced(&self.points)
    }
}

/// The curves of a note or event.
#[derive(Debug)]
pub struct Set {
    pub traces: Vec<Trace>,
    /// Further attacks of something that repeats go on in the curves, and do
    /// not start them over.
    pub steady: bool,
    /// The number of the setting of each, for quick comparisons.
    marks: Vec<u32>,
    /// What is stored, which is what tells sets apart and orders them.
    text: String,
}
/// Everything that was ever interned.
#[derive(Default)]
struct Store {
    sets: HashMap<String, &'static Set>,
    params: Vec<Param>,
}
fn store() -> std::sync::MutexGuard<'static, Store> {
    static ALL: OnceLock<Mutex<Store>> = OnceLock::new();
    let all = ALL.get_or_init(Default::default);
    all.lock().unwrap_or_else(|e| e.into_inner())
}
/// Whether anything was interned, so that projects without curves are not
/// searched for any.
static USED: AtomicBool = AtomicBool::new(false);
impl Store {
    fn mark(&mut self, p: &Param) -> u32 {
        let at = self.params.iter().position(|x| x == p);
        at.unwrap_or_else(|| {
            self.params.push(p.clone());
            self.params.len() - 1
        }) as u32
    }
}
/// The number of a setting, if any curve was ever for it.
pub fn mark(p: &Param) -> Option<u32> {
    let all = store();
    let at = all.params.iter().position(|x| x == p);
    at.map(|i| i as u32)
}

/// The curves that something carries, and how far behind their start it begins.
#[derive(Clone, Copy, Default, Serialize, Deserialize)]
#[serde(try_from = "Stored", into = "Stored")]
pub struct Carry {
    set: Option<&'static Set>,
    /// Parts of a quarter, see `QUARTER`, and frames.
    beats: u64,
    frames: u64,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    traces: Vec<Trace>,
    #[serde(default, skip_serializing_if = "off")]
    steady: bool,
    /// Beats, in parts of a quarter, and frames.
    #[serde(default, skip_serializing_if = "start")]
    from: [u64; 2],
}
fn start(x: &[u64; 2]) -> bool {
    *x == [0; 2]
}
impl TryFrom<Stored> for Carry {
    type Error = anyhow::Error;
    fn try_from(s: Stored) -> Result<Self> {
        const FAR: u64 = MAX_LEN * QUARTER / PPQ as u64;
        ensure!(s.from[0] <= FAR && s.from[1] <= MAX_FRAMES, "Bad curve of a note");
        Ok(Self::new(s.traces, s.steady)?.later(s.from[0], s.from[1]))
    }
}
impl From<Carry> for Stored {
    fn from(c: Carry) -> Self {
        Self {
            traces: c.traces().to_vec(),
            steady: c.steady(),
            from: [c.beats, c.frames],
        }
    }
}
impl std::fmt::Debug for Carry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = self.set.map_or("", |s| &s.text);
        write!(f, "Carry({text} from {} {})", self.beats, self.frames)
    }
}
impl PartialEq for Carry {
    fn eq(&self, other: &Self) -> bool {
        // Equal sets are the same memory.
        let same = match (self.set, other.set) {
            (Some(a), Some(b)) => std::ptr::eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        same && (self.beats, self.frames) == (other.beats, other.frames)
    }
}
impl Eq for Carry {}
impl PartialOrd for Carry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Carry {
    fn cmp(&self, other: &Self) -> Ordering {
        if self == other {
            return Ordering::Equal;
        }
        let key = |c: &Self| (c.set.map(|s| &s.text), c.beats, c.frames);
        key(self).cmp(&key(other))
    }
}
impl Carry {
    /// Refuses what cannot be kept. Without curves it is nothing at all.
    pub fn new(traces: Vec<Trace>, steady: bool) -> Result<Self> {
        if traces.is_empty() {
            return Ok(Self::default());
        }
        ensure!(
            traces.len() <= MAX_TRACES,
            "A note or event carries up to {MAX_TRACES} curves"
        );
        let twice = |i: usize| traces[..i].iter().any(|x| x.to == traces[i].to);
        ensure!(
            (0..traces.len()).all(|i| traces[i].valid() && !twice(i)),
            "Bad curve of a note"
        );
        let stored = Stored {
            traces,
            steady,
            from: [0; 2],
        };
        let text = serde_json::to_string(&stored)?;
        let mut all = store();
        let set = match all.sets.get(&text) {
            Some(old) => *old,
            None => {
                let marks = stored.traces.iter().map(|t| all.mark(&t.to)).collect();
                let new: &'static Set = Box::leak(Box::new(Set {
                    traces: stored.traces,
                    steady,
                    marks,
                    text: text.clone(),
                }));
                all.sets.insert(text, new);
                USED.store(true, Relaxed);
                new
            }
        };
        Ok(Self {
            set: Some(set),
            ..Self::default()
        })
    }
    pub fn is_empty(&self) -> bool {
        self.set.is_none()
    }
    pub fn traces(&self) -> &'static [Trace] {
        self.set.map_or(&[], |s| &s.traces)
    }
    /// The numbers of their settings, see `mark`.
    pub fn marks(&self) -> &'static [u32] {
        self.set.map_or(&[], |s| &s.marks)
    }
    /// Whether further attacks go on in the curves.
    pub fn steady(&self) -> bool {
        self.set.is_some_and(|s| s.steady)
    }
    /// The curve for a setting by its number.
    pub fn find(&self, mark: u32) -> Option<&'static Trace> {
        let set = self.set?;
        let at = set.marks.iter().position(|m| *m == mark)?;
        set.traces.get(at)
    }
    pub fn trace(&self, to: &Param) -> Option<&'static Trace> {
        self.traces().iter().find(|t| t.to == *to)
    }
    /// How far behind the start of the curves it begins.
    pub fn place(&self) -> Place {
        Place {
            beats: self.beats as f64 / QUARTER as f64,
            frames: self.frames as f64,
        }
    }
    /// The same, begun later by so many parts of a quarter and frames.
    pub fn later(mut self, beats: u64, frames: u64) -> Self {
        if self.set.is_some() {
            self.beats = self.beats.saturating_add(beats);
            self.frames = self.frames.saturating_add(frames);
        }
        self
    }
    /// The same after a number of ticks at a tempo.
    pub fn after(self, ticks: u32, bpm: Bpm) -> Self {
        let frames = ticks as f64 * bpm.beat() / PPQ as f64;
        self.later(ticks as u64 * (QUARTER / PPQ as u64), frames.round() as u64)
    }
    /// The same after so many frames at a tempo.
    pub fn past(self, frames: u64, bpm: Bpm) -> Self {
        let beats = frames as f64 / bpm.beat() * QUARTER as f64;
        self.later(beats.round() as u64, frames)
    }
    /// The same for something that is played backwards from now on and lasts so
    /// many parts of a quarter and frames.
    pub fn turned(self, beats: u64, frames: u64) -> Result<Self> {
        let ticks = |x: u64| {
            let unit = QUARTER / PPQ as u64;
            (x + unit / 2) / unit
        };
        let one = |t: &Trace| match t.seconds {
            true => t.turned(self.frames, frames),
            false => t.turned(ticks(self.beats), ticks(beats)),
        };
        let all = self.traces().iter().map(one).collect::<Result<Vec<_>>>()?;
        Self::new(all, self.steady())
    }
    /// The same but for what rounding does to its place.
    pub fn near(&self, other: &Self) -> bool {
        let set = |c: &Self| Self { set: c.set, ..Self::default() };
        set(self) == set(other)
            && self.beats.abs_diff(other.beats) <= QUARTER / PPQ as u64
            && self.frames.abs_diff(other.frames) <= 1
    }
    /// Other curves for the same note or event.
    pub fn with(self, traces: Vec<Trace>, steady: bool) -> Result<Self> {
        // Curves that are new to it begin with it.
        let new = Self::new(traces, steady)?;
        Ok(match self.is_empty() {
            true => new,
            false => new.later(self.beats, self.frames),
        })
    }
    /// The same with a curve added, or in the place of the one that its setting
    /// had.
    pub fn put(self, t: Trace) -> Result<Self> {
        let mut all = self.traces().to_vec();
        match all.iter_mut().find(|x| x.to == t.to) {
            Some(old) => *old = t,
            None => all.push(t),
        }
        self.with(all, self.steady())
    }
    pub fn without(self, to: &Param) -> Self {
        let mut all = self.traces().to_vec();
        all.retain(|t| t.to != *to);
        self.with(all, self.steady()).unwrap_or(self)
    }
    /// With other names for its settings. Curves that `f` says no to go.
    fn renamed(self, f: &impl Fn(&mut Param) -> bool) -> Self {
        let mut all = self.traces().to_vec();
        all.retain_mut(|t| f(&mut t.to));
        if all == self.traces() {
            return self;
        }
        self.with(all, self.steady()).unwrap_or(self)
    }
}

/// One change to what any number of notes or events carry.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// This curve, in the place of the one that its setting had.
    Put(Trace),
    /// No curve for this setting.
    Drop(Param),
    /// Whether further attacks go on in the curves.
    Steady(bool),
    /// All curves of another one.
    All(Carry),
}
impl Change {
    /// Settings that it brings.
    pub fn brings(&self) -> Carry {
        match self {
            Self::Put(t) => Carry::new(vec![t.clone()], false).unwrap_or_default(),
            Self::All(c) => *c,
            _ => Carry::default(),
        }
    }
    pub fn on(&self, c: Carry) -> Result<Carry> {
        match self {
            Self::Put(t) => c.put(t.clone()),
            Self::Drop(to) => Ok(c.without(to)),
            Self::Steady(on) => c.with(c.traces().to_vec(), *on),
            Self::All(from) => c.with(from.traces().to_vec(), from.steady()),
        }
    }
}

// ------------------------------------------------------------------- tracks

impl Lane {
    /// What the notes and events of a track carry, with neighbours that carry
    /// the same told once.
    pub fn carries(&self) -> impl Iterator<Item = Carry> + '_ {
        let on = USED.load(Relaxed);
        let notes = self.sequence.iter().filter(move |_| on);
        let notes = notes.flat_map(|s| &s.notes).map(|n| n.expression.carry);
        let clips = self.all_clips().filter(move |_| on);
        let events = clips.flat_map(|c| c.carrying().iter().map(Clip::carry));
        let mut last = std::ptr::null();
        notes.chain(events).filter(move |c| {
            c.set.is_some_and(|s| !std::ptr::eq(std::mem::replace(&mut last, s), s))
        })
    }
    /// Every setting that those curves are for, in the order they are found.
    pub fn carried(&self) -> Vec<&'static Param> {
        let mut out: Vec<&'static Param> = vec![];
        let mut known: Vec<*const Set> = vec![];
        for c in self.carries() {
            let Some(set) = c.set else { continue };
            if known.contains(&(set as *const _)) {
                continue;
            }
            known.push(set);
            for t in &set.traces {
                if !out.contains(&&t.to) {
                    out.push(&t.to);
                }
            }
        }
        out
    }
    /// Change what the curves of notes and events call their settings. Those
    /// that `f` says no to go.
    pub fn rename_carried(&mut self, f: impl Fn(&mut Param) -> bool) {
        self.turn_carried(&mut |c| c.renamed(&f));
    }
    /// The same in a container: what is called `id` around it leads into one of
    /// its chains, and `inner` is what its notes and events carry there now.
    pub(super) fn unlead_carried(&mut self, id: u16, inner: Vec<Carry>) {
        let way = rig::Way::new(&[id]);
        let mine = |p: &Param| matches!(p, Param::Within { cell, .. } if *cell == id);
        let mut count = 0;
        self.each_carry(true, &mut |_| count += 1);
        // Notes and events come from around the chain, so that nothing done in
        // it makes others of them.
        if count != inner.len() || self.carries().next().is_none() {
            return;
        }
        let mut inner = inner.into_iter();
        self.each_carry(true, &mut |c| {
            let new = inner.next().unwrap_or_default();
            let led = |t: &Trace| {
                t.to.past(way).map(|to| Trace {
                    to: to.into_owned(),
                    ..t.clone()
                })
            };
            let old: Vec<Trace> = c.traces().iter().filter_map(led).collect();
            if old == new.traces() {
                return;
            }
            let mut new: Vec<Trace> = new.traces().to_vec();
            new.iter_mut().for_each(|t| t.to = t.to.clone().under(way));
            let mut all = c.traces().to_vec();
            // Those that were there keep their places.
            all.retain_mut(|t| !mine(&t.to) || {
                let at = new.iter().position(|x| x.to == t.to);
                at.map(|i| *t = new.remove(i)).is_some()
            });
            all.extend(new);
            *c = c.with(all, c.steady()).unwrap_or(*c);
        });
    }
    /// What every note and event carries, in one order, those without curves
    /// among them.
    pub(super) fn all_carried(&mut self) -> Vec<Carry> {
        let mut out = vec![];
        self.each_carry(true, &mut |c| out.push(*c));
        out
    }
    pub(crate) fn turn_carried(&mut self, f: &mut dyn FnMut(Carry) -> Carry) {
        // Neighbours often carry the same, and names cost a search.
        let mut last: Option<(Carry, Carry)> = None;
        if self.carries().next().is_none() {
            return;
        }
        self.each_carry(false, &mut |c| {
            if c.is_empty() {
                return;
            }
            let plain = Carry { set: c.set, ..Carry::default() };
            let new = match last {
                Some((old, new)) if old == plain => new,
                _ => f(plain),
            };
            last = Some((plain, new));
            *c = new.later(c.beats, c.frames);
        });
    }
    /// Every note and event, or only clips in which some event has curves.
    fn each_carry(&mut self, all: bool, f: &mut dyn FnMut(&mut Carry)) {
        for n in self.sequence.iter_mut().flat_map(|s| &mut s.notes) {
            f(&mut n.expression.carry);
        }
        let slots = self.slots.iter_mut().flatten().flatten();
        for c in self.clips.iter_mut().chain(slots) {
            let Some(r) = c.reel.as_mut().filter(|r| all || r.carrying()) else {
                continue;
            };
            let mut events = r.list().to_vec();
            let mut new = false;
            for e in &mut events {
                let old = e.carry();
                let mut c = old;
                f(&mut c);
                new |= c != old;
                e.set_carry(c);
            }
            if new {
                r.set(events::List::new(events));
            }
        }
    }
}
impl Track {
    /// Frames that a note sounds after its key, as the track's own instrument is
    /// set. Nothing where something else plays the notes.
    pub(crate) fn rings_on(&self) -> u64 {
        fn rings(l: &Lane, bank: &bank::Bank) -> u64 {
            // The chains of a container ring as long as the longest of them.
            let cells = l.rig.iter().filter(|r| r.plays()).flat_map(|r| &r.cells);
            let cells = cells.filter(|c| c.plays()).map(|c| rings(&c.lane, bank));
            let cells = cells.max().unwrap_or(0);
            let hosted = l.plugin.as_ref().is_some_and(|p| p.instrument()) && !l.bypass;
            let other = hosted || l.modular.active() || l.midi.output.is_some();
            if other || l.hollow() || l.rigged().is_some() {
                return cells;
            }
            let ring = l.sequence.as_ref().map(|q| q.ring(l.voice, bank));
            ring.and_then(Result::ok).map_or(0, |r| r.0).max(cells)
        }
        rings(&self.lane, &self.bank)
    }
}
impl Clip {
    /// What an event carries.
    pub fn carry(&self) -> Carry {
        self.tag.as_ref().map_or(Carry::default(), |t| t.carry)
    }
    pub fn set_carry(&mut self, c: Carry) {
        if c != self.carry() {
            self.tag_mut().carry = c;
        }
    }
    /// The events of a clip, if any of them carries curves.
    pub fn carrying(&self) -> &[Clip] {
        let reel = self.reel.as_ref().filter(|r| r.carrying());
        reel.map_or(&[], |r| r.list())
    }
}
impl Session {
    /// Let the devices and zones that new curves of a track name keep their
    /// numbers. That has to come before the track has the curves, since what
    /// they name counts as taken from then on.
    pub fn settle_carried(&mut self, track: usize, new: impl IntoIterator<Item = Carry>) {
        let mut all: Vec<&'static Param> = vec![];
        let mut last = Carry::default();
        for c in new {
            if c == last {
                continue;
            }
            last = c;
            all.extend(c.traces().iter().map(|t| &t.to).filter(|p| !all.contains(p)).collect::<Vec<_>>());
        }
        if all.is_empty() {
            return;
        }
        let known = self.tracks.get(track).map_or(vec![], |t| t.lane.carried());
        for p in all.into_iter().filter(|p| !known.contains(p)) {
            automation::settle(self, automation::Owner::Track(track), p);
        }
    }
    /// Refuse more settings than the engine follows.
    pub fn check_carried(&self, track: usize) -> Result<()> {
        let count = self.tracks.get(track).map_or(0, |t| t.lane.carried().len());
        ensure!(
            count <= MAX_SETTINGS,
            "Notes and events of a track move up to {MAX_SETTINGS} settings"
        );
        Ok(())
    }
    /// Whether any note or event carries a curve.
    pub(super) fn has_carried(&self) -> bool {
        let mut all = self.tracks.iter().flat_map(|t| t.lane.carries());
        all.next().is_some()
    }
}

#[cfg(test)]
#[path = "carried_tests.rs"]
mod tests;
