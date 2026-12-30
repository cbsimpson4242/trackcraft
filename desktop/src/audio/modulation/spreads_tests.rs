// SPDX-License-Identifier: GPL-3.0-or-later
//! The twelve spreads of Stack position against numbers written by hand.
use super::{
    super::curves::{places, Dot, Drawing, Line},
    kernel::{Moment, State, Struck},
    kinds::*,
    spreads::{self, *},
    *,
};

/// A stack with some settings, where "Way" is any of the twelve spreads.
fn unit(set: &[(&str, f32)]) -> Modulator {
    let mut m = Modulator::new(Kind::Stack, Home::Track);
    for (name, v) in set {
        match *name {
            "Way" => choose(&mut m.params, *v as usize),
            name => m = m.with(&[(name, *v)]),
        }
    }
    m.id = 7;
    m
}
/// What the voices of a stack get as the engine plays them.
fn played(m: &Modulator, count: u8) -> Vec<f32> {
    let one = |at| {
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
            stack: [at, count],
            slice: [0.; 3],
            key: 60.,
            velocity: 0.5,
            seed: 40 + at as u32,
        };
        let mut s = State::default();
        // With the ways of the lines behind the settings, as the engine has them.
        let mut p = m.params.clone();
        p.extend(m.ways.codes().chain(std::iter::repeat(0.)).take(POINTS));
        s.strike(m.kind, &p, &note, 7);
        s.advance(m.kind, &p, &now, 1., &[]);
        s.read(m.kind, &p, &now, 7)[0]
    };
    (0..count).map(one).collect()
}
fn like(set: &[(&str, f32)], count: u8, want: &[f32]) {
    let got = played(&unit(set), count);
    let same = got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-5);
    assert!(
        got.len() == want.len() && same,
        "{set:?} {count}: {got:?}, not {want:?}"
    );
}

#[test]
fn every_spread_gives_the_numbers_that_it_says() {
    let s = |n: usize| ("Way", n as f32);
    like(&[s(0)], 1, &[0.]);
    like(&[s(0)], 5, &[-1., -0.5, 0., 0.5, 1.]);
    like(&[s(2)], 3, &unit(&[]).params[STACK_HEAD..STACK_HEAD + 3]);
    like(&[s(3)], 1, &[0.]);
    like(&[s(3)], 4, &[1., 1. / 3., 1. / 3., 1.]);
    like(&[s(3)], 5, &[1., 0.5, 0., 0.5, 1.]);
    like(&[s(4)], 1, &[0.]);
    like(&[s(4)], 2, &[0., 1.]);
    like(&[s(4)], 5, &[0., 0.5, -0.5, 1., -1.]);
    like(&[s(4)], 4, &[0., 0.5, -0.5, 1.]);
    like(&[s(5)], 5, &[-1., -0.25, 0., 0.25, 1.]);
    like(&[s(5), ("Exponent", 1.)], 5, &[-1., -0.5, 0., 0.5, 1.]);
    like(&[s(5), ("Exponent", 0.5)], 3, &[-1., 0., 1.]);
    like(&[s(5), ("Exponent", 3.)], 5, &[-1., -0.125, 0., 0.125, 1.]);
    like(&[s(6)], 4, &[0., 0.1, 0.2, 0.3]);
    like(
        &[s(6), ("Each voice", -0.4)],
        5,
        &[0., -0.4, -0.8, -1., -1.],
    );
    like(&[s(7)], 4, &[0., 1., 0., -1.]);
    like(&[s(7), ("Phase", 0.25)], 4, &[1., 0., -1., 0.]);
    like(&[s(7), ("Rounds", 2.)], 4, &[0.; 4]);
    like(&[s(8), ("Rounds", 0.5)], 4, &{
        let whole = played(&unit(&[s(8)]), 8);
        [whole[0], whole[1], whole[2], whole[3]]
    });
    like(&[s(9)], 3, &[1., 0., 0.]);
    like(&[s(10)], 3, &[0., 0., 1.]);
    like(&[s(9)], 1, &[1.]);
    like(&[s(10)], 1, &[1.]);
    // A triangle goes up and down in straight lines.
    let all = played(&unit(&[s(8)]), 8);
    let (low, high) = all
        .iter()
        .fold((0f32, 0f32), |(a, b), v| (a.min(*v), b.max(*v)));
    assert_eq!((low, high), (-1., 1.));
    for i in 0..8 {
        let step = (all[(i + 1) % 8] - all[i]).abs();
        assert!((step - 0.5).abs() < 1e-5, "{all:?}");
    }
    // Whatever is set, nothing leaves the range, and nothing is not a number.
    for spread in 0..spreads::NAMES.len() {
        for spec in Kind::Stack.specs().iter().skip(1) {
            if spec.name == "More spreads" {
                continue;
            }
            for v in [spec.min, spec.max] {
                for n in [1, 2, 3, 7, 16] {
                    let all = played(&unit(&[s(spread), (spec.name, v)]), n);
                    assert!(
                        all.iter().all(|v| (-1. ..=1.).contains(v)),
                        "{spread} {} {v}: {all:?}",
                        spec.name
                    );
                }
            }
        }
    }
}
#[test]
fn chance_repeats_and_its_picture_is_the_one_that_plays() {
    for (seed, spread) in (0..5).flat_map(|k| (0..spreads::NAMES.len()).map(move |s| (k, s))) {
        let m = unit(&[("Way", spread as f32), ("Seed", seed as f32)]);
        let mut p = m.params.clone();
        p.extend([0.; POINTS]);
        assert_eq!(
            picture(&p, 7, 6),
            played(&m, 6),
            "{}",
            spreads::NAMES[spread]
        );
        assert_eq!(played(&m, 6), played(&m, 6));
    }
    let of = |seed| played(&unit(&[("Spread", RANDOM as f32), ("Seed", seed)]), 6);
    assert_ne!(of(1.), of(2.));
}
#[test]
fn voices_lie_along_a_curve_from_a_file() -> Result<()> {
    let mut m = unit(&[]);
    assert!(places::modulator_limits(&m).is_none() && !m.drawn());
    choose(&mut m.params, CURVE);
    assert!(m.drawn() && places::modulator_limits(&m).is_some());
    let line = Line::Straight;
    let shape = Drawing {
        points: vec![
            Dot::new(0., 0.5, line),
            Dot::new(0.5, 1., line),
            Dot::new(1., 0., line),
        ],
        ..places::of_modulator(&m).unwrap()
    };
    places::to_modulator(&mut m, &shape)?;
    assert_eq!((m.used(), m.point(1)), (3, [0.5, 1., 0.]));
    let got = played(&m, 5);
    for (a, b) in got.iter().zip([0., 0.5, 1., 0., -1.]) {
        assert!((a - b).abs() < 1e-5, "{got:?}");
    }
    // Lines that jump, and one that is bent, go into the engine as well.
    let mut jump = shape.clone();
    jump.points[0].line = Line::Hold;
    places::to_modulator(&mut m, &jump)?;
    assert_eq!(played(&m, 5)[1], 0.);
    // It comes back as it was, also from a file.
    let text = serde_json::to_string(&m)?;
    let back: Modulator = serde_json::from_str(&text)?;
    assert_eq!(back, m);
    assert_eq!(places::of_modulator(&back).unwrap().points, jump.points);
    Ok(())
}
#[test]
fn a_stack_that_uses_nothing_new_is_written_as_before() -> Result<()> {
    let old = |m: &Modulator| -> Result<usize> {
        let v: serde_json::Value = serde_json::to_value(m)?;
        Ok(v["params"].as_array().map_or(0, Vec::len))
    };
    for spread in 0..3 {
        let m = unit(&[("Spread", spread as f32), ("Voice 16", 0.2)]);
        assert!(old(&m)? <= STACK_HEAD + SIDES, "{spread}");
        assert_eq!(
            serde_json::from_str::<Modulator>(&serde_json::to_string(&m)?)?,
            m
        );
    }
    // The older choice has the places that automation of it was written for.
    assert_eq!(Kind::Stack.specs()[0].steps(), 2);
    let both = [FIRST, &MORE[1..]].concat();
    assert_eq!(both, spreads::NAMES);
    for i in 0..spreads::NAMES.len() {
        let mut m = unit(&[("Spread", 1.)]);
        choose(&mut m.params, i);
        assert_eq!(way(&m.params), i);
    }
    // All that is new says so.
    let specs = Kind::Stack.specs();
    assert!(specs[..STACK_HEAD + SIDES].iter().all(|s| !s.later));
    assert!(specs[STACK_HEAD + SIDES..].iter().all(|s| s.later));
    Ok(())
}
