// SPDX-License-Identifier: GPL-3.0-or-later
use super::{
    super::{
        impulse::{self, Impulse, FILE, IMPULSES},
        kit::Cell,
    },
    *,
};

/// Answer to one impulse on both sides, by side.
fn answer(p: &Patch, seconds: f64) -> [Vec<f32>; 2] {
    let mut x = vec![0.; (48000. * seconds) as usize * 2];
    x[..2].fill(1.);
    let y = render(p, &x);
    [0, 1].map(|ch| y.iter().skip(ch).step_by(2).copied().collect())
}
/// Decay time to -60 dB around a frequency: the slope of the energy still to
/// come, between 5 and 35 dB down.
pub(super) fn decay(y: &[f32], hz: f64) -> f64 {
    let mut cells = [Cell::default(); 2];
    cells.iter_mut().for_each(|c| c.band(Rate::FILE, hz, 2.));
    let band: Vec<f64> = y
        .iter()
        .map(|v| cells.iter_mut().fold(*v as f64, |x, c| c.run(0, x)))
        .collect();
    let mut left = 0.;
    let mut sums: Vec<f64> = band
        .iter()
        .rev()
        .map(|v| {
            left += v * v;
            left
        })
        .collect();
    sums.reverse();
    let level = |i: usize| 10. * (sums[i] / sums[0]).max(1e-30).log10();
    let at = |db: f64| (0..sums.len()).find(|i| level(*i) < db).unwrap();
    (at(-35.) - at(-5.)) as f64 / 48000. * 2.
}
/// Echo density over 20 ms windows: the share of samples outside one standard
/// deviation, against that of Gaussian noise. One is a perfect tail.
fn density(y: &[f32], at: usize) -> f64 {
    let part = &y[at - 480..at + 480];
    let sigma = rms(part);
    let out = part.iter().filter(|v| (v.abs() as f64) > sigma).count();
    out as f64 / part.len() as f64 / 0.3173
}
/// Milliseconds until the tail is and stays dense.
fn dense(y: &[f32]) -> f64 {
    let ready = |ms: usize| (0..6).all(|k| density(y, (ms + k * 10) * 48) > 0.9);
    (10..400).find(|ms| ready(*ms)).unwrap_or(400) as f64
}

#[test]
fn reverb_decays_in_the_time_it_states() {
    for (seconds, size) in [(0.4, 0.4), (1., 0.8), (2.5, 0.8), (2.5, 1.8), (8., 1.2)] {
        let m = named(
            Kind::ReverbPlus,
            &[
                ("Mix", 1.),
                ("Decay", seconds),
                ("Size", size),
                ("Damping", 0.),
                ("Bass decay", 1.),
                ("Early", 0.),
            ],
        );
        let [y, _] = answer(&patch(vec![m]), seconds as f64 * 1.4 + 0.5);
        for hz in [500., 1000., 3000.] {
            let got = decay(&y, hz);
            measure!("reverb decay {seconds} s at size {size}, {hz} Hz: {got:.2} s");
            assert!((got / seconds as f64 - 1.).abs() < 0.12, "{got}");
        }
    }
    let m = named(
        Kind::ReverbPlus,
        &[
            ("Mix", 1.),
            ("Decay", 3.),
            ("Bass decay", 2.),
            ("Damping", 0.8),
        ],
    );
    let [y, _] = answer(&patch(vec![m]), 7.);
    let [low, mid, high] = [80., 800., 12000.].map(|hz| decay(&y, hz));
    measure!(
        "reverb with damping 80%: {low:.2} s at 80 Hz, {mid:.2} s at 800 Hz, {high:.2} s at 12 kHz"
    );
    assert!(low > 1.5 * mid && high < 0.5 * mid);
}

#[test]
fn reverb_grows_dense_sooner_than_the_first_one() {
    let first = patch(vec![with(Kind::Reverb, &[(0, 1.), (1, 0.6), (3, 0.)])]);
    let second = patch(vec![named(
        Kind::ReverbPlus,
        &[("Mix", 1.), ("Pre-delay", 0.), ("Early", 0.)],
    )]);
    let [old, new] = [&first, &second].map(|p| {
        let [l, r] = answer(p, 2.);
        let same = l.iter().zip(&r).map(|(a, b)| (a * b) as f64).sum::<f64>();
        let sides = same / (rms(&l) * rms(&r) * l.len() as f64);
        (dense(&l), sides)
    });
    measure!(
        "echo density reached after: first reverb {} ms, new {} ms",
        old.0,
        new.0
    );
    measure!(
        "likeness of left and right: first {:.2}, new {:.2}",
        old.1,
        new.1
    );
    assert!(new.0 < old.0 * 0.5 && new.0 < 120., "{old:?} {new:?}");
    assert!(new.1.abs() < 0.2);
}

#[test]
fn reverb_holds_no_dc_and_never_runs_away() {
    // The longest decay, all modulation, a constant and then noise.
    let m = named(
        Kind::ReverbPlus,
        &[
            ("Mix", 1.),
            ("Decay", 60.),
            ("Bass decay", 2.),
            ("Damping", 0.),
            ("Mod depth", 1.),
            ("Mod rate", 5.),
            ("Size", 2.),
            ("High cut", 20000.),
        ],
    );
    let p = patch(vec![m]);
    let y = render(&p, &vec![0.5; 48000 * 12]);
    let end = &y[48000 * 10..];
    let mean = end.iter().map(|v| *v as f64).sum::<f64>() / end.len() as f64;
    assert!(mean.abs() < 2e-3, "{mean}");
    let x = noise(48000 * 20);
    let y = render(&p, &x);
    let level = |s: usize| rms(&y[s * 96000..][..96000]);
    assert!(
        level(19) < 1.5 && level(19) < 1.4 * level(9),
        "{} {}",
        level(9),
        level(19)
    );
    // Whatever the decay, noise comes back about as loud as it went in.
    for seconds in [0.5, 2., 10.] {
        let m = named(
            Kind::ReverbPlus,
            &[
                ("Mix", 1.),
                ("Decay", seconds),
                ("Low cut", 20.),
                ("Damping", 0.),
            ],
        );
        let y = render(&patch(vec![m]), &x[..48000 * 24]);
        let change = db(rms(&y[48000 * 20..]) / rms(&x));
        assert!(change.abs() < 4., "{seconds} {change}");
    }
}

#[test]
fn frozen_reverb_keeps_its_sound() {
    let mut m = named(
        Kind::ReverbPlus,
        &[("Mix", 1.), ("Decay", 2.), ("Early", 0.), ("Mod depth", 0.)],
    );
    let p = patch(vec![m.clone()]);
    m.params[15] = 1.;
    let mut rack = Rack::new(&p, 120).unwrap();
    let mut y = noise(48000 * 8);
    for (i, b) in y.chunks_mut(512).enumerate() {
        if i == 188 {
            rack.set(0, 15, 1.);
        }
        rack.process(b, i as u64 * 256);
    }
    let level = |s: usize| db(rms(&y[s * 96000..][..96000]));
    assert!(
        (level(2) - level(7)).abs() < 1.,
        "{} {}",
        level(2),
        level(7)
    );
}

pub(super) fn halls(set: &[(&str, f32)]) -> Module {
    let mut m = named(Kind::Convolver, &[("Mix", 1.)]);
    let more = named(Kind::Convolver, set);
    for (i, s) in Kind::Convolver.specs().iter().enumerate() {
        if set.iter().any(|x| x.0 == s.name) {
            m.params[i] = more.params[i];
        }
    }
    m
}

#[test]
fn convolver_matches_a_direct_sum_of_its_impulse() {
    let x = noise(12000);
    for (which, _) in IMPULSES[..FILE].iter().enumerate() {
        let m = halls(&[("Impulse", which as f32), ("Pre-delay", 10.)]);
        assert_eq!(m.latency(), 0);
        let h = impulse::shape(&m);
        let y = render(&patch(vec![m]), &x);
        for at in [0usize, 479, 480, 481, 5000, 11999] {
            for ch in 0..2 {
                let from = at as i64 - 480;
                let want: f64 = (0..=from)
                    .take(h.len() / 2)
                    .map(|k| h[k as usize * 2 + ch] as f64 * x[(from - k) as usize * 2 + ch] as f64)
                    .sum();
                let got = y[at * 2 + ch] as f64;
                assert!((got - want).abs() < 2e-5, "{which} {at}: {got} {want}");
            }
        }
    }
}

#[test]
fn built_in_impulses_are_spaces_of_their_own() {
    let mut last = vec![];
    for (which, name) in IMPULSES[..FILE].iter().enumerate() {
        let h = impulse::shape(&halls(&[("Impulse", which as f32)]));
        let seconds = h.len() as f64 / 96000.;
        let left: Vec<f32> = h.iter().step_by(2).copied().collect();
        let mean = left.iter().map(|v| *v as f64).sum::<f64>().abs();
        let time = decay(&left, 1000.);
        measure!(
            "impulse {name}: {seconds:.1} s long, decays in {time:.2} s, gain at DC {:.1} dB",
            db(mean)
        );
        assert!(h.iter().all(|v| v.is_finite()) && (0.2..8.).contains(&seconds));
        assert!(time > 0.1 && time < seconds * 1.6, "{name} {time}");
        assert!(db(mean) < -20.);
        assert!(h.chunks(2).any(|f| (f[0] - f[1]).abs() > 1e-4));
        // Unit energy, so noise keeps its level.
        let energy = rms(&h).powi(2) * h.len() as f64 / 2.;
        assert!((energy - 1.).abs() < 1e-3);
        assert_ne!(h, last);
        last = h;
    }
}

#[test]
fn impulses_trim_stretch_and_turn_round() {
    let ring: Vec<f32> = (0..24000)
        .flat_map(|i| {
            let t = i as f32 / 48000.;
            [(std::f32::consts::TAU * 1000. * t).sin() * (-6. * t).exp(); 2]
        })
        .collect();
    let file = Impulse::new("Ring", &ring).unwrap();
    let with = |set: &[(&str, f32)]| {
        let mut m = halls(set);
        m.params[1] = FILE as f32;
        m.impulse = Some(file.clone());
        impulse::shape(&m)
    };
    let plain = with(&[]);
    // The first sample is silent and cut off.
    assert_eq!(plain.len(), ring.len() - 2);
    let peak = |h: &[f32], hz: f64| {
        let left: Vec<f32> = h.iter().step_by(2).copied().collect();
        magnitude(left)(hz)
    };
    let long = with(&[("Stretch", 2.)]);
    assert_eq!(long.len() / 2, plain.len() / 2 * 2);
    assert!(peak(&long, 500.) > 20. * peak(&long, 1000.));
    // Raised two octaves, nothing folds back below.
    let short = with(&[("Stretch", 0.25)]);
    assert!(peak(&short, 4000.) > 20. * peak(&short, 1000.));
    let back = with(&[("Reverse", 1.)]);
    assert_eq!(back[back.len() - 2..], plain[..2]);
    let cut = with(&[("Start", 0.25), ("End", 0.5)]);
    assert!((cut.len() as f64 / plain.len() as f64 - 0.25).abs() < 0.001);
    let faded = with(&[("Fade", 1.)]);
    let end = |h: &[f32]| rms(&h[h.len() * 9 / 10..]) / rms(&h[..h.len() / 10]);
    assert!(end(&faded) < 0.01 * end(&plain));
}

#[test]
fn a_loaded_impulse_is_stored_with_its_sound() {
    // A tail falling through 100 dB keeps its detail in sixteen bits.
    let mut tail = noise(48000);
    for (i, v) in tail.iter_mut().enumerate() {
        *v *= amp(-100. * i as f32 / 96000.);
    }
    let file = Impulse::new("Room at the end of the corridor", &tail).unwrap();
    let mut m = halls(&[]);
    m.params[1] = FILE as f32;
    // Chosen but not loaded: silent, and still playable.
    let x = noise(2000);
    let y = render(&patch(vec![m.clone()]), &x);
    assert!(y.iter().all(|v| *v == 0.));
    m.impulse = Some(file.clone());
    let p = patch(vec![m]);
    let text = p.to_json().unwrap();
    assert!(text.len() < 300_000, "{}", text.len());
    let again = Patch::from_json(&text).unwrap();
    let back = again.modules[0].impulse.as_ref().unwrap();
    assert_eq!(
        (back.name.as_str(), back.frames()),
        (file.name.as_str(), file.frames())
    );
    let mut worst = f64::MIN;
    for (a, b) in file.pcm().chunks(9600).zip(back.pcm().chunks(9600)) {
        let error: Vec<f32> = a.iter().zip(b).map(|(a, b)| a - b).collect();
        worst = worst.max(db(rms(&error) / rms(a)));
    }
    measure!("stored impulse, error in any part {worst:.0} dB below it");
    assert!(worst < -85.);
    // Once stored it no longer changes.
    let third = Patch::from_json(&again.to_json().unwrap()).unwrap();
    assert_eq!(third.modules[0].impulse, again.modules[0].impulse);
    // Only a convolver may carry one, and damage is noticed.
    let mut wrong = p.clone();
    wrong.modules[0].kind = Kind::Gain;
    wrong.modules[0].params = Module::new(Kind::Gain).params;
    assert!(!wrong.valid());
    let text = String::from_utf8(p.to_json().unwrap()).unwrap();
    for (from, to) in [
        ("\"frames\": 48000", "\"frames\": 47000"),
        ("\"pcm\": \"", "\"pcm\": \"*"),
    ] {
        assert!(text.contains(from));
        assert!(Patch::from_json(text.replace(from, to).as_bytes()).is_err());
    }
    assert!(Impulse::new("Silence", &[0.; 100]).is_err());
    assert!(Impulse::new("Broken", &[f32::NAN; 100]).is_err());
}

/// A made-up recording with four channels: each way has clicks of its own.
fn corners() -> Vec<f32> {
    let mut pcm = vec![0f32; 4 * 4800];
    for (way, at, level) in [
        (0, 0, 1.),
        (0, 700, 0.5),
        (1, 1000, 0.6),
        (2, 2000, -0.4),
        (3, 150, 0.8),
        (3, 4000, 0.3),
    ] {
        pcm[at * 4 + way] = level;
    }
    pcm
}
fn loaded(file: &Impulse, set: &[(&str, f32)]) -> Module {
    let mut m = halls(set);
    m.params[1] = FILE as f32;
    m.impulse = Some(file.clone());
    m
}
#[test]
fn an_impulse_with_four_channels_reaches_both_sides_from_each() {
    let pcm = corners();
    let file = Impulse::wide("Corners", &pcm).unwrap();
    assert!(file.four() && file.frames() == 4800);
    // Level of the two or four ways together.
    let power = |ways: &[usize]| {
        let all = pcm.chunks(4).flat_map(|f| ways.iter().map(|w| f[*w]));
        (all.map(|v| v * v).sum::<f32>() / 2.).sqrt()
    };
    let check = |m: Module, ways: [Option<usize>; 4], gain: f32| {
        for side in 0..2 {
            let mut x = vec![0f32; 9600 * 2];
            x[side] = 1.;
            let y = render(&patch(vec![m.clone()]), &x);
            for (i, f) in y.chunks(2).enumerate() {
                for (out, v) in f.iter().enumerate() {
                    let way = ways[side * 2 + out];
                    let want = way
                        .and_then(|w| pcm.get(i * 4 + w))
                        .map_or(0., |v| v / gain);
                    assert!((v - want).abs() < 1e-4, "{side} {out} {i}: {v} {want}");
                }
            }
        }
    };
    let all = [Some(0), Some(1), Some(2), Some(3)];
    check(loaded(&file, &[]), all, power(&[0, 1, 2, 3]));
    check(loaded(&file, &[("Paths", 2.)]), all, power(&[0, 1, 2, 3]));
    let own = [Some(0), None, None, Some(3)];
    check(loaded(&file, &[("Paths", 1.)]), own, power(&[0, 3]));
    // Two channels on four ways: each side of the sound comes from everywhere.
    let two: Vec<f32> = pcm.chunks(4).flat_map(|f| [f[0], f[3]]).collect();
    let two = Impulse::new("Two", &two).unwrap();
    assert!(!two.four());
    let both = [Some(0), Some(3), Some(0), Some(3)];
    check(loaded(&two, &[("Paths", 2.)]), both, power(&[0, 0, 3, 3]));
    check(loaded(&two, &[]), own, power(&[0, 3]));
    // Built-in spaces have other places for the other ways, about as loud.
    for (which, name) in IMPULSES[..FILE].iter().enumerate() {
        let set = [("Impulse", which as f32), ("Paths", 2.)];
        let (a, b) = impulse::shapes(&halls(&set));
        let b = b.unwrap();
        assert_ne!(a, b);
        let energy = [&a, &b].map(|h| rms(h).powi(2) * h.len() as f64 / 2.);
        assert!((energy[0] + energy[1] - 1.).abs() < 1e-3, "{name}");
        assert!(
            db((energy[0] / energy[1]).sqrt()).abs() < 3.,
            "{name} {energy:?}"
        );
        let same: f64 = a.iter().zip(&b).map(|(a, b)| *a as f64 * *b as f64).sum();
        assert!(same.abs() < 0.12, "{name} {same}");
    }
}
#[test]
fn an_impulse_with_four_channels_is_stored_with_its_sound() {
    let file = Impulse::wide("Corners", &corners()).unwrap();
    let p = patch(vec![loaded(&file, &[])]);
    let once = Patch::from_json(&p.to_json().unwrap()).unwrap();
    let back = once.modules[0].impulse.as_ref().unwrap();
    assert!(back.four() && back.frames() == file.frames());
    let twice = Patch::from_json(&once.to_json().unwrap()).unwrap();
    assert_eq!(once, twice);
    let x = noise(6000);
    let (a, b) = (render(&p, &x), render(&once, &x));
    let off: Vec<f32> = a.iter().zip(&b).map(|(a, b)| a - b).collect();
    assert!(db(rms(&off) / rms(&a)) < -85.);
    // Files with two are written as they always were.
    let two = patch(vec![loaded(
        &Impulse::new("Two", &noise(500)).unwrap(),
        &[],
    )]);
    let text = String::from_utf8(two.to_json().unwrap()).unwrap();
    assert!(!text.contains("cross"));
    let text = String::from_utf8(p.to_json().unwrap()).unwrap();
    let broken = text.replace("\"cross\": \"", "\"cross\": \"*");
    assert!(text != broken && Patch::from_json(broken.as_bytes()).is_err());
}
#[test]
fn an_envelope_and_a_tuning_shape_the_impulse() {
    let ring: Vec<f32> = (0..24_000)
        .flat_map(|i| [(std::f32::consts::TAU * 1000. * i as f32 / 48_000.).cos(); 2])
        .collect();
    let file = Impulse::new("Ring", &ring).unwrap();
    let with = |set: &[(&str, f32)]| impulse::shape(&loaded(&file, set));
    // Level in twentieths, over the loudest of them.
    let levels = |h: &[f32]| -> Vec<f64> {
        let n = h.len() / 40 * 2;
        let all: Vec<f64> = h.chunks_exact(n).map(rms).collect();
        let top = all.iter().fold(0f64, |a, v| a.max(*v));
        all.iter().map(|v| db(v / top)).collect()
    };
    let flat = levels(&with(&[]));
    assert!(flat.iter().all(|v| v.abs() < 0.1), "{flat:?}");
    let up = levels(&with(&[("Fade in", 0.5)]));
    assert!(
        up[0] < -25. && up[4] > -9. && up[4] < -4. && up[11] > -0.1,
        "{up:?}"
    );
    let down = levels(&with(&[("Fade out", 0.25)]));
    assert!(down[14] > -0.1 && down[19] < -20., "{down:?}");
    // The same way down, taken evenly, late and early.
    let fade = |bend: f32| levels(&with(&[("Fade", 1.), ("Fade bend", bend)]));
    let (even, late, early) = (fade(0.), fade(1.), fade(-1.));
    assert!((even[10] + 30.).abs() < 1.5, "{even:?}");
    assert!(
        (late[10] + 60. / 16.).abs() < 1.5 && late[19] < -45.,
        "{late:?}"
    );
    assert!(
        (early[10] - early[0] + 60. * (0.525f64.powf(0.25) - 0.4)).abs() < 6.,
        "{early:?}"
    );
    // An octave down is twice as long, and up half as long, without aliases.
    let peak = |h: &[f32], hz: f64| magnitude(h.iter().step_by(2).copied().collect())(hz);
    let (low, high) = (with(&[("Tune", -12.)]), with(&[("Tune", 12.)]));
    assert_eq!(low.len(), ring.len() * 2);
    assert_eq!(high.len(), ring.len() / 2);
    assert!(peak(&low, 500.) > 50. * peak(&low, 1000.));
    assert!(peak(&high, 2000.) > 50. * peak(&high, 1000.));
    // Against each other they cancel.
    let same = with(&[("Tune", 12.), ("Stretch", 2.)]);
    assert_eq!(same.len(), ring.len());
    assert!(peak(&same, 1000.) > 50. * peak(&same, 2000.));
}
#[test]
fn a_space_is_read_from_files_with_any_number_of_channels() {
    let dir = tempfile::tempdir().unwrap();
    let write = |channels: u16, rate: u32| {
        let path = dir.path().join(format!("hall {channels}.wav"));
        let spec = hound::WavSpec {
            channels,
            sample_rate: rate,
            bits_per_sample: 24,
            sample_format: hound::SampleFormat::Int,
        };
        let mut wav = hound::WavWriter::create(&path, spec).unwrap();
        for i in 0..rate / 10 {
            for ch in 0..channels {
                // Every channel starts a little later than the one before.
                let on = i >= u32::from(ch) * rate / 100;
                wav.write_sample(if on { 4_000_000 } else { 0 }).unwrap();
            }
        }
        wav.finalize().unwrap();
        crate::session::import_space(&path).unwrap()
    };
    for (channels, rate) in [
        (1, 48_000),
        (2, 44_100),
        (4, 48_000),
        (4, 96_000),
        (6, 48_000),
    ] {
        let file = write(channels, rate);
        assert_eq!(file.name, format!("hall {channels}"));
        assert_eq!(file.four(), channels == 4, "{channels}");
        assert!(
            file.frames().abs_diff(4800) <= 40,
            "{channels} {}",
            file.frames()
        );
    }
    // The order of the four: left to right comes a hundredth after left.
    let m = loaded(&write(4, 48_000), &[]);
    let mut x = vec![0f32; 9600];
    x[0] = 1.;
    let y = render(&patch(vec![m.clone()]), &x);
    let start = |y: &[f32], ch: usize| y.chunks(2).position(|f| f[ch].abs() > 1e-4).unwrap();
    assert!(start(&y, 0) < 5 && start(&y, 1).abs_diff(480) < 5);
    x.swap(0, 1);
    let y = render(&patch(vec![m]), &x);
    assert!(start(&y, 0).abs_diff(960) < 5 && start(&y, 1).abs_diff(1440) < 5);
}
