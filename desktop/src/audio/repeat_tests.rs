// SPDX-License-Identifier: GPL-3.0-or-later
//! Clips of notes and of events that repeat, with curves of their own that
//! repeat with them, over the lanes of their tracks: one song for everybody who
//! renders it, plays it or takes over from another playback.
use super::{
    automation::{self, Owner, Point, Shape},
    clip_tests, event_tests,
    graph_tests::assert_same,
    simulated::Output,
    tests::render,
    *,
};
use session::{
    clips::Looping,
    events::{sample::busy, Op, LEAD},
    takes::Place,
};
use std::time::{Duration, Instant};

/// Without optimization there is only time for a few of them.
const SLOW: bool = cfg!(debug_assertions);

/// Below `n`, never the same way twice.
fn dice(state: &mut u64, n: u64) -> u64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    (*state >> 16) % n.max(1)
}
/// Gives every clip curves of its own and every track lanes. Tells how many of
/// the clips repeat.
fn bend(s: &mut Session, seed: u64) -> Result<usize> {
    let d = &mut (seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let ways = [
        Shape::Linear,
        Shape::Hold,
        Shape::Curve(0.6),
        Shape::Smooth(0.5, 0., 1.),
        Shape::Curve(-0.3),
    ];
    let mut line = |from: u64, to: u64| -> Vec<Point> {
        let step = ((to - from) / 5).max(1);
        let one = |at: u64| {
            let v = 0.2 + dice(d, 60) as f32 / 100.;
            Point::new(at, v, ways[dice(d, 5) as usize])
        };
        (from..to).step_by(step as usize).map(one).collect()
    };
    let mut again = 0;
    for i in 0..s.tracks.len() {
        for p in [automation::Param::Volume, automation::Param::Pan] {
            let points = line(0, 400_000);
            automation::store(s, Owner::Track(i), &p, points)?;
        }
        for k in 0..s.tracks[i].lane.clips.len() {
            let owner = Owner::Clip(i, k);
            let c = s.tracks[i].lane.clips[k].clone();
            let window = s.tracks[i].lane.cycle(&c).window(&c);
            let (from, to) = (window[0].from, window[0].last + 1);
            let all = automation::list(s, owner);
            if to - from < 100 || all.is_empty() {
                continue;
            }
            for p in all.iter().take(2) {
                automation::store(s, owner, p, line(from, to))?;
            }
            again += usize::from(s.tracks[i].lane.cycle(&c).repeats());
        }
    }
    s.check_whole()?;
    Ok(again)
}
/// Songs with clips of notes, and with clips of events.
fn songs() -> Result<Vec<Session>> {
    let (mut all, mut again) = (vec![], 0);
    let count = if SLOW { 1 } else { 8 };
    for seed in 0..count {
        let none = &mut [0; clip_tests::EDITS as usize];
        all.push(clip_tests::made(61 + seed, 30, none)?);
        all.push(event_tests::made(61 + seed, 8)?.0);
    }
    all.push(busy()?);
    for (s, seed) in all.iter_mut().zip(1..) {
        // The curves of volume are higher than these songs have it.
        s.master *= 0.1;
        again += bend(s, seed)?;
    }
    assert!(again > count as usize, "only {again} clips repeat");
    Ok(all)
}

#[test]
fn repeating_curves_are_the_same_on_any_number_of_threads() -> Result<()> {
    let mut heard = 0;
    let songs = songs()?;
    for (s, seed) in songs.iter().zip(1..) {
        let frames = if SLOW { 9_000 } else { 90_000 };
        heard += usize::from(assert_same(s, seed, frames, 1)?);
    }
    assert!(heard > songs.len() / 2);
    Ok(())
}

#[test]
fn repeating_curves_are_the_same_live_exported_and_saved() -> Result<()> {
    let dir = tempfile::tempdir()?;
    for (seed, s) in songs()?.iter().enumerate() {
        let path = |n: usize| dir.path().join(format!("{seed}-{n}.wav"));
        let mut files = vec![];
        for threads in [1, 2, 3, 4, 8] {
            pool::FORCED.set(threads);
            let all = mastering::Options::default();
            let made = mastering::render(s, &path(threads), all, &mastering::Progress::default());
            pool::FORCED.set(0);
            made?;
            files.push(std::fs::read(path(threads))?);
        }
        assert!(files.iter().all(|f| *f == files[0]), "song {seed}");
        let file = hound::WavReader::open(path(1))?.into_samples::<f32>();
        let file: Vec<f32> = file.collect::<Result<_, _>>()?;
        let loud = file.iter().fold(0f32, |m, x| m.max(x.abs()));
        assert!((1e-3..1.).contains(&loud), "song {seed}: {loud}");
        for threads in [1, 8] {
            pool::FORCED.set(threads);
            let (mut p, mut out) = Playback::simulated_mix(s, 0, false)?;
            let mut live: Vec<f32> = vec![];
            while live.len() < file.len() {
                out.waits(500);
                live.extend(out.frames(500).as_flattened());
            }
            pool::FORCED.set(0);
            p.stop()?;
            let apart = file.iter().zip(&live).position(|(a, b)| a != b);
            assert_eq!(apart, None, "song {seed}, {threads} threads");
        }
        let (a, b) = (
            dir.path().join(format!("{seed}-a.tcs")),
            dir.path().join(format!("{seed}-b.tcs")),
        );
        s.save(&a, false)?;
        let back = Session::open(&a)?;
        back.save(&b, false)?;
        assert!(std::fs::read(&a)? == std::fs::read(&b)?, "song {seed}");
        assert!(render(&back)? == render(s)?, "song {seed}");
    }
    Ok(())
}

/// Calls the device `count` times from call `from` on.
fn calls(out: &mut Output, base: Instant, from: usize, count: usize) -> Vec<f32> {
    let at = |k: usize| base + Duration::from_secs_f64(k as f64 * 512. / RATE as f64);
    (from..from + count)
        .flat_map(|k| out.play(512, at(k)))
        .collect()
}
/// Whoever takes over begins in the middle of loops, of events and of their
/// curves, and nobody hears it.
#[test]
fn a_playback_that_takes_over_goes_on_inside_of_loops_and_events() -> Result<()> {
    let mut s = busy()?;
    // Beside it, two events that go round all the time.
    let none = session::stretch::Progress::default();
    let c = &mut s.tracks[1].lane.clips[0];
    (c.start, c.offset, c.len) = (0, 7_000, 30_000);
    let cut = Op::Split(vec![LEAD + 18_000], None);
    s.edit_events(1, Place::Clip(0), &[0], &cut, &none)?;
    s.edit_events(1, Place::Clip(0), &[1], &Op::Pan(-0.6), &none)?;
    s.loop_clips(&[(1, 0)], Looping::Shown)?;
    s.resize_clips(&[(1, 0)], false, 330_000)?;
    bend(&mut s, 5)?;
    assert!(s.tracks[1].lane.clips[0].len > 300_000);
    let base = Instant::now() + Duration::from_secs(60);
    let (_p, mut out) = Playback::simulated(&s, 0, false, RATE)?;
    let plain = calls(&mut out, base, 0, 900);
    for turn in [20_001u64, 76_543, 160_000, 260_500] {
        let (mut a, mut out) = Playback::simulated(&s, 0, false, RATE)?;
        let first = turn as usize / 512 - 8;
        let mut got = calls(&mut out, base, 0, first);
        let b = a.hand_over(&s, turn, false, None, Default::default(), turn as f64)?;
        let mut b = b.context("no device")?;
        got.extend(calls(&mut out, base, first, 300));
        assert_eq!(b.faded(), 1);
        let apart = got.iter().zip(&plain).map(|(a, b)| (a - b).abs());
        let (at, most) = apart
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .context("nothing")?;
        assert!(most < 2e-5, "{most} apart at {at}, over at {turn}");
    }
    Ok(())
}
