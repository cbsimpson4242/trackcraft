// SPDX-License-Identifier: GPL-3.0-or-later
//! Characters and sweeps of the chorus, the flanger and the phaser.
use super::*;

const KINDS: [Kind; 3] = [Kind::Chorus, Kind::Flanger, Kind::Phaser];
const HELD: f32 = 1.;
const RISING: f32 = 2.;
const FALLING: f32 = 3.;
const VOWELS: f32 = 4.;

fn click(m: &Module, frames: usize) -> Vec<f32> {
    let mut x = vec![0.; frames * 2];
    (x[0], x[1]) = (1., 1.);
    render(&patch(vec![m.clone()]), &x)
}
fn left(y: &[f32]) -> Vec<f32> {
    y.iter().step_by(2).copied().collect()
}
/// Centres of what a click comes back as, in milliseconds, and their weights.
fn taps(y: &[f32]) -> Vec<(f64, f64)> {
    let mut all: Vec<(f64, f64)> = vec![];
    for (i, v) in left(y)
        .into_iter()
        .enumerate()
        .filter(|(_, v)| v.abs() > 2e-3)
    {
        let (at, v) = (i as f64 / 48., v as f64);
        match all.last_mut() {
            Some((last, sum)) if at - *last < 0.3 => {
                *last = (*last * *sum + at * v) / (*sum + v);
                *sum += v;
            }
            _ => all.push((at, v)),
        }
    }
    all
}
/// Frequencies at which a response is lower than on both sides.
fn dips(h: impl Fn(f64) -> f64) -> Vec<f64> {
    let hz = |i: i32| 30. * 1.01f64.powi(i);
    let all: Vec<f64> = (0..650).map(|i| db(h(hz(i)))).collect();
    let low = |i: &usize| {
        let from = i.saturating_sub(12);
        let near = &all[from..(i + 13).min(all.len())];
        let top = near.iter().fold(f64::MIN, |a, v| a.max(*v));
        near.iter().all(|v| *v >= all[*i]) && all[*i] < top - 4.
    };
    (12..638).filter(low).map(|i| hz(i as i32)).collect()
}

#[test]
fn the_characters_of_a_chorus_differ_in_voices_and_delays() {
    // Voices of a still chorus, and the middle of their delays.
    let voices = |character: f32| {
        let set = [
            ("Mix", 1.),
            ("Delay", 20.),
            ("Voices", 4.),
            ("Stereo", 0.),
            ("Character", character),
            ("Sweep", HELD),
        ];
        let all = taps(&click(&named(Kind::Chorus, &set), 4000));
        (
            all.len(),
            all.iter().map(|t| t.0).sum::<f64>() / all.len() as f64,
        )
    };
    let found = [0., 1., 2., 3.].map(voices);
    assert_eq!(found.map(|f| f.0), [4, 3, 1, 4]);
    for (got, want) in found.iter().zip([20., 12., 7., 26.]) {
        assert!((got.1 - want).abs() < 0.7, "{found:?}");
    }
    // The old one is dull, the others are not.
    let treble = |character: f32| {
        let set = [
            ("Mix", 1.),
            ("Character", character),
            ("Sweep", HELD),
            ("Depth", 0.),
        ];
        db(spectrum(&patch(vec![named(Kind::Chorus, &set)]), 24_000)(
            12_000.,
        ))
    };
    assert!(
        treble(2.) < -5. && treble(1.) > -1.5,
        "{} {}",
        treble(2.),
        treble(1.)
    );
}
#[test]
fn the_characters_of_a_flanger_differ_in_reach_and_feedback() {
    let set = |character: f32, position: f32, back: f32| {
        named(
            Kind::Flanger,
            &[
                ("Mix", 1.),
                ("Delay", 4.),
                ("Depth", 1.),
                ("Stereo", 0.),
                ("Feedback", back),
                ("Character", character),
                ("Sweep", HELD),
                ("Position", position),
            ],
        )
    };
    let first = |m: Module| taps(&click(&m, 4000))[0].0;
    // Both ends of the sweep, in milliseconds.
    for (character, low, high) in [(0., 0.4, 7.6), (2., 1.5, 24.), (3., 0.7, 3.68)] {
        let (a, b) = (
            first(set(character, -1., 0.)),
            first(set(character, 1., 0.)),
        );
        assert!(
            (a - low).abs() < 0.1 && (b - high).abs() < 0.1,
            "{character}: {a} {b}"
        );
    }
    // The second one meets its still copy half way, where all comes together.
    let h = spectrum(&patch(vec![set(1., 0., 0.)]), 24_000);
    for hz in [100., 1000., 9000.] {
        assert!(db(h(hz)).abs() < 0.3, "{hz} {}", db(h(hz)));
    }
    let still = taps(&click(&set(1., 0.5, 0.), 4000));
    assert_eq!(still.len(), 2, "{still:?}");
    assert!((still[1].0 - still[0].0 - 2.).abs() < 0.05, "{still:?}");
    // What goes round changes sides in the third, and has no bass in the last.
    let mut x = vec![0.; 8000];
    x[0] = 1.;
    let y = render(&patch(vec![set(2., 0., 0.8)]), &x);
    let right: f32 = y.iter().skip(1).step_by(2).map(|v| v.abs()).sum();
    assert!(right > 0.2, "{right}");
    let ring = |character: f32, hz: f32| {
        let mut x = sine(hz, 0.5, 48_000);
        x[48_000..].fill(0.);
        let y = render(&patch(vec![set(character, 0., 0.9)]), &x);
        rms(&y[49_000..52_000])
    };
    assert!(ring(3., 100.) < 0.2 * ring(0., 100.));
}
#[test]
fn the_characters_of_a_phaser_have_their_own_notches() {
    let notches = |character: f32, position: f32| {
        let set = [
            ("Mix", 0.5),
            ("Centre", 1000.),
            ("Depth", 0.5),
            ("Stages", 6.),
            ("Feedback", 0.),
            ("Character", character),
            ("Sweep", HELD),
            ("Position", position),
        ];
        dips(spectrum(&patch(vec![named(Kind::Phaser, &set)]), 48_000))
    };
    // Half as many as there are stages.
    let counts = [0., 1., 2., 3.].map(|c| notches(c, 0.).len());
    assert_eq!(counts, [3, 2, 2, 6]);
    // The lamp's are far apart, the soft one's close together.
    let wide = |c: f32| {
        let n = notches(c, 0.);
        n[1] / n[0]
    };
    assert!(wide(2.) > 1.5 * wide(1.), "{} {}", wide(1.), wide(2.));
    // Position moves them, by an octave at the end of this depth.
    let (low, high) = (notches(1., 0.)[0], notches(1., 1.)[0]);
    assert!((high / low - 2.).abs() < 0.1, "{low} {high}");
}

#[test]
fn a_held_sweep_stands_still_and_follows_the_position() {
    for kind in KINDS {
        for character in 0..4 {
            let set = |position: f32| {
                let set = [
                    ("Mix", 0.5),
                    ("Rate", 5.),
                    ("Character", character as f32),
                    ("Sweep", HELD),
                    ("Position", position),
                ];
                // Two tones, as voices apart may cancel one of them.
                let mut x = sine(400., 0.3, 48_000);
                x.iter_mut()
                    .zip(sine(1200., 0.3, 48_000))
                    .for_each(|(a, b)| *a += b);
                render(&patch(vec![named(kind, &set)]), &x)
            };
            let y = set(0.3);
            // 120 frames are one turn of the tone.
            let (a, b) = (&y[40_000..60_000], &y[40_000 + 240 * 40..60_000 + 240 * 40]);
            let off = a
                .iter()
                .zip(b)
                .map(|(a, b)| (a - b).abs())
                .fold(0f32, f32::max);
            assert!(off < 1e-3, "{kind:?} {character} {off}");
            let other = set(-0.4);
            let far = y[40_000..].iter().zip(&other[40_000..]);
            let far = far.map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
            assert!(far > 0.01, "{kind:?} {character} {far}");
        }
    }
}

/// Level of a tone over time, once in 480 frames.
fn wander(m: &Module, hz: f32) -> Vec<f64> {
    let frames = 48_000 * 9;
    let y = render(&patch(vec![m.clone()]), &sine(hz, 0.5, frames));
    let steps = (48_000..frames - 960).step_by(480);
    steps
        .map(|at| db(tone(&y, hz as f64, at..at + 960).0))
        .collect()
}
/// How much later, in steps, `b` does what `a` does, within a turn of `len`.
fn later(a: &[f64], b: &[f64], len: usize) -> i64 {
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
    let (ma, mb) = (mean(a), mean(b));
    let same = |d: i64| -> f64 {
        let at = |i: usize| (i as i64 + d) as usize;
        (len..a.len() - len)
            .map(|i| (a[i] - ma) * (b[at(i)] - mb))
            .sum()
    };
    let half = len as i64 / 2;
    (-half..half)
        .max_by(|a, b| same(*a).total_cmp(&same(*b)))
        .unwrap()
}
#[test]
fn endless_sweeps_go_on_in_one_direction() {
    for (kind, delay) in [(Kind::Flanger, 1.), (Kind::Phaser, 0.)] {
        for (sweep, way) in [(RISING, 1), (FALLING, -1)] {
            let mut m = named(
                kind,
                &[
                    ("Mix", 0.5),
                    ("Rate", 1.),
                    ("Stereo", 0.),
                    ("Sweep", sweep),
                    ("Feedback", 0.),
                ],
            );
            if delay > 0. {
                (m.params[2], m.params[3]) = (0.7, 0.35);
            } else {
                (m.params[4], m.params[6]) = (1000., 2.);
            }
            let (a, b) = (wander(&m, 1000.), wander(&m, 1500.));
            let deep = a.iter().fold(f64::MAX, |m, v| m.min(*v));
            let top = a.iter().fold(f64::MIN, |m, v| m.max(*v));
            assert!(top - deep > 10., "{kind:?} {sweep} moves {deep} {top}");
            // A notch goes by every second, and gets to one before the other.
            let d = later(&a, &b, 100);
            assert!(d * way > 5, "{kind:?} {sweep}: {d}");
        }
    }
    // A chorus that rises has all of its voices above the note.
    for (sweep, way) in [(RISING, 1.), (FALLING, -1.)] {
        let set = [
            ("Mix", 1.),
            ("Rate", 1.),
            ("Depth", 1.),
            ("Sweep", sweep),
            ("Stereo", 0.),
        ];
        let y = render(
            &patch(vec![named(Kind::Chorus, &set)]),
            &sine(1000., 0.5, 96_000),
        );
        // The delay changes by 9 ms in a second.
        let at = |hz: f64| tone(&y, hz, 48_000..96_000).0;
        let (own, other) = (at(1000. + 9. * way), at(1000. - 9. * way));
        assert!(own > 0.1 && other < 0.1 * own, "{sweep}: {own} {other}");
    }
}

#[test]
fn a_vowel_sweep_has_peaks_at_the_formants() {
    let set = [
        ("Mix", 0.5),
        ("Centre", 800.),
        ("Depth", 0.),
        ("Sweep", VOWELS),
        ("Feedback", 0.5),
    ];
    let h = spectrum(&patch(vec![named(Kind::Phaser, &set)]), 48_000);
    // An open ah in the middle of the way.
    for hz in [780., 1150., 2700.] {
        assert!(db(h(hz)) > 3., "{hz} {}", db(h(hz)));
    }
    for hz in [200., 1700., 7000.] {
        assert!(db(h(hz)) < -4., "{hz} {}", db(h(hz)));
    }
    // It goes through other vowels when it moves.
    let mut m = named(Kind::Phaser, &set);
    (m.params[1], m.params[5]) = (0.5, 1.);
    let level = wander(&m, 300.);
    let (low, high) = level
        .iter()
        .fold((0f64, -99f64), |m, v| (m.0.min(*v), m.1.max(*v)));
    assert!(high - low > 6., "{low} {high}");
}

#[test]
fn every_character_and_sweep_keeps_the_level_and_changes_without_a_click() {
    let x = noise(48_000);
    for kind in KINDS {
        let sweeps = if kind == Kind::Phaser { 5 } else { 4 };
        let plain = rms(&render(&patch(vec![with(kind, &[])]), &x)[9600..]);
        for form in 0..sweeps * 4 {
            let set = [
                ("Character", (form % 4) as f32),
                ("Sweep", (form / 4) as f32),
            ];
            let y = render(&patch(vec![named(kind, &set)]), &x);
            let off = db(rms(&y[9600..]) / plain);
            // Vowels leave little of a noise.
            let most = if form / 4 == 4 { 6. } else { 3.5 };
            assert!(off.abs() < most, "{kind:?} {set:?} {off}");
        }
        // Through all of them and back while a low tone plays.
        let first = with(kind, &[]);
        let at = kind.first();
        let mut rack = Rack::new(&patch(vec![first.clone()]), 120).unwrap();
        let mut y = sine(110., 0.25, 6000 * (sweeps * 4 + 2));
        for (i, b) in y.chunks_mut(240).enumerate() {
            if i % 50 == 25 {
                let form = (i / 50 * 7 + 1) % (sweeps * 4);
                let form = if i / 50 >= sweeps * 4 { 0 } else { form };
                rack.set(0, at, (form % 4) as f32);
                rack.set(0, at + 1, (form / 4) as f32);
            }
            rack.process(b, i as u64 * 120);
        }
        let y = left(&y);
        let bend = y[2000..]
            .windows(3)
            .map(|w| (w[2] - 2. * w[1] + w[0]).abs());
        let most = bend.fold(0f32, f32::max);
        assert!(most < 0.004, "{kind:?} {most}");
        assert_eq!(rack.latency(), 0);
    }
}
