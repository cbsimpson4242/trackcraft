// SPDX-License-Identifier: GPL-3.0-or-later
use super::{
    super::eq::{Curve, View, BANDS, EACH, HEAD, SHAPE},
    *,
};

/// Gain of the analogue model in decibels, from its own transfer function.
fn analogue(kind: usize, hz: f64, f0: f64, gain: f64, q: f64) -> f64 {
    let x = hz / f0;
    let a = 10f64.powf(gain / 40.);
    // Numerator and denominator of a quadratic in s = jx.
    let size = |c2: f64, c1: f64, c0: f64| (c0 - c2 * x * x).hypot(c1 * x);
    let r = a.sqrt() / q;
    db(match kind {
        1 => size(1., a / q, 1.) / size(1., 1. / (a * q), 1.),
        2 => a * size(1., r, a) / size(a, r, 1.),
        3 => a * size(a, r, 1.) / size(1., r, a),
        6 => size(1., 0., 1.) / size(1., 1. / q, 1.),
        _ => size(0., 1. / q, 0.) / size(1., 1. / q, 1.),
    })
}
fn one(kind: usize, hz: f32, gain: f32, q: f32, slope: usize) -> Module {
    let mut m = with(Kind::EqPlus, &[]);
    for b in 0..BANDS {
        m.params[HEAD + b * EACH] = 0.;
    }
    m.params[HEAD..HEAD + 5].copy_from_slice(&[kind as f32, hz, gain, q, slope as f32]);
    m
}

#[test]
fn bands_follow_their_analogue_models_to_the_end_of_hearing() {
    let mut worst = [(0f64, String::new()), (0., String::new())];
    for kind in [1, 2, 3, 6, 7] {
        for f0 in [30., 200., 1000., 4000., 8000., 12000., 16000., 20000.] {
            for q in [0.3, 0.71, 1.4, 4., 12.] {
                for gain in [-18., -6., 6., 18.] {
                    if kind > 3 && gain != 6. || (kind == 2 || kind == 3) && q > 2. {
                        continue;
                    }
                    let c = Curve::new(&one(kind, f0 as f32, gain as f32, q as f32, 1).params, Rate::FILE);
                    for i in 0..=200 {
                        let hz = 20. * 1000f64.powf(i as f64 / 200.);
                        let want = analogue(kind, hz, f0, gain, q as f32 as f64);
                        let got = c.db(View::First, hz);
                        // Deep in a notch or skirt only the depth matters.
                        if want < -36. {
                            assert!(got < -30., "{kind} {f0} {q} {hz} {got}");
                            continue;
                        }
                        let error = (got - want).abs();
                        let slot = &mut worst[usize::from(hz > 16000.)];
                        if error > slot.0 {
                            let at = format!("type {kind} {f0} Hz {gain} dB Q {q} at {hz:.0} Hz");
                            *slot = (error, at);
                        }
                    }
                }
            }
        }
    }
    measure!(
        "eq worst error to 16 kHz {:.3} dB, {}",
        worst[0].0,
        worst[0].1
    );
    measure!(
        "eq worst error to 20 kHz {:.3} dB, {}",
        worst[1].0,
        worst[1].1
    );
    assert!(worst[0].0 < 0.5 && worst[1].0 < 0.7, "{worst:?}");
}

#[test]
fn cuts_have_the_slope_they_name() {
    let mut worst = 0f64;
    for (slope, order) in [1, 2, 3, 4, 6, 8].into_iter().enumerate() {
        for high in [false, true] {
            for f0 in [40., 500., 5000., 15000.] {
                let kind = if high { 4 } else { 5 };
                let q = std::f32::consts::FRAC_1_SQRT_2;
                let c = Curve::new(&one(kind, f0 as f32, 0., q, slope).params, Rate::FILE);
                for i in 0..=200 {
                    let hz = 20. * 1000f64.powf(i as f64 / 200.);
                    let x = if high { f0 / hz } else { hz / f0 };
                    let want = -10. * (1. + x.powi(2 * order)).log10();
                    if want > -48. {
                        worst = worst.max((c.db(View::First, hz) - want).abs());
                    }
                }
            }
        }
    }
    measure!("eq cut filters, worst error to Butterworth above -48 dB {worst:.3} dB");
    assert!(worst < 0.8);
}

/// The sound, not only the drawing, has the stated response.
#[test]
fn processed_sound_matches_the_drawn_curve() {
    let mut m = one(4, 60., 0., 0.71, 5);
    let bands: [[f32; 6]; 5] = [
        [2., 150., 5., 0.8, 1., 0.],
        [1., 900., -9., 3., 1., 0.],
        [6., 2500., 0., 4., 1., 0.],
        [3., 7000., 7., 0.6, 1., 0.],
        [5., 17000., 0., 0.9, 3., 0.],
    ];
    for (i, b) in bands.iter().enumerate() {
        m.params[HEAD + (i + 1) * EACH..][..EACH].copy_from_slice(b);
    }
    m.params[1] = -3.;
    let heard = spectrum(&patch(vec![m.clone()]), 24000);
    let c = Curve::new(&m.params, Rate::FILE);
    let mut worst = 0f64;
    for i in 0..60 {
        let hz = 25. * 780f64.powf(i as f64 / 59.);
        let want = c.db(View::First, hz);
        if want > -60. {
            worst = worst.max((db(heard(hz)) - want).abs());
        }
    }
    measure!("eq drawn curve against measured sound {worst:.4} dB");
    assert!(worst < 0.02, "{worst}");
}

#[test]
fn flat_bands_change_nothing_and_sides_stay_apart() {
    let x = noise(3000);
    assert_eq!(render(&patch(vec![with(Kind::EqPlus, &[])]), &x), x);
    let level = |side: usize, signal: fn(f32) -> [f32; 2]| {
        let mut m = one(1, 1000., 12., 1., 1);
        m.params[HEAD + 5] = side as f32;
        let x: Vec<f32> = sine(1000., 0.1, 48000)
            .chunks(2)
            .flat_map(|f| signal(f[0]))
            .collect();
        let y = render(&patch(vec![m]), &x);
        let at = |ch: usize| {
            let y: Vec<f32> = y[48000..].iter().skip(ch).step_by(2).copied().collect();
            20. * (peak(&y).max(1e-9) / 0.1).log10()
        };
        [at(0), at(1)].map(|v| v.round() as i32)
    };
    let (both, wide) = (|v: f32| [v, v], |v: f32| [v, -v]);
    assert_eq!(level(0, both), [12, 12]);
    assert_eq!(level(1, both), [12, 0]);
    assert_eq!(level(2, both), [0, 12]);
    assert_eq!((level(3, both), level(3, wide)), ([12, 12], [0, 0]));
    assert_eq!((level(4, both), level(4, wide)), ([0, 0], [12, 12]));
}

#[test]
fn automatic_gain_keeps_the_level_of_pink_noise() {
    // White noise through the usual three-pole approximation.
    let mut dice = Dice::new(3);
    let mut b = [0f32; 3];
    let x: Vec<f32> = (0..48000 * 6)
        .flat_map(|_| {
            let w = dice.roll() * 0.2;
            b[0] = 0.99765 * b[0] + w * 0.0990460;
            b[1] = 0.96300 * b[1] + w * 0.2965164;
            b[2] = 0.57000 * b[2] + w * 1.0526913;
            [b.iter().sum::<f32>() + w * 0.1848; 2]
        })
        .collect();
    // The gain is worked out for what can be heard.
    let x = render(&patch(vec![with(Kind::Highpass, &[(1, 30.)])]), &x);
    for (kind, hz, gain) in [
        (1, 800., 12.),
        (3, 3000., -12.),
        (4, 400., 0.),
        (2, 200., 9.),
    ] {
        let mut m = one(kind, hz, gain, 0.7, 3);
        m.params[2] = 1.;
        let y = render(&patch(vec![m]), &x);
        let change = db(rms(&y[96000..]) / rms(&x[96000..]));
        assert!(change.abs() < 1., "{kind}: {change}");
    }
}

/// One band in one of the shapes that came after the types.
fn shaped(shape: usize, hz: f32, gain: f32, q: f32, slope: usize) -> Module {
    let mut m = one(0, hz, gain, q, slope);
    m.params[SHAPE] = shape as f32;
    m
}
#[test]
fn a_tilting_band_turns_around_its_frequency() {
    for f0 in [200., 1000., 5000.] {
        for gain in [-24., -6., 3., 12.] {
            let m = shaped(1, f0 as f32, gain as f32, 0.7, 1);
            let c = Curve::new(&m.params, Rate::FILE);
            let g = 10f64.powf(gain / 20.);
            for i in 0..=100 {
                let hz = 20. * 900f64.powf(i as f64 / 100.);
                // First order, as much up on one side as down on the other.
                let x = (hz / f0).powi(2);
                let want = 10. * ((1. + g * g * x) / (g * g + x)).log10();
                let got = c.db(View::First, hz);
                assert!(
                    (got - want).abs() < 0.35,
                    "{f0} {gain} {hz:.0}: {got} {want}"
                );
            }
            assert!(c.db(View::First, f0).abs() < 0.1);
            // What is heard is what is drawn, from the first sample on.
            let h = spectrum(&patch(vec![m]), 48_000);
            for hz in [60., f0, 9000.] {
                assert!(
                    (db(h(hz)) - c.db(View::First, hz)).abs() < 0.05,
                    "{f0} {gain} {hz}"
                );
            }
        }
    }
    let flat = shaped(1, 1000., 0., 0.7, 1);
    let x = noise(4000);
    assert_eq!(render(&patch(vec![flat]), &x), x);
}
#[test]
fn an_all_pass_band_turns_the_phase_and_nothing_else() {
    // A half turn at the frequency for every second order section, a quarter
    // for one of the first order.
    for (slope, order) in [1, 2, 3, 4, 6, 8].into_iter().enumerate() {
        let m = shaped(2, 1000., 0., std::f32::consts::FRAC_1_SQRT_2, slope);
        let c = Curve::new(&m.params, Rate::FILE);
        for hz in [30., 400., 1000., 2500., 15_000.] {
            assert!(c.db(View::First, hz).abs() < 1e-6);
            let x = sine(hz as f32, 0.5, 48_000);
            let y = render(&patch(vec![m.clone()]), &x);
            let (level, after) = tone(&y, hz, 24_000..48_000);
            let (_, before) = tone(&x, hz, 24_000..48_000);
            assert!((level - 0.5).abs() < 1e-3, "{order} {hz} {level}");
            if hz == 1000. {
                // Behind, so the phase falls by as many quarters.
                let turned = (before - after) / std::f64::consts::FRAC_PI_2;
                let off = (turned - order as f64).rem_euclid(4.);
                assert!(off.min(4. - off) < 0.02, "{order} {turned}");
            }
        }
    }
    // It works on one side alone as well, and does not need the type.
    let mut m = shaped(2, 1000., 0., 0.7, 1);
    m.params[HEAD + 5] = 1.;
    let y = render(&patch(vec![m]), &sine(1000., 0.5, 48_000));
    let sum: Vec<f32> = y[48_000..].chunks(2).map(|f| f[0] + f[1]).collect();
    assert!(rms(&sum) < 0.01);
}
