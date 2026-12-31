// SPDX-License-Identifier: GPL-3.0-or-later
//! Devices with a key input of their own, through whole sessions.
use super::*;
use crate::audio::{plugins::Tap as Ear, pool::Pool};

/// A compressor that takes its key from `ear`, with a fall that tells which.
fn press_by(ear: Option<Ear>, threshold: f32) -> Module {
    let mut m = press().modules[0].clone();
    let at = m.kind.specs().iter().position(|s| s.name == "Threshold");
    m.params[at.unwrap()] = threshold;
    m.tap = ear;
    m
}
fn from(key: Key) -> Option<Ear> {
    Some(Ear {
        key,
        pre: false,
        first: false,
    })
}
/// A steady tone and two bursts at different times, that are not in the mix.
fn two() -> Result<Session> {
    let burst = |from: usize| move |n: usize| f32::from((from..from + 1_500).contains(&n)) * 0.9;
    let mut s = session(&[&|_| 0.5, &burst(1_000), &burst(5_000)])?;
    for i in [1, 2] {
        assert_eq!(track_key(&mut s, i)?, Key::Track(i as u16));
        s.tracks[i].lane.routing.output = Output::Off;
    }
    Ok(s)
}
fn put(p: &mut Patch, m: Module) {
    p.enabled = true;
    p.insert(Some(p.len()), m).unwrap();
}
/// How far down the first track is at these frames, in decibels.
fn down(out: &[[f32; 2]], at: usize) -> f32 {
    20. * (out[at][0] / 0.5).abs().max(1e-6).xlog10()
}
fn falls(out: &[[f32; 2]], first: f32, second: f32) {
    let near = |at: usize, want: f32| {
        let got = down(out, at);
        assert!((got - want).abs() < 0.6, "{at}: {got} instead of {want}");
    };
    near(990, 0.);
    near(2_450, first);
    near(4_900, 0.);
    near(6_450, second);
    near(8_900, 0.);
}
/// What a key of 0.9 leaves with a ratio of 50, in decibels.
fn fall(threshold: f32) -> f32 {
    (threshold + 0.915) * (1. - 1. / 50.)
}

#[test]
fn two_compressors_on_one_track_each_duck_by_a_key_of_their_own() -> Result<()> {
    let mut s = two()?;
    let sound = &mut s.tracks[0].lane.sound;
    put(sound, press_by(from(Key::Track(1)), -20.));
    put(sound, press_by(from(Key::Track(2)), -40.));
    falls(&render(&s)?, fall(-20.), fall(-40.));
    // The key of the channel is for those that have none, and moves nobody else.
    s.tracks[0].lane.sound.modules[0].tap = None;
    falls(&render(&s)?, 0., fall(-40.));
    s.tracks[0].lane.routing.dynamics = Dynamics {
        key: Key::Track(1),
        range_db: 0.,
        ..Dynamics::default()
    };
    falls(&render(&s)?, fall(-20.), fall(-40.));
    // The other way round, by the order of the tracks as well.
    s.tracks[0].lane.sound.modules[0].tap = from(Key::Track(2));
    s.tracks[0].lane.sound.modules[1].tap = None;
    falls(&render(&s)?, fall(-40.), fall(-20.));
    s.tracks.swap(0, 2);
    falls(&render(&s)?, fall(-40.), fall(-20.));
    Ok(())
}
#[test]
fn a_key_of_its_own_is_heard_in_chains_and_on_buses() -> Result<()> {
    let mut s = two()?;
    let mut group = Module::new(Kind::Layers);
    let one = press_by(from(Key::Track(1)), -20.);
    let two = press_by(from(Key::Track(2)), -40.);
    group.chains[0] = vec![Module::layer(vec![one.clone(), two.clone()])];
    put(&mut s.tracks[0].lane.sound, group);
    falls(&render(&s)?, fall(-20.), fall(-40.));
    let bus = s.routing.add("Bus")?;
    s.tracks[0].lane.routing.output = Output::Bus(bus);
    s.tracks[0].lane.sound = Patch::default();
    put(&mut s.routing.buses[0].effects, one);
    put(&mut s.routing.buses[0].effects, two);
    falls(&render(&s)?, fall(-20.), fall(-40.));
    // The key is a bus that is on the way of one of them.
    let way = s.routing.add("Way")?;
    s.routing.buses[1].output = Output::Off;
    s.tracks[2].lane.routing.output = Output::Bus(way);
    s.routing.buses[0].effects.modules[1].tap = from(Key::Bus(way));
    falls(&render(&s)?, fall(-20.), fall(-40.));
    Ok(())
}
#[test]
fn a_key_is_taken_ahead_of_a_fader_and_of_devices() -> Result<()> {
    let mut s = two()?;
    put(
        &mut s.tracks[0].lane.sound,
        press_by(from(Key::Track(1)), -40.),
    );
    let at = |s: &mut Session, pre: bool, first: bool| {
        let tap = &mut s.tracks[0].lane.sound.modules[0].tap;
        *tap = Some(Ear {
            key: Key::Track(1),
            pre,
            first,
        });
    };
    let tool = sound(Kind::Tool, &[("Gain", -20.)]);
    s.tracks[1].lane.sound = tool;
    s.tracks[1].lane.volume = 0.1;
    let by = |db: f32| (0.9f32 * 10f32.xpowf(db / 20.)).xlog10() * 20.;
    let left = |level: f32| -(level + 40.) * (1. - 1. / 50.);
    for (pre, first, level) in [
        (false, false, by(-40.)),
        (true, false, by(-20.)),
        (false, true, by(0.)),
    ] {
        at(&mut s, pre, first);
        let got = down(&render(&s)?, 2_450);
        let want = left(level).min(0.);
        assert!((got - want).abs() < 0.8, "{pre} {first}: {got} {want}");
    }
    Ok(())
}
/// Clips of audio on a track that takes notes as well are heard like those of a
/// track without. One that has been through the devices comes in behind them.
#[test]
fn a_key_from_a_track_of_both_kinds_has_its_audio_in_place() -> Result<()> {
    use crate::session::mixed::Kind as Holds;
    let mut s = two()?;
    let own = press_by(from(Key::Track(1)), -40.);
    put(&mut s.tracks[0].lane.sound, own);
    s.tracks[1].lane.sound = sound(Kind::Tool, &[("Gain", -20.)]);
    let mut both = s.clone();
    let bpm = both.pace();
    both.tracks[1].make_room(Holds::Notes, bpm)?;
    assert!(both.tracks[1].takes_notes());
    let mut past = both.clone();
    for c in past.tracks[1].lane.clips.iter_mut().filter(|c| c.audio) {
        c.past = true;
    }
    for (pre, first) in [(false, false), (true, false), (false, true)] {
        for s in [&mut s, &mut both, &mut past] {
            let tap = s.tracks[0].lane.sound.modules[0].tap.as_mut();
            let tap = tap.unwrap();
            (tap.pre, tap.first) = (pre, first);
        }
        let want = render(&s)?;
        same(&render(&both)?, &want);
        let got = down(&render(&past)?, 2_450);
        match first {
            true => assert!(got.abs() < 0.1, "{got}"),
            false => assert!(got < down(&want, 2_450) - 10., "{got}"),
        }
    }
    Ok(())
}
#[test]
fn the_sound_of_the_chain_is_a_key_wherever_the_device_stands() -> Result<()> {
    // Behind a gain of 40 dB down, only the sound ahead of it is loud.
    let mut s = session(&[&|n| if n < 4_000 { 0.9 } else { 0.001 }])?;
    s.tracks[0].lane.sound = sound(Kind::Tool, &[("Gain", -36.)]);
    let plain = render(&s)?;
    let sound = &mut s.tracks[0].lane.sound;
    put(sound, press_by(Some(Ear::OWN), -40.));
    let with = render(&s)?;
    let fell = 20. * (with[3_000][0] / plain[3_000][0]).xlog10();
    assert!((fell - fall(-40.)).abs() < 0.6, "{fell}");
    assert!((with[8_000][0] / plain[8_000][0] - 1.).abs() < 0.01);
    // Late devices in front of it change nothing.
    let mut late = s.clone();
    let mut more = late.tracks[0].lane.sound.modules.clone();
    more.insert(1, super::late().modules[0].clone());
    more[1].id = 9;
    late.tracks[0].lane.sound.modules = more;
    same(&render(&late)?, &with);
    Ok(())
}
#[test]
fn keys_of_devices_stay_in_time_with_late_ones() -> Result<()> {
    let key = |s: &mut Session, k: Key| {
        s.tracks[0].lane.routing.dynamics = Dynamics::default();
        s.tracks[0].lane.sound.modules.last_mut().unwrap().tap = from(k);
    };
    let mut s = keyed()?;
    key(&mut s, Key::Track(1));
    dips_at(&render(&s)?, 4_000);
    // A key that comes out of something late, a track or a bus.
    s.tracks[1].lane.sound = late();
    dips_at(&render(&s)?, 4_000);
    let bus = s.routing.add("Key")?;
    s.routing.buses[0].output = Output::Off;
    s.routing.buses[0].effects = late();
    s.tracks[1].lane.routing.output = Output::Bus(bus);
    key(&mut s, Key::Bus(bus));
    dips_at(&render(&s)?, 4_000);
    // The device itself stands behind something late.
    let mut p = late();
    p.modules.push(Module {
        id: 5,
        ..s.tracks[0].lane.sound.modules[0].clone()
    });
    s.tracks[0].lane.sound = p;
    let out = render(&s)?;
    let low = (3_000..).find(|&i| out[i][0] < 0.25).unwrap();
    assert!(low.abs_diff(4_000) < 30, "{low}");
    // And two that are late by different times, for two devices.
    let mut s = two()?;
    s.tracks[1].lane.sound = late();
    s.tracks[2].lane.sound = later();
    let sound = &mut s.tracks[0].lane.sound;
    put(sound, press_by(from(Key::Track(1)), -20.));
    put(sound, press_by(from(Key::Track(2)), -40.));
    falls(&render(&s)?, fall(-20.), fall(-40.));
    Ok(())
}

/// Refused by the check, which says why, and by the graph.
fn ring(s: &Session) -> bool {
    let said = |e: anyhow::Error| {
        assert!(format!("{e:#}").contains("feed back into itself"), "{e:#}");
    };
    let (a, b) = (check(s), Graph::new(s, 0, false));
    assert_eq!(a.is_err(), b.is_err());
    let bad = a.is_err();
    // Rings among buses alone are found by the graph without a word for them.
    a.map_err(said).ok();
    bad
}
#[test]
fn a_ring_through_keys_of_devices_is_refused() -> Result<()> {
    let mut base = two()?;
    let own = track_key(&mut base, 0)?;
    let on = |s: &mut Session, i: usize, k: Key| {
        s.tracks[i].lane.sound = Patch::default();
        put(&mut s.tracks[i].lane.sound, press_by(from(k), -40.));
    };
    // By itself, through one another, and through three.
    let mut s = base.clone();
    on(&mut s, 0, own);
    assert!(ring(&s));
    on(&mut s, 0, Key::Track(1));
    assert!(!ring(&s));
    on(&mut s, 1, Key::Track(2));
    assert!(!ring(&s));
    on(&mut s, 2, own);
    assert!(ring(&s));
    // One that is off, or that takes no key now, is no part of it.
    s.tracks[2].lane.sound.modules[0].on = false;
    assert!(!ring(&s));
    s.tracks[2].lane.sound.modules[0].on = true;
    let at = s.tracks[2].lane.sound.modules[0].kind.key_setting();
    s.tracks[2].lane.sound.modules[0].params[at.unwrap().0] = 0.;
    assert!(!ring(&s));
    // Its own sound and an input never make one.
    on(&mut s, 2, Key::Own);
    s.tracks[2].lane.sound.modules[0].tap = Some(Ear::OWN);
    assert!(!ring(&s));
    // Through a bus that it plays to, by the output, a send and a bus behind.
    let a = base.routing.add("A")?;
    let b = base.routing.add("B")?;
    let mut s = base.clone();
    on(&mut s, 0, Key::Bus(a));
    assert!(!ring(&s));
    s.tracks[0].lane.routing.output = Output::Bus(a);
    assert!(ring(&s));
    s.tracks[0].lane.routing.output = Output::Bus(b);
    assert!(!ring(&s));
    s.routing.buses[1].output = Output::Bus(a);
    assert!(ring(&s));
    s.routing.buses[1].output = Output::Master;
    s.tracks[0].lane.routing.sends = vec![Send {
        bus: a,
        level: 0.,
        pre: true,
    }];
    assert!(ring(&s));
    // A device on the bus that listens to what plays there.
    let mut s = base.clone();
    let effects = &mut s.routing.buses[0].effects;
    put(effects, press_by(from(own), -40.));
    s.tracks[0].lane.routing.output = Output::Bus(a);
    assert!(!ring(&s));
    s.routing.buses[0].effects.modules[0].tap = from(Key::Bus(a));
    assert!(ring(&s));
    s.routing.buses[0].effects.modules[0].tap = from(Key::Bus(b));
    assert!(!ring(&s));
    s.routing.buses[0].sends = vec![Send {
        bus: b,
        level: 1.,
        pre: false,
    }];
    assert!(ring(&s));
    Ok(())
}

/// A bit of everything: tracks and buses with several keys each.
fn busy() -> Result<Session> {
    let mut s = song()?;
    for i in [1, 2] {
        track_key(&mut s, i)?;
    }
    let bus = s.routing.add("Bus")?;
    let mut group = Module::new(Kind::TwoWay);
    group.chains[0] = vec![press_by(from(Key::Track(1)), -30.)];
    group.chains[1] = vec![press_by(Some(Ear::OWN), -20.)];
    let sound = &mut s.tracks[0].lane.sound;
    put(sound, group);
    put(sound, press_by(from(Key::Track(2)), -10.));
    s.tracks[0].lane.routing.output = Output::Bus(bus);
    s.tracks[1].lane.sound = late();
    put(
        &mut s.tracks[2].lane.sound,
        press_by(from(Key::Track(1)), -20.),
    );
    let mut filter = Module::new(Kind::Ladder);
    let (at, on) = filter.kind.key_setting().unwrap();
    filter.params[at] = on;
    filter.tap = from(Key::Track(2));
    let mut words = Module::new(Kind::Vocoder);
    let (at, on) = words.kind.key_setting().unwrap();
    words.params[at] = on;
    words.tap = from(Key::Track(1));
    let effects = &mut s.routing.buses[0].effects;
    put(effects, filter);
    put(effects, words);
    put(effects, press_by(from(Key::Track(1)), -20.));
    Ok(s)
}
#[test]
fn keys_of_devices_are_the_same_on_any_number_of_threads_and_in_a_file() -> Result<()> {
    let s = busy()?;
    let by = |threads: usize| -> Result<Vec<[f32; 2]>> {
        let mut g = Graph::new(&s, 0, false)?;
        g.pool = Pool::offline(threads);
        let (mut out, mut block) = (vec![], [[0.; 2]; BLOCK]);
        loop {
            match g.block(&mut block)? {
                0 => return Ok(out),
                n => out.extend(&block[..n]),
            }
        }
    };
    let one = by(1)?;
    assert!(one.iter().any(|f| f[0].abs() > 0.01));
    for threads in [2, 3, 4, 8] {
        assert!(one == by(threads)?, "{threads}");
    }
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("mix.wav");
    crate::audio::export(&s, &path)?;
    let mut wav = hound::WavReader::open(&path)?;
    let file: Vec<f32> = wav.samples::<f32>().collect::<hound::Result<_>>()?;
    let live: Vec<f32> = one.iter().flatten().copied().collect();
    let n = live.len().min(file.len());
    assert!(n >= LEN * 2 && live[..n] == file[..n]);
    Ok(())
}
/// Somebody listens to the key itself, in the place of the device.
#[test]
fn the_key_of_a_device_is_heard_and_measured_in_its_place() -> Result<()> {
    use crate::audio::sound::overheard::Keyhole;
    let mut s = two()?;
    put(
        &mut s.tracks[0].lane.sound,
        press_by(from(Key::Track(1)), -20.),
    );
    let bus = s.routing.add("Bus")?;
    put(
        &mut s.routing.buses[0].effects,
        press_by(from(Key::Track(2)), -40.),
    );
    s.tracks[0].lane.routing.output = Output::Bus(bus);
    let plain = render(&s)?;
    let ids = [
        s.tracks[0].lane.sound.modules[0].id,
        s.routing.buses[0].effects.modules[0].id,
    ];
    for (place, id, at) in [
        (Place::Track(0), ids[0], 1_000),
        (Place::Bus(0), ids[1], 5_000),
    ] {
        let hole = Arc::new(Keyhole::new(0));
        let mut g = Graph::new(&s, 0, true)?;
        g.look(&vec![(place, Way::default(), id, hole.clone())]);
        let play = |g: &mut Graph| -> Result<Vec<[f32; 2]>> {
            let mut all = vec![];
            let mut block = [[0.; 2]; BLOCK];
            for _ in 0..30 {
                g.block(&mut block)?;
                all.extend_from_slice(&block);
            }
            Ok(all)
        };
        // Looking at it changes nothing.
        assert_eq!(play(&mut g)?, plain[..30 * BLOCK]);
        assert_eq!(hole.peak(), 0.9);
        hole.hear(true);
        let mut g = Graph::new(&s, 0, true)?;
        g.look(&vec![(place, Way::default(), id, hole.clone())]);
        let all = play(&mut g)?;
        let there = |n: usize| (at..at + 1_500).contains(&n);
        // On the track, the bus behind it still ducks what it gets.
        let end = if at < 2_000 { 4_900 } else { all.len() };
        for (n, x) in all.iter().enumerate().take(end).skip(600) {
            let want = f32::from(there(n)) * 0.9;
            assert!((x[0] - want).abs() < 1e-6, "{place:?} {n}: {}", x[0]);
        }
    }
    Ok(())
}
#[test]
fn a_running_mix_goes_on_when_the_graph_is_made_again() -> Result<()> {
    let mut s = two()?;
    s.tracks[1].lane.sound = late();
    let sound = &mut s.tracks[0].lane.sound;
    put(sound, press_by(None, -40.));
    let far = |s: &Session| -> Result<f32> {
        let want = render(s)?;
        let mut g = Graph::new(s, 0, true)?;
        let mut block = [[0.; 2]; BLOCK];
        let mut worst = 0f32;
        for i in 0..24 {
            if i % 6 == 5 {
                let frame = g.cursor.position();
                let mut next = Graph::new(s, 0, true)?;
                next.adopt(&mut g);
                next.cursor.seek(frame).unwrap();
                let old = g.router.as_mut().unwrap();
                next.router.as_mut().unwrap().adopt(old);
                next.inherit(&g);
                g = next;
            }
            g.block(&mut block)?;
            for (a, b) in block.iter().zip(&want[i * BLOCK..]) {
                worst = worst.max((a[0] - b[0]).abs());
            }
        }
        Ok(worst)
    };
    s.tracks[0].lane.routing.dynamics = Dynamics {
        key: Key::Track(1),
        range_db: 0.,
        ..Dynamics::default()
    };
    let channel = far(&s)?;
    s.tracks[0].lane.routing.dynamics = Dynamics::default();
    s.tracks[0].lane.sound.modules[0].tap = from(Key::Track(1));
    let own = far(&s)?;
    assert!(own <= channel.max(1e-4), "{own} {channel}");
    Ok(())
}
#[test]
fn a_project_without_keys_of_devices_is_saved_as_before() -> Result<()> {
    let mut s = keyed()?;
    let word = |s: &Session| serde_json::to_string(&s.tracks[0].lane.sound).unwrap();
    assert!(!word(&s).contains("tap"));
    // Whatever has one keeps it, and it opens again.
    for ear in [
        Ear::OWN,
        Ear::input(crate::audio::io::Jack::Pair(2)),
        from(Key::Track(1)).unwrap(),
    ] {
        s.tracks[0].lane.sound.modules[0].tap = Some(ear);
        let again: Patch = serde_json::from_str(&word(&s))?;
        assert!(again.valid() && again == s.tracks[0].lane.sound);
    }
    // No device keeps one that it could not have.
    for bad in [Key::None, Key::Track(0), Key::Bus(0)] {
        s.tracks[0].lane.sound.modules[0].tap = from(bad);
        assert!(!s.tracks[0].lane.sound.valid());
    }
    s.tracks[0].lane.sound.modules[0].tap = Some(Ear {
        pre: true,
        ..Ear::OWN
    });
    assert!(!s.tracks[0].lane.sound.valid());
    let mut m = Module::new(Kind::Tool);
    m.tap = from(Key::Track(1));
    s.tracks[0].lane.sound = Patch::default();
    s.tracks[0].lane.sound.enabled = true;
    s.tracks[0].lane.sound.modules = vec![m];
    assert!(!s.tracks[0].lane.sound.valid());
    // The channel itself never has the new ones.
    let d = Dynamics {
        key: Key::Own,
        ..Dynamics::default()
    };
    assert!(!d.valid());
    Ok(())
}
