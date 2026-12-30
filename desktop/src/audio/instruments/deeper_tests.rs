// SPDX-License-Identifier: GPL-3.0-or-later
//! Measurements of what the two synths with a pair of oscillators do with it,
//! and of their second filter, third envelope and bent times.
use super::{voices::still, *};
use std::f64::consts::TAU;

type Audio = Vec<[f32; 2]>;
const KEY: u8 = 57;
/// Of that key, and of one a fifth above it.
const LOW: f64 = 220.;
const FIFTH: f64 = 329.627_556_9;

fn event(at: u64, act: Act) -> Event {
    Event {
        at,
        act,
        channel: 0,
        tag: 0,
        id: 1,
    }
}
fn struck(key: u8, velocity: u8) -> Event {
    event(
        0,
        Act::On {
            key,
            velocity,
            time: 0,
            curves: still(),
            carry: Default::default(),
        },
    )
}
/// Two sines at full level that nothing else changes.
fn bare(more: &[(&str, f32)]) -> Patch {
    let base = [
        ("osc1.shape", 0.),
        ("osc1.level", 100.),
        ("osc2.shape", 0.),
        ("osc2.level", 100.),
        ("filter.cutoff", 20_000.),
        ("filter.resonance", 0.),
        ("filter.track", 0.),
        ("filter.envelope", 0.),
        ("amp_env.attack", 0.),
        ("amp_env.sustain", 100.),
        ("amp_env.velocity", 0.),
        ("filter_env.velocity", 0.),
        ("out.level", 0.),
    ];
    Patch::new(Kind::Polysynth).with(&base).with(more)
}
fn play_as(p: &Patch, key: u8, velocity: u8, frames: usize, up: Option<u64>) -> Audio {
    let mut host = Host::new(Program::new(p, vec![], 7, 120).unwrap());
    let mut out = vec![[0f32; 2]; frames];
    host.event(&struck(key, velocity));
    let cut = up.map_or(frames, |x| (x as usize).min(frames));
    host.render(&mut out[..cut], None);
    if cut < frames {
        host.event(&event(cut as u64, Act::Off));
        host.render(&mut out[cut..], None);
    }
    out
}
fn play(p: &Patch) -> Audio {
    play_as(p, KEY, 127, 48_000, None)
}
/// How loud one frequency is, from the second half on.
fn tone(x: &[[f32; 2]], hertz: f64) -> f64 {
    let x = &x[x.len() / 2..];
    let n = x.len() as f64;
    let (mut re, mut im, mut all) = (0., 0., 0.);
    for (i, y) in x.iter().enumerate() {
        let w = 0.5 - 0.5 * (TAU * i as f64 / n).cos();
        let (s, c) = (TAU * hertz * i as f64 / RATE as f64).sin_cos();
        let y = y[0] as f64 * w;
        (re, im, all) = (re + y * c, im - y * s, all + w);
    }
    2. * re.hypot(im) / all
}
fn rms(x: &[[f32; 2]]) -> f64 {
    let sum: f64 = x.iter().flatten().map(|v| (*v as f64).powi(2)).sum();
    (sum / (x.len().max(1) * 2) as f64).sqrt()
}
fn db(x: f64) -> f64 {
    20. * x.max(1e-12).log10()
}
/// What a sine at full level comes to.
fn whole() -> f64 {
    tone(&play(&bare(&[("osc2.level", 0.)])), LOW) * 2.
}
#[track_caller]
fn near(got: f64, want: f64, by: f64, what: &str) {
    assert!((got - want).abs() < by, "{what}: {got} is not {want}");
}
fn way(how: usize, more: &[(&str, f32)]) -> Audio {
    let base = [("pair.how", how as f32), ("pair.balance", 100.)];
    play(&bare(&base).with(more))
}

#[test]
fn ring_and_level_give_the_sum_and_the_difference() {
    let unit = whole();
    let fifth = [("osc2.tune", 7.)];
    let ring = way(1, &fifth);
    for hertz in [FIFTH - LOW, FIFTH + LOW] {
        near(tone(&ring, hertz) / unit, 0.25, 0.003, "ring");
    }
    for hertz in [LOW, FIFTH] {
        assert!(db(tone(&ring, hertz) / unit) < -80., "ring lets {hertz} by");
    }
    // The same at half its depth: the loudness of the first swings by it.
    let level = way(4, &fifth);
    near(tone(&level, LOW) / unit, 0.25, 0.003, "carrier");
    for hertz in [FIFTH - LOW, FIFTH + LOW] {
        near(tone(&level, hertz) / unit, 0.125, 0.002, "side");
    }
    assert!(db(tone(&level, FIFTH) / unit) < -80.);
}

/// Strengths of the lines around a bent sine, by their series.
fn bessel(n: i32, x: f64) -> f64 {
    let steps = 20_000;
    let at = |i: usize| {
        let t = (i as f64 + 0.5) / steps as f64 * TAU / 2.;
        (n as f64 * t - x * t.sin()).cos()
    };
    (0..steps).map(at).sum::<f64>() / steps as f64
}
#[test]
fn frequency_modulation_has_the_lines_it_should() {
    let unit = whole();
    let out = way(3, &[("osc2.tune", 7.), ("osc2.level", 50.)]);
    // At half level the first is bent by as much as its own frequency.
    let index = LOW / FIFTH;
    for (n, hertz) in [
        (0, LOW),
        (1, LOW + FIFTH),
        (1, FIFTH - LOW),
        (2, LOW + 2. * FIFTH),
        (2, 2. * FIFTH - LOW),
    ] {
        let want = bessel(n, index).abs() * 0.5;
        near(tone(&out, hertz) / unit, want, 0.004, "line");
    }
}

/// Strength of a harmonic of a wave, worked out from its formula.
fn harmonic(wave: impl Fn(f64) -> f64, n: usize) -> f64 {
    let steps = 1 << 14;
    let (mut re, mut im) = (0., 0.);
    for i in 0..steps {
        let t = (i as f64 + 0.5) / steps as f64 * TAU;
        re += wave(t) * (n as f64 * t).cos();
        im += wave(t) * (n as f64 * t).sin();
    }
    2. * f64::hypot(re, im) / steps as f64
}
#[test]
fn lower_higher_and_sign_are_what_a_direct_sum_says() {
    let unit = whole();
    let octave = [("osc2.tune", 12.)];
    let (x, y) = (|t: f64| t.sin() * 0.5, |t: f64| (2. * t).sin() * 0.5);
    let lower = |t: f64| x(t).min(y(t));
    let higher = |t: f64| x(t).max(y(t));
    let flip = |t: f64| x(t) * y(t).signum();
    let all: [(usize, &dyn Fn(f64) -> f64); 3] = [(5, &lower), (6, &higher), (7, &flip)];
    for (how, wave) in all {
        let out = way(how, &octave);
        for n in 1..=12 {
            let (got, want) = (tone(&out, LOW * n as f64) / unit, harmonic(wave, n));
            // A sign turns within a step of the finer grid.
            near(got, want, 0.006, &format!("{:?} {n}", deeper::HOW[how]));
        }
        let still = out[24_000..].iter().map(|y| y[0] as f64).sum::<f64>() / 24_000.;
        assert!(still.abs() < 2e-3, "{how} leaves {still} standing");
    }
}

#[test]
fn sync_by_the_pair_is_the_older_switch() {
    for shape in [100., 200., 260.] {
        let more = [
            ("osc2.tune", 9.5),
            ("osc1.shape", 200.),
            ("osc2.shape", shape),
        ];
        let old = play(&bare(&more).with(&[("mix.sync", 1.)]));
        let new = play(&bare(&more).with(&[("pair.how", 2.)]));
        assert!(old == new, "{shape}");
        assert!(old != play(&bare(&more)));
    }
}

/// In the middle both sides are as loud as they are set, and each end has one
/// of them alone, whatever the second one does.
#[test]
fn the_balance_means_the_same_for_every_combination() {
    let more = [("osc2.tune", 7.), ("osc1.shape", 150.)];
    let first = play(&bare(&more).with(&[("osc2.level", 0.)]));
    let apart = |a: &Audio, b: &Audio| {
        let d = a.iter().zip(b).map(|(a, b)| [a[0] - b[0], a[1] - b[1]]);
        db(rms(&d.collect::<Audio>()) / rms(&first))
    };
    for how in 0..deeper::HOW.len() {
        let at = |balance: f32| {
            let set = [("pair.how", how as f32), ("pair.balance", balance)];
            play(&bare(&more).with(&set))
        };
        let [left, half, middle, more, right] = [-100., -50., 0., 50., 100.].map(at);
        // The finer grid has a delay, which only the loudness does not show.
        near(db(rms(&left) / rms(&first)), 0., 0.1, deeper::HOW[how]);
        let sum: Audio = left
            .iter()
            .zip(&right)
            .map(|(a, b)| [a[0] + b[0], a[1] + b[1]])
            .collect();
        assert!(
            apart(&middle, &sum) < -90.,
            "{how}: {}",
            apart(&middle, &sum)
        );
        let mix = |a: f32, b: f32| -> Audio {
            let pairs = left.iter().zip(&right);
            pairs
                .map(|(x, y)| [0, 1].map(|c| x[c] * a + y[c] * b))
                .collect()
        };
        assert!(apart(&half, &mix(1., 0.5)) < -90., "{how}");
        assert!(apart(&more, &mix(0.5, 1.)) < -90., "{how}");
    }
}

/// Lines that no combination of the two frequencies explains.
#[test]
fn combinations_stay_clean_on_high_keys() {
    let mut worst = [0f64; 8];
    for how in [1, 3, 4, 5, 6, 7] {
        // 2093 and 3136 Hz. Everything they make is a multiple of their
        // difference, but for what folds back.
        let set = [
            ("osc2.tune", 7.),
            ("pair.how", how as f32),
            ("osc2.level", 60.),
        ];
        let p = bare(&set).with(&[("pair.balance", 100.)]);
        let out = play_as(&p, 96, 127, 48_000, None);
        let (a, b) = (2_093.004_522, 3_135.963_488);
        let mut real = vec![];
        for i in -40i32..=40 {
            for j in -40i32..=40 {
                let f = (i as f64 * a + j as f64 * b).abs();
                if f < 24_000. {
                    real.push(f);
                }
            }
        }
        let mut hertz = 100.;
        let mut sum = 0f64;
        while hertz < 16_000. {
            if real.iter().all(|f| (f - hertz).abs() > 25.) {
                sum = sum.max(tone(&out, hertz));
            }
            hertz += 7.;
        }
        worst[how] = db(sum / rms(&out[24_000..]));
    }
    println!("aliases of combinations: {worst:.0?} dB");
    assert!(worst.iter().all(|x| *x == 0. || *x < -48.), "{worst:?}");
}

#[test]
fn the_second_oscillator_has_a_unison_of_its_own() {
    let base = bare(&[("osc1.level", 0.), ("osc2.tune", 7.)]);
    let set = [
        ("pair.voices", 3.),
        ("pair.detune", 30.),
        ("pair.spread", 0.),
    ];
    let out = play_as(&base.clone().with(&set), KEY, 127, 96_000, None);
    let unit = whole();
    for cents in [-30., 0., 30.] {
        let hertz = FIFTH * (cents / 1200f64).exp2();
        near(tone(&out, hertz) / unit, 0.5 / 3f64.sqrt(), 0.01, "line");
    }
    // With the numbers of the first it is the same as following it.
    let both = [("unison.voices", 5.), ("unison.detune", 12.)];
    let own = [
        ("pair.voices", 5.),
        ("pair.detune", 12.),
        ("pair.spread", 60.),
    ];
    let p = bare(&both);
    assert_eq!(play(&p).len(), 48_000);
    let far = |a: Audio, b: Audio| {
        let all = a.iter().flatten().zip(b.iter().flatten());
        all.fold(0f32, |m, (a, b)| m.max((a - b).abs()))
    };
    assert!(far(play(&p), play(&p.clone().with(&own))) < 1e-5);
}

#[test]
fn both_filters_stand_in_a_row_or_side_by_side_or_apart() {
    let unit = whole();
    let cut = |x: &Audio, hertz: f64| db(tone(x, hertz) / (unit * 0.5));
    let base = |way: f32| {
        // Low 12 at the first frequency, and a high pass far above both.
        bare(&[
            ("osc2.tune", 12.),
            ("filter.mode", 0.),
            ("filter.cutoff", 220.),
            ("filter2.mode", 4.),
            ("filter2.cutoff", 440.),
            ("filter2.resonance", 0.),
            ("filter2.track", 0.),
            ("paths.way", way),
        ])
    };
    let one = play(&base(0.).with(&[("filter2.mode", 0.)]));
    let row = play(&base(0.));
    let beside = play(&base(1.));
    let each = play(&base(2.));
    // The high pass alone.
    let two = play(&base(1.).with(&[("paths.across", 100.)]));
    for hertz in [LOW, 2. * LOW] {
        let want = cut(&one, hertz) + cut(&two, hertz);
        near(cut(&row, hertz), want, 0.1, "in a row");
    }
    let sum: Audio = one
        .iter()
        .zip(&two)
        .map(|(a, b)| [a[0] + b[0], a[1] + b[1]])
        .collect();
    let gap = beside
        .iter()
        .zip(&sum)
        .fold(0f32, |m, (a, b)| m.max((a[0] - b[0]).abs()));
    assert!(gap < 1e-5, "{gap}");
    near(
        cut(&each, LOW),
        cut(&one, LOW),
        0.05,
        "first through the first",
    );
    near(
        cut(&each, 2. * LOW),
        cut(&two, 2. * LOW),
        0.05,
        "second through the second",
    );
}

#[test]
fn envelopes_bend_and_a_third_one_moves_things() {
    // Loudness at a moment, over one turn of the wave.
    let at = |x: &Audio, ms: usize| rms(&x[ms * 48 - 109..ms * 48 + 109]);
    let long = [
        ("osc2.level", 0.),
        ("amp_env.attack", 200.),
        ("amp_env.release", 200.),
    ];
    let heard = |rise: f32, fall: f32| {
        let p = bare(&long).with(&[("curves.amp_rise", rise), ("curves.amp_fall", fall)]);
        let x = play_as(&p, KEY, 127, 48_000, Some(24_000));
        let top = at(&x, 400);
        (at(&x, 100) / top, at(&x, 600) / top)
    };
    let (up, down) = heard(0., 0.);
    near(up, 0.5, 0.01, "a straight rise");
    near(down, dsp::fall(0.5) as f64, 0.01, "the usual fall");
    let (early, fast) = heard(100., 100.);
    let (late, slow) = heard(-100., -100.);
    near(
        early,
        (1. - (-2f64).exp()) / (1. - (-4f64).exp()),
        0.01,
        "early",
    );
    near(late, 1. - early, 0.01, "late");
    assert!(fast < 0.01 && slow > 0.3 && slow < 0.5, "{fast} {slow}");

    // Two octaves down to the key while the third envelope falls.
    let drop = bare(&[
        ("osc2.level", 0.),
        ("env3_to.pitch", 24.),
        ("env3.attack", 0.),
        ("env3.decay", 100.),
        ("env3.sustain", 50.),
    ]);
    let x = play(&drop);
    assert!(tone(&x, 2. * LOW) > 0.99 * tone(&play(&bare(&[("osc2.level", 0.)])), LOW));
    // It leaves the first oscillator alone if it is meant for the second.
    let two = bare(&[
        ("env3_to.pitch2", 12.),
        ("env3.sustain", 100.),
        ("osc2.tune", 7.),
    ]);
    let x = play(&two);
    let unit = whole();
    near(tone(&x, LOW) / unit, 0.5, 0.003, "first");
    near(tone(&x, 2. * FIFTH) / unit, 0.5, 0.003, "second");
    let swing = bare(&[("env3_to.balance", 100.), ("env3.sustain", 100.)]);
    let gone = play(&swing.with(&[("osc2.tune", 7.)]));
    assert!(db(tone(&gone, LOW) / unit) < -80.);
}

#[test]
fn keys_and_force_reach_times_levels_and_cutoffs() {
    let late = |p: &Patch, key: u8, velocity: u8| {
        // Frames until it is half as loud as in the end.
        let x = play_as(p, key, velocity, 48_000, None);
        let top = x[40_000..].iter().fold(0f32, |m, y| m.max(y[0].abs()));
        x.iter().position(|y| y[0].abs() > top * 0.5).unwrap() as f64
    };
    let slow = [("osc2.level", 0.), ("amp_env.attack", 400.)];
    let p = bare(&slow).with(&[("play.velocity_attack", 100.)]);
    let (soft, hard) = (late(&p, 84, 1), late(&p, 84, 127));
    near(soft / hard, 16., 1.5, "a hard note rises faster");
    let p = bare(&slow).with(&[("play.key_time", 100.)]);
    let (low, high) = (late(&p, 72, 100), late(&p, 96, 100));
    near(low / high, 4., 0.3, "two octaves up");
    let p = bare(&[("osc2.level", 0.), ("play.key_level", 50.)]);
    let loud = |key: u8| rms(&play_as(&p, key, 100, 48_000, None)[24_000..]);
    near(db(loud(72) / loud(48)), 6.02, 0.1, "louder keys");

    let p = bare(&[
        ("osc1.shape", 200.),
        ("osc2.level", 0.),
        ("filter.mode", 0.),
        ("filter.cutoff", 200.),
        ("play.velocity_cutoff", 4.),
    ]);
    let bright = |velocity: u8| {
        let x = play_as(&p, KEY, velocity, 48_000, None);
        tone(&x, 10. * LOW) / tone(&x, LOW)
    };
    assert!(db(bright(127) / bright(1)) > 20.);
    let p = bare(&[("osc2.level", 0.), ("play.velocity_shape", 66.7)]);
    let third = |velocity: u8| tone(&play_as(&p, KEY, velocity, 48_000, None), 2. * LOW);
    assert!(third(127) > 100. * third(1).max(1e-6));
}

/// Voices end where the program says they do, with bent and shortened times.
#[test]
fn releases_that_follow_the_key_ring_out() {
    for (time, key) in [(100., 24), (100., 108), (-100., 108), (-100., 24)] {
        let set = [("play.key_time", time), ("amp_env.release", 40.)];
        let p = bare(&set);
        let tail = Program::new(&p, vec![], 7, 120).unwrap().tail() as usize;
        let x = play_as(&p, key, 100, 2_000 + tail + 500, Some(2_000));
        let end = &x[2_000 + tail..];
        assert!(end.iter().flatten().all(|y| *y == 0.), "{time} {key}");
        // Nothing is cut off before that.
        let jump = x.windows(2).map(|w| (w[1][0] - w[0][0]).abs());
        let limit = if key > 60 { 1. } else { 0.02 };
        assert!(
            jump.skip(2_000).fold(0f32, f32::max) < limit,
            "{time} {key}"
        );
    }
}

/// Voices of one core at once, in multiples of the time they take to hear.
#[test]
fn deeper_sounds_are_quick_enough() {
    let mut said = vec![];
    for how in 0..deeper::HOW.len() {
        let set = [("pair.how", how as f32), ("osc2.tune", 7.)];
        let p = bare(&set).with(&[("filter2.mode", 1.), ("env3_to.pitch2", 1.)]);
        let mut best = 0f64;
        for _ in 0..3 {
            let mut host = Host::new(Program::new(&p.clone(), vec![], 7, 120).unwrap());
            for i in 0..16u8 {
                let e = struck(40 + i, 100);
                host.event(&Event { id: i as u64, ..e });
            }
            let mut out = vec![[0f32; 2]; 12_000];
            let began = std::time::Instant::now();
            host.render(&mut out, None);
            best = best.max(16. * 0.25 / began.elapsed().as_secs_f64());
        }
        said.push((deeper::HOW[how], best.round()));
    }
    println!("voices of a pair at once on one core: {said:?}");
    if !cfg!(debug_assertions) {
        assert!(said.iter().all(|x| x.1 > 40.), "{said:?}");
    }
}
