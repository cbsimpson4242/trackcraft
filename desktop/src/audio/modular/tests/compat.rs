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

/// Written by the engine of the first release.
#[test]
#[ignore = "writes the reference"]
fn write_what_the_first_engine_plays() {
    let Ok(path) = std::env::var("KEPT_FILE") else {
        return;
    };
    let mut all = vec![];
    let mut keep = |name: String, p: &Patch, noise, frames, events: &[(usize, u8, u8)], bpm| {
        let mut e = Entry {
            name,
            patch: serde_json::from_slice(&p.to_json().unwrap()).unwrap(),
            bpm,
            noise,
            frames,
            events: events.to_vec(),
            sum: String::new(),
            some: vec![],
        };
        let mut y = e.input();
        let old = legacy::Patch::from_json(&p.to_json().unwrap()).unwrap();
        let mut engine = legacy::Engine::new(&old, bpm).unwrap();
        for (i, part) in y.chunks_mut(BLOCK * 2).enumerate() {
            let at = i * BLOCK;
            let list: Vec<_> = events
                .iter()
                .filter(|v| (at..at + part.len() / 2).contains(&v.0))
                .map(|v| ((v.0 - at) as u16, v.1, v.2))
                .collect();
            engine.process(part, &list, at as u64);
        }
        (e.sum, e.some) = (sum(&y), some(&y).collect());
        all.push(e);
    };
    let events = [
        (0, 48, 100),
        (3, 55, 80),
        (900, 60, 127),
        (901, 64, 1),
        (9000, 48, 0),
        (12000, 48, 90),
        (12000, 48, 0),
        (12001, 67, 64),
        (30000, 55, 0),
        (30000, 60, 0),
        (31234, 64, 0),
        (40000, 67, 0),
        (70000, 36, 100),
        (70500, 38, 100),
        (71000, 38, 0),
        (80000, 36, 0),
    ];
    for (i, name) in legacy::PRESETS.iter().enumerate() {
        assert_eq!(*name, PRESETS[i]);
        let p = Patch::preset(i);
        assert_eq!(
            p.to_json().unwrap(),
            legacy::Patch::preset(i).to_json().unwrap()
        );
        keep(name.to_string(), &p, true, 120_000, &events, 97);
        keep(format!("{name}, no input"), &p, false, 24_000, &events[..9], 174);
    }
    // Graphs nobody would make by hand, with loops, spare outputs and strange
    // gates. Voices held only by an envelope whose gate is patched may end up to
    // 32 frames later than they did, so these get another envelope as well.
    for seed in 0..400u64 {
        let mut n = 0;
        let mut dice = |sides: usize| {
            n += 1;
            ((random(seed + 1, n) + 1.) / 2. * sides as f32) as usize % sides
        };
        let mut p = Patch {
            enabled: true,
            voices: [1, 2, 5, 16][dice(4)],
            glide_ms: [0., 30., 400.][dice(3)],
            ..Patch::default()
        };
        for k in 0..4 + dice(14) {
            let kind = match k {
                0 => Kind::Output,
                1 => Kind::Envelope,
                _ => Kind::ALL[dice(kinds::LEGACY)],
            };
            if matches!(kind, Kind::Delay | Kind::Reverb) && dice(3) > 0 {
                continue;
            }
            let mut node = Node::new(kind);
            node.on = dice(12) > 0;
            // What came later is not known there, and stays off.
            let old = &kind.info().params[..kind.first_settings()];
            for (v, s) in node.params.iter_mut().zip(old) {
                if dice(2) == 0 {
                    *v = s.value(dice(1000) as f32 / 999.);
                }
            }
            p.add(node).unwrap();
        }
        let count = p.nodes.len();
        for _ in 0..count * 3 {
            let (from, to) = (dice(count), dice(count));
            let (a, b) = (p.nodes[from].kind.info(), p.nodes[to].kind.info());
            if a.outs.is_empty() || b.ins.is_empty() {
                continue;
            }
            let cable = Cable {
                from: p.nodes[from].id,
                output: dice(a.outs.len()) as u8,
                to: p.nodes[to].id,
                input: dice(b.ins.len()) as u8,
                amount: [1., 1., 0.3, -0.7, 2.5][dice(5)],
            };
            if p.nodes[to].kind == Kind::Envelope && dice(4) > 0 {
                continue;
            }
            let _ = p.connect(cable);
        }
        let loose = p.cables.iter().any(|c| {
            let kind = |id| p.node(id).unwrap().kind;
            kind(c.to) == Kind::Envelope && (kind(c.from), c.output) != (Kind::Note, 1)
        });
        let old_space = |n: &&Node| matches!(n.kind, Kind::Delay | Kind::Reverb);
        if loose || !p.active() || p.nodes.iter().filter(old_space).count() > legacy::MAX_SPACES {
            continue;
        }
        let mut events = vec![];
        for _ in 0..12 {
            let at = dice(9000);
            let key = 40 + dice(30) as u8;
            events.push((at, key, 1 + dice(127) as u8));
            events.push((at + dice(3000), key, 0));
        }
        events.sort_by_key(|e| e.0);
        keep(format!("graph {seed}"), &p, true, 14_000, &events, 120);
    }
    std::fs::write(path, serde_json::to_string(&Kept { all }).unwrap()).unwrap();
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
