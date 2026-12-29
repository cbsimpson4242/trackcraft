// SPDX-License-Identifier: GPL-3.0-or-later
use super::{places::*, *};
use crate::audio::{
    modular::{self, curve::Curve, Node},
    modulation::{self, kinds, Home, Modulator},
    sound::{self, contour, Module},
};

/// A curve of so many points with every sort of line.
fn long(both: bool, count: usize) -> Drawing {
    let sorts = [
        Line::Straight,
        Line::Hold,
        Line::Bent,
        Line::Smooth,
        Line::Curved,
    ];
    let dot = |i: usize| {
        let line = sorts[i % 5];
        let level = (i * 37 % 64) as f64 / 64.;
        Dot {
            at: i as f64 / (count - 1) as f64,
            level: if both { 2. * level - 1. } else { level },
            line,
            bend: match line {
                Line::Bent => 0.75 - (i % 3) as f32 * 0.5,
                Line::Curved => -0.5 + (i % 4) as f32 * 0.25,
                _ => 0.,
            },
        }
    };
    let mut points: Vec<Dot> = (0..count).map(dot).collect();
    points[count - 1].line = Line::Straight;
    points[count - 1].bend = 0.;
    Drawing::new(both, points)
}
const PATCH: [modular::Kind; 5] = [
    modular::Kind::DrawnWave,
    modular::Kind::DrawnShape,
    modular::Kind::DrawnPhase,
    modular::Kind::DrawnLfo,
    modular::Kind::DrawnEnv,
];
const MODULATORS: [modulation::Kind; 2] = [modulation::Kind::Drawn, modulation::Kind::Reshape];
fn file(d: &Drawing) -> Drawing {
    let text = serde_json::to_string(d).unwrap();
    serde_json::from_str(&text).unwrap()
}
fn near(a: f64, b: f64, by: f64) {
    assert!((a - b).abs() <= by, "{a} and {b}");
}

#[test]
fn every_place_gives_its_curve_back() {
    for count in [2, 5, 16, 17, 32, 33, 64] {
        let d = long(true, count);
        for kind in PATCH {
            let mut n = Node::new(kind);
            to_node(&mut n, &d).unwrap();
            let kept = of_node(&n).unwrap();
            assert_eq!((kept.points.len(), n.points()), (count, count));
            let mut again = Node::new(kind);
            to_node(&mut again, &file(&kept)).unwrap();
            assert_eq!(n, again, "{kind:?} {count}");
            let text = serde_json::to_string(&n).unwrap();
            assert_eq!(serde_json::from_str::<Node>(&text).unwrap(), n);
        }
        let d = long(false, count);
        for kind in MODULATORS.into_iter().chain([modulation::Kind::Path]) {
            let mut m = Modulator::new(kind, Home::Track);
            to_modulator(&mut m, &d).unwrap();
            let kept = of_modulator(&m).unwrap();
            assert_eq!(kept.points.len(), count, "{kind:?}");
            let mut again = m.clone();
            to_modulator(&mut again, &file(&kept)).unwrap();
            assert_eq!(m, again, "{kind:?} {count}");
            let text = serde_json::to_string(&m).unwrap();
            assert_eq!(serde_json::from_str::<Modulator>(&text).unwrap(), m);
        }
    }
    let mut m = Module::new(sound::Kind::Contour);
    for which in 0..2 {
        to_module(&mut m, which, &long(false, 64)).unwrap();
        let mut again = Module::new(sound::Kind::Contour);
        let kept = file(&of_module(&m, which).unwrap());
        to_module(&mut again, which, &kept).unwrap();
        let from = contour::HEAD + which * contour::POINTS;
        let part = from..from + contour::POINTS;
        assert_eq!(m.params[part.clone()], again.params[part]);
    }
}

#[test]
fn step_sequences_give_and_take_stairs() {
    let mut m = Modulator::new(modulation::Kind::Steps, Home::Track);
    let known = built_in::all();
    let stairs = &known.iter().find(|k| k.name == "Eight stairs up").unwrap();
    to_modulator(&mut m, &stairs.drawing).unwrap();
    assert_eq!(m.used(), 8);
    assert_eq!(m.params[modulation::STEP_HEAD + 7], 1.);
    let kept = of_modulator(&m).unwrap();
    assert_eq!(kept.stairs(), Some(8));
    for (a, b) in kept.points.iter().zip(&stairs.drawing.points) {
        near(a.level, b.level, 1e-7);
    }
    // Anything else is read in the middle of each step.
    let line = &known.iter().find(|k| k.name == "Straight up").unwrap();
    to_modulator(&mut m, &line.drawing).unwrap();
    assert_eq!(m.params[modulation::STEP_HEAD + 2], 2.5 / 8.);
    for kind in [modular::Kind::Steps, modular::Kind::Array] {
        let mut n = Node::new(kind);
        to_node(&mut n, &stairs.drawing).unwrap();
        assert_eq!(n.params[0], 8.);
        let kept = file(&of_node(&n).unwrap());
        let mut again = Node::new(kind);
        to_node(&mut again, &kept).unwrap();
        assert_eq!(n, again);
    }
}

#[test]
fn all_sixty_four_points_are_played_where_they_are() {
    let d = long(true, 64);
    let mut n = Node::new(modular::Kind::DrawnPhase);
    to_node(&mut n, &d).unwrap();
    let p: Vec<f32> = n.params.iter().copied().chain(n.ways.codes()).collect();
    let c = Curve::of(n.kind, &p);
    assert_eq!(c.count(), 64);
    for (i, q) in d.points.iter().enumerate() {
        assert_eq!(c.read(q.at as f32), q.level as f32, "point {i}");
        assert_eq!(c.place(i), (q.at as f32, q.level as f32));
    }
    for i in 0..1000 {
        let x = i as f64 / 1000. + 0.0003;
        near(c.read(x as f32) as f64, d.read(x), 2e-4);
    }
    let d = long(false, 64);
    let mut m = Modulator::new(modulation::Kind::Drawn, Home::Track);
    to_modulator(&mut m, &d).unwrap();
    for (i, q) in d.points.iter().enumerate() {
        assert_eq!(m.traced(q.at as f32), q.level as f32, "point {i}");
    }
    for i in 0..1000 {
        let x = i as f64 / 1000. + 0.0003;
        near(m.traced(x as f32) as f64, d.read(x), 2e-4);
    }
}

#[test]
fn an_old_curve_is_written_as_it_was() {
    // Settings of the first release that drew curves: a head, a count and
    // sixteen points.
    for kind in PATCH {
        let new = Node::new(kind);
        let head = kind.drawn().unwrap();
        let old = head + 1 + 16 * modular::POINT;
        assert_eq!(kind.first_settings(), old);
        let mut n = new.clone();
        n.params[head] = 16.;
        for k in 0..16 {
            let at = head + 1 + k * modular::POINT;
            n.params[at..at + 3].copy_from_slice(&[k as f32 / 15., 0.5, -0.25]);
        }
        let value = serde_json::to_value(&n).unwrap();
        assert_eq!(value["params"].as_array().unwrap().len(), old);
        assert!(value.get("ways").is_none());
        assert_eq!(serde_json::from_value::<Node>(value).unwrap(), n);
    }
    for kind in MODULATORS {
        let mut m = Modulator::new(kind, Home::Track);
        m.use_points(32);
        for i in 0..32 {
            m.point_move(i, i as f32 / 31., 0.25);
        }
        let head = kind.rows().unwrap().head;
        let value = serde_json::to_value(&m).unwrap();
        assert!(value["params"].as_array().unwrap().len() <= head + 32 * 3);
        assert!(value.get("ways").is_none());
    }
}

#[test]
fn curves_move_between_places_with_the_same_picture() {
    let d = long(false, 24);
    let mut n = Node::new(modular::Kind::DrawnShape);
    to_node(&mut n, &d).unwrap();
    let there = of_node(&n).unwrap();
    assert!(there.both);
    let mut m = Modulator::new(modulation::Kind::Reshape, Home::Track);
    to_modulator(&mut m, &there).unwrap();
    let back = of_modulator(&m).unwrap();
    for (a, b) in d.picture(97).into_iter().zip(back.picture(97)) {
        near(a as f64, b as f64, 1e-5);
    }
    // An envelope takes a curve from 0 to 1 as it is.
    let mut n = Node::new(modular::Kind::DrawnEnv);
    to_node(&mut n, &d).unwrap();
    assert_eq!(of_node(&n).unwrap(), {
        let points = d.points.iter().map(|q| Dot {
            at: q.at as f32 as f64,
            level: q.level as f32 as f64,
            ..*q
        });
        Drawing::new(false, points.collect())
    });
}

#[test]
fn a_place_that_needs_ends_gets_them() {
    let d = Drawing::new(
        false,
        vec![
            Dot::new(0.25, 0.2, Line::Smooth),
            Dot::new(0.75, 0.8, Line::Straight),
        ],
    );
    let mut n = Node::new(modular::Kind::DrawnEnv);
    to_node(&mut n, &d).unwrap();
    assert_eq!(n.points(), 4);
    let got = of_node(&n).unwrap();
    for i in 0..=20 {
        near(got.read(i as f64 / 20.), d.read(i as f64 / 20.), 1e-6);
    }
    let full = Drawing::new(
        false,
        (0..64)
            .map(|i| Dot::new(i as f64 / 64., 0.5, Line::Straight))
            .collect(),
    );
    assert!(to_node(&mut n, &full).is_err());
    assert!(to_node(&mut n, &Drawing::default()).is_err());
}

#[test]
fn lines_go_as_their_names_say() {
    let one = |line| Dot::bent(0., 0., 0.).with(line);
    let read =
        |line, x| Drawing::new(false, vec![one(line), Dot::new(1., 1., Line::Straight)]).read(x);
    assert_eq!(read(Line::Hold, 0.999), 0.);
    assert_eq!(read(Line::Hold, 1.), 1.);
    assert_eq!(read(Line::Straight, 0.3), 0.3);
    assert_eq!(read(Line::Smooth, 0.25), 0.15625);
    assert_eq!(read(Line::Smooth, 0.5), 0.5);
}
impl Dot {
    fn with(self, line: Line) -> Self {
        Self { line, ..self }
    }
}

/// The areas that take the edges off a drawn wave are those under its lines.
#[test]
fn areas_are_those_under_the_lines() {
    for way in [Way::Own, Way::Hold, Way::Smooth, Way::Other] {
        for bend in [-1., -0.4, -0.05, -0.001, 0., 0.001, 0.04, 0.3, 1.] {
            let (mut one, mut two) = (0f64, 0f64);
            let steps = 20_000;
            let h = 1. / steps as f64;
            for i in 0..steps {
                let mid = (i as f64 + 0.5) * h;
                let y = match way {
                    Way::Hold => 0.,
                    Way::Smooth => mid * mid * (3. - 2. * mid),
                    Way::Own => power(mid as f32, bend as f32) as f64,
                    Way::Other => mid / (mid + (1. - mid) * (6f64 * bend).exp2()),
                };
                two += h * (one + y * h / 2.);
                one += y * h;
                if (i + 1) % 2_500 == 0 {
                    let (a, b) = modular::curve::areas_of(way, (i + 1) as f64 * h, bend);
                    near(a, one, 1e-6);
                    near(b, two, 1e-6);
                }
            }
        }
    }
}

#[test]
fn points_are_added_moved_and_turned() {
    let mut d = Drawing::new(
        false,
        vec![
            Dot::new(0., 0., Line::Straight),
            Dot::new(1., 1., Line::Straight),
        ],
    );
    assert_eq!(d.add(0.5, None), Some(1));
    assert_eq!(d.points[1].level, 0.5);
    d.shift(1, 2., -3., true);
    assert_eq!((d.points[1].at, d.points[1].level), (1., 0.));
    d.shift(0, 0.4, 0.3, true);
    assert_eq!((d.points[0].at, d.points[0].level), (0., 0.3));
    let g = Grid { across: 8, up: 4 };
    assert_eq!((g.time(0.3), g.level(-1., 0.3)), (0.25, 0.5));
    assert_eq!(g.level(0., 0.3), 0.25);
    let known = built_in::all();
    for k in known {
        // Holds change sides at the place of a jump, so look between points.
        let (a, b) = (&k.drawing, k.drawing.backward());
        for i in 0..200 {
            let x = (i as f64 + 0.37) / 200.;
            near(a.read(x), b.read(1. - x), 1e-6);
        }
        let turned = a.turned();
        near(turned.read(0.41), 1. + a.low() - a.read(0.41), 1e-12);
    }
    while d.add(0.5, None).is_some() {}
    assert_eq!(d.points.len(), MOST);
}

#[test]
fn built_in_curves_fit_everywhere() {
    let known = built_in::all();
    assert!(known.len() >= 30, "{}", known.len());
    for (i, k) in known.iter().enumerate() {
        k.drawing.check().unwrap();
        assert!(built_in::CATEGORIES.contains(&k.category));
        assert!(known[..i].iter().all(|x| x.name != k.name), "{}", k.name);
        let same = known[..i].iter().any(|x| x.drawing == k.drawing);
        assert!(!same, "{} is there twice", k.name);
        for kind in PATCH {
            let mut n = Node::new(kind);
            to_node(&mut n, &k.drawing).unwrap();
            let specs = kind.info().params;
            assert!(n.params.iter().zip(specs).all(|(v, s)| s.accepts(*v)));
            assert!(n.ways.valid());
        }
        for kind in MODULATORS.into_iter().chain([modulation::Kind::Path]) {
            let mut all = modulation::Modulators::default();
            let mut m = Modulator::new(kind, Home::Track);
            to_modulator(&mut m, &k.drawing).unwrap();
            all.add(m).unwrap();
            assert!(all.valid(), "{} {kind:?}", k.name);
        }
    }
    assert_eq!(kinds::POINTS, MOST);
    assert_eq!(modular::POINTS, MOST);
}
