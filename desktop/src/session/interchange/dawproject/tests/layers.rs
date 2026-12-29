// SPDX-License-Identifier: GPL-3.0-or-later
//! Curves over curves, which other programs get as the one they come to.
use super::*;
use crate::audio::automation::{points, store, value, Layer, Owner, Param, Point, Shape};

#[test]
fn relative_curves_are_exchanged_as_what_they_come_to() -> Result<()> {
    let mut s = Session::demo()?;
    let line = |all: &[(u64, f32)]| -> Vec<Point> {
        let point = |&(at, v): &(u64, f32)| Point::new(at, v, Shape::Linear);
        all.iter().map(point).collect()
    };
    let track = Owner::Track(0);
    let over = |l| Param::Volume.kind(Some(l));
    store(
        &mut s,
        track,
        &Param::Volume,
        line(&[(0, 0.2), (96_000, 0.6)]),
    )?;
    store(
        &mut s,
        track,
        &over(Layer::Add),
        line(&[(48_000, 0.5), (60_000, 0.6)]),
    )?;
    store(&mut s, track, &over(Layer::Scale), line(&[(0, 0.5)]))?;
    // This one has nothing below it but the knob.
    let other = Owner::Track(1);
    store(
        &mut s,
        other,
        &over(Layer::Scale),
        line(&[(0, 1.), (96_000, 0.5)]),
    )?;
    // And this one is off.
    let off = Param::Pan.kind(Some(Layer::Add));
    store(&mut s, track, &off, line(&[(0, 0.9)]))?;
    s.tracks[0].lane.strands.off.push(off);

    let dir = tempfile::tempdir()?;
    let path = dir.path().join("a.dawproject");
    let mut report = Report::default();
    write(&s, "A song", &path, &Progress::default(), &mut report)?;
    assert!(format!("{:?}", report.0).contains("the curve that they come to"));
    let back = round(&s, dir.path(), |_| {})?.session;
    let curve = points(&back, track, &Param::Volume).unwrap();
    for (at, want) in [(0, 0.1), (48_000, 0.2), (60_000, 0.425), (96_000, 0.5)] {
        let v = value(&curve, at).unwrap();
        assert!((v - want).abs() < 1e-3, "{at}: {v} for {want}");
    }
    assert!(points(&back, track, &over(Layer::Add)).is_none());
    assert!(points(&back, track, &Param::Pan)
        .unwrap_or_default()
        .is_empty());
    let end = points(&back, other, &Param::Volume).unwrap();
    let ratio = value(&end, 96_000).unwrap() / value(&end, 0).unwrap();
    assert!((ratio - 0.5).abs() < 1e-3);
    // The project itself is not changed by it.
    assert!(points(&s, track, &over(Layer::Add)).is_some());
    Ok(())
}
