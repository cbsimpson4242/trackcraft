// SPDX-License-Identifier: GPL-3.0-or-later
//! Factory sounds, made of settings only.
use super::{
    drums::{place, ACCENT, ENGINES, KNOWN},
    percussion, Kind, Patch,
};

type Values = &'static [(&'static str, f32)];
#[rustfmt::skip]
const POLYSYNTH: &[(&str, Values)] = &[
    ("Soft brass", &[
        ("osc2.level", 70.), ("osc2.fine", 9.), ("filter.cutoff", 700.), ("filter.envelope", 2.5), ("filter.resonance", 5.),
        ("filter_env.attack", 70.), ("filter_env.decay", 700.), ("filter_env.sustain", 45.), ("amp_env.attack", 35.), ("amp_env.sustain", 85.),
    ]),
    ("Deep bass", &[
        ("osc1.shape", 300.), ("osc1.width", 40.), ("osc1.tune", -12.), ("osc2.level", 50.), ("osc2.tune", -12.), ("osc2.fine", 6.),
        ("mix.sub", 60.), ("filter.cutoff", 260.), ("filter.resonance", 25.), ("filter.drive", 25.), ("filter.envelope", 2.5),
        ("filter_env.decay", 260.), ("filter_env.sustain", 10.), ("amp_env.sustain", 80.), ("amp_env.release", 90.),
        ("voice.mode", 2.), ("voice.glide", 60.),
    ]),
    ("Supersaw", &[
        ("osc1.level", 80.), ("osc2.level", 70.), ("osc2.tune", 12.), ("unison.voices", 7.), ("unison.detune", 28.), ("unison.spread", 90.),
        ("filter.cutoff", 9000.), ("filter.envelope", 0.5), ("amp_env.attack", 4.), ("amp_env.release", 320.), ("out.level", -9.),
    ]),
    ("Pluck", &[
        ("osc2.level", 55.), ("osc2.fine", -7.), ("filter.cutoff", 500.), ("filter.resonance", 20.), ("filter.envelope", 4.),
        ("filter_env.attack", 0.), ("filter_env.decay", 220.), ("filter_env.sustain", 0.),
        ("amp_env.attack", 0.), ("amp_env.decay", 500.), ("amp_env.sustain", 0.), ("amp_env.release", 260.),
    ]),
    ("Sync lead", &[
        ("osc1.level", 0.), ("osc2.level", 90.), ("osc2.tune", 14.), ("mix.sync", 1.), ("lfo2.rate", 5.5), ("lfo2.fade", 400.), ("lfo2_to.pitch", 0.2),
        ("filter.cutoff", 5000.), ("filter.drive", 20.), ("filter.envelope", 1.), ("voice.mode", 1.), ("voice.glide", 40.), ("amp_env.release", 160.),
    ]),
    ("Warm pad", &[
        ("osc1.level", 60.), ("osc2.level", 60.), ("osc2.fine", 8.), ("osc2.shape", 300.), ("osc2.width", 35.),
        ("unison.voices", 3.), ("unison.detune", 14.), ("unison.spread", 80.),
        ("filter.cutoff", 1400.), ("filter.resonance", 10.), ("filter.envelope", 1.),
        ("filter_env.attack", 900.), ("filter_env.decay", 2500.), ("filter_env.sustain", 50.),
        ("amp_env.attack", 600.), ("amp_env.sustain", 85.), ("amp_env.release", 1400.),
        ("lfo1.rate", 0.3), ("lfo1.restart", 0.), ("lfo1_to.shape", 12.),
    ]),
    ("Wind", &[
        ("osc1.level", 0.), ("mix.noise", 100.), ("filter.mode", 2.), ("filter.cutoff", 900.), ("filter.resonance", 70.), ("filter.track", 100.),
        ("filter.envelope", 0.), ("lfo1.shape", 6.), ("lfo1.rate", 0.4), ("lfo1.restart", 0.), ("lfo1_to.cutoff", 1.), ("amp_env.attack", 400.), ("amp_env.release", 1500.), ("out.level", 3.),
    ]),
];
#[rustfmt::skip]
const PARTS: &[(&str, Values)] = &[
    ("Plain saw", &[
        ("filter.cutoff", 2500.), ("filter.envelope", 1.5), ("filter_env.decay", 600.),
    ]),
    ("Rubber bass", &[
        ("osc.type", 3.), ("osc.tune", -12.), ("wave.width", 35.), ("sub.level", 40.), ("filter.type", 1.), ("filter.cutoff", 180.), ("filter.resonance", 35.), ("filter.drive", 6.),
        ("filter.envelope", 3.), ("filter_env.decay", 240.), ("filter_env.sustain", 5.), ("amp_env.sustain", 80.), ("amp_env.release", 90.), ("voice.mode", 2.), ("voice.glide", 80.),
    ]),
    ("Wide strings", &[
        ("osc.type", 4.), ("wave.saw", 60.), ("wave.pulse", 40.), ("wave.width", 40.), ("unison.voices", 6.), ("unison.detune", 16.), ("unison.spread", 90.),
        ("filter.type", 3.), ("filter.cutoff", 3200.), ("filter.resonance", 5.), ("filter.envelope", 0.5), ("filter_env.attack", 500.),
        ("amp_env.attack", 350.), ("amp_env.sustain", 90.), ("amp_env.release", 900.), ("out.level", -3.),
    ]),
    ("Plucked glass", &[
        ("osc.type", 5.), ("wave.way", 3.), ("wave.warp", 65.), ("amp_form.type", 3.), ("amp_env.decay", 1800.), ("amp_env.release", 300.),
        ("filter_form.type", 2.), ("filter_env.attack", 0.), ("filter_env.decay", 260.), ("filter.type", 5.), ("filter.cutoff", 900.), ("filter.envelope", 3.),
    ]),
    ("Moving table", &[
        ("osc.type", 6.), ("wave.table", 3.), ("wave.position", 30.), ("touch.timbre_shape", 60.), ("filter.type", 6.), ("filter.cutoff", 1800.), ("filter.resonance", 40.), ("tone.bright", 20.),
        ("filter.envelope", 1.), ("filter_env.attack", 900.), ("filter_env.decay", 2500.), ("amp_env.attack", 60.), ("amp_env.release", 700.),
    ]),
    ("Hollow wind", &[
        ("osc.level", 15.), ("osc.type", 1.), ("noise.colour", 1.), ("noise.level", 80.), ("filter.type", 2.), ("tone.poles", 9.), ("filter.cutoff", 700.), ("filter.resonance", 70.), ("filter.track", 100.),
        ("filter.envelope", 0.), ("amp_env.attack", 300.), ("amp_env.release", 900.), ("out.level", 3.),
    ]),
];
#[rustfmt::skip]
const FM: &[(&str, Values)] = &[
    ("Electric piano", &[
        ("op1_env.decay", 2600.), ("op1_env.sustain", 0.), ("op2.ratio", 1.), ("op2_env.decay", 1500.), ("op2_env.sustain", 0.), ("to1.from2", 32.),
        ("op3.ratio", 1.), ("op3.out", 60.), ("op3.fine", 4.), ("op3_env.decay", 2200.), ("op4.ratio", 14.), ("op4_env.decay", 350.), ("to3.from4", 24.),
        ("op2_env.velocity", 80.), ("op4_env.velocity", 90.),
    ]),
    ("Glass bell", &[
        ("op1_env.decay", 4500.), ("op1_env.sustain", 0.), ("op1_env.release", 2500.), ("op2.ratio", 3.5), ("op2_env.decay", 3000.), ("op2_env.sustain", 0.), ("op2_env.release", 2500.),
        ("to1.from2", 38.), ("op3.ratio", 2.), ("op3.out", 45.), ("op3_env.decay", 3500.), ("op3_env.release", 2500.), ("op4.ratio", 5.5), ("op4_env.decay", 1800.), ("to3.from4", 30.),
    ]),
    ("Solid bass", &[
        ("op1.ratio", 0.5), ("op1_env.sustain", 80.), ("op1_env.release", 80.), ("op2.ratio", 0.5), ("op2_env.decay", 280.), ("op2_env.sustain", 25.),
        ("to1.from2", 48.), ("to2.from2", 45.), ("op3.ratio", 1.), ("to1.from3", 20.), ("op3_env.decay", 120.), ("voice.mode", 1.),
    ]),
    ("Reed organ", &[
        ("op1_env.sustain", 100.), ("op2.ratio", 2.), ("op2.out", 45.), ("op2_env.sustain", 100.), ("op3.ratio", 1.), ("op3_env.sustain", 100.), ("to1.from3", 30.), ("to3.from3", 35.),
        ("op4.ratio", 4.), ("op4.out", 25.), ("op4_env.sustain", 100.), ("lfo1.rate", 5.5), ("lfo1_to.level", 20.),
    ]),
    ("Metal strike", &[
        ("op1_env.decay", 1800.), ("op1_env.sustain", 0.), ("op2.ratio", 7.3), ("op2_env.decay", 900.), ("op2_env.sustain", 0.), ("to1.from2", 62.),
        ("op3.ratio", 3.1), ("op3_env.decay", 600.), ("to2.from3", 45.), ("extra.noise", 30.), ("extra.noise_decay", 25.), ("extra.key", 60.),
    ]),
    ("Slow voice", &[
        ("op1_env.attack", 400.), ("op1_env.sustain", 90.), ("op1_env.release", 900.), ("op2.ratio", 1.), ("op2_env.attack", 1200.), ("op2_env.sustain", 80.), ("to1.from2", 30.),
        ("op3.ratio", 2.), ("op3.out", 30.), ("op3_env.attack", 800.), ("op3_env.sustain", 80.), ("op3_env.release", 900.), ("lfo1.rate", 0.2), ("lfo1_to.depth", 40.),
    ]),
];
#[rustfmt::skip]
const WAVETABLE: &[(&str, Values)] = &[
    ("Moving pad", &[
        ("osc1.position", 20.), ("osc2.level", 60.), ("osc2.table", 3.), ("osc2.position", 30.), ("unison.voices", 3.), ("unison.detune", 12.),
        ("lfo1.rate", 0.12), ("lfo1.restart", 0.), ("lfo1_to.shape", 30.), ("filter.cutoff", 3500.), ("filter.envelope", 0.5),
        ("amp_env.attack", 700.), ("amp_env.sustain", 90.), ("amp_env.release", 1600.),
    ]),
    ("Talking bass", &[
        ("osc1.table", 3.), ("osc1.tune", -12.), ("mix.sub", 50.), ("lfo1.clock", 6.), ("lfo1.shape", 1.), ("lfo1_to.shape", 50.), ("osc1.position", 50.),
        ("filter.cutoff", 3000.), ("filter.drive", 40.), ("filter.envelope", 0.), ("voice.mode", 2.), ("voice.glide", 50.),
    ]),
    ("Digital keys", &[
        ("osc1.table", 5.), ("osc1.position", 10.), ("unison.env_shape", 40.), ("filter_env.decay", 700.), ("filter_env.sustain", 0.),
        ("amp_env.decay", 1600.), ("amp_env.sustain", 0.), ("amp_env.release", 400.), ("filter.cutoff", 7000.),
    ]),
    ("Bell choir", &[
        ("osc1.table", 4.), ("osc2.table", 4.), ("osc2.level", 50.), ("osc2.tune", 12.), ("osc2.position", 40.), ("unison.voices", 2.), ("unison.detune", 6.),
        ("amp_env.decay", 3500.), ("amp_env.sustain", 0.), ("amp_env.release", 2000.), ("filter.cutoff", 12000.),
    ]),
    ("Comb sweep", &[
        ("osc1.table", 6.), ("unison.voices", 5.), ("unison.detune", 18.), ("unison.env_shape", 100.), ("filter_env.attack", 1500.), ("filter_env.sustain", 100.),
        ("filter.cutoff", 8000.), ("filter.envelope", 0.), ("amp_env.release", 500.),
    ]),
    ("Reed lead", &[
        ("osc1.table", 7.), ("osc1.position", 60.), ("voice.mode", 2.), ("voice.glide", 70.), ("lfo2.rate", 5.2), ("lfo2.fade", 500.), ("lfo2_to.pitch", 0.25), ("filter.cutoff", 6000.),
    ]),
];
#[rustfmt::skip]
const PHASE: &[(&str, Values)] = &[
    ("Bright strings", &[
        ("op1_bend.bend", 85.), ("op2.out", 70.), ("op2.fine", 9.), ("op2_bend.shape", 1.), ("op2_bend.bend", 80.), ("bend_env.sustain", 70.), ("op1_env.attack", 180.), ("op2_env.attack", 180.),
        ("op1_env.sustain", 90.), ("op2_env.sustain", 90.), ("op1_env.release", 600.), ("op2_env.release", 600.),
    ]),
    ("Glass pluck", &[
        ("op1_bend.shape", 6.), ("op1_bend.bend", 60.), ("bend_env.decay", 350.), ("bend_env.sustain", 0.), ("op1_env.decay", 1100.), ("op1_env.sustain", 0.), ("op1_env.release", 500.),
    ]),
    ("Hollow lead", &[
        ("op1_bend.shape", 2.), ("op1_bend.bend", 60.), ("bend_env.sustain", 60.), ("lfo1.fade", 400.), ("lfo1_to.pitch", 0.25), ("voice.mode", 2.), ("voice.glide", 60.), ("op1_env.sustain", 90.),
    ]),
    ("Rubber bass", &[
        ("op1.ratio", 0.5), ("op1_bend.shape", 5.), ("op1_bend.bend", 90.), ("bend_env.decay", 240.), ("bend_env.sustain", 5.), ("op2.ratio", 0.5), ("op2.out", 50.), ("op2_bend.bend", 0.),
        ("op1_env.release", 90.), ("op2_env.release", 90.), ("voice.mode", 1.),
    ]),
    ("Ringing sweep", &[
        ("op1_bend.shape", 7.), ("op1_bend.bend", 100.), ("bend_env.attack", 1200.), ("bend_env.decay", 3000.), ("bend_env.sustain", 20.), ("op1_env.sustain", 85.), ("op1_env.release", 900.),
        ("op2.ratio", 1.), ("op2.out", 40.), ("op2_bend.shape", 1.),
    ]),
];
#[rustfmt::skip]
const ORGAN: &[(&str, Values)] = &[
    ("Full drawbars", &[
        ("low.bar4", 8.), ("low.bar2_2", 8.), ("high.bar2", 8.), ("high.bar1_3", 8.), ("high.bar1_1", 8.), ("high.bar1", 8.), ("speaker.speed", 2.), ("out.level", -10.), ("out.drive", 25.),
    ]),
    ("Jazz three", &[("percussion.on", 2.), ("speaker.speed", 0.), ("speaker.chorus", 40.)]),
    ("Gospel", &[
        ("low.bar4", 6.), ("low.bar2_2", 5.), ("high.bar2", 6.), ("high.bar1", 7.), ("speaker.speed", 2.), ("out.drive", 20.), ("out.level", -8.),
    ]),
    ("Flutes", &[("low.bar16", 0.), ("low.bar5", 0.), ("low.bar4", 7.), ("high.bar2", 4.), ("keys.attack", 25.), ("keys.release", 90.), ("percussion.click", 0.)]),
    ("Church", &[
        ("low.bar16", 8.), ("low.bar5", 0.), ("low.bar4", 8.), ("high.bar2", 7.), ("high.bar1_3", 4.), ("high.bar1", 5.), ("speaker.speed", 0.),
        ("keys.attack", 60.), ("keys.release", 350.), ("percussion.click", 0.), ("percussion.click_off", 0.), ("out.drive", 0.),
    ]),
];
#[rustfmt::skip]
const SAMPLER: &[(&str, Values)] = &[
    ("Plain", &[]),
    ("Soft keys", &[("filter.cutoff", 3000.), ("filter.envelope", 1.), ("filter_env.decay", 900.), ("amp_env.release", 350.)]),
    ("Slow swell", &[("amp_env.attack", 700.), ("amp_env.release", 1500.), ("lfo1.rate", 4.5), ("lfo1.fade", 900.), ("lfo1_to.pitch", 0.1)]),
    ("Muted", &[("filter.cutoff", 900.), ("filter.resonance", 20.), ("amp_env.decay", 300.), ("amp_env.sustain", 0.)]),
];

/// Name, sound, tune, decay, four knobs, gain, pan and choke group.
type Row = (&'static str, usize, f32, f32, [f32; 4], f32, f32, f32);
const fn at(name: &str) -> usize {
    let mut i = 0;
    while i < ENGINES.len() {
        let (a, b) = (ENGINES[i].as_bytes(), name.as_bytes());
        let mut same = a.len() == b.len();
        let mut k = 0;
        while same && k < a.len() {
            same = a[k] == b[k];
            k += 1;
        }
        if same {
            return i;
        }
        i += 1;
    }
    panic!("no such drum")
}
const KICK: usize = at("Kick");
const SNARE: usize = at("Snare");
const HAT: usize = at("Hat");
const CLAP: usize = at("Clap");
const TOM: usize = at("Tom");
const COWBELL: usize = at("Cowbell");
const CYMBAL: usize = at("Cymbal");
const PERC: usize = at("Perc");
/// Sixteen pads that follow General MIDI from its bass drum on.
const STUDIO: [Row; 16] = [
    ("Kick", KICK, 0., 420., [50., 35., 30., 10.], 0., 0., 0.),
    ("Rim", PERC, 7., 60., [40., 70., 40., 0.], -4., 10., 0.),
    ("Snare", SNARE, 0., 260., [60., 45., 50., 10.], -1., 0., 0.),
    ("Clap", CLAP, 0., 240., [50., 40., 50., 40.], -3., 0., 0.),
    (
        "Snare 2",
        SNARE,
        3.,
        180.,
        [75., 65., 30., 20.],
        -2.,
        0.,
        0.,
    ),
    (
        "Low tom",
        TOM,
        -5.,
        520.,
        [40., 40., 25., 0.],
        -2.,
        -30.,
        0.,
    ),
    (
        "Closed hat",
        HAT,
        0.,
        70.,
        [45., 60., 40., 20.],
        -7.,
        15.,
        1.,
    ),
    ("Mid tom", TOM, 0., 460., [40., 40., 25., 0.], -2., -10., 0.),
    (
        "Pedal hat",
        HAT,
        -1.,
        45.,
        [45., 50., 20., 20.],
        -9.,
        15.,
        1.,
    ),
    ("High tom", TOM, 5., 400., [40., 40., 25., 0.], -2., 10., 0.),
    (
        "Open hat",
        HAT,
        0.,
        620.,
        [50., 60., 35., 30.],
        -8.,
        15.,
        1.,
    ),
    (
        "Low conga",
        TOM,
        9.,
        260.,
        [15., 20., 45., 0.],
        -4.,
        -20.,
        0.,
    ),
    (
        "High conga",
        TOM,
        14.,
        220.,
        [15., 20., 45., 0.],
        -4.,
        20.,
        0.,
    ),
    (
        "Crash",
        CYMBAL,
        0.,
        2600.,
        [55., 40., 60., 60.],
        -9.,
        -25.,
        0.,
    ),
    ("Clave", PERC, 12., 90., [70., 40., 10., 0.], -5., 25., 0.),
    (
        "Ride",
        CYMBAL,
        5.,
        1800.,
        [75., 60., 25., 40.],
        -11.,
        30.,
        0.,
    ),
];
const MACHINE: [Row; 16] = [
    (
        "Long kick",
        KICK,
        -3.,
        1100.,
        [35., 25., 15., 0.],
        0.,
        0.,
        0.,
    ),
    ("Rim", PERC, 12., 40., [30., 80., 30., 10.], -5., 0., 0.),
    ("Snare", SNARE, -2., 200., [45., 30., 60., 0.], -1., 0., 0.),
    ("Clap", CLAP, 0., 380., [60., 45., 80., 20.], -3., 0., 0.),
    ("Snap", SNARE, 5., 110., [85., 80., 20., 0.], -3., 0., 0.),
    ("Low tom", TOM, -7., 700., [25., 60., 0., 0.], -2., -25., 0.),
    (
        "Closed hat",
        HAT,
        3.,
        50.,
        [80., 70., 20., 0.],
        -8.,
        10.,
        1.,
    ),
    ("Mid tom", TOM, -2., 600., [25., 60., 0., 0.], -2., 0., 0.),
    ("Shaker", HAT, 7., 60., [0., 80., 10., 0.], -8., -15., 0.),
    ("High tom", TOM, 4., 500., [25., 60., 0., 0.], -2., 25., 0.),
    ("Open hat", HAT, 3., 480., [80., 70., 20., 0.], -9., 10., 1.),
    (
        "Cowbell",
        COWBELL,
        0.,
        320.,
        [45., 45., 50., 0.],
        -6.,
        15.,
        0.,
    ),
    (
        "Low bell",
        COWBELL,
        -5.,
        280.,
        [30., 40., 50., 0.],
        -6.,
        -15.,
        0.,
    ),
    (
        "Cymbal",
        CYMBAL,
        3.,
        2200.,
        [85., 55., 40., 20.],
        -10.,
        0.,
        0.,
    ),
    ("Clave", PERC, 16., 70., [80., 20., 0., 0.], -6., 0., 0.),
    ("Click", PERC, 24., 15., [20., 50., 60., 0.], -6., 0., 0.),
];

fn kit(name: &str, rows: &[Row]) -> Patch {
    let mut p = Patch::new(Kind::Drums);
    p.name = name.into();
    for (i, r) in rows.iter().enumerate() {
        let id = |x: &str| format!("pad{:02}.{x}", i + 1);
        p.pad_mut(i).name = r.0.into();
        for (x, value) in [
            ("engine", r.1 as f32),
            ("tune", r.2),
            ("decay", r.3),
            ("a", r.4[0]),
            ("b", r.4[1]),
            ("c", r.4[2]),
            ("d", r.4[3]),
            ("gain", r.5),
            ("pan", r.6),
            ("choke", r.7),
        ] {
            p.set(&id(x), value);
        }
    }
    p
}
/// Name, model, tune, decay against the usual one, knobs that stand elsewhere
/// than usual, gain, pan and choke group.
type Voiced = (
    &'static str,
    &'static str,
    f32,
    f32,
    &'static [(&'static str, f32)],
    f32,
    f32,
    f32,
);
#[rustfmt::skip]
const VOICED: [(&str, [Voiced; 16]); 8] = [
    ("Copper analogue", [
        ("Kick", "Bridge kick", 0., 1., &[], 0., 0., 0.), ("Rim", "Rimshot", 0., 1., &[], -6., -18., 0.),
        ("Snare", "Bridge snare", 0., 1., &[], -2., 0., 0.), ("Clap", "Burst clap", 0., 1., &[], -5., 6., 0.),
        ("Low tom", "Low tom", 0., 1., &[], -3., -30., 0.), ("Closed hat", "Closed hat", 0., 1., &[], -9., 12., 1.),
        ("Mid tom", "Mid tom", 0., 1., &[], -3., 0., 0.), ("Open hat", "Open hat", 0., 0.8, &[], -10., 12., 1.),
        ("High tom", "High tom", 0., 1., &[], -3., 30., 0.), ("Cowbell", "Twin cowbell", 0., 1., &[], -10., -22., 0.),
        ("Crash", "Crash", 0., 1., &[], -8., -14., 0.), ("Claves", "Claves", 0., 1., &[], -10., 24., 0.),
        ("Low conga", "Low conga", 0., 1., &[], -5., -20., 0.), ("High conga", "High conga", 0., 1., &[], -5., 20., 0.),
        ("Shaker", "Shaker", 0., 1., &[], -10., -26., 0.), ("Ride", "Ride", 0., 1., &[], -11., 22., 0.),
    ]),
    ("Club engine", [
        ("Kick", "Sweep kick", 0., 0.9, &[("Click", 55.), ("Drive", 25.), ("Hold", 25.)], 0., 0., 0.), ("Rim", "Rimshot", 2., 1., &[("Drive", 50.)], -7., 14., 0.),
        ("Snare", "Tone snare", 1., 0.9, &[("Snap", 65.)], -2., 0., 0.), ("Clap", "Burst clap", 0., 1.2, &[("Hands", 50.), ("Room", 60.)], -4., 0., 0.),
        ("Low tom", "Low tom", 2., 0.9, &[("Bend", 50.), ("Drive", 25.)], -4., -25., 0.), ("Closed hat", "Closed hat", 1., 0.8, &[("Tone", 70.), ("Metal", 75.)], -9., 8., 1.),
        ("Mid tom", "Mid tom", 2., 0.9, &[("Bend", 50.), ("Drive", 25.)], -4., 0., 0.), ("Open hat", "Open hat", 1., 0.7, &[("Tone", 65.), ("Metal", 75.)], -10., 8., 1.),
        ("High tom", "High tom", 2., 0.9, &[("Bend", 50.), ("Drive", 25.)], -4., 25., 0.), ("Ride", "Ride", 0., 0.9, &[("Bell", 55.)], -11., 20., 0.),
        ("Crash", "Crash", 0., 1.1, &[("Metal", 55.)], -8., -18., 0.), ("Shaker", "Shaker", 0., 1., &[], -10., -24., 0.),
        ("Riser", "Air sweep", 0., 1.5, &[("Upwards", 100.), ("Range", 75.)], -10., 0., 0.), ("Zap", "Zap", 0., 1., &[], -9., 10., 0.),
        ("Tambourine", "Tambourine", 0., 1., &[], -9., 26., 0.), ("Low kick", "FM kick", -3., 1.2, &[], -1., 0., 0.),
    ]),
    ("Deep room", [
        ("Kick", "Sweep kick", -2., 1.6, &[("Click", 12.), ("Sweep", 40.), ("Drive", 5.)], 0., 0., 0.), ("Block", "Wood block", -4., 1., &[], -8., -20., 0.),
        ("Snare", "Bridge snare", -2., 1.3, &[("Snap", 45.), ("Snap tone", 35.)], -2., 0., 0.), ("Clap", "Burst clap", -3., 1.5, &[("Room", 75.), ("Width", 70.)], -6., 0., 0.),
        ("Low conga", "Low conga", -2., 1.2, &[], -5., -30., 0.), ("Closed hat", "Closed hat", -2., 0.9, &[("Metal", 45.)], -11., 14., 1.),
        ("High conga", "High conga", -2., 1.1, &[], -5., 30., 0.), ("Open hat", "Open hat", -3., 0.9, &[("Metal", 45.)], -12., 14., 1.),
        ("Tube", "Struck tube", -5., 1.2, &[("Material", 25.)], -7., -12., 0.), ("Ride", "Ride", -2., 1.3, &[("Shimmer", 50.)], -12., 24., 0.),
        ("Crash", "Crash", -3., 1.3, &[("Wash", 45.)], -10., -20., 0.), ("Shaker", "Shaker", -2., 1.2, &[("Grain", 60.)], -11., -28., 0.),
        ("Low tom", "Low tom", -3., 1.3, &[], -4., -18., 0.), ("Mid tom", "Mid tom", -3., 1.3, &[], -4., 4., 0.),
        ("High tom", "High tom", -3., 1.3, &[], -4., 20., 0.), ("Bell", "Alloy bell", -7., 1.4, &[], -11., 12., 0.),
    ]),
    ("Street hammer", [
        ("Kick", "FM kick", 0., 1.1, &[("Index", 55.), ("Drive", 45.), ("Click", 40.)], 0., 0., 0.), ("Rim", "Rimshot", 0., 1.2, &[("Drive", 70.)], -7., 0., 0.),
        ("Snare", "Tone snare", 0., 1.2, &[("Snap", 70.), ("Drive", 45.), ("Snap tone", 40.)], -2., 0., 0.), ("Clap", "Burst clap", -2., 1.3, &[("Drive", 40.), ("Hands", 60.)], -5., 0., 0.),
        ("Low tom", "Low tom", -4., 1.2, &[("Drive", 45.)], -4., -25., 0.), ("Closed hat", "Closed hat", 0., 0.6, &[("Drive", 30.)], -10., 10., 1.),
        ("Pedal hat", "Closed hat", -3., 0.8, &[("Strike", 15.)], -11., 10., 1.), ("Open hat", "Open hat", 0., 0.7, &[("Drive", 30.)], -12., 10., 1.),
        ("Sub drop", "Sweep kick", -7., 3.5, &[("Click", 0.), ("Sweep", 30.), ("Sweep time", 80.)], -2., 0., 2.), ("Second snare", "FM snare", 0., 1.1, &[("Drive", 35.)], -3., 8., 0.),
        ("Crash", "Crash", 0., 1., &[], -9., -15., 0.), ("Cowbell", "Twin cowbell", 3., 0.8, &[("Drive", 40.)], -11., -18., 0.),
        ("Zap", "Zap", -5., 1.3, &[("Feedback", 60.)], -9., 15., 0.), ("Tambourine", "Tambourine", 0., 0.9, &[], -10., 25., 0.),
        ("Tube", "Struck tube", -12., 1., &[("Drive", 40.)], -7., -10., 0.), ("Ride", "Ride", 0., 1., &[], -12., 20., 0.),
    ]),
    ("Small hours", [
        ("Kick", "Bridge kick", 2., 0.7, &[("Attack", 20.), ("Tone", 30.)], -1., 0., 0.), ("Claves", "Claves", -5., 1., &[], -12., -28., 0.),
        ("Snare", "Bridge snare", 3., 0.7, &[("Snap", 35.), ("Upper mode", 60.)], -4., 0., 0.), ("Clap", "Burst clap", 3., 0.6, &[("Hands", 0.), ("Room", 25.)], -9., 8., 0.),
        ("Low conga", "Low conga", 1., 0.9, &[], -5., -24., 0.), ("Closed hat", "Closed hat", 4., 0.6, &[("Metal", 35.)], -13., 15., 1.),
        ("High conga", "High conga", 1., 0.9, &[("Slap", 45.)], -5., 24., 0.), ("Open hat", "Open hat", 4., 0.5, &[("Metal", 35.)], -14., 15., 1.),
        ("Low block", "Wood block", -5., 1., &[], -9., -14., 0.), ("High block", "Wood block", 2., 0.9, &[], -9., 14., 0.),
        ("Bell", "Alloy bell", 5., 0.8, &[("Index", 25.)], -13., 20., 0.), ("Shaker", "Shaker", 3., 0.7, &[("Back stroke", 45.)], -11., -20., 0.),
        ("Low tube", "Struck tube", -5., 0.9, &[], -8., -18., 0.), ("High tube", "Struck tube", 2., 0.8, &[], -8., 18., 0.),
        ("Tambourine", "Tambourine", 2., 0.7, &[], -12., 28., 0.), ("Ride", "Ride", 3., 0.7, &[("Strike", 25.)], -14., 22., 0.),
    ]),
    ("Alloy works", [
        ("Kick", "FM kick", -1., 0.9, &[("Ratio", 60.), ("Index", 50.)], 0., 0., 0.), ("Plate", "Alloy bell", -12., 0.4, &[("Index", 75.), ("Ratio", 70.)], -8., -22., 0.),
        ("Snare", "FM snare", 2., 1., &[("Index", 70.), ("Ratio", 60.)], -3., 0., 0.), ("Clap", "Burst clap", 5., 0.8, &[("Spacing", 80.)], -7., 10., 0.),
        ("Low tube", "Struck tube", -7., 1.1, &[("Material", 85.)], -6., -28., 0.), ("Closed hat", "Closed hat", 5., 0.9, &[("Density", 85.)], -10., 12., 1.),
        ("Mid tube", "Struck tube", 0., 1., &[("Material", 85.)], -6., 0., 0.), ("Open hat", "Open hat", 5., 0.8, &[("Density", 85.)], -12., 12., 1.),
        ("High tube", "Struck tube", 7., 0.9, &[("Material", 85.)], -6., 28., 0.), ("Low bell", "Alloy bell", -5., 1., &[], -10., -16., 0.),
        ("High bell", "Alloy bell", 7., 0.8, &[("Ratio", 75.)], -11., 16., 0.), ("Ride", "Ride", 5., 1., &[("Bell", 80.)], -12., 20., 0.),
        ("Crash", "Crash", 4., 1., &[("Metal", 85.)], -10., -18., 0.), ("Tambourine", "Tambourine", 4., 1.2, &[], -11., 26., 0.),
        ("Zap", "Zap", 7., 0.7, &[], -10., -10., 0.), ("Air", "Air sweep", 5., 0.8, &[("Resonance", 80.)], -12., 0., 0.),
    ]),
    ("Paper toys", [
        ("Kick", "Sweep kick", 12., 0.45, &[("Click", 45.), ("Harmonics", 0.)], -2., 0., 0.), ("Tick", "Rimshot", 9., 0.5, &[], -9., 18., 0.),
        ("Snare", "Tone snare", 10., 0.5, &[("Interval", 80.)], -4., 0., 0.), ("Snip", "Burst clap", 8., 0.4, &[("Hands", 0.), ("Spacing", 10.)], -8., -10., 0.),
        ("Low tom", "Low tom", 14., 0.6, &[("Bend", 70.)], -5., -24., 0.), ("Closed hat", "Closed hat", 9., 0.5, &[], -12., 10., 1.),
        ("Mid tom", "Mid tom", 14., 0.6, &[("Bend", 70.)], -5., 0., 0.), ("Open hat", "Open hat", 9., 0.4, &[], -13., 10., 1.),
        ("High tom", "High tom", 14., 0.6, &[("Bend", 70.)], -5., 24., 0.), ("Pip", "Claves", -12., 0.8, &[], -11., 20., 0.),
        ("Pop", "Zap", 24., 0.3, &[("Range", 30.)], -8., -20., 0.), ("Shaker", "Shaker", 7., 0.6, &[], -12., -26., 0.),
        ("Bell", "Alloy bell", 12., 0.5, &[("Index", 30.)], -12., 14., 0.), ("Block", "Wood block", 9., 0.6, &[], -9., -14., 0.),
        ("Tube", "Struck tube", 12., 0.5, &[], -8., 8., 0.), ("Puff", "Air sweep", 9., 0.4, &[("Range", 35.)], -12., 0., 0.),
    ]),
    ("Wide storm", [
        ("Kick", "Sweep kick", 0., 1.3, &[("Drive", 60.), ("Sweep", 65.), ("Hold", 30.)], 0., 0., 0.), ("Slam", "FM snare", -5., 1.6, &[("Drive", 55.), ("Noise", 75.)], -4., 0., 0.),
        ("Snare", "Bridge snare", -1., 1.5, &[("Drive", 40.), ("Snap", 65.)], -2., 0., 0.), ("Clap", "Burst clap", 0., 1.8, &[("Width", 100.), ("Room", 80.)], -5., 0., 0.),
        ("Low tom", "Low tom", -2., 1.7, &[("Drive", 30.), ("Skin", 60.)], -3., -45., 0.), ("Closed hat", "Closed hat", 0., 1., &[("Width", 70.)], -10., 0., 1.),
        ("Mid tom", "Mid tom", -2., 1.7, &[("Drive", 30.), ("Skin", 60.)], -3., 0., 0.), ("Open hat", "Open hat", 0., 1.1, &[("Width", 80.)], -11., 0., 1.),
        ("High tom", "High tom", -2., 1.7, &[("Drive", 30.), ("Skin", 60.)], -3., 45., 0.), ("Ride", "Ride", 0., 1.2, &[("Width", 80.)], -11., 18., 0.),
        ("Crash", "Crash", 0., 1.6, &[("Width", 100.)], -7., -25., 0.), ("Second crash", "Crash", 5., 1.3, &[("Width", 100.), ("Metal", 65.)], -8., 25., 0.),
        ("Rise", "Air sweep", 0., 2.5, &[("Upwards", 100.), ("Rise", 80.), ("Width", 100.)], -9., 0., 0.), ("Fall", "Air sweep", 0., 2., &[("Width", 100.), ("Range", 90.)], -9., 0., 0.),
        ("Zap", "Zap", -7., 1.8, &[("Drive", 45.)], -9., 0., 0.), ("Boom", "Bridge kick", -7., 2.5, &[("Drive", 30.)], -1., 0., 0.),
    ]),
];
/// Kits of the drums that came later.
#[rustfmt::skip]
const FURTHER: [(&str, [Voiced; 16]); 2] = [
    ("Ringing circuits", [
        ("Kick", "Bridge kick", 1., 0.8, &[("Attack", 60.)], 0., 0., 0.), ("Rim", "Ring rimshot", 0., 1., &[], -8., -18., 0.),
        ("Snare", "Bridge snare", 1., 0.8, &[("Snap", 60.)], -2., 0., 0.), ("Clap", "Two-band clap", 0., 1., &[], -5., 6., 0.),
        ("Low tom", "Bridge tom", -5., 1.1, &[], -3., -30., 0.), ("Closed hat", "Rod closed hat", 0., 1., &[], -10., 12., 1.),
        ("Mid tom", "Bridge tom", 0., 1., &[], -3., 0., 0.), ("Open hat", "Rod open hat", 0., 0.8, &[], -11., 12., 1.),
        ("High tom", "Bridge tom", 5., 0.9, &[], -3., 30., 0.), ("Cowbell", "Struck cowbell", 0., 1., &[], -10., -22., 0.),
        ("Crash", "Split cymbal", 0., 1., &[], -8., -14., 0.), ("Claves", "Claves", 0., 1., &[], -10., 24., 0.),
        ("Low conga", "Low conga", 0., 1., &[], -5., -20., 0.), ("High conga", "High conga", 0., 1., &[], -5., 20., 0.),
        ("Short cymbal", "Split cymbal", 3., 0.35, &[("High length", 70.)], -11., 20., 0.), ("Low bell", "Struck cowbell", -7., 1.4, &[("Damping", 20.)], -11., 0., 0.),
    ]),
    ("Bent sines", [
        ("Kick", "FM kick", 0., 1., &[], 0., 0., 0.), ("Rim", "FM rimshot", 0., 1., &[], -8., -18., 0.),
        ("Snare", "FM snare", 0., 1., &[], -3., 0., 0.), ("Clap", "FM clap", 0., 1., &[], -5., 6., 0.),
        ("Low tom", "FM tom", -5., 1.1, &[], -4., -30., 0.), ("Closed hat", "FM closed hat", 0., 1., &[], -11., 12., 1.),
        ("Mid tom", "FM tom", 0., 1., &[], -4., 0., 0.), ("Open hat", "FM open hat", 0., 0.8, &[], -12., 12., 1.),
        ("High tom", "FM tom", 5., 0.9, &[], -4., 30., 0.), ("Cowbell", "FM cowbell", 0., 1., &[], -10., -22., 0.),
        ("Cymbal", "FM cymbal", 0., 1., &[], -9., -14., 0.), ("Bell", "Alloy bell", 0., 0.8, &[], -11., 24., 0.),
        ("Low bell", "FM cowbell", -12., 1.6, &[("Index", 65.)], -10., -20., 0.), ("Hard tom", "FM tom", -2., 0.7, &[("Index", 85.), ("Ratio", 60.)], -6., 20., 0.),
        ("Short cymbal", "FM cymbal", 4., 0.3, &[("Index", 75.)], -12., 18., 0.), ("Zap", "Zap", 0., 1., &[], -9., 0., 0.),
    ]),
];
/// Position of a drum voice by its name.
fn voice(name: &str) -> usize {
    let at = percussion::NAMES.iter().position(|n| *n == name);
    at.unwrap_or_else(|| panic!("no {name}"))
}
fn voiced((name, rows): &(&str, [Voiced; 16])) -> Patch {
    let mut p = Patch::new(Kind::Drums);
    p.name = (*name).into();
    for (i, (label, model, tune, decay, knobs, gain, pan, choke)) in rows.iter().enumerate() {
        let model = voice(model);
        p.dress(i, model);
        p.pad_mut(i).name = (*label).into();
        let m = &percussion::MODELS[model];
        for (k, value) in [
            (1, *tune),
            (2, m.decay * decay),
            (7, *gain),
            (8, *pan),
            (9, *choke),
            (ACCENT, 40.),
        ] {
            p.put(place(i, k), value);
        }
        for (knob, value) in *knobs {
            let at = m.knobs.iter().position(|k| k.0 == *knob);
            let at = at.unwrap_or_else(|| panic!("{label} has no {knob}"));
            p.put(place(i, [3, 4, 5, 6, 14, 15][at]), *value);
        }
    }
    p
}
/// Sounds of the drum voice instrument: a model, and what is turned from where
/// it usually stands.
#[rustfmt::skip]
const DRUM: [(&str, &str, Values); 25] = [
    ("Round kick", "Sweep kick", &[]),
    ("Long bridge kick", "Bridge kick", &[("hit.decay", 1500.), ("knob.a", 25.), ("voice.mode", 1.)]),
    ("Dry snare", "Bridge snare", &[("hit.decay", 190.), ("knob.a", 45.)]),
    ("Broad clap", "Burst clap", &[("knob.f", 85.), ("knob.c", 65.)]),
    ("Bright hats", "Open hat", &[("knob.b", 70.), ("hit.decay", 420.), ("voice.mode", 1.)]),
    ("Tuned toms", "Mid tom", &[("hit.track", 100.), ("hit.decay", 520.)]),
    ("Played bell", "Alloy bell", &[("hit.track", 100.), ("hit.decay", 1900.), ("knob.c", 10.)]),
    ("Tube melody", "Struck tube", &[("hit.track", 100.), ("knob.a", 15.)]),
    ("Laser line", "Zap", &[("hit.track", 100.), ("knob.c", 45.)]),
    ("Slow riser", "Air sweep", &[("knob.e", 100.), ("hit.decay", 2600.), ("knob.b", 85.), ("knob.f", 70.)]),
    ("Narrow clap", "Two-band clap", &[("knob.b", 70.), ("knob.c", 25.), ("knob.f", 15.)]),
    ("Crushed clap", "FM clap", &[("knob.c", 80.), ("knob.d", 45.)]),
    ("Ringing rim", "Ring rimshot", &[("knob.b", 85.), ("hit.decay", 90.)]),
    ("Glass rim", "FM rimshot", &[("knob.b", 75.), ("knob.e", 15.), ("hit.decay", 110.)]),
    ("Open cowbell", "Struck cowbell", &[("hit.track", 100.), ("knob.f", 10.), ("hit.decay", 750.)]),
    ("Toy cowbell", "FM cowbell", &[("hit.track", 100.), ("knob.a", 65.), ("knob.c", 60.)]),
    ("Struck toms", "Bridge tom", &[("hit.track", 100.), ("knob.c", 60.)]),
    ("Sine toms", "FM tom", &[("hit.track", 100.), ("knob.b", 65.), ("knob.e", 45.)]),
    ("Tin tick", "Rod closed hat", &[("knob.a", 75.), ("hit.decay", 45.)]),
    ("Long rods", "Rod open hat", &[("knob.a", 80.), ("hit.decay", 1100.), ("voice.mode", 1.)]),
    ("Glass tick", "FM closed hat", &[("knob.b", 75.), ("knob.e", 10.)]),
    ("Glass hats", "FM open hat", &[("knob.a", 75.), ("hit.decay", 450.), ("voice.mode", 1.)]),
    ("Dark crash", "Split cymbal", &[("knob.a", 80.), ("knob.b", 25.), ("hit.decay", 2600.)]),
    ("Beating cymbal", "FM cymbal", &[("knob.f", 75.), ("knob.c", 15.), ("hit.decay", 2800.)]),
    ("Falling wall", "Fold kick", &[("knob.b", 80.), ("knob.c", 70.), ("knob.e", 80.), ("hit.decay", 1600.)]),
];

/// The kit from before the drum machine, one key on each pad. It sounds the
/// same down to rounding.
pub fn classic_kit() -> Patch {
    let mut p = Patch::new(Kind::Drums);
    p.name = "Classic kit".into();
    p.set("kit.soft", 1.);
    p.set("kit.base", 24.);
    for i in 0..KNOWN {
        let id = |x: &str| format!("pad{:02}.{x}", i + 1);
        p.set(&id("engine"), at("Classic") as f32);
        p.set(&id("key"), 24. + i as f32);
        p.set(&id("velocity"), 100.);
        let name = match 24 + i {
            35 | 36 => "Kick",
            37 => "Rim",
            38 | 40 => "Snare",
            39 => "Clap",
            42 => "Closed hat",
            44 => "Pedal hat",
            46 => "Open hat",
            49 | 57 => "Crash",
            51 | 59 => "Ride",
            52 => "China",
            53 => "Bell",
            55 => "Splash",
            _ => "Tom",
        };
        p.pad_mut(i).name = name.into();
    }
    p
}

/// Every factory sound of an instrument. The first is what a new one plays.
pub fn factory(kind: Kind) -> Vec<Patch> {
    let list = match kind {
        Kind::Polysynth => POLYSYNTH,
        Kind::Fm => FM,
        Kind::Wavetable => WAVETABLE,
        Kind::Phase => PHASE,
        Kind::Organ => ORGAN,
        Kind::Parts => PARTS,
        Kind::Sampler => SAMPLER,
        Kind::Drums => {
            let first = [kit("Studio kit", &STUDIO), kit("Machine kit", &MACHINE)];
            let all = first.into_iter().chain(VOICED.iter().map(voiced));
            let all = all.chain(FURTHER.iter().map(voiced));
            return all.chain([classic_kit()]).collect();
        }
        Kind::Drum => {
            let make = |(name, model, values): &(&str, &str, Values)| {
                let mut p = Patch::new(kind);
                p.dress_alone(voice(model));
                p.name = (*name).into();
                p.with(values)
            };
            return DRUM.iter().map(make).collect();
        }
    };
    let make = |(name, values): &(&str, Values)| {
        let mut p = Patch::new(kind).with(values);
        p.name = (*name).into();
        p
    };
    list.iter().map(make).collect()
}
