// SPDX-License-Identifier: GPL-3.0-or-later
//! Stretch modes as the engine plays them: live, exported, on any number of
//! threads, in events, and while they are changed.
use super::{tests::render, *};
use crate::session::{
    elastic::Edit,
    events::{Cross, Op},
    stretch::{Knob, Mode, Progress},
    takes::Place,
};

const SLOW: bool = cfg!(debug_assertions);

/// A chord with a hit on every beat.
fn song(frames: u64) -> Result<Session> {
    let mut s = Session {
        master: 1.,
        ..Session::default()
    };
    let mut t = session::create("Song".into(), |w| {
        for i in 0..frames {
            let t = (i % 24_000) as f32;
            let at = |hz: f64| (i as f64 * hz * std::f64::consts::TAU / RATE as f64).sin() as f32;
            let hum = at(220.) * 0.05 + at(331.) * 0.04;
            let hit = 0.4 * (-t / 60.).exp() * (t * 0.35).cos();
            w.write_sample(hum + hit)?;
            w.write_sample(hum * 0.6 + hit * 0.5)?;
        }
        Ok(())
    })?;
    t.lane.volume = 1.;
    s.tracks.push(t);
    Ok(s)
}
pub(super) fn steepest(x: &[f32]) -> f32 {
    let step = |k: usize| {
        let side: Vec<f32> = x.iter().skip(k).step_by(2).copied().collect();
        side.windows(2)
            .fold(0f32, |m, w| m.max((w[1] - w[0]).abs()))
    };
    step(0).max(step(1))
}
fn play(graph: &mut Graph, blocks: usize, out: &mut Vec<f32>) -> Result<()> {
    let mut buf = [[0.; 2]; BLOCK];
    for _ in 0..blocks {
        let n = graph.block(&mut buf)?;
        out.extend(buf[..n].iter().flatten());
    }
    Ok(())
}

/// From one graph to the next in the middle of a held sound, between hits.
#[test]
fn a_mode_changes_while_it_plays_without_a_click() -> Result<()> {
    let hum = |mode: Mode| -> Result<Session> {
        let mut s = song(96_000)?;
        let mut t = session::create("Hum".into(), |w| {
            for i in 0..96_000u64 {
                let at = |hz: f64| (i as f64 * hz * std::f64::consts::TAU / RATE as f64).sin();
                let x = (at(220.) * 0.3 + at(331.) * 0.2) as f32;
                w.write_sample(x)?;
                w.write_sample(x)?;
            }
            Ok(())
        })?;
        t.lane.volume = 1.;
        s.tracks = vec![t];
        s.elastic(0, 0, Edit::Mode(mode))?;
        s.elastic(0, 0, Edit::Length(130_000))?;
        Ok(s)
    };
    let own = steepest(&render(&hum(Mode::Stretch)?)?);
    let mut loudest = 0f32;
    for from in Mode::ALL {
        for to in Mode::ALL {
            if from == to || SLOW && from != Mode::Stretch {
                continue;
            }
            let (a, b) = (hum(from)?, hum(to)?);
            let mut graph = Graph::new(&a, 40_000, false)?;
            let mut out = vec![];
            play(&mut graph, 20, &mut out)?;
            let mut next = Graph::new(&b, 0, false)?;
            next.adopt(&mut graph);
            let at = graph.cursor.position();
            next.cursor
                .seek(at)
                .map_err(|_| anyhow!("Lost the place"))?;
            drop(graph);
            play(&mut next, 20, &mut out)?;
            // The change itself, and nothing around it.
            let seam = 20 * BLOCK * 2;
            let step = steepest(&out[seam - 200..seam + 600]);
            assert!(step < own * 2., "{from:?} to {to:?}: {}", step / own);
            loudest = loudest.max(step / own);
            // After a moment it is the new sound alone.
            let whole = render(&b)?;
            let from = (at as usize + 2 * BLOCK) * 2;
            let now = seam + 2 * BLOCK * 2;
            assert!(out[now..] == whole[from..from + out.len() - now], "{to:?}");
        }
    }
    println!("Largest step while modes change: {loudest:.2} times that of the sound");
    Ok(())
}

/// One song with every mode in clips and in events, crossfaded, on a ramp.
fn medley() -> Result<Session> {
    let mut s = song(192_000)?;
    let track = s.tracks[0].clone();
    s.tracks.clear();
    for (k, mode) in Mode::ALL.into_iter().enumerate() {
        let mut t = track.clone();
        t.lane.volume = 0.12;
        t.lane.pan = k as f64 / 8. - 0.5;
        s.tracks.push(t);
        s.elastic(k, 0, Edit::Mode(mode))?;
        s.elastic(k, 0, Edit::Knob(Knob::Keep(70)))?;
        if k % 2 == 0 {
            let place = Place::Clip(0);
            let p = &Progress::default();
            s.edit_events(k, place, &[], &Op::Open, p)?;
            let zero = s.tracks[k].lane.clips[0].offset;
            let cut = Op::Split(vec![zero + 70_000, zero + 120_000], Some(Cross::default()));
            s.edit_events(k, place, &[0], &cut, p)?;
            let mut other = vec![Edit::Mode(Mode::ALL[(k + 5) % 9])];
            if Mode::ALL[(k + 5) % 9] != Mode::Raw {
                other.push(Edit::Pitch(300));
            }
            s.edit_events(k, place, &[1], &Op::Warp(other), p)?;
        } else {
            s.elastic(k, 0, Edit::Length(150_000 + 9_001 * k as u64))?;
        }
    }
    Ok(s)
}

#[test]
fn every_mode_is_the_same_live_and_exported_on_any_number_of_threads() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let s = medley()?;
    let path = |n: usize| dir.path().join(format!("{n}.wav"));
    let mut files = vec![];
    for threads in [1, 2, 3, 4, 8] {
        pool::FORCED.set(threads);
        let all = mastering::Options::default();
        let made = mastering::render(&s, &path(threads), all, &mastering::Progress::default());
        pool::FORCED.set(0);
        made?;
        files.push(std::fs::read(path(threads))?);
    }
    assert!(files.iter().all(|f| *f == files[0]));
    let file = hound::WavReader::open(path(1))?.into_samples::<f32>();
    let file: Vec<f32> = file.collect::<Result<_, _>>()?;
    assert!(file.iter().fold(0f32, |m, x| m.max(x.abs())) < 1.);
    for threads in [1, 2, 3, 4, 8] {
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
    // Saved, it is the same song.
    let project = dir.path().join("medley.tcs");
    s.save(&project, false)?;
    assert!(render(&Session::open(&project)?)? == render(&s)?);
    Ok(())
}

/// Where a hit sits on a beat it stays there, whatever the mode costs: all of
/// it is made ahead, so that no mode comes late.
#[test]
fn hits_on_the_grid_stay_on_it_in_every_mode() -> Result<()> {
    for mode in Mode::ALL {
        let mut s = song(192_000)?;
        s.elastic(0, 0, Edit::Mode(mode))?;
        if mode == Mode::Grain {
            // This one holds what is marked.
            for k in 1..8 {
                s.elastic(0, 0, Edit::Add(k * 24_000))?;
            }
        }
        // From 120 to 100 BPM: a beat every 28800 frames.
        s.elastic(0, 0, Edit::Length(230_400))?;
        let x = render(&s)?;
        for k in 1..8 {
            let beat = k * 28_800;
            let near = &x[(beat - 600) * 2..(beat + 600) * 2];
            let at = near.chunks_exact(2).position(|f| f[0].abs() > 0.2);
            let at = at.with_context(|| format!("{mode:?}: no hit"))? as i64 - 600;
            assert!(at.abs() <= 8, "{mode:?}: {at} frames off beat {k}");
        }
    }
    Ok(())
}

/// Two events of different modes that lie on each other for a moment.
#[test]
fn events_of_different_modes_cross_without_a_seam() -> Result<()> {
    let hum = |i: u64| {
        let at = |hz: f64| (i as f64 * hz * std::f64::consts::TAU / RATE as f64).sin();
        (at(220.) * 0.3 + at(331.) * 0.2) as f32
    };
    for (k, mode) in Mode::ALL.into_iter().enumerate() {
        let mut s = song(96_000)?;
        s.tracks = vec![session::create("Hum".into(), |w| {
            for i in 0..96_000 {
                w.write_sample(hum(i))?;
                w.write_sample(hum(i))?;
            }
            Ok(())
        })?];
        s.tracks[0].lane.volume = 1.;
        let p = &Progress::default();
        let own = steepest(&render(&s)?);
        s.edit_events(0, Place::Clip(0), &[], &Op::Open, p)?;
        let zero = s.tracks[0].lane.clips[0].offset;
        let cut = Op::Split(vec![zero + 48_000], Some(Cross::default()));
        s.edit_events(0, Place::Clip(0), &[0], &cut, p)?;
        let edits = |m: Mode| vec![Edit::Mode(m), Edit::Knob(Knob::Length(300))];
        let other = Mode::ALL[(k + 4) % 9];
        s.edit_events(0, Place::Clip(0), &[0], &Op::Warp(edits(mode)), p)?;
        s.edit_events(0, Place::Clip(0), &[1], &Op::Warp(edits(other)), p)?;
        let x = render(&s)?;
        let step = steepest(&x[2000..x.len() - 2000]);
        assert!(step < own * 2., "{mode:?} to {other:?}: {}", step / own);
    }
    Ok(())
}
