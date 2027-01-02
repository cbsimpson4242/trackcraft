// SPDX-License-Identifier: GPL-3.0-or-later
//! Latency, sidechain keys and live edits through whole sessions.
use super::{super::Graph, *};
use crate::audio::sound::{impulse, presets, tap::Tap, Kind, Module, Patch};
use crate::session::rig::Way;
use hound::WavWriter;
use std::sync::Arc;

const LEN: usize = 9_000;

/// Tracks with audio of their own, at positions that miss every block.
fn session(sounds: &[&dyn Fn(usize) -> f32]) -> Result<Session> {
    let dir = tempfile::tempdir()?;
    let mut s = Session {
        master: 1.,
        ..Session::default()
    };
    for (i, sound) in sounds.iter().enumerate() {
        let path = dir.path().join(format!("{i}.wav"));
        let mut wav = WavWriter::create(&path, crate::session::spec())?;
        for n in 0..LEN {
            wav.write_sample(sound(n))?;
            wav.write_sample(-0.5 * sound(n))?;
        }
        wav.finalize()?;
        let mut t = crate::session::import(&path)?;
        t.lane.volume = 1.;
        s.tracks.push(t);
    }
    Ok(s)
}
fn song() -> Result<Session> {
    let wave = |n: usize, k: usize| ((n * k) % 97) as f32 / 194. - 0.25;
    session(&[&|n| wave(n, 7), &|n| wave(n, 13), &|n| wave(n, 29)])
}
fn render(s: &Session) -> Result<Vec<[f32; 2]>> {
    let mut graph = Graph::new(s, 0, false)?;
    let mut out = vec![];
    let mut block = [[0.; 2]; BLOCK];
    loop {
        let n = graph.block(&mut block)?;
        if n == 0 {
            return Ok(out);
        }
        out.extend(&block[..n]);
    }
}
fn sound(kind: Kind, set: &[(&str, f32)]) -> Patch {
    let mut p = Patch {
        enabled: true,
        ..Patch::default()
    };
    let mut m = Module::new(kind);
    for (name, v) in set {
        let i = kind.specs().iter().position(|s| s.name == *name).unwrap();
        m.params[i] = *v;
    }
    p.insert(None, m).unwrap();
    p
}
/// A device that only delays, by 2048 frames, and one of 1792.
fn late() -> Patch {
    sound(Kind::PitchPlus, &[("Pitch", 0.)])
}
fn later() -> Patch {
    let one = [
        ("1 Ratio", 1.),
        ("2 Ratio", 1.),
        ("3 Ratio", 1.),
        ("Phase", 1.),
    ];
    sound(Kind::Multiband, &one)
}
fn same(a: &[[f32; 2]], b: &[[f32; 2]]) {
    assert_eq!(a.len(), b.len());
    for (i, (a, b)) in a.iter().zip(b).enumerate() {
        for ch in 0..2 {
            assert!((a[ch] - b[ch]).abs() < 2e-5, "{i}: {a:?} {b:?}");
        }
    }
}

#[test]
fn latent_devices_on_tracks_stay_in_time() -> Result<()> {
    let mut s = song()?;
    let plain = render(&s)?;
    s.tracks[0].lane.sound = late();
    s.tracks[2].lane.sound = later();
    assert_eq!(s.tracks[0].lane.sound.latency(), 2048);
    same(&render(&s)?, &plain);
    // From the middle, and with flexible routing.
    s.routing.add("Unused")?;
    same(&render(&s)?, &plain);
    let mut graph = Graph::new(&s, 5_003, false)?;
    let mut block = [[0.; 2]; BLOCK];
    let n = graph.block(&mut block)?;
    same(&block[..n], &plain[5_003..5_003 + n]);
    Ok(())
}

#[test]
fn latent_buses_keep_every_path_together() -> Result<()> {
    let mut s = song()?;
    let (a, b, c) = (
        s.routing.add("Group")?,
        s.routing.add("Inside")?,
        s.routing.add("Return")?,
    );
    s.tracks[0].lane.routing.output = Output::Bus(b);
    s.tracks[1].lane.routing.output = Output::Bus(a);
    for (pre, level) in [(true, 0.5), (false, 0.25)] {
        let i = usize::from(pre);
        s.tracks[i]
            .lane
            .routing
            .sends
            .push(Send { bus: c, level, pre });
    }
    s.tracks[2].lane.routing.sends.push(Send {
        bus: a,
        level: 1.,
        pre: false,
    });
    s.routing.buses[1].output = Output::Bus(a);
    s.tracks[1].lane.volume = 0.7;
    let plain = render(&s)?;
    assert_eq!(plain.len(), LEN);
    s.routing.buses[0].effects = late();
    s.routing.buses[1].effects = later();
    s.tracks[2].lane.sound = later();
    let router_lead = {
        let g = Graph::new(&s, 0, false)?;
        g.router.as_ref().unwrap().lead
    };
    // One bus runs into the other: 3840 frames, exactly fifteen blocks.
    assert_eq!(router_lead, 15 * BLOCK);
    same(&render(&s)?, &plain);
    s.routing.buses[2].effects = late();
    same(&render(&s)?, &plain);

    // Every stem is in time as well, also inside the group.
    let dir = tempfile::tempdir()?;
    let write = |s: &Session, name: &str| -> Result<Vec<Vec<f32>>> {
        let path = dir.path().join(name);
        crate::audio::export(s, &path)?;
        let mut files: Vec<_> = std::fs::read_dir(&path)?
            .chain(std::fs::read_dir(path.join("Grouped"))?)
            .map(|e| e.map(|e| e.path()))
            .collect::<std::io::Result<_>>()?;
        files.retain(|p| p.is_file());
        files.sort();
        files
            .iter()
            .map(|p| {
                let mut wav = hound::WavReader::open(p)?;
                Ok(wav.samples::<f32>().collect::<hound::Result<_>>()?)
            })
            .collect()
    };
    let delayed = write(&s, "late.stems")?;
    for b in &mut s.routing.buses {
        b.effects = Patch::default();
    }
    s.tracks[2].lane.sound = Patch::default();
    let plain = write(&s, "plain.stems")?;
    assert_eq!((delayed.len(), plain.len()), (6, 6));
    for (a, b) in delayed.iter().zip(&plain) {
        assert_eq!(a.len(), b.len());
        assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 2e-5));
    }
    Ok(())
}

#[test]
fn latency_on_a_bus_survives_loops_and_edits() -> Result<()> {
    let mut s = song()?;
    let bus = s.routing.add("Group")?;
    s.tracks[0].lane.routing.output = Output::Bus(bus);
    let plain = render(&s)?;
    s.routing.buses[0].effects = late();
    let mut graph = Graph::new(&s, 1_000, true)?;
    let mut block = [[0.; 2]; BLOCK];
    let mut at = 1_000;
    let mut check = |graph: &mut Graph, at: &mut usize| -> Result<()> {
        assert_eq!(graph.block(&mut block)?, BLOCK);
        for f in block {
            let want = plain[*at % LEN];
            // The first lap has nothing before its start.
            assert!((f[0] - want[0]).abs() < 2e-5, "{at} {f:?} {want:?}");
            *at += 1;
        }
        Ok(())
    };
    for _ in 0..100 {
        check(&mut graph, &mut at)?;
    }
    // Another graph takes over in the middle of a lap without a gap.
    s.tracks[1].lane.name = "Renamed".into();
    let frame = graph.cursor.position();
    let mut next = Graph::new(&s, 0, true)?;
    next.adopt(&mut graph);
    next.cursor.seek(frame).unwrap();
    let old = graph.router.as_mut().unwrap();
    next.router.as_mut().unwrap().adopt(old);
    next.inherit(&graph);
    for _ in 0..100 {
        check(&mut next, &mut at)?;
    }
    Ok(())
}

/// A steady tone pressed down by a key that starts at one exact frame.
fn keyed() -> Result<Session> {
    let mut s = session(&[&|_| 0.5, &|n| f32::from((4_000..6_000).contains(&n)) * 0.9])?;
    let key = track_key(&mut s, 1)?;
    s.tracks[1].lane.routing.output = Output::Off;
    let d = &mut s.tracks[0].lane.routing.dynamics;
    // Only the devices use the key. The channel's own dynamics do nothing.
    (d.key, d.range_db) = (key, 0.);
    s.tracks[0].lane.sound = press();
    Ok(s)
}
fn press() -> Patch {
    sound(
        Kind::CompPlus,
        &[
            ("Key", 1.),
            ("Threshold", -40.),
            ("Ratio", 50.),
            ("Attack", 0.02),
            ("Release", 5.),
        ],
    )
}
fn dips_at(out: &[[f32; 2]], frame: usize) {
    assert!(out[..frame].iter().all(|f| (f[0] - 0.5).abs() < 1e-4));
    assert!(out[frame + 20][0] < 0.02, "{:?}", out[frame + 20]);
    assert!(out[frame][0] < 0.45, "{:?}", out[frame]);
    assert!(
        out[5_990][0] < 0.02 && out[8_000][0] > 0.49,
        "{:?} {:?}",
        out[5_990],
        out[8_000]
    );
}

#[test]
fn track_devices_hear_their_key_on_the_exact_frame() -> Result<()> {
    let s = keyed()?;
    let out = render(&s)?;
    assert_eq!(out.len(), LEN);
    dips_at(&out, 4_000);
    // A key that has to pass a latent device of its own, or a latent bus.
    let mut slow = keyed()?;
    slow.tracks[1].lane.sound = late();
    dips_at(&render(&slow)?, 4_000);
    let mut slow = keyed()?;
    let bus = slow.routing.add("Key")?;
    slow.routing.buses[0].output = Output::Off;
    slow.routing.buses[0].effects = late();
    slow.tracks[1].lane.routing.output = Output::Bus(bus);
    slow.tracks[0].lane.routing.dynamics.key = Key::Bus(bus);
    dips_at(&render(&slow)?, 4_000);
    // The listening devices may be latent themselves, before and after.
    let mut both = keyed()?;
    let mut p = late();
    p.modules.push(Module {
        id: 5,
        ..press().modules[0].clone()
    });
    p.modules.push(Module {
        id: 6,
        ..later().modules[0].clone()
    });
    both.tracks[0].lane.sound = p;
    let out = render(&both)?;
    assert!(out[3_000][0] > 0.49 && out[5_000][0] < 0.03 && out[8_500][0] > 0.4);
    let half = out.iter().position(|f| f[0] < 0.25 && f[0] > 0.).unwrap();
    // Past the start, where the linear-phase filter is still filling up.
    let fall = (3_000..).find(|&i| out[i][0] < 0.25).unwrap();
    assert!(fall.abs_diff(4_000) < 30, "{half} {fall}");
    Ok(())
}

#[test]
fn bus_devices_hear_their_key_and_the_old_dynamics_still_do() -> Result<()> {
    let mut s = keyed()?;
    let bus = s.routing.add("Pressed")?;
    let key = s.tracks[0].lane.routing.dynamics.key;
    s.tracks[0].lane.routing.dynamics = Dynamics::default();
    s.tracks[0].lane.sound = Patch::default();
    s.tracks[0].lane.routing.output = Output::Bus(bus);
    s.routing.buses[0].effects = press();
    s.routing.buses[0].dynamics = Dynamics {
        key,
        range_db: 0.,
        ..Dynamics::default()
    };
    dips_at(&render(&s)?, 4_000);
    s.tracks[1].lane.sound = late();
    dips_at(&render(&s)?, 4_000);
    // The channel's own dynamics on a latent bus, keyed by a plain track.
    s.routing.buses[0].effects = late();
    s.routing.buses[0].dynamics = Dynamics {
        key,
        threshold_db: -40.,
        ratio: 20.,
        range_db: 60.,
        attack_ms: 0.1,
        release_ms: 5.,
        ..Dynamics::default()
    };
    let out = render(&s)?;
    assert!(out[3_000..3_999].iter().all(|f| (f[0] - 0.5).abs() < 1e-3));
    assert!(out[4_040][0] < 0.05 && out[5_990][0] < 0.05 && out[8_000][0] > 0.49);
    Ok(())
}

#[test]
fn running_sounds_take_new_values_and_show_themselves() -> Result<()> {
    let mut s = song()?;
    s.routing.add("Group")?;
    s.tracks[0].lane.routing.output = Output::Bus(1);
    s.tracks[0].lane.sound = sound(Kind::Tool, &[]);
    s.routing.buses[0].effects = sound(Kind::Tool, &[]);
    let mut graph = Graph::new(&s, 0, true)?;
    let mut block = [[0.; 2]; BLOCK];
    let taps: Vec<_> = (0..2).map(|_| Arc::new(Tap::default())).collect();
    graph.watch(&vec![
        (Place::Track(0), Way::default(), 0, taps[0].clone()),
        (Place::Bus(0), Way::default(), 0, taps[1].clone()),
        // Nothing there: ignored.
        (Place::Bus(7), Way::default(), 0, taps[1].clone()),
    ]);
    graph.block(&mut block)?;
    assert_eq!([taps[0].count(), taps[1].count()], [BLOCK as u64; 2]);
    let old = s.clone();
    s.tracks[0].lane.sound.modules[0].params[0] = -60.;
    s.routing.buses[0].effects.modules[0].params[0] = -60.;
    let change = |new: &Patch, old: &Patch| new.changes(old).unwrap();
    graph.set_sound(
        Place::Track(0),
        Way::default(),
        &change(&s.tracks[0].lane.sound, &old.tracks[0].lane.sound),
    );
    graph.set_sound(
        Place::Bus(0),
        Way::default(),
        &change(&s.routing.buses[0].effects, &old.routing.buses[0].effects),
    );
    for _ in 0..40 {
        graph.block(&mut block)?;
    }
    let mut seen = [[0.; 4]; 64];
    assert!(taps[1].read(&mut seen));
    assert!(seen.iter().all(|f| f[0].abs() < 1e-3 && f[2].abs() < 1e-6));
    // The bus kept its rack in step with the session, so a later edit
    // elsewhere finds it unchanged and leaves it running.
    let router = graph.router.as_ref().unwrap();
    let kept = &router.nodes[router.tracks].rack.as_ref().unwrap().0;
    assert_eq!(*kept, s.routing.buses[0].effects);
    Ok(())
}

#[test]
fn every_device_survives_the_project_file_and_sounds_the_same() -> Result<()> {
    let mut s = song()?;
    s.tracks.truncate(1);
    // Every kind there is, with one factory setting each, four to a track.
    let mut sounds = vec![];
    for kinds in Kind::ALL.chunks(4) {
        let mut p = Patch {
            enabled: true,
            ..Patch::default()
        };
        for kind in kinds {
            let mut m = Module::new(*kind);
            presets::apply(&mut m, 1);
            p.insert(None, m)?;
        }
        sounds.push(p);
    }
    let mut noise = 1u32;
    let pcm: Vec<f32> = (0..4_000)
        .map(|i| {
            noise = noise.wrapping_mul(1664525).wrapping_add(1013904223);
            noise as i32 as f32 / i32::MAX as f32 * (-(i as f32) / 900.).exp()
        })
        .collect();
    for p in &mut sounds {
        let at = (0..p.len()).find(|&i| p.module(i).unwrap().kind == Kind::Convolver);
        if let Some(m) = at.and_then(|i| p.module_mut(i)) {
            m.impulse = Some(impulse::Impulse::new("Box", &pcm)?);
            m.params[1] = impulse::FILE as f32;
        }
    }
    let track = s.tracks[0].clone();
    s.tracks = vec![track; sounds.len()];
    for (t, p) in s.tracks.iter_mut().zip(sounds) {
        t.lane.sound = p;
        t.lane.volume = 0.1;
    }
    let dir = tempfile::tempdir()?;
    let (one, two) = (dir.path().join("one.tcs"), dir.path().join("two.tcs"));
    s.save(&one, false)?;
    let first = Session::open(&one)?;
    first.save(&two, false)?;
    let second = Session::open(&two)?;
    // An impulse is rounded once, when it is stored, and never again.
    for (a, b) in s.tracks.iter().zip(&first.tracks) {
        let plain = |p: &Patch| {
            let mut p = p.clone();
            for i in 0..p.len() {
                p.module_mut(i).unwrap().impulse = None;
            }
            p
        };
        assert_eq!(plain(&a.lane.sound), plain(&b.lane.sound));
    }
    for (a, b) in first.tracks.iter().zip(&second.tracks) {
        assert_eq!(a.lane.sound, b.lane.sound);
    }
    let (a, b, c) = (render(&s)?, render(&first)?, render(&second)?);
    assert_eq!(b, c);
    assert_eq!(a.len(), LEN);
    assert!(a.iter().zip(&b).all(|(a, b)| (a[0] - b[0]).abs() < 1e-3));
    assert!(a.iter().any(|f| f[0].abs() > 1e-3));
    Ok(())
}

#[path = "ear_tests.rs"]
mod ears;
#[path = "given_tests.rs"]
mod given;
