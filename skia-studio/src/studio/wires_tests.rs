// SPDX-License-Identifier: GPL-3.0-or-later
//! The audio page, and the editor on a device that is not there and does what
//! a test says.
use super::*;
use crate::session::{takes::Monitor as Hear, Track};
use audio::{
    io::double::Double,
    mastering::{render, Options},
    sound::{Kind as Fx, Module},
};
use std::time::Duration;

fn noise(i: usize) -> f32 {
    let x = (i as u32).wrapping_mul(0x9E37_79B9);
    ((x ^ x >> 15).wrapping_mul(0x85EB_CA77) >> 8) as f32 / (1 << 24) as f32 - 0.5
}
pub(in crate::studio) fn track(name: &str, frames: usize, f: impl Fn(usize) -> f32) -> Track {
    let mut t = session::create(name.into(), |w| {
        for n in 0..frames {
            w.write_sample(f(n))?;
            w.write_sample(f(n) / 2.)?;
        }
        Ok(())
    })
    .unwrap();
    t.lane.volume = 1.;
    t
}
/// An editor on a device, with a folder of its own for takes.
pub(in crate::studio) struct Desk {
    pub app: Studio,
    pub d: Double,
    pub dir: tempfile::TempDir,
}
impl std::ops::Deref for Desk {
    type Target = Studio;
    fn deref(&self) -> &Studio {
        &self.app
    }
}
impl std::ops::DerefMut for Desk {
    fn deref_mut(&mut self) -> &mut Studio {
        &mut self.app
    }
}
pub(in crate::studio) use super::Face;
pub(in crate::studio) fn desk(d: Double, tracks: Vec<Track>) -> Result<Desk> {
    let s = Session {
        tracks,
        master: 1.,
        ..Session::default()
    };
    let mut app = Studio::from_session(s, "Test".into());
    let dir = tempfile::tempdir()?;
    app.shelf.root = Some(dir.path().into());
    app.looping = false;
    app.wires.plug(d.rig());
    app.desk.height = 900.;
    app.rig().output()?;
    app.tick()?;
    Ok(Desk { app, d, dir })
}
impl Desk {
    pub fn run(&mut self, frames: usize) -> Result<()> {
        for _ in 0..frames.div_ceil(1_024) {
            self.d.run(1_024);
            self.app.tick()?;
        }
        Ok(())
    }
    fn at(&mut self, group: &str, label: &str) -> usize {
        self.app.refresh_tools(900.);
        let mut all = self.app.panel.tools.iter();
        let found = all.position(|t| t.group == group && t.label == label);
        found.unwrap_or_else(|| panic!("no {group} {label}"))
    }
    pub fn shows(&mut self, group: &str, label: &str) -> String {
        let at = self.at(group, label);
        self.app.panel.tools[at].value.clone()
    }
    pub fn press(&mut self, group: &str, label: &str, d: i32) -> Result<()> {
        let at = self.at(group, label);
        self.app.adjust(at, d)
    }
    pub fn face(&mut self, face: Face) -> Result<()> {
        self.app.open_audio()?;
        self.app.wires.face = Face::Device;
        while self.app.wires.face != face {
            self.press("Audio", "Page", 1)?;
        }
        Ok(())
    }
    /// What one output played since the device was opened.
    pub fn tape(&self, c: usize) -> Vec<f32> {
        let b = self.d.bench();
        audio::io::double::channel(b.tape.as_ref().unwrap(), b.outs, c)
    }
}
/// Look at every side of the page, on a device with many connectors and with a
/// project that wants more of them.
pub(in crate::studio) fn every_face(a: &mut Studio, look: &mut dyn FnMut(&mut Studio)) -> Result<()> {
    a.wires.plug(Double::new(40, 40).rig());
    a.rig().output()?;
    let one = a.now.session.tracks[0].clone();
    a.now.session.tracks = (0..14).map(|_| one.clone()).collect();
    for (i, t) in a.now.session.tracks.iter_mut().enumerate() {
        t.lane.routing.output = Output::Port(Jack::Mono(41 + i as u8));
    }
    a.wires_tick()?;
    // A plug-in that listens to a track, and a port that is sent the clock.
    let _dir = audio::plugins::tests::setup();
    let s = &mut a.now.session;
    let listener = audio::plugins::studio_tests::studio("listen");
    session::hosted::insert(s, auto::Owner::Track(0), listener, None)?;
    let key = audio::routing::track_key(s, 1)?;
    let (seat, ..) = s.seats()[0];
    s.plugin_mut(seat).context("no plug-in")?.key = Some(audio::plugins::Tap {
        key,
        pre: false,
        first: false,
    });
    a.control.ports.setup_mut("drums").roles.clock_out = true;
    let parts = std::mem::take(&mut a.panel.io.parts);
    let before = a.panel.io.system;
    for system in [before, audio::io::Kind::Joint] {
        // A set has parts of its own on the page.
        if system == audio::io::Kind::Joint {
            a.panel.io.parts = vec![audio::io::joint::Part::default()];
        }
        a.panel.io.system = system;
        for face in Face::ALL {
            (a.wires.face, a.wires.leaf) = (face, 0);
            for input in [false, true] {
                a.wires.input = input;
                a.refresh_tools(740.);
                look(a);
            }
        }
    }
    (a.panel.io.parts, a.panel.io.system) = (parts, before);
    Ok(())
}
/// Nothing but silence before `x`, and then `x`.
fn has(tape: &[f32], x: impl Fn(usize) -> f32, frames: usize) -> bool {
    let Some(from) = tape.iter().position(|v| *v != 0.) else {
        return false;
    };
    let first = (0..).find(|n| x(*n) != 0.).unwrap();
    let from = from - first;
    (first..frames).all(|n| tape[from + n] == x(n))
}
fn effect(to: Jack, from: Jack, late: f32) -> audio::sound::Patch {
    let mut m = Module::new(Fx::HardwareFx);
    m.id = 3;
    for (name, x) in [
        ("Send to", Jack::code(Some(to))),
        ("Return", Jack::code(Some(from))),
        ("Delay", late),
    ] {
        let at = m.kind.specs().iter().position(|s| s.name == name).unwrap();
        m.params[at] = x;
    }
    audio::sound::Patch {
        enabled: true,
        modules: vec![m],
        ..Default::default()
    }
}

#[test]
fn the_page_tells_about_the_device() -> Result<()> {
    let d = Double::new(8, 6);
    {
        let mut b = d.bench();
        (b.block, b.late_out, b.late_in) = (256, 480, 240);
    }
    let mut a = desk(d, vec![track("A", 48_000, noise)])?;
    a.face(Face::Device)?;
    a.app.tick()?;
    assert_eq!(a.shows("Audio", "State"), "Open, 48 kHz");
    assert_eq!(a.shows("Channels", "Outputs open"), "All • 8");
    assert_eq!(a.shows("Channels", "Inputs open"), "All • 6");
    a.app.start_playing()?;
    a.run(4_096)?;
    assert_eq!(a.shows("Now", "Output latency"), "10.0 ms • 480");
    assert_eq!(a.shows("Now", "Input latency"), "5.0 ms • 240");
    assert_eq!(a.shows("Now", "Both ways"), "15.0 ms");
    assert_eq!(a.shows("Now", "Dropouts"), "0");
    assert!(a.shows("Now", "Callback load").contains('%'));
    a.d.fail();
    a.app.tick()?;
    assert_eq!(a.shows("Now", "Dropouts"), "1");
    assert!(a.play.is_some());
    // A device is not changed under a playback.
    let e = a.press("Device", "Buffer size", 1).unwrap_err().to_string();
    assert!(e.contains("Stop"), "{e}");
    a.app.pause()?;
    a.press("Device", "Buffer size", 1)?;
    assert_eq!(a.panel.io.buffer, 1_024);
    a.press("Channels", "Outputs open", 1)?;
    assert!(a.panel.io.outs > 0);
    Ok(())
}

#[test]
fn connectors_have_names_and_widths_for_each_device() -> Result<()> {
    let mut a = desk(Double::new(8, 6), vec![track("A", 48_000, noise)])?;
    let path = a.dir.path().join("settings/audio.json");
    a.app.load_audio(Some(path.clone()));
    a.face(Face::Connectors)?;
    assert_eq!(a.shows("Connector", "Side"), "Inputs");
    assert_eq!(a.shows("Connector", "Width"), "Stereo");
    a.press("Connector", "Width", 1)?;
    assert_eq!(a.shows("Connector", "Width"), "Mono");
    a.app.port_named(true, Jack::Mono(0), "Mic 1")?;
    a.app.port_named(true, Jack::Mono(1), "Bass")?;
    a.app.port_named(true, Jack::Pair(2), "Synth")?;
    assert_eq!(a.shows("Inputs", "1"), "Mic 1");
    assert_eq!(a.shows("Inputs", "3-4"), "Synth");
    // By the keys: a name is asked for in the line for text.
    a.press("Inputs", "2", -1)?;
    assert!(a.app.desk.entry.is_some());
    a.app.desk.entry = None;
    a.press("Connector", "Side", 1)?;
    a.app.port_named(false, Jack::Pair(2), "Phones")?;
    assert_eq!(a.shows("Outputs", "3-4"), "Phones");
    a.app.tick()?;

    // The names go along to where a port is chosen.
    let io = a.device();
    assert_eq!(a.jack_name(true, Jack::Mono(0)), "Mic 1");
    assert_eq!(a.jack_name(false, Jack::Pair(2)), "Phones");
    let choices = a.output_ports(Output::Master);
    assert!(choices.contains(&Output::Port(Jack::Pair(2))));
    assert_eq!(choices.len(), 4);
    // Without a name it is called by its numbers, once.
    assert_eq!(a.output_name(Output::Port(Jack::Pair(2))), "Phones");
    assert_eq!(a.output_name(Output::Port(Jack::Pair(4))), "Out 5-6");
    let inputs = a.input_choice(6);
    assert_eq!(inputs[..2], [Input::Pair(2), Input::Pair(4)]);

    // Another device has names of its own, and the first still has its.
    a.panel.io.input = Some("Another".into());
    a.panel.io.output = Some("Another".into());
    assert_eq!(a.jack_name(true, Jack::Mono(0)), "In 1");
    a.app.port_named(true, Jack::Mono(0), "Drums")?;
    a.app.tick()?;
    let mut b = Studio::from_session(a.now.session.clone(), "Again".into());
    b.load_audio(Some(path.clone()));
    assert_eq!(b.panel.io.input.as_deref(), Some("Another"));
    assert_eq!(b.jack_name(true, Jack::Mono(0)), "Drums");
    b.panel.io = io;
    assert_eq!(b.jack_name(true, Jack::Mono(1)), "Bass");
    assert_eq!(b.jack_name(false, Jack::Pair(2)), "Phones");
    assert_eq!(b.input_choice(6), inputs);
    // None of it is in the project, and nothing to undo came of it.
    assert_eq!(a.now.session.tracks[0].lane, b.now.session.tracks[0].lane);
    // A file that cannot be read is set aside.
    std::fs::write(&path, "{")?;
    let mut c = Studio::from_session(b.now.session.clone(), "Third".into());
    c.load_audio(Some(path.clone()));
    assert!(c.status.contains("unreadable"));
    assert!(path.with_extension("json.bak").exists());
    Ok(())
}

#[test]
fn speakers_and_phones_are_switched_and_stay_out_of_exports() -> Result<()> {
    let d = Double::new(8, 0);
    d.bench().tape = Some(vec![]);
    let level = |n: usize| noise(n) / 4.;
    let mut a = desk(d, vec![track("A", 200_000, level)])?;
    a.app.open_monitors()?;
    a.press("Headphones", "Heard", 1)?;
    a.press("Headphones", "Plays on", 1)?;
    let on = a.section().phones.jack;
    a.press("Headphones", "Level", -1)?;
    a.app.place_toggle(Place::Second)?;
    let second = a.section().second.jack;
    assert!(on != second && on != Jack::Pair(0) && second != Jack::Pair(0));
    a.app.start_playing()?;
    a.run(20_000)?;
    let quieter = 10f32.powf(-1. / 20.);
    assert!(has(&a.tape(0), level, 15_000));
    assert!(has(&a.tape(second.first()), level, 15_000));
    let phones = a.tape(on.first());
    let from = phones.iter().position(|x| *x != 0.).unwrap();
    let first = (0..).find(|n| level(*n) != 0.).unwrap();
    assert!((phones[from] - level(first) * quieter).abs() < 1e-6);
    a.app.dim_toggle()?;
    assert!(a.section().main.dim && a.section().second.dim && !a.section().phones.dim);
    a.app.mono_toggle()?;
    a.run(10_000)?;
    let (l, r) = (a.tape(0), a.tape(1));
    let end = l.len() - 500;
    assert_eq!(l[end..], r[end..]);
    a.app.pause()?;
    // The exported file knows of none of it.
    let out = a.dir.path().join("mix.wav");
    render(
        &a.now.session,
        &out,
        Default::default(),
        &Default::default(),
    )?;
    let mut other = a.now.session.clone();
    other.cycle = None;
    a.app.dim_toggle()?;
    a.app.mono_toggle()?;
    let again = a.dir.path().join("again.wav");
    render(&other, &again, Default::default(), &Default::default())?;
    assert!(std::fs::read(&out)? == std::fs::read(&again)?);
    Ok(())
}

#[test]
fn a_lost_device_is_told_and_comes_back() -> Result<()> {
    let d = Double::new(4, 4);
    let mut a = desk(d, vec![track("A", 400_000, noise)])?;
    let before = a.now.id;
    a.app.start_playing()?;
    a.run(10_000)?;
    a.d.bench().gone = true;
    a.d.fail();
    a.app.tick()?;
    assert!(a.play.is_none());
    assert!(a.status.contains("No such device"), "{}", a.status);
    assert!(a.cursor > 5_000 && a.cursor < 12_000);
    assert_eq!(a.now.id, before);
    a.face(Face::Device)?;
    assert_eq!(a.shows("Audio", "State"), "Gone, try again");
    assert!(a.app.start_playing().is_err());
    a.app.action(Action::Tab(Tab::Mixer))?;
    a.d.bench().gone = false;
    let until = Instant::now() + Duration::from_secs(10);
    while !a.status.contains("Audio is back") {
        assert!(Instant::now() < until, "{}", a.status);
        a.app.tick()?;
        std::thread::sleep(Duration::from_millis(10));
    }
    a.app.start_playing()?;
    a.run(4_096)?;
    assert!(a.play.is_some());
    // With the page on show it can be asked for.
    a.d.bench().gone = true;
    a.d.fail();
    a.app.tick()?;
    a.face(Face::Device)?;
    assert!(a.press("Audio", "State", 1).is_err());
    a.d.bench().gone = false;
    a.press("Audio", "State", 1)?;
    a.app.tick()?;
    assert!(a.shows("Audio", "State").starts_with("Open"));
    Ok(())
}

#[test]
fn four_armed_tracks_keep_their_takes_when_the_device_goes() -> Result<()> {
    let d = Double::new(2, 8);
    d.bench().air = Some(Box::new(|at, c| noise(at as usize) / (c + 1) as f32));
    let tracks = ["A", "B", "C", "D"].map(|n| track(n, 400_000, |_| 0.));
    let mut a = desk(d, tracks.to_vec())?;
    let inputs = [Input::Mono(2), Input::Pair(4), Input::Mono(7), Input::None];
    for (t, input) in a.app.now.session.tracks.iter_mut().zip(inputs) {
        t.lane.record.input = input;
        t.lane.record.monitor = Hear::Off;
    }
    a.app.grid_tidy();
    (0..4).try_for_each(|i| a.app.arm(i))?;
    a.app.toggle_record()?;
    a.run(30_000)?;
    assert!(a.recording(), "{}", a.status);
    a.d.bench().gone = true;
    a.d.fail();
    let until = Instant::now() + Duration::from_secs(10);
    let mut told = vec![];
    while a.recording() || a.busy() {
        assert!(Instant::now() < until, "{}", a.status);
        // The window shows what goes wrong in the status line.
        if let Err(e) = a.app.tick() {
            told.push(e.to_string());
        }
        told.push(a.status.to_string());
        std::thread::sleep(Duration::from_millis(5));
    }
    a.app.tick()?;
    told.push(a.status.to_string());
    assert!(
        told.iter()
            .any(|t| t.contains("takes kept") && t.contains("device is gone")),
        "{told:?}"
    );
    let s = &a.now.session;
    let took = |i: usize| -> Result<(u64, Vec<[f32; 2]>)> {
        let t = &s.tracks[i];
        let mut c = t.lane.clips.iter().filter(|c| c.takes.is_some());
        let c = c
            .next()
            .with_context(|| format!("no take on {i}: {}", a.status))?;
        let mut all = vec![0f32; c.len.min(20_000) as usize * 2];
        let mut scratch = all.clone();
        let part = c.slice(c.start, c.start + all.len() as u64 / 2);
        let part = part.context("no sound")?;
        part.mix(&mut t.media.reader()?, part.offset, &mut all, &mut scratch)?;
        Ok((c.start, all.as_chunks::<2>().0.to_vec()))
    };
    let (one, two, three) = (took(0)?, took(1)?, took(2)?);
    assert_eq!((one.0, one.0), (two.0, three.0));
    assert!(one.1.len() >= 20_000, "{}", one.1.len());
    // All of them heard the same thing at the same time, on their own channels.
    for n in 0..20_000 {
        let x = one.1[n][0] * 3.;
        assert!((two.1[n][0] * 5. - x).abs() < 1e-5 && (two.1[n][1] * 6. - x).abs() < 1e-5);
        assert!((three.1[n][0] * 8. - x).abs() < 1e-5);
    }
    assert!(s.tracks[3].lane.clips.iter().all(|c| c.takes.is_none()));
    Ok(())
}

#[test]
fn ports_that_are_not_there_are_shown_and_left_alone() -> Result<()> {
    let mut t = track("Far", 48_000, noise);
    t.lane.routing.output = Output::Port(Jack::Pair(10));
    t.lane.record.input = Input::Mono(17);
    let mut u = track("Room", 48_000, noise);
    u.lane.sound = effect(Jack::Pair(20), Jack::Pair(0), 0.);
    let mut a = desk(Double::new(2, 2), vec![t, u])?;
    let (one, two) = (a.dir.path().join("one.tcs"), a.dir.path().join("two.tcs"));
    a.now.session.save(&one, false)?;
    let opened = Session::open(&one)?;
    let rig = a.app.rig();
    let mut b = Studio::from_session(opened, "Opened".into());
    b.wires.plug(rig);
    b.looping = false;
    b.rig().output()?;
    b.rig().input()?;
    b.tick()?;
    assert!(b.status.contains("Not on this device"), "{}", b.status);
    a.app = b;
    a.app.open_audio()?;
    assert_eq!(a.wires.face, Face::Missing);
    assert_eq!(a.shows("Audio", "Missing"), "3");
    assert_eq!(a.shows("Not on this device", "Far to"), "Out 11-12");
    assert_eq!(a.shows("Not on this device", "Far from"), "In 18");
    assert_eq!(a.shows("Not on this device", "Room, sent to"), "Out 21-22");
    // Played, looked at and saved, it is the same file.
    a.app.start_playing()?;
    a.run(4_000)?;
    a.app.pause()?;
    a.now.session.save(&two, false)?;
    assert!(std::fs::read(&one)? == std::fs::read(&two)?);
    // Going there changes nothing, giving up does, and can be undone.
    a.press("Not on this device", "Far to", 1)?;
    a.app.open_audio()?;
    a.press("Not on this device", "Far to", -1)?;
    assert_eq!(a.now.session.tracks[0].lane.routing.output, Output::Master);
    assert_eq!(a.shows("Audio", "Missing"), "2");
    a.app.action(Action::Undo)?;
    let port = Output::Port(Jack::Pair(10));
    assert_eq!(a.now.session.tracks[0].lane.routing.output, port);
    Ok(())
}

#[test]
fn hardware_is_played_once_and_then_exported() -> Result<()> {
    let d = Double::new(4, 4);
    d.bench().cable = Some(400);
    let mut wet = track("Vox", 60_000, |n| noise(n) / 4.);
    wet.lane.sound = effect(Jack::Pair(2), Jack::Pair(2), 400.);
    let mut a = desk(d, vec![track("Dry", 60_000, |n| noise(n + 9) / 4.), wet])?;
    a.app.mastering_start(mastering::Work::Master).unwrap_err();
    let e = a.app.printed().map(drop).unwrap_err().to_string();
    assert!(e.contains("Vox uses hardware") && !e.contains("Dry"), "{e}");
    a.face(Face::Hardware)?;
    assert_eq!(a.shows("Real time", "Needed by"), "Vox");
    a.press("Real time", "Play and export", 1)?;
    assert!(a.play.is_some(), "{}", a.status);
    let until = Instant::now() + Duration::from_secs(60);
    while a.wires.pass.is_some() || a.app.mastering_busy() {
        assert!(Instant::now() < until, "{}", a.status);
        if a.play.is_some() {
            a.d.run(1_024);
        }
        a.app.tick()?;
    }
    assert!(a.status.contains("xported"), "{}", a.status);
    assert_eq!(a.shows("Real time", "Play and export"), "Kept");
    // With its cable the hardware does nothing, so the export is the dry sum.
    let mut plain = a.now.session.clone();
    plain.tracks[1].lane.sound = Default::default();
    let (one, two) = (a.dir.path().join("one.wav"), a.dir.path().join("two.wav"));
    let print = a.app.printed()?;
    bay::printed(print, || {
        render(
            &a.now.session,
            &one,
            Options::default(),
            &Default::default(),
        )
    })?;
    render(&plain, &two, Options::default(), &Default::default())?;
    assert!(std::fs::read(&one)? == std::fs::read(&two)?);
    // One track is bounced from the same returns, and an edit ends them.
    a.app.now.track = 1;
    a.app.show_track(1)?;
    a.app.bounce_track()?;
    let until = Instant::now() + Duration::from_secs(60);
    while a.busy() {
        assert!(Instant::now() < until);
        a.app.tick()?;
    }
    assert!(a.now.session.tracks.len() == 3, "{}", a.status);
    assert!(a.app.printed().is_err());
    // Stopped in the middle, nothing is written.
    a.app.export_live()?;
    a.run(8_000)?;
    a.app.pause()?;
    a.app.tick()?;
    assert!(a.status.contains("Nothing was exported"), "{}", a.status);
    assert!(a.app.printed().is_err());
    Ok(())
}

#[test]
fn a_measured_round_trip_is_used_for_takes_and_devices() -> Result<()> {
    let d = Double::new(4, 4);
    {
        let mut b = d.bench();
        (b.cable, b.late_out, b.late_in) = (Some(900), 512, 300);
    }
    let mut t = track("Vox", 48_000, noise);
    t.lane.sound = effect(Jack::Pair(2), Jack::Pair(2), 0.);
    let mut a = desk(d, vec![t])?;
    a.face(Face::Hardware)?;
    assert!(a.press("Round trip", "Use as offset", 1).is_err());
    let measured = |a: &mut Desk| -> Result<()> {
        a.press("Test signal", "Measure", 1)?;
        let until = Instant::now() + Duration::from_secs(60);
        while a.wires.probe.is_some() {
            assert!(Instant::now() < until);
            // The window only looks again while something goes on.
            assert!(a.animating());
            a.d.turn();
            a.app.tick()?;
        }
        assert!(a.animating(), "the result is drawn");
        a.app.tick()?;
        Ok(())
    };
    measured(&mut a)?;
    assert_eq!(a.shows("Round trip", "Result"), "18.8 ms • 900");
    a.press("Round trip", "Use as offset", 1)?;
    assert_eq!(a.app.recorder().offset, 88);
    assert_eq!(a.shows("Round trip", "Recording offset"), "88");
    a.press("Hardware devices", "Use as delay", 1)?;
    assert_eq!(a.shows("Hardware devices", "Its delay"), "900 samples");
    a.app.action(Action::Undo)?;
    assert_eq!(a.shows("Hardware devices", "Its delay"), "0 samples");
    // Without the cable nothing is told, and nothing can be used.
    a.d.bench().cable = None;
    measured(&mut a)?;
    assert_eq!(a.shows("Round trip", "Result"), "Not found");
    assert!(a.status.starts_with("No result"), "{}", a.status);
    assert!(a.press("Round trip", "Use as offset", 1).is_err());
    assert_eq!(a.app.recorder().offset, 88);
    Ok(())
}

#[test]
fn the_transport_of_the_server_is_followed_and_led() -> Result<()> {
    let d = Double::new(2, 0);
    d.bench().transport = Some((false, 0));
    let mut a = desk(d, vec![track("A", 400_000, noise)])?;
    // Not without being asked to.
    a.d.bench().transport = Some((true, 48_000));
    a.app.tick()?;
    assert!(a.play.is_none());
    a.d.bench().transport = Some((false, 48_000));
    a.face(Face::Device)?;
    a.press("Server transport", "Follow it", 1)?;
    a.app.tick()?;
    a.d.bench().transport = Some((true, 48_000));
    a.app.tick()?;
    assert!(a.play.is_some());
    a.run(2_048)?;
    assert!((48_000..52_000).contains(&a.app.cursor), "{}", a.app.cursor);
    a.d.bench().transport = Some((false, 50_000));
    a.app.tick()?;
    assert!(a.play.is_none());
    // The other way round.
    a.press("Server transport", "Control it", 1)?;
    a.app.cursor = 96_000;
    a.app.start_playing()?;
    a.app.tick()?;
    assert_eq!(a.d.bench().transport, Some((true, 96_000)));
    a.app.tick()?;
    assert!(a.play.is_some());
    a.app.pause()?;
    a.app.tick()?;
    assert!(!a.d.bench().transport.unwrap().0);
    a.app.tick()?;
    assert!(a.play.is_none());
    Ok(())
}

/// What is tried in the browser is heard where "Preview on" says.
#[test]
fn a_preview_plays_on_the_chosen_output_and_never_into_a_pass() -> Result<()> {
    let d = Double::new(8, 4);
    d.bench().tape = Some(vec![]);
    let level = |n: usize| noise(n) / 4.;
    let mut wet = track("Vox", 90_000, |n| noise(n + 9) / 4.);
    wet.lane.sound = effect(Jack::Pair(2), Jack::Pair(2), 400.);
    wet.lane.mute = true;
    let mut a = desk(d, vec![track("A", 900_000, level), wet])?;
    let loud = |a: &Desk, c: usize, last: usize| {
        let t = a.tape(c);
        t[t.len() - last..].iter().any(|x| *x != 0.)
    };
    a.app.open_monitors()?;
    a.press("For all", "Preview on", -1)?;
    let on = a.section().cue.context("still the main output")?;
    assert_ne!(on, Jack::Pair(0));
    a.app.start_playing()?;
    a.run(4_000)?;
    assert!(!loud(&a, on.first(), 2_000));
    a.app.hear_track(audio::automation::Owner::Track(0))?;
    let until = Instant::now() + Duration::from_secs(30);
    while !loud(&a, on.first(), 1_000) {
        assert!(Instant::now() < until, "never heard: {}", a.status);
        // A thread makes it, and then it waits for a beat.
        std::thread::sleep(Duration::from_millis(5));
        a.run(1_024)?;
    }
    assert!(has(&a.tape(0), level, 4_000), "the song is as it was");
    a.app.pause()?;

    // What hardware gives back is kept, so nothing else is sent meanwhile.
    a.app.now.session.tracks[1].lane.mute = false;
    a.app.export_live()?;
    assert!(a.app.passing());
    let e = a.app.hear_track(audio::automation::Owner::Track(0));
    assert!(e.unwrap_err().to_string().contains("real-time pass"));
    a.app.pause()?;
    a.app.tick()?;
    assert!(!a.app.passing());
    a.app.hear_track(audio::automation::Owner::Track(0))?;
    Ok(())
}
/// By the browser and the forms, as a user does it.
#[test]
fn a_preset_of_hardware_takes_the_names_of_ports_along() -> Result<()> {
    use browser::tests::{begin, search, settle};
    let mut t = track("Vox", 48_000, noise);
    t.lane.sound = effect(Jack::Pair(4), Jack::Pair(2), 321.);
    let mut a = desk(Double::new(8, 8), vec![t, track("B", 48_000, noise)])?;
    let dir = tempfile::tempdir()?;
    begin(&mut a.app, dir.path());
    // Every copy of it on the second track. A new one comes first or last.
    let values = |a: &Desk| {
        let all = a.now.session.tracks[1].lane.sound.modules.iter();
        let mut all: Vec<[f32; 3]> = all
            .map(|m| {
                ["Send to", "Return", "Delay"].map(|name| {
                    let at = m.kind.specs().iter().position(|s| s.name == name);
                    m.params[at.unwrap()]
                })
            })
            .collect();
        all.sort_by(|x, y| x[0].total_cmp(&y[0]));
        all
    };
    // Its return has no name, so nothing is said of it.
    let to = |j| [Jack::code(j), Jack::code(None), 321.];
    let (four, six) = (to(Some(Jack::Pair(4))), to(Some(Jack::Pair(6))));
    a.app.port_named(false, Jack::Pair(4), "To the plate")?;
    a.app.now.track = 0;
    a.app.show_track(0)?;
    a.app.open_device(0)?;
    a.app.refresh_tools(900.);
    a.app.device_save(false)?;
    a.app.type_text("Old plate")?;
    crate::studio::shell_tests::key(&mut a.app, "Enter")?;
    settle(&mut a.app)?;
    let file = dir
        .path()
        .join("data/trackcraft/library/Sound device/Old plate.tcpreset");
    let text = String::from_utf8_lossy(&std::fs::read(file)?).into_owned();
    assert!(text.contains("To the plate"));
    let load = |a: &mut Desk| -> Result<(usize, String)> {
        a.app.now.track = 1;
        a.app.browser_panel()?;
        search(&mut a.app, "Old plate")?;
        crate::studio::shell_tests::key(&mut a.app, "Enter")?;
        settle(&mut a.app)?;
        let told = a.app.status.to_string();
        a.app.browser_close()?;
        Ok((a.now.session.tracks[1].lane.sound.modules.len(), told))
    };
    let (n, told) = load(&mut a)?;
    assert!(n == 1 && !told.contains("Left out"), "{told}");
    assert_eq!(values(&a), [four]);
    // On a device where another port is called that, it is the other one.
    a.app.port_named(false, Jack::Pair(4), "")?;
    a.app.port_named(false, Jack::Pair(6), "to the plate")?;
    assert_eq!(load(&mut a)?.0, 2);
    assert_eq!(values(&a), [four, six]);
    // And without any, it is open.
    a.app.port_named(false, Jack::Pair(6), "")?;
    let (n, told) = load(&mut a)?;
    assert!(
        n == 3 && told.contains("Left out: the output To the plate"),
        "{told}"
    );
    assert_eq!(values(&a), [to(None), four, six]);
    // Somebody on the network can load it as well, but that connects nothing.
    a.app.port_named(false, Jack::Pair(6), "to the plate")?;
    a.app.now.track = 1;
    a.app.browser_panel()?;
    search(&mut a.app, "Old plate")?;
    a.app.browser_reach(true)?;
    a.app.browser_commit()?;
    settle(&mut a.app)?;
    a.app.browser_close()?;
    assert_eq!(values(&a), [to(None), to(None), four, six]);
    Ok(())
}

impl Desk {
    /// Go on until nothing is played, bounced or exported any more.
    fn through(&mut self) -> Result<()> {
        let until = Instant::now() + Duration::from_secs(60);
        while self.app.passing() || self.app.busy() {
            assert!(Instant::now() < until, "{}", self.app.status);
            if self.app.play.is_some() {
                self.d.run(1_024);
            }
            self.app.tick()?;
        }
        Ok(())
    }
    /// The song as an export has it, with what hardware has played.
    fn mix(&mut self) -> Result<Vec<f32>> {
        let print = self.app.printed()?;
        let out = self.dir.path().join("mix.wav");
        let s = self.app.now.session.clone();
        bay::printed(print, || {
            render(&s, &out, Options::default(), &Default::default())
        })?;
        let mut file = hound::WavReader::open(&out)?;
        std::fs::remove_file(&out)?;
        Ok(file.samples::<f32>().collect::<Result<_, _>>()?)
    }
}
#[track_caller]
fn alike(a: &[f32], b: &[f32]) {
    let at = |x: &[f32], i| x.get(i).copied().unwrap_or(0.);
    let apart = (0..a.len().max(b.len())).map(|i| (at(a, i) - at(b, i)).abs());
    let worst = apart.fold(0f32, f32::max);
    let first = |x: &[f32]| x.iter().position(|x| x.abs() > 1e-6);
    assert!(
        worst < 1e-5,
        "they differ by {worst}, are {} and {} long and begin at {:?} and {:?}",
        a.len(),
        b.len(),
        first(a),
        first(b)
    );
    assert!(a.iter().any(|x| *x != 0.), "nothing but silence");
}
fn looped() -> Double {
    let d = Double::new(6, 4);
    d.bench().cable = Some(400);
    d
}

/// The hardware cannot go faster than it plays, so the song is played for it,
/// and the bounce goes on by itself.
#[test]
fn a_bounce_with_hardware_plays_the_song_first_and_goes_on() -> Result<()> {
    use bounce::Way as To;
    let mut wet = track("Vox", 60_000, |n| noise(n) / 4.);
    wet.lane.sound = effect(Jack::Pair(2), Jack::Pair(2), 400.);
    let dry = track("Dry", 60_000, |n| noise(n + 9) / 4.);
    for way in [To::Inside, To::Tracks, To::Files] {
        let mut a = desk(looped(), vec![dry.clone(), wet.clone()])?;
        a.app.show_track(1)?;
        a.app.arrange.on = arrange::On::Tracks;
        // The answer may be no.
        a.app.bounce_go(way)?;
        let q = a.app.desk.ask.as_ref().context("not asked")?;
        assert_eq!(q.title, "Play the song for Vox?");
        assert!(q.lines[0].contains("Vox uses hardware"));
        assert!(!a.passing() && a.app.bounce.is_none());
        crate::studio::shell_tests::key(&mut a.app, "Esc")?;
        assert!(a.app.desk.ask.is_none() && a.play.is_none());
        assert!(a.undo.is_empty());
        // Or yes. It is left alone in between.
        a.app.bounce_go(way)?;
        crate::studio::shell_tests::key(&mut a.app, "Enter")?;
        assert!(a.passing(), "{}", a.status);
        a.through()?;
        let folder = a.dir.path().join("Bounces");
        let files = std::fs::read_dir(folder).map_or(0, |d| d.count());
        assert_eq!(files, usize::from(way == To::Files), "{}", a.status);
        assert_eq!(a.undo.len(), usize::from(way != To::Files), "{}", a.status);
        // It is audio now, and what it needed no more hardware for is as loud.
        let mut plain = a.now.session.clone();
        plain.tracks = vec![dry.clone(), wet.clone()];
        plain.tracks[1].lane.sound = Default::default();
        let out = a.dir.path().join("plain.wav");
        render(&plain, &out, Options::default(), &Default::default())?;
        let mut file = hound::WavReader::open(&out)?;
        let want: Vec<f32> = file.samples::<f32>().collect::<Result<_, _>>()?;
        match way {
            To::Inside => {
                let l = &a.now.session.tracks[1].lane;
                assert!(l.sound.modules[0].off && a.now.session.tracks.len() == 2);
                // Its ports are free, and an export needs no pass any more.
                assert!(bay::spots(&a.now.session).is_empty());
                assert!(a.app.printed()?.is_none());
                alike(&a.mix()?, &want);
            }
            To::Sound => unreachable!("an edit that prints by itself"),
            To::Tracks => {
                let t = &a.now.session.tracks;
                assert!(t.len() == 3 && t[1].lane.mute && !t[2].lane.mute);
                assert!(t[2].lane.sound.modules.is_empty());
                let mut s = a.now.session.clone();
                s.tracks.remove(1);
                a.app.now.session = s;
                alike(&a.mix()?, &want);
            }
            To::Files => {
                // The project is as it was, so one pass is enough for more.
                a.app.bounce_go(way)?;
                assert!(a.app.desk.ask.is_none() && a.app.bounce.is_some());
                a.through()?;
            }
        }
    }
    Ok(())
}

/// Edits that bounce notes by themselves ask as well if hardware has to play
/// them, and are one step all the same.
#[test]
fn notes_with_hardware_are_joined_and_split_after_a_pass() -> Result<()> {
    use session::sequence_track;
    let mut seq = session::Sequence::new(120, 1);
    seq.notes = [(0, 48), (480, 55)]
        .map(|(tick, key)| session::Note {
            tick,
            key,
            len: 400,
            velocity: 90,
            expression: Default::default(),
            ops: Default::default(),
        })
        .to_vec();
    let mut keys = sequence_track("Keys".into(), seq, Voice::Saw, 0, &[])?;
    let mut beside = track("Beside", 20_000, |n| noise(n) / 4.);
    // It went through the devices once, so the notes have to do so as well.
    beside.lane.clips[0].past = true;
    beside.lane.clips[0].start = keys.lane.clips[0].end() + 4_000;
    keys.join_kinds(beside, session::Session::default().bpm)?;
    let plain = keys.clone();
    // The sound is there without the hardware, which still stands in the chain.
    let bare = |a: &mut Desk| {
        let all = a.app.now.session.tracks.iter_mut();
        all.for_each(|t| t.lane.sound.modules.clear());
    };
    for split in [false, true] {
        // What is split is taken ahead of the devices where it can be, and so
        // behind them only if one of them plays the notes.
        let mut d = looped();
        keys.lane.sound = effect(Jack::Pair(2), Jack::Pair(2), 400.);
        if split {
            d = Double::new(6, 4);
            d.bench().air = Some(Box::new(|at, c| if c > 1 { (at as f32 * 0.05).sin() / 4. } else { 0. }));
            let m = &mut keys.lane.sound.modules[0];
            let mut synth = Module::new(Fx::HardwareSynth);
            synth.id = m.id;
            let at = synth.kind.specs().iter().position(|s| s.name == "Return");
            synth.params[at.unwrap()] = Jack::code(Some(Jack::Pair(2)));
            synth.port = Some("some port".into());
            *m = synth;
        }
        let mut a = desk(d, vec![keys.clone()])?;
        a.app.now.session.use_phrases_everywhere()?;
        a.app.now.session.tidy_phrases()?;
        a.app.splitter_set_fast();
        a.app.show_track(0)?;
        let t = &a.now.session.tracks[0];
        let all = (0..t.lane.clips.len()).filter(|j| !split || !t.sound_at(*j));
        let all = all.map(|j| (0, j)).collect();
        a.app.pick_clips(all);
        let bytes = |a: &Desk| {
            let path = a.dir.path().join("now.tcs");
            a.now.session.save(&path, true)?;
            anyhow::Ok(std::fs::read(path)?)
        };
        let before = bytes(&a)?;
        let go = |a: &mut Desk| match split {
            false => a.app.consolidate(),
            true => a.app.split_go(),
        };
        go(&mut a)?;
        let q = a.app.desk.ask.as_ref().context("not asked")?;
        assert_eq!(q.title, "Play the song for Keys?");
        crate::studio::shell_tests::key(&mut a.app, "Esc")?;
        assert!(a.app.bounce.is_none() && !a.app.splitting() && a.play.is_none());
        assert!(a.undo.is_empty() && bytes(&a)? == before);
        go(&mut a)?;
        crate::studio::shell_tests::key(&mut a.app, "Enter")?;
        assert!(a.passing(), "{}", a.status);
        let until = Instant::now() + Duration::from_secs(120);
        while a.undo.is_empty() {
            assert!(Instant::now() < until, "{}", a.status);
            a.through()?;
            // A split goes on beside the program.
            std::thread::sleep(Duration::from_millis(2));
            a.app.tick()?;
        }
        assert!(a.status.contains("The notes were bounced for it"), "{}", a.status);
        if split {
            // Nobody has to play again for what the stems hold.
            assert_eq!(a.now.session.tracks.len(), 3);
            let now = a.now.session.clone();
            a.app.now.session.tracks.remove(0);
            bare(&mut a);
            assert!(a.mix()?.iter().any(|x| x.abs() > 0.05));
            a.app.now.session = now;
        } else {
            let t = &a.now.session.tracks[0];
            assert!(t.lane.clips.len() == 1 && t.sound_at(0) && t.lane.clips[0].past);
            let now = a.now.session.clone();
            let want = desk(looped(), vec![plain.clone()])?.mix()?;
            bare(&mut a);
            alike(&a.mix()?, &want);
            a.app.now.session = now;
        }
        assert_eq!(a.undo.len(), 1);
        a.app.action(Undo)?;
        assert!(bytes(&a)? == before);
    }
    Ok(())
}

/// What the pass cannot do is refused with the reason, and tracks that have
/// nothing to do with hardware need none.
#[test]
fn bounces_that_hardware_cannot_do_say_why() -> Result<()> {
    use bounce::Way as To;
    let mut wet = track("Vox", 60_000, |n| noise(n) / 4.);
    wet.lane.sound = effect(Jack::Pair(2), Jack::Pair(2), 400.);
    let dry = track("Dry", 60_000, |n| noise(n + 9) / 4.);
    let mut a = desk(looped(), vec![dry, wet])?;
    let c = a.now.session.tracks[1].lane.clips[0].clone();
    a.app.now.session.put_slot(1, 0, Some(c))?;
    a.app.now.track = 1;
    a.app.live.slot = 0;
    let before = (a.app.tab, a.app.arrange.focus);
    a.app.action(Action::Tab(Tab::Tools(9)))?;
    let e = a.app.bounce_go(To::Tracks).unwrap_err().to_string();
    (a.app.tab, a.app.arrange.focus) = before;
    assert!(e.contains("not a slot"), "{e}");
    // The other track goes at once.
    a.app.show_track(0)?;
    a.app.arrange.on = arrange::On::Tracks;
    a.app.bounce_go(To::Tracks)?;
    assert!(a.app.desk.ask.is_none(), "{}", a.status);
    a.through()?;
    assert_eq!(a.now.session.tracks.len(), 3, "{}", a.status);
    // One key does it without a question, but not where it is of no use.
    let e = a.app.bounce_live().unwrap_err().to_string();
    assert!(e.contains("uses no hardware"), "{e}");
    let vox = a
        .now
        .session
        .tracks
        .iter()
        .position(|t| t.lane.name == "Vox");
    a.app.show_track(vox.unwrap())?;
    a.app.bounce_live()?;
    assert!(a.app.desk.ask.is_none() && a.passing());
    a.through()?;
    assert_eq!(a.now.session.tracks.len(), 4, "{}", a.status);
    // A pass that is ended early gives no bounce.
    a.app.action(Undo)?;
    a.app.show_track(vox.unwrap())?;
    a.app.bounce_live()?;
    a.run(8_000)?;
    a.app.pause()?;
    a.app.tick()?;
    assert!(a.status.contains("Nothing was bounced"), "{}", a.status);
    assert_eq!(a.now.session.tracks.len(), 3);
    Ok(())
}

/// A track that plays to an output of its own is bounced from there and plays
/// there again.
#[test]
fn a_bounced_track_stays_on_its_output() -> Result<()> {
    use bounce::Way as To;
    let level = |n: usize| noise(n) / 4.;
    let mut own = track("Click", 20_000, level);
    own.lane.routing.output = Output::Port(Jack::Pair(4));
    let song = vec![track("A", 20_000, |n| noise(n + 9) / 4.), own];
    for way in [To::Tracks, To::Inside] {
        let d = Double::new(6, 0);
        d.bench().tape = Some(vec![]);
        let mut a = desk(d, song.clone())?;
        a.app.show_track(1)?;
        a.app.arrange.on = arrange::On::Tracks;
        a.app.bounce_go(way)?;
        assert!(a.app.desk.ask.is_none());
        a.through()?;
        let new = a.now.session.tracks.last().unwrap();
        assert_eq!(new.lane.routing.output, Output::Port(Jack::Pair(4)));
        a.app.start_playing()?;
        a.run(24_000)?;
        a.app.pause()?;
        let near = |c: usize, x: &dyn Fn(usize) -> f32| {
            let t = a.tape(c);
            let from = t.iter().position(|v| *v != 0.).unwrap();
            let first = (0..).find(|n| x(*n) != 0.).unwrap();
            (first..18_000).all(|n| (t[from - first + n] - x(n)).abs() < 1e-5)
        };
        assert!(near(4, &level), "{way:?} on its own output");
        assert!(near(0, &|n| noise(n + 9) / 4.), "{way:?} on the master");
    }
    // The master is recorded without it, and a folder whose tracks play in
    // several places cannot be one track.
    let mut a = desk(Double::new(6, 0), song)?;
    let place = session::folders::Place {
        folder: 0,
        index: 0,
    };
    let id = a.app.now.session.add_folder("Both", place)?;
    for t in &mut a.app.now.session.tracks {
        t.lane.folder = id;
    }
    let order = session::bounce::Order {
        what: session::bounce::What::Spots(vec![session::bounce::Spot::Folder(id)], None),
        point: session::bounce::Point::Strip,
        tail: session::bounce::Tail::None,
        returns: false,
    };
    let e = a.now.session.moves_along(&order).unwrap_err().to_string();
    assert!(e.contains("several outputs"), "{e}");
    Ok(())
}

/// The real-time pass writes any format that the Export page has, the stems
/// just as the mix.
#[test]
fn a_pass_in_real_time_writes_aiff() -> Result<()> {
    let mut wet = track("Vox", 30_000, |n| noise(n) / 4.);
    wet.lane.sound = effect(Jack::Pair(2), Jack::Pair(2), 400.);
    let mut a = desk(looped(), vec![wet])?;
    crate::studio::shell_tests::key(&mut a.app, "Ctrl+Shift+E")?;
    while a.shows("Format", "Format") != "AIFF" {
        a.press("Format", "Format", 1)?;
    }
    let dir = a.app.place("Skia")?;
    let there = || -> Result<Vec<PathBuf>> {
        let all = std::fs::read_dir(&dir)?;
        all.map(|f| Ok(f?.path())).collect::<Result<_>>()
    };
    for stems in [false, true] {
        let before = there()?;
        match stems {
            true => a.app.stems_live()?,
            false => a.app.export_live()?,
        }
        a.through()?;
        let new = there()?.into_iter().find(|p| {
            !before.contains(p)
                && a.status
                    .contains(&*p.file_name().unwrap().to_string_lossy())
        });
        let path = new.with_context(|| a.status.clone())?;
        let file = match stems {
            true => std::fs::read_dir(&path)?.next().context("empty")??.path(),
            false => path,
        };
        assert_eq!(file.extension().unwrap(), "aiff", "{}", a.status);
        let mut head = [0; 12];
        std::io::Read::read_exact(&mut std::fs::File::open(&file)?, &mut head)?;
        assert_eq!((&head[..4], &head[8..]), (&b"FORM"[..], &b"AIFF"[..]));
        let mut pcm = vec![];
        let mut it = session::decode::open(&file)?.context("not audio")?;
        while it.read(&mut pcm)? > 0 {}
        assert!(pcm.iter().any(|x| x.abs() > 0.05));
    }
    Ok(())
}

/// An evening with all of it: a tempo that winds, a cue and a preview on the
/// headphones while the song plays, a bounce in place, and a file that opens as
/// what was heard.
#[test]
fn a_song_that_winds_is_cued_previewed_bounced_saved_and_opened_again() -> Result<()> {
    use crate::session::{
        notefx::{Chain, Device, Kind as Effect},
        tempo::{parts, Meter, Point},
        Sequence, Voice,
    };
    let d = Double::new(8, 4);
    d.bench().tape = Some(vec![]);
    let mut seq = Sequence::new(120, 2);
    for i in 0..8 {
        seq.toggle(i * 480, 50 + i as u8, 460, 100)?;
    }
    // Steps in milliseconds, echoes on beats and slower ones after them.
    let mut fx = [Device::new(Effect::Arpeggiator), Device::new(Effect::Echo)];
    for (d, name, value) in [(0, "Timing", 1), (0, "Step time", 90), (1, "Next gap", 130)] {
        let d: &mut Device = &mut fx[d];
        let at = d.kind.specs().iter().position(|s| s.name == name);
        d.values[at.unwrap()] = value;
    }
    seq.fx = Chain(fx.into());
    let keys = session::sequence_track("Keys".into(), seq, Voice::Saw, 0, &[])?;
    let song = vec![track("Song", 200_000, |n| noise(n) / 4.), keys];
    let mut a = desk(d, song)?;
    let point = |beat: f64, bpm: f64, ramp: bool| Point {
        at: parts(beat),
        bpm: bpm.into(),
        ramp,
    };
    let meter = |beat: f64, over: u8, under: u8| Meter {
        at: parts(beat),
        over,
        under,
    };
    let s = &mut a.app.now.session;
    s.retime(
        &[
            point(0., 90., true),
            point(4., 160., true),
            point(6., 110., false),
        ],
        &[meter(0., 3, 4), meter(3., 5, 8)],
    )?;
    s.refit_audio()?;
    s.tracks[1].lane.routing.cue = true;
    assert!(s.tracks[1].flows());

    // The cue goes to the headphones, and the song to the speakers alone.
    a.app.open_monitors()?;
    a.press("Headphones", "Heard", 1)?;
    let phones = a.section().phones.jack;
    while a.section().cue != Some(phones) {
        a.press("For all", "Preview on", 1)?;
    }
    a.press("Headphones", "Heard", 1)?;
    assert!(!a.section().phones.on);
    a.app.start_playing()?;
    a.run(20_000)?;
    let there = a.tape(phones.first());
    assert!(there.iter().any(|x| x.abs() > 1e-4), "no cue");
    // A preview joins it on the next beat, and leaves the speakers alone.
    a.app.hear_track(audio::automation::Owner::Track(0))?;
    let until = Instant::now() + Duration::from_secs(30);
    while a.app.hearing().is_none_or(|h| h.1 <= 0.) {
        assert!(Instant::now() < until, "never heard: {}", a.status);
        std::thread::sleep(Duration::from_millis(5));
        a.run(1_024)?;
    }
    a.app.pause()?;
    let heard = a.tape(0);
    let whole = a.mix()?;
    let from = heard.iter().position(|x| *x != 0.).unwrap();
    let first = whole.iter().step_by(2).position(|x| *x != 0.).unwrap();
    for n in 0..18_000 {
        let (x, y) = (heard[from + n], whole[2 * (first + n)]);
        assert!((x - y).abs() < 1e-5, "{n}: {x} is not {y}");
    }

    // In place, it is as it was: neither the cue nor the preview is in it.
    a.app.show_track(1)?;
    a.app.arrange.on = arrange::On::Tracks;
    a.app.bounce_go(bounce::Way::Inside)?;
    a.through()?;
    assert_eq!(a.undo.len(), 1, "{}", a.status);
    let t = &a.now.session.tracks[1];
    assert!(t.lane.routing.cue && !t.flows());
    // An export ends with the last clip, which now has the last echoes as well.
    let print = a.mix()?;
    assert!(print.len() >= whole.len());
    alike(&print[..whole.len()], &whole);

    // Saved, gone without a word, and opened again.
    let file = a.dir.path().join("Evening.tcs");
    a.now.session.save(&file, false)?;
    let (last, mix) = (a.now.session.clone(), a.mix()?);
    let mut b = Studio::from_session(Session::open(&file)?, "Again".into());
    b.tick()?;
    let new = &b.now.session;
    assert_eq!((new.points(), new.meters()), (last.points(), last.meters()));
    assert!(new
        .tracks
        .iter()
        .zip(&last.tracks)
        .all(|(a, b)| a.lane == b.lane));
    let out = a.dir.path().join("again.wav");
    render(new, &out, Options::default(), &Default::default())?;
    let again: Vec<f32> = hound::WavReader::open(&out)?
        .samples::<f32>()
        .collect::<Result<_, _>>()?;
    assert!(again == mix, "the file sounds different");
    let other = a.dir.path().join("Again.tcs");
    new.save(&other, false)?;
    assert!(std::fs::read(&file)? == std::fs::read(&other)?);
    Ok(())
}
