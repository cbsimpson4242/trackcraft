// SPDX-License-Identifier: GPL-3.0-or-later
//! Events that are stretched, that repeat or are left to chance, and that carry
//! curves for their track, all at once.
use super::{
    automation::{value_at, Param, Point, Shape},
    tests::render,
    *,
};
use crate::session::{
    carried::{Carry, Change, Trace},
    elastic::Edit,
    events::{Cross, Op, EDGE},
    notefx::Operators,
    stretch::{After, Knob, Mode, Progress},
    takes::Place,
    Clip,
};

const SLOW: bool = cfg!(debug_assertions);
const NEW: [Mode; 5] = [Mode::Mix, Mode::Voice, Mode::Light, Mode::Cycle, Mode::Hits];
const P: Place = Place::Clip(0);
const BEAT: u64 = 24_000;

fn made(frames: u64, wave: impl Fn(u64) -> f32) -> Result<Session> {
    let mut t = session::create("Song".into(), |w| {
        for i in 0..frames {
            w.write_sample(wave(i))?;
            w.write_sample(wave(i) * 0.5)?;
        }
        Ok(())
    })?;
    t.lane.volume = 1.;
    Ok(Session {
        master: 1.,
        tracks: vec![t],
        ..Session::default()
    })
}
fn sine(i: u64, hz: f64) -> f32 {
    (i as f64 * hz * std::f64::consts::TAU / RATE as f64).sin() as f32
}
/// A held sound with a hit on every beat.
fn song(i: u64) -> f32 {
    let t = (i % BEAT) as f32;
    sine(i, 220.) * 0.1 + 0.4 * (-t / 60.).exp() * (t * 0.35).cos()
}
/// One event of `len` frames in a mode, with settings that are not the usual.
fn one(mode: Mode, len: u64, more: &[Edit]) -> Result<Session> {
    let mut s = made(96_000, song)?;
    s.elastic(0, 0, Edit::Mode(mode))?;
    for e in more {
        s.elastic(0, 0, e.clone())?;
    }
    s.elastic(0, 0, Edit::Length(len))?;
    go(&mut s, &[], Op::Open)?;
    Ok(s)
}
fn go(s: &mut Session, picks: &[usize], op: Op) -> Result<Vec<usize>> {
    s.edit_events(0, P, picks, &op, &Progress::default())
}
/// Where the clip begins in its content.
fn zero(s: &Session) -> u64 {
    s.tracks[0].lane.clips[0].offset
}
fn list(s: &Session) -> &[Clip] {
    s.tracks[0].lane.clips[0].events().unwrap()
}
fn ops(change: impl FnOnce(&mut Operators)) -> Op {
    let mut o = Operators::default();
    change(&mut o);
    Op::Act(o)
}
fn left(s: &Session) -> Result<Vec<f32>> {
    Ok(render(s)?.into_iter().step_by(2).collect())
}
fn loud(x: &[f32]) -> f32 {
    x.iter().fold(0., |m, x| m.max(x.abs()))
}

#[test]
fn every_repeat_begins_the_stretched_sound_anew() -> Result<()> {
    const LEN: u64 = 144_000;
    // With the settings that are usual, and with a window and tails of its own.
    let own = [
        Edit::Knob(Knob::Length(100)),
        Edit::Knob(Knob::Blend(30)),
        Edit::Knob(Knob::Keep(50)),
        Edit::Knob(Knob::After(After::PingPong)),
    ];
    let usual = NEW.map(|m| (m, &[][..]));
    let more = [Mode::Cycle, Mode::Hits].map(|m| (m, &own[..]));
    let mut before: Vec<Vec<f32>> = vec![];
    for (mode, settings) in usual.into_iter().chain(more) {
        let mut s = one(mode, LEN, settings)?;
        let plain = left(&s)?;
        assert!(!before.contains(&plain), "{mode:?} sounds like another");
        before.push(plain.clone());
        go(&mut s, &[0], ops(|o| o.repeats = 4))?;
        let out = left(&s)?;
        let each = (LEN / 4) as usize;
        let edge = EDGE as usize + 2;
        for k in 0..4 {
            let own = &out[k * each + edge..(k + 1) * each - edge];
            let want = &plain[edge..each - edge];
            let apart = own.iter().zip(want).position(|(a, b)| (a - b).abs() > 1e-6);
            assert_eq!(apart, None, "{mode:?}, repeat {k}");
            assert!(loud(own) > 0.2);
        }
        // At a rate it is the same, on every second beat.
        go(&mut s, &[0], ops(|o| o.rate = 960))?;
        let out = left(&s)?;
        for k in 0..3 {
            let at = k * 48_000;
            let own = &out[at + edge..at + 48_000 - edge];
            assert!(own.iter().zip(&plain[edge..]).all(|(a, b)| (a - b).abs() < 1e-6));
        }
    }
    Ok(())
}

#[test]
fn repeats_have_the_tails_of_their_mode() -> Result<()> {
    // Twice as long, so that half of every slice is tail. A repeat is one and a
    // half slices of the first beat, so it ends in a tail.
    let tail = |after| -> Result<Vec<f32>> {
        let mut s = one(Mode::Hits, 192_000, &[Edit::Knob(Knob::Keep(50)), Edit::Knob(Knob::After(after))])?;
        go(&mut s, &[0], ops(|o| o.repeats = 4))?;
        left(&s)
    };
    let (fades, loops) = (tail(After::Fade)?, tail(After::Loop)?);
    for k in 0..4 {
        let at = |x: &[f32]| loud(&x[k * 48_000 + 36_000..k * 48_000 + 44_000]);
        assert!(at(&loops) > 0.05, "repeat {k}: {}", at(&loops));
        assert!(at(&fades) < at(&loops) / 2., "repeat {k}: {}", at(&fades));
    }
    Ok(())
}

#[test]
fn what_is_written_out_keeps_its_mode_and_settings() -> Result<()> {
    for (n, mode) in NEW.into_iter().enumerate() {
        let more = [
            Edit::Knob(Knob::Length(333)),
            Edit::Knob(Knob::Blend(60)),
            Edit::Knob(Knob::After(After::Hold)),
            Edit::Knob(Knob::Keep(45)),
            Edit::Sense(35),
            Edit::Fade(12),
        ];
        let mut s = one(mode, 120_000, &more)?;
        // Another mode behind it, with a crossfade between the two.
        let half = zero(&s) + 60_000;
        go(&mut s, &[0], Op::Split(vec![half], Some(Cross::default())))?;
        let other = NEW[(n + 1) % 5];
        go(&mut s, &[1], Op::Warp(vec![Edit::Mode(other)]))?;
        let styles: Vec<_> = list(&s).iter().map(|e| e.elastic.as_ref().unwrap().style()).collect();
        assert_eq!((styles[0].mode, styles[1].mode), (mode, other));
        go(&mut s, &[0], ops(|o| (o.repeats, o.ramp) = (3, -40)))?;
        go(&mut s, &[1], ops(|o| (o.rate, o.chance) = (240, 60)))?;
        let before = render(&s)?;
        s.write_out(0, P, None)?;
        assert!(render(&s)? == before, "{mode:?} sounds different");
        let all = list(&s);
        assert!(!s.tracks[0].lane.clips[0].acting() && all.len() > 4, "{}", all.len());
        for e in all {
            let style = e.elastic.as_ref().unwrap().style();
            assert!(styles.contains(&style), "{mode:?}: {style:?}");
        }
        let count = |m| all.iter().filter(|e| e.elastic.as_ref().unwrap().style().mode == m).count();
        assert_eq!(count(mode), 3);
        // Each of them can be stretched on by itself.
        go(&mut s, &[1], Op::Warp(vec![Edit::Pitch(100)]))?;
        s.check_whole()?;
    }
    Ok(())
}

fn trace(to: Param, amount: f32, points: &[(u64, f32)], len: u64) -> Trace {
    let shape = Shape::Linear;
    Trace {
        amount,
        points: points.iter().map(|p| Point::new(p.0, p.1, shape)).collect(),
        len,
        ..Trace::new(to, String::new())
    }
}
fn give(s: &mut Session, k: usize, all: Vec<Trace>) -> Result<()> {
    go(s, &[k], Op::Carry(Change::All(Carry::new(all, false)?)))?;
    Ok(())
}

#[test]
fn curves_run_in_the_time_of_the_event_and_not_of_its_source() -> Result<()> {
    // Down to nothing over a tick of the grid, a beat behind the attack.
    let shut = |s: &mut Session| {
        let points = [(0, 0.5), (480, 0.5), (490, 0.)];
        give(s, 0, vec![trace(Param::Volume, 1., &points, 1_920)])
    };
    for mode in NEW {
        for len in [72_000, 96_000, 192_000] {
            let mut s = one(mode, len, &[])?;
            shut(&mut s)?;
            let out = left(&s)?;
            let beat = BEAT as usize;
            assert!(loud(&out[beat - 2_000..beat - 100]) > 0.01, "{mode:?} at {len}");
            assert!(loud(&out[beat + 1_000..]) < 1e-6, "{mode:?} at {len}");
        }
        // Every attack starts it over.
        let mut s = one(mode, 144_000, &[])?;
        shut(&mut s)?;
        go(&mut s, &[0], ops(|o| o.repeats = 3))?;
        let out = left(&s)?;
        for k in 0..3 {
            let at = |a: usize, b: usize| loud(&out[k * 48_000 + a..k * 48_000 + b]);
            assert!(at(1_000, 23_000) > 0.05 && at(25_000, 47_000) < 1e-6, "{mode:?}, {k}");
        }
    }
    Ok(())
}

#[test]
fn an_events_own_pitch_and_formant_curves_reach_the_new_modes() -> Result<()> {
    let glide = |to: f32| {
        let all = [(0, 0.5), (96_000, to)];
        all.map(|(at, v)| Point::new(at, v, Shape::Linear)).to_vec()
    };
    for mode in NEW {
        let sung = |more: &[Edit]| -> Result<Vec<f32>> {
            let mut s = made(96_000, |i| sine(i, 220.) * 0.3 + sine(i, 440.) * 0.1)?;
            s.elastic(0, 0, Edit::Mode(mode))?;
            s.elastic(0, 0, Edit::Length(144_000))?;
            go(&mut s, &[], Op::Open)?;
            if !more.is_empty() {
                go(&mut s, &[0], Op::Warp(more.to_vec()))?;
            }
            // Together with a curve for the track, which leaves them alone.
            give(&mut s, 0, vec![trace(Param::Pan, 0.2, &[(0, 0.5), (960, 1.)], 960)])?;
            assert_eq!(list(&s)[0].len, 144_000);
            left(&s)
        };
        let plain = sung(&[])?;
        let bent = sung(&[Edit::Glide(glide(1.))])?;
        assert!(bent.iter().zip(&plain).any(|(a, b)| (a - b).abs() > 0.05), "{mode:?}");
        let shaped = [Mode::Mix, Mode::Voice].contains(&mode);
        let throat = sung(&[Edit::Throat(glide(1.))]);
        match shaped {
            true => assert!(throat? != plain, "{mode:?}"),
            // The others say so.
            false => assert!(throat.is_err(), "{mode:?}"),
        }
    }
    Ok(())
}

/// A constant sound that is turned around is what it was, so only the curve is
/// heard to turn.
#[test]
fn curves_turn_around_with_the_sound_of_their_event() -> Result<()> {
    const LEN: u64 = 72_000;
    let base = |t: Trace| -> Result<Session> {
        let mut s = made(LEN, |_| 0.5)?;
        s.tracks[0].lane.volume = 0.5;
        go(&mut s, &[], Op::Open)?;
        give(&mut s, 0, vec![t])?;
        Ok(s)
    };
    let hill = [(0, 0.5), (240, 1.), (600, 0.1)];
    let plain = trace(Param::Volume, 0.5, &hill, 1_440);
    let all = [
        plain.clone(),
        // Held for the second half of the event.
        Trace { len: 720, ..plain.clone() },
        // Three times and a bit.
        Trace { len: 430, loops: true, ..trace(Param::Volume, 0.5, &[(0, 0.2), (430, 0.9)], 430) },
        // On the clock of the wall.
        Trace {
            seconds: true,
            ..trace(Param::Volume, 0.5, &[(0, 0.1), (30_000, 0.8), (50_000, 0.3)], 60_000)
        },
    ];
    for (n, t) in all.into_iter().enumerate() {
        let mut s = base(t)?;
        let before = left(&s)?;
        go(&mut s, &[0], Op::Warp(vec![Edit::Reverse]))?;
        s.check_whole()?;
        let turned = left(&s)?;
        // Volume moves in steps of some frames. Around a jump there is more.
        let apart = |a: &[f32], b: &[f32]| {
            let far = a.iter().zip(b).filter(|(a, b)| (*a - *b).abs() > 0.004);
            far.count()
        };
        let edge = 200..LEN as usize - 200;
        let back: Vec<f32> = turned.iter().rev().copied().collect();
        let off = apart(&back[edge.clone()], &before[edge.clone()]);
        assert!(off < 1_000, "curve {n}: {off} frames");
        assert!(apart(&turned[edge.clone()], &before[edge.clone()]) > 10_000, "curve {n}");
        // Twice is as it was.
        go(&mut s, &[0], Op::Warp(vec![Edit::Reverse]))?;
        let off = apart(&left(&s)?[edge.clone()], &before[edge]);
        assert!(off < 1_000, "curve {n} twice: {off} frames");
    }
    assert_eq!(value_at(&[Point::new(0, 0.5, Shape::Linear)], 3.), Some(0.5));
    Ok(())
}

/// Every mode, crossfades, operators and curves in one song.
fn medley() -> Result<Session> {
    let mut s = Session {
        master: 1.,
        ..Session::default()
    };
    for (k, mode) in Mode::ALL.into_iter().enumerate() {
        let mut one = one(mode, 150_000, &[])?;
        let cuts = [50_000, 90_000].map(|x| zero(&one) + x).to_vec();
        let mut t = one.tracks.remove(0);
        t.lane.volume = 0.12;
        t.lane.pan = k as f64 / 8. - 0.5;
        s.tracks.push(t);
        let p = &Progress::default();
        let cut = Op::Split(cuts, Some(Cross::default()));
        s.edit_events(k, P, &[0], &cut, p)?;
        s.edit_events(k, P, &[1], &Op::Warp(vec![Edit::Mode(Mode::ALL[(k + 5) % 9])]), p)?;
        let acts = [
            ops(|o| o.repeats = 2 + k as u8),
            ops(|o| (o.rate, o.ramp, o.chance) = (120, -30, 75)),
            ops(|o| (o.cycles, o.mask, o.repeats) = (2, 0b01, 3)),
        ];
        for (e, act) in acts.into_iter().enumerate() {
            s.edit_events(k, P, &[e], &act, p)?;
        }
        let t = trace(Param::Volume, 0.3, &[(0, 0.2), (300, 1.), (480, 0.4)], 480);
        let carry = Carry::new(vec![Trace { loops: k % 2 == 0, ..t }], k % 3 == 0)?;
        s.edit_events(k, P, &[k % 3], &Op::Carry(Change::All(carry)), p)?;
    }
    s.play.seed = 3;
    s.check_whole()?;
    Ok(s)
}

#[test]
fn stretched_events_with_operators_and_curves_are_the_same_live_and_exported() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let s = medley()?;
    let path = dir.path().join("medley.tcs");
    s.save(&path, false)?;
    let again = Session::open(&path)?;
    let mut files = vec![];
    for (s, threads) in [(&s, 1), (&s, 2), (&s, 3), (&s, 4), (&s, 8), (&again, 8)] {
        let path = dir.path().join(format!("mix-{}.wav", files.len()));
        pool::FORCED.set(threads);
        let all = mastering::Options::default();
        let made = mastering::render(s, &path, all, &mastering::Progress::default());
        pool::FORCED.set(0);
        made?;
        files.push(std::fs::read(&path)?);
    }
    assert!(files.iter().all(|f| *f == files[0]));
    let file = hound::WavReader::new(&files[0][..])?.into_samples::<f32>();
    let file: Vec<f32> = file.collect::<Result<_, _>>()?;
    assert!(loud(&file) > 0.05);
    for threads in if SLOW { vec![1] } else { vec![1, 8] } {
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
        assert_eq!(apart, None, "{threads} threads");
    }
    Ok(())
}

/// Until the new sound is there, the old one goes on with all of its operators
/// and fades. Then the new one has them.
#[test]
fn operators_go_on_while_a_stretched_sound_takes_over() -> Result<()> {
    let song = |mode| -> Result<Session> {
        let mut s = one(mode, 192_000, &[])?;
        let cuts = [48_000, 96_000].map(|x| zero(&s) + x).to_vec();
        go(&mut s, &[0], Op::Split(cuts, Some(Cross::default())))?;
        go(&mut s, &[0], ops(|o| o.repeats = 3))?;
        // Never heard, so both that it is crossed with have plain edges there.
        go(&mut s, &[1], ops(|o| o.chance = 0))?;
        go(&mut s, &[2], ops(|o| o.rate = 240))?;
        Ok(s)
    };
    let old = song(Mode::Stretch)?;
    let whole = render(&old)?;
    let gap = &whole[(48_000 + 2_000) * 2..(96_000 - 2_000) * 2];
    assert!(loud(gap) == 0., "{}", loud(gap));
    for mode in NEW {
        let new = song(mode)?;
        for from in [20_000, 60_000, 110_000] {
            let mut graph = Graph::new(&old, from, false)?;
            let mut buf = [[0.; 2]; BLOCK];
            for n in 0..20 {
                graph.block(&mut buf)?;
                let at = (from as usize + n * BLOCK) * 2;
                let want = &whole[at..at + BLOCK * 2];
                // Smoothed settings settle first.
                let same = buf.as_flattened().iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-6);
                assert!(n < 4 || same, "the old sound from {from}, block {n}");
            }
            let mut next = Graph::new(&new, 0, false)?;
            next.adopt(&mut graph);
            let at = graph.cursor.position();
            next.cursor.seek(at).map_err(|_| anyhow!("Lost the place"))?;
            drop(graph);
            let want = render(&new)?;
            for n in 0..60 {
                next.block(&mut buf)?;
                let at = (at as usize + n * BLOCK) * 2;
                let same = buf.as_flattened() == &want[at..at + BLOCK * 2];
                assert!(n < 8 || same, "{mode:?} from {from}, block {n}");
            }
        }
    }
    Ok(())
}
