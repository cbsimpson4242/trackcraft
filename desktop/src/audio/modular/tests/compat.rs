// SPDX-License-Identifier: GPL-3.0-or-later
//! Patches of the first release sound as its engine played them. That engine is
//! gone. Before it went it wrote `first_patches.json`: the patches it came with
//! and graphs nobody would make by hand, with a sum of every bit of what it made
//! of them and a few of the samples.
use super::*;
use crate::audio::same_tests::{Again, Later};

/// The length of a block that was played.
const BLOCK: usize = 256;
const EVERY: usize = 1499;

#[derive(Serialize, Deserialize)]
struct Kept {
    all: Vec<Entry>,
}
#[derive(Serialize, Deserialize)]
struct Entry {
    name: String,
    patch: serde_json::Value,
    bpm: u32,
    /// Whether noise goes in, else silence, and for how many frames.
    noise: bool,
    frames: usize,
    /// Absolute frames, keys and velocities.
    events: Vec<(usize, u8, u8)>,
    sum: String,
    some: Vec<f32>,
}
impl Entry {
    fn patch(&self) -> Patch {
        Patch::from_json(self.patch.to_string().as_bytes()).unwrap()
    }
    fn input(&self) -> Vec<f32> {
        match self.noise {
            true => noise(self.frames),
            false => vec![0.; self.frames * 2],
        }
    }
    fn played(&self, block: usize) -> Vec<f32> {
        let mut y = self.input();
        let mut e = Engine::new(&self.patch(), self.bpm).unwrap();
        run(&mut e, &mut y, &self.events, block);
        y
    }
}
fn sum(y: &[f32]) -> String {
    let sum = y.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, x| {
        (h ^ x.to_bits() as u64).wrapping_mul(0x100_0000_01b3)
    });
    format!("{sum:016x}")
}
fn some(y: &[f32]) -> impl Iterator<Item = f32> + '_ {
    y.iter().copied().step_by(EVERY)
}
fn kept() -> Kept {
    serde_json::from_str(include_str!("first_patches.json")).unwrap()
}
/// Everything that is kept, played in full.
pub(in crate::audio) fn all() -> impl Iterator<Item = Later> {
    let one = |e: Entry| {
        let name = format!("first patch {}", e.name);
        (name, Box::new(move || e.played(BLOCK)) as _)
    };
    kept().all.into_iter().map(one)
}

/// Plays the same patches once more and writes what they are now.
#[test]
#[ignore = "writes the reference"]
fn write_the_first_patch_sounds_again() {
    let Some(mut again) = Again::new() else {
        return;
    };
    let mut kept = kept();
    for e in &mut kept.all {
        let y = e.played(BLOCK);
        e.sum = sum(&y);
        again.take(&e.name, &mut e.some, some(&y));
    }
    again.write("first_patches.json", &serde_json::to_string(&kept).unwrap());
}

#[test]
fn the_first_patches_sound_exactly_as_they_did() {
    let kept = kept();
    let (mut graphs, mut loops) = (0, 0);
    for e in &kept.all {
        let p = e.patch();
        // Written as it was, so older builds can read it, too.
        let again: serde_json::Value = serde_json::from_slice(&p.to_json().unwrap()).unwrap();
        assert_eq!(again, e.patch, "{} is saved differently", e.name);
        for block in [BLOCK, 77] {
            let y = e.played(block);
            for (got, want) in some(&y).zip(&e.some) {
                assert!(
                    got.to_bits() == want.to_bits(),
                    "{}: {got} was {want}",
                    e.name
                );
            }
            assert_eq!(sum(&y), e.sum, "{} is not the same to the bit", e.name);
        }
        if e.name.starts_with("graph") {
            graphs += 1;
            loops += usize::from(p.plan().unwrap().links.iter().any(|l| l.late));
        } else {
            let of = Patch::preset(PRESETS.iter().position(|n| e.name.starts_with(n)).unwrap());
            assert_eq!(p, of, "{}", e.name);
        }
    }
    assert_eq!(kept.all.len() - graphs, 16);
    assert!(graphs > 150 && loops > 20, "{graphs} graphs, {loops} loops");
}

/// Files of the patches that earlier builds came with, byte for byte: what was
/// added since leaves no trace in a patch that does not use it.
#[test]
fn earlier_patches_are_written_as_they_were() {
    // Sums of the files that the build before the second part wrote.
    const SUMS: [u64; 31] = [
        0xa41813db2e439672,
        0xc2f0b6ea7432e9d1,
        0x65138da6a4d0539e,
        0x75d6a3b2b8d76d6a,
        0x922477918fc7fd47,
        0xd930a8e9bbd2cd60,
        0xffa20a69a19c4a15,
        0x743db8bf4b4586ec,
        0x52ad66bb8d21ff82,
        0xd4ccbe025cd126ff,
        0x8285e4f1d85f49da,
        0xdf44c3701aadec14,
        0x899aebce955f89c2,
        0x20d147f2a0ee1cec,
        0x0c10ad8e2f99b79e,
        0xdcaa7b2949b3a1fe,
        0x65c4562131b06b64,
        0xb24a8505c2327fe3,
        0xc32490f7fd77e38d,
        0xc689ba192e4f5eaf,
        0x6961f920aa2e4cf2,
        0x71e20776997fba67,
        0x836e5e22598edbc1,
        0x66afb71ab93b20bf,
        0x47fad27c2451da99,
        0x116d22fa7dfb0d2b,
        0xc7c07a70eafeaa6e,
        0x505cd6d353c53c6e,
        0x53c1a9683d793fda,
        0x67eb377a883f8e0b,
        0xe6b38d8a1403d887,
    ];
    for (i, want) in SUMS.into_iter().enumerate() {
        let text = Patch::preset(i).to_json().unwrap();
        let sum = |b: &[u8]| {
            b.iter()
                .fold(0u64, |h, b| h.wrapping_mul(31).wrapping_add(*b as u64))
        };
        assert_eq!(sum(&text), want, "{}", PRESETS[i]);
        // Opened and saved again they are the same.
        let back = Patch::from_json(&text).unwrap();
        assert_eq!(back.to_json().unwrap(), text, "{}", PRESETS[i]);
    }
}
