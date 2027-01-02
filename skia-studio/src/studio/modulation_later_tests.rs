// SPDX-License-Identifier: GPL-3.0-or-later
//! The later kinds on their page, in the row and on cards, by keys and pointer.
use super::*;
use crate::{
    audio::{
        modulation::kinds,
        sound::{Kind as Device_, Module},
    },
    session::notefx::{self, Kind as Fx_},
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
    press(a, if d > 0 { "Enter" } else { "Shift+Enter" })?;
    super::shell_tests::go_on(a)?;
    fresh(a);
    Ok(())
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
    press(&mut a, "Shift+N")?;
    assert_eq!(list(&a)[0], base);
    turn(&mut a, "Add point or remove", 1)?;
    turn(&mut a, "Add point or remove", -1)?;
    assert_eq!(list(&a)[0], base);
    press(&mut a, "Shift+N")?;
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
    assert_eq!(value(&a, "Knob"), "1, Tension");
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
    // The cards follow what is chosen in the list beside them.
    a.tree_enter()?;
    for _ in 0..8 {
        a.tree_move(1, false)?;
        if a.chosen_card() == Some(0) {
            break;
        }
    }
    see(&mut a);
    assert!(a
        .hits
        .iter()
        .any(|h| h.action == Action::Device(device::Part::Open(0))));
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
    a.sound.page = 0;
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
/// Going through the kinds by key gives voice control the same routes, and
/// takes them away again with it.
#[test]
fn voice_control_by_key_finds_the_same_and_leaves_nothing_behind() -> Result<()> {
    let mut a = Studio::new(None)?;
    let mut seq = session::Sequence::new(120, 1);
    let kind = audio::instruments::Kind::Polysynth;
    seq.play_with(audio::instruments::factory(kind).swap_remove(0));
    let t = session::sequence::instrument_track("Keys".into(), seq, 0, vec![])?;
    a.now.session.tracks.insert(0, t);
    a.now.track = 0;
    a.tick()?;
    a.sway_add(Kind::Voicing)?;
    let routes = |a: &Studio| -> Vec<(Param, u8, f32)> {
        let all = &list(a)[0].routes;
        all.iter()
            .map(|r| (r.to.clone(), r.output, r.amount))
            .collect()
    };
    let by_name = routes(&a);
    assert_eq!(by_name.len(), 3);
    // On to the next kind, and back.
    press(&mut a, "D")?;
    assert_ne!(list(&a)[0].kind, Kind::Voicing);
    assert_eq!(routes(&a), []);
    press(&mut a, "Shift+D")?;
    assert_eq!((list(&a)[0].kind, routes(&a)), (Kind::Voicing, by_name));
    // What was assigned or changed by hand is nobody else's to remove.
    let (id, first) = (list(&a)[0].id, list(&a)[0].routes[0].to.clone());
    let owner = Owner::Track(0);
    model::assign(&mut a.now.session, owner, id, 0, &first, 0.5)?;
    model::assign(&mut a.now.session, owner, id, 0, &Param::Volume, 1.)?;
    press(&mut a, "D")?;
    assert_eq!(routes(&a), [(first, 0, 0.5), (Param::Volume, 0, 1.)]);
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
fn note_device(kind: Fx_) -> notefx::Device {
    let mut d = notefx::Device::new(kind);
    d.pattern();
    d
}
/// Every instrument with all of its sounds, every device, note effect, hosted
/// plug-in and module of a patch, on tracks and on a bus.
fn all_devices() -> Result<Session> {
    use crate::session::{sequence::instrument_track, sequence_track, Instrument, Sequence, Voice};
    use audio::instruments::{percussion, Kind as I, Patch, Zone, ENGINES};
    let mut s = Session::default();
    let mut tracks = vec![];
    let mut play = |p: Patch| -> Result<()> {
        let mut seq = Sequence::new(120, 1);
        let bank = match p.kind {
            I::Sampler => vec![session::bank::keep(&vec![0.1; 20_000])?],
            _ => vec![],
        };
        let name = format!("{:?}", p.kind);
        seq.play_with(p);
        tracks.push(instrument_track(name, seq, 0, bank)?);
        Ok(())
    };
    for kind in I::ALL {
        let mut p = Patch::new(kind);
        match kind {
            I::Sampler => {
                p.zones = (0..3)
                    .map(|_| Zone::new("a".into(), 0, 10_000, 60))
                    .collect();
            }
            // Every sound a pad can have, each with knobs of its own.
            I::Drums => {
                for pad in 1..ENGINES.len() {
                    p.set(&format!("pad{:02}.engine", pad), pad as f32);
                }
                for m in 1..percussion::NAMES.len() {
                    p.dress(20 + m, m);
                }
            }
            I::Drum => {
                for m in 1..percussion::NAMES.len() {
                    let mut p = p.clone();
                    p.dress_alone(m);
                    play(p)?;
                }
                continue;
            }
            _ => {}
        }
        play(p)?;
    }
    for older in [Instrument::Synth, Instrument::Drums, Instrument::Sampler] {
        let mut seq = Sequence::new(120, 1);
        seq.instrument = older;
        let mut source = vec![];
        if older == Instrument::Sampler {
            seq.sample = Some(session::Sample {
                len: 4_000,
                root: 60,
            });
            source = vec![0.1f32; 8_000];
        }
        let t = sequence_track("Older".into(), seq, Voice::Saw, 0, &source)?;
        tracks.push(t);
    }
    s.tracks = tracks;
    let bus = s.routing.add("Bus")?;
    for (i, kind) in Device_::ALL.into_iter().enumerate() {
        let last = |p: &audio::sound::Patch| p.len().checked_sub(1);
        let p = &mut s.tracks[i / 30].lane.sound;
        p.insert(last(p), Module::new(kind))?;
        if i % 2 == 0 && i < 60 {
            let p = &mut s.routing.buses[0].effects;
            p.insert(last(p), Module::new(kind))?;
        }
    }
    // Every note effect, and every module that a patch of notes can have.
    let keys = s.tracks[0].lane.sequence.as_mut().context("no notes")?;
    keys.fx.0 = Fx_::ALL.map(note_device).into();
    let mut modules = audio::modular::Patch::notes();
    for kind in audio::modular::Kind::ALL {
        let mut more = modules.clone();
        more.add(audio::modular::Node::new(*kind))?;
        if notefx::Program::new(more.clone()).is_ok() {
            modules = more;
        }
    }
    assert!(modules.nodes.len() > 60, "{}", modules.nodes.len());
    keys.fx.0.push(notefx::Device {
        patch: Some(notefx::Program::new(modules)?),
        ..notefx::Device::new(Fx_::Patch)
    });
    // Hosted plug-ins in every place that takes one.
    let hosted = |name: &str, instrument: bool| {
        let param = |id: u32| audio::plugins::Param {
            id,
            name: format!("Knob {id}"),
            max: 10.,
            steps: id % 3,
            // One with steps stands on one of them.
            value: if id.is_multiple_of(3) {
                1. + id as f64
            } else {
                10.
            },
            ..Default::default()
        };
        audio::plugins::Plugin::received(
            format!("/opt/plug-ins/{name}.clap").into(),
            format!("com.example.{name}"),
            name.into(),
            (1..6).map(param).collect(),
            &[1, 2, 3],
            instrument,
        )
    };
    let l = &mut s.tracks[1].lane;
    for name in ["Harp", "Echoes"] {
        let plugin = hosted(name, true)?;
        l.players.push(session::hosted::Player {
            plugin,
            on: true,
            off: false,
        });
    }
    let l = &mut s.tracks[2].lane;
    // Switched off, so that the track's own instrument still plays.
    (l.plugin, l.bypass) = (Some(hosted("Synth", true)?), true);
    for p in [&mut s.tracks[4].lane.sound, &mut s.routing.buses[0].effects] {
        p.enabled = true;
        let last = p.len().checked_sub(1);
        p.insert(last, Module::host(hosted("Squeeze", false)?))?;
    }
    let l = &mut s.tracks[0].lane;
    for kind in audio::modular::Kind::ALL {
        l.modular.add(audio::modular::Node::new(*kind))?;
    }
    l.chain = [Fx::Filter, Fx::Drive, Fx::Delay]
        .map(session::Device::new)
        .into();
    l.fx = Fx::Filter;
    l.midi.output = Some(session::control::Output {
        controls: vec![(1, 20), (74, 100)],
        ..Default::default()
    });
    l.routing.sends = vec![routing::Send {
        bus,
        level: 0.5,
        pre: false,
    }];
    for owner in [Owner::Track(0), Owner::Bus(bus)] {
        for kind in Kind::ALL {
            let all = model::all_mut(&mut s, owner).unwrap();
            let id = all.add(Modulator::new(kind, Home::Track))?;
            model::assign(&mut s, owner, id, 0, &Param::Volume, 0.1)?;
        }
    }
    Ok(s)
}
/// A track with every kind of instrument container. In their chains is what
/// the tracks of that session have, and in one of them is another container.
fn containers(from: &Session) -> Result<Session> {
    use audio::instruments::{Kind as I, Patch};
    use session::{
        rig::{Kind as Rigs, Rig},
        sequence::{instrument_track, sequence_track, Sequence},
        Voice,
    };
    let mut s = Session::default();
    let mut chains = from.tracks.iter().cycle().map(|t| {
        let mut l = session::Lane::cell(t.lane.name.clone());
        let q = t.sequence()?;
        l.sequence = Some(Sequence { notes: vec![], ..q });
        (l.voice, l.plugin) = (t.lane.voice, t.lane.plugin.clone());
        (l.bypass, l.players) = (t.lane.bypass, t.lane.players.clone());
        (l.sound, l.modular) = (t.lane.sound.clone(), t.lane.modular.clone());
        l.modulation.add(Modulator::new(Kind::Lfo, Home::Track))?;
        Ok::<_, anyhow::Error>(l)
    });
    for kind in Rigs::ALL {
        let mut p = Patch::new(I::Drums);
        p.set("pad01.engine", 1.);
        let mut seq = Sequence::new(120, 1);
        // Most take the place of the instrument, which has gone into a chain.
        let name = kind.name().to_string();
        let mut t = if kind.beside() {
            seq.play_with(p);
            instrument_track(name, seq, 0, vec![])?
        } else {
            sequence_track(name, seq, Voice::Saw, 0, &[])?
        };
        let mut rig = Rig::new(kind);
        rig.cells.clear();
        for i in 0..(*kind.room().start()).max(2).min(*kind.room().end()) {
            let id = rig.add(chains.next().context("no chain")??);
            let c = rig.cell_mut(id).context("no chain")?;
            c.pad = (kind == Rigs::Pads).then_some(i as u8);
            if (kind, i) == (Rigs::Selector, 1) {
                let mut inner = Rig::new(Rigs::Layers);
                inner.cells.clear();
                inner.add(session::Lane::cell("Inside".into()));
                c.lane.rig = Some(Box::new(inner));
            }
        }
        t.bank = vec![from
            .tracks
            .iter()
            .find_map(|t| t.bank.first())
            .context("no sound")?
            .clone()];
        t.lane.rig = Some(Box::new(rig));
        assert!(t.lane.rig.as_ref().unwrap().valid(), "{kind:?}");
        s.tracks.push(t);
    }
    Ok(s)
}
/// A new setting has to be known in several places. This finds the one that
/// was forgotten.
#[test]
fn every_setting_of_every_instrument_and_device_is_known_everywhere() -> Result<()> {
    let s = all_devices()?;
    known_everywhere(&s)?;
    // The same devices in chains, where the way to each is part of the address.
    known_everywhere(&containers(&s)?)
}
fn known_everywhere(s: &Session) -> Result<()> {
    use crate::session::interchange::rack;
    use control::remote::{self, Place};
    let tracks = (0..s.tracks.len()).map(Owner::Track);
    let buses = s.routing.buses.iter().map(|b| Owner::Bus(b.id));
    let (mut seen, mut voiced) = (0, 0);
    for owner in tracks.chain(buses).chain([Owner::PROJECT]) {
        let track = match owner {
            Owner::Track(i) => Some(i),
            _ => None,
        };
        let lane = track.map(|i| &s.tracks[i].lane);
        let mut all = auto::list(s, owner);
        // One of a kind, however long the list is.
        let unique: std::collections::HashSet<_> = all.iter().map(|p| format!("{p:?}")).collect();
        assert_eq!(unique.len(), all.len(), "{owner:?}");
        if let Some(patch) = lane.and_then(|l| l.sequence.as_ref()?.patch.as_ref()) {
            // Nothing in a layout is left out, but for pads and knobs that do
            // nothing.
            let layout = patch.kind.layout();
            for i in 0..layout.len() {
                let (kind, id) = (patch.kind, layout.id(i));
                let silent = match audio::instruments::pad_at(kind, i) {
                    Some((pad, k)) => {
                        let knob = audio::instruments::knob_at(k);
                        let knob = knob.map(|k| patch.pad_knobs(pad)[k]);
                        patch.pad_name(pad).is_none() || knob == Some("-")
                    }
                    None => patch.knob_name(i) == Some("-"),
                };
                let known = all.contains(&Param::Patch {
                    kind,
                    id: id.clone(),
                });
                assert_eq!(known, !silent, "{kind:?} {id} has no address");
            }
        }
        let units: Vec<rack::Unit> = match owner {
            Owner::Track(i) => {
                let mut all: Vec<_> = rack::of_lane(&s.tracks[i], true);
                all.retain(|u| {
                    !matches!(
                        u.0,
                        rack::Unit::Motion | rack::Unit::Room | rack::Unit::Sidechain
                    )
                });
                let more = [rack::Unit::Motion, rack::Unit::Room, rack::Unit::Sidechain];
                all.into_iter().map(|u| u.0).chain(more).collect()
            }
            Owner::PROJECT => vec![],
            _ => vec![
                rack::Unit::Sound,
                rack::Unit::Sidechain,
                rack::Unit::Modulators,
            ],
        };
        let units: Vec<_> = units.iter().map(|u| rack::params(s, owner, *u)).collect();
        let places: Vec<(Place, Vec<Param>)> = match track {
            Some(i) => {
                let all = remote::places(&s.tracks[i].lane).into_iter();
                all.map(|(p, _)| (p, remote::params(s, i, p))).collect()
            }
            None => vec![],
        };
        // Every chain has homes of its own.
        let ways = lane.map_or(vec![], |l| l.walk().iter().map(|w| w.0).collect());
        let ways = [session::rig::Way::default()].into_iter().chain(ways);
        let homes: Vec<_> = ways.map(|w| (w, model::homes_in(s, owner, w))).collect();
        if lane.is_some_and(|l| l.sequence.as_ref().is_some_and(|q| q.patch.is_some())) {
            all.extend(auto::Place::ALL.map(Param::Voice));
        }
        for p in all {
            let what = format!("{owner:?} {p:?}");
            let whole = matches!(p, Param::Voice(_));
            let info = auto::info(s, owner, &p);
            let info = info.with_context(|| format!("{what} has no description"))?;
            assert!(!info.name.trim().is_empty(), "{what} has no name");
            let v = auto::read(s, owner, &p);
            let v = v.with_context(|| format!("{what} cannot be read"))?;
            assert!((0. ..=1.).contains(&v), "{what}: {v}");
            if !whole {
                let mut other = s.clone();
                auto::write(&mut other, owner, &p, v).with_context(|| what.clone())?;
                let again = auto::read(&other, owner, &p).unwrap_or(-1.);
                assert!((again - v).abs() < 0.02, "{what}: {v} became {again}");
            }
            // Files name it.
            let text = serde_json::to_string(&p)?;
            assert!(serde_json::from_str::<Param>(&text)? == p, "{what}");
            seen += 1;
            if owner == Owner::PROJECT {
                continue;
            }
            // One device of an exchange file has it, unless the mixer does.
            let mixer = p.strip() && !matches!(p, Param::Room | Param::Sidechain(_));
            let count = units.iter().filter(|u| u.contains(&p)).count();
            assert_eq!(count, usize::from(!mixer && !whole), "{what} in files");
            // One set of remote controls has it, unless it is of no device.
            let loose = p.strip() || p.envelope() || whole;
            let loose = loose
                || matches!(
                    p,
                    Param::Tremolo
                        | Param::AutoPan
                        | Param::Macro(_)
                        | Param::Insert { device: 0, .. }
                );
            let count = places.iter().filter(|x| x.1.contains(&p)).count();
            let want = usize::from(track.is_some() && !loose);
            assert_eq!(count, want, "{what} on remote controls");
            // A modulator has it at home, unless nothing can move it.
            let own = p.inmost();
            let own = matches!(own, Param::Modulator { .. } | Param::Route { .. });
            if own || model::refusal(s, owner, &p).is_some() {
                continue;
            }
            let (mut way, mut own) = (session::rig::Way::default(), &p);
            while let Param::Within { cell, param } = own {
                (way, own) = (way.then(*cell), param);
            }
            let (_, homes) = homes.iter().find(|h| h.0 == way).context("no such chain")?;
            let mut mine = homes.iter().filter(|h| beside(h.0, own));
            let home = mine.next().with_context(|| format!("{what} has no home"))?;
            if let Some(l) = lane.and_then(|l| l.within(way.path())) {
                assert!(model::stands(l, home.0), "{what}");
            }
            voiced += usize::from(model::per_voice(&p));
        }
    }
    assert!(seen > 3_000 && voiced > 1_000, "{seen} {voiced}");
    Ok(())
}
/// What the page says about a route is what the voices do.
#[test]
fn new_instruments_say_which_settings_follow_every_frame() -> Result<()> {
    use audio::instruments::Kind as I;
    let s = all_devices()?;
    let mut quick = vec![];
    for (i, t) in s.tracks.iter().enumerate() {
        let patch = t.lane.sequence.as_ref().and_then(|q| q.patch.as_ref());
        let Some(kind) = patch.map(|p| p.kind) else {
            continue;
        };
        let mut a = Studio::new(None)?;
        a.now.session = s.clone();
        a.now.track = i;
        a.tick()?;
        a.sway_add(Kind::Signal)?;
        a.open_modulators()?;
        let id = a.sway_id().context("none")?;
        let owner = Owner::Track(i);
        let mut to: Vec<Param> = auto::Place::ALL.map(Param::Voice).into();
        for id in [
            "filter.cutoff",
            "motion.position",
            "motion.speed",
            "hit.tune",
        ] {
            let id = id.to_string();
            if kind.layout().find(&id).is_some() {
                to.push(Param::Patch { kind, id });
            }
        }
        for p in &to {
            model::assign(&mut a.now.session, owner, id, 0, p, 0.1)?;
        }
        fresh(&mut a);
        let lines = a.sway_lines();
        assert_eq!(lines.len(), to.len());
        for (line, p) in lines.iter().zip(&to) {
            let fast = match p {
                Param::Patch { id, .. } => id == "filter.cutoff",
                _ => true,
            };
            assert_eq!(line.quick, Some(fast), "{kind:?} {p:?}");
            a.sway.route = line.id;
            fresh(&mut a);
            let how = ["Every 16 frames", "On every frame"][usize::from(fast)];
            assert_eq!(value(&a, "Acts"), how, "{kind:?} {p:?}");
        }
        quick.push(kind);
    }
    assert!(I::ALL.iter().all(|k| quick.contains(k)));
    // Voice control goes to what these two have of it.
    for kind in [I::Sampler, I::Drum] {
        let mut a = Studio::new(None)?;
        a.now.session = s.clone();
        a.now.track = quick.iter().position(|k| *k == kind).context("none")?;
        a.tick()?;
        a.sway_add(Kind::Voicing)?;
        let routes = &a.sway_chosen().context("none")?.routes;
        let to: Vec<_> = routes.iter().map(|r| (r.to.clone(), r.output)).collect();
        let of = |id: &str| Param::Patch {
            kind,
            id: id.into(),
        };
        assert_eq!(to, [(of("voice.mode"), 0), (of("voice.glide"), 1)]);
    }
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
            let rows = m.kind.rows().is_some() || m.kind.points().is_some();
            let hand = m.kind.played().is_some() || rows;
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

#[test]
fn a_route_to_a_phase_can_go_on_around_its_ends() -> Result<()> {
    let mut a = app(Kind::Lfo)?;
    a.sway_add(Kind::Macro)?;
    fresh(&mut a);
    let to = |name: &str| Param::Modulator {
        modulator: list(&a)[0].id,
        kind: Kind::Lfo,
        param: Kind::Lfo
            .specs()
            .iter()
            .position(|s| s.name == name)
            .unwrap() as u8,
    };
    let (phase, rate) = (to("Phase"), to("Rate"));
    let owner = a.sway_owner().unwrap();
    let command = commands::index("modulator.around");
    // Nothing is moved yet, and then something whose ends are apart.
    let missing = |a: &Studio| !a.panel.tools.iter().any(|t| t.label == "Past the end");
    assert!(missing(&a) && a.perform(command).is_err());
    a.sway_turn(owner, &rate, 0.2)?;
    fresh(&mut a);
    assert!(missing(&a) && a.perform(command).is_err());
    a.sway_unassign(owner, &rate)?;
    a.sway_turn(owner, &phase, 0.2)?;
    fresh(&mut a);
    assert_eq!(value(&a, "Past the end"), "Stops");
    // By its control, by its command, and back by an undo.
    let around = |a: &Studio| list(a)[1].routes[0].around;
    turn(&mut a, "Past the end", 1)?;
    assert!(around(&a) && value(&a, "Past the end") == "Comes round");
    a.perform(command)?;
    fresh(&mut a);
    assert!(!around(&a) && value(&a, "Past the end") == "Stops");
    a.action(Undo)?;
    assert!(around(&a));
    // It is saved, and only where it is on.
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("Round.tcs");
    a.now.session.save(&file, false)?;
    let b = Studio::new(Some(&file))?;
    assert!(around(&b));
    let text = |a: &Studio| serde_json::to_string(&a.now.session.tracks[0].lane.modulation);
    assert!(text(&a)?.contains("around"));
    a.action(Undo)?;
    assert!(!around(&a) && !text(&a)?.contains("around"));
    Ok(())
}

/// The spreads of a stack are chosen by keys. The picture can be drawn in where
/// there is something to draw, and says so everywhere else.
#[test]
fn a_stack_has_twelve_spreads_and_two_that_are_drawn() -> Result<()> {
    use crate::audio::modulation::spreads;
    let mut a = app(Kind::Stack)?;
    let labels = |a: &Studio| -> Vec<String> {
        let all = a.panel.tools.iter().map(|t| t.label.clone());
        all.filter(|l| ["Voice", "Point", "Exponent", "Points"].contains(&l.as_str()))
            .collect()
    };
    assert_eq!((a.sway_stack(), labels(&a)), (8, ["Exponent", "Points", "Voice"].map(String::from).to_vec()));
    for (i, name) in spreads::NAMES.iter().enumerate() {
        assert_eq!(value(&a, "Spread"), *name);
        look(&mut a, SIZES[0]);
        let own = list(&a)[0].clone();
        let steps = a.undo.len();
        let h = find(&a, Sway(Part::Picture));
        let hit = a.press(h.x + h.w * 0.4, h.y + h.h * 0.2);
        a.release()?;
        let free = [spreads::AMOUNTS, spreads::CURVE].contains(&i);
        assert_eq!(list(&a)[0] != own, free, "{name}");
        assert_eq!(a.undo.len() - steps, usize::from(free), "{name}");
        if !free {
            let why = hit.err().map_or(a.status.clone(), |e| e.to_string());
            assert!(why.contains("Drawn curve"), "{name}: {why}");
            assert_eq!(stacked(&own, 8).len(), 8);
        }
        fresh(&mut a);
        let point = labels(&a).iter().any(|l| l == "Point");
        assert_eq!(point, i == spreads::CURVE, "{name}");
        if i + 1 < spreads::NAMES.len() {
            turn(&mut a, "Spread", 1)?;
        }
    }
    Ok(())
}

/// The curve over the keys by its controls, its commands and the pointer.
#[test]
fn keys_have_a_curve_that_is_laid_out_and_drawn() -> Result<()> {
    use crate::audio::modulation::keyed::LAYOUTS;
    let mut a = app(Kind::Key)?;
    assert_eq!((value(&a, "Begin with"), value(&a, "Value from")), ("None".into(), "Centre and span".into()));
    for size in SIZES {
        look(&mut a, size);
    }
    // Nothing can be drawn into the line of centre and span.
    let picture = |a: &mut Studio| {
        look(a, SIZES[0]);
        find(a, Sway(Part::Picture))
    };
    let h = picture(&mut a);
    let why = a.press(h.x + h.w * 0.4, h.y + h.h * 0.2).unwrap_err();
    assert!(why.to_string().contains("Drawn curve"), "{why}");
    a.release()?;
    let steps = a.undo.len();
    for (i, id) in ["line", "split", "octaves"].iter().enumerate() {
        a.perform(commands::index(&format!("modulator.keys-{id}")))?;
        fresh(&mut a);
        assert_eq!(value(&a, "Begin with"), LAYOUTS[i]);
        assert_eq!(a.undo.len(), steps + i + 1);
        for size in SIZES {
            look(&mut a, size);
        }
    }
    turn(&mut a, "Begin with", 1)?;
    assert_eq!(value(&a, "Begin with"), LAYOUTS[0]);
    // A click adds a point on a key, and says which one that is.
    let h = picture(&mut a);
    a.press(h.x + h.w * 0.5, h.y + h.h * 0.25)?;
    a.release()?;
    fresh(&mut a);
    let m = list(&a)[0].clone();
    assert_eq!((m.used(), value(&a, "Begin with")), (3, "Your own".into()));
    let key = m.point(1)[0] * 127.;
    assert!((key - key.round()).abs() < 1e-4 && (key - 64.).abs() < 4., "{key}");
    let named = value(&a, "Place");
    turn(&mut a, "Place", 1)?;
    assert!(value(&a, "Place") != named);
    assert!((list(&a)[0].point(1)[0] * 127. - key - 1.).abs() < 1e-4);
    // Another kind has no such thing.
    a.sway_edit(|all| {
        all.list[0] = Modulator { id: all.list[0].id, ..Modulator::new(Kind::Lfo, Home::Track) };
        Ok(())
    })?;
    fresh(&mut a);
    assert!(a.perform(commands::index("modulator.keys-line")).is_err());
    Ok(())
}
/// The crossfader by its picture, and the polynomial by typing.
#[test]
fn a_crossfader_is_dragged_and_a_polynomial_is_typed() -> Result<()> {
    let mut a = app(Kind::Fader)?;
    for law in 0..3 {
        assert_eq!(list(&a)[0].param(1), law as f32);
        for size in SIZES {
            look(&mut a, size);
        }
        turn(&mut a, "Law", 1)?;
    }
    look(&mut a, SIZES[0]);
    let steps = a.undo.len();
    let h = find(&a, Sway(Part::Picture));
    a.press(h.x + h.w * 0.25, h.y + h.h * 0.5)?;
    a.motion(h.x + h.w * 0.75, h.y + h.h * 0.2);
    a.release()?;
    assert!((list(&a)[0].param(0) - 0.75).abs() < 0.01);
    assert_eq!(a.undo.len(), steps + 1);
    look(&mut a, SIZES[0]);
    a.secondary(h.x + h.w * 0.25, h.y + h.h * 0.5)?;
    assert_eq!(list(&a)[0].param(0), 0.5);

    let mut a = app(Kind::Formula)?;
    let run = commands::index("modulator.numbers");
    for size in SIZES {
        look(&mut a, size);
    }
    let steps = a.undo.len();
    let say = |a: &mut Studio, text: &str| {
        a.perform(run)?;
        assert!(a.entering());
        a.type_text(text)?;
        press(a, "Enter")
    };
    say(&mut a, "0  5 0, -20 0 16")?;
    assert_eq!(list(&a)[0].params[3..], [0., 5., 0., -20., 0., 16.]);
    assert_eq!(a.undo.len(), steps + 1);
    for size in SIZES {
        look(&mut a, size);
    }
    say(&mut a, "0,5; -1.25")?;
    assert_eq!(list(&a)[0].params[3..], [0.5, -1.25, 0., 0., 0., 0.]);
    // What cannot be meant is refused, and stays there for another try.
    for wrong in ["1 two", "1 2 3 4 5 6 7", "40", "nan", ";"] {
        assert!(say(&mut a, wrong).is_err(), "{wrong}");
        assert!(a.entering());
        press(&mut a, "Esc")?;
    }
    assert_eq!(a.undo.len(), steps + 2);
    // The same from the control on the page.
    fresh(&mut a);
    turn(&mut a, "All numbers", 1)?;
    assert!(a.entering());
    press(&mut a, "Esc")?;
    Ok(())
}
