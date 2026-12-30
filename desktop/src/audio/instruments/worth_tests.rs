// SPDX-License-Identifier: GPL-3.0-or-later
//! Free values of slices, and pads with several samples.
use super::{voices::still, *};
use serde_json::to_string;

fn zone() -> Zone {
    let mut z = Zone::new("a".into(), 0, 1_000, 60);
    z.marks = vec![200, 500, 800];
    z
}
#[test]
fn values_stay_with_their_cuts() {
    let mut z = zone();
    let plain = to_string(&z).unwrap();
    assert!(!plain.contains("values"));
    z.set_worth(0, 0, 0.25);
    z.set_worth(2, 1, -0.5);
    z.set_worth(2, 2, 7.);
    let third = [0., -0.5, 1.];
    assert_eq!(z.worth(0), [0.25, 0., 0.]);
    assert_eq!(z.worth(2), third);
    assert_eq!(z.worth(3), [0.; 3]);
    assert!(z.valid());
    // A cut before it moves the slice on, and not its values.
    z.marks.insert(1, 300);
    assert_eq!((z.worth(2), z.worth(3)), ([0.; 3], third));
    // A cut that moves takes them along.
    z.marks[2] = 550;
    z.carry_worth(500, 550);
    assert_eq!(z.worth(3), third);
    // The first slice begins with the zone, even behind a cut.
    z.start = 600;
    assert_eq!(z.worth(0), third);
    z.start = 0;
    let back: Zone = serde_json::from_str(&to_string(&z).unwrap()).unwrap();
    assert_eq!(back, z);
    // Without their cut they are gone, and at zero nothing is stored.
    z.marks.remove(2);
    z.tidy_worth();
    assert_eq!(z.values, [(0, [0.25, 0., 0.])]);
    z.set_worth(0, 0, 0.);
    z.marks = vec![200, 500, 800];
    assert_eq!(to_string(&z).unwrap(), plain);
    // What no slice can have is refused.
    z.values = vec![(0, [1.5, 0., 0.])];
    assert!(!z.valid());
}

fn kit(variants: usize, random: bool) -> Patch {
    let mut p = Patch::new(Kind::Drums);
    for (i, x) in [(0, SAMPLE as f32), (2, 1e9), (3, 100.), (4, 0.)] {
        p.put(pad_place(0, i), x);
    }
    let all: Vec<u16> = (0..variants as u16).collect();
    p.pad_mut(0).play(&all, random);
    p
}
/// The level that each hit has in its middle, where sample `i` has the level
/// `(i + 1) / 10`.
fn hits(p: &Patch, count: u64, seed: u32) -> Vec<usize> {
    const LONG: usize = 2_400;
    let used = p.samples().max().map_or(0, |n| n + 1);
    let flat = |i: u16| Wave::Memory(vec![(i + 1) as f32 / 10.; LONG * 2].into());
    let program = Program::new(p, (0..used).map(flat).collect(), seed, 120).unwrap();
    let mut host = Host::new(program);
    let mut out = vec![];
    for id in 0..count {
        let act = Act::On {
            key: p.base(),
            velocity: 127,
            time: id * 4_800,
            curves: still(),
            carry: Default::default(),
        };
        host.event(&Event {
            at: id * 4_800,
            act,
            channel: 0,
            tag: 0,
            id,
        });
        let mut y = vec![[0f32; 2]; 4_800];
        y.chunks_mut(240).for_each(|b| host.render(b, None));
        out.push(y[1_200][0]);
    }
    let first = out[0];
    let one = hits_level(p, first);
    out.iter().map(|x| (x / one).round() as usize - 1).collect()
}
/// What a level of one tenth comes out as.
fn hits_level(p: &Patch, first: f32) -> f32 {
    match p.pad(0).random {
        // Full velocity and the usual gain change nothing.
        true => 0.1,
        false => first,
    }
}
#[test]
fn variants_of_a_pad_take_turns_or_are_drawn() {
    assert_eq!(hits(&kit(1, false), 4, 1), [0; 4]);
    assert_eq!(hits(&kit(3, false), 7, 1), [0, 1, 2, 0, 1, 2, 0]);
    // Drawn, each about as often, the same again for a seed.
    let p = kit(4, true);
    let drawn = hits(&p, 400, 1);
    assert_eq!(drawn, hits(&p, 400, 1));
    assert_ne!(drawn, hits(&p, 400, 2));
    for i in 0..4 {
        let count = drawn.iter().filter(|x| **x == i).count();
        assert!((60..140).contains(&count), "{i}: {count}");
    }
    // Only turns depend on hits before.
    let program = |p: &Patch| {
        let waves = p.samples().map(|_| Wave::Memory(vec![0.; 8].into()));
        Program::new(p, waves.collect(), 1, 120).unwrap()
    };
    assert!(program(&kit(3, false)).recalls());
    assert!(!program(&p).recalls() && !program(&kit(1, false)).recalls());
}
#[test]
fn variants_of_a_pad_are_kept_and_counted() {
    let one = kit(1, true);
    assert!(!one.pad(0).random, "one sample is not drawn");
    let text = to_string(&one).unwrap();
    assert!(!text.contains("variants") && !text.contains("random"));
    let mut p = kit(3, true);
    let back: Patch = serde_json::from_str(&to_string(&p).unwrap()).unwrap();
    assert_eq!(back, p);
    assert!(p.fits(&[8; 3]) && !p.fits(&[8; 2]));
    p.pad_mut(0).play(&[4, 2, 7], false);
    assert_eq!(p.compact(), [2, 4, 7]);
    assert_eq!(p.pad(0).takes().collect::<Vec<_>>(), [1, 0, 2]);
}
