// SPDX-License-Identifier: GPL-3.0-or-later
use super::{
    super::{catalog, presets, tools},
    *,
};
use std::f64::consts::PI;

#[test]
fn tool_is_exact_at_rest_and_does_each_job() {
    let x = noise(6000);
    let run = |set: &[(&str, f32)]| render(&patch(vec![named(Kind::Tool, set)]), &x);
    assert_eq!(run(&[]), x);
    let y = run(&[("Invert L", 1.)]);
    assert!(y
        .chunks(2)
        .zip(x.chunks(2))
        .all(|(y, x)| y[0] == -x[0] && y[1] == x[1]));
    let y = run(&[("Gain", -6.), ("Swap", 1.)]);
    let level = amp(-6.);
    assert!(y
        .chunks(2)
        .zip(x.chunks(2))
        .all(|(y, x)| (y[0] - x[1] * level).abs() < 1e-6 && (y[1] - x[0] * level).abs() < 1e-6));
    let y = run(&[("Width", 0.)]);
    assert!(y.chunks(2).all(|f| (f[0] - f[1]).abs() < 1e-6));
    let y = run(&[("Balance", 1.)]);
    assert!(
        y.chunks(2).all(|f| f[0] == 0.)
            && y.iter().skip(1).step_by(2).eq(x.iter().skip(1).step_by(2))
    );
    // The bottom becomes mono and the top stays wide.
    let p = patch(vec![named(Kind::Tool, &[("Mono below", 200.)])]);
    let side = |hz: f32| {
        let mut x = sine(hz, 0.5, 48000);
        x.iter_mut().skip(1).step_by(2).for_each(|v| *v = -*v);
        db(rms(&render(&p, &x)[48000..]) / rms(&x[48000..]))
    };
    assert!(side(40.) < -26. && side(200.) < -2.9 && side(4000.).abs() < 0.05);
    let y = render(
        &patch(vec![named(Kind::Tool, &[("DC block", 1.)])]),
        &vec![0.5; 96000],
    );
    assert!(y[95999].abs() < 1e-3);
    // Turning the phase over while it plays does not click.
    let mut rack = Rack::new(&patch(vec![with(Kind::Tool, &[])]), 120).unwrap();
    let mut y = sine(100., 0.5, 9600);
    for (i, b) in y.chunks_mut(512).enumerate() {
        if i == 10 {
            rack.set(0, 1, 1.);
        }
        rack.process(b, i as u64 * 256);
    }
    let left: Vec<f32> = y.iter().step_by(2).copied().collect();
    let jump = left
        .windows(2)
        .map(|w| (w[0] - w[1]).abs())
        .fold(0f32, f32::max);
    assert!(jump < 0.02 && peak(&y[12000..]) > 0.49, "{jump}");
}

#[test]
fn test_signals_have_the_level_pitch_and_colour_they_name() {
    let run = |set: &[(&str, f32)], frames: usize| {
        render(&patch(vec![named(Kind::Tone, set)]), &vec![0.; frames * 2])
    };
    for (n, name) in tools::SIGNALS.iter().enumerate().take(4) {
        let y = run(
            &[("Signal", n as f32), ("Level", -6.), ("Frequency", 1000.)],
            48000,
        );
        let level = tone(&y, 1000., 24000..48000).0 / amp(-6.) as f64;
        // First harmonic of each shape at full scale.
        let want = [1., 8. / PI.powi(2), 4. / PI, 2. / PI][n];
        assert!((level / want - 1.).abs() < 0.02, "{name} {level}");
    }
    // Shapes with corners do not fold back into the band.
    let y = run(
        &[("Signal", 3.), ("Frequency", 4700.), ("Level", 0.)],
        48000,
    );
    let folded = 48000. - 4700. * 9.;
    assert!(db(tone(&y, folded, 24000..48000).0) < -35.);
    for (signal, slope) in [(4., 0.), (5., -3.01)] {
        let y = run(&[("Signal", signal), ("Level", 0.)], 48000 * 12);
        let octave = |hz: f64| {
            let mut c = [kit::Cell::default(); 2];
            c[0].cut(Rate::FILE, true, hz / 2f64.sqrt(), 0.71);
            c[1].cut(Rate::FILE, false, hz * 2f64.sqrt(), 0.71);
            let v: Vec<f32> = y
                .iter()
                .step_by(2)
                .map(|v| c.iter_mut().fold(*v as f64, |x, c| c.run(0, x)) as f32)
                .collect();
            db(rms(&v[48000..]))
        };
        // Power in octaves: white rises by three decibels, pink is level.
        let fall = (octave(8000.) - octave(125.)) / 6. - 3.01;
        assert!((fall - slope).abs() < 0.3, "{signal} {fall}");
        assert!(peak(&y) <= 1.05, "{}", peak(&y));
    }
    let y = run(&[("Signal", 7.), ("Level", 0.)], 48000 * 6);
    // Half way through in time is half way in pitch.
    let at = (tools::SWEEP * 24000.) as usize;
    let crossings = y[(at - 2400) * 2..(at + 2400) * 2]
        .chunks(2)
        .collect::<Vec<_>>()
        .windows(2)
        .filter(|w| w[0][0] < 0. && w[1][0] >= 0.)
        .count();
    assert!(
        (crossings as f64 * 10. / 632.5 - 1.).abs() < 0.05,
        "{crossings}"
    );
    // Beside the track, or in place of it, and on either side.
    let x = noise(1000);
    let p = |set: &[(&str, f32)]| render(&patch(vec![named(Kind::Tone, set)]), &x);
    assert!(p(&[("Side", 1.)])
        .iter()
        .skip(1)
        .step_by(2)
        .all(|v| *v == 0.));
    let y = p(&[("Side", 1.), ("Through", 1.)]);
    assert!(y.iter().skip(1).step_by(2).eq(x.iter().skip(1).step_by(2)));
}

#[test]
fn views_pass_every_bit_and_fill_their_tap() {
    let x = noise(3000);
    for kind in [Kind::Scope, Kind::Spectrum, Kind::Vector] {
        let p = patch(vec![with(Kind::Gain, &[(0, 6.)]), with(kind, &[])]);
        let plain = render(&patch(vec![with(Kind::Gain, &[(0, 6.)])]), &x);
        let tap = Arc::new(Tap::default());
        let mut rack = Rack::new(&p, 120).unwrap();
        rack.watch([(1, &tap)].into_iter());
        let mut y = x.clone();
        for (i, b) in y.chunks_mut(512).enumerate() {
            rack.process(b, i as u64 * 256);
        }
        assert_eq!(y, plain, "{kind:?}");
        let mut seen = vec![[0.; 4]; 1000];
        assert_eq!(tap.count(), 3000);
        assert!(tap.read(&mut seen));
        for (f, y) in seen.iter().zip(y[4000..].chunks(2)) {
            assert_eq!(*f, [y[0], y[1], y[0], y[1]]);
        }
        rack.watch([].into_iter());
        rack.process(&mut [0.; 64], 3000);
        assert_eq!(tap.count(), 3000);
    }
    // Before and after line up across a latency, and meters arrive.
    let m = named(Kind::TruePeak, &[("Input", 12.), ("Look-ahead", 2.)]);
    let tap = Arc::new(Tap::default());
    let mut rack = Rack::new(&patch(vec![m]), 120).unwrap();
    rack.watch([(0, &tap)].into_iter());
    let mut y = sine(300., 0.8, 9600);
    rack.process(&mut y, 0);
    let mut seen = vec![[0.; 4]; 2000];
    assert!(tap.read(&mut seen));
    let same = seen.iter().map(|f| (f[0] * f[2]) as f64).sum::<f64>();
    let size = |n: usize| {
        seen.iter()
            .map(|f| (f[n] as f64).powi(2))
            .sum::<f64>()
            .sqrt()
    };
    assert!(same / (size(0) * size(2)) > 0.99);
    assert!(
        (-14. ..-8.).contains(&tap.read_level(0)),
        "{}",
        tap.read_level(0)
    );
}

#[test]
fn every_device_has_presets_that_sound() {
    let mut seen = vec![];
    for (family, kinds) in catalog::FAMILIES {
        for kind in kinds {
            assert!(!seen.contains(kind), "{family} {kind:?}");
            seen.push(*kind);
            assert_eq!(catalog::FAMILIES[catalog::family(*kind)].0, family);
            assert!(!catalog::title(*kind).is_empty());
        }
    }
    assert_eq!(seen.len(), Kind::ALL.len());
    let x = noise(12000);
    for kind in added() {
        let all = presets::list(kind);
        assert!(all.len() >= 3, "{kind:?}");
        let mut last = Module::new(kind).params;
        for (i, (name, set)) in all.iter().enumerate() {
            let mut m = Module::new(kind);
            assert_eq!(presets::current(&m), None, "{kind:?} is {name} already");
            assert_eq!(presets::apply(&mut m, i), Some(*name), "{kind:?} {name}");
            assert_eq!(presets::current(&m), Some(i));
            assert!(name.chars().count() <= 20 && !set.is_empty());
            for (param, _) in *set {
                assert!(
                    kind.specs().iter().any(|s| s.name == *param),
                    "{kind:?} {param}"
                );
            }
            assert_ne!(m.params, last);
            last = m.params.clone();
            // Through the preset file and back, then heard.
            let p = patch(vec![m]);
            let p = Patch::from_json(&p.to_json().unwrap()).unwrap();
            assert_eq!(p.modules[0].params, last);
            let y = render(&p, &x);
            assert!(peak(&y) < 8., "{kind:?} {name} {}", peak(&y));
        }
        let mut m = Module::new(kind);
        assert_eq!(presets::apply(&mut m, all.len()), Some(all[0].0));
    }
    assert!(presets::list(Kind::Gain).is_empty());
    assert_eq!(presets::apply(&mut Module::new(Kind::Gain), 0), None);
}
