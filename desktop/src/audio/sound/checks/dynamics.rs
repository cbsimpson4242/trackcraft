// SPDX-License-Identifier: GPL-3.0-or-later
use super::{super::dynamics, *};
use trackcraft_native::dsp::Meter;

/// Settled gain in decibels for a constant level.
fn steady(m: &Module, level: f32) -> f32 {
    let x = vec![amp(level); 96000];
    let y = render(&patch(vec![m.clone()]), &x);
    20. * (y[95999] / x[0]).log10()
}

#[test]
fn compressor_follows_its_static_curve_in_every_character() {
    let mut worst = 0f32;
    for (n, _) in dynamics::CHARACTERS.iter().enumerate() {
        for (threshold, ratio, knee) in [(-30., 4., 0.), (-20., 2., 12.), (-12., 50., 6.)] {
            let m = named(
                Kind::CompPlus,
                &[
                    ("Threshold", threshold),
                    ("Ratio", ratio),
                    ("Knee", knee),
                    ("Attack", 1.),
                    ("Release", 40.),
                    ("Character", n as f32),
                ],
            );
            for level in [-50., -31., -24., -18., -9., 0.] {
                // The textbook curve, written out again.
                let over = level - threshold;
                let over = if 2. * over < -knee {
                    0.
                } else if 2. * over.abs() <= knee && knee > 0. {
                    (over + knee / 2.).powi(2) / (2. * knee)
                } else {
                    over.max(0.)
                };
                let want = -over * (1. - 1. / ratio);
                let got = steady(&m, level);
                assert!(got <= 0.01, "{got}");
                worst = worst.max((got - want).abs());
                let shown = dynamics::gain(Kind::CompPlus, &m.params, level);
                assert!((shown - want).abs() < 1e-3);
            }
        }
    }
    measure!("compressor static curve, worst error {worst:.4} dB");
    assert!(worst < 0.02);
}

#[test]
fn compressor_reads_a_tone_and_limits_its_range() {
    // RMS reads a sine like its peak, so the curve holds for tones.
    let m = named(
        Kind::CompPlus,
        &[
            ("Threshold", -20.),
            ("Ratio", 4.),
            ("Knee", 0.),
            ("Detector", 1.),
            ("RMS window", 50.),
        ],
    );
    let got = gain(&patch(vec![m.clone()]), 1000.);
    assert!(got.abs() < 0.05, "{got}");
    let x = sine(1000., 1., 48000);
    let y = render(&patch(vec![m]), &x);
    let got = db(rms(&y[48000..]) / rms(&x[48000..]));
    assert!((got + 15.).abs() < 0.15, "{got}");
    let m = named(
        Kind::CompPlus,
        &[("Threshold", -40.), ("Ratio", 20.), ("Range", 6.)],
    );
    assert!((steady(&m, 0.) + 6.).abs() < 0.01);
    let m = named(
        Kind::CompPlus,
        &[
            ("Threshold", -20.),
            ("Ratio", 2.),
            ("Knee", 0.),
            ("Auto make-up", 1.),
            ("Make-up", 2.),
        ],
    );
    assert!((steady(&m, 0.) - (-10. + 5. + 2.)).abs() < 0.01);
}

/// Milliseconds until a step has covered 63 percent of its way.
fn timing(m: &Module) -> [f32; 2] {
    let (low, high) = (amp(-40.), 1.);
    let mut x = vec![low; 48000 * 8];
    x[48000..48000 * 4].fill(high);
    let y = render(&patch(vec![m.clone()]), &x);
    let late = m.latency();
    let at = |i: usize| 20. * (y[(i + late) * 2] / x[i * 2]).log10();
    let frames = |from: usize, a: f32, b: f32| {
        let goal = a + (b - a) * 0.632;
        let n = (0..90_000).find(|i| {
            let v = at(from + i);
            if b < a {
                v <= goal
            } else {
                v >= goal
            }
        });
        n.expect("never got there") as f32 / 48.
    };
    let deep = at(48000 * 2 - 10);
    [frames(24000, 0., deep), frames(96000, deep, 0.)]
}

#[test]
fn attack_and_release_take_the_time_they_state() {
    for (attack, release) in [(1., 50.), (10., 200.), (80., 600.)] {
        for character in [0., 1., 4.] {
            let m = named(
                Kind::CompPlus,
                &[
                    ("Threshold", -30.),
                    ("Attack", attack),
                    ("Release", release),
                    ("Character", character),
                ],
            );
            let [a, r] = timing(&m);
            measure!(
                "compressor {character} attack {attack} ms: {a:.2}, release {release} ms: {r:.1}"
            );
            // Punch closes a little later by design.
            let loose = if character == 1. { 0.12 } else { 0.05 };
            assert!((a / attack - 1.).abs() < loose + 0.03 / attack, "{a}");
            assert!((r / release - 1.).abs() < 0.05, "{r}");
        }
        // The other two adapt: slower the longer they have worked.
        if release > 500. {
            continue;
        }
        for character in [2., 3.] {
            let m = named(
                Kind::CompPlus,
                &[
                    ("Threshold", -30.),
                    ("Release", release),
                    ("Character", character),
                ],
            );
            let r = timing(&m)[1];
            assert!(r > release * 0.8 && r < release * 8., "{character} {r}");
        }
    }
}

#[test]
fn look_ahead_catches_a_step_before_it_arrives() {
    let set = |ahead| {
        named(
            Kind::CompPlus,
            &[
                ("Threshold", -20.),
                ("Ratio", 50.),
                ("Attack", 1.),
                ("Look-ahead", ahead),
            ],
        )
    };
    let mut x = vec![0.01; 9600];
    x[4800..].fill(1.);
    let first = |m: &Module| {
        let y = render(&patch(vec![m.clone()]), &x);
        assert!(y[(2399 + m.latency()) * 2] < 0.011);
        y[(2400 + m.latency()) * 2]
    };
    assert_eq!(set(3.).latency(), 240);
    let (without, with) = (first(&set(0.)), first(&set(3.)));
    assert!(without > 0.9 && with < 0.12, "{without} {with}");
}

#[test]
fn sidechain_key_and_its_filter_drive_the_compressor() {
    let m = named(
        Kind::CompPlus,
        &[
            ("Threshold", -30.),
            ("Key", 1.),
            ("Attack", 0.1),
            ("SC low cut", 1000.),
        ],
    );
    let p = patch(vec![m]);
    assert!(p.listens());
    let run = |key: Vec<f32>| {
        let mut rack = Rack::new(&p, 120).unwrap();
        assert!(rack.listens());
        let mut y = vec![0.5; 48000];
        for (i, b) in y.chunks_mut(512).enumerate() {
            rack.hear(&key[i * 512..][..b.len()]);
            rack.process(b, i as u64 * 256);
        }
        y[47999] / 0.5
    };
    assert!(run(vec![0.; 48000]) > 0.999);
    assert!(run(sine(5000., 1., 24000)) < 0.4);
    // The filter keeps bass in the key from pumping.
    assert!(run(sine(60., 1., 24000)) > 0.97);
    // Behind a device with latency the key waits as well.
    let late = patch(vec![
        named(Kind::TruePeak, &[("Look-ahead", 3.)]),
        named(
            Kind::CompPlus,
            &[
                ("Key", 1.),
                ("Attack", 0.02),
                ("Release", 5.),
                ("Threshold", -40.),
            ],
        ),
    ]);
    let mut key = vec![0.; 9600];
    key[4000..4200].fill(1.);
    let mut rack = Rack::new(&late, 120).unwrap();
    let mut y = vec![0.25; 9600];
    for (i, b) in y.chunks_mut(512).enumerate() {
        rack.hear(&key[i * 512..][..b.len()]);
        rack.process(b, i as u64 * 256);
    }
    let dip = (1000..4800).find(|i| y[i * 2] < 0.2).unwrap();
    let want = 2000 + rack.latency();
    assert!((want..want + 4).contains(&dip), "{dip} {want}");
}

#[test]
fn two_way_dynamics_and_expander_follow_their_curves() {
    let two = named(
        Kind::UpDown,
        &[
            ("Down thresh", -20.),
            ("Down ratio", 4.),
            ("Up thresh", -40.),
            ("Up ratio", 2.),
            ("Knee", 0.),
            ("Floor", -80.),
            ("Up range", 8.),
        ],
    );
    // 20 over at 4:1; between the thresholds; 10 under at 2:1; held by the
    // range; let go beneath the floor.
    for (level, want) in [(0., -15.), (-30., 0.), (-50., 5.), (-70., 8.), (-95., 0.)] {
        let got = steady(&two, level);
        assert!((got - want).abs() < 0.03, "{level}: {got} {want}");
    }
    let gate = named(
        Kind::Expander,
        &[
            ("Threshold", -30.),
            ("Ratio", 3.),
            ("Range", 30.),
            ("Knee", 0.),
            ("Release", 50.),
        ],
    );
    for (level, want) in [(-20., 0.), (-35., -10.), (-60., -30.)] {
        let got = steady(&gate, level);
        assert!((got - want).abs() < 0.03, "{level}: {got} {want}");
    }
    // Stays open for the hold time, then takes the release.
    let hold = named(
        Kind::Expander,
        &[
            ("Threshold", -30.),
            ("Hold", 100.),
            ("Release", 5.),
            ("Ratio", 10.),
        ],
    );
    let mut x = vec![1.; 48000];
    x[24000..].fill(0.001);
    let y = render(&patch(vec![hold]), &x);
    let at = |ms: usize| y[24000 + ms * 96] / 0.001;
    assert!(at(95) > 0.99 && at(130) < 0.05, "{} {}", at(95), at(130));
}

#[test]
fn multiband_crossovers_add_up_flat() {
    for (phase, bands) in [(0., 0.), (0., 1.), (1., 0.), (1., 1.)] {
        let mut m = named(Kind::Multiband, &[("Phase", phase), ("Bands", bands)]);
        for b in 0..4 {
            m.params[dynamics::FIRST + b * dynamics::STEP + 1] = 1.;
        }
        let p = patch(vec![m.clone()]);
        if phase == 1. {
            let x = noise(9000);
            let y = render(&p, &x);
            let late = m.latency() * 2;
            let worst = y[late..].iter().zip(&x).map(|(a, b)| (a - b).abs());
            let worst = worst.fold(0f32, f32::max);
            measure!(
                "multiband linear phase, {} bands: error {:.0} dB",
                bands + 3.,
                db(worst as f64)
            );
            assert!(worst < 1e-6);
        } else {
            let heard = spectrum(&p, 24000);
            let worst = (0..40)
                .map(|i| db(heard(25. * 760f64.powf(i as f64 / 39.))).abs())
                .fold(0f64, f64::max);
            measure!(
                "multiband minimum phase, {} bands: ripple {worst:.4} dB",
                bands + 3.
            );
            assert!(worst < 0.01);
        }
        // Each band alone passes its own range and stops the others.
        for (band, inside, outside) in [(0, 40., 2000.), (1, 600., 12000.), (2, 3700., 100.)] {
            let mut one = m.clone();
            one.params[dynamics::FIRST + band * dynamics::STEP + 5] = 1.;
            let p = patch(vec![one]);
            assert!(
                gain(&p, inside).abs() < 1.6,
                "{phase} {band} {}",
                gain(&p, inside)
            );
            assert!(
                gain(&p, outside) < -30.,
                "{phase} {band} {}",
                gain(&p, outside)
            );
        }
    }
}

#[test]
fn multiband_compresses_only_where_it_is_loud() {
    for phase in [0., 1.] {
        let m = named(
            Kind::Multiband,
            &[
                ("Phase", phase),
                ("1 Threshold", -30.),
                ("1 Ratio", 4.),
                ("Knee", 0.),
                ("1 Release", 5000.),
                ("1 Attack", 0.1),
            ],
        );
        let p = patch(vec![m]);
        let low = sine(30., 1., 96000);
        let y = render(&p, &low);
        let change = db(rms(&y[96000..]) / rms(&low[96000..]));
        assert!((change + 22.5).abs() < 0.8, "{phase} {change}");
        let high = sine(800., 0.05, 48000);
        let y = render(&p, &high);
        assert!(db(rms(&y[48000..]) / rms(&high[48000..])).abs() < 0.1);
    }
}

#[test]
fn de_esser_turns_down_hiss_and_nothing_else() {
    for mode in [0., 1.] {
        let m = named(
            Kind::DeEsser,
            &[("Mode", mode), ("Threshold", -40.), ("Range", 9.)],
        );
        let p = patch(vec![m]);
        let low = gain(&p, 400.);
        assert!(low.abs() < 0.05, "{mode} {low}");
        let high = gain(&p, 10000.);
        assert!((-9.2..-7.).contains(&high), "{mode} {high}");
        // Speech-like bass keeps its level while the hiss goes down.
        let mix: Vec<f32> = sine(300., 0.1, 48000)
            .iter()
            .zip(sine(9000., 0.1, 48000))
            .map(|(a, b)| a + b)
            .collect();
        let y = render(&p, &mix);
        let bass = db(tone(&y, 300., 24000..48000).0 / 0.1);
        let hiss = db(tone(&y, 9000., 24000..48000).0 / 0.1);
        assert!(hiss < -7., "{hiss}");
        assert_eq!(bass > -0.3, mode == 0., "{bass}");
    }
    // Compared with the whole signal, loudness no longer matters.
    let m = named(Kind::DeEsser, &[("Relative", 1.), ("Threshold", -12.)]);
    let p = patch(vec![m]);
    let level = |v: f32| {
        let x = sine(9000., v, 48000);
        db(rms(&render(&p, &x)[48000..]) / rms(&x[48000..]))
    };
    assert!((level(0.5) - level(0.005)).abs() < 0.1 && level(0.5) < -6.);
    // Below its threshold the split changes nothing worth hearing.
    let x: Vec<f32> = noise(5000).iter().map(|v| v * 1e-3).collect();
    let m = named(Kind::DeEsser, &[("Threshold", 0.)]);
    let late = m.latency() * 2;
    let y = render(&patch(vec![m]), &x);
    assert!(y[late..].iter().zip(&x).all(|(a, b)| (a - b).abs() < 1e-8));
}

/// Highest value of the waveform between the samples, by a long sinc at 32
/// points. Slower than any meter and closer to the truth.
fn true_peak(y: &[f32]) -> f64 {
    const REACH: usize = 48;
    let mut top = 0f64;
    let frames = y.len() / 2;
    let filters: Vec<Vec<f64>> = (0..32)
        .map(|n| {
            (0..REACH * 2)
                .map(|k| {
                    let t = k as f64 - REACH as f64 - n as f64 / 32.;
                    let x = std::f64::consts::PI * t;
                    let r = t / (REACH + 1) as f64;
                    let w = kit::bessel(9. * (1. - r * r).max(0.).sqrt()) / kit::bessel(9.);
                    w * if x.abs() < 1e-9 { 1. } else { x.sin() / x }
                })
                .collect()
        })
        .collect();
    for ch in 0..2 {
        let side: Vec<f64> = (0..frames).map(|i| y[i * 2 + ch] as f64).collect();
        for part in side.windows(REACH * 2) {
            for h in &filters {
                let sum: f64 = part.iter().zip(h).map(|(a, b)| a * b).sum();
                top = top.max(sum.abs());
            }
        }
    }
    top
}

#[test]
fn limiter_honours_its_ceiling_between_the_samples() {
    // A quarter of the rate, 45 degrees off, peaks 3 dB over its samples.
    let quarter: Vec<f32> = (0..9600)
        .flat_map(|i| {
            let a = std::f32::consts::FRAC_PI_2 * i as f32 + std::f32::consts::FRAC_PI_4;
            [a.sin() * std::f32::consts::SQRT_2 * 0.99; 2]
        })
        .collect();
    let mut bursts = noise(9600);
    for (i, f) in bursts.chunks_mut(2).enumerate() {
        let level = if i % 1200 < 40 { 1. } else { 0.05 };
        f[0] *= level;
        f[1] *= level * 0.3;
    }
    let clipped: Vec<f32> = sine(997., 4., 9600)
        .iter()
        .map(|v| v.clamp(-1., 1.))
        .collect();
    let near: Vec<f32> = sine(17_777., 1., 9600);
    let mut worst = [f64::MIN; 2];
    for (name, x) in [
        ("noise", noise(9600)),
        ("quarter", quarter),
        ("bursts", bursts),
        ("clipped", clipped),
        ("treble", near),
    ] {
        for ahead in [0., 1., 3.] {
            for shape in [0., 1., 2.] {
                for (ceiling, input) in [(-1., 12.), (-9., 30.)] {
                    let m = named(
                        Kind::TruePeak,
                        &[
                            ("Ceiling", ceiling),
                            ("Input", input),
                            ("Look-ahead", ahead),
                            ("Shape", shape),
                            ("Release", 20.),
                        ],
                    );
                    let y = render(&patch(vec![m]), &x);
                    let mut meter = Meter::new(48000, 2, true);
                    meter.push(&y);
                    let read = meter.result().true_peak_db.unwrap() - ceiling as f64;
                    assert!(
                        read <= 0.,
                        "{name} {ahead} {shape}: {read} over on the meter"
                    );
                    assert!(
                        read > -1.5,
                        "{name} {ahead} {shape}: {read} is needlessly low"
                    );
                    worst[0] = worst[0].max(read);
                    if shape == 1. && input == 12. {
                        worst[1] = worst[1].max(db(true_peak(&y)) - ceiling as f64);
                    }
                }
            }
        }
    }
    measure!(
        "limiter true peak above its ceiling: meter {:.3} dB, 32 points {:.3} dB",
        worst[0],
        worst[1]
    );
    assert!(worst[1] <= 0.01, "{worst:?}");
}

#[test]
fn limiter_leaves_quiet_signal_alone_and_recovers() {
    let m = named(Kind::TruePeak, &[("Release", 50.)]);
    let late = m.latency() * 2;
    let x: Vec<f32> = noise(9600).iter().map(|v| v * 0.5).collect();
    let y = render(&patch(vec![m.clone()]), &x);
    assert!(y[late..].iter().zip(&x).all(|(a, b)| (a - b).abs() < 1e-6));
    let mut x = vec![0.25; 96000];
    x[9600..9620].fill(4.);
    for shape in [0., 1., 2.] {
        let mut m = m.clone();
        m.params[3] = shape;
        let y = render(&patch(vec![m]), &x);
        // Turned down before the peak, and back at the old level after it.
        assert!(y[9600 + late - 8] < 0.1, "{}", y[9600 + late - 8]);
        assert!((y[95999] - 0.25).abs() < 1e-4);
    }
}

#[test]
fn one_slope_goes_from_raising_over_limiting_to_turning_down_further() {
    let mut worst = 0f32;
    for (n, _) in dynamics::CHARACTERS.iter().enumerate() {
        for slope in [-1., -0.4, 0., 0.5, 1., 1.5, 2.] {
            let m = named(
                Kind::CompPlus,
                &[
                    ("Threshold", -20.),
                    ("Knee", 0.),
                    ("Attack", 1.),
                    ("Release", 40.),
                    ("Character", n as f32),
                    ("Ratio by", 1.),
                    ("Slope", slope),
                ],
            );
            for level in [-30., -12., -2.] {
                let want = -slope * (level + 20f32).max(0.);
                let got = steady(&m, level);
                worst = worst.max((got - want).abs());
                let shown = dynamics::gain(Kind::CompPlus, &m.params, level);
                assert!((shown - want).abs() < 1e-3);
            }
        }
    }
    measure!("compressor by slope, worst error {worst:.4} dB");
    assert!(worst < 0.03, "{worst}");
    // The same as the ratio where both can say it, and held by the range.
    let by = |set: &[(&str, f32)]| render(&patch(vec![named(Kind::CompPlus, set)]), &noise(20_000));
    let ratio = by(&[("Threshold", -30.), ("Ratio", 4.)]);
    let slope = by(&[("Threshold", -30.), ("Ratio by", 1.), ("Slope", 0.75)]);
    let off = ratio.iter().zip(&slope).map(|(a, b)| (a - b).abs());
    assert!(off.fold(0f32, f32::max) < 1e-5);
    let set = [
        ("Threshold", -40.),
        ("Ratio by", 1.),
        ("Slope", -1.),
        ("Range", 9.),
    ];
    assert!((steady(&named(Kind::CompPlus, &set), -10.) - 9.).abs() < 0.01);
    // Raising takes the attack to set in and the release to end.
    let set = [
        ("Threshold", -30.),
        ("Knee", 0.),
        ("Attack", 50.),
        ("Release", 400.),
        ("Ratio by", 1.),
        ("Slope", -0.3),
    ];
    let y = {
        let mut x = vec![amp(-40.); 48000 * 4];
        x[48000..96000].fill(amp(-10.));
        let y = render(&patch(vec![named(Kind::CompPlus, &set)]), &x);
        move |ms: usize| 20. * (y[ms * 96] / x[ms * 96]).log10()
    };
    assert!((y(550) - 6. * 0.632).abs() < 0.3, "{}", y(550));
    assert!((y(1400) - 6. * 0.368).abs() < 0.4, "{}", y(1400));
}

/// Gain of a compressor over time for a tone that is loud for a while.
fn dent(m: &Module, hz: f32) -> Vec<f32> {
    let mut x = sine(hz, 1., 48_000 * 2);
    for (i, v) in x.iter_mut().enumerate() {
        *v *= if (48_000..96_000).contains(&i) {
            0.5
        } else {
            0.005
        };
    }
    let y = render(&patch(vec![m.clone()]), &x);
    // Once in ten milliseconds, over whole turns of the tone.
    (0..200)
        .map(|i| i * 960)
        .map(|at| db(rms(&y[at..at + 960]) / rms(&x[at..at + 960])) as f32)
        .collect()
}
#[test]
fn bands_of_the_detector_share_the_decision_and_have_their_own_times() {
    let from = |threshold: f32, more: &[(&str, f32)]| {
        let mut all = vec![
            ("Threshold", threshold),
            ("Ratio", 50.),
            ("Knee", 0.),
            ("Attack", 5.),
            ("Release", 100.),
        ];
        all.extend(more);
        named(Kind::CompPlus, &all)
    };
    // The bands overlap, so the threshold is above what others hear of a tone.
    let set = |more: &[(&str, f32)]| from(-18., more);
    // One band that is loud by itself decides a third of it all.
    for hz in [50., 700., 12_000.] {
        let alone = dent(&set(&[]), hz)[95];
        let shared = dent(&set(&[("Band detect", 1.)]), hz)[95];
        let half = dent(&set(&[("Band detect", 0.5)]), hz)[95];
        let share = (alone - 4.77 * 0.98) / 3.;
        assert!(
            (shared - share).abs() < 1.2,
            "{hz}: {alone} {shared} {share}"
        );
        assert!((half - (alone + shared) / 2.).abs() < 0.3, "{hz} {half}");
    }
    // Music that is even over all bands is treated as before.
    let even: Vec<f32> = [100., 740., 9600.]
        .iter()
        .map(|hz| sine(*hz, 0.2, 48_000))
        .reduce(|a, b| a.iter().zip(b).map(|(a, b)| a + b).collect())
        .unwrap();
    let level = |m: Module| db(rms(&render(&patch(vec![m]), &even)[48_000..]));
    let rms_of = [("Detector", 1.), ("RMS window", 100.)];
    let shared = [rms_of[0], rms_of[1], ("Band detect", 1.)];
    let off = level(from(-30., &rms_of)) - level(from(-30., &shared));
    assert!(off.abs() < 1., "{off}");
    // Times of the low band, and of the high one, stretched and shortened.
    let back = |hz: f32, name: &'static str, by: f32| {
        let d = dent(&set(&[("Band detect", 1.), (name, by)]), hz);
        let deep = d[95];
        (100..200).find(|i| d[*i] > deep * 0.368).unwrap() as f32 - 100.
    };
    for (hz, name, other) in [
        (50., "Low timing", "High timing"),
        (12_000., "High timing", "Low timing"),
    ] {
        let (quick, slow) = (back(hz, name, 0.5), back(hz, name, 2.));
        assert!(
            (quick - 5.).abs() < 2.5 && (slow - 20.).abs() < 4.,
            "{name} {quick} {slow}"
        );
        assert_eq!(back(hz, other, 0.5), back(hz, other, 2.), "{name}");
    }
}

#[test]
fn the_colour_of_a_compressor_adds_overtones_behind_the_gain() {
    let overtones = |kind: f32, amount: f32, level: f32| {
        let set = [
            ("Threshold", 0.),
            ("Make-up", 0.),
            ("Colour type", kind),
            ("Colour", amount),
        ];
        let m = named(Kind::CompPlus, &set);
        assert_eq!(m.latency(), 0);
        let y = render(&patch(vec![m]), &sine(1000., level, 48_000));
        let at = |hz: f64| tone(&y, hz, 24_000..48_000).0;
        [
            db(at(2000.) / at(1000.)),
            db(at(3000.) / at(1000.)),
            db(at(1000.) / level as f64),
        ]
    };
    for kind in 0..4 {
        let (soft, hard) = (
            overtones(kind as f32, 0.3, 0.5),
            overtones(kind as f32, 1., 0.5),
        );
        let most = |o: [f64; 3]| o[0].max(o[1]);
        assert!(
            most(hard) > most(soft) && most(hard) > -25.,
            "{kind} {soft:?} {hard:?}"
        );
        // Only the tube is uneven.
        assert_eq!(hard[0] > -60., kind == 1, "{kind} {hard:?}");
        assert!(hard[2].abs() < 6., "{kind} {hard:?}");
        // Quiet sound stays clean.
        assert!(most(overtones(kind as f32, 1., 0.005)) < -35., "{kind}");
    }
    // Behind the gain: what is turned down is bent less.
    let bent = |threshold: f32| {
        let set = [("Threshold", threshold), ("Ratio", 50.), ("Colour", 1.)];
        let y = render(
            &patch(vec![named(Kind::CompPlus, &set)]),
            &sine(1000., 0.9, 48_000),
        );
        let at = |hz: f64| tone(&y, hz, 24_000..48_000).0;
        db(at(5000.) / at(1000.))
    };
    assert!(bent(-30.) < bent(0.) - 10., "{} {}", bent(-30.), bent(0.));
}
