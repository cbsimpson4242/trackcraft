// SPDX-License-Identifier: GPL-3.0-or-later
//! Devices in the loop of a delay that keep the repeats on time.
use super::*;

const LOOPS: [Kind; 5] = [
    Kind::Echo,
    Kind::DelayPlus,
    Kind::DualDelay,
    Kind::PingPong,
    Kind::FourTap,
];
/// All that a repeat meets taken out, one time and one feedback everywhere, and
/// of the four taps only the one that goes round.
fn bare(kind: Kind, ms: f32, back: f32) -> Module {
    let mut m = named(kind, &[("Mix", 1.)]);
    for (v, s) in m.params.iter_mut().zip(kind.specs()) {
        match s.name {
            "Sync" | "Ping-pong" | "Ducking" | "Drive" | "Diffusion" => *v = 0.,
            "Low cut" => *v = 20.,
            "High cut" => *v = 20_000.,
            "1 Level" | "2 Level" | "3 Level" => *v = -60.,
            "4 Level" => *v = 0.,
            n if n.ends_with(" Pan") => *v = 0.,
            n if n.contains("eedback") => *v = back,
            _ if s.unit == Unit::Ms => *v = ms,
            _ => {}
        }
    }
    m
}
fn holding(mut m: Module, back: Vec<Module>) -> Module {
    m.chains = vec![back, vec![]];
    for (i, m) in m.chains.iter_mut().flatten().enumerate() {
        m.id = 50 + i as u16;
    }
    m
}
fn set(m: &mut Module, name: &str, v: f32) {
    let i = m.kind.specs().iter().position(|s| s.name == name);
    m.params[i.unwrap()] = v;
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
/// So many frames later, or sooner if it is below zero.
fn moved(x: &[f32], frames: isize) -> Vec<f32> {
    let get = |i: usize| x.get((i as isize - frames * 2) as usize);
    let at = |i: usize| (i as isize >= frames * 2).then(|| get(i)).flatten();
    (0..x.len()).map(|i| at(i).copied().unwrap_or(0.)).collect()
}

/// A place with nothing in it, or only with devices that are off, costs nothing
/// and changes no bit, whatever the setting says.
#[test]
fn an_empty_loop_changes_no_bit() {
    let mut dice = Dice::new(99);
    let x = burst(12_000, 1., 20_000);
    for kind in LOOPS {
        for _ in 0..4 {
            let m = random(kind, &mut dice);
            let plain = render(&one(m.clone()), &x);
            let off = Module { on: false, ..slow() };
            for timely in [0., 1.] {
                for back in [vec![], vec![off.clone()]] {
                    let mut m = holding(m.clone(), back);
                    set(&mut m, "In time", timely);
                    assert!(!m.held() && m.least_round(Rate::FILE).is_none());
                    assert_eq!(render(&one(m), &x), plain, "{kind:?}");
                }
            }
        }
    }
}

/// Reading what goes round and what is heard at two places is the same as
/// reading it at one, to the bit down to -300 dBFS, as long as a device that
/// changes nothing stands there.
#[test]
fn two_readers_are_one_to_the_bit() {
    let mut dice = Dice::new(4712);
    // So quiet that the limiter of the one and the rail of the other have nothing
    // to do, as some of these loops gain.
    let x = burst(20_000, 0.001, 30_000);
    for kind in LOOPS {
        for turn in 0..if cfg!(debug_assertions) { 4u8 } else { 24 } {
            let mut m = random(kind, &mut dice);
            for (v, s) in m.params.iter_mut().zip(kind.specs()) {
                match s.name {
                    "Mix" => *v = 1.,
                    "Sync" => *v = 0.,
                    "Freeze" => *v = f32::from(turn % 8 == 7),
                    "Reverse" => *v = f32::from(turn % 2),
                    _ if s.name.contains("eedback") => *v = v.min(0.6),
                    _ if s.name.contains("Send back") => *v = v.min(0.2),
                    // The wobble comes up to 6 ms closer.
                    _ if s.unit == Unit::Ms => *v = v.clamp(8., 120.),
                    "In time" => *v = 1.,
                    "Loop boost" => *v *= f32::from(turn % 3 == 0),
                    _ => {}
                }
            }
            let plain = render(&one(m.clone()), &x);
            let same = one(holding(m.clone(), vec![named(Kind::Gain, &[])]));
            assert!(same.modules[0].held());
            let y = render(&same, &x);
            // What the dual delay sends round comes to it in two parts, which the
            // devices get as one. That moves the last bit now and then. And what
            // rings out far below hearing rests at exactly zero a few frames
            // apart, as the two look for that at different places.
            let most = if kind == Kind::DualDelay { 1e-8 } else { 1e-15 };
            let first = y.iter().zip(&plain).position(|(a, b)| (a - b).abs() > most);
            let pair = first.map(|i| (i, y[i], plain[i]));
            assert!(pair.is_none(), "{kind:?} {turn} {pair:?} {m:?}");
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

/// Every repeat against the one made by hand: the input, as often through the
/// device as it went round, and as late as a delay of its own makes it.
#[test]
fn repeats_are_those_of_separate_delays() {
    let x = burst(3000, 0.3, 48_000);
    let filter = named(Kind::Lowpass, &[("Cutoff", 2000.)]);
    let (ms, back) = (120., 0.7f32);
    let round = 5760;
    for (what, device) in [("filter", filter), ("slow", slow())] {
        let late = latency(std::slice::from_ref(&device), Rate::FILE);
        assert_eq!(late > 0, what == "slow");
        for kind in LOOPS {
            let m = holding(bare(kind, ms, back), vec![device.clone()]);
            assert!(m.too_short(120., Rate::FILE).is_none());
            let y = render(&one(m), &x);
            let mut want = vec![0f32; x.len()];
            let mut now = x.clone();
            if kind == Kind::PingPong {
                // Both sides come in on the left.
                for f in now.chunks_exact_mut(2) {
                    (f[0], f[1]) = ((f[0] + f[1]) * 0.5, 0.);
                }
            }
            for k in 1.. {
                now = moved(&now, round);
                if now.iter().all(|x| *x == 0.) {
                    break;
                }
                if kind == Kind::Echo {
                    // Its own two cuts cannot be switched off.
                    let cuts = [(Kind::Lowpass, 20_000.), (Kind::Highpass, 20.)];
                    let cuts = cuts.map(|(k, hz)| {
                        named(k, &[("Cutoff", hz), ("Q", 0.5f32.sqrt())])
                    });
                    now = render(&patch(cuts.to_vec()), &now);
                }
                want.iter_mut().zip(&now).for_each(|(y, x)| *y += x);
                // Once more through the device, which is as late as it says.
                now = render(&one(device.clone()), &now);
                now = moved(&now, -(late as isize));
                now.iter_mut().for_each(|x| *x *= back);
                if kind == Kind::PingPong {
                    now.chunks_exact_mut(2).for_each(|f| f.swap(0, 1));
                }
                assert!(k < 20);
            }
            // What comes back sooner than it was there is cut at the end.
            let end = y.len() - late * 20 - 2000;
            let off = y[..end].iter().zip(&want).map(|(a, b)| (a - b).abs());
            let off = off.fold(0f32, f32::max);
            measure!("{kind:?} with a {what}: {:.1} dB off", db(off as f64));
            assert!(off < 3e-6, "{kind:?} {what}: {off}");
        }
    }
}

/// A time that is too short for the devices is held at the shortest that they
/// allow, and the module says which one that is.
#[test]
fn a_round_is_never_shorter_than_its_devices() {
    for kind in LOOPS {
        for (device, room) in [(named(Kind::Gain, &[]), 20), (slow(), 20)] {
            let late = latency(std::slice::from_ref(&device), Rate::FILE);
            let m = holding(bare(kind, 1., 0.5), vec![device]);
            let least = m.least_round(Rate::FILE).unwrap();
            let frames = (least * 48.).round() as usize;
            assert_eq!(frames, late + room, "{kind:?}");
            // One millisecond is long enough for some.
            let short = (least > 1.).then_some(least);
            assert_eq!(m.too_short(120., Rate::FILE), short);
            let frames = frames.max(48);
            let mut long = m.clone();
            let ms = Kind::specs(kind).iter().zip(&mut long.params);
            let ms = ms.filter(|(s, _)| s.unit == Unit::Ms && s.name.contains("ime"));
            ms.for_each(|(_, v)| *v = least as f32 + 0.1);
            assert_eq!(long.too_short(120., Rate::FILE), None, "{kind:?}");
            // The peaks of the repeats are that far apart.
            let mut x = vec![0.; 48_000];
            x[..2].fill(0.5);
            let y = render(&one(m), &x);
            let side = |ch: usize| y.iter().skip(ch).step_by(2);
            let (l, r) = (side(0), side(1));
            let level: Vec<f32> = l.zip(r).map(|(l, r)| l.abs().max(r.abs())).collect();
            for k in 1..4 {
                let near = &level[k * frames - frames / 2..k * frames + frames / 2];
                let top = near.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1));
                // The cuts of the plain echo move the peak a little.
                let off = top.unwrap().0.abs_diff(frames / 2);
                assert!(off <= k * usize::from(kind == Kind::Echo), "{kind:?} {k}: {off}");
            }
        }
        // With the program's old way there is none.
        let mut old = holding(bare(kind, 1., 0.5), vec![slow()]);
        set(&mut old, "In time", 0.);
        assert_eq!(old.least_round(Rate::FILE), None);
    }
    // Taps that are heard once do not go round and keep their times.
    let mut m = holding(bare(Kind::FourTap, 1., 0.5), vec![slow()]);
    set(&mut m, "4 Time", 500.);
    assert_eq!(m.too_short(120., Rate::FILE), None);
    set(&mut m, "2 Send back", 0.1);
    assert!(m.too_short(120., Rate::FILE).is_some());
}

/// Whatever gains in the loop ends at the limiter behind it, and what is below
/// that goes by untouched.
#[test]
fn a_loop_that_gains_is_held_at_full_scale() {
    for kind in LOOPS {
        let mut m = bare(kind, 100., 1.);
        for (v, s) in m.params.iter_mut().zip(kind.specs()) {
            *v = v.min(s.max);
        }
        let loud = named(Kind::Gain, &[("Gain", 24.)]);
        let x = burst(9600, 0.5, 48_000 * 6);
        let y = render(&one(holding(m, vec![loud])), &x);
        let end = &y[y.len() - 96_000..];
        assert!(rms(end) > 0.05, "{kind:?} {}", rms(end));
        // The cuts of a repeat turn its phase a little.
        assert!(peak(end) < 1.5 * super::super::rounds::CEILING, "{kind:?} {}", peak(end));
    }
}

/// Repeats die down to exactly nothing, with devices that hold a tail of their
/// own as well.
#[test]
fn a_loop_with_devices_comes_to_rest() {
    for kind in LOOPS {
        let devices = vec![named(Kind::Lowpass, &[("Cutoff", 3000.)]), slow()];
        let x = burst(4800, 0.8, 48_000 * 12);
        let y = render(&one(holding(bare(kind, 50., 0.5), devices)), &x);
        let last = y.iter().rposition(|x| *x != 0.).unwrap() / 2;
        measure!("{kind:?} rests after {:.1} s", last as f64 / 48_000.);
        assert!(last < 48_000 * 8, "{kind:?} {last}");
    }
}

/// A project of an older build has no such setting. With devices in the loop it
/// keeps sounding as it did, and is written as it was.
#[test]
fn older_projects_keep_their_loops() {
    let x = burst(4800, 0.3, 24_000);
    for kind in LOOPS {
        let text = |m: &Module| serde_json::to_string(m).unwrap();
        let count = |m: &Module| {
            let v = serde_json::to_value(m).unwrap();
            v["params"].as_array().unwrap().len()
        };
        let at = kind.specs().len() - 1;
        assert_eq!(kind.specs()[at].name, "In time");
        let mut old = holding(bare(kind, 50., 0.5), vec![slow()]);
        set(&mut old, "In time", 0.);
        let written = text(&old);
        assert!(count(&old) < at + 1, "{kind:?}");
        let mut again: Module = serde_json::from_str(&written).unwrap();
        assert_eq!((again.params[at], text(&again)), (0., written));
        assert_eq!(again, old);
        // Its repeats come late by what the device takes, each a little more.
        let late = render(&one(old.clone()), &x);
        set(&mut old, "In time", 1.);
        assert_eq!(count(&old), at + 1, "{kind:?}");
        let back: Module = serde_json::from_str(&text(&old)).unwrap();
        assert_eq!(back, old);
        assert!(render(&one(old.clone()), &x) != late, "{kind:?}");
        // Without anything in the loop nothing is said either way.
        again.chains[0].clear();
        again.tidy();
        assert_eq!((again.params[at], count(&again)), (1., count(&Module::new(kind))));
        let again: Module = serde_json::from_str(&text(&again)).unwrap();
        assert_eq!(again.params[at], 1.);
        // The same when the last device is taken out of a sound.
        let mut p = one(holding(bare(kind, 50., 0.5), vec![slow()]));
        p.modules[0].params[at] = 0.;
        p.remove(1).unwrap();
        assert_eq!(p.modules[0].params[at], 1.);
    }
}
