// SPDX-License-Identifier: GPL-3.0-or-later
//! Per-track modular sound design. A `Patch` is the bounded, serializable
//! graph; a `Rack` is its prepared runtime. Everything a rack needs is
//! allocated by `Rack::new`, so `process` never allocates, locks or fails.
//!
//! A device that has to look ahead states its latency. Dry signal and parallel
//! chains wait for it here, and the engine reads that much further ahead, so
//! everything stays aligned. Latencies are whole ticks.
//! Modulators run from the absolute timeline frame, which makes playback,
//! looping and offline export agree whatever the block size.
#![allow(clippy::needless_range_loop)] // Channels index several arrays at once.
use super::{
    automation::{follow, Line as Curve, Param, Visit, TICK as GRID},
    even,
    modulation::{eased::Near, rush, Ear},
};
use crate::audio::exact::Exact;
#[cfg(test)]
use crate::session::RATE;
use crate::session::{Bpm, Rate, Section};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub mod bands;
mod blur;
pub mod catalog;
mod clipper;
pub mod colour;
pub mod contour;
mod conv;
pub mod dynamics;
pub mod ear;
pub mod echoes;
pub mod eq;
mod fft;
pub mod filters;
mod free;
pub(in crate::audio) mod fx;
pub(super) mod handed;
mod hosted;
pub mod impulse;
mod keyed;
mod kit;
mod link;
pub mod midi_out;
mod mids;
pub mod nest;
mod offset;
pub mod outboard;
mod over;
pub mod overheard;
pub mod parted;
mod passive;
pub mod picture;
pub mod pitch;
pub mod place;
pub mod presets;
mod rooms;
mod rotary;
pub mod rounds;
mod space;
pub mod spectral;
pub mod still;
mod stored;
pub mod tap;
pub mod tones;
pub mod tools;
pub mod tracker;
pub mod view;
pub mod vocoder;
pub mod volts;
use fx::{Fx, Tick};
use kit::Ramp;
pub(super) use kit::Wait;
pub use link::{latency, OUTLET};
use link::{Cue, KeyRing, NoteLog};
use tap::Tap;

/// Modulation is evaluated on timeline multiples of this many frames, at every
/// rate.
const TICK: usize = 16;
const _: () = assert!(TICK as u64 == GRID);
type Buf = [f32; TICK * 2];
/// About +48 dBFS. Keeps extreme gain stages finite.
const RAIL: f32 = 256.;

pub const MAX_MODULES: usize = 128;
pub const MAX_CHAINS: usize = 4;
/// Chains inside of chains. A container with layers takes two of them, so
/// eight of those fit into each other, and sixteen plain ones.
pub const MAX_DEPTH: usize = 17;
pub const MAX_ROUTES: usize = 32;
/// Largest preset file, with room for a few impulses.
pub const MAX_PRESET: usize = 8 << 20;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Unit {
    Db,
    Hz,
    Ms,
    Percent,
    Ratio,
    Number,
    /// Snapped to the nearest musical division.
    Beats,
    Semitones,
    /// On from the middle of the range.
    Switch,
    Seconds,
    /// Snapped to a musical length of up to eight bars.
    Bars,
    /// A MIDI key, or a place between two.
    Key,
    /// One of a few named settings, by position.
    Choice(&'static [&'static str]),
    /// A signed number in steps of its own, such as single frames.
    Steps(&'static Grid),
    /// A connector of the audio device, by number.
    Jack,
}
/// Steps for a click and for a fine one, and how the number is written.
#[derive(Debug, PartialEq)]
pub struct Grid {
    pub coarse: f32,
    pub fine: f32,
    pub digits: usize,
    pub suffix: &'static str,
}
/// Whole MIDI keys, written as notes.
pub const KEYS: Grid = Grid {
    coarse: 1.,
    fine: 1.,
    digits: 0,
    suffix: "key",
};

#[derive(Debug, PartialEq)]
pub struct Spec {
    pub name: &'static str,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub unit: Unit,
    log: bool,
    /// Decides how the device is built: its latency, tables or band count.
    /// Changing it prepares the sound again. Modulation leaves it alone.
    pub fixed: bool,
    /// Came after the first build of its device; see `stored.rs`. Those stand
    /// at the end of the table.
    pub later: bool,
}
pub(super) const fn lin(name: &'static str, min: f32, max: f32, default: f32, unit: Unit) -> Spec {
    Spec {
        name,
        min,
        max,
        default,
        unit,
        log: false,
        fixed: false,
        later: false,
    }
}
pub(super) const fn log(name: &'static str, min: f32, max: f32, default: f32, unit: Unit) -> Spec {
    Spec {
        name,
        min,
        max,
        default,
        unit,
        log: true,
        fixed: false,
        later: false,
    }
}
pub(super) const fn pick(
    name: &'static str,
    names: &'static [&'static str],
    default: usize,
) -> Spec {
    lin(
        name,
        0.,
        (names.len() - 1) as f32,
        default as f32,
        Choice(names),
    )
}
impl Spec {
    pub(super) const fn fixed(self) -> Self {
        Spec {
            fixed: true,
            ..self
        }
    }
    pub(super) const fn later(self) -> Self {
        Spec {
            later: true,
            ..self
        }
    }
    /// The value `d` clicks away: a named setting, a switch, a key, or a
    /// share of the range.
    pub fn step(&self, value: f32, d: i32, fine: bool) -> f32 {
        let d = d.signum() as f32;
        match self.unit {
            Unit::Choice(names) => {
                let n = names.len() as f32;
                (value.round() + d).rem_euclid(n)
            }
            Unit::Switch if self.min == 0. && self.max == 1. => {
                if value >= 0.5 {
                    0.
                } else {
                    1.
                }
            }
            Unit::Steps(g) => {
                let size = if fine { g.fine } else { g.coarse };
                (((value / size).round() + d) * size).clamp(self.min, self.max)
            }
            Unit::Jack => (value.round() + d).clamp(self.min, self.max),
            Unit::Key => (value + d * if fine { 0.1 } else { 1. }).clamp(self.min, self.max),
            _ => {
                let size = if fine { 0.005 } else { 0.05 };
                self.value(self.norm(value) + d * size)
            }
        }
    }
    /// Values between two settings mean nothing.
    pub fn stepped(&self) -> bool {
        matches!(self.unit, Unit::Choice(_) | Unit::Jack)
    }
    /// As `value`, on one of the named settings where there are some.
    pub fn land(&self, norm: f32) -> f32 {
        let v = self.value(norm);
        if self.stepped() {
            v.round()
        } else {
            v
        }
    }
    /// Steps from one end to the other, zero for a continuous control.
    pub fn steps(&self) -> u32 {
        match self.unit {
            Unit::Switch => 1,
            Unit::Choice(names) => names.len() as u32 - 1,
            Unit::Jack => self.max as u32,
            _ => 0,
        }
    }
    pub fn norm(&self, value: f32) -> f32 {
        let v = value.clamp(self.min, self.max);
        if self.log {
            (v / self.min).xln() / (self.max / self.min).xln()
        } else {
            (v - self.min) / (self.max - self.min)
        }
        .clamp(0., 1.)
    }
    pub fn value(&self, norm: f32) -> f32 {
        let n = norm.clamp(0., 1.);
        if self.log {
            self.min * (self.max / self.min).xpowf(n)
        } else {
            self.min + (self.max - self.min) * n
        }
        .clamp(self.min, self.max)
    }
    pub fn show(&self, v: f32) -> String {
        match self.unit {
            Unit::Db => format!("{v:.1} dB"),
            Unit::Hz if v >= 1000. => format!("{:.2} kHz", v / 1000.),
            Unit::Hz if v < 20. => format!("{v:.2} Hz"),
            Unit::Hz => format!("{v:.0} Hz"),
            Unit::Ms => format!("{v:.1} ms"),
            Unit::Percent => format!("{:.1}%", v * 100.),
            Unit::Ratio => format!("{v:.1}:1"),
            Unit::Number => format!("{v:.2}"),
            Unit::Beats => {
                let text = format!("{:.3}", fx::division(v));
                format!("{} beat", text.trim_end_matches('0').trim_end_matches('.'))
            }
            Unit::Semitones => format!("{v:+.1} st"),
            Unit::Switch => if v >= 0.5 { "On" } else { "Off" }.into(),
            Unit::Seconds => format!("{v:.2} s"),
            Unit::Bars => catalog::length(v),
            Unit::Key => catalog::key(v),
            Unit::Steps(g) if *g == KEYS => catalog::key(v.round()),
            Unit::Steps(g) if self.min < 0. && v != 0. => {
                format!("{v:+.*} {}", g.digits, g.suffix)
            }
            Unit::Steps(g) => format!("{v:.*} {}", g.digits, g.suffix),
            Unit::Jack => match super::io::Jack::of_code(v) {
                Some(jack) => jack.label(),
                None => "None".into(),
            },
            Unit::Choice(names) => names[(v.round().max(0.) as usize).min(names.len() - 1)].into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Gain,
    Lowpass,
    Bandpass,
    Highpass,
    Drive,
    Eq,
    Compressor,
    Reverb,
    Limiter,
    Split,
    Chorus,
    Flanger,
    Phaser,
    Tremolo,
    Echo,
    Stereo,
    Crusher,
    RingMod,
    FreqShift,
    Pitch,
    Gate,
    Transient,
    EqPlus,
    CompPlus,
    Multiband,
    DeEsser,
    UpDown,
    Expander,
    TruePeak,
    ReverbPlus,
    Convolver,
    DelayPlus,
    DualDelay,
    PingPong,
    FourTap,
    Resonator,
    Saturator,
    Folder,
    Amp,
    Rotary,
    Vocoder,
    FreqSplit,
    HarmonicSplit,
    TransientSplit,
    LoudSplit,
    Freeze,
    PitchPlus,
    Tool,
    Tone,
    Scope,
    Spectrum,
    Vector,
    /// A hosted plug-in. Not on any menu of kinds, as it takes one to have one.
    Plugin,
    Tuner,
    Isolator,
    Tilt,
    Emphasis,
    Nudge,
    Places,
    PitchFollower,
    FilterPair,
    Ladder,
    Comb,
    Contour,
    BandSplit,
    /// An effect outside of the computer.
    HardwareFx,
    /// An instrument outside of the computer, played by the track's notes.
    HardwareSynth,
    /// One branch of a container with layers. Not on any menu, as it is
    /// nothing outside of one.
    Layer,
    Layers,
    Selector,
    Chain,
    TwoWay,
    MidSide,
    LeftRight,
    Corners,
    /// Another track or a bus, brought in here.
    Receiver,
    Blur,
    Offset,
    Clipper,
    Passive,
    Mids,
    /// A clock that leaves as pulses of a voltage.
    VoltClock,
    /// An instrument outside that is played with voltages.
    VoltSynth,
    /// One knob as a voltage.
    VoltOut,
    /// Knobs that are sent as controllers to a MIDI port.
    MidiControl,
    /// A program, a song and a clock for a MIDI port.
    MidiProgram,
    MidiSong,
    MidiClock,
    ChannelKey,
}
use Unit::*;
const MIX: Spec = lin("Mix", 0., 1., 1., Percent);
const FILTER: &[Spec] = &[
    MIX,
    log("Cutoff", 20., 20000., 1000., Hz),
    log("Q", 0.3, 12., 0.707, Number),
];
impl Kind {
    /// Menu order. Files store names, so this may grow; Split stays last.
    pub const ALL: [Kind; 87] = [
        Kind::Gain,
        Kind::Lowpass,
        Kind::Bandpass,
        Kind::Highpass,
        Kind::Drive,
        Kind::Eq,
        Kind::Compressor,
        Kind::Reverb,
        Kind::Limiter,
        Kind::Chorus,
        Kind::Flanger,
        Kind::Phaser,
        Kind::Tremolo,
        Kind::Echo,
        Kind::Stereo,
        Kind::Crusher,
        Kind::RingMod,
        Kind::FreqShift,
        Kind::Pitch,
        Kind::Gate,
        Kind::Transient,
        Kind::EqPlus,
        Kind::CompPlus,
        Kind::Multiband,
        Kind::DeEsser,
        Kind::UpDown,
        Kind::Expander,
        Kind::TruePeak,
        Kind::ReverbPlus,
        Kind::Convolver,
        Kind::DelayPlus,
        Kind::DualDelay,
        Kind::PingPong,
        Kind::FourTap,
        Kind::Resonator,
        Kind::Saturator,
        Kind::Folder,
        Kind::Amp,
        Kind::Rotary,
        Kind::Vocoder,
        Kind::Freeze,
        Kind::PitchPlus,
        Kind::Tool,
        Kind::Tone,
        Kind::Scope,
        Kind::Spectrum,
        Kind::Vector,
        Kind::Tuner,
        Kind::Isolator,
        Kind::Tilt,
        Kind::Emphasis,
        Kind::Nudge,
        Kind::Places,
        Kind::PitchFollower,
        Kind::FilterPair,
        Kind::Ladder,
        Kind::Comb,
        Kind::Contour,
        Kind::HardwareFx,
        Kind::HardwareSynth,
        Kind::Blur,
        Kind::Offset,
        Kind::Clipper,
        Kind::Passive,
        Kind::Mids,
        Kind::VoltClock,
        Kind::VoltSynth,
        Kind::VoltOut,
        Kind::MidiControl,
        Kind::MidiProgram,
        Kind::MidiSong,
        Kind::MidiClock,
        Kind::ChannelKey,
        Kind::BandSplit,
        Kind::Layers,
        Kind::Selector,
        Kind::Chain,
        Kind::TwoWay,
        Kind::MidSide,
        Kind::LeftRight,
        Kind::Corners,
        Kind::Receiver,
        Kind::FreqSplit,
        Kind::HarmonicSplit,
        Kind::TransientSplit,
        Kind::LoudSplit,
        Kind::Split,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Kind::Gain => "Gain",
            Kind::Lowpass => "Low-pass",
            Kind::Bandpass => "Band-pass",
            Kind::Highpass => "High-pass",
            Kind::Drive => "Drive",
            Kind::Eq => "EQ",
            Kind::Compressor => "Comp",
            Kind::Reverb => "Reverb",
            Kind::Limiter => "Limiter",
            Kind::Split => "Split",
            Kind::Chorus => "Chorus",
            Kind::Flanger => "Flanger",
            Kind::Phaser => "Phaser",
            Kind::Tremolo => "Tremolo",
            Kind::Echo => "Echo",
            Kind::Stereo => "Stereo",
            Kind::Crusher => "Crusher",
            Kind::RingMod => "Ring mod",
            Kind::FreqShift => "Freq shift",
            Kind::Pitch => "Pitch",
            Kind::Gate => "Gate",
            Kind::Transient => "Transient",
            Kind::EqPlus => "EQ+",
            Kind::CompPlus => "Comp+",
            Kind::Multiband => "Multiband",
            Kind::DeEsser => "De-esser",
            Kind::UpDown => "Up/down",
            Kind::Expander => "Expander",
            Kind::TruePeak => "True peak",
            Kind::ReverbPlus => "Reverb+",
            Kind::Convolver => "Convolver",
            Kind::DelayPlus => "Delay+",
            Kind::DualDelay => "Dual echo",
            Kind::PingPong => "Ping-pong",
            Kind::FourTap => "Four-tap",
            Kind::Resonator => "Resonator",
            Kind::Saturator => "Saturator",
            Kind::Folder => "Folder",
            Kind::Amp => "Amp",
            Kind::Rotary => "Rotary",
            Kind::Vocoder => "Vocoder",
            Kind::FreqSplit => "FFT bands",
            Kind::HarmonicSplit => "Harmonic",
            Kind::TransientSplit => "Hit/tone",
            Kind::LoudSplit => "Loudness",
            Kind::Freeze => "Freeze",
            Kind::PitchPlus => "Pitch+",
            Kind::Tool => "Tool",
            Kind::Tone => "Test tone",
            Kind::Scope => "Scope",
            Kind::Spectrum => "Spectrum",
            Kind::Vector => "Vector",
            Kind::Plugin => "Plug-in",
            Kind::Tuner => "Tuner",
            Kind::Isolator => "Isolator",
            Kind::Tilt => "Tilt EQ",
            Kind::Emphasis => "Emphasis",
            Kind::Nudge => "Nudge",
            Kind::Places => "L/R pan",
            Kind::PitchFollower => "Pitch osc",
            Kind::FilterPair => "Twin filt",
            Kind::Ladder => "Ladder",
            Kind::Comb => "Comb",
            Kind::Contour => "Contour",
            Kind::BandSplit => "Three-way",
            Kind::HardwareFx => "HW effect",
            Kind::HardwareSynth => "HW synth",
            Kind::Layer => "Layer",
            Kind::Layers => "FX layers",
            Kind::Selector => "FX select",
            Kind::Chain => "Chain",
            Kind::TwoWay => "Two-way",
            Kind::MidSide => "M/S split",
            Kind::LeftRight => "L/R split",
            Kind::Corners => "XY effect",
            Kind::Receiver => "Receiver",
            Kind::Blur => "Blur",
            Kind::Offset => "Offset",
            Kind::Clipper => "Clipper",
            Kind::Passive => "Broad EQ",
            Kind::Mids => "Mid EQ",
            Kind::VoltClock => "CV clock",
            Kind::VoltSynth => "CV synth",
            Kind::VoltOut => "CV out",
            Kind::MidiControl => "CC send",
            Kind::MidiProgram => "Program",
            Kind::MidiSong => "Song sel",
            Kind::MidiClock => "MIDI clk",
            Kind::ChannelKey => "Ch key",
        }
    }
    /// Positions are part of the file format.
    pub fn specs(self) -> &'static [Spec] {
        match self {
            Kind::Gain => {
                const {
                    &[
                        lin("Gain", -60., 24., 0., Db),
                        lin("Balance", -1., 1., 0., Number),
                        lin("Width", 0., 2., 1., Percent),
                    ]
                }
            }
            Kind::Lowpass | Kind::Bandpass | Kind::Highpass => FILTER,
            Kind::Drive => {
                const {
                    &[
                        MIX,
                        lin("Drive", 0., 36., 6., Db),
                        lin("Output", -36., 12., 0., Db),
                    ]
                }
            }
            Kind::Eq => {
                const {
                    &[
                        MIX,
                        log("Low freq", 20., 2000., 120., Hz),
                        lin("Low gain", -24., 24., 0., Db),
                        log("Low Q", 0.3, 12., 0.707, Number),
                        log("Peak freq", 20., 20000., 1000., Hz),
                        lin("Peak gain", -24., 24., 0., Db),
                        log("Peak Q", 0.3, 12., 0.707, Number),
                        log("High freq", 500., 20000., 8000., Hz),
                        lin("High gain", -24., 24., 0., Db),
                        log("High Q", 0.3, 12., 0.707, Number),
                    ]
                }
            }
            Kind::Compressor => {
                const {
                    &[
                        MIX,
                        lin("Threshold", -60., 0., -18., Db),
                        log("Ratio", 1., 20., 3., Ratio),
                        log("Attack", 0.1, 200., 10., Ms),
                        log("Release", 5., 2000., 120., Ms),
                        lin("Knee", 0., 24., 6., Db),
                        lin("Makeup", 0., 24., 0., Db),
                        keyed::LISTEN,
                        keyed::LINE_UP,
                    ]
                }
            }
            Kind::Reverb => {
                const {
                    &[
                        lin("Mix", 0., 1., 0.25, Percent),
                        lin("Size", 0., 1., 0.6, Percent),
                        lin("Damping", 0., 1., 0.4, Percent),
                        lin("Pre-delay", 0., 200., 12., Ms),
                        lin("Width", 0., 1., 1., Percent),
                    ]
                }
            }
            // No dry path: the ceiling must hold for the whole signal.
            Kind::Limiter => {
                const {
                    &[
                        lin("Ceiling", -24., 0., -1., Db),
                        lin("Input", 0., 24., 0., Db),
                        log("Release", 5., 1000., 80., Ms),
                    ]
                }
            }
            Kind::Split => const { &[MIX, log("Crossover", 40., 16000., 800., Hz)] },
            Kind::Plugin => const { &[MIX] },
            _ => match fx::specs(self) {
                [] => catalog::specs(self),
                specs => specs,
            },
        }
    }
    /// Whether the rack blends the dry signal in by the first parameter.
    fn mixes(self) -> bool {
        !matches!(self, Kind::Gain | Kind::Limiter) && catalog::blends(self)
    }
    /// The chains this kind feeds, when they are fixed by what it does. A
    /// plain split has its own choice of routings.
    pub fn parts(self) -> &'static [&'static str] {
        catalog::parts(self)
    }
    pub fn splits(self) -> bool {
        self == Kind::Split || !self.parts().is_empty()
    }
    /// Places inside of a device that works without them: what is found there
    /// belongs to its echo or to its wet signal alone.
    pub fn slots(self) -> &'static [&'static str] {
        nest::slots(self)
    }
    /// The one chain of this kind holds layers that sound side by side.
    pub fn layered(self) -> bool {
        matches!(self, Kind::Layers | Kind::Selector)
    }
}

/// How a split feeds its chains. Chain outputs are always summed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Routing {
    /// Every chain gets the input at 1/chains, so empty chains are transparent.
    #[default]
    Parallel,
    MidSide,
    LeftRight,
    /// Low and high bands around the crossover.
    Bands,
}
impl Routing {
    pub const ALL: [Routing; 4] = [
        Routing::Parallel,
        Routing::MidSide,
        Routing::LeftRight,
        Routing::Bands,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Routing::Parallel => "Parallel",
            Routing::MidSide => "Mid / side",
            Routing::LeftRight => "Left / right",
            Routing::Bands => "Low / high",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(from = "stored::Stored")]
pub struct Module {
    /// Stable modulation address, unique within the patch.
    pub id: u16,
    pub on: bool,
    pub kind: Kind,
    pub params: Vec<f32>,
    pub routing: Routing,
    pub chains: Vec<Vec<Module>>,
    /// A recording of a space, for the convolver. Stored with the sound.
    pub impulse: Option<impulse::Impulse>,
    pub hosted: Option<Box<super::plugins::Plugin>>,
    /// Deactivated, with everything nested in it.
    pub off: bool,
    /// Where a hardware instrument gets its notes. None is a port of the
    /// program's own.
    pub port: Option<String>,
    /// Where a receiver takes its sound from.
    pub tap: Option<super::plugins::Tap>,
    /// What the user calls it, above all a layer. Empty if nothing.
    pub name: String,
    /// What the oscillator behind it needs to be in tune.
    pub tuning: Option<volts::tuning::Tuning>,
}
impl Module {
    pub fn new(kind: Kind) -> Self {
        Self {
            id: 0,
            on: true,
            kind,
            params: kind.specs().iter().map(|s| s.default).collect(),
            routing: Routing::Parallel,
            chains: match kind {
                Kind::Split => vec![vec![]; 2],
                _ => vec![vec![]; kind.parts().len()],
            },
            impulse: None,
            hosted: None,
            off: false,
            port: None,
            tap: None,
            name: String::new(),
            tuning: None,
        }
    }
    fn count(&self) -> usize {
        1 + self.chains.iter().map(|c| count(c)).sum::<usize>()
    }
}
fn count(list: &[Module]) -> usize {
    list.iter().map(Module::count).sum()
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Clock {
    /// Cycles per second.
    Hz(f32),
    /// Beats per cycle, following the session tempo.
    Beats(f32),
}
impl Clock {
    fn valid(self) -> bool {
        match self {
            Clock::Hz(v) => (0.01..=20.).contains(&v),
            Clock::Beats(v) => (0.0625..=64.).contains(&v),
        }
    }
    fn cycles_per_frame(self, bpm: Bpm, rate: Rate) -> f64 {
        match self {
            Clock::Hz(v) => v as f64 / rate.f64(),
            Clock::Beats(v) => bpm.f64() / (60. * rate.f64() * v as f64),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Shape {
    Sine,
    Triangle,
    Saw,
    Square,
}
impl Shape {
    #[cfg(test)]
    pub const ALL: [Shape; 4] = [Shape::Sine, Shape::Triangle, Shape::Saw, Shape::Square];
    fn at(self, phase: f64) -> f32 {
        let p = phase.rem_euclid(1.) as f32;
        match self {
            Shape::Sine => (std::f32::consts::TAU * p).xsin(),
            Shape::Triangle => 1. - 4. * ((p + 0.25).fract() - 0.5).abs(),
            Shape::Saw => 2. * p - 1.,
            Shape::Square if p < 0.5 => 1.,
            Shape::Square => -1.,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lfo {
    pub shape: Shape,
    pub clock: Clock,
    /// Starting phase in cycles.
    pub phase: f32,
}
impl Default for Lfo {
    fn default() -> Self {
        Self {
            shape: Shape::Sine,
            clock: Clock::Beats(4.),
            phase: 0.,
        }
    }
}

/// Peak follower on the audio entering the patch.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Follower {
    pub attack_ms: f32,
    pub release_ms: f32,
    pub gain_db: f32,
}
impl Default for Follower {
    fn default() -> Self {
        Self {
            attack_ms: 5.,
            release_ms: 150.,
            gain_db: 0.,
        }
    }
}

/// Repeatable stepped random; `smooth` is the glide's share of each step.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Random {
    pub clock: Clock,
    pub smooth: f32,
    pub seed: u32,
}
impl Default for Random {
    fn default() -> Self {
        Self {
            clock: Clock::Beats(1.),
            smooth: 0.2,
            seed: 1,
        }
    }
}
impl Random {
    pub(in crate::audio) fn at(&self, cycles: f64) -> f32 {
        let step = cycles.floor();
        let glide = (cycles - step) as f32;
        let value = |i: u64| {
            // SplitMix64: any step can be read without running the sequence.
            let mut z = ((self.seed as u64) << 32 ^ i).wrapping_add(0x9e37_79b9_7f4a_7c15);
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            ((z ^ (z >> 31)) >> 40) as f32 / (1u32 << 23) as f32 - 1.
        };
        let step = step as u64;
        let now = value(step);
        if glide >= self.smooth || step == 0 {
            return now;
        }
        let t = glide / self.smooth;
        let old = value(step - 1);
        old + (now - old) * t * t * (3. - 2. * t)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Source {
    Lfo1,
    Lfo2,
    Follower,
    Random,
    Macro1,
    Macro2,
    Macro3,
    Macro4,
}
impl Source {
    pub const ALL: [Source; 8] = [
        Source::Lfo1,
        Source::Lfo2,
        Source::Follower,
        Source::Random,
        Source::Macro1,
        Source::Macro2,
        Source::Macro3,
        Source::Macro4,
    ];
}

/// Adds `depth * source` to a parameter's position within its range.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Route {
    pub source: Source,
    pub module: u16,
    pub param: u8,
    pub depth: f32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Patch {
    /// Off by default: an untouched track is passed through bit for bit.
    pub enabled: bool,
    pub modules: Vec<Module>,
    pub routes: Vec<Route>,
    pub macros: [f32; 4],
    pub lfos: [Lfo; 2],
    pub follower: Follower,
    pub random: Random,
    /// Highest address of a removed module. Nothing new takes it, so what
    /// was meant for the old module never reaches a different one.
    #[serde(skip_serializing_if = "unused")]
    pub retired: u16,
    /// Pages of remote controls for its modules.
    #[serde(skip_serializing_if = "crate::session::control::Book::is_empty")]
    pub remotes: crate::session::control::Book,
}
fn unused(id: &u16) -> bool {
    *id == 0
}

pub const PRESETS: [&str; 4] = ["Glue", "Wide motion", "Deep space", "Split bands"];

impl Patch {
    pub fn valid(&self) -> bool {
        fn check(list: &[Module], depth: usize, layers: bool, ids: &mut Vec<u16>) -> bool {
            (list.is_empty() || depth <= MAX_DEPTH)
                && list.iter().all(|m| {
                    let specs = m.kind.specs();
                    let chains = if m.kind == Kind::Split {
                        (1..=MAX_CHAINS).contains(&m.chains.len())
                            && (m.routing == Routing::Parallel || m.chains.len() == 2)
                    } else {
                        let slots = nest::first_slots(m.kind)..=m.kind.slots().len();
                        let known = m.chains.len() == m.kind.parts().len()
                            || *slots.end() > 0 && slots.contains(&m.chains.len());
                        known && m.routing == Routing::Parallel
                    };
                    let fresh = ids.len() < MAX_MODULES && !ids.contains(&m.id);
                    ids.push(m.id);
                    // Range checks also reject NaN.
                    fresh
                        && chains
                        && (m.kind == Kind::Layer) == layers
                        && nest::valid(m)
                        && (m.impulse.is_none() || m.kind == Kind::Convolver)
                        && hosted::valid(m)
                        && m.port.as_ref().is_none_or(|p| {
                            (m.kind == Kind::HardwareSynth || midi_out::sends(m.kind))
                                && p.len() <= outboard::PORT
                        })
                        && m.tuning
                            .as_ref()
                            .is_none_or(|t| m.kind == Kind::VoltSynth && t.valid())
                        && m.params.len() == specs.len()
                        && m.params
                            .iter()
                            .zip(specs)
                            .all(|(v, s)| (s.min..=s.max).contains(v))
                        && m.chains
                            .iter()
                            .all(|c| check(c, depth + 1, m.kind.layered(), ids))
                })
        }
        let f = &self.follower;
        self.remotes.valid()
            && check(&self.modules, 1, false, &mut vec![])
            && self.routes.len() <= MAX_ROUTES
            && self.routes.iter().all(|r| {
                (-1. ..=1.).contains(&r.depth)
                    && self
                        .index_of(r.module)
                        .and_then(|i| self.module(i))
                        .is_some_and(|m| (r.param as usize) < m.params.len())
            })
            && self.macros.iter().all(|v| (0. ..=1.).contains(v))
            && self
                .lfos
                .iter()
                .all(|l| l.clock.valid() && (0. ..=1.).contains(&l.phase))
            && (0.1..=1000.).contains(&f.attack_ms)
            && (1. ..=5000.).contains(&f.release_ms)
            && (-24. ..=48.).contains(&f.gain_db)
            && self.random.clock.valid()
            && (0. ..=1.).contains(&self.random.smooth)
    }

    /// Modules are addressed in reading order: each one, then its chains.
    pub fn len(&self) -> usize {
        count(&self.modules)
    }
    pub fn is_empty(&self) -> bool {
        self.modules.is_empty()
    }
    pub fn module(&self, i: usize) -> Option<&Module> {
        fn find<'a>(list: &'a [Module], left: &mut usize) -> Option<&'a Module> {
            for m in list {
                if *left == 0 {
                    return Some(m);
                }
                *left -= 1;
                for c in &m.chains {
                    if let Some(m) = find(c, left) {
                        return Some(m);
                    }
                }
            }
            None
        }
        find(&self.modules, &mut { i })
    }
    pub fn module_mut(&mut self, i: usize) -> Option<&mut Module> {
        let (list, at) = locate(&mut self.modules, i)?;
        Some(&mut list[at])
    }
    pub fn index_of(&self, id: u16) -> Option<usize> {
        // Reading order makes this quadratic, but patches are at most 32 long.
        (0..self.len()).find(|&i| self.module(i).is_some_and(|m| m.id == id))
    }
    fn adopt(&self, mut m: Module) -> Result<Module> {
        if m.count() > 1 {
            return self.adopt_all(m);
        }
        ensure!(self.len() < MAX_MODULES, "Patch is full");
        let free = |id: &u16| self.index_of(*id).is_none();
        let first = if self.retired > 0 {
            self.retired.saturating_add(1)
        } else {
            0
        };
        m.id = (first..=u16::MAX)
            .find(free)
            .or_else(|| (0..=u16::MAX).find(free))
            .unwrap();
        Ok(m)
    }
    /// Insert a single module after another one, or at the end of the main
    /// chain. Returns its index.
    pub fn insert(&mut self, after: Option<usize>, m: Module) -> Result<usize> {
        let m = self.adopt(m)?;
        let id = m.id;
        match after.and_then(|i| locate(&mut self.modules, i)) {
            Some((list, at)) => list.insert(at + 1, m),
            None => self.modules.push(m),
        }
        Ok(self.index_of(id).unwrap())
    }
    /// Add all modules of another sound at the end, under addresses that no
    /// curve or route here uses. The first sound of an empty one brings its
    /// modulation along, which has to be the same for all modules of a sound.
    /// Returns the address that each had and the one it has here.
    pub fn append(&mut self, other: &Patch) -> Result<Vec<(u16, u16)>> {
        fn renew(m: &mut Module, next: &mut dyn FnMut() -> u16, ids: &mut Vec<(u16, u16)>) {
            let id = next();
            ids.push((m.id, id));
            m.id = id;
            let inner = m.chains.iter_mut().flatten();
            inner.for_each(|m| renew(m, next, ids));
        }
        ensure!(self.len() + other.len() <= MAX_MODULES, "Patch is full");
        let bare = self.is_empty();
        let mut at = self.retired as u32 + u32::from(self.retired > 0);
        let used: Vec<u16> = (0..self.len())
            .filter_map(|i| Some(self.module(i)?.id))
            .collect();
        let mut next = || {
            while used.contains(&(at as u16)) {
                at += 1;
            }
            at += 1;
            (at - 1) as u16
        };
        let mut new = other.modules.clone();
        let mut ids = vec![];
        for m in &mut new {
            renew(m, &mut next, &mut ids);
        }
        let id = |old: u16| ids.iter().find(|x| x.0 == old).map(|x| x.1);
        self.modules.extend(new);
        for page in other.remotes.0.iter().filter(|p| id(p.module).is_some()) {
            let mut page = page.clone();
            page.module = id(page.module).unwrap_or_default();
            for slot in page.slots.iter_mut().flatten() {
                if let Param::Module { module, .. } = &mut slot.param {
                    *module = id(*module).unwrap_or(*module);
                }
            }
            self.remotes.0.push(page);
        }
        if bare {
            self.enabled = other.enabled;
            self.macros = other.macros;
            self.lfos.clone_from(&other.lfos);
            self.follower.clone_from(&other.follower);
            self.random.clone_from(&other.random);
            self.routes = other.routes.clone();
            self.routes.retain_mut(|r| match id(r.module) {
                Some(new) => {
                    r.module = new;
                    true
                }
                None => false,
            });
        }
        ensure!(self.valid(), "These devices do not fit here");
        Ok(ids)
    }
    /// Append a single module to one of a split's chains.
    pub fn nest(&mut self, split: usize, chain: usize, m: Module) -> Result<usize> {
        let m = self.adopt(self.fit(split, m)?)?;
        let id = m.id;
        let list = self
            .module_mut(split)
            .and_then(|m| m.room(chain))
            .ok_or_else(|| anyhow::anyhow!("Select a split module"))?;
        list.push(m);
        Ok(self.index_of(id).unwrap())
    }
    /// Remove a module with everything nested in it.
    pub fn remove(&mut self, i: usize) -> Option<Module> {
        let (list, at) = locate(&mut self.modules, i)?;
        let m = list.remove(at);
        // Address zero is spared by counting from one.
        fn highest(m: &Module) -> u16 {
            let inner = m.chains.iter().flatten().map(highest).max();
            m.id.max(inner.unwrap_or(0)).max(1)
        }
        self.retired = self.retired.max(highest(&m));
        self.rest_loops();
        self.prune();
        Some(m)
    }
    /// Move a module within its chain. Returns its new index.
    pub fn shift(&mut self, i: usize, d: i32) -> Option<usize> {
        let (list, at) = locate(&mut self.modules, i)?;
        let to = (at as i64 + d as i64).clamp(0, list.len() as i64 - 1) as usize;
        let m = list.remove(at);
        let id = m.id;
        list.insert(to, m);
        self.index_of(id)
    }
    /// Drop routes whose module is gone.
    pub fn prune(&mut self) {
        let mut routes = std::mem::take(&mut self.routes);
        routes.retain(|r| self.index_of(r.module).is_some());
        self.routes = routes;
    }

    /// Factory patch by position in `PRESETS`; anything else is empty.
    pub fn preset(i: usize) -> Self {
        fn module(id: u16, kind: Kind, set: &[(usize, f32)]) -> Module {
            let mut m = Module::new(kind);
            m.id = id;
            for &(p, v) in set {
                m.params[p] = v;
            }
            m
        }
        fn split(id: u16, routing: Routing, chains: Vec<Vec<Module>>) -> Module {
            Module {
                id,
                routing,
                chains,
                ..Module::new(Kind::Split)
            }
        }
        let route = |source, module, param, depth| Route {
            source,
            module,
            param,
            depth,
        };
        let mut p = Self {
            enabled: i < PRESETS.len(),
            ..Self::default()
        };
        match i {
            0 => {
                p.modules = vec![
                    module(0, Kind::Eq, &[(1, 90.), (2, 1.5), (7, 9000.), (8, 1.)]),
                    module(
                        1,
                        Kind::Compressor,
                        &[(1, -20.), (2, 2.), (3, 20.), (6, 2.)],
                    ),
                    module(2, Kind::Limiter, &[]),
                ];
                p.routes = vec![route(Source::Macro1, 1, 1, -0.4)];
            }
            1 => {
                p.modules = vec![
                    module(0, Kind::Lowpass, &[(1, 3200.), (2, 1.2)]),
                    split(
                        1,
                        Routing::MidSide,
                        vec![vec![], vec![module(2, Kind::Gain, &[(0, 2.)])]],
                    ),
                    module(3, Kind::Limiter, &[]),
                ];
                p.routes = vec![
                    route(Source::Lfo1, 0, 1, 0.15),
                    route(Source::Random, 2, 0, 0.05),
                    route(Source::Macro1, 0, 2, 0.4),
                ];
            }
            2 => {
                p.modules = vec![
                    split(
                        0,
                        Routing::Parallel,
                        vec![
                            vec![],
                            vec![
                                module(1, Kind::Highpass, &[(1, 250.)]),
                                module(2, Kind::Reverb, &[(0, 1.), (1, 0.85), (3, 30.)]),
                            ],
                        ],
                    ),
                    module(3, Kind::Limiter, &[(1, 3.)]),
                ];
                p.routes = vec![
                    route(Source::Lfo2, 2, 2, 0.15),
                    route(Source::Macro1, 2, 1, 0.15),
                ];
                p.lfos[1].clock = Clock::Hz(0.1);
            }
            3 => {
                p.modules = vec![
                    split(
                        0,
                        Routing::Bands,
                        vec![
                            vec![module(1, Kind::Compressor, &[(1, -24.), (2, 4.)])],
                            vec![module(2, Kind::Drive, &[(0, 0.5), (1, 9.), (2, -4.)])],
                        ],
                    ),
                    module(3, Kind::Limiter, &[]),
                ];
                p.routes = vec![
                    route(Source::Follower, 2, 1, 0.2),
                    route(Source::Macro1, 0, 1, 0.3),
                ];
            }
            _ => {}
        }
        p
    }

    /// Standalone preset file contents.
    pub fn to_json(&self) -> Result<Vec<u8>> {
        ensure!(self.valid(), "Invalid sound patch");
        Ok(serde_json::to_vec_pretty(self)?)
    }
    pub fn from_json(data: &[u8]) -> Result<Self> {
        ensure!(data.len() <= MAX_PRESET, "Sound preset is too large");
        let p: Self = serde_json::from_slice(data)?;
        ensure!(p.valid(), "Invalid sound preset");
        Ok(p)
    }
}

/// The chain holding module `i`, and its position there.
fn locate(list: &mut Vec<Module>, i: usize) -> Option<(&mut Vec<Module>, usize)> {
    let mut left = i;
    for j in 0..list.len() {
        if left == 0 {
            return Some((list, j));
        }
        let size = list[j].count();
        if left < size {
            left -= 1;
            for k in 0..list[j].chains.len() {
                let n = count(&list[j].chains[k]);
                if left < n {
                    return locate(&mut list[j].chains[k], left);
                }
                left -= n;
            }
            return None;
        }
        left -= size;
    }
    None
}

fn amp(db: f32) -> f32 {
    10f32.xpowf(db / 20.)
}
/// One-pole coefficient per sample.
fn pole(rate: Rate, ms: f32) -> f32 {
    1. - (-1000. / (ms * rate.f32())).xexp()
}
/// Remove denormals from recursive state.
fn flush(x: f32) -> f32 {
    if x.abs() < 1e-20 {
        0.
    } else {
        x
    }
}

/// Trapezoidal state-variable filter (Simper). Unlike a direct-form biquad it
/// stays stable while its coefficients are modulated.
#[derive(Clone, Copy, Default)]
struct Svf {
    a: [f32; 3],
    m: [f32; 3],
    state: [[f32; 2]; 2],
}
impl Svf {
    fn tune(&mut self, rate: Rate, hz: f32, shift: f32, k: f32, m: [f32; 3]) {
        let rate = rate.f32();
        let g = (std::f32::consts::PI * hz.min(rate * 0.45) / rate).xtan() * shift;
        let a = 1. / (1. + g * (g + k));
        self.a = [a, g * a, g * g * a];
        self.m = m;
    }
    fn pass(&mut self, rate: Rate, kind: Kind, hz: f32, q: f32) {
        let k = 1. / q;
        let m = match kind {
            Kind::Bandpass => [0., k, 0.],
            Kind::Highpass => [1., -k, -1.],
            _ => [0., 0., 1.],
        };
        self.tune(rate, hz, 1., k, m);
    }
    fn bell(&mut self, rate: Rate, hz: f32, db: f32, q: f32) {
        let a = 10f32.xpowf(db / 40.);
        let k = 1. / (q * a);
        self.tune(rate, hz, 1., k, [1., k * (a * a - 1.), 0.]);
    }
    fn shelf(&mut self, rate: Rate, high: bool, hz: f32, db: f32, q: f32) {
        let a = 10f32.xpowf(db / 40.);
        let k = 1. / q;
        if high {
            let m = [a * a, k * (1. - a) * a, 1. - a * a];
            self.tune(rate, hz, a.sqrt(), k, m);
        } else {
            let m = [1., k * (a - 1.), a * a - 1.];
            self.tune(rate, hz, 1. / a.sqrt(), k, m);
        }
    }
    fn run(&mut self, ch: usize, x: f32) -> f32 {
        let s = &mut self.state[ch];
        let v3 = x - s[1];
        let v1 = self.a[0] * s[0] + self.a[1] * v3;
        let v2 = s[1] + self.a[1] * s[0] + self.a[2] * v3;
        *s = [flush(2. * v1 - s[0]), flush(2. * v2 - s[1])];
        self.m[0] * x + self.m[1] * v1 + self.m[2] * v2
    }
}

struct Line {
    data: Box<[f32]>,
    at: usize,
    low: f32,
}
impl Line {
    fn new(n: usize) -> Self {
        Self {
            data: vec![0.; n].into(),
            at: 0,
            low: 0.,
        }
    }
    fn write(&mut self, x: f32) {
        self.data[self.at] = flush(x);
        self.at = (self.at + 1) % self.data.len();
    }
    fn comb(&mut self, x: f32, feedback: f32, damp: &even::Dull) -> f32 {
        let y = self.data[self.at];
        let back = damp.next(&mut self.low, y);
        self.write(x + back * feedback);
        y
    }
    fn allpass(&mut self, x: f32) -> f32 {
        let y = self.data[self.at];
        self.write(x + y * 0.5);
        y - x
    }
}

/// Schroeder-Moorer reverb with the Freeverb tunings scaled to the rate.
struct Reverb {
    pre: Line,
    combs: [[Line; 8]; 2],
    alls: [[Line; 4]; 2],
    /// How far the combs are damped, and what does it.
    damped: (f32, even::Dull),
    rate: Rate,
    /// With devices in its loop.
    late: Option<Box<rooms::Combs>>,
}
const COMBS: [usize; 8] = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
/// How long one of these, or an allpass, is on a side.
fn comb(n: usize, ch: usize, rate: Rate) -> usize {
    rate.of((n + ch * 23) * 480 / 441)
}
impl Reverb {
    fn new(rate: Rate) -> Self {
        let scale = |n: usize, ch: usize| Line::new(comb(n, ch, rate));
        let alls = [556, 441, 341, 225];
        Self {
            pre: Line::new(rate.usize() / 5 + 2),
            combs: [0, 1].map(|ch| COMBS.map(|n| scale(n, ch))),
            alls: [0, 1].map(|ch| alls.map(|n| scale(n, ch))),
            damped: (0., even::Dull::kept(0., rate)),
            rate,
            late: None,
        }
    }
    /// What damps the combs that far.
    fn damper(&mut self, damp: f32) -> even::Dull {
        if self.damped.0 != damp {
            self.damped = (damp, even::Dull::kept(damp, self.rate));
        }
        self.damped.1
    }
    /// What comes in now, behind the pre-delay.
    fn enter(&mut self, x: f32, delay: f32) -> f32 {
        let n = self.pre.data.len();
        let at = self.pre.at;
        self.pre.write(x);
        let whole = (delay as usize).min(n - 2);
        let a = self.pre.data[(at + n - whole) % n];
        let b = self.pre.data[(at + n - whole - 1) % n];
        a + (b - a) * (delay - whole as f32).clamp(0., 1.)
    }
    fn run(&mut self, x: f32, delay: f32, feedback: f32, damp: f32) -> [f32; 2] {
        let x = self.enter(x, delay);
        let damp = self.damper(damp);
        let mut out = [0.; 2];
        for (ch, y) in out.iter_mut().enumerate() {
            for c in &mut self.combs[ch] {
                *y += c.comb(x * 0.045, feedback, &damp);
            }
            for a in &mut self.alls[ch] {
                *y = a.allpass(*y);
            }
        }
        out
    }
}

enum Dsp {
    Gain,
    Filter(Svf),
    Drive,
    Eq([Svf; 3]),
    /// Current gain reduction in dB, and how far its key is heard instead.
    Compressor([f32; 2]),
    Reverb(Box<Reverb>),
    /// Current linear gain.
    Limiter(f32),
    Split(Box<Divider>, Routing),
    /// A container, whose chains are in `Proc::inner` like those of a split.
    Nest(Box<nest::Nest>),
    Fx(Fx),
    Device(Box<dyn Device>),
    /// Runs elsewhere, and only in whole blocks; see `hosted.rs`.
    Plugin,
    /// The device itself has its turn later, and this holds the tick for it; see
    /// `keyed.rs`.
    Away(Option<Tick>),
}

/// How a split makes its parts, and what keeps its chains in step.
struct Divider {
    low: Svf,
    /// Parts of a spectrum, for the kinds that listen that closely.
    spectral: Option<Box<spectral::Splitter>>,
    /// The crossover of a split into three plain bands.
    bands: Option<Box<bands::Bands>>,
    waits: Vec<Wait>,
}

/// A processor in a file of its own. `process` time is audio time: nothing
/// here may allocate, lock or fail.
trait Device: Send {
    /// Follow the parameters `p`, once before the frames of each tick.
    fn tick(&mut self, p: &[f32], t: &Tick);
    /// Process frames of the current tick in place. The rack takes care of
    /// the mix unless `catalog::blends` says otherwise.
    fn run(&mut self, p: &Ramp, buf: &mut [f32], cue: &Cue);
    /// As `run`, with devices in the way of what goes round again. They are
    /// given all of it at once, one call long.
    fn run_around(&mut self, p: &Ramp, buf: &mut [f32], cue: &Cue, _: nest::Around) {
        self.run(p, buf, cue);
    }
    /// Go through its loop in two halves from now on.
    fn round_trip(&mut self, _: rounds::Trip) {}
    /// These halves, if it does.
    fn trips(&mut self) -> Option<&mut dyn rounds::Trips> {
        None
    }
    /// For a delay that goes on from another one.
    fn echoes(&mut self) -> Option<&mut echoes::Echoes> {
        None
    }
    /// For a reverb that does.
    fn space(&mut self) -> Option<&mut space::Space> {
        None
    }
    /// For the one that gives the strip its key.
    fn strip_key(&mut self) -> Option<&mut keyed::ChannelKey> {
        None
    }
    /// Show levels that only the device knows.
    fn show(&mut self, _tap: &Tap) {}
    /// Reach the hardware that the device stands for.
    fn plug(&mut self, _way: &Arc<super::io::bay::Loop>) {}
    /// The same for the connectors that take its voltages.
    fn wire(&mut self, _hub: &Arc<super::io::volts::Hub>) {}
    /// The messages it wrote for a MIDI port, if it is one that does.
    fn letters(&mut self) -> Option<&mut Vec<super::midiout::letters::Letter>> {
        None
    }
}

struct Mod {
    source: usize,
    param: usize,
    depth: f32,
}

/// What a module needs whose settings move on every frame.
struct Swift {
    /// The settings on the frame that is worked out, and on the one before.
    now: Vec<f32>,
    last: Vec<f32>,
    /// What the rack's own modulation adds at both ends of the tick.
    adds: Vec<[f32; 2]>,
    /// The tick with the first frame it was called for.
    tick: Option<(Tick, u64)>,
    /// A setting was moved like that on the latest tick.
    on: bool,
}

/// One prepared module. `from` and `to` are the parameter values at the two
/// ends of the current tick; audible gains are ramped between them.
struct Proc {
    kind: Kind,
    /// Automated parameters by position.
    lines: Vec<(usize, Curve)>,
    base: Vec<f32>,
    norm: Vec<f32>,
    from: Vec<f32>,
    to: Vec<f32>,
    mods: Vec<Mod>,
    dsp: Dsp,
    /// What sounds inside of it, chain by chain.
    inner: Vec<Vec<Proc>>,
    id: u16,
    /// The values as set, while `to` is on its way to them.
    rest: Vec<f32>,
    /// Which of them were worked out from where their curve is.
    landed: Vec<bool>,
    /// Where those are meant to be that modulators of the track move gently.
    eased: Vec<Option<f32>>,
    moving: bool,
    /// Latency of everything before this module.
    lag: usize,
    /// Which of the rack's rings it listens to, instead of the channel's key.
    own: Option<usize>,
    /// Holds the dry signal back for the module's own latency.
    wait: Wait,
    tap: Option<Arc<Tap>>,
    /// Whoever looks at its key.
    over: Option<overheard::Over>,
    /// A follower that listens to what comes in here.
    ear: Option<Arc<Ear>>,
    /// For the kinds that `rush` knows.
    swift: Option<Box<Swift>>,
    /// What it listens to goes through others first.
    side: Option<Box<keyed::Side>>,
    /// It comes or goes.
    seam: Option<handed::Brim>,
    /// It was taken over from another rack: the song goes on for it, although
    /// it is new for the others.
    kept: bool,
    rate: Rate,
}
impl Proc {
    fn chain(list: &[Module], routes: &[Route], mut lag: usize, rate: Rate) -> Vec<Self> {
        let mut out = vec![];
        for m in list.iter().filter(|m| m.on) {
            out.push(Self::new(m, routes, lag, rate));
            lag += m.latency_at(rate);
        }
        out
    }
    fn new(m: &Module, routes: &[Route], lag: usize, rate: Rate) -> Self {
        let svf = Svf::default();
        let dsp = match m.kind {
            Kind::Gain => Dsp::Gain,
            Kind::Lowpass | Kind::Bandpass | Kind::Highpass => Dsp::Filter(svf),
            Kind::Drive => Dsp::Drive,
            Kind::Eq => Dsp::Eq([svf; 3]),
            Kind::Compressor => Dsp::Compressor([0.; 2]),
            Kind::Reverb => Dsp::Reverb(Box::new(Reverb::new(rate))),
            Kind::Limiter => Dsp::Limiter(1.),
            kind if nest::Nest::knows(kind) => Dsp::Nest(Box::new(nest::Nest::new(m, rate))),
            kind if kind.splits() => {
                let own = catalog::latency(kind, &m.params, rate);
                let slowest = m.latency_at(rate) - own;
                let waits = m.chains.iter().map(|c| Wait::new(slowest - latency(c, rate)));
                Dsp::Split(
                    Box::new(Divider {
                        low: svf,
                        bands: matches!(kind, Kind::BandSplit | Kind::TwoWay)
                            .then(|| Box::new(bands::Bands::new(kind, &m.params, rate))),
                        spectral: (!matches!(kind, Kind::Split | Kind::BandSplit | Kind::TwoWay))
                            .then(|| Box::new(spectral::Splitter::new(kind, &m.params, rate))),
                        waits: waits.collect(),
                    }),
                    m.routing,
                )
            }
            Kind::Plugin | Kind::Receiver => Dsp::Plugin,
            kind => match Fx::new(kind, rate) {
                Some(fx) => Dsp::Fx(fx),
                None => Dsp::Device(catalog::build(m, rate)),
            },
        };
        let base: Vec<_> = m
            .params
            .iter()
            .zip(m.kind.specs())
            .map(|(&v, s)| s.norm(v))
            .collect();
        let mut p = Self {
            kind: m.kind,
            lines: vec![],
            norm: base.clone(),
            base,
            from: m.params.clone(),
            to: m.params.clone(),
            id: m.id,
            rest: m.params.clone(),
            landed: vec![false; m.params.len()],
            eased: vec![None; m.params.len()],
            moving: false,
            lag: lag + keyed::waits(m, rate),
            own: None,
            wait: Wait::new(m.latency_at(rate)),
            tap: None,
            over: None,
            ear: None,
            swift: rush::sounds(m.kind).next().map(|_| {
                Box::new(Swift {
                    now: m.params.clone(),
                    last: m.params.clone(),
                    adds: vec![[0.; 2]; m.params.len()],
                    tick: None,
                    on: false,
                })
            }),
            mods: routes
                .iter()
                .filter(|r| r.module == m.id)
                .filter(|r| !catalog::settled(m.kind, &m.params, r.param as usize))
                .map(|r| Mod {
                    source: r.source as usize,
                    param: r.param as usize,
                    depth: r.depth,
                })
                .collect(),
            dsp,
            inner: nest::inner(m, routes, lag, rate),
            side: keyed::Side::of(m, lag, rate),
            seam: None,
            kept: false,
            rate,
        };
        if let Some(trip) = rounds::Trip::of(m, rate) {
            match &mut p.dsp {
                Dsp::Fx(fx) => fx.round_trip(trip),
                Dsp::Device(device) => device.round_trip(trip),
                Dsp::Reverb(verb) => verb.round_trip(trip),
                _ => {}
            }
        }
        p.tune(true);
        p
    }
    /// Work the filters out from the settings, but only those whose settings
    /// have moved unless `all` is set.
    fn tune(&mut self, all: bool) {
        let (from, p, rate) = (&self.from, &self.to, self.rate);
        let moved = |r: std::ops::Range<usize>| all || from[r.clone()] != p[r];
        match &mut self.dsp {
            Dsp::Filter(f) if moved(1..3) => f.pass(rate, self.kind, p[1], p[2]),
            Dsp::Eq([low, peak, high]) => {
                if moved(1..4) {
                    low.shelf(rate, false, p[1], p[2], p[3]);
                }
                if moved(4..7) {
                    peak.bell(rate, p[4], p[5], p[6]);
                }
                if moved(7..10) {
                    high.shelf(rate, true, p[7], p[8], p[9]);
                }
            }
            Dsp::Split(f, ..) if self.kind == Kind::Split && moved(1..2) => {
                f.low.pass(rate, Kind::Lowpass, p[1], 0.5)
            }
            _ => {}
        }
    }
    /// `late` gives the tick as it was some frames ago. Curves know how late
    /// they are themselves, and are read on the frame `at` that comes in now.
    fn tick(&mut self, at: u64, now: &Tick, late: &dyn Fn(usize) -> Tick) {
        let then;
        let t = if self.lag == 0 {
            now
        } else {
            then = late(self.lag);
            &then
        };
        let on;
        let t = if std::mem::take(&mut self.kept) {
            on = Tick {
                snap: false,
                jumped: false,
                ..*t
            };
            &on
        } else {
            t
        };
        let swift = self.swift.is_some() && self.lines.iter().any(|(_, l)| l.rushes());
        if let Some(s) = &mut self.swift {
            if swift && !s.on {
                s.last.copy_from_slice(&self.to);
            } else if s.on && !swift {
                // Back to where the ticks have it.
                self.from.copy_from_slice(&self.to);
                self.tune(true);
            }
        }
        if !self.mods.is_empty() || self.moving || !self.lines.is_empty() {
            self.from.copy_from_slice(&self.to);
            for (i, line) in &mut self.lines {
                let end = at | (GRID - 1);
                if swift && line.rushes() {
                    self.eased[*i] = line.eases().then(|| line.eased(self.base[*i], end));
                    continue;
                }
                // Where the curve will be as this tick ends. Modulation is
                // smoothed on top, the curve itself never lags.
                let v = line.at(end);
                self.eased[*i] = line.eases().then(|| line.eased(v, end));
                if self.eased[*i].is_some() {
                    self.norm[*i] += v - self.base[*i];
                    (self.base[*i], self.landed[*i]) = (v, false);
                    continue;
                }
                if v == self.base[*i] && v == self.norm[*i] && self.landed[*i] {
                    // Nothing moved since it was worked out last.
                    continue;
                }
                self.norm[*i] += v - self.base[*i];
                self.base[*i] = v;
                if !self.mods.iter().any(|m| m.param == *i) {
                    self.norm[*i] = v;
                    self.to[*i] = self.kind.specs()[*i].land(v);
                    self.rest[*i] = self.to[*i];
                    self.landed[*i] = true;
                }
            }
            // About 2 ms, so square and stepped sources do not click. The
            // devices with files of their own take 6 ms.
            let glide = if matches!(self.dsp, Dsp::Device(_)) {
                0.055
            } else {
                0.15
            };
            let glide = self.rate.ease(glide);
            let specs = self.kind.specs();
            for (i, spec) in specs.iter().enumerate() {
                let mut hit = self.eased[i].is_some();
                let mut target = self.eased[i].unwrap_or(self.base[i]);
                for m in self.mods.iter().filter(|m| m.param == i) {
                    hit = true;
                    target += m.depth * t.sources[m.source];
                }
                if hit {
                    let rate = if t.snap || spec.stepped() { 1. } else { glide };
                    let left = target.clamp(0., 1.) - self.norm[i];
                    self.norm[i] = flush(self.norm[i] + left * rate);
                    self.to[i] = spec.value(self.norm[i]);
                } else if self.moving {
                    // The same glide towards a value set by hand.
                    let left = self.base[i] - self.norm[i];
                    if t.snap || spec.stepped() || left.abs() < 1e-4 {
                        self.norm[i] = self.base[i];
                        self.to[i] = self.rest[i];
                    } else {
                        self.norm[i] += left * glide;
                        self.to[i] = spec.value(self.norm[i]);
                    }
                }
            }
            self.moving &= self.from != self.to;
            if !swift {
                self.tune(false);
            }
            if t.snap {
                self.from.copy_from_slice(&self.to);
            }
        }
        if let Some(s) = &mut self.swift {
            let first = !std::mem::replace(&mut s.on, swift);
            if swift {
                for ((n, base), add) in self.norm.iter().zip(&self.base).zip(&mut s.adds) {
                    let was = if t.snap || first { n - base } else { add[1] };
                    *add = [was, n - base];
                }
                s.tick = Some((*t, at));
                // The device gets one for each frame.
                return;
            }
        }
        for p in self.inner.iter_mut().flatten() {
            p.tick(at, now, late);
        }
        match &mut self.dsp {
            Dsp::Split(f, _) => {
                // Knows by itself what it is tuned to, and ends a change of
                // slope before it begins another.
                if let Some(bands) = &mut f.bands {
                    bands.tick(self.kind, &self.to, self.rate);
                }
                if let Some(s) = &mut f.spectral {
                    s.tick(&self.to, t);
                }
            }
            Dsp::Nest(_) => self.arrange(),
            Dsp::Fx(fx) => fx.tick(&self.to, t),
            Dsp::Device(device) => device.tick(&self.to, t),
            Dsp::Away(tick) => *tick = Some(*t),
            _ => {}
        }
    }
    /// Reach this module and everything inside it.
    fn each(&mut self, f: &mut dyn FnMut(&mut Self)) {
        f(self);
        self.inner.iter_mut().flatten().for_each(|p| p.each(f));
    }
    fn visit(&mut self, f: Visit) {
        self.each(&mut |p| p.lines.iter_mut().for_each(|(_, l)| f(l)));
    }
    fn find(&mut self, id: u16) -> Option<&mut Self> {
        if self.id == id {
            return Some(self);
        }
        self.inner.iter_mut().flatten().find_map(|p| p.find(id))
    }
    /// Process frames of the current tick, beginning at frame `at` within it.
    fn run(&mut self, buf: &mut [f32], at: usize, cue: &Cue) {
        let Some(seam) = self.seam.take() else {
            return self.work(buf, at, cue);
        };
        let mut plain: Buf = [0.; TICK * 2];
        let plain = &mut plain[..buf.len()];
        seam.before(buf, plain);
        self.work(buf, at, cue);
        self.seam = seam.behind(buf, plain);
    }
    fn work(&mut self, buf: &mut [f32], at: usize, cue: &Cue) {
        let cue = &cue.tuned(self.own);
        let Some(mut s) = self.swift.take_if(|s| s.on) else {
            return self.play(buf, at, cue);
        };
        if let Some((tick, first)) = s.tick {
            // Each frame is a tick that ends with it, and has the settings
            // that it would have in between or that single frames give it.
            let specs = self.kind.specs();
            std::mem::swap(&mut self.from, &mut s.now);
            let ends = std::mem::replace(&mut self.to, std::mem::take(&mut s.last));
            let begin = first - first % TICK as u64;
            for (i, f) in buf.chunks_exact_mut(2).enumerate() {
                let t = (at + i + 1) as f32 / TICK as f32;
                let frame = begin + (at + i) as u64;
                self.from.copy_from_slice(&self.to);
                for (n, spec) in specs.iter().enumerate() {
                    let (a, b) = (s.now[n], ends[n]);
                    self.to[n] = if spec.stepped() { b } else { a + (b - a) * t };
                }
                for (n, line) in self.lines.iter_mut().filter(|l| l.1.rushes()) {
                    let [a, b] = s.adds[*n];
                    let v = line.at(frame) + a + (b - a) * t;
                    self.to[*n] = specs[*n].value(v.clamp(0., 1.));
                }
                self.tune(false);
                self.from.copy_from_slice(&self.to);
                if let Dsp::Device(device) = &mut self.dsp {
                    let now = Tick {
                        frame: tick.frame + (frame - first),
                        snap: tick.snap && frame == first,
                        jumped: tick.jumped && frame == first,
                        ..tick
                    };
                    device.tick(&self.to, &now);
                }
                self.play(f, TICK - 1, &cue.after(i));
            }
            s.last = std::mem::replace(&mut self.to, ends);
            std::mem::swap(&mut self.from, &mut s.now);
        }
        self.swift = Some(s);
    }
    fn play(&mut self, buf: &mut [f32], at: usize, cue: &Cue) {
        if let Some(ear) = &self.ear {
            ear.write(buf);
        }
        let mut dry: Buf = [0.; TICK * 2];
        dry[..buf.len()].copy_from_slice(buf);
        self.core(&dry, buf, at, cue);
        self.blend(buf, &mut dry[..buf.len()], at);
        match self.side.take() {
            Some(side) => {
                self.shown(buf, |i| side.key(i));
                self.side = Some(side);
            }
            None => self.shown(buf, |i| cue.key(i)),
        }
    }
    /// What the screen gets of it, and the key for whoever wants to hear that.
    fn shown(&mut self, buf: &mut [f32], key: impl Fn(usize) -> [f32; 2]) {
        if let Some(tap) = &self.tap {
            match &mut self.dsp {
                Dsp::Device(device) => device.show(tap),
                Dsp::Compressor([reduction, _]) => tap.level(0, -*reduction),
                Dsp::Limiter(gain) => tap.level(0, 20. * gain.max(1e-6).xlog10()),
                Dsp::Fx(fx) => fx.show(tap, &self.to),
                _ => {}
            }
        }
        if let Some(over) = &mut self.over {
            over.run(self.rate, buf, key);
        }
    }
    /// What the device itself does, and all that is inside of it. `dry` is a
    /// copy of the frames that come in.
    fn core(&mut self, dry: &Buf, buf: &mut [f32], at: usize, cue: &Cue) {
        if matches!(self.dsp, Dsp::Nest(_)) {
            return self.nested(dry, buf, at, cue);
        }
        if self.side.is_some() {
            return self.keyed(dry, buf, at, cue);
        }
        let slots = !self.inner.is_empty() && !matches!(self.dsp, Dsp::Split(..));
        if slots {
            return self.slotted(dry, buf, at, cue);
        }
        self.plain(dry, buf, at, cue, None);
    }
    fn plain(
        &mut self,
        dry: &Buf,
        buf: &mut [f32],
        at: usize,
        cue: &Cue,
        around: Option<nest::Around>,
    ) {
        let (from, to, rate) = (&self.from, &self.to, self.rate);
        let time = |i: usize| (at + i + 1) as f32 / TICK as f32;
        let ramp = |a: f32, b: f32, i: usize| a + (b - a) * time(i);
        let level = |p: usize| (amp(from[p]), amp(to[p]));
        let frames = buf.chunks_exact_mut(2).enumerate();
        match &mut self.dsp {
            Dsp::Gain => {
                let (a, b) = level(0);
                for (i, f) in frames {
                    let gain = ramp(a, b, i);
                    let pan = ramp(from[1], to[1], i);
                    let width = ramp(from[2], to[2], i);
                    // Blends each side with mid, so width 1 is exact.
                    let mid = (f[0] + f[1]) * 0.5 * (1. - width);
                    f[0] = (f[0] * width + mid) * gain * (1. - pan).min(1.);
                    f[1] = (f[1] * width + mid) * gain * (1. + pan).min(1.);
                }
            }
            Dsp::Filter(svf) => {
                for f in buf.chunks_exact_mut(2) {
                    for (ch, x) in f.iter_mut().enumerate() {
                        *x = svf.run(ch, *x);
                    }
                }
            }
            Dsp::Drive => {
                let (drive, out) = (level(1), level(2));
                for (i, f) in frames {
                    for x in f {
                        *x = (*x * ramp(drive.0, drive.1, i)).xtanh() * ramp(out.0, out.1, i);
                    }
                }
            }
            Dsp::Eq(bands) => {
                for f in buf.chunks_exact_mut(2) {
                    for (ch, x) in f.iter_mut().enumerate() {
                        for band in bands.iter_mut() {
                            *x = band.run(ch, *x);
                        }
                    }
                }
            }
            Dsp::Compressor([reduction, heard]) => {
                let listen = f32::from(kit::on(to[7]));
                let turn = pole(rate, 8.);
                let slope = 1. - 1. / to[2];
                let (attack, release) = (pole(rate, to[3]), pole(rate, to[4]));
                let knee = to[5].max(1e-3);
                for (i, f) in frames {
                    let key = cue.through(i).unwrap_or([f[0], f[1]]);
                    let peak = key[0].abs().max(key[1].abs()).max(1e-6);
                    let over = 20. * peak.xlog10() - ramp(from[1], to[1], i);
                    let over = if 2. * over <= -knee {
                        0.
                    } else if 2. * over < knee {
                        (over + knee / 2.).powi(2) / (2. * knee)
                    } else {
                        over
                    };
                    let target = over * slope;
                    let rate = if target > *reduction { attack } else { release };
                    *reduction = flush(*reduction + (target - *reduction) * rate);
                    let gain = amp(ramp(from[6], to[6], i) - *reduction);
                    f[0] *= gain;
                    f[1] *= gain;
                    keyed::hear(heard, listen, turn, f, key);
                }
            }
            Dsp::Reverb(verb) => {
                let feedback = 0.7 + 0.28 * to[1];
                let damp = to[2] * 0.6;
                for (i, f) in frames {
                    let delay = ramp(from[3], to[3], i) * rate.f32() / 1000.;
                    let [l, r] = verb.run((f[0] + f[1]) * 0.5, delay, feedback, damp);
                    let side = (1. - ramp(from[4], to[4], i)) * 0.5;
                    f[0] = l + (r - l) * side;
                    f[1] = r + (l - r) * side;
                }
            }
            Dsp::Limiter(gain) => {
                let ceiling = amp(to[0]);
                let input = level(1);
                let release = pole(rate, to[2]);
                for (i, f) in frames {
                    let input = ramp(input.0, input.1, i);
                    let peak = f[0].abs().max(f[1].abs()) * input;
                    let target = if peak > ceiling { ceiling / peak } else { 1. };
                    *gain = if target < *gain {
                        target
                    } else {
                        *gain + (target - *gain) * release
                    };
                    for x in f {
                        // The clamp only absorbs rounding at the ceiling.
                        *x = (*x * input * *gain).clamp(-ceiling, ceiling);
                    }
                }
            }
            Dsp::Plugin | Dsp::Away(_) => {}
            Dsp::Fx(fx) => {
                let cue = cue.behind(self.lag);
                let key = cue.keys().last;
                fx.run(&Ramp { from, to, at, rate }, buf, key, around, &cue);
            }
            Dsp::Device(device) => {
                let (ramp, cue) = (Ramp { from, to, at, rate }, cue.behind(self.lag));
                match around {
                    Some(around) => device.run_around(&ramp, buf, &cue, around),
                    None => device.run(&ramp, buf, &cue),
                }
                // The last of a tail must not slow down whatever follows.
                buf.iter_mut().for_each(|x| *x = flush(*x));
            }
            Dsp::Nest(_) => {}
            Dsp::Split(divider, routing) => {
                let chains = &mut self.inner;
                let Divider {
                    low: svf,
                    spectral,
                    bands,
                    waits,
                } = &mut **divider;
                let mut parts = [[0.; TICK * 2]; spectral::MOST];
                if let Some(s) = spectral {
                    s.run(to, buf, &mut parts);
                }
                if let Some(bands) = bands {
                    for (i, f) in buf.chunks_exact(2).enumerate() {
                        for (part, y) in parts.iter_mut().zip(bands.run([f[0], f[1]])) {
                            part[i * 2..i * 2 + 2].copy_from_slice(&y);
                        }
                    }
                    bands.rest();
                }
                let given = spectral.is_some() || bands.is_some();
                let mut low: Buf = [0.; TICK * 2];
                if *routing == Routing::Bands {
                    for (i, x) in dry[..buf.len()].iter().enumerate() {
                        low[i] = svf.run(i % 2, *x);
                    }
                }
                buf.fill(0.);
                let share = 1. / chains.len() as f32;
                for (n, chain) in chains.iter_mut().enumerate() {
                    let mut feed: Buf = [0.; TICK * 2];
                    if given {
                        feed = parts[n];
                    }
                    for i in 0..if given { 0 } else { buf.len() } {
                        let x = dry[i];
                        feed[i] = match (*routing, n) {
                            (Routing::Parallel, _) => x * share,
                            // Mid is equal in both channels and side opposed,
                            // so every routing recombines by plain addition.
                            (Routing::MidSide, 0) => (x + dry[i ^ 1]) * 0.5,
                            (Routing::MidSide, _) => (x - dry[i ^ 1]) * 0.5,
                            (Routing::LeftRight, _) if i % 2 == n => x,
                            (Routing::LeftRight, _) => 0.,
                            (Routing::Bands, 0) => low[i],
                            (Routing::Bands, _) => x - low[i],
                        };
                    }
                    let feed = &mut feed[..buf.len()];
                    for p in chain {
                        p.run(feed, at, cue);
                    }
                    waits[n].run(feed);
                    for (y, x) in buf.iter_mut().zip(feed) {
                        *y += *x;
                    }
                }
            }
        }
    }
}

/// One stretch of the song in one tempo, as it came in.
#[derive(Clone, Copy)]
struct Piece {
    /// Frames that had come in before it, and the timeline frame it began on.
    pos: u64,
    frame: u64,
    section: Section,
}
impl Piece {
    /// The tempo at a frame of it, and how many frames come before the first at
    /// that tempo.
    fn pace(&self, frame: u64) -> (f64, Bpm) {
        let s = self.section.here(frame);
        let origin = s.beats * 60. * s.rate.f64() / s.bpm.f64() - s.frame as f64;
        (origin, s.bpm)
    }
    /// A bar line, and how long the bars are from there, in quarter notes.
    fn bars(&self) -> [f64; 2] {
        let s = &self.section;
        [s.beats - s.lead, s.measure()]
    }
}
/// What came in lately. A module behind a latency still works on the end of a
/// loop, or of a tempo, when the next one has begun.
struct Past {
    pieces: [Piece; 8],
    count: usize,
    /// The section that comes in now, and whether a piece of it has begun.
    section: Section,
    begun: bool,
    pos: u64,
    /// From there to the frames of the performance, and the scene that was
    /// launched last with the frame it begins on.
    shift: i64,
    scene: Option<(i64, u16)>,
}
impl Past {
    fn new(bpm: Bpm, rate: Rate) -> Self {
        let section = Section {
            bpm,
            to: bpm,
            ..Section::begin(rate)
        };
        let piece = Piece {
            pos: 0,
            frame: 0,
            section,
        };
        Self {
            pieces: [piece; 8],
            count: 0,
            section,
            begun: false,
            pos: 0,
            shift: 0,
            scene: None,
        }
    }
    fn section(&mut self, s: crate::session::Section) {
        self.begun &= s == self.section;
        self.section = s;
    }
    /// Go on at timeline frame `at`.
    fn open(&mut self, at: u64, jumped: bool) {
        if self.begun && !jumped {
            return;
        }
        self.begun = true;
        self.pieces[self.count % 8] = Piece {
            pos: self.pos,
            frame: at,
            section: self.section,
        };
        self.count += 1;
    }
    /// The timeline so many frames before position `pos`, and for how many
    /// frames it goes on from there without a jump.
    fn span(&self, pos: u64, lag: usize) -> (u64, u64) {
        let then = pos as i64 - lag as i64;
        let known = (1..=self.count.min(8)).map(|k| &self.pieces[(self.count - k) % 8]);
        let (mut piece, mut room) = (&self.pieces[0], u64::MAX);
        for p in known {
            piece = p;
            if p.pos as i64 <= then {
                break;
            }
            room = (p.pos as i64 - then) as u64;
        }
        let frame = piece.frame as i64 + then - piece.pos as i64;
        (frame.max(0) as u64, room)
    }
    /// The place in the song so many frames before position `pos`.
    fn song(&self, pos: u64, lag: usize) -> link::Song<'_> {
        let then = pos as i64 - lag as i64;
        let known = (1..=self.count.min(8)).map(|k| &self.pieces[(self.count - k) % 8]);
        let (mut piece, mut room) = (&self.pieces[0], u64::MAX);
        for p in known {
            piece = p;
            if p.pos as i64 <= then {
                break;
            }
            room = (p.pos as i64 - then) as u64;
        }
        link::Song {
            frame: piece.frame as i64 + then - piece.pos as i64,
            section: &piece.section,
            room,
            begun: piece.pos as i64 <= then,
        }
    }
    /// The timeline so many frames ago.
    fn back(&self, lag: usize) -> (u64, &Piece) {
        let then = self.pos as i64 - lag as i64;
        let known = (1..=self.count.min(8)).map(|k| &self.pieces[(self.count - k) % 8]);
        let mut piece = &self.pieces[0];
        for p in known {
            piece = p;
            if p.pos as i64 <= then {
                break;
            }
        }
        let frame = piece.frame as i64 + then - piece.pos as i64;
        (frame.max(0) as u64, piece)
    }
}

/// Prepared patch for one track.
pub struct Rack {
    /// Shows what leaves the whole sound.
    outlet: Option<Arc<Tap>>,
    /// The song as it came in, for modules that are behind it.
    past: Past,
    active: bool,
    modules: Vec<Proc>,
    macros: [f32; 4],
    macro_lines: Vec<(usize, Curve)>,
    lfos: [Lfo; 2],
    random: Random,
    /// Attack, release, gain.
    follow: [f32; 3],
    envelope: f32,
    /// Followers of the track that are heard right where the sound comes in.
    near: Vec<Near>,
    next: Option<u64>,
    latency: usize,
    /// Holds the whole sound back until its sidechain key has arrived.
    held: Wait,
    tied: bool,
    /// Some of its devices stand for hardware, and some write to MIDI ports.
    outboard: bool,
    writes: bool,
    /// How late the signal already is when it gets here.
    late: usize,
    /// The follower and the macros at the last ticks, for modules behind a
    /// latency.
    trail: Box<[(f32, [f32; 4])]>,
    ticks: usize,
    key: Option<Box<KeyRing>>,
    /// Whatever some of its devices listen to on their own.
    ears: Vec<ear::Ring>,
    notes: NoteLog,
    /// What hosted plug-ins need on top, if there are any.
    hosted: Option<Box<hosted::Desk>>,
    /// The patch as it stands, which may have to go on in place of another one.
    made: Option<Box<Patch>>,
    /// It goes on from another rack that is ahead, and so many frames of the
    /// run-up are still to be left out; see `handed.rs`.
    resumed: bool,
    skip: usize,
    /// Devices of another rack go on in it, beside some that are new.
    changed: bool,
    brim: Option<handed::Brim>,
    failed: Option<Box<anyhow::Error>>,
    rate: Rate,
}
impl Rack {
    #[cfg(test)]
    pub fn new(patch: &Patch, bpm: impl Into<Bpm>) -> Result<Self> {
        Self::at(patch, bpm, Rate::FILE)
    }
    /// Everything in it is worked out for frames at this rate.
    pub fn at(patch: &Patch, bpm: impl Into<Bpm>, rate: Rate) -> Result<Self> {
        let bpm = bpm.into();
        ensure!(patch.valid() && bpm.micros() > 0, "Invalid sound patch");
        let (hosted, known) = hosted::Desk::open(patch, rate)?;
        let patch = known.as_ref().unwrap_or(patch);
        let active = patch.enabled && !patch.is_empty();
        let latency = patch.latency_at(rate);
        // What is in a key may be later than all that is heard.
        let most = latency + if active { keyed::beyond(&patch.modules, rate) } else { 0 };
        let ears = match active {
            true => ear::Ring::all(patch, most),
            false => vec![],
        };
        let mut modules = match active {
            true => Proc::chain(&patch.modules, &patch.routes, 0, rate),
            false => vec![],
        };
        for i in 0..patch.len() {
            let ear = patch.module(i).and_then(|m| Some((m.id, m.ear()?)));
            let Some((id, ear)) = ear else { continue };
            if let Some(p) = modules.iter_mut().find_map(|p| p.find(id)) {
                p.own = ears.iter().position(|e| e.ear == ear);
            }
        }
        Ok(Self {
            latency,
            outlet: None,
            held: Wait::default(),
            tied: false,
            outboard: outboard::any(patch),
            writes: midi_out::any(patch),
            late: 0,
            // With plug-ins, all ticks of a block are worked out at once.
            trail: vec![
                (0., patch.macros);
                (most / TICK + 2 + usize::from(hosted.is_some()) * 32)
                    .next_power_of_two()
            ]
            .into(),
            failed: None,
            ticks: 0,
            made: active.then(|| Box::new(patch.clone())),
            resumed: false,
            skip: 0,
            changed: false,
            brim: None,
            hosted,
            key: (active && patch.listens()).then(|| Box::new(KeyRing::new(most))),
            ears,
            notes: NoteLog::new(volts::score::of(patch)),
            active,
            past: Past::new(bpm, rate),
            modules,
            macros: patch.macros,
            macro_lines: vec![],
            lfos: patch.lfos,
            random: patch.random,
            follow: [
                pole(rate, patch.follower.attack_ms),
                pole(rate, patch.follower.release_ms),
                amp(patch.follower.gain_db),
            ],
            envelope: 0.,
            near: vec![],
            next: None,
            rate,
        })
    }

    /// Put curves on the parameters of modules and macros. A module that is
    /// switched off has nothing for them to act on, and a setting that a device
    /// is built from stays as it is set.
    pub(super) fn bind(&mut self, lines: impl IntoIterator<Item = Curve>) {
        for line in lines {
            match line.param {
                Param::Hosted { .. } => self.bind_hosted(line),
                Param::Macro(n) => self.macro_lines.push((n as usize, line)),
                Param::Module { module, param, .. } => {
                    let found = self.modules.iter_mut().find_map(|p| p.find(module));
                    let n = param as usize;
                    if let Some(p) = found.filter(|p| !catalog::settled(p.kind, &p.rest, n)) {
                        p.lines.push((n, line));
                    }
                }
                _ => {}
            }
        }
        self.retime();
    }
    /// Play these followers along.
    pub(super) fn follow_near(&mut self, all: impl Iterator<Item = Near>) {
        if self.active {
            self.near.extend(all);
        }
    }
    pub(super) fn visit(&mut self, f: Visit) {
        self.near.iter_mut().for_each(|n| f(&mut n.line));
        self.macro_lines.iter_mut().for_each(|(_, l)| f(l));
        for p in &mut self.modules {
            p.visit(f);
        }
        if let Some(desk) = &mut self.hosted {
            desk.visit(f);
        }
    }
    /// Carry on in the state of an earlier rack for the same patch, but with
    /// the curves this one was given. False if that cannot be done.
    pub(super) fn resume(&mut self, old: &mut Self) -> bool {
        let count = |r: &mut Self| {
            let mut n = 0;
            r.visit(&mut |_| n += 1);
            n
        };
        let mut same = count(self) == count(old) && self.same_hosts(old);
        self.visit(&mut |new| {
            let mut found = false;
            old.visit(&mut |l| found |= l.param == new.param);
            same &= found;
        });
        if !same {
            return false;
        }
        std::mem::swap(self, old);
        let next = self.next.unwrap_or(0) | (GRID - 1);
        // Where it stands in the mix is the new one's.
        std::mem::swap(&mut self.late, &mut old.late);
        self.visit(&mut |l| {
            old.visit(&mut |new| {
                if new.param == l.param {
                    follow(new, [&mut *l]);
                    if let (Some(to), Some(from)) = (&new.sway, &l.sway) {
                        to.near_after(from, l.heard(next) + 1);
                    }
                    std::mem::swap(new, l);
                }
            });
        });
        self.retime();
        true
    }

    pub(super) fn section(&mut self, s: crate::session::Section) {
        if !self.active {
            return;
        }
        self.past.section(s);
        if let Some(desk) = &mut self.hosted {
            desk.section(s);
        }
    }
    /// Everything a module `lag` frames behind the input needs to know.
    fn tick(&self, lag: usize, snap: bool, jumped: bool) -> Tick {
        let (frame, piece) = self.past.back(self.late + self.held.frames() + lag);
        let (origin, bpm) = piece.pace(frame);
        let mut sources = self.sources(frame, origin, bpm);
        if lag > 0 {
            let past = self.ticks.wrapping_sub(lag / TICK) & (self.trail.len() - 1);
            let (envelope, macros) = self.trail[past];
            sources[2] = (envelope * self.follow[2]).min(1.);
            sources[4..].copy_from_slice(&macros);
        }
        Tick {
            sources,
            frame,
            origin,
            bar: piece.bars(),
            bpm: bpm.f64(),
            snap,
            jumped,
            rate: self.rate,
        }
    }
    fn sources(&self, frame: u64, start: f64, bpm: Bpm) -> [f32; 8] {
        let cycles = |c: Clock| {
            let origin = if matches!(c, Clock::Beats(_)) {
                start
            } else {
                0.
            };
            (frame as f64 + origin) * c.cycles_per_frame(bpm, self.rate)
        };
        let lfo = |l: &Lfo| l.shape.at(cycles(l.clock) + l.phase as f64);
        let [a, b, c, d] = self.macros;
        [
            lfo(&self.lfos[0]),
            lfo(&self.lfos[1]),
            (self.envelope * self.follow[2]).min(1.),
            self.random.at(cycles(self.random.clock)),
            a,
            b,
            c,
            d,
        ]
    }

    /// Process interleaved stereo in place; `start` is the timeline frame of
    /// the first pair. Tails and envelopes carry across timeline jumps.
    pub fn process(&mut self, buf: &mut [f32], start: u64) {
        self.through(buf, start);
        if let Some(tap) = &self.outlet {
            tap.write(buf, buf);
        }
    }
    fn through(&mut self, buf: &mut [f32], start: u64) {
        if !self.active || self.skip > 0 && self.skips(buf, start) {
            return;
        }
        if let Some(brim) = &mut self.brim {
            brim.run(buf);
        }
        if self.hosted.is_some() {
            return self.process_hosted(buf, start);
        }
        let mut at = start;
        let mut jumped = self.next != Some(start);
        let first = self.next.is_none();
        let mut changed = std::mem::take(&mut self.changed);
        self.past.open(start, jumped);
        let usable = buf.len() & !1;
        let mut rest = &mut buf[..usable];
        self.held.run(rest);
        let mut modules = std::mem::take(&mut self.modules);
        while !rest.is_empty() {
            let phase = (at % TICK as u64) as usize;
            let n = (TICK - phase).min(rest.len() / 2);
            let (chunk, tail) = std::mem::take(&mut rest).split_at_mut(n * 2);
            rest = tail;
            if phase == 0 || jumped || changed {
                for (n, line) in &mut self.macro_lines {
                    self.macros[*n] = line.at(at | (GRID - 1));
                }
                let snap = first && jumped;
                if snap {
                    // The macros stood there before anything was heard.
                    self.trail.fill((0., self.macros));
                }
                self.trail[self.ticks & (self.trail.len() - 1)] = (self.envelope, self.macros);
                self.near.iter_mut().for_each(|n| n.mark(at | (GRID - 1), snap));
                // What is new begins where its settings are.
                let snap = snap || std::mem::take(&mut changed);
                let tick = self.tick(0, snap, jumped);
                let late = |lag: usize| self.tick(lag, snap, jumped);
                for p in &mut modules {
                    p.tick(at, &tick, &late);
                }
                self.ticks = self.ticks.wrapping_add(1);
                jumped = false;
            }
            for f in chunk.chunks_exact_mut(2) {
                for x in f.iter_mut() {
                    // One bad source sample must not poison recursive state.
                    *x = if x.is_finite() {
                        x.clamp(-RAIL, RAIL)
                    } else {
                        0.
                    };
                }
                let peak = f[0].abs().max(f[1].abs());
                let rate = self.follow[usize::from(peak <= self.envelope)];
                self.envelope = flush(self.envelope + (peak - self.envelope) * rate);
            }
            self.near.iter_mut().for_each(|n| n.hear(chunk));
            self.ears.iter_mut().for_each(|e| e.take(chunk));
            let late = self.late + self.held.frames();
            let cue = Cue::new(self.key.as_deref(), &self.notes)
                .with(&self.ears, 0)
                .along(&self.past, late);
            for p in &mut modules {
                p.run(chunk, phase, &cue);
            }
            if let Some(key) = &mut self.key {
                key.advance(n);
            }
            self.ears.iter_mut().for_each(|e| e.ring.advance(n));
            self.notes.advance(n);
            self.past.pos += n as u64;
            at += n as u64;
        }
        self.modules = modules;
        self.next = Some(at);
    }
}

#[cfg(test)]
pub(super) mod checks;
#[cfg(test)]
#[path = "sound/fx_tests.rs"]
mod fx_tests;
#[cfg(test)]
mod tests {
    use super::*;
    const RATE: f32 = crate::session::RATE as f32;

    pub(super) fn patch(modules: Vec<Module>) -> Patch {
        let mut p = Patch {
            enabled: true,
            ..Patch::default()
        };
        for m in modules {
            p.modules.push(m);
        }
        for i in 0..p.len() {
            p.module_mut(i).unwrap().id = i as u16;
        }
        assert!(p.valid());
        p
    }
    pub(super) fn with(kind: Kind, set: &[(usize, f32)]) -> Module {
        let mut m = Module::new(kind);
        for &(i, v) in set {
            m.params[i] = v;
        }
        m
    }
    pub(super) fn sine(hz: f32, level: f32, frames: usize) -> Vec<f32> {
        (0..frames)
            .flat_map(|i| {
                let x = (std::f64::consts::TAU * hz as f64 * i as f64 / RATE as f64).sin() as f32;
                [x * level; 2]
            })
            .collect()
    }
    pub(super) fn noise(frames: usize) -> Vec<f32> {
        let mut seed = 7u32;
        (0..frames * 2)
            .map(|_| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                seed as i32 as f32 / i32::MAX as f32 * 0.8
            })
            .collect()
    }
    pub(super) fn render(p: &Patch, input: &[f32]) -> Vec<f32> {
        let mut out = input.to_vec();
        let mut rack = Rack::new(p, 120).unwrap();
        for (i, b) in out.chunks_mut(512).enumerate() {
            rack.process(b, i as u64 * 256);
        }
        out
    }
    /// Settled level change in dB.
    pub(super) fn gain(p: &Patch, hz: f32) -> f32 {
        let x = sine(hz, 0.1, 48000);
        let y = render(p, &x);
        let rms = |v: &[f32]| v[48000..].iter().map(|x| x * x).sum::<f32>();
        10. * (rms(&y) / rms(&x)).log10()
    }
    pub(super) fn peak(v: &[f32]) -> f32 {
        v.iter().fold(0f32, |a, x| a.max(x.abs()))
    }
    pub(super) fn near(a: f32, b: f32, tolerance: f32) {
        assert!(
            (a - b).abs() <= tolerance,
            "{a} is not within {tolerance} of {b}"
        );
    }

    #[test]
    fn default_and_disabled_patches_are_bit_exact() {
        fn send<T: Send>() {}
        send::<Rack>();
        let mut x = noise(600);
        x[5] = f32::NAN;
        let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        assert!(Patch::default().valid() && !Patch::default().enabled);
        assert_eq!(bits(&render(&Patch::default(), &x)), bits(&x));
        let mut p = Patch::preset(2);
        p.enabled = false;
        assert_eq!(bits(&render(&p, &x)), bits(&x));
        x[5] = 0.;
        // Neutral gain and flat EQ are transparent while running too.
        let p = patch(vec![with(Kind::Gain, &[]), with(Kind::Eq, &[])]);
        assert_eq!(render(&p, &x), x);
    }

    #[test]
    fn equalizer_and_filters_shape_the_right_bands() {
        let eq = patch(vec![with(
            Kind::Eq,
            &[(2, 6.), (4, 1000.), (5, -12.), (6, 2.), (7, 6000.), (8, 9.)],
        )]);
        near(gain(&eq, 25.), 6., 0.6);
        near(gain(&eq, 1000.), -12., 0.5);
        near(gain(&eq, 18000.), 9., 0.6);
        let q = std::f32::consts::FRAC_1_SQRT_2;
        let lp = patch(vec![with(Kind::Lowpass, &[(1, 1000.), (2, q)])]);
        near(gain(&lp, 100.), 0., 0.1);
        near(gain(&lp, 1000.), -3.01, 0.1);
        near(gain(&lp, 10000.), -41., 2.);
        let hp = patch(vec![with(Kind::Highpass, &[(1, 1000.), (2, q)])]);
        assert!(gain(&hp, 100.) < -38. && gain(&hp, 10000.).abs() < 0.2);
        let bp = patch(vec![with(Kind::Bandpass, &[(1, 1000.), (2, 4.)])]);
        near(gain(&bp, 1000.), 0., 0.1);
        assert!(gain(&bp, 100.) < -25.);
    }

    #[test]
    fn compressor_follows_its_static_curve() {
        let p = |knee| {
            patch(vec![with(
                Kind::Compressor,
                &[(1, -20.), (2, 4.), (3, 0.1), (4, 2000.), (5, knee)],
            )])
        };
        // A constant 0 dB input is 20 dB over: 4:1 leaves 5 dB over.
        for knee in [0., 12.] {
            let y = render(&p(knee), &vec![1.; 9600]);
            near(20. * y[9599].log10(), -15., 0.05);
            let quiet = render(&p(knee), &vec![0.02; 9600]);
            near(quiet[9599], 0.02, 1e-6);
        }
    }

    #[test]
    fn limiter_holds_its_ceiling_and_recovers() {
        let p = patch(vec![with(Kind::Limiter, &[(0, -6.), (1, 24.), (2, 5.)])]);
        let mut x = noise(4800);
        x[100] = 40.;
        x[101] = f32::INFINITY;
        let y = render(&p, &x);
        assert!(peak(&y) <= amp(-6.) && peak(&y) > amp(-6.) * 0.99);
        let p = patch(vec![with(Kind::Limiter, &[(0, -6.), (2, 5.)])]);
        let mut x = vec![0.1; 9600];
        x[0] = 10.;
        let y = render(&p, &x);
        assert!(y[2] < 0.01);
        near(y[9599], 0.1, 1e-4);
    }

    #[test]
    fn reverb_has_a_stereo_decaying_tail_after_predelay() {
        let p = patch(vec![with(Kind::Reverb, &[(0, 1.), (3, 50.)])]);
        let mut x = vec![0.; 48000 * 8];
        x[..2].fill(1.);
        let y = render(&p, &x);
        let first = y.iter().position(|v| *v != 0.).unwrap() / 2;
        // Allpasses pass their input directly; combs are the earliest path.
        assert!((2400 + 1100..2400 + 1300).contains(&first), "{first}");
        let energy = |s: usize| y[s * 48000..][..48000].iter().map(|v| v * v).sum::<f32>();
        assert!(energy(0) > energy(2) && energy(2) > energy(6) * 4.);
        assert!(y.chunks(2).any(|f| f[0] != f[1]));
        let mut mono = p.clone();
        mono.modules[0].params[4] = 0.;
        assert!(render(&mono, &x)
            .chunks(2)
            .all(|f| (f[0] - f[1]).abs() < 1e-6));
    }

    #[test]
    fn empty_splits_reconstruct_and_chains_are_isolated() {
        let x = noise(2000);
        for routing in Routing::ALL {
            let mut split = with(Kind::Split, &[]);
            split.routing = routing;
            // A nested split inside each chain must be transparent as well.
            split.chains[0].push(with(Kind::Split, &[]));
            let y = render(&patch(vec![split]), &x);
            for (a, b) in x.iter().zip(&y) {
                near(*a, *b, 1e-6);
            }
        }
        let mute = |routing, chain: usize| {
            let mut split = with(Kind::Split, &[]);
            split.routing = routing;
            split.chains[chain].push(with(Kind::Lowpass, &[(1, 20.)]));
            split.chains[chain].push(with(Kind::Gain, &[(0, -60.)]));
            patch(vec![split])
        };
        let y = render(&mute(Routing::LeftRight, 0), &x);
        assert!(y
            .chunks(2)
            .zip(x.chunks(2))
            .all(|(y, x)| y[0].abs() < 1e-3 && y[1] == x[1]));
        let y = render(&mute(Routing::MidSide, 1), &x);
        assert!(y.chunks(2).all(|f| (f[0] - f[1]).abs() < 4e-3));
        let p = mute(Routing::Bands, 1);
        near(gain(&p, 40.), 0., 0.2);
        assert!(gain(&p, 12000.) < -20.);
        near(gain(&mute(Routing::Parallel, 0), 500.), -6.02, 0.05);
    }

    #[test]
    fn modulation_reaches_nested_parameters() {
        let mut split = with(Kind::Split, &[]);
        split.chains.truncate(1);
        split.chains[0].push(with(Kind::Gain, &[(0, -60.)]));
        let mut p = patch(vec![split]);
        let run = |p: &Patch| render(p, &vec![0.5; 48000 * 2]);
        let at = |y: &[f32], beat: f32| y[(beat * 24000.) as usize * 2];
        // Macro at full scale moves -60 dB to the top of the range, +24 dB.
        p.routes = vec![Route {
            source: Source::Macro1,
            module: 1,
            param: 0,
            depth: 60. / 84.,
        }];
        near(at(&run(&p), 1.), 0.0005, 1e-6);
        p.macros[0] = 1.;
        near(at(&run(&p), 1.), 0.5, 1e-4);
        // One cycle per two beats: up for the first beat, down for the second.
        p.routes[0].source = Source::Lfo1;
        p.lfos[0] = Lfo {
            shape: Shape::Square,
            clock: Clock::Beats(2.),
            phase: 0.,
        };
        let y = run(&p);
        near(at(&y, 0.5), 0.5, 1e-4);
        near(at(&y, 1.5), 0.0005, 1e-5);
        // The smoothed edge never jumps.
        assert!(y
            .chunks(2)
            .collect::<Vec<_>>()
            .windows(2)
            .all(|w| (w[0][0] - w[1][0]).abs() < 0.03));
        p.routes[0].source = Source::Follower;
        let y = run(&p);
        assert!(at(&y, 1.) > at(&y, 0.));
        p.routes[0].source = Source::Random;
        p.modules[0].chains[0][0].params[0] = -18.;
        let y = run(&p);
        assert_ne!(at(&y, 0.5), at(&y, 1.5));
        assert_eq!(y, run(&p));
        p.random.seed = 2;
        assert_ne!(y, run(&p));
    }

    #[test]
    fn modulators_have_expected_shapes() {
        for shape in Shape::ALL {
            for i in 0..100 {
                assert!(shape.at(i as f64 / 33.).abs() <= 1.);
            }
        }
        near(Shape::Sine.at(0.25), 1., 1e-6);
        near(Shape::Triangle.at(0.), 0., 1e-6);
        near(Shape::Triangle.at(0.25), 1., 1e-6);
        near(Shape::Triangle.at(0.75), -1., 1e-6);
        let r = Random {
            smooth: 1.,
            ..Random::default()
        };
        near(r.at(5.999), r.at(6.), 0.01);
        assert!((0..1000).all(|i| r.at(i as f64 / 7.).abs() <= 1.));
    }

    #[test]
    fn rendering_does_not_depend_on_block_size() {
        let x = noise(5000);
        for (i, name) in PRESETS.iter().enumerate() {
            let p = Patch::preset(i);
            let whole = render(&p, &x);
            let mut out = x.clone();
            let mut rack = Rack::new(&p, 120).unwrap();
            let (mut at, mut n) = (0, 1);
            while at < 5000 {
                let end = (at + n).min(5000);
                rack.process(&mut out[at * 2..end * 2], at as u64);
                at = end;
                n = n * 7 % 131;
            }
            assert_eq!(whole, out, "{name}");
        }
    }

    #[test]
    fn extreme_modulation_stays_finite() {
        for kind in Kind::ALL {
            for high in [false, true] {
                let mut m = with(kind, &[]);
                for (v, s) in m.params.iter_mut().zip(kind.specs()) {
                    *v = if high { s.max } else { s.min };
                }
                let mut p = patch(vec![m.clone(), m.clone(), m]);
                for module in 0..3 {
                    for param in 0..kind.specs().len() {
                        p.routes.push(Route {
                            source: Source::ALL[param % 4],
                            module,
                            param: param as u8,
                            depth: if high { -1. } else { 1. },
                        });
                    }
                }
                p.lfos[0].clock = Clock::Hz(20.);
                p.random.clock = Clock::Hz(20.);
                p.random.smooth = 0.;
                p.routes.truncate(MAX_ROUTES);
                let mut x = noise(24000);
                x[1000] = f32::MAX;
                x[1001] = f32::NAN;
                let y = render(&p, &x);
                assert!(y.iter().all(|v| v.is_finite() && v.abs() <= RAIL));
            }
        }
        // A loop wrap and an odd-length buffer are both accepted.
        let mut rack = Rack::new(&Patch::preset(1), 97).unwrap();
        for start in [1000, 1256, 0, 256, u64::MAX / 4] {
            let mut b = [0.25; 513];
            rack.process(&mut b, start);
            assert!(b.iter().all(|v| v.is_finite()) && b[512] == 0.25);
        }
        rack.process(&mut [], 0);
    }

    #[test]
    fn invalid_graphs_are_rejected() {
        let good = Patch::preset(3);
        assert!(good.valid());
        let bad = |edit: &dyn Fn(&mut Patch)| {
            let mut p = good.clone();
            edit(&mut p);
            assert!(!p.valid());
            assert!(Rack::new(&p, 120).is_err() && p.to_json().is_err());
        };
        bad(&|p| p.modules[0].id = 3);
        bad(&|p| p.modules[1].params[0] = f32::NAN);
        bad(&|p| p.modules[1].params[0] = 1.);
        bad(&|p| p.modules[1].params.clear());
        bad(&|p| p.modules[1].chains.push(vec![]));
        bad(&|p| p.modules[0].chains.push(vec![]));
        bad(&|p| p.modules[0].chains.clear());
        bad(&|p| p.routes[0].module = 99);
        bad(&|p| p.routes[0].param = 99);
        bad(&|p| p.routes[0].depth = f32::INFINITY);
        bad(&|p| p.routes = vec![p.routes[0]; MAX_ROUTES + 1]);
        bad(&|p| p.macros[2] = -0.1);
        bad(&|p| p.lfos[0].clock = Clock::Beats(0.));
        bad(&|p| p.follower.attack_ms = 0.);
        bad(&|p| p.random.smooth = f32::NAN);
        assert!(Rack::new(&good, 0).is_err());

        let mut p = Patch::default();
        let mut at = p.insert(None, Module::new(Kind::Split)).unwrap();
        for _ in 1..MAX_DEPTH {
            at = p.nest(at, 0, Module::new(Kind::Split)).unwrap();
        }
        assert!(p.valid());
        p.nest(at, 1, Module::new(Kind::Gain)).unwrap();
        assert!(!p.valid());
        let mut p = Patch::default();
        // Large buffers no longer limit how many of a kind there can be.
        for kind in [Kind::Reverb, Kind::Echo] {
            for _ in 0..8 {
                p.insert(None, Module::new(kind)).unwrap();
            }
        }
        assert!(p.valid() && Rack::new(&p, 120).is_ok());
        let mut p = Patch::default();
        for _ in 0..MAX_MODULES {
            p.insert(None, Module::new(Kind::Gain)).unwrap();
        }
        assert!(p.valid() && p.insert(None, Module::new(Kind::Gain)).is_err());
    }

    #[test]
    fn patches_survive_json_exactly() {
        for i in 0..=PRESETS.len() {
            let mut p = Patch::preset(i);
            assert!(p.valid());
            p.macros[1] = 0.1 + 0.2;
            let back = Patch::from_json(&p.to_json().unwrap()).unwrap();
            assert_eq!(p, back);
            let x = noise(500);
            assert_eq!(render(&p, &x), render(&back, &x));
        }
        assert_eq!(Patch::from_json(b"{}").unwrap(), Patch::default());
        assert!(Patch::from_json(br#"{"path":"/etc/passwd"}"#).is_err());
        assert!(Patch::from_json(br#"{"macros":[9,0,0,0]}"#).is_err());
        assert!(Patch::from_json(&vec![b' '; MAX_PRESET + 1]).is_err());
    }

    #[test]
    fn editing_keeps_addresses_and_routes_consistent() {
        let mut p = Patch::preset(2);
        let ids = |p: &Patch| {
            (0..p.len())
                .map(|i| p.module(i).unwrap().id)
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(&p), [0, 1, 2, 3]);
        for i in 0..4 {
            assert_eq!(p.module_mut(i).unwrap().id, i as u16);
        }
        assert!(p.module(4).is_none() && p.module_mut(4).is_none());
        assert_eq!(p.shift(2, -1), Some(1));
        assert_eq!(ids(&p), [0, 2, 1, 3]);
        assert_eq!(p.shift(3, -1), Some(0));
        assert_eq!(ids(&p), [3, 0, 2, 1]);
        assert_eq!(p.insert(Some(2), Module::new(Kind::Gain)).unwrap(), 3);
        assert_eq!(ids(&p), [3, 0, 2, 4, 1]);
        assert_eq!(p.nest(1, 0, Module::new(Kind::Eq)).unwrap(), 2);
        assert!(p.nest(0, 0, Module::new(Kind::Eq)).is_err());
        assert!(p.valid() && p.routes.len() == 2);
        // Removing a split drops its contents and their routes.
        assert!(p.remove(1).is_some());
        assert_eq!(ids(&p), [3]);
        assert!(p.routes.is_empty() && p.valid());
        assert!(p.remove(5).is_none());
    }

    #[test]
    fn parameter_scales_round_trip() {
        for s in Kind::ALL.iter().flat_map(|k| k.specs()) {
            assert!(s.name.len() <= 12 && (s.min..=s.max).contains(&s.default));
            near(s.norm(s.min), 0., 1e-6);
            near(s.norm(s.max), 1., 1e-6);
            for i in 0..=20 {
                let v = s.value(i as f32 / 20.);
                near(s.norm(v), i as f32 / 20., 1e-4);
                assert!(s.show(v).chars().count() <= 12);
            }
        }
    }
}
