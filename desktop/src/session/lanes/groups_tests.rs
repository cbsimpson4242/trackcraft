// SPDX-License-Identifier: GPL-3.0-or-later
//! Lanes of a folder under every edit of the clips below it. Its bus gets the
//! curve of a track that follows clips, and where a whole block goes through an
//! edit both have to come out the same.
use super::rules::Rule;
use super::rules_tests::{curve, song};
use super::*;
use crate::{
    audio::automation::{value, Point, Shape},
    session::folders::Place,
};

const BEAT: u64 = 24_000;
const FULL: u64 = BEAT * 4;
const FIRST: Owner = Owner::Track(0);
const LEVEL: Param = Param::Volume;

/// Two tracks with the same clips in a folder with a bus, and one more behind.
/// Track and bus have the same curve and follow clips.
fn grouped() -> Result<(Session, Owner)> {
    let mut s = song()?;
    s.copy_clips(&[(0, 1)], 0, |_| Some(1), false)?;
    let third = s.tracks[1].clone();
    s.tracks.push(third);
    for i in [1, 2] {
        for j in 0..2 {
            let (x, y) = (&s.tracks[0].lane.clips[j], &s.tracks[i].lane.clips[j]);
            assert_eq!((x.start, x.len), (y.start, y.len));
        }
    }
    let (id, _) = s.fold_tracks(&[0, 1], "Drums")?;
    if s.folder(id).unwrap().bus == 0 {
        s.give_bus(id)?;
    }
    let bus = Owner::Bus(s.folder(id).unwrap().bus);
    let points = curve(&s, FIRST, &LEVEL);
    auto::store(&mut s, bus, &LEVEL, points)?;
    for owner in [FIRST, bus] {
        s.with_shelf(owner, |f| f.set_rule(&LEVEL, Some(Rule::Follows)));
    }
    Ok((s, bus))
}

type Edit = fn(&mut Session, &[(usize, usize)]) -> Result<()>;
const EDITS: [(&str, Edit); 15] = [
    ("move", |s, c| s.move_clips_along(c, 6 * FULL as i64 + 500, Some, false).map(drop)),
    ("copy", |s, c| s.copy_clips_along(c, 6 * FULL as i64, Some, false).map(drop)),
    ("linked copy", |s, c| s.copy_clips_along(c, 6 * FULL as i64, Some, true).map(drop)),
    ("duplicate", |s, c| s.duplicate_clips_along(c, false).map(drop)),
    ("repeat", |s, c| s.repeat_clips_along(c, 9 * FULL, false).map(drop)),
    ("loop out", |s, c| s.loop_out_along(c, FULL as i64)),
    ("delete", |s, c| s.delete_clips_along(c).map(drop)),
    ("crop", |s, c| s.crop_clips_along(c, Some((BEAT, 3 * BEAT)))),
    ("split", |s, c| s.split_clips_along(c, BEAT * 3 + 100).map(drop)),
    ("reverse", |s, c| s.reverse_clips_along(c)),
    ("half as long", |s, c| s.scale_clips_along(c, 1, 2)),
    ("longer", |s, c| s.scale_clips_along(c, 5, 4)),
    ("slide", |s, c| s.slip_clips_along(c, PPQ as i64)),
    ("cut and paste", |s, c| {
        let clips = s.lift_clips(c)?;
        s.delete_clips_along(c)?;
        s.drop_clips(&clips, 7 * FULL, 0).map(drop)
    }),
    ("clear a range", |s, c| {
        let tracks: Vec<usize> = c.iter().map(|c| c.0).collect();
        s.clear_range_along((BEAT, 3 * BEAT), Some(&tracks)).map(drop)
    }),
];

#[test]
fn lanes_of_a_folder_go_with_whole_blocks_and_with_nothing_less() -> Result<()> {
    let (base, bus) = grouped()?;
    let both = [(0, 0), (1, 0)];
    for (name, edit) in EDITS {
        let mut s = base.clone();
        edit(&mut s, &both).context(name)?;
        s.check_whole().context(name)?;
        assert_ne!(curve(&s, bus, &LEVEL), curve(&base, bus, &LEVEL), "{name}");
        assert_eq!(curve(&s, bus, &LEVEL), curve(&s, FIRST, &LEVEL), "{name}");
        // One of two clips is not the block.
        let mut s = base.clone();
        edit(&mut s, &both[..1]).context(name)?;
        assert_eq!(curve(&s, bus, &LEVEL), curve(&base, bus, &LEVEL), "one, {name}");
        // A lane that stays, one that has no rule, whatever the old switch says,
        // and one that is locked, which says so.
        for (rule, follow) in [
            (Some(Rule::Stays), true),
            (None, true),
            (None, false),
            (Some(Rule::Locked), false),
        ] {
            let mut s = base.clone();
            s.strands.follow = follow;
            s.with_shelf(bus, |f| f.set_rule(&LEVEL, rule));
            edit(&mut s, &both).context(name)?;
            assert_eq!(curve(&s, bus, &LEVEL), curve(&base, bus, &LEVEL), "{rule:?}, {name}");
            let says = rule == Some(Rule::Locked) && !["loop out", "split"].contains(&name);
            assert!(!says || !s.strands.kept.is_empty(), "{name}");
        }
    }
    Ok(())
}

#[test]
fn automation_clips_of_a_folder_move_with_the_block_below() -> Result<()> {
    let (mut s, bus) = grouped()?;
    for owner in [FIRST, bus] {
        auto::store(&mut s, owner, &LEVEL, vec![Point::new(0, 0.2, Shape::Linear)])?;
        s.make_block(owner, &LEVEL, (BEAT, 5 * BEAT))?;
        let points = vec![
            Point::new(BEAT, 0.9, Shape::Linear),
            Point::new(4 * BEAT, 0.4, Shape::Hold),
        ];
        auto::store(&mut s, owner, &LEVEL, points)?;
    }
    let base = s;
    let places = |s: &Session, o| -> Vec<_> {
        s.blocks(o, &LEVEL).iter().map(|b| (b.at, b.end())).collect()
    };
    let both = [(0, 0), (1, 0)];
    for (name, edit) in EDITS {
        let mut s = base.clone();
        edit(&mut s, &both).context(name)?;
        s.check_whole().context(name)?;
        assert_eq!(places(&s, bus), places(&s, FIRST), "{name}");
        assert_eq!(curve(&s, bus, &LEVEL), curve(&s, FIRST, &LEVEL), "{name}");
        let mut one = base.clone();
        edit(&mut one, &both[1..]).context(name)?;
        assert_eq!(places(&one, bus), places(&base, bus), "{name}");
    }
    let mut s = base.clone();
    s.move_clips_along(&both, 6 * FULL as i64, Some, false)?;
    assert_eq!(places(&s, bus), [(6 * FULL + BEAT, 6 * FULL + 5 * BEAT)]);
    Ok(())
}

#[test]
fn a_block_brings_its_lane_to_another_folder() -> Result<()> {
    let (mut s, bus) = grouped()?;
    let two = s.tracks[..2].to_vec();
    s.tracks.extend(two);
    for t in &mut s.tracks[3..] {
        t.lane.folder = 0;
        t.lane.clips = vec![Clip::blank()];
        t.lane.strands = Default::default();
        t.lane.curves.clear();
    }
    let base = s.clone();
    let both = [(0, 0), (1, 0)];
    let down = |i: usize| Some(i + 3);
    // No folder there: the curve stays, and is named.
    s.move_clips_along(&both, 0, down, false)?;
    assert_eq!(curve(&s, bus, &LEVEL), curve(&base, bus, &LEVEL));
    assert!(!s.strands.left.is_empty());
    let mut s = base.clone();
    let (other, _) = s.fold_tracks(&[3, 4], "Other")?;
    if s.folder(other).unwrap().bus == 0 {
        s.give_bus(other)?;
    }
    let there = Owner::Bus(s.folder(other).unwrap().bus);
    let start = s.clone();
    s.move_clips_along(&both, FULL as i64, down, false)?;
    let (was, now) = (curve(&start, bus, &LEVEL), curve(&s, there, &LEVEL));
    for f in (0..2 * FULL - 1).step_by(1_777) {
        let (a, b) = (value(&was, f).unwrap(), value(&now, FULL + f).unwrap());
        assert!((a - b).abs() < 1e-4, "{f}: {a} {b}");
    }
    // It took its rule there, and nothing of it is left behind.
    assert_eq!(s.shelf(there).rule(&LEVEL), Some(Rule::Follows));
    let rest = curve(&s, bus, &LEVEL);
    assert!(!auto::stirs(&rest, (10, 2 * FULL - 10)), "{:?}", &rest[..3]);
    // The same through the clipboard, and into another project.
    let clips = start.lift_clips(&both)?;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("folders.tcs");
    start.save(&path, false)?;
    let again = Session::open(&path)?;
    for mut s in [start.clone(), again] {
        s.drop_clips(&clips, FULL, 3)?;
        assert_eq!(curve(&s, there, &LEVEL), now);
    }
    Ok(())
}

#[test]
fn a_folder_in_a_folder_has_blocks_of_its_own() -> Result<()> {
    let (mut s, bus) = grouped()?;
    let inner = s.tracks[0].lane.folder;
    let outer = s.add_folder("All", Place { folder: 0, index: 0 })?;
    if s.folder(outer).unwrap().bus == 0 {
        s.give_bus(outer)?;
    }
    s.move_folder(inner, Place { folder: outer, index: 0 })?;
    s.move_tracks(&[2], Place { folder: outer, index: 3 })?;
    let around = Owner::Bus(s.folder(outer).unwrap().bus);
    let points = curve(&s, bus, &LEVEL);
    auto::store(&mut s, around, &LEVEL, points)?;
    s.with_shelf(around, |f| f.set_rule(&LEVEL, Some(Rule::Follows)));
    let base = s.clone();
    // Two of the three clips are the block of the inner folder alone.
    s.delete_clips_along(&[(0, 0), (1, 0)])?;
    assert_ne!(curve(&s, bus, &LEVEL), curve(&base, bus, &LEVEL));
    assert_eq!(curve(&s, around, &LEVEL), curve(&base, around, &LEVEL));
    let mut all = base.clone();
    all.delete_clips_along(&[(0, 0), (1, 0), (2, 0)])?;
    assert_eq!(curve(&all, bus, &LEVEL), curve(&s, bus, &LEVEL));
    assert_eq!(curve(&all, around, &LEVEL), curve(&s, bus, &LEVEL));
    // Marked time on all tracks of a folder means its lanes as well.
    assert_eq!(base.folder_lanes(&[0]), []);
    assert_eq!(base.folder_lanes(&[0, 1]), [(bus, LEVEL)]);
    assert_eq!(base.folder_lanes(&[0, 1, 2]).len(), 2);
    Ok(())
}

#[test]
fn a_folder_moves_what_its_tracks_have_made_of_their_lanes() -> Result<()> {
    let (mut s, bus) = grouped()?;
    s.master = 1.;
    s.tracks.truncate(2);
    for t in &mut s.tracks {
        t.lane.curves.clear();
        t.lane.automation.clear();
        t.lane.pan_curve.clear();
        t.lane.volume = 1.;
    }
    auto::store(&mut s, bus, &LEVEL, vec![])?;
    s.routing.buses.iter_mut().for_each(|b| b.gain = 1.);
    let gain = |x: f32| -> Result<f32> {
        let scale = auto::info(&s, FIRST, &LEVEL).context("no fader")?.scale;
        Ok(scale.norm(f64::from(x)))
    };
    let (low, one) = (gain(0.5)?, gain(1.)?);
    let flat = |v| vec![Point::new(0, v, Shape::Hold)];
    let render = |tracks: f32, folder: f32| -> Result<Vec<f32>> {
        let mut s = s.clone();
        for i in 0..2 {
            auto::store(&mut s, Owner::Track(i), &LEVEL, flat(tracks))?;
        }
        auto::store(&mut s, bus, &LEVEL, flat(folder))?;
        crate::audio::tests::render(&s)
    };
    let full = render(one, one)?;
    assert!(full.iter().any(|x| x.abs() > 0.05));
    for (tracks, folder, k) in [(low, one, 0.5), (one, low, 0.5), (low, low, 0.25)] {
        let own = render(tracks, folder)?;
        let gap = own.iter().zip(&full).map(|(a, b)| (a - b * k).abs());
        assert!(gap.fold(0., f32::max) < 1e-4, "{tracks} {folder}");
    }
    Ok(())
}
