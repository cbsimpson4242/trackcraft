// SPDX-License-Identifier: GPL-3.0-or-later
//! The second part of the modules, by family.
use super::*;

mod filters;
mod guides;
mod lines;
mod newer;
mod notes;
mod signals;
mod sums;
mod waves;

/// Response at one frequency, from what comes back for an impulse.
fn answer(x: &[f32], hz: f64) -> (f64, f64) {
    let w = std::f64::consts::TAU * hz / 48000.;
    let (mut re, mut im) = (0., 0.);
    for (i, y) in x.iter().enumerate() {
        re += *y as f64 * (w * i as f64).cos();
        im -= *y as f64 * (w * i as f64).sin();
    }
    (re, im)
}
fn size((re, im): (f64, f64)) -> f64 {
    20. * re.hypot(im).max(1e-12).log10()
}
fn click(frames: usize, level: f32) -> Vec<f32> {
    let mut x = vec![0.; frames];
    x[0] = level;
    x
}
/// Gain in dB at a frequency, measured with an impulse too small to drive
/// anything.
fn gain_of(kind: Kind, set: &[(&str, f32)], output: usize, hz: f64) -> f64 {
    let [y, _] = Bench::new(kind, set, &[0], &[]).run(output, &click(48000, 1e-3), &[]);
    size(answer(&y, hz)) + 60.
}
fn close(a: f64, b: f64, by: f64, what: &str) {
    assert!((a - b).abs() <= by, "{what}: {a} is not within {by} of {b}");
}
/// The position of a kind's setting.
fn at(kind: Kind, name: &str) -> usize {
    let all = kind.info().params;
    all.iter().position(|s| s.name == name).expect(name)
}
/// Settings of a drawn curve.
fn draw(p: &mut Patch, node: u16, points: &[[f32; 3]]) {
    let n = p.node_mut(node).unwrap();
    let from = n.kind.drawn().unwrap();
    n.params[from] = points.len() as f32;
    for (k, q) in points.iter().enumerate() {
        n.params[from + 1 + k * 3..][..3].copy_from_slice(q);
    }
}

/// Nothing is allocated or freed while any module works, whatever comes in.
#[test]
fn no_module_allocates_while_it_plays() {
    for &kind in Kind::ALL {
        let info = kind.info();
        let mut b = Bench::new(kind, &[], &[], &[]);
        for k in 0..info.ins.len() {
            b.wire(0, (k % 2) as u8, 2, k as u8, 1.);
        }
        for k in 0..info.outs.len() {
            b.wire(2, k as u8, 1, 0, 0.1);
        }
        if info.outs.is_empty() {
            b.wire(0, 0, 1, 0, 1.);
        }
        if let Some(writer) = kind.reads() {
            let i = b.patch.add(Node::new(writer)).unwrap();
            let id = b.patch.nodes[i].id;
            b.wire(0, 0, id, 0, 1.);
        }
        let mut e = Engine::new(&b.patch, 120).unwrap();
        let mut x = noise(512);
        let mut again = Box::new(Engine::new(&b.patch, 120).unwrap());
        e.process(&mut x, &[], 0);
        std::mem::swap(&mut e, &mut again);
        let taken = crate::audio::device_tests::allocations(|| {
            for i in 0..20u64 {
                let events: &[(u16, u8, u8)] = match i {
                    2 => &[(3, 60, 100), (90, 64, 80)],
                    9 => &[(17, 60, 0)],
                    15 => &[(0, 64, 0)],
                    _ => &[],
                };
                e.control(7, 0, 1, i as u8);
                e.process(&mut x, events, i * 512);
            }
        });
        assert_eq!(taken, 0, "{kind:?}");
        assert!(x.iter().all(|v| v.is_finite()));
    }
}

/// Settings at both ends and noise on every input, as fast as sound: nothing
/// runs away, and once it is quiet nothing but true silence is left.
#[test]
fn hard_driven_modules_settle() {
    let out = |k: &&Kind| k.speaks() || k.feeds_gear();
    for &kind in Kind::ALL.iter().filter(|k| k.second() && !out(k)) {
        let info = kind.info();
        // Some make sound or values of their own, and some keep what they had.
        let quiet = matches!(info.family, Family::Filter | Family::Shaper | Family::Mix)
            || matches!(
                kind,
                Kind::Chorus | Kind::Flanger | Kind::Phaser | Kind::Average
            )
            || matches!(kind, Kind::PitchShift | Kind::FreqShift | Kind::LineIn);
        for level in [0., 0.5, 1.] {
            let (high, normal) = (level == 1., level == 0.5);
            let mut b = Bench::new(kind, &[], &[], &[]);
            for k in 0..info.ins.len() {
                b.wire(0, (k % 2) as u8, 2, k as u8, if high { 4. } else { -4. });
            }
            b.wire(2, 0, 1, 0, 1.);
            for (v, s) in b.patch.nodes[2].params.iter_mut().zip(info.params) {
                if !normal {
                    *v = if high { s.max } else { s.min };
                }
            }
            let mut e = Engine::new(&b.patch, 120).unwrap();
            let mut x = noise(48000);
            run(&mut e, &mut x, &[(0, 60, 100), (24000, 60, 0)], 256);
            assert!(
                x.iter().all(|v| v.is_finite() && v.abs() <= RAIL),
                "{kind:?}"
            );
            let mut rest = vec![0.; 48000 * 2 * 12];
            for (i, b) in rest.chunks_mut(512).enumerate() {
                e.process(b, &[], 48000 + i as u64 * 256);
            }
            assert!(e.cells().all(|c| !c.denormal()), "{kind:?}");
            let end = &rest[rest.len() - 9600..];
            assert!(end.iter().all(|v| !v.is_subnormal()), "{kind:?}");
            // Some sing by themselves when they are set to.
            let sings = info
                .params
                .iter()
                .any(|s| ["Resonance", "Feedback", "Keep", "Sharpness"].contains(&s.name));
            if quiet && (normal || !sings) && !matches!(kind, Kind::ScanIn | Kind::OnSwitch) {
                assert!(peak(end) < 1e-4, "{kind:?} {level}: {}", peak(end));
            }
        }
    }
}
/// Each voice has a state of its own.
#[test]
fn voices_do_not_share_what_they_keep() {
    let stateful = [
        Kind::PoleMix,
        Kind::WarmLadder,
        Kind::SallenKey,
        Kind::DriveSvf,
        Kind::Slopes,
        Kind::Nodes,
        Kind::Peaks,
        Kind::LoopFilter,
        Kind::Smear,
        Kind::DiodeClip,
        Kind::Character,
        Kind::Chorus,
        Kind::Phaser,
        Kind::PitchShift,
        Kind::Average,
        Kind::TwoBands,
        Kind::ThreeBands,
    ];
    for kind in stateful {
        let mut p = sine();
        let n = p.nodes.len() as u16;
        p.add(Node::new(kind)).unwrap();
        p.cables.retain(|c| (c.from, c.to) != (0, 2));
        for (from, to) in [(0, n), (n, 2)] {
            p.connect(Cable {
                from,
                output: 0,
                to,
                input: 0,
                amount: 0.1,
            })
            .unwrap();
        }
        assert!(p.voiced()[n as usize], "{kind:?}");
        let one = play(&p, 12000, &[(0, 60, 100)]);
        let other = play(&p, 12000, &[(0, 71, 100)]);
        let both = play(&p, 12000, &[(0, 60, 100), (0, 71, 100)]);
        assert!(peak(&one) > 0., "{kind:?}");
        // Free-running sweeps differ by nothing here, as both start at once.
        for ((a, b), c) in one.iter().zip(&other).zip(&both) {
            assert!((a + b - c).abs() < 1e-5, "{kind:?}: {a} + {b} is not {c}");
        }
    }
}
/// Left and right are worked on apart, and alike.
#[test]
fn sides_stay_apart_where_nothing_mixes_them() {
    let apart = [
        Kind::PoleMix,
        Kind::WarmLadder,
        Kind::SallenKey,
        Kind::DriveSvf,
        Kind::Fizz,
        Kind::Grit,
        Kind::Ripple,
        Kind::Slopes,
        Kind::Nodes,
        Kind::Peaks,
        Kind::LoopFilter,
        Kind::Quadrature,
        Kind::Smear,
        Kind::DiodeClip,
        Kind::Halves,
        Kind::Knees,
        Kind::Character,
        Kind::DrawnShape,
        Kind::PitchShift,
        Kind::Average,
        Kind::TwoBands,
        Kind::ThreeBands,
        Kind::ScanIn,
        Kind::ScanOut,
        Kind::PeakHold,
        Kind::SignOf,
        Kind::LineIn,
        Kind::TwinScope,
        Kind::Spectrum,
    ];
    for kind in apart {
        let through = |x: &[f32]| {
            let p = patch(
                &[(Kind::Input, &[]), (kind, &[]), (Kind::Output, &[])],
                &[(0, 0, 1, 0, 1.), (1, 0, 2, 0, 1.)],
            );
            effect(&p, x)
        };
        let x = noise(3000);
        let swapped: Vec<f32> = x.chunks(2).flat_map(|f| [f[1], f[0]]).collect();
        let (a, b) = (through(&x), through(&swapped));
        for (a, b) in a.chunks(2).zip(b.chunks(2)) {
            assert_eq!((a[0], a[1]), (b[1], b[0]), "{kind:?}");
        }
    }
}
/// Pictures of a scope and of a spectrum reach the editor.
#[test]
fn large_pictures_are_painted() {
    let p = patch(
        &[
            (Kind::Sine, &[(2, 1.), (3, 1.)]),
            (Kind::TwinScope, &[(0, 10.)]),
            (Kind::Spectrum, &[]),
            (Kind::Output, &[]),
        ],
        &[
            (0, 0, 1, 0, 0.5),
            (0, 0, 1, 1, -0.25),
            (0, 0, 2, 0, 1.),
            (1, 0, 3, 0, 1.),
            (2, 0, 3, 0, 1.),
        ],
    );
    assert_eq!((p.picture(1), p.picture(2)), (Some(0), Some(1)));
    let tap = std::sync::Arc::new(Tap::default());
    let mut e = Engine::new(&p, 120).unwrap();
    e.attach(tap.clone(), 0);
    tap.watch(Some(0));
    let mut x = vec![0.; 48000];
    run(&mut e, &mut x, &[], 256);
    let scope = tap.picture(0).unwrap();
    assert_eq!(scope.count, 480);
    // It starts where the first signal rises, and the other one is there, too.
    assert!(scope.points[0][0].abs() < 0.03 && scope.points[0][40] > 0.4);
    for (a, b) in scope.points[0].iter().zip(&scope.points[1]) {
        near(*a * -0.5, *b, 1e-5);
    }
    let sound = tap.picture(1).unwrap();
    assert_eq!(sound.count, WIDE);
    near(peak(&sound.points[0]), 1., 1e-3);
    assert!(sound.points[1].iter().all(|v| *v == 0.));
    tap.watch(Some(1));
    assert!(tap.picture(0).is_none());
}
