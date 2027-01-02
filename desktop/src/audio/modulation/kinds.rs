// SPDX-License-Identifier: GPL-3.0-or-later
//! What the modulators that came after the first ones can be set to.
//!
//! Several of them repeat a few settings for every point, step, corner or key
//! they have. `Rows` says where those are, so that pages and keys treat them
//! all alike.
use super::{
    bend, count, share, time, volts, Input, Kind, Modulator, BOTH, CLOCK, LEAST, LENGTH, LENGTHS,
    NUMBERS, ONE, RATE, SHAPES, SIXTEENTH, STAGES, STAGE_EACH, STAGE_HEAD, START, STEPS, STEP_HEAD,
};
use crate::audio::sound::{lin, log, pick, Spec, Unit};

/// Most values one modulator gives at a time.
pub const OUTS: usize = 17;
/// Most others that one can take in.
pub const FEEDS: usize = 4;

/// Points of a drawn curve, each with its place, level and the bend of the way
/// to the next one.
pub const POINTS: usize = 64;
/// As many as the first of the two settings that count them goes up to.
pub const FEW: usize = 32;
pub const POINT_EACH: usize = 3;
/// Segments of the looped path, each with its time, level and bend.
pub const SEGMENTS: usize = 63;
pub const FEW_SEGMENTS: usize = 24;
/// Steps of the step amounts and of the note counter.
pub const SIDES: usize = 16;
pub const CORNERS: usize = 8;
/// Where the settings that repeat begin.
pub const DRAWN_HEAD: usize = 9;
pub const RESHAPE_HEAD: usize = 4;
pub const PATH_HEAD: usize = 13;
pub const BLEND_HEAD: usize = 4;
pub const SETS_HEAD: usize = 5;
pub const COUNT_HEAD: usize = 5;
pub const VOICE_HEAD: usize = 3;
pub const STACK_HEAD: usize = 3;
/// The points of its curve, behind how many there are.
pub const STACK_POINTS: usize = STACK_HEAD + SIDES + 6;

macro_rules! numbered {
    ($what:literal: $($n:literal)*) => { [$(concat!($n, " ", $what)),*] };
}
macro_rules! named {
    ($what:literal: $($n:literal)*) => { [$(concat!($what, " ", $n)),*] };
}
macro_rules! points {
    ($what:literal) => {
        numbered!($what: 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16
            17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32
            33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48
            49 50 51 52 53 54 55 56 57 58 59 60 61 62 63 64)
    };
}
macro_rules! segments {
    ($what:literal) => {
        numbered!($what: 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16
            17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32
            33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48
            49 50 51 52 53 54 55 56 57 58 59 60 61 62 63)
    };
}
macro_rules! sixteen {
    ($what:literal) => { named!($what: 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16) };
}
const _: [&str; 3] = crate::texts!["{n} Place", "Voice {n}", "Corner {n}"];
const POINT_PLACE: [&str; POINTS] = points!("Place");
const POINT_LEVEL: [&str; POINTS] = points!("Level");
const POINT_BEND: [&str; POINTS] = points!("Bend");
const PART_TIME: [&str; SEGMENTS] = segments!("Time");
const PART_LEVEL: [&str; SEGMENTS] = segments!("Level");
const PART_BEND: [&str; SEGMENTS] = segments!("Bend");
const STEP: [&str; SIDES] = sixteen!("Step");
const CHANNEL: [&str; SIDES] = sixteen!("Channel");
const VOICE: [&str; SIDES] = sixteen!("Voice");
const CORNER: [&str; CORNERS] = named!("Corner": 1 2 3 4 5 6 7 8);
pub const NOTES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];
/// The names of outputs behind a first one.
const fn after<const N: usize, const M: usize>(
    first: &'static str,
    rest: &[&'static str; N],
) -> [&'static str; M] {
    let mut out = [first; M];
    let mut i = 0;
    while i < N {
        out[i + 1] = rest[i];
        i += 1;
    }
    out
}
const PITCH_OUTS: [&str; 13] = after("Value", &NOTES);
const CHANNEL_OUTS: [&str; 17] = after("Value", &CHANNEL);
const VOICE_OUTS: [&str; 17] = after("Value", &VOICE);
const BLEND_OUTS: [&str; 9] = after("Blend", &CORNER);

const fn amount(name: &'static str, default: f32) -> Spec {
    lin(name, -1., 1., default, Unit::Percent)
}
/// From zero up to `n`.
const fn upto(n: usize) -> &'static [&'static str] {
    NUMBERS.split_at(n + 1).0
}
/// How a curve is drawn when nobody has drawn it yet: a peak, or a line from
/// one corner to the other.
///
/// Behind the points stands how many more of them there are than the first
/// setting says.
const fn curve<const N: usize>(mut out: [Spec; N], peak: bool) -> [Spec; N] {
    let skip = N - 1 - POINTS * POINT_EACH;
    out[N - 1] = pick("More points", upto(POINTS - FEW), 0);
    let mut i = 0;
    while i < POINTS {
        let (place, level) = match (i, peak) {
            (0, _) => (0., 0.),
            (1, true) => (0.5, 1.),
            (_, true) => (1., 0.),
            _ => (1., 1.),
        };
        out[skip + i * POINT_EACH] = share(POINT_PLACE[i], place);
        out[skip + i * POINT_EACH + 1] = share(POINT_LEVEL[i], level);
        out[skip + i * POINT_EACH + 2] = bend(POINT_BEND[i], 0.);
        i += 1;
    }
    out
}
const DRAWN: &[Spec] = &{
    let mut out = [const { share("", 0.) }; DRAWN_HEAD + POINTS * POINT_EACH + 1];
    out[0] = pick("Points", count(FEW), 2);
    out[1] = CLOCK;
    out[2] = RATE;
    out[3] = LENGTH;
    out[4] = share("Phase", 0.);
    out[5] = BOTH;
    out[6] = pick(
        "Start",
        &["With the song", "With each note", "Anywhere for each note"],
        0,
    )
    .fixed();
    out[7] = pick("Play", &["Over and over", "Once", "There and back"], 0);
    out[8] = time("Smooth", 1_000., LEAST);
    curve(out, true)
};
const RESHAPE: &[Spec] = &{
    let mut out = [const { share("", 0.) }; RESHAPE_HEAD + POINTS * POINT_EACH + 1];
    out[0] = pick("Points", count(FEW), 1);
    out[1] = pick("Take in", &["Another modulator", "The key", "Velocity"], 0).fixed();
    out[2] = pick("Reads", &["Both sides", "One side"], 0);
    out[3] = BOTH;
    curve(out, false)
};
const PATH: &[Spec] = &{
    let mut out = [const { share("", 0.) }; PATH_HEAD + SEGMENTS * STAGE_EACH + 3];
    out[0] = pick("Segments", count(FEW_SEGMENTS), 3);
    out[1] = share("Start level", 0.);
    out[2] = pick("Times", &["As written", "With the tempo"], 0);
    out[3] = log("Time scale", 0.05, 20., 1., Unit::Number);
    out[4] = pick("Loop", &["Off", "While held", "Always"], 0);
    out[5] = pick("Loop way", &["Forward", "There and back"], 0);
    out[6] = pick("Loop from", count(FEW_SEGMENTS), 0);
    out[7] = pick("Loop to", count(FEW_SEGMENTS), 3);
    out[8] = pick("Key up", &["Release", "Play on"], 0);
    out[9] = time("Release", 20_000., 300.);
    out[10] = bend("Release bend", -0.5);
    out[11] = pick(
        "Start",
        &[
            "With each note",
            "With the first of several",
            "With the song",
        ],
        0,
    )
    .fixed();
    out[12] = ONE;
    let levels = [1., 0.4, 0.8, 0.];
    let mut i = 0;
    while i < SEGMENTS {
        let at = PATH_HEAD + i * STAGE_EACH;
        out[at] = time(PART_TIME[i], 20_000., 200.);
        out[at + 1] = share(PART_LEVEL[i], levels[i % 4]);
        out[at + 2] = bend(PART_BEND[i], 0.);
        i += 1;
    }
    let at = PATH_HEAD + SEGMENTS * STAGE_EACH;
    let more = upto(SEGMENTS - FEW_SEGMENTS);
    out[at] = pick("More segments", more, 0);
    out[at + 1] = pick("Loop from later", more, 0);
    out[at + 2] = pick("Loop to later", more, 0);
    out
};
/// Families of shapes that the scan goes through.
pub const SETS: [&str; 8] = [
    "Plain shapes",
    "Harmonics",
    "Pulse widths",
    "Stairs",
    "Folded sine",
    "Leaning saws",
    "Bounces",
    "Smooth random",
];
const SCAN: &[Spec] = &[
    pick("Set", &SETS, 0),
    share("Position", 0.),
    CLOCK,
    RATE,
    LENGTH,
    share("Phase", 0.),
    BOTH,
    START,
    time("Smooth", 1_000., LEAST),
    pick("Blend", crate::audio::modular::dsp::BLENDS, 0),
];
const VIBRATO: &[Spec] = &[
    pick("Style", &["Vibrato", "Tremolo"], 0),
    pick("Shape", &["Sine", "Triangle", "Square"], 0),
    CLOCK,
    log("Rate", 0.01, 50., 5.5, Unit::Hz),
    pick("Length", &LENGTHS, SIXTEENTH),
    time("Delay", 10_000., 300.),
    time("Fade in", 10_000., 400.),
    share("Depth", 1.),
    share("By pressure", 0.),
];
const SWUNG: &[Spec] = &[
    pick("Shape", &SHAPES, 0),
    LENGTH,
    pick("Repeats", count(16), 0),
    lin("Swing", 0., 0.75, 0.33, Unit::Percent),
    pick("Swung", &["1/16", "1/8"], 1),
    pick("Swing of", &["This setting", "The track", "The song"], 0).fixed(),
    share("Phase", 0.),
    lin("Width", 0.01, 0.99, 0.5, Unit::Percent),
    BOTH,
    START,
];
const AFTER: &[Spec] = &[
    time("Attack", 20_000., 5.),
    time("Hold", 20_000., 50.),
    time("Decay", 20_000., 300.),
    bend("Attack bend", 0.),
    bend("Fall bend", -0.5),
];
const CUE: &[Spec] = &[
    time("Attack", 20_000., 5.),
    time("Decay", 20_000., 200.),
    share("Sustain", 0.5),
    time("Release", 20_000., 300.),
    bend("Attack bend", 0.),
    bend("Fall bend", -0.5),
    time("Delay", 5_000., LEAST),
    share("By velocity", 0.),
];
const RAMP: &[Spec] = &[
    pick(
        "Start",
        &["When playing starts", "With each note", "With the song"],
        0,
    )
    .fixed(),
    pick("Count in", &["Time", "Beats"], 0),
    log("Time", 1., 120_000., 1_000., Unit::Ms),
    pick("Length", &LENGTHS, 16),
    pick("Lengths", count(64), 0),
    time("Delay", 60_000., LEAST),
    bend("Bend", 0.),
    pick("Direction", &["Up", "Down"], 0),
    pick("Play", &["Once", "Over and over"], 0),
    ONE,
];
const BLEND: &[Spec] = &{
    let mut out = [const { amount("", 1.) }; BLEND_HEAD + CORNERS];
    out[0] = pick("Corners", &["Four", "Eight"], 0);
    out[1] = pick("Layout", &["In a line", "On a plane"], 1);
    out[2] = share("Across", 0.5);
    out[3] = share("Up", 0.5);
    let mut i = 0;
    while i < CORNERS {
        out[BLEND_HEAD + i] = amount(CORNER[i], 1.);
        i += 1;
    }
    out
};
const DIRECTIONS: Spec = pick(
    "Direction",
    &["Forward", "Backward", "There and back", "Random"],
    0,
);
const STEPPED: &[Spec] = &{
    let mut out = [const { amount("", 1.) }; SETS_HEAD + SIDES];
    out[0] = pick("Steps", count(SIDES), 7);
    out[1] = pick(
        "Goes on",
        &[
            "With the song",
            "From each note",
            "Once for each note",
            "With a modulator",
        ],
        0,
    )
    .fixed();
    out[2] = pick("Length", &LENGTHS, SIXTEENTH);
    out[3] = time("Glide time", 5_000., LEAST);
    out[4] = DIRECTIONS;
    let mut i = 0;
    while i < SIDES {
        out[SETS_HEAD + i] = amount(STEP[i], 1.);
        i += 1;
    }
    out
};
const SIGNAL: &[Spec] = &[
    pick("Listen to", &["Own sound", "Another track"], 0).fixed(),
    lin("Gain", -24., 48., 0., Unit::Db),
    pick("Filter", &["Off", "Low-pass"], 0),
    log("Cutoff", 20., 20_000., 200., Unit::Hz),
    pick("Keeps", &["Both sides", "Its size"], 0),
];
const UP: Spec = pick("Key up", &["Stays", "Back to nothing"], 0);
const PITCHES: &[Spec] = &{
    let mut out = [const { amount("", 1.) }; 14];
    let mut i = 0;
    while i < 12 {
        out[i] = amount(NOTES[i], 1.);
        i += 1;
    }
    out[12] = time("Smooth", 5_000., LEAST);
    out[13] = UP;
    out
};
const COUNTER: &[Spec] = &{
    let mut out = [const { share("", 0.) }; COUNT_HEAD + SIDES];
    out[0] = pick("Steps", count(SIDES), 7);
    out[1] = pick("Values", &["Even", "Drawn"], 0);
    out[2] = pick("Notes each", count(16), 0);
    out[3] = DIRECTIONS;
    out[4] = ONE;
    let mut i = 0;
    while i < SIDES {
        out[COUNT_HEAD + i] = share(STEP[i], i as f32 / 15.);
        i += 1;
    }
    out
};
const CHANNELS: &[Spec] = &{
    let mut out = [const { amount("", 1.) }; SIDES + 3];
    let mut i = 0;
    while i < SIDES {
        out[i] = amount(CHANNEL[i], 1.);
        i += 1;
    }
    out[SIDES] = time("Smooth", 5_000., LEAST);
    out[SIDES + 1] = UP;
    out[SIDES + 2] = pick("Where unknown", count(SIDES), 0);
    out
};
const NUMBER: &[Spec] = &{
    let mut out = [const { amount("", 1.) }; VOICE_HEAD + SIDES + 1];
    const OVER: &[&str] = &["Notes", "Stacked voices", "Both"];
    out[VOICE_HEAD + SIDES] = pick("Spreads over", OVER, 0);
    out[0] = pick("Counts", &["Place in the chord", "Notes in turn"], 0);
    out[1] = pick("Voices", count(SIDES), 3);
    out[2] = pick(
        "Spread",
        &["One side", "Both sides", "Halves", "Fractions", "Drawn"],
        1,
    );
    let mut i = 0;
    while i < SIDES {
        out[VOICE_HEAD + i] = amount(VOICE[i], 1.);
        i += 1;
    }
    out
};
/// The first voices lie far apart, however few there are.
const STACKED: &[Spec] = &{
    let mut out = [const { amount("", 0.) }; STACK_POINTS + POINTS * POINT_EACH + 1];
    out[0] = pick("Spread", super::spreads::FIRST, 0);
    out[1] = pick("Random", &["Always the same", "New each note"], 0);
    out[2] = pick("Seed", count(100), 0);
    const LEVELS: [f32; SIDES] = [
        -1., 1., 0., -0.5, 0.5, -0.75, 0.75, -0.25, 0.25, -0.9, 0.9, -0.6, 0.6, -0.4, 0.4, 0.1,
    ];
    let mut i = 0;
    while i < SIDES {
        out[STACK_HEAD + i] = amount(VOICE[i], LEVELS[i]);
        i += 1;
    }
    out[STACK_HEAD + SIDES] = pick("More spreads", super::spreads::MORE, 0).later();
    let at = STACK_HEAD + SIDES + 1;
    out[at] = log("Exponent", 0.25, 4., 2., Unit::Number).later();
    out[at + 1] = amount("Each voice", 0.1).later();
    out[at + 2] = lin("Rounds", 0.25, 8., 1., Unit::Number).later();
    out[at + 3] = share("Phase", 0.).later();
    out[at + 4] = pick("Points", count(FEW), 1);
    let mut out = curve(out, false);
    i = at + 4;
    while i < out.len() {
        out[i].later = true;
        i += 1;
    }
    out
};
/// The points of the curve over the keys, behind how many there are.
pub const KEY_POINT_MOST: usize = 8;
pub const KEY_POINTS: usize = 4;
pub(super) const KEYED: &[Spec] = &{
    let mut out = [const { share("", 0.).later() }; KEY_POINTS + KEY_POINT_MOST * POINT_EACH];
    (out[0], out[1]) = (super::CENTRE, super::SPAN);
    out[2] = pick("Value from", &["Centre and span", "Drawn curve"], 0).later();
    out[3] = pick("Points", count(KEY_POINT_MOST), 1).later();
    let mut i = 0;
    while i < KEY_POINT_MOST {
        let at = KEY_POINTS + i * POINT_EACH;
        let end = if i == 0 { 0. } else { 1. };
        out[at] = share(POINT_PLACE[i], end).later();
        out[at + 1] = share(POINT_LEVEL[i], end).later();
        out[at + 2] = bend(POINT_BEND[i], 0.).later();
        i += 1;
    }
    out
};
/// Knobs of the project that every track can read.
pub const KNOBS: usize = 8;
const GLOBAL: &[Spec] = &[
    pick("Knob", count(KNOBS), 0).fixed(),
    ONE,
    time("Smooth", 5_000., 5.),
];
/// Which module counts from one, and nought is the first there is.
const OFFERED: &[Spec] = &[
    lin("Module", 0., 65_535., 0., Unit::Number).fixed(),
    ONE,
    time("Smooth", 5_000., 5.),
];
/// How far any of the curves goes. It is only there for voices to know.
const CARRIED: &[Spec] = &[lin("Reach", 0., 1., 1., Unit::Percent).fixed()];
const SONG: &[Spec] = &[
    pick("Bars", count(64), 0),
    lin("Tempo from", 30., 300., 60., Unit::Number),
    lin("Tempo to", 30., 300., 180., Unit::Number),
    ONE,
];
const HOLD: &[Spec] = &[
    pick(
        "Sample",
        &["At a rate", "With each note", "When triggered"],
        0,
    )
    .fixed(),
    CLOCK,
    log("Rate", 0.01, 50., 4., Unit::Hz),
    pick("Length", &LENGTHS, SIXTEENTH),
    time("Smooth", 5_000., LEAST),
];
const SELECT: &[Spec] = &[
    share("Choice", 0.),
    pick("Choices", NUMBERS.split_at(2).1.split_at(3).0, 2),
    pick("Between", &["Switch", "Fade"], 0),
    time("Smooth", 5_000., LEAST),
];
const MIX: &[Spec] = &[
    amount("Level 1", 1.),
    amount("Level 2", 1.),
    amount("Level 3", 1.),
    amount("Level 4", 1.),
    pick("Sum", &[crate::lang::twice::MATHS_ADD, "Average"], 0),
];
const COMPARE: &[Spec] = &[
    amount("Threshold", 0.5),
    share("Gap", 0.1),
    pick("On when", &["Above", "Below"], 0),
    time("Rise", 10_000., LEAST),
    time("Fall", 10_000., LEAST),
];
const TOGGLE: &[Spec] = &[
    pick("Turn with", &["Notes", "A modulator"], 0).fixed(),
    pick("Every", count(16), 0),
    pick("Begins", &["Off", "On"], 0),
    time("Rise", 10_000., LEAST),
    time("Fall", 10_000., LEAST),
];
const CONTROL: &[Spec] = &[
    amount("Mode", 0.),
    amount("Glide", 0.),
    amount("Detune", 0.),
    pick(
        "Detune by",
        &["All alike", "Velocity", "Place in the chord"],
        0,
    )
    .fixed(),
];

/// Settings that come once for each point, step, corner or key.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rows {
    /// What one of them is called.
    pub one: &'static str,
    /// The first of them, and how many settings each has.
    pub head: usize,
    pub each: usize,
    pub most: usize,
    /// What the settings of one are called.
    pub labels: &'static [&'static str],
    /// The one that is drawn as a level.
    pub level: usize,
    /// The setting that says how many are in use, less one.
    pub count: usize,
}
const LEVEL: &[&str] = &["Level"];
const POINT: &[&str] = &["Place", "Level", "Bend"];
impl Kind {
    pub fn rows(self) -> Option<Rows> {
        let row = |one, head, most, labels: &'static [&'static str]| {
            Some(Rows {
                one,
                head,
                each: labels.len(),
                most,
                labels,
                level: usize::from(labels.len() > 1),
                count: 0,
            })
        };
        const PART: &[&str] = &["Time", "Level", "Bend"];
        match self {
            Kind::Steps => row("Step", STEP_HEAD, STEPS, LEVEL),
            Kind::Stages => row("Stage", STAGE_HEAD, STAGES, PART),
            Kind::Drawn => row("Point", DRAWN_HEAD, POINTS, POINT),
            Kind::Reshape => row("Point", RESHAPE_HEAD, POINTS, POINT),
            Kind::Path => row("Segment", PATH_HEAD, SEGMENTS, PART),
            Kind::Blend => row("Corner", BLEND_HEAD, CORNERS, LEVEL),
            Kind::Sets => row("Step", SETS_HEAD, SIDES, LEVEL),
            Kind::Pitches => row("Note", 0, 12, LEVEL),
            Kind::Count => row("Step", COUNT_HEAD, SIDES, LEVEL),
            Kind::Channel => row("Channel", 0, SIDES, LEVEL),
            Kind::Voice => row("Voice", VOICE_HEAD, SIDES, LEVEL),
            Kind::Stack => row("Voice", STACK_HEAD, SIDES, LEVEL),
            _ => None,
        }
    }
    /// Its curve is made of points that lie anywhere.
    pub fn drawn(self) -> bool {
        matches!(self, Kind::Drawn | Kind::Reshape)
    }
    /// The points that it has besides, for a curve that a setting asks for.
    pub fn points(self) -> Option<Rows> {
        let row = |head, most, count| {
            Some(Rows {
                one: "Point",
                head,
                each: POINT_EACH,
                most,
                labels: POINT,
                level: 1,
                count,
            })
        };
        match self {
            Kind::Stack => row(STACK_POINTS, POINTS, STACK_POINTS - 1),
            Kind::Key => row(KEY_POINTS, KEY_POINT_MOST, KEY_POINTS - 1),
            _ => None,
        }
    }
    /// Each line of its curve can go a way of its own.
    pub fn lined(self) -> bool {
        self.drawn() || self == Kind::Path || self.points().is_some()
    }
    /// Names of the others it takes in.
    pub fn feeds(self) -> &'static [&'static str] {
        match self {
            Kind::Maths => &["First", "Second"],
            Kind::Select | Kind::Mix => &["First", "Second", "Third", "Fourth"],
            Kind::Hold => &["Input", "Trigger"],
            Kind::Reshape | Kind::Compare | Kind::Formula => &["Input"],
            Kind::Sets | Kind::Toggle | Kind::Ramp => &["Trigger"],
            _ => &[],
        }
    }
    /// It hears or reads something that a whole track shares, so that a note
    /// never has one of its own.
    pub fn whole(self) -> bool {
        matches!(
            self,
            Kind::Follower
                | Kind::Cue
                | Kind::Signal
                | Kind::Global
                | Kind::Song
                | Kind::Offered
                | Kind::VoltIn
        )
    }
    /// Another track can be chosen for it to listen to.
    pub fn listens(self) -> bool {
        matches!(self, Kind::Follower | Kind::Cue | Kind::Signal)
    }
    /// The same, for its sound.
    pub fn hears_sound(self) -> bool {
        matches!(self, Kind::Follower | Kind::Signal)
    }
    pub(super) fn later(self) -> Option<(&'static str, &'static str, &'static [Spec])> {
        Some(match self {
            Kind::Drawn => (
                "Drawn LFO",
                "Repeats a curve of up to 64 points that you draw",
                DRAWN,
            ),
            Kind::Path => (
                "Path",
                "Up to 63 segments with times, levels and bends, looped or not",
                PATH,
            ),
            Kind::Scan => (
                "Shape scan",
                "An LFO that moves through a set of shapes",
                SCAN,
            ),
            Kind::Vibrato => (
                "Vibrato",
                "Sets in after a while with every note, or with pressure",
                VIBRATO,
            ),
            Kind::Swung => (
                "Swing LFO",
                "Divides the beat, with every second part late",
                SWUNG,
            ),
            Kind::After => (
                "Key-up envelope",
                "Rises and falls when a key comes up",
                AFTER,
            ),
            Kind::Cue => (
                "Track notes",
                "An envelope that the notes of another track start",
                CUE,
            ),
            Kind::Ramp => (
                "Ramp",
                "Goes from one end to the other, once or again",
                RAMP,
            ),
            Kind::Blend => (
                "Blend",
                "Four or eight values, mixed by one or two positions",
                BLEND,
            ),
            Kind::Sets => (
                "Step amounts",
                "Every step moves each of its settings by an amount of its own",
                STEPPED,
            ),
            Kind::Signal => (
                "Sound wave",
                "The sound itself, as fast as it is where a setting can follow",
                SIGNAL,
            ),
            Kind::Pitches => (
                "Note names",
                "An amount for each of the twelve notes of an octave",
                PITCHES,
            ),
            Kind::Count => ("Note count", "Goes a step on with every note", COUNTER),
            Kind::Channel => (
                "Channel",
                "An amount for each MIDI channel that a note can come from",
                CHANNELS,
            ),
            Kind::Voice => ("Voice number", "Spreads the notes of a chord apart", NUMBER),
            Kind::Reshape => (
                "Reshape",
                "Bends a modulator, the key or velocity through a drawn curve",
                RESHAPE,
            ),
            Kind::Global => (
                "Project knob",
                "One of eight knobs that all tracks share",
                GLOBAL,
            ),
            Kind::Song => (
                "Song",
                "Where the song is: position, bar, beat, tempo, and fills",
                SONG,
            ),
            Kind::Hold => (
                "Sample and hold",
                "Takes a value from another modulator and keeps it",
                HOLD,
            ),
            Kind::Select => ("One of four", "Chooses between four modulators", SELECT),
            Kind::Mix => ("Mix of four", "Adds four modulators at their levels", MIX),
            Kind::Compare => (
                "Threshold",
                "On while another modulator is beyond a level",
                COMPARE,
            ),
            Kind::Toggle => (
                "Toggle",
                "Turns on and off again with every so many triggers",
                TOGGLE,
            ),
            Kind::Voicing => (
                "Voice control",
                "Moves how the instrument shares voices, glides and detunes",
                CONTROL,
            ),
            Kind::Offered => (
                "Patch value",
                "What a Value out module of the track's patch offers",
                OFFERED,
            ),
            Kind::Stack => (
                "Stack position",
                "A value of its own for each stacked voice",
                STACKED,
            ),
            Kind::Fader => (
                "Crossfader",
                "One knob that turns one thing down while another comes up",
                super::shaping::FADER,
            ),
            Kind::Formula => (
                "Polynomial",
                "Bends a modulator, the key or velocity by numbers you type",
                super::shaping::FORMULA,
            ),
            Kind::Slice => (
                "Slice values",
                "Three values that you give each slice of a sampler zone",
                &[BOTH],
            ),
            Kind::VoltIn => (
                "Voltage in",
                "What gear sends to an input of the audio device",
                volts::SPECS,
            ),
            Kind::Carried => (
                "Event curves",
                "Curves that notes and events carry along",
                CARRIED,
            ),
            _ => return None,
        })
    }
    /// Settings that it had before those of the last round.
    pub fn known_settings(self) -> usize {
        self.specs().len()
            - match self {
                Kind::Drawn | Kind::Reshape | Kind::Voice => 1,
                Kind::Path => 3,
                Kind::Follower => 6,
                _ => 0,
            }
    }
    pub fn outputs(self) -> &'static [&'static str] {
        match self {
            Kind::Pad => &["Across", "Up"],
            Kind::Blend => &BLEND_OUTS,
            Kind::Sets => &STEP,
            Kind::Pitches => &PITCH_OUTS,
            Kind::Channel => &CHANNEL_OUTS,
            Kind::Voice => &VOICE_OUTS,
            Kind::Song => &["Song", "Bars", "Beat", "Tempo", "Playing", "Fill"],
            Kind::Voicing => &["Mode", "Glide", "Detune"],
            Kind::Fader => &super::shaping::FADE_OUTS,
            Kind::Slice => &["Value 1", "Value 2", "Value 3"],
            _ => &["Output"],
        }
    }
}
impl Modulator {
    /// Another modulator it takes in, by place.
    pub fn input(&self, i: usize) -> Option<Input> {
        let all = self.inputs.iter().chain(&self.more);
        all.copied().nth(i).flatten()
    }
    pub(super) fn input_mut(&mut self, i: usize) -> Option<&mut Option<Input>> {
        self.inputs.iter_mut().chain(&mut self.more).nth(i)
    }
    /// All of them.
    pub fn fed(&self) -> impl Iterator<Item = Input> + '_ {
        self.inputs.iter().chain(&self.more).copied().flatten()
    }
    pub(crate) fn fed_mut(&mut self) -> impl Iterator<Item = &mut Option<Input>> + '_ {
        self.inputs.iter_mut().chain(&mut self.more)
    }
    /// Whether it follows a curve of points that can be drawn, as it is set now.
    pub fn drawn(&self) -> bool {
        match self.kind {
            Kind::Stack => super::spreads::way(&self.params) == super::spreads::CURVE,
            Kind::Key => self.param(2) >= 0.5,
            kind => kind.drawn(),
        }
    }
    /// The settings that repeat and count now.
    pub fn rows(&self) -> Option<Rows> {
        match self.kind.points() {
            Some(rows) if self.drawn() => Some(rows),
            _ => self.kind.rows(),
        }
    }
    /// How many of the settings that repeat are in use.
    pub fn used(&self) -> usize {
        let Some(rows) = self.rows() else {
            return 0;
        };
        match self.kind {
            _ if self.drawn() => {
                let more = match rows.most > FEW {
                    true => self.param(rows.head + rows.each * rows.most) as usize,
                    false => 0,
                };
                (self.param(rows.count) as usize + 1 + more).min(rows.most)
            }
            Kind::Pitches | Kind::Channel | Kind::Stack => rows.most,
            Kind::Blend => [4, 8][usize::from(self.param(0) >= 0.5)],
            Kind::Voice => self.param(1) as usize + 1,
            Kind::Path => {
                let more = self.param(rows.head + rows.each * rows.most) as usize;
                (self.param(0) as usize + 1 + more).min(rows.most)
            }
            _ => (self.param(0) as usize + 1).min(rows.most),
        }
    }
    /// Whether each note has one of its own, for the later kinds.
    pub(super) fn noted_later(&self) -> bool {
        let is = |i: usize, v: f32| self.param(i) == v;
        match self.kind {
            Kind::Vibrato | Kind::After | Kind::Pitches | Kind::Count => true,
            Kind::Channel | Kind::Voice | Kind::Stack | Kind::Slice | Kind::Carried => true,
            Kind::Drawn => !is(6, 0.),
            Kind::Path => !is(11, 2.),
            Kind::Scan => is(7, 1.),
            Kind::Swung => is(9, 1.),
            Kind::Ramp => is(0, 1.),
            Kind::Sets => is(1, 1.) || is(1, 2.),
            Kind::Reshape => !is(1, 0.),
            Kind::Formula => !is(0, 0.),
            Kind::Hold => is(0, 1.),
            Kind::Toggle => is(0, 0.),
            Kind::Voicing => !is(3, 0.),
            _ => false,
        }
    }
    /// Whether what it gives lies on both sides of nothing.
    pub fn both(&self) -> bool {
        let two = |i: usize| self.param(i) < 0.5;
        match self.kind {
            Kind::Lfo => two(6),
            Kind::Steps | Kind::Random => two(4),
            Kind::Pad | Kind::Fader | Kind::Formula => two(2),
            Kind::Macro | Kind::Global | Kind::Offered => two(1),
            Kind::Slice => two(0),
            Kind::Midi => self.param(0) == 1.,
            Kind::Key | Kind::Timbre | Kind::Maths => true,
            Kind::Drawn => two(5),
            Kind::Path => two(12),
            Kind::Scan => two(6),
            Kind::Swung => two(8),
            Kind::Ramp => two(9),
            Kind::Count => two(4),
            Kind::VoltIn => two(1),
            Kind::Reshape | Kind::Song => two(3),
            Kind::Signal => two(4),
            Kind::Vibrato | Kind::Blend | Kind::Sets | Kind::Pitches => true,
            Kind::Channel | Kind::Voice | Kind::Voicing | Kind::Stack => true,
            Kind::Hold | Kind::Select | Kind::Mix | Kind::Carried => true,
            _ => false,
        }
    }
    // ------------------------------------------------------- points of a curve

    /// Say how many points or segments there are. What nobody sees goes back to
    /// where it began, and is not stored.
    pub(crate) fn use_points(&mut self, n: usize) {
        let few = match self.kind {
            Kind::Path => FEW_SEGMENTS,
            _ => FEW,
        };
        let Some(rows) = self.rows() else {
            return;
        };
        let end = rows.head + rows.each * rows.most;
        self.params[rows.count] = n.clamp(1, few) as f32 - 1.;
        if rows.most > few {
            self.params[end] = n.saturating_sub(few) as f32;
        }
        let specs = self.kind.specs();
        let all = self.params.iter_mut().zip(specs);
        for (v, s) in all.take(end).skip(rows.head + rows.each * n) {
            *v = s.default;
        }
        self.ways.cut(n);
    }
    /// The curve that goes through its points, at a place.
    pub fn traced(&self, x: f32) -> f32 {
        let head = self.rows().map_or(0, |r| r.head);
        let mut ways = [0.; POINTS];
        for (to, way) in ways.iter_mut().zip(self.ways.codes()) {
            *to = way;
        }
        super::kernel::lined(&self.params[head..], &ways, self.used(), x)
    }
    /// Place, level and bend of a point.
    pub fn point(&self, i: usize) -> [f32; 3] {
        let head = self.rows().map_or(0, |r| r.head) + i * POINT_EACH;
        [0, 1, 2].map(|k| self.param(head + k))
    }
    /// Where a point can stand: on a key, if that is what the curve goes over.
    fn stop(&self, place: f32) -> f32 {
        match self.kind {
            Kind::Key => super::keyed::snapped(place),
            _ => place.clamp(0., 1.),
        }
    }
    /// Add a point where the curve is, or at a level. Returns its place among
    /// the others, or None if there are as many as fit.
    pub fn point_add(&mut self, place: f32, level: Option<f32>) -> Option<usize> {
        let rows = self.rows().filter(|_| self.drawn())?;
        let n = self.used();
        if n >= rows.most {
            return None;
        }
        let place = self.stop(place);
        let here = self.traced(place);
        let at = (0..n).position(|i| self.point(i)[0] > place).unwrap_or(n);
        let from = rows.head + at * POINT_EACH;
        let end = rows.head + n * POINT_EACH;
        self.params[from..end + POINT_EACH].rotate_right(POINT_EACH);
        self.params[from] = place;
        self.params[from + 1] = level.unwrap_or(here).clamp(0., 1.);
        self.params[from + 2] = 0.;
        self.ways.insert(at);
        self.use_points(n + 1);
        Some(at)
    }
    /// Take a point out. A curve keeps two of them.
    pub fn point_remove(&mut self, i: usize) -> bool {
        let Some(rows) = self.rows().filter(|_| self.drawn()) else {
            return false;
        };
        let n = self.used();
        if n <= 2 || i >= n {
            return false;
        }
        let from = rows.head + i * POINT_EACH;
        let end = rows.head + n * POINT_EACH;
        self.params[from..end].rotate_left(POINT_EACH);
        self.ways.remove(i);
        self.use_points(n - 1);
        true
    }
    /// Move a point, between those beside it.
    pub fn point_move(&mut self, i: usize, place: f32, level: f32) {
        let Some(rows) = self.rows().filter(|_| self.drawn()) else {
            return;
        };
        let n = self.used();
        if i >= n {
            return;
        }
        let low = i.checked_sub(1).map_or(0., |j| self.point(j)[0]);
        let high = if i + 1 < n { self.point(i + 1)[0] } else { 1. };
        let at = rows.head + i * POINT_EACH;
        self.params[at] = self.stop(place).clamp(low, high.max(low));
        self.params[at + 1] = level.clamp(0., 1.);
    }
}
