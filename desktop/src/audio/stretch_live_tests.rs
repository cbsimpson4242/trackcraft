// SPDX-License-Identifier: GPL-3.0-or-later
//! Stretched clips in the engine while their sound is still being written.
use super::*;
use crate::session::{
    elastic::Edit,
    stretch::{strained, Haste, Hold, Mode, Progress},
    tempo::{parts, Point},
};
use std::time::Instant;

/// Held tones with hits on the quarters, another one on every track.
fn track(i: u64, frames: u64) -> Result<session::Track> {
    use crate::audio::exact::Exact;
    session::create(format!("Track {i}"), |w| {
        for n in 0..frames {
            let t = n as f64 / RATE as f64;
            let hz = 110. * (1. + i as f64 * 0.137);
            let tone: f64 = (1..5)
                .map(|k| (t * hz * k as f64 * std::f64::consts::TAU).xsin() / k as f64)
                .sum();
            let beat = (n % 24_000) as f64;
            let hit = (-beat / 600.).xexp() * (beat * 0.37).xsin();
            let x = (tone * 0.05 + hit * 0.2) as f32;
            w.write_sample(x)?;
            w.write_sample(x * 0.8)?;
        }
        Ok(())
    })
}
/// Some tracks of one clip each in a mode, which follow the tempo.
fn song(tracks: u64, mode: Mode, frames: u64) -> Result<Session> {
    let mut s = Session {
        master: 0.5,
        ..Session::default()
    };
    for i in 0..tracks {
        s.tracks.push(track(i, frames)?);
        let i = i as usize;
        s.elastic(i, 0, Edit::Mode(mode))?;
        s.elastic(i, 0, Edit::Fit(frames as f64 / 24_000.))?;
    }
    Ok(s)
}
/// The same at other tempos, written at once and written later.
fn at_tempos(s: &Session, tempo: impl Fn(&mut Session) -> Result<()>) -> Result<[Session; 2]> {
    let fit = |progress: &Progress| -> Result<Session> {
        let mut s = s.clone();
        tempo(&mut s)?;
        s.refit(progress)?;
        Ok(s)
    };
    Ok([fit(&Progress::default())?, fit(&Progress::later())?])
}
fn curve(s: &mut Session) -> Result<()> {
    let point = |beat: f64, bpm: f64, ramp| Point {
        at: parts(beat),
        bpm: bpm.into(),
        ramp,
    };
    let all = [
        point(0., 120., false),
        point(2., 96., true),
        point(4., 151.5, false),
        point(5.5, 77.25, true),
        point(7., 133., false),
    ];
    let meters = s.meters();
    s.retime(&all, &meters).map(drop)
}
fn play(s: &Session, threads: usize, haste: Option<&Haste>) -> Result<Vec<f32>> {
    let mut g = Graph::new(s, 0, false)?;
    g.pool = pool::Pool::offline(threads);
    if let Some(haste) = haste {
        g.play_live(haste)?;
    }
    let (mut heard, mut out) = (vec![], [[0.; 2]; BLOCK]);
    loop {
        let n = g.block(&mut out)?;
        heard.extend_from_slice(out[..n].as_flattened());
        if n < BLOCK {
            return Ok(heard);
        }
    }
}

#[test]
fn clips_still_being_written_play_what_is_exported_on_any_number_of_threads() -> Result<()> {
    let _hold = Hold::new();
    for mode in Mode::ALL {
        if mode == Mode::Mix || cfg!(debug_assertions) && mode != Mode::Stretch {
            // The one that cannot play live has a test of its own.
            continue;
        }
        let s = song(3, mode, 96_000)?;
        let [now, later] = at_tempos(&s, curve)?;
        let want = play(&now, 1, None)?;
        let haste = Haste::default();
        for threads in [1, 2, 3, 4, 8] {
            let got = play(&later, threads, Some(&haste))?;
            assert!(later.tracks.iter().all(|t| t.media.pending()), "{mode:?}");
            assert!(got == want, "{mode:?} on {threads} threads");
        }
        // An export waits for what it reads.
        assert!(tests::render(&later)? == tests::render(&now)?, "{mode:?}");
    }
    Ok(())
}

/// A graph that takes over in the middle of a clip has what comes next ready, so
/// that the first blocks are the sound itself and not what stands in for it.
#[test]
fn a_graph_that_takes_over_is_ready_for_its_place() -> Result<()> {
    if cfg!(debug_assertions) {
        return Ok(());
    }
    let _hold = Hold::new();
    for mode in Mode::ALL.into_iter().filter(|m| *m != Mode::Mix) {
        let s = song(1, mode, 192_000)?;
        let [now, later] = at_tempos(&s, |s| {
            let tempo = Point {
                at: 0,
                bpm: 107f64.into(),
                ramp: false,
            };
            let meters = s.meters();
            s.retime(&[tempo], &meters).map(drop)
        })?;
        let (want, from) = (play(&now, 1, None)?, 61_440);
        let mut g = Graph::new(&later, from, false)?;
        let haste = Haste::default();
        g.play_live(&haste)?;
        let until = Instant::now() + Duration::from_secs(5);
        g.sources[0].prepare(Some(carry::Place::Timeline(from)), until)?;
        haste.live(false);
        let (mut out, mut got) = ([[0.; 2]; BLOCK], vec![]);
        for _ in 0..40 {
            g.block(&mut out)?;
            got.extend_from_slice(out.as_flattened());
        }
        let want = &want[from as usize * 2..][..got.len()];
        // The ends of what fades in with the graph are another matter.
        let same = got.iter().zip(want).skip(2 * BLOCK).all(|(a, b)| a == b);
        assert!(same, "{mode:?}");
    }
    Ok(())
}

/// Eight hits half a second apart over a held note, in a clip that follows the
/// tempo.
fn hits(mode: Mode) -> Result<Session> {
    use crate::audio::exact::Exact;
    let mut s = Session {
        master: 1.,
        ..Session::default()
    };
    s.tracks.push(session::create("Hits".into(), |w| {
        for n in 0..192_000u32 {
            let (t, hum) = ((n % 24_000) as f32, n as f32 * 0.0196);
            let x = 0.7 * (-t / 60.).xexp() * (t * 0.35).xcos() + hum.xsin() * 0.05;
            w.write_sample(x)?;
            w.write_sample(x)?;
        }
        Ok(())
    })?);
    s.tracks[0].lane.volume = 1.;
    s.elastic(0, 0, Edit::Mode(mode))?;
    s.elastic(0, 0, Edit::Fit(8.))?;
    Ok(s)
}
/// The tempo changes while a clip plays: to another one, and to one that goes on
/// changing. From the moment of the change on the sound is the one that an
/// export of the new song has, to the bit. The join before it is a fade of ten
/// milliseconds from one to the other, which adds no step to what the two have.
#[test]
fn another_tempo_is_heard_at_once_and_on_the_beat() -> Result<()> {
    if cfg!(debug_assertions) {
        return Ok(());
    }
    let _hold = Hold::new();
    let step = |x: &[f32]| x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0., f32::max);
    for (mode, ramp) in Mode::ALL.into_iter().flat_map(|m| [(m, false), (m, true)]) {
        if mode == Mode::Mix {
            continue;
        }
        let what = format!("{mode:?}, ramp {ramp}");
        let s = hits(mode)?;
        let [now, later] = at_tempos(&s, |s| {
            let point = |beat: f64, bpm: f64, ramp| Point {
                at: parts(beat),
                bpm: bpm.into(),
                ramp,
            };
            let mut all = vec![point(0., 96., ramp)];
            all.extend(ramp.then(|| point(8., 150., false)));
            let meters = s.meters();
            s.retime(&all, &meters).map(drop)
        })?;
        let map = later.sections();
        let place = |beat: f64| session::tempo::frame(&map, beat);
        // Two and a half beats into the song.
        let (count, to) = (60_000u64, place(2.5));
        let want = play(&now, 1, None)?;
        let (mut a, mut out) = Playback::simulated(&s, 0, false, RATE)?;
        let base = Instant::now() + Duration::from_secs(60);
        let mut played = 0;
        let mut run = |out: &mut simulated::Output, blocks: usize| {
            let mut heard = vec![];
            for _ in 0..blocks {
                // However busy the machine is, it has its usual time.
                out.waits(io::bay::QUEUE * 3 / 4);
                let at = base + Duration::from_secs_f64(played as f64 / RATE as f64);
                heard.extend(out.play(512, at));
                played += 512;
            }
            heard
        };
        let mut got = run(&mut out, 100);
        let fade = BLEND;
        let b = a.hand_over(
            &later,
            to - fade,
            false,
            None,
            Default::default(),
            (count - fade) as f64,
        )?;
        let _b = b.context("nothing followed")?;
        got.extend(run(&mut out, 150));
        assert!(later.tracks[0].media.pending(), "{what}");
        let left: Vec<f32> = want.iter().step_by(2).copied().collect();
        let (from, new) = (count as usize, &got[count as usize..]);
        let want = &left[to as usize..][..new.len()];
        assert!(new == want, "{what}: not what is exported");
        // The join.
        let old = play(&s, 1, None)?;
        let old: Vec<f32> = old.iter().step_by(2).copied().collect();
        assert!(
            got[..from - fade as usize] == old[..from - fade as usize],
            "{what}"
        );
        let join = from - fade as usize - 1..from + 1;
        let (was, is) = (
            &old[join.clone()],
            &left[to as usize - fade as usize - 1..][..join.len()],
        );
        let peak = |x: &[f32]| x.iter().fold(0f32, |m, x| m.max(x.abs()));
        let most = step(was).max(step(is)) + (peak(was) + peak(is)) / fade as f32;
        let jump = step(&got[join]);
        assert!(jump <= most, "{what}: a step of {jump}, and {most} at most");
        // The hits after it are on their beats.
        let mut worst = 0i64;
        for beat in 3..8 {
            let Some(at) = place(beat as f64).checked_sub(to).map(|x| x as usize) else {
                continue;
            };
            let Some(near) = new.get(at - 2_400..at + 2_400) else {
                break;
            };
            // The first modes soften one that is beside a bend of the curve.
            let loud = peak(near);
            assert!(loud > 0.1, "{what}: no hit at beat {beat}");
            let hit = near.iter().position(|x| x.abs() > loud / 2.);
            let hit = hit.context("nothing is heard")?;
            worst = worst.max((hit as i64 - 2_400).abs());
        }
        println!("{what}: a step of {jump:.4} of {most:.4}, hits within {worst} frames");
        // Grain does not look for attacks, and the first modes put one that is
        // beside a bend of the tempo where the next piece begins.
        let allowed = match (mode, ramp) {
            (Mode::Grain, _) => 1_200,
            (Mode::Slice, true) => 480,
            (Mode::Stretch, true) => 96,
            (_, true) => 25,
            _ => 1,
        };
        assert!(worst <= allowed, "{what}: a hit is {worst} frames off");
    }
    Ok(())
}

/// `cargo test --release sixty_four_stretched -- --ignored --nocapture`
#[test]
#[ignore = "measures speed"]
fn sixty_four_stretched_clips_play_while_they_are_written() -> Result<()> {
    let _hold = Hold::new();
    let haste = Haste::default();
    for mode in Mode::ALL {
        let mut s = song(1, mode, 192_000)?;
        let first = s.tracks[0].clone();
        let others = (1..64u64).map(|i| {
            let mut t = track(i, 192_000)?;
            t.lane.clips = first.lane.clips.clone();
            Ok(t)
        });
        s.tracks.extend(others.collect::<Result<Vec<_>>>()?);
        for i in 1..64 {
            s.tracks[i].lane.clips[0] = session::Clip {
                offset: 0,
                len: 192_000,
                ..Default::default()
            };
            s.elastic(i, 0, Edit::Mode(mode))?;
            s.elastic(i, 0, Edit::Fit(8.))?;
        }
        let began = Instant::now();
        let mut later = s.clone();
        let tempo = Point {
            at: 0,
            bpm: 103f64.into(),
            ramp: false,
        };
        let meters = later.meters();
        later.retime(&[tempo], &meters)?;
        later.refit(&Progress::later())?;
        let planned = began.elapsed();
        let mut g = Graph::new(&later, 0, false)?;
        g.pool = pool::Pool::offline(4);
        haste.calm();
        g.play_live(&haste)?;
        let built = began.elapsed() - planned;
        let mut out = [[0.; 2]; BLOCK];
        let before = strained();
        let mut slowest = Duration::ZERO;
        let start = Instant::now();
        let mut frames = 0;
        for i in 0.. {
            let one = Instant::now();
            let n = g.block(&mut out)?;
            haste.live(false);
            if i > 0 {
                slowest = slowest.max(one.elapsed());
            }
            frames += n;
            if n < BLOCK {
                break;
            }
        }
        let took = start.elapsed().as_secs_f64();
        let times = frames as f64 / RATE as f64 / took;
        let strained = (strained() - before) as f64 / (frames * 64) as f64 * 100.;
        println!(
            "{mode:?}: {times:.1} times real time, slowest block {:.1} ms of {:.1}, {strained:.2} % stood in for, planned in {:.0} ms, built in {:.0} ms",
            slowest.as_secs_f64() * 1e3,
            BLOCK as f64 / RATE as f64 * 1e3,
            planned.as_secs_f64() * 1e3,
            built.as_secs_f64() * 1e3,
        );
    }
    Ok(())
}
