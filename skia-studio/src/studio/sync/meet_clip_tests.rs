// SPDX-License-Identifier: GPL-3.0-or-later
//! Clips in a shared session. Loops, linked copies, events and clips from the
//! launcher are heard on the beats of the others, also after another tempo has
//! taken the playback over to a new one.
use super::*;
use crate::session::{
    clips::Looping,
    events::{Op, LEAD},
    launcher::Quantum,
    sequence_track,
    stretch::Progress,
    takes::Place,
    Clip, Note, Sequence, Voice, BAR, PPQ,
};

const BEAT: u64 = 24_000;
const FULL: u64 = BEAT * 4;

/// Silence with a short pulse at the first and at the second beat of a bar, of
/// which a clip makes two events and plays the second one two beats later.
/// Goes round for twenty bars, and the same again as a linked copy.
fn pulses() -> Result<Session> {
    let mut s = Session {
        master: 1.,
        bpm: 120.into(),
        ..Session::default()
    };
    s.tracks.push(session::create("Pulses".into(), |w| {
        for n in 0..FULL {
            let x = match n % BEAT {
                k if n < BEAT * 2 && k < 96 => (k as f32 / 96. * std::f32::consts::PI).sin() * 0.6,
                _ => 0.,
            };
            w.write_sample(x)?;
            w.write_sample(x)?;
        }
        Ok(())
    })?);
    s.tracks[0].lane.volume = 1.;
    let none = Progress::default();
    let mut go = |picks: &[usize], op| s.edit_events(0, Place::Clip(0), picks, &op, &none);
    // A pulse at the very start would be faded in.
    go(&[0], Op::Split(vec![LEAD + BEAT - 500, LEAD + BEAT + 500], None))?;
    go(&[1], Op::Move(BEAT as i64))?;
    s.loop_clips(&[(0, 0)], Looping::Shown)?;
    s.resize_clips(&[(0, 0)], false, 19 * FULL as i64)?;
    s.copy_clips(&[(0, 0)], 20 * FULL as i64, Some, true)?;
    let l = &s.tracks[0].lane;
    assert_eq!((l.clips.len(), l.clips[1].end()), (2, 40 * FULL));
    assert!(l.clips[0].linked());
    Ok(s)
}
/// Notes on the first and the third beat of a bar in a loop with a linked copy,
/// and a slot that plays one on the second beat of a bar.
fn notes() -> Result<Session> {
    let note = |beat: u32, key| Note {
        tick: beat * PPQ,
        key,
        len: PPQ / 8,
        velocity: 120,
        expression: Default::default(),
        ops: Default::default(),
    };
    let mut s = Session {
        master: 1.,
        bpm: 120.into(),
        ..Session::default()
    };
    for (name, beats) in [("Loop", &[0u32, 2][..]), ("Slots", &[1])] {
        let mut seq = Sequence::new(120, 1);
        seq.notes = beats.iter().map(|b| note(*b, 72)).collect();
        let mut t = sequence_track(name.into(), seq, Voice::Square, 0, &[])?;
        t.lane.volume = 1.;
        s.tracks.push(t);
    }
    for i in 0..2 {
        s.use_phrases(i)?;
        s.loop_clips(&[(i, 0)], Looping::Ticks(0, BAR))?;
    }
    s.slot_clip((1, 0), 1, 0)?;
    s.edit_slot(1, 0, |c| c.set_cue(|c| c.looped = true))?;
    s.tracks[1].lane.clips = vec![Clip::blank()];
    s.resize_clips(&[(0, 0)], false, 11 * FULL as i64)?;
    s.copy_clips(&[(0, 0)], 12 * FULL as i64, Some, true)?;
    s.set_launch_quantum(Quantum::Bar);
    s.check_whole()?;
    Ok(s)
}
/// Where sounds begin in the last seconds of what a copy has played, in beats
/// of the session.
fn beats(room: &Room, k: usize, seconds: f64) -> Vec<f64> {
    let seat = &room.seats[k];
    let link = seat.app.sync.meet.link.as_ref().unwrap();
    let view = link.view(room.now());
    let now = view.beat(link.clock(room.now()));
    let pace = seat.rate * 48_000.;
    let all = seat.heard.len();
    // The last block began with the last step and is not over yet.
    let block = (room.t * pace) as u64 - ((room.t - 0.01) * pace) as u64;
    let end = all as f64 - block as f64;
    let mut quiet = 0;
    let mut out = vec![];
    for (p, x) in seat.heard.iter().enumerate() {
        if x.abs() > 0.02 {
            if quiet > 3_000 && end - (p as f64) < seconds * pace {
                let ago = (end - p as f64) / pace;
                out.push(now - ago * view.timeline.bpm.f64() / 60.);
            }
            quiet = 0;
        } else {
            quiet += 1;
        }
    }
    out
}
/// All of these beats of each bar and no others, each so close.
#[track_caller]
fn on(all: &[f64], want: &[f64], ms: f64, bpm: f64) {
    assert!(all.len() >= want.len() * 2, "only {all:?}");
    for (k, x) in all.iter().enumerate() {
        let near = want.iter().map(|w| {
            let off = (x - w) / 4.;
            (off - off.round()).abs() * 4. * 60e3 / bpm
        });
        let near = near.fold(f64::MAX, f64::min);
        assert!(near < ms, "sound {k} at {x} is {near} ms off");
    }
    for pair in all.windows(want.len() + 1) {
        let bar = pair[want.len()] - pair[0];
        assert!((bar - 4.).abs() < 0.05, "{all:?}");
    }
}

#[test]
fn events_that_go_round_are_on_the_bars_of_the_session() -> Result<()> {
    let mut room = Room::new();
    let (a, b) = (room.seat(song(120., 120)?, 40.), room.seat(pulses()?, -40.));
    for k in [a, b] {
        room.join(k);
        room.run(2.)?;
    }
    room.app(a).start_playing()?;
    room.run(3.3)?;
    // From the middle of the last rounds of the first clip on, so that the
    // linked copy follows it soon.
    room.app(b).cursor = 18 * FULL;
    room.app(b).start_playing()?;
    room.run(12.)?;
    let found = beats(&room, b, 9.);
    on(&found, &[0., 2.], 2., 120.);
    assert_eq!(room.app(b).live.desk.as_ref().unwrap().len(), 1);
    let place = room.app(b).play.as_ref().unwrap().position();
    assert!(place > 21 * FULL, "still in the first clip at {place}");
    Ok(())
}

#[test]
fn loops_and_launched_clips_go_on_through_another_tempo() -> Result<()> {
    let mut room = Room::new();
    let (a, b) = (room.seat(song(120., 120)?, 0.), room.seat(notes()?, 30.));
    for k in [a, b] {
        room.join(k);
        room.run(2.)?;
    }
    for k in [a, b] {
        room.app(k).start_playing()?;
        room.run(1.3)?;
    }
    room.run(6.)?;
    on(&beats(&room, b, 4.5), &[0., 2.], 4., 120.);
    // Another copy asks for another tempo. A new playback takes over in the
    // middle of a round.
    room.app(a).tempo_typed(0, "96")?;
    room.run(12.)?;
    assert_eq!(room.app(b).now.session.bpm, 96);
    assert!(room.off(b).abs() < 1.5, "{} ms", room.off(b));
    on(&beats(&room, b, 6.), &[0., 2.], 4., 96.);
    // Launched at any time, a clip begins with a bar of the session.
    room.run(0.37)?;
    room.app(b).launch(Some(1), Some(0))?;
    room.run(12.)?;
    on(&beats(&room, b, 7.), &[0., 1., 2.], 4., 96.);
    // While someone performs with clips the tempo stays, and the clips do.
    room.app(a).tempo_typed(0, "100")?;
    room.run(3.)?;
    assert_eq!(room.app(b).now.session.bpm, 96);
    let why = "Another tempo waits until the performance ends";
    assert_eq!(room.app(b).status, why);
    Ok(())
}
