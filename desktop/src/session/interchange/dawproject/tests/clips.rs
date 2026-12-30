// SPDX-License-Identifier: GPL-3.0-or-later
//! Clips with notes of their own on their way through the format.
use super::*;
use crate::session::{
    clips::{Looping, Struck},
    takes::Place,
    tempo::{parts, Meter as Signature, Point as Turn},
};

const BEAT: u64 = 24_000;

/// Clips that loop, are linked, lie on each other, ring on and are called by
/// names, in the arrangement and in slots.
fn busy(swing: u8) -> Result<Session> {
    let mut q = Sequence::new(120, 4);
    q.notes = (0..32)
        .map(|k| note(k * 240, 40 + k as u8, 200 + k * 11 % 170, 60 + k as u8))
        .collect();
    q.notes[5].ops.chance = 40;
    q.notes[9].ops.mute = true;
    q.notes[12].expression.slide = 300;
    q.notes[12].expression.curves = (q.notes[12].expression.curves).with(
        expression::Lane::Pan,
        vec![(0, -500), (LIFE / 2, 900), (LIFE, 0)],
    );
    let mut t = sequence_track("Keys".into(), q, Voice::Saw, swing, &[])?;
    t.lane.clips[0].len = BEAT * 4;
    let mut s = Session {
        tracks: vec![t],
        bpm: 120.into(),
        master: 1.,
        ..Session::default()
    };
    s.use_phrases(0)?;
    // The second bar, over and over, from its third beat on.
    s.tracks[0].lane.clips[0].offset = BEAT * 6;
    s.tracks[0].lane.clips[0].len = BEAT * 2;
    s.loop_clips(&[(0, 0)], Looping::Ticks(BAR, BAR * 2))?;
    s.resize_clips(&[(0, 0)], false, BEAT as i64 * 7 + 1_234)?;
    s.each_clip(&[(0, 0)], |c| {
        c.set_cue(|q| (q.name, q.color) = ("Turn".into(), 4))
    })?;
    // Linked, then lying on it, then one of its own that is silent.
    let far = BEAT as i64 * 12;
    let linked = s.copy_clips(&[(0, 0)], far, Some, true)?;
    let last = s.copy_clips(&linked, BEAT as i64 * 5, Some, true)?;
    s.slip_clips(&last, 480)?;
    let own = s.copy_clips(&last, far, Some, false)?;
    s.edit_content(0, Place::Clip(own[0].1), |q| {
        q.notes.retain(|n| n.key % 3 != 0);
        Ok(())
    })?;
    let c = &mut s.tracks[0].lane.clips[own[0].1];
    c.silent = true;
    c.comment = "Without every third".into();
    s.lay_notes(
        0,
        BEAT * 48,
        BEAT * 52,
        vec![note(0, 70, 5_000, 90), note(960, 72, 90, 20)],
    )?;
    let new = s.tracks[0]
        .lane
        .clips
        .iter()
        .position(|c| c.start == BEAT * 48);
    let new = new.context("no clip")?;
    let c = &mut s.tracks[0].lane.clips[new];
    c.notes.as_mut().context("no notes")?.ring = true;
    s.resize_clips(&[(0, new)], false, -(BEAT as i64))?;
    s.slot_clip((0, linked[0].1), 0, 1)?;
    s.slot_clip((0, new), 0, 0)?;
    s.tidy_phrases()?;
    s.check_whole()?;
    Ok(s)
}
fn wound(s: &mut Session) -> Result<()> {
    let turn = |beat, bpm: f64, ramp| Turn {
        at: parts(beat),
        bpm: bpm.into(),
        ramp,
    };
    let sign = |beat, over, under| Signature {
        at: parts(beat),
        over,
        under,
    };
    s.retime(
        &[
            turn(0., 104.37, true),
            turn(9.5, 151.2, false),
            turn(16., 90., true),
            turn(31.75, 171.01, false),
        ],
        &[sign(0., 7, 8), sign(3.5, 3, 4), sign(9.5, 13, 16)],
    )?;
    Ok(())
}
fn played(s: &Session, i: usize) -> Vec<Struck> {
    let all = s.tracks[i].notes_between((0, MAX_FRAMES));
    all.into_iter().map(|x| x.1).collect()
}

#[test]
fn clips_with_notes_of_their_own_return_exactly() -> Result<()> {
    let dir = tempfile::tempdir()?;
    for (swing, winds) in [(0, false), (20, false), (0, true), (20, true)] {
        let mut s = busy(swing)?;
        if winds {
            wound(&mut s)?;
        }
        let back = round(&s, dir.path(), |_| {})?.session;
        assert_eq!(s.tracks[0].lane.slots, back.tracks[0].lane.slots);
        for (x, y) in s.tracks[0]
            .lane
            .clips
            .iter()
            .zip(&back.tracks[0].lane.clips)
        {
            assert_eq!(x, y, "{swing} {winds}");
        }
        same(&s, &back);
        assert!(part(&s)? == part(&back)?);
        let folder = dir.path().join(format!("{swing} {winds}"));
        super::super::super::write_folder(&s, "x", &folder, &Progress::default())?;
        same(
            &s,
            &super::super::super::open(&folder, &Progress::default())?.session,
        );
    }
    // And with all the rest, after the first edit.
    for mut s in [rich()?, richest()?] {
        s.use_phrases_everywhere()?;
        assert!(s.tracks.iter().any(|t| t.lane.phrased()));
        same(&s, &round(&s, dir.path(), |_| {})?.session);
    }
    Ok(())
}
#[test]
fn earlier_projects_return_exactly_after_their_first_edit() -> Result<()> {
    let dir = tempfile::tempdir()?;
    for (name, file) in crate::audio::stage_tests::files()? {
        let path = dir.path().join(name).with_extension("tcs");
        std::fs::write(&path, file)?;
        let s = Session::open(&path)?;
        // Curves over others are exchanged as what they come to, see `layers`.
        let mut s = s.flattened().unwrap_or(s);
        s.use_phrases_everywhere()?;
        same(&s, &round(&s, dir.path(), |_| {}).context(name)?.session);
    }
    Ok(())
}
/// Another program gets loops as loops, and every note where it is heard.
#[test]
fn others_get_loops_and_what_is_heard() -> Result<()> {
    let dir = tempfile::tempdir()?;
    for winds in [false, true] {
        let mut s = busy(0)?;
        if winds {
            wound(&mut s)?;
        }
        // They cut what rings on, and play what never sounds here.
        for c in &mut s.tracks[0].lane.clips {
            c.notes.as_mut().context("no notes")?.ring = false;
        }
        let was = played(&s, 0);
        let mut report = Report::default();
        let path = dir.path().join(format!("{winds}.dawproject"));
        write(&s, "x", &path, &Progress::default(), &mut report)?;
        assert!(report.to_string().contains("Linked clips"), "{report}");
        let back = round(&s, dir.path(), |all| all.retain(|e| e.0 != EXTRA))?.session;
        let (a, b) = (&s.tracks[0].lane, &back.tracks[0].lane);
        assert_eq!(a.clips.len(), b.clips.len());
        for ((x, end), y) in a.clips.iter().zip(s.tracks[0].clip_ends()).zip(&b.clips) {
            assert_eq!((x.start, x.silent, x.name()), (y.start, y.silent, y.name()));
            assert!(end.abs_diff(y.end()) <= 1, "{end} {}", y.end());
            assert_eq!(x.repeat().map(|r| r.len), y.repeat().map(|r| r.len));
            assert!(!y.linked());
        }
        let now = played(&back, 0);
        // The one that never sounds has no mark in the format and is left out.
        let was: Vec<_> = was.iter().filter(|x| !x.note.ops.mute).collect();
        assert_eq!(was.len(), now.len());
        for (x, y) in was.iter().zip(&now) {
            let near = |a: u64, b: u64| a.abs_diff(b) <= 60;
            assert_eq!((x.note.key, x.note.velocity), (y.note.key, y.note.velocity));
            assert!(near(x.start, y.start) && near(x.end, y.end), "{x:?} {y:?}");
        }
    }
    Ok(())
}
/// One clip that was moved elsewhere takes nothing from the others.
#[test]
fn a_clip_that_was_changed_elsewhere_leaves_the_others_as_they_were() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut s = busy(0)?;
    s.tracks[0]
        .lane
        .clips
        .iter_mut()
        .for_each(|c| c.silent = false);
    s.tidy_phrases()?;
    let last = s.tracks[0].lane.clips.last().context("no clips")?.start as f64 / BEAT as f64;
    let mut found = false;
    let back = round(&s, dir.path(), |all| {
        let xml = String::from_utf8(all[0].1.clone()).unwrap();
        let old = format!("<Clip time=\"{last:?}\"");
        found = xml.contains(&old);
        all[0].1 = xml.replace(&old, "<Clip time=\"80.0\"").into_bytes();
    })?;
    assert!(found);
    let (a, b) = (&s.tracks[0].lane, &back.session.tracks[0].lane);
    let n = a.clips.len() - 1;
    assert_eq!(b.clips[n].start, BEAT * 80);
    assert_eq!(a.sequence, b.sequence);
    let ends = s.tracks[0].clip_ends();
    for ((x, end), y) in a.clips.iter().zip(ends).zip(&b.clips).take(n) {
        // What was under others is only known while they are there.
        assert_eq!((x.start, x.offset, &x.notes), (y.start, y.offset, &y.notes));
        assert_eq!(y.end(), end);
    }
    Ok(())
}
