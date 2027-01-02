// SPDX-License-Identifier: GPL-3.0-or-later
//! What goes into a preset comes out again: every setting that the tables of
//! the kinds know, and the same sound.
use super::{content::*, rack::*, *};
use crate::audio::{
    self,
    automation::{self as auto, Curve, Owner, Param, Point, Shape},
    instruments::{self, motion::Way, Kind as Inst},
    io::{Jack, Side},
    modular,
    modulation::{Home, Modulator},
    routing::Output,
    sound::{Kind as Dev, Module},
};
use std::f32::consts::TAU;

#[path = "tests/before.rs"]
mod before;
#[path = "tests/laid.rs"]
mod laid;
#[path = "tests/nested.rs"]
mod nested;
#[path = "tests/pages.rs"]
mod pages;
#[path = "tests/tables.rs"]
mod tables;
mod whole;

const T: Owner = Owner::Track(0);

/// A number that is always the same for the same place, from 0 to 1.
fn chance(n: usize) -> f32 {
    let x = (n as u32 + 7).wrapping_mul(2_654_435_761) ^ 0x5bd1_e995;
    (x >> 8) as f32 / (1u32 << 24) as f32
}
fn tone(seconds: f64) -> Track {
    create("Tone".into(), |w| {
        for k in 0..(seconds * 48_000.) as usize {
            let t = k as f32 / 48_000.;
            let beat = (1. - (t * 4.).fract()) * 0.4;
            w.write_sample((t * 220. * TAU).sin() * beat)?;
            w.write_sample((t * 331. * TAU).sin() * beat)?;
        }
        Ok(())
    })
    .unwrap()
}
fn note(tick: u32, key: u8, len: u32) -> Note {
    Note {
        tick,
        key,
        len,
        velocity: 60 + key % 60,
        expression: Default::default(),
        ops: Default::default(),
    }
}
fn melody() -> Sequence {
    let mut s = Sequence::new(240, 1);
    s.notes = vec![note(0, 48, 300), note(480, 60, 400), note(960, 67, 200)];
    s.notes.push(note(960, 72, 700));
    s.tidy();
    s
}
fn keys() -> Track {
    sequence_track("Keys".into(), melody(), Default::default(), 0, &[]).unwrap()
}
fn with(t: Track) -> Session {
    Session {
        tracks: vec![t],
        bpm: 240.into(),
        ..Session::default()
    }
}
/// Renders take long in a build without optimisation, where some of them stand
/// for the rest.
fn often(n: usize) -> bool {
    !cfg!(debug_assertions) || n.is_multiple_of(8)
}
fn heard(s: &Session) -> Vec<f32> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("x.wav");
    audio::export(s, &path).unwrap();
    let mut wav = WavReader::open(path).unwrap();
    wav.samples::<f32>().map(|x| x.unwrap()).collect()
}
#[track_caller]
fn same_sound(a: &Session, b: &Session, what: &str) {
    let (a, b) = (heard(a), heard(b));
    assert_eq!(a.len(), b.len(), "{what}");
    let at = a.iter().zip(&b).position(|(a, b)| a != b);
    assert_eq!(at, None, "{what}: other samples");
}
/// Into a file and out of it again.
fn through(content: &Content) -> Content {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("One.tcpreset");
    let p = Preset::new(About::named("One"), content).unwrap();
    p.write(&path, false).unwrap();
    assert_eq!(peek(&path).unwrap().kind, content.kind());
    let (new, unknown) = Preset::read(&path).unwrap().content().unwrap();
    assert_eq!(unknown, Vec::<String>::new());
    new
}
fn rack_of(c: Content) -> Rack {
    match c {
        Content::Rack(_, r) => *r,
        _ => panic!("no devices"),
    }
}
/// The same device by a file, on another track.
#[track_caller]
fn moved(s: &Session, what: Which, mut bare: Session, name: &str) -> Session {
    let rack = s.rack(T, what).unwrap();
    let kind = kind_of(&rack, what);
    let rack = rack_of(through(&Content::Rack(kind, Box::new(rack))));
    let to = match what {
        Which::Voice => Put::Instead {
            old: Which::Voice,
            keep: false,
        },
        Which::All => Put::Instead {
            old: Which::All,
            keep: false,
        },
        _ => Put::After(None),
    };
    let done = bare.put_rack(T, &rack, to).unwrap();
    assert_eq!(done.lost, Vec::<String>::new(), "{name}");
    bare
}
/// Every setting that the program lists stands where it stood.
#[track_caller]
fn same_settings(a: &Session, b: &Session, what: &str) {
    let (pa, pb) = (auto::list(a, T), auto::list(b, T));
    assert_eq!(pa.len(), pb.len(), "{what}");
    for (x, y) in pa.iter().zip(&pb) {
        let label = |s: &Session, p: &Param| auto::info(s, T, p).map(|i| i.label());
        assert_eq!(label(a, x), label(b, y), "{what}");
        assert_eq!(auto::read(a, T, x), auto::read(b, T, y), "{what} {x:?}");
    }
}

#[test]
fn every_sound_device_comes_back_with_every_setting() {
    for (n, kind) in Dev::ALL.into_iter().enumerate() {
        let mut m = Module::new(kind);
        for (k, (v, s)) in m.params.iter_mut().zip(kind.specs()).enumerate() {
            let x = s.min + (s.max - s.min) * chance(n * 100 + k);
            *v = if s.steps() > 0 { x.round() } else { x };
            // Channels of this machine stay here. Ports have a test of their own.
            if s.unit == audio::sound::Unit::Jack {
                *v = Jack::code(None);
            }
        }
        if let Some(c) = m.chains.last_mut() {
            let mut inner = Module::new(Dev::ALL[1]);
            (inner.id, inner.on) = (9, false);
            if kind.layered() {
                // There is nothing but layers in these.
                inner = Module {
                    id: 8,
                    ..Module::layer(vec![inner])
                };
            }
            c.push(inner);
        }
        let mut s = with(tone(0.25));
        s.tracks[0].lane.sound.enabled = true;
        s.tracks[0].lane.sound.insert(None, m).unwrap();
        assert!(s.tracks[0].lane.sound.valid(), "{kind:?}");
        let id = s.tracks[0].lane.sound.modules[0].id;
        let new = moved(&s, Which::Module(id), with(tone(0.25)), kind.name());
        same_settings(&s, &new, kind.name());
        let (a, b) = (&s.tracks[0].lane.sound, &new.tracks[0].lane.sound);
        for i in 0..a.len() {
            let (mut a, b) = (a.module(i).unwrap().clone(), b.module(i).unwrap());
            a.id = b.id;
            for (x, y) in a.chains.iter_mut().flatten().zip(b.chains.iter().flatten()) {
                x.id = y.id;
                for (x, y) in x.chains.iter_mut().flatten().zip(y.chains.iter().flatten()) {
                    x.id = y.id;
                }
            }
            assert_eq!(a, *b);
        }
        if often(n) {
            same_sound(&s, &new, kind.name());
        }
    }
}
#[test]
fn a_recorded_space_travels_with_the_convolver() {
    let mut m = Module::new(Dev::Convolver);
    let room = tone(0.1).media.samples(0, 4800).unwrap();
    let room = audio::sound::impulse::Impulse::new("Cellar", &room).unwrap();
    // Projects round it to the same sixteen bits.
    m.impulse = serde_json::from_value(serde_json::to_value(&room).unwrap()).unwrap();
    m.params[1] = audio::sound::impulse::FILE as f32;
    let mut s = with(tone(0.25));
    s.tracks[0].lane.sound.enabled = true;
    s.tracks[0].lane.sound.insert(None, m).unwrap();
    let new = moved(&s, Which::Module(0), with(tone(0.25)), "space");
    let of = |s: &Session| s.tracks[0].lane.sound.modules[0].impulse.clone();
    assert!(of(&s).is_some() && of(&s) == of(&new));
    same_sound(&s, &new, "space");
}

fn plays(p: instruments::Patch, bank: bank::Bank) -> Session {
    let mut seq = melody();
    if p.kind == Inst::Drums {
        for (i, n) in seq.notes.iter_mut().enumerate() {
            n.key = 36 + i as u8;
        }
    }
    seq.play_with(p);
    with(sequence::instrument_track("Keys".into(), seq, 0, bank).unwrap())
}
fn silent_like(s: &Session) -> Session {
    // The same notes under the plain synthesizer.
    let mut seq = s.tracks[0].sequence().unwrap();
    (seq.patch, seq.instrument) = (None, Default::default());
    seq.sample = None;
    seq.pads.clear();
    with(sequence_track("Keys".into(), seq, Default::default(), 0, &[]).unwrap())
}
#[track_caller]
fn voice_returns(s: &Session, what: &str) {
    let new = moved(s, Which::Voice, silent_like(s), what);
    same_settings(s, &new, what);
    let patch = |s: &Session| s.tracks[0].lane.sequence.clone().unwrap().patch;
    assert_eq!(patch(s), patch(&new), "{what}");
    same_sound(s, &new, what);
}
#[test]
fn every_instrument_comes_back_with_every_setting() {
    for (n, kind) in Inst::ALL.into_iter().enumerate() {
        for f in instruments::factory(kind).into_iter().take(3) {
            voice_returns(&plays(f, vec![]), kind.name());
        }
        // Every setting somewhere else than usual.
        let layout = kind.layout();
        let mut p = instruments::Patch::new(kind);
        p.name = "Turned".into();
        for i in 0..layout.len() {
            p.put(i, layout.param(i).plain(chance(n * 1000 + i)));
        }
        let mut s = silent_like(&plays(instruments::Patch::new(kind), vec![]));
        let put = Put::Instead {
            old: Which::Voice,
            keep: false,
        };
        let rack = Rack {
            voice: Some(Voice::Collected(Box::new(p.clone()), vec![])),
            ..Rack::default()
        };
        s.put_rack(T, &rack, put).unwrap();
        let back = rack_of(through(&Content::Rack(Kind::Instrument, Box::new(rack))));
        let Some(Voice::Collected(new, _)) = back.voice else {
            panic!("no instrument");
        };
        assert_eq!(new.values(), p.values(), "{kind:?}");
        assert_eq!(*new, p, "{kind:?}");
    }
}
fn samples() -> bank::Bank {
    vec![tone(0.5).media, tone(0.3).media]
}
fn zone(sample: u16, end: u64) -> instruments::Zone {
    serde_json::from_value(serde_json::json!({
        "name": "Part", "sample": sample, "low": 0, "high": 127, "soft": 1, "loud": 127,
        "root": 60, "start": 100, "end": end, "cents": 12, "gain": -2.5,
    }))
    .unwrap()
}
#[test]
fn a_sampler_brings_its_samples_whichever_way_it_plays() {
    let bank = samples();
    let ways = [
        Way::Repitch,
        Way::Cycle,
        Way::Texture,
        Way::Fragments,
        Way::Spectral,
    ];
    for way in ways {
        let mut p = instruments::Patch::new(Inst::Sampler);
        p.zones = vec![zone(0, 20_000), zone(1, 14_000)];
        (p.zones[0].high, p.zones[1].low) = (60, 61);
        p.zones[0].repeat = Some((4000, 9000));
        p.zones.iter_mut().for_each(|z| z.way = way);
        // Slices with their pitches, and a group with settings of its own.
        let z = &mut p.zones[1];
        (z.pick, z.tuned, z.group) = (instruments::Pick::Turn, true, 2);
        z.marks = vec![5_000, 9_000];
        z.tones = vec![(z.start, 5_730), (5_000, 6_215)];
        assert!(p.set("group2.level", -4.) && p.set("partials.snap", 50.));
        let s = plays(p, bank.clone());
        voice_returns(&s, &format!("{way:?}"));
        let new = moved(&s, Which::Voice, silent_like(&s), "samples");
        let (a, b) = (&s.tracks[0].bank, &new.tracks[0].bank);
        assert_eq!((a.len(), b.len()), (2, 2));
        for (a, b) in a.iter().zip(b) {
            assert!(!Arc::ptr_eq(a, b));
            assert_eq!(
                a.samples(0, a.frames).unwrap(),
                b.samples(0, b.frames).unwrap()
            );
        }
    }
}
#[test]
fn every_drum_voice_comes_back_on_another_pad() {
    let bank = samples();
    let mut p = instruments::Patch::new(Inst::Drums);
    let models = instruments::percussion::MODELS.len();
    for m in 1..models {
        p.dress(m, m);
        for k in 2..PAD_LEN {
            let i = instruments::pad_place(m, k);
            if ![
                instruments::MODEL,
                instruments::LATER,
                instruments::LATEST,
                instruments::MUTE,
                instruments::SOLO,
            ]
            .contains(&k)
            {
                p.put(i, Inst::Drums.layout().param(i).plain(chance(m * 40 + k)));
            }
        }
        p.pad_mut(m).name = format!("Drum {m}");
    }
    // One that plays a sample.
    p.put(instruments::pad_place(0, 0), instruments::SAMPLE as f32);
    *p.pad_mut(0) = instruments::Pad {
        name: "Hit".into(),
        sample: Some(1),
        ..Default::default()
    };
    // Another one keeps the first sample in use.
    p.put(
        instruments::pad_place(models, 0),
        instruments::SAMPLE as f32,
    );
    p.pad_mut(models).sample = Some(0);
    let s = plays(p.clone(), bank);
    for m in 0..models {
        let rack = s.rack(T, Which::Pad(m)).unwrap();
        let rack = rack_of(through(&Content::Rack(Kind::Drum, Box::new(rack))));
        let mut new = plays(instruments::Patch::new(Inst::Drums), vec![]);
        let done = new.put_rack(T, &rack, Put::After(Some(Which::Pad(40))));
        assert_eq!(done.unwrap().at, Some(Which::Pad(40)));
        let q = new.tracks[0].lane.sequence.clone().unwrap().patch.unwrap();
        for k in 0..PAD_LEN {
            let at = |p: &instruments::Patch, pad| p.at(instruments::pad_place(pad, k));
            assert_eq!(at(&p, m), at(&q, 40), "pad {m} setting {k}");
        }
        assert_eq!(p.pad(m).name, q.pad(40).name);
        assert_eq!(q.pad(40).sample, (m == 0).then_some(0));
        assert_eq!(new.tracks[0].bank.len(), usize::from(m == 0));
    }
    // And all of them as a kit.
    voice_returns(&s, "kit");
    assert_eq!(
        kind_of(&s.rack(T, Which::Voice).unwrap(), Which::Voice),
        Kind::Kit
    );
}
const PAD_LEN: usize = instruments::PAD_SIZE;
#[test]
fn the_older_instruments_come_back_too() {
    for instrument in [Instrument::Synth, Instrument::Drums, Instrument::Sampler] {
        let mut seq = melody();
        seq.instrument = instrument;
        (seq.attack, seq.release) = (30, 90);
        (seq.osc_mix, seq.osc_interval, seq.fm) = (40, -5, 20);
        let source = tone(0.5).media.samples(0, 24_000).unwrap();
        let mut from = &source[..0];
        if instrument == Instrument::Sampler {
            seq.sample = Some(Sample {
                len: 24_000,
                root: 55,
            });
            from = &source;
        }
        let t = sequence_track("Keys".into(), seq, crate::session::Voice::Saw, 0, from).unwrap();
        voice_returns(&with(t), classic_name(instrument));
    }
}
/// Out of a preset a device is what it was, to the last byte: settings that came
/// later and are at rest are not written into the project.
#[test]
fn a_note_effect_from_a_preset_is_written_as_it_was() {
    for kind in notefx::Kind::ALL {
        let mut s = with(keys());
        let fx = &mut s.tracks[0].lane.sequence.as_mut().unwrap().fx;
        fx.0.push(notefx::Device::new(kind));
        let new = moved(&s, Which::Notes(0), with(keys()), kind.name());
        let text = |s: &Session| {
            let mut d = s.tracks[0].lane.sequence.as_ref().unwrap().fx.0[0].clone();
            d.id = 0;
            serde_json::to_string(&d).unwrap()
        };
        assert_eq!(text(&new), text(&s), "{kind:?}");
    }
}
#[test]
fn every_note_effect_comes_back_with_every_setting() {
    for (n, kind) in notefx::Kind::ALL.into_iter().enumerate() {
        let mut d = notefx::Device::new(kind);
        for (k, s) in kind.specs().iter().enumerate() {
            let x = f32::from(s.min) + f32::from(s.max - s.min) * chance(n * 50 + k);
            d = d.with(k, x.round() as i16);
        }
        // As the editor keeps it.
        d.trim();
        for (k, s) in d.pattern().iter_mut().enumerate() {
            s.velocity = 20 + k as u8;
            s.skip = kind == notefx::Kind::Arpeggiator && k % 3 == 1;
        }
        if kind == notefx::Kind::Retune {
            d.scale = Some(notefx::ScaleFile {
                name: "Five".into(),
                steps: vec![240_000, 480_000, 720_000, 960_000, 1_200_000],
            });
        }
        let mut s = with(keys());
        s.tracks[0]
            .lane
            .sequence
            .as_mut()
            .unwrap()
            .fx
            .0
            .push(d.clone());
        if !s.tracks[0].lane.sequence.as_ref().unwrap().fx.valid() {
            panic!("{kind:?} is not valid to begin with");
        }
        let new = moved(&s, Which::Notes(0), with(keys()), kind.name());
        if let Some(at) = notefx::listens_at(&d).filter(|_| kind == notefx::Kind::Receiver) {
            // The track it takes notes from belongs to its project.
            let fx = &mut s.tracks[0].lane.sequence.as_mut().unwrap().fx;
            fx.0[0].put(at as u16, 0);
        }
        same_settings(&s, &new, kind.name());
        let mut back = new.tracks[0].lane.sequence.as_ref().unwrap().fx.0[0].clone();
        back.id = d.id;
        // Taking no source is all it can do elsewhere.
        d = {
            let mut one = notefx::Chain(vec![d]);
            one.relisten(|_| 0);
            one.0.remove(0)
        };
        assert_eq!(back, d);
        if notefx::Chain(vec![back]).0[0].patch.is_none() {
            same_sound(&s, &new, kind.name());
        }
    }
}
#[test]
fn patches_come_back_with_every_sort_of_module() {
    for i in 0..modular::PRESETS.len() {
        let mut p = modular::Patch::preset(i);
        p.enabled = true;
        if modular::preset_is_notes(i) {
            continue;
        }
        let mut s = with(if modular::preset_is_effect(i) {
            tone(0.25)
        } else {
            keys()
        });
        let bare = s.clone();
        s.tracks[0].lane.modular = p;
        let new = moved(&s, Which::Patch, bare, modular::PRESETS[i]);
        assert_eq!(s.tracks[0].lane.modular, new.tracks[0].lane.modular);
        if i % 6 == 0 {
            same_sound(&s, &new, modular::PRESETS[i]);
        }
    }
    // Every kind there is, each with settings of its own.
    for some in modular::Kind::ALL.chunks(40) {
        let mut p = modular::Patch::default();
        for (n, &kind) in some.iter().enumerate() {
            let mut node = modular::Node::new(kind);
            node.name = format!("No {n}");
            for (k, (v, s)) in node.params.iter_mut().zip(kind.info().params).enumerate() {
                let x = s.min + (s.max - s.min) * chance(n * 99 + k);
                *v = [x, x.round()]
                    .into_iter()
                    .find(|x| s.accepts(*x))
                    .unwrap_or(s.default);
            }
            // Neither other tracks nor connectors are in a preset.
            if kind == modular::Kind::Sidechain || kind.gear() {
                node.params[0] = 0.;
            }
            p.add(node).unwrap();
        }
        if let Err(e) = p.check() {
            // Long delays do not all fit into one patch, whatever their kind.
            assert!(e.to_string().contains("delays"), "{e}");
            let half = p.nodes.len() / 2;
            p.nodes.truncate(half);
        }
        let mut s = with(tone(0.1));
        s.tracks[0].lane.modular = p;
        if s.tracks[0].lane.modular.check().is_ok() {
            let new = moved(&s, Which::Patch, with(tone(0.1)), "all kinds");
            assert_eq!(s.tracks[0].lane.modular, new.tracks[0].lane.modular);
        }
    }
}

fn routed(kind: modulation::Kind, n: usize) -> Session {
    let mut s = with(keys());
    let l = &mut s.tracks[0].lane;
    l.sound.enabled = true;
    let mut m = Module::new(Dev::ALL[0]);
    m.on = true;
    l.sound.insert(None, m).unwrap();
    let id = l.sound.modules[0].id;
    let mut m = Modulator::new(kind, Home::Module(id));
    for (k, (v, s)) in m.params.iter_mut().zip(kind.specs()).enumerate() {
        let x = s.min + (s.max - s.min) * chance(n * 77 + k);
        *v = if s.steps() > 0 { x.round() } else { x };
        if s.unit == audio::sound::Unit::Jack {
            // Which input it is stays on this computer.
            *v = 0.;
        }
    }
    let m = l.modulation.add(m).unwrap();
    let to = Param::Module {
        module: id,
        kind: Dev::ALL[0],
        param: 1,
    };
    l.modulation.connect(m, 0, to, 0.4, "It".into()).unwrap();
    s
}
use crate::audio::modulation;
#[test]
fn every_modulator_comes_back_with_its_routes() {
    for (n, kind) in modulation::Kind::ALL.into_iter().enumerate() {
        let s = routed(kind, n);
        // With its device.
        let id = s.tracks[0].lane.sound.modules[0].id;
        let new = moved(&s, Which::Module(id), with(keys()), kind.name());
        same_settings(&s, &new, kind.name());
        if often(n) {
            same_sound(&s, &new, kind.name());
        }
        // By itself, onto a device like the one it was on.
        let mut bare = s.clone();
        bare.tracks[0].lane.modulation = Default::default();
        let rack = s.rack(T, Which::Modulator(1)).unwrap();
        let rack = rack_of(through(&Content::Rack(Kind::Modulator, Box::new(rack))));
        let done = bare.put_rack(T, &rack, Put::After(Some(Which::Module(id))));
        let done = done.unwrap();
        assert_eq!((done.at, done.lost.len()), (Some(Which::Modulator(1)), 0));
        same_settings(&s, &bare, kind.name());
        assert_eq!(
            s.tracks[0].lane.modulation.list,
            bare.tracks[0].lane.modulation.list
        );
    }
}

/// A track with something of everything.
fn everything() -> Session {
    everything_with(samples().remove(0))
}
fn everything_with(sample: Arc<Media>) -> Session {
    let mut p = instruments::factory(Inst::Drums).remove(0);
    p.put(instruments::pad_place(20, 0), instruments::SAMPLE as f32);
    p.pad_mut(20).sample = Some(0);
    let mut s = plays(p, vec![sample]);
    s.routing.add("Hall").unwrap();
    let bus = s.routing.buses[0].id;
    let l = &mut s.tracks[0].lane;
    l.name = "Beats".into();
    (l.volume, l.pan, l.send) = (0.5, -0.25, 0.3);
    (l.depth, l.period, l.swing) = (0.2, 2., 0);
    l.look.color = 5;
    l.record.monitor = takes::Monitor::On;
    l.routing.dynamics.ratio = 3.;
    l.routing.sends.push(audio::routing::Send {
        bus,
        level: 0.4,
        pre: false,
    });
    let q = l.sequence.as_mut().unwrap();
    q.fx = notefx::Chain::factory(5);
    l.chain = vec![Device::new(Fx::Drive), Device::new(Fx::Delay)];
    l.chain[1].enabled = false;
    l.modular = modular::Patch::preset(
        (0..modular::PRESETS.len())
            .find(|i| modular::preset_is_effect(*i))
            .unwrap(),
    );
    l.modular.enabled = true;
    l.sound = audio::sound::Patch::preset(1);
    l.sound.enabled = true;
    auto::settle_notes(l);
    let id = l.sound.modules[0].id;
    let note = auto::note_ids(l)[0];
    let ins = auto::device_ids(l);
    l.chain.iter_mut().zip(&ins).for_each(|(d, i)| d.id = *i);
    let kind = l.sound.modules[0].kind;
    let targets = [
        (
            Home::Module(id),
            Param::Module {
                module: id,
                kind,
                param: 0,
            },
        ),
        (
            Home::Insert(ins[0]),
            Param::Insert {
                device: ins[0],
                fx: Fx::Drive,
                knob: auto::Knob::Amount,
            },
        ),
        (Home::Notes(note), auto::note_param(l, 0, 0).unwrap()),
        (Home::Track, Param::Send(bus)),
        (Home::Track, Param::Volume),
    ];
    for (home, to) in targets {
        let id = l
            .modulation
            .add(Modulator::new(modulation::Kind::Lfo, home))
            .unwrap();
        l.modulation
            .connect(id, 0, to, 0.2, "There".into())
            .unwrap();
    }
    s
}
#[test]
fn a_chain_replaces_or_joins_the_devices_of_another_track() {
    let s = everything();
    let mut bare = silent_like(&s);
    bare.routing = s.routing.clone();
    let new = moved(&s, Which::All, bare.clone(), "chain");
    // The sheet of an older release comes as the modulators that do the same.
    let sheet = s;
    let mut s = sheet.clone();
    let l = &mut s.tracks[0].lane;
    older::settle(&mut l.sound, &mut l.modulation);
    assert!(s.tracks[0].lane.sound.routes.is_empty());
    let (a, b) = (&s.tracks[0].lane, &new.tracks[0].lane);
    assert_eq!(a.modular, b.modular);
    assert_eq!(
        (a.chain.len(), a.sound.len()),
        (b.chain.len(), b.sound.len())
    );
    assert_eq!(a.sound.lfos, b.sound.lfos);
    assert_eq!(a.sound.routes.len(), b.sound.routes.len());
    assert_eq!(a.modulation.list.len(), b.modulation.list.len());
    let routes = |l: &Lane| -> usize { l.modulation.list.iter().map(|m| m.routes.len()).sum() };
    assert_eq!(routes(a), routes(b));
    // The mixer is not part of it.
    let mut level = new.clone();
    let m = &s.tracks[0].lane;
    let l = &mut level.tracks[0].lane;
    (l.volume, l.pan, l.send) = (m.volume, m.pan, m.send);
    (l.depth, l.period) = (m.depth, m.period);
    l.routing = m.routing.clone();
    same_settings(&s, &level, "chain");
    same_sound(&s, &level, "chain");
    // Loaded again, it does not add to what is there.
    let rack = sheet.rack(T, Which::All).unwrap();
    let mut twice = new.clone();
    let put = Put::Instead {
        old: Which::All,
        keep: false,
    };
    twice.put_rack(T, &rack, put).unwrap();
    assert_eq!(twice.tracks[0].lane.sound.len(), a.sound.len());
    // Behind what is there, on an audio track, only effects can go.
    let mut audio = with(tone(0.5));
    let mut some = rack.clone();
    some.modular = Default::default();
    let done = audio.put_rack(T, &some, Put::After(None)).unwrap();
    assert!(done.lost.contains(&"what works on notes".to_string()));
    let done = audio.put_rack(T, &some, Put::After(None)).unwrap();
    assert_eq!(audio.tracks[0].lane.sound.len(), a.sound.len() * 2);
    assert!(!done.lost.iter().any(|x| x.contains("macros")), "{:?}", done.lost);
    // A bus takes the sound devices.
    let bus = Owner::Bus(s.routing.buses[0].id);
    let mut other = s.clone();
    other.put_rack(bus, &rack, Put::After(None)).unwrap();
    assert_eq!(other.routing.buses[0].effects.len(), a.sound.len());
    heard(&audio);
    heard(&other);
}
#[test]
fn a_track_comes_back_as_a_new_one() {
    let s = everything();
    let t = TrackSound::of(&s, 0).unwrap();
    let Content::Track(t) = through(&Content::Track(Box::new(t))) else {
        panic!("no track");
    };
    let mut new = Session {
        bpm: 240.into(),
        ..Session::default()
    };
    new.tracks.push(tone(0.1));
    // There is no such bus here.
    let end = folders::Place {
        folder: 0,
        index: 1,
    };
    let mut poor = new.clone();
    let (at, done) = poor.put_track(&t, end).unwrap();
    assert_eq!(at, 1);
    assert!(poor.tracks[1].lane.routing.sends.is_empty());
    assert!(
        done.lost.iter().any(|x| x.contains("Hall")),
        "{:?}",
        done.lost
    );
    // Here is one of the same name with another number.
    new.routing.add("Other").unwrap();
    new.routing.add("hall").unwrap();
    let hall = new.routing.buses[1].id;
    let (at, done) = new.put_track(&t, end).unwrap();
    assert_eq!(done.lost, Vec::<String>::new());
    assert_eq!(new.tracks[at].lane.routing.sends[0].bus, hall);
    let to: Vec<&Param> = new.tracks[at]
        .lane
        .modulation
        .list
        .iter()
        .flat_map(|m| &m.routes)
        .map(|r| &r.to)
        .collect();
    assert!(to.contains(&&Param::Send(hall)), "{to:?}");
    let l = &new.tracks[at].lane;
    let old = &s.tracks[0].lane;
    assert_eq!((l.volume, l.pan, l.send), (0.5, -0.25, 0.3));
    assert_eq!(
        (l.look, l.record, l.depth),
        (old.look, old.record, old.depth)
    );
    assert_eq!(l.routing.dynamics, old.routing.dynamics);
    assert!(l.clips.iter().all(|c| c.is_blank()));
    // With the same notes it sounds the same.
    let mut a = s.clone();
    let mut b = new.clone();
    b.tracks.remove(0);
    b.routing = a.routing.clone();
    let mut seq = b.tracks[0].sequence().unwrap();
    seq.notes = a.tracks[0].sequence().unwrap().notes;
    b.resequence(0, seq, Default::default(), 0).unwrap();
    b.tracks[0].lane.clips = a.tracks[0].lane.clips.clone();
    for m in b.tracks[0]
        .lane
        .modulation
        .list
        .iter_mut()
        .flat_map(|m| &mut m.routes)
    {
        if let Param::Send(id) = &mut m.to {
            *id = a.routing.buses[0].id;
        }
    }
    b.tracks[0].lane.routing = a.tracks[0].lane.routing.clone();
    a.bpm = 240.into();
    same_sound(&a, &b, "track");
    // An audio track, too.
    let t = TrackSound::of(&with(tone(0.2)), 0).unwrap();
    assert!(!t.keys);
    let (at, _) = new.put_track(&t, end).unwrap();
    assert!(!new.tracks[at].takes_notes());
}
#[test]
fn a_clip_of_notes_brings_its_notes_curves_and_devices() {
    let mut s = everything();
    let mut seq = s.tracks[0].sequence().unwrap();
    seq.resize(2);
    seq.notes.push(note(BAR + 40, 38, 100));
    seq.notes[0].expression.cents = 33;
    seq.tidy();
    s.resequence(0, seq.clone(), Default::default(), 0).unwrap();
    let frames = seq.frames();
    let id = s.tracks[0].lane.sound.modules[0].id;
    let kind = s.tracks[0].lane.sound.modules[0].kind;
    let c = &mut s.tracks[0].lane.clips[0];
    (c.offset, c.len, c.start) = (0, frames, 1000);
    c.set_cue(|q| {
        q.name = "Groove".into();
        q.loop_len = frames / 2;
    });
    c.curves = vec![Curve {
        param: Param::Module {
            module: id,
            kind,
            param: 1,
        },
        label: "Turn".into(),
        points: vec![
            Point::new(100, 0.2, Shape::Curve(0.5)),
            Point::new(frames / 2, 0.9, Shape::Hold),
        ],
    }];
    c.level.gain = 0.7;
    let old = c.clone();
    let clip = ClipSound::of(&s, 0, &old).unwrap();
    let Content::Clip(clip) = through(&Content::Clip(Box::new(clip))) else {
        panic!("no clip");
    };
    assert_eq!(clip.name(), "Groove");
    let Matter::Notes(q) = &clip.matter else {
        panic!("no notes")
    };
    assert_eq!(q.notes, seq.notes);
    // Onto the empty area: with its instrument and devices.
    let mut new = Session {
        bpm: 240.into(),
        ..Session::default()
    };
    let (track, at, done) = new.put_clip(&clip, Spot::Song(None, 5000)).unwrap();
    assert_eq!((track, at), (0, Some(0)));
    let l = &new.tracks[0].lane;
    let c = &l.clips[0];
    assert_eq!((c.start, c.len), (5000, old.len));
    assert_eq!(
        (c.level.clone(), c.cue().clone()),
        (old.level.clone(), old.cue().clone())
    );
    let module = l.sound.modules[0].id;
    assert_eq!(
        c.curves[0].param,
        Param::Module {
            module,
            kind,
            param: 1
        }
    );
    let from = |c: &Clip| -> Vec<_> {
        c.curves[0]
            .points
            .iter()
            .map(|p| (p.at - c.offset, p.value, p.shape))
            .collect()
    };
    assert_eq!(from(c), from(&old));
    assert!(
        done.lost.iter().all(|x| x.contains("There")),
        "{:?}",
        done.lost
    );
    // Onto a track with notes, at another tempo, and into a slot.
    let mut slow = with(keys());
    slow.bpm = 120.into();
    let mut half = melody();
    half.bpm = 120.into();
    slow.tracks[0] = sequence_track("Slow".into(), half, Default::default(), 0, &[]).unwrap();
    let (track, _, _) = slow.put_clip(&clip, Spot::Slot(0, 3)).unwrap();
    assert_eq!(track, 0);
    let c = slow.tracks[0].lane.slot(3).unwrap();
    assert!(c.len.abs_diff(old.len * 2) < 4, "{} {}", c.len, old.len);
    // Onto audio, beside which it stays a clip of notes.
    let audio = with(tone(0.2));
    let mut slot = audio.clone();
    assert_eq!(slot.put_clip(&clip, Spot::Slot(0, 3)).unwrap().0, 0);
    let l = &slot.tracks[0].lane;
    assert!(l.keys(l.slot(3).unwrap()) && !l.keys(&l.clips[0]));
    // In the song it brings its instrument on a track of its own.
    let mut song = audio.clone();
    let (track, ..) = song.put_clip(&clip, Spot::Song(Some(0), 0)).unwrap();
    assert_eq!(track, 1);
}
#[test]
fn a_clip_of_audio_can_still_be_stretched() {
    let mut s = with(tone(2.));
    s.tracks[0].lane.clips[0].len = 48_000;
    s.tracks[0].lane.clips[0].offset = 20_000;
    s.elastic(0, 0, elastic::Edit::Length(60_000)).unwrap();
    s.elastic(0, 0, elastic::Edit::Pitch(300)).unwrap();
    let c = &mut s.tracks[0].lane.clips[0];
    let at = c.offset;
    c.fade_in = Some((at, at + 2000));
    c.fade_out = Some((at + c.len - 900, at + c.len));
    c.level.envelope = vec![(at + 100, 0.4), (at + 30_000, 1.2)];
    c.curves = vec![Curve {
        param: Param::Gain,
        label: "Gain".into(),
        points: vec![
            Point::new(at + 10, 0.3, Shape::Linear),
            Point::new(at + 9000, 0.8, Shape::Linear),
        ],
    }];
    let old = c.clone();
    let clip = ClipSound::of(&s, 0, &old).unwrap();
    let Matter::Audio(m) = &clip.matter else {
        panic!("no audio")
    };
    assert!(m.frames <= 48_000 + 60_000 + 10, "{}", m.frames);
    let Content::Clip(clip) = through(&Content::Clip(Box::new(clip))) else {
        panic!("no clip");
    };
    let mut new = with(tone(0.3));
    new.tracks[0].lane.clips.clear();
    let (track, at, _) = new.put_clip(&clip, Spot::Song(Some(0), 0)).unwrap();
    assert_eq!((track, at), (0, Some(0)));
    let mut plain = s.clone();
    plain.tracks[0].lane.clips[0].start = 0;
    new.tracks[0].lane.volume = plain.tracks[0].lane.volume;
    same_sound(&plain, &new, "stretched clip");
    assert!(new.tracks[0].lane.clips[0].elastic.is_some());
    // Both go on from the original recording.
    for s in [&mut plain, &mut new] {
        s.elastic(0, 0, elastic::Edit::Pitch(0)).unwrap();
        s.elastic(0, 0, elastic::Edit::Length(48_000)).unwrap();
    }
    same_sound(&plain, &new, "stretched back");
}
/// Nothing in it knows of a linked clip, a take or a place on this computer.
#[track_caller]
fn alone(clip: &Clip) {
    assert!(clip.takes.is_none());
    assert!(clip.notes.as_ref().is_none_or(|v| v.link == 0));
    assert!(clip.reel.as_ref().is_none_or(|r| r.link == 0));
}
#[test]
fn a_clip_with_a_loop_brings_its_own_notes_and_nobody_elses() {
    let bar = 96_000;
    let mut s = with(keys());
    s.bpm = 120.into();
    let mut slow = melody();
    slow.bpm = 120.into();
    s.tracks[0] = sequence_track("Slow".into(), slow, Default::default(), 0, &[]).unwrap();
    s.tracks[0].lane.clips = vec![Clip::blank()];
    s.tracks[0].lane.sound.insert(None, Module::new(Dev::Gain)).unwrap();
    s.tracks[0].lane.sound.enabled = true;
    let id = s.tracks[0].lane.sound.modules[0].id;
    let own = vec![note(0, 50, 200), note(480, 57, 1500), note(1400, 62, 900)];
    s.lay_notes(0, bar, 2 * bar, own).unwrap();
    s.lay_notes(0, 9 * bar, 10 * bar, vec![note(0, 90, 100)]).unwrap();
    let at = |s: &Session| s.tracks[0].lane.clips.iter().position(|c| c.start == bar).unwrap();
    let first = [(0, at(&s))];
    s.loop_clips(&first, clips::Looping::Shown).unwrap();
    s.resize_clips(&first, false, (bar * 5 / 2) as i64).unwrap();
    let first = [(0, at(&s))];
    let c = &mut s.tracks[0].lane.clips[first[0].1];
    let (from, param) = (c.offset, 0);
    let kind = Dev::Gain;
    c.curves = vec![Curve {
        param: Param::Module { module: id, kind, param },
        label: "Turn".into(),
        points: vec![
            Point::new(from, 0.2, Shape::Linear),
            Point::new(from + bar / 2, 0.8, Shape::Linear),
        ],
    }];
    s.duplicate_clips(&first, true).unwrap();
    let (t, at) = (&s.tracks[0], at(&s));
    let all = t.lane.clips.iter().map(|c| (c.start, c.len, c.link()));
    assert!(t.lane.linked_at(takes::Place::Clip(at)), "{:?}", all.collect::<Vec<_>>());
    let made = ClipSound::of(&s, 0, &t.lane.clips[at]).unwrap();
    let whole = Content::Clip(Box::new(made));
    let Content::Clip(clip) = through(&whole) else {
        panic!("no clip");
    };
    alone(&clip.clip);
    let Matter::Notes(q) = &clip.matter else {
        panic!("no notes")
    };
    assert_eq!((q.notes.len(), q.phrases.len()), (3, 1), "{:?}", q.notes);
    // It sounds the same where it was, rounds, curve and all.
    let mut only = s.clone();
    only.tracks[0].lane.clips = vec![s.tracks[0].lane.clips[at].clone()];
    let mut new = Session {
        bpm: 120.into(),
        master: s.master,
        ..Session::default()
    };
    let (track, j, _) = new.put_clip(&clip, Spot::Song(None, bar)).unwrap();
    assert_eq!((track, j), (0, Some(0)));
    let c = &new.tracks[0].lane.clips[0];
    assert!(c.loops() && c.len == only.tracks[0].lane.clips[0].len);
    new.tracks[0].lane.volume = only.tracks[0].lane.volume;
    same_sound(&only, &new, "looped clip");
    // Twice on one track: independent of each other.
    let (_, j, _) = new.put_clip(&clip, Spot::Song(Some(0), 6 * bar)).unwrap();
    let j = j.unwrap();
    new.transpose_clips(&[(0, j)], 12).unwrap();
    let t = &new.tracks[0];
    let first: Vec<u8> = t.notes_of(&t.lane.clips[0], u64::MAX).iter().map(|n| n.note.key).collect();
    assert!(first.contains(&50) && !first.contains(&69), "{first:?}");
    // In a slot the loop is among the launch settings, and back again.
    new.put_clip(&clip, Spot::Slot(0, 2)).unwrap();
    let slot = new.tracks[0].lane.slot(2).unwrap().clone();
    assert!(slot.cue().looped, "{:?}", slot.cue());
    let banked = ClipSound::of(&new, 0, &slot).unwrap();
    assert_eq!((clip.slot, banked.slot), (Some(false), Some(true)));
    let (_, j, _) = new.put_clip(&banked, Spot::Song(Some(0), 12 * bar)).unwrap();
    assert!(new.tracks[0].lane.clips[j.unwrap()].loops());
}
#[test]
fn clips_with_events_come_back_as_they_were() {
    let s = events::sample::busy().unwrap();
    let place = |s: &Session, i: usize| s.tracks[0].lane.clips[i].start;
    for i in 0..s.tracks[0].lane.clips.len() {
        let old = &s.tracks[0].lane.clips[i];
        let made = ClipSound::of(&s, 0, old).unwrap();
        let Content::Clip(clip) = through(&Content::Clip(Box::new(made))) else {
            panic!("no clip");
        };
        alone(&clip.clip);
        let Matter::Audio(m) = &clip.matter else {
            panic!("no audio")
        };
        // No more of the recording than it needs.
        assert!(m.frames < s.tracks[0].media.frames, "{i}");
        let mut only = s.clone();
        only.tracks.truncate(1);
        only.tracks[0].lane.clips = vec![old.clone()];
        only.tracks[0].lane.slots = None;
        let mut new = only.clone();
        new.tracks[0] = with(tone(0.1)).tracks.remove(0);
        new.tracks[0].lane.clips.clear();
        new.tracks[0].lane.volume = only.tracks[0].lane.volume;
        let (track, j, _) = new.put_clip(&clip, Spot::Song(Some(0), place(&s, i))).unwrap();
        assert_eq!((track, j), (0, Some(0)));
        let c = &new.tracks[0].lane.clips[0];
        let count = |c: &Clip| c.reel.as_ref().map(|r| r.list().len());
        assert_eq!((count(c), c.loops(), c.len), (count(old), old.loops(), old.len));
        same_sound(&only, &new, &format!("clip {i} with events"));
        // And in a slot of another song.
        let mut other = with(tone(0.1));
        other.put_clip(&clip, Spot::Slot(0, 1)).unwrap();
        let c = other.tracks[0].lane.slot(1).unwrap();
        assert!(count(c) == count(old) && (c.cue().looped || !old.loops()));
    }
}
#[test]
fn earlier_builds_read_the_clips_that_they_understand() {
    let dir = tempfile::tempdir().unwrap();
    let format = |c: ClipSound| {
        let path = dir.path().join("c.tcpreset");
        let _ = std::fs::remove_file(&path);
        let p = Preset::new(About::named("C"), &Content::Clip(Box::new(c))).unwrap();
        p.write(&path, false).unwrap();
        lines(&path).0["format"].as_u64().unwrap()
    };
    let mut s = with(keys());
    let c = s.tracks[0].lane.clips[0].clone();
    assert_eq!(format(ClipSound::of(&s, 0, &c).unwrap()), 1);
    s.loop_clips(&[(0, 0)], clips::Looping::Shown).unwrap();
    let c = s.tracks[0].lane.clips[0].clone();
    assert_eq!(format(ClipSound::of(&s, 0, &c).unwrap()), 2);
    let s = events::sample::busy().unwrap();
    let c = &s.tracks[0].lane.clips[0];
    assert_eq!(format(ClipSound::of(&s, 0, c).unwrap()), 2);
}
#[test]
fn drum_patterns_fit_any_kit_and_curves_any_stretch() {
    let mut s = plays(instruments::factory(Inst::Drums).remove(0), vec![]);
    let c = s.tracks[0].lane.clips[0].clone();
    let p = Pattern::of(&s, 0, &c).unwrap();
    assert_eq!(p.notes[0].key, 0);
    let Content::Pattern(p) = through(&Content::Pattern(p)) else {
        panic!()
    };
    let mut kit = instruments::Patch::new(Inst::Drums);
    kit.set("kit.base", 48.);
    let mut other = plays(kit, vec![]);
    let clip = other.pattern_clip(&p, 0, "Beat").unwrap();
    let seq = other.tracks[0].sequence().unwrap();
    let new: Vec<u8> = seq
        .notes
        .iter()
        .filter(|n| n.tick >= BAR)
        .map(|n| n.key)
        .collect();
    let old = s.tracks[0].sequence().unwrap();
    let old: Vec<u8> = old.notes.iter().map(|n| n.key + 12).collect();
    assert_eq!((new, clip.cue().name.as_str()), (old, "Beat"));
    s.tracks[0] = keys();
    assert!(Pattern::of(&s, 0, &c).is_err());
    assert!(s.pattern_clip(&p, 0, "Beat").is_err());

    let points = [
        Point::new(0, 0., Shape::Linear),
        Point::new(1000, 1., Shape::Curve(-0.4)),
        Point::new(3000, 0.2, Shape::Hold),
    ];
    let d = Drawn::of(&points, (500, 2500), &s.sections()).unwrap();
    let Content::Curve(d) = through(&Content::Curve(d)) else {
        panic!()
    };
    let again = d.over((500, 2500));
    for at in (500..=2500).step_by(100) {
        let (a, b) = (auto::value(&points, at), auto::value(&again, at));
        assert!((a.unwrap() - b.unwrap()).abs() < 1e-4, "{at}");
    }
    assert_eq!(d.over((0, 4000)).last().unwrap().at, 4000);
}

/// The two lines of a preset file.
fn lines(path: &Path) -> (Value, Value) {
    let data = std::fs::read(path).unwrap();
    let mut all = data.split(|b| *b == b'\n');
    let mut next = || serde_json::from_slice(all.next().unwrap()).unwrap();
    (next(), next())
}
fn write(path: &Path, mut head: Value, body: &Value) {
    let body = body.to_string() + "\n";
    head["body"] = body.len().into();
    std::fs::write(path, format!("{head}\n{body}")).unwrap();
}
#[test]
fn older_and_later_files_load_and_keep_what_they_say() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Old.tcpreset");
    let s = routed(modulation::Kind::Lfo, 3);
    let id = s.tracks[0].lane.sound.modules[0].id;
    let rack = s.rack(T, Which::Module(id)).unwrap();
    let content = Content::Rack(Kind::Device, Box::new(rack));
    let mut p = Preset::new(About::named("Old"), &content).unwrap();
    p.write(&path, false).unwrap();
    let (mut head, mut body) = lines(&path);
    // As an earlier build would have it: some settings did not exist.
    let device = &mut body["devices"][0];
    let all = device["settings"].as_object_mut().unwrap();
    let specs = Dev::ALL[0].specs();
    let gone = specs.last().unwrap();
    assert!(all.remove(gone.name).is_some());
    device.as_object_mut().unwrap().remove("parts");
    let turns = &mut body["modulation"]["list"][0];
    let lfo = modulation::Kind::Lfo.specs();
    turns["settings"]
        .as_object_mut()
        .unwrap()
        .remove(lfo[1].name)
        .unwrap();
    // As a later one might: there are more of them.
    body["devices"][0]["settings"]["Sparkle"] = 0.5.into();
    body["devices"][0]["halo"] = serde_json::json!({"deep": [1, 2]});
    body["modulation"]["list"][0]["wobble"] = true.into();
    body["future"] = "yes".into();
    head["mood"] = "calm".into();
    head["about"]["season"] = "winter".into();
    write(&path, head.clone(), &body);
    let read = Preset::read(&path).unwrap();
    let (content, unknown) = read.content().unwrap();
    assert_eq!(unknown.len(), 4, "{unknown:?}");
    let rack = rack_of(content);
    let m = &rack.sound.modules[0];
    assert_eq!(*m.params.last().unwrap(), gone.default);
    assert_eq!(m.params[0], s.tracks[0].lane.sound.modules[0].params[0]);
    assert_eq!(rack.modulation.list[0].params[1], lfo[1].default);
    let mut one = with(keys());
    one.put_rack(T, &rack, Put::After(None)).unwrap();
    heard(&one);
    // Written back, by a new description and by a new state of the device.
    describe(&path, |a| {
        a.name = "Newer".into();
        a.tags = vec!["Warm".into(), "warm".into(), " ".into()];
    })
    .unwrap();
    let (h, b) = lines(&path);
    assert_eq!(b, body);
    assert_eq!(
        (&h["mood"], &h["about"]["season"]),
        (&"calm".into(), &"winter".into())
    );
    assert_eq!(
        (
            &h["about"]["name"],
            h["about"]["tags"].as_array().unwrap().len()
        ),
        (&"Newer".into(), 1)
    );
    p.succeed(&read);
    p.write(&path, true).unwrap();
    let (h, b) = lines(&path);
    assert_eq!(h["mood"], "calm");
    assert_eq!(h["about"]["season"], "winter");
    assert_eq!(b["devices"][0]["settings"]["Sparkle"], 0.5);
    assert_eq!(b["devices"][0]["halo"]["deep"][1], 2);
    assert_eq!(b["modulation"]["list"][0]["wobble"], true);
    assert_eq!(b["future"], "yes");
    // Values that are out of range are not a reason to refuse it.
    body["devices"][0]["settings"][specs[0].name] = 1e9.into();
    write(&path, head.clone(), &body);
    let rack = rack_of(Preset::read(&path).unwrap().content().unwrap().0);
    assert_eq!(rack.sound.modules[0].params[0], specs[0].max);
    // Another format, another sort of thing, another device.
    let refused = |head: &Value, body: &Value| {
        write(&path, head.clone(), body);
        match Preset::read(&path) {
            Err(e) => e.to_string(),
            Ok(p) => p.content().err().unwrap().to_string(),
        }
    };
    let mut other = head.clone();
    other["format"] = (FORMAT + 1).into();
    assert!(refused(&other, &body).contains("later version"));
    assert_eq!(peek(&path).unwrap_err().name, Some("Old".into()));
    let mut other = head.clone();
    other["kind"] = "dance".into();
    assert!(refused(&other, &body).contains("sort of preset"));
    body["devices"][0]["kind"] = "Teleporter".into();
    assert!(refused(&head, &body).contains("Teleporter"));
    // Rubbish is refused, too, wherever it begins.
    let whole = {
        let content = Content::Rack(
            Kind::Instrument,
            Box::new(Rack {
                voice: Some(Voice::Collected(
                    Box::new(instruments::Patch::new(Inst::Sampler)),
                    vec![],
                )),
                ..Rack::default()
            }),
        );
        let mut out = vec![];
        let p = Preset::new(About::named("Whole"), &content).unwrap();
        p.write_to(&mut out).unwrap();
        out
    };
    for cut in [0, 1, 20, whole.len() / 2, whole.len() - 3] {
        std::fs::write(&path, &whole[..cut]).unwrap();
        assert!(Preset::read(&path).is_err(), "{cut}");
    }
}
#[test]
fn a_setting_keeps_what_moves_it_when_the_device_is_another_one() {
    let mut s = routed(modulation::Kind::Lfo, 1);
    let id = s.tracks[0].lane.sound.modules[0].id;
    let (old, param) = (Dev::ALL[0], 1usize);
    let name = old.specs()[param].name;
    // Some device with a setting of the same name in another place.
    let new = Dev::ALL.into_iter().skip(1).find(|k| {
        k.specs()
            .iter()
            .position(|s| s.name == name)
            .is_some_and(|i| i != param)
    });
    let Some(new) = new else {
        panic!("no other {name}")
    };
    let to = new.specs().iter().position(|s| s.name == name).unwrap() as u8;
    s.tracks[0].lane.sound.modules[0].on = false;
    s.tracks[0].lane.curves = vec![Curve {
        param: Param::Module {
            module: id,
            kind: old,
            param: param as u8,
        },
        label: name.into(),
        points: vec![Point::new(0, 0.3, Shape::Hold)],
    }];
    s.tracks[0]
        .lane
        .sound
        .insert(None, Module::new(Dev::ALL[2]))
        .unwrap();
    let mut rack = Rack::default();
    rack.sound.modules.push(Module::new(new));
    let place = |s: &Session| {
        s.tracks[0]
            .lane
            .sound
            .modules
            .iter()
            .map(|m| m.kind)
            .collect::<Vec<_>>()
    };
    for keep in [true, false] {
        let mut t = s.clone();
        let done = t
            .put_rack(
                T,
                &rack,
                Put::Instead {
                    old: Which::Module(id),
                    keep,
                },
            )
            .unwrap();
        assert_eq!(done.at, Some(Which::Module(id)));
        assert_eq!(place(&t), [new, Dev::ALL[2]]);
        let l = &t.tracks[0].lane;
        assert!(!l.sound.modules[0].on, "it stays off");
        if keep {
            let there = Param::Module {
                module: id,
                kind: new,
                param: to,
            };
            assert_eq!(l.modulation.list[0].routes[0].to, there);
            assert_eq!(l.curves[0].param, there);
        } else {
            assert!(l.modulation.list.is_empty());
        }
        heard(&t);
    }
    // The same kind again leaves everything where it is.
    let mut t = s.clone();
    let same = s.rack(T, Which::Module(id)).unwrap();
    t.put_rack(
        T,
        &same,
        Put::Instead {
            old: Which::Module(id),
            keep: true,
        },
    )
    .unwrap();
    assert_eq!(t.tracks[0].lane.modulation, s.tracks[0].lane.modulation);
    assert_eq!(
        t.tracks[0].lane.sound.modules,
        s.tracks[0].lane.sound.modules
    );
}
fn somewhere_else() -> Plugin {
    Plugin::received(
        "/path/to/plugins/Warmth.clap".into(),
        "org.example.warmth".into(),
        "Warmth".into(),
        vec![plugins::Param {
            id: 4,
            name: "Heat".into(),
            max: 1.,
            value: 0.75,
            ..Default::default()
        }],
        &[7; 100_000],
        false,
    )
    .unwrap()
}
#[test]
fn a_plug_in_that_is_not_here_waits_and_says_so() {
    let mut s = with(tone(0.2));
    let mut p = somewhere_else();
    p.window = Some((10, 20));
    let l = &mut s.tracks[0].lane;
    l.sound.enabled = true;
    l.sound.insert(None, Module::host(p.clone())).unwrap();
    let rack = s.rack(T, Which::Module(0)).unwrap();
    let kind = kind_of(&rack, Which::Module(0));
    assert_eq!(kind, Kind::Plugin);
    let content = Content::Rack(kind, Box::new(rack));
    let whole = Preset::new(About::named("Hot"), &content).unwrap();
    let need = &whole.head.needs[0];
    assert_eq!((&*need.name, &*need.file), ("Warmth", "Warmth.clap"));
    let there = [PathBuf::from("/elsewhere/Warmth.clap")];
    let why = |a: &[PathBuf], b: &[PathBuf]| missing(&whole.head.needs, a, b);
    assert!(why(&[], &[]).unwrap().contains("not installed"));
    assert!(why(&[], &there).unwrap().contains("not approved"));
    assert_eq!(why(&there, &there), None);
    let mut rack = rack_of(through(&content));
    let back = &rack.plugins()[0];
    assert_eq!((back.path(), back.window), (Path::new("Warmth.clap"), None));
    assert!(rack.trouble().unwrap().contains("not installed"));
    let inner = rack.sound.modules[0].hosted.as_ref().unwrap();
    assert_eq!(inner.state().bytes().unwrap(), &[7; 100_000]);
    assert_eq!(inner.params(), p.params());
    rack.locate(&[], &there);
    assert_eq!(rack.plugins()[0].path(), there[0]);
    // It comes in, but does not run.
    let mut new = with(tone(0.2));
    let done = new.put_rack(T, &rack, Put::After(None)).unwrap();
    assert_eq!(done.held, ["Warmth"]);
    assert!(!new.tracks[0].lane.sound.modules[0].on);
    heard(&new);
}
#[test]
fn presets_say_nothing_about_the_computer_they_are_from() {
    let mut s = everything();
    let l = &mut s.tracks[0].lane;
    l.sound
        .insert(None, Module::host(somewhere_else()))
        .unwrap();
    l.midi.input.port = Some("Desk of someone".into());
    l.midi.output = Some(control::Output {
        port: "Desk of someone".into(),
        ..Default::default()
    });
    let mut m = Modulator::new(modulation::Kind::Midi, Home::Track);
    m.port = "Desk of someone".into();
    l.modulation.add(m).unwrap();
    l.name = "/path/to/someone/Beats.wav".into();
    // Hardware on this computer, and names that say who connected it.
    let (inputs, outputs) = wired(l);
    let c = l.clips[0].clone();
    let mut all = vec![
        Content::Track(Box::new(TrackSound::of(&s, 0).unwrap())),
        Content::Clip(Box::new(ClipSound::of(&s, 0, &c).unwrap())),
        Content::Rack(Kind::Chain, Box::new(s.rack(T, Which::All).unwrap())),
        Content::Rack(Kind::Instrument, Box::new(s.rack(T, Which::Voice).unwrap())),
        Content::Rack(Kind::Drum, Box::new(s.rack(T, Which::Pad(20)).unwrap())),
        Content::Pattern(Pattern::of(&s, 0, &c).unwrap()),
    ];
    let audio = with(tone(0.2));
    let c = audio.tracks[0].lane.clips[0].clone();
    all.push(Content::Clip(Box::new(
        ClipSound::of(&audio, 0, &c).unwrap(),
    )));
    all.push(Content::Rack(
        Kind::Device,
        Box::new(s.rack(T, Which::Module(HARDWARE)).unwrap()),
    ));
    let mut banned = vec!["/path/to".to_string(), "Desk of".into(), "/tmp/".into()];
    // Not even the user's own names, unless they are asked for.
    banned.extend(["Spring".into(), "Voice".into(), "Listen".into()]);
    banned.push(std::env::temp_dir().to_string_lossy().into());
    for v in ["HOME", "USER", "LOGNAME", "HOSTNAME"] {
        banned.extend(std::env::var(v).ok().filter(|x| x.len() > 3));
    }
    for content in &all {
        let mut out = vec![];
        let p = Preset::new(About::named("One"), content).unwrap();
        p.write_to(&mut out).unwrap();
        let text = String::from_utf8_lossy(&out);
        for word in &banned {
            assert!(
                !text.contains(word.as_str()),
                "{:?}: {word}",
                content.kind()
            );
        }
        let (back, _) = p.content().unwrap();
        unplugged(&back);
        // With them the numbers are still nowhere.
        let mut named = content.clone();
        named.name_ports(&inputs, &outputs);
        unplugged(&named);
        let p = Preset::new(About::named("One"), &named).unwrap();
        let mut out = vec![];
        p.write_to(&mut out).unwrap();
        let text = String::from_utf8_lossy(&out);
        for word in &banned[..3] {
            assert!(!text.contains(word.as_str()), "{word}");
        }
    }
}
/// Identity of the hardware effect of `wired`.
const HARDWARE: u16 = 900;
fn place(m: &Module, name: &str) -> usize {
    let at = m.kind.specs().iter().position(|s| s.name == name);
    at.expect("no such setting")
}
fn jack(m: &Module, name: &str) -> Option<Jack> {
    Jack::of_code(m.params[place(m, name)])
}
/// Give a track a hardware effect in a split, a hardware instrument, an input
/// and an output, on a device with named ports.
fn wired(l: &mut Lane) -> (Side, Side) {
    let (mut inputs, mut outputs) = (Side::default(), Side::default());
    inputs.rename(Jack::Pair(4), "Spring return");
    inputs.rename(Jack::Mono(9), "Voice");
    outputs.rename(Jack::Pair(6), "Spring send");
    outputs.rename(Jack::Pair(10), "Listen");
    let mut fx = Module::new(Dev::HardwareFx);
    for (name, value) in [
        ("Send to", Jack::code(Some(Jack::Pair(6)))),
        ("Return", Jack::code(Some(Jack::Pair(4)))),
        ("Delay", 321.),
        ("Send", -7.),
    ] {
        let at = place(&fx, name);
        fx.params[at] = value;
    }
    fx.id = HARDWARE;
    let mut keys = Module::new(Dev::HardwareSynth);
    let at = place(&keys, "Return");
    keys.params[at] = Jack::code(Some(Jack::Mono(9)));
    let at = place(&keys, "Channel");
    keys.params[at] = 5.;
    keys.port = Some("Desk of someone".into());
    keys.id = HARDWARE + 1;
    let mut split = Module::new(Dev::Split);
    split.id = HARDWARE + 2;
    split.chains[0].push(keys);
    l.sound.modules.extend([fx, split]);
    l.sound.enabled = true;
    l.routing.output = Output::Port(Jack::Pair(10));
    l.record.input = takes::Input::Mono(9);
    (inputs, outputs)
}
fn hardware(p: &audio::sound::Patch) -> Vec<&Module> {
    let all = (0..p.len()).filter_map(|i| p.module(i));
    all.filter(|m| matches!(m.kind, Dev::HardwareFx | Dev::HardwareSynth))
        .collect()
}
/// No channel and no port of a device is left.
#[track_caller]
fn unplugged(c: &Content) {
    for m in c.rack().map_or(vec![], |r| hardware(&r.sound)) {
        assert_eq!((jack(m, "Return"), &m.port), (None, &None));
        if m.kind == Dev::HardwareFx {
            assert_eq!(jack(m, "Send to"), None);
        }
    }
    if let Content::Track(t) = c {
        assert_eq!(t.lane.routing.output, Output::Master);
        assert_eq!(t.lane.record.input, takes::Input::default());
    }
}
#[test]
fn ports_are_found_by_the_names_that_the_user_gave_them() {
    let mut s = with(tone(0.2));
    let (inputs, outputs) = wired(&mut s.tracks[0].lane);
    let mut content = Content::Track(Box::new(TrackSound::of(&s, 0).unwrap()));
    content.name_ports(&inputs, &outputs);
    let preset = through(&content);
    let load = |inputs: &Side, outputs: &Side| {
        let mut c = preset.clone();
        c.find_ports(inputs, outputs);
        let Content::Track(t) = c else {
            panic!("no track")
        };
        let mut new = Session::default();
        let end = folders::Place {
            folder: 0,
            index: 0,
        };
        let (at, done) = new.put_track(&t, end).unwrap();
        (new.tracks[at].lane.clone(), done.lost)
    };

    // The same device: all is as it was, and the settings with it.
    let (l, lost) = load(&inputs, &outputs);
    assert_eq!(lost, Vec::<String>::new());
    assert_eq!(l.routing.output, Output::Port(Jack::Pair(10)));
    assert_eq!(l.record.input, takes::Input::Mono(9));
    let all = hardware(&l.sound);
    assert_eq!(jack(all[0], "Send to"), Some(Jack::Pair(6)));
    assert_eq!(jack(all[0], "Return"), Some(Jack::Pair(4)));
    assert_eq!(all[0].params[place(all[0], "Delay")], 321.);
    assert_eq!(all[0].params[place(all[0], "Send")], -7.);
    assert_eq!(jack(all[1], "Return"), Some(Jack::Mono(9)));
    assert_eq!(all[1].params[place(all[1], "Channel")], 5.);
    assert_eq!(all[1].port, None, "a MIDI port has no name of the user's");

    // Another device, where some of the names are on other channels.
    let (mut there, mut out) = (Side::default(), Side::default());
    there.rename(Jack::Mono(0), "voice");
    out.rename(Jack::Pair(2), "SPRING SEND");
    let (l, lost) = load(&there, &out);
    let all = hardware(&l.sound);
    assert_eq!(l.record.input, takes::Input::Mono(0));
    assert_eq!(jack(all[0], "Send to"), Some(Jack::Pair(2)));
    assert_eq!(jack(all[0], "Return"), None);
    assert_eq!(l.routing.output, Output::Master);
    let mut lost = lost;
    lost.sort();
    assert_eq!(lost, ["the input Spring return", "the output Listen"]);

    // One without any names.
    let (l, lost) = load(&Side::default(), &Side::default());
    assert_eq!(lost.len(), 4, "{lost:?}");
    assert_eq!(l.record.input, takes::Input::default());
    let all = hardware(&l.sound);
    assert_eq!(jack(all[1], "Return"), None);
    // The channels of a voltage clock are kept the same way.
    let mut outputs = Side::default();
    outputs.rename(Jack::Pair(6), "Gear");
    outputs.rename(Jack::Mono(9), "Gate");
    let mut clock = Module::new(Dev::VoltClock);
    for (name, n) in [("Clock to", 7), ("Run to", 11), ("Reset to", 9)] {
        let at = place(&clock, name);
        clock.params[at] = Jack::code(Some(Jack::Mono(n)));
    }
    let mut t = with(tone(0.2));
    t.tracks[0].lane.sound.modules = vec![clock];
    t.tracks[0].lane.sound.enabled = true;
    let mut c = Content::Track(Box::new(TrackSound::of(&t, 0).unwrap()));
    c.name_ports(&Side::default(), &outputs);
    let clock = |c: &Content| c.rack().unwrap().sound.modules[0].clone();
    assert!(clock(&c).params[8..11].iter().all(|x| *x == 0.));
    let mut c = through(&c);
    c.find_ports(&Side::default(), &outputs);
    assert_eq!(jack(&clock(&c), "Clock to"), Some(Jack::Mono(7)));
    assert_eq!(jack(&clock(&c), "Run to"), None);
    assert_eq!(jack(&clock(&c), "Reset to"), Some(Jack::Mono(9)));
    // Ports without a name leave no trace, not even a number.
    let mut c = Content::Track(Box::new(TrackSound::of(&s, 0).unwrap()));
    c.name_ports(&Side::default(), &Side::default());
    unplugged(&c);
    assert!(c.rack().unwrap().ports.is_empty());
}
/// A table of volts belongs to the gear that it was measured on. A preset has
/// its name alone, and no input for a voltage that comes in.
#[test]
fn a_calibration_is_found_again_by_its_name() {
    use audio::{modulation, sound::volts::tuning::Tuning};
    let table = Tuning {
        name: "Low one".into(),
        points: vec![[0., 0.123_456], [5., 5.25]],
    };
    let mut s = with(tone(0.2));
    let mut m = Module::new(Dev::VoltSynth);
    m.tuning = Some(table.clone());
    let l = &mut s.tracks[0].lane;
    (l.sound.modules, l.sound.enabled) = (vec![m], true);
    let input = [("Input", Jack::code(Some(Jack::Mono(3))))];
    let home = modulation::Home::Track;
    let gauge = modulation::Modulator::new(modulation::Kind::VoltIn, home).with(&input);
    let id = l.modulation.add(gauge).unwrap();
    let mut c = Content::Track(Box::new(TrackSound::of(&s, 0).unwrap()));
    c.name_ports(&Side::default(), &Side::default());
    let mut c = through(&c);
    let tuning = |c: &Content| c.rack().unwrap().sound.modules[0].tuning.clone().unwrap();
    assert_eq!((&*tuning(&c).name, tuning(&c).points.len()), ("Low one", 0));
    let gauge = c.rack().unwrap().modulation.get(id).unwrap().clone();
    assert_eq!(gauge.param(modulation::volts::INPUT), 0.);
    let other = Tuning {
        name: "Another".into(),
        ..table.clone()
    };
    c.find_tunings(std::slice::from_ref(&other));
    assert!(tuning(&c).points.is_empty());
    c.find_tunings(&[other, table.clone()]);
    assert_eq!(tuning(&c), table);
}
#[test]
fn a_project_with_a_preset_in_it_needs_no_other_file() {
    let bank = samples();
    let mut p = instruments::Patch::new(Inst::Sampler);
    p.zones = vec![zone(0, 20_000)];
    let s = plays(p, bank[..1].to_vec());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("One.tcpreset");
    let content = Content::Rack(Kind::Instrument, Box::new(s.rack(T, Which::Voice).unwrap()));
    let p = Preset::new(About::named("One"), &content).unwrap();
    p.write(&path, false).unwrap();
    assert!(
        p.write(&path, false).is_err(),
        "nothing is overwritten unasked"
    );
    let rack = rack_of(Preset::read(&path).unwrap().content().unwrap().0);
    std::fs::remove_file(&path).unwrap();
    let mut new = silent_like(&s);
    let put = Put::Instead {
        old: Which::Voice,
        keep: true,
    };
    new.put_rack(T, &rack, put).unwrap();
    drop(rack);
    let project = dir.path().join("Song.tcs");
    new.save(&project, false).unwrap();
    same_sound(&s, &Session::open(&project).unwrap(), "project");
}

/// A song that speeds up, slows down and counts another meter on the way.
fn wind(s: &mut Session) {
    let point = |beat: f64, bpm: f64, ramp| tempo::Point {
        at: tempo::parts(beat),
        bpm: bpm.into(),
        ramp,
    };
    let meter = |beat: f64, over, under| tempo::Meter {
        at: tempo::parts(beat),
        over,
        under,
    };
    let points = [
        point(0., 240., true),
        point(3., 120., true),
        point(6., 190., false),
        point(9., 150., false),
    ];
    s.retime(&points, &[meter(0., 4, 4), meter(4., 3, 8)])
        .unwrap();
    s.refit_audio().unwrap();
}
/// A clip from a preset lies as if it had been in the song when its tempo
/// changed: notes keep their beats, audio its speed, and audio that was fitted
/// to beats is fitted again.
#[test]
fn clips_from_presets_follow_the_tempo_where_they_are_used() {
    let fitted = {
        let mut s = with(tone(2.));
        s.elastic(0, 0, elastic::Edit::Fit(6.)).unwrap();
        s
    };
    let notes = {
        let mut s = with(keys());
        let c = &mut s.tracks[0].lane.clips[0];
        c.curves = vec![Curve {
            param: Param::Gain,
            label: "Gain".into(),
            points: vec![
                Point::new(0, 0.2, Shape::Linear),
                Point::new(c.len, 1., Shape::Linear),
            ],
        }];
        s
    };
    for (what, old) in [
        ("notes", notes),
        ("audio", with(tone(0.7))),
        ("fitted", fitted),
    ] {
        // Taken from a song in one tempo, and from one that winds.
        let mut wound = old.clone();
        wind(&mut wound);
        for (of, from) in [("plain", &old), ("wound", &wound)] {
            if (what, of) == ("audio", "wound") {
                // Nothing about it is any different.
                assert_eq!(from.tracks[0].lane.clips[0].len, 33_600);
            }
            let c = &from.tracks[0].lane.clips[0];
            let clip = ClipSound::of(from, 0, c).unwrap();
            let Content::Clip(clip) = through(&Content::Clip(Box::new(clip))) else {
                panic!("no clip")
            };
            for beat in [0., 1., 2.5, 5.] {
                // Before the tempo changed, and into the song as it is after that.
                let mut before = Session {
                    bpm: 240.into(),
                    ..Session::default()
                };
                let mut after = before.clone();
                let at = |s: &Session| tempo::frame(&s.sections(), beat);
                before
                    .put_clip(&clip, Spot::Song(None, at(&before)))
                    .unwrap();
                wind(&mut before);
                wind(&mut after);
                after.put_clip(&clip, Spot::Song(None, at(&after))).unwrap();
                after.conform().unwrap();
                let place = |s: &Session| {
                    let c = &s.tracks[0].lane.clips[0];
                    (c.start, c.len)
                };
                let (a, b) = (place(&before), place(&after));
                let near = a.0 == b.0 && a.1.abs_diff(b.1) <= 1;
                assert!(near, "{what} {of} at {beat}: {a:?} {b:?}");
                let (a, b) = (heard(&before), heard(&after));
                let apart = |(x, y): (&f32, &f32)| (x - y).abs();
                let worst = a.iter().zip(&b).map(apart).fold(0f32, f32::max);
                assert!(worst < 2e-3, "{what} {of} at {beat} differs by {worst}");
            }
            // A slot has the tempo of the notes, or of the place it is made for.
            let mut s = Session::default();
            wind(&mut s);
            let (t, ..) = s.put_clip(&clip, Spot::Song(None, 0)).unwrap();
            s.put_clip(&clip, Spot::Slot(t, 1)).unwrap();
            s.conform().unwrap();
            s.check_whole().unwrap();
        }
    }
}
/// The same for the notes of drum patterns, and for shapes of curves.
#[test]
fn patterns_and_shapes_last_as_many_beats_anywhere() {
    let mut s = plays(instruments::factory(Inst::Drums).remove(0), vec![]);
    let c = s.tracks[0].lane.clips[0].clone();
    let p = Pattern::of(&s, 0, &c).unwrap();
    let long = s.quarters(c.start, c.end());
    wind(&mut s);
    let c = s.tracks[0].lane.clips[0].clone();
    // Taken where the tempo changes, it is the same pattern.
    assert_eq!(p.notes, Pattern::of(&s, 0, &c).unwrap().notes);
    let map = s.sections();
    for beat in [0., 2., 5.] {
        let mut c = s.pattern_clip(&p, 0, "Beat").unwrap();
        c.start = tempo::frame(&map, beat);
        s.tracks[0].lane.clips = vec![c];
        s.conform().unwrap();
        let c = &s.tracks[0].lane.clips[0];
        let now = s.quarters(c.start, c.end());
        assert!(
            (now - long).abs() < 1e-3,
            "{now} beats at {beat}, not {long}"
        );
        heard(&s);
    }
    // Two beats of a ramp are two beats.
    let at = |beat| tempo::frame(&map, beat);
    let points = [
        Point::new(at(1.), 0., Shape::Linear),
        Point::new(at(3.), 1., Shape::Linear),
    ];
    let d = Drawn::of(&points, (at(1.), at(3.)), &map).unwrap();
    assert!((d.beats - 2.).abs() < 1e-4, "{}", d.beats);
}

/// What the lane of a track says besides its devices goes along, and so does
/// what is deactivated.
#[test]
fn deactivated_parts_and_settings_of_the_mix_go_along() {
    use crate::audio::routing::Side;
    let mut s = everything();
    let l = &mut s.tracks[0].lane;
    l.rest.instrument = true;
    l.rest.patch = true;
    l.chain[0].off = true;
    l.sound.modules[0].off = true;
    let mut seq = l.sequence.take().unwrap();
    seq.fx.0[0].off = true;
    l.sequence = Some(seq);
    l.routing.cue = true;
    l.routing.side = Some(Side::B);
    l.comment = "Two bars late on purpose".into();
    let of = |l: &Lane| {
        let fx = &l.sequence.as_ref().unwrap().fx;
        (
            l.rest,
            l.chain[0].off,
            l.sound.modules[0].off,
            fx.0[0].off,
            (l.routing.cue, l.routing.side, l.comment.clone()),
        )
    };
    let place = folders::Place {
        folder: 0,
        index: 0,
    };
    for track in [false, true] {
        s.tracks[0].lane.rest.track = track;
        let t = TrackSound::of(&s, 0).unwrap();
        let content = Content::Track(Box::new(t));
        let mut freight = Freight::default();
        let text = Value::Object(content.tree(&mut freight).unwrap()).to_string();
        for name in [
            "\"cue\":true",
            "\"side\":\"B\"",
            "\"off\":true",
            "on purpose",
        ] {
            assert!(text.contains(name), "{name} is not in it by name");
        }
        let Content::Track(t) = through(&content) else {
            panic!("no track")
        };
        let mut new = Session::default();
        new.put_track(&t, place).unwrap();
        assert_eq!(of(&new.tracks[0].lane), of(&s.tracks[0].lane));
        heard(&new);
    }
    // One device alone, and what is not deactivated says nothing of it.
    s.tracks[0].lane.rest = Default::default();
    let rack = s.rack(T, Which::Insert(0)).unwrap();
    let rack = rack_of(through(&Content::Rack(Kind::Device, Box::new(rack))));
    let mut one = with(keys());
    one.put_rack(T, &rack, Put::After(None)).unwrap();
    assert!(one.tracks[0].lane.chain[0].off);
    let rack = s.rack(T, Which::Insert(1)).unwrap();
    let content = Content::Rack(Kind::Device, Box::new(rack));
    let text = Value::Object(content.tree(&mut Freight::default()).unwrap()).to_string();
    assert!(!text.contains("\"off\""), "{text}");
}

/// Every value of `old` stands in `new`, which may say more.
#[track_caller]
fn stands_in(old: &Value, new: &Value, at: &str) {
    match (old, new) {
        (Value::Object(a), Value::Object(b)) => {
            for (k, v) in a {
                let to = b.get(k).unwrap_or_else(|| panic!("{at}/{k} is gone"));
                stands_in(v, to, &format!("{at}/{k}"));
            }
        }
        (Value::Array(a), Value::Array(b)) => {
            assert_eq!(a.len(), b.len(), "{at}");
            for (i, (a, b)) in a.iter().zip(b).enumerate() {
                stands_in(a, b, &format!("{at}/{i}"));
            }
        }
        _ => assert_eq!(old, new, "{at}"),
    }
}
/// The file was written by the first build that had presets, before devices
/// could be deactivated and before there were a cue and a crossfader.
#[test]
fn a_track_preset_of_the_first_build_with_presets_loads_unchanged() {
    let file = include_bytes!("../../audio/fixtures/track-preset.tcpreset");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Beats with hardware.tcpreset");
    std::fs::write(&path, file).unwrap();
    let about = peek(&path).unwrap();
    assert_eq!(about.about.name, "Beats with hardware");
    let (content, unknown) = Preset::read(&path).unwrap().content().unwrap();
    assert_eq!(unknown, Vec::<String>::new());
    // Written again it says all that it said, and about the same samples.
    let again = dir.path().join("Again.tcpreset");
    let p = Preset::new(About::named("Beats with hardware"), &content).unwrap();
    p.write(&again, false).unwrap();
    stands_in(&lines(&path).1, &lines(&again).1, "");
    let sound = |p: &Path| std::fs::read(p).unwrap()[file.len() - 7748..].to_vec();
    if lines(&path).1 == lines(&again).1 {
        assert_eq!(sound(&path), sound(&again));
    }
    // And it is what this build makes of the same track.
    let mut s = everything_with(tone(0.02).media);
    let (inputs, outputs) = wired(&mut s.tracks[0].lane);
    let mut now = Content::Track(Box::new(TrackSound::of(&s, 0).unwrap()));
    now.name_ports(&inputs, &outputs);
    let load = |c: &Content| {
        let Content::Track(t) = c else {
            panic!("no track");
        };
        let mut new = Session {
            bpm: 240.into(),
            ..Session::default()
        };
        new.routing.add("Hall").unwrap();
        let end = folders::Place {
            folder: 0,
            index: 0,
        };
        let (at, done) = new.put_track(t, end).unwrap();
        assert_eq!(done.lost, Vec::<String>::new());
        let mut seq = new.tracks[at].sequence().unwrap();
        seq.notes = s.tracks[0].sequence().unwrap().notes;
        new.resequence(at, seq, Default::default(), 0).unwrap();
        new.tracks[at].lane.clips = s.tracks[0].lane.clips.clone();
        new
    };
    let (old, now) = (load(&content), load(&now));
    let l = &old.tracks[0].lane;
    assert!(!l.routing.cue && l.routing.side.is_none() && l.comment.is_empty());
    assert!(l.sound.modules.iter().all(|m| !m.off));
    assert_eq!(hardware(&l.sound).len(), 2);
    same_settings(&old, &now, "old file");
    same_sound(&old, &now, "old file");
}
/// The modules of a patch follow the rule of the devices.
#[test]
fn a_patch_keeps_the_names_of_its_ports_and_no_channels() {
    use audio::{
        modular::{Kind as Unit, Node, Patch},
        sound::volts::tuning::Tuning,
    };
    let (mut inputs, mut outputs) = (Side::default(), Side::default());
    inputs.rename(Jack::Mono(2), "From the case");
    outputs.rename(Jack::Mono(5), "To the case");
    let table = Tuning {
        name: "Low one".into(),
        points: vec![[0., 0.1], [5., 5.25]],
    };
    let mut p = Patch {
        enabled: true,
        ..Default::default()
    };
    let at = [
        (Unit::VoltsIn, Jack::Mono(2)),
        (Unit::PitchVoltsOut, Jack::Mono(5)),
        (Unit::VoltsOut, Jack::Mono(7)),
    ];
    for (kind, jack) in at {
        let mut n = Node::new(kind);
        n.params[0] = Jack::code(Some(jack));
        p.add(n).unwrap();
    }
    p.nodes[1].tuning = Some(table.clone());
    let mut s = with(tone(0.2));
    s.tracks[0].lane.modular = p.clone();
    let mut c = Content::Track(Box::new(TrackSound::of(&s, 0).unwrap()));
    c.name_ports(&inputs, &outputs);
    let kept = through(&c);
    let patch = |c: &Content| c.rack().unwrap().modular.clone();
    let codes = |c: &Content| -> Vec<f32> { patch(c).nodes.iter().map(|n| n.params[0]).collect() };
    assert_eq!(codes(&kept), [0.; 3]);
    let kept_table = patch(&kept).nodes[1].tuning.clone().unwrap();
    assert_eq!((&*kept_table.name, kept_table.points.len()), ("Low one", 0));
    // Where those names are, so are the ports. The one without a name is open.
    let (mut here, mut there) = (Side::default(), Side::default());
    here.rename(Jack::Mono(0), "From the case");
    there.rename(Jack::Mono(3), "To the case");
    let mut found = kept.clone();
    found.find_ports(&here, &there);
    found.find_tunings(std::slice::from_ref(&table));
    assert_eq!(codes(&found), [1., 4., 0.]);
    assert_eq!(patch(&found).nodes[1].tuning, Some(table));
    let mut lost = kept;
    lost.find_ports(&Side::default(), &Side::default());
    assert_eq!(codes(&lost), [0.; 3]);
}
