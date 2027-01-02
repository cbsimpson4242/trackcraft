// SPDX-License-Identifier: GPL-3.0-or-later
//! Plug-ins, receivers and keys in the key of dynamics, in a whole mix. The same
//! for loops is in `round_tests.rs` and `room_tests.rs`.
use super::{
    latency_tests::bend,
    live_tests::{hear, left},
    round_tests::{late, sound},
    studio_tests::song,
    tests::setup,
    *,
};
use crate::{
    audio::{
        graph_tests::assert_same,
        routing::{self, Key, Output as Way},
        sound::{Kind, Module},
        tests::render,
        Graph, Playback, RATE,
    },
    session::Session,
};

const KEYED: [Kind; 6] = [
    Kind::Compressor,
    Kind::CompPlus,
    Kind::UpDown,
    Kind::Expander,
    Kind::DeEsser,
    Kind::Gate,
];
fn set(m: &mut Module, name: &str, v: f32) {
    let at = m.kind.specs().iter().position(|s| s.name == name);
    m.params[at.unwrap()] = v;
}
/// One that has something to do at any level.
fn holding(kind: Kind, inside: Vec<Module>, line_up: bool) -> Module {
    let mut m = Module::new(kind);
    for (name, v) in [("Threshold", -30.), ("Down thresh", -40.), ("Up thresh", -20.)] {
        if m.kind.specs().iter().any(|s| s.name == name) {
            set(&mut m, name, v);
        }
    }
    set(&mut m, "Line up", f32::from(line_up));
    let at = kind.slots().iter().position(|s| *s == "Key").unwrap();
    m.chains.resize(kind.slots().len(), vec![]);
    m.chains[at] = inside;
    m
}

/// A plug-in that only takes time, lined up, leaves everything as it is to the
/// bit, and the mix makes up for its time. Otherwise the sound stays where it is
/// and only its gain comes later.
#[test]
fn a_late_plugin_in_the_key_keeps_the_sound_in_step() -> Result<()> {
    let _dir = setup();
    for kind in KEYED {
        // An expander begins open and closes until something comes.
        let mut s = song(1, 30_000)?;
        s.tracks[0].lane.clips[0].start = 48_000;
        let mut play = |inside: Vec<Module>, line_up: bool| -> Result<(Vec<f32>, usize)> {
            s.tracks[0].lane.sound = sound(vec![holding(kind, inside, line_up)]);
            s.settle_plugins();
            let needs = s.tracks[0].lane.sound.latency_at(s.rate);
            Ok((render(&s)?, needs))
        };
        let (plain, none) = play(vec![], false)?;
        assert!(plain.iter().any(|x| x.abs() > 0.01));
        for frames in [0., 100., 800.] {
            let (y, more) = play(vec![late(frames)], true)?;
            // As everywhere, in whole control ticks.
            assert_eq!(more, none + (frames as usize).next_multiple_of(16), "{kind:?}");
            let first = y.iter().zip(&plain).position(|(a, b)| a != b);
            assert_eq!(first, None, "{kind:?} {frames}");
            let (y, more) = play(vec![late(frames)], false)?;
            assert_eq!(more, none, "{kind:?}");
            assert_eq!(y == plain, frames == 0., "{kind:?} {frames}");
        }
    }
    Ok(())
}

/// What listens to other tracks in there, hosted or not, on tracks and a bus, and
/// strips that go by what comes out of it.
fn full() -> Result<Session> {
    let mut s = song(5, 40_000)?;
    let one = routing::track_key(&mut s, 1)?;
    let bus = s.routing.add("Keyed")?;
    let mut receiver = Module::new(Kind::Receiver);
    receiver.tap = Tap::at(one);
    let outside = |mut m: Module| {
        let (at, on) = m.kind.key_setting().unwrap();
        m.params[at] = on;
        m.tap = Tap::at(one);
        m
    };
    let filter = || Module::new(Kind::Highpass);
    s.tracks[0].lane.sound = sound(vec![
        holding(Kind::CompPlus, vec![receiver, late(100.)], false),
        outside(holding(Kind::UpDown, vec![filter()], true)),
        holding(Kind::Gate, vec![filter(), late(20.)], true),
    ]);
    let inner = outside(holding(Kind::Expander, vec![late(30.), filter()], true));
    s.tracks[2].lane.sound = sound(vec![
        holding(Kind::Compressor, vec![inner], false),
        holding(Kind::ChannelKey, vec![filter(), late(300.)], true),
        Module::new(Kind::TruePeak),
    ]);
    let d = &mut s.tracks[2].lane.routing.dynamics;
    (d.key, d.threshold_db) = (one, -40.);
    s.tracks[3].lane.routing.output = Way::Bus(bus);
    s.tracks[4].lane.routing.output = Way::Bus(bus);
    let b = s.routing.buses.iter_mut().find(|b| b.id == bus).unwrap();
    b.effects = sound(vec![
        holding(Kind::ChannelKey, vec![late(50.), filter()], false),
        outside(holding(Kind::UpDown, vec![late(20.)], false)),
    ]);
    (b.dynamics.key, b.dynamics.threshold_db) = (one, -40.);
    s.settle_plugins();
    Ok(s)
}
#[test]
fn keys_with_devices_sound_the_same_on_any_number_of_threads() -> Result<()> {
    let _dir = setup();
    let s = full()?;
    for seed in 0..2 {
        assert!(assert_same(&s, seed, 40_000, 1)?);
    }
    // What plays is what an export writes.
    let still = left(&render(&s)?);
    let (_play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
    let live = hear(&mut out, 70);
    let still: Vec<_> = still.into_iter().map(|x| x.clamp(-1., 1.)).collect();
    let n = live.len().min(still.len());
    assert!(live[..n] == still[..n]);
    Ok(())
}

/// A source of something in a key is waited for like any other, and one that
/// hears this track in turn is refused.
#[test]
fn sources_in_a_key_follow_the_rules_for_rings() -> Result<()> {
    let _dir = setup();
    let mut s = full()?;
    routing::check(&s)?;
    let own = routing::track_key(&mut s, 0)?;
    let inside = |s: &mut Session, key: Key| {
        s.tracks[0].lane.sound.modules[0].chains[0][0].tap = Tap::at(key);
    };
    inside(&mut s, own);
    let e = routing::check(&s).unwrap_err().to_string();
    assert!(e.contains("feed back into itself"), "{e}");
    assert!(Graph::new(&s, 0, false).is_err());
    // By way of another track: that one goes by the first.
    let mut s = full()?;
    let three = routing::track_key(&mut s, 3)?;
    s.tracks[3].lane.routing.dynamics.key = routing::track_key(&mut s, 0)?;
    routing::check(&s)?;
    inside(&mut s, three);
    assert!(routing::check(&s).is_err());
    Ok(())
}

/// The mix is made again while the song plays. What has not changed goes on to
/// the bit, and where a key gets devices, others or none, nothing clicks.
#[test]
fn dynamics_go_on_in_a_new_graph() -> Result<()> {
    let _dir = setup();
    let filter = |hz: f32| {
        let mut m = Module::new(Kind::Highpass);
        set(&mut m, "Cutoff", hz);
        m
    };
    let play = |a: &Session, b: Option<&Session>| -> Result<Vec<f32>> {
        let (play, mut out) = Playback::simulated(a, 0, false, RATE)?;
        let mut all = hear(&mut out, 20);
        if let Some(b) = b {
            assert!(play.replace_graph(b, false)?);
            out.settle();
        }
        all.extend(hear(&mut out, 20));
        Ok(all)
    };
    // An edit keeps the files of a song, and another file would be faded to.
    let song = song(3, 60_000)?;
    for kind in KEYED.into_iter().chain([Kind::ChannelKey]) {
        let with = |inside: Vec<Module>, more: bool| -> Result<Session> {
            let mut s = song.clone();
            let key = routing::track_key(&mut s, 1)?;
            s.tracks[1].lane.routing.output = Way::Off;
            s.tracks[2].lane.routing.output = Way::Off;
            s.tracks[0].lane.sound = sound(vec![holding(kind, inside, false)]);
            if kind == Kind::ChannelKey {
                let d = &mut s.tracks[0].lane.routing.dynamics;
                (d.key, d.threshold_db) = (key, -40.);
            }
            // Something changes on a track that no key comes from.
            if more {
                s.tracks[2].lane.sound = sound(vec![Module::new(Kind::Gain)]);
            }
            s.settle_plugins();
            Ok(s)
        };
        for (what, inside) in [
            ("nothing", vec![]),
            ("a filter", vec![filter(200.)]),
            ("a plug-in", vec![filter(200.), late(100.)]),
        ] {
            let (a, b) = (with(inside.clone(), false)?, with(inside, true)?);
            let (want, got) = (play(&a, None)?, play(&a, Some(&b))?);
            let first = want.iter().zip(&got).position(|(a, b)| a != b);
            assert_eq!(first, None, "{kind:?} with {what}");
        }
        for (what, before, after) in [
            ("its first", vec![], vec![filter(2000.)]),
            ("a plug-in", vec![filter(200.)], vec![filter(200.), late(500.)]),
            ("none", vec![filter(2000.)], vec![]),
        ] {
            let (a, b) = (with(before, false)?, with(after, false)?);
            let (old, new) = (play(&a, None)?, play(&b, None)?);
            let got = play(&a, Some(&b))?;
            let here = 18 * 512..26 * 512;
            let sharp = bend(&got[here.clone()]).0;
            let usual = bend(&old[here.clone()]).0.max(bend(&new[here]).0);
            assert!(sharp <= usual * 1.2, "{kind:?} gets {what}: {sharp} {usual}");
        }
    }
    Ok(())
}
