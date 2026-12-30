// SPDX-License-Identifier: GPL-3.0-or-later
//! Launched clips through devices that have a latency, on tracks and on buses.
//! The engine reads that much further ahead, and everything still has to be
//! heard on the frame that was announced.
use super::{notes::*, *};
use crate::audio::{
    automation::{self, Owner, Param, Point, Shape},
    routing::{Output, Send},
    sound::{Kind, Module, Patch},
};

/// Devices that only delay, by 2048 and by 1792 frames.
fn late() -> Module {
    let mut m = Module::new(Kind::PitchPlus);
    let i = Kind::PitchPlus
        .specs()
        .iter()
        .position(|s| s.name == "Pitch");
    m.params[i.unwrap()] = 0.;
    m
}
fn later() -> Module {
    let mut m = Module::new(Kind::Multiband);
    for (p, s) in m.params.iter_mut().zip(Kind::Multiband.specs()) {
        if s.name.ends_with("Ratio") || s.name == "Phase" {
            *p = 1.;
        }
    }
    m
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
/// Put devices with a latency on a track, on the bus it feeds, or on both.
fn slow(s: &mut Session, track: bool, bus: bool) -> Result<()> {
    if track {
        s.tracks[0].lane.sound = patch(vec![late()]);
        assert_eq!(s.tracks[0].lane.sound.latency(), 2048);
    }
    if bus {
        let id = s.routing.add("Group")?;
        s.tracks[0].lane.routing.output = Output::Bus(id);
        s.routing.buses[0].effects = patch(vec![later()]);
        assert_eq!(s.routing.buses[0].effects.latency(), 1792);
    }
    Ok(())
}
const PLACES: [(bool, bool); 3] = [(true, false), (false, true), (true, true)];
fn close(x: f32, y: f32) -> bool {
    (x - y).abs() < 2e-5
}

#[test]
fn launches_are_heard_on_their_frame_through_latent_devices() -> Result<()> {
    for (track, bus) in PLACES {
        let what = format!("{track} {bus}");
        let mut s = session(
            120,
            96_000,
            60_000,
            vec![
                Some(clip(0, 60_000)),
                Some(with(clip(0, 30_000), |c| {
                    c.legato = true;
                    c.next = Some(After::Previous);
                })),
            ],
        )?;
        slow(&mut s, track, bus)?;
        s.set_launch_quantum(Quantum::Quarter);
        let mut rig = Rig::new(&s, 0, false)?;
        rig.run(15_000)?;
        rig.send(Command::Press(0, 0));
        rig.run(60_000)?;
        // In the middle of the first clip, legato, and back after its plays.
        rig.send(Command::Press(0, 1));
        rig.run(200_000)?;
        let steps = rig.steps();
        assert_eq!(steps[0], (Some(0), false, 24_000), "{what}");
        assert_eq!(steps[1].0, Some(1));
        let second = steps[1].2;
        assert!(second.is_multiple_of(24_000), "{what}: {second}");
        let third = steps[2];
        assert_eq!(third.0, Some(0), "{what}");
        // Silence right up to the launch, and then every frame of the clip.
        assert!((0..24_000).all(|n| rig.at(n).abs() < 2e-5), "{what}");
        for n in 24_000 + BLEND..second {
            assert!(close(rig.at(n), mark(n - 24_000)), "{what}, {n}");
        }
        // The fade itself begins on the frame, too.
        assert!(rig.at(24_000 + BLEND / 2).abs() > 0. && rig.at(24_000 + 200) != 0.);
        let from = (second - 24_000) % 30_000;
        for n in second + BLEND..third.2 {
            let at = (from + n - second) % 30_000;
            assert!(close(rig.at(n), mark(at)), "{what}, {n}");
        }
        for n in third.2 + BLEND..199_000 {
            let at = (n - third.2) % 60_000;
            assert!(close(rig.at(n), mark(at)), "{what}, {n}");
        }
    }
    Ok(())
}

/// A looping arrangement below a clip that starts somewhere in a round. Until
/// then the arrangement is heard as it is, also right after the loop point.
#[test]
fn loops_go_round_under_launches_through_latent_devices() -> Result<()> {
    for (track, bus) in PLACES {
        let what = format!("{track} {bus}");
        let mut t = super::track(60_000, mark)?;
        t.lane.clips[0].len = 36_000;
        t.lane.slots = Some(vec![Some(clip(40_000, 12_000))]);
        let mut s = Session {
            master: 1.,
            tracks: vec![t],
            ..Session::default()
        };
        slow(&mut s, track, bus)?;
        s.set_launch_quantum(Quantum::Off);
        let mut rig = Rig::new(&s, 0, true)?;
        // Just before the second loop point, so that it lands right behind it.
        rig.run(72_000 - 4_000)?;
        rig.send(Command::Plan {
            track: 0,
            slot: Some(0),
            stop: false,
            frame: 72_500,
        });
        rig.run(150_000)?;
        rig.send(Command::Return(None));
        rig.run(220_000)?;
        let back = rig.steps()[1].2;
        for n in 0..72_500 {
            assert!(close(rig.at(n), mark(n % 36_000)), "{what}, {n}");
        }
        for n in 72_500 + BLEND..back {
            let at = 40_000 + (n - 72_500) % 12_000;
            assert!(close(rig.at(n), mark(at)), "{what}, {n}");
        }
        for n in back + BLEND..219_000 {
            assert!(close(rig.at(n), mark(n % 36_000)), "{what}, {n}");
        }
    }
    Ok(())
}

/// The end of the song, and going on past it at the last moment.
#[test]
fn the_song_ends_and_goes_on_in_time_through_latent_buses() -> Result<()> {
    for (track, bus) in PLACES {
        let what = format!("{track} {bus}");
        let mut s = session(120, 10_000, 30_000, vec![Some(clip(0, 30_000))])?;
        slow(&mut s, track, bus)?;
        s.set_launch_quantum(Quantum::Off);
        let mut rig = Rig::new(&s, 0, false)?;
        assert!(!rig.run(50_000)?);
        assert_eq!(rig.heard.len(), 10_000, "{what}");
        // The engine has read the whole song by now, but not played it.
        let mut rig = Rig::new(&s, 0, false)?;
        rig.run(9_000)?;
        rig.send(Command::Press(0, 0));
        assert!(rig.run(60_000)?, "{what}");
        let at = rig.steps()[0].2;
        assert!(at < 16_000, "{what}: {at}");
        for n in at + BLEND..60_000 {
            assert!(close(rig.at(n), mark((n - at) % 30_000)), "{what}, {n}");
        }
        rig.send(Command::Return(None));
        assert!(!rig.run(200_000)?);
        let end = rig.steps()[0].2;
        assert_eq!(rig.heard.len() as u64, end, "{what}");
    }
    Ok(())
}

/// An edit builds the engine again: with more latency than before, with less,
/// and with none. What is launched goes on without a frame lost or twice.
#[test]
fn another_graph_takes_over_with_any_latency() -> Result<()> {
    let mut s = session(120, 96_000, 60_000, vec![Some(clip(0, 60_000)), None])?;
    s.set_launch_quantum(Quantum::Off);
    let mut other = track(96_000, |_| 0.)?;
    other.lane.slots = Some(vec![None, None]);
    s.tracks.push(other);
    let mut all = vec![s.clone()];
    for (track, bus) in PLACES {
        let mut s = s.clone();
        slow(&mut s, track, bus)?;
        all.push(s);
    }
    let mut rig = Rig::new(&all[0], 0, false)?;
    rig.run(5_000)?;
    rig.send(Command::Press(0, 0));
    let mut lead = 0;
    let mut cuts = vec![];
    for (k, next) in [2, 3, 1, 0, 2, 0, 3, 3, 1].into_iter().enumerate() {
        rig.run(8_000 + k as u64 * 9_000)?;
        let mut graph = Graph::leading(&all[next], 0, false, (lead, 0))?;
        lead = graph.lead();
        assert!(graph.lead() >= rig.graph.lead());
        let frame = rig.graph.cursor.position();
        assert!(graph.adopt(&mut rig.graph));
        graph.cursor.seek(frame).map_err(|_| anyhow!("seek"))?;
        if let (Some(new), Some(old)) = (&mut graph.router, &mut rig.graph.router) {
            new.adopt(old);
        }
        graph.inherit(&rig.graph);
        rig.graph = graph;
        cuts.push(rig.heard.len() as u64);
    }
    rig.run(100_000)?;
    let at = rig.steps()[0].2;
    for n in at + BLEND..100_000 {
        // Devices that are new or gone take the sound in them along.
        if cuts.iter().any(|c| (*c..c + 4_200).contains(&n)) {
            continue;
        }
        let want = mark((n - at) % 60_000);
        assert!(close(rig.at(n), want), "{n}: {} {want}", rig.at(n));
    }
    Ok(())
}

/// A launch shortly before the engine is built again is not played twice, nor
/// too early.
#[test]
fn a_new_graph_right_after_a_launch_reads_it_again_as_it_was() -> Result<()> {
    for shift in [100u64, 1_000, 1_900] {
        let mut s = session(120, 96_000, 60_000, vec![Some(clip(0, 60_000)), None])?;
        s.set_launch_quantum(Quantum::Off);
        slow(&mut s, true, false)?;
        let mut rig = Rig::new(&s, 0, false)?;
        rig.run(10_000)?;
        let now = rig.heard.len() as u64;
        rig.send(Command::Plan {
            track: 0,
            slot: Some(0),
            stop: false,
            frame: now + 2_048 + BLOCK as u64 + 7,
        });
        // The transition has been read, but not heard.
        rig.run(now + BLOCK as u64 * 2 + shift.min(1_500))?;
        let at = now + 2_048 + BLOCK as u64 + 7;
        assert!((rig.heard.len() as u64) < at);
        let mut graph = Graph::new(&s, 0, false)?;
        let frame = rig.graph.cursor.position();
        assert!(graph.adopt(&mut rig.graph));
        graph.cursor.seek(frame).map_err(|_| anyhow!("seek"))?;
        graph.inherit(&rig.graph);
        rig.graph = graph;
        rig.run(60_000)?;
        for n in 0..at {
            assert!(rig.at(n).abs() < 2e-5, "{shift}, {n}: {}", rig.at(n));
        }
        for n in at + BLEND..60_000 {
            assert!(close(rig.at(n), mark((n - at) % 60_000)), "{shift}, {n}");
        }
    }
    Ok(())
}

/// Random performances on three tracks through devices with a latency, on the
/// tracks themselves and on a bus and a return, with curves on them.
#[test]
fn any_performance_through_latent_devices_prints_what_was_heard() -> Result<()> {
    for seed in 0..if cfg!(debug_assertions) { 4 } else { 16u64 } {
        let mut n = 0;
        let mut any = |most: u64| {
            n += 1;
            session::notefx::hash(seed + 40_000, n) % most
        };
        let mut s = full_stage()?;
        if seed % 3 == 1 {
            uneven(&mut s, seed % 2 == 1)?;
        }
        let group = s.routing.add("Group")?;
        let back = s.routing.add("Return")?;
        s.tracks[0].lane.sound = patch(vec![late(), Module::new(Kind::Gain)]);
        s.tracks[1].lane.routing.output = Output::Bus(group);
        s.tracks[1].lane.routing.sends = vec![Send {
            bus: back,
            level: 0.4,
            pre: seed % 2 == 0,
        }];
        if seed % 4 > 1 {
            s.tracks[2].lane.sound = patch(vec![later()]);
            s.tracks[2].lane.routing.output = Output::Bus(group);
        }
        s.routing.buses[0].effects = patch(vec![later(), Module::new(Kind::Gain)]);
        s.routing.buses[1].effects = patch(vec![late()]);
        // Curves of the clips act behind the device, and one on the bus.
        let gain = Param::Module {
            module: 1,
            kind: Kind::Gain,
            param: 0,
        };
        let curve = |points: Vec<Point>| automation::Curve {
            param: gain.clone(),
            label: String::new(),
            points,
        };
        let slots = s.tracks[0].lane.slots.iter_mut().flatten().flatten();
        for (k, c) in slots.enumerate().filter(|(k, _)| k % 2 == 0) {
            let at = |t: u64| c.offset + c.len * t / 4;
            let points = vec![
                Point::new(at(0), 0.72, Shape::Linear),
                Point::new(at(1) + 5, 0.55 + 0.03 * k as f32, Shape::Hold),
                Point::new(at(3), 0.7, Shape::Curve(0.4)),
            ];
            c.curves.push(curve(points));
        }
        automation::store(
            &mut s,
            Owner::Bus(group),
            &gain,
            vec![
                Point::new(0, 0.72, Shape::Linear),
                Point::new(150_000, 0.6, Shape::Linear),
                Point::new(400_000, 0.7, Shape::Linear),
            ],
        )?;
        let what = format!("latent, seed {seed}");
        // Settings are read every 16 frames. A loop of no whole number of them
        // is cut differently in a print, and so are the last ones before its
        // end.
        let bound = (BLEND, if seed % 3 == 1 { 2e-2 } else { 4e-3 });
        assert_random_play_within(&mut s, &mut any, &what, bound)?;
    }
    Ok(())
}

/// Devices that follow the notes of their track hear those of a launched clip,
/// whether its audio is stored or played live, and behind a latency as well.
#[test]
fn devices_that_follow_notes_hear_what_is_launched() -> Result<()> {
    let set = |kind: Kind, list: &[(&str, f32)]| {
        let mut m = Module::new(kind);
        for (name, v) in list {
            let i = kind.specs().iter().position(|s| s.name == *name);
            m.params[i.unwrap()] = *v;
        }
        m
    };
    let follows = [
        set(Kind::Resonator, &[("Key track", 1.), ("Mix", 1.)]),
        set(Kind::Resonator, &[("Key track", 2.), ("Mix", 1.)]),
    ];
    for (n, device) in follows.into_iter().enumerate() {
        for live in [false, true] {
            for wait in [false, true] {
                let what = format!("{n} live {live} late {wait}");
                let mut s = full_stage()?;
                s.tracks.swap(0, if live { 0 } else { 2 });
                s.tracks.truncate(1);
                let mut modules = vec![device.clone()];
                if wait {
                    modules.insert(0, late());
                }
                s.tracks[0].lane.sound = patch(modules);
                s.tracks[0].lane.clips = (0..3)
                    .map(|k| Clip {
                        start: k * 2 * FULL,
                        ..clip(0, 2 * FULL)
                    })
                    .collect();
                let whole: Vec<f32> = render(&s)?.into_iter().step_by(2).collect();
                let end = whole.len() as u64;
                let mut rig = Rig::new(&s, 0, false)?;
                let tx = rig.tx.clone();
                rig.graph.open_with(Some((None, 0)), &tx);
                rig.run(end)?;
                for (n, (x, y)) in rig.heard.iter().zip(&whole).enumerate() {
                    assert!((x - y).abs() < 2e-4, "{what}, {n}: {x} {y}");
                }
                // The keys do matter, and so does which track they are on.
                let mut deaf = s.clone();
                let at = usize::from(wait);
                deaf.tracks[0].lane.sound.modules[at].params[2] = 0.;
                let other: Vec<f32> = render(&deaf)?.into_iter().step_by(2).collect();
                let apart = other.iter().zip(&whole).map(|(a, b)| (a - b).abs());
                assert!(apart.fold(0., f32::max) > 0.01, "{what}");
            }
        }
    }
    Ok(())
}
