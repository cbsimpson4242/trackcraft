// SPDX-License-Identifier: GPL-3.0-or-later
use super::draw::{freehand, lay, thin, wave, Stroke, Wave};
use super::stretch::{again, pull, put, within, Anchor, Edit};
use super::*;
use crate::audio::automation::{cut, store, turned, valid, value, Point, Shape};

const LINE: Shape = Shape::Linear;
const HOLD: Shape = Shape::Hold;

fn pts(list: &[(u64, f32, Shape)]) -> Vec<Point> {
    list.iter().map(|&(a, v, s)| Point::new(a, v, s)).collect()
}
/// A curve with every kind of way in it.
fn mixed() -> Vec<Point> {
    pts(&[
        (100, 0.2, LINE),
        (1_000, 0.8, Shape::Curve(0.6)),
        (2_000, 0.3, HOLD),
        (2_500, 0.9, Shape::smooth(0.4)),
        (4_000, 0.1, Shape::Curve(-0.7)),
        (5_000, 0.6, LINE),
    ])
}
fn at(points: &[Point], frame: u64) -> f32 {
    value(points, frame).unwrap()
}
#[track_caller]
fn same(a: &[Point], b: &[Point], frames: impl Iterator<Item = u64>, close: f32) {
    for f in frames {
        let (x, y) = (at(a, f), at(b, f));
        assert!((x - y).abs() <= close, "frame {f}: {x} is not {y}");
    }
}
fn sound(points: &[Point]) {
    let c = Curve {
        param: Param::Volume,
        label: String::new(),
        points: points.to_vec(),
    };
    assert!(valid(&[c]), "{points:?}");
}

#[test]
fn an_s_is_cut_and_turned_without_a_change() {
    for amount in [-1., -0.5, -0.1, 0., 0.108, 0.3, 0.7, 1.] {
        let whole = pts(&[(0, 0.1, Shape::smooth(amount)), (10_000, 0.9, LINE)]);
        // It is the same from both ends, and half way in the middle.
        assert!((at(&whole, 5_000) - 0.5).abs() < 1e-6);
        for f in (0..=5_000).step_by(97) {
            let (a, b) = (at(&whole, f), at(&whole, 10_000 - f));
            assert!((a + b - 1.).abs() < 1e-5, "{amount} {f} {a} {b}");
        }
        let mut parts = whole.clone();
        for f in [2_345, 7_000, 7_001, 5_000, 123, 9_999] {
            cut(&mut parts, f);
        }
        assert_eq!(parts.len(), 8);
        sound(&parts);
        same(&whole, &parts, 0..=10_000, 3e-5);
        let back = turned(&parts, |f| 10_000 - f);
        sound(&back);
        for f in (0..=10_000).step_by(41) {
            assert!((at(&back, f) - at(&parts, 10_000 - f)).abs() < 3e-5);
        }
    }
}
#[test]
fn shapes_are_stored_in_few_words_and_read_back() {
    let text = serde_json::to_string(&mixed()).unwrap();
    assert!(
        text.contains(r#"[2500,0.9,{"Smooth":[0.4,0.0,1.0]}]"#),
        "{text}"
    );
    assert_eq!(serde_json::from_str::<Vec<Point>>(&text).unwrap(), mixed());
    for bad in [
        Shape::Smooth(1.1, 0., 1.),
        Shape::Smooth(0.5, 0.5, 0.5),
        Shape::Smooth(0.5, -0.1, 1.),
        Shape::Smooth(f32::NAN, 0., 1.),
    ] {
        let c = Curve {
            param: Param::Volume,
            label: String::new(),
            points: pts(&[(0, 0., bad), (9, 1., LINE)]),
        };
        assert!(!valid(&[c]));
    }
}

/// What is laid into a curve leaves everything beside it as it was.
#[test]
fn a_stretch_changes_nothing_outside_of_itself() {
    let old = mixed();
    for span in [
        (0, 50),
        (50, 600),
        (100, 1_000),
        (700, 1_600),
        (1_999, 2_000),
        (2_100, 2_700),
        (2_500, 4_000),
        (3_000, 4_500),
        (4_700, 6_000),
        (5_500, 7_000),
        (0, 9_000),
    ] {
        let outside = || (0..span.0).chain(span.1 + 1..8_000);
        for edit in [
            Edit::Scale(Anchor::Middle, 0.5),
            Edit::Shift(0.1),
            Edit::Shift(0.),
            Edit::Tilt {
                by: 0.3,
                from_end: false,
            },
            Edit::Tilt {
                by: -0.3,
                from_end: true,
            },
            Edit::Mirror,
            Edit::Reverse,
            Edit::Thin(0.01),
        ] {
            let new = within(&old, span, edit, |v| v);
            sound(&new);
            same(&old, &new, outside(), 2e-5);
        }
        let flat = lay(&old, span, pts(&[(span.0, 0.5, LINE), (span.1, 0.5, LINE)]));
        sound(&flat);
        same(&old, &flat, outside(), 2e-5);
        assert!((span.0..=span.1).all(|f| at(&flat, f) == 0.5));
        // A shift by nothing is no change at all, and leaves two points.
        let still = within(&old, span, Edit::Shift(0.), |v| v);
        same(&old, &still, 0..8_000, 2e-5);
        assert!(still.len() <= old.len() + 2);
    }
    assert_eq!(within(&[], (0, 9), Edit::Mirror, |v| v), vec![]);
}
#[test]
fn each_way_to_change_a_stretch_does_what_it_says() {
    let line = pts(&[(0, 0.2, LINE), (1_000, 0.6, LINE), (2_000, 0.2, LINE)]);
    let all = (0, 2_000);
    let run = |e: Edit| within(&line, all, e, |v| v);
    // What follows the end keeps its value, by a point of its own.
    let values = |p: Vec<Point>| {
        p[..3]
            .iter()
            .map(|p| (p.value * 1e3).round() / 1e3)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        values(run(Edit::Scale(Anchor::Middle, 0.5))),
        [0.3, 0.5, 0.3]
    );
    assert_eq!(values(run(Edit::Scale(Anchor::Top, 0.5))), [0.4, 0.6, 0.4]);
    assert_eq!(values(run(Edit::Scale(Anchor::Bottom, 2.))), [0.2, 1., 0.2]);
    assert_eq!(values(run(Edit::Shift(0.5))), [0.7, 1., 0.7]);
    assert_eq!(values(run(Edit::Mirror)), [0.6, 0.2, 0.6]);
    let after = run(Edit::Mirror);
    assert_eq!((after[3].at, after[3].value), (2_001, 0.2));
    let tilt = |from_end| Edit::Tilt { by: 0.2, from_end };
    assert_eq!(values(run(tilt(false))), [0.2, 0.7, 0.4]);
    assert_eq!(values(run(tilt(true))), [0.4, 0.7, 0.2]);
    // Steps stay steps of the setting.
    let steps = within(&line, all, Edit::Shift(0.13), |v| (v * 4.).round() / 4.);
    assert_eq!(values(steps), [0.25, 0.75, 0.25]);
    let old = mixed();
    let back = within(&old, (700, 4_400), Edit::Reverse, |v| v);
    for f in (701..4_400).step_by(13) {
        // A held value changes on the frame after, seen from its other end.
        if !(2_598..=2_602).contains(&f) {
            assert!((at(&back, f) - at(&old, 5_100 - f)).abs() < 3e-5, "{f}");
        }
    }
    let longer = pull(&old, (1_000, 2_000), 3_000);
    sound(&longer);
    for f in (1_000..=3_000).step_by(2) {
        let was = at(&old, 1_000 + (f - 1_000) / 2);
        assert!((at(&longer, f) - was).abs() < 1e-4, "{f}");
    }
    same(&old, &longer, (0..1_000).chain(3_001..6_000), 2e-5);
    let shorter = pull(&old, (1_000, 2_000), 1_500);
    sound(&shorter);
    assert!((at(&shorter, 1_250) - at(&old, 1_500)).abs() < 1e-4);
    assert!((1_500..2_000).all(|f| (at(&shorter, f) - 0.3).abs() < 1e-6));
    same(&old, &shorter, (0..1_000).chain(2_001..6_000), 2e-5);
    let rounds = again(&old, (500, 1_500), 3);
    sound(&rounds);
    for f in (500..4_499).filter(|f| (f - 500) % 1_000 < 998) {
        assert!(
            (at(&rounds, f) - at(&old, 500 + (f - 500) % 1_000)).abs() < 1e-4,
            "{f}"
        );
    }
    same(&old, &rounds, (0..500).chain(4_501..6_000), 2e-5);
    let piece = stretch::lift(&old, (1_200, 2_600));
    let pasted = put(&line, 3_000, 1_400, &piece);
    sound(&pasted);
    for f in 0..=1_400 {
        assert!(
            (at(&pasted, 3_000 + f) - at(&old, 1_200 + f)).abs() < 2e-5,
            "{f}"
        );
    }
    same(&line, &pasted, (0..3_000).chain(4_401..5_000), 1e-6);
}

fn wobble(n: u64) -> f32 {
    let x = n as f32;
    0.5 + 0.3 * (x * 0.0021).sin() + 0.1 * (x * 0.013).sin() + 0.02 * (x * 0.21).sin()
}
#[test]
fn a_freehand_stroke_keeps_within_its_tolerance() {
    let all: Vec<(u64, f32)> = (0..4_000).map(|n| (n * 37, wobble(n))).collect();
    let mut last = usize::MAX;
    for close in [0.001, 0.005, 0.02, 0.1] {
        let some = freehand(&all, close, false);
        sound(&some);
        for &(f, v) in &all {
            assert!((at(&some, f) - v).abs() <= close + 1e-5, "{close} at {f}");
        }
        assert!(some.len() < last, "{} points for {close}", some.len());
        last = some.len();
        // Thinning again by as much keeps within twice of it.
        let again = thin(&some, close);
        assert!(again.len() <= some.len());
        for &(f, v) in &all {
            assert!((at(&again, f) - v).abs() <= 2. * close + 1e-5);
        }
    }
    let straight: Vec<(u64, f32)> = (0..500).map(|n| (n * 10, n as f32 / 500.)).collect();
    assert_eq!(freehand(&straight, 0.001, false).len(), 2);
    let steps = freehand(&[(0, 0.), (5, 0.), (9, 1.), (12, 1.), (20, 0.)], 0.5, true);
    assert_eq!(steps, pts(&[(0, 0., HOLD), (9, 1., HOLD), (20, 0., HOLD)]));
    // Bends and held values are left alone.
    assert_eq!(thin(&mixed(), 0.001), mixed());
}
#[test]
fn drawing_back_over_a_stroke_replaces_it() {
    let mut s = Stroke::default();
    for (f, v) in [(100, 0.1), (200, 0.2), (300, 0.3), (400, 0.4)] {
        s.to(f, v);
    }
    s.to(150, 0.9);
    assert_eq!(s.samples(), [(100, 0.1), (150, 0.9), (400, 0.4)]);
    assert_eq!(s.span(), Some((100, 400)));
}
#[test]
fn shapes_repeat_on_the_grid() {
    let next = |f: u64| (f / 1_000 + 1) * 1_000;
    let run = |k, to| wave(k, (0, to), next, (0.2, 0.8), 7);
    for k in Wave::ALL {
        for to in [4_000, 3_333] {
            let p = run(k, to);
            sound(&p);
            assert!(p.iter().all(|p| p.at <= to), "{k:?} {p:?}");
            assert!(p.iter().all(|p| (0.1999..=0.8001).contains(&p.value)));
        }
    }
    let (rise, fall) = (run(Wave::Rise, 4_000), run(Wave::Fall, 4_000));
    for f in 0..3_999u64 {
        let share = (f % 1_000) as f32 / 999.;
        assert!((at(&rise, f) - 0.2 - 0.6 * share).abs() < 1e-5, "{f}");
        assert!((at(&fall, f) - 0.8 + 0.6 * share).abs() < 1e-5, "{f}");
        let turn = (f % 1_000) as f32 / 1_000.;
        let tri = 1. - (turn * 2. - 1.).abs();
        assert!(
            (at(&run(Wave::Triangle, 4_000), f % 4_000) - 0.2 - 0.6 * tri).abs() < 1e-5 || f > 40
        );
        let sine = 0.5 + 0.3 * (turn * std::f32::consts::TAU).sin();
        if f < 1_000 {
            let drawn = at(&run(Wave::Sine, 1_000), f);
            assert!((drawn - sine).abs() < 0.003, "{f}: {drawn} {sine}");
        }
    }
    let square = run(Wave::Square, 4_000);
    assert_eq!(
        (at(&square, 499), at(&square, 500), at(&square, 1_000)),
        (0.8, 0.2, 0.8)
    );
    let random = run(Wave::Random, 4_000);
    assert_eq!(random.len(), 4);
    assert_eq!(random, run(Wave::Random, 4_000));
    assert_ne!(random, wave(Wave::Random, (0, 4_000), next, (0.2, 0.8), 8));
}

fn song() -> Session {
    let mut s = Session::default();
    for n in 0..2 {
        let mut t = create(format!("Track {n}"), |w| {
            for _ in 0..8_000 {
                w.write_sample(0.5f32)?;
                w.write_sample(0.5f32)?;
            }
            Ok(())
        })
        .unwrap();
        t.lane.clips[0].len = 1_000;
        let mut next = t.lane.clips[0].clone();
        (next.start, next.offset) = (1_000, 1_000);
        t.lane.clips.push(next.clone());
        (next.start, next.offset) = (4_000, 2_000);
        t.lane.clips.push(next);
        s.tracks.push(t);
    }
    s.strands.follow = true;
    s
}
const FIRST: Owner = Owner::Track(0);
const SECOND: Owner = Owner::Track(1);
fn read(s: &Session, o: Owner, p: &Param) -> Vec<Point> {
    auto::points(s, o, p).unwrap_or_default()
}
#[test]
fn curves_go_along_with_clips() {
    let mut s = song();
    store(&mut s, FIRST, &Param::Volume, mixed()).unwrap();
    store(
        &mut s,
        FIRST,
        &Param::Pan,
        pts(&[(0, 0.5, LINE), (4_500, 0.9, LINE)]),
    )
    .unwrap();
    let flat = pts(&[(700, 0.25, LINE)]);
    store(&mut s, FIRST, &Param::Room, flat.clone()).unwrap();
    let old = s.clone();
    let was = |p: &Param, f: u64| at(&read(&old, FIRST, p), f);

    // Along the track, over what is there.
    let mut a = old.clone();
    a.move_clips_along(&[(0, 0), (0, 1)], 5_000, Some, false)
        .unwrap();
    for p in [Param::Volume, Param::Pan] {
        let new = read(&a, FIRST, &p);
        for f in 0..2_000 {
            assert!((at(&new, 5_000 + f) - was(&p, f)).abs() < 3e-5, "{p:?} {f}");
        }
        for f in 2_000..5_000 {
            assert!((at(&new, f) - was(&p, f)).abs() < 3e-5, "{p:?} {f}");
        }
        assert!((at(&new, 7_001) - was(&p, 7_001)).abs() < 1e-5);
    }
    assert_eq!(read(&a, FIRST, &Param::Room), flat);

    // A copy to another track leaves the first one as it is.
    let mut b = old.clone();
    let new = b
        .move_clips_along(&[(0, 1)], 500, |_| Some(1), true)
        .unwrap();
    assert_eq!(new, [(1, 3)]);
    assert_eq!(read(&b, FIRST, &Param::Volume), mixed());
    let there = read(&b, SECOND, &Param::Volume);
    for f in 0..1_000 {
        assert!((at(&there, 1_500 + f) - was(&Param::Volume, 1_000 + f)).abs() < 3e-5);
    }
    let own = auto::read(&b, SECOND, &Param::Volume).unwrap();
    assert_eq!((at(&there, 0), at(&there, 1_499)), (own, own));
    assert!((at(&there, 2_501) - own).abs() < 1e-6);

    // Deleted ones take theirs along, and what is around stays.
    let mut c = old.clone();
    c.delete_clips_along(&[(0, 1)]).unwrap();
    let left = read(&c, FIRST, &Param::Volume);
    let before = was(&Param::Volume, 999);
    assert!((1_000..2_000).all(|f| (at(&left, f) - before).abs() < 1e-6));
    for f in (0..1_000).chain(2_000..6_000) {
        assert!((at(&left, f) - was(&Param::Volume, f)).abs() < 3e-5, "{f}");
    }
    // A split changes nothing that is heard.
    let mut d = old.clone();
    d.split_clips_along(&[(0, 1)], 1_300).unwrap();
    let split = read(&d, FIRST, &Param::Volume);
    assert_eq!(split.len(), mixed().len() + 1);
    same(&split, &mixed(), 0..6_000, 3e-5);
    // Copied clips bring theirs to wherever they are put.
    let mut e = old.clone();
    let lifted = e.lift_clips(&[(0, 0), (0, 1)]).unwrap();
    e.drop_clips(&lifted, 10_000, 1).unwrap();
    let there = read(&e, SECOND, &Param::Volume);
    for f in 0..2_000 {
        assert!(
            (at(&there, 10_000 + f) - was(&Param::Volume, f)).abs() < 3e-5,
            "{f}"
        );
    }
    // Without the switch nothing of the kind happens.
    let mut f = old.clone();
    f.strands.follow = false;
    f.move_clips_along(&[(0, 0)], 5_000, Some, false).unwrap();
    f.delete_clips_along(&[(0, 1)]).unwrap();
    assert_eq!(read(&f, FIRST, &Param::Volume), mixed());
}
#[test]
fn a_curve_without_a_home_on_the_other_track_stays() {
    use crate::audio::sound::{Kind, Module};
    let mut s = song();
    let patch = &mut s.tracks[0].lane.sound;
    patch.enabled = true;
    patch.insert(None, Module::new(Kind::Eq)).unwrap();
    let list = auto::list(&s, FIRST);
    let eq = list
        .into_iter()
        .find(|p| matches!(p, Param::Module { .. }))
        .unwrap();
    store(&mut s, FIRST, &eq, mixed()).unwrap();
    let went = Went {
        owner: FIRST,
        from: 1_000,
        to: 2_000,
        now: Some((Owner::Track(1), 1_000)),
        copy: false,
    };
    assert_eq!(s.carry_curves(&[went]).unwrap(), 1);
    assert_eq!(read(&s, FIRST, &eq), mixed());
}
#[test]
fn lanes_open_close_and_move_without_their_curves() {
    let mut s = song();
    store(&mut s, FIRST, &Param::Volume, mixed()).unwrap();
    s.with_shelf(FIRST, |f| {
        assert_eq!(
            (
                f.open(&Param::Volume),
                f.open(&Param::Mute),
                f.open(&Param::Pan)
            ),
            (0, 1, 2)
        );
        assert_eq!(f.open(&Param::Mute), 1);
        assert_eq!(f.shift(&Param::Pan, 0), Some(0));
    });
    let names = |s: &Session| {
        s.shelf(FIRST)
            .rows
            .iter()
            .map(|r| r.param.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&s), [Param::Pan, Param::Volume, Param::Mute]);
    assert_eq!(s.hidden(FIRST), 0);
    s.with_shelf(FIRST, |f| f.rows[1].folded = true);
    assert_eq!(s.hidden(FIRST), 1);
    s.with_shelf(FIRST, |f| assert!(f.close(&Param::Volume)));
    assert_eq!((names(&s).len(), s.hidden(FIRST)), (2, 1));
    assert_eq!(read(&s, FIRST, &Param::Volume), mixed());
    // The project and buses have theirs, which go once they say nothing.
    let bus = s.routing.add("Verb").unwrap();
    s.with_shelf(Owner::Bus(bus), |f| f.open(&Param::Volume));
    s.with_shelf(Owner::PROJECT, |f| f.open(&Param::Crossfade));
    assert_eq!(s.strands.buses.len(), 2);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Lanes.tcs");
    s.save(&path, false).unwrap();
    let back = Session::open(&path).unwrap();
    assert_eq!((&back.strands, names(&back)), (&s.strands, names(&s)));
    s.with_shelf(Owner::Bus(bus), |f| f.close(&Param::Volume));
    s.with_shelf(Owner::PROJECT, |f| f.close(&Param::Crossfade));
    assert!(s.strands.buses.is_empty());
}
#[test]
fn what_is_off_reaches_the_engine_without_points() {
    let mut s = song();
    store(&mut s, FIRST, &Param::Volume, mixed()).unwrap();
    store(
        &mut s,
        FIRST,
        &Param::Gain,
        pts(&[(0, 0.5, LINE), (900, 0.1, LINE)]),
    )
    .unwrap();
    assert!(matches!(s.awake(), Cow::Borrowed(_)));
    assert!(s.steers(FIRST, &Param::Volume) && s.steers(FIRST, &Param::Gain));
    let len = |s: &Session, p: &Param| read(&s.awake(), FIRST, p).len();
    for way in 0..3 {
        let mut s = s.clone();
        s.with_shelf(FIRST, |f| match way {
            0 => f.off = vec![Param::Volume, Param::Gain],
            1 => f.deaf = true,
            _ => f.held = vec![Param::Volume, Param::Gain],
        });
        assert_eq!((len(&s, &Param::Volume), len(&s, &Param::Gain)), (0, 0));
        assert!(!s.steers(FIRST, &Param::Volume));
        // The curve is still there to come back.
        assert_eq!(read(&s, FIRST, &Param::Volume), mixed());
        assert_eq!(s.awake().tracks[0].lane.strands, s.tracks[0].lane.strands);
    }
    s.with_shelf(FIRST, |f| f.off = vec![Param::Volume]);
    assert_eq!((len(&s, &Param::Volume), len(&s, &Param::Gain)), (0, 2));
}
#[test]
fn a_copied_folder_keeps_the_lanes_of_its_bus() {
    let mut s = song();
    let (id, _) = s.fold_tracks(&[0, 1], "Both").unwrap();
    let bus = s.folder(id).unwrap().bus;
    s.with_shelf(Owner::Bus(bus), |f| {
        f.open(&Param::Volume);
        f.off = vec![Param::Pan];
    });
    s.duplicate_rows(&[], Some(id)).unwrap();
    let copy = s.folders.iter().find(|f| f.id != id).unwrap().bus;
    assert!(copy != 0 && copy != bus);
    assert_eq!(s.shelf(Owner::Bus(copy)), s.shelf(Owner::Bus(bus)));
    // The same in another project, where the bus has another number.
    let what = s.lift_tracks(&[], &[id]).unwrap();
    let mut other = Session::default();
    other.routing.add("Taken").unwrap();
    let place = folders::Place {
        folder: 0,
        index: 0,
    };
    other.drop_tracks(&what, place, false).unwrap();
    let there = other.folders[0].bus;
    assert_eq!(other.routing.buses.len(), 2);
    assert_eq!(other.shelf(Owner::Bus(there)), s.shelf(Owner::Bus(bus)));
}
