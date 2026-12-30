// SPDX-License-Identifier: GPL-3.0-or-later
//! Splits into eight chains, what the split of hits and tones does besides
//! that, and the later bands of the equalizer.
use super::{
    super::{
        eq,
        parted::{weights, FLOOR},
        spectral,
        tap::Tap,
    },
    *,
};

/// One part on its own: all other chains silenced.
fn only(m: &Module, part: usize) -> Patch {
    let mut m = m.clone();
    for (i, chain) in m.chains.iter_mut().enumerate() {
        if i != part {
            chain.push(with(Kind::Gain, &[(0, -60.)]));
            chain.push(with(Kind::Gain, &[(0, -60.)]));
        }
    }
    patch(vec![m])
}
/// How far the output is from the input, once it comes.
fn off(m: &Module, x: &[f32]) -> f32 {
    let y = render(&patch(vec![m.clone()]), x);
    let late = m.latency() * 2;
    let worst = y[late..].iter().zip(x).map(|(a, b)| (a - b).abs());
    worst.fold(0f32, f32::max)
}
const OCTAVES: [(&str, f32); 9] = [
    ("Cross 1", 200.),
    ("Cross 2", 400.),
    ("Cross 3", 800.),
    ("Cross 4", 1600.),
    ("Cross 5", 3200.),
    ("Cross 6", 6400.),
    ("Cross 7", 12_800.),
    ("Slope", 0.1),
    ("Window", 3.),
];
/// In the middle of each of the bands between those.
const MIDDLES: [f32; 8] = [
    90., 282.8, 565.7, 1131.4, 2262.7, 4525.5, 9051., 17_000.,
];

#[test]
fn eight_chains_have_a_band_each_and_add_up() {
    let mut m = named(Kind::FreqSplit, &OCTAVES);
    let chains = HOW.0;
    m.params[chains] = 4.;
    assert_eq!((spectral::chains(&m.params), m.chains.len()), (8, 8));
    for (part, hz) in MIDDLES.into_iter().enumerate() {
        for other in 0..8 {
            let level = gain(&only(&m, other), hz);
            let ok = if other == part {
                level.abs() < 0.1
            } else {
                level < -50.
            };
            assert!(ok, "{hz} Hz in part {other}: {level}");
        }
    }
    // With five, the last one has all that lies above the fourth border.
    let mut five = m.clone();
    five.params[chains] = 1.;
    for hz in &MIDDLES[4..] {
        assert!(gain(&only(&five, 4), *hz).abs() < 0.1, "{hz}");
        assert!(gain(&only(&five, 5), *hz) < -50., "{hz}");
    }
    // By turns: sixteen bands, so the ninth is at home in the first chain. Six
    // lie in each half of what Cross 1 to Cross 3 divide, 1/7 octave wide.
    let mut turns = m.clone();
    turns.params[HOW.1] = 3.;
    let band = |n: f32| 200. * 2f32.powf((n - 0.5) / 7.);
    for (n, part) in [(1, 1), (7, 7), (8, 0), (9, 1), (13, 5)] {
        let level = gain(&only(&turns, part), band(n as f32));
        assert!(level > -3., "band {n} in part {part}: {level}");
    }
    let x = noise(20_000);
    for chains in 0..5 {
        for (bands, place, speed) in [(0., 0., 0.), (0., 1.6, 0.), (4., 0.3, -3.)] {
            let mut m = m.clone();
            m.params[HOW.0] = chains as f32;
            m.params[HOW.1..HOW.1 + 3].copy_from_slice(&[bands, place, speed]);
            let worst = off(&m, &x);
            assert!(worst < 4e-6, "{chains} {bands} {place}: {worst}");
        }
    }
    // Moved by one place, each chain has what the one below it had.
    let mut moved = m.clone();
    moved.params[HOW.1 + 1] = 1.;
    for (part, hz) in [(1, 0), (4, 3), (7, 6)].map(|(p, i)| (p - 1, MIDDLES[i + 1])) {
        assert!(gain(&only(&moved, part), hz).abs() < 0.3, "{part} {hz}");
    }
}
/// Where the number of chains is set, and that of the bands.
const HOW: (usize, usize) = (9, 6);

/// Files know nothing of the other chains until something is in them.
#[test]
fn a_split_of_four_is_written_as_it_was() {
    let mut m = Module::new(Kind::FreqSplit);
    let count = |m: &Module, name: &str| {
        let v = serde_json::to_value(m).unwrap();
        v[name].as_array().map_or(0, Vec::len)
    };
    assert_eq!((count(&m, "params"), count(&m, "chains")), (6, 4));
    m.chains[6].push(Module::new(Kind::Gain));
    assert_eq!((count(&m, "params"), count(&m, "chains")), (6, 7));
    let text = serde_json::to_string(&m).unwrap();
    assert_eq!(serde_json::from_str::<Module>(&text).unwrap(), m);
    // What is in a chain that is not used is not heard.
    let x = noise(12_000);
    let mut plain = m.clone();
    plain.chains[6].clear();
    m.chains[6][0].params[0] = 24.;
    assert_eq!(render(&patch(vec![m]), &x), render(&patch(vec![plain]), &x));
}

#[test]
fn each_third_of_the_hearing_has_its_own_say() {
    // By hand, half way in octaves lies the root of the product.
    for (hz, want) in [
        (20., [1., 0., 0.]),
        (200., [1., 0., 0.]),
        (447.2, [0.5, 0.5, 0.]),
        (1000., [0., 1., 0.]),
        (2236.1, [0., 0.5, 0.5]),
        (5000., [0., 0., 1.]),
        (18_000., [0., 0., 1.]),
    ] {
        for (a, b) in weights(hz).into_iter().zip(want) {
            assert!((a - b).abs() < 1e-3, "{hz}: {:?}", weights(hz));
        }
    }
    // All three together do what Balance does.
    let x = noise(12_000);
    let set = |list: &[(&str, f32)]| patch(vec![named(Kind::TransientSplit, list)]);
    let part = |m: Patch| render(&only(&m.modules[0], 0), &x);
    let one = part(set(&[("Balance", 0.4)]));
    let three = part(set(&[
        ("Low sense", 0.4),
        ("Mid sense", 0.4),
        ("High sense", 0.4),
    ]));
    let worst = one.iter().zip(&three).map(|(a, b)| (a - b).abs());
    assert!(worst.fold(0f32, f32::max) < 1e-4);
    // One of them moves its own third.
    let level = |list: &[(&str, f32)], hz: f64| {
        let y = part(set(list));
        let all = (0..40).map(|i| {
            let hz = hz * (0.9 + i as f64 * 0.005);
            tone(&y, hz, 4000..12_000).0.powi(2)
        });
        db(all.sum::<f64>()) / 2.
    };
    for (name, up, stays) in [
        ("Low sense", 150., 8000.),
        ("High sense", 8000., 150.),
    ] {
        let more = level(&[(name, 1.)], up) - level(&[], up);
        let less = level(&[(name, -1.)], up) - level(&[], up);
        let same = level(&[(name, 1.)], stays) - level(&[], stays);
        measure!("{name}: {more:.1} dB up, {less:.1} dB down, {same:.2} dB elsewhere");
        assert!(more > 1.5 && less < -3., "{name} {more} {less}");
        assert!(same.abs() < 0.1, "{name} {same}");
    }
}

#[test]
fn hits_are_seen_early_and_held() {
    // A click every quarter of a second over a soft tone.
    let mut dice = Dice::new(5);
    let x: Vec<f32> = (0..72_000)
        .flat_map(|i| {
            let k = i % 12_000;
            let click = if k < 96 { dice.roll() * 0.8 } else { 0. };
            let tone = (std::f32::consts::TAU * 1000. * i as f32 / 48_000.).sin();
            [click + tone * 0.02; 2]
        })
        .collect();
    let split = |list: &[(&str, f32)]| named(Kind::TransientSplit, list);
    // A window of 1024 moves by 256. By hand: 10 ms are 480 frames, which take
    // two steps, and 50 ms are 2400, which take ten.
    let late = split(&[]).latency();
    assert_eq!(late, 1024 + 4 * 256);
    assert_eq!(split(&[("Look-ahead", 10.)]).latency(), late + 512);
    assert_eq!(split(&[("Look-ahead", 50.)]).latency(), late + 2560);
    // The tone in the chain for the hits, from so long after the click to so
    // long after it, against all of the tone.
    let share = |m: &Module, from: i32, to: i32| {
        let y = render(&only(m, 0), &x);
        let mean = (2..5).map(|n| {
            let at = m.latency() as i32 + n * 12_000;
            tone(&y, 1000., (at + from) as usize..(at + to) as usize).0
        });
        mean.sum::<f64>() / 3. / 0.02
    };
    let plain = split(&[]);
    let held = split(&[("Hold", 100.)]);
    let early = split(&[("Look-ahead", 30.)]);
    // Well behind the click, and well before the next one.
    let (a, b) = (share(&plain, 2400, 3900), share(&held, 2400, 3900));
    measure!("50 to 80 ms after a hit, {a:.2} of a tone goes along, held {b:.2}");
    assert!(a < 0.1 && b > 0.5, "{a} {b}");
    assert!(share(&held, 8000, 10_000) < 0.1);
    let (a, b) = (share(&plain, -1300, -800), share(&early, -1300, -800));
    measure!("22 ms before a hit it is {a:.2}, and {b:.2} looking ahead");
    assert!(a < 0.1 && b > 0.5, "{a} {b}");
    // Whatever is held or seen early, both chains add up to the input.
    for list in [
        &[("Look-ahead", 23.), ("Hold", 80.)][..],
        &[("Hold", 500.), ("Low sense", 1.), ("High sense", -1.)],
        &[("Look-ahead", 50.), ("Window", 0.), ("Sharpness", 1.)],
        &[("Look-ahead", 50.), ("Window", 2.)],
    ] {
        let worst = off(&split(list), &x);
        assert!(worst < 4e-6, "{list:?} {worst}");
    }
}

#[test]
fn the_meter_shows_what_goes_where() {
    let read = |x: &[f32], inside: Vec<Module>| {
        let mut m = Module::new(Kind::TransientSplit);
        m.chains[1] = inside;
        let p = patch(vec![m]);
        let tap = std::sync::Arc::new(Tap::default());
        let mut rack = Rack::new(&p, 120).unwrap();
        rack.watch([(p.modules[0].id, &tap)].into_iter());
        for (i, b) in x.to_vec().chunks_mut(512).enumerate() {
            rack.process(b, i as u64 * 256);
        }
        [0, 1, 2, 3, 4, 5].map(|i| tap.read_level(i) + FLOOR)
    };
    // Half of a full tone lies 6 dB below it, in its own third of the tones.
    for (hz, third) in [(150., 3), (1000., 4), (6000., 5)] {
        let shown = read(&sine(hz, 0.5, 48_000), vec![]);
        for (i, db) in shown.into_iter().enumerate() {
            if i == third {
                assert!((db + 6.).abs() < 0.3, "{hz} {shown:?}");
            } else {
                assert!(db < -30., "{hz} {shown:?}");
            }
        }
    }
    assert_eq!(read(&vec![0.; 40_000], vec![]), [FLOOR; 6]);
}

#[test]
fn the_other_eight_bands_work_as_the_first() {
    let specs = Kind::EqPlus.specs();
    let names = ["Type", "Freq", "Gain", "Q", "Slope", "Channel", "Shape"];
    let mut seen = vec![0; specs.len()];
    for band in 0..eq::ALL {
        for (field, name) in names.iter().enumerate() {
            let n = eq::place(band, field);
            assert_eq!(specs[n].name, format!("{} {name}", band + 1));
            assert_eq!(eq::band_of(n), Some((band, field)));
            seen[n] += 1;
        }
    }
    assert!(seen[..eq::HEAD].iter().all(|n| *n == 0));
    assert!(seen[eq::HEAD..].iter().all(|n| *n == 1));
    assert_eq!((specs.len(), Kind::EqPlus.first()), (4 + 16 * 7, 52));
    let x = noise(6000);
    let sound = |band: usize, set: [f32; 7]| {
        let mut m = Module::new(Kind::EqPlus);
        for (field, v) in set.into_iter().enumerate() {
            m.params[eq::place(band, field)] = v;
        }
        render(&patch(vec![m]), &x)
    };
    for set in [
        [1., 700., 6., 2., 1., 0., 0.],
        [4., 300., 0., 0.71, 5., 3., 0.],
        [3., 5000., -9., 0.5, 1., 1., 0.],
        [0., 900., 4., 0.71, 1., 0., 1.],
    ] {
        let first = sound(0, set);
        assert!(first != x);
        for band in [7, 8, 11, 15] {
            assert_eq!(sound(band, set), first, "{band} {set:?}");
        }
    }
    // By hand: sixteen bells of 1 dB at one place raise it by 16 dB.
    let mut m = Module::new(Kind::EqPlus);
    for band in 0..eq::ALL {
        for (field, v) in [1., 1000., 1., 1., 1., 0., 0.].into_iter().enumerate() {
            m.params[eq::place(band, field)] = v;
        }
    }
    let level = gain(&patch(vec![m]), 1000.);
    assert!((level - 16.).abs() < 0.05, "{level}");
}
