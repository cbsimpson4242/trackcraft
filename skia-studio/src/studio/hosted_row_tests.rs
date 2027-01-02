// SPDX-License-Identifier: GPL-3.0-or-later
//! Plug-ins in the row of devices: in a gap, in the place of a device, and in
//! the place of themselves in their other format.
use super::{
    hosting_tests::{known, sides},
    tests::*,
    *,
};
use crate::{
    audio::{
        plugins::{studio_tests::studio as plugin, tests::setup},
        sound::{Kind, Module},
    },
    session::preset::{rack::Which, Site},
    studio::nest::swap::Pending,
};

fn names(a: &Studio) -> Vec<String> {
    let all = &a.now.session.tracks[0].lane.sound.modules;
    all.iter().map(|m| m.title()).collect()
}
fn site() -> Site {
    (Owner::Track(0), Way::default()).into()
}

#[test]
fn plugins_go_into_a_gap_and_into_the_place_of_a_device() -> Result<()> {
    let _dir = setup();
    let mut a = project(&[])?;
    let sound = &mut a.now.session.tracks[0].lane.sound;
    sound.enabled = true;
    sound.insert(None, Module::new(Kind::Gain))?;
    sound.insert(None, Module::new(Kind::Drive))?;
    let (before, owner) = (a.now.session.tracks[0].lane.clone(), Owner::Track(0));
    let (first, last) = (before.sound.modules[0].id, before.sound.modules[1].id);
    a.action(Action::Tab(Tab::Devices))?;
    let steps = a.history().1;
    // Between the two.
    let plan = a.plan();
    let gap = plan.gaps.iter().find(|g| g.seat.left == Some(Item::Module(first)));
    a.plugin_seat(gap.context("no gap")?.seat);
    a.plugin_place(owner, plugin("wide"), false)?;
    assert_eq!(names(&a), ["Gain", "Wide", "Drive"]);
    assert_eq!(a.history().1, steps + 1);
    // In the place of the last one, with nothing to ask about.
    a.plugin_instead(site(), Which::Module(last))?;
    a.plugin_place(owner, plugin("mono"), false)?;
    assert!(a.desk.ask.is_none());
    assert_eq!(names(&a), ["Gain", "Wide", "Mono"], "{}", a.status);
    assert_eq!(a.history().1, steps + 2);
    // What plays notes does not stand in for an effect.
    a.plugin_instead(site(), Which::Module(first))?;
    let why = a.plugin_place(owner, plugin("multi"), false);
    let why = why.expect_err("refused").to_string();
    assert!(why.contains("something else"), "{why}");
    assert_eq!((names(&a).len(), a.history().1), (3, steps + 2));
    for _ in 0..2 {
        a.action(Undo)?;
    }
    assert!(a.now.session.tracks[0].lane == before);
    Ok(())
}

#[test]
fn a_plugin_in_its_other_format_goes_by_the_exchange() -> Result<()> {
    let dir = setup();
    let (there, twin) = sides(&std::fs::canonicalize(dir.path())?)?;
    let mut a = project(&["late", "sides"])?;
    a.hosted.census.list = known(&there, &twin)?.into();
    let lane = a.now.session.tracks[0].lane.clone();
    let old = lane.sound.modules[1].hosted.as_ref().context("no plug-in")?.clone();
    // As the page of the plug-in does it.
    let mut by_page = a.now.session.clone();
    let seat = by_page.seat_of(old.uid()).context("no place")?;
    let told = by_page.exchange_plugin(seat, twin.clone())?;
    let steps = a.history().1;
    let which = Which::Module(lane.sound.modules[1].id);
    a.swap_ready(Pending::hosted((site(), which), twin.clone()))?;
    assert_eq!(a.desk.ask.is_some(), !told.is_empty());
    if a.desk.ask.is_some() {
        press(&mut a, "Enter")?;
    }
    let now = &a.now.session.tracks[0].lane.sound.modules[1];
    let new = now.hosted.as_ref().context("no plug-in")?;
    assert_eq!((now.id, new.id()), (lane.sound.modules[1].id, twin.id()));
    let by_page = by_page.tracks[0].lane.sound.modules[1].hosted.as_ref();
    assert_eq!(new.params(), by_page.context("no plug-in")?.params());
    assert_eq!(a.history().1, steps + 1);
    a.action(Undo)?;
    assert!(a.now.session.tracks[0].lane == lane);
    Ok(())
}
