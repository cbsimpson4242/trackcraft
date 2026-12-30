// SPDX-License-Identifier: GPL-3.0-or-later
//! The modulator Keys against numbers written by hand.
use super::{
    super::curves::{places, Dot, Drawing, Line, Way},
    kernel::{Moment, State, Struck},
    keyed::{laid, lay, snapped, LAYOUTS},
    kinds::*,
    *,
};

/// What keys give, as the engine plays them.
fn played(m: &Modulator, keys: &[f32]) -> Vec<f32> {
    let one = |key: &f32| {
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
            key: *key,
            velocity: 0.5,
            seed: 4,
        };
        let mut s = State::default();
        let mut p = m.params.clone();
        p.extend(m.ways.codes().chain(std::iter::repeat(0.)).take(POINTS));
        s.strike(m.kind, &p, &note, 7);
        s.advance(m.kind, &p, &now, 1., &[]);
        s.read(m.kind, &p, &now, 7)[0]
    };
    keys.iter().map(one).collect()
}
fn like(m: &Modulator, keys: &[f32], want: &[f32]) {
    let got = played(m, keys);
    let same = got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-5);
    assert!(same && got.len() == want.len(), "{got:?}, not {want:?}");
}
fn unit() -> Modulator {
    Modulator {
        id: 7,
        ..Modulator::new(Kind::Key, Home::Track)
    }
}

#[test]
fn centre_and_span_are_as_before_and_layouts_do_what_they_say() -> Result<()> {
    let m = unit();
    let keys = [0., 36., 48., 60., 72., 84., 127.];
    like(&m, &keys, &[-1., -1., -0.5, 0., 0.5, 1., 1.]);
    // From the lowest key to the highest.
    let mut line = m.clone();
    lay(&mut line, 0);
    like(&line, &[0., 63.5, 127.], &[-1., 0., 1.]);
    // Exactly at the key, wherever it is.
    for centre in [1., 48., 60., 61., 126.] {
        let mut split = m.clone().with(&[("Centre", centre)]);
        lay(&mut split, 1);
        like(
            &split,
            &[0., centre - 1., centre, 127.],
            &[-1., -1., 1., 1.],
        );
    }
    // One step with every C, and flat between them.
    let mut octaves = m.clone();
    lay(&mut octaves, 2);
    let steps: Vec<f32> = (0..8).map(|i| 2. * i as f32 / 7. - 1.).collect();
    let keys = [23., 24., 47., 48., 59., 60., 95., 96., 127.];
    let want = [0, 1, 2, 3, 3, 4, 6, 7, 7].map(|i| steps[i]);
    like(&octaves, &keys, &want);
    for (i, name) in LAYOUTS.iter().enumerate() {
        let mut m = m.clone();
        assert_eq!(laid(&m), None);
        lay(&mut m, i);
        assert_eq!(laid(&m), Some(i), "{name}");
        let text = serde_json::to_string(&m)?;
        assert_eq!(serde_json::from_str::<Modulator>(&text)?, m);
        // Another one over it leaves nothing behind.
        lay(&mut m, (i + 1) % LAYOUTS.len());
        assert_eq!(laid(&m), Some((i + 1) % LAYOUTS.len()));
        m.point_move(0, 0., 0.3);
        assert_eq!(laid(&m), None);
    }
    Ok(())
}
#[test]
fn eight_points_stand_on_keys_and_come_from_files() -> Result<()> {
    let mut m = unit().with(&[("Value from", 1.)]);
    assert!(m.drawn() && m.used() == 2);
    assert_eq!(m.point_add(0.5, Some(0.25)), Some(1));
    assert_eq!(m.point(1)[0], 64. / 127.);
    like(&m, &[0., 64., 127.], &[-1., -0.5, 1.]);
    m.point_move(1, 60.3 / 127., 0.75);
    assert_eq!(m.point(1)[0], snapped(60.3 / 127.));
    like(&m, &[30., 60.], &[-0.25, 0.5]);
    for i in 3..8 {
        assert!(m.point_add(0.1 * i as f32, None).is_some());
    }
    // There is no room for more, and a point that goes leaves the others.
    assert_eq!((m.used(), m.point_add(0.9, None)), (8, None));
    assert!(m.point_remove(1) && m.used() == 7);
    // Curves of files, as long as they have few enough points.
    let dot = |i: usize, n: usize| Dot::new(i as f64 / n as f64, (i % 2) as f64, Line::Hold);
    let long = Drawing::new(false, (0..=8).map(|i| dot(i, 8)).collect());
    let before = m.clone();
    assert!(places::to_modulator(&mut m, &long).is_err());
    assert_eq!(m, before);
    let few = Drawing::new(false, (0..=4).map(|i| dot(i, 4)).collect());
    places::to_modulator(&mut m, &few)?;
    assert_eq!((m.used(), m.ways.get(1)), (5, Way::Hold));
    assert_eq!(places::of_modulator(&m).unwrap().points, few.points);
    like(&m, &[0., 40., 70., 100., 127.], &[-1., 1., -1., 1., -1.]);
    Ok(())
}
#[test]
fn keys_without_a_curve_are_written_as_before() -> Result<()> {
    let m = unit().with(&[("Span", 40.)]);
    let v = serde_json::to_value(&m)?;
    assert_eq!(v["params"], serde_json::json!([60., 40.]));
    let old: Modulator = serde_json::from_str(r#"{"id":7,"kind":"Key","params":[50.0]}"#)?;
    assert_eq!(
        (old.params[0], old.params[1], old.drawn()),
        (50., 24., false)
    );
    let specs = Kind::Key.specs();
    assert!(specs[2..].iter().all(|s| s.later) && specs[..2].iter().all(|s| !s.later));
    assert_eq!(specs.len(), KEY_POINTS + KEY_POINT_MOST * POINT_EACH);
    Ok(())
}
