// SPDX-License-Identifier: GPL-3.0-or-later
//! What can be set on an instrument.
use crate::lang::{decimal, say};
use super::{
    dsp::{Adsr, Slow, FILTERS, WAVES},
    voices::{Rules, MAX_STACK},
    Index,
};
use crate::session::rate::Rate;
use crate::audio::exact::Exact;
use std::borrow::Cow;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Unit {
    Percent,
    Hertz,
    Milliseconds,
    Semitones,
    Cents,
    Decibels,
    Octaves,
    Ratio,
    Count,
    /// Whole steps from zero, like a drawbar.
    Level,
    Key,
    Choice(&'static [&'static str]),
    /// A hundred for each step from one of these to the next.
    Blend(&'static [&'static str]),
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Param {
    /// Unique in its group. Never changes once released.
    pub id: &'static str,
    pub name: &'static str,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub unit: Unit,
}
pub const fn p(
    id: &'static str,
    name: &'static str,
    min: f32,
    max: f32,
    default: f32,
    unit: Unit,
) -> Param {
    Param {
        id,
        name,
        min,
        max,
        default,
        unit,
    }
}
/// From 0 to 100.
pub const fn percent(id: &'static str, name: &'static str, default: f32) -> Param {
    p(id, name, 0., 100., default, Unit::Percent)
}
/// From -100 to 100.
pub const fn amount(id: &'static str, name: &'static str, default: f32) -> Param {
    p(id, name, -100., 100., default, Unit::Percent)
}
pub const fn time(id: &'static str, name: &'static str, max: f32, default: f32) -> Param {
    p(id, name, 0., max, default, Unit::Milliseconds)
}
pub const fn choice(
    id: &'static str,
    name: &'static str,
    all: &'static [&'static str],
    default: usize,
) -> Param {
    let max = all.len() as f32 - 1.;
    p(id, name, 0., max, default as f32, Unit::Choice(all))
}
pub const fn hertz(
    id: &'static str,
    name: &'static str,
    min: f32,
    max: f32,
    default: f32,
) -> Param {
    p(id, name, min, max, default, Unit::Hertz)
}
pub const fn semitones(id: &'static str, name: &'static str, range: f32, default: f32) -> Param {
    p(id, name, -range, range, default, Unit::Semitones)
}
pub const fn cents(id: &'static str, name: &'static str) -> Param {
    p(id, name, -100., 100., 0., Unit::Cents)
}
pub const fn octaves(id: &'static str, name: &'static str, default: f32) -> Param {
    p(id, name, -8., 8., default, Unit::Octaves)
}
pub const fn decibels(id: &'static str, name: &'static str, default: f32) -> Param {
    p(id, name, -60., 12., default, Unit::Decibels)
}
pub const fn count(id: &'static str, name: &'static str, max: usize, default: usize) -> Param {
    p(id, name, 1., max as f32, default as f32, Unit::Count)
}
pub const fn ratio(id: &'static str, name: &'static str, default: f32) -> Param {
    p(id, name, 0.25, 32., default, Unit::Ratio)
}
pub const fn key(id: &'static str, name: &'static str, max: f32, default: f32) -> Param {
    p(id, name, 0., max, default, Unit::Key)
}

const NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];
impl Param {
    pub fn holds(&self, value: f32) -> bool {
        self.min <= value && value <= self.max && (!self.whole() || value.fract() == 0.)
    }
    pub fn whole(&self) -> bool {
        matches!(
            self.unit,
            Unit::Count | Unit::Level | Unit::Key | Unit::Choice(_)
        )
    }
    pub fn fit(&self, value: f32) -> f32 {
        let value = if value.is_finite() {
            value.clamp(self.min, self.max)
        } else {
            self.default
        };
        if self.whole() {
            value.round()
        } else {
            value
        }
    }
    /// Times are finest near zero, frequencies and ratios even by ear.
    fn even(&self) -> bool {
        self.min > 0. && matches!(self.unit, Unit::Hertz | Unit::Ratio)
    }
    /// Position in its range, 0 to 1, as automation stores it.
    pub fn norm(&self, value: f32) -> f32 {
        let v = (value as f64).clamp(self.min as f64, self.max as f64);
        let (min, max) = (self.min as f64, self.max as f64);
        let n = match self.unit {
            _ if max <= min => 0.,
            Unit::Milliseconds => ((v - min) / (max - min)).xcbrt(),
            _ if self.even() => (v / min).xln() / (max / min).xln(),
            _ => (v - min) / (max - min),
        };
        (n as f32).clamp(0., 1.)
    }
    /// The value at a position in its range.
    pub fn plain(&self, norm: f32) -> f32 {
        let n = norm.clamp(0., 1.) as f64;
        let (min, max) = (self.min as f64, self.max as f64);
        self.fit(match self.unit {
            Unit::Milliseconds => min + (max - min) * n * n * n,
            _ if self.even() => min * (max / min).xpowf(n),
            _ => min + (max - min) * n,
        } as f32)
    }
    /// One step up or down. `fine` makes a small one.
    pub fn turn(&self, value: f32, d: i32, fine: bool) -> f32 {
        let d = d as f32;
        // The coarsest grid of round numbers that suits this size.
        let grid = |steps: &[(f32, f32, f32)]| {
            let size = value.abs() + if d * value < 0. { -1e-4 } else { 1e-4 };
            let step = steps.iter().find(|s| size < s.0).or(steps.last());
            let step = step.map_or(1., |s| if fine { s.2 } else { s.1 });
            ((value / step + d * 1e-3).round() + d) * step
        };
        let next = match self.unit {
            Unit::Percent => grid(&[(1e9, 5., 1.)]),
            Unit::Blend(_) => grid(&[(1e9, 10., 1.)]),
            Unit::Cents => grid(&[(1e9, 5., 1.)]),
            Unit::Semitones => grid(&[(1e9, 1., 0.1)]),
            Unit::Octaves => grid(&[(1e9, 0.5, 0.1)]),
            Unit::Decibels => grid(&[(1e9, 1., 0.1)]),
            Unit::Count | Unit::Level | Unit::Key => value + d,
            Unit::Choice(all) => (value + d).rem_euclid(all.len() as f32),
            Unit::Ratio => grid(&[(2., 0.25, 0.01), (1e9, 1., 0.01)]),
            Unit::Milliseconds => grid(&[
                (10., 1., 0.1),
                (50., 5., 1.),
                (200., 20., 5.),
                (1000., 100., 10.),
                (1e9, 500., 100.),
            ]),
            Unit::Hertz if self.max <= 100. => {
                grid(&[(1., 0.1, 0.01), (10., 0.5, 0.1), (1e9, 2., 0.5)])
            }
            // A quarter of an octave, or a semitone.
            Unit::Hertz => {
                let next = value * (d / if fine { 12. } else { 4. }).xexp2();
                (next * 10.).round() / 10.
            }
        };
        self.fit((next * 1000.).round() / 1000.)
    }
    pub fn show(&self, x: f32) -> String {
        let signed = |x: f32, unit: &str| {
            let x = (x * 10.).round() / 10. + 0.;
            let sign = if x > 0. && self.min < 0. { "+" } else { "" };
            decimal(format!("{sign}{x}{unit}"))
        };
        match self.unit {
            Unit::Percent => signed(x, "%"),
            Unit::Blend(all) => {
                let (i, part) = ((x / 100.) as usize, x % 100.);
                let name = |i: usize| all.get(i).copied().unwrap_or("-");
                if part == 0. {
                    say(name(i)).into()
                } else {
                    told!("{what}-{with} {part:.0}%", what = name(i), with = name(i + 1), part)
                }
            }
            Unit::Semitones => signed(x, " st"),
            Unit::Cents => signed(x, " ct"),
            Unit::Octaves => told!("{number} oct", number = signed(x, "")),
            Unit::Decibels if x <= -60. => say("Silent").into(),
            Unit::Decibels => told!("{number:.1} dB", number = x + 0.),
            Unit::Ratio => decimal(format!("x {}", (x * 100.).round() / 100.)),
            Unit::Count | Unit::Level => decimal(format!("{x}")),
            Unit::Key => format!("{}{}", NAMES[x as usize % 12], x as i32 / 12 - 1),
            Unit::Milliseconds if x >= 1000. => told!("{number:.2} s", number = x / 1000.),
            Unit::Milliseconds => decimal(format!("{} ms", (x * 10.).round() / 10.)),
            Unit::Hertz if x >= 1000. => told!("{number:.2} kHz", number = x / 1000.),
            Unit::Hertz if x < 100. => decimal(format!("{} Hz", (x * 100.).round() / 100.)),
            Unit::Hertz => told!("{x:.0} Hz", x),
            Unit::Choice(all) => say(all.get(x as usize).copied().unwrap_or("-")).into(),
        }
    }
}

/// Parameters that belong together, under one part of their ids.
#[derive(Clone, Debug)]
pub struct Group {
    pub prefix: Cow<'static, str>,
    pub title: Cow<'static, str>,
    pub params: &'static [Param],
}
pub struct Layout {
    groups: Vec<Group>,
    /// Group and position in it.
    places: Vec<(usize, usize)>,
    index: Index,
}
impl Layout {
    pub(super) fn new(all: &[(&'static str, &'static str, &'static [Param])]) -> Self {
        let group = |&(prefix, title, params)| Group {
            prefix: Cow::Borrowed(prefix),
            title: Cow::Borrowed(title),
            params,
        };
        Self::of(all.iter().map(group).collect())
    }
    pub(super) fn of(groups: Vec<Group>) -> Self {
        let mut places = vec![];
        let mut index = Index::new();
        for (g, group) in groups.iter().enumerate() {
            for (i, p) in group.params.iter().enumerate() {
                index.insert(format!("{}.{}", group.prefix, p.id), places.len());
                places.push((g, i));
            }
        }
        debug_assert_eq!(index.len(), places.len(), "ids are unique");
        Self {
            groups,
            places,
            index,
        }
    }
    /// The same with the settings that every instrument has.
    pub(super) fn common(self) -> Self {
        let mut groups = self.groups;
        groups.push(Self::stack());
        Self::of(groups)
    }
    pub(super) fn stack() -> Group {
        Group {
            prefix: Cow::Borrowed("stack"),
            title: Cow::Borrowed("Voice stack"),
            params: STACK,
        }
    }
    #[allow(clippy::len_without_is_empty)]
    pub fn len(&self) -> usize {
        self.places.len()
    }
    pub fn groups(&self) -> &[Group] {
        &self.groups
    }
    pub fn param(&self, i: usize) -> &'static Param {
        let (g, k) = self.places[i];
        &self.groups[g].params[k]
    }
    /// Name of the group a parameter is in.
    pub fn title(&self, i: usize) -> &str {
        &self.groups[self.places[i].0].title
    }
    pub fn id(&self, i: usize) -> String {
        let (g, k) = self.places[i];
        let group = &self.groups[g];
        format!("{}.{}", group.prefix, group.params[k].id)
    }
    /// The first part of that.
    pub fn prefix(&self, i: usize) -> &str {
        &self.groups[self.places[i].0].prefix
    }
    pub fn find(&self, id: &str) -> Option<usize> {
        self.index.get(id).copied()
    }
}

// ------------------------------------------------- groups used by several

pub const ENVELOPE: &[Param] = &[
    time("attack", "Attack", 10_000., 2.),
    time("decay", "Decay", 20_000., 300.),
    percent("sustain", "Sustain", 70.),
    time("release", "Release", 20_000., 200.),
    percent("velocity", "Velocity", 60.),
];
/// An envelope that starts from nothing and is only heard through `depth`.
pub const SHAPER: &[Param] = &[
    time("attack", "Attack", 10_000., 2.),
    time("decay", "Decay", 20_000., 500.),
    percent("sustain", "Sustain", 20.),
    time("release", "Release", 20_000., 300.),
    percent("velocity", "Velocity", 30.),
];
pub const FILTER: &[Param] = &[
    choice("mode", "Type", FILTERS, 1),
    hertz("cutoff", "Cutoff", 20., 20_000., 6_000.),
    percent("resonance", "Resonance", 15.),
    percent("drive", "Drive", 0.),
    percent("track", "Key track", 40.),
    octaves("envelope", "Envelope", 1.5),
];
/// Note lengths a slow oscillator can follow, in quarter notes.
const BEATS: [f32; 11] = [0., 16., 8., 4., 2., 1., 0.5, 1. / 3., 0.25, 1. / 6., 0.125];
const CLOCKS: &[&str] = &[
    "Free", "4 bars", "2 bars", "1 bar", "1/2", "1/4", "1/8", "1/8 T", "1/16", "1/16 T", "1/32",
];
pub const LFO: &[Param] = &[
    choice("shape", "Shape", WAVES, 0),
    hertz("rate", "Rate", 0.01, 40., 5.),
    choice("clock", "Clock", CLOCKS, 0),
    choice("restart", "Start", &["Free run", "Each note"], 1),
    time("fade", "Fade in", 10_000., 0.),
];
pub const LFO_TO: &[Param] = &[
    p("pitch", "Pitch", -24., 24., 0., Unit::Semitones),
    octaves("cutoff", "Cutoff", 0.),
    amount("shape", "Shape", 0.),
    percent("level", "Level", 0.),
];
pub const VOICE: &[Param] = &[
    choice("mode", "Mode", &["Poly", "Mono", "Legato"], 0),
    count("count", "Voices", super::MAX_VOICES, 16),
    time("glide", "Glide", 5_000., 0.),
    p("bend", "Bend range", 0., 48., 2., Unit::Semitones),
];
/// Every instrument has this at the end of its settings.
pub const STACK: &[Param] = &[count("voices", "Stacked voices", MAX_STACK, 1)];
pub const TOUCH: &[Param] = &[
    octaves("pressure_cutoff", "Pressure", 1.),
    percent("pressure_level", "Pressure gain", 0.),
    octaves("timbre_cutoff", "Timbre", 2.),
    amount("timbre_shape", "Timbre shape", 0.),
];

/// Hands out values in the order of the layout.
pub struct Reader<'a> {
    rate: Rate,
    values: std::slice::Iter<'a, f32>,
    bpm: f32,
    winds: bool,
}
#[derive(Clone, Copy, Default)]
pub struct Tone {
    pub mode: usize,
    pub cutoff: f32,
    pub resonance: f32,
    pub drive: f32,
    pub track: f32,
    pub envelope: f32,
}
/// A slow oscillator and what it moves.
#[derive(Clone, Copy, Default)]
pub struct Sway {
    pub slow: Slow,
    pub pitch: f32,
    pub cutoff: f32,
    pub shape: f32,
    pub level: f32,
}
#[derive(Clone, Copy, Default)]
pub struct Touch {
    pub pressure_cutoff: f32,
    pub pressure_level: f32,
    pub timbre_cutoff: f32,
    pub timbre_shape: f32,
}
impl<'a> Reader<'a> {
    pub fn new(values: &'a [f32], bpm: f32, rate: Rate) -> Self {
        Self {
            rate,
            values: values.iter(),
            bpm,
            winds: false,
        }
    }
    /// The tempo changes while voices sound.
    pub fn winding(self, winds: bool) -> Self {
        Self { winds, ..self }
    }
    /// The one that the voices run at.
    pub fn rate(&self) -> Rate {
        self.rate
    }
    pub fn winds(&self) -> bool {
        self.winds
    }
    pub fn bpm(&self) -> f32 {
        self.bpm
    }
    pub fn raw(&mut self) -> f32 {
        self.values.next().copied().unwrap_or(0.)
    }
    pub fn share(&mut self) -> f32 {
        self.raw() / 100.
    }
    pub fn index(&mut self) -> usize {
        self.raw() as usize
    }
    pub fn frames(&mut self) -> f32 {
        self.rate.ms(self.raw())
    }
    pub fn gain(&mut self) -> f32 {
        match self.raw() {
            x if x <= -60. => 0.,
            x => 10f32.xpowf(x / 20.),
        }
    }
    /// Envelope and how much velocity matters to it.
    pub fn envelope(&mut self) -> (Adsr, f32) {
        let (a, d, s, r) = (self.raw(), self.raw(), self.share(), self.raw());
        (Adsr::ms(a, d, s, r, self.rate), self.share())
    }
    pub fn tone(&mut self) -> Tone {
        Tone {
            mode: self.index(),
            cutoff: self.raw(),
            resonance: self.share(),
            drive: self.share(),
            track: self.share(),
            envelope: self.raw(),
        }
    }
    pub fn slow(&mut self) -> Slow {
        let shape = self.index();
        let rate = self.raw();
        let clock = self.index();
        let beats = BEATS.get(clock).copied().unwrap_or(0.);
        let rate = match beats > 0. {
            true => self.bpm / 60. / beats,
            false => rate,
        };
        Slow {
            shape,
            rate: rate / self.rate.f32(),
            restart: self.index() == 1,
            fade: self.frames(),
            beats,
        }
    }
    pub fn sway(&mut self) -> Sway {
        Sway {
            slow: self.slow(),
            pitch: self.raw(),
            cutoff: self.raw(),
            shape: self.share(),
            level: self.share(),
        }
    }
    pub fn rules(&mut self) -> Rules {
        Rules {
            mode: self.index(),
            voices: self.index(),
            glide: self.frames(),
            bend: self.raw(),
            ..Rules::default()
        }
    }
    pub fn touch(&mut self) -> Touch {
        Touch {
            pressure_cutoff: self.raw(),
            pressure_level: self.share(),
            timbre_cutoff: self.raw(),
            timbre_shape: self.share(),
        }
    }
}
