// SPDX-License-Identifier: GPL-3.0-or-later
//! What was launched goes on at another tempo as if the song had always had
//! that, from wherever it has got to.
use super::{super::performance::Command, *};
use crate::session::{
    elastic::Edit,
    follow::{Follow, Then},
    launcher::{After, Quantum, Scene},
    stretch::{Mode, Progress},
    Clip,
};

/// A beat at 120, in frames.
const BEAT: u64 = 24_000;

/// Two tracks with three slots of a bar each that follow the tempo. Every beat
/// of all of them has a level of its own.
fn song() -> Result<Session> {
    let mut s = Session {
        master: 1.,
        ..Session::default()
    };
    for i in 0..2u64 {
        let mut t = session::create(format!("Track {i}"), |w| {
            for n in 0..13 * BEAT {
                let level = if n < BEAT { 0 } else { n / BEAT + 20 * i };
                w.write_sample(level as f32 / 256.)?;
                w.write_sample(0.)?;
            }
            Ok(())
        })?;
        (t.lane.volume, t.lane.pan) = (1., -1.);
        t.lane.clips = (0..3)
            .map(|j| Clip {
                offset: BEAT + j * 4 * BEAT,
                start: j * 4 * BEAT,
                len: 4 * BEAT,
                ..Clip::default()
            })
            .collect();
        s.tracks.push(t);
    }
    for i in 0..2 {
        for j in 0..3 {
            s.elastic(i, j, Edit::Mode(Mode::Raw))?;
            s.elastic(i, j, Edit::Fit(4.))?;
        }
        let lane = &mut s.tracks[i].lane;
        let slots = lane.clips.iter().map(|c| {
            let mut c = c.clone();
            c.start = 0;
            Some(c)
        });
        lane.slots = Some(slots.collect());
        lane.clips.iter_mut().for_each(|c| c.silent = true);
    }
    s.set_launch_quantum(Quantum::Quarter);
    Ok(s)
}
fn cue(
    s: &mut Session,
    track: usize,
    slot: usize,
    change: impl FnOnce(&mut session::launcher::Cue),
) {
    let clip = s.tracks[track].lane.slots.as_mut().unwrap()[slot].as_mut();
    clip.unwrap().set_cue(change);
}
fn at_tempo(s: &Session, bpm: u32) -> Result<Session> {
    let mut s = s.clone();
    s.bpm = Bpm::whole(bpm);
    for t in &mut s.tracks {
        let mut at = 0;
        for c in &mut t.lane.clips {
            (c.start, at) = (at, at + c.len);
        }
    }
    s.refit(&Progress::default())?;
    Ok(s)
}
struct Run {
    graph: Graph,
    from: u64,
    sound: Vec<f32>,
    told: Vec<Launch>,
    rx: mpsc::Receiver<Launch>,
    tx: mpsc::Sender<Launch>,
}
impl Run {
    fn new(graph: Graph, from: u64) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            graph,
            from,
            sound: vec![],
            told: vec![],
            rx,
            tx,
        }
    }
    fn to(&mut self, frame: u64) -> Result<()> {
        let mut out = [[0.; 2]; BLOCK];
        while self.from + (self.sound.len() as u64) < frame {
            let n = self.graph.block(&mut out)?;
            self.sound.extend(out[..n].iter().map(|f| f[0]));
            if n < BLOCK {
                break;
            }
        }
        self.told.extend(self.rx.try_iter());
        Ok(())
    }
    /// Slots in the order they played, with the beats they began on.
    fn beats(&self, bpm: u32, rate: Rate) -> Vec<(usize, Option<usize>, f64)> {
        let mut all = performance::Waiting::default();
        self.told.iter().for_each(|e| all.push(e.clone()));
        let beat = |f: u64| f as f64 * bpm as f64 / (rate.f64() * 60.);
        all.take(u64::MAX)
            .map(|e| (e.track, e.slot, beat(e.frame)))
            .collect()
    }
}
/// Launch some things, change the tempo after so many beats, and compare with a
/// song that had the other one from its beginning.
fn change(s: &Session, all: &[(f64, Command)], turn: f64) -> Result<()> {
    change_at(s, all, turn, Rate::FILE)
}
/// The same with an engine at some rate. What one playback tells the next counts
/// as the project does.
fn change_at(s: &Session, all: &[(f64, Command)], turn: f64, rate: Rate) -> Result<()> {
    let (old, new) = (120u32, 91u32);
    let other = at_tempo(s, new)?.at_rate(rate).into_owned();
    let board = performance::Board::new(Road::of(&s.at_rate(rate), false, &s.sections().into()));
    let frame = |beat: f64, bpm: u32| (beat * rate.f64() * 60. / bpm as f64).round() as u64;
    let play = |mut run: Run, bpm: u32, from: f64, to: f64| -> Result<Run> {
        for (at, c) in all.iter().filter(|c| c.0 >= from && c.0 <= to) {
            run.to(frame(*at, bpm))?;
            let c = match c {
                Command::Launch(track, slot) => Command::Launch(*track, *slot),
                Command::Halt(track) => Command::Halt(*track),
                _ => bail!("not known here"),
            };
            run.graph.command(c, &run.tx);
        }
        run.to(frame(to, bpm))?;
        Ok(run)
    };
    let until = turn + 30.;
    let start = |s: &Session| Ok::<_, anyhow::Error>(Run::new(Graph::new(s, 0, false)?, 0));
    let before = play(start(&s.at_rate(rate))?, old, 0., turn)?;
    let want = play(start(&other)?, new, 0., until)?;
    let at = board.gauge().back(before.graph.now);
    let begin = rate.long((at as f64 * old as f64 / new as f64).round() as u64);
    let mut waiting = performance::Waiting::default();
    before.told.iter().for_each(|e| waiting.push(board.tell(e.clone())));
    let on = waiting.take(at + 1).map(|e| (e.track, e)).collect();
    let carried = Carried {
        on,
        waiting: waiting.iter().cloned().collect(),
        scene: {
            let scene = scenes::Scenes::heard(before.graph.scenes.told());
            scene.map(|(j, at)| (j, board.told(at)))
        },
        map: s.sections(),
        lap: None,
        at,
        known: at,
    };
    let graph = Graph::open_at(&other, begin, false, (0, 0), true)?;
    let mut got = Run::new(graph, begin);
    got.graph.carry_on(&carried, &(&got.tx).into());
    let got = play(got, new, turn, until)?;
    // The edges of its beats may lie a frame beside those, and so may the
    // pieces of a second that lie around them where sound is turned.
    let want_at = |i: i64| want.sound[(begin as i64 + i) as usize];
    let near = rate.of(3) as i64;
    let both = got.sound.len().min(want.sound.len() - begin as usize) as i64;
    let off = (0..both - near - 1).filter(|&i| {
        let x = got.sound[i as usize];
        (-near..=near).all(|d| (x - want_at(i + d)).abs() > 2e-3)
    });
    let off: Vec<_> = off.collect();
    assert!(
        off.len() < rate.of(200),
        "at {turn} and {rate:?}: {} frames differ, from {} on",
        off.len(),
        begin + off[0] as u64
    );
    // And what follows comes on the same beats.
    let late = |all: Vec<(usize, Option<usize>, f64)>| -> Vec<_> {
        all.into_iter().filter(|e| e.2 > turn + 0.1).collect()
    };
    let (a, b) = (late(got.beats(new, rate)), late(want.beats(new, rate)));
    assert_eq!(a.len(), b.len(), "at {turn}: {a:?} {b:?}");
    for (a, b) in a.iter().zip(&b) {
        assert_eq!((a.0, a.1), (b.0, b.1), "at {turn}");
        assert!((a.2 - b.2).abs() < 1e-3, "at {turn}: {a:?} {b:?}");
    }
    Ok(())
}
const TURNS: [f64; 6] = [1.3, 4.6, 7.9, 11.2, 14.05, 22.7];

#[test]
fn clips_go_on_at_their_place_with_their_rounds() -> Result<()> {
    let mut s = song()?;
    // One goes round for ever, the others follow each other after two.
    for j in 0..3 {
        cue(&mut s, 0, j, |c| {
            (c.looped, c.plays) = (true, 2);
            c.next = Some(After::RoundRobin);
        });
        cue(&mut s, 1, j, |c| c.looped = true);
    }
    let launch = [
        (0., Command::Launch(Some(0), Some(0))),
        (0.5, Command::Launch(Some(1), Some(2))),
        (20., Command::Halt(Some(1))),
    ];
    for turn in TURNS {
        change(&s, &launch, turn)?;
    }
    // A loop that begins within its clip, and bars instead of rounds.
    cue(&mut s, 1, 2, |c| {
        (c.loop_start, c.loop_len) = (BEAT, 2 * BEAT);
        (c.bars, c.beats) = (2, 1);
        c.next = Some(After::Previous);
    });
    for turn in TURNS {
        change(&s, &launch[..2], turn)?;
    }
    Ok(())
}

#[test]
fn a_scene_is_followed_when_its_bars_are_over() -> Result<()> {
    let mut s = song()?;
    s.launcher.scenes = (0..3)
        .map(|j| Scene {
            follow: (j < 2).then_some(Follow {
                bars: 3,
                then: Then::Next,
            }),
            ..Scene::default()
        })
        .collect();
    for (i, j) in (0..2).flat_map(|i| (0..3).map(move |j| (i, j))) {
        cue(&mut s, i, j, |c| c.looped = true);
    }
    for turn in TURNS {
        change(&s, &[(0., Command::Launch(None, Some(0)))], turn)?;
    }
    Ok(())
}

#[test]
fn they_go_on_in_an_engine_at_another_rate_as_well() -> Result<()> {
    let mut s = song()?;
    for j in 0..3 {
        cue(&mut s, 0, j, |c| {
            (c.looped, c.plays) = (true, 2);
            c.next = Some(After::RoundRobin);
        });
    }
    cue(&mut s, 1, 2, |c| {
        (c.looped, c.loop_start, c.loop_len) = (true, BEAT, 2 * BEAT);
        (c.bars, c.beats) = (2, 1);
        c.next = Some(After::Previous);
    });
    let mut scenes = s.clone();
    scenes.launcher.scenes = (0..3)
        .map(|j| Scene {
            follow: (j < 2).then_some(Follow {
                bars: 3,
                then: Then::Next,
            }),
            ..Scene::default()
        })
        .collect();
    let launch = [
        (0., Command::Launch(Some(0), Some(0))),
        (0.5, Command::Launch(Some(1), Some(2))),
    ];
    for hertz in [44_100, 96_000, 176_400] {
        let rate = Rate::try_from(hertz).unwrap();
        for turn in [4.6, 7.9, 14.05] {
            change_at(&s, &launch, turn, rate)?;
            change_at(&scenes, &[(0., Command::Launch(None, Some(0)))], turn, rate)?;
        }
    }
    Ok(())
}
