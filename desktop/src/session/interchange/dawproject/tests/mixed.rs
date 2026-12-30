// SPDX-License-Identifier: GPL-3.0-or-later
//! Tracks with clips of notes and clips of audio on their way through both
//! formats.
use super::*;
use crate::session::{
    clips::Looping,
    mixed::{self, tests as own},
};

/// Notes that were rendered as they are now. What the oldest songs have differs
/// from it by the last bit.
fn keys() -> Result<Session> {
    let mut s = own::song(vec![own::keys()?]);
    let (seq, voice, swing) = {
        let t = &s.tracks[0];
        (t.sequence()?, t.lane.voice, t.lane.swing)
    };
    // Nothing is rendered for settings that it has already.
    s.resequence(0, seq.clone(), crate::session::Voice::Sine, swing)?;
    s.resequence(0, seq, voice, swing)?;
    Ok(s)
}
/// A track of both kinds.
fn both() -> Result<Session> {
    let mut s = keys()?;
    s.tracks[0].join_kinds(own::sounds()?, 120.into())?;
    Ok(s)
}
/// Both kinds in the arrangement and in slots, one clip behind the devices,
/// one looped, and a track beside it that has notes alone.
fn busy() -> Result<Session> {
    let mut s = both()?;
    let t = &mut s.tracks[0];
    let audio: Vec<usize> = (0..4).filter(|j| t.sound_at(*j)).collect();
    let notes: Vec<usize> = (0..4).filter(|j| !t.sound_at(*j)).collect();
    t.lane.clips[audio[1]].past = true;
    t.lane.sound.insert(None, sound::Module::new(sound::Kind::Gain))?;
    t.lane.sound.modules[0].params[0] = 0.3;
    t.lane.sound.enabled = true;
    s.loop_clips(&[(0, audio[1])], Looping::Shown)?;
    s.slot_clip((0, audio[0]), 0, 1)?;
    s.slot_clip((0, notes[0]), 0, 2)?;
    let mut keys = keys()?.tracks.remove(0);
    keys.lane.name = "Keys".into();
    s.tracks.push(keys);
    s.check_whole()?;
    Ok(s)
}
fn kinds(s: &Session, i: usize) -> Vec<(u64, u64, mixed::Kind)> {
    let t = &s.tracks[i];
    t.lane.clips.iter().map(|c| (c.start, c.len, t.kind(c))).collect()
}

#[test]
fn a_track_of_both_kinds_returns_exactly() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let s = busy()?;
    let mut text = String::new();
    let back = round(&s, dir.path(), |files| {
        text = String::from_utf8_lossy(&files[0].1).into_owned();
    })?;
    // It says so of the track, and each clip says what it holds.
    assert_eq!(text.matches("contentType=\"notes audio\"").count(), 1);
    assert_eq!(text.matches("contentType=\"notes\"").count(), 1);
    same(&s, &back.session);
    let was = heard(&s, dir.path(), "a.wav")?;
    let now = heard(&back.session, dir.path(), "b.wav")?;
    let at = was.iter().zip(&now).position(|(a, b)| a != b);
    assert_eq!(at.map(|i| (i / 2, was[i], now[i])), None);
    assert_eq!(was.len(), now.len());
    // And as a folder, whose audio lies beside that of its notes.
    let path = dir.path().join("folder");
    super::super::super::write_folder(&s, "Both", &path, &Progress::default())?;
    let back = super::super::super::open(&path, &Progress::default())?;
    same(&s, &back.session);
    assert!(heard(&back.session, dir.path(), "c.wav")? == was);
    let files = std::fs::read_dir(path.join("audio"))?.flatten();
    let names: Vec<_> = files.map(|f| f.file_name().to_string_lossy().into_owned()).collect();
    assert!(names.iter().any(|n| n.ends_with("(audio clips).wav")), "{names:?}");
    Ok(())
}
/// Without what only this program writes the kinds are still told apart, and
/// they come back onto one track.
#[test]
fn a_file_of_another_program_may_mix_both_kinds() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let s = both()?;
    let back = round(&s, dir.path(), |files| files.retain(|f| f.0 != EXTRA))?;
    let b = &back.session;
    assert_eq!(b.tracks.len(), 1, "{}", back.report);
    assert!(b.tracks[0].lane.mixed());
    let sorted = |s: &Session| {
        let mut all = kinds(s, 0);
        all.sort_by_key(|c| (c.0, c.2 as u8));
        all
    };
    assert_eq!(sorted(b), sorted(&s));
    assert!(!back.report.to_string().contains("two tracks"));
    // It can be stored like any other project.
    let path = dir.path().join("read.tcs");
    b.save(&path, false)?;
    assert_eq!(Session::open(&path)?.tracks[0].lane, b.tracks[0].lane);
    for kind in mixed::Kind::ALL {
        let half = |s: &Session| -> Result<Vec<f32>> {
            let mut s = s.clone();
            s.tracks[0] = s.tracks[0].half(kind, 120.into())?;
            heard(&s, dir.path(), "half.wav")
        };
        let a = half(&s)?;
        std::fs::remove_file(dir.path().join("half.wav"))?;
        let b = half(b)?;
        std::fs::remove_file(dir.path().join("half.wav"))?;
        let at = a.iter().zip(&b).position(|(a, b)| (a - b).abs() > 1e-5);
        assert!(at.is_none(), "{kind:?}, frame {:?}: {:?}", at.map(|i| i / 2), at.map(|i| (a[i], b[i])));
    }
    let (a, b) = (heard(&s, dir.path(), "a.wav")?, heard(b, dir.path(), "b.wav")?);
    let far = a.iter().zip(&b).map(|(a, b)| (a - b).abs()).fold(0., f32::max);
    assert!(a.len() == b.len() && far < 1e-5, "{far}");
    Ok(())
}
