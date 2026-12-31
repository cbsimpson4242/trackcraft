// SPDX-License-Identifier: GPL-3.0-or-later
use super::{library::*, travel::*, *};
use crate::{
    audio::automation::{store, value},
    session::tempo::Meter,
};
use tempfile::tempdir;

pub(super) const TRACK: Owner = Owner::Track(0);
const FOUR: Meter = Meter {
    at: 0,
    over: 4,
    under: 4,
};
const LINE: Shape = Shape::Linear;
const HOLD: Shape = Shape::Hold;
/// Frames of a beat at 120.
pub(super) const BEAT: u64 = 24_000;

pub(super) fn add() -> Param {
    Param::Volume.kind(Some(Layer::Add))
}
fn scale() -> Param {
    Param::Volume.kind(Some(Layer::Scale))
}
fn pts(all: &[(u64, f32, Shape)]) -> Vec<Point> {
    all.iter().map(|&(at, v, s)| Point::new(at, v, s)).collect()
}
fn plain() -> Session {
    let silent = |name: &str| {
        create(name.into(), |w| {
            for _ in 0..200 {
                w.write_sample(0f32)?;
            }
            Ok(())
        })
        .unwrap()
    };
    Session {
        tracks: vec![silent("One"), silent("Two")],
        master: 1.,
        ..Session::default()
    }
}
fn curve() -> Vec<Point> {
    pts(&[
        (0, 0.2, LINE),
        (BEAT, 0.8, Shape::Curve(0.4)),
        (2 * BEAT, 0.3, HOLD),
        (3 * BEAT, 0.6, Shape::smooth(0.2)),
        (6 * BEAT, 0.1, LINE),
    ])
}
pub(super) fn drawn() -> Result<Session> {
    let mut s = plain();
    store(&mut s, TRACK, &Param::Volume, curve())?;
    Ok(s)
}
/// The tempo goes from 90 to 150 over eight beats, and on from there.
pub(super) fn ramped(mut s: Session) -> Result<Session> {
    let point = |at, bpm, ramp| tempo::Point {
        at,
        bpm: Bpm::whole(bpm),
        ramp,
    };
    s.retime(
        &[point(0, 90, true), point(8 * QUARTER, 150, false)],
        &[FOUR],
    )?;
    Ok(s)
}
pub(super) fn points(s: &Session, p: &Param) -> Vec<Point> {
    auto::points(s, TRACK, p).unwrap_or_default()
}
pub(super) fn at(s: &Session, p: &Param, f: u64) -> f32 {
    value(&points(s, p), f).unwrap()
}
pub(super) fn place(at: u64) -> Place {
    Place {
        owner: TRACK,
        param: Param::Volume,
        at,
    }
}
fn on(owner: Owner, param: Param, at: u64) -> Place {
    Place { owner, param, at }
}
fn make(s: &mut Session, from: u64, to: u64) -> Result<Place> {
    s.make_block(TRACK, &Param::Volume, (from, to))
}
fn edit(s: &mut Session, f: impl FnOnce(&mut Held, &[Section]) -> Result<()>) -> Result<()> {
    s.edit_blocks(TRACK, &Param::Volume, |h, g| f(h, &g.map))
}
pub(super) fn spans(s: &Session) -> Vec<(u64, u64)> {
    let all = s.blocks(TRACK, &Param::Volume).iter();
    all.map(|b| (b.at, b.end())).collect()
}
#[track_caller]
fn near(a: f32, b: f32) {
    assert!((a - b).abs() < 2e-4, "{a} for {b}");
}
/// What the parts say is what is in the curve.
#[track_caller]
pub(super) fn agrees(s: &Session, close: f32) {
    for owner in s.owners() {
        for h in &s.shelf(owner).clips {
            assert!(h.valid());
            let made = h.heard(&s.ground(&h.param)).unwrap();
            let have = auto::points(s, owner, &h.param).unwrap();
            for f in (0..9 * BEAT).step_by(997) {
                let (a, b) = (value(&made, f), value(&have, f));
                let (a, b) = (a.unwrap(), b.unwrap());
                assert!((a - b).abs() <= close, "{f}: {a} for {b}");
            }
        }
    }
}

#[test]
fn making_splitting_joining_and_dissolving_change_no_value() -> Result<()> {
    for ramp in [false, true] {
        for param in [Param::Volume, add(), scale()] {
            let mut s = plain();
            store(&mut s, TRACK, &param, curve())?;
            if ramp {
                s = ramped(s)?;
            }
            let before = points(&s, &param);
            let same = |s: &Session| assert_eq!(points(s, &param), before);
            for span in [(BEAT / 2, 5 * BEAT / 2), (5 * BEAT / 2, 4 * BEAT)] {
                s.make_block(TRACK, &param, span)?;
                same(&s);
                agrees(&s, 2e-3);
            }
            let cut = s.split_block(&on(TRACK, param.clone(), BEAT / 2), BEAT + 77)?;
            assert_eq!(cut.at, BEAT + 77);
            same(&s);
            assert_eq!(s.blocks(TRACK, &param).len(), 3);
            agrees(&s, 2e-3);
            let all: Vec<_> = s.blocks(TRACK, &param).iter().map(|b| b.at).collect();
            let one = s.join_blocks(TRACK, &param, &all)?;
            assert_eq!(one.at, BEAT / 2);
            same(&s);
            agrees(&s, 2e-3);
            // Part of them first, then the rest.
            s.split_block(&one, 2 * BEAT)?;
            assert_eq!(s.dissolve(TRACK, &param, |b| b.at < BEAT)?, 1);
            same(&s);
            agrees(&s, 2e-3);
            assert_eq!(s.dissolve(TRACK, &param, |_| true)?, 1);
            same(&s);
            assert!(s.held(TRACK, &param).is_none());
            assert!(s.dissolve(TRACK, &param, |_| true).is_err());
        }
    }
    Ok(())
}
#[test]
fn a_block_of_an_empty_lane_holds_the_value_that_is_set() -> Result<()> {
    let mut s = plain();
    s.tracks[0].lane.volume = 1.;
    let set = auto::read(&s, TRACK, &Param::Volume).unwrap();
    make(&mut s, BEAT, 2 * BEAT)?;
    for f in [0, BEAT, 2 * BEAT, 9 * BEAT] {
        near(at(&s, &Param::Volume, f), set);
    }
    s.make_block(TRACK, &add(), (BEAT, 2 * BEAT))?;
    near(at(&s, &add(), BEAT), 0.5);
    assert!(make(&mut s, BEAT, BEAT).is_err());
    assert!(s
        .make_block(Owner::PROJECT, &Param::Tempo, (0, BEAT))
        .is_err());
    Ok(())
}
#[test]
fn between_blocks_a_lane_follows_its_curve_or_holds() -> Result<()> {
    // A curve below is heard wherever there is no block.
    let mut s = drawn()?;
    make(&mut s, BEAT, 2 * BEAT)?;
    s.place_blocks(&[place(BEAT)], None, |_| Some(place(4 * BEAT)))?;
    near(at(&s, &Param::Volume, 4 * BEAT), 0.8);
    near(at(&s, &Param::Volume, 7 * BEAT), 0.1);
    near(at(&s, &Param::Volume, 3 * BEAT + 9), 0.6);
    // Without one, the last value stays until the next block, and the first
    // one is there from the beginning.
    let mut s = plain();
    let ramp = pts(&[(BEAT, 0.2, LINE), (2 * BEAT - 1, 0.7, LINE)]);
    store(&mut s, TRACK, &Param::Volume, ramp.clone())?;
    make(&mut s, BEAT, 2 * BEAT)?;
    s.place_blocks(&[place(BEAT)], Some(false), |_| Some(place(5 * BEAT)))?;
    for (f, v) in [(0, 0.2), (3 * BEAT, 0.7), (5 * BEAT - 1, 0.7)] {
        near(at(&s, &Param::Volume, f), v);
    }
    near(at(&s, &Param::Volume, 5 * BEAT), 0.2);
    near(at(&s, &Param::Volume, 9 * BEAT), 0.7);
    // A muted one is not there.
    s.each_block(&[place(5 * BEAT)], false, |b| {
        b.muted = true;
        true
    })?;
    near(at(&s, &Param::Volume, 5 * BEAT), 0.7);
    // A relative lane changes nothing there.
    for (param, rest) in [(add(), 0.5), (scale(), 1.)] {
        let dip = pts(&[
            (BEAT, rest, LINE),
            (3 * BEAT / 2, 0.2, LINE),
            (2 * BEAT - 1, rest, LINE),
        ]);
        store(&mut s, TRACK, &param, dip)?;
        s.make_block(TRACK, &param, (BEAT, 2 * BEAT))?;
        s.place_blocks(&[on(TRACK, param.clone(), BEAT)], Some(false), |p| {
            Some(on(TRACK, param.clone(), p.at + 3 * BEAT))
        })?;
        for f in [0, BEAT - 1, 2 * BEAT, 7 * BEAT] {
            near(at(&s, &param, f), rest);
        }
        near(at(&s, &param, 3 * BEAT / 2), 0.2);
        near(at(&s, &param, 9 * BEAT / 2), 0.2);
        for k in [BEAT, 4 * BEAT] {
            s.delete_blocks(&[on(TRACK, param.clone(), k)])?;
        }
        assert!(points(&s, &param).is_empty());
        // One that changed something before and after goes on with that.
        store(&mut s, TRACK, &param, ramp.clone())?;
        s.make_block(TRACK, &param, (BEAT, 2 * BEAT))?;
        s.each_block(&[on(TRACK, param.clone(), BEAT)], false, |b| {
            b.muted = true;
            true
        })?;
        for (f, v) in [(0, 0.2), (3 * BEAT / 2, rest), (7 * BEAT, 0.7)] {
            near(at(&s, &param, f), v);
        }
    }
    Ok(())
}
#[test]
fn edges_slides_loops_and_paces_have_exact_values() -> Result<()> {
    // Nothing is left of the curve once its last frame is in the block.
    let ramp = pts(&[(0, 0., LINE), (BEAT - 1, 1., LINE)]);
    let mut s = plain();
    store(&mut s, TRACK, &Param::Volume, ramp)?;
    make(&mut s, 0, BEAT)?;
    s.place_blocks(&[place(0)], None, |_| Some(place(2 * BEAT)))?;
    let first = s.clone();
    let v = |s: &Session, f: u64| at(s, &Param::Volume, f);
    // Trimmed at the left, the rest stays where it is.
    edit(&mut s, |h, m| {
        assert_eq!(h.trim(2 * BEAT, Side::Left, 9 * BEAT / 4, m)?, 9 * BEAT / 4);
        Ok(())
    })?;
    near(v(&s, 9 * BEAT / 4), 0.25);
    near(v(&s, 5 * BEAT / 2), 0.5);
    // Pulled back out, all of it is there again.
    edit(&mut s, |h, m| {
        h.trim(9 * BEAT / 4, Side::Left, 2 * BEAT, m).map(drop)
    })?;
    near(v(&s, 17 * BEAT / 8), 0.125);
    edit(&mut s, |h, m| {
        h.trim(2 * BEAT, Side::Right, 5 * BEAT / 2, m).map(drop)
    })?;
    near(v(&s, 4 * BEAT), 0.5);
    // Slid to the right by a quarter of a beat, it begins later.
    let mut s = first.clone();
    edit(&mut s, |h, _| h.slide(2 * BEAT, QUARTER as i64 / 4))?;
    near(v(&s, 2 * BEAT), 0.);
    near(v(&s, 5 * BEAT / 2), 0.25);
    // A loop goes around on the frame.
    let mut s = first.clone();
    edit(&mut s, |h, m| {
        assert!(h.cycle(2 * BEAT, m)?);
        h.trim(2 * BEAT, Side::Right, 11 * BEAT / 2, m).map(drop)
    })?;
    for k in 2..5 {
        near(v(&s, k * BEAT), 0.);
        near(v(&s, k * BEAT + BEAT / 2), 0.5);
        near(v(&s, (k + 1) * BEAT - 1), 1.);
    }
    near(v(&s, 7 * BEAT), 0.5);
    edit(&mut s, |h, m| h.again(2 * BEAT, 1, m))?;
    assert_eq!(spans(&s), [(2 * BEAT, 13 * BEAT / 2)]);
    // Slid within its loop.
    edit(&mut s, |h, _| h.slide(2 * BEAT, QUARTER as i64 / 4))?;
    near(v(&s, 2 * BEAT), 0.75);
    near(v(&s, 9 * BEAT / 4), 0.);
    // Twice as slow, and three times as fast.
    for (num, den) in [(2, 1), (1, 3)] {
        let mut s = first.clone();
        edit(&mut s, |h, m| h.stretch(2 * BEAT, BEAT * num / den, m))?;
        for k in 0..4 {
            let f = 2 * BEAT + BEAT * num / den * k / 4;
            near(v(&s, f), k as f32 / 4.);
        }
    }
    // Backwards, also when it goes around.
    let mut s = first.clone();
    edit(&mut s, |h, m| h.reverse(2 * BEAT, m))?;
    near(v(&s, 2 * BEAT), 1.);
    near(v(&s, 9 * BEAT / 4), 0.75);
    near(v(&s, 3 * BEAT - 1), 0.);
    edit(&mut s, |h, m| {
        h.cycle(2 * BEAT, m)?;
        h.again(2 * BEAT, 1, m)?;
        h.reverse(2 * BEAT, m)
    })?;
    for k in 2..4 {
        near(v(&s, k * BEAT), 0.);
        near(v(&s, k * BEAT + BEAT / 4), 0.25);
    }
    Ok(())
}
#[test]
fn blocks_never_lie_on_each_other() -> Result<()> {
    let mut s = drawn()?;
    make(&mut s, 0, 4 * BEAT)?;
    make(&mut s, 5 * BEAT, 6 * BEAT)?;
    // Put down in the middle of one, it takes that place.
    s.place_blocks(&[place(5 * BEAT)], None, |_| Some(place(BEAT)))?;
    assert_eq!(
        spans(&s),
        [(0, BEAT), (BEAT, 2 * BEAT), (2 * BEAT, 4 * BEAT)]
    );
    agrees(&s, 0.);
    near(at(&s, &Param::Volume, 5 * BEAT / 2), 0.3);
    // An edge stops at the next one.
    edit(&mut s, |h, m| {
        h.trim(BEAT, Side::Left, 0, m)?;
        h.trim(BEAT, Side::Right, 9 * BEAT, m).map(drop)
    })?;
    assert_eq!(spans(&s).len(), 3);
    assert!(edit(&mut s, |h, m| h.stretch(BEAT, 3 * BEAT, m)).is_err());
    assert!(edit(&mut s, |h, m| h.again(BEAT, 1, m)).is_err());
    // Several move over their own places.
    let all: Vec<_> = spans(&s).iter().map(|x| place(x.0)).collect();
    s.place_blocks(&all, None, |p| Some(place(p.at + BEAT / 2)))?;
    assert_eq!(spans(&s)[0], (BEAT / 2, 3 * BEAT / 2));
    assert_eq!(spans(&s).len(), 3);
    Ok(())
}
#[test]
fn linked_blocks_change_together_until_one_is_made_unique() -> Result<()> {
    let mut s = drawn()?;
    make(&mut s, 0, BEAT)?;
    let there = on(Owner::Track(1), Param::Balance, 3 * BEAT);
    s.place_blocks(&[place(0)], Some(true), |_| Some(place(3 * BEAT)))?;
    s.place_blocks(&[place(0)], Some(true), |_| Some(there.clone()))?;
    s.place_blocks(&[place(0)], Some(false), |_| Some(place(5 * BEAT)))?;
    let links = |s: &Session| {
        let all = s.blocks(TRACK, &Param::Volume).iter();
        all.map(|b| s.links_of(b)).collect::<Vec<_>>()
    };
    assert_eq!(links(&s), [3, 3, 1]);
    let other = |s: &Session| {
        let all = auto::points(s, Owner::Track(1), &Param::Balance).unwrap();
        value(&all, 7 * BEAT / 2).unwrap()
    };
    // Drawn into one of them, by the same way as every tool does it.
    let draw = |s: &mut Session, from: u64, v: f32| {
        let flat = pts(&[(from + BEAT / 4, v, LINE), (from + 3 * BEAT / 4, v, LINE)]);
        let span = (from + BEAT / 4, from + 3 * BEAT / 4);
        let all = lanes::draw::lay(&points(s, &Param::Volume), span, flat);
        store(s, TRACK, &Param::Volume, all)
    };
    draw(&mut s, 3 * BEAT, 0.9)?;
    for f in [BEAT / 2, 7 * BEAT / 2] {
        near(at(&s, &Param::Volume, f), 0.9);
    }
    near(other(&s), 0.9);
    near(at(&s, &Param::Volume, 11 * BEAT / 2), 0.5);
    agrees(&s, 0.);
    // Move all linked ones at once: they stay linked.
    let all = [place(0), place(3 * BEAT)];
    s.place_blocks(&all, None, |p| Some(place(p.at + BEAT)))?;
    assert_eq!(links(&s), [3, 3, 1]);
    assert_eq!(s.unlink_blocks(&[place(BEAT)])?, 1);
    draw(&mut s, BEAT, 0.1)?;
    near(at(&s, &Param::Volume, 3 * BEAT / 2), 0.1);
    near(at(&s, &Param::Volume, 9 * BEAT / 2), 0.9);
    near(other(&s), 0.9);
    // Turned around, one goes its own way too.
    edit(&mut s, |h, m| h.reverse(4 * BEAT, m))?;
    near(other(&s), 0.9);
    assert_eq!(links(&s), [1, 1, 1]);
    Ok(())
}
#[test]
fn drawing_goes_into_the_block_or_into_the_curve_below() -> Result<()> {
    let mut s = drawn()?;
    make(&mut s, BEAT, 2 * BEAT)?;
    // Over both edges of it.
    let all = vec![
        Point::new(BEAT / 2, 0.4, LINE),
        Point::new(5 * BEAT / 2, 0.9, LINE),
    ];
    let span = (BEAT / 2, 5 * BEAT / 2);
    let new = lanes::draw::lay(&points(&s, &Param::Volume), span, all);
    store(&mut s, TRACK, &Param::Volume, new.clone())?;
    for f in (0..7 * BEAT).step_by(313) {
        near(at(&s, &Param::Volume, f), value(&new, f).unwrap());
    }
    s.place_blocks(&[place(BEAT)], None, |_| Some(place(4 * BEAT)))?;
    near(at(&s, &Param::Volume, 9 * BEAT / 2), 0.65);
    // Into a round of a loop: all rounds have it.
    let mut s = drawn()?;
    make(&mut s, 0, BEAT)?;
    edit(&mut s, |h, m| h.again(0, 1, m))?;
    let flat = pts(&[(5 * BEAT / 4, 0.9, LINE), (7 * BEAT / 4, 0.9, LINE)]);
    let span = (5 * BEAT / 4, 7 * BEAT / 4);
    let new = lanes::draw::lay(&points(&s, &Param::Volume), span, flat);
    store(&mut s, TRACK, &Param::Volume, new)?;
    near(at(&s, &Param::Volume, BEAT / 2), 0.9);
    near(at(&s, &Param::Volume, 3 * BEAT / 2), 0.9);
    near(at(&s, &Param::Volume, 0), 0.2);
    agrees(&s, 0.);
    // A curve that is taken away takes its blocks along.
    auto::remove(&mut s, TRACK, &Param::Volume);
    assert!(s.tracks[0].lane.strands.clips.is_empty());
    Ok(())
}
#[test]
fn a_drag_over_a_loop_begins_with_what_was_there() -> Result<()> {
    let mut s = drawn()?;
    make(&mut s, 0, BEAT)?;
    edit(&mut s, |h, m| h.again(0, 1, m))?;
    s.place_blocks(&[place(0)], Some(true), |_| Some(place(4 * BEAT)))?;
    let was = s.clone();
    // Up and back down again in the first round, step by step.
    for v in [0.6, 0.9, 0.7] {
        let flat = pts(&[(BEAT / 4, v, LINE), (3 * BEAT / 4, v, LINE)]);
        let span = (BEAT / 4, 3 * BEAT / 4);
        let new = lanes::draw::lay(&points(&was, &Param::Volume), span, flat);
        s.store_over(&was, TRACK, &Param::Volume, new)?;
        for f in [BEAT / 2, 3 * BEAT / 2, 9 * BEAT / 2, 11 * BEAT / 2] {
            near(at(&s, &Param::Volume, f), v);
        }
        near(at(&s, &Param::Volume, 0), 0.2);
    }
    assert_eq!(s.lanes_unlike(&was), [(TRACK, Param::Volume)]);
    assert!(s.lanes_unlike(&s).is_empty());
    Ok(())
}
#[test]
fn a_loop_stays_on_the_beat_where_the_tempo_moves() -> Result<()> {
    let mut s = plain();
    let ramp = pts(&[(0, 0., LINE), (BEAT, 1., LINE)]);
    store(&mut s, TRACK, &Param::Volume, ramp)?;
    make(&mut s, 0, BEAT)?;
    edit(&mut s, |h, m| {
        for _ in 0..9 {
            h.again(0, 1, m)?;
        }
        Ok(())
    })?;
    let s = ramped(s)?;
    let map = s.sections();
    assert_eq!(spans(&s), [(0, tempo::frame(&map, 10.))]);
    let beats: Vec<_> = (0..=10).map(|k| tempo::frame(&map, k as f64)).collect();
    assert!(beats[1] - beats[0] > beats[9] - beats[8] + 5_000);
    for w in beats.windows(2) {
        let v = |f| at(&s, &Param::Volume, f);
        near(v(w[0]), 0.);
        near(v(w[1] - 1), 1.);
        near(v((w[0] + w[1]) / 2), 0.5);
    }
    // Back at one tempo, it is as it was.
    let mut even = s.clone();
    even.retime(
        &[tempo::Point {
            at: 0,
            bpm: Bpm::whole(120),
            ramp: false,
        }],
        &[FOUR],
    )?;
    assert_eq!(spans(&even), [(0, 10 * BEAT)]);
    near(at(&even, &Param::Volume, 9 * BEAT + BEAT / 2), 0.5);
    Ok(())
}
#[test]
fn time_that_is_moved_moves_blocks() -> Result<()> {
    let mut s = drawn()?;
    make(&mut s, BEAT, 3 * BEAT)?;
    let v = |s: &Session, f| at(s, &Param::Volume, f);
    let was = s.clone();
    s.delete_range((3 * BEAT / 2, 2 * BEAT), None)?;
    assert_eq!(
        spans(&s),
        [(BEAT, 3 * BEAT / 2), (3 * BEAT / 2, 5 * BEAT / 2)]
    );
    near(v(&s, BEAT), v(&was, BEAT));
    near(v(&s, 2 * BEAT), v(&was, 5 * BEAT / 2));
    near(v(&s, 5 * BEAT), v(&was, 11 * BEAT / 2));
    let mut s = was.clone();
    s.insert_range(2 * BEAT, BEAT, None)?;
    assert_eq!(spans(&s), [(BEAT, 2 * BEAT), (3 * BEAT, 4 * BEAT)]);
    near(v(&s, 7 * BEAT / 2), v(&was, 5 * BEAT / 2));
    // A copied range has the parts of blocks that lie in it.
    let mut s = was.clone();
    let piece = s.copy_range((3 * BEAT / 2, 4 * BEAT), None)?;
    s.paste_range(&piece, 8 * BEAT, &[0, 1])?;
    assert_eq!(spans(&s), [(BEAT, 3 * BEAT), (8 * BEAT, 19 * BEAT / 2)]);
    for k in 0..10 {
        let f = k * BEAT / 4;
        near(v(&s, 8 * BEAT + f), v(&was, 3 * BEAT / 2 + f));
    }
    agrees(&s, 2e-3);
    // Where the tempo moves, it is as many beats long.
    let mut s = ramped(was)?;
    let map = s.sections();
    let f = |b: f64| tempo::frame(&map, b);
    let piece = s.copy_range((f(1.), f(3.)), None)?;
    s.paste_range(&piece, f(9.), &[0, 1])?;
    // The copied tempo goes along, as everywhere.
    let map = s.sections();
    let f = |b: f64| tempo::frame(&map, b);
    assert_eq!(spans(&s)[1], (f(9.), f(11.)));
    near(v(&s, f(10.)), v(&s, f(2.)));
    Ok(())
}
#[test]
fn blocks_go_along_with_a_clip_that_is_moved_or_copied() -> Result<()> {
    let mut s = drawn()?;
    s.strands.follow = true;
    s.tracks[0].lane.clips = vec![Clip {
        start: BEAT,
        len: 2 * BEAT,
        ..Default::default()
    }];
    make(&mut s, 2 * BEAT, 4 * BEAT)?;
    let v = |s: &Session, f| at(s, &Param::Volume, f);
    let was = s.clone();
    let went = |copy| lanes::Went {
        owner: Owner::Track(0),
        from: BEAT,
        to: 3 * BEAT,
        now: Some((Owner::Track(0), 6 * BEAT)),
        copy,
    };
    s.carry_curves(&[went(true)])?;
    assert_eq!(spans(&s), [(2 * BEAT, 4 * BEAT), (7 * BEAT, 8 * BEAT)]);
    for k in 0..8 {
        let f = k * BEAT / 4;
        near(v(&s, 6 * BEAT + f), v(&was, BEAT + f));
    }
    let mut s = was.clone();
    s.carry_curves(&[went(false)])?;
    assert_eq!(spans(&s), [(3 * BEAT, 4 * BEAT), (7 * BEAT, 8 * BEAT)]);
    near(v(&s, 15 * BEAT / 2), v(&was, 5 * BEAT / 2));
    near(v(&s, 7 * BEAT / 2), v(&was, 7 * BEAT / 2));
    Ok(())
}
#[test]
fn projects_keep_blocks_and_say_so() -> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("one.tcs");
    let mut s = drawn()?;
    s.save(&path, false)?;
    assert_eq!(&std::fs::read(&path)?[..8], b"TCSTUD01");
    assert!(!serde_json::to_string(&s.tracks[0].lane)?.contains("blocks"));
    let plain = s.tracks[0].lane.clone();
    make(&mut s, BEAT, 2 * BEAT)?;
    s.each_block(&[place(BEAT)], true, |b| {
        (b.name, b.color) = ("Swell".into(), 3);
        true
    })?;
    s.place_blocks(&[place(BEAT)], Some(true), |_| Some(place(4 * BEAT)))?;
    edit(&mut s, |h, m| h.again(4 * BEAT, 1, m))?;
    let path = dir.path().join("two.tcs");
    s.save(&path, false)?;
    assert_eq!(&std::fs::read(&path)?[..8], b"TCSTUD05");
    let open = Session::open(&path)?;
    assert_eq!(open.tracks[0].lane.strands, s.tracks[0].lane.strands);
    assert_eq!(points(&open, &Param::Volume), points(&s, &Param::Volume));
    let again = dir.path().join("three.tcs");
    open.save(&again, false)?;
    assert!(std::fs::read(&path)? == std::fs::read(&again)?);
    // Without a block, nothing of it is left in the file.
    let mut s = drawn()?;
    make(&mut s, BEAT, 2 * BEAT)?;
    s.dissolve(TRACK, &Param::Volume, |_| true)?;
    s.with_shelf(TRACK, |f| f.rows.clear());
    assert_eq!(
        serde_json::to_string(&s.tracks[0].lane)?,
        serde_json::to_string(&plain)?
    );
    // What is broken is not opened.
    let mut odd = open.clone();
    odd.tracks[0].lane.strands.clips[0].blocks[0].len = 9 * BEAT;
    assert!(!odd.tracks[0].lane.strands.valid());
    Ok(())
}
#[test]
fn the_library_has_clips_by_name() -> Result<()> {
    let dir = tempdir()?;
    let lib = Library::new(dir.path().join("Automation"));
    assert!(lib.list().is_empty());
    let mut s = drawn()?;
    make(&mut s, BEAT, 3 * BEAT)?;
    edit(&mut s, |h, m| h.again(BEAT, 1, m))?;
    let b = s.blocks(TRACK, &Param::Volume)[0].clone();
    let saved = Saved::of(&b, None, &s.sections(), "Slow rise");
    let path = lib.save(&saved, false)?;
    assert_eq!(path, dir.path().join("Automation/Slow rise.json"));
    assert!(lib.save(&saved, false).is_err());
    lib.save(&saved, true)?;
    let mut other = saved.clone();
    other.name = "../a: b/c".into();
    let path = lib.save(&other, false)?;
    assert_eq!(path.parent(), Some(&*dir.path().join("Automation")));
    assert_eq!(
        lib.list(),
        [".._a_ b_c", "Slow rise"].map(|n| {
            lib.path(n)
                .file_stem()
                .unwrap()
                .to_str()
                .unwrap()
                .to_string()
        })
    );
    // Nothing in the file is about this computer.
    let text = std::fs::read_to_string(lib.path("Slow rise"))?;
    assert!(!text.contains(dir.path().to_str().unwrap()));
    // It lies on the beats of any project.
    let open = lib.load("Slow rise")?;
    assert_eq!(open, saved);
    let mut t = ramped(plain())?;
    let map = t.sections();
    let to = tempo::frame(&map, 4.);
    t.edit_blocks(TRACK, &Param::Balance, |h, g| {
        h.put(open.block(&g.map, to), &g.map);
        Ok(())
    })?;
    let b = &t.blocks(TRACK, &Param::Balance)[0];
    assert_eq!((b.at, b.end()), (to, tempo::frame(&map, 8.)));
    assert!(lib.load("Slow fall").is_err());
    for text in ["{}", "[1", "{\"format\":\"Other\"}"] {
        std::fs::write(lib.path("odd"), text)?;
        assert!(lib.load("odd").is_err());
    }
    Ok(())
}
#[test]
fn plain_forms_have_no_blocks() -> Result<()> {
    let mut s = drawn()?;
    make(&mut s, BEAT, 2 * BEAT)?;
    store(&mut s, TRACK, &scale(), pts(&[(0, 0.5, LINE)]))?;
    s.make_block(TRACK, &scale(), (0, 8 * BEAT))?;
    assert!(s.layered_for_tests());
    let flat = s.flattened().unwrap();
    assert!(!flat.layered_for_tests());
    near(at(&flat, &Param::Volume, BEAT), 0.4);
    assert!(s.flatten(TRACK, &Param::Volume)?);
    assert!(s.held(TRACK, &Param::Volume).is_none());
    assert!(s.held(TRACK, &scale()).is_none());
    near(at(&s, &Param::Volume, BEAT), 0.4);
    let lot = Lot::bare(&Param::Volume, &curve());
    assert!(lot.blocks.is_empty());
    Ok(())
}
