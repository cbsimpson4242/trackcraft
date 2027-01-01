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
                if s.name.contains("ime") && !s.later {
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

const DELAYS: [Kind; 4] = [
    Kind::DelayPlus,
    Kind::DualDelay,
    Kind::PingPong,
    Kind::FourTap,
];
/// All feedbacks and times of a delay, whatever it calls them.
fn every(m: &mut Module, back: f32, ms: f32) {
    for (v, s) in m.params.iter_mut().zip(m.kind.specs()) {
        if s.name.contains("eedback") {
            *v = back;
        }
        if s.unit == Unit::Ms {
            *v = ms;
        }
        if s.name == "Sync" {
            *v = 0.;
        }
        if s.name.contains(" Level") {
            *v = 0.;
        }
        if s.name.contains(" Pan") {
            *v = 0.;
        }
    }
}
/// A rack that plays on while its settings change.
struct Live(Rack, u64);
impl Live {
    fn new(m: &Module) -> Self {
        Self(Rack::new(&patch(vec![m.clone()]), 120).unwrap(), 0)
    }
    fn set(&mut self, m: &Module, name: &str, v: f32) {
        let i = m.kind.specs().iter().position(|s| s.name == name);
        self.0.set(0, i.unwrap(), v);
    }
    fn run(&mut self, x: &[f32]) -> Vec<f32> {
        let mut y = x.to_vec();
        for b in y.chunks_mut(512) {
            self.0.process(b, self.1);
            self.1 += b.len() as u64 / 2;
        }
        y
    }
}
fn silence(frames: usize) -> Vec<f32> {
    vec![0.; frames * 2]
}

#[test]
fn a_new_time_bends_the_pitch_or_fades_over() {
    // The tone of the echo while the time goes from 100 to 200 milliseconds.
    let play = |cut: f32| {
        let mut m = open(
            Kind::DelayPlus,
            &[("Sync", 0.), ("Time", 100.), ("Feedback", 0.)],
        );
        let i = m.kind.first();
        m.params[i] = cut;
        let mut live = Live::new(&m);
        let x = sine(1000., 0.5, 96_000);
        live.run(&x[..48_000]);
        live.set(&m, "Time", 200.);
        live.run(&x[48_000..])
    };
    // How long the wave takes from one rise to the next, at its longest.
    let longest = |y: &[f32]| {
        let left: Vec<f32> = y.iter().step_by(2).copied().collect();
        let rises: Vec<usize> = (1..left.len())
            .filter(|&i| left[i - 1] < 0. && left[i] >= 0.)
            .collect();
        rises.windows(2).map(|w| w[1] - w[0]).max().unwrap()
    };
    let (bent, cut) = (play(0.), play(1.));
    assert!(
        longest(&bent[..19_200]) > 60,
        "{}",
        longest(&bent[..19_200])
    );
    // 200 milliseconds are whole turns of the tone, so nothing is heard of it.
    assert!(longest(&cut[..19_200]) <= 49, "{}", longest(&cut[..19_200]));
    // And both arrive at the same place.
    for (a, b) in bent[140_000..].iter().zip(&cut[140_000..]) {
        assert!((a - b).abs() < 1e-3);
    }
    // The echo is exact from the end of the crossfade on.
    let mut m = open(
        Kind::DelayPlus,
        &[("Sync", 0.), ("Time", 100.), ("Feedback", 0.)],
    );
    let i = m.kind.first();
    m.params[i] = 1.;
    let mut live = Live::new(&m);
    live.run(&silence(4800));
    live.set(&m, "Time", 50.);
    live.run(&silence(4800));
    let y = live.run(&impulse(0.2));
    near_hits(&hits(&y, 0), &[(2400, 1.)]);
}

#[test]
fn a_frozen_delay_repeats_what_it_holds_exactly() {
    for kind in DELAYS {
        let mut m = named(
            kind,
            &[("Mix", 1.), ("Low cut", 20.), ("High cut", 20_000.)],
        );
        every(&mut m, 0.5, 100.);
        let mut live = Live::new(&m);
        live.run(&noise(9600));
        live.set(&m, "Freeze", 1.);
        live.run(&noise(9600));
        // What plays now has nothing to do with it any more.
        let loud = live.run(&noise(48_000));
        let quiet = live.run(&silence(48_000));
        // Two rounds, as the sides may change places.
        let round = 9600 * 2;
        assert!(rms(&loud[..round]) > 0.05, "{kind:?}");
        // The rack mixes in none of the input, but that may round.
        for (a, b) in loud[round..round * 2].iter().zip(&quiet[round * 3..]) {
            assert!((a - b).abs() < 1e-6, "{kind:?} {a} {b}");
        }
        assert_eq!(quiet[..round], quiet[round * 3..round * 4], "{kind:?}");
        live.set(&m, "Freeze", 0.);
        let y = live.run(&silence(240_000));
        assert!(peak(&y[230_000..]) < 1e-3, "{kind:?}");
    }
}

#[test]
fn reversed_repeats_play_every_piece_backwards() {
    // A ramp of a tone that rises over half a second.
    let piece = 24_000usize;
    let rise = |i: usize| (i as f32 * 0.13).sin() * i as f32 / piece as f32;
    let x: Vec<f32> = (0..piece * 6)
        .flat_map(|i| [if i < piece { rise(i) } else { 0. }; 2])
        .collect();
    for kind in DELAYS {
        let mut m = named(
            kind,
            &[
                ("Mix", 1.),
                ("Low cut", 20.),
                ("High cut", 20_000.),
                ("Reverse", 1.),
            ],
        );
        every(&mut m, 0.5, 500.);
        let y = render(&patch(vec![m.clone()]), &x);
        // Half a second in there is the piece before, from its end on, and one
        // later its first repeat, reversed as well.
        let sides = if kind == Kind::PingPong {
            [0, 1]
        } else {
            [0, 0]
        };
        let gain = if kind == Kind::FourTap { 4. } else { 1. };
        for (round, side) in sides.into_iter().enumerate() {
            let level = gain * 0.5f32.powi(round as i32);
            for i in (1000..piece - 1000).step_by(17) {
                let got = y[(piece * (round + 1) + i) * 2 + side];
                // The head sets out three frames behind the tape.
                let want = level * rise(piece - 3 - i);
                assert!(
                    (got - want).abs() < 2e-3,
                    "{kind:?} {round} {i}: {got} {want}"
                );
            }
        }
        // Wherever playback begins, pieces begin at the same places of the song.
        let mut rack = Rack::new(&patch(vec![m]), 120).unwrap();
        let from = 7 * 256u64;
        let mut z = x[from as usize * 2..].to_vec();
        for (i, b) in z.chunks_mut(512).enumerate() {
            rack.process(b, from + i as u64 * 256);
        }
        let at = (piece + 2000) * 2;
        let part = &y[at..at + 30_000];
        assert_eq!(z[at - from as usize * 2..][..30_000], *part, "{kind:?}");
    }
}

#[test]
fn a_cloud_dissolves_the_repeats_more_and_more() {
    for kind in DELAYS {
        let spread = |character: f32| {
            let mut m = named(
                kind,
                &[
                    ("Mix", 1.),
                    ("Low cut", 20.),
                    ("High cut", 20_000.),
                    ("Character", character),
                ],
            );
            every(&mut m, 0.7, 400.);
            let y = render(&patch(vec![m]), &impulse(1.6));
            // The highest part of the repeats against all of it.
            [1usize, 2].map(|k| {
                let part = &y[(19_200 * k - 10) * 2..(19_200 * (k + 1) - 10) * 2];
                peak(part) as f64 / (rms(part) * (part.len() as f64 / 2.).sqrt())
            })
        };
        let (plain, soft, long) = (spread(0.), spread(1.), spread(2.));
        assert!(plain[1] > 0.6, "{kind:?} {plain:?}");
        for cloud in [soft, long] {
            assert!(cloud[1] < 0.5, "{kind:?} {cloud:?}");
        }
        // As loud as without.
        let level = |character: f32| {
            let mut m = open(kind, &[("Character", character)]);
            every(&mut m, 0.7, 60.);
            rms(&render(&patch(vec![m]), &noise(96_000))[96_000..])
        };
        let off = db(level(2.) / level(0.));
        assert!(off.abs() < 1., "{kind:?} {off}");
    }
}

#[test]
fn a_boosted_loop_sings_on_at_a_safe_level() {
    for kind in DELAYS {
        for (character, drive) in [(0., 0.), (2., 0.), (0., 12.)] {
            let mut m = named(
                kind,
                &[
                    ("Mix", 1.),
                    ("Loop boost", 6.),
                    ("Character", character),
                    ("Drive", drive),
                    ("Ducking", 0.),
                ],
            );
            every(&mut m, 0.98, 150.);
            let mut x = noise(48_000 * 30);
            x[9600..].fill(0.);
            x.iter_mut().for_each(|v| *v *= 0.05);
            let y = render(&patch(vec![m.clone()]), &x);
            let half = y.len() / 2;
            let (a, b) = (rms(&y[half..half + 192_000]), rms(&y[y.len() - 192_000..]));
            let taps = if kind == Kind::FourTap { 4. } else { 1. };
            let most = taps * echoes::ceiling() * amp(drive * 0.4) * 2.2;
            assert!(a > 0.03 && b > 0.03, "{kind:?} dies: {a} {b}");
            assert!(
                peak(&y[half..]) < most,
                "{kind:?} {} of {most}",
                peak(&y[half..])
            );
            let mean = y[half..].iter().map(|v| *v as f64).sum::<f64>() / half as f64;
            assert!(mean.abs() < 1e-3, "{kind:?} {mean}");
            // Without the boost it ends.
            let i = kind
                .specs()
                .iter()
                .position(|s| s.name == "Loop boost")
                .unwrap();
            m.params[i] = 0.;
            let y = render(&patch(vec![m]), &x);
            assert!(rms(&y[y.len() - 192_000..]) < 0.02 * b, "{kind:?}");
        }
    }
}

#[test]
fn four_taps_have_filters_and_feed_each_other() {
    let base = [("Feedback", 0.), ("Sync", 0.), ("Mod depth", 0.)];
    let mut m = open(Kind::FourTap, &base);
    every(&mut m, 0., 10.);
    let only = |tap: usize| {
        let mut m = m.clone();
        for t in 0..4 {
            m.params[5 + t * 4] = if t == tap { 0. } else { -60. };
        }
        m
    };
    let put = |m: &mut Module, name: &str, v: f32| {
        let i = m.kind.specs().iter().position(|s| s.name == name).unwrap();
        m.params[i] = v;
    };
    for (t, n) in ["1", "2", "3", "4"].iter().enumerate() {
        for (kind, low, high) in [(1., 0., -30.), (2., -30., 0.), (3., -14., -14.)] {
            let mut m = only(t);
            put(&mut m, &format!("{n} Filter"), kind);
            put(&mut m, &format!("{n} Cutoff"), 1000.);
            let h = spectrum(&patch(vec![m]), 48_000);
            let (a, b) = (db(h(120.)), db(h(8000.)));
            assert!(
                (a - low).abs() < 7. && (b - high).abs() < 8.,
                "{n} {kind}: {a} {b}"
            );
            assert!(db(h(1000.)).abs() < 3., "{n} {kind}: {}", db(h(1000.)));
        }
    }
    // Each tap can feed the tape, on its own side or on the other one.
    for cross in [0., 1.] {
        let mut m = only(0);
        put(&mut m, "1 Time", 100.);
        put(&mut m, "2 Time", 30.);
        put(&mut m, "2 Send back", 0.5);
        put(&mut m, "Crossfeed", cross);
        let mut x = impulse(0.12);
        x[1] = 0.;
        let y = render(&patch(vec![m]), &x);
        let (own, other) = (hits(&y, 0), hits(&y, 1));
        // 4800, and then as much later as the second tap: past the end.
        assert_eq!(own[0].0, 4800, "{own:?}");
        assert_eq!(own.len() + other.len(), 1, "{own:?} {other:?}");
        let mut m = only(1);
        put(&mut m, "2 Time", 30.);
        put(&mut m, "2 Send back", 0.5);
        put(&mut m, "Crossfeed", cross);
        let y = render(&patch(vec![m]), &x);
        let first = [(1440, 1.), (2880, 0.5), (4320, 0.25)];
        if cross == 0. {
            near_hits(&hits(&y, 0), &first);
        } else {
            near_hits(&hits(&y, 0), &[first[0], first[2]]);
            near_hits(&hits(&y, 1), &first[1..2]);
        }
    }
    // Together they never give back more than they got.
    let mut m = open(Kind::FourTap, &base);
    every(&mut m, 0.98, 20.);
    for n in ["1", "2", "3"] {
        put(&mut m, &format!("{n} Send back"), 0.98);
    }
    let mut x = noise(48_000 * 8);
    x[96_000..].fill(0.);
    let y = render(&patch(vec![m]), &x);
    assert!(peak(&y) < 40. && peak(&y[y.len() - 9600..]) < 0.05 * peak(&y));
}

/// A delay with devices in its Feedback and Wet places.
fn around(m: &Module, back: Vec<Module>, wet: Vec<Module>) -> Module {
    // These tests are about the way that older projects have; the other one has
    // tests of its own in `rounds.rs`.
    let mut m = m.clone();
    *m.params.last_mut().unwrap() = 0.;
    m.chains = vec![back, wet];
    for (i, m) in m.chains.iter_mut().flatten().enumerate() {
        m.id = 50 + i as u16;
    }
    m
}
fn gain(db: f32) -> Module {
    named(Kind::Gain, &[("Gain", db)])
}
/// Whatever a delay has learned, a device that changes nothing in its loop
/// changes nothing, however long the blocks are.
#[test]
fn a_device_in_the_loop_finds_all_of_what_goes_round() {
    let mut dice = Dice::new(4711);
    let mut x = noise(30_000);
    x[24_000..].fill(0.);
    for kind in DELAYS {
        for turn in 0..if cfg!(debug_assertions) { 3 } else { 16 } {
            let mut m = random(kind, &mut dice);
            for (v, s) in m.params.iter_mut().zip(kind.specs()) {
                match s.name {
                    "Mix" => *v = 1.,
                    "Sync" => *v = 0.,
                    // Every one of the later settings gets its turn alone.
                    "Freeze" => *v = 0.,
                    "Reverse" => *v = f32::from(turn % 4 == 1),
                    // A reversed piece begins at the end of the tape, and with
                    // devices in the loop that is a tick away: too far to wobble.
                    // The others would spread or blow up that little.
                    "Mod depth" | "Diffusion" | "Drive" if turn % 4 == 1 => *v = 0.,
                    "Character" => *v = (turn % 3) as f32,
                    "Loop boost" => *v = if turn % 4 == 2 { 4. } else { 0. },
                    // A loop that bends itself doubles what is only rounding.
                    _ if s.name.contains("eedback") => *v = v.min(0.6),
                    _ if s.name.contains("Send back") => *v = v.min(0.3),
                    // The wobble comes up to 6 ms closer, and still not there.
                    _ if s.unit == Unit::Ms => *v = v.clamp(7., 120.),
                    _ => {}
                }
            }
            let plain = render(&patch(vec![m.clone()]), &x);
            let same = patch(vec![around(&m, vec![gain(0.)], vec![])]);
            let y = render(&same, &x);
            let most = peak(&plain).max(0.1);
            // The first frames of a reversed piece are read a tick later. They
            // are the faintest part of its fade: a hundredth, on either side.
            let close = if turn % 4 == 1 { 2e-2 } else { 2e-3 };
            for (i, (a, b)) in y.iter().zip(&plain).enumerate() {
                assert!(
                    (a - b).abs() < close * most,
                    "{kind:?} {turn} {i}: {a} {b}\n{:?}",
                    m.params
                );
            }
            for block in [48, 700] {
                let mut rack = Rack::new(&same, 120).unwrap();
                let mut z = x.clone();
                for (i, b) in z.chunks_mut(block * 2).enumerate() {
                    rack.process(b, (i * block) as u64);
                }
                assert_eq!(z, y, "{kind:?} {turn} {block}");
            }
            // What is heard goes through the other place, reversed or not.
            let half = around(&m, vec![gain(0.)], vec![gain(-6.0206)]);
            for (a, b) in render(&patch(vec![half]), &x).iter().zip(&y) {
                assert!(
                    (a - b * 0.5).abs() < 1e-4 * most,
                    "{kind:?} {turn}: {a} {b}"
                );
            }
        }
    }
}
/// The limiter stands behind the devices of a loop, and holds what they add.
#[test]
fn the_limiter_of_a_loop_holds_what_its_devices_add() {
    for kind in DELAYS {
        let mut m = named(kind, &[("Mix", 1.), ("Loop boost", 1.), ("Ducking", 0.)]);
        every(&mut m, 0.9, 100.);
        let mut x = noise(48_000 * 12);
        x[9600..].fill(0.);
        let y = render(&patch(vec![around(&m, vec![gain(24.)], vec![])]), &x);
        let end = &y[y.len() - 96_000..];
        let taps = if kind == Kind::FourTap { 4. } else { 1. };
        let most = taps * echoes::ceiling() * 1.5;
        // It gains on every round, and yet ends where the limiter is.
        assert!(rms(end) > 0.03, "{kind:?} {}", rms(end));
        assert!(peak(end) < most, "{kind:?} {} of {most}", peak(end));
    }
}
/// A tape that is held goes round without the devices, so it neither fades nor
/// changes. Let go, it goes through them again.
#[test]
fn a_frozen_delay_leaves_its_devices_out() {
    for kind in DELAYS {
        let mut m = named(
            kind,
            &[("Mix", 1.), ("Low cut", 20.), ("High cut", 20_000.)],
        );
        every(&mut m, 0.9, 100.);
        let mut live = Live::new(&around(&m, vec![gain(-60.)], vec![]));
        live.run(&noise(9600));
        live.set(&m, "Freeze", 1.);
        live.run(&noise(9600));
        live.run(&silence(9600));
        let round = 9600 * 2;
        let y = live.run(&silence(96_000));
        assert!(rms(&y[..round]) > 0.05, "{kind:?}");
        assert_eq!(y[..round], y[round * 4..round * 5], "{kind:?}");
        live.set(&m, "Freeze", 0.);
        live.run(&silence(4800));
        let y = live.run(&silence(48_000));
        assert!(peak(&y[48_000..]) < 1e-3, "{kind:?} {}", peak(&y[48_000..]));
    }
}
