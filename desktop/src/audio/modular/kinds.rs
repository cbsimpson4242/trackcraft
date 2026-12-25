// SPDX-License-Identifier: GPL-3.0-or-later
//! Every module a patch can hold: its name, ports and settings.
//!
//! The names of the variants and the order of ports and settings are part of
//! the file format. New modules go to the end of their family, and new ports
//! and settings to the end of their list.
use super::spec::{choice, lin, log, Spec, Unit::*};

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
}
impl Family {
    pub const ALL: [Family; 15] = [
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
    ($($id:ident $name:literal $family:ident $about:literal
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
pub const SCALES: &[&str] = &[
    "Chromatic",
    "Major",
    "Minor",
    "Harm minor",
    "Dorian",
    "Phrygian",
    "Lydian",
    "Mixolydian",
    "Major penta",
    "Minor penta",
    "Blues",
    "Whole tone",
    "Octaves",
    "Fifths",
];
pub const ROOTS: &[&str] = &[
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];
pub const RELATIONS: &[&str] = &["Above", "At least", "Below", "At most", "Equal", "Unequal"];

const NOTE_PITCH: Port = pitch("Pitch").or(Normal::Pitch);
const NOTE_GATE: Port = gate("Gate").or(Normal::Gate);
const NOTE_TRIGGER: Port = gate("Trigger").or(Normal::Gate);
const LEVEL_IN: Port = ctl("Level").or(Normal::Fixed(1.));
const AUDIO: Port = audio("Audio");

const MIX: Spec = lin("Mix", 0., 1., 1., Percent);
const TUNE: Spec = lin("Tune", -48., 48., 0., Semitones);
const FINE: Spec = lin("Fine", -100., 100., 0., Cents);
const LEVEL: Spec = lin("Level", 0., 1., 0.5, Percent);
/// Fixed, the pitch input starts from middle C instead of the played note.
const KEYS: Spec = choice("Keys", &["Follow", "Fixed"]);
const WIDTH: Spec = lin("Width", 0.02, 0.98, 0.5, Percent);
const POSITION: Spec = lin("Position", 0., 1., 0., Percent);
const CUTOFF: Spec = log("Cutoff", 20., 20000., 1000., Hz);
const RESONANCE: Spec = lin("Resonance", 0., 1., 0., Percent);
const CURVE: Spec = lin("Curve", -1., 1., 0.4, Number);
const ATTACK: Spec = log("Attack", 0.1, 10000., 5., Ms);
const DECAY: Spec = log("Decay", 0.5, 20000., 300., Ms);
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
            choice("Shape", &["Soft", "Hard", "Fold"]),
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
        [choice("Do", &["Add", "Subtract", "Multiply", "Lowest", "Highest"]), B];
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
    Output "Audio out" Io "What the track plays" [AUDIO] [] [lin("Level", -60., 12., 0., Db)];

    // ------------------------------------------------------- oscillators
    Sine "Sine" Oscillator "Pure tone with phase and through-zero frequency modulation"
        [NOTE_PITCH, ctl("FM"), phase("Phase"), gate("Reset"), LEVEL_IN] [AUDIO]
        [TUNE, FINE, LEVEL, KEYS];
    Triangle "Triangle" Oscillator "Soft wave with odd harmonics"
        [NOTE_PITCH, ctl("FM"), phase("Phase"), gate("Reset"), LEVEL_IN] [AUDIO]
        [TUNE, FINE, LEVEL, KEYS];
    Saw "Saw" Oscillator "Bright wave with every harmonic"
        [NOTE_PITCH, ctl("FM"), phase("Phase"), gate("Reset"), LEVEL_IN] [AUDIO]
        [TUNE, FINE, LEVEL, KEYS];
    Pulse "Pulse" Oscillator "Square to narrow pulse, with width modulation"
        [NOTE_PITCH, ctl("FM"), phase("Phase"), gate("Reset"), LEVEL_IN, ctl("Width")] [AUDIO]
        [TUNE, FINE, LEVEL, KEYS, WIDTH];
    Wavetable "Wavetable" Oscillator "Moves through sixteen band-limited waves"
        [NOTE_PITCH, ctl("FM"), phase("Phase"), gate("Reset"), LEVEL_IN, ctl("Position")] [AUDIO]
        [TUNE, FINE, LEVEL, KEYS, choice("Table", TABLES), POSITION];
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
        [LEVEL, choice("Table", TABLES), POSITION];
    Sub "Sub" Oscillator "One to three octaves below the note"
        [NOTE_PITCH, LEVEL_IN] [AUDIO]
        [
            choice("Shape", &["Sine", "Triangle", "Square"]),
            lin("Down", 1., 3., 1., Whole),
            LEVEL,
            KEYS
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
            KEYS
        ];

    // ------------------------------------------------------------- phase
    Phasor "Phasor" Phase "Rising phase at the pitch of the note"
        [NOTE_PITCH, ctl("FM"), gate("Reset")] [phase("Phase")] [TUNE, FINE, KEYS];
    Bend "Bend" Phase "Moves the middle of the cycle, for brighter or duller waves"
        [phase("Phase"), ctl("Bend")] [phase("Phase")] [lin("Bend", -1., 1., 0.5, Number)];
    Pinch "Pinch" Phase "Squeezes both halves towards the middle or the ends"
        [phase("Phase"), ctl("Pinch")] [phase("Phase")] [lin("Pinch", -1., 1., 0.5, Number)];
    Wrap "Wrap" Phase "Keeps only the fraction, 0 to 1"
        [ctl("In")] [phase("Phase")] [];
    Reverse "Reverse" Phase "Runs a phase backwards" [phase("Phase")] [phase("Phase")] [];
    PhaseScale "Phase scale" Phase "Several cycles for each one coming in, hard-synced"
        [phase("Phase"), ctl("Scale")] [phase("Phase")] [lin("Scale", 0., 32., 2., Number)];
    PhaseShift "Phase shift" Phase "Starts the cycle somewhere else"
        [phase("Phase"), ctl("Shift")] [phase("Phase")] [lin("Shift", 0., 1., 0.25, Percent)];
    PhaseReset "Phase reset" Phase "Starts the cycle over on a trigger"
        [phase("Phase"), gate("Reset")] [phase("Phase")] [];
    Formant "Formant" Phase "Runs faster than the note, then waits. Window fades each cycle"
        [phase("Phase"), pitch("Ratio")] [phase("Phase"), ctl("Window")]
        [log("Ratio", 1., 16., 2., Number)];

    // --------------------------------------------------------- envelopes
    Ad "AD envelope" Envelope "Attack and decay from each trigger, once or in a loop"
        [NOTE_GATE] [ctl("Out"), gate("End")]
        [ATTACK, DECAY, CURVE, choice("Repeat", OFF_ON)];
    Ar "AR envelope" Envelope "Rises while the gate is open, falls after it"
        [NOTE_GATE] [ctl("Out"), gate("End")] [ATTACK, RELEASE, CURVE];
    Adsr "ADSR" Envelope "Attack, decay, sustain and release of exact length"
        [NOTE_GATE] [ctl("Out"), gate("End")] [ATTACK, DECAY, SUSTAIN, RELEASE, CURVE];
    Ahdsr "AHDSR" Envelope "ADSR with a hold time and two curves"
        [NOTE_GATE] [ctl("Out"), gate("End")]
        [
            ATTACK,
            log("Hold", 0.1, 10000., 20., Ms),
            DECAY,
            SUSTAIN,
            RELEASE,
            lin("Rise curve", -1., 1., 0., Number),
            lin("Fall curve", -1., 1., 0.5, Number)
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
            lin("Sharpness", 0., 1., 0.5, Percent)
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
            log("Rate", 100., 48000., 48000., Hz),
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
    Meter "Meter" Level "Shows a level and passes it on" [AUDIO] [AUDIO] [];
    Scope "Scope" Level "Draws a signal and passes it on" [ctl("In")] [ctl("Out")] [];

    // ------------------------------------------------------------- pitch
    PitchIn "Pitch in" Pitch "Pitch of the note with glide" [] [pitch("Pitch")] [];
    Transpose "Transpose" Pitch "Moves a pitch by semitones and cents"
        [NOTE_PITCH, pitch("Octaves")] [pitch("Pitch")]
        [lin("Semitones", -48., 48., 12., Semitones), lin("Cents", -100., 100., 0., Cents)];
    Scale "Scale" Pitch "Moves a pitch to the nearest note of a scale"
        [NOTE_PITCH] [pitch("Pitch")]
        [choice("Root", ROOTS), choice("Scale", SCALES)];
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
        [] [ctl("Number"), ctl("Stack"), ctl("Random")] [];

    // ------------------------------------------------------------- maths
    Constant "Constant" Math "A steady value over a wide range"
        [] [ctl("Out")] [lin("Value", -128., 128., 1., Number)];
    Add "Add" Math "A + B" [ctl("A"), ctl("B").or(Normal::Param(0))] [ctl("Out")] [B];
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
    Power "Power" Math "A to the power of B, keeping the sign of A"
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
        [] [pitch("Pitch"), ctl("Pressure"), ctl("Timbre"), ctl("Pan")] [];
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
        )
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
        )
    }
    /// Its first input is not something to pass on while it is switched off.
    pub(super) fn generates(self) -> bool {
        match self {
            Kind::Lag | Kind::Slope | Kind::Slew | Kind::Hold => false,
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
            Kind::Sample => output == 1,
            _ => false,
        }
    }
    /// Keeps a released voice alive until it has closed.
    pub(super) fn holds(self) -> bool {
        matches!(
            self,
            Kind::Envelope | Kind::Ad | Kind::Ar | Kind::Adsr | Kind::Ahdsr | Kind::Pluck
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
        self.keys() == Some(param)
            || matches!(
                (self, param),
                (Kind::Send | Kind::Return | Kind::Sidechain, 0) | (Kind::Colour, 2)
            )
    }
    /// Steps start behind the other settings of a sequence.
    pub fn sequence(self) -> bool {
        self.family() == Family::Sequence
    }
}
