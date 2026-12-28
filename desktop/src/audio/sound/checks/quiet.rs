// SPDX-License-Identifier: GPL-3.0-or-later
//! What the devices must not do while they run.
use super::*;

/// Neither the devices nor changes to their settings touch the heap, with
/// notes, a side-chain and somebody who watches.
#[test]
fn no_device_allocates_while_it_runs() {
    let mut dice = Dice::new(4711);
    let x = noise(24000);
    for kind in added() {
        for round in 0..3 {
            let m = if round == 0 {
                with(kind, &[])
            } else {
                random(kind, &mut dice)
            };
            let specs = kind.specs();
            let mut rack = Rack::new(&patch(vec![m]), 120).unwrap();
            let tap = Arc::new(tap::Tap::default());
            let all = [(0u16, tap)];
            rack.watch(all.iter().map(|(id, tap)| (*id, tap)));
            let mut y = x.clone();
            let mut set: Vec<(usize, f32)> = vec![];
            for (n, s) in specs.iter().enumerate() {
                set.push((n, s.land(dice.roll().abs())));
            }
            let taken = crate::audio::device_tests::allocations(|| {
                for (i, b) in y.chunks_mut(512).enumerate() {
                    let (n, v) = set[i % set.len()];
                    rack.set(0, n, v);
                    rack.play(&[(3, 40 + (i % 50) as u8, 100)]);
                    rack.hear(b);
                    rack.process(b, i as u64 * 256);
                }
            });
            assert_eq!(taken, 0, "{kind:?}");
        }
    }
}

/// More than thirty-two devices in one sound, which older builds refused.
#[test]
fn sixty_four_devices_run_in_real_time() {
    let kind = |i: usize| [Kind::EqPlus, Kind::Ladder, Kind::Tilt, Kind::Gain][i % 4];
    let mut p = Patch {
        enabled: true,
        ..Patch::default()
    };
    for i in 0..64 {
        p.insert(None, Module::new(kind(i))).unwrap();
    }
    let mut full = p.clone();
    for i in 64..MAX_MODULES {
        full.insert(None, Module::new(kind(i))).unwrap();
    }
    assert_eq!((p.len(), full.len(), MAX_MODULES), (64, 128, 128));
    assert!(p.valid() && full.valid());
    assert!(full.insert(None, Module::new(Kind::Gain)).is_err());
    let back = Patch::from_json(&full.to_json().unwrap()).unwrap();
    assert_eq!(back, full);
    let back = Patch::from_json(&p.to_json().unwrap()).unwrap();
    assert_eq!(back, p);
    let mut rack = Rack::new(&p, 120).unwrap();
    let mut y = noise(48000);
    let start = busy();
    for (i, b) in y.chunks_mut(512).enumerate() {
        rack.process(b, i as u64 * 256);
    }
    let took = busy() - start;
    measure!("64 devices take {:.1}% of one core", took * 100.);
    assert!(cfg!(debug_assertions) || took < 0.7, "{took}");
}
