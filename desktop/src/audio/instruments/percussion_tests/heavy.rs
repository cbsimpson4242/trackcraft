// SPDX-License-Identifier: GPL-3.0-or-later
//! The kick that folds its wave, and a pad that is taken out of its kit.
use super::*;

fn fold(set: &[(&str, f32)]) -> Patch {
    let model = NAMES.iter().position(|n| *n == "Fold kick").unwrap();
    let mut p = pad(model);
    for (id, x) in [("a", 0.), ("b", 0.), ("d", 0.), ("e", 0.), ("f", 0.)] {
        p.set(&format!("pad01.{id}"), x);
    }
    for (id, x) in set {
        p.set(&format!("pad01.{id}"), *x);
    }
    p
}
/// Level of the harmonics of 48 Hz in the first tenth of a second.
fn harmonics(p: &Patch) -> Vec<f64> {
    let x = play(p, &[on(0, 1, 36, 120)], 4_800, 256);
    let level = |n: usize| {
        let (mut re, mut im) = (0., 0.);
        for (i, y) in x[800..4_800].iter().enumerate() {
            // Four turns of 48 Hz, faded at both ends, as the fold opens.
            let y = y[0] as f64 * (1. - (TAU * i as f64 / 4_000.).cos());
            let (s, c) = (TAU * n as f64 * 48. * i as f64 / RATE as f64).sin_cos();
            (re, im) = (re + y * c, im + y * s);
        }
        (re * re + im * im).sqrt()
    };
    (1..=12).map(level).collect()
}

#[test]
fn a_fold_adds_odd_harmonics_and_opens_again() {
    let plain = harmonics(&fold(&[("decay", 10_000.)]));
    assert!(plain[1..].iter().all(|x| *x < plain[0] * 0.01), "{plain:?}");
    let long = [("decay", 10_000.), ("c", 100.)];
    let full = harmonics(&fold(&[long[0], long[1], ("b", 100.)]));
    // A sine of a sine is odd, so it only has odd harmonics. Bent by 1.3 turns
    // and more, those around the seventh are louder than the first.
    let odd: f64 = full.iter().step_by(2).sum();
    let even: f64 = full.iter().skip(1).step_by(2).sum();
    assert!(even < 0.12 * odd, "{full:?}");
    assert!(full[4..9].iter().any(|x| *x > full[0]), "{full:?}");
    // The shortest fold is over by then, and only a rounded sine is left. That
    // is bent by 0.14 turns, or 0.88: its third harmonic is J3 / J1 of that,
    // 0.0136 / 0.398 = 0.034.
    let shut = harmonics(&fold(&[long[0], ("c", 0.), ("b", 100.)]));
    let third = shut[2] / shut[0];
    assert!((third - 0.034).abs() < 0.012, "{third}");
}

#[test]
fn a_rumble_swells_under_the_stroke() {
    let at = |p: &Patch, ms: usize| {
        let x = play(p, &[on(0, 1, 36, 120)], 48_000, 256);
        rms(&x[ms * 48..][..4_800])
    };
    let still = fold(&[("decay", 1_500.)]);
    let loud = fold(&[("decay", 1_500.), ("e", 100.)]);
    // It is not there at first. Later both tones go together or apart, moved by
    // noise, and never cancel each other for good.
    assert!((at(&loud, 0) / at(&still, 0) - 1.).abs() < 0.35);
    let late = at(&loud, 400) / at(&still, 400);
    assert!((0.5..1.6).contains(&late), "{late}");
    assert_ne!(late, 1.);
}

#[test]
fn it_never_folds_back_however_high_it_is_tuned() {
    // Three octaves up and swept from 45 times that, the wave is hardly folded
    // where a fold would not fit below half the sample rate.
    let mut p = fold(&[("a", 100.), ("b", 100.), ("c", 100.), ("d", 100.)]);
    p.set("pad01.tune", 36.);
    let x = play(&p, &[on(0, 1, 36, 127)], 48_000, 256);
    assert!(x.iter().flatten().all(|v| v.is_finite() && v.abs() < 2.5));
}

#[test]
fn a_pad_by_itself_sounds_as_it_did_in_its_kit() {
    let mut kit = Patch::new(Kind::Drums);
    kit.set("kit.level", -3.);
    kit.dress(0, 5);
    kit.dress(3, 1);
    kit.set("pad04.c", 0.);
    kit.set("pad04.gain", -6.);
    kit.set("pad04.pan", 40.);
    kit.set("pad04.choke", 3.);
    kit.pad_mut(3).name = "Mine".into();
    let lone = kit.lone_pad(3).unwrap();
    // It plays where the note of a chain is, without its strip.
    assert_eq!(
        (lone.base(), lone.pad_name(0).unwrap()),
        (60, "Mine".into())
    );
    assert_eq!(lone.get("pad01.gain"), Some(0.));
    assert_eq!(lone.get("pad01.pan"), Some(0.));
    assert_eq!(lone.get("pad01.choke"), Some(0.));
    assert!((1..PADS).all(|i| lone.pad_name(i).is_none()));
    let a = play(&kit, &[on(0, 1, 39, 90)], 24_000, 256);
    let b = play(&lone, &[on(0, 1, 60, 90)], 24_000, 256);
    let gain = 10f32.powf(-6. / 20.) * 10f32.powf(kit.get("kit.level").unwrap() / 20.);
    for (a, b) in a.iter().zip(&b) {
        // 40 % to the right takes as much from the left.
        assert!((a[0] - b[0] * gain * 0.6).abs() < 1e-5);
        assert!((a[1] - b[1] * gain).abs() < 1e-5);
    }
    assert!(peak(&b) > 0.3);
    // An empty pad and another instrument have none.
    let empty = Patch::new(Kind::Drums);
    assert!(empty.lone_pad(0).is_none());
    assert!(alone(1).lone_pad(0).is_none());
}
