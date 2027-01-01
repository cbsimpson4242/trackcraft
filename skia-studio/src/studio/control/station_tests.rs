// SPDX-License-Identifier: GPL-3.0-or-later
//! Scripts against the whole program: a device that exists in memory sends
//! bytes, and the project and the bytes that come back are looked at.
use super::{
    stations::{Looks, State, SHIPPED},
    tests::{at, near, wide, Rig},
    *,
};
use crate::session::control::Takeover;
use launch::Now;

fn has(all: &[u8], part: &[u8]) -> bool {
    all.windows(part.len()).any(|w| w == part)
}
/// What `f` says for the last message that begins like this.
fn last(all: &[u8], first: u8, second: u8) -> Option<u8> {
    let mut at = all.windows(3).filter(|w| w[0] == first && w[1] == second);
    at.next_back().map(|w| w[2])
}
/// A program with one device that a script of the program itself drives.
fn shipped(a: Studio, key: &str) -> Result<Rig> {
    let mut r = Rig::new(a, &[("dev", "Device")])?;
    r.station_add(key, Some("dev".into()), true)?;
    r.tick()?;
    fine(&r);
    Ok(r)
}
/// Every script runs and nothing has gone wrong.
fn fine(r: &Rig) {
    for s in &r.control.stations.list {
        assert_eq!(s.broken, None, "{}", s.setup.script);
        assert_eq!(s.faults, vec![], "{}", s.setup.script);
        assert_eq!(r.station_state(s), State::Runs, "{}", s.setup.script);
    }
}
/// Write a script into the user's folder.
fn write(r: &Rig, file: &str, text: &str) -> Result<()> {
    let dir = r.control.folder.as_ref().unwrap().join("controllers");
    std::fs::create_dir_all(&dir)?;
    Ok(std::fs::write(dir.join(file), text)?)
}
/// Let the program look at the folder, which it does now and then, and go on.
fn look(r: &mut Rig) -> Result<()> {
    let last = r.control.stations.looked;
    let end = Instant::now() + Duration::from_secs(20);
    while r.control.stations.looked == last {
        assert!(Instant::now() < end, "it never looks");
        std::thread::sleep(Duration::from_millis(5));
        r.tick()?;
    }
    Ok(())
}
/// A program with a script of the user's own on its one device.
pub(super) fn own(a: Studio, text: &str) -> Result<Rig> {
    let mut r = Rig::new(a, &[("dev", "Device")])?;
    write(&r, "mine.script", &format!("name \"Mine\"\n{text}"))?;
    r.stations_reload()?;
    r.station_add("mine.script", Some("dev".into()), true)?;
    r.tick()?;
    fine(&r);
    Ok(r)
}
fn said(r: &Rig, i: usize) -> Vec<String> {
    let all = r.control.stations.list[i].feed.lines.iter();
    let all = all.filter(|l| l.way == stations::Way::Said);
    all.map(|l| l.text.clone()).collect()
}
fn level(r: &Rig, track: usize) -> f32 {
    at(r, track, &Param::Volume)
}

// --------------------------------------------------------- shipped scripts

#[test]
fn every_shipped_script_is_read_and_starts() -> Result<()> {
    for (key, text) in SHIPPED {
        let p = script::lang::read(text).unwrap_or_else(|e| panic!("{key}: {e}"));
        assert!(!p.name.is_empty() && !p.about.is_empty());
        assert!(p.ports.is_empty(), "{key} is chosen by hand");
        let mut r = shipped(wide()?, key)?;
        for _ in 0..5 {
            r.tick()?;
        }
        fine(&r);
    }
    Ok(())
}

#[test]
fn eight_knobs_move_the_device_in_focus() -> Result<()> {
    let mut a = drums()?;
    // Past the note effects, on a device with several pages.
    a.control.focus.device = remote::places(&a.now.session.tracks[0].lane)
        .iter()
        .position(|p| remote::pages(&a.now.session, 0, p.0).len() > 1)
        .unwrap();
    let mut r = shipped(a, ":knobs")?;
    r.back();
    let first = r.remote(0).unwrap();
    // Without a display it waits for the control to come by: up to the end and
    // back it is there in any case.
    r.send(&[0xb0, 20, 0, 0xb0, 20, 127])?;
    near(r.remote(0).unwrap().value, 1.);
    r.send(&[0xb0, 20, 0])?;
    near(r.remote(0).unwrap().value, 0.);
    // The ring of a knob that has one follows whatever else moves it.
    r.back();
    let (owner, param) = (first.owner, first.param.clone());
    r.param_moved(owner, param, 1.)?;
    r.tick()?;
    assert_eq!(last(&r.back(), 0xb0, 20), Some(127));
    // The next page is said at the foot of the window.
    let page = r.control.focus.page;
    r.send(&[0xb0, 29, 127, 0xb0, 29, 0])?;
    r.tick()?;
    assert_ne!(
        (r.control.focus.page, r.remote(0).unwrap().name),
        (page, first.name)
    );
    assert!(r.status.contains(": "), "{}", r.status);
    let device = r.control.focus.device;
    r.send(&[0xb0, 31, 127, 0xb0, 31, 0])?;
    assert_ne!(r.control.focus.device, device);
    r.send(&[0xb0, 30, 127, 0xb0, 30, 0])?;
    assert_eq!(r.control.focus.device, device);
    // Other numbers, at once.
    r.station_set(0, "first", &script::Value::Num(70.));
    r.send(&[0xb0, 70, 0, 0xb0, 70, 127])?;
    near(r.remote(0).unwrap().value, 1.);
    fine(&r);
    Ok(())
}

#[test]
fn a_knob_that_its_script_gives_away_is_learned_as_a_user_knob() -> Result<()> {
    for surface in [false, true] {
        let mut r = shipped(Studio::new(None)?, ":knobs")?;
        r.control.ports.setup_mut("dev").roles.surface = surface;
        // On the remote pages it is a control like any other.
        r.learn(Owner::Track(0), Param::Balance, 1)?;
        r.send(&[0xb0, 20, 0, 0xb0, 20, 90])?;
        let from = |r: &Rig| r.now.session.mappings.last().map(|m| m.from.port.clone());
        assert_eq!(from(&r).as_deref(), Some("dev"));
        r.a.now.session.mappings.clear();

        r.control.ports.setup_mut("dev").roles.surface = surface;
        r.station_set(0, "turns", &script::Value::text("User knobs"));
        r.tick()?;
        r.learn(Owner::Track(0), Param::Balance, 1)?;
        r.send(&[0xb0, 22, 0, 0xb0, 22, 90])?;
        assert_eq!(from(&r).as_deref(), Some(user::PORT), "{}", r.status);
        let signal = r.now.session.mappings.last().map(|m| m.from.signal);
        assert_eq!(signal, Some(session::control::Signal::Cc(3)), "the third one");
        // It moves that, and its ring goes along with whatever else does.
        r.send(&[0xb0, 22, 127, 0xb0, 22, 0])?;
        near(at(&r, 0, &Param::Balance), 0.);
        r.back();
        r.param_moved(Owner::Track(0), Param::Balance, 1.)?;
        r.tick()?;
        assert_eq!(last(&r.back(), 0xb0, 22), Some(127));
        // Back on the remote pages it is nobody's knob.
        r.station_set(0, "turns", &script::Value::text("Remote pages"));
        r.tick()?;
        r.send(&[0xb0, 22, 127, 0xb0, 22, 0])?;
        near(at(&r, 0, &Param::Balance), 1.);
        // A button of the same script still is a control of its own.
        r.learn(Owner::Track(0), Param::Mute, 1)?;
        r.send(&[0xb0, 29, 127])?;
        assert_eq!(from(&r).as_deref(), Some("dev"));
        fine(&r);
    }
    Ok(())
}

#[test]
fn a_mixer_with_motor_faders_goes_through_a_session() -> Result<()> {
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
    let mut r = shipped(a, ":faders")?;
    let first = r.back();
    // Names, the first fader on the scale of the surface, and lights.
    assert!(
        has(&first, b"\xf0\x00\x00\x66\x14\x12\x00Prism  \xf7"),
        "{first:x?}"
    );
    let raw = (motors::position(0.29) * 16383.).round() as u16;
    assert!(has(&first, &[0xe0, (raw & 127) as u8, (raw >> 7) as u8]));
    assert_eq!(last(&first, 0x90, 24), Some(127));
    assert_eq!(last(&first, 0x90, 25), Some(0));
    assert_eq!(last(&first, 0xb0, 0x30), Some(0x10 | 6));
    r.tick()?;
    let calm: Vec<u8> = r.back();
    assert!(
        !calm.contains(&0xe0),
        "nothing has changed since: {calm:x?}"
    );

    // A finger on fader 2 goes to the unity mark. Its motor is off meanwhile.
    r.send(&[0x90, 0x69, 127, 0xe1, 0x7f, 0x5f])?;
    near(level(&r, 1), motors::volume(12287. / 16383.));
    r.tick()?;
    let back = r.back();
    assert!(!back.contains(&0xe1), "the motor is off: {back:x?}");
    assert!(has(&back, b"0.0 dB"), "the strip shows the level");
    r.send(&[0x90, 0x69, 0])?;
    // The level moves in the program, and the fader is told.
    r.back();
    r.action(Undo)?;
    r.tick()?;
    let raw = (motors::position(level(&r, 1)) * 16383.).round() as u16;
    let back = r.back();
    assert!(
        has(&back, &[0xe1, (raw & 127) as u8, (raw >> 7) as u8]),
        "{back:x?}"
    );

    // Pans turn, and a press brings them back to the middle.
    let pan = at(&r, 0, &Param::Balance);
    r.send(&[0xb0, 16, 5])?;
    assert!(at(&r, 0, &Param::Balance) > pan);
    r.send(&[0x90, 32, 127, 0x90, 32, 0])?;
    near(at(&r, 0, &Param::Balance), 0.5);
    r.tick()?;
    assert_eq!(last(&r.back(), 0xb0, 0x30), Some(17 + 5 + 64));

    // Buttons with lights.
    r.send(&[0x90, 18, 127, 0x90, 18, 0, 0x90, 9, 127, 0x90, 1, 127])?;
    let s = &r.now.session;
    assert!(s.tracks[2].lane.mute && s.tracks[1].lane.solo && r.live.armed(1));
    r.tick()?;
    let back = r.back();
    for n in [18, 9, 1] {
        assert_eq!(last(&back, 0x90, n), Some(127), "{n}");
    }
    r.send(&[0x90, 9, 0, 0x90, 9, 127, 0x90, 9, 0])?;
    assert!(!r.now.session.tracks[1].lane.solo);

    // The bank goes on, and selects there. A selection elsewhere brings it back.
    r.send(&[0x90, 47, 127, 0x90, 47, 0])?;
    r.tick()?;
    assert_eq!(r.station_bank(0), 8);
    let name = r.now.session.tracks[8].lane.name.clone();
    assert!(has(&r.back(), name.as_bytes()), "{name}");
    r.send(&[0x90, 27, 127, 0x90, 27, 0])?;
    assert_eq!(r.now.track, 11);
    r.send(&[0x90, 47, 127, 0x90, 47, 0, 0x90, 47, 127, 0x90, 47, 0])?;
    assert_eq!(r.station_bank(0), 12, "the last bank is full");
    r.send(&[0x90, 48, 127, 0x90, 48, 0])?;
    assert_eq!(r.station_bank(0), 11);
    r.action(Select(2))?;
    r.tick()?;
    assert_eq!(r.station_bank(0), 0);

    // Sends on the knobs, and on the faders when they trade places.
    r.send(&[0x90, 41, 127, 0x90, 41, 0, 0xb0, 17, 20])?;
    let sent = at(&r, 1, &Param::Send(4));
    assert!(sent > 0.05, "{sent}");
    r.send(&[
        0x90, 50, 127, 0x90, 50, 0, 0x90, 105, 127, 0xe1, 0, 0, 0x90, 105, 0,
    ])?;
    near(at(&r, 1, &Param::Send(4)), 0.);
    let volume = level(&r, 1);
    r.send(&[0xb0, 17, 1])?;
    assert!(level(&r, 1) > volume);
    r.send(&[0x90, 50, 127, 0x90, 50, 0])?;
    // The device in focus.
    r.back();
    r.send(&[0x90, 43, 127, 0x90, 43, 0])?;
    r.tick()?;
    let shown = r.remote(0).unwrap();
    let name: String = shown.name.chars().take(5).collect();
    assert!(has(&r.back(), name.as_bytes()), "{name}");
    let old = shown.value;
    r.send(&[0xb0, 16, if old > 0.5 { 0x45 } else { 5 }])?;
    assert_ne!(r.remote(0).unwrap().value, old);
    r.send(&[0x90, 42, 127, 0x90, 42, 0])?;

    // Transport with its lights, the digits, and meters.
    r.a.live.desk = Some(vec![]);
    r.back();
    r.send(&[0x90, 94, 127, 0x90, 94, 0])?;
    assert!(r.play.is_some());
    r.tick()?;
    let back = r.back();
    assert_eq!(
        (last(&back, 0x90, 94), last(&back, 0x90, 93)),
        (Some(127), Some(0))
    );
    r.run(RATE as usize + 4_800)?;
    // Two beats in: the digit of the beat, with its point, and meters. They are
    // told now and then.
    let digit = |b: &[u8]| has(b, &[0xb0, 0x45, b'3' | 0x40]);
    let meter = |b: &[u8]| b.windows(2).any(|w| w[0] == 0xd0 && w[1] & 15 > 0);
    let (end, mut back) = (Instant::now() + Duration::from_secs(20), vec![]);
    while !(digit(&back) && meter(&back)) {
        assert!(Instant::now() < end, "{back:x?}");
        std::thread::sleep(Duration::from_millis(5));
        r.tick()?;
        back.extend(r.back());
    }
    r.send(&[0x90, 93, 127, 0x90, 93, 0])?;
    assert!(r.play.is_none() && r.cursor == 0);
    r.send(&[
        0x90, 92, 127, 0x90, 92, 0, 0x90, 92, 127, 0x90, 92, 0, 0x90, 91, 127,
    ])?;
    assert_eq!(r.cursor, 96_000);
    r.send(&[0xb0, 60, 1])?;
    assert_eq!(r.cursor, 102_000);
    let (looping, click) = (r.looping, r.control.click);
    r.send(&[0x90, 86, 127, 0x90, 86, 0, 0x90, 89, 127, 0x90, 89, 0])?;
    assert!(r.looping != looping && r.control.click != click);
    r.send(&[0x90, 77, 127, 0x90, 77, 0])?;
    assert_eq!(r.envelope.mode, 1);
    r.send(&[0x90, 74, 127, 0x90, 74, 0])?;
    assert_eq!(r.envelope.mode, 0);

    // A surface that asks first gets the answer that the built-in support has.
    let ask = [
        0xf0, 0, 0, 0x66, 0x14, 1, 1, 2, 3, 4, 5, 6, 7, 9, 21, 33, 64, 0xf7,
    ];
    r.back();
    r.send(&ask)?;
    let answer = motors::Surface::answer(&ask).unwrap();
    let back = r.back();
    assert!(has(&back, &answer), "{answer:x?} in {back:x?}");
    fine(&r);
    // Off, it goes dark.
    r.station_change(0, |s| s.on = false)?;
    let back = r.back();
    assert_eq!(last(&back, 0x90, 24), Some(0), "{back:x?}");
    Ok(())
}

/// A project with clips to launch: none where track and scene add up to two
/// more than a number of threes.
fn clips() -> Result<Studio> {
    let mut a = wide()?;
    let s = &mut a.now.session;
    for i in 0..s.tracks.len() {
        if s.tracks[i].lane.clips.is_empty() {
            continue;
        }
        s.tracks[i].lane.slots = Some(vec![None; 24]);
        for j in 0..24 {
            if (i + j) % 3 != 1 {
                s.set_slot(i, j, Some(0))?;
            }
        }
    }
    a.grid_tidy();
    Ok(a)
}

/// What a waiting clip does is told by its pad, and the round of one that plays
/// by the display of the faders.
#[test]
fn pads_and_displays_tell_how_far_the_clips_are() -> Result<()> {
    let mut a = clips()?;
    a.now.session.set_launch_quantum(session::launcher::Quantum::Bar);
    let mut r = shipped(a, ":grid")?;
    r.station_set(0, "count_down", &true.into());
    r.a.live.desk = Some(vec![]);
    r.send(&[0x90, 81, 100, 0x80, 81, 0])?;
    r.run(4_800)?;
    assert_eq!(r.live.state(0, 0), Now::Playing);
    // A scene below waits for the bar.
    r.back();
    r.send(&[0x90, 61, 100, 0x80, 61, 0])?;
    r.run(480)?;
    assert_eq!(r.live.state(0, 2), Now::Queued);
    let beat = r.now.session.bpm.beat() as usize;
    let colour = |bytes: &[u8]| {
        let of = |ch| last(bytes, ch, 61);
        of(0x92).or(of(0x91)).or(of(0x90))
    };
    let far = colour(&r.back());
    let mut near = None;
    for _ in 0..16 {
        r.run(beat / 4)?;
        if r.live.state(0, 2) != Now::Queued {
            break;
        }
        near = colour(&r.back()).or(near);
    }
    assert!(near.is_some() && near != far, "{near:?} after {far:?}");
    r.pause()?;
    fine(&r);

    let mut r = shipped(clips()?, ":faders")?;
    r.a.live.desk = Some(vec![]);
    r.back();
    r.a.slot_act(0, 0)?;
    r.run(4_800)?;
    assert!(!has(&r.back(), b"R 1 "), "only where it is asked for");
    r.station_set(0, "show_clips", &true.into());
    r.tick()?;
    r.tick()?;
    let back = r.back();
    assert!(has(&back, b"R 1 "), "{back:x?}");
    r.pause()?;
    r.tick()?;
    fine(&r);
    Ok(())
}

#[test]
fn a_grid_launches_clips_and_plays_in_a_scale() -> Result<()> {
    let mut r = shipped(clips()?, ":grid")?;
    let first = r.back();
    // Top left is track 1 and scene 1. Track 2 has nothing there.
    assert!(last(&first, 0x90, 81).is_some_and(|v| v > 1), "{first:x?}");
    assert_eq!(last(&first, 0x90, 82), Some(0));
    r.a.live.desk = Some(vec![]);
    r.send(&[0x90, 81, 100, 0x80, 81, 0])?;
    r.run(4_800)?;
    assert_eq!(r.live.state(0, 0), Now::Playing);
    // Playing glows, which is on channel 3.
    assert_eq!(last(&r.back(), 0x92, 81), Some(21));
    r.send(&[0x90, 61, 100, 0x80, 61, 0])?;
    r.run(480)?;
    let back = r.back();
    assert!(
        last(&back, 0x91, 61) == Some(21) || last(&back, 0x92, 61) == Some(21),
        "{back:x?}"
    );
    // Scenes at the side, and a stop for all.
    r.send(&[0xb0, 79, 127, 0xb0, 79, 0])?;
    r.run(200_000)?;
    assert_eq!(r.live.state(2, 1), Now::Playing);
    r.send(&[0xb0, 98, 127, 0xb0, 98, 0])?;
    r.run(200_000)?;
    assert_ne!(r.live.state(2, 1), Now::Playing);
    r.pause()?;
    // The window goes down by a scene and right by a track.
    r.send(&[0xb0, 92, 127, 0xb0, 92, 0, 0xb0, 94, 127, 0xb0, 94, 0])?;
    r.tick()?;
    let back = r.back();
    assert_eq!(last(&back, 0xb0, 91), Some(3), "{back:x?}");
    fine(&r);

    // Notes: the fourth row up of fourths begins fifteen keys higher.
    r.send(&[0xb0, 96, 127, 0xb0, 96, 0])?;
    r.tick()?;
    let back = r.back();
    assert_eq!(last(&back, 0x90, 11), Some(49), "the root: {back:x?}");
    let keys = |r: &mut Rig, bytes: &[u8]| -> Result<Vec<LiveMidi>> {
        r.a.midi_active();
        r.desk.send("dev", bytes);
        while !r.desk.done("dev") {
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(r.control_messages().into_iter().map(|m| m.1).collect())
    };
    let on = |key, velocity| LiveMidi::On {
        channel: 0,
        key,
        velocity,
    };
    let off = |key| LiveMidi::Off { channel: 0, key };
    assert_eq!(keys(&mut r, &[0x90, 41, 100])?, [on(36 + 15, 100)]);
    assert_eq!(last(&r.back(), 0x90, 41), Some(21), "a held key is green");
    // Moved by an octave while it is held: what began is what ends.
    assert_eq!(keys(&mut r, &[0xb0, 91, 127, 0xb0, 91, 0])?, []);
    assert_eq!(keys(&mut r, &[0x80, 41, 0])?, [off(51)]);
    assert_eq!(keys(&mut r, &[0x90, 41, 100])?, [on(63, 100)]);
    let leaned = LiveMidi::Pressure {
        channel: 0,
        key: Some(63),
        value: 90,
    };
    assert_eq!(keys(&mut r, &[0xa0, 41, 90])?, [leaned]);
    // Another mode lets it go.
    assert_eq!(keys(&mut r, &[0xb0, 95, 127])?, [off(63)]);
    // Only the notes of the scale.
    r.station_set(0, "layout", &script::Value::text("Only the scale"));
    r.station_set(0, "from_project", &false.into());
    keys(&mut r, &[0xb0, 96, 127, 0xb0, 92, 127, 0xb0, 92, 0])?;
    for (pad, key) in [(11, 36), (12, 38), (13, 39), (21, 41)] {
        assert_eq!(
            keys(&mut r, &[0x90, pad, 100])?,
            [on(key, 100)],
            "pad {pad}"
        );
        assert_eq!(keys(&mut r, &[0x80, pad, 0])?, [off(key)]);
    }
    fine(&r);
    Ok(())
}

fn drums() -> Result<Studio> {
    let mut a = wide()?;
    let patch = audio::instruments::factory(audio::instruments::Kind::Drums).remove(0);
    let mut p: session::Sequence = serde_json::from_value(serde_json::json!({
        "bpm": 120, "bars": 4, "notes": [], "attack": 1, "release": 100,
    }))?;
    p.patch = Some(Box::new(patch));
    a.now.session.tracks[0].lane.sequence = Some(p);
    a.now.track = 0;
    a.tidy();
    Ok(a)
}

#[test]
fn a_grid_and_a_keyboard_play_the_drum_machine() -> Result<()> {
    let a = drums()?;
    let base = a.now.session.tracks[0].lane.sequence.as_ref().unwrap();
    let base = base.patch.as_ref().unwrap().base();
    let mut r = shipped(a, ":grid")?;
    r.send(&[0xb0, 97, 127, 0xb0, 97, 0])?;
    r.tick()?;
    let first = r.back();
    // Yellow is a sound that waits.
    assert_eq!(last(&first, 0x90, 11), Some(13), "{first:x?}");
    // The second row begins with the fifth pad.
    r.desk.send("dev", &[0x90, 21, 80, 0x80, 21, 0]);
    while !r.desk.done("dev") {
        std::thread::sleep(Duration::from_millis(1));
    }
    let all: Vec<_> = r.control_messages().into_iter().map(|m| m.1).collect();
    let want = [
        LiveMidi::On {
            channel: 0,
            key: base + 4,
            velocity: 80,
        },
        LiveMidi::Off {
            channel: 0,
            key: base + 4,
        },
    ];
    assert_eq!(all, want);
    fine(&r);

    let mut r = shipped(drums()?, ":keyboard")?;
    r.back();
    // Pads on channel 10, keys on channel 1, which play as they are.
    r.desk.send(
        "dev",
        &[0x99, 36, 80, 0x89, 36, 0, 0x90, 36, 70, 0xb0, 64, 127],
    );
    while !r.desk.done("dev") {
        std::thread::sleep(Duration::from_millis(1));
    }
    let all: Vec<_> = r.control_messages().into_iter().map(|m| m.1).collect();
    let key = |m: &LiveMidi| match m {
        LiveMidi::On { key, velocity, .. } => Some((*key, *velocity)),
        _ => None,
    };
    let got: Vec<_> = all.iter().filter_map(key).collect();
    assert_eq!(got, [(base, 80), (36, 70)], "{all:?}");
    assert!(all.iter().any(|m| matches!(
        m,
        LiveMidi::Control {
            control: 64,
            value: 127,
            ..
        }
    )));
    fine(&r);
    Ok(())
}

#[test]
fn a_keyboard_with_knobs_and_pads_goes_through_a_session() -> Result<()> {
    let text = script::Value::text;
    let mut r = shipped(wide()?, ":keyboard")?;
    r.send(&[0xb0, 21, 0, 0xb0, 21, 127])?;
    near(r.remote(0).unwrap().value, 1.);
    // The knobs become volumes, and wait where the track is.
    r.station_set(0, "knobs_do", &text("Levels"));
    let before = level(&r, 2);
    r.send(&[0xb0, 23, 0])?;
    r.send(&[0xb0, 23, 127])?;
    near(level(&r, 2), 1.);
    assert_ne!(before, 1.);
    r.station_set(0, "knobs_do", &text("Pans"));
    r.send(&[0xb0, 24, 0, 0xb0, 24, 127])?;
    near(at(&r, 3, &Param::Balance), 1.);
    r.station_set(0, "knobs_do", &text("Sends"));
    r.send(&[0xb0, 24, 0, 0xb0, 24, 127])?;
    near(at(&r, 3, &Param::Room), 1.);
    // Pads choose tracks, and light up for the one that is.
    r.station_set(0, "pads_do", &text("Tracks"));
    r.tick()?;
    r.back();
    r.send(&[0x99, 38, 90, 0x89, 38, 0])?;
    assert_eq!(r.now.track, 2);
    r.tick()?;
    let back = r.back();
    assert_eq!(
        (last(&back, 0x99, 38), last(&back, 0x99, 36)),
        (Some(127), Some(0))
    );
    r.station_set(0, "pads_do", &text("Mutes"));
    r.send(&[0x99, 39, 90, 0x89, 39, 0])?;
    assert!(r.now.session.tracks[3].lane.mute);
    fine(&r);
    // The settings are kept, and are there with the next start.
    let kept =
        std::fs::read_to_string(r.control.folder.as_ref().unwrap().join("controllers.json"))?;
    assert!(kept.contains("\"pads_do\": \"Mutes\""), "{kept}");
    let mut r = shipped(clips()?, ":keyboard")?;
    r.station_set(0, "pads_do", &text("Scenes"));
    r.a.live.desk = Some(vec![]);
    r.send(&[0x99, 36, 90, 0x89, 36, 0])?;
    r.run(4_800)?;
    assert_eq!(r.live.state(0, 0), Now::Playing);
    assert_eq!(last(&r.back(), 0x99, 36), Some(127));
    r.pause()
}

#[test]
fn pedals_and_buttons_run_the_transport() -> Result<()> {
    let mut r = shipped(Studio::new(None)?, ":buttons")?;
    r.back();
    r.a.live.desk = Some(vec![]);
    r.send(&[0xb0, 64, 127])?;
    assert!(r.play.is_some());
    r.tick()?;
    assert_eq!(last(&r.back(), 0xb0, 64), Some(127));
    r.send(&[0xb0, 64, 0])?;
    assert!(r.play.is_some(), "letting go does nothing");
    r.send(&[0xb0, 66, 127, 0xb0, 66, 0])?;
    assert!(r.play.is_none());
    let looping = r.looping;
    r.send(&[0xb0, 67, 127, 0xb0, 67, 0])?;
    assert_ne!(r.looping, looping);
    // As a key, too.
    let click = r.control.click;
    r.send(&[0x90, 4, 127, 0x80, 4, 0])?;
    assert_ne!(r.control.click, click);
    // A pedal that stays down counts both ways.
    r.station_set(0, "latching", &true.into());
    r.send(&[0xb0, 68, 127])?;
    assert_eq!(r.control.click, click);
    r.send(&[0xb0, 68, 0])?;
    assert_ne!(r.control.click, click);
    // Another job.
    r.station_set(0, "job_1", &script::Value::text("Undo"));
    r.station_set(0, "latching", &false.into());
    r.action(Mute(0))?;
    r.send(&[0xb0, 64, 127, 0xb0, 64, 0])?;
    assert!(!r.now.session.tracks[0].lane.mute);
    fine(&r);
    Ok(())
}

// ---------------------------------------------------------------- the host

/// A script that says what it hears and has a cursor to move.
const WALK: &str = "button on_key note 1\nbutton off_key note 2\nknob level cc 1 takeover jump\n\
    bind on_key to track.next\nbind off_key to track.previous\nbind level to track.level";

#[test]
fn scripts_find_their_devices_by_name_and_by_what_they_answer() -> Result<()> {
    let mut r = Rig::new(
        Studio::new(None)?,
        &[("a", "Nine Pads MIDI 1"), ("b", "Box")],
    )?;
    write(&r, "pads.script", "name \"Pads\"\nmatch port \"nine pads\"")?;
    write(
        &r,
        "box.script",
        "name \"The box\"\nmatch identity \"f0 7e ?? 06 02 7d\"",
    )?;
    r.stations_reload()?;
    r.tick()?;
    let used = |r: &Rig| -> Vec<(String, Option<String>)> {
        let all = r.control.stations.list.iter();
        all.map(|s| (s.setup.script.clone(), s.setup.input.clone()))
            .collect()
    };
    assert_eq!(used(&r), [("pads.script".into(), Some("a".into()))]);
    assert!(r.status.contains("Pads"), "{}", r.status);
    fine(&r);
    // The other is asked who it is, once.
    let ask = [0xf0, 0x7e, 0x7f, 6, 1, 0xf7];
    let began = Instant::now();
    let mut told = vec![];
    while !has(&told, &ask) {
        assert!(began.elapsed() < Duration::from_secs(5));
        r.tick()?;
        told.extend(r.back_from("b"));
    }
    assert!(!has(&r.back_from("a"), &ask), "this one is known already");
    r.send_from("b", &[0xf0, 0x7e, 0, 6, 2, 0x7d, 1, 2, 0xf7])?;
    r.tick()?;
    assert_eq!(used(&r)[1], ("box.script".into(), Some("b".into())));
    r.tick()?;
    fine(&r);
    // Taken away by hand, it does not come back by itself.
    r.station_remove(0)?;
    look(&mut r)?;
    assert_eq!(used(&r).len(), 1);
    // Nor does anything come when that is turned off.
    r.control.stations.automatic = false;
    r.desk.plug("c", "Nine Pads MIDI 2");
    r.control.ports.refresh();
    look(&mut r)?;
    assert_eq!(used(&r).len(), 1);
    r.control.stations.automatic = true;
    r.tick()?;
    assert_eq!(used(&r)[1], ("pads.script".into(), Some("c".into())));
    // A port with a role that somebody gave it is left alone.
    let mut r = Rig::new(Studio::new(None)?, &[("a", "Nine Pads")])?;
    write(&r, "pads.script", "name \"Pads\"\nmatch port \"nine pads\"")?;
    r.control.ports.setup_mut("a").roles.surface = true;
    r.stations_reload()?;
    r.tick()?;
    assert!(r.control.stations.list.is_empty());
    Ok(())
}

/// Those beyond the 200 that are read do not vanish without a word.
#[test]
fn a_folder_with_too_many_scripts_says_so() -> Result<()> {
    let mut r = own(Studio::new(None)?, "light l note 1")?;
    let own = |r: &Rig| -> Vec<(String, Option<String>)> {
        let all = r.control.stations.library.all.iter().filter(|e| e.own());
        let mut all: Vec<_> = all
            .map(|e| {
                let wrong = e.program.as_ref().err().map(|f| f.to_string());
                (e.name().to_string(), wrong)
            })
            .collect();
        all.sort();
        all
    };
    for n in 0..200 {
        let text = format!("name \"N{n:03}\"\nlight l note 1");
        write(&r, &format!("n{n:03}.script"), &text)?;
    }
    r.stations_reload()?;
    let all = own(&r);
    assert_eq!(all.len(), 201);
    let wrong: Vec<_> = all.iter().filter_map(|e| e.1.as_ref()).collect();
    assert_eq!(wrong.len(), 1);
    assert!(wrong[0].contains("Up to 200 scripts are read"), "{wrong:?}");
    // One less, and all of them are there.
    let dir = r.control.folder.as_ref().unwrap().join("controllers");
    std::fs::remove_file(dir.join("n000.script"))?;
    r.stations_reload()?;
    let all = own(&r);
    assert_eq!(all.len(), 200);
    assert!(all.iter().all(|e| e.1.is_none()), "{all:?}");
    fine(&r);
    Ok(())
}

#[test]
fn a_script_is_read_again_when_its_file_changes() -> Result<()> {
    let text = |n: u8| {
        format!("name \"Mine\"\nlight l note 1\nshow l = {n}\nlet x = 1\non start\nlog(\"start {n}\")\nend")
    };
    let mut r = own(Studio::new(None)?, &text(5)[12..])?;
    r.tick()?;
    assert_eq!(last(&r.back(), 0x90, 1), Some(5));
    write(&r, "mine.script", &text(77))?;
    look(&mut r)?;
    r.tick()?;
    assert_eq!(last(&r.back(), 0x90, 1), Some(77));
    assert_eq!(said(&r, 0), ["start 5", "start 77"]);
    // With a mistake in it the one before goes on, and the page says why.
    write(
        &r,
        "mine.script",
        "name \"Mine\"\nlight l note 1\nshow l = x",
    )?;
    look(&mut r)?;
    r.tick()?;
    let s = &r.control.stations.list[0];
    assert_eq!(
        s.broken.as_ref().unwrap().to_string(),
        "Line 3: There is nothing called x"
    );
    assert_eq!(r.station_state(s), State::Before);
    assert!(r.control.stations.hears("dev"));
    r.open_control(pages::Kind::Controllers)?;
    let panel = r.control_panel().unwrap();
    let all = panel.fixed.iter().chain(&panel.rows);
    let wrong: Vec<_> = all
        .filter(|l| l.mark == station_pages::Mark::Wrong)
        .collect();
    assert!(
        wrong.iter().any(|l| l.text.contains("nothing called x")),
        "{wrong:?}"
    );
    // Mended, it is the new one. Touched, nothing starts again.
    write(&r, "mine.script", &text(9))?;
    look(&mut r)?;
    r.tick()?;
    fine(&r);
    assert_eq!(last(&r.back(), 0x90, 1), Some(9));
    write(&r, "mine.script", &text(9))?;
    look(&mut r)?;
    assert_eq!(said(&r, 0).len(), 3);
    // A file that is gone for a moment is being saved.
    let file = r
        .control
        .folder
        .as_ref()
        .unwrap()
        .join("controllers/mine.script");
    std::fs::remove_file(&file)?;
    look(&mut r)?;
    assert!(r.control.stations.hears("dev"));
    // Everything on request.
    write(&r, "mine.script", &text(9))?;
    r.stations_reload()?;
    r.tick()?;
    assert_eq!(said(&r, 0).len(), 4);
    // What is no script at all, or no text, does no harm.
    let dir = r.control.folder.as_ref().unwrap().join("controllers");
    std::fs::write(dir.join("noise.script"), [0u8, 255, 254, 7])?;
    std::fs::write(dir.join("large.script"), vec![b'#'; 300 << 10])?;
    std::fs::create_dir_all(dir.join("folder.script"))?;
    r.stations_reload()?;
    let broken = r.control.stations.library.all.iter();
    assert_eq!(broken.filter(|e| e.program.is_err()).count(), 3);
    fine(&r);
    Ok(())
}

#[test]
fn what_goes_wrong_is_counted_and_shown_and_the_rest_goes_on() -> Result<()> {
    let mut r = own(
        Studio::new(None)?,
        "button a note 1\nbutton b note 2\nbutton c note 3\non a pressed(v)\nlog(1 + none)\nend\n\
         on b pressed(v)\ntransport.loop = on\nend\non c pressed(v)\nwhile on\nend\nend",
    )?;
    for _ in 0..3 {
        r.send(&[0x90, 1, 1, 0x80, 1, 0])?;
    }
    let s = &r.control.stations.list[0];
    assert_eq!(s.faults.len(), 1);
    assert_eq!(
        (s.faults[0].0.to_string(), s.faults[0].1),
        ("Line 6: + does not go with 1 and none".into(), 3)
    );
    r.a.looping = false;
    r.send(&[0x90, 2, 1, 0x80, 2, 0])?;
    assert!(r.looping);
    // One that never ends is stopped, and the song plays on.
    r.play()?;
    r.run(9_600)?;
    let began = Instant::now();
    for _ in 0..5 {
        r.send(&[0x90, 3, 1, 0x80, 3, 0])?;
        r.run(960)?;
    }
    assert!(began.elapsed() < Duration::from_secs(10));
    assert_eq!(r.station_state(&r.control.stations.list[0]), State::Stopped);
    assert!(r.play.is_some());
    assert_eq!(r.a.play.as_ref().unwrap().performed(), 9_600 + 5 * 960);
    // Reload starts it again.
    r.stations_reload()?;
    r.tick()?;
    fine(&r);
    r.pause()
}

#[test]
fn each_controller_looks_where_it_is_told_to() -> Result<()> {
    let mut r = Rig::new(wide()?, &[("a", "A"), ("b", "B"), ("c", "C"), ("d", "D")])?;
    write(&r, "walk.script", &format!("name \"Walk\"\n{WALK}"))?;
    r.stations_reload()?;
    for (i, port) in ["a", "b", "c", "d"].into_iter().enumerate() {
        r.station_add("walk.script", Some(port.into()), true)?;
        let looks = [Looks::Selection, Looks::Own, Looks::Shared, Looks::Shared][i];
        r.station_change(i, |s| s.looks = looks)?;
    }
    r.tick()?;
    fine(&r);
    let level = |r: &mut Rig, port: &str, v: u8| r.send_from(port, &[0xb0, 1, v]);
    let next = [0x90, 1, 1, 0x80, 1, 0];
    // Its own goes on without the selection.
    r.send_from("b", &next)?;
    r.send_from("b", &next)?;
    assert_eq!(r.now.track, 0);
    level(&mut r, "b", 0)?;
    near(at(&r, 2, &Param::Volume), 0.);
    // The two that share one go together.
    r.send_from("c", &next)?;
    r.send_from("d", &next)?;
    r.send_from("d", &next)?;
    level(&mut r, "c", 127)?;
    near(at(&r, 3, &Param::Volume), 1.);
    // The first moves the selection, and with it the program.
    r.send_from("a", &next)?;
    assert_eq!(r.now.track, 1);
    level(&mut r, "a", 0)?;
    near(at(&r, 1, &Param::Volume), 0.);
    fine(&r);
    Ok(())
}

#[test]
fn cursors_and_banks_stay_with_their_tracks() -> Result<()> {
    let mut a = wide()?;
    for (i, t) in a.now.session.tracks.iter_mut().enumerate() {
        t.lane.name = format!("T{i}");
    }
    let mut r = own(a, &format!("{WALK}\nknob b[8] cc 10 + i takeover jump\nbind b[i] to bank.track[i].pan\nlet name_now = \"\"\non tick\nname_now = track.name\nend"))?;
    r.station_change(0, |s| s.looks = Looks::Own)?;
    r.tick()?;
    let mut v = 0u8;
    // Which track the knob moves now, by its name.
    let mut whose = |r: &mut Rig| -> Result<String> {
        v = if v == 0 { 127 } else { 0 };
        let before: Vec<f64> = r.now.session.tracks.iter().map(|t| t.lane.volume).collect();
        r.send(&[0xb0, 1, v])?;
        let all = r.now.session.tracks.iter().zip(before);
        let moved: Vec<_> = all.filter(|(t, b)| t.lane.volume != *b).collect();
        assert_eq!(moved.len(), 1);
        Ok(moved[0].0.lane.name.clone())
    };
    for _ in 0..3 {
        r.send(&[0x90, 1, 1, 0x80, 1, 0])?;
    }
    assert_eq!(whose(&mut r)?, "T3");
    // One comes above it, one goes, and it moves.
    r.action(Select(0))?;
    r.perform(commands::index("track.duplicate"))?;
    assert_eq!(r.now.session.tracks.len(), 21);
    assert_eq!(whose(&mut r)?, "T3");
    r.perform(commands::index("track.delete"))?;
    assert_eq!(whose(&mut r)?, "T3");
    r.action(Select(3))?;
    r.perform(commands::index("track.down"))?;
    assert_eq!(r.now.session.tracks[4].lane.name, "T3");
    assert_eq!(whose(&mut r)?, "T3");
    r.perform(commands::index("track.up"))?;
    assert_eq!(whose(&mut r)?, "T3");
    // Its track goes: whatever is there now takes the place.
    r.action(Select(3))?;
    r.perform(commands::index("track.delete"))?;
    let here = r.now.session.tracks[3].lane.name.clone();
    assert_eq!(whose(&mut r)?, here);
    // The bank follows its cursor, and stays inside when tracks go.
    for _ in 0..12 {
        r.send(&[0x90, 1, 1, 0x80, 1, 0])?;
    }
    r.tick()?;
    let bank = r.station_bank(0);
    assert!(bank == 8 || bank == 11, "{bank}");
    r.send(&[0xb0, 11, 127])?;
    near(at(&r, bank, &Param::Balance), 1.);
    for _ in 0..10 {
        let last = r.now.session.tracks.len() - 1;
        r.action(Select(last))?;
        r.perform(commands::index("track.delete"))?;
    }
    r.tick()?;
    let n = r.now.session.tracks.len();
    assert_eq!(r.station_bank(0), n - 8);
    r.send(&[0xb0, 18, 0])?;
    near(at(&r, n - 1, &Param::Balance), 0.);
    fine(&r);
    Ok(())
}

#[test]
fn what_is_set_for_controllers_is_kept_and_projects_know_nothing_of_it() -> Result<()> {
    let mut r = shipped(Studio::new(None)?, ":keyboard")?;
    let before = r.now.id;
    r.station_change(0, |s| {
        s.looks = Looks::Shared;
        s.allowed = vec!["127.0.0.1:9001".into()];
    })?;
    r.station_set(0, "first_knob", &script::Value::Num(33.));
    r.station_set(0, "nonsense", &script::Value::None);
    assert!(r.now.id == before && !r.dirty());
    let folder = r.control.folder.clone().unwrap();
    let file = folder.join("controllers.json");
    let kept = std::fs::read_to_string(&file)?;
    // The same program, started again.
    let mut b = Studio::new(None)?;
    b.control.folder = Some(folder.clone());
    b.stations_load();
    let (old, new) = (
        &r.control.stations.list[0].setup,
        &b.control.stations.list[0].setup,
    );
    assert_eq!(old, new);
    assert_eq!(new.values["first_knob"], stations::Plain::Number(33.));
    b.stations_store();
    assert_eq!(std::fs::read_to_string(&file)?, kept);
    // Damaged, or with addresses that are none: no harm, and a copy.
    std::fs::write(&file, kept.replace("127.0.0.1:9001", "somewhere"))?;
    let mut b = Studio::new(None)?;
    b.control.folder = Some(folder.clone());
    b.stations_load();
    assert!(b.control.stations.list[0].setup.allowed.is_empty());
    std::fs::write(&file, &kept[..kept.len() / 2])?;
    let mut b = Studio::new(None)?;
    b.control.folder = Some(folder.clone());
    b.stations_load();
    assert!(b.control.stations.list.is_empty() && b.status.contains("could not be read"));
    assert_eq!(
        std::fs::read(folder.join("controllers.json.old"))?,
        &kept.as_bytes()[..kept.len() / 2]
    );
    // A copy to change, under a name of its own, is what is used from then on.
    let path = r.station_copy(0)?;
    assert!(path.ends_with("controllers/my-keyboard.script"));
    let again = r.station_copy(0)?;
    assert!(
        again.ends_with("controllers/my-my-keyboard.script"),
        "{}",
        again.display()
    );
    r.tick()?;
    fine(&r);
    Ok(())
}

#[test]
fn another_project_takes_over_without_stuck_keys_or_fingers() -> Result<()> {
    let text = "button a note 1\nfader f cc 1 takeover jump\ntouch t note 2\nbind f to track.pan\nbind t to track.pan.touch\n\
        on a pressed(v)\nnotes.play(60, v)\nend\non a released\nnotes.stop(60)\nend\non change program.project as x\nlog(\"moved\")\nend";
    let mut r = own(Studio::new(None)?, text)?;
    r.action(Mute(0))?;
    r.desk.send("dev", &[0x90, 2, 1, 0x90, 1, 100]);
    while !r.desk.done("dev") {
        std::thread::sleep(Duration::from_millis(1));
    }
    let on = r.control_messages();
    assert!(on
        .iter()
        .any(|m| matches!(m.1, LiveMidi::On { key: 60, .. })));
    r.perform(commands::index("file.new"))?;
    let off = r.control_messages();
    r.desk.send("dev", &[0x80, 1, 0]);
    while !r.desk.done("dev") {
        std::thread::sleep(Duration::from_millis(1));
    }
    let later = r.control_messages();
    let up = |m: &(Instant, LiveMidi, usize, bool)| matches!(m.1, LiveMidi::Off { key: 60, .. });
    assert!(off.iter().chain(&later).any(up), "{off:?} {later:?}");
    // The new one is moved, and the old one is as it was.
    let t = Studio::new(None)?.now.session.tracks[0].clone();
    r.now.session.tracks.push(t);
    r.a.tidy();
    r.send(&[0xb0, 1, 127])?;
    near(at(&r, 0, &Param::Balance), 1.);
    fine(&r);
    r.perform(commands::index("project.previous"))?;
    assert!(at(&r, 0, &Param::Balance) < 1.);
    Ok(())
}

// ------------------------------------------------------------------ timing

/// A song that plays, with this device on it.
fn rolling(mut r: Rig) -> Result<Rig> {
    r.a.live.desk = Some(vec![]);
    r.play()?;
    r.run(24_000)?;
    r.envelope.mode = 1;
    Ok(r)
}
/// Where the curve of a setting first leaves `rest`.
fn first_move(r: &Rig, rest: f32) -> u64 {
    let points = auto::points(&r.now.session, Owner::Track(0), &Param::Balance).unwrap();
    let moved = |t: &u64| (auto::value(&points, *t).unwrap() - rest).abs() > 0.01;
    (0..48_000).find(moved).unwrap()
}

#[test]
fn a_script_moves_things_when_a_learned_control_would() -> Result<()> {
    let bind = "knob a cc 30 takeover jump\nbind a to track.pan";
    let mut a = rolling(own(Studio::new(None)?, bind)?)?;
    let mut b = Rig::new(Studio::new(None)?, &[("dev", "Device")])?;
    b.control.ports.setup_mut("dev").roles.surface = true;
    b.tick()?;
    b.learn(Owner::Track(0), Param::Balance, 1)?;
    b.send(&[0xb0, 30, 60])?;
    let spot = b.mapping_spots()[0].clone();
    b.mapping_change(&spot, |m| m.takeover = Takeover::Jump);
    let mut b = rolling(b)?;
    let mut found = vec![];
    for r in [&mut a, &mut b] {
        let rest = at(r, 0, &Param::Balance);
        // A message that waited for a tenth of a second.
        let h = Heard {
            struck: false,
            at: Instant::now() - Duration::from_millis(100),
            slot: r.control.ports.slot_of("dev").unwrap(),
            message: LiveMidi::Control {
                channel: 0,
                control: 30,
                value: 127,
            },
        };
        let used = r.control_message(&h, "dev") || r.station_message(&h, "dev");
        assert!(used);
        r.run(9_600)?;
        r.finish_write();
        assert_eq!(at(r, 0, &Param::Balance), rest, "the setting itself stays");
        found.push(first_move(r, rest));
        r.pause()?;
    }
    // Both a tenth of a second before the playhead, which stood at 24000.
    for f in &found {
        assert!((18_000..=19_300).contains(f), "{found:?}");
    }
    assert!(found[0].abs_diff(found[1]) < 480, "{found:?}");
    Ok(())
}

#[test]
fn automation_is_recorded_from_touch_to_release() -> Result<()> {
    let text = "fader f bend takeover jump\ntouch t note 104\nmotor f touch t\nbind f to track.pan\nbind t to track.pan.touch";
    let mut r = rolling(own(Studio::new(None)?, text)?)?;
    let rest = at(&r, 0, &Param::Balance);
    r.send(&[0x90, 104, 127, 0xe0, 127, 127])?;
    r.run(24_000)?;
    // It is held, and nothing moves: the curve goes on at the value.
    r.send(&[0x90, 104, 0])?;
    r.run(24_000)?;
    r.finish_write();
    assert_eq!(at(&r, 0, &Param::Balance), rest);
    let points = auto::points(&r.now.session, Owner::Track(0), &Param::Balance).unwrap();
    let value = |t: u64| auto::value(&points, t).unwrap();
    near(value(12_000), rest);
    near(value(30_000), 1.);
    near(value(46_000), 1.);
    // Let go, it goes back to what was there.
    near(value(70_000), rest);
    fine(&r);
    // One undo takes the whole take back.
    r.pause()?;
    r.action(Undo)?;
    assert!(
        auto::points(&r.now.session, Owner::Track(0), &Param::Balance).is_none_or(|p| p.is_empty())
    );
    Ok(())
}

/// What a second and a half of the song sounds like while `f` goes on.
fn heard(mut r: Rig, mut f: impl FnMut(&mut Rig, usize) -> Result<()>) -> Result<Vec<f32>> {
    r.play()?;
    for k in 0..15 {
        f(&mut r, k)?;
        r.run(4_800)?;
    }
    r.pause()?;
    Ok(std::mem::take(&mut r.heard))
}

#[test]
fn the_sound_is_the_same_to_the_bit_with_controllers_that_rest_and_reload() -> Result<()> {
    let plain = Rig::new(wide()?, &[("dev", "Device")])?;
    let plain = heard(plain, |_, _| Ok(()))?;
    assert!(plain.iter().any(|x| x.abs() > 0.01));
    let mut r = Rig::new(
        wide()?,
        &[("a", "A"), ("b", "B"), ("c", "C"), ("d", "D"), ("e", "E")],
    )?;
    for ((key, _), port) in SHIPPED.iter().zip(["a", "b", "c", "d", "e"]) {
        r.station_add(key, Some(port.into()), true)?;
    }
    r.net_change(|s| (s.on, s.port) = (true, 0));
    r.tick()?;
    fine(&r);
    assert!(r.control.net.listening().is_some());
    let busy = heard(r, |r, k| {
        if k % 5 == 4 {
            r.stations_reload()?;
            r.tick()?;
            fine(r);
        }
        Ok(())
    })?;
    assert_eq!(plain.len(), busy.len());
    let other = plain
        .iter()
        .zip(&busy)
        .position(|(a, b)| a.to_bits() != b.to_bits());
    assert_eq!(other, None);
    Ok(())
}

/// Memory that is asked for or given back while a block is played.
fn block(r: &mut Rig) -> u64 {
    if let Some(d) = r.a.live.desk.as_mut().and_then(Vec::pop) {
        r.out = Some(d);
    }
    let out = r.out.as_mut().unwrap();
    out.waits(480);
    audio::device_tests::allocations(|| drop(out.frames(480)))
}

#[test]
fn the_thread_that_plays_never_allocates_for_a_script() -> Result<()> {
    // What the test itself asks for and gives back with each block.
    let mut r = Rig::new(wide()?, &[("dev", "Device")])?;
    r.play()?;
    r.run(9_600)?;
    let own = block(&mut r);
    let mut r = shipped(wide()?, ":faders")?;
    r.play()?;
    r.run(9_600)?;
    for k in 0..40u8 {
        r.send(&[0x90, 104, 127, 0xe0, 0, k * 3, 0x90, 104, 0, 0xb0, 16, 1])?;
        assert_eq!(block(&mut r), own);
    }
    fine(&r);
    r.pause()
}

/// Files of every earlier stage, saved by a program that scripts look at.
#[test]
fn old_projects_are_saved_to_the_same_bytes_with_scripts_at_work() -> Result<()> {
    let mut r = Rig::new(Studio::new(None)?, &[("a", "A"), ("b", "B"), ("c", "C")])?;
    for (key, port) in [(":faders", "a"), (":grid", "b"), (":knobs", "c")] {
        r.station_add(key, Some(port.into()), true)?;
    }
    r.net_change(|s| (s.on, s.port) = (true, 0));
    let dir = tempfile::tempdir()?;
    for (name, bytes) in audio::stage_tests::files()? {
        let path = dir.path().join(format!("{name}.tcs"));
        std::fs::write(&path, &bytes)?;
        r.open_project(&path)?;
        for _ in 0..3 {
            r.tick()?;
        }
        // To the next bank and page, and through the modes.
        r.send_from(
            "a",
            &[
                0x90, 47, 127, 0x90, 47, 0, 0x90, 43, 127, 0x90, 43, 0, 0x90, 99, 127,
            ],
        )?;
        r.send_from("b", &[0xb0, 96, 127, 0xb0, 96, 0])?;
        fine(&r);
        assert!(!r.dirty(), "{name}");
        r.perform(commands::index("file.save"))?;
        let limit = Instant::now() + Duration::from_secs(30);
        while r.job.is_some() {
            assert!(Instant::now() < limit);
            r.tick()?;
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(
            std::fs::read(&path)? == bytes,
            "{name} was saved differently"
        );
        r.perform(commands::index("project.close"))?;
    }
    Ok(())
}
