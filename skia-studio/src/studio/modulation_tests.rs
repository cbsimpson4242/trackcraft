// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::{
    audio::sound::{Kind as Device_, Module},
    studio::{
        keymap::Chord,
        shell_tests::{click, drag, find, keys, look, middle, see, SIZES},
    },
};
use std::time::{Duration, Instant};

fn app() -> Result<Studio> {
    let mut a = Studio::new(None)?;
    let p = &mut a.now.session.tracks[0].lane.sound;
    p.enabled = true;
    p.insert(None, Module::new(Device_::Compressor))?;
    a.open_device(0)?;
    a.refresh_tools(740.);
    a.tick()?;
    Ok(a)
}
fn press(a: &mut Studio, key: &str) -> Result<()> {
    a.key(Chord::parse(key).unwrap(), false)?;
    a.refresh_tools(740.);
    a.sway_tick();
    Ok(())
}
fn at(a: &Studio, group: &str, label: &str) -> usize {
    let mut all = a.panel.tools.iter();
    let found = all.position(|t| t.group == group && t.label == label);
    found.unwrap_or_else(|| panic!("no {group} {label}"))
}
fn turn(a: &mut Studio, group: &str, label: &str, d: i32) -> Result<()> {
    let i = at(a, group, label);
    a.adjust(i, d)?;
    a.refresh_tools(740.);
    Ok(())
}
fn value<'a>(a: &'a Studio, group: &str, label: &str) -> &'a str {
    &a.panel.tools[at(a, group, label)].value
}
fn list(a: &Studio) -> &[Modulator] {
    &a.now.session.tracks[0].lane.modulation.list
}
fn hit(action: Action, x: f32, y: f32, w: f32, h: f32) -> Hit {
    Hit { action, x, y, w, h }
}

#[test]
fn a_modulator_is_added_assigned_and_removed_by_keys_alone() -> Result<()> {
    let mut a = app()?;
    let base = a.undo.len();
    assert_eq!(a.sway_name(), "Sound 1 Comp");
    press(&mut a, "Shift+U")?;
    assert_eq!((list(&a).len(), list(&a)[0].home), (1, Home::Module(0)));
    // From an LFO to an envelope, and into assigning.
    press(&mut a, "D")?;
    assert_eq!(list(&a)[0].kind, Kind::Adsr);
    press(&mut a, "U")?;
    assert!(a.sway.assign && a.layers()[0] == commands::Context::Assigning);
    // Tab goes to knobs only, not to the page's other controls.
    press(&mut a, "Tab")?;
    let first = a.panel.focus.context("no focus")?;
    assert!(first >= device::FIXED, "{first}");
    let (_, param) = a.parameter(Tool(first)).context("no parameter")?;
    press(&mut a, "Enter")?;
    press(&mut a, "Enter")?;
    press(&mut a, "Shift+Up")?;
    let route = &list(&a)[0].routes[0];
    assert_eq!((&route.to, route.amount), (&param, 0.11));
    let mark = a.sway_mark(Tool(first)).context("no mark")?;
    assert!(mark.focus && mark.open.is_some());
    assert!((mark.ways[0].amount - 0.11).abs() < 1e-6 && mark.ways[0].chosen);
    press(&mut a, "Shift+Enter")?;
    assert_eq!(list(&a)[0].routes[0].amount, 0.06);
    press(&mut a, "Delete")?;
    assert!(list(&a)[0].routes.is_empty());
    press(&mut a, "Shift+Tab")?;
    assert_ne!(a.panel.focus, Some(first));
    press(&mut a, "Down")?;
    assert_eq!(list(&a)[0].routes[0].amount, -0.05);
    press(&mut a, "Esc")?;
    assert!(!a.sway.assign && a.layers()[0] != commands::Context::Assigning);
    // A second one, moved ahead of the first, switched off and taken away.
    press(&mut a, "Shift+U")?;
    assert_eq!(a.sway.id, 2);
    press(&mut a, "Alt+Shift+[")?;
    assert_eq!(list(&a).iter().map(|m| m.id).collect::<Vec<_>>(), [2, 1]);
    press(&mut a, "Alt+U")?;
    assert!(!list(&a)[0].on);
    press(&mut a, "]")?;
    assert_eq!(a.sway_id(), Some(1));
    press(&mut a, "[")?;
    press(&mut a, "Alt+Shift+U")?;
    assert_eq!(list(&a).iter().map(|m| m.id).collect::<Vec<_>>(), [1]);
    // Every step can be taken back.
    while a.undo.len() > base {
        a.action(Undo)?;
    }
    assert!(list(&a).is_empty());
    Ok(())
}
#[test]
fn dragging_a_knob_while_assigning_sets_how_far_it_is_moved() -> Result<()> {
    let mut a = app()?;
    a.sway_key(Key::Add)?;
    a.refresh_tools(740.);
    let k = device::FIXED + 1;
    let (_, param) = a.parameter(Tool(k)).context("no parameter")?;
    let before = auto::read(&a.now.session, Owner::Track(0), &param);
    a.hits = vec![
        hit(Tool(k), 100., 100., 150., 20.),
        hit(Tool(6), 100., 200., 150., 20.),
        hit(Sway(Part::Handle(1)), 0., 0., 20., 20.),
    ];
    a.press(5., 5.)?;
    a.release()?;
    assert!(a.sway.assign);
    let steps = a.undo.len();
    a.press(120., 110.)?;
    a.motion(120., 110. - 62.);
    let amount = |a: &Studio| list(a)[0].routes[0].amount;
    assert_eq!(amount(&a), 0.4);
    // Down through nothing to the other side, finely.
    a.motion(120., 110. + 31.);
    assert_eq!(amount(&a), -0.2);
    a.release()?;
    assert_eq!(a.undo.len(), steps + 1);
    // The knob itself has not moved.
    assert_eq!(auto::read(&a.now.session, Owner::Track(0), &param), before);
    // A click is a step up, and the right button one down.
    a.press(120., 110.)?;
    a.release()?;
    assert_eq!(amount(&a), -0.15);
    a.adjust_at(120., 110., -1)?;
    a.adjust_at(120., 110., -1)?;
    assert_eq!(amount(&a), -0.25);
    // Controls without a setting still do what they do.
    let kind = a.sound_at().1.map(|m| m.kind);
    a.press(120., 210.)?;
    a.release()?;
    crate::studio::shell_tests::go_on(&mut a)?;
    assert_ne!(a.sound_at().1.map(|m| m.kind), kind);
    a.action(Undo)?;
    a.sway_key(Key::Leave)?;
    a.press(120., 110.)?;
    a.release()?;
    assert_ne!(auto::read(&a.now.session, Owner::Track(0), &param), before);
    assert_eq!(amount(&a), -0.25);
    Ok(())
}
#[test]
fn faders_and_dials_take_modulators_of_the_track() -> Result<()> {
    let mut a = Studio::new(None)?;
    a.action(Action::Tab(Tab::Mixer))?;
    a.tick()?;
    assert_eq!(a.sway_name(), "Track");
    a.sway_add(Kind::Macro)?;
    a.sway_key(Key::Assign)?;
    a.hits = vec![
        hit(Volume(0), 0., 0., 50., 200.),
        hit(Volume(1), 100., 0., 50., 200.),
        hit(Pan(0), 200., 0., 50., 20.),
        hit(Mute(0), 200., 30., 50., 20.),
    ];
    // The keys go through what is on show for this track.
    let mut seen = vec![];
    for _ in 0..4 {
        a.sway_key(Key::Target(1))?;
        seen.push(a.sway.spot.clone().context("nothing")?);
    }
    let want = [Param::Volume, Param::Balance, Param::Mute, Param::Volume];
    assert_eq!(seen, want);
    a.sway_key(Key::Amount(1, false))?;
    assert_eq!(list(&a)[0].routes[0].to, Param::Volume);
    // Another track's fader is that track's own, and is turned as always.
    let volume = a.now.session.tracks[1].lane.volume;
    a.press(110., 100.)?;
    a.motion(110., 60.);
    a.release()?;
    assert!(a.now.session.tracks[1].lane.volume > volume);
    assert_eq!(list(&a)[0].routes.len(), 1);
    // Changing the page or the track ends nothing that it should not.
    a.action(Action::Tab(Tab::Devices))?;
    a.tick()?;
    a.hits = vec![hit(Amount(0), 0., 0., 50., 50.)];
    a.press(10., 25.)?;
    a.motion(10., 25. - 31.);
    a.release()?;
    assert_eq!(list(&a)[0].routes[1].amount, 0.2);
    a.action(Select(2))?;
    a.tick()?;
    assert!(!a.sway.assign, "that track has no modulators");
    Ok(())
}
#[test]
fn the_page_sets_everything_about_a_modulator() -> Result<()> {
    let mut a = app()?;
    a.sway_add(Kind::Lfo)?;
    press(&mut a, "Ctrl+F11")?;
    assert!(a.tab == Tab::Tools(PAGE) && a.sheet() == Some(controls::Sheet::Modulators));
    assert_eq!(value(&a, ONE, "Of"), "Sound 1 Comp");
    assert_eq!(value(&a, ONE, "Modulator"), "LFO 1");
    turn(&mut a, SET, "Shape", 1)?;
    assert_eq!(value(&a, SET, "Shape"), "Triangle");
    turn(&mut a, SET, "Shape", -1)?;
    // Ctrl makes a small step.
    let rate = list(&a)[0].param(2);
    turn(&mut a, SET, "Rate", 1)?;
    let coarse = list(&a)[0].param(2);
    a.action(Undo)?;
    a.midi.roll.mods.ctrl = true;
    turn(&mut a, SET, "Rate", 1)?;
    a.midi.roll.mods.ctrl = false;
    let fine = list(&a)[0].param(2);
    assert!(rate < fine && fine < coarse, "{rate} {fine} {coarse}");
    // Routes: add, choose, change, switch and remove.
    turn(&mut a, ROUTE, "Add route or remove", 1)?;
    turn(&mut a, ROUTE, "Add route or remove", 1)?;
    assert_eq!(value(&a, ROUTE, "Route"), "2 of 2");
    let to = value(&a, ROUTE, "Goes to").to_string();
    turn(&mut a, ROUTE, "Goes to", 1)?;
    assert_ne!(value(&a, ROUTE, "Goes to"), to);
    turn(&mut a, ROUTE, "Goes to", -1)?;
    assert_eq!(value(&a, ROUTE, "Goes to"), to);
    turn(&mut a, ROUTE, "Fine amount", -1)?;
    assert_eq!(value(&a, ROUTE, "Amount"), "+24%");
    turn(&mut a, ROUTE, "Active", 1)?;
    assert!(!list(&a)[0].routes[1].on && list(&a)[0].routes[0].on);
    turn(&mut a, ROUTE, "Route", 1)?;
    assert_eq!(value(&a, ROUTE, "Route"), "1 of 2");
    turn(&mut a, ROUTE, "Add route or remove", -1)?;
    assert_eq!(list(&a)[0].routes.len(), 1);
    // The same with the pointer, in the list.
    let id = list(&a)[0].routes[0].id;
    a.hits = vec![
        hit(Sway(Part::Amount(id)), 0., 0., 100., 20.),
        hit(Sway(Part::Switch(id)), 100., 0., 20., 20.),
        hit(Sway(Part::Drop(id)), 120., 0., 20., 20.),
    ];
    a.press(50., 10.)?;
    a.motion(50. + 31., 10.);
    a.release()?;
    assert_eq!(list(&a)[0].routes[0].amount, 0.44);
    a.press(110., 10.)?;
    assert!(list(&a)[0].routes[0].on);
    a.adjust_at(50., 10., -1)?;
    assert_eq!(list(&a)[0].routes[0].amount, 0.);
    a.press(130., 10.)?;
    assert!(list(&a)[0].routes.is_empty());
    // Maths take in others, but none that depends on them.
    turn(&mut a, ONE, "Add or remove", 1)?;
    for _ in 0..15 {
        turn(&mut a, ONE, "Kind", 1)?;
    }
    assert_eq!(value(&a, ONE, "Kind"), "Maths");
    turn(&mut a, SET, "First", 1)?;
    assert_eq!(value(&a, SET, "First"), "LFO 1");
    turn(&mut a, SET, "First", 1)?;
    assert_eq!(value(&a, SET, "First"), "None");
    turn(&mut a, SET, "First", -1)?;
    assert_eq!(list(&a)[1].inputs[0].map(|i| i.modulator), Some(1));
    // Every kind shows settings that each can be turned both ways.
    turn(&mut a, ONE, "Add or remove", -1)?;
    for kind in Kind::ALL {
        while list(&a)[0].kind != kind {
            turn(&mut a, ONE, "Kind", 1)?;
        }
        for i in 0..a.panel.tools.len() {
            // The list of files takes the place of the page.
            if a.panel.tools[i].group == ONE || a.panel.tools[i].label == "Load table" {
                continue;
            }
            for d in [1, -1, -1, 1] {
                a.adjust(i, d)?;
                a.refresh_tools(740.);
            }
        }
        assert!(a.now.session.tracks[0].lane.modulation.valid(), "{kind:?}");
    }
    Ok(())
}
#[test]
fn pictures_are_played_and_drawn_with_the_pointer() -> Result<()> {
    let mut a = app()?;
    a.sway_add(Kind::Pad)?;
    a.open_modulators()?;
    a.refresh_tools(740.);
    let whole = hit(Sway(Part::Picture), 100., 100., 200., 100.);
    a.hits = vec![whole];
    let steps = a.undo.len();
    a.press(150., 125.)?;
    a.motion(200., 100.);
    a.release()?;
    assert_eq!(list(&a)[0].params[..2], [0.5, 1.]);
    assert_eq!(a.undo.len(), steps + 1);
    a.adjust_at(150., 150., -1)?;
    assert_eq!(list(&a)[0].params[..2], [0.5, 0.5]);
    for (kind, seen) in [(Kind::Macro, 0), (Kind::Midi, 3)] {
        while list(&a)[0].kind != kind {
            a.sway_key(Key::Kind(1))?;
        }
        a.press(110., 175.)?;
        a.release()?;
        assert_eq!(list(&a)[0].params[seen], 0.25, "{kind:?}");
    }
    while list(&a)[0].kind != Kind::Button {
        a.sway_key(Key::Kind(1))?;
    }
    a.press(110., 175.)?;
    a.motion(150., 120.);
    a.release()?;
    assert_eq!(list(&a)[0].params[0], 1.);
    // Sixteen steps over the whole width, drawn in one stroke.
    while list(&a)[0].kind != Kind::Steps {
        a.sway_key(Key::Kind(1))?;
    }
    a.press(101., 199.)?;
    a.motion(114., 150.);
    a.motion(299., 100.);
    a.release()?;
    let p = &list(&a)[0].params;
    assert!((p[STEP_HEAD] - 0.01).abs() < 1e-6);
    assert_eq!((p[STEP_HEAD + 1], p[STEP_HEAD + 15]), (0.5, 1.));
    assert_eq!(a.sway.step, 15);
    a.refresh_tools(740.);
    assert_eq!(value(&a, MORE, "Level"), "100.0%");
    Ok(())
}
#[test]
fn homes_follow_the_page_and_the_keys() -> Result<()> {
    let mut a = app()?;
    let p = &mut a.now.session.tracks[0].lane.sound;
    p.insert(Some(0), Module::new(Device_::Echo))?;
    a.sway_add(Kind::Lfo)?;
    a.open_device(1)?;
    a.refresh_tools(740.);
    a.tick()?;
    assert_eq!(a.sway_name(), "Sound 2 Echo");
    assert!(a.sway_chips().is_empty());
    a.open_device(0)?;
    a.tick()?;
    assert_eq!(a.sway_chips().len(), 1);
    // By hand to the track, until another page is opened.
    while a.sway_name() != "Track" {
        a.sway_key(Key::Home(1))?;
    }
    a.sway_add(Kind::Macro)?;
    assert_eq!(list(&a)[1].home, Home::Track);
    a.action(Action::Tab(Tab::Mixer))?;
    a.tick()?;
    assert_eq!(a.sway_name(), "Track");
    // Note effects get an identity with their first modulator.
    a.open_note_effects()?;
    a.refresh_tools(740.);
    let mut seq = a.now.session.tracks[0].sequence()?;
    let arpeggiator = session::notefx::Kind::Arpeggiator;
    seq.fx.0.push(session::notefx::Device::new(arpeggiator));
    a.now.session.resequence(0, seq, Voice::Saw, 0)?;
    a.refresh_tools(740.);
    a.tick()?;
    assert!(a.sway_name().starts_with("Notes 1"), "{}", a.sway_name());
    a.sway_add(Kind::Steps)?;
    let id = a.now.session.tracks[0].lane.sequence.as_ref().unwrap().fx.0[0].id;
    assert!(id > 0);
    assert_eq!(list(&a)[2].home, Home::Notes(id));
    assert_eq!(a.sway_chips().len(), 1);
    // One whose device is gone waits with those of the track.
    let sound = &mut a.now.session.tracks[0].lane.sound;
    sound.remove(0);
    a.action(Action::Tab(Tab::Mixer))?;
    a.tick()?;
    let ids: Vec<_> = a.sway_chips().iter().map(|c| c.id).collect();
    assert_eq!(ids, [1, 2]);
    // Buses have modulators, too.
    let bus = a.now.session.routing.add("Group")?;
    a.open_routing()?;
    a.refresh_tools(740.);
    a.adjust(0, 1)?;
    a.refresh_tools(740.);
    a.tick()?;
    assert_eq!(
        (a.sway_owner(), a.sway_name()),
        (Some(Owner::Bus(bus)), "Group".into())
    );
    a.sway_add(Kind::Lfo)?;
    a.open_modulators()?;
    a.refresh_tools(740.);
    a.tick()?;
    assert_eq!(a.sway_owner(), Some(Owner::Bus(bus)));
    assert_eq!(a.now.session.routing.buses[0].modulation.list.len(), 1);
    Ok(())
}

/// Playback that a test moves on by hand.
fn playing(a: &mut Studio) -> Result<crate::audio::simulated::Output> {
    let (play, mut out) = Playback::simulated(&a.now.session, 0, true, RATE)?;
    a.play = Some(play);
    a.live.base = Some(a.now.session.clone());
    out.play(512, Instant::now());
    Ok(out)
}
#[test]
fn outputs_are_shown_and_edits_reach_what_plays_without_a_new_graph() -> Result<()> {
    let mut a = app()?;
    a.sway_add(Kind::Macro)?;
    a.sway_key(Key::Assign)?;
    a.sway_key(Key::Target(1))?;
    a.sway_key(Key::Amount(1, false))?;
    a.sway_key(Key::Leave)?;
    let mut out = playing(&mut a)?;
    a.sway_tick();
    out.play(4096, Instant::now());
    a.open_modulators()?;
    a.refresh_tools(740.);
    let before = a.live.base.clone().context("no base")?;
    a.hits = vec![hit(Sway(Part::Picture), 0., 0., 100., 100.)];
    a.press(50., 25.)?;
    a.release()?;
    // Only told about the value, and the base has moved on with it.
    let base = a.live.base.as_ref().context("no base")?;
    assert!(!same(&before, base) && same(base, &a.now.session));
    for _ in 0..40 {
        out.play(1024, Instant::now());
        a.sway_tick();
    }
    assert!((a.sway_now()[0] - 0.75).abs() < 1e-3, "{:?}", a.sway_now());
    assert!((a.sway_chips()[0].live - 0.75).abs() < 1e-3);
    assert!(a
        .sway_trail()
        .last()
        .is_some_and(|v| (v - 0.75).abs() < 1e-3));
    Ok(())
}
#[test]
fn a_write_pass_takes_down_macros_and_what_a_keyboard_sends() -> Result<()> {
    let mut a = app()?;
    a.sway_add(Kind::Macro)?;
    a.sway_add(Kind::Midi)?;
    let mut out = playing(&mut a)?;
    let wheel = |value| LiveMidi::Control {
        channel: 3,
        control: 1,
        value,
    };
    // Without a pass the wheel is heard and changes nothing in the project.
    let id = a.now.id;
    a.sway_midi(wheel(127), "", Duration::ZERO);
    a.sway_midi(wheel(64), "", Duration::ZERO);
    for _ in 0..20 {
        out.play(1024, Instant::now());
        a.sway_tick();
    }
    let live = a.sway.live[1][0];
    assert!((live - 64. / 127.).abs() < 1e-3, "{live}");
    assert_eq!(a.now.id, id);
    assert_eq!(a.sway.wheels.len(), 1);
    // Another controller, or another channel than the chosen one, does nothing.
    let other = LiveMidi::Control {
        channel: 3,
        control: 7,
        value: 1,
    };
    a.sway_midi(other, "", Duration::ZERO);
    assert_eq!(a.sway.wheels.len(), 1);
    // In a pass both are written to curves of their own.
    a.envelope.mode = 2;
    a.sway_midi(wheel(127), "", Duration::ZERO);
    a.sway.id = 1;
    a.sway_set(0, 0.5, Hold::Drag);
    out.play(4096, Instant::now());
    a.write_tick();
    a.finish_write();
    let owner = Owner::Track(0);
    let curves = auto::curves(&a.now.session, owner);
    let to = |id: u16, kind: Kind, param: u8| Param::Modulator {
        modulator: id,
        kind,
        param,
    };
    for (param, value) in [(to(2, Kind::Midi, 3), 1.), (to(1, Kind::Macro, 0), 0.5)] {
        let c = curves.iter().find(|c| c.param == param);
        let c = c.with_context(|| format!("no curve for {param:?}"))?;
        assert!(c.points.iter().any(|p| (p.value - value).abs() < 1e-3));
    }
    // The settings themselves stay where they were.
    assert_eq!((list(&a)[0].params[0], list(&a)[1].params[3]), (0., 0.));
    Ok(())
}
#[test]
fn forecasts_fit_the_picture() {
    for kind in Kind::ALL {
        let mut m = Modulator::new(kind, Home::Track);
        m.id = 1;
        let Some(line) = forecast(&m, 200) else {
            continue;
        };
        assert_eq!(line.len(), 200);
        assert!(
            line.iter().all(|v| (-1.001..=1.001).contains(v)),
            "{kind:?}"
        );
        let (low, high) = line
            .iter()
            .fold((9f32, -9f32), |a, v| (a.0.min(*v), a.1.max(*v)));
        assert!(high - low > 0.5, "{kind:?} {low} {high}");
    }
}

/// The demo with a folder around two tracks, which has a bus, and a bus.
fn grouped() -> Result<Studio> {
    let mut a = Studio::new(None)?;
    a.now.session.routing.add("Echo")?;
    a.pick_tracks(vec![1, 2]);
    a.group_tracks()?;
    Ok(a)
}
fn strip(a: &Studio, name: &str) -> usize {
    let found = a.mixer.strips.iter().position(|s| s.name == name);
    found.unwrap_or_else(|| panic!("no strip {name}"))
}
#[test]
fn strips_of_tracks_buses_and_folders_have_modulators_in_every_layout() -> Result<()> {
    use layout::Kind as Layout;
    use mixer::Part as M;
    for layout in [Layout::Mix, Layout::Arrange, Layout::Edit] {
        let mut a = grouped()?;
        a.layout_show(layout)?;
        if layout != Layout::Mix {
            a.action(Tab(Tab::Mixer))?;
        }
        look(&mut a, SIZES[1]);
        for (name, owned) in [("Folder 1", true), ("Echo", true), ("Glass Chords", false)] {
            let n = strip(&a, name);
            click(&mut a, Strip(M::Select(n as u16)))?;
            see(&mut a);
            let owner = a.sway_owner().context("no owner")?;
            assert_eq!(matches!(owner, Owner::Bus(_)), owned, "{name}");
            click(&mut a, Sway(Part::Add))?;
            assert_eq!(model::all(&a.now.session, owner).unwrap().list.len(), 1);
            // Its fader by pointer, and the next knob by keys.
            keys(&mut a, "U")?;
            see(&mut a);
            let fader = match owner {
                Owner::Track(i) => Volume(i),
                _ => Strip(M::Volume(n as u16)),
            };
            let (x, y) = middle(find(&a, fader));
            drag(&mut a, (x, y), (x, y - 62.))?;
            see(&mut a);
            keys(&mut a, "Tab Enter")?;
            let focused = |n: u16| {
                let mark = a.sway_mark(Strip(M::Pan(n)));
                mark.is_some_and(|m| m.focus) as usize
            };
            // On this strip alone.
            let all = 0..a.mixer.strips.len() as u16;
            assert!(all.map(focused).sum::<usize>() < 2, "{name}");
            keys(&mut a, "Esc")?;
            let routes = &model::all(&a.now.session, owner).unwrap().list[0].routes;
            assert_eq!((&routes[0].to, routes[0].amount), (&Param::Volume, 0.4));
            assert_eq!(routes.len(), 2, "{name}");
            // The knob itself stays where it is, and M still mutes.
            let muted = |a: &Studio| a.mixer.strips[n].mute;
            see(&mut a);
            assert!(!muted(&a));
            keys(&mut a, "M")?;
            see(&mut a);
            assert!(muted(&a) && !a.sway.assign, "{name}");
            keys(&mut a, "M")?;
        }
        // The page is for whatever the row was about.
        let n = strip(&a, "Folder 1");
        click(&mut a, Strip(M::Select(n as u16)))?;
        see(&mut a);
        keys(&mut a, "Ctrl+F11")?;
        see(&mut a);
        assert!(matches!(a.sway_owner(), Some(Owner::Bus(_))));
        assert_eq!(a.sheet(), Some(controls::Sheet::Modulators));
        assert_eq!(a.sway_lines().len(), 2);
    }
    // Without its bus a folder has nothing that could be moved.
    let mut a = grouped()?;
    a.folder_bus()?;
    a.layout_show(layout::Kind::Mix)?;
    see(&mut a);
    let n = strip(&a, "Folder 1");
    click(&mut a, Strip(mixer::Part::Select(n as u16)))?;
    see(&mut a);
    assert!(a.sway_owner().is_none());
    assert!(keys(&mut a, "Shift+U").is_err());
    see(&mut a);
    Ok(())
}
#[test]
fn the_inspector_lists_switches_and_opens_modulators() -> Result<()> {
    use inspector::Field;
    let mut a = grouped()?;
    a.pick_tracks(vec![0]);
    see(&mut a);
    let owner = Owner::Track(0);
    let all = model::all_mut(&mut a.now.session, owner).unwrap();
    let lfo = all.add(Modulator::new(Kind::Lfo, Home::Track))?;
    let mac = all.add(Modulator::new(Kind::Macro, Home::Track))?;
    model::assign(&mut a.now.session, owner, lfo, 0, &Param::Volume, 0.1)?;
    see(&mut a);
    let row = |a: &Studio, id: u16| {
        let mut all = a.inspector.rows.iter();
        all.position(|r| r.field == Field::Modulator(id)).unwrap()
    };
    let r = &a.inspector.rows[row(&a, lfo)];
    assert_eq!((r.section, &*r.label), ("Modulators", "LFO"));
    assert_eq!((&*r.value, r.on), ("On, 1 route", true));
    a.inspect_enter()?;
    a.inspector.at = row(&a, mac);
    keys(&mut a, "Enter")?;
    see(&mut a);
    assert!(
        !model::all(&a.now.session, owner)
            .unwrap()
            .get(mac)
            .unwrap()
            .on
    );
    a.inspector.at = row(&a, mac);
    keys(&mut a, "O")?;
    see(&mut a);
    assert_eq!(a.sheet(), Some(controls::Sheet::Modulators));
    assert_eq!(a.sway_chosen().map(|m| m.id), Some(mac));
    // Those of a folder are the ones of its bus.
    let f = a.now.session.folders[0].clone();
    let owner = Owner::Bus(f.bus);
    let all = model::all_mut(&mut a.now.session, owner).unwrap();
    let id = all.add(Modulator::new(Kind::Random, Home::Track))?;
    a.pick_folder(f.id);
    a.inspect_enter()?;
    see(&mut a);
    a.inspector.at = row(&a, id);
    keys(&mut a, "O")?;
    see(&mut a);
    assert_eq!(a.sway_owner(), Some(owner));
    assert_eq!(a.sway_chosen().map(|m| m.kind), Some(Kind::Random));
    Ok(())
}
#[test]
fn copies_take_their_modulators_to_other_tracks_and_projects() -> Result<()> {
    use audio::routing::track_key;
    let mut a = app()?;
    let owner = Owner::Track(0);
    let s = &mut a.now.session;
    let bus = s.routing.add("Echo")?;
    s.tracks[0].lane.routing.sends.push(audio::routing::Send {
        bus,
        level: 0.5,
        pre: false,
    });
    s.tracks[0].lane.chain = vec![Device::new(Fx::Filter), Device::new(Fx::Delay)];
    let heard = match track_key(s, 2)? {
        Side::Track(id) => id,
        _ => 0,
    };
    let ratio = Param::Module {
        module: 0,
        kind: Device_::Compressor,
        param: 1,
    };
    let mix = auto::device_param(&s.tracks[0].lane, 1, auto::Knob::Mix).unwrap();
    // One at home on a device, one of the track that leads to it, to the
    // first, to a send and to the fader, one that listens, and one that has
    // nothing to do with any device.
    let all = model::all_mut(s, owner).unwrap();
    let lfo = all.add(Modulator::new(Kind::Lfo, Home::Module(0)))?;
    let mac = all.add(Modulator::new(Kind::Macro, Home::Track))?;
    let ear =
        all.add(Modulator::new(Kind::Follower, Home::Module(0)).with(&[("Listen to", 1.)]))?;
    let far = all.add(Modulator::new(Kind::Random, Home::Track))?;
    all.get_mut(ear).unwrap().key = heard;
    let rate = all.get(lfo).unwrap().address(2);
    for (id, to) in [
        (lfo, &ratio),
        (mac, &mix),
        (mac, &rate),
        (mac, &Param::Send(bus)),
        (mac, &Param::Volume),
        (ear, &ratio),
        (far, &Param::Balance),
    ] {
        model::assign(s, owner, id, 0, to, 0.2)?;
    }
    let ends = |all: &Modulators| -> Vec<(Kind, Vec<Param>)> {
        let to = |m: &Modulator| m.routes.iter().map(|r| r.to.clone()).collect();
        all.list.iter().map(|m| (m.kind, to(m))).collect()
    };

    // Devices, onto a track that has some of both already.
    a.copy_devices()?;
    a.pick_tracks(vec![1]);
    let l = &mut a.now.session.tracks[1].lane;
    l.sound.enabled = true;
    l.sound.insert(None, Module::new(Device_::Gain))?;
    l.chain = vec![Device::new(Fx::Drive)];
    let own = l
        .modulation
        .add(Modulator::new(Kind::Pad, Home::Module(0)))?;
    a.paste_copied_devices()?;
    assert!(a.status.contains("Left behind") && a.status.contains("Volume"));
    let l = &a.now.session.tracks[1].lane;
    let id = l.sound.module(1).unwrap().id;
    assert_ne!(id, 0);
    let mix2 = auto::device_param(l, 2, auto::Knob::Mix).unwrap();
    assert_ne!(mix, mix2);
    let ratio2 = Param::Module {
        module: id,
        kind: Device_::Compressor,
        param: 1,
    };
    let all = &l.modulation;
    assert!(all.valid() && all.list[0].id == own);
    let rate2 = all.list[1].address(2);
    let want = [
        (Kind::Pad, vec![]),
        (Kind::Lfo, vec![ratio2.clone()]),
        (Kind::Macro, vec![mix2, rate2]),
        (Kind::Follower, vec![ratio2]),
    ];
    assert_eq!(ends(all), want);
    let homes: Vec<_> = all.list.iter().map(|m| m.home).collect();
    let device = Home::Module(id);
    assert_eq!(homes, [Home::Module(0), device, Home::Track, device]);
    assert_eq!(all.list[3].key, heard);
    for (_, to) in ends(all) {
        let known = |p: &Param| auto::info(&a.now.session, Owner::Track(1), p).is_some();
        assert!(to.iter().all(known));
    }

    // A whole track in the same project, and with what it listens to.
    a.pick_tracks(vec![0, 2]);
    a.copy_tracks()?;
    a.paste_copied_tracks()?;
    let at = a.now.track;
    let (first, second) = (&a.now.session.tracks[at], &a.now.session.tracks[at + 1]);
    let new = second.lane.routing.id;
    assert!(new != 0 && new != heard);
    let all = &first.lane.modulation;
    assert_eq!(all.get(ear).unwrap().key, new);
    assert_eq!(ends(all), ends(&a.now.session.tracks[0].lane.modulation));

    // The first alone in another project: no such bus, and nobody to hear.
    a.pick_tracks(vec![0]);
    a.copy_tracks()?;
    a.action(New)?;
    a.paste_copied_tracks()?;
    assert!(
        a.status.contains("the send to Echo") && a.status.contains("the source Sub Bass"),
        "{}",
        a.status
    );
    let l = &a.now.session.tracks[a.now.track].lane;
    assert_eq!(l.modulation.get(ear).unwrap().key, 0);
    assert!(l.modulation.sends().next().is_none() && l.modulation.valid());
    assert_eq!(l.modulation.get(mac).unwrap().routes.len(), 3);
    // Where there is one of that name, the route goes to it.
    a.action(New)?;
    a.now.session.routing.add("Other")?;
    let bus = a.now.session.routing.add("Echo")?;
    a.paste_copied_tracks()?;
    let l = &a.now.session.tracks[a.now.track].lane;
    assert_eq!(l.modulation.sends().collect::<Vec<_>>(), [bus]);
    // Clips that need a track of their own bring one without any of that.
    let clips = {
        a.tab_step(-2)?;
        a.now.session.lift_clips(&[(0, 0)])?
    };
    let mut empty = Session::default();
    empty.drop_clips(&clips, 0, 0)?;
    let all = &empty.tracks[0].lane.modulation;
    assert!(all.sends().next().is_none() && all.list.iter().all(|m| m.key == 0));
    assert_eq!(all.list.len(), 4);
    Ok(())
}
#[test]
fn a_folder_that_is_duplicated_keeps_followers_among_its_copies() -> Result<()> {
    let mut a = grouped()?;
    let s = &mut a.now.session;
    let f = s.folders[0].clone();
    let inside = s.folder_tracks(f.id);
    let id = match audio::routing::track_key(s, inside.start)? {
        Side::Track(id) => id,
        _ => 0,
    };
    let mut m = Modulator::new(Kind::Follower, Home::Track).with(&[("Listen to", 1.)]);
    m.key = id;
    model::all_mut(s, Owner::Track(inside.end - 1))
        .unwrap()
        .add(m)?;
    let lfo = Modulator::new(Kind::Lfo, Home::Track);
    model::all_mut(s, Owner::Bus(f.bus)).unwrap().add(lfo)?;
    let at = s.duplicate_rows(&[], Some(f.id))?;
    let copy = s.tracks[at].lane.routing.id;
    assert!(copy != 0 && copy != id);
    let last = &s.tracks[at + inside.len() - 1].lane;
    assert_eq!(last.modulation.list[0].key, copy);
    let new = s.folder(last.folder).unwrap().bus;
    assert!(new != f.bus && s.routing.bus(new).unwrap().modulation.list.len() == 1);
    Ok(())
}
#[test]
fn tabs_keep_the_modulators_of_each_project_apart() -> Result<()> {
    let mut a = app()?;
    a.sway_add(Kind::Macro)?;
    a.sway_key(Key::Assign)?;
    a.action(New)?;
    a.tab_step(-1)?;
    assert!(!a.sway.assign && a.sway_id() == Some(1));
    a.tab_step(1)?;
    a.refresh_tools(740.);
    a.sway_tick();
    assert!(a.sway_id().is_none() && a.sway_chips().is_empty());
    Ok(())
}

/// Whatever has a setting is offered to modulators, controllers and remote
/// controls by the page that shows it.
#[test]
fn every_setting_of_every_device_and_module_is_beside_its_modulators() -> Result<()> {
    use super::super::control::remote::{pages, params, Place};
    use crate::audio::{modular, sound};
    let mut a = app()?;
    let mut count = 0;
    let mut check = |s: &Session, place: Place, home: Home, all: usize, what: &str| {
        let mine = params(s, 0, place);
        assert_eq!(mine.len(), all, "{what}");
        assert!(mine.iter().all(|p| beside(home, p)), "{what}");
        let slots = pages(s, 0, place).into_iter().flat_map(|p| p.slots);
        let slots = slots.flatten().map(|s| s.param).collect::<Vec<_>>();
        assert_eq!(slots, mine, "{what} has no knob for every setting");
        count += all;
    };
    for kind in sound::Kind::ALL {
        let p = &mut a.now.session.tracks[0].lane.sound;
        *p = sound::Patch::default();
        p.insert(None, Module::new(kind))?;
        let id = p.modules[0].id;
        let (place, home) = (Place::Module(id), Home::Module(id));
        check(&a.now.session, place, home, kind.specs().len(), kind.name());
        assert!(a.sway_homes().iter().any(|h| h.0 == home));
    }
    for kind in modular::Kind::ALL.iter().copied() {
        let p = &mut a.now.session.tracks[0].lane.modular;
        *p = modular::Patch::default();
        p.add(modular::Node::new(kind))?;
        let all = kind.info().params.len();
        check(&a.now.session, Place::Patch, Home::Patch, all, kind.name());
    }
    assert!(count > 1500, "{count}");
    Ok(())
}
