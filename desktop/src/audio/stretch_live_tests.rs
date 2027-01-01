// SPDX-License-Identifier: GPL-3.0-or-later
//! Stretched clips in the engine while their sound is still being written.
use super::*;
use crate::session::{
    elastic::Edit,
    stretch::{Haste, Hold, Mode, Progress},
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

/// The same with settings of the modes that move while the clips play.
#[test]
fn moving_settings_play_what_is_written_too() -> Result<()> {
    use crate::{
        audio::automation::{Point as Dot, Shape},
        session::stretch::Curved,
    };
    let _hold = Hold::new();
    let haste = Haste::default();
    for mode in Mode::ALL {
        if mode == Mode::Mix || cfg!(debug_assertions) && mode != Mode::Hits {
            continue;
        }
        let mut s = song(1, mode, 96_000)?;
        for (i, what) in Curved::of(mode).iter().enumerate() {
            let high = (i % 2) as f32;
            let line = vec![
                Dot::new(0, 0.2 + high * 0.6, Shape::Linear),
                Dot::new(40_000, 0.8 - high * 0.6, Shape::Hold),
                Dot::new(70_000, 0.5, Shape::Linear),
            ];
            s.elastic(0, 0, Edit::Curve(*what, line))?;
        }
        let [now, later] = at_tempos(&s, curve)?;
        let want = play(&now, 1, None)?;
        for threads in [1, 3] {
            let got = play(&later, threads, Some(&haste))?;
            assert!(later.tracks[0].media.pending(), "{mode:?}");
            assert!(got == want, "{mode:?} on {threads} threads");
        }
        assert!(want.iter().any(|x| x.abs() > 0.05), "{mode:?} is silent");
    }
    Ok(())
}

/// A sampler with a zone for each mode and a drum machine whose pads have one
/// each, in a song whose tempo jumps and glides. Every key is another one.
#[test]
fn zones_and_pads_follow_the_tempo_of_a_song_on_any_number_of_threads() -> Result<()> {
    use crate::{
        audio::instruments::{Kind, Pad, Patch, Way, Zone},
        session::{
            sequence::{instrument_track, Sequence},
            stretch::Style,
            Note,
        },
    };
    let sound = track(3, 24_000)?;
    let sound = sound.media.samples(0, 24_000)?;
    let style = |k: usize| Style {
        mode: Mode::VOICES[k],
        ..Style::fresh()
    };
    let note = |i: u32, key| Note {
        tick: i * 90,
        key,
        len: 80,
        velocity: 90,
        expression: Default::default(),
        ops: Default::default(),
    };
    let count = Mode::VOICES.len();
    let made = |patch: Patch, low: u8| -> Result<session::Track> {
        let mut seq = Sequence::new(120, 2);
        seq.notes = (0..count).map(|i| note(i as u32, low + i as u8)).collect();
        seq.play_with(patch);
        instrument_track("Keys".into(), seq, 0, vec![session::bank::keep(&sound)?])
    };
    let mut zones = Patch::new(Kind::Sampler).with(&[("motion.tempo", 1.)]);
    let mut pads = Patch::new(Kind::Drums);
    for k in 0..count {
        let key = 60 + k as u8;
        zones.zones.push(Zone {
            way: Way::Stretched,
            stretch: Some(style(k)),
            low: key,
            high: key,
            beats: 1.,
            ..Zone::new("x".into(), 0, 24_000, 62)
        });
        *pads.pad_mut(k) = Pad {
            sample: Some(0),
            stretch: Some(style(k)),
            beats: 1.,
            ..Pad::default()
        };
        // The sound that plays a recording, for as long as it is.
        pads.set(&format!("pad{:02}.engine", k + 1), 1.);
        pads.set(&format!("pad{:02}.decay", k + 1), 10_000.);
    }
    let base = pads.base();
    let mut s = Session {
        master: 0.5,
        tracks: vec![made(zones, 60)?, made(pads, base)?],
        ..Session::default()
    };
    let steady = play(&s, 1, None)?;
    // Each of them is heard, and goes by the tempo.
    for i in 0..2 {
        let mut one = s.clone();
        one.tracks[i].lane.mute = true;
        let heard = play(&one, 1, None)?;
        assert!(heard.iter().any(|x| x.abs() > 0.02), "only {i} is heard");
        curve(&mut one)?;
        assert!(play(&one, 1, None)? != heard, "{i} keeps its tempo");
    }
    curve(&mut s)?;
    let want = play(&s, 1, None)?;
    assert!(want != steady && want.iter().any(|x| x.abs() > 0.02));
    for threads in [2, 3, 4, 8] {
        assert!(play(&s, threads, None)? == want, "{threads} threads");
    }
    assert!(tests::render(&s)? == want, "an export is something else");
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

/// An engine at another rate converts what is made as it plays. It plays what it
/// reads once all is written, on any number of threads, and is ready where it
/// takes over in the middle.
#[test]
fn clips_still_being_written_play_what_is_exported_at_other_rates() -> Result<()> {
    let _hold = Hold::new();
    for (i, mode) in Mode::ALL.into_iter().enumerate() {
        if mode == Mode::Mix || cfg!(debug_assertions) && mode != Mode::Stretch {
            continue;
        }
        let s = song(2, mode, 96_000)?;
        let [now, later] = at_tempos(&s, curve)?;
        for rate in [[44_100, 96_000], [88_200, 192_000]][i % 2] {
            let rate = Rate::try_from(rate).unwrap();
            let what = format!("{mode:?} at {}", rate.name());
            let (now, later) = (now.at_rate(rate), later.at_rate(rate));
            let want = play(&now, 1, None)?;
            let haste = Haste::default();
            for threads in [1, 3] {
                let got = play(&later, threads, Some(&haste))?;
                assert!(later.tracks.iter().all(|t| t.media.pending()), "{what}");
                assert!(got == want, "{what} on {threads} threads");
            }
            let from = rate.long(30_000);
            let mut g = Graph::new(&later, from, false)?;
            g.play_live(&haste)?;
            let until = Instant::now() + Duration::from_secs(5);
            for s in &mut g.sources {
                s.prepare(Some(carry::Place::Timeline(from)), until)?;
            }
            haste.live(false);
            let (mut out, mut got) = ([[0.; 2]; BLOCK], vec![]);
            for _ in 0..rate.of(20) {
                g.block(&mut out)?;
                got.extend_from_slice(out.as_flattened());
            }
            let want = &want[from as usize * 2..][..got.len()];
            let same = got.iter().zip(want).skip(rate.of(2 * BLOCK)).all(|(a, b)| a == b);
            assert!(same || cfg!(debug_assertions), "{what} from the middle");
        }
        // An export waits for what it reads.
        let rate = Rate::try_from(88_200).unwrap();
        let [now, later] = [&now, &later].map(|s| play(&s.at_rate(rate), 1, None));
        assert!(now? == later?, "{mode:?}");
    }
    Ok(())
}
/// The same where one playback follows another at a new tempo.
#[test]
fn another_tempo_is_heard_at_once_at_another_rate() -> Result<()> {
    if cfg!(debug_assertions) {
        return Ok(());
    }
    let _hold = Hold::new();
    for (mode, hertz) in [(Mode::Stretch, 44_100), (Mode::Hits, 96_000)] {
        let (what, rate) = (format!("{mode:?} at {hertz}"), Rate::try_from(hertz).unwrap());
        let mut s = hits(mode)?;
        s.chosen = rate;
        let [now, later] = at_tempos(&s, |s| {
            let tempo = Point {
                at: 0,
                bpm: 96f64.into(),
                ramp: false,
            };
            let meters = s.meters();
            s.retime(&[tempo], &meters).map(drop)
        })?;
        let (count, to) = (60_000u64, session::tempo::frame(&later.sections(), 2.5));
        let want = play(&now.at_own(), 1, None)?;
        let (mut a, mut out) = Playback::simulated(&s, 0, false, hertz)?;
        let base = Instant::now() + Duration::from_secs(60);
        let mut played = 0;
        let mut run = |out: &mut simulated::Output, blocks: usize| {
            let mut heard = vec![];
            for _ in 0..blocks {
                out.waits(io::bay::QUEUE * 3 / 4);
                let at = base + Duration::from_secs_f64(played as f64 / rate.f64());
                heard.extend(out.play(512, at));
                played += 512;
            }
            heard
        };
        let mut got = run(&mut out, rate.of(100));
        let (start, begin) = (to - BLEND, (count - BLEND) as f64);
        let b = a.hand_over(&later, start, false, None, Default::default(), begin)?;
        let _b = b.context("nothing followed")?;
        got.extend(run(&mut out, rate.of(100)));
        assert!(later.tracks[0].media.pending(), "{what}");
        let left: Vec<f32> = want.iter().step_by(2).copied().collect();
        let new = &got[rate.long(count) as usize + 2..];
        let want = &left[rate.long(to) as usize + 2..];
        // Where the two meet may be rounded to the frame beside it.
        let same = |by: usize| (0..new.len() - 2).all(|i| new[i + by / 2] == want[i + by % 2]);
        assert!((0..3).any(same), "{what}: not what is exported");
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

/// What 64 clips at once cost while none of their sound is written, which is the
/// most that there can be to do. The work of all threads together has to fit on
/// three of four cores, so that one is left for the rest of the program. Mix is
/// heard as its stand-in until it is written.
/// `cargo test --release sixty_four_stretched -- --ignored --nocapture`
#[test]
#[ignore = "measures speed for a minute"]
fn sixty_four_stretched_clips_play_while_they_are_written() -> Result<()> {
    let _hold = Hold::new();
    for mode in Mode::ALL {
        let mut s = Session {
            master: 0.5,
            ..Session::default()
        };
        for i in 0..64 {
            s.tracks.push(track(i as u64, 192_000)?);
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
        // How fast it plays, the slowest block, what was stood in for, and the
        // work of this thread for each second of sound.
        let run = |threads: usize| -> Result<(f64, f64, f64, f64)> {
            let haste = Haste::default();
            let mut g = Graph::new(&later, 0, false)?;
            g.pool = pool::Pool::offline(threads);
            g.play_live(&haste)?;
            let mut out = [[0.; 2]; BLOCK];
            let (mut slowest, mut frames) = (Duration::ZERO, 0);
            let (start, work) = (Instant::now(), pace::worked());
            loop {
                let one = Instant::now();
                let n = g.block(&mut out)?;
                // As in the program, nobody waits until the queue is full once.
                if frames >= io::bay::QUEUE {
                    slowest = slowest.max(one.elapsed());
                }
                if frames + n >= io::bay::QUEUE {
                    haste.live(false);
                }
                frames += n;
                if n < BLOCK {
                    break;
                }
            }
            let long = frames as f64 / RATE as f64;
            Ok((
                long / start.elapsed().as_secs_f64(),
                slowest.as_secs_f64() * 1e3,
                haste.strained() as f64 / (frames * 64) as f64,
                (pace::worked() - work).as_secs_f64() / long,
            ))
        };
        let (times, slowest, rough, _) = run(4)?;
        let (.., alone, work) = run(1)?;
        println!(
            "{mode:?}: {times:.1} times real time on 4 threads, slowest block {slowest:.1} ms of {:.1}, {:.2} % stood in for, planned in {:.0} ms, work of {work:.2} cores",
            BLOCK as f64 / RATE as f64 * 1e3,
            rough * 100.,
            planned.as_secs_f64() * 1e3,
        );
        assert_eq!(rough, alone, "{mode:?} depends on the threads");
        assert_eq!(rough, 0., "{mode:?} was not itself");
        if !cfg!(debug_assertions) {
            assert!(work < 3., "{mode:?} takes {work:.2} cores");
        }
    }
    Ok(())
}
