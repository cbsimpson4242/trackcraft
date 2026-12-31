// SPDX-License-Identifier: GPL-3.0-or-later
//! What gear at a simulated port is sent by devices in the chains.
use super::{external::*, posts::Post, tests::Rig, *};
use crate::audio::{
    midiout::letters::{rank, Bytes, Letter, Seat, Why},
    sound::{Kind, Module, Patch},
};
use session::rig::Way;

fn made(kind: Kind, id: u16, set: &[(&str, f32)]) -> Module {
    let mut m = Module::new(kind);
    (m.id, m.port) = (id, Some("gear".into()));
    for (name, v) in set {
        let at = kind.specs().iter().position(|s| s.name == *name);
        m.params[at.unwrap_or_else(|| panic!("no {name}"))] = *v;
    }
    m
}
/// One silent track with these devices, and a port that they send to.
fn rig(modules: Vec<Module>) -> Result<Rig> {
    let mut t = session::create("Gear".into(), |w| {
        (0..200_000).try_for_each(|_| Ok(w.write_sample(0f32)?))
    })?;
    t.lane.sound = Patch {
        enabled: true,
        modules,
        ..Default::default()
    };
    let s = Session {
        tracks: vec![t],
        master: 1.,
        ..Session::default()
    };
    let mut a = Studio::from_session(s, "Gear".into());
    a.looping = false;
    let mut r = Rig::new(a, &[("gear", "Gear")])?;
    // The first look finds the port, the second one uses it.
    r.tick()?;
    r.tick()?;
    Ok(r)
}
fn count(all: &[u8], what: &[u8]) -> usize {
    all.windows(what.len()).filter(|w| *w == what).count()
}
fn module(r: &mut Rig, i: usize, f: impl Fn(&mut Module)) -> Result<()> {
    r.a.change(|s, _, _| {
        f(&mut s.tracks[0].lane.sound.modules[i]);
        Ok(())
    })?;
    r.tick()
}

#[test]
fn gear_is_told_everything_in_order_and_only_once() -> Result<()> {
    let mut r = rig(vec![
        made(Kind::MidiControl, 1, &[("Knob 1", 0.5)]),
        made(Kind::MidiProgram, 2, &[("Program", 5.), ("Bank", 1.)]),
        made(Kind::MidiClock, 3, &[]),
        made(Kind::MidiSong, 4, &[("Song", 9.)]),
    ])?;
    assert!(r.control.ports.setups["gear"].roles.instrument);
    // As soon as there is a port, the sound is called up.
    let program = [0xb0, 0, 0, 0xc0, 4];
    assert_eq!(r.back_from("gear"), program);
    r.play()?;
    r.run(30_000)?;
    let got = r.back_from("gear");
    let first = [
        &[0xf3, 8, 0xfa, 0xf8][..],
        &program,
        &[0xb0, 74, 64],
        &[0xf8],
    ]
    .concat();
    assert_eq!(got[..first.len()], first[..], "{got:02x?}");
    assert_eq!(count(&got, &[0xfa]), 1);
    // An edit makes the whole chain again, and the gear hears nothing of that.
    r.a.change(|s, _, _| {
        let mut m = Module::new(Kind::Gain);
        m.id = 9;
        s.tracks[0].lane.sound.modules.push(m);
        Ok(())
    })?;
    r.run(40_000)?;
    let got = r.back_from("gear");
    assert!(
        got.len() > 10 && got.iter().all(|b| *b == 0xf8),
        "{got:02x?}"
    );
    // A knob that is turned is told, and the song goes on.
    module(&mut r, 0, |m| m.params[0] = 1.)?;
    r.run(20_000)?;
    let got = r.back_from("gear");
    assert_eq!(count(&got, &[0xb0, 74, 127]), 1, "{got:02x?}");
    assert_eq!(count(&got, &program), 0);
    // It is stopped with the song.
    r.action(Play)?;
    r.tick()?;
    let got = r.back_from("gear");
    assert_eq!(got.last(), Some(&0xfc), "{got:02x?}");
    // While nothing plays, a change is told at once, and what stays is not.
    module(&mut r, 1, |m| m.params[0] = 7.)?;
    assert_eq!(r.back_from("gear"), [0xb0, 0, 0, 0xc0, 6]);
    module(&mut r, 0, |m| m.params[0] = 0.)?;
    assert_eq!(r.back_from("gear"), [0xb0, 74, 0]);
    Ok(())
}

#[test]
fn what_is_sent_at_a_start_is_the_users_choice() -> Result<()> {
    let mut r = rig(vec![
        made(Kind::MidiControl, 1, &[("Knob 1", 0.5), ("Resend", 0.)]),
        made(
            Kind::MidiProgram,
            2,
            &[("On load", 0.), ("On start", 0.), ("Program", 3.)],
        ),
    ])?;
    assert!(r.back_from("gear").is_empty());
    r.play()?;
    r.run(20_000)?;
    assert!(r.back_from("gear").is_empty());
    r.action(Play)?;
    r.tick()?;
    module(&mut r, 0, |m| m.params[10] = 1.)?;
    for _ in 0..2 {
        r.action(Play)?;
        r.out = r.a.live.desk.as_mut().and_then(Vec::pop);
        r.run(20_000)?;
        r.action(Play)?;
        r.tick()?;
        assert_eq!(r.back_from("gear"), [0xb0, 74, 64]);
    }
    Ok(())
}

#[test]
fn a_device_that_is_switched_off_stops_its_gear() -> Result<()> {
    let mut r = rig(vec![
        made(Kind::MidiClock, 3, &[]),
        made(Kind::MidiSong, 4, &[("Transport", 1.), ("On start", 0.)]),
    ])?;
    r.play()?;
    r.run(30_000)?;
    // The clock has the port, and so it alone starts the gear.
    let got = r.back_from("gear");
    assert_eq!(count(&got, &[0xfa]), 1, "{got:02x?}");
    for i in 0..2 {
        module(&mut r, i, |m| m.off = true)?;
        r.run(15_000)?;
        let got = r.back_from("gear");
        assert_eq!(count(&got, &[0xfc]), 1, "{i} {got:02x?}");
        // Without it the song device goes on.
        assert_eq!(count(&got, &[0xfb]), 1 - i, "{i} {got:02x?}");
    }
    r.run(20_000)?;
    assert!(r.back_from("gear").is_empty());
    Ok(())
}

#[test]
fn a_device_says_what_is_wrong_with_its_port() -> Result<()> {
    let mut r = rig(vec![
        made(Kind::MidiClock, 3, &[]),
        made(Kind::MidiClock, 4, &[]),
    ])?;
    let note = |r: &Rig, i: usize| {
        let m = &r.now.session.tracks[0].lane.sound.modules[i];
        r.sender_note(Owner::Track(0), Way::default(), m).unwrap()
    };
    assert_eq!(note(&r, 0), ("Sends to Gear".into(), false));
    let (text, bad) = note(&r, 1);
    assert!(bad && text.contains("a clock on Gear"), "{text}");
    r.play()?;
    r.run(30_000)?;
    // Two clocks would run at twice the speed.
    let got = r.back_from("gear");
    assert_eq!(count(&got, &[0xfa]), 1);
    assert!((28..34).contains(&count(&got, &[0xf8])), "{got:02x?}");
    r.action(Play)?;
    // The clock of the program comes first.
    r.control.ports.setup_mut("gear").roles.clock_out = true;
    r.tick()?;
    let (text, bad) = note(&r, 0);
    assert!(bad && text.contains("the program sends"), "{text}");
    r.control.ports.setup_mut("gear").roles.clock_out = false;
    module(&mut r, 0, |m| m.port = None)?;
    let (text, bad) = note(&r, 0);
    assert!(!bad && text.contains("To port"), "{text}");
    assert_eq!(note(&r, 1), ("Sends to Gear".into(), false));
    r.desk.unplug("gear");
    let began = Instant::now();
    while !note(&r, 1).1 && began.elapsed() < Duration::from_secs(5) {
        r.control.ports.refresh();
        r.tick()?;
    }
    let (text, bad) = note(&r, 1);
    assert!(bad && text.contains("missing"), "{text}");
    Ok(())
}

/// Notes and messages for one port leave in the order that `rank` states,
/// whichever of them was written first.
#[test]
fn one_order_for_everything_that_is_due_at_once() -> Result<()> {
    use crate::audio::midiout::{Pulse, What};
    let desk = ports::memory::Studio::default();
    desk.plug("gear", "Gear");
    let mut all = Ports::new(Arc::new(desk.clone()));
    all.setup_mut("gear").roles.instrument = true;
    all.refresh();
    all.sync();
    let out = all.out("gear").context("no port")?;
    let post = |module: u16| {
        Post::new(posts::Route {
            seat: Seat {
                owner: Owner::Track(0),
                way: Way::default(),
                module,
            },
            port: "gear".into(),
            rest: vec![],
            serial: 1,
            out: out.clone(),
            latency: 0.,
            may: posts::May {
                ticks: true,
                transport: true,
            },
        })
    };
    let mut line = Line::new(Route {
        track: 0,
        device: 0,
        way: Way::default(),
        output: session::control::Output {
            port: "gear".into(),
            ..Default::default()
        },
        serial: 1,
        out: out.clone(),
        latency: 0.,
    });
    let mut own = [post(1), post(2)];
    let letter = |at, rank, bytes: &[u8], why| Letter {
        at,
        rank,
        bytes: Bytes::of(bytes),
        why,
    };
    let state = |slot| Why::State {
        slot,
        first: true,
        start: true,
        change: true,
    };
    let pulse = |frame, what| Pulse {
        frame,
        track: 0,
        device: 0,
        way: Way::default(),
        what,
    };
    let on = |key| What::On {
        key,
        velocity: 90,
        carried: false,
    };
    line.push(pulse(50, on(40)));
    line.push(pulse(100, What::Off { key: 40 }));
    line.push(pulse(100, on(41)));
    // Written behind the notes of its block, as the controllers of a track are.
    line.push(pulse(60, What::Control { cc: 1, value: 2 }));
    own[1].push(letter(100, rank::CONTROL, &[0xb0, 9, 9], state(0)));
    own[1].push(letter(100, rank::PROGRAM, &[0xc0, 3], state(1)));
    own[0].push(letter(100, rank::CONTROL, &[0xb0, 8, 8], state(0)));
    own[0].push(letter(100, rank::TICK, &[0xf8], Why::Tick { loose: false }));
    own[1].push(letter(
        100,
        rank::BEGIN,
        &[0xfa],
        Why::Begin { first: true },
    ));
    own[1].push(letter(100, rank::SONG, &[0xf3, 1], state(2)));
    own[0].push(letter(101, rank::SONG, &[0xf3, 2], state(1)));
    crate::audio::tests::wait("all of it is out", || out.written());
    desk.take("gear");
    sweep(std::slice::from_mut(&mut line), &mut own, 100.);
    crate::audio::tests::wait("all of it is out", || out.written());
    let got = desk.take("gear");
    let want = [
        &[0x90, 40, 90][..],
        &[0xb0, 1, 2],
        &[0xf3, 1],
        &[0xfa],
        &[0xf8],
        &[0xc0, 3],
        &[0xb0, 8, 8],
        &[0xb0, 9, 9],
    ]
    .concat();
    assert_eq!(got[..want.len()], want[..], "{got:02x?}");
    // The old note ends before the new one begins.
    let rest = &got[want.len()..];
    let off = rest.windows(2).position(|w| w == [0x80, 40]);
    let on = rest.windows(2).position(|w| w == [0x90, 41]);
    assert!(off.is_some() && off < on, "{rest:02x?}");
    Ok(())
}
