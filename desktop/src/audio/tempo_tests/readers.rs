// SPDX-License-Identifier: GPL-3.0-or-later
//! Everything that keeps to beats, over a ramp, a jump and a change of meter.
//! The measure is the same song in hundreds of short steps of one tempo each,
//! which end on the frames where the map has the curve. Whoever reads the
//! tempo of a section's start, or adds up blocks, comes out elsewhere.
use super::*;
use crate::audio::{
    automation::{Owner, Param},
    instruments,
    modulation::{self, Home, Kind as Mover, Modulator},
};
use session::notefx;

const STEPS: usize = 48;
const BEATS: usize = 7;

/// The curve that all of them go along.
fn bend(s: &mut Session) -> Result<()> {
    s.retime(
        &[
            point(0., 80., true),
            point(3., 190., true),
            point(4., 100., false),
            point(5., 150., true),
            point(7., 90., false),
        ],
        &[meter(0., 3, 8), meter(3., 4, 4)],
    )?;
    Ok(())
}
/// The same in steps, each as long as its part of the curve.
fn stairs(s: &mut Session, map: &[session::Section]) -> Result<()> {
    let at = |i: usize| i as f64 / STEPS as f64;
    let place = |i: usize| tempo::place(map, at(i));
    let step = |i: usize| {
        let bpm = 60. * RATE as f64 / STEPS as f64 / (place(i + 1) - place(i));
        point(at(i), bpm, false)
    };
    let points: Vec<_> = (0..BEATS * STEPS).map(step).collect();
    s.retime(&points, &[meter(0., 3, 8), meter(3., 4, 4)])?;
    Ok(())
}
/// The song on the curve, in steps, and in one tempo.
fn three(s: &Session) -> Result<[Session; 3]> {
    let mut all = [s.clone(), s.clone(), s.clone()];
    bend(&mut all[0])?;
    let map = all[0].sections();
    stairs(&mut all[1], &map)?;
    all[2].retime(
        &[point(0., 80., false)],
        &[meter(0., 3, 8), meter(3., 4, 4)],
    )?;
    for s in &mut all {
        // Notes that are not played by the mix are worked out before.
        s.refit_audio()?;
    }
    Ok(all)
}
/// How far apart two mixes are, by their level over time: nothing is zero, and
/// one is nothing in common.
fn apart(a: &[f32], b: &[f32]) -> f32 {
    let level = |x: &[f32]| -> Vec<f32> {
        let all = x.chunks(2 * 480).flat_map(|x| {
            [0, 1].map(|c| {
                let sum: f32 = x.iter().skip(c).step_by(2).map(|x| x * x).sum();
                (sum / 480.).sqrt()
            })
        });
        all.collect()
    };
    let (a, b) = (level(a), level(b));
    let far: f32 = a.iter().zip(&b).map(|(a, b)| (a - b).abs()).sum();
    far / a.iter().chain(&b).sum::<f32>().max(1e-6)
}
/// Hear a song in all three ways. Gives how far the curve is from the steps,
/// and from the one tempo.
fn judged(s: &Session) -> Result<(f32, f32)> {
    let all = three(s)?;
    let long = tempo::frame(&all[0].sections(), BEATS as f64) as usize * 2;
    let [a, b, c] = [&all[0], &all[1], &all[2]].map(super::super::tests::render);
    let (a, b, c) = (a?, b?, c?);
    let cut = |x: &[f32]| x[..x.len().min(long)].to_vec();
    let (a, b, c) = (cut(&a), cut(&b), cut(&c));
    ensure!(a.iter().any(|x| x.abs() > 1e-4), "silent");
    Ok((apart(&a, &b), apart(&a, &c)))
}
/// Whether a setting is a choice of clocks, and which one follows the song.
fn clocked(all: &[&str]) -> Option<usize> {
    all.iter().position(|x| {
        let x = x.to_lowercase();
        x.contains("tempo") || x == "beats" || x == "song"
    })
}
/// A second of tone in stereo with short gaps, whatever the tempo.
fn bursts() -> Result<session::Track> {
    session::create("Bursts".into(), |w| {
        for n in 0..RATE as u64 * 5 {
            let part = (n % 9_600) as f32 / 9_600.;
            let x = (n as f32 * 0.07).sin() * 0.4 * (-part * 6.).exp();
            w.write_sample(x)?;
            w.write_sample(x * 0.8)?;
        }
        Ok(())
    })
}
/// A tone that never changes, as long.
fn tone() -> Result<session::Track> {
    session::create("Tone".into(), |w| {
        for n in 0..RATE as u64 * 5 {
            let x = (n as f32 * 0.05).sin() * 0.4;
            w.write_sample(x)?;
            w.write_sample(x)?;
        }
        Ok(())
    })
}
fn tune() -> Result<Sequence> {
    let mut q = Sequence::new(120, 2);
    for (i, key) in [50, 57, 62, 54, 66, 59, 45, 52, 64, 50]
        .into_iter()
        .enumerate()
    {
        q.toggle(i as u32 * 360, key, 330, 100)?;
    }
    Ok(q)
}
fn alone(t: session::Track) -> Session {
    Session {
        tracks: vec![t],
        ..Session::default()
    }
}
/// What went wrong, for all kinds at once.
struct Verdict {
    what: &'static str,
    near: f32,
    bad: Vec<String>,
    count: usize,
}
impl Verdict {
    fn new(what: &'static str, near: f32) -> Self {
        Self {
            what,
            near,
            bad: vec![],
            count: 0,
        }
    }
    /// `moves`: with nothing else that depends on the tempo, one tempo has to
    /// sound different, or the test hears nothing of the clock.
    fn take(&mut self, name: &str, s: &Session, moves: bool) {
        self.count += 1;
        match judged(s) {
            Ok((near, _)) if near > self.near => self.bad.push(format!("{name}: {near:.3} away")),
            Ok((near, far)) if moves && far < near * 4. + 0.004 => self
                .bad
                .push(format!("{name}: {near:.4}, in one tempo {far:.4}")),
            Ok(_) => {}
            Err(e) => self.bad.push(format!("{name}: {e:#}")),
        }
    }
    fn end(self, least: usize) {
        println!("{} {}: {} wrong", self.count, self.what, self.bad.len());
        assert!(
            self.bad.is_empty(),
            "{}:\n{}",
            self.what,
            self.bad.join("\n")
        );
        assert!(SLOW || self.count >= least, "only {}", self.count);
    }
}
/// All of them, or some without optimization.
fn some<T>(all: impl Iterator<Item = T>) -> impl Iterator<Item = T> {
    all.step_by(if SLOW { 9 } else { 1 })
}

#[test]
fn synced_modulators_keep_to_the_curve() -> Result<()> {
    let mut v = Verdict::new("modulators", 0.02);
    for kind in some(Mover::ALL.into_iter()) {
        let mut m = Modulator::new(kind, Home::Track);
        let mut synced = false;
        for (x, spec) in m.params.iter_mut().zip(kind.specs()) {
            if let sound::Unit::Choice(all) = spec.unit {
                if let Some(i) = clocked(all) {
                    (*x, synced) = (i as f32, true);
                }
                if let Some(i) = all.iter().position(|x| *x == "With the song") {
                    *x = i as f32;
                }
                synced |= all.contains(&"1/16 T");
            }
        }
        if kind == Mover::Steps {
            // Up and down, from step to step.
            let own = kind.specs().iter().map(|s| s.name.starts_with("Step "));
            let steps: Vec<usize> = (0..).zip(own).filter(|x| x.1).map(|x| x.0).collect();
            steps
                .iter()
                .enumerate()
                .for_each(|(k, i)| m.params[*i] = (k % 2) as f32);
        }
        if !synced {
            continue;
        }
        for (what, track) in [
            ("tone", tone()?),
            (
                "notes",
                session::sequence_track("Keys".into(), tune()?, Voice::Saw, 0, &[])?,
            ),
        ] {
            let mut s = alone(track);
            let all = &mut s.tracks[0].lane.modulation;
            let other = Modulator::new(Mover::Lfo, Home::Track).with(&[("Rate", 2.3)]);
            let modulator = all.add(other)?;
            let id = all.add(m.clone())?;
            for k in 0..kind.feeds().len() {
                let from = modulation::Input {
                    modulator,
                    output: 0,
                };
                all.wire(id, k, Some(from))?;
            }
            modulation::assign(&mut s, Owner::Track(0), id, 0, &Param::Volume, -0.5)?;
            // An envelope of beats starts with a note.
            let still = matches!(kind, Mover::Path);
            v.take(&format!("{kind:?} on {what}"), &s, what == "tone" && !still);
        }
    }
    v.end(12);
    Ok(())
}

/// A sound device with everything it has set to beats, if it has any.
fn synced(kind: sound::Kind) -> Option<sound::Module> {
    let mut m = sound::Module::new(kind);
    let mut synced = false;
    for (x, spec) in m.params.iter_mut().zip(kind.specs()) {
        match spec.unit {
            sound::Unit::Switch if spec.name.ends_with("ync") => (*x, synced) = (1., true),
            _ if spec.name.ends_with("LFO") => *x = 4.,
            sound::Unit::Choice(all) => {
                if let Some(i) = clocked(all) {
                    (*x, synced) = (i as f32, true);
                }
            }
            sound::Unit::Beats | sound::Unit::Bars => {
                synced = true;
                *x = spec.default.min(0.75);
            }
            _ if spec.name == "Beats" => *x = 0.5,
            _ if spec.name == "Mix" => *x = 0.6,
            _ => {}
        }
    }
    synced.then_some(m)
}
#[test]
fn synced_audio_effects_keep_to_the_curve() -> Result<()> {
    let mut v = Verdict::new("audio effects", 0.06);
    for kind in some(sound::Kind::ALL.into_iter()) {
        let Some(m) = synced(kind) else { continue };
        let mut s = alone(bursts()?);
        s.tracks[0].lane.sound.enabled = true;
        s.tracks[0].lane.sound.insert(None, m)?;
        v.take(&format!("{kind:?}"), &s, true);
    }
    v.end(6);
    Ok(())
}

#[test]
fn note_effects_keep_to_the_curve() -> Result<()> {
    let mut v = Verdict::new("note effects", 0.04);
    for kind in some(notefx::Kind::ALL.into_iter()) {
        let mut q = tune()?;
        let mut fx = notefx::Device::new(kind);
        if matches!(kind, notefx::Kind::Layers | notefx::Kind::Selector) {
            // Without a layer they let nothing through.
            fx.chains = vec![notefx::Chain(vec![notefx::Device::layer(vec![])])];
        }
        q.fx = notefx::Chain(vec![fx]);
        let s = alone(session::sequence_track(
            "Keys".into(),
            q,
            Voice::Saw,
            0,
            &[],
        )?);
        v.take(&format!("{kind:?}"), &s, false);
    }
    v.end(24);
    Ok(())
}

/// What goes by the tempo does so in a layer of a split as well, however many
/// containers are around it.
#[test]
fn effects_in_containers_keep_to_the_curve() -> Result<()> {
    use sound::Kind;
    let mut v = Verdict::new("effects in containers", 0.06);
    let around = [Kind::BandSplit, Kind::MidSide, Kind::Selector, Kind::Chain];
    let all = Kind::ALL.into_iter().filter_map(synced);
    for (m, outer) in some(all.zip(around.into_iter().cycle())) {
        let mut s = alone(bursts()?);
        let p = &mut s.tracks[0].lane.sound;
        p.enabled = true;
        let at = p.insert(None, m.clone())?;
        let id = p.module(at).context("no device")?.id;
        p.wrap(at, 1, Kind::Layers)?;
        let at = p.index_of(id).context("lost")?;
        assert_eq!(p.path(at).len(), 2);
        p.wrap(0, 1, outer)?;
        let at = p.index_of(id).context("lost")?;
        assert!(p.path(at).len() > 2);
        v.take(&format!("{:?} in {outer:?}", m.kind), &s, false);
    }
    v.end(6);
    Ok(())
}
/// The same for instruments in layers, with note effects ahead of them, and
/// with a device and a modulator of their own.
#[test]
fn instruments_in_containers_keep_to_the_curve() -> Result<()> {
    use instruments::{Kind, Patch};
    let mut v = Verdict::new("instruments in containers", 0.05);
    for kind in Kind::ALL {
        if matches!(kind, Kind::Drum | Kind::Drums | Kind::Sampler) {
            // Those need sounds of their own.
            continue;
        }
        let layout = kind.layout();
        let mut patch = Patch::new(kind);
        for i in 0..layout.len() {
            if let instruments::Unit::Choice(all) = layout.param(i).unit {
                if let Some(at) = all.iter().position(|x| *x == "1/8") {
                    patch.put(i, at as f32);
                }
            }
        }
        let mut q = tune()?;
        q.play_with(patch);
        let effects = [notefx::Kind::Echo, notefx::Kind::Arpeggiator];
        let effects = effects.map(notefx::Device::new).to_vec();
        let mut layers = notefx::Device::new(notefx::Kind::Layers);
        layers.chains = vec![notefx::Chain(vec![notefx::Device::layer(effects)])];
        q.fx = notefx::Chain(vec![layers]);
        let mut t = session::sequence::instrument_track("Keys".into(), q, 0, vec![])?;
        t.enclose(session::rig::Kind::Layers)?;
        let l = &mut t.lane.rig.as_mut().context("no container")?.cells[0].lane;
        l.sound.enabled = true;
        let mut m = synced(sound::Kind::DelayPlus).context("no clock")?;
        // The end of the notes is not to hide in echoes.
        m.on = kind != Kind::Parts;
        l.sound.insert(None, m)?;
        let mut m = Modulator::new(Mover::Lfo, Home::Track);
        for (x, spec) in m.params.iter_mut().zip(Mover::Lfo.specs()) {
            if let sound::Unit::Choice(all) = spec.unit {
                if let Some(i) = clocked(all) {
                    *x = i as f32;
                }
            }
        }
        let id = l.modulation.add(m)?;
        l.modulation
            .connect(id, 0, Param::Volume, -0.7, String::new())?;
        t.enclose(session::rig::Kind::Selector)?;
        let mut s = alone(t);
        s.check_whole()?;
        s.tracks[0].lane.routing.id = 1;
        v.take(&format!("{kind:?}"), &s, false);
    }
    v.end(5);
    Ok(())
}

/// The settings that came later, away from where they rest.
#[test]
fn later_ways_of_note_effects_keep_to_the_curve() -> Result<()> {
    use notefx::Kind;
    let all: [(Kind, &[(&str, i16)]); 10] = [
        (Kind::Arpeggiator, &[("Timing", 1), ("Step time", 90)]),
        (Kind::Arpeggiator, &[("Timing", 2), ("Speed", 90)]),
        (Kind::Arpeggiator, &[("More orders", 4), ("Vary time", 40)]),
        (Kind::Chord, &[("Spread", 80), ("Spread order", 2)]),
        (Kind::Echo, &[("Next gap", 60), ("Vary time", 30)]),
        (Kind::Echo, &[("Next gap", 150), ("Endless", 2)]),
        (Kind::Repeats, &[("Timing", 1), ("Step time", 90)]),
        (Kind::Repeats, &[("Accents", 1), ("Stop after", 5)]),
        (Kind::Length, &[("Start", 1), ("Mode", 1)]),
        (Kind::Latch, &[("One at a time", 1)]),
    ];
    let mut v = Verdict::new("ways of note effects", 0.05);
    for (kind, settings) in some(all.into_iter()) {
        let mut d = notefx::Device::new(kind);
        for (name, value) in settings {
            let at = kind.specs().iter().position(|s| s.name == *name);
            d.values[at.with_context(|| format!("no {name}"))?] = *value;
        }
        let mut q = tune()?;
        q.fx = notefx::Chain(vec![d]);
        let t = session::sequence_track("Keys".into(), q, Voice::Saw, 0, &[])?;
        v.take(&format!("{kind:?} {settings:?}"), &alone(t), false);
    }
    v.end(10);
    Ok(())
}

#[test]
fn instruments_keep_to_the_curve() -> Result<()> {
    use instruments::{Kind, Patch, Pick, Way, Zone};
    let mut v = Verdict::new("instruments", 0.04);
    for kind in some(Kind::ALL.into_iter()) {
        let layout = kind.layout();
        let clock = |i: &usize| match layout.param(*i).unit {
            instruments::Unit::Choice(all) => all.contains(&"1/8"),
            _ => false,
        };
        let clocks: Vec<usize> = (0..layout.len()).filter(clock).collect();
        let mut patch = match kind {
            // Without its sounds a kit is silent.
            Kind::Drums => instruments::factory(kind).swap_remove(0),
            _ => Patch::new(kind),
        };
        for i in clocks {
            patch.put(i, 5.);
        }
        if kind == Kind::Drum {
            patch.dress_alone(3);
        }
        let ways: &[Way] = if kind == Kind::Sampler {
            &Way::ALL
        } else {
            &[Way::Repitch]
        };
        // A zone plays all of its loop, or one of its slices after the other.
        let turns = if kind == Kind::Sampler { 2 } else { 1 };
        let ways = (0..turns).flat_map(|k| ways.iter().map(move |way| (*way, k == 1)));
        for (way, slices) in ways {
            let (mut patch, mut bank) = (patch.clone(), vec![]);
            if kind == Kind::Sampler {
                let sound: Vec<f32> = (0..RATE as usize * 4)
                    .map(|n| {
                        let part = (n / 2 % 6_000) as f32 / 6_000.;
                        ((n / 2) as f32 * 0.06).sin() * 0.4 * (-part * 5.).exp()
                    })
                    .collect();
                bank.push(session::bank::keep(&sound)?);
                patch.set("motion.tempo", 1.);
                let mut z = Zone::new("Loop".into(), 0, RATE as u64 * 2, 57);
                (z.way, z.beats) = (way, 4.);
                if slices {
                    z.pick = Pick::Turn;
                    z.marks = (1..4).map(|i| i * RATE as u64 / 2).collect();
                }
                patch.zones = vec![z];
            }
            let mut q = tune()?;
            if kind == Kind::Drums {
                // A kit has its first pads here.
                q.notes.iter_mut().for_each(|n| n.key = 36 + n.key % 8);
            }
            q.play_with(patch);
            let t = session::sequence::instrument_track("Notes".into(), q, 0, bank)?;
            v.take(&format!("{kind:?} {way:?} {slices}"), &alone(t), false);
        }
    }
    v.end(6);
    Ok(())
}

#[test]
fn synced_modules_of_patches_keep_to_the_curve() -> Result<()> {
    use modular::{Cable, Kind, Node, Patch, Signal, Unit};
    let mut v = Verdict::new("patch modules", 0.05);
    for kind in some(Kind::ALL.iter().copied()) {
        let mut n = Node::new(kind);
        let mut synced = false;
        for (k, spec) in kind.info().params.iter().enumerate() {
            match spec.unit {
                Unit::Choice(all) => {
                    if let Some(i) = clocked(all).filter(|_| !kind.settled(k)) {
                        (n.params[k], synced) = (i as f32, true);
                    }
                }
                Unit::Beats => {
                    synced = true;
                    n.params[k] = spec.default.min(0.75);
                }
                // The steps of a pattern, one up and one down.
                _ if spec.name.starts_with("Step ") => n.params[k] = spec.value((k % 2) as f32),
                _ => {}
            }
        }
        if !synced {
            continue;
        }
        // The sound of the track goes through it where it has a way in, and
        // each way out turns the level of what is heard.
        let mut p = Patch {
            enabled: true,
            voices: 1,
            ..Default::default()
        };
        let input = p.add(Node::new(Kind::Input))?;
        let node = p.add(n)?;
        let level = p.add(Node::new(Kind::Vca))?;
        let line = p.add(Node::new(Kind::LineIn))?;
        let mut slow = Node::new(Kind::Lfo);
        for (x, spec) in slow.params.iter_mut().zip(Kind::Lfo.info().params) {
            if spec.name == "Rate" {
                *x = 3.3;
            }
        }
        let pulse = p.add(slow)?;
        let out = p.add(Node::new(Kind::Output))?;
        let mut wire = |from: usize, output: usize, to: usize, port: usize, amount: f32| {
            let c = Cable {
                from: p.nodes[from].id,
                output: output as u8,
                to: p.nodes[to].id,
                input: port as u8,
                amount,
            };
            let _ = p.connect(c);
        };
        wire(input, 0, level, 0, 1.);
        // Sound goes in where it can, and gates come at times of their own.
        for (k, port) in kind.info().ins.iter().enumerate() {
            match port.signal {
                Signal::Audio => wire(input, 0, node, k, 1.),
                Signal::Gate => wire(pulse, 0, node, k, 1.),
                _ => {}
            }
        }
        wire(input, 0, line, 0, 1.);
        for k in 0..kind.info().outs.len() {
            wire(node, k, level, 1, 0.4);
            wire(node, k, out, 0, 0.2);
        }
        wire(level, 0, out, 0, 0.6);
        p.check()?;
        let mut s = alone(tone()?);
        s.tracks[0].lane.modular = p;
        v.take(&format!("{kind:?}"), &s, true);
    }
    v.end(12);
    Ok(())
}
