// SPDX-License-Identifier: GPL-3.0-or-later
//! Notes and sound that one track takes from another.
use super::super::{
    performance::Command,
    plugins::Tap,
    pool::Pool,
    routing::{Key, Output, Send},
    sound::{self, Module},
    tests::render,
    Graph, BLOCK,
};
use super::*;
use session::{
    notefx::{self, Device, Kind},
    Lane, Voice,
};
use std::sync::mpsc;

const STEP: u32 = session::BAR / 16;
const SOME: &[u8] = &[48, 55, 60, 64, 36, 72, 50, 47];

fn track(list: &[u8], voice: Voice, id: u16) -> Result<session::Track> {
    let mut q = session::Sequence::new(120, 1);
    let all = list.iter().enumerate();
    q.notes = all
        .map(|(i, k)| session::Note {
            tick: i as u32 * STEP,
            key: *k,
            len: STEP / 2,
            velocity: 60 + i as u8 * 8,
            expression: Default::default(),
            ops: Default::default(),
        })
        .collect();
    let mut t = session::sequence_track(format!("Track {id}"), q, voice, 0, &[])?;
    t.lane.volume = 1.;
    t.lane.routing.id = id;
    Ok(t)
}
fn effects(t: &mut session::Track) -> &mut notefx::Chain {
    &mut t.lane.sequence.as_mut().unwrap().fx
}
fn receiver(from: u16, written: bool) -> Device {
    let mut d = Device::new(Kind::Receiver);
    d.put(0, from as i16);
    d.put(1, i16::from(written));
    d
}
/// One track that says nothing, and one that plays its notes.
fn pair(written: bool) -> Result<Session> {
    let mut a = track(SOME, Voice::Sine, 1)?;
    effects(&mut a).0.push(Device::new(Kind::Chord));
    a.lane.mute = true;
    let mut b = track(&[], Voice::Saw, 2)?;
    effects(&mut b).0.push(receiver(1, written));
    Ok(Session {
        tracks: vec![a, b],
        master: 1.,
        ..Session::default()
    })
}
/// The first track by itself, with the sound of the second.
fn direct(s: &Session, written: bool) -> Session {
    let mut s = s.clone();
    s.tracks.truncate(1);
    let l = &mut s.tracks[0].lane;
    (l.mute, l.voice) = (false, Voice::Saw);
    let fx = effects(&mut s.tracks[0]);
    if written {
        // Something that keeps the engine playing.
        fx.0[0] = Device::new(Kind::Velocity);
    }
    s
}
fn mix(s: &Session, frames: usize) -> Result<Vec<f32>> {
    run(&mut Graph::new(s, 0, false)?, frames)
}
fn run(g: &mut Graph, frames: usize) -> Result<Vec<f32>> {
    let (mut all, mut out) = (vec![], [[0.; 2]; BLOCK]);
    while all.len() < frames * 2 {
        let n = g.block(&mut out)?;
        all.extend_from_slice(out[..n].as_flattened());
        if n < BLOCK {
            break;
        }
    }
    Ok(all)
}
fn close(a: &[f32], b: &[f32], room: f32) {
    let far = a.iter().zip(b).position(|(x, y)| (x - y).abs() > room);
    assert_eq!(far.map(|i| (i, a[i], b[i])), None);
    assert!(a.len().min(b.len()) > 40_000);
}
fn loud(x: &[f32]) -> f32 {
    x.iter().fold(0., |a, x| x.abs().max(a))
}

#[test]
fn a_receiver_plays_the_notes_of_another_track() -> Result<()> {
    for written in [false, true] {
        let s = pair(written)?;
        let want = mix(&direct(&s, written), 60_000)?;
        assert!(loud(&want) > 0.05);
        close(&want, &mix(&s, 60_000)?, 1e-6);
        // The same in a layer of a container.
        let mut c = s.clone();
        let fx = std::mem::take(effects(&mut c.tracks[1]));
        let mut r = session::rig::Rig::new(session::rig::Kind::Layers);
        r.cells.clear();
        let mut cell = Lane {
            voice: Voice::Saw,
            ..Lane::cell("In".into())
        };
        cell.sequence.as_mut().unwrap().fx = fx;
        r.add(cell);
        c.tracks[1].lane.rig = Some(Box::new(r));
        close(&want, &mix(&c, 60_000)?, 1e-6);
    }
    // Neither is anything left where the other track is gone.
    let mut s = pair(false)?;
    s.tracks.remove(0);
    assert_eq!(loud(&mix(&s, 60_000)?), 0.);
    Ok(())
}
#[test]
fn a_receiver_mixes_the_notes_with_its_own() -> Result<()> {
    let mut s = pair(true)?;
    let mut own = track(&[40, 1, 43, 1, 45], Voice::Saw, 2)?;
    own.lane
        .sequence
        .as_mut()
        .unwrap()
        .notes
        .retain(|n| n.key > 1);
    effects(&mut own).0.push(receiver(1, true));
    let other = mix(&direct(&s, true), 60_000)?;
    let mut alone = own.clone();
    effects(&mut alone).0[0] = Device::new(Kind::Velocity);
    s.tracks[1] = own;
    let first = s.tracks[0].clone();
    let mut a = s.clone();
    a.tracks = vec![first, alone];
    let mine = mix(&a, 60_000)?;
    let both: Vec<_> = other.iter().zip(&mine).map(|(a, b)| a + b).collect();
    close(&both, &mix(&s, 60_000)?, 1e-5);
    // Leave them out, and there is only the other track.
    effects(&mut s.tracks[1]).0[0].put(3, 1);
    close(&other, &mix(&s, 60_000)?, 1e-6);
    // At no velocity there is nothing of that.
    effects(&mut s.tracks[1]).0[0].put(2, 0);
    assert_eq!(loud(&mix(&s, 60_000)?), 0.);
    Ok(())
}
#[test]
fn what_is_launched_on_the_other_track_is_received() -> Result<()> {
    let slots = |s: &mut Session| {
        for t in &mut s.tracks {
            if t.lane.routing.id == 1 {
                let c = t.lane.clips[0].clone();
                let part = session::Clip {
                    offset: 12_000,
                    len: 24_000,
                    ..c
                };
                t.lane.slots = Some(vec![Some(part)]);
            }
        }
        s.set_launch_quantum(session::launcher::Quantum::Quarter);
    };
    let play = |mut s: Session| -> Result<Vec<f32>> {
        slots(&mut s);
        let (tx, _rx) = mpsc::channel();
        let mut g = Graph::new(&s, 0, false)?;
        let mut all = run(&mut g, 5_120)?;
        g.command(Command::Press(0, 0), &tx);
        all.extend(run(&mut g, 50_000)?);
        g.command(Command::Return(None), &tx);
        all.extend(run(&mut g, 20_000)?);
        Ok(all)
    };
    let s = pair(false)?;
    let want = play(direct(&s, false))?;
    let plain = mix(&direct(&s, false), 50_000)?;
    assert!(loud(&want[60_000..90_000]) > 0.05);
    assert!(want[50_000..80_000] != plain[50_000..80_000]);
    close(&want, &play(s)?, 1e-6);
    Ok(())
}
#[test]
fn received_notes_are_the_same_on_any_number_of_threads() -> Result<()> {
    let mut s = pair(false)?;
    // A chain of three, whose last comes first in the project.
    let mut c = track(&[70, 72], Voice::Square, 3)?;
    effects(&mut c).0.push(receiver(2, false));
    effects(&mut c).0.push(Device::new(Kind::Arpeggiator));
    s.tracks[1]
        .lane
        .sequence
        .as_mut()
        .unwrap()
        .fx
        .0
        .push(Device::new(Kind::Echo));
    s.tracks.insert(0, c);
    s.tracks[1].lane.mute = false;
    let by = |threads: usize| -> Result<Vec<f32>> {
        let mut g = Graph::new(&s, 0, false)?;
        g.pool = Pool::offline(threads);
        run(&mut g, 60_000)
    };
    let one = by(1)?;
    for threads in [2, 3, 4, 8] {
        assert!(one == by(threads)?, "{threads}");
    }
    let file: Vec<f32> = render(&s)?;
    let n = one.len().min(file.len());
    assert!(n > 80_000 && one[..n] == file[..n]);
    Ok(())
}
#[test]
fn tracks_do_not_play_each_others_notes_in_a_circle() -> Result<()> {
    let refused = |s: &Session| match Graph::new(s, 0, false) {
        Ok(_) => false,
        Err(e) => {
            assert!(format!("{e:#}").contains(notefx::LOOP), "{e:#}");
            true
        }
    };
    let mut s = pair(false)?;
    assert!(!refused(&s));
    effects(&mut s.tracks[0]).0.push(receiver(2, false));
    assert!(refused(&s));
    // As they are written, both may have those of the other.
    for t in &mut s.tracks {
        effects(t).each_mut(&mut |d| {
            if d.kind == Kind::Receiver {
                d.put(1, 1);
            }
        });
    }
    assert!(!refused(&s));
    // Switched off, one asks for nothing. Its own notes are no use, either.
    let mut s = pair(false)?;
    let mut own = receiver(2, false);
    effects(&mut s.tracks[1]).0.push(own.clone());
    assert!(refused(&s));
    own.on = false;
    effects(&mut s.tracks[1]).0[1] = own;
    assert!(!refused(&s));
    Ok(())
}
#[test]
fn nothing_is_allocated_while_notes_are_received() -> Result<()> {
    let s = pair(false)?;
    let mut g = Graph::new(&s, 0, false)?;
    let mut out = [[0.; 2]; BLOCK];
    g.block(&mut out)?;
    let mut quiet = 0;
    for _ in 0..200 {
        let count = |g: &Graph| {
            let guest = &g.sources[1].guests[0].source;
            guest.notes.as_ref().and_then(|n| n.passes())
        };
        let before = count(&g);
        let taken = super::super::device_tests::allocations(|| {
            g.block(&mut out).unwrap();
        });
        if before == count(&g) {
            assert_eq!(taken, 0);
            quiet += 1;
        }
    }
    assert!(quiet > 150);
    Ok(())
}

/// A device that takes the sound of another track.
fn ear(key: Key, pre: bool, first: bool, mix: f32) -> Module {
    let mut m = Module::new(sound::Kind::Receiver);
    m.tap = Some(Tap { key, pre, first });
    m.params[1] = mix;
    m
}
fn add(l: &mut Lane, m: Module) -> Result<()> {
    l.sound.enabled = true;
    l.sound.insert(None, m).map(|_| ())
}
/// One track that goes nowhere, and one that takes its sound.
fn taken(m: Module) -> Result<Session> {
    let mut a = track(SOME, Voice::Saw, 1)?;
    (a.lane.volume, a.lane.pan) = (0.7, 0.4);
    let mut late = Module::new(sound::Kind::PitchPlus);
    let at = late.kind.specs().iter().position(|s| s.name == "Pitch");
    late.params[at.unwrap()] = 0.;
    add(&mut a.lane, late)?;
    add(&mut a.lane, Module::new(sound::Kind::Lowpass))?;
    a.lane.routing.output = Output::Off;
    let mut b = track(&[], Voice::Sine, 2)?;
    add(&mut b.lane, m)?;
    Ok(Session {
        tracks: vec![a, b],
        master: 1.,
        ..Session::default()
    })
}
#[test]
fn an_audio_receiver_has_what_a_send_would_bring() -> Result<()> {
    for (pre, first) in [(false, false), (true, false), (false, true)] {
        let s = taken(ear(Key::Track(1), pre, first, 1.))?;
        let mut plain = s.clone();
        plain.tracks.truncate(1);
        let l = &mut plain.tracks[0].lane;
        l.routing.output = Output::Master;
        if pre || first {
            (l.volume, l.pan) = (1., 0.);
        }
        if first {
            l.sound = Default::default();
        }
        let want = mix(&plain, 60_000)?;
        assert!(loud(&want) > 0.05);
        let got = mix(&s, 60_000)?;
        close(&want, &got, 1e-6);
        if !first {
            // The same as a send into a bus.
            let mut send = s.clone();
            send.tracks.truncate(1);
            let bus = send.routing.add("Bus")?;
            send.tracks[0].lane.routing.sends.push(Send {
                bus,
                level: 1.,
                pre,
            });
            close(&got, &mix(&send, 60_000)?, 1e-6);
            // And on a bus.
            let mut on = send.clone();
            on.tracks[0].lane.routing.sends.clear();
            let b = &mut on.routing.buses[0].effects;
            b.enabled = true;
            b.insert(None, ear(Key::Track(1), pre, first, 1.))?;
            close(&got, &mix(&on, 60_000)?, 1e-6);
        }
    }
    Ok(())
}
#[test]
fn an_audio_receiver_mixes_with_what_comes_in() -> Result<()> {
    let mut s = taken(ear(Key::Track(1), false, false, 0.5))?;
    let own = track(&[50, 53], Voice::Square, 2)?;
    s.tracks[1].lane.sequence = own.lane.sequence.clone();
    s.tracks[1].lane.voice = Voice::Square;
    live(&mut s.tracks[1])?;
    let part = |i: usize, s: &Session| -> Result<Vec<f32>> {
        let mut s = s.clone();
        s.tracks = vec![s.tracks[i].clone()];
        let l = &mut s.tracks[0].lane;
        l.routing.output = Output::Master;
        l.sound.modules.retain(|m| m.kind != sound::Kind::Receiver);
        mix(&s, 60_000)
    };
    let (a, b) = (part(0, &s)?, part(1, &s)?);
    let sum =
        |x: f32, y: f32| -> Vec<f32> { a.iter().zip(&b).map(|(a, b)| a * x + b * y).collect() };
    close(&sum(1., 1.), &mix(&s, 60_000)?, 2e-6);
    let set = |s: &mut Session, k: usize, v: f32| s.tracks[1].lane.sound.modules[0].params[k] = v;
    set(&mut s, 1, 0.75);
    close(&sum(1., 0.5), &mix(&s, 60_000)?, 2e-6);
    set(&mut s, 0, -60.);
    set(&mut s, 1, 0.5);
    close(&sum(0., 1.), &mix(&s, 60_000)?, 2e-6);
    // In a chain inside of a layer it is the same.
    set(&mut s, 0, 0.);
    let want = mix(&s, 60_000)?;
    let mut r = session::rig::Rig::new(session::rig::Kind::Layers);
    r.cells.clear();
    let mut cell = Lane {
        voice: Voice::Square,
        ..Lane::cell("In".into())
    };
    let mut group = Module::new(sound::Kind::Chain);
    group.chains[0] = std::mem::take(&mut s.tracks[1].lane.sound.modules);
    add(&mut cell, group)?;
    r.add(cell);
    s.tracks[1].lane.rig = Some(Box::new(r));
    close(&want, &mix(&s, 60_000)?, 2e-6);
    Ok(())
}
/// Have the mix play the notes instead of stored audio.
fn live(t: &mut session::Track) -> Result<()> {
    effects(t).0.push(Device::new(Kind::Velocity));
    Ok(())
}
#[test]
fn audio_receivers_are_the_same_on_any_number_of_threads() -> Result<()> {
    let mut s = taken(ear(Key::Track(1), false, true, 0.5))?;
    let bus = s.routing.add("Bus")?;
    s.tracks[1].lane.routing.output = Output::Bus(bus);
    let b = &mut s.routing.buses[0].effects;
    b.enabled = true;
    b.insert(None, ear(Key::Track(3), true, false, 0.6))?;
    let mut c = track(&[70, 30, 40], Voice::Square, 3)?;
    add(&mut c.lane, ear(Key::Track(2), false, false, 0.5))?;
    s.tracks.insert(0, c);
    let by = |threads: usize| -> Result<Vec<f32>> {
        let mut g = Graph::new(&s, 0, false)?;
        g.pool = Pool::offline(threads);
        run(&mut g, 60_000)
    };
    let one = by(1)?;
    assert!(loud(&one) > 0.05);
    for threads in [2, 3, 4, 8] {
        assert!(one == by(threads)?, "{threads}");
    }
    let file: Vec<f32> = render(&s)?;
    let n = one.len().min(file.len());
    assert!(n > 80_000 && one[..n] == file[..n]);
    Ok(())
}
#[test]
fn audio_receivers_do_not_hear_themselves() -> Result<()> {
    let refused = |s: &Session| match Graph::new(s, 0, false) {
        Ok(_) => false,
        Err(e) => {
            assert!(format!("{e:#}").contains("feed back into itself"), "{e:#}");
            true
        }
    };
    let mut s = taken(ear(Key::Track(1), false, false, 1.))?;
    assert!(!refused(&s));
    let back = ear(Key::Track(2), false, false, 1.);
    let mut group = Module::new(sound::Kind::Layers);
    group.chains[0] = vec![Module::layer(vec![back])];
    add(&mut s.tracks[0].lane, group)?;
    assert!(refused(&s));
    assert!(crate::audio::routing::check(&s).is_err());
    let own = taken(ear(Key::Track(2), false, true, 1.))?;
    assert!(refused(&own));
    // A track that is gone brings nothing, and a bus that is removed is
    // forgotten.
    let gone = taken(ear(Key::Track(9), false, false, 1.))?;
    assert_eq!(loud(&mix(&gone, 60_000)?), 0.);
    let mut s = taken(Module::new(sound::Kind::Receiver))?;
    let bus = s.routing.add("Bus")?;
    s.tracks[1].lane.sound.modules[0].tap = Some(Tap {
        key: Key::Bus(bus),
        pre: true,
        first: false,
    });
    crate::audio::routing::remove_bus(&mut s, bus)?;
    assert_eq!(s.tracks[1].lane.sound.modules[0].tap, None);
    Ok(())
}
