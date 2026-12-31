// SPDX-License-Identifier: GPL-3.0-or-later
//! Automation clips in slots: when they are heard, what they do at their end,
//! how they meet lanes, hands, clips with curves and modulators, and that a
//! print sounds as the performance did.
use super::*;
use crate::audio::{
    automation::{
        self,
        dice::{Pass, Throw},
        Curve, Layer, Owner, Param, Point, Shape, Written,
    },
    modulation::{self, Kind, Modulator},
    pool::Pool,
};
use session::{
    launcher::{Ending, Rail, Sweep},
    tempo::QUARTER,
};

const TRACK: Owner = Owner::Track(0);
const ROW: Rail = Rail::Track(0);
/// Frames of a quarter note at 120 beats.
const BEAT: u64 = 24_000;

fn point(at: u64, value: f32, shape: Shape) -> Point {
    Point::new(at, value, shape)
}
fn curve(param: Param, points: Vec<Point>) -> Curve {
    Curve {
        param,
        label: String::new(),
        points,
    }
}
/// A clip of so many quarters whose curve goes evenly from one value to
/// another.
fn ramp(quarters: u64, param: Param, from: f32, to: f32) -> Sweep {
    let mut s = Sweep::new(quarters);
    let points = vec![
        point(0, from, Shape::Linear),
        point(quarters * QUARTER, to, Shape::Linear),
    ];
    s.curves = vec![curve(param, points)];
    s
}
fn once(mut s: Sweep, end: Ending) -> Sweep {
    s.set_cue(|c| c.looped = false);
    s.end = end;
    s
}
/// A steady signal, which shows the gain itself: a value of its curve is what
/// is heard. The lane stands at 0.5.
fn steady(sweeps: Vec<Option<Sweep>>) -> Result<Session> {
    let mut t = session::create("One".into(), |w| {
        (0..1_200_000).try_for_each(|_| Ok(w.write_sample(0.5)?))
    })?;
    t.lane.volume = 1.;
    let mut s = Session {
        master: 1.,
        tracks: vec![t],
        ..Session::default()
    };
    s.set_launch_quantum(Quantum::Quarter);
    for (j, x) in sweeps.into_iter().enumerate() {
        s.put_sweep(ROW, j, x)?;
    }
    lane(&mut s, vec![point(0, 0.5, Shape::Linear)])?;
    Ok(s)
}
fn lane(s: &mut Session, points: Vec<Point>) -> Result<()> {
    automation::store(s, TRACK, &Param::Gain, points)
}
fn close(a: f32, b: f32, what: impl std::fmt::Display) {
    assert!((a - b).abs() < 2e-4, "{what}: {a} and not {b}");
}
/// What was heard is what the print of it plays.
fn printed(s: &Session, rig: &Rig, end: u64, cycle: bool, written: &[Written]) -> Result<Session> {
    let mut p = s.clone();
    p.capture_written(&rig.events(), end, cycle, written)?;
    let mix: Vec<f32> = render(&p)?.into_iter().step_by(2).collect();
    for (n, (x, y)) in rig.heard[..end as usize].iter().zip(&mix).enumerate() {
        // Hands glide where a print steps softly.
        let by = |w: &Written| {
            let ends = [w.from + w.shift, w.to + w.shift + 1];
            ends.iter().any(|e| (*e..*e + 600).contains(&(n as u64)))
        };
        if !written.iter().any(by) {
            close(*x, *y, format!("printed frame {n}"));
        }
    }
    Ok(p)
}

#[test]
fn an_automation_clip_plays_beside_the_music_on_the_grid_and_loops() -> Result<()> {
    let mut s = steady(vec![Some(ramp(2, Param::Gain, 0.1, 0.4))])?;
    // A loop of a quarter behind a beginning of its own.
    s.edit_sweep(ROW, 0, |x| {
        x.set_cue(|c| (c.loop_start, c.entry) = (QUARTER, QUARTER / 2))
    })?;
    let mut rig = Rig::new(&s, 0, false)?;
    rig.run(1_000)?;
    rig.send(Command::Press(0, 0));
    rig.run(6 * BEAT)?;
    rig.send(Command::Halt(Some(0)));
    rig.run(9 * BEAT)?;
    // The music of the track was never touched.
    assert!(!rig.graph.sources[0].deck.launched());
    let want = |n: u64| match n {
        n if !(BEAT..7 * BEAT).contains(&n) => 0.5,
        n => {
            let age = n - BEAT + BEAT / 2;
            let at = match age < 2 * BEAT {
                true => age,
                false => BEAT + (age - BEAT) % BEAT,
            };
            0.1 + 0.3 * at as f32 / (2 * BEAT) as f32
        }
    };
    let jumps = |n: u64| (n + BEAT / 2) % BEAT < 64 || n % BEAT < 64;
    for n in (0..9 * BEAT).filter(|n| !jumps(*n)) {
        close(rig.at(n), want(n), format!("frame {n}"));
    }
    // No jump is heard as one.
    let most = rig.heard.windows(2).map(|w| (w[0] - w[1]).abs());
    assert!(most.fold(0., f32::max) < 0.01);
    printed(&s, &rig, 9 * BEAT, false, &[])?;
    Ok(())
}

#[test]
fn the_value_at_the_end_is_what_the_clip_chooses() -> Result<()> {
    for end in Ending::ALL {
        for stops in [false, true] {
            let mut s = steady(vec![Some(once(ramp(2, Param::Gain, 0.1, 0.3), end))])?;
            let slope = |at| point(at, 0.5 + at as f32 / 2_400_000., Shape::Linear);
            lane(&mut s, vec![slope(0), slope(480_000)])?;
            let mut rig = Rig::new(&s, 0, false)?;
            rig.send(Command::Press(0, 0));
            rig.run(BEAT + 100)?;
            if stops {
                rig.send(Command::Halt(Some(0)));
            }
            rig.run(6 * BEAT)?;
            rig.send(Command::Return(None));
            rig.run(8 * BEAT)?;
            // It began on the first line, and is over by itself or stopped.
            let over = if stops { 2 * BEAT } else { 3 * BEAT };
            let last = if stops { 0.2 } else { 0.3 };
            let own = |n: u64| 0.5 + n as f32 / 2_400_000.;
            for n in (over + 64..8 * BEAT).filter(|n| !(7 * BEAT..7 * BEAT + 64).contains(n)) {
                let want = match end {
                    _ if n >= 7 * BEAT => own(n),
                    Ending::Keep => last,
                    Ending::Back => own(BEAT - 1),
                    Ending::Lane => own(n),
                };
                close(rig.at(n), want, format!("{end:?} {stops} frame {n}"));
            }
            printed(&s, &rig, 8 * BEAT, false, &[])?;
        }
    }
    Ok(())
}

#[test]
fn clips_that_follow_each_other_go_back_to_the_value_before_the_first() -> Result<()> {
    let back = |a, b| Some(once(ramp(1, Param::Gain, a, b), Ending::Back));
    let mut s = steady(vec![back(0.1, 0.2), back(0.3, 0.4), None])?;
    // The second one comes by itself after the first one.
    s.edit_sweep(ROW, 0, |x| {
        x.set_cue(|c| c.next = Some(session::launcher::After::Next))
    })?;
    // One that leaves the setting alone ends what the one before it did.
    s.put_sweep(ROW, 2, Some(ramp(1, Param::Volume, 0.5, 0.5)))?;
    let mut rig = Rig::new(&s, 0, false)?;
    rig.send(Command::Press(0, 0));
    rig.run(2 * BEAT + 100)?;
    rig.send(Command::Press(0, 2));
    rig.run(5 * BEAT)?;
    let steps: Vec<_> = rig.graph.movers[0].deck.playing().into_iter().collect();
    assert_eq!(steps, [2]);
    close(rig.at(BEAT + BEAT / 2), 0.15, "first");
    close(rig.at(2 * BEAT + BEAT / 2), 0.35, "second");
    close(rig.at(4 * BEAT), 0.5, "as before both");
    printed(&s, &rig, 5 * BEAT, false, &[])?;
    Ok(())
}

#[test]
fn scenes_start_and_stop_it_with_the_music_and_go_on_by_themselves() -> Result<()> {
    let mut s = steady(vec![None, Some(ramp(1, Param::Gain, 0.2, 0.2))])?;
    // Music in the first scene of the track, automation in the second, and on
    // another track the other way round.
    let mut other = s.tracks[0].clone();
    other.lane.sweeps = vec![Some(ramp(1, Param::Gain, 0.3, 0.3))];
    s.tracks.push(other);
    let music = |at| Some(with(clip(at, BEAT), |_| ()));
    s.tracks[0].lane.slots = Some(vec![music(0), None]);
    s.tracks[1].lane.slots = Some(vec![None, music(0)]);
    s.scenes_mut()[0].follow = Some(session::follow::Follow {
        bars: 1,
        then: session::follow::Then::Next,
    });
    let mut rig = Rig::new(&s, 0, false)?;
    rig.send(Command::Launch(None, Some(0)));
    rig.run(3 * BEAT)?;
    let seen = |rig: &Rig| {
        let all = rig.graph.decks().map(|d| d.playing());
        all.collect::<Vec<_>>()
    };
    assert_eq!(seen(&rig), [Some(0), None, None, Some(0)]);
    rig.run(7 * BEAT)?;
    assert_eq!(seen(&rig), [Some(0), Some(1), Some(1), Some(0)]);
    rig.send(Command::Halt(None));
    rig.run(9 * BEAT)?;
    assert_eq!(seen(&rig), [None; 4]);
    assert!(rig.graph.busy());
    rig.send(Command::Return(None));
    rig.run(11 * BEAT)?;
    assert!(!rig.graph.busy());
    printed(&s, &rig, 11 * BEAT, false, &[])?;
    Ok(())
}

#[test]
fn it_comes_before_a_clips_curve_and_a_relative_one_goes_on_beside_it() -> Result<()> {
    let mut s = steady(vec![
        None,
        Some(ramp(1, Param::Gain, 0.2, 0.2)),
        Some(ramp(1, Param::Gain.kind(Some(Layer::Scale)), 0.5, 0.5)),
    ])?;
    let mut c = with(clip(0, 2 * BEAT), |_| ());
    let flat = |param, v| curve(param, vec![point(0, v, Shape::Linear)]);
    c.curves = vec![
        flat(Param::Gain, 0.4),
        flat(Param::Gain.kind(Some(Layer::Add)), 0.55),
    ];
    s.tracks[0].lane.slots = Some(vec![Some(c), None, None]);
    let mut rig = Rig::new(&s, 0, false)?;
    rig.send(Command::Press(0, 0));
    rig.run(2 * BEAT - 1_000)?;
    rig.send(Command::Press(0, 1));
    rig.run(4 * BEAT - 1_000)?;
    rig.send(Command::Press(0, 2));
    rig.run(6 * BEAT - 1_000)?;
    rig.send(Command::Halt(Some(0)));
    rig.run(8 * BEAT)?;
    let at = |k: u64| rig.at(k * BEAT + BEAT / 2);
    close(at(0), 0.5, "lane");
    close(at(1), 0.5, "the clip's 0.4 and a tenth more");
    close(at(2), 0.3, "the automation clip's 0.2 and a tenth more");
    close(at(4), 0.3, "half of the clip's and a tenth more");
    let p = printed(&s, &rig, 6 * BEAT, false, &[])?;
    // The slots are as they were.
    assert_eq!(p.tracks[0].lane.sweeps, s.tracks[0].lane.sweeps);
    assert_eq!(p.tracks[0].lane.slots, s.tracks[0].lane.slots);
    Ok(())
}

#[test]
fn a_hand_comes_first_and_ends_a_value_that_only_stays() -> Result<()> {
    let s = steady(vec![Some(once(ramp(4, Param::Gain, 0.1, 0.3), Ending::Keep))])?;
    let mut rig = Rig::new(&s, 0, false)?;
    let hold = |rig: &mut Rig, v| rig.graph.line(TRACK, &Param::Gain, |l| l.touch(v));
    rig.send(Command::Press(0, 0));
    rig.run(2 * BEAT)?;
    let mut written = vec![];
    let mut press = |rig: &mut Rig, v: f32, to: u64| -> Result<()> {
        let from = rig.heard.len() as u64;
        hold(rig, Some(v));
        rig.run(to)?;
        close(*rig.heard.last().unwrap(), v, "under the hand");
        hold(rig, None);
        let to = rig.heard.len() as u64 - 1;
        let flat = |at| point(at, v, Shape::Linear);
        written.push(Written {
            owner: TRACK,
            param: Param::Gain,
            shift: 0,
            from,
            to,
            trail: vec![flat(from), flat(to)],
            before: vec![],
            curve: vec![],
        });
        Ok(())
    };
    press(&mut rig, 0.8, 3 * BEAT)?;
    // The clip takes over again where it is by now, and stays at its end.
    rig.run(6 * BEAT)?;
    press(&mut rig, 0.7, 7 * BEAT)?;
    rig.run(9 * BEAT)?;
    let own = |n: u64| 0.1 + 0.2 * (n - BEAT) as f32 / (4 * BEAT) as f32;
    close(rig.at(4 * BEAT), own(4 * BEAT), "after the first hand");
    close(rig.at(6 * BEAT - 1), 0.3, "it stays");
    close(rig.at(8 * BEAT), 0.5, "back in the lane");
    // The hand wrote into the lane, as a recording does.
    let mut done = s.clone();
    let mut points = vec![point(0, 0.5, Shape::Linear)];
    for w in &written {
        points.push(point(w.from - 1, 0.5, Shape::Hold));
        points.extend(w.trail.iter().copied());
        points.last_mut().unwrap().shape = Shape::Hold;
        points.push(point(w.to + 1, 0.5, Shape::Linear));
    }
    lane(&mut done, points)?;
    printed(&done, &rig, 9 * BEAT, false, &written)?;
    // A knob that is moved ends it just so.
    let mut s = s;
    automation::remove(&mut s, TRACK, &Param::Gain);
    s.put_sweep(ROW, 0, Some(once(ramp(1, Param::Volume, 0.1, 0.3), Ending::Keep)))?;
    let mut rig = Rig::new(&s, 0, false)?;
    rig.send(Command::Press(0, 0));
    rig.run(3 * BEAT)?;
    close(rig.at(3 * BEAT - 1), 0.3, "the fader stays");
    rig.graph.set_controls(
        0,
        Controls {
            volume: 0.8,
            pan: 0.,
            mute: false,
            solo: false,
        },
    );
    rig.run(4 * BEAT)?;
    close(rig.at(4 * BEAT - 1), 0.4, "where it was moved to");
    Ok(())
}

#[test]
fn modulation_is_added_on_top_of_it() -> Result<()> {
    let mut s = steady(vec![Some(ramp(4, Param::Volume, 0.2, 0.2))])?;
    let m = Modulator::new(Kind::Macro, modulation::Home::Track).with(&[("Value", 1.)]);
    let all = modulation::all_mut(&mut s, TRACK).context("modulators")?;
    let id = all.add(m)?;
    modulation::assign(&mut s, TRACK, id, 0, &Param::Volume, 0.2)?;
    let mut rig = Rig::new(&s, 0, false)?;
    rig.run(BEAT - 1_000)?;
    let before = *rig.heard.last().unwrap();
    rig.send(Command::Press(0, 0));
    rig.run(3 * BEAT)?;
    let after = *rig.heard.last().unwrap();
    // The fader stood at 0.5 of its range, and stands at 0.2 of it now.
    // The signal comes at half of its level through the lane of the gain.
    close(before, 0.7, "fader and modulator");
    close(after, 0.4, "clip and modulator");
    Ok(())
}

/// A track with devices that are late, through a late bus whose own clips move
/// its fader, and a second track that listens.
fn wide() -> Result<Session> {
    let mut s = steady(vec![
        Some(ramp(1, Param::Volume, 0.1, 0.6)),
        Some(once(ramp(3, Param::Gain, 0.7, 0.2), Ending::Back)),
        Some(once(ramp(1, Param::Balance, 0., 1.), Ending::Keep)),
    ])?;
    let id = s.routing.add("Group")?;
    s.tracks[0].lane.routing.output = routing::Output::Bus(id);
    s.put_sweep(Rail::Bus(id), 0, Some(ramp(3, Param::Volume, 0.6, 0.2)))?;
    let mut x = once(ramp(1, Param::Volume, 0.1, 0.4), Ending::Keep);
    x.set_cue(|c| c.quantum = Some(Quantum::Sixteenth));
    s.put_sweep(Rail::Bus(id), 1, Some(x))?;
    let at = s.routing.index(id).context("bus")?;
    for chain in [&mut s.tracks[0].lane.sound, &mut s.routing.buses[at].effects] {
        chain.enabled = true;
        chain.insert(None, sound::Module::new(sound::Kind::Limiter))?;
    }
    let mut other = s.tracks[0].clone();
    other.lane.routing.output = Default::default();
    other.lane.sound.modules.clear();
    s.tracks.push(other);
    Ok(s)
}
#[test]
fn every_number_of_threads_plays_the_same_and_a_print_as_well() -> Result<()> {
    let s = wide()?;
    let play = |threads: usize| -> Result<Rig> {
        let mut rig = Rig::new(&s, 0, false)?;
        rig.graph.pool = Pool::offline(threads);
        rig.send(Command::Launch(None, Some(0)));
        rig.run(3 * BEAT - 5_000)?;
        rig.send(Command::Launch(None, Some(1)));
        rig.run(8 * BEAT - 3_000)?;
        rig.send(Command::Press(0, 2));
        rig.run(10 * BEAT - 3_000)?;
        rig.send(Command::Halt(None));
        rig.run(12 * BEAT)?;
        Ok(rig)
    };
    let one = play(1)?;
    assert!(one.heard.iter().any(|x| x.abs() > 0.1));
    for threads in [2, 3, 4, 8] {
        assert!(play(threads)?.heard == one.heard, "{threads} threads");
    }
    printed(&s, &one, 12 * BEAT, false, &[])?;
    Ok(())
}

#[test]
fn a_print_over_a_loop_has_every_round_of_it() -> Result<()> {
    let mut s = steady(vec![Some(ramp(3, Param::Gain, 0.1, 0.4))])?;
    // The arrangement goes round four quarters, with a lane that rises.
    s.tracks[0].lane.clips[0].len = 4 * BEAT;
    lane(
        &mut s,
        vec![
            point(0, 0.6, Shape::Linear),
            point(4 * BEAT - 1, 0.9, Shape::Linear),
        ],
    )?;
    let mut rig = Rig::new(&s, 0, true)?;
    rig.run(5 * BEAT)?;
    rig.send(Command::Press(0, 0));
    rig.run(12 * BEAT - 100)?;
    rig.send(Command::Return(Some(0)));
    rig.run(16 * BEAT)?;
    printed(&s, &rig, 16 * BEAT, true, &[])?;
    Ok(())
}

#[test]
fn edits_are_heard_at_once_or_from_the_next_round_and_another_graph_goes_on() -> Result<()> {
    let s = steady(vec![Some(ramp(2, Param::Gain, 0.1, 0.3))])?;
    let mut new = s.clone();
    new.put_sweep(ROW, 0, Some(ramp(2, Param::Gain, 0.7, 0.9)))?;
    let old = |n: u64| 0.1 + 0.2 * ((n - BEAT) % (2 * BEAT)) as f32 / (2 * BEAT) as f32;
    for how in ["now", "later", "graph", "same"] {
        let mut rig = Rig::new(&s, 0, false)?;
        rig.send(Command::Press(0, 0));
        rig.run(2 * BEAT)?;
        let at = match how {
            "now" | "later" => {
                let stock = movers::Stock::of(&new, ROW, how == "later");
                rig.send(Command::Sweep(Box::new(stock)));
                if how == "later" { 3 * BEAT } else { 2 * BEAT }
            }
            _ => {
                let next = if how == "same" { &s } else { &new };
                let mut graph = Graph::new(next, 0, false)?;
                let at = rig.graph.cursor.position();
                graph.adopt(&mut rig.graph);
                graph.cursor.seek(at).unwrap();
                graph.adopt_router(&mut rig.graph);
                rig.graph = graph;
                if how == "same" { u64::MAX } else { 2 * BEAT }
            }
        };
        rig.run(6 * BEAT)?;
        for n in (BEAT..6 * BEAT).filter(|n| (n + BEAT) % (2 * BEAT) >= 64) {
            if (at..at.saturating_add(700)).contains(&n) {
                continue;
            }
            let want = old(n) + if n >= at { 0.6 } else { 0. };
            close(rig.at(n), want, format!("{how} frame {n}"));
        }
    }
    // Without its clip the lane is followed.
    let mut rig = Rig::new(&s, 0, false)?;
    rig.send(Command::Press(0, 0));
    rig.run(2 * BEAT)?;
    let mut gone = s.clone();
    gone.put_sweep(ROW, 0, None)?;
    rig.send(Command::Sweep(Box::new(movers::Stock::of(&gone, ROW, false))));
    rig.run(4 * BEAT)?;
    close(rig.at(3 * BEAT), 0.5, "gone");
    Ok(())
}

#[test]
fn toggle_gate_and_again_work_as_for_clips_with_music() -> Result<()> {
    let slot = |mode, v| {
        let mut x = ramp(4, Param::Gain, v, v);
        x.set_cue(|c| c.mode = mode);
        Some(x)
    };
    let mut line = ramp(4, Param::Gain, 0., 0.4);
    line.set_cue(|c| c.quantum = Some(Quantum::Eighth));
    let s = steady(vec![slot(Mode::Toggle, 0.2), slot(Mode::Gate, 0.3), Some(line)])?;
    let row = ROW.number();
    let mut rig = Rig::new(&s, 0, false)?;
    let now = |rig: &Rig| rig.graph.movers[0].deck.playing();
    for (c, want) in [
        (Command::Press(0, 0), Some(0)),
        (Command::Release(0, 0), Some(0)),
        (Command::Press(0, 0), None),
        (Command::Press(0, 1), Some(1)),
        (Command::Release(0, 1), None),
        (Command::Press(row, 2), Some(2)),
    ] {
        rig.send(c);
        let to = rig.heard.len() as u64 + BEAT + 500;
        rig.run(to)?;
        assert_eq!(now(&rig), want);
    }
    rig.events();
    rig.send(Command::Again {
        track: row,
        from: Some(BEAT),
        now: true,
    });
    let from = rig.heard.len() as u64;
    rig.run(from + BEAT)?;
    close(rig.at(from + BEAT / 2), 0.15, "from the second quarter on");
    let e = &rig.events()[0];
    assert_eq!((e.track, e.frame, e.from), (row, from, BEAT));
    Ok(())
}

#[test]
fn launches_of_automation_take_no_memory_on_the_audio_thread() -> Result<()> {
    let s = wide()?;
    let mut rig = Rig::new(&s, 0, false)?;
    rig.send(Command::Launch(None, Some(0)));
    rig.send(Command::Launch(None, Some(0)));
    let mut out = [[0.; 2]; BLOCK];
    rig.graph.block(&mut out)?;
    let before = device_tests::allocated();
    for _ in 0..800 {
        rig.graph.block(&mut out)?;
    }
    assert_eq!(device_tests::allocated() - before, 0);
    assert_eq!(rig.graph.movers[0].deck.playing(), Some(0));
    Ok(())
}

/// Two steps of a quarter each, both with a range.
fn rolled(end: Ending) -> Sweep {
    let mut x = Sweep::new(2);
    let step = |at, value, number| point(at, value, Shape::Hold).ranged(0.2, number);
    x.curves = vec![curve(
        Param::Gain,
        vec![step(0, 0.3, 11), step(QUARTER, 0.7, 12)],
    )];
    x.end = end;
    x
}
#[test]
fn ranges_in_a_slot_are_thrown_anew_with_every_round_and_launch() -> Result<()> {
    let mut s = steady(vec![Some(rolled(Ending::Lane))])?;
    s.play.dice = 5;
    let play = |s: &Session, threads: usize| -> Result<Rig> {
        let mut rig = Rig::new(s, 0, false)?;
        rig.graph.pool = Pool::offline(threads);
        rig.send(Command::Press(0, 0));
        rig.run(8 * BEAT - 1_000)?;
        // The same slot once more, while it plays.
        rig.send(Command::Press(0, 0));
        rig.run(13 * BEAT)?;
        Ok(rig)
    };
    let rig = play(&s, 1)?;
    let points = s.sweep(ROW, 0).unwrap().curves[0].points.clone();
    let want = |s: &Session, k: usize, began: u64, round: u64| {
        let pass = Pass::time(began).and(Pass::turn(round));
        points[k].thrown(Throw {
            seed: s.play.throws(),
            pass,
        })
    };
    let mut all = vec![];
    for (began, rounds) in [(BEAT, 3), (8 * BEAT, 2)] {
        for n in 0..rounds {
            for (k, point) in points.iter().enumerate().take(2) {
                let at = began + (2 * n + k as u64) * BEAT + BEAT / 2;
                let v = rig.at(at);
                close(v, want(&s, k, began, n), format!("launch {began} round {n} step {k}"));
                let (low, high) = point.reach();
                assert!((low - 1e-4..=high + 1e-4).contains(&v), "{v}");
                all.push(v);
            }
        }
    }
    let mut own = all.clone();
    own.sort_by(f32::total_cmp);
    own.dedup_by(|a, b| (*a - *b).abs() < 1e-5);
    assert_eq!(own.len(), all.len(), "each of them lands somewhere else");
    for threads in [2, 3, 4, 8] {
        assert!(play(&s, threads)?.heard == rig.heard, "{threads} threads");
    }
    // The print has every round where it was heard, and goes on having it.
    let p = printed(&s, &rig, 13 * BEAT, false, &[])?;
    let again = reopened(&p)?;
    assert!(render(&again)? == render(&p)?);
    // Other dice for the song while it plays: another graph takes over.
    let mut new = s.clone();
    new.play.dice = 6;
    let mut rig = Rig::new(&s, 0, false)?;
    rig.send(Command::Press(0, 0));
    rig.run(3 * BEAT)?;
    let mut graph = Graph::new(&new, 0, false)?;
    let at = rig.graph.cursor.position();
    graph.adopt(&mut rig.graph);
    graph.cursor.seek(at).unwrap();
    graph.adopt_router(&mut rig.graph);
    rig.graph = graph;
    rig.run(7 * BEAT)?;
    close(rig.at(BEAT + BEAT / 2), want(&s, 0, BEAT, 0), "the old dice");
    close(rig.at(5 * BEAT + BEAT / 2), want(&new, 0, BEAT, 2), "the new dice");
    assert_ne!(want(&s, 0, BEAT, 2), want(&new, 0, BEAT, 2));
    Ok(())
}
/// A project as it is after it was saved and opened.
fn reopened(s: &Session) -> Result<Session> {
    let path = std::env::temp_dir().join(format!("trackcraft-sweeps-{}.tcs", std::process::id()));
    s.save(&path, true)?;
    let back = Session::open(&path);
    std::fs::remove_file(&path)?;
    back
}
#[test]
fn what_stays_after_a_slot_with_ranges_is_what_was_heard_last() -> Result<()> {
    for end in Ending::ALL {
        let s = steady(vec![Some(once(rolled(end), end))])?;
        let mut rig = Rig::new(&s, 0, false)?;
        rig.send(Command::Press(0, 0));
        rig.run(5 * BEAT)?;
        let last = rig.at(3 * BEAT - 1);
        assert!((last - 0.7).abs() > 1e-3, "it was thrown: {last}");
        let want = match end {
            Ending::Keep => last,
            Ending::Back | Ending::Lane => 0.5,
        };
        close(rig.at(4 * BEAT), want, format!("{end:?}"));
        printed(&s, &rig, 5 * BEAT, false, &[])?;
    }
    Ok(())
}
#[test]
fn a_relative_curve_in_a_slot_is_thrown_as_well() -> Result<()> {
    let mut x = rolled(Ending::Lane);
    x.curves[0].param = Param::Gain.kind(Some(Layer::Scale));
    let mut s = steady(vec![Some(x)])?;
    s.play.dice = 9;
    let mut rig = Rig::new(&s, 0, false)?;
    rig.send(Command::Press(0, 0));
    rig.run(6 * BEAT)?;
    let heard: Vec<f32> = [0, 2].map(|n| rig.at((n + 1) * BEAT + BEAT / 2)).into();
    assert!((heard[0] - heard[1]).abs() > 1e-3, "{heard:?}");
    let points = s.sweep(ROW, 0).unwrap().curves[0].points.clone();
    for (n, v) in heard.iter().enumerate() {
        let pass = Pass::time(BEAT).and(Pass::turn(n as u64));
        let seed = s.play.throws();
        close(*v, 0.5 * points[0].thrown(Throw { seed, pass }), format!("round {n}"));
    }
    printed(&s, &rig, 6 * BEAT, false, &[])?;
    Ok(())
}
#[test]
fn no_dice_are_left_where_ranges_are_taken_out() -> Result<()> {
    let s = steady(vec![Some(rolled(Ending::Lane))])?;
    assert!(s.any_range());
    let plain = s.without_ranges().context("nothing was taken out")?;
    assert!(!plain.any_range());
    // Each is where its first round would have it.
    let points = |s: &Session| s.sweep(ROW, 0).unwrap().curves[0].points.clone();
    let first = Throw {
        seed: s.play.throws(),
        pass: Pass::FIRST,
    };
    for (p, old) in points(&plain).iter().zip(points(&s)) {
        assert_eq!(p.value, old.thrown(first));
        assert_ne!(p.value, old.value);
    }
    Ok(())
}
#[test]
fn a_slot_in_the_arrangement_keeps_to_the_rule_of_its_lane() -> Result<()> {
    use session::lanes::rules::Rule;
    for rule in [None, Some(Rule::Follows), Some(Rule::Stays), Some(Rule::Locked)] {
        let mut s = steady(vec![Some(rolled(Ending::Lane))])?;
        s.with_shelf(TRACK, |f| f.set_rule(&Param::Gain, rule));
        s.arrange_sweep(ROW, 0, 0)?;
        let blocks = |s: &Session| {
            let all = s.blocks(TRACK, &Param::Gain);
            all.iter().map(|b| b.at).collect::<Vec<_>>()
        };
        assert_eq!(blocks(&s), [0], "{rule:?}");
        assert!(s.any_range(), "its ranges come along");
        assert_eq!(s.shelf(TRACK).rule(&Param::Gain), rule);
        // The clip above it goes away by a bar.
        let was = s.tracks[0].lane.clips[0].start;
        s.move_clips_along(&[(0, 0)], 4 * BEAT as i64, Some, false)?;
        assert_eq!(s.tracks[0].lane.clips[0].start, was + 4 * BEAT);
        let goes = rule == Some(Rule::Follows) || rule.is_none() && s.strands.follow;
        let want = if goes { 4 * BEAT } else { 0 };
        assert_eq!(blocks(&s), [want], "{rule:?}");
    }
    Ok(())
}
