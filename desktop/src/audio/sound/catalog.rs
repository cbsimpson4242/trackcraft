// SPDX-License-Identifier: GPL-3.0-or-later
//! Where each kind of device finds its parameters, latency and processor.
use super::*;

pub(super) fn specs(kind: Kind) -> &'static [Spec] {
    match kind {
        Kind::EqPlus => &eq::SPECS,
        Kind::CompPlus => dynamics::COMP,
        Kind::Multiband => dynamics::MULTI,
        Kind::DeEsser => dynamics::ESS,
        Kind::UpDown => dynamics::UPDOWN,
        Kind::Expander => dynamics::EXPAND,
        Kind::TruePeak => dynamics::LIMIT,
        Kind::ReverbPlus => space::SPECS,
        Kind::Convolver => impulse::SPECS,
        Kind::DelayPlus => echoes::SINGLE,
        Kind::DualDelay => echoes::DUAL,
        Kind::PingPong => echoes::PONG,
        Kind::FourTap => echoes::FOUR,
        Kind::Resonator => echoes::RESONATORS,
        Kind::Saturator => colour::SATURATE,
        Kind::Folder => colour::FOLD,
        Kind::Amp => colour::AMP,
        Kind::Rotary => rotary::SPECS,
        Kind::Vocoder => vocoder::SPECS,
        Kind::FreqSplit => spectral::FREQ,
        Kind::HarmonicSplit => spectral::HARMONIC,
        Kind::TransientSplit => spectral::TRANSIENT,
        Kind::LoudSplit => spectral::LOUD,
        Kind::Freeze => spectral::FREEZE,
        Kind::PitchPlus => spectral::PITCH,
        Kind::Tool => tools::TOOL,
        Kind::Tone => tools::TONE,
        Kind::Scope => tools::SCOPE,
        Kind::Spectrum => tools::SPECTRUM,
        Kind::Vector => tools::VECTOR,
        Kind::Tuner => pitch::TUNER,
        Kind::Isolator => bands::ISOLATOR,
        Kind::Tilt => tones::TILT,
        Kind::Emphasis => tones::EMPHASIS,
        Kind::Nudge => place::NUDGE,
        Kind::Places => place::PLACES,
        Kind::PitchFollower => tracker::SPECS,
        Kind::FilterPair => filters::PAIR,
        Kind::Ladder => filters::LADDER,
        Kind::Comb => filters::COMB,
        Kind::Contour => &contour::SPECS,
        Kind::BandSplit => bands::SPLIT,
        Kind::HardwareFx => outboard::EFFECT,
        Kind::HardwareSynth => outboard::INSTRUMENT,
        Kind::TwoWay => bands::HALVES,
        Kind::Layer => nest::LAYER,
        Kind::Layers | Kind::Chain | Kind::MidSide | Kind::LeftRight => nest::GROUP,
        Kind::Selector => nest::SELECT,
        Kind::Corners => nest::CORNERS,
        Kind::Receiver => hosted::RECEIVER,
        Kind::Blur => blur::SPECS,
        Kind::Offset => offset::SPECS,
        Kind::Clipper => clipper::SPECS,
        Kind::Passive => passive::SPECS,
        Kind::Mids => mids::SPECS,
        Kind::VoltClock => volts::clock::SPECS,
        Kind::VoltSynth => volts::synth::SPECS,
        Kind::VoltOut => volts::out::SPECS,
        Kind::MidiControl => midi_out::control::SPECS,
        Kind::MidiProgram => midi_out::program::PROGRAM,
        Kind::MidiSong => midi_out::program::SONG,
        Kind::MidiClock => midi_out::clock::SPECS,
        Kind::ChannelKey => keyed::CHANNEL,
        _ => &[],
    }
}
/// Whether the rack blends in the dry signal. The others have no Mix, or
/// need their own dry path.
pub(super) fn blends(kind: Kind) -> bool {
    !matches!(
        kind,
        Kind::Multiband
            | Kind::TruePeak
            | Kind::Tool
            | Kind::Tone
            | Kind::Scope
            | Kind::Spectrum
            | Kind::Vector
            | Kind::Tuner
            | Kind::Isolator
            | Kind::Nudge
            | Kind::Places
            | Kind::BandSplit
            | Kind::HardwareSynth
            | Kind::TwoWay
            | Kind::Layer
            | Kind::Receiver
            | Kind::Offset
            | Kind::Clipper
            | Kind::VoltClock
            | Kind::VoltSynth
            | Kind::VoltOut
            | Kind::MidiControl
            | Kind::MidiProgram
            | Kind::MidiSong
            | Kind::MidiClock
            | Kind::ChannelKey
    )
}
/// Whether a parameter only takes effect when the sound is prepared.
pub(super) fn settled(kind: Kind, p: &[f32], n: usize) -> bool {
    kind.specs()[n].fixed
        // Linear-phase crossovers are worked out in advance.
        || kind == Kind::Multiband && kit::choice(p[2]) == 1 && (3..=5).contains(&n)
        || match kind {
            Kind::Isolator => (6..=8).contains(&n) && bands::linear(kind, p),
            Kind::BandSplit => n < 3 && bands::linear(kind, p),
            Kind::TwoWay => n < 2 && bands::linear(kind, p),
            _ => false,
        }
}
pub(super) fn parts(kind: Kind) -> &'static [&'static str] {
    match kind {
        Kind::FreqSplit => &[
            "Low", "Low mid", "High mid", "High", "Band 5", "Band 6", "Band 7", "Band 8",
        ],
        Kind::HarmonicSplit => &["Harmonics", "Rest", "Even"],
        Kind::TransientSplit => &["Transients", "Tones"],
        Kind::LoudSplit => &["Loud", "Quiet", "Middle"],
        Kind::BandSplit => &["Low", "Mid", "High"],
        Kind::TwoWay => &["Low", "High"],
        Kind::MidSide => &["Mid", "Side"],
        Kind::LeftRight => &["Left", "Right"],
        Kind::Corners => &["Bottom left", "Bottom right", "Top left", "Top right"],
        Kind::Layers | Kind::Selector => &["Layers"],
        Kind::Layer | Kind::Chain => &["Chain"],
        _ => &[],
    }
}
/// Parts the kind had from the start. Files leave later ones out while there is
/// nothing in them.
pub(super) fn first_parts(kind: Kind) -> usize {
    match kind {
        Kind::HarmonicSplit | Kind::LoudSplit => 2,
        Kind::FreqSplit => spectral::PARTS,
        kind => parts(kind).len(),
    }
}
/// Frames of delay through the device alone. It must depend on nothing but
/// fixed parameters, and be whole ticks.
pub(super) fn latency(kind: Kind, p: &[f32], rate: Rate) -> usize {
    match kind {
        Kind::CompPlus
        | Kind::Multiband
        | Kind::DeEsser
        | Kind::UpDown
        | Kind::Expander
        | Kind::TruePeak => dynamics::latency(kind, p, rate),
        Kind::Saturator | Kind::Folder | Kind::Amp => colour::latency(kind, p),
        Kind::FreqSplit
        | Kind::HarmonicSplit
        | Kind::TransientSplit
        | Kind::LoudSplit
        | Kind::Freeze
        | Kind::PitchPlus => spectral::latency(kind, p, rate),
        Kind::Isolator | Kind::BandSplit | Kind::TwoWay => bands::latency(kind, p, rate),
        Kind::Nudge => place::latency(p, rate),
        Kind::Contour => contour::latency(p, rate),
        Kind::Clipper => clipper::latency(p, rate),
        Kind::HardwareFx | Kind::HardwareSynth => outboard::latency(p, rate),
        Kind::VoltClock | Kind::VoltSynth => volts::latency(kind, p, rate),
        Kind::MidiClock => midi_out::latency(p, rate),
        _ => 0,
    }
}
/// Whether the device takes the channel's sidechain key.
pub(super) fn listens(kind: Kind, p: &[f32]) -> bool {
    match kind {
        Kind::CompPlus | Kind::UpDown | Kind::Expander => dynamics::listens(kind.specs(), p),
        Kind::Vocoder => kit::choice(p[2]) == 3,
        Kind::Ladder | Kind::FilterPair => filters::listens(kind, p),
        Kind::ChannelKey => true,
        _ => false,
    }
}
/// Whether the device follows the notes of its track.
pub(super) fn follows(kind: Kind, p: &[f32]) -> bool {
    match kind {
        Kind::Resonator => kit::choice(p[2]) > 0,
        Kind::VoltSynth => true,
        Kind::Vocoder => kit::choice(p[4]) > 0,
        Kind::Crusher => fx::crush::follows(p),
        Kind::Selector => kit::choice(p[nest::FREE]) > 0,
        Kind::Ladder | Kind::FilterPair | Kind::Comb => filters::follows(kind, p),
        _ => false,
    }
}
/// Whether the device makes sound of its own.
#[cfg(test)]
pub(super) fn speaks(kind: Kind) -> bool {
    kind == Kind::Tone
}
/// Share of one processor core a device may take, for the tests.
#[cfg(test)]
pub(super) fn budget(kind: Kind) -> f64 {
    match kind {
        Kind::Multiband | Kind::TruePeak | Kind::ReverbPlus | Kind::Folder | Kind::Amp => 0.1,
        Kind::Clipper => 0.12,
        Kind::PitchPlus | Kind::TransientSplit => 0.12,
        _ => 0.04,
    }
}
pub(super) fn build(m: &Module, rate: Rate) -> Box<dyn Device> {
    match m.kind {
        Kind::EqPlus => Box::new(eq::Eq::new()),
        Kind::CompPlus | Kind::UpDown | Kind::Expander => {
            Box::new(dynamics::Dynamics::new(m.kind, &m.params, rate))
        }
        Kind::Multiband => Box::new(dynamics::Multi::new(&m.params, rate)),
        Kind::DeEsser => Box::new(dynamics::Ess::new(&m.params, rate)),
        Kind::TruePeak => Box::new(dynamics::Limit::new(&m.params, rate)),
        Kind::ReverbPlus => Box::new(space::Space::new(rate)),
        Kind::Convolver => Box::new(impulse::Hall::new(m, rate)),
        Kind::DelayPlus | Kind::DualDelay | Kind::PingPong | Kind::FourTap => {
            Box::new(echoes::Echoes::new(m.kind, rate))
        }
        Kind::Resonator => Box::new(echoes::Bank::new(rate)),
        Kind::Saturator | Kind::Folder => Box::new(colour::Shaper::new(m.kind, &m.params, rate)),
        Kind::Amp => Box::new(colour::Amplifier::new(&m.params, rate)),
        Kind::Rotary => Box::new(rotary::Rotary::new()),
        Kind::Vocoder => Box::new(vocoder::Vocoder::new(&m.params)),
        Kind::Freeze => Box::new(spectral::Freeze::new(&m.params, rate)),
        Kind::PitchPlus => Box::new(spectral::Shifter::new(&m.params, rate)),
        Kind::Tool => Box::new(tools::Tool::new()),
        Kind::Tone => Box::new(tools::Tone::new()),
        Kind::Scope | Kind::Spectrum | Kind::Vector => Box::new(tools::Window),
        Kind::Tuner => Box::new(pitch::Tuner::new()),
        Kind::Isolator => Box::new(bands::Isolator::new(&m.params, rate)),
        Kind::Tilt | Kind::Emphasis => Box::new(tones::Shape::new(m.kind)),
        Kind::Nudge => Box::new(place::Nudge::new(&m.params, rate)),
        Kind::Places => Box::new(place::Places::new()),
        Kind::PitchFollower => Box::new(tracker::Tracker::new(rate)),
        Kind::FilterPair => Box::new(filters::Pair::new(rate)),
        Kind::Ladder => Box::new(filters::Ladder::new(rate)),
        Kind::Comb => Box::new(filters::Comb::new(rate)),
        Kind::Contour => Box::new(contour::Contour::new(&m.params, rate)),
        Kind::HardwareFx | Kind::HardwareSynth => Box::new(outboard::Outboard::new(m, rate)),
        Kind::Blur => Box::new(blur::Blur::new(rate)),
        Kind::Offset => Box::new(offset::Offset::new()),
        Kind::Clipper => Box::new(clipper::Clipper::new(&m.params, rate)),
        Kind::Passive => Box::new(passive::Passive::new()),
        Kind::Mids => Box::new(mids::Mids::new()),
        Kind::VoltClock => Box::new(volts::clock::Clock::new(m, rate)),
        Kind::VoltSynth => Box::new(volts::synth::Synth::new(m, rate)),
        Kind::VoltOut => Box::new(volts::out::Out::new()),
        Kind::MidiControl => Box::new(midi_out::control::Control::new()),
        Kind::MidiProgram => Box::new(midi_out::program::Program::new()),
        Kind::MidiSong => Box::new(midi_out::program::Setlist::new()),
        Kind::MidiClock => Box::new(midi_out::clock::MidiClock::new(m, rate)),
        Kind::ChannelKey => Box::new(keyed::ChannelKey::new()),
        kind => unreachable!("{kind:?} has no device"),
    }
}

/// The whole collection, sorted by what a device is for.
pub const FAMILIES: [(&str, &[Kind]); 10] = [
    (
        "EQ, filter",
        &[
            Kind::EqPlus,
            Kind::Eq,
            Kind::Lowpass,
            Kind::Bandpass,
            Kind::Highpass,
            Kind::Isolator,
            Kind::Tilt,
            Kind::Emphasis,
            Kind::Passive,
            Kind::Mids,
            Kind::Ladder,
            Kind::FilterPair,
            Kind::Comb,
        ],
    ),
    (
        "Dynamics",
        &[
            Kind::CompPlus,
            Kind::Multiband,
            Kind::UpDown,
            Kind::DeEsser,
            Kind::Expander,
            Kind::TruePeak,
            Kind::Compressor,
            Kind::Limiter,
            Kind::Gate,
            Kind::Transient,
            Kind::ChannelKey,
        ],
    ),
    (
        "Reverb",
        &[Kind::ReverbPlus, Kind::Convolver, Kind::Blur, Kind::Reverb],
    ),
    (
        "Delay",
        &[
            Kind::DelayPlus,
            Kind::DualDelay,
            Kind::PingPong,
            Kind::FourTap,
            Kind::Resonator,
            Kind::Echo,
        ],
    ),
    (
        "Distortion",
        &[
            Kind::Saturator,
            Kind::Folder,
            Kind::Amp,
            Kind::Clipper,
            Kind::Drive,
            Kind::Crusher,
        ],
    ),
    (
        "Modulation",
        &[
            Kind::Chorus,
            Kind::Flanger,
            Kind::Phaser,
            Kind::Tremolo,
            Kind::Rotary,
            Kind::RingMod,
        ],
    ),
    (
        "Pitch, FFT",
        &[
            Kind::PitchPlus,
            Kind::Vocoder,
            Kind::Freeze,
            Kind::Pitch,
            Kind::FreqShift,
            Kind::PitchFollower,
            Kind::Contour,
        ],
    ),
    (
        "Split",
        &[
            Kind::Split,
            Kind::FreqSplit,
            Kind::HarmonicSplit,
            Kind::TransientSplit,
            Kind::LoudSplit,
            Kind::BandSplit,
        ],
    ),
    (
        "Container",
        &[
            Kind::Chain,
            Kind::Layers,
            Kind::Selector,
            Kind::Corners,
            Kind::TwoWay,
            Kind::MidSide,
            Kind::LeftRight,
        ],
    ),
    (
        "Tools",
        &[
            Kind::Tool,
            Kind::Gain,
            Kind::Stereo,
            Kind::Tone,
            Kind::Scope,
            Kind::Spectrum,
            Kind::Vector,
            Kind::Tuner,
            Kind::Nudge,
            Kind::Places,
            Kind::Offset,
            Kind::HardwareFx,
            Kind::HardwareSynth,
            Kind::VoltClock,
            Kind::VoltSynth,
            Kind::VoltOut,
            Kind::MidiControl,
            Kind::MidiProgram,
            Kind::MidiSong,
            Kind::MidiClock,
            Kind::Receiver,
        ],
    ),
];
/// Position of a kind's family.
pub fn family(kind: Kind) -> usize {
    let kind = if kind == Kind::Layer {
        Kind::Layers
    } else {
        kind
    };
    let found = FAMILIES.iter().position(|f| f.1.contains(&kind));
    found.unwrap_or(FAMILIES.len() - 1)
}
/// The name in full, where there is room for it.
pub fn title(kind: Kind) -> &'static str {
    match kind {
        Kind::EqPlus => "Equalizer",
        Kind::CompPlus => "Compressor",
        Kind::Multiband => "Multiband compressor",
        Kind::UpDown => "Two-way dynamics",
        Kind::TruePeak => "True-peak limiter",
        Kind::ReverbPlus => "Modulated reverb",
        Kind::Convolver => "Convolution reverb",
        Kind::DelayPlus => "Delay",
        Kind::DualDelay => "Dual delay",
        Kind::PingPong => "Ping-pong delay",
        Kind::FourTap => "Four-tap delay",
        Kind::Resonator => "Resonator bank",
        Kind::Folder => "Wavefolder",
        Kind::Amp => "Amplifier and cabinet",
        Kind::Rotary => "Rotary speaker",
        Kind::FreqSplit => "Spectral band split",
        Kind::HarmonicSplit => "Harmonic split",
        Kind::TransientSplit => "Transient and tone split",
        Kind::LoudSplit => "Loud and quiet split",
        Kind::Freeze => "Spectral freeze",
        Kind::PitchPlus => "Pitch shifter",
        Kind::Tone => "Test tone",
        Kind::Scope => "Oscilloscope",
        Kind::Spectrum => "Spectrum analyser",
        Kind::Vector => "Stereo view",
        Kind::Isolator => "Three-band isolator",
        Kind::Tilt => "Tilt equalizer",
        Kind::Emphasis => "Band emphasis",
        Kind::Nudge => "Time nudge",
        Kind::Places => "Separate left and right pan",
        Kind::PitchFollower => "Pitch follower",
        Kind::FilterPair => "Two filters",
        Kind::Ladder => "Ladder filter",
        Kind::Comb => "Comb filter",
        Kind::Contour => "Drawn spectral curve",
        Kind::BandSplit => "Three-band split",
        Kind::HardwareFx => "Hardware effect",
        Kind::HardwareSynth => "Hardware instrument",
        Kind::Layers => "Effect layers",
        Kind::Selector => "Effect selector",
        Kind::TwoWay => "Two-band split",
        Kind::MidSide => "Mid and side split",
        Kind::LeftRight => "Left and right split",
        Kind::Corners => "XY effect",
        Kind::Receiver => "Audio receiver",
        Kind::Blur => "Diffusion blur",
        Kind::Offset => "Constant offset",
        Kind::Clipper => "Three-band clipper",
        Kind::Passive => "Passive low and high equalizer",
        Kind::Mids => "Passive mid equalizer",
        Kind::VoltClock => "Voltage clock",
        Kind::VoltSynth => "Voltage instrument",
        Kind::VoltOut => "Voltage out",
        Kind::MidiControl => "Controller sender",
        Kind::MidiProgram => "Program change",
        Kind::MidiSong => "Song select",
        Kind::MidiClock => "MIDI clock",
        Kind::ChannelKey => "Channel key",
        kind => kind.name(),
    }
}

/// Musical lengths in beats, for delays that may last several bars.
const LENGTHS: [(f32, &str); 27] = [
    (0.0625, "1/64"),
    (1. / 12., "1/32T"),
    (0.125, "1/32"),
    (1. / 6., "1/16T"),
    (0.1875, "1/32."),
    (0.25, "1/16"),
    (1. / 3., "1/8T"),
    (0.375, "1/16."),
    (0.5, "1/8"),
    (2. / 3., "1/4T"),
    (0.75, "1/8."),
    (1., "1 beat"),
    (4. / 3., "1/2T"),
    (1.5, "1/4."),
    (2., "2 beats"),
    (2.5, "2.5 beats"),
    (3., "3 beats"),
    (4., "4 beats"),
    (5., "5 beats"),
    (6., "6 beats"),
    (7., "7 beats"),
    (8., "8 beats"),
    (12., "12 beats"),
    (16., "16 beats"),
    (20., "20 beats"),
    (24., "24 beats"),
    (32., "32 beats"),
];
/// The musical length closest to a free one.
pub(super) fn beats(v: f32) -> f32 {
    nearest(v).0
}
pub(super) fn length(v: f32) -> String {
    nearest(v).1.into()
}
fn nearest(v: f32) -> (f32, &'static str) {
    let distance = |b: f32| (b / v.max(1e-3)).xln().abs();
    LENGTHS
        .into_iter()
        .min_by(|a, b| distance(a.0).total_cmp(&distance(b.0)))
        .unwrap_or((1., "1 beat"))
}
/// Name of a key, with cents when it lies between two.
pub(super) fn key(v: f32) -> String {
    const NAMES: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    let near = v.round();
    let name = NAMES[near.rem_euclid(12.) as usize];
    let octave = (near / 12.).floor() as i32 - 1;
    let cents = ((v - near) * 100.).round() as i32;
    if cents == 0 {
        format!("{name}{octave}")
    } else {
        format!("{name}{octave} {cents:+}c")
    }
}
