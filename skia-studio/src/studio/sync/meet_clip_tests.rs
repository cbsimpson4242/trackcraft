// SPDX-License-Identifier: GPL-3.0-or-later
//! Clips in a shared session. Loops, linked copies, events and clips from the
//! launcher are heard on the beats of the others, also after another tempo has
//! taken the playback over to a new one.
use super::*;
use crate::session::{
    clips::Looping,
    events::{Op, LEAD},
    launcher::{After, Quantum},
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
    // What was launched goes along with the next one.
    room.app(a).tempo_typed(0, "100")?;
    room.run(12.)?;
    assert_eq!(room.app(b).now.session.bpm, 100);
    assert!(room.app(b).live.running);
    on(&beats(&room, b, 7.), &[0., 1., 2.], 4., 100.);
    // While a performance is printed the tempo stays, and the clips do.
    room.app(b).live.capture = true;
    room.app(a).tempo_typed(0, "104")?;
    room.run(3.)?;
    assert_eq!(room.app(b).now.session.bpm, 100);
    let why = "Another tempo waits until the performance ends";
    assert_eq!(room.app(b).status, why);
    Ok(())
}

#[test]
fn a_performance_goes_on_when_the_tempo_is_changed_by_hand() -> Result<()> {
    let mut s = notes()?;
    // Four rounds, and then it ends by itself.
    s.edit_slot(1, 0, |c| {
        c.set_cue(|c| {
            c.plays = 4;
            c.then(Some(After::Stop));
        })
    })?;
    let mut room = Room::new();
    let k = room.seat(s, 0.);
    room.app(k).launch(Some(1), Some(0))?;
    room.run(2.5)?;
    let told = |room: &mut Room| room.app(k).live.told(1, 0).map(|t| t[0].clone());
    assert_eq!(told(&mut room).as_deref(), Some("2 of 4"));
    let undo = room.app(k).undo.len();
    room.app(k).tempo_nudge(20.)?;
    assert_eq!(room.app(k).undo.len(), undo + 1);
    // Every look at the slot finds the clip playing, also in the moment at which
    // one playback follows the other.
    let mut rounds = vec![];
    for _ in 0..500 {
        room.run(0.01)?;
        if room.app(k).live.state(1, 0) == launch::Now::Idle {
            break;
        }
        rounds.extend(told(&mut room));
        rounds.dedup();
    }
    assert_eq!(rounds, ["2 of 4", "3 of 4", "4 of 4"]);
    assert_eq!(room.app(k).now.session.bpm, 140);
    assert!(room.app(k).live.running);
    // Half a second was left of the second round at the old tempo, and then
    // there were two of four beats each: the track has let go after them.
    let over = room.t;
    let want = 2.5 + (8. - 5.) * 60. / 140. + 2. * 4. * 60. / 140. + 0.1;
    assert!((over - want).abs() < 0.3, "{over} and not {want}");
    // Back with one step, and the performance still runs.
    room.app(k).launch(Some(1), Some(0))?;
    room.run(3.)?;
    room.app(k).step_history(true, 1);
    room.run(3.)?;
    assert_eq!(room.app(k).now.session.bpm, 120);
    assert!(room.app(k).live.running);
    assert_eq!(room.app(k).live.state(1, 0), launch::Now::Playing);
    Ok(())
}

/// Notes on the first beat in the arrangement, on the second and third in the
/// slots of two tracks of a folder, and on the fourth in a slot beside it.
fn folder() -> Result<(Session, u16)> {
    let note = |beat: u32| Note {
        tick: beat * PPQ,
        key: 72,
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
    for (i, name) in ["Loop", "Low", "High", "Beside"].into_iter().enumerate() {
        let mut seq = Sequence::new(120, 1);
        seq.notes = vec![note(i as u32)];
        let mut t = sequence_track(name.into(), seq, Voice::Square, 0, &[])?;
        t.lane.volume = 1.;
        s.tracks.push(t);
        s.use_phrases(i)?;
        s.loop_clips(&[(i, 0)], Looping::Ticks(0, BAR))?;
        if i > 0 {
            s.slot_clip((i, 0), i, 0)?;
            s.edit_slot(i, 0, |c| c.set_cue(|c| c.looped = true))?;
            s.tracks[i].lane.clips = vec![Clip::blank()];
        }
    }
    s.resize_clips(&[(0, 0)], false, 23 * FULL as i64)?;
    s.set_launch_quantum(Quantum::Bar);
    let at = |folder, index| crate::session::folders::Place { folder, index };
    let id = s.add_folder("Pair", at(0, 1))?;
    s.move_tracks(&[1, 2], at(id, 1))?;
    assert_eq!(s.folder_tracks(id), 1..3);
    s.check_whole()?;
    Ok((s, id))
}

#[test]
fn a_scene_of_a_folder_begins_on_the_bar_line_of_the_session() -> Result<()> {
    // Once from a stop, where the output itself waits for the line, and once
    // while the song plays.
    for stopped in [true, false] {
        let mut room = Room::new();
        let (s, id) = folder()?;
        let (a, b) = (room.seat(song(120., 120)?, 25.), room.seat(s, -30.));
        for k in [a, b] {
            room.join(k);
            room.run(2.)?;
        }
        room.app(a).start_playing()?;
        room.run(3.37)?;
        if !stopped {
            room.app(b).start_playing()?;
            room.run(4.63)?;
        }
        room.app(b).action(Action::Grid(launch::Part::Group(id, 0)))?;
        room.run(0.05)?;
        assert_eq!(room.app(b).live.desk.as_ref().unwrap().len(), 1);
        room.run(11.)?;
        assert!(room.off(b).abs() < 1.5, "{} ms", room.off(b));
        let found = beats(&room, b, 8.);
        // The track beside the folder has a clip in this scene and is silent.
        on(&found, &[0., 1., 2.], 4., 120.);
        let owns: Vec<bool> = (0..4).map(|i| room.app(b).live.owns(i)).collect();
        assert_eq!(owns, [false, true, true, false]);
        // The next playback takes over with nothing of it left behind: another
        // copy may change the tempo after the performance has ended.
        room.app(b).action(Action::Play)?;
        room.run(1.)?;
        assert!(room.app(b).play.is_none());
        room.app(a).tempo_typed(0, "96")?;
        room.run(2.)?;
        room.app(b).cursor = 0;
        room.app(b).start_playing()?;
        room.run(9.)?;
        assert_eq!(room.app(b).now.session.bpm, 96);
        on(&beats(&room, b, 6.), &[0.], 4., 96.);
    }
    Ok(())
}

#[test]
fn the_bars_that_edits_snap_to_are_bars_of_the_session() -> Result<()> {
    let mut room = Room::new();
    let (a, b) = (room.seat(song(120., 120)?, 0.), room.seat(notes()?, 20.));
    for k in [a, b] {
        room.join(k);
        room.run(2.)?;
    }
    room.app(a).start_playing()?;
    room.run(2.71)?;
    room.app(b).cursor = 3 * BEAT;
    room.app(b).start_playing()?;
    room.run(5.)?;
    let apart = {
        let link = room.seats[b].app.sync.meet.link.as_ref().unwrap();
        let view = link.view(room.now());
        room.beat(b) - view.beat(link.clock(room.now()))
    };
    let app = room.app(b);
    app.hands.snap.value = 1;
    app.snap = true;
    for from in [FULL + 30_000, 5 * FULL + 60_000] {
        let line = app.grid(from as f64);
        let own = line as f64 / BEAT as f64;
        let view = app.sync.meet.link.as_ref().unwrap().view(app.moment());
        let phase = view.timeline.phase(own - apart);
        assert!(phase.min(4. - phase) < 0.01, "{line} is {phase} beats off");
    }
    Ok(())
}
