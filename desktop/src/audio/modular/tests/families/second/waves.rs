// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::audio::modular::tests::quality::{aliasing, voice, SIZE};

/// Rising crossings of a smoothed copy, for waves that cross more than once.
fn pitch_of(x: &[f32]) -> f32 {
    let (mut low, mut last, mut first, mut end, mut count) = (0., 0., None, 0., 0);
    for (i, v) in x.iter().enumerate() {
        low += (v - low) * 0.05;
        if last < 0. && low >= 0. {
            let at = i as f32 - low / (low - last);
            if first.is_none() {
                first = Some(at);
            } else {
                count += 1;
            }
            end = at;
        }
        last = low;
    }
    count as f32 * RATE / (end - first.unwrap_or(0.))
}
#[test]
fn second_oscillators_are_in_tune() {
    for kind in [Kind::Trio, Kind::Duo, Kind::PhaseWarp, Kind::DrawnWave] {
        for hz in [55f32, 440., 1760.] {
            // Without the second oscillator, the pair is one.
            let set: &[(usize, f32)] = match kind {
                Kind::Duo => &[(11, 0.)],
                Kind::Trio => &[(8, 0.)],
                Kind::PhaseWarp => &[(5, 0.3)],
                _ => &[(4, 2.), (6, -1.), (7, 0.), (9, 1.)],
            };
            let found = pitch_of(&voice(kind, set, hz as f64, 1));
            assert!(
                (found / hz - 1.).abs() < 0.002,
                "{kind:?}: {found} for {hz}"
            );
        }
    }
}
#[test]
fn second_oscillators_hardly_alias() {
    let pitches = [113, 451, 1351, 3001].map(|k| k as f64 * 48000. / SIZE as f64);
    println!("aliasing below 19 kHz in dB at {pitches:.0?} Hz");
    type Case = (Kind, &'static [(usize, f32)], [f64; 4]);
    let limits: [Case; 10] = [
        (Kind::Trio, &[(5, 1.), (6, 1.), (7, 1.), (8, 0.)], [-80.; 4]),
        // One free of the other: a plain saw.
        (
            Kind::Duo,
            &[(4, 2.), (5, 2.), (11, 0.)],
            [-55., -50., -45., -40.],
        ),
        // Hard sync at more than two octaves above.
        (
            Kind::Duo,
            &[(4, 2.), (5, 2.), (6, 19.), (7, 1.), (10, 0.)],
            [-55., -50., -40., -35.],
        ),
        (
            Kind::PhaseWarp,
            &[(4, 0.), (5, 0.8)],
            [-80., -65., -50., -45.],
        ),
        (
            Kind::PhaseWarp,
            &[(4, 1.), (5, 0.8)],
            [-80., -65., -50., -45.],
        ),
        (
            Kind::PhaseWarp,
            &[(4, 2.), (5, 0.8)],
            [-80., -65., -50., -40.],
        ),
        (
            Kind::PhaseWarp,
            &[(4, 4.), (5, 0.8)],
            [-80., -60., -50., -45.],
        ),
        (
            Kind::PhaseWarp,
            &[(4, 5.), (5, 0.8)],
            [-80., -65., -50., -45.],
        ),
        (Kind::DrawnWave, &[], [-75., -70., -60., -50.]),
        // Two points far apart make a saw with a true edge.
        (
            Kind::DrawnWave,
            &[(4, 2.), (6, -1.), (7, 0.), (9, 1.)],
            [-75., -65., -60., -50.],
        ),
    ];
    let mut bad = vec![];
    for (kind, set, limit) in limits {
        let all = pitches.map(|hz| aliasing(&voice(kind, set, hz, 1), hz));
        println!("{:14} {all:.0?}", kind.name());
        if all.iter().zip(limit).any(|(a, limit)| *a >= limit) {
            bad.push((kind, set, all));
        }
    }
    assert!(bad.is_empty(), "{bad:.1?}");
}
#[test]
fn blends_and_pairs_are_the_sum_of_their_parts() {
    // One wave alone is the plain oscillator of that name.
    let alone = |k: usize| {
        let mut set = [(4, 0.3), (5, 0.), (6, 0.), (7, 0.), (8, 0.)];
        set[k].1 = 1.;
        voice(Kind::Trio, &set, 300., 1)
    };
    for (k, kind, set) in [
        (1, Kind::Pulse, &[(4, 0.3)][..]),
        (2, Kind::Saw, &[]),
        (3, Kind::Triangle, &[]),
    ] {
        same(&alone(k), &voice(kind, set, 300., 1), 1e-5);
    }
    // Two sines in the pair, then their product.
    let set = [(4, 0.), (5, 0.), (6, 12.), (2, 1.), (10, 1.), (11, 0.)];
    near(peak(&voice(Kind::Duo, &set, 500., 1)), 1., 0.01);
    let set = [
        (4, 0.),
        (5, 0.),
        (6, 12.),
        (2, 1.),
        (10, 0.),
        (11, 0.),
        (12, 1.),
    ];
    let ring = voice(Kind::Duo, &set, 500., 1);
    // f times 2f has parts at f and 3f, both at a half.
    for (hz, want) in [(500., 0.5), (1000., 0.), (1500., 0.5)] {
        let (re, im) = answer(&ring[..19200], hz);
        close(re.hypot(im) * 2. / 19200., want, 0.01, "ring");
    }
    // Synced, B repeats with A whatever its own pitch is.
    let set = [(4, 2.), (5, 2.), (6, 7.), (7, 1.), (10, 0.)];
    let y = voice(Kind::Duo, &set, 480., 1);
    for i in 0..4000 {
        near(y[i], y[i + 100], 0.02);
    }
    // Bent by A it keeps the pitch of A's cycle, but not its own shape.
    let set = [(4, 0.), (5, 0.), (7, 1.), (8, 2.), (10, 0.)];
    let bent = voice(Kind::Duo, &set, 480., 1);
    for i in 0..4000 {
        near(bent[i], bent[i + 100], 0.02);
    }
}
#[test]
fn warped_sines_start_pure_and_grow_bright() {
    for way in 0..6 {
        let at = |a: f32| {
            let y = voice(
                Kind::PhaseWarp,
                &[(2, 1.), (4, way as f32), (5, a)],
                480.,
                1,
            );
            let part = |n: f64| {
                let (re, im) = answer(&y[..4800], 480. * n);
                re.hypot(im) * 2. / 4800.
            };
            let more: f64 = (2..20).map(|n| part(n as f64).powi(2)).sum();
            (part(1.), more.sqrt(), peak(&y))
        };
        let (one, more, top) = at(0.);
        close(one, 1., 0.01, "pure");
        assert!(more < 0.01 && top < 1.01, "way {way}: {more}");
        let (_, more, top) = at(0.9);
        assert!(more > 0.15 && top < 1.3, "way {way}: {more} {top}");
    }
}
#[test]
fn drawn_waves_follow_their_points() {
    // Two lines make a triangle, without what they are off centre by.
    let mut p = patch(
        &[
            (Kind::DrawnWave, &[(2, 1.), (3, 1.), (0, -48.)]),
            (Kind::Output, &[]),
        ],
        &[(0, 0, 1, 0, 1.)],
    );
    draw(&mut p, 0, &[[0., 0., 0.], [0.5, 1., 0.], [1., 0., 0.]]);
    let y = play(&p, 20000, &[]);
    let hz = 261.625_58 / 16.;
    let left: Vec<f32> = y.iter().step_by(2).copied().collect();
    for i in (500..19000).step_by(37) {
        let t = (i as f32 * hz / RATE).fract();
        near(left[i], 0.5 - 2. * (t - 0.5).abs(), 0.012);
    }
    // Bends change the shape and not the ends.
    let c = run::curve::Curve::new(&[2., 0., -1., 0.8, 1., 1., 0.]);
    assert_eq!((c.read(0.), c.read(1.)), (-1., 1.));
    assert!(c.read(0.5) > 0.5);
    let c = run::curve::Curve::new(&[2., 0., -1., -0.8, 1., 1., 0.]);
    assert!(c.read(0.5) < -0.5);
    // Points out of order wait for those before them.
    let c = run::curve::Curve::new(&[4., 0., 0., 0., 0.6, 1., 0., 0.2, -1., 0., 1., 0., 0.]);
    assert_eq!((c.place(1), c.place(2)), ((0.6, 1.), (0.6, -1.)));
    near(c.read(0.599), 1., 0.01);
    near(c.read(0.601), -1., 0.01);
}
#[test]
fn recordings_become_wavetables() {
    // Eight cycles of a sine, then eight of its third harmonic.
    let pcm: Vec<f32> = (0..16 * 512)
        .flat_map(|i| {
            let t = i as f32 / 512. * std::f32::consts::TAU;
            [if i < 8 * 512 { t.sin() } else { (3. * t).sin() } * 0.25; 2]
        })
        .collect();
    let mut p = patch(
        &[
            (Kind::Constant, &[(0, 0.)]),
            (Kind::TableScan, &[(2, 1.), (4, 1.), (5, 0.)]),
            (Kind::Output, &[]),
        ],
        &[(0, 0, 1, 0, 1.), (1, 0, 2, 0, 1.)],
    );
    assert_eq!(peak(&play(&p, 2000, &[])), 0., "nothing to read yet");
    p.nodes[1].sample = Some(Sample::new(&pcm, 48000).unwrap());
    p.check().unwrap();
    let level = |y: &[f32], hz: f64| {
        let left: Vec<f32> = y.iter().step_by(2).copied().collect();
        let (re, im) = answer(&left[..44032], hz);
        re.hypot(im) * 2. / 44032.
    };
    let hz = 261.625_58;
    let y = play(&p, 48000, &[]);
    close(level(&y, hz), 1., 0.02, "first wave");
    close(level(&y, hz * 3.), 0., 0.02, "first wave");
    p.nodes[1].params[5] = 1.;
    let y = play(&p, 48000, &[]);
    close(level(&y, hz * 3.), 1., 0.02, "last wave");
    // It survives a file, and the recording is kept.
    let back = Patch::from_json(&p.to_json().unwrap()).unwrap();
    assert_eq!(back, p);
    // High notes lose what would fold back.
    p.nodes[1].params[5] = 0.5;
    let high = |hz: f64| {
        let mut p = p.clone();
        p.nodes[0].params[0] = (hz / 261.625_58).log2() as f32;
        let y = play(&p, SIZE + 512, &[]);
        let y: Vec<f32> = y[1024..].iter().step_by(2).copied().collect();
        aliasing(&y, hz)
    };
    assert!(high(3001. * 48000. / SIZE as f64) < -80.);
}
#[test]
fn bursts_last_as_long_as_they_say() {
    let hit = pulses(4000, 2000, 10);
    for (kind, ms, frames) in [(0., 10., 480), (1., 0.05, 2), (1., 1., 48), (2., 5., 240)] {
        let set = [("Kind", kind), ("Length", ms), ("Fade", 0.), ("Level", 1.)];
        let y = through(Kind::Burst, &set, &hit);
        let sounding = |from: usize| {
            let last = y[from..from + 2000].iter().rposition(|v| *v != 0.);
            last.map_or(0, |i| i + 1)
        };
        assert_eq!((sounding(0), sounding(2000)), (frames, frames), "{kind}");
        assert!(peak(&y) <= 1.);
    }
    let set = [("Kind", 1.), ("Length", 10.), ("Level", 1.)];
    near(through(Kind::Burst, &set, &hit)[240], 0.5, 1e-4);
}
#[test]
fn windows_and_triangles_follow_a_phase() {
    let t = ramp(4800, 1.);
    let y = through(Kind::PhaseTri, &[("Level", 1.)], &t);
    for (i, want) in [(1200, 1.), (2400, 0.), (3600, -1.)] {
        near(y[i], want, 0.01);
    }
    for shape in 0..4 {
        let set = [("Level", 1.), ("Shape", shape as f32), ("Edge", 0.5)];
        let y = through(Kind::PhaseWindow, &set, &t);
        near(y[2400], 1., 1e-3);
        assert!(y[0] < 0.02 && y[4799] < 0.02, "{shape}: {}", y[0]);
        for i in 1..2400 {
            near(y[i], y[4800 - i], 2e-3);
        }
    }
    // Two of them half a cycle apart add up to one.
    let y = through(Kind::PhaseWindow, &[("Level", 1.)], &t);
    for i in 0..2400 {
        near(y[i] + y[i + 2400], 1., 1e-4);
    }
}
#[test]
fn drift_moves_the_pitch_by_a_few_cents() {
    let hz = 1000f32;
    let set = |drift| [(5, 0.), (6, 1.), (8, drift)];
    let cents = |y: &[f32]| 1200. * (pitch_of(y) / hz).log2();
    let still = voice(Kind::Trio, &set(0.), hz as f64, 1);
    assert!(cents(&still[..16000]).abs() < 0.5);
    let moving = voice(Kind::Trio, &set(1.), hz as f64, 1);
    let parts: Vec<f32> = moving.chunks(8000).take(4).map(cents).collect();
    let (low, high) = parts
        .iter()
        .fold((0f32, 0f32), |(a, b), c| (a.min(*c), b.max(*c)));
    assert!(low >= -13. && high <= 13. && high - low > 1., "{parts:?}");
}
