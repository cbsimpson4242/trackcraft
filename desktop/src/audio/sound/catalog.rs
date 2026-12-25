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
        _ => &[],
    }
}
/// Whether the rack blends in the dry signal. The others have no Mix, or
/// need their own dry path.
pub(super) fn blends(kind: Kind) -> bool {
    !matches!(kind, Kind::Multiband | Kind::TruePeak)
}
/// Whether a parameter only takes effect when the sound is prepared.
pub(super) fn settled(kind: Kind, p: &[f32], n: usize) -> bool {
    kind.specs()[n].fixed
        // Linear-phase crossovers are worked out in advance.
        || kind == Kind::Multiband && kit::choice(p[2]) == 1 && (3..=5).contains(&n)
}
pub(super) fn parts(kind: Kind) -> &'static [&'static str] {
    match kind {
        Kind::FreqSplit => &["Low", "Low mid", "High mid", "High"],
        Kind::HarmonicSplit => &["Harmonics", "Rest"],
        Kind::TransientSplit => &["Transients", "Tones"],
        Kind::LoudSplit => &["Loud", "Quiet"],
        _ => &[],
    }
}
/// Frames of delay through the device alone. It must depend on nothing but
/// fixed parameters, and be whole ticks.
pub(super) fn latency(kind: Kind, p: &[f32]) -> usize {
    match kind {
        Kind::CompPlus
        | Kind::Multiband
        | Kind::DeEsser
        | Kind::UpDown
        | Kind::Expander
        | Kind::TruePeak => dynamics::latency(kind, p),
        Kind::Saturator | Kind::Folder | Kind::Amp => colour::latency(p),
        Kind::FreqSplit
        | Kind::HarmonicSplit
        | Kind::TransientSplit
        | Kind::LoudSplit
        | Kind::Freeze
        | Kind::PitchPlus => spectral::latency(kind, p),
        _ => 0,
    }
}
/// Whether the device takes the channel's sidechain key.
pub(super) fn listens(kind: Kind, p: &[f32]) -> bool {
    match kind {
        Kind::CompPlus | Kind::UpDown | Kind::Expander => dynamics::listens(kind.specs(), p),
        Kind::Vocoder => kit::choice(p[2]) == 3,
        _ => false,
    }
}
/// Whether the device makes sound of its own.
pub(super) fn speaks(_: Kind) -> bool {
    false
}
/// Share of one processor core a device may take, for the tests.
#[cfg(test)]
pub(super) fn budget(kind: Kind) -> f64 {
    match kind {
        Kind::Multiband | Kind::TruePeak | Kind::ReverbPlus | Kind::Folder | Kind::Amp => 0.1,
        Kind::PitchPlus | Kind::TransientSplit => 0.12,
        _ => 0.04,
    }
}
pub(super) fn build(m: &Module) -> Box<dyn Device> {
    match m.kind {
        Kind::EqPlus => Box::new(eq::Eq::new()),
        Kind::CompPlus | Kind::UpDown | Kind::Expander => {
            Box::new(dynamics::Dynamics::new(m.kind, &m.params))
        }
        Kind::Multiband => Box::new(dynamics::Multi::new(&m.params)),
        Kind::DeEsser => Box::new(dynamics::Ess::new(&m.params)),
        Kind::TruePeak => Box::new(dynamics::Limit::new(&m.params)),
        Kind::ReverbPlus => Box::new(space::Space::new()),
        Kind::Convolver => Box::new(impulse::Hall::new(m)),
        Kind::DelayPlus | Kind::DualDelay | Kind::PingPong | Kind::FourTap => {
            Box::new(echoes::Echoes::new(m.kind))
        }
        Kind::Resonator => Box::new(echoes::Bank::new()),
        Kind::Saturator | Kind::Folder => Box::new(colour::Shaper::new(m.kind, &m.params)),
        Kind::Amp => Box::new(colour::Amplifier::new(&m.params)),
        Kind::Rotary => Box::new(rotary::Rotary::new()),
        Kind::Vocoder => Box::new(vocoder::Vocoder::new(&m.params)),
        Kind::Freeze => Box::new(spectral::Freeze::new(&m.params)),
        Kind::PitchPlus => Box::new(spectral::Shifter::new(&m.params)),
        kind => unreachable!("{kind:?} has no device"),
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
    let distance = |b: f32| (b / v.max(1e-3)).ln().abs();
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
