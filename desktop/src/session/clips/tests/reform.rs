// SPDX-License-Identifier: GPL-3.0-or-later
//! Edits that write notes anew: joins, takes, overdubs, and cuts through clips
//! that lie on each other. What they do to a track of an older project they do
//! to the same track with clips of their own.
use super::*;
use crate::session::{
    join::Pieces,
    notefx,
    takes::{Pass, Take},
};

fn both(s: &Session) -> Result<[Session; 2]> {
    let mut own = s.clone();
    own.use_phrases_everywhere()?;
    Ok([s.clone(), own])
}
fn pass(start: u64, len: u64, notes: &[(u32, u8)], over: bool) -> Pass {
    let notes = notes
        .iter()
        .map(|&(step, key)| note(step * STEP, key, STEP));
    Pass {
        start,
        len,
        take: Take {
            notes: notes.collect(),
            ..Take::default()
        },
        over,
    }
}
fn join(s: &mut Session, what: Pieces) -> Result<usize> {
    let j = s.join(0, &what, &Progress::default())?;
    let k = j.clip;
    s.place_joined(j)?;
    s.tidy_phrases()?;
    Ok(k)
}

#[test]
fn takes_go_into_clips_as_they_went_onto_the_tape() -> Result<()> {
    let mut s = song(vec![track(2)?]);
    s.tracks[0].lane.swing = 30;
    let seq = s.tracks[0].sequence()?;
    s.resequence(0, seq, Voice::Saw, 45)?;
    let [mut old, mut own] = both(&s)?;
    type Step = fn(&mut Session) -> Result<()>;
    let lay = |s: &mut Session, p: Pass| s.lay_passes(0, &[p]).map(|_| ());
    let steps: [Step; 7] = [
        // Over the clip, beside it, before and behind the new one.
        |s| {
            s.lay_passes(0, &[pass(FULL, BEAT * 2, &[(0, 70), (3, 71)], false)])
                .map(|_| ())
        },
        |s| {
            s.lay_passes(0, &[pass(FULL * 4 + 7_000, BEAT, &[(0, 72)], false)])
                .map(|_| ())
        },
        |s| {
            s.lay_passes(0, &[pass(FULL * 3 + BEAT, FULL, &[(1, 73), (5, 74)], true)])
                .map(|_| ())
        },
        |s| {
            s.lay_passes(0, &[pass(FULL * 4, FULL * 2, &[(9, 75), (17, 76)], false)])
                .map(|_| ())
        },
        |s| {
            s.edit_takes(0, Place::Clip(0), |t| {
                t.choose(BEAT, BEAT * 6, Some(1))?;
                Ok(vec![(BEAT, BEAT * 6)])
            })
        },
        |s| s.quantize_take(0, Place::Clip(1), STEP * 2),
        |s| s.remove_take(0, Place::Clip(1), 0),
    ];
    for (k, step) in steps.iter().enumerate() {
        step(&mut old)?;
        step(&mut own)?;
        own.tidy_phrases()?;
        assert_eq!(heard(&own, 0), heard(&old, 0), "step {k}");
        let (a, b) = (render(&own)?, render(&old)?);
        assert_eq!(a.len(), b.len());
        let most = a
            .iter()
            .zip(&b)
            .fold(0f32, |m, (a, b)| m.max((a - b).abs()));
        assert!(most < 1e-6, "step {k}: {most}");
        assert_eq!(
            own.tracks[0].lane.clips.len(),
            own.tracks[0]
                .lane
                .clips
                .iter()
                .filter(|c| c.notes.is_some())
                .count()
        );
        reopened(&own)?;
    }
    // Into a slot, where a clip of its own is made and recorded over.
    for s in [&mut old, &mut own] {
        s.lay_in_slot(0, 5, &[pass(0, FULL, &[(0, 60), (6, 61)], false)], true)?;
        s.lay_in_slot(0, 5, &[pass(BEAT, BEAT, &[(1, 62)], true)], true)?;
        s.tidy_phrases()?;
        lay(s, pass(FULL * 9, FULL, &[(0, 50)], false))?;
        let t = &s.tracks[0];
        let slot = t.lane.slot(5).unwrap();
        let keys: Vec<_> = t
            .notes_of(slot, u64::MAX)
            .iter()
            .map(|x| (x.start, x.note.key))
            .collect();
        assert_eq!(keys.len(), 3, "{keys:?}");
        assert_eq!(slot.comp()?.takes.len(), 2);
    }
    Ok(())
}

#[test]
fn a_pass_over_a_loop_goes_where_it_was_played() -> Result<()> {
    let mut s = one()?;
    s.tracks[0].lane.clips[0].len = FULL;
    s.loop_out(&[(0, 0)], FULL as i64 * 2)?;
    s.duplicate_clips(&[(0, 0)], true)?;
    let before = heard(&s, 0);
    s.lay_passes(
        0,
        &[pass(FULL + BEAT / 2, STEP as u64 * 50, &[(0, 90)], true)],
    )?;
    s.tidy_phrases()?;
    let mut want = before;
    want.push((4.5, 90));
    want.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(heard(&s, 0), want);
    let clips = &s.tracks[0].lane.clips;
    assert_eq!(
        (clips[0].start, clips[0].len, clips[0].repeat()),
        (0, FULL * 3, None)
    );
    assert!(clips[1].repeat().is_some() && !clips[1].linked());
    Ok(())
}

#[test]
fn clips_are_joined_as_they_are_heard() -> Result<()> {
    let bar = |start: u64, offset: u64, len: u64| window(start * BEAT, offset * BEAT, len * BEAT);
    let mut s = song(vec![track(8)?]);
    let seq = s.tracks[0].sequence()?;
    s.resequence(0, seq, Voice::Saw, 30)?;
    s.tracks[0].lane.clips = vec![bar(0, 1, 7), bar(8, 9, 6), bar(20, 3, 4)];
    for what in [
        Pieces::Clips(vec![0, 2]),
        Pieces::Range(BEAT * 2, BEAT * 11),
    ] {
        let [mut old, mut own] = both(&s)?;
        join(&mut old, what.clone())?;
        join(&mut own, what)?;
        assert_eq!(heard(&own, 0), heard(&old, 0));
        assert_eq!(heard(&own, 0), heard(&s, 0));
        let (a, b) = (render(&own)?, render(&old)?);
        let most = a
            .iter()
            .zip(&b)
            .fold(0f32, |m, (a, b)| m.max((a - b).abs()));
        assert!(most < 1e-6, "{most}");
    }
    // Repeats are written out, what is covered goes, and a clip that lies
    // between them goes on being heard on top.
    let mut s = one()?;
    s.tracks[0].lane.clips[0].len = FULL;
    s.loop_out(&[(0, 0)], FULL as i64 * 2)?;
    let c = s.tracks[0].lane.clips[0].clone();
    let top = Clip {
        start: BEAT * 6,
        offset: BEAT * 8,
        len: BEAT * 8,
        ..c.clone().unlinked()
    };
    let last = Clip {
        start: BEAT * 11,
        len: BEAT * 7,
        ..c
    };
    s.tracks[0].lane.clips.extend([top, last]);
    s.loop_clips(&[(0, 1)], Looping::Off)?;
    let before = heard(&s, 0);
    assert_eq!(before.len(), 6 + 5 + 7);
    let k = join(&mut s, Pieces::Clips(vec![0, 2]))?;
    assert_eq!(heard(&s, 0), before);
    assert_eq!(s.tracks[0].lane.clips.len(), 2);
    let c = &s.tracks[0].lane.clips[k];
    assert_eq!((c.start, c.len, c.repeat()), (0, BEAT * 18, None));
    reopened(&s)?;
    Ok(())
}

#[test]
fn nothing_comes_out_from_under_a_clip_when_that_is_cut() -> Result<()> {
    let mut s = one()?;
    let c = s.tracks[0].lane.clips[0].clone();
    s.tracks[0].lane.clips.push(Clip {
        start: BEAT * 4,
        offset: 0,
        len: BEAT * 4,
        ..c
    });
    let before = heard(&s, 0);
    let outside = |x: &(f64, u8)| !(5. ..7.).contains(&x.0);
    let mut cut = s.clone();
    cut.clear_range((BEAT * 5, BEAT * 7), None)?;
    let want: Vec<_> = before.iter().copied().filter(outside).collect();
    assert_eq!(heard(&cut, 0), want);
    let mut cut = s.clone();
    let all = [(0, 0), (0, 1)];
    let (halves, count) = cut.split_clips(&all, BEAT * 6)?;
    // Under the other one there is nothing left to split.
    assert_eq!((halves.len(), count), (3, 1));
    assert_eq!(heard(&cut, 0), before);
    let mut cut = s.clone();
    cut.insert_range(BEAT * 6, BEAT * 2, None)?;
    let later = |x: &(f64, u8)| (if x.0 < 6. { x.0 } else { x.0 + 2. }, x.1);
    assert_eq!(heard(&cut, 0), before.iter().map(later).collect::<Vec<_>>());
    let piece = s.copy_range((BEAT * 6, BEAT * 12), None)?;
    let mut new = s.clone();
    new.paste_range(&piece, FULL * 5, &[0])?;
    let more = before
        .iter()
        .filter(|x| x.0 >= 6.)
        .map(|x| (x.0 + 14., x.1));
    let want: Vec<_> = before.iter().copied().chain(more).collect();
    assert_eq!(heard(&new, 0), want);
    // The one on top starts where the other does.
    let mut same = s.clone();
    same.tracks[0].lane.clips[1].start = 0;
    same.clear_range((BEAT, BEAT * 2), None)?;
    assert_eq!(heard(&same, 0), [(0., 48), (2., 50), (3., 51)]);
    Ok(())
}

#[test]
fn an_overdub_goes_into_the_clip_that_plays_and_leaves_copies_alone() -> Result<()> {
    let mut s = one()?;
    let c = s.tracks[0].lane.clips[0].clone();
    let blank = vec![None; s.scene_count()];
    s.tracks[0].lane.slots = Some(blank);
    s.put_slot(0, 1, Some(c.clone()))?;
    let offset = c.offset;
    s.overdub(0, Place::Slot(1), &[note(60, 99, 10), note(BAR * 9, 1, 1)])?;
    s.tidy_phrases()?;
    let t = &s.tracks[0];
    let slot = t.lane.slot(1).unwrap();
    assert_eq!(slot.offset, offset);
    assert!(t.notes_of(slot, u64::MAX).iter().any(|x| x.note.key == 99));
    assert_eq!(heard(&s, 0).len(), 16);
    assert_eq!(t.lane.sequence.as_ref().unwrap().notes.len(), 33);
    reopened(&s)?;
    Ok(())
}

#[test]
fn edits_of_stored_audio_want_repeats_and_overlaps_printed_first() -> Result<()> {
    let progress = Progress::default();
    let ask = |s: &Session| -> Vec<anyhow::Error> {
        let mut new = s.clone();
        [
            new.warp(0, 0, BEAT, BEAT * 3 / 2).err(),
            new.consolidate(0, (0, BEAT * 2), &progress).err(),
            s.normal_gain(0, 0, None, -1., &progress).err(),
        ]
        .into_iter()
        .flatten()
        .collect()
    };
    let s = one()?;
    assert!(ask(&s).is_empty() && s.flat(0).is_ok());
    let mut looped = s.clone();
    looped.tracks[0].lane.clips[0].len = FULL;
    looped.loop_out(&[(0, 0)], FULL as i64)?;
    let mut covered = s.clone();
    let c = s.tracks[0].lane.clips[0].clone();
    covered.tracks[0].lane.clips.push(Clip {
        start: BEAT * 4,
        len: BEAT,
        ..c
    });
    for s in [looped, covered] {
        assert!(s.written(0).is_ok());
        let all = ask(&s);
        assert_eq!(all.len(), 3);
        assert!(all.iter().all(|e| e.is::<notefx::Unplayed>()), "{all:?}");
    }
    // What such an edit leaves is audio, and says so. The track still has its
    // instrument for others.
    let mut new = s.clone();
    new.warp(0, 0, BEAT, BEAT * 3 / 2)?;
    new.tracks[0].tidy_phrases()?;
    let lane = &new.tracks[0].lane;
    assert!(lane.clips.iter().all(|c| c.audio && c.notes.is_none()));
    assert!(new.tracks[0].takes_notes() && new.tracks[0].tape.is_some());
    reopened(&new)?;
    Ok(())
}
