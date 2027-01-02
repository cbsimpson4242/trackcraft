// SPDX-License-Identifier: GPL-3.0-or-later
//! Every module a patch can hold: its name, ports and settings.
//!
//! The names of the variants and the order of ports and settings are part of
//! the file format. New modules go to the end of their family, and new ports
//! and settings to the end of their list.
use super::spec::{choice, lin, log, Spec, Unit::*};
use crate::audio::io::{ports::MOST, Jack};
use crate::lang::twice::{self, LEVEL_METER, MATHS_ADD, MATHS_POWER, MATHS_SCALE, MATHS_WRAP};

/// The rate of the engine in Hz.
/// Where the crusher leaves the sound alone.
const ENGINE: f32 = crate::session::RATE as f32;

/// What a port carries. Only for colours and hints, as any output reaches any
/// input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    Audio,
    Control,
    Gate,
    /// Octaves from middle C.
    Pitch,
    /// Cycles. Only the fraction counts.
    Phase,
}
/// What an input hears while nothing is patched to it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Normal {
    Fixed(f32),
    /// The setting at this position.
    Param(u8),
    /// The played note.
    Pitch,
    Gate,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Port {
    pub name: &'static str,
    pub signal: Signal,
    pub normal: Normal,
}
impl Port {
    const fn or(self, normal: Normal) -> Self {
        Self { normal, ..self }
    }
}
const fn port(name: &'static str, signal: Signal) -> Port {
    Port {
        name,
        signal,
        normal: Normal::Fixed(0.),
    }
}
const fn audio(name: &'static str) -> Port {
    port(name, Signal::Audio)
}
const fn ctl(name: &'static str) -> Port {
    port(name, Signal::Control)
}
const fn gate(name: &'static str) -> Port {
    port(name, Signal::Gate)
}
const fn pitch(name: &'static str) -> Port {
    port(name, Signal::Pitch)
}
const fn phase(name: &'static str) -> Port {
    port(name, Signal::Phase)
}

/// Families, in the order of the module list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Io,
    Oscillator,
    Phase,
    Envelope,
    Clock,
    Random,
    Filter,
    Shaper,
    Delay,
    Mix,
    Level,
    Pitch,
    Math,
    Logic,
    Sequence,
    Display,
}
impl Family {
    pub const ALL: [Family; 16] = [
        Family::Io,
        Family::Oscillator,
        Family::Phase,
        Family::Envelope,
        Family::Clock,
        Family::Random,
        Family::Filter,
        Family::Shaper,
        Family::Delay,
        Family::Mix,
        Family::Level,
        Family::Pitch,
        Family::Math,
        Family::Logic,
        Family::Sequence,
        Family::Display,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Family::Io => "In and out",
            Family::Oscillator => "Oscillators",
            Family::Phase => "Phase",
            Family::Envelope => "Envelopes",
            Family::Clock => "LFO and clocks",
            Family::Random => "Random",
            Family::Filter => "Filters",
            Family::Shaper => "Shapers",
            Family::Delay => "Delay and feedback",
            Family::Mix => "Mixing",
            Family::Level => "Level",
            Family::Pitch => "Pitch",
            Family::Math => "Maths",
            Family::Logic => "Logic",
            Family::Sequence => "Sequences",
            Family::Display => twice::arm::PICTURES,
        }
    }
}

/// What a kind of node looks like. Positions are part of the file format.
#[derive(Debug)]
pub struct Info {
    pub name: &'static str,
    pub family: Family,
    /// One line for the module list and hints.
    pub about: &'static str,
    pub ins: &'static [Port],
    pub outs: &'static [Port],
    pub params: &'static [Spec],
}

macro_rules! kinds {
    ($($id:ident $name:tt $family:ident $about:literal
        [$($i:expr),*] [$($o:expr),*] $params:expr;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
        pub enum Kind {
            $($id,)*
        }
        impl Kind {
            /// The first `LEGACY` are those of earlier builds.
            pub const ALL: &'static [Kind] = &[$(Kind::$id,)*];
            pub fn info(self) -> &'static Info {
                match self {
                    $(Kind::$id => const {
                        &Info {
                            name: $name,
                            family: Family::$family,
                            about: $about,
                            ins: &[$($i),*],
                            outs: &[$($o),*],
                            params: &$params,
                        }
                    },)*
                }
            }
        }
    };
}

pub(super) const LEGACY: usize = 21;
/// The first kind whose work is in `run/`.
const SECOND: usize = Kind::Trio as usize;
pub(super) const SYNC: &[&str] = &["Free", "Tempo"];
const RANGE: &[&str] = &["Both ways", "Positive"];
const OFF_ON: &[&str] = &["Off", "On"];
pub const TABLES: &[&str] = &[
    "Shapes",
    "Harmonics",
    "Pulse width",
    "Vowels",
    "Organ",
    "Bell",
    "Comb",
    "Growl",
];
/// Scales of the Scale module by their places in the table that everything
/// shares. Its settings are kept as numbers and automated, so the list stays
/// as it is: a module that follows the project's key knows all the others.
pub(super) const PLACES: [usize; 12] = [13, 0, 1, 2, 4, 5, 6, 7, 9, 10, 11, 12];
pub const SCALES: [&str; 14] = {
    let mut out = [""; 14];
    let mut i = 0;
    while i < PLACES.len() {
        out[i] = crate::session::key::SHORT[PLACES[i]];
        i += 1;
    }
    (out[12], out[13]) = ("Octaves", "Fifths");
    out
};
pub const ROOTS: &[&str] = &crate::session::key::SHARPS;
pub const RELATIONS: &[&str] = &["Above", "At least", "Below", "At most", "Equal", "Unequal"];

const NOTE_PITCH: Port = pitch("Pitch").or(Normal::Pitch);
const NOTE_GATE: Port = gate("Gate").or(Normal::Gate);
const NOTE_TRIGGER: Port = gate("Trigger").or(Normal::Gate);
const SCALE: Spec = choice("Scale", &["Octaves", "Hertz"]);
/// Volts at full range.
const FULL: Spec = lin("Full scale", 1., 20., 10., Number);
const BASE: Spec = lin("Base key", 0., 127., 36., Key);
const TUNED: Spec = lin("Tune", -100., 100., 0., Cents);
const VOLTS_TO: Spec = lin("Output", 0., MOST as f32, 0., Port);
const VOLTS_FROM: Spec = lin("Input", 0., MOST as f32, 0., Port);
const VOLTS_SMOOTH: Spec = log("Smooth", 0.05, 5000., 0.05, Ms);
const LEVEL_IN: Port = ctl("Level").or(Normal::Fixed(1.));
const AUDIO: Port = audio("Audio");

const MIX: Spec = lin("Mix", 0., 1., 1., Percent);
const TUNE: Spec = lin("Tune", -48., 48., 0., Semitones);
const FINE: Spec = lin("Fine", -100., 100., 0., Cents);
const LEVEL: Spec = lin("Level", 0., 1., 0.5, Percent);
const LINES: Spec = lin("Unison", 1., 8., 1., Whole);
/// All of it is a semitone either way.
const DETUNE: Spec = lin("Detune", 0., 1., 0.2, Percent);
const SPREAD: Spec = lin("Spread", 0., 1., 0.6, Percent);
/// Fixed, the pitch input starts from middle C instead of the played note.
const KEYS: Spec = choice("Keys", &["Follow", "Fixed"]);
const WIDTH: Spec = lin("Width", 0.02, 0.98, 0.5, Percent);
const BLEND: Spec = choice("Blend", super::dsp::BLENDS);
const POSITION: Spec = lin("Position", 0., 1., 0., Percent);
const CUTOFF: Spec = log("Cutoff", 20., 20000., 1000., Hz);
const RESONANCE: Spec = lin("Resonance", 0., 1., 0., Percent);
const CURVE: Spec = lin("Curve", -1., 1., 0.4, Number);
const ATTACK: Spec = log("Attack", 0.1, 10000., 5., Ms);
const DECAY: Spec = log("Decay", 0.5, 20000., 300., Ms);
/// How an envelope gets from one level to the next.
const MODEL: Spec = choice("Model", &["Curved", "Linear", "Exponential", "Analogue"]);
/// Added to the second output of an envelope.
const BIAS: Spec = lin("Bias", -1., 1., -0.5, Number);
const SUSTAIN: Spec = lin("Sustain", 0., 1., 0.7, Percent);
const RELEASE: Spec = log("Release", 0.5, 20000., 200., Ms);
const RATE: Spec = log("Rate", 0.01, 40., 1., Hz);
const LENGTH: Spec = log("Length", 0.0625, 64., 4., Beats);
const B: Spec = lin("B", -8., 8., 0., Number);
const B_ONE: Spec = lin("B", -8., 8., 1., Number);
const LOOP: Spec = lin("Loop", 1., 32., 1., Whole);

pub const STEPS: usize = 32;
/// Settings of a sequence before its steps.
pub const STEP_HEAD: usize = 3;
const STEP_NAMES: [&str; STEPS] = [
    "Step 1", "Step 2", "Step 3", "Step 4", "Step 5", "Step 6", "Step 7", "Step 8", "Step 9",
    "Step 10", "Step 11", "Step 12", "Step 13", "Step 14", "Step 15", "Step 16", "Step 17",
    "Step 18", "Step 19", "Step 20", "Step 21", "Step 22", "Step 23", "Step 24", "Step 25",
    "Step 26", "Step 27", "Step 28", "Step 29", "Step 30", "Step 31", "Step 32",
];
const fn steps(third: Spec, step: Spec) -> [Spec; STEP_HEAD + STEPS] {
    let mut out = [step; STEP_HEAD + STEPS];
    out[0] = lin("Length", 1., STEPS as f32, 16., Whole);
    out[1] = log("Step", 0.0625, 16., 0.25, Beats);
    out[2] = third;
    let mut i = 0;
    while i < STEPS {
        out[STEP_HEAD + i].name = STEP_NAMES[i];
        i += 1;
    }
    out
}

/// Most points of a drawn curve, and settings of each: where it is, its level
/// and how the line to the next one bends.
pub const POINTS: usize = 64;
pub const POINT: usize = 3;
/// As many as the first of the two settings that count them goes up to.
pub const FEW: usize = 16;
/// The number of points, each of them, and how many more there are than the
/// number says.
const DRAWN: usize = 1 + POINTS * POINT + 1;
/// The same with the points of an envelope that hold and loop.
const DRAWN_ENV: usize = DRAWN + 2;
#[rustfmt::skip]
const POINT_NAMES: [[&str; POINT]; POINTS] = [
    ["1 at", "1 level", "1 bend"],
    ["2 at", "2 level", "2 bend"],
    ["3 at", "3 level", "3 bend"],
    ["4 at", "4 level", "4 bend"],
    ["5 at", "5 level", "5 bend"],
    ["6 at", "6 level", "6 bend"],
    ["7 at", "7 level", "7 bend"],
    ["8 at", "8 level", "8 bend"],
    ["9 at", "9 level", "9 bend"],
    ["10 at", "10 level", "10 bend"],
    ["11 at", "11 level", "11 bend"],
    ["12 at", "12 level", "12 bend"],
    ["13 at", "13 level", "13 bend"],
    ["14 at", "14 level", "14 bend"],
    ["15 at", "15 level", "15 bend"],
    ["16 at", "16 level", "16 bend"],
    ["17 at", "17 level", "17 bend"],
    ["18 at", "18 level", "18 bend"],
    ["19 at", "19 level", "19 bend"],
    ["20 at", "20 level", "20 bend"],
    ["21 at", "21 level", "21 bend"],
    ["22 at", "22 level", "22 bend"],
    ["23 at", "23 level", "23 bend"],
    ["24 at", "24 level", "24 bend"],
    ["25 at", "25 level", "25 bend"],
    ["26 at", "26 level", "26 bend"],
    ["27 at", "27 level", "27 bend"],
    ["28 at", "28 level", "28 bend"],
    ["29 at", "29 level", "29 bend"],
    ["30 at", "30 level", "30 bend"],
    ["31 at", "31 level", "31 bend"],
    ["32 at", "32 level", "32 bend"],
    ["33 at", "33 level", "33 bend"],
    ["34 at", "34 level", "34 bend"],
    ["35 at", "35 level", "35 bend"],
    ["36 at", "36 level", "36 bend"],
    ["37 at", "37 level", "37 bend"],
    ["38 at", "38 level", "38 bend"],
    ["39 at", "39 level", "39 bend"],
    ["40 at", "40 level", "40 bend"],
    ["41 at", "41 level", "41 bend"],
    ["42 at", "42 level", "42 bend"],
    ["43 at", "43 level", "43 bend"],
    ["44 at", "44 level", "44 bend"],
    ["45 at", "45 level", "45 bend"],
    ["46 at", "46 level", "46 bend"],
    ["47 at", "47 level", "47 bend"],
    ["48 at", "48 level", "48 bend"],
    ["49 at", "49 level", "49 bend"],
    ["50 at", "50 level", "50 bend"],
    ["51 at", "51 level", "51 bend"],
    ["52 at", "52 level", "52 bend"],
    ["53 at", "53 level", "53 bend"],
    ["54 at", "54 level", "54 bend"],
    ["55 at", "55 level", "55 bend"],
    ["56 at", "56 level", "56 bend"],
    ["57 at", "57 level", "57 bend"],
    ["58 at", "58 level", "58 bend"],
    ["59 at", "59 level", "59 bend"],
    ["60 at", "60 level", "60 bend"],
    ["61 at", "61 level", "61 bend"],
    ["62 at", "62 level", "62 bend"],
    ["63 at", "63 level", "63 bend"],
    ["64 at", "64 level", "64 bend"],
];
/// Settings that end in a drawn curve. The first point always lies at the
/// start and the last one in use at the end.
const fn drawn<const H: usize, const N: usize>(
    head: [Spec; H],
    points: &[[f32; POINT]],
) -> [Spec; N] {
    let mut out = [lin("Points", 2., FEW as f32, points.len() as f32, Whole); N];
    let mut i = 0;
    while i < H {
        out[i] = head[i];
        i += 1;
    }
    let mut k = 0;
    while k < POINTS {
        let at = H + 1 + k * POINT;
        let p = if k < points.len() {
            points[k]
        } else {
            [1., 0., 0.]
        };
        out[at] = lin(POINT_NAMES[k][0], 0., 1., p[0], Percent);
        out[at + 1] = lin(POINT_NAMES[k][1], -1., 1., p[1], Number);
        out[at + 2] = lin(POINT_NAMES[k][2], -1., 1., p[2], Number);
        k += 1;
    }
    const MORE: f32 = (POINTS - FEW) as f32;
    let at = H + 1 + POINTS * POINT;
    out[at] = lin("More points", 0., MORE, 0., Whole);
    // Only an envelope has any behind that.
    if at + 2 < N {
        out[at + 1] = lin("Hold later", 0., MORE, 0., Whole);
        out[at + 2] = lin("Loop later", 0., MORE, 0., Whole);
    }
    out
}

const TAKE: Spec = lin("Number", 1., 32., 1., Whole);
const CHANNEL: Spec = choice(
    "Channel",
    &[
        "All", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15",
        "16",
    ],
);
const ONE_CHANNEL: Spec = choice(
    "Channel",
    &[
        "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16",
    ],
);
/// Zero sends on the channel that the note came in on.
const SEND_CHANNEL: Spec = choice(
    "Channel",
    &[
        "As played",
        "1",
        "2",
        "3",
        "4",
        "5",
        "6",
        "7",
        "8",
        "9",
        "10",
        "11",
        "12",
        "13",
        "14",
        "15",
        "16",
    ],
);
const NOTE_LEVEL: Port = ctl("Level").or(Normal::Gate);
const DRIVE: Spec = lin("Drive", 0., 36., 0., Db);
const OUTPUT: Spec = lin("Output", -36., 12., 0., Db);
const ON_OFF: &[&str] = &["On", "Off"];
/// Copies a stack may have.
const COPIES: usize = 8;
const fn copies(names: [[&'static str; COPIES]; 3]) -> [Spec; COPIES * 3] {
    let mut out = [lin("", 0., 2., 1., Percent); COPIES * 3];
    let mut i = 0;
    while i < COPIES {
        out[i].name = names[0][i];
        out[COPIES + i] = lin(names[1][i], -1., 1., 0., Number);
        out[COPIES * 2 + i] = choice(names[2][i], &["On", "Off", "Alone"]);
        i += 1;
    }
    out
}

kinds! {
    Input "Audio in" Io "The track's own sound"
        [] [AUDIO] [lin("Gain", -60., 24., 0., Db)];
    Note "Note" Io "Pitch, gate, velocity and a random value of the played note"
        [] [pitch("Pitch"), gate("Gate"), ctl("Velocity"), ctl("Random")]
        [lin("Transpose", -48., 48., 0., Semitones)];
    Oscillator "Oscillator" Oscillator "Sine, triangle, saw or pulse in one"
        [NOTE_PITCH, pitch("Bend"), phase("Phase"), LEVEL_IN, ctl("Width")]
        [AUDIO]
        [
            choice("Shape", &["Sine", "Triangle", "Saw", "Pulse"]),
            TUNE,
            FINE,
            lin("Width", 0.05, 0.95, 0.5, Percent),
            LEVEL
        ];
    Noise "Noise" Oscillator "White noise that can be darkened"
        [LEVEL_IN] [AUDIO] [LEVEL, lin("Darkness", 0., 1., 0., Percent)];
    // Unpatched, the phase follows the timeline.
    Lfo "LFO" Clock "Slow wave, free or in tempo"
        [gate("Reset"), pitch("Rate")]
        [ctl("Out")]
        [
            choice("Shape", &["Sine", "Triangle", "Saw", "Square", "Random"]),
            choice("Clock", SYNC),
            RATE,
            LENGTH,
            lin("Phase", 0., 1., 0., Percent),
            choice("Range", RANGE)
        ];
    Envelope "Envelope" Envelope "Attack, decay, sustain and release with natural falls"
        [NOTE_GATE] [ctl("Out")]
        [
            log("Attack", 0.1, 10000., 5., Ms),
            log("Decay", 1., 10000., 300., Ms),
            SUSTAIN,
            log("Release", 1., 10000., 200., Ms)
        ];
    Follower "Follower" Envelope "Loudness of a sound as a control signal"
        [AUDIO] [ctl("Out")]
        [
            log("Attack", 0.1, 1000., 5., Ms),
            log("Release", 1., 5000., 150., Ms),
            lin("Gain", -24., 48., 0., Db)
        ];
    Value "Value" Math "A steady value" [] [ctl("Out")] [lin("Value", -4., 4., 1., Number)];
    Filter "Filter" Filter "Clean low, band, high-pass or notch"
        [AUDIO, pitch("Cutoff"), ctl("Resonance")] [AUDIO]
        [
            choice("Mode", &["Low-pass", "Band-pass", "High-pass", "Notch"]),
            CUTOFF,
            log("Q", 0.5, 20., 0.707, Number),
            MIX
        ];
    Amp "Amplifier" Level "Multiplies by its gain input, open while that is free"
        [AUDIO, ctl("Gain").or(Normal::Fixed(1.))] [AUDIO] [lin("Level", 0., 2., 1., Percent)];
    Mixer "Mixer" Mix "Four inputs with levels"
        [audio("In 1"), audio("In 2"), audio("In 3"), audio("In 4")] [AUDIO]
        [
            lin("Level 1", 0., 2., 1., Percent),
            lin("Level 2", 0., 2., 1., Percent),
            lin("Level 3", 0., 2., 1., Percent),
            lin("Level 4", 0., 2., 1., Percent)
        ];
    Pan "Pan" Mix "Places a sound between left and right"
        [AUDIO, ctl("Pan")] [AUDIO]
        [lin("Pan", -1., 1., 0., Number), lin("Stereo", 0., 2., 1., Percent)];
    Drive "Drive" Shaper "Soft, hard or folding distortion"
        [AUDIO, ctl("Drive")] [AUDIO]
        [
            choice("Shape", &["Soft", "Hard", twice::WAVE_FOLD]),
            lin("Drive", 0., 36., 6., Db),
            lin("Output", -36., 12., 0., Db),
            MIX
        ];
    Delay "Delay" Delay "Echo up to two seconds. A loop may run through it"
        [AUDIO, pitch("Time")] [AUDIO]
        [
            choice("Clock", SYNC),
            log("Time", 0.1, 2000., 250., Ms),
            log("Length", 0.0625, 4., 0.75, Beats),
            lin("Feedback", 0., 0.98, 0.35, Percent),
            lin("Damping", 0., 1., 0.3, Percent),
            lin("Mix", 0., 1., 0.35, Percent)
        ];
    Reverb "Reverb" Delay "Room of eight feedback delays"
        [AUDIO] [AUDIO]
        [
            lin("Size", 0., 1., 0.6, Percent),
            lin("Damping", 0., 1., 0.4, Percent),
            lin("Mix", 0., 1., 0.3, Percent)
        ];
    Math "Math" Math "Five operations in one"
        [ctl("A"), ctl("B").or(Normal::Param(1))] [ctl("Out")]
        [choice("Do", &[twice::MATHS_ADD, "Subtract", "Multiply", "Lowest", "Highest"]), B];
    Slew "Slew" Envelope "Rounds off steps, up and down apart"
        [ctl("In")] [ctl("Out")]
        [log("Rise", 0.1, 5000., 50., Ms), log("Fall", 0.1, 5000., 50., Ms)];
    Quantize "Quantizer" Shaper "Rounds to equal steps, twelve of them for semitones"
        [ctl("In")] [ctl("Out")] [lin("Steps", 1., 48., 12., Whole)];
    Hold "Sample hold" Random "Keeps the input's value from each trigger on"
        [ctl("In"), NOTE_TRIGGER] [ctl("Out")] [];
    Compare "Compare" Logic "Open while A is above B"
        [ctl("A"), ctl("B").or(Normal::Param(0))] [gate("Gate")]
        [lin("B", -8., 8., 0.5, Number)];
    Output "Audio out" Io "What the track plays" [AUDIO] []
        [lin("Level", -60., 12., 0., Db), choice("Clipping", &["Off", "Hard", "Soft"])];

    // ------------------------------------------------------- oscillators
    Sine "Sine" Oscillator "Pure tone with phase and through-zero frequency modulation"
        [NOTE_PITCH, ctl("FM"), phase("Phase"), gate("Reset"), LEVEL_IN] [AUDIO]
        [TUNE, FINE, LEVEL, KEYS, LINES, DETUNE, SPREAD];
    Triangle "Triangle" Oscillator "Soft wave with odd harmonics"
        [NOTE_PITCH, ctl("FM"), phase("Phase"), gate("Reset"), LEVEL_IN] [AUDIO]
        [TUNE, FINE, LEVEL, KEYS, LINES, DETUNE, SPREAD];
    Saw "Saw" Oscillator "Bright wave with every harmonic"
        [NOTE_PITCH, ctl("FM"), phase("Phase"), gate("Reset"), LEVEL_IN] [AUDIO]
        [TUNE, FINE, LEVEL, KEYS, LINES, DETUNE, SPREAD];
    Pulse "Pulse" Oscillator "Square to narrow pulse, with width modulation"
        [NOTE_PITCH, ctl("FM"), phase("Phase"), gate("Reset"), LEVEL_IN, ctl("Width")] [AUDIO]
        [TUNE, FINE, LEVEL, KEYS, WIDTH, LINES, DETUNE, SPREAD];
    Wavetable "Wavetable" Oscillator "Moves through sixteen band-limited waves"
        [NOTE_PITCH, ctl("FM"), phase("Phase"), gate("Reset"), LEVEL_IN, ctl("Position")] [AUDIO]
        [
            TUNE,
            FINE,
            LEVEL,
            KEYS,
            choice("Table", TABLES),
            POSITION,
            LINES,
            DETUNE,
            SPREAD,
            BLEND,
            choice("Begins", &["At the start", "By chance", "Running on"]),
            lin("From", 0., 1., 0., Percent)
        ];
    Swarm "Swarm" Oscillator "Up to nine detuned saws across the stereo field"
        [NOTE_PITCH, ctl("Detune"), LEVEL_IN] [AUDIO]
        [
            TUNE,
            FINE,
            LEVEL,
            KEYS,
            lin("Saws", 1., 9., 7., Whole),
            lin("Detune", 0., 1., 0.25, Percent),
            lin("Spread", 0., 1., 0.7, Percent)
        ];
    PhaseSine "Phase sine" Oscillator "Sine read by a phase signal"
        [phase("Phase"), LEVEL_IN] [AUDIO] [LEVEL];
    PhaseSaw "Phase saw" Oscillator "Band-limited saw read by a phase signal"
        [phase("Phase"), LEVEL_IN] [AUDIO] [LEVEL];
    PhasePulse "Phase pulse" Oscillator "Band-limited pulse read by a phase signal"
        [phase("Phase"), LEVEL_IN, ctl("Width")] [AUDIO] [LEVEL, WIDTH];
    PhaseTable "Phase table" Oscillator "Wavetable read by a phase signal"
        [phase("Phase"), LEVEL_IN, ctl("Position")] [AUDIO]
        [LEVEL, choice("Table", TABLES), POSITION, BLEND];
    Sub "Sub" Oscillator "One to three octaves below the note"
        [NOTE_PITCH, LEVEL_IN] [AUDIO]
        [
            choice("Shape", &["Sine", "Triangle", "Square"]),
            lin("Down", 1., 3., 1., Whole),
            LEVEL,
            KEYS,
            choice("More shapes", &["Off", "Saw", "Narrow", "Round"])
        ];
    Colour "Noise colour" Oscillator "White, pink, brown, blue or violet noise"
        [LEVEL_IN] [AUDIO]
        [
            choice("Colour", &["White", "Pink", "Brown", "Blue", "Violet"]),
            LEVEL,
            choice("Sides", &["Stereo", "Mono"])
        ];
    Sample "Sample" Oscillator "Plays a recording kept in the patch"
        [NOTE_GATE, NOTE_PITCH, ctl("Start"), LEVEL_IN] [AUDIO, gate("End")]
        [
            lin("Root key", 0., 127., 60., Whole),
            TUNE,
            FINE,
            lin("Start", 0., 1., 0., Percent),
            lin("End", 0., 1., 1., Percent),
            choice("Loop", &["Off", "Forward", "Ping-pong"]),
            LEVEL,
            KEYS,
            choice("Gated", OFF_ON),
            lin("Loop from", 0., 1., 0., Percent),
            lin("Crossfade", 0., 0.5, 0., Percent)
        ];

    // ------------------------------------------------------------- phase
    Phasor "Phasor" Phase "Rising phase at the pitch of the note"
        [NOTE_PITCH, ctl("FM"), gate("Reset")] [phase("Phase")] [TUNE, FINE, KEYS];
    Bend "Bend" Phase "Moves the middle of the cycle, for brighter or duller waves"
        [phase("Phase"), ctl("Bend")] [phase("Phase")] [lin("Bend", -1., 1., 0.5, Number)];
    Pinch "Pinch" Phase "Squeezes both halves towards the middle or the ends"
        [phase("Phase"), ctl("Pinch")] [phase("Phase")] [lin("Pinch", -1., 1., 0.5, Number)];
    Wrap MATHS_WRAP Phase "Keeps only the fraction, 0 to 1"
        [ctl("In")] [phase("Phase")] [];
    Reverse "Reverse" Phase "Runs a phase backwards" [phase("Phase")] [phase("Phase")] [];
    PhaseScale "Phase scale" Phase "Several cycles for each one coming in, hard-synced"
        [phase("Phase"), ctl("Scale")] [phase("Phase")] [lin(MATHS_SCALE, 0., 32., 2., Number)];
    PhaseShift "Phase shift" Phase "Starts the cycle somewhere else"
        [phase("Phase"), ctl("Shift")] [phase("Phase")] [lin("Shift", 0., 1., 0.25, Percent)];
    PhaseReset "Phase reset" Phase "Starts the cycle over on a trigger"
        [phase("Phase"), gate("Reset")] [phase("Phase")] [];
    Formant "Formant" Phase "Runs faster than the note, then waits. Window fades each cycle"
        [phase("Phase"), pitch("Ratio")] [phase("Phase"), ctl("Window")]
        [log("Ratio", 1., 16., 2., Number)];

    // --------------------------------------------------------- envelopes
    Ad "AD envelope" Envelope "Attack and decay from each trigger, once or in a loop"
        [NOTE_GATE] [ctl("Out"), gate("End"), ctl("Bias")]
        [ATTACK, DECAY, CURVE, choice("Repeat", OFF_ON), MODEL, BIAS];
    Ar "AR envelope" Envelope "Rises while the gate is open, falls after it"
        [NOTE_GATE] [ctl("Out"), gate("End"), ctl("Bias")] [ATTACK, RELEASE, CURVE, MODEL, BIAS];
    Adsr "ADSR" Envelope "Attack, decay, sustain and release of exact length"
        [NOTE_GATE] [ctl("Out"), gate("End"), ctl("Bias")]
        [ATTACK, DECAY, SUSTAIN, RELEASE, CURVE, MODEL, BIAS];
    Ahdsr "AHDSR" Envelope "ADSR with a hold time and two curves"
        [NOTE_GATE] [ctl("Out"), gate("End"), ctl("Bias")]
        [
            ATTACK,
            log("Hold", 0.1, 10000., 20., Ms),
            DECAY,
            SUSTAIN,
            RELEASE,
            lin("Rise curve", -1., 1., 0., Number),
            lin("Fall curve", -1., 1., 0.5, Number),
            MODEL,
            BIAS
        ];
    Pluck "Pluck" Envelope "Struck at full level, rings out, damped on release"
        [NOTE_GATE, ctl("Velocity").or(Normal::Fixed(1.))] [ctl("Out")]
        [log("Decay", 5., 20000., 800., Ms), log("Damping", 1., 5000., 80., Ms)];
    Lag "Lag" Envelope "Follows its input with a delay, for smooth controls"
        [ctl("In")] [ctl("Out")] [log("Time", 0.1, 10000., 20., Ms)];
    Slope "Slope" Envelope "Straight ramps of so many milliseconds for each 1.0"
        [ctl("In")] [ctl("Out")]
        [log("Rise", 0.1, 10000., 50., Ms), log("Fall", 0.1, 10000., 50., Ms)];

    // ------------------------------------------------------------ clocks
    Clock "Clock" Clock "Steady gates, free or in tempo, with swing"
        [gate("Reset"), pitch("Rate")] [gate("Gate"), phase("Phase")]
        [
            choice("Clock", &["Tempo", "Free"]),
            log("Rate", 0.01, 1000., 4., Hz),
            log("Length", 0.0625, 64., 0.25, Beats),
            lin("Width", 0.02, 0.98, 0.5, Percent),
            lin("Swing", 0., 0.75, 0., Percent)
        ];
    Divide "Clock divide" Clock "Lets every Nth pulse through"
        [gate("Clock"), gate("Reset")] [gate("Gate")] [lin("By", 1., 64., 2., Whole)];
    Times "Clock times" Clock "N even pulses for each one coming in"
        [gate("Clock")] [gate("Gate"), phase("Phase")] [lin("Times", 1., 16., 2., Whole)];
    BeatPhase "Beat phase" Clock "Position within so many beats of the song"
        [] [phase("Phase"), gate("Gate")]
        [log("Length", 0.0625, 64., 1., Beats), lin("Offset", 0., 1., 0., Percent)];
    BarPhase "Bar phase" Clock "Position within so many bars of the song"
        [] [phase("Phase"), gate("Gate")]
        [lin("Bars", 1., 32., 1., Whole), lin("Offset", 0., 1., 0., Percent)];
    Transport "Transport" Clock "Playing, beats modulo 256, a pulse at the start and beats a second"
        [] [gate("Playing"), ctl("Position"), gate("Start"), ctl("Tempo")] [];

    // ------------------------------------------------------------ random
    Dice "Dice" Random "A new random value for every note or trigger"
        [NOTE_TRIGGER] [ctl("Out")]
        [
            lin("Low", -8., 8., 0., Number),
            lin("High", -8., 8., 1., Number),
            lin("Sides", 0., 64., 0., Whole)
        ];
    Drift "Random drift" Random "Wanders between random values, free or in tempo"
        [pitch("Rate")] [ctl("Out")]
        [
            choice("Clock", SYNC),
            RATE,
            LENGTH,
            lin("Smooth", 0., 1., 1., Percent),
            choice("Range", RANGE)
        ];
    Chance "Chance" Random "Lets a gate through with some probability, else the other way"
        [NOTE_GATE, ctl("Chance")] [gate("Gate"), gate("Else")]
        [lin("Chance", 0., 1., 0.5, Percent)];

    // ----------------------------------------------------------- filters
    Svf "Multi filter" Filter "Low, band, high and notch at once, up to 24 dB an octave"
        [AUDIO, pitch("Cutoff"), ctl("Resonance")]
        [audio("Low"), audio("Band"), audio("High"), audio("Notch")]
        [CUTOFF, RESONANCE, choice("Slope", &["12 dB", "24 dB"])];
    Ladder "Ladder" Filter "Warm four-stage filter that sings at full resonance"
        [AUDIO, pitch("Cutoff"), ctl("Resonance")] [AUDIO]
        [
            CUTOFF,
            RESONANCE,
            lin("Drive", 0., 36., 0., Db),
            choice("Mode", &["Low 24 dB", "Low 12 dB", "Band 12 dB", "High 24 dB"])
        ];
    Comb "Comb" Filter "Tuned echo. High feedback makes a string"
        [AUDIO, NOTE_PITCH, ctl("Feedback")] [AUDIO]
        [
            TUNE,
            FINE,
            lin("Feedback", -0.999, 0.999, 0.9, Number),
            lin("Damping", 0., 1., 0.2, Percent),
            MIX,
            KEYS
        ];
    AllPass "All-pass" Filter "Turns phase only. Mixed with the input it is a phaser"
        [AUDIO, pitch("Centre")] [AUDIO]
        [
            log("Centre", 20., 20000., 800., Hz),
            lin("Stages", 1., 12., 4., Whole),
            lin("Feedback", -0.95, 0.95, 0., Number),
            lin("Mix", 0., 1., 0.5, Percent)
        ];
    OnePole "One-pole" Filter "Gentle low and high-pass, 6 dB an octave"
        [AUDIO, pitch("Cutoff")] [audio("Low"), audio("High")] [CUTOFF];
    Vowel "Vowel" Filter "Speaks A, E, I, O and U"
        [AUDIO, ctl("Vowel"), pitch("Shift")] [AUDIO]
        [
            lin("Vowel", 0., 4., 0., Number),
            lin("Shift", -24., 24., 0., Semitones),
            lin("Sharpness", 0., 1., 0.5, Percent),
            choice("Voice", &["Tenor", "Soprano", "Alto", "High tenor", "Bass"]),
            choice("Wiring", &["Side by side", "In a row", "Turned"]),
            choice("From vowel", &super::run::spoken::FROM),
            choice("From speaker", &super::run::spoken::SPEAKERS),
            choice("To vowel", &super::run::spoken::NAMES),
            choice("To speaker", &super::run::spoken::SPEAKERS),
            lin("Morph", 0., 1., 0., Percent)
        ];
    DcBlock "DC block" Filter "Takes away a steady offset" [AUDIO] [AUDIO] [];

    // ----------------------------------------------------------- shapers
    Shape "Saturator" Shaper "Five drive curves with bias"
        [AUDIO, ctl("Drive"), ctl("Bias")] [AUDIO]
        [
            choice("Curve", &["Tanh", "Soft", "Tube", "Arctan", "Diode"]),
            lin("Drive", 0., 48., 12., Db),
            lin("Bias", -1., 1., 0., Number),
            lin("Output", -36., 12., 0., Db),
            MIX
        ];
    Fold "Wavefolder" Shaper "Folds peaks back for metallic harmonics"
        [AUDIO, ctl("Folds"), ctl("Bias")] [AUDIO]
        [log("Folds", 0.25, 16., 2., Number), lin("Bias", -1., 1., 0., Number), MIX];
    Rectify "Rectifier" Shaper "Half or full wave"
        [AUDIO] [AUDIO] [choice("Mode", &["Full", "Upper half", "Lower half"])];
    Crush "Crusher" Shaper "Fewer bits and a lower sample rate"
        [AUDIO, ctl("Bits"), pitch("Rate")] [AUDIO]
        [
            lin("Bits", 1., 16., 8., Number),
            log("Rate", 100., ENGINE, ENGINE, Hz),
            MIX
        ];
    Harmonics "Harmonics" Shaper "Adds chosen harmonics to a full-level sine"
        [AUDIO] [AUDIO]
        [
            lin("1st", -1., 1., 1., Number),
            lin("2nd", -1., 1., 0.3, Number),
            lin("3rd", -1., 1., 0., Number),
            lin("4th", -1., 1., 0., Number),
            lin("5th", -1., 1., 0., Number),
            lin("6th", -1., 1., 0., Number),
            lin("7th", -1., 1., 0., Number),
            lin("8th", -1., 1., 0., Number)
        ];
    Clip "Clip" Shaper "Nothing passes above the ceiling"
        [AUDIO, ctl("Ceiling")] [AUDIO]
        [lin("Ceiling", 0.01, 4., 1., Number), lin("Knee", 0., 1., 0., Percent)];

    // ------------------------------------------------------------ delays
    ShortDelay "Short delay" Delay "Up to 150 ms for each voice, for chorus and flanging"
        [AUDIO, ctl("Time")] [AUDIO]
        [
            log("Time", 0.05, 100., 10., Ms),
            lin("Depth", 0., 50., 2., Ms),
            lin("Feedback", -0.98, 0.98, 0., Number),
            MIX
        ];
    LongDelay "Long delay" Delay "Echo up to 30 seconds, free or in tempo"
        [AUDIO, pitch("Time")] [AUDIO]
        [
            choice("Clock", SYNC),
            log("Time", 1., 30000., 500., Ms),
            log("Length", 0.0625, 64., 1., Beats),
            lin("Feedback", 0., 0.99, 0.4, Percent),
            lin("Damping", 0., 1., 0.2, Percent),
            choice("Style", &["Stereo", "Ping-pong"]),
            lin("Mix", 0., 1., 0.4, Percent)
        ];
    Diffuser "Diffuser" Delay "All-pass delay, a building block for reverbs"
        [AUDIO, pitch("Time")] [AUDIO]
        [log("Time", 0.1, 200., 20., Ms), lin("Gain", -0.95, 0.95, 0.6, Number)];
    Send "Loop in" Delay "Feeds the Loop out of the same number"
        [AUDIO] [] [LOOP];
    Return "Loop out" Delay "What went into Loop in, one sample later"
        [] [AUDIO] [LOOP];

    // ------------------------------------------------------------ mixing
    Mixer2 "Mixer 2" Mix "Two inputs with levels"
        [audio("In 1"), audio("In 2")] [AUDIO]
        [lin("Level 1", 0., 2., 1., Percent), lin("Level 2", 0., 2., 1., Percent)];
    Mixer8 "Mixer 8" Mix "Eight inputs with levels"
        [
            audio("In 1"),
            audio("In 2"),
            audio("In 3"),
            audio("In 4"),
            audio("In 5"),
            audio("In 6"),
            audio("In 7"),
            audio("In 8")
        ]
        [AUDIO]
        [
            lin("Level 1", 0., 2., 1., Percent),
            lin("Level 2", 0., 2., 1., Percent),
            lin("Level 3", 0., 2., 1., Percent),
            lin("Level 4", 0., 2., 1., Percent),
            lin("Level 5", 0., 2., 1., Percent),
            lin("Level 6", 0., 2., 1., Percent),
            lin("Level 7", 0., 2., 1., Percent),
            lin("Level 8", 0., 2., 1., Percent)
        ];
    Merge "Merge" Mix "Adds six signals"
        [ctl("In 1"), ctl("In 2"), ctl("In 3"), ctl("In 4"), ctl("In 5"), ctl("In 6")]
        [ctl("Out")] [];
    Blend "Blend" Mix "Crossfades from A to B"
        [audio("A"), audio("B"), ctl("Blend")] [AUDIO]
        [
            lin("Blend", 0., 1., 0.5, Percent),
            choice("Law", &["Linear", "Equal power"])
        ];
    Split "Split L/R" Mix "Left and right as two signals"
        [AUDIO] [audio("Left"), audio("Right")] [];
    Join "Join L/R" Mix "Two signals as left and right"
        [audio("Left"), audio("Right")] [AUDIO] [];
    MidSide "To mid/side" Mix "Middle and sides as two signals"
        [AUDIO] [audio("Mid"), audio("Side")] [];
    FromMidSide "To stereo" Mix "Middle and sides back to stereo"
        [audio("Mid"), audio("Side")] [AUDIO] [];
    Select "Select" Mix "One of eight inputs, by number"
        [
            ctl("In 1"),
            ctl("In 2"),
            ctl("In 3"),
            ctl("In 4"),
            ctl("In 5"),
            ctl("In 6"),
            ctl("In 7"),
            ctl("In 8"),
            ctl("Number")
        ]
        [ctl("Out")]
        [lin("Number", 1., 8., 1., Whole)];
    Route "Switch" Mix "To one of eight outputs, by number"
        [ctl("In"), ctl("Number")]
        [
            ctl("Out 1"),
            ctl("Out 2"),
            ctl("Out 3"),
            ctl("Out 4"),
            ctl("Out 5"),
            ctl("Out 6"),
            ctl("Out 7"),
            ctl("Out 8")
        ]
        [lin("Number", 1., 8., 1., Whole)];
    Width "Width" Mix "From mono to twice as wide"
        [AUDIO, ctl("Width")] [AUDIO] [lin("Width", 0., 2., 1., Percent)];

    // ------------------------------------------------------------- level
    Gain "Gain" Level "Louder or softer in decibels"
        [AUDIO] [AUDIO] [lin("Gain", -60., 36., 0., Db)];
    Attenuverter "Attenuverter" Level "Scales and flips a control signal"
        [ctl("In"), ctl("Amount")] [ctl("Out")] [lin("Amount", -2., 2., 1., Number)];
    Bias "Bias" Level "Moves a signal up or down"
        [ctl("In"), ctl("Offset")] [ctl("Out")] [lin("Offset", -4., 4., 0., Number)];
    Vca "VCA" Level "Closed until its level input opens it"
        [AUDIO, ctl("Level")] [AUDIO]
        [
            lin("Level", 0., 2., 0., Percent),
            choice("Response", &["Linear", "Exponential"])
        ];
    Ring "Ring mod" Level "Multiplies A by B. Half depth is tremolo"
        [audio("A"), audio("B")] [AUDIO] [lin("Depth", 0., 1., 1., Percent)];
    TrackHold "Track hold" Level "Follows while the gate is open, then keeps the value"
        [ctl("In"), NOTE_GATE] [ctl("Out")] [];
    Velocity "Velocity" Level "How hard the note was played, between two values"
        [] [ctl("Out")]
        [
            lin("Low", 0., 1., 0., Percent),
            lin("High", 0., 1., 1., Percent),
            lin("Curve", -1., 1., 0., Number)
        ];
    Meter LEVEL_METER Display "Shows a level and passes it on" [AUDIO] [AUDIO] [];
    Scope "Scope" Display "Draws a signal and passes it on" [ctl("In")] [ctl("Out")] [];

    // ------------------------------------------------------------- pitch
    PitchIn "Pitch in" Pitch "Pitch of the note with glide" [] [pitch("Pitch")] [];
    Transpose "Transpose" Pitch "Moves a pitch by semitones and cents"
        [NOTE_PITCH, pitch("Octaves")] [pitch("Pitch")]
        [lin("Semitones", -48., 48., 12., Semitones), lin("Cents", -100., 100., 0., Cents)];
    Scale "Scale" Pitch "Moves a pitch to the nearest note of a scale"
        [NOTE_PITCH] [pitch("Pitch")]
        [choice("Root", ROOTS), choice("Scale", &SCALES)];
    Ratio "Ratio" Pitch "A harmonic of the pitch, or a fraction of one"
        [NOTE_PITCH] [pitch("Pitch")]
        [lin("Times", 1., 64., 2., Whole), lin("Over", 1., 64., 1., Whole)];
    Octave "Octave" Pitch "Moves a pitch by octaves"
        [NOTE_PITCH, ctl("Octaves")] [pitch("Pitch")] [lin("Octaves", -5., 5., -1., Whole)];
    Glide "Glide" Pitch "Slides from pitch to pitch"
        [NOTE_PITCH] [pitch("Pitch")]
        [log("Time", 1., 10000., 80., Ms), choice("Shape", &["Smooth", "Straight"])];
    KeyTrack "Key track" Pitch "Distance from a centre key, scaled"
        [NOTE_PITCH] [ctl("Out")]
        [lin("Centre", 0., 127., 60., Whole), lin("Amount", -2., 2., 1., Number)];
    VoiceInfo "Voice" Pitch "Number of the voice, its place in the stack and a random value"
        [] [ctl("Number"), ctl("Stack"), ctl("Random"), ctl("Copy"), ctl("Copies")] [];

    // ------------------------------------------------------------- maths
    Constant "Constant" Math "A steady value over a wide range"
        [] [ctl("Out")] [lin("Value", -128., 128., 1., Number)];
    Add MATHS_ADD Math "A + B" [ctl("A"), ctl("B").or(Normal::Param(0))] [ctl("Out")] [B];
    Subtract "Subtract" Math "A - B" [ctl("A"), ctl("B").or(Normal::Param(0))] [ctl("Out")] [B];
    Multiply "Multiply" Math "A x B"
        [ctl("A"), ctl("B").or(Normal::Param(0))] [ctl("Out")] [B_ONE];
    Quotient "Divide" Math "A / B, and 0 where B is 0"
        [ctl("A"), ctl("B").or(Normal::Param(0))] [ctl("Out")] [B_ONE];
    Minimum "Minimum" Math "The lower of A and B"
        [ctl("A"), ctl("B").or(Normal::Param(0))] [ctl("Out")] [B];
    Maximum "Maximum" Math "The higher of A and B"
        [ctl("A"), ctl("B").or(Normal::Param(0))] [ctl("Out")] [B];
    Absolute "Absolute" Math "Distance from 0" [ctl("In")] [ctl("Out")] [];
    Negate "Negate" Math "Changes the sign" [ctl("In")] [ctl("Out")] [];
    Power MATHS_POWER Math "A to the power of B, keeping the sign of A"
        [ctl("A"), ctl("B").or(Normal::Param(0))] [ctl("Out")] [lin("B", 0., 8., 2., Number)];
    Exponent "Exponent" Math "2 to the power of the input"
        [ctl("In")] [ctl("Out")] [];
    Logarithm "Logarithm" Math "Which power of 2 the input is"
        [ctl("In")] [ctl("Out")] [];
    SineOf "Sine of" Math "Sine, one cycle for each 1.0" [ctl("In")] [ctl("Out")] [];
    TanhOf "Tanh of" Math "Smooth limit at -1 and 1" [ctl("In")] [ctl("Out")] [];
    Round "Round" Math "To whole steps, nearest, down, up or towards 0"
        [ctl("In")] [ctl("Out")]
        [
            choice("To", &["Nearest", "Down", "Up", "Towards 0"]),
            log("Step", 0.01, 8., 1., Number)
        ];
    Modulo "Modulo" Math "Remainder of A / B, never negative"
        [ctl("A"), ctl("B").or(Normal::Param(0))] [ctl("Out")] [B_ONE];
    Lerp "Between" Math "From A at 0 to B at 1, and on beyond"
        [ctl("A"), ctl("B"), ctl("At")] [ctl("Out")] [lin("At", -1., 2., 0., Number)];
    Relation "Relation" Math "Open while A and B relate as chosen"
        [ctl("A"), ctl("B").or(Normal::Param(1))] [gate("Gate")]
        [choice("Is", RELATIONS), B];
    Clamp "Clamp" Math "Stays between two limits"
        [ctl("In")] [ctl("Out")]
        [lin("Low", -8., 8., 0., Number), lin("High", -8., 8., 1., Number)];
    MapRange "Map range" Math "Stretches one range onto another"
        [ctl("In")] [ctl("Out")]
        [
            lin("From low", -8., 8., -1., Number),
            lin("From high", -8., 8., 1., Number),
            lin("To low", -8., 8., 0., Number),
            lin("To high", -8., 8., 1., Number),
            choice("Limit", OFF_ON)
        ];

    // ------------------------------------------------------------- logic
    And "And" Logic "Open while both are" [gate("A"), gate("B")] [gate("Gate")] [];
    Or "Or" Logic "Open while either is" [gate("A"), gate("B")] [gate("Gate")] [];
    Xor "Xor" Logic "Open while only one is" [gate("A"), gate("B")] [gate("Gate")] [];
    Not "Not" Logic "Open while the input is closed" [gate("In")] [gate("Gate")] [];
    Latch "Latch" Logic "Opened by Set, closed by Reset"
        [gate("Set"), gate("Reset")] [gate("Gate")] [];
    FlipFlop "Flip-flop" Logic "Changes over with each trigger"
        [gate("Trigger"), gate("Reset")] [gate("Gate"), gate("Inverse")] [];
    Counter "Counter" Logic "Counts triggers from 0 and starts over"
        [gate("Clock"), gate("Reset")] [ctl("Count"), phase("Phase"), gate("Carry")]
        [lin("Length", 1., 64., 8., Whole)];
    Trigger "Trigger" Logic "Short pulse where the gate opens"
        [gate("Gate")] [gate("Trigger")] [log("Length", 0.02, 100., 1., Ms)];
    GateLength "Gate length" Logic "Holds each trigger open for a set time"
        [gate("Trigger")] [gate("Gate")] [log("Length", 0.1, 20000., 100., Ms)];
    Schmitt "Comparator" Logic "Opens above High and stays open down to Low"
        [ctl("In")] [gate("Gate")]
        [lin("High", -4., 4., 0.6, Number), lin("Low", -4., 4., 0.4, Number)];

    // --------------------------------------------------------- sequences
    // Unpatched, all of them follow the song in steps of the Step setting.
    Steps "Steps" Sequence "Up to 32 values, played in tempo or by a phase"
        [phase("Phase")] [ctl("Out")]
        steps(lin("Smooth", 0., 1., 0., Percent), lin("", -1., 1., 0., Number));
    GateSteps "Gate steps" Sequence "Pattern of gates, with ties"
        [phase("Phase")] [gate("Gate"), phase("Phase")]
        steps(lin("Width", 0.02, 0.98, 0.5, Percent), choice("", &["Off", "On", "Tie"]));
    PitchSteps "Pitch steps" Sequence "Melody in semitones"
        [phase("Phase")] [pitch("Pitch")]
        steps(log("Glide", 0.1, 1000., 0.1, Ms), lin("", -24., 24., 0., Semitones));
    ChanceSteps "Chance steps" Sequence "Pattern in which every gate has its own probability"
        [phase("Phase")] [gate("Gate"), gate("Else")]
        steps(lin("Width", 0.02, 0.98, 0.5, Percent), lin("", 0., 1., 0., Percent));
    Array "Array" Sequence "Drawn curve or lookup table, read by a phase"
        [phase("Phase")] [ctl("Out")]
        steps(choice("Join", &["Steps", "Lines", "Smooth"]), lin("", -1., 1., 0., Number));

    // -------------------------------------------------------- in and out
    GateIn "Gate in" Io "Gate of the note and a pulse at its start"
        [] [gate("Gate"), gate("Trigger")] [];
    Expression "Expression" Io "Pitch, pressure, timbre and pan of each note as it sounds"
        []
        [
            pitch("Pitch"), ctl("Pressure"), ctl("Timbre"), ctl("Pan"), ctl("Level"), ctl("Touch")
        ]
        [];
    Release "Release" Io "Release velocity and a pulse as the key comes up"
        [] [ctl("Velocity"), gate("Trigger")] [];
    Sides "Audio in L/R" Io "The track's own sound, left and right apart"
        [] [audio("Left"), audio("Right")] [lin("Gain", -60., 24., 0., Db)];
    Sidechain "Sidechain in" Io "Another track's sound, one block late"
        [] [AUDIO] [lin("Track", 0., 65535., 0., Whole), lin("Gain", -60., 24., 0., Db)];
    Macro "Macro" Io "A knob on the front of the patch"
        [] [ctl("Out")]
        [
            lin("Value", 0., 1., 0.5, Percent),
            choice("Range", &["Positive", "Both ways"]),
            log("Smooth", 0.1, 1000., 10., Ms)
        ];

    // -------------------------------------------- oscillators, second part
    Trio "Wave blend" Oscillator "Pulse, saw and triangle in step, each with its level, and drift"
        [NOTE_PITCH, ctl("FM"), phase("Phase"), gate("Reset"), LEVEL_IN, ctl("Width")] [AUDIO]
        [
            TUNE,
            FINE,
            LEVEL,
            KEYS,
            WIDTH,
            lin("Pulse", 0., 1., 0.5, Percent),
            lin("Saw", 0., 1., 0.5, Percent),
            lin("Triangle", 0., 1., 0., Percent),
            lin("Drift", 0., 1., 0.1, Percent),
            LINES,
            DETUNE,
            SPREAD
        ];
    Duo "Cross pair" Oscillator "Two oscillators that sync, bend and multiply each other"
        [NOTE_PITCH, ctl("Cross FM"), ctl("Cross width"), pitch("B pitch"), LEVEL_IN] [AUDIO]
        [
            TUNE,
            FINE,
            LEVEL,
            KEYS,
            choice("A shape", &["Sine", "Triangle", "Saw", "Pulse"]),
            choice("B shape", &["Sine", "Triangle", "Saw", "Pulse"]),
            lin("B offset", -48., 48., 0., Semitones),
            choice("Sync", OFF_ON),
            lin("A bends B", 0., 4., 0., Number),
            lin("B widens A", 0., 1., 0., Percent),
            lin("A level", 0., 1., 0.5, Percent),
            lin("B level", 0., 1., 0.5, Percent),
            lin("A x B", 0., 1., 0., Percent)
        ];
    PhaseWarp "Warped sine" Oscillator "Sine read at an uneven pace, from pure to bright"
        [NOTE_PITCH, ctl("FM"), phase("Phase"), gate("Reset"), LEVEL_IN, ctl("Warp")] [AUDIO]
        [
            TUNE,
            FINE,
            LEVEL,
            KEYS,
            choice("Way", &["Saw", "Square", "Pulse", "Double", "Peak", "Stairs"]),
            lin("Warp", 0., 1., 0.5, Percent),
            LINES,
            DETUNE,
            SPREAD
        ];
    DrawnWave "Drawn wave" Oscillator "One cycle drawn with up to 64 points"
        [NOTE_PITCH, ctl("FM"), phase("Phase"), gate("Reset"), LEVEL_IN] [AUDIO]
        drawn::<4, { 4 + DRAWN }>(
            [TUNE, FINE, LEVEL, KEYS],
            &[[0., 0., 0.4], [0.2, 1., 0.], [0.5, -0.3, 0.], [0.7, 0.3, -0.5], [1., 0., 0.]]
        );
    TableScan "Table scan" Oscillator "Wavetable made of a recording, cut into cycles"
        [NOTE_PITCH, ctl("FM"), phase("Phase"), gate("Reset"), LEVEL_IN, ctl("Position")] [AUDIO]
        [
            TUNE,
            FINE,
            LEVEL,
            KEYS,
            choice("Cycle", &["256", "512", "1024", "2048"]),
            POSITION
        ];
    Burst "Noise burst" Oscillator "A short hit to excite combs and filters"
        [NOTE_TRIGGER, LEVEL_IN] [AUDIO]
        [
            choice("Kind", &["Noise", "Click", "Chirp"]),
            log("Length", 0.05, 500., 8., Ms),
            lin("Darkness", 0., 1., 0.2, Percent),
            lin("Fade", 0., 1., 1., Percent),
            LEVEL
        ];
    PhaseTri "Phase tri" Oscillator "Triangle read by a phase signal"
        [phase("Phase"), LEVEL_IN] [AUDIO] [LEVEL];
    PhaseWindow "Phase window" Oscillator "Fades in and out once a cycle, to shape grains"
        [phase("Phase"), LEVEL_IN] [ctl("Window")]
        [
            LEVEL,
            choice("Shape", &["Cosine", "Triangle", "Flat top", "Bell"]),
            lin("Edge", 0.02, 1., 0.5, Percent)
        ];

    // -------------------------------------------------- phase, second part
    StepRange "Step range" Phase "Leads a sequence through some of its steps, with the song"
        [ctl("Offset")] [phase("Phase"), gate("Gate")]
        [
            lin("Steps", 1., 64., 16., Whole),
            lin("Length", 1., 64., 8., Whole),
            lin("Offset", 0., 63., 0., Whole),
            log("Step", 0.0625, 16., 0.25, Beats)
        ];
    PhaseCurve "Phase curve" Phase "Hurries at the start of the cycle or at its end"
        [phase("Phase"), ctl("Curve")] [phase("Phase")] [lin("Curve", -1., 1., 0.5, Number)];
    PhaseRate "Phase rate" Phase "Runs faster or slower in step, over several cycles"
        [phase("Phase"), gate("Reset")] [phase("Phase")]
        [lin("Times", 1., 32., 1., Whole), lin("Over", 1., 32., 2., Whole)];
    PhaseFocus "Phase focus" Phase "Zooms in on the middle of the cycle and waits on both sides"
        [phase("Phase"), ctl("Zoom")] [phase("Phase")] [log("Zoom", 1., 32., 2., Number)];
    PhaseLag "Phase lag" Phase "Follows a phase the shorter way round, with a delay"
        [phase("Phase")] [phase("Phase")] [log("Time", 0.1, 10000., 20., Ms)];
    PhaseMirror "Phase mirror" Phase "Scales a phase and folds it back at both ends"
        [phase("Phase"), ctl("Scale")] [phase("Phase")] [lin(MATHS_SCALE, 0., 32., 2., Number)];
    PhaseWave "Phase wave" Phase "Bends a phase by a sine that runs along with it"
        [phase("Phase"), ctl("Depth")] [phase("Phase")]
        [
            lin("Depth", 0., 1., 0.1, Percent),
            lin("Times", 1., 16., 1., Whole),
            lin("Shift", 0., 1., 0., Percent)
        ];
    PhaseSplit "Phase split" Phase "Each part of the cycle runs an output of its own"
        [phase("Phase")]
        [
            phase("Part 1"),
            phase("Part 2"),
            phase("Part 3"),
            phase("Part 4"),
            phase("Part 5"),
            phase("Part 6"),
            phase("Part 7"),
            phase("Part 8")
        ]
        [lin("Parts", 1., 8., 4., Whole), choice("After it", &["Zero", "Stay"])];

    // ---------------------------------------------- sequences, second part
    AccentSteps "Accent steps" Sequence "Pattern of plain and accented hits on two outputs"
        [phase("Phase")] [gate("Plain"), gate("Accent"), phase("Phase")]
        steps(lin("Width", 0.02, 0.98, 0.5, Percent), choice("", &["Off", "Plain", "Accent"]));
    DrawnPhase "Drawn curve" Sequence "Curve of up to 64 points, read by a phase or the song"
        [phase("Phase")] [ctl("Out")]
        drawn::<2, { 2 + DRAWN }>(
            [LENGTH, choice("Range", RANGE)],
            &[[0., 0., 0.], [0.25, 1., 0.5], [0.6, 0.2, 0.], [1., 0., 0.]]
        );
    Pulses "Even pulses" Sequence "So many gates in each cycle, evenly spaced"
        [phase("Phase"), ctl("Count")] [gate("Gate"), phase("Phase")]
        [
            lin("Count", 1., 64., 4., Whole),
            lin("Width", 0.02, 0.98, 0.5, Percent),
            LENGTH
        ];
    Spread "Spread hits" Sequence "Shares some hits out over the steps as evenly as they go"
        [phase("Phase"), ctl("Hits")] [gate("Gate"), gate("Rest"), phase("Phase")]
        [
            lin("Steps", 1., 32., 16., Whole),
            lin("Hits", 0., 32., 5., Whole),
            lin("Rotate", 0., 31., 0., Whole),
            log("Step", 0.0625, 16., 0.25, Beats),
            lin("Width", 0.02, 0.98, 0.5, Percent)
        ];
    TableWrite "Table write" Sequence "Lookup table that a signal writes while another phase reads"
        [phase("Read"), phase("Write"), ctl("In"), gate("Record").or(Normal::Fixed(1.))]
        [ctl("Out")]
        [
            choice("Size", &["16", "32", "64", "128", "256", "512", "1024", "2048", "4096"]),
            choice("Join", &["Steps", "Lines"])
        ];

    // ------------------------------------ slow waves and drawn envelopes
    DrawnLfo "Drawn LFO" Clock "Slow wave drawn with up to 64 points"
        [gate("Reset"), pitch("Rate"), phase("Phase")] [ctl("Out")]
        drawn::<6, { 6 + DRAWN }>(
            [
                choice("Clock", SYNC),
                RATE,
                LENGTH,
                lin("Phase", 0., 1., 0., Percent),
                choice("Range", RANGE),
                log("Smooth", 0.1, 1000., 0.1, Ms)
            ],
            &[[0., -1., 0.], [0.3, 1., 0.4], [0.5, 0.2, 0.], [1., -1., 0.]]
        );
    TableLfo "Table LFO" Clock "Slow wave out of a wavetable, with a position to move"
        [gate("Reset"), pitch("Rate"), ctl("Position")] [ctl("Out")]
        [
            choice("Clock", SYNC),
            RATE,
            LENGTH,
            lin("Phase", 0., 1., 0., Percent),
            choice("Range", RANGE),
            choice("Table", TABLES),
            POSITION,
            BLEND
        ];
    DrawnEnv "Drawn env" Envelope "Envelope of up to 64 points that can hold or loop"
        [NOTE_GATE] [ctl("Out"), gate("End")]
        drawn::<6, { 6 + DRAWN_ENV }>(
            [
                choice("Clock", &["Time", "Tempo"]),
                log("Length", 1., 60000., 1000., Ms),
                log("Beats", 0.0625, 64., 4., Beats),
                choice("Held", &["Through", "Hold", "Loop", twice::BALL_BOUNCE]),
                lin("Hold at", 1., 16., 3., Whole),
                lin("Loop at", 1., 16., 2., Whole)
            ],
            &[[0., 0., 0.], [0.05, 1., 0.5], [0.3, 0.6, 0.], [1., 0., 0.]]
        );

    // ------------------------------------------------ filters, second part
    PoleMix "Pole mix" Filter "Four stages mixed into fifteen kinds of filter"
        [AUDIO, pitch("Cutoff"), ctl("Resonance")] [AUDIO]
        [
            CUTOFF,
            RESONANCE,
            DRIVE,
            choice(
                "Mode",
                &[
                    "Low 6 dB", "Low 12 dB", "Low 18 dB", "Low 24 dB", "High 6 dB", "High 12 dB",
                    "High 18 dB", "High 24 dB", "Band 6 dB", "Band 12 dB", "Low-band", "High-band",
                    "Notch", "Notch-low", "Phase",
                ]
            )
        ];
    WarmLadder "Warm ladder" Filter "Ladder that saturates in every stage and in the mix after it"
        [AUDIO, pitch("Cutoff"), ctl("Resonance")] [AUDIO]
        [CUTOFF, RESONANCE, DRIVE, lin("Warmth", 0., 1., 0.3, Percent)];
    SallenKey "Sallen-Key" Filter "Two poles around one amplifier that clips when pushed"
        [AUDIO, pitch("Cutoff"), ctl("Resonance")] [AUDIO]
        [
            CUTOFF,
            RESONANCE,
            DRIVE,
            choice(
                "Model",
                &["Low 12 dB", "Low 24 dB", "High 12 dB", "High 24 dB", "Band 6 dB", "Band 12 dB"]
            ),
            choice(twice::WAVE_CLIPS, &["Softly", "Hard", "One side"])
        ];
    DriveSvf "Driven multi" Filter "Low, band and high from a filter that growls when driven"
        [AUDIO, pitch("Cutoff"), ctl("Resonance")]
        [audio("Low"), audio("Band"), audio("High"), audio("Notch")]
        [CUTOFF, RESONANCE, DRIVE];
    Slopes "Slope filter" Filter "Clean low or high-pass from 6 to 48 dB an octave"
        [AUDIO, pitch("Cutoff")] [AUDIO]
        [
            CUTOFF,
            choice("Mode", &["Low-pass", "High-pass"]),
            choice("Slope", &["6 dB", "12 dB", "18 dB", "24 dB", "36 dB", "48 dB"])
        ];
    PassGate "Lowpass gate" Filter "Opens in level and brightness at once and rings shut"
        [AUDIO, NOTE_LEVEL] [AUDIO, ctl("Light")]
        [
            choice("Mode", &["Both", "Level", "Filter"]),
            log("Attack", 0.1, 100., 1., Ms),
            log("Decay", 5., 5000., 250., Ms),
            lin("Colour", 0., 1., 0.7, Percent)
        ];
    Nodes "Node filter" Filter "Low-pass around three peaks that spread and turn"
        [AUDIO, pitch("Cutoff"), ctl("Spread")] [AUDIO]
        [
            CUTOFF,
            DRIVE,
            lin("Feedback", -1., 1., 0.5, Number),
            lin("Turn", -1., 1., 0., Number),
            lin("Spread", -1., 1., 0.3, Number),
            choice("Layout", &["Odd", "Even"])
        ];
    Peaks "Peak filter" Filter "Filter with sharp peaks that move past its cutoff"
        [AUDIO, pitch("Cutoff"), ctl("Bright")] [AUDIO]
        [
            CUTOFF,
            RESONANCE,
            DRIVE,
            choice("Type", &["Low-pass", "Band-pass"]),
            lin("Bright", -1., 1., 0., Number),
            choice("Peaks", &["Slide", "Pull", "Both"])
        ];
    LoopFilter "Loop filter" Filter "A second filter in the feedback path, up to a howl"
        [AUDIO, pitch("Cutoff"), pitch("Loop")] [AUDIO]
        [
            CUTOFF,
            DRIVE,
            lin("Feedback", -1., 1., 0.5, Number),
            log("Loop", 20., 20000., 800., Hz),
            choice("Nature", &["Smooth", "Narrow", "Rough"])
        ];
    Quadrature "Quadrature" Filter "Two copies a quarter turn apart, with their size and angle"
        [AUDIO] [audio("Real"), audio("Imaginary"), ctl("Size"), phase("Angle")] [];
    Smear "Smear" Filter "Many all-pass stages that draw a click out into a chirp"
        [AUDIO, pitch("Centre")] [AUDIO]
        [
            log("Centre", 20., 20000., 800., Hz),
            lin("Stages", 1., 64., 24., Whole),
            log("Sharpness", 0.1, 10., 0.7, Number),
            MIX
        ];

    // ------------------------------------------------ shapers, second part
    DiodeClip "Diode clip" Shaper "Two diodes and a capacitor, solved for every sample"
        [AUDIO, ctl("Drive"), ctl("Bias")] [AUDIO]
        [
            lin("Drive", 0., 48., 18., Db),
            lin("Bias", -1., 1., 0., Number),
            log("Cutoff", 200., 20000., 6000., Hz),
            OUTPUT,
            MIX
        ];
    Halves "Halves" Shaper "Separate gains above and below zero"
        [AUDIO, ctl("Upper"), ctl("Lower")] [AUDIO]
        [lin("Upper", -2., 2., 1., Number), lin("Lower", -2., 2., 1., Number)];
    Knees "Loud quiet" Shaper "Rounds off what is loud and lifts or sinks what is quiet"
        [AUDIO, ctl("Drive")] [AUDIO]
        [
            lin("Drive", -24., 36., 0., Db),
            lin("Loud from", -36., 0., -6., Db),
            lin("Loud", 0., 1., 0.7, Percent),
            lin("Quiet to", -72., -6., -30., Db),
            lin("Quiet", -1., 1., 0., Number),
            lin("Loud skew", -1., 1., 0., Number),
            lin("Quiet skew", -1., 1., 0., Number),
            MIX
        ];
    DrawnShape "Drawn shape" Shaper "Level out for level in, drawn with up to 64 points"
        [AUDIO, ctl("Drive")] [AUDIO]
        drawn::<4, { 4 + DRAWN }>(
            [
                lin("Drive", -24., 24., 0., Db),
                choice("Below zero", &["Drawn", "Mirror", "Silent"]),
                choice("Smooth", OFF_ON),
                MIX
            ],
            &[[0., -1., 0.], [0.25, -0.7, 0.], [0.5, 0., 0.], [0.75, 0.9, 0.4], [1., 1., 0.]]
        );
    Character "Colour drive" Shaper "Five drives behind one knob, from round to splintered"
        [AUDIO, ctl("Drive")] [AUDIO]
        [
            choice("Colour", &["Round", twice::DRUM_SNAP, "Lift", "Whistle", "Splinter"]),
            lin("Drive", 0., 1., 0.4, Percent),
            choice("Smooth", OFF_ON),
            OUTPUT,
            MIX
        ];

    // ------------------------------------------------- delays, second part
    LineIn "Line in" Delay "Writes the delay line that Line outs of its number read"
        [AUDIO] [AUDIO] [TAKE];
    LineOut "Line out" Delay "Reads a Line in so much later. A loop may run through it"
        [pitch("Time")] [AUDIO]
        [
            TAKE,
            choice("Clock", SYNC),
            log("Time", 0.02, 20000., 250., Ms),
            log("Length", 0.0625, 32., 1., Beats),
            choice("Moves", &["Glide", "Jump"])
        ];
    Recorder "Recorder" Delay "Keeps up to twenty seconds for the Take outs of its number"
        [AUDIO, gate("Record"), gate("Clear")] [AUDIO, phase("Place"), gate("Running")]
        [
            TAKE,
            choice("Mode", &["New take", "Go on", "Round"]),
            log("Length", 10., 20000., 5000., Ms),
            lin("Keep", 0., 1., 0., Percent)
        ];
    TakeOut "Take out" Delay "Plays what a Recorder keeps, by note or by a phase"
        [NOTE_GATE, NOTE_PITCH, phase("Place"), LEVEL_IN] [AUDIO, gate("End")]
        [
            TAKE,
            TUNE,
            FINE,
            lin("Start", 0., 1., 0., Percent),
            lin("End", 0., 1., 1., Percent),
            choice("Loop", OFF_ON),
            choice("Runs", &["Forward", "Backward"]),
            LEVEL,
            KEYS
        ];
    Chorus "Chorus" Delay "Two or more wandering copies for width"
        [AUDIO, ctl("Rate")] [AUDIO]
        [
            choice("Style", &["Two voices", "Four voices", "Ensemble", "Vibrato"]),
            log("Rate", 0.01, 20., 0.6, Hz),
            lin("Depth", 0., 1., 0.4, Percent),
            lin("Spread", 0., 1., 1., Percent),
            lin("Mix", 0., 1., 0.5, Percent)
        ];
    Flanger "Flanger" Delay "Sweeping comb, up to a jet"
        [AUDIO, ctl("Sweep")] [AUDIO]
        [
            choice("Style", &["Plus", "Minus", "Through zero", "Crossed"]),
            log("Rate", 0.01, 20., 0.15, Hz),
            log("Time", 0.1, 20., 2., Ms),
            lin("Depth", 0., 1., 0.7, Percent),
            lin("Feedback", -0.97, 0.97, 0.5, Number),
            lin("Spread", 0., 1., 0.25, Percent),
            lin("Mix", 0., 1., 0.5, Percent)
        ];
    Phaser "Phaser" Delay "Sweeping notches from a chain of all-passes"
        [AUDIO, ctl("Sweep")] [AUDIO]
        [
            choice("Style", &["4 stages", "6 stages", "8 stages", "12 stages"]),
            log("Rate", 0.01, 20., 0.3, Hz),
            log("Centre", 50., 10000., 800., Hz),
            lin("Depth", 0., 1., 0.6, Percent),
            lin("Feedback", -0.95, 0.95, 0.4, Number),
            lin("Spread", 0., 1., 0.25, Percent),
            lin("Mix", 0., 1., 0.5, Percent)
        ];
    FreqShift "Freq shift" Delay "Moves every frequency by the same number of hertz"
        [AUDIO, ctl("Shift"), phase("Phase")] [audio("Up"), audio("Down")]
        [
            lin("Shift", -1., 1., 0.1, Number),
            choice("Range", &["10 Hz", "100 Hz", "1 kHz", "10 kHz", "By tempo"]),
            log("Length", 0.0625, 16., 1., Beats),
            lin("Feedback", -0.95, 0.95, 0., Number),
            log("Delay", 0.02, 1000., 0.02, Ms),
            lin("Sides", 0., 1., 0., Percent),
            MIX
        ];
    PitchShift "Pitch shift" Delay "Moves a sound by semitones in overlapping grains"
        [AUDIO, pitch("Pitch"), pitch("Grain")] [AUDIO]
        [
            lin("Semitones", -48., 48., 12., Semitones),
            lin("Cents", -100., 100., 0., Cents),
            log("Grain", 5., 200., 50., Ms),
            lin("Fade", 0.05, 1., 1., Percent),
            MIX
        ];

    // ------------------------------------------------- mixing, second part
    TwoBands "Two bands" Mix "Splits at a frequency. Both together are flat again"
        [AUDIO, pitch("Split")] [audio("Low"), audio("High")]
        [log("Split", 20., 20000., 500., Hz)];
    ThreeBands "Three bands" Mix "Splits at two frequencies. All together are flat again"
        [AUDIO, pitch("Lower"), pitch("Upper")] [audio("Low"), audio("Middle"), audio("High")]
        [log("Lower", 20., 20000., 200., Hz), log("Upper", 20., 20000., 2500., Hz)];
    ScanIn "Scan in" Mix "Fades through eight inputs, one or two at a time"
        [
            audio("In 1"),
            audio("In 2"),
            audio("In 3"),
            audio("In 4"),
            audio("In 5"),
            audio("In 6"),
            audio("In 7"),
            audio("In 8"),
            ctl("Place")
        ]
        [AUDIO]
        [
            lin("Inputs", 2., 8., 4., Whole),
            lin("Place", 0., 1., 0., Percent),
            choice("Ends", &["Stop", "Round"]),
            choice("Law", &["Linear", "Equal power"])
        ];
    ScanOut "Scan out" Mix "Fades one signal through eight outputs"
        [AUDIO, ctl("Place")]
        [
            audio("Out 1"),
            audio("Out 2"),
            audio("Out 3"),
            audio("Out 4"),
            audio("Out 5"),
            audio("Out 6"),
            audio("Out 7"),
            audio("Out 8")
        ]
        [
            lin("Outputs", 2., 8., 4., Whole),
            lin("Place", 0., 1., 0., Percent),
            choice("Ends", &["Stop", "Round"]),
            choice("Law", &["Linear", "Equal power"])
        ];
    SideGains "Side gains" Mix "Left and right with a gain each"
        [AUDIO, ctl("Left"), ctl("Right")] [AUDIO]
        [lin("Left", -60., 24., 0., Db), lin("Right", -60., 24., 0., Db)];
    StackMix "Stack mixer" Mix "Level, place and switch for every copy of a stack"
        [AUDIO] [AUDIO]
        copies([
            ["Level 1", "Level 2", "Level 3", "Level 4", "Level 5", "Level 6", "Level 7", "Level 8"],
            ["Pan 1", "Pan 2", "Pan 3", "Pan 4", "Pan 5", "Pan 6", "Pan 7", "Pan 8"],
            ["Copy 1", "Copy 2", "Copy 3", "Copy 4", "Copy 5", "Copy 6", "Copy 7", "Copy 8"],
        ]);
    StackGate "Stack switch" Mix "Lets some copies of a stack through"
        [AUDIO, ctl("Only")] [AUDIO, gate(twice::IS_OPEN)]
        [
            choice("Copy 1", ON_OFF),
            choice("Copy 2", ON_OFF),
            choice("Copy 3", ON_OFF),
            choice("Copy 4", ON_OFF),
            choice("Copy 5", ON_OFF),
            choice("Copy 6", ON_OFF),
            choice("Copy 7", ON_OFF),
            choice("Copy 8", ON_OFF)
        ];
    Flatten "Voice sum" Mix "One signal out of all voices, in five ways"
        [ctl("In")] [ctl("Out"), ctl("Voices")]
        [choice("Take", &["Newest", "Sum", "Average", "Lowest", "Highest"])];
    OnSwitch "On switch" Mix "Lets a signal through or not, without a click"
        [AUDIO, gate("Flip")] [AUDIO] [choice("Signal", ON_OFF), log("Fade", 0.1, 1000., 5., Ms)];

    // -------------------------------------------------- level, second part
    DbValue "Level value" Level "A steady gain set in decibels"
        [] [ctl("Out")] [lin("Level", -96., 36., 0., Db)];
    VeloGain "Velo gain" Level "Scales a signal by how hard the note was played"
        [AUDIO] [AUDIO] [lin("Amount", 0., 1., 1., Percent), lin("Curve", -1., 1., 0., Number)];
    Average "Average" Level "Mean of the last moments"
        [ctl("In")] [ctl("Out")]
        [log("Time", 0.05, 1000., 10., Ms), choice("Of", &["Values", twice::MATHS_POWER])];
    Bender "Curve" Level "Bends a signal between 0 and 1, or on both sides of 0"
        [ctl("In"), ctl("Bend")] [ctl("Out")]
        [lin("Bend", -1., 1., 0.5, Number), choice("Range", &["Positive", "Both ways"])];
    SCurve "S-curve" Level "Slow in the middle and fast at the ends, or the other way"
        [ctl("In"), ctl("Bend")] [ctl("Out")]
        [
            lin("Bend", -1., 1., 0.5, Number),
            choice("Range", &["Positive", "Both ways"])
        ];
    DbRange "dB range" Level "Turns 0 to 1 into a gain between two levels"
        [ctl("In")] [ctl("Gain")]
        [lin("From", -96., 36., -48., Db), lin("To", -96., 36., 0., Db)];
    PeakHold "Peak hold" Level "Keeps the highest value for a while, then lets go"
        [ctl("In"), gate("Reset")] [ctl("Out")]
        [
            log("Hold", 0.1, 10000., 100., Ms),
            log("Release", 0.1, 10000., 100., Ms),
            choice("Of", &["Highest", "Size"])
        ];
    ShiftLine "Shift line" Level "Each trigger moves a value on by one output"
        [ctl("In"), NOTE_TRIGGER, gate("Clear")]
        [
            ctl("Out 1"),
            ctl("Out 2"),
            ctl("Out 3"),
            ctl("Out 4"),
            ctl("Out 5"),
            ctl("Out 6"),
            ctl("Out 7"),
            ctl("Out 8")
        ]
        [lin("Length", 1., 8., 8., Whole), choice("Round", OFF_ON)];
    Polarity "Polarity" Level "From -1 to 1 into 0 to 1, or back"
        [ctl("In")] [ctl("Out")] [choice("To", &["Positive", "Both ways"])];

    // -------------------------------------------------- pitch, second part
    FixedPitch "Fixed pitch" Pitch "One note, whatever is played"
        [] [pitch("Pitch")] [lin("Key", 0., 127., 60., Key), lin("Cents", -100., 100., 0., Cents)];
    NotePick "Note picker" Pitch "Moves a pitch to chosen notes, or to the keys held now"
        [NOTE_PITCH] [pitch("Pitch"), gate("Changed")]
        [
            choice("Notes", &["Chosen", "Held keys"]),
            choice("C", ON_OFF),
            choice("C#", ON_OFF),
            choice("D", ON_OFF),
            choice("D#", ON_OFF),
            choice("E", ON_OFF),
            choice("F", ON_OFF),
            choice("F#", ON_OFF),
            choice("G", ON_OFF),
            choice("G#", ON_OFF),
            choice("A", ON_OFF),
            choice("A#", ON_OFF),
            choice("B", ON_OFF)
        ];
    RatioSnap "Ratio snap" Pitch "Moves a pitch to pure ratios above a root"
        [NOTE_PITCH] [pitch("Pitch")]
        [
            choice("Root", ROOTS),
            choice("Ratios", &["Pure major", "Pure minor", "Pure twelve", "Fifths", "Harmonics", "Sevenths"])
        ];
    PitchSum "Pitch sum" Pitch "Adds six signals, each scaled in semitones"
        [pitch("In 1"), pitch("In 2"), pitch("In 3"), pitch("In 4"), pitch("In 5"), pitch("In 6")]
        [pitch("Pitch")]
        [
            lin("In 1", -36., 36., 12., Semitones),
            lin("In 2", -36., 36., 12., Semitones),
            lin("In 3", -36., 36., 12., Semitones),
            lin("In 4", -36., 36., 12., Semitones),
            lin("In 5", -36., 36., 12., Semitones),
            lin("In 6", -36., 36., 12., Semitones)
        ];
    PitchFind "Pitch finder" Pitch "Guesses the pitch of one voice from where it crosses zero"
        [AUDIO] [pitch("Pitch"), gate("Found")]
        [
            log("Lowest", 20., 2000., 60., Hz),
            log("Highest", 100., 8000., 1500., Hz),
            lin("Quiet", -80., 0., -50., Db)
        ];
    HzToPitch "Hz to pitch" Pitch "Reads a signal as a frequency"
        [ctl("In")] [pitch("Pitch")]
        [choice("1.0 is", &["1 kHz", "100 Hz", "1 Hz"]), lin("Sides", 0., 20., 0., Hz)];
    PitchToHz "Pitch to Hz" Pitch "The frequency of a pitch as a signal"
        [NOTE_PITCH] [ctl("Out")]
        [choice("1.0 is", &["1 kHz", "100 Hz", "1 Hz"]), lin("Sides", 0., 20., 0., Hz)];
    PitchToDc "Pitch to DC" Pitch "Steady level for gear that takes pitch as a voltage"
        [NOTE_PITCH] [ctl("Out")]
        [
            lin("Octaves", 1., 12., 10., Number),
            lin("Root key", 0., 127., 60., Key),
            lin("Trim", -100., 100., 0., Cents)
        ];
    DcToPitch "DC to pitch" Pitch "Pitch from the level of gear that sends it as a voltage"
        [ctl("In")] [pitch("Pitch")]
        [
            lin("Octaves", 1., 12., 10., Number),
            lin("Root key", 0., 127., 60., Key),
            log("Smooth", 0.1, 1000., 1., Ms),
            choice("Snap", &["Off", "Semitones"])
        ];

    // -------------------------------------------------- maths, second part
    Reciprocal "Reciprocal" Math "1 divided by the input, and 0 where that is 0"
        [ctl("In")] [ctl("Out")] [];
    SignOf "Sign" Math "How large a signal is, and on which side of 0"
        [ctl("In")] [ctl("Size"), ctl("Sign")] [];
    Product "Product" Math "Multiplies up to eight signals"
        [
            ctl("In 1"),
            ctl("In 2"),
            ctl("In 3"),
            ctl("In 4"),
            ctl("In 5"),
            ctl("In 6"),
            ctl("In 7"),
            ctl("In 8")
        ]
        [ctl("Out")] [];
    ExpBase "Exp" Math "2, e or 10 to the power of the input"
        [ctl("In")] [ctl("Out")] [choice("Base", &["2", "e", "10"])];
    LogBase "Log" Math "Which power of 2, e or 10 the input is"
        [ctl("In")] [ctl("Out")] [choice("Base", &["2", "e", "10"])];
    ToDb "To dB" Math "Decibels of a level" [ctl("In")] [ctl("Out")] [];
    FromDb "From dB" Math "Level of so many decibels" [ctl("In")] [ctl("Out")] [];
    WholePower "Whole power" Math "The input multiplied by itself so many times"
        [ctl("In")] [ctl("Out")] [lin(MATHS_POWER, -9., 9., 2., Whole)];
    Root "Root" Math "Square, cube and higher roots, keeping the sign"
        [ctl("In")] [ctl("Out")] [lin("Degree", 1., 9., 2., Whole)];

    // -------------------------------------------------- logic, second part
    Button "Button" Logic "A switch on the module that opens a gate"
        [] [gate("Gate")]
        [choice("Button", OFF_ON), choice("Gives", &["Gate", "Pulse"]), log("Length", 0.1, 10000., 10., Ms)];
    ClockWait "Clock wait" Logic "Holds a trigger back until the next clock pulse"
        [gate("Trigger"), gate("Clock")] [gate("Gate")]
        [choice("Clock", &["Patched", "Song"]), log("Length", 0.0625, 16., 1., Beats)];
    GateRepeat "Gate repeat" Logic "Pulses for as long as the gate is open"
        [NOTE_GATE, pitch("Rate")] [gate("Gate"), phase("Phase")]
        [
            choice("Clock", SYNC),
            log("Rate", 0.1, 1000., 8., Hz),
            log("Length", 0.0625, 16., 0.25, Beats),
            lin("Width", 0.02, 0.98, 0.5, Percent)
        ];
    GateDelay "Gate delay" Logic "Opens and closes later, each by a time of its own"
        [NOTE_GATE] [gate("Gate")]
        [log("Open after", 0.02, 10000., 100., Ms), log("Close after", 0.02, 10000., 100., Ms)];
    Turns "Take turns" Logic "Each trigger opens the next output"
        [gate("Trigger"), gate("Reset"), ctl("Number")]
        [
            gate("Gate 1"),
            gate("Gate 2"),
            gate("Gate 3"),
            gate("Gate 4"),
            gate("Gate 5"),
            gate("Gate 6"),
            gate("Gate 7"),
            gate("Gate 8")
        ]
        [lin("Outputs", 2., 8., 4., Whole), choice("Order", &["Up", "Down", "Random"])];
    Nand "Nand" Logic "Closed only while both are open"
        [gate("A"), gate("B")] [gate("Gate")] [];
    Nor "Nor" Logic "Open only while both are closed"
        [gate("A"), gate("B")] [gate("Gate")] [];
    Xnor "Xnor" Logic "Open while both are alike"
        [gate("A"), gate("B")] [gate("Gate")] [];

    // --------------------------------------------- in and out, second part
    NoteGain "Note gain" Io "Level of each note as its curve or its end sets it"
        [] [ctl("Gain")] [];
    NoteIn "Note in" Io "All that a note says, in the order that Note out takes it"
        [] [
            gate("Gate"),
            pitch("Pitch"),
            ctl("Velocity"),
            ctl("Channel"),
            ctl("Pressure"),
            ctl("Timbre"),
            ctl("Gain"),
            ctl("Pan")
        ]
        [CHANNEL];
    NoteOut "Note out" Io "Plays notes on the instrument behind a note patch"
        [
            NOTE_GATE,
            NOTE_PITCH,
            ctl("Velocity").or(Normal::Param(0)),
            ctl("Channel").or(Normal::Param(1)),
            ctl("Pressure"),
            ctl("Timbre"),
            ctl("Gain").or(Normal::Fixed(1.)),
            ctl("Pan")
        ]
        []
        [lin("Velocity", 0., 1., 0.8, Percent), SEND_CHANNEL, KEYS];
    ControlIn "CC in" Io "A MIDI controller as it arrives, 0 to 1"
        [] [ctl("Out")]
        [
            lin("CC", 0., 127., 1., Whole),
            CHANNEL,
            log("Smooth", 0.1, 1000., 5., Ms),
            choice("Range", &["Positive", "Both ways"])
        ];
    ControlOut "CC out" Io "Sends a MIDI controller from a note patch"
        [ctl("Value").or(Normal::Param(2))] []
        [
            lin("CC", 0., 127., 1., Whole),
            ONE_CHANNEL,
            lin("Value", 0., 1., 0., Percent),
            choice("Range", &["Positive", "Both ways"])
        ];
    KeyGate "Key gate" Io "Open while one key is held, whoever plays it"
        [] [gate("Gate"), ctl("Velocity")] [lin("Key", 0., 127., 36., Key), CHANNEL];
    KeysHeld "Keys held" Io "How many keys are down, and the lowest and highest"
        [] [ctl("Count"), gate("Any"), pitch("Lowest"), pitch("Highest")] [];
    ValueOut "Value out" Io "Offers a value under this module's name, and passes it on"
        [ctl("In")] [ctl("Out")] [choice("Range", &["Both ways", "Positive"])];

    // ---------------------------------------------------------- displays
    TwinScope "Twin scope" Display "Draws two signals over each other and passes them on"
        [ctl("A"), ctl("B")] [ctl("A"), ctl("B")]
        [
            log("Time", 1., 4000., 20., Ms),
            log("Height", 0.01, 32., 1., Number),
            choice("Range", RANGE),
            choice("Voices", &["Newest", "All"])
        ];
    Spectrum "Spectrum" Display "Draws the frequencies of up to four sounds and passes them on"
        [audio("In 1"), audio("In 2"), audio("In 3"), audio("In 4")]
        [audio("Out 1"), audio("Out 2"), audio("Out 3"), audio("Out 4")]
        [lin("Floor", -120., -30., -90., Number), lin("Tilt", 0., 6., 3., Number)];
    Readout "Read-out" Display "Shows a value in the unit it is meant in"
        [ctl("In")] [ctl("Out")]
        [choice("Unit", &["Number", "Percent", "Decibels", "Hertz", "Note", "Semitones", "Gate"])];
    Pad "XY pad" Display "Two values set by one point"
        [] [ctl("X"), ctl("Y")]
        [
            lin("X", 0., 1., 0.5, Percent),
            lin("Y", 0., 1., 0.5, Percent),
            choice("Range", &["Positive", "Both ways"]),
            log("Smooth", 0.1, 1000., 10., Ms)
        ];

    // -------------------------------------------- third part, `run/newer.rs`
    Tuner "Tuner" Display "Names the note of a sound and shows how far it is out of tune"
        [AUDIO] [AUDIO, pitch("Pitch"), ctl("Off by"), gate("Found")]
        [lin("Reference", 400., 480., 440., Hz), log("Lowest", 25., 500., 40., Hz)];
    ScaleSteps "Scale steps" Pitch "Turns a signal into notes of a scale, one step after another"
        [ctl("In"), pitch("Shift")] [pitch("Pitch"), ctl("Step"), gate("New")]
        [
            choice("Root", ROOTS),
            choice("Scale", &SCALES),
            choice("Reads", &["0 to 1", "Both ways", "Steps"]),
            lin("Range", 1., 64., 8., Whole),
            lin("First", -64., 64., 0., Whole),
            lin("Octave", -5., 5., 0., Whole)
        ];
    RootKey "Root key" Pitch "Root and scale of the project as signals, through every change"
        [NOTE_PITCH] [pitch("Root"), ctl("Scale"), gate("Minor"), gate("Inside"), gate("New")]
        [lin("Octave", -5., 5., 0., Whole)];
    ToggleIn "Toggle in" Io "One button on the front of the patch, on or off"
        [gate("Flip")] [gate("Gate"), gate("Inverse")]
        [choice("Button", OFF_ON), lin("Number", 1., 32., 1., Whole)];
    ToggleOut "Toggle out" Io "Lights the button of the same number on the front of the patch"
        [gate("Light")] [gate("Gate")] [lin("Number", 1., 32., 1., Whole)];
    SharedPhase "Shared phase" Phase "One phase for all voices, led by the song"
        [ctl("Offset")] [phase("Phase"), gate("Gate"), ctl("Cycle")]
        [
            choice("Counts", &["Beats", "Bars", "Seconds"]),
            log("Rate", 0.0078125, 64., 1., Number),
            lin("Offset", 0., 1., 0., Percent),
            choice("Runs", &["Forward", "Backward", "Up and down"])
        ];
    Sixteen "All filters" Filter "Any of the sixteen usual filters, whose cutoff may move at any speed"
        [AUDIO, pitch("Cutoff"), ctl("Resonance"), ctl("Gain")] [AUDIO]
        [
            CUTOFF,
            RESONANCE,
            lin("Gain", -24., 24., 6., Db),
            choice("Type", super::run::sixteen::TYPES)
        ];

    // ------------------------------------------- fourth part, `run/rough.rs`
    Fizz "Fizz filter" Filter "Bright low-pass whose resonance breaks up into fizz"
        [AUDIO, pitch("Cutoff"), ctl("Resonance"), ctl("Break-up")] [AUDIO]
        [CUTOFF, RESONANCE, lin("Drive", 0., 36., 0., Db), lin("Break-up", 0., 1., 0.5, Percent)];
    Grit "Grit filter" Filter "Rough low-pass that drives its own way back"
        [AUDIO, pitch("Cutoff"), ctl("Resonance"), ctl("Bite")] [AUDIO]
        [CUTOFF, RESONANCE, lin("Drive", 0., 36., 0., Db), lin("Bite", 0., 1., 0.5, Percent)];
    Ripple "Ripple pass" Filter "Low-pass with four peaks like those of a comb below its cutoff"
        [AUDIO, pitch("Cutoff"), ctl("Ripple"), ctl("Crowding")] [AUDIO]
        [
            CUTOFF,
            lin("Ripple", 0., 1., 0.5, Percent),
            lin("Drive", 0., 36., 0., Db),
            lin("Crowding", -1., 1., 0., Percent)
        ];

    // ------------------------------------------- gear outside, see `gear`
    GearIn "Hardware in" Io "Sound from an input of the audio device"
        [] [AUDIO] [lin("Input", 0., Jack::CODES, 0., Port), lin("Gain", -60., 24., 0., Db)];
    GearOut "Hardware out" Io "Plays to outputs of the audio device, beside the mix"
        [AUDIO, LEVEL_IN] []
        [lin("Output", 0., Jack::CODES, 0., Port), lin("Gain", -60., 24., 0., Db)];
    VoltsIn "Voltage in" Io "A voltage at an input of the audio device, 1 at full range"
        [] [ctl("Out")]
        [
            VOLTS_FROM,
            lin("Gain", -16., 16., 1., Number),
            lin("Offset", -1., 1., 0., Percent),
            VOLTS_SMOOTH
        ];
    VoltsOut "Voltage out" Io "A value as a voltage at an output that nobody hears"
        [ctl("In").or(Normal::Param(1))] []
        [
            VOLTS_TO,
            lin("Value", -1., 1., 0., Percent),
            lin("Range", 0., 1., 0.5, Percent),
            lin("Offset", -1., 1., 0., Percent),
            VOLTS_SMOOTH
        ];
    PitchVoltsIn "Pitch CV in" Io "A voltage from a keyboard or a sequencer as a pitch"
        [] [pitch("Pitch")]
        [VOLTS_FROM, SCALE, FULL, BASE, TUNED, VOLTS_SMOOTH];
    PitchVoltsOut "Pitch CV out" Io "A pitch as the voltage that an oscillator outside needs"
        [pitch("Pitch")] []
        [VOLTS_TO, SCALE, FULL, BASE, TUNED, lin("Stretch", 0.9, 1.1, 1., Number)];
}

impl Kind {
    pub fn name(self) -> &'static str {
        self.info().name
    }
    pub fn family(self) -> Family {
        self.info().family
    }
    /// One of the modules of the first release, whose sound must not change.
    pub(super) fn legacy(self) -> bool {
        (self as usize) < LEGACY
    }
    /// Modules of the third part, which came after those of the second.
    pub(super) fn third(self) -> bool {
        matches!(
            self,
            Kind::Tuner
                | Kind::ScaleSteps
                | Kind::RootKey
                | Kind::ToggleIn
                | Kind::ToggleOut
                | Kind::SharedPhase
                | Kind::Sixteen
                | Kind::Fizz
                | Kind::Grit
                | Kind::Ripple
        )
    }
    /// Always hears the key of the project.
    pub(super) fn keyed(self) -> bool {
        self == Kind::RootKey
    }
    pub(super) fn second(self) -> bool {
        self as usize >= SECOND
    }
    /// Where the settings of a drawn curve begin, with the number of points.
    pub fn drawn(self) -> Option<usize> {
        Some(match self {
            Kind::DrawnWave | Kind::DrawnShape => 4,
            Kind::DrawnPhase => 2,
            Kind::DrawnLfo | Kind::DrawnEnv => 6,
            _ => return None,
        })
    }
    /// Settings up to the last point that every file has.
    fn first_drawn(self) -> Option<usize> {
        Some(self.drawn()? + 1 + FEW * POINT)
    }
    /// Has a root, and may take that of the project with its scale.
    pub fn tonal(self) -> bool {
        matches!(
            self,
            Kind::Scale | Kind::NotePick | Kind::RatioSnap | Kind::ScaleSteps
        )
    }
    /// Can hold a recording.
    pub fn records(self) -> bool {
        matches!(self, Kind::Sample | Kind::TableScan)
    }
    /// Says something to whoever hosts the patch, other than by sound.
    pub fn speaks(self) -> bool {
        matches!(self, Kind::NoteOut | Kind::ControlOut)
    }
    /// The kind whose lines or takes this one reads, by the number that both
    /// have as their first setting.
    pub(super) fn reads(self) -> Option<Kind> {
        match self {
            Kind::LineOut => Some(Kind::LineIn),
            Kind::TakeOut => Some(Kind::Recorder),
            _ => None,
        }
    }
    /// One of the three filters with a character of their own.
    pub fn rough(self) -> Option<super::run::rough::Model> {
        use super::run::rough::Model;
        match self {
            Kind::Fizz => Some(Model::Fizz),
            Kind::Grit => Some(Model::Grit),
            Kind::Ripple => Some(Model::Ripple),
            _ => None,
        }
    }
    /// Signals it shows in a large picture.
    pub fn pictured(self) -> usize {
        match self {
            Kind::TwinScope => 2,
            Kind::Spectrum => 4,
            // Pitch, how far it is off, and whether there is any.
            Kind::Tuner => 3,
            _ => 0,
        }
    }
    /// Always runs once, summing any voices it is fed.
    pub(super) fn single(self) -> bool {
        matches!(
            self,
            Kind::Input
                | Kind::Output
                | Kind::Delay
                | Kind::Reverb
                | Kind::LongDelay
                | Kind::Sides
                | Kind::Sidechain
                | Kind::LineIn
                | Kind::Recorder
                | Kind::Flatten
                | Kind::ControlOut
                | Kind::Tuner
                | Kind::ToggleIn
                | Kind::ToggleOut
                | Kind::SharedPhase
        ) || self.gear()
    }
    /// Reads the played note without any input that could replace it.
    pub(super) fn voice(self) -> bool {
        matches!(
            self,
            Kind::Note
                | Kind::Velocity
                | Kind::PitchIn
                | Kind::VoiceInfo
                | Kind::GateIn
                | Kind::Expression
                | Kind::Release
                | Kind::VeloGain
                | Kind::StackMix
                | Kind::StackGate
                | Kind::NoteGain
                | Kind::NoteIn
        )
    }
    /// Its first input is not something to pass on while it is switched off.
    pub(super) fn generates(self) -> bool {
        match self {
            Kind::Lag | Kind::Slope | Kind::Slew | Kind::Hold => false,
            Kind::LineOut | Kind::TakeOut => true,
            _ => matches!(
                self.family(),
                Family::Oscillator
                    | Family::Envelope
                    | Family::Clock
                    | Family::Random
                    | Family::Sequence
            ),
        }
    }
    /// Left and right may differ even where all inputs are mono.
    pub(super) fn stereo(self) -> bool {
        matches!(
            self,
            Kind::Input
                | Kind::Noise
                | Kind::Pan
                | Kind::Reverb
                | Kind::Swarm
                | Kind::Colour
                | Kind::Sample
                | Kind::LongDelay
                | Kind::Join
                | Kind::FromMidSide
                | Kind::Sidechain
                | Kind::StackMix
                | Kind::Chorus
                | Kind::Flanger
                | Kind::Phaser
                | Kind::FreqShift
                | Kind::SideGains
                | Kind::GearIn
                | Kind::GearOut
                // Where the signal comes from decides, see `Engine::new`.
                | Kind::Return
        )
    }
    /// Reads only the left side of its inputs and puts out the same on both.
    pub(super) fn left_only(self) -> bool {
        match self {
            Kind::Follower | Kind::Slew | Kind::Lag | Kind::Slope | Kind::Hold | Kind::Compare => {
                false
            }
            // Either side has a pitch of its own.
            Kind::HzToPitch | Kind::PitchToHz => false,
            _ => matches!(
                self.family(),
                Family::Phase
                    | Family::Envelope
                    | Family::Clock
                    | Family::Random
                    | Family::Pitch
                    | Family::Logic
                    | Family::Sequence
            ),
        }
    }
    /// This output is the same on both sides, whatever comes in.
    pub(super) fn flat(self, output: usize) -> bool {
        match self {
            Kind::Follower | Kind::Split | Kind::MidSide => true,
            Kind::Sample | Kind::TakeOut | Kind::PassGate | Kind::StackGate => output == 1,
            Kind::Recorder => output > 0,
            Kind::Flatten => output == 1,
            Kind::Tuner => output > 0,
            _ => false,
        }
    }
    /// Keeps a released voice alive until it has closed.
    pub(super) fn holds(self) -> bool {
        matches!(
            self,
            Kind::Envelope
                | Kind::Ad
                | Kind::Ar
                | Kind::Adsr
                | Kind::Ahdsr
                | Kind::Pluck
                | Kind::DrawnEnv
                | Kind::PassGate
                | Kind::GateDelay
                | Kind::NoteOut
        )
    }
    /// The setting that chooses between the note and a fixed pitch.
    pub(super) fn keys(self) -> Option<usize> {
        self.info().params.iter().position(|s| s.name == "Keys")
    }
    /// Whether the patch is wired by this setting: which voices there are, what
    /// a loop or a sidechain listens to, and how many sides there are. It only
    /// takes effect when the patch is prepared.
    pub fn settled(self, param: usize) -> bool {
        self.gear() && param == super::gear::PORT
            || self.keys() == Some(param)
            || self.choir() == Some(param)
            || matches!(
                (self, param),
                (Kind::Send | Kind::Return | Kind::Sidechain, 0)
                    | (Kind::Colour, 2)
                    | (
                        Kind::LineIn | Kind::LineOut | Kind::Recorder | Kind::TakeOut,
                        0
                    )
                    | (Kind::HzToPitch | Kind::PitchToHz, 1)
                    | (Kind::TableScan, 4)
                    | (Kind::NoteIn, 0)
            )
    }
    /// Where the settings of its unison begin, for an oscillator with one.
    pub fn choir(self) -> Option<usize> {
        Some(match self {
            Kind::Sine | Kind::Triangle | Kind::Saw => 4,
            Kind::Pulse => 5,
            Kind::Wavetable | Kind::PhaseWarp => 6,
            Kind::Trio => 9,
            _ => return None,
        })
    }
    /// Settings that every file has. Those behind them came later, and are
    /// only written up to the last one that is not as it was.
    pub fn first_settings(self) -> usize {
        match self {
            Kind::PhaseTable => 3,
            Kind::TableLfo => 7,
            Kind::Output => 1,
            Kind::Sub => 4,
            Kind::Sample => 8,
            Kind::Ad => 4,
            Kind::Ar | Kind::Vowel => 3,
            Kind::Adsr => 5,
            Kind::Ahdsr => 7,
            _ => match self.first_drawn() {
                Some(count) => count,
                None => self.choir().unwrap_or(self.info().params.len()),
            },
        }
    }
    /// Settings that it had before those of the last round.
    pub fn known_settings(self) -> usize {
        match self {
            Kind::Wavetable => 10,
            Kind::PhaseTable | Kind::TableLfo => self.info().params.len(),
            _ if self.choir().is_some() => self.info().params.len(),
            _ => self.first_settings(),
        }
    }
    /// Whether it plays a wavetable, which can be one of the user's own. Then
    /// the position of the setting that chooses among the others.
    pub fn tabled(self) -> Option<usize> {
        match self {
            Kind::Wavetable => Some(4),
            Kind::PhaseTable => Some(1),
            Kind::TableLfo => Some(5),
            _ => None,
        }
    }
    /// Steps start behind the other settings of a sequence.
    pub fn sequence(self) -> bool {
        matches!(
            self,
            Kind::Steps
                | Kind::GateSteps
                | Kind::PitchSteps
                | Kind::ChanceSteps
                | Kind::Array
                | Kind::AccentSteps
        )
    }
}
