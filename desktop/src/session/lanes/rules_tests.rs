// SPDX-License-Identifier: GPL-3.0-or-later
//! Every edit that moves clips or time, with a lane under each of the rules.
//! What the switch of older projects did to a curve is the measure: a lane that
//! follows clips comes out as with the switch on, one that stays as with the
//! switch off, and a locked one as it was.
use super::rules::Rule;
use super::*;
use crate::{
    audio::automation::{value, Point, Shape},
    session::{
        clips::Looping,
        elastic::Edit as Bend,
        stretch::Progress,
        tempo::{parts, Point as Beat},
    },
};

const BEAT: u64 = 24_000;
const FULL: u64 = BEAT * 4;
const FIRST: Owner = Owner::Track(0);
const SECOND: Owner = Owner::Track(1);
const LINE: Shape = Shape::Linear;
/// One setting for each rule, in the order of `Rule::ALL`.
pub(super) const THREE: [Param; 3] = [Param::Pan, Param::Volume, Param::Balance];

/// Two tracks with notes, each with a clip of two bars and one of one bar
/// behind a gap, and three curves that move all the time.
pub(super) fn song() -> Result<Session> {
    let mut s = Session {
        bpm: 120.into(),
        ..Session::default()
    };
    for _ in 0..2 {
        let mut seq = Sequence::new(120, 2);
        let note = |k| Note {
            tick: k * PPQ,
            key: 50 + k as u8,
            len: PPQ - 30,
            velocity: 100,
            expression: Default::default(),
            ops: Default::default(),
        };
        seq.notes = (0..8).map(note).collect();
        let t = sequence_track("Keys".into(), seq, Voice::Saw, 0, &[])?;
        s.tracks.push(t);
    }
    s.use_phrases_everywhere()?;
    s.copy_clips(&[(0, 0)], 3 * FULL as i64, Some, false)?;
    for (k, p) in THREE.iter().enumerate() {
        let k = k as u64 + 1;
        let point = |n: u64| {
            let shape = [LINE, Shape::Hold, Shape::Curve(0.4), LINE][n as usize % 4];
            Point::new(k * 700 + n * 11_000, ((n * 37 + k * 13) % 101) as f32 / 100., shape)
        };
        auto::store(&mut s, FIRST, p, (0..60).map(point).collect())?;
    }
    Ok(s)
}
/// One track of audio with a clip in the middle of it.
fn sound() -> Result<Session> {
    let mut t = create("Sound".into(), |w| {
        for i in 0..240_000u64 {
            let x = ((i * 7919 + 13) % 65_536) as f32 / 65_536. - 0.5;
            w.write_sample(x)?;
            w.write_sample(x * 0.5 - 0.1)?;
        }
        Ok(())
    })?;
    let c = &mut t.lane.clips[0];
    (c.start, c.offset, c.len) = (48_000, 24_000, 96_000);
    let mut s = Session::default();
    s.tracks.push(t);
    for (k, p) in THREE.iter().enumerate() {
        let point = |n: u64| {
            let v = ((n * 41 + k as u64 * 17) % 101) as f32 / 100.;
            Point::new(300 + n * 9_000, v, LINE)
        };
        auto::store(&mut s, FIRST, p, (0..40).map(point).collect())?;
    }
    Ok(s)
}
pub(super) fn curve(s: &Session, o: Owner, p: &Param) -> Vec<Point> {
    auto::points(s, o, p).unwrap_or_default()
}
fn bent(mut s: Session) -> Result<Session> {
    let points = [(0, 120., true), (8, 171., true), (24, 96., false)];
    let points = points.map(|(q, bpm, ramp)| Beat {
        at: parts(q as f64),
        bpm: Bpm::from(bpm),
        ramp,
    });
    s.set_tempo_map(&points, &s.meters())?;
    s.conform()?;
    Ok(s)
}

type Edit = fn(&mut Session) -> Result<()>;
/// The same with something that it stands in between.
type Held<'a> = &'a dyn Fn(&mut Session) -> Result<()>;
/// Every edit of clips of notes and of time, and whether it is one of time.
const EDITS: [(&str, bool, Edit); 25] = [
    ("move", false, |s| s.move_clips_along(&[(0, 0)], 2 * FULL as i64 + 5_000, Some, false).map(drop)),
    ("move to another track", false, |s| {
        s.move_clips_along(&[(0, 0)], 0, |_| Some(1), false).map(drop)
    }),
    ("move all", false, |s| s.move_clips_along(&[(0, 0), (0, 1)], 9_000, Some, false).map(drop)),
    ("copy", false, |s| s.copy_clips_along(&[(0, 0)], 6 * FULL as i64, Some, false).map(drop)),
    ("linked copy", false, |s| s.copy_clips_along(&[(0, 0)], 6 * FULL as i64, Some, true).map(drop)),
    ("duplicate", false, |s| s.duplicate_clips_along(&[(0, 0)], false).map(drop)),
    ("repeat", false, |s| s.repeat_clips_along(&[(0, 1)], 9 * FULL, false).map(drop)),
    ("loop out", false, |s| s.loop_out_along(&[(0, 1)], 2 * FULL as i64)),
    ("delete", false, |s| s.delete_clips_along(&[(0, 0)]).map(drop)),
    ("clear a range", false, |s| s.clear_range_along((BEAT, 3 * BEAT), None).map(drop)),
    ("crop", false, |s| s.crop_clips_along(&[(0, 0)], Some((BEAT, 3 * BEAT)))),
    ("split", false, |s| s.split_clips_along(&[(0, 0)], BEAT * 3 + 100).map(drop)),
    ("reverse", false, |s| s.reverse_clips_along(&[(0, 0)])),
    ("half as long", false, |s| s.scale_clips_along(&[(0, 0)], 1, 2)),
    ("twice as long", false, |s| s.scale_clips_along(&[(0, 0)], 2, 1)),
    ("slip", false, |s| s.slip_clips_along(&[(0, 0)], PPQ as i64)),
    ("cut and paste", false, |s| {
        let clips = s.lift_clips(&[(0, 0)])?;
        s.delete_clips_along(&[(0, 0)])?;
        s.drop_clips(&clips, 7 * FULL, 0).map(drop)
    }),
    ("insert time", true, |s| s.insert_range(BEAT, 30_000, None)),
    ("insert time on a track", true, |s| s.insert_range(BEAT, 30_000, Some(&[0]))),
    ("delete time", true, |s| s.delete_range((BEAT, 3 * BEAT), None)),
    ("duplicate time", true, |s| s.duplicate_range((BEAT, 3 * BEAT), None)),
    ("repeat time", true, |s| s.repeat_range((BEAT, 3 * BEAT), 3, None)),
    ("paste time", true, |s| {
        let piece = s.copy_range((BEAT, 3 * BEAT), None)?;
        s.paste_range(&piece, 5 * BEAT, &[0, 1])
    }),
    ("paste time into a gap", true, |s| {
        let piece = s.copy_range((BEAT, 3 * BEAT), None)?;
        s.insert_range(5 * BEAT, piece.len, None)?;
        s.paste_range(&piece, 5 * BEAT, &[0, 1])
    }),
    ("reverse time", false, |s| {
        let turned = s.turned_range((BEAT, 3 * BEAT), None, &Progress::default())?;
        s.place_turned(turned)
    }),
];
/// Those of clips of audio.
const SOUNDS: [(&str, Edit); 5] = [
    ("reverse", |s| {
        let done = s.warped(0, 0, &[Bend::Reverse], &Progress::default())?;
        s.adopt_along(done, (0, 0), true)
    }),
    ("stretch", |s| {
        let done = s.warped(0, 0, &[Bend::Length(120_000)], &Progress::default())?;
        s.adopt_along(done, (0, 0), false)
    }),
    ("move", |s| s.move_clips_along(&[(0, 0)], 30_000, Some, false).map(drop)),
    ("slip", |s| s.slip_clips_along(&[(0, 0)], 4_000)),
    ("split", |s| s.split_clips_along(&[(0, 0)], 90_000).map(drop)),
];

/// Do an edit with a lane under each rule, and compare with the old switch.
pub(super) fn compare(what: &str, base: &Session, edit: impl Fn(&mut Session) -> Result<()>) -> Result<()> {
    let with = |follow: bool, rules: bool| -> Result<Session> {
        let mut s = base.clone();
        s.strands.follow = follow;
        if rules {
            for (p, rule) in THREE.iter().zip(Rule::ALL) {
                s.with_shelf(FIRST, |f| f.set_rule(p, Some(rule)));
            }
        }
        edit(&mut s)?;
        s.conform()?;
        s.check_whole()?;
        Ok(s)
    };
    let (on, off) = (with(true, false)?, with(false, false)?);
    assert!(on.strands.kept.is_empty() && off.strands.kept.is_empty());
    for follow in [false, true] {
        let s = with(follow, true)?;
        let what = format!("{what}, switch {follow}");
        for o in [FIRST, SECOND] {
            assert_eq!(curve(&s, o, &THREE[0]), curve(&on, o, &THREE[0]), "{what}: follows");
        }
        assert_eq!(curve(&s, FIRST, &THREE[1]), curve(&off, FIRST, &THREE[1]), "{what}: stays");
        let was = curve(base, FIRST, &THREE[2]);
        assert_eq!(curve(&s, FIRST, &THREE[2]), was, "{what}: locked");
        assert!(curve(&s, SECOND, &THREE[1]).is_empty() && curve(&s, SECOND, &THREE[2]).is_empty());
        // It says so where the lock has kept something from happening.
        // A point more where a clip was cut in two is nothing to speak of.
        let other = |s: &Session| {
            let now = curve(s, FIRST, &THREE[2]);
            let at = |p: &[Point], f| value(p, f).unwrap_or_default();
            (0..40 * BEAT).step_by(97).any(|f| (at(&now, f) - at(&was, f)).abs() > 1e-4)
        };
        let moved = other(&on) || other(&off);
        assert_eq!(!s.strands.kept.is_empty(), moved, "{what}: {:?}", s.strands.kept);
        // The clips do not care.
        for (a, b) in s.tracks.iter().zip(&on.tracks) {
            assert_eq!(a.lane.clips.len(), b.lane.clips.len(), "{what}");
            let same = |(a, b): (&Clip, &Clip)| (a.start, a.len) == (b.start, b.len);
            assert!(a.lane.clips.iter().zip(&b.lane.clips).all(same), "{what}");
        }
    }
    Ok(())
}

#[test]
fn every_edit_of_clips_and_time_keeps_to_the_rule_of_each_lane() -> Result<()> {
    let s = song()?;
    for (what, _, edit) in EDITS {
        compare(what, &s, edit).with_context(|| what.to_string())?;
    }
    let s = sound()?;
    for (what, edit) in SOUNDS {
        compare(what, &s, edit).with_context(|| what.to_string())?;
    }
    Ok(())
}

#[test]
fn automation_clips_keep_to_the_rule_of_their_lane() -> Result<()> {
    let mut s = song()?;
    for p in &THREE {
        for at in [BEAT, 4 * BEAT] {
            s.make_block(FIRST, p, (at, at + 2 * BEAT))?;
        }
        assert_eq!(s.blocks(FIRST, p).len(), 2);
    }
    for (what, _, edit) in EDITS {
        compare(what, &s, edit).with_context(|| what.to_string())?;
        // A locked lane has its blocks as they were, down to the last word.
        let mut t = s.clone();
        t.with_shelf(FIRST, |f| f.set_rule(&THREE[2], Some(Rule::Locked)));
        edit(&mut t)?;
        assert_eq!(t.blocks(FIRST, &THREE[2]), s.blocks(FIRST, &THREE[2]), "{what}");
    }
    Ok(())
}

/// The song with clips of audio beside the notes of its first track, one of
/// them across the end of a clip of notes.
fn both() -> Result<Session> {
    let mut s = song()?;
    let mut own = sound()?.tracks.remove(0);
    let c = own.lane.clips[0].clone();
    own.lane.clips.push(Clip {
        start: 6 * FULL,
        offset: 0,
        len: BEAT * 3,
        ..c
    });
    own.lane.strands = Default::default();
    s.tracks[0].join_kinds(own, 120.into())?;
    let kinds: Vec<bool> = s.tracks[0].lane.clips.iter().map(|c| c.audio).collect();
    assert_eq!(kinds, [false, false, true, true]);
    Ok(s)
}

#[test]
fn a_track_with_notes_and_audio_keeps_to_the_rule_of_each_lane() -> Result<()> {
    let s = both()?;
    for (what, _, edit) in EDITS {
        compare(what, &s, edit).with_context(|| what.to_string())?;
    }
    // Clips of audio alone, and one of each kind at once.
    const PICKS: [&[(usize, usize)]; 2] = [&[(0, 2)], &[(0, 0), (0, 2)]];
    for clips in PICKS {
        let edits: [(&str, Held); 7] = [
            ("move", &|s| s.move_clips_along(clips, FULL as i64 + 5_000, Some, false).map(drop)),
            ("to another track", &|s| s.move_clips_along(clips, 0, |_| Some(1), false).map(drop)),
            ("copy", &|s| s.copy_clips_along(clips, 9 * FULL as i64, Some, false).map(drop)),
            ("repeat", &|s| s.repeat_clips_along(clips, 9 * FULL, false).map(drop)),
            ("delete", &|s| s.delete_clips_along(clips).map(drop)),
            ("split", &|s| s.split_clips_along(clips, BEAT * 3 + 100).map(drop)),
            ("cut and paste", &|s| {
                let held = s.lift_clips(clips)?;
                s.delete_clips_along(clips)?;
                s.drop_clips(&held, 9 * FULL, 0).map(drop)
            }),
        ];
        for (what, edit) in edits {
            let what = format!("{what} {clips:?}");
            compare(&what, &s, edit).with_context(|| what.clone())?;
        }
    }
    Ok(())
}

#[test]
fn a_locked_lane_stays_on_its_beats_where_the_tempo_moves() -> Result<()> {
    let base = bent(song()?)?;
    let beats = |s: &Session, p: &Param| -> Vec<f64> {
        let map = s.sections();
        let all = curve(s, FIRST, p);
        all.iter().map(|p| tempo::beat(&map, p.at as f64)).collect()
    };
    for (what, time, edit) in EDITS {
        let mut s = base.clone();
        s.with_shelf(FIRST, |f| f.set_rule(&THREE[2], Some(Rule::Locked)));
        edit(&mut s).with_context(|| what.to_string())?;
        let (was, now) = (curve(&base, FIRST, &THREE[2]), curve(&s, FIRST, &THREE[2]));
        assert_eq!(was.len(), now.len(), "{what}");
        assert!(was.iter().zip(&now).all(|(a, b)| a.value == b.value), "{what}");
        let (a, b) = (beats(&base, &THREE[2]), beats(&s, &THREE[2]));
        let far = a.iter().zip(&b).map(|(a, b)| (a - b).abs()).fold(0., f64::max);
        assert!(far < 1e-3, "{what}: {far}");
        assert!(time || was == now, "{what}");
    }
    // Another tempo by itself is no edit of time: every lane goes along.
    let mut s = song()?;
    s.with_shelf(FIRST, |f| f.set_rule(&THREE[2], Some(Rule::Locked)));
    let was: Vec<_> = THREE.iter().map(|p| beats(&s, p)).collect();
    s.set_bpm(0, 90.into())?;
    for (p, was) in THREE.iter().zip(was) {
        let now = beats(&s, p);
        assert!(was.iter().zip(&now).all(|(a, b)| (a - b).abs() < 1e-3));
    }
    assert!(s.strands.kept.is_empty());
    Ok(())
}

#[test]
fn a_curve_lands_only_where_the_lane_there_wants_it() -> Result<()> {
    let base = song()?;
    let there = |s: &mut Session, rule| s.with_shelf(SECOND, |f| f.set_rule(&THREE[0], rule));
    let own = Point::new(0, 0.25, LINE);
    // Rule here, rule there, the switch, whether it comes over.
    use Rule::*;
    let all = [
        (Some(Follows), None, false, true),
        (Some(Follows), Some(Stays), false, false),
        (Some(Follows), Some(Locked), true, false),
        (Some(Follows), Some(Follows), false, true),
        (None, None, true, true),
        (None, Some(Follows), false, false),
        (None, Some(Stays), true, false),
        (Some(Stays), None, true, false),
    ];
    for (from, to, switch, comes) in all {
        let what = format!("{from:?} {to:?} {switch}");
        let mut s = base.clone();
        s.strands.follow = switch;
        auto::store(&mut s, SECOND, &THREE[0], vec![own])?;
        s.with_shelf(FIRST, |f| f.set_rule(&THREE[0], from));
        there(&mut s, to);
        s.move_clips_along(&[(0, 0)], 0, |_| Some(1), false)?;
        assert_eq!(curve(&s, SECOND, &THREE[0]) != [own], comes, "{what}");
        // What does not land stays where it was.
        let left = curve(&s, FIRST, &THREE[0]) == curve(&base, FIRST, &THREE[0]);
        assert_eq!(left, !comes, "{what}");
        assert_eq!(!s.strands.kept.is_empty(), to == Some(Locked), "{what}");
        assert_eq!(s.shelf(SECOND).rule(&THREE[0]), to, "{what}");
    }
    // A lane that comes into being by this has the rule of the one it is from.
    let mut s = base.clone();
    s.with_shelf(FIRST, |f| f.set_rule(&THREE[0], Some(Follows)));
    s.move_clips_along(&[(0, 0)], 0, |_| Some(1), false)?;
    assert_eq!(s.shelf(SECOND).rule(&THREE[0]), Some(Follows));
    Ok(())
}

#[test]
fn slots_take_only_what_follows_clips() -> Result<()> {
    let mut s = song()?;
    for (p, rule) in THREE.iter().zip([Rule::Follows, Rule::Locked, Rule::Stays]) {
        s.with_shelf(FIRST, |f| f.set_rule(p, Some(rule)));
    }
    let tremolo = Param::Tremolo;
    let copy = curve(&s, FIRST, &THREE[0]);
    auto::store(&mut s, FIRST, &tremolo, copy)?;
    s.slot_clip((0, 0), 0, 0)?;
    let own = |s: &Session| -> Vec<Param> {
        let c = s.tracks[0].lane.slot(0).cloned().unwrap_or_default();
        c.curves.iter().map(|c| c.param.clone()).collect()
    };
    assert_eq!(own(&s), [Param::Pan]);
    s.with_shelf(FIRST, |f| f.set_rule(&tremolo, Some(Rule::Follows)));
    s.slot_clip((0, 0), 0, 1)?;
    let c = s.tracks[0].lane.slot(1).cloned().unwrap_or_default();
    assert_eq!(c.curves.len(), 2);
    Ok(())
}

#[test]
fn rules_are_saved_only_where_there_are_some() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = |s: &Session| -> Result<Vec<u8>> {
        let path = dir.path().join("x.tcs");
        s.save(&path, true)?;
        Ok(std::fs::read(path)?)
    };
    let mut s = song()?;
    for follow in [false, true] {
        s.strands.follow = follow;
        let plain = file(&s)?;
        assert!(!String::from_utf8_lossy(&plain).contains("rules"));
        s.with_shelf(FIRST, |f| f.set_rule(&THREE[0], Some(Rule::Locked)));
        s.with_shelf(Owner::PROJECT, |f| f.set_rule(&Param::Crossfade, Some(Rule::Follows)));
        file(&s)?;
        let back = Session::open(&dir.path().join("x.tcs"))?;
        assert_eq!(back.rule(FIRST, &THREE[0]), Rule::Locked);
        assert_eq!(back.rule(Owner::PROJECT, &Param::Crossfade), Rule::Follows);
        assert_eq!(back.rule(FIRST, &THREE[1]), back.usual_rule());
        // Taken back, nothing of it is left in the file.
        s.with_shelf(FIRST, |f| f.set_rule(&THREE[0], None));
        s.with_shelf(Owner::PROJECT, |f| f.set_rule(&Param::Crossfade, None));
        assert_eq!(file(&s)?, plain);
    }
    // One setting has one rule.
    let bad = Shelf {
        rules: vec![(Param::Pan, Rule::Stays), (Param::Pan, Rule::Locked)],
        ..Shelf::default()
    };
    assert!(!bad.valid());
    Ok(())
}

#[test]
fn rounds_of_a_clip_bring_only_what_follows() -> Result<()> {
    let mut s = song()?;
    s.with_shelf(FIRST, |f| f.set_rule(&THREE[0], Some(Rule::Follows)));
    let before = [((0, 1), s.heard_time((0, 1)))];
    let was = s.clone();
    s.loop_clips(&[(0, 1)], Looping::Shown)?;
    s.loop_out(&[(0, 1)], 2 * FULL as i64)?;
    s.new_rounds(&before)?;
    assert_ne!(curve(&s, FIRST, &THREE[0]), curve(&was, FIRST, &THREE[0]));
    assert_eq!(curve(&s, FIRST, &THREE[1]), curve(&was, FIRST, &THREE[1]));
    Ok(())
}
