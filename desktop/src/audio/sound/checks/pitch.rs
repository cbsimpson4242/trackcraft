// SPDX-License-Identifier: GPL-3.0-or-later
use super::{
    super::{
        pitch::{note, Finder, Reading},
        tap::Tap,
    },
    *,
};
use std::f64::consts::TAU;

const LOWEST: f64 = 27.5;
/// Test pitches over the whole range, between the keys as well as on them.
fn pitches() -> Vec<f64> {
    let count = 87;
    (0..=count)
        .map(|i| LOWEST * (4000f64 / LOWEST).powf(i as f64 / count as f64))
        .chain([27.5, 41.2, 82.41, 110., 440., 441.3, 1000., 4000.])
        .collect()
}
/// A saw of all partials that fit, and none that fold back.
fn saw(hz: f64, i: usize) -> f32 {
    let t = i as f64 / RATE as f64;
    let top = (22_000. / hz) as usize;
    let sum: f64 = (1..=top)
        .map(|h| (TAU * (hz * h as f64 * t).fract() + h as f64).sin() / h as f64)
        .sum();
    (sum * 0.3) as f32
}
/// A plucked string: partials that fade, the high ones first, with a loud
/// second one as in many real strings.
fn pluck(hz: f64, i: usize) -> f32 {
    let t = i as f64 / RATE as f64;
    let top = ((20_000. / hz) as usize).min(40);
    let sum: f64 = (1..=top)
        .map(|h| {
            let place = (std::f64::consts::PI * h as f64 * 0.23).sin() / h as f64;
            let fade = (-t * (0.6 + 0.25 * h as f64)).exp();
            let loud = if h == 2 { 2.5 } else { 1. };
            place * fade * loud * (TAU * (hz * h as f64 * t).fract()).sin()
        })
        .sum();
    (sum * 0.5) as f32
}

#[test]
fn the_tuner_is_within_a_cent_from_the_lowest_string_to_four_kilohertz() {
    let mut finder = Finder::new(16384, Rate::FILE);
    type Wave<'a> = &'a dyn Fn(f64, usize) -> f32;
    let sine = |hz: f64, i: usize| (TAU * (hz * i as f64 / 48000.).fract()).sin() as f32 * 0.3;
    let all: [(&str, Wave); 3] = [("sine", &sine), ("saw", &saw), ("pluck", &pluck)];
    for (name, wave) in all {
        let mut worst = (0f64, 0f64);
        for hz in pitches() {
            let x: Vec<f32> = (0..16384).map(|i| wave(hz, i + 700)).collect();
            let found = finder.find(|i| x[i], 25., 5000.);
            let found = found.unwrap_or_else(|| panic!("{name} {hz}: nothing"));
            let off = (1200. * (found.hz as f64 / hz).log2()).abs();
            assert!(off < 1., "{name} at {hz:.2} Hz: {} is off", found.hz);
            assert!(found.sure > 0.8, "{name} {hz} {}", found.sure);
            if off > worst.0 {
                worst = (off, hz);
            }
        }
        measure!(
            "tuner on a {name}: worst {:.3} cents, at {:.1} Hz",
            worst.0,
            worst.1
        );
    }
}

#[test]
fn hard_signals_keep_their_octave_and_noise_has_no_pitch() {
    let mut finder = Finder::new(8192, Rate::FILE);
    // The fundamental nearly missing beside its overtones.
    for hz in [55f64, 98., 196., 440.] {
        let x = |i: usize| {
            let t = i as f64 / 48000.;
            let partial = |h: f64, level: f64| (TAU * hz * h * t + h).sin() * level;
            (partial(1., 0.05) + partial(2., 0.3) + partial(3., 0.3) + partial(4., 0.1)) as f32
        };
        let found = finder.find(x, 30., 2000.).unwrap();
        assert!(
            (found.hz as f64 / hz - 1.).abs() < 1e-3,
            "{hz} {}",
            found.hz
        );
    }
    let x = noise(8192);
    assert!(finder
        .find(|i| x[i * 2], 30., 2000.)
        .is_none_or(|f| f.sure < 0.6));
    assert_eq!(finder.find(|_| 0., 30., 2000.), None);
    assert_eq!(finder.find(|_| 0.4, 30., 2000.), None);
    assert_eq!(finder.find(|_| f32::NAN, 30., 2000.), None);
    // A little noise under a tone does no harm.
    let y = |i: usize| (i as f32 * TAU as f32 * 220. / 48000.).sin() * 0.3 + x[i] * 0.03;
    let found = finder.find(y, 30., 2000.).unwrap();
    assert!((1200. * (found.hz / 220.).log2()).abs() < 1.5);
}

#[test]
fn notes_are_named_against_any_reference() {
    assert_eq!(note(440., 440.), (69, 0.));
    let (key, cents) = note(440., 442.);
    assert!(key == 69 && (cents + 7.85).abs() < 0.01, "{cents}");
    assert_eq!(note(27.5, 440.).0, 21);
    let (key, cents) = note(466.16, 440.);
    assert!(key == 70 && cents.abs() < 0.1);
}

#[test]
fn the_page_hears_the_tap_even_when_the_tuner_is_mute() {
    let mut m = named(Kind::Tuner, &[("Mute", 1.)]);
    let tap = Arc::new(Tap::default());
    let mut rack = Rack::new(&patch(vec![m.clone()]), 120).unwrap();
    let all = [(0u16, tap.clone())];
    rack.watch(all.iter().map(|(id, tap)| (*id, tap)));
    let hz = 110. * 2f64.powf(5. / 1200.);
    let wave = |i: usize| (TAU * (hz * i as f64 / 48000.).fract()).sin() as f32 * 0.3;
    let mut reading = Reading::new(Rate::FILE);
    let mut phases = vec![];
    for block in 0..200 {
        let mut b: Vec<f32> = (0..256).flat_map(|i| [wave(block * 256 + i); 2]).collect();
        rack.process(&mut b, block as u64 * 256);
        assert_eq!(peak(&b), 0.);
        reading.update(&tap, &m.params, 256. / 48000.);
        if block > 100 {
            phases.push(reading.now.unwrap().phase);
        }
    }
    let now = reading.now.unwrap();
    assert_eq!(now.key, 45);
    assert!((now.cents - 5.).abs() < 0.2, "{}", now.cents);
    // The strobe turns as often as the string is ahead in a second.
    let ahead = (hz - 110.) as f32;
    phases.dedup();
    let turned: f32 = phases
        .windows(2)
        .map(|w| (w[1] - w[0] + 1.5).rem_euclid(1.) - 0.5)
        .sum();
    let seconds = phases.len() as f32 * 1024. / 48000.;
    assert!(
        (turned.abs() / seconds - ahead).abs() < 0.03,
        "{turned} {seconds}"
    );
    // Another reference moves the needle.
    m.params[0] = 442.;
    for _ in 0..4 {
        tap.write(&[0.1; 2048], &[0.; 2048]);
    }
    // Silence takes the note away after a while.
    let quiet = vec![0f32; 4096];
    for _ in 0..60 {
        tap.write(&quiet, &quiet);
        reading.update(&tap, &m.params, 2048. / 48000.);
    }
    assert_eq!(reading.now, None);
    // Unmuted it changes nothing at all.
    let x = noise(2000);
    assert_eq!(render(&patch(vec![with(Kind::Tuner, &[])]), &x), x);
}

/// The strongest frequency near a wanted one, in cents from it.
fn off(y: &[f32], hz: f64, frames: std::ops::Range<usize>) -> f64 {
    let cents = (-60..=60).map(|c| c as f64 * 2.);
    let level = |c: f64| tone(y, hz * 2f64.powf(c / 1200.), frames.clone()).0;
    cents
        .max_by(|a, b| level(*a).total_cmp(&level(*b)))
        .unwrap()
}
#[test]
fn the_follower_plays_its_interval_with_the_voice() {
    let voice: Vec<f32> = (0..96000)
        .flat_map(|i| {
            let hz = if i < 48000 { 220. } else { 330. };
            [saw(hz, i) * 0.8; 2]
        })
        .collect();
    for speed in 0..3 {
        let set = [
            ("Mix", 1.),
            ("Shape", 0.),
            ("Octave", 2.),
            ("Interval", 7.),
            ("Tracking", speed as f32),
        ];
        let y = render(&patch(vec![named(Kind::PitchFollower, &set)]), &voice);
        let up = 2f64.powf(7. / 12.) / 2.;
        for (hz, part) in [(220., 20000..44000), (330., 68000..92000)] {
            let cents = off(&y, hz * up, part.clone());
            assert!(cents.abs() <= 4., "{speed} {hz} {cents}");
        }
    }
    // It is as loud as the voice, and silent with it.
    let mut x = sine(200., 0.5, 48000);
    x[48000..].fill(0.);
    let set = [("Mix", 1.), ("Shape", 0.), ("Octave", 3.)];
    let y = render(&patch(vec![named(Kind::PitchFollower, &set)]), &x);
    let loud = peak(&y[30000..47000]);
    assert!((loud - 0.5).abs() < 0.05, "{loud}");
    assert!(peak(&y[95000..]) < 1e-3);
    // Ring modulation leaves the sum and the difference.
    let x = sine(300., 0.5, 48000);
    let set = [("Mix", 1.), ("Shape", 0.), ("Octave", 4.), ("Combine", 1.)];
    let y = render(&patch(vec![named(Kind::PitchFollower, &set)]), &x);
    let level = |hz: f64| db(tone(&y, hz, 20000..48000).0);
    assert!(level(300.) > -14. && level(900.) > -14. && level(600.) < -45.);
}
