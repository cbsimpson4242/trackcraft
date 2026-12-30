// SPDX-License-Identifier: GPL-3.0-or-later
//! Automation clips as they are heard, on every frame.
use super::*;
use crate::{
    audio::pool::Pool,
    session::{
        autoclips::{Place as At, Side},
        tempo::{self, Bpm, Meter},
    },
};

pub(super) const WHOLE: u64 = 1_200;

pub(super) fn over(layer: Option<Layer>) -> Param {
    Param::Volume.kind(layer)
}
fn at(param: Param, at: u64) -> At {
    At {
        owner: TRACK,
        param,
        at,
    }
}
fn heard(s: &Session) -> Result<Vec<f32>> {
    Ok(left(&render(s)?))
}
/// A block from frame 600 on that goes from one value to another within
/// `WHOLE`, and again and again until 5,400.
pub(super) fn looped(s: &mut Session, param: &Param, (a, b): (f32, f32)) -> Result<()> {
    let line = pts(&[(600, a, LINE), (600 + WHOLE - 1, b, LINE)]);
    let mut under = points(s, TRACK, param);
    store(s, TRACK, param, line)?;
    s.make_block(TRACK, param, (600, 600 + WHOLE))?;
    s.edit_blocks(TRACK, param, |h, g| {
        h.under = under.take().unwrap_or_default();
        h.cycle(600, &g.map)?;
        h.trim(600, Side::Right, 600 + 4 * WHOLE, &g.map)?;
        Ok(())
    })
}
pub(super) fn round(f: u64, (a, b): (f32, f32)) -> Option<f32> {
    let inside = (600..600 + 4 * WHOLE).contains(&f);
    let t = ((f.max(600) - 600) % WHOLE) as f32 / (WHOLE - 1) as f32;
    inside.then_some(a + (b - a) * t)
}

#[test]
fn looped_blocks_of_every_kind_have_their_value_on_every_frame() -> Result<()> {
    let base = pts(&[(0, 0.2, LINE), (5_999, 0.5, LINE)]);
    for which in 1..8 {
        let [own, more, less] = [1, 2, 4].map(|bit| which & bit != 0);
        let mut s = steady(LEN)?;
        store(&mut s, TRACK, &Param::Volume, base.clone())?;
        if own {
            looped(&mut s, &over(None), (0.3, 0.6))?;
        }
        if more {
            looped(&mut s, &over(Some(Layer::Add)), (0.5, 0.65))?;
        }
        if less {
            looped(&mut s, &over(Some(Layer::Scale)), (1., 0.4))?;
        }
        let want = |f: u64| {
            let free = value(&base, f).unwrap();
            let v = round(f, (0.3, 0.6)).filter(|_| own).unwrap_or(free);
            let by = round(f, (1., 0.4)).filter(|_| less).unwrap_or(1.);
            let up = round(f, (0.5, 0.65)).filter(|_| more).unwrap_or(0.5);
            (v * by + 2. * up - 1.).clamp(0., 1.)
        };
        // A jump, as from round to round, is crossed as any other is.
        let jump = |f: u64| {
            let since = f.checked_sub(600).filter(|x| *x < 5 * WHOLE);
            since.is_some_and(|x| x % WHOLE < SOFT)
        };
        for (f, y) in heard(&s)?.into_iter().enumerate() {
            let f = f as u64;
            if jump(f) {
                continue;
            }
            let want = want(f);
            assert!((y - want).abs() < 3e-4, "{which} at {f}: {y} for {want}");
        }
        // As exported, so live and on any number of threads.
        let mix = render(&s)?;
        for threads in [1, 2, 3, 4, 8] {
            let mut g = Graph::new(&s, 0, false)?;
            g.pool = Pool::offline(threads);
            let mut out = [[0.; 2]; BLOCK];
            let mut all = vec![];
            while all.len() < mix.len() {
                let n = g.block(&mut out)?;
                all.extend_from_slice(out[..n].as_flattened());
            }
            assert!(all == mix, "{threads} threads");
        }
        let (mut p, mut speaker) = Playback::prepare(&s, 0, false, RATE, 0)?;
        let live = listen(&p, &mut speaker, usize::MAX);
        p.stop()?;
        same(live.as_flattened(), &mix);
    }
    Ok(())
}
/// Where the tempo moves, each round begins on its beat.
#[test]
fn a_looped_block_keeps_to_the_beats_of_a_ramp() -> Result<()> {
    let mut s = steady(48_000)?;
    store(&mut s, TRACK, &Param::Volume, pts(&[(0, 0.6, LINE)]))?;
    let more = over(Some(Layer::Add));
    let line = pts(&[
        (0, 0.5, LINE),
        (5_999, 0.7, Shape::Hold),
        (6_000, 0.5, LINE),
    ]);
    store(&mut s, TRACK, &more, line)?;
    s.make_block(TRACK, &more, (0, 6_000))?;
    s.edit_blocks(TRACK, &more, |h, g| {
        h.cycle(0, &g.map)?;
        h.trim(0, Side::Right, 36_000, &g.map).map(drop)
    })?;
    let point = |at, bpm, ramp| tempo::Point {
        at,
        bpm: Bpm::whole(bpm),
        ramp,
    };
    let four = Meter {
        at: 0,
        over: 4,
        under: 4,
    };
    s.retime(
        &[
            point(0, 90, true),
            point(3 * tempo::QUARTER / 2, 180, false),
        ],
        &[four],
    )?;
    let map = s.sections();
    let edges: Vec<u64> = (0..=6)
        .map(|k| tempo::frame(&map, f64::from(k) / 4.))
        .collect();
    assert!(edges[1] - edges[0] > edges[6] - edges[5] + 1_000);
    let out = heard(&s)?;
    for w in edges.windows(2) {
        for f in [w[0] + SOFT, (w[0] + w[1]) / 2, w[1] - 1] {
            let up = 0.4 * (f - w[0]) as f32 / (w[1] - 1 - w[0]) as f32;
            let y = out[f as usize];
            assert!((y - 0.6 - up).abs() < 1e-3, "{f}: {y} for {}", 0.6 + up);
        }
    }
    assert!((out[(edges[6] + SOFT) as usize] - 0.6).abs() < 1e-3);
    Ok(())
}
#[test]
fn conversions_and_links_do_not_change_a_sample() -> Result<()> {
    let mut s = busy()?;
    let mut lanes = vec![];
    for owner in owners(&s) {
        for c in curves(&s, owner).iter() {
            let own = !c.points.is_empty() && !matches!(owner, Owner::Clip(..));
            if own && c.param != Param::Tempo && fixed(&s, owner, &c.param).is_none() {
                lanes.push((owner, c.param.clone()));
            }
        }
    }
    assert!(lanes.len() > 60, "{}", lanes.len());
    let before = render(&s)?;
    for (k, (owner, p)) in lanes.iter().enumerate() {
        let from = 100 * (k as u64 % 9);
        s.make_block(*owner, p, (from, 4_000))?;
        let place = At {
            owner: *owner,
            param: p.clone(),
            at: from,
        };
        s.split_block(&place, 1_333)?;
    }
    assert!(render(&s)? == before, "made and split");
    for (k, (owner, p)) in lanes.iter().enumerate() {
        match k % 2 {
            0 => drop(s.dissolve(*owner, p, |_| true)?),
            _ => {
                let all: Vec<u64> = s.blocks(*owner, p).iter().map(|b| b.at).collect();
                s.join_blocks(*owner, p, &all)?;
            }
        }
    }
    assert!(render(&s)? == before, "joined and dissolved");
    // As the project is saved, too.
    let dir = tempdir()?;
    let path = dir.path().join("blocks.tcs");
    s.save(&path, false)?;
    assert!(render(&Session::open(&path)?)? == before, "opened again");
    Ok(())
}
#[test]
fn a_change_in_a_linked_block_is_heard_in_all() -> Result<()> {
    let mut s = steady(LEN)?;
    store(&mut s, TRACK, &Param::Volume, pts(&[(0, 0.4, LINE)]))?;
    s.make_block(TRACK, &Param::Volume, (0, 1_000))?;
    let first = at(Param::Volume, 0);
    s.place_blocks(&[first], Some(true), |_| Some(at(Param::Volume, 3_000)))?;
    let line = pts(&[
        (0, 0.4, LINE),
        (3_000, 0.9, LINE),
        (3_999, 0.7, LINE),
        (4_000, 0.4, LINE),
    ]);
    store(&mut s, TRACK, &Param::Volume, line)?;
    let out = heard(&s)?;
    for f in 0..1_000 {
        assert!((out[f] - out[f + 3_000]).abs() < 1e-3, "{f}");
    }
    assert!((out[500] - 0.8).abs() < 2e-3 && (out[5_000] - 0.4).abs() < 1e-3);
    Ok(())
}
