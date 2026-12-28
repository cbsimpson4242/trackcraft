// SPDX-License-Identifier: GPL-3.0-or-later
//! What the crusher, the frequency shifter, the saturator and the two larger
//! filters can do beyond their first form.
use super::*;

fn near(got: f64, want: f64, by: f64) {
    assert!((got - want).abs() < by, "{got} is not {want}");
}
/// Render with one note held from the start on.
fn keyed(m: &Module, key: u8, x: &[f32]) -> Vec<f32> {
    let mut rack = Rack::new(&patch(vec![m.clone()]), 120).unwrap();
    rack.play(&[(0, key, 100)]);
    let mut y = x.to_vec();
    for (i, b) in y.chunks_mut(512).enumerate() {
        rack.process(b, i as u64 * 256);
    }
    y
}

#[test]
fn a_crusher_in_tune_adds_only_overtones_of_the_note() {
    // A tone at the pitch of the key, sampled a few times a cycle.
    let hz = 440. * ((57f64 - 69.) / 12.).exp2();
    let x = sine(hz as f32, 0.7, 96_000);
    let set = [("Bits", 16.), ("Clock by", 1.), ("Per cycle", 6.)];
    let y = keyed(&named(Kind::Crusher, &set), 57, &x);
    let at = |y: &[f32], hz: f64| tone(y, hz, 9600..96_000).0;
    // Images on both sides of the clock, five and seven times the note.
    assert!(
        at(&y, hz * 5.) > 0.08 && at(&y, hz * 7.) > 0.05,
        "{}",
        at(&y, hz * 5.)
    );
    let odd: f64 = (0..60).map(|k| at(&y, hz * (k as f64 + 0.5)).powi(2)).sum();
    assert!(db(odd.sqrt() / 0.7) < -55., "{}", db(odd.sqrt() / 0.7));
    // Another key brings another clock, and without a note Rate counts.
    let other = keyed(&named(Kind::Crusher, &set), 58, &x);
    assert!(at(&other, hz * 5.) < 0.02);
    let free = [("Bits", 16.), ("Clock by", 1.), ("Rate", 1320.)];
    let y = render(&patch(vec![named(Kind::Crusher, &free)]), &x);
    assert!(at(&y, 1100.) > 0.08);
}

#[test]
fn a_crusher_rounds_in_several_ways() {
    let set = |more: &[(&str, f32)]| {
        let mut all = vec![("Bits", 4.), ("Rate", 48_000.)];
        all.extend(more);
        named(Kind::Crusher, &all)
    };
    // A slow ramp through all steps, an eighth apart.
    let x: Vec<f32> = (0..9600).flat_map(|i| [i as f32 / 4800. - 1.; 2]).collect();
    let each = |m: Module, f: fn(f32) -> f32| {
        let y = render(&patch(vec![m]), &x);
        for (i, (y, x)) in y.iter().zip(&x).enumerate().skip(200) {
            assert!((y - f(x * 8.) / 8.).abs() < 1e-6, "{i} {x}: {y}");
        }
    };
    each(set(&[]), f32::round);
    each(set(&[("Rounding", 1.)]), f32::floor);
    each(set(&[("Rounding", 2.)]), f32::trunc);
    // A tone smaller than half a step is lost, unless there is noise with it.
    let quiet = sine(1000., 0.04, 48_000);
    let still = render(&patch(vec![set(&[])]), &quiet);
    assert!(peak(&still) == 0.);
    let y = render(&patch(vec![set(&[("Dither", 1.)])]), &quiet);
    let level = tone(&y, 1000., 4800..48_000).0;
    assert!((level - 0.04).abs() < 0.004, "{level}");
    // Louder ones have no overtones with it.
    let loud = sine(1000., 0.2, 48_000);
    let third = |m: Module| {
        let y = render(&patch(vec![m]), &loud);
        db(tone(&y, 3000., 4800..48_000).0 / tone(&y, 1000., 4800..48_000).0)
    };
    let (plain, noisy) = (third(set(&[])), third(set(&[("Dither", 1.)])));
    assert!(noisy < plain - 10. && noisy < -35., "{plain} {noisy}");
    // Silence stays silent.
    let y = render(&patch(vec![set(&[("Dither", 1.)])]), &vec![0.; 19_200]);
    assert!(y.iter().all(|v| *v == 0.));
}

#[test]
fn a_crusher_bends_before_it_rounds_and_mutes_what_is_quiet() {
    let set = |more: &[(&str, f32)]| {
        let mut all = vec![("Bits", 16.), ("Rate", 48_000.)];
        all.extend(more);
        patch(vec![named(Kind::Crusher, &all)])
    };
    let x: Vec<f32> = (0..9600).flat_map(|i| [i as f32 / 4800. - 1.; 2]).collect();
    let wrap = |v: f32| (v + 1.).rem_euclid(2.) - 1.;
    let fold = |v: f32| if v > 1. { 2. - v } else { v.max(-2. - v) };
    let shapes: [&dyn Fn(f32) -> f32; 5] =
        [&|v| v.tanh(), &|v| v.clamp(-1., 1.), &fold, &wrap, &|v| {
            v.max(0.)
        }];
    for (i, f) in shapes.into_iter().enumerate() {
        let y = render(&set(&[("Shaper", i as f32 + 1.), ("Drive", 6.)]), &x);
        for (y, x) in y.iter().zip(&x).skip(200) {
            let want = f(x * amp(6.));
            // Where it jumps, either side will do.
            let near = (y - want).abs() < 1e-4 || i == 3 && (want.abs() - 1.).abs() < 1e-3;
            assert!(near, "{i} {x}: {y} {want}");
        }
    }
    // Loud, quiet and loud again.
    let mut x = sine(500., 0.5, 48_000);
    x[24_000..72_000].iter_mut().for_each(|v| *v *= 0.02);
    let y = render(&set(&[("Gate", -20.)]), &x);
    assert!(peak(&y[12_000..23_000]) > 0.49);
    assert!(peak(&y[48_000..72_000]) < 1e-5);
    assert!(peak(&y[74_000..]) > 0.49);
    let y = render(&set(&[("Gate", -45.)]), &x);
    assert!(peak(&y[48_000..72_000]) > 0.009);
}

#[test]
fn a_shifter_turns_in_time_with_the_song() {
    let shift = |hz: f32, beats: f32| {
        named(
            Kind::FreqShift,
            &[("Shift", hz), ("Sync", 1.), ("Beats", beats)],
        )
    };
    // A quarter beat at 120 is eight hertz, and the sign is kept.
    let x = sine(1000., 0.5, 96_000);
    for (hz, want) in [(300., 1008.), (-300., 992.)] {
        let y = render(&patch(vec![shift(hz, 0.25)]), &x);
        near(tone(&y, want, 24_000..96_000).0, 0.5, 0.01);
        assert!(tone(&y, 1000., 24_000..96_000).0 < 0.01);
    }
    // With the dry sound a tone comes and goes once in four beats, at the same
    // place of the song wherever playback begins.
    let mut m = shift(1., 4.);
    m.params[0] = 0.5;
    let play = |from: u64| {
        let mut rack = Rack::new(&patch(vec![m.clone()]), 120).unwrap();
        let mut y = sine(1000., 0.5, 240_000)[from as usize * 2..].to_vec();
        for (i, b) in y.chunks_mut(512).enumerate() {
            rack.process(b, from + i as u64 * 256);
        }
        move |frame: u64| rms(&y[(frame - from) as usize * 2..][..960])
    };
    let (a, b) = (play(0), play(48_000));
    let levels: Vec<f64> = (0..200).map(|i| a(100_000 + i * 480)).collect();
    let (low, high) = levels
        .iter()
        .fold((9f64, 0f64), |m, v| (m.0.min(*v), m.1.max(*v)));
    assert!(high > 0.33 && low < 0.02, "{low} {high}");
    for frame in (100_000..200_000).step_by(4800) {
        assert!((a(frame) - b(frame)).abs() < 5e-3, "{frame}");
        assert!((a(frame) - a(frame + 24_000)).abs() > 1e-3 || a(frame) > 0.2);
    }
}

#[test]
fn a_shifter_with_a_delay_in_its_loop_climbs_from_echo_to_echo() {
    // A short tone comes back every quarter second, a hundred hertz higher.
    for set in [
        &[("Loop delay", 250.)][..],
        &[("Loop sync", 1.), ("Loop beats", 0.5)][..],
    ] {
        let mut all = vec![("Shift", 100.), ("Feedback", 0.5)];
        all.extend(set);
        let mut x = sine(1000., 0.5, 48_000);
        x[9600..].fill(0.);
        let y = render(&patch(vec![named(Kind::FreqShift, &all)]), &x);
        for round in 0..3 {
            let from = 12_000 * round;
            let hz = 1100. + 100. * round as f64;
            let got = tone(&y, hz, from + 500..from + 4500).0;
            near(got, 0.5f64.powi(round as i32 + 1), 0.02);
            assert!(
                rms(&y[(from + 7000) * 2..(from + 11_500) * 2]) < 2e-3,
                "{round}"
            );
        }
    }
}

#[test]
fn a_saturator_treats_quiet_and_loud_parts_apart() {
    let set = |more: &[(&str, f32)]| {
        let mut all = vec![
            ("Output", 0.),
            ("Levels", 1.),
            ("Cross level", -20.),
            ("Oversample", 0.),
        ];
        all.extend(more);
        named(Kind::Saturator, &all)
    };
    let level = |m: &Module, x: f32| {
        let y = render(&patch(vec![m.clone()]), &sine(500., x, 24_000));
        db(tone(&y, 500., 4800..24_000).0 / x as f64)
    };
    // The quiet part gets its own drive, whatever the loud part gets.
    for drive in [0., 24.] {
        let m = set(&[("Quiet drive", 6.), ("Drive", drive)]);
        let got = level(&m, 0.01);
        assert!((got - 6.).abs() < 0.4, "{drive} {got}");
        let m = set(&[("Quiet drive", -12.), ("Drive", drive)]);
        assert!((level(&m, 0.01) + 12.).abs() < 0.4);
    }
    // And the loud part its own, so that the peaks are what changes.
    let (mild, hard) = (set(&[("Drive", 0.)]), set(&[("Drive", 24.), ("Curve", 3.)]));
    assert!((level(&mild, 0.01) - level(&hard, 0.01)).abs() < 0.05);
    assert!((level(&mild, 0.8) - level(&hard, 0.8)).abs() > 1.);
    let third = |m: &Module, x: f32| {
        let y = render(&patch(vec![m.clone()]), &sine(500., x, 24_000));
        db(tone(&y, 1500., 4800..24_000).0 / tone(&y, 500., 4800..24_000).0)
    };
    assert!(third(&hard, 0.01) < -60. && third(&hard, 0.8) > -20.);
    // With both parts left as they are, nothing much happens to the wave.
    let still = set(&[("Drive", 0.), ("Curve", 3.), ("Quiet curve", 3.)]);
    assert!(level(&still, 0.5).abs() < 0.05 && third(&still, 0.5) < -80.);
    // Between one and two levels it turns without a click.
    let m = named(Kind::Saturator, &[("Drive", 12.), ("Quiet drive", 6.)]);
    let mut rack = Rack::new(&patch(vec![m]), 120).unwrap();
    let mut y = sine(110., 0.25, 48_000);
    for (i, b) in y.chunks_mut(240).enumerate() {
        if i % 50 == 25 {
            rack.set(0, 8, (i / 50 % 2) as f32);
        }
        rack.process(b, i as u64 * 120);
    }
    let left: Vec<f32> = y.iter().step_by(2).skip(1000).copied().collect();
    let bend = left.windows(3).map(|w| (w[2] - 2. * w[1] + w[0]).abs());
    let most = bend.fold(0f32, f32::max);
    assert!(most < 0.01, "{most}");
}

#[test]
fn a_shaper_bends_before_or_behind_a_filter() {
    // Third overtone of a tone that lies under the cutoff while it does not.
    let third = |kind: Kind, set: &[(&str, f32)]| {
        let mut all = match kind {
            Kind::Ladder => vec![("Cutoff", 800.), ("Resonance", 0.)],
            _ => vec![
                ("1 Type", 1.),
                ("1 Cutoff", 800.),
                ("1 Resonance", 0.),
                ("2 Type", 0.),
            ],
        };
        all.extend(set);
        let y = render(&patch(vec![named(kind, &all)]), &sine(500., 0.7, 48_000));
        db(tone(&y, 1500., 24_000..48_000).0 / tone(&y, 500., 24_000..48_000).0)
    };
    for kind in [Kind::Ladder, Kind::FilterPair] {
        let after = if kind == Kind::Ladder { 1. } else { 2. };
        let clean = third(kind, &[]);
        let drive = ("Shape drive", 18.);
        let (before, behind) = (
            third(kind, &[("Shaper", 3.), drive]),
            third(kind, &[("Shaper", 3.), drive, ("Shaper at", after)]),
        );
        assert!(
            clean < before - 20. && before < behind - 6.,
            "{clean} {before} {behind}"
        );
        // Every shape leaves its own mark, and none of them a constant.
        let mut seen: Vec<Vec<f32>> = vec![];
        for shape in 0..7 {
            let m = named(kind, &[("Shaper", shape as f32), drive]);
            assert_eq!(m.latency(), 0);
            let y = render(&patch(vec![m]), &sine(300., 0.5, 96_000));
            assert!(
                peak(&y) < 4. && rms(&y[48_000..]) > 0.05,
                "{kind:?} {shape}"
            );
            let mean = y[96_000..].iter().sum::<f32>() / 96_000.;
            assert!(mean.abs() < 0.01, "{kind:?} {shape} {mean}");
            assert!(seen.iter().all(|s| *s != y));
            seen.push(y);
        }
    }
    // In the pair, between is behind the first filter and before the second.
    let set = |at: f32| {
        [
            ("1 Cutoff", 800.),
            ("1 Resonance", 0.),
            ("2 Type", 1.),
            ("2 Cutoff", 800.),
            ("2 Resonance", 0.),
            ("Shaper", 3.),
            ("Shape drive", 18.),
            ("Shaper at", at),
        ]
    };
    let [a, b, c] = [0., 1., 2.].map(|at| third(Kind::FilterPair, &set(at)));
    assert!(a < b - 6. && b < c - 6., "{a} {b} {c}");
    // It comes, goes and moves without a click.
    for kind in [Kind::Ladder, Kind::FilterPair] {
        let at = kind.first();
        let mut rack = Rack::new(&patch(vec![with(kind, &[])]), 120).unwrap();
        let mut y = sine(110., 0.25, 60_000);
        for (i, b) in y.chunks_mut(240).enumerate() {
            if i % 25 == 12 {
                let n = i / 25;
                rack.set(0, at, (n * 5 % 5) as f32 + (n % 2) as f32);
                rack.set(0, at + 2, (n / 2 % 2) as f32);
            }
            rack.process(b, i as u64 * 120);
        }
        let left: Vec<f32> = y.iter().step_by(2).skip(1000).copied().collect();
        let bend = left.windows(3).map(|w| (w[2] - 2. * w[1] + w[0]).abs());
        let most = bend.fold(0f32, f32::max);
        assert!(most < 0.01, "{kind:?} {most}");
    }
}

/// Everything that is no overtone of a tone, against the tone, in decibels.
fn folded(m: &Module, hz: f64, level: f32) -> f64 {
    let y = render(&patch(vec![m.clone()]), &sine(hz as f32, level, 48_000));
    let own = tone(&y, hz, 24_000..48_000).0;
    // Overtones above half the rate come back mirrored.
    let mut worst = 0f64;
    for k in 2..40 {
        let up = hz * k as f64;
        let at = (up + 24_000.).rem_euclid(48_000.) - 24_000.;
        let real =
            (1..40).any(|n| (hz * n as f64 - at.abs()).abs() < 30. && hz * (n as f64) < 24_000.);
        if up > 24_000. && !real && (40. ..15_000.).contains(&at.abs()) {
            worst = worst.max(tone(&y, at.abs(), 24_000..48_000).0);
        }
    }
    db(worst / own)
}
#[test]
fn shapers_keep_what_folds_back_low() {
    // At a moderate level. The shapers answer at once, at twice the rate.
    let mut m = named(
        Kind::Ladder,
        &[("Cutoff", 20_000.), ("Resonance", 0.), ("Shaper", 1.)],
    );
    m.params[Kind::Ladder.first() + 1] = 6.;
    let soft = folded(&m, 3010., 0.5);
    measure!("shaper of the filters, soft: folded tones at {soft:.1} dB");
    assert!(soft < -50., "{soft}");
    for (factor, most) in [(0., -25.), (1., -40.), (2., -50.)] {
        let set = [
            ("Levels", 1.),
            ("Drive", 12.),
            ("Quiet drive", 6.),
            ("Oversample", factor),
        ];
        let got = folded(&named(Kind::Saturator, &set), 3010., 0.5);
        measure!("saturator with two levels, oversampling {factor}: {got:.1} dB");
        assert!(got < most, "{factor} {got}");
    }
}
