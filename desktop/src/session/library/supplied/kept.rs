// SPDX-License-Identifier: GPL-3.0-or-later
//! A short piece of every sound that comes with the program, old and new, and
//! the number that it has to give on every machine. The numbers stand in
//! `sums.txt`, one line for each sound with its lasting name. A line is added
//! with a new sound and is never changed: a number that is not right any more
//! says that something sounds different than before.
//!
//! ```text
//! SUMS=/path/to/new.txt cargo test --release the_sounds_of_the_library_keep_their_bits
//! ```
use super::{measure::*, tests::each, worth::*, *};
use crate::{audio::modular, session::library::factory::Thing};
use preset::rack::Voice;

const SUMS: &str = include_str!("sums.txt");
/// What is kept of each, in seconds.
const PIECE: f64 = 0.4;

/// Every setting of the library that is heard, with its lasting name. Plain
/// devices, drawn curves and wavetables are held by tests of their own.
pub fn things() -> Vec<Thing> {
    let heard = |t: &Thing| !t.plain() && !matches!(t, Thing::Shape(_) | Thing::Table(_));
    Thing::all().into_iter().filter(heard).collect()
}
/// What is heard of one: a note, a few strokes, a bit of a song that goes
/// through it, the notes that it makes as numbers, or how it moves a tone.
pub fn piece(thing: Thing) -> Result<Vec<f32>> {
    let content = thing.content()?;
    let mut rack = content.rack().context("no devices")?.clone();
    // The sound of one pad, in a kit that has nothing else.
    if let Some((kit, bank)) = rack.pad.take() {
        rack.voice = Some(Voice::Collected(kit, bank));
    }
    let rack = &rack;
    let effect = match thing {
        Thing::Patch(i) => modular::preset_is_effect(i),
        Thing::Sound(i) => all()[i].sort == Sort::Patch(Role::Effect),
        _ => rack.modular.nodes.is_empty() && !rack.sound.modules.is_empty(),
    };
    // Devices can have modulators with them. This is for one alone.
    if !rack.modulation.list.is_empty() && rack.voice.is_none() && rack.sound.modules.is_empty() {
        let [_, with] = under(rack)?;
        let notes = [
            keys(&[60], 100, 0.2)[0],
            Key {
                at: 0.25,
                ..keys(&[72], 60, 0.1)[0]
            },
        ];
        return Ok(hear(&stage(&with, &notes, PIECE)?, PIECE, PIECE)?.0);
    }
    if !rack.notes.0.is_empty() {
        let told = |n: &crate::session::Note| {
            let bends = [0., 0.5, 1.].map(|at| bent(n, at) as f32);
            let [a, b, c] = bends;
            [
                n.tick as f32,
                n.len as f32,
                n.key as f32,
                n.velocity as f32,
                a,
                b,
                c,
            ]
        };
        return Ok(played(&rack.notes)?.iter().flat_map(told).collect());
    }
    if effect {
        let song = song();
        let part = &song[..(PIECE * (RATE * 2) as f64) as usize];
        return Ok(treated(rack, part, PIECE + 0.1)?.0);
    }
    let low = |k: u8| keys(&[k], 100, PIECE * 0.6)[0];
    let notes = match rack.voice {
        // The first pads of a kit, close together.
        Some(Voice::Collected(ref p, _)) if p.kind == instruments::Kind::Drums => {
            let strike = |i: usize| Key {
                at: i as f64 * 0.02,
                ..low(p.key_of(i))
            };
            (0..16).map(strike).collect()
        }
        _ => vec![
            low(48),
            Key {
                velocity: 60,
                ..low(67)
            },
        ],
    };
    Ok(hear(&stage(rack, &notes, PIECE)?, PIECE, PIECE)?.0)
}
fn sum(pcm: &[f32]) -> u64 {
    let bytes = pcm.iter().flat_map(|x| x.to_bits().to_le_bytes());
    bytes.fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ b as u64).wrapping_mul(0x100_0000_01b3)
    })
}
/// For the test under another maths library.
pub fn all_pieces() -> impl Iterator<Item = (String, Box<dyn FnOnce() -> Vec<f32>>)> {
    things().into_iter().map(|t| {
        let play: Box<dyn FnOnce() -> Vec<f32>> = Box::new(move || piece(t).unwrap());
        (format!("library {}", t.id()), play)
    })
}

#[test]
#[cfg_attr(debug_assertions, ignore = "takes minutes unless optimized")]
fn the_sounds_of_the_library_keep_their_bits() {
    let begun = std::time::Instant::now();
    let things = things();
    let found = each(things.len(), |i| sum(&piece(things[i]).unwrap()));
    let lines = things.iter().zip(&found);
    let text: String = lines
        .map(|(t, x)| format!("{x:016x} {}\n", t.id()))
        .collect();
    println!("{} sounds, {:.1?} here", things.len(), begun.elapsed());
    if let Some(path) = std::env::var_os("SUMS") {
        return std::fs::write(path, text).unwrap();
    }
    let kept: std::collections::BTreeMap<&str, &str> = SUMS
        .lines()
        .filter_map(|l| l.split_once(' '))
        .map(|(x, id)| (id, x))
        .collect();
    let mut wrong = vec![];
    for (t, x) in things.iter().zip(&found) {
        match kept.get(t.id().as_str()) {
            None => wrong.push(format!("{} has no number yet: {x:016x}", t.id())),
            Some(y) if **y != format!("{x:016x}") => {
                wrong.push(format!("{} sounds different", t.id()))
            }
            _ => {}
        }
    }
    // A name that was there once stays.
    let here: std::collections::BTreeSet<String> = things.iter().map(|t| t.id()).collect();
    let gone = kept.keys().filter(|id| !here.contains(**id));
    wrong.extend(gone.map(|id| format!("{id} is gone")));
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
