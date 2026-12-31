// SPDX-License-Identifier: GPL-3.0-or-later
use super::{super::spectral, *};

const SPLITS: [Kind; 4] = [
    Kind::FreqSplit,
    Kind::HarmonicSplit,
    Kind::TransientSplit,
    Kind::LoudSplit,
];
/// A held chord, hits and some hiss.
fn music(frames: usize) -> Vec<f32> {
    let mut dice = Dice::new(77);
    (0..frames)
        .flat_map(|i| {
            let t = i as f32 / 48000.;
            let note = |hz: f32| (std::f32::consts::TAU * hz * t).sin() * 0.12;
            let hit = dice.roll() * (-((i % 12000) as f32) / 300.).exp() * 0.6;
            let chord = note(220.) + note(277.2) + note(329.6) + note(440.);
            [chord + hit, chord * 0.7 + hit + dice.roll() * 0.01]
        })
        .collect()
}
/// One part on its own: all other chains silenced.
fn only(m: &Module, part: usize) -> Patch {
    let mut m = m.clone();
    for (i, chain) in m.chains.iter_mut().enumerate() {
        if i != part {
            chain.push(with(Kind::Gain, &[(0, -60.)]));
            chain.push(with(Kind::Gain, &[(0, -60.)]));
        }
    }
    patch(vec![m])
}

#[test]
fn untouched_parts_add_up_to_the_input() {
    for kind in SPLITS {
        // The last of its first settings.
        let window = kind.first() - 1;
        let windows = kind.specs()[window].max as usize;
        for size in 0..=windows {
            let mut m = with(kind, &[]);
            m.params[window] = size as f32;
            assert_eq!(m.chains.len(), kind.parts().len());
            let late = m.latency();
            let x = music(30000);
            let y = render(&patch(vec![m]), &x);
            let worst = y[late * 2..].iter().zip(&x).map(|(a, b)| (a - b).abs());
            let worst = db(worst.fold(0f32, f32::max) as f64);
            measure!(
                "{} at window {size}: {late} frames late, sum off by {worst:.0} dB",
                kind.name()
            );
            assert!(worst < -115., "{kind:?} {worst}");
            assert!(y[..late * 2].iter().all(|v| v.abs() < 1e-6));
        }
    }
}

#[test]
fn chains_shape_their_part_alone() {
    // Each band of the frequency split holds its own range.
    let m = named(
        Kind::FreqSplit,
        &[
            ("Cross 1", 200.),
            ("Cross 2", 1000.),
            ("Cross 3", 5000.),
            ("Slope", 0.2),
        ],
    );
    for (part, hz) in [(0, 60.), (1, 450.), (2, 2200.), (3, 12000.)] {
        for (n, tone) in [60., 450., 2200., 12000.].into_iter().enumerate() {
            let level = gain(&only(&m, part), tone);
            if n == part {
                assert!(level.abs() < 0.1, "{part} {hz} {level}");
            } else {
                assert!(level < -55., "{part} {tone} {level}");
            }
        }
    }
    let kinds = [
        (Kind::HarmonicSplit, 0, 1),
        (Kind::LoudSplit, 0, 1),
        (Kind::TransientSplit, 1, 0),
    ];
    for (kind, tones, rest) in kinds {
        // A loud note over quiet noise.
        let mut dice = Dice::new(3);
        let level = if kind == Kind::TransientSplit {
            0.
        } else {
            0.01
        };
        let x: Vec<f32> = (0..96000)
            .flat_map(|i| {
                let t = i as f32 / 48000.;
                let saw: f32 = (1..12)
                    .map(|h| (std::f32::consts::TAU * 196. * h as f32 * t).sin() / h as f32)
                    .sum();
                [saw * 0.2 + dice.roll() * level; 2]
            })
            .collect();
        let m = with(kind, &[]);
        let part = |n| {
            let y = render(&only(&m, n), &x);
            (
                tone(&y, 196., 48000..96000).0,
                tone(&y, 980., 48000..96000).0,
            )
        };
        let (a, b) = (part(tones), part(rest));
        let split = db(a.0 / b.0).min(db(a.1 / b.1));
        measure!(
            "{}: a held note lies {split:.0} dB more in its part",
            kind.name()
        );
        assert!(split > 12., "{kind:?} {split}");
    }
}

#[test]
fn hits_and_tones_part_ways() {
    let m = with(Kind::TransientSplit, &[]);
    let late = m.latency();
    let mut dice = Dice::new(9);
    let click: Vec<f32> = (0..48000)
        .flat_map(|i| {
            let k = i % 12000;
            [if k < 200 { dice.roll() * 0.7 } else { 0. }; 2]
        })
        .collect();
    let level = |part, x: &[f32]| rms(&render(&only(&m, part), x)[late * 2..]);
    let hits = db(level(0, &click) / level(1, &click));
    measure!("hits lie {hits:.0} dB more in the transient part");
    assert!(hits > 9., "{hits}");
    let held = sine(440., 0.5, 48000);
    assert!(db(level(1, &held[..]) / level(0, &held[..])) > 15.);
}

#[test]
fn freeze_holds_a_moment_and_blur_smooths_it() {
    // At rest it is the input, one window late.
    let m = named(Kind::Freeze, &[("Blur", 0.), ("Scatter", 0.)]);
    let late = m.latency();
    let x = music(30000);
    let y = render(&patch(vec![m.clone()]), &x);
    let worst = y[late * 2..].iter().zip(&x).map(|(a, b)| (a - b).abs());
    assert!(worst.fold(0f32, f32::max) < 1e-5);
    // Frozen in the middle of a note, it goes on when the note has stopped.
    let mut x = sine(500., 0.4, 48000 * 4);
    x[96000..].fill(0.);
    let mut rack = Rack::new(&patch(vec![m]), 120).unwrap();
    for (i, b) in x.chunks_mut(512).enumerate() {
        if i == 150 {
            rack.set(0, 1, 1.);
        }
        rack.process(b, i as u64 * 256);
    }
    let level = |s: usize| tone(&x, 500., s * 48000..(s + 1) * 48000).0;
    assert!((level(3) / 0.4 - 1.).abs() < 0.1, "{}", level(3));
    let all = rms(&x[48000 * 6..]) * std::f64::consts::SQRT_2;
    assert!((all / level(3) - 1.).abs() < 0.05, "{all}");
    // Blur turns hits into a steady wash of the same loudness.
    let m = named(Kind::Freeze, &[("Blur", 0.5), ("Scatter", 1.)]);
    let x = music(48000 * 10);
    let y = render(&patch(vec![m]), &x);
    let wave = |v: &[f32]| {
        let parts: Vec<f64> = v[48000 * 12..].chunks(960).map(rms).collect();
        let top = parts.iter().fold(0f64, |a, b| a.max(*b));
        db(top / (parts.iter().sum::<f64>() / parts.len() as f64))
    };
    assert!(wave(&y) < wave(&x) - 1., "{} {}", wave(&y), wave(&x));
    assert!(db(rms(&y[48000 * 12..]) / rms(&x[48000 * 12..])).abs() < 4.);
    let m = named(
        Kind::Freeze,
        &[("Smear", 1.), ("Blur", 0.), ("Scatter", 0.)],
    );
    let y = render(&patch(vec![m]), &sine(2000., 0.4, 48000));
    assert!(peak(&y).is_finite() && rms(&y[48000..]) > 0.05);
}

/// Share of everything that is not the wanted tone.
fn dirt(y: &[f32], hz: f64) -> f64 {
    let range = 48000..96000;
    let (level, _) = tone(y, hz, range.clone());
    let part = &y[range.start * 2..range.end * 2];
    // Take out the tone by its two phases over a whole number of periods.
    let (mut s, mut c) = (0f64, 0f64);
    let left: Vec<f64> = part.iter().step_by(2).map(|v| *v as f64).collect();
    let w = std::f64::consts::TAU * hz / 48000.;
    for (i, v) in left.iter().enumerate() {
        s += v * (w * i as f64).sin();
        c += v * (w * i as f64).cos();
    }
    let (s, c) = (2. * s / left.len() as f64, 2. * c / left.len() as f64);
    let rest: f64 = left
        .iter()
        .enumerate()
        .map(|(i, v)| (v - s * (w * i as f64).sin() - c * (w * i as f64).cos()).powi(2))
        .sum();
    db((rest / left.len() as f64).sqrt() / (level / std::f64::consts::SQRT_2))
}

#[test]
fn pitch_shifter_is_in_tune_and_cleaner_than_the_first_one() {
    for semitones in [-12f32, -5., 3., 7., 12.] {
        let ratio = 2f64.powf(semitones as f64 / 12.);
        // Whole target frequencies fit the measurement exactly.
        let want = 1237f64;
        let x = sine((want / ratio) as f32, 0.5, 96000);
        let first = patch(vec![with(Kind::Pitch, &[(1, semitones)])]);
        let m = named(Kind::PitchPlus, &[("Pitch", semitones)]);
        let second = patch(vec![m]);
        let [old, new] = [&first, &second].map(|p| {
            let y = render(p, &x);
            (tone(&y, want, 48000..96000).0, dirt(&y, want))
        });
        measure!(
            "pitch {semitones:+} st: noise beside a tone {:.0} dB before, {:.0} dB now, level {:.2} dB",
            old.1,
            new.1,
            db(new.0 / 0.5)
        );
        assert!(new.1 < -34. && new.1 < old.1 - 10., "{semitones} {new:?}");
        assert!(db(new.0 / 0.5).abs() < 0.8, "{new:?}");
    }
    // A chord keeps the balance of its notes.
    let x: Vec<f32> = (0..96000)
        .flat_map(|i| {
            let t = i as f64 / 48000.;
            let v = [220., 330., 550.].map(|hz| (std::f64::consts::TAU * hz * t).sin());
            [(v.iter().sum::<f64>() * 0.2) as f32; 2]
        })
        .collect();
    let y = render(&patch(vec![named(Kind::PitchPlus, &[("Pitch", 12.)])]), &x);
    for hz in [440., 660., 1100.] {
        let level = db(tone(&y, hz, 48000..96000).0 / 0.2);
        assert!(level.abs() < 1.5, "{hz} {level}");
    }
}

#[test]
fn pitch_shifter_states_its_latency_and_keeps_hits_short() {
    for size in 0..3 {
        // At no shift it is the input, exactly as late as stated.
        let m = named(Kind::PitchPlus, &[("Pitch", 0.), ("Window", size as f32)]);
        let late = m.latency();
        assert_eq!(late, 1024 << size);
        let x = music(20000);
        let y = render(&patch(vec![m.clone()]), &x);
        let worst = y[late * 2..].iter().zip(&x).map(|(a, b)| (a - b).abs());
        assert!(worst.fold(0f32, f32::max) < 1e-5);
        // Shifted, a hit still lies where it was.
        let mut dice = Dice::new(4);
        let mut x = vec![0.; 60000];
        for i in 0..100 {
            let v = dice.roll() * 0.8 * (1. - i as f32 / 100.);
            x[(10000 + i) * 2] = v;
            x[(10000 + i) * 2 + 1] = v;
        }
        for semitones in [-7., 5., 12.] {
            let mut m = m.clone();
            (m.params[1], m.params[4]) = (semitones, 1.);
            let y = render(&patch(vec![m]), &x);
            let power = |from: usize, to: usize| -> f64 {
                y[from * 2..to * 2]
                    .iter()
                    .map(|v| (*v as f64).powi(2))
                    .sum()
            };
            let at = 10000 + late;
            let all = power(0, 30000);
            let (mut mean, mut n) = (0., 0usize);
            for f in y.chunks(2) {
                mean += (f[0] as f64).powi(2) * n as f64;
                n += 1;
            }
            let middle = mean / (all / 2.);
            assert!(
                (middle - at as f64 - 40.).abs() < 80.,
                "{size} {semitones} {middle} {at}"
            );
            let near = power(at - 200, at + 400) / all;
            assert!(near > 0.9, "{size} {semitones} {near}");
        }
    }
}

#[test]
fn formants_can_stay_while_the_pitch_moves() {
    // A pulse train through one resonance at 1 kHz.
    let mut cell = kit::Cell::default();
    cell.resonate(Rate::FILE, 1000., 5.);
    let x: Vec<f32> = (0..96000)
        .flat_map(|i| [cell.run(0, if i % 400 == 0 { 4. } else { 0. }) as f32; 2])
        .collect();
    let centre = |keep: f32| {
        let m = named(
            Kind::PitchPlus,
            &[("Pitch", 7.), ("Formants", keep), ("Transients", 0.)],
        );
        let y = render(&patch(vec![m]), &x);
        let (mut sum, mut all) = (0., 0.);
        for h in 1..30 {
            let hz = 120. * 2f64.powf(7. / 12.) * h as f64;
            let power = tone(&y, hz, 48000..96000).0.powi(2);
            sum += hz * power;
            all += power;
        }
        sum / all
    };
    let (moved, kept) = (centre(0.), centre(1.));
    measure!("a formant at 1000 Hz raised a fifth lies at {moved:.0} Hz, kept at {kept:.0} Hz");
    assert!(moved > 1500. && kept < 1320.);
    assert_eq!(spectral::PARTS, 4);
}

#[test]
fn many_bands_take_turns_and_still_add_up() {
    let set = [
        ("Bands", 3.),
        ("Cross 1", 200.),
        ("Cross 2", 1600.),
        ("Cross 3", 12_800.),
        ("Slope", 0.05),
        ("Window", 3.),
    ];
    let m = named(Kind::FreqSplit, &set);
    // Fourteen bands over six octaves, one below and one above them.
    let middle = |band: i32| 200. * 2f32.powf((band as f32 - 0.5) * 3. / 7.);
    let heard = |m: &Module, hz: f32| [0, 1, 2, 3].map(|part| gain(&only(m, part), hz));
    let alone = |m: &Module, hz: f32, want: usize| {
        for (part, level) in heard(m, hz).into_iter().enumerate() {
            let ok = if part == want {
                level.abs() < 0.1
            } else {
                level < -50.
            };
            assert!(ok, "{hz} {part} {want}: {level}");
        }
    };
    alone(&m, 80., 0);
    alone(&m, 18_000., 3);
    for band in [1, 2, 3, 4, 7, 8, 13, 14] {
        alone(&m, middle(band), band as usize % 4);
    }
    // One place further each chain has what the one before it had.
    let moved = |place: f32| {
        let mut m = m.clone();
        m.params[7] = place;
        m
    };
    for band in [2, 5, 8] {
        alone(&moved(1.), middle(band), (band as usize - 1) % 4);
    }
    alone(&moved(4.), middle(6), 2);
    // The sum is the input wherever they are, and while they move.
    let x = music(60_000);
    for speed in [0., 3., -8.] {
        for bands in 0..6 {
            let mut m = moved(0.6);
            (m.params[6], m.params[8]) = (bands as f32, speed);
            let late = m.latency();
            let y = render(&patch(vec![m]), &x);
            let worst = y[late * 2..].iter().zip(&x).map(|(a, b)| (a - b).abs());
            assert!(worst.fold(0f32, f32::max) < 2e-6, "{speed} {bands}");
        }
    }
    // Four bands a beat: a tone comes back to a chain twice a second, at the
    // same place of the song wherever playback begins.
    let mut m = moved(0.);
    (m.params[5], m.params[8]) = (0., 4.);
    let p = only(&m, 0);
    let play = |from: u64| {
        let mut rack = Rack::new(&p, 120).unwrap();
        let mut y = sine(middle(5), 0.5, 192_000)[from as usize * 2..].to_vec();
        for (i, b) in y.chunks_mut(512).enumerate() {
            rack.process(b, from + i as u64 * 256);
        }
        move |frame: u64| rms(&y[(frame - from) as usize * 2..][..1920])
    };
    let (a, b) = (play(0), play(256 * 200));
    let levels: Vec<f64> = (0..100).map(|i| a(96_000 + i * 480)).collect();
    let turns = levels
        .windows(2)
        .filter(|w| w[0] < 0.17 && w[1] >= 0.17)
        .count();
    assert_eq!(turns, 2, "{levels:?}");
    let off: Vec<f64> = (0..90)
        .map(|i| (a(100_000 + i * 900) - b(100_000 + i * 900)).abs())
        .collect();
    let mean = off.iter().sum::<f64>() / 90.;
    assert!(mean < 0.03, "{mean}");
}

#[test]
fn odd_and_even_overtones_get_a_chain_each() {
    let m = named(Kind::HarmonicSplit, &[("Parts", 1.)]);
    let x: Vec<f32> = (0..96_000)
        .flat_map(|i| {
            let t = i as f64 / 48_000.;
            let one = |h: f64| (std::f64::consts::TAU * 220. * h * t).sin();
            let all: f64 = (1..=8).map(|h| one(h as f64) * 0.1).sum();
            [all as f32; 2]
        })
        .collect();
    let part = |n: usize| {
        let y = render(&only(&m, n), &x);
        move |h: usize| tone(&y, 220. * h as f64, 48_000..96_000).0
    };
    let (odd, rest, even) = (part(0), part(1), part(2));
    for h in 1..=8 {
        let (own, other) = if h % 2 == 1 {
            (&odd, &even)
        } else {
            (&even, &odd)
        };
        assert!((own(h) - 0.1).abs() < 0.01, "{h} {}", own(h));
        assert!(
            other(h) < 0.01 && rest(h) < 0.01,
            "{h} {} {}",
            other(h),
            rest(h)
        );
    }
    let y = render(&patch(vec![m.clone()]), &x);
    let late = m.latency() * 2;
    let worst = y[late..].iter().zip(&x).map(|(a, b)| (a - b).abs());
    assert!(worst.fold(0f32, f32::max) < 2e-6);
    // With two parts nothing goes there.
    let two = named(Kind::HarmonicSplit, &[]);
    let quiet = {
        let mut m = two.clone();
        m.chains[2].push(with(Kind::Gain, &[(0, 12.)]));
        render(&patch(vec![m]), &x)
    };
    assert_eq!(quiet, render(&patch(vec![two]), &x));
}

#[test]
fn two_thresholds_make_three_layers() {
    let set = [
        ("Parts", 1.),
        ("Threshold", -20.),
        ("Low thresh", -50.),
        ("Tilt", 0.),
    ];
    let m = named(Kind::LoudSplit, &set);
    // Three tones, one for each layer.
    let tones = [(300., 0.5f32), (1500., 0.02), (6000., 0.0005)];
    let mut x = vec![0f32; 96_000 * 2];
    for (hz, level) in tones {
        x.iter_mut()
            .zip(sine(hz, level, 96_000))
            .for_each(|(a, b)| *a += b);
    }
    for (part, own) in [(0, 0), (2, 1), (1, 2)] {
        let y = render(&only(&m, part), &x);
        for (n, (hz, level)) in tones.into_iter().enumerate() {
            let got = db(tone(&y, hz as f64, 48_000..96_000).0 / level as f64);
            let ok = if n == own {
                got.abs() < 0.5
            } else {
                got < -30.
            };
            assert!(ok, "{part} {hz}: {got}");
        }
    }
    let y = render(&patch(vec![m.clone()]), &x);
    let late = m.latency() * 2;
    let worst = y[late..].iter().zip(&x).map(|(a, b)| (a - b).abs());
    assert!(worst.fold(0f32, f32::max) < 2e-6);
}
