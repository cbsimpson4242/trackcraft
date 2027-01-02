// SPDX-License-Identifier: GPL-3.0-or-later
use super::{
    super::picture::{self, Picture},
    *,
};

/// Drawn response against the measured one.
fn agrees(m: Module, curve: usize, limit: f64) {
    const POINTS: usize = 181;
    let Picture::Response { curves, .. } = picture::picture(&m, 120., POINTS) else {
        panic!("{:?} has no response", m.kind);
    };
    let heard = spectrum(&patch(vec![m.clone()]), 24000);
    for i in (6..POINTS).step_by(6) {
        let hz = 20. * 1000f64.powf(i as f64 / (POINTS - 1) as f64);
        let drawn = curves[curve][i] as f64;
        if drawn > -40. {
            let got = db(heard(hz));
            assert!(
                (got - drawn).abs() < limit,
                "{:?} {hz}: {got} {drawn}",
                m.kind
            );
        }
    }
}

#[test]
fn drawn_responses_are_the_ones_heard() {
    agrees(with(Kind::Lowpass, &[(1, 900.), (2, 3.)]), 0, 0.05);
    agrees(with(Kind::Bandpass, &[(1, 2500.), (2, 1.)]), 0, 0.05);
    agrees(with(Kind::Highpass, &[(1, 300.), (2, 0.7)]), 0, 0.05);
    let eq = with(
        Kind::Eq,
        &[
            (1, 200.),
            (2, 7.),
            (4, 1500.),
            (5, -9.),
            (6, 2.),
            (7, 7000.),
            (8, 5.),
        ],
    );
    agrees(eq, 0, 0.05);
    agrees(
        named(
            Kind::EqPlus,
            &[
                ("3 Gain", 8.),
                ("5 Gain", -10.),
                ("8 Type", 5.),
                ("8 Freq", 9000.),
            ],
        ),
        0,
        0.05,
    );
    let set = [
        ("Low boost", 9.),
        ("Low cut", -7.),
        ("Peak boost", 6.),
        ("High cut", -5.),
    ];
    agrees(named(Kind::Passive, &set), 0, 0.05);
    let set = [("Low boost", 7.), ("Dip", -8.), ("High boost", 5.)];
    agrees(named(Kind::Mids, &set), 0, 0.05);
    // Bands of a split and of the multiband, by silencing the others.
    for band in 0..2 {
        let mut split = with(Kind::Split, &[(1, 700.)]);
        split.routing = Routing::Bands;
        let drawn = split.clone();
        split.chains[1 - band].push(with(Kind::Gain, &[(0, -60.)]));
        split.chains[1 - band].push(with(Kind::Gain, &[(0, -60.)]));
        let Picture::Response { curves, .. } = picture::picture(&drawn, 120., 31) else {
            panic!();
        };
        let heard = spectrum(&patch(vec![split]), 24000);
        for i in (3..31).step_by(3) {
            let hz = 20. * 1000f64.powf(i as f64 / 30.);
            let drawn = curves[band][i] as f64;
            if drawn > -36. {
                assert!((db(heard(hz)) - drawn).abs() < 0.1, "{band} {hz} {drawn}");
            }
        }
    }
    let m = named(
        Kind::Multiband,
        &[
            ("2 State", 1.),
            ("1 Ratio", 1.),
            ("2 Ratio", 1.),
            ("3 Ratio", 1.),
            ("2 Gain", 3.),
        ],
    );
    agrees(m, 1, 0.1);
}

#[test]
fn drawn_levels_and_shapes_are_the_ones_heard() {
    let kinds = [
        (Kind::Compressor, vec![(1, -30.), (2, 5.), (6, 4.)]),
        (Kind::CompPlus, vec![(1, -30.), (2, 5.), (7, 1.)]),
        (Kind::UpDown, vec![]),
        (Kind::Expander, vec![]),
        (Kind::Limiter, vec![(0, -9.), (1, 6.)]),
        (Kind::TruePeak, vec![(0, -9.), (1, 6.)]),
        (Kind::Gate, vec![]),
    ];
    for (kind, set) in kinds {
        let m = with(kind, &set);
        let Picture::Levels { curve, low } = picture::picture(&m, 120., 101) else {
            panic!("{kind:?}");
        };
        for i in (5..100).step_by(19) {
            let x = low * (1. - i as f32 / 100.);
            let y = render(&patch(vec![m.clone()]), &vec![amp(x); 96000 * 2]);
            let got = 20. * y[96000 * 2 - 1].abs().max(1e-6).log10();
            if curve[i] < -100. {
                continue;
            }
            assert!(
                (got - curve[i]).abs() < 0.15,
                "{kind:?} at {x}: {got} {}",
                curve[i]
            );
        }
    }
    for kind in [Kind::Drive, Kind::Saturator, Kind::Folder, Kind::Crusher] {
        let mut m = with(kind, &[]);
        if kind == Kind::Folder {
            m.params[4] = 20000.;
        }
        let Picture::Shape { curve, top, .. } = picture::picture(&m, 120., 201) else {
            panic!("{kind:?}");
        };
        assert!(top >= 1. && curve.len() == 201);
        // Slow enough for oversampling filters, quick enough for the block
        // against a constant.
        let x = sine(110., 1., 9600);
        let y = render(&patch(vec![m.clone()]), &x);
        for i in 4800..5400 {
            let at = (x[(i - m.latency()) * 2] + 1.) * 100.;
            let k = (at as usize).min(199);
            let (a, b) = (curve[k], curve[k + 1]);
            let want = a + (b - a) * (at - k as f32);
            let near = if kind == Kind::Crusher { 0.07 } else { 0.04 };
            assert!(
                (y[i * 2] - want).abs() < near,
                "{kind:?} {i} {} {want}",
                y[i * 2]
            );
        }
    }
}

#[test]
fn drawn_echoes_and_fields_are_the_ones_heard() {
    let mut x = vec![0.; 48000 * 6];
    x[..2].fill(1.);
    for kind in [
        Kind::DelayPlus,
        Kind::DualDelay,
        Kind::PingPong,
        Kind::FourTap,
        Kind::Echo,
    ] {
        let mut m = with(kind, &[(0, 1.)]);
        for (v, s) in m.params.iter_mut().zip(kind.specs()) {
            match s.name {
                "Low cut" => *v = 20.,
                "High cut" => *v = 20000.,
                _ => {}
            }
        }
        let Picture::Echoes { taps, span } = picture::picture(&m, 120., 2) else {
            panic!("{kind:?}");
        };
        assert!(span > 0. && taps.len() > 3);
        let y = render(&patch(vec![m]), &x);
        for &(ms, ..) in taps.iter().filter(|t| t.0 < 2800.) {
            let at = (ms * 48.).round() as usize;
            // Repeats that fall together are heard together.
            let mut want = [0f32; 2];
            for &(_, level, side) in taps.iter().filter(|t| (t.0 - ms).abs() < 0.04) {
                want[0] += level * (1. - side).min(1.);
                want[1] += level * (1. + side).min(1.);
            }
            for (ch, want) in want.into_iter().enumerate() {
                let near = &y[(at - 2) * 2..(at + 3) * 2];
                let got = near.iter().skip(ch).step_by(2).sum::<f32>();
                let loose = if kind == Kind::Echo { 0.12 } else { 0.01 };
                assert!(
                    (got - want).abs() < loose,
                    "{kind:?} {ms} {ch} {got} {want}"
                );
            }
        }
    }
    let x = noise(500);
    for m in [
        with(Kind::Gain, &[(0, -3.), (1, 0.4), (2, 0.3)]),
        with(Kind::Tool, &[(0, 2.), (1, 1.), (3, 1.5), (4, -0.3)]),
        with(Kind::Tool, &[(3, 0.5), (7, 1.)]),
        with(Kind::Stereo, &[(1, -2.), (2, 4.), (5, 0.6)]),
    ] {
        let Picture::Field(f) = picture::picture(&m, 120., 2) else {
            panic!();
        };
        let y = render(&patch(vec![m.clone()]), &x);
        for (x, y) in x.chunks(2).zip(y.chunks(2)) {
            assert!((f[0] * x[0] + f[1] * x[1] - y[0]).abs() < 1e-3, "{m:?}");
            assert!((f[2] * x[0] + f[3] * x[1] - y[1]).abs() < 1e-3, "{m:?}");
        }
    }
}

#[test]
fn every_device_has_a_picture_and_sound_handles() {
    let mut dice = Dice::new(8);
    for kind in Kind::ALL {
        for round in 0..12 {
            let mut m = if round == 0 {
                Module::new(kind)
            } else {
                random(kind, &mut dice)
            };
            if kind == Kind::Split {
                m.routing = Routing::ALL[round % 4];
            }
            let specs = kind.specs();
            let all: Vec<f32> = match picture::picture(&m, 97., 64) {
                Picture::Response {
                    curves,
                    lines,
                    range,
                } => {
                    assert!(
                        range.0 < range.1
                            && (!curves.is_empty() || !lines.is_empty() || kind == Kind::Resonator)
                    );
                    curves.into_iter().flatten().chain(lines).collect()
                }
                Picture::Levels { curve, .. } => curve,
                Picture::Shape { curve, other, .. } => curve
                    .into_iter()
                    .chain(other.into_iter().flatten())
                    .collect(),
                Picture::Echoes { taps, span } => taps
                    .iter()
                    .flat_map(|t| [t.0, t.1, t.2])
                    .chain([span])
                    .collect(),
                Picture::Decay { curves, seconds } | Picture::Wave { curves, seconds } => {
                    assert!(curves.iter().all(|c| c.len() == 64));
                    curves.into_iter().flatten().chain([seconds]).collect()
                }
                Picture::Shift { from, to } => from.into_iter().chain(to).collect(),
                Picture::Field(f) => f.to_vec(),
                Picture::Pad { x, y } => vec![x, y],
                Picture::Parts(parts) => {
                    // Layers are listed, and a new container has none yet.
                    let layers = m.chains.iter().map(Vec::len).sum();
                    let count = if kind.layered() {
                        layers
                    } else {
                        // A place that came later has no chain while it is empty.
                        m.chains.len().max(kind.slots().len())
                    };
                    assert_eq!(parts.len(), count);
                    vec![]
                }
                Picture::Offset {
                    moved,
                    wanted,
                    room,
                } => vec![moved, wanted, room],
                Picture::Bars(all) => all.into_iter().flatten().collect(),
                Picture::Live => vec![],
            };
            assert!(all.iter().all(|v| v.is_finite()), "{kind:?} {m:?}");
            for h in picture::handles(&m) {
                for p in [h.across, h.up, h.wide].into_iter().flatten() {
                    assert!(p < specs.len());
                }
                assert!(h.x.is_finite() && h.y.is_finite());
            }
            assert!((0..specs.len()).filter(|n| !picture::idle(&m, *n)).count() > 0);
            if let Some((_, first, size, count)) = picture::sets(&m) {
                assert!(first + size * count <= specs.len());
            }
            let few = picture::telling(&m, 3);
            // A plain split says all there is to say in its graph.
            assert!(few.len() <= 3 && (!few.is_empty() || kind == Kind::Split));
            assert!(few.iter().all(|n| *n < specs.len()));
            assert!(!picture::about(&m, Rate::FILE).is_empty());
        }
    }
}

/// A setting that is drawn as one without effect has none, however the others
/// stand.
#[test]
fn settings_that_are_drawn_as_idle_change_nothing() {
    let mut dice = Dice::new(99);
    let x = noise(6000);
    let (mut bad, mut tried) = (std::collections::BTreeSet::new(), 0);
    // The bank keeps its own pitches until somebody plays, and nobody does.
    let all = deeper().chain(added()).filter(|k| *k != Kind::Resonator);
    for kind in all {
        for _ in 0..12 {
            let m = random(kind, &mut dice);
            let idle: Vec<_> = (0..m.params.len())
                .filter(|n| picture::idle(&m, *n))
                .collect();
            if idle.is_empty() {
                continue;
            }
            let before = render(&patch(vec![m.clone()]), &x);
            for n in idle {
                let mut other = m.clone();
                let spec = &kind.specs()[n];
                other.params[n] = spec.land(dice.roll().abs());
                tried += 1;
                let after = render(&patch(vec![other]), &x);
                let apart = after.iter().zip(&before).map(|(a, b)| (a - b).abs());
                let apart = apart.fold(0f32, f32::max);
                // A bell that stands at zero is one only to the last digit.
                if apart > 1e-5 {
                    bad.insert(format!("{kind:?} {} {apart}", spec.name));
                }
            }
        }
    }
    println!("{tried} settings were tried");
    assert!(tried > 300 && bad.is_empty(), "{bad:#?}");
}
