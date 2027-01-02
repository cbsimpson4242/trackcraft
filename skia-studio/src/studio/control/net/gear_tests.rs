// SPDX-License-Identifier: GPL-3.0-or-later
//! What a client cannot do to the gear that is connected.
use super::*;
use crate::audio::{
    automation::{self as auto, Owner, Param},
    io::Jack,
    sound::{self, Kind as Fx, Module},
};

fn made(kind: Fx, id: u16, set: &[(&str, f32)]) -> Module {
    let mut m = Module::new(kind);
    m.id = id;
    for (name, v) in set {
        let at = kind.specs().iter().position(|s| s.name == *name);
        m.params[at.unwrap_or_else(|| panic!("no {name}"))] = *v;
    }
    m
}
fn jack(n: u8) -> f32 {
    Jack::code(Some(Jack::Mono(n)))
}
/// A voltage that is at work, a clock that is switched off, and a track at
/// rest that would send to a MIDI port.
fn song() -> Result<Studio> {
    let mut a = Studio::new(None)?;
    let volts = made(Fx::VoltOut, 1, &[("Volts to", jack(4)), ("Value", 0.2)]);
    let mut clock = made(Fx::VoltClock, 2, &[("Clock to", jack(5))]);
    clock.off = true;
    let mut program = made(Fx::MidiProgram, 1, &[]);
    program.port = Some("dev".into());
    let with = |all| sound::Patch {
        enabled: true,
        modules: all,
        ..Default::default()
    };
    a.now.session.tracks[0].lane.sound = with(vec![volts, clock]);
    a.now.session.tracks[1].lane.sound = with(vec![program]);
    a.now.session.tracks[1].lane.rest.track = true;
    a.now.track = 0;
    a.tidy();
    Ok(a)
}
fn refused(c: &mut Client, what: &str) {
    let told = c.take();
    let no = |x: &Message| matches!(x.args.first(), Some(Arg::Text(t)) if t.contains("silent now"));
    assert!(told.iter().any(no), "{what}: {told:?}");
}
fn fine(c: &mut Client, what: &str) {
    let told = c.take();
    assert!(told.iter().all(|x| x.address != "/error"), "{what}: {told:?}");
}

#[test]
fn nothing_that_comes_in_reaches_a_connector_that_was_silent() -> Result<()> {
    let (mut r, mut c) = listen(song()?)?;
    let off = |r: &Rig| r.now.session.tracks[0].lane.sound.modules[1].off;
    let rests = |r: &Rig| r.now.session.tracks[1].lane.rest.track;
    let start = r.now.id;
    // A track with a device for a port, and the device with an output.
    c.send(&mut r, "/tracks/2/active", &[int(1)])?;
    refused(&mut c, "the track");
    assert!(rests(&r));
    let count = r.now.session.tracks[0].lane.sound.modules.len();
    c.send(&mut r, "/device/number", &[int(1)])?;
    let mut seen = 0;
    for i in 1..=count + 4 {
        c.send(&mut r, "/device/number", &[int(i as i32)])?;
        c.take();
        c.send(&mut r, "/device/name", &[])?;
        let named = c.take();
        let clock = |x: &Message| matches!(x.args.first(), Some(Arg::Text(t)) if t.contains(Fx::VoltClock.name()));
        if named.iter().any(clock) {
            c.send(&mut r, "/device/active", &[int(1)])?;
            refused(&mut c, "the clock");
            seen += 1;
        }
    }
    assert!(seen > 0, "the clock was never chosen");
    assert!(off(&r));
    assert_eq!(r.now.id, start);

    // At the program itself both are free. From the network they can only be
    // switched off, and that cannot be taken back from there.
    r.a.strips_turn(&[1], &[])?;
    assert!(!rests(&r));
    c.take();
    c.send(&mut r, "/tracks/2/active", &[int(0)])?;
    fine(&mut c, "switched off");
    assert!(rests(&r));
    let kept = r.now.id;
    for (address, args) in [
        ("/history/undo", vec![]),
        ("/command/edit.undo", vec![]),
        ("/tracks/2/active", vec![int(1)]),
    ] {
        c.send(&mut r, address, &args)?;
        refused(&mut c, address);
        assert!(rests(&r), "{address}");
        assert_eq!(r.now.id, kept, "{address}");
    }
    // Whoever sits there takes it back.
    r.a.action(Undo)?;
    assert!(!rests(&r));

    // While a step that reaches nothing new goes both ways.
    let level = r.now.session.tracks[0].lane.mute;
    c.take();
    c.send(&mut r, "/tracks/1/mute", &[int(i32::from(!level))])?;
    c.send(&mut r, "/history/undo", &[])?;
    fine(&mut c, "a step back");
    assert_eq!(r.now.session.tracks[0].lane.mute, level);
    c.send(&mut r, "/history/redo", &[])?;
    fine(&mut c, "a step on");
    assert_eq!(r.now.session.tracks[0].lane.mute, !level);
    Ok(())
}

/// An input can be the key of a device as well.
#[test]
fn a_key_from_an_input_is_refused_like_any_other_input() -> Result<()> {
    use crate::{audio::plugins::Tap, session::listening::Who};
    let (mut r, mut c) = listen(song()?)?;
    let way = Default::default();
    r.a.change(|s, _, _| {
        let sound = &mut s.tracks[0].lane.sound;
        sound.enabled = true;
        let at = sound.insert(None, Module::new(Fx::CompPlus))?;
        let id = sound.modules[at].id;
        s.listen(Who::Device(Owner::Track(0), way, id), Some(Tap::input(Jack::Mono(7))))?;
        s.tracks[0].lane.sound.modules[at].off = true;
        Ok(())
    })?;
    let comp = |r: &Rig| {
        let all = r.now.session.tracks[0].lane.sound.modules.clone();
        all.iter().position(|m| m.kind == Fx::CompPlus).unwrap()
    };
    let at = comp(&r);
    let id = r.now.session.tracks[0].lane.sound.modules[at].id;
    r.a.change(|s, _, _| {
        s.tracks[0].lane.sound.modules[at].off = false;
        Ok(())
    })?;
    c.take();
    // It is reached now, and stays so whatever else is done.
    let level = r.now.session.tracks[0].lane.mute;
    c.send(&mut r, "/tracks/1/mute", &[int(i32::from(!level))])?;
    fine(&mut c, "another control");
    c.send(&mut r, "/tracks/1/mute", &[int(i32::from(level))])?;
    c.take();
    // Without it nobody brings it back from outside.
    r.a.change(|s, _, _| s.listen(Who::Device(Owner::Track(0), way, id), None))?;
    let kept = r.now.id;
    c.send(&mut r, "/history/undo", &[])?;
    refused(&mut c, "a key from an input");
    assert_eq!(r.now.id, kept);
    Ok(())
}

#[test]
fn values_and_notes_are_free_and_connectors_are_not() -> Result<()> {
    let (mut r, mut c) = listen(song()?)?;
    let own = Owner::Track(0);
    // Every setting that a client can name.
    let all = r.a.addresses(own);
    let at = Fx::VoltOut.specs().iter().position(|s| s.name == "Value").unwrap();
    let value = |p: &Param| matches!(p, Param::Module { module: 1, param, .. } if *param as usize == at);
    let (address, _) = all.iter().find(|x| value(&x.1)).context("no value")?;
    c.send(&mut r, &format!("/param/track/1/{address}"), &[float(0.75)])?;
    fine(&mut c, "a value");
    let now = |r: &Rig, i: usize| r.now.session.tracks[0].lane.sound.modules[i].params.clone();
    assert!((now(&r, 0)[at] - 0.75).abs() < 0.01);
    let jacks = |r: &Rig| -> Vec<Vec<f32>> {
        (0..2)
            .map(|i| {
                let kind = r.now.session.tracks[0].lane.sound.modules[i].kind;
                let all = kind.specs().iter().zip(now(r, i));
                all.filter(|(s, _)| s.unit == sound::Unit::Jack).map(|(_, v)| v).collect()
            })
            .collect()
    };
    let before = jacks(&r);
    for (address, p) in all.iter() {
        if !matches!(p, Param::Module { .. }) || value(p) {
            continue;
        }
        c.send(&mut r, &format!("/param/track/1/{address}"), &[float(0.4)])?;
        assert_eq!(jacks(&r), before, "{address}: {:?}", auto::info(&r.now.session, own, p).map(|i| i.name));
    }
    // Nor by the knobs of the pages for controllers.
    for device in 1..=4 {
        c.send(&mut r, "/device/number", &[int(device)])?;
        for page in 1..=4 {
            c.send(&mut r, "/device/page", &[int(page)])?;
            for knob in 1..=8 {
                c.send(&mut r, &format!("/device/knob/{knob}"), &[float(0.9)])?;
                assert_eq!(jacks(&r), before, "{device} {page} {knob}");
            }
        }
    }
    c.take();
    c.send(&mut r, "/notes/play", &[int(60), float(0.8)])?;
    c.send(&mut r, "/notes/stop", &[int(60)])?;
    fine(&mut c, "notes");
    Ok(())
}

/// The knobs of one's own turn what they were given, and that may be a connector
/// or a command that takes a step back.
#[test]
fn a_knob_of_ones_own_reaches_no_more_than_a_client_does() -> Result<()> {
    use crate::{session::control::{Goal, Mapping, Signal, Source}, studio::control::{user, Takeover}};
    let mut a = song()?;
    let at = Fx::VoltOut.specs().iter().position(|s| s.name == "Volts to").context("no output")?;
    let outlet = Param::Module { module: 1, kind: Fx::VoltOut, param: at as u8 };
    for (n, to) in [(1, Goal::Track(0, outlet)), (2, Goal::Command("edit.undo".into()))] {
        let port = user::PORT.into();
        let mut m = Mapping::new(Source { port, channel: None, signal: Signal::Cc(n) }, to);
        m.takeover = Takeover::Jump;
        a.now.session.mappings.push(m);
    }
    // The step back would bring the track with a device for a port to work.
    a.strips_turn(&[1], &[])?;
    a.strips_turn(&[1], &[])?;
    let (mut r, mut c) = listen(a)?;
    let volts = |r: &Rig| r.now.session.tracks[0].lane.sound.modules[0].params[at];
    c.send(&mut r, "/user/knob/1", &[float(0.9)])?;
    assert_eq!(volts(&r), jack(4));
    let kept = r.now.id;
    c.take();
    c.send(&mut r, "/user/knob/2", &[float(1.)])?;
    refused(&mut c, "a knob that undoes");
    assert_eq!(r.now.id, kept);
    Ok(())
}

/// Whatever command there is: with a choice of a connector under the keys, no
/// command that may be run makes it another one.
#[test]
fn no_command_that_may_be_run_chooses_a_connector() -> Result<()> {
    let ids: Vec<String> = commands::registry()
        .list
        .iter()
        .filter(|x| allowed(&x.id) && !x.id.starts_with("transport.") && !x.id.starts_with("record"))
        .map(|x| x.id.to_string())
        .collect();
    let (mut r, mut c) = listen(song()?)?;
    let base = r.now.clone();
    let reach = |r: &Rig| {
        let s = &r.now.session;
        let mut all: Vec<_> = crate::audio::io::claims::gear(s, false).iter().map(|c| c.jack).collect();
        all.sort_by_key(|j| j.first());
        all.dedup();
        let ports = crate::audio::midiout::letters::senders(s).into_iter().filter_map(|s| s.port);
        (all, ports.count())
    };
    for device in 0..2 {
        for id in &ids {
            // As it was, whatever the last one did.
            r.a.now = base.clone();
            r.a.now.track = 0;
            r.a.tidy();
            r.a.show_track(0)?;
            r.a.open_device(device)?;
            r.a.refresh_tools(900.);
            let jack = r.panel.tools.iter().position(|t| t.label.ends_with(" to"));
            r.a.panel.focus = Some(jack.context("no connector on the page")?);
            c.send(&mut r, &format!("/command/{id}"), &[])?;
            let (jacks, ports) = reach(&r);
            assert!(jacks.iter().all(|j| *j == Jack::Mono(4)), "{id}: {jacks:?}");
            assert_eq!(ports, 0, "{id}");
        }
        c.take();
    }
    Ok(())
}

/// A list of choices is for the hands at the program. What comes in goes by
/// steps, opens none, and cannot take a row of one that is open.
#[test]
fn nothing_that_comes_in_opens_or_uses_a_list_of_choices() -> Result<()> {
    let list = &commands::registry().list;
    let open = list.iter().filter(|x| x.id.starts_with("list.") && allowed(&x.id));
    assert_eq!(open.count(), 0);
    let (mut r, c) = listen(song()?)?;
    for id in list.iter().map(|x| &x.id).filter(|id| allowed(id)) {
        c.send(&mut r, &format!("/command/{id}"), &[])?;
        assert!(r.a.desk.choices.is_none(), "{id}");
    }
    Ok(())
}

/// The commands that came with hardware, one by one.
#[test]
fn commands_for_gear_are_refused_or_only_show_a_page() -> Result<()> {
    let list = &commands::registry().list;
    let of_gear = |x: &&commands::Command| {
        let says = format!("{} {} {}", x.id, x.name, x.about).to_lowercase();
        ["hardware", "voltage", "connector", "calibrat", "midi clock", "speakers", "midi port", "round trip"]
            .iter()
            .any(|w| says.contains(w))
    };
    for id in ["go.audio", "go.audio-set", "go.audio-check", "go.audio-used", "go.audio-hardware", "audio.measure", "go.sync-midi"] {
        assert!(!allowed(id), "{id}");
    }
    let free: Vec<&str> = list.iter().filter(of_gear).filter(|x| allowed(&x.id)).map(|x| &*x.id).collect();
    // The one only shows a page. The other hears an input once that is chosen.
    assert_eq!(free, ["go.ports", "modulator.new.voltage-in"]);
    Ok(())
}
