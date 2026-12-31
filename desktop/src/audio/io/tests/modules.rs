// SPDX-License-Identifier: GPL-3.0-or-later
//! Modules of a patch that reach out of the computer, on the simulated device.
use super::{gear::*, volts::*, *};
use crate::audio::{
    io::claims,
    modular::{Cable, Kind as Unit, Node, Patch},
    sound::{volts::tuning::Tuning, Kind},
};

/// A module with some settings by name.
pub(super) fn unit(kind: Unit, all: &[(&str, f32)]) -> Node {
    let mut n = Node::new(kind);
    for (name, v) in all {
        let at = kind.info().params.iter().position(|s| s.name == *name);
        n.params[at.unwrap_or_else(|| panic!("{kind:?} has no {name}"))] = *v;
    }
    n
}
/// Modules in a patch, with cables between positions and ports.
pub(super) fn patch(nodes: Vec<Node>, cables: &[(u16, u8, u16, u8)]) -> Patch {
    let mut p = Patch {
        enabled: true,
        ..Default::default()
    };
    nodes.into_iter().for_each(|n| {
        p.add(n).unwrap();
    });
    for &(from, output, to, input) in cables {
        p.connect(Cable {
            from: p.nodes[from as usize].id,
            output,
            to: p.nodes[to as usize].id,
            input,
            amount: 1.,
        })
        .unwrap();
    }
    p
}
fn pairs(n: u8) -> f32 {
    Jack::code(Some(Pair(n)))
}

/// Sound and voltages leave with the mix, also where devices make it late, and
/// at a higher rate. A patch that only sends leaves the track as it is.
#[test]
fn what_a_patch_sends_leaves_with_the_mix() -> Result<()> {
    for (late, fast) in [(false, 1), (true, 1), (true, 2)] {
        let after = match late {
            true => vec![made(Kind::TruePeak, 1, &[]), made(Kind::TruePeak, 2, &[])],
            false => vec![],
        };
        let mut t = guide(120_000, 6_000, after);
        t.lane.modular = patch(
            vec![
                unit(Unit::Input, &[]),
                unit(Unit::GearOut, &[("Output", pairs(4))]),
                unit(Unit::VoltsOut, &[("Output", to(3)), ("Range", 1.)]),
                unit(
                    Unit::VoltsOut,
                    &[("Output", to(2)), ("Value", 0.5), ("Offset", 0.1)],
                ),
            ],
            &[(0, 0, 1, 0), (0, 0, 2, 0)],
        );
        t.lane.modular.oversample = fast;
        assert!(!t.lane.modular.active() && t.lane.modular.reaches());
        let s = song(vec![guide(120_000, 7_000, vec![]), t]);
        let d = taped(8, 2, 256);
        let at = heard(&d, &s, 0, false, 110_000)?;
        let (mix, sent) = (pair(&d, 0), pair(&d, 4));
        let (volts, still) = (wire(&d, 3), wire(&d, 2));
        for n in 0..90_000 {
            let click = if n % 6_000 == 0 { 0.5 } else { 0. };
            let other = if n % 7_000 == 0 { 0.5 } else { 0. };
            if fast == 1 {
                assert!((mix[at + n][0] - click - other).abs() < 1e-3, "{n}");
                // The clicks are on both sides, the right one half as loud.
                assert_eq!(sent[at + n], [click, click * -0.5], "{n}");
                assert_eq!(volts[at + n], click, "{n}");
            }
            assert!((still[at + n] - 0.35).abs() < 1e-6, "{n} {}", still[at + n]);
        }
        if fast > 1 {
            // The filters of the higher rate are the only thing in between.
            let loud = |x: &[Frame]| {
                let all = x.iter().enumerate();
                all.max_by(|a, b| a.1[0].total_cmp(&b.1[0])).unwrap().0
            };
            let from = at + 12_000 - 100;
            let lag = loud(&sent[from..from + 200]);
            assert!((100..140).contains(&lag), "{lag}");
        }
    }
    Ok(())
}

/// The newest note is the one that is told, and it is there until the next.
#[test]
fn a_patch_plays_an_oscillator_outside() -> Result<()> {
    let notes = vec![
        note(480, 960, 48, 127),
        note(960, 240, 55, 100),
        note(1920, 480, 41, 100),
    ];
    for hertz in [false, true] {
        let scale = f32::from(hertz);
        let mut out = unit(
            Unit::PitchVoltsOut,
            &[("Output", to(4)), ("Scale", scale), ("Full scale", 5.)],
        );
        if !hertz {
            out.tuning = Some(Tuning {
                name: "Low".into(),
                points: vec![[0., 0.1], [2., 2.3]],
            });
        }
        let mut t = melody(notes.clone(), vec![]);
        t.lane.modular = patch(
            vec![
                unit(Unit::Note, &[]),
                out,
                unit(Unit::VoltsOut, &[("Output", to(5)), ("Range", 0.8)]),
            ],
            &[(0, 0, 1, 0), (0, 1, 2, 0)],
        );
        t.lane.modular.voices = 1;
        let mut s = song(vec![t]);
        let d = taped(8, 2, 256);
        let at = heard(&d, &s, 0, false, 150_000)?;
        let (pitch, gate) = (wire(&d, 4), wire(&d, 5));
        let volts = |key: f32| match hertz {
            true => ((key - 36.) / 12.).exp2() / 5.,
            false => (0.1 + (key - 36.) / 12. * 1.1) / 5.,
        };
        // The second takes over, and the first is heard again behind it.
        for (tick, key, open) in [
            (490, 48., true),
            (950, 48., true),
            (970, 55., true),
            (1190, 55., true),
            (1210, 48., true),
            (1430, 48., true),
            (1700, 48., false),
            (1930, 41., true),
            (2390, 41., true),
            (2700, 41., false),
        ] {
            let i = at + tick * 50;
            assert!(
                (pitch[i] - volts(key)).abs() < 1e-4,
                "{hertz} {tick} {}",
                pitch[i]
            );
            assert_eq!(gate[i] > 0.5, open, "{hertz} {tick}");
        }
        let first = pulses(&gate)[0].0;
        assert!((at + 24_000..at + 24_002).contains(&first), "{first} {at}");
        // Off, it says nothing more.
        s.tracks[0].lane.modular.nodes[1].on = false;
        s.tracks[0].lane.modular.nodes[2].on = false;
        let d = taped(8, 2, 256);
        heard(&d, &s, 0, false, 60_000)?;
        assert!(wire(&d, 4).iter().chain(&wire(&d, 5)).all(|x| *x == 0.));
    }
    Ok(())
}

/// What comes in is heard, moves things and is a pitch, a fixed time later.
#[test]
fn a_patch_hears_what_is_outside() -> Result<()> {
    const STEP: usize = 30_000;
    let mut t = guide(120_000, 200_000, vec![]);
    t.lane.modular = patch(
        vec![
            unit(Unit::GearIn, &[("Input", pairs(0))]),
            unit(Unit::Output, &[]),
            unit(
                Unit::VoltsIn,
                &[("Input", to(2)), ("Gain", -2.), ("Offset", 0.1)],
            ),
            unit(Unit::VoltsOut, &[("Output", to(4)), ("Range", 1.)]),
            unit(Unit::PitchVoltsIn, &[("Input", to(3)), ("Full scale", 5.)]),
            unit(
                Unit::PitchVoltsOut,
                &[("Output", to(5)), ("Scale", 1.), ("Full scale", 20.)],
            ),
        ],
        &[(0, 0, 1, 0), (2, 0, 3, 0), (4, 0, 5, 0)],
    );
    let mut s = song(vec![t]);
    assert_eq!(bay::needs(&s), ["Guide"]);
    let d = taped(8, 4, 256);
    let mut at = 0;
    d.bench().gear = Some(Box::new(move |_, ins| {
        if at >= STEP {
            let part = (at - STEP) as f32 / 1000.;
            ins[0] += part.fract() * 0.5;
            ins[1] -= part.fract() * 0.25;
            ins[2] += 0.2;
            ins[3] += 0.4;
        }
        at += 1;
    }));
    heard(&d, &s, 0, false, 90_000)?;
    let (mix, volts, pitch) = (pair(&d, 0), wire(&d, 4), wire(&d, 5));
    let turn = volts.iter().rposition(|x| (*x - 0.1).abs() < 1e-6).unwrap() + 1;
    // As late as anything that comes back, but for the way through the device.
    let late = turn - STEP;
    assert!(
        (bay::latency(0, Rate::FILE)..bay::latency(0, Rate::FILE) + 1024).contains(&late),
        "{late}"
    );
    for n in turn..80_000 {
        let part = ((n - turn) as f32 / 1000.).fract();
        assert!((mix[n][0] - part * 0.5).abs() < 1e-4, "{n} {}", mix[n][0]);
        assert!((mix[n][1] + part * 0.25).abs() < 1e-4);
        assert!((volts[n] + 0.3).abs() < 1e-5);
        // Two volts are two octaves up, and four times one volt.
        assert!((pitch[n] - 0.2).abs() < 1e-4, "{}", pitch[n]);
    }
    // No export can do without the gear, but one of a patch that is off can.
    let dir = tempdir()?;
    let e = export(&s, &dir.path().join("mix.wav")).unwrap_err();
    assert!(e.to_string().contains("real time"), "{e}");
    s.tracks[0].lane.rest.patch = true;
    assert!(bay::needs(&s).is_empty() && io::volts::leads(&s).is_empty());
    export(&s, &dir.path().join("mix.wav"))?;
    Ok(())
}

#[test]
fn a_patch_claims_its_connectors() -> Result<()> {
    let mut t = guide(
        60_000,
        6_000,
        vec![made(Kind::VoltClock, 1, &[("Clock to", to(4))])],
    );
    t.lane.modular = patch(
        vec![
            unit(Unit::VoltsOut, &[("Output", to(4)), ("Value", 1.)]),
            unit(Unit::VoltsOut, &[("Output", to(0)), ("Value", 1.)]),
            unit(Unit::VoltsOut, &[("Output", to(6)), ("Value", 1.)]),
            unit(Unit::GearOut, &[("Output", pairs(6))]),
            unit(Unit::Input, &[]),
        ],
        &[(4, 0, 3, 0)],
    );
    t.lane.modular.nodes[1].name = "Lamp".into();
    let s = song(vec![t]);
    let all = claims::outputs(&s, &Section::default(), 8);
    let named = |i: usize| {
        (
            all[i].name.as_str(),
            claims::clash(&all, i).map(|c| c.name.as_str()),
        )
    };
    let found: Vec<_> = (0..all.len()).map(named).collect();
    assert_eq!(
        found,
        [
            ("Main speakers", None),
            ("Guide, CV clock", None),
            ("Guide, Voltage out", Some("Guide, CV clock")),
            ("Guide, Lamp", Some("Main speakers")),
            ("Guide, Voltage out", Some("Guide, Hardware out")),
            ("Guide, Hardware out", None),
        ]
    );
    // None of the three gets to where something else is.
    let d = taped(8, 2, 256);
    let at = heard(&d, &s, 0, false, 40_000)?;
    assert!(wire(&d, 0)[at + 1..at + 5_000].iter().all(|x| *x == 0.));
    assert!(wire(&d, 6)[at + 1..at + 5_000].iter().all(|x| *x == 0.));
    assert_eq!(wire(&d, 6)[at + 6_000], 0.5);
    assert!(pulses(&wire(&d, 4)).len() > 2);
    Ok(())
}

/// A change of the patch goes on where it was, without a gap.
#[test]
fn a_patch_that_changes_keeps_its_connectors() -> Result<()> {
    let mut t = guide(400_000, 6_000, vec![]);
    t.lane.modular = patch(
        vec![
            unit(
                Unit::VoltsOut,
                &[("Output", to(4)), ("Value", 0.5), ("Range", 1.)],
            ),
            unit(Unit::GearIn, &[("Input", pairs(0))]),
        ],
        &[],
    );
    let mut s = song(vec![t]);
    let d = taped(8, 2, 256);
    d.bench().gear = Some(Box::new(|_, ins| ins[0] += 0.25));
    let rig = d.rig();
    let p = Playback::on(&rig, &s, 0, false, None, Default::default())?;
    d.run(40_000);
    let at = zero(&p);
    // Something is heard now that was not before.
    let q = &mut s.tracks[0].lane.modular;
    let end = q.add(unit(Unit::Output, &[]))?;
    let (from, to) = (q.nodes[1].id, q.nodes[end].id);
    q.connect(Cable {
        from,
        output: 0,
        to,
        input: 0,
        amount: 1.,
    })?;
    p.patch(&s, 0)?;
    d.run(80_000);
    assert_eq!(d.bench().allocated, 0);
    let volts = wire(&d, 4);
    assert!(volts[at + 1..at + 100_000].iter().all(|x| *x == 0.5));
    let mix = pair(&d, 0);
    assert!(
        (mix[at + 100_000][0] - 0.25).abs() < 1e-4,
        "{:?}",
        mix[at + 100_000]
    );
    Ok(())
}

#[test]
fn a_patch_sends_the_same_on_every_number_of_threads() -> Result<()> {
    let voice = |i: u8| {
        let notes = (0..8).map(|n| note(n * 240, 200, 40 + (n as u8 * 5 + i) % 24, 100));
        let mut t = melody(notes.collect(), vec![]);
        t.lane.name = format!("T{i}");
        t.lane.modular = patch(
            vec![
                unit(Unit::Note, &[]),
                unit(Unit::PitchVoltsOut, &[("Output", to(i * 2))]),
                unit(Unit::Oscillator, &[]),
                unit(Unit::GearOut, &[("Output", to(i * 2 + 1))]),
            ],
            &[(0, 0, 1, 0), (0, 0, 2, 0), (2, 0, 3, 0)],
        );
        t.lane.modular.oversample = 1 << (i % 3);
        t
    };
    let mut section = Section::default();
    section.main.jack = Pair(8);
    let s = song((0..4).map(voice).collect());
    let mut first: Option<Vec<f32>> = None;
    for threads in [1, 2, 3, 4, 8] {
        let d = taped(10, 2, 256);
        let rig = d.rig();
        rig.wire(section);
        pool::FORCED.set(threads);
        let p = play(&rig, &s)?;
        d.run(50_000);
        let at = zero(&p) * 10;
        let tape = d.bench().tape.clone().unwrap()[at..at + 40_000 * 10].to_vec();
        assert!((0..8).all(|c| tape.iter().skip(c).step_by(10).any(|x| *x != 0.)));
        match &first {
            None => first = Some(tape),
            Some(want) => assert!(*want == tape, "{threads}"),
        }
    }
    pool::FORCED.set(0);
    Ok(())
}

/// A plug-in with a latency has its track read ahead, and a container may stand
/// in front of late devices. Whatever goes out is in time all the same, from the
/// first frame on and in every lap of a loop.
#[test]
fn late_plugins_and_devices_keep_what_goes_out_in_time() -> Result<()> {
    use crate::audio::plugins::{studio_tests::studio, tests::setup};
    let _dir = setup();
    let clock = |c| made(Kind::VoltClock, 9, &[("Clock to", to(c)), ("Length", 1.)]);
    let sent = patch(
        vec![
            unit(Unit::Input, &[]),
            unit(Unit::GearOut, &[("Output", pairs(6))]),
        ],
        &[(0, 0, 1, 0)],
    );
    for (start, cycle) in [(0, false), (18_000, true)] {
        let mut late = studio("late");
        late.set(1000, 3_000.)?;
        let mut a = guide(150_000, 6_000, vec![clock(4)]);
        a.lane.modular = sent.clone();
        a.lane.plugin = Some(late);
        // The clock is in a layer, and what is behind the container is late.
        let mut b = melody(vec![], vec![made(Kind::TruePeak, 1, &[])]);
        let mut rig = crate::session::rig::Rig::new(crate::session::rig::Kind::Layers);
        rig.cells.clear();
        let mut l = crate::session::Lane::cell("Layer".into());
        l.sound = chain(vec![clock(5)]);
        rig.add(l);
        b.lane.rig = Some(Box::new(rig));
        let mut s = song(vec![a, b]);
        s.cycle = cycle.then_some((24_000, 48_000));
        let d = taped(8, 2, 256);
        let at = heard(&d, &s, start, cycle, 110_000)?;
        let mix = pair(&d, 0);
        let clicks = |x: &[Frame]| -> Vec<usize> {
            let all = x[..at + 90_000].iter().enumerate();
            all.filter(|(_, x)| x[0] > 0.4).map(|(i, _)| i).collect()
        };
        let want: Vec<usize> = (0..15).map(|n| at + n * 6_000).collect();
        assert_eq!(clicks(&mix)[..], want[..], "{cycle}");
        assert_eq!(clicks(&pair(&d, 6))[..], want[..], "{cycle}");
        for c in [4, 5] {
            assert_eq!(starts(&wire(&d, c))[..15], want[..], "{cycle} {c}");
        }
    }
    Ok(())
}

/// What comes in moves on without a step where a loop starts over, also on a
/// track that a late plug-in has read ahead.
#[test]
fn an_input_goes_on_evenly_over_the_ends_of_a_loop() -> Result<()> {
    use crate::audio::plugins::{studio_tests::studio, tests::setup};
    let _dir = setup();
    let level = |at: usize| (at % 40_000) as f32 / 40_000.;
    let mut late = studio("late");
    late.set(1000, 3_000.)?;
    let mut t = guide(150_000, 6_000, vec![]);
    t.lane.plugin = Some(late);
    t.lane.modular = patch(
        vec![
            unit(Unit::VoltsIn, &[("Input", to(1)), ("Smooth", 0.05)]),
            unit(
                Unit::VoltsOut,
                &[("Output", to(4)), ("Range", 1.), ("Smooth", 0.05)],
            ),
        ],
        &[(0, 0, 1, 0)],
    );
    let mut s = song(vec![t]);
    s.cycle = Some((24_000, 41_000));
    let d = taped(8, 2, 256);
    d.bench().air = Some(Box::new(move |at, c| match c {
        1 => level(at as usize),
        _ => 0.,
    }));
    let at = heard(&d, &s, 18_000, true, 130_000)?;
    let out = wire(&d, 4);
    // How much later it is, by the first place that is known for sure.
    let from = at + 12_000;
    let lag = (0..40_000).find(|n| (level(from - n) - out[from]).abs() < 5e-6);
    let lag = lag.context("nothing came through")?;
    assert!(lag < from);
    for (n, x) in out.iter().enumerate().take(120_000).skip(from) {
        assert!((x - level(n - lag)).abs() < 2e-5, "{n} {x} {lag}");
    }
    Ok(())
}
