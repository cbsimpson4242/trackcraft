// SPDX-License-Identifier: GPL-3.0-or-later
//! Devices in the key of dynamics, one device at a time. Whole mixes, plug-ins
//! and the strips are in `routing/given_tests.rs` and `plugins/keyed_tests.rs`.
use super::{super::keyed, *};

fn keyed_kinds() -> impl Iterator<Item = Kind> {
    let all = Kind::ALL.into_iter().filter(|k| keyed::place(*k).is_some());
    all.filter(|k| *k != Kind::ChannelKey)
}
fn holding(mut m: Module, key: Vec<Module>) -> Module {
    let at = keyed::place(m.kind).unwrap();
    m.chains.resize(m.kind.slots().len(), vec![]);
    m.chains[at] = key;
    for (i, m) in m.chains.iter_mut().flatten().enumerate() {
        m.id = 50 + i as u16;
    }
    m
}
fn one(m: Module) -> Patch {
    patch(vec![m])
}
fn set(m: &mut Module, name: &str, v: f32) {
    let at = m.kind.specs().iter().position(|s| s.name == name);
    m.params[at.unwrap_or_else(|| panic!("{:?} has no {name}", m.kind))] = v;
}
/// As `render`, with a key from elsewhere.
fn by(p: &Patch, x: &[f32], key: &[f32], rate: Rate, block: usize) -> Vec<f32> {
    let mut rack = Rack::at(p, 120, rate).unwrap();
    let mut y = x.to_vec();
    for (i, b) in y.chunks_mut(block * 2).enumerate() {
        rack.hear(&key[i * block * 2..][..b.len()]);
        rack.process(b, (i * block) as u64);
    }
    y
}
/// A filter and something that bends: both remember, and neither takes time.
fn twist() -> Vec<Module> {
    vec![
        named(Kind::Highpass, &[("Cutoff", 700.)]),
        named(Kind::Gain, &[("Gain", 4.)]),
    ]
}
/// Loud and quiet in turns.
fn waves(frames: usize) -> Vec<f32> {
    let n = noise(frames);
    let level = |i: usize| if (i / 2 / 3000).is_multiple_of(2) { 0.9 } else { 0.02 };
    n.iter().enumerate().map(|(i, x)| x * level(i)).collect()
}

/// Every device that measures a key has the place, and what has none says why in
/// the help: these do not follow a level, or have to measure what they hold.
#[test]
fn what_follows_a_level_has_a_place_in_its_key() {
    for kind in Kind::ALL {
        let asks = kind.key_setting().is_some();
        let without = [Kind::Vocoder, Kind::Ladder, Kind::FilterPair].contains(&kind);
        // These only ever listen to their own sound, or to the channel's key.
        let own = [Kind::Compressor, Kind::Gate, Kind::DeEsser, Kind::ChannelKey];
        let more = own.contains(&kind);
        let has = Module::new(kind).minds_key();
        assert_eq!(has, asks && !without || more, "{kind:?}");
    }
}

/// An empty place, or one with nothing but devices that are off, changes no bit,
/// costs nothing and stands in no file.
#[test]
fn an_empty_place_in_the_key_changes_no_bit() {
    let mut dice = Dice::new(2201);
    let x = waves(20_000);
    for kind in keyed_kinds() {
        for turn in 0..6 {
            let mut m = random(kind, &mut dice);
            set(&mut m, "Line up", 0.);
            let plain = render(&one(m.clone()), &x);
            let off = Module { on: false, ..named(Kind::TwoWay, &[("Phase", 1.)]) };
            for line_up in [0., 1.] {
                set(&mut m, "Line up", line_up);
                let m = holding(m.clone(), vec![off.clone()]);
                assert_eq!(m.key_late(Rate::FILE), None);
                assert!(render(&one(m), &x) == plain, "{kind:?} {turn} {line_up}");
            }
        }
        let text = serde_json::to_string(&Module::new(kind)).unwrap();
        assert!(!text.contains("chains"), "{text}");
        let full = holding(Module::new(kind), twist());
        let text = serde_json::to_string(&full).unwrap();
        assert_eq!(serde_json::from_str::<Module>(&text).unwrap(), full);
        let mut gone = full;
        gone.chains.iter_mut().for_each(Vec::clear);
        gone.tidy();
        assert_eq!(gone, Module::new(kind));
    }
}

/// What a device goes by behind devices is, to the bit, what it goes by if the
/// same key comes to it with that done already: for a key from elsewhere and for
/// its own sound, at every rate and in blocks of any length.
#[test]
fn the_key_is_what_its_devices_make_of_it() {
    let mut dice = Dice::new(77);
    let (x, other) = (waves(12_000), waves(14_000)[4000..].to_vec());
    for kind in keyed_kinds() {
        for turn in 0..if cfg!(debug_assertions) { 2 } else { 12 } {
            let mut m = random(kind, &mut dice);
            set(&mut m, "Line up", 0.);
            set(&mut m, "Mix", 1.);
            for rate in [Rate::FILE, Rate::try_from(96_000).unwrap()] {
                for own in [false, true] {
                    let Some((at, on)) = kind.key_setting() else { continue };
                    let key = if own { &x } else { &other };
                    let mut outside = m.clone();
                    outside.params[at] = on;
                    let done = by(&patch(twist()), key, key, rate, 256);
                    let want = by(&one(outside.clone()), &x, &done, rate, 256);
                    let mut here = m.clone();
                    here.params[at] = if own { 0. } else { on };
                    let here = one(holding(here, twist()));
                    assert_eq!(here.latency(), one(outside.clone()).latency());
                    for block in [256, 700, 48] {
                        let got = by(&here, &x, &other, rate, block);
                        let first = got.iter().zip(&want).position(|(a, b)| a != b);
                        assert_eq!(first, None, "{kind:?} {turn} {own} {block}");
                    }
                }
            }
        }
    }
}

/// Worked out by hand. A tone of 100 Hz at full scale with a threshold of -30 dB
/// and a ratio of 4:1 loses three quarters of what is above the threshold. Behind
/// a high-pass that leaves `a` decibels of it, three quarters of `30 + a`.
#[test]
fn a_filter_in_the_key_takes_its_share_out_of_the_gain_reduction() {
    let x = sine(100., 1., 96_000);
    let filters = [
        vec![],
        vec![named(Kind::Gain, &[("Gain", -10.)])],
        vec![named(Kind::Highpass, &[("Cutoff", 200.)])],
        vec![named(Kind::Highpass, &[("Cutoff", 2000.)])],
    ];
    for kind in [Kind::Compressor, Kind::CompPlus] {
        for inside in &filters {
            let a = left(inside, &x);
            let want = -(30. + a).max(0.) * 0.75;
            let mut m = named(kind, &[("Threshold", -30.), ("Ratio", 4.), ("Knee", 0.)]);
            set(&mut m, "Attack", 1.);
            // So slow that it stays at the peaks.
            set(&mut m, "Release", if kind == Kind::Compressor { 1000. } else { 3000. });
            let y = render(&one(holding(m, inside.clone())), &x);
            let got = db(rms(&y[96_000..]) / rms(&x[96_000..]));
            measure!("{kind:?} with {a:.2} dB left in the key: {got:.2} dB, {want:.2} by hand");
            assert!((got - want as f64).abs() < 0.4, "{kind:?} {a}: {got} {want}");
        }
    }
}
/// What devices leave of a tone, in decibels.
fn left(inside: &[Module], x: &[f32]) -> f32 {
    let y = render(&patch(inside.to_vec()), x);
    db(rms(&y[96_000..]) / rms(&x[96_000..])) as f32
}

/// "SC listen" plays the key as it comes out of its devices.
#[test]
fn the_key_is_heard_behind_its_devices() {
    let (x, other) = (sine(300., 0.5, 24_000), waves(24_000));
    for kind in keyed_kinds() {
        let mut m = Module::new(kind);
        set(&mut m, "Mix", 1.);
        set(&mut m, "SC listen", 1.);
        let inside = vec![named(Kind::Gain, &[("Gain", -6.)])];
        let outside = kind.key_setting();
        if let Some((at, on)) = outside {
            m.params[at] = on;
        }
        let key = if outside.is_some() { &other } else { &x };
        let part = amp(-6.);
        let y = by(&one(holding(m, inside)), &x, key, Rate::FILE, 256);
        let want: Vec<f32> = key.iter().map(|x| x * part).collect();
        let (y, want) = (&y[24_000..], &want[24_000..]);
        let off: Vec<f32> = y.iter().zip(want).map(|(a, b)| a - b).collect();
        let (off, all) = (rms(&off) / rms(want), rms(y) / rms(want));
        measure!("{kind:?}: {:.1} dB off, {:.2} dB", db(off), db(all));
        if kind == Kind::DeEsser {
            // It hears the treble alone, of the key as of the sound.
            assert!(all < 0.2, "{kind:?} {all}");
        } else {
            // The cuts at both ends turn the phase a little at their widest.
            assert!(off < 0.2 && (all - 1.).abs() < 0.03, "{kind:?} {off} {all}");
        }
    }
}

/// Devices that need time make the key late and nothing else, or the sound
/// waits for it. Then everything happens when it did, later as a whole.
#[test]
fn a_late_key_is_late_alone_or_the_sound_waits_for_it() {
    let slow = named(Kind::TruePeak, &[("Look-ahead", 3.), ("Ceiling", 0.)]);
    let late = latency(std::slice::from_ref(&slow), Rate::FILE);
    assert!(late > 100);
    // A quiet tone with one loud stretch that begins at once.
    let mut x = vec![0.01; 40_000];
    x[20_000..24_000].fill(0.5);
    let first = |y: &[f32], from: usize| {
        let y: Vec<f32> = y.iter().step_by(2).copied().collect();
        (from..y.len()).find(|i| y[*i] < 0.3 && y[*i] > 0.02)
    };
    for kind in [Kind::Compressor, Kind::CompPlus, Kind::UpDown] {
        let name = if kind == Kind::UpDown { "Down thresh" } else { "Threshold" };
        let mut m = named(kind, &[(name, -40.)]);
        set(&mut m, "Attack", 0.1);
        let plain = first(&render(&one(m.clone()), &x), 10_000).unwrap();
        let m = holding(m, vec![slow.clone()]);
        assert_eq!(m.latency(), 0);
        let ms = late as f64 / 48.;
        assert_eq!(m.key_late(Rate::FILE), Some((ms, false)));
        let at = first(&render(&one(m.clone()), &x), 10_000).unwrap();
        assert!(at.abs_diff(plain + late) < 12, "{kind:?} {at} {plain} {late}");
        let mut lined = m;
        set(&mut lined, "Line up", 1.);
        assert_eq!(lined.latency(), late);
        assert_eq!(lined.key_late(Rate::FILE), Some((ms, true)));
        let at = first(&render(&one(lined), &x), 10_000 + late).unwrap();
        assert!(at.abs_diff(plain + late) < 12, "{kind:?} {at} {plain} {late}");
    }
}

/// Devices in the key come to rest with the sound, and so does what holds them.
#[test]
fn a_key_with_devices_falls_silent() {
    let mut x = waves(4000);
    x.resize(48_000 * 2 * 8, 0.);
    for kind in keyed_kinds() {
        let inside = vec![
            named(Kind::Lowpass, &[("Cutoff", 60.)]),
            named(Kind::Reverb, &[("Size", 0.2)]),
        ];
        let y = render(&one(holding(Module::new(kind), inside)), &x);
        assert!(y[y.len() - 9600..].iter().all(|x| *x == 0.), "{kind:?}");
    }
}

/// The first one that is on counts, and only in the chain of a channel itself.
#[test]
fn one_device_gives_the_strip_its_key() {
    let key = || Module::new(Kind::ChannelKey);
    let mut p = patch(vec![Module::new(Kind::Gain), key(), key()]);
    assert_eq!(p.strip_key(), Some(1));
    p.modules[1].on = false;
    assert_eq!(p.strip_key(), Some(2));
    p.modules[2].on = false;
    assert_eq!(p.strip_key(), None);
    p.modules[2].on = true;
    p.enabled = false;
    assert_eq!(p.strip_key(), None);
    let mut group = Module::new(Kind::Layers);
    group.chains[0] = vec![Module::layer(vec![key()])];
    assert_eq!(patch(vec![group]).strip_key(), None);
    // And it changes nothing of what goes through.
    let x = waves(5000);
    assert!(render(&patch(vec![holding(key(), twist())]), &x) == x);
}
