// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

/// Gain of a Butterworth low-pass of an order, in dB.
fn butter(order: i32, f: f64) -> f64 {
    -10. * (1. + f.powi(2 * order)).log10()
}
#[test]
fn slopes_are_butterworth_filters() {
    for (slope, order) in [1, 2, 3, 4, 6, 8].into_iter().enumerate() {
        let set = [("Cutoff", 1000.), ("Slope", slope as f32)];
        let low = |hz| gain_of(Kind::Slopes, &set, 0, hz);
        close(low(20.), 0., 0.05, "low end");
        close(low(1000.), -3.01, 0.05, "corner");
        close(low(500.), butter(order, 0.5), 0.1, "octave below");
        let far = butter(order, 2.);
        close(low(2000.), far, 0.03 * far.abs() + 0.1, "octave above");
        let set = [set[0], set[1], ("Mode", 1.)];
        let high = |hz| gain_of(Kind::Slopes, &set, 0, hz);
        close(high(12000.), 0., 0.05, "high end");
        close(high(1000.), -3.01, 0.05, "corner");
        close(high(500.), far, 0.03 * far.abs() + 0.1, "octave below");
    }
}
#[test]
fn mixed_poles_make_every_kind() {
    // One pole is 1/(1+s), where s is i at the cutoff.
    let want = |mode: usize, f: f64| -> f64 {
        type C = (f64, f64);
        let mul = |a: C, b: C| (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0);
        let d = 1. + f * f;
        let p: C = (1. / d, -f / d);
        let h: C = (f * f / d, f / d);
        let pow = |x: C, n: usize| (0..n).fold((1., 0.), |a, _| mul(a, x));
        let of = |low: usize, high: usize, k: f64| {
            let y = mul(pow(p, low), pow(h, high));
            (y.0 * k, y.1 * k)
        };
        let y = match mode {
            0..=3 => of(mode + 1, 0, 1.),
            4..=7 => of(0, mode - 3, 1.),
            8 => of(1, 1, 2.),
            9 => of(2, 2, 4.),
            10 => of(3, 1, 3.),
            11 => of(1, 3, 3.),
            12 => (
                (1. - f * f) / d.powi(2) * (1. - f * f),
                -(1. - f * f) / d.powi(2) * 2. * f,
            ),
            13 => {
                let notch = (
                    (1. - f * f) / d.powi(2) * (1. - f * f),
                    -(1. - f * f) / d.powi(2) * 2. * f,
                );
                mul(notch, p)
            }
            _ => {
                let one = (1. - 2. * p.0, -2. * p.1);
                let all = pow(one, 3);
                ((1. + all.0) / 2., all.1 / 2.)
            }
        };
        20. * y.0.hypot(y.1).max(1e-9).log10()
    };
    for mode in 0..15 {
        let set = [("Cutoff", 1000.), ("Mode", mode as f32)];
        for hz in [100., 400., 1000., 2100., 5000.] {
            // Warped by the sample rate, high cutoffs move a little.
            let t = |f: f64| (std::f64::consts::PI * f / 48000.).tan();
            let want = want(mode, t(hz) / t(1000.));
            let is = gain_of(Kind::PoleMix, &set, 0, hz);
            if want > -60. {
                close(is, want, 0.1, &format!("mode {mode} at {hz}"));
            } else {
                assert!(is < -55., "mode {mode} at {hz}: {is}");
            }
        }
    }
}
#[test]
fn sallen_keys_have_the_poles_they_say() {
    let t = |f: f64| (std::f64::consts::PI * f / 48000.).tan();
    for (model, order, high) in [(0, 2, false), (1, 4, false), (2, 2, true), (3, 4, true)] {
        let set = [("Cutoff", 1000.), ("Model", model as f32)];
        for hz in [250., 500., 1000., 2000., 4000.] {
            let f = t(hz) / t(1000.);
            let want = butter(order, if high { 1. / f } else { f });
            let is = gain_of(Kind::SallenKey, &set, 0, hz);
            close(is, want, 0.15, &format!("model {model} at {hz}"));
        }
        // Resonance lifts the corner.
        let more = [set[0], set[1], ("Resonance", 0.8)];
        assert!(gain_of(Kind::SallenKey, &more, 0, 1000.) > 5.);
    }
    let band = [("Cutoff", 1000.), ("Model", 4.)];
    close(gain_of(Kind::SallenKey, &band, 0, 1000.), 0., 0.1, "band");
    close(gain_of(Kind::SallenKey, &band, 0, 100.), -14.1, 0.3, "band");
    // Pushed, every way of clipping holds the level.
    for clip in 0..3 {
        let set = [("Drive", 36.), ("Resonance", 1.), ("Clips", clip as f32)];
        let y = through(Kind::SallenKey, &set, &tone(200., 48000));
        assert!(
            peak(&y) < 12. && peak(&y[40000..]) > 0.5,
            "{clip}: {}",
            peak(&y)
        );
    }
}
#[test]
fn ladders_and_driven_filters_fall_and_sing() {
    let set = [("Cutoff", 1000.), ("Warmth", 0.)];
    let warm = |hz| gain_of(Kind::WarmLadder, &set, 0, hz);
    close(warm(50.), 0., 0.3, "low end");
    // Four equal poles: 12 dB down at the cutoff, 24 dB an octave after it.
    close(warm(1000.), -12., 1., "corner");
    let fall = warm(4000.) - warm(8000.);
    assert!((20. ..27.).contains(&fall), "{fall}");
    // With all of its resonance it sings near the cutoff, at its own level.
    let mut x = vec![0.; 96000];
    x[0] = 0.5;
    for (kind, hz) in [
        (Kind::WarmLadder, 1000.),
        (Kind::DriveSvf, 1000.),
        (Kind::PoleMix, 1000.),
    ] {
        let set = [("Cutoff", hz), ("Resonance", 1.)];
        let y = through(kind, &set, &x);
        let end = &y[72000..];
        assert!(
            peak(end) > 0.02 && peak(end) < 6.,
            "{kind:?}: {}",
            peak(end)
        );
        let found = cycles(end);
        assert!((found / hz - 1.).abs() < 0.06, "{kind:?} sings at {found}");
    }
    // The four outputs of the driven filter are those of a clean one while it
    // is not driven.
    for (output, hz, want) in [
        (0, 50., 0.),
        (1, 1000., -3.01),
        (2, 15000., 0.),
        (3, 50., 0.),
    ] {
        let is = gain_of(Kind::DriveSvf, &[("Cutoff", 1000.)], output, hz);
        close(is, want, 0.2, &format!("output {output}"));
    }
}
#[test]
fn cutoffs_follow_sound_without_running_away() {
    let hiss: Vec<f32> = noise(24000).iter().step_by(2).map(|v| v * 4.).collect();
    for kind in [
        Kind::PoleMix,
        Kind::WarmLadder,
        Kind::SallenKey,
        Kind::DriveSvf,
        Kind::Slopes,
        Kind::Nodes,
        Kind::Peaks,
        Kind::LoopFilter,
        Kind::Smear,
    ] {
        let full = [("Resonance", 1.), ("Drive", 36.)];
        let has = |s: &&(&str, f32)| kind.info().params.iter().any(|p| p.name == s.0);
        let set: Vec<_> = full.iter().filter(has).copied().collect();
        let y = both(kind, &set, &hiss, &hiss[5000..]);
        // Only what the driven filter leaves as it is may be that loud.
        let most = if kind == Kind::DriveSvf { RAIL } else { 60. };
        assert!(
            y.iter().all(|v| v.is_finite()) && peak(&y) <= most,
            "{kind:?}"
        );
        assert!(rms(&y) > 1e-3, "{kind:?}");
    }
}
#[test]
fn gates_of_light_open_and_ring_shut() {
    let mut gate = vec![0.; 48000];
    gate[4800..9600].fill(1.);
    let hum = tone(3000., 48000);
    let play = |mode: f32| {
        let set = [("Mode", mode), ("Decay", 200.)];
        both(Kind::PassGate, &set, &hum, &gate)
    };
    for mode in [0., 1.] {
        let y = play(mode);
        assert_eq!(peak(&y[..4800]), 0.);
        assert!(
            peak(&y[9000..9600]) > 0.9,
            "{mode}: {}",
            peak(&y[9000..9600])
        );
        // 200 ms later little is left, and at last nothing.
        let late = peak(&y[9600 + 9600..9600 + 9700]);
        assert!(late < 0.1 && (late > 1e-3 || mode == 0.), "{mode}: {late}");
        assert_eq!(peak(&y[44000..]), 0.);
    }
    // As a filter only, low tones still pass while it is shut.
    let set = [("Mode", 2.)];
    let shut = vec![0.; 48000];
    let low = both(Kind::PassGate, &set, &tone(20., 48000), &shut);
    let high = both(Kind::PassGate, &set, &tone(5000., 48000), &shut);
    assert!(peak(&low[24000..]) > 0.7 && peak(&high[24000..]) < 0.01);
}
#[test]
fn copies_lie_a_quarter_turn_apart() {
    for hz in [60., 440., 5000., 15000.] {
        let b = Bench::new(Kind::Quadrature, &[], &[0], &[]);
        let x = tone(hz, 48000);
        let [size, _] = b.run(2, &x, &[]);
        for v in &size[24000..] {
            near(*v, 1., 0.015);
        }
        // The angle moves on by one turn for each cycle.
        let [angle, _] = b.run(3, &x, &[]);
        let turned: f32 = angle[24000..]
            .windows(2)
            .map(|w| {
                let d = w[1] - w[0];
                d - d.round()
            })
            .sum();
        near(turned.abs(), hz * 0.5, hz * 2e-4 + 0.05);
    }
}
#[test]
fn smears_keep_the_level_and_spread_the_time() {
    let set = [("Stages", 24.), ("Centre", 1000.)];
    let b = Bench::new(Kind::Smear, &set, &[0], &[]);
    let [y, _] = b.run(0, &click(24000, 1.), &[]);
    for hz in [50., 500., 1000., 5000., 15000.] {
        close(size(answer(&y, hz)), 0., 0.05, "level");
    }
    let energy: f32 = y.iter().map(|v| v * v).sum();
    near(energy, 1., 1e-3);
    // The part around the centre comes late.
    let late: f32 = y[48..].iter().map(|v| v * v).sum();
    assert!(late > 0.05 && peak(&y) < 0.9, "{late}");
}
/// What the three filters with a character of their own have in common: a
/// low-pass that is flat without its extras, and extras that add peaks.
#[test]
fn characters_are_low_passes_with_peaks() {
    let still = [("Cutoff", 1000.), ("Feedback", 0.), ("Spread", 0.)];
    let loops = |set: &[(&str, f32)], hz| gain_of(Kind::LoopFilter, set, 0, hz);
    close(loops(&still[..2], 50.), 0., 0.1, "loop filter");
    assert!(loops(&still[..2], 8000.) < -30.);
    for nature in 0..3 {
        let set = [
            ("Cutoff", 2000.),
            ("Feedback", 0.6),
            ("Loop", 700.),
            ("Nature", nature as f32),
        ];
        let off = [("Cutoff", 2000.), ("Feedback", 0.), ("Loop", 700.)];
        let most = (1..60)
            .map(|k| k as f64 * 50.)
            .map(|hz| loops(&set, hz) - loops(&off, hz))
            .fold(f64::MIN, f64::max);
        assert!(most > 3., "nature {nature}: {most}");
    }
    let nodes = |set: &[(&str, f32)], hz| gain_of(Kind::Nodes, set, 0, hz);
    let set = [("Cutoff", 800.), ("Spread", 0.4), ("Feedback", 0.5)];
    let turned = [set[0], set[1], set[2], ("Turn", 0.8)];
    let differ = (1..40)
        .map(|k| k as f64 * 60.)
        .any(|hz| (nodes(&set, hz) - nodes(&turned, hz)).abs() > 3.);
    assert!(differ && nodes(&set, 12000.) < -30.);
    // The peaks move with brightness, and past the cutoff.
    let peaks = |bright: f32| {
        let set = [("Cutoff", 500.), ("Resonance", 0.8), ("Bright", bright)];
        let level = |hz| gain_of(Kind::Peaks, &set, 0, hz);
        level(500. * 2f64.powf(1.6))
    };
    assert!(peaks(1.) > peaks(-1.) + 10., "{} {}", peaks(1.), peaks(-1.));
}
