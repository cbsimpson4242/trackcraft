// SPDX-License-Identifier: GPL-3.0-or-later
//! Curves on the sound devices with files of their own, and curves behind
//! devices that have a latency: whatever the latency, they act on the sound
//! that belongs to their frame.
use super::*;
use crate::audio::sound::{presets, Kind, Module, Patch, Route, Source};

/// Kinds that came with the device page.
pub fn own(kind: Kind) -> bool {
    kind as usize >= Kind::EqPlus as usize
}
fn patch(modules: Vec<Module>) -> Patch {
    let mut p = Patch {
        enabled: true,
        ..Patch::default()
    };
    for m in modules {
        p.insert(p.len().checked_sub(1), m).unwrap();
    }
    p
}
fn with(kind: Kind, set: &[(&str, f32)]) -> Module {
    let mut m = Module::new(kind);
    for (name, v) in set {
        let i = kind.specs().iter().position(|s| s.name == *name).unwrap();
        m.params[i] = *v;
    }
    m
}
/// A device that only delays, by 2048 frames.
fn late() -> Module {
    with(Kind::PitchPlus, &[("Pitch", 0.)])
}
/// One track through one device with settings that do something.
fn single(kind: Kind) -> Result<Session> {
    let mut s = Session {
        master: 1.,
        ..Session::default()
    };
    // Notes for the devices that follow them.
    let mut q = Sequence::new(300, 1);
    q.notes = [60, 67, 72]
        .into_iter()
        .enumerate()
        .map(|(i, key)| Note {
            tick: i as u32 * STEP,
            key,
            len: STEP,
            velocity: 110,
            expression: Default::default(),
            ops: Default::default(),
        })
        .collect();
    let mut t = session::sequence_track("Notes".into(), q, Voice::Saw, 0, &[])?;
    t.lane.clips[0].len = LEN;
    t.lane.volume = 1.;
    let mut m = Module::new(kind);
    presets::apply(&mut m, 1);
    for (p, spec) in m.params.iter_mut().zip(kind.specs()) {
        if spec.name == "Mix" {
            *p = p.min(0.7);
        }
    }
    // Parts add up to the whole again unless something treats them.
    let inner = |db: f32| with(Kind::Gain, &[("Gain", db)]);
    for (i, c) in m.chains.iter_mut().enumerate() {
        c.push(inner(-9.));
        if kind.layered() {
            c[0] = Module::layer(vec![inner(-9.)]);
            c.push(Module::layer(vec![inner(-3. - i as f32)]));
        }
    }
    if kind == Kind::Layer {
        let mut around = Module::new(Kind::Layers);
        around.chains[0].push(std::mem::replace(&mut m, inner(0.)));
        m = around;
    }
    t.lane.sound = patch(vec![m]);
    fn count(m: &mut Module, id: &mut u16) {
        for m in m.chains.iter_mut().flatten() {
            (m.id, *id) = (*id, *id + 1);
            count(m, id);
        }
    }
    let mut id = 1;
    t.lane
        .sound
        .modules
        .iter_mut()
        .for_each(|m| count(m, &mut id));
    assert!(t.lane.sound.valid(), "{kind:?}");
    s.tracks.push(t);
    Ok(s)
}

#[test]
fn every_setting_of_every_device_follows_a_curve_or_says_why_not() -> Result<()> {
    let (mut moved, mut fixed_ones) = (0, 0);
    for kind in Kind::ALL.into_iter().filter(|k| own(*k)) {
        let base = single(kind)?;
        let plain = render(&base)?;
        let mut silent = vec![];
        let own: Vec<_> = list(&base, TRACK)
            .into_iter()
            .filter(|p| matches!(p, Param::Module { kind: k, .. } if *k == kind))
            .collect();
        assert_eq!(own.len(), kind.specs().len());
        for (n, param) in own.iter().enumerate() {
            let info = info(&base, TRACK, param).unwrap();
            let what = format!("{kind:?} {}", info.name);
            let now = read(&base, TRACK, param).unwrap();
            if fixed(&base, TRACK, param).is_some() {
                // It is kept, and nothing listens to it.
                assert!(base.tracks[0].lane.sound.modules[0].settled(n));
                let mut still = base.clone();
                store(&mut still, TRACK, param, pts(&[(0, 1. - now, LINE)]))?;
                assert!(render(&still)? == plain, "{what}");
                fixed_ones += 1;
                continue;
            }
            if cfg!(debug_assertions) && n % 5 != 0 {
                continue;
            }
            moved += 1;
            let far = if info.scale.steps() > 0 { 0.6 } else { 0.35 };
            let v = if now > 0.5 { now - far } else { now + far };
            let mut set = base.clone();
            write(&mut set, TRACK, param, v)?;
            let v = read(&set, TRACK, param).unwrap();
            let mut moving = base.clone();
            store(&mut moving, TRACK, param, pts(&[(0, v, LINE)]))?;
            let (a, b) = (render(&set)?, render(&moving)?);
            let error = apart(&a, &b);
            assert!(error < 2e-3, "{what}: {error}");
            if apart(&a, &plain) < 1e-6 {
                silent.push(what);
            }
            // Moving, it stays finite, and a seek lands on the same curve.
            let points = [(0, 0., LINE), (2000, 1., HOLD), (3500, 0.4, LINE)];
            store(&mut moving, TRACK, param, pts(&points))?;
            assert!(render(&moving)?.iter().all(|x| x.is_finite()));
        }
        println!("{silent:?}");
    }
    assert!(fixed_ones >= 20, "{fixed_ones}");
    assert!(cfg!(debug_assertions) || moved > 300, "{moved}");
    Ok(())
}

/// A song in which nearly everything moves, once in time by itself and once
/// with devices that only delay in every place that can have one. An LFO that
/// is entered in the middle begins without its smoothing, which only the start
/// of the song does not show.
fn both(lfo: bool) -> Result<(Session, Session)> {
    let mut s = Session {
        master: 1.,
        ..Session::default()
    };
    for k in 0..3 {
        s.tracks.push(sound(24_000, move |n| {
            let hit = if (n + 700 * k) % 1500 < 40 { 0.5 } else { 0. };
            [noise(n + k * 991) * 0.3 + hit, noise(n + k * 77) * 0.2]
        })?);
    }
    let bus = s.routing.add("Group")?;
    let back = s.routing.add("Return")?;
    s.tracks[0].lane.routing.output = routing::Output::Bus(bus);
    s.tracks[1].lane.routing.output = routing::Output::Bus(bus);
    let send = |level, pre| routing::Send {
        bus: back,
        level,
        pre,
    };
    s.tracks[0].lane.routing.sends = vec![send(0.5, true)];
    s.tracks[2].lane.routing.sends = vec![send(0.5, false)];
    s.routing.buses[0].sends = vec![send(0.3, false)];
    let key = routing::track_key(&mut s, 2)?;
    let keyed = routing::Dynamics {
        key,
        threshold_db: -30.,
        range_db: 12.,
        ..Default::default()
    };
    s.tracks[1].lane.routing.dynamics = keyed;
    s.routing.buses[0].dynamics = keyed;
    // An LFO and a macro on what is behind the delay.
    let tail = |m: Module| {
        let mut p = patch(vec![m, Module::new(Kind::Gain)]);
        p.routes = vec![
            Route {
                source: Source::Lfo1,
                module: 1,
                param: 0,
                depth: if lfo { 0.1 } else { 0. },
            },
            Route {
                source: Source::Macro1,
                module: 1,
                param: 0,
                depth: -0.1,
            },
        ];
        p
    };
    let mut slow = s.clone();
    for (s, first) in [(&mut s, Module::new(Kind::Gain)), (&mut slow, late())] {
        s.tracks[0].lane.sound = tail(first.clone());
        s.routing.buses[0].effects = tail(first.clone());
        s.routing.buses[1].effects = tail(first);
    }
    for s in [&mut s, &mut slow] {
        let gain = Param::Module {
            module: 1,
            kind: Kind::Gain,
            param: 0,
        };
        let owners = [TRACK, Owner::Bus(bus), Owner::Bus(back)];
        for (n, owner) in owners.into_iter().enumerate() {
            let n = n as u64 * 300;
            let steps = [
                (900 + n, 0.7, HOLD),
                (5003 + n, 0.5, LINE),
                (17_000, 0.8, LINE),
            ];
            store(s, owner, &gain, pts(&steps))?;
            let macros = [(3000 + n, 0.2, HOLD), (9001 + n, 0.9, HOLD)];
            store(s, owner, &Param::Macro(0), pts(&macros))?;
            let volume = [(0, 0.4, LINE), (7000 + n, 0.6, HOLD), (11_111, 0.3, LINE)];
            store(s, owner, &Param::Volume, pts(&volume))?;
            store(
                s,
                owner,
                &Param::Balance,
                pts(&[(0, 0.5, LINE), (20_000, 0.2, LINE)]),
            )?;
        }
        let mute = [(0, 0., HOLD), (12_345, 1., HOLD), (13_456, 0., HOLD)];
        store(s, Owner::Bus(bus), &Param::Mute, pts(&mute))?;
        let level = [(0, 0.1, LINE), (8000, 0.4, HOLD), (15_000, 0.2, LINE)];
        store(s, TRACK, &Param::Send(back), pts(&level))?;
        store(s, Owner::Bus(bus), &Param::Send(back), pts(&level))?;
        let hold = [(0, 0.5, HOLD), (6400, 0.2, HOLD), (14_400, 0.7, HOLD)];
        let threshold = Param::Sidechain(Response::Threshold);
        store(s, Owner::Bus(bus), &threshold, pts(&hold))?;
        store(s, Owner::Track(1), &threshold, pts(&hold))?;
        let gain = [(0, 0.5, LINE), (4000, 0.3, HOLD), (10_000, 0.5, LINE)];
        store(s, TRACK, &Param::Gain, pts(&gain))?;
        // LFO phases count beats, over a change of tempo.
        s.timing(session::Marker {
            frame: 8_003,
            bpm: 97.into(),
            meter: 3,
        })?;
    }
    assert_eq!(slow.tracks[0].lane.sound.latency(), 2048);
    Ok((s, slow))
}
#[track_caller]
fn close(a: &[f32], b: &[f32], what: &str) {
    within(a, b, 1e-4, what);
}
#[track_caller]
fn within(a: &[f32], b: &[f32], most: f32, what: &str) {
    assert_eq!(a.len(), b.len(), "{what}");
    for (i, (x, y)) in a.iter().zip(b).enumerate() {
        assert!((x - y).abs() < most, "{what}, frame {}: {x} {y}", i / 2);
    }
}

#[test]
fn curves_behind_a_latency_act_when_their_sound_is_heard() -> Result<()> {
    let (plain, slow) = both(true)?;
    let want = render(&plain)?;
    close(&render(&slow)?, &want, "from the start");
    // From places in the middle of curves, sections and blocks.
    let (plain, slow) = both(false)?;
    for from in [1usize, 5_103, 8_002, 12_400] {
        let mut graph = Graph::new(&slow, from as u64, false)?;
        let mut out = vec![];
        let mut block = [[0.; 2]; BLOCK];
        while out.len() < 6_000 {
            let n = graph.block(&mut block)?;
            out.extend_from_slice(block[..n].as_flattened());
        }
        let mut still = Graph::new(&plain, from as u64, false)?;
        let mut heard = vec![];
        while heard.len() < 6_000 {
            let n = still.block(&mut block)?;
            heard.extend_from_slice(block[..n].as_flattened());
        }
        // Settings are looked at every 16 frames, so the first ones are not
        // on their way yet.
        close(&out[32..], &heard[32..], &format!("from {from}"));
    }
    // Stems and the mix are the same thing.
    let (_, slow) = both(true)?;
    let dir = tempdir()?;
    let stems = dir.path().join("slow.stems");
    export(&slow, &stems)?;
    let mut sum = vec![0f32; want.len()];
    for entry in std::fs::read_dir(&stems)? {
        let path = entry?.path();
        if path.is_file() {
            sum.iter_mut().zip(wav(&path)?).for_each(|(a, x)| *a += x);
        }
    }
    assert!(apart(&sum, &want) < 1e-4);
    Ok(())
}

#[test]
fn curves_and_devices_behind_a_latency_go_around_a_loop_in_time() -> Result<()> {
    let (mut plain, mut slow) = both(false)?;
    for region in [None, Some((3_333, 11_177))] {
        (plain.cycle, slow.cycle) = (region, region);
        let play = |s: &Session| -> Result<Vec<f32>> {
            let mut graph = Graph::new(s, 1_000, true)?;
            let mut out = vec![];
            let mut block = [[0.; 2]; BLOCK];
            while out.len() < 160_000 {
                let n = graph.block(&mut block)?;
                assert_eq!(n, BLOCK);
                out.extend_from_slice(block.as_flattened());
            }
            Ok(out)
        };
        let (a, b) = (play(&slow)?, play(&plain)?);
        // The round of a region is no whole number of the 16 frames between
        // two looks at a setting, so later ones are cut differently.
        let most = if region.is_some() { 3e-3 } else { 1e-4 };
        within(&a[32..], &b[32..], most, &format!("{region:?}"));
    }
    Ok(())
}

#[test]
fn playing_export_and_bounce_agree_on_moving_devices() -> Result<()> {
    let (_, s) = both(true)?;
    let mix = render(&s)?;
    let (mut p, mut speaker) = Playback::prepare(&s, 0, false, RATE, 0)?;
    let heard = listen(&p, &mut speaker, usize::MAX);
    p.stop()?;
    let limited: Vec<_> = mix.iter().map(|x| x.clamp(-1., 1.)).collect();
    same(heard.as_flattened(), &limited);
    let dir = tempdir()?;
    let file = dir.path().join("mix.wav");
    export(&s, &file)?;
    same(&wav(&file)?, &mix);
    // A bounce holds the device, and what follows the fader moves on.
    let mut after = s.clone();
    let printed = mastering::bounce(&s, 0)?;
    assert!(printed.lane.curves.iter().all(|c| c.param.strip()));
    after.tracks[0].lane.mute = true;
    after.tracks[0].lane.routing.id = 0;
    after.tracks[0].lane.curves.clear();
    after.tracks.insert(1, printed);
    close(&render(&after)?, &mix, "bounced");
    Ok(())
}
