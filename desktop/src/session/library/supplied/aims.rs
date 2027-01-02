// SPDX-License-Identifier: GPL-3.0-or-later
//! What a sound of each category has to be like, in numbers. This is the one
//! place where it is written. `tests` measures every sound and holds it to this,
//! and the head of every list says at which notes.

/// A range, both ends of it counted in.
pub type Span = (f64, f64);

pub struct Aim {
    pub category: &'static str,
    /// Keys at which the sound has to be there and in tune: the lowest, the one
    /// at which everything else is measured, and the highest.
    pub keys: [u8; 3],
    /// How far its pitch may be off at each of them, in cents, and which share
    /// of it has to belong to the key. None for what has no pitch.
    pub tuned: Option<(f64, f64)>,
    /// The keys at which its loudness is measured, struck with `HARD`.
    pub chord: &'static [u8],
    /// The loudest four tenths of a second of that, in LUFS.
    pub loud: Span,
    /// Milliseconds until half of its height is reached.
    pub rise: Span,
    /// How far it has come down one second after the strike, in dB, while the
    /// key is held.
    pub fall: Span,
    /// Milliseconds from the strike until it is 40 dB below its loudest moment
    /// while the key stays down, or `EVER` where it does not fall so far.
    pub ring: Span,
    /// Milliseconds from letting go of the key until it is.
    pub end: Span,
    /// Where the weight of its spectrum may lie, in hertz.
    pub weight: Span,
    /// Below the first of these its tags call it dark, from the second on bright,
    /// and between them mellow. They cut the category into three parts that are
    /// about equal, so that each word leaves something to choose from.
    pub bright: Span,
    /// The most that may be lost where both sides are heard as one, in dB.
    pub mono: f64,
}

pub const EVER: f64 = 99_999.;

/// What its tags say about how it moves while a key is held: over by so many
/// milliseconds it is short, and if it goes up and down by so many dB of
/// `manner::stirs` it is moving. Of the others, those that come down by
/// themselves are fading, which is so many dB within a second or far enough for
/// `Aim::ring`, and the rest are still.
pub const BRIEFLY: f64 = 500.;
pub const MOVES: f64 = 1.;
pub const FADES: f64 = -10.;
/// The edges of the same three words for a drum kit, and the milliseconds from
/// which its pads ring on the mean: below that it is dry, and from there on
/// roomy or ringing.
pub const KIT_BRIGHT: Span = (900., 1_200.);
pub const KIT_RINGS: f64 = 400.;
/// Of an effect it has to be said that it makes a sound brighter or darker by a
/// quarter of an octave, and that it moves from twice the least that the word
/// needs.
pub const OWED: f64 = 0.25;

/// The velocity at which everything is measured.
pub const HARD: u8 = 100;
/// The loudest chord: eight notes around the middle key, struck as hard as can
/// be. It has to stay below full scale by so many dB.
pub const EIGHT: [i32; 8] = [-12, -5, 0, 4, 7, 11, 12, 16];
pub const ROOM: f64 = 0.3;
/// Two velocities, and how much the sound has to change between them, in dB of
/// `measure::change`.
pub const SOFT: u8 = 40;
pub const FULL: u8 = 127;
pub const STRUCK: f64 = 3.;
/// What the wheel, pressure and the slide of a finger have to change when they
/// go from nothing to all, at least two of the three.
pub const TOUCHED: f64 = 1.5;
/// What a control has to change when it is turned a quarter of its travel to
/// the side where it does more.
pub const TURN: f32 = 0.25;
pub const TURNED: f64 = 1.;
/// A control never makes it quieter than so many LUFS, wherever it stands.
/// Below this a meter of loudness takes it for silence. A cutoff is turned down
/// to a quarter of its travel for this, 110 hertz. Below that a filter is shut,
/// which is what it is for.
pub const SILENT: f64 = -70.;
/// Seconds after the key at which the last sample has to have sounded.
pub const REST: f64 = 12.;
/// The most processor time that one voice may take, as a share of the time that
/// it sounds. Nearly all stay below a fiftieth. The sampler takes three times as
/// much where it reads a sample far above its own pitch.
pub const COST: f64 = 0.12;
/// How far two sounds of one category have to lie apart, see `tests::apart`.
pub const APART: f64 = 0.7;

/// Sounds of every sort with a pitch lie in this band, so that nothing jumps when
/// one goes through the browser.
pub const LOUD: Span = (-24.5, -21.5);
/// Where the peak of a short stroke lies at least, in dB, if its loudness stays
/// below what the others have.
pub const BRIEF: f64 = -2.5;
const LOW_CHORD: &[u8] = &[36];
const CHORD: &[u8] = &[60, 64, 67, 71];

macro_rules! aim {
    ($category:literal, $keys:expr, $tuned:expr, $chord:expr, loud $loud:expr, rise $rise:expr, fall $fall:expr, ring $ring:expr, end $end:expr, weight $weight:expr, bright $bright:expr, mono $mono:expr) => {
        Aim {
            category: $category,
            keys: $keys,
            tuned: $tuned,
            chord: $chord,
            loud: $loud,
            rise: $rise,
            fall: $fall,
            ring: $ring,
            end: $end,
            weight: $weight,
            bright: $bright,
            mono: $mono,
        }
    };
}
#[rustfmt::skip]
pub const AIMS: &[Aim] = &[
    aim!("Bass", [28, 36, 48], Some((15., 0.5)), LOW_CHORD, loud LOUD, rise (0., 60.), fall (-60., 1.), ring (500., EVER), end (10., 1_500.), weight (40., 500.), bright (60., 80.), mono 2.),
    aim!("Lead", [55, 72, 84], Some((20., 0.5)), CHORD, loud LOUD, rise (0., 150.), fall (-15., 3.), ring (500., EVER), end (20., 2_500.), weight (300., 5_000.), bright (950., 1_700.), mono 3.),
    aim!("Pad", [43, 60, 76], Some((25., 0.4)), CHORD, loud LOUD, rise (60., 3_000.), fall (-12., 30.), ring (500., EVER), end (300., 9_000.), weight (150., 3_000.), bright (400., 650.), mono 4.),
    aim!("Keys", [36, 60, 84], Some((15., 0.5)), CHORD, loud LOUD, rise (0., 40.), fall (-50., 0.5), ring (300., EVER), end (0., 3_000.), weight (150., 3_000.), bright (350., 450.), mono 3.),
    aim!("Organ", [36, 60, 84], Some((15., 0.5)), CHORD, loud LOUD, rise (0., 80.), fall (-8., 3.), ring (500., EVER), end (10., 1_500.), weight (150., 3_500.), bright (350., 550.), mono 3.),
    aim!("Bell", [60, 72, 91], Some((40., 0.2)), CHORD, loud LOUD, rise (0., 30.), fall (-45., -0.5), ring (700., EVER), end (0., 9_000.), weight (400., 7_000.), bright (700., 1_300.), mono 3.),
    aim!("Pluck", [43, 60, 84], Some((15., 0.5)), CHORD, loud (-26.5, -21.5), rise (0., 30.), fall (-180., -6.), ring (90., 6_000.), end (0., 4_000.), weight (150., 4_000.), bright (400., 650.), mono 3.),
    aim!("Strings", [43, 60, 84], Some((20., 0.4)), CHORD, loud LOUD, rise (10., 900.), fall (-8., 12.), ring (500., EVER), end (60., 4_000.), weight (200., 4_000.), bright (400., 750.), mono 4.),
    aim!("Brass", [43, 60, 79], Some((20., 0.5)), CHORD, loud LOUD, rise (0., 250.), fall (-10., 3.), ring (500., EVER), end (40., 1_500.), weight (200., 3_500.), bright (350., 550.), mono 3.),
    aim!("Reed", [48, 60, 84], Some((20., 0.5)), CHORD, loud LOUD, rise (5., 200.), fall (-6., 3.), ring (500., EVER), end (30., 1_200.), weight (300., 5_000.), bright (450., 800.), mono 3.),
    aim!("Choir", [43, 60, 79], Some((25., 0.35)), CHORD, loud LOUD, rise (30., 1_500.), fall (-8., 20.), ring (500., EVER), end (100., 5_000.), weight (200., 3_500.), bright (500., 1_000.), mono 4.),
    aim!("Percussion", [36, 60, 72], None, &[60], loud (-27., -22.), rise (0., 30.), fall (-180., -6.), ring (20., 3_000.), end (0., 4_000.), weight (40., 9_000.), bright (650., 2_500.), mono 3.),
    aim!("Effect", [36, 60, 72], None, &[60], loud LOUD, rise (0., 4_000.), fall (-180., 60.), ring (60., EVER), end (0., 9_000.), weight (40., 12_000.), bright (600., 1_200.), mono 6.),
    aim!("Rhythm", [36, 60, 76], Some((25., 0.35)), CHORD, loud LOUD, rise (0., 300.), fall (-180., 30.), ring (500., EVER), end (0., 4_000.), weight (100., 5_000.), bright (350., 600.), mono 4.),
    aim!("Texture", [36, 60, 72], None, CHORD, loud LOUD, rise (0., 5_000.), fall (-15., 40.), ring (500., EVER), end (200., 10_000.), weight (60., 8_000.), bright (250., 650.), mono 5.),
];
pub fn aim(category: &str) -> Option<&'static Aim> {
    AIMS.iter().find(|a| a.category == category)
}
