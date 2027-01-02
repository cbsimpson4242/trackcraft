// SPDX-License-Identifier: GPL-3.0-or-later
//! The two ways to launch, what letting go does, where a clip starts, and how
//! one stays in step with the song: each against the frame where it must be.
use super::*;
use crate::audio::pool::Pool;
use session::launcher::{manner::LEAST, Hand, Release, Start};

const BEAT: u64 = 24_000;

fn slot(len: u64, change: impl FnOnce(&mut Cue)) -> Option<Clip> {
    Some(with(clip(0, len), change))
}
/// Two slots behind a silent song, the second with audio of its own.
fn two(change: impl FnOnce(&mut Cue)) -> Result<Session> {
    let second = Some(clip(40_000, 2 * BEAT));
    let mut s = session(120, 4_000_000, 100_000, vec![slot(2 * BEAT, change), second])?;
    s.set_launch_quantum(Quantum::Quarter);
    Ok(s)
}
/// That a clip of `len` frames is heard from its frame `from` on, once the
/// hand-over at `at` is done.
fn sounds(rig: &Rig, at: u64, from: u64, len: u64, n: u64, what: &str) {
    for k in BLEND..n {
        assert_eq!(rig.at(at + k), mark((from + k) % len), "{what} +{k}");
    }
}

#[test]
fn the_second_way_has_a_grid_and_a_start_of_its_own() -> Result<()> {
    let s = two(|_| {})?;
    let mut rig = Rig::new(&s, 0, false)?;
    rig.run(1_000)?;
    // The program's own second way is at once, beside the grid of the first.
    rig.send(Command::Other(0, 0));
    assert_eq!(rig.steps(), [(Some(0), false, 1_024)]);
    rig.send(Command::Press(0, 0));
    assert_eq!(rig.steps(), [(Some(0), false, BEAT)]);
    // What the project says, and above it what the clip says.
    let mut s = s;
    s.launcher.other.quantum = Some(Quantum::Half);
    for (own, want) in [(None, 2 * BEAT), (Some(Quantum::Bar), 4 * BEAT)] {
        let all = s.tracks[0].lane.slots.as_mut().unwrap();
        all[0].as_mut().unwrap().set_cue(|c| c.other.quantum = own);
        for c in [Command::Other(0, 0), Command::Second(Some(0), 0), Command::Second(None, 0)] {
            let mut rig = Rig::new(&s, 0, false)?;
            rig.run(1_000)?;
            rig.send(c);
            let all = rig.events();
            assert_eq!((all[0].frame, all[0].second), (want, true));
            rig.run(want + 3_000)?;
            sounds(&rig, want, 0, 2 * BEAT, 3_000, "second");
        }
    }
    // A running graph hears of new habits.
    let mut rig = Rig::new(&two(|_| {})?, 0, false)?;
    rig.send(Command::Habits(s.launcher.habits()));
    rig.send(Command::Other(0, 0));
    assert_eq!(rig.steps(), [(Some(0), false, 2 * BEAT)]);
    Ok(())
}

#[test]
fn letting_go_does_what_the_clip_has_in_store() -> Result<()> {
    for second in [false, true] {
        for release in Release::ALL {
            let s = two(|c| {
                c.next = Some(After::Next);
                c.plays = 50;
                let hand = Hand {
                    quantum: Some(Quantum::Quarter),
                    start: None,
                    release: Some(release),
                };
                match second {
                    false => c.release = hand.release,
                    true => c.other = hand,
                }
            })?;
            let what = format!("{release:?} {second}");
            let press = |j| match second {
                false => Command::Press(0, j),
                true => Command::Other(0, j),
            };
            let mut rig = Rig::new(&s, 0, false)?;
            // The second slot plays before, so there is something to go back to.
            rig.send(Command::Press(0, 1));
            rig.run(2 * BEAT + 1_000)?;
            rig.send(press(0));
            rig.run(4 * BEAT + 9_000)?;
            rig.send(Command::Release(0, 0));
            rig.run(5 * BEAT + 9_000)?;
            let mut want = vec![(Some(1), false, BEAT), (Some(0), false, 3 * BEAT)];
            want.extend(match release {
                Release::Nothing => None,
                Release::Stop => Some((None, true, 5 * BEAT)),
                Release::Back | Release::Next => Some((Some(1), false, 5 * BEAT)),
            });
            assert_eq!(rig.steps(), want, "{what}");
            for k in BLEND..5_000 {
                let want = match release {
                    Release::Nothing => mark(k),
                    Release::Stop => 0.,
                    _ => mark(40_000 + k),
                };
                assert_eq!(rig.at(5 * BEAT + k), want, "{what} +{k}");
            }
        }
    }
    Ok(())
}

#[test]
fn a_short_press_is_heard_for_the_least_time() -> Result<()> {
    for release in [Release::Stop, Release::Back] {
        for (q, early) in [(Quantum::Off, false), (Quantum::Quarter, false), (Quantum::Quarter, true)] {
            let s = two(|c| (c.quantum, c.release) = (Some(q), Some(release)))?;
            let mut rig = Rig::new(&s, 0, false)?;
            rig.run(1_024)?;
            rig.send(Command::Press(0, 0));
            let begin = if q == Quantum::Off { 1_024 } else { BEAT };
            // Let go before it began, or a moment after.
            if !early {
                rig.run(begin + 300)?;
            }
            rig.send(Command::Release(0, 0));
            let end = if q == Quantum::Off { begin + LEAST } else { 2 * BEAT };
            rig.run(end + 3_000)?;
            let back = (None, release == Release::Stop, end);
            let what = format!("{release:?} {q:?} {early}");
            assert_eq!(rig.steps(), [(Some(0), false, begin), back], "{what}");
            sounds(&rig, begin, 0, 2 * BEAT, end - begin, &what);
            assert!((end + BLEND..end + 3_000).all(|n| rig.at(n) == 0.), "{what}");
        }
    }
    Ok(())
}

#[test]
fn something_else_that_waits_takes_the_place_of_letting_go() -> Result<()> {
    let s = two(|c| c.release = Some(Release::Stop))?;
    let mut rig = Rig::new(&s, 0, false)?;
    rig.send(Command::Press(0, 0));
    rig.run(BEAT + 9_000)?;
    rig.send(Command::Press(0, 1));
    rig.send(Command::Release(0, 0));
    rig.run(4 * BEAT)?;
    assert_eq!(rig.steps(), [(Some(0), false, BEAT), (Some(1), false, 2 * BEAT)]);
    // Without a next action there is none to go on to.
    let s = two(|c| c.release = Some(Release::Next))?;
    let mut s = s;
    s.tracks[0].lane.follow = 0;
    let mut rig = Rig::new(&s, 0, false)?;
    rig.send(Command::Press(0, 0));
    rig.run(BEAT + 9_000)?;
    rig.send(Command::Release(0, 0));
    rig.run(4 * BEAT)?;
    assert_eq!(rig.steps(), [(Some(0), false, BEAT)]);
    Ok(())
}

#[test]
fn a_clip_goes_on_where_it_stopped() -> Result<()> {
    let s = two(|c| c.start = Some(Start::Stopped))?;
    let mut rig = Rig::new(&s, 0, false)?;
    for (at, c) in [
        (0, Command::Press(0, 0)),
        (3 * BEAT + 500, Command::Press(0, 1)),
        (6 * BEAT + 500, Command::Press(0, 0)),
    ] {
        rig.run(at)?;
        rig.send(c);
    }
    rig.run(9 * BEAT)?;
    // Three beats of two: it stopped in the middle.
    let want = [(Some(0), false, BEAT), (Some(1), false, 4 * BEAT), (Some(0), false, 7 * BEAT)];
    assert_eq!(rig.steps(), want);
    sounds(&rig, 7 * BEAT, BEAT, 2 * BEAT, 30_000, "stopped");
    Ok(())
}

#[test]
fn in_step_is_where_the_clip_would_have_been_at_every_tempo() -> Result<()> {
    for bpm in [90, 120, 127, 143] {
        let beat = 2_880_000. / bpm as f64;
        let len = (3. * beat).round() as u64;
        let start = |c: &mut Cue| c.start = Some(Start::Step);
        let s = session(bpm, 2_000_000, 100_000, vec![slot(len, start)])?;
        // One that was launched with the song, against one launched later.
        let mut whole = Rig::new(&s, 0, false)?;
        whole.graph.open_with(Some((Some(0), 0)), &whole.tx.clone());
        whole.run(900_000)?;
        for (q, at) in [(Quantum::Off, 200_123), (Quantum::Quarter, 300_000), (Quantum::Bar, 9_000)] {
            let mut s = s.clone();
            s.set_launch_quantum(q);
            let mut rig = Rig::new(&s, 0, false)?;
            rig.run(at)?;
            rig.send(Command::Press(0, 0));
            rig.run(900_000)?;
            let all = rig.steps();
            assert_eq!(all.len(), 1, "{bpm} {q:?}: it is never set right");
            let from = all[0].2;
            for n in from + BLEND..900_000 {
                assert_eq!(rig.at(n), whole.at(n), "{bpm} {q:?} frame {n}");
            }
        }
        // And from another place in the song.
        let mut rig = Rig::new(&s, 400_000, false)?;
        rig.graph.open_with(Some((Some(0), 0)), &rig.tx.clone());
        rig.run(600_000)?;
        for n in 400_000 + BLEND..600_000 {
            assert_eq!(rig.at(n), whole.at(n), "{bpm} opened at {n}");
        }
    }
    Ok(())
}

#[test]
fn in_step_starts_over_with_the_loop_of_the_song() -> Result<()> {
    let mut s = session(120, 9 * BEAT, 100_000, vec![slot(2 * BEAT, |c| {
        c.start = Some(Start::Step)
    })])?;
    // Five beats, which two do not go into.
    s.cycle = Some((4 * BEAT, 9 * BEAT));
    s.set_launch_quantum(Quantum::Quarter);
    let mut rig = Rig::new(&s, 0, true)?;
    rig.run(5 * BEAT + 100)?;
    rig.send(Command::Press(0, 0));
    rig.run(20 * BEAT)?;
    for round in 0..2 {
        // The beat of the loop, and where the clip is then.
        for beat in 0..5u64 {
            let at = (4 + 5 * round + beat) * BEAT;
            if at < 6 * BEAT {
                continue;
            }
            let from = beat % 2 * BEAT;
            sounds(&rig, at, from, 2 * BEAT, BEAT, &format!("round {round} beat {beat}"));
        }
    }
    Ok(())
}

#[test]
fn threads_play_it_alike_and_the_print_is_what_was_heard() -> Result<()> {
    let mut s = two(|c| {
        (c.start, c.release) = (Some(Start::Step), Some(Release::Back));
        c.other.start = Some(Start::Stopped);
        c.other.release = Some(Release::Stop);
    })?;
    s.tracks.push(s.tracks[0].clone());
    s.timing(Marker {
        frame: 5 * BEAT,
        bpm: 97.into(),
        meter: 4,
    })?;
    let play = |threads: usize| -> Result<Rig> {
        let mut rig = Rig::new(&s, 0, false)?;
        rig.graph.pool = Pool::offline(threads);
        for (at, c) in [
            (500, Command::Press(0, 0)),
            (30_000, Command::Other(1, 0)),
            (60_000, Command::Release(1, 0)),
            (90_000, Command::Press(1, 1)),
            (160_000, Command::Release(0, 0)),
            (200_000, Command::Other(1, 0)),
            (300_000, Command::Press(0, 0)),
        ] {
            rig.run(at)?;
            rig.send(c);
        }
        rig.run(700_000)?;
        Ok(rig)
    };
    let one = play(1)?;
    let events = one.events();
    for threads in [2, 3, 4, 8] {
        let other = play(threads)?;
        assert!(other.heard == one.heard, "{threads} threads");
        assert_eq!(other.events(), events, "{threads} threads");
    }
    let end = 690_000;
    let mut p = s.clone();
    p.capture_laps(&events, end, false)?;
    let mix: Vec<f32> = render(&p)?.into_iter().step_by(2).collect();
    for n in 0..end as usize {
        let (x, y) = (one.heard[n], mix.get(n).copied().unwrap_or(0.));
        assert!((x - y).abs() < 1e-6, "frame {n}: {x} {y}");
    }
    Ok(())
}
