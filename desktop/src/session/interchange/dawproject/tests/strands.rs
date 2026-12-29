// SPDX-License-Identifier: GPL-3.0-or-later
//! Lanes and bent curves on their way through the format. Our own state keeps
//! all of it. The format has straight and held ways only, so that others see a
//! bend as short straight lines.
use super::*;
use crate::{
    audio::automation::{store, value},
    session::lanes::Row,
};

const TRACK: Owner = Owner::Track(2);

fn bent() -> Result<Session> {
    let mut s = rich()?;
    let p = |at, value, shape| Point::new(at, value, shape);
    let volume = vec![
        p(1_000, 0.1, Shape::smooth(0.7)),
        p(60_000, 0.6, Shape::Curve(-0.8)),
        p(90_000, 0.2, Shape::Hold),
        p(120_000, 0.5, Shape::Smooth(-0.5, 0.1, 0.7)),
        p(200_000, 0.3, Shape::Linear),
    ];
    store(&mut s, TRACK, &Param::Volume, volume)?;
    s.with_shelf(TRACK, |l| {
        l.open(&Param::Volume);
        l.open(&Param::Mute);
        l.rows[1] = Row {
            height: 116,
            folded: true,
            ..Row::new(Param::Mute)
        };
        l.cover = Some(Param::Balance);
        l.off = vec![Param::Mute];
    });
    s.with_shelf(Owner::PROJECT, |l| l.shut = true);
    s.strands.follow = true;
    s.strands.tempo = Some(true);
    Ok(s)
}

#[test]
fn lanes_and_bends_return_exactly() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let s = bent()?;
    let back = round(&s, dir.path(), |_| {})?.session;
    same(&s, &back);
    assert_eq!(s.strands, back.strands);
    for (a, b) in s.tracks.iter().zip(&back.tracks) {
        assert_eq!(a.lane.strands, b.lane.strands);
        assert_eq!(a.lane.curves, b.lane.curves);
    }
    assert!(part(&s)? == part(&back)?);
    Ok(())
}

#[test]
fn another_program_sees_bends_as_short_lines() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut s = bent()?;
    s.with_shelf(TRACK, |l| l.off.clear());
    let back = round(&s, dir.path(), |files| files.retain(|f| f.0 != EXTRA))?.session;
    let name = &s.tracks[2].lane.name;
    let t = back.tracks.iter().find(|t| t.lane.name == *name);
    let l = &t.context("no track")?.lane;
    let find = |l: &Lane| l.curves.iter().find(|c| c.param == Param::Volume).cloned();
    let was = find(&s.tracks[2].lane).context("no curve")?.points;
    let now = find(l).context("no curve")?.points;
    assert!(now.len() > 60, "{}", now.len());
    let bends = |p: &Point| matches!(p.shape, Shape::Curve(_) | Shape::Smooth(..));
    assert!(!now.iter().any(bends));
    let mut worst = 0f32;
    for f in (1_000..200_000u64).step_by(37) {
        // A step may move by the resolution of the format.
        if f.abs_diff(120_000) < 50 {
            continue;
        }
        let (a, b) = (value(&was, f), value(&now, f));
        worst = worst.max((a.unwrap_or(0.) - b.unwrap_or(0.)).abs());
    }
    println!("bends as lines are off by up to {worst}");
    assert!(worst < 0.01, "{worst}");
    Ok(())
}
