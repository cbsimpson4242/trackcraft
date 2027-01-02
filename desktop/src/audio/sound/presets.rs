// SPDX-License-Identifier: GPL-3.0-or-later
//! Factory settings for the devices of the collection. Only what differs from
//! a new device is listed.
use super::*;

type Preset = (&'static str, &'static [(&'static str, f32)]);

pub fn list(kind: Kind) -> &'static [Preset] {
    match kind {
        Kind::EqPlus => &[
            (
                "Clear voice",
                &[
                    ("1 Type", 4.),
                    ("1 Freq", 90.),
                    ("1 Slope", 3.),
                    ("3 Freq", 280.),
                    ("3 Gain", -2.5),
                    ("3 Q", 1.2),
                    ("5 Freq", 3200.),
                    ("5 Gain", 2.),
                    ("6 Freq", 10000.),
                    ("6 Gain", 3.),
                ],
            ),
            (
                "Brighter as a whole",
                &[("4 Shape", 1.), ("4 Freq", 900.), ("4 Gain", 3.)],
            ),
            (
                "Kick shape",
                &[
                    ("2 Freq", 60.),
                    ("2 Gain", 4.),
                    ("3 Freq", 350.),
                    ("3 Gain", -6.),
                    ("3 Q", 1.),
                    ("5 Freq", 3500.),
                    ("5 Gain", 4.),
                    ("5 Q", 1.4),
                ],
            ),
            (
                "Bass mono, wide air",
                &[
                    ("1 Type", 4.),
                    ("1 Freq", 120.),
                    ("1 Slope", 3.),
                    ("1 Channel", 4.),
                    ("6 Freq", 9000.),
                    ("6 Gain", 2.5),
                    ("6 Channel", 4.),
                ],
            ),
            (
                "Telephone",
                &[
                    ("1 Type", 4.),
                    ("1 Freq", 400.),
                    ("1 Slope", 4.),
                    ("4 Gain", 5.),
                    ("4 Freq", 1700.),
                    ("8 Type", 5.),
                    ("8 Freq", 3400.),
                    ("8 Slope", 4.),
                ],
            ),
        ],
        Kind::CompPlus => &[
            (
                "Gentle bus",
                &[
                    ("Threshold", -20.),
                    ("Ratio", 2.),
                    ("Attack", 30.),
                    ("Release", 200.),
                    ("Knee", 12.),
                    ("Character", 3.),
                    ("Auto make-up", 1.),
                    ("SC low cut", 90.),
                ],
            ),
            (
                "Drum smack",
                &[
                    ("Threshold", -24.),
                    ("Ratio", 6.),
                    ("Attack", 12.),
                    ("Release", 70.),
                    ("Character", 1.),
                    ("Make-up", 6.),
                    ("Mix", 0.6),
                ],
            ),
            (
                "Level voice",
                &[
                    ("Threshold", -26.),
                    ("Ratio", 3.),
                    ("Attack", 6.),
                    ("Release", 150.),
                    ("Character", 2.),
                    ("Detector", 1.),
                    ("Auto make-up", 1.),
                ],
            ),
            (
                "Pump to the key",
                &[
                    ("Key", 1.),
                    ("Threshold", -32.),
                    ("Ratio", 8.),
                    ("Attack", 0.5),
                    ("Release", 220.),
                    ("Range", 18.),
                ],
            ),
            (
                "Mix without pumping",
                &[
                    ("Threshold", -20.),
                    ("Ratio", 2.),
                    ("Attack", 25.),
                    ("Release", 180.),
                    ("Detector", 1.),
                    ("Band detect", 0.8),
                    ("Low timing", 1.6),
                    ("High timing", 0.6),
                ],
            ),
            (
                "Turned inside out",
                &[
                    ("Threshold", -28.),
                    ("Ratio by", 1.),
                    ("Slope", 1.5),
                    ("Attack", 1.),
                    ("Mix", 0.6),
                ],
            ),
            (
                "Warm and close",
                &[
                    ("Threshold", -24.),
                    ("Ratio", 3.),
                    ("Character", 2.),
                    ("Colour type", 1.),
                    ("Colour", 0.45),
                ],
            ),
        ],
        Kind::Multiband => &[
            (
                "Master glue",
                &[
                    ("Phase", 1.),
                    ("1 Threshold", -22.),
                    ("2 Threshold", -22.),
                    ("3 Threshold", -24.),
                    ("1 Ratio", 1.8),
                    ("2 Ratio", 1.6),
                    ("3 Ratio", 1.8),
                ],
            ),
            (
                "Tight bass",
                &[
                    ("Cross 1", 140.),
                    ("1 Threshold", -28.),
                    ("1 Ratio", 4.),
                    ("1 Gain", 3.),
                    ("2 Ratio", 1.),
                    ("3 Ratio", 1.),
                ],
            ),
            (
                "Loud four",
                &[
                    ("Bands", 1.),
                    ("1 Ratio", 4.),
                    ("2 Ratio", 4.),
                    ("3 Ratio", 4.),
                    ("4 Ratio", 4.),
                    ("1 Threshold", -30.),
                    ("2 Threshold", -30.),
                    ("3 Threshold", -32.),
                    ("4 Threshold", -34.),
                    ("Output", 8.),
                ],
            ),
        ],
        Kind::DeEsser => &[
            (
                "Soft voice",
                &[("Frequency", 5500.), ("Threshold", -32.), ("Range", 6.)],
            ),
            (
                "Any level",
                &[("Relative", 1.), ("Threshold", -14.), ("Range", 10.)],
            ),
            (
                "Cymbals",
                &[
                    ("Frequency", 8000.),
                    ("Threshold", -30.),
                    ("Attack", 3.),
                    ("Release", 150.),
                    ("Range", 8.),
                ],
            ),
        ],
        Kind::UpDown => &[
            (
                "Bring it closer",
                &[("Up thresh", -30.), ("Up ratio", 2.5), ("Down ratio", 2.)],
            ),
            (
                "Room up",
                &[
                    ("Up thresh", -24.),
                    ("Up ratio", 4.),
                    ("Up range", 18.),
                    ("Down ratio", 1.),
                    ("Attack", 1.),
                    ("Release", 80.),
                ],
            ),
            (
                "Steady speech",
                &[
                    ("Detector", 1.),
                    ("Down thresh", -20.),
                    ("Down ratio", 4.),
                    ("Up thresh", -32.),
                    ("Output", 3.),
                ],
            ),
        ],
        Kind::Expander => &[
            (
                "Clean up",
                &[("Threshold", -46.), ("Ratio", 1.6), ("Range", 18.)],
            ),
            (
                "Tight drums",
                &[
                    ("Threshold", -28.),
                    ("Ratio", 8.),
                    ("Range", 60.),
                    ("Attack", 0.1),
                    ("Hold", 40.),
                    ("Release", 90.),
                    ("Look-ahead", 2.),
                ],
            ),
            (
                "Open with the key",
                &[
                    ("Key", 1.),
                    ("Threshold", -30.),
                    ("Ratio", 20.),
                    ("Range", 80.),
                    ("Hold", 10.),
                    ("Release", 60.),
                ],
            ),
        ],
        Kind::TruePeak => &[
            (
                "Streaming",
                &[("Ceiling", -1.), ("Shape", 2.), ("Release", 150.)],
            ),
            ("Safety", &[("Ceiling", -0.3), ("Look-ahead", 0.)]),
            (
                "Louder",
                &[("Input", 6.), ("Shape", 2.), ("Look-ahead", 2.)],
            ),
        ],
        Kind::ReverbPlus => &[
            (
                "Small room",
                &[
                    ("Size", 0.3),
                    ("Decay", 0.5),
                    ("Pre-delay", 2.),
                    ("Early", 1.),
                    ("Tail", 0.7),
                    ("Damping", 0.6),
                ],
            ),
            (
                "Vocal plate",
                &[
                    ("Size", 0.55),
                    ("Decay", 1.8),
                    ("Pre-delay", 30.),
                    ("Early", 0.),
                    ("Diffusion", 1.),
                    ("Low cut", 200.),
                    ("Damping", 0.3),
                ],
            ),
            (
                "Concert hall",
                &[
                    ("Size", 1.3),
                    ("Decay", 2.8),
                    ("Pre-delay", 25.),
                    ("Bass decay", 1.3),
                    ("Damp freq", 4000.),
                ],
            ),
            (
                "Endless",
                &[
                    ("Size", 2.),
                    ("Decay", 25.),
                    ("Mod depth", 0.7),
                    ("Mix", 0.45),
                    ("Low cut", 150.),
                ],
            ),
        ],
        Kind::Convolver => &[
            ("In the room", &[("Impulse", 1.), ("Mix", 0.35)]),
            (
                "Bright plate",
                &[("Impulse", 5.), ("Low cut", 250.), ("Pre-delay", 15.)],
            ),
            (
                "Surf spring",
                &[("Impulse", 6.), ("Mix", 0.4), ("High cut", 6000.)],
            ),
            (
                "Into the light",
                &[("Impulse", 3.), ("Reverse", 1.), ("Mix", 0.5)],
            ),
            (
                "All around",
                &[("Impulse", 3.), ("Paths", 2.), ("Mix", 0.35)],
            ),
            (
                "Slow gate",
                &[
                    ("Impulse", 4.),
                    ("End", 0.3),
                    ("Fade in", 0.5),
                    ("Fade out", 0.15),
                    ("Mix", 0.5),
                ],
            ),
            ("Under the ground", &[("Space", 5.), ("Mix", 0.25)]),
            (
                "Out among trees",
                &[("Space", 6.), ("Low cut", 150.), ("Mix", 0.4)],
            ),
            ("Shut at once", &[("Space", 8.), ("Mix", 0.45)]),
        ],
        Kind::DelayPlus => &[
            (
                "Tape eighths",
                &[
                    ("Length", 0.5),
                    ("Drive", 6.),
                    ("High cut", 4500.),
                    ("Mod depth", 0.25),
                    ("Feedback", 0.5),
                ],
            ),
            (
                "Slap",
                &[("Sync", 0.), ("Time", 95.), ("Feedback", 0.), ("Mix", 0.25)],
            ),
            (
                "Clear of the voice",
                &[("Length", 1.), ("Ducking", 0.8), ("Feedback", 0.45)],
            ),
            (
                "Cloud",
                &[
                    ("Length", 1.5),
                    ("Diffusion", 1.),
                    ("Feedback", 0.75),
                    ("Mod depth", 0.4),
                    ("Low cut", 250.),
                ],
            ),
            (
                "Backwards",
                &[
                    ("Length", 1.),
                    ("Reverse", 1.),
                    ("Feedback", 0.35),
                    ("Mix", 0.45),
                ],
            ),
            (
                "Never ending",
                &[
                    ("Length", 0.75),
                    ("Feedback", 0.9),
                    ("Loop boost", 3.),
                    ("Drive", 6.),
                    ("Low cut", 200.),
                    ("High cut", 3500.),
                    ("Mix", 0.3),
                ],
            ),
            (
                "Rising light",
                &[
                    ("Length", 1.),
                    ("Blur", 5.),
                    ("Feedback", 0.75),
                    ("Low cut", 200.),
                    ("Mix", 0.4),
                ],
            ),
            (
                "Wound wire",
                &[
                    ("Length", 0.5),
                    ("Blur", 3.),
                    ("Feedback", 0.6),
                    ("High cut", 5000.),
                ],
            ),
        ],
        Kind::DualDelay => &[
            (
                "Three against four",
                &[("L length", 0.75), ("R length", 1.), ("Crossfeed", 0.2)],
            ),
            (
                "Wide double",
                &[
                    ("Sync", 0.),
                    ("L time", 17.),
                    ("R time", 27.),
                    ("L feedback", 0.),
                    ("R feedback", 0.),
                    ("Mix", 0.5),
                ],
            ),
            (
                "Woven",
                &[
                    ("L length", 0.5),
                    ("R length", 0.75),
                    ("Crossfeed", 1.),
                    ("Diffusion", 0.4),
                ],
            ),
            (
                "Two clouds",
                &[
                    ("L length", 1.),
                    ("R length", 1.5),
                    ("Character", 2.),
                    ("L feedback", 0.6),
                    ("R feedback", 0.5),
                ],
            ),
        ],
        Kind::PingPong => &[
            ("Eighth bounce", &[("Length", 0.5), ("Feedback", 0.55)]),
            (
                "Dark quarters",
                &[("Length", 1.), ("High cut", 2500.), ("Drive", 5.)],
            ),
            (
                "Dotted dub",
                &[
                    ("Length", 0.75),
                    ("Feedback", 0.8),
                    ("Drive", 12.),
                    ("Low cut", 300.),
                    ("High cut", 3000.),
                ],
            ),
            (
                "Turned around",
                &[
                    ("Length", 1.),
                    ("Reverse", 1.),
                    ("Character", 1.),
                    ("Feedback", 0.6),
                ],
            ),
        ],
        Kind::FourTap => &[
            (
                "Gallop",
                &[
                    ("1 Length", 0.25),
                    ("2 Length", 0.75),
                    ("3 Length", 1.),
                    ("4 Length", 1.5),
                ],
            ),
            (
                "Fan out",
                &[
                    ("1 Pan", -0.3),
                    ("2 Pan", 0.5),
                    ("3 Pan", -0.75),
                    ("4 Pan", 1.),
                    ("1 Level", 0.),
                    ("2 Level", -2.),
                    ("3 Level", -4.),
                    ("4 Level", -6.),
                ],
            ),
            (
                "Swell",
                &[
                    ("1 Level", -14.),
                    ("2 Level", -9.),
                    ("3 Level", -5.),
                    ("4 Level", -2.),
                    ("Feedback", 0.),
                ],
            ),
            (
                "Web of filters",
                &[
                    ("Feedback", 0.25),
                    ("Crossfeed", 0.6),
                    ("1 Filter", 3.),
                    ("1 Cutoff", 700.),
                    ("1 Send back", 0.3),
                    ("2 Filter", 2.),
                    ("2 Cutoff", 2500.),
                    ("3 Filter", 1.),
                    ("3 Cutoff", 900.),
                    ("3 Send back", 0.3),
                ],
            ),
        ],
        Kind::Resonator => &[
            (
                "Sympathetic",
                &[
                    ("Key track", 2.),
                    ("Decay", 3.),
                    ("Mix", 0.35),
                    ("4 Level", -6.),
                ],
            ),
            (
                "Tuned drums",
                &[
                    ("Decay", 0.4),
                    ("Damping", 0.6),
                    ("Mix", 0.6),
                    ("Key track", 1.),
                ],
            ),
            (
                "Glass bells",
                &[
                    ("Model", 2.),
                    ("Decay", 4.),
                    ("Root", 72.),
                    ("2 Pitch", 12.3),
                    ("3 Pitch", 19.7),
                    ("4 Pitch", 25.1),
                    ("4 Level", -8.),
                ],
            ),
        ],
        Kind::Saturator => &[
            (
                "Warm up",
                &[("Drive", 6.), ("Curve", 1.), ("Bias", 0.2), ("Output", -2.)],
            ),
            (
                "Tape push",
                &[
                    ("Drive", 12.),
                    ("Curve", 2.),
                    ("Tone", -0.2),
                    ("Output", -6.),
                ],
            ),
            (
                "Clip the peaks",
                &[
                    ("Drive", 6.),
                    ("Curve", 3.),
                    ("Oversample", 2.),
                    ("Output", -6.),
                ],
            ),
            (
                "Broken",
                &[
                    ("Drive", 36.),
                    ("Curve", 4.),
                    ("Bias", 0.5),
                    ("Tone", 0.4),
                    ("Output", -14.),
                ],
            ),
            (
                "Detail forward",
                &[
                    ("Levels", 1.),
                    ("Cross level", -24.),
                    ("Quiet drive", 9.),
                    ("Drive", 0.),
                    ("Curve", 2.),
                    ("Output", -4.),
                ],
            ),
        ],
        Kind::Folder => &[
            ("One fold", &[("Fold", 0.3), ("Shape", 1.)]),
            (
                "West",
                &[
                    ("Fold", 0.65),
                    ("Shape", 2.),
                    ("Symmetry", 0.25),
                    ("High cut", 7000.),
                ],
            ),
            (
                "Shards",
                &[
                    ("Fold", 1.),
                    ("Shape", 0.),
                    ("High cut", 12000.),
                    ("Output", -10.),
                ],
            ),
        ],
        Kind::Amp => &[
            (
                "Clean combo",
                &[
                    ("Model", 0.),
                    ("Gain", 14.),
                    ("Cabinet", 1.),
                    ("Treble", 2.),
                ],
            ),
            (
                "Rhythm stack",
                &[
                    ("Model", 1.),
                    ("Gain", 30.),
                    ("Cabinet", 3.),
                    ("Middle", -2.),
                    ("Tight", 110.),
                ],
            ),
            (
                "Singing lead",
                &[
                    ("Model", 2.),
                    ("Gain", 34.),
                    ("Cabinet", 3.),
                    ("Middle", 4.),
                    ("Pre mid", 4.),
                    ("Sag", 0.5),
                    ("Output", -10.),
                ],
            ),
            (
                "Bass rig",
                &[
                    ("Model", 3.),
                    ("Gain", 18.),
                    ("Cabinet", 4.),
                    ("Bass", 3.),
                    ("Tight", 30.),
                ],
            ),
            (
                "Kitchen radio",
                &[("Model", 1.), ("Gain", 24.), ("Cabinet", 5.)],
            ),
        ],
        Kind::Rotary => &[
            ("Church", &[("Speed", 1.), ("Inertia", 2.)]),
            ("Full spin", &[("Speed", 2.), ("Drive", 6.)]),
            (
                "Only a shimmer",
                &[
                    ("Speed", 2.),
                    ("Tremble", 0.15),
                    ("Doppler", 0.3),
                    ("Drum", -12.),
                    ("Mix", 0.6),
                ],
            ),
        ],
        Kind::Vocoder => &[
            ("Robot", &[("Note", 45.), ("Bands", 16.), ("Unvoiced", 0.4)]),
            (
                "Sing along",
                &[("Key track", 2.), ("Bands", 28.), ("Release", 30.)],
            ),
            (
                "Whisper",
                &[("Carrier", 2.), ("Bands", 32.), ("Release", 25.)],
            ),
            (
                "Key as carrier",
                &[("Carrier", 3.), ("Bands", 40.), ("Output", 10.)],
            ),
        ],
        Kind::FreqSplit => &[
            (
                "Bass, body, air",
                &[("Cross 1", 150.), ("Cross 2", 150.), ("Cross 3", 4000.)],
            ),
            (
                "Sharp fourths",
                &[
                    ("Slope", 0.03),
                    ("Cross 1", 250.),
                    ("Cross 2", 1000.),
                    ("Cross 3", 4000.),
                    ("Window", 2.),
                ],
            ),
            ("Gentle", &[("Slope", 1.5)]),
            (
                "Sixteen by turns",
                &[
                    ("Bands", 3.),
                    ("Cross 1", 120.),
                    ("Cross 3", 9000.),
                    ("Slope", 0.1),
                ],
            ),
            (
                "Rolling upward",
                &[
                    ("Bands", 2.),
                    ("Move", 1.),
                    ("Cross 1", 150.),
                    ("Cross 3", 8000.),
                ],
            ),
            (
                "Eight chains",
                &[
                    ("Chains", 4.),
                    ("Cross 1", 100.),
                    ("Cross 2", 220.),
                    ("Cross 3", 480.),
                    ("Cross 4", 1000.),
                    ("Cross 5", 2200.),
                    ("Cross 6", 4700.),
                    ("Cross 7", 10000.),
                ],
            ),
        ],
        Kind::HarmonicSplit => &[
            ("Voice", &[("Lowest", 80.), ("Highest", 600.)]),
            (
                "Bass notes",
                &[("Lowest", 40.), ("Highest", 250.), ("Window", 3.)],
            ),
            ("First partials", &[("Harmonics", 4.), ("Width", 0.3)]),
            ("Odd and even", &[("Parts", 1.), ("Lowest", 60.)]),
        ],
        Kind::TransientSplit => &[
            ("Drums", &[("Window", 0.), ("Sharpness", 0.7)]),
            ("Plucks", &[("Balance", 0.2)]),
            ("Only the clicks", &[("Balance", -0.5), ("Sharpness", 1.)]),
            (
                "Whole drum hits",
                &[
                    ("Look-ahead", 10.),
                    ("Hold", 60.),
                    ("Low sense", 0.4),
                    ("Window", 0.),
                ],
            ),
        ],
        Kind::LoudSplit => &[
            ("Lift the detail", &[("Threshold", -50.), ("Softness", 12.)]),
            ("Hiss apart", &[("Threshold", -72.), ("Fall", 200.)]),
            (
                "Peaks only",
                &[("Threshold", -28.), ("Rise", 1.), ("Fall", 40.)],
            ),
            (
                "Three layers",
                &[("Parts", 1.), ("Threshold", -36.), ("Low thresh", -64.)],
            ),
        ],
        Kind::Freeze => &[
            (
                "Hold this",
                &[
                    ("Freeze", 1.),
                    ("Blur", 0.),
                    ("Scatter", 0.15),
                    ("Window", 3.),
                ],
            ),
            (
                "Fog",
                &[
                    ("Blur", 0.7),
                    ("Scatter", 1.),
                    ("Smear", 0.3),
                    ("Window", 3.),
                ],
            ),
            ("Trail", &[("Blur", 0.3), ("Scatter", 0.4), ("Mix", 0.5)]),
        ],
        Kind::PitchPlus => &[
            ("Octave down", &[("Pitch", -12.), ("Mix", 0.5)]),
            ("Fifth above", &[("Pitch", 7.), ("Mix", 0.4)]),
            ("Same voice, higher", &[("Pitch", 4.), ("Formants", 1.)]),
            ("Thicken", &[("Pitch", 0.), ("Cents", 12.), ("Mix", 0.5)]),
        ],
        Kind::Tool => &[
            ("Mono bass", &[("Mono below", 120.)]),
            ("Mono check", &[("Width", 0.)]),
            ("Flip the left", &[("Invert L", 1.)]),
            ("Wider", &[("Width", 1.4), ("Mono below", 150.)]),
        ],
        Kind::Tone => &[
            ("Line-up tone", &[("Level", -20.), ("Frequency", 1000.)]),
            ("Pink noise", &[("Signal", 5.), ("Level", -20.)]),
            ("Room sweep", &[("Signal", 7.), ("Level", -12.)]),
        ],
        Kind::Scope => &[
            ("One cycle", &[("Time", 5.)]),
            ("Beat", &[("Time", 300.), ("Trigger", 0.)]),
            ("Quiet detail", &[("Zoom", 30.)]),
        ],
        Kind::Spectrum => &[
            ("Mix balance", &[("Tilt", 4.5), ("Average", 1500.)]),
            (
                "Fast",
                &[("Average", 30.), ("Window", 0.), ("Peak hold", 0.)],
            ),
            (
                "Find the hum",
                &[("Window", 3.), ("Range", 2.), ("Tilt", 0.)],
            ),
        ],
        Kind::Vector => &[
            ("Mix width", &[("Memory", 200.)]),
            ("Trace", &[("Style", 1.), ("Memory", 20.)]),
            ("Quiet detail", &[("Zoom", 18.)]),
        ],
        Kind::Tuner => &[
            ("Silent tuning", &[("Mute", 1.)]),
            ("Orchestra", &[("Reference", 442.)]),
            ("Old pitch", &[("Reference", 415.)]),
            ("Quick look", &[("Response", 0.)]),
        ],
        Kind::Isolator => &[
            ("Bass out", &[("Kill low", 1.), ("Slope", 2.)]),
            ("Only the middle", &[("Kill low", 1.), ("Kill high", 1.)]),
            ("Warm blend", &[("Slope", 0.), ("Low", 2.), ("High", -3.)]),
            ("Exact bands", &[("Phase", 1.)]),
        ],
        Kind::Tilt => &[
            ("Brighter", &[("Tilt", 2.5)]),
            ("Darker", &[("Tilt", -2.5)]),
            ("Telephone away", &[("Tilt", -8.), ("Pivot", 500.)]),
            ("Quick turn", &[("Tilt", 4.), ("Slope", 0.8)]),
        ],
        Kind::Emphasis => &[
            ("Presence", &[("Frequency", 3500.), ("Gain", 4.)]),
            (
                "Less mud",
                &[("Frequency", 300.), ("Gain", -4.), ("Octaves", 1.2)],
            ),
            ("Search", &[("Gain", 12.), ("Octaves", 0.4), ("Listen", 1.)]),
            (
                "Air",
                &[("Frequency", 12000.), ("Gain", 4.), ("Octaves", 2.)],
            ),
        ],
        Kind::Nudge => &[
            ("A little early", &[("Time", -10.)]),
            ("Behind the beat", &[("Time", 12.), ("Look-ahead", 0.)]),
            (
                "Wide by delay",
                &[("Time", 14.), ("Side", 2.), ("Look-ahead", 0.)],
            ),
            (
                "Next eighth",
                &[("Move by", 2.), ("Beats", 0.5), ("Look-ahead", 0.)],
            ),
        ],
        Kind::Places => &[
            ("Closer together", &[("Left to", -0.4), ("Right to", 0.4)]),
            ("Swap sides", &[("Left to", 1.), ("Right to", -1.)]),
            ("Mono bass", &[("Mono below", 120.)]),
            ("Both to the left", &[("Left to", -1.), ("Right to", -0.3)]),
        ],
        Kind::PitchFollower => &[
            ("Sub octave", &[("Shape", 0.), ("Octave", 2.), ("Mix", 0.4)]),
            (
                "Fifth above",
                &[("Shape", 1.), ("Octave", 3.), ("Interval", 7.)],
            ),
            (
                "Robot ring",
                &[("Combine", 1.), ("Octave", 3.), ("Shape", 3.), ("Mix", 1.)],
            ),
            (
                "Slow shadow",
                &[("Glide", 250.), ("Shape", 2.), ("Release", 600.)],
            ),
        ],
        Kind::FilterPair => &[
            (
                "Teeth between",
                &[
                    ("Shaper", 3.),
                    ("Shape drive", 18.),
                    ("Shaper at", 1.),
                    ("1 Cutoff", 900.),
                    ("2 Cutoff", 250.),
                ],
            ),
            ("Telephone band", &[("1 Cutoff", 3000.), ("2 Cutoff", 400.)]),
            (
                "Touch wah",
                &[
                    ("1 Type", 3.),
                    ("1 Cutoff", 350.),
                    ("1 Resonance", 0.55),
                    ("1 Envelope", 4.),
                    ("2 Type", 0.),
                ],
            ),
            (
                "Slow opposite",
                &[
                    ("Parallel", 1.),
                    ("1 Cutoff", 500.),
                    ("1 LFO", 1.5),
                    ("1 Resonance", 0.5),
                    ("2 Type", 3.),
                    ("2 Cutoff", 2500.),
                    ("2 LFO", -1.5),
                    ("2 Resonance", 0.5),
                    ("LFO rate", 0.2),
                ],
            ),
            (
                "Driven comb",
                &[
                    ("1 Type", 6.),
                    ("1 Cutoff", 2500.),
                    ("1 Drive", 12.),
                    ("2 Type", 5.),
                    ("2 Cutoff", 180.),
                    ("2 Resonance", 0.7),
                ],
            ),
        ],
        Kind::Ladder => &[
            (
                "Warm and low",
                &[("Cutoff", 700.), ("Resonance", 0.3), ("Drive", 6.)],
            ),
            (
                "Auto wah",
                &[("Cutoff", 300.), ("Resonance", 0.6), ("Envelope", 4.)],
            ),
            (
                "Bar sweep",
                &[
                    ("Cutoff", 900.),
                    ("Resonance", 0.5),
                    ("LFO", 2.),
                    ("LFO sync", 1.),
                    ("LFO beats", 4.),
                ],
            ),
            ("Whistle", &[("Cutoff", 1200.), ("Resonance", 1.)]),
            (
                "Folded bass",
                &[
                    ("Cutoff", 600.),
                    ("Resonance", 0.45),
                    ("Shaper", 5.),
                    ("Shape drive", 14.),
                ],
            ),
        ],
        Kind::Comb => &[
            ("String", &[("Feedback", 0.97), ("Damping", 0.35)]),
            (
                "Hollow",
                &[("Feedback", -0.8), ("Frequency", 180.), ("Mix", 0.6)],
            ),
            (
                "Notches",
                &[("Feedback", 0.), ("Feed-forward", 1.), ("Output", -6.)],
            ),
            (
                "Plays along",
                &[("Tune by", 2.), ("Feedback", 0.95), ("Stereo", 12.)],
            ),
        ],
        Kind::Contour => &[
            ("Falling", &[("Tilt", -2.)]),
            (
                "Hole in the middle",
                &[
                    ("3 Point 1", -36.),
                    ("3 Point 2", -36.),
                    ("3 Point 3", -36.),
                    ("3 Point 4", -36.),
                    ("3 Point 5", -36.),
                    ("3 Point 6", -36.),
                    ("3 Point 7", -36.),
                    ("3 Point 8", -36.),
                ],
            ),
            (
                "Morph to vowels",
                &[
                    ("Smooth", 0.4),
                    ("Morph", 0.5),
                    ("2 Point 6", 10.),
                    ("3 Point 1", 6.),
                    ("3 Point 4", -18.),
                    ("3 Point 7", 6.),
                    ("6 Point 2", 10.),
                    ("6 Point 6", -18.),
                    ("7 Point 6", 8.),
                    ("7 Point 8", 8.),
                ],
            ),
        ],
        Kind::BandSplit => &[
            (
                "Bass and the rest",
                &[("Low cross", 120.), ("High cross", 400.)],
            ),
            ("Gentle", &[("Slope", 0.)]),
            ("Exact sum", &[("Phase", 1.)]),
        ],
        Kind::HardwareFx => &[
            ("Half and half", &[("Mix", 0.5)]),
            ("Quiet send", &[("Send", -12.), ("Level", 12.)]),
            ("Hot send", &[("Send", 6.), ("Level", -6.)]),
        ],
        Kind::HardwareSynth => &[
            ("Over the track", &[("Layer", 1.)]),
            ("Half of the track", &[("Layer", 0.5)]),
            ("Behind the track", &[("Layer", 1.), ("Level", -12.)]),
        ],
        Kind::TwoWay => &[
            ("Bass apart", &[("Crossover", 120.)]),
            ("Steep", &[("Slope", 2.)]),
            ("Exact sum", &[("Phase", 1.)]),
        ],
        Kind::Layers | Kind::Chain | Kind::MidSide | Kind::LeftRight => &[
            ("Half", &[("Mix", 0.5)]),
            ("A touch", &[("Mix", 0.2)]),
            ("Louder", &[("Gain", 6.)]),
        ],
        Kind::Selector => &[
            ("At once", &[("Crossfade", 1.)]),
            ("Slow change", &[("Crossfade", 500.)]),
            ("No tails", &[("Tails", 0.)]),
        ],
        Kind::Corners => &[
            ("First corner", &[("X", 0.), ("Y", 0.)]),
            ("Upper edge", &[("Y", 1.)]),
            ("Equal power", &[("Blend", 1.)]),
        ],
        Kind::Receiver => &[
            ("Only the other", &[("Mix", 1.)]),
            ("A little of it", &[("Level", -12.)]),
            ("Off", &[("Mix", 0.)]),
        ],
        Kind::Crusher => &[
            (
                "In tune",
                &[("Clock by", 1.), ("Per cycle", 12.), ("Bits", 6.)],
            ),
            (
                "Clean twelve",
                &[("Bits", 12.), ("Rate", 32_000.), ("Dither", 1.)],
            ),
            (
                "Broken counter",
                &[
                    ("Shaper", 4.),
                    ("Drive", 9.),
                    ("Rate", 24_000.),
                    ("Output", -6.),
                ],
            ),
            (
                "Gated grit",
                &[
                    ("Bits", 4.),
                    ("Rounding", 2.),
                    ("Gate", -36.),
                    ("Rate", 16_000.),
                ],
            ),
        ],
        Kind::FreqShift => &[
            ("Beat phasing", &[("Sync", 1.), ("Beats", 4.), ("Mix", 0.5)]),
            (
                "Falling echoes",
                &[
                    ("Shift", -60.),
                    ("Feedback", 0.7),
                    ("Loop sync", 1.),
                    ("Loop beats", 0.5),
                    ("Mix", 0.5),
                ],
            ),
            (
                "Stairs",
                &[
                    ("Shift", 35.),
                    ("Feedback", 0.8),
                    ("Loop delay", 45.),
                    ("Mix", 0.5),
                ],
            ),
        ],
        Kind::Chorus => &[
            (
                "String machine",
                &[
                    ("Character", 1.),
                    ("Rate", 0.5),
                    ("Depth", 0.7),
                    ("Mix", 0.6),
                ],
            ),
            (
                "Old pedal",
                &[
                    ("Character", 2.),
                    ("Rate", 0.8),
                    ("Depth", 0.6),
                    ("Delay", 12.),
                ],
            ),
            (
                "Many players",
                &[
                    ("Character", 3.),
                    ("Rate", 0.25),
                    ("Depth", 0.8),
                    ("Mix", 0.6),
                ],
            ),
            (
                "Ever higher",
                &[("Sweep", 2.), ("Rate", 0.6), ("Depth", 0.6)],
            ),
        ],
        Kind::Flanger => &[
            (
                "Two machines",
                &[
                    ("Character", 1.),
                    ("Mix", 1.),
                    ("Depth", 1.),
                    ("Delay", 3.),
                    ("Rate", 0.12),
                    ("Feedback", 0.),
                ],
            ),
            (
                "Take-off",
                &[
                    ("Character", 2.),
                    ("Rate", 0.08),
                    ("Feedback", 0.8),
                    ("Depth", 0.9),
                ],
            ),
            (
                "Falling forever",
                &[
                    ("Sweep", 3.),
                    ("Rate", 0.1),
                    ("Feedback", 0.6),
                    ("Depth", 0.8),
                ],
            ),
            (
                "Standing comb",
                &[
                    ("Sweep", 1.),
                    ("Position", -0.4),
                    ("Feedback", 0.8),
                    ("Stereo", 0.),
                ],
            ),
        ],
        Kind::Phaser => &[
            (
                "Soft keys",
                &[("Character", 1.), ("Rate", 0.3), ("Depth", 0.7)],
            ),
            (
                "Slow lamp",
                &[
                    ("Character", 2.),
                    ("Rate", 1.2),
                    ("Depth", 0.8),
                    ("Stereo", 0.),
                ],
            ),
            (
                "Climbing",
                &[
                    ("Sweep", 2.),
                    ("Rate", 0.12),
                    ("Stages", 4.),
                    ("Feedback", 0.5),
                ],
            ),
            (
                "Talking",
                &[
                    ("Sweep", 4.),
                    ("Rate", 0.7),
                    ("Depth", 0.9),
                    ("Feedback", 0.6),
                    ("Stereo", 0.2),
                ],
            ),
        ],
        Kind::Blur => &[
            (
                "Soft edges",
                &[("Size", 12.), ("Feedback", 0.1), ("Mix", 0.35)],
            ),
            (
                "Pad from chords",
                &[
                    ("Size", 110.),
                    ("Feedback", 0.8),
                    ("Damping", 0.45),
                    ("Mix", 0.7),
                ],
            ),
            (
                "Metal plate",
                &[
                    ("Size", 8.),
                    ("Density", 0.4),
                    ("Feedback", 0.85),
                    ("Damping", 0.1),
                ],
            ),
            (
                "Wide and thin",
                &[("Size", 45.), ("Width", 1.5), ("Mix", 0.3)],
            ),
        ],
        Kind::Offset => &[
            ("Up a little", &[("Left", 0.1)]),
            ("Down a little", &[("Left", -0.1)]),
            ("Apart", &[("Left", 0.2), ("Right", -0.2), ("Link", 0.)]),
        ],
        Kind::Clipper => &[
            (
                "Loud drums",
                &[
                    ("Input", 6.),
                    ("Low ceiling", -4.),
                    ("Mid ceiling", -7.),
                    ("High ceiling", -10.),
                ],
            ),
            (
                "Round bass",
                &[
                    ("Low ceiling", -14.),
                    ("Mid ceiling", 0.),
                    ("High ceiling", 0.),
                    ("Knee", 1.),
                ],
            ),
            (
                "Tame the top",
                &[
                    ("Low ceiling", 0.),
                    ("Mid ceiling", 0.),
                    ("High ceiling", -18.),
                    ("Look-ahead", 1.),
                ],
            ),
            (
                "Torn apart",
                &[("Input", 24.), ("Output", -6.), ("Oversample", 2.)],
            ),
        ],
        Kind::Passive => &[
            (
                "Deep and tight",
                &[("Low freq", 2.), ("Low boost", 8.), ("Low cut", -7.)],
            ),
            (
                "Silk",
                &[("Peak freq", 5.), ("Peak boost", 5.), ("Peak width", 0.9)],
            ),
            (
                "Smile",
                &[
                    ("Low boost", 5.),
                    ("Peak freq", 4.),
                    ("Peak boost", 5.),
                    ("Peak width", 0.8),
                ],
            ),
            (
                "Dark room",
                &[("High freq", 0.), ("High cut", -8.), ("Low boost", 3.)],
            ),
        ],
        Kind::Mids => &[
            (
                "Voice to the front",
                &[("Dip freq", 1.), ("Dip", -3.), ("High boost", 4.)],
            ),
            ("Room for a voice", &[("Dip freq", 6.), ("Dip", -4.)]),
            (
                "Body and bite",
                &[
                    ("Low freq", 0.),
                    ("Low boost", 3.),
                    ("Dip freq", 3.),
                    ("Dip", -4.),
                    ("High freq", 3.),
                    ("High boost", 4.),
                ],
            ),
        ],
        Kind::VoltClock => &[
            ("Eighths", &[("Pulses", 2.)]),
            ("24 pulses", &[("Pulses", 24.), ("Length", 2.)]),
            ("Swung", &[("Pulses", 4.), ("Swing", 0.62)]),
            ("One per bar", &[("Rate by", 1.), ("Note", 0.)]),
        ],
        Kind::VoltSynth => &[
            (
                "Hertz per volt",
                &[("Scale", 1.), ("Base key", 24.), ("Gate volts", 5.)],
            ),
            ("Low notes, sliding", &[("Glide", 80.), ("Priority", 1.)]),
            ("High notes", &[("Priority", 2.)]),
        ],
        Kind::VoltOut => &[
            ("Both ways", &[("Goes", 1.), ("Value", 0.5)]),
            ("Slow", &[("Smooth", 400.)]),
            ("Downwards", &[("Value", 1.), ("Offset", -0.5)]),
        ],
        Kind::MidiControl => &[
            ("Filter and envelope", &FILTER_KNOBS),
            (
                "Wheel, bend, press",
                &[
                    ("1 Number", 1.),
                    ("2 Sends", 5.),
                    ("Knob 2", 0.5),
                    ("3 Sends", 6.),
                ],
            ),
            (
                "Fine sweeps",
                &[("1 Sends", 2.), ("1 Number", 1.), ("At most", 300.)],
            ),
        ],
        Kind::MidiProgram => &[
            ("With a bank", &[("Bank", 2.)]),
            ("Only when it changes", &[("On load", 0.), ("On start", 0.)]),
            ("Only on start", &[("On load", 0.), ("On change", 0.)]),
        ],
        Kind::MidiSong => &[
            ("Songs of scenes", &[("Follow", 1.)]),
            ("With start and stop", &[("Transport", 1.)]),
            ("Scenes, start, stop", &[("Follow", 1.), ("Transport", 1.)]),
        ],
        Kind::MidiClock => &[
            ("Half speed", &[("Ticks", 1.)]),
            ("Double speed", &[("Ticks", 3.)]),
            ("Ticks alone", &[("Transport", 0.)]),
        ],
        Kind::ChannelKey => &[
            ("Hear the key", &[("SC listen", 1.)]),
            ("In step", &[("Line up", 1.)]),
            ("In step, key heard", &[("SC listen", 1.), ("Line up", 1.)]),
        ],
        _ => &[],
    }
}
/// The usual controllers of a filter with its envelope, a reverb and a chorus.
const FILTER_KNOBS: [(&str, f32); 7] = [
    ("Knob 1", 0.5),
    ("2 Sends", 1.),
    ("3 Sends", 1.),
    ("4 Sends", 1.),
    ("Knob 4", 0.5),
    ("5 Sends", 1.),
    ("6 Sends", 1.),
];
/// Give a module one of its factory settings. Its address, chains, power and
/// loaded impulse stay. The number wraps around.
pub fn apply(m: &mut Module, i: usize) -> Option<&'static str> {
    let all = list(m.kind);
    let (name, set) = all.get(i.checked_rem(all.len())?)?;
    let specs = m.kind.specs();
    // What is plugged in where does not belong to the sound.
    let wired = crate::audio::io::bay::hardware(m.kind) || crate::audio::io::volts::sends(m.kind);
    let own = |s: &Spec| wired && s.fixed;
    for (v, s) in m.params.iter_mut().zip(specs).filter(|x| !own(x.1)) {
        *v = s.default;
    }
    for (param, v) in *set {
        let i = specs.iter().position(|s| s.name == *param)?;
        m.params[i] = *v;
    }
    Some(name)
}
/// Which factory setting a module has now.
pub fn current(m: &Module) -> Option<usize> {
    (0..list(m.kind).len()).find(|&i| {
        let mut other = m.clone();
        apply(&mut other, i);
        other.params == m.params
    })
}
