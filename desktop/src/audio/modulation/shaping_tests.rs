// SPDX-License-Identifier: GPL-3.0-or-later
//! The crossfader and the polynomial against numbers written by hand.
use super::{
    kernel::{Moment, State, Struck},
    kinds::FEEDS,
    shaping::{faded, formed, formula, FACTORS, LAWS},
    *,
};

/// What it gives while a key is down and something is fed into it.
fn gives(kind: Kind, set: &[(&str, f32)], key: f32, velocity: f32, x: f32) -> [f32; 3] {
    let m = Modulator::new(kind, Home::Track).with(set);
    let now = Moment {
        frame: 0.,
        beat: 0.,
        tempo: 1. / 24_000.,
        bend: 0.,
    };
    let note = Struck {
        carry: Default::default(),
        touch: [0.; 2],
        lift: None,
        stack: [0; 2],
        slice: [0.; 3],
        key,
        velocity,
        seed: 4,
    };
    let mut s = State::default();
    s.strike(kind, &m.params, &note, 7);
    s.advance(kind, &m.params, &now, 1., &[]);
    let x = [x; FEEDS];
    s.join(kind, &m.params, &x, [true; FEEDS], &now, 7);
    let mut out = [0.; 3];
    s.give(kind, &m.params, &now, 7, &mut out[..kind.outputs().len()]);
    out
}
#[track_caller]
fn near(got: [f32; 3], want: [f32; 3]) {
    let same = got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-6);
    assert!(same, "{got:?}, not {want:?}");
}

#[test]
fn a_crossfader_has_two_sides_and_a_middle() {
    let half = std::f32::consts::FRAC_1_SQRT_2;
    let fade = |law: f32, at: f32| {
        let set = [("Law", law), ("Position", at)];
        gives(Kind::Fader, &set, 60., 1., 0.)
    };
    near(fade(0., 0.), [1., 0., 0.]);
    near(fade(0., 0.25), [0.75, 0.25, 0.5]);
    near(fade(0., 0.5), [0.5, 0.5, 1.]);
    near(fade(0., 1.), [0., 1., 0.]);
    near(fade(1., 0.), [1., 0., 0.]);
    near(fade(1., 0.5), [half, half, 1.]);
    // The cosine and the sine of 60 degrees, and the sine of 120.
    near(fade(1., 2. / 3.), [0.5, 0.866_025_4, 0.866_025_4]);
    near(fade(1., 1.), [0., 1., 0.]);
    near(fade(2., 0.3), [1., 0., 0.]);
    near(fade(2., 0.4), [1., 0., 1.]);
    near(fade(2., 0.5), [0., 1., 1.]);
    near(fade(2., 0.7), [0., 1., 0.]);
    let both = [("Position", 0.25), ("Range", 0.)];
    near(gives(Kind::Fader, &both, 60., 1., 0.), [0.5, -0.5, 0.]);
    for i in 0..=1000 {
        let x = i as f32 / 1000.;
        let [a, b, _] = faded(0, x);
        assert!((a + b - 1.).abs() < 1e-6, "linear at {x}");
        let [a, b, _] = faded(1, x);
        assert!((a * a + b * b - 1.).abs() < 1e-6, "power at {x}");
        let [a, b, _] = faded(2, x);
        assert_eq!(a + b, 1., "switch at {x}");
        for law in 0..LAWS.len() {
            // The other way round it is the same with the sides changed over.
            let (one, two) = (faded(law, x), faded(law, 1. - x));
            assert!(one.iter().all(|v| (0. ..=1.).contains(v)));
            let turned = (one[0] - two[1]).abs() < 1e-6 && (one[2] - two[2]).abs() < 1e-6;
            let edge = law == 2 && [333, 334, 500, 666, 667].contains(&i);
            assert!(turned || edge, "{law} at {x}");
        }
    }
}
#[test]
fn a_polynomial_is_worked_out_as_written() {
    // 0.1 + 0.2 x - 0.3 x² + 0.4 x³ - 0.5 x⁴ + 0.6 x⁵ at a half and at -1.
    let all = [0., 0., 0., 0.1, 0.2, -0.3, 0.4, -0.5, 0.6];
    assert!((formula(&all, 0.5) - 0.1625).abs() < 1e-6);
    assert!((formula(&all, -1.) + 1.9).abs() < 1e-6);
    assert!((formula(&all, 0.) - 0.1).abs() < 1e-7);
    let one = |set: &[(&str, f32)], x: f32| gives(Kind::Formula, set, 60., 0.5, x)[0];
    let is = |a: f32, b: f32| assert!((a - b).abs() < 1e-5, "{a}, not {b}");
    // As it begins it changes nothing.
    for x in [-1., -0.3, 0., 0.7, 1.] {
        is(one(&[], x), x);
    }
    // Five folds: 5 x - 20 x³ + 16 x⁵ is the sine of five times the angle.
    let folds = [("Linear", 5.), ("Cube", -20.), ("Fifth power", 16.)];
    for i in 0..=20 {
        let angle = (i as f32 / 10. - 1.) * std::f32::consts::FRAC_PI_2;
        is(one(&folds, angle.sin()), (5. * angle).sin());
    }
    // What goes too far is cut off, and below zero where it has one side.
    let steep = [("Linear", 4.)];
    is(one(&steep, 0.5), 1.);
    is(one(&steep, -0.5), -1.);
    is(one(&[("Range", 1.)], -0.5), 0.);
    is(one(&[("Range", 1.)], 0.5), 0.5);
    let square = [("Linear", 0.), ("Square", 1.)];
    is(one(&square, -0.5), 0.25);
    is(one(&[square[0], square[1], ("Reads", 1.)], -0.5), 0.);
    // The key and velocity of the note.
    let key = |set: &[(&str, f32)], key: f32, v: f32| gives(Kind::Formula, set, key, v, 0.9)[0];
    is(key(&[("Take in", 1.)], 127., 0.2), 1.);
    is(key(&[("Take in", 1.)], 0., 0.2), -1.);
    is(key(&[("Take in", 1.), ("Reads", 1.)], 63.5, 0.2), 0.5);
    is(key(&[("Take in", 2.)], 60., 0.25), -0.5);
    is(key(&[("Take in", 2.), ("Reads", 1.)], 60., 0.25), 0.25);
    // Nothing that can be set leads out of the range.
    let specs = Kind::Formula.specs();
    for sign in 0..64 {
        let mut p = Modulator::new(Kind::Formula, Home::Track).params;
        for i in 0..6 {
            let s = &specs[FACTORS + i];
            p[FACTORS + i] = if sign >> i & 1 == 0 { s.min } else { s.max };
        }
        for x in -10..=10 {
            assert!((-1. ..=1.).contains(&formed(&p, x as f32 / 8.)));
        }
    }
}
