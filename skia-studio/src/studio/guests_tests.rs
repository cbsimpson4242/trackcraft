// SPDX-License-Identifier: GPL-3.0-or-later
//! What plug-ins offer besides their sound, worked like a user does.
use super::*;
use crate::{
    audio::{
        plugins::{
            guest_tests::{guest, guest_vst3},
            tests::setup,
        },
        simulated::Output as Speakers,
    },
    session::hosted as seats,
    studio::hosted::tests::{click, draw, param, play, press, project, uid, until, value},
};

/// A project with these guests on its first track, which plays notes if one of
/// them is an instrument.
fn with(all: &[Plugin]) -> Result<Studio> {
    let mut a = project(&[])?;
    if all.iter().any(Plugin::instrument) {
        let notes = vec![(4, 40, 100)];
        a.now.session.tracks[0] = session::synth(120, notes, session::Voice::Sine, 0)?;
    }
    for p in all {
        seats::insert(&mut a.now.session, Owner::Track(0), p.clone(), None)?;
    }
    a.now.session.settle_plugins();
    a.open_plugins()?;
    a.refresh_tools(900.);
    Ok(a)
}
fn offers(a: &Studio, spot: usize) -> bool {
    let i = live::find(uid(a, spot)).filter(|i| i.status() == Status::Running);
    i.is_some_and(|i| i.offers() != Default::default())
}
fn page(a: &mut Studio, name: &str) -> Result<()> {
    while value(a, "Page") != name {
        click(a, "Page", 1)?;
    }
    Ok(())
}
/// Plays with everything loaded.
fn started(all: &[Plugin]) -> Result<(Studio, Speakers)> {
    let mut a = with(all)?;
    let mut out = play(&mut a)?;
    for k in 0..all.len() {
        until(&mut a, &mut Some(&mut out), "offers", |a| offers(a, k))?;
    }
    a.refresh_tools(900.);
    Ok((a, out))
}
/// The rows of the list that is open.
fn rows(a: &Studio) -> Vec<String> {
    let p = a.desk.palette.as_ref().expect("no list is open");
    p.rows
        .iter()
        .map(|e| format!("{}: {}", e.category, e.name))
        .collect()
}
fn said(a: &Studio, spot: usize) -> Vec<String> {
    let i = live::find(uid(a, spot)).expect("not running");
    i.sayings().into_iter().map(|s| s.1).collect()
}

#[test]
fn an_instrument_shows_its_ports_keys_and_messages() -> Result<()> {
    let _dir = setup();
    let (mut a, mut out) = started(&[guest("kit")])?;
    page(&mut a, "Ports")?;
    assert_eq!(value(&a, "Channels"), "No choice");
    assert_eq!(value(&a, "Inputs"), "None");
    assert_eq!(value(&a, "Outputs"), "Main, 2 channels");
    assert_eq!(value(&a, "Numbers"), "32 bits");
    assert_eq!(value(&a, "Voices"), "8 of 64");
    assert_eq!(
        value(&a, "Kinds of notes"),
        "Notes with expression, MIDI, MIDI with MPE"
    );
    click(&mut a, "Key names", 1)?;
    assert!(a.status.contains("Snare"), "{}", a.status);
    click(&mut a, "Voices", 1)?;
    assert!(
        a.status.starts_with("8 voices now, 64 at most"),
        "{}",
        a.status
    );
    // Its names are those of the pads and of the keys in the roll.
    let name = |a: &Studio, key| crate::workspace::hit_name(&a.now.session.tracks[0], key);
    assert_eq!(name(&a, 36).as_deref(), Some("Drum"));
    assert_eq!(name(&a, 38).as_deref(), Some("Snare"));
    assert_eq!(name(&a, 41), None);
    let i = live::find(uid(&a, 0)).context("not running")?;
    i.set(1002, 1.);
    until(&mut a, &mut Some(&mut out), "another name", |a| {
        name(a, 36).as_deref() == Some("Big drum")
    })?;

    // An exclusive message is typed, sent and answered.
    page(&mut a, "Messages")?;
    assert_eq!(
        (value(&a, "Received"), value(&a, "Lost")),
        ("0".into(), "0".into())
    );
    let at = a.panel.tools.iter().position(|t| t.label == "Send");
    a.panel.focus = at;
    press(&mut a, "Enter")?;
    assert!(a.library_typing());
    draw(&mut a, 1160., 740.)?;
    for c in "f0 01 0".chars() {
        a.library_text(&c.to_string())?;
    }
    assert!(a.library_text("\n").is_err(), "half a byte");
    assert!(a.library_typing());
    for c in "2 f7\n".chars() {
        a.library_text(&c.to_string())?;
    }
    assert!(!a.library_typing() && a.hosted_open(), "back where it was");
    a.refresh_tools(900.);
    assert_eq!(a.status, "4 bytes sent to Kit");
    until(&mut a, &mut Some(&mut out), "the answer", |a| {
        value(a, "Received") == "1"
    })?;
    assert_eq!(value(&a, "Send"), "4 bytes sent");
    click(&mut a, "Received", 1)?;
    assert_eq!(a.status, "The last of 1: F0 02 03 F7");
    // One from a keyboard goes to the same place.
    a.guest_played(vec![vec![0xf0, 5, 0xf7]]);
    until(&mut a, &mut Some(&mut out), "another answer", |a| {
        value(a, "Received") == "2"
    })?;
    a.guest_played(vec![vec![5; 3]]);
    until(&mut a, &mut Some(&mut out), "a loss", |a| {
        value(a, "Lost") == "1"
    })?;
    Ok(())
}

#[test]
fn a_message_is_typed_in_any_usual_way() -> Result<()> {
    let whole = vec![0xf0, 0x7e, 0x7f, 6, 1, 0xf7];
    for text in [
        "F0 7E 7F 06 01 F7",
        "7e7f0601",
        " f0,7e,7f,06,01 ",
        "7E 7F 0601 F7",
    ] {
        assert_eq!(message_of(text)?, whole, "{text}");
    }
    let long = "01".repeat(long::LONGEST - 2);
    assert_eq!(message_of(&long)?.len(), long::LONGEST);
    for text in [
        "",
        "F0 F7",
        "7",
        "7G",
        "80",
        "F0 90 F7",
        "é1",
        &format!("{long}01"),
    ] {
        assert!(message_of(text).is_err(), "{text:.20}");
    }
    Ok(())
}

#[test]
fn knobs_have_pages_marks_and_menus() -> Result<()> {
    let _dir = setup();
    let mut a = with(&[guest("knobs")])?;
    let seat = a.now.session.seats()[0].0;
    let p = a.now.session.seats()[0].2.clone();
    let two = address(seat, &p, 1001);
    // Without the plug-in's own pages they follow from its parameters.
    let points = vec![auto::Point::new(0, 0.5, auto::Shape::Hold)];
    auto::store(&mut a.now.session, seat.owner, &two, points)?;
    let mut out = play(&mut a)?;
    until(&mut a, &mut Some(&mut out), "offers", |a| offers(a, 0))?;
    until(&mut a, &mut Some(&mut out), "marks", |a| {
        said(a, 0).iter().any(|s| s.starts_with("automation"))
    })?;
    let color = |v: &[String]| v[0].split(',').nth(1).unwrap().replacen("255 ", "", 1);
    let words = said(&a, 0);
    let c = color(&words);
    assert!(words[0].starts_with(&format!("track {}, ", a.now.session.tracks[0].lane.name)));
    assert!(
        words.contains(&format!("automation 1001 2 255{c}")),
        "{words:?}"
    );
    // A controller for another one.
    let three = address(seat, &p, 1002);
    a.midi_map_for_test(20, &three);
    until(&mut a, &mut Some(&mut out), "a mapping", |a| {
        said(a, 0)
            .iter()
            .any(|s| s.starts_with("mapping 1002 1") && s.contains("CC 20"))
    })?;

    // Its own pages are those of the device.
    let device = a.remote_devices_for_test();
    a.remote_device(device as i32)?;
    let pages: Vec<_> = a.remote_pages().into_iter().map(|p| p.name).collect();
    assert_eq!(pages, ["Sound Main", "Sound Rest"]);
    let first = a.remote(0).context("no knob")?;
    assert_eq!(
        (first.param, first.name.as_str()),
        (address(seat, &p, 1008), "Nine")
    );
    assert!(a.remote(3).is_some());
    a.remote_turn(1)?;
    assert!(a.remote(0).is_none());
    assert_eq!(
        a.remote(2).context("no knob")?.param,
        address(seat, &p, 1000)
    );

    // The menu of a parameter has entries of both sides.
    page(&mut a, "Parameters")?;
    let k = a.panel.tools.iter().position(|t| t.label == "Two");
    a.panel.focus = k;
    a.perform(commands::index("plugin.parameter-menu"))?;
    until(&mut a, &mut Some(&mut out), "a menu", |a| {
        a.desk.palette.is_some()
    })?;
    let want = [
        "Program: Show its curve",
        "Program: Clear its curve",
        "Program: Back to the saved value",
        "Program: Move it with a controller",
        "Program: Show its lane",
        "Knobs: To the top",
        "Knobs: Not now",
        "Knobs: Fine steps",
    ];
    assert_eq!(rows(&a), want);
    draw(&mut a, 1160., 740.)?;
    let e = &a.desk.palette.as_ref().unwrap().rows;
    assert!(e[6].why.is_some() && e[5].why.is_none());
    assert_eq!(e[7].about, "In More");
    // The curve goes, as a step that can be undone.
    press(&mut a, "Down")?;
    press(&mut a, "Enter")?;
    assert!(a.status.contains("is gone"), "{}", a.status);
    assert!(auto::points(&a.now.session, seat.owner, &two).is_none_or(|p| p.is_empty()));
    a.action(Action::Undo)?;
    assert_eq!(
        auto::points(&a.now.session, seat.owner, &two)
            .unwrap()
            .len(),
        1
    );
    // An entry of the plug-in moves the parameter.
    let k = a.panel.tools.iter().position(|t| t.label == "Four");
    a.panel.focus = k;
    a.touched_menu()?;
    until(&mut a, &mut Some(&mut out), "a menu", |a| {
        a.desk.palette.is_some()
    })?;
    a.overlay_text("top");
    assert_eq!(rows(&a), ["Knobs: To the top"]);
    press(&mut a, "Enter")?;
    until(&mut a, &mut Some(&mut out), "the top", |a| {
        param(a, 0, 1003) == 1.
    })?;
    // And there is one for the whole plug-in.
    page(&mut a, "Programs")?;
    click(&mut a, "Plug-in menu", 1)?;
    until(&mut a, &mut Some(&mut out), "a menu", |a| {
        a.desk.palette.is_some()
    })?;
    assert_eq!(rows(&a), ["Knobs: About"]);
    press(&mut a, "Enter")?;
    until(&mut a, &mut Some(&mut out), "a word", |a| {
        said(a, 0).contains(&"chosen 0 0 9".to_string())
    })?;
    Ok(())
}

#[test]
fn a_plugin_asks_for_things_around_its_parameters() -> Result<()> {
    let _dir = setup();
    let mut a = with(&[guest("wishes")])?;
    let seat = a.now.session.seats()[0].0;
    let p = a.now.session.seats()[0].2.clone();
    let level = address(seat, &p, 1001);
    let points = vec![auto::Point::new(0, 0.25, auto::Shape::Hold)];
    auto::store(&mut a.now.session, seat.owner, &level, points)?;
    let mut out = play(&mut a)?;
    until(&mut a, &mut Some(&mut out), "offers", |a| offers(a, 0))?;
    let i = live::find(uid(&a, 0)).context("not running")?;
    let steps = a.undo.labels().len();
    // Its curve is to go.
    i.set(1000, 3.);
    until(&mut a, &mut Some(&mut out), "no curve", |a| {
        auto::points(&a.now.session, seat.owner, &level).is_none_or(|p| p.is_empty())
    })?;
    assert_eq!(a.undo.labels().len(), steps + 1);
    // Its parameter is to be what was saved.
    a.now.session.plugin_mut(seat).unwrap().set(1001, 3.)?;
    i.set(1000, 6.);
    until(&mut a, &mut Some(&mut out), "the old value", |a| {
        param(a, 0, 1001) == 1.
    })?;
    // Its menu is to be shown.
    i.set(1000, 5.);
    until(&mut a, &mut Some(&mut out), "a menu", |a| {
        a.desk.palette.is_some()
    })?;
    assert_eq!(rows(&a).len(), 8);
    a.desk.palette = None;
    // It says something, which is kept to be read.
    i.set(1000, 7.);
    page(&mut a, "Messages")?;
    until(&mut a, &mut Some(&mut out), "words", |a| {
        value(a, "Last said") == "Hello"
    })?;
    click(&mut a, "All said", 1)?;
    assert_eq!(rows(&a)[0], "Note: Hello");
    Ok(())
}

#[test]
fn programs_and_presets_are_chosen_from_the_page() -> Result<()> {
    let _dir = setup();
    let (mut a, mut out) = started(&[guest_vst3(1)])?;
    page(&mut a, "Programs")?;
    assert_eq!(
        (value(&a, "Part"), value(&a, "Program")),
        ("Low".into(), "Bass 1".into())
    );
    click(&mut a, "Program", -1)?;
    until(&mut a, &mut Some(&mut out), "a program", |a| {
        value(a, "Program") == "Bass 3"
    })?;
    click(&mut a, "Part", 1)?;
    assert_eq!(
        (value(&a, "Part"), value(&a, "Program")),
        ("High".into(), "Lead 4".into())
    );
    assert_eq!(value(&a, "All programs"), "4");
    a.perform(commands::index("plugin.programs"))?;
    let want = ["Low: Bass 1", "Low: Bass 2", "Low: Bass 3", "High: Lead 1"];
    assert_eq!(rows(&a)[..4], want);
    a.overlay_text("lead 2");
    press(&mut a, "Enter")?;
    until(&mut a, &mut Some(&mut out), "a lead", |a| {
        value(a, "Program") == "Lead 2"
    })?;
    // The project has it, as one step.
    until(&mut a, &mut Some(&mut out), "a step", |a| {
        a.hosted.held.is_empty() && !a.hosted.active() && !a.undo.is_empty()
    })?;
    // The names of its keys belong to the program of the first part.
    let name = crate::workspace::hit_name(&a.now.session.tracks[0], 36);
    assert_eq!(name.as_deref(), Some("Thump 3"));

    // Presets, without the editor.
    let plugin = crate::audio::plugins::studio_tests::studio("presets");
    let mut a = with(&[plugin])?;
    until(&mut a, &mut None, "offers", |a| {
        live::find(uid(a, 0)).is_some_and(|i| i.status() == Status::Running)
    })?;
    page(&mut a, "Programs")?;
    assert_eq!(value(&a, "All presets"), "Look");
    click(&mut a, "All presets", 1)?;
    until(&mut a, &mut None, "a list", |a| a.desk.palette.is_some())?;
    assert_eq!(rows(&a), ["Preset: Soft", "Preset: Loud"]);
    press(&mut a, "Down")?;
    press(&mut a, "Enter")?;
    until(&mut a, &mut None, "it", |a| param(a, 0, 1000) == 3.)?;
    a.perform(commands::index("plugin.presets"))?;
    assert_eq!(
        a.desk.palette.as_ref().unwrap().rows[1].about,
        "It was loaded last"
    );
    Ok(())
}

#[test]
fn channels_are_chosen_and_a_tail_follows() -> Result<()> {
    let _dir = setup();
    let (mut a, mut out) = started(&[guest("shapes"), guest("rings")])?;
    let layout = |a: &Studio| a.now.session.seats()[0].2.layout;
    page(&mut a, "Ports")?;
    assert_eq!(value(&a, "Channels"), "Two channels, one of 2");
    assert_eq!(value(&a, "Inputs"), "2, 1 in use");
    click(&mut a, "Channels", 1)?;
    assert_eq!(layout(&a), Some(71));
    until(&mut a, &mut Some(&mut out), "one channel", |a| {
        value(a, "Channels") == "One channel, one of 2"
    })?;
    click(&mut a, "Inputs", 1)?;
    assert_eq!(a.status, "Shapes   •   Main (1), Key (2, not in use)");
    // Undo takes the running one along.
    a.action(Action::Undo)?;
    assert_eq!(layout(&a), None);
    until(&mut a, &mut Some(&mut out), "two channels", |a| {
        value(a, "Channels") == "Two channels, one of 2"
    })?;
    // The song ends when the last tail does.
    click(&mut a, "Device", 1)?;
    assert_eq!(value(&a, "Rings on for"), "0.1 s");
    live::find(uid(&a, 1))
        .context("not running")?
        .set(1000, 72_000.);
    let tail = |a: &Studio| a.now.session.seats()[1].2.has().tail;
    until(&mut a, &mut Some(&mut out), "a longer tail", |a| {
        tail(a) == 72_000
    })?;
    a.refresh_tools(900.);
    assert_eq!(value(&a, "Rings on for"), "1.5 s");
    Ok(())
}

/// A plug-in with a switch of its own bypasses itself and is as late as ever.
/// One without is switched off, and nothing waits for it any longer.
#[test]
fn bypass_is_left_to_a_plugin_that_can_do_it() -> Result<()> {
    let _dir = setup();
    let (mut a, mut out) = started(&[guest_vst3(3), guest("purpose")])?;
    let lag = |a: &Studio, k: usize| a.now.session.seats()[k].2.latency();
    let on = |a: &Studio, k: usize| a.now.session.seats()[k].1;
    // It asks for the time that it needs from now on.
    a.hosted.uid = uid(&a, 0);
    page(&mut a, "Parameters")?;
    let step = |a: &mut Studio| {
        a.midi.roll.mods.ctrl = false;
        click(a, "Delay", 1)
    };
    step(&mut a)?;
    let mut o = Some(&mut out);
    until(&mut a, &mut o, "a later sound", |a| param(a, 0, 4) > 0.)?;
    page(&mut a, "Hosting")?;
    assert_eq!(value(&a, "Bypass"), "Off");
    let was = lag(&a, 0);
    click(&mut a, "Bypass", 1)?;
    a.refresh_tools(900.);
    assert_eq!(value(&a, "Bypass"), "On, by itself");
    assert_eq!((param(&a, 0, 3), on(&a, 0), lag(&a, 0)), (1., true, was));
    assert!(a.status.contains("keeps its latency"), "{}", a.status);
    let i = live::find(uid(&a, 0)).context("not running")?;
    until(&mut a, &mut Some(&mut out), "its own switch", |_| {
        i.offered(|_| ());
        i.status() == Status::Running
    })?;
    a.perform(commands::index("plugin.bypass"))?;
    assert_eq!((param(&a, 0, 3), on(&a, 0)), (0., true));
    // The other one has no such switch.
    a.hosted.uid = uid(&a, 1);
    a.perform(commands::index("plugin.bypass"))?;
    a.refresh_tools(900.);
    assert_eq!((value(&a, "Bypass").as_str(), on(&a, 1)), ("On", false));
    assert!(a.status.contains("switched off"), "{}", a.status);
    a.perform(commands::index("plugin.bypass"))?;
    assert!(on(&a, 1));
    // One that is off altogether is switched on again, whatever its switch.
    let seat = a.now.session.seats()[0].0;
    a.plugin_power(seat, false)?;
    a.hosted.uid = uid(&a, 0);
    a.refresh_tools(900.);
    a.perform(commands::index("plugin.bypass"))?;
    assert!(on(&a, 0));
    a.perform(commands::index("edit.undo"))?;
    assert!(!on(&a, 0));
    Ok(())
}

/// What a VST3 plug-in does to its parameters between taking hold of one and
/// letting go is written like the turn of a control.
#[test]
fn a_pass_writes_what_a_controller_edits() -> Result<()> {
    let _dir = setup();
    let (mut a, mut out) = started(&[guest_vst3(3)])?;
    a.envelope.mode = 1;
    let seat = a.now.session.seats()[0].0;
    let knob = hosted::address(seat, a.now.session.plugin(seat).context("gone")?, 2);
    for _ in 0..20 {
        out.play(512, Instant::now());
        a.tick()?;
    }
    live::find(uid(&a, 0)).context("not running")?.set(1, 0.3);
    until(&mut a, &mut Some(&mut out), "a curve", |a| {
        let all = auto::points(&a.now.session, seat.owner, &knob);
        all.is_some_and(|p| p.iter().any(|p| (p.value - 0.75).abs() < 1e-3))
    })?;
    until(&mut a, &mut Some(&mut out), "its end", |a| {
        a.hosted.held.is_empty() && !a.envelope_writing()
    })?;
    // It was at one half before it was held, and is again behind it.
    let all = auto::points(&a.now.session, seat.owner, &knob).context("no curve")?;
    assert!((all.last().unwrap().value - 0.5).abs() < 1e-3, "{all:?}");
    Ok(())
}

/// A track of drums that a plug-in plays, seen through one of its clips: the
/// notes of the clip, and the names that the plug-in has for its keys.
#[test]
fn a_clip_in_the_roll_has_the_names_of_the_plugin() -> Result<()> {
    use crate::session::{clips::Looping, Instrument, Note, Sequence, Voice, BAR};
    let _dir = setup();
    let mut a = project(&[])?;
    let mut seq = Sequence::new(120, 1);
    seq.instrument = Instrument::Drums;
    let hit = |tick, key| Note {
        tick,
        key,
        len: 60,
        velocity: 100,
        expression: Default::default(),
        ops: Default::default(),
    };
    seq.notes = vec![hit(0, 36), hit(480, 38), hit(960, 41)];
    let s = &mut a.now.session;
    s.tracks[0] = session::sequence_track("Kit".into(), seq, Voice::Sine, 0, &[])?;
    s.use_phrases(0)?;
    s.loop_clips(&[(0, 0)], Looping::Ticks(0, BAR))?;
    let full = s.tracks[0].lane.clips[0].len;
    s.resize_clips(&[(0, 0)], false, full as i64)?;
    s.copy_clips(&[(0, 0)], 2 * full as i64, Some, true)?;
    seats::insert(s, Owner::Track(0), guest("kit"), None)?;
    s.settle_plugins();
    // The roll is there before the plug-in has told any name.
    a.tab = Tab::Notes;
    a.pick_clips(vec![(0, 1)]);
    a.arrange.focus = true;
    draw(&mut a, 1440., 900.)?;
    let mut out = play(&mut a)?;
    until(&mut a, &mut Some(&mut out), "offers", |a| offers(a, 0))?;
    a.tab = Tab::Notes;
    let named = |a: &Studio, key: u8| {
        let mut all = a.midi.roll.tools.pads.iter();
        all.find(|p| p.0 == key).map(|p| p.1.clone())
    };
    // The window hears of new names with its next step.
    let mut told = |a: &mut Studio, name: &str| -> Result<()> {
        let end = Instant::now() + std::time::Duration::from_secs(30);
        while named(a, 36).as_deref() != Some(name) {
            ensure!(Instant::now() < end, "{:?} for {name}", named(a, 36));
            out.play(512, Instant::now());
            a.tick()?;
            draw(a, 1440., 900.)?;
        }
        Ok(())
    };
    told(&mut a, "Drum")?;
    let keys: Vec<_> = a.midi.roll.notes().iter().map(|n| (n.tick, n.key)).collect();
    assert_eq!(keys, [(0, 36), (480, 38), (960, 41)]);
    assert_eq!(named(&a, 36).as_deref(), Some("Drum"));
    assert_eq!(named(&a, 38).as_deref(), Some("Snare"));
    // An edit through the linked copy is heard in every round of both.
    a.midi.roll.cursor = (1440, 38);
    a.roll_command(crate::studio::roll::Key::Insert)?;
    let s = &a.now.session;
    let heard = s.tracks[0].notes_between((0, session::MAX_FRAMES));
    let snares = heard.iter().filter(|x| x.1.note.key == 38).count();
    assert_eq!(snares, 8);
    // Another name reaches the rows as well.
    let i = live::find(uid(&a, 0)).context("not running")?;
    i.set(1002, 1.);
    told(&mut a, "Big drum")
}
