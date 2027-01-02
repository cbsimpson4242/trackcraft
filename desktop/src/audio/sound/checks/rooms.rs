// SPDX-License-Identifier: GPL-3.0-or-later
//! Devices in the loop of a reverb.
use super::*;

const ROOMS: [Kind; 2] = [Kind::Reverb, Kind::ReverbPlus];

fn holding(mut m: Module, back: Vec<Module>) -> Module {
    m.chains = vec![vec![], back];
    for (i, m) in m.chains.iter_mut().flatten().enumerate() {
        m.id = 50 + i as u16;
    }
    m
}
fn one(m: Module) -> Patch {
    patch(vec![m])
}
/// Something that takes a while and turns no phase: a split in two bands.
fn slow() -> Module {
    named(Kind::TwoWay, &[("Phase", 1.)])
}
fn burst(frames: usize, level: f32, all: usize) -> Vec<f32> {
    let mut x: Vec<f32> = noise(frames).iter().map(|x| x * level).collect();
    x.resize(all * 2, 0.);
    x
}
/// Nothing but the tail, which dies down slowly and evenly.
fn even(kind: Kind) -> Module {
    match kind {
        Kind::Reverb => named(kind, &[("Mix", 1.), ("Size", 1.), ("Damping", 0.)]),
        _ => named(
            kind,
            &[
                ("Mix", 1.),
                ("Decay", 20.),
                ("Damping", 0.),
                ("Bass decay", 1.),
                ("Early", 0.),
                ("Mod depth", 0.),
            ],
        ),
    }
}

/// A place with nothing in it, or only with devices that are off, costs nothing
/// and changes no bit. Files do not mention it.
#[test]
fn an_empty_place_in_the_loop_changes_no_bit() {
    let mut dice = Dice::new(99);
    let x = burst(12_000, 1., 20_000);
    for kind in ROOMS {
        for _ in 0..6 {
            let m = random(kind, &mut dice);
            let plain = render(&one(m.clone()), &x);
            let off = Module { on: false, ..slow() };
            for back in [vec![], vec![off]] {
                let m = holding(m.clone(), back);
                assert!(!m.held() && m.least_round(Rate::FILE).is_none());
                assert_eq!(render(&one(m), &x), plain, "{kind:?}");
            }
        }
        // As the build before had it: one place, and that written alone.
        let mut old = Module::new(kind);
        old.chains = vec![vec![Module { id: 7, ..slow() }]];
        let text = serde_json::to_string(&old).unwrap();
        let new: Module = serde_json::from_str(&text).unwrap();
        assert_eq!(new.chains.len(), 2);
        assert_eq!(serde_json::to_string(&new).unwrap(), text);
        assert!(render(&one(new), &x) == render(&one(old), &x));
        let full = holding(Module::new(kind), vec![slow()]);
        let text = serde_json::to_string(&full).unwrap();
        assert_eq!(serde_json::from_str::<Module>(&text).unwrap(), full);
        let mut gone = full;
        gone.chains[1].clear();
        gone.tidy();
        assert_eq!(gone, Module::new(kind));
    }
}

/// The cut through the loop loses nothing: with a device that changes nothing
/// it is the reverb without any, to the bit.
#[test]
fn a_device_that_does_nothing_changes_no_bit() {
    let mut dice = Dice::new(4712);
    // So quiet that the limiter has nothing to do.
    let x = burst(20_000, 0.02, 40_000);
    for kind in ROOMS {
        for turn in 0..if cfg!(debug_assertions) { 4 } else { 24 } {
            let m = random(kind, &mut dice);
            let plain = render(&one(m.clone()), &x);
            let same = one(holding(m, vec![named(Kind::Gain, &[])]));
            assert!(same.modules[0].held());
            let y = render(&same, &x);
            let first = y.iter().zip(&plain).position(|(a, b)| a != b);
            let pair = first.map(|i| (i, y[i], plain[i]));
            assert!(pair.is_none(), "{kind:?} {turn} {pair:?}");
            for block in [48, 700] {
                let mut rack = Rack::new(&same, 120).unwrap();
                let mut z = x.clone();
                for (i, b) in z.chunks_mut(block * 2).enumerate() {
                    rack.process(b, (i * block) as u64);
                }
                assert!(z == y, "{kind:?} {turn} {block}");
            }
        }
    }
}

/// One that only takes time is given what goes round that much sooner, and what
/// is heard stays as it was.
#[test]
fn the_time_of_a_device_is_hidden_in_the_lines() {
    let x = burst(9600, 0.05, 120_000);
    for kind in ROOMS {
        let late = latency(&[slow()], Rate::FILE);
        let m = holding(even(kind), vec![slow()]);
        assert!(late > 0 && m.latency() == 0);
        let [round, more] = m.round(Rate::FILE).unwrap();
        let plain = render(&one(even(kind)), &x);
        let y = render(&one(m.clone()), &x);
        let off: Vec<f32> = y.iter().zip(&plain).map(|(a, b)| a - b).collect();
        let off = db(rms(&off) / rms(&plain));
        measure!("{kind:?}: {round:.1} ms a round, {more:.1} more for {late} frames, {off:.1} dB");
        if more == 0. {
            assert!(off < -60., "{kind:?} {off}");
        }
        // It dies down as fast in any case, as nothing is lost or added.
        let fall = |y: &[f32]| level(y, 1000., 1.5) - level(y, 1000., 0.7);
        let (a, b) = (fall(&y), fall(&plain));
        assert!((a - b).abs() < 1., "{kind:?} {a} {b}");
    }
}

/// The level of some band at a time, in decibels.
fn level(y: &[f32], hz: f32, from: f64) -> f64 {
    // Three of them, or the bass is heard through a band of treble.
    let band = vec![named(Kind::Bandpass, &[("Cutoff", hz), ("Q", 2.)]); 3];
    let from = (from * 48_000.) as usize * 2;
    db(rms(&render(&patch(band), y)[from..from + 48_000]))
}
/// Whatever a device takes away is taken once in every round. For a device that
/// passes the share `g`, an eighth of the sound is lowered by it in every
/// eighth of a round, which makes `8 * 10 lg(7/8 + g^2/8)` decibels in a whole
/// one: 0.9 for one decibel, and 4.6 where nothing is left. That is how all of the
/// sound begins. What is left in the end is more and more what was on the longest
/// lines, which comes by less often, and no less than if all lines were that long.
fn stated(g: f64) -> f64 {
    80. * (7. / 8. + g * g / 8.).log10()
}
/// How long all lines are together against as many of the longest one.
fn longest(kind: Kind) -> f64 {
    let lines: Vec<f64> = match kind {
        Kind::Reverb => COMBS.map(|n| n as f64).into(),
        _ => crate::audio::sound::space::LENGTHS.map(f64::from).into(),
    };
    let most = lines.iter().cloned().fold(0., f64::max);
    lines.iter().sum::<f64>() / lines.len() as f64 / most
}
#[test]
fn a_tail_darkens_by_what_the_devices_take_in_every_round() {
    let x = burst(9600, 0.05, 48_000 * 5);
    let (from, to) = (1., 3.5);
    let mut wrong = vec![];
    for kind in ROOMS {
        let plain = render(&one(even(kind)), &x);
        let fall = |y: &[f32], hz: f32| level(y, hz, to) - level(y, hz, from);
        let gain = |db: f32| named(Kind::Gain, &[("Gain", db)]);
        let filter = |hz: f32| named(Kind::Lowpass, &[("Cutoff", hz), ("Q", 0.707)]);
        for (what, device, hz, g) in [
            ("-1 dB", gain(-1.), 1000., amp(-1.)),
            ("-6 dB", gain(-6.), 1000., amp(-6.)),
            ("a filter, above", filter(800.), 6000., 0.018),
            ("a filter, below", filter(3000.), 200., 1.),
        ] {
            let m = holding(even(kind), vec![device]);
            let [round, more] = m.round(Rate::FILE).unwrap();
            assert_eq!(more, 0.);
            let rounds = (to - from) * 1000. / round;
            let y = render(&one(m), &x);
            let (got, most) = (fall(&y, hz) - fall(&plain, hz), stated(g as f64) * rounds);
            let least = most * longest(kind);
            measure!("{kind:?} with {what}: {got:.1} dB, {least:.1} to {most:.1} are stated");
            if got < most * 1.02 - 0.5 || got > least * 0.92 + 0.5 {
                wrong.push(format!("{kind:?} {what} {got} {least} {most}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// Whatever gains in the loop ends at the limiter behind it.
#[test]
fn a_reverb_that_gains_is_held_at_full_scale() {
    for kind in ROOMS {
        for (what, device) in [
            ("gain", named(Kind::Gain, &[("Gain", 24.)])),
            ("drive", named(Kind::Drive, &[("Drive", 36.), ("Output", 12.)])),
        ] {
            let x = burst(9600, 0.5, 48_000 * 8);
            let y = render(&one(holding(even(kind), vec![device])), &x);
            let end = &y[y.len() - 96_000..];
            measure!("{kind:?} with {what}: {:.1} dB, peak {:.2}", db(rms(end)), peak(end));
            assert!(rms(end) < 1.5, "{kind:?} {what} {}", rms(end));
            assert!(rms(end) > 0.01 && y.iter().all(|x| x.is_finite()), "{kind:?} {what}");
            let before = peak(&y[y.len() - 48_000 * 6..y.len() - 48_000 * 4]);
            assert!(peak(end) < 8. && peak(end) < before * 1.5, "{kind:?} {what} {}", peak(end));
        }
    }
}

/// Frozen, a reverb goes round without its devices, as the delays do.
#[test]
fn a_frozen_reverb_leaves_its_devices_out() {
    let kind = Kind::ReverbPlus;
    let at = kind.specs().iter().position(|s| s.name == "Freeze").unwrap();
    let fall = |back: Vec<Module>| {
        let mut rack = Rack::new(&one(holding(even(kind), back)), 120).unwrap();
        let mut y = burst(24_000, 0.1, 48_000 * 6);
        for (i, b) in y.chunks_mut(512).enumerate() {
            if i == 90 {
                rack.set(0, at, 1.);
            }
            rack.process(b, i as u64 * 256);
        }
        let (a, b) = (rms(&y[96_000..192_000]), rms(&y[y.len() - 96_000..]));
        assert!(a > 1e-3, "{a}");
        db(b / a)
    };
    let (with, plain) = (fall(vec![named(Kind::Gain, &[("Gain", -60.)])]), fall(vec![]));
    measure!("frozen for four seconds: {with:.2} dB with a device, {plain:.2} without");
    assert!((with - plain).abs() < 1., "{with} {plain}");
}

/// Tails die down to exactly nothing, at every rate.
#[test]
fn a_reverb_with_devices_comes_to_rest() {
    for kind in ROOMS {
        for hz in [44_100, 48_000, 96_000] {
            let rate = Rate::try_from(hz).unwrap();
            let mut m = Module::new(kind);
            m.params[0] = 1.;
            let m = holding(m, vec![named(Kind::Lowpass, &[("Cutoff", 3000.)]), slow()]);
            let mut y = burst(4800, 0.8, hz as usize * 24);
            let mut rack = Rack::at(&one(m), 120, rate).unwrap();
            for (i, b) in y.chunks_mut(512).enumerate() {
                rack.process(b, i as u64 * 256);
            }
            let last = y.iter().rposition(|x| *x != 0.).unwrap() / 2;
            measure!("{kind:?} at {hz} rests after {:.1} s", last as f64 / hz as f64);
            assert!(last < hz as usize * 22, "{kind:?} {last}");
            assert!(y.iter().all(|x| !x.is_subnormal()), "{kind:?}");
        }
    }
}

/// The same room at every rate, as far as its rounds go.
#[test]
fn a_round_takes_as_long_at_every_rate() {
    for kind in ROOMS {
        let m = holding(Module::new(kind), vec![slow()]);
        let at = |hz: u32| m.round(Rate::try_from(hz).unwrap()).unwrap();
        let [usual, more] = at(48_000);
        let usual = usual - more;
        for hz in [44_100, 88_200, 96_000, 192_000] {
            let [round, more] = at(hz);
            let off = (round - more) / usual;
            assert!((off - 1.).abs() < 0.03, "{kind:?} {hz} {round} {more} {usual}");
        }
    }
    assert_eq!(Module::new(Kind::Convolver).round(Rate::FILE), None);
    assert_eq!(Kind::Convolver.slots(), ["Wet"]);
}
