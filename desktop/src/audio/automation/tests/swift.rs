// SPDX-License-Identifier: GPL-3.0-or-later
//! Sound devices whose settings follow a sound on every frame, alone and beside
//! hosted plug-ins.
use super::*;
use crate::{
    audio::{
        device_tests::allocations,
        modulation::{self, assign, rush, Home, Kind as Mover, Modulator},
        plugins::{studio_tests::studio, tests::setup},
        pool::Pool,
        sound::{Kind, Module},
    },
    session::hosted,
};

/// A track of tones with one device.
fn song(kind: Kind) -> Result<Session> {
    let tone = |i: u64| (i as f32 * 0.02).sin() * 0.3 + (i as f32 * 0.31).sin() * 0.2;
    let mut t = sound(30_000, |i| [tone(i), tone(i + 40)])?;
    t.lane.volume = 1.;
    t.lane.sound.enabled = true;
    let mut m = Module::new(kind);
    match kind {
        // At rest there is nothing to move about.
        Kind::Emphasis => m.params[2] = 12.,
        Kind::Tilt => m.params[1] = 6.,
        Kind::Offset => m.params[2] = 0.,
        Kind::Clipper => {
            // Something in each band, and over each ceiling.
            m.params[3] = 900.;
            m.params[4..7].fill(-24.);
        }
        // What only raises has to be up to be let down again.
        Kind::Passive => {
            (m.params[2], m.params[3]) = (8., -6.);
            (m.params[5], m.params[8]) = (10., -6.);
        }
        Kind::Mids => (m.params[2], m.params[4], m.params[6]) = (8., -6., 8.),
        _ => {}
    }
    t.lane.sound.insert(None, m)?;
    Ok(Session {
        master: 1.,
        tracks: vec![t],
        ..Session::default()
    })
}
fn swift(s: &Session) -> Vec<Param> {
    let mut all = list(s, TRACK);
    all.retain(|p| rush::reach(Some(&s.tracks[0].lane), p).is_some());
    all.retain(|p| matches!(p, Param::Module { .. }));
    all
}
/// By a sound that nobody hears itself.
fn by_sound(s: &Session, to: &Param, by: f32, f: impl Fn(u64) -> f32) -> Result<Session> {
    let mut s = s.clone();
    let mut t = sound(30_000, |i| [f(i); 2])?;
    t.lane.routing.output = routing::Output::Off;
    s.tracks.push(t);
    let mut m = Modulator::new(Mover::Signal, Home::Track).with(&[("Listen to", 1.)]);
    m.key = match routing::track_key(&mut s, 1)? {
        routing::Key::Track(id) => id,
        _ => 0,
    };
    by_mover(&s, m, to, by)
}
fn by_mover(s: &Session, m: Modulator, to: &Param, by: f32) -> Result<Session> {
    let mut s = s.clone();
    let id = modulation::all_mut(&mut s, TRACK).unwrap().add(m)?;
    assign(&mut s, TRACK, id, 0, to, by)?;
    Ok(s)
}
/// Nothing on the frames that ticks look at, and a lot in between.
fn between(i: u64) -> f32 {
    [0.9, -0.9, 0.9, 0.][i as usize % 4]
}

fn compare(s: &Session, name: &str) -> Result<()> {
    for to in swift(s) {
        let dry = render(s)?;
        let fast = render(&by_sound(s, &to, -0.3, |_| 0.5)?)?;
        let knob = Modulator::new(Mover::Macro, Home::Track).with(&[("Value", 0.5)]);
        let slow = render(&by_mover(s, knob, &to, -0.3)?)?;
        // The sound comes in a block late, filters ring a while, and devices
        // with a latency still play when it has come to its end.
        let part = 12_000 * 2..26_000 * 2;
        let far = apart(&slow[part.clone()], &dry[part.clone()]);
        if matches!(s.tracks[0].lane.sound.modules[0].kind, Kind::PitchFollower) {
            // Its own wave may be anywhere in its turn.
            assert!(far > 1e-3, "{name} {to:?} does nothing");
        } else {
            let off = apart(&fast[part.clone()], &slow[part.clone()]);
            assert!(far > 1e-3, "{name} {to:?} does nothing");
            assert!(off < 0.02 * far + 1e-5, "{name} {to:?}: {off} of {far}");
        }
        let quick = render(&by_sound(s, &to, -0.3, between)?)?;
        assert!(quick.iter().all(|x| x.is_finite()));
        let far = apart(&quick[part.clone()], &dry[part.clone()]);
        assert!(far > 1e-4, "{name} {to:?} misses frames: {far}");
    }
    Ok(())
}
fn kinds() -> Vec<Kind> {
    // Nobody hears a voltage. `io::tests` looks at it where it comes out.
    let all = Kind::ALL
        .into_iter()
        .filter(|k| !crate::audio::io::volts::sends(*k));
    all.filter(|k| rush::sounds(*k).next().is_some()).collect()
}

#[test]
fn settings_of_devices_follow_single_frames() -> Result<()> {
    let mut count = 0;
    for kind in kinds() {
        let s = song(kind)?;
        let all = swift(&s);
        assert_eq!(all.len(), rush::sounds(kind).count(), "{kind:?}");
        count += all.len();
        compare(&s, kind.name())?;
    }
    assert!(count >= 20, "{count}");
    Ok(())
}

#[test]
fn single_frames_reach_devices_beside_hosted_plug_ins() -> Result<()> {
    let _dir = setup();
    for kind in [Kind::Ladder, Kind::Emphasis, Kind::Isolator] {
        for before in [true, false] {
            let mut s = song(kind)?;
            hosted::insert(&mut s, TRACK, studio("late"), Some(0))?;
            if before {
                s.tracks[0].lane.sound.modules.rotate_right(1);
            }
            let m = &s.tracks[0].lane.sound.modules;
            assert_eq!(m[0].kind == Kind::Plugin, before);
            s.settle_plugins();
            compare(&s, &format!("{kind:?}, {before}"))?;
        }
    }
    Ok(())
}

#[test]
fn single_frames_are_the_same_in_blocks_of_any_length_and_take_nothing() -> Result<()> {
    let mut s = song(Kind::Ladder)?;
    for kind in [Kind::FilterPair, Kind::Isolator] {
        s.tracks[0].lane.sound.insert(Some(0), Module::new(kind))?;
    }
    let mut busy = s.clone();
    for (i, to) in swift(&s).into_iter().enumerate().take(6) {
        busy = by_sound(&busy, &to, 0.2, |n| (n as f32 * (0.1 + i as f32)).sin())?;
        let on = busy.tracks[0].lane.modulation.list.len();
        assert_eq!(on, i + 1);
    }
    let play = |s: &Session| -> Result<Vec<f32>> {
        let mut g = Graph::new(s, 0, false)?;
        g.pool = Pool::offline(1);
        let mut buf = [[0.; 2]; BLOCK];
        let mut out = Vec::with_capacity(80_000);
        for round in 0.. {
            let mut n = 0;
            let took = allocations(|| n = g.block(&mut buf).unwrap_or(0));
            assert!(round < 8 || took == 0, "{took} in block {round}");
            if n == 0 || out.len() > 50_000 {
                break;
            }
            out.extend(buf[..n].iter().flatten());
        }
        Ok(out)
    };
    let want = play(&busy)?;
    // Sections of the same tempo cut the blocks anywhere.
    let place = |i: u64| 700 + i * 997 + i * i % 13;
    busy.markers = (0..20)
        .map(|i| session::Marker {
            frame: place(i),
            bpm: 120.into(),
            meter: 4,
        })
        .collect();
    let odd = play(&busy)?;
    assert!(want.len() > 40_000);
    let some = want.len().min(odd.len());
    let far = apart(&want[..some], &odd[..some]);
    assert!(far < 1e-6, "{far}");
    Ok(())
}
