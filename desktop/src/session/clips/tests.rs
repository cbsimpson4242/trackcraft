// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::audio::tests::render;
use crate::session::{
    launcher::{After, Quantum},
    stretch::Progress,
    takes::Place,
};

mod reform;

const BEAT: u64 = 24_000;
const FULL: u64 = BEAT * 4;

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
/// A track at 120 with a note on every beat, each another key.
fn track(bars: u32) -> Result<Track> {
    let mut seq = Sequence::new(120, bars);
    seq.notes = (0..bars * 4)
        .map(|k| note(k * PPQ, 48 + k as u8, 200))
        .collect();
    sequence_track("Keys".into(), seq, Voice::Saw, 0, &[])
}
fn song(tracks: Vec<Track>) -> Session {
    Session {
        tracks,
        bpm: 120.into(),
        master: 1.,
        ..Session::default()
    }
}
fn window(start: u64, offset: u64, len: u64) -> Clip {
    Clip {
        start,
        offset,
        len,
        ..Clip::default()
    }
}
/// One clip of four bars that has its notes to itself.
fn one() -> Result<Session> {
    let mut s = song(vec![track(4)?]);
    s.use_phrases(0)?;
    Ok(s)
}
fn view(s: &mut Session, j: usize) -> &mut View {
    s.tracks[0].lane.clips[j].notes.as_mut().unwrap()
}
/// Keys with the beat they are heard on.
fn heard(s: &Session, i: usize) -> Vec<(f64, u8)> {
    let mut all: Vec<_> = s.tracks[i]
        .notes_between((0, MAX_FRAMES))
        .iter()
        .map(|(_, x)| (x.start as f64 / BEAT as f64, x.note.key))
        .collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    all
}
fn reopened(s: &Session) -> Result<Session> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("x.tcs");
    s.save(&path, false)?;
    let back = Session::open(&path)?;
    let again = dir.path().join("y.tcs");
    back.save(&again, false)?;
    assert!(std::fs::read(&path)? == std::fs::read(&again)?);
    Ok(back)
}

#[test]
fn a_loop_plays_its_part_until_the_clip_ends() -> Result<()> {
    let mut s = one()?;
    // From the second beat on, over and over the second bar.
    view(&mut s, 0).repeat = Some(Repeat {
        from: BAR,
        len: BAR,
    });
    let c = &mut s.tracks[0].lane.clips[0];
    (c.start, c.offset, c.len) = (FULL, BEAT, FULL * 3 + BEAT * 2);
    let keys = [49, 50, 51, 52, 53, 54, 55, 52, 53, 54, 55, 52, 53, 54];
    let want: Vec<_> = (0..).map(|k| 4. + k as f64).zip(keys).collect();
    assert_eq!(heard(&s, 0), want);
    let mut plain = song(vec![track(4)?]);
    plain.tracks[0].lane.clips = vec![
        window(FULL, BEAT, BEAT * 7),
        window(FULL + BEAT * 7, FULL, FULL),
        window(FULL + BEAT * 11, FULL, BEAT * 3),
    ];
    assert!(render(&s)? == render(&plain)?);
    assert!(render(&reopened(&s)?)? == render(&s)?);
    Ok(())
}

#[test]
fn a_loop_can_start_inside_its_part_and_move_with_its_fades() -> Result<()> {
    let mut s = one()?;
    view(&mut s, 0).repeat = Some(Repeat { from: 0, len: BAR });
    let c = &mut s.tracks[0].lane.clips[0];
    // Three rounds and a bit in, as if the repeats were written out.
    (c.offset, c.len) = (FULL * 3 + BEAT, FULL * 2);
    c.fade_in = Some((FULL * 3 + BEAT, FULL * 4 + BEAT));
    let mut plain = song(vec![track(1)?]);
    let mut seq = Sequence::new(120, 6);
    seq.notes = (0..24)
        .map(|k| note(k * PPQ, 48 + (k % 4) as u8, 200))
        .collect();
    plain.tracks[0] = sequence_track("Keys".into(), seq, Voice::Saw, 0, &[])?;
    let c = &mut plain.tracks[0].lane.clips[0];
    (c.offset, c.len) = (FULL * 3 + BEAT, FULL * 2);
    c.fade_in = Some((FULL * 3 + BEAT, FULL * 4 + BEAT));
    assert_eq!(heard(&s, 0), heard(&plain, 0));
    let (a, b) = (render(&s)?, render(&plain)?);
    let most = a
        .iter()
        .zip(&b)
        .fold(0f32, |m, (a, b)| m.max((a - b).abs()));
    assert!(most < 1e-6, "{most}");
    Ok(())
}

#[test]
fn where_clips_overlap_the_one_that_starts_later_wins() -> Result<()> {
    let mut s = one()?;
    let long = s.tracks[0].lane.clips[0].clone();
    let short = Clip {
        start: BEAT * 4,
        len: BEAT * 2,
        ..long.clone()
    };
    // In whichever order they are kept, and nothing comes back behind it.
    for clips in [
        vec![long.clone(), short.clone()],
        vec![short.clone(), long.clone()],
    ] {
        s.tracks[0].lane.clips = clips;
        let want = [48, 49, 50, 51, 48, 49];
        let want: Vec<_> = (0..).map(|k| k as f64).zip(want).collect();
        assert_eq!(heard(&s, 0), want);
        let mut plain = song(vec![track(4)?]);
        plain.tracks[0].lane.clips = vec![window(0, 0, FULL), window(FULL, 0, BEAT * 2)];
        let (a, b) = (render(&s)?, render(&plain)?);
        let n = b.len().min(a.len());
        assert!(a[..n] == b[..n] && a[n..].iter().all(|x| *x == 0.));
    }
    // A muted one wins nothing.
    let hush = Clip {
        silent: true,
        ..short.clone()
    };
    s.tracks[0].lane.clips = vec![long.clone(), hush];
    assert_eq!(heard(&s, 0).len(), 16);
    // Of two that start together, the one that was put there last.
    let up = Clip {
        offset: BEAT * 8,
        len: FULL,
        ..long.clone()
    };
    s.tracks[0].lane.clips = vec![long.clone(), up.clone()];
    assert_eq!(heard(&s, 0)[0], (0., 56));
    s.tracks[0].lane.clips = vec![up, long];
    assert_eq!(heard(&s, 0)[0], (0., 48));
    assert_eq!(heard(&s, 0).len(), 16);
    Ok(())
}

#[test]
fn held_notes_end_with_their_clip_unless_it_lets_them_ring() -> Result<()> {
    let mut s = one()?;
    s.edit_content(0, Place::Clip(0), |q| {
        q.notes = vec![note(0, 60, BAR * 2)];
        Ok(())
    })?;
    s.tracks[0].lane.clips[0].len = FULL;
    let tail = |s: &Session| -> Result<f32> {
        let x = render(s)?;
        let from = (FULL * 2 + 4_800) as usize;
        Ok(x.get(from..)
            .map_or(0., |x| x.iter().fold(0f32, |m, x| m.max(x.abs()))))
    };
    assert_eq!(tail(&s)?, 0.);
    view(&mut s, 0).ring = true;
    assert!(tail(&s)? > 0.01);
    // Over the clip that follows, too, but not past the note's own end.
    let x = render(&s)?;
    let end = (FULL as usize * 2 + 9_600) * 2;
    assert!(x.len() < end || x[end..].iter().all(|x| *x == 0.));
    assert_eq!(s.tracks[0].notes_between((FULL, FULL * 2)).len(), 1);
    assert!(render(&reopened(&s)?)? == x);
    Ok(())
}

#[test]
fn a_copy_is_independent_and_a_linked_one_is_not() -> Result<()> {
    let mut s = one()?;
    let size = s.tracks[0].lane.sequence.as_ref().unwrap().notes.len();
    let own = s.duplicate_clips(&[(0, 0)], false)?;
    assert_eq!(own, [(0, 1)]);
    // Until one of them is edited, there is nothing to store twice.
    assert_eq!(
        s.tracks[0].lane.sequence.as_ref().unwrap().notes.len(),
        size
    );
    let twin = s.duplicate_clips(&[(0, 0)], true)?[0].1;
    s.tracks[0].lane.clips[twin].start = FULL * 8;
    assert_eq!(s.tracks[0].lane.links(Place::Clip(0)), 1);
    assert_eq!(s.tracks[0].lane.links(Place::Clip(1)), 0);
    let before = render(&s)?;
    s.transpose_clips(&[(0, 0)], 12)?;
    s.tidy_phrases()?;
    let keys: Vec<u8> = heard(&s, 0).iter().map(|x| x.1).collect();
    let (low, high) = (48..64, 60..76);
    let want: Vec<u8> = high.clone().chain(low).chain(high).collect();
    assert_eq!(keys, want);
    let after = render(&s)?;
    let part =
        |x: &[f32], k: u64| x[(k * FULL * 8) as usize..((k + 1) * FULL * 8) as usize].to_vec();
    assert!(part(&before, 1)[2_000..] == part(&after, 1)[2_000..]);
    assert!(part(&after, 0) == part(&after, 2));
    // Position, length, offset, loop, name and mute are of each one.
    let c = &mut s.tracks[0].lane.clips[twin];
    (c.offset, c.len, c.silent) = (c.offset + BEAT, FULL, true);
    c.set_cue(|c| c.name = "Other".into());
    let back = reopened(&s)?;
    assert_eq!(back.tracks[0].lane.clips, s.tracks[0].lane.clips);
    assert_eq!(back.tracks[0].lane.links(Place::Clip(twin)), 1);
    assert_eq!(
        back.tracks[0].lane.sequence.as_ref().unwrap().phrases.len(),
        2
    );
    // Alone again.
    let mut s = back;
    assert_eq!(s.unlink_clips(&[(0, twin)])?, 1);
    s.tracks[0].lane.clips[twin].silent = false;
    s.transpose_clips(&[(0, twin)], 1)?;
    s.tidy_phrases()?;
    assert_eq!(heard(&s, 0)[0].1, 60);
    assert_eq!(heard(&s, 0).last().unwrap().1, 65);
    assert_eq!(s.tracks[0].lane.links(Place::Clip(0)), 0);
    Ok(())
}

#[test]
fn an_older_track_keeps_its_sound_and_its_notes_when_it_is_converted() -> Result<()> {
    let mut s = song(vec![track(16)?]);
    let bar = |start: u64, offset: u64, len: u64| window(start * FULL, offset * FULL, len * FULL);
    s.tracks[0].lane.clips = vec![
        bar(0, 2, 2),
        bar(2, 2, 1),
        bar(4, 6, 2),
        bar(5, 9, 2),
        bar(9, 12, 1),
    ];
    let (before, notes) = (render(&s)?, heard(&s, 0));
    let plain = reopened(&s)?;
    assert!(!plain.has_phrases());
    s.use_phrases(0)?;
    assert!(render(&s)? == before);
    assert_eq!(heard(&s, 0), notes);
    let seq = s.tracks[0].lane.sequence.as_ref().unwrap();
    let places: Vec<_> = seq.phrases.iter().map(|p| (p.at, p.bars)).collect();
    assert_eq!(places, [(0, 6), (6, 3), (9, 3), (12, 4)]);
    assert_eq!(seq.notes.len(), 64);
    let lane = &s.tracks[0].lane;
    assert_eq!(lane.links(Place::Clip(0)), 1);
    assert_eq!(lane.links(Place::Clip(2)), 0);
    // They lay on each other and still sound together.
    assert!(lane.clips[3].notes.as_ref().unwrap().over);
    s.tidy_phrases()?;
    assert!(render(&reopened(&s)?)? == before);
    // A new clip on top of them wins over those that have begun, as any other.
    let j = s.draw_clip(0, FULL * 4, FULL * 8)?;
    assert_eq!(j, 5);
    let left = s.tracks[0].notes_between((FULL * 4, FULL * 8));
    assert!(left.len() == 8 && left.iter().all(|x| x.0 == 3));
    Ok(())
}

#[test]
fn clips_can_be_cut_moved_and_shaped_without_changing_their_notes() -> Result<()> {
    let mut s = one()?;
    let all = [(0, 0)];
    // Four beats off the left: what is left stays where it is.
    s.resize_clips(&all, true, FULL as i64)?;
    assert_eq!(heard(&s, 0)[0], (4., 52));
    // And back, over the start of its content into new bars.
    s.tracks[0].lane.clips[0].start += FULL;
    s.resize_clips(&all, true, -(FULL as i64) * 2)?;
    s.tidy_phrases()?;
    assert_eq!(
        (s.tracks[0].lane.clips[0].start, heard(&s, 0)[0]),
        (0, (4., 48))
    );
    assert_eq!(heard(&s, 0).len(), 16);
    // Longer than its content.
    s.resize_clips(&all, false, FULL as i64)?;
    s.tidy_phrases()?;
    assert_eq!(s.tracks[0].lane.clips[0].len, FULL * 6);
    // To what is in it.
    s.fit_clips(&all)?;
    assert_eq!(s.tracks[0].lane.clips[0].len, FULL * 5);
    // Its first two bars again and again.
    s.resize_clips(&all, false, -(FULL as i64) * 3)?;
    s.loop_out(&all, FULL as i64 * 3)?;
    let keys: Vec<_> = heard(&s, 0).iter().map(|x| (x.0 as u32, x.1)).collect();
    let once = |k: u32| [(4 + k, 48), (5 + k, 49), (6 + k, 50), (7 + k, 51)];
    assert_eq!(keys, [once(0), once(8)].concat());
    // A loop that starts earlier begins with the round before.
    s.tracks[0].lane.clips[0].start += FULL * 2;
    s.resize_clips(&all, true, -(FULL as i64))?;
    assert_eq!(heard(&s, 0)[0], (4., 48));
    assert_eq!(heard(&s, 0).len(), 12);
    // Slide what is under it.
    s.loop_clips(&all, Looping::Off)?;
    s.slip_clips(&all, -(PPQ as i64))?;
    s.tidy_phrases()?;
    assert_eq!(heard(&s, 0)[0], (5., 48));
    s.slip_clips(&all, -(BAR as i64) * 4)?;
    s.tidy_phrases()?;
    assert_eq!(heard(&s, 0)[0].0, 21.);
    assert!(s.tracks[0].lane.sequence.as_ref().unwrap().valid());
    reopened(&s)?;
    Ok(())
}

#[test]
fn notes_of_clips_turn_scale_and_move() -> Result<()> {
    let mut s = one()?;
    let all = [(0, 0)];
    s.tracks[0].lane.clips[0].len = FULL;
    s.reverse_clips(&all)?;
    let first: Vec<_> = heard(&s, 0).iter().map(|x| x.1).collect();
    assert_eq!(first, [51, 50, 49, 48]);
    s.reverse_clips(&all)?;
    s.quantize_clips(&all, 960)?;
    assert_eq!(heard(&s, 0), [(0., 48), (2., 49), (2., 50)]);
    s.edit_content(0, Place::Clip(0), |q| {
        q.notes = (0..4).map(|k| note(k * PPQ, 60 + k as u8, 240)).collect();
        Ok(())
    })?;
    s.scale_clips(&all, 1, 2)?;
    s.tidy_phrases()?;
    assert_eq!(s.tracks[0].lane.clips[0].len, FULL / 2);
    assert_eq!(heard(&s, 0), [(0., 60), (0.5, 61), (1., 62), (1.5, 63)]);
    s.scale_clips(&all, 4, 1)?;
    s.tidy_phrases()?;
    assert_eq!(s.tracks[0].lane.clips[0].len, FULL * 2);
    assert_eq!(heard(&s, 0), [(0., 60), (2., 61), (4., 62), (6., 63)]);
    assert!(s.transpose_clips(&all, 70).is_err());
    // Hidden notes are gone after a crop.
    s.crop_clips(&all, Some((BEAT, BEAT * 4)))?;
    s.tidy_phrases()?;
    assert_eq!(heard(&s, 0), [(2., 61)]);
    assert_eq!(s.content(0, Place::Clip(0))?.notes.len(), 1);
    Ok(())
}

#[test]
fn a_clip_is_the_same_after_a_visit_to_the_arrangement() -> Result<()> {
    let mut s = one()?;
    let entries = [
        (0, 0),
        (BEAT * 2, 0),
        (BEAT * 5, 0),
        (0, FULL),
        (BEAT, FULL),
    ];
    for (looped, (entry, len)) in [true, false]
        .into_iter()
        .flat_map(|l| entries.map(|e| (l, e)))
    {
        let mut c = s.tracks[0].lane.clips[0].clone().unlinked();
        c.set_cue(|q| {
            (q.name, q.color, q.looped) = ("Lead".into(), 3, looped);
            (q.quantum, q.legato, q.plays) = (Some(Quantum::Half), true, 3);
            q.next = Some(After::RoundRobin);
            (q.entry, q.loop_start) = (entry, FULL);
            q.loop_len = if len > 0 { FULL * 3 } else { 0 };
        });
        s.put_slot(0, 1, Some(c.clone()))?;
        let mut there = s.clone();
        there.tracks[0].lane.clips = vec![Clip::blank()];
        let end = there.arrange_slot(0, 1, FULL)?;
        let made = there.tracks[0].lane.clips[0].clone();
        assert_eq!(made.end(), end);
        assert_eq!(made.name(), "Lead");
        there.put_slot(0, 1, None)?;
        there.slot_clip((0, 0), 0, 1)?;
        there.edit_slot(0, 1, |c| c.start = 0)?;
        assert_eq!(
            there.tracks[0].lane.slot(1),
            Some(&c),
            "{looped} {entry} {len}"
        );
        // It repeats when it is drawn out.
        let want = if looped {
            FULL * 4 - entry.min(FULL)
        } else {
            FULL * 4 - entry
        };
        assert_eq!(made.len, want);
        assert_eq!(made.repeat().is_some(), looped);
    }
    Ok(())
}

#[test]
fn scenes_and_ranges_go_both_ways() -> Result<()> {
    let mut s = song(vec![track(4)?, track(2)?]);
    for i in 0..2 {
        s.use_phrases(i)?;
    }
    let c = s.tracks[1].lane.clips[0].clone();
    let blank = vec![None; s.scene_count()];
    s.tracks[0].lane.slots = Some(blank.clone());
    s.tracks[1].lane.slots = Some(blank);
    s.put_slot(1, 2, Some(c))?;
    s.slot_clip((0, 0), 0, 2)?;
    let end = s.arrange_scene(2, FULL * 8)?;
    assert_eq!(end, FULL * 12);
    assert_eq!(s.tracks[0].lane.clips.len(), 2);
    assert_eq!(s.tracks[1].lane.clips[1].start, FULL * 8);
    let scene = s.scene_from((FULL * 2, FULL * 9), None, &Progress::default())?;
    s.tidy_phrases()?;
    let slot = s.tracks[0].lane.slot(scene).unwrap();
    assert_eq!(slot.len, FULL * 7);
    let keys: Vec<_> = s.tracks[0]
        .notes_of(slot, u64::MAX)
        .iter()
        .map(|x| x.note.key)
        .collect();
    assert_eq!(keys, [56, 57, 58, 59, 60, 61, 62, 63, 48, 49, 50, 51]);
    assert_eq!(s.tracks[0].lane.clips.len(), 2);
    reopened(&s)?;
    Ok(())
}

#[test]
fn clips_go_to_other_tracks_with_their_links_and_tempo() -> Result<()> {
    let mut s = song(vec![track(4)?, track(1)?]);
    let mut fast = Sequence::new(150, 1);
    fast.notes = vec![note(0, 40, 100)];
    s.tracks[1] = sequence_track("Fast".into(), fast, Voice::Sine, 30, &[])?;
    s.use_phrases(0)?;
    s.duplicate_clips(&[(0, 0)], true)?;
    let both = [(0, 0), (0, 1)];
    let new = s.copy_clips(&both, 0, |_| Some(1), false)?;
    s.tidy_phrases()?;
    assert_eq!(new, [(1, 1), (1, 2)]);
    assert_eq!(s.tracks[1].lane.links(Place::Clip(1)), 1);
    assert_eq!(s.tracks[0].lane.links(Place::Clip(0)), 1);
    let content = s.content(1, Place::Clip(1))?;
    assert_eq!(content.notes, s.content(0, Place::Clip(0))?.notes);
    s.transpose_clips(&[(1, 2)], 5)?;
    assert_eq!(s.content(1, Place::Clip(1))?.notes[0].key, 53);
    assert_eq!(s.content(0, Place::Clip(1))?.notes[0].key, 48);
    reopened(&s)?;
    Ok(())
}

/// One clip holds as many notes as a sequence, and a track several times that.
#[test]
fn a_track_holds_more_notes_than_one_clip() -> Result<()> {
    let mut s = one()?;
    let many = |count: u32| -> Vec<Note> {
        let one = |k: u32| note(k / 100 * 20, (k % 100) as u8, 10);
        (0..count).map(one).collect()
    };
    for k in 0..5 {
        let from = FULL * (10 + k * 20);
        s.lay_notes(0, from, from + FULL * 2, many(12_000))?;
    }
    assert!(s
        .lay_notes(0, 0, FULL * 2, many(MAX_NOTES as u32 + 100))
        .is_err());
    let count = |s: &Session| s.tracks[0].lane.sequence.as_ref().unwrap().notes.len();
    assert_eq!(count(&s), 60_016);
    // There is a limit, and what goes past it changes nothing.
    let why = s.lay_notes(0, 0, FULL * 2, many(12_000)).unwrap_err();
    assert!(why.to_string().contains("65536"), "{why}");
    assert_eq!(count(&s), 60_016);
    s.tidy_phrases()?;
    reopened(&s)?;
    Ok(())
}

/// A copy of a slot, or of a scene, has its notes to itself. A slot that is
/// moved stays linked, also if it was picked up before the first edit.
#[test]
fn slots_keep_their_links_when_they_move_and_not_when_they_are_copied() -> Result<()> {
    let mut old = song(vec![track(4)?]);
    let bar = |k: u64| Some(window(0, FULL * k, FULL));
    old.tracks[0].lane.slots = Some(vec![bar(0), bar(1), bar(0), None, None]);
    let from = old.tracks[0].clone();
    for adopted in [false, true] {
        let mut s = old.clone();
        s.use_phrases(0)?;
        let from = if adopted {
            s.tracks[0].clone()
        } else {
            from.clone()
        };
        let c = from.lane.slot(0).unwrap().clone();
        let slot = |s: &Session, k: usize| s.tracks[0].lane.slot(k).unwrap().clone();
        assert!(slot(&s, 0).linked_to(&slot(&s, 2)));
        s.bring_slot(&from, &c, 0, 3, true)?;
        s.put_slot(0, 0, None)?;
        s.tidy_phrases()?;
        assert!(slot(&s, 3).linked_to(&slot(&s, 2)));
        assert_eq!(s.tracks[0].sequence()?.notes.len(), 16);
        s.paste_slot(&from, &c, 0, 4)?;
        assert!(!slot(&s, 4).linked() && slot(&s, 4).shares(&slot(&s, 2)));
        s.duplicate_scene(3)?;
        s.tidy_phrases()?;
        assert!(!slot(&s, 4).linked() && slot(&s, 3).linked_to(&slot(&s, 2)));
        reopened(&s)?;
    }
    Ok(())
}
/// Rounds beyond the limit would be silent, so a clip does not get them.
#[test]
fn a_clip_repeats_as_often_as_it_is_heard_or_is_not_changed() -> Result<()> {
    let mut s = song(vec![track(1)?]);
    s.loop_clips(&[(0, 0)], Looping::Ticks(0, LEAST))?;
    let round = FULL / 64;
    let len = |s: &Session| s.tracks[0].lane.clips[0].len;
    let edge = |s: &mut Session, to: u64| {
        let by = to as i64 - len(s) as i64;
        s.resize_clips(&[(0, 0)], false, by)
    };
    edge(&mut s, round * MAX_ROUNDS)?;
    let c = &s.tracks[0].lane.clips[0];
    let seq = s.tracks[0].sequence()?;
    assert_eq!(laid::Path::of(&seq, 0, c).runs().count() as u64, MAX_ROUNDS);
    let mut more = s.clone();
    let e = edge(&mut more, round * MAX_ROUNDS + 100).unwrap_err();
    assert!(e.to_string().starts_with("A clip can repeat up to 65536"), "{e}");
    s.loop_clips(&[(0, 0)], Looping::Ticks(0, BAR))?;
    edge(&mut s, round * MAX_ROUNDS + 100)?;
    let e = s.loop_clips(&[(0, 0)], Looping::Ticks(0, LEAST)).unwrap_err();
    assert!(e.to_string().starts_with("A clip can repeat up to 65536"), "{e}");
    Ok(())
}
