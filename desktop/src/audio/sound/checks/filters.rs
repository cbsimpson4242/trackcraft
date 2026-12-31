// SPDX-License-Identifier: GPL-3.0-or-later
use super::{super::filters, *};

fn ladder(set: &[(&str, f32)]) -> Module {
    named(Kind::Ladder, set)
}
/// Settled gain in decibels for a tone quiet enough to leave curves alone.
fn quiet(p: &Patch, hz: f32) -> f64 {
    let x = sine(hz, 0.001, 48000);
    db(rms(&render(p, &x)[48000..]) / rms(&x[48000..]))
}

#[test]
fn the_ladder_is_the_one_of_the_canvas_and_its_page_draws_it() {
    for mode in 0..4 {
        for resonance in [0., 0.4, 0.8] {
            let set = [
                ("Cutoff", 1000.),
                ("Resonance", resonance),
                ("Mode", mode as f32),
            ];
            let p = patch(vec![ladder(&set)]);
            for hz in [100., 500., 1000., 2000., 6000.] {
                let (re, im) = filters::ladder_at(hz, 1000., resonance, mode, Rate::FILE);
                let want = db(re.hypot(im));
                let got = quiet(&p, hz as f32);
                assert!(
                    (got - want).abs() < 0.3 || want < -70.,
                    "{mode} {resonance} {hz}: {got} {want}"
                );
            }
        }
    }
    // Four stages at their cutoff take three decibels each.
    let p = patch(vec![ladder(&[("Cutoff", 1000.), ("Resonance", 0.)])]);
    assert!((quiet(&p, 1000.) + 12.04).abs() < 0.1);
}

#[test]
fn at_full_resonance_the_ladder_sings_in_tune_and_never_runs_away() {
    for hz in [110f32, 880., 5000.] {
        let set = [("Cutoff", hz), ("Resonance", 1.)];
        let mut x = vec![0f32; 48000 * 4];
        x[..2].fill(0.5);
        let y = render(&patch(vec![ladder(&set)]), &x);
        let loud = peak(&y[48000 * 3..]);
        assert!(loud > 0.05 && loud < 2., "{hz} {loud}");
        let level = |c: f64| tone(&y, hz as f64 * 2f64.powf(c / 1200.), 30000..90000).0;
        let best = (-100..=100).map(|c| c as f64 * 2.);
        let cents = best.max_by(|a, b| level(*a).total_cmp(&level(*b))).unwrap();
        measure!("ladder sings {cents:+.0} cents from a cutoff of {hz} Hz, at {loud:.2}");
        assert!(cents.abs() < 12., "{hz} {cents}");
    }
    // Every corner of its settings with a loud signal.
    let x: Vec<f32> = noise(6000).iter().map(|v| v * 20.).collect();
    for cut in [20., 200., 20000.] {
        for resonance in [0., 1.] {
            for drive in [0., 36.] {
                for mode in 0..4 {
                    let set = [
                        ("Cutoff", cut),
                        ("Resonance", resonance),
                        ("Drive", drive),
                        ("Mode", mode as f32),
                        ("LFO", 5.),
                        ("LFO rate", 20.),
                        ("Envelope", -5.),
                        ("Attack", 0.1),
                    ];
                    let y = render(&patch(vec![ladder(&set)]), &x);
                    assert!(peak(&y) < 40., "{set:?} {}", peak(&y));
                }
            }
        }
    }
}

#[test]
fn keys_envelope_and_waves_move_the_cutoff() {
    // The level of the input opens it by as many octaves as set.
    let open = |set: &[(&str, f32)], level: f32| {
        let p = patch(vec![ladder(set)]);
        let x = sine(2000., level, 48000);
        db(rms(&render(&p, &x)[48000..]) / rms(&x[48000..]))
    };
    let set = [("Cutoff", 250.), ("Envelope", 4.), ("Resonance", 0.)];
    assert!(open(&set, 0.8) > open(&set, 0.01) + 30.);
    // The latest key moves it by its distance from middle C.
    let set = [("Cutoff", 500.), ("Key track", 1.), ("Resonance", 0.)];
    let p = patch(vec![ladder(&set)]);
    assert!(p.follows());
    let at = |key: Option<u8>| {
        let mut rack = Rack::new(&p, 120).unwrap();
        let mut y = sine(1000., 0.01, 24000);
        let x = y.clone();
        for (i, b) in y.chunks_mut(512).enumerate() {
            if let (0, Some(key)) = (i, key) {
                rack.play(&[(0, key, 100)]);
            }
            rack.process(b, i as u64 * 256);
        }
        db(rms(&y[24000..]) / rms(&x[24000..]))
    };
    assert!((at(None) - at(Some(60))).abs() < 0.01);
    let want = |hz: f32| {
        let (re, im) = filters::ladder_at(1000., hz, 0., 0, Rate::FILE);
        db(re.hypot(im))
    };
    assert!((at(Some(72)) - want(1000.)).abs() < 0.1, "{}", at(Some(72)));
    assert!((at(Some(84)) - want(2000.)).abs() < 0.1);
    // A beat of the song is a cycle, wherever the block begins.
    let set = [
        ("Cutoff", 1000.),
        ("LFO", 3.),
        ("LFO sync", 1.),
        ("LFO beats", 1.),
        ("Resonance", 0.),
    ];
    let mut rack = Rack::new(&patch(vec![ladder(&set)]), 120).unwrap();
    let mut y = sine(1000., 0.01, 48000);
    for (i, b) in y.chunks_mut(512).enumerate() {
        rack.process(b, i as u64 * 256);
    }
    let level = |from: usize| rms(&y[from * 2..(from + 480) * 2]);
    for beat in 0..2 {
        let from = beat * 24000;
        assert!(level(from + 5760) > 4. * level(from + 17760), "{beat}");
    }
}

#[test]
fn the_comb_is_in_tune_and_its_page_draws_it() {
    // A struck comb rings at its note.
    for (key, damping) in [(33., 0.1), (57., 0.4), (81., 0.2), (93., 0.)] {
        let set = [
            ("Tune by", 1.),
            ("Note", key),
            ("Feedback", 0.99),
            ("Damping", damping),
            ("Output", 0.),
        ];
        let mut x = vec![0f32; 48000 * 2];
        x[..2].fill(1.);
        let y = render(&patch(vec![named(Kind::Comb, &set)]), &x);
        let hz = 440. * 2f64.powf((key as f64 - 69.) / 12.);
        let level = |c: f64| tone(&y, hz * 2f64.powf(c / 1200.), 2000..40000).0;
        let best = (-60..=60).map(f64::from);
        let cents = best.max_by(|a, b| level(*a).total_cmp(&level(*b))).unwrap();
        assert!(cents.abs() <= 3., "{key} {cents}");
    }
    for set in [
        &[("Frequency", 500.), ("Feedback", 0.8)][..],
        &[("Frequency", 500.), ("Feedback", -0.6), ("Damping", 0.6)],
        &[
            ("Frequency", 480.),
            ("Feedback", 0.),
            ("Feed-forward", 1.),
            ("Damping", 0.),
        ],
    ] {
        let mut m = named(Kind::Comb, set);
        m.params[9] = 0.;
        let p = m.params.clone();
        let h = spectrum(&patch(vec![m]), 48000);
        for hz in [120., 250., 500., 760., 1000., 2100.] {
            let (got, want) = (db(h(hz)), filters::comb_db(&p, hz, Rate::FILE));
            assert!(
                (got - want).abs() < 0.4 || want < -30.,
                "{set:?} {hz}: {got} {want}"
            );
        }
    }
    // Only forward, it cancels between its teeth.
    let set = [
        ("Frequency", 480.),
        ("Feedback", 0.),
        ("Feed-forward", 1.),
        ("Damping", 0.),
        ("Output", 0.),
    ];
    let h = spectrum(&patch(vec![named(Kind::Comb, &set)]), 8000);
    assert!((db(h(480.)) - 6.02).abs() < 0.1 && db(h(240.)) < -40.);
}

#[test]
fn a_pair_runs_in_a_row_or_side_by_side() {
    let pair = |set: &[(&str, f32)]| patch(vec![named(Kind::FilterPair, set)]);
    let nothing = [("1 Type", 0.), ("2 Type", 0.)];
    let x = noise(3000);
    assert_eq!(render(&pair(&nothing), &x), x);
    let both = [
        ("1 Type", 1.),
        ("1 Cutoff", 2000.),
        ("1 Resonance", 0.),
        ("2 Type", 2.),
        ("2 Cutoff", 500.),
        ("2 Resonance", 0.),
    ];
    for types in [[1., 2.], [3., 4.], [6., 2.], [5., 1.]] {
        for side in [0., 0.5, 1.] {
            let mut m = named(Kind::FilterPair, &both);
            (
                m.params[filters::HEAD],
                m.params[filters::HEAD + filters::EACH],
            ) = (types[0], types[1]);
            m.params[1] = side;
            m.params[filters::HEAD + 2] = 0.3;
            let q = m.params.clone();
            let p = patch(vec![m]);
            if types[0] == 5. && side > 0. {
                continue; // Drawn without the phase of the comb.
            }
            for hz in [100., 500., 1000., 2000., 6000.] {
                let (got, want) = (quiet(&p, hz as f32), filters::pair_db(&q, hz, Rate::FILE));
                assert!(
                    (got - want).abs() < 0.5 || want < -50.,
                    "{types:?} {side} {hz}: {got} {want}"
                );
            }
        }
    }
    // One control moves both.
    let mut set = both.to_vec();
    set.push(("Move both", 1.));
    let up = pair(&set);
    let plain = pair(&both);
    assert!((quiet(&up, 2000.) - quiet(&plain, 1000.)).abs() < 0.2);
    // New shapes fade in.
    let mut rack = Rack::new(&plain, 120).unwrap();
    let mut y = sine(300., 0.25, 48000);
    for (i, b) in y.chunks_mut(512).enumerate() {
        if i > 20 && i % 10 == 0 {
            rack.set(0, filters::HEAD, (i / 10 % 7) as f32);
        }
        rack.process(b, i as u64 * 256);
    }
    let left: Vec<f32> = y.iter().step_by(2).skip(4000).copied().collect();
    let jump = left.windows(2).map(|w| (w[0] - w[1]).abs());
    assert!(jump.fold(0f32, f32::max) < 0.04);
}

#[test]
fn an_envelope_can_come_from_the_side_chain() {
    let set = [
        ("Cutoff", 200.),
        ("Envelope", 5.),
        ("Envelope of", 1.),
        ("Resonance", 0.),
    ];
    let p = patch(vec![ladder(&set)]);
    assert!(p.listens());
    let run = |key: f32| {
        let mut rack = Rack::new(&p, 120).unwrap();
        let mut y = sine(2000., 0.1, 24000);
        for (i, b) in y.chunks_mut(512).enumerate() {
            rack.hear(&vec![key; b.len()]);
            rack.process(b, i as u64 * 256);
        }
        rms(&y[24000..])
    };
    assert!(run(1.) > 30. * run(0.));
}

/// Each filter of the pair can be one of three characters in the place of its
/// type, comes in without a click, and is drawn as it sounds.
#[test]
fn a_pair_has_three_characters() {
    let pair = |set: &[(&str, f32)]| patch(vec![named(Kind::FilterPair, set)]);
    let set = |c: f32, edge: f32| {
        [
            ("1 Type", 0.),
            ("1 Cutoff", 1500.),
            ("1 Resonance", 0.5),
            ("1 Character", c),
            ("1 Edge", edge),
            ("2 Type", 2.),
            ("2 Cutoff", 200.),
        ]
    };
    for c in 1..4 {
        for edge in [0., 0.4, 1.] {
            let p = pair(&set(c as f32, edge));
            let q = p.modules[0].params.clone();
            for hz in [100., 400., 1000., 2000., 6000.] {
                let (got, want) = (quiet(&p, hz as f32), filters::pair_db(&q, hz, Rate::FILE));
                assert!((got - want).abs() < 0.5, "{c} {edge} {hz}: {got} {want}");
            }
        }
    }
    // Without a character the edge does nothing, and the type takes no part
    // with one.
    let x = noise(3000);
    let play = |set: &[(&str, f32)]| render(&pair(set), &x);
    assert_eq!(play(&[]), play(&[("1 Edge", 0.9), ("2 Edge", 0.1)]));
    let fizz = |kind: f32| play(&[("1 Character", 1.), ("1 Type", kind)]);
    assert_eq!(fizz(0.), fizz(5.));
    // Silence stays silence, at every setting.
    let still = vec![0.; 4000];
    for c in 1..4 {
        let all = [("1 Character", c as f32), ("1 Resonance", 1.), ("1 Drive", 36.), ("1 Edge", 1.)];
        assert_eq!(render(&pair(&all), &still), still);
        assert!(render(&pair(&all), &x).iter().all(|y| y.abs() < 16.));
    }
    let mut rack = Rack::new(&pair(&[("1 Cutoff", 2000.)]), 120).unwrap();
    let mut y = sine(300., 0.1, 48000);
    for (i, b) in y.chunks_mut(512).enumerate() {
        if i > 20 && i % 10 == 0 {
            rack.set(0, filters::character(0), (i / 10 % 4) as f32);
        }
        rack.process(b, i as u64 * 256);
    }
    let left: Vec<f32> = y.iter().step_by(2).skip(4000).copied().collect();
    let jump = left.windows(2).map(|w| (w[0] - w[1]).abs());
    assert!(jump.fold(0f32, f32::max) < 0.04);
}
