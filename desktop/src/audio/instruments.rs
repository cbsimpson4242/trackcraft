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
//! A [`Program`] knows the rate that it plays at. A voice looks at slow changes
//! every
//! [`dsp::TICK`] frames of its own life, and starts and ends on any frame, so
//! the size of a block changes nothing.
use super::{
    automation::{self, Place},
    curves::{places, Drawing},
    modular::{dsp::Table, part, Kind as Module, Node},
    wavetable::Own as Waves,
};
use crate::audio::exact::Exact;
#[cfg(test)]
use crate::session::RATE;
use crate::session::{
    self, control::Book, rate::Rate, sequence::Sequence, stretch::Style, tempo, Bpm, Section,
};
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
mod deeper;
mod drums;
pub mod dsp;
mod groups;
mod lone;
pub mod motion;
mod operators;
mod organ;
mod origin;
mod params;
mod partials;
mod parts;
pub mod percussion;
pub mod pictures;
mod pieces;
mod presets;
mod sampler;
mod score;
mod single;
pub mod stretched;
mod voices;
mod worth;
pub mod zones;
pub use drums::{
    key_of as pad_key, knob_at, pad_of as key_pad, place as pad_place, ACCENT, CHOKING, ENGINES,
    KNOBS, KNOWN, LATER, LATEST, MODEL, MUTE, PADS, PAD_SIZE, SAMPLE, SOLO,
};
pub use groups::COUNT as GROUP_COUNT;
pub use motion::Way;
pub use origin::Origin;
pub use params::{Group, Layout, Param, Unit};
pub use parts::{
    draw as parts_picture, shows, unfold, FURTHER,
    STACKED, TABLED,
};
#[cfg(test)]
pub use parts::Unfolded;
pub use pieces::Pick;
pub use presets::factory;
pub use worth::VALUES;
pub use sampler::{key_of, Own, Zone, CHOKES, MAX_MARKS, MAX_ZONES, TURNS, UNCHOKED};
pub use score::{PadLine, Score};
pub use voices::{
    last, still, Act, Curve, Event, Host, Lane, Shape, MAX_STACK, MAX_VOICES,
};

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
    /// Oscillator, filter and envelopes of a chosen type each.
    Parts,
}
impl Kind {
    pub const ALL: [Self; 9] = [
        Self::Polysynth,
        Self::Fm,
        Self::Wavetable,
        Self::Phase,
        Self::Organ,
        Self::Sampler,
        Self::Drums,
        Self::Drum,
        Self::Parts,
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
            Self::Parts => "Parts synth",
        }
    }
    /// Every parameter in order. The order may grow; ids stay.
    pub fn layout(self) -> &'static Layout {
        static ALL: [OnceLock<Layout>; 9] = [const { OnceLock::new() }; 9];
        ALL[self as usize].get_or_init(|| {
            let all = match self {
                // It has them in the midst of its pads.
                Self::Drums => return drums::layout(),
                Self::Polysynth => Layout::new(analog::POLYSYNTH),
                Self::Wavetable => Layout::new(analog::WAVETABLE),
                Self::Fm => Layout::new(operators::FM),
                Self::Phase => Layout::new(operators::PHASE),
                Self::Organ => Layout::new(organ::GROUPS),
                Self::Sampler => Layout::new(sampler::GROUPS),
                Self::Drum => Layout::new(single::GROUPS),
                Self::Parts => Layout::new(parts::GROUPS),
            };
            all.common()
        })
    }
    /// How many settings a new patch keeps. Pads of a kit behind those take
    /// room once they hold something.
    fn least(self) -> usize {
        match self {
            Self::Drums => drums::size(0),
            _ => self.layout().len(),
        }
    }
    /// Whether a setting came after the others. Files that count the settings
    /// of a device have it at the end, so that older files stay readable.
    pub fn added(self, id: &str) -> bool {
        let layout = self.layout();
        if self.latest(id) {
            return true;
        }
        match self {
            Self::Drums => layout
                .find(id)
                .and_then(drums::spot)
                .is_some_and(|(pad, i)| pad >= KNOWN || i >= drums::FIRST),
            Self::Sampler => {
                let first = &layout.groups()[..sampler::FIRST];
                let group = id.split('.').next().unwrap_or_default();
                !first.iter().any(|g| g.prefix == group)
            }
            _ => false,
        }
    }
    /// Whether it came after everything else that files count.
    pub fn last_round(self, id: &str) -> bool {
        matches!(self, Self::Drums | Self::Drum) && (id.ends_with(".later") || id.ends_with(".latest"))
    }
    /// The same for those since containers had chains.
    pub fn latest(self, id: &str) -> bool {
        let group = id.split('.').next().unwrap_or_default();
        let paired = matches!(self, Self::Polysynth | Self::Wavetable);
        self.last_round(id)
            || group == "stack"
            || paired && (group == "waves" || deeper::GROUPS.contains(&group))
            || self == Self::Parts && FURTHER.contains(&group)
    }
    /// Whether it has an oscillator whose cycle is drawn.
    pub fn draws(self) -> bool {
        self == Self::Parts
    }
    /// The settings that choose a wavetable. Each oscillator can have one of
    /// the user's own instead.
    pub fn tables(self) -> &'static [&'static str] {
        match self {
            Self::Wavetable => &["osc1.table", "osc2.table"],
            Self::Parts => &["wave.table"],
            _ => &[],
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
    /// More samples, which hits play in turn with the first one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variants: Vec<u16>,
    /// They are drawn by chance instead.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub random: bool,
    /// Its samples are stretched as clips are, at any tuning.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stretch: Option<Style>,
    /// They last so many quarter notes then, or as long as they are.
    #[serde(default, skip_serializing_if = "timeless")]
    pub beats: f32,
}
fn timeless(beats: &f32) -> bool {
    *beats == 0.
}
impl Pad {
    /// What a file may say of its stretching.
    fn valid(&self) -> bool {
        self.stretch.is_none_or(|s| s.sounds_in_voices()) && (0. ..=100_000.).contains(&self.beats)
    }
    /// The most samples of one pad.
    pub const VARIANTS: usize = 64;
    /// Its samples, the first one first.
    pub fn takes(&self) -> impl Iterator<Item = u16> + '_ {
        self.sample.into_iter().chain(self.variants.iter().copied())
    }
    /// Let it play these, or none.
    pub fn play(&mut self, all: &[u16], random: bool) {
        self.sample = all.first().copied();
        self.variants = all.get(1..).unwrap_or(&[]).to_vec();
        self.random = random && !self.variants.is_empty();
    }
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
    /// Wavetables of the user's own, by oscillator.
    pub waves: [Option<Waves>; 2],
    /// One cycle of its drawn wave, where that is not the one to begin with.
    pub drawn: Option<Drawing>,
    /// Pages of remote controls, where they are not the usual ones.
    pub remotes: Book,
    /// What the file that it came from says about it.
    pub origin: Option<Origin>,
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
    #[serde(default, skip_serializing_if = "waveless")]
    waves: [Option<Waves>; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    drawn: Option<Drawing>,
    #[serde(default, skip_serializing_if = "Book::is_empty")]
    remotes: Book,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    origin: Option<Origin>,
}
fn waveless(x: &[Option<Waves>; 2]) -> bool {
    *x == [None, None]
}
impl From<Patch> for Stored {
    fn from(p: Patch) -> Self {
        let layout = p.kind.layout();
        let values = (0..p.values.len())
            .filter(|&i| p.at(i) != layout.param(i).default)
            .map(|i| (layout.id(i), p.at(i)))
            .collect();
        Self {
            kind: p.kind,
            name: p.name,
            values,
            zones: p.zones,
            pads: p.pads,
            waves: p.waves,
            drawn: p.drawn,
            remotes: p.remotes,
            origin: p.origin,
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
            p.write(i, value);
        }
        (p.name, p.zones, p.pads) = (s.name, s.zones, s.pads);
        (p.remotes, p.waves, p.drawn) = (s.remotes, s.waves, s.drawn);
        p.origin = s.origin;
        ensure!(p.drawn.is_none() || p.kind.draws(), "This instrument draws no wave");
        p.drawn.as_ref().map_or(Ok(()), |d| d.check())?;
        let tables = p.kind.tables().len();
        let own = p.waves.iter().enumerate();
        ensure!(
            own.filter_map(|(i, w)| Some((i, w.as_ref()?)))
                .all(|(i, w)| i < tables && w.valid()),
            "Bad wavetable"
        );
        ensure!(
            p.remotes.valid()
                && p.origin.as_ref().is_none_or(Origin::valid)
                && p.name.chars().count() <= 80
                && p.zones.len() <= MAX_ZONES
                && p.zones.iter().all(Zone::valid)
                && p.pads.len() <= PADS
                && p.pads.iter().all(|x| x.name.chars().count() <= 80 && x.valid()),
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
            values: (0..kind.least()).map(|i| layout.param(i).default).collect(),
            zones: vec![],
            pads: vec![],
            waves: [None, None],
            drawn: None,
            remotes: Book::default(),
            origin: None,
        }
    }
    /// Whether it plays its drawn wave as it is set now.
    pub fn draws(&self) -> bool {
        self.kind.draws() && self.get("more.type") == Some(parts::DRAWN)
    }
    /// The module of the canvas that plays its drawn wave.
    pub fn drawn_node(&self) -> Option<Node> {
        let mut node = self.kind.draws().then(|| Node::new(Module::DrawnWave))?;
        if let Some(d) = &self.drawn {
            places::to_node(&mut node, d).ok()?;
        }
        Some(node)
    }
    /// The same as it is played at this rate.
    fn drawn_wave(&self, rate: Rate) -> Option<Vec<f32>> {
        self.drawn_node().map(|n| part::drawn(&n, rate))
    }
    /// All that are kept here. A kit has none for pads at the end that hold
    /// nothing.
    pub fn values(&self) -> &[f32] {
        &self.values
    }
    /// Those that are not kept here, for pads at the end that hold nothing,
    /// are where they are in a new patch.
    pub fn at(&self, i: usize) -> f32 {
        let own = self.values.get(i).copied();
        let layout = self.kind.layout();
        own.unwrap_or_else(|| match i < layout.len() {
            true => layout.param(i).default,
            false => 0.,
        })
    }
    /// Keeps the value inside the range of the parameter.
    pub fn put(&mut self, i: usize, value: f32) {
        let layout = self.kind.layout();
        if i < layout.len() {
            self.write(i, layout.param(i).fit(value));
        }
    }
    fn write(&mut self, i: usize, value: f32) {
        let layout = self.kind.layout();
        if i >= self.values.len() {
            if value == layout.param(i).default {
                return;
            }
            let pads = drums::spot(i).map_or(0, |(pad, _)| pad + 1);
            let more = self.values.len()..drums::size(pads);
            self.values.extend(more.map(|i| layout.param(i).default));
        }
        self.values[i] = value;
        // A pad at the end that is as it was takes no room again.
        while i >= self.kind.least() && self.values.len() > self.kind.least() {
            let from = self.values.len() - drums::PAD_SIZE;
            let all = self.values[from..].iter().enumerate();
            if !all.into_iter().all(|(k, v)| *v == layout.param(from + k).default) {
                break;
            }
            self.values.truncate(from);
        }
    }
    pub fn get(&self, id: &str) -> Option<f32> {
        self.kind.layout().find(id).map(|i| self.at(i))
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
        Some(self.at(at))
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
        (self.kind == Kind::Drums).then(|| drums::pad_of(self.base(), key))
    }
    /// The key that plays a pad.
    pub fn key_of(&self, pad: usize) -> u8 {
        drums::key_of(self.base(), pad)
    }
    /// The drum voice on a pad, or zero.
    pub fn pad_model(&self, i: usize) -> usize {
        let i = i.min(PADS - 1);
        let three = [MODEL, LATER, LATEST].map(|k| self.at(pad_place(i, k)) as usize);
        percussion::chosen(three[0], three[1], three[2])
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
        let three = percussion::settings_of(model);
        self.put(pad_place(pad, MODEL), three[0]);
        self.put(pad_place(pad, LATER), three[1]);
        self.put(pad_place(pad, LATEST), three[2]);
        let m = &percussion::MODELS[model % percussion::MODELS.len()];
        self.put(pad_place(pad, 2), m.decay);
        for (i, k) in [3, 4, 5, 6, 14, 15].into_iter().zip(m.knobs) {
            self.put(pad_place(pad, i), k.1);
        }
    }
    /// The same for the drum voice instrument.
    pub fn dress_alone(&mut self, model: usize) {
        let m = &percussion::MODELS[model.clamp(1, percussion::MODELS.len() - 1)];
        let three = percussion::settings_of(model.max(1));
        self.set("hit.model", three[0].max(1.) - 1.);
        self.set("hit.later", three[1]);
        self.set("hit.latest", three[2]);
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
        let three = ["hit.model", "hit.later", "hit.latest"];
        let three = three.map(|id| self.get(id).unwrap_or(0.) as usize);
        percussion::chosen(three[0] + 1, three[1], three[2])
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
    pub(crate) fn samples(&self) -> impl Iterator<Item = u16> + '_ {
        let pads = self.pads.iter().flat_map(Pad::takes);
        self.zones.iter().map(|z| z.sample).chain(pads)
    }
    /// Renumber samples without gaps, and return which ones are left.
    pub fn compact(&mut self) -> Vec<u16> {
        let mut used: Vec<u16> = self.samples().collect();
        used.sort_unstable();
        used.dedup();
        self.renumber(|i| used.binary_search(&i).unwrap_or(0) as u16);
        used
    }
    /// Let it play other samples of its bank.
    pub(crate) fn renumber(&mut self, place: impl Fn(u16) -> u16) {
        self.zones
            .iter_mut()
            .for_each(|z| z.sample = place(z.sample));
        let pads = self.pads.iter_mut();
        let pads = pads.flat_map(|p| p.sample.iter_mut().chain(&mut p.variants));
        pads.for_each(|i| *i = place(*i));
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
    Parts(Box<parts::Set>),
}
/// A patch made ready to play.
#[derive(Clone)]
pub struct Program {
    pub rate: Rate,
    kind: Option<Kind>,
    values: Vec<f32>,
    /// Sets this track's random choices apart from other tracks.
    pub seed: u32,
    bpm: f32,
    pulse: Option<Pulse>,
    waves: Vec<Wave>,
    /// Wavetables of the user's own, by oscillator.
    tables: [Option<Arc<Table>>; 2],
    /// Its drawn wave as it is played.
    drawn: Option<Vec<f32>>,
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
    /// The free values of the slice that a voice is about to play.
    fn worth(&self, s: &voices::Start) -> worth::Values {
        match &self.set {
            Set::Sampler(set) => set.worth(s),
            _ => [0.; worth::VALUES],
        }
    }
    #[cfg(test)]
    pub fn new(patch: &Patch, waves: Vec<Wave>, seed: u32, bpm: impl Into<Bpm>) -> Result<Self> {
        Self::at_rate(patch, waves, seed, bpm, Rate::FILE)
    }
    /// Everything that voices need at this rate.
    pub fn at_rate(
        patch: &Patch,
        waves: Vec<Wave>,
        seed: u32,
        bpm: impl Into<Bpm>,
        rate: Rate,
    ) -> Result<Self> {
        Self::for_song(patch, waves, seed, (bpm.into(), &[]), rate)
    }
    /// The same for a song whose tempo changes.
    pub fn for_song(
        patch: &Patch,
        waves: Vec<Wave>,
        seed: u32,
        (bpm, map): (Bpm, &[Section]),
        rate: Rate,
    ) -> Result<Self> {
        let frames: Vec<_> = waves.iter().map(|w| w.len() as u64 / 2).collect();
        ensure!(patch.fits(&frames), "Missing sample for this instrument");
        dsp::tables();
        let (values, bpm) = (patch.values.clone(), bpm.f32());
        let set = match patch.kind {
            Kind::Polysynth => Set::Analog(analog::Set::new(false)),
            Kind::Wavetable => Set::Analog(analog::Set::new(true)),
            Kind::Fm => Set::Operators(operators::Set::new(false)),
            Kind::Phase => Set::Operators(operators::Set::new(true)),
            Kind::Organ => Set::Organ(Default::default()),
            Kind::Sampler => Set::Sampler(sampler::Set::new(&patch.zones)),
            Kind::Drums => Set::Drums(Box::new(drums::Set::new(&patch.pads, values.len()))),
            Kind::Drum => Set::Single(Default::default()),
            Kind::Parts => {
                parts::prepare();
                Set::Parts(Default::default())
            }
        };
        let mut out = Self {
            rate,
            kind: Some(patch.kind),
            values,
            seed,
            bpm,
            pulse: None,
            waves,
            tables: [0, 1].map(|i| patch.waves[i].as_ref().and_then(Waves::table)),
            drawn: patch.drawn_wave(rate),
            set,
        };
        out.refresh();
        let stack = out.stack();
        let tempos = stretched::tempos(bpm, map);
        match &mut out.set {
            Set::Sampler(s) => {
                s.stretch(&out.waves, &tempos)?;
                s.prepare(stack);
            }
            Set::Drums(s) => s.stretch(&out.waves, &tempos)?,
            _ => {}
        }
        Ok(out)
    }
    /// One of the three instruments that came before the collection.
    pub(crate) fn classic(
        seq: &Sequence,
        voice: session::Voice,
        source: Wave,
        rate: Rate,
    ) -> Self {
        Self {
            rate,
            kind: None,
            values: vec![],
            seed: 0,
            bpm: seq.bpm.f32(),
            pulse: None,
            waves: vec![source],
            tables: [None, None],
            drawn: None,
            set: Set::Classic(Box::new(classic::Set::new(seq, voice, rate))),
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
    /// The tempo that it is at.
    pub(crate) fn tempo(&self) -> Bpm {
        Bpm::from(self.bpm as f64)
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
            false => (beat(from + TICK) - beat(from)) * self.rate.f64() * 60. / TICK as f64,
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
        let minutes = (to - from) as f64 / (self.rate.f64() * 60.);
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
    /// Pads of the drum machine that have chains of their own. They are silent
    /// here, but still choke the others.
    pub(in crate::audio) fn chain(&mut self, pads: u128) {
        if let Set::Drums(s) = &mut self.set {
            s.chained = pads;
        }
    }
    /// The strip of a pad, closed if that is.
    pub(in crate::audio) fn outlet(&self, pad: usize) -> [f32; 2] {
        match &self.set {
            Set::Drums(s) => s.outlet(pad),
            _ => [1.; 2],
        }
    }
    /// Turn one parameter while voices play. Allocates nothing, except for a
    /// wavetable that nothing has used yet.
    #[cfg(test)]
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
                    // Somebody has to say beforehand that it moves.
                    debug_assert!(i < self.values.len(), "no room for {i}");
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
            (Spot::Value(i), _) => {
                let all = self.kind.map(Kind::layout).filter(|l| i < l.len());
                let own = self.values.get(i).copied();
                own.unwrap_or_else(|| all.map_or(0., |l| l.param(i).default))
            }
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
            (_, "attack") if kind == Kind::Parts => high,
            (_, "tune" | "fine") => low,
            // A playhead takes longest where it all but stands still.
            ("motion", "speed") => param.norm(0.).clamp(low, high),
            // High keys get longer times on one side, and low ones on the other.
            ("play", "key_time") => {
                let long = |x: f32| (param.plain(x) * 5.).max(param.plain(x) * -5.6);
                if long(low) > long(high) {
                    low
                } else {
                    high
                }
            }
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
        // One of them may have more pads at the end.
        let (a, b) = (self.values.len(), other.values.len());
        let same = |i: usize| self.at(Spot::Value(i)) == other.at(Spot::Value(i));
        all.all(|(i, (a, b))| a == b || but(i)) && (a.min(b)..a.max(b)).all(|i| same(i) || but(i))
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
                    debug_assert!(i < next.len(), "no room for {i}");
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
    /// Have what voices need for as many as there can be while these settings
    /// move, before anything plays.
    pub(crate) fn make_room(&mut self, moved: &[Spot]) {
        let layout = match self.kind {
            Some(Kind::Sampler) => Kind::Sampler.layout(),
            Some(Kind::Drums) => return self.reach(moved),
            _ => return,
        };
        let counts = ["voice.count", "more.layers", "stack.voices"];
        let counts = counts.map(|id| layout.find(id).map(Spot::Value));
        let moved = moved.iter().filter(|s| counts.contains(&Some(**s)));
        let most: Vec<_> = moved.map(|s| (*s, 1.)).collect();
        if most.is_empty() {
            return;
        }
        let mut wide = self.clone();
        wide.turn(most.into_iter());
        let stack = wide.stack();
        if let (Set::Sampler(own), Set::Sampler(wide)) = (&mut self.set, &mut wide.set) {
            wide.prepare(stack);
            own.take_room(wide);
        }
    }
    /// Have room for the pads at the end of a kit whose settings move.
    fn reach(&mut self, moved: &[Spot]) {
        let pads = moved.iter().filter_map(|s| match s {
            Spot::Value(i) => Some(drums::spot(*i)?.0 + 1),
            Spot::Zone(..) => None,
        });
        let size = drums::size(pads.max().unwrap_or(0));
        let Set::Drums(set) = &mut self.set else { return };
        if size > self.values.len() {
            let layout = Kind::Drums.layout();
            let more = self.values.len()..size;
            self.values.extend(more.map(|i| layout.param(i).default));
            set.grow(size);
            self.refresh();
        }
    }
    /// Go on after a program whose voices still sound under this one.
    pub(crate) fn succeed(&mut self, old: &mut Self) {
        match (&mut self.set, &mut old.set) {
            (Set::Sampler(new), Set::Sampler(old)) => new.succeed(old),
            (Set::Drums(new), Set::Drums(old)) => new.succeed(old),
            _ => {}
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
        if self.kind == Some(Kind::Parts) {
            return self.longest_of_types(dials);
        }
        if self.kind == Some(Kind::Drums) && dials.iter().any(|d| !self.holds(*d)) {
            let mut wide = self.clone();
            wide.reach(dials);
            return wide.longest(dials);
        }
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
    fn holds(&self, spot: Spot) -> bool {
        !matches!(spot, Spot::Value(i) if i >= self.values.len())
    }
    /// The same where a type that moves decides which of the others count.
    fn longest_of_types(&self, dials: &[Spot]) -> u64 {
        let mut p = self.clone();
        for d in dials {
            p.turn(std::iter::once((*d, self.longest_at(*d, 1., (0., 1.)))));
        }
        let types = Kind::Parts.layout().find("amp_form.type");
        let moves = dials
            .iter()
            .find(|d| types.is_some_and(|i| **d == Spot::Value(i)));
        let Some(&spot) = moves else {
            return p.tail().max(self.tail());
        };
        let each = parts::ENVELOPES.iter().enumerate().map(|(i, _)| {
            let at = i as f32 / (parts::ENVELOPES.len() - 1) as f32;
            p.turn(std::iter::once((spot, at)));
            p.tail()
        });
        each.fold(self.tail(), u64::max)
    }
    fn refresh(&mut self) {
        let mut r = params::Reader::new(&self.values, self.bpm, self.rate).winding(self.pulse.is_some());
        match &mut self.set {
            Set::Analog(s) => s.read(&mut r),
            Set::Operators(s) => s.read(&mut r),
            Set::Organ(s) => s.read(&mut r),
            Set::Sampler(s) => s.read(&mut r),
            Set::Drums(s) => s.read(&mut r),
            Set::Single(s) => s.read(&mut r),
            Set::Parts(s) => s.read(&mut r),
            Set::Classic(_) => {}
        }
    }
    /// Voices that each note starts, as it is set.
    fn stack(&self) -> usize {
        let last = match self.kind {
            Some(Kind::Drums) => self.values.get(drums::STACKED),
            kind => kind.and(self.values.last()),
        };
        last.map_or(1, |x| *x as usize).clamp(1, MAX_STACK)
    }
    fn rules(&self) -> voices::Rules {
        let rules = match &self.set {
            Set::Analog(s) => s.rules,
            Set::Operators(s) => s.rules,
            Set::Organ(s) => s.rules(),
            Set::Sampler(s) => s.rules,
            Set::Single(s) => s.rules,
            Set::Parts(s) => s.rules,
            _ => voices::Rules {
                bend: 2.,
                ..Default::default()
            },
        };
        voices::Rules {
            stack: self.stack(),
            ..rules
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
            out.iter_mut().for_each(|y| *y = y.map(f32::xtanh));
        }
    }
    /// Whether a note can depend on others that have long been silent: on the
    /// key a glide comes from, or on whose turn it is.
    pub fn recalls(&self) -> bool {
        let turns = match &self.set {
            Set::Sampler(s) => s.turns() || s.counts(),
            Set::Drums(s) => s.turns(),
            _ => false,
        };
        turns || self.rules().glide > 0.
    }
    /// Longest time a note rings after its key comes up.
    pub fn tail(&self) -> u64 {
        match &self.set {
            Set::Classic(s) => s.tail(&self.waves[0]),
            Set::Drums(s) => s.tail(&self.waves),
            Set::Single(s) => s.tail(),
            Set::Sampler(s) => s.tail(&self.waves),
            Set::Analog(s) => s.tail(),
            Set::Operators(s) => s.tail(),
            Set::Organ(s) => s.release as u64 + 1,
            Set::Parts(s) => s.tail(),
        }
    }
}

/// Whether another wavetable is among what these places set.
pub(super) fn chooses_tables(kind: Kind, mut spots: impl Iterator<Item = Spot>) -> bool {
    let table = |i| matches!(kind.layout().param(i).id, "table" | "blend");
    kind == Kind::Wavetable && spots.any(|s| matches!(s, Spot::Value(i) if table(i)))
}
/// Make every wavetable, so that none has to be made while notes play.
pub(super) fn warm() {
    analog::warm();
}

/// Whether a source file can be used from where it is. Longer ones are read
/// through the page cache instead of a copy in memory.
pub fn copied(frames: u64) -> bool {
    frames <= Rate::FILE.u64() * 60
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
/// How many notes can sound at once, and with how many voices each. Keys of a
/// sampler that start several layers take more of them.
pub fn room(p: &Patch) -> (usize, usize) {
    let get = |id: &str| p.get(id).map(|x| x as usize);
    let rules = voices::Rules {
        voices: get("voice.count").or(get("keys.count")).unwrap_or(0),
        stack: get("stack.voices").unwrap_or(1).max(1),
        ..Default::default()
    };
    let alone = get("voice.mode").is_some_and(|m| m > 0);
    let notes = if alone { 1 } else { rules.most() / rules.stack };
    (notes, rules.stack)
}

/// Ids and settings for tools that list or automate parameters.
#[cfg(test)]
pub fn list(patch: &Patch) -> impl Iterator<Item = (String, &'static Param, f32)> + '_ {
    let layout = patch.kind.layout();
    (0..layout.len()).map(move |i| (layout.id(i), layout.param(i), patch.at(i)))
}

type Index = HashMap<String, usize>;

#[cfg(test)]
pub(super) mod before_tests;
#[cfg(test)]
mod deeper_tests;
#[cfg(test)]
mod depth_tests;
#[cfg(test)]
pub(super) mod kept_tests;
#[cfg(test)]
mod motion_tests;
#[cfg(test)]
mod percussion_tests;
#[cfg(test)]
mod stack_tests;
#[cfg(test)]
mod steady_tests;
#[cfg(test)]
mod stretched_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod worth_tests;
