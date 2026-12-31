// SPDX-License-Identifier: GPL-3.0-or-later
//! Modulators: small sources of movement that a track, a bus or any device on
//! one can hold, and that move any number of parameters by a set amount on top
//! of the knob or its curve.
//!
//! `Modulators` is what a project stores with a track or bus. Every modulator
//! names its home, the device whose page shows it and whose sound it can hear.
//! Its routes name what it moves with the same addresses automation uses, and
//! settings of modulators and amounts of routes have such addresses, too.
//!
//! `run` prepares this for playback, and `voices` gives every note of a
//! built-in instrument movement of its own.
#![allow(dead_code)] // Classic plays modulators but has no page for them.
use super::{
    automation::{self, Owner, Param, Scale},
    curves::Ways,
    plugins::Tap as Source,
    routing::Key,
    sound::{lin, log, pick, Spec, Unit},
};
use crate::{
    audio::wavetable::Own,
    session::{control::Book, notefx, rig::Way, Lane, Session},
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

pub mod carried;
mod cues;
pub(super) mod follow;
pub mod kernel;
pub mod keyed;
pub mod kinds;
mod link;
pub mod round;
pub mod run;
pub mod rush;
mod sift;
pub mod shapes;
pub mod shaping;
pub mod spreads;
pub mod voices;
pub mod volts;
pub use cues::Mouth;
pub use follow::Ear;
pub use run::{follows_groove, Scope};
#[cfg(test)]
mod later_tests;
#[cfg(test)]
mod ears_tests;
#[cfg(test)]
mod keyed_tests;
#[cfg(test)]
mod shaping_tests;
#[cfg(test)]
mod newer_tests;
#[cfg(test)]
mod spreads_tests;
#[cfg(test)]
mod tests;

/// Most modulators one track or bus can hold, and most routes of one of them.
pub const MAX_MODULATORS: usize = 128;
pub const MAX_ROUTES: usize = 256;
pub const MAX_NAME: usize = 24;
/// Steps of the sequencer and stages of the long envelope.
pub const STEPS: usize = 64;
pub const STAGES: usize = 8;

// -------------------------------------------------------------------- kinds

/// Names are part of the file format.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Kind {
    Lfo,
    Adsr,
    Ahdsr,
    Stages,
    Steps,
    Random,
    Follower,
    Macro,
    Button,
    Pad,
    Velocity,
    Key,
    Lift,
    Gate,
    Midi,
    Maths,
    Pressure,
    Timbre,
    Drawn,
    Path,
    Scan,
    Vibrato,
    Swung,
    /// An envelope that begins when a key comes up.
    After,
    /// One that the notes of another track start.
    Cue,
    Ramp,
    Blend,
    /// Step amounts: a value of its own for each step.
    Sets,
    /// The sound itself.
    Signal,
    Pitches,
    Count,
    Channel,
    Voice,
    Reshape,
    /// A knob of the project.
    Global,
    Song,
    Hold,
    Select,
    Mix,
    Compare,
    Toggle,
    /// Voice control.
    Voicing,
    /// What a module of the track's patch offers.
    Offered,
    /// The place of a voice in the stack of its note.
    Stack,
    /// Two values that make way for each other.
    Fader,
    /// Another modulator through a polynomial.
    Formula,
    /// The free values of the slice that a sampler plays.
    Slice,
    /// A voltage from gear.
    VoltIn,
    /// Curves of notes and events for one setting. No track has one in its
    /// list, see `carried`, so it is not among `ALL`.
    Carried,
}

/// The numbers as text, for settings that count something.
#[rustfmt::skip]
const NUMBERS: [&str; 128] = [
    "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15",
    "16", "17", "18", "19", "20", "21", "22", "23", "24", "25", "26", "27", "28", "29", "30", "31",
    "32", "33", "34", "35", "36", "37", "38", "39", "40", "41", "42", "43", "44", "45", "46", "47",
    "48", "49", "50", "51", "52", "53", "54", "55", "56", "57", "58", "59", "60", "61", "62", "63",
    "64", "65", "66", "67", "68", "69", "70", "71", "72", "73", "74", "75", "76", "77", "78", "79",
    "80", "81", "82", "83", "84", "85", "86", "87", "88", "89", "90", "91", "92", "93", "94", "95",
    "96", "97", "98", "99", "100", "101", "102", "103", "104", "105", "106", "107", "108", "109", "110", "111",
    "112", "113", "114", "115", "116", "117", "118", "119", "120", "121", "122", "123", "124", "125", "126", "127",
];
/// From one up to `n`.
const fn count(n: usize) -> &'static [&'static str] {
    NUMBERS.split_at(1).1.split_at(n).0
}
const LENGTHS: [&str; notefx::RATES.len()] = {
    let mut out = [""; notefx::RATES.len()];
    let mut i = 0;
    while i < out.len() {
        out[i] = notefx::RATES[i].1;
        i += 1;
    }
    out
};
const CHANNELS: [&str; 17] = [
    "Any", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16",
];
pub const SHAPES: [&str; 7] = [
    "Sine",
    "Triangle",
    "Saw up",
    "Saw down",
    "Square",
    "Random steps",
    "Smooth random",
];
pub const SUMS: [&str; 7] = [
    "Add",
    "Multiply",
    "Minimum",
    "Maximum",
    "Crossfade",
    "Quantise",
    "Lag",
];
/// A quarter note in `LENGTHS`, and a sixteenth.
const QUARTER: usize = 11;
const SIXTEENTH: usize = 5;

/// Times are finest near zero, and this is as good as none.
pub const LEAST: f32 = 0.1;
const fn time(name: &'static str, max: f32, default: f32) -> Spec {
    log(name, LEAST, max, default, Unit::Ms)
}
const fn bend(name: &'static str, default: f32) -> Spec {
    lin(name, -1., 1., default, Unit::Number)
}
const fn share(name: &'static str, default: f32) -> Spec {
    lin(name, 0., 1., default, Unit::Percent)
}
const BOTH: Spec = pick("Range", &["Bipolar", "Unipolar"], 0);
const ONE: Spec = pick("Range", &["Bipolar", "Unipolar"], 1);
/// Which notes start it over decides whether every note has its own.
const START: Spec = pick("Start", &["With the song", "With each note"], 0).fixed();
const CLOCK: Spec = pick("Clock", &["Hertz", "Beats"], 0);
const RATE: Spec = log("Rate", 0.01, 50., 1., Unit::Hz);
const LENGTH: Spec = pick("Length", &LENGTHS, QUARTER);

/// What an envelope does with a note that comes while another is held.
const OVERLAP: Spec = pick("Overlap", &["Starts over", "Goes on"], 0);

const LFO: &[Spec] = &[
    pick("Shape", &SHAPES, 0),
    CLOCK,
    RATE,
    LENGTH,
    share("Phase", 0.),
    lin("Width", 0.01, 0.99, 0.5, Unit::Percent),
    BOTH,
    START,
    time("Fade in", 10_000., LEAST),
];
const ADSR: &[Spec] = &[
    time("Attack", 20_000., 5.),
    time("Decay", 20_000., 200.),
    share("Sustain", 0.5),
    time("Release", 20_000., 300.),
    bend("Attack bend", 0.),
    bend("Fall bend", -0.5),
    time("Delay", 5_000., LEAST),
    OVERLAP,
];
const AHDSR: &[Spec] = &[
    time("Attack", 20_000., 5.),
    time("Hold", 20_000., 50.),
    time("Decay", 20_000., 200.),
    share("Sustain", 0.5),
    time("Release", 20_000., 300.),
    bend("Attack bend", 0.),
    bend("Fall bend", -0.5),
    time("Delay", 5_000., LEAST),
    OVERLAP,
];
/// Settings of the long envelope ahead of its stages, and of one stage.
pub const STAGE_HEAD: usize = 8;
pub const STAGE_EACH: usize = 3;
macro_rules! stage {
    ($time:literal, $level:literal, $bend:literal, $default:expr) => {
        [
            time($time, 20_000., 200.),
            share($level, $default),
            bend($bend, 0.),
        ]
    };
}
const LONG: &[Spec] = &{
    let [a1, a2, a3] = stage!("1 Time", "1 Level", "1 Bend", 1.);
    let [b1, b2, b3] = stage!("2 Time", "2 Level", "2 Bend", 0.4);
    let [c1, c2, c3] = stage!("3 Time", "3 Level", "3 Bend", 0.8);
    let [d1, d2, d3] = stage!("4 Time", "4 Level", "4 Bend", 0.2);
    let [e1, e2, e3] = stage!("5 Time", "5 Level", "5 Bend", 0.6);
    let [f1, f2, f3] = stage!("6 Time", "6 Level", "6 Bend", 0.);
    let [g1, g2, g3] = stage!("7 Time", "7 Level", "7 Bend", 0.5);
    let [h1, h2, h3] = stage!("8 Time", "8 Level", "8 Bend", 0.);
    [
        pick("Stages", count(STAGES), 3),
        share("Start level", 0.),
        pick("Loop", &["Off", "While held", "Always"], 0),
        pick("Loop from", count(STAGES), 1),
        pick("Loop to", count(STAGES), 2),
        pick("Key up", &["Release", "Play on"], 0),
        time("Release", 20_000., 300.),
        bend("Release bend", -0.5),
        a1,
        a2,
        a3,
        b1,
        b2,
        b3,
        c1,
        c2,
        c3,
        d1,
        d2,
        d3,
        e1,
        e2,
        e3,
        f1,
        f2,
        f3,
        g1,
        g2,
        g3,
        h1,
        h2,
        h3,
    ]
};
/// Settings of the sequencer ahead of its steps.
pub const STEP_HEAD: usize = 6;
#[rustfmt::skip]
const NAMES: [&str; STEPS] = [
    "Step 1", "Step 2", "Step 3", "Step 4", "Step 5", "Step 6", "Step 7", "Step 8",
    "Step 9", "Step 10", "Step 11", "Step 12", "Step 13", "Step 14", "Step 15", "Step 16",
    "Step 17", "Step 18", "Step 19", "Step 20", "Step 21", "Step 22", "Step 23", "Step 24",
    "Step 25", "Step 26", "Step 27", "Step 28", "Step 29", "Step 30", "Step 31", "Step 32",
    "Step 33", "Step 34", "Step 35", "Step 36", "Step 37", "Step 38", "Step 39", "Step 40",
    "Step 41", "Step 42", "Step 43", "Step 44", "Step 45", "Step 46", "Step 47", "Step 48",
    "Step 49", "Step 50", "Step 51", "Step 52", "Step 53", "Step 54", "Step 55", "Step 56",
    "Step 57", "Step 58", "Step 59", "Step 60", "Step 61", "Step 62", "Step 63", "Step 64",
];
const SEQUENCE: &[Spec] = &{
    let mut out = [const { share("Step 1", 0.5) }; STEP_HEAD + STEPS];
    out[0] = pick("Steps", count(STEPS), 15);
    out[1] = pick("Length", &LENGTHS, SIXTEENTH);
    out[2] = share("Glide", 0.);
    out[3] = pick(
        "Direction",
        &["Forward", "Backward", "There and back", "Random"],
        0,
    );
    out[4] = BOTH;
    out[5] = START;
    let mut i = 0;
    while i < STEPS {
        out[STEP_HEAD + i] = share(NAMES[i], 0.5);
        i += 1;
    }
    out
};
const CHANCE: &[Spec] = &[
    CLOCK,
    log("Rate", 0.01, 50., 4., Unit::Hz),
    pick("Length", &LENGTHS, SIXTEENTH),
    share("Smooth", 0.),
    BOTH,
    START,
    pick("Seed", &NUMBERS, 0),
];
const FOLLOWER: &[Spec] = &[
    pick("Listen to", &["Own sound", "Another track"], 0).fixed(),
    time("Attack", 1_000., 5.),
    time("Release", 5_000., 120.),
    lin("Gain", -24., 48., 0., Unit::Db),
    // At their ends the filters are out of the way.
    log("Low cut", 20., 2_000., 20., Unit::Hz),
    log("High cut", 200., 20_000., 20_000., Unit::Hz),
    pick("Averaging", &["Peak", "Mean", "Root mean square"], 0),
    time("Averaged over", 1_000., 10.),
    pick("Rise shape", &shapes::SHAPES, 0).later(),
    pick("Fall shape", &shapes::SHAPES, 0).later(),
];
const MACRO: &[Spec] = &[share("Value", 0.), ONE];
const BUTTON: &[Spec] = &[
    lin("State", 0., 1., 0., Unit::Switch),
    time("Rise", 10_000., LEAST),
    time("Fall", 10_000., LEAST),
];
const PAD: &[Spec] = &[share("Across", 0.5), share("Up", 0.5), BOTH];
const VELOCITY: &[Spec] = &[bend("Curve", 0.)];
const CENTRE: Spec = lin("Centre", 0., 127., 60., Unit::Key);
const SPAN: Spec = lin("Span", 1., 127., 24., Unit::Semitones);
const PRESSURE: &[Spec] = &[bend("Curve", 0.), time("Smooth", 1_000., 5.)];
const TIMBRE: &[Spec] = &[time("Smooth", 1_000., 5.)];
const LIFT: &[Spec] = &[share("Where unknown", 0.5)];
const GATE: &[Spec] = &[time("Rise", 10_000., LEAST), time("Fall", 10_000., LEAST)];
const MIDI: &[Spec] = &[
    pick("Source", &["Controller", "Pitch bend", "Pressure"], 0).fixed(),
    pick("Number", &NUMBERS, 1).fixed(),
    pick("Channel", &CHANNELS, 0).fixed(),
    share("Value", 0.),
    time("Smooth", 1_000., 5.),
];
const MATHS: &[Spec] = &[
    pick("Operation", &SUMS, 0),
    share("Blend", 0.5),
    pick("Steps", count(32), 3),
    time("Time", 10_000., 50.),
];

impl Kind {
    pub const ALL: [Self; 48] = [
        Self::Lfo,
        Self::Adsr,
        Self::Ahdsr,
        Self::Stages,
        Self::Steps,
        Self::Random,
        Self::Follower,
        Self::Macro,
        Self::Button,
        Self::Pad,
        Self::Velocity,
        Self::Key,
        Self::Lift,
        Self::Gate,
        Self::Midi,
        Self::Maths,
        Self::Pressure,
        Self::Timbre,
        Self::Drawn,
        Self::Path,
        Self::Scan,
        Self::Vibrato,
        Self::Swung,
        Self::After,
        Self::Cue,
        Self::Ramp,
        Self::Blend,
        Self::Sets,
        Self::Signal,
        Self::Pitches,
        Self::Count,
        Self::Channel,
        Self::Voice,
        Self::Reshape,
        Self::Global,
        Self::Song,
        Self::Hold,
        Self::Select,
        Self::Mix,
        Self::Compare,
        Self::Toggle,
        Self::Voicing,
        Self::Offered,
        Self::Stack,
        Self::Fader,
        Self::Formula,
        Self::Slice,
        Self::VoltIn,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Lfo => "LFO",
            Self::Adsr => "ADSR",
            Self::Ahdsr => "AHDSR",
            Self::Stages => "Stages",
            Self::Steps => "Steps",
            Self::Random => "Random",
            Self::Follower => "Follower",
            Self::Macro => "Macro",
            Self::Button => "Button",
            Self::Pad => "XY pad",
            Self::Velocity => "Velocity",
            Self::Key => "Keys",
            Self::Pressure => "Key pressure",
            Self::Timbre => "Timbre",
            Self::Lift => "Key-up speed",
            Self::Gate => "Gate",
            Self::Midi => "MIDI",
            Self::Maths => "Maths",
            kind => kind.later().map_or("", |x| x.0),
        }
    }
    /// What it is good for, in one line.
    pub fn about(self) -> &'static str {
        match self {
            Self::Lfo => "Repeats a shape, at a rate or in time with the song",
            Self::Adsr => "Rises and falls with every note",
            Self::Ahdsr => "Rises, stays up for a while and falls with every note",
            Self::Stages => "An envelope of up to eight bent stages, with a loop",
            Self::Steps => "Up to 64 steps in time with the song",
            Self::Random => "Draws a new value at a rate, or for every note",
            Self::Follower => "Follows the level of this device or of another track",
            Self::Macro => "One knob for many settings",
            Self::Button => "Switches many settings at once",
            Self::Pad => "Two values from one point",
            Self::Velocity => "How hard a key was struck",
            Self::Key => "How far a key lies from a centre note, or a curve over the keys",
            Self::Pressure => "How hard a key is pressed while it is down, for each note",
            Self::Timbre => "How far a finger slides along its key, for each note",
            Self::Lift => "How fast a key came up",
            Self::Gate => "On while a key is down",
            Self::Midi => "A controller, pitch bend or pressure from a MIDI keyboard",
            Self::Maths => "Makes one movement from two others",
            kind => kind.later().map_or("", |x| x.1),
        }
    }
    pub fn specs(self) -> &'static [Spec] {
        match self {
            Self::Lfo => LFO,
            Self::Adsr => ADSR,
            Self::Ahdsr => AHDSR,
            Self::Stages => LONG,
            Self::Steps => SEQUENCE,
            Self::Random => CHANCE,
            Self::Follower => FOLLOWER,
            Self::Macro => MACRO,
            Self::Button => BUTTON,
            Self::Pad => PAD,
            Self::Velocity => VELOCITY,
            Self::Key => kinds::KEYED,
            Self::Pressure => PRESSURE,
            Self::Timbre => TIMBRE,
            Self::Lift => LIFT,
            Self::Gate => GATE,
            Self::Midi => MIDI,
            Self::Maths => MATHS,
            kind => kind.later().map_or(&[], |x| x.2),
        }
    }
    /// The setting a hand plays, if it is there to be played.
    pub fn played(self) -> Option<usize> {
        match self {
            Self::Macro | Self::Button | Self::Pad => Some(0),
            Self::Midi => Some(3),
            Self::Blend => Some(2),
            Self::Select | Self::Fader => Some(0),
            _ => None,
        }
    }
}

// -------------------------------------------------------------------- model

/// The device a modulator belongs to, by its lasting identity.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Home {
    /// The track or bus itself, with its mixer strip.
    #[default]
    Track,
    /// Whatever plays the track's notes, unless that is a plug-in.
    Instrument,
    /// A note effect.
    Notes(u16),
    /// The modular patch.
    Patch,
    /// The hosted plug-in.
    Plugin,
    /// A hosted note effect ahead of the instrument, by its position.
    Player(u8),
    /// A sound device.
    Module(u16),
    /// A filter, drive or delay of the older device chain.
    Insert(u16),
    /// The container that plays the track's notes.
    Rig,
}

/// One way from a modulator to a parameter.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Route {
    pub id: u16,
    pub to: Param,
    /// How far a full swing moves it, as a share of its range, with a sign.
    pub amount: f32,
    #[serde(default = "yes", skip_serializing_if = "is_on")]
    pub on: bool,
    /// Which value of the modulator is used.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub output: u8,
    /// The parameter's name when it was last known, for one that is gone.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// Past the end of a setting whose ends meet it comes in at the other one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub around: bool,
}
/// Another modulator that a maths modulator takes in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub modulator: u16,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub output: u8,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Stored", into = "Stored")]
pub struct Modulator {
    pub id: u16,
    pub kind: Kind,
    pub name: String,
    pub on: bool,
    pub home: Home,
    /// In plain units, in the order of the kind's specs.
    pub params: Vec<f32>,
    /// Routing identity of the track a follower listens to. Zero for none.
    pub key: u16,
    /// What it listens to where that is anything else than a track behind its
    /// fader. The number above is zero then.
    pub tap: Option<Source>,
    /// The lasting name of the MIDI port that one of that kind listens to.
    /// Empty for any.
    pub port: String,
    /// A wavetable of the user's own, for one that scans shapes.
    pub waves: Option<Own>,
    /// How the lines of a drawn curve go, where not as they usually do.
    pub ways: Ways,
    /// The first two of the others it takes in, and the rest.
    pub inputs: [Option<Input>; 2],
    pub more: [Option<Input>; 2],
    pub routes: Vec<Route>,
}
/// Settings are kept up to the last one that differs from its default, so
/// that kinds can gain some at the end.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    id: u16,
    kind: Kind,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    name: String,
    #[serde(default = "yes", skip_serializing_if = "is_on")]
    on: bool,
    #[serde(default)]
    home: Home,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    params: Vec<f32>,
    #[serde(default, skip_serializing_if = "none")]
    key: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tap: Option<Source>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    port: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    waves: Option<Own>,
    #[serde(default, skip_serializing_if = "Ways::is_empty")]
    ways: Ways,
    #[serde(default, skip_serializing_if = "unwired")]
    inputs: [Option<Input>; 2],
    #[serde(default, skip_serializing_if = "unwired")]
    more: [Option<Input>; 2],
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    routes: Vec<Route>,
}
fn yes() -> bool {
    true
}
fn is_on(x: &bool) -> bool {
    *x
}
fn is_zero(x: &u8) -> bool {
    *x == 0
}
fn none(x: &u16) -> bool {
    *x == 0
}
fn unwired(x: &[Option<Input>; 2]) -> bool {
    *x == [None; 2]
}
impl From<Modulator> for Stored {
    fn from(m: Modulator) -> Self {
        let mut params = m.params;
        let specs = m.kind.specs();
        while params.len() > specs.len()
            || params
                .last()
                .is_some_and(|v| *v == specs[params.len() - 1].default)
        {
            params.pop();
        }
        Self {
            id: m.id,
            kind: m.kind,
            name: m.name,
            on: m.on,
            home: m.home,
            params,
            key: m.key,
            tap: m.tap,
            port: m.port,
            waves: m.waves,
            ways: m.ways,
            inputs: m.inputs,
            more: m.more,
            routes: m.routes,
        }
    }
}
impl TryFrom<Stored> for Modulator {
    type Error = anyhow::Error;
    fn try_from(s: Stored) -> Result<Self> {
        let specs = s.kind.specs();
        ensure!(s.params.len() <= specs.len(), "Bad modulator settings");
        let mut params = s.params;
        params.extend(specs[params.len()..].iter().map(|x| x.default));
        Ok(Self {
            id: s.id,
            kind: s.kind,
            name: s.name,
            on: s.on,
            home: s.home,
            params,
            key: s.key,
            tap: s.tap,
            port: s.port,
            waves: s.waves,
            ways: s.ways,
            inputs: s.inputs,
            more: s.more,
            routes: s.routes,
        })
    }
}
impl Modulator {
    pub fn new(kind: Kind, home: Home) -> Self {
        Self {
            id: 0,
            kind,
            name: String::new(),
            on: true,
            home,
            params: kind.specs().iter().map(|s| s.default).collect(),
            key: 0,
            tap: None,
            port: String::new(),
            waves: None,
            ways: Ways::default(),
            inputs: [None; 2],
            more: [None; 2],
            routes: vec![],
        }
    }
    pub(crate) fn with(mut self, set: &[(&str, f32)]) -> Self {
        for (name, value) in set {
            let at = self.kind.specs().iter().position(|s| s.name == *name);
            self.params[at.unwrap_or_else(|| panic!("no {name}"))] = *value;
        }
        self
    }
    /// What it listens to, unless that is the sound of its own device.
    pub fn ear(&self) -> Option<Source> {
        let some = self.kind.hears_sound() && self.param(0) >= 0.5;
        self.tap.or(Source::track(self.key)).filter(|_| some)
    }
    /// Have it listen to this. A track behind its fader is kept as it always
    /// was, and nothing else than that is in older projects.
    pub fn listen_to(&mut self, ear: Option<Source>) {
        (self.key, self.tap) = match ear.and_then(|e| e.plain()) {
            Some(id) => (id, None),
            None => (0, ear),
        };
    }
    /// The module of the patch whose value it takes, or none for the first.
    pub fn offered(&self) -> Option<u16> {
        (self.param(0) as u32).checked_sub(1).map(|id| id as u16)
    }
    pub fn param(&self, i: usize) -> f32 {
        let spec = self.kind.specs().get(i);
        let kept = self.params.get(i).copied();
        kept.or(spec.map(|s| s.default)).unwrap_or(0.)
    }
    pub fn route(&self, id: u16) -> Option<&Route> {
        self.routes.iter().find(|r| r.id == id)
    }
    /// The address of one of its settings.
    pub fn address(&self, param: usize) -> Param {
        Param::Modulator {
            modulator: self.id,
            kind: self.kind,
            param: param as u8,
        }
    }
    /// Whether each note has one of its own, apart from what moves it.
    pub fn noted(&self) -> bool {
        let start = |i: usize| self.param(i) >= 0.5;
        match self.kind {
            Kind::Adsr | Kind::Ahdsr | Kind::Stages => true,
            Kind::Velocity | Kind::Key | Kind::Lift | Kind::Gate => true,
            Kind::Pressure | Kind::Timbre => true,
            Kind::Lfo => start(7),
            Kind::Steps | Kind::Random => start(5),
            _ => self.noted_later(),
        }
    }
    /// Whether it has to be told about notes at all.
    pub fn hears_notes(&self) -> bool {
        self.noted() || self.kind == Kind::Lfo && self.param(8) > LEAST
    }
    fn valid(&self) -> bool {
        let specs = self.kind.specs();
        let count = self.kind.outputs().len();
        self.id != 0
            && self.kind != Kind::Carried
            && self.name.chars().count() <= MAX_NAME
            && self.port.chars().count() <= 200
            && self
                .tap
                .is_none_or(|t| self.kind.hears_sound() && self.key == 0 && t.valid())
            && self
                .waves
                .as_ref()
                .is_none_or(|w| self.kind == Kind::Scan && w.valid())
            && (self.ways.is_empty() || self.kind.lined() && self.ways.valid())
            && self.params.len() == specs.len()
            && self
                .params
                .iter()
                .zip(specs)
                // A switch may stand anywhere, as controllers leave it. Half
                // way up it is on.
                .all(|(v, s)| {
                    let free = s.steps() == 0 || s.unit == Unit::Switch;
                    (s.min..=s.max).contains(v) && (free || v.fract() == 0.)
                })
            && self.routes.len() <= MAX_ROUTES
            && self.routes.iter().enumerate().all(|(i, r)| {
                r.id != 0
                    && self.routes[..i].iter().all(|x| x.id != r.id)
                    && (-1. ..=1.).contains(&r.amount)
                    && r.to.layer().is_none()
                    && (r.output as usize) < count
                    && r.label.chars().count() <= 200
            })
    }
}

/// Everything that moves the parameters of one track or bus.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Modulators {
    pub list: Vec<Modulator>,
    /// Highest identity ever given. Curves for a modulator that is gone never
    /// reach another one.
    pub last: u16,
    /// Pages of remote controls, where they are not the usual ones.
    #[serde(skip_serializing_if = "Book::is_empty")]
    pub remotes: Book,
}
/// Something that has to be worked out before something else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    /// By positions in the list.
    Unit(usize),
    Wire(usize, usize),
}
impl Modulators {
    pub fn is_empty(&self) -> bool {
        self.list.is_empty() && self.last == 0 && self.remotes.is_empty()
    }
    pub fn index(&self, id: u16) -> Option<usize> {
        self.list.iter().position(|m| m.id == id)
    }
    pub fn get(&self, id: u16) -> Option<&Modulator> {
        self.list.iter().find(|m| m.id == id)
    }
    pub fn get_mut(&mut self, id: u16) -> Option<&mut Modulator> {
        self.list.iter_mut().find(|m| m.id == id)
    }
    /// Those that belong to one device, in the order of its row.
    pub fn of(&self, home: Home) -> impl Iterator<Item = &Modulator> {
        self.list.iter().filter(move |m| m.home == home)
    }
    pub fn valid(&self) -> bool {
        self.list.len() <= MAX_MODULATORS
            && self.remotes.valid()
            && self.list.iter().enumerate().all(|(i, m)| {
                m.valid() && m.id <= self.last && self.list[..i].iter().all(|x| x.id != m.id)
            })
            && self.order().is_some()
    }
    /// What a modulator is called: its own name, or its kind and a number.
    pub fn title(&self, id: u16) -> String {
        let Some(at) = self.index(id) else {
            return String::new();
        };
        let m = &self.list[at];
        if !m.name.is_empty() {
            return m.name.clone();
        }
        let before = self.list[..at].iter().filter(|x| x.kind == m.kind);
        format!("{} {}", m.kind.name(), before.count() + 1)
    }
    /// Every modulator and route in an order that works each out before it is
    /// needed. None if some of them wait for each other.
    pub(super) fn order(&self) -> Option<Vec<Part>> {
        let first: Vec<usize> = self
            .list
            .iter()
            .scan(self.list.len(), |at, m| {
                let here = *at;
                *at += m.routes.len();
                Some(here)
            })
            .collect();
        let total = self.list.len() + self.list.iter().map(|m| m.routes.len()).sum::<usize>();
        let mut next = vec![vec![]; total];
        let mut waits = vec![0usize; total];
        let mut link = |from: usize, to: usize| {
            next[from].push(to);
            waits[to] += 1;
        };
        for (i, m) in self.list.iter().enumerate() {
            for input in m.fed() {
                if let Some(j) = self.index(input.modulator) {
                    link(j, i);
                }
            }
            for (k, r) in m.routes.iter().enumerate() {
                link(i, first[i] + k);
                match r.to {
                    Param::Modulator { modulator, .. } => {
                        if let Some(j) = self.index(modulator) {
                            link(first[i] + k, j);
                        }
                    }
                    Param::Route { modulator, route } => {
                        let target = self.index(modulator).and_then(|j| {
                            let at = self.list[j].routes.iter().position(|r| r.id == route)?;
                            Some(first[j] + at)
                        });
                        if let Some(j) = target {
                            link(first[i] + k, j);
                        }
                    }
                    _ => {}
                }
            }
        }
        // Always the earliest one that is ready, so the order is lasting.
        let mut ready: std::collections::BTreeSet<usize> =
            (0..total).filter(|&i| waits[i] == 0).collect();
        let mut out = Vec::with_capacity(total);
        while let Some(i) = ready.pop_first() {
            out.push(match first.iter().rposition(|&f| i >= f) {
                _ if i < self.list.len() => Part::Unit(i),
                Some(m) => {
                    // Modulators without routes share their first place.
                    let m = (0..=m).rev().find(|&m| !self.list[m].routes.is_empty())?;
                    Part::Wire(m, i - first[m])
                }
                None => return None,
            });
            for &j in &next[i] {
                waits[j] -= 1;
                if waits[j] == 0 {
                    ready.insert(j);
                }
            }
        }
        (out.len() == total).then_some(out)
    }

    // -------------------------------------------------------------- editing

    /// Add a modulator behind the last one of its home. Returns its identity.
    pub fn add(&mut self, mut m: Modulator) -> Result<u16> {
        ensure!(
            self.list.len() < MAX_MODULATORS,
            "Up to {MAX_MODULATORS} modulators fit on one track"
        );
        self.last = self
            .last
            .checked_add(1)
            .context("No more modulators can be added to this track")?;
        m.id = self.last;
        self.list.push(m);
        Ok(self.last)
    }
    /// Take one out, with everything that led to it.
    pub fn remove(&mut self, id: u16) -> Option<Modulator> {
        let gone = self.list.remove(self.index(id)?);
        for m in &mut self.list {
            for input in m.fed_mut() {
                *input = input.filter(|i| i.modulator != id);
            }
        }
        self.prune();
        Some(gone)
    }
    /// Drop routes to modulators and to other routes that are gone, and those
    /// that led to them.
    pub(crate) fn prune(&mut self) {
        loop {
            let units: Vec<_> = self.list.iter().map(|m| (m.id, m.kind)).collect();
            let routes = self.list.iter();
            let routes = routes.flat_map(|m| m.routes.iter().map(move |r| (m.id, r.id)));
            let routes: Vec<_> = routes.collect();
            for m in &mut self.list {
                m.routes.retain(|r| match r.to {
                    Param::Modulator {
                        modulator, kind, ..
                    } => units.contains(&(modulator, kind)),
                    Param::Route { modulator, route } => routes.contains(&(modulator, route)),
                    _ => true,
                });
            }
            let left: usize = self.list.iter().map(|m| m.routes.len()).sum();
            if left == routes.len() {
                return;
            }
        }
    }
    /// Move one along the row of its home. False at the ends.
    pub fn shift(&mut self, id: u16, d: i32) -> bool {
        let Some(at) = self.index(id) else {
            return false;
        };
        let home = self.list[at].home;
        let mine = |i: &usize| self.list[*i].home == home;
        let to = if d > 0 {
            (at + 1..self.list.len()).find(mine)
        } else {
            (0..at).rev().find(mine)
        };
        let Some(to) = to else { return false };
        self.list.swap(at, to);
        true
    }
    /// Turn one into another kind. Its routes stay, but those to its former
    /// settings go, as do outputs that the new kind lacks.
    pub fn retype(&mut self, id: u16, kind: Kind) {
        let Some(m) = self.get_mut(id).filter(|m| m.kind != kind) else {
            return;
        };
        let fresh = Modulator::new(kind, m.home);
        (m.kind, m.params, m.key) = (kind, fresh.params, 0);
        m.tap = None;
        (m.inputs, m.more) = ([None; 2], [None; 2]);
        m.port.clear();
        (m.waves, m.ways) = (None, Ways::default());
        let outputs = kind.outputs().len() as u8;
        for r in &mut m.routes {
            r.output = r.output.min(outputs - 1);
        }
        self.prune();
        for m in &mut self.list {
            for input in m.fed_mut().flatten() {
                if input.modulator == id {
                    input.output = input.output.min(outputs - 1);
                }
            }
        }
    }
    /// Leave everything as it is unless `edit` keeps clear of loops.
    fn unlooped(&mut self, edit: impl FnOnce(&mut Self)) -> Result<()> {
        let old = self.clone();
        edit(self);
        if self.order().is_none() {
            *self = old;
            anyhow::bail!("That would make a loop: this already moves the modulator");
        }
        Ok(())
    }
    /// Let one modulator take in another.
    pub fn wire(&mut self, id: u16, input: usize, from: Option<Input>) -> Result<()> {
        let known = from.is_none_or(|i| self.get(i.modulator).is_some());
        ensure!(known, "This modulator is gone");
        self.unlooped(|all| {
            if let Some(x) = all.get_mut(id).and_then(|m| m.input_mut(input)) {
                *x = from;
            }
        })
    }
    /// Let a modulator move a parameter by `amount`. One that does so already
    /// gets the new amount. Returns the route's identity.
    pub fn connect(
        &mut self,
        id: u16,
        output: u8,
        to: Param,
        amount: f32,
        label: String,
    ) -> Result<u16> {
        let amount = amount.clamp(-1., 1.);
        let m = self.get_mut(id).context("This modulator is gone")?;
        ensure!(
            (output as usize) < m.kind.outputs().len(),
            "This modulator has no such output"
        );
        let same = |r: &&mut Route| r.to == to && r.output == output;
        if let Some(r) = m.routes.iter_mut().find(same) {
            r.amount = amount;
            return Ok(r.id);
        }
        ensure!(
            m.routes.len() < MAX_ROUTES,
            "A modulator has up to {MAX_ROUTES} routes"
        );
        // An amount that is automated must never belong to another route.
        let used = m.routes.iter().map(|r| r.id).max().unwrap_or(0);
        let route = used.checked_add(1).context("Too many routes")?;
        self.unlooped(|all| {
            if let Some(m) = all.get_mut(id) {
                m.routes.push(Route {
                    id: route,
                    to,
                    amount,
                    on: true,
                    output,
                    label: label.chars().take(200).collect(),
                    around: false,
                });
            }
        })?;
        Ok(route)
    }
    /// Take a route out, with everything that moved its amount.
    pub fn disconnect(&mut self, id: u16, route: u16) -> bool {
        let Some(m) = self.get_mut(id) else {
            return false;
        };
        let before = m.routes.len();
        m.routes.retain(|r| r.id != route);
        if m.routes.len() == before {
            return false;
        }
        self.prune();
        true
    }
    /// Every route to a parameter, with the modulator it comes from.
    pub fn reaching<'a>(
        &'a self,
        to: &'a Param,
    ) -> impl Iterator<Item = (&'a Modulator, &'a Route)> {
        self.list
            .iter()
            .flat_map(|m| m.routes.iter().map(move |r| (m, r)))
            .filter(move |(_, r)| r.to == *to)
    }
    /// What a track that was printed to audio still needs: all that leads to
    /// its mixer strip.
    pub(super) fn carried(&self) -> Self {
        let mut out = self.leading(Param::strip);
        out.list.iter_mut().for_each(|m| m.home = Home::Track);
        out
    }
    /// Whether an address is a setting or an amount of one of these.
    pub(super) fn has(&self, param: &Param) -> bool {
        value(self, param).is_some()
    }
    /// Take what leads to these parameters into a set of its own, with every
    /// modulator that has a part in it.
    pub(super) fn leading(&self, wanted: impl Fn(&Param) -> bool) -> Self {
        let mut keep = vec![false; self.list.len()];
        let mut routes: Vec<Vec<bool>> = self
            .list
            .iter()
            .map(|m| m.routes.iter().map(|r| wanted(&r.to)).collect())
            .collect();
        loop {
            let before = (keep.clone(), routes.clone());
            for (i, m) in self.list.iter().enumerate() {
                keep[i] |= routes[i].contains(&true);
                if keep[i] {
                    for j in m.fed() {
                        if let Some(j) = self.index(j.modulator) {
                            keep[j] = true;
                        }
                    }
                }
                for (k, r) in m.routes.iter().enumerate() {
                    routes[i][k] |= match r.to {
                        Param::Modulator { modulator, .. } => {
                            self.index(modulator).is_some_and(|j| keep[j])
                        }
                        Param::Route { modulator, route } => {
                            self.index(modulator).is_some_and(|j| {
                                let all = &self.list[j].routes;
                                let at = all.iter().position(|r| r.id == route);
                                at.is_some_and(|k| routes[j][k])
                            })
                        }
                        _ => false,
                    };
                }
            }
            if before == (keep.clone(), routes.clone()) {
                break;
            }
        }
        let list = self.list.iter().enumerate().filter(|(i, _)| keep[*i]);
        let list = list.map(|(i, m)| {
            let mut m = m.clone();
            let mut k = 0;
            m.routes.retain(|_| {
                k += 1;
                routes[i][k - 1]
            });
            m
        });
        Self {
            list: list.collect(),
            last: self.last,
            remotes: Book::default(),
        }
    }

    // --------------------------------------------- on the way to other tracks

    /// Name buses and tracks as they are called where these have come to.
    /// Routes to the send of a bus that is not there go, and followers of a
    /// track that stayed behind hear nothing. Returns what was lost of both.
    pub fn repoint(
        &mut self,
        bus: impl Fn(u16) -> Option<u16>,
        track: impl Fn(u16) -> Option<u16>,
    ) -> Vec<String> {
        let mut lost = vec![];
        let names: Vec<_> = self.list.iter().map(|m| self.title(m.id)).collect();
        for (m, name) in self.list.iter_mut().zip(names) {
            m.routes.retain_mut(|r| {
                let Some(id) = r.to.sends_to_mut() else {
                    return true;
                };
                match bus(*id) {
                    Some(new) => {
                        *id = new;
                        true
                    }
                    None => {
                        lost.push(format!("{name} to {}", r.label));
                        false
                    }
                }
            });
            if m.key != 0 {
                m.key = track(m.key).unwrap_or_else(|| {
                    lost.push(format!("what {name} listened to"));
                    0
                });
            }
        }
        self.prune();
        lost
    }
    /// The buses whose sends are moved.
    pub fn sends(&self) -> impl Iterator<Item = u16> + '_ {
        let routes = self.list.iter().flat_map(|m| &m.routes);
        routes.filter_map(|r| r.to.sends_to())
    }
    /// What copies of some devices need of these: every modulator that is at
    /// home on one of them or moves a setting of one. `target` tells which
    /// addresses come along. Returns the names of routes that stay behind, too.
    pub fn alongside(
        &self,
        home: impl Fn(Home) -> bool,
        target: impl Fn(&Param) -> bool,
    ) -> (Self, Vec<String>) {
        let mut out = self.leading(&target);
        let mut keep: Vec<u16> = out.list.iter().map(|m| m.id).collect();
        keep.extend(self.of_homes(&home));
        // Those that others are made of come along as well.
        loop {
            let more: Vec<u16> = self
                .list
                .iter()
                .filter(|m| keep.contains(&m.id))
                .flat_map(|m| m.fed().map(|i| i.modulator))
                .filter(|id| !keep.contains(id))
                .collect();
            if more.is_empty() {
                break;
            }
            keep.extend(more);
        }
        out.list = self.list.clone();
        out.list.retain(|m| keep.contains(&m.id));
        let mut lost = vec![];
        for m in &mut out.list {
            let name = self.title(m.id);
            m.routes.retain(|r| {
                let on = match r.to {
                    Param::Modulator { modulator, .. } | Param::Route { modulator, .. } => {
                        keep.contains(&modulator)
                    }
                    ref p => target(p),
                };
                if !on {
                    lost.push(format!("{name} to {}", r.label));
                }
                on
            });
        }
        out.prune();
        (out, lost)
    }
    fn of_homes<'a>(&'a self, home: &'a impl Fn(Home) -> bool) -> impl Iterator<Item = u16> + 'a {
        self.list.iter().filter(|m| home(m.home)).map(|m| m.id)
    }
    /// Add copies of modulators from elsewhere under identities of their own.
    /// `home` and `target` say what their devices are called here.
    pub fn graft(
        &mut self,
        other: &Self,
        home: impl Fn(Home) -> Home,
        target: impl Fn(&Param) -> Option<Param>,
    ) -> Result<Vec<(u16, u16)>> {
        let mut ids: Vec<(u16, u16)> = vec![];
        for m in &other.list {
            let mut m = m.clone();
            let old = m.id;
            m.home = home(m.home);
            ids.push((old, self.add(m)?));
        }
        let id = |old: u16| ids.iter().find(|x| x.0 == old).map(|x| x.1);
        for m in &mut self.list {
            if !ids.iter().any(|x| x.1 == m.id) {
                continue;
            }
            for input in m.fed_mut() {
                *input = input.and_then(|i| {
                    let modulator = id(i.modulator)?;
                    Some(Input { modulator, ..i })
                });
            }
            m.routes.retain_mut(|r| {
                let to = match r.to.clone() {
                    Param::Modulator {
                        modulator,
                        kind,
                        param,
                    } => id(modulator).map(|modulator| Param::Modulator {
                        modulator,
                        kind,
                        param,
                    }),
                    Param::Route { modulator, route } => {
                        id(modulator).map(|modulator| Param::Route { modulator, route })
                    }
                    p => target(&p),
                };
                to.map(|to| r.to = to).is_some()
            });
        }
        self.prune();
        Ok(ids)
    }
}

// ----------------------------------------------------------- within a project

/// The modulators of a track or bus.
pub fn all(s: &Session, owner: Owner) -> Option<&Modulators> {
    match owner.host() {
        Owner::PROJECT => Some(&s.routing.master.modulation),
        Owner::Bus(id) => s.routing.bus(id).map(|b| &b.modulation),
        Owner::Slot(..) => None,
        Owner::Track(i) | Owner::Clip(i, _) => s.tracks.get(i).map(|t| &t.lane.modulation),
    }
}
/// The same in a chain of the track's instrument container.
pub fn all_in(s: &Session, owner: Owner, way: Way) -> Option<&Modulators> {
    if way == Way::default() {
        return all(s, owner);
    }
    lane_in(s, owner, way).map(|l| &l.modulation)
}
fn lane_in(s: &Session, owner: Owner, way: Way) -> Option<&Lane> {
    let Owner::Track(i) = owner.host() else {
        return None;
    };
    s.tracks.get(i)?.lane.within(way.path())
}
pub fn all_mut_in(s: &mut Session, owner: Owner, way: Way) -> Option<&mut Modulators> {
    match owner.host() {
        Owner::Track(i) if way != Way::default() => {
            let l = s.tracks.get_mut(i)?.lane.within_mut(way.path());
            l.map(|l| &mut l.modulation)
        }
        _ => all_mut(s, owner),
    }
}
pub fn all_mut(s: &mut Session, owner: Owner) -> Option<&mut Modulators> {
    match owner.host() {
        Owner::PROJECT => Some(&mut s.routing.master.modulation),
        Owner::Bus(id) => {
            let at = s.routing.index(id)?;
            Some(&mut s.routing.buses[at].modulation)
        }
        Owner::Slot(..) => None,
        Owner::Track(i) | Owner::Clip(i, _) => s.tracks.get_mut(i).map(|t| &mut t.lane.modulation),
    }
}
/// Whether a follower, a note effect or a patch anywhere listens to a track of
/// this routing identity.
pub(crate) fn listened(s: &Session, id: u16) -> bool {
    use super::modular::Kind::Sidechain;
    let notes = |l: &Lane| {
        let mut all = l.sequence.iter().flat_map(|q| q.fx.all());
        all.any(|d| notefx::source(d) == Some(id))
    };
    let patch = |l: &Lane| {
        let mut all = l.modular.nodes.iter().filter(|n| n.kind == Sidechain);
        all.any(|n| n.params.first() == Some(&f32::from(id)))
    };
    let mut lanes = s.tracks.iter().flat_map(|t| t.lane.lanes());
    if lanes.any(|l| notes(l) || patch(l)) {
        return true;
    }
    modulators(s).any(|m| m.key == id)
}
/// Those of every track, chain and bus.
fn modulators(s: &Session) -> impl Iterator<Item = &Modulator> {
    let lanes = s.tracks.iter().flat_map(|t| t.lane.lanes());
    let buses = s.routing.buses.iter().map(|b| &b.modulation);
    let master = [&s.routing.master.modulation];
    let all = lanes.map(|l| &l.modulation).chain(buses).chain(master);
    all.flat_map(|m| &m.list)
}
/// Who has a modulator that follows how far the song is between its two ends,
/// and so moves otherwise in a song that is longer.
pub(crate) fn spans(s: &Session) -> Option<String> {
    let used = |all: &Modulators| {
        let on = || all.list.iter().filter(|m| m.on);
        let taken = |id: u16| {
            let mut inputs = on().flat_map(|m| m.inputs.iter().chain(&m.more).flatten());
            inputs.any(|i| i.modulator == id && i.output == 0)
        };
        let moves = |m: &Modulator| m.routes.iter().any(|r| r.on && r.output == 0);
        let mut songs = on().filter(|m| m.kind == Kind::Song);
        songs.any(|m| moves(m) || taken(m.id))
    };
    let s = s.awake();
    let lane = |l: &Lane| l.lanes().into_iter().any(|l| used(&l.modulation));
    if let Some(t) = s.tracks.iter().find(|t| lane(&t.lane)) {
        return Some(t.lane.name.clone());
    }
    if let Some(b) = s.routing.buses.iter().find(|b| used(&b.modulation)) {
        return Some(b.name.clone());
    }
    used(&s.routing.master.modulation).then(|| "the project".into())
}
/// Whether a modulator anywhere has a place at this track as its source.
pub(crate) fn followed(s: &Session, id: u16) -> bool {
    let at = |t: Source| t.key == Key::Track(id);
    modulators(s).any(|m| m.tap.is_some_and(at))
}
/// Whether a modulator anywhere follows the notes of this track.
pub(crate) fn overheard(s: &Session, id: u16) -> bool {
    id != 0 && modulators(s).any(|m| m.on && m.kind == Kind::Cue && m.key == id)
}

/// Every device that can hold modulators, in signal order, with its name.
pub fn homes(s: &Session, owner: Owner) -> Vec<(Home, String)> {
    homes_in(s, owner, Way::default())
}
/// The same in a chain of the track's instrument container.
pub fn homes_in(s: &Session, owner: Owner, way: Way) -> Vec<(Home, String)> {
    let named = |word: &str, at: usize, name: &str| format!("{word} {} {name}", at + 1);
    let modules = |word: &str, p: &super::sound::Patch| {
        (0..p.len())
            .filter_map(|i| {
                let m = p.module(i)?;
                Some((Home::Module(m.id), named(word, i, &m.title())))
            })
            .collect::<Vec<_>>()
    };
    let mut out = vec![];
    match owner.host() {
        Owner::PROJECT => out.push((Home::Track, "Project".into())),
        Owner::Bus(id) => {
            let Some(b) = s.routing.bus(id) else {
                return out;
            };
            let name = b.name.trim();
            let name = if name.is_empty() { "Bus" } else { name };
            out.push((Home::Track, name.into()));
            out.extend(modules("Effect", &b.effects));
        }
        Owner::Track(_) | Owner::Clip(..) | Owner::Slot(..) => {
            let Some(l) = lane_in(s, owner, way) else {
                return out;
            };
            let top = way == Way::default();
            out.push((Home::Track, if top { "Track" } else { "Layer" }.into()));
            if let Some(seq) = &l.sequence {
                let ids = automation::note_ids(l);
                for (i, (d, id)) in seq.fx.all().iter().zip(ids).enumerate() {
                    out.push((Home::Notes(id), named("Notes", i, d.title())));
                }
            }
            if let Some(r) = &l.rig {
                out.push((Home::Rig, r.title().into()));
            }
            for (i, p) in l.players.iter().enumerate() {
                let name = named("Notes plug-in", i, &p.plugin.name());
                out.push((Home::Player(i as u8), name));
            }
            if plays(l) {
                let kind = l.sequence.as_ref().and_then(|s| s.patch.as_ref());
                let name = kind.map_or("Instrument", |p| p.kind.name());
                out.push((Home::Instrument, name.into()));
            }
            if let Some(p) = &l.plugin {
                out.push((Home::Plugin, p.name()));
            }
            if !l.modular.nodes.is_empty() {
                out.push((Home::Patch, "Patch".into()));
            }
            out.extend(modules("Sound", &l.sound));
            for (at, (id, d)) in automation::devices(l).enumerate() {
                out.push((
                    Home::Insert(id),
                    named("Device", at, &format!("{:?}", d.fx)),
                ));
            }
        }
    }
    out
}
/// The track's own instrument plays its notes.
fn plays(l: &Lane) -> bool {
    let printed = l.has_appended_audio || l.effect_print.is_some();
    let hosted = l.plugin.as_ref().is_some_and(|p| p.instrument()) && !l.bypass;
    (l.sequence.is_some() || !l.notes.is_empty()) && !printed && !hosted && l.rigged().is_none()
}
/// Store the identity of a device, so that a modulator can call it home.
pub fn settle(s: &mut Session, owner: Owner, home: Home) {
    settle_in(s, owner, Way::default(), home);
}
pub fn settle_in(s: &mut Session, owner: Owner, way: Way, home: Home) {
    let Owner::Track(i) = owner.host() else {
        return;
    };
    let t = s.tracks.get_mut(i);
    let Some(l) = t.and_then(|t| t.lane.within_mut(way.path())) else {
        return;
    };
    match home {
        Home::Notes(_) => automation::settle_notes(l),
        Home::Insert(device) => {
            let ids: Vec<u16> = automation::devices(l).map(|d| d.0).collect();
            if ids.contains(&device) {
                for (d, id) in l.chain.iter_mut().zip(ids) {
                    d.id = id;
                }
            }
        }
        _ => {}
    }
}
/// Whether a device is still there.
pub(crate) fn stands(l: &Lane, home: Home) -> bool {
    match home {
        Home::Track => true,
        Home::Instrument => l.sequence.is_some() || !l.notes.is_empty(),
        Home::Patch => !l.modular.nodes.is_empty(),
        Home::Plugin => l.plugin.is_some(),
        Home::Player(at) => l.players.len() > at.into(),
        Home::Rig => l.rig.is_some(),
        Home::Module(id) => l.sound.index_of(id).is_some(),
        Home::Insert(id) => automation::devices(l).any(|d| d.0 == id),
        Home::Notes(id) => id != 0 && automation::note_ids(l).contains(&id),
    }
}
/// Whether something moves a setting of the track's own instrument, so that
/// its notes have to be played live.
pub fn plays_live(l: &Lane) -> bool {
    let known = |p: &Param| automation::played_here(l, p);
    if carried::moved(l).any(|p| p.played() && known(p)) {
        return true;
    }
    active(l).any(|m| {
        let mut routes = m.routes.iter().filter(|r| r.on);
        routes.any(|r| r.to.played() && known(&r.to))
    })
}
/// Whether the engine has to tell modulators about the track's notes.
pub(super) fn listens(l: &Lane) -> bool {
    active(l).any(Modulator::hears_notes) || l.sequence.is_some() && l.carries().next().is_some()
}
fn active(l: &Lane) -> impl Iterator<Item = &Modulator> {
    let all = l.modulation.list.iter();
    all.filter(|m| m.on && stands(l, m.home))
}
/// What the modulators of a lane move now.
pub(super) fn reached(l: &Lane) -> impl Iterator<Item = &Param> {
    let routes = active(l).flat_map(|m| &m.routes);
    let carried = carried::moved(l).map(|p| p as &Param);
    routes.filter(|r| r.on).map(|r| &r.to).chain(carried)
}
/// Whether modulation moves a parameter now.
pub fn moves(s: &Session, owner: Owner, param: &Param) -> bool {
    // Those of the track, and of every chain on the way to it.
    let mut level = Some((Way::default(), param));
    while let Some((way, p)) = level {
        if moves_in(s, owner, way, p) {
            return true;
        }
        level = match p {
            Param::Within { cell, param } => Some((way.then(*cell), &**param)),
            _ => None,
        };
    }
    false
}
/// Whether the modulators of one chain do.
pub fn moves_in(s: &Session, owner: Owner, way: Way, param: &Param) -> bool {
    all_in(s, owner, way).is_some_and(|all| {
        let mut routes = all.reaching(param);
        routes.any(|(m, r)| m.on && r.on)
    })
}

/// How far a route reaches: the whole range either way.
pub const AMOUNT: Spec = lin("Amount", -1., 1., 0., Unit::Percent);
/// Describe a setting of a modulator, or the amount of a route.
pub(super) fn info(all: &Modulators, param: &Param) -> Option<automation::Info> {
    match param {
        Param::Modulator {
            modulator,
            kind,
            param,
        } => {
            all.get(*modulator).filter(|m| m.kind == *kind)?;
            let spec = kind.specs().get(*param as usize)?;
            Some(automation::Info {
                group: all.title(*modulator),
                name: spec.name.into(),
                scale: Scale::Sound(spec),
            })
        }
        Param::Route { modulator, route } => {
            let r = all.get(*modulator)?.route(*route)?;
            Some(automation::Info {
                group: format!("{} amount", all.title(*modulator)),
                name: r.label.clone(),
                scale: Scale::Sound(&AMOUNT),
            })
        }
        _ => None,
    }
}
/// The addresses of every setting and amount, in the order of the list.
pub(super) fn list(all: &Modulators) -> impl Iterator<Item = Param> + '_ {
    all.list.iter().flat_map(|m| {
        let settings = (0..m.params.len()).map(|i| m.address(i));
        let amounts = m.routes.iter().map(|r| Param::Route {
            modulator: m.id,
            route: r.id,
        });
        settings.chain(amounts)
    })
}
/// Where a setting or an amount is kept.
pub(super) fn value<'a>(all: &'a Modulators, param: &Param) -> Option<&'a f32> {
    match param {
        Param::Modulator {
            modulator, param, ..
        } => all.get(*modulator)?.params.get(*param as usize),
        Param::Route { modulator, route } => {
            let m = all.get(*modulator)?;
            m.route(*route).map(|r| &r.amount)
        }
        _ => None,
    }
}
pub(super) fn value_mut<'a>(all: &'a mut Modulators, param: &Param) -> Option<&'a mut f32> {
    match param {
        Param::Modulator {
            modulator, param, ..
        } => all.get_mut(*modulator)?.params.get_mut(*param as usize),
        Param::Route { modulator, route } => {
            let m = all.get_mut(*modulator)?;
            let r = m.routes.iter_mut().find(|r| r.id == *route)?;
            Some(&mut r.amount)
        }
        _ => None,
    }
}
/// Let a modulator move a parameter of its track or bus.
pub fn assign(
    s: &mut Session,
    owner: Owner,
    id: u16,
    output: u8,
    to: &Param,
    amount: f32,
) -> Result<u16> {
    assign_in(s, owner, Way::default(), id, output, to, amount)
}
/// The same for one in a chain, whose routes name what is in that chain.
pub fn assign_in(
    s: &mut Session,
    owner: Owner,
    way: Way,
    id: u16,
    output: u8,
    to: &Param,
    amount: f32,
) -> Result<u16> {
    let whole = to.clone().under(way);
    let info = automation::info(s, owner, &whole).context("This control cannot be modulated")?;
    if let Some(why) = refusal(s, owner, &whole) {
        anyhow::bail!(why);
    }
    automation::settle(s, owner, &whole);
    let all = all_mut_in(s, owner, way).context("Choose a track or bus")?;
    all.connect(id, output, to.clone(), amount, info.label())
}
/// Why modulators cannot move a parameter.
pub fn refusal(s: &Session, owner: Owner, to: &Param) -> Option<&'static str> {
    if to.layer().is_some() {
        return Some("Modulators move the setting itself, on top of all of its curves");
    }
    match to.inmost() {
        Param::Voice(_) => None,
        // Where a beat is has to be known before anything plays, and a modulator
        // is known only once everything before it has played.
        Param::Tempo => Some("Modulators run on the tempo. A curve or a controller moves it"),
        Param::Global(_) => {
            Some("Modulators read the knobs of the project. A curve or a controller moves them")
        }
        Param::Groove(_) => Some(
            "Where notes land has to be known before a modulator has run. A curve moves the groove",
        ),
        _ => automation::fixed(s, owner, to),
    }
}
/// Whether every note of the track's own instrument gets its own movement of
/// this parameter, when a modulator that follows notes is on it.
pub fn per_voice(to: &Param) -> bool {
    voices::Seat::of(to.inmost()).is_some()
}
/// The same with a look at the plug-in that plays the track or the chain that
/// has the parameter, if one does.
pub fn per_note(s: &Session, owner: Owner, to: &Param) -> bool {
    let (way, own) = to.split();
    let lane = lane_in(s, owner, way);
    let plugin = lane.and_then(|l| l.plugin.as_ref().filter(|p| p.instrument() && !l.bypass));
    match (plugin, own) {
        (Some(p), Param::Plugin { id, .. }) => p.has().moves_notes(*id),
        (Some(_), _) => false,
        _ => per_voice(to),
    }
}
