// SPDX-License-Identifier: GPL-3.0-or-later
use super::{super::echoes, *};

/// Everything in the way of a clean repeat taken out.
fn open(kind: Kind, set: &[(&str, f32)]) -> Module {
    let mut all = vec![("Mix", 1.), ("Low cut", 20.), ("High cut", 20000.)];
    all.extend(set);
    named(kind, &all)
}
fn run(p: &Patch, x: &[f32], bpm: u32) -> Vec<f32> {
    let mut y = x.to_vec();
    let mut rack = Rack::new(p, bpm).unwrap();
    for (i, b) in y.chunks_mut(512).enumerate() {
        rack.process(b, i as u64 * 256);
    }
    y
}
fn impulse(seconds: f64) -> Vec<f32> {
    let mut x = vec![0.; (seconds * 48000.) as usize * 2];
    x[..2].fill(1.);
    x
}
/// Frames at which one side is not silent, with the value there.
fn hits(y: &[f32], ch: usize) -> Vec<(usize, f32)> {
    let all = y.iter().skip(ch).step_by(2).enumerate();
    all.filter(|(_, v)| v.abs() > 1e-4)
        .map(|(i, v)| (i, *v))
        .collect()
}
fn near_hits(got: &[(usize, f32)], want: &[(usize, f32)]) {
    assert_eq!(got.len(), want.len(), "{got:?}");
    for (g, w) in got.iter().zip(want) {
        assert!(g.0 == w.0 && (g.1 - w.1).abs() < 1e-5, "{g:?} {w:?}");
    }
}

#[test]
fn delays_repeat_on_the_exact_frame_at_any_tempo() {
    for (bpm, beats) in [
        (120u32, 1f32),
        (97, 0.75),
        (174, 0.5),
        (60, 4.),
        (30, 32.),
        (45, 24.),
    ] {
        let frames = (beats as f64 * 60. * 48000. / bpm as f64).round() as usize;
        let m = open(Kind::DelayPlus, &[("Length", beats), ("Feedback", 0.5)]);
        let y = run(
            &patch(vec![m]),
            &impulse(frames as f64 * 2.1 / 48000. + 0.01),
            bpm,
        );
        near_hits(&hits(&y, 0), &[(frames, 1.), (frames * 2, 0.5)]);
    }
    // Eight bars at the slowest tempo are 64 seconds and do not fold.
    assert_eq!(
        echoes::times(
            Kind::DelayPlus,
            &open(Kind::DelayPlus, &[("Length", 32.)]).params,
            30.
        ),
        [64_000.]
    );
    let m = open(
        Kind::DelayPlus,
        &[("Sync", 0.), ("Time", 1234.5), ("Feedback", 0.)],
    );
    let y = run(&patch(vec![m]), &impulse(2.), 120);
    near_hits(&hits(&y, 1), &[(59256, 1.)]);
}

#[test]
fn dual_ping_pong_and_four_taps_go_where_they_should() {
    let m = open(
        Kind::DualDelay,
        &[
            ("L length", 0.5),
            ("R length", 1.),
            ("L feedback", 0.5),
            ("R feedback", 0.),
        ],
    );
    let y = run(&patch(vec![m]), &impulse(0.7), 120);
    near_hits(&hits(&y, 0), &[(12000, 1.), (24000, 0.5)]);
    near_hits(&hits(&y, 1), &[(24000, 1.)]);
    let m = open(
        Kind::DualDelay,
        &[("L length", 0.5), ("R length", 0.5), ("Crossfeed", 1.)],
    );
    let mut x = impulse(0.7);
    x[1] = 0.;
    let y = run(&patch(vec![m]), &x, 120);
    near_hits(&hits(&y, 0), &[(12000, 1.)]);
    near_hits(&hits(&y, 1), &[(24000, 0.4)]);
    for (side, first) in [(0., 0), (1., 1)] {
        let m = open(
            Kind::PingPong,
            &[("Length", 0.5), ("Feedback", 0.5), ("First side", side)],
        );
        let y = run(&patch(vec![m]), &impulse(0.9), 120);
        near_hits(&hits(&y, first), &[(12000, 1.), (36000, 0.25)]);
        near_hits(&hits(&y, 1 - first), &[(24000, 0.5)]);
    }
    let mut set = vec![("Feedback", 0.5)];
    let names = [
        ["1 Level", "1 Pan"],
        ["2 Level", "2 Pan"],
        ["3 Level", "3 Pan"],
        ["4 Level", "4 Pan"],
    ];
    for (t, [level, pan]) in names.iter().enumerate() {
        set.push((level, if t == 2 { -60. } else { 0. }));
        set.push((pan, [-1., 1., 0., 0.][t]));
    }
    let y = run(&patch(vec![open(Kind::FourTap, &set)]), &impulse(0.8), 120);
    near_hits(&hits(&y, 0), &[(6000, 1.), (24000, 1.), (30000, 0.5)]);
    near_hits(&hits(&y, 1), &[(12000, 1.), (24000, 1.), (36000, 0.5)]);
}

#[test]
fn feedback_paths_stay_bounded_and_die_away() {
    for kind in [
        Kind::DelayPlus,
        Kind::DualDelay,
        Kind::PingPong,
        Kind::FourTap,
    ] {
        for (diffusion, drive) in [(0., 0.), (1., 0.), (1., 24.)] {
            let mut m = open(
                kind,
                &[
                    ("Diffusion", diffusion),
                    ("Drive", drive),
                    ("Sync", 0.),
                    ("Mod depth", 1.),
                ],
            );
            for (v, s) in m.params.iter_mut().zip(kind.specs()) {
                if s.name.contains("eedback") {
                    *v = s.max;
                }
                if s.name.contains("ime") {
                    *v = 20.;
                }
            }
            let mut x = noise(48000 * 22);
            x[96000..].fill(0.);
            let y = render(&patch(vec![m]), &x);
            assert!(peak(&y) < 24., "{kind:?} {}", peak(&y));
            let end = peak(&y[48000 * 43..]);
            assert!(end < 1e-2, "{kind:?} {diffusion} {drive} {end}");
        }
    }
}

#[test]
fn ducking_drive_and_modulation_do_their_part() {
    let steady = |set: &[(&str, f32)]| {
        let mut all = vec![("Feedback", 0.), ("Sync", 0.), ("Time", 10.)];
        all.extend(set);
        let p = patch(vec![open(Kind::DelayPlus, &all)]);
        render(&p, &sine(500., 0.5, 48000))
    };
    let clean = steady(&[]);
    assert!((db(rms(&clean[48000..])) - db(0.5) + 3.01).abs() < 0.05);
    let ducked = steady(&[("Ducking", 1.)]);
    assert!(db(rms(&ducked[48000..]) / rms(&clean[48000..])) < -10.);
    let driven = steady(&[("Drive", 18.)]);
    let third = tone(&driven, 1500., 24000..48000).0 / tone(&driven, 500., 24000..48000).0;
    assert!(db(third) > -20. && db(tone(&clean, 1500., 24000..48000).0) < -100.);
    let swayed = steady(&[("Mod depth", 1.), ("Mod rate", 2.)]);
    let still = tone(&clean, 500., 24000..48000).0;
    assert!(tone(&swayed, 500., 24000..48000).0 < still * 0.9);
    // A new time glides like tape: no steps larger than the tone's own.
    let p = patch(vec![open(
        Kind::DelayPlus,
        &[("Sync", 0.), ("Time", 100.), ("Feedback", 0.)],
    )]);
    let mut rack = Rack::new(&p, 120).unwrap();
    let mut y = sine(200., 0.5, 48000);
    for (i, b) in y.chunks_mut(512).enumerate() {
        if i == 90 {
            rack.set(0, 1, 120.);
        }
        rack.process(b, i as u64 * 256);
    }
    let steps = y[20000..].chunks(2).map(|f| f[0]).collect::<Vec<_>>();
    let jump = steps
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0f32, f32::max);
    assert!(jump < 0.03, "{jump}");
}

/// Frequency of the strongest partial near a guess, to a hundredth of a cent.
fn partial(y: &[f32], guess: f64) -> f64 {
    let n = y.len() / 2;
    let level = |hz: f64| tone(y, hz, n / 4..n).0;
    let mut best = guess;
    for step in [1.004f64, 1.0004, 1.00004] {
        let from = best;
        let tries = (-12..=12).map(|k| from * step.powi(k));
        best = tries
            .max_by(|a, b| level(*a).total_cmp(&level(*b)))
            .unwrap();
    }
    best
}

#[test]
fn resonators_ring_in_tune_for_the_stated_time() {
    for model in [0., 1., 2.] {
        for (key, offset) in [(36f32, 0f32), (57., 7.), (69., 0.), (84., 12.)] {
            let mut m = named(
                Kind::Resonator,
                &[
                    ("Mix", 1.),
                    ("Root", key),
                    ("Model", model),
                    ("Decay", 2.),
                    ("1 Pitch", offset),
                    ("Spread", 0.),
                ],
            );
            m.params[11] = -60.;
            m.params[13] = -60.;
            let y = render(&patch(vec![m.clone()]), &impulse(2.));
            let want = 440. * 2f64.powf((key + offset - 69.) as f64 / 12.);
            assert!((echoes::pitch(&m.params, 0) as f64 / want - 1.).abs() < 1e-3);
            let cents = 1200. * (partial(&y, want) / want).log2();
            assert!(cents.abs() < 2., "{model} {key} {cents}");
            let level = |s: f64| {
                let at = (s * 48000.) as usize;
                db(tone(&y, want, at..at + 9600).0)
            };
            // Thirty decibels a second.
            let fall = level(0.4) - level(1.4);
            assert!((fall - 30.).abs() < 2., "{model} {key} {fall}");
        }
    }
}

#[test]
fn resonators_follow_the_notes_of_their_track() {
    let m = named(
        Kind::Resonator,
        &[("Mix", 1.), ("Key track", 1.), ("Decay", 4.)],
    );
    let p = patch(vec![m.clone()]);
    let play = |p: &Patch, events: &[(u16, u8, u8)]| {
        let mut rack = Rack::new(p, 120).unwrap();
        let mut y = impulse(1.);
        for (i, b) in y.chunks_mut(512).enumerate() {
            if i == 0 {
                rack.play(events);
            }
            rack.process(b, i as u64 * 256);
        }
        y
    };
    let loud = |y: &[f32], key: f64| {
        let hz = 440. * 2f64.powf((key - 69.) / 12.);
        tone(y, hz, 24000..48000).0
    };
    let y = play(&p, &[(10, 60, 100)]);
    assert!(loud(&y, 60.) > 6. * loud(&y, 61.) && loud(&y, 60.) > 6. * loud(&y, 48.7));
    // Without notes it stays on its root.
    let y = play(&p, &[]);
    assert!(loud(&y, 48.) > 6. * loud(&y, 60.7));
    let mut chord = m;
    chord.params[2] = 2.;
    let y = play(
        &patch(vec![chord]),
        &[(0, 57, 90), (0, 60, 90), (4, 64, 90)],
    );
    for key in [57., 60., 64.] {
        assert!(loud(&y, key) > 4. * loud(&y, key + 0.7), "{key}");
    }
}
