// SPDX-License-Identifier: GPL-3.0-or-later
//! The instrument collection.
//!
//! Every instrument is a list of parameters with stable ids and a kind of
//! voice. The rest is shared. [`Allocator`] turns note events into orders for
//! voices: it steals, chokes, glides and lets notes ring. A [`Voice`] follows
//! its orders and nothing else, so it sounds the same wherever it plays:
//!
//! * [`Host`] plays voices from live events, in the audio callback or in the
//!   mixing thread. It frees and allocates nothing after it is built.
//! * [`Score`] knows all events beforehand. It renders voices on several
//!   threads, and only those that an edit has changed.
//!
//! Everything runs at 48 kHz. A voice looks at slow changes every
//! [`dsp::TICK`] frames of its own life, and starts and ends on any frame, so
//! the size of a block changes nothing.
use super::automation::{self, Place};
use crate::session::{self, control::Book, sequence::Sequence, tempo, Bpm, Section, RATE};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    ops::Deref,
    sync::{Arc, OnceLock},
};

mod analog;
mod bins;
mod character;
mod classic;
mod drums;
pub mod dsp;
mod groups;
pub mod motion;
mod operators;
mod organ;
mod params;
mod partials;
mod parts;
pub mod percussion;
pub mod pictures;
mod presets;
mod sampler;
mod score;
mod single;
mod voices;
pub mod zones;
pub use drums::{
    knob_at, place as pad_place, ACCENT, ENGINES, KNOBS, MODEL, MUTE, PADS, PAD_SIZE, SAMPLE, SOLO,
};
pub use groups::COUNT as GROUP_COUNT;
pub use motion::Way;
pub use params::{Group, Layout, Param, Unit};
pub use parts::Pick;
pub use presets::factory;
pub use sampler::{key_of, Own, Zone, CHOKES, MAX_MARKS, MAX_ZONES, TURNS, UNCHOKED};
pub use score::Score;
pub use voices::{still, Act, Curve, Curves, Event, Host, Lane, Shape, LAST, MAX_VOICES};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Polysynth,
    Fm,
    Wavetable,
    Phase,
    Organ,
    Sampler,
    Drums,
    /// One drum on every key.
    Drum,
}
impl Kind {
    pub const ALL: [Self; 8] = [
        Self::Polysynth,
        Self::Fm,
        Self::Wavetable,
        Self::Phase,
        Self::Organ,
        Self::Sampler,
        Self::Drums,
        Self::Drum,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Polysynth => "Polysynth",
            Self::Fm => "FM synth",
            Self::Wavetable => "Wavetable",
            Self::Phase => "Phase synth",
            Self::Organ => "Organ",
            Self::Sampler => "Multi sampler",
            Self::Drums => "Drum machine",
            Self::Drum => "Drum voice",
        }
    }
    /// Every parameter in order. The order may grow; ids stay.
    pub fn layout(self) -> &'static Layout {
        static ALL: [OnceLock<Layout>; 8] = [const { OnceLock::new() }; 8];
        ALL[self as usize].get_or_init(|| match self {
            Self::Polysynth => Layout::new(analog::POLYSYNTH),
            Self::Wavetable => Layout::new(analog::WAVETABLE),
            Self::Fm => Layout::new(operators::FM),
            Self::Phase => Layout::new(operators::PHASE),
            Self::Organ => Layout::new(organ::GROUPS),
            Self::Sampler => Layout::new(sampler::GROUPS),
            Self::Drums => drums::layout(),
            Self::Drum => Layout::new(single::GROUPS),
        })
    }
    /// Whether a setting came after the others. Files that count the settings
    /// of a device have it at the end, so that older files stay readable.
    pub fn added(self, id: &str) -> bool {
        let layout = self.layout();
        match self {
            Self::Drums => layout
                .find(id)
                .and_then(drums::spot)
                .is_some_and(|(_, i)| i >= drums::FIRST),
            Self::Sampler => {
                let first = &layout.groups()[..sampler::FIRST];
                let group = id.split('.').next().unwrap_or_default();
                !first.iter().any(|g| g.prefix == group)
            }
            _ => false,
        }
    }
}

/// One pad of the drum machine, apart from its parameters.
/// The pad of the drum machine a parameter belongs to, and its position there.
pub fn pad_at(kind: Kind, i: usize) -> Option<(usize, usize)> {
    drums::spot(i).filter(|_| kind == Kind::Drums)
}
/// Where a moving setting acts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Spot {
    /// By position in the layout.
    Value(usize),
    /// In a zone of the sampler, by position.
    Zone(usize, Place),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pad {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Position of its sample in the track's bank.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample: Option<u16>,
    /// Deactivated: no note begins a voice of it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub off: bool,
}

/// An instrument with its settings, as a project keeps it. Samples are kept
/// beside the track and named here by position.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Stored", into = "Stored")]
pub struct Patch {
    pub kind: Kind,
    pub name: String,
    values: Vec<f32>,
    pub zones: Vec<Zone>,
    pub pads: Vec<Pad>,
    /// Pages of remote controls, where they are not the usual ones.
    pub remotes: Book,
}
/// Only values that differ from their defaults are written, by id.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    kind: Kind,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    name: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    values: BTreeMap<String, f32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    zones: Vec<Zone>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pads: Vec<Pad>,
    #[serde(default, skip_serializing_if = "Book::is_empty")]
    remotes: Book,
}
impl From<Patch> for Stored {
    fn from(p: Patch) -> Self {
        let layout = p.kind.layout();
        let values = (0..layout.len())
            .filter(|&i| p.values[i] != layout.param(i).default)
            .map(|i| (layout.id(i), p.values[i]))
            .collect();
        Self {
            kind: p.kind,
            name: p.name,
            values,
            zones: p.zones,
            pads: p.pads,
            remotes: p.remotes,
        }
    }
}
impl TryFrom<Stored> for Patch {
    type Error = anyhow::Error;
    fn try_from(s: Stored) -> Result<Self> {
        let mut p = Self::new(s.kind);
        for (id, value) in s.values {
            let i = s.kind.layout().find(&id);
            let i = i.with_context(|| format!("Unknown instrument parameter {id}"))?;
            ensure!(
                s.kind.layout().param(i).holds(value),
                "Instrument parameter {id} is out of range"
            );
            p.values[i] = value;
        }
        (p.name, p.zones, p.pads) = (s.name, s.zones, s.pads);
        p.remotes = s.remotes;
        ensure!(
            p.remotes.valid()
                && p.name.chars().count() <= 80
                && p.zones.len() <= MAX_ZONES
                && p.zones.iter().all(Zone::valid)
                && p.pads.len() <= PADS
                && p.pads.iter().all(|x| x.name.chars().count() <= 80),
            "Bad instrument settings"
        );
        Ok(p)
    }
}
impl Patch {
    pub fn new(kind: Kind) -> Self {
        let layout = kind.layout();
        Self {
            kind,
            name: String::new(),
            values: (0..layout.len()).map(|i| layout.param(i).default).collect(),
            zones: vec![],
            pads: vec![],
            remotes: Book::default(),
        }
    }
    pub fn values(&self) -> &[f32] {
        &self.values
    }
    pub fn at(&self, i: usize) -> f32 {
        self.values.get(i).copied().unwrap_or(0.)
    }
    /// Keeps the value inside the range of the parameter.
    pub fn put(&mut self, i: usize, value: f32) {
        if let Some(x) = self.values.get_mut(i) {
            *x = self.kind.layout().param(i).fit(value);
        }
    }
    pub fn get(&self, id: &str) -> Option<f32> {
        self.kind.layout().find(id).map(|i| self.values[i])
    }
    /// False if there is no such parameter.
    pub fn set(&mut self, id: &str, value: f32) -> bool {
        let i = self.kind.layout().find(id);
        i.inspect(|&i| self.put(i, value)).is_some()
    }
    pub(crate) fn with(mut self, values: &[(&str, f32)]) -> Self {
        for (id, value) in values {
            assert!(self.set(id, *value), "{id}");
        }
        self
    }
    /// Semitones for a full wheel, for instruments that have a setting for it.
    pub fn bend_range(&self) -> Option<f32> {
        let layout = self.kind.layout();
        let mut all = 0..layout.len();
        let at = all.find(|&i| layout.param(i).name == "Bend range")?;
        Some(self.values[at])
    }
    pub fn pad(&self, i: usize) -> Pad {
        self.pads.get(i).cloned().unwrap_or_default()
    }
    pub fn pad_off(&self, i: usize) -> bool {
        self.pads.get(i).is_some_and(|p| p.off)
    }
    /// Deactivate a pad, or bring it back. What only the switch needed goes
    /// with it.
    pub fn rest_pad(&mut self, i: usize, off: bool) {
        self.pad_mut(i).off = off;
        let none = Pad::default();
        while !off && self.pads.last() == Some(&none) {
            self.pads.pop();
        }
    }
    pub fn pad_mut(&mut self, i: usize) -> &mut Pad {
        if self.pads.len() <= i {
            self.pads.resize(i + 1, Pad::default());
        }
        &mut self.pads[i]
    }
    /// The first key of the drum machine, which plays pad 1.
    pub fn base(&self) -> u8 {
        self.get("kit.base").unwrap_or(36.) as u8
    }
    /// The pad a key plays.
    pub fn pad_of(&self, key: u8) -> Option<usize> {
        let i = key.checked_sub(self.base())? as usize;
        (self.kind == Kind::Drums && i < PADS).then_some(i)
    }
    /// The drum voice on a pad, or zero.
    pub fn pad_model(&self, i: usize) -> usize {
        let i = pad_place(i.min(PADS - 1), MODEL);
        self.at(i) as usize % percussion::NAMES.len()
    }
    /// Knobs of the sound on a pad. It does not use those called `-`. The last
    /// two are only for drum voices.
    pub fn pad_knobs(&self, i: usize) -> [&'static str; 6] {
        if let model @ 1.. = self.pad_model(i) {
            return percussion::knobs(model);
        }
        let [a, b, c, d] = KNOBS[self.at(pad_place(i.min(PADS - 1), 0)) as usize % KNOBS.len()];
        [a, b, c, d, "-", "-"]
    }
    /// Put a drum voice on a pad with its knobs where they usually stand, or
    /// take it off again with zero.
    pub fn dress(&mut self, pad: usize, model: usize) {
        self.put(pad_place(pad, MODEL), model as f32);
        let m = &percussion::MODELS[model % percussion::MODELS.len()];
        self.put(pad_place(pad, 2), m.decay);
        for (i, k) in [3, 4, 5, 6, 14, 15].into_iter().zip(m.knobs) {
            self.put(pad_place(pad, i), k.1);
        }
    }
    /// The same for the drum voice instrument.
    pub fn dress_alone(&mut self, model: usize) {
        let m = &percussion::MODELS[model.clamp(1, percussion::MODELS.len() - 1)];
        self.set("hit.model", model.max(1) as f32 - 1.);
        self.set("hit.decay", m.decay);
        for (id, k) in ["a", "b", "c", "d", "e", "f"].into_iter().zip(m.knobs) {
            self.set(&format!("knob.{id}"), k.1);
        }
    }
    /// What a knob of the drum voice instrument is called, if it is one.
    pub fn knob_name(&self, i: usize) -> Option<&'static str> {
        let id = self.kind.layout().id(i);
        let letter = id
            .strip_prefix("knob.")
            .filter(|_| self.kind == Kind::Drum)?;
        let k = letter.bytes().next()?.checked_sub(b'a')? as usize;
        percussion::knobs(self.alone()).get(k).copied()
    }
    /// The model of the drum voice instrument.
    pub fn alone(&self) -> usize {
        self.get("hit.model").unwrap_or(0.) as usize + 1
    }
    /// What a pad is called: its own name, or what it plays. None if empty.
    pub fn pad_name(&self, i: usize) -> Option<String> {
        let engine = self.at(pad_place(i, 0)) as usize;
        let own = self.pads.get(i).map(|p| p.name.clone());
        let own = own.filter(|n| !n.is_empty());
        if let model @ 1.. = self.pad_model(i) {
            return Some(own.unwrap_or_else(|| percussion::NAMES[model].into()));
        }
        (engine > 0).then(|| own.unwrap_or_else(|| ENGINES[engine % ENGINES.len()].into()))
    }
    /// Samples that are used, for a check against the bank.
    fn samples(&self) -> impl Iterator<Item = u16> + '_ {
        let pads = self.pads.iter().filter_map(|p| p.sample);
        self.zones.iter().map(|z| z.sample).chain(pads)
    }
    /// Renumber samples without gaps, and return which ones are left.
    pub fn compact(&mut self) -> Vec<u16> {
        let mut used: Vec<u16> = self.samples().collect();
        used.sort_unstable();
        used.dedup();
        let place = |i: u16| used.binary_search(&i).unwrap_or(0) as u16;
        self.zones
            .iter_mut()
            .for_each(|z| z.sample = place(z.sample));
        let pads = self.pads.iter_mut().filter_map(|p| p.sample.as_mut());
        pads.for_each(|i| *i = place(*i));
        used
    }
    /// Whether this patch can play from sources of these lengths in frames.
    pub fn fits(&self, sources: &[u64]) -> bool {
        self.samples().all(|i| (i as usize) < sources.len())
            && self
                .zones
                .iter()
                .all(|z| z.end <= sources[z.sample as usize])
    }
}

/// Interleaved stereo frames of one sample, in memory or in its file.
#[derive(Clone)]
pub enum Wave {
    Memory(Arc<[f32]>),
    File(Arc<dyn Deref<Target = [f32]> + Send + Sync>),
}
impl Deref for Wave {
    type Target = [f32];
    fn deref(&self) -> &[f32] {
        match self {
            Self::Memory(x) => x,
            Self::File(x) => x,
        }
    }
}

/// Settings in the units that voices work with.
#[allow(clippy::large_enum_variant)]
#[derive(Clone)]
enum Set {
    Analog(analog::Set),
    Operators(operators::Set),
    Organ(organ::Set),
    Sampler(sampler::Set),
    Drums(Box<drums::Set>),
    Single(single::Set),
    Classic(Box<classic::Set>),
}
/// A patch made ready to play.
#[derive(Clone)]
pub struct Program {
    kind: Option<Kind>,
    values: Vec<f32>,
    /// Sets this track's random choices apart from other tracks.
    pub seed: u32,
    bpm: f32,
    pulse: Option<Pulse>,
    waves: Vec<Wave>,
    set: Set,
}
/// How the tempo runs under voices while it changes.
#[derive(Clone)]
struct Pulse {
    map: Arc<[Section]>,
    /// Where the clock of the voices begins on the timeline.
    place: i64,
}
impl Program {
    pub fn new(patch: &Patch, waves: Vec<Wave>, seed: u32, bpm: impl Into<Bpm>) -> Result<Self> {
        let frames: Vec<_> = waves.iter().map(|w| w.len() as u64 / 2).collect();
        ensure!(patch.fits(&frames), "Missing sample for this instrument");
        dsp::tables();
        let (values, bpm) = (patch.values.clone(), bpm.into().f32());
        let set = match patch.kind {
            Kind::Polysynth => Set::Analog(analog::Set::new(false)),
            Kind::Wavetable => Set::Analog(analog::Set::new(true)),
            Kind::Fm => Set::Operators(operators::Set::new(false)),
            Kind::Phase => Set::Operators(operators::Set::new(true)),
            Kind::Organ => Set::Organ(Default::default()),
            Kind::Sampler => Set::Sampler(sampler::Set::new(&patch.zones)),
            Kind::Drums => Set::Drums(Box::new(drums::Set::new(&patch.pads))),
            Kind::Drum => Set::Single(Default::default()),
        };
        let mut out = Self {
            kind: Some(patch.kind),
            values,
            seed,
            bpm,
            pulse: None,
            waves,
            set,
        };
        out.refresh();
        if let Set::Sampler(s) = &mut out.set {
            s.prepare();
        }
        Ok(out)
    }
    /// One of the three instruments that came before the collection.
    pub(crate) fn classic(seq: &Sequence, voice: session::Voice, source: Wave) -> Self {
        Self {
            kind: None,
            values: vec![],
            seed: 0,
            bpm: seq.bpm.f32(),
            pulse: None,
            waves: vec![source],
            set: Set::Classic(Box::new(classic::Set::new(seq, voice))),
        }
    }
    /// Follow a changing tempo. The clock of the voices begins at `place` on
    /// the timeline.
    pub(crate) fn pulse(&mut self, map: &Arc<[Section]>, place: i64) {
        let new = Some(Pulse {
            map: map.clone(),
            place,
        });
        if std::mem::replace(&mut self.pulse, new).is_none() {
            self.refresh();
        }
    }
    /// Go at another tempo from here on. Allocates nothing.
    pub(crate) fn paced(&mut self, bpm: f32) {
        if self.bpm != bpm {
            self.bpm = bpm;
            self.refresh();
        }
    }
    /// What keeps to beats goes at the mean tempo of this tick now, so that
    /// nothing is lost or gained on a ramp. Returns the frame up to which it
    /// does.
    pub(crate) fn keep(&mut self, clock: u64) -> Option<u64> {
        const TICK: i64 = dsp::TICK as i64;
        let p = self.pulse.as_ref()?;
        let frame = clock as i64 + p.place;
        let from = frame.div_euclid(TICK) * TICK;
        let beat = |at: i64| tempo::beat(&p.map, at as f64);
        let one = tempo::at(&p.map, from.max(0) as u64);
        let bpm = match one.steady() && (from + TICK) as u64 <= one.end {
            true => one.bpm.f64(),
            false => (beat(from + TICK) - beat(from)) * dsp::FS as f64 * 60. / TICK as f64,
        };
        self.paced(bpm as f32);
        Some(clock + (from + TICK - frame) as u64)
    }
    /// The same for a longer stretch that nobody hears, at its mean tempo.
    pub(crate) fn keep_over(&mut self, from: u64, to: u64) {
        let Some(p) = self.pulse.as_ref().filter(|_| from < to) else {
            return;
        };
        let beat = |clock: u64| tempo::beat(&p.map, (clock as i64 + p.place) as f64);
        let minutes = (to - from) as f64 / (dsp::FS as f64 * 60.);
        let bpm = (beat(to) - beat(from)) / minutes;
        self.paced(bpm as f32);
    }
    /// Quarter notes that have passed in the last `time` frames.
    pub(crate) fn beats(&self, clock: u64, time: u64) -> Option<f64> {
        let p = self.pulse.as_ref()?;
        let now = (clock as i64 + p.place) as f64;
        Some(tempo::beat(&p.map, now) - tempo::beat(&p.map, now - time as f64))
    }
    pub fn kind(&self) -> Option<Kind> {
        self.kind
    }
    /// Turn one parameter while voices play. Allocates nothing, except for a
    /// wavetable that nothing has used yet.
    pub fn set(&mut self, i: usize, value: f32) {
        let Some(kind) = self.kind else { return };
        if let Some(x) = self.values.get_mut(i) {
            *x = kind.layout().param(i).fit(value);
            self.refresh();
        }
    }
    /// Move settings, 0 to 1 of their range, while voices play.
    pub(crate) fn turn(&mut self, all: impl Iterator<Item = (Spot, f32)>) {
        let Some(kind) = self.kind else { return };
        let mut moved = false;
        for (spot, norm) in all {
            match spot {
                Spot::Value(i) => {
                    let value = kind.layout().param(i).plain(norm);
                    if let Some(x) = self.values.get_mut(i).filter(|x| **x != value) {
                        (*x, moved) = (value, true);
                    }
                }
                Spot::Zone(i, place) => {
                    let Set::Sampler(s) = &mut self.set else {
                        continue;
                    };
                    let Some(z) = s.zones.get_mut(i) else {
                        continue;
                    };
                    let value = automation::place(place, norm);
                    match place {
                        Place::Tune => z.cents = value.round() as i16,
                        Place::Gain => z.gain = value,
                        Place::Pan => z.pan = value,
                    }
                }
            }
        }
        if moved {
            self.refresh();
        }
    }
    pub(crate) fn settings(&self) -> &[f32] {
        &self.values
    }
    /// Where a setting is, in its own unit.
    pub(crate) fn at(&self, spot: Spot) -> f32 {
        match (spot, &self.set) {
            (Spot::Value(i), _) => self.values.get(i).copied().unwrap_or(0.),
            (Spot::Zone(i, place), Set::Sampler(s)) => s.zones.get(i).map_or(0., |z| match place {
                Place::Tune => z.cents.into(),
                Place::Gain => z.gain,
                Place::Pan => z.pan,
            }),
            _ => 0.,
        }
    }
    /// The same place, 0 to 1 of the setting's range.
    pub(crate) fn norm(&self, spot: Spot, value: f32) -> f32 {
        match (spot, self.kind) {
            (Spot::Value(i), Some(kind)) => kind.layout().param(i).norm(value),
            (Spot::Zone(_, place), _) => automation::placed(place, value),
            _ => 0.,
        }
    }
    /// Where notes last longest while a setting goes between two places, as
    /// shares of its range. That is where it rests if it makes no difference.
    pub(crate) fn longest_at(&self, spot: Spot, rest: f32, (low, high): (f32, f32)) -> f32 {
        let (Spot::Value(i), Some(kind)) = (spot, self.kind) else {
            return if matches!(spot, Spot::Zone(_, Place::Tune)) {
                low
            } else {
                rest
            };
        };
        let layout = kind.layout();
        let param = layout.param(i);
        let sampler = kind == Kind::Sampler;
        match (layout.prefix(i), param.id) {
            (_, "release" | "decay" | "hold") => high,
            ("grains", "size") => high,
            (_, "tune" | "fine") => low,
            // A playhead takes longest where it all but stands still.
            ("motion", "speed") => param.norm(0.).clamp(low, high),
            // These bend the pitch down as far as up.
            ("pitch_env", "depth") | ("lfo1_to", "pitch") if sampler => {
                let far = |x: f32| param.plain(x).abs();
                if far(low) > far(high) {
                    low
                } else {
                    high
                }
            }
            _ => rest,
        }
    }
    /// Whether every setting is the other's, apart from some.
    pub(crate) fn near(&self, other: &Self, but: impl Fn(usize) -> bool) -> bool {
        let mut all = self.values.iter().zip(&other.values).enumerate();
        all.all(|(i, (a, b))| a == b || but(i))
    }
    /// Take the settings of another program of the same kind, with some of
    /// them elsewhere, 0 to 1 of their range. `next` is room to work in.
    pub(crate) fn pose(
        &mut self,
        base: &Self,
        next: &mut Vec<f32>,
        moved: impl Iterator<Item = (Spot, f32)>,
    ) {
        let Some(kind) = self.kind else { return };
        if let (Set::Sampler(a), Set::Sampler(b)) = (&mut self.set, &base.set) {
            a.tune(b.key());
            for (a, b) in a.zones.iter_mut().zip(&b.zones) {
                (a.cents, a.gain, a.pan) = (b.cents, b.gain, b.pan);
            }
        }
        let paced = self.bpm != base.bpm;
        self.bpm = base.bpm;
        next.clear();
        next.extend_from_slice(&base.values);
        for (spot, norm) in moved {
            match spot {
                Spot::Value(i) => {
                    if let Some(x) = next.get_mut(i) {
                        *x = kind.layout().param(i).plain(norm);
                    }
                }
                Spot::Zone(..) => self.turn(std::iter::once((spot, norm))),
            }
        }
        if paced || self.values != *next {
            self.values.copy_from_slice(next);
            self.refresh();
        }
    }
    /// The project's key from now on, for instruments that follow it.
    pub(crate) fn tune(&mut self, key: Option<session::key::Key>) {
        if let Set::Sampler(s) = &mut self.set {
            s.tune(key);
        }
    }
    /// Go on after a program whose voices still sound under this one.
    pub(crate) fn succeed(&mut self, old: &mut Self) {
        if let (Set::Sampler(new), Set::Sampler(old)) = (&mut self.set, &mut old.set) {
            new.succeed(old);
        }
    }
    /// Play samples so many semitones lower, for finding out how long they can
    /// last.
    pub(crate) fn lower(&mut self, semitones: f32) {
        self.refresh();
        match &mut self.set {
            Set::Sampler(s) => s.lower(semitones),
            Set::Drums(s) => s.lower(semitones),
            _ => {}
        }
    }
    /// Longest time a note rings after its key while these settings move.
    pub(crate) fn longest(&self, dials: &[Spot]) -> u64 {
        // Any one of them may lengthen it, at either end of its range.
        let all = [0., 1.].map(|end| {
            let mut p = self.clone();
            p.turn(dials.iter().map(|d| (*d, end)));
            p.tail()
        });
        let each = dials.iter().flat_map(|d| {
            [0., 1.].map(|end| {
                let mut p = self.clone();
                p.turn(std::iter::once((*d, end)));
                p.tail()
            })
        });
        all.into_iter().chain(each).fold(self.tail(), u64::max)
    }
    fn refresh(&mut self) {
        let mut r = params::Reader::new(&self.values, self.bpm).winding(self.pulse.is_some());
        match &mut self.set {
            Set::Analog(s) => s.read(&mut r),
            Set::Operators(s) => s.read(&mut r),
            Set::Organ(s) => s.read(&mut r),
            Set::Sampler(s) => s.read(&mut r),
            Set::Drums(s) => s.read(&mut r),
            Set::Single(s) => s.read(&mut r),
            Set::Classic(_) => {}
        }
    }
    fn rules(&self) -> voices::Rules {
        match &self.set {
            Set::Analog(s) => s.rules,
            Set::Operators(s) => s.rules,
            Set::Organ(s) => s.rules(),
            Set::Sampler(s) => s.rules,
            Set::Single(s) => s.rules,
            _ => voices::Rules {
                bend: 2.,
                ..Default::default()
            },
        }
    }
    /// What happens to the sum of all voices.
    pub fn finish(&self, out: &mut [[f32; 2]]) {
        let soft = match &self.set {
            Set::Drums(s) => s.soft,
            Set::Classic(_) => true,
            _ => false,
        };
        if soft {
            out.iter_mut().for_each(|y| *y = y.map(f32::tanh));
        }
    }
    /// Whether a note can depend on others that have long been silent: on the
    /// key a glide comes from, or on whose turn it is.
    pub fn recalls(&self) -> bool {
        let turns = matches!(&self.set, Set::Sampler(s) if s.turns() || s.counts());
        turns || self.rules().glide > 0.
    }
    /// Longest time a note rings after its key comes up.
    pub fn tail(&self) -> u64 {
        match &self.set {
            Set::Classic(s) => s.tail(&self.waves[0]),
            Set::Drums(s) => s.tail(&self.waves),
            Set::Single(s) => s.tail(),
            Set::Sampler(s) => s.tail(&self.waves),
            Set::Analog(s) => s.amp.release as u64 + 1,
            Set::Operators(s) => s.tail(),
            Set::Organ(s) => s.release as u64 + 1,
        }
    }
}

/// Whether another wavetable is among what these places set.
pub(super) fn chooses_tables(kind: Kind, mut spots: impl Iterator<Item = Spot>) -> bool {
    let table = |i| kind.layout().param(i).id == "table";
    kind == Kind::Wavetable && spots.any(|s| matches!(s, Spot::Value(i) if table(i)))
}
/// Make every wavetable, so that none has to be made while notes play.
pub(super) fn warm() {
    (0..analog::WAVETABLES.len()).for_each(|i| {
        analog::wavetable(i);
    });
}

/// Whether a source file can be used from where it is. Longer ones are read
/// through the page cache instead of a copy in memory.
pub fn copied(frames: u64) -> bool {
    frames <= RATE as u64 * 60
}

/// Whether what a lane's instrument plays depends on the project's key, now or
/// once a setting moves. Its notes are then played as they come up.
pub(crate) fn follows_key(l: &session::Lane) -> bool {
    let patch = l.sequence.as_ref().and_then(|s| s.patch.as_deref());
    let Some(p) = patch.filter(|p| p.zones.iter().any(|z| z.way == Way::Spectral)) else {
        return false;
    };
    let snap =
        |p: &&automation::Param| matches!(p, automation::Param::Patch { id, .. } if id == SNAP);
    p.get(SNAP).is_some_and(|x| x > 0.)
        || automation::params(l).iter().any(snap)
        || super::modulation::reached(l).any(|p| snap(&p))
}
const SNAP: &str = "partials.snap";

/// Ids and settings for tools that list or automate parameters.
pub fn list(patch: &Patch) -> impl Iterator<Item = (String, &'static Param, f32)> + '_ {
    let layout = patch.kind.layout();
    (0..layout.len()).map(move |i| (layout.id(i), layout.param(i), patch.values[i]))
}

type Index = HashMap<String, usize>;

#[cfg(test)]
mod depth_tests;
#[cfg(test)]
mod motion_tests;
#[cfg(test)]
mod percussion_tests;
#[cfg(test)]
mod steady_tests;
#[cfg(test)]
mod tests;
