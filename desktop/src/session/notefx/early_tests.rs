// SPDX-License-Identifier: GPL-3.0-or-later
use super::super::tests::{play, Plain};
use super::*;
use crate::session::tempo::{Point, Tempo, QUARTER};

fn human(late: i16, early: i16) -> Device {
    let d = Device::new(Kind::Humanize).with(0, late).with(1, 0);
    d.with(EARLY, early)
}
/// Every quarter of so many beats.
fn beats(n: i64) -> Vec<Plain> {
    (0..n).map(|k| (k * 480, k * 480 + 240, 60, 100)).collect()
}
/// A clip of plain quarters behind one of these, in frames of the song.
fn song(d: Device, bends: bool) -> Session {
    let mut s = Session {
        bpm: 120.into(),
        ..Session::default()
    };
    if bends {
        let point = |at: u64, bpm: u32| Point {
            at: at * QUARTER,
            bpm: bpm.into(),
            ramp: false,
        };
        s.tempo = Tempo {
            points: vec![point(0, 60), point(4, 180)],
            ..Tempo::default()
        };
    }
    let empty = Sequence::new(120, 2);
    let t = crate::session::sequence_track("T".into(), empty, Voice::Saw, 0, &[]).unwrap();
    s.tracks.push(t);
    s.tracks[0].lane.clips.clear();
    let to = tempo::frame(&s.sections(), 8.);
    let note = |k: u32| Note {
        tick: k * 480,
        key: 60,
        len: 240,
        velocity: 100,
        expression: Default::default(),
        ops: Default::default(),
    };
    s.lay_notes(0, 0, to, (0..8).map(note).collect()).unwrap();
    s.tracks[0].lane.sequence.as_mut().unwrap().fx = Chain(vec![d]);
    // Every edit ends with this.
    s.conform().unwrap();
    s
}
/// How many milliseconds each note is behind its beat.
fn off(s: &Session, block: u64) -> Vec<f64> {
    let map: Arc<[Section]> = s.sections().into();
    let t = &s.tracks[0];
    let plan = Plan::always(s, t, map.clone()).unwrap();
    let part = &Plan::parts(&t.laid(), Rate::FILE)[0];
    let mut pass = plan.pass_over(part.span(0), part.flow(), part.rings());
    let mut on = vec![];
    let mut now = 0;
    while !pass.done() {
        now += block;
        pass.advance(now, |c| {
            if c.on {
                on.push(c.frame);
            }
        });
        assert!(now < 10_000_000);
    }
    assert_eq!(on.len(), 8);
    let of = |(k, f): (usize, &u64)| {
        let beat = tempo::frame(&map, k as f64);
        (*f as f64 - beat as f64) * 1000. / RATE as f64
    };
    on.iter().enumerate().map(of).collect()
}

#[test]
fn without_it_nothing_waits_and_nothing_is_written() -> Result<()> {
    let old = Device::new(Kind::Humanize);
    // As it was stored before there was such a setting.
    let json = r#"[{"kind":"Humanize","on":true,"values":[10,10,100,0]}]"#;
    assert_eq!(serde_json::to_string(&Chain(vec![old.clone()]))?, json);
    let mut d = old.clone().with(EARLY, 0);
    assert_eq!(d.values.len(), 5);
    d.trim();
    assert_eq!(d, old);
    let read: Chain = serde_json::from_str(json)?;
    assert_eq!(read.0, std::slice::from_ref(&old));
    for chain in [read, Chain(vec![old.clone().with(EARLY, 0)])] {
        assert_eq!(chain.wait_ms(120), 0.);
        assert!(chain.valid());
        let notes = beats(32);
        assert_eq!(
            play(&chain.0, &notes, 32 * 480),
            play(std::slice::from_ref(&old), &notes, 32 * 480)
        );
    }
    let plan = |d: Device| {
        let s = song(d, false);
        Plan::always(&s, &s.tracks[0], s.sections().into())
            .unwrap()
            .ahead()
    };
    assert_eq!(plan(old), 0);
    assert!(plan(human(10, 20)) >= RATE as u64 / 50);
    Ok(())
}

#[test]
fn live_keys_wait_for_as_long_as_a_note_may_be_early() {
    for bpm in [60, 97, 120, 240] {
        let ms = Chain(vec![human(10, 25)]).wait_ms(bpm);
        assert!((25. ..25.1).contains(&ms), "{bpm}: {ms}");
    }
    // Behind each other they add up, and one that is off takes nothing.
    let mut idle = human(10, 50);
    idle.on = false;
    let ms = Chain(vec![human(10, 25), idle, human(0, 10)]).wait_ms(120);
    assert!((35. ..35.1).contains(&ms), "{ms}");
}

#[test]
fn notes_land_before_and_behind_their_time() {
    // One tick is a little more than a millisecond at 120 BPM.
    let ticks = |ms: f64| (ms * 0.96) as i64;
    let wait = ticks(20.);
    let out = play(&[human(30, 20)], &beats(400), 400 * 480);
    assert_eq!(out.len(), 400);
    let by: Vec<i64> = out
        .iter()
        .enumerate()
        .map(|(k, n)| n.0 - k as i64 * 480 - wait)
        .collect();
    assert!(by
        .iter()
        .all(|b| (-ticks(20.) - 1..=ticks(30.) + 1).contains(b)));
    // Two of five come early, and both ends are reached.
    let early = by.iter().filter(|b| **b < 0).count();
    assert!((120..200).contains(&early), "{early}");
    assert!(by.iter().any(|b| *b < -ticks(17.)) && by.iter().any(|b| *b > ticks(27.)));
    // Each keeps its length.
    assert!(out.iter().all(|n| (239..=241).contains(&(n.1 - n.0))));
    // The same seed gives the same, and another one does not.
    let again = play(&[human(30, 20)], &beats(400), 400 * 480);
    assert_eq!(again, out);
    assert_ne!(
        play(&[human(30, 20).with(3, 5)], &beats(400), 400 * 480),
        out
    );
}

#[test]
fn a_clip_makes_up_for_what_it_reports() {
    for bends in [false, true] {
        let s = song(human(12, 30), bends);
        let all = off(&s, 500);
        for block in [1_000_000, 64, 7919] {
            assert_eq!(off(&s, block), all);
        }
        // Milliseconds are the same at any tempo, but for a rounded tick.
        assert!(all.iter().all(|ms| (-32. ..=13.).contains(ms)), "{all:?}");
        assert!(all[1..].iter().any(|ms| *ms < -2.), "{all:?}");
        // Nothing is ahead of the clip itself.
        assert!(all[0] >= 0.);
    }
    let late = off(&song(human(12, 0), false), 500);
    assert!(late.iter().all(|ms| *ms >= 0.));
}

#[test]
fn shapes_are_places_to_begin_from() {
    let d = Device::new(Kind::Humanize).with(3, 7).with(2, 90);
    assert_eq!(d.shape(), None);
    for i in 0..SHAPES.len() {
        let new = d.clone().shaped(i);
        assert_eq!(new.shape(), Some(i));
        assert_eq!((new.get(2), new.get(3)), (90, 7));
        assert!(Chain(vec![new]).valid());
    }
    // One is early for the most part, one never.
    let mean = |i: usize| {
        let d = d.clone().shaped(i).with(2, 100);
        let wait = Chain(vec![d.clone()]).wait() / SUB;
        let out = play(&[d], &beats(200), 200 * 480);
        let all = out
            .iter()
            .enumerate()
            .map(|(k, n)| n.0 - k as i64 * 480 - wait);
        all.sum::<i64>() as f64 / 200.
    };
    let (rushed, back, loose) = (mean(0), mean(1), mean(2));
    assert!(
        rushed < -4. && back > 8. && loose.abs() < 3.,
        "{rushed} {back} {loose}"
    );
}
