// SPDX-License-Identifier: GPL-3.0-or-later
//! What becomes of curves of events, of curves that only change another one and
//! of automation clips when their track is split.
use super::{
    place::What,
    place_tests::{near, plain, run},
};
use crate::{
    audio::{
        automation::{self as auto, Layer, Owner, Param, Point, Shape},
        tests::render,
    },
    session::{
        carried::{Change, Trace},
        events::Op,
        stretch::Progress,
        takes::Place,
        Session,
    },
};
use anyhow::{Context, Result};

const SOURCE: Owner = Owner::Track(0);

fn line(a: f32, b: f32) -> Vec<Point> {
    vec![
        Point::new(1_000, a, Shape::Linear),
        Point::new(20_000, b, Shape::Linear),
    ]
}
fn what() -> What {
    What::Clips(vec![(0, 0)])
}
/// The clip as two events, of which the second one moves a setting.
fn carrying(to: Param) -> Result<Session> {
    let mut s = plain()?;
    s.tracks[0].lane.volume = 0.7;
    let (at, none) = (Place::Clip(0), Progress::default());
    s.edit_events(0, at, &[0], &Op::Open, &none)?;
    let e = &s.tracks[0].lane.clips[0].events().context("no events")?[0];
    let middle = e.start + e.len / 2;
    s.edit_events(0, at, &[0], &Op::Split(vec![middle], None), &none)?;
    let sway = Trace {
        amount: 0.6,
        len: 480,
        points: vec![
            Point::new(0, 0.1, Shape::Linear),
            Point::new(240, 0.7, Shape::Linear),
            Point::new(480, 0.2, Shape::Hold),
        ],
        ..Trace::new(to, "Setting".into())
    };
    s.edit_events(0, at, &[1], &Op::Carry(Change::Put(sway)), &none)?;
    s.check_whole()?;
    Ok(s)
}

#[test]
fn curves_of_events_move_every_stem_as_they_moved_the_source() -> Result<()> {
    for to in [Param::Gain, Param::Volume, Param::Pan, Param::Balance] {
        let old = carrying(to.clone())?;
        let mut still = old.clone();
        still.tracks[0].lane.rename_carried(|_| false);
        assert!(render(&old)? != render(&still)?, "{to:?}");
        let new = run(&old, what())?;
        near(&render(&new)?, &render(&old)?, 1e-5);
        for t in &new.tracks[1..5] {
            let events = t.lane.clips[0].events().context("no events")?;
            assert_eq!(events[1].carry().traces()[0].to, to);
        }
        // A folder has no events. A strip that they move stays with them.
        let level = new.tracks[1].lane.volume as f32;
        assert_eq!(level, if matches!(to, Param::Volume | Param::Balance) { 0.7 } else { 1. }, "{to:?}");
    }
    Ok(())
}
#[test]
fn curves_that_change_others_go_with_their_setting() -> Result<()> {
    let mut old = plain()?;
    let add = Param::Balance.kind(Some(Layer::Add));
    let scale = Param::Volume.kind(Some(Layer::Scale));
    let own = Param::Gain.kind(Some(Layer::Scale));
    for (p, points) in [
        (Param::Volume, line(0.5, 0.3)),
        (scale.clone(), line(1., 0.4)),
        (add.clone(), line(0.5, 0.8)),
        (own.clone(), line(0.9, 0.2)),
    ] {
        auto::store(&mut old, SOURCE, &p, points)?;
    }
    let new = run(&old, what())?;
    near(&render(&new)?, &render(&old)?, 1e-5);
    let bus = Owner::Bus(new.folders[0].bus);
    for p in [&Param::Volume, &scale, &add] {
        assert_eq!(auto::points(&new, bus, p), auto::points(&old, SOURCE, p), "{p:?}");
        assert!(auto::points(&new, Owner::Track(1), p).is_none(), "{p:?}");
    }
    assert!(auto::points(&new, bus, &own).is_none());
    assert_eq!(auto::points(&new, Owner::Track(4), &own), auto::points(&old, SOURCE, &own));
    Ok(())
}
#[test]
fn automation_clips_go_to_where_their_lane_goes() -> Result<()> {
    let mut old = plain()?;
    for p in [Param::Volume, Param::Gain] {
        auto::store(&mut old, SOURCE, &p, line(0.5, 0.2))?;
        old.make_block(SOURCE, &p, (2_000, 15_000))?;
    }
    let new = run(&old, what())?;
    near(&render(&new)?, &render(&old)?, 1e-5);
    let bus = Owner::Bus(new.folders[0].bus);
    assert_eq!(new.blocks(bus, &Param::Volume), old.blocks(SOURCE, &Param::Volume));
    assert!(new.blocks(bus, &Param::Gain).is_empty());
    for t in 1..5 {
        let own = Owner::Track(t);
        assert_eq!(new.blocks(own, &Param::Gain), old.blocks(SOURCE, &Param::Gain));
        assert!(new.blocks(own, &Param::Volume).is_empty());
    }
    Ok(())
}
