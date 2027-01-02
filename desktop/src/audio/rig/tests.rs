// SPDX-License-Identifier: GPL-3.0-or-later
//! Several instruments on one track.
use super::*;
use crate::audio::{
    automation::{Curve, Point, Shape},
    device_tests::allocations,
    performance::Command,
    plugins::{studio_tests::studio, tests::setup},
    pool::Pool,
    sound::{nest::Spot, Module},
    tests::render,
};
use session::{
    notefx::nest::{Mode, MODES},
    rig::Cell as Layer,
    Lane, Voice,
};

#[path = "tests/across.rs"]
mod across;
#[path = "tests/asleep.rs"]
mod asleep;
#[path = "tests/beside.rs"]
mod beside;
#[path = "tests/many.rs"]
pub(crate) mod many;
#[path = "tests/meters.rs"]
mod meters;
#[path = "tests/moves.rs"]
mod moves;
#[path = "tests/sends.rs"]
mod sends;
#[path = "tests/stacks.rs"]
mod stacks;
#[path = "tests/twins.rs"]
mod twins;

const STEP: u32 = session::BAR / 16;

fn note(step: u32, key: u8, velocity: u8) -> session::Note {
    session::Note {
        tick: step * STEP,
        key,
        len: STEP / 2,
        velocity,
        expression: Default::default(),
        ops: Default::default(),
    }
}
/// A track with these keys, one after another.
fn keys(list: &[(u8, u8)], voice: Voice) -> Result<session::Track> {
    let mut q = session::Sequence::new(120, 1 + list.len() as u32 / 16);
    let all = list.iter().enumerate();
    q.notes = all.map(|(i, (k, v))| note(i as u32, *k, *v)).collect();
    let mut t = session::sequence_track("Keys".into(), q, voice, 0, &[])?;
    t.lane.volume = 1.;
    Ok(t)
}
fn layer(name: &str, voice: Voice) -> Lane {
    Lane {
        voice,
        ..Lane::cell(name.into())
    }
}
fn with(mut t: session::Track, kind: Kind, lanes: Vec<Lane>) -> session::Track {
    let mut rig = Rig::new(kind);
    rig.cells.clear();
    lanes.into_iter().for_each(|l| {
        rig.add(l);
    });
    assert!(rig.valid());
    t.lane.rig = Some(Box::new(rig));
    t
}
fn of(tracks: Vec<session::Track>) -> Session {
    Session {
        tracks,
        master: 1.,
        ..Session::default()
    }
}
fn rig(s: &mut Session) -> &mut Rig {
    s.tracks[0].lane.rig.as_deref_mut().unwrap()
}
/// Have the mix play the notes, as it does in a container.
fn live(t: &mut session::Track) {
    let mut gate = notefx::Device::new(notefx::Kind::Gate);
    gate.put(select::ALL as u16, 1);
    gate.chains = vec![notefx::Chain(vec![notefx::Device::layer(vec![])])];
    t.lane.sequence.as_mut().unwrap().fx.0.push(gate);
}
fn mix(s: &Session, frames: usize) -> Result<Vec<f32>> {
    let mut g = Graph::new(s, 0, false)?;
    run(&mut g, frames)
}
fn run(g: &mut Graph, frames: usize) -> Result<Vec<f32>> {
    let (mut all, mut out) = (vec![], [[0.; 2]; BLOCK]);
    while all.len() < frames * 2 {
        let n = g.block(&mut out)?;
        all.extend_from_slice(out[..n].as_flattened());
        if n < BLOCK {
            break;
        }
    }
    Ok(all)
}
fn close(a: &[f32], b: &[f32], room: f32) {
    assert_eq!(a.len(), b.len());
    let far = a.iter().zip(b).position(|(x, y)| (x - y).abs() > room);
    assert_eq!(far.map(|i| (i, a[i], b[i])), None);
}
fn loud(x: &[f32]) -> f32 {
    x.iter().fold(0., |a, x| x.abs().max(a))
}
const SOME: &[(u8, u8)] = &[
    (48, 100),
    (55, 90),
    (60, 127),
    (64, 30),
    (36, 70),
    (72, 110),
];

#[test]
fn two_layers_are_the_sum_of_two_tracks() -> Result<()> {
    let shape = |l: &mut Lane, volume: f64, pan: f64, cutoff: f32| -> Result<()> {
        (l.volume, l.pan) = (volume, pan);
        let mut m = Module::new(sound::Kind::Lowpass);
        m.params[1] = cutoff;
        l.sound.enabled = true;
        l.sound.insert(None, m)?;
        Ok(())
    };
    let voices = [Voice::Saw, Voice::Sine];
    let way = [(0.8, -0.6, 900.), (1.2, 0.3, 3_000.)];
    let (mut lanes, mut tracks) = (vec![], vec![]);
    for (voice, (volume, pan, cutoff)) in voices.into_iter().zip(way) {
        let mut l = layer("A", voice);
        shape(&mut l, volume, pan, cutoff)?;
        // An instrument with samples of time, and the plain synthesizer.
        if voice == Voice::Sine {
            let kind = instruments::Kind::ALL[1];
            let patch = instruments::factory(kind).swap_remove(0);
            l.sequence.as_mut().unwrap().play_with(patch);
        }
        let mut t = keys(SOME, voice)?;
        if let Some(patch) = l.sequence.as_ref().unwrap().patch.clone() {
            t.lane.sequence.as_mut().unwrap().play_with(*patch);
        }
        shape(&mut t.lane, volume, pan, cutoff)?;
        live(&mut t);
        lanes.push(l);
        tracks.push(t);
    }
    let one = of(vec![with(keys(SOME, Voice::Sine)?, Kind::Layers, lanes)]);
    let two = of(tracks);
    let (a, b) = (mix(&one, 90_000)?, mix(&two, 90_000)?);
    assert!(loud(&a) > 0.05);
    close(&a, &b, 2e-6);
    // Mute and solo are for layers what they are for tracks.
    for (mute, solo) in [
        ((true, false), (false, false)),
        ((false, false), (false, true)),
    ] {
        let (mut one, mut two) = (one.clone(), two.clone());
        let cells = &mut rig(&mut one).cells;
        (cells[0].lane.mute, cells[1].lane.mute) = mute;
        (cells[0].lane.solo, cells[1].lane.solo) = solo;
        (two.tracks[0].lane.mute, two.tracks[1].lane.mute) = mute;
        (two.tracks[0].lane.solo, two.tracks[1].lane.solo) = solo;
        close(&mix(&one, 40_000)?, &mix(&two, 40_000)?, 2e-6);
    }
    Ok(())
}

/// Which layers are heard at each of the notes, by their place.
fn chosen(s: &Session, notes: usize) -> Result<Vec<Vec<usize>>> {
    let mut g = Graph::new(s, 0, false)?;
    let mut out = [[0.; 2]; BLOCK];
    let step = RATE as usize * 60 / 120 / 4;
    let mut all = vec![vec![]; notes];
    while g.now < (notes * step) as u64 {
        let at = g.now as usize;
        g.block(&mut out)?;
        // The last note has come to its end by then.
        let (note, into) = (at / step, at % step);
        if into < step / 4 || into > step / 2 {
            continue;
        }
        let cells = &g.sources[0].rig.as_ref().unwrap().cells;
        for (i, c) in cells.iter().enumerate() {
            if c.peak > 2e-3 && !all[note].contains(&i) {
                all[note].push(i);
            }
        }
    }
    Ok(all)
}
fn selector(list: &[(u8, u8)], mode: Mode, layers: usize) -> Result<Session> {
    let at = [
        Mode::Hand,
        Mode::Turn,
        Mode::Random,
        Mode::Keys,
        Mode::Velocity,
        Mode::Switch,
        Mode::Controller,
    ];
    assert_eq!(at.len(), MODES.len());
    let lanes = (0..layers).map(|_| layer("", Voice::Square)).collect();
    let mut s = of(vec![with(keys(list, Voice::Sine)?, Kind::Selector, lanes)]);
    let at = at.iter().position(|m| *m == mode).unwrap();
    rig(&mut s).params[1] = at as f32;
    Ok(s)
}
#[test]
fn a_selector_gives_each_note_to_the_right_layer() -> Result<()> {
    let list = [(60, 20), (40, 120), (90, 60), (60, 100), (24, 90), (70, 50)];
    let n = list.len();
    let one = |all: &[usize]| all.iter().map(|i| vec![*i]).collect::<Vec<_>>();
    let mut s = selector(&list, Mode::Hand, 3)?;
    rig(&mut s).params[2] = 2.;
    assert_eq!(chosen(&s, n)?, one(&[1; 6]));
    let s = selector(&list, Mode::Turn, 3)?;
    assert_eq!(chosen(&s, n)?, one(&[0, 1, 2, 0, 1, 2]));
    let mut s = selector(&list, Mode::Keys, 3)?;
    let cells = &mut rig(&mut s).cells;
    cells[0].bounds = [0, 50, 1, 127];
    cells[1].bounds = [51, 80, 1, 127];
    cells[2].bounds = [81, 127, 1, 127];
    assert_eq!(chosen(&s, n)?, one(&[1, 0, 2, 1, 0, 1]));
    let mut s = selector(&list, Mode::Velocity, 2)?;
    let cells = &mut rig(&mut s).cells;
    cells[0].bounds = [0, 127, 1, 64];
    cells[1].bounds = [0, 127, 65, 127];
    assert_eq!(chosen(&s, n)?, one(&[0, 1, 0, 1, 1, 0]));
    // A key that switches is not heard itself.
    let list = [(60, 90), (25, 90), (60, 90), (61, 90), (24, 90), (60, 90)];
    let s = selector(&list, Mode::Switch, 2)?;
    let want = vec![vec![0], vec![], vec![1], vec![1], vec![], vec![0]];
    assert_eq!(chosen(&s, n)?, want);
    // Chance is the same each time, and another with another seed.
    let list = [(60, 90); 32];
    let mut s = selector(&list, Mode::Random, 4)?;
    let first = chosen(&s, 32)?;
    assert!(first.iter().all(|l| l.len() == 1));
    assert!((0..4).all(|i| first.contains(&vec![i])));
    assert_eq!(first, chosen(&s, 32)?);
    rig(&mut s).params[4] = 5.;
    assert_ne!(first, chosen(&s, 32)?);
    Ok(())
}
/// A chain knows which notes the others hold, so all of them agree on who is
/// free, on any number of threads and in an export.
#[test]
fn a_selector_of_instruments_gives_notes_to_free_ones() -> Result<()> {
    let list = [(60, 90); 6];
    let one = |all: &[usize]| all.iter().map(|i| vec![*i]).collect::<Vec<_>>();
    let mut s = selector(&list, Mode::Turn, 3)?;
    let first = s.tracks[0].lane.clone();
    // Files of an earlier build have no such settings, and none is written.
    let text = serde_json::to_string(&first.rig)?;
    assert_eq!(rig(&mut s).params.len(), 9);
    let old: serde_json::Value = serde_json::from_str(&text)?;
    assert_eq!(old["params"].as_array().map(Vec::len), Some(7));
    assert_eq!(serde_json::from_str::<Option<Box<Rig>>>(&text)?, first.rig);
    rig(&mut s).params[7] = 1.;
    let text = serde_json::to_string(&s.tracks[0].lane.rig)?;
    let new: serde_json::Value = serde_json::from_str(&text)?;
    assert_eq!(new["params"].as_array().map(Vec::len), Some(8));
    let back: Option<Box<Rig>> = serde_json::from_str(&text)?;
    assert_eq!(back, s.tracks[0].lane.rig);
    // None of these overlap, so the first is free each time.
    assert_eq!(chosen(&s, 6)?, one(&[0; 6]));
    rig(&mut s).params[7] = 2.;
    assert_eq!(chosen(&s, 6)?, one(&[0, 1, 2, 0, 1, 2]));
    // Notes that hang over into the next two, which are never cut.
    let q = s.tracks[0].lane.sequence.as_mut().context("no notes")?;
    let gap = q.notes[1].tick - q.notes[0].tick;
    for (i, n) in q.notes.iter_mut().enumerate() {
        n.key = 60 + i as u8;
        n.len = gap * 2 + gap / 2;
    }
    rig(&mut s).params[7] = 1.;
    rig(&mut s).params[3] = 1.;
    let held = mix(&s, 60_000)?;
    let mut far = s.clone();
    rig(&mut far).params[7] = 2.;
    // With three layers and three notes at once both ways are the same here.
    assert_eq!(held, mix(&far, 60_000)?);
    // Two notes to a layer: the second one stays with the first, unless the
    // layers take turns.
    rig(&mut far).params[8] = 2.;
    assert_eq!(held, mix(&far, 60_000)?);
    let mut near = s.clone();
    rig(&mut near).params[8] = 2.;
    assert!(held != mix(&near, 60_000)?);
    assert!(crate::audio::graph_tests::assert_same(&s, 5, 20_000, 1)?);
    assert!(crate::audio::graph_tests::assert_same(&far, 5, 20_000, 1)?);
    let mut g = Graph::new(&far, 0, false)?;
    let mut buf = [[0.; 2]; BLOCK];
    for round in 0..150 {
        let count = allocations(|| {
            g.block(&mut buf).unwrap();
        });
        assert!(count == 0 || round < 3, "{count} in block {round}");
    }
    Ok(())
}
#[test]
fn a_curve_moves_the_choice_and_the_edges_of_a_layer() -> Result<()> {
    let mut s = selector(&[(60, 90); 8], Mode::Hand, 2)?;
    let half = RATE as u64 / 2;
    let owner = Owner::Track(0);
    let param = Param::Rig(2);
    let info = automation::info(&s, owner, &param).unwrap();
    let to = |v: f32| (v - 1.) / (LAYERS as f32 - 1.);
    assert!(info.label().contains("Layer"));
    s.tracks[0].lane.curves = vec![Curve {
        param,
        label: String::new(),
        points: vec![
            Point::new(0, to(1.), Shape::Hold),
            Point::new(half - 50, to(2.), Shape::Hold),
        ],
    }];
    let one = |all: &[usize]| all.iter().map(|i| vec![*i]).collect::<Vec<_>>();
    assert_eq!(chosen(&s, 8)?, one(&[0, 0, 0, 0, 1, 1, 1, 1]));
    // The second layer stops listening to this key halfway.
    let id = rig(&mut s).cells[1].id;
    rig(&mut s).kind = Kind::Layers;
    rig(&mut s).params.truncate(1);
    s.tracks[0].lane.curves = vec![Curve {
        param: Param::Edge { cell: id, edge: 1 },
        label: String::new(),
        points: vec![
            Point::new(0, 1., Shape::Hold),
            Point::new(half - 50, 0.2, Shape::Hold),
        ],
    }];
    let mut want = vec![vec![0, 1]; 4];
    want.extend(vec![vec![0]; 4]);
    assert_eq!(chosen(&s, 8)?, want);
    Ok(())
}

/// A device in a chain of a layer is late, by itself or as a plug-in, and the
/// other layer waits for it.
#[test]
fn layers_are_in_step_whatever_is_in_them() -> Result<()> {
    let _dir = setup();
    let lanes = |s: Option<Module>| -> Result<Vec<Lane>> {
        let (mut a, b) = (layer("A", Voice::Saw), layer("B", Voice::Saw));
        if let Some(m) = s {
            a.sound.enabled = true;
            a.sound.insert(None, m)?;
        }
        Ok(vec![a, b])
    };
    let song = |s| {
        Ok::<_, anyhow::Error>(of(vec![with(
            keys(SOME, Voice::Sine)?,
            Kind::Layers,
            lanes(s)?,
        )]))
    };
    let plain = mix(&song(None)?, 60_000)?;
    assert!(loud(&plain) > 0.05);
    let mut late = Module::new(sound::Kind::PitchPlus);
    let at = late.kind.specs().iter().position(|s| s.name == "Pitch");
    late.params[at.unwrap()] = 0.;
    let latency = |m: &Module| {
        let mut p = sound::Patch {
            enabled: true,
            ..Default::default()
        };
        p.insert(None, m.clone()).unwrap();
        p.latency()
    };
    assert_eq!(latency(&late), 2_048);
    close(&plain, &mix(&song(Some(late.clone()))?, 60_000)?, 2e-5);
    let hosted = Module::host(studio("late"));
    // A plug-in runs in whole ticks of the rack.
    assert_eq!(latency(&hosted), 112);
    close(&plain, &mix(&song(Some(hosted.clone()))?, 60_000)?, 1e-6);
    // Two levels down, with something late on the way.
    let mut s = song(Some(hosted))?;
    let inner = s.tracks[0].lane.rig.take();
    let mut group = layer("Group", Voice::Sine);
    group.rig = inner;
    group.sound.enabled = true;
    group.sound.insert(None, late)?;
    let lanes = vec![group, layer("C", Voice::Square)];
    let s = of(vec![with(s.tracks.remove(0), Kind::Layers, lanes)]);
    let mut p = song(None)?;
    let mut group = layer("Group", Voice::Sine);
    group.rig = p.tracks[0].lane.rig.take();
    let lanes = vec![group, layer("C", Voice::Square)];
    let p = of(vec![with(p.tracks.remove(0), Kind::Layers, lanes)]);
    close(&mix(&p, 60_000)?, &mix(&s, 60_000)?, 4e-5);
    Ok(())
}

/// The middle of a pad gives each corner a quarter, a corner itself alone.
#[test]
fn a_point_mixes_four_corners() -> Result<()> {
    let voices = [Voice::Saw, Voice::Sine, Voice::Square, Voice::Triangle];
    let lanes = || voices.map(|v| layer("", v)).to_vec();
    let mut s = of(vec![with(keys(SOME, Voice::Sine)?, Kind::Corners, lanes())]);
    let alone: Vec<_> = voices
        .into_iter()
        .map(|v| {
            let mut t = keys(SOME, v)?;
            live(&mut t);
            mix(&of(vec![t]), 40_000)
        })
        .collect::<Result<_>>()?;
    let at = |s: &mut Session, x: f32, y: f32| {
        rig(s).params[1..3].copy_from_slice(&[x, y]);
        mix(s, 40_000)
    };
    let corners = [(0., 0.), (1., 0.), (0., 1.), (1., 1.)];
    for (want, (x, y)) in alone.iter().zip(corners) {
        close(want, &at(&mut s, x, y)?, 1e-6);
    }
    let sum: Vec<f32> = (0..alone[0].len())
        .map(|i| alone.iter().map(|a| a[i] * 0.25).sum())
        .collect();
    close(&sum, &at(&mut s, 0.5, 0.5)?, 1e-6);
    Ok(())
}

/// A sound device with others in every chain that it has.
pub(crate) fn stuffed(d: &mut dyn FnMut(usize) -> usize, kind: sound::Kind, deep: usize) -> Module {
    let mut m = Module::new(kind);
    let holds: Vec<_> = sound::Kind::ALL
        .into_iter()
        .filter(|k| k.splits() && *k != sound::Kind::Layer && *k != sound::Kind::Split)
        .collect();
    let one = |d: &mut dyn FnMut(usize) -> usize| match d(2) {
        0 if deep < 2 => {
            let kind = holds[d(holds.len())];
            stuffed(d, kind, deep + 1)
        }
        _ => {
            let kinds = [sound::Kind::Gain, sound::Kind::Lowpass, sound::Kind::Echo];
            let mut m = Module::new(kinds[d(3)]);
            m.params[0] = m.kind.specs()[0].value(0.2 + d(5) as f32 / 10.);
            m
        }
    };
    if kind.layered() {
        let layers = (0..1 + d(3)).map(|_| {
            let mut l = Module::layer(vec![one(d)]);
            l.on = d(6) > 0;
            l
        });
        m.chains = vec![layers.collect()];
        if kind == sound::Kind::Selector {
            m.params[1] = m.kind.specs()[1].value(d(4) as f32 / 3.);
        }
    } else if m.contains() {
        let count = m
            .kind
            .parts()
            .len()
            .max(m.kind.slots().len())
            .max(m.chains.len())
            .max(1);
        // The loop of a reverb came later and has dice of its own, so that the
        // rest of each song stays as it was.
        let later = usize::from(sound::rounds::roams(kind));
        m.chains = (later..count).map(|_| vec![one(d)]).collect();
        if later > 0 {
            let mut own = crate::audio::graph_tests::throws(24_000 + deep as u64);
            m.chains.push(vec![one(&mut own)]);
        }
    }
    m
}
/// The same for note effects.
pub(crate) fn noted(d: &mut dyn FnMut(usize) -> usize) -> notefx::Device {
    use notefx::Kind as Note;
    let kinds = [Note::Chord, Note::Echo, Note::Transpose, Note::Arpeggiator];
    let kind = [Note::Group, Note::Layers, Note::Selector][d(3)];
    let mut out = notefx::Device::new(kind);
    let some = |d: &mut dyn FnMut(usize) -> usize| -> Vec<_> {
        (0..1 + d(2))
            .map(|_| notefx::Device::new(kinds[d(4)]))
            .collect()
    };
    let inside: Vec<_> = match kind.layered() {
        true => (0..1 + d(3))
            .map(|_| notefx::Device::layer(some(d)))
            .collect(),
        false => some(d),
    };
    if kind == Note::Selector {
        out.put(0, d(MODES.len()) as i16);
    }
    *out.inside_mut().unwrap() = inside;
    out
}
fn fill(d: &mut dyn FnMut(usize) -> usize, deep: usize, plugins: bool) -> Result<Lane> {
    let voices = [Voice::Saw, Voice::Sine, Voice::Square, Voice::Triangle];
    let mut l = layer(&format!("Level {deep}"), voices[d(4)]);
    (l.volume, l.pan) = (0.3 + d(10) as f64 / 10., d(20) as f64 / 10. - 1.);
    (l.mute, l.solo) = (d(12) == 0, d(12) == 0);
    if d(2) == 0 {
        let all: Vec<_> = instruments::Kind::ALL
            .into_iter()
            .filter(|k| *k != instruments::Kind::Sampler)
            .collect();
        let patch = instruments::factory(all[d(all.len())]).swap_remove(0);
        l.sequence.as_mut().unwrap().play_with(patch);
    }
    if d(3) == 0 {
        let kinds = [
            notefx::Kind::Chord,
            notefx::Kind::Echo,
            notefx::Kind::Arpeggiator,
        ];
        let q = l.sequence.as_mut().unwrap();
        q.fx.0.push(notefx::Device::new(kinds[d(3)]));
        q.fx.0.push(noted(d));
    }
    l.sound.enabled = true;
    for _ in 0..d(3) {
        let all = crate::audio::graph_tests::drawn();
        let kind = all[d(all.len())];
        if kind != sound::Kind::Layer {
            let spot = Spot { home: None, at: 0 };
            l.sound.put(spot, vec![stuffed(d, kind, 0)])?;
        }
    }
    if plugins && d(3) == 0 {
        l.sound.insert(None, Module::host(studio("late")))?;
    }
    if deep < 3 && d(3) > 0 {
        let mut rig = Rig::new(Kind::ALL[d(Kind::ALL.len())]);
        let count = match rig.kind {
            Kind::Chain => 1,
            Kind::Corners => 4,
            _ => 1 + d(3),
        };
        rig.cells.clear();
        for _ in 0..count {
            rig.add(fill(d, deep + 1, plugins)?);
        }
        match rig.kind {
            Kind::Selector => rig.params[1] = d(MODES.len()) as f32,
            Kind::Replacer => (rig.params[1], rig.params[2]) = (0.6, -40.),
            Kind::Pads => {
                let patch = instruments::factory(instruments::Kind::Drums).swap_remove(0);
                l.sequence.as_mut().unwrap().play_with(patch);
                for (i, c) in rig.cells.iter_mut().enumerate() {
                    c.pad = Some((i * 7 + d(7)) as u8);
                }
            }
            _ => {}
        }
        l.rig = Some(Box::new(rig));
    }
    Ok(l)
}
/// A track with a container, of this kind if it matters.
pub(crate) fn nest(
    d: &mut dyn FnMut(usize) -> usize,
    plugins: bool,
    kind: Option<Kind>,
) -> Result<session::Track> {
    let list: Vec<_> = (0..16)
        .map(|_| (30 + d(60) as u8, 20 + d(100) as u8))
        .collect();
    let mut lane = fill(d, 0, plugins)?;
    while lane
        .rig
        .as_ref()
        .is_none_or(|r| kind.is_some_and(|k| r.kind != k))
    {
        lane = fill(d, 0, plugins)?;
    }
    let mut t = with(keys(&list, Voice::Saw)?, Kind::Layers, vec![]);
    t.lane.rig = lane.rig;
    if let Some(patch) = lane.sequence.and_then(|q| q.patch) {
        t.lane.sequence.as_mut().unwrap().play_with(*patch);
    }
    t.lane.sound = lane.sound;
    Ok(t)
}

/// Every kind of container, inside each other, with devices, note effects,
/// modulators and curves, some of which reach in from the track.
fn nested(seed: u64, plugins: bool) -> Result<Session> {
    let mut d = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut of_ = move |n: usize| {
        d ^= d << 13;
        d ^= d >> 7;
        d ^= d << 17;
        (d >> 16) as usize % n
    };
    let mut s = of(vec![]);
    for _ in 0..2 + of_(3) {
        s.tracks.push(nest(&mut of_, plugins, None)?);
    }
    s.settle_plugins();
    for i in 0..s.tracks.len() {
        let owner = Owner::Track(i);
        let all = automation::list(&s, owner);
        ensure!(
            all.iter().any(|p| matches!(p, Param::Within { .. })),
            "none"
        );
        for _ in 0..6 {
            let param = all[of_(all.len())].clone();
            automation::settle(&mut s, owner, &param);
            let curves = &mut s.tracks[i].lane.curves;
            if curves.iter().any(|c| c.param == param) {
                continue;
            }
            let points = (0..5).map(|k| {
                let shape = [Shape::Hold, Shape::Linear, Shape::Curve(0.4)][of_(3)];
                Point::new(k * 7_001, of_(1_000) as f32 / 1_000., shape)
            });
            curves.push(Curve {
                param,
                label: String::new(),
                points: points.collect(),
            });
        }
        // A cycle on the track that reaches into the chains.
        let m = modulation::Modulator::new(modulation::Kind::Lfo, Home::Track);
        let id = modulation::all_mut(&mut s, owner).unwrap().add(m)?;
        for _ in 0..4 {
            let to = &all[of_(all.len())];
            let _ = modulation::assign(&mut s, owner, id, 0, to, 0.3);
        }
        ensure!(s.tracks[i].lane.rig.as_ref().unwrap().valid(), "invalid");
    }
    Ok(s)
}
/// The same on any number of threads and in an export.
fn alike(seeds: std::ops::Range<u64>) -> Result<()> {
    let _dir = setup();
    let mut heard = 0;
    for seed in seeds {
        let s = nested(seed, seed % 2 == 0)?;
        let by = |threads: usize| -> Result<Vec<u32>> {
            let mut g = Graph::new(&s, 0, false)?;
            g.pool = Pool::offline(threads);
            Ok(run(&mut g, 45_000)?.iter().map(|x| x.to_bits()).collect())
        };
        let one = by(1)?;
        heard += usize::from(one.iter().any(|x| f32::from_bits(*x).abs() > 1e-4));
        for threads in [2, 3, 4, 8] {
            assert!(one == by(threads)?, "seed {seed}, {threads} threads");
        }
        let file = render(&s)?;
        let n = file.len().min(one.len());
        assert!(n > 40_000);
        let far = (0..n).find(|&i| f32::to_bits(file[i]) != one[i]);
        assert_eq!(far, None, "seed {seed} in an export");
    }
    assert!(heard > 0, "{heard}");
    Ok(())
}
// In parts, which run side by side.
#[test]
fn nested_containers_are_the_same_on_any_number_of_threads() -> Result<()> {
    alike(0..3)
}
#[test]
fn nested_containers_are_the_same_on_any_number_of_threads_again() -> Result<()> {
    alike(3..6)
}
#[test]
fn nested_containers_are_the_same_on_any_number_of_threads_once_more() -> Result<()> {
    alike(6..9)
}
#[test]
fn nested_containers_are_the_same_on_any_number_of_threads_and_at_last() -> Result<()> {
    alike(9..12)
}

/// Another graph takes over in the middle, with a layer more, and the ones that
/// were there go on.
#[test]
fn a_layer_is_added_while_the_others_play() -> Result<()> {
    let lanes = |n: usize| (0..n).map(|_| layer("", Voice::Saw)).collect::<Vec<_>>();
    let song = |n: usize| {
        Ok::<_, anyhow::Error>(of(vec![with(
            keys(SOME, Voice::Sine)?,
            Kind::Layers,
            lanes(n),
        )]))
    };
    let mut g = Graph::new(&song(1)?, 0, false)?;
    let mut all = run(&mut g, 7_680)?;
    for (n, until) in [(1, 20_480), (2, 40_960)] {
        let mut new = Graph::new(&song(n)?, 0, false)?;
        let frame = g.cursor.position();
        new.adopt(&mut g);
        new.cursor
            .seek(frame)
            .map_err(|_| anyhow::anyhow!("seek"))?;
        new.inherit(&g);
        g = new;
        let more = until - all.len() / 2;
        all.extend(run(&mut g, more)?);
    }
    let one = mix(&song(1)?, 40_960)?;
    close(&one[..20_480 * 2], &all[..20_480 * 2], 1e-6);
    let two = mix(&song(2)?, 40_960)?;
    // The new one comes in with the next note.
    let from = 24_000 * 2;
    close(&two[from..], &all[from..], 1e-6);
    Ok(())
}
#[test]
fn nothing_is_allocated_while_layers_switch() -> Result<()> {
    for mode in [
        Mode::Turn,
        Mode::Random,
        Mode::Switch,
        Mode::Velocity,
        Mode::Hand,
    ] {
        let list: Vec<_> = (0..16).map(|i| (24 + i * 4, 20 + i * 7)).collect();
        let mut s = selector(&list, mode, 3)?;
        rig(&mut s).params[3] = 1.;
        for c in &mut rig(&mut s).cells {
            c.lane.sound.enabled = true;
            c.lane.sound.insert(None, Module::new(sound::Kind::Echo))?;
        }
        let m = modulation::Modulator::new(modulation::Kind::Lfo, Home::Rig);
        let owner = Owner::Track(0);
        let id = modulation::all_mut(&mut s, owner).unwrap().add(m)?;
        for p in [
            Param::Rig(0),
            Param::Rig(2),
            Param::Gain.under(session::rig::Way::new(&[1])),
        ] {
            modulation::assign(&mut s, owner, id, 0, &p, 0.2)?;
        }
        let mut g = Graph::new(&s, 0, true)?;
        let (tx, _rx) = mpsc::channel();
        let mut out = [[0.; 2]; BLOCK];
        g.block(&mut out)?;
        // Where the clip starts over, the thread that mixes ahead makes the next
        // pass over the notes, as it does on any track.
        let passes = |g: &Graph| {
            let cells = &g.sources[0].rig.as_ref().unwrap().cells;
            let own = g.sources[0].notes.as_ref().and_then(|n| n.passes());
            let of = |c: &super::Cell| c.source.notes.as_ref().and_then(|n| n.passes());
            (own, cells.iter().map(of).collect::<Vec<_>>())
        };
        let mut quiet = 0;
        for i in 0..800u32 {
            let before = passes(&g);
            let taken = allocations(|| {
                let x = (i % 50) as f32 / 50.;
                g.tweak(owner, &Param::Rig(2), x / 10.);
                g.tweak(owner, &Param::Rig(0), 0.5 + x / 4.);
                if i % 90 == 0 {
                    g.command(Command::Return(None), &tx);
                }
                g.block(&mut out).unwrap();
            });
            if before == passes(&g) {
                assert_eq!(taken, 0, "{mode:?} block {i}");
                quiet += 1;
            }
        }
        assert!(quiet > 700, "{quiet}");
    }
    Ok(())
}
/// Cells keep their address when others come, go or change places.
/// A clip can move what is in a chain, its level too: that is ahead of all that
/// a track's own strip does.
#[test]
fn curves_of_a_clip_reach_into_a_container() -> Result<()> {
    let s = selector(SOME, Mode::Hand, 2)?;
    let cell = s.tracks[0].lane.rig.as_ref().unwrap().cells[0].id;
    for param in [Param::Volume, Param::Balance, Param::Mute] {
        let curve = Curve {
            param: param.clone().under(way(&[cell])),
            label: String::new(),
            points: vec![
                Point::new(0, 0.1, Shape::Hold),
                Point::new(9_000, 0.8, Shape::Hold),
            ],
        };
        let (mut a, mut b) = (s.clone(), s.clone());
        a.tracks[0].lane.curves.push(curve.clone());
        assert_eq!(b.tracks[0].lane.clips.len(), 1);
        b.tracks[0].lane.clips[0].curves.push(curve);
        let (a, b) = (mix(&a, 30_000)?, mix(&b, 30_000)?);
        assert_ne!(a, mix(&s, 30_000)?, "{param:?}");
        close(&a, &b, 1e-6);
        assert!(automation::info(&s, Owner::Clip(0, 0), &param).is_none());
    }
    Ok(())
}
#[test]
fn an_address_stays_with_its_layer() -> Result<()> {
    let mut s = selector(SOME, Mode::Hand, 3)?;
    let owner = Owner::Track(0);
    let cell = rig(&mut s).cells[1].id;
    let param = Param::Volume.under(session::rig::Way::new(&[cell]));
    automation::write(&mut s, owner, &param, 0.25)?;
    let read = |s: &Session| automation::read(s, owner, &param);
    let was = read(&s);
    assert!(was.is_some_and(|v| (v - 0.25).abs() < 1e-6), "{was:?}");
    let r = rig(&mut s);
    r.cells.swap(0, 1);
    let new = r.add(layer("New", Voice::Saw));
    r.cells.retain(|c: &Layer| c.id != 1);
    r.cells.rotate_right(1);
    assert!(new > cell && r.valid());
    assert_eq!(read(&s), was);
    rig(&mut s).cells.retain(|c| c.id != cell);
    assert_eq!(read(&s), None);
    // Its number is never given to another one.
    assert!(rig(&mut s).add(layer("", Voice::Saw)) > new);
    Ok(())
}
/// All of it on half the stack that a thread has, as each level takes some.
#[test]
fn containers_go_eight_levels_deep_and_no_further() -> Result<()> {
    let thread = std::thread::Builder::new().stack_size(1 << 20);
    thread.spawn(eight_levels)?.join().unwrap()
}
fn eight_levels() -> Result<()> {
    let mut lane = layer("Inside", Voice::Saw);
    for deep in 1..=notefx::nest::DEEP + 1 {
        let mut rig = Rig::new(Kind::Chain);
        rig.cells[0].lane = std::mem::replace(&mut lane, layer("", Voice::Sine));
        assert_eq!(rig.depth(), deep);
        assert_eq!(rig.valid(), deep <= notefx::nest::DEEP);
        if rig.valid() {
            let mut t = keys(SOME, Voice::Sine)?;
            t.lane.rig = Some(Box::new(rig.clone()));
            let mut plain = keys(SOME, Voice::Saw)?;
            live(&mut plain);
            let (a, b) = (mix(&of(vec![t]), 20_000)?, mix(&of(vec![plain]), 20_000)?);
            close(&a, &b, 1e-6);
        }
        lane.rig = Some(Box::new(rig));
    }
    Ok(())
}

fn way(path: &[u16]) -> session::rig::Way {
    session::rig::Way::new(path)
}
/// Every cell can be taken out as a track and put back with nothing changed.
#[test]
fn a_layer_is_a_track_of_its_own_to_whoever_edits_it() -> Result<()> {
    let mut seen = 0;
    for seed in 0..12 {
        let s = nested(seed, false)?;
        for t in &s.tracks {
            for (path, _, lane) in t.lane.walk() {
                let inner = t.inside(path)?;
                assert_eq!(inner.lane.name, lane.name);
                let back = t.outside(path, inner.clone())?;
                assert!(back.lane == t.lane, "seed {seed} {path:?}");
                assert_eq!(back.bank.len(), t.bank.len());
                // With another name, nothing but that is another.
                let mut other = inner;
                other.lane.name = "Other".into();
                let mut back = t.outside(path, other)?;
                let mut want = t.clone();
                want.lane.within_mut(path.path()).unwrap().name = "Other".into();
                for t in [&mut back, &mut want] {
                    t.lane.lanes_mut(&mut |l| {
                        automation::settle_notes(l);
                    });
                }
                assert!(back.lane == want.lane, "seed {seed} {path:?}");
                seen += 1;
            }
        }
    }
    assert!(seen > 60, "{seen}");
    // Two levels down, a setting, a curve and a device.
    let mut s = selector(SOME, Mode::Hand, 2)?;
    let mut deep = Rig::new(Kind::Layers);
    let last = deep.add(layer("Deep", Voice::Saw));
    let r = rig(&mut s);
    r.cells[1].lane.rig = Some(Box::new(deep));
    let path = way(&[r.cells[1].id, last]);
    let t = s.tracks[0].clone();
    let mut inner = t.inside(path)?;
    inner.lane.volume = 0.5;
    inner.lane.sound.enabled = true;
    inner
        .lane
        .sound
        .insert(None, Module::new(sound::Kind::Echo))?;
    let id = inner.lane.sound.modules[0].id;
    let curve = |param| Curve {
        param,
        label: String::new(),
        points: vec![Point::new(0, 0.3, Shape::Hold)],
    };
    inner.lane.curves.push(curve(Param::Volume));
    s.tracks[0] = t.outside(path, inner)?;
    let l = &s.tracks[0].lane;
    assert_eq!(l.curves, [curve(Param::Volume.under(path))]);
    assert_eq!(l.within(path.path()).unwrap().sound.modules[0].id, id);
    assert_eq!(l.volume, 1.);
    assert!(l.rig.as_ref().unwrap().valid());
    assert!(t.outside(way(&[99]), t.clone()).is_err());
    Ok(())
}
/// A synthesizer with a filter, a curve on it, and a cycle that moves it.
fn moving_synth() -> Result<Session> {
    let mut t = keys(SOME, Voice::Saw)?;
    let kind = instruments::Kind::ALL[1];
    let patch = instruments::factory(kind).swap_remove(0);
    t.lane.sequence.as_mut().unwrap().play_with(patch);
    let echo = notefx::Device::new(notefx::Kind::Chord);
    t.lane.sequence.as_mut().unwrap().fx.0.push(echo);
    t.lane.sound.enabled = true;
    t.lane
        .sound
        .insert(None, Module::new(sound::Kind::Lowpass))?;
    let mut s = of(vec![t]);
    let owner = Owner::Track(0);
    let all = automation::list(&s, owner);
    let own: Vec<_> = all
        .into_iter()
        .filter(|p| matches!(p, Param::Instrument(_) | Param::Patch { .. }))
        .collect();
    let m = modulation::Modulator::new(modulation::Kind::Lfo, Home::Instrument);
    let id = modulation::all_mut(&mut s, owner).unwrap().add(m)?;
    modulation::assign(&mut s, owner, id, 0, &own[3], 0.2)?;
    s.tracks[0].lane.curves.push(Curve {
        param: own[1].clone(),
        label: String::new(),
        points: vec![
            Point::new(0, 0.2, Shape::Linear),
            Point::new(30_000, 0.9, Shape::Linear),
        ],
    });
    Ok(s)
}
#[test]
fn an_instrument_goes_into_a_container_and_comes_back_out() -> Result<()> {
    let plain = moving_synth()?;
    let want = mix(&plain, 60_000)?;
    assert!(loud(&want) > 0.02);
    for kind in [Kind::Chain, Kind::Layers, Kind::Selector] {
        let mut s = plain.clone();
        let id = s.tracks[0].enclose(kind)?;
        let l = &s.tracks[0].lane;
        assert!(l.rig.as_ref().unwrap().valid());
        assert_eq!(l.sequence.as_ref().unwrap().fx.0.len(), 1);
        assert!(l.curves[0].param.past(way(&[id])).is_some());
        // The cycle now moves the layer from the track, so the voices share it.
        let mut again = s.clone();
        assert_eq!(again.tracks[0].disclose()?, 0);
        let l = &again.tracks[0].lane;
        assert_eq!(l.curves, plain.tracks[0].lane.curves);
        assert_eq!(l.sound, plain.tracks[0].lane.sound);
        let mut was = plain.tracks[0].lane.clone();
        automation::settle_notes(&mut was);
        assert_eq!(l.sequence, was.sequence);
        assert_eq!(l.modulation, plain.tracks[0].lane.modulation);
        assert_eq!(l.voice, plain.tracks[0].lane.voice);
        assert!(l.rig.is_none());
        close(&want, &mix(&again, 60_000)?, 0.);
        // Without the cycle it sounds the same in there, too.
        let mut a = plain.clone();
        a.tracks[0].lane.modulation = Default::default();
        s.tracks[0].lane.modulation = Default::default();
        live(&mut a.tracks[0]);
        close(&mix(&a, 60_000)?, &mix(&s, 60_000)?, 2e-6);
    }
    // What a layer has comes along: its devices, note effects and level.
    let mut s = plain.clone();
    s.tracks[0].lane.modulation = Default::default();
    let id = s.tracks[0].enclose(Kind::Layers)?;
    let l = &mut rig(&mut s).cells[0].lane;
    (l.volume, l.pan) = (0.5, 0.25);
    l.sound.enabled = true;
    l.sound.insert(None, Module::new(sound::Kind::Drive))?;
    let module = l.sound.modules[0].id;
    let q = l.sequence.as_mut().unwrap();
    q.fx.0.push(notefx::Device::new(notefx::Kind::Chord));
    let param = Param::Module {
        module,
        kind: sound::Kind::Drive,
        param: 0,
    };
    s.tracks[0].lane.curves.push(Curve {
        param: param.under(way(&[id])),
        label: String::new(),
        points: vec![Point::new(0, 0.6, Shape::Hold)],
    });
    let want = mix(&s, 60_000)?;
    assert_eq!(s.tracks[0].disclose()?, 0);
    let l = &s.tracks[0].lane;
    let kinds: Vec<_> = l.sound.modules.iter().map(|m| m.kind).collect();
    use sound::Kind::{Drive, Layers, Lowpass};
    assert_eq!(kinds, [Layers, Lowpass]);
    assert_eq!(l.sound.modules[0].chains[0][0].chains[0][0].kind, Drive);
    assert_eq!(l.sequence.as_ref().unwrap().fx.0.len(), 2);
    live(&mut s.tracks[0]);
    close(&want, &mix(&s, 60_000)?, 2e-5);
    // Two at once do not fit.
    let mut s = selector(SOME, Mode::Hand, 2)?;
    let before = s.tracks[0].lane.clone();
    assert!(s.tracks[0].disclose().is_err());
    assert!(s.tracks[0].lane == before);
    Ok(())
}
#[test]
fn a_layer_moves_between_containers_with_its_curves() -> Result<()> {
    let mut s = selector(SOME, Mode::Hand, 3)?;
    let owner = Owner::Track(0);
    let mut deep = Rig::new(Kind::Layers);
    deep.add(layer("Deep", Voice::Saw));
    rig(&mut s).cells[2].lane.rig = Some(Box::new(deep));
    let ids: Vec<_> = rig(&mut s).cells.iter().map(|c| c.id).collect();
    let (from, to) = (way(&[ids[0]]), way(&[ids[2]]));
    let param = Param::Balance.under(from);
    automation::write(&mut s, owner, &param, 0.9)?;
    s.tracks[0].lane.curves.push(Curve {
        param: param.clone(),
        label: String::new(),
        points: vec![Point::new(0, 0.9, Shape::Hold)],
    });
    let m = modulation::Modulator::new(modulation::Kind::Lfo, Home::Track);
    let id = modulation::all_mut(&mut s, owner).unwrap().add(m)?;
    modulation::assign(&mut s, owner, id, 0, &param, 0.2)?;
    let start = s.tracks[0].lane.clone();
    let there = s.tracks[0].carry_cell(from, to, 0)?;
    assert_eq!(there.out().unwrap().0, to);
    let new = Param::Balance.under(there);
    let l = &s.tracks[0].lane;
    assert_eq!(l.curves[0].param, new);
    assert_eq!(l.modulation.list[0].routes[0].to, new);
    assert!((automation::read(&s, owner, &new).unwrap() - 0.9).abs() < 1e-6);
    assert_eq!(automation::read(&s, owner, &param), None);
    assert_eq!(rig(&mut s).cells.len(), 2);
    // Not into itself, and back again.
    let t = &mut s.tracks[0];
    assert!(t.carry_cell(to, there, 0).is_err());
    let back = t.carry_cell(there, way(&[]), 0)?;
    let l = t.lane.clone();
    assert_eq!(l.curves[0].param, Param::Balance.under(back));
    let r = l.rig.as_ref().unwrap();
    assert_eq!(r.cells[0].lane, start.rig.as_ref().unwrap().cells[0].lane);
    // Taking it away takes the curves and routes along.
    let gone = t.remove_cell(back)?;
    assert_eq!(gone.pan, start.rig.as_ref().unwrap().cells[0].lane.pan);
    assert!(t.lane.curves.is_empty());
    assert!(t.lane.modulation.list[0].routes.is_empty());
    Ok(())
}
