// SPDX-License-Identifier: GPL-3.0-or-later
//! What the drums that came later are held to beyond what every drum is.
use super::*;
use crate::audio::instruments::percussion::{self, flavours::FIRST, EARLY, LATER, LATEST};

fn model(name: &str) -> usize {
    NAMES.iter().position(|n| *n == name).unwrap()
}
/// Level of a pitch in `x`, where a steady sine of one has one.
fn line(x: &[[f32; 2]], hertz: f64) -> f64 {
    let n = x.len() as f64;
    let (mut re, mut im) = (0., 0.);
    for (i, y) in x.iter().enumerate() {
        // A window whose own side tones lie below a hundred thousandth.
        let t = TAU * i as f64 / n;
        let w = 0.35875 - 0.48829 * t.cos() + 0.14128 * (2. * t).cos() - 0.01168 * (3. * t).cos();
        let (s, c) = (TAU * hertz * i as f64 / RATE as f64).sin_cos();
        let y = (y[0] + y[1]) as f64 * 0.5 * w;
        (re, im) = (re + y * c, im - y * s);
    }
    (re * re + im * im).sqrt() * 2. / n / 0.35875
}

#[test]
fn three_settings_stand_for_every_drum_and_the_old_one_reads_as_before() {
    assert_eq!((NAMES.len(), EARLY), (42, FIRST));
    assert_eq!((LATER.len(), LATEST), (15, &["-", "Fold kick"][..]));
    for (m, known) in NAMES.iter().enumerate().skip(1) {
        let [early, later, latest] = percussion::settings_of(m).map(|x| x as usize);
        assert_eq!(percussion::chosen(early, later, latest), m);
        assert_eq!((later > 0, latest > 0), ((EARLY..41).contains(&m), m >= 41));
        assert_eq!(pad(m).pad_model(0), m);
        assert_eq!(alone(m).alone(), m);
        let name = if latest > 0 {
            LATEST[latest]
        } else if later > 0 {
            LATER[later]
        } else {
            NAMES[early]
        };
        assert_eq!(name, *known);
        // One of the first is saved without a word of the other setting.
        let text =
            serde_json::to_string(&pad(m)).unwrap() + &serde_json::to_string(&alone(m)).unwrap();
        assert_eq!(text.contains("later"), later > 0, "{name}");
        assert_eq!(text.contains("latest"), latest > 0, "{name}");
        let back: Patch = serde_json::from_str(&serde_json::to_string(&pad(m)).unwrap()).unwrap();
        assert_eq!(back.pad_model(0), m);
    }
    // The choices of the first setting are those that it always had.
    let layout = Kind::Drums.layout();
    let old = layout.param(pad_place(0, MODEL));
    assert_eq!(old.show(old.max), "Wood block");
    assert_eq!(old.max, 26.);
    let old = Kind::Drum.layout();
    let old = old.param(old.find("hit.model").unwrap());
    assert_eq!((old.max, old.show(old.max)), (25., "Wood block".into()));
}

#[test]
fn bent_sines_do_not_fold_back() {
    // Name, knobs that add noise or edges, and the pitches that carry and bend
    // with everything turned up, as ratios of the root.
    let bent = 1.25;
    type Pairs = Vec<[f64; 2]>;
    let all: [(&str, &[usize], Pairs); 5] = [
        (
            "FM closed hat",
            &[4, 5],
            vec![
                [9.21, 5.33 * bent],
                [13.07, 7.69 * bent],
                [17.73, 3.91 * bent],
            ],
        ),
        (
            "FM open hat",
            &[4, 5],
            vec![
                [9.21, 5.33 * bent],
                [13.07, 7.69 * bent],
                [17.73, 3.91 * bent],
            ],
        ),
        (
            "FM cymbal",
            &[2, 4, 5],
            vec![[11.31, 6.71 * bent], [17.93, 9.13 * bent]],
        ),
        ("FM cowbell", &[3, 4], vec![[1., 7.07], [1.63, 7.07]]),
        ("FM rimshot", &[3, 4, 5], vec![[1., 6.13]]),
    ];
    for (name, plain, pairs) in all {
        let m = model(name);
        let mut p = pad(m);
        p.set("pad01.decay", 10_000.);
        for k in 0..6 {
            let id = format!("pad01.{}", ["a", "b", "c", "d", "e", "f"][k]);
            p.set(&id, if plain.contains(&k) { 0. } else { 100. });
        }
        for tune in [0., 7., 12., 19., 24.] {
            p.set("pad01.tune", tune);
            let x = play(&p, &[on(0, 1, 36, 127)], 26_400, 256);
            let x = &x[2_400..];
            let root = MODELS[m].root as f64 * (tune as f64 / 12.).exp2();
            let half = RATE as f64 / 2.;
            let (mut own, mut folded) = (vec![], vec![]);
            for [c, by] in &pairs {
                for n in -40..=40 {
                    let f = (root * (c + by * n as f64)).abs();
                    let turned = f % (2. * half);
                    let turned = turned.min(2. * half - turned);
                    if f < half {
                        own.push(f);
                    } else {
                        folded.push(turned);
                    }
                }
            }
            let most = own.iter().map(|f| line(x, *f)).fold(0., f64::max);
            // Where nothing else is close enough to be mistaken for it.
            folded.retain(|f| *f > 200. && own.iter().all(|o| (o - f).abs() > 25.));
            let worst = folded.iter().map(|f| line(x, *f)).fold(0., f64::max);
            if most < 1e-4 {
                // Everything lies beyond hearing, and then it is quiet.
                assert!(peak(x) < 1e-2, "{name} at {tune}");
                continue;
            }
            let db = 20. * (worst / most).max(1e-9).log10();
            println!("{name} at {tune}: {db:.1} dB of {} folded", folded.len());
            assert!(db < -55., "{name} at {tune}: {db}");
        }
    }
}

#[test]
fn later_hats_end_each_other() {
    let kits = factory(Kind::Drums);
    for name in ["Ringing circuits", "Bent sines"] {
        let kit = kits.iter().find(|k| k.name == name).unwrap();
        let names = [5, 7].map(|i| NAMES[kit.pad_model(i)]);
        assert!(names[0].ends_with("closed hat") && names[1].ends_with("open hat"));
        let tail = |events: &[Event]| rms(&play(kit, events, 24_000, 256)[13_000..20_000]);
        let open = on(0, 1, 36 + 7, 110);
        let free = tail(&[open]);
        let choked = tail(&[open, on(9_600, 2, 36 + 5, 1)]);
        assert!(free > 5e-4 && choked < free / 5., "{name}: {free} {choked}");
        // The clap does not end it.
        let clap = tail(&[open, on(9_600, 2, 36 + 3, 1)]);
        assert!(clap > free * 0.8, "{name}: {free} {clap}");
    }
}

/// Level in decibels of bands of two thirds of an octave, over some frames.
fn bands(x: &[[f32; 2]]) -> Vec<f64> {
    let mut f = 60.;
    let mut out = vec![];
    while f < 18_000. {
        let sum: f64 = (0..6)
            .map(|i| line(x, f * (i as f64 / 9.).exp2()).powi(2))
            .sum();
        out.push(10. * (sum + 1e-9).log10());
        f *= (2f64 / 3.).exp2();
    }
    out
}
#[test]
fn flavours_of_one_drum_differ_in_sound() {
    let families: [&[&str]; 6] = [
        &["Burst clap", "Two-band clap", "FM clap"],
        &["Rimshot", "Ring rimshot", "FM rimshot"],
        &["Twin cowbell", "Struck cowbell", "FM cowbell"],
        &["Mid tom", "Bridge tom", "FM tom"],
        &["Closed hat", "Rod closed hat", "FM closed hat"],
        &["Crash", "Split cymbal", "FM cymbal"],
    ];
    for family in families {
        let heard: Vec<_> = family
            .iter()
            .map(|n| {
                let x = play(&pad(model(n)), &[on(0, 1, 36, 110)], 9_600, 256);
                let level = 20. * rms(&x[..4_800]).log10();
                let at =
                    |r: std::ops::Range<usize>| bands(&x[r]).into_iter().map(move |b| b - level);
                at(0..2_400).chain(at(2_400..4_800)).collect::<Vec<_>>()
            })
            .collect();
        for a in 0..3 {
            for b in 0..a {
                let all = heard[a].iter().zip(&heard[b]).map(|(a, b)| (a - b).abs());
                let far = all.sum::<f64>() / heard[a].len() as f64;
                println!("{} and {}: {far:.1} dB apart", family[a], family[b]);
                assert!(far > 3., "{} and {}: {far}", family[a], family[b]);
            }
        }
    }
}
