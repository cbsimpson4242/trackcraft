// SPDX-License-Identifier: GPL-3.0-or-later
//! Every device as it was before some of them got more settings. What they are
//! set to, and what they made of a second of sound, was written by the build
//! before. New settings at their defaults must not change a bit of it.
use super::*;
use crate::audio::{exact::Exact, same_tests::Later};

/// A second of bursts, a tone, a click and quiet.
fn signal() -> Vec<f32> {
    let mut seed = 77u32;
    (0..48_000 * 2)
        .map(|i| {
            let (n, ch) = (i / 2, i % 2);
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let noise = seed as i32 as f32 / i32::MAX as f32;
            let tone = ((n * (ch + 1) * 3) as f64 * 0.007).xsin() as f32;
            match n {
                0..18_000 if n % 6000 < 2000 => noise * 0.6 + tone * 0.2,
                0..18_000 => noise * 0.03,
                18_000..36_000 => tone * 0.4,
                40_000 => 0.9,
                _ => 0.,
            }
        })
        .collect()
}
/// What a sound makes of it, with notes and a key that both come and go.
fn heard(p: &Patch) -> Vec<f32> {
    let mut y = signal();
    let mut rack = Rack::new(p, 97).unwrap();
    for (i, b) in y.chunks_mut(512).enumerate() {
        let key: Vec<f32> = b.iter().map(|x| x * ((i / 9) % 2) as f32).collect();
        if rack.listens() {
            rack.hear(&key);
        }
        if i % 23 == 0 {
            rack.play(&[(5, 45 + (i % 31) as u8, 100)]);
        } else if i % 23 == 17 {
            rack.play(&[(9, 45 + ((i - 17) % 31) as u8, 0)]);
        }
        rack.process(b, 1000 + i as u64 * 256);
    }
    y
}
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
const EVERY: usize = 3989;

#[derive(Serialize, Deserialize)]
struct Kept {
    library: u64,
    all: Vec<Entry>,
}
#[derive(Serialize, Deserialize)]
struct Entry {
    patch: serde_json::Value,
    sum: u64,
    heard: Vec<f32>,
}

/// Everything that is kept, played in full.
pub(in crate::audio) fn all() -> impl Iterator<Item = Later> {
    let kept: Kept = serde_json::from_str(include_str!("kept.json")).unwrap();
    kept.all.into_iter().enumerate().map(|(i, e)| {
        let p = Patch::from_json(e.patch.to_string().as_bytes()).unwrap();
        let name = p.module(0).map_or("nothing", |m| m.kind.name());
        (
            format!("device {i} {name}"),
            Box::new(move || heard(&p)) as _,
        )
    })
}

/// Writes the file again. Only for a build whose sound is the right one.
#[test]
#[ignore = "writes the reference"]
fn write_what_every_device_sounds_like() {
    let Ok(path) = std::env::var("KEPT_FILE") else {
        return;
    };
    let mut dice = Dice::new(1601);
    let mut all = vec![];
    for kind in Kind::ALL {
        for round in 0..4 {
            let m = if round == 0 {
                with(kind, &[])
            } else {
                random(kind, &mut dice)
            };
            let mut p = patch(vec![m]);
            if round == 3 {
                p.routes = (1..kind.specs().len().min(4))
                    .map(|n| Route {
                        source: Source::ALL[n % 4],
                        module: 0,
                        param: n as u8,
                        depth: 0.2,
                    })
                    .collect();
            }
            let y = heard(&p);
            all.push(Entry {
                // As it is written, where floats have their shortest form.
                patch: serde_json::from_slice(&p.to_json().unwrap()).unwrap(),
                sum: sum(y.iter().map(|x| x.to_bits())),
                heard: y.into_iter().step_by(EVERY).collect(),
            });
        }
    }
    let kept = Kept {
        library: library(),
        all,
    };
    std::fs::write(path, serde_json::to_string(&kept).unwrap()).unwrap();
}

/// Plays the same sounds once more and writes what they are now, for a change
/// of the arithmetic that moves the last bits. What they are set to stays, as
/// that is what older projects hold. Refuses whatever anybody could hear.
#[test]
#[ignore = "writes the reference"]
fn write_the_kept_sounds_again() {
    let Ok(path) = std::env::var("KEPT_AGAIN") else {
        return;
    };
    let mut kept: Kept = serde_json::from_str(include_str!("kept.json")).unwrap();
    let (mut moved, mut most) = (0, 0f32);
    for entry in &mut kept.all {
        let text = entry.patch.to_string();
        let y = heard(&Patch::from_json(text.as_bytes()).unwrap());
        let now = sum(y.iter().map(|x| x.to_bits()));
        if now == entry.sum {
            continue;
        }
        moved += 1;
        for (got, want) in y.iter().step_by(EVERY).zip(&mut entry.heard) {
            most = most.max((*got - *want).abs());
            // -120 dB of full scale.
            assert!((*got - *want).abs() < 1e-6, "{text}: {got} {want}");
            *want = *got;
        }
        entry.sum = now;
    }
    kept.library = library();
    println!(
        "{moved} sounds moved, by {:.1} dB at most",
        20. * most.log10()
    );
    std::fs::write(path, serde_json::to_string(&kept).unwrap()).unwrap();
}

#[test]
#[cfg_attr(debug_assertions, ignore = "takes minutes unless optimized")]
fn every_device_sounds_as_it_did_before_it_got_more_settings() {
    let kept: Kept = serde_json::from_str(include_str!("kept.json")).unwrap();
    // Bits can only be compared where sines are rounded alike.
    let exact = kept.library == library();
    let mut same = 0;
    for entry in &kept.all {
        let text = entry.patch.to_string();
        let p = Patch::from_json(text.as_bytes()).unwrap();
        let again: serde_json::Value = serde_json::from_slice(&p.to_json().unwrap()).unwrap();
        assert_eq!(again, entry.patch, "saved again differently");
        let y = heard(&p);
        for (got, want) in y.iter().step_by(EVERY).zip(&entry.heard) {
            assert!((got - want).abs() <= 1e-5 + want.abs() * 1e-4, "{text}");
        }
        let alike = entry.sum == sum(y.iter().map(|x| x.to_bits()));
        assert!(alike || !exact, "not bit for bit: {text}");
        same += usize::from(alike);
    }
    measure!(
        "{same} of {} sounds are the same to the bit",
        kept.all.len()
    );
}
