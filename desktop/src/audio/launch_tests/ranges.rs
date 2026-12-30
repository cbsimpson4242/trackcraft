// SPDX-License-Identifier: GPL-3.0-or-later
//! Random ranges in the curves of launched clips and below them: every launch
//! and every round throws anew, and a print has what was heard.
use super::*;
use crate::audio::automation::{self, Param, Point, Shape};

fn ranged(at: u64, value: f32, shape: Shape, number: u32) -> Point {
    Point::new(at, value, shape).ranged(0.2, number)
}
fn curve(param: Param, from: u64, len: u64, number: u32) -> automation::Curve {
    let shapes = [Shape::Linear, Shape::Hold, Shape::Curve(0.6), Shape::Linear];
    let points = (0..4).map(|k| {
        let at = from + len * k / 4;
        ranged(at, 0.3, shapes[k as usize], number + k as u32)
    });
    automation::Curve {
        param,
        label: String::new(),
        points: points.collect(),
    }
}

#[test]
fn launched_ranges_throw_anew_and_print_as_they_were_heard() -> Result<()> {
    for region in [None, Some((30_000, 77_777))] {
        let mut t = session::create("One".into(), |w| {
            (0..800_000).try_for_each(|_| Ok(w.write_sample(0.5)?))
        })?;
        t.lane.volume = 1.;
        t.lane.clips[0].len = 100_000;
        t.lane.slots = Some(
            (0..4u64)
                .map(|k| {
                    let (from, len) = (100_000 + k * 50_000, 40_000 + k * 1_111);
                    let mut c = with(clip(from, len), |c| c.legato = k == 2);
                    if k != 1 {
                        c.curves = vec![curve(Param::Gain, from, len, 10 * k as u32)];
                    }
                    Some(c)
                })
                .collect(),
        );
        t.lane.curves = vec![curve(Param::Gain, 0, 100_000, 500)];
        let mut s = Session {
            master: 1.,
            tracks: vec![t],
            ..Session::default()
        };
        s.play.seed = 8;
        s.cycle = region;
        s.set_launch_quantum(Quantum::Off);
        let mut rig = Rig::new(&s, 0, true)?;
        for (at, c) in [
            (150_000, Command::Press(0, 0)),
            (260_000, Command::Press(0, 2)),
            (400_000, Command::Halt(None)),
            (420_000, Command::Press(0, 1)),
            (500_000, Command::Return(None)),
            (640_000, Command::Press(0, 3)),
            (650_000, Command::Press(0, 0)),
        ] {
            rig.run(at)?;
            rig.send(c);
        }
        rig.run(700_000)?;
        let events = rig.events();
        // The first clip went round twice, and was launched twice.
        let first: Vec<u64> = events.iter().map(|e| e.frame).collect();
        let level = |at: u64| rig.at(at + 12_000);
        let all = [level(first[0]), level(first[0] + 40_000), level(first[6])];
        assert!(all[0] != all[1] && all[1] != all[2] && all[0] != all[2], "{all:?}");
        let mut printed = s.clone();
        printed.capture_laps(&events, 700_000, true)?;
        let mix: Vec<f32> = render(&printed)?.into_iter().step_by(2).collect();
        let (from, to) = s.cycle_range();
        let mut worst = (0f32, 0);
        for (n, x) in rig.heard[..700_000].iter().enumerate() {
            // Playback jumps where the loop starts over, a print crosses over.
            let past = (n as u64).checked_sub(to).map(|k| k % (to - from));
            if past.is_some_and(|k| k < 200) {
                continue;
            }
            let gap = (x - mix[n]).abs();
            if gap > worst.0 {
                worst = (gap, n);
            }
        }
        assert!(worst.0 < 2e-3, "{region:?}: {worst:?}");
    }
    Ok(())
}

/// Every note of the stage moves in level and pitch, and nobody knows how far.
fn thrown_stage() -> Result<Session> {
    use session::expression::{Curves, Lane, LIFE};
    let mut s = notes::full_stage()?;
    for t in &mut s.tracks {
        let mut seq = t.lane.sequence.clone().context("no notes")?;
        for n in &mut seq.notes {
            let level = vec![((0, 900), 700), ((LIFE / 3, 1500), 0), ((LIFE, 700), 400)];
            let pitch = vec![((0, 0), 300)];
            n.expression.curves = Curves::default()
                .with_ranges(Lane::Gain, level)
                .with_ranges(Lane::Pitch, pitch);
        }
        t.lane.sequence = Some(seq);
    }
    Ok(s)
}

#[test]
fn ranges_of_notes_throw_anew_in_every_round_lap_and_launch() -> Result<()> {
    let mut s = thrown_stage()?;
    // Nothing but ranges tells one play of the last track from another.
    s.tracks.drain(..2);
    s.play.groove = Default::default();
    let bar = notes::FULL as usize;
    // The arrangement is four bars long and goes round.
    let mut rig = Rig::new(&s, 0, true)?;
    rig.run(17 * notes::FULL)?;
    rig.send(Command::Press(0, 0));
    rig.run(22 * notes::FULL)?;
    rig.send(Command::Press(0, 0));
    rig.run(25 * notes::FULL)?;
    let (one, two) = (17 * bar, 22 * bar);
    let second = 2 * bar;
    let starts = [0, second, 2 * second, one, one + second, two];
    let plays = starts.map(|k| rig.heard[k + 1_000..k + 20_000].to_vec());
    for (i, a) in plays.iter().enumerate() {
        for (j, b) in plays[..i].iter().enumerate() {
            let gap = a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0., f32::max);
            assert!(gap > 1e-3, "the same from {} and {}", starts[i], starts[j]);
        }
    }
    notes::assert_prints(&s, &rig, 25 * notes::FULL, true, "rounds")?;
    // The same dice for whoever renders, and others with another seed.
    let mix = render(&s)?;
    assert!(render(&s)? == mix);
    let mut other = s.clone();
    other.play.seed ^= 1;
    assert!(render(&other)? != mix);
    // Whoever begins in the middle of a note hears it as it was.
    for start in [30_000, 96_000, 150_016] {
        let mut seek = Rig::new(&s, start, false)?;
        seek.run(start + 20_000)?;
        for (n, x) in seek.heard.iter().take(20_000).enumerate() {
            let y = mix.get((start as usize + n) * 2).copied().unwrap_or(0.);
            assert!((x - y).abs() < 2e-5, "from {start}, {n}: {x} {y}");
        }
    }
    Ok(())
}

#[test]
fn a_captured_performance_keeps_the_throws_of_its_notes() -> Result<()> {
    let s = thrown_stage()?;
    for cycle in [false, true] {
        for q in [Quantum::Off, Quantum::Sixteenth] {
            let mut s = s.clone();
            s.set_launch_quantum(q);
            let mut rig = Rig::new(&s, 0, cycle)?;
            for (at, c) in [
                (3_000, Command::Launch(None, Some(0))),
                (110_000, Command::Press(0, 1)),
                (170_000, Command::Press(1, 2)),
                (290_000, Command::Press(0, 3)),
                (300_000, Command::Press(1, 1)),
                (420_000, Command::Halt(Some(1))),
                (500_000, Command::Press(1, 4)),
                (620_000, Command::Return(Some(0))),
                (640_000, Command::Press(2, 2)),
                (700_000, Command::Press(0, 4)),
                (800_000, Command::Press(0, 4)),
                (900_000, Command::Return(None)),
            ] {
                rig.run(at)?;
                rig.send(c);
            }
            rig.run(1_100_000)?;
            let end = 1_100_000.min(rig.heard.len() as u64);
            let printed = notes::assert_prints(&s, &rig, end, cycle, &format!("{cycle} {q:?}"))?;
            let dir = tempdir()?;
            let path = dir.path().join("printed.tcs");
            printed.save(&path, false)?;
            assert_eq!(Session::open(&path)?.tracks[0].lane, printed.tracks[0].lane);
        }
    }
    Ok(())
}

#[test]
fn launched_clips_lean_on_the_groove_where_the_song_is_and_print_so() -> Result<()> {
    use automation::{lilt::Beat, Owner};
    for ranges in [false, true] {
        for cycle in [false, true] {
            let mut s = notes::full_stage()?;
            for (k, b) in Beat::ALL.into_iter().enumerate() {
                let k = k as u64;
                let points = (0..12).map(|n| {
                    let v = ((n * 37 + k * 23) % 100) as f32 / 100.;
                    let shape = [Shape::Hold, Shape::Linear][n as usize % 2];
                    let p = Point::new(n * 41_000 + k * 7_000, v, shape);
                    match ranges {
                        true => p.ranged(0.2, (n * 9 + k) as u32),
                        false => p,
                    }
                });
                automation::store(&mut s, Owner::PROJECT, &Param::Groove(b), points.collect())?;
            }
            let mut rig = Rig::new(&s, 0, cycle)?;
            for (at, c) in [
                (3_000, Command::Launch(None, Some(0))),
                (170_000, Command::Press(1, 2)),
                (290_000, Command::Press(0, 3)),
                (420_000, Command::Halt(Some(1))),
                (500_000, Command::Press(1, 4)),
                (620_000, Command::Return(Some(0))),
                (700_000, Command::Return(None)),
            ] {
                rig.run(at)?;
                rig.send(c);
            }
            rig.run(900_000)?;
            let end = 900_000.min(rig.heard.len() as u64);
            notes::assert_prints(&s, &rig, end, cycle, &format!("{cycle} {ranges}"))?;
        }
    }
    Ok(())
}
