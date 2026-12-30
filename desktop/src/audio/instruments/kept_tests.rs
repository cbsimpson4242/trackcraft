// SPDX-License-Identifier: GPL-3.0-or-later
//! Every patch module, factory patch, instrument, drum and modulator as it was
//! before some of them got more settings. What they were set to, and what they
//! gave, was written by the build before. New settings at their defaults must
//! not change a bit of it.
use super::{voices::still, *};
use crate::audio::{
    exact::Exact,
    modular::{self, dsp::random, Cable, Engine, Node},
    modulation::{
        self,
        kernel::{Moment, State, Struck},
        Home, Modulator,
    },
    same_tests::{Again, Later},
    BLOCK,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{cell::RefCell, rc::Rc};

const FRAMES: usize = 9_600;
const EVERY: usize = 2_399;

fn sum(all: impl Iterator<Item = u32>) -> u64 {
    all.fold(0xcbf2_9ce4_8422_2325, |h, x| {
        (h ^ x as u64).wrapping_mul(0x100_0000_01b3)
    })
}
/// The functions of this machine's library, as they round.
fn library() -> u64 {
    let x = (1..4000).map(|i| std::hint::black_box(i as f32 * 0.013));
    sum(x.flat_map(|x| {
        let y = x as f64;
        let single = [x.sin(), x.exp(), x.ln(), x.tanh(), x.powf(0.7), x.exp2()];
        let double = [y.sin(), y.exp(), y.ln(), y.tan(), y.powf(0.7), y.cos()];
        let low = double.map(|v| v.to_bits() as u32);
        single.map(f32::to_bits).into_iter().chain(low)
    }))
}
/// Noise, a tone and quiet, in stereo.
fn signal() -> Vec<f32> {
    (0..FRAMES * 2)
        .map(|i| {
            let (n, ch) = (i / 2, i % 2);
            let tone = ((n * (ch + 2)) as f64 * 0.021).xsin() as f32;
            match n {
                0..3_000 => random(7, i as u64) * 0.5 + tone * 0.2,
                3_000..7_000 => tone * 0.7,
                _ => 0.,
            }
        })
        .collect()
}
/// What a patch makes of a sound and three notes.
fn patched(p: &modular::Patch) -> Option<Vec<f32>> {
    let mut e = Engine::new(p, 97).ok()?;
    let mut y = signal();
    let notes = [
        (600, 57, 100),
        (2_500, 64, 40),
        (5_000, 57, 0),
        (7_800, 64, 0),
    ];
    for (i, b) in y.chunks_mut(BLOCK * 2).enumerate() {
        let at = i * BLOCK;
        let here = notes
            .iter()
            .filter(|n| (at..at + b.len() / 2).contains(&n.0));
        let here: Vec<_> = here.map(|n| ((n.0 - at) as u16, n.1, n.2)).collect();
        e.process(b, &here, 3_000 + at as u64);
    }
    Some(y)
}
/// A module that hears the sound at its first inputs, with everything that it
/// gives on both sides of the output.
fn around(node: Node) -> modular::Patch {
    let kind = node.kind;
    let mut p = modular::Patch {
        enabled: true,
        voices: 2,
        ..modular::Patch::default()
    };
    let ids: Vec<u16> = [
        Node::new(modular::Kind::Input),
        Node::new(modular::Kind::Output),
        node,
    ]
    .into_iter()
    .map(|n| {
        let i = p.add(n).unwrap();
        p.nodes[i].id
    })
    .collect();
    let mut join = |from: u16, output: usize, to: u16, input: usize, amount: f32| {
        // Some fit nowhere, and then they are left out.
        let _ = p.connect(Cable {
            from,
            output: output as u8,
            to,
            input: input as u8,
            amount,
        });
    };
    for i in 0..kind.info().ins.len().min(3) {
        join(ids[0], 0, ids[2], i, [1., 0.5, 0.2][i]);
    }
    for o in 0..kind.info().outs.len() {
        join(ids[2], o, ids[1], 0, 1. / (o + 1) as f32);
    }
    p
}
/// What an instrument plays from a few notes.
fn played(p: &Patch) -> Vec<f32> {
    let on = |at, id, key, velocity| Event {
        at,
        act: Act::On {
            key,
            velocity,
            time: at,
            curves: still(),
        },
        channel: 0,
        tag: 0,
        id,
    };
    let off = |at, id| Event {
        at,
        act: Act::Off,
        channel: 0,
        tag: 0,
        id,
    };
    let base = if p.kind == Kind::Drums { p.base() } else { 48 };
    let events = [
        on(0, 1, base, 110),
        on(1_800, 2, base + 7, 60),
        on(3_600, 3, base + 3, 127),
        off(5_400, 1),
        off(6_300, 2),
        off(8_000, 3),
    ];
    let mut host = Host::new(Program::new(p, vec![], 7, 120).unwrap());
    let mut out = vec![[0f32; 2]; FRAMES];
    let mut at = 0;
    for e in events.iter().map(Some).chain([None]) {
        let to = e.map_or(FRAMES, |e| e.at as usize);
        while at < to {
            let end = (at + BLOCK).min(to);
            host.render(&mut out[at..end], None);
            host.program.finish(&mut out[at..end]);
            at = end;
        }
        e.iter().for_each(|e| host.event(e));
    }
    out.into_iter().flatten().collect()
}
/// What a modulator gives over four seconds with a note in them.
fn moved(kind: modulation::Kind, p: &[f32]) -> Vec<f32> {
    let mut s = State::default();
    let mut out = vec![];
    let tempo = 2. / 48_000.;
    for i in 0..FRAMES {
        let frame = (i * 16) as f64;
        let now = Moment {
            frame,
            beat: frame * tempo,
            tempo,
            bend: 0.,
        };
        let heard = [(random(3, i as u64 / 40)).abs(); 16];
        s.advance(kind, p, &now, 16., &heard);
        if i == 900 {
            let note = Struck {
                key: 64.,
                velocity: 0.7,
                seed: 99,
                touch: [0.3, -0.2],
                lift: Some(0.4),
                stack: [0, 1],
            };
            s.strike(kind, p, &note, 5);
        }
        if i == 5_000 {
            s.lift(kind, p, Some(0.6));
        }
        out.extend(s.read(kind, p, &now, 5));
    }
    out
}

#[derive(Serialize, Deserialize)]
struct Kept {
    library: u64,
    all: Vec<Entry>,
}
#[derive(Serialize, Deserialize)]
struct Entry {
    name: String,
    /// What it was set to, where that is not what the name says.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    set: Value,
    /// Of the file.
    text: u64,
    sum: u64,
    heard: Vec<f32>,
    /// All of it, which is not kept.
    #[serde(skip)]
    whole: Vec<f32>,
}
fn entry(name: String, set: Value, text: &[u8], y: Vec<f32>) -> Entry {
    Entry {
        name,
        set,
        text: sum(text.iter().map(|b| *b as u32)),
        sum: sum(y.iter().map(|x| x.to_bits())),
        heard: y.iter().step_by(EVERY).copied().collect(),
        whole: y,
    }
}
/// A sound that is played when it is asked for.
type Ready = (String, Box<dyn FnOnce() -> Entry>);
/// What needs no settings of its own in the reference.
fn factory_sounds() -> Vec<Ready> {
    let mut all: Vec<Ready> = vec![];
    for i in 0..41 {
        let p = modular::Patch::preset(i);
        let name = format!("patch {i}");
        let own = name.clone();
        let play = move || {
            let y = patched(&p).unwrap();
            entry(own, Value::Null, &p.to_json().unwrap(), y)
        };
        all.push((name, Box::new(play)));
    }
    let mut add = |name: String, p: Patch| {
        let own = name.clone();
        let play = move || {
            let text = serde_json::to_vec(&p).unwrap();
            entry(own, Value::Null, &text, played(&p))
        };
        all.push((name, Box::new(play)));
    };
    for kind in Kind::ALL.into_iter().filter(|k| *k != Kind::Sampler) {
        for p in factory(kind) {
            add(format!("{kind:?} {}", p.name), p);
        }
    }
    for m in 1..27 {
        let mut p = Patch::new(Kind::Drums);
        (0..8).for_each(|i| p.dress(i, m));
        add(format!("drum {m}"), p);
        let mut p = Patch::new(Kind::Drum);
        p.dress_alone(m);
        add(
            format!("drum {m} alone"),
            p.with(&[("hit.track", 100.), ("knob.b", 81.)]),
        );
    }
    all
}
fn module(set: &Value, name: &str) -> Entry {
    let mut p: modular::Patch = serde_json::from_value(set.clone()).unwrap();
    // The reference has no recordings.
    for n in p
        .nodes
        .iter_mut()
        .filter(|n| n.kind == modular::Kind::Sample)
    {
        n.sample = Some(modular::Sample::new(&signal(), 30_000).unwrap());
    }
    let text = serde_json::to_vec(&serde_json::from_value::<modular::Patch>(set.clone()).unwrap());
    entry(
        name.into(),
        set.clone(),
        &text.unwrap(),
        patched(&p).unwrap(),
    )
}
fn modulator(set: &Value, name: &str) -> Entry {
    let m: Modulator = serde_json::from_value(set.clone()).unwrap();
    let text = serde_json::to_vec(&m).unwrap();
    entry(name.into(), set.clone(), &text, moved(m.kind, &m.params))
}

fn kept() -> Kept {
    serde_json::from_str(include_str!("kept_players.json")).unwrap()
}
/// Plays one of the kept sounds again. The second is what `factory_sounds` has.
fn again(old: &Entry, now: &mut Vec<Ready>) -> Entry {
    let name = &old.name;
    match name.split(' ').next() {
        Some("module") => module(&old.set, name),
        Some("modulator") => modulator(&old.set, name),
        _ => {
            let i = now.iter().position(|e| e.0 == *name).expect(name);
            now.remove(i).1()
        }
    }
}
/// Everything that is kept, played in full.
pub(in crate::audio) fn all() -> impl Iterator<Item = Later> {
    let now = Rc::new(RefCell::new(factory_sounds()));
    kept().all.into_iter().map(move |e| {
        let (now, name) = (now.clone(), e.name.clone());
        let play = move || {
            let again = again(&e, &mut now.borrow_mut());
            again.whole
        };
        (name, Box::new(play) as _)
    })
}

/// Writes the file again. Only for a build whose sound is the right one.
#[test]
#[ignore = "writes the reference"]
fn write_what_everything_that_plays_gives() {
    let Ok(path) = std::env::var("KEPT_PLAYERS") else {
        return;
    };
    let mut all: Vec<_> = factory_sounds().into_iter().map(|s| s.1()).collect();
    let chance = |a: usize, b: usize, c: usize| {
        let x = random(1601 + a as u64, (b * 300 + c) as u64);
        (x * 0.5 + 0.5).clamp(0., 1.)
    };
    for (k, kind) in modular::Kind::ALL.iter().enumerate() {
        for round in 0..2 {
            let mut n = Node::new(*kind);
            if round > 0 {
                for (i, s) in kind.info().params.iter().enumerate() {
                    n.params[i] = s.value(chance(k, round, i));
                }
            }
            let p = around(n);
            if patched(&p).is_none() {
                println!("{kind:?} does not play by itself");
                continue;
            }
            // As it is written, where floats have their shortest form.
            let set = serde_json::from_slice(&serde_json::to_vec(&p).unwrap()).unwrap();
            all.push(module(&set, &format!("module {kind:?} {round}")));
        }
    }
    for (k, kind) in modulation::Kind::ALL.into_iter().enumerate() {
        for round in 0..3 {
            let mut m = Modulator::new(kind, Home::Track);
            if round > 0 {
                for (i, s) in kind.specs().iter().enumerate() {
                    m.params[i] = s.land(chance(900 + k, round, i));
                }
            }
            let set = serde_json::from_slice(&serde_json::to_vec(&m).unwrap()).unwrap();
            all.push(modulator(&set, &format!("modulator {kind:?} {round}")));
        }
    }
    let kept = Kept {
        library: library(),
        all,
    };
    std::fs::write(path, serde_json::to_string(&kept).unwrap()).unwrap();
}

/// Plays the same sounds once more and writes what they are now.
#[test]
#[ignore = "writes the reference"]
fn write_the_playing_sounds_again() {
    let Some(mut kept_again) = Again::new() else {
        return;
    };
    let mut kept = kept();
    let mut now = factory_sounds();
    for old in &mut kept.all {
        let new = again(old, &mut now);
        assert_eq!(new.text, old.text, "{} is saved differently", old.name);
        old.sum = new.sum;
        kept_again.take(&old.name, &mut old.heard, new.heard);
    }
    kept.library = library();
    kept_again.write("kept_players.json", &serde_json::to_string(&kept).unwrap());
}

#[test]
fn everything_that_plays_sounds_as_it_did_before_it_got_more_settings() {
    let kept = kept();
    // Bits can only be compared where sines are rounded alike.
    let exact = kept.library == library();
    let mut now = factory_sounds();
    let mut same = 0;
    for old in &kept.all {
        let name = &old.name;
        let new = again(old, &mut now);
        assert_eq!(new.text, old.text, "{name} is saved differently");
        for (got, want) in new.heard.iter().zip(&old.heard) {
            assert!((got - want).abs() <= 1e-4 + want.abs() * 1e-3, "{name}");
        }
        assert!(
            new.sum == old.sum || !exact,
            "{name} is not the same to the bit"
        );
        same += usize::from(new.sum == old.sum);
    }
    println!("{same} of {} are the same to the bit", kept.all.len());
}
