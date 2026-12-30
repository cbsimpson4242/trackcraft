// SPDX-License-Identifier: GPL-3.0-or-later
//! Plug-ins that become later or earlier while gear outside plays along: what
//! comes back from there, what is sent there and the clips stay in time.
use super::{
    latency_tests::{bend, tones},
    live::{self, Status},
    live_tests::{left, plugin, LONG},
    studio_tests::{close, put, set, studio, track},
    tests::setup,
    *,
};
use std::sync::atomic::Ordering::Relaxed;
use crate::{
    audio::{
        automation::Owner,
        clip_tests::{readers, told},
        io::{double::Double, Jack},
        sound::{Kind, Module},
        tests::render,
        Playback,
    },
};

fn made(kind: Kind, id: u16, all: &[(&str, f32)]) -> Module {
    let mut m = Module::new(kind);
    m.id = id;
    for (name, v) in all {
        let at = kind.specs().iter().position(|s| s.name == *name);
        m.params[at.expect("no such setting")] = *v;
    }
    m
}
fn pair(n: u8) -> f32 {
    Jack::code(Some(Jack::Pair(n)))
}
fn wire(d: &Double, c: usize) -> Vec<f32> {
    let b = d.bench();
    let tape = b.tape.as_ref().expect("no tape");
    tape.iter().skip(c).step_by(b.outs).copied().collect()
}

/// One tone goes out to an effect and comes back with its measured delay,
/// another goes through a plug-in that is late, and a clip that goes round and
/// round plays an instrument outside. Meanwhile a plug-in of each of them needs
/// more or less time, also by less than a tick of the devices.
#[test]
fn gear_and_clips_stay_in_time_while_a_plugin_gets_later() -> Result<()> {
    const WAY: usize = 700;
    let _dir = setup();
    for (apart, ahead) in [(Apart::Own, false), (Apart::Inside, true)] {
        Rules::set_all(apart)?;
        let (mut s, bus) = tones()?;
        // The clips are only heard outside, so all of the mix is the tones.
        let mut clips = readers::clips(false)?;
        let mut played = clips.tracks.remove(0);
        s.bpm = clips.bpm;
        played.lane.name = "Gear".into();
        let to = |c| Jack::code(Some(Jack::Mono(c)));
        played.lane.sound.enabled = true;
        played.lane.sound.modules = vec![made(
            Kind::VoltSynth,
            4,
            &[("Pitch to", to(4)), ("Gate to", to(5)), ("Full scale", 5.)],
        )];
        s.tracks.push(played);
        let plain = left(&render(&s)?);
        let all = [
            ("Send to", pair(2)),
            ("Return", pair(2)),
            ("Delay", WAY as f32),
        ];
        s.tracks[0].lane.sound.enabled = true;
        s.tracks[0].lane.sound.modules = vec![made(Kind::HardwareFx, 7, &all)];
        if ahead {
            // What it holds back is still there when another graph goes on.
            let peak = made(Kind::TruePeak, 9, &[]);
            s.tracks[0].lane.sound.modules.push(peak);
        }
        // One behind what comes back, one on a bus beside it, and one on the
        // track that is played outside.
        let own = put(&mut s, track(0), &studio("late"))?;
        let shared = put(&mut s, Owner::Bus(bus), &studio("late"))?;
        let gear = put(&mut s, track(3), &studio("late"))?;
        s.check_whole()?;
        let d = Double::new(8, 4);
        {
            let mut b = d.bench();
            (b.block, b.cable, b.tape) = (256, Some(WAY), Some(vec![]));
        }
        let rig = d.rig();
        let p = Playback::on(&rig, &s, 0, false, None, Default::default())?;
        for seat in [own, shared, gear] {
            let i = live::find(plugin(&s, seat).uid()).context("not running")?;
            assert!(i.ready(Instant::now() + LONG), "{:?}", i.status());
            i.hurry(2000);
        }
        d.run(40_000);
        let zero = (p.stats.zero().context("nothing was played")? + p.intro as i64) as usize;
        let clock = p.clock();
        let count = || {
            let h = clock.heard().unwrap();
            h.frame - h.device
        };
        let first = count();
        let mut done = vec![];
        for (seat, frames) in [(own, 3_000), (gear, 2_000), (shared, 1_500), (own, 0), (gear, 40)] {
            let i = live::find(plugin(&s, seat).uid()).context("not running")?;
            set(&mut s, seat, 0, frames.into());
            i.follow(plugin(&s, seat));
            let end = Instant::now() + LONG;
            while i.latency() != frames {
                d.run(256);
                assert_eq!(i.status(), Status::Running, "{frames}");
                assert!(Instant::now() < end, "{frames} never came");
                std::thread::sleep(Duration::from_millis(5));
            }
            s.plugin_mut(seat).unwrap().note(i.has());
            assert!(p.replace_graph(&s, false)?);
            d.run(24_000);
            done.push(wire(&d, 0).len() - zero);
            d.run(6_000);
            assert!((count() - first).abs() < 1.5, "the count moved");
        }
        assert_eq!(p.stats.underruns.load(Relaxed), 0);
        assert_eq!(d.bench().allocated, 0, "a callback allocates");
        // In step again after each of them, and no step on the way there.
        let heard = &wire(&d, 0)[zero..];
        for at in done {
            close(&plain[at..at + 5_000], &heard[at..at + 5_000], 1e-4);
        }
        let (sharp, at) = bend(&heard[512..]);
        assert!(sharp < 0.002, "{apart:?}: a step of {sharp} at {at}");
        // Each note of the clips goes out once, from its frame to its end.
        let gate = &wire(&d, 5)[zero..];
        let steps = |up: bool| -> Vec<usize> {
            let high = |n: usize| gate[n] > 0.1;
            let all = 0..gate.len();
            all.filter(|n| high(*n) == up && (if *n == 0 { up } else { high(n - 1) != up }))
                .collect()
        };
        let notes = told(&s.tracks[3]);
        let within = |n: &usize| *n < gate.len();
        let rise: Vec<usize> = notes.iter().map(|n| n.0 as usize).filter(within).collect();
        let fall: Vec<usize> = notes.iter().map(|n| n.1 as usize).filter(within).collect();
        assert!(rise.len() > 10);
        assert_eq!((steps(true), steps(false)), (rise, fall));
    }
    Ok(())
}
