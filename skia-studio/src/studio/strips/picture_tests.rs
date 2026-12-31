// SPDX-License-Identifier: GPL-3.0-or-later
//! Pictures of devices on the strips, and devices that go to other strips.
use super::super::{shell_tests::*, *};
use super::{pictures::Pic, tests::bytes, View};
use crate::{
    audio::{
        automation::{self as auto, Owner, Param, Point, Shape},
        sound::{Kind, Module},
    },
    session::rig::Way,
    studio::mixer::{Part, Slot, Spot},
};
use layout::Kind as Layout;

fn module(kind: Kind, id: u16) -> Module {
    let mut m = Module::new(kind);
    m.id = id;
    m
}
/// Three tracks and a bus. The first track has a filter and a compressor, the
/// second a limiter.
pub fn mixing() -> Result<Studio> {
    let mut a = wide(3)?;
    for t in &mut a.now.session.tracks {
        t.lane.chain.clear();
        t.lane.sound.enabled = true;
    }
    a.now.session.tracks[0].lane.sound.modules =
        vec![module(Kind::Lowpass, 1), module(Kind::CompPlus, 2)];
    a.now.session.tracks[1].lane.sound.modules = vec![module(Kind::Limiter, 1)];
    a.now.session.routing.buses.push(audio::routing::Bus {
        id: 7,
        name: "Room".into(),
        ..Default::default()
    });
    a.rebuild()?;
    a.layout_show(Layout::Mix)?;
    a.undo.clear();
    a.arrange.focus = false;
    see(&mut a);
    a.tick()?;
    see(&mut a);
    Ok(a)
}
fn kinds(a: &Studio, track: usize) -> Vec<Kind> {
    let all = &a.now.session.tracks[track].lane.sound.modules;
    all.iter().map(|m| m.kind).collect()
}
fn knob(id: u16, k: Kind) -> Param {
    Param::Module {
        module: id,
        kind: k,
        param: 0,
    }
}

#[test]
fn pictures_are_on_the_strips_of_the_window_that_wants_them() -> Result<()> {
    let mut a = mixing()?;
    let plain = bytes(&a);
    let low = find(&a, Strip(Part::Insert(0, 0))).h;
    keys(&mut a, "I")?;
    for _ in 0..2 {
        see(&mut a);
        a.tick()?;
    }
    let strip = &a.mixer.strips[0];
    let pics: Vec<Option<Pic>> = strip.inserts.iter().map(|i| i.pic).collect();
    let way = Way::default();
    assert_eq!(pics, [Some(Pic::Module(way, 1)), Some(Pic::Module(way, 2))]);
    let high = find(&a, Strip(Part::Insert(0, 0))).h;
    assert!(high > low * 2.5, "{low} {high}");
    // Only what is in view is listened to.
    assert_eq!(a.mixer.own.looks.len(), 3);
    // Below its name a picture opens the device as well.
    let h = find(&a, Strip(Part::Insert(0, 1)));
    a.press(h.x + h.w / 2., h.y + h.h - 6.)?;
    a.release()?;
    let open = a.sound_at().1.map(|m| m.kind);
    assert_eq!(
        (a.now.track, a.device_open(), open),
        (0, true, Some(Kind::CompPlus))
    );
    a.layout_show(Layout::Mix)?;
    see(&mut a);
    // Tall meters have no room for them.
    keys(&mut a, "L")?;
    assert!(!a.layout.strips.pictures && a.layout.strips.tall);
    click(&mut a, Strip(Part::View(View::Menu)))?;
    click(&mut a, Strip(Part::View(View::Pictures)))?;
    assert!(a.layout.strips.pictures && !a.layout.strips.tall);
    assert!(bytes(&a) == plain && steps(&a) == 0, "to look is no edit");
    Ok(())
}

/// To another strip by the pointer: one step, and the curves go along.
#[test]
fn a_device_goes_to_another_strip_with_its_curves() -> Result<()> {
    let mut a = mixing()?;
    let line = vec![
        Point::new(0, 0.2, Shape::Linear),
        Point::new(96_000, 0.7, Shape::Linear),
    ];
    let s = &mut a.now.session;
    auto::store(s, Owner::Track(0), &knob(1, Kind::Lowpass), line.clone())?;
    a.rebuild()?;
    see(&mut a);
    let before = bytes(&a);
    let from = middle(find(&a, Strip(Part::Insert(0, 0))));
    let to = middle(find(&a, Strip(Part::Insert(1, 0))));
    a.press(from.0, from.1)?;
    a.motion(to.0, to.1);
    see(&mut a);
    assert_eq!(
        (a.mixer.carried(), a.mixer.borne()),
        (None, Some((0, 0, 1, 0)))
    );
    a.release()?;
    assert_eq!(kinds(&a, 0), [Kind::CompPlus]);
    assert_eq!(kinds(&a, 1), [Kind::Lowpass, Kind::Limiter]);
    let new = a.now.session.tracks[1].lane.sound.modules[0].id;
    let curve =
        |a: &Studio, i, id| auto::points(&a.now.session, Owner::Track(i), &knob(id, Kind::Lowpass));
    assert_eq!(curve(&a, 1, new), Some(line));
    assert!(curve(&a, 0, 1).is_none_or(|p| p.is_empty()));
    assert_eq!((a.mixer.at, a.mixer.spot), (1, Spot::Insert(0)));
    assert_eq!(steps(&a), 1);
    key(&mut a, "Ctrl+Z")?;
    assert!(bytes(&a) == before);
    Ok(())
}

/// By keys to each side, past what has no place for it, and to a bus and back.
#[test]
fn keys_take_a_device_from_strip_to_strip() -> Result<()> {
    let mut a = mixing()?;
    a.mixer_select(0)?;
    a.mixer.spot = Spot::Insert(0);
    key(&mut a, "Alt+Right")?;
    assert_eq!(kinds(&a, 1), [Kind::Limiter, Kind::Lowpass]);
    assert_eq!((a.mixer.at, a.mixer.spot), (1, Spot::Insert(1)));
    keys(&mut a, "Alt+Right Alt+Right")?;
    let on_bus = |a: &Studio| {
        let all = &a.now.session.routing.buses[0].effects.modules;
        all.iter().map(|m| m.kind).collect::<Vec<_>>()
    };
    assert_eq!((kinds(&a, 2), on_bus(&a)), (vec![], vec![Kind::Lowpass]));
    assert_eq!(steps(&a), 3);
    // The master has no place, and there is nothing beyond.
    let n = steps(&a);
    assert!(key(&mut a, "Alt+Right").is_err());
    key(&mut a, "Alt+Left")?;
    assert_eq!((kinds(&a, 2), on_bus(&a)), (vec![Kind::Lowpass], vec![]));
    assert_eq!(steps(&a), n + 1);
    // Without a device there is a reason.
    a.mixer.spot = Spot::Volume;
    assert!(a.insert_refusal().is_some());
    Ok(())
}

/// The old devices of a track have their place there alone.
#[test]
fn what_cannot_go_elsewhere_says_so() -> Result<()> {
    let mut a = mixing()?;
    a.now.session.tracks[0].lane.chain = vec![Device::new(Fx::Filter)];
    see(&mut a);
    a.mixer_refresh();
    let slot = a.mixer.strips[0].inserts.last().map(|i| i.slot);
    assert_eq!(slot, Some(Slot::Device(0)));
    a.mixer_select(0)?;
    a.mixer.spot = Spot::Insert(2);
    let before = bytes(&a);
    assert!(a.insert_aside(1).is_err());
    assert!(bytes(&a) == before && steps(&a) == 0);
    Ok(())
}
