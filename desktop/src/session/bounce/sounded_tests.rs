// SPDX-License-Identifier: GPL-3.0-or-later
//! Notes that are printed for an edit of sound, held against what they played.
use super::*;
use crate::{
    audio::{
        graph_tests::assert_same,
        modulation::{Kind as Mover, Modulator},
        sound::{Kind as Device, Module},
        tests::render,
        Playback,
    },
    session::{
        join::Joined,
        mixed::tests::{bytes, keys, mixed, opened, song},
        stems::{
            place::{self, Plan},
            Quality, Ways,
        },
    },
};
use std::sync::Arc;

/// Notes and audio on one track, with a device behind both and a fader.
fn both() -> Result<Session> {
    let mut s = mixed()?;
    let t = &mut s.tracks[0];
    let mut drive = Module::new(Device::Gain);
    drive.params[0] = -4.;
    t.lane.sound.insert(None, drive)?;
    t.lane.sound.enabled = true;
    (t.lane.volume, t.lane.pan) = (0.6, 0.3);
    s.use_phrases_everywhere()?;
    Ok(s)
}
/// Its clips of notes, and those of audio.
fn places(s: &Session) -> (Vec<usize>, Vec<usize>) {
    let t = &s.tracks[0];
    (0..t.lane.clips.len()).partition(|j| t.keys(&t.lane.clips[*j]))
}
fn join(s: &Session, clips: &[usize]) -> Result<Session> {
    assert!(s.blends(0, clips));
    let dir = tempfile::tempdir()?;
    let all: Vec<_> = clips.iter().map(|j| (0, *j)).collect();
    let order = s.sound_order(&all)?;
    let quiet = stretch::Progress::default();
    let by = s.sounded(&order, &all, dir.path(), &quiet)?;
    let j: Joined = s.join_sounded(0, &by, &quiet)?;
    assert!(j.printed);
    let mut new = s.clone();
    new.place_joined(j)?;
    new.check_whole()?;
    Ok(new)
}
/// The same samples, to the bit, and nothing behind them.
#[track_caller]
fn same(a: &[f32], b: &[f32], what: &str) {
    let long = if a.len() > b.len() { a } else { b };
    assert!(long[a.len().min(b.len())..].iter().all(|x| *x == 0.), "{what}: rings on");
    let apart = a.iter().zip(b).position(|(a, b)| a != b);
    assert_eq!(apart.map(|i| i / 2), None, "{what}");
}

/// To the bit, on any number of threads, in an export and in live play.
#[test]
fn notes_and_audio_become_one_clip_that_sounds_the_same() -> Result<()> {
    let s = both()?;
    let was = render(&s)?;
    assert!(was.iter().any(|x| x.abs() > 0.05));
    let (notes, audio) = places(&s);
    assert_eq!((notes.len(), audio.len()), (2, 2));
    for (what, own) in [
        ("one of each", vec![notes[0], audio[0]]),
        ("the later ones", vec![notes[1], audio[1]]),
        ("all of them", (0..4).collect()),
    ] {
        let clips = || own.iter().map(|j| &s.tracks[0].lane.clips[*j]);
        let (from, to) = (clips().map(|c| c.start).min(), clips().map(Clip::end).max());
        let new = join(&s, &own)?;
        let l = &new.tracks[0].lane;
        assert_eq!(l.clips.len(), 5 - own.len(), "{what}");
        let made = l.clips.iter().find(|c| !s.tracks[0].lane.clips.contains(c));
        let made = made.context("no new clip")?;
        assert!(made.audio && !made.past && Some(made.start) == from, "{what}");
        // The last note may ring on behind its clip.
        assert!(Some(made.end()) >= to, "{what}");
        same(&render(&new)?, &was, what);
        assert!(assert_same(&new, 1, 60_000, 1)?, "{what}");
        let (_play, mut ear) = Playback::silent(&new, 0, false)?;
        same(ear.hear(was.len() / 2).as_flattened(), &was, what);
        // It is opened again as it is.
        let file = bytes(&new)?;
        let again = opened(&file)?;
        assert!(render(&again)? == render(&new)?, "{what}");
    }
    // Clips of one kind need nothing of this.
    assert!(!s.blends(0, &notes) && !s.blends(0, &audio) && !s.blends(1, &[0]));
    Ok(())
}
/// What is behind the devices cannot be one clip with what goes through them.
/// Everything is printed behind them, then.
#[test]
fn clips_behind_the_devices_take_the_notes_along() -> Result<()> {
    let mut s = both()?;
    let (notes, audio) = places(&s);
    s.tracks[0].lane.clips[audio[0]].past = true;
    let was = render(&s)?;
    for own in [vec![notes[0], audio[0]], (0..4).collect()] {
        let new = join(&s, &own)?;
        let clips = &new.tracks[0].lane.clips;
        let made = clips.iter().find(|c| !s.tracks[0].lane.clips.contains(c));
        assert!(made.is_some_and(|c| c.past && c.audio));
        let now = render(&new)?;
        let apart = now.iter().zip(&was).map(|(a, b)| (a - b).abs());
        assert!(apart.fold(0., f32::max) < 1e-6);
    }
    Ok(())
}
#[test]
fn one_clip_of_both_kinds_leaves_who_follows_the_song_where_it_was() -> Result<()> {
    let mut s = both()?;
    let all = &mut s.tracks[0].lane.modulation;
    let id = all.add(Modulator::new(Mover::Song, Home::Track))?;
    all.connect(id, 0, Param::Gain, 0.5, String::new())?;
    let was = render(&s)?;
    let new = join(&s, &[0, 1, 2, 3])?;
    assert_eq!(new.course(), s.course());
    same(&render(&new)?[..was.len()], &was, "joined");
    Ok(())
}
#[test]
fn notes_that_nothing_plays_say_so() -> Result<()> {
    let mut s = both()?;
    s.tracks[0].lane.rest.instrument = true;
    let why = s.sound_order(&[(0, 0), (0, 1), (0, 2), (0, 3)]).unwrap_err();
    assert!(why.to_string().contains("Reactivate it"), "{why}");
    Ok(())
}
#[test]
fn notes_that_hardware_plays_are_not_taken_ahead_of_it() -> Result<()> {
    let mut s = both()?;
    let (notes, audio) = places(&s);
    let notes: Vec<_> = notes.into_iter().map(|j| (0, j)).collect();
    let order = s.sound_order(&notes)?;
    assert!(order.point == Point::Raw && s.bounce_needs(&order, true)?.is_empty());
    s.flat(0)?;
    let mut synth = Module::new(Device::HardwareSynth);
    let at = synth.kind.specs().iter().position(|s| s.name == "Return");
    synth.params[at.unwrap()] = crate::audio::io::Jack::code(Some(crate::audio::io::Jack::Pair(2)));
    s.tracks[0].lane.sound.insert(None, synth)?;
    // Ahead of it there is silence.
    let why = s.flat(0).unwrap_err().to_string();
    assert!(why.contains("Hardware plays its notes"), "{why}");
    // It gave back what it heard of the whole track. Audio that comes in behind
    // it is no part of that, and audio that goes through it is.
    audio.iter().for_each(|j| s.tracks[0].lane.clips[*j].past = true);
    let order = s.sound_order(&notes)?;
    assert_eq!(order.point, Point::Devices);
    assert_eq!(s.bounce_needs(&order, true)?, [s.tracks[0].lane.name.clone()]);
    audio.iter().for_each(|j| s.tracks[0].lane.clips[*j].past = false);
    let why = s.sound_order(&notes).unwrap_err().to_string();
    assert!(why.contains("not single clips of it"), "{why}");
    // Switched off, the instrument here plays again.
    s.tracks[0].lane.sound.modules.iter_mut().for_each(|m| m.on &= m.kind != Device::HardwareSynth);
    s.flat(0)?;
    assert_eq!(s.sound_order(&notes)?.point, Point::Raw);
    Ok(())
}

// --------------------------------------------------------------------- stems

fn plan(s: &Session, what: place::What) -> Result<Arc<Plan>> {
    Ok(Arc::new(s.split_plan(&place::Order {
        what,
        ways: Ways::Two,
        quality: Quality::Fast,
    })?))
}
fn split(s: &Session, what: place::What) -> Result<Session> {
    let dir = tempfile::tempdir()?;
    let done = plan(s, what)?.run(None, dir.path(), &Default::default())?;
    let mut new = s.clone();
    new.place_stems(&done)?;
    Ok(new)
}
/// The stems add up to what the notes played, and the notes are still there.
#[test]
fn notes_are_split_by_their_sound_and_stay_silenced() -> Result<()> {
    use place::What;
    let s = both()?;
    let was = render(&s)?;
    let (notes, audio) = places(&s);
    let first = |j: usize| (0, j);
    let all = |own: &[usize]| What::Clips(own.iter().copied().map(first).collect());
    let old = &s.tracks[0].lane;
    for (what, order, own) in [
        ("one", all(&notes[..1]), notes[..1].to_vec()),
        ("both", all(&notes), notes.clone()),
        ("with audio", all(&[notes[1], audio[1]]), vec![notes[1], audio[1]]),
    ] {
        let new = split(&s, order)?;
        assert_eq!(new.tracks.len(), 3, "{what}");
        near(&render(&new)?, &was, 2e-5, what);
        let l = &new.tracks[0].lane;
        for (j, (a, b)) in l.clips.iter().zip(&old.clips).enumerate() {
            let meant = Clip {
                silent: own.contains(&j),
                ..b.clone()
            };
            assert!(*a == meant, "{what}, clip {j}");
        }
        assert!(l.sequence == old.sequence && new.tracks[0].same_audio(&s.tracks[0]), "{what}");
        for t in &new.tracks[1..] {
            assert!(!t.takes_notes() && t.tape.is_none() && t.lane.clips.iter().all(|c| !c.audio));
        }
    }
    Ok(())
}
/// In marked time the audio is meant, and notes only where there is none.
#[test]
fn marked_time_with_notes_alone_is_split_by_their_sound() -> Result<()> {
    use place::What;
    const BEAT: u64 = 24_000;
    let s = both()?;
    let was = render(&s)?;
    let new = split(&s, What::Range(vec![0], (0, BEAT * 8)))?;
    near(&render(&new)?, &was, 2e-5, "both kinds");
    let keys_of = |s: &Session| {
        let t = &s.tracks[0];
        let keys = t.lane.clips.iter().filter(|c| t.keys(c));
        keys.cloned().collect::<Vec<_>>()
    };
    assert!(keys_of(&new) == keys_of(&s));
    let mut s = song(vec![keys()?]);
    s.use_phrases_everywhere()?;
    // Between two notes, as one that is cut begins anew.
    let new = split(&s, What::Range(vec![0], (0, BEAT * 2)))?;
    let parts: Vec<_> = keys_of(&new).iter().map(|c| (c.start, c.len, c.silent)).collect();
    assert_eq!(parts[..2], [(0, BEAT * 2, true), (BEAT * 2, BEAT, false)]);
    // Ahead of the cut it is what it was.
    let n = BEAT as usize * 4;
    near(&render(&new)?[..n], &render(&s)?[..n], 2e-5, "notes alone");
    Ok(())
}
/// The notes are known again by what they play, wherever they went.
#[test]
fn a_split_of_notes_finds_them_again_or_changes_nothing() -> Result<()> {
    use place::What;
    let s = both()?;
    let (notes, _) = places(&s);
    let dir = tempfile::tempdir()?;
    let own = plan(&s, What::Clips(vec![(0, notes[0])]))?;
    let done = own.run(None, dir.path(), &Default::default())?;
    let mut moved = s.clone();
    // Another track may play the very same notes.
    let mut other = keys()?;
    other.lane.name = "Doubled".into();
    moved.tracks.insert(0, other);
    moved.tracks[1].lane.clips[notes[0]].start += 96_000 * 4;
    assert_eq!(moved.split_again(&own)?.what, What::Clips(vec![(1, notes[0])]));
    let start = moved.tracks[1].lane.clips[notes[0]].start;
    moved.place_stems(&done)?;
    assert_eq!(moved.tracks[2].lane.clips[0].start, start);
    // Another note, or a shorter clip.
    let mut other = s.clone();
    other.tracks[0].lane.clips[notes[0]].len /= 2;
    let before = bytes(&other)?;
    let why = other.place_stems(&done).unwrap_err();
    assert!(why.to_string().contains("changed meanwhile"), "{why}");
    assert!(bytes(&other)? == before);
    // A file remembers what is still to be split.
    let mut kept = s.clone();
    kept.stems.waiting = vec![s.split_again(&own)?];
    let again = opened(&bytes(&kept)?)?;
    assert!(again.split_plan(&again.stems.waiting[0]).is_ok());
    // Given up while it prints.
    let stop = stretch::Progress::default();
    stop.cancel();
    assert!(own.run(None, dir.path(), &stop).is_err());
    Ok(())
}
#[track_caller]
fn near(a: &[f32], b: &[f32], most: f32, what: &str) {
    let at = |x: &[f32], i: usize| x.get(i).copied().unwrap_or(0.);
    let apart = (0..a.len().max(b.len())).map(|i| (at(a, i) - at(b, i)).abs());
    let (i, worst) = apart.enumerate().fold((0, 0.), |w, x| if x.1 > w.1 { x } else { w });
    assert!(worst <= most, "{what}: {worst} at frame {}", i / 2);
}

/// What rings on into the next clip sounds as it does without that clip. It is
/// only the instrument, which holds back what sounds at once, that no longer
/// knows of both.
#[test]
fn notes_that_ring_into_the_next_clip_are_printed_as_they_sound_alone() -> Result<()> {
    use crate::session::{notefx, sequence_track, Note, Sequence, Voice};
    const SEAM: u64 = 48_000;
    let mut seq = Sequence::new(120, 1);
    seq.notes = [(0, 48), (480, 55), (960, 60)]
        .map(|(tick, key)| Note {
            tick,
            key,
            len: 400,
            velocity: 90,
            expression: Default::default(),
            ops: Default::default(),
        })
        .to_vec();
    seq.fx = notefx::Chain(vec![notefx::Device::new(notefx::Kind::Echo)]);
    let mut t = sequence_track("Keys".into(), seq, Voice::Saw, 0, &[])?;
    let c = t.lane.clips[0].clone();
    t.lane.clips = [c.slice(0, SEAM), c.slice(SEAM, c.end())].into_iter().flatten().collect();
    let mut s = song(vec![t]);
    s.use_phrases_everywhere()?;
    let was = render(&s)?;
    let without = |k: usize| {
        let mut s = s.clone();
        s.tracks[0].lane.clips[k].silent = true;
        render(&s)
    };
    let (one, two) = (without(1)?, without(0)?);
    let dir = tempfile::tempdir()?;
    let order = s.sound_order(&[(0, 0)])?;
    let by = s.sounded(&order, &[(0, 0)], dir.path(), &Default::default())?;
    let now = render(&by.session)?;
    let seam = SEAM as usize * 2;
    same(&now[..seam], &was[..seam], "ahead of the next clip");
    assert!(one[seam..].iter().any(|x| x.abs() > 0.01), "nothing rings on");
    let apart = one.iter().zip(&two).map(|(a, b)| a + b);
    near(&now[..one.len()], &apart.collect::<Vec<_>>(), 1e-5, "each by itself");
    // Both together are what they were, to the bit.
    let order = s.sound_order(&[(0, 0), (0, 1)])?;
    let by = s.sounded(&order, &[(0, 0), (0, 1)], dir.path(), &Default::default())?;
    // The echoes that the song cut off at its end go on.
    same(&render(&by.session)?[..was.len()], &was, "both");
    Ok(())
}
