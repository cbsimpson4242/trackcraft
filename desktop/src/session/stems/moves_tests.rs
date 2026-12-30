// SPDX-License-Identifier: GPL-3.0-or-later
//! What becomes of the automation, the loops and the links of what is split.
use super::{
    place::What,
    place_tests::{names, near, plain, run, run_with},
    *,
};
use crate::{
    audio::{
        automation::{self as auto, Owner, Param, Point, Shape},
        modular::{self, Cable, Node},
        modulation::{self, Home, Kind as Mover, Modulator},
        sound::{Kind, Module},
        tests::render,
    },
    session::{clips::Looping, lanes::Row as Strand, stemtypes::Type, Session},
};
use anyhow::{Context, Result};

const SOURCE: Owner = Owner::Track(0);

fn line(a: f32, b: f32) -> Vec<Point> {
    vec![
        Point::new(1_000, a, Shape::Linear),
        Point::new(20_000, b, Shape::Linear),
    ]
}
/// One clip, whose track has a gain among its devices.
fn boosted() -> Result<(Session, Param)> {
    let mut s = plain()?;
    let p = &mut s.tracks[0].lane.sound;
    p.enabled = true;
    p.insert(None, Module::new(Kind::Gain))?;
    let module = p.modules[0].id;
    let gain = Param::Module {
        module,
        kind: Kind::Gain,
        param: 0,
    };
    assert!(auto::list(&s, SOURCE).contains(&gain));
    Ok((s, gain))
}
fn again(s: &Session) -> Result<Session> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("a.tcs");
    s.save(&path, false)?;
    Session::open(&path)
}

#[test]
fn lanes_and_curves_that_are_off_stay_as_they_were() -> Result<()> {
    let (mut old, gain) = boosted()?;
    for (p, points) in [
        (Param::Volume, line(0.5, 0.2)),
        (Param::Balance, line(0., 1.)),
        (Param::Gain, line(0.7, 0.1)),
        (Param::Pan, line(0.1, 0.8)),
        (gain.clone(), line(0.5, 0.6)),
    ] {
        auto::store(&mut old, SOURCE, &p, points)?;
    }
    old.with_shelf(SOURCE, |f| {
        f.off = vec![Param::Balance, Param::Gain];
        f.rows = [Param::Volume, Param::Gain, gain.clone()]
            .map(Strand::new)
            .into();
        f.rows[0].height = 100;
        f.cover = Some(Param::Balance);
    });
    let what = || What::Clips(vec![(0, 0)]);
    let new = run(&old, what())?;
    near(&render(&new)?, &render(&old)?, 2e-6);
    // Off means off: with these curves on, it is another sound.
    let mut on = new.clone();
    let bus = Owner::Bus(new.folders[0].bus);
    on.with_shelf(bus, |f| f.off.clear());
    assert!(render(&on)? != render(&new)?);
    // What the folder does has its lanes there, and the rest is below them.
    let f = new.shelf(bus);
    let rows = |f: &crate::session::lanes::Shelf| {
        let all = f.rows.iter().map(|r| r.param.clone());
        all.collect::<Vec<_>>()
    };
    assert_eq!(rows(f), [Param::Volume, gain, Param::Balance]);
    assert_eq!((f.rows[0].height, &f.off[..]), (100, &[Param::Balance][..]));
    for t in 1..5 {
        let f = new.shelf(Owner::Track(t));
        assert_eq!((rows(f), &f.off[..]), (vec![Param::Gain], &[Param::Gain][..]));
        assert!(f.shown().is_empty());
        assert_eq!(new.drawn(Owner::Track(t)), [Param::Gain, Param::Pan]);
    }
    // The source keeps all of it.
    assert_eq!(new.shelf(SOURCE), old.shelf(SOURCE));
    let back = again(&new)?;
    assert!(render(&back)? == render(&new)? && back.shelf(bus) == new.shelf(bus));

    // None of them is listened to.
    old.with_shelf(SOURCE, |f| f.deaf = true);
    let new = run(&old, what())?;
    near(&render(&new)?, &render(&old)?, 2e-6);

    // The same where each of the tracks gets all of it.
    old.tracks[0].lane.send = 0.3;
    let new = run(&old, what())?;
    near(&render(&new)?, &render(&old)?, 1e-5);
    old.with_shelf(SOURCE, |f| f.deaf = false);
    let new = run(&old, what())?;
    near(&render(&new)?, &render(&old)?, 1e-5);
    assert_eq!(new.shelf(Owner::Track(1)).rows.len(), 3);
    assert!(new.shelf(Owner::Track(1)).cover.is_some());
    Ok(())
}
#[test]
fn curves_of_a_clip_reach_what_they_moved() -> Result<()> {
    let (mut old, gain) = boosted()?;
    let clip = Owner::Clip(0, 0);
    auto::store(&mut old, clip, &Param::Gain, line(0.6, 0.2))?;
    let what = || What::Clips(vec![(0, 0)]);
    let new = run(&old, what())?;
    near(&render(&new)?, &render(&old)?, 2e-6);
    // Its own level stays on the clip, and the folder does the rest.
    assert!(!new.routing.bus(new.folders[0].bus).unwrap().effects.is_empty());
    assert!(new.tracks[1..5].iter().all(|t| t.lane.clips[0].curves.len() == 1));
    // A device that the clip moves has to be on the track of the clip.
    auto::store(&mut old, clip, &gain, line(0.4, 0.55))?;
    auto::store(&mut old, SOURCE, &gain, line(0.5, 0.5))?;
    auto::store(&mut old, SOURCE, &Param::Volume, line(0.5, 0.3))?;
    let new = run(&old, what())?;
    near(&render(&new)?, &render(&old)?, 1e-5);
    let mut flat = old.clone();
    flat.tracks[0].lane.clips[0].curves.pop();
    assert!(render(&flat)? != render(&old)?);
    for t in 1..5 {
        assert!(auto::points(&new, Owner::Clip(t, 0), &gain).is_some());
        assert!(!new.tracks[t].lane.sound.is_empty());
    }
    let dir = tempfile::tempdir()?;
    new.save(&dir.path().join("a.tcs"), false)?;
    assert!(render(&Session::open(&dir.path().join("a.tcs"))?)? == render(&new)?);
    Ok(())
}
#[test]
fn stems_take_their_curves_along_when_they_are_moved() -> Result<()> {
    let mut old = plain()?;
    auto::store(&mut old, SOURCE, &Param::Gain, line(0.7, 0.1))?;
    old.strands.follow = true;
    let mut new = run(&old, What::Clips(vec![(0, 0)]))?;
    assert!(new.strands.follow);
    let by = 9_001;
    old.move_clips_along(&[(0, 0)], by, Some, false)?;
    let clips: Vec<_> = (1..5).map(|t| (t, 0)).collect();
    new.move_clips_along(&clips, by, Some, false)?;
    near(&render(&new)?, &render(&old)?, 2e-6);
    assert_eq!(new.tracks[1].lane.automation, old.tracks[0].lane.automation);
    Ok(())
}
/// A phase that is pushed around its ends plays the track louder and softer.
#[test]
fn a_route_around_the_ends_comes_along() -> Result<()> {
    let mut old = plain()?;
    let mut p = modular::Patch {
        enabled: true,
        ..Default::default()
    };
    for kind in [
        modular::Kind::Input,
        modular::Kind::SharedPhase,
        modular::Kind::Vca,
        modular::Kind::Output,
    ] {
        p.add(Node::new(kind))?;
    }
    for (from, to, input) in [(0, 2, 0), (1, 2, 1), (2, 3, 0)] {
        p.connect(Cable {
            from,
            output: 0,
            to,
            input,
            amount: 1.,
        })?;
    }
    old.tracks[0].lane.modular = p;
    let offset = Param::Node {
        node: 1,
        kind: modular::Kind::SharedPhase,
        param: 2,
    };
    auto::store(&mut old, SOURCE, &offset, line(0.6, 0.9))?;
    let all = &mut old.tracks[0].lane.modulation;
    let id = all.add(Modulator::new(Mover::Lfo, Home::Track))?;
    modulation::assign(&mut old, SOURCE, id, 0, &offset, 0.8)?;
    let turn = |s: &mut Session, on: bool| -> Result<()> {
        let all = &mut s.tracks[0].lane.modulation;
        let m = all.get_mut(id).context("no modulator")?;
        m.routes.iter_mut().for_each(|r| r.around = on);
        Ok(())
    };
    turn(&mut old, true)?;
    old.check_whole()?;
    let new = run(&old, What::Clips(vec![(0, 0)]))?;
    near(&render(&new)?, &render(&old)?, 1e-5);
    for t in &new.tracks[1..5] {
        assert!(t.lane.modulation.list[0].routes[0].around);
        assert_eq!(t.lane.curves.len(), 1);
    }
    // It is heard that it goes around.
    let mut stops = old.clone();
    turn(&mut stops, false)?;
    let far = render(&stops)?.iter().zip(&render(&old)?).any(|(a, b)| (a - b).abs() > 0.01);
    assert!(far);
    Ok(())
}
#[test]
fn loops_and_links_come_along() -> Result<()> {
    let mut old = plain()?;
    let c = &mut old.tracks[0].lane.clips[0];
    (c.offset, c.len) = (3_000, 9_000);
    old.loop_clips(&[(0, 0)], Looping::Shown)?;
    old.tracks[0].lane.clips[0].len = 21_500;
    let twin = old.duplicate_clips(&[(0, 0)], true)?;
    assert_eq!(twin, [(0, 1)]);
    let clips = &old.tracks[0].lane.clips;
    assert!(clips[0].loops() && clips[0].linked_to(&clips[1]));
    let new = run(&old, What::Clips(vec![(0, 0), (0, 1)]))?;
    near(&render(&new)?, &render(&old)?, 2e-6);
    let new = again(&new)?;
    near(&render(&new)?, &render(&old)?, 2e-6);
    for t in &new.tracks[1..5] {
        let own = &t.lane.clips;
        assert_eq!(own.len(), 2);
        for (a, b) in own.iter().zip(&old.tracks[0].lane.clips) {
            assert_eq!((a.start, a.offset, a.len), (b.start, b.offset, b.len));
            assert!(a.loops() && a.linked());
        }
        assert!(own[0].linked_to(&own[1]));
        // Only as much audio as the loop needs, with room at its ends.
        assert!(t.media.frames <= 24_000);
    }
    // One of them alone is linked to nothing.
    let new = run(&old, What::Clips(vec![(0, 1)]))?;
    near(&render(&new)?, &render(&old)?, 2e-6);
    assert!(new.tracks[1..5]
        .iter()
        .all(|t| t.lane.clips[0].loops() && !t.lane.clips[0].linked()));
    let own = &new.tracks[0].lane.clips;
    assert!(own[0].linked_to(&own[1]) && own[1].silent && !own[0].silent);
    // A stretch of time that ends inside of rounds of both of them.
    let new = run(&old, What::Range(vec![0], (13_000, 30_000)))?;
    near(&render(&new)?, &render(&old)?, 2e-6);
    near(&render(&again(&new)?)?, &render(&old)?, 2e-6);
    let own = &new.tracks[1].lane.clips;
    assert!(own.len() == 2 && own.iter().all(|c| c.loops()) && own[0].linked_to(&own[1]));
    // And with a curve of its own, which repeats with it.
    auto::store(&mut old, Owner::Clip(0, 0), &Param::Gain, line(0.6, 0.2))?;
    let new = run(&old, What::Clips(vec![(0, 0), (0, 1)]))?;
    near(&render(&new)?, &render(&old)?, 2e-6);
    Ok(())
}
#[test]
fn each_stem_has_its_type_and_the_trim_of_that() -> Result<()> {
    let old = plain()?;
    use Type::*;
    for (ways, want) in [
        (Ways::Two, vec![Drums, Other]),
        (Ways::Four, vec![Drums, Bass, Voice, Other]),
        (Ways::Five, vec![Drums, Bass, Voice, Harmony, Other]),
    ] {
        let order = place::Order {
            what: What::Clips(vec![(0, 0)]),
            ways,
            quality: Quality::Fast,
        };
        let new = run_with(&old, order, None)?;
        let types = new.types();
        let own = types.tracks[1..=want.len()].iter().flatten().cloned();
        assert_eq!(own.collect::<Vec<_>>(), want, "{}", names(&new));
        assert_eq!(new.folders[0].stem, None);
        near(&render(&new)?, &render(&old)?, 2e-6);
        // The trim of a type moves that stem and nothing else.
        for (k, of) in want.iter().enumerate() {
            let mut a = new.clone();
            *a.routing.master.trims.gain_mut(of) = 0.5;
            let mut b = new.clone();
            b.tracks[1 + k].lane.volume *= 0.5;
            near(&render(&a)?, &render(&b)?, 1e-6);
        }
    }
    Ok(())
}
/// Pages of remote controls go where the settings go that they turn: to the
/// folder, or to each of the tracks in it.
#[test]
fn pages_of_remote_controls_come_along() -> Result<()> {
    use crate::session::control::{Page, Slot, Strip};
    let (mut old, gain) = boosted()?;
    let page = |name: &str, all: &[&Param]| {
        let mut p = Page {
            name: name.into(),
            ..Page::default()
        };
        for (slot, param) in p.slots.iter_mut().zip(all) {
            *slot = Some(Slot::new((*param).clone()));
        }
        p
    };
    let desk = page("Desk", &[&gain, &Param::Volume]);
    let shape = page("Shape", &[&Param::Gain]);
    old.tracks[0].lane.strands.remotes.0 = vec![desk.clone(), shape.clone()];
    let new = again(&run(&old, What::Clips(vec![(0, 0)]))?)?;
    assert_eq!(new.strip_pages(Strip::Track(0)), [desk.clone(), shape.clone()]);
    let folder = Strip::Folder(new.folders[0].id);
    assert_eq!(new.strip_pages(folder), std::slice::from_ref(&desk));
    let bus = Owner::Bus(new.folders[0].bus);
    let slot = desk.slots[0].as_ref().unwrap();
    assert_eq!(new.slot_owner(folder, slot), Some(bus));
    assert!(auto::info(&new, bus, &gain).is_some());
    for i in 1..5 {
        assert_eq!(new.strip_pages(Strip::Track(i)), std::slice::from_ref(&shape));
    }
    // Without a folder that takes them over, each track has all of them.
    old.tracks[0].lane.send = 0.3;
    let new = run(&old, What::Clips(vec![(0, 0)]))?;
    assert!(new.folders[0].remotes.is_empty());
    for i in 1..5 {
        assert_eq!(new.strip_pages(Strip::Track(i)).len(), 2);
    }
    Ok(())
}
