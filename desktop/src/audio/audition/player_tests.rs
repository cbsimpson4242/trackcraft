// SPDX-License-Identifier: GPL-3.0-or-later
//! The callback must play what the track plays, without a single allocation.
use super::*;
use crate::audio::{
    device_tests::allocations,
    instruments::{factory, zones, Kind, Patch},
};
use session::{
    bank, sequence::instrument_track, sequence_track, Instrument, Note, Sample, Sequence,
};

fn on(key: u8, velocity: u8) -> LiveMidi {
    On {
        channel: 0,
        key,
        velocity,
    }
}
fn off(key: u8) -> LiveMidi {
    Off { channel: 0, key }
}
/// Frames where keys go down and up, on whole blocks of 64.
const PART: [(u64, u64, u8, u8); 4] = [
    (0, 9_600, 48, 100),
    (4_800, 24_000, 55, 70),
    (14_400, 33_600, 60, 127),
    (24_000, 28_800, 48, 40),
];
fn sequence(drums: bool) -> Sequence {
    let mut seq = Sequence::new(150, 1);
    // One tick is 40 frames at this tempo.
    seq.notes = PART
        .iter()
        .map(|&(from, to, key, velocity)| Note {
            tick: from as u32 / 40,
            key: if drums { key - 12 } else { key },
            len: (to - from) as u32 / 40,
            velocity,
            expression: Default::default(),
            ops: Default::default(),
        })
        .collect();
    seq.release = 300;
    seq
}
/// The same part, played on keys.
fn played(t: &session::Track, drums: bool, rate: u32) -> Result<Vec<Frame>> {
    let (mut cue, mut keys) = Cue::pair(rate, Rate::FILE);
    let mut t = t.clone();
    (t.lane.volume, t.lane.pan) = (1., 0.);
    assert!(cue.voice(Some(&t), 1.)?);
    let mut out = vec![];
    let down = if drums { 12 } else { 0 };
    for block in 0..72_000 / 64 * rate as u64 / RATE as u64 {
        let at = block * 64;
        for &(from, to, key, velocity) in &PART {
            if to == at {
                cue.send(off(key - down))?;
            }
            if from == at {
                cue.send(on(key - down, velocity))?;
            }
        }
        let mut buf = [[0f32; 2]; 64];
        let none = allocations(|| {
            keys.drain();
            buf.iter_mut().for_each(|y| *y = keys.frame());
        });
        assert_eq!(none, 0);
        out.extend(buf);
    }
    Ok(out)
}
fn stored(t: &session::Track) -> Result<Vec<Frame>> {
    let x = session::sequence::read_frames(&t.media.path, 0, 72_000)?;
    Ok(x.chunks(2).map(|f| [f[0], f[1]]).collect())
}
fn apart(a: &[Frame], b: &[Frame]) -> f32 {
    let gaps = a.iter().flatten().zip(b.iter().flatten());
    gaps.map(|(a, b)| (a - b).abs()).fold(0., f32::max)
}
fn power(x: &[Frame]) -> f32 {
    x.iter().flatten().map(|x| x * x).sum::<f32>().sqrt()
}

#[test]
fn keys_play_what_the_track_would() -> Result<()> {
    // The three older instruments, sample for sample.
    let ramp: Vec<f32> = (0..90_000).map(|i| (i % 400) as f32 / 900.).collect();
    for kind in [Instrument::Synth, Instrument::Drums, Instrument::Sampler] {
        let mut seq = sequence(kind == Instrument::Drums);
        seq.instrument = kind;
        (seq.osc_mix, seq.osc_interval) = (30, 7);
        let sampler = kind == Instrument::Sampler;
        seq.sample = sampler.then_some(Sample {
            len: 45_000,
            root: 52,
        });
        let source: &[f32] = if sampler { &ramp } else { &[] };
        let t = sequence_track("A".into(), seq, session::Voice::Saw, 0, source)?;
        let (a, b) = (played(&t, kind == Instrument::Drums, RATE)?, stored(&t)?);
        assert!(power(&a) > 10.);
        assert!(apart(&a[..70_000], &b[..70_000]) < 1e-5, "{kind:?}");
    }
    for kind in Kind::ALL {
        let mut seq = sequence(kind == Kind::Drums);
        let mut patch = factory(kind).swap_remove(0);
        let mut samples = vec![];
        if kind == Kind::Sampler {
            samples.push(bank::keep(&ramp)?);
            patch.zones = zones::map(&[("x C3".into(), 45_000)]);
        }
        if kind == Kind::Organ {
            // The speaker turns with the song, not with the first key.
            patch.set("speaker.speed", 0.);
        }
        seq.play_with(patch);
        let t = instrument_track("A".into(), seq, 0, samples)?;
        let (a, b) = (played(&t, kind == Kind::Drums, RATE)?, stored(&t)?);
        // Random starting points differ between keys and written notes.
        if matches!(kind, Kind::Fm | Kind::Phase | Kind::Sampler) {
            assert!(apart(&a[..70_000], &b[..70_000]) < 1e-5, "{kind:?}");
        }
        let level = 20. * (power(&a[..70_000]) / power(&b[..70_000])).log10();
        assert!(level.abs() < 1., "{kind:?}: {level} dB apart");
    }
    Ok(())
}

#[test]
fn other_device_rates_keep_pitch_and_level() -> Result<()> {
    let mut seq = sequence(false);
    seq.play_with(factory(Kind::Fm).swap_remove(0));
    let t = instrument_track("A".into(), seq, 0, vec![])?;
    let all = power(&played(&t, false, RATE)?[..20_000]) / 20_000f32.sqrt();
    for rate in [44_100, 96_000] {
        let x = played(&t, false, rate)?;
        // Blocks of 64 last longer or shorter, so only the size is alike.
        let n = 20_000 * rate as usize / RATE as usize;
        let level = 20. * (power(&x[..n]) / (n as f32).sqrt() / all).log10();
        assert!(level.abs() < 2.5, "{rate}: {level} dB");
    }
    Ok(())
}

#[test]
fn bends_pressure_brightness_and_pedal_reach_the_instrument() -> Result<()> {
    let run = |kind: Option<Kind>, messages: &[LiveMidi]| -> Result<Vec<Frame>> {
        let mut seq = sequence(false);
        let t = match kind {
            Some(kind) => {
                let patch = Patch::new(kind).with(&[("amp_env.sustain", 100.)]);
                seq.play_with(
                    patch.with(&[("filter.cutoff", 700.), ("touch.pressure_level", 50.)]),
                );
                instrument_track("A".into(), seq, 0, vec![])?
            }
            None => sequence_track("A".into(), seq, session::Voice::Sine, 0, &[])?,
        };
        let (mut cue, mut keys) = Cue::pair(RATE, Rate::FILE);
        assert!(cue.voice(Some(&t), 1.)?);
        cue.send(on(69, 100))?;
        messages.iter().try_for_each(|m| cue.send(*m))?;
        keys.drain();
        Ok((0..30_000).map(|_| keys.frame()).collect())
    };
    let turns = |x: &[Frame]| {
        let x = &x[6_000..];
        let ups = x.windows(2).filter(|w| w[0][0] <= 0. && w[1][0] > 0.);
        ups.count() as f32 * RATE as f32 / x.len() as f32
    };
    let bend = Bend {
        channel: 0,
        value: 8191,
    };
    for kind in [None, Some(Kind::Polysynth)] {
        let plain = run(kind, &[])?;
        // A full bend is two semitones.
        let ratio = turns(&run(kind, &[bend])?) / turns(&plain);
        assert!((ratio - 1.1225).abs() < 0.01, "{kind:?} {ratio}");
        let press = Pressure {
            channel: 0,
            key: None,
            value: 127,
        };
        let loud = power(&run(kind, &[press])?);
        assert!(loud > power(&plain) * 1.15, "{kind:?}");
        // The pedal keeps a key that has come up, until it comes up too.
        let pedal = |value| Control {
            channel: 0,
            control: 64,
            value,
        };
        let held = run(kind, &[pedal(127), off(69)])?;
        assert!(power(&held[20_000..]) > power(&plain[20_000..]) * 0.9);
        let gone = run(kind, &[pedal(127), off(69), pedal(0)])?;
        assert_eq!(power(&gone[20_000..]), 0.);
    }
    let bright = Control {
        channel: 0,
        control: 74,
        value: 127,
    };
    let kind = Some(Kind::Polysynth);
    let edges = |x: &[Frame]| -> f32 {
        let steps = x.windows(2).map(|w| (w[1][0] - w[0][0]).powi(2));
        steps.sum::<f32>().sqrt()
    };
    assert!(edges(&run(kind, &[bright])?) > edges(&run(kind, &[])?) * 1.5);
    // Another channel leaves this one alone.
    let other = Bend {
        channel: 3,
        value: 8191,
    };
    assert!(run(kind, &[other])? == run(kind, &[])?);
    Ok(())
}

/// That is the cue alone, which is heard where no track is played live: for a
/// track without anything to play notes, and beside hardware in a project.
/// Patches and plug-ins under live keys are in `live/reach_tests.rs`.
#[test]
fn what_the_cue_has_no_voices_for_gets_the_tone() -> Result<()> {
    let (mut cue, mut keys) = Cue::pair(RATE, Rate::FILE);
    let mut tone = |t: Option<&session::Track>| -> Result<(bool, usize)> {
        let own = cue.voice(t, 1.)?;
        cue.send(on(60, 100))?;
        keys.drain();
        assert!((0..4_800).any(|_| keys.frame()[0].abs() > 0.01));
        let plain = keys.bank.count;
        cue.send(off(60))?;
        keys.drain();
        (0..48_000).for_each(|_| {
            keys.frame();
        });
        Ok((own, plain))
    };
    let synth = sequence_track("A".into(), sequence(false), session::Voice::Saw, 0, &[])?;
    assert_eq!(tone(Some(&synth))?, (true, 0));
    let mut modular = synth.clone();
    modular.lane.modular = crate::audio::modular::Patch::preset(0);
    modular.lane.modular.enabled = true;
    assert_eq!(tone(Some(&modular))?, (false, 1));
    let mut audio = synth.clone();
    audio.lane.sequence = None;
    assert_eq!(tone(Some(&audio))?, (false, 1));
    assert_eq!(tone(Some(&synth))?, (true, 0));
    assert_eq!(tone(None)?, (false, 1));
    Ok(())
}

#[test]
fn a_turned_knob_keeps_notes_sounding_and_frees_nothing_here() -> Result<()> {
    let mut seq = sequence(false);
    let patch = Patch::new(Kind::Polysynth).with(&[("amp_env.sustain", 100.)]);
    seq.play_with(patch.clone());
    let mut t = instrument_track("A".into(), seq, 0, vec![])?;
    let (mut cue, mut keys) = Cue::pair(RATE, Rate::FILE);
    cue.voice(Some(&t), 1.)?;
    cue.send(on(60, 100))?;
    keys.drain();
    let run = |keys: &mut Reader| {
        let mut x = vec![[0f32; 2]; 4_800];
        assert_eq!(
            allocations(|| {
                keys.drain();
                x.iter_mut().for_each(|y| *y = keys.frame());
            }),
            0
        );
        x
    };
    let level = power(&run(&mut keys));
    for cutoff in [300., 9_000., 500.] {
        let seq = t.lane.sequence.as_mut().unwrap();
        seq.patch.as_mut().unwrap().set("filter.cutoff", cutoff);
        assert!(cue.voice(Some(&t), 1.)?);
        run(&mut keys);
        let x = run(&mut keys);
        assert!(power(&x) > level * 0.2, "{cutoff}");
        assert_eq!(keys.bank.player.as_ref().unwrap().sounding(), 1);
    }
    cue.send(off(60))?;
    run(&mut keys);
    // A preview that is not told anything new costs nothing.
    let same = cue.voicing.clone();
    assert!(cue.voice(Some(&t), 1.)? && cue.voicing == same && cue.spent.pop().is_err());
    // Another instrument takes its place, and silence stops everything.
    let seq = t.lane.sequence.as_mut().unwrap();
    seq.play_with(factory(Kind::Organ).remove(0));
    cue.voice(Some(&t), 1.)?;
    cue.send(on(50, 100))?;
    assert!(power(&run(&mut keys)) > 1.);
    cue.silence();
    run(&mut keys);
    assert_eq!(power(&run(&mut keys)), 0.);
    Ok(())
}

/// The same for the sampler, whose voices borrow what they need from the
/// instrument they began with.
#[test]
fn turned_knobs_of_a_sampler_free_nothing_here_either() -> Result<()> {
    use crate::audio::{
        automation::{Owner, Param},
        instruments::Way,
        modulation::{self, assign, Home, Modulator},
    };
    let tone: Vec<f32> = (0..96_000)
        .map(|i| ((i / 2) as f32 * 0.03).sin() * 0.3)
        .collect();
    let bank = vec![bank::keep(&tone)?];
    let build = |(way, voices, release): (Way, f32, f32), moving: bool| -> Result<Session> {
        let mut p = Patch::new(Kind::Sampler).with(&[
            ("voice.count", voices),
            ("more.layers", 8.),
            ("amp_env.release", release),
        ]);
        let mut z = zones::map(&[("a A3".into(), 48_000)]).remove(0);
        (z.way, z.repeat) = (way, Some((12_000, 40_000)));
        p.zones = vec![z; 6];
        let mut seq = sequence(false);
        seq.play_with(p);
        let mut s = Session {
            tracks: vec![instrument_track("A".into(), seq, 0, bank.clone())?],
            ..Session::default()
        };
        if moving {
            let owner = Owner::Track(0);
            let m = Modulator::new(modulation::Kind::Adsr, Home::Instrument);
            let id = modulation::all_mut(&mut s, owner).unwrap().add(m)?;
            let to = Param::Patch {
                kind: Kind::Sampler,
                id: "motion.position".into(),
            };
            assign(&mut s, owner, id, 0, &to, 0.2)?;
        }
        Ok(s)
    };
    let all = [
        (Way::Texture, 8., 90.),
        (Way::Texture, 8., 200.),
        (Way::Cycle, 24., 90.),
        (Way::Spectral, 12., 90.),
        (Way::Repitch, 12., 90.),
        (Way::Spectral, 32., 90.),
        (Way::Fragments, 8., 90.),
    ];
    // Without optimization there is only time for one round.
    let rounds = if cfg!(debug_assertions) { 1 } else { 2 };
    for moving in [false, true] {
        let (mut cue, mut keys) = Cue::pair(RATE, Rate::FILE);
        for round in 0..all.len() * rounds {
            let s = build(all[round % all.len()], moving)?;
            cue.voice(Some(&s.tracks[0]), 1.)?;
            // Another chord while the one before still rings, and the oldest
            // of its voices make way.
            for key in [45, 52, 57, 61, 64, 69] {
                cue.send(off(key))?;
                cue.send(on(key, 100))?;
            }
            let mut x = vec![[0f32; 2]; 14_400];
            let count = allocations(|| {
                keys.drain();
                x.iter_mut().for_each(|y| *y = keys.frame());
            });
            assert_eq!(count, 0, "round {round}, moving: {moving}");
            assert!(power(&x) > 1., "round {round} is silent");
        }
    }
    Ok(())
}

#[test]
fn notes_of_a_zone_bend_apart_while_they_are_played() -> Result<()> {
    use crate::session::expression::Lane;
    let mut seq = sequence(false);
    seq.play_with(Patch::new(Kind::Organ).with(&[
        ("low.bar16", 0.),
        ("low.bar5", 0.),
        ("speaker.speed", 0.),
        ("percussion.click", 0.),
    ]));
    let mut collected = instrument_track("A".into(), seq, 0, vec![])?;
    let mut plain = sequence_track("B".into(), sequence(false), session::Voice::Sine, 0, &[])?;
    for t in [&mut collected, &mut plain] {
        (t.lane.volume, t.lane.pan) = (1., 0.);
        let (mut cue, mut keys) = Cue::pair(RATE, Rate::FILE);
        assert!(cue.voice(Some(t), 1.)?);
        // The same key on two channels of the second port in use.
        for channel in [17, 18] {
            cue.send(On {
                channel,
                key: 57,
                velocity: 100,
            })?;
        }
        let mut out: Vec<Frame> = vec![];
        for block in 0..600 {
            for (channel, to) in [(17, 700), (18, -1200)] {
                if block < 100 {
                    cue.send(Express {
                        channel,
                        key: 57,
                        lane: Lane::Pitch,
                        value: (to * block / 99) as i16,
                    })?;
                }
            }
            let mut buf = [[0f32; 2]; 64];
            let none = allocations(|| {
                keys.drain();
                buf.iter_mut().for_each(|y| *y = keys.frame());
            });
            assert_eq!(none, 0);
            out.extend(buf);
        }
        let strength = |hertz: f64| {
            let (mut re, mut im) = (0., 0.);
            let part = &out[out.len() - 24_000..];
            for (i, y) in part.iter().enumerate() {
                let w = std::f64::consts::TAU * hertz * i as f64 / RATE as f64;
                (re, im) = (re + y[0] as f64 * w.cos(), im + y[0] as f64 * w.sin());
            }
            re.hypot(im) / 12_000.
        };
        let [up, down, rest] = [329.63, 110., 220.].map(strength);
        assert!(up > 0.02 && down > 0.02, "{}: {up} {down}", t.lane.name);
        assert!(rest < up.min(down) * 0.3, "{}: {rest}", t.lane.name);
    }
    Ok(())
}

/// Notes that are played by hand have the modulators of the track, each its
/// own, with the pressure and the slide of every finger.
#[test]
fn modulators_follow_fingers_note_by_note_without_allocating() -> Result<()> {
    use crate::audio::{
        automation::{Owner, Param, Place},
        modulation::{all_mut, assign, Home, Kind as Mover, Modulator},
    };
    let mut seq = Sequence::new(120, 1);
    seq.play_with(Patch::new(Kind::Polysynth));
    let t = instrument_track("Keys".into(), seq, 0, vec![])?;
    let build = |movers: &[(Modulator, Param, f32)]| -> Result<session::Track> {
        let mut s = Session {
            tracks: vec![t.clone()],
            ..Session::default()
        };
        let owner = Owner::Track(0);
        for (m, to, by) in movers {
            let id = all_mut(&mut s, owner).unwrap().add(m.clone())?;
            assign(&mut s, owner, id, 0, to, *by)?;
        }
        Ok(s.tracks.remove(0))
    };
    let on = |channel| On {
        channel,
        key: 48 + channel * 7,
        velocity: 100,
    };
    let press = |channel, value| Pressure {
        channel,
        key: None,
        value,
    };
    let slide = |channel, value| Express {
        channel,
        key: 48 + channel * 7,
        lane: instruments::Lane::Timbre,
        value,
    };
    let hear = |t: &session::Track, part: &[(usize, LiveMidi)]| -> Result<Vec<Frame>> {
        let (mut cue, mut keys) = Cue::pair(RATE, Rate::FILE);
        assert!(cue.voice(Some(t), 1.)?);
        let mut out = vec![];
        for block in 0..150 {
            for (_, msg) in part.iter().filter(|x| x.0 == block) {
                cue.send(*msg)?;
            }
            let mut buf = [[0f32; 2]; 256];
            let count = allocations(|| {
                keys.drain();
                buf.iter_mut().for_each(|y| *y = keys.frame());
            });
            assert_eq!(count, 0);
            out.extend(buf);
        }
        Ok(out)
    };
    let new = |k| Modulator::new(k, Home::Instrument);
    let level = Param::Voice(Place::Gain);
    let still = build(&[])?;
    for (kind, touch) in [
        (Mover::Pressure, [press(1, 127), press(2, 20)]),
        (Mover::Timbre, [slide(1, 1000), slide(2, -400)]),
    ] {
        let moved = build(&[(new(kind), level.clone(), -0.4)])?;
        let one = |c: u8| [(0, on(c)), (60, touch[c as usize - 1])];
        let (a, b) = (hear(&moved, &one(1))?, hear(&moved, &one(2))?);
        let both = hear(&moved, &[one(1), one(2)].concat())?;
        // Together they are what each is on its own.
        let sum: Vec<Frame> = a
            .iter()
            .zip(&b)
            .map(|(a, b)| [a[0] + b[0], a[1] + b[1]])
            .collect();
        assert!(
            apart(&sum, &both) < 2e-4,
            "{kind:?}: {}",
            apart(&sum, &both)
        );
        // It sounds as before until the finger moves, and other than before
        // from then on.
        let plain = hear(&still, &one(1))?;
        assert!(apart(&a[..60 * 256], &plain[..60 * 256]) < 1e-6, "{kind:?}");
        assert!(
            power(&a[80 * 256..]) < 0.5 * power(&plain[80 * 256..]),
            "{kind:?}"
        );
    }
    // What follows the song or a wheel moves notes that are played, too.
    let trem = build(&[(new(Mover::Lfo).with(&[("Rate", 8.)]), level.clone(), 0.3)])?;
    let part = [(0, on(1))];
    assert!(apart(&hear(&trem, &part)?, &hear(&still, &part)?) > 0.02);
    let wheel = build(&[(new(Mover::Midi), level, -0.5)])?;
    let turned = Control {
        channel: 1,
        control: 1,
        value: 127,
    };
    let x = hear(&wheel, &[(0, on(1)), (50, turned)])?;
    let (before, after) = (
        power(&x[30 * 256..50 * 256]),
        power(&x[80 * 256..100 * 256]),
    );
    assert!(after < before * 0.01, "{before} {after}");
    // Settings of the instrument and of modulators are changed under it.
    let (mut cue, mut keys) = Cue::pair(RATE, Rate::FILE);
    let mut t = build(&[(new(Mover::Pressure), Param::Voice(Place::Gain), -0.4)])?;
    assert!(cue.voice(Some(&t), 1.)?);
    cue.send(on(1))?;
    for k in 0..40 {
        if k % 4 == 1 {
            if let Some(p) = t.lane.sequence.as_mut().and_then(|s| s.patch.as_mut()) {
                p.put(0, k as f32 / 100.);
            }
        }
        if k == 21 {
            t.lane.modulation.list[0].routes[0].amount = 0.2;
        }
        cue.voice(Some(&t), 1.)?;
        let count = allocations(|| {
            keys.drain();
            (0..256).for_each(|_| {
                keys.frame();
            });
        });
        assert_eq!(count, 0, "block {k}");
    }
    Ok(())
}
/// A keyboard that tells how fast its keys come up ends each note its own way.
#[test]
fn the_speed_of_a_key_that_comes_up_is_heard() -> Result<()> {
    use crate::audio::{
        automation::{Owner, Param, Place},
        modulation::{all_mut, assign, Home, Kind as Mover, Modulator},
    };
    let mut p = Patch::new(Kind::Polysynth);
    let layout = Kind::Polysynth.layout();
    let release = (0..layout.len()).find(|&i| layout.param(i).id.ends_with("release"));
    p.put(release.context("no release")?, 1_500.);
    let mut seq = Sequence::new(120, 1);
    seq.play_with(p);
    let mut s = Session {
        tracks: vec![instrument_track("Keys".into(), seq, 0, vec![])?],
        ..Session::default()
    };
    let owner = Owner::Track(0);
    let m = Modulator::new(Mover::Lift, Home::Instrument).with(&[("Where unknown", 0.)]);
    let id = all_mut(&mut s, owner).unwrap().add(m)?;
    // A fast one leaves nothing of the note.
    assign(&mut s, owner, id, 0, &Param::Voice(Place::Gain), -0.5)?;
    let tail = |speeds: [Option<u8>; 2]| -> Result<f32> {
        let (mut cue, mut keys) = Cue::pair(RATE, Rate::FILE);
        assert!(cue.voice(Some(&s.tracks[0]), 1.)?);
        for key in [48, 60] {
            cue.send(on(key, 100))?;
        }
        let mut out = vec![];
        for block in 0..80 {
            if block == 40 {
                for (key, speed) in [48, 60].into_iter().zip(speeds) {
                    if let Some(velocity) = speed {
                        cue.send(Lift {
                            channel: 0,
                            key,
                            velocity,
                        })?;
                    }
                    cue.send(off(key))?;
                }
            }
            let mut buf = [[0f32; 2]; 256];
            let count = allocations(|| {
                keys.drain();
                buf.iter_mut().for_each(|y| *y = keys.frame());
            });
            assert_eq!(count, 0);
            out.extend(buf);
        }
        Ok(power(&out[45 * 256..]))
    };
    let (none, one, both) = (
        tail([None; 2])?,
        tail([Some(127), None])?,
        tail([Some(127); 2])?,
    );
    assert!(none > 0. && both < none * 1e-3, "{none} {one} {both}");
    assert!(one > none * 0.1 && one < none * 0.9, "{none} {one} {both}");
    Ok(())
}

/// Notes from a keyboard have a channel, a count and a place in their chord,
/// and hear the knobs of the project.
#[test]
fn channels_counts_and_the_projects_knobs_reach_notes_that_are_played() -> Result<()> {
    use crate::audio::{
        automation::{Owner, Param, Place},
        modulation::{all_mut, assign, Home, Kind as Mover, Modulator},
    };
    let mut seq = Sequence::new(120, 1);
    seq.play_with(Patch::new(Kind::Polysynth));
    let t = instrument_track("Keys".into(), seq, 0, vec![])?;
    let build = |m: Option<Modulator>, output: u8| -> Result<session::Track> {
        let mut s = Session {
            tracks: vec![t.clone()],
            ..Session::default()
        };
        if let Some(m) = m {
            let id = all_mut(&mut s, Owner::Track(0)).unwrap().add(m)?;
            let to = Param::Voice(Place::Gain);
            assign(&mut s, Owner::Track(0), id, output, &to, -0.5)?;
        }
        Ok(s.tracks.remove(0))
    };
    // One key after another, each on a channel of its own, all of them held.
    let hear = |t: &session::Track, knob: f32, only: Option<u8>| -> Result<Vec<Frame>> {
        let (mut cue, mut keys) = Cue::pair(RATE, Rate::FILE);
        let mut globals = session::globals::Globals::default();
        globals.knob_mut(3).unwrap().value = knob;
        cue.turn(&globals);
        assert!(cue.voice(Some(t), 1.)?);
        let mut out = vec![];
        for block in 0..80 {
            let key = |n: u8| On {
                channel: n + 4,
                key: 48 + 7 * n,
                velocity: 100,
            };
            if block % 20 == 10 {
                let n = (block / 20) as u8;
                if only.is_none_or(|x| x == n) {
                    cue.send(key(n))?;
                }
            }
            let mut buf = [[0f32; 2]; 256];
            let count = allocations(|| {
                keys.drain();
                buf.iter_mut().for_each(|y| *y = keys.frame());
            });
            assert_eq!(count, 0);
            out.extend(buf);
        }
        Ok(out)
    };
    let plain = build(None, 0)?;
    let loud = |out: &[Frame], n: usize| power(&out[(n * 20 + 12) * 256..(n * 20 + 28) * 256]);
    let new = |k, set: &[(&str, f32)]| Some(Modulator::new(k, Home::Instrument).with(set));
    // The third note falls silent: by its channel, its count and its place.
    let steps = [
        ("Steps", 3.),
        ("Values", 1.),
        ("Step 1", 0.),
        ("Step 2", 0.),
    ];
    let more = [("Step 3", 1.), ("Step 4", 0.)];
    let count = Modulator::new(Mover::Count, Home::Instrument).with(&steps);
    for (m, output) in [
        (new(Mover::Channel, &[]), 1 + 6),
        (Some(count.with(&more)), 0),
        (new(Mover::Voice, &[]), 1 + 2),
    ] {
        let kind = m.as_ref().map(|m| m.kind);
        let out = hear(&build(m, output)?, 0., None)?;
        // What is left are the other three.
        let mut rest = vec![[0f32; 2]; out.len()];
        for n in [0, 1, 3] {
            for (y, x) in rest.iter_mut().zip(hear(&plain, 0., Some(n))?) {
                (y[0], y[1]) = (y[0] + x[0], y[1] + x[1]);
            }
        }
        assert!(
            apart(&out, &rest) < 2e-3,
            "{kind:?}: {}",
            apart(&out, &rest)
        );
        assert!(loud(&out, 1) > 0.1);
    }
    // All the way up, the knob of the project silences everything.
    let knob = build(new(Mover::Global, &[("Knob", 3.), ("Smooth", 0.1)]), 0)?;
    let (up, down) = (hear(&knob, 1., None)?, hear(&knob, 0., None)?);
    assert!(loud(&up, 1) < 1e-3 && loud(&down, 1) > 0.1);
    Ok(())
}

/// Keys on a track with an instrument container play its layers, each with its
/// own note effects, keys and level, and take nothing from the heap.
#[test]
fn keys_play_the_layers_of_a_container() -> Result<()> {
    use session::{
        notefx,
        rig::{Kind as Rigs, Rig},
        Lane, Voice,
    };
    let own = |voice: Voice| -> Result<session::Track> {
        let mut t = sequence_track("Keys".into(), sequence(false), voice, 0, &[])?;
        t.lane.volume = 1.;
        Ok(t)
    };
    let solo = |voice: Voice| -> Result<Vec<Frame>> { played(&own(voice)?, false, RATE) };
    let with = |kind: Rigs| -> Result<session::Track> {
        let mut t = own(Voice::Square)?;
        let mut rig = Rig::new(kind);
        rig.cells.clear();
        for voice in [Voice::Saw, Voice::Sine] {
            let mut l = Lane::cell(String::new());
            (l.voice, l.volume) = (voice, 1.);
            let q = l.sequence.as_mut().unwrap();
            (q.release, q.attack) = (300, own(voice)?.lane.sequence.unwrap().attack);
            rig.add(l);
        }
        t.lane.rig = Some(Box::new(rig));
        Ok(t)
    };
    let (saw, sine) = (solo(Voice::Saw)?, solo(Voice::Sine)?);
    let mix = |a: f32, b: f32| -> Vec<Frame> {
        let both = saw.iter().zip(&sine);
        both.map(|(x, y)| [x[0] * a + y[0] * b, x[1] * a + y[1] * b])
            .collect()
    };
    let t = with(Rigs::Layers)?;
    let layers = played(&t, false, RATE)?;
    assert!(power(&layers) > 10.);
    let near = |a: &[Frame], b: &[Frame]| apart(a, b);
    assert!(
        near(&layers, &mix(1., 1.)) < 1e-3,
        "{}",
        near(&layers, &mix(1., 1.))
    );
    // Level and mute of the layers.
    let mut t2 = t.clone();
    let cells = |t: &mut session::Track, f: &dyn Fn(usize, &mut session::rig::Cell)| {
        let all = &mut t.lane.rig.as_mut().unwrap().cells;
        all.iter_mut().enumerate().for_each(|(i, c)| f(i, c));
    };
    cells(&mut t2, &|i, c| {
        (c.lane.volume, c.lane.mute) = (0.5, i == 1)
    });
    assert!(near(&played(&t2, false, RATE)?, &mix(0.5, 0.)) < 1e-3);
    // The selector plays the layer that is chosen.
    let mut t = with(Rigs::Selector)?;
    t.lane.rig.as_mut().unwrap().params[2] = 2.;
    assert!(near(&played(&t, false, RATE)?, &mix(0., 1.)) < 1e-3);
    // Keys in turn: a split of the keyboard at 55, and effects in one layer.
    let mut t = with(Rigs::Layers)?;
    cells(&mut t, &|i, c| {
        c.bounds = [[0, 54, 1, 127], [55, 127, 1, 127]][i];
        let mut up = notefx::Device::new(notefx::Kind::Transpose);
        up.put(0, 12);
        c.lane.sequence.as_mut().unwrap().fx.0.push(up);
    });
    let (mut cue, mut keys) = Cue::pair(RATE, Rate::FILE);
    assert!(cue.voice(Some(&t), 1.)?);
    for (key, want) in [(40, [1, 0]), (60, [1, 1])] {
        cue.play(on(key, 100))?;
        keys_of(&mut keys, 256);
        assert_eq!(keys.bank.player.as_ref().unwrap().inside(), want);
    }
    // Another level keeps them, and nothing here asks for memory.
    cells(&mut t, &|_, c| c.lane.volume = 0.7);
    assert!(cue.voice(Some(&t), 1.)?);
    let taken = allocations(|| {
        assert_eq!(keys_of(&mut keys, 512), 2);
    });
    assert_eq!(taken, 0);
    cue.play(off(40))?;
    cue.play(off(60))?;
    keys_of(&mut keys, 48_000);
    assert_eq!(keys_of(&mut keys, 1), 0);
    Ok(())
}
/// A stack of four in each of two layers is eight voices for a note.
#[test]
fn stacks_in_layers_are_counted_in_full() -> Result<()> {
    use session::{
        rig::{Kind as Rigs, Rig},
        Lane,
    };
    let mut t = sequence_track("Keys".into(), sequence(false), session::Voice::Sine, 0, &[])?;
    let mut rig = Rig::new(Rigs::Layers);
    rig.cells.clear();
    for kind in [Kind::Parts, Kind::Wavetable] {
        let mut l = Lane::cell(String::new());
        let p = Patch::new(kind).with(&[("stack.voices", 4.), ("voice.count", 16.)]);
        // As many as the page of each layer says.
        assert_eq!(crate::audio::instruments::room(&p), (16, 4));
        l.sequence.as_mut().unwrap().play_with(p);
        rig.add(l);
    }
    t.lane.rig = Some(Box::new(rig));
    let (mut cue, mut keys) = Cue::pair(RATE, Rate::FILE);
    assert!(cue.voice(Some(&t), 1.)?);
    for (n, key) in [48, 55, 60].into_iter().enumerate() {
        cue.play(on(key, 100))?;
        assert_eq!(keys_of(&mut keys, 256), 8 * (n + 1));
        let inside = keys.bank.player.as_ref().unwrap().inside();
        assert_eq!(inside, [4 * (n + 1); 2]);
    }
    for key in [48, 55, 60] {
        cue.play(off(key))?;
    }
    keys_of(&mut keys, 48_000);
    assert_eq!(keys_of(&mut keys, 1), 0);
    Ok(())
}
fn keys_of(keys: &mut Reader, frames: usize) -> usize {
    keys.drain();
    for _ in 0..frames {
        keys.frame();
    }
    keys.bank.player.as_ref().unwrap().sounding()
}
