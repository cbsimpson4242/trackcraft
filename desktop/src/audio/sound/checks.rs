// SPDX-License-Identifier: GPL-3.0-or-later
//! Measurements every device of the collection must pass, and those of each
//! family in files of their own.
pub(super) use super::tests::{gain, noise, patch, peak, render, sine, with};
use super::{kit::Dice, *};
use crate::audio::{exact::Exact, io::bay::hardware, same_tests::Again};
use serde::{Deserialize, Serialize};

mod bands;
mod colour;
mod contour;
mod dynamics;
mod echoes;
mod eq;
mod filters;
mod five;
mod forms;
pub(in crate::audio) mod kept;
mod nest;
mod parted;
mod picture;
mod pitch;
mod place;
mod quiet;
mod space;
pub(in crate::audio) mod spaces;
mod spectral;
mod stored;
mod swirl;
mod tools;
mod veil;

/// Every device added since the first rack.
pub(super) fn added() -> impl Iterator<Item = Kind> {
    let first = Kind::ALL.iter().position(|k| *k == Kind::EqPlus).unwrap();
    Kind::ALL[first..]
        .iter()
        .copied()
        // A layer only stands in a container.
        .filter(|k| !matches!(k, Kind::Split | Kind::Layer))
}
/// The first effects that can do more than they once could.
fn deeper() -> impl Iterator<Item = Kind> {
    let all = Kind::ALL.into_iter();
    all.filter(|k| *k as usize <= Kind::Transient as usize)
        .filter(|k| k.specs().iter().any(|s| s.later))
}
/// Print a figure for the report: `cargo test -- --nocapture`.
macro_rules! measure {
    ($($part:tt)*) => { eprintln!("MEASURE {}", format!($($part)*)) };
}
pub(super) use measure;

pub(super) fn db(x: f64) -> f64 {
    20. * x.max(1e-30).log10()
}
/// Response of a linear sound to an impulse, as magnitude by frequency.
/// `len` frames must hold the whole answer.
pub(super) fn spectrum(p: &Patch, len: usize) -> impl Fn(f64) -> f64 {
    let mut x = vec![0.; len * 2];
    x[..2].fill(0.5);
    let y = render(p, &x);
    magnitude(y.chunks_exact(2).map(|f| f[0] * 2.).collect())
}
/// Magnitude of a signal at any frequency, by direct summation.
pub(super) fn magnitude(y: Vec<f32>) -> impl Fn(f64) -> f64 {
    move |hz| {
        let w = std::f64::consts::TAU * hz / RATE as f64;
        let (mut re, mut im) = (0f64, 0f64);
        for (i, v) in y.iter().enumerate() {
            let (s, c) = (w * i as f64).sin_cos();
            re += *v as f64 * c;
            im += *v as f64 * s;
        }
        re.hypot(im)
    }
}
/// Level and phase of one frequency in part of a stereo signal's left side.
pub(super) fn tone(y: &[f32], hz: f64, frames: std::ops::Range<usize>) -> (f64, f64) {
    let (mut re, mut im, mut sum) = (0f64, 0f64, 0f64);
    let n = frames.len() as f64;
    for (j, i) in frames.enumerate() {
        let a = std::f64::consts::TAU * hz * i as f64 / RATE as f64;
        let w = 0.5 - 0.5 * (std::f64::consts::TAU * (j as f64 + 0.5) / n).cos();
        re += y[i * 2] as f64 * a.cos() * w;
        im += y[i * 2] as f64 * a.sin() * w;
        sum += w;
    }
    (2. * re.hypot(im) / sum, re.atan2(im))
}
pub(super) fn rms(v: &[f32]) -> f64 {
    (v.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / v.len().max(1) as f64).sqrt()
}
/// Set parameters by name.
pub(super) fn named(kind: Kind, set: &[(&str, f32)]) -> Module {
    let mut m = Module::new(kind);
    for (name, v) in set {
        let i = kind.specs().iter().position(|s| s.name == *name);
        let i = i.unwrap_or_else(|| panic!("{kind:?} has no {name}"));
        let spec = &kind.specs()[i];
        assert!((spec.min..=spec.max).contains(v), "{kind:?} {name} {v}");
        m.params[i] = *v;
    }
    m
}
pub(super) fn random(kind: Kind, dice: &mut Dice) -> Module {
    let mut m = Module::new(kind);
    for (v, s) in m.params.iter_mut().zip(kind.specs()) {
        // Ends of the range more often than anywhere else.
        let r = dice.roll() * 1.4;
        *v = s.value(r * 0.5 + 0.5);
        if s.stepped() || s.unit == Unit::Switch {
            *v = v.round();
        }
    }
    m
}

/// Noise in bursts, with a tone, for the earlier sounds.
fn earlier_input() -> Vec<f32> {
    let mut seed = 7u32;
    (0..24000 * 2)
        .map(|i| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let burst = if (i / 2) % 6000 < 1500 { 0.5 } else { 0.05 };
            let tone = (((i / 2) * (i % 2 + 1)) as f64 * 0.03).xsin() as f32;
            (seed as i32 as f32 / i32::MAX as f32 + tone) * burst
        })
        .collect()
}
/// The samples that are kept of an earlier sound.
fn earlier(p: &Patch, input: &[f32]) -> Vec<f32> {
    let mut heard = input.to_vec();
    let mut rack = Rack::new(p, 97).unwrap();
    for (i, c) in heard.chunks_mut(512).enumerate() {
        rack.process(c, 1000 + i as u64 * 256);
    }
    heard.into_iter().skip(700).step_by(1337).collect()
}
#[derive(Serialize, Deserialize)]
struct Earlier {
    heard: Vec<f32>,
    patch: serde_json::Value,
}
#[test]
#[ignore = "writes the reference"]
fn write_the_earlier_sounds_again() {
    let Some(mut again) = Again::new() else {
        return;
    };
    let mut all: Vec<Earlier> = serde_json::from_str(include_str!("checks/compat.json")).unwrap();
    let input = earlier_input();
    for (i, entry) in all.iter_mut().enumerate() {
        let p = Patch::from_json(entry.patch.to_string().as_bytes()).unwrap();
        let name = p.module(0).map_or("nothing", |m| m.kind.name());
        let name = format!("earlier {i} {name}");
        again.take(&name, &mut entry.heard, earlier(&p, &input));
    }
    let lines = all.iter().map(|e| serde_json::to_string(e).unwrap());
    let lines: Vec<_> = lines.collect();
    again.write("compat.json", &format!("[\n{}\n]\n", lines.join(",\n")));
}
/// Sounds and samples written by the build before the collection.
#[test]
fn earlier_sounds_open_unchanged_and_sound_the_same() {
    let input = earlier_input();
    let all: Vec<Earlier> = serde_json::from_str(include_str!("checks/compat.json")).unwrap();
    // Four factory sounds, and twenty-two devices in two settings.
    assert_eq!(all.len(), 48);
    for entry in &all {
        let text = entry.patch.to_string();
        let p = Patch::from_json(text.as_bytes()).unwrap();
        // Floats are written in their shortest form, so compare as numbers.
        let again: serde_json::Value = serde_json::from_slice(&p.to_json().unwrap()).unwrap();
        assert_eq!(again, entry.patch, "saved again differently");
        assert_eq!(p.latency(), 0);
        let heard = earlier(&p, &input);
        assert_eq!(heard.len(), entry.heard.len());
        for (i, (got, want)) in heard.iter().zip(&entry.heard).enumerate() {
            assert!(got.to_bits() == want.to_bits(), "{text} {i}: {got} {want}");
        }
    }
}

#[test]
fn added_devices_describe_themselves() {
    for kind in added() {
        let specs = kind.specs();
        assert!(!specs.is_empty() && specs.len() < 256, "{kind:?}");
        assert!(kind.name().chars().count() <= 9, "{}", kind.name());
        for (i, s) in specs.iter().enumerate() {
            assert!(specs[..i].iter().all(|o| o.name != s.name), "{}", s.name);
            if let Unit::Choice(names) = s.unit {
                assert_eq!(s.max as usize + 1, names.len());
                for n in 0..names.len() {
                    assert_eq!(s.show(n as f32), names[n]);
                    assert!(names[n].len() <= 12, "{}", names[n]);
                }
                assert_eq!(s.step(s.max, 1, false), 0.);
                assert_eq!(s.step(0., -1, true), s.max);
            }
            for d in [-1, 1] {
                for fine in [false, true] {
                    let v = s.step(s.default, d, fine);
                    assert!((s.min..=s.max).contains(&v), "{kind:?} {}", s.name);
                }
            }
        }
    }
}

#[test]
fn added_devices_do_not_depend_on_block_size() {
    let x = noise(9000);
    for kind in added().chain(deeper()) {
        let mut p = patch(vec![with(kind, &[])]);
        p.routes = vec![Route {
            source: Source::Lfo1,
            module: 0,
            param: 1,
            depth: 0.3,
        }];
        let whole = render(&p, &x);
        let mut out = x.clone();
        let mut rack = Rack::new(&p, 120).unwrap();
        let (mut at, mut n) = (0, 1);
        while at < 9000 {
            let end = (at + n).min(9000);
            rack.process(&mut out[at * 2..end * 2], at as u64);
            at = end;
            n = n * 7 % 131;
        }
        let worst = whole.iter().zip(&out).map(|(a, b)| (a - b).abs());
        let worst = worst.fold(0f32, f32::max);
        assert!(worst < 1e-5, "{kind:?} {worst}");
    }
}

/// Settings from all over the range, changed while noise runs through.
#[test]
fn added_devices_stay_finite_at_every_extreme() {
    let mut dice = Dice::new(99);
    let mut x = noise(6000);
    x[1000] = f32::MAX;
    x[1001] = f32::NAN;
    x[1002] = f32::NEG_INFINITY;
    for kind in added().chain(deeper()) {
        for _ in 0..if cfg!(debug_assertions) { 4 } else { 24 } {
            let m = random(kind, &mut dice);
            let mut p = patch(vec![m]);
            for param in 0..kind.specs().len().min(MAX_ROUTES) {
                p.routes.push(Route {
                    source: Source::ALL[param % 4],
                    module: 0,
                    param: param as u8,
                    depth: dice.roll(),
                });
            }
            p.lfos[0].clock = Clock::Hz(20.);
            p.random.clock = Clock::Hz(20.);
            p.random.smooth = 0.;
            let mut rack = Rack::new(&p, 97).unwrap();
            let mut y = x.clone();
            for (i, b) in y.chunks_mut(512).enumerate() {
                if i % 3 == 0 {
                    let n = i * 7 % kind.specs().len();
                    let s = &kind.specs()[n];
                    rack.set(0, n, s.value(dice.roll().abs()));
                }
                rack.process(b, i as u64 * 256);
            }
            let bad = y.iter().position(|v| !v.is_finite() || v.abs() > RAIL);
            assert_eq!(bad, None, "{kind:?} {:?}", p.modules[0].params);
        }
    }
}

/// Silence in gives silence out in the end, without denormals on the way.
#[test]
#[cfg_attr(debug_assertions, ignore = "takes minutes unless optimized")]
fn added_devices_fall_silent() {
    for kind in added().filter(|k| !catalog::speaks(*k)) {
        let mut x = noise(48000 * 20);
        x[9600..].fill(0.);
        let y = render(&patch(vec![with(kind, &[])]), &x);
        let end = &y[y.len() - 4800..];
        assert!(peak(end) < 1e-4, "{kind:?} {}", peak(end));
        let odd = y.iter().filter(|v| v.is_subnormal()).count();
        assert_eq!(odd, 0, "{kind:?}");
    }
}

/// The dry signal leaves a device exactly as late as it says.
#[test]
fn stated_latency_holds_for_dry_signal_and_parallel_chains() {
    let mut dice = Dice::new(5);
    for kind in added() {
        // Hardware may take a whole second to answer.
        let x = noise(if hardware(kind) { 70_000 } else { 20_000 });
        for round in 0..4 {
            let mut m = if round == 0 {
                with(kind, &[])
            } else {
                random(kind, &mut dice)
            };
            let late = m.latency();
            assert_eq!(late % TICK, 0, "{kind:?}");
            if catalog::blends(kind) {
                m.params[0] = 0.;
                let y = render(&patch(vec![m.clone()]), &x);
                assert_eq!(y[late * 2..], x[..x.len() - late * 2], "{kind:?}");
            }
            // An empty chain beside it waits as long.
            let mut split = with(Kind::Split, &[]);
            split.routing = Routing::LeftRight;
            split.chains[0] = vec![m];
            let p = patch(vec![split]);
            assert_eq!(p.latency(), late, "{kind:?}");
            let y = render(&p, &x);
            let right = |v: &[f32]| v.iter().skip(1).step_by(2).copied().collect::<Vec<_>>();
            let (y, x) = (right(&y), right(&x));
            if hardware(kind) {
                // Beside silent hardware the other chain is all there is.
                assert_eq!(y[late..], x[..x.len() - late]);
            }
            // Devices may mix the sides, so only silence the first chain.
            if kind == Kind::EqPlus {
                assert_eq!(y[late..], x[..x.len() - late]);
            }
        }
    }
}

/// A bounce, and every other place that brings notes to a track, goes by what
/// a device says. One that hears notes without a word would sound different.
#[test]
fn every_device_that_hears_notes_says_so() {
    let x = noise(12_000);
    let mut dice = Dice::new(77);
    let mut heard = 0;
    for kind in Kind::ALL.iter().copied().filter(|k| *k != Kind::Split) {
        for _ in 0..12 {
            let m = random(kind, &mut dice);
            let p = patch(vec![m.clone()]);
            let play = |notes: &[(u16, u8, u8)]| {
                let mut rack = Rack::new(&p, 120).unwrap();
                let mut y = x.clone();
                for (i, b) in y.chunks_mut(512).enumerate() {
                    if i % 8 == 0 {
                        rack.play(notes);
                    }
                    rack.process(b, i as u64 * 256);
                }
                y
            };
            let same = play(&[]) == play(&[(3, 71, 120), (90, 38, 20)]);
            assert!(same || p.follows(), "{kind:?} {:?}", m.params);
            heard += usize::from(!same);
        }
    }
    assert!(heard > 12, "{heard}");
}

/// The wet signal leaves a device as late as it says, found by comparing it
/// with the input at every distance.
#[test]
fn measured_latency_equals_the_stated_one() {
    let mut dice = Dice::new(21);
    // Dull noise, which every one of these passes nearly unchanged.
    let mut low = [0f32; 2];
    let x: Vec<f32> = (0..30000)
        .flat_map(|_| {
            low[0] += (dice.roll() - low[0]) * 0.3;
            low[1] += (low[0] - low[1]) * 0.3;
            [low[1] * 0.2; 2]
        })
        .collect();
    let effects = [
        // These answer over time and have no one moment to measure.
        Kind::ReverbPlus,
        Kind::Convolver,
        Kind::DelayPlus,
        Kind::DualDelay,
        Kind::PingPong,
        Kind::FourTap,
        Kind::Resonator,
        Kind::Rotary,
        Kind::Vocoder,
        Kind::Tone,
        // Nothing comes back from these without a device to play on. The tests
        // of `io` measure them on one.
        Kind::HardwareFx,
        Kind::HardwareSynth,
        Kind::VoltSynth,
        Kind::Blur,
    ];
    for kind in added().filter(|k| !effects.contains(k)) {
        let mut plain = with(kind, &[]);
        match kind {
            Kind::PitchPlus => plain.params[1] = 0.,
            Kind::Freeze => (plain.params[2], plain.params[4]) = (0., 0.),
            Kind::Amp => plain.params[10] = 0.,
            // Wide open, without a filter and without an echo, what is left is
            // the way through the device.
            Kind::Ladder => (plain.params[1], plain.params[2]) = (20_000., 0.),
            Kind::FilterPair => (plain.params[3], plain.params[10]) = (0., 0.),
            Kind::Comb => plain.params[5] = 0.,
            // The phase turns around the crossovers, so they are kept away
            // from most of the noise.
            Kind::Isolator => (plain.params[6], plain.params[7]) = (40., 12_000.),
            Kind::BandSplit => (plain.params[0], plain.params[1]) = (40., 16_000.),
            Kind::TwoWay => plain.params[0] = 40.,
            Kind::Clipper => (plain.params[2], plain.params[3]) = (40., 16_000.),
            _ => {}
        }
        // Every setting that decides the latency, in every position.
        let last = kind.specs().iter().filter(|s| s.fixed);
        for spec in last {
            let n = kind.specs().iter().position(|s| s == spec).unwrap();
            for v in 0..=spec.max as usize {
                let mut m = plain.clone();
                m.params[n] = v as f32;
                if kind == Kind::Amp && spec.name == "Cabinet" {
                    continue;
                }
                let late = m.latency();
                // Filters that turn the phase lean a few samples to one side.
                let phase = kind.specs().iter().position(|s| s.name == "Phase");
                let near = match (kind, phase.map(|i| m.params[i])) {
                    (Kind::Multiband, Some(0.)) => 24,
                    (Kind::Isolator | Kind::BandSplit | Kind::TwoWay, Some(0.))
                    | (Kind::Clipper, _) => 3,
                    (Kind::Multiband | Kind::Isolator | Kind::BandSplit | Kind::TwoWay, _)
                    | (_, None | Some(0.)) => 1,
                    _ => 8,
                };
                let y = render(&patch(vec![m]), &x);
                let found = |y: &[f32]| -> usize {
                    let same = |d: usize| -> f64 {
                        let pairs = y[d * 2..].iter().step_by(2).zip(x.iter().step_by(2));
                        pairs.take(9000).map(|(a, b)| (a * b) as f64).sum::<f64>()
                    };
                    let from = late.saturating_sub(40);
                    let best = (from..late + 64).max_by(|a, b| same(*a).total_cmp(&same(*b)));
                    best.unwrap()
                };
                let here = found(&y);
                let off = here.abs_diff(late);
                assert!(off <= near, "{kind:?} {} {v}: {off}", spec.name);
                // A device that kept a delay to itself would be found out.
                let more = near + 5;
                let held = [vec![0.; more * 2], y].concat();
                assert_eq!(found(&held), here + more, "{kind:?} {}", spec.name);
            }
        }
    }
}

/// Moving any parameter of a running sound must not click. A click is a jump
/// that holds treble the tone and the settings themselves cannot make.
#[test]
fn live_edits_glide_and_match_a_fresh_build() {
    let x = sine(200., 0.25, 48000);
    let kind = Kind::EqPlus;
    let old = patch(vec![with(kind, &[])]);
    let mut new = old.clone();
    new.modules[0].params[1] = -12.;
    let set = new.changes(&old).unwrap();
    assert_eq!(set, [(0, 1, -12.)]);
    let mut rack = Rack::new(&old, 120).unwrap();
    let mut y = x.clone();
    for (i, b) in y.chunks_mut(512).enumerate() {
        if i == 40 {
            for &(m, p, v) in &set {
                rack.set(m, p, v);
            }
        }
        rack.process(b, i as u64 * 256);
    }
    let steps = y.chunks(2).collect::<Vec<_>>();
    let jump = steps.windows(2).map(|w| (w[0][0] - w[1][0]).abs());
    assert!(jump.fold(0f32, f32::max) < 0.012);
    let fresh = render(&new, &x);
    for (a, b) in y[60000..].iter().zip(&fresh[60000..]) {
        assert_eq!(a, b);
    }
    // Different devices, and fixed settings, need a new rack.
    let mut other = old.clone();
    other.insert(None, Module::new(Kind::Gain)).unwrap();
    assert!(other.changes(&old).is_none() && old.changes(&other).is_none());
    let mut other = old.clone();
    other.macros[0] = 1.;
    assert!(other.changes(&old).is_none());
}

/// Seconds this thread has spent on a processor, whatever else is running.
fn busy() -> f64 {
    #[repr(C)]
    struct Time {
        seconds: i64,
        nanos: i64,
    }
    extern "C" {
        fn clock_gettime(clock: i32, time: *mut Time) -> i32;
    }
    const THREAD: i32 = 3;
    let mut t = Time {
        seconds: 0,
        nanos: 0,
    };
    // SAFETY: the call fills in a live value of the C layout on 64-bit Linux.
    unsafe { clock_gettime(THREAD, &mut t) };
    t.seconds as f64 + t.nanos as f64 * 1e-9
}

/// Every setting that can move while a sound plays is moved a third of its
/// range at once. A step would show as treble that neither the old nor the
/// new setting makes from a low tone.
#[test]
#[cfg_attr(debug_assertions, ignore = "takes minutes unless optimized")]
fn no_parameter_of_any_added_device_steps() {
    let x: Vec<f32> = sine(110., 0.25, 24000);
    // Bends of the wave, which a click multiplies.
    let rough = |y: &[f32]| {
        let left: Vec<f32> = y.iter().step_by(2).copied().collect();
        let bends = left
            .windows(4)
            .map(|w| (w[3] - 3. * w[2] + 3. * w[1] - w[0]).abs());
        bends.fold(0f32, f32::max)
    };
    let skip = [
        // Noise, bands of pitched pulses and new spectra are rough by nature.
        Kind::Tone,
        Kind::Vocoder,
        Kind::Freeze,
    ];
    let mut bad = vec![];
    for kind in added().filter(|k| !skip.contains(k)) {
        let m = with(kind, &[]);
        for (n, spec) in kind.specs().iter().enumerate() {
            // Delays move like tape, which bends the pitch meanwhile.
            let bends = matches!(spec.unit, Unit::Bars) || spec.name.contains("ime");
            if spec.stepped() || bends || catalog::settled(kind, &m.params, n) {
                continue;
            }
            let from = spec.norm(spec.default);
            let to = if from < 0.5 { from + 0.33 } else { from - 0.33 };
            let to = if spec.unit == Unit::Switch {
                1. - from
            } else {
                to
            };
            let to = spec.value(to);
            let mut rack = Rack::new(&patch(vec![m.clone()]), 120).unwrap();
            let mut y = x.clone();
            for (i, b) in y.chunks_mut(512).enumerate() {
                if i == 40 {
                    rack.set(0, n, to);
                }
                rack.process(b, i as u64 * 256);
            }
            let mut new = m.clone();
            new.params[n] = to;
            let settled = |m: &Module| rough(&render(&patch(vec![m.clone()]), &x)[16000..]);
            let usual = settled(&m).max(settled(&new)).max(2e-4);
            let moving = rough(&y[40 * 512..40 * 512 + 16000]);
            if moving > usual * 6. {
                bad.push(format!("{kind:?} {}: {moving:.5} {usual:.5}", spec.name));
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// Processor time for a second of audio, stated for each device.
#[test]
fn added_devices_stay_within_their_budget() {
    let x = noise(48000);
    let mut slow = vec![];
    for kind in added() {
        let p = patch(vec![with(kind, &[])]);
        let mut rack = Rack::new(&p, 120).unwrap();
        // The fastest of a few runs, as other work shares the machine.
        let best = (0..3)
            .map(|round| {
                let mut y = x.clone();
                let start = busy();
                for (i, b) in y.chunks_mut(512).enumerate() {
                    rack.process(b, (round * 48000 + i * 256) as u64);
                }
                busy() - start
            })
            .fold(f64::MAX, f64::min);
        measure!("cpu {:9} {:5.2}% of one core", kind.name(), best * 100.);
        // Unoptimized builds are not what plays.
        if !cfg!(debug_assertions) && best > catalog::budget(kind) {
            slow.push((kind, best));
        }
    }
    assert!(slow.is_empty(), "{slow:?}");
}
