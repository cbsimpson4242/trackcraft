// SPDX-License-Identifier: GPL-3.0-or-later
//! Launched clips on tracks of the instrument collection. Their voices are
//! shared by everything a track plays, so a print has to steal, choke, glide
//! and take turns at the same frames.
use super::{notes::*, *};
use crate::audio::{
    instruments::{factory, zones, Kind, Patch},
    mastering, stems,
};
use session::{
    bank,
    notefx::{Chain, Device, Kind as Effect},
    Sequence,
};

fn tone(frames: usize, step: f64) -> Vec<f32> {
    (0..frames)
        .flat_map(|i| [(i as f64 * step).sin() as f32 * 0.4; 2])
        .collect()
}
/// How an instrument shares its voices.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Share {
    /// As its preset has it.
    Preset(usize),
    /// Three voices at most.
    Few,
    /// One voice that glides, struck again or not.
    Mono(bool),
}
const SHARES: [Share; 5] = [
    Share::Preset(0),
    Share::Few,
    Share::Mono(true),
    Share::Mono(false),
    Share::Preset(1),
];
fn patch(kind: Kind, share: Share) -> Patch {
    let mut all = factory(kind);
    let mut patch = match share {
        Share::Preset(i) => all.swap_remove(i % all.len()),
        _ => all.swap_remove(0),
    };
    let [mode, count, glide] = match share {
        Share::Preset(_) => return patch,
        Share::Few => [0., 3., 0.],
        Share::Mono(strike) => [if strike { 1. } else { 2. }, 8., 60.],
    };
    if kind == Kind::Drums {
        // Neighbours cut each other off, like hats do.
        (0..64).for_each(|i| assert!(patch.set(&format!("pad{:02}.choke", i + 1), 1.)));
        return patch;
    }
    let own = kind != Kind::Organ;
    for (id, value) in [("mode", mode), ("count", count), ("glide", glide)] {
        assert_eq!(patch.set(&format!("voice.{id}"), value), own, "{id}");
    }
    patch
}
/// Give a track an instrument of the collection. Its notes, clips and slots
/// stay as they are.
fn play_with(s: &mut Session, track: usize, kind: Kind, share: Share) -> Result<()> {
    let mut patch = patch(kind, share);
    let mut samples = vec![];
    if kind == Kind::Sampler {
        samples = vec![
            bank::keep(&tone(30_000, 0.03))?,
            bank::keep(&tone(9_000, 0.06))?,
        ];
        patch.zones = zones::map(&[("a A2".into(), 30_000), ("b A3".into(), 9_000)]);
        patch.zones[0].repeat = Some((8_000, 21_000));
        patch.zones[0].fade = 3_000;
        if share != Share::Few {
            // Both answer to every key, one after the other.
            for (i, z) in patch.zones.iter_mut().enumerate() {
                (z.low, z.high, z.turn) = (0, 127, i as u8 + 1);
            }
        }
    }
    let mut seq = s.tracks[track].sequence()?;
    seq.play_with(patch);
    s.reinstrument(track, seq, samples)
}

/// Notes with rests, for instruments that recall what came before them.
fn sparse(keys: &[u8]) -> Sequence {
    let mut seq = Sequence::new(120, 1);
    let note = |(i, &key): (usize, &u8)| note(i as u32 * 480 + 60, key, 120);
    seq.notes = keys.iter().enumerate().map(note).collect();
    // Something that has them played live, and changes none of them.
    seq.fx = Chain(vec![Device::new(Effect::Transpose)]);
    seq
}
fn left(s: &Session) -> Result<Vec<f32>> {
    Ok(render(s)?.into_iter().step_by(2).collect())
}
fn apart(a: &[f32], b: &[f32]) -> f32 {
    let gaps = a.iter().zip(b).map(|(a, b)| (a - b).abs());
    gaps.fold(0., f32::max)
}

#[test]
fn any_performance_on_new_instruments_prints_what_was_heard() -> Result<()> {
    // The Classic suite runs without optimization. One round of each is enough
    // there.
    let quick = cfg!(debug_assertions);
    for (k, kind) in Kind::ALL.into_iter().enumerate() {
        for (j, share) in SHARES.into_iter().enumerate() {
            if quick && j != k % SHARES.len() {
                continue;
            }
            let seed = (k * SHARES.len() + j) as u64;
            let mut n = 0;
            let mut any = |most: u64| {
                n += 1;
                session::notefx::hash(seed + 1_000, n) % most
            };
            // Effects on the first track, operators and groove on both, and a
            // third one that plays its stored audio.
            let mut s = full_stage()?;
            if seed % 3 == 1 {
                uneven(&mut s, seed % 2 == 1)?;
            }
            for track in 0..3 {
                play_with(&mut s, track, kind, share)?;
            }
            assert_random_play(
                &mut s,
                &mut any,
                &format!("{kind:?} {share:?}, seed {seed}"),
            )?;
        }
    }
    Ok(())
}

#[test]
fn a_launched_loop_on_a_new_instrument_sounds_like_the_clip_repeated() -> Result<()> {
    for kind in Kind::ALL {
        for share in [Share::Preset(0), Share::Mono(true)] {
            let mut s = stage(
                vec![(sparse(&[60, 52, 64, 57]), vec![Some(clip(0, FULL))])],
                4,
            )?;
            play_with(&mut s, 0, kind, share)?;
            let whole = left(&s)?;
            let mut rig = Rig::new(&s, 0, false)?;
            let tx = rig.tx.clone();
            rig.graph.open_with(Some((None, 0)), &tx);
            rig.run(whole.len() as u64)?;
            assert!(rig.heard[..whole.len()] == whole, "{kind:?} {share:?}");
            if share != Share::Preset(0) {
                continue;
            }
            // A new graph under the running clip finds the same voices.
            let mut rig = Rig::new(&s, 0, false)?;
            let tx = rig.tx.clone();
            rig.graph.open_with(Some((None, 0)), &tx);
            for at in [40_000, FULL + 1_000, 2 * FULL + 9_000] {
                rig.run(at)?;
                let at = rig.graph.cursor.position();
                let mut next = Graph::new(&s, 0, false)?;
                next.adopt(&mut rig.graph);
                next.cursor.seek(at).unwrap();
                rig.graph = next;
            }
            rig.run(whole.len() as u64)?;
            if kind != Kind::Sampler {
                let gap = apart(&rig.heard, &whole);
                assert!(gap < 2e-5, "{kind:?} after a new graph: {gap}");
            }
        }
    }
    Ok(())
}

#[test]
fn glides_and_turns_start_over_where_a_print_starts_them_over() -> Result<()> {
    // Nothing sounds for a while before the loop point, and yet the next note
    // would glide from the last one, or take the other sample.
    let slots = vec![
        Some(clip(0, FULL)),
        Some(with(clip(0, FULL), |c| c.legato = true)),
        Some(with(clip(0, FULL), |c| {
            (c.next, c.plays) = (Some(After::First), 2);
        })),
    ];
    for (kind, share) in [
        (Kind::Polysynth, Share::Mono(true)),
        (Kind::Fm, Share::Mono(false)),
        (Kind::Sampler, Share::Preset(0)),
        (Kind::Sampler, Share::Mono(true)),
    ] {
        let two = vec![
            (sparse(&[72, 48, 67]), slots.clone()),
            (sparse(&[]), vec![]),
        ];
        let mut s = stage(two, 4)?;
        // Three bars of rest, longer than anything can ring.
        s.tracks[0].lane.clips.truncate(1);
        play_with(&mut s, 0, kind, share)?;
        if share != Share::Preset(0) {
            let mut seq = s.tracks[0].sequence()?;
            seq.patch.as_mut().unwrap().set("voice.glide", 200.);
            let bank = s.tracks[0].bank.clone();
            s.reinstrument(0, seq, bank)?;
        }
        for (what, plan) in [
            // Three laps of the arrangement, and a launch across another two.
            ("laps", vec![(9 * FULL + 9_000, Command::Press(0, 0))]),
            (
                "legato",
                vec![
                    (1_000, Command::Press(0, 0)),
                    // Taken over in a rest, and in the middle of a note.
                    (2 * FULL + 40_000, Command::Press(0, 1)),
                    (4 * FULL + 5_000, Command::Press(0, 0)),
                    (5 * FULL + 6_000, Command::Press(0, 1)),
                ],
            ),
            (
                "chain",
                vec![
                    (500, Command::Press(0, 2)),
                    (6 * FULL + 77, Command::Halt(None)),
                    (7 * FULL + 7_000, Command::Return(None)),
                ],
            ),
        ] {
            for cycle in [true, false] {
                let mut rig = Rig::new(&s, 0, cycle)?;
                for (at, c) in &plan {
                    rig.run(*at)?;
                    rig.send(match c {
                        Command::Press(i, j) => Command::Press(*i, *j),
                        Command::Halt(i) => Command::Halt(*i),
                        Command::Return(i) => Command::Return(*i),
                        _ => unreachable!(),
                    });
                }
                rig.run(18 * FULL)?;
                let end = rig.heard.len() as u64;
                assert_prints(&s, &rig, end, cycle, &format!("{kind:?} {share:?} {what}"))?;
            }
        }
    }
    Ok(())
}

#[test]
fn a_print_on_new_instruments_exports_bounces_and_splits_alike() -> Result<()> {
    let mut s = full_stage()?;
    for (i, kind) in [Kind::Polysynth, Kind::Drums, Kind::Sampler]
        .into_iter()
        .enumerate()
    {
        play_with(&mut s, i, kind, Share::Preset(0))?;
    }
    let mut rig = Rig::new(&s, 0, false)?;
    for (at, c) in [
        (3_000, Command::Launch(None, Some(0))),
        (110_000, Command::Press(0, 1)),
        (170_000, Command::Press(1, 2)),
        (260_000, Command::Press(2, 4)),
        (300_000, Command::Return(Some(1))),
    ] {
        rig.run(at)?;
        rig.send(c);
    }
    rig.run(400_000)?;
    let printed = assert_prints(&s, &rig, 400_000, false, "mix")?;
    let dir = tempdir()?;
    let floats = |path: &Path| -> Result<Vec<f32>> {
        let wav = WavReader::open(path)?;
        Ok(wav.into_samples().collect::<hound::Result<_>>()?)
    };
    let path = dir.path().join("mix.wav");
    export(&printed, &path)?;
    let mix = floats(&path)?;
    let end = 400_000.min(mix.len() / 2);
    for n in 0..end {
        let gap = (mix[n * 2] - rig.heard[n]).abs();
        assert!(gap < 2e-5, "exported frame {n}: {gap}");
    }
    let folder = dir.path().join("a.stems");
    stems::write(&printed, &folder)?;
    let mut sum = vec![0f32; mix.len()];
    for f in std::fs::read_dir(&folder)? {
        let path = f?.path();
        if path.extension().is_some_and(|x| x == "wav") {
            let stem = floats(&path)?;
            sum.iter_mut().zip(stem).for_each(|(a, b)| *a += b);
        }
    }
    let whole = render(&printed)?;
    assert!(apart(&sum, &whole) < 1e-4, "{}", apart(&sum, &whole));
    // A bounced track sounds like the track alone.
    let mut alone = printed.clone();
    alone.tracks.truncate(1);
    alone.tracks[0].lane.mute = false;
    let t = mastering::bounce(&printed, 0)?;
    let bounced = session::sequence::read_frames(&t.media.path, 0, t.media.frames)?;
    let gap = apart(&bounced, &render(&alone)?);
    assert!(gap < 1e-4, "bounced: {gap}");
    Ok(())
}

#[test]
fn turned_knobs_and_new_notes_reach_a_launched_instrument_without_a_step() -> Result<()> {
    let mut seq = Sequence::new(120, 1);
    seq.notes = vec![note(0, 45, session::BAR - 100), note(960, 57, 480)];
    seq.fx = Chain(vec![Device::new(Effect::Echo)]);
    for share in [Share::Preset(0), Share::Mono(false)] {
        let mut s = stage(vec![(seq.clone(), vec![Some(clip(0, FULL)), None])], 1)?;
        play_with(&mut s, 0, Kind::Organ, share)?;
        let send = |rig: &mut Rig, old: &Session, new: &Session| -> Result<()> {
            let bank = performance::Bank::new(0, Some(&old.tracks[0]), &new.tracks[0], new)?;
            rig.send(Command::Bank(Box::new(bank)));
            Ok(())
        };
        let (mut p, mut out) = (Rig::new(&s, 0, false)?, Rig::new(&s, 0, false)?);
        for rig in [&mut p, &mut out] {
            rig.send(Command::Press(0, 0));
            rig.run(20_000)?;
        }
        // Another name leaves the notes alone.
        let old = s.clone();
        s.edit_slot(0, 0, |c| c.set_cue(|c| c.name = "Verse".into()))?;
        send(&mut p, &old, &s)?;
        for rig in [&mut p, &mut out] {
            rig.run(30_000)?;
        }
        assert!(p.heard == out.heard);
        // An added note joins, and all others go on as they were.
        let old = s.clone();
        s.add_notes(0, &[note(1_440, 69, 120)])?;
        send(&mut p, &old, &s)?;
        for rig in [&mut p, &mut out] {
            rig.run(2 * FULL)?;
        }
        let new = 72_000;
        let gap = apart(&p.heard[..new], &out.heard[..new]);
        assert!(gap < 1e-4, "{gap}");
        let differ =
            |a: usize| (0..3_000).any(|n| (p.heard[a + n] - out.heard[a + n]).abs() > 0.02);
        assert!(differ(new) && differ(new + FULL as usize));
        // The held key goes on under a new level.
        turn_knobs(&mut p, &mut s, send)?;
        assert_eq!(p.events().iter().filter(|e| !e.hard).count(), 0);
    }
    Ok(())
}
fn turn_knobs(
    p: &mut Rig,
    s: &mut Session,
    send: impl Fn(&mut Rig, &Session, &Session) -> Result<()>,
) -> Result<()> {
    let from = p.heard.len() as u64 + 10_000;
    p.run(from)?;
    let from = p.heard.len();
    let loud = |x: &[f32]| (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt();
    let old = s.clone();
    let mut seq = s.tracks[0].sequence()?;
    let patch = seq.patch.as_mut().unwrap();
    let level = patch.get("out.level").unwrap();
    assert!(patch.set("out.level", level - 12.));
    s.resequence(0, seq, session::Voice::Saw, 0)?;
    send(p, &old, s)?;
    p.run(from as u64 + 20_000)?;
    let (before, after) = (
        loud(&p.heard[from - 8_000..from]),
        loud(&p.heard[from + 2_000..from + 10_000]),
    );
    assert!(before > 0.01, "{before}");
    assert!((after / before - 0.25).abs() < 0.05, "{before} {after}");
    let calm = steepest(&p.heard[from - 8_000..from]);
    let turn = steepest(&p.heard[from - 100..from + 2_000]);
    assert!(turn < calm * 1.5 + 0.01, "{turn} after {calm}");
    // A choice of another instrument crosses over as well.
    let old = s.clone();
    play_with(s, 0, Kind::Fm, Share::Preset(0))?;
    send(p, &old, s)?;
    p.run(from as u64 + 80_000)?;
    assert!(loud(&p.heard[from + 30_000..from + 60_000]) > 0.001);
    Ok(())
}
