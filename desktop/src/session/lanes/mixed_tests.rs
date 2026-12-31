// SPDX-License-Identifier: GPL-3.0-or-later
//! Lanes above a track that holds notes and audio. A clip of either kind takes
//! along what it would take along on a track of its own kind alone, and a folder
//! asks for the clips of both before it calls a block whole.
use super::rules::Rule;
use super::rules_tests::{compare, curve, THREE};
use super::*;
use crate::{
    audio::automation::{Point, Shape},
    session::{
        elastic::Edit as Bend,
        mixed::{tests as both, Kind},
        stretch::Progress,
    },
};

const BEAT: u64 = 24_000;
const FULL: u64 = BEAT * 4;
const FIRST: Owner = Owner::Track(0);

/// A track with both kinds, one with notes and one with audio, and three curves
/// above the first that move all the time.
fn song() -> Result<Session> {
    let mut s = both::mixed()?;
    s.tracks.extend([both::keys()?, both::sounds()?]);
    s.conform()?;
    for (k, p) in THREE.iter().enumerate() {
        let k = k as u64 + 1;
        let shape = |n: u64| [Shape::Linear, Shape::Hold][n as usize % 2];
        let value = |n: u64| ((n * 37 + k * 13) % 101) as f32 / 100.;
        let point = |n: u64| Point::new(k * 700 + n * 11_000, value(n), shape(n));
        auto::store(&mut s, FIRST, p, (0..60).map(point).collect())?;
    }
    Ok(s)
}
/// The clips of one kind on the first track, in order.
fn own(s: &Session, kind: Kind) -> Vec<(usize, usize)> {
    let lane = &s.tracks[0].lane;
    let all = (0..lane.clips.len()).filter(|&j| lane.kind(&lane.clips[j]) == kind);
    let mut all: Vec<_> = all.collect();
    all.sort_by_key(|&j| lane.clips[j].start);
    all.into_iter().map(|j| (0, j)).collect()
}

type Edit = fn(&mut Session, &[(usize, usize)]) -> Result<()>;
const EDITS: [(&str, Edit); 12] = [
    ("move", |s, c| s.move_clips_along(c, 6 * FULL as i64 + 500, Some, false).map(drop)),
    ("move a little", |s, c| s.move_clips_along(c, 9_000, Some, false).map(drop)),
    ("move to notes", |s, c| s.move_clips_along(c, 0, |_| Some(1), false).map(drop)),
    ("move to audio", |s, c| s.move_clips_along(c, 0, |_| Some(2), false).map(drop)),
    ("copy", |s, c| s.copy_clips_along(c, 6 * FULL as i64, Some, false).map(drop)),
    ("duplicate", |s, c| s.duplicate_clips_along(c, false).map(drop)),
    ("repeat", |s, c| s.repeat_clips_along(c, 9 * FULL, false).map(drop)),
    ("delete", |s, c| s.delete_clips_along(c).map(drop)),
    ("crop", |s, c| s.crop_clips_along(c, Some((BEAT + 700, 2 * BEAT)))),
    ("split", |s, c| s.split_clips_along(c, 2 * BEAT + 100).map(drop)),
    ("slide", |s, c| s.slip_clips_along(c, 480)),
    ("cut and paste", |s, c| {
        let clips = s.lift_clips(c)?;
        s.delete_clips_along(c)?;
        s.drop_clips(&clips, 7 * FULL, 0).map(drop)
    }),
];

#[test]
fn clips_of_both_kinds_keep_to_the_rules_of_lanes_as_on_tracks_of_their_own() -> Result<()> {
    let base = song()?;
    assert!(base.tracks[0].lane.mixed());
    for kind in Kind::ALL {
        let first = &own(&base, kind)[..1];
        // The same song without the other kind on that track.
        let mut alone = base.clone();
        let other = Kind::ALL[usize::from(kind == Kind::ALL[0])];
        alone.tracks[0].without(other, 120.into())?;
        let there = own(&alone, kind);
        for (name, edit) in EDITS {
            let what = format!("{name}, {kind:?}");
            compare(&what, &base, |s| edit(s, first)).context(what.clone())?;
            let mut parts = [base.clone(), alone.clone()];
            for (s, clips) in parts.iter_mut().zip([first, &there[..1]]) {
                s.with_shelf(FIRST, |f| f.set_rule(&THREE[0], Some(Rule::Follows)));
                edit(s, clips).context(what.clone())?;
            }
            for i in 0..3 {
                let of = |s: &Session| curve(s, Owner::Track(i), &THREE[0]);
                assert_eq!(of(&parts[0]), of(&parts[1]), "{what}, track {i}");
            }
            assert_ne!(
                curve(&parts[0], FIRST, &THREE[0]),
                curve(&base, FIRST, &THREE[0]),
                "{what}"
            );
        }
    }
    // Both at once, which are the first two that sound.
    let pair = [own(&base, Kind::Notes)[0], own(&base, Kind::Audio)[0]];
    for (name, edit) in EDITS {
        compare(name, &base, |s| edit(s, &pair)).context(name)?;
    }
    // And what only one of them can.
    let (notes, audio) = (&pair[..1], pair[1]);
    compare("reverse notes", &base, |s| s.reverse_clips_along(notes))?;
    compare("half as long", &base, |s| s.scale_clips_along(notes, 1, 2))?;
    for (bend, turned) in [(Bend::Reverse, true), (Bend::Length(60_000), false)] {
        compare("bend audio", &base, |s| {
            let done = s.warped(audio.0, audio.1, std::slice::from_ref(&bend), &Progress::default())?;
            s.adopt_along(done, audio, turned)
        })?;
    }
    for (name, edit) in [
        ("insert time", (|s| s.insert_range(BEAT, 30_000, None)) as fn(&mut Session) -> _),
        ("delete time", |s| s.delete_range((BEAT, 3 * BEAT), None)),
        ("duplicate time", |s| s.duplicate_range((BEAT, 3 * BEAT), Some(&[0]))),
        ("clear a range", |s| s.clear_range_along((BEAT, 3 * BEAT), None).map(drop)),
    ] {
        compare(name, &base, edit).context(name)?;
    }
    Ok(())
}

#[test]
fn a_block_of_a_folder_holds_clips_of_both_kinds() -> Result<()> {
    let mut s = song()?;
    let (id, _) = s.fold_tracks(&[0], "Both")?;
    if s.folder(id).unwrap().bus == 0 {
        s.give_bus(id)?;
    }
    let bus = Owner::Bus(s.folder(id).unwrap().bus);
    let level = &THREE[1];
    let points = curve(&s, FIRST, level);
    auto::store(&mut s, bus, level, points)?;
    for owner in [FIRST, bus] {
        s.with_shelf(owner, |f| f.set_rule(level, Some(Rule::Follows)));
    }
    let pair = [own(&s, Kind::Notes)[0], own(&s, Kind::Audio)[0]];
    assert_eq!(s.whole_blocks(&pair)[0].span, (0, BEAT + FULL));
    for one in pair {
        assert!(s.whole_blocks(&[one]).is_empty());
        let mut t = s.clone();
        t.move_clips_along(&[one], 6 * FULL as i64, Some, false)?;
        assert_eq!(curve(&t, bus, level), curve(&s, bus, level));
    }
    let mut t = s.clone();
    t.move_clips_along(&pair, 6 * FULL as i64, Some, false)?;
    let now = curve(&t, bus, level);
    assert_ne!(now, curve(&s, bus, level));
    // The curve of the block is where the block is.
    let at = |s: &Session, f| {
        crate::audio::automation::value(&curve(s, bus, level), f).unwrap_or_default()
    };
    for f in (100..BEAT + FULL - 100).step_by(997) {
        assert!((at(&t, 6 * FULL + f) - at(&s, f)).abs() < 1e-4, "{f}");
    }
    Ok(())
}
