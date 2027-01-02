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

// ---------------------------------------- notes, stretched audio, automation

/// A tempo that slides from 120 to 90 over sixteen quarters from the eighth on.
fn slide(s: &mut Session) -> Result<()> {
    let point = |quarter: u64, bpm: u32, ramp: bool| session::tempo::Point {
        at: quarter * session::tempo::QUARTER,
        bpm: bpm.into(),
        ramp,
    };
    let four = session::tempo::Meter {
        at: 0,
        over: 4,
        under: 4,
    };
    let points = [point(0, 120, false), point(8, 120, true), point(24, 90, false)];
    s.set_tempo_map(&points, &[four])
}
/// The frame of a quarter of the song.
fn quarter(s: &Session, n: u64) -> u64 {
    session::tempo::frame(&s.sections(), n as f64)
}

#[test]
fn in_step_keeps_to_the_beat_while_the_tempo_slides() -> Result<()> {
    let start = |c: &mut Cue| c.start = Some(Start::Step);
    let mut s = session(120, 2_000_000, 100_000, vec![slot(2 * BEAT, start)])?;
    slide(&mut s)?;
    s.set_launch_quantum(Quantum::Quarter);
    for asked in [1, 5, 13, 26] {
        let mut rig = Rig::new(&s, 0, false)?;
        rig.run(quarter(&s, asked) + 3_000)?;
        rig.send(Command::Press(0, 0));
        rig.run(quarter(&s, 34))?;
        let at = rig.steps()[0].2;
        assert!(at.abs_diff(quarter(&s, asked + 1)) <= 1, "{asked}: {at}");
        // Whenever its round begins in the song, it begins as well.
        for round in asked / 2 + 1..16 {
            let at = quarter(&s, 2 * round) + BLEND + 8;
            let k = BLEND + 8;
            let near = (k - 4..=k + 4).any(|n| rig.at(at) == mark(n));
            assert!(near, "asked {asked}, quarter {}: {}", 2 * round, rig.at(at));
        }
    }
    Ok(())
}

/// Two performances of a song are the same from a frame on: one launched with
/// the song, one on a later bar.
fn later_is_the_same(s: &Session, settle: u64, bound: f32, what: &str) -> Result<()> {
    let mut whole = Rig::new(s, 0, false)?;
    whole.graph.open_with(Some((Some(0), 0)), &whole.tx.clone());
    whole.run(9 * notes::FULL)?;
    assert!(whole.heard.iter().any(|x| x.abs() > 0.01), "{what} is silent");
    for asked in [1_000, 3 * notes::FULL + 30_000] {
        let mut rig = Rig::new(s, 0, false)?;
        rig.run(asked)?;
        rig.send(Command::Press(0, 0));
        rig.run(9 * notes::FULL)?;
        let at = rig.steps()[0].2;
        for n in at + settle..9 * notes::FULL {
            let (x, y) = (rig.at(n), whole.at(n));
            assert!((x - y).abs() <= bound, "{what} from {at}, frame {n}: {x} {y}");
        }
    }
    Ok(())
}

#[test]
fn notes_and_stretched_audio_come_in_step_as_well() -> Result<()> {
    // Three quarters of notes, so a bar never begins where the clip does.
    let mut seq = session::Sequence::new(120, 1);
    seq.notes = vec![notes::note(0, 48, 100), notes::note(480, 60, 100), notes::note(960, 67, 100)];
    let keys = slot(3 * BEAT, |c| c.start = Some(Start::Step));
    let mut s = notes::stage(vec![(seq, vec![keys])], 10)?;
    s.tracks[0].lane.clips.iter_mut().for_each(|c| c.silent = true);
    s.set_launch_quantum(Quantum::Quarter);
    // A note that had begun before is not struck again.
    later_is_the_same(&s, BEAT, 1e-5, "notes")?;

    for mode in [session::stretch::Mode::Stretch, session::stretch::Mode::Slice, session::stretch::Mode::Raw] {
        let mut s = session(120, 20 * BEAT, 4 * BEAT, vec![])?;
        let mut own = s.tracks[0].lane.clips[0].clone();
        (own.offset, own.len) = (20 * BEAT, 4 * BEAT);
        let song = std::mem::replace(&mut s.tracks[0].lane.clips, vec![own]);
        s.elastic(0, 0, session::elastic::Edit::Mode(mode))?;
        s.elastic(0, 0, session::elastic::Edit::Length(3 * BEAT))?;
        let mut c = s.tracks[0].lane.clips[0].clone();
        c.set_cue(|c| c.start = Some(Start::Step));
        s.tracks[0].lane.clips = song;
        s.tracks[0].lane.slots = Some(vec![Some(c)]);
        s.set_launch_quantum(Quantum::Quarter);
        later_is_the_same(&s, BLEND, 0., &format!("{mode:?}"))?;
    }
    Ok(())
}

/// Six bars of the signal one half, whose gain a slot of automation moves.
fn swept(start: Start) -> Result<Session> {
    use crate::audio::automation::{Curve, Param, Point, Shape};
    use session::{launcher::{Rail, Sweep}, tempo::QUARTER};
    let mut t = track(1_200_000, |_| 0.5)?;
    t.lane.volume = 1.;
    let mut s = Session {
        master: 1.,
        tracks: vec![t],
        ..Session::default()
    };
    s.set_launch_quantum(Quantum::Quarter);
    let mut x = Sweep::new(3);
    let point = |at, v, number| Point::new(at, v, Shape::Linear).ranged(0.1, number);
    x.curves = vec![Curve {
        param: Param::Gain,
        label: String::new(),
        points: vec![point(0, 0.2, 5), point(QUARTER, 0.7, 6), point(3 * QUARTER, 0.3, 7)],
    }];
    x.set_cue(|c| c.start = Some(start));
    s.put_sweep(Rail::Track(0), 0, Some(x))?;
    Ok(s)
}
#[test]
fn automation_comes_in_step_with_the_dice_of_its_round() -> Result<()> {
    let s = swept(Start::Step)?;
    later_is_the_same(&s, 2_000, 2e-6, "automation")?;
    // The print has it where it was heard, dice and all.
    let mut rig = Rig::new(&s, 0, false)?;
    rig.run(2 * BEAT + 100)?;
    rig.send(Command::Press(0, 0));
    rig.run(13 * BEAT)?;
    let mut p = s.clone();
    p.capture_laps(&rig.events(), 13 * BEAT, false)?;
    let mix: Vec<f32> = render(&p)?.into_iter().step_by(2).collect();
    for (n, x) in rig.heard[..13 * BEAT as usize].iter().enumerate() {
        assert!((x - mix[n]).abs() < 2e-4, "frame {n}: {x} {}", mix[n]);
    }
    Ok(())
}

/// The track after an edit, as the editor sends it to what plays.
fn edited(new: &Session, old: &Session, later: bool) -> Result<Command> {
    let mut bank = performance::Bank::new(0, Some(&old.tracks[0]), &new.tracks[0], new)?;
    if later {
        bank.wait();
    }
    Ok(Command::Bank(Box::new(bank)))
}
#[test]
fn an_edit_for_the_next_round_leaves_the_clip_in_step_and_in_hand() -> Result<()> {
    let old = two(|c| (c.start, c.release) = (Some(Start::Step), Some(Release::Stop)))?;
    let mut new = old.clone();
    new.edit_slot(0, 0, |c| c.offset += 30_000)?;
    for how in ["later", "now", "graph"] {
        let mut rig = Rig::new(&old, 0, false)?;
        // One beat behind its own beginning, so it starts in the middle.
        rig.run(2 * BEAT + 100)?;
        rig.send(Command::Press(0, 0));
        rig.run(7 * BEAT + 100)?;
        let round = 8 * BEAT;
        let heard = match how {
            "graph" => {
                let mut graph = Graph::new(&new, 0, false)?;
                let at = rig.graph.cursor.position();
                graph.adopt(&mut rig.graph);
                graph.cursor.seek(at).unwrap();
                graph.adopt_router(&mut rig.graph);
                rig.graph = graph;
                7 * BEAT
            }
            _ => {
                rig.send(edited(&new, &old, how == "later")?);
                if how == "later" { round } else { 7 * BEAT }
            }
        };
        rig.run(11 * BEAT + 100)?;
        rig.send(Command::Release(0, 0));
        rig.run(14 * BEAT)?;
        for n in 3 * BEAT + BLEND..12 * BEAT {
            if (heard..heard + 1_500).contains(&n) {
                continue;
            }
            let from = if n < heard { 0 } else { 30_000 };
            assert_eq!(rig.at(n), mark(from + n % (2 * BEAT)), "{how} frame {n}");
        }
        // The hand that held it before the edit lets go of it.
        assert_eq!(rig.at(12 * BEAT + BLEND), 0., "{how}");
        assert_eq!(rig.steps().last(), Some(&(None, true, 12 * BEAT)), "{how}");
    }
    Ok(())
}

/// The actions in a block from a launch of the second way and from letting go:
/// they stay between the empty slots, and their dice go by the seed alone.
#[test]
fn every_action_of_a_block_keeps_to_it_and_to_the_seed() -> Result<()> {
    let block = 2..6;
    let song = |after: After, seed: u64| -> Result<Session> {
        let mut slots = vec![slot(BEAT, |_| ()), None];
        for _ in block.clone() {
            slots.push(slot(BEAT, |c| {
                (c.next, c.plays) = (Some(after), 1);
                c.other.quantum = Some(Quantum::Off);
                c.other.release = Some(Release::Next);
            }));
        }
        slots.extend([None, slot(BEAT, |_| ())]);
        let mut s = session(120, 4_000_000, 100_000, slots)?;
        s.launcher.seed = seed;
        s.set_launch_quantum(Quantum::Quarter);
        Ok(s)
    };
    let play = |after, seed, threads, late: u64| -> Result<Vec<Option<usize>>> {
        let mut rig = Rig::new(&song(after, seed)?, 0, false)?;
        rig.graph.seed(seed);
        rig.graph.pool = Pool::offline(threads);
        // What was done before, and when, are no part of the dice.
        rig.run(late * BEAT + 700)?;
        rig.send(Command::Other(0, 3));
        rig.run(late * BEAT + 1_400)?;
        rig.send(Command::Release(0, 3));
        rig.run((late + 30) * BEAT)?;
        Ok(rig.steps().iter().map(|e| e.0).collect())
    };
    for (after, want) in [
        (After::Next, vec![3, 4, 5]),
        (After::Previous, vec![3, 2]),
        (After::First, vec![3, 2, 2, 2]),
        (After::Last, vec![3, 5, 5, 5]),
        (After::RoundRobin, vec![3, 4, 5, 2, 3, 4]),
    ] {
        let got = play(after, 1, 1, 0)?;
        let got: Vec<usize> = got.iter().map_while(|x| *x).collect();
        let n = want.len().min(got.len());
        assert_eq!(got[..n], want[..n], "{after:?}");
        assert!(got.iter().all(|j| block.contains(j)), "{after:?} {got:?}");
    }
    for after in [After::Random, After::Other] {
        let one = play(after, 7, 1, 0)?;
        assert!(one.len() > 20, "{after:?} {one:?}");
        assert!(one.iter().flatten().all(|j| block.contains(j)), "{after:?} {one:?}");
        for j in block.clone() {
            assert!(one.contains(&Some(j)), "{after:?} never plays {j}");
        }
        for threads in [1, 2, 3, 4, 8] {
            assert_eq!(play(after, 7, threads, 0)?, one, "{after:?} {threads}");
        }
        assert_ne!(play(after, 8, 1, 0)?, one, "{after:?}");
        if after == After::Other {
            assert!(one.windows(2).all(|w| w[0] != w[1]), "{one:?}");
        }
    }
    Ok(())
}

/// Put both ways of every slot of a song to chance.
fn at_random(s: &mut Session, any: &mut impl FnMut(u64) -> u64) {
    let mut one = |c: &mut Cue| {
        c.start = (any(3) > 0).then(|| Start::ALL[any(4) as usize]);
        c.release = (any(3) > 0).then(|| Release::ALL[any(4) as usize]);
        c.other = Hand {
            quantum: (any(2) == 0).then(|| Quantum::ALL[any(6) as usize]),
            start: (any(3) > 0).then(|| Start::ALL[any(4) as usize]),
            release: (any(3) > 0).then(|| Release::ALL[any(4) as usize]),
        };
        if any(5) == 0 {
            c.mode = Mode::ALL[any(3) as usize];
        }
    };
    for t in &mut s.tracks {
        t.lane.slots.iter_mut().flatten().flatten().for_each(|c| c.set_cue(&mut one));
        for x in t.lane.sweeps.iter_mut().flatten() {
            x.set_cue(&mut one);
        }
    }
}
#[test]
fn any_performance_by_hand_prints_what_was_heard_on_every_number_of_threads() -> Result<()> {
    let quick = cfg!(debug_assertions);
    for seed in 0..if quick { 8 } else { 40u64 } {
        let mut n = 0;
        let mut any = |most: u64| {
            n += 1;
            session::notefx::hash(seed + 91_000, n) % most
        };
        let mut s = notes::full_stage()?;
        at_random(&mut s, &mut any);
        match seed % 4 {
            1 => s.timing(Marker {
                frame: 150_001,
                bpm: 97.into(),
                meter: 3,
            })?,
            2 => slide(&mut s)?,
            _ => {}
        }
        let cycle = any(2) == 1;
        s.set_launch_quantum(Quantum::ALL[any(6) as usize]);
        let (mut all, mut at) = (vec![], 0);
        for _ in 0..16 {
            at += any(80_000);
            let (i, j) = (any(3) as usize, any(5) as usize);
            let how = any(12);
            let c = move || match how {
                0 => Command::Halt(Some(i)),
                1 => Command::Return(Some(i)),
                2 => Command::Launch(None, Some(j)),
                3 => Command::Second(None, j),
                4..=7 => Command::Press(i, j),
                _ => Command::Other(i, j),
            };
            all.push((at, Box::new(c) as Box<dyn Fn() -> Command>));
            if how > 3 {
                let gone = at + any(90_000);
                all.push((gone, Box::new(move || Command::Release(i, j))));
            }
        }
        all.sort_by_key(|x| x.0);
        let play = |threads: usize| -> Result<Rig> {
            let mut rig = Rig::new(&s, 0, cycle)?;
            rig.graph.pool = Pool::offline(threads);
            for (at, c) in &all {
                rig.run(*at)?;
                rig.send(c());
            }
            rig.run(at + 200_000)?;
            Ok(rig)
        };
        let one = play(1)?;
        let what = format!("seed {seed}, cycle {cycle}");
        for threads in if quick { vec![4] } else { vec![2, 3, 4, 8] } {
            let other = play(threads)?;
            assert!(other.heard == one.heard, "{what}, {threads} threads");
        }
        let end = one.heard.len() as u64 - 700;
        notes::assert_prints_within(&s, &one, end, cycle, &what, (BLEND, 2e-5))?;
    }
    Ok(())
}

/// The same for slots of automation, which have all of it as well.
#[test]
fn any_automation_by_hand_prints_what_was_heard() -> Result<()> {
    use session::launcher::Rail;
    for seed in 0..if cfg!(debug_assertions) { 6 } else { 30u64 } {
        let mut n = 0;
        let mut any = |most: u64| {
            n += 1;
            session::notefx::hash(seed + 92_000, n) % most
        };
        let mut s = swept(Start::Beginning)?;
        for j in 1..4 {
            let mut x = s.sweep(Rail::Track(0), 0).context("a clip")?.clone();
            for p in &mut x.curves[0].points {
                p.value = 0.2 + any(6) as f32 * 0.1;
            }
            x.set_cue(|c| (c.next, c.plays) = (Some(After::Previous), 2));
            s.put_sweep(Rail::Track(0), j, Some(x))?;
        }
        at_random(&mut s, &mut any);
        if seed % 2 == 1 {
            slide(&mut s)?;
        }
        let mut all = vec![];
        let mut at = 0;
        for _ in 0..8 {
            at += any(70_000);
            let (j, second) = (any(4) as usize, any(2) == 1);
            all.push((at, j, Some(second)));
            all.push((at + any(60_000), j, None));
        }
        all.sort_by_key(|x| x.0);
        let play = |threads: usize| -> Result<Rig> {
            let mut rig = Rig::new(&s, 0, false)?;
            rig.graph.pool = Pool::offline(threads);
            for (at, j, second) in &all {
                rig.run(*at)?;
                rig.send(match second {
                    Some(true) => Command::Other(0, *j),
                    Some(false) => Command::Press(0, *j),
                    None => Command::Release(0, *j),
                });
            }
            rig.run(at + 150_000)?;
            Ok(rig)
        };
        let one = play(1)?;
        assert!(one.events().iter().any(|e| e.slot.is_some()), "seed {seed}");
        let other = play(3)?;
        assert!(other.heard == one.heard, "seed {seed}");
        let end = one.heard.len() as u64 - 700;
        let mut p = s.clone();
        let all = other.events();
        p.capture_laps(&all, end, false)?;
        let mix: Vec<f32> = render(&p)?.into_iter().step_by(2).collect();
        // Where a clip gives over to another by less than `automation::STEP`, a
        // hand steps and a print glides for `SOFT` frames. The gain goes to two
        // and the signal is one half, so that is what is heard.
        const STEP: f32 = 1. / 256.;
        use crate::audio::automation::SOFT;
        for (n, x) in one.heard[..end as usize].iter().enumerate() {
            let turns = |e: &Launch| (e.frame..e.frame + SOFT).contains(&(n as u64));
            let bound = if all.iter().any(turns) { STEP } else { 2e-4 };
            assert!((x - mix[n]).abs() < bound, "seed {seed} frame {n}: {x} {}", mix[n]);
        }
    }
    Ok(())
}

#[test]
fn both_ways_and_letting_go_take_no_memory_on_the_audio_thread() -> Result<()> {
    let mut s = two(|c| {
        (c.start, c.release) = (Some(Start::Stopped), Some(Release::Next));
        (c.next, c.plays) = (Some(After::Next), 9);
        c.other.start = Some(Start::Step);
        c.other.release = Some(Release::Back);
    })?;
    slide(&mut s)?;
    let mut rig = Rig::new(&s, 0, false)?;
    let mut out = [[0.; 2]; BLOCK];
    for c in [Command::Press(0, 0), Command::Release(0, 0), Command::Other(0, 0)] {
        rig.send(c);
    }
    (0..200).try_for_each(|_| rig.graph.block(&mut out).map(|_| ()))?;
    let all = [
        Command::Release(0, 0),
        Command::Other(0, 0),
        Command::Release(0, 0),
        Command::Press(0, 0),
        Command::Release(0, 0),
    ];
    for c in all {
        rig.send(c);
        let before = device_tests::allocated();
        for _ in 0..1_500 {
            rig.graph.block(&mut out)?;
        }
        assert_eq!(device_tests::allocated() - before, 0);
    }
    Ok(())
}

/// A clip that plays in step is where it should be. Launched again it plays on,
/// with the notes that are down, live and in the arrangement alike.
#[test]
fn a_clip_in_step_that_is_launched_again_plays_on() -> Result<()> {
    let mut s = notes::full_stage()?;
    for t in &mut s.tracks {
        t.lane.slots.iter_mut().flatten().flatten().for_each(|c| {
            c.set_cue(|c| (c.start, c.quantum) = (Some(Start::Step), Some(Quantum::Off)))
        });
    }
    let play = |again: &[u64]| -> Result<Rig> {
        let mut rig = Rig::new(&s, 0, false)?;
        rig.run(72_000)?;
        (0..3).for_each(|i| rig.send(Command::Press(i, 2)));
        for at in again {
            rig.run(*at)?;
            (0..3).for_each(|i| rig.send(Command::Press(i, 2)));
        }
        rig.run(400_000)?;
        Ok(rig)
    };
    let once = play(&[])?;
    for again in [vec![120_000], vec![150_001], vec![100_000, 222_222, 300_000]] {
        let rig = play(&again)?;
        let what = format!("again at {again:?}");
        let end = rig.heard.len() as u64 - 700;
        notes::assert_prints_within(&s, &rig, end, false, &what, (BLEND, 2e-5))?;
        // A clip without an instrument crosses over to itself, which is heard
        // for no longer than that takes. Nothing else changes.
        let all = rig.heard.iter().zip(&once.heard).enumerate();
        let other = all.filter(|(_, (a, b))| (*a - *b).abs() > 2e-5);
        for (n, (a, b)) in other {
            let near = |at: &u64| (*at..at + 2 * BLOCK as u64 + BLEND).contains(&(n as u64));
            assert!(again.iter().any(near), "{what}, frame {n}: {a} {b}");
        }
    }
    Ok(())
}
