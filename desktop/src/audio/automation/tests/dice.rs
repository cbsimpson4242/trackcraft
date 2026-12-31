// SPDX-License-Identifier: GPL-3.0-or-later
//! Random ranges: what they are as numbers, and that everything that plays a
//! curve hears the same dice.
use super::*;
use crate::{
    audio::automation::dice::{
        again, diced, on_pass, thrown, value_on, Dice, Pass, Throw,
    },
    session::notefx::hash,
};

/// Dice of the tests' own.
struct Any(u64);
impl Any {
    fn below(&mut self, n: u64) -> u64 {
        self.0 += 1;
        hash(self.0, 0x7E57) % n
    }
    fn part(&mut self) -> f32 {
        self.below(1001) as f32 / 1000.
    }
}
const SHAPES: [Shape; 5] = [
    Shape::Hold,
    Shape::Linear,
    Shape::Curve(0.6),
    Shape::Curve(-0.9),
    Shape::Smooth(0.5, 0., 1.),
];
fn curve(any: &mut Any, count: u64, gap: u64) -> Vec<Point> {
    let mut at = any.below(gap);
    let mut out = vec![];
    for k in 0..count {
        let shape = SHAPES[any.below(5) as usize];
        let p = Point::new(at, any.part(), shape);
        // One in three has none.
        out.push(match k % 3 {
            2 => p,
            _ => p.ranged(any.part() * 0.5 + 0.01, any.below(1 << 32) as u32),
        });
        at += 1 + any.below(gap);
    }
    out
}
/// A range for every point of every curve that is there.
fn roll(s: &mut Session) {
    let mut n = 0;
    for owner in owners(s) {
        let all: Vec<Param> = curves(s, owner).iter().map(|c| c.param.clone()).collect();
        for p in all.into_iter().filter(|p| *p != Param::Mute) {
            let mut points = points(s, owner, &p).unwrap();
            for x in &mut points {
                n += 1;
                *x = x.ranged(0.25, hash(n, 5) as u32);
            }
            store(s, owner, &p, points).unwrap();
        }
    }
}

#[test]
fn a_point_lands_inside_of_its_range_and_everywhere_in_it() {
    let p = Point::new(0, 0.9, LINE).ranged(0.2, 77);
    assert_eq!((p.spread(), p.number()), (0.2, Some(77)));
    let (low, high) = p.reach();
    assert!((low - 0.7).abs() < 1e-6 && high == 1.);
    let mut all: Vec<f32> = (0..2000)
        .map(|k| {
            p.thrown(Throw {
                seed: 3,
                pass: Pass::round(k),
            })
        })
        .collect();
    assert!(all.iter().all(|v| (low..=high).contains(v)));
    // The first pass is no other than the rest, and each is its own.
    all.sort_by(f32::total_cmp);
    all.dedup();
    assert!(all.len() > 1990, "{}", all.len());
    for (k, v) in all.iter().enumerate() {
        let even = low + (high - low) * k as f32 / all.len() as f32;
        assert!((v - even).abs() < 0.02, "{k}: {v}");
    }
    // Another seed is another song, and so is another number.
    let of = |seed, number| {
        let pass = Pass::FIRST;
        p.ranged(0.2, number).thrown(Throw { seed, pass })
    };
    assert_ne!(of(3, 77), of(4, 77));
    assert_ne!(of(3, 77), of(3, 78));
    assert_eq!(p.ranged(0., 5), Point::new(0, 0.9, LINE));
}

#[test]
fn new_dice_leave_points_on_the_way_where_the_way_is() {
    let mut any = Any(40);
    for round in 0..200 {
        let old = curve(&mut any, 5, 900);
        let end = old.last().unwrap().at + 10;
        let mut parts = old.clone();
        for _ in 0..6 {
            cut(&mut parts, any.below(end));
        }
        // All of them, or only some.
        let some = any.below(end);
        let from = if round % 2 == 0 { 0 } else { some };
        let (mut a, mut b) = (old.clone(), parts.clone());
        again(&mut a, |p| p.at >= from, 5);
        again(&mut b, |p| p.at >= from, 5);
        let t = Throw {
            seed: 1,
            pass: Pass::FIRST,
        };
        for f in (0..end).step_by(11).filter(|_| from == 0) {
            let (x, y) = (value_on(&a, f, t).unwrap(), value_on(&b, f, t).unwrap());
            assert!((x - y).abs() < 2e-4, "{round}, {f}: {x} {y}");
        }
        for (p, q) in old.iter().zip(&a) {
            assert_eq!((p.value, p.spread(), p.at), (q.value, q.spread(), q.at));
            assert_eq!(p.number() != q.number(), p.at >= from && p.dice.some());
        }
        // Copies are thrown each on their own from then on.
        let mut twice = old.clone();
        twice.extend(old.iter().map(|p| Point { at: p.at + end, ..*p }));
        again(&mut twice, |_| true, 5);
        for (p, q) in twice.iter().zip(&twice[old.len()..]) {
            assert!(p.number().is_none() || p.number() != q.number());
        }
    }
}

#[test]
fn a_range_goes_along_to_another_scale() {
    let to = |v: f32| 0.8 - v * 0.6;
    let way = Dice::between(
        &Point::new(0, 0.2, LINE).ranged(0.3, 5),
        &Point::new(9, 0.9, LINE).ranged(0.3, 6),
        0.4,
    );
    let own = Point::new(0, 0.5, LINE).ranged(0.2, 77);
    let edge = Point::new(0, 0.95, LINE).ranged(0.2, 77);
    let mixed = Point { dice: way, ..own };
    for p in [own, edge, mixed] {
        let q = p.through(to);
        let (low, high) = p.reach();
        assert!((q.value - to(p.value)).abs() < 1e-6 && q.dice.valid());
        assert!((q.reach().0 - to(high)).abs() < 1e-6, "{p:?} {q:?}");
        assert!((q.reach().1 - to(low)).abs() < 1e-6, "{p:?} {q:?}");
        // The other way up it goes exactly along.
        let up = p.through(|v| v * 0.5 + 0.1);
        for k in 0..50 {
            let (seed, pass) = (3, Pass::round(k));
            let t = Throw { seed, pass };
            assert!((up.thrown(t) - (p.thrown(t) * 0.5 + 0.1)).abs() < 1e-6);
        }
    }
    assert!(matches!(own.through(to).dice, Dice::Own(x, 77) if (x - 0.12).abs() < 1e-6));
    assert_eq!(own.plain().through(to).dice, Dice::None);
    assert!(!own.through(|_| 0.3).dice.some());
}

#[test]
fn a_curve_with_ranges_is_the_same_on_every_pass_when_it_is_cut() {
    let mut any = Any(1);
    for round in 0..300 {
        let points = curve(&mut any, 2 + round % 5, 900);
        let end = points.last().unwrap().at + 100;
        let mut parts = points.clone();
        for _ in 0..12 {
            cut(&mut parts, any.below(end));
        }
        assert!(valid_points(MAX_FRAMES, &parts), "{parts:?}");
        for k in 0..4 {
            let t = Throw {
                seed: round as u32,
                pass: Pass::time(k * 48_000).and(Pass::round(k)),
            };
            for f in (0..end).step_by(7) {
                let (a, b) = (value_on(&points, f, t), value_on(&parts, f, t));
                let (a, b) = (a.unwrap(), b.unwrap());
                assert!((a - b).abs() < 2e-4, "{round}, {f}: {a} {b} {points:?} {parts:?}");
            }
        }
        // What is written out for a pass does the same on the first one.
        let pass = Pass::time(12_345).and(Pass::turn(3));
        let (seed, mut out) = (9, parts.clone());
        on_pass(&mut out, pass);
        let first = Throw {
            seed,
            pass: Pass::FIRST,
        };
        assert_eq!(
            thrown(&out, first),
            thrown(&parts, Throw { seed, pass })
        );
        on_pass(&mut out, pass.less());
        assert_eq!(out, parts);
    }
}

#[test]
fn a_range_is_kept_in_the_project_and_nothing_else_is_written() -> Result<()> {
    let plain = pts(&[(0, 0.5, LINE), (9, 0.25, HOLD)]);
    assert_eq!(
        serde_json::to_string(&plain)?,
        r#"[[0,0.5],[9,0.25,"Hold"]]"#
    );
    let mut any = Any(2);
    let mut points = curve(&mut any, 6, 500);
    cut(&mut points, 600);
    let text = serde_json::to_string(&points)?;
    assert_eq!(serde_json::from_str::<Vec<Point>>(&text)?, points);
    // Nonsense is refused.
    let bad = |dice| !valid_points(99, &[Point { dice, ..plain[0] }]);
    assert!(bad(Dice::Own(0., 1)) && bad(Dice::Own(1.1, 1)) && bad(Dice::Own(f32::NAN, 1)));
    assert!(bad(Dice::Way(Default::default(), Default::default())));
    // The older envelope has no place for a range, a curve has.
    let mut s = steady(LEN)?;
    store(&mut s, TRACK, &Param::Gain, plain.clone())?;
    assert!(s.tracks[0].lane.curves.is_empty());
    let mut with = plain.clone();
    with[1] = with[1].ranged(0.1, 4);
    store(&mut s, TRACK, &Param::Gain, with.clone())?;
    assert_eq!(super::points(&s, TRACK, &Param::Gain), Some(with));
    assert!(s.tracks[0].lane.automation.is_empty());
    assert!(s.diced() && diced(&s.tracks[0].lane.curves[0].points));
    let dir = tempdir()?;
    let path = dir.path().join("Dice.tcs");
    s.save(&path, false)?;
    let again = Session::open(&path)?;
    assert_eq!(again.tracks[0].lane.curves, s.tracks[0].lane.curves);
    store(&mut s, TRACK, &Param::Gain, plain)?;
    assert!(s.tracks[0].lane.curves.is_empty() && !s.diced());
    Ok(())
}

#[test]
fn every_round_of_the_loop_throws_anew_and_a_jump_begins_with_the_first() -> Result<()> {
    let mut s = steady(LEN)?;
    s.play.seed = 21;
    let curve: Vec<Point> = pts(&[
        (300, 0.4, LINE),
        (1300, 0.5, HOLD),
        (2001, 0.3, Shape::Curve(0.6)),
        (4003, 0.45, HOLD),
        (5500, 0.35, LINE),
    ])
    .iter()
    .map(|p| p.ranged(0.3, p.at as u32))
    .collect();
    store(&mut s, TRACK, &Param::Volume, curve.clone())?;
    let on = |f: u64, k: u64| {
        let pass = Pass::time(k * LEN);
        softened(&thrown(&curve, Throw { seed: 21, pass }), f).unwrap()
    };
    let near = |x: f32, f: u64, k: u64| {
        let want = on(f, k);
        assert!((x - want).abs() < 1e-5, "frame {f} in round {k}: {x} for {want}");
    };
    let first = left(&render(&s)?);
    for (f, x) in first.iter().enumerate() {
        near(*x, f as u64, 0);
    }
    for from in [0, 1234, LEN - 700] {
        let mut g = Graph::new(&s, from, true)?;
        let mut out = [[0.; 2]; BLOCK];
        let mut heard = vec![];
        while heard.len() < LEN as usize * 4 {
            let n = g.block(&mut out)?;
            heard.extend(out[..n].iter().map(|f| f[0]));
        }
        for (i, x) in heard.iter().enumerate() {
            let at = from + i as u64;
            let (f, k) = (at % LEN, at / LEN);
            if k == 0 || f >= SOFT {
                near(*x, f, k);
            }
        }
        // No step where one round goes over into another one.
        assert!(step(&heard) < 0.7 / SOFT as f32, "{}", step(&heard));
    }
    // The rounds differ, and other dice are another song.
    assert!((0..4).all(|k| (on(1500, k) - on(1500, k + 1)).abs() > 1e-3));
    s.play.seed = 22;
    assert!(apart(&left(&render(&s)?), &first) > 0.05);
    Ok(())
}

#[test]
fn a_relative_curve_is_thrown_with_the_seed_of_the_project() -> Result<()> {
    let mut s = steady(LEN)?;
    s.tracks[0].lane.volume = 0.8;
    s.play.seed = 21;
    let scale = Param::Volume.kind(Some(Layer::Scale));
    let points = vec![Point::new(0, 0.5, HOLD).ranged(0.4, 77)];
    let own = Curve {
        param: scale.clone(),
        label: String::new(),
        points: vec![Point::new(0, 0.6, HOLD).ranged(0.3, 5)],
    };
    let first = |p: &[Point], seed| {
        let pass = Pass::FIRST;
        value_on(p, 0, Throw { seed, pass }).unwrap()
    };
    // The curve of the track, and that of a clip.
    let mut lane = s.clone();
    store(&mut lane, TRACK, &scale, points.clone())?;
    let mut clip = s.clone();
    clip.tracks[0].lane.clips[0].curves = vec![own.clone()];
    for (mut s, points) in [(lane, points), (clip, own.points)] {
        let flat = read(&s, TRACK, &Param::Volume).unwrap();
        for seed in [21, 22] {
            s.play.seed = seed;
            let mut line = Line::of(&s, TRACK, Param::Volume);
            let want = flat * first(&points, seed);
            assert!((line.aim(100) - want).abs() < 1e-5, "{} for {want}", line.aim(100));
            // One that is told of the curve while it plays has the same.
            line.set_for(&scale, Data::of(&s, TRACK, &scale));
            assert!((line.aim(100) - want).abs() < 1e-5, "{} for {want}", line.aim(100));
        }
        assert_ne!(first(&points, 21), first(&points, 22));
    }
    Ok(())
}

#[test]
fn everything_that_plays_a_song_hears_the_same_dice() -> Result<()> {
    let mut s = busy()?;
    let still = render(&s)?;
    roll(&mut s);
    s.play.seed = 5;
    let dir = tempdir()?;
    let path = dir.path().join("busy.tcs");
    s.save(&path, false)?;
    let s = Session::open(&path)?;
    let mix = render(&s)?;
    assert!(apart(&mix, &still) > 0.01);
    let (mut p, mut speaker) = Playback::prepare(&s, 0, false, RATE, 0)?;
    let heard = listen(&p, &mut speaker, usize::MAX);
    p.stop()?;
    let limited: Vec<_> = mix.iter().map(|x| x.clamp(-1., 1.)).collect();
    same(heard.as_flattened(), &limited);
    // An export, and the next one.
    for name in ["one.wav", "two.wav"] {
        let file = dir.path().join(name);
        export(&s, &file)?;
        same(&wav(&file)?, &mix);
    }
    let range = mastering::Options {
        range: Some((1500, 4500)),
        ..Default::default()
    };
    let file = dir.path().join("range.wav");
    mastering::render(&s, &file, range, &Default::default())?;
    assert!(apart(&wav(&file)?, &mix[3000..9000]) < 1e-6);
    for i in 0..s.tracks.len() {
        let mut after = s.clone();
        let printed = mastering::bounce(&s, i)?;
        after.tracks[i].lane.mute = true;
        after.tracks[i].lane.routing.id = 0;
        after.tracks.insert(i + 1, printed);
        let d = apart(&render(&after)?, &mix);
        assert!(d < 2e-5, "track {i}: {d}");
    }
    Ok(())
}

#[test]
fn a_curve_of_a_clip_throws_anew_in_every_round_of_the_clip() -> Result<()> {
    let mut seq = Sequence::new(120, 1);
    seq.notes = vec![Note {
        tick: 0,
        key: 60,
        len: 16 * STEP,
        velocity: 100,
        expression: Default::default(),
        ops: Default::default(),
    }];
    let track = session::sequence_track("Notes".into(), seq, Voice::Sine, 0, &[])?;
    let mut s = Session {
        master: 1.,
        tracks: vec![track],
        ..Session::default()
    };
    s.use_phrases_everywhere()?;
    let bar = s.tracks[0].lane.clips[0].len;
    let own = vec![
        Point::new(0, 0.3, HOLD).ranged(0.2, 1234),
        Point::new(bar / 2, 0.3, LINE).ranged(0.2, 999),
    ];
    store(&mut s, Owner::Clip(0, 0), &Param::Gain, own.clone())?;
    s.loop_out(&[(0, 0)], 3 * bar as i64)?;
    assert_eq!(s.tracks[0].lane.clips[0].len, 4 * bar);
    let on = |f: u64, k: u64| {
        let (seed, pass) = (0, Pass::round(k));
        value_on(&own, f, Throw { seed, pass }).unwrap()
    };
    let laid = laid(&s, 0, &Param::Gain).unwrap();
    for k in 0..4 {
        for f in [100, bar / 2 + 100, bar - 1] {
            let x = value_on(&laid, k * bar + f, Throw::default()).unwrap();
            assert!((x - on(f, k)).abs() < 1e-6, "{f} in round {k}: {x}");
        }
    }
    assert!((0..3).all(|k| on(5, k) != on(5, k + 1)));
    // Cut in two within a round it sounds as before.
    let whole = render(&s)?;
    let c = s.tracks[0].lane.clips[0].clone();
    for at in [bar / 3, 2 * bar + 777] {
        let mut s = s.clone();
        s.split_clips(&[(0, 0)], at)?;
        assert_eq!(s.tracks[0].lane.clips.len(), 2);
        assert!(apart(&render(&s)?, &whole) < 1e-4);
    }
    // The points of a later round are drawn into the first one.
    let seen = points(&s, Owner::Clip(0, 0), &Param::Gain).unwrap();
    store(&mut s, Owner::Clip(0, 0), &Param::Gain, seen)?;
    assert_eq!(s.tracks[0].lane.clips[0], c);
    Ok(())
}

#[test]
fn joining_curves_steps_only_where_it_did_or_where_dice_do() {
    let one = |value, dice| Point { dice, ..Point::new(0, value, Shape::Hold) };
    let after = |a: Point, b: Point| {
        let mut points = [a];
        crate::audio::automation::join(&mut points, &[b]);
        points[0].shape
    };
    let near = 0.5 / SOFT as f32 / 4.;
    assert_eq!(after(one(0.5, Dice::None), one(0.5 + near, Dice::None)), Shape::Linear);
    assert_eq!(after(one(0.5, Dice::None), one(0.6, Dice::None)), Shape::Hold);
    let thrown = one(0.5, Dice::Own(0.2, 7));
    assert_eq!(after(thrown, one(0.5, Dice::None)), Shape::Hold);
    assert_eq!(after(thrown, thrown), Shape::Linear);
}
