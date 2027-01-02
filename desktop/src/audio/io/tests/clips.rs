// SPDX-License-Identifier: GPL-3.0-or-later
//! Gear that is played by clips with notes of their own: over and over, linked,
//! one on top of another, and from slots. The measure is the same music written
//! out by hand, and what the readers of notes tell.
use super::{gear::note, volts::*, *};
use crate::{
    audio::{
        automation::{self as auto, Curve, Owner, Param, Point, Shape},
        clip_tests::{readers, told, winding},
        midiout::letters::Why,
    },
    session::clips::Looping,
};
use sound::Kind;

const FULL: u64 = 24_000;

/// Pitch, gate and velocity on outputs 5 to 7, without a pause between notes.
fn synth() -> Module {
    let all = [
        ("Pitch to", to(4)),
        ("Gate to", to(5)),
        ("Velocity to", to(6)),
        ("Full scale", 5.),
        ("Gate volts", 5.),
    ];
    made(Kind::VoltSynth, 4, &all)
}
fn knob() -> Module {
    made(Kind::VoltOut, 5, &[("Volts to", to(3)), ("Range", 1.)])
}
fn send() -> Module {
    made(Kind::MidiControl, 6, &[("At most", 1_000.)])
}
fn value(kind: Kind, module: u16) -> Param {
    Param::Module {
        module,
        kind,
        param: 0,
    }
}
/// What a song sends to these outputs from its first frame on.
fn sent(s: &Session, outs: &[usize], frames: usize) -> Result<Vec<Vec<f32>>> {
    let d = taped(8, 2, 256);
    let at = heard(&d, s, 0, false, frames + 20_000)?;
    let cut = |c: &usize| wire(&d, *c)[at..at + frames].to_vec();
    Ok(outs.iter().map(cut).collect())
}
fn letters(s: &Session, from: u64, cycle: bool, frames: i64) -> Result<Vec<(i64, Vec<u8>)>> {
    let d = taped(2, 2, 256);
    let rig = d.rig();
    let p = Playback::on(&rig, s, from, cycle, None, Default::default())?;
    d.run(frames as usize + 20_000);
    let all = p.clock().board.letters().into_iter().map(|x| x.1);
    let own = all.filter(|l| matches!(l.why, Why::State { .. }) && l.at < frames);
    Ok(own.map(|l| (l.at, l.bytes.get().to_vec())).collect())
}

/// The gate goes up where a note begins and the pitch is that of the note, in
/// every round of a clip, in linked ones and where clips overlap.
#[test]
fn volts_follow_the_notes_of_clips() -> Result<()> {
    let (mut a, mut b) = (readers::clips(false)?, readers::plain(false)?);
    for s in [&mut a, &mut b] {
        s.tracks[0].lane.sound = chain(vec![synth()]);
    }
    let frames = 7 * FULL as usize;
    let (x, y) = (sent(&a, &[4, 5, 6], frames)?, sent(&b, &[4, 5, 6], frames)?);
    assert!(x == y, "clips send something else than their notes by hand");
    // The same along a curve of the tempo, each on the frame of its note.
    winding(&mut a)?;
    let notes = told(&a.tracks[0]);
    let end = notes.iter().map(|n| n.1).max().context("no notes")?;
    let x = sent(&a, &[4, 5], end as usize + 1_000)?;
    let gates: Vec<_> = pulses(&x[1]);
    assert_eq!(gates.len(), notes.len());
    for ((from, len), n) in gates.iter().zip(&notes) {
        assert_eq!((*from as u64, (from + len) as u64), (n.0, n.1));
        let pitch = (n.2 as f32 - 36.) / 12. / 5.;
        assert!((x[0][*from] - pitch).abs() < 1e-5, "{} {}", n.2, x[0][*from]);
    }
    Ok(())
}

/// A clip in a slot plays the gear as it does in the arrangement.
#[test]
fn volts_follow_a_clip_that_is_launched() -> Result<()> {
    let mut s = readers::clips(false)?;
    s.tracks[0].lane.sound = chain(vec![synth()]);
    s.slot_clip((0, 0), 0, 0)?;
    s.tidy_phrases()?;
    let frames = 5 * FULL as usize;
    let d = taped(8, 2, 256);
    let rig = d.rig();
    let p = Playback::on(&rig, &s, 0, false, Some((Some(0), 0)), Default::default())?;
    d.run(frames + 20_000);
    let at = zero(&p);
    let (pitch, gate) = (wire(&d, 4), wire(&d, 5));
    let all: Vec<usize> = starts(&gate[at..at + frames]);
    // Four beats around and around, for as long as nobody stops it.
    let want: Vec<usize> = (0..20).map(|n| n * 6_000).collect();
    assert_eq!(all, want);
    for (n, from) in all.iter().enumerate() {
        let want = (48. + (n % 4) as f32 - 36.) / 12. / 5.;
        assert!((pitch[at + from] - want).abs() < 1e-5, "{n}");
    }
    Ok(())
}

/// Curves of a clip go around with its loop and win over the lane above it,
/// for a voltage and for a controller alike.
#[test]
fn curves_of_clips_move_voltages_and_controllers() -> Result<()> {
    let mut s = readers::clips(false)?;
    let l = &mut s.tracks[0].lane;
    l.sound = chain(vec![knob(), send()]);
    l.sound.modules[0].params[0] = 0.75;
    let line = |param: Param| Curve {
        param,
        label: String::new(),
        points: vec![
            Point::new(0, 0.25, Shape::Hold),
            Point::new(FULL / 2, 1., Shape::Hold),
        ],
    };
    // Three rounds of one bar.
    l.clips[0].curves = vec![line(value(Kind::VoltOut, 5)), line(value(Kind::MidiControl, 6))];
    s.check_whole()?;
    let volts = sent(&s, &[3], 7 * FULL as usize)?.remove(0);
    let ends = s.tracks[0].clip_ends()[0];
    assert!(ends >= 2 * FULL);
    // Steps are crossed in sixty-four frames, from one of sixteen on.
    let still = |n: u64| (100..FULL / 2 - 20).contains(&(n % (FULL / 2)));
    for n in (0..ends - 20).filter(|n| still(*n)) {
        let want = if n % FULL < FULL / 2 { 0.25 } else { 1. };
        assert!((volts[n as usize] - want).abs() < 1e-4, "{n} {}", volts[n as usize]);
    }
    let got = letters(&s, 0, false, ends as i64 - 20)?;
    let mut want = vec![];
    for round in 0..ends.div_ceil(FULL) {
        want.push((round * FULL, 32));
        want.push((round * FULL + FULL / 2, 127));
    }
    want.retain(|w| w.0 < ends - 20);
    let got: Vec<_> = got.iter().map(|(at, b)| (*at as u64, b[2])).collect();
    assert_eq!(got.len(), want.len(), "{got:?}");
    for (g, w) in got.iter().zip(&want) {
        assert!(g.0.abs_diff(w.0) <= 16 && g.1.abs_diff(w.1) <= 1, "{g:?} {w:?}");
    }
    Ok(())
}

/// Programs, with their bank, and songs are called up by the curve of a clip in
/// every round of its loop, and by the lane above it where no clip is. The same
/// one is not called up twice.
#[test]
fn curves_of_clips_and_lanes_choose_programs_and_songs() -> Result<()> {
    let mut s = readers::clips(false)?;
    s.tracks[0].lane.sound = chain(vec![
        made(Kind::MidiProgram, 5, &[("Bank", 1.), ("Bank high", 3.)]),
        made(Kind::MidiSong, 6, &[]),
    ]);
    let of = |n: u8| f32::from(n) / 127.;
    let both = [value(Kind::MidiProgram, 5), value(Kind::MidiSong, 6)];
    for param in &both {
        let line = vec![Point::new(0, of(70), Shape::Hold)];
        auto::store(&mut s, Owner::Track(0), param, line)?;
    }
    let l = &mut s.tracks[0].lane;
    l.clips.truncate(1);
    l.clips[0].curves = both
        .into_iter()
        .map(|param| Curve {
            param,
            label: String::new(),
            points: vec![
                Point::new(0, of(9), Shape::Hold),
                Point::new(FULL / 2, of(39), Shape::Hold),
            ],
        })
        .collect();
    s.tidy_phrases()?;
    s.check_whole()?;
    let ends = s.tracks[0].clip_ends()[0];
    // The song goes on behind the clip.
    let rest = readers::plain(false)?.tracks.remove(0);
    s.tracks.push(rest);
    s.tracks[1].lane.clips[0].start = ends + FULL;
    let got = letters(&s, 0, false, ends as i64 + FULL as i64)?;
    let mut want = vec![];
    for round in 0..ends.div_ceil(FULL) {
        want.push((round * FULL, 9));
        want.push((round * FULL + FULL / 2, 39));
    }
    want.retain(|w| w.0 < ends);
    want.push((ends, 70));
    let program = |n: u8| vec![0xb0, 0, 3, 0xc0, n];
    let song = |n: u8| vec![0xf3, n];
    for (kind, make) in [(0xb0, &program as &dyn Fn(u8) -> Vec<u8>), (0xf3, &song)] {
        let own: Vec<_> = got.iter().filter(|x| x.1[0] == kind).collect();
        assert_eq!(own.len(), want.len(), "{got:?}");
        for (g, w) in own.iter().zip(&want) {
            assert!((g.0 as u64).abs_diff(w.0) <= 64 && g.1 == make(w.1), "{g:?} {w:?}");
        }
    }
    Ok(())
}

/// Where a clip is moved with the automation above it, what the gear is sent
/// moves by as much.
#[test]
fn what_gear_is_sent_goes_along_with_a_clip() -> Result<()> {
    let mut s = readers::plain(false)?;
    s.use_phrases(0)?;
    let l = &mut s.tracks[0].lane;
    l.clips[0].len = FULL;
    l.sound = chain(vec![knob(), send()]);
    for param in [value(Kind::VoltOut, 5), value(Kind::MidiControl, 6)] {
        let line = vec![
            Point::new(0, 0., Shape::Hold),
            Point::new(6_000, 0.5, Shape::Hold),
            Point::new(18_000, 1., Shape::Hold),
            Point::new(FULL - 1, 0., Shape::Hold),
        ];
        auto::store(&mut s, Owner::Track(0), &param, line)?;
    }
    s.strands.follow = true;
    let mut moved = s.clone();
    moved.move_clips_along(&[(0, 0)], FULL as i64 * 2, Some, false)?;
    let by = FULL as usize * 2;
    let frames = by + FULL as usize - 100;
    let (a, b) = (sent(&s, &[3], frames)?, sent(&moved, &[3], frames)?);
    assert!(a[0][6_200] > 0.4 && b[0][6_200] == 0.);
    for n in 100..FULL as usize - 200 {
        assert!((a[0][n] - b[0][n + by]).abs() < 1e-5, "{n}");
    }
    let told = |s: &Session| letters(s, 0, false, frames as i64);
    let (a, b) = (told(&s)?, told(&moved)?);
    let steps = |all: &[(i64, Vec<u8>)], by: i64| -> Vec<(i64, u8)> {
        let all = all.iter().filter(|x| x.1[2] > 0);
        all.map(|x| (x.0 - by, x.1[2])).collect()
    };
    assert_eq!(steps(&a, 0), steps(&b, by as i64));
    assert_eq!(steps(&a, 0).len(), 2);
    Ok(())
}

/// A loop of a clip is no jump of the song. A clock goes on, and a voltage that
/// comes in moves on evenly, which it also does over the ends of the
/// arranger's loop.
#[test]
fn a_loop_of_a_clip_is_no_jump_for_gear() -> Result<()> {
    let clock = made(Kind::VoltClock, 7, &[("Clock to", to(3)), ("Reset to", to(7)), ("Reset at", 1.)]);
    let midi = made(Kind::MidiClock, 8, &[]);
    let mut s = readers::clips(false)?;
    s.tracks[0].lane.sound = chain(vec![clock, midi]);
    let mut plain = readers::plain(false)?;
    plain.tracks[0].lane.sound = s.tracks[0].lane.sound.clone();
    let frames = 6 * FULL as usize;
    let (a, b) = (sent(&s, &[3, 7], frames)?, sent(&plain, &[3, 7], frames)?);
    assert!(a == b);
    // It is told of the start and of nothing else.
    assert_eq!(starts(&a[1]), [0]);
    let halts = |s: &Session| -> Result<usize> {
        let d = taped(2, 2, 256);
        let rig = d.rig();
        let p = Playback::on(&rig, s, 0, false, None, Default::default())?;
        d.run(frames);
        let all = p.clock().board.letters();
        Ok(all.iter().filter(|x| x.1.why == Why::Halt).count())
    };
    assert_eq!(halts(&s)?, halts(&plain)?);
    Ok(())
}

/// An export has the mix without any of the voltages, and that is the mix that
/// is heard with them.
#[test]
fn a_song_with_gear_that_is_only_sent_to_sounds_as_it_is_exported() -> Result<()> {
    let mut s = readers::clips(false)?;
    let mut other = s.tracks[0].clone();
    other.lane.name = "Gear".into();
    other.lane.sound = chain(vec![synth(), send()]);
    s.tracks[0].lane.sound = chain(vec![knob()]);
    s.tracks.push(other);
    s.check_whole()?;
    // Nothing comes back, so no pass in real time is needed.
    assert!(bay::needs(&s).is_empty());
    let file = mix(&s)?;
    assert!(file.iter().any(|f| f[0].abs() > 1e-2));
    let d = taped(8, 2, 256);
    let at = heard(&d, &s, 0, false, file.len())?;
    let live = pair(&d, 0);
    let len = live.len() - at;
    let apart = live[at..].iter().zip(&file).position(|(a, b)| a != b);
    assert!(len > 100_000 && apart.is_none(), "{apart:?}");
    // What the voltage instrument plays is only heard outside.
    let mut alone = s.clone();
    alone.tracks.remove(0);
    assert!(quiet(&mix(&alone)?));
    Ok(())
}

/// A phrase that a clip repeats is looped in ticks, and the arranger's loop
/// cuts it. Both let go of a note where it is cut.
#[test]
fn a_loop_of_the_arranger_across_a_loop_of_a_clip() -> Result<()> {
    let long = vec![note(0, 480, 48, 100)];
    let mut q = session::Sequence::new(480, 1);
    q.notes = long;
    let mut t = session::sequence_track("Gear".into(), q, session::Voice::Sine, 0, &[])?;
    t.lane.sound = chain(vec![synth()]);
    let mut s = Session {
        bpm: 480.into(),
        ..song(vec![t])
    };
    s.use_phrases(0)?;
    s.loop_clips(&[(0, 0)], Looping::Ticks(0, 480))?;
    s.loop_out(&[(0, 0)], FULL as i64)?;
    s.tidy_phrases()?;
    s.cycle = Some((3_000, 21_000));
    let d = taped(8, 2, 256);
    let at = heard(&d, &s, 3_000, true, 70_000)?;
    let gate = wire(&d, 5);
    // Rounds of the clip every beat, and of the song every three of them. Half
    // a beat into the clip a note is held already and is struck there.
    let got: Vec<_> = starts(&gate).iter().map(|n| n - at).filter(|n| *n < 40_000).collect();
    let song = |n: usize| (n * 18_000, n * 18_000 + 18_000);
    for (from, to) in [song(0), song(1)] {
        for beat in [3_000, 9_000, 15_000] {
            let frame = from + beat;
            assert!(frame >= to || got.iter().any(|g| g.abs_diff(frame) <= 96), "{frame} {got:?}");
        }
    }
    // It is never left up: where notes touch there is a pause.
    let up = pulses(&gate).into_iter().map(|p| p.1).max().context("no gate")?;
    assert!(up <= 6_000, "{up}");
    Ok(())
}

/// A note that is down at every one of these edits is held by the gear until it
/// ends, whatever comes and goes among the devices behind it.
#[test]
fn a_note_is_held_over_every_edit() -> Result<()> {
    let mut q = session::Sequence::new(120, 4);
    q.notes = vec![note(0, 4 * 480, 48, 100)];
    let end = 4 * FULL as usize;
    let mut s = song(vec![session::sequence_track("Gear".into(), q, session::Voice::Sine, 0, &[])?]);
    s.bpm = 120.into();
    // Gear is sent everything as far ahead as the latest track needs it, which
    // no edit here changes.
    let mut late = s.tracks[0].clone();
    late.lane.name = "Late".into();
    late.lane.sound = chain(vec![knob(), made(Kind::TruePeak, 1, &[]), made(Kind::Saturator, 2, &[])]);
    s.tracks.push(late);
    s.tracks[0].lane.sound = chain(vec![synth(), made(Kind::Gain, 8, &[])]);
    let with = |kind: Option<Kind>| {
        let mut s = s.clone();
        s.tracks[0].lane.sound.modules.extend(kind.map(|k| made(k, 9, &[])));
        s
    };
    let d = taped(8, 2, 256);
    let rig = d.rig();
    let p = Playback::on(&rig, &s, 0, false, None, Default::default())?;
    // One that is late, one that is not, and another late one.
    for kind in [Kind::TruePeak, Kind::Reverb, Kind::Saturator] {
        for kind in [Some(kind), None] {
            d.run(8_000);
            assert!(p.replace_graph(&with(kind), false)?);
        }
    }
    d.run(end);
    let gate = pulses(&wire(&d, 5)[zero(&p)..]);
    let up: usize = gate.iter().map(|p| p.1).sum();
    assert!(up.abs_diff(end) < 1_000 && gate.iter().all(|p| p.0 + p.1 <= end + 96), "{gate:?}");
    Ok(())
}
