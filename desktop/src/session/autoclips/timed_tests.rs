// SPDX-License-Identifier: GPL-3.0-or-later
//! Automation clips under edits of marked time, beside clips that are turned
//! around or change their pace, and under the knife and the eraser.
use super::{tests::*, *};
use crate::session::{
    ranges::curves::{timed, Time},
    stretch::Progress,
    tempo::{Bpm, Meter},
};

const VOLUME: Param = Param::Volume;
const LINE: Shape = Shape::Linear;
/// First and last half beat.
type Span = (u64, u64);

/// Two clips with content of their own, on beats 1 and 2, and 4 to 6. The first
/// one repeats, the second one is linked with a third on beats 8 and 9.
fn stage(under: bool) -> Result<Session> {
    let mut s = drawn()?;
    s.tracks[0].lane.clips[0].len = 200;
    if !under {
        auto::remove(&mut s, TRACK, &VOLUME);
    }
    let line = |all: &[(u64, f32)]| -> Vec<Point> {
        all.iter()
            .map(|p| Point::new(ROOM + p.0 * QUARTER / 4, p.1, LINE))
            .collect()
    };
    let one = |at: u64, len: u64, points: Vec<Point>| Block {
        at: at * BEAT,
        len: len * BEAT,
        name: format!("At {at}"),
        color: 3,
        muted: false,
        offset: ROOM,
        pace: EVEN,
        cycle: None,
        link: 0,
        turn: 0,
        points,
    };
    let round = one(1, 2, line(&[(0, 0.1), (2, 0.9)]));
    let other = Block {
        link: 7,
        ..one(4, 2, line(&[(0, 0.7), (3, 0.2), (8, 0.5)]))
    };
    let twin = Block {
        at: 8 * BEAT,
        ..other.clone()
    };
    s.edit_blocks(TRACK, &VOLUME, |h, g| {
        h.put(
            Block {
                cycle: Some((ROOM, ROOM + QUARTER / 2)),
                ..round
            },
            &g.map,
        );
        h.put(other, &g.map);
        h.put(twin, &g.map);
        Ok(())
    })?;
    Ok(s)
}
/// The same with audio below that lasts so many beats, and curves that go with
/// clips.
fn lasting(beats: u64) -> Result<Session> {
    let mut s = stage(true)?;
    s.strands.follow = true;
    let long = create("Long".into(), |w| {
        for i in 0..beats * BEAT {
            let x = (i as f32 * 0.01).sin() * 0.2;
            w.write_sample(x)?;
            w.write_sample(x)?;
        }
        Ok(())
    })?;
    let lane = std::mem::replace(&mut s.tracks[0], long).lane;
    s.tracks[0].lane.curves = lane.curves;
    s.tracks[0].lane.strands = lane.strands;
    Ok(s)
}
fn time(s: &mut Session, span: (u64, u64), what: Time) -> Result<bool> {
    let span = (span.0 * BEAT / 2, span.1 * BEAT / 2);
    s.time_curves(span, what, &[(TRACK, VOLUME)])
}
/// First and last half beat of every clip.
fn halves(s: &Session) -> Vec<(u64, u64)> {
    let half = |x: u64| (x + 40) / (BEAT / 2);
    spans(s)
        .into_iter()
        .map(|(a, b)| (half(a), half(b)))
        .collect()
}
/// The curve is what the same edit makes of the curve that was there, but for
/// some frames around places where it jumps.
#[track_caller]
fn sounds(s: &Session, before: &Session, span: (u64, u64), what: Time) {
    let span = (span.0 * BEAT / 2, span.1 * BEAT / 2);
    let want = timed(&points(before, &VOLUME), span, what);
    let have = points(s, &VOLUME);
    let at = |all: &[Point], f: u64| auto::value(all, f).unwrap();
    // Time that is put in has no clip over it, so what is below is heard there.
    let gap = |f: u64| matches!(what, Time::Insert) && (span.0..span.1).contains(&f);
    // And ahead of the first clip, with nothing below, it is where that begins.
    let bare = s.held(TRACK, &VOLUME).is_some_and(|h| h.under.is_empty());
    let first = if bare { spans(s)[0].0 } else { 0 };
    for f in (0..24 * BEAT)
        .step_by(499)
        .filter(|f| !gap(*f) && *f >= first)
    {
        let (x, y) = (at(&want, f), at(&have, f));
        let close = [f.saturating_sub(30), f + 30].map(|g| at(&want, g));
        let low = close[0].min(close[1]).min(x) - 3e-3;
        let high = close[0].max(close[1]).max(x) + 3e-3;
        assert!((low..=high).contains(&y), "{what:?} at {f}: {y} for {x}");
    }
    agrees(s, 2e-3);
}

#[test]
fn edits_of_time_take_automation_clips_along() -> Result<()> {
    // In half beats: 2 to 6 repeats, 8 to 12 and 16 to 20 are linked.
    let cases: [(Time, Span, &[Span]); 6] = [
        (Time::Insert, (4, 7), &[(2, 4), (7, 9), (11, 15), (19, 23)]),
        (Time::Delete, (5, 10), &[(2, 5), (5, 7), (11, 15)]),
        (Time::Delete, (1, 13), &[(4, 8)]),
        (
            Time::Again(1),
            (8, 12),
            &[(2, 6), (8, 12), (12, 16), (20, 24)],
        ),
        (
            Time::Again(2),
            (9, 11),
            &[(2, 6), (8, 11), (11, 13), (13, 15), (15, 16), (20, 24)],
        ),
        (
            Time::Cut,
            (3, 9),
            &[(2, 3), (3, 6), (8, 9), (9, 12), (16, 20)],
        ),
    ];
    for under in [true, false] {
        for (what, span, want) in &cases {
            let before = stage(under)?;
            let mut s = before.clone();
            assert!(time(&mut s, *span, *what)?);
            assert_eq!(halves(&s), *want, "{what:?} {span:?} {under}");
            sounds(&s, &before, *span, *what);
            // All keep their names, and copies of linked ones are linked.
            let all = s.blocks(TRACK, &VOLUME);
            assert!(all
                .iter()
                .all(|b| b.name.starts_with("At ") && b.color == 3));
            let known = |b: &&Block| b.name == "At 4";
            assert!(all
                .iter()
                .filter(known)
                .all(|b| b.link == 7 && b.points == all[all.len() - 1].points));
            assert!(s.valid_shelves());
        }
        // Clearing takes away the clips there, and what is below them.
        let mut s = stage(under)?;
        assert!(time(&mut s, (3, 10), Time::Clear)?);
        assert_eq!(halves(&s), [(2, 3), (10, 12), (16, 20)]);
        agrees(&s, 2e-3);
        // Nothing there, nothing done.
        let same = s.clone();
        time(&mut s, (13, 15), Time::Cut)?;
        assert_eq!(s.blocks(TRACK, &VOLUME), same.blocks(TRACK, &VOLUME));
    }
    Ok(())
}

#[test]
fn time_that_turns_around_turns_its_clips_around() -> Result<()> {
    for under in [true, false] {
        for span in [(0, 14), (2, 12), (3, 10), (4, 6), (9, 11)] {
            let before = stage(under)?;
            let mut s = before.clone();
            assert!(time(&mut s, span, Time::Reverse)?);
            sounds(&s, &before, span, Time::Reverse);
            let last = |s: &Session| points(s, &VOLUME).last().map(|p| p.value);
            assert_eq!(last(&s), last(&before));
        }
        let before = stage(under)?;
        let mut s = before.clone();
        time(&mut s, (0, 14), Time::Reverse)?;
        assert_eq!(halves(&s), [(2, 6), (8, 12), (16, 20)]);
        let all = s.blocks(TRACK, &VOLUME);
        // They have changed places, and the one that repeats still does.
        assert_eq!([&all[0].name[..], &all[1].name[..]], ["At 4", "At 1"]);
        assert!(all[0].cycle.is_none() && all[1].cycle.is_some());
        // The twin elsewhere stays as it is, so they are linked no longer.
        assert_eq!((all[0].link, all[2].link), (0, 7));
        assert_eq!(all[2].points, before.blocks(TRACK, &VOLUME)[2].points);
        // Twice is as before.
        time(&mut s, (0, 14), Time::Reverse)?;
        assert_eq!(spans(&s), spans(&before));
        for f in (0..12 * BEAT).step_by(1_013) {
            let (x, y) = (at(&before, &VOLUME, f), at(&s, &VOLUME, f));
            assert!((x - y).abs() < 4e-3, "{f}: {y} for {x}");
        }
    }
    // A muted one goes along and stays muted.
    let mut s = stage(true)?;
    s.each_block(&[place(BEAT)], false, |b| {
        !std::mem::replace(&mut b.muted, true)
    })?;
    time(&mut s, (0, 14), Time::Reverse)?;
    let muted: Vec<bool> = s.blocks(TRACK, &VOLUME).iter().map(|b| b.muted).collect();
    assert_eq!(muted, [false, true, false]);
    agrees(&s, 2e-3);
    Ok(())
}

#[test]
fn turned_time_is_right_where_the_tempo_moves() -> Result<()> {
    let before = ramped(stage(true)?)?;
    let mut s = before.clone();
    let span = (20_000, 210_000);
    assert!(s.time_curves(span, Time::Reverse, &[(TRACK, VOLUME)])?);
    let want = timed(&points(&before, &VOLUME), span, Time::Reverse);
    for f in (span.0..span.1).step_by(331) {
        let (x, y) = (auto::value(&want, f).unwrap(), at(&s, &VOLUME, f));
        let round = [f - 60, f + 60].map(|g| auto::value(&want, g).unwrap());
        let (low, high) = (round[0].min(round[1]).min(x), round[0].max(round[1]).max(x));
        assert!((low - 5e-3..=high + 5e-3).contains(&y), "{f}: {y} for {x}");
    }
    let mirror = |x: u64| span.0 + span.1 - x;
    let inside = |b: &(u64, u64)| (b.0.max(span.0), b.1.min(span.1));
    let all = spans(&before).into_iter().rev();
    let turned = all
        .map(|b| inside(&b))
        .filter(|b| b.0 < b.1)
        .map(|b| (mirror(b.1), mirror(b.0)));
    let turned: Vec<_> = turned.collect();
    assert_eq!(spans(&s)[..turned.len()], turned);
    Ok(())
}

/// The time of whole tracks, with everything that is above their clips, and of
/// the project.
#[test]
fn time_of_tracks_takes_automation_clips_along() -> Result<()> {
    let start = lasting(12)?;
    let whole = (0, 7 * BEAT);
    // Turned around with its track.
    let mut s = start.clone();
    let done = s.turned_marked(whole, Some(&[0]), &[], &Progress::default())?;
    s.place_turned(done)?;
    sounds(&s, &start, (0, 14), Time::Reverse);
    assert_eq!(halves(&s), [(2, 6), (8, 12), (16, 20)]);
    // Without a wish for curves to go along, they stay.
    let mut still = start.clone();
    still.strands.follow = false;
    let done = still.turned_marked(whole, Some(&[0]), &[], &Progress::default())?;
    still.place_turned(done)?;
    assert_eq!(still.held(TRACK, &VOLUME), start.held(TRACK, &VOLUME));
    // Repeated and closed up with it.
    let mut s = start.clone();
    s.repeat_range((4 * BEAT, 6 * BEAT), 2, Some(&[0]))?;
    assert_eq!(halves(&s), [(2, 6), (8, 12), (12, 16), (16, 20), (24, 28)]);
    agrees(&s, 2e-3);
    s.delete_range((6 * BEAT, 10 * BEAT), Some(&[0]))?;
    assert_eq!(halves(&s), halves(&start));
    // Copied beside other tracks and pasted as clips.
    let mut s = start.clone();
    let beside = [(TRACK, VOLUME)];
    let piece = s.copy_marked((0, 3 * BEAT), Some(&[1]), &beside)?;
    s.paste_range(&piece, 12 * BEAT, &[1])?;
    let to = spans(&s);
    assert_eq!(to[3..], [(13 * BEAT, 15 * BEAT)]);
    assert!(s.blocks(TRACK, &VOLUME)[3].cycle.is_some());
    agrees(&s, 2e-3);
    Ok(())
}

/// Clips below that are turned around, or played slower.
#[test]
fn automation_clips_turn_and_stretch_with_the_clip_below() -> Result<()> {
    let mut s = lasting(7)?;
    let before = s.clone();
    let done = s.warped(0, 0, &[elastic::Edit::Reverse], &Progress::default())?;
    s.adopt_along(done, (0, 0), true)?;
    sounds(&s, &before, (0, 14), Time::Reverse);
    assert_eq!(halves(&s), [(2, 6), (8, 12), (16, 20)]);
    // Twice as long: so are they, but for what goes beyond the end.
    let mut s = before.clone();
    let done = s.warped(
        0,
        0,
        &[elastic::Edit::Length(14 * BEAT)],
        &Progress::default(),
    )?;
    s.adopt_along(done, (0, 0), false)?;
    assert_eq!(halves(&s), [(4, 12), (16, 24)]);
    for f in (0..12 * BEAT).step_by(977) {
        let (x, y) = (at(&before, &VOLUME, f / 2), at(&s, &VOLUME, f));
        let round = [(f / 2).saturating_sub(30), f / 2 + 30].map(|g| at(&before, &VOLUME, g));
        let (low, high) = (round[0].min(round[1]).min(x), round[0].max(round[1]).max(x));
        assert!((low - 5e-3..=high + 5e-3).contains(&y), "{f}: {y} for {x}");
    }
    let all = s.blocks(TRACK, &VOLUME);
    assert!(all
        .iter()
        .all(|b| b.name.starts_with("At ") && b.color == 3));
    agrees(&s, 2e-3);
    Ok(())
}

#[test]
fn the_knife_and_the_eraser_work_on_automation_clips() -> Result<()> {
    let mut s = stage(true)?;
    let before = points(&s, &VOLUME);
    let cuts = [BEAT, 3 * BEAT / 2, 5 * BEAT, 7 * BEAT];
    // At an edge or beside one there is nothing to cut.
    assert_eq!(s.cut_blocks(TRACK, &VOLUME, &cuts)?, 2);
    assert_eq!(halves(&s), [(2, 3), (3, 6), (8, 10), (10, 12), (16, 20)]);
    assert_eq!(points(&s, &VOLUME), before, "not one value is another");
    assert_eq!(s.cut_blocks(TRACK, &add(), &cuts)?, 0);
    // What is below is heard where a part is gone.
    let below = drawn()?;
    assert!(s.rub_blocks(TRACK, &VOLUME, (5 * BEAT / 2, 9 * BEAT / 2))?);
    assert_eq!(halves(&s), [(2, 3), (3, 5), (9, 10), (10, 12), (16, 20)]);
    for f in (5 * BEAT / 2 + 50..9 * BEAT / 2 - 50).step_by(500) {
        assert!(
            (at(&s, &VOLUME, f) - at(&below, &VOLUME, f)).abs() < 1e-3,
            "{f}"
        );
    }
    assert!(!s.rub_blocks(TRACK, &VOLUME, (13 * BEAT / 2, 7 * BEAT))?);
    assert!(!s.rub_blocks(TRACK, &add(), (0, BEAT))?);
    agrees(&s, 2e-3);
    Ok(())
}
#[test]
fn bars_without_a_common_tempo_are_no_reason_to_write_repeats_out() -> Result<()> {
    // Another meter alone changes no beat.
    let mut s = stage(true)?;
    let meter = |at, over| Meter { at, over, under: 4 };
    let point = tempo::Point {
        at: 0,
        bpm: Bpm::whole(120),
        ramp: false,
    };
    s.retime(&[point], &[meter(0, 4), meter(4 * QUARTER, 3)])?;
    time(&mut s, (0, 14), Time::Reverse)?;
    assert!(s.blocks(TRACK, &VOLUME)[1].cycle.is_some());
    Ok(())
}
impl Session {
    fn valid_shelves(&self) -> bool {
        self.owners().into_iter().all(|o| self.shelf(o).valid())
    }
}
/// The start of a loop stays within it, however often it is turned around.
#[test]
fn a_loop_that_is_turned_around_again_still_repeats() -> Result<()> {
    let before = stage(true)?;
    let mut s = before.clone();
    for n in 1..=6 {
        s.edit_blocks(TRACK, &VOLUME, |h, g| h.reverse(BEAT, &g.map))?;
        let b = &s.blocks(TRACK, &VOLUME)[0];
        let (from, to) = b.cycle.context("it no longer repeats")?;
        assert!((from..to).contains(&b.offset), "{n}: {b:?}");
        if n % 2 == 0 {
            for f in (BEAT..3 * BEAT).step_by(701) {
                let (x, y) = (at(&before, &VOLUME, f), at(&s, &VOLUME, f));
                assert!((x - y).abs() < 4e-3, "{n}, {f}: {y} for {x}");
            }
        }
        agrees(&s, 2e-3);
    }
    Ok(())
}
