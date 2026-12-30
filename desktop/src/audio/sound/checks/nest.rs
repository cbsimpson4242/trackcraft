// SPDX-License-Identifier: GPL-3.0-or-later
//! Devices inside of devices.
use super::*;
use crate::audio::sound::nest::{Spot, DEEP};

fn layer(id: u16, set: &[(&str, f32)], inside: Vec<Module>) -> Module {
    Module {
        id,
        chains: vec![inside],
        ..named(Kind::Layer, set)
    }
}
fn id(id: u16, m: Module) -> Module {
    Module { id, ..m }
}
fn holds(kind: Kind, set: &[(&str, f32)], inside: Vec<Module>) -> Module {
    let mut m = named(kind, set);
    m.id = 100;
    m.chains[0] = inside;
    m
}
fn close(a: &[f32], b: &[f32], by: f32, what: &str) {
    assert_eq!(a.len(), b.len());
    for (i, (a, b)) in a.iter().zip(b).enumerate() {
        assert!((a - b).abs() <= by, "{what} {}: {a} {b}", i / 2);
    }
}
fn late(x: &[f32], frames: usize) -> Vec<f32> {
    let mut y = vec![0.; frames * 2];
    y.extend_from_slice(&x[..x.len() - frames * 2]);
    y
}
/// Something that only takes time.
fn slow(n: u16) -> Module {
    id(n, named(Kind::TwoWay, &[("Phase", 1.)]))
}

#[test]
fn empty_sides_give_the_input_back_bit_for_bit() {
    let mut x = noise(6000);
    // Values far apart in size are what rounding is worst with.
    for (i, x) in x.iter_mut().enumerate() {
        *x *= 10f32.powi(-((i as i32 / 7) % 9));
    }
    for kind in [Kind::MidSide, Kind::LeftRight] {
        let plain = render(&patch(vec![with(kind, &[])]), &x);
        let same = |y: &[f32], x: &[f32]| x.iter().zip(y).all(|(a, b)| a.to_bits() == b.to_bits());
        assert!(same(&plain, &x), "{kind:?}");
        // With devices that change nothing, and one of them late.
        let mut m = with(kind, &[]);
        m.chains = vec![vec![id(1, with(Kind::Gain, &[]))]; 2];
        m.chains[1][0].id = 2;
        let y = render(&patch(vec![m.clone()]), &x);
        assert!(x.iter().zip(&y).all(|(a, b)| a == b), "{kind:?}");
        m.chains[1].push(slow(3));
        assert!(m.latency() > 0);
        let y = render(&patch(vec![m.clone()]), &x);
        close(&y, &late(&x, m.latency()), 2e-6, "late");
        // Each side goes where it says.
        m.chains[1] = vec![id(2, with(Kind::Gain, &[(0, -6.)]))];
        m.chains[0] = vec![];
        assert_ne!(render(&patch(vec![m]), &x), x);
    }
}

#[test]
fn two_bands_add_up_to_the_input() {
    let x = noise(12000);
    let linear = with(Kind::TwoWay, &[(2, 1.)]);
    let y = render(&patch(vec![linear.clone()]), &x);
    close(&y, &late(&x, linear.latency()), 1e-6, "linear");
    for slope in 0..3 {
        for hz in [90., 800., 6000.] {
            let p = patch(vec![with(Kind::TwoWay, &[(0, hz), (1, slope as f32)])]);
            let level = spectrum(&p, 8192);
            for f in [40., 200., 800., 2500., 12000.] {
                let off = db(level(f)).abs();
                assert!(
                    off < 0.01,
                    "slope {slope} at {hz}: {f} Hz is off by {off} dB"
                );
            }
        }
        // Each band has its own side of the crossover.
        for band in 0..2 {
            let mut m = with(Kind::TwoWay, &[(1, slope as f32)]);
            m.chains[1 - band] = vec![id(1, with(Kind::Gain, &[(0, -60.)]))];
            m.chains[1 - band].push(id(2, with(Kind::Gain, &[(0, -60.)])));
            let level = spectrum(&patch(vec![m]), 8192);
            let (low, high) = (db(level(80.)), db(level(9000.)));
            assert!((low > -1.) == (band == 0) && (high > -1.) == (band == 1));
            assert!(low.min(high) < -30., "{slope} {band}: {low} {high}");
        }
    }
}

#[test]
fn layers_add_up_with_their_levels() {
    let x = noise(9000);
    let drive = |n| id(n, with(Kind::Drive, &[(1, 12.)]));
    let verb = |n| id(n, with(Kind::Reverb, &[(0, 1.)]));
    let (a, b) = (
        render(&patch(vec![drive(0)]), &x),
        render(&patch(vec![verb(0)]), &x),
    );
    let half = [("Level", -6.0206)];
    let both = holds(
        Kind::Layers,
        &[],
        vec![
            layer(1, &[], vec![drive(2)]),
            layer(3, &half, vec![verb(4)]),
        ],
    );
    let sum: Vec<f32> = a.iter().zip(&b).map(|(a, b)| a + b * 0.5).collect();
    close(&render(&patch(vec![both.clone()]), &x), &sum, 1e-5, "sum");
    // Muted, and beside a solo, a layer is silent. Switched off it is gone.
    for quiet in [
        layer(3, &[("Mute", 1.)], vec![verb(4)]),
        Module {
            on: false,
            ..layer(3, &[], vec![verb(4)])
        },
    ] {
        let mut m = both.clone();
        m.chains[0][1] = quiet;
        assert_eq!(render(&patch(vec![m]), &x), a);
    }
    let mut m = both.clone();
    m.chains[0][0].params[3] = 1.;
    assert_eq!(render(&patch(vec![m]), &x), a);
    // To one side.
    let mut m = both;
    m.chains[0].truncate(1);
    m.chains[0][0].params[1] = 1.;
    let y = render(&patch(vec![m]), &x);
    for (y, x) in y.chunks_exact(2).zip(a.chunks_exact(2)) {
        assert!(y[0].abs() < 1e-6 && (y[1] - x[0] - x[1]).abs() < 1e-6);
    }
}

#[test]
fn parallel_chains_wait_for_the_slowest() {
    let x = noise(20000);
    for kind in [Kind::Layers, Kind::Corners] {
        let mut m = with(kind, &[]);
        m.id = 50;
        if kind == Kind::Layers {
            m.chains[0] = vec![
                layer(1, &[], vec![slow(2), slow(3)]),
                layer(4, &[], vec![]),
                layer(5, &[], vec![slow(6)]),
            ];
        } else {
            m.chains[1] = vec![slow(2), slow(3)];
            m.chains[2] = vec![slow(6)];
        }
        let one = slow(0).latency();
        assert_eq!(m.latency(), one * 2);
        let gain = if kind == Kind::Layers { 3. } else { 1. };
        let y = render(&patch(vec![m]), &x);
        let want: Vec<f32> = late(&x, one * 2).iter().map(|x| x * gain).collect();
        close(&y, &want, 4e-6, kind.name());
    }
}

#[test]
fn a_selector_plays_one_layer_and_goes_over_without_a_click() {
    let x = sine(110., 0.5, 48000);
    let gain = |n, db: f32| id(n, with(Kind::Gain, &[(0, db)]));
    let make = |pick: f32| {
        let all = vec![
            layer(1, &[], vec![gain(2, 0.)]),
            layer(3, &[], vec![gain(4, -6.0206)]),
            layer(5, &[("Level", -60.)], vec![]),
        ];
        patch(vec![holds(
            Kind::Selector,
            &[("Layer", pick), ("Crossfade", 20.)],
            all,
        )])
    };
    assert_eq!(render(&make(1.), &x), x);
    let half: Vec<f32> = x.iter().map(|x| x * 0.5).collect();
    close(&render(&make(2.), &x), &half, 1e-6, "second");
    assert!(render(&make(3.), &x).iter().all(|x| *x == 0.));
    // A number that is too high takes the last one.
    assert_eq!(render(&make(9.), &x), render(&make(3.), &x));
    for block in [64, 512, 700] {
        let mut rack = Rack::new(&make(1.), 120).unwrap();
        let mut y = x.clone();
        for (i, b) in y.chunks_mut(block * 2).enumerate() {
            if i == 4800 / block {
                rack.set(0, 2, 2.);
            }
            rack.process(b, (i * block) as u64);
        }
        assert_eq!(y[..4000], x[..4000]);
        close(&y[20000..], &half[20000..], 1e-6, "after");
        let steps = y.chunks(2).collect::<Vec<_>>();
        let most = steps.windows(2).map(|w| (w[0][0] - w[1][0]).abs());
        let calm = x.chunks(2).collect::<Vec<_>>();
        let calm = calm.windows(2).map(|w| (w[0][0] - w[1][0]).abs());
        let (most, calm) = (most.fold(0f32, f32::max), calm.fold(0f32, f32::max));
        assert!(most < calm * 1.1, "{most} {calm}");
    }
}

#[test]
fn tails_of_a_selector_are_kept_or_cut() {
    let mut x = noise(4800);
    x.resize(48000 * 2, 0.);
    let after = |tails: f32| {
        let verb = id(2, with(Kind::Reverb, &[(0, 1.), (1, 0.9)]));
        let all = vec![layer(1, &[], vec![verb]), layer(3, &[("Mute", 1.)], vec![])];
        let p = patch(vec![holds(Kind::Selector, &[("Tails", tails)], all)]);
        let mut rack = Rack::new(&p, 120).unwrap();
        let mut y = x.clone();
        for (i, b) in y.chunks_mut(512).enumerate() {
            if i == 19 {
                rack.set(0, 2, 2.);
            }
            rack.process(b, i as u64 * 256);
        }
        rms(&y[30000..60000])
    };
    assert_eq!(after(0.), 0.);
    assert!(after(1.) > 1e-3);
}

#[test]
fn a_chain_is_mixed_as_one() {
    let x = noise(9000);
    let inside = vec![
        id(1, with(Kind::Drive, &[(1, 20.)])),
        id(2, with(Kind::Reverb, &[(0, 0.5)])),
    ];
    let wet = render(&patch(inside.clone()), &x);
    let make = |mix: f32| {
        holds(
            Kind::Chain,
            &[("Mix", mix), ("Gain", -6.0206)],
            inside.clone(),
        )
    };
    let half: Vec<f32> = wet.iter().map(|x| x * 0.5).collect();
    close(&render(&patch(vec![make(1.)]), &x), &half, 1e-6, "wet");
    assert_eq!(render(&patch(vec![make(0.)]), &x), x);
    let mean: Vec<f32> = half.iter().zip(&x).map(|(a, b)| (a + b) * 0.5).collect();
    close(&render(&patch(vec![make(0.5)]), &x), &mean, 1e-6, "mix");
}

#[test]
fn a_pad_mixes_its_corners() {
    let x = noise(3000);
    let levels = [0., -6.0206, -12.0412, -18.0618];
    let make = |px: f32, py: f32| {
        let mut m = named(Kind::Corners, &[("X", px), ("Y", py)]);
        for (i, db) in levels.iter().enumerate() {
            m.chains[i] = vec![id(i as u16 + 1, with(Kind::Gain, &[(0, *db)]))];
        }
        patch(vec![m])
    };
    for (i, gain) in [1., 0.5, 0.25, 0.125].into_iter().enumerate() {
        let y = render(&make((i % 2) as f32, (i / 2) as f32), &x);
        let want: Vec<f32> = x.iter().map(|x| x * gain).collect();
        close(&y, &want, 1e-6, "corner");
    }
    let want: Vec<f32> = x.iter().map(|x| x * (1.875 / 4.)).collect();
    close(&render(&make(0.5, 0.5), &x), &want, 1e-6, "middle");
}

const DELAYS: [Kind; 5] = [
    Kind::Echo,
    Kind::DelayPlus,
    Kind::DualDelay,
    Kind::PingPong,
    Kind::FourTap,
];
#[test]
fn echoes_go_round_through_their_devices() {
    let mut x = noise(2000);
    x.resize(60000, 0.);
    for kind in DELAYS {
        let mut m = Module::new(kind);
        for (v, s) in m.params.iter_mut().zip(kind.specs()) {
            match s.name {
                "Sync" => *v = 0.,
                "Time" | "L time" | "R time" | "4 Time" => *v = 90.,
                "1 Time" | "2 Time" | "3 Time" => *v = 60.,
                "Mix" => *v = 1.,
                _ => {}
            }
        }
        let plain = render(&patch(vec![m.clone()]), &x);
        let mut empty = m.clone();
        empty.chains = vec![vec![]; 2];
        assert_eq!(render(&patch(vec![empty]), &x), plain, "{kind:?}");
        // One that changes nothing.
        let mut same = m.clone();
        same.chains = vec![vec![id(1, with(Kind::Gain, &[]))], vec![]];
        close(
            &render(&patch(vec![same.clone()]), &x),
            &plain,
            2e-5,
            kind.name(),
        );
        // Louder there is louder from the second repeat on, in the wet place
        // from the first.
        same.chains[0][0].params[0] = -60.;
        let once = render(&patch(vec![same]), &x);
        assert!(rms(&once[..16000]) > 0.01 * rms(&plain[..16000]));
        assert!(rms(&once[40000..]) < 0.2 * rms(&plain[40000..]), "{kind:?}");
        let mut wet = m;
        wet.chains = vec![vec![], vec![id(1, with(Kind::Gain, &[(0, -6.0206)]))]];
        let half: Vec<f32> = plain.iter().map(|x| x * 0.5).collect();
        close(&render(&patch(vec![wet]), &x), &half, 1e-5, kind.name());
    }
}

#[test]
fn what_is_behind_a_reverb_leaves_the_dry_signal_alone() {
    let x = noise(16000);
    for kind in [Kind::Reverb, Kind::ReverbPlus, Kind::Convolver] {
        let mut m = Module::new(kind);
        m.params[0] = 0.4;
        m.chains = vec![vec![id(1, with(Kind::Gain, &[(0, -60.)])), slow(2)]];
        let late_by = m.latency();
        assert_eq!(late_by, slow(0).latency());
        let y = render(&patch(vec![m]), &x);
        let want: Vec<f32> = late(&x, late_by).iter().map(|x| x * 0.6).collect();
        close(&y, &want, 2e-3, kind.name());
    }
}

#[test]
fn containers_fit_into_each_other_up_to_a_limit() {
    let deep = |kind: Kind, levels: usize| {
        let mut p = Patch {
            enabled: true,
            ..Patch::default()
        };
        p.insert(None, Module::new(Kind::Gain)).unwrap();
        for i in 0..levels {
            if let Err(e) = p.wrap(0, 1, kind) {
                return (p, i, e.to_string());
            }
        }
        (p, levels, String::new())
    };
    let x = noise(2000);
    for (kind, most) in [(Kind::Layers, 8), (Kind::Chain, 16)] {
        let (p, levels, _) = deep(kind, most);
        assert_eq!(levels, most);
        assert!(p.valid());
        close(&render(&p, &x), &x, 1e-6, "deep");
        // The gain is still where it was, so to speak.
        let i = p.index_of(0).unwrap();
        assert_eq!(p.module(i).unwrap().kind, Kind::Gain);
        let (p, levels, why) = deep(kind, most + 1);
        assert_eq!((levels, &*why), (most, DEEP));
        assert!(p.valid());
    }
}

#[test]
fn devices_move_between_levels_and_keep_their_addresses() {
    let mut p = Patch::default();
    for kind in [Kind::Gain, Kind::Drive, Kind::Reverb, Kind::Echo] {
        p.insert(None, Module::new(kind)).unwrap();
    }
    let old = p.clone();
    let kind_of = |p: &Patch, id: u16| p.module(p.index_of(id).unwrap()).unwrap().kind;
    // Drive and reverb into layers.
    let c = p.wrap(1, 2, Kind::Layers).unwrap();
    let home = p.module(c).unwrap().id;
    assert_eq!(p.modules.len(), 3);
    assert_eq!(p.modules[1].chains[0][0].chains[0].len(), 2);
    for id in 0..4 {
        assert_eq!(kind_of(&p, id), old.modules[id as usize].kind);
    }
    let layer = p.modules[1].chains[0][0].id;
    assert_eq!(p.path(p.index_of(2).unwrap()), [(home, 0), (layer, 0)]);
    // The echo gets a layer of its own, the gain goes into the echo.
    let to = Spot {
        home: Some((home, 0)),
        at: 1,
    };
    p.carry(p.index_of(3).unwrap(), to).unwrap();
    assert_eq!(p.modules[1].chains[0].len(), 2);
    let inside = Spot {
        home: Some((3, 0)),
        at: 0,
    };
    p.carry(p.index_of(0).unwrap(), inside).unwrap();
    assert!(p.valid() && p.modules.len() == 1);
    assert_eq!(kind_of(&p, 0), Kind::Gain);
    assert_eq!(p.path(p.index_of(0).unwrap()).len(), 3);
    // Nothing goes into itself, and a refusal changes nothing.
    let before = p.clone();
    assert!(p.carry(p.index_of(3).unwrap(), inside).is_err());
    assert!(p.carry(p.index_of(home).unwrap(), inside).is_err());
    assert_eq!(p, before);
    // Two layers with something in them have no order to go into.
    assert!(p.unwrap(p.index_of(home).unwrap()).is_err());
    // Back out again, and the places of the echo are gone with the gain.
    let top = |at| Spot { home: None, at };
    p.carry(p.index_of(0).unwrap(), top(0)).unwrap();
    p.carry(p.index_of(3).unwrap(), top(2)).unwrap();
    p.unwrap(p.index_of(home).unwrap()).unwrap();
    assert_eq!(p.modules, old.modules);
    // A copy gets addresses of its own, all the way down.
    let mut m = holds(Kind::Layers, &[], vec![layer_of(5), layer_of(6)]);
    m.id = 0;
    let at = p.put(top(1), vec![m]).unwrap();
    assert!(p.valid());
    assert_eq!((at, p.modules.len(), p.len()), (1, 5, 9));
}
fn layer_of(n: u16) -> Module {
    layer(n, &[], vec![id(n + 10, Module::new(Kind::Gain))])
}

/// Whatever the block size, and with macros and modulators at every depth.
#[test]
fn nested_devices_do_not_care_for_the_block_size() {
    let x = noise(12000);
    let mut dice = Dice::new(77);
    for turn in 0..12 {
        let mut p = Patch {
            enabled: true,
            ..Patch::default()
        };
        for _ in 0..5 {
            let kinds: Vec<Kind> = added().filter(|k| !matches!(k, Kind::Tuner)).collect();
            let kind =
                kinds[((dice.roll() + 1.) * 0.5 * kinds.len() as f32) as usize % kinds.len()];
            p.insert(None, random(kind, &mut dice)).unwrap();
        }
        let kinds = [
            Kind::Layers,
            Kind::Corners,
            Kind::Selector,
            Kind::MidSide,
            Kind::TwoWay,
        ];
        for k in 0..4 {
            let at = p.index_of(p.modules[k % 2].id).unwrap();
            p.wrap(at, 1 + k % 2, kinds[(turn + k) % 5]).unwrap();
        }
        for i in 0..p.len() {
            let m = p.module(i).unwrap();
            let (id, n) = (m.id, m.params.len());
            if n > 0 && p.routes.len() < 8 {
                p.routes.push(Route {
                    source: Source::ALL[i % 8],
                    module: id,
                    param: (i % n) as u8,
                    depth: 0.3,
                });
            }
        }
        assert!(p.valid());
        let whole = render(&p, &x);
        assert!(whole.iter().all(|x| x.is_finite()));
        for block in [32, 48, 1024] {
            let mut rack = Rack::new(&p, 120).unwrap();
            let mut y = x.clone();
            for (i, b) in y.chunks_mut(block * 2).enumerate() {
                rack.process(b, (i * block) as u64);
            }
            assert_eq!(y, whole, "{turn} {block}");
        }
    }
}

/// Each note of the track goes through a layer that no other held note has.
#[test]
fn notes_choose_layers_of_effects_that_are_free() {
    let x = noise(48_000);
    // Layers as loud as 1, 1/2, 1/4 and 1/8, so the level tells who is heard.
    let make = |set: &[(&str, f32)], muted: usize| {
        let all = (0..4).map(|i| {
            let set = [
                ("Level", -6.0206 * i as f32),
                ("Mute", f32::from(i == muted)),
            ];
            layer(i as u16 + 1, &set, vec![])
        });
        let mut all_set = vec![("Crossfade", 0.5), ("Layer", 4.)];
        all_set.extend(set);
        patch(vec![holds(Kind::Selector, &all_set, all.collect())])
    };
    // An event every 2,048 frames: keys go down, and come up at velocity zero.
    let played = |p: &Patch, block: usize| {
        let events = [(60, 90), (62, 90), (60, 0), (64, 90), (65, 90), (67, 90), (62, 0), (69, 90)];
        let mut rack = Rack::new(p, 120).unwrap();
        let mut y = x.clone();
        for (i, b) in y.chunks_mut(block * 2).enumerate() {
            let at = i * block;
            if at >= 2048 && at.is_multiple_of(2048) {
                if let Some((key, velocity)) = events.get(at / 2048 - 1) {
                    rack.play(&[(5, *key, *velocity)]);
                }
            }
            rack.process(b, at as u64);
        }
        y
    };
    let layers = |p: &Patch| -> Vec<usize> {
        let y = played(p, 256);
        assert_eq!(y, played(p, 1024), "blocks");
        (0..9)
            .map(|i| {
                let part = (i * 2048 + 1000) * 2..(i * 2048 + 1900) * 2;
                let level = rms(&y[part.clone()]) / rms(&x[part]);
                (-level.log2()).round() as usize
            })
            .collect()
    };
    let (first, next) = (("Free layers", 1.), ("Free layers", 2.));
    // The setting Layer counts until the first note.
    let none = 9;
    assert_eq!(layers(&make(&[], none)), [3; 9]);
    assert_eq!(layers(&make(&[first], none)), [3, 0, 1, 1, 0, 2, 3, 3, 1]);
    assert_eq!(layers(&make(&[next], none)), [3, 0, 1, 1, 2, 3, 0, 0, 1]);
    // Muted layers get none, and two notes fit into the others.
    let two = ("Notes each", 2.);
    assert_eq!(
        layers(&make(&[first, two], 0)),
        [3, 1, 1, 1, 1, 2, 2, 2, 1]
    );
    assert!(make(&[first], none).follows() && !make(&[], none).follows());
}
