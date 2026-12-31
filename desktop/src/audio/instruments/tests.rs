// SPDX-License-Identifier: GPL-3.0-or-later
//! Measurements of every instrument, through the same host that plays live.
use super::{
    dsp::{harmonics, level, FILTERS, FULL, LEVELS, SIZE},
    voices::still,
    *,
};
use std::f64::consts::TAU;

type Audio = Vec<[f32; 2]>;
fn event(at: u64, id: u64, act: Act) -> Event {
    Event {
        at,
        act,
        channel: 0,
        tag: 0,
        id,
    }
}
fn on(at: u64, id: u64, key: u8, velocity: u8) -> Event {
    let act = Act::On {
        key,
        velocity,
        time: at,
        curves: still(),
        carry: Default::default(),
    };
    event(at, id, act)
}
fn off(at: u64, id: u64) -> Event {
    event(at, id, Act::Off)
}
fn program(p: &Patch, waves: &[Vec<f32>]) -> Program {
    let waves = waves.iter().map(|w| Wave::Memory(w.clone().into()));
    Program::new(p, waves.collect(), 7, 120).unwrap()
}
/// Play events with blocks of a given size.
fn live(p: Program, events: &[Event], frames: usize, block: usize) -> Audio {
    let mut host = Host::new(p);
    let mut out = vec![[0f32; 2]; frames];
    let mut next = events.iter().peekable();
    let mut at = 0;
    while at < frames {
        while let Some(e) = next.next_if(|e| e.at <= at as u64) {
            host.event(e);
        }
        let to = next.peek().map_or(frames, |e| e.at as usize);
        let end = (at + block).min(to).min(frames);
        host.render(&mut out[at..end], None);
        host.program.finish(&mut out[at..end]);
        at = end;
    }
    out
}
fn play(p: &Patch, events: &[Event], frames: usize) -> Audio {
    live(program(p, &[]), events, frames, 256)
}
fn left(x: &[[f32; 2]]) -> Vec<f64> {
    x.iter().map(|y| y[0] as f64).collect()
}
fn rms(x: &[[f32; 2]]) -> f64 {
    let sum: f64 = x.iter().flatten().map(|v| (*v as f64).powi(2)).sum();
    (sum / (x.len().max(1) * 2) as f64).sqrt()
}
fn peak(x: &[[f32; 2]]) -> f32 {
    x.iter().flatten().fold(0., |p, v| p.max(v.abs()))
}
fn decibels(x: f64) -> f64 {
    20. * x.max(1e-12).log10()
}
/// Amplitude and phase of one frequency, under a Hann window if asked.
fn tone(x: &[f64], hertz: f64, window: bool) -> (f64, f64) {
    let n = x.len() as f64;
    let (mut re, mut im, mut all) = (0., 0., 0.);
    for (i, x) in x.iter().enumerate() {
        let w = if window {
            0.5 - 0.5 * (TAU * i as f64 / n).cos()
        } else {
            1.
        };
        let (s, c) = (TAU * hertz * i as f64 / RATE as f64).sin_cos();
        (re, im, all) = (re + x * w * c, im - x * w * s, all + w);
    }
    (2. * re.hypot(im) / all, im.atan2(re))
}
/// How far the nearest partial is from `hertz`, in cents. Compares phases of
/// two stretches, which is far finer than the length of either.
fn detuning(x: &[f64], hertz: f64) -> f64 {
    let hop = 1200;
    let size = x.len() - hop;
    let a = tone(&x[..size], hertz, true).1;
    let b = tone(&x[hop..], hertz, true).1;
    let turn = TAU * hertz * hop as f64 / RATE as f64;
    let off = (b - a - turn).rem_euclid(TAU);
    let off = if off > TAU / 2. { off - TAU } else { off };
    let found = hertz + off / TAU * RATE as f64 / hop as f64;
    1200. * (found / hertz).log2()
}
fn hertz(key: f64) -> f64 {
    440. * ((key - 69.) / 12.).exp2()
}
/// An envelope that opens at once and stays.
const HELD: [(&str, f32); 3] = [
    ("amp_env.attack", 0.),
    ("amp_env.sustain", 100.),
    ("amp_env.velocity", 0.),
];
const OPEN: [(&str, f32); 4] = [
    ("filter.cutoff", 20_000.),
    ("filter.envelope", 0.),
    ("filter.track", 0.),
    ("filter.resonance", 0.),
];
fn plain(kind: Kind) -> Patch {
    Patch::new(kind).with(&HELD).with(&OPEN)
}
/// One cycle of a sine in each period, recorded at A3.
fn recording(frames: usize) -> Vec<f32> {
    (0..frames)
        .flat_map(|i| [(TAU * 220. * i as f64 / RATE as f64).sin() as f32 * 0.5; 2])
        .collect()
}

#[test]
fn parameters_have_stable_ids_and_sane_ranges() {
    for kind in Kind::ALL {
        let p = Patch::new(kind);
        let mut seen = std::collections::HashSet::new();
        for (i, (id, param, value)) in list(&p).enumerate() {
            assert!(seen.insert(id.clone()), "{id}");
            assert_eq!(kind.layout().find(&id), Some(i));
            assert!(param.min < param.max && param.holds(value), "{id}");
            assert!(!param.show(value).is_empty());
            // Every step moves, stays in range, and the way back is there.
            for fine in [false, true] {
                for start in [param.min, value, param.max] {
                    let up = param.turn(start, 1, fine);
                    let down = param.turn(start, -1, fine);
                    assert!(param.holds(up) && param.holds(down), "{id} {up} {down}");
                    assert!(start == param.max || up > start, "{id}: {start} to {up}");
                    let wraps = matches!(param.unit, Unit::Choice(_));
                    assert!(start == param.min || down < start || wraps, "{id}");
                }
            }
        }
        assert!(seen.len() >= 25 && !Patch::new(kind).set("no.such", 1.));
    }
    // These are written in projects and used by automation.
    for (kind, id) in [
        (Kind::Polysynth, "filter.cutoff"),
        (Kind::Polysynth, "osc2.shape"),
        (Kind::Polysynth, "lfo2_to.pitch"),
        (Kind::Wavetable, "osc1.position"),
        (Kind::Fm, "to1.from2"),
        (Kind::Phase, "op3_bend.shape"),
        (Kind::Organ, "low.bar16"),
        (Kind::Sampler, "amp_env.release"),
        (Kind::Drums, "kit.base"),
        (Kind::Drums, "pad64.decay"),
    ] {
        assert!(kind.layout().find(id).is_some(), "{id}");
    }
}

#[test]
fn patches_survive_writing_and_refuse_nonsense() -> Result<()> {
    for kind in Kind::ALL {
        for mut p in factory(kind) {
            assert!(!p.name.is_empty());
            p.pad_mut(2).name = "Mine".into();
            let text = serde_json::to_string(&p)?;
            assert_eq!(serde_json::from_str::<Patch>(&text)?, p);
        }
        // Defaults take no room.
        let text = serde_json::to_string(&Patch::new(kind))?;
        assert!(text.len() < 30, "{text}");
    }
    for bad in [
        r#"{"kind":"Theremin"}"#,
        r#"{"kind":"Fm","values":{"op1.nothing":1}}"#,
        r#"{"kind":"Fm","values":{"op1.out":101}}"#,
        r#"{"kind":"Polysynth","values":{"unison.voices":2.5}}"#,
        r#"{"kind":"Polysynth","extra":1}"#,
        r#"{"kind":"Sampler","zones":[{"sample":0,"low":5,"high":4,"soft":1,"loud":9,"root":1,"start":0,"end":9}]}"#,
        r#"{"kind":"Sampler","zones":[{"sample":0,"low":0,"high":4,"soft":1,"loud":9,"root":1,"start":0,"end":9,"repeat":[2,8],"fade":3}]}"#,
    ] {
        assert!(serde_json::from_str::<Patch>(bad).is_err(), "{bad}");
    }
    Ok(())
}

#[test]
fn every_instrument_is_in_tune_across_the_keyboard() {
    let mut sampler = plain(Kind::Sampler);
    sampler.zones = vec![Zone::new("A3".into(), 0, 200_000, 57)];
    sampler.zones[0].repeat = Some((48_000, 96_000));
    let fm = Patch::new(Kind::Fm).with(&[("op1_env.sustain", 100.), ("lfo1_to.pitch", 0.)]);
    let phase =
        Patch::new(Kind::Phase).with(&[("op1_env.sustain", 100.), ("bend_env.sustain", 100.)]);
    let organ = Patch::new(Kind::Organ).with(&[
        ("low.bar16", 0.),
        ("low.bar5", 0.),
        ("speaker.speed", 0.),
        ("percussion.click", 0.),
    ]);
    let source = [recording(200_000)];
    for (p, waves) in [
        (plain(Kind::Polysynth), &[][..]),
        (plain(Kind::Polysynth).with(&[("osc1.shape", 300.)]), &[]),
        (plain(Kind::Wavetable), &[]),
        (fm, &[]),
        (phase, &[]),
        (organ, &[]),
        (sampler, &source),
    ] {
        for key in (24..=108).step_by(7) {
            let out = live(program(&p, waves), &[on(0, 1, key, 100)], 40_000, 256);
            let f = hertz(key as f64);
            let x = left(&out[4_000..]);
            let off = detuning(&x, f);
            assert!(off.abs() < 0.5, "{:?} key {key}: {off} cents", p.kind);
            // It is the fundamental that was found, not a trace of something.
            assert!(tone(&x, f, true).0 > 0.02, "{:?} key {key}", p.kind);
        }
    }
    // Tuned drums follow their knob.
    let mut kit = Patch::new(Kind::Drums);
    for (id, x) in [("engine", 6.), ("a", 0.), ("c", 0.), ("decay", 3_000.)] {
        kit.set(&format!("pad01.{id}"), x);
    }
    for tune in [-12., 0., 7., 24.] {
        kit.set("pad01.tune", tune);
        let x = left(&play(&kit, &[on(0, 1, 36, 100)], 24_000)[2_000..]);
        let off = detuning(&x, 98. * (tune as f64 / 12.).exp2());
        assert!(off.abs() < 2., "tom at {tune}: {off} cents");
    }
}

/// Everything that is not a harmonic of `f`, relative to all of it, in dB.
fn strays(x: &[f64], f: f64) -> f64 {
    const N: usize = 1 << 15;
    let mut re: Vec<f64> = (0..N)
        .map(|i| {
            let c = |k: f64| (TAU * k * i as f64 / N as f64).cos();
            x[i] * (0.35875 - 0.48829 * c(1.) + 0.14128 * c(2.) - 0.01168 * c(3.))
        })
        .collect();
    let mut im = vec![0.; N];
    // Plain radix two, decimated in time.
    for i in 0..N {
        let j = i.reverse_bits() >> (usize::BITS - N.trailing_zeros());
        if i < j {
            re.swap(i, j);
        }
    }
    let mut half = 1;
    while half < N {
        for k in 0..half {
            let (s, c) = (-TAU / 2. * k as f64 / half as f64).sin_cos();
            for a in (k..N).step_by(half * 2) {
                let b = a + half;
                let (p, q) = (re[b] * c - im[b] * s, re[b] * s + im[b] * c);
                (re[b], im[b]) = (re[a] - p, im[a] - q);
                (re[a], im[a]) = (re[a] + p, im[a] + q);
            }
        }
        half *= 2;
    }
    let bin = RATE as f64 / N as f64;
    let (mut all, mut stray) = (0., 0.);
    for k in 8..N / 2 {
        let power = re[k].powi(2) + im[k].powi(2);
        let near = (k as f64 * bin / f).round().max(1.) * f;
        all += power;
        if (k as f64 * bin - near).abs() > 8. * bin {
            stray += power;
        }
    }
    10. * (stray.max(1e-30) / all).log10()
}
/// Hold a note at an exact frequency.
fn exactly(f: f64) -> Event {
    let pitch = 69. + 12. * (f / 440.).log2();
    let key = pitch.round();
    let mut curves = still();
    curves[0] = Curve::flat((pitch - key) as f32);
    let act = Act::On {
        key: key as u8,
        velocity: 127,
        time: 0,
        curves,
        carry: Default::default(),
    };
    event(0, 1, act)
}

#[test]
fn oscillators_do_not_alias_at_high_notes() {
    for f in [1_009., 2_113., 3_907., 7_019.] {
        for shape in [0., 60., 100., 150., 200., 250., 300.] {
            let p = plain(Kind::Polysynth).with(&[("osc1.shape", shape), ("osc1.width", 30.)]);
            let out = play(&p, &[exactly(f)], 50_000);
            let stray = strays(&left(&out[2_000..]), f);
            assert!(stray < -65., "shape {shape} at {f} Hz: {stray} dB");
        }
        for table in 0..analog::WAVETABLES.len() {
            for position in [0., 47., 100.] {
                let p = plain(Kind::Wavetable)
                    .with(&[("osc1.table", table as f32), ("osc1.position", position)]);
                let out = play(&p, &[exactly(f)], 50_000);
                let stray = strays(&left(&out[2_000..]), f);
                assert!(stray < -65., "table {table} at {f} Hz: {stray} dB");
            }
        }
    }
    // Synced oscillators jump. The steps are band-limited too, though less.
    let sync = plain(Kind::Polysynth).with(&[
        ("osc1.level", 0.),
        ("osc2.level", 100.),
        ("osc2.tune", 7.),
        ("mix.sync", 1.),
    ]);
    for (f, most) in [(499., -50.), (1_009., -45.), (2_113., -40.), (4_001., -35.)] {
        let out = play(&sync, &[exactly(f)], 50_000);
        let stray = strays(&left(&out[2_000..]), f);
        assert!(stray < most, "sync at {f} Hz: {stray} dB");
    }
}

#[test]
fn tables_hold_no_harmonic_past_half_the_rate() {
    for share in [0.0003, 0.001, 0.01, 0.07, 0.2, 0.49] {
        let l = level(share);
        assert!(harmonics(l) as f32 * share <= 0.5, "{share}");
        // Nor do they give up more than a third of an octave.
        let room = (0.5 / share).min(FULL as f32);
        assert!(harmonics(l) as f32 >= (room / 1.27).floor(), "{share}");
    }
    assert_eq!(harmonics(LEVELS - 1), 1);
    // The stored cycles really stop at their last harmonic.
    for table in 0..analog::WAVETABLES.len() {
        for mip in [&analog::wavetable(table)[0], &analog::wavetable(table)[13]] {
            for l in [0, 9, 18, 27] {
                let x: Vec<f64> = mip.at(l)[..SIZE].iter().map(|x| *x as f64).collect();
                let bin = RATE as f64 / SIZE as f64;
                for k in [harmonics(l) + 1, harmonics(l) * 2, SIZE / 2 - 1] {
                    let k = k.min(SIZE / 2 - 1);
                    if k > harmonics(l) {
                        let found = tone(&x, bin * k as f64, false).0;
                        assert!(found < 1e-5, "table {table} level {l} harmonic {k}");
                    }
                }
            }
        }
    }
}

#[test]
fn filter_follows_its_cutoff_and_drawn_curve() {
    // White noise in, spectrum out, against the curve that pages draw.
    for (mode, name) in FILTERS.iter().enumerate() {
        for (cutoff, resonance) in [(300f32, 0.), (1_000., 60.), (5_000., 85.)] {
            let mut filter = dsp::Filter::default();
            let mut noise = dsp::Noise::new(3);
            let n = 96_000;
            let dry: Vec<f32> = (0..n).map(|_| noise.white()).collect();
            let mut wet: Audio = dry.iter().map(|x| [*x; 2]).collect();
            for block in wet.chunks_mut(TICK) {
                filter.tune(mode, cutoff, resonance / 100., 0.);
                filter.run(block);
            }
            let (dry, wet) = (dry[n / 2..].iter().map(|x| *x as f64), left(&wet[n / 2..]));
            let dry: Vec<f64> = dry.collect();
            for f in [
                60., 200., 300., 700., 1_000., 2_500., 5_000., 9_000., 15_000.,
            ] {
                // Mean power over a narrow band around f.
                let (mut before, mut after, mut want) = (0., 0., 0.);
                for k in -12..=12 {
                    let f = f + k as f64;
                    let gain = dsp::response(mode, cutoff, resonance / 100., f as f32, Rate::FILE) as f64;
                    let power = tone(&dry, f, true).0.powi(2);
                    before += power;
                    after += tone(&wet, f, true).0.powi(2);
                    want += power * gain * gain;
                }
                let measured = 10. * (after / before).log10();
                let drawn = 10. * (want / before).log10();
                let near = (measured - drawn).abs() < 1. || (measured < -45. && drawn < -45.);
                assert!(near, "{name} {cutoff} at {f}: {measured} dB, drawn {drawn}");
            }
        }
    }
    let at = |mode, f| decibels(dsp::response(mode, 1_000., 0., f, Rate::FILE) as f64);
    // Flat below, 3 dB down at the cutoff, then 12 or 24 dB for each octave.
    assert!(at(0, 50.).abs() < 0.1 && (at(0, 1_000.) + 3.).abs() < 0.1);
    assert!((at(1, 1_000.) + 3.).abs() < 0.1);
    assert!((at(0, 2_000.) - at(0, 4_000.) - 12.).abs() < 1.);
    assert!((at(1, 2_000.) - at(1, 4_000.) - 24.).abs() < 1.5);
    assert!(at(2, 1_000.).abs() < 0.1 && at(4, 1_000.) < -60. && at(3, 8_000.) > -0.2);
    // Key tracking moves it with the notes.
    let p = plain(Kind::Polysynth).with(&[
        ("osc1.shape", 200.),
        ("filter.cutoff", 500.),
        ("filter.track", 100.),
    ]);
    let share = |key: u8| {
        let x = left(&play(&p, &[on(0, 1, key, 100)], 24_000)[4_800..]);
        let f = hertz(key as f64);
        tone(&x, f * 4., true).0 / tone(&x, f, true).0
    };
    assert!((share(48) / share(84) - 1.).abs() < 0.15);
}
use super::dsp::TICK;

#[test]
fn envelopes_keep_their_times() {
    let p = Patch::new(Kind::Polysynth).with(&OPEN).with(&[
        ("osc1.shape", 300.),
        ("amp_env.attack", 100.),
        ("amp_env.decay", 200.),
        ("amp_env.sustain", 50.),
        ("amp_env.release", 300.),
        ("amp_env.velocity", 0.),
        ("out.level", 0.),
    ]);
    // A square of constant height shows its envelope.
    let events = [on(480, 1, 72, 127), off(48_480, 1)];
    let x = play(&p, &events, 80_000);
    let height = |ms: usize| {
        let at = 480 + ms * 48;
        peak(&x[at - 60..at + 60]) as f64
    };
    let full = height(102);
    for (ms, want) in [(25, 0.25), (50, 0.5), (75, 0.75), (300, 0.5), (900, 0.5)] {
        let got = height(ms) / full;
        assert!((got - want).abs() < 0.03, "{ms} ms: {got}");
    }
    // Decay falls fast first. Half way it has covered most of the distance.
    assert!((height(200) / full - 0.538).abs() < 0.03);
    assert_eq!(peak(&x[..480]), 0.);
    assert!(peak(&x[48_480 + 270 * 48..48_480 + 290 * 48]) > 1e-5);
    assert_eq!(peak(&x[48_480 + 300 * 48 + 2..]), 0.);
    // The curve on the page is the one that is heard.
    let adsr = dsp::Adsr::ms(100., 200., 0.5, 300., Rate::FILE);
    for ms in [10, 60, 140, 260] {
        let drawn = adsr.level(ms as f32 * 48.) as f64;
        assert!((height(ms) / full - drawn).abs() < 0.03, "{ms} ms");
    }
}

#[test]
fn voices_are_limited_stolen_and_let_go() {
    let base = plain(Kind::Polysynth).with(&[("amp_env.release", 100.)]);
    for limit in [1u8, 4, 16, 64] {
        let p = base.clone().with(&[("voice.count", limit as f32)]);
        let mut host = Host::new(program(&p, &[]));
        let mut out = [[0f32; 2]; 200];
        for i in 0..100u64 {
            host.event(&on(i * 200, i, 20 + i as u8, 90));
            host.render(&mut out, None);
            // Stolen voices fade within two milliseconds.
            assert!(host.sounding() <= limit as usize + 1);
        }
        assert_eq!(host.sounding(), limit as usize);
        host.event(&event(20_000, 0, Act::Release));
        for _ in 0..25 {
            host.render(&mut out, None);
        }
        assert_eq!(host.sounding(), 0);
    }
    // A released voice goes before one that is held, however old.
    let p = base.clone().with(&[("voice.count", 2.)]);
    let events = [
        on(0, 1, 57, 100),
        on(100, 2, 69, 100),
        off(9_000, 2),
        on(9_100, 3, 81, 100),
    ];
    let x = left(&play(&p, &events, 24_000)[12_000..]);
    let has = |f: f64| tone(&x, f, true).0 > 0.05;
    assert!(has(220.) && has(880.));
    let second = tone(&x, 440., true).0 / tone(&x, 220., true).0;
    assert!((second - 0.5).abs() < 0.6, "only the harmonics are left");
    // No voice clicks, however it ends.
    let events: Vec<_> = (0..40)
        .map(|i| on(i * 1_200, i, 40 + i as u8, 100))
        .collect();
    let p = p.with(&[("osc1.shape", 0.), ("amp_env.attack", 5.)]);
    let x = play(&p, &events, 50_000);
    let jump = x.windows(2).map(|w| (w[1][0] - w[0][0]).abs());
    assert!(jump.fold(0., f32::max) < 0.06);
    // More notes at once than the pool can hold do no harm.
    let mut host = Host::new(program(&base.with(&[("voice.count", 64.)]), &[]));
    for i in 0..2_000 {
        host.event(&on(0, i, (i % 128) as u8, 90));
    }
    let mut out = [[0f32; 2]; 256];
    host.render(&mut out, None);
    assert!(peak(&out).is_finite() && host.sounding() == 64);
}

#[test]
fn mono_and_legato_share_one_voice_and_glide() {
    let steps = |mode: f32, glide: f32| {
        let p = plain(Kind::Polysynth).with(&[
            ("voice.mode", mode),
            ("voice.glide", glide),
            ("amp_env.attack", 20.),
            ("osc1.shape", 0.),
        ]);
        let events = [
            on(0, 1, 57, 100),
            on(24_000, 2, 69, 100),
            off(48_000, 2),
            off(72_000, 1),
        ];
        play(&p, &events, 96_000)
    };
    for mode in [1., 2.] {
        let x = steps(mode, 0.);
        let part = |a: usize| left(&x[a..a + 12_000]);
        assert!(detuning(&part(8_000), 220.).abs() < 1.);
        assert!(detuning(&part(30_000), 440.).abs() < 1.);
        // Back to the key that is still down.
        assert!(detuning(&part(54_000), 220.).abs() < 1.);
        assert!(tone(&part(30_000), 220., true).0 < 0.001);
        // Striking again starts from the present level, so nothing dips.
        assert!(peak(&x[24_000..24_240]) > 0.15);
    }
    // Half way through the glide the pitch is half way up.
    let x = steps(2., 500.);
    let middle = left(&x[24_000 + 12_000 - 1_500..24_000 + 12_000 + 1_500]);
    let pitch = |x: &[f64]| {
        let ups = x.windows(2).filter(|w| w[0] <= 0. && w[1] > 0.).count();
        ups as f64 * RATE as f64 / x.len() as f64
    };
    let half = 1200. * (pitch(&middle) / 220.).log2();
    assert!((half - 600.).abs() < 100., "{half}");
    assert!(detuning(&left(&x[50_000 + 24_000..50_000 + 24_100 + 2_400]), 220.).is_finite());
    // Poly plays both.
    let x = steps(0., 0.);
    let both = left(&x[30_000..42_000]);
    assert!(tone(&both, 220., true).0 > 0.1 && tone(&both, 440., true).0 > 0.1);
}

#[test]
fn unison_widens_and_detunes() {
    let wide = |voices: f32, spread: f32, detune: f32| {
        let p = plain(Kind::Polysynth).with(&[
            ("unison.voices", voices),
            ("unison.spread", spread),
            ("unison.detune", detune),
        ]);
        let x = play(&p, &[on(0, 1, 60, 100)], 48_000);
        let x = &x[4_800..];
        let side = x.iter().map(|y| [y[0] - y[1]; 2]).collect::<Vec<_>>();
        (rms(&side) / rms(x), rms(x))
    };
    assert_eq!(wide(1., 100., 20.).0, 0.);
    assert_eq!(wide(5., 0., 20.).0, 0.);
    let (some, all) = (wide(5., 40., 20.).0, wide(5., 100., 20.).0);
    assert!(some > 0.2 && all > some + 0.2, "{some} {all}");
    // More voices do not get much louder.
    let (one, eight) = (wide(1., 0., 20.).1, wide(8., 100., 20.).1);
    assert!((decibels(eight / one)).abs() < 3.);
    // The outer voices sit at the detune on both sides.
    let p = plain(Kind::Polysynth).with(&[
        ("osc1.shape", 0.),
        ("unison.voices", 2.),
        ("unison.detune", 50.),
        ("unison.spread", 100.),
    ]);
    let x = play(&p, &[on(0, 1, 69, 100)], 60_000);
    let ends: Vec<f64> = [0, 1]
        .map(|c| {
            let one: Vec<f64> = x[4_800..].iter().map(|y| y[c] as f64).collect();
            detuning(&one, 440.)
        })
        .into();
    assert!((ends[0].abs() - 50.).abs() < 1. && (ends[0] + ends[1]).abs() < 1.);
}

#[test]
fn fm_matrix_makes_the_sidebands_it_should() {
    let base = Patch::new(Kind::Fm).with(&[
        ("to1.from2", 0.),
        ("op1_env.sustain", 100.),
        ("op1_env.decay", 0.),
        ("op1_env.velocity", 0.),
        ("op2_env.sustain", 100.),
        ("op2_env.decay", 0.),
        ("op2_env.velocity", 0.),
        ("op2.ratio", 3.),
        ("extra.key", 0.),
        ("op1.out", 100.),
    ]);
    let spectrum = |p: &Patch| {
        let x = left(&play(p, &[on(0, 1, 57, 127)], 52_800)[4_800..]);
        move |k: f64| tone(&x, 220. * k, true).0
    };
    let pure = spectrum(&base);
    assert!(pure(1.) > 0.2 && [2., 3., 4., 7.].iter().all(|k| pure(*k) < 1e-4));
    // An index of 2 gives the levels of the Bessel functions of 2.
    let depth = 100. * (2f32 / 8.).sqrt();
    let two = spectrum(&base.clone().with(&[("to1.from2", depth)]));
    let carrier = pure(1.);
    for (k, want) in [(1., 0.2239), (4., 0.5767), (7., 0.3528), (10., 0.1289)] {
        let got = two(k) / carrier;
        // Sidebands below zero fold back between these, not onto them.
        assert!((got - want).abs() < 0.02, "partial {k}: {got}, not {want}");
    }
    // Every cell works, and only as far as it is turned up.
    for to in 1..=4 {
        for from in 1..=4 {
            let mut p = base.clone();
            for i in 1..=4 {
                p.set(&format!("op{i}.out"), if i == to { 100. } else { 0. });
                p.set(&format!("op{i}.ratio"), i as f32);
                p.set(&format!("op{i}_env.sustain"), 100.);
            }
            let id = format!("to{to}.from{from}");
            let still = play(&p, &[on(0, 1, 57, 127)], 24_000);
            p.set(&id, 60.);
            let moved = play(&p, &[on(0, 1, 57, 127)], 24_000);
            let change: Audio = still
                .iter()
                .zip(&moved)
                .map(|(a, b)| [a[0] - b[0], a[1] - b[1]])
                .collect();
            assert!(rms(&change) > 0.02, "{id}");
            assert!(peak(&moved) < 1.2);
        }
    }
    // Full feedback everywhere stays finite.
    let mut wild = base;
    for to in 1..=4 {
        for from in 1..=4 {
            wild.set(&format!("to{to}.from{from}"), 100.);
        }
    }
    let x = play(&wild, &[on(0, 1, 100, 127)], 48_000);
    assert!(peak(&x) < 2. && rms(&x) > 0.05);
    // A fixed operator ignores the keys.
    let fixed = Patch::new(Kind::Fm).with(&[
        ("op1.fixed", 1.),
        ("op1.hertz", 500.),
        ("to1.from2", 0.),
        ("op1_env.sustain", 100.),
    ]);
    for key in [40, 80] {
        let x = left(&play(&fixed, &[on(0, 1, key, 100)], 30_000)[4_000..]);
        assert!(detuning(&x, 500.).abs() < 0.1);
    }
}

#[test]
fn phase_shapes_brighten_and_stay_centred() {
    for shape in 0..8 {
        let sound = |bend: f32| {
            let p = Patch::new(Kind::Phase).with(&[
                ("op1_bend.shape", shape as f32),
                ("op1_bend.bend", bend),
                ("op1_env.sustain", 100.),
                ("op1_env.decay", 0.),
                ("bend_env.sustain", 100.),
                ("bend_env.velocity", 0.),
                ("bend_env.attack", 0.),
            ]);
            left(&play(&p, &[on(0, 1, 57, 127)], 52_800)[4_800..])
        };
        let (soft, hard) = (sound(0.), sound(100.));
        let high = |x: &[f64]| -> f64 {
            let all: f64 = (6..40)
                .map(|k| tone(x, 220. * k as f64, true).0.powi(2))
                .sum();
            all.sqrt()
        };
        if shape > 0 {
            assert!(
                high(&hard) > 0.02 && high(&hard) > high(&soft) * 3.,
                "{shape}"
            );
        }
        let mean = hard.iter().sum::<f64>() / hard.len() as f64;
        assert!(mean.abs() < 0.03, "shape {shape} leans to {mean}");
    }
}

#[test]
fn organ_drawbars_percussion_and_click() {
    let only = |id: &str| {
        let mut p = Patch::new(Kind::Organ).with(&[
            ("low.bar16", 0.),
            ("low.bar5", 0.),
            ("low.bar8", 0.),
            ("speaker.speed", 0.),
            ("percussion.click", 0.),
            ("percussion.click_off", 0.),
            ("out.drive", 0.),
        ]);
        p.set(id, 8.);
        p
    };
    for (id, times) in [
        ("low.bar16", 0.5),
        ("low.bar5", 1.5),
        ("low.bar8", 1.),
        ("low.bar4", 2.),
        ("low.bar2_2", 3.),
        ("high.bar2", 4.),
        ("high.bar1_3", 5.),
        ("high.bar1_1", 6.),
        ("high.bar1", 8.),
    ] {
        let x = left(&play(&only(id), &[on(0, 1, 57, 100)], 30_000)[4_000..]);
        assert!(detuning(&x, 220. * times).abs() < 0.2, "{id}");
        assert!(tone(&x, 220. * times, true).0 > 0.05);
    }
    // Only the first key of a phrase gets percussion, and it dies away.
    let p = only("low.bar8").with(&[("percussion.on", 1.), ("percussion.decay", 200.)]);
    let second = |events: &[Event], at: usize| {
        let x = left(&play(&p, events, 48_000)[at..at + 2_400]);
        tone(&x, 880., true).0
    };
    let first = [on(0, 1, 69, 100)];
    assert!(second(&first, 480) > 0.02 && second(&first, 24_000) < 0.001);
    let late = [on(0, 9, 40, 100), on(12_000, 1, 69, 100)];
    assert!(second(&late, 12_480) < 0.01);
    // The click is short and bright.
    let dull = only("low.bar8");
    let click = dull.clone().with(&[("percussion.click", 100.)]);
    let [a, b] = [&dull, &click].map(|p| play(p, &[on(0, 1, 57, 100)], 9_600));
    let gap = |r: std::ops::Range<usize>| {
        let d: Audio = a[r.clone()]
            .iter()
            .zip(&b[r])
            .map(|(a, b)| [a[0] - b[0]; 2])
            .collect();
        rms(&d)
    };
    assert!(gap(0..200) > 0.02 && gap(2_400..4_800) < 1e-4);
}

fn layered() -> (Patch, Vec<Vec<f32>>) {
    // Six constant recordings, told apart by their level.
    let waves = (1..=6).map(|i| vec![i as f32 / 10.; 9_600]).collect();
    let mut p = plain(Kind::Sampler);
    let zone = |i: u16, keys: (u8, u8), loud: (u8, u8), turn: u8| {
        let mut z = Zone::new(format!("{i}"), i, 4_800, 60);
        (z.low, z.high, z.soft, z.loud, z.turn) = (keys.0, keys.1, loud.0, loud.1, turn);
        z.repeat = Some((1_000, 4_000));
        z
    };
    p.zones = vec![
        zone(0, (0, 59), (1, 127), 0),
        zone(1, (60, 71), (1, 63), 0),
        zone(2, (60, 71), (64, 127), 0),
        zone(3, (72, 127), (1, 127), 1),
        zone(4, (72, 127), (1, 127), 2),
        zone(5, (72, 127), (1, 127), 3),
    ];
    (p, waves)
}

#[test]
fn sampler_picks_zones_by_key_velocity_and_turn() {
    let (p, waves) = layered();
    let heard = |events: &[Event]| -> Vec<i32> {
        let n = events.last().unwrap().at as usize + 4_800;
        let x = live(program(&p, &waves), events, n, 64);
        let at = |e: &Event| (x[e.at as usize + 2_000][0] * 10.).round() as i32;
        events
            .iter()
            .filter(|e| e.act != Act::Off)
            .map(at)
            .collect()
    };
    for (key, velocity, want) in [
        (0, 100, 1),
        (59, 1, 1),
        (60, 1, 2),
        (71, 63, 2),
        (60, 64, 3),
        (71, 127, 3),
    ] {
        assert_eq!(
            heard(&[on(0, 1, key, velocity)]),
            [want],
            "{key} {velocity}"
        );
    }
    let mut turns = vec![];
    for i in 0..5 {
        turns.push(on(i * 12_000, i, 80, 90));
        turns.push(off(i * 12_000 + 3_000, i));
    }
    assert_eq!(heard(&turns), [4, 5, 6, 4, 5]);
    // Each key counts for itself.
    turns.insert(2, on(6_000, 9, 90, 90));
    turns.insert(3, off(9_000, 9));
    assert_eq!(heard(&turns), [4, 4, 5, 6, 4, 5]);
}

#[test]
fn sampler_plays_exactly_at_the_root_and_cleanly_elsewhere() {
    let mut noise = dsp::Noise::new(1);
    let source: Vec<f32> = (0..20_000).map(|_| noise.white() * 0.5).collect();
    let mut p = plain(Kind::Sampler).with(&[("amp_env.velocity", 0.)]);
    p.zones = vec![Zone::new("x".into(), 0, 10_000, 60)];
    let x = live(
        program(&p, std::slice::from_ref(&source)),
        &[on(0, 1, 60, 1)],
        12_000,
        256,
    );
    for i in 100..9_900 {
        assert!((x[i][0] - source[i * 2]).abs() < 1e-5, "{i}");
        assert!((x[i][1] - source[i * 2 + 1]).abs() < 1e-5);
    }
    assert_eq!(peak(&x[11_300..]), 0.);
    // A sine stays a sine at other speeds, up and down.
    let sine: Vec<f32> = (0..200_000)
        .flat_map(|i| [(TAU * 1_000. * i as f64 / RATE as f64).sin() as f32 * 0.8; 2])
        .collect();
    p.zones = vec![Zone::new("x".into(), 0, 200_000, 60)];
    for f in [271., 719., 1_301., 1_999., 3_803.] {
        let e = exactly(f / 1_000. * hertz(60.));
        let x = live(program(&p, std::slice::from_ref(&sine)), &[e], 60_000, 256);
        let clean = strays(&left(&x[1_000..49_000]), f);
        assert!(clean < -65., "{f} Hz: {clean} dB");
    }
    // What would land above half the rate is taken out before it folds.
    let high: Vec<f32> = (0..200_000)
        .flat_map(|i| [(TAU * 15_000. * i as f64 / RATE as f64).sin() as f32; 2])
        .collect();
    for key in [72, 79, 90] {
        let x = live(
            program(&p, std::slice::from_ref(&high)),
            &[on(0, 1, key, 127)],
            30_000,
            256,
        );
        assert!(decibels(rms(&x[1_000..20_000])) < -50., "key {key}");
    }
}

#[test]
fn loops_come_around_without_a_step() {
    // Frequency and loop length do not match, so a bare loop would click.
    let source = recording(48_000);
    let mut p = plain(Kind::Sampler).with(&[("amp_env.release", 200.)]);
    let mut z = Zone::new("x".into(), 0, 48_000, 57);
    z.repeat = Some((20_000, 31_147));
    let run = |z: &Zone, p: &mut Patch, key: u8| {
        p.zones = vec![z.clone()];
        let events = [on(0, 1, key, 127), off(100_000, 1)];
        live(
            program(p, std::slice::from_ref(&source)),
            &events,
            120_000,
            256,
        )
    };
    // Second differences show a corner that a slow sine cannot have.
    let corner = |x: &[[f32; 2]]| {
        x.windows(3)
            .map(|w| (w[2][0] - 2. * w[1][0] + w[0][0]).abs())
            .fold(0., f32::max)
    };
    let bare = corner(&run(&z, &mut p, 57)[100..99_000]);
    z.fade = 4_000;
    for key in [50, 57, 63] {
        let x = run(&z, &mut p, key);
        let smooth = corner(&x[100..99_000]);
        assert!(
            smooth < 0.0012 && bare > 0.01,
            "key {key}: {smooth}, bare {bare}"
        );
        // It goes on as long as the key, and through the release.
        assert!(peak(&x[95_000..99_000]) > 0.2 && peak(&x[103_000..104_000]) > 0.01);
        assert_eq!(peak(&x[109_700..]), 0.);
    }
    // One-shots ignore the key. Others stop with it.
    z = Zone::new("x".into(), 0, 48_000, 57);
    let mut short = |once: bool, p: &mut Patch| {
        z.once = once;
        p.zones = vec![z.clone()];
        let events = [on(0, 1, 57, 127), off(4_800, 1)];
        let x = live(
            program(p, std::slice::from_ref(&source)),
            &events,
            60_000,
            256,
        );
        (peak(&x[40_000..46_000]), peak(&x[54_000..]))
    };
    let mut q = p.clone();
    assert!(short(true, &mut q).0 > 0.3 && short(false, &mut q).0 == 0.);
    assert_eq!(short(true, &mut q).1, 0.);
    // The start offset moves into the recording.
    let ramp: Vec<f32> = (0..48_000).flat_map(|i| [i as f32 / 48_000.; 2]).collect();
    q.zones[0].once = false;
    q.set("play.start", 50.);
    let x = live(program(&q, &[ramp]), &[on(0, 1, 57, 127)], 2_000, 256);
    assert!((x[1_000][0] - 0.52).abs() < 0.01);
}

#[test]
fn file_names_lay_out_a_keyboard() {
    use zones::{label, map};
    for (name, note, velocity, turn) in [
        ("Piano C3", Some(48), None, None),
        ("piano_f#4_v90", Some(66), Some(90), None),
        ("Strings-Bb2-rr3", Some(46), None, Some(3)),
        ("Bass A-1", Some(9), None, None),
        ("harp.Eb5.mf", Some(75), Some(79), None),
        ("Vox_Ds4_vel_40_RR2", Some(63), Some(40), Some(2)),
    ] {
        let l = label(name);
        assert_eq!(
            (l.note, l.velocity, l.turn),
            (note, velocity, turn),
            "{name}"
        );
    }
    let files = |names: &[&str]| -> Vec<(String, u64)> {
        names.iter().map(|n| (n.to_string(), 100)).collect()
    };
    // Keys go to the nearest root, layers split velocities, repeats take turns.
    let z = map(&files(&[
        "P C3 v40",
        "P C3 v100",
        "P C4 v40",
        "P C4 v100",
        "P C5 rr1",
        "P C5 rr2",
    ]));
    assert_eq!((z[0].low, z[0].high, z[0].root), (0, 54, 48));
    assert_eq!((z[2].low, z[2].high), (55, 66));
    assert_eq!((z[4].low, z[4].high), (67, 127));
    assert_eq!(
        (z[0].soft, z[0].loud, z[1].soft, z[1].loud),
        (1, 40, 41, 127)
    );
    assert_eq!((z[4].turn, z[5].turn, z[0].turn), (1, 2, 0));
    // Counted layers share the range evenly.
    let z = map(&files(&["E2 v1", "E2 v2", "E2 v3", "E2 v4"]));
    assert_eq!(
        z.iter().map(|z| z.loud).collect::<Vec<_>>(),
        [31, 63, 95, 127]
    );
    // Numbers are keys when there are no names, and not when all agree.
    let z = map(&files(&["Tine 48", "Tine 60", "Tine 72"]));
    assert_eq!((z[1].root, z[1].low, z[1].high), (60, 55, 66));
    let z = map(&files(&["Kick 808", "Snare", "Hat"]));
    assert_eq!(
        z.iter().map(|z| (z.low, z.high)).collect::<Vec<_>>(),
        [(36, 36), (37, 37), (38, 38)]
    );
    // Together the zones cover every key, whatever the names.
    let z = map(&files(&["x A1", "x D3", "x G#6"]));
    assert!((0..128).all(|k| z.iter().filter(|z| z.holds(k, 64)).count() == 1));
    assert!(z.iter().all(Zone::valid));
}

#[test]
fn pads_choke_within_their_group_only() {
    let mut p = factory(Kind::Drums).remove(0);
    let hats = |p: &Patch, closed: u8| {
        let events = [on(0, 1, 46, 110), on(9_600, 2, closed, 110)];
        play(p, &events, 24_000)
    };
    // The closed hat (42) and pedal (44) cut the open one. A clap does not.
    let ring = |x: &Audio| rms(&x[13_700..16_000]);
    let open = ring(&play(&p, &[on(0, 1, 46, 110)], 24_000));
    assert!(open > 0.002);
    for key in [42, 44] {
        assert!(ring(&hats(&p, key)) < open / 20., "{key}");
    }
    assert!(ring(&hats(&p, 37)) > open / 1.5);
    p.set("pad07.choke", 0.);
    assert!(ring(&hats(&p, 42)) > open / 1.5);
    // A choked sound fades instead of clicking.
    let x = play(&p, &[on(0, 1, 46, 110), on(4_800, 2, 44, 1)], 6_000);
    assert!(rms(&x[4_800..4_860]) > 0.001);
}

#[test]
fn every_drum_sounds_different_and_ends() {
    let mut last = vec![];
    for engine in 2..ENGINES.len() {
        let mut p = Patch::new(Kind::Drums);
        p.set("pad05.engine", engine as f32);
        p.set("pad05.decay", 300.);
        let x = play(&p, &[on(0, 1, 40, 120)], 96_000);
        let name = ENGINES[engine];
        assert!(rms(&x[..4_800]) > 0.03, "{name} {}", rms(&x[..4_800]));
        assert!(peak(&x) < 1.6, "{name} {}", peak(&x));
        assert_eq!(peak(&x[60_000..]), 0., "{name}");
        assert!(last != x[..4_800], "{name}");
        last = x[..4_800].to_vec();
        // Every knob with a name does something.
        for (i, knob) in KNOBS[engine].iter().enumerate().filter(|k| *k.1 != "-") {
            let mut q = p.clone();
            let id = format!("pad05.{}", ["a", "b", "c", "d"][i]);
            q.set(&id, if p.get(&id) == Some(0.) { 90. } else { 0. });
            let y = play(&q, &[on(0, 1, 40, 120)], 24_000);
            assert!(y != x[..24_000], "{name} {knob}");
        }
        // Soft hits are softer. Tuning up makes most of them higher.
        let soft = play(&p, &[on(0, 1, 40, 20)], 9_600);
        assert!(rms(&soft) < rms(&x[..9_600]) * 0.6, "{name}");
    }
    // Keys outside the pads, and empty pads, do nothing.
    let p = factory(Kind::Drums).remove(0);
    for key in [0, 35, 60, 99, 127] {
        assert_eq!(peak(&play(&p, &[on(0, 1, key, 127)], 2_000)), 0.);
    }
}

#[test]
fn pads_play_samples_at_their_pitch() {
    let mut p = Patch::new(Kind::Drums);
    p.pad_mut(3).sample = Some(0);
    for (id, x) in [
        ("engine", 1.),
        ("decay", 10_000.),
        ("a", 100.),
        ("b", 0.),
        ("velocity", 0.),
    ] {
        p.set(&format!("pad04.{id}"), x);
    }
    let source = recording(24_000);
    let hit = |p: &Patch| {
        live(
            program(p, std::slice::from_ref(&source)),
            &[on(0, 1, 39, 5)],
            48_000,
            256,
        )
    };
    let x = hit(&p);
    assert!((100..20_000).all(|i| (x[i][0] - source[i * 2]).abs() < 1e-5));
    assert_eq!(peak(&x[28_000..]), 0.);
    p.set("pad04.tune", 12.);
    assert!(detuning(&left(&hit(&p)[500..11_000]), 440.).abs() < 1.);
    p.set("pad04.tune", 0.);
    p.set("pad04.decay", 100.);
    assert_eq!(peak(&hit(&p)[6_000..]), 0.);
    // A patch that names a missing sample is refused.
    assert!(Program::new(&p, vec![], 0, 120).is_err());
}

#[test]
fn notes_follow_their_expression() {
    let p = plain(Kind::Polysynth).with(&[("osc1.shape", 0.), ("touch.timbre_cutoff", 0.)]);
    let with = |p: &Patch, lane: Lane, from: f32, to: f32, frames: u32| {
        let mut curves = still();
        curves[lane as usize] = Curve {
            from,
            to,
            frames,
            path: None,
        };
        let act = Act::On {
            key: 69,
            velocity: 100,
            time: 0,
            curves,
            carry: Default::default(),
        };
        play(p, &[event(0, 1, act)], 60_000)
    };
    let rest = play(&p, &[on(0, 1, 69, 100)], 60_000);
    let late = |x: &Audio| x[48_000..].to_vec();
    // Pitch slides up a fifth and stays.
    let x = with(&p, Lane::Pitch, 0., 7., 24_000);
    assert!(detuning(&left(&late(&x)), hertz(76.)).abs() < 0.5);
    // Gain ends at half.
    let x = with(&p, Lane::Gain, 1., 0.5, 24_000);
    assert!((rms(&late(&x)) / rms(&late(&rest)) - 0.5).abs() < 0.01);
    assert!((rms(&x[11_000..13_000]) / rms(&rest[11_000..13_000]) - 0.75).abs() < 0.01);
    // Pan leaves one side.
    let x = with(&p, Lane::Pan, 0., 1., 24_000);
    assert!(late(&x).iter().all(|y| y[0].abs() < 1e-6));
    assert!((peak(&late(&x)) - peak(&late(&rest))).abs() < 1e-3);
    // Pressure and timbre open the filter.
    let dark = plain(Kind::Polysynth).with(&[
        ("filter.cutoff", 300.),
        ("touch.pressure_cutoff", 3.),
        ("touch.timbre_cutoff", 3.),
    ]);
    let quiet = rms(&late(&play(&dark, &[on(0, 1, 69, 100)], 60_000)));
    for lane in [Lane::Pressure, Lane::Timbre] {
        let x = with(&dark, lane, 0., 1., 24_000);
        assert!(rms(&late(&x)) > quiet * 1.8, "{lane:?}");
        assert!(
            (rms(&x[..1_000]) / rms(&play(&dark, &[on(0, 1, 69, 100)], 1_000)) - 1.).abs() < 0.2
        );
    }
    // The same while it sounds: one note bends, and a wheel moves them all.
    let shape = Act::Shape(
        Lane::Pitch,
        Curve {
            from: 0.,
            to: -12.,
            frames: 2_400,
            path: None,
        },
    );
    let events = [
        on(0, 1, 69, 100),
        on(0, 2, 81, 100),
        event(12_000, 1, shape),
    ];
    let x = left(&late(&play(&p, &events, 60_000)));
    assert!(tone(&x, 220., true).0 > 0.1 && tone(&x, 880., true).0 > 0.1);
    let wheel = event(12_000, 0, Act::Channel(Lane::Pitch, 1.));
    let x = left(&late(&play(&p, &[on(0, 1, 69, 100), wheel], 60_000)));
    assert!(
        detuning(&x, hertz(71.)).abs() < 0.5,
        "two semitones by default"
    );
}

/// A busy part with every kind of event.
fn busy(kind: Kind) -> Vec<Event> {
    let mut out = vec![];
    for i in 0..60u64 {
        let key = if kind == Kind::Drums {
            36 + (i * 7 % 16) as u8
        } else {
            40 + (i * 7 % 36) as u8
        };
        let mut e = on(i * 1_511, i, key, 30 + (i * 37 % 97) as u8);
        if let Act::On { curves, .. } = &mut e.act {
            curves[0].to = (i % 3) as f32;
            curves[0].frames = 3_000;
            curves[4] = Curve::flat((i % 5) as f32 / 4. - 0.5);
        }
        out.push(e);
        out.push(off(i * 1_511 + 900 + i * 53, i));
    }
    out.sort_by_key(Event::order);
    out
}

#[test]
fn the_same_events_sound_the_same_live_and_rendered() -> Result<()> {
    let source = [recording(30_000), recording(9_000)];
    for kind in Kind::ALL {
        for mut p in factory(kind) {
            let waves: &[Vec<f32>] = if kind == Kind::Sampler {
                p.zones = zones::map(&[("a C3".into(), 30_000), ("a C5".into(), 9_000)]);
                p.zones[0].repeat = Some((9_000, 21_000));
                p.zones[0].fade = 2_000;
                &source
            } else {
                &[]
            };
            let events = busy(kind);
            let len = 100_000;
            // Whatever the block size, down to single frames.
            let small = live(program(&p, waves), &events, len, 37);
            let large = live(program(&p, waves), &events, len, 1_024);
            assert!(small == large, "{} blocks", p.name);
            assert!(
                peak(&small) < 4. && rms(&small) > 0.001,
                "{} {}",
                p.name,
                rms(&small)
            );
            // Rendered on many threads, all at once and from the middle.
            let program = program(&p, waves);
            let score = Score::new(&program, &events, len as u64);
            let render = |from: u64, to: u64| -> Result<Audio> {
                let mut out = vec![];
                score.render(&program, (from, to), |x| {
                    out.extend_from_slice(x);
                    Ok(())
                })?;
                Ok(out)
            };
            let whole = render(0, len as u64)?;
            assert_eq!(whole.len(), len);
            assert!(
                whole[..len - 480] == small[..len - 480],
                "{} rendered",
                p.name
            );
            assert_eq!(whole[len - 1], [0.; 2]);
            assert!(
                render(40_960, 81_920)? == whole[40_960..81_920],
                "{}",
                p.name
            );
        }
    }
    Ok(())
}

#[test]
fn an_edit_changes_a_known_stretch() {
    let p = program(&factory(Kind::Polysynth)[3], &[]);
    let events = busy(Kind::Polysynth);
    let a = Score::new(&p, &events, 100_000);
    assert_eq!(a.change(&Score::new(&p, &events, 100_000)), None);
    let mut moved = events.clone();
    let i = moved.iter().position(|e| e.at == 1_511 * 30).unwrap();
    if let Act::On { key, .. } = &mut moved[i].act {
        *key += 1;
    }
    let b = Score::new(&p, &moved, 100_000);
    let (from, to) = a.change(&b).unwrap();
    assert_eq!(from, 1_511 * 30);
    assert!(to < 1_511 * 30 + 20_000);
    assert!(a.work() > 0 && a.voices() == 60);
}

#[test]
fn a_seek_into_a_long_note_lands_in_the_same_place() {
    // Eleven seconds in, played out in full.
    let p = Patch::new(Kind::Polysynth).with(&[("amp_env.sustain", 60.)]);
    let all = play(&p, &[on(0, 1, 50, 100)], 560_000);
    let mut host = Host::new(program(&p, &[]));
    host.chase(&[on(0, 1, 50, 100)], 528_000);
    let mut out = vec![[0f32; 2]; 32_000];
    host.render(&mut out, None);
    assert!(out[..] == all[528_000..]);
    // An hour in. Phases are free, but level and colour are right.
    let start = std::time::Instant::now();
    let mut host = Host::new(program(&p, &[]));
    host.chase(&[on(0, 1, 50, 100)], RATE as u64 * 3_600);
    out.fill([0.; 2]);
    host.render(&mut out, None);
    assert!((decibels(rms(&out) / rms(&all[528_000..]))).abs() < 0.5);
    assert!(start.elapsed().as_secs() < 5);
}

#[test]
fn settings_can_turn_while_voices_play() {
    for kind in Kind::ALL {
        let p = factory(kind).remove(0);
        if kind == Kind::Sampler {
            continue;
        }
        let mut host = Host::new(program(&p, &[]));
        host.event(&on(0, 1, 46, 100));
        let mut out = [[0f32; 2]; 64];
        for i in 0..kind.layout().len().min(120) {
            let param = kind.layout().param(i);
            for value in [param.min, param.max, p.at(i)] {
                host.program.set(i, value);
                host.render(&mut out, None);
                assert!(peak(&out).is_finite(), "{}", kind.layout().id(i));
            }
        }
        // New settings take over the voices of the old ones.
        let mut host = Host::new(program(&p, &[]));
        host.event(&on(0, 1, 46, 100));
        host.render(&mut out, None);
        assert!(host.swap(&mut Host::new(program(&p, &[]))) && host.sounding() == 1);
        let mut other = Host::new(program(&Patch::new(Kind::Sampler), &[]));
        assert!(!host.swap(&mut other) && host.sounding() == 0);
    }
}

#[test]
fn the_classic_kit_preset_is_the_old_kit() -> Result<()> {
    use crate::session::{sequence_track, Instrument, Note, Voice};
    let mut seq = Sequence::new(120, 2);
    seq.instrument = Instrument::Drums;
    seq.notes = (0..40)
        .map(|i| Note {
            tick: i * 90,
            key: 35 + (i * 7 % 25) as u8,
            len: 60,
            velocity: 30 + i as u8 * 2,
            expression: Default::default(),
            ops: Default::default(),
        })
        .collect();
    let old = sequence_track("Old".into(), seq.clone(), Voice::Sine, 0, &[])?;
    let old = session::sequence::read_frames(&old.media.path, 0, old.media.frames)?;
    let kit = factory(Kind::Drums).pop().unwrap();
    assert_eq!(kit.name, "Classic kit");
    let mut events: Vec<_> = seq
        .notes
        .iter()
        .map(|n| on(n.tick as u64 * 50, n.tick as u64, n.key, n.velocity))
        .collect();
    events.sort_by_key(Event::order);
    let new = play(&kit, &events, old.len() / 2);
    for (i, (a, b)) in old
        .chunks(2)
        .zip(&new)
        .enumerate()
        .take(old.len() / 2 - 480)
    {
        assert!((a[0] - b[0]).abs() < 2e-6, "{i}: {} was {}", b[0], a[0]);
    }
    Ok(())
}

/// Processor time this thread has used, which other work does not change.
pub(super) fn busy_seconds() -> f64 {
    #[repr(C)]
    struct Time {
        seconds: i64,
        nanoseconds: i64,
    }
    extern "C" {
        fn clock_gettime(clock: i32, time: *mut Time) -> i32;
    }
    const THREAD: i32 = 3;
    let mut t = Time {
        seconds: 0,
        nanoseconds: 0,
    };
    // SAFETY: writes one value of the C layout for 64-bit Linux.
    assert_eq!(unsafe { clock_gettime(THREAD, &mut t) }, 0);
    t.seconds as f64 + t.nanoseconds as f64 / 1e9
}

/// Sixty-four voices on a single processor core. Optimized builds must beat
/// the stated multiples of realtime, which are about half of what a desktop
/// from 2020 reaches.
#[test]
fn sixty_four_voices_render_faster_than_they_play() {
    for (kind, setting, times) in [
        (
            Kind::Polysynth,
            &[("unison.voices", 1.), ("osc2.level", 50.)][..],
            4.,
        ),
        (
            Kind::Polysynth,
            &[("unison.voices", 4.), ("osc2.level", 50.)],
            2.,
        ),
        (Kind::Wavetable, &[], 4.),
        (Kind::Fm, &[], 3.),
        (Kind::Fm, &[("to2.from3", 20.), ("to3.from4", 20.)], 2.),
        (Kind::Phase, &[], 2.),
        (
            Kind::Phase,
            &[("op2.out", 50.), ("op3.out", 50.), ("op4.out", 50.)],
            1.3,
        ),
        (Kind::Organ, &[("keys.count", 64.)], 4.),
    ] {
        let mut p = Patch::new(kind).with(setting);
        p.set("voice.count", 64.);
        let events: Vec<_> = (0..64).map(|i| on(0, i, 30 + i as u8, 100)).collect();
        let mut best = 0f64;
        for _ in 0..4 {
            let p = program(&p, &[]);
            let start = busy_seconds();
            let x = live(p, &events, RATE as usize, 256);
            assert!(peak(&x).is_finite());
            best = best.max(1. / (busy_seconds() - start));
        }
        println!("{kind:?} {setting:?}: 64 voices at {best:.1} times realtime");
        if !cfg!(debug_assertions) {
            assert!(best > times, "{kind:?}: only {best:.1} times realtime");
        }
    }
}
