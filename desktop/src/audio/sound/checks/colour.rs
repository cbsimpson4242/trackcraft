// SPDX-License-Identifier: GPL-3.0-or-later
use super::{super::colour, *};

/// Strongest partial that is not a harmonic of a tone, against the tone.
fn alias(p: &Patch, hz: f64, level: f32) -> f64 {
    let x = sine(hz as f32, level, 60000);
    let y = render(p, &x);
    let hz = hz as f32 as f64;
    let top = tone(&y, hz, 12000..60000).0;
    let mut worst = 0f64;
    // Every place a harmonic between the band's end and ten times that would
    // fold back to, whatever the rate it folds at.
    for n in 2..100 {
        let raw = hz * n as f64;
        for rate in [48000., 96000., 192000., 384000.] {
            let folded = (raw - rate * (raw / rate).round()).abs();
            let harmonic = (folded / hz - (folded / hz).round()).abs() * hz;
            if raw > rate / 2. && (40. ..20000.).contains(&folded) && harmonic > 30. {
                worst = worst.max(tone(&y, folded, 12000..60000).0);
            }
        }
    }
    db(worst / top)
}

#[test]
fn saturator_keeps_aliases_down_at_every_factor() {
    let mut last = 0.;
    for (factor, limit) in [(0., -28.), (1., -45.), (2., -62.)] {
        for phase in [0., 1.] {
            let m = named(
                Kind::Saturator,
                &[
                    ("Drive", 18.),
                    ("Oversample", factor),
                    ("Phase", phase),
                    ("Output", 0.),
                ],
            );
            assert_eq!(m.latency(), if phase == 0. { 48 } else { 0 });
            let p = patch(vec![m]);
            let worst = alias(&p, 4997., 0.7).max(alias(&p, 1237., 0.7));
            measure!(
                "saturator {}x, phase {phase}: aliases {worst:.0} dB",
                2 << factor as usize
            );
            assert!(worst < limit, "{factor} {phase} {worst}");
            last = worst;
        }
    }
    // The same curve without oversampling.
    let plain = alias(&patch(vec![with(Kind::Drive, &[(1, 18.)])]), 4997., 0.7);
    measure!("plain drive without oversampling: aliases {plain:.0} dB");
    assert!(last < plain - 30.);
}

#[test]
fn curves_are_clean_when_quiet_and_bounded_when_loud() {
    let kinds = [
        (Kind::Saturator, colour::CURVES.len()),
        (Kind::Folder, colour::FOLDS.len()),
    ];
    for (kind, count) in kinds {
        for n in 0..count {
            let quiet = if kind == Kind::Saturator {
                named(kind, &[("Drive", 0.), ("Curve", n as f32), ("Output", 0.)])
            } else {
                named(
                    kind,
                    &[
                        ("Fold", 0.),
                        ("Shape", n as f32),
                        ("Output", 0.),
                        ("High cut", 20000.),
                    ],
                )
            };
            let p = patch(vec![quiet.clone()]);
            let y = render(&p, &sine(1000., 0.001, 48000));
            let gain = db(tone(&y, 1000., 24000..48000).0 / 0.001);
            let want = if n == 1 && kind == Kind::Folder {
                3.92
            } else {
                0.
            };
            assert!((gain - want).abs() < 0.05, "{kind:?} {n} {gain}");
            let mut loud = quiet;
            loud.params[1] = kind.specs()[1].max;
            let y = render(&patch(vec![loud]), &sine(100., 1., 24000));
            assert!(peak(&y) < 7. && peak(&y) > 0.3, "{kind:?} {n} {}", peak(&y));
        }
    }
    // An uneven curve leaves no constant behind.
    let m = named(
        Kind::Saturator,
        &[("Drive", 20.), ("Curve", 1.), ("Bias", 0.6)],
    );
    let y = render(&patch(vec![m]), &sine(300., 0.5, 96000));
    let mean = y[96000..].iter().map(|v| *v as f64).sum::<f64>() / 96000.;
    assert!(mean.abs() < 1e-3, "{mean}");
    // What the page draws is what the curve does.
    let m = named(Kind::Saturator, &[("Drive", 12.)]);
    assert!((colour::saturate(&m.params, 0.25) - (0.25 * amp(12.)).tanh()).abs() < 1e-6);
    let m = named(Kind::Folder, &[("Fold", 1.)]);
    assert!(
        colour::fold(&m.params, 1. / 24.) > 0.99 && colour::fold(&m.params, 2. / 24.).abs() < 1e-5
    );
}

#[test]
fn cabinets_have_the_response_they_were_drawn_with() {
    for (which, name) in colour::CABINETS.iter().enumerate().skip(1) {
        // Quiet enough for the tubes to be linear.
        let m = named(
            Kind::Amp,
            &[
                ("Gain", 0.),
                ("Model", 0.),
                ("Tight", 20.),
                ("Mic", 0.25),
                ("Sag", 0.),
                ("Cabinet", which as f32),
            ],
        );
        let mut dry = m.clone();
        dry.params[10] = 0.;
        let level = |m: &Module, hz: f64| {
            let y = render(&patch(vec![m.clone()]), &sine(hz as f32, 0.001, 24000));
            tone(&y, hz as f32 as f64, 9600..24000).0
        };
        for hz in [90., 200., 700., 1500., 3000., 4000.] {
            let got = db(level(&m, hz) / level(&dry, hz));
            let want = colour::cabinet(which, hz);
            assert!((got - want).abs() < 1., "{name} {hz} {got} {want}");
        }
        assert!(colour::cabinet(which, 12000.) < -30.);
    }
}

#[test]
fn amplifier_models_distort_in_their_order() {
    let mut last = -200.;
    for model in [0., 1., 2.] {
        let m = named(
            Kind::Amp,
            &[("Model", model), ("Gain", 20.), ("Cabinet", 0.)],
        );
        let y = render(&patch(vec![m]), &sine(220., 0.1, 48000));
        let level = |n: f64| tone(&y, 220. * n, 24000..48000).0;
        let more = (2..9).map(|n| level(n as f64).powi(2)).sum::<f64>().sqrt();
        let share = db(more / level(1.));
        measure!("amp model {model}: harmonics {share:.0} dB");
        assert!(share > last + 3., "{share}");
        last = share;
        assert!(
            (0.05..1.5).contains(&(rms(&y[48000..]))),
            "{}",
            rms(&y[48000..])
        );
    }
}

#[test]
fn rotary_turns_at_its_rates_and_takes_time_to_change() {
    let rate = |y: &[f32], from: usize| {
        // The loudness of a tone rises and falls once a turn.
        let level: Vec<f64> = (0..200)
            .map(|k| rms(&y[(from + k * 480) * 2..][..960]))
            .collect();
        let mean = level.iter().sum::<f64>() / 200.;
        let power = |hz: f64| {
            let (mut re, mut im) = (0., 0.);
            for (k, v) in level.iter().enumerate() {
                let a = std::f64::consts::TAU * hz * k as f64 / 100.;
                re += (v - mean) * a.cos();
                im += (v - mean) * a.sin();
            }
            re.hypot(im)
        };
        (5..120)
            .map(|i| i as f64 * 0.1)
            .max_by(|a, b| power(*a).total_cmp(&power(*b)))
            .unwrap()
    };
    let m = named(
        Kind::Rotary,
        &[
            ("Speed", 2.),
            ("Drum", -60.),
            ("Inertia", 1.),
            ("Mic angle", 0.),
        ],
    );
    let p = patch(vec![m]);
    let mut rack = Rack::new(&p, 120).unwrap();
    let mut y = sine(3000., 0.5, 48000 * 9);
    for (i, b) in y.chunks_mut(512).enumerate() {
        if i == 400 {
            rack.set(0, 1, 1.);
        }
        rack.process(b, i as u64 * 256);
    }
    assert!((rate(&y, 4800) - 6.7).abs() < 0.2, "{}", rate(&y, 4800));
    let settled = rate(&y, 48000 * 7);
    assert!((settled - 0.8).abs() < 0.3, "{settled}");
    // Half a second after the switch it is on its way between the two.
    let turning = rate(&y, 400 * 256);
    assert!(turning > 0.9 && turning < 6.5, "{turning}");
    // Both microphones hear the same loudness over time.
    let m = named(Kind::Rotary, &[("Speed", 2.)]);
    let y = render(&patch(vec![m]), &noise(48000 * 3));
    let side = |ch: usize| {
        let v: Vec<f32> = y.iter().skip(ch).step_by(2).copied().collect();
        rms(&v)
    };
    assert!((db(side(0) / side(1))).abs() < 0.3);
}

#[test]
fn vocoder_puts_the_input_bands_on_its_carrier() {
    for bands in [8., 20., 40.] {
        for carrier in [0., 1., 2.] {
            let m = named(
                Kind::Vocoder,
                &[
                    ("Bands", bands),
                    ("Carrier", carrier),
                    ("Unvoiced", 0.),
                    ("Note", 33.),
                ],
            );
            let y = render(&patch(vec![m]), &sine(1000., 0.5, 48000));
            let around = |hz: f64| {
                let near =
                    (-30..=30).map(|k| tone(&y, hz * 1.005f64.powi(k), 24000..48000).0.powi(2));
                near.sum::<f64>()
            };
            let split = db(around(1000.) / around(5000.)) / 2.;
            assert!(split > 20., "{bands} {carrier} {split}");
            assert!(
                rms(&y[48000..]) > 0.03 && peak(&y) < 4.,
                "{}",
                rms(&y[48000..])
            );
        }
    }
    // The saw keeps the note's harmonics and no input leaks through.
    let m = named(Kind::Vocoder, &[("Note", 57.), ("Unvoiced", 0.)]);
    let y = render(&patch(vec![m]), &noise(48000));
    let line = |hz: f64| tone(&y, hz, 24000..48000).0;
    assert!(line(440.) > 8. * line(550.) && line(880.) > 8. * line(990.));
    // Without input there is nothing to hear.
    let y = render(&patch(vec![with(Kind::Vocoder, &[])]), &vec![0.; 9600]);
    assert_eq!(peak(&y), 0.);
    // The sidechain as carrier.
    let p = patch(vec![named(
        Kind::Vocoder,
        &[("Carrier", 3.), ("Unvoiced", 0.)],
    )]);
    assert!(p.listens());
    let mut rack = Rack::new(&p, 120).unwrap();
    let mut y = noise(48000);
    let key = sine(660., 0.5, 48000);
    for (i, b) in y.chunks_mut(512).enumerate() {
        rack.hear(&key[i * 512..][..b.len()]);
        rack.process(b, i as u64 * 256);
    }
    let line = |hz: f64| tone(&y, hz, 24000..48000).0;
    assert!(
        line(660.) > 20. * line(1500.),
        "{} {}",
        line(660.),
        line(1500.)
    );
}
