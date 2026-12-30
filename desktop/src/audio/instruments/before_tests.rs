// SPDX-License-Identifier: GPL-3.0-or-later
//! Every instrument sounds as it did before it could be built from parts, read
//! tables of the user's own, combine its oscillators or stack its voices.
//!
//! The fixture was written by the program as it was then: every factory sound
//! and some random settings, with a hash of each bit of what they played, and
//! a few of the samples for machines whose maths library rounds differently.
use super::{voices::still, *};
use crate::audio::same_tests::{Again, Later};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct Known {
    patch: Patch,
    hash: String,
    some: Vec<f32>,
}
#[derive(Serialize, Deserialize)]
struct Fixture {
    maths: String,
    sounds: Vec<Known>,
}
fn hash(all: impl Iterator<Item = f32>) -> String {
    let h = all.fold(0xcbf2_9ce4_8422_2325u64, |h, x| {
        (h ^ x.to_bits() as u64).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{h:016x}")
}
/// The maths library, as far as sounds depend on it.
fn maths() -> String {
    let all = (0..4_000).map(|i| i as f32 * 0.007_3 - 9.);
    hash(all.flat_map(|x| {
        let y = x as f64;
        let more = [y.sin(), y.exp(), y.exp2(), y.tan(), y.tanh(), y.abs().ln()];
        let less = [x.sin(), x.exp(), x.exp2(), x.tan(), x.tanh(), 10f32.powf(x)];
        less.into_iter().chain(more.map(|y| y as f32))
    }))
}
/// Two notes that overlap, a harder one after them, and wheels in between.
fn play(p: &Patch) -> Vec<[f32; 2]> {
    let base = if p.kind == Kind::Drums { p.base() } else { 48 };
    let on = |at: u64, id: u64, up: u8, velocity: u8| Event {
        at,
        act: Act::On {
            key: base + up,
            velocity,
            time: at,
            curves: still(),
        },
        channel: 0,
        tag: 0,
        id,
    };
    let off = |at: u64, id: u64| Event {
        at,
        act: Act::Off,
        channel: 0,
        tag: 0,
        id,
    };
    let events = [
        on(0, 1, 0, 100),
        on(3_000, 2, 7, 60),
        off(6_000, 1),
        on(8_000, 3, 12, 127),
        off(9_000, 2),
        off(13_000, 3),
    ];
    let mut host = Host::new(Program::new(p, vec![], 11, 120).unwrap());
    let mut out = vec![[0f32; 2]; 18_000];
    let (mut at, mut next) = (0, 0);
    while at < out.len() {
        while events.get(next).is_some_and(|e| e.at as usize == at) {
            host.event(&events[next]);
            next += 1;
        }
        let to = events.get(next).map_or(out.len(), |e| e.at as usize);
        let end = (at + 500).min(to);
        host.render(&mut out[at..end], None);
        host.program.finish(&mut out[at..end]);
        at = end;
    }
    out
}
fn listen(patch: Patch) -> Known {
    let out = play(&patch);
    Known {
        hash: hash(out.iter().flatten().copied()),
        some: out.iter().step_by(601).map(|y| y[0]).collect(),
        patch,
    }
}
fn named(i: usize, p: &Patch) -> String {
    format!("instrument {i} {:?} {}", p.kind, p.name)
}
/// Everything that is kept, played in full.
pub(in crate::audio) fn all() -> impl Iterator<Item = Later> {
    let known = include_str!("../fixtures/sounds-before.json");
    let known: Fixture = serde_json::from_str(known).unwrap();
    known.sounds.into_iter().enumerate().map(|(i, k)| {
        let name = named(i, &k.patch);
        let play = move || play(&k.patch).into_iter().flatten().collect();
        (name, Box::new(play) as _)
    })
}

/// Plays the same sounds once more and writes what they are now.
#[test]
#[ignore = "writes the reference"]
fn write_the_instrument_sounds_again() {
    let Some(mut again) = Again::new() else {
        return;
    };
    let known = include_str!("../fixtures/sounds-before.json");
    let mut known: Fixture = serde_json::from_str(known).unwrap();
    for (i, k) in known.sounds.iter_mut().enumerate() {
        let now = listen(k.patch.clone());
        k.hash = now.hash;
        again.take(&named(i, &k.patch), &mut k.some, now.some);
    }
    known.maths = maths();
    again.write(
        "sounds-before.json",
        &serde_json::to_string(&known).unwrap(),
    );
}

#[test]
fn every_instrument_sounds_as_it_did() {
    let known = include_str!("../fixtures/sounds-before.json");
    let known: Fixture = serde_json::from_str(known).unwrap();
    let same = known.maths == maths();
    assert!(known.sounds.len() > 80);
    for k in &known.sounds {
        let now = listen(k.patch.clone());
        let name = format!("{:?} {}", k.patch.kind, k.patch.name);
        if same {
            assert_eq!(now.hash, k.hash, "{name}");
        }
        for (a, b) in now.some.iter().zip(&k.some) {
            assert!((a - b).abs() < 1e-4, "{name}: {a} {b}");
        }
    }
}
