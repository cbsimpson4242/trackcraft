// SPDX-License-Identifier: GPL-3.0-or-later
use super::{super::instruments, *};
use crate::{
    audio::{
        instruments::{still, Act, Event, Host, Kind as Instrument, Patch, Program},
        modular::{
            self,
            dsp::{fft, Blend},
            Cable, Engine, Kind, Node,
        },
        modulation::{Home, Kind as Mover, Modulator},
    },
    session::{self, sequence::Sequence, RATE},
};
use std::f32::consts::TAU as TURN;

/// Cycles in a row, by cycle and share of it.
fn row(count: usize, size: usize, f: impl Fn(usize, f32) -> f32) -> Vec<f32> {
    let place = |i: usize| (i / size, (i % size) as f32 / size as f32);
    let all = (0..count * size).map(place);
    all.map(|(k, t)| f(k, t)).collect()
}
/// A sine with more and more of its harmonics.
fn rich(k: usize, t: f32) -> f32 {
    let all = (1..=1 + k * 12).map(|h| (TURN * h as f32 * t).sin() / h as f32);
    all.sum::<f32>() * 0.5
}
fn file(name: &str, pcm: &[f32], channels: u16, bits: u16) -> Result<tempfile::TempDir> {
    let dir = tempfile::tempdir()?;
    let spec = hound::WavSpec {
        channels,
        sample_rate: 44_100,
        bits_per_sample: bits,
        sample_format: match bits {
            32 => hound::SampleFormat::Float,
            _ => hound::SampleFormat::Int,
        },
    };
    let mut out = hound::WavWriter::create(dir.path().join(name), spec)?;
    for x in pcm {
        for _ in 0..channels {
            match bits {
                32 => out.write_sample(*x)?,
                _ => out.write_sample((x * 32767.).round() as i16)?,
            }
        }
    }
    out.finalize()?;
    Ok(dir)
}

#[test]
fn files_of_every_layout_become_tables() -> Result<()> {
    for (count, size, layout, channels, bits) in [
        (7, 2048, None, 1, 32),
        (64, 256, None, 2, 16),
        (3, 2048, Some(Layout::Row(256)), 1, 16),
        (9, 600, Some(Layout::Row(600)), 2, 32),
        (4, 1024, Some(Layout::Row(1024)), 1, 32),
        (1, 1000, None, 1, 16),
        (1, 256, Some(Layout::Single), 2, 32),
        (5, 100, Some(Layout::Single), 1, 32),
    ] {
        let pcm = row(count, size, |k, t| 0.8 * rich(k % 5, t));
        let dir = file("Some waves.wav", &pcm, channels, bits)?;
        let own = import(&dir.path().join("Some waves.wav"), layout)?;
        let want = match layout {
            Some(Layout::Row(n)) => n,
            Some(Layout::Single) => count * size,
            None => size,
        };
        assert_eq!((own.size(), own.cycles()), (want, count * size / want));
        assert_eq!(own.name, "Some waves");
        assert!(own.valid() && own.table().is_some());
        // What is kept is the file, at full scale.
        let peak = pcm.iter().fold(0f32, |a, x| a.max(x.abs()));
        for i in 0..own.cycles() {
            for (a, b) in own.cycle(i).iter().zip(&pcm[i * want..]) {
                assert!((a - b / peak).abs() < 1e-4, "{a} {b}");
            }
        }
    }
    Ok(())
}
#[test]
fn files_that_hold_no_cycles_are_refused() -> Result<()> {
    let bad = |pcm: &[f32], size| Own::new("x", pcm, size).is_err();
    assert!(bad(&[], 256) && bad(&[0.5; 255], 256));
    assert!(bad(&[0.; 2048], 256), "silence");
    assert!(bad(&[f32::NAN; 2048], 256));
    assert!(bad(&[0.5; 2048], 8) && bad(&[0.5; 20_000], 10_000));
    let dir = file("long.wav", &row(1, 9_000, rich), 1, 16)?;
    let path = dir.path().join("long.wav");
    assert!(import(&path, Some(Layout::Single)).is_err());
    std::fs::write(&path, "no audio at all")?;
    assert!(import(&path, None).is_err());
    // Of too many, some are left out all along the table.
    let own = Own::new(
        "many",
        &row(1_000, 64, |k, t| (TURN * t).sin() * k as f32),
        64,
    )?;
    assert_eq!(own.cycles(), MOST);
    let loud = |i: usize| own.cycle(i).iter().fold(0f32, |a, x| a.max(*x));
    assert!(loud(0) < 1e-6 && (loud(MOST - 1) - 1.).abs() < 1e-3);
    assert!((loud(MOST / 2) - 0.5).abs() < 0.01);
    let guess = |count, size| Layout::guess(&row(count, size, |_, t| rich(2, t)));
    assert_eq!(guess(2, 2048), Layout::Row(2048));
    assert_eq!(guess(16, 256), Layout::Row(256));
    assert_eq!(guess(2, 256), Layout::Row(256));
    assert_eq!(guess(1, 600), Layout::Single);
    Ok(())
}
#[test]
fn cycles_are_taken_apart_and_put_together_again() {
    for size in [64, 100, 255, 256, 600, 2048] {
        let top = (size - 1) / 2;
        let f = |t: f32| {
            let part = |h: usize, a: f32, at: f32| a * (TURN * (h as f32 * t + at)).sin();
            part(1, 0.5, 0.) + part(7, 0.2, 0.3) + part(top.min(200), 0.1, 0.25)
        };
        let own = Own::new("x", &row(1, size, |_, t| f(t)), size).unwrap();
        let gain = 1.
            / row(1, size, |_, t| f(t))
                .iter()
                .fold(0f32, |a, x| a.max(x.abs()));
        let table = own.table().unwrap();
        let at = |i: usize| i as f32 / 5_000.;
        let play = |i| table.blend(Blend::Crossfade, 0., at(i), table.top(1e-6));
        // The table is brought to full scale by its own peak, which may lie
        // between two samples of the cycle.
        let peak = (0..5_000).fold(0f32, |a, i| a.max(f(at(i)).abs()));
        for i in 0..5_000 {
            let (y, want) = (play(i), f(at(i)) / peak);
            assert!((y - want).abs() < 0.01, "{size}: {y} {want}");
        }
        let (s, c) = harmonics(&own.cycle(0));
        let level = |h: usize| s[h].hypot(c[h]) / gain as f64;
        assert!((level(1) - 0.5).abs() < 1e-3 && (level(7) - 0.2).abs() < 1e-3);
        assert!((level(top.min(200)) - 0.1).abs() < 1e-3 && level(3) < 1e-3);
    }
}

/// How loud everything is that belongs to no harmonic below `most` hertz, in
/// decibels below the whole.
fn strays(x: &[f32], f: f64, most: f64) -> f64 {
    const N: usize = 1 << 15;
    let turn = |k: f64, i: usize| (TAU * k * i as f64 / N as f64).cos();
    let window =
        |i| 0.35875 - 0.48829 * turn(1., i) + 0.14128 * turn(2., i) - 0.01168 * turn(3., i);
    let mut re: Vec<f64> = (0..N).map(|i| x[i] as f64 * window(i)).collect();
    let mut im = vec![0.; N];
    fft(&mut re, &mut im, -1.);
    let bin = RATE as f64 / N as f64;
    let (mut all, mut stray) = (0., 0.);
    for k in 8..N / 2 {
        let power = re[k].powi(2) + im[k].powi(2);
        let at = k as f64 * bin;
        let near = (at / f).round().max(1.) * f;
        all += power;
        if (at - near).abs() > 8. * bin && at < most {
            stray += power;
        }
    }
    10. * (stray.max(1e-30) / all).log10()
}
/// Hold one key on an instrument.
fn hold(p: &Patch, key: u8, frames: usize) -> Vec<f32> {
    let mut host = Host::new(Program::new(p, vec![], 3, 120).unwrap());
    host.event(&Event {
        at: 0,
        act: Act::On {
            key,
            velocity: 127,
            time: 0,
            curves: still(),
            carry: Default::default(),
        },
        channel: 0,
        tag: 0,
        id: 1,
    });
    let mut out = vec![[0.; 2]; frames];
    out.chunks_mut(200).for_each(|b| host.render(b, None));
    out.iter().map(|y| y[0]).collect()
}
/// The wavetable synth with nothing but one oscillator.
fn bare(own: &Own, set: &[(&str, f32)]) -> Patch {
    let mut p = Patch::new(Instrument::Wavetable).with(&[
        ("filter.cutoff", 20_000.),
        ("filter.mode", 0.),
        ("filter.resonance", 0.),
        ("filter.envelope", 0.),
        ("filter.track", 0.),
        ("amp_env.sustain", 100.),
        ("amp_env.attack", 0.),
        ("osc1.level", 100.),
    ]);
    p = p.with(set);
    p.waves[0] = Some(own.clone());
    p
}
/// A patch with nothing but one module that plays a wavetable.
fn module(own: &Own, set: &[(usize, f32)]) -> modular::Patch {
    let mut p = modular::Patch {
        enabled: true,
        ..Default::default()
    };
    let mut osc = Node::new(Kind::Wavetable);
    osc.waves = Some(own.clone());
    for (i, v) in set {
        osc.params[*i] = *v;
    }
    let osc = p.add(osc).unwrap();
    let out = p.add(Node::new(Kind::Output)).unwrap();
    let (from, to) = (p.nodes[osc].id, p.nodes[out].id);
    p.cables.push(Cable {
        from,
        output: 0,
        to,
        input: 0,
        amount: 1.,
    });
    p.check().unwrap();
    p
}
fn sing(p: &modular::Patch, key: u8, frames: usize) -> Vec<f32> {
    let mut engine = Engine::new(p, 120).unwrap();
    let mut pcm = vec![0f32; frames * 2];
    for (b, pcm) in pcm.chunks_mut(512).enumerate() {
        let on = [(0, key, 127)];
        engine.process(pcm, if b == 0 { &on } else { &[] }, b as u64 * 256);
    }
    pcm.chunks_exact(2).map(|f| f[0]).collect()
}
fn hertz(key: u8) -> f64 {
    440. * ((key as f64 - 69.) / 12.).exp2()
}

/// The worst that can be asked for: every harmonic a cycle has room for, as
/// loud as a saw has them.
#[test]
fn imported_tables_stay_clean_at_every_pitch() {
    let mut worst = f64::MIN;
    for size in [2048, 256, 600] {
        let saw = |_: usize, t: f32| 1. - 2. * t;
        let own = Own::new("saw", &row(2, size, saw), size).unwrap();
        for key in [33, 57, 69, 81, 93, 105, 115] {
            for (name, y) in [
                ("synth", hold(&bare(&own, &[]), key, 40_000)),
                ("module", sing(&module(&own, &[]), key, 40_000)),
            ] {
                // Nobody hears more than 18 kHz.
                let stray = strays(&y[4_000..], hertz(key), 18_000.);
                worst = worst.max(stray);
                assert!(
                    stray < -80.,
                    "{name}, {size} a cycle, key {key}: {stray:.1} dB"
                );
            }
        }
    }
    println!("whatever is no harmonic stays below {worst:.1} dB, up to 18 kHz");
}
#[test]
fn a_table_plays_at_the_pitch_of_the_key_in_every_place() {
    let own = Own::new("sine", &row(3, 600, |_, t| (TURN * t).sin()), 600).unwrap();
    let mut parts = Patch::new(Instrument::Parts).with(&[
        ("osc.type", 6.),
        ("filter.cutoff", 20_000.),
        ("filter.envelope", 0.),
        ("amp_env.sustain", 100.),
    ]);
    parts.waves[0] = Some(own.clone());
    let mut phase = module(&own, &[]);
    // The same led by a phase.
    let osc = &mut phase.nodes[0];
    *osc = Node {
        id: osc.id,
        waves: osc.waves.take(),
        ..Node::new(Kind::PhaseTable)
    };
    let to = osc.id;
    let phasor = phase.add(Node::new(Kind::Phasor)).unwrap();
    let from = phase.nodes[phasor].id;
    phase.cables.push(Cable {
        from,
        output: 0,
        to,
        input: 0,
        amount: 1.,
    });
    phase.check().unwrap();
    for key in [45, 69, 88] {
        for (name, y) in [
            ("synth", hold(&bare(&own, &[]), key, 40_000)),
            ("parts", hold(&parts, key, 40_000)),
            ("module", sing(&module(&own, &[]), key, 40_000)),
            ("phase", sing(&phase, key, 40_000)),
        ] {
            assert!(y.iter().fold(0f32, |a, x| a.max(x.abs())) > 0.05, "{name}");
            // A pure tone at that place and nothing else. The factory tables
            // have no plain sine at their beginning everywhere.
            let f = hertz(key);
            let (mut s, mut c, mut all) = (0., 0., 0.);
            let x = &y[4_000..4_000 + 32_000];
            for (i, x) in x.iter().enumerate() {
                let w = 0.5 - 0.5 * (TAU * i as f64 / 32_000.).cos();
                let at = TAU * f * i as f64 / RATE as f64;
                s += *x as f64 * w * at.sin();
                c += *x as f64 * w * at.cos();
                all += (*x as f64 * w).powi(2);
            }
            let share = (s * s + c * c) / all / 32_000. * 2. * 0.75;
            assert!(
                (share - 0.5).abs() < 0.002 || (share - 1.).abs() < 0.002,
                "{name}: {share}"
            );
        }
    }
}
#[test]
fn frames_blend_in_three_ways() {
    // The same harmonic the other way round, and one more in the second.
    let two = |k: usize, t: f32| match k {
        0 => (TURN * t).sin() * 0.6,
        _ => -(TURN * t).sin() * 0.6 + (TURN * 3. * t).sin() * 0.3,
    };
    let own = Own::new("two", &row(2, 256, two), 256).unwrap();
    let table = own.table().unwrap();
    let top = table.top(1e-6);
    let level = |how, at: f32, h: usize| {
        let y: Vec<f32> = (0..256)
            .map(|i| table.blend(how, at, i as f32 / 256., top))
            .collect();
        let (s, c) = harmonics(&y);
        s[h].hypot(c[h]) as f32
    };
    let (a, b) = (
        level(Blend::Crossfade, 0., 1),
        level(Blend::Crossfade, 1., 1),
    );
    let third = level(Blend::Crossfade, 1., 3);
    assert!((a - b).abs() < 1e-3 && a > 0.4 && third > 0.2);
    let near = |x: f32, y: f32| assert!((x - y).abs() < 2e-3, "{x} instead of {y}");
    // Half way they cancel each other in a crossfade.
    near(level(Blend::Crossfade, 0.5, 1), 0.);
    near(level(Blend::Crossfade, 0.25, 1), a / 2.);
    // One of them alone, with a short way over in between.
    for at in [0., 0.2, 0.45] {
        near(level(Blend::Step, at, 1), a);
        near(level(Blend::Step, at, 3), 0.);
        near(level(Blend::Step, 1. - at, 3), third);
    }
    near(level(Blend::Step, 0.5, 3), third / 2.);
    // Every harmonic goes straight from one level to the other.
    for at in [0., 0.25, 0.5, 0.75, 1.] {
        near(level(Blend::Spectral, at, 1), a);
        near(level(Blend::Spectral, at, 3), third * at);
    }
    // The first of them is what everything did before there was a choice.
    for i in 0..8 {
        let table = dsp::table(i);
        for (at, t) in [(0., 0.1), (0.31, 0.7), (0.98, 0.99), (1., 0.)] {
            let y = table.blend(Blend::Crossfade, at, t, 3);
            for how in [Blend::Step, Blend::Spectral] {
                assert!((table.blend(how, at, t, 3) - y).abs() < 2.1);
            }
        }
    }
}
#[test]
fn every_synth_and_module_has_the_choice_of_a_blend() {
    let two = |k: usize, t: f32| if k == 0 { 1. } else { -1. } * (TURN * t).sin();
    let own = Own::new("two", &row(2, 256, two), 256).unwrap();
    let mut parts = Patch::new(Instrument::Parts).with(&[
        ("osc.type", 6.),
        ("wave.position", 50.),
        ("filter.cutoff", 20_000.),
    ]);
    parts.waves[0] = Some(own.clone());
    let loud = |y: &[f32]| y[2_000..].iter().fold(0f32, |a, x| a.max(x.abs()));
    for how in 0..3 {
        let set = [("osc1.position", 50.), ("waves.blend", how as f32)];
        let all = [
            loud(&hold(&bare(&own, &set), 60, 8_000)),
            loud(&hold(
                &parts.clone().with(&[("wave.blend", how as f32)]),
                60,
                8_000,
            )),
            loud(&sing(
                &module(&own, &[(5, 0.5), (9, how as f32)]),
                60,
                8_000,
            )),
        ];
        // They cancel, except where levels move by themselves.
        let silent = how < 2;
        assert!(all.iter().all(|x| (*x < 1e-3) == silent), "{how}: {all:?}");
    }
    // So do the tables that the wavetable synth comes with.
    let factory = |how: f32| {
        let mut p = bare(&own, &[("osc1.position", 45.), ("waves.blend", how)]);
        p.waves[0] = None;
        hold(&p, 45, 8_000)
    };
    let [a, b, c] = [0., 1., 2.].map(factory);
    let off = |a: &[f32], b: &[f32]| a.iter().zip(b).any(|(a, b)| (a - b).abs() > 1e-3);
    assert!(off(&a, &b) && off(&a, &c) && off(&b, &c));
}

/// A project that uses tables of its own everywhere it can.
fn everywhere(long: &Own, short: &Own) -> Result<Session> {
    let mut s = Session::demo()?;
    s.tracks.truncate(1);
    for i in 0..2 {
        let mut seq = Sequence::new(120, 1);
        seq.play_with(bare(if i == 0 { long } else { short }, &[]));
        let t = session::sequence::instrument_track(format!("Table {i}"), seq, 0, vec![])?;
        s.tracks.push(t);
    }
    s.tracks[2].lane.modular = module(long, &[]);
    let mut scan = Modulator::new(Mover::Scan, Home::Track);
    scan.waves = Some(short.clone());
    s.tracks[0].lane.modulation.add(scan.clone())?;
    let at = s.routing.add("Bus")?;
    scan.waves = Some(long.clone());
    let bus = s.routing.buses.iter_mut().find(|b| b.id == at).unwrap();
    bus.modulation.add(scan)?;
    Ok(s)
}
#[test]
fn projects_keep_their_tables() -> Result<()> {
    let long = Own::new("Long one", &row(200, 2048, |k, t| rich(k % 30, t)), 2048)?;
    let short = Own::new("Short one", &row(4, 256, rich), 256)?;
    let mut s = everywhere(&long, &short)?;
    let found = s.waves();
    assert!(found.len() == 2 && found.contains(&&long) && found.contains(&&short));
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("tables.tcs");
    s.save(&path, false)?;
    // However often it is used, the long one is there once.
    let size = std::fs::metadata(&path)?.len();
    let most = s
        .tracks
        .iter()
        .map(|t| t.media.frames * 8 + 200)
        .sum::<u64>()
        + 1_000_000;
    assert!(size < most, "{size}");
    let mut back = Session::open(&path)?;
    let count = |s: &mut Session| {
        let mut all = vec![];
        s.waves_mut(&mut |w| all.push(w.clone()));
        all
    };
    let (was, now) = (count(&mut s), count(&mut back));
    assert_eq!(was.len(), 5);
    assert_eq!(was, now);
    // Saved again it is the same file.
    let again = dir.path().join("again.tcs");
    back.save(&again, false)?;
    assert!(std::fs::read(&path)? == std::fs::read(&again)?);
    // What cannot be read is no reason to lose the project.
    let text = serde_json::to_string(&short)?;
    let broken: Own = serde_json::from_str(&text.replace("\"data\":\"", "\"data\":\"?"))?;
    assert!(broken.valid() && broken.cycles() == 0 && broken.table().is_none());
    assert_eq!(hold(&bare(&broken, &[]), 60, 500).len(), 500);
    Ok(())
}
#[test]
fn a_place_without_tables_takes_none() -> Result<()> {
    let own = Own::new("x", &row(1, 256, rich), 256)?;
    for kind in Instrument::ALL {
        let mut p = Patch::new(kind);
        let text = serde_json::to_string(&p)?;
        assert!(
            !text.contains("waves"),
            "nothing is written before there is one"
        );
        for i in 0..2 {
            p.waves = [None, None];
            p.waves[i] = Some(own.clone());
            let back = serde_json::from_str::<Patch>(&serde_json::to_string(&p)?);
            assert_eq!(back.is_ok(), i < kind.tables().len(), "{kind:?} {i}");
            assert!(back.is_err() || back.unwrap() == p);
        }
        for id in kind.tables() {
            assert!(kind.layout().find(id).is_some());
        }
    }
    let mut p = module(&own, &[]);
    let osc = p.nodes[0].id;
    p.node_mut(osc).unwrap().kind = Kind::Svf;
    assert!(p.check().is_err());
    let mut lfo = Modulator::new(Mover::Lfo, Home::Track);
    lfo.waves = Some(own);
    let mut all = Modulators {
        last: 1,
        ..Default::default()
    };
    lfo.id = 1;
    all.list.push(lfo);
    assert!(!all.valid());
    Ok(())
}
#[test]
fn slow_waves_come_out_of_a_table_too() {
    use crate::audio::modulation::kernel::{Moment, State};
    let steps = |k: usize, t: f32| match k {
        0 => (TURN * t).sin(),
        _ => (TURN * 2. * t).sin(),
    };
    let own = Own::new("slow", &row(2, 256, steps), 256).unwrap();
    let table = own.table().unwrap();
    let m = Modulator::new(Mover::Scan, Home::Track);
    for (position, turns) in [(0., 1.), (1., 2.)] {
        let mut p = m.params.clone();
        p[1] = position;
        // By the clock of the song, one cycle in a beat.
        (p[2], p[7]) = (1., 0.);
        for i in 0..40 {
            let mut now = Moment {
                beat: i as f64 / 40.,
                tempo: 1. / 24_000.,
                ..Moment::default()
            };
            now.frame = now.beat * 24_000.;
            let mut s = State::default();
            s.advance_on(Some(&table), m.kind, &p, &now, 0., &[]);
            let mut out = [0.];
            s.give_on(Some(&table), m.kind, &p, &now, 1, &mut out);
            let beats = crate::audio::modulation::kernel::Lengths::beats(p[4]);
            let t = (now.beat / beats).fract() as f32;
            let want = (TURN * turns * t).sin();
            assert!((out[0] - want).abs() < 2e-3, "{} {want}", out[0]);
        }
    }
    // The module of the canvas reads it at the same speed as its own ones.
    let mut p = module(&own, &[]);
    let osc = &mut p.nodes[0];
    *osc = Node {
        id: osc.id,
        waves: osc.waves.take(),
        ..Node::new(Kind::TableLfo)
    };
    osc.params[1] = 40.;
    let y = sing(&p, 60, 6_000);
    let top = y.iter().fold(0f32, |a, x| a.max(*x));
    assert!(top > 0.1, "{top}");
    for i in 0..1_200 {
        let want = (TURN * i as f32 / 1_200.).sin() * top;
        assert!(
            (y[2_400 + i] - want).abs() < top * 0.01,
            "{} {want}",
            y[2_400 + i]
        );
    }
}
#[test]
fn tables_are_shared_and_forgotten_in_turn() {
    let own = |n: usize| Own::new("x", &row(1, 64, |_, t| rich(n, t)), 64).unwrap();
    let (a, b) = (own(1).table().unwrap(), own(1).table().unwrap());
    assert!(Arc::ptr_eq(&a, &b), "the same cycles are one table");
    assert!(!Arc::ptr_eq(&a, &own(2).table().unwrap()));
    assert_eq!(instruments::Kind::Parts.tables().len(), 1);
}

/// Interleaved frames of a tone whose harmonics fade out from the top.
fn tone(key: f64, seconds: f64, bend: impl Fn(f64) -> f64) -> Vec<f32> {
    let frames = (seconds * RATE as f64) as usize;
    let mut phase = 0.3f64;
    let mut out = vec![];
    for i in 0..frames {
        let t = i as f64 / frames as f64;
        let hz = 440. * ((key + bend(t) - 69.) / 12.).exp2();
        phase = (phase + hz / RATE as f64).fract();
        // From one harmonic at the beginning to twelve at the end.
        let y = (1..=12).filter(|h| *h as f64 * hz < 20_000.).map(|h| {
            let level = (1. + t * 11. - (h - 1) as f64).clamp(0., 1.) / h as f64;
            level * (std::f64::consts::TAU * h as f64 * phase + 0.4 * h as f64).sin()
        });
        let y = (y.sum::<f64>() * 0.4) as f32;
        out.extend([y, y]);
    }
    out
}
fn sizes(cycle: &[f32]) -> Vec<f64> {
    let (s, c) = harmonics(cycle);
    s.iter().zip(&c).map(|(s, c)| s.hypot(*c)).collect()
}

#[test]
fn a_recording_is_cut_into_cycles_at_its_pitch() -> Result<()> {
    // Keys between the notes, low and high, and one that bends.
    for (key, seconds, bend) in [
        (33.4, 2., 0.),
        (57., 1.5, 0.),
        (60.27, 1., 0.),
        (84.9, 1., 0.),
        (50., 2., 0.6),
    ] {
        let sound = tone(key, seconds, |t| bend * (t * 6.).sin());
        let (own, found) = cut("Voice", &sound, 32)?;
        assert!((found - key).abs() < 0.05 + bend, "{key}: found {found}");
        assert_eq!((own.cycles(), own.size()), (32, 2048));
        let hz = 440. * ((key - 69.) / 12.).exp2();
        let first = sizes(&own.cycle(0))[1];
        let mut worst = 0f64;
        for i in 0..32 {
            let all = sizes(&own.cycle(i));
            let t = (i as f64 + 0.5) / 32.;
            // The fundamental rises from zero everywhere.
            let (s, c) = harmonics(&own.cycle(i));
            assert!(c[1].abs() < s[1] * 0.02, "{key}: {} {}", s[1], c[1]);
            for (h, now) in all.iter().enumerate().take(40).skip(1) {
                let there = h <= 12 && h as f64 * hz < 20_000.;
                let want = match there {
                    true => (1. + t * 11. - (h - 1) as f64).clamp(0., 1.) / h as f64,
                    false => 0.,
                };
                worst = worst.max((now / first - want).abs());
            }
        }
        println!("key {key}: harmonics within {:.1} dB", 20. * worst.log10());
        assert!(
            worst < if bend > 0. { 0.06 } else { 0.03 },
            "{key}: {worst}"
        );
    }
    Ok(())
}
#[test]
fn a_table_cut_from_a_sound_plays_like_it() -> Result<()> {
    // A steady one, so that every cycle has to be the same.
    let key = 57.;
    let sound: Vec<f32> = tone(key, 1., |_| 0.).split_off(RATE as usize * 2 - 20_000);
    let (own, _) = cut("Steady", &sound, 8)?;
    let x = hold(&bare(&own, &[("osc1.position", 50.)]), 57, 48_000);
    let size = |x: &[f32], h: f64| {
        let step = std::f64::consts::TAU * h * hertz(57) / RATE as f64;
        let n = x.len();
        let (mut s, mut c) = (0f64, 0f64);
        for (i, y) in x.iter().enumerate() {
            let w = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n as f64).cos();
            let (a, b) = (step * i as f64).sin_cos();
            (s, c) = (s + *y as f64 * a * w, c + *y as f64 * b * w);
        }
        s.hypot(c) / n as f64
    };
    let mono: Vec<f32> = sound.chunks_exact(2).map(|f| f[0]).collect();
    let (a, b) = (size(&mono, 1.), size(&x[24_000..], 1.));
    for h in 2..=10 {
        let (a, b) = (size(&mono, h as f64) / a, size(&x[24_000..], h as f64) / b);
        assert!((a - b).abs() < 0.02, "harmonic {h}: {a} {b}");
    }
    Ok(())
}
#[test]
fn sounds_without_a_pitch_are_not_cut() {
    let mut seed = 5u32;
    let noise: Vec<f32> = (0..RATE as usize)
        .map(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) as f32 / 65_536. - 0.5
        })
        .flat_map(|x| [x, x])
        .collect();
    assert!(cut("Noise", &noise, 64).is_err());
    assert!(cut("Silence", &vec![0.; 96_000], 64).is_err());
    assert!(cut("Short", &tone(60., 0.005, |_| 0.), 64).is_err());
    // Few periods make few cycles.
    let (own, _) = cut("Few", &tone(45., 0.1, |_| 0.), 64).unwrap();
    assert_eq!(own.cycles(), 11);
}
#[test]
fn a_clip_or_its_marked_region_becomes_a_track() -> Result<()> {
    let mut s = Session::default();
    // One note, then a higher one.
    let mut sound = tone(48., 1., |_| 0.);
    sound.extend(tone(64., 1., |_| 0.));
    let dir = file("Notes.wav", &[], 2, 32)?;
    let path = dir.path().join("Notes.wav");
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut out = hound::WavWriter::create(&path, spec)?;
    sound.iter().try_for_each(|x| out.write_sample(*x))?;
    out.finalize()?;
    s.tracks.push(session::import(&path)?);
    for (brace, key) in [
        ((0, RATE as u64), 48),
        ((RATE as u64 + 2_000, RATE as u64 * 2), 64),
    ] {
        s.tracks[0].lane.clips[0].brace = Some(brace);
        let t = s.wave_track(0, 0, 32)?;
        let seq = t.lane.sequence.as_ref().unwrap();
        assert_eq!((seq.notes.len(), seq.notes[0].key), (1, key));
        let patch = seq.patch.as_ref().unwrap();
        assert_eq!(patch.waves[0].as_ref().unwrap().cycles(), 32);
        assert_eq!(t.lane.clips[0].start, brace.0);
        let mut whole = s.clone();
        whole.tracks.push(t);
        let path = dir.path().join(format!("{key}.tcs"));
        whole.save(&path, false)?;
        assert_eq!(Session::open(&path)?.waves().len(), 1);
    }
    Ok(())
}
