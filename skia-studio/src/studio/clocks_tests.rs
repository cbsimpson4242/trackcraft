// SPDX-License-Identifier: GPL-3.0-or-later
//! Who gives a port its clock, at simulated ports: the clock of the program
//! and those of devices say the same, and no port hears two of them.
use super::*;
use crate::audio::sound::Patch;
use session::rig::Way;
use std::time::{Duration, Instant};

use super::super::control::tests::Rig;

fn made(kind: Kind, id: u16, port: &str, set: &[(&str, f32)]) -> Module {
    let mut m = Module::new(kind);
    (m.id, m.port) = (id, Some(port.into()));
    for (name, v) in set {
        let at = kind.specs().iter().position(|s| s.name == *name);
        m.params[at.unwrap_or_else(|| panic!("no {name}"))] = *v;
    }
    m
}
/// A silent song at 120 BPM with these devices, a port that only devices send
/// to, one that the program sends its clock to, and one that is free.
fn rig(modules: Vec<Module>) -> Result<Rig> {
    let chosen: Vec<_> = modules.iter().filter_map(|m| m.port.clone()).collect();
    let mut t = session::create("Gear".into(), |w| {
        (0..2_000_000).try_for_each(|_| Ok(w.write_sample(0f32)?))
    })?;
    t.lane.sound = Patch {
        enabled: true,
        modules,
        ..Default::default()
    };
    let s = Session {
        tracks: vec![t],
        master: 1.,
        bpm: 120.into(),
        ..Session::default()
    };
    let mut a = Studio::from_session(s, "Gear".into());
    a.looping = false;
    let ports = [("gear", "Gear"), ("own", "Own"), ("free", "Free")];
    let mut r = Rig::new(a, &ports)?;
    r.control.ports.setup_mut("own").roles.clock_out = true;
    // As the choice of a port on the page of a device does.
    for port in chosen {
        r.a.instrument_port(&port);
    }
    // The first look finds the ports, the second one uses them.
    r.tick()?;
    r.tick()?;
    Ok(r)
}
/// Play for so many seconds of real time, as both threads at the ports go by
/// the clock on the wall.
fn wait(r: &mut Rig, seconds: f64) -> Result<()> {
    let began = Instant::now();
    let blocks = (seconds * RATE as f64 / 480.) as u32;
    for k in 0..blocks {
        if let Some(d) = r.a.live.desk.as_mut().and_then(Vec::pop) {
            r.out = Some(d);
        }
        if let Some(out) = &mut r.out {
            out.play(480, Instant::now());
        }
        r.tick()?;
        let next = began + Duration::from_millis(10) * (k + 1);
        std::thread::sleep(next.saturating_duration_since(Instant::now()));
    }
    Ok(())
}
fn stop(r: &mut Rig) -> Result<()> {
    r.action(Play)?;
    r.tick()?;
    std::thread::sleep(Duration::from_millis(30));
    Ok(())
}
/// What was said between ticks, each with the ticks since the one before it.
fn told(all: &[u8]) -> Vec<(usize, Vec<u8>)> {
    let (mut out, mut ticks, mut i) = (vec![], 0, 0);
    while i < all.len() {
        let n = match all[i] {
            0xf2 => 3,
            0xf3 => 2,
            0xf8 => {
                ticks += 1;
                i += 1;
                continue;
            }
            _ => 1,
        };
        out.push((std::mem::take(&mut ticks), all[i..(i + n).min(all.len())].to_vec()));
        i += n;
    }
    out.push((ticks, vec![]));
    out
}
/// Both ports were sent the same. The last tick before a stop by hand may have
/// come at one of them only.
fn alike(r: &mut Rig, what: &str) -> Vec<(usize, Vec<u8>)> {
    let (gear, own) = (told(&r.back_from("gear")), told(&r.back_from("own")));
    let words = |x: &[(usize, Vec<u8>)]| x.iter().map(|m| m.1.clone()).collect::<Vec<_>>();
    assert_eq!(words(&gear), words(&own), "{what}\n{gear:?}\n{own:?}");
    for (a, b) in gear.iter().zip(&own) {
        let by_hand = a.1 == [0xfc];
        assert!(a.0.abs_diff(b.0) <= usize::from(by_hand), "{what}\n{gear:?}\n{own:?}");
    }
    gear
}
fn note(r: &Rig, i: usize) -> (String, bool) {
    let m = &r.now.session.tracks[0].lane.sound.modules[i];
    r.sender_note(Owner::Track(0), Way::default(), m).unwrap()
}
fn count(all: &[u8], what: u8) -> usize {
    all.iter().filter(|b| **b == what).count()
}

#[test]
fn a_device_and_the_program_say_the_same_about_the_song() -> Result<()> {
    let mut r = rig(vec![made(Kind::MidiClock, 1, "gear", &[])])?;
    // From the beginning.
    r.play()?;
    wait(&mut r, 1.)?;
    stop(&mut r)?;
    let all = alike(&mut r, "from the start");
    assert_eq!((all[0].0, &all[0].1), (0, &vec![0xfa]));
    assert!((46..=50).contains(&all[1].0), "{all:?}");
    // From places in the middle, on a sixteenth and between two of them.
    for from in [96_000u64, 100_500, 12_345] {
        r.cursor = from;
        r.play()?;
        wait(&mut r, 0.7)?;
        stop(&mut r)?;
        let all = alike(&mut r, &format!("from {from}"));
        let pos = from.div_ceil(6_000);
        let place = vec![0xf2, (pos & 127) as u8, (pos >> 7) as u8];
        assert_eq!((&all[0].1, &all[1].1), (&place, &vec![0xfb]), "{all:?}");
    }
    // Somewhere else while it plays.
    r.cursor = 0;
    r.play()?;
    wait(&mut r, 0.5)?;
    r.locate(240_000)?;
    wait(&mut r, 0.5)?;
    stop(&mut r)?;
    let all = alike(&mut r, "a jump");
    assert_eq!(all.iter().filter(|m| m.1 == [0xfb]).count(), 1);
    // Round a loop whose ends are on sixteenths, and one where they are not.
    for (a, b) in [(24_000, 48_000), (25_000, 50_500)] {
        r.arrange.cycle = Some((a, b));
        (r.looping, r.cursor) = (true, a);
        r.play()?;
        wait(&mut r, 1.8)?;
        stop(&mut r)?;
        let all = alike(&mut r, &format!("a loop from {a} to {b}"));
        assert!(all.iter().filter(|m| m.1 == [0xfb]).count() >= 3, "{all:?}");
    }
    Ok(())
}

#[test]
fn both_follow_the_tempo_lane() -> Result<()> {
    let mut r = rig(vec![made(Kind::MidiClock, 1, "gear", &[])])?;
    // Faster and faster over a bar, then slow at once.
    r.a.change(|s, _, _| {
        s.add_point(48_000)?;
        s.set_bpm(48_000, 200.into())?;
        s.set_ramp(0, true)?;
        let at = s.ahead(48_000, 2.);
        s.add_point(at)?;
        s.set_bpm(at, 75.into()).map(drop)
    })?;
    assert!(!r.now.session.one_tempo());
    r.play()?;
    wait(&mut r, 2.4)?;
    stop(&mut r)?;
    let all = alike(&mut r, "tempo lane");
    // It never had to say again where it is.
    assert_eq!(all.len(), 3, "{all:?}");
    let beats = r.now.session.quarters(0, 115_200);
    assert!((all[1].0 as f64 - beats * 24.).abs() < 3., "{beats} {all:?}");
    Ok(())
}

#[test]
fn gear_does_not_notice_that_another_playback_goes_on() -> Result<()> {
    let mut r = rig(vec![
        made(Kind::MidiClock, 1, "gear", &[]),
        made(Kind::MidiControl, 2, "free", &[("Knob 1", 0.5)]),
    ])?;
    r.play()?;
    wait(&mut r, 0.6)?;
    assert_eq!(r.back_from("free"), [0xb0, 74, 64]);
    // What a session or another clock makes of a new tempo.
    for _ in 0..2 {
        assert!(r.a.go_on(None)?);
        wait(&mut r, 0.6)?;
    }
    stop(&mut r)?;
    let all = alike(&mut r, "the same place");
    assert_eq!(all.len(), 3, "{all:?}");
    assert!((84..=90).contains(&all[1].0), "{all:?}");
    assert!(r.back_from("free").is_empty());
    Ok(())
}

#[test]
fn a_port_has_one_clock_and_one_that_starts_it() -> Result<()> {
    let mut r = rig(vec![
        made(Kind::MidiClock, 1, "gear", &[]),
        made(Kind::MidiClock, 2, "gear", &[]),
        made(Kind::MidiSong, 3, "gear", &[("Transport", 1.), ("Song", 4.)]),
        made(Kind::MidiClock, 4, "own", &[]),
    ])?;
    let beat = |r: &Rig, port: &str| {
        let b = r.port_beat(&r.senders(), port);
        (b.ticks, b.transport)
    };
    assert_eq!(beat(&r, "gear"), (By::Device(0), By::Device(0)));
    assert_eq!(beat(&r, "own"), (By::Program, By::Program));
    assert_eq!(beat(&r, "free"), (By::Nobody, By::Nobody));
    assert_eq!(note(&r, 0), ("Sends to Gear".into(), false));
    assert!(note(&r, 1).1 && note(&r, 3).1);
    let (text, silent) = note(&r, 2);
    assert!(!silent && text.contains("as a clock on Gear does"), "{text}");
    r.back_from("gear");
    r.play()?;
    wait(&mut r, 1.)?;
    for port in ["gear", "own"] {
        let got = r.back_from(port);
        assert_eq!(count(&got, 0xfa), 1, "{port} {got:02x?}");
        assert!((45..=50).contains(&count(&got, 0xf8)), "{port} {got:02x?}");
    }
    // The clock lets the song device start the gear.
    let at = midi_out_transport(Kind::MidiClock);
    r.a.change(|s, _, _| {
        s.tracks[0].lane.sound.modules[0].params[at] = 0.;
        Ok(())
    })?;
    assert_eq!(beat(&r, "gear"), (By::Device(0), By::Device(2)));
    wait(&mut r, 1.)?;
    let got = r.back_from("gear");
    assert_eq!((count(&got, 0xfc), count(&got, 0xfb)), (1, 1), "{got:02x?}");
    assert!((44..=50).contains(&count(&got, 0xf8)), "{got:02x?}");
    // The program takes the ticks of the port, and then the transport.
    r.control.ports.setup_mut("gear").roles.clock_out = true;
    let ways = r.sync.prefs.ports.entry("gear".into()).or_default();
    ways.to.transport = false;
    r.tick()?;
    assert_eq!(beat(&r, "gear"), (By::Program, By::Device(2)));
    wait(&mut r, 0.6)?;
    stop(&mut r)?;
    r.back_from("gear");
    r.cursor = 0;
    r.play()?;
    wait(&mut r, 1.)?;
    stop(&mut r)?;
    let got = r.back_from("gear");
    assert_eq!((count(&got, 0xfa), count(&got, 0xfc)), (1, 1), "{got:02x?}");
    assert!((45..=50).contains(&count(&got, 0xf8)), "{got:02x?}");
    Ok(())
}

#[test]
fn a_port_changes_hands_while_the_song_plays() -> Result<()> {
    let mut r = rig(vec![made(Kind::MidiClock, 1, "own", &[])])?;
    assert!(note(&r, 0).1);
    r.play()?;
    wait(&mut r, 0.5)?;
    let got = r.back_from("own");
    assert_eq!((count(&got, 0xfa), count(&got, 0xfc)), (1, 0), "{got:02x?}");
    for program in [false, true, false] {
        r.control.ports.setup_mut("own").roles.clock_out = program;
        r.tick()?;
        wait(&mut r, 0.8)?;
        let got = r.back_from("own");
        assert_eq!(note(&r, 0).1, program);
        // The old one stops before the new one says where the song is.
        let words: Vec<_> = told(&got).into_iter().map(|m| m.1).collect();
        let stops: Vec<_> = (0..words.len()).filter(|&i| words[i] == [0xfc]).collect();
        let goes: Vec<_> = (0..words.len()).filter(|&i| words[i] == [0xfb]).collect();
        assert_eq!((stops.len(), goes.len()), (1, 1), "{program} {got:02x?}");
        assert!(stops[0] < goes[0], "{program} {got:02x?}");
        let ticks = count(&got, 0xf8);
        assert!((28..=40).contains(&ticks), "{program} {ticks} {got:02x?}");
    }
    // The same by the choices of the Sync page.
    r.control.ports.setup_mut("own").roles.clock_out = true;
    r.tick()?;
    wait(&mut r, 0.3)?;
    r.back_from("own");
    let ways = r.sync.prefs.ports.entry("own".into()).or_default();
    (ways.to.clock, ways.to.transport) = (false, false);
    let (ways, tape) = (r.sync_ways(), r.sync.prefs.tape());
    r.a.clocks_share(ways, tape);
    wait(&mut r, 0.8)?;
    let got = r.back_from("own");
    assert!(!note(&r, 0).1);
    assert_eq!((count(&got, 0xfc), count(&got, 0xfb)), (1, 1), "{got:02x?}");
    Ok(())
}

#[test]
fn a_port_that_leads_is_sent_no_clock() -> Result<()> {
    let mut r = rig(vec![
        made(Kind::MidiClock, 1, "gear", &[]),
        made(Kind::MidiClock, 2, "free", &[]),
        made(Kind::MidiClock, 3, "own", &[]),
    ])?;
    // The program itself either sends a clock or follows one. Devices send
    // theirs on while it follows, but never to the port that leads.
    r.control.ports.setup_mut("gear").roles.clock_in = true;
    assert!(r.a.follow_toggle().is_err());
    r.tick()?;
    assert!(!r.following());
    r.control.ports.setup_mut("own").roles.clock_out = false;
    r.tick()?;
    r.tick()?;
    assert!(r.following());
    let all = r.senders();
    let beat = r.port_beat(&all, "gear");
    assert_eq!((beat.ticks, beat.transport), (By::Leads, By::Leads));
    let (text, silent) = note(&r, 0);
    assert!(silent && text.contains("follows this port"), "{text}");
    assert_eq!(note(&r, 1), ("Sends to Free".into(), false));
    // Gear that leads at 120 BPM, for a while.
    for port in ["gear", "own", "free"] {
        r.back_from(port);
    }
    r.a.live.desk = Some(vec![]);
    let began = Instant::now();
    let mut k = 0;
    while began.elapsed() < Duration::from_millis(2_500) {
        while began.elapsed().as_secs_f64() * 48. >= k as f64 {
            let bytes: &[u8] = if k == 24 { &[0xfa, 0xf8] } else { &[0xf8] };
            r.desk.send("gear", bytes);
            k += 1;
        }
        wait(&mut r, 0.0101)?;
    }
    assert!(r.play.is_some());
    assert!(r.back_from("gear").is_empty());
    // It stops with the gear that leads, and tells the others.
    r.desk.send("gear", &[0xfc]);
    wait(&mut r, 0.2)?;
    assert!(r.play.is_none());
    // Both devices say the same, also where the song had to jump to catch up.
    let (own, free) = (r.back_from("own"), r.back_from("free"));
    for got in [&own, &free] {
        assert!((80..=100).contains(&count(got, 0xf8)), "{own:02x?}\n{free:02x?}");
        assert_eq!(got.last(), Some(&0xfc), "{own:02x?}\n{free:02x?}");
    }
    let words = |x: &[u8]| told(x).into_iter().map(|m| m.1).collect::<Vec<_>>();
    assert_eq!(words(&own), words(&free));
    Ok(())
}

#[test]
fn the_sync_page_shows_clocks_of_devices() -> Result<()> {
    let mut volts = Module::new(Kind::VoltClock);
    volts.id = 7;
    let mut r = rig(vec![
        made(Kind::MidiClock, 1, "gear", &[]),
        made(Kind::MidiClock, 2, "own", &[]),
        made(Kind::MidiSong, 3, "free", &[("Transport", 1.)]),
        made(Kind::MidiSong, 4, "free", &[]),
        volts,
    ])?;
    let rows = r.clock_rows();
    let seen: Vec<_> = rows.iter().map(|x| (x.seat.module, x.silent)).collect();
    // The one without a transport does not send a clock.
    assert_eq!(seen, [(1, false), (2, true), (3, false), (7, true)]);
    assert!(rows[0].words.contains("Gear") && rows[1].words.contains("the program"));
    let (by, device) = r.beat_words("gear");
    assert!(device && by.contains(Kind::MidiClock.name()), "{by}");
    assert_eq!(r.beat_words("own"), ("This page".into(), false));
    let (by, _) = r.beat_words("free");
    assert!(by.starts_with("Nobody • starts: "), "{by}");
    // On the page itself, and from there to the device.
    r.a.open_sync_midi()?;
    r.a.refresh_tools(900.);
    let at = |r: &Rig, name: &str| r.panel.tools.iter().position(|t| t.label.contains(name));
    let k = r.panel.tools.iter().position(|t| t.group == "Clocks of devices");
    let k = k.context("no clocks")?;
    assert!(r.panel.tools[k].value.contains("Gear"));
    assert!(at(&r, "Given by").is_some());
    r.a.sync_device(k + 1)?;
    assert!(r.status.contains("the program sends"), "{}", r.status);
    assert_eq!(r.now.track, 0);
    Ok(())
}
fn midi_out_transport(kind: Kind) -> usize {
    crate::audio::sound::midi_out::transport(kind).unwrap()
}
