// SPDX-License-Identifier: GPL-3.0-or-later
//! Whole renders of tracks with note effects, operators and groove.
use super::*;
use crate::audio::{mastering, stems, tests::render, Graph, Playback};
use session::{
    notefx::{arp, Chain, Device, Groove, Kind, Occurrence, Operators, Play},
    sequence::read_frames,
    sequence_track, Clip, Instrument, Note, Sample, BAR, STEP,
};
use std::fs;

fn note(tick: u32, key: u8, len: u32) -> Note {
    Note {
        tick,
        key,
        len,
        velocity: 100,
        expression: Default::default(),
        ops: Default::default(),
    }
}
/// One bar at 120 BPM, 96000 frames.
fn phrase() -> Sequence {
    let mut seq = Sequence::new(120, 1);
    seq.notes = vec![
        note(0, 57, 700),
        note(0, 60, 700),
        note(0, 64, 700),
        note(960, 62, 960),
        note(960, 65, 480),
    ];
    seq
}
/// The phrase with random and time-based effects, played `plays` times.
fn busy(plays: u64) -> Result<Session> {
    let mut seq = phrase();
    seq.seed = 9;
    seq.notes[3].ops.chance = 60;
    seq.notes[4].ops.repeats = 3;
    seq.notes[1].ops = Operators {
        cycles: 2,
        mask: 0b01,
        ..Default::default()
    };
    seq.fx = Chain(vec![
        Device::new(Kind::Humanize).with(0, 30),
        Device::new(Kind::Arpeggiator).with(arp::MODE, 5),
        Device::new(Kind::Echo),
    ]);
    session(seq, plays)
}
fn session(seq: Sequence, plays: u64) -> Result<Session> {
    let mut s = Session::default();
    s.tracks.push(sequence_track(
        "Lead".into(),
        seq,
        session::Voice::Saw,
        10,
        &[],
    )?);
    repeat(&mut s, plays);
    Ok(s)
}
fn repeat(s: &mut Session, plays: u64) {
    let clip = s.tracks[0].lane.clips[0].clone();
    s.tracks[0].lane.clips = (0..plays)
        .map(|i| Clip {
            start: i * clip.len,
            ..clip.clone()
        })
        .collect();
}
/// Render from a frame, `cycle` included.
fn from(s: &Session, start: u64, frames: usize, cycle: bool) -> Result<Vec<f32>> {
    let mut graph = Graph::new(s, start, cycle)?;
    let mut pcm = vec![];
    let mut buf = [[0.; 2]; BLOCK];
    while pcm.len() < frames * 2 {
        let n = graph.block(&mut buf)?;
        if n == 0 {
            break;
        }
        pcm.extend(buf[..n].iter().flatten().copied());
    }
    pcm.truncate(frames * 2);
    Ok(pcm)
}
fn apart(a: &[f32], b: &[f32]) -> f32 {
    assert_eq!(a.len(), b.len());
    a.iter()
        .zip(b)
        .fold(0., |most, (a, b)| f32::max(most, (a - b).abs()))
}
fn energy(x: &[f32]) -> f32 {
    x.iter().map(|v| v * v).sum()
}
fn floats(path: &Path) -> Result<Vec<f32>> {
    let wav = WavReader::open(path)?;
    Ok(wav.into_samples().collect::<hound::Result<_>>()?)
}

#[test]
fn live_voices_match_the_rendered_audio() -> Result<()> {
    let ramp: Vec<f32> = (0..18_000).map(|i| (i % 200) as f32 / 400.).collect();
    for kind in [Instrument::Synth, Instrument::Drums, Instrument::Sampler] {
        let mut seq = phrase();
        seq.instrument = kind;
        seq.osc_mix = 30;
        seq.notes[0].expression.slide = 300;
        seq.notes[1].expression.pan = -40;
        // An effect that changes nothing.
        seq.fx = Chain(vec![Device::new(Kind::Transpose)]);
        let source: &[f32] = if kind == Instrument::Sampler {
            seq.sample = Some(Sample {
                len: 9000,
                root: 60,
            });
            &ramp
        } else {
            &[]
        };
        let t = sequence_track("A".into(), seq, session::Voice::Saw, 25, source)?;
        let mut s = Session {
            tracks: vec![t],
            ..Default::default()
        };
        assert!(Notes::prepare(&s, &s.tracks[0], false, s.sections().into())?.is_some());
        let live = render(&s)?;
        assert!(energy(&live) > 10.);
        // The same audio, played as a file.
        s.tracks[0].lane.sequence = None;
        let file = render(&s)?;
        // The file also fades over its last ten milliseconds.
        let end = live.len() - 960;
        // Voices are added in another order, which rounds differently.
        let most = apart(&live[..end], &file[..end]);
        assert!(most < 1e-4, "{kind:?}: {most}");
    }
    Ok(())
}

#[test]
fn effects_sound_like_the_same_notes_written_out() -> Result<()> {
    let mut seq = phrase();
    seq.notes = vec![note(0, 60, 960), note(0, 64, 960), note(960, 62, 960)];
    seq.notes[2].ops.repeats = 4;
    let mut spelled = seq.clone();
    seq.fx = Chain(vec![
        Device::new(Kind::Arpeggiator).with(arp::GATE, 100),
        Device::new(Kind::Chord).with(2, 12).with(3, 60),
    ]);
    let steps = |i: u32| -> u8 {
        if i < 8 {
            [60, 64][i as usize % 2]
        } else {
            62
        }
    };
    spelled.notes = (0..16)
        .flat_map(|i| {
            let at = |up, velocity| Note {
                velocity,
                ..note(i * STEP, steps(i) + up, STEP)
            };
            [at(0, 100), at(4, 100), at(12, 60)]
        })
        .collect();
    let live = render(&session(seq, 1)?)?;
    let file = render(&session(spelled, 1)?)?;
    let end = live.len() - 960;
    let most = apart(&live[..end], &file[..end]);
    assert!(energy(&live) > 10. && most < 1e-4, "{most}");
    Ok(())
}

#[test]
fn stored_audio_stays_as_written_and_is_not_processed() -> Result<()> {
    let mut s = busy(2)?;
    let mut seq = s.tracks[0].sequence()?;
    let path = s.tracks[0].media.path.clone();
    // Effects, operators and seeds need no new audio.
    seq.fx.0.pop();
    seq.seed = 77;
    seq.notes[0].ops.mute = true;
    s.resequence(0, seq.clone(), session::Voice::Saw, 10)?;
    assert_eq!(s.tracks[0].media.path, path);
    assert_eq!(s.tracks[0].sequence()?, seq);
    let error = s.warp(0, 0, 30_000, 31_000).unwrap_err().to_string();
    assert!(error.contains("Bounce"), "{error}");
    let fit = session::elastic::Edit::Length(100_000);
    assert!(s.elastic(0, 0, fit).is_err());
    seq.fx = Chain::default();
    seq.notes
        .iter_mut()
        .for_each(|n| n.ops = Default::default());
    s.resequence(0, seq, session::Voice::Saw, 10)?;
    assert!(s.written(0).is_ok());
    s.play.groove.on = true;
    assert!(s.written(0).is_err());
    Ok(())
}

#[test]
fn playback_export_stems_and_bounce_agree() -> Result<()> {
    let s = busy(3)?;
    let first = render(&s)?;
    assert!(first == render(&s)?, "a second render differs");
    // Later plays make other choices, so this is not one loop three times.
    let bar = 96_000 * 2;
    assert!(apart(&first[..bar], &first[bar..2 * bar]) > 0.01);

    let (mut p, mut speaker) = Playback::prepare(&s, 0, false, RATE, 0)?;
    let mut heard = vec![];
    while !p.done() {
        let mut data = [0f32; 512];
        while speaker.rx.slots() < 256 && !speaker.rx.is_abandoned() {
            thread::yield_now();
        }
        speaker.fill(&mut data);
        heard.extend(data);
    }
    p.stop()?;
    assert!(heard[..first.len()] == first, "playback differs");

    let dir = tempfile::tempdir()?;
    let mix = dir.path().join("mix.wav");
    crate::audio::export(&s, &mix)?;
    assert!(floats(&mix)? == first, "export differs");
    let mut two = s.clone();
    two.tracks.insert(0, two.tracks[0].clone());
    let folder = dir.path().join("mix.stems");
    stems::write(&two, &folder)?;
    let stem = floats(&folder.join("02 Lead.wav"))?;
    assert!(apart(&stem, &first) < 1e-6, "stem differs");
    // A bounce moves the track to a session of its own.
    let mut bounced = two.clone();
    bounced.tracks = vec![mastering::bounce(&two, 1)?];
    assert!(apart(&render(&bounced)?, &first) < 1e-6, "bounce differs");

    // Reopening changes nothing, a new seed does.
    let path = dir.path().join("a.tcs");
    s.save(&path, false)?;
    let mut opened = Session::open(&path)?;
    assert!(render(&opened)? == first);
    assert_eq!(opened.tracks[0].lane, s.tracks[0].lane);
    opened.play.seed += 1;
    assert!(render(&opened)? != first);
    Ok(())
}

#[test]
fn seeks_and_loop_wraps_land_in_the_right_state() -> Result<()> {
    let s = busy(4)?;
    let whole = render(&s)?;
    let end = s.end();
    // On, just before and after a repeat, in an echo tail, and in the middle.
    for start in [
        1, 47_777, 95_999, 96_000, 96_001, 100_000, 192_000, 240_123, 370_000,
    ] {
        let rest = from(&s, start, usize::MAX / 4, false)?;
        assert!(rest == whole[start as usize * 2..], "seek to {start}");
    }
    let mut twice = whole[250_000 * 2..].to_vec();
    twice.extend(&whole);
    twice.extend(&whole[..100_000]);
    let looped = from(&s, 250_000, twice.len() / 2, true)?;
    assert_eq!(end, 384_000);
    assert!(looped == twice, "a loop wrap changed the notes");
    Ok(())
}

#[test]
fn echo_tails_cross_repeats_and_gaps() -> Result<()> {
    let mut seq = Sequence::new(120, 1);
    // The last note of the bar, with echoes half a second apart.
    seq.notes = vec![note(1800, 60, 100)];
    seq.fx = Chain(vec![Device::new(Kind::Echo).with(0, 2).with(1, 11)]);
    let mut s = session(seq, 2)?;
    s.tracks[0].lane.clips[1].start = 96_000 * 2;
    let x = render(&s)?;
    let at = |frame: usize| energy(&x[frame * 2..(frame + 2000) * 2]);
    // 1800 ticks are 90000 frames; the echoes follow at 114000 and 138000.
    assert!(at(91_000) > 1. && at(114_500) > 0.2 && at(138_500) > 0.1);
    assert_eq!(at(125_000), 0.);
    // A fade out takes its tail with it.
    s.tracks[0].lane.clips[0].fade_out = Some((90_000, 96_000));
    let x = render(&s)?;
    assert_eq!(energy(&x[96_000 * 2..190_000 * 2]), 0.);
    Ok(())
}

#[test]
fn a_split_clip_sounds_like_a_whole_one() -> Result<()> {
    let mut s = busy(2)?;
    let whole = render(&s)?;
    assert!(s.tracks[0].split(0, 30_000));
    assert!(s.tracks[0].split(2, 150_001));
    assert_eq!(s.tracks[0].lane.clips.len(), 4);
    assert!(render(&s)? == whole);
    // Without its first half the arpeggio starts at the cut.
    s.tracks[0].lane.clips[0].silent = true;
    let cut = render(&s)?;
    assert_eq!(energy(&cut[..30_000 * 2]), 0.);
    assert!(energy(&cut[30_000 * 2..34_000 * 2]) > 1.);
    Ok(())
}

#[test]
fn conditions_follow_repeats_in_the_arrangement_and_in_a_launched_slot() -> Result<()> {
    let mut seq = Sequence::new(120, 1);
    let when = |tick, key, ops| Note {
        ops,
        ..note(tick, key, STEP)
    };
    let ops = Operators::default();
    seq.notes = vec![
        when(
            0,
            60,
            Operators {
                occurrence: Occurrence::First,
                ..ops
            },
        ),
        when(
            480,
            60,
            Operators {
                cycles: 3,
                mask: 0b100,
                ..ops
            },
        ),
        when(
            960,
            60,
            Operators {
                occurrence: Occurrence::Fill,
                ..ops
            },
        ),
    ];
    let mut s = session(seq, 6)?;
    s.play.fill = 4;
    // Which of the three notes each bar plays.
    let bars = |x: &[f32], first: usize| -> Vec<[bool; 3]> {
        (0..5)
            .map(|b| {
                [0, 24_000, 48_000].map(|at| {
                    let at = first + b * 96_000 + at;
                    energy(&x[at * 2..(at + 4000) * 2]) > 0.5
                })
            })
            .collect()
    };
    let x = render(&s)?;
    let (y, n) = (true, false);
    let arranged = [[y, n, n], [n, n, n], [n, y, n], [n, n, y], [n, n, n]];
    assert_eq!(bars(&x, 0), arranged);

    // Launched at bar two, the slot counts from there.
    s.quantum = 0;
    let mut g = Graph::new(&s, 0, false)?;
    let (tx, _rx) = mpsc::channel();
    let mut pcm = vec![];
    let mut buf = [[0.; 2]; BLOCK];
    while pcm.len() < 6 * 96_000 * 2 {
        if pcm.len() == 96_000 * 2 {
            g.queue(None, Some(0), &tx);
        }
        let n = g.block(&mut buf)?;
        pcm.extend(buf[..n].iter().flatten().copied());
    }
    let launched = [[y, n, n], [n, n, n], [n, y, y], [n, n, n], [n, n, n]];
    assert_eq!(bars(&pcm, 96_000), launched);
    Ok(())
}

#[test]
fn launching_ends_held_notes_but_lets_echoes_ring() -> Result<()> {
    let mut seq = Sequence::new(120, 1);
    seq.notes = vec![note(0, 60, BAR)];
    seq.fx = Chain(vec![
        Device::new(Kind::Latch),
        Device::new(Kind::Echo).with(0, 1).with(1, 11),
    ]);
    let mut s = session(seq, 4)?;
    s.quantum = 0;
    s.tracks[0].lane.slots = Some(vec![None; 16]);
    let mut empty = s.tracks[0].lane.clips[0].clone();
    empty.silent = true;
    s.tracks[0].lane.slots.as_mut().unwrap()[1] = Some(empty);
    let mut g = Graph::new(&s, 0, false)?;
    let (tx, _rx) = mpsc::channel();
    let mut pcm = vec![];
    let mut buf = [[0.; 2]; BLOCK];
    while pcm.len() < 180_000 * 2 {
        if pcm.len() == 128 * BLOCK * 2 {
            g.queue(None, Some(1), &tx);
        }
        let n = g.block(&mut buf)?;
        pcm.extend(buf[..n].iter().flatten().copied());
    }
    let at = |frame: usize| energy(&pcm[frame * 2..(frame + 1000) * 2]);
    // Launched at frame 32768. The echo runs from 24000 to 56768.
    assert!(at(30_000) > 1. && at(45_000) > 0.5 && at(55_000) > 0.5);
    assert_eq!(at(60_000), 0.);
    assert_eq!(at(120_000), 0.);
    Ok(())
}

#[test]
fn hosted_and_modular_instruments_get_the_same_notes() -> Result<()> {
    let s = busy(3)?;
    let play = |hosted: bool, start: u64| -> Result<Vec<(u64, u8, u8)>> {
        let t = &s.tracks[0];
        let mut n = Notes::prepare(&s, t, hosted, s.sections().into())?.unwrap();
        let mut out = vec![];
        let mut dst = [0f32; BLOCK * 2];
        let mut at = start;
        while at < s.end() {
            let end = (at + BLOCK as u64).min(s.end());
            n.begin(at, at == start);
            for c in &t.lane.clips {
                let (a, b) = (at.max(c.start), end.min(c.end()));
                if a < b {
                    n.clip(c, a, b, c.offset + a - c.start, None)?;
                }
            }
            n.finish(end);
            out.extend(n.events.iter().map(|e| (at + e.0 as u64, e.1, e.2)));
            assert!(n.events.iter().all(|e| at + (e.0 as u64) < end));
            assert!(n.events.is_sorted_by_key(|e| e.0));
            if !hosted {
                n.render(&mut dst[..(end - at) as usize * 2]);
            }
            at = end;
        }
        Ok(out)
    };
    let hosted = play(true, 0)?;
    assert!(hosted.len() > 100);
    assert!(hosted == play(false, 0)?);
    // No key is ever struck twice without a release between.
    let mut down = [false; 128];
    for &(_, key, velocity) in &hosted {
        assert_ne!(down[key as usize], velocity > 0);
        down[key as usize] = velocity > 0;
    }
    // After a seek the held keys come first, and then the same notes.
    let start = 97_000;
    let late = play(true, start)?;
    let held = late.iter().take_while(|e| e.0 == start).count();
    let tail: Vec<_> = hosted.iter().filter(|e| e.0 > start).copied().collect();
    let ons = |all: &[(u64, u8, u8)]| -> Vec<_> {
        all.iter().filter(|e| e.2 > 0).copied().collect::<Vec<_>>()
    };
    assert!(held > 0);
    assert_eq!(ons(&late[held..]), ons(&tail));

    // A modular patch hears the effects too.
    let mut patched = s.clone();
    patched.tracks[0].lane.modular = crate::audio::modular::Patch::preset(0);
    patched.tracks[0].lane.modular.enabled = true;
    let one = render(&patched)?;
    patched.tracks[0].lane.sequence.as_mut().unwrap().fx = Chain::default();
    assert!(render(&patched)? != one);
    Ok(())
}

#[test]
fn a_neutral_track_still_plays_its_rendered_audio() -> Result<()> {
    let mut seq = phrase();
    let mut d = Device::new(Kind::Arpeggiator);
    d.on = false;
    seq.fx = Chain(vec![d]);
    let mut s = session(seq, 2)?;
    let live = |s: &Session| -> Result<bool> {
        Ok(Notes::prepare(s, &s.tracks[0], false, s.sections().into())?.is_some())
    };
    assert!(!live(&s)?);
    let plain = render(&s)?;
    s.play.groove.on = true;
    assert!(live(&s)? && render(&s)? != plain);
    // Every clip, or the whole track, can opt out.
    s.tracks[0].lane.clips[0].straight = true;
    let half = render(&s)?;
    let bar = 96_000 * 2;
    assert!(apart(&half[..bar - 960], &plain[..bar - 960]) < 1e-5);
    assert!(apart(&half[bar..], &plain[bar..]) > 0.1);
    s.tracks[0].lane.sequence.as_mut().unwrap().straight = true;
    assert!(!live(&s)? && render(&s)? == plain);
    Ok(())
}

#[test]
fn groove_moves_attacks_by_the_shuffle_and_survives_a_bounce() -> Result<()> {
    let mut seq = Sequence::new(120, 1);
    seq.instrument = Instrument::Drums;
    seq.release = 10;
    seq.notes = (0..16).map(|i| note(i * STEP, 37, 60)).collect();
    let mut s = session(seq, 1)?;
    s.tracks[0].lane.swing = 0;
    s.play.groove = Groove {
        on: true,
        shuffle: 40,
        ..Default::default()
    };
    // First sound at or after a frame.
    let onset = |x: &[f32], from: usize| {
        let at = x[from * 2..].iter().position(|v| v.abs() > 1e-4);
        from + at.unwrap() / 2
    };
    let check = |x: &[f32]| {
        for pair in 0..8 {
            let at = pair * 12_000;
            assert!(onset(x, at.max(1) - 1) - at < 20);
            // Forty percent of 6000 frames late.
            let late = onset(x, at + 8_300);
            assert!((8_400..8_420).contains(&(late - at)), "{late}");
        }
    };
    check(&render(&s)?);
    let t = mastering::bounce(&s, 0)?;
    check(&read_frames(&t.media.path, 0, t.media.frames)?);
    Ok(())
}

/// A pattern from an earlier build and its conversion to a sequence.
#[test]
fn turning_a_step_pattern_into_a_sequence_keeps_its_sound() -> Result<()> {
    let notes = vec![
        (0, 48, 90),
        (0, 60, 90),
        (1, 60, 40),
        (3, 64, 80),
        (7, 67, 127),
        (15, 72, 100),
    ];
    for voice in [
        session::Voice::Sine,
        session::Voice::Triangle,
        session::Voice::Saw,
        session::Voice::Square,
    ] {
        for (bpm, swing) in [(120, 0), (127, 30), (61, 55)] {
            let mut s = Session::default();
            s.tracks
                .push(session::synth(bpm, notes.clone(), voice, swing)?);
            let before = render(&s)?;
            let seq = s.tracks[0].sequence()?;
            s.resequence(0, seq, voice, swing)?;
            assert!(s.tracks[0].lane.sequence.is_some());
            let after = render(&s)?;
            // Saw and square edges may move by one sample of rounding.
            let steps = before.windows(3).map(|w| (w[2] - w[0]).abs());
            let edge = steps.fold(0f32, f32::max) + 0.002;
            assert!(apart(&before, &after) <= edge, "{voice:?} at {bpm}");
            let diff: Vec<_> = before.iter().zip(&after).map(|(a, b)| a - b).collect();
            let share = energy(&diff) / energy(&before);
            assert!(share < 2e-3, "{voice:?} at {bpm}: {share}");
            // The quiet between notes stays exactly as long.
            let quiet = |x: &[f32]| x.iter().filter(|v| v.abs() < 1e-6).count();
            let (a, b) = (quiet(&before) as f32, quiet(&after) as f32);
            assert!((a - b).abs() < a * 0.002 + 40., "{a} {b}");

            // Playing it live for a groove keeps the envelope as well.
            s.play.groove = Groove {
                on: true,
                shuffle: 0,
                accent: 1,
                accent_rate: 120,
                ..Default::default()
            };
            assert!(Notes::prepare(&s, &s.tracks[0], false, s.sections().into())?.is_some());
            let live = render(&s)?;
            assert!(apart(&live, &after) < 0.02);
        }
    }
    // A longer note next to it leaves the others alone.
    let mut s = Session::default();
    s.tracks.push(session::synth(
        120,
        vec![(0, 60, 90)],
        session::Voice::Sine,
        0,
    )?);
    let before = render(&s)?;
    let mut seq = s.tracks[0].sequence()?;
    seq.notes.push(note(480, 67, 360));
    s.resequence(0, seq, session::Voice::Sine, 0)?;
    let after = render(&s)?;
    assert!(apart(&before[..24_000 * 2], &after[..24_000 * 2]) < 1e-3);
    assert_eq!(energy(&after[6_000 * 2..24_000 * 2]), 0.);
    assert!(energy(&after[24_000 * 2..42_000 * 2]) > 10.);
    Ok(())
}

#[test]
fn projects_without_these_settings_keep_their_format() -> Result<()> {
    // The settings a track had before, as an earlier build wrote them.
    let old = r#"{"meter":4,"markers":[],"quantum":1,"bus_gain":1.0,"extra_groups":[],"bpm":120,"master":0.8,"tracks":[[{"name":"Old","clips":[{"start":0,"offset":0,"len":96000,"fade_in":null,"fade_out":null,"silent":false}],"volume":0.75,"pan":0.0,"mute":false,"solo":false,"fx":"Dry","cutoff":2400.0,"voice":"Saw","swing":10,"sequence":{"osc_mix":0,"osc_interval":0,"fm":0,"bpm":120,"bars":1,"notes":[{"tick":0,"key":60,"len":480,"velocity":100,"expression":{"pan":0,"cents":0,"slide":0,"pressure":0}}],"instrument":"Synth","attack":2,"release":40,"sample":null}},BYTES]]}"#;
    let mut seq = Sequence::new(120, 1);
    seq.notes = vec![note(0, 60, 480)];
    let mut made = session(seq, 1)?;
    made.tracks[0].lane.name = "Old".into();
    let audio = fs::read(&made.tracks[0].media.path)?;
    let header = old.replace("BYTES", &audio.len().to_string());
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("old.tcs");
    let mut file = b"TCSTUD01".to_vec();
    file.extend((header.len() as u64).to_le_bytes());
    file.extend(header.as_bytes());
    file.extend(&audio);
    fs::write(&path, file)?;
    let opened = Session::open(&path)?;
    assert_eq!(opened.tracks[0].lane, made.tracks[0].lane);
    assert_eq!(opened.play, Play::default());
    assert!(render(&opened)? == render(&made)?);
    // Saving it adds nothing an earlier build would refuse.
    let again = dir.path().join("again.tcs");
    opened.save(&again, false)?;
    let bytes = fs::read(&again)?;
    let size = u64::from_le_bytes(bytes[8..16].try_into()?) as usize;
    let new: serde_json::Value = serde_json::from_slice(&bytes[16..16 + size])?;
    let old: serde_json::Value = serde_json::from_str(&header)?;
    let lane = |v: &serde_json::Value| v["tracks"][0][0].clone();
    assert!(new.get("play").is_none());
    assert_eq!(lane(&new)["sequence"], lane(&old)["sequence"]);
    assert_eq!(lane(&new)["clips"], lane(&old)["clips"]);
    // Settings out of range are refused.
    let damage: [fn(&mut Session); 6] = [
        |s| s.play.fill = 3,
        |s| s.play.groove.shuffle = 90,
        |s| s.play.groove.rate = 0,
        |s| {
            s.tracks[0].lane.sequence.as_mut().unwrap().notes[0]
                .ops
                .repeats = 0
        },
        |s| {
            s.tracks[0].lane.sequence.as_mut().unwrap().notes[0]
                .ops
                .cycles = 9
        },
        |s| {
            let mut d = Device::new(Kind::Echo);
            d.values[0] = 1000;
            s.tracks[0].lane.sequence.as_mut().unwrap().fx = Chain(vec![d]);
        },
    ];
    for (i, damage) in damage.into_iter().enumerate() {
        let mut bad = opened.clone();
        damage(&mut bad);
        let path = dir.path().join(format!("bad{i}.tcs"));
        bad.save(&path, false)?;
        assert!(Session::open(&path).is_err(), "case {i}");
    }
    Ok(())
}

/// The fixture synthesizer from the plugin tests: each held key adds its
/// velocity on the left.
#[test]
fn a_hosted_instrument_plays_through_the_effects() -> Result<()> {
    let dir = tempfile::tempdir()?;
    crate::audio::plugins::use_config(&dir.path().join("config"));
    let path = dir.path().join("Synth.clap");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/plugins/gain_clap.c");
    let built = std::process::Command::new("cc")
        .args(["-std=c11", "-O1", "-shared", "-fPIC", "-DSYNTH=0"])
        .arg(source)
        .arg("-o")
        .arg(&path)
        .status()?;
    assert!(built.success());
    let mut seq = Sequence::new(120, 1);
    seq.notes = vec![note(0, 60, 480)];
    seq.notes[0].velocity = 127;
    seq.fx = Chain(vec![
        Device::new(Kind::Arpeggiator).with(arp::GATE, 50),
        Device::new(Kind::Echo).with(0, 1).with(1, 11).with(2, 50),
    ]);
    let mut s = session(seq, 1)?;
    s.tracks[0].lane.swing = 0;
    s.tracks[0].lane.plugin = Some(crate::audio::plugins::Plugin::approve(&path)?);
    let whole = render(&s)?;
    let on = |frame: usize| whole[frame * 2];
    // The fixture reports 17 frames of latency that it does not have.
    // Steps of 6000 frames that last 3000, echoed once at half the level.
    let level = on(20);
    assert!(level > 0.1);
    for step in 0..4 {
        for (at, want) in [(20, level), (2_960, level), (3_010, 0.), (5_960, 0.)] {
            assert!((on(step * 6_000 + at) - want).abs() < 1e-6);
            let echo = on(24_000 + step * 6_000 + at);
            assert!((echo - want * 64. / 127.).abs() < 1e-6, "{echo} {want}");
        }
    }
    assert_eq!(on(48_100), 0.);
    let start = 13_000;
    let rest = from(&s, start, usize::MAX / 4, false)?;
    assert!(apart(&rest, &whole[start as usize * 2..]) < 1e-6);
    Ok(())
}

/// Put a curve that moves on every setting of the built-in instrument.
fn automate(s: &mut Session, track: usize) -> Result<usize> {
    use automation::{list, store, Owner, Param, Point, Shape};
    let owner = Owner::Track(track);
    let tones: Vec<_> = list(s, owner)
        .into_iter()
        .filter(|p| matches!(p, Param::Instrument(_)))
        .collect();
    for (i, p) in tones.iter().enumerate() {
        let shift = i as f32 * 0.05;
        let points = vec![
            Point::new(0, 0.1 + shift, Shape::Linear),
            Point::new(40_000, 0.6 - shift, Shape::Hold),
            Point::new(70_000, 0.3 + shift, Shape::Curve(0.5)),
            Point::new(250_000, 0.55, Shape::Linear),
        ];
        store(s, owner, p, points)?;
    }
    Ok(tones.len())
}
fn of_kind(kind: Instrument) -> Result<Session> {
    let mut seq = phrase();
    seq.instrument = kind;
    seq.osc_mix = 30;
    seq.fm = 10;
    seq.osc_interval = 7;
    seq.release = 90;
    seq.notes[0].expression.slide = 300;
    let ramp: Vec<f32> = (0..18_000).map(|i| (i % 200) as f32 / 400.).collect();
    let source: &[f32] = if kind == Instrument::Sampler {
        let (len, root) = (9000, 60);
        seq.sample = Some(Sample { len, root });
        &ramp
    } else {
        &[]
    };
    let t = sequence_track("A".into(), seq, session::Voice::Saw, 25, source)?;
    let mut s = Session {
        tracks: vec![t],
        ..Default::default()
    };
    repeat(&mut s, 2);
    Ok(s)
}

#[test]
fn moving_settings_reach_notes_with_and_without_effects() -> Result<()> {
    use automation::{read, store, Owner, Param, Point, Shape, Tone};
    let (at, sound) = (Owner::Track(0), Session::resequence);
    for kind in [Instrument::Synth, Instrument::Drums, Instrument::Sampler] {
        let mut s = of_kind(kind)?;
        let still = render(&s)?;
        assert!(automate(&mut s, 0)? >= 1);
        assert!(apart(&render(&s)?, &still) > 0.01, "{kind:?} did not move");
        assert!(s.written(0).is_err());
        // An effect that changes nothing hands the notes to the other player,
        // wherever on the curves the clip stands.
        for start in [0, 40_010] {
            let mut written = s.clone();
            written.tracks[0].lane.clips.truncate(1);
            written.tracks[0].lane.clips[0].start = start;
            let mut played = written.clone();
            let mut seq = s.tracks[0].sequence()?;
            seq.fx = Chain(vec![Device::new(Kind::Transpose)]);
            sound(&mut played, 0, seq, session::Voice::Saw, 25)?;
            let (written, played) = (render(&written)?, render(&played)?);
            // Written notes also fade over the last ten milliseconds of a bar.
            let end = written.len() - 960;
            let most = apart(&played[..end], &written[..end]);
            assert!(most < 1e-4, "{kind:?} at {start}: {most}");
        }
        // Curves that stand still at the setting sound like no curves.
        s.tracks[0].lane.curves.clear();
        let plain = render(&s)?;
        for t in [Tone::Attack, Tone::Release, Tone::Interval, Tone::PhaseMod] {
            let param = Param::Instrument(t);
            if let Some(v) = read(&s, at, &param) {
                store(&mut s, at, &param, vec![Point::new(0, v, Shape::Linear)])?;
            }
        }
        let most = apart(&render(&s)?, &plain);
        assert!(most < 1e-3, "{kind:?} standing still: {most}");
    }
    Ok(())
}

#[test]
fn automated_tracks_with_effects_agree_everywhere() -> Result<()> {
    use automation::{list, store, Owner, Param, Point, Shape};
    let mut s = busy(3)?;
    let plain = render(&s)?;
    s.play.groove.on = true;
    s.play.groove.shuffle = 40;
    s.tracks[0].lane.chain = vec![session::Device::new(session::Fx::Drive)];
    assert_eq!(automate(&mut s, 0)?, 5);
    let at = Owner::Track(0);
    let drive = list(&s, at)
        .into_iter()
        .find(|p| matches!(p, Param::Insert { .. }))
        .context("No drive")?;
    let line = |a, x, b, y| {
        vec![
            Point::new(a, x, Shape::Linear),
            Point::new(b, y, Shape::Hold),
        ]
    };
    store(&mut s, at, &drive, line(0, 0.1, 200_000, 0.6))?;
    // One clip has a curve of its own for the instrument.
    let own = Owner::Clip(0, 1);
    let release = Param::Instrument(automation::Tone::Release);
    store(&mut s, own, &release, line(100_000, 0.6, 180_000, 0.1))?;

    let first = render(&s)?;
    assert!(first == render(&s)?, "a second render differs");
    assert!(apart(&first, &plain) > 0.01);
    let (p, mut speaker) = Playback::prepare(&s, 0, false, RATE, 0)?;
    let mut heard = vec![];
    while !p.done() {
        let mut data = [0f32; 512];
        while speaker.rx.slots() < 256 && !speaker.rx.is_abandoned() {
            thread::yield_now();
        }
        speaker.fill(&mut data);
        heard.extend(data);
    }
    let mut p = p;
    p.stop()?;
    let limited: Vec<_> = first.iter().map(|x| x.clamp(-1., 1.)).collect();
    assert!(heard[..first.len()] == limited, "playback differs");

    let dir = tempfile::tempdir()?;
    let mix = dir.path().join("mix.wav");
    crate::audio::export(&s, &mix)?;
    assert!(floats(&mix)? == first, "export differs");
    let mut two = s.clone();
    two.tracks.insert(0, two.tracks[0].clone());
    let folder = dir.path().join("mix.stems");
    stems::write(&two, &folder)?;
    let stem = floats(&folder.join("02 Lead.wav"))?;
    assert!(apart(&stem, &first) < 1e-6, "stem differs");
    let mut bounced = two.clone();
    bounced.tracks = vec![mastering::bounce(&two, 1)?];
    // Printed notes have nothing left to follow, and may be processed.
    assert!(bounced.written(0).is_ok() && bounced.tracks[0].lane.curves.is_empty());
    let most = apart(&render(&bounced)?, &first);
    assert!(most < 1e-6, "bounce differs: {most}");

    // Curves are crossed softly after a jump, and are the same from there on.
    for start in [1, 47_777, 96_000, 100_003, 192_000, 240_123] {
        let rest = from(&s, start, usize::MAX / 4, false)?;
        let settled = 2 * 64;
        let most = apart(&rest[settled..], &first[start as usize * 2 + settled..]);
        assert!(most < 1e-4, "seek to {start}: {most}");
    }
    let path = dir.path().join("a.tcs");
    s.save(&path, false)?;
    let opened = Session::open(&path)?;
    assert_eq!(opened.tracks[0].lane, s.tracks[0].lane);
    assert!(render(&opened)? == first);
    Ok(())
}
