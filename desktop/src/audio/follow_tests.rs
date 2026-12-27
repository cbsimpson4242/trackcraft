// SPDX-License-Identifier: GPL-3.0-or-later
//! What follows clips and scenes: on the frame it is due, by chance but the
//! same every time, and in the arrangement as it was heard.
use super::{performance::Command, pool::Pool, tests::render, *};
use session::{
    follow::{Follow, Then},
    launcher::{After, Cue, Quantum},
    Clip,
};

/// A beat at 120, in frames.
const BEAT: u64 = 24_000;
const BAR: u64 = 4 * BEAT;

/// Tracks with so many slots of `len` frames each, all of them of another
/// level. The arrangement in front of them is silent.
fn song(tracks: usize, slots: usize, len: u64) -> Result<Session> {
    let mut s = Session {
        master: 1.,
        ..Session::default()
    };
    for i in 0..tracks {
        let mut t = session::create(format!("Track {i}"), |w| {
            for n in 0..BEAT + slots as u64 * len {
                let slot = n.checked_sub(BEAT).map_or(0, |n| n / len + 1);
                w.write_sample((slot + 10 * i as u64) as f32 / 512.)?;
                w.write_sample(0.)?;
            }
            Ok(())
        })?;
        (t.lane.volume, t.lane.pan) = (1., -1.);
        t.lane.clips[0].len = BEAT;
        t.lane.clips[0].silent = true;
        let slot = |j| Clip {
            offset: BEAT + j as u64 * len,
            len,
            ..Clip::default()
        };
        t.lane.slots = Some((0..slots).map(|j| Some(slot(j))).collect());
        s.tracks.push(t);
    }
    s.set_launch_quantum(Quantum::Quarter);
    Ok(s)
}
fn cue(s: &mut Session, track: usize, slot: usize, change: impl FnOnce(&mut Cue)) {
    let clip = s.tracks[track].lane.slots.as_mut().unwrap()[slot].as_mut();
    clip.unwrap().set_cue(change);
}
/// Slots and stops of all tracks by frame, and what was heard, after these
/// commands and so many frames.
type Heard = (
    Vec<(usize, Option<usize>, bool, u64)>,
    Vec<Frame>,
    Vec<Launch>,
);
fn perform(s: &Session, threads: usize, all: &[(u64, Command)], to: u64) -> Result<Heard> {
    let mut g = Graph::new(s, 0, false)?;
    g.seed(s.launcher.seed);
    g.pool = Pool::offline(threads);
    let (tx, rx) = mpsc::channel();
    let (mut heard, mut out) = (vec![], [[0.; 2]; BLOCK]);
    let mut all = all.iter().peekable();
    while (heard.len() as u64) < to {
        while let Some((_, c)) = all.next_if(|c| c.0 <= heard.len() as u64) {
            let c = match c {
                Command::Launch(track, slot) => Command::Launch(*track, *slot),
                Command::Press(track, slot) => Command::Press(*track, *slot),
                Command::Halt(track) => Command::Halt(*track),
                _ => bail!("not known here"),
            };
            g.command(c, &tx);
        }
        let n = g.block(&mut out)?;
        heard.extend(&out[..n]);
        if n < BLOCK {
            break;
        }
    }
    heard.truncate(to as usize);
    let mut waiting = performance::Waiting::default();
    rx.try_iter().for_each(|e| waiting.push(e));
    let events: Vec<_> = waiting.take(to).collect();
    let mut short: Vec<_> = events
        .iter()
        .map(|e| (e.track, e.slot, e.stop, e.frame))
        .collect();
    short.sort_by_key(|e| (e.0, e.3));
    Ok((short, heard, events))
}
fn slots(heard: &Heard, track: usize) -> Vec<(Option<usize>, u64)> {
    let own = heard.0.iter().filter(|e| e.0 == track);
    own.map(|e| (e.1, e.3)).collect()
}

#[test]
fn next_actions_come_after_plays_or_after_bars_and_beats() -> Result<()> {
    let mut s = song(1, 3, 2 * BEAT)?;
    // Three plays, then two bars and a beat, then back to the arrangement.
    cue(&mut s, 0, 0, |c| {
        c.plays = 3;
        c.then(Some(After::Next));
    });
    cue(&mut s, 0, 1, |c| {
        (c.bars, c.beats) = (2, 1);
        c.then(Some(After::Last));
    });
    cue(&mut s, 0, 2, |c| {
        c.beats = 3;
        c.then(Some(After::Return));
    });
    let got = perform(&s, 1, &[(100, Command::Press(0, 0))], 30 * BEAT)?;
    let at = |beats: u64| beats * BEAT;
    let want = [
        (Some(0), at(1)),
        (Some(1), at(7)),
        (Some(2), at(16)),
        (None, at(19)),
    ];
    assert_eq!(slots(&got, 0), want);
    assert!(!got.0[3].2);
    // The same clip again begins where a launch does.
    cue(&mut s, 0, 0, |c| {
        c.plays = 1;
        c.entry = BEAT;
        c.next = Some(After::Again);
    });
    let got = perform(&s, 1, &[(100, Command::Press(0, 0))], 8 * BEAT)?;
    assert!(got.0.len() > 3 && got.2.iter().all(|e| e.slot == Some(0)));
    Ok(())
}
#[test]
fn they_keep_to_the_launch_grid() -> Result<()> {
    // A clip of an odd length, which ends between the lines.
    let mut s = song(1, 2, 31_000)?;
    s.set_launch_quantum(Quantum::Bar);
    cue(&mut s, 0, 0, |c| c.then(Some(After::Next)));
    let press = [(100, Command::Press(0, 0))];
    let got = perform(&s, 1, &press, 5 * BAR)?;
    assert_eq!(slots(&got, 0), [(Some(0), BAR), (Some(1), 2 * BAR)]);
    // One of an earlier project follows on the very frame.
    cue(&mut s, 0, 0, |c| c.grid = false);
    let got = perform(&s, 1, &press, 5 * BAR)?;
    assert_eq!(slots(&got, 0), [(Some(0), BAR), (Some(1), BAR + 31_000)]);
    // The clip's own grid comes before that of the project.
    cue(&mut s, 0, 0, |c| {
        c.grid = true;
        c.quantum = Some(Quantum::Quarter);
    });
    let got = perform(&s, 1, &press, 5 * BAR)?;
    let steps = slots(&got, 0);
    assert_eq!(steps[1].1 - steps[0].1, 2 * BEAT);
    Ok(())
}
/// Every kind of choice at once, on four tracks.
fn dice(seed: u64) -> Result<Session> {
    let mut s = song(4, 5, BEAT)?;
    s.launcher.seed = seed;
    for i in 0..4 {
        for j in 0..5 {
            cue(&mut s, i, j, |c| {
                c.beats = 1 + (i as u8 + j as u8) % 3;
                c.then(Some([After::Random, After::Other][i % 2]));
                if i > 1 {
                    c.chance = 60;
                    c.second = [Some(After::RoundRobin), None][j % 2];
                }
            });
        }
    }
    s.launcher.scenes = vec![Default::default(); 5];
    for scene in &mut s.launcher.scenes {
        scene.follow = Some(Follow {
            then: Then::Random,
            bars: 3,
        });
    }
    Ok(s)
}
#[test]
fn chance_is_the_same_for_a_seed_and_any_number_of_threads() -> Result<()> {
    let go = [(100, Command::Launch(None, Some(1)))];
    let run = |seed, threads| perform(&dice(seed)?, threads, &go, 24 * BAR);
    let one = run(5, 1)?;
    assert!(one.0.len() > 80, "{} launches", one.0.len());
    // Every slot had its turn.
    for j in 0..5 {
        assert!(one.0.iter().any(|e| e.1 == Some(j)));
    }
    for threads in [1, 2, 4, 8] {
        let other = run(5, threads)?;
        assert!(one.0 == other.0 && one.1 == other.1, "{threads} threads");
    }
    assert!(run(6, 1)?.0 != one.0);
    // Never the same one twice where another one was asked for.
    let other = slots(&one, 1);
    let inside = other.windows(2).filter(|w| w[1].1 % (3 * BAR) != BEAT);
    assert!(inside.clone().count() > 10 && inside.clone().all(|w| w[0].0 != w[1].0));
    Ok(())
}
#[test]
fn a_chance_of_nothing_goes_on_and_is_drawn_again() -> Result<()> {
    let mut s = song(1, 2, BEAT)?;
    for j in 0..2 {
        cue(&mut s, 0, j, |c| {
            c.then(Some(After::RoundRobin));
            c.chance = 25;
        });
    }
    let go = [(100, Command::Press(0, 0))];
    let beats = 400;
    let got = slots(&perform(&s, 1, &go, beats * BEAT)?, 0);
    // A quarter of the time, give or take.
    assert!((70..130).contains(&got.len()), "{}", got.len());
    assert!(got.iter().all(|e| e.1 % BEAT == 0));
    // Never, and always.
    cue(&mut s, 0, 0, |c| c.chance = 0);
    assert_eq!(perform(&s, 1, &go, 40 * BEAT)?.0.len(), 1);
    cue(&mut s, 0, 0, |c| c.second = Some(After::Stop));
    let got = perform(&s, 1, &go, 40 * BEAT)?;
    assert_eq!(got.0[1], (0, None, true, 2 * BEAT));
    Ok(())
}
#[test]
fn scenes_follow_each_other_after_their_bars() -> Result<()> {
    let mut s = song(3, 4, BEAT)?;
    // The third scene is empty, and one track has nothing in the last.
    for t in &mut s.tracks {
        t.lane.slots.as_mut().unwrap()[2] = None;
    }
    s.tracks[1].lane.slots.as_mut().unwrap()[3] = None;
    s.launcher.scenes = vec![Default::default(); 4];
    let mut follow = |j: usize, then, bars| {
        s.launcher.scenes[j].follow = Some(Follow { then, bars });
    };
    follow(0, Then::Next, 2);
    follow(1, Then::Next, 1);
    follow(3, Then::First, 1);
    let go = [(100, Command::Launch(None, Some(0)))];
    let got = perform(&s, 1, &go, 9 * BAR)?;
    let at = |bars: u64| BEAT + bars * BAR;
    let want = [(0, 0), (1, 2), (3, 3), (0, 4), (1, 6), (3, 7), (0, 8)];
    let want = want.map(|(j, bars)| (Some(j), at(bars)));
    assert_eq!(slots(&got, 0), want);
    assert_eq!(slots(&got, 2), want);
    // It plays on where the scene has nothing for it.
    let some: Vec<_> = want.into_iter().filter(|e| e.0 != Some(3)).collect();
    assert_eq!(slots(&got, 1), some);
    // A stop ends all of them, and stopping by hand ends the follow action.
    s.launcher.scenes[1].follow = Some(Follow {
        then: Then::Stop,
        bars: 1,
    });
    let got = perform(&s, 1, &go, 9 * BAR)?;
    assert_eq!(got.0.iter().filter(|e| e.2).count(), 3);
    assert_eq!(slots(&got, 0).last().unwrap(), &(None, at(3)));
    let halted = [
        (100, Command::Launch(None, Some(0))),
        (5 * BEAT + 7, Command::Halt(None)),
    ];
    let got = perform(&s, 1, &halted, 9 * BAR)?;
    assert_eq!(slots(&got, 0), [(Some(0), BEAT), (None, 6 * BEAT)]);
    Ok(())
}
#[test]
fn a_captured_performance_has_what_followed() -> Result<()> {
    let mut s = dice(11)?;
    let go = [(100, Command::Launch(None, Some(0)))];
    let to = 12 * BAR;
    let live = perform(&s, 1, &go, to)?;
    assert!(live.0.len() > 40);
    s.capture(&live.2, to)?;
    let export = render(&s)?;
    let frames = export.as_chunks::<2>().0;
    for (n, (x, y)) in live.1.iter().zip(frames).enumerate() {
        assert!((x[0] - y[0]).abs() < 1e-6, "{n}: {x:?} {y:?}");
    }
    assert!(live.1.iter().any(|x| x[0] > 0.01));
    // And once more, from the project alone.
    let again = perform(&dice(11)?, 4, &go, to)?;
    assert!(again.0 == live.0 && again.1 == live.1);
    Ok(())
}
/// The same over ramps, a jump and other meters: on lines of the map, on any
/// number of threads, and in the arrangement as it was heard.
#[test]
fn what_follows_keeps_to_a_curve_and_its_meters() -> Result<()> {
    use session::tempo::{at, parts, Meter, Point, Section};
    let point = |beat: f64, bpm: f64, ramp| Point {
        at: parts(beat),
        bpm: bpm.into(),
        ramp,
    };
    let meter = |beat: f64, over, under| Meter {
        at: parts(beat),
        over,
        under,
    };
    let mut s = dice(11)?;
    let points = [
        point(0., 120., true),
        point(8., 171.25, true),
        point(15., 92.5, false),
        point(22., 133.33, true),
        point(40., 101.1, false),
    ];
    s.retime(
        &points,
        &[meter(0., 4, 4), meter(12., 6, 8), meter(24., 5, 4)],
    )?;
    s.set_launch_quantum(Quantum::Eighth);
    s.check_whole()?;
    let go = [(100, Command::Launch(None, Some(0)))];
    let to = 14 * BAR;
    let live = perform(&s, 1, &go, to)?;
    assert!(live.0.len() > 40, "{} launches", live.0.len());
    let map = s.sections();
    let mut places = std::collections::HashSet::new();
    for (track, _, _, frame) in &live.0 {
        // The frame nearest to a line of eighths from the start of a bar.
        let c = at(&map, *frame);
        let half = c.beat_at(*frame as f64) * 2.;
        let beats = (half - half.round()).abs() / 2.;
        let frames = beats * RATE as f64 * 60. / c.speed(*frame as f64);
        assert!(frames < 1.01, "track {track} at {frame}: {frames}");
        places.insert(map.iter().position(|x: &Section| x.frame == c.frame));
    }
    assert!(places.len() > 3, "{places:?}");
    for threads in [2, 3, 4, 8] {
        let other = perform(&s, threads, &go, to)?;
        assert!(live.0 == other.0 && live.1 == other.1, "{threads} threads");
    }
    s.capture(&live.2, to)?;
    let export = render(&s)?;
    let frames = export.as_chunks::<2>().0;
    for (n, (x, y)) in live.1.iter().zip(frames).enumerate() {
        assert!((x[0] - y[0]).abs() < 1e-6, "{n}: {x:?} {y:?}");
    }
    assert!(live.1.iter().any(|x| x[0] > 0.01));
    Ok(())
}
