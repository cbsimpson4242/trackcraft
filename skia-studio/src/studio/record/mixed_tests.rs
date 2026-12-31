// SPDX-License-Identifier: GPL-3.0-or-later
//! Notes and audio recorded onto one track, at once or one after the other.
use super::*;
use crate::session::{mixed::Kind, takes::Wanted};

/// Where the clips of one kind are that somebody made.
fn of(r: &Rig, i: usize, kind: Kind) -> Vec<usize> {
    let t = &r.app.now.session.tracks[i];
    let clips = t.lane.clips.iter().enumerate();
    let own = clips.filter(|(_, c)| !c.is_blank() && t.kind(c) == kind);
    own.map(|c| c.0).collect()
}
/// The left side of what a clip of audio plays.
fn sound(t: &Track, c: &Clip) -> Vec<f32> {
    let mut out = vec![0f32; c.len as usize * 2];
    let mut scratch = out.clone();
    let mut media = t.media_for(Kind::Audio).reader().unwrap();
    c.mix(&mut media, c.offset, &mut out, &mut scratch).unwrap();
    out.chunks_exact(2).map(|f| f[0]).collect()
}
fn struck(r: &Rig, i: usize, p: Place) -> Vec<(u32, u8)> {
    let seq = r.app.now.session.content(i, p).unwrap();
    seq.notes.iter().map(|n| (n.tick, n.key)).collect()
}
fn both(tracks: Vec<Track>) -> Result<Rig> {
    let mut r = Rig::new(tracks)?;
    r.now.session.tracks[0].lane.record.takes = Wanted::Both;
    r.arm(&[0])?;
    Ok(r)
}

/// Armed for both, a track gets two clips over the same time, in one step.
#[test]
fn both_kinds_are_recorded_at_once_into_a_clip_each() -> Result<()> {
    for start in [keys(), track("Voice", 480_000, |_| 0.)] {
        let plays = start.takes_notes();
        let mut start = start;
        start.lane.clips = vec![Clip::blank()];
        let mut r = both(vec![start])?;
        let old = r.now.session.clone();
        r.toggle_record()?;
        r.until(30_000)?;
        r.key(BEAT, 60, 100);
        r.key(BEAT + 9_000, 60, 0);
        r.until(100_000)?;
        r.finish()?;
        assert_eq!(r.undo.len(), 1, "{}", r.status);
        let (notes, audio) = (of(&r, 0, Kind::Notes), of(&r, 0, Kind::Audio));
        assert_eq!((notes.len(), audio.len()), (1, 1));
        assert_eq!(struck(&r, 0, Place::Clip(notes[0])), [(480, 60)]);
        let t = &r.now.session.tracks[0];
        assert_eq!(t.lane.mute_keys(), !plays);
        let c = &t.lane.clips[audio[0]];
        let x = sound(t, c);
        for (n, x) in x.iter().enumerate().take(90_000).skip(300) {
            let at = c.start as usize + n;
            assert_eq!(*x, sung(at as i64), "at {at}");
        }
        // It is stored and opened like that, and taken back at once.
        let path = r._dir.path().join("Both.tcs");
        r.now.session.save(&path, false)?;
        assert_eq!(Session::open(&path)?.tracks[0].lane, t.lane);
        r.action(Undo)?;
        assert_eq!(r.now.session.tracks[0].lane, old.tracks[0].lane);
    }
    Ok(())
}
/// Every round of a loop is a take of both, and each has a comp of its own.
#[test]
fn rounds_of_a_loop_are_takes_of_both_kinds() -> Result<()> {
    let mut r = both(vec![keys()])?;
    r.arrange.cycle = Some((0, 96_000));
    r.looping = true;
    r.toggle_record()?;
    for round in 0..2u64 {
        let at = round * 96_000 + BEAT;
        r.until(at + 5_000)?;
        r.key(at, 60 + round as u8, 100);
        r.key(at + 9_000, 60 + round as u8, 0);
    }
    r.until(2 * 96_000 + 20_000)?;
    r.finish()?;
    let (notes, audio) = (of(&r, 0, Kind::Notes), of(&r, 0, Kind::Audio));
    assert_eq!((notes.len(), audio.len()), (1, 1));
    let both = [notes[0], audio[0]];
    assert!(both.iter().all(|j| takes(&r, 0, *j) >= 2), "{}", r.status);
    // Another take of the audio leaves the notes alone.
    let keys = struck(&r, 0, Place::Clip(notes[0]));
    let choose = |t: &mut session::takes::Takes| {
        t.choose(0, 96_000, Some(0))?;
        Ok(vec![(0, 96_000)])
    };
    let mut s = r.now.session.clone();
    s.edit_takes(0, Place::Clip(audio[0]), choose)?;
    r.now.session = s;
    assert_eq!(struck(&r, 0, Place::Clip(notes[0])), keys);
    let t = &r.now.session.tracks[0];
    let x = sound(t, &t.lane.clips[of(&r, 0, Kind::Audio)[0]]);
    assert!((1_000..90_000).all(|n| x[n] == sung(n as i64)));
    Ok(())
}
/// What a track has of the other kind is there afterwards and plays meanwhile.
#[test]
fn audio_is_recorded_beside_the_notes_of_an_instrument() -> Result<()> {
    let mut start = keys();
    let mut s = Session {
        tracks: vec![start.clone()],
        ..Session::default()
    };
    let note = session::Note {
        tick: 0,
        key: 60,
        len: 400,
        velocity: 100,
        expression: Default::default(),
        ops: Default::default(),
    };
    s.lay_notes(0, 0, 192_000, vec![note])?;
    std::mem::swap(&mut start, &mut s.tracks[0]);
    let mut r = Rig::new(vec![start])?;
    r.arm(&[0])?;
    // Usual, notes, audio.
    assert_eq!(r.kinds_name(0), "Notes, as it plays");
    r.kinds_step(0, 1)?;
    r.kinds_step(0, 1)?;
    assert_eq!(r.kinds_name(0), "Audio");
    r.cursor = 48_000;
    r.toggle_record()?;
    r.until(120_000)?;
    assert!(r.kinds_step(0, 1).is_err());
    r.finish()?;
    let (notes, audio) = (of(&r, 0, Kind::Notes), of(&r, 0, Kind::Audio));
    assert_eq!((notes.len(), audio.len()), (1, 1));
    assert_eq!(struck(&r, 0, Place::Clip(notes[0])), [(0, 60)]);
    let t = &r.now.session.tracks[0];
    assert_eq!(t.lane.clips[notes[0]].len, 192_000);
    let c = &t.lane.clips[audio[0]];
    assert_eq!(sound(t, c)[1_000], sung(c.start as i64 + 1_000));
    // The notes beneath it do not keep it from being a new clip with a name.
    assert_eq!(c.name(), format!("{} audio 1", t.lane.name));
    Ok(())
}
/// A slot holds one clip, so the audio goes into the next free one.
#[test]
fn both_kinds_go_into_two_slots() -> Result<()> {
    for start in [keys(), track("Voice", 480_000, |_| 0.)] {
        let plays = start.takes_notes();
        // A song that is still playing when the first bar is recorded.
        let mut r = both(vec![start, track("Long", 480_000, |_| 0.)])?;
        for t in &mut r.now.session.tracks {
            t.lane.slots = Some(vec![None; 8]);
        }
        let bar = session::launcher::Quantum::Bar;
        r.now.session.set_launch_quantum(bar);
        r.now.session.launcher.take_bars = 1;
        r.tab = Tab::Tools(9);
        r.live.slot = 1;
        r.app.slot_act(0, 1)?;
        let start = r.app.live.take.as_ref().unwrap().start;
        r.until(start + 30_000)?;
        r.key(start + BEAT, 60, 100);
        r.key(start + BEAT + 9_000, 60, 0);
        while r.app.live.take.is_some() {
            r.turn()?;
        }
        r.until(start + 3 * 96_000)?;
        let t = &r.now.session.tracks[0];
        let filled: Vec<_> = (0..8).filter(|j| t.lane.slot(*j).is_some()).collect();
        assert_eq!(filled, [1, 2], "{}", r.status);
        let [notes, audio] = [1, 2].map(|j| t.lane.slot(j).unwrap());
        assert!(t.lane.keys(notes) && !t.lane.keys(audio));
        assert_eq!((notes.len, audio.len), (96_000, 96_000));
        assert_eq!(t.lane.mute_keys(), !plays);
        // One beat into the clip, wherever its part of the notes begins.
        let from = t.shown(Place::Slot(1)).unwrap().0 as u32;
        assert_eq!(struck(&r, 0, Place::Slot(1)), [(from + 480, 60)]);
        let x = sound(t, audio);
        assert!((0..96_000).all(|i| x[i] == sung((start + i as u64) as i64)));
        // The first of them goes on playing. The track has one at a time.
        assert_eq!(r.app.live.sounding(0), plays.then_some(1));
        r.action(Play)?;
    }
    Ok(())
}
