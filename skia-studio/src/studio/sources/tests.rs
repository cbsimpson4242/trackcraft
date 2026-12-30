// SPDX-License-Identifier: GPL-3.0-or-later
//! The list of sources and the page of listeners, worked by pointer and keys.
use super::{
    super::{
        ears_tests::studio,
        hosted::tests::{click, value},
    },
    *,
};
use crate::audio::sound::Module;

fn device(a: &Studio, track: usize) -> &Module {
    &a.now.session.tracks[track].lane.sound.modules[0]
}
fn run(a: &mut Studio, id: &str) -> Result<()> {
    let r = commands::registry();
    let at = r.list.iter().position(|c| c.id == id).unwrap();
    a.perform(at)
}
/// Find a row by typing, and use it.
fn choose(a: &mut Studio, text: &str) -> Result<()> {
    a.type_text(text)?;
    a.key(keymap::Chord::parse("Enter").unwrap(), false)?;
    a.refresh_tools(900.);
    Ok(())
}
fn row<'a>(a: &'a Studio, name: &str) -> &'a Entry {
    let rows = &a.desk.palette.as_ref().unwrap().rows;
    let found = rows.iter().find(|r| r.name == name);
    found.unwrap_or_else(|| panic!("{name} is not in the list"))
}
fn names(a: &Studio) -> Vec<&str> {
    let rows = &a.desk.palette.as_ref().unwrap().rows;
    rows.iter().map(|r| r.name.as_str()).collect()
}

#[test]
fn a_device_gets_its_source_from_a_list_with_a_search() -> Result<()> {
    let (mut a, bus) = studio()?;
    a.now.track = 1;
    a.open_device(0)?;
    a.refresh_tools(900.);
    assert_eq!(value(&a, "Key from"), "Kick");
    assert_eq!(value(&a, "Taken"), "After fader");
    click(&mut a, "Key from", 1)?;
    // It begins at what is heard now, and offers the places over there.
    let p = a.desk.palette.as_ref().unwrap();
    assert_eq!(p.scope, Scope::Sources);
    for name in [
        "Its own signal",
        "Key of the channel, which has none yet",
        "Kick, after fader",
        "Kick, before fader",
        "Kick, before devices",
        "Pad",
        "Drums",
    ] {
        assert!(names(&a).contains(&name), "{name}: {:?}", names(&a));
    }
    // Neither the track itself, nor a way round in a circle.
    assert!(!names(&a).contains(&"Bass"));
    assert_eq!(row(&a, "Drums").why, Some(RING));
    assert!(row(&a, "Pad").why.is_none());
    let depth = a.undo.len();
    choose(&mut a, "pad")?;
    let pad = a.now.session.tracks[2].lane.routing.id;
    assert!(pad > 0);
    assert_eq!(device(&a, 1).tap.map(|t| t.key), Some(Key::Track(pad)));
    assert_eq!(a.undo.len(), depth + 1);
    assert!(a.status.contains("Comp+ listens to: Pad"), "{}", a.status);
    // The same by a command, and the place over there.
    run(&mut a, "source.choose")?;
    choose(&mut a, "pad, before fader")?;
    assert!(device(&a, 1).tap.unwrap().pre);
    run(&mut a, "source.place")?;
    assert!(device(&a, 1).tap.unwrap().first);
    a.refresh_tools(900.);
    assert_eq!(value(&a, "Taken"), "Before devices");
    // Another source is taken at the same place.
    run(&mut a, "source.choose")?;
    choose(&mut a, "kick")?;
    assert!(device(&a, 1).tap.unwrap().first);
    // Its own signal, and what the channel has.
    let id = device(&a, 1).id;
    let who = Who::Device(Owner::Track(1), Way::default(), id);
    run(&mut a, "source.choose")?;
    choose(&mut a, "its own signal")?;
    assert!(!device(&a, 1).asks() && device(&a, 1).tap.is_none());
    assert_eq!(value(&a, "Key from"), "Own signal");
    a.source_ask(who)?;
    choose(&mut a, "key of the channel")?;
    assert!(device(&a, 1).asks() && device(&a, 1).tap.is_none());
    assert_eq!(value(&a, "Key from"), "Channel: nothing");
    // A right click goes on without the list, past what would be a ring.
    click(&mut a, "Key from", -1)?;
    assert_eq!(value(&a, "Key from"), "Pad");
    assert!(a.status.contains("Drums would feed back"), "{}", a.status);
    // On the bus it is the whole project again.
    a.now.session.tracks[1].lane.routing.output = routing::Output::Master;
    a.source_ask(who)?;
    choose(&mut a, "drums")?;
    assert_eq!(device(&a, 1).tap.map(|t| t.key), Some(Key::Bus(bus)));
    Ok(())
}

#[test]
fn everybody_who_listens_is_on_the_page_and_in_the_inspector() -> Result<()> {
    let (mut a, bus) = studio()?;
    a.now.track = 0;
    run(&mut a, "source.listeners")?;
    a.refresh_tools(900.);
    assert_eq!(a.status, "1 listener to this channel");
    assert_eq!(value(&a, "Show"), SHOWS[0]);
    assert_eq!(value(&a, "1 Bass: Comp+"), "Kick");
    // The inspector says the same.
    let heard = |a: &Studio| {
        let rows = a.inspector.rows.iter();
        rows.filter(|r| r.section == "Listening")
            .map(|r| (r.label.clone(), r.value.clone()))
            .collect::<Vec<_>>()
    };
    a.inspect_refresh();
    assert_eq!(heard(&a), [("Heard by".into(), "Bass: Comp+".into())]);
    a.now.track = 1;
    a.inspect_refresh();
    assert_eq!(heard(&a), [("Comp+".into(), "Kick".into())]);
    // A click goes there, and a right click takes the source away.
    a.now.track = 0;
    a.refresh_tools(900.);
    click(&mut a, "1 Bass: Comp+", 1)?;
    assert!(a.device_open() && a.now.track == 1);
    a.listeners_open(Owner::Track(1), 1)?;
    a.refresh_tools(900.);
    assert_eq!(value(&a, "Channel"), "Bass");
    let depth = a.undo.len();
    click(&mut a, "1 Comp+", -1)?;
    assert_eq!(a.undo.len(), depth + 1);
    assert_eq!(value(&a, "Lines"), "None");
    a.action(Undo)?;
    // The key of the channel is chosen here as well, and belongs to all.
    a.refresh_tools(900.);
    click(&mut a, "Key of the channel", 1)?;
    choose(&mut a, "pad")?;
    a.now.session.tracks[1].lane.sound.modules[0].tap = None;
    a.refresh_tools(900.);
    assert_eq!(value(&a, "2 Comp+"), "Pad (channel)");
    assert!(click(&mut a, "2 Comp+", -1).is_err());
    // The bus, and everything there is.
    click(&mut a, "Channel", 1)?;
    assert_eq!(value(&a, "Channel"), "Drums");
    assert_eq!(value(&a, "Lines"), "None");
    a.now.session.tracks[2].lane.routing.dynamics.key = Key::Bus(bus);
    click(&mut a, "Show", 1)?;
    assert_eq!(value(&a, "Lines"), "1 to 3 of 3");
    Ok(())
}

#[test]
fn a_key_is_heard_until_its_page_is_left_and_never_saved() -> Result<()> {
    let (mut a, _) = studio()?;
    a.now.track = 1;
    a.open_device(0)?;
    let before = a.now.id;
    run(&mut a, "source.hear")?;
    assert!(a.source_hears());
    a.refresh_tools(900.);
    assert!(value(&a, HEAR).starts_with("On"));
    click(&mut a, HEAR, 1)?;
    assert!(!a.source_hears());
    click(&mut a, HEAR, 1)?;
    a.source_tick(0.);
    assert!(a.source_hears());
    a.action(Action::Tab(Tab::Devices))?;
    a.source_tick(0.);
    assert!(!a.source_hears());
    a.open_device(0)?;
    a.source_tick(0.);
    assert!(!a.source_hears(), "it does not come back by itself");
    assert_eq!(a.now.id, before, "nothing of the project changed");
    // Without a key there is nothing to hear.
    let who = a.source_here().unwrap();
    a.change(|s, _, _| s.unkey(who))?;
    assert_eq!(a.source_hear_refusal(), Some(FIRST));
    assert!(a.source_hear().is_err());
    Ok(())
}

/// Every kind of device that can listen has its source on its page, in a place
/// that no other control needs.
#[test]
fn every_device_with_a_key_shows_its_source() -> Result<()> {
    let (mut a, _) = studio()?;
    a.now.track = 1;
    let mut count = 0;
    for kind in Kind::ALL.iter().copied().filter(|k| k.takes_key()) {
        a.now.session.tracks[1].lane.sound =
            super::super::ears_tests::with(vec![Module::new(kind)]);
        a.open_device(0)?;
        a.refresh_tools(900.);
        assert_eq!(value(&a, "Key from"), "Own signal", "{kind:?}");
        run(&mut a, "source.choose")?;
        choose(&mut a, "kick")?;
        assert_eq!(value(&a, "Key from"), "Kick", "{kind:?}");
        assert!(device(&a, 1).ear().is_some());
        count += 1;
    }
    assert!(count > 5, "{count}");
    Ok(())
}

/// A modulator hears the block before, so it may listen to its own track too.
#[test]
fn a_modulator_gets_its_source_from_the_same_list() -> Result<()> {
    use crate::audio::modulation;
    let (mut a, bus) = studio()?;
    a.now.track = 0;
    a.sway_add(modulation::Kind::Follower)?;
    a.open_modulators()?;
    a.refresh_tools(900.);
    let tap = |a: &Studio| {
        let all = &a.now.session.tracks[0].lane.modulation.list;
        let id = all.last().unwrap().id;
        let way = Default::default();
        a.now.session.ear(Who::Modulator(Owner::Track(0), way, id))
    };
    let depth = a.undo.len();
    click(&mut a, "Source", 1)?;
    choose(&mut a, "drums")?;
    assert_eq!(tap(&a).map(|t| t.key), Some(Key::Bus(bus)));
    assert_eq!((value(&a, "Source").as_str(), a.undo.len()), ("Drums", depth + 1));
    // By command as well, and nothing here would feed back.
    run(&mut a, "source.choose")?;
    choose(&mut a, "kick")?;
    let own = a.now.session.tracks[0].lane.routing.id;
    assert_eq!(tap(&a).map(|t| t.key), Some(Key::Track(own)));
    a.action(Undo)?;
    a.action(Undo)?;
    assert_eq!(tap(&a), None);
    Ok(())
}
