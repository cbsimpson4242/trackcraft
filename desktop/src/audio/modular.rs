// SPDX-License-Identifier: GPL-3.0-or-later
//! Free-form modular instrument and effect patches. A `Patch` is the bounded,
//! serializable graph of nodes and cables; an `Engine` is its prepared
//! runtime. Everything an engine needs is allocated by `Engine::new`, so
//! `process` never allocates, locks or fails.
//!
//! Every signal is stereo and any output reaches any input. Pitch is measured
//! in octaves from middle C and gates are open above one half. Nodes that
//! depend on a note run once per voice; all others run once. Voices are summed
//! where they enter a node of the second sort.
//!
//! The graph runs one frame at a time, so results do not depend on block size
//! and a loop through a delay is exactly one frame longer than its setting.
#![allow(dead_code)] // Classic loads patches but has no patch editor.
use super::automation::{Line, Param, Visit, TICK};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

const RATE: f32 = 48000.;
/// About +48 dBFS. Keeps extreme gain stages finite.
const RAIL: f32 = 256.;
const MIDDLE_C: f32 = 261.625_58;
const GATE: f32 = 0.5;

pub const MAX_NODES: usize = 32;
pub const MAX_CABLES: usize = 96;
pub const MAX_VOICES: u8 = 16;
/// Delays and reverbs own the only large buffers.
pub const MAX_SPACES: usize = 4;
pub const MAX_GLIDE: f32 = 5000.;
/// Largest cable amount in either direction.
pub const MAX_AMOUNT: f32 = 8.;
const MAX_INS: usize = 5;
const MAX_OUTS: usize = 4;
const MAX_PARAMS: usize = 6;
/// Longest delay in frames.
const DELAY: usize = 96000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Unit {
    Db,
    Hz,
    Ms,
    Percent,
    Semitones,
    Cents,
    Beats,
    Number,
    Whole,
    /// Whole numbers that select one of these names.
    Choice(&'static [&'static str]),
}

#[derive(Debug, PartialEq)]
pub struct Spec {
    pub name: &'static str,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub unit: Unit,
    log: bool,
}
const fn lin(name: &'static str, min: f32, max: f32, default: f32, unit: Unit) -> Spec {
    Spec {
        name,
        min,
        max,
        default,
        unit,
        log: false,
    }
}
const fn log(name: &'static str, min: f32, max: f32, default: f32, unit: Unit) -> Spec {
    Spec {
        name,
        min,
        max,
        default,
        unit,
        log: true,
    }
}
const fn choice(name: &'static str, names: &'static [&'static str]) -> Spec {
    lin(name, 0., names.len() as f32 - 1., 0., Unit::Choice(names))
}
impl Spec {
    pub fn norm(&self, value: f32) -> f32 {
        let v = value.clamp(self.min, self.max);
        if self.log {
            (v / self.min).ln() / (self.max / self.min).ln()
        } else {
            (v - self.min) / (self.max - self.min)
        }
        .clamp(0., 1.)
    }
    pub fn value(&self, norm: f32) -> f32 {
        let n = norm.clamp(0., 1.);
        let v = if self.log {
            self.min * (self.max / self.min).powf(n)
        } else {
            self.min + (self.max - self.min) * n
        };
        if self.whole() { v.round() } else { v }.clamp(self.min, self.max)
    }
    /// Values move in whole steps.
    pub fn whole(&self) -> bool {
        matches!(
            self.unit,
            Unit::Choice(_) | Unit::Whole | Unit::Semitones | Unit::Cents
        )
    }
    pub fn show(&self, v: f32) -> String {
        match self.unit {
            Unit::Db => format!("{v:.1} dB"),
            Unit::Hz if v >= 1000. => format!("{:.2} kHz", v / 1000.),
            Unit::Hz if v >= 100. => format!("{v:.0} Hz"),
            Unit::Hz => format!("{v:.2} Hz"),
            Unit::Ms if v >= 1000. => format!("{:.2} s", v / 1000.),
            Unit::Ms => format!("{v:.1} ms"),
            Unit::Percent => format!("{:.1}%", v * 100.),
            Unit::Semitones => format!("{v:+.0} st"),
            Unit::Cents => format!("{v:+.0} ct"),
            Unit::Beats => format!("{v:.2} beats"),
            Unit::Number => format!("{v:.2}"),
            Unit::Whole => format!("{v:.0}"),
            Unit::Choice(names) => names.get(v as usize).copied().unwrap_or("None").into(),
        }
    }
    fn accepts(&self, v: f32) -> bool {
        // The range check also rejects NaN.
        (self.min..=self.max).contains(&v) && (!self.whole() || v.fract() == 0.)
    }
}

/// What a kind of node looks like. Positions are part of the file format.
#[derive(Debug)]
pub struct Info {
    pub name: &'static str,
    pub ins: &'static [&'static str],
    pub outs: &'static [&'static str],
    pub params: &'static [Spec],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Input,
    Note,
    Oscillator,
    Noise,
    Lfo,
    Envelope,
    Follower,
    Value,
    Filter,
    Amp,
    Mixer,
    Pan,
    Drive,
    Delay,
    Reverb,
    Math,
    Slew,
    Quantize,
    Hold,
    Compare,
    Output,
}
use Unit::*;
const SYNC: &[&str] = &["Free", "Tempo"];
const MIX: Spec = lin("Mix", 0., 1., 1., Percent);
impl Kind {
    pub const ALL: [Kind; 21] = [
        Kind::Input,
        Kind::Note,
        Kind::Oscillator,
        Kind::Noise,
        Kind::Lfo,
        Kind::Envelope,
        Kind::Follower,
        Kind::Value,
        Kind::Filter,
        Kind::Amp,
        Kind::Mixer,
        Kind::Pan,
        Kind::Drive,
        Kind::Delay,
        Kind::Reverb,
        Kind::Math,
        Kind::Slew,
        Kind::Quantize,
        Kind::Hold,
        Kind::Compare,
        Kind::Output,
    ];
    pub fn info(self) -> &'static Info {
        macro_rules! info {
            ($name:literal, [$($i:literal),*], [$($o:literal),*], [$($p:expr),*]) => {
                const {
                    &Info {
                        name: $name,
                        ins: &[$($i),*],
                        outs: &[$($o),*],
                        params: &[$($p),*],
                    }
                }
            };
        }
        match self {
            Kind::Input => info!("Audio in", [], ["Audio"], [lin("Gain", -60., 24., 0., Db)]),
            Kind::Note => info!(
                "Note",
                [],
                ["Pitch", "Gate", "Velocity", "Random"],
                [lin("Transpose", -48., 48., 0., Semitones)]
            ),
            // Unpatched, Pitch follows the note.
            Kind::Oscillator => info!(
                "Oscillator",
                ["Pitch", "Bend", "Phase", "Level", "Width"],
                ["Audio"],
                [
                    choice("Shape", &["Sine", "Triangle", "Saw", "Pulse"]),
                    lin("Tune", -48., 48., 0., Semitones),
                    lin("Fine", -100., 100., 0., Cents),
                    lin("Width", 0.05, 0.95, 0.5, Percent),
                    lin("Level", 0., 1., 0.5, Percent)
                ]
            ),
            Kind::Noise => info!(
                "Noise",
                ["Level"],
                ["Audio"],
                [
                    lin("Level", 0., 1., 0.5, Percent),
                    lin("Darkness", 0., 1., 0., Percent)
                ]
            ),
            // Unpatched, the phase follows the timeline.
            Kind::Lfo => info!(
                "LFO",
                ["Reset", "Rate"],
                ["Out"],
                [
                    choice("Shape", &["Sine", "Triangle", "Saw", "Square", "Random"]),
                    choice("Clock", SYNC),
                    log("Rate", 0.01, 40., 1., Hz),
                    log("Length", 0.0625, 64., 4., Beats),
                    lin("Phase", 0., 1., 0., Percent),
                    choice("Range", &["Both ways", "Positive"])
                ]
            ),
            // Unpatched, Gate follows the note.
            Kind::Envelope => info!(
                "Envelope",
                ["Gate"],
                ["Out"],
                [
                    log("Attack", 0.1, 10000., 5., Ms),
                    log("Decay", 1., 10000., 300., Ms),
                    lin("Sustain", 0., 1., 0.7, Percent),
                    log("Release", 1., 10000., 200., Ms)
                ]
            ),
            Kind::Follower => info!(
                "Follower",
                ["Audio"],
                ["Out"],
                [
                    log("Attack", 0.1, 1000., 5., Ms),
                    log("Release", 1., 5000., 150., Ms),
                    lin("Gain", -24., 48., 0., Db)
                ]
            ),
            Kind::Value => info!("Value", [], ["Out"], [lin("Value", -4., 4., 1., Number)]),
            Kind::Filter => info!(
                "Filter",
                ["Audio", "Cutoff", "Resonance"],
                ["Audio"],
                [
                    choice("Mode", &["Low-pass", "Band-pass", "High-pass", "Notch"]),
                    log("Cutoff", 20., 20000., 1000., Hz),
                    log("Q", 0.5, 20., 0.707, Number),
                    MIX
                ]
            ),
            // Unpatched, Gain is fully open.
            Kind::Amp => info!(
                "Amplifier",
                ["Audio", "Gain"],
                ["Audio"],
                [lin("Level", 0., 2., 1., Percent)]
            ),
            Kind::Mixer => info!(
                "Mixer",
                ["In 1", "In 2", "In 3", "In 4"],
                ["Audio"],
                [
                    lin("Level 1", 0., 2., 1., Percent),
                    lin("Level 2", 0., 2., 1., Percent),
                    lin("Level 3", 0., 2., 1., Percent),
                    lin("Level 4", 0., 2., 1., Percent)
                ]
            ),
            Kind::Pan => info!(
                "Pan",
                ["Audio", "Pan"],
                ["Audio"],
                [
                    lin("Pan", -1., 1., 0., Number),
                    lin("Stereo", 0., 2., 1., Percent)
                ]
            ),
            Kind::Drive => info!(
                "Drive",
                ["Audio", "Drive"],
                ["Audio"],
                [
                    choice("Shape", &["Soft", "Hard", "Fold"]),
                    lin("Drive", 0., 36., 6., Db),
                    lin("Output", -36., 12., 0., Db),
                    MIX
                ]
            ),
            Kind::Delay => info!(
                "Delay",
                ["Audio", "Time"],
                ["Audio"],
                [
                    choice("Clock", SYNC),
                    log("Time", 0.1, 2000., 250., Ms),
                    log("Length", 0.0625, 4., 0.75, Beats),
                    lin("Feedback", 0., 0.98, 0.35, Percent),
                    lin("Damping", 0., 1., 0.3, Percent),
                    lin("Mix", 0., 1., 0.35, Percent)
                ]
            ),
            Kind::Reverb => info!(
                "Reverb",
                ["Audio"],
                ["Audio"],
                [
                    lin("Size", 0., 1., 0.6, Percent),
                    lin("Damping", 0., 1., 0.4, Percent),
                    lin("Mix", 0., 1., 0.3, Percent)
                ]
            ),
            // Unpatched, B is the parameter.
            Kind::Math => info!(
                "Math",
                ["A", "B"],
                ["Out"],
                [
                    choice("Do", &["Add", "Subtract", "Multiply", "Lowest", "Highest"]),
                    lin("B", -8., 8., 0., Number)
                ]
            ),
            Kind::Slew => info!(
                "Slew",
                ["In"],
                ["Out"],
                [
                    log("Rise", 0.1, 5000., 50., Ms),
                    log("Fall", 0.1, 5000., 50., Ms)
                ]
            ),
            Kind::Quantize => info!(
                "Quantizer",
                ["In"],
                ["Out"],
                [lin("Steps", 1., 48., 12., Whole)]
            ),
            // Unpatched, Trigger follows the note.
            Kind::Hold => info!("Sample hold", ["In", "Trigger"], ["Out"], []),
            // Unpatched, B is the parameter.
            Kind::Compare => info!(
                "Compare",
                ["A", "B"],
                ["Gate"],
                [lin("B", -8., 8., 0.5, Number)]
            ),
            Kind::Output => info!(
                "Audio out",
                ["Audio"],
                [],
                [lin("Level", -60., 12., 0., Db)]
            ),
        }
    }
    pub fn name(self) -> &'static str {
        self.info().name
    }
    fn space(self) -> bool {
        matches!(self, Kind::Delay | Kind::Reverb)
    }
    /// Always runs once, summing any voices it is fed.
    fn single(self) -> bool {
        self.space() || matches!(self, Kind::Input | Kind::Output)
    }
    /// Its first input is not something to pass on.
    fn generates(self) -> bool {
        matches!(
            self,
            Kind::Oscillator | Kind::Noise | Kind::Lfo | Kind::Envelope | Kind::Follower
        )
    }
    /// The input that follows the played note while nothing is patched to it.
    fn normal(self) -> Option<u8> {
        match self {
            Kind::Oscillator | Kind::Envelope => Some(0),
            Kind::Hold => Some(1),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Node {
    /// Stable cable address, unique within the patch.
    pub id: u16,
    /// Off, a processor passes its first input and a generator is silent.
    pub on: bool,
    pub kind: Kind,
    pub params: Vec<f32>,
}
impl Node {
    pub fn new(kind: Kind) -> Self {
        Self {
            id: 0,
            on: true,
            kind,
            params: kind.info().params.iter().map(|s| s.default).collect(),
        }
    }
}

/// Adds `amount` times an output to an input.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cable {
    pub from: u16,
    pub output: u8,
    pub to: u16,
    pub input: u8,
    pub amount: f32,
}
impl Cable {
    /// Both ends match, whatever the amount.
    pub fn parallel(&self, c: &Cable) -> bool {
        (self.from, self.output, self.to, self.input) == (c.from, c.output, c.to, c.input)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Patch {
    /// Off by default: an untouched track is passed through bit for bit.
    pub enabled: bool,
    /// One voice plays the newest held note.
    pub voices: u8,
    pub glide_ms: f32,
    pub nodes: Vec<Node>,
    pub cables: Vec<Cable>,
    /// Highest address of a removed node, as in `sound::Patch`.
    #[serde(skip_serializing_if = "unused")]
    pub retired: u16,
    /// Pages of remote controls, where they are not the usual ones.
    #[serde(skip_serializing_if = "crate::session::control::Book::is_empty")]
    pub remotes: crate::session::control::Book,
}
fn unused(id: &u16) -> bool {
    *id == 0
}
impl Default for Patch {
    fn default() -> Self {
        Self {
            enabled: false,
            voices: 8,
            glide_ms: 0.,
            nodes: vec![],
            cables: vec![],
            retired: 0,
            remotes: Default::default(),
        }
    }
}

/// Instruments first, then effects for the track's own audio.
pub const PRESETS: [&str; 8] = [
    "Poly saw",
    "FM keys",
    "Mono bass",
    "Soft pad",
    "Filter echo",
    "Ducked hall",
    "Auto pan",
    "Fold drive",
];

impl Patch {
    /// Check every limit; the reason is written for the person patching.
    pub fn check(&self) -> Result<()> {
        ensure!(
            (1..=MAX_VOICES).contains(&self.voices) && (0. ..=MAX_GLIDE).contains(&self.glide_ms),
            "Voice settings are out of range"
        );
        ensure!(self.remotes.valid(), "Remote controls are out of range");
        ensure!(
            self.nodes.len() <= MAX_NODES,
            "A patch has up to {MAX_NODES} nodes"
        );
        ensure!(
            self.cables.len() <= MAX_CABLES,
            "A patch has up to {MAX_CABLES} cables"
        );
        ensure!(
            self.nodes.iter().filter(|n| n.kind.space()).count() <= MAX_SPACES,
            "A patch has up to {MAX_SPACES} delays and reverbs"
        );
        for (i, n) in self.nodes.iter().enumerate() {
            let specs = n.kind.info().params;
            ensure!(
                self.nodes[..i].iter().all(|m| m.id != n.id),
                "Two nodes share an address"
            );
            ensure!(
                n.params.len() == specs.len()
                    && n.params.iter().zip(specs).all(|(v, s)| s.accepts(*v)),
                "{} has a value out of range",
                n.kind.name()
            );
        }
        for (i, c) in self.cables.iter().enumerate() {
            let end = |id| self.index_of(id).map(|i| self.nodes[i].kind.info());
            ensure!(
                end(c.from).is_some_and(|k| (c.output as usize) < k.outs.len())
                    && end(c.to).is_some_and(|k| (c.input as usize) < k.ins.len()),
                "A cable has a loose end"
            );
            ensure!(
                (-MAX_AMOUNT..=MAX_AMOUNT).contains(&c.amount),
                "A cable amount is out of range"
            );
            ensure!(
                !self.cables[..i].iter().any(|d| d.parallel(c)),
                "These two are already connected"
            );
        }
        ensure!(
            self.order().is_some(),
            "A loop needs a delay somewhere along it"
        );
        Ok(())
    }
    pub fn valid(&self) -> bool {
        self.check().is_ok()
    }

    /// Node positions with sources before their targets. A loop is cut in
    /// front of a delay, which then hears its input one frame late.
    fn order(&self) -> Option<Vec<usize>> {
        let mut out: Vec<usize> = vec![];
        while out.len() < self.nodes.len() {
            let left = || (0..self.nodes.len()).filter(|i| !out.contains(i));
            let ready = |i: &usize| {
                self.cables
                    .iter()
                    .filter(|c| c.to == self.nodes[*i].id)
                    .all(|c| out.iter().any(|&o| self.nodes[o].id == c.from))
            };
            let next = left()
                .find(ready)
                .or_else(|| left().find(|&i| self.nodes[i].kind == Kind::Delay))?;
            out.push(next);
        }
        Some(out)
    }
    /// By position, whether each node runs once per voice.
    pub fn voiced(&self) -> Vec<bool> {
        let mut out = vec![false; self.nodes.len()];
        for i in self.order().unwrap_or_default() {
            let n = &self.nodes[i];
            let mut feeds = self.cables.iter().filter(|c| c.to == n.id);
            out[i] = !n.kind.single()
                && (n.kind == Kind::Note
                    || n.kind
                        .normal()
                        .is_some_and(|p| !feeds.clone().any(|c| c.input == p))
                    || feeds.any(|c| self.index_of(c.from).is_some_and(|f| out[f])));
        }
        out
    }
    /// The patch replaces the track's audio. Until something reaches an audio
    /// output there is nothing to replace it with.
    pub fn active(&self) -> bool {
        self.enabled
            && self.cables.iter().any(|c| {
                self.index_of(c.to)
                    .is_some_and(|i| self.nodes[i].kind == Kind::Output)
            })
    }

    pub fn index_of(&self, id: u16) -> Option<usize> {
        self.nodes.iter().position(|n| n.id == id)
    }
    /// Add a node under a fresh address. Returns its position.
    pub fn add(&mut self, mut node: Node) -> Result<usize> {
        ensure!(
            self.nodes.len() < MAX_NODES,
            "A patch has up to {MAX_NODES} nodes"
        );
        ensure!(
            !node.kind.space() || self.nodes.iter().filter(|n| n.kind.space()).count() < MAX_SPACES,
            "A patch has up to {MAX_SPACES} delays and reverbs"
        );
        let free = |id: &u16| self.index_of(*id).is_none();
        let first = if self.retired > 0 {
            self.retired.saturating_add(1)
        } else {
            0
        };
        node.id = (first..=u16::MAX)
            .find(free)
            .or_else(|| (0..=u16::MAX).find(free))
            .unwrap();
        self.nodes.push(node);
        Ok(self.nodes.len() - 1)
    }
    /// Remove a node with its cables.
    pub fn remove(&mut self, i: usize) -> Option<Node> {
        (i < self.nodes.len()).then(|| {
            let n = self.nodes.remove(i);
            self.cables.retain(|c| c.from != n.id && c.to != n.id);
            self.retired = self.retired.max(n.id).max(1);
            n
        })
    }
    /// Change what a node is, keeping the cables that still fit.
    pub fn retype(&mut self, i: usize, kind: Kind) {
        let Some(n) = self.nodes.get_mut(i) else {
            return;
        };
        let (id, on, info) = (n.id, n.on, kind.info());
        *n = Node {
            id,
            on,
            ..Node::new(kind)
        };
        self.cables.retain(|c| {
            (c.from != id || (c.output as usize) < info.outs.len())
                && (c.to != id || (c.input as usize) < info.ins.len())
        });
    }
    /// Add a cable, or leave the patch alone and say why not. Returns its
    /// position.
    pub fn connect(&mut self, c: Cable) -> Result<usize> {
        self.cables.push(c);
        if let Err(e) = self.check() {
            self.cables.pop();
            return Err(e);
        }
        Ok(self.cables.len() - 1)
    }
    /// Drop every node that cannot be heard. Returns how many there were.
    pub fn tidy(&mut self) -> usize {
        let mut keep: Vec<u16> = self
            .nodes
            .iter()
            .filter(|n| n.kind == Kind::Output)
            .map(|n| n.id)
            .collect();
        let mut i = 0;
        while i < keep.len() {
            let to = keep[i];
            for c in self.cables.iter().filter(|c| c.to == to) {
                if !keep.contains(&c.from) {
                    keep.push(c.from);
                }
            }
            i += 1;
        }
        let before = self.nodes.len();
        for n in self.nodes.iter().filter(|n| !keep.contains(&n.id)) {
            self.retired = self.retired.max(n.id).max(1);
        }
        self.nodes.retain(|n| keep.contains(&n.id));
        self.cables.retain(|c| keep.contains(&c.to));
        before - self.nodes.len()
    }

    /// Factory patch by position in `PRESETS`; anything else is empty.
    pub fn preset(i: usize) -> Self {
        use Kind::*;
        type Set = (Kind, &'static [(usize, f32)]);
        type Wire = (u16, u8, u16, u8, f32);
        let (voices, glide_ms, nodes, cables): (u8, f32, &[Set], &[Wire]) = match i {
            0 => (
                8,
                0.,
                &[
                    (Oscillator, &[(0, 2.), (2, -7.), (4, 0.4)]),
                    (Oscillator, &[(0, 2.), (2, 7.), (4, 0.4)]),
                    (Filter, &[(1, 700.), (2, 1.6)]),
                    (Envelope, &[(0, 2.), (1, 450.), (2, 0.25), (3, 350.)]),
                    (Envelope, &[(0, 3.), (1, 600.), (2, 0.8), (3, 300.)]),
                    (Amp, &[]),
                    (Note, &[]),
                    (Amp, &[(0, 0.4)]),
                    (Output, &[]),
                ],
                &[
                    (0, 0, 2, 0, 1.),
                    (1, 0, 2, 0, 1.),
                    (3, 0, 2, 1, 3.),
                    (6, 0, 2, 1, 0.5),
                    (2, 0, 5, 0, 1.),
                    (4, 0, 5, 1, 1.),
                    (5, 0, 7, 0, 1.),
                    (6, 2, 7, 1, 1.),
                    (7, 0, 8, 0, 1.),
                ],
            ),
            1 => (
                12,
                0.,
                &[
                    (Note, &[]),
                    (Oscillator, &[(1, 12.), (4, 1.)]),
                    (Envelope, &[(0, 0.5), (1, 900.), (2, 0.1), (3, 400.)]),
                    (Amp, &[]),
                    (Oscillator, &[(4, 0.5)]),
                    (Envelope, &[(0, 1.), (1, 2500.), (2, 0.), (3, 350.)]),
                    (Amp, &[(0, 0.7)]),
                    (Math, &[(0, 2.)]),
                    (Output, &[]),
                ],
                &[
                    (1, 0, 3, 0, 1.),
                    (2, 0, 3, 1, 1.),
                    (3, 0, 4, 2, 0.35),
                    (5, 0, 7, 0, 1.),
                    (0, 2, 7, 1, 1.),
                    (4, 0, 6, 0, 1.),
                    (7, 0, 6, 1, 1.),
                    (6, 0, 8, 0, 1.),
                ],
            ),
            2 => (
                1,
                60.,
                &[
                    (Oscillator, &[(0, 3.), (3, 0.4), (4, 0.6)]),
                    (Oscillator, &[(1, -12.), (4, 0.6)]),
                    (Mixer, &[]),
                    (Filter, &[(1, 180.), (2, 3.)]),
                    (Envelope, &[(0, 1.), (1, 220.), (2, 0.2), (3, 120.)]),
                    (Drive, &[(1, 8.), (2, -3.)]),
                    (Envelope, &[(0, 1.), (1, 400.), (2, 0.8), (3, 80.)]),
                    (Amp, &[(0, 0.7)]),
                    (Output, &[]),
                ],
                &[
                    (0, 0, 2, 0, 1.),
                    (1, 0, 2, 1, 1.),
                    (2, 0, 3, 0, 1.),
                    (4, 0, 3, 1, 3.),
                    (3, 0, 5, 0, 1.),
                    (5, 0, 7, 0, 1.),
                    (6, 0, 7, 1, 1.),
                    (7, 0, 8, 0, 1.),
                ],
            ),
            3 => (
                8,
                0.,
                &[
                    (Note, &[]),
                    (Oscillator, &[(0, 3.), (4, 0.35)]),
                    (Oscillator, &[(0, 1.), (2, 6.), (4, 0.5)]),
                    (Lfo, &[(0, 1.), (2, 0.35)]),
                    (Filter, &[(1, 1400.), (2, 0.8)]),
                    (Envelope, &[(0, 700.), (1, 1500.), (2, 0.8), (3, 1400.)]),
                    (Amp, &[(0, 0.35)]),
                    (Pan, &[]),
                    (Reverb, &[(0, 0.75), (2, 0.4)]),
                    (Output, &[]),
                ],
                &[
                    (3, 0, 1, 4, 0.3),
                    (3, 0, 4, 1, 0.4),
                    (1, 0, 4, 0, 1.),
                    (2, 0, 4, 0, 1.),
                    (4, 0, 6, 0, 1.),
                    (5, 0, 6, 1, 1.),
                    (6, 0, 7, 0, 1.),
                    (0, 3, 7, 1, 0.5),
                    (7, 0, 8, 0, 1.),
                    (8, 0, 9, 0, 1.),
                ],
            ),
            4 => (
                1,
                0.,
                &[
                    (Input, &[]),
                    (Lfo, &[(1, 1.), (3, 8.)]),
                    (Filter, &[(1, 1800.), (2, 1.8)]),
                    // The echo path leaves the delay, darkens and returns.
                    (Delay, &[(0, 1.), (3, 0.), (5, 1.)]),
                    (Filter, &[(1, 2200.)]),
                    (Mixer, &[(1, 0.5)]),
                    (Output, &[]),
                ],
                &[
                    (0, 0, 2, 0, 1.),
                    (1, 0, 2, 1, 1.2),
                    (2, 0, 3, 0, 1.),
                    (3, 0, 4, 0, 1.),
                    (4, 0, 3, 0, 0.55),
                    (2, 0, 5, 0, 1.),
                    (4, 0, 5, 1, 1.),
                    (5, 0, 6, 0, 1.),
                ],
            ),
            5 => (
                1,
                0.,
                &[
                    (Input, &[]),
                    (Reverb, &[(0, 0.8), (2, 1.)]),
                    (Follower, &[(0, 3.), (1, 280.)]),
                    (Math, &[(0, 1.), (1, 0.)]),
                    (Value, &[(0, 1.)]),
                    (Math, &[(0, 4.), (1, 0.)]),
                    (Amp, &[(0, 0.6)]),
                    (Output, &[]),
                ],
                &[
                    (0, 0, 1, 0, 1.),
                    (0, 0, 2, 0, 1.),
                    (4, 0, 3, 0, 1.),
                    (2, 0, 3, 1, 1.),
                    (3, 0, 5, 0, 1.),
                    (1, 0, 6, 0, 1.),
                    (5, 0, 6, 1, 1.),
                    (0, 0, 7, 0, 1.),
                    (6, 0, 7, 0, 1.),
                ],
            ),
            6 => (
                1,
                0.,
                &[
                    (Input, &[]),
                    (Lfo, &[(1, 1.), (3, 2.)]),
                    (Pan, &[]),
                    (Output, &[]),
                ],
                &[(0, 0, 2, 0, 1.), (1, 0, 2, 1, 0.8), (2, 0, 3, 0, 1.)],
            ),
            7 => (
                1,
                0.,
                &[
                    (Input, &[]),
                    (Follower, &[(0, 2.), (1, 120.)]),
                    (Drive, &[(0, 2.), (1, 6.), (2, -6.), (3, 0.6)]),
                    (Filter, &[(1, 7000.)]),
                    (Output, &[]),
                ],
                &[
                    (0, 0, 1, 0, 1.),
                    (0, 0, 2, 0, 1.),
                    (1, 0, 2, 1, 0.4),
                    (2, 0, 3, 0, 1.),
                    (3, 0, 4, 0, 1.),
                ],
            ),
            _ => return Self::default(),
        };
        Self {
            enabled: true,
            retired: 0,
            remotes: Default::default(),
            voices,
            glide_ms,
            nodes: nodes
                .iter()
                .enumerate()
                .map(|(id, (kind, set))| {
                    let mut n = Node::new(*kind);
                    n.id = id as u16;
                    for &(p, v) in *set {
                        n.params[p] = v;
                    }
                    n
                })
                .collect(),
            cables: cables
                .iter()
                .map(|&(from, output, to, input, amount)| Cable {
                    from,
                    output,
                    to,
                    input,
                    amount,
                })
                .collect(),
        }
    }

    /// Standalone preset file contents.
    pub fn to_json(&self) -> Result<Vec<u8>> {
        self.check()?;
        Ok(serde_json::to_vec_pretty(self)?)
    }
    pub fn from_json(data: &[u8]) -> Result<Self> {
        ensure!(data.len() <= 1 << 20, "Modular patch is too large");
        let p: Self = serde_json::from_slice(data)?;
        p.check()?;
        Ok(p)
    }
}

type Frame = [f32; 2];

fn amp(db: f32) -> f32 {
    10f32.powf(db / 20.)
}
/// Per-frame coefficient that covers all but 1/10000 of the way in `ms`.
fn reach(ms: f32) -> f32 {
    1. - (-9.21 / (ms.max(0.02) * RATE / 1000.)).exp()
}
/// Remove denormals from recursive state.
fn flush(x: f32) -> f32 {
    if x.abs() < 1e-20 {
        0.
    } else {
        x
    }
}
/// One bad sample must not poison recursive state.
fn safe(x: f32) -> f32 {
    if x.is_finite() {
        x.clamp(-RAIL, RAIL)
    } else {
        0.
    }
}
/// Repeatable random number in -1..1 that can be read in any order.
fn random(seed: u64, i: u64) -> f32 {
    let mut z = (seed << 40 ^ i).wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    ((z ^ (z >> 31)) >> 40) as f32 / (1u32 << 23) as f32 - 1.
}
/// Rounds off a step at phase 0 so it aliases far less.
fn blep(t: f32, step: f32) -> f32 {
    if t < step {
        let x = t / step;
        x + x - x * x - 1.
    } else if t > 1. - step {
        let x = (t - 1.) / step;
        x * x + x + x + 1.
    } else {
        0.
    }
}

struct Echo {
    data: Box<[Frame]>,
    at: usize,
}
struct Hall {
    lines: [Box<[f32]>; 8],
    at: [usize; 8],
    low: [f32; 8],
}
/// Mutually prime lengths, 30 to 58 ms.
const LINES: [usize; 8] = [1433, 1601, 1867, 2053, 2251, 2399, 2617, 2797];

enum Space {
    None,
    Echo(Echo),
    Hall(Box<Hall>),
}

/// Running state of one node in one voice. Each kind uses what it needs.
#[derive(Clone, Copy)]
struct Cell {
    phase: f64,
    /// Phase per frame, or filter coefficients, for the inputs in `key`.
    step: f32,
    coef: [f32; 3],
    key: Frame,
    svf: [Frame; 2],
    level: f32,
    hold: Frame,
    gate: bool,
    attack: bool,
}
impl Cell {
    const NEW: Self = Self {
        phase: 0.,
        step: 0.,
        coef: [0.; 3],
        key: [f32::NAN; 2],
        svf: [[0.; 2]; 2],
        level: 0.,
        hold: [0.; 2],
        gate: false,
        attack: false,
    };
    /// Whether the gate opened on this frame.
    fn opened(&mut self, x: f32) -> bool {
        let open = x > GATE;
        let edge = open && !self.gate;
        self.gate = open;
        edge
    }
}

struct Wire {
    from: usize,
    voiced: bool,
    output: usize,
    input: usize,
    amount: f32,
}
/// An automated parameter of one node.
struct Moving {
    param: usize,
    line: Line,
    /// Added on every frame until the end of the tick.
    step: f32,
    to: f32,
}
/// A setting as the node uses it.
fn prepared(kind: Kind, s: &Spec, v: f32) -> f32 {
    match (kind, s.unit) {
        (Kind::Drive, Unit::Db) if s.name == "Drive" => v,
        (Kind::Envelope, _) if s.name == "Attack" => 1000. / (v * RATE),
        (Kind::Delay, Unit::Ms) => v * RATE / 1000.,
        (_, Unit::Db) => amp(v),
        (_, Unit::Ms) => reach(v),
        _ => v,
    }
}
/// A prepared node. `p` has levels as linear gains and times as coefficients.
struct Proc {
    id: u16,
    moving: Vec<Moving>,
    kind: Kind,
    on: bool,
    voiced: bool,
    seed: u64,
    p: [f32; MAX_PARAMS],
    wires: Vec<Wire>,
    patched: [bool; MAX_INS],
    cells: Vec<Cell>,
    space: Space,
}

#[derive(Clone, Copy, Default)]
struct Voice {
    active: bool,
    gate: bool,
    /// The gate closes for one frame so envelopes start over.
    again: bool,
    /// Fading out; nothing but a new note brings it back.
    ending: bool,
    key: u8,
    velocity: f32,
    random: f32,
    pitch: f32,
    target: f32,
    life: f32,
    serial: u64,
    /// Semitones, pressure, timbre, gain and pan of its own.
    feel: [f32; 5],
}
/// A voice whose note does nothing.
const STILL: [f32; 5] = [0., 0., 0., 1., 0.];

/// What every node may read on the current frame.
#[derive(Clone, Copy)]
struct Now {
    frame: u64,
    /// Timeline position in beats, and beats per frame.
    beat: f64,
    tempo: f64,
}

impl Proc {
    fn new(n: &Node, voiced: bool, voices: usize) -> Self {
        let mut p = [0.; MAX_PARAMS];
        for ((to, v), s) in p.iter_mut().zip(&n.params).zip(n.kind.info().params) {
            *to = prepared(n.kind, s, *v);
        }
        Self {
            id: n.id,
            moving: vec![],
            kind: n.kind,
            on: n.on,
            voiced,
            seed: n.id as u64,
            p,
            wires: vec![],
            patched: [false; MAX_INS],
            cells: vec![Cell::NEW; if voiced { voices } else { 1 }],
            space: match n.kind {
                Kind::Delay => Space::Echo(Echo {
                    data: vec![[0.; 2]; DELAY + 2].into(),
                    at: 0,
                }),
                Kind::Reverb => Space::Hall(Box::new(Hall {
                    lines: LINES.map(|n| vec![0.; n].into()),
                    at: [0; 8],
                    low: [0.; 8],
                })),
                _ => Space::None,
            },
        }
    }
    /// Move automated settings to where they belong on this frame. Whole
    /// numbers and choices change at once, the rest in straight lines from
    /// one tick to the next.
    fn turn(&mut self, frame: u64, first: bool, jumped: bool) {
        let tick = frame.is_multiple_of(TICK) || jumped;
        let specs = self.kind.info().params;
        for m in &mut self.moving {
            let spec = &specs[m.param];
            let p = &mut self.p[m.param];
            if spec.whole() {
                *p = prepared(self.kind, spec, spec.value(m.line.at(frame)));
                continue;
            }
            if tick {
                if !jumped {
                    *p = m.to;
                }
                let end = frame | (TICK - 1);
                m.to = prepared(self.kind, spec, spec.value(m.line.at(end)));
                if first {
                    *p = m.to;
                }
                m.step = (m.to - *p) / (end - frame + 1) as f32;
            }
            *p += m.step;
        }
        if tick && self.kind == Kind::Filter {
            // Its coefficients are only worked out again for a new key.
            for c in &mut self.cells {
                c.key[0] = f32::NAN;
            }
        }
    }
    fn reset(&mut self) {
        self.cells.fill(Cell::NEW);
        match &mut self.space {
            Space::None => {}
            Space::Echo(e) => e.data.fill([0.; 2]),
            Space::Hall(h) => {
                h.lines.iter_mut().for_each(|l| l.fill(0.));
                h.low = [0.; 8];
            }
        }
    }

    /// Compute one frame. `x` holds the summed inputs and `v` the voice, which
    /// is silent for nodes that run once.
    fn run(
        &mut self,
        slot: usize,
        x: &[Frame; MAX_INS],
        v: &Voice,
        now: Now,
        audio: Frame,
        out: &mut [Frame; MAX_OUTS],
    ) {
        if !self.on {
            *out = [[0.; 2]; MAX_OUTS];
            if !self.kind.generates() {
                out[0] = x[0].map(safe);
            }
            return;
        }
        let p = &self.p;
        let on = &self.patched;
        let c = &mut self.cells[slot];
        let gate = if v.gate && !v.again { 1. } else { 0. };
        let both = |x: f32| [x; 2];
        let y = match self.kind {
            Kind::Input => audio.map(|a| a * p[0]),
            Kind::Note => {
                out[1] = both(gate);
                out[2] = both(v.velocity);
                out[3] = both(v.random);
                both(v.pitch + p[0] / 12.)
            }
            Kind::Oscillator => {
                let pitch = if on[0] { x[0][0] } else { v.pitch };
                let pitch = pitch + x[1][0] + p[1] / 12. + p[2] / 1200.;
                if c.key[0] != pitch {
                    c.key[0] = pitch;
                    c.step = (MIDDLE_C * pitch.exp2()).min(RATE * 0.45) / RATE;
                }
                let step = c.step;
                let wrap = |p: f64| (p.rem_euclid(1.) as f32).min(0.999_999_9);
                let t = wrap(c.phase + x[2][0] as f64);
                let y = match p[0] as u8 {
                    0 => (std::f32::consts::TAU * t).sin(),
                    1 => 1. - 4. * ((t + 0.25).fract() - 0.5).abs(),
                    2 => 2. * t - 1. - blep(t, step),
                    _ => {
                        let w = (p[3] + x[4][0]).clamp(0.05, 0.95);
                        let high = if t < w { 1. } else { -1. };
                        let edges = blep(t, step) - blep((t - w + 1.).fract(), step);
                        // Without the offset a narrow pulse would carry.
                        high + edges - (2. * w - 1.)
                    }
                };
                c.phase = (c.phase + step as f64).fract();
                let gain = if on[3] { x[3] } else { both(1.) };
                gain.map(|g| y * p[4] * g)
            }
            Kind::Noise => {
                let gain = if on[0] { x[0] } else { both(1.) };
                let dark = 1. - p[1] * 0.98;
                for ch in 0..2 {
                    let seed = self.seed << 8 | (slot as u64) << 1 | ch as u64;
                    let y = random(seed, now.frame);
                    c.hold[ch] = flush(c.hold[ch] + (y - c.hold[ch]) * dark);
                }
                [0, 1].map(|ch| c.hold[ch] * p[0] * gain[ch])
            }
            Kind::Lfo => {
                let tempo = p[1] > 0.;
                let rate = if tempo {
                    now.tempo / p[3] as f64
                } else {
                    p[2] as f64 / RATE as f64
                };
                let cycles = if on[0] || on[1] {
                    if c.opened(x[0][0]) {
                        c.phase = 0.;
                    }
                    let at = c.phase;
                    let bend = if on[1] { x[1][0].exp2() as f64 } else { 1. };
                    c.phase += (rate * bend).min(0.5);
                    at
                } else if tempo {
                    now.beat / p[3] as f64
                } else {
                    now.frame as f64 * rate
                };
                let cycles = cycles + p[4] as f64;
                let t = cycles.rem_euclid(1.) as f32;
                let y = match p[0] as u8 {
                    0 => (std::f32::consts::TAU * t).sin(),
                    1 => 1. - 4. * ((t + 0.25).fract() - 0.5).abs(),
                    2 => 2. * t - 1.,
                    3 if t < 0.5 => 1.,
                    3 => -1.,
                    _ => random(self.seed << 8 | slot as u64, cycles.floor() as i64 as u64),
                };
                both(if p[5] > 0. { (y + 1.) / 2. } else { y })
            }
            Kind::Envelope => {
                if c.opened(if on[0] { x[0][0] } else { gate }) {
                    c.attack = true;
                }
                if !c.gate {
                    c.attack = false;
                    c.level -= c.level * p[3];
                    if c.level < 1e-4 {
                        c.level = 0.;
                    }
                } else if c.attack {
                    c.level += p[0];
                    if c.level >= 1. {
                        c.level = 1.;
                        c.attack = false;
                    }
                } else {
                    c.level = flush(c.level + (p[2] - c.level) * p[1]);
                }
                both(c.level)
            }
            Kind::Follower => {
                let peak = x[0][0].abs().max(x[0][1].abs());
                let rate = if peak > c.level { p[0] } else { p[1] };
                c.level = flush(c.level + (peak - c.level) * rate);
                both(c.level * p[2])
            }
            Kind::Value => both(p[0]),
            Kind::Filter => {
                let key = [x[1][0], x[2][0]];
                // About a cent of movement is needed to work it out again. The
                // first key is not a number, so it never counts as near.
                let near = |i: usize| (key[i] - c.key[i]).abs() < 1e-3;
                if !(near(0) && near(1)) {
                    c.key = key;
                    let hz = (p[1] * key[0].exp2()).clamp(20., 20000.);
                    let g = (std::f32::consts::PI * hz / RATE).tan();
                    let k = 1. / (p[2] * key[1].exp2()).clamp(0.5, 20.);
                    let a = 1. / (1. + g * (g + k));
                    c.coef = [a, g * a, g * g * a];
                    c.step = k;
                }
                // Trapezoidal state-variable filter (Simper), stable while
                // its cutoff moves.
                let (a, k) = (c.coef, c.step);
                [0, 1].map(|ch| {
                    let x = x[0][ch];
                    let s = &mut c.svf[ch];
                    let v3 = x - s[1];
                    let v1 = a[0] * s[0] + a[1] * v3;
                    let v2 = s[1] + a[1] * s[0] + a[2] * v3;
                    *s = [flush(2. * v1 - s[0]), flush(2. * v2 - s[1])];
                    let y = match p[0] as u8 {
                        0 => v2,
                        1 => k * v1,
                        2 => x - k * v1 - v2,
                        _ => x - k * v1,
                    };
                    x + (y - x) * p[3]
                })
            }
            Kind::Amp => {
                let gain = if on[1] { x[1] } else { both(1.) };
                [0, 1].map(|ch| x[0][ch] * gain[ch] * p[0])
            }
            Kind::Mixer => [0, 1].map(|ch| (0..4).map(|i| x[i][ch] * p[i]).sum()),
            Kind::Pan => {
                let pan = (p[0] + x[1][0]).clamp(-1., 1.);
                // Blends each side with mid, so full stereo is exact.
                let mid = (x[0][0] + x[0][1]) * 0.5 * (1. - p[1]);
                [
                    (x[0][0] * p[1] + mid) * (1. - pan).min(1.),
                    (x[0][1] * p[1] + mid) * (1. + pan).min(1.),
                ]
            }
            Kind::Drive => {
                // A full input sweeps the whole range.
                let db = p[1] + x[1][0] * 36.;
                if c.key[0] != db {
                    c.key[0] = db;
                    c.step = amp(db.clamp(0., 48.));
                }
                x[0].map(|x| {
                    let y = x * c.step;
                    let y = match p[0] as u8 {
                        0 => y.tanh(),
                        1 => y.clamp(-1., 1.),
                        _ => (y * std::f32::consts::FRAC_PI_2).sin(),
                    };
                    x + (y * p[2] - x) * p[3]
                })
            }
            Kind::Delay => {
                let Space::Echo(e) = &mut self.space else {
                    return;
                };
                let base = if p[0] > 0. {
                    (p[2] as f64 / now.tempo) as f32
                } else {
                    p[1]
                };
                let bend = if on[1] { x[1][0].exp2() } else { 1. };
                let goal = (base * bend).clamp(1., DELAY as f32);
                // Time changes glide, as moving a tape head would.
                c.level = if c.level == 0. {
                    goal
                } else {
                    c.level + (goal - c.level) * 0.001
                };
                let n = e.data.len();
                let whole = (c.level as usize).clamp(1, DELAY);
                let part = c.level - whole as f32;
                let a = e.data[(e.at + n - whole) % n];
                let b = e.data[(e.at + n - whole - 1) % n];
                let damp = 1. - p[4] * 0.9;
                let y = [0, 1].map(|ch| {
                    let wet = a[ch] + (b[ch] - a[ch]) * part;
                    c.hold[ch] = flush(c.hold[ch] + (wet - c.hold[ch]) * damp);
                    // Bounded, as a patched loop may have any gain.
                    e.data[e.at][ch] = (x[0][ch] + c.hold[ch] * p[3]).clamp(-4., 4.);
                    x[0][ch] + (wet - x[0][ch]) * p[5]
                });
                e.at = (e.at + 1) % n;
                y
            }
            Kind::Reverb => {
                let Space::Hall(h) = &mut self.space else {
                    return;
                };
                let feedback = 0.7 + 0.28 * p[0];
                let damp = 1. - p[1] * 0.8;
                let mut wet = [0.; 2];
                let mut sum = 0.;
                let mut taps = [0.; 8];
                for (i, tap) in taps.iter_mut().enumerate() {
                    let y = h.lines[i][h.at[i]];
                    h.low[i] = flush(h.low[i] + (y - h.low[i]) * damp);
                    *tap = h.low[i];
                    sum += *tap;
                    wet[i % 2] += y * 0.5;
                }
                for i in 0..8 {
                    // A Householder reflection spreads echoes without gain.
                    let y = (taps[i] - sum * 0.25) * feedback;
                    let sign = if i % 4 < 2 { 0.5 } else { -0.5 };
                    h.lines[i][h.at[i]] = flush(x[0][i % 2] * sign + y);
                    h.at[i] = (h.at[i] + 1) % LINES[i];
                }
                [0, 1].map(|ch| x[0][ch] + (wet[ch] - x[0][ch]) * p[2])
            }
            Kind::Math => {
                let b = if on[1] { x[1] } else { both(p[1]) };
                [0, 1].map(|ch| {
                    let (a, b) = (x[0][ch], b[ch]);
                    match p[0] as u8 {
                        0 => a + b,
                        1 => a - b,
                        2 => a * b,
                        3 => a.min(b),
                        _ => a.max(b),
                    }
                })
            }
            Kind::Slew => {
                for (y, x) in c.hold.iter_mut().zip(x[0]) {
                    *y = flush(*y + (x - *y) * if x > *y { p[0] } else { p[1] });
                }
                c.hold
            }
            Kind::Quantize => x[0].map(|x| (x * p[0]).round() / p[0]),
            Kind::Hold => {
                if c.opened(if on[1] { x[1][0] } else { gate }) {
                    c.hold = x[0];
                }
                c.hold
            }
            Kind::Compare => {
                let b = if on[1] { x[1] } else { both(p[0]) };
                [0, 1].map(|ch| if x[0][ch] > b[ch] { 1. } else { 0. })
            }
            Kind::Output => x[0].map(|x| x * p[0]),
        };
        // Bounded here, sums of any inputs are finite too.
        out[0] = y.map(safe);
    }
}

/// Prepared patch for one track.
pub struct Engine {
    active: bool,
    procs: Vec<Proc>,
    /// Latest outputs, `voices.len()` slots per node.
    outs: Vec<[Frame; MAX_OUTS]>,
    voices: Vec<Voice>,
    glide: f32,
    /// Press order of the held keys, zero when up.
    held: [u64; 128],
    serial: u64,
    last: Option<f32>,
    bpm: u32,
    /// Beats at `origin.1`, which moves with each tempo section.
    origin: (f64, f64),
    /// Next frame expected, once running. Only kept while anything moves.
    next: Option<u64>,
    moves: bool,
    /// Movements of notes in the next block.
    touches: Vec<super::notes::Touch>,
}
impl Engine {
    pub fn new(patch: &Patch, bpm: u32) -> Result<Self> {
        patch.check()?;
        ensure!(bpm > 0, "Tempo must be above zero");
        let active = patch.active();
        let voices = patch.voices as usize;
        let mut procs = vec![];
        if active {
            let order = patch.order().unwrap_or_default();
            let voiced = patch.voiced();
            for &i in &order {
                let n = &patch.nodes[i];
                let mut p = Proc::new(n, voiced[i], voices);
                for c in patch.cables.iter().filter(|c| c.to == n.id) {
                    let at = patch.index_of(c.from);
                    let from = order.iter().position(|&o| Some(o) == at);
                    let Some(from) = from else { continue };
                    p.patched[c.input as usize] = true;
                    p.wires.push(Wire {
                        from,
                        voiced: voiced[order[from]],
                        output: c.output as usize,
                        input: c.input as usize,
                        amount: c.amount,
                    });
                }
                procs.push(p);
            }
        }
        Ok(Self {
            active,
            outs: vec![[[0.; 2]; MAX_OUTS]; procs.len() * voices],
            procs,
            voices: vec![Voice::default(); voices],
            glide: if patch.glide_ms > 0. {
                reach(patch.glide_ms)
            } else {
                1.
            },
            held: [0; 128],
            serial: 0,
            last: None,
            bpm,
            origin: (0., 0.),
            next: None,
            moves: false,
            touches: Vec::with_capacity(if active { 4096 } else { 0 }),
        })
    }

    /// Put curves on the settings of nodes.
    pub(super) fn bind(&mut self, lines: impl IntoIterator<Item = Line>) {
        for line in lines {
            let Param::Node { node, param, .. } = line.param else {
                continue;
            };
            if let Some(p) = self.procs.iter_mut().find(|p| p.id == node) {
                let param = param as usize;
                p.moving.push(Moving {
                    param,
                    line,
                    step: 0.,
                    to: p.p[param],
                });
                self.moves = true;
            }
        }
    }
    pub(super) fn visit(&mut self, f: Visit) {
        for p in &mut self.procs {
            p.moving.iter_mut().for_each(|m| f(&mut m.line));
        }
    }

    /// Follow a tempo change, as `sound::Rack::section` does. Optional while
    /// the whole session keeps the tempo given to `new`.
    pub(super) fn section(&mut self, s: crate::session::Section) {
        if s.bpm > 0 {
            self.bpm = s.bpm;
            self.origin = (s.beats, s.frame as f64);
        }
    }

    /// Silence every voice and tail, as after a seek. Allocates nothing.
    pub fn reset(&mut self) {
        self.procs.iter_mut().for_each(Proc::reset);
        self.outs.fill([[0.; 2]; MAX_OUTS]);
        self.voices.fill(Voice::default());
        self.held = [0; 128];
        self.serial = 0;
        self.last = None;
    }

    /// What held notes do in the block that `process` gets next. The Note node
    /// gives out their bend, and pressure and gain set the level of the voice.
    pub(super) fn express(&mut self, touches: &[super::notes::Touch]) {
        if self.active {
            let room = self.touches.capacity() - self.touches.len();
            self.touches
                .extend_from_slice(&touches[..touches.len().min(room)]);
        }
    }

    /// Whether notes are still sounding, tails of delays aside.
    pub fn sounding(&self) -> bool {
        self.voices.iter().any(|v| v.active)
    }

    fn note(&mut self, key: u8, velocity: u8, frame: u64) {
        if key > 127 {
            return;
        }
        let pitch = |key: u8| (key as f32 - 60.) / 12.;
        if velocity == 0 {
            self.held[key as usize] = 0;
            if let [v] = &mut self.voices[..] {
                // One voice falls back to the newest key still down.
                let newest = (0..128u8).max_by_key(|&k| self.held[k as usize]);
                let newest = newest.filter(|&k| self.held[k as usize] > 0);
                if let (true, true, Some(k)) = (v.gate, v.key == key, newest) {
                    v.key = k;
                    v.target = pitch(k);
                    self.last = Some(v.target);
                    return;
                }
            }
            for v in &mut self.voices {
                if v.key == key {
                    v.gate = false;
                }
            }
            return;
        }
        self.serial += 1;
        self.held[key as usize] = self.serial;
        // The same key again, then a free voice, then the oldest released
        // one, then the oldest of all.
        let slot = (0..self.voices.len())
            .min_by_key(|&i| {
                let v = &self.voices[i];
                let rank = match (v.active, v.gate) {
                    (true, true) if v.key == key => 0,
                    (false, _) => 1,
                    (true, false) => 2,
                    (true, true) => 3,
                };
                (rank, v.serial)
            })
            .unwrap_or(0);
        if !self.voices[slot].active {
            for (i, p) in self.procs.iter_mut().enumerate().filter(|(_, p)| p.voiced) {
                p.cells[slot] = Cell::NEW;
                self.outs[i * self.voices.len() + slot] = [[0.; 2]; MAX_OUTS];
            }
        }
        let v = &mut self.voices[slot];
        let target = pitch(key);
        *v = Voice {
            active: true,
            gate: true,
            again: v.active && v.gate,
            ending: false,
            key,
            velocity: velocity.min(127) as f32 / 127.,
            random: random(1 << 20 | key as u64, frame),
            pitch: if v.active {
                v.pitch
            } else {
                self.last.unwrap_or(target)
            },
            target,
            // A stolen voice comes back up from wherever its fade was.
            life: if v.active { v.life } else { 1. },
            serial: self.serial,
            feel: STILL,
        };
        self.last = Some(target);
    }

    /// Process interleaved stereo in place. `frame` is the timeline frame of
    /// the first pair. Events are (offset in this block, key, velocity) in
    /// playing order, with velocity zero for a release. Voices and tails carry
    /// across timeline jumps unless `reset` is called.
    pub fn process(&mut self, pcm: &mut [f32], events: &[(u16, u8, u8)], frame: u64) {
        if !self.active {
            return;
        }
        let tempo = self.bpm as f64 / (60. * RATE as f64);
        let mut events = events.iter().peekable();
        let mut touch = 0;
        for (i, f) in pcm.chunks_exact_mut(2).enumerate() {
            let at = frame.wrapping_add(i as u64);
            while let Some(&(_, key, velocity)) = events.next_if(|e| e.0 as usize <= i) {
                self.note(key, velocity, at);
            }
            while let Some(&t) = self.touches.get(touch).filter(|t| t.at as usize <= i) {
                touch += 1;
                let mine = self.voices.iter_mut().filter(|v| v.gate && v.key == t.key);
                mine.for_each(|v| v.feel[t.lane as usize] = t.value);
            }
            let now = Now {
                frame: at,
                beat: self.origin.0 + (at as f64 - self.origin.1) * tempo,
                tempo,
            };
            if self.moves {
                let first = self.next.is_none();
                // A jump begins a new line wherever it lands.
                let jumped = self.next != Some(at);
                for p in self.procs.iter_mut().filter(|p| !p.moving.is_empty()) {
                    p.turn(at, first, jumped);
                }
                self.next = Some(at + 1);
            }
            let y = self.frame([safe(f[0]), safe(f[1])], now);
            f.copy_from_slice(&y);
        }
        self.touches.clear();
        // An offset past the end still counts, or a release could be lost.
        let end = frame.wrapping_add(pcm.len() as u64 / 2);
        for &(_, key, velocity) in events {
            self.note(key, velocity, end);
        }
    }

    fn frame(&mut self, audio: Frame, now: Now) -> Frame {
        let slots = self.voices.len();
        for v in self.voices.iter_mut().filter(|v| v.active) {
            v.pitch += (v.target - v.pitch) * self.glide;
            if (v.target - v.pitch).abs() < 1e-5 {
                v.pitch = v.target;
            }
        }
        let mut mix = [0.; 2];
        let silent = Voice::default();
        for (n, p) in self.procs.iter_mut().enumerate() {
            for slot in 0..if p.voiced { slots } else { 1 } {
                let mut own = if p.voiced { self.voices[slot] } else { silent };
                own.pitch += own.feel[0] / 12.;
                let v = &own;
                if p.voiced && !v.active {
                    continue;
                }
                let mut x = [[0.; 2]; MAX_INS];
                for w in &p.wires {
                    let source = &self.outs[w.from * slots..][..slots];
                    let to = &mut x[w.input];
                    let mut add = |f: Frame, gain: f32| {
                        to[0] += f[0] * gain;
                        to[1] += f[1] * gain;
                    };
                    match (w.voiced, p.voiced) {
                        (false, _) => add(source[0][w.output], w.amount),
                        (true, true) => add(source[slot][w.output], w.amount),
                        (true, false) => {
                            for (v, o) in self.voices.iter().zip(source) {
                                if v.active {
                                    let level = v.feel[3] * (1. + v.feel[1]);
                                    let pan = v.feel[4];
                                    let [l, r] = o[w.output];
                                    let placed = [l * (1. - pan.max(0.)), r * (1. + pan.min(0.))];
                                    add(placed, w.amount * v.life * level);
                                }
                            }
                        }
                    }
                }
                let out = &mut self.outs[n * slots + slot];
                p.run(slot, &x, v, now, audio, out);
                if p.kind == Kind::Output && p.on {
                    mix = [mix[0] + out[0][0], mix[1] + out[0][1]];
                }
            }
        }
        for (slot, v) in self.voices.iter_mut().enumerate().filter(|(_, v)| v.active) {
            v.again = false;
            // A released voice lives until its envelopes have closed.
            let releasing = || {
                self.procs.iter().any(|p| {
                    p.kind == Kind::Envelope && p.voiced && {
                        let c = &p.cells[slot];
                        !c.gate && c.level > 0.
                    }
                })
            };
            if !v.gate && !v.ending {
                v.ending = !releasing();
            }
            if v.ending {
                // 20 ms, for patches without an envelope on their level.
                v.life -= 1. / 960.;
                v.active = v.life > 0.;
            } else {
                v.life = (v.life + 1. / 48.).min(1.);
            }
        }
        mix.map(safe)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HALF: usize = 24000;
    fn near(a: f32, b: f32, tolerance: f32) {
        assert!(
            (a - b).abs() <= tolerance,
            "{a} is not within {tolerance} of {b}"
        );
    }
    /// Nodes are addressed by position.
    fn patch(nodes: &[(Kind, &[(usize, f32)])], cables: &[(u16, u8, u16, u8, f32)]) -> Patch {
        let mut p = Patch {
            enabled: true,
            ..Patch::default()
        };
        for (kind, set) in nodes {
            let mut n = Node::new(*kind);
            for &(i, v) in *set {
                n.params[i] = v;
            }
            p.add(n).unwrap();
        }
        for &(from, output, to, input, amount) in cables {
            p.connect(Cable {
                from,
                output,
                to,
                input,
                amount,
            })
            .unwrap();
        }
        p
    }
    /// Events carry absolute frames.
    fn run(e: &mut Engine, pcm: &mut [f32], events: &[(usize, u8, u8)], block: usize) {
        for (i, b) in pcm.chunks_mut(block * 2).enumerate() {
            let at = i * block;
            let list: Vec<_> = events
                .iter()
                .filter(|v| (at..at + b.len() / 2).contains(&v.0))
                .map(|v| ((v.0 - at) as u16, v.1, v.2))
                .collect();
            e.process(b, &list, at as u64);
        }
    }
    fn play(p: &Patch, frames: usize, events: &[(usize, u8, u8)]) -> Vec<f32> {
        let mut out = vec![0.; frames * 2];
        run(&mut Engine::new(p, 120).unwrap(), &mut out, events, 256);
        out
    }
    fn effect(p: &Patch, input: &[f32]) -> Vec<f32> {
        let mut out = input.to_vec();
        run(&mut Engine::new(p, 120).unwrap(), &mut out, &[], 256);
        out
    }
    fn noise(frames: usize) -> Vec<f32> {
        (0..frames * 2).map(|i| random(9, i as u64) * 0.8).collect()
    }
    fn peak(v: &[f32]) -> f32 {
        v.iter().fold(0f32, |a, x| a.max(x.abs()))
    }
    /// Rising zero crossings per second on the left.
    fn pitch(v: &[f32]) -> f32 {
        let left: Vec<_> = v.iter().step_by(2).collect();
        let n = left.windows(2).filter(|w| *w[0] < 0. && *w[1] >= 0.);
        n.count() as f32 * RATE / left.len() as f32
    }
    fn sine() -> Patch {
        patch(
            &[
                (Kind::Oscillator, &[(4, 0.5)]),
                (Kind::Envelope, &[(0, 1.), (2, 1.), (3, 50.)]),
                (Kind::Amp, &[]),
                (Kind::Output, &[]),
            ],
            &[(0, 0, 2, 0, 1.), (1, 0, 2, 1, 1.), (2, 0, 3, 0, 1.)],
        )
    }

    #[test]
    fn inactive_patches_are_bit_exact() {
        fn send<T: Send>() {}
        send::<Engine>();
        let mut x = noise(600);
        x[5] = f32::NAN;
        let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        let mut off = Patch::preset(0);
        off.enabled = false;
        let loose = patch(&[(Kind::Oscillator, &[]), (Kind::Output, &[])], &[]);
        for p in [Patch::default(), off, loose] {
            let mut y = x.clone();
            let mut e = Engine::new(&p, 120).unwrap();
            e.process(&mut y, &[(0, 60, 100), (900, 60, 0)], 0);
            assert_eq!(bits(&y), bits(&x));
        }
        // A plain wire through an active patch is transparent too.
        x[5] = 0.;
        let p = patch(
            &[(Kind::Input, &[]), (Kind::Output, &[])],
            &[(0, 0, 1, 0, 1.)],
        );
        assert_eq!(effect(&p, &x), x);
    }

    #[test]
    fn notes_play_in_tune_and_end() {
        let p = sine();
        for (key, hz) in [(69, 440.), (57, 220.), (81, 880.)] {
            let y = play(&p, 48000, &[(0, key, 100)]);
            near(pitch(&y), hz, 1.5);
            near(peak(&y[HALF..]), 0.5, 0.01);
        }
        let y = play(&p, 48000, &[(100, 69, 100), (HALF, 69, 0)]);
        assert_eq!(peak(&y[..200]), 0.);
        // 50 ms of release, then nothing at all.
        assert!(peak(&y[HALF * 2 + 200..HALF * 2 + 800]) > 0.05);
        assert_eq!(peak(&y[(HALF + 4800) * 2..]), 0.);
        let mut e = Engine::new(&p, 120).unwrap();
        e.process(&mut [0.; 64], &[(0, 69, 100), (32, 69, 0)], 0);
        assert!(e.sounding());
        e.process(&mut vec![0.; 9600], &[], 32);
        assert!(!e.sounding());
    }

    #[test]
    fn voices_add_up_steal_and_fall_back() {
        let mut p = sine();
        let one = play(&p, HALF, &[(0, 60, 100)]);
        let other = play(&p, HALF, &[(0, 67, 100)]);
        let both = play(&p, HALF, &[(0, 60, 100), (0, 67, 100)]);
        for ((a, b), c) in one.iter().zip(&other).zip(&both) {
            near(a + b, *c, 1e-5);
        }
        // Two voices: the third note takes the first one's place.
        p.voices = 2;
        let y = play(&p, 48000, &[(0, 60, 100), (0, 72, 100), (9600, 69, 100)]);
        assert!(peak(&y) <= 1.001);
        let mut e = Engine::new(&p, 120).unwrap();
        e.process(&mut [0.; 8], &[(0, 60, 9), (1, 72, 9), (2, 69, 9)], 0);
        let keys: Vec<_> = e.voices.iter().map(|v| v.key).collect();
        assert_eq!(keys, [69, 72]);
        // One voice: releasing the newer key returns to the older.
        p.voices = 1;
        let y = play(
            &p,
            72000,
            &[(0, 57, 100), (HALF, 69, 100), (2 * HALF, 69, 0)],
        );
        near(pitch(&y[..HALF * 2]), 220., 3.);
        near(pitch(&y[HALF * 2..HALF * 4]), 440., 3.);
        near(pitch(&y[HALF * 4..]), 220., 3.);
        p.glide_ms = 1000.;
        let y = play(&p, 72000, &[(0, 57, 100), (HALF, 69, 100)]);
        let early = pitch(&y[HALF * 2..HALF * 2 + 4800]);
        assert!((230. ..430.).contains(&early), "{early}");
        near(pitch(&y[HALF * 4..]), 440., 3.);
    }

    #[test]
    fn repeated_and_late_events_never_hang() {
        let p = sine();
        let mut e = Engine::new(&p, 120).unwrap();
        // A second strike of a held key reuses its voice.
        e.process(&mut [0.; 512], &[(0, 60, 100), (100, 60, 90)], 0);
        assert_eq!(e.voices.iter().filter(|v| v.active).count(), 1);
        // Offsets past the block and unknown keys are harmless.
        e.process(&mut [0.; 512], &[(9999, 60, 0), (9999, 200, 1)], 256);
        e.process(&mut vec![0.; 19200], &[], 512);
        assert!(!e.sounding());
        e.process(&mut [], &[(0, 60, 100)], 0);
        assert!(e.sounding());
        // Without any envelope a release still ends the voice.
        let p = patch(
            &[(Kind::Oscillator, &[]), (Kind::Output, &[])],
            &[(0, 0, 1, 0, 1.)],
        );
        let y = play(&p, 9600, &[(0, 60, 100), (4800, 60, 0)]);
        assert!(peak(&y[9000..9600]) > 0.4);
        assert_eq!(peak(&y[(4800 + 961) * 2..]), 0.);
    }

    #[test]
    fn reset_repeats_the_same_sound() {
        for (i, name) in PRESETS.iter().enumerate() {
            let p = Patch::preset(i);
            let mut e = Engine::new(&p, 120).unwrap();
            let input = noise(6000);
            let notes = [(0, 60, 100), (500, 64, 80), (3000, 60, 0)];
            let mut a = input.clone();
            run(&mut e, &mut a, &notes, 256);
            e.reset();
            assert!(!e.sounding());
            let mut b = input.clone();
            run(&mut e, &mut b, &notes, 256);
            assert_eq!(a, b, "{name}");
        }
    }

    #[test]
    fn rendering_does_not_depend_on_block_size() {
        let notes = [(3, 48, 100), (700, 55, 80), (701, 60, 90), (2500, 48, 0)];
        for (i, name) in PRESETS.iter().enumerate() {
            let p = Patch::preset(i);
            let input = noise(4000);
            let render = |block| {
                let mut out = input.clone();
                run(&mut Engine::new(&p, 97).unwrap(), &mut out, &notes, block);
                out
            };
            let whole = render(256);
            assert_eq!(whole, render(1), "{name}");
            assert_eq!(whole, render(131), "{name}");
        }
    }

    #[test]
    fn factory_patches_are_valid_and_audible() {
        for (i, name) in PRESETS.iter().enumerate() {
            let p = Patch::preset(i);
            p.check().unwrap();
            assert!(p.active() && p.clone().tidy() == 0, "{name}");
            let quiet = play(&p, 48000, &[]);
            assert_eq!(peak(&quiet), 0., "{name}");
            if i < 4 {
                let chord = [(0, 48, 110), (0, 55, 110), (0, 60, 110), (0, 64, 110)];
                let y = play(&p, 96000, &chord);
                assert!(peak(&y) > 0.05 && peak(&y) < 2., "{name}: {}", peak(&y));
                let one = play(&p, 96000, &[(0, 48, 100), (HALF, 48, 0)]);
                assert!(peak(&one) > 0.03, "{name}: {}", peak(&one));
            } else {
                let x = noise(48000);
                let y = effect(&p, &x);
                assert!(peak(&y) > 0.1 && peak(&y) < 3., "{name}: {}", peak(&y));
                assert!(x != y, "{name}");
            }
        }
        assert_eq!(Patch::preset(99), Patch::default());
    }

    #[test]
    fn nodes_shape_audio_as_labelled() {
        let through = |kind, set: &[(usize, f32)], x: &[f32]| {
            let p = patch(
                &[(Kind::Input, &[]), (kind, set), (Kind::Output, &[])],
                &[(0, 0, 1, 0, 1.), (1, 0, 2, 0, 1.)],
            );
            effect(&p, x)
        };
        let tone = |hz: f32| -> Vec<f32> {
            (0..48000)
                .flat_map(|i| {
                    let t = hz as f64 * i as f64 / RATE as f64;
                    [(std::f64::consts::TAU * t).sin() as f32 * 0.5; 2]
                })
                .collect()
        };
        let level = |mode, hz| {
            let y = through(Kind::Filter, &[(0, mode), (1, 1000.)], &tone(hz));
            20. * (peak(&y[48000..]) / 0.5).log10()
        };
        near(level(0., 100.), 0., 0.2);
        near(level(0., 1000.), -3., 0.2);
        assert!(level(0., 10000.) < -35. && level(2., 100.) < -35.);
        near(level(1., 1000.), 0., 0.2);
        near(level(2., 10000.), 0., 0.2);
        assert!(level(3., 1000.) < -35.);
        // An impulse returns after exactly the delay time, then at feedback.
        let mut x = vec![0.; 9600];
        x[..2].fill(1.);
        let set = [(1, 10.), (3, 0.5), (4, 0.), (5, 1.)];
        let y = through(Kind::Delay, &set, &x);
        near(y[960], 1., 1e-3);
        near(y[1920], 0.5, 1e-3);
        near(y[480], 0., 1e-6);
        // Two beats at 120 are a second.
        let mut x = vec![0.; 100000];
        x[..2].fill(1.);
        let y = through(Kind::Delay, &[(0, 1.), (2, 2.), (3, 0.), (5, 1.)], &x);
        assert!(y[96000] > 0.5 && peak(&y[..96000]) == 0.);
        let mut x = vec![0.; 48000 * 6];
        x[..2].fill(1.);
        let y = through(Kind::Reverb, &[(2, 1.)], &x);
        let energy = |s: usize| y[s * 48000..][..48000].iter().map(|v| v * v).sum::<f32>();
        assert!(energy(0) > energy(2) && energy(2) > energy(5) && energy(1) > 0.);
        assert!(y.chunks(2).any(|f| f[0] != f[1]));
        let hard = through(Kind::Drive, &[(0, 1.), (1, 20.)], &tone(200.));
        near(peak(&hard), 1., 1e-6);
        let left = through(Kind::Pan, &[(0, -1.)], &tone(200.));
        assert!(left.chunks(2).all(|f| f[1] == 0.) && peak(&left) > 0.4);
        let y = through(Kind::Follower, &[(0, 1.)], &vec![0.25; 48000]);
        near(y[40000], 0.25, 1e-3);
        let y = through(Kind::Quantize, &[(0, 2.)], &[0.3, 0.7]);
        assert_eq!(y, [0.5, 0.5]);
        let y = through(Kind::Compare, &[(0, 0.2)], &[0.3, 0.1]);
        assert_eq!(y, [1., 0.]);
        for (op, want) in [(0., 0.75), (1., 0.25), (2., 0.125), (3., 0.25), (4., 0.5)] {
            let y = through(Kind::Math, &[(0, op), (1, 0.25)], &[0.5, 0.5]);
            assert_eq!(y, [want, want]);
        }
        let y = through(Kind::Slew, &[(0, 100.)], &vec![1.; 24000]);
        assert!(y[0] < 0.01 && y[2000] < y[4000] && y[23999] > 0.999);
    }

    #[test]
    fn switched_off_nodes_step_aside() {
        let x = noise(500);
        let mut p = Patch::preset(6);
        p.nodes[2].on = false;
        assert_eq!(effect(&p, &x), x);
        p.nodes[0].on = false;
        assert_eq!(peak(&effect(&p, &x)), 0.);
        let mut p = sine();
        p.nodes[1].on = false;
        assert_eq!(peak(&play(&p, 5000, &[(0, 60, 100)])), 0.);
    }

    #[test]
    fn modulation_follows_notes_and_the_timeline() {
        // Velocity reaches the output through a cable at half strength.
        let p = patch(
            &[(Kind::Note, &[]), (Kind::Output, &[])],
            &[(0, 2, 1, 0, 0.5)],
        );
        let y = play(&p, 100, &[(0, 60, 127)]);
        near(y[100], 0.5, 1e-6);
        // Held randomness differs between notes and stays put within one.
        let p = patch(
            &[(Kind::Noise, &[]), (Kind::Hold, &[]), (Kind::Output, &[])],
            &[(0, 0, 1, 0, 1.), (1, 0, 2, 0, 1.)],
        );
        let y = play(&p, 1000, &[(0, 60, 1), (500, 60, 0), (500, 60, 1)]);
        assert!(y[20] == y[900] && y[20] != y[1100]);
        // One square cycle per beat, wherever playback starts.
        let set = [(0, 3.), (1, 1.), (3, 1.)];
        let p = patch(
            &[(Kind::Lfo, &set), (Kind::Output, &[])],
            &[(0, 0, 1, 0, 1.)],
        );
        let mut e = Engine::new(&p, 120).unwrap();
        let mut y = [0.; 4];
        e.process(&mut y, &[], 24000 * 7 + 100);
        assert_eq!(y, [1.; 4]);
        e.process(&mut y, &[], 24000 * 3 + 12100);
        assert_eq!(y, [-1.; 4]);
        assert_eq!(p.voiced(), [false, false]);
    }

    #[test]
    fn loops_need_a_delay() {
        let wire = |from, to, input| Cable {
            from,
            output: 0,
            to,
            input,
            amount: 1.,
        };
        let mut p = patch(
            &[
                (Kind::Input, &[]),
                (Kind::Mixer, &[]),
                (Kind::Amp, &[]),
                (Kind::Output, &[]),
            ],
            &[(0, 0, 1, 0, 1.), (1, 0, 2, 0, 1.), (2, 0, 3, 0, 1.)],
        );
        let before = p.clone();
        assert!(p.connect(wire(2, 1, 1)).is_err());
        assert!(p.connect(wire(1, 1, 1)).is_err());
        assert_eq!(p, before);
        // The same loop through a delay echoes one frame later each time.
        let mut d = Node::new(Kind::Delay);
        d.params = vec![0., 1., 1., 0., 0., 1.];
        let i = p.add(d).unwrap();
        let id = p.nodes[i].id;
        p.connect(wire(2, id, 0)).unwrap();
        p.connect(Cable {
            amount: 0.5,
            ..wire(id, 1, 1)
        })
        .unwrap();
        let mut x = vec![0.; 1000];
        x[..2].fill(1.);
        let y = effect(&p, &x);
        assert_eq!((y[0], y[98], y[196]), (1., 0.5, 0.25));
        // Any gain around the loop stays bounded.
        p.cables.last_mut().unwrap().amount = 8.;
        assert!(peak(&effect(&p, &noise(48000))) <= RAIL);
    }

    #[test]
    fn extreme_patches_stay_finite() {
        for kind in Kind::ALL {
            for high in [false, true] {
                let info = kind.info();
                let mut n = Node::new(kind);
                for (v, s) in n.params.iter_mut().zip(info.params) {
                    *v = if high { s.max } else { s.min };
                }
                let mut p = patch(
                    &[
                        (Kind::Input, &[]),
                        (Kind::Noise, &[(0, 1.)]),
                        (Kind::Output, &[]),
                    ],
                    &[(0, 0, 2, 0, 0.)],
                );
                let i = p.add(n).unwrap();
                let id = p.nodes[i].id;
                let ends = (0..info.ins.len()).map(|k| (k as u16 % 2, 0, id, k as u8));
                let ends = ends.chain((0..info.outs.len()).map(|k| (id, k as u8, 2, 0)));
                for (from, output, to, input) in ends {
                    p.connect(Cable {
                        from,
                        output,
                        to,
                        input,
                        amount: if high { 8. } else { -8. },
                    })
                    .unwrap();
                }
                let mut x = noise(6000);
                x[1000] = f32::MAX;
                x[1001] = f32::NAN;
                x[1002] = f32::NEG_INFINITY;
                let mut e = Engine::new(&p, if high { 300 } else { 30 }).unwrap();
                run(&mut e, &mut x, &[(0, 0, 127), (99, 127, 255)], 256);
                assert!(x.iter().all(|v| v.is_finite() && v.abs() <= RAIL));
            }
        }
        // Loop wraps, distant frames and odd buffers are accepted.
        let mut e = Engine::new(&Patch::preset(3), 97).unwrap();
        for frame in [1000, 0, u64::MAX / 4, u64::MAX] {
            let mut b = [0.25; 513];
            e.process(&mut b, &[(0, 60, 100)], frame);
            assert!(b.iter().all(|v| v.is_finite()) && b[512] == 0.25);
        }
    }

    #[test]
    fn invalid_patches_are_rejected() {
        let good = Patch::preset(3);
        let bad = |edit: &dyn Fn(&mut Patch)| {
            let mut p = good.clone();
            edit(&mut p);
            assert!(!p.valid());
            assert!(Engine::new(&p, 120).is_err() && p.to_json().is_err());
        };
        bad(&|p| p.voices = 0);
        bad(&|p| p.voices = MAX_VOICES + 1);
        bad(&|p| p.glide_ms = f32::NAN);
        bad(&|p| p.nodes[1].id = 0);
        bad(&|p| p.nodes[1].params[4] = f32::NAN);
        bad(&|p| p.nodes[1].params[4] = 2.);
        bad(&|p| p.nodes[1].params[0] = 0.5);
        bad(&|p| p.nodes[1].params.clear());
        bad(&|p| p.cables[0].from = 99);
        bad(&|p| p.cables[0].to = 99);
        bad(&|p| p.cables[0].output = 1);
        bad(&|p| p.cables[0].input = 9);
        bad(&|p| p.cables[0].amount = f32::INFINITY);
        bad(&|p| p.cables.push(p.cables[0]));
        bad(&|p| {
            p.nodes.extend((100..140).map(|id| Node {
                id,
                ..Node::new(Kind::Amp)
            }))
        });
        bad(&|p| {
            p.nodes.extend((100..104).map(|id| Node {
                id,
                ..Node::new(Kind::Delay)
            }))
        });
        assert!(Engine::new(&good, 0).is_err());
        let mut p = Patch::default();
        for _ in 0..MAX_NODES {
            p.add(Node::new(Kind::Amp)).unwrap();
        }
        assert!(p.valid() && p.add(Node::new(Kind::Amp)).is_err());
    }

    #[test]
    fn editing_keeps_cables_consistent() {
        let mut p = Patch::preset(0);
        assert_eq!(
            p.voiced(),
            [true, true, true, true, true, true, true, true, false]
        );
        // An amplifier has no resonance input but keeps audio and gain.
        let into = |p: &Patch, id| p.cables.iter().filter(|c| c.to == id).count();
        assert_eq!(into(&p, 2), 4);
        p.retype(2, Kind::Amp);
        assert_eq!((into(&p, 2), p.valid()), (4, true));
        p.retype(2, Kind::Noise);
        assert_eq!((into(&p, 2), p.valid()), (2, true));
        assert_eq!(p.remove(3).unwrap().id, 3);
        assert!(p.valid() && p.cables.iter().all(|c| c.from != 3 && c.to != 3));
        assert!(p.remove(50).is_none());
        // A freed address stays free, as an automation curve may name it.
        let i = p.add(Node::new(Kind::Lfo)).unwrap();
        assert_eq!(p.nodes[i].id, 9);
        assert_eq!(p.tidy(), 1);
        assert!(p.valid() && p.index_of(3).is_none());
    }

    #[test]
    fn patches_survive_json_exactly() {
        for i in 0..=PRESETS.len() {
            let mut p = Patch::preset(i);
            p.glide_ms = 0.1 + 0.2;
            let back = Patch::from_json(&p.to_json().unwrap()).unwrap();
            assert_eq!(p, back);
        }
        assert_eq!(Patch::from_json(b"{}").unwrap(), Patch::default());
        assert!(Patch::from_json(br#"{"path":"/etc/passwd"}"#).is_err());
        assert!(Patch::from_json(br#"{"voices":0}"#).is_err());
        assert!(Patch::from_json(&vec![b' '; (1 << 20) + 1]).is_err());
    }

    #[test]
    fn descriptions_fit_the_engine_and_panel() {
        for kind in Kind::ALL {
            let info = kind.info();
            assert!(info.ins.len() <= MAX_INS && info.outs.len() <= MAX_OUTS);
            assert!(info.params.len() <= MAX_PARAMS && info.name.len() <= 12);
            for name in info.ins.iter().chain(info.outs) {
                assert!(name.len() <= 12);
            }
            for s in info.params {
                assert!(s.name.len() <= 12 && s.accepts(s.default));
                for i in 0..=20 {
                    let v = s.value(i as f32 / 20.);
                    assert!(s.accepts(v) && s.show(v).chars().count() <= 12);
                    if !s.whole() {
                        near(s.norm(v), i as f32 / 20., 1e-4);
                    }
                }
            }
        }
    }
}
