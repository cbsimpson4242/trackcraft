// SPDX-License-Identifier: GPL-3.0-or-later
//! Factory sounds, made of settings only.
use super::{
    drums::{ENGINES, PADS},
    Kind, Patch,
};

type Values = &'static [(&'static str, f32)];
#[rustfmt::skip]
const POLYSYNTH: &[(&str, Values)] = &[
    ("Warm pad", &[
        ("osc1.level", 60.), ("osc2.level", 60.), ("osc2.fine", 8.), ("osc2.shape", 300.), ("osc2.width", 35.),
        ("unison.voices", 3.), ("unison.detune", 14.), ("unison.spread", 80.),
        ("filter.cutoff", 1400.), ("filter.resonance", 10.), ("filter.envelope", 1.),
        ("filter_env.attack", 900.), ("filter_env.decay", 2500.), ("filter_env.sustain", 50.),
        ("amp_env.attack", 600.), ("amp_env.sustain", 85.), ("amp_env.release", 1400.),
        ("lfo1.rate", 0.3), ("lfo1.restart", 0.), ("lfo1_to.shape", 12.),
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
    ("Soft brass", &[
        ("osc2.level", 70.), ("osc2.fine", 9.), ("filter.cutoff", 700.), ("filter.envelope", 2.5), ("filter.resonance", 5.),
        ("filter_env.attack", 70.), ("filter_env.decay", 700.), ("filter_env.sustain", 45.), ("amp_env.attack", 35.), ("amp_env.sustain", 85.),
    ]),
    ("Wind", &[
        ("osc1.level", 0.), ("mix.noise", 100.), ("filter.mode", 2.), ("filter.cutoff", 900.), ("filter.resonance", 70.), ("filter.track", 100.),
        ("filter.envelope", 0.), ("lfo1.shape", 6.), ("lfo1.rate", 0.4), ("lfo1.restart", 0.), ("lfo1_to.cutoff", 1.), ("amp_env.attack", 400.), ("amp_env.release", 1500.), ("out.level", 3.),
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
/// The kit from before the drum machine, one key on each pad. It sounds the
/// same down to rounding.
pub fn classic_kit() -> Patch {
    let mut p = Patch::new(Kind::Drums);
    p.name = "Classic kit".into();
    p.set("kit.soft", 1.);
    p.set("kit.base", 24.);
    for i in 0..PADS {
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
        Kind::Sampler => SAMPLER,
        Kind::Drums => {
            return vec![
                kit("Studio kit", &STUDIO),
                kit("Machine kit", &MACHINE),
                classic_kit(),
            ]
        }
    };
    let make = |(name, values): &(&str, Values)| {
        let mut p = Patch::new(kind).with(values);
        p.name = (*name).into();
        p
    };
    list.iter().map(make).collect()
}
