// SPDX-License-Identifier: GPL-3.0-or-later
use super::super::{mixer::Part as Strips, shell_tests::*, *};
use super::{Part, *};
use crate::audio::{
    plugins::{live, studio_tests::studio as plugin, tests::setup},
    simulated::Output,
    sound::{Kind, Module},
};
use crate::paint::audit;
use layout::Kind as Layout;
use session::hosted;
use std::time::Duration;

fn project() -> Result<Studio> {
    let mut a = Studio::new(None)?;
    a.now.session.tracks.truncate(4);
    a.now.session.routing.add("Echo")?;
    see(&mut a);
    Ok(a)
}
fn off(a: &Studio) -> Vec<bool> {
    let s = &a.now.session;
    let tracks = s.tracks.iter().map(|t| t.lane.rest.track);
    tracks
        .chain(s.routing.buses.iter().map(|b| b.off))
        .collect()
}
fn play(a: &mut Studio) -> Result<Output> {
    (a.looping, a.cursor) = (false, 0);
    let (p, out) = Playback::simulated(&a.now.session, 0, false, RATE)?;
    a.play = Some(p);
    a.live.base = Some(a.now.session.clone());
    Ok(out)
}

#[test]
fn tracks_and_buses_are_deactivated_by_key_and_pointer() -> Result<()> {
    let mut a = project()?;
    let mix = render(&a.now.session)?;
    let n = steps(&a);
    a.pick_tracks(vec![1, 2]);
    keys(&mut a, "Alt+Shift+D")?;
    assert_eq!(off(&a), [false, true, true, false, false]);
    assert!(a.status.starts_with("Deactivated"), "{}", a.status);
    assert!(render(&a.now.session)? != mix);
    keys(&mut a, "Alt+Shift+D")?;
    assert_eq!((off(&a), steps(&a)), (vec![false; 5], n + 2));
    assert!(render(&a.now.session)? == mix);
    // In the mixer Shift+M does it, and Shift with the mute button.
    a.layout_show(Layout::Mix)?;
    see(&mut a);
    click(&mut a, Strip(Strips::Select(4)))?;
    keys(&mut a, "Shift+M")?;
    see(&mut a);
    assert!(off(&a)[4] && a.mixer.strips[4].off && !a.mixer.strips[4].mute);
    hold(&mut a, "Shift");
    click(&mut a, Strip(Strips::Mute(4)))?;
    click(&mut a, Mute(0))?;
    hold(&mut a, "");
    assert_eq!(off(&a), [true, false, false, false, false]);
    assert!(!a.now.session.tracks[0].lane.mute);
    // The inspector says so.
    see(&mut a);
    let row = a.inspector.rows.iter().find(|r| r.field == Field::Active);
    assert_eq!(row.context("no row")?.value, "Off");
    keys(&mut a, "Ctrl+Z")?;
    assert_eq!(off(&a), [false; 5]);
    // Not while a take is recorded, which would lose what it goes to.
    a.playing.on = true;
    a.midi_record()?;
    assert!(a.midi_recording() && key(&mut a, "Shift+M").is_err());
    Ok(())
}
#[test]
fn nothing_is_recorded_onto_a_deactivated_track() -> Result<()> {
    let mut a = project()?;
    a.now.session.tracks[0].lane.rest.track = true;
    a.now.track = 0;
    a.live.armed = vec![true];
    for said in [a.toggle_record(), a.take_all(false), a.recordable(0)] {
        let said = said.unwrap_err().to_string();
        assert!(said.contains("is deactivated. Reactivate it"), "{said}");
    }
    assert!(!a.recording() && a.live.take.is_none());
    Ok(())
}
#[test]
fn single_devices_are_deactivated_where_the_focus_is() -> Result<()> {
    let mut a = project()?;
    let l = &mut a.now.session.tracks[0].lane;
    l.sound = Default::default();
    l.sound.enabled = true;
    l.sound.insert(None, Module::new(Kind::Eq))?;
    l.sound.insert(Some(0), Module::new(Kind::Reverb))?;
    a.now.track = 0;
    a.open_device(1)?;
    a.refresh_tools(740.);
    keys(&mut a, "Alt+Shift+J")?;
    let states = |a: &Studio| {
        let all = a.now.session.tracks[0].lane.sound.modules.iter();
        all.map(|m| (m.on, m.off)).collect::<Vec<_>>()
    };
    assert_eq!(states(&a), [(true, false), (true, true)]);
    // Its insert in the mixer takes the same.
    a.layout_show(Layout::Mix)?;
    see(&mut a);
    let strip = &a.mixer.strips[0];
    let at = strip
        .inserts
        .iter()
        .position(|x| x.off)
        .context("no insert")?;
    click(&mut a, Strip(Strips::Select(0)))?;
    a.mixer.spot = mixer::Spot::Insert(at);
    keys(&mut a, "Shift+B")?;
    assert_eq!(states(&a), [(true, false); 2]);
    // The bypass is another switch, and neither changes the other.
    keys(&mut a, "B")?;
    a.mixer.spot = mixer::Spot::Insert(at);
    keys(&mut a, "Shift+B Shift+B")?;
    assert_eq!(states(&a), [(true, false), (false, false)]);
    Ok(())
}
#[test]
fn clips_and_slots_are_left_out_and_come_back() -> Result<()> {
    let mut a = project()?;
    let clip = |a: &Studio, j: usize| a.now.session.tracks[1].lane.clips[j].off;
    a.pick_clips(vec![(1, 0)]);
    a.clips_turn_here()?;
    see(&mut a);
    assert!(clip(&a, 0));
    a.clips_turn_here()?;
    assert!(!clip(&a, 0));
    // Shift+M on the clips of the arrangement.
    a.layout_show(Layout::Arrange)?;
    a.pick_clips(vec![(1, 0)]);
    a.arrange.focus = true;
    a.arrange.on = arrange::On::Clips;
    keys(&mut a, "Shift+M")?;
    assert!(clip(&a, 0), "{}", a.status);
    // A slot in the launcher, also while others play.
    let mut a = project()?;
    a.now.session.set_slot(0, 0, Some(0))?;
    a.action(Tab(Tab::Tools(9)))?;
    see(&mut a);
    (a.live.slot, a.live.head) = (0, false);
    keys(&mut a, "M")?;
    assert!(
        a.now.session.tracks[0].lane.slot(0).unwrap().off,
        "{}",
        a.status
    );
    see(&mut a);
    let mut out = play(&mut a)?;
    a.live.running = true;
    keys(&mut a, "M")?;
    assert!(!a.now.session.tracks[0].lane.slot(0).unwrap().off);
    out.play(512, Instant::now());
    Ok(())
}
/// Its process ends, and all that it was set to is there when it returns.
#[test]
fn a_deactivated_plugin_ends_and_returns_with_its_state() -> Result<()> {
    let _dir = setup();
    let mut a = project()?;
    let seat = hosted::insert(&mut a.now.session, Owner::Track(0), plugin("hand"), None)?;
    a.now.session.settle_plugins();
    let uid = a.now.session.plugin(seat).unwrap().uid();
    let mut out = play(&mut a)?;
    let turn = |a: &mut Studio, out: &mut Output, done: &dyn Fn(&Studio) -> bool| -> Result<()> {
        let end = Instant::now() + Duration::from_secs(30);
        while !done(a) {
            assert!(Instant::now() < end, "{}", a.status);
            out.play(512, Instant::now());
            a.tick()?;
            std::thread::sleep(Duration::from_millis(2));
        }
        Ok(())
    };
    a.tick()?;
    // A knob in its own window, which nobody has saved yet.
    let i = live::find(uid).context("not running")?;
    i.set(1000, 1.);
    let knob = |a: &Studio| {
        let p = a.now.session.plugin(seat).unwrap().params();
        p.iter().find(|p| p.id == 1001).unwrap().value
    };
    turn(&mut a, &mut out, &|a| knob(a) == 5.9)?;
    drop(i);
    a.now.track = 0;
    a.pick_tracks(vec![0]);
    a.strips_turn_here()?;
    let kept = a.now.session.plugin(seat).unwrap().clone();
    assert_eq!(knob(&a), 5.9);
    turn(&mut a, &mut out, &|_| live::find(uid).is_none())?;
    // It stays away, whatever page looks at it.
    a.open_plugins()?;
    a.refresh_tools(740.);
    for _ in 0..20 {
        a.tick()?;
        out.play(512, Instant::now());
    }
    assert!(live::find(uid).is_none());
    a.strips_turn_here()?;
    let back = a.now.session.plugin(seat).unwrap();
    assert!(back.params() == kept.params());
    assert!(back.state().bytes()? == kept.state().bytes()?);
    turn(&mut a, &mut out, &|_| live::find(uid).is_some())?;
    // Only the plug-in this time.
    let part = Part::Module(match seat.spot {
        Spot::Module(id) => id,
        _ => panic!("not among the devices"),
    });
    a.part_turn(Owner::Track(0), part)?;
    assert!(a.seat_off(seat));
    turn(&mut a, &mut out, &|_| live::find(uid).is_none())?;
    a.part_turn(Owner::Track(0), part)?;
    turn(&mut a, &mut out, &|_| live::find(uid).is_some())
}

/// The cards of the Devices tab tell which device is out of the work.
#[test]
fn cards_of_deactivated_devices_say_so() -> Result<()> {
    let mut a = project()?;
    let id = {
        let p = &mut a.now.session.tracks[0].lane.sound;
        (p.enabled, p.modules) = (true, vec![Module::new(Kind::Lowpass)]);
        p.modules[0].id
    };
    a.action(Select(0))?;
    a.action(Tab(crate::bridge::Tab::Devices))?;
    let said = |a: &mut Studio| {
        see(a);
        audit::begin();
        see(a);
        let count =
            |all: Vec<(String, u32, f32)>| all.iter().filter(|t| t.0 == "Deactivated").count();
        count(audit::end())
    };
    let before = said(&mut a);
    a.part_turn(Owner::Track(0), Part::Module(id))?;
    assert_eq!(said(&mut a), before + 1);
    a.part_turn(Owner::Track(0), Part::Module(id))?;
    assert_eq!(said(&mut a), before);
    // What is in it rests with it, and its card says so too. The list of
    // devices, there as soon as one holds others, names the one turned off.
    a.now.session.tracks[0].lane.chain.clear();
    let l = &mut a.now.session.tracks[0].lane.sound;
    let mut echo = Module::new(Kind::Echo);
    echo.chains = vec![vec![Module::new(Kind::Lowpass)], vec![]];
    echo.chains[0][0].id = 1;
    l.modules = vec![echo];
    a.tidy();
    let sound = &a.now.session.tracks[0].lane.sound;
    let (id, inner) = (sound.modules[0].id, sound.modules[0].chains[0][0].id);
    assert_eq!(said(&mut a), before);
    a.part_turn(Owner::Track(0), Part::Module(id))?;
    assert_eq!(said(&mut a), before + 3);
    let l = &a.now.session.tracks[0].lane;
    assert!(l.module_rests(id) && l.module_rests(inner));
    a.part_turn(Owner::Track(0), Part::Module(id))?;
    a.part_turn(Owner::Track(0), Part::Module(inner))?;
    assert_eq!(said(&mut a), before + 2);
    let l = &a.now.session.tracks[0].lane;
    assert!(!l.module_rests(id) && l.module_rests(inner));
    // A container's card tells which of its layers rest: here, in the list of
    // devices and on the layer's own card.
    let l = &mut a.now.session.tracks[0].lane.sound;
    let mut layers = Module::new(Kind::Layers);
    layers.chains = vec![vec![Module::new(Kind::Layer), Module::new(Kind::Layer)]];
    (1..)
        .zip(&mut layers.chains[0])
        .for_each(|(id, l)| l.id = id);
    l.modules = vec![layers];
    a.tidy();
    let second = a.now.session.tracks[0].lane.sound.modules[0].chains[0][1].id;
    let before = said(&mut a);
    a.part_turn(Owner::Track(0), Part::Module(second))?;
    assert_eq!(said(&mut a), before + 3);
    Ok(())
}
