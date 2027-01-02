// SPDX-License-Identifier: GPL-3.0-or-later
//! Lanes for the three kinds of curve, what is written into which of them, and
//! what a control shows meanwhile. How they sound is in `audio/automation`.
use super::*;
use auto::Layer;

fn offset() -> Param {
    VOLUME.kind(Some(Layer::Add))
}
fn scaling() -> Param {
    VOLUME.kind(Some(Layer::Scale))
}
#[track_caller]
fn at(a: &Studio) -> Param {
    a.arrange.strands.at.as_ref().unwrap().param.clone()
}
/// Where the volume of the first track comes out at a frame.
fn comes_to(a: &Studio, frame: u64) -> f32 {
    let base = auto::value(&curve(a, FIRST, &VOLUME), frame).unwrap();
    a.strand_lands_at(FIRST, &VOLUME, base, frame)
        .unwrap_or(base)
}

#[test]
fn a_lane_leads_to_the_other_kinds_of_its_setting() -> Result<()> {
    let mut a = open()?;
    let n = lane_of(&a, FIRST, &VOLUME) as u16;
    // Undo of a new lane leaves the keys elsewhere, as for any other lane.
    exact(&mut a, |a| {
        click(a, action(Part::Kind(n)))?;
        go_on(a)
    })?;
    a.strand_give(Place::new(FIRST, offset()));
    let rows = |a: &Studio| -> Vec<Param> {
        let shelf = a.now.session.shelf(FIRST);
        shelf.rows.iter().map(|r| r.param.clone()).collect()
    };
    let i = rows(&a).iter().position(|p| *p == VOLUME).unwrap();
    assert_eq!(rows(&a)[i + 1], offset(), "beside its own lane");
    exact(&mut a, |a| key(a, "O"))?;
    a.strand_give(Place::new(FIRST, scaling()));
    // All three are there now, so that going on only moves the keys.
    let n = steps(&a);
    key(&mut a, "O")?;
    assert_eq!((at(&a), steps(&a)), (VOLUME, n));
    key(&mut a, "Shift+O")?;
    assert_eq!((at(&a), steps(&a)), (scaling(), n));
    // The palette has a name for each.
    for (id, p) in [
        ("lanes.kind-own", VOLUME),
        ("lanes.kind-offset", offset()),
        ("lanes.kind-scale", scaling()),
    ] {
        a.perform(super::super::commands::index(id))?;
        assert_eq!(at(&a), p);
    }
    // Every tool works in them. The middle of an offset is no change.
    a.strand_give(Place::new(FIRST, offset()));
    see(&mut a);
    let n = lane_of(&a, FIRST, &offset());
    let p = spot(&a, n, BAR_LEN, 0.75);
    exact(&mut a, |a| tap(a, p))?;
    let v = curve(&a, FIRST, &offset())[0].value;
    assert!((v - 0.75).abs() < 0.02);
    let shown = a.strand_value(FIRST, &offset(), 0.5);
    assert!(!shown.contains(['+', '-']), "{shown}");
    assert!(a.strand_value(FIRST, &offset(), 0.75).starts_with('+'));
    exact(&mut a, |a| key(a, "Up"))?;
    exact(&mut a, |a| key(a, "Delete"))?;
    // As the one that lies over the clips, it is changed there.
    a.now
        .session
        .with_shelf(FIRST, |f| f.cover = Some(VOLUME.clone()));
    a.strand_give(Place {
        cover: true,
        cell: false,
        ..Place::new(FIRST, VOLUME)
    });
    see(&mut a);
    exact(&mut a, |a| key(a, "O"))?;
    assert_eq!(a.now.session.shelf(FIRST).cover, Some(offset()));
    // What is on or off has steps, but nothing to scale. The tempo has one kind.
    a.strand_show(FIRST, Param::Mute)?;
    key(&mut a, "O")?;
    assert_eq!(at(&a), Param::Mute.kind(Some(Layer::Add)));
    key(&mut a, "O")?;
    assert_eq!(at(&a), Param::Mute);
    a.strand_show(Owner::PROJECT, Param::Tempo)?;
    see(&mut a);
    let before = bytes(&a);
    assert!(a
        .strand_kind_here(Some(Layer::Add))
        .is_err_and(|e| !e.to_string().is_empty()));
    assert!(bytes(&a) == before);
    Ok(())
}

#[test]
fn a_control_writes_into_the_curve_that_was_chosen() -> Result<()> {
    for (mode, p) in [
        (1, VOLUME),
        (1, offset()),
        (1, scaling()),
        (2, offset()),
        (2, scaling()),
        (3, VOLUME),
        (3, offset()),
        (3, scaling()),
    ] {
        let (mut a, mut l) = playing()?;
        set(&mut a, FIRST, &VOLUME, &[(0, 0.6, Shape::Hold)]);
        set(&mut a, FIRST, &offset(), &[(0, 0.45, Shape::Hold)]);
        set(&mut a, FIRST, &scaling(), &[(0, 0.9, Shape::Hold)]);
        a.strand_show(FIRST, p.clone())?;
        see(&mut a);
        assert!(a.strand_written(FIRST, &VOLUME), "its own unless chosen");
        if p != VOLUME {
            // By key, and again by the button in the head of the lane.
            key(&mut a, "W")?;
            assert!(a.strand_written(FIRST, &p) && !a.strand_written(FIRST, &VOLUME));
            key(&mut a, "W")?;
            assert!(a.strand_written(FIRST, &VOLUME));
            let n = lane_of(&a, FIRST, &p) as u16;
            click(&mut a, action(Part::Into(n)))?;
            assert!(a.strand_written(FIRST, &p));
        }
        let before = bytes(&a);
        let all = [VOLUME, offset(), scaling()];
        let old = all.clone().map(|p| curve(&a, FIRST, &p));
        a.strand_set_mode(FIRST, mode);
        run(&mut a, &mut l, 8000)?;
        see(&mut a);
        let h = find(&a, Volume(0));
        let (x, y) = (h.x + 8., h.y + h.h / 2.);
        a.press(x, y)?;
        a.motion(x, y + 12.);
        run(&mut a, &mut l, 8000)?;
        let held = a.cursor - 1600;
        a.release()?;
        run(&mut a, &mut l, 24_000)?;
        let end = a.cursor - 1600;
        a.pause()?;
        let what = format!("mode {mode} into {p:?}");
        for (q, old) in all.iter().zip(&old) {
            assert_eq!(curve(&a, FIRST, q) != *old, *q == p, "{what}: {q:?}");
        }
        // It was turned down from where it came out, 0.6 × 0.9 − 0.1.
        let to = comes_to(&a, held);
        assert!(to < 0.43 && to > 0.05, "{what}: {to}");
        let after = comes_to(&a, end);
        match mode {
            1 => assert!((after - 0.44).abs() < 2e-3, "{what}: {after}"),
            _ => assert!((after - to).abs() < 2e-3, "{what}: {after} {to}"),
        }
        while bytes(&a) != before {
            a.action(Undo)
                .with_context(|| format!("{what} left something"))?;
        }
        drop(l);
    }
    Ok(())
}

#[test]
fn a_knob_shows_its_own_value_and_where_it_comes_out() -> Result<()> {
    let (mut a, mut l) = playing()?;
    let mark = |a: &Studio| a.sway_mark(Volume(0));
    set(&mut a, FIRST, &VOLUME, &[(0, 0.6, Shape::Hold)]);
    see(&mut a);
    assert!(mark(&a).is_none(), "nothing is laid over it");
    set(&mut a, FIRST, &offset(), &[(0, 0.45, Shape::Hold)]);
    set(&mut a, FIRST, &scaling(), &[(0, 0.5, Shape::Hold)]);
    run(&mut a, &mut l, 8000)?;
    see(&mut a);
    let near = |a: f32, b: f32| (a - b).abs() < 1e-4;
    let m = mark(&a).unwrap();
    assert!(near(m.value, 0.6) && near(m.lands.unwrap(), 0.2), "{m:?}");
    assert!(near(a.strand_now(FIRST, &VOLUME), 0.6));
    // Moved by hand it is the knob's own value that changes.
    let h = find(&a, Volume(0));
    let (x, y) = (h.x + 8., h.y + h.h / 2.);
    a.press(x, y)?;
    a.motion(x, y - 20.);
    a.release()?;
    run(&mut a, &mut l, 1600)?;
    let own = auto::read(&a.now.session, FIRST, &VOLUME).unwrap();
    assert!((own - 0.6).abs() > 0.01, "{own}");
    let m = mark(&a).unwrap();
    assert!(near(m.value, own), "{m:?}");
    assert!(near(m.lands.unwrap(), own * 0.5 - 0.1), "{m:?}");
    // One curve is handed back or switched off without the others.
    a.now
        .session
        .with_shelf(FIRST, |f| f.off.push(scaling().clone()));
    a.rebuild()?;
    let m = mark(&a).unwrap();
    assert!(near(m.lands.unwrap(), own - 0.1), "{m:?}");
    drop(l);
    Ok(())
}

#[test]
fn a_choice_to_write_follows_its_track_and_goes_with_it() -> Result<()> {
    let mut a = open()?;
    a.strand_write_into(SECOND, &offset())?;
    a.keyboard(Select(0))?;
    a.delete_tracks()?;
    see(&mut a);
    assert!(a.strand_written(FIRST, &offset()));
    a.delete_tracks()?;
    see(&mut a);
    assert!(a.arrange.strands.into.is_empty());
    Ok(())
}

#[test]
fn a_curve_and_its_lane_become_relative_in_one_step() -> Result<()> {
    let mut a = open()?;
    set(&mut a, FIRST, &VOLUME, &RISE);
    a.undo.clear();
    a.strand_give(Place::new(FIRST, VOLUME));
    let has = |a: &Studio| a.now.session.shelf(FIRST).at(&offset()).is_some();
    exact(&mut a, |a| key(a, "Shift+F"))?;
    assert!(has(&a) && !curve(&a, FIRST, &offset()).is_empty());
    a.strand_give(Place::new(FIRST, VOLUME));
    exact(&mut a, |a| key(a, "F"))?;
    assert!(!has(&a) && curve(&a, FIRST, &offset()).is_empty());
    // One undo brings the curve back together with its lane, and one more
    // leaves neither of them.
    key(&mut a, "Ctrl+Z")?;
    assert!(has(&a) && !curve(&a, FIRST, &offset()).is_empty());
    key(&mut a, "Ctrl+Z")?;
    assert!(!has(&a) && curve(&a, FIRST, &offset()).is_empty());
    Ok(())
}
