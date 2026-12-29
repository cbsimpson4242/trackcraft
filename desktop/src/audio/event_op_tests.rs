// SPDX-License-Identifier: GPL-3.0-or-later
//! Events with operators in the engine: on any number of threads, live and
//! exported, in the launcher and captured from there.
use super::{
    event_tests::{made, pieces, timed},
    graph_tests::assert_same,
    launch_tests::Rig,
    performance::Command,
    tests::render,
    *,
};
use session::{
    clips::Looping,
    events::{sample::busy, Op, LEAD},
    launcher::Quantum,
    notefx::{Occurrence, Operators},
    stretch::Progress,
    takes::Place,
    Clip,
};

const SLOW: bool = cfg!(debug_assertions);

/// Operators of every sort, one after the other.
fn some(n: usize) -> Operators {
    let o = Operators::default();
    match n % 9 {
        0 => Operators { chance: 50, ..o },
        1 => Operators { repeats: 4, curve: 30, ramp: -50, ..o },
        2 => Operators { occurrence: Occurrence::Previous, ..o },
        3 => Operators { cycles: 3, mask: 0b101, ..o },
        4 => Operators { rate: 60, ramp: 40, chance: 70, ..o },
        5 => Operators { occurrence: Occurrence::NotFirst, repeats: 2, ..o },
        6 => Operators { occurrence: Occurrence::Fill, ..o },
        7 => Operators { occurrence: Occurrence::NotPrevious, chance: 80, ..o },
        _ => o,
    }
}
/// Gives all events of all clips and slots operators. Tells how many took them.
fn spread(s: &mut Session, from: usize) -> usize {
    let (mut n, mut done) = (from, 0);
    for i in 0..s.tracks.len() {
        let l = &s.tracks[i].lane;
        let mut places: Vec<Place> = (0..l.clips.len()).map(Place::Clip).collect();
        let slots = l.slots.as_ref().map_or(0, Vec::len);
        places.extend((0..slots).map(Place::Slot));
        for p in places {
            let l = &s.tracks[i].lane;
            let c = match p {
                Place::Clip(j) => l.clips.get(j),
                Place::Slot(j) => l.slot(j),
            };
            let count = c.and_then(Clip::events).map_or(1, <[Clip]>::len);
            for k in 0..count {
                n += 1;
                let op = Op::Act(some(n));
                done += usize::from(s.edit_events(i, p, &[k], &op, &Progress::default()).is_ok());
            }
        }
    }
    s.play.fill = 2;
    done
}

#[test]
fn operators_sound_the_same_on_any_number_of_threads() -> Result<()> {
    let mut s = busy()?;
    assert!(spread(&mut s, 0) > 10);
    let frames = if SLOW { 30_000 } else { 700_000 };
    assert!(assert_same(&s, 3, frames, 1)?);
    let mut heard = 0;
    for seed in 61..=if SLOW { 62 } else { 80 } {
        let (mut s, _) = made(seed, if SLOW { 10 } else { 30 })?;
        spread(&mut s, seed as usize);
        s.check_whole()?;
        s.tracks[1].lane.routing.cue = true;
        let frames = if SLOW { 12_000 } else { 120_000 };
        heard += usize::from(assert_same(&s, seed, frames, 1)?);
    }
    assert!(heard > 0);
    Ok(())
}

#[test]
fn operators_sound_the_same_live_and_exported() -> Result<()> {
    let dir = tempfile::tempdir()?;
    for seed in 90..if SLOW { 92 } else { 100 } {
        let mut s = match seed {
            90 => busy()?,
            _ => made(seed, if SLOW { 10 } else { 30 })?.0,
        };
        spread(&mut s, seed as usize);
        let mut files = vec![];
        for threads in [1, 2, 3, 4, 8] {
            let path = dir.path().join(format!("{seed}-{threads}.wav"));
            pool::FORCED.set(threads);
            let all = mastering::Options::default();
            let made = mastering::render(&s, &path, all, &mastering::Progress::default());
            pool::FORCED.set(0);
            made?;
            files.push(std::fs::read(path)?);
        }
        assert!(files.iter().all(|f| *f == files[0]), "seed {seed}");
        let path = dir.path().join(format!("{seed}-1.wav"));
        let file = hound::WavReader::open(path)?.into_samples::<f32>();
        let file: Vec<f32> = file.collect::<Result<_, _>>()?;
        assert!(file.iter().any(|x| x.abs() > 1e-3));
        for threads in [1, 3, 8] {
            pool::FORCED.set(threads);
            let (mut p, mut out) = Playback::simulated_mix(&s, 0, false)?;
            let mut live: Vec<f32> = vec![];
            while live.len() < file.len() {
                out.waits(500);
                live.extend(out.frames(500).as_flattened());
            }
            pool::FORCED.set(0);
            p.stop()?;
            let apart = file.iter().zip(&live).position(|(a, b)| a != b);
            assert_eq!(apart, None, "seed {seed}, {threads} threads");
        }
        let path = dir.path().join(format!("{seed}.tcs"));
        s.save(&path, false)?;
        assert!(render(&Session::open(&path)?)? == render(&s)?, "seed {seed}");
    }
    Ok(())
}

/// A song that starts anywhere has the events that it has there anyway.
#[test]
fn playing_from_the_middle_has_the_same_events() -> Result<()> {
    let mut s = busy()?;
    s.tracks.truncate(1);
    spread(&mut s, 0);
    let all = render(&s)?;
    for start in [30_000, 52_345, 145_678, 430_001, 460_000] {
        let mut graph = Graph::new(&s, start, false)?;
        let mut out = [[0.; 2]; BLOCK];
        let mut heard: Vec<f32> = vec![];
        while graph.block(&mut out)? == BLOCK {
            heard.extend(out.as_flattened());
        }
        let want = &all[start as usize * 2..];
        // Smoothed settings settle in the first blocks.
        let apart = |i: &usize| (heard[*i] - want[*i]).abs() > 1e-6;
        let far = (8_000..heard.len().min(want.len())).find(apart);
        assert_eq!(far, None, "from {start}");
    }
    Ok(())
}

/// Length of an event in the slots.
const LEN: u64 = 3_000;
/// A silent arrangement and a slot with eight events, as loud as a bit each.
fn grid(bpm: u32) -> Result<Session> {
    let mut t = session::create("Grid".into(), |w| {
        for i in 0..8 * LEN {
            let x = (1 << (i / LEN)) as f32 / 256.;
            w.write_sample(x)?;
            w.write_sample(x)?;
        }
        Ok(())
    })?;
    t.lane.volume = 1.;
    let slot = t.lane.for_slot(&t.lane.clips[0]);
    t.lane.clips = vec![Clip::blank()];
    let mut s = Session {
        tracks: vec![t],
        master: 1.,
        bpm: bpm.into(),
        ..Session::default()
    };
    s.play.seed = 5;
    s.play.fill = 4;
    s.set_launch_quantum(Quantum::Off);
    s.put_slot(0, 0, Some(slot))?;
    let cuts = (1..8).map(|k| LEAD + k * LEN).collect();
    act(&mut s, 0, Op::Split(cuts, None))?;
    Ok(s)
}
fn act(s: &mut Session, k: usize, op: Op) -> Result<()> {
    s.edit_events(0, Place::Slot(0), &[k], &op, &Progress::default())?;
    Ok(())
}
/// What of it is heard in so many rounds from a frame on.
fn bits(heard: &[f32], from: u64, rounds: u64) -> Vec<u8> {
    let round = |r: u64| {
        (0..8).fold(0, |bits, k| {
            let x = heard[(from + (r * 8 + k) * LEN + LEN / 2) as usize] * 256.;
            let on = (x - (1 << k) as f32).abs() < 1e-3;
            assert!(on || x == 0., "round {r}, event {k}: {x}");
            bits | u8::from(on) << k
        })
    };
    (0..rounds).map(round).collect()
}

#[test]
fn a_launched_loop_counts_its_passes_from_its_launch() -> Result<()> {
    use Occurrence::*;
    // Bars of 96,000 frames: four rounds.
    let mut s = grid(120)?;
    let o = Operators::default();
    let all = [
        o,
        Operators { occurrence: First, ..o },
        Operators { occurrence: NotFirst, ..o },
        Operators { cycles: 4, mask: 0b0110, ..o },
        Operators { occurrence: Previous, ..o },
        Operators { occurrence: NotPrevious, ..o },
        Operators { occurrence: Fill, ..o },
        Operators { occurrence: NotFill, chance: 50, ..o },
    ];
    for (k, o) in all.into_iter().enumerate().skip(1) {
        act(&mut s, k, Op::Act(o))?;
    }
    let slot = s.tracks[0].lane.slot(0).unwrap().clone();
    let mut rig = Rig::new(&s, 0, false)?;
    // Launched on a bar line, twice.
    rig.run(96_000 - BLOCK as u64)?;
    rig.send(Command::Press(0, 0));
    rig.run(480_000)?;
    rig.send(Command::Press(0, 0));
    rig.run(600_000)?;
    let events = rig.events();
    let starts: Vec<u64> = events.iter().map(|e| e.frame).collect();
    assert_eq!(starts.len(), 2);
    let got = bits(&rig.heard, starts[0], 8);
    let again = bits(&rig.heard, starts[1], 4);
    for (r, x) in got.iter().enumerate() {
        let third = matches!(r % 4, 1 | 2);
        let on = [true, r == 0, r > 0, third, third, !third];
        let want = on.iter().enumerate().fold(0, |b, (k, on)| b | u8::from(*on) << k);
        assert_eq!(x & 0b11_1111, want, "round {r}");
    }
    // Counted from its launch both times, so it chooses the same again.
    assert_eq!(again[0] & 0b1011_1111, got[0] & 0b1011_1111);
    // The same slot in the arrangement does what it did here.
    let mut old = s.clone();
    let c = Clip { start: 0, ..slot };
    old.tracks[0].lane.clips = vec![c];
    old.loop_clips(&[(0, 0)], Looping::Shown)?;
    old.resize_clips(&[(0, 0)], false, 7 * 8 * LEN as i64)?;
    let mix: Vec<f32> = render(&old)?.iter().step_by(2).copied().collect();
    let there = bits(&mix, 0, 8);
    let mask = 0b0011_1111;
    assert!(there.iter().zip(&got).all(|(a, b)| a & mask == b & mask), "{there:?} {got:?}");
    // And what was captured is what was heard.
    let len = rig.heard.len() as u64;
    let mut new = s.clone();
    new.capture_laps(&events, len, false)?;
    let mix = render(&new)?;
    for (n, x) in rig.heard.iter().enumerate() {
        let y = mix.get(n * 2).copied().unwrap_or(0.);
        assert!((x - y).abs() < 1e-6, "frame {n}: {x} {y}");
    }
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("printed.tcs");
    new.save(&path, false)?;
    assert!(render(&Session::open(&path)?)? == mix);
    Ok(())
}

/// Repeats of a slot lie on the beats of the tempo it was launched with, also
/// where the song around it changes its own.
#[test]
fn a_performance_with_repeats_is_captured_as_it_was_heard() -> Result<()> {
    let mut s = grid(120)?;
    for k in 0..8 {
        act(&mut s, k, Op::Act(some(k)))?;
    }
    // The arrangement slows down below it.
    let four = session::tempo::Meter { at: 0, over: 4, under: 4 };
    let beat = |at: f64, bpm: f64, ramp| session::tempo::Point {
        at: session::tempo::parts(at),
        bpm: bpm.into(),
        ramp,
    };
    s.set_tempo_map(&[beat(0., 140., true), beat(16., 80., false)], &[four])?;
    for cycle in [false, true] {
        let mut s = s.clone();
        s.tracks[0].lane.clips[0].len = 200_000;
        let mut rig = Rig::new(&s, 0, cycle)?;
        for at in [10_000, 77_777, 290_000] {
            rig.run(at)?;
            rig.send(Command::Press(0, 0));
        }
        rig.run(400_000)?;
        rig.heard.truncate(400_000);
        let events = rig.events();
        assert_eq!(events.len(), 3);
        s.capture_laps(&events, 400_000, cycle)?;
        let mix = render(&s)?;
        for (n, x) in rig.heard.iter().enumerate() {
            let y = mix.get(n * 2).copied().unwrap_or(0.);
            assert!((x - y).abs() < 1e-6, "{cycle} frame {n}: {x} {y}");
        }
    }
    Ok(())
}

#[test]
fn operators_take_nothing_from_the_heap() -> Result<()> {
    let mut s = grid(120)?;
    for k in 0..8 {
        act(&mut s, k, Op::Act(some(k)))?;
    }
    let mut rig = Rig::new(&s, 0, false)?;
    rig.send(Command::Press(0, 0));
    rig.run(3_000)?;
    let mut out = [[0.; 2]; BLOCK];
    let taken = device_tests::allocations(|| {
        for _ in 0..400 {
            rig.graph.block(&mut out).unwrap();
        }
    });
    assert_eq!(taken, 0);
    let mut s = busy()?;
    spread(&mut s, 0);
    let mut graph = Graph::new(&s, 30_000, false)?;
    let taken = device_tests::allocations(|| {
        for _ in 0..400 {
            graph.block(&mut out).unwrap();
        }
    });
    assert_eq!(taken, 0);
    Ok(())
}

#[test]
#[ignore = "measures the speed of thousands of events with operators"]
fn thousands_of_events_with_operators_are_quick() -> Result<()> {
    let mut all = vec![];
    for acting in [false, true] {
        let mut s = pieces(1, 2_000, true)?;
        let every: Vec<usize> = (0..2_000).collect();
        let quiet = Progress::default();
        let place = Place::Clip(0);
        let mut op = Op::Gain(1.);
        if acting {
            for n in 0..9 {
                let picks: Vec<usize> = (n..2_000).step_by(9).collect();
                s.edit_events(0, place, &picks, &Op::Act(some(n)), &quiet)?;
            }
            op = Op::Reseed;
        }
        let edit = timed(9, || s.edit_events(0, place, &every, &op, &quiet).map(drop))?;
        let ready = timed(9, || Graph::new(&s, s.end() / 2, true).map(drop))?;
        let round = |s: &Session| -> Result<f64> {
            let mut graph = Graph::new(s, 0, true)?;
            let mut block = [[0.; 2]; BLOCK];
            let blocks = s.end() as usize / BLOCK;
            let began = std::time::Instant::now();
            for _ in 0..blocks {
                graph.block(&mut block)?;
            }
            Ok(began.elapsed().as_secs_f64() * 1e6 / blocks as f64)
        };
        let mut each: Vec<f64> = (0..7).map(|_| round(&s)).collect::<Result<_>>()?;
        each.sort_by(f64::total_cmp);
        println!(
            "2000 events, operators {acting}: edited in {edit:.2} ms, ready in {ready:.2} ms, \
             a block of {BLOCK} in {:.2} us",
            each[3]
        );
        all.push((ready, each[3]));
    }
    // Far from what a block may take, which is several thousand.
    assert!(all[1].1 < 500., "{all:?}");
    Ok(())
}
