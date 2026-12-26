// SPDX-License-Identifier: GPL-3.0-or-later
use super::{super::contour, *};

fn drawn(set: &[(usize, f32)], more: &[(&str, f32)]) -> Module {
    let mut m = named(Kind::Contour, more);
    for &(i, db) in set {
        m.params[contour::HEAD + i] = db;
    }
    m
}

#[test]
fn a_flat_curve_changes_nothing_and_a_drawn_one_is_heard_as_drawn() {
    let x = noise(24000);
    for window in 0..4 {
        let m = drawn(&[], &[("Window", window as f32)]);
        let late = m.latency();
        assert_eq!(late, 1024 << window);
        let y = render(&patch(vec![m]), &x);
        let worst = y[late * 2..].iter().zip(&x).map(|(a, b)| (a - b).abs());
        assert!(worst.fold(0f32, f32::max) < 1e-5);
    }
    let points: Vec<_> = (0..32)
        .map(|i| (i, 12. * (i as f32 * 0.5).sin() - 4.))
        .collect();
    let m = drawn(&points, &[("Window", 2.), ("Smooth", 0.5), ("Tilt", -1.)]);
    let curve = contour::Curve::new(&m.params);
    let p = patch(vec![m]);
    for hz in [150., 400., 1000., 3100., 9000.] {
        let (got, want) = (gain(&p, hz), curve.at(hz));
        assert!((got - want).abs() < 0.6, "{hz}: {got} {want}");
    }
}

#[test]
fn the_morph_goes_from_one_curve_to_the_other() {
    let low: Vec<_> = (0..32).map(|i| (i, -24.)).collect();
    let high: Vec<_> = (32..64).map(|i| (i, 6.)).collect();
    let all: Vec<_> = low.into_iter().chain(high).collect();
    for (morph, want) in [(0., -24.), (0.5, -9.), (1., 6.)] {
        let p = patch(vec![drawn(&all, &[("Morph", morph)])]);
        let got = gain(&p, 1000.);
        assert!((got - want).abs() < 0.05, "{morph} {got}");
    }
    // Half of the amount is half of the curve, and its bottom is silence.
    let p = patch(vec![drawn(&all, &[("Amount", 0.5)])]);
    assert!((gain(&p, 1000.) + 12.).abs() < 0.05);
    let shut: Vec<_> = (0..32).map(|i| (i, -48.)).collect();
    let y = render(&patch(vec![drawn(&shut, &[])]), &noise(9000));
    assert!(peak(&y) < 1e-6);
}

#[test]
fn points_are_found_by_pitch_and_smoothing_joins_them() {
    for i in 0..contour::POINTS {
        assert_eq!(contour::nearest(contour::place(i)), i);
    }
    assert_eq!((contour::nearest(1.), contour::nearest(9e9)), (0, 31));
    let one = [(16, 24.)];
    let hard = contour::Curve::new(&drawn(&one, &[("Smooth", 0.)]).params);
    let soft = contour::Curve::new(&drawn(&one, &[("Smooth", 1.)]).params);
    let hz = contour::place(16);
    assert_eq!(hard.at(hz), 24.);
    assert!(hard.at(contour::place(17)) == 0. && soft.at(contour::place(17)) > 1.);
    assert!(soft.at(hz) < 8.);
}
