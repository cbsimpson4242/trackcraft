// SPDX-License-Identifier: GPL-3.0-or-later
//! Curves over the life of a note, measured in what each instrument plays.
use super::*;
use crate::audio::{
    instruments::{Kind, Patch, Zone},
    tests::render,
    Graph,
};
use session::{
    bank,
    expression::{Curves, Lane, LIFE},
    notefx::{self, Chain, Device},
    sequence::{instrument_track, Expression},
    sequence_track, Instrument, Note, Sample, Sequence, BAR,
};
use std::f64::consts::TAU;

const LOW: f64 = 220.;
fn recording(frames: usize) -> Vec<f32> {
    (0..frames)
        .flat_map(|i| [(TAU * LOW * i as f64 / RATE as f64).sin() as f32 * 0.4; 2])
        .collect()
}
/// One note of a whole bar, two seconds long.
fn long(key: u8, expression: Expression) -> Sequence {
    let mut seq = Sequence::new(120, 2);
    seq.notes = vec![Note {
        tick: 0,
        key,
        len: BAR,
        velocity: 100,
        expression,
        ops: Default::default(),
    }];
    seq
}
/// Every built-in instrument with a steady sound at 220 Hz on its key.
pub(in crate::audio) fn all() -> Vec<(String, u8)> {
    let kinds = Kind::ALL.iter().map(|k| k.name().to_string());
    let older = ["Synth", "Kit", "One sample"].map(String::from);
    let key = |n: &String| match n.as_str() {
        "Drum machine" => 36,
        "Kit" => 57,
        _ => 57,
    };
    kinds.chain(older).map(|n| (n.clone(), key(&n))).collect()
}
pub(in crate::audio) fn track(name: &str, expression: Expression) -> Result<session::Track> {
    let key = all().iter().find(|x| x.0 == name).unwrap().1;
    let mut seq = long(key, expression);
    if let Some(kind) = Kind::ALL.into_iter().find(|k| k.name() == name) {
        let held: &[(&str, f32)] = match kind {
            Kind::Polysynth | Kind::Wavetable | Kind::Sampler | Kind::Parts => &[
                ("amp_env.attack", 0.),
                ("amp_env.sustain", 100.),
                ("filter.cutoff", 20_000.),
                ("filter.envelope", 0.),
                ("filter.track", 0.),
                ("filter.resonance", 0.),
            ],
            Kind::Fm => &[("op1_env.sustain", 100.), ("lfo1_to.pitch", 0.)],
            Kind::Phase => &[("op1_env.sustain", 100.), ("bend_env.sustain", 100.)],
            Kind::Organ => &[
                ("low.bar16", 0.),
                ("low.bar5", 0.),
                ("speaker.speed", 0.),
                ("percussion.click", 0.),
            ],
            Kind::Drums => &[],
            // A tube of 220 Hz with nothing but its first mode.
            Kind::Drum => &[
                ("hit.model", 24.),
                ("hit.decay", 10_000.),
                ("knob.a", 0.),
                ("knob.b", 0.),
                ("knob.c", 100.),
                ("knob.d", 0.),
                ("knob.e", 0.),
            ],
        };
        let mut patch = Patch::new(kind).with(held);
        let mut samples = vec![];
        if kind == Kind::Sampler {
            patch.zones = vec![Zone::new("A3".into(), 0, 200_000, 57)];
            samples = vec![bank::keep(&recording(200_000))?];
        }
        if kind == Kind::Drums {
            patch.pad_mut(0).sample = Some(0);
            for (id, x) in [("engine", 1.), ("decay", 10_000.), ("a", 100.), ("b", 0.)] {
                assert!(patch.set(&format!("pad01.{id}"), x));
            }
            samples = vec![bank::keep(&recording(200_000))?];
        }
        seq.play_with(patch);
        return instrument_track(name.into(), seq, 0, samples);
    }
    let source = recording(200_000);
    let mut data: &[f32] = &[];
    match name {
        "Kit" => {
            seq.instrument = Instrument::Drums;
            seq.release = 160;
        }
        "One sample" => {
            seq.instrument = Instrument::Sampler;
            seq.sample = Some(Sample {
                len: 200_000,
                root: 57,
            });
            data = &source;
        }
        _ => {}
    }
    sequence_track(name.into(), seq, session::Voice::Sine, 0, data)
}
pub(in crate::audio) fn session(t: session::Track) -> Session {
    Session {
        tracks: vec![t],
        ..Default::default()
    }
}
/// Played from its stored audio, and by the engine.
fn both(name: &str, expression: Expression) -> Result<[Vec<f32>; 2]> {
    let mut s = session(track(name, expression)?);
    let file = render(&s)?;
    s.tracks[0].lane.sequence.as_mut().unwrap().fx =
        Chain(vec![Device::new(notefx::Kind::Transpose)]);
    Ok([file, render(&s)?])
}
fn with(lane: Lane, points: &[(f64, i16)]) -> Expression {
    let points = points.iter().map(|p| ((p.0 * LIFE as f64) as u16, p.1));
    Expression {
        curves: Curves::default().with(lane, points.collect()),
        ..Default::default()
    }
}
/// Cents from 220 Hz in a short window around a frame, from the phase that a
/// partial near `about` cents gains over part of it.
fn cents(x: &[f32], at: usize, about: f64) -> f64 {
    const SIZE: usize = 2400;
    const HOP: usize = 200;
    let hertz = LOW * (about / 1200.).exp2();
    let phase = |from: usize| {
        let (mut re, mut im) = (0., 0.);
        for i in 0..SIZE {
            let w = 0.5 - 0.5 * (TAU * i as f64 / SIZE as f64).cos();
            let (s, c) = (TAU * hertz * i as f64 / RATE as f64).sin_cos();
            let y = x[(from + i) * 2] as f64 * w;
            (re, im) = (re + y * c, im - y * s);
        }
        im.atan2(re)
    };
    let from = at - SIZE / 2 - HOP / 2;
    let turn = TAU * hertz * HOP as f64 / RATE as f64;
    let off = (phase(from + HOP) - phase(from) - turn).rem_euclid(TAU);
    let off = if off > TAU / 2. { off - TAU } else { off };
    let found = hertz + off / TAU * RATE as f64 / HOP as f64;
    1200. * (found / LOW).log2()
}
fn rms(x: &[f32], at: usize) -> f64 {
    let part = &x[(at - 1200) * 2..(at + 1200) * 2];
    (part.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / part.len() as f64).sqrt()
}

#[test]
fn every_instrument_follows_a_curve_of_pitch() -> Result<()> {
    // Up a fifth, back, and down, with a stay at each.
    let curve = [
        (0., 0),
        (0.15, 0),
        (0.3, 700),
        (0.45, 700),
        (0.5, 200),
        (0.7, 200),
        (0.8, -300),
    ];
    // The older kit has a tom at its own pitch.
    for (name, _) in all().iter().filter(|x| x.0 != "Kit") {
        for (x, how) in both(name, with(Lane::Pitch, &curve))?
            .iter()
            .zip(["stored", "played"])
        {
            for (t, want) in [
                (0.1, 0.),
                (0.225, 350.),
                (0.38, 700.),
                (0.6, 200.),
                (0.75, -50.),
                (0.9, -300.),
            ] {
                let found = cents(x, (t * 96_000.) as usize, want);
                let near = if t == 0.225 || t == 0.75 { 14. } else { 3. };
                assert!(
                    (found - want).abs() < near,
                    "{name}, {how}: {found:.1} cents at {t}, not {want}"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn every_instrument_follows_curves_of_level_and_place() -> Result<()> {
    let curve = [(0., 1000), (0.2, 1000), (0.4, 250), (0.6, 250), (0.8, 2000)];
    for (name, _) in all() {
        let [rest, _] = both(&name, Expression::default())?;
        for x in both(&name, with(Lane::Gain, &curve))? {
            for (t, want) in [(0.15, 1.), (0.3, 0.625), (0.5, 0.25), (0.7, 1.125)] {
                let at = (t * 96_000.) as usize;
                let found = rms(&x, at) / rms(&rest, at);
                assert!(
                    (found / want - 1.).abs() < 0.05,
                    "{name}: {found:.3} at {t}, not {want}"
                );
            }
        }
        // From the left to the right. Each side only loses.
        for x in both(&name, with(Lane::Pan, &[(0.2, -1000), (0.6, 1000)]))? {
            let side = |at: usize, c: usize| {
                let part = x[at * 2..(at + 2400) * 2].iter().skip(c).step_by(2);
                part.fold(0f32, |m, v| m.max(v.abs()))
            };
            assert!(side(12_000, 1) < 1e-6 && side(12_000, 0) > 1e-3, "{name}");
            assert!(side(70_000, 0) < 1e-6 && side(70_000, 1) > 1e-3, "{name}");
        }
    }
    Ok(())
}

#[test]
fn pressure_and_timbre_reach_every_instrument_that_has_a_use_for_them() -> Result<()> {
    let up = [(0., 0), (0.3, 0), (0.5, 1000)];
    for (name, _) in all() {
        let quiet = both(&name, Expression::default())?;
        for lane in [Lane::Pressure, Lane::Timbre] {
            let x = both(&name, with(lane, &up))?;
            // Stored and played agree, and nothing changes before it moves.
            let gap = |a: &[f32], b: &[f32], from: usize, to: usize| {
                let pairs = a[from * 2..to * 2].iter().zip(&b[from * 2..to * 2]);
                pairs.fold(0f32, |m, (a, b)| m.max((a - b).abs()))
            };
            assert!(gap(&x[0], &x[1], 0, 95_000) < 1e-5, "{name} {lane:?}");
            assert!(gap(&x[0], &quiet[0], 0, 28_000) < 1e-5, "{name} {lane:?}");
            let older = matches!(&*name, "Synth" | "Kit" | "One sample");
            // The settings that these patches have at rest.
            let used = match (&*name, lane) {
                (_, Lane::Pressure) => older || matches!(&*name, "Drum machine" | "FM synth"),
                _ => matches!(&*name, "FM synth" | "Phase synth"),
            };
            let change = gap(&x[0], &quiet[0], 60_000, 90_000);
            assert!(!used || change > 1e-3, "{name} {lane:?}: {change}");
        }
    }
    Ok(())
}

#[test]
fn a_seek_into_a_curve_lands_on_it() -> Result<()> {
    let slide = with(Lane::Pitch, &[(0.1, 0), (0.6, 1200), (0.9, -1200)]);
    for (name, _) in all() {
        let mut s = session(track(&name, slide)?);
        s.tracks[0].lane.sequence.as_mut().unwrap().fx =
            Chain(vec![Device::new(notefx::Kind::Transpose)]);
        let whole = render(&s)?;
        let start = 40_007;
        let mut graph = Graph::new(&s, start, false)?;
        let mut pcm = vec![];
        let mut buf = [[0.; 2]; BLOCK];
        while pcm.len() < 40_000 {
            let n = graph.block(&mut buf)?;
            pcm.extend(buf[..n].iter().flatten().copied());
        }
        let there = &whole[start as usize * 2..];
        let gap = pcm.iter().zip(there).skip(2_000);
        let gap = gap.fold(0f32, |m, (a, b)| m.max((a - b).abs()));
        assert!(gap < 2e-3, "{name}: {gap}");
    }
    Ok(())
}

#[test]
fn a_clip_that_starts_inside_a_note_takes_its_part_of_the_curve() -> Result<()> {
    let mut s = session(track("Synth", with(Lane::Pitch, &[(0., 0), (1., 1200)]))?);
    let lane = &mut s.tracks[0].lane;
    lane.sequence.as_mut().unwrap().fx = Chain(vec![Device::new(notefx::Kind::Transpose)]);
    let clip = &mut lane.clips[0];
    (clip.offset, clip.len) = (48_000, 48_000);
    let x = render(&s)?;
    for (at, want) in [(4_000, 650.), (24_000, 900.), (43_000, 1137.)] {
        let found = cents(&x, at, want);
        assert!((found - want).abs() < 14., "{found} at {at}, not {want}");
    }
    Ok(())
}

#[test]
fn a_modular_patch_follows_its_notes_too() -> Result<()> {
    use crate::audio::modular::{Cable, Kind as Node, Node as Module, Patch};
    let mut patch = Patch {
        enabled: true,
        ..Patch::default()
    };
    // Oscillator and envelope into an amplifier.
    let nodes: [(Node, &[(usize, f32)]); 4] = [
        (Node::Oscillator, &[(4, 0.5)]),
        (Node::Envelope, &[(0, 1.), (2, 1.), (3, 50.)]),
        (Node::Amp, &[]),
        (Node::Output, &[]),
    ];
    for (kind, set) in nodes {
        let mut n = Module::new(kind);
        set.iter().for_each(|&(i, v)| n.params[i] = v);
        patch.add(n)?;
    }
    let ids: Vec<u16> = patch.nodes.iter().map(|n| n.id).collect();
    for (from, to, input) in [(0, 2, 0), (1, 2, 1), (2, 3, 0)] {
        patch.connect(Cable {
            from: ids[from],
            output: 0,
            to: ids[to],
            input,
            amount: 1.,
        })?;
    }
    let play = |x: Expression, live: bool| -> Result<Vec<f32>> {
        let mut s = session(track("Synth", x)?);
        s.tracks[0].lane.modular = patch.clone();
        if live {
            s.tracks[0].lane.sequence.as_mut().unwrap().fx =
                Chain(vec![Device::new(notefx::Kind::Transpose)]);
        }
        render(&s)
    };
    let curve = [(0., 0), (0.2, 0), (0.3, 700), (0.5, 700), (0.6, -500)];
    for live in [false, true] {
        let rest = play(Expression::default(), live)?;
        let x = play(with(Lane::Pitch, &curve), live)?;
        for (t, want) in [(0.15, 0.), (0.4, 700.), (0.8, -500.)] {
            let found = cents(&x, (t * 96_000.) as usize, want);
            assert!((found - want).abs() < 3., "{found} at {t}, live {live}");
        }
        let x = play(with(Lane::Gain, &[(0.2, 1000), (0.4, 250)]), live)?;
        let part = rms(&x, 60_000) / rms(&rest, 60_000);
        assert!((part - 0.25).abs() < 0.01, "{part}, live {live}");
        let x = play(with(Lane::Pressure, &[(0.2, 0), (0.4, 1000)]), live)?;
        let part = rms(&x, 60_000) / rms(&rest, 60_000);
        assert!((part - 2.).abs() < 0.05, "{part}, live {live}");
        // End points from before the curves stay out, as they always did.
        let old = Expression {
            slide: 700,
            pressure: -50,
            ..Default::default()
        };
        assert!(play(old, live)? == rest);
    }
    Ok(())
}
/// Where a block begins says nothing about a note, and depends on how late the
/// devices behind it are.
#[test]
fn curves_are_read_at_the_same_frames_however_time_is_divided() -> Result<()> {
    let curve = with(Lane::Gain, &[(0., 0), (0.3, 900), (0.7, 100), (1., 600)]);
    let plain = Expression {
        slide: 700,
        pressure: 40,
        ..Default::default()
    };
    for (expression, fx) in [
        (curve, vec![]),
        (curve, vec![Device::new(notefx::Kind::Transpose)]),
        (plain, vec![]),
    ] {
        let mut seq = long(57, expression);
        seq.notes[0].tick = 7;
        seq.fx = Chain(fx);
        let mut t = sequence_track("Keys".into(), seq, session::Voice::Saw, 0, &[])?;
        t.lane.clips[0].start = 131;
        let s = session(t);
        let t = &s.tracks[0];
        let read = |sizes: &[u64]| -> Result<Vec<_>> {
            let mut n = Notes::prepare(&s, t, true, s.sections().into())?.context("no notes")?;
            n.whole = true;
            let (mut at, mut out) = (0, vec![]);
            for size in sizes.iter().cycle() {
                if at >= 40_000 {
                    break;
                }
                let end = at + size;
                n.begin(at, at == 0);
                let c = &t.lane.clips[0];
                if c.start < end {
                    let begin = c.start.max(at);
                    n.clip(c, begin, c.end().min(end), c.offset + begin - c.start, 0)?;
                }
                n.finish(end);
                let told = n
                    .touches
                    .iter()
                    .map(|t| (at + t.at as u64, t.lane, t.value));
                out.extend(told.filter(|t| t.0 < 40_000));
                at = end;
            }
            out.sort_by_key(|t| t.0);
            Ok(out)
        };
        let all = read(&[BLOCK as u64])?;
        assert!(all.len() > 100, "{}", all.len());
        for sizes in [&[64][..], &[1], &[97, 5, 211], &[256, 13]] {
            let other = read(sizes)?;
            let n = all.iter().zip(&other).position(|(a, b)| a != b);
            assert_eq!((n, other.len()), (None, all.len()), "{sizes:?}");
        }
    }
    Ok(())
}
