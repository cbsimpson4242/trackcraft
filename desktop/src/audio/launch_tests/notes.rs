// SPDX-License-Identifier: GPL-3.0-or-later
//! Launched clips whose notes are played live: note effects, conditions that
//! count plays, groove, and what a capture of them prints.
use super::*;
use session::{
    notefx::{arp, Chain, Device, Groove, Kind, Occurrence, Operators},
    sequence_track, Note, Sequence, Voice, BAR, STEP,
};

/// One bar at 120 BPM.
pub(super) const FULL: u64 = 96_000;

pub(super) fn note(tick: u32, key: u8, len: u32) -> Note {
    Note {
        tick,
        key,
        len,
        velocity: 100,
        expression: Default::default(),
        ops: Default::default(),
    }
}
fn when(tick: u32, change: impl FnOnce(&mut Operators)) -> Note {
    let mut n = note(tick, 60, STEP);
    change(&mut n.ops);
    n
}
/// Note tracks that share one session. Their arrangements last `song` bars.
pub(super) fn stage(tracks: Vec<(Sequence, Vec<Option<Clip>>)>, song: u64) -> Result<Session> {
    let mut s = Session {
        master: 1.,
        ..Session::default()
    };
    for (seq, slots) in tracks {
        let mut t = sequence_track("Keys".into(), seq, Voice::Saw, 0, &[])?;
        t.lane.volume = 1.;
        t.lane.clips = (0..song)
            .map(|k| Clip {
                start: k * FULL,
                ..clip(0, FULL)
            })
            .collect();
        t.lane.slots = Some(slots);
        s.tracks.push(t);
    }
    s.set_launch_quantum(Quantum::Off);
    Ok(s)
}
/// Notes that name the play they are heard in: on the first beat in the first
/// one, on the second beat in the second of every three, and on the third beat
/// in every play but the first.
fn counting(bars: u32) -> Sequence {
    let mut seq = Sequence::new(120, bars);
    seq.notes = (0..bars)
        .flat_map(|b| {
            [
                when(b * BAR, |o| o.occurrence = Occurrence::First),
                when(b * BAR + 480, |o| (o.cycles, o.mask) = (3, 0b010)),
                when(b * BAR + 960, |o| o.occurrence = Occurrence::NotFirst),
            ]
        })
        .collect();
    seq
}
pub(super) fn sounds(x: &[f32], at: u64) -> bool {
    let at = at as usize;
    x[at..at + 4_000].iter().map(|v| v * v).sum::<f32>() > 0.2
}
/// Which of the three notes are heard in the bar from `at` on.
fn play(x: &[f32], at: u64) -> [bool; 3] {
    [0, 24_000, 48_000].map(|n| sounds(x, at + n))
}
const FIRST: [bool; 3] = [true, false, false];
const SECOND: [bool; 3] = [false, true, true];
const LATER: [bool; 3] = [false, false, true];

/// Every sample of a performance and of its print, up to rounding. Playback
/// cuts tails off where the arrangement loops, and a print fades them there.
pub(super) fn assert_prints(
    s: &Session,
    rig: &Rig,
    end: u64,
    cycle: bool,
    what: &str,
) -> Result<Session> {
    assert_prints_within(s, rig, end, cycle, what, (BLEND, 2e-5))
}
/// The same with so many frames left out after a loop point, and with some
/// other bound.
pub(super) fn assert_prints_within(
    s: &Session,
    rig: &Rig,
    end: u64,
    cycle: bool,
    what: &str,
    (skip, bound): (u64, f32),
) -> Result<Session> {
    // The same performance over clips that have their notes to themselves.
    let events = rig.events();
    let mut own = s.clone();
    own.use_phrases_everywhere()?;
    own.capture_laps(&events, end, cycle)?;
    own.tidy_phrases()?;
    let mut printed = s.clone();
    printed.capture_laps(&events, end, cycle)?;
    for (print, what) in [(&own, format!("{what}, clips")), (&printed, what.into())] {
        assert_heard(s, rig, print, (end, cycle), &what, (skip, bound))?;
    }
    Ok(printed)
}
fn assert_heard(
    s: &Session,
    rig: &Rig,
    printed: &Session,
    (end, cycle): (u64, bool),
    what: &str,
    (skip, bound): (u64, f32),
) -> Result<()> {
    let mix: Vec<f32> = render(printed)?.into_iter().step_by(2).collect();
    // Echoes after the last printed clip are beyond the end of the song.
    for (n, x) in rig.heard[..end.min(printed.end()) as usize]
        .iter()
        .enumerate()
    {
        let y = mix.get(n).copied().unwrap_or(0.);
        if cycle && n as u64 % s.end() < skip {
            continue;
        }
        assert!((x - y).abs() < bound, "{what}, frame {n}: {x} {y}");
    }
    Ok(())
}

#[test]
fn plays_count_from_the_launch_and_a_relaunch_starts_over() -> Result<()> {
    let s = stage(vec![(counting(1), vec![Some(clip(0, FULL))])], 40)?;
    let mut rig = Rig::new(&s, 0, false)?;
    // The arrangement has come to its third play.
    rig.run(2 * FULL)?;
    rig.send(Command::Press(0, 0));
    rig.run(6 * FULL)?;
    rig.send(Command::Press(0, 0));
    rig.run(8 * FULL)?;
    let at = rig.steps()[0].2;
    assert!((2 * FULL..2 * FULL + 256).contains(&at));
    let plays: Vec<_> = (0..4).map(|k| play(&rig.heard, at + k * FULL)).collect();
    assert_eq!(plays[..3], [FIRST, SECOND, LATER]);
    let mut rig = Rig::new(&s, 0, false)?;
    rig.send(Command::Press(0, 0));
    rig.run(3 * FULL)?;
    rig.send(Command::Press(0, 0));
    rig.run(5 * FULL + 1_000)?;
    rig.send(Command::Return(None));
    rig.run(7 * FULL)?;
    let plays: Vec<_> = (0..5).map(|k| play(&rig.heard, k * FULL)).collect();
    assert_eq!(plays, [FIRST, SECOND, LATER, FIRST, SECOND]);
    // Back in the arrangement its own count goes on: this is the sixth play,
    // and the seventh.
    assert!(sounds(&rig.heard, 5 * FULL + 48_000));
    assert_eq!(play(&rig.heard, 6 * FULL), LATER);
    assert_prints(&s, &rig, 7 * FULL, false, "relaunch")?;
    Ok(())
}

/// Conditions that go by the note before begin anew in every round of a slot,
/// as in the arrangement: launched, looped, launched again and printed.
#[test]
fn notes_go_by_the_one_before_in_every_round_of_a_slot() -> Result<()> {
    let mut seq = Sequence::new(120, 1);
    seq.notes = vec![
        when(0, |o| o.occurrence = Occurrence::OtherKey),
        when(480, |o| o.occurrence = Occurrence::SameKey),
        when(960, |o| o.occurrence = Occurrence::OtherKey),
    ];
    let heard = [true, true, false];
    let s = stage(vec![(seq.clone(), vec![Some(clip(0, FULL))])], 3)?;
    let mut rig = Rig::new(&s, 0, false)?;
    rig.run(FULL + 12_000)?;
    // It begins where it is sent, as nothing is waited for.
    let at = rig.heard.len() as u64;
    rig.send(Command::Press(0, 0));
    rig.run(5 * FULL)?;
    assert_eq!(play(&rig.heard, 0), heard);
    for k in 0..3 {
        assert_eq!(play(&rig.heard, at + k * FULL), heard, "{k}");
    }
    assert_prints(&s, &rig, 5 * FULL, false, "the note before")?;
    // With "Same key" at the start the round begins in silence, and so does the
    // next one, although the same key was heard at the end of this one.
    seq.notes[0].ops.occurrence = Occurrence::SameKey;
    seq.notes[1].ops.occurrence = Occurrence::Always;
    seq.notes[2].ops.occurrence = Occurrence::SameKey;
    let s = stage(vec![(seq, vec![Some(clip(0, FULL))])], 1)?;
    let mut rig = Rig::new(&s, 0, false)?;
    rig.send(Command::Press(0, 0));
    rig.run(3 * FULL)?;
    for k in 0..3 {
        assert_eq!(play(&rig.heard, k * FULL), [false, true, true], "{k}");
    }
    assert_prints(&s, &rig, 3 * FULL, false, "silent at first")?;
    Ok(())
}

#[test]
fn a_loop_inside_a_clip_counts_its_way_in_as_the_first_play() -> Result<()> {
    // In at the second bar, then the third and fourth again and again.
    let slot = with(clip(0, 4 * FULL), |c| {
        c.entry = FULL;
        c.loop_start = 2 * FULL;
    });
    let s = stage(vec![(counting(4), vec![Some(slot)])], 1)?;
    let mut rig = Rig::new(&s, 0, false)?;
    rig.send(Command::Press(0, 0));
    rig.run(8 * FULL)?;
    let plays: Vec<_> = (0..7).map(|k| play(&rig.heard, k * FULL)).collect();
    assert_eq!(plays, [FIRST, FIRST, FIRST, SECOND, SECOND, LATER, LATER]);
    assert_prints(&s, &rig, 8 * FULL, false, "loop")?;
    Ok(())
}

#[test]
fn legato_goes_on_counting_and_next_actions_start_over() -> Result<()> {
    // The second bar of the notes is a copy an octave higher.
    let mut seq = counting(2);
    seq.notes.iter_mut().skip(3).for_each(|n| n.key = 72);
    let legato = with(clip(FULL, FULL), |c| c.legato = true);
    let slots = vec![Some(clip(0, FULL)), Some(legato.clone())];
    let s = stage(vec![(seq.clone(), slots)], 1)?;
    let mut rig = Rig::new(&s, 0, false)?;
    rig.send(Command::Press(0, 0));
    // Taken over in the middle of the second play.
    rig.run(FULL + 36_000)?;
    rig.send(Command::Press(0, 1));
    rig.run(4 * FULL)?;
    let plays: Vec<_> = (0..4).map(|k| play(&rig.heard, k * FULL)).collect();
    assert_eq!(plays, [FIRST, SECOND, LATER, LATER]);
    let e = &rig.events()[1];
    assert!(e.joins && e.cycle == 1 && e.from == e.frame - FULL);
    let mut rig = Rig::new(&s, 0, false)?;
    // With nothing to take over it is a launch like any other.
    rig.send(Command::Press(0, 1));
    rig.run(3 * FULL)?;
    let plays: Vec<_> = (0..2).map(|k| play(&rig.heard, k * FULL)).collect();
    assert_eq!(plays, [FIRST, SECOND]);
    assert!(!rig.events()[0].joins);

    // A plays twice, B once, and so on.
    let mut slots = vec![
        Some(with(clip(0, FULL), |c| {
            (c.next, c.plays) = (Some(After::RoundRobin), 2);
        })),
        Some(with(clip(FULL, FULL), |c| {
            c.next = Some(After::RoundRobin);
        })),
    ];
    let run = |slots: &[Option<Clip>]| -> Result<Vec<_>> {
        let s = stage(vec![(seq.clone(), slots.to_vec())], 1)?;
        let mut rig = Rig::new(&s, 0, false)?;
        rig.send(Command::Press(0, 0));
        rig.run(7 * FULL)?;
        assert_prints(&s, &rig, 7 * FULL, false, "chain")?;
        Ok((0..6).map(|k| play(&rig.heard, k * FULL)).collect())
    };
    assert_eq!(run(&slots)?, [FIRST, SECOND, FIRST, FIRST, SECOND, FIRST]);
    // A clip in legato mode counts on, however it is started.
    slots[1].as_mut().unwrap().set_cue(|c| c.legato = true);
    assert_eq!(run(&slots)?, [FIRST, SECOND, LATER, FIRST, SECOND, LATER]);
    // One that has nowhere to go keeps playing, and counting.
    slots[0].as_mut().unwrap().set_cue(|c| {
        c.next = Some(After::Previous);
        c.plays = 1;
    });
    assert_eq!(run(&slots)?[..4], [FIRST, SECOND, LATER, LATER]);
    Ok(())
}

/// Notes with every kind of choice and effects that ring on.
fn busy(seed: u32) -> Sequence {
    let mut seq = Sequence::new(120, 2);
    seq.seed = seed;
    seq.notes = vec![
        note(0, 57, 700),
        note(0, 64, 700),
        note(960, 62, 960),
        note(960, 65, 480),
        note(BAR, 53, 1_800),
        note(BAR + 480, 69, 240),
        note(BAR + 1_200, 60, 300),
    ];
    seq.notes[2].ops.chance = 60;
    seq.notes[3].ops.repeats = 3;
    (seq.notes[1].ops.cycles, seq.notes[1].ops.mask) = (2, 0b01);
    seq.notes[5].ops.occurrence = Occurrence::Fill;
    seq.notes[6].ops.occurrence = Occurrence::NotFirst;
    seq
}
fn arpeggio() -> Chain {
    Chain(vec![
        Device::new(Kind::Humanize).with(0, 30),
        Device::new(Kind::Arpeggiator).with(arp::MODE, 5),
        Device::new(Kind::Echo),
    ])
}
/// Two live tracks and one that plays its stored audio, with every setting a
/// slot can have.
pub(super) fn full_stage() -> Result<Session> {
    let slots = || {
        vec![
            Some(clip(0, 2 * FULL)),
            Some(with(clip(FULL, FULL), |c| c.legato = true)),
            Some(with(clip(0, 2 * FULL), |c| {
                c.entry = 30_000;
                c.loop_start = 60_000;
                c.loop_len = 48_000;
            })),
            Some(with(clip(12_000, FULL), |c| {
                (c.next, c.plays) = (Some(After::Previous), 2);
                c.looped = false;
            })),
            Some(with(clip(0, 72_000), |c| {
                (c.next, c.plays) = (Some(After::First), 3);
                c.legato = true;
            })),
        ]
    };
    let mut one = busy(3);
    one.fx = arpeggio();
    let mut plain = Sequence::new(120, 2);
    plain.straight = true;
    plain.notes = vec![note(0, 48, 900), note(BAR + 100, 50, 1_000)];
    let mut s = stage(
        vec![(one, slots()), (busy(8), slots()), (plain, slots())],
        2,
    )?;
    // One arrangement has a gap, and both a clip that was cut.
    s.tracks[0].lane.clips = vec![Clip {
        start: 20_000,
        ..clip(3_000, FULL)
    }];
    assert!(s.tracks[1].split(0, 50_001));
    s.play.fill = 2;
    s.play.seed = 5;
    s.play.groove = Groove {
        on: true,
        shuffle: 40,
        accent: 30,
        ..Groove::default()
    };
    Ok(s)
}

#[test]
fn a_captured_performance_plays_the_notes_that_were_heard() -> Result<()> {
    let s = full_stage()?;
    for cycle in [false, true] {
        for q in [Quantum::Off, Quantum::Sixteenth, Quantum::Bar] {
            let mut s = s.clone();
            s.set_launch_quantum(q);
            let mut rig = Rig::new(&s, 0, cycle)?;
            for (at, c) in [
                (3_000, Command::Launch(None, Some(0))),
                (110_000, Command::Press(0, 1)),
                (170_000, Command::Press(1, 2)),
                (290_000, Command::Press(0, 3)),
                (300_000, Command::Press(1, 1)),
                (420_000, Command::Halt(Some(1))),
                (500_000, Command::Press(1, 4)),
                (620_000, Command::Return(Some(0))),
                (640_000, Command::Press(2, 2)),
                (900_000, Command::Press(0, 4)),
                (1_000_000, Command::Press(0, 4)),
                (1_100_000, Command::Return(None)),
            ] {
                rig.run(at)?;
                rig.send(c);
            }
            rig.run(1_400_000)?;
            let end = 1_400_000.min(rig.heard.len() as u64);
            let what = format!("{cycle} {q:?}");
            let printed = assert_prints(&s, &rig, end, cycle, &what)?;
            // It opens again with the same notes, and seeks land in them.
            let dir = tempdir()?;
            let path = dir.path().join("printed.tcs");
            printed.save(&path, false)?;
            let open = Session::open(&path)?;
            assert_eq!(open.tracks[0].lane, printed.tracks[0].lane);
            let mix = render(&printed)?;
            assert!(render(&open)? == mix);
            for start in [111_111, 295_000, 700_001] {
                let mut seek = Rig::new(&open, start, false)?;
                seek.run(start + 60_000)?;
                for (n, x) in seek.heard.iter().take(60_000).enumerate() {
                    let y = mix.get((start as usize + n) * 2).copied().unwrap_or(0.);
                    assert!((x - y).abs() < 2e-5, "{what} from {start}, {n}: {x} {y}");
                }
            }
            // Clips that were printed can go into a slot and count anew there.
            let mut again = printed;
            let marked = again.tracks[0].lane.clips.iter().find(|c| c.turn.is_some());
            let c = marked.context("nothing needed a mark")?.clone();
            again.put_slot(0, 5, Some(c))?;
            let kept = again.tracks[0].lane.slot(5).unwrap();
            assert!(kept.turn.is_none() && kept.blend.is_empty());
        }
    }
    Ok(())
}

#[test]
fn a_loop_that_is_written_out_keeps_its_own_fills_and_counts() -> Result<()> {
    // Six bars with a fill in every fourth. A second lap has its fill in the
    // tenth bar, not in the eighth.
    let mut seq = Sequence::new(120, 1);
    seq.notes = vec![
        when(0, |o| o.occurrence = Occurrence::Fill),
        when(480, |o| o.occurrence = Occurrence::First),
    ];
    // An echo that would ring over the loop point.
    seq.fx = Chain(vec![Device::new(Kind::Echo).with(0, 2).with(1, 11)]);
    let slots = vec![Some(clip(0, FULL))];
    let mut s = stage(vec![(seq.clone(), slots.clone()), (seq, slots)], 6)?;
    s.play.fill = 4;
    // Slots that follow the arrangement stay with the clips they show now.
    s.tracks[0].lane.slots = None;
    let mut rig = Rig::new(&s, 0, true)?;
    rig.run(7 * FULL)?;
    // Launched on one track, over the next loop point.
    rig.send(Command::Press(1, 0));
    rig.run(17 * FULL)?;
    let printed = assert_prints(&s, &rig, 17 * FULL, true, "laps")?;
    assert_eq!(printed.tracks[0].lane.clips.len(), 17);
    let filled = |s: &Session| {
        (0..16)
            .filter(|&j| s.tracks[0].lane.slot(j).is_some())
            .count()
    };
    assert_eq!((filled(&s), filled(&printed)), (6, 6));
    // What an arrangement would do anyway needs no marks.
    let marked = |i: usize| {
        let clips = &printed.tracks[i].lane.clips;
        clips.iter().filter(|c| c.turn.is_some()).count()
    };
    assert!(
        marked(0) < 17 && marked(1) > 0,
        "{} {}",
        marked(0),
        marked(1)
    );
    let mut once = s.clone();
    once.capture_laps(&[], 3 * FULL, false)?;
    assert_eq!(once.tracks[0].lane, s.tracks[0].lane);
    Ok(())
}

#[test]
fn a_launched_loop_sounds_like_the_clip_repeated_in_the_arrangement() -> Result<()> {
    let mut s = full_stage()?;
    s.tracks.truncate(1);
    s.play.fill = 1;
    s.tracks[0].lane.clips = (0..4)
        .map(|k| Clip {
            start: k * 2 * FULL,
            ..clip(0, 2 * FULL)
        })
        .collect();
    let whole: Vec<f32> = render(&s)?.into_iter().step_by(2).collect();
    let end = whole.len() as u64;
    let mut rig = Rig::new(&s, 0, false)?;
    let tx = rig.tx.clone();
    rig.graph.open_with(Some((None, 0)), &tx);
    rig.run(end)?;
    assert!(
        rig.heard[..end as usize] == whole,
        "groove or effects differ"
    );
    // A new graph under the running clip finds the same notes and echoes.
    let mut rig = Rig::new(&s, 0, false)?;
    let tx = rig.tx.clone();
    rig.graph.open_with(Some((None, 0)), &tx);
    for at in [70_000, 2 * FULL + 1_000, 5 * FULL] {
        rig.run(at)?;
        let at = rig.graph.cursor.position();
        let mut next = Graph::new(&s, 0, false)?;
        next.adopt(&mut rig.graph);
        next.cursor.seek(at).unwrap();
        rig.graph = next;
    }
    rig.run(end)?;
    assert!(rig.heard[..end as usize] == whole, "a new graph differs");
    Ok(())
}

#[test]
fn launching_live_notes_never_clicks() -> Result<()> {
    // One long soft tone per clip. Launched, taken over and given back in the
    // middle of it, nothing jumps by more than the tone itself and its fades.
    let mut seq = Sequence::new(120, 3);
    seq.attack = 20;
    seq.release = 20;
    seq.notes = vec![
        note(0, 45, BAR - 10),
        note(BAR, 48, BAR - 10),
        note(2 * BAR, 52, BAR - 10),
    ];
    seq.fx = Chain(vec![Device::new(Kind::Transpose)]);
    let legato = |k| Some(with(clip(k * FULL, FULL), |c| c.legato = true));
    let slots = vec![Some(clip(0, FULL)), legato(1), legato(2)];
    let mut s = stage(vec![(seq, slots)], 60)?;
    s.tracks[0].lane.voice = Voice::Sine;
    let mut rig = Rig::new(&s, 0, false)?;
    let mut at = 7_000;
    for (i, slot) in [Some(0), Some(1), Some(2), None, Some(1), Some(0), None]
        .into_iter()
        .cycle()
        .take(40)
        .enumerate()
    {
        rig.run(at)?;
        match slot {
            Some(j) => rig.send(Command::Press(0, j)),
            None if i % 2 == 0 => rig.send(Command::Halt(None)),
            None => rig.send(Command::Return(None)),
        }
        at += 5_000 + 700 * (i as u64 % 11);
    }
    rig.run(at)?;
    let own = 100. / 400. * 2. * std::f32::consts::PI * 165. / RATE as f32;
    let bound = 2. * (own + 0.35 * std::f32::consts::FRAC_PI_2 / BLEND as f32);
    let steep = steepest(&rig.heard);
    assert!(steep <= bound && bound < 0.03, "{steep}, bound {bound}");
    let end = rig.heard.len() as u64;
    assert_prints(&s, &rig, end, false, "tones")?;
    Ok(())
}

/// Keys struck and let go on a track, from its engine.
fn listen(rig: &mut Rig, track: usize, to: u64) -> Result<Vec<(u64, u8, u8)>> {
    let mut out = vec![];
    while rig.start + (rig.heard.len() as u64) < to {
        let at = rig.start + rig.heard.len() as u64;
        rig.run(at + 1)?;
        let notes = rig.graph.sources[track].notes.as_ref().unwrap();
        out.extend(notes.events.iter().map(|e| (at + e.0 as u64, e.1, e.2)));
    }
    Ok(out)
}
/// Every key that goes down comes up before it goes down again.
fn assert_paired(events: &[(u64, u8, u8)]) {
    let mut down = [false; 128];
    for &(at, key, velocity) in events {
        let was = std::mem::replace(&mut down[key as usize], velocity > 0);
        assert!(!was || velocity == 0, "key {key} struck twice at {at}");
    }
}

#[test]
fn other_instruments_get_the_printed_notes_too() -> Result<()> {
    // At 127 BPM a bar is no whole number of frames, so that loops repeat a
    // frame now and then. That must not strike anything again.
    for live in [false, true] {
        let mut seq = Sequence::new(127, 1);
        seq.notes = vec![note(0, 60, 960), note(1_200, 64, BAR - 1_200)];
        if live {
            seq.fx = arpeggio();
            seq.notes[1].ops.occurrence = Occurrence::NotFirst;
        }
        let bar = seq.frames();
        let short = with(clip(0, bar), |c| {
            c.loop_start = bar / 4;
            c.loop_len = bar / 2;
        });
        let mut s = stage(vec![(seq, vec![Some(clip(0, bar)), Some(short)])], 1)?;
        s.bpm = 127.into();
        s.tracks[0].lane.clips[0].len = bar;
        s.tracks[0].lane.modular = crate::audio::modular::Patch::preset(0);
        s.tracks[0].lane.modular.enabled = true;
        let mut rig = Rig::new(&s, 0, false)?;
        rig.send(Command::Press(0, 0));
        let mut heard = listen(&mut rig, 0, 9 * bar)?;
        rig.send(Command::Press(0, 1));
        let end = 1_500_160;
        heard.extend(listen(&mut rig, 0, end)?);
        assert_paired(&heard);
        s.capture(&rig.events(), end)?;
        let mut again = Rig::new(&s, 0, false)?;
        let printed = listen(&mut again, 0, end)?;
        assert_paired(&printed);
        let struck = |all: &[(u64, u8, u8)]| -> Vec<_> {
            all.iter().filter(|e| e.2 > 0).copied().collect::<Vec<_>>()
        };
        assert!(struck(&heard).len() > 30);
        assert_eq!(struck(&heard), struck(&printed), "live: {live}");
    }
    Ok(())
}

#[test]
fn notes_change_under_a_launched_clip_without_a_step() -> Result<()> {
    let mut seq = Sequence::new(120, 1);
    seq.notes = vec![note(0, 45, BAR - 100), note(960, 57, 480)];
    seq.fx = Chain(vec![Device::new(Kind::Echo)]);
    let mut s = stage(vec![(seq, vec![Some(clip(0, FULL)), None])], 1)?;
    let bank = |old: &Session, new: &Session| -> Result<Command> {
        let (old, new_track) = (&old.tracks[0], &new.tracks[0]);
        let bank = performance::Bank::new(0, Some(old), new_track, new)?;
        Ok(Command::Bank(Box::new(bank)))
    };
    let (mut p, mut out) = (Rig::new(&s, 0, false)?, Rig::new(&s, 0, false)?);
    for rig in [&mut p, &mut out] {
        rig.send(Command::Press(0, 0));
        rig.run(20_000)?;
    }
    // Another name leaves the notes alone.
    let old = s.clone();
    s.edit_slot(0, 0, |c| c.set_cue(|c| c.name = "Verse".into()))?;
    p.send(bank(&old, &s)?);
    for rig in [&mut p, &mut out] {
        rig.run(30_000)?;
    }
    assert!(p.heard == out.heard);
    // So does moving a scene in front of it.
    let old = s.clone();
    s.insert_scene(0)?;
    p.send(bank(&old, &s)?);
    for rig in [&mut p, &mut out] {
        rig.run(FULL + 30_000)?;
    }
    assert!(p.heard == out.heard, "a moved scene is heard");
    // An added note joins, and all others go on as they were.
    let old = s.clone();
    s.add_notes(0, &[note(1_440, 69, 120)])?;
    p.send(bank(&old, &s)?);
    for rig in [&mut p, &mut out] {
        rig.run(3 * FULL)?;
    }
    let new = FULL as usize + 72_000;
    for (n, (x, y)) in p.heard.iter().zip(&out.heard).enumerate().take(new) {
        assert!((x - y).abs() < 1e-5, "{n}: {x} {y}");
    }
    let differ = |a: usize| (0..3_000).any(|n| (p.heard[a + n] - out.heard[a + n]).abs() > 0.05);
    assert!(differ(new) && differ(new + FULL as usize));
    // Nothing of it is a launch, and the count of plays was kept.
    assert_eq!(p.events().iter().filter(|e| !e.hard).count(), 0);
    Ok(())
}

#[test]
fn hosted_keys_stay_down_when_the_notes_around_them_change() -> Result<()> {
    let mut seq = Sequence::new(120, 1);
    seq.notes = vec![note(0, 45, BAR - 100), note(960, 57, 480)];
    seq.fx = Chain(vec![Device::new(Kind::Transpose)]);
    let mut s = stage(vec![(seq, vec![Some(clip(0, FULL))])], 1)?;
    s.tracks[0].lane.modular = crate::audio::modular::Patch::preset(0);
    s.tracks[0].lane.modular.enabled = true;
    let mut rig = Rig::new(&s, 0, false)?;
    rig.send(Command::Press(0, 0));
    let mut all = listen(&mut rig, 0, 60_000)?;
    let bank = |s: &Session, old: &Session| -> Result<Command> {
        let bank = performance::Bank::new(0, Some(&old.tracks[0]), &s.tracks[0], s)?;
        Ok(Command::Bank(Box::new(bank)))
    };
    let old = s.clone();
    s.add_notes(0, &[note(1_440, 69, 120)])?;
    rig.send(bank(&s, &old)?);
    let quiet = listen(&mut rig, 0, 70_000)?;
    assert!(quiet.is_empty(), "{quiet:?}");
    all.extend(listen(&mut rig, 0, 80_000)?);
    // A held key whose note is gone comes up.
    let old = s.clone();
    let mut seq = s.tracks[0].sequence()?;
    seq.notes.remove(0);
    s.resequence(0, seq, Voice::Saw, 0)?;
    rig.send(bank(&s, &old)?);
    let up = listen(&mut rig, 0, 82_000)?;
    assert_eq!(up.iter().map(|e| (e.1, e.2)).collect::<Vec<_>>(), [(45, 0)]);
    all.extend(up);
    // Without effects the notes are played as written, with no key left over.
    let old = s.clone();
    let mut seq = s.tracks[0].sequence()?;
    seq.fx = Chain::default();
    s.resequence(0, seq, Voice::Saw, 0)?;
    rig.send(bank(&s, &old)?);
    all.extend(listen(&mut rig, 0, 300_000)?);
    assert_paired(&all);
    Ok(())
}

#[test]
fn any_performance_prints_the_notes_that_were_heard() -> Result<()> {
    for seed in 0..12u64 {
        let mut n = 0;
        let mut any = |most: u64| {
            n += 1;
            session::notefx::hash(seed, n) % most
        };
        let mut s = full_stage()?;
        if seed % 3 == 1 {
            uneven(&mut s, seed % 2 == 1)?;
        }
        assert_random_play(&mut s, &mut any, &format!("seed {seed}"))?;
    }
    Ok(())
}
/// Loops that are no whole number of frames, also over a new tempo.
pub(super) fn uneven(s: &mut Session, tempo: bool) -> Result<()> {
    s.bpm = 127.into();
    for t in &mut s.tracks {
        let mut seq = t.sequence()?;
        seq.bpm = 127.into();
        let bar = seq.frames() / 2;
        *t = sequence_track("Keys".into(), seq, Voice::Saw, 0, &[])?;
        let slot = |c: Clip| Some(with(c, |c| c.legato = true));
        t.lane.slots = Some(vec![
            Some(clip(0, 2 * bar)),
            slot(clip(bar, bar)),
            slot(clip(0, bar)),
            Some(with(clip(0, bar), |c| {
                (c.next, c.plays) = (Some(After::Other), 2);
            })),
            slot(clip(0, 2 * bar)),
        ]);
    }
    if tempo {
        s.timing(Marker {
            frame: 100_000,
            bpm: 90.into(),
            meter: 3,
        })?;
    }
    Ok(())
}
/// Fourteen random things to do on three tracks with five slots, and whether
/// the print sounds like it.
pub(super) fn assert_random_play(
    s: &mut Session,
    any: &mut impl FnMut(u64) -> u64,
    what: &str,
) -> Result<()> {
    assert_random_play_within(s, any, what, (BLEND, 2e-5))
}
pub(super) fn assert_random_play_within(
    s: &mut Session,
    any: &mut impl FnMut(u64) -> u64,
    what: &str,
    bound: (u64, f32),
) -> Result<()> {
    let cycle = any(2) == 1;
    s.set_launch_quantum(Quantum::ALL[any(6) as usize]);
    let mut rig = Rig::new(s, 0, cycle)?;
    let mut at = 0;
    for _ in 0..14 {
        at += any(90_000);
        rig.run(at)?;
        let track = any(3) as usize;
        rig.send(match any(9) {
            0 => Command::Halt(Some(track)),
            1 => Command::Return(Some(track)),
            2 => Command::Launch(None, Some(any(5) as usize)),
            _ => Command::Press(track, any(5) as usize),
        });
    }
    rig.run(at + 150_000)?;
    let end = rig.heard.len() as u64 - any(2_000);
    let loud = rig.heard.iter().fold(0f32, |m, x| m.max(x.abs()));
    assert!(loud > 0.05, "{what} is silent");
    assert_prints_within(s, &rig, end, cycle, &format!("{what}, {cycle}"), bound)?;
    Ok(())
}

#[test]
fn a_clip_given_back_to_the_same_place_in_the_arrangement_goes_on() -> Result<()> {
    let mut s = full_stage()?;
    s.tracks.truncate(1);
    s.tracks[0].lane.clips = vec![Clip {
        start: 0,
        ..clip(0, 2 * FULL)
    }];
    let whole: Vec<f32> = render(&s)?.into_iter().step_by(2).collect();
    let mut rig = Rig::new(&s, 0, false)?;
    let tx = rig.tx.clone();
    rig.graph.open_with(Some((None, 0)), &tx);
    rig.run(100_000)?;
    rig.send(Command::Return(None));
    rig.run(2 * FULL)?;
    let end = rig.heard.len().min(whole.len());
    assert!(rig.heard[..end] == whole[..end]);
    // Pressed again, it does start over. The song has more to come.
    s.tracks[0].lane.clips[0].start = FULL;
    let mut rig = Rig::new(&s, 0, false)?;
    rig.run(FULL)?;
    rig.send(Command::Press(0, 0));
    rig.run(FULL + 50_000)?;
    rig.send(Command::Press(0, 0));
    rig.run(FULL + 120_000)?;
    let printed = assert_prints(&s, &rig, FULL + 120_000, false, "again")?;
    let turns = printed.tracks[0].lane.clips.iter().filter_map(|c| c.turn);
    let turns: Vec<_> = turns.map(|t| (t.from, t.cycle)).collect();
    assert_eq!(turns, [(0, 0); 3]);
    Ok(())
}

#[test]
fn note_effects_leave_launch_points_and_the_clock_alone() -> Result<()> {
    let live = full_stage()?;
    let mut plain = live.clone();
    plain.play = Default::default();
    for t in &mut plain.tracks {
        let seq = t.lane.sequence.as_mut().unwrap();
        seq.fx = Chain::default();
        seq.notes
            .iter_mut()
            .for_each(|n| n.ops = Default::default());
    }
    let run = |s: &Session| -> Result<_> {
        let mut rig = Rig::new(s, 0, true)?;
        for (at, c) in [
            (3_000, Command::Launch(None, Some(4))),
            (200_000, Command::Press(1, 1)),
            (500_000, Command::Press(0, 3)),
            (700_000, Command::Halt(None)),
        ] {
            rig.run(at)?;
            rig.send(c);
        }
        rig.run(900_000)?;
        // What the clock thread is told, and how far the engine has counted.
        let events = rig.events().into_iter();
        let events: Vec<_> = events
            .map(|e| (e.track, e.slot, e.stop, e.frame, e.from, e.bpm))
            .collect();
        Ok((events, rig.graph.now, rig.graph.cursor.position()))
    };
    let (a, b) = (run(&live)?, run(&plain)?);
    assert!(a.0.len() > 8);
    assert_eq!(a, b);
    Ok(())
}

#[test]
fn notes_with_effects_stay_notes_on_any_track() -> Result<()> {
    let mut s = full_stage()?;
    s.tracks.push(track(5_000, mark)?);
    let from = s.tracks[0].clone();
    let c = clip(0, 1_000);
    // Onto a track of audio they go as they are written, and wait there for
    // something that plays them.
    s.paste_slot(&from, &c, 3, 0)?;
    // So they do onto another track of notes.
    s.paste_slot(&from, &c, 1, 5)?;
    let from = s.tracks[2].clone();
    s.paste_slot(&from, &c, 3, 1)?;
    for (i, j) in [(3, 0), (1, 5), (3, 1)] {
        let t = &s.tracks[i];
        assert!(t.keys(t.lane.slot(j).context("not there")?), "{i} {j}");
    }
    assert!(s.tracks[3].lane.mute_keys() && !s.tracks[1].lane.mute_keys());
    Ok(())
}

#[test]
fn edits_to_slots_while_they_play_are_printed_as_heard() -> Result<()> {
    let mut s = full_stage()?;
    let mut rig = Rig::new(&s, 0, false)?;
    let mut edit = |rig: &mut Rig, change: &dyn Fn(&mut Session) -> Result<()>| -> Result<()> {
        let old = s.clone();
        change(&mut s)?;
        for (i, (old, new)) in old.tracks.iter().zip(&s.tracks).enumerate() {
            let bank = performance::Bank::new(i, Some(old), new, &s)?;
            rig.send(Command::Bank(Box::new(bank)));
        }
        Ok(())
    };
    rig.send(Command::Launch(None, Some(0)));
    rig.run(250_000)?;
    // A scene in front, in the second round.
    edit(&mut rig, &|s| s.insert_scene(0))?;
    rig.run(430_000)?;
    // A shorter loop goes on from the same position, and counts on.
    edit(&mut rig, &|s| {
        for i in 0..3 {
            s.edit_slot(i, 1, |c| c.len = FULL + 7_000)?;
        }
        Ok(())
    })?;
    rig.run(600_000)?;
    edit(&mut rig, &|s| s.put_slot(0, 1, None))?;
    rig.run(800_000)?;
    assert_prints(&s, &rig, 800_000, false, "edits")?;
    Ok(())
}
