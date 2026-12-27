// SPDX-License-Identifier: GPL-3.0-or-later
//! Modulators on everything that has an address.
use super::*;
use crate::audio::{
    modulation::{self, assign, Home, Input, Kind, Modulator},
    performance::Command,
};
use std::sync::mpsc;

const FULL: f32 = 1.;

/// Put a modulator on a track or bus.
fn add(s: &mut Session, owner: Owner, m: Modulator) -> Result<u16> {
    modulation::all_mut(s, owner).unwrap().add(m)
}
fn make(kind: Kind, set: &[(&str, f32)]) -> Modulator {
    Modulator::new(kind, Home::Track).with(set)
}
/// A macro that is all the way up.
fn full(s: &mut Session, owner: Owner) -> Result<u16> {
    add(s, owner, make(Kind::Macro, &[("Value", FULL)]))
}
fn render_with(
    s: &Session,
    frames: usize,
    mut act: impl FnMut(&mut Graph, usize),
) -> Result<Vec<f32>> {
    let mut g = Graph::new(s, 0, false)?;
    let (mut out, mut buf) = (vec![], [[0.; 2]; BLOCK]);
    for i in 0..frames.div_ceil(BLOCK) {
        act(&mut g, i);
        let n = g.block(&mut buf)?;
        out.extend(buf[..n].iter().flatten());
    }
    Ok(out)
}

#[test]
fn a_steady_modulator_sounds_like_the_control_moved_by_its_amount() -> Result<()> {
    let base = rich()?;
    let mut count = 0;
    let mut bad = vec![];
    for owner in owners(&base) {
        for param in list(&base, owner) {
            let info = info(&base, owner, &param).unwrap();
            if modulation::refusal(&base, owner, &param).is_some() {
                let mut s = base.clone();
                if modulation::all(&s, owner).is_none() {
                    continue;
                }
                let m = full(&mut s, owner)?;
                assert!(assign(&mut s, owner, m, 0, &param, 0.5).is_err());
                continue;
            }
            count += 1;
            if cfg!(debug_assertions) && count % 9 != 0 {
                continue;
            }
            let what = format!("{owner:?} {}", info.label());
            let now = read(&base, owner, &param).unwrap();
            let far = if info.scale.steps() > 0 { 0.6 } else { 0.35 };
            let by = if now > 0.5 { -far } else { far };
            let mut moved = base.clone();
            let m = full(&mut moved, owner)?;
            assign(&mut moved, owner, m, 0, &param, by)?;
            // The same place on a curve, which has a test of its own.
            let mut fixed = base.clone();
            let points = pts(&[(0, (now + by).clamp(0., 1.), LINE)]);
            store(&mut fixed, owner, &param, points)?;
            let error = apart(&render(&fixed)?, &render(&moved)?);
            if error > 1e-4 {
                bad.push(format!("{what}: {error}"));
            }
        }
    }
    assert!(count > 230, "{count}");
    assert!(bad.is_empty(), "{bad:#?}");
    Ok(())
}

#[test]
fn modulation_behind_a_latency_acts_on_the_sound_it_belongs_to() -> Result<()> {
    use sound::{Kind as Device, Module};
    let level = Param::Module {
        module: 9,
        kind: Device::Gain,
        param: 0,
    };
    let build = |late: bool, bus: bool| -> Result<Session> {
        let mut s = steady(24_000)?;
        let mut gain = Module::new(Device::Gain);
        gain.id = 9;
        let mut patch = sound::Patch {
            enabled: true,
            modules: vec![gain],
            ..Default::default()
        };
        if late {
            let mut pitch = Module::new(Device::PitchPlus);
            let at = pitch.kind.specs().iter().position(|s| s.name == "Pitch");
            pitch.params[at.unwrap()] = 0.;
            pitch.id = 4;
            patch.modules.insert(0, pitch);
            assert_eq!(patch.latency(), 2048);
        }
        let owner = if bus {
            let id = s.routing.add("Group")?;
            s.tracks[0].lane.routing.output = routing::Output::Bus(id);
            s.routing.buses[0].effects = patch;
            Owner::Bus(id)
        } else {
            s.tracks[0].lane.sound = patch;
            TRACK
        };
        let lfo = add(&mut s, owner, make(Kind::Lfo, &[("Rate", 7.)]))?;
        assign(&mut s, owner, lfo, 0, &level, -0.2)?;
        assign(&mut s, owner, lfo, 0, &Param::Volume, 0.2)?;
        assign(&mut s, owner, lfo, 0, &Param::Balance, 0.3)?;
        Ok(s)
    };
    for bus in [false, true] {
        let (a, b) = (render(&build(false, bus)?)?, render(&build(true, bus)?)?);
        // The first moments differ, as the pitch device has nothing to go by.
        let d = apart(&a[9000..], &b[9000..a.len()]);
        assert!(d < 3e-3, "{bus}: {d}");
        assert!(step(&left(&a)) > 1e-5);
    }
    Ok(())
}

/// What an LFO on the volume gives at a frame: a straight line from tick to
/// tick, which arrives at the end of each.
fn wave(hz: f64, frame: u64) -> f64 {
    let at =
        |tick: u64| (tick as f64 * TICK as f64 * hz / RATE as f64 * std::f64::consts::TAU).sin();
    let (tick, part) = (frame / TICK, (frame % TICK + 1) as f64 / TICK as f64);
    let before = at(tick.saturating_sub(1));
    before + (at(tick) - before) * part
}

#[test]
fn an_lfo_is_on_its_frame_from_anywhere_in_the_song() -> Result<()> {
    let mut s = steady(24_000)?;
    s.tracks[0].lane.volume = 1.;
    let lfo = add(&mut s, TRACK, make(Kind::Lfo, &[("Rate", 7.)]))?;
    assign(&mut s, TRACK, lfo, 0, &Param::Volume, 0.25)?;
    let out = left(&render(&s)?);
    for (i, y) in out.iter().enumerate() {
        let gain = 2. * (0.5 + 0.25 * wave(7., i as u64));
        assert!((*y as f64 - 0.5 * gain).abs() < 1e-5, "{i}: {y}");
    }
    // Playback from the middle, and around a loop, has the same at each place.
    for start in [5000, 5008, 12_001] {
        let mut g = Graph::new(&s, start, false)?;
        let mut buf = [[0.; 2]; BLOCK];
        g.block(&mut buf)?;
        // The first tick has no line leading to it.
        for (i, f) in buf.iter().enumerate().skip(32) {
            let d = (f[0] - out[start as usize + i]).abs();
            assert!(d < 1e-5, "{start} + {i}: {d}");
        }
    }
    s.cycle = Some((1000, 6000));
    let mut g = Graph::new(&s, 1000, true)?;
    let mut buf = [[0.; 2]; BLOCK];
    for block in 0..60 {
        g.block(&mut buf)?;
        for (i, f) in buf.iter().enumerate() {
            let at = (block * BLOCK + i) % 5000;
            if at > 32 {
                assert!((f[0] - out[1000 + at]).abs() < 1e-5, "{block} {i}");
            }
        }
    }
    Ok(())
}
#[test]
fn modulation_adds_to_the_curve_and_stays_in_range() -> Result<()> {
    let mut s = steady(LEN)?;
    store(
        &mut s,
        TRACK,
        &Param::Volume,
        pts(&[(0, 0.2, LINE), (4000, 0.6, LINE)]),
    )?;
    let (a, b) = (full(&mut s, TRACK)?, full(&mut s, TRACK)?);
    assign(&mut s, TRACK, a, 0, &Param::Volume, 0.3)?;
    let second = assign(&mut s, TRACK, b, 0, &Param::Volume, -0.1)?;
    let check = |s: &Session, add: f32| -> Result<()> {
        for (i, y) in left(&render(s)?).iter().enumerate() {
            let curve = 0.2 + 0.4 * (i as f32 / 4000.).min(1.);
            let want = (curve + add).clamp(0., 1.);
            assert!((y - want).abs() < 1e-5, "{i}: {y} for {want}");
        }
        Ok(())
    };
    check(&s, 0.2)?;
    // The sum is held at the ends of the range.
    let mut more = s.clone();
    modulation::all_mut(&mut more, TRACK).unwrap().list[0].routes[0].amount = 1.;
    check(&more, 0.9)?;
    // A route or modulator that is switched off does nothing.
    let all = |s: &mut Session| modulation::all_mut(s, TRACK).unwrap().clone();
    let mut off = s.clone();
    let list = &mut modulation::all_mut(&mut off, TRACK).unwrap().list;
    list[1].routes[0].on = false;
    check(&off, 0.3)?;
    let list = &mut modulation::all_mut(&mut off, TRACK).unwrap().list;
    list[0].on = false;
    check(&off, 0.)?;
    assert_eq!(
        all(&mut s).get(b).unwrap().route(second).unwrap().amount,
        -0.1
    );
    Ok(())
}
#[test]
fn modulators_move_each_other_and_the_amounts_of_routes() -> Result<()> {
    let mut s = steady(LEN)?;
    let volume = read(&s, TRACK, &Param::Volume).unwrap();
    assert_eq!(volume, 0.5);
    let a = full(&mut s, TRACK)?;
    let b = add(&mut s, TRACK, make(Kind::Macro, &[("Value", 0.2)]))?;
    let c = add(&mut s, TRACK, make(Kind::Macro, &[("Value", 0.5)]))?;
    let route = assign(&mut s, TRACK, b, 0, &Param::Volume, 0.1)?;
    let value = Param::Modulator {
        modulator: b,
        kind: Kind::Macro,
        param: 0,
    };
    let amount = Param::Route {
        modulator: b,
        route,
    };
    // The value of `b` rises to 0.7, and its amount, from 0.1 of -1 to 1, by
    // a quarter of that range.
    assign(&mut s, TRACK, a, 0, &value, 0.5)?;
    assign(&mut s, TRACK, c, 0, &amount, 0.5)?;
    let out = left(&render(&s)?);
    let want = 0.5 + 0.7 * (0.1 + 2. * 0.25);
    assert!((out[5000] - want).abs() < 1e-5, "{}", out[5000]);
    assert!(assign(&mut s, TRACK, b, 0, &value, 0.5).is_err());
    // Both are parameters like any other: they have names and curves.
    let named = info(&s, TRACK, &amount).unwrap().label();
    assert_eq!(named, "Macro 2 amount • Mixer • Volume");
    store(
        &mut s,
        TRACK,
        &value,
        pts(&[(0, 0., LINE), (4000, 0.4, LINE)]),
    )?;
    store(&mut s, TRACK, &amount, pts(&[(0, 0.5, LINE)]))?;
    let out = left(&render(&s)?);
    let want = 0.5 + (0.5 + 0.2) * 0.5;
    assert!((out[2015] - want).abs() < 2e-3, "{} {want}", out[2015]);
    // Maths take two of them in.
    let mut s = steady(LEN)?;
    let a = add(&mut s, TRACK, make(Kind::Macro, &[("Value", 0.5)]))?;
    let b = add(&mut s, TRACK, make(Kind::Macro, &[("Value", 0.6)]))?;
    let m = add(&mut s, TRACK, make(Kind::Maths, &[("Operation", 1.)]))?;
    let all = modulation::all_mut(&mut s, TRACK).unwrap();
    for (i, id) in [a, b].into_iter().enumerate() {
        let input = Input {
            modulator: id,
            output: 0,
        };
        all.wire(m, i, Some(input))?;
    }
    assign(&mut s, TRACK, m, 0, &Param::Volume, 1.)?;
    assert!((left(&render(&s)?)[5000] - 0.8).abs() < 1e-5);
    Ok(())
}
#[test]
fn followers_hear_their_device_and_other_tracks_one_block_later() -> Result<()> {
    // Silence, then a steady level.
    let from = 2000usize;
    let mut s = steady(LEN)?;
    s.tracks[0] = sound(LEN, |n| if n < 2000 { [0.; 2] } else { [0.5, 0.25] })?;
    s.tracks.push(sound(LEN, |_| [0.25, 0.25])?);
    let mut follower = make(
        Kind::Follower,
        &[("Listen to", 1.), ("Attack", 0.1), ("Release", 1.)],
    );
    follower.key = match routing::track_key(&mut s, 0)? {
        routing::Key::Track(id) => id,
        _ => unreachable!(),
    };
    let other = Owner::Track(1);
    let m = add(&mut s, other, follower)?;
    assign(&mut s, other, m, 0, &Param::Volume, -0.5)?;
    s.tracks[0].lane.volume = 1.;
    let heard = |s: &Session| -> Result<Vec<f32>> {
        let mut g = Graph::new(s, 0, false)?;
        let (mut out, mut buf) = (vec![], [[0.; 2]; BLOCK]);
        while g.block(&mut buf)? > 0 {
            out.extend(g.router.as_ref().unwrap().track(1).iter().step_by(2));
        }
        Ok(out)
    };
    let out = heard(&s)?;
    assert!((out[from + BLOCK - 1] - 0.25).abs() < 1e-6);
    // Within a millisecond it is halfway down, as the key is at a half.
    assert!(
        (out[from + BLOCK + 64] - 0.125).abs() < 2e-3,
        "{}",
        out[from + BLOCK + 64]
    );
    // A track that is gone is silent, and stops nothing.
    let mut alone = s.clone();
    alone.tracks[0].lane.routing.id = 0;
    assert!(heard(&alone)?.iter().all(|x| (x - 0.25).abs() < 1e-6));
    // Its own sound comes after the same time.
    for home in [Home::Track, Home::Module(7)] {
        let mut s = steady(LEN)?;
        s.tracks[0] = sound(LEN, |n| if n < 2000 { [0.1; 2] } else { [0.5, 0.25] })?;
        let mut gain = sound::Module::new(sound::Kind::Gain);
        gain.id = 7;
        s.tracks[0].lane.sound.modules = vec![gain];
        s.tracks[0].lane.sound.enabled = true;
        let mut follower = make(Kind::Follower, &[("Attack", 0.1), ("Release", 1.)]);
        follower.home = home;
        let m = add(&mut s, TRACK, follower)?;
        assign(&mut s, TRACK, m, 0, &Param::Volume, -0.5)?;
        let out = left(&render(&s)?);
        assert!((out[from - 1] - 0.09).abs() < 1e-3, "{}", out[from - 1]);
        let late = out[from + BLOCK - 1];
        assert!((late - 0.45).abs() < 1e-3, "{home:?} {late}");
        let there = out[from + BLOCK + 64];
        assert!((there - 0.25).abs() < 3e-3, "{home:?} {there}");
    }
    Ok(())
}

/// Every kind of modulator, on a good part of everything.
pub(super) fn swarm(mut s: Session, most: usize) -> Result<Session> {
    let key = match routing::track_key(&mut s, 2)? {
        routing::Key::Track(id) => id,
        _ => unreachable!(),
    };
    for (n, owner) in owners(&s).into_iter().enumerate() {
        if modulation::all(&s, owner).is_none() {
            continue;
        }
        let params: Vec<_> = list(&s, owner)
            .into_iter()
            .filter(|p| modulation::refusal(&s, owner, p).is_none())
            // Feedback and gain build up; the rest is plenty.
            .filter(|p| !matches!(p, Param::Mute))
            .collect();
        let mut ids = vec![];
        for kind in Kind::ALL {
            let mut m = make(kind, &[]);
            let mut set = |name: &str, v: f32| {
                m = std::mem::replace(&mut m, make(kind, &[])).with(&[(name, v)]);
            };
            match kind {
                Kind::Lfo => {
                    set("Rate", 9. + n as f32);
                    set("Shape", (n % 7) as f32);
                }
                Kind::Steps => {
                    set("Glide", 0.3);
                    for k in 1..=16 {
                        set(&format!("Step {k}"), (k * 5 % 11) as f32 / 10.);
                    }
                }
                Kind::Random => set("Rate", 21.),
                Kind::Macro => set("Value", 0.4),
                Kind::Pad => set("Up", 0.8),
                Kind::Adsr | Kind::Ahdsr => set("Decay", 40.),
                Kind::Stages => {
                    set("Loop", 1.);
                    set("1 Time", 9.);
                    set("2 Time", 20.);
                    set("3 Time", 12.);
                }
                Kind::Maths => set("Blend", 0.3),
                _ => {}
            }
            if kind == Kind::Follower && n % 2 == 0 {
                m = m.with(&[("Listen to", 1.)]);
                m.key = key;
            }
            ids.push(add(&mut s, owner, m)?);
        }
        let all = modulation::all_mut(&mut s, owner).unwrap();
        for (i, from) in [ids[0], ids[1]].into_iter().enumerate() {
            let input = Input {
                modulator: from,
                output: 0,
            };
            all.wire(ids[15], i, Some(input))?;
        }
        let step = (params.len() / most).max(1);
        for (i, p) in params.iter().step_by(step).enumerate() {
            let id = ids[(i + n) % ids.len()];
            let amount = [0.1, -0.15, 0.2][i % 3];
            assign(&mut s, owner, id, 0, p, amount)?;
        }
        // Some of them move others, and some amounts.
        let rate = modulation::all(&s, owner)
            .unwrap()
            .get(ids[5])
            .unwrap()
            .address(1);
        assign(&mut s, owner, ids[0], 0, &rate, 0.1)?;
        let routes = &modulation::all(&s, owner)
            .unwrap()
            .get(ids[0])
            .unwrap()
            .routes;
        let amount = Param::Route {
            modulator: ids[0],
            route: routes[0].id,
        };
        assign(&mut s, owner, ids[7], 0, &amount, 0.2)?;
    }
    Ok(s)
}
#[test]
fn a_project_full_of_modulators_plays_as_it_is_exported() -> Result<()> {
    let s = swarm(busy()?, 60)?;
    let count: usize = owners(&s)
        .iter()
        .filter_map(|o| modulation::all(&s, *o))
        .flat_map(|all| &all.list)
        .map(|m| m.routes.len())
        .sum();
    assert!(count > 300, "{count}");
    let dir = tempdir()?;
    let path = dir.path().join("swarm.tcs");
    s.save(&path, false)?;
    let open = Session::open(&path)?;
    for owner in owners(&s) {
        assert_eq!(modulation::all(&s, owner), modulation::all(&open, owner));
    }
    let s = open;
    let mix = render(&s)?;
    assert!(mix.iter().all(|x| x.is_finite()));
    assert!(mix.iter().any(|x| x.abs() > 0.05));
    let calm = render(&busy()?)?;
    assert!(apart(&mix, &calm) > 0.05, "nothing moved");
    // Something moves how much of the cues is blended in, which is no part of
    // the mix.
    let (mut p, mut ear) = Playback::simulated_mix(&s, 0, false)?;
    let mut heard: Vec<Frame> = vec![];
    while heard.len() < mix.len() / 2 {
        ear.waits(256);
        heard.extend(ear.frames(256));
    }
    heard.truncate(mix.len() / 2);
    p.stop()?;
    let limited: Vec<_> = mix.iter().map(|x| x.clamp(-1., 1.)).collect();
    same(heard.as_flattened(), &limited);
    let file = dir.path().join("mix.wav");
    export(&s, &file)?;
    same(&wav(&file)?, &mix);
    let stems = dir.path().join("all.stems");
    export(&s, &stems)?;
    let mut sum = vec![0f32; mix.len()];
    for entry in std::fs::read_dir(&stems)? {
        let path = entry?.path();
        if path.is_file() {
            sum.iter_mut().zip(wav(&path)?).for_each(|(a, x)| *a += x);
        }
    }
    assert!(apart(&sum, &mix) < 2e-5, "{}", apart(&sum, &mix));
    Ok(())
}
#[test]
fn launched_clips_are_modulated_as_in_the_arrangement() -> Result<()> {
    let s = swarm(rich()?, 40)?;
    let mix = render(&s)?;
    let mut live = s.clone();
    for t in &mut live.tracks {
        t.lane.slots = Some(vec![Some(t.lane.clips[0].clone())]);
    }
    live.set_launch_quantum(session::launcher::Quantum::Off);
    let (tx, _rx) = mpsc::channel();
    let mut g = Graph::new(&live, 0, false)?;
    g.open_with(Some((None, 0)), &tx);
    let (mut out, mut buf) = (vec![], [[0.; 2]; BLOCK]);
    for _ in 0..LEN as usize / BLOCK {
        let n = g.block(&mut buf)?;
        out.extend_from_slice(buf[..n].as_flattened());
    }
    let d = apart(&out, &mix[..out.len()]);
    assert!(d < 1e-6, "{d}");
    // And back again, as it goes on.
    g.command(Command::Return(None), &tx);
    Ok(())
}
#[test]
fn an_edit_of_something_else_does_not_disturb_what_moves() -> Result<()> {
    let mut s = steady(48_000)?;
    for (kind, set) in [
        (Kind::Lfo, ("Rate", 3.)),
        (Kind::Random, ("Smooth", 0.5)),
        (Kind::Follower, ("Attack", 200.)),
        (Kind::Maths, ("Operation", 6.)),
    ] {
        let m = add(&mut s, TRACK, make(kind, &[set]))?;
        assign(&mut s, TRACK, m, 0, &Param::Volume, 0.1)?;
        assign(&mut s, TRACK, m, 0, &Param::Pan, 0.1)?;
    }
    let input = Input {
        modulator: 1,
        output: 0,
    };
    modulation::all_mut(&mut s, TRACK)
        .unwrap()
        .wire(4, 0, Some(input))?;
    let plain = render_with(&s, 24_000, |_, _| {})?;
    let edited = render_with(&s, 24_000, |g, i| {
        if i % 20 == 7 {
            let mut next = Box::new(Graph::new(&s, 0, false).unwrap());
            next.adopt(g);
            next.cursor.seek(g.cursor.position()).unwrap();
            if let (Some(a), Some(b)) = (&mut next.router, &mut g.router) {
                a.adopt(b);
            }
            next.inherit(g);
            *g = *next;
        }
    })?;
    let d = apart(&plain, &edited);
    assert!(d < 1e-5, "{d}");
    // One that is added, or taken away, comes and goes without a step.
    let mut more = s.clone();
    let m = full(&mut more, TRACK)?;
    assign(&mut more, TRACK, m, 0, &Param::Volume, -0.3)?;
    let mut bare = s.clone();
    bare.tracks[0].lane.modulation = Default::default();
    // The volume keeps a line of its own.
    store(&mut bare, TRACK, &Param::Volume, vec![])?;
    for other in [more, bare] {
        let out = render_with(&s, 24_000, |g, i| {
            if i == 30 {
                let mut next = Box::new(Graph::new(&other, 0, false).unwrap());
                next.adopt(g);
                next.cursor.seek(g.cursor.position()).unwrap();
                if let (Some(a), Some(b)) = (&mut next.router, &mut g.router) {
                    a.adopt(b);
                }
                next.inherit(g);
                *g = *next;
            }
        })?;
        assert!(apart(&out, &plain) > 0.05);
        let worst = step(&left(&out));
        assert!(worst < 2e-3, "{worst}");
    }
    Ok(())
}
#[test]
fn followers_on_a_bus_hear_on_after_an_edit() -> Result<()> {
    let mut s = steady(48_000)?;
    let id = s.routing.add("Group")?;
    let bus = Owner::Bus(id);
    s.tracks[0].lane.routing.output = routing::Output::Bus(id);
    let mut gain = sound::Module::new(sound::Kind::Gain);
    gain.id = 3;
    s.routing.buses[0].effects.modules = vec![gain];
    s.routing.buses[0].effects.enabled = true;
    let mut follower = make(Kind::Follower, &[]);
    follower.home = Home::Module(3);
    let m = add(&mut s, bus, follower)?;
    assign(&mut s, bus, m, 0, &Param::Volume, -0.3)?;
    let run = |edit: bool| {
        render_with(&s, 24_000, |g, i| {
            if edit && i == 20 {
                let mut next = Box::new(Graph::new(&s, 0, false).unwrap());
                next.adopt(g);
                next.cursor.seek(g.cursor.position()).unwrap();
                if let (Some(a), Some(b)) = (&mut next.router, &mut g.router) {
                    a.adopt(b);
                }
                next.inherit(g);
                *g = *next;
            }
        })
    };
    let (plain, edited) = (run(false)?, run(true)?);
    assert!(
        (plain[40_000] - 0.5 * (1. - 0.3)).abs() < 2e-3,
        "{}",
        plain[40_000]
    );
    let d = apart(&plain, &edited);
    assert!(d < 1e-4, "{d}");
    Ok(())
}
#[test]
fn settings_and_amounts_move_while_playing_without_a_step() -> Result<()> {
    let mut s = steady(48_000)?;
    let m = add(&mut s, TRACK, make(Kind::Macro, &[]))?;
    let route = assign(&mut s, TRACK, m, 0, &Param::Volume, 0.5)?;
    let value = modulation::all(&s, TRACK).unwrap().list[0].address(0);
    let amount = Param::Route {
        modulator: m,
        route,
    };
    let out = render_with(&s, 24_000, |g, i| match i {
        10 => g.tweak(TRACK, &value, 1.),
        // From a half up to a half down.
        40 => g.tweak(TRACK, &amount, 0.25),
        _ => {}
    })?;
    let out = left(&out);
    let at = |block: usize| out[block * BLOCK - 1];
    for (block, want) in [(10, 0.5), (39, 1.), (80, 0.)] {
        assert!(
            (at(block) - want * 1.).abs() < 1e-5,
            "{block}: {}",
            at(block)
        );
    }
    assert!(step(&out) < 4e-3, "{}", step(&out));
    // Only what differs is sent, and a change of another sort is none.
    let mut next = s.clone();
    write(&mut next, TRACK, &value, 0.3)?;
    let changes = Playback::changes(&s, &next, TRACK).unwrap();
    assert_eq!(changes, [(value, 0.3)]);
    full(&mut next, TRACK)?;
    assert!(Playback::changes(&s, &next, TRACK).is_none());
    Ok(())
}
#[test]
fn projects_without_modulators_keep_their_format_and_sound() -> Result<()> {
    let s = busy()?;
    let lane = serde_json::to_string(&s.tracks[1].lane)?;
    let buses = serde_json::to_string(&s.routing)?;
    // What an earlier build wrote has nothing of this in it, and opens.
    assert!(!lane.contains("modulat") && !buses.contains("modulation"));
    let back: Lane = serde_json::from_str(&lane)?;
    assert!(back.modulation.is_empty() && back == s.tracks[1].lane);
    // An empty row costs nothing: there is no engine at all.
    let mut with = s.clone();
    let m = full(&mut with, TRACK)?;
    modulation::all_mut(&mut with, TRACK).unwrap().remove(m);
    let g = Graph::new(&with, 0, false)?;
    assert!(g.sources.iter().all(|s| s.modulation.is_none()));
    same(&render(&with)?, &render(&s)?);
    Ok(())
}
#[test]
fn a_bounce_prints_modulation_and_takes_that_of_the_strip_along() -> Result<()> {
    let mut s = steady(24_000)?;
    let lfo = add(&mut s, TRACK, make(Kind::Lfo, &[("Rate", 5.)]))?;
    let depth = add(&mut s, TRACK, make(Kind::Lfo, &[("Rate", 1.)]))?;
    let idle = add(&mut s, TRACK, make(Kind::Lfo, &[]))?;
    assign(&mut s, TRACK, lfo, 0, &Param::Volume, 0.2)?;
    assign(&mut s, TRACK, lfo, 0, &Param::Gain, 0.2)?;
    assign(&mut s, TRACK, idle, 0, &Param::Pan, 0.3)?;
    let amount = Param::Route {
        modulator: lfo,
        route: 1,
    };
    assign(&mut s, TRACK, depth, 0, &amount, 0.1)?;
    let mix = render(&s)?;
    let printed = mastering::bounce(&s, 0)?;
    let kept = &printed.lane.modulation;
    assert_eq!(
        kept.list.iter().map(|m| m.id).collect::<Vec<_>>(),
        [lfo, depth]
    );
    assert_eq!(kept.get(lfo).unwrap().routes.len(), 1);
    // Curves of what was taken along come with it.
    let rate = kept.get(lfo).unwrap().address(2);
    let other = modulation::all(&s, TRACK)
        .unwrap()
        .get(idle)
        .unwrap()
        .address(2);
    let mut curved = s.clone();
    for p in [&rate, &other] {
        store(&mut curved, TRACK, p, pts(&[(0, 0.5, LINE)]))?;
    }
    let taken = mastering::bounce(&curved, 0)?.lane.curves;
    assert_eq!(taken.iter().map(|c| &c.param).collect::<Vec<_>>(), [&rate]);
    let mut after = s.clone();
    after.tracks = vec![printed];
    let d = apart(&render(&after)?, &mix);
    assert!(d < 1e-5, "{d}");
    Ok(())
}
/// Seconds this thread has spent working. Other work on the machine does not
/// count.
pub(super) fn worked() -> f64 {
    let text = std::fs::read_to_string("/proc/thread-self/schedstat").unwrap_or_default();
    let spent = text.split(' ').next().and_then(|x| x.parse::<f64>().ok());
    spent.unwrap_or(0.) / 1e9
}
/// 200 modulators with 1000 routes over 20 tracks.
pub(super) fn crowd() -> Result<Session> {
    let mut s = Session {
        master: 0.2,
        ..Session::default()
    };
    for i in 0..20 {
        let mut t = sound(96_000, |n| [noise(n + i * 99), noise(n + i * 7)])?;
        t.lane.chain = [Fx::Drive, Fx::Filter, Fx::Delay].map(Device::new).into();
        let p = &mut t.lane.sound;
        p.enabled = true;
        for kind in [
            sound::Kind::Eq,
            sound::Kind::Compressor,
            sound::Kind::Phaser,
            sound::Kind::Lowpass,
        ] {
            p.insert(p.len().checked_sub(1), sound::Module::new(kind))?;
        }
        s.tracks.push(t);
    }
    for i in 0..20 {
        let owner = Owner::Track(i);
        let params: Vec<_> = list(&s, owner)
            .into_iter()
            .filter(|p| modulation::refusal(&s, owner, p).is_none())
            // A moving send gives each track a room of its own, and that would
            // be all that is measured.
            .filter(|p| !matches!(p, Param::Mute | Param::Room))
            .collect();
        for k in 0..10 {
            let kind = [
                Kind::Lfo,
                Kind::Steps,
                Kind::Random,
                Kind::Follower,
                Kind::Macro,
            ][k % 5];
            let id = add(&mut s, owner, make(kind, &[]))?;
            for r in 0..5 {
                let p = &params[(k * 5 + r) % params.len()];
                assign(&mut s, owner, id, 0, p, 0.05)?;
            }
        }
    }
    Ok(s)
}
#[test]
fn two_hundred_modulators_run_without_allocating() -> Result<()> {
    let s = crowd()?;
    let all = || s.tracks.iter().flat_map(|t| &t.lane.modulation.list);
    let routes: usize = all().map(|m| m.routes.len()).sum();
    assert_eq!((all().count(), routes), (200, 1000));
    let run = |s: &Session, blocks: usize| -> Result<(u64, f64)> {
        let mut g = Graph::new(s, 0, true)?;
        let mut out = [[0.; 2]; BLOCK];
        for _ in 0..20 {
            g.block(&mut out)?;
        }
        let mut result = Ok(0);
        let begun = worked();
        let count = crate::audio::device_tests::allocations(|| {
            for _ in 0..blocks {
                result = g.block(&mut out);
            }
        });
        assert_eq!(result?, BLOCK);
        let seconds = (blocks * BLOCK) as f64 / RATE as f64;
        Ok((count, seconds / (worked() - begun)))
    };
    let blocks = if cfg!(debug_assertions) { 40 } else { 600 };
    let (count, speed) = run(&s, blocks)?;
    assert_eq!(count, 0);
    // The same parameters on flat curves, to see what the modulators add.
    let mut curves = s.clone();
    let mut bare = s.clone();
    for i in 0..20 {
        let owner = Owner::Track(i);
        for m in s.tracks[i].lane.modulation.list.clone() {
            for r in m.routes {
                let v = read(&s, owner, &r.to).unwrap();
                store(&mut curves, owner, &r.to, pts(&[(0, v, LINE)]))?;
            }
        }
        curves.tracks[i].lane.modulation = Default::default();
        bare.tracks[i].lane.modulation = Default::default();
    }
    // What working the modulators out takes on its own.
    let mut g = Graph::new(&s, 0, true)?;
    let section = s.section(0);
    let begun = worked();
    for b in 0..blocks as u64 {
        let span = (b * BLOCK as u64, (b + 1) * BLOCK as u64);
        for m in g.sources.iter_mut().filter_map(|s| s.modulation.as_mut()) {
            m.run(span, 0, &section, (&[], &[]), false);
        }
    }
    let share = (worked() - begun) * RATE as f64 / (blocks * BLOCK) as f64;
    let (_, flat) = run(&curves, blocks)?;
    let (_, plain) = run(&bare, blocks)?;
    println!(
        "200 modulators, 1000 routes, 20 tracks: {speed:.1} times real time. \
         Working the modulators out takes {:.1}% of a core. Flat curves instead of \
         them: {flat:.1}. Nothing moving: {plain:.1}",
        share * 100.
    );
    Ok(())
}

/// A controller of an instrument outside is a parameter like any other.
#[test]
fn modulators_reach_controllers_of_instruments_outside() -> Result<()> {
    use crate::audio::{midiout::What, performance::Board};
    let mut seq = Sequence::new(120, 1);
    seq.notes = vec![Note {
        tick: 0,
        key: 60,
        len: 1900,
        velocity: 90,
        expression: Default::default(),
        ops: Default::default(),
    }];
    let t = session::sequence_track("Outside".into(), seq, Voice::Saw, 0, &[])?;
    let mut s = Session {
        tracks: vec![t],
        ..Session::default()
    };
    s.tracks[0].lane.midi.output = Some(session::control::Output {
        controls: vec![(74, 64)],
        ..Default::default()
    });
    let to = Param::Control(74);
    let lfo = add(&mut s, TRACK, make(Kind::Lfo, &[("Rate", 2.)]))?;
    assign(&mut s, TRACK, lfo, 0, &to, 0.25)?;
    let velocity = add(&mut s, TRACK, make(Kind::Velocity, &[]))?;
    assign(&mut s, TRACK, velocity, 0, &to, 0.1)?;
    let mut g = Graph::new(&s, 0, false)?;
    let (board, mut out) = (Board::default(), [[0.; 2]; BLOCK]);
    let mut sent = vec![];
    for _ in 0..24_000 / BLOCK {
        g.block(&mut out)?;
        board.collect(&mut g);
        for p in board.pulses() {
            if let What::Control { cc: 74, value } = p.what {
                sent.push(value as f32);
            }
        }
    }
    // Around 64 and what the velocity adds, a quarter of the range each way.
    let (low, high) = sent
        .iter()
        .fold((127f32, 0f32), |m, v| (m.0.min(*v), m.1.max(*v)));
    let middle = 64. + 0.1 * 127. * 90. / 127.;
    assert!((high - middle - 32.).abs() < 2., "{low} {high}");
    assert!((low - middle + 32.).abs() < 2., "{low} {high}");
    Ok(())
}
/// The same crowd shared between threads, by the clock on the wall:
/// `cargo test --release how_fast_threads_play -- --ignored --nocapture`
#[test]
#[ignore = "measures the machine"]
fn how_fast_threads_play_a_crowd_of_modulators() -> Result<()> {
    let s = crowd()?;
    let mut mix = None;
    for threads in [1, 2, 4, 8] {
        let mut best = 0f64;
        for _ in 0..3 {
            let mut g = Graph::new(&s, 0, true)?;
            g.pool = crate::audio::pool::Pool::offline(threads);
            let mut out = [[0.; 2]; BLOCK];
            let (mut frames, mut sum) = (0, 0u64);
            let began = std::time::Instant::now();
            while frames < RATE as usize * 4 {
                frames += g.block(&mut out)?;
                for x in out.as_flattened() {
                    sum = sum.rotate_left(5) ^ u64::from(x.to_bits());
                }
            }
            let speed = frames as f64 / RATE as f64 / began.elapsed().as_secs_f64();
            best = best.max(speed);
            assert_eq!(*mix.get_or_insert(sum), sum, "{threads} threads");
        }
        println!(
            "200 modulators, 1000 routes, 20 tracks, {threads} threads: {best:.2} times real time"
        );
    }
    Ok(())
}

/// A curve or a hand gives the value, modulators add to it, and the sum stays
/// within the range, on every sound device and on nodes of a patch.
#[test]
fn curves_hands_and_modulators_agree_on_every_device() -> Result<()> {
    let mut places: Vec<(Session, Param)> = vec![];
    let every = if cfg!(debug_assertions) { 9 } else { 1 };
    for (i, kind) in sound::Kind::ALL.into_iter().enumerate() {
        let mut s = Session {
            master: 1.,
            tracks: vec![sound(LEN, |n| [noise(n), noise(n + 77)])?],
            ..Session::default()
        };
        let p = &mut s.tracks[0].lane.sound;
        p.enabled = true;
        p.insert(None, sound::Module::new(kind))?;
        let all: Vec<_> = list(&s, TRACK)
            .into_iter()
            .filter(|p| matches!(p, Param::Module { .. }))
            .filter(|p| modulation::refusal(&s, TRACK, p).is_none())
            .filter(|p| info(&s, TRACK, p).unwrap().scale.steps() == 0)
            .collect();
        places.extend(
            all.into_iter()
                .skip(i % every)
                .step_by(every)
                .map(|p| (s.clone(), p)),
        );
    }
    let mut patched = steady(LEN)?;
    patched.tracks[0].lane.modular = modular::Patch::preset(20);
    patched.tracks[0].lane.modular.enabled = true;
    let nodes: Vec<_> = list(&patched, TRACK)
        .into_iter()
        .filter(|p| matches!(p, Param::Node { .. }))
        .filter(|p| modulation::refusal(&patched, TRACK, p).is_none())
        .filter(|p| info(&patched, TRACK, p).unwrap().scale.steps() == 0)
        .collect();
    places.extend(
        nodes
            .into_iter()
            .step_by(every)
            .map(|p| (patched.clone(), p)),
    );
    assert!(places.len() > 300 / every, "{}", places.len());
    let mut bad = vec![];
    for (base, param) in places {
        for (value, by) in [(0.4f32, 0.25f32), (0.8, 0.5)] {
            let mut moved = base.clone();
            store(&mut moved, TRACK, &param, pts(&[(0, value, LINE)]))?;
            let m = full(&mut moved, TRACK)?;
            assign(&mut moved, TRACK, m, 0, &param, by)?;
            let mut fixed = base.clone();
            let sum = pts(&[(0, (value + by).min(1.), LINE)]);
            store(&mut fixed, TRACK, &param, sum)?;
            let error = apart(&render(&fixed)?, &render(&moved)?);
            // The same under a hand, whatever the curve says meanwhile.
            let hold = |s: &Session, v: f32| {
                render_with(s, LEN as usize, |g, i| {
                    if i == 0 {
                        g.line(TRACK, &param, |l| l.touch(Some(v)));
                    }
                })
            };
            let held = apart(&hold(&fixed, (0.3 + by).min(1.))?, &hold(&moved, 0.3)?);
            if error > 1e-4 || held > 1e-4 {
                let what = info(&base, TRACK, &param).unwrap().label();
                bad.push(format!("{what} {value}: {error} {held}"));
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
    Ok(())
}
/// Nor do they on the threads that help, with followers across tracks and
/// modulators on a bus.
#[test]
fn threads_that_help_do_not_allocate_for_modulators_either() -> Result<()> {
    let mut s = crowd()?;
    let bus = s.routing.add("Group")?;
    let key = match routing::track_key(&mut s, 3)? {
        routing::Key::Track(id) => id,
        _ => unreachable!(),
    };
    for (i, t) in s.tracks.iter_mut().enumerate() {
        if i % 2 == 0 {
            t.lane.routing.output = routing::Output::Bus(bus);
        }
        for m in &mut t.lane.modulation.list {
            if m.kind == Kind::Follower {
                (m.params[0], m.key) = (1., key);
            }
        }
    }
    let owner = Owner::Bus(bus);
    let lfo = add(&mut s, owner, make(Kind::Lfo, &[]))?;
    assign(&mut s, owner, lfo, 0, &Param::Volume, 0.2)?;
    let mut g = Graph::new(&s, 0, true)?;
    g.pool = crate::audio::pool::Pool::offline(4);
    let mut out = [[0.; 2]; BLOCK];
    let mut run = |g: &mut Graph, blocks: usize| -> Result<u64> {
        for _ in 0..blocks {
            g.block(&mut out)?;
        }
        Ok(std::mem::take(g.plan.allocated.get_mut()))
    };
    // Files are read into memory that is there from the first time on.
    run(&mut g, 20)?;
    assert_eq!(
        run(&mut g, if cfg!(debug_assertions) { 20 } else { 200 })?,
        0
    );
    Ok(())
}
