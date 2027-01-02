// SPDX-License-Identifier: GPL-3.0-or-later
//! Plug-ins, receivers and keys in the loop of a delay, in a whole mix: on
//! their frames, on any number of threads, and while the mix is made again.
use super::{
    latency_tests::bend,
    live_tests::{hear, left},
    studio_tests::{close, song, studio},
    tests::setup,
    *,
};
use crate::{
    audio::{
        graph_tests::assert_same,
        routing::{self, Key, Output as Way},
        sound::{Kind, Module, Patch, Unit},
        tests::render,
        Graph, Playback, RATE,
    },
    session::Session,
};

const LOOPS: [Kind; 5] = [
    Kind::Echo,
    Kind::DelayPlus,
    Kind::DualDelay,
    Kind::PingPong,
    Kind::FourTap,
];
/// A delay of so many milliseconds with something in its loop.
fn delay(kind: Kind, ms: f32, back: Vec<Module>) -> Module {
    let mut m = Module::new(kind);
    for (v, s) in m.params.iter_mut().zip(kind.specs()) {
        match s.name {
            "Mix" => *v = 1.,
            "Sync" => *v = 0.,
            n if n.contains("eedback") => *v = 0.6,
            _ if s.unit == Unit::Ms => *v = ms,
            _ => {}
        }
    }
    m.chains = vec![back, vec![]];
    m
}
pub(super) fn late(frames: f64) -> Module {
    let mut p = studio("late");
    p.set(1000, frames).unwrap();
    // It says so itself when it runs.
    p.has.latency = frames as u32;
    Module::host(p)
}
pub(super) fn sound(devices: Vec<Module>) -> Patch {
    let mut p = Patch {
        enabled: true,
        ..Patch::default()
    };
    for m in devices {
        let end = p.len().checked_sub(1);
        p.insert(end, m).unwrap();
    }
    p
}
/// One short sound at the start of a track that is silent for the rest.
pub(super) fn short(tracks: usize, frames: u64) -> Result<Session> {
    let mut s = song(tracks, frames)?;
    for t in &mut s.tracks {
        t.lane.clips[0].len = 2000;
        let mut end = t.lane.clips[0].clone();
        (end.start, end.offset, end.len) = (frames - 10, 0, 10);
        t.lane.clips.push(end);
    }
    Ok(s)
}

/// A plug-in that only takes time leaves every repeat on its frame, and the
/// first one as it is to the bit.
#[test]
fn a_late_plugin_in_the_loop_keeps_the_repeats_on_their_frames() -> Result<()> {
    let _dir = setup();
    for kind in LOOPS {
        let mut s = short(1, 60_000)?;
        s.tracks[0].lane.sound = sound(vec![delay(kind, 120., vec![])]);
        let plain = render(&s)?;
        for frames in [0., 100., 3000.] {
            s.tracks[0].lane.sound = sound(vec![delay(kind, 120., vec![late(frames)])]);
            s.settle_plugins();
            let m = &s.tracks[0].lane.sound.modules[0];
            assert_eq!(m.latency(), 0, "{kind:?}");
            assert_eq!(m.too_short(120., s.rate), None, "{kind:?} {frames}");
            let y = render(&s)?;
            let same = y.iter().zip(&plain).position(|(a, b)| a != b);
            assert!(same.is_none_or(|i| i > 2 * 2 * 5760), "{kind:?} {same:?}");
            close(&y, &plain, 1e-6);
            assert!(y[40_000..].iter().any(|x| x.abs() > 1e-4), "{kind:?}");
        }
        // More than fits into a round is said, and the round is held.
        s.tracks[0].lane.sound = sound(vec![delay(kind, 50., vec![late(3000.)])]);
        s.settle_plugins();
        let m = &s.tracks[0].lane.sound.modules[0];
        let least = m.too_short(120., s.rate).context("It fits")?;
        assert_eq!((least * 48.).round(), 3008. + 260., "{kind:?}");
    }
    Ok(())
}

/// What listens to other tracks works in there, hosted or not, also in a loop
/// within a container behind something slow.
fn full() -> Result<Session> {
    let mut s = short(4, 60_000)?;
    let one = routing::track_key(&mut s, 1)?;
    let bus = s.routing.add("Room")?;
    let mut receiver = Module::new(Kind::Receiver);
    receiver.tap = Tap::at(one);
    let mut press = Module::new(Kind::CompPlus);
    let (at, on) = press.kind.key_setting().unwrap();
    press.params[at] = on;
    press.tap = Tap::at(one);
    let mut slow = Module::new(Kind::TwoWay);
    let phase = slow.kind.specs().iter().position(|s| s.name == "Phase");
    slow.params[phase.unwrap()] = 1.;
    let mut inner = delay(Kind::PingPong, 70., vec![late(50.)]);
    inner.params[0] = 0.5;
    s.tracks[0].lane.sound = sound(vec![
        slow.clone(),
        delay(Kind::DelayPlus, 90., vec![receiver, late(100.)]),
    ]);
    s.tracks[2].lane.sound = sound(vec![delay(Kind::DualDelay, 60., vec![press, slow])]);
    s.tracks[3].lane.routing.output = Way::Bus(bus);
    let b = s.routing.buses.iter_mut().find(|b| b.id == bus).unwrap();
    b.effects = sound(vec![delay(Kind::FourTap, 100., vec![inner])]);
    s.settle_plugins();
    Ok(s)
}
#[test]
fn loops_with_devices_sound_the_same_on_any_number_of_threads() -> Result<()> {
    let _dir = setup();
    let s = full()?;
    for seed in 0..2 {
        assert!(assert_same(&s, seed, 40_000, 1)?);
    }
    // What plays is what an export writes.
    let still = left(&render(&s)?);
    let (_play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
    let live = hear(&mut out, 100);
    let still: Vec<_> = still.into_iter().map(|x| x.clamp(-1., 1.)).collect();
    let n = live.len().min(still.len());
    assert!(live[..n] == still[..n]);
    Ok(())
}

/// A key or a receiver in a loop waits for its source like any other, and a
/// source that hears this track in turn is refused.
#[test]
fn sources_in_a_loop_follow_the_rules_for_rings() -> Result<()> {
    let _dir = setup();
    let mut s = full()?;
    routing::check(&s)?;
    let own = routing::track_key(&mut s, 0)?;
    let good = s.clone();
    let on = |s: &mut Session, key: Key| {
        s.tracks[0].lane.sound.modules[1].chains[0][0].tap = Tap::at(key);
    };
    on(&mut s, own);
    let e = routing::check(&s).unwrap_err().to_string();
    assert!(e.contains("feed back into itself"), "{e}");
    assert!(Graph::new(&s, 0, false).is_err());
    let Key::Track(_) = own else { unreachable!() };
    // Found and named like all others, and gone when its track is.
    let all = good.listeners();
    let here = |id: u16| all.iter().filter(|l| format!("{:?}", l.who).contains(&format!("{id})"))).count();
    let id = good.tracks[0].lane.sound.modules[1].chains[0][0].id;
    assert!(here(id) > 0, "{all:?}");
    Ok(())
}

/// The mix is made again while nothing but repeats can be heard. They go on,
/// whatever else has changed, and to the bit where nothing of the delay has.
#[test]
fn repeats_go_on_in_a_new_graph() -> Result<()> {
    let _dir = setup();
    let mut slow = Module::new(Kind::TwoWay);
    let phase = slow.kind.specs().iter().position(|s| s.name == "Phase");
    slow.params[phase.unwrap()] = 1.;
    let gain = || Module::new(Kind::Gain);
    let filter = || Module::new(Kind::Lowpass);
    let mut wrong = vec![];
    for kind in LOOPS {
        for (what, back) in [
            ("nothing", vec![]),
            ("a filter", vec![filter()]),
            ("a plug-in", vec![late(100.)]),
        ] {
            let with = |edit: &dyn Fn(&mut Session)| -> Result<Session> {
                let mut s = short(2, 200_000)?;
                s.tracks[1].lane.mute = true;
                s.tracks[0].lane.sound = sound(vec![delay(kind, 100., back.clone())]);
                edit(&mut s);
                s.settle_plugins();
                Ok(s)
            };
            let play = |a: &Session, b: Option<&Session>| -> Result<Vec<f32>> {
                let (play, mut out) = Playback::simulated(a, 0, false, RATE)?;
                let mut all = hear(&mut out, 40);
                if let Some(b) = b {
                    assert!(play.replace_graph(b, false)?);
                    out.settle();
                }
                all.extend(hear(&mut out, 60));
                Ok(all)
            };
            type Edit<'a> = &'a dyn Fn(&mut Session);
            let id = |s: &mut Session| s.tracks[1].lane.sound = sound(vec![gain()]);
            let beside = |s: &mut Session| {
                let _ = s.tracks[0].lane.sound.insert(Some(0), gain());
            };
            let edits: [(&str, Edit, Edit); 3] = [
                ("another track", &|_| {}, &id),
                ("another device", &|_| {}, &beside),
                (
                    "behind a latency",
                    &|s| {
                        let _ = s.tracks[0].lane.sound.insert(Some(0), slow.clone());
                    },
                    &|s| {
                        let _ = s.tracks[0].lane.sound.insert(Some(0), slow.clone());
                        id(s);
                    },
                ),
            ];
            for (edit, before, after) in edits {
                let (a, b) = (with(before)?, with(after)?);
                let (want, got) = (play(&a, None)?, play(&a, Some(&b))?);
                let still = want[45 * 512..].iter().any(|x| x.abs() > 1e-5);
                assert!(still, "{kind:?} with {what}, {edit}");
                let first = want.iter().zip(&got).position(|(a, b)| a != b);
                if let Some(i) = first {
                    let off = want.iter().zip(&got).map(|(a, b)| (a - b).abs());
                    let off = off.fold(0., f32::max);
                    wrong.push(format!("{kind:?} with {what}, {edit}: {off} from {i}"));
                }
            }
            // The loop itself changes: what was heard goes on without a click.
            let b = with(&|s| {
                let _ = s.tracks[0].lane.sound.nest(0, 0, filter());
            })?;
            let (a, want) = (with(&|_| {})?, play(&with(&|_| {})?, None)?);
            let got = play(&a, Some(&b))?;
            let here = 38 * 512..44 * 512;
            let (sharp, _) = bend(&got[here.clone()]);
            let (usual, _) = bend(&want[here]);
            assert!(sharp <= usual * 1.1, "{kind:?} with {what}: {sharp} {usual}");
            let level = |x: &[f32]| x.iter().map(|x| x * x).sum::<f32>();
            let (x, y) = (level(&got[40 * 512..48 * 512]), level(&want[40 * 512..48 * 512]));
            assert!(x > y * 0.2, "{kind:?} with {what}: {x} {y}");
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    Ok(())
}
