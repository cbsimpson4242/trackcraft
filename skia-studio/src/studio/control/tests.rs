// SPDX-License-Identifier: GPL-3.0-or-later
//! Whole devices against the whole program: bytes go in at one end of a cable
//! that exists in memory, and the project and the bytes that come back are
//! looked at.
use super::{pages::Kind, ports::memory::Studio as Desk, remote::Place, *};
use crate::{
    audio::simulated::Output as Device,
    session::{
        control::{valid, Output, Signal, Slot},
        expression::{Lane, LIFE},
        mpe::Zones,
        Instrument, Note, BAR,
    },
};
use launch::Now;

pub(in crate::studio) struct Rig {
    pub a: Studio,
    pub desk: Desk,
    /// The audio device, and frames it has played.
    pub out: Option<Device>,
    /// What it played, the left side.
    pub heard: Vec<f32>,
    _dir: tempfile::TempDir,
}
impl std::ops::Deref for Rig {
    type Target = Studio;
    fn deref(&self) -> &Studio {
        &self.a
    }
}
impl std::ops::DerefMut for Rig {
    fn deref_mut(&mut self) -> &mut Studio {
        &mut self.a
    }
}
impl Rig {
    pub fn new(mut a: Studio, ports: &[(&str, &str)]) -> Result<Self> {
        let desk = Desk::default();
        for (id, name) in ports {
            desk.plug(id, name);
        }
        let dir = tempfile::tempdir()?;
        a.control.ports = Ports::new(Arc::new(desk.clone()));
        a.control.folder = Some(dir.path().into());
        a.control_profiles();
        a.control.ports.refresh();
        Ok(Self {
            a,
            desk,
            out: None,
            heard: vec![],
            _dir: dir,
        })
    }
    /// The demo song with one controller that runs a profile.
    pub fn surface(profile: &str) -> Result<Self> {
        let mut r = Self::new(Studio::new(None)?, &[("dev", "Device")])?;
        let s = r.control.ports.setup_mut("dev");
        (s.roles.surface, s.roles.notes) = (true, true);
        s.profile = Some(profile.into());
        r.tick()?;
        assert!(r.profile_of("dev").is_some(), "{profile}");
        Ok(r)
    }
    /// Send bytes and let the program take them in.
    pub fn send(&mut self, bytes: &[u8]) -> Result<()> {
        self.send_from("dev", bytes)
    }
    pub fn send_from(&mut self, id: &str, bytes: &[u8]) -> Result<()> {
        self.desk.send(id, bytes);
        // That the bytes are gone is not enough: whoever took them may not have
        // handed them on yet.
        audio::tests::wait("nobody took the message", || {
            self.desk.done(id) || !self.a.control.ports.reads(id)
        });
        self.tick()
    }
    /// What the device was sent since the last time.
    pub fn back(&mut self) -> Vec<u8> {
        self.back_from("dev")
    }
    pub fn back_from(&mut self, id: &str) -> Vec<u8> {
        self.told();
        self.desk.take(id)
    }
    /// Wait until the devices have all that they were to get by now.
    pub fn told(&mut self) {
        self.a.control.external.caught_up();
        self.a.sync.caught_up();
        audio::tests::wait("a port takes nothing", || self.a.control.ports.written());
    }
    pub fn play(&mut self) -> Result<()> {
        self.a.live.desk = Some(vec![]);
        self.action(Play)?;
        self.out = self.a.live.desk.as_mut().and_then(Vec::pop);
        Ok(())
    }
    /// Let the device play on, without waiting for real time.
    pub fn run(&mut self, frames: usize) -> Result<()> {
        let mut left = frames;
        while left > 0 {
            let n = left.min(480);
            if let Some(d) = self.a.live.desk.as_mut().and_then(Vec::pop) {
                self.out = Some(d);
            }
            if let Some(out) = &mut self.out {
                self.heard.extend(out.play(n, Instant::now()));
            }
            left -= n;
            self.tick()?;
        }
        // The threads that send go by the time since the last block.
        self.a.control.external.played(480);
        self.a.sync.played(480);
        self.told();
        Ok(())
    }
}
pub(super) fn at(a: &Studio, track: usize, p: &Param) -> f32 {
    let (s, owner) = (&a.now.session, Owner::Track(track));
    // Older names stand for what does the same now.
    match s.successor(owner, p) {
        Some(m) => m.back(auto::read(s, owner, &m.to).unwrap()),
        None => auto::read(s, owner, p).unwrap(),
    }
}
pub(super) fn near(a: f32, b: f32) {
    assert!((a - b).abs() < 2e-3, "{a} is not {b}");
}

// ----------------------------------------------------------------- mapping

#[test]
fn any_kind_of_control_can_be_learned_for_any_parameter() -> Result<()> {
    let mut r = Rig::new(Studio::new(None)?, &[("keys", "Keys")])?;
    assert!(
        r.learn(Owner::Track(0), Param::Volume, 1).is_err(),
        "no port"
    );
    r.control.ports.setup_mut("keys").roles.notes = true;
    r.tick()?;
    let cutoff = auto::list(&r.now.session, Owner::Track(0))
        .into_iter()
        .find(|p| matches!(p, Param::Insert { .. }))
        .unwrap();
    // A pair of controllers for a filter of the selected track.
    r.learn(Owner::Track(0), cutoff.clone(), 1)?;
    r.send_from("keys", &[0xb2, 20, 64])?;
    r.send_from("keys", &[0xb2, 52, 3])?;
    let m = r.now.session.mappings[0].clone();
    assert_eq!(m.from.signal, Signal::Fine(20));
    assert_eq!((m.from.port.as_str(), m.from.channel), ("keys", Some(2)));
    assert_eq!(m.to, Goal::Selected(cutoff.clone()));
    assert!(r.control.ports.setups["keys"].roles.surface);
    assert_eq!(r.learned(Owner::Track(0), &cutoff).0, "CC 20+52");
    // It has to pass the value before it moves it.
    let old = at(&r, 0, &cutoff);
    r.send_from("keys", &[0xb2, 20, 0, 0xb2, 52, 0])?;
    assert_eq!(at(&r, 0, &cutoff), old);
    r.send_from("keys", &[0xb2, 20, 127, 0xb2, 52, 127])?;
    near(at(&r, 0, &cutoff), 1.);
    r.send_from("keys", &[0xb2, 20, 64, 0xb2, 52, 0])?;
    near(at(&r, 0, &cutoff), 0.5);
    // Another channel is another control.
    r.send_from("keys", &[0xb3, 20, 0, 0xb3, 52, 0])?;
    near(at(&r, 0, &cutoff), 0.5);
    // All of that was one gesture after the mapping itself.
    r.action(Undo)?;
    assert_eq!(at(&r, 0, &cutoff), old);
    assert_eq!(r.now.session.mappings.len(), 1);

    // NRPN, the wheel, pressure and a key, each on something else.
    for (param, learn, full, signal) in [
        (
            Param::Balance,
            &[0xb0u8, 99, 1, 98, 2, 6, 60][..],
            &[0xb0u8, 99, 1, 98, 2, 6, 127, 38, 127][..],
            Signal::Nrpn(130),
        ),
        (
            Param::Tremolo,
            &[0xe0, 0, 70],
            &[0xe0, 127, 127],
            Signal::Bend,
        ),
        (Param::Room, &[0xd0, 40], &[0xd0, 127], Signal::Pressure),
    ] {
        r.learn(Owner::Track(0), param.clone(), 1)?;
        r.send_from("keys", learn)?;
        let m = r.now.session.mappings.last().unwrap();
        assert_eq!(
            (m.from.signal, &m.to),
            (signal, &Goal::Selected(param.clone()))
        );
        let at_last = r.now.session.mappings.len() - 1;
        let spot = Spot {
            scope: Scope::Project,
            profile: String::new(),
            at: at_last,
        };
        r.mapping_change(&spot, |m| m.takeover = Takeover::Jump);
        r.send_from("keys", full)?;
        near(at(&r, 0, &param), 1.);
    }
    r.learn(Owner::Track(0), Param::Mute, 1)?;
    r.send_from("keys", &[0x90, 40, 90, 0x80, 40, 0])?;
    assert!(!r.now.session.tracks[0].lane.mute);
    r.send_from("keys", &[0x90, 40, 90, 0x80, 40, 0])?;
    assert!(r.now.session.tracks[0].lane.mute, "a key is a switch");
    r.send_from("keys", &[0x90, 40, 90, 0x80, 40, 0])?;
    assert!(!r.now.session.tracks[0].lane.mute);
    // The mappings follow the selection, and forgetting one works.
    r.action(Select(2))?;
    r.send_from("keys", &[0xd0, 127])?;
    near(at(&r, 2, &Param::Room), 1.);
    r.learn(Owner::Track(2), Param::Room, -1)?;
    assert_eq!(r.learned(Owner::Track(2), &Param::Room).0, "Learn");
    Ok(())
}

#[test]
fn a_controller_sets_the_tempo_and_the_project_goes_along_once() -> Result<()> {
    let mut r = Rig::new(Studio::new(None)?, &[("keys", "Keys")])?;
    r.control.ports.setup_mut("keys").roles.notes = true;
    r.tick()?;
    r.tempo_page()?;
    r.learn(Owner::PROJECT, Param::Tempo, 1)?;
    r.send_from("keys", &[0xb0, 21, 60])?;
    let m = r.now.session.mappings[0].clone();
    assert_eq!(m.to, Goal::Bus(0, Param::Tempo));
    assert_eq!(r.learned(Owner::PROJECT, &Param::Tempo).0, "CC 21");
    r.control.fresh = None;
    let (steps, bpm) = (r.undo.len(), r.now.session.bpm);
    r.send_from("keys", &[0xb0, 21, 0])?;
    r.send_from("keys", &[0xb0, 21, 127])?;
    r.send_from("keys", &[0xb0, 21, 64])?;
    // It is on show at once, and the project follows once the knob rests.
    let (shown, _) = r.tempo.turned.context("the knob passed the tempo")?;
    assert_eq!(r.now.session.bpm, bpm);
    near(r.param_now(Owner::PROJECT, &Param::Tempo).unwrap(), {
        auto::song::norm(shown.f64())
    });
    r.tempo_settled(Instant::now() + Duration::from_secs(1))?;
    assert_eq!((r.now.session.bpm, r.tempo.turned), (shown, None));
    assert!((shown.f64() - 120.7).abs() < 0.2, "{shown}");
    assert_eq!(r.undo.len(), steps + 1);
    r.action(Undo)?;
    assert_eq!(r.now.session.bpm, bpm);
    r.learn(Owner::PROJECT, Param::Tempo, -1)?;
    assert!(r.now.session.mappings.is_empty());
    Ok(())
}

#[test]
fn a_knob_without_end_is_found_out_while_it_is_learned() -> Result<()> {
    let mut r = Rig::new(Studio::new(None)?, &[("keys", "Keys")])?;
    r.control.ports.setup_mut("keys").roles.surface = true;
    r.tick()?;
    r.learn(Owner::Track(0), Param::Volume, 1)?;
    let before = at(&r, 0, &Param::Volume);
    r.send_from("keys", &[0xb0, 30, 65, 0xb0, 30, 65, 0xb0, 30, 66])?;
    assert_eq!(r.now.session.mappings[0].reading, Reading::Offset);
    let first = at(&r, 0, &Param::Volume);
    r.send_from("keys", &[0xb0, 30, 63])?;
    near(at(&r, 0, &Param::Volume), first - 1. / 128.);
    assert!((first - before).abs() < 0.04);
    Ok(())
}

#[test]
fn mappings_stay_where_they_are_kept() -> Result<()> {
    let mut r = Rig::surface("Keyboard with 8 knobs and 8 faders")?;
    let learn = |r: &mut Rig, scope, cc: u8, p: Param| -> Result<()> {
        r.control.scope = scope;
        r.learn(Owner::Track(0), p, 1)?;
        r.send(&[0xb0, cc, 9])?;
        r.control.fresh = None;
        Ok(())
    };
    learn(&mut r, Scope::Project, 80, Param::Balance)?;
    learn(&mut r, Scope::Global, 81, Param::Room)?;
    learn(&mut r, Scope::Profile, 82, Param::Tremolo)?;
    assert_eq!(r.mapping_spots().len(), 3);
    assert_eq!(r.control.global.len(), 1);
    // The project's go with its file.
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("mapped.tcs");
    r.now.session.save(&path, false)?;
    let again = Session::open(&path)?;
    assert_eq!(again.mappings, r.now.session.mappings);
    assert!(valid(&again.mappings));
    // Another run finds the others, and the port with its role and profile.
    let mut b = Studio::new(None)?;
    b.control.ports = Ports::new(Arc::new(r.desk.clone()));
    let folder = r.control.folder.clone();
    b.load_control(folder);
    assert_eq!(b.control.global, r.control.global);
    assert_eq!(b.control.ports.setups, r.control.ports.setups);
    let spots = b.mapping_spots();
    assert_eq!(spots.len(), 2);
    assert_eq!(spots[1].scope, Scope::Profile);
    assert_eq!(b.mapping(&spots[1]).unwrap().from.signal, Signal::Cc(82));
    // A project's own mapping comes before one for every project.
    r.control.global[0].from.signal = Signal::Cc(80);
    let spots = r.control_spots(
        "dev",
        &Move {
            channel: 0,
            signal: Signal::Cc(80),
            value: Value::By(1),
        },
    );
    assert_eq!((spots.len(), spots[0].scope), (1, Scope::Project));
    // Removing and moving them works for all three places.
    r.open_control(Kind::Mappings)?;
    for _ in 0..3 {
        r.refresh_tools(740.);
        r.control_tool(3, 1)?;
    }
    assert!(r.mapping_spots().is_empty());
    let text = std::fs::read_to_string(r.control.folder.as_ref().unwrap().join("midi.json"))?;
    assert!(!text.contains("\"cc\""));
    Ok(())
}

#[test]
fn a_damaged_settings_file_is_kept_and_does_no_harm() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("midi.json");
    std::fs::write(&path, "{ not json")?;
    let mut a = Studio::new(None)?;
    a.control.ports = Ports::new(Arc::new(Desk::default()));
    a.load_control(Some(dir.path().into()));
    assert!(a.status.contains("could not be read"));
    a.control_store();
    let old = std::fs::read_to_string(dir.path().join("midi.json.old"))?;
    assert_eq!(old, "{ not json");
    assert!(control_read(&path)?.is_some());
    // Somebody who looks there finds how to write a profile.
    let example = std::fs::read_to_string(dir.path().join("controllers/example.txt"))?;
    assert_eq!(example, profile::EXAMPLE);
    Ok(())
}

#[test]
fn mapped_moves_are_written_to_curves_when_they_came_in() -> Result<()> {
    let mut r = Rig::new(Studio::new(None)?, &[("keys", "Keys")])?;
    r.control.ports.setup_mut("keys").roles.surface = true;
    r.tick()?;
    r.learn(Owner::Track(0), Param::Balance, 1)?;
    r.send_from("keys", &[0xb0, 30, 60])?;
    r.mapping_change(
        &Spot {
            scope: Scope::Project,
            profile: String::new(),
            at: 0,
        },
        |m| m.takeover = Takeover::Jump,
    );
    r.play()?;
    r.run(9_600)?;
    r.envelope.mode = 1;
    let rest = at(&r, 0, &Param::Balance);
    r.send_from("keys", &[0xb0, 30, 127])?;
    r.run(9_600)?;
    r.finish_write();
    let points = auto::points(&r.now.session, Owner::Track(0), &Param::Balance).unwrap();
    // The control itself stays, and the curve has the move.
    assert_eq!(at(&r, 0, &Param::Balance), rest);
    near(auto::value(&points, 12_000).unwrap(), 1.);
    near(auto::value(&points, 6_000).unwrap(), rest);
    r.pause()
}

// ---------------------------------------------------------------- profiles

#[test]
fn a_keyboard_with_knobs_and_faders_runs_the_mixer_and_the_device() -> Result<()> {
    let mut r = Rig::surface("Keyboard with 8 knobs and 8 faders")?;
    // Buttons that are lit say so at the start.
    let first = r.back();
    assert!(
        first.windows(3).any(|w| w == [0xb0, 113, 127]),
        "loop is on"
    );
    // Faders pick up: up through the value first.
    let volume = at(&r, 1, &Param::Volume);
    r.send(&[0xb0, 42, 0])?;
    assert_eq!(at(&r, 1, &Param::Volume), volume);
    r.send(&[0xb0, 42, 127])?;
    near(at(&r, 1, &Param::Volume), 1.);
    // A button of the first strip and its light.
    r.send(&[0xb0, 51, 127, 0xb0, 51, 0])?;
    assert!(r.now.session.tracks[0].lane.mute);
    assert_eq!(r.back(), [0xb0, 51, 127]);
    r.action(Undo)?;
    r.tick()?;
    assert_eq!(r.back(), [0xb0, 51, 0]);
    // The knobs are on the first device of the selected track.
    let (device, name) = r.remote_place().unwrap();
    let shown = r.remote(0).unwrap();
    assert!(
        matches!(device, Place::Insert(_) | Place::Instrument),
        "{name}"
    );
    let old = shown.value;
    r.send(&[0xb0, 21, 0, 0xb0, 21, 127])?;
    near(r.remote(0).unwrap().value, 1.);
    assert!(old < 1.);
    r.send(&[0xb0, 103, 127, 0xb0, 103, 0])?;
    assert_ne!(r.remote_place().unwrap(), (device, name));
    // Keys still play: they are not the surface's.
    let p = r.profile_of("dev").unwrap();
    assert!(!p.takes(LiveMidi::On {
        channel: 0,
        key: 60,
        velocity: 9
    }));
    Ok(())
}

/// More tracks than a surface has strips.
pub(super) fn wide() -> Result<Studio> {
    let mut a = Studio::new(None)?;
    for i in 0..14 {
        let mut t = a.now.session.tracks[i % 6].clone();
        t.lane.name = format!("Copy {i}");
        a.now.session.tracks.push(t);
    }
    a.tidy();
    Ok(a)
}

#[test]
fn a_surface_with_motors_shows_and_moves_the_mixer() -> Result<()> {
    // Its profile is suggested by the name of the port.
    let (all, _) = profile::load(None);
    let known = all.iter().find(|p| p.name == motors::NAME).unwrap();
    let port = known.names[0].clone();
    let mut r = Rig::new(wide()?, &[("dev", &port)])?;
    r.open_control(Kind::Ports)?;
    r.refresh_tools(740.);
    r.control_tool(5, 1)?;
    assert_eq!(
        r.control.ports.setups["dev"].profile.as_deref(),
        Some(motors::NAME)
    );
    r.tick()?;
    let first = r.back();
    let has = |all: &[u8], part: &[u8]| all.windows(part.len()).any(|w| w == part);
    // Both lines of the display at once.
    assert!(has(&first, b"\xf0\x00\x00\x66\x14\x12\x00Prism  Deep K "));
    assert!(has(&first, b"9L     C      C"));
    // The first fader is where 0.58 is on the scale, the light of the
    // selected strip is on, and the first knob's ring stands left of the
    // middle.
    let raw = (motors::position(0.29) * 16383.).round() as u16;
    assert!(has(&first, &[0xe0, (raw & 127) as u8, (raw >> 7) as u8]));
    assert!(has(&first, &[0x90, 24, 127]) && has(&first, &[0x90, 25, 0]));
    assert!(has(&first, &[0xb0, 0x30, 0x10 | 6]));
    assert!(r.back().is_empty(), "nothing has changed since");

    // A finger on fader 2 goes to the unity mark.
    r.send(&[0x90, 0x69, 127, 0xe1, 0x7f, 0x5f])?;
    near(at(&r, 1, &Param::Volume), motors::volume(12287. / 16368.));
    assert!((r.now.session.tracks[1].lane.volume - 1.).abs() < 0.01);
    let back = r.back();
    assert!(!back.windows(1).any(|b| b[0] == 0xe1), "the motor is off");
    assert!(has(&back, b"0.0dB"), "the strip shows the level");
    r.send(&[0x90, 0x69, 0])?;
    let back = r.back();
    assert!(has(&back, b"C     "), "and the pan again");
    // An undo moves the motor back.
    r.action(Undo)?;
    r.tick()?;
    assert!(r.back().contains(&0xe1));

    // Knobs turn pan by hundredths, and a press centres it.
    let pan = at(&r, 0, &Param::Balance);
    r.send(&[0xb0, 0x10, 0x05])?;
    near(at(&r, 0, &Param::Balance), pan + 0.05);
    r.send(&[0xb0, 0x10, 0x43, 0x90, 0x20, 127])?;
    near(at(&r, 0, &Param::Balance), 0.5);
    assert!(has(&r.back(), &[0xb0, 0x30, 0x56]));

    // Mute, solo, arm and select on the window, and the window moves.
    r.send(&[0x90, 0x12, 127, 0x90, 0x12, 0])?;
    assert!(r.now.session.tracks[2].lane.mute);
    assert!(has(&r.back(), &[0x90, 0x12, 127]));
    r.send(&[0x90, 0x09, 127, 0x90, 0x01, 127])?;
    assert!(r.now.session.tracks[1].lane.solo && r.live.armed(1));
    let back = r.back();
    assert!(has(&back, &[0x90, 115, 127]) && has(&back, &[0x90, 1, 127]));
    r.send(&[0x90, 0x2f, 127])?;
    assert!(has(&r.back(), b"Copy 2 Copy 3 "));
    r.send(&[0x90, 0x1b, 127])?;
    assert_eq!(r.now.track, 11);
    r.send(&[0x90, 0x2f, 127, 0x90, 0x2f, 127])?;
    assert_eq!(r.control.units[0].bank, 12, "the last window is full");
    r.send(&[0x90, 0x30, 127])?;
    assert_eq!(r.control.units[0].bank, 11);
    // Selecting a track elsewhere brings its page.
    r.action(Select(2))?;
    r.tick()?;
    assert_eq!(r.control.units[0].bank, 0);

    // Transport and its lights. The time display counts along.
    r.send(&[0x90, 0x09, 127])?;
    assert!(!r.now.session.tracks[1].lane.solo);
    r.back();
    r.a.live.desk = Some(vec![]);
    r.send(&[0x90, 0x5e, 127, 0x90, 0x5e, 0])?;
    assert!(r.play.is_some());
    let back = r.back();
    assert!(has(&back, &[0x90, 0x5e, 127]) && has(&back, &[0x90, 0x5d, 0]));
    r.run(RATE as usize)?;
    let back = r.back();
    // Two beats in: the digit of the beat, with its point.
    assert!(has(&back, &[0xb0, 0x45, b'3' | 0x40]), "{back:x?}");
    assert!(
        back.windows(2).any(|w| w[0] == 0xd0 && w[1] & 15 > 0),
        "meters"
    );
    r.send(&[0x90, 0x5d, 127])?;
    assert!(r.play.is_none() && r.cursor == 0);
    // Moving on by bars while it stands.
    r.send(&[0x90, 0x5c, 127, 0x90, 0x5c, 127, 0x90, 0x5b, 127])?;
    assert_eq!(r.cursor, 96_000);
    r.send(&[0xb0, 0x3c, 1])?;
    assert_eq!(r.cursor, 102_000);
    // Loop and metronome.
    let looping = r.looping;
    r.send(&[0x90, 0x56, 127, 0x90, 0x59, 127])?;
    assert!(r.looping != looping && r.control.click);
    Ok(())
}

/// Settings of ports that were kept when the profile had another name.
#[test]
fn a_port_keeps_its_profile_under_the_name_of_today() -> Result<()> {
    let mut r = Rig::new(wide()?, &[("dev", "Device")])?;
    let s = r.control.ports.setup_mut("dev");
    (s.roles.surface, s.profile) = (true, Some(motors::NAME.into()));
    r.control_store();
    let file = r.control_file().unwrap();
    let text = std::fs::read_to_string(&file)?;
    let older = text.replace(motors::NAME, "Mackie Control");
    assert_ne!(older, text);
    std::fs::write(&file, &older)?;
    let folder = r.control.folder.clone();
    r.load_control(folder);
    assert_eq!(r.profile_of("dev").unwrap().name, motors::NAME);
    // Reading rewrites nothing.
    assert_eq!(std::fs::read_to_string(&file)?, older);
    Ok(())
}

#[test]
fn a_surface_with_motors_turns_sends_and_devices() -> Result<()> {
    let mut a = wide()?;
    let bus = audio::routing::Bus {
        id: 4,
        name: "Hall".into(),
        ..Default::default()
    };
    a.now.session.routing.buses.push(bus);
    let send = audio::routing::Send {
        bus: 4,
        level: 0.,
        pre: false,
    };
    a.now.session.tracks[1].lane.routing.sends.push(send);
    let mut r = Rig::new(a, &[("dev", "Device")])?;
    let s = r.control.ports.setup_mut("dev");
    (s.roles.surface, s.profile) = (true, Some(motors::NAME.into()));
    r.tick()?;
    // Sends: only the second track has one there. The others have the room.
    r.send(&[0x90, 0x29, 127, 0xb0, 0x11, 40])?;
    near(at(&r, 1, &Param::Send(4)), 0.4);
    r.send(&[0xb0, 0x10, 10])?;
    near(at(&r, 0, &Param::Room), 0.1);
    // Flipped, the faders have them.
    r.send(&[0x90, 0x32, 127, 0xe1, 0, 0])?;
    near(at(&r, 1, &Param::Send(4)), 0.);
    let volume = at(&r, 1, &Param::Volume);
    r.send(&[0xb0, 0x11, 1, 0x90, 0x32, 127])?;
    near(at(&r, 1, &Param::Volume), volume + 0.01);
    // The device in focus, page by page.
    r.back();
    r.send(&[0x90, 0x2b, 127])?;
    let shown = r.remote(0).unwrap();
    let name = &shown.name[..shown.name.len().min(6)];
    let back = r.back();
    assert!(back.windows(name.len()).any(|w| w == name.as_bytes()));
    r.send(&[0xb0, 0x10, 0x41])?;
    let step = if shown.steps > 0 {
        1. / shown.steps as f32
    } else {
        0.01
    };
    near(r.remote(0).unwrap().value, (shown.value - step).max(0.));
    let device = r.control.focus.device;
    r.send(&[0x90, 0x2b, 127])?;
    assert_ne!(r.control.focus.device, device, "again is the next device");
    // A device that asks who is there is told.
    let ask = [
        0xf0, 0, 0, 0x66, 0x14, 1, 1, 2, 3, 4, 5, 6, 7, 9, 9, 9, 9, 0xf7,
    ];
    r.send(&ask)?;
    let back = r.back();
    let answer = motors::Surface::answer(&ask).unwrap();
    assert!(back.windows(answer.len()).any(|w| w == answer));
    // Without the role it goes dark.
    r.control.ports.setup_mut("dev").roles.surface = false;
    r.control.ports.setup_mut("dev").roles.instrument = true;
    r.tick()?;
    assert!(r.back().windows(3).any(|w| w == [0xe1, 0, 0]));
    Ok(())
}

#[test]
fn pads_show_and_launch_a_window_of_the_grid() -> Result<()> {
    let mut a = wide()?;
    let s = &mut a.now.session;
    for i in 0..s.tracks.len() {
        s.tracks[i].lane.slots = Some(vec![None; 30]);
        for j in [0, 1, 20] {
            if (i + j) % 3 != 1 {
                s.set_slot(i, j, Some(0))?;
            }
        }
    }
    a.grid_tidy();
    let mut r = Rig::new(a, &[("dev", "Device")])?;
    let setup = r.control.ports.setup_mut("dev");
    setup.roles.surface = true;
    setup.profile = Some("Grid of 8 by 8 pads".into());
    r.tick()?;
    let first = r.back();
    let color = |all: &[u8], note: u8| {
        let mut found = all.chunks(3).filter(|m| m[0] == 0x90 && m[1] == note);
        found.next_back().map(|m| m[2])
    };
    // Track 1, scene 1 at the top left. Track 2 has nothing there.
    assert_eq!(color(&first, 92), Some(13));
    assert_eq!(color(&first, 93), Some(0));
    assert_eq!(color(&first, 36), Some(0));
    // An armed track is another colour where it is empty.
    r.arm(1)?;
    r.tick()?;
    assert_eq!(color(&r.back(), 93), Some(7));
    r.arm(1)?;

    r.a.live.desk = Some(vec![]);
    r.send(&[0x90, 92, 100])?;
    r.run(4_800)?;
    assert_eq!(r.live.state(0, 0), Now::Playing);
    assert_eq!(color(&r.back(), 92), Some(21));
    r.send(&[0x80, 92, 0])?;
    // The next one waits for its turn, in a colour of its own.
    r.send(&[0x90, 94, 100, 0x80, 94, 0])?;
    r.run(480)?;
    let back = r.back();
    assert!(matches!(color(&back, 94), Some(21 | 23)), "{back:?}");
    // An empty pad stops its track.
    r.send(&[0x90, 92 - 16, 100, 0x80, 92 - 16, 0])?;
    r.run(200_000)?;
    assert_ne!(r.live.state(0, 0), Now::Playing);
    // Scenes and stops at the side.
    r.send(&[0x90, 101, 100])?;
    r.run(200_000)?;
    assert_eq!(r.live.state(1, 1), Now::Playing);
    r.back();
    r.pause()?;
    r.tick()?;
    assert_eq!(color(&r.back(), 101), Some(0));

    // Beyond sixteen scenes, and further tracks.
    for _ in 0..13 {
        r.send(&[0xb0, 105, 127, 0xb0, 105, 0])?;
    }
    r.send(&[0xb0, 107, 127])?;
    assert_eq!(r.control.units[0].grid, (1, 13));
    r.back();
    // Scene 21 on track 2 is the first column, eighth row.
    r.send(&[0x90, 36, 100])?;
    r.run(4_800)?;
    assert_eq!(r.live.state(1, 20), Now::Playing);
    assert_eq!(color(&r.back(), 36), Some(21));
    r.pause()
}

#[test]
fn the_scene_keys_of_old_are_a_profile_now() -> Result<()> {
    let mut a = Studio::new(None)?;
    a.now.session.tracks[0].lane.slots = Some(vec![None; 16]);
    a.now.session.set_slot(0, 2, Some(0))?;
    a.grid_tidy();
    let mut r = Rig::new(a, &[("dev", "Device")])?;
    let setup = r.control.ports.setup_mut("dev");
    (setup.roles.surface, setup.roles.notes) = (true, true);
    setup.profile = Some("Scene keys 36 to 51".into());
    r.tick()?;
    r.back();
    r.a.live.desk = Some(vec![]);
    r.send(&[0x90, 38, 100, 0x80, 38, 0])?;
    r.run(4_800)?;
    assert_eq!(r.live.state(0, 2), Now::Playing);
    assert_eq!(r.back(), [0xbf, 18, 127]);
    r.pause()?;
    r.tick()?;
    assert_eq!(r.back(), [0xbf, 18, 0]);
    Ok(())
}

#[test]
fn a_surface_that_comes_back_is_told_everything_again() -> Result<()> {
    let mut r = Rig::surface("Keyboard with 8 knobs and 8 faders")?;
    r.learn(Owner::Track(0), Param::Tremolo, 1)?;
    r.send(&[0xb0, 90, 5])?;
    r.back();
    r.desk.unplug("dev");
    audio::tests::wait("nobody saw it go", || !r.control.ports.reads("dev"));
    r.control.ports.refresh();
    let _ = r.tick();
    assert!(r.status.contains("disconnected"), "{}", r.status);
    assert!(r.control.units.is_empty());
    r.action(Mute(0))?;
    r.desk.plug("dev", "Device");
    r.control.ports.refresh();
    let began = Instant::now();
    while r.control.units.is_empty() {
        assert!(began.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(20));
        let _ = r.tick();
    }
    assert!(r.back().windows(3).any(|w| w == [0xb0, 51, 127]));
    // The mapping goes on, and so do the faders.
    r.send(&[0xb0, 90, 0, 0xb0, 90, 127])?;
    near(at(&r, 0, &Param::Tremolo), 1.);
    Ok(())
}

// --------------------------------------------------------- remote controls

#[test]
fn every_device_has_pages_and_they_travel_with_it() -> Result<()> {
    use crate::audio::instruments::{self as inst, Patch};
    let mut a = Studio::new(None)?;
    // Every built-in instrument has knobs without anybody making them.
    for kind in inst::Kind::ALL {
        let mut seq = session::Sequence::new(120, 1);
        seq.play_with(inst::factory(kind).remove(0));
        let t = session::sequence::instrument_track("I".into(), seq, 0, vec![]);
        let Ok(t) = t else { continue };
        a.now.session.tracks[0] = t;
        a.control.focus = Default::default();
        let pages = remote::pages(&a.now.session, 0, Place::Instrument);
        let all = remote::params(&a.now.session, 0, Place::Instrument);
        let slots: Vec<_> = pages
            .iter()
            .flat_map(|p| p.slots.iter().flatten())
            .map(|s| s.param.clone())
            .collect();
        // Each parameter once and in order.
        assert_eq!(slots, all[..slots.len()], "{kind:?}");
        assert!(pages[0].slots.iter().flatten().count() >= 3, "{kind:?}");
        let mut names: Vec<_> = pages.iter().map(|p| &p.name).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), pages.len(), "{kind:?}: names tell them apart");
    }
    // The rest of a track: chain devices, a module, and a patch.
    a = Studio::new(None)?;
    let mut rack = audio::sound::Patch {
        enabled: true,
        ..Default::default()
    };
    for kind in audio::sound::Kind::ALL.into_iter().take(2) {
        rack.modules.push(audio::sound::Module::new(kind));
    }
    rack.modules[1].id = 1;
    a.now.session.tracks[0].lane.sound = rack;
    a.now.session.tracks[0].lane.modular = audio::modular::Patch::preset(0);
    let places = remote::places(&a.now.session.tracks[0].lane);
    for (p, name) in &places {
        let pages = remote::pages(&a.now.session, 0, *p);
        assert!(!pages.is_empty(), "{name}");
    }
    assert!(places.iter().any(|p| matches!(p.0, Place::Module(1))));

    // Editing one makes the pages the device's own, as one undo step.
    let module = places.iter().position(|p| matches!(p.0, Place::Module(1)));
    a.control.focus.device = module.unwrap();
    let before = a.remote(0).unwrap();
    let steps = a.undo.len();
    a.control.focus.slot = 0;
    a.remote_choose(1)?;
    assert_ne!(a.remote(0).unwrap().param, before.param);
    a.remote_rename(true, "  Mine ")?;
    a.remote_rename(false, "Page of mine")?;
    assert_eq!(a.remote(0).unwrap().name, "Mine");
    a.remote_add()?;
    assert_eq!(a.remote_page().unwrap().2, 2);
    assert!(a.remote(0).is_none());
    a.remote_choose(-1)?;
    assert!(a.remote(0).is_some());
    assert_eq!(a.undo.len(), steps + 5);
    // They are part of the rack, so they go where it goes.
    let rack = a.now.session.tracks[0].lane.sound.clone();
    let text = serde_json::to_string(&rack)?;
    let back: audio::sound::Patch = serde_json::from_str(&text)?;
    assert_eq!(back, rack);
    assert_eq!(back.remotes.0.len(), 2);
    a.now.session.tracks[3].lane.sound = back;
    a.now.track = 3;
    let places = remote::places(&a.now.session.tracks[3].lane);
    let module = places.iter().position(|p| matches!(p.0, Place::Module(1)));
    a.control.focus = remote::Focus {
        device: module.unwrap(),
        ..Default::default()
    };
    assert_eq!(a.remote(0).unwrap().name, "Mine");
    // And with a preset of an instrument.
    let mut p = Patch::new(inst::Kind::Fm);
    assert!(!serde_json::to_string(&p)?.contains("remotes"));
    p.remotes.0.push(session::control::Page {
        name: "One".into(),
        slots: std::array::from_fn(|i| {
            (i == 3).then(|| Slot {
                name: "X".into(),
                ..Slot::new(Param::Macro(1))
            })
        }),
        ..Default::default()
    });
    let back: Patch = serde_json::from_str(&serde_json::to_string(&p)?)?;
    assert_eq!(back, p);
    // The oldest instruments have them, too.
    let seq = session::Sequence::new(120, 1);
    let old = session::sequence_track("Old".into(), seq, Voice::Saw, 0, &[])?;
    a.now.session.tracks[3] = old;
    a.control.focus = Default::default();
    assert_eq!(a.remote_place().unwrap().0, Place::Instrument);
    assert!(a.remote(0).unwrap().name == "Attack");
    a.remote_rename(true, "Bite")?;
    let seq = a.now.session.tracks[3].lane.sequence.clone().unwrap();
    let text = serde_json::to_string(&seq)?;
    assert_eq!(serde_json::from_str::<session::Sequence>(&text)?, seq);
    assert_eq!(a.remote(0).unwrap().name, "Bite");
    // Back to what is made for it.
    a.now.track = 0;
    let places = remote::places(&a.now.session.tracks[0].lane);
    a.control.focus.device = places
        .iter()
        .position(|p| matches!(p.0, Place::Module(1)))
        .unwrap();
    a.remote_reset()?;
    assert_eq!(a.remote(0).unwrap(), before);
    assert!(a.now.session.tracks[0].lane.sound.remotes.is_empty());
    Ok(())
}

#[test]
fn a_focused_control_goes_to_a_free_knob_of_its_device() -> Result<()> {
    let mut a = Studio::new(None)?;
    a.now.session.tracks[0].lane.sound = {
        let mut p = audio::sound::Patch {
            enabled: true,
            ..Default::default()
        };
        p.modules
            .push(audio::sound::Module::new(audio::sound::Kind::ALL[0]));
        p
    };
    a.action(Action::Tab(Tab::Tools(6)))?;
    a.refresh_tools(740.);
    let k = (0..a.panel.tools.len()).find(|&i| a.parameter(Tool(i)).is_some());
    a.panel.focus = k;
    let (_, param) = a.focused_parameter().unwrap();
    a.remote_take()?;
    let page = a.remote_page().unwrap().0;
    let slots: Vec<_> = page.slots.iter().flatten().map(|s| &s.param).collect();
    assert!(slots.contains(&&param));
    assert!(matches!(a.remote_place().unwrap().0, Place::Module(_)));
    Ok(())
}

/// A project whose first track has a sound with a device of this kind.
pub(super) fn racked(kind: audio::sound::Kind) -> Result<Studio> {
    let mut a = Studio::new(None)?;
    let mut p = audio::sound::Patch {
        enabled: true,
        ..Default::default()
    };
    p.insert(None, audio::sound::Module::new(kind))?;
    a.now.session.tracks[0].lane.sound = p;
    Ok(a)
}
/// A patch with one node of every kind there is.
fn everything() -> Result<audio::modular::Patch> {
    use crate::audio::modular as m;
    let mut p = m::Patch {
        enabled: true,
        voices: 1,
        ..Default::default()
    };
    for &kind in m::Kind::ALL.iter() {
        p.add(m::Node::new(kind))?;
    }
    p.check()?;
    Ok(p)
}
/// Each parameter of a place is on one knob, in order, under a page name of
/// its own.
fn covers(a: &Studio, place: Place, settings: usize) {
    let s = &a.now.session;
    let all = remote::params(s, 0, place);
    assert_eq!(all.len(), settings, "{place:?}");
    let pages = remote::pages(s, 0, place);
    let slots = pages.iter().flat_map(|p| p.slots.iter().flatten());
    let slots: Vec<_> = slots.map(|s| s.param.clone()).collect();
    assert!(slots == all, "{place:?}: some settings have no knob");
    for p in &all {
        assert!(auto::info(s, Owner::Track(0), p).is_some(), "{p:?}");
        assert!(auto::read(s, Owner::Track(0), p).is_some(), "{p:?}");
    }
    let mut names: Vec<_> = pages.iter().map(|p| &p.name).collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), pages.len(), "{place:?}: names tell them apart");
}

#[test]
fn knobs_reach_every_setting_of_every_device_and_module() -> Result<()> {
    for kind in audio::sound::Kind::ALL {
        let a = racked(kind)?;
        let id = a.now.session.tracks[0].lane.sound.module(0).unwrap().id;
        covers(&a, Place::Module(id), kind.specs().len());
    }
    let mut a = Studio::new(None)?;
    let p = everything()?;
    let settings = p.nodes.iter().map(|n| n.params.len()).sum();
    a.now.session.tracks[0].lane.modular = p.clone();
    covers(&a, Place::Patch, settings);
    // The largest patch keeps pages of its own as well, and shows them before
    // anybody has to wait.
    let kinds = audio::modular::Kind::ALL.iter().cycle();
    let mut big = p;
    for &kind in kinds {
        if big.add(audio::modular::Node::new(kind)).is_err() {
            break;
        }
    }
    let settings: usize = big.nodes.iter().map(|n| n.params.len()).sum();
    assert!(settings > 1_024, "{settings}");
    a.now.session.tracks[0].lane.modular = big;
    covers(&a, Place::Patch, settings);
    let places = remote::places(&a.now.session.tracks[0].lane);
    let at = places.iter().position(|p| p.0 == Place::Patch).unwrap();
    a.control.focus.device = at;
    a.open_control(Kind::Remote)?;
    let began = crate::audio::pace::Watch::start();
    for _ in 0..20 {
        a.control_tools();
    }
    let each = began.elapsed() / 20;
    println!("{settings} settings on remote pages in {each:.1?}");
    assert!(cfg!(debug_assertions) || each < Duration::from_millis(16));
    a.remote_choose(1)?;
    assert!(a.now.session.tracks[0].lane.modular.valid());
    Ok(())
}

#[test]
fn every_device_and_module_can_be_moved_by_a_learned_control() -> Result<()> {
    // One control for the last setting of every kind of device and module,
    // found the way a person would: learned, then turned right up.
    let mut r = Rig::new(Studio::new(None)?, &[("keys", "Keys")])?;
    r.control.ports.setup_mut("keys").roles.surface = true;
    r.tick()?;
    for kind in audio::sound::Kind::ALL {
        r.a.now = racked(kind)?.now.clone();
        let id = r.now.session.tracks[0].lane.sound.module(0).unwrap().id;
        let all = remote::params(&r.now.session, 0, Place::Module(id));
        // A split has no settings of its own beyond where it splits.
        let Some(param) = all.last().cloned() else {
            continue;
        };
        r.learn(Owner::Track(0), param.clone(), 1)?;
        r.send_from("keys", &[0xb0, 20, 60])?;
        r.control.fresh = None;
        let spot = r.mapping_spots()[0].clone();
        r.mapping_change(&spot, |m| m.takeover = Takeover::Jump);
        for (sent, want) in [(0, 0.), (127, 1.)] {
            r.send_from("keys", &[0xb0, 20, sent])?;
            near(at(&r, 0, &param), want);
        }
        assert!(r.now.session.tracks[0].lane.sound.valid(), "{kind:?}");
    }
    // The modules of a patch all at once, each on a number of its own.
    let mut a = Studio::new(None)?;
    a.now.session.tracks[0].lane.modular = everything()?;
    let mut r = Rig::new(a, &[("keys", "Keys")])?;
    r.control.ports.setup_mut("keys").roles.surface = true;
    r.tick()?;
    let all = remote::params(&r.now.session, 0, Place::Patch);
    let mut firsts: Vec<Param> = vec![];
    for p in all {
        let node = |p: &Param| match p {
            Param::Node { node, .. } => *node,
            _ => unreachable!(),
        };
        let known = firsts.last().is_some_and(|x| node(x) == node(&p));
        if !known && auto::fixed(&r.now.session, Owner::Track(0), &p).is_none() {
            firsts.push(p);
        }
    }
    assert!(firsts.len() > 100, "{}", firsts.len());
    let mut bytes = vec![];
    for (i, p) in firsts.iter().enumerate() {
        let (high, low) = ((i >> 7) as u8 + 1, i as u8 & 127);
        let from = Source {
            port: "keys".into(),
            channel: Some(0),
            signal: Signal::Nrpn((high as u16) << 7 | low as u16),
        };
        let mut m = Mapping::new(from, Goal::Selected(p.clone()));
        m.takeover = Takeover::Jump;
        r.now.session.mappings.push(m);
        for (cc, v) in [(99, high), (98, low), (6, 127), (38, 127)] {
            bytes.extend([0xb0, cc, v]);
        }
    }
    for part in bytes.chunks(12 * 20) {
        r.send_from("keys", part)?;
    }
    for p in &firsts {
        near(at(&r, 0, p), 1.);
    }
    assert!(r.now.session.tracks[0].lane.modular.valid());
    Ok(())
}

/// A thread that is kept from its work between taking bytes and handing on what
/// they mean makes them late, and nothing gets lost.
#[test]
fn an_input_thread_that_is_held_up_loses_nothing() -> Result<()> {
    let mut r = Rig::new(racked(audio::sound::Kind::Saturator)?, &[("keys", "Keys")])?;
    r.control.ports.setup_mut("keys").roles.surface = true;
    r.tick()?;
    let id = r.now.session.tracks[0].lane.sound.module(0).unwrap().id;
    let param = remote::params(&r.now.session, 0, Place::Module(id))[0].clone();
    r.learn(Owner::Track(0), param.clone(), 1)?;
    r.send_from("keys", &[0xb0, 20, 60])?;
    let spot = r.mapping_spots()[0].clone();
    r.mapping_change(&spot, |m| m.takeover = Takeover::Jump);
    r.desk.slow("keys", Duration::from_millis(40));
    for (sent, want) in [(0, 0.), (127, 1.), (0, 0.)] {
        r.send_from("keys", &[0xb0, 20, sent])?;
        near(at(&r, 0, &param), want);
    }
    Ok(())
}

/// What a control moves in a device or a patch is heard at once, and playback
/// neither stops nor starts over for it.
#[test]
fn learned_controls_move_devices_and_patches_while_they_play() -> Result<()> {
    use crate::audio::{modular, sound};
    let mut a = racked(sound::Kind::Saturator)?;
    a.now.session.tracks.truncate(2);
    a.now.session.tracks[1].lane.modular = modular::Patch::preset(3);
    let mut r = Rig::new(a, &[("keys", "Keys")])?;
    r.control.ports.setup_mut("keys").roles.surface = true;
    r.tick()?;
    let module = remote::params(&r.now.session, 0, Place::Module(0));
    let find = |all: &[Param], name: &str, track| {
        let s = &r.now.session;
        let named = |p: &&Param| auto::info(s, Owner::Track(track), p).unwrap().name == name;
        all.iter().find(named).cloned()
    };
    let output = find(&module, "Output", 0).unwrap_or_else(|| module[module.len() - 1].clone());
    let nodes = remote::params(&r.now.session, 1, Place::Patch);
    let still = |p: &&Param| auto::fixed(&r.now.session, Owner::Track(1), p).is_none();
    let node = nodes.iter().rev().find(still).unwrap().clone();
    audio::routing::track_key(&mut r.now.session, 1)?;
    let id = r.now.session.tracks[1].lane.routing.id;
    for (cc, goal) in [
        (20, Goal::Selected(output.clone())),
        (21, Goal::Track(id, node.clone())),
    ] {
        let from = Source {
            port: "keys".into(),
            channel: None,
            signal: Signal::Cc(cc),
        };
        let mut m = Mapping::new(from, goal);
        m.takeover = Takeover::Jump;
        r.now.session.mappings.push(m);
    }
    r.play()?;
    r.run(9_600)?;
    let began = r.a.play.as_ref().unwrap().performed();
    for v in [0, 40, 90, 127] {
        r.send_from("keys", &[0xb0, 20, v, 0xb0, 21, v])?;
        r.run(960)?;
    }
    near(at(&r, 0, &output), 1.);
    near(at(&r, 1, &node), 1.);
    // Past the time after which an edit is handed over.
    std::thread::sleep(Duration::from_millis(300));
    r.run(960)?;
    let now = r.a.play.as_ref().unwrap().performed();
    assert_eq!(now - began, 5 * 960, "it went on without a restart");
    let base = r.a.live.base.as_ref().unwrap();
    assert_eq!(
        base.tracks[0].lane.sound,
        r.now.session.tracks[0].lane.sound
    );
    let patch = &r.now.session.tracks[1].lane.modular;
    assert_eq!(&base.tracks[1].lane.modular, patch);
    Ok(())
}

/// A row of the inspector has the focus while its page below keeps the place
/// where it was. What is learned and automated is the row.
#[test]
fn a_row_of_the_inspector_lends_its_focus_and_not_the_page_below() -> Result<()> {
    use crate::studio::inspector::Field;
    let a = racked(audio::sound::Kind::EqPlus)?;
    let mut r = Rig::new(a, &[("keys", "Keys")])?;
    r.control.ports.setup_mut("keys").roles.notes = true;
    r.tick()?;
    r.a.refresh_tools(740.);
    r.tick()?;
    let track = Owner::Track(r.now.track);
    for (k, (field, owner, param)) in [
        (Field::Volume, track, Param::Volume),
        (Field::Pan, track, Param::Balance),
        (Field::Desk(0), Owner::PROJECT, Param::Crossfade),
    ]
    .into_iter()
    .enumerate()
    {
        r.a.inspect_enter()?;
        let at = r.inspector.rows.iter().position(|w| w.field == field);
        r.a.inspector.at = at.with_context(|| format!("no row {field:?}"))?;
        assert_eq!(r.focused_parameter(), Some((owner, param.clone())));
        assert_eq!(r.strand_aim(), Some((owner, param.clone())));
        let learn = commands::registry().find("control.learn");
        r.perform(learn.context("no such action")?)?;
        r.send_from("keys", &[0xb0, 20 + k as u8, 0, 0xb0, 20 + k as u8, 90])?;
        let last = r.now.session.mappings.last().context("nothing learned")?;
        let told = format!("{:?}", last.to);
        assert!(told.contains(&format!("{param:?}")), "{told}");
    }
    // A row that is no setting has nothing to learn, whatever is below.
    r.a.inspect_enter()?;
    let at = r.inspector.rows.iter().position(|w| w.field == Field::Name);
    r.a.inspector.at = at.context("no name")?;
    assert_eq!(r.focused_parameter(), None);
    Ok(())
}

/// The focus of the newer pages is on a parameter, too: a point in the graph
/// of a device, and a knob on the canvas of a patch.
#[test]
fn graphs_and_canvases_lend_their_focus_to_learning_and_to_pages() -> Result<()> {
    let mut a = racked(audio::sound::Kind::EqPlus)?;
    a.now.session.tracks[0].lane.modular = audio::modular::Patch::preset(0);
    a.now.track = 0;
    let mut r = Rig::new(a, &[("keys", "Keys")])?;
    r.control.ports.setup_mut("keys").roles.notes = true;
    r.tick()?;
    let run = |r: &mut Rig, id: &str| {
        let i = commands::registry().find(id).context("no such action")?;
        r.perform(i)
    };
    run(&mut r, "go.device")?;
    r.a.refresh_tools(740.);
    r.tick()?;
    r.panel.focus = None;
    let (_, point) = r.focused_parameter().context("a point has the focus")?;
    assert!(matches!(point, Param::Module { .. }));
    run(&mut r, "control.learn")?;
    r.send_from("keys", &[0xb0, 30, 10])?;
    assert_eq!(r.now.session.mappings[0].to, Goal::Selected(point.clone()));
    run(&mut r, "remote.take")?;
    assert!(matches!(r.remote_place().unwrap().0, Place::Module(_)));

    r.action(Action::Tab(Tab::Tools(11)))?;
    r.panel.focus = None;
    r.patch_key(patch::Key::Tab(1), false)?;
    let mut steps = 0;
    while r.focused_parameter().is_none() {
        steps += 1;
        ensure!(steps < 40, "no knob got the focus");
        r.patch_key(patch::Key::Tab(1), false)?;
    }
    let (_, knob) = r.focused_parameter().context("a knob has the focus")?;
    assert!(matches!(knob, Param::Node { .. }));
    r.learn_focused()?;
    r.send_from("keys", &[0xb0, 31, 10])?;
    let last = r.now.session.mappings.last().unwrap();
    assert_eq!(last.to, Goal::Selected(knob));
    Ok(())
}

// ------------------------------------------------------------- MPE and notes

#[test]
fn a_performance_with_a_zone_is_recorded_with_its_curves() -> Result<()> {
    let mut r = Rig::new(
        Studio::new(None)?,
        &[("mpe", "Seaboard"), ("old", "Old keys")],
    )?;
    for id in ["mpe", "old"] {
        r.control.ports.setup_mut(id).roles.notes = true;
    }
    r.control.ports.set_zones("mpe", Zones::mpe());
    r.tick()?;
    let count = r.now.session.tracks.len();
    r.midi_tool(13, 1)?;
    assert!(r.midi_recording());
    // Two notes on one key, from two channels, that go apart.
    r.send_from("mpe", &[0x91, 60, 100, 0x92, 60, 90])?;
    for i in 0..8u8 {
        r.send_from("mpe", &[0xe1, 0, 64 + i, 0xd2, i * 18])?;
    }
    // The other keyboard has a key of its own there, too.
    r.send_from("old", &[0x91, 72, 80])?;
    r.send_from("mpe", &[0x81, 60, 0, 0x82, 60, 0])?;
    r.send_from("old", &[0x81, 72, 0])?;
    r.midi_tool(13, 1)?;
    assert_eq!(r.now.session.tracks.len(), count + 1);
    let seq = r.now.session.tracks[count].sequence()?;
    // Notes that begin together on one key fold into the longer one, so the
    // recorder is asked itself for both.
    assert!(seq.notes.len() >= 2, "{:?}", seq.notes);
    let bent = seq.notes.iter().find(|n| {
        let points = n.expression.curves.points(Lane::Pitch);
        points.is_some_and(|p| p.last().unwrap().1 > 400)
    });
    let pressed = seq.notes.iter().find(|n| {
        let points = n.expression.curves.points(Lane::Pressure);
        points.is_some_and(|p| p.last().unwrap().1 > 900)
    });
    assert!(bent.is_some() || pressed.is_some(), "{:?}", seq.notes);
    let plain = seq.notes.iter().find(|n| n.key == 72).unwrap();
    assert!(plain.expression.curves.is_empty());
    // It is there after saving, too.
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("mpe.tcs");
    r.now.session.save(&path, false)?;
    assert_eq!(Session::open(&path)?.tracks[count].sequence()?, seq);
    Ok(())
}

#[test]
fn a_track_only_hears_the_input_it_is_set_to() -> Result<()> {
    let mut r = Rig::new(Studio::new(None)?, &[("a", "One"), ("b", "Two")])?;
    for id in ["a", "b"] {
        r.control.ports.setup_mut(id).roles.notes = true;
    }
    r.tick()?;
    r.open_control(Kind::Track)?;
    r.refresh_tools(740.);
    // The second port, channel 3.
    r.control_tool(1, 1)?;
    r.control_tool(1, 1)?;
    for _ in 0..3 {
        r.control_tool(2, 1)?;
    }
    let track = r.now.track;
    let input = r.now.session.tracks[track].lane.midi.input.clone();
    assert_eq!((input.port.as_deref(), input.channel), (Some("b"), Some(2)));
    r.action(Action::Tab(Tab::Tools(3)))?;
    r.midi_tool(13, 1)?;
    r.send_from("a", &[0x92, 50, 100, 0x82, 50, 0])?;
    r.send_from("b", &[0x91, 51, 100, 0x81, 51, 0])?;
    r.send_from("b", &[0x92, 52, 100])?;
    r.send_from("b", &[0x82, 52, 0])?;
    r.midi_tool(13, 1)?;
    let seq = r.now.session.tracks.last().unwrap().sequence()?;
    assert_eq!(seq.notes.iter().map(|n| n.key).collect::<Vec<_>>(), [52]);
    // Setting it to nothing is possible as well.
    r.now.track = track;
    r.open_control(Kind::Track)?;
    r.control_tool(1, 1)?;
    assert!(r.now.session.tracks[track].lane.midi.input.off);
    Ok(())
}

// ----------------------------------------------------- instruments outside

fn note(tick: u32, key: u8, len: u32) -> Note {
    Note {
        tick,
        key,
        len,
        velocity: 100,
        expression: Default::default(),
        ops: Default::default(),
    }
}
/// One track with these notes that plays an instrument on a port, one bar of
/// 96000 frames.
fn outside(notes: Vec<Note>, output: Output) -> Result<Rig> {
    let mut seq = session::Sequence::new(120, 1);
    seq.instrument = Instrument::Synth;
    seq.notes = notes;
    let mut t = session::sequence_track("Out".into(), seq, Voice::Saw, 0, &[])?;
    t.lane.midi.output = Some(Output {
        port: "synth".into(),
        ..output
    });
    let s = Session {
        tracks: vec![t],
        master: 1.,
        ..Session::default()
    };
    let mut a = Studio::from_session(s, "Out".into());
    a.looping = false;
    let mut r = Rig::new(a, &[("synth", "Synth")])?;
    r.instrument_port("synth");
    r.tick()?;
    Ok(r)
}
pub(super) fn mix(s: &Session) -> Result<Vec<f32>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("mix.wav");
    audio::export(s, &path)?;
    let wav = hound::WavReader::open(path)?;
    Ok(wav.into_samples().collect::<hound::Result<_>>()?)
}
/// Only attacks and releases: channel, key and velocity.
fn keys(bytes: &[u8]) -> Vec<(u8, u8, u8)> {
    let mut parser = session::Parsed::default();
    let mut out = vec![];
    for &b in bytes {
        match parser.feed(b) {
            Some(LiveMidi::On {
                channel,
                key,
                velocity,
            }) => out.push((channel, key, velocity)),
            Some(LiveMidi::Off { channel, key }) => out.push((channel, key, 0)),
            _ => {}
        }
    }
    out
}
/// Everything that was struck was let go, and nothing twice.
fn paired(all: &[(u8, u8, u8)]) {
    let mut down = std::collections::BTreeSet::new();
    for &(ch, key, v) in all {
        if v > 0 {
            assert!(down.insert((ch, key)), "{key} is struck twice in {all:?}");
        } else {
            assert!(down.remove(&(ch, key)), "{key} is not down in {all:?}");
        }
    }
    assert!(down.is_empty(), "{down:?} hang after {all:?}");
}

#[test]
fn a_track_plays_an_instrument_outside() -> Result<()> {
    let output = Output {
        channel: 4,
        program: Some(12),
        bank: Some(130),
        controls: vec![(74, 20)],
        ..Default::default()
    };
    let notes = vec![note(0, 60, 240), note(480, 64, 480), note(960, 64, 960)];
    let mut r = outside(notes, output)?;
    // Told once what to be: bend range, bank and program.
    let hello = r.back_from("synth");
    assert!(hello.starts_with(&[0xb4, 101, 0, 0xb4, 100, 0, 0xb4, 6, 2]));
    assert!(hello.ends_with(&[0xb4, 0, 1, 0xb4, 32, 2, 0xc4, 12]));
    r.play()?;
    r.run(1_000)?;
    let first = r.back_from("synth");
    assert_eq!(first[..3], [0xb4, 74, 20], "{first:x?}");
    let mut all = keys(&first);
    assert_eq!(all, [(4, 60, 100)]);
    r.run(200_000)?;
    all.extend(keys(&r.back_from("synth")));
    let want = [
        (4, 60, 100),
        (4, 60, 0),
        (4, 64, 100),
        (4, 64, 0),
        (4, 64, 100),
        (4, 64, 0),
    ];
    assert_eq!(all, want);
    // The track itself is silent then, and its own instrument comes back.
    let heard = mix(&r.now.session)?;
    assert!(heard.iter().all(|x| *x == 0.));
    r.now.session.tracks[0].lane.midi.output = None;
    let heard = mix(&r.now.session)?;
    assert!(heard.iter().any(|x| x.abs() > 0.01));
    Ok(())
}

#[test]
fn keys_come_up_whatever_interrupts_them() -> Result<()> {
    let notes = vec![note(0, 40, BAR), note(480, 52, 960)];
    let mut r = outside(notes, Output::default())?;
    r.back_from("synth");
    // Stopping.
    r.play()?;
    r.run(30_000)?;
    assert_eq!(keys(&r.back_from("synth")), [(0, 40, 100), (0, 52, 100)]);
    r.action(Play)?;
    let up = keys(&r.back_from("synth"));
    assert_eq!(up.len(), 2);
    paired(&[vec![(0, 40, 100), (0, 52, 100)], up].concat());
    // Starting inside both notes strikes them, as it does for any instrument.
    r.cursor = 40_000;
    r.play()?;
    r.run(2_000)?;
    let mut all = keys(&r.back_from("synth"));
    all.sort();
    assert_eq!(all, [(0, 40, 100), (0, 52, 100)]);
    // Seeking to where only one sounds.
    r.pause()?;
    r.cursor = 90_000;
    r.play()?;
    r.run(1_000)?;
    all.extend(keys(&r.back_from("synth")));
    r.action(Stop)?;
    all.extend(keys(&r.back_from("synth")));
    assert_eq!(all.iter().filter(|n| n.2 > 0).count(), 3);
    paired(&all);
    // Panic also resets what the instrument may still hold.
    r.panic()?;
    let bytes = r.back_from("synth");
    assert!(bytes.ends_with(&[0xb0, 64, 0, 0xb0, 123, 0]), "{bytes:x?}");
    Ok(())
}

#[test]
fn keys_come_up_when_the_loop_comes_around() -> Result<()> {
    let notes = vec![note(0, 40, BAR), note(480, 52, 240)];
    let mut r = outside(notes, Output::default())?;
    r.back_from("synth");
    r.looping = true;
    r.play()?;
    r.run(96_000 * 3 + 1_000)?;
    let mut all = keys(&r.back_from("synth"));
    r.action(Stop)?;
    all.extend(keys(&r.back_from("synth")));
    assert_eq!(all.iter().filter(|n| **n == (0, 40, 100)).count(), 4);
    assert_eq!(all.iter().filter(|n| **n == (0, 52, 100)).count(), 3);
    paired(&all);
    Ok(())
}

#[test]
fn an_edit_leaves_the_notes_alone_that_it_does_not_touch() -> Result<()> {
    let notes = vec![note(0, 40, BAR), note(0, 52, BAR)];
    let mut r = outside(notes, Output::default())?;
    r.back_from("synth");
    r.play()?;
    r.run(20_000)?;
    let mut all = keys(&r.back_from("synth"));
    // Another graph takes over, as after a change to a device. Both go on.
    let base = r.now.clone();
    let chain = &mut r.now.session.tracks[0].lane.chain;
    chain.push(session::Device::new(session::Fx::Drive));
    r.commit(base);
    r.rebuild()?;
    r.run(9_600)?;
    assert_eq!(keys(&r.back_from("synth")), [], "both are held through");
    // One note is moved while it is held. It goes on to its old end, and the
    // new one waits for its next turn, as with every instrument.
    let mut seq = r.now.session.tracks[0].sequence()?;
    seq.notes[1].key = 55;
    let base = r.now.clone();
    r.now.session.resequence(0, seq, Voice::Saw, 0)?;
    r.commit(base);
    r.rebuild()?;
    r.run(9_600)?;
    assert_eq!(keys(&r.back_from("synth")), []);
    // With another graph after that, only what is written is held.
    let base = r.now.clone();
    r.now.session.tracks[0].lane.chain[0].enabled = false;
    r.commit(base);
    r.rebuild()?;
    r.run(9_600)?;
    let mut news = keys(&r.back_from("synth"));
    all.extend(news.clone());
    news.sort();
    assert_eq!(news, [(0, 52, 0), (0, 55, 100)], "40 is held through");
    // Muting lets go. Unmuting strikes what is there by then.
    r.action(Mute(0))?;
    r.run(9_600)?;
    let up = keys(&r.back_from("synth"));
    assert_eq!(up.len(), 2);
    all.extend(up);
    r.action(Mute(0))?;
    r.run(10_000)?;
    all.extend(keys(&r.back_from("synth")));
    r.action(Stop)?;
    all.extend(keys(&r.back_from("synth")));
    paired(&all);
    Ok(())
}

#[test]
fn launched_clips_play_outside_too() -> Result<()> {
    let notes = vec![note(0, 40, BAR), note(960, 52, 480)];
    let mut r = outside(notes, Output::default())?;
    r.now.session.tracks[0].lane.slots = Some(vec![None; 16]);
    r.now.session.set_slot(0, 0, Some(0))?;
    r.now.session.set_slot(0, 1, Some(0))?;
    let slot = r.now.session.tracks[0].lane.slots.as_mut().unwrap();
    if let Some(c) = &mut slot[1] {
        (c.offset, c.len) = (48_000, 48_000);
    }
    r.grid_tidy();
    r.back_from("synth");
    r.a.live.desk = Some(vec![]);
    r.launch(Some(0), Some(0))?;
    r.run(150_000)?;
    let mut all = keys(&r.back_from("synth"));
    assert_eq!(all[0], (0, 40, 100));
    r.launch(Some(0), Some(1))?;
    r.run(200_000)?;
    all.extend(keys(&r.back_from("synth")));
    r.action(Stop)?;
    all.extend(keys(&r.back_from("synth")));
    assert!(all.len() >= 10, "{all:?}");
    paired(&all);
    Ok(())
}

#[test]
fn curves_leave_as_mpe_or_on_one_channel() -> Result<()> {
    let mut notes = vec![note(0, 40, 960), note(0, 47, 960)];
    let bend = |to| vec![(0, 0), (LIFE, to)];
    notes[0].expression.draw(Lane::Pitch, bend(1200));
    notes[1].expression.draw(Lane::Pitch, bend(-1200));
    notes[1].expression.draw(Lane::Timbre, vec![(0, 1000)]);
    let zone = Output {
        members: 5,
        bend: 48,
        ..Default::default()
    };
    let mut r = outside(notes.clone(), zone)?;
    let hello = r.back_from("synth");
    assert!(hello.starts_with(&[0xb0, 101, 0, 0xb0, 100, 6, 0xb0, 6, 5]));
    r.play()?;
    r.run(60_000)?;
    let bytes = r.back_from("synth");
    let all = keys(&bytes);
    paired(&all);
    assert_eq!(all[..2], [(1, 40, 100), (2, 47, 100)]);
    // The brightness comes before its attack.
    let at = |part: &[u8]| bytes.windows(part.len()).position(|w| w == part);
    assert!(at(&[0xb2, 74, 127]) < at(&[0x92, 47, 100]));
    // Every channel bends its own way, by up to 1200 of 4800 cents.
    let last = |ch: u8| {
        let mut parser = session::Parsed::default();
        let bends = bytes.iter().filter_map(|b| match parser.feed(*b) {
            Some(LiveMidi::Bend { channel, value }) if channel == ch => Some(value),
            _ => None,
        });
        let all: Vec<i16> = bends.collect();
        assert!(all.len() > 50, "{} bends on {ch}", all.len());
        let most = all.iter().map(|v| v.abs()).max().unwrap();
        most * all.iter().find(|v| v.abs() == most).unwrap().signum()
    };
    assert!((last(1) - 2048).abs() < 20 && (last(2) + 2048).abs() < 20);

    // On one channel only one note can lead.
    let one = Output {
        channel: 2,
        bend: 12,
        ..Default::default()
    };
    let mut r = outside(vec![notes[0]], one)?;
    r.back_from("synth");
    r.play()?;
    r.run(60_000)?;
    let bytes = r.back_from("synth");
    assert_eq!(keys(&bytes), [(2, 40, 100), (2, 40, 0)]);
    assert!(bytes.windows(3).any(|w| w[0] == 0xe2 && w[2] >= 126));
    Ok(())
}

#[test]
fn controllers_outside_follow_their_curves() -> Result<()> {
    let output = Output {
        controls: vec![(74, 0)],
        ..Default::default()
    };
    let mut r = outside(vec![note(0, 40, 100)], output)?;
    let p = Param::Control(74);
    let owner = Owner::Track(0);
    assert!(auto::list(&r.now.session, owner).contains(&p));
    let line = auto::Shape::Linear;
    let points = vec![
        auto::Point::new(0, 0., line),
        auto::Point::new(48_000, 1., line),
    ];
    auto::store(&mut r.now.session, owner, &p, points)?;
    r.back_from("synth");
    r.play()?;
    r.run(60_000)?;
    let bytes = r.back_from("synth");
    let values: Vec<u8> = bytes
        .windows(3)
        .filter(|w| w[..2] == [0xb0, 74])
        .map(|w| w[2])
        .collect();
    assert_eq!(values.first(), Some(&0));
    assert_eq!(values.last(), Some(&127));
    assert!(values.len() > 100 && values.is_sorted());
    // And a knob can be put on it, like on any parameter. Without a curve it
    // is heard while it is turned.
    r.pause()?;
    r.now.session.tracks[0].lane.curves.clear();
    r.back_from("synth");
    r.param_moved(owner, p.clone(), 0.5)?;
    assert_eq!(r.back_from("synth"), [0xb0, 74, 64]);
    r.cursor = 0;
    r.play()?;
    r.run(4_800)?;
    assert!(r.back_from("synth").windows(3).any(|w| w == [0xb0, 74, 64]));
    r.param_moved(owner, p.clone(), 1.)?;
    r.run(9_600)?;
    let bytes = r.back_from("synth");
    assert!(bytes.ends_with(&[0xb0, 74, 127]), "{bytes:?}");
    r.pause()?;
    assert!(remote::params(&r.now.session, 0, Place::External).contains(&p));
    Ok(())
}

/// In real time, since that is what this is about.
#[test]
fn a_late_instrument_gets_its_notes_early() -> Result<()> {
    audio::pace::undisturbed(Duration::from_millis(4), late_and_early)
}
fn late_and_early() -> Result<()> {
    let mut apart = vec![];
    for latency in [0., 40.] {
        let mut r = outside(vec![note(480, 60, 100)], Output::default())?;
        r.control.ports.setup_mut("synth").latency = latency;
        r.tick()?;
        r.back_from("synth");
        r.play()?;
        let began = Instant::now();
        let mut out = r.out.take().unwrap();
        for k in 0..60u64 {
            let due = began + Duration::from_nanos(k * 480 * 1_000_000_000 / RATE as u64);
            std::thread::sleep(due.saturating_duration_since(Instant::now()));
            out.play(480, Instant::now());
        }
        let packets = r.desk.packets("synth");
        let on = packets.iter().find(|p| p.1.contains(&0x90)).unwrap();
        // The note is due half a second in.
        let late = on.0.saturating_duration_since(began).as_secs_f64() - 0.5;
        apart.push(late * 1000.);
    }
    ensure!(apart[0].abs() < 12., "{apart:?} ms");
    ensure!((apart[0] - apart[1] - 40.).abs() < 12., "{apart:?} ms");
    Ok(())
}

/// The same notes go to a hardware instrument among the devices of the track,
/// on the port and the channel it is set to.
#[test]
fn a_hardware_instrument_is_sent_the_notes_of_its_track() -> Result<()> {
    audio::pace::undisturbed(Duration::from_millis(8), hardware_in_time)
}
fn hardware_in_time() -> Result<()> {
    use audio::{
        io::{double::Double, Jack},
        sound::{Kind as Fx, Module, Patch},
    };
    let mut r = outside(vec![note(0, 60, 100), note(480, 64, 90)], Output::default())?;
    let mut m = Module::new(Fx::HardwareSynth);
    m.id = 5;
    m.port = Some("synth".into());
    let set = |m: &mut Module, name: &str, v: f32| {
        let at = m.kind.specs().iter().position(|s| s.name == name);
        m.params[at.unwrap()] = v;
    };
    set(&mut m, "Channel", 4.);
    set(&mut m, "Return", Jack::code(Some(Jack::Pair(0))));
    let l = &mut r.now.session.tracks[0].lane;
    l.midi.output = None;
    l.sound = Patch {
        enabled: true,
        modules: vec![m],
        ..Default::default()
    };
    let d = Double::new(2, 2);
    r.a.wires.plug(d.rig());
    r.tick()?;
    r.back_from("synth");
    r.action(Play)?;
    let began = Instant::now();
    for k in 1..=375u64 {
        d.run(128);
        r.tick()?;
        let due = began + Duration::from_nanos(k * 128 * 1_000_000_000 / RATE as u64);
        std::thread::sleep(due.saturating_duration_since(Instant::now()));
    }
    let packets = r.desk.packets("synth");
    let on = |key: u8| {
        let hit = |b: &Vec<u8>| b.windows(2).any(|w| w == [0x93, key]);
        packets.iter().find(|p| hit(&p.1)).map(|p| p.0)
    };
    let (one, two) = (on(60).context("no first")?, on(64).context("no second")?);
    let apart = two.duration_since(one).as_secs_f64() * 1000.;
    ensure!((apart - 500.).abs() < 20., "{apart} ms");
    // The first one had to leave before the song begins to be heard.
    let first = one.duration_since(began).as_secs_f64() * RATE as f64;
    ensure!(first < 8_192., "{first} frames");
    let other = |b: &u8| (0x90..0xa0).contains(b) && *b != 0x93;
    assert!(!packets.iter().any(|p| p.1.iter().any(other)));
    Ok(())
}

#[test]
fn what_a_track_is_connected_to_is_saved_with_it() -> Result<()> {
    let output = Output {
        channel: 9,
        members: 3,
        bend: 24,
        program: Some(1),
        bank: Some(2),
        controls: vec![(1, 5), (2, 6)],
        audio: Some(3),
        ..Default::default()
    };
    let mut r = outside(vec![note(0, 60, 9)], output)?;
    r.now.session.tracks[0].lane.midi.input.channel = Some(15);
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("out.tcs");
    r.now.session.save(&path, false)?;
    let back = Session::open(&path)?;
    assert_eq!(back.tracks[0].lane.midi, r.now.session.tracks[0].lane.midi);
    // A track without connections has no trace of them.
    let plain = Studio::new(None)?.now.session;
    let text = serde_json::to_string(&plain.tracks[0].lane)?;
    assert!(!text.contains("midi"));
    Ok(())
}

#[test]
fn a_project_opens_the_port_it_names_and_the_clock_goes_to_every_receiver() -> Result<()> {
    let mut r = outside(vec![note(0, 60, 100)], Output::default())?;
    // As on a computer that has never heard of the port.
    r.control.ports.setups.clear();
    r.tick()?;
    r.tick()?;
    assert!(r.control.ports.setups["synth"].roles.instrument);
    assert!(r.control.ports.out("synth").is_some());
    r.desk.plug("one", "One");
    r.desk.plug("two", "Two");
    r.control.ports.refresh();
    for id in ["one", "two"] {
        r.control.ports.setup_mut(id).roles.clock_out = true;
    }
    r.tick()?;
    assert!(r.sync.enabled());
    // The clock may first be looked at when some blocks have gone by. Then it
    // begins there, with the position.
    let begins = |b: &[u8]| matches!(b.first(), Some(0xfa | 0xf2)) && b.contains(&0xf8);
    // Following and leading at once would be a circle.
    assert!(r.follow_toggle().is_err());
    r.play()?;
    r.run(10_000)?;
    r.pause()?;
    for id in ["one", "two"] {
        let bytes = r.back_from(id);
        assert!(begins(&bytes) && bytes.ends_with(&[0xfc]), "{bytes:x?}");
    }
    // One that is pulled out does not stop the other.
    r.desk.unplug("one");
    r.control.ports.refresh();
    let _ = r.tick();
    r.back_from("two");
    r.cursor = 0;
    r.play()?;
    r.run(10_000)?;
    let bytes = r.back_from("two");
    assert!(begins(&bytes), "{bytes:x?}");
    r.sync_toggle()?;
    assert!(!r.sync.enabled() && !r.control.ports.setups["two"].roles.clock_out);
    Ok(())
}

#[test]
fn the_sync_page_says_what_each_port_is_sent_and_which_one_leads() -> Result<()> {
    let mut r = outside(vec![note(0, 60, 100)], Output::default())?;
    r.desk.plug("tape", "Tape");
    r.control.ports.refresh();
    r.perform(commands::index("go.sync-midi"))?;
    let press = |r: &mut Rig, label: &str, d: i32| -> Result<()> {
        r.refresh_tools(900.);
        let k = r.panel.tools.iter().position(|t| t.label == label);
        r.adjust(k.with_context(|| format!("no {label}"))?, d)?;
        r.refresh_tools(900.);
        Ok(())
    };
    let value = |r: &Rig, label: &str| {
        let t = r.panel.tools.iter().find(|t| t.label == label);
        t.map(|t| t.value.clone()).unwrap_or_default()
    };
    r.refresh_tools(900.);
    while value(&r, "For port") != "Tape" {
        press(&mut r, "For port", 1)?;
    }
    for label in ["Clock", "Time code", "In use"] {
        press(&mut r, label, 1)?;
    }
    for (label, want) in [
        ("Clock", "Off"),
        ("Transport", "On"),
        ("Time code", "On"),
        ("In use", "On"),
    ] {
        assert_eq!(value(&r, label), want, "{label}");
    }
    press(&mut r, "Clock offset", -1)?;
    assert_eq!(value(&r, "Clock offset"), "-1 ms");
    assert!(r.sync.enabled());
    r.play()?;
    // A device takes ten milliseconds for a block, so the first one is heard
    // before the next. A port that hears of the music later is told where it is
    // instead of to start.
    r.run(480)?;
    r.run(23_520)?;
    r.pause()?;
    let bytes = r.back_from("tape");
    assert!(
        bytes.contains(&0xf1) && bytes.contains(&0xfa) && !bytes.contains(&0xf8),
        "{bytes:x?}"
    );
    // A port that is sent to cannot lead, nor can any other by then.
    press(&mut r, "Direction", 1)?;
    assert_eq!(value(&r, "Direction"), "Following");
    assert!(press(&mut r, "In use", 1).is_err());
    press(&mut r, "Direction", 1)?;
    press(&mut r, "In use", 1)?;
    press(&mut r, "Direction", 1)?;
    press(&mut r, "In use", 1)?;
    assert!(r.following() && !r.sync.enabled());
    assert_eq!(value(&r, "Follow a port"), "Tape");
    // What the port sends arrives, whole time codes as well.
    press(&mut r, "Time code", 1)?;
    r.send_from("tape", &[0xf0, 0x7f, 0x7f, 1, 1, 0x20, 0, 1, 5, 0xf7])?;
    r.refresh_tools(900.);
    assert_eq!(value(&r, "Incoming code"), "00:00:01:05");
    assert_eq!(r.cursor, 48_000 * 6 / 5);
    assert_eq!(
        r.sync_mark().map(|m| (m.name, m.locked)),
        Some(("Code", false))
    );
    press(&mut r, "Follow a port", -1)?;
    press(&mut r, "Follow a port", -1)?;
    assert!(r.following() || value(&r, "Follow a port") == "Off");
    Ok(())
}

#[test]
fn the_metronome_is_heard_and_stays_out_of_the_mix() -> Result<()> {
    // The track plays an instrument outside, so it is silent itself.
    let mut r = outside(vec![note(0, 60, 100)], Output::default())?;
    let loudest = |r: &mut Rig| -> Result<f32> {
        r.cursor = 0;
        r.play()?;
        let mut out = r.out.take().unwrap();
        let mut most = 0f32;
        for _ in 0..150 {
            out.settle();
            let heard = out.play(480, Instant::now());
            most = heard.iter().fold(most, |m, x| m.max(x.abs()));
        }
        r.pause()?;
        Ok(most)
    };
    assert_eq!(loudest(&mut r)?, 0.);
    r.toggle_click()?;
    assert!(loudest(&mut r)? > 0.15);
    assert!(mix(&r.now.session)?.iter().all(|x| *x == 0.));
    Ok(())
}

#[test]
fn a_recorded_return_keeps_the_input_it_is_on() -> Result<()> {
    let output = Output {
        audio: Some(3),
        ..Output::default()
    };
    let mut r = outside(vec![note(0, 60, 100)], output)?;
    let name = r.now.session.tracks[r.now.track].lane.name.clone();
    r.tape.room = Some((RATE, 4, vec![]));
    r.live.desk = Some(vec![]);
    let dir = tempfile::tempdir()?;
    r.shelf.root = Some(dir.path().into());
    r.open_control(Kind::Track)?;
    r.refresh_tools(740.);
    r.control_tool(15, 1)?;
    let into = r.recorded_into();
    let input = session::takes::Input::Mono(2);
    assert_eq!(into, [(None, format!("{name} audio"), Some(input))]);
    r.pause()?;
    r.tape.pass = None;
    let mut a = Studio::new(None)?;
    // Without a track that sends notes there is no return to listen to.
    a.open_control(Kind::Track)?;
    a.refresh_tools(740.);
    for k in [14, 15] {
        assert!(a.control_tool(k, 1).is_err());
    }
    Ok(())
}

// ------------------------------------------------------------ several projects

/// Ports, what was learned for every project and the clock belong to the
/// program. What was learned for one project stays there, and comes back with
/// it.
#[test]
fn tabs_share_the_ports_and_keep_the_mappings_of_their_projects() -> Result<()> {
    let ports = [("keys", "Keys"), ("clock", "Clock"), ("synth", "Synth")];
    let mut r = Rig::new(Studio::new(None)?, &ports)?;
    r.control.ports.setup_mut("keys").roles.surface = true;
    r.control.ports.setup_mut("clock").roles.clock_out = true;
    r.control.ports.setup_mut("synth").roles.instrument = true;
    r.tick()?;
    let learn = |r: &mut Rig, scope, cc: u8, p: Param| -> Result<()> {
        r.control.scope = scope;
        r.learn(Owner::Track(0), p, 1)?;
        r.send_from("keys", &[0xb0, cc, 9])?;
        r.control.fresh = None;
        let spots = r.mapping_spots();
        let new = spots.iter().rfind(|s| s.scope == scope).unwrap().clone();
        r.mapping_change(&new, |m| m.takeover = Takeover::Jump);
        Ok(())
    };
    learn(&mut r, Scope::Project, 20, Param::Volume)?;
    learn(&mut r, Scope::Global, 21, Param::Room)?;
    r.send_from("keys", &[0xb0, 20, 100])?;
    let set = 100. / 127.;
    near(at(&r, 0, &Param::Volume), set);
    let opened = r.control.opened.clone();
    let has_clock = |bytes: &[u8]| bytes.contains(&0xf8);
    r.play()?;
    r.run(10_000)?;
    r.pause()?;
    assert!(has_clock(&r.back_from("clock")));
    // Something is being learned here when the other project comes.
    r.learn(Owner::Track(0), Param::Tremolo, 1)?;

    r.action(New)?;
    assert_eq!((r.tab_count(), r.now.session.tracks.len()), (2, 0));
    assert!(
        r.control_learning().is_none() && r.learned(Owner::Track(0), &Param::Tremolo).0 == "Learn"
    );
    r.tick()?;
    let mut t = Studio::new(None)?.now.session.tracks[0].clone();
    // It has notes for an instrument outside.
    t = session::Track {
        lane: session::Lane {
            midi: session::control::Midi {
                output: Some(Output {
                    port: "synth".into(),
                    ..Output::default()
                }),
                ..Default::default()
            },
            ..outside(vec![note(0, 60, BAR)], Output::default())?
                .now
                .session
                .tracks[0]
                .lane
                .clone()
        },
        ..t
    };
    r.add_track(t)?;
    r.tick()?;
    assert_eq!(r.control.opened, opened, "every port stayed open");
    assert!(r.control.ports.active() && r.sync.enabled());
    // The control of the other project does nothing here, and the one that
    // works everywhere does.
    assert!(r.now.session.mappings.is_empty());
    let before = at(&r, 0, &Param::Volume);
    r.send_from("keys", &[0xb0, 20, 3, 0xb0, 21, 127])?;
    assert_eq!(at(&r, 0, &Param::Volume), before);
    near(at(&r, 0, &Param::Room), 1.);
    learn(&mut r, Scope::Project, 20, Param::Balance)?;
    r.send_from("keys", &[0xb0, 20, 127])?;
    near(at(&r, 0, &Param::Balance), 1.);
    // It leads the clock and plays the instrument from here.
    r.play()?;
    r.run(48_000)?;
    assert!(has_clock(&r.back_from("clock")));
    assert!(keys(&r.back_from("synth")).contains(&(0, 60, 100)));

    // Back again, in the middle of it: the note is let go, the first project
    // is as it was, and its own mapping works again.
    r.tab_step(-1)?;
    r.tick()?;
    r.run(480)?;
    let last = keys(&r.back_from("synth"));
    assert_eq!(last.last().map(|k| k.2), Some(0), "{last:?}");
    near(at(&r, 0, &Param::Volume), set);
    assert_eq!(r.now.session.mappings.len(), 1);
    r.send_from("keys", &[0xb0, 20, 64])?;
    near(at(&r, 0, &Param::Volume), 64. / 127.);
    assert_eq!(r.control.global.len(), 1);
    assert_eq!(r.control.opened, opened);
    // The mapping is in the file of the project it was learned in.
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("a.tcs");
    r.now.session.save(&path, false)?;
    r.open_project(&path)?;
    assert_eq!((r.tab_count(), r.now.session.mappings.len()), (3, 1));
    r.send_from("keys", &[0xb0, 20, 0])?;
    near(at(&r, 0, &Param::Volume), 0.);
    // Closing tabs leaves everything open, too.
    r.saved = r.now.id;
    let here = r.tabs().iter().position(|t| t.shown).unwrap();
    r.tab_close(here)?;
    r.tick()?;
    assert_eq!((r.tab_count(), r.control.opened.clone()), (2, opened));
    Ok(())
}

/// From a note to the files, as a person would go: a note that bends on one of
/// the newer instruments, inside a folder, a device that a learned knob moves,
/// another project in between, and then the mix and its stems.
#[test]
fn a_bent_note_a_learned_knob_and_a_look_elsewhere_end_in_stems_that_add_up() -> Result<()> {
    use crate::audio::{
        instruments::{Kind as Instrument, Patch},
        sound::{Kind as Sound, Module},
    };
    let mut r = Rig::new(Studio::new(None)?, &[("keys", "Keys")])?;
    r.control.ports.setup_mut("keys").roles.surface = true;
    r.tick()?;
    let mut n = note(0, 57, BAR);
    n.expression
        .draw(Lane::Pitch, vec![(0, 0), (LIFE / 4, 0), (LIFE / 2, 1200)]);
    let mut seq = session::Sequence::new(120, 1);
    seq.notes = vec![n];
    seq.play_with(Patch::new(Instrument::Wavetable).with(&[
        ("amp_env.attack", 0.),
        ("amp_env.sustain", 100.),
        ("filter.cutoff", 20_000.),
        ("filter.envelope", 0.),
    ]));
    let t = session::sequence::instrument_track("Bend".into(), seq, 0, vec![])?;
    r.add_track(t)?;
    let i = r.now.track;
    let base = r.now.clone();
    let l = &mut r.now.session.tracks[i].lane;
    l.sound.enabled = true;
    l.sound.insert(None, Module::new(Sound::Saturator))?;
    let id = l.sound.module(0).context("device")?.id;
    r.commit(base);
    r.pick_tracks(vec![3, i]);
    r.group_tracks()?;
    let place = |r: &Rig| {
        let mut all = r.now.session.tracks.iter();
        all.position(|t| t.lane.name == "Bend")
            .expect("it is there")
    };
    let i = place(&r);
    assert!(r.now.session.tracks[i].lane.folder != 0);
    r.show_track(i)?;
    let all = remote::params(&r.now.session, i, Place::Module(id));
    let name = |p: &Param| auto::info(&r.now.session, Owner::Track(i), p).map(|x| x.name);
    let level = all.iter().find(|p| name(p).as_deref() == Some("Output"));
    let level = level.or(all.last()).context("a setting")?.clone();
    r.learn(Owner::Track(i), level.clone(), 1)?;
    r.send_from("keys", &[0xb0, 70, 9])?;
    let spot = r.mapping_spots()[0].clone();
    r.mapping_change(&spot, |m| m.takeover = Takeover::Jump);
    r.play()?;
    r.run(4_800)?;
    r.send_from("keys", &[0xb0, 70, 50])?;
    near(at(&r, i, &level), 50. / 127.);
    r.run(4_800)?;

    r.action(New)?;
    r.tick()?;
    r.send_from("keys", &[0xb0, 70, 100])?;
    r.tab_step(-1)?;
    assert_eq!(place(&r), i);
    near(at(&r, i, &level), 50. / 127.);
    r.send_from("keys", &[0xb0, 70, 64])?;
    near(at(&r, i, &level), 64. / 127.);

    let dir = tempfile::tempdir()?;
    let (wav, stems) = (dir.path().join("mix.wav"), dir.path().join("mix.stems"));
    audio::export(&r.now.session, &wav)?;
    audio::export(&r.now.session, &stems)?;
    let read = |p: &Path| -> Result<Vec<f32>> {
        let mut r = hound::WavReader::open(p)?;
        Ok(r.samples::<f32>().collect::<hound::Result<_>>()?)
    };
    let mix = read(&wav)?;
    let mut sum = vec![0f32; mix.len()];
    let mut own = vec![];
    for folder in [stems.clone(), stems.join("Grouped")] {
        for file in std::fs::read_dir(&folder)? {
            let path = file?.path();
            if !path.is_file() {
                continue;
            }
            let pcm = read(&path)?;
            if folder == stems {
                sum.iter_mut().zip(&pcm).for_each(|(a, x)| *a += x);
            }
            if path.to_string_lossy().contains("Bend") {
                own = pcm;
            }
        }
    }
    let worst = sum.iter().zip(&mix).map(|(a, b)| (a - b).abs());
    let worst = worst.fold(0f32, f32::max);
    println!("the stems differ from the mix by {worst:e}");
    assert!(worst < 2e-5 && mix.iter().any(|x| x.abs() > 0.05));
    // The note goes up an octave between a quarter and half of its bar.
    let hertz = |from: usize, to: usize| {
        let left: Vec<f32> = own[from * 2..to * 2].iter().step_by(2).copied().collect();
        // The lowest partial by the distance at which the wave repeats.
        let like = |lag: usize| {
            let pairs = left.iter().zip(&left[lag..]);
            pairs.map(|(a, b)| a * b).sum::<f32>()
        };
        let best = (60..400).max_by(|a, b| like(*a).total_cmp(&like(*b)));
        RATE as f32 / best.unwrap() as f32
    };
    let (low, high) = (hertz(8_000, 20_000), hertz(60_000, 72_000));
    println!("from {low:.1} to {high:.1} Hz");
    assert!((low / 220. - 1.).abs() < 0.02 || (low / 110. - 1.).abs() < 0.02);
    assert!((high / low - 2.).abs() < 0.05, "{low} to {high}");
    Ok(())
}

// -------------------------------------------------------------- modulators

/// Macros, buttons, pads and settings are learned like any other knob, have
/// pages of remote controls, and the modulator for MIDI listens to one port
/// and channel or to all of them.
#[test]
fn modulators_are_played_from_several_keyboards() -> Result<()> {
    use crate::audio::modulation::{all_mut, assign, Home, Kind as Mover, Modulator};
    let ports = [("keys", "Keys"), ("pads", "Pads")];
    let mut r = Rig::new(Studio::new(None)?, &ports)?;
    for id in ["keys", "pads"] {
        r.control.ports.setup_mut(id).roles.notes = true;
    }
    r.control.ports.setup_mut("keys").roles.surface = true;
    r.tick()?;
    let track = Owner::Track(0);
    let all = all_mut(&mut r.now.session, track).unwrap();
    let mac = all.add(Modulator::new(Mover::Macro, Home::Track))?;
    let pad = all.add(Modulator::new(Mover::Pad, Home::Track))?;
    let any = all.add(Modulator::new(Mover::Midi, Home::Track).with(&[("Smooth", 0.1)]))?;
    let mut one =
        Modulator::new(Mover::Midi, Home::Track).with(&[("Channel", 3.), ("Smooth", 0.1)]);
    one.port = "pads".into();
    let one = all.add(one)?;
    let button = all.add(Modulator::new(Mover::Button, Home::Track))?;
    let (value, up) = (
        all.get(mac).unwrap().address(0),
        all.get(pad).unwrap().address(1),
    );
    assign(&mut r.now.session, track, any, 0, &Param::Volume, 0.1)?;
    let bus = r.now.session.routing.add("Group")?;
    let there = all_mut(&mut r.now.session, Owner::Bus(bus)).unwrap();
    let far = there.add(Modulator::new(Mover::Macro, Home::Track))?;
    let far = there.get(far).unwrap().address(0);

    // Learned one after another, on a track and on a bus.
    for (cc, owner, param) in [
        (20, track, &value),
        (21, track, &up),
        (22, Owner::Bus(bus), &far),
    ] {
        r.learn(owner, param.clone(), 1)?;
        for v in [10, 60, 127] {
            r.send_from("keys", &[0xB0, cc, v])?;
        }
        r.control.learn = None;
        // It takes over once it has passed the value that is there.
        for v in [127, 60, 0, 60, 127] {
            r.send_from("keys", &[0xB0, cc, v])?;
        }
        let now = auto::read(&r.now.session, owner, param).unwrap();
        near(now, 1.);
    }
    // All of them are on the pages of a device called Modulators.
    let places = remote::places(&r.now.session.tracks[0].lane);
    let place = places.iter().position(|p| p.0 == Place::Modulators);
    r.control.focus.device = place.context("no place")?;
    let count = remote::params(&r.now.session, 0, Place::Modulators).len();
    covers(&r, Place::Modulators, count);
    let shown = r.remote(0).context("no knob")?;
    assert_eq!((&shown.param, &*shown.name), (&value, "Value"));
    let switch = Param::Modulator {
        modulator: button,
        kind: Mover::Button,
        param: 0,
    };
    assert!(
        auto::info(&r.now.session, track, &switch)
            .unwrap()
            .scale
            .steps()
            == 1
    );
    // Pages that were changed stay with the track, and the file.
    r.remote_rename(true, "Bite")?;
    assert!(!r.now.session.tracks[0].lane.modulation.remotes.is_empty());
    let lane = &r.now.session.tracks[0].lane;
    let again: session::Lane = serde_json::from_str(&serde_json::to_string(lane)?)?;
    assert_eq!(again.modulation, lane.modulation);

    // Who hears the wheel of which keyboard.
    r.play()?;
    r.sway_tick();
    let at = |r: &Rig, id: u16| {
        let all = &r.now.session.tracks[0].lane.modulation;
        let scope = r.play.as_ref().unwrap().scope();
        scope.read(all.index(id).unwrap())[0]
    };
    let owner = r.sway_owner();
    assert_eq!(owner, Some(track));
    for (port, channel, v, heard) in [
        ("keys", 2, 127, (1., 0.)),
        ("pads", 0, 0, (0., 0.)),
        ("pads", 2, 127, (1., 1.)),
        ("keys", 2, 0, (0., 1.)),
    ] {
        r.send_from(port, &[0xB0 | channel, 1, v])?;
        r.run(24_000)?;
        near(at(&r, any), heard.0);
        near(at(&r, one), heard.1);
    }
    // Both stay where the wheels are when the graph is made anew.
    r.rebuild()?;
    r.run(24_000)?;
    near(at(&r, one), 1.);
    Ok(())
}

/// Exclusive messages of a keyboard reach the plug-in that its notes play, and
/// nobody else.
#[test]
fn a_keyboard_sends_a_plugin_exclusive_messages() -> Result<()> {
    use crate::{
        audio::plugins::{guest_tests::guest, live, tests::setup},
        session,
        studio::hosted::tests::{play, project, uid, until},
    };
    let _dir = setup();
    let mut a = project(&[])?;
    let song = vec![(4, 40, 100)];
    a.now.session.tracks[0] = session::synth(120, song, session::Voice::Sine, 0)?;
    session::hosted::insert(&mut a.now.session, Owner::Track(0), guest("kit"), None)?;
    a.now.session.settle_plugins();
    let mut out = play(&mut a)?;
    let mut r = Rig::new(a, &[("keys", "Keys"), ("other", "Other")])?;
    r.control.ports.setup_mut("keys").roles.notes = true;
    r.control.ports.setup_mut("other").roles.notes = false;
    r.tick()?;
    let kit = |a: &Studio| live::find(uid(a, 0));
    until(&mut r, &mut Some(&mut out), "the kit", |a| {
        kit(a).is_some_and(|i| i.offered(|o| o.takes))
    })?;
    r.send_from("other", &[0xf0, 1, 1, 0xf7])?;
    r.send_from("keys", &[0xf0, 0x7e, 5, 9, 0xf7])?;
    until(&mut r, &mut Some(&mut out), "an answer", |a| {
        kit(a).is_some_and(|i| i.longs.load(std::sync::atomic::Ordering::Relaxed) > 0)
    })?;
    // The fixture answers with each byte one higher.
    let heard = kit(&r).context("gone")?.exclusive();
    assert_eq!(heard, [[0xf0, 0x7f, 6, 10, 0xf7]]);
    Ok(())
}

/// A track of audio gets a place for notes when it is told to send them, and
/// an instrument outside is one as good as any.
#[test]
fn a_track_of_audio_can_send_notes_as_well() -> Result<()> {
    let mut r = Rig::new(Studio::new(None)?, &[("synth", "Synth")])?;
    let voice = session::create("Voice".into(), |w| {
        (0..96_000).try_for_each(|_| Ok(w.write_sample(0.1)?))
    })?;
    r.now.session.tracks = vec![voice];
    (r.now.track, r.now.clip) = (0, 0);
    r.a.tidy();
    let count = r.undo.len();
    r.open_control(Kind::Track)?;
    r.track_tool(4, 1)?;
    let l = &r.now.session.tracks[0].lane;
    assert!(l.midi.output.is_some() && l.takes_notes() && !l.rest.instrument);
    assert!(l.clips.iter().any(|c| c.audio) && !l.mute_keys());
    r.now.session.check_whole()?;
    assert_eq!(r.undo.len(), count + 1);
    r.action(Undo)?;
    assert!(!r.now.session.tracks[0].takes_notes());
    Ok(())
}
