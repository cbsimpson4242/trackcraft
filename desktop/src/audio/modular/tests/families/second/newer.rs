// SPDX-License-Identifier: GPL-3.0-or-later
//! The third part of the modules, and what older ones have gained.
use super::{super::super::quality::aliasing, *};
use crate::session::Rate;
use crate::audio::{instruments::Zone, modular::run::sixteen::sort};
use crate::session::key::{Key, Tonal, SCALES};

/// A steady tone that starts somewhere in its cycle.
fn sung(hz: f32, frames: usize, partials: &[f32]) -> Vec<f32> {
    let one = |i: usize| {
        let t = i as f64 * hz as f64 / RATE as f64 + 0.13;
        let all = partials.iter().enumerate();
        all.map(|(k, a)| *a as f64 * (std::f64::consts::TAU * t * (k + 1) as f64).sin())
            .sum::<f64>() as f32
    };
    (0..frames).map(one).collect()
}
fn last(x: &[f32]) -> f32 {
    *x.last().unwrap()
}
/// Plays a patch along the timeline in blocks of these sizes.
fn along(p: &Patch, tonal: Option<&Tonal>, frames: usize, sizes: &[usize]) -> Vec<f32> {
    let mut e = Engine::new(p, 120).unwrap();
    if let Some(t) = tonal {
        e.keyed(t.line());
    }
    let (mut out, mut at) = (vec![], 0);
    let mut sizes = sizes.iter().cycle();
    while out.len() < frames * 2 {
        let mut x = vec![0.; sizes.next().unwrap() * 2];
        e.process(&mut x, &[], at);
        at += x.len() as u64 / 2;
        out.extend(x);
    }
    out.truncate(frames * 2);
    out.iter().step_by(2).copied().collect()
}

// ------------------------------------------------------------------ tuner

#[test]
fn the_tuner_reads_notes_to_a_cent() {
    let partials: [&[f32]; 3] = [&[0.3], &[0.2, 0.15, 0.1, 0.05], &[0.05, 0.2, 0.2, 0.1]];
    for (hz, key, cents) in [
        (440., 69, 0.),
        (55., 33, 0.),
        (82.406_9, 40, 0.),
        (261.625_58, 60, 0.),
        (445., 69, 19.56),
        (1046.5 * 0.98, 84, -34.98),
        (2093., 96, 0.),
    ] {
        for part in partials {
            let x = sung(hz, 48000, part);
            let b = Bench::new(Kind::Tuner, &[], &[0], &[]);
            let pitch = last(&b.run(1, &x, &[])[0]);
            let (k, c) = crate::audio::modular::tuned(pitch, 440.);
            assert_eq!(k, key, "{hz} Hz");
            assert!((c - cents).abs() < 1., "{hz} Hz: {c} cents and not {cents}");
            // The other outputs say the same.
            let off = last(&b.run(2, &x, &[])[0]);
            assert!((off * 50. - cents).abs() < 1., "{off}");
            assert_eq!(last(&b.run(3, &x, &[])[0]), 1.);
            // The sound passes unchanged.
            assert!(b.run(0, &x, &[])[0] == x);
        }
    }
    // Another reference moves the note and not the pitch.
    let x = sung(442., 48000, &[0.3]);
    let b = Bench::new(Kind::Tuner, &[("Reference", 442.)], &[0], &[]);
    assert!(last(&b.run(2, &x, &[])[0]).abs() < 0.02);
    // The same pitch at every rate that a patch can run at.
    for times in [2, 4] {
        let mut b = Bench::new(Kind::Tuner, &[], &[0], &[]);
        b.patch.oversample = times;
        let pitch = last(&b.run(1, &sung(445., 48000, &[0.3]), &[])[0]);
        let c = crate::audio::modular::tuned(pitch, 440.).1;
        assert!((c - 19.56).abs() < 1., "{times}: {c}");
    }
}
#[test]
fn the_tuner_hears_nothing_where_there_is_no_note() {
    let b = Bench::new(Kind::Tuner, &[], &[0], &[]);
    for x in [
        vec![0.; 24000],
        super::super::super::noise(48000)[..48000].to_vec(),
    ] {
        assert_eq!(last(&b.run(3, &x, &[])[0]), 0.);
    }
    // The note stays on show when it is over.
    let mut x = sung(440., 24000, &[0.3]);
    x.resize(48000, 0.);
    assert_eq!(last(&b.run(3, &x, &[])[0]), 0.);
    let kept = last(&b.run(1, &x, &[])[0]);
    assert!((kept - 0.75).abs() < 5e-3, "{kept}");
}

// ----------------------------------------------------- the project's key

#[test]
fn steps_count_through_every_scale() {
    // By hand, from two below the root to nine above.
    let minor = [-4, -2, 0, 2, 3, 5, 7, 8, 10, 12, 14, 15];
    let set = [("Root", 2.), ("Scale", 2.), ("Reads", 2.)];
    let place = kinds::SCALES
        .iter()
        .position(|s| *s == crate::session::key::SHORT[1]);
    let set = [set[0], ("Scale", place.unwrap() as f32), set[2]];
    for (n, want) in (-2..10).zip(minor) {
        let x = vec![n as f32 + 0.3; 64];
        let y = last(&through(Kind::ScaleSteps, &set, &x));
        near(y, (2. + want as f32) / 12., 1e-6);
        let b = Bench::new(Kind::ScaleSteps, &set, &[0], &[]);
        assert_eq!(last(&b.run(1, &x, &[])[0]), n as f32);
    }
    // Every scale there is, against its own notes.
    for (k, name) in kinds::SCALES.iter().enumerate() {
        let steps = run::to_mask(k);
        let notes: Vec<i32> = (0..36).filter(|n| steps >> (n % 12) & 1 != 0).collect();
        for (n, want) in notes.iter().enumerate().take(20) {
            let set = [("Scale", k as f32), ("Reads", 2.)];
            let y = last(&through(Kind::ScaleSteps, &set, &[n as f32; 8]));
            near(y, *want as f32 / 12., 1e-6);
        }
        assert!(!notes.is_empty(), "{name}");
    }
    // A way from 0 to 1, and one from -1 to 1, in eight equal parts.
    let major = [0, 2, 4, 5, 7, 9, 11, 12];
    for (reads, low) in [(0., 0.), (1., -1.)] {
        for (n, want) in major.iter().enumerate() {
            let size = (1. - low) / 8.;
            for part in [0.02, 0.98] {
                let set = [("Scale", 1.), ("Reads", reads)];
                let x = [low + size * (n as f32 + part); 8];
                near(
                    last(&through(Kind::ScaleSteps, &set, &x)),
                    *want as f32 / 12.,
                    1e-6,
                );
            }
        }
        // It ends with the last one.
        let set = [
            ("Scale", 1.),
            ("Reads", reads),
            ("First", 1.),
            ("Octave", -1.),
        ];
        near(
            last(&through(Kind::ScaleSteps, &set, &[5.; 8])),
            2. / 12.,
            1e-6,
        );
    }
    // A pulse of a millisecond for each new note, and none for the first.
    let set = [("Scale", 1.), ("Reads", 2.)];
    let b = Bench::new(Kind::ScaleSteps, &set, &[0], &[]);
    let x: Vec<f32> = (0..4000).map(|i| (i / 1000) as f32).collect();
    let y = &b.run(2, &x, &[])[0];
    assert_eq!(ups(y), [1000, 2000, 3000]);
    assert_eq!(y.iter().sum::<f32>(), 3. * 48.);
}
#[test]
fn the_key_is_told_through_its_changes() {
    let mut tonal = Tonal::default();
    tonal.set(0, Some(Key::new(0, 0)));
    tonal.change(1003, Some(Key::new(3, 1))).unwrap();
    tonal.change(2500, Some(Key::new(9, 4))).unwrap();
    tonal.change(3000, None).unwrap();
    let ask = |kind: Kind, output: u8, input: f32, sizes: &[usize]| {
        let mut p = patch(
            &[(Kind::Constant, &[]), (kind, &[]), (Kind::Output, &[])],
            &[(0, 0, 1, 0, 1.), (1, output, 2, 0, 1.)],
        );
        p.nodes[0].params[0] = input;
        if kind == Kind::ScaleSteps {
            p.nodes[1].params[2] = 2.;
            p.nodes[1].tonal = true;
        }
        assert_eq!(Patch::from_json(&p.to_json().unwrap()).unwrap(), p);
        along(&p, Some(&tonal), 4000, sizes)
    };
    let table = [
        (500, 0., 1., 0.),
        (1002, 0., 1., 0.),
        (1003, 3., 2., 1.),
        (2499, 3., 2., 1.),
        (2500, 9., 5., 1.),
        (3000, 0., 0., 0.),
    ];
    let outs: Vec<Vec<f32>> = (0..5)
        .map(|k| {
            let y = ask(Kind::RootKey, k, 5. / 12., &[256]);
            assert!(y == ask(Kind::RootKey, k, 5. / 12., &[1, 77, 512, 33]));
            y
        })
        .collect();
    for (frame, root, scale, minor) in table {
        near(outs[0][frame], root / 12., 1e-6);
        assert_eq!((outs[1][frame], outs[2][frame]), (scale, minor), "{frame}");
        // F belongs to the first two keys and not to A Dorian.
        let inside = !(2500..3000).contains(&frame);
        assert_eq!(outs[3][frame] > 0.5, inside, "{frame}");
    }
    assert_eq!(ups(&outs[4]), [1003, 2500, 3000]);
    // The fourth step above the root, in each of the keys.
    let y = ask(Kind::ScaleSteps, 0, 2., &[256]);
    assert!(y == ask(Kind::ScaleSteps, 0, 2., &[5, 300, 64]));
    let third = |key: Key| {
        let steps = SCALES[key.scale as usize].steps;
        let at = (0..12).filter(|n| steps >> n & 1 != 0).nth(2).unwrap();
        (key.root as f32 + at as f32) / 12.
    };
    for (frame, want) in [
        (1002, third(Key::new(0, 0))),
        (1003, third(Key::new(3, 1))),
        (2600, third(Key::new(9, 4))),
        (3999, 2. / 12.),
    ] {
        near(y[frame], want, 1e-6);
    }
}

// --------------------------------------------------- the front of a patch

#[test]
fn a_button_and_its_lamp_work_together() {
    for on in [0., 1.] {
        let set = [("Button", on)];
        assert_eq!(source(Kind::ToggleIn, &set, 100), vec![on; 100]);
        let b = Bench::new(Kind::ToggleIn, &set, &[], &[]);
        assert_eq!(b.run(1, &[0.; 100], &[])[0], vec![1. - on; 100]);
        // Every pulse at the input turns it over.
        let b = Bench::new(Kind::ToggleIn, &set, &[0], &[]);
        let y = &b.run(0, &pulses(400, 100, 10), &[])[0];
        for (i, v) in y.iter().enumerate() {
            assert_eq!(*v, if (i / 100) % 2 == 0 { 1. - on } else { on }, "{i}");
        }
    }
    let y = through(Kind::ToggleOut, &[], &[0.2, 0.6, 1., 0.5, 2.]);
    assert_eq!(y, [0., 1., 1., 0., 1.]);
}

// ----------------------------------------------------------- shared phase

#[test]
fn one_phase_is_the_same_for_all_voices() {
    // Two hundred beats a minute, so that a beat has 14,400 frames.
    let set = [("Rate", 0.5), ("Offset", 0.25)];
    let b = Bench::new(Kind::SharedPhase, &set, &[], &[]).at(200);
    let y = &b.run(0, &vec![0.; 60000], &[])[0];
    for (i, v) in y.iter().enumerate() {
        let want = (i as f64 / 28800. + 0.25).fract() as f32;
        let off = (v - want).abs();
        assert!(off.min(1. - off) < 1e-6, "{i}: {v} and {want}");
    }
    // In seconds the tempo does not matter, and in bars there are four beats.
    for (counts, frames) in [(1., 57600.), (2., 48000.)] {
        let b = Bench::new(Kind::SharedPhase, &[("Counts", counts)], &[], &[]).at(200);
        let y = &b.run(0, &vec![0.; 30000], &[])[0];
        near(y[14400], 14400. / frames, 1e-6);
    }
    let run = |way: f32| {
        let set = [("Runs", way), ("Counts", 2.), ("Rate", 4.)];
        source(Kind::SharedPhase, &set, 30000)
    };
    let (forward, back, both) = (run(0.), run(1.), run(2.));
    for i in 1..11999 {
        near(forward[i] + back[i], 1., 1e-5);
        near(both[i], forward[i], 1e-6);
        near(both[12000 + i], 1. - forward[i], 1e-5);
    }
    // Voices that begin at different times read the same. Their notes are only
    // there to make them different.
    let mut p = patch(
        &[
            (Kind::SharedPhase, &[(1, 0.7)]),
            (Kind::Note, &[]),
            (Kind::Vca, &[]),
            (Kind::Output, &[]),
        ],
        &[(0, 0, 2, 0, 1.), (1, 1, 2, 1, 1.), (2, 0, 3, 0, 1.)],
    );
    p.voices = 4;
    let many = play(
        &p,
        24000,
        &[(0, 60, 100), (5003, 64, 100), (11111, 67, 100)],
    );
    let one = play(&p, 24000, &[(0, 60, 100)]);
    for (from, voices) in [(1000, 1.), (6100, 2.), (12200, 3.)] {
        for i in from..from + 4000 {
            near(many[i * 2], voices * one[i * 2], 1e-5);
        }
    }
    // A note that comes later finds the phase where the song has it.
    let late = play(&p, 24000, &[(11111, 60, 100)]);
    for i in 13000..23000 {
        assert_eq!(late[i * 2], one[i * 2]);
    }
}

// ---------------------------------------------------------------- filters

const KIND: Kind = Kind::Sixteen;
#[test]
fn sixteen_filters_answer_as_they_are_drawn() {
    use sort::*;
    let n = sixteen::TYPES.len();
    assert_eq!(n, 16);
    for kind in 0..n {
        for (resonance, db) in [(0., 6.), (0.6, -12.), (0.3, 18.)] {
            let set = [
                ("Cutoff", 1000.),
                ("Resonance", resonance),
                ("Gain", db),
                ("Type", kind as f32),
            ];
            let y = through(KIND, &set, &click(32768, 0.5));
            for hz in [60., 250., 700., 1000., 1300., 3000., 9000., 16000.] {
                let real = size(answer(&y, hz)) - size((0.5, 0.));
                let drawn = sixteen::response(kind, hz as f32, [1000., resonance, db], 48000.);
                let drawn = 20. * drawn.max(1e-5).log10() as f64;
                assert!(
                    (real - drawn).abs() < 0.1 || real < -60. && drawn < -60.,
                    "{} at {hz}: {real:.2} and {drawn:.2} dB",
                    sixteen::TYPES[kind]
                );
            }
        }
    }
    // What the names promise, by hand.
    let at = |kind: usize, hz: f32, r: f32, gain: f32| {
        20. * sixteen::response(kind, hz, [1000., r, gain], 48000.)
            .max(1e-6)
            .log10()
    };
    for (kind, far, slope) in [
        (LOW_SINGLE, 4000., -6.),
        (LOW, 2000., -12.),
        (LOW_STEEP, 2000., -24.),
        (HIGH_SINGLE, 60., -6.),
        (HIGH, 60., -12.),
        (HIGH_STEEP, 60., -24.),
        (BAND, 60., -6.),
        (BAND_STEEP, 60., -12.),
    ] {
        let next = if far > 1000. { far * 2. } else { far / 2. };
        let fall = at(kind, next, 0., 0.) - at(kind, far, 0., 0.);
        assert!(
            (fall - slope).abs() < 2.2,
            "{}: {fall}",
            sixteen::TYPES[kind]
        );
        let inside = if kind == BAND || kind == BAND_STEEP {
            1000.
        } else if far > 1000. {
            30.
        } else {
            18000.
        };
        near(at(kind, inside, 0., 0.), 0., 0.1);
    }
    for kind in [LOW_SINGLE, HIGH_SINGLE, LOW, HIGH, LOW_STEEP, HIGH_STEEP] {
        near(at(kind, 1000., 0., 0.), -3.01, 0.02);
    }
    for (kind, low, mid, high) in [
        (PEAK, 0., 9., 0.),
        (LOW_SHELF, 9., 4.5, 0.),
        (HIGH_SHELF, 0., 4.5, 9.),
        // The mean of the power of both ends.
        (TILT, -4.5, 2.005, 4.5),
        (PASS, 0., 0., 0.),
        (PASS_TWICE, 0., 0., 0.),
        (NOTCH, 0., -120., 0.),
        (NOTCH_WIDE, 0., -120., 0.),
    ] {
        near(at(kind, 21., 0., 9.), low, 0.1);
        near(at(kind, 20000., 0., 9.), high, 0.1);
        let here = at(kind, 1000., 0., 9.);
        assert!(
            (here - mid).abs() < 0.1 || here < -60. && mid < -60.,
            "{here}"
        );
    }
    // Without gain, those that have any do nothing at all.
    let x = super::super::super::noise(4000);
    for kind in [PEAK, LOW_SHELF, HIGH_SHELF, TILT] {
        let y = through(KIND, &[("Type", kind as f32), ("Gain", 0.)], &x[..2000]);
        same(&y, &x[..2000], 1e-5);
    }
    // The all-pass turns the phase by half a turn at its cutoff.
    let turned = |kind: usize| {
        let y = through(KIND, &[("Type", kind as f32)], &click(32768, 1.));
        let (re, im) = answer(&y, 1000.);
        (re, im)
    };
    let (re, im) = turned(PASS);
    assert!((re + 1.).abs() < 1e-2 && im.abs() < 1e-2, "{re} {im}");
    let (re, im) = turned(PASS_TWICE);
    assert!((re - 1.).abs() < 1e-2 && im.abs() < 1e-2, "{re} {im}");
}
#[test]
fn sixteen_filters_stay_calm_under_the_fastest_cutoff() {
    let frames = 96000;
    let x: Vec<f32> = sung(180., frames, &[0.4, 0.2, 0.1]);
    for (rate, deep) in [(997., 4.), (6007., 7.), (23000., 9.)] {
        let push: Vec<f32> = tone(rate, frames).iter().map(|v| v * deep).collect();
        for kind in 0..16 {
            for resonance in [0., 0.7, 1.] {
                let set = [
                    ("Type", kind as f32),
                    ("Resonance", resonance),
                    ("Gain", 12.),
                ];
                let [y, _] = Bench::new(KIND, &set, &[0], &[1]).run(0, &x, &push);
                let top = peak(&y);
                // Twelve decibels, and what a peak at full resonance rings by.
                assert!(top.is_finite() && top < 60., "{kind} {resonance}: {top}");
                // It does not grow: the end is no louder than the middle.
                let (a, b) = (peak(&y[24000..60000]), peak(&y[60000..]));
                assert!(b < a * 1.5 + 0.1, "{kind} {resonance} {rate}: {a} {b}");
            }
        }
    }
}
const ROUGH: [Kind; 3] = [Kind::Fizz, Kind::Grit, Kind::Ripple];
/// The three filters with a character answer quiet sound as they are drawn, at
/// every rate that the engine has and at several times that.
#[test]
fn rough_filters_answer_as_they_are_drawn() {
    use crate::audio::modular::run::rough::{leak, place, response, Model, Side, Tune, MODELS};
    for own in [44_100, 48_000, 96_000, 192_000] {
        let own = Rate::try_from(own).unwrap();
        let rate = own.f32();
        for model in MODELS {
            for (cutoff, resonance, edge) in [
                (1000., 0., 0.),
                (300., 0.5, 1.),
                (1000., 0.8, 0.5),
                (4000., 0.7, 0.2),
                (900., 0.6, -0.7),
            ] {
                let tune = Tune::new(model, place(cutoff, rate), resonance, edge, leak(own));
                let mut side = Side::new();
                let frames = 65536;
                let x = |i| if i == 0 { 1e-3 } else { 0. };
                let y: Vec<f32> = (0..frames).map(|i| side.run(&tune, x(i))).collect();
                for hz in [60., 250., 700., 1000., 1300., 3000., 9000.] {
                    // The tests count in frames of 48 kHz.
                    let real = size(answer(&y, hz * 48000. / rate as f64)) + 60.;
                    let set = [cutoff, resonance, edge];
                    let [re, im] = response(model, hz as f32, set, own);
                    let drawn = 20. * re.hypot(im).max(1e-5).log10() as f64;
                    assert!(
                        (real - drawn).abs() < 0.3 || real < -60. && drawn < -60.,
                        "{model:?} {set:?} at {hz} of {rate}: {real:.2} and {drawn:.2} dB"
                    );
                }
            }
        }
    }
    // By hand: 12 dB an octave in the end, and nothing lost far below.
    let fast = Rate::try_from(192_000).unwrap();
    let at = |model, hz: f32, r: f32, edge: f32| {
        let [re, im] = response(model, hz, [1000., r, edge], fast);
        20. * re.hypot(im).log10()
    };
    let [re, im] = response(Model::Grit, 20., [1000., 0., 0.], Rate::FILE);
    near(20. * re.hypot(im).log10(), 0., 0.1);
    near(at(Model::Ripple, 20., 0., 0.), 0., 0.1);
    let fall = at(Model::Ripple, 16000., 0., 0.) - at(Model::Ripple, 8000., 0., 0.);
    near(fall, -12., 0.5);
    // By hand: the four all-passes stand at an eighth, three, five and seven
    // eighths of the cutoff and turn by twice atan((x / m) / (1 - x²)) each. What
    // goes back helps where they turn by an odd number of half turns together,
    // and takes away at the even ones.
    let peaks = [94.9, 386.4, 674.2];
    let dips = [247.5, 537.1, 835.];
    for (peak, dip) in peaks.into_iter().zip(dips) {
        let level = |hz: f32| at(Model::Ripple, hz, 0.6, 0.);
        assert!(level(peak) > level(dip) + 9., "{peak} {dip}");
        // The low-pass around it moves them only a little.
        let around = |hz: f32| (-60..=60).map(move |d| hz + d as f32);
        let high = around(peak).max_by(|a, b| level(*a).total_cmp(&level(*b)));
        let low = around(dip).min_by(|a, b| level(*a).total_cmp(&level(*b)));
        near(high.unwrap(), peak, 8.);
        near(low.unwrap(), dip, 8.);
    }
    // Crowding moves them all to one end: by hand, the lowest one from 95 Hz to
    // 11.7 Hz or up to 295.8 Hz.
    let lowest = |edge: f32| {
        // Two octaves up, as nothing below 16 Hz is asked for.
        let level = |hz: f32| {
            let [re, im] = response(Model::Ripple, hz, [4000., 0.9, edge], fast);
            re.hypot(im)
        };
        let all = (20..4000).map(|i| i as f32);
        let mut top = all.filter(|hz| level(*hz) > level(hz - 1.) && level(*hz) > level(hz + 1.));
        top.next().unwrap() / 4.
    };
    near(lowest(-1.), 11.7, 2.);
    near(lowest(0.), 94.9, 2.);
    near(lowest(1.), 295.8, 4.);
}
/// None of them runs away, whatever comes in and however it is set, and each
/// falls silent when nothing does.
#[test]
fn rough_filters_stay_calm_and_fall_silent() {
    use crate::audio::modular::run::rough::{leak, place, Side, Tune, MODELS};
    let hiss = super::super::super::noise(12000);
    for rate in [44_100f32, 48_000., 96_000., 192_000., 384_000.] {
        for model in MODELS {
            for cutoff in [16., 200., 3000., 20000.] {
                for resonance in [0., 0.6, 1.] {
                    for edge in [-1., 0., 0.5, 1.] {
                        let tune = Tune::new(model, place(cutoff, rate), resonance, edge, leak(Rate::FILE));
                        let mut side = Side::new();
                        let name = format!("{model:?} {cutoff} {resonance} {edge} at {rate}");
                        assert!((0..64).all(|_| side.run(&tune, 0.) == 0.), "{name}");
                        let mut top = 0f32;
                        // An impulse, then loud noise.
                        top = top.max(side.run(&tune, 64.).abs());
                        for x in &hiss[..6000] {
                            let y = side.run(&tune, x * 64.);
                            assert!(y.is_finite(), "{name}");
                            top = top.max(y.abs());
                        }
                        assert!(top < 16., "{name}: {top}");
                        // The longest ring lasts some hundreds of cycles, and a
                        // middle that was moved needs a moment to go back.
                        let long = (rate / cutoff * 260.).clamp(20_000., 400_000.) as usize;
                        let mut left = 0f32;
                        for i in 0..long + 512 {
                            let y = side.run(&tune, 0.);
                            if i > long {
                                left = left.max(y.abs());
                            }
                        }
                        if cutoff >= 200. {
                            assert!(left < 2e-2, "{name} still at {left}");
                        }
                    }
                }
            }
        }
    }
    // A cutoff and an edge that are pushed around at the speed of sound.
    let frames = 48000;
    let x: Vec<f32> = sung(180., frames, &[0.4, 0.2, 0.1]);
    for (hz, deep) in [(997., 4.), (6007., 7.), (23000., 9.)] {
        let push: Vec<f32> = tone(hz, frames).iter().map(|v| v * deep).collect();
        for kind in ROUGH {
            for input in 1..4 {
                let name = kind.info().params[1].name;
                let set = [(name, 1.), ("Drive", 36.)];
                let [y, _] = Bench::new(kind, &set, &[0], &[input]).run(0, &x, &push);
                let top = peak(&y);
                assert!(top.is_finite() && top < 16., "{kind:?} {input}: {top}");
            }
        }
    }
}
/// What each of them is there for.
#[test]
fn rough_filters_have_their_own_dirt() {
    // How much of a tone comes out at other places than its own.
    let dirt = |kind: Kind, set: &[(&str, f32)], level: f32| {
        let x: Vec<f32> = tone(300., 48000).iter().map(|v| v * level).collect();
        let y = &through(kind, set, &x)[16000..];
        let own = size(answer(y, 300.));
        let others = (2..12).map(|k| size(answer(y, 300. * k as f64)));
        others.fold(f64::MIN, f64::max) - own
    };
    let fizz = |edge: f32, level| {
        let set = [("Cutoff", 300.), ("Resonance", 0.7), ("Break-up", edge)];
        dirt(Kind::Fizz, &set, level)
    };
    let grit = |edge: f32, level| {
        let set = [("Cutoff", 300.), ("Resonance", 0.7), ("Bite", edge)];
        dirt(Kind::Grit, &set, level)
    };
    // Quiet sound stays clean, loud sound does not, and more so at the top.
    for (name, quiet, soft, hard) in [
        ("fizz", fizz(1., 1e-4), fizz(0., 0.5), fizz(1., 0.5)),
        ("grit", grit(1., 1e-4), grit(0., 0.5), grit(1., 0.5)),
    ] {
        assert!(quiet < -50., "{name}: {quiet}");
        assert!(hard > soft && hard > -25., "{name}: {soft} {hard}");
    }
}
/// The picture of the vowels is what a click leaves behind.
#[test]
fn vowels_answer_as_they_are_drawn() {
    use crate::audio::modular::run::spoken::Drawn;
    for wiring in 0..3 {
        for from in [0., 4., 15.] {
            let set = [
                ("Vowel", 1.5),
                ("Wiring", wiring as f32),
                ("From vowel", from),
                ("To vowel", 7.),
                ("Morph", 0.3),
                ("Shift", 3.),
            ];
            let y = through(Kind::Vowel, &set, &click(32768, 1.));
            let mut node = super::super::super::super::Node::new(Kind::Vowel);
            for (name, v) in set {
                let at = node.kind.info().params.iter().position(|p| p.name == name);
                node.params[at.unwrap()] = v;
            }
            let drawn = Drawn::new(&node.params, 48000.);
            for hz in [100., 300., 700., 1500., 2600., 6000.] {
                let real = size(answer(&y, hz));
                let drawn = 20. * drawn.gain(hz as f32).log10() as f64;
                assert!((real - drawn).abs() < 0.1, "{wiring} {from} {hz}: {real} {drawn}");
            }
        }
    }
}
#[test]
fn vowels_have_five_voices_and_three_wirings() {
    // The first voice, side by side, is what it always was: the peaks lie at
    // the formants of the letter.
    let near_peak = |voice: f32, wiring: f32, hz: f64| {
        let set = [("Voice", voice), ("Wiring", wiring), ("Sharpness", 1.)];
        let y = through(Kind::Vowel, &set, &click(32768, 1.));
        let here = size(answer(&y, hz));
        [0.8, 1.25]
            .iter()
            .all(|by| size(answer(&y, hz * by)) < here - 3.)
    };
    for (voice, first) in [650., 800., 800., 660., 600.].iter().enumerate() {
        for wiring in 0..3 {
            assert!(
                near_peak(voice as f32, wiring as f32, *first),
                "voice {voice}, wiring {wiring}"
            );
        }
    }
    // In a row, what lies far below the peaks still comes through.
    let low = |wiring: f32| gain(Kind::Vowel, &[("Wiring", wiring)], 0, 60.);
    assert!(low(1.) > low(0.) + 10., "{} {}", low(1.), low(0.));
    // Turned, the hole between the first two formants is filled.
    let hole = |wiring: f32| gain(Kind::Vowel, &[("Wiring", wiring)], 0, 840.);
    assert!(hole(2.) > hole(0.) + 1., "{} {}", hole(2.), hole(0.));
}
/// Spoken vowels stand where they were measured, go from one to the other in
/// even steps, and leave the sung ones as they were.
#[test]
fn any_two_spoken_vowels_can_be_mixed() {
    use crate::audio::modular::run::spoken::{between, peaks, FROM, NAMES};
    let near = |a: f32, b: f32, by: f32| assert!((a - b).abs() <= by, "{a}, not {b}");
    let place = |name: &str| NAMES.iter().position(|n| *n == name).unwrap();
    // Means of 66 takes of men and 25 of women, and the levels that the men
    // were measured with.
    let i = peaks(0, place("Eng. heed"));
    assert_eq!([i[0][0], i[1][0], i[2][0]], [267., 2294., 2937.]);
    let a = peaks(1, place("Dutch aa"));
    assert_eq!([a[0][0], a[1][0], a[2][0]], [986., 1443., 2778.]);
    for (name, second, third) in [
        ("Dutch oe", -13.0, -36.0),
        ("Dutch aa", -5.6, -20.5),
        ("Dutch ie", -19.5, -20.6),
        ("Dutch e", -11.5, -18.2),
        ("Dutch oo", -7.4, -29.9),
        ("Dutch uu", -18.1, -22.9),
    ] {
        let p = peaks(0, place(name));
        assert_eq!(p[0][1], 0.);
        near(p[1][1], second, 3.);
        near(p[2][1], third, 8.5);
    }
    for speaker in 0..3 {
        for (vowel, name) in NAMES.iter().enumerate() {
            let p = peaks(speaker, vowel);
            assert!(p.windows(2).all(|w| w[0][0] < w[1][0]), "{name}");
            assert!(p.iter().all(|x| (-40. ..12.).contains(&x[1]) && x[2] > 60.));
        }
    }
    // Halfway lies the middle in pitch.
    let half = between(&i, &a, 0.5);
    near(half[0][0], (267f32 * 986.).sqrt(), 0.1);
    near(half[1][1], (i[1][1] + a[1][1]) / 2., 1e-4);

    // The filter has its peaks there, moved by Shift as well.
    let from = |name: &str| FROM.iter().position(|n| *n == name).unwrap() as f32;
    let highest = |set: &[(&str, f32)], from: f64, to: f64| {
        let mut all = vec![("Sharpness", 0.8)];
        all.extend_from_slice(set);
        let y = through(Kind::Vowel, &all, &click(32768, 1.));
        let steps = (0..200).map(|k| from * (to / from).powf(k as f64 / 199.));
        let sized = steps.map(|hz| (size(answer(&y, hz)), hz));
        sized.fold((f64::MIN, 0.), |a, b| if b.0 > a.0 { b } else { a }).1
    };
    let men = [
        ("From vowel", from("Eng. heed")),
        ("To vowel", place("Dutch aa") as f32),
        ("To speaker", 1.),
    ];
    let set = |more: &[(&'static str, f32)]| [&men[..], more].concat();
    let is = |got: f64, want: f64| assert!((got / want - 1.).abs() < 0.03, "{got}, not {want}");
    is(highest(&set(&[]), 150., 600.), 267.);
    is(highest(&set(&[]), 1500., 2600.), 2294.);
    is(highest(&set(&[("Morph", 1.)]), 600., 1200.), 986.);
    is(highest(&set(&[("Morph", 0.5)]), 300., 900.), 513.);
    is(highest(&set(&[("Shift", 12.)]), 300., 900.), 534.);
    // The singers' settings do nothing then, and the others nothing without.
    let play = |set: &[(&str, f32)]| through(Kind::Vowel, set, &click(4096, 1.));
    assert_eq!(play(&set(&[])), play(&set(&[("Vowel", 3.), ("Voice", 2.)])));
    let unused = [("To vowel", 9.), ("From speaker", 2.), ("Morph", 0.7)];
    assert_eq!(play(&[]), play(&unused));
}

// -------------------------------------------------------------- envelopes

#[test]
fn envelope_models_follow_their_formulas() {
    let gate = pulses(48000, 48000, 24000);
    let set = |model: f32| {
        [
            ("Attack", 100.),
            ("Decay", 200.),
            ("Sustain", 0.5),
            ("Release", 300.),
            ("Curve", 0.8),
            ("Model", model),
        ]
    };
    let (rise, fall, leave) = (4800., 9600., 14400.);
    type Law = fn(f64) -> f64;
    // How far a rise and a fall have come after a part of their time.
    let laws: [(f32, Law, Law); 3] = [
        (1., |x| x, |x| x),
        (
            2.,
            |x| ((6. * x).exp() - 1.) / (6f64.exp() - 1.),
            |x| (1. - (-6. * x).exp()) / (1. - (-6f64).exp()),
        ),
        (
            3.,
            |x| (1. - (-1.5 * x).exp()) / (1. - (-1.5f64).exp()),
            |x| (1. - (-5. * x).exp()) / (1. - (-5f64).exp()),
        ),
    ];
    for (model, up, down) in laws {
        let y = through(Kind::Adsr, &set(model), &gate);
        for i in (0..4800).step_by(97) {
            let want = up((i + 1) as f64 / rise) as f32;
            near(y[i], want, 1e-4);
        }
        for i in (0..9600).step_by(97) {
            let want = 1. - 0.5 * down((i + 1) as f64 / fall) as f32;
            near(y[4800 + i], want, 1e-4);
        }
        for i in (0..14400).step_by(97) {
            let want = 0.5 - 0.5 * down((i + 1) as f64 / leave) as f32;
            near(y[24000 + i], want, 1e-4);
        }
        // Times are met to the sample whatever the model.
        assert_eq!((y[4799], y[24000 + 14399]), (1., 0.));
    }
    // Struck again halfway, a capacitor goes on along the same curve.
    let twice: Vec<f32> = (0..48000).map(|i| f32::from(u8::from(i != 2400))).collect();
    let y = through(Kind::Adsr, &set(3.), &twice);
    let top = y.iter().position(|v| *v == 1.).unwrap();
    assert!((4795..4860).contains(&top), "{top}");
    let y = through(Kind::Adsr, &set(1.), &twice);
    let top = y.iter().position(|v| *v == 1.).unwrap();
    assert!((7195..7205).contains(&top), "{top}");
    // All four kinds have the models and the second output.
    for kind in [Kind::Ad, Kind::Ar, Kind::Adsr, Kind::Ahdsr] {
        let set = [("Attack", 100.), ("Model", 1.), ("Bias", -0.5)];
        let b = Bench::new(kind, &set, &[0], &[]);
        let (own, moved) = (b.run(0, &gate, &[]), b.run(2, &gate, &[]));
        near(own[0][2399], 0.5, 1e-4);
        for (a, b) in own[0].iter().zip(&moved[0]) {
            assert_eq!(*b, a - 0.5);
        }
    }
}

// ------------------------------------------------------------------ sound

/// A recording whose frames say where they are.
fn counted(frames: usize) -> Sample {
    let pcm: Vec<f32> = (0..frames).flat_map(|i| [i as f32 / 10000.; 2]).collect();
    Sample::new(&pcm, 48000).unwrap()
}
fn player(set: &[(&str, f32)], s: Sample) -> Bench {
    let mut all = vec![("Keys", 1.), ("Level", 1.)];
    all.extend_from_slice(set);
    let mut b = Bench::new(Kind::Sample, &all, &[0], &[]);
    b.patch.nodes[2].sample = Some(s);
    b
}
/// Frame of the recording that sounds, in place of its level.
fn place(y: f32) -> f32 {
    y * 10000.
}
#[test]
fn recordings_loop_from_anywhere_and_stop_with_the_gate() {
    let open = vec![1.; 6000];
    let one = |set: &[(&str, f32)], gates: &[f32]| player(set, counted(4000)).run(0, gates, &[]);
    // From a quarter to a half, coming back to three eighths.
    let set = [
        ("Start", 0.25),
        ("End", 0.5),
        ("Loop", 1.),
        ("Loop from", 0.375),
    ];
    let y = &one(&set, &open)[0];
    for (i, v) in y.iter().enumerate().take(6000) {
        let want = if i < 1000 {
            1000 + i
        } else {
            1500 + (i - 1000) % 500
        };
        near(place(*v), want as f32, 0.5);
    }
    // Back and forth between the same places.
    let set = [
        ("Start", 0.25),
        ("End", 0.5),
        ("Loop", 2.),
        ("Loop from", 0.375),
    ];
    let y = &one(&set, &open)[0];
    for i in 0..6000i32 {
        let want = if i < 1000 {
            1000 + i
        } else {
            let t = (i - 1000) % 1000;
            if t < 500 {
                2000 - t
            } else {
                1000 + t
            }
        };
        near(place(y[i as usize]), want as f32, 0.5);
    }
    // The gate closes at 700. The rest dies away within three milliseconds.
    let gate = pulses(6000, 6000, 700);
    for style in [0., 1., 2.] {
        let y = &one(&[("Gated", 1.), ("Loop", style)], &gate)[0];
        near(place(y[699]), 699., 0.5);
        assert!(y[700] > 0.9 * y[699] && y[700] < y[699]);
        assert!(peak(&y[700 + 250..]) < 1e-5, "{}", peak(&y[950..]));
        let end = &player(&[("Gated", 1.), ("Loop", style)], counted(4000)).run(1, &gate, &[])[0];
        assert_eq!(ups(end), [700]);
        // Without that switch it plays on.
        let y = &one(&[("Loop", style), ("Loop from", 0.001)], &gate)[0];
        near(place(y[2000]), 2000., 0.5);
    }
}
#[test]
fn a_crossfade_goes_from_the_end_into_the_beginning() {
    let set = [
        ("Loop", 1.),
        ("Loop from", 0.25),
        ("End", 0.75),
        ("Crossfade", 0.25),
    ];
    let y = &player(&set, counted(4000)).run(0, &vec![1.; 9000], &[])[0];
    // The loop from 1000 to 3000 blends over 500 frames, so it comes back at
    // 2500, and every round takes 1500.
    for (i, v) in y.iter().enumerate().take(2500) {
        near(place(*v), i as f32, 0.5);
    }
    for i in 0..6000 {
        let t = i % 1500;
        let want = if t < 500 {
            let part = t as f32 / 500.;
            (2500 + t) as f32 * (1. - part) + (1000 + t) as f32 * part
        } else {
            (1000 + t) as f32
        };
        near(place(y[2500 + i]), want, 1.);
    }
    // There is no step anywhere, unlike without it.
    let step = |y: &[f32]| y.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0., f32::max);
    assert!(place(step(y)) < 5., "{}", place(step(y)));
    let hard = &player(&set[..3], counted(4000)).run(0, &vec![1.; 9000], &[])[0];
    assert!(place(step(hard)) > 1900.);
}
#[test]
fn many_recordings_lie_over_the_keys() {
    // Three samples: a low key, a high one soft and loud.
    let level = |sample: u16| 0.1 * (sample as f32 + 1.);
    let zones: Vec<Zone> = [
        (0, 0, 59, 1, 127, 48),
        (1, 60, 127, 1, 64, 72),
        (2, 60, 127, 65, 127, 72),
    ]
    .iter()
    .map(|&(s, low, high, soft, loud, root)| {
        let mut z = Zone::new(format!("Zone {s}"), s, 9000, root);
        (z.low, z.high, z.soft, z.loud) = (low, high, soft, loud);
        (z.start, z.end) = (1000, 9000);
        z
    })
    .collect();
    let read = |s: u16, from: u64, to: u64| {
        assert_eq!((from, to), (1000, 9000), "only what is played");
        let x = tone(480. * (s as f32 + 1.), 8000);
        Ok(x.iter().flat_map(|v| [v * level(s); 2]).collect())
    };
    let many = crate::audio::modular::Many::take(&zones, 48000, read).unwrap();
    assert_eq!((many.zones[1].start, many.zones[1].end), (0, 8000));
    let s = Sample::many(many).unwrap();
    let text = serde_json::to_string(&s).unwrap();
    assert_eq!(serde_json::from_str::<Sample>(&text).unwrap(), s);
    let mut b = Bench::new(Kind::Sample, &[("Level", 1.)], &[], &[]);
    b.patch.nodes[2].sample = Some(s);
    b.patch.check().unwrap();
    for (key, velocity, sample, speed) in [
        (48, 100, 0, 1.),
        (36, 100, 0, 0.5),
        (72, 30, 1, 1.),
        (72, 90, 2, 1.),
        (60, 90, 2, 0.5),
    ] {
        let y = &b.notes(0, &vec![0.; 4800], &[], &[(0, key, velocity)])[0];
        near(peak(y), level(sample), 0.002);
        near(cycles(y), 480. * (sample as f32 + 1.) * speed, 11.);
    }
    // Too much of it is refused, and so are places that do not exist.
    let long = |_, _, _| Ok([0.5, -0.5].repeat(48000 * 8));
    let mut three = zones.clone();
    three.iter_mut().for_each(|z| z.end = 48000 * 8);
    let e = crate::audio::modular::Many::take(&three, 48000, long).err();
    let e = e.expect("too long").to_string();
    assert!(e.contains("twenty seconds"), "{e}");
    let bad = text.replace("\"sample\":2", "\"sample\":7");
    assert!(bad != text && serde_json::from_str::<Sample>(&bad).is_err());
}
#[test]
fn wavetables_begin_where_they_are_told() {
    let wave = |set: &[(&str, f32)], at: usize, frames: usize| {
        let mut all = vec![("Tune", 0.), ("Level", 1.)];
        all.extend_from_slice(set);
        let b = Bench::new(Kind::Wavetable, &all, &[], &[]);
        let y = b.notes(0, &vec![0.; at + frames], &[], &[(at, 60, 100)]);
        y[0][at..].to_vec()
    };
    let same_as = |a: &[f32], b: &[f32]| {
        let all = a[100..].iter().zip(&b[100..]);
        all.map(|(a, b)| (a - b).abs()).fold(0., f32::max) < 1e-3
    };
    let plain = wave(&[], 0, 2000);
    // At the start is what it always did, from any frame on.
    assert!(same_as(&wave(&[], 5000, 2000), &plain));
    // A quarter further on, the wave is as far ahead.
    let period = 48000. / 261.625_58f32;
    let moved = wave(&[("From", 0.25)], 0, 2000);
    let ahead = (period * 0.25) as usize;
    let part = period * 0.25 - ahead as f32;
    for i in 100..1500 {
        let want = plain[i + ahead] * (1. - part) + plain[i + ahead + 1] * part;
        near(moved[i], want, 0.02);
    }
    // By chance: another place for each frame that it starts on, and the same
    // one whenever that frame comes again.
    let chance = |at| wave(&[("Begins", 1.)], at, 2000);
    assert_eq!(chance(5000), chance(5000));
    assert!(!same_as(&chance(5000), &chance(6000)));
    // Running on: as though it had started at the beginning of the song.
    let free = wave(&[("Begins", 2.)], 7001, 2000);
    let whole = wave(&[], 0, 9001);
    for i in 200..1900 {
        near(free[i], whole[7001 + i], 0.01);
    }
    // Lines of a unison stay apart, and Reset goes to the place too.
    let choir = |way| {
        wave(
            &[("Unison", 5.), ("Detune", 0.), ("Begins", way)],
            3000,
            2000,
        )
    };
    assert!(!same_as(&choir(0.), &choir(1.)));
    assert!(peak(&choir(2.)) < 1.2);
    let set = [("Keys", 1.), ("From", 0.4), ("Level", 1.)];
    let b = Bench::new(Kind::Wavetable, &set, &[3], &[]);
    let y = &b.run(0, &pulses(3000, 1000, 10), &[])[0];
    same(&y[1000..2000], &y[2000..3000], 1e-6);
    near(y[0], y[1000], 1e-6);
}
#[test]
fn a_sub_has_six_waves() {
    // An octave below middle C, in tune and without a mean.
    let make = |set: &[(&str, f32)]| {
        let mut all = vec![("Keys", 1.), ("Level", 1.)];
        all.extend_from_slice(set);
        source(Kind::Sub, &all, 48000)
    };
    let mut seen: Vec<Vec<f32>> = vec![];
    for k in 0..6 {
        let set = match k {
            0..=2 => ("Shape", k as f32),
            _ => ("More shapes", (k - 2) as f32),
        };
        let y = make(&[set]);
        near(cycles(&y), 130.81, 1.);
        assert!((0.3..1.7).contains(&peak(&y)), "{k}: {}", peak(&y));
        assert!(y.iter().sum::<f32>().abs() / 48000. < 5e-3, "{k}");
        let harmonics: Vec<f32> = (1..=5)
            .map(|h| size(answer(&y, 130.812_79 * h as f64)) as f32)
            .collect();
        for old in &seen {
            let off = harmonics.iter().zip(old).map(|(a, b)| (a - b).abs());
            assert!(off.fold(0., f32::max) > 3., "{k} is like another one");
        }
        seen.push(harmonics);
    }
    let pitches = [113, 451, 1351].map(|k| k as f64 * 48000. / quality::SIZE as f64);
    for wave in 1..4 {
        for hz in pitches {
            let y = quality::voice(Kind::Sub, &[(4, wave as f32)], hz * 2., 1);
            let bad = aliasing(&y, hz);
            assert!(bad < -80., "{wave} at {hz}: {bad}");
        }
    }
}
#[test]
fn the_output_clips_only_when_told() {
    let x: Vec<f32> = tone(200., 4800).iter().map(|v| v * 3.).collect();
    let clip = |way: f32, x: &[f32]| {
        let mut p = patch(
            &[(Kind::Input, &[]), (Kind::Output, &[(1, way)])],
            &[(0, 0, 1, 0, 1.)],
        );
        p.enabled = true;
        let input: Vec<f32> = x.iter().flat_map(|v| [*v; 2]).collect();
        let y = effect(&p, &input);
        y.iter().step_by(2).copied().collect::<Vec<_>>()
    };
    assert!(clip(0., &x) == x);
    let hard = clip(1., &x);
    assert!(hard.iter().zip(&x).all(|(y, x)| *y == x.clamp(-1., 1.)));
    let soft = clip(2., &x);
    for (y, x) in soft.iter().zip(&x) {
        assert!(y.abs() < 1. && y * x >= 0.);
        if x.abs() <= 0.5 {
            assert_eq!(y, x);
        }
    }
    // It rises all the way, without a corner where it begins to bend.
    let line: Vec<f32> = (0..4000).map(|i| i as f32 / 1000.).collect();
    let y = clip(2., &line);
    assert!(y.windows(2).all(|w| w[1] >= w[0]));
    let slope = |i: usize| (y[i + 5] - y[i - 5]) / 0.01;
    near(slope(480), 1., 0.01);
    near(slope(520), 1., 0.01);
    near(y[3900], 1., 1e-2);
}
