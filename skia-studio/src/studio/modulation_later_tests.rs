// SPDX-License-Identifier: GPL-3.0-or-later
//! The later kinds on their page, in the row and on cards, by keys and pointer.
use super::*;
use crate::{
    audio::{
        modulation::kinds,
        sound::{Kind as Device_, Module},
    },
    studio::{
        keymap::Chord,
        shell_tests::{click, find, keys, look, middle, see, SIZES},
    },
};
use std::time::Instant;

fn app(kind: Kind) -> Result<Studio> {
    let mut a = Studio::new(None)?;
    a.tick()?;
    a.sway_add(kind)?;
    a.open_modulators()?;
    fresh(&mut a);
    Ok(a)
}
fn fresh(a: &mut Studio) {
    a.refresh_tools(740.);
    a.sway_tick();
}
fn press(a: &mut Studio, key: &str) -> Result<()> {
    a.key(Chord::parse(key).unwrap(), false)?;
    fresh(a);
    Ok(())
}
fn at(a: &Studio, group: &str, label: &str) -> usize {
    let mut all = a.panel.tools.iter();
    let found = all.position(|t| t.group == group && t.label == label);
    found.unwrap_or_else(|| panic!("no {group} {label}"))
}
/// Go to a control and press Enter there, or Shift with it.
fn turn(a: &mut Studio, label: &str, d: i32) -> Result<()> {
    let group = [SET, MORE, ROUTE, ONE].into_iter().find(|g| {
        let mut all = a.panel.tools.iter();
        all.any(|t| t.group == *g && t.label == label)
    });
    a.panel.focus = Some(at(a, group.context("no such control")?, label));
    press(a, if d > 0 { "Enter" } else { "Shift+Enter" })
}
fn value(a: &Studio, label: &str) -> String {
    let t = a.panel.tools.iter().find(|t| t.label == label);
    t.map_or(String::new(), |t| t.value.clone())
}
fn list(a: &Studio) -> &[Modulator] {
    &a.now.session.tracks[0].lane.modulation.list
}
const BOX: Hit = Hit {
    action: Sway(Part::Picture),
    x: 100.,
    y: 100.,
    w: 200.,
    h: 100.,
};

#[test]
fn a_curve_is_drawn_by_keys_alone() -> Result<()> {
    let mut a = app(Kind::Drawn)?;
    let base = list(&a)[0].clone();
    assert_eq!((value(&a, "Point"), base.used()), ("1 of 3".into(), 3));
    // Behind the first one, on the line.
    press(&mut a, "N")?;
    assert_eq!(list(&a)[0].point(1), [0.25, 0.5, 0.]);
    assert_eq!(value(&a, "Point"), "2 of 4");
    // Move it, bend the way behind it, and go to the next one.
    turn(&mut a, "Level", 1)?;
    turn(&mut a, "Place", -1)?;
    turn(&mut a, "Bend", 1)?;
    let [place, level, bend] = list(&a)[0].point(1);
    assert!((place - 0.2).abs() < 1e-4 && (level - 0.55).abs() < 1e-4 && bend > 0.09);
    turn(&mut a, "Point", 1)?;
    assert_eq!(value(&a, "Place"), "50.0%");
    turn(&mut a, "Point", -1)?;
    press(&mut a, "Alt+Shift+U")?;
    assert_eq!(list(&a)[0], base);
    turn(&mut a, "Add point or remove", 1)?;
    turn(&mut a, "Add point or remove", -1)?;
    assert_eq!(list(&a)[0], base);
    press(&mut a, "Alt+Shift+U")?;
    assert_eq!(list(&a)[0].used(), 2);
    let error = a.sway_key(Key::Point(false)).unwrap_err().to_string();
    assert!(error.contains("two points"), "{error}");
    for _ in 0..3 {
        press(&mut a, "Ctrl+Z")?;
    }
    // Others have no points.
    a.sway_add(Kind::Lfo)?;
    assert!(a.sway_key(Key::Point(true)).is_err());
    Ok(())
}
#[test]
fn a_curve_is_drawn_with_the_pointer() -> Result<()> {
    let mut a = app(Kind::Reshape)?;
    a.hits = vec![BOX];
    let steps = a.undo.len();
    // Nothing is there, so there is a point now, which goes where it is taken.
    a.press(140., 180.)?;
    a.motion(150., 120.);
    a.release()?;
    let p = list(&a)[0].point(1);
    assert!(
        (p[0] - 0.25).abs() < 1e-3 && (p[1] - 0.8).abs() < 1e-3,
        "{p:?}"
    );
    assert_eq!((list(&a)[0].used(), a.undo.len()), (3, steps + 1));
    // Not beyond the last one.
    a.press(151., 121.)?;
    a.motion(500., 0.);
    a.release()?;
    assert_eq!(list(&a)[0].point(1)[..2], [1., 1.]);
    a.press(299., 101.)?;
    a.motion(200., 150.);
    a.release()?;
    // Ctrl bends the line under the pointer upwards.
    a.midi.roll.mods.ctrl = true;
    a.press(120., 110.)?;
    a.motion(120., 50.);
    a.release()?;
    a.midi.roll.mods.ctrl = false;
    assert_eq!(list(&a)[0].used(), 3);
    assert!(list(&a)[0].point(0)[2] < -0.4);
    // The right button takes one away, and only there.
    let i = (0..3).find(|i| list(&a)[0].point(*i)[0] == 0.5);
    let i = i.context("no point in the middle")?;
    let [x, y, _] = list(&a)[0].point(i);
    a.adjust_at(100. + 200. * x, 100. + 100. * (1. - y), -1)?;
    assert_eq!(list(&a)[0].used(), 2);
    a.adjust_at(222., 111., -1)?;
    assert_eq!(list(&a)[0].used(), 2);
    assert!(a.now.session.tracks[0].lane.modulation.valid());
    Ok(())
}
#[test]
fn step_amounts_have_a_cell_for_every_step_and_setting() -> Result<()> {
    let mut a = app(Kind::Sets)?;
    turn(&mut a, "Add route or remove", 1)?;
    let first = list(&a)[0].routes[0].clone();
    assert_eq!((first.output, first.amount), (0, 0.25));
    // By keys: to the third step, and up there.
    turn(&mut a, "Step", 1)?;
    turn(&mut a, "Step", 1)?;
    assert_eq!(value(&a, "Amount at step"), "+0%");
    turn(&mut a, "Amount at step", 1)?;
    turn(&mut a, "Amount at step", 1)?;
    let m = &list(&a)[0];
    assert_eq!((m.routes.len(), m.routes[1].output), (2, 2));
    assert_eq!((&m.routes[1].to, m.routes[1].amount), (&first.to, 0.1));
    let cells = a.sway_cells();
    assert_eq!(cells.len(), 1);
    assert_eq!(cells[0].amounts[..4], [0.25, 0., 0.1, 0.]);
    // By pointer: another step of the same setting.
    look(&mut a, SIZES[1]);
    let h = find(&a, Sway(Part::Cell(first.id, 5)));
    let (x, y) = middle(h);
    a.press(x, y)?;
    a.motion(x, y - 31.);
    a.release()?;
    assert_eq!(a.sway_cells()[0].amounts[5], 0.2);
    a.adjust_at(x, y, -1)?;
    assert_eq!(a.sway_cells()[0].amounts[5], 0.);
    assert_eq!(list(&a)[0].routes.len(), 2);
    // Assigning gives the step on show its amount.
    a.action(Action::Tab(Tab::Mixer))?;
    see(&mut a);
    a.sway_key(Key::Assign)?;
    a.sway_key(Key::Output)?;
    assert_eq!(a.sway_output(), 6);
    a.sway_key(Key::Target(1))?;
    a.sway_key(Key::Amount(-1, false))?;
    let last = list(&a)[0].routes.last().unwrap();
    assert_eq!((last.output, last.amount), (6, -0.05));
    Ok(())
}
#[test]
fn blends_and_choices_are_played_and_what_they_take_in_is_chosen() -> Result<()> {
    let mut a = app(Kind::Blend)?;
    a.hits = vec![BOX];
    a.press(150., 125.)?;
    a.release()?;
    assert_eq!(list(&a)[0].params[2..4], [0.25, 0.75]);
    a.adjust_at(150., 125., -1)?;
    assert_eq!(list(&a)[0].params[2..4], [0.5, 0.5]);
    fresh(&mut a);
    turn(&mut a, "Corner", 1)?;
    turn(&mut a, "Level", -1)?;
    assert!((list(&a)[0].params[5] - 0.9).abs() < 1e-6);
    // A new one takes in what was chosen before it.
    a.sway_add(Kind::Select)?;
    fresh(&mut a);
    assert_eq!(value(&a, "First"), "Blend 1 Blend");
    turn(&mut a, "Fourth", -1)?;
    assert_eq!(value(&a, "Fourth"), "Blend 1 Corner 8");
    a.hits = vec![BOX];
    a.press(250., 150.)?;
    a.release()?;
    assert_eq!(list(&a)[1].params[0], 0.75);
    // Lists of values: a note, a step, a channel.
    for (kind, at, up) in [
        (Kind::Pitches, 1, -0.5),
        (Kind::Count, kinds::COUNT_HEAD + 1, 0.25),
        (Kind::Channel, 2, -0.5),
    ] {
        a.sway_new(kind)?;
        a.hits = vec![BOX];
        a.press(130., 175.)?;
        a.release()?;
        let m = list(&a).last().unwrap();
        assert!(
            (m.params[at] - up).abs() < 1e-3,
            "{kind:?} {}",
            m.params[at]
        );
    }
    fresh(&mut a);
    turn(&mut a, "Kind", -1)?;
    assert_eq!(list(&a).last().unwrap().kind, Kind::Count);
    Ok(())
}
#[test]
fn a_knob_of_the_project_is_turned_named_mapped_and_written() -> Result<()> {
    let mut a = app(Kind::Global)?;
    let knob = Param::Global(0);
    turn(&mut a, "Position", 1)?;
    turn(&mut a, "Position", 1)?;
    assert_eq!(value(&a, "Position"), "10.0%");
    let read = |a: &Studio| auto::read(&a.now.session, Owner::PROJECT, &knob).unwrap();
    a.hits = vec![BOX];
    let steps = a.undo.len();
    a.press(150., 125.)?;
    a.motion(150., 150.);
    a.release()?;
    assert_eq!((read(&a), a.undo.len()), (0.5, steps + 1));
    a.adjust_at(150., 150., -1)?;
    assert_eq!(read(&a), 0.);
    // It has a name of its own.
    a.control_command("modulator.name-knob");
    assert!(a.entering());
    a.type_text("Tension")?;
    press(&mut a, "Enter")?;
    let label = auto::info(&a.now.session, Owner::PROJECT, &knob)
        .unwrap()
        .label();
    assert!(label.contains("Tension"), "{label}");
    // The control on the page is that knob, for curves and controllers.
    a.panel.focus = Some(at(&a, SET, "Position"));
    assert_eq!(a.focused(), Some((Owner::PROJECT, knob.clone())));
    a.param_moved(Owner::PROJECT, knob.clone(), 0.75)?;
    assert_eq!(read(&a), 0.75);
    let from = session::control::Source {
        port: String::new(),
        channel: None,
        signal: session::control::Signal::Cc(20),
    };
    let goal = session::control::Goal::Bus(0, knob.clone());
    a.mapping_add(session::control::Mapping::new(from, goal))?;
    assert_eq!(a.mapped_text(Owner::PROJECT, &knob), Some("CC 20".into()));
    assert!(a.goal_name(&a.now.session.mappings[0]).contains("Tension"));
    // A knob of the pages for controllers.
    use control::remote;
    let all = remote::params(&a.now.session, 0, remote::Place::Modulators);
    assert_eq!(all.last(), Some(&knob));
    a.automate(Owner::PROJECT, knob.clone())?;
    a.curve_refresh();
    assert_eq!(auto::curves(&a.now.session, Owner::PROJECT).len(), 1);
    assert_eq!(a.view().auto.owner, "Project knobs");
    a.action(Undo)?;
    assert!(a.now.session.globals.curves.is_empty());
    Ok(())
}
#[test]
fn a_knob_of_the_project_reaches_what_plays() -> Result<()> {
    let mut a = app(Kind::Global)?;
    let (play, mut out) = Playback::simulated(&a.now.session, 0, true, RATE)?;
    a.play = Some(play);
    a.live.base = Some(a.now.session.clone());
    out.play(512, Instant::now());
    a.sway_tick();
    let before = a.live.base.clone().context("no base")?;
    a.hits = vec![BOX];
    a.press(150., 125.)?;
    a.release()?;
    let base = a.live.base.as_ref().context("no base")?;
    assert!(before.globals != base.globals && base.globals == a.now.session.globals);
    for _ in 0..40 {
        out.play(1024, Instant::now());
        a.sway_tick();
    }
    assert!((a.sway_now()[0] - 0.75).abs() < 1e-3, "{:?}", a.sway_now());
    // A pass that writes curves takes it down for the project.
    a.envelope.mode = 2;
    a.sway_knob(0.25);
    out.play(4096, Instant::now());
    a.write_tick();
    a.finish_write();
    let curves = auto::curves(&a.now.session, Owner::PROJECT);
    assert_eq!(curves[0].param, Param::Global(0));
    assert!(curves[0]
        .points
        .iter()
        .any(|p| (p.value - 0.25).abs() < 1e-3));
    Ok(())
}
#[test]
fn both_ways_of_a_pad_are_written_to_curves() -> Result<()> {
    let mut a = app(Kind::Pad)?;
    let (play, mut out) = Playback::simulated(&a.now.session, 0, true, RATE)?;
    a.play = Some(play);
    a.live.base = Some(a.now.session.clone());
    out.play(512, Instant::now());
    a.envelope.mode = 2;
    a.hits = vec![BOX];
    a.press(150., 125.)?;
    for i in 0..8 {
        a.motion(150. + 10. * i as f32, 125. + 5. * i as f32);
        out.play(4096, Instant::now());
        a.write_tick();
    }
    a.release()?;
    a.finish_write();
    let curves = auto::curves(&a.now.session, Owner::Track(0));
    assert_eq!(curves.len(), 2);
    for (k, c) in curves.iter().enumerate() {
        assert_eq!(c.param, list(&a)[0].address(k));
        let (low, high) = c
            .points
            .iter()
            .fold((1f32, 0f32), |x, p| (x.0.min(p.value), x.1.max(p.value)));
        assert!(high - low > 0.2, "{k}: {low} {high}");
    }
    Ok(())
}
#[test]
fn settings_on_cards_take_modulators_on_the_devices_tab() -> Result<()> {
    let mut a = Studio::new(None)?;
    let s = &mut a.now.session.tracks[0].lane.sound;
    s.enabled = true;
    s.insert(None, Module::new(Device_::Compressor))?;
    a.action(Action::Tab(Tab::Devices))?;
    a.tick()?;
    look(&mut a, SIZES[1]);
    let cards = |a: &Studio| -> Vec<Hit> {
        let card = |h: &&Hit| matches!(h.action, Sway(Part::Card(..)));
        a.hits.iter().filter(card).copied().collect()
    };
    // While nothing is assigned, the card opens its device.
    assert!(cards(&a).is_empty());
    a.sway_add(Kind::Vibrato)?;
    keys(&mut a, "U")?;
    see(&mut a);
    let all = cards(&a);
    assert_eq!(all.len(), 3);
    let (x, y) = middle(all[1]);
    a.press(x, y)?;
    a.motion(x, y - 62.);
    a.release()?;
    let r = list(&a)[0].routes[0].clone();
    let Sway(Part::Card(_, param)) = all[1].action else {
        unreachable!()
    };
    let to = Param::Module {
        module: 0,
        kind: Device_::Compressor,
        param,
    };
    assert_eq!((r.to, r.amount), (to.clone(), 0.4));
    a.adjust_at(x, y, -1)?;
    assert_eq!(list(&a)[0].routes[0].amount, 0.35);
    // The keys go through them as well.
    for _ in 0..40 {
        a.sway_key(Key::Target(1))?;
        if a.sway.spot.as_ref() == Some(&to) {
            break;
        }
    }
    assert_eq!(a.sway.spot, Some(to));
    a.sway_key(Key::Amount(1, false))?;
    assert_eq!(list(&a)[0].routes[0].amount, 0.4);
    keys(&mut a, "Esc")?;
    see(&mut a);
    assert!(cards(&a).is_empty());
    Ok(())
}
#[test]
fn a_button_that_puts_a_setting_back_is_no_knob() -> Result<()> {
    let mut a = Studio::new(None)?;
    let s = &mut a.now.session.tracks[0].lane.sound;
    s.enabled = true;
    s.insert(None, Module::new(Device_::Compressor))?;
    a.action(Action::Tab(Tab::Tools(6)))?;
    fresh(&mut a);
    a.sway_add(Kind::Macro)?;
    a.sway_key(Key::Assign)?;
    fresh(&mut a);
    let of = |a: &Studio, label: &str| Tool(at(a, "Value", label));
    assert!(a.sway_mark(of(&a, "Coarse")).is_some());
    assert!(a.sway_mark(of(&a, "Fine")).is_some());
    let reset = of(&a, "Reset");
    assert!(a.parameter(reset).is_some() && a.sway_mark(reset).is_none());
    Ok(())
}
#[test]
fn the_row_names_its_bus_and_adds_every_kind_by_name() -> Result<()> {
    let mut a = Studio::new(None)?;
    let bus = a.now.session.routing.add("Rhythm")?;
    a.action(Action::Tab(Tab::Mixer))?;
    look(&mut a, SIZES[1]);
    let n = a.mixer.strips.iter().position(|s| s.name == "Rhythm");
    let n = n.context("no strip")? as u16;
    click(&mut a, Strip(mixer::Part::Select(n)))?;
    see(&mut a);
    assert_eq!(a.sway_name(), "Rhythm");
    for kind in Kind::ALL {
        let mut all = commands::registry().list.iter();
        let row = all.find(|c| matches!(c.run, commands::Run::Mover(k) if k == kind));
        let row = row.context("no action")?;
        assert_eq!(row.name, format!("Add modulator: {}", kind.name()));
        a.control_command(&row.id);
        assert_eq!(a.sway_chosen().map(|m| m.kind), Some(kind));
        see(&mut a);
    }
    let all = model::all(&a.now.session, Owner::Bus(bus)).unwrap();
    assert_eq!(all.list.len(), Kind::ALL.len());
    Ok(())
}
#[test]
fn voice_control_finds_what_it_is_made_for() -> Result<()> {
    let mut a = Studio::new(None)?;
    let mut seq = session::Sequence::new(120, 1);
    let kind = audio::instruments::Kind::Polysynth;
    seq.play_with(audio::instruments::factory(kind).swap_remove(0));
    let t = session::sequence::instrument_track("Keys".into(), seq, 0, vec![])?;
    a.now.session.tracks.insert(0, t);
    a.now.track = 0;
    a.tick()?;
    a.sway_add(Kind::Voicing)?;
    let ids: Vec<_> = list(&a)[0]
        .routes
        .iter()
        .map(|r| match &r.to {
            Param::Patch { id, .. } => (id.clone(), r.output, r.amount),
            _ => unreachable!(),
        })
        .collect();
    let want = [("voice.mode", 0), ("voice.glide", 1), ("unison.detune", 2)];
    assert_eq!(ids, want.map(|(id, o)| (id.to_string(), o, 1.)));
    Ok(())
}
#[test]
fn a_sound_says_which_settings_it_moves_on_every_frame() -> Result<()> {
    let mut a = app(Kind::Signal)?;
    let owner = Owner::Track(0);
    let s = &mut a.now.session.tracks[0].lane.sound;
    s.insert(None, Module::new(Device_::Compressor))?;
    let slow = Param::Module {
        module: 0,
        kind: Device_::Compressor,
        param: 0,
    };
    let id = list(&a)[0].id;
    for to in [&Param::Volume, &slow] {
        model::assign(&mut a.now.session, owner, id, 0, to, 0.1)?;
    }
    fresh(&mut a);
    let quick: Vec<_> = a.sway_lines().iter().map(|l| l.quick).collect();
    assert_eq!(quick, [Some(true), Some(false)]);
    assert_eq!(value(&a, "Acts"), "On every frame");
    turn(&mut a, "Route", 1)?;
    assert_eq!(value(&a, "Acts"), "Every 16 frames");
    Ok(())
}
#[test]
fn every_kind_draws_at_every_size() -> Result<()> {
    for size in SIZES {
        let mut a = Studio::new(None)?;
        a.tick()?;
        for kind in Kind::ALL {
            a.sway_add(kind)?;
        }
        a.open_modulators()?;
        look(&mut a, size);
        for m in list(&a).to_vec() {
            a.sway.id = m.id;
            a.sway.step = 1;
            see(&mut a);
            let hand = m.kind.played().is_some() || m.kind.rows().is_some();
            if hand || m.kind == Kind::Global {
                let h = find(&a, Sway(Part::Picture));
                assert!(h.w > 100. && h.h > 20., "{:?} {h:?}", m.kind);
            }
            for i in 0..a.panel.tools.len() {
                find(&a, Tool(i));
            }
        }
    }
    Ok(())
}
