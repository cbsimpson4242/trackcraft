// SPDX-License-Identifier: GPL-3.0-or-later
use super::tests::{gain, near, noise, patch, peak, render, sine, with};
use super::*;

const NEW: [Kind; 12] = [
    Kind::Chorus,
    Kind::Flanger,
    Kind::Phaser,
    Kind::Tremolo,
    Kind::Echo,
    Kind::Stereo,
    Kind::Crusher,
    Kind::RingMod,
    Kind::FreqShift,
    Kind::Pitch,
    Kind::Gate,
    Kind::Transient,
];

/// Amplitude of one frequency in the left channel's second half-second.
fn tone(y: &[f32], hz: f32) -> f32 {
    let (mut re, mut im) = (0f64, 0f64);
    for i in 24000..48000 {
        let a = std::f64::consts::TAU * hz as f64 * i as f64 / RATE as f64;
        re += y[i * 2] as f64 * a.cos();
        im += y[i * 2] as f64 * a.sin();
    }
    (re.hypot(im) / 12000.) as f32
}

#[test]
fn kinds_keep_their_names_and_zero_mix_is_exact() {
    assert_eq!(Kind::ALL.last(), Some(&Kind::Split));
    let x = noise(3000);
    for (i, kind) in Kind::ALL.iter().enumerate() {
        assert!(!Kind::ALL[..i].contains(kind));
        assert!(!kind.specs().is_empty());
        assert_eq!(
            serde_json::to_string(kind).unwrap(),
            format!("\"{kind:?}\"")
        );
    }
    for kind in NEW {
        assert_eq!(kind.specs()[0].name, "Mix");
        assert_ne!(
            render(&patch(vec![with(kind, &[(1, kind.specs()[1].max)])]), &x),
            x
        );
        assert_eq!(render(&patch(vec![with(kind, &[(0, 0.)])]), &x), x);
        for bad in [f32::NAN, f32::INFINITY, -1e9] {
            for i in 0..kind.specs().len() {
                let mut p = patch(vec![with(kind, &[])]);
                p.modules[0].params[i] = bad;
                assert!(!p.valid());
            }
        }
    }
}

#[test]
fn effects_do_not_depend_on_block_size() {
    let x = noise(5000);
    for kind in NEW {
        let mut p = patch(vec![with(kind, &[])]);
        p.routes = vec![Route {
            source: Source::Lfo1,
            module: 0,
            param: 1,
            depth: 0.3,
        }];
        let whole = render(&p, &x);
        let mut out = x.clone();
        let mut rack = Rack::new(&p, 120).unwrap();
        let (mut at, mut n) = (0, 1);
        while at < 5000 {
            let end = (at + n).min(5000);
            rack.process(&mut out[at * 2..end * 2], at as u64);
            at = end;
            n = n * 7 % 131;
        }
        assert_eq!(whole, out, "{kind:?}");
    }
}

#[test]
fn loudest_feedback_stays_bounded_and_dies_away() {
    for (kind, param) in [
        (Kind::Flanger, 4),
        (Kind::Phaser, 7),
        (Kind::Echo, 4),
        (Kind::FreqShift, 3),
        (Kind::Pitch, 4),
    ] {
        let max = kind.specs()[param].max;
        let mut m = with(kind, &[(0, 1.), (param, max)]);
        if kind == Kind::Echo {
            m.params[1] = 20.;
            m.params[2] = 0.;
        }
        let mut x = noise(48000 * 6);
        x[48000 * 2..].fill(0.);
        let y = render(&patch(vec![m]), &x);
        assert!(peak(&y) < 24., "{kind:?} {}", peak(&y));
        assert!(peak(&y[48000 * 11..]) < 1e-2, "{kind:?}");
    }
}

#[test]
fn echo_repeats_on_the_beat_and_bounces() {
    let mut x = vec![0.; 48000 * 4];
    x[..2].fill(1.);
    let open = [(0, 1.), (3, 1.), (4, 0.5), (5, 20.), (6, 20000.)];
    let loudest = |y: &[f32], ch: usize, range: std::ops::Range<usize>| {
        range
            .max_by(|a, b| y[a * 2 + ch].abs().total_cmp(&y[b * 2 + ch].abs()))
            .unwrap()
    };
    // One beat at 120 BPM is 24000 frames.
    let y = render(&patch(vec![with(Kind::Echo, &open)]), &x);
    assert!(peak(&y[..47990]) < 1e-6);
    assert!((23999..24003).contains(&loudest(&y, 0, 10..40000)));
    assert!((47998..48006).contains(&loudest(&y, 1, 40000..60000)));
    let mut m = with(Kind::Echo, &open);
    m.params[7] = 1.;
    let y = render(&patch(vec![m]), &x);
    assert!(y[48000..48010].iter().skip(1).step_by(2).all(|v| *v == 0.));
    assert!((47998..48006).contains(&loudest(&y, 1, 10..60000)));
    // Free time, and a synced time that must be folded to fit the line.
    let y = render(
        &patch(vec![with(Kind::Echo, &[(0, 1.), (1, 100.), (2, 0.)])]),
        &x,
    );
    assert!((4799..4806).contains(&loudest(&y, 0, 10..9000)));
    let p = patch(vec![with(Kind::Echo, &[(0, 1.), (3, 16.)])]);
    let mut b = x.clone();
    Rack::new(&p, 30).unwrap().process(&mut b, 0);
    assert!(b.iter().all(|v| v.is_finite()));
    let mut p = Patch::default();
    for _ in 0..MAX_ECHOES {
        p.insert(None, Module::new(Kind::Echo)).unwrap();
    }
    assert!(p.valid());
    p.insert(None, Module::new(Kind::Echo)).unwrap();
    assert!(!p.valid());
}

#[test]
fn shifters_move_pitch_and_reject_the_other_sideband() {
    let x = sine(1000., 0.5, 48000);
    let y = render(&patch(vec![with(Kind::FreqShift, &[(1, 300.)])]), &x);
    near(tone(&y, 1300.), 0.5, 0.01);
    assert!(tone(&y, 700.) < 0.005 && tone(&y, 1000.) < 0.005);
    let y = render(&patch(vec![with(Kind::FreqShift, &[(1, -300.)])]), &x);
    near(tone(&y, 700.), 0.5, 0.01);
    let y = render(&patch(vec![with(Kind::RingMod, &[(1, 300.)])]), &x);
    near(tone(&y, 1300.), 0.25, 0.01);
    near(tone(&y, 700.), 0.25, 0.01);
    // Splices spread some energy, but the shifted pitch must dominate.
    for (semitones, hz) in [(12., 2000.), (-12., 500.)] {
        let y = render(&patch(vec![with(Kind::Pitch, &[(1, semitones)])]), &x);
        let band = |hz: f32| {
            (-20..=20)
                .map(|i| tone(&y, hz + i as f32 * 2.).powi(2))
                .sum::<f32>()
        };
        assert!(band(hz) > 20. * band(1000.), "{semitones}");
    }
    let y = render(&patch(vec![with(Kind::Pitch, &[(1, 0.)])]), &x);
    near(tone(&y, 1000.), 0.5, 0.02);
}

#[test]
fn sweeps_modulate_and_spread_the_channels() {
    let x = sine(500., 0.5, 48000);
    for kind in [Kind::Chorus, Kind::Flanger, Kind::Phaser] {
        let last = kind.specs().len() - 1;
        let y = render(&patch(vec![with(kind, &[(last, 1.)])]), &x);
        assert!(y.chunks(2).any(|f| (f[0] - f[1]).abs() > 0.05), "{kind:?}");
        let y = render(&patch(vec![with(kind, &[(last, 0.)])]), &x);
        assert!(y.chunks(2).all(|f| f[0] == f[1]), "{kind:?}");
        assert!(peak(&y) > 0.1 && peak(&y) < 1.5);
    }
    // One cycle per beat, loudest on it; full stereo makes it an auto-pan.
    let set = [(2, 1.), (3, 1.), (4, 1.), (6, 1.)];
    let y = render(&patch(vec![with(Kind::Tremolo, &set)]), &vec![1.; 96000]);
    near(y[24000 * 2], 1., 0.01);
    near(y[24000 * 2 + 1], 0., 0.01);
    near(y[36000 * 2], 0., 0.01);
    near(y[36000 * 2 + 1], 1., 0.01);
}

#[test]
fn synced_sweeps_follow_section_tempo_and_position() {
    let p = patch(vec![with(Kind::Tremolo, &[(2, 1.), (3, 1.), (4, 1.)])]);
    let render_at = |start: u64| {
        let mut b = vec![1.; 48000];
        Rack::new(&p, 120).unwrap().process(&mut b, start);
        b
    };
    // Any start on a beat gives the same sweep.
    for (a, b) in render_at(0).iter().zip(render_at(24000 * 8)) {
        near(*a, b, 1e-3);
    }
    // A section at 60 BPM starting on beat 8.5: half a beat past the peak.
    let mut rack = Rack::new(&p, 120).unwrap();
    rack.section(crate::session::Section {
        frame: 5000,
        beats: 8.5,
        bpm: 60,
        end: u64::MAX,
        meter: 4,
        bar: 0,
    });
    let mut b = vec![1.; 60000];
    rack.process(&mut b, 5000);
    near(b[0], 0., 1e-3);
    near(b[24000 * 2], 1., 0.01);
}

#[test]
fn stereo_tool_is_neutral_by_default_and_controls_the_field() {
    let x = noise(4000);
    assert_eq!(render(&patch(vec![with(Kind::Stereo, &[])]), &x), x);
    let y = render(&patch(vec![with(Kind::Stereo, &[(2, -60.)])]), &x);
    assert!(y.chunks(2).all(|f| (f[0] - f[1]).abs() < 4e-3));
    let y = render(&patch(vec![with(Kind::Stereo, &[(6, 10.)])]), &x);
    assert_eq!(y[1000], x[1000]);
    near(y[2001], x[2001 - 960], 1e-3);
    // Bass becomes mono while treble keeps its side signal.
    let p = patch(vec![with(Kind::Stereo, &[(3, 1.), (4, 500.)])]);
    let side = |hz| {
        let mut x = sine(hz, 0.5, 48000);
        x.iter_mut().skip(1).step_by(2).for_each(|v| *v = -*v);
        peak(&render(&p, &x)[48000..])
    };
    assert!(side(40.) < 0.08 && side(8000.) > 0.4);
}

#[test]
fn crusher_quantises_level_and_time() {
    let x = noise(4000);
    let y = render(
        &patch(vec![with(Kind::Crusher, &[(1, 3.), (2, 12000.)])]),
        &x,
    );
    assert!(y.iter().all(|v| (v * 4.).fract() == 0.));
    let changes = y.chunks(2).zip(y[2..].chunks(2)).filter(|(a, b)| a != b);
    assert!(changes.count() <= 1000);
}

#[test]
fn gate_and_transient_follow_the_envelope() {
    let p = patch(vec![with(Kind::Gate, &[(1, -30.), (3, -60.)])]);
    near(gain(&p, 1000.), 0., 0.1);
    let quiet = render(&p, &sine(1000., 0.005, 48000));
    assert!(peak(&quiet[48000..]) < 1e-5);
    // A step has an onset and a steady part; only the onset is boosted.
    let mut x = vec![0.; 96000];
    x[48000..].fill(0.25);
    let p = patch(vec![with(Kind::Transient, &[(1, 12.)])]);
    let y = render(&p, &x);
    assert!(peak(&y[48000..52000]) > 0.45);
    near(y[95999], 0.25, 1e-3);
    // Raising sustain lifts the decay after a hit.
    let mut x = sine(1000., 0.5, 24000);
    x[9600..].iter_mut().for_each(|v| *v *= 0.1);
    let p = patch(vec![with(Kind::Transient, &[(1, 0.), (2, 12.)])]);
    let y = render(&p, &x);
    assert!(peak(&y[24000..30000]) > 1.8 * peak(&x[24000..30000]));
}
