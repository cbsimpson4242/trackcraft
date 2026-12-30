// SPDX-License-Identifier: GPL-3.0-or-later
//! Every way between two points as the engine plays it, on any number of
//! threads and in every kind of render, and what a great many curves cost.
use super::*;
use crate::audio::{graph_tests, modulation, pool::Pool};

const S: fn(f32) -> Shape = Shape::smooth;

/// The formulas as they are written down for the user, in double precision.
fn formula(shape: Shape, t: f64) -> f64 {
    let ease = |t: f64, bend: f32| t / (t + (1. - t) * (6. * f64::from(bend)).exp2());
    let swing = |t: f64, bend: f32| match t < 0.5 {
        true => ease(2. * t, bend) / 2.,
        false => 1. - ease(2. - 2. * t, bend) / 2.,
    };
    match shape {
        Shape::Hold => 0.,
        Shape::Linear => t,
        Shape::Curve(bend) => ease(t, bend),
        Shape::Smooth(bend, from, to) => {
            let (from, to) = (f64::from(from), f64::from(to));
            let (a, b) = (swing(from, bend), swing(to, bend));
            (swing(from + (to - from) * t, bend) - a) / (b - a)
        }
    }
}
fn drawn(p: &[Point], f: u64) -> f64 {
    let i = p.iter().rposition(|p| p.at <= f).unwrap_or(0);
    let (a, Some(b)) = (p[i], p.get(i + 1)) else {
        return f64::from(p[i].value);
    };
    let t = f.saturating_sub(a.at) as f64 / (b.at - a.at) as f64;
    let (v, w) = (f64::from(a.value), f64::from(b.value));
    v + (w - v) * formula(a.shape, t)
}
/// Up and down in each shape: straight, held, slow at one end or the other,
/// slow or fast at both, and a piece of an S.
const SHAPES: [Shape; 10] = [
    LINE,
    HOLD,
    Shape::Curve(0.5),
    Shape::Curve(-0.5),
    Shape::Curve(1.),
    Shape::Curve(-1.),
    Shape::Smooth(0.4, 0., 1.),
    Shape::Smooth(-0.4, 0., 1.),
    Shape::Smooth(1., 0., 1.),
    Shape::Smooth(0.7, 0.2, 0.65),
];

#[test]
fn every_way_between_points_plays_as_its_formula_on_every_sample() -> Result<()> {
    for shape in SHAPES {
        let mut s = steady(12_000)?;
        let p = pts(&[
            (311, 0.08, shape),
            (5_120, 0.49, shape),
            (5_797, 0.21, shape),
            (11_003, 0.33, HOLD),
        ]);
        let bus = s.routing.add("Bus")?;
        s.tracks[0].lane.routing.output = routing::Output::Bus(bus);
        for owner in [TRACK, Owner::Bus(bus)] {
            let mut s = s.clone();
            store(&mut s, owner, &Param::Volume, p.clone())?;
            let mix = left(&render(&s)?);
            assert_eq!(mix.len(), 12_000);
            for (f, x) in mix.iter().enumerate() {
                let f = f as u64;
                // A held step is crossed in a short straight line.
                let near = |p: &&Point| (p.at..p.at + SOFT).contains(&f);
                if shape == HOLD && p.iter().any(|x| near(&x)) {
                    continue;
                }
                let want = drawn(&p, f);
                let off = (f64::from(*x) - want).abs();
                assert!(off < 2e-6, "{shape:?}, frame {f}: {x} for {want}");
            }
        }
    }
    Ok(())
}
/// Everything that moves in a rich project moves in all the ways there are.
fn shaped() -> Result<Session> {
    let mut s = busy()?;
    for owner in owners(&s) {
        let all: Vec<_> = curves(&s, owner).iter().map(|c| c.param.clone()).collect();
        for (n, param) in all.iter().enumerate() {
            let mut p = points(&s, owner, param).unwrap_or_default();
            for (i, p) in p.iter_mut().enumerate() {
                p.shape = SHAPES[(i + n) % SHAPES.len()];
            }
            store(&mut s, owner, param, p)?;
        }
    }
    Ok(s)
}
#[test]
fn bends_play_live_as_they_are_exported_on_any_number_of_threads() -> Result<()> {
    let s = shaped()?;
    let dir = tempdir()?;
    let path = dir.path().join("shaped.tcs");
    s.save(&path, false)?;
    let s = Session::open(&path)?;
    let mix = render(&s)?;
    assert!(mix.iter().any(|x| x.abs() > 0.05));
    let play = |threads| -> Result<Vec<f32>> {
        let mut g = Graph::new(&s, 0, false)?;
        g.pool = Pool::offline(threads);
        let mut out = [[0.; 2]; BLOCK];
        let mut all = vec![];
        while all.len() < mix.len() {
            let n = g.block(&mut out)?;
            all.extend_from_slice(out[..n].as_flattened());
        }
        Ok(all)
    };
    for threads in [1, 2, 3, 4, 8] {
        assert!(play(threads)? == mix, "{threads} threads");
    }
    assert!(graph_tests::assert_same(&s, 1, LEN as usize, 1)?);
    let (mut p, mut speaker) = Playback::prepare(&s, 0, false, RATE, 0)?;
    let heard = listen(&p, &mut speaker, usize::MAX);
    p.stop()?;
    let limited: Vec<_> = mix.iter().map(|x| x.clamp(-1., 1.)).collect();
    same(heard.as_flattened(), &limited);
    let file = dir.path().join("mix.wav");
    export(&s, &file)?;
    same(&wav(&file)?, &mix);
    // It is not what straight lines between the same points sound like.
    let mut plain = s.clone();
    for owner in owners(&s) {
        let all: Vec<Curve> = curves(&s, owner).iter().cloned().collect();
        for c in all {
            let p = c.points.iter().map(|p| Point { shape: LINE, ..*p });
            store(&mut plain, owner, &c.param, p.collect())?;
        }
    }
    assert!(apart(&render(&plain)?, &mix) > 0.01);
    Ok(())
}
/// Switched off, not read, or moved by hand: the setting is where its knob is,
/// live and in an export, and handing it back brings the curve back.
#[test]
fn what_is_not_read_sounds_as_if_it_had_no_curve() -> Result<()> {
    let mut s = steady(LEN)?;
    s.tracks[0].lane.volume = 0.8;
    let bare = render(&s)?;
    store(
        &mut s,
        TRACK,
        &Param::Volume,
        pts(&[(500, 0.1, S(0.3)), (4_000, 0.45, HOLD)]),
    )?;
    let curved = render(&s)?;
    assert!(curved != bare);
    let ways: [fn(&mut session::lanes::Shelf); 3] = [
        |l| l.off = vec![Param::Volume],
        |l| l.deaf = true,
        |l| l.held = vec![Param::Volume],
    ];
    for way in ways {
        let mut quiet = s.clone();
        quiet.with_shelf(TRACK, way);
        assert!(render(&quiet)? == bare);
        let (mut p, mut speaker) = Playback::prepare(&quiet, 0, false, RATE, 0)?;
        let heard = listen(&p, &mut speaker, usize::MAX);
        p.stop()?;
        assert!(heard.as_flattened() == bare);
        quiet.with_shelf(TRACK, |l| *l = Default::default());
        assert!(render(&quiet)? == curved);
    }
    Ok(())
}

/// 25 tracks, each with 20 curves of 2,000 points over a minute.
pub(super) fn woven(curves: usize, points: u64) -> Result<Session> {
    let mut s = Session {
        master: 0.2,
        ..Session::default()
    };
    for i in 0..25u64 {
        let mut t = sound(48_000 * 12, |n| [noise(n + i * 99), noise(n + i * 7)])?;
        let p = &mut t.lane.sound;
        p.enabled = true;
        for kind in [
            sound::Kind::Eq,
            sound::Kind::Compressor,
            sound::Kind::Lowpass,
        ] {
            p.insert(p.len().checked_sub(1), sound::Module::new(kind))?;
        }
        s.tracks.push(t);
    }
    for i in 0..s.tracks.len() {
        let owner = Owner::Track(i);
        let all: Vec<_> = list(&s, owner)
            .into_iter()
            .filter(|p| *p != Param::Mute && fixed(&s, owner, p).is_none())
            .filter(|p| info(&s, owner, p).is_some_and(|i| i.scale.steps() == 0))
            .filter(|p| !matches!(p, Param::Macro(_)))
            .take(curves)
            .collect();
        assert_eq!(all.len(), curves);
        for (k, p) in all.iter().enumerate() {
            let every = 48_000 * 60 / points;
            let point = |n: u64| {
                let v = 0.45 + 0.1 * ((n * 7 + k as u64) as f32 * 0.37).sin();
                let shape = [LINE, Shape::Curve(0.4), LINE, HOLD][n as usize % 4];
                Point::new(n * every, v, shape)
            };
            store(&mut s, owner, p, (0..points).map(point).collect())?;
        }
    }
    Ok(s)
}
/// Seconds of sound for a second of processor time, and what was heard.
fn speed(s: &Session) -> Result<(f64, u64)> {
    let (mut best, mut mix) = (0f64, None);
    for _ in 0..3 {
        let mut g = Graph::new(s, 0, true)?;
        g.pool = Pool::offline(1);
        let mut out = [[0.; 2]; BLOCK];
        g.block(&mut out)?;
        let (mut frames, mut sum, mut spent) = (0, 0u64, 0.);
        while frames < RATE as usize * 2 {
            let begun = modulated::worked();
            for _ in 0..64 {
                frames += g.block(&mut out)?;
                for x in out.as_flattened() {
                    sum = sum.rotate_left(5) ^ u64::from(x.to_bits());
                }
            }
            spent += modulated::worked() - begun;
        }
        best = best.max(frames as f64 / RATE as f64 / spent);
        assert_eq!(*mix.get_or_insert(sum), sum);
    }
    Ok((best, mix.unwrap_or(0)))
}
/// The 100 curves of `woven(4, points)` with 200 more laid over them.
fn overlaid(points: u64) -> Result<Session> {
    let mut s = woven(4, points)?;
    for i in 0..s.tracks.len() {
        let owner = Owner::Track(i);
        let own: Vec<_> = curves(&s, owner).iter().cloned().collect();
        for c in own {
            for layer in relative::Layer::ALL {
                let mut over = c.points.clone();
                over.iter_mut().for_each(|p| p.value += 0.2);
                store(&mut s, owner, &c.param.kind(Some(layer)), over)?;
            }
        }
    }
    Ok(s)
}
/// `cargo test --release what_many_curves_cost -- --ignored --nocapture`
#[test]
#[ignore = "measures the machine"]
fn what_many_curves_cost() -> Result<()> {
    let crowd = modulated::crowd()?;
    let mut plain = crowd.clone();
    for t in &mut plain.tracks {
        t.lane.modulation = modulation::Modulators::default();
    }
    for (name, s) in [
        ("20 tracks without a curve", plain),
        ("20 tracks with modulators", crowd),
        ("25 tracks without a curve", woven(0, 1)?),
        ("25 tracks, 100 curves of 200 points", woven(4, 200)?),
        ("25 tracks, 300 curves of 200 points", woven(12, 200)?),
        ("25 tracks, 100 curves with 200 over them", overlaid(200)?),
        ("25 tracks, 500 curves of 2,000 points", woven(20, 2000)?),
    ] {
        let (speed, sum) = speed(&s)?;
        println!("{name}: {speed:.2} times real time on one thread, sum {sum:016x}");
    }
    Ok(())
}
