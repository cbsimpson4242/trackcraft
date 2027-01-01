// SPDX-License-Identifier: GPL-3.0-or-later
//! The same sound at every rate, measured: what every instrument and effect
//! gives at 44.1, 96 and 192 kHz is held against what it gives at 48 kHz. The
//! tables come out with `--nocapture`.
use super::super::{
    exact::Exact,
    instruments::{self, still, Act, Event, Host, Program, Wave},
    pace::worked,
    sound::{self, Module, Patch, Rack},
};
use crate::session::Rate;
use std::f64::consts::TAU;

/// Those that are compared with the rate of files.
const RATES: [usize; 3] = [0, 3, 5];
/// The middles of bands a third of an octave wide, up to where every rate has
/// something to say.
fn bands() -> Vec<f64> {
    (0..27).map(|i| 40. * (i as f64 / 3.).xexp2()).filter(|f| *f < 16_000.).collect()
}
fn db(x: f64) -> f64 {
    20. * x.max(1e-30).xlog10()
}
/// A sound out of many tones, the same at every rate: sixteen in every band.
/// It is played for so many seconds and then stops.
fn choir(rate: Rate, seconds: f64, silence: f64) -> Vec<[f32; 2]> {
    let all: Vec<(f64, f64)> = (0..27 * 16)
        .map(|i| (36. * (i as f64 / 48.).xexp2(), TAU * (i as f64 * 0.618_034).fract()))
        .filter(|t| t.0 < 17_500.)
        .collect();
    let on = (seconds * rate.f64()) as usize;
    let len = on + (silence * rate.f64()) as usize;
    let gain = 0.25 / (all.len() as f64 / 2.).sqrt();
    let mut out = vec![[0.; 2]; len];
    // Turned on by a step for each frame, which stays exact for long enough.
    for (hz, phase) in all {
        let w = TAU * hz / rate.f64();
        let (sin, cos) = (w.xsin(), w.xcos());
        let (mut y, mut x) = (phase.xsin(), phase.xcos());
        for f in out.iter_mut().take(on) {
            let v = (y * gain) as f32;
            f[0] += v;
            f[1] += v;
            (y, x) = (y * cos + x * sin, x * cos - y * sin);
        }
    }
    out
}
/// The energy in each band, by a transform over windows of a second third.
struct Seen {
    bands: Vec<f64>,
    /// The level in each 20 ms.
    course: Vec<f64>,
}
fn look(y: &[[f32; 2]], rate: Rate) -> Seen {
    let step = rate.usize() / 50;
    let level = |part: &[[f32; 2]]| {
        let sum = part.iter().flatten().map(|x| f64::from(*x).powi(2));
        (sum.sum::<f64>() / part.len().max(1) as f64).sqrt()
    };
    let course = y.chunks_exact(step).map(level).collect();
    let power = spectrum(y, rate);
    let width = rate.f64() / ((power.len() - 1) * 2) as f64;
    let sum = |mid: f64| {
        let half = (1f64 / 6.).xexp2();
        let (from, to) = ((mid / half / width) as usize, (mid * half / width) as usize);
        power[from..to.max(from + 1)].iter().sum::<f64>().sqrt()
    };
    Seen {
        bands: bands().into_iter().map(sum).collect(),
        course,
    }
}
/// The power at each frequency of the left and right side together.
fn spectrum(y: &[[f32; 2]], rate: Rate) -> Vec<f64> {
    // Windows of the same time at every rate: a third of a second or so.
    let len = 1 << (14 + rate.fold().trailing_zeros());
    let mut all = vec![0.; len / 2 + 1];
    for at in (0..(y.len().max(len) - len + 1)).step_by(len / 2) {
        for side in 0..2 {
            let mut re = vec![0f64; len];
            let mut im = vec![0f64; len];
            for (i, f) in y.iter().skip(at).take(len).enumerate() {
                let w = 0.5 - 0.5 * (TAU * (i as f64 + 0.5) / len as f64).xcos();
                re[i] = f64::from(f[side]) * w;
            }
            turn(&mut re, &mut im);
            for (k, p) in all.iter_mut().enumerate() {
                *p += (re[k].powi(2) + im[k].powi(2)) / (len as f64).powi(2);
            }
        }
    }
    all
}
/// A plain transform in place, of a length that is a power of two.
fn turn(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    let bits = n.trailing_zeros();
    for i in 0..n {
        let j = i.reverse_bits() >> (usize::BITS - bits);
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let w: Vec<(f64, f64)> = (0..len / 2)
            .map(|k| {
                let a = -TAU * k as f64 / len as f64;
                (a.xcos(), a.xsin())
            })
            .collect();
        for start in (0..n).step_by(len) {
            for (k, (c, s)) in w.iter().enumerate() {
                let (a, b) = (start + k, start + k + len / 2);
                let (x, y) = (re[b] * c - im[b] * s, re[b] * s + im[b] * c);
                (re[b], im[b]) = (re[a] - x, im[a] - y);
                (re[a], im[a]) = (re[a] + x, im[a] + y);
            }
        }
        len *= 2;
    }
}
/// How far apart two are: the level of all, the worst band, and the worst
/// moment, in decibels. Whatever lies 45 dB below the loudest counts as not
/// there.
#[derive(Clone, Copy, Debug)]
struct Apart {
    level: f64,
    band: (f64, f64),
    moment: (f64, f64),
}
fn compare(a: &Seen, b: &Seen) -> Apart {
    let worst = |x: &[f64], y: &[f64], place: &dyn Fn(usize) -> f64| {
        let top = x.iter().chain(y).fold(0f64, |m, v| m.max(*v));
        let floor = top * 10f64.xpowf(-45. / 20.);
        let all = x.iter().zip(y).enumerate();
        let far = all.map(|(i, (p, q))| (db(q.max(floor)) - db(p.max(floor)), place(i)));
        far.fold((0., 0.), |m: (f64, f64), v| if v.0.abs() > m.0.abs() { v } else { m })
    };
    let whole = |s: &Seen| s.bands.iter().map(|x| x * x).sum::<f64>().sqrt();
    let mids = bands();
    Apart {
        level: db(whole(b)) - db(whole(a)),
        band: worst(&a.bands, &b.bands, &|i| mids[i]),
        moment: worst(&a.course, &b.course, &|i| i as f64 / 50.),
    }
}
fn through(p: &Patch, x: &[[f32; 2]], rate: Rate) -> Vec<[f32; 2]> {
    let mut rack = Rack::at(p, 120, rate).unwrap();
    let mut y = x.to_vec();
    for (i, block) in y.chunks_mut(256).enumerate() {
        let flat = block.as_flattened_mut();
        if rack.listens() {
            rack.hear(flat);
        }
        if i == 0 {
            rack.play(&[(3, 50, 100)]);
        }
        rack.process(flat, (i * 256) as u64);
    }
    y
}
fn alone(kind: sound::Kind) -> Patch {
    Patch {
        enabled: true,
        modules: vec![Module::new(kind)],
        ..Default::default()
    }
}

/// How far an effect may be from what it is at 48 kHz, and why where that is
/// more than usual: the level, a band, a moment.
fn room(_kind: sound::Kind) -> (f64, f64, f64) {
    (0.5, 1.5, 3.)
}
#[test]
#[cfg_attr(debug_assertions, ignore = "takes minutes unless optimized")]
fn every_effect_is_the_same_sound_at_every_rate() {
    let base = choir(Rate::FILE, 2., 1.);
    let others = RATES.map(|i| (Rate::ALL[i], choir(Rate::ALL[i], 2., 1.)));
    let mut wrong = vec![];
    for kind in sound::Kind::ALL {
        let p = alone(kind);
        let own = look(&through(&p, &base, Rate::FILE), Rate::FILE);
        for (rate, x) in &others {
            let far = compare(&own, &look(&through(&p, x, *rate), *rate));
            println!(
                "MEASURE effect {:12} {:>9} level {:+6.2} band {:+6.2} at {:6.0} moment {:+6.2} at {:.2}",
                kind.name(), rate.name(), far.level, far.band.0, far.band.1, far.moment.0, far.moment.1
            );
            let (level, band, moment) = room(kind);
            if far.level.abs() > level || far.band.0.abs() > band || far.moment.0.abs() > moment {
                wrong.push(format!("{} at {}: {far:?}", kind.name(), rate.name()));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

fn key(p: &instruments::Patch, rate: Rate, key: u8, seconds: f64) -> Vec<[f32; 2]> {
    let wave = || {
        let tone = |i: usize| ((i / 2) as f64 * TAU * 261.625_565 / 48_000.).xsin() as f32 * 0.5;
        Wave::Memory((0..192_000).map(tone).collect())
    };
    let mut host = Host::new(Program::at_rate(p, vec![wave()], 7, 120, rate).unwrap());
    let mut y = vec![[0.; 2]; (seconds * rate.f64()) as usize];
    let up = (seconds * 0.6 * rate.f64()) as usize / 256;
    for (i, out) in y.chunks_mut(256).enumerate() {
        let act = match i {
            0 => Some(Act::On {
                key,
                velocity: 100,
                time: 0,
                curves: still(),
                carry: Default::default(),
            }),
            _ => (i == up).then_some(Act::Off),
        };
        if let Some(act) = act {
            host.event(&Event {
                at: 0,
                act,
                channel: 0,
                tag: 0,
                id: 0,
            });
        }
        host.render(out, None);
        host.program.finish(out);
    }
    y
}
/// The strongest tone, to a small part of a cent: the place where the spectrum
/// of a long window has its top.
fn pitch(y: &[[f32; 2]], rate: Rate) -> f64 {
    let from = rate.usize() / 4;
    let part = &y[from..from + rate.usize()];
    let at = |hz: f64| {
        let (mut re, mut im) = (0., 0.);
        for (i, f) in part.iter().enumerate() {
            let a = TAU * hz * i as f64 / rate.f64();
            let w = 0.5 - 0.5 * (TAU * (i as f64 + 0.5) / part.len() as f64).xcos();
            re += f64::from(f[0]) * w * a.xcos();
            im += f64::from(f[0]) * w * a.xsin();
        }
        re * re + im * im
    };
    let power = spectrum(part, rate);
    let width = rate.f64() / ((power.len() - 1) * 2) as f64;
    let last = (5_000. / width) as usize;
    let top = (8..last).max_by(|a, b| power[*a].total_cmp(&power[*b])).unwrap();
    let (mut low, mut high) = ((top as f64 - 1.) * width, (top as f64 + 1.) * width);
    for _ in 0..40 {
        let (a, b) = (low + (high - low) / 3., high - (high - low) / 3.);
        if at(a) < at(b) {
            low = a;
        } else {
            high = b;
        }
    }
    (low + high) / 2.
}
/// The first frame with anything in it.
fn first(y: &[[f32; 2]]) -> Option<usize> {
    y.iter().position(|f| f[0].abs().max(f[1].abs()) > 1e-4)
}

#[test]
#[cfg_attr(debug_assertions, ignore = "takes minutes unless optimized")]
fn every_instrument_is_the_same_sound_at_every_rate() {
    let mut wrong = vec![];
    for kind in instruments::Kind::ALL {
        let mut all = vec![("as it comes".to_string(), instruments::Patch::new(kind))];
        all.extend(instruments::factory(kind).into_iter().map(|p| (p.name.clone(), p)));
        for (name, mut p) in all {
            if kind == instruments::Kind::Sampler {
                p.zones = vec![instruments::Zone::new("A".into(), 0, 96_000, 60)];
            }
            let note = match kind {
                instruments::Kind::Drums => p.base(),
                _ => 57,
            };
            let base = key(&p, Rate::FILE, note, 2.5);
            let own = look(&base, Rate::FILE);
            for rate in RATES.map(|i| Rate::ALL[i]) {
                let y = key(&p, rate, note, 2.5);
                let far = compare(&own, &look(&y, rate));
                let cents = 1200. * (pitch(&y, rate) / pitch(&base, Rate::FILE)).xlog2();
                let late = match (first(&base), first(&y)) {
                    (Some(a), Some(b)) => b as f64 / rate.times() - a as f64,
                    (None, None) => 0.,
                    _ => f64::INFINITY,
                };
                println!(
                    "MEASURE instrument {:10} {:22} {:>9} cents {:+7.3} late {:+5.1} level {:+6.2} band {:+6.2} at {:6.0} moment {:+6.2} at {:.2}",
                    format!("{kind:?}"), name, rate.name(), cents, late, far.level, far.band.0,
                    far.band.1, far.moment.0, far.moment.1
                );
                if cents.abs() > 0.5
                    || late.abs() > 16.
                    || far.level.abs() > 0.5
                    || far.band.0.abs() > 2.
                {
                    wrong.push(format!("{kind:?} {name} at {}: {cents} {late} {far:?}", rate.name()));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// What a device takes at 96 kHz, next to 48.
#[test]
#[cfg_attr(debug_assertions, ignore = "only optimized programs are timed")]
fn twice_the_rate_takes_about_twice_the_work() {
    let cost = |make: &mut dyn FnMut(Rate) -> f64| {
        // The best of several, by turns, as other work shares the machine.
        let (mut one, mut two) = (f64::MAX, f64::MAX);
        for _ in 0..7 {
            one = one.min(make(Rate::FILE));
            two = two.min(make(Rate::ALL[3]));
        }
        (one, two / one)
    };
    let mut wrong = vec![];
    let mut tell = |what: String, (one, times): (f64, f64)| {
        println!("MEASURE speed {what:32} {:7.3}% {times:5.2} times", one * 100.);
        if times > 2.3 {
            wrong.push(format!("{what}: {times:.2}"));
        }
    };
    let inputs = [1, 3].map(|i| (Rate::ALL[i], choir(Rate::ALL[i], 1., 0.)));
    for kind in sound::Kind::ALL {
        let p = alone(kind);
        let far = cost(&mut |rate| {
            let x = &inputs.iter().find(|i| i.0 == rate).unwrap().1;
            let mut y = x.clone();
            let mut rack = Rack::at(&p, 120, rate).unwrap();
            let begun = worked();
            for (i, block) in y.chunks_mut(256).enumerate() {
                rack.process(block.as_flattened_mut(), (i * 256) as u64);
            }
            (worked() - begun).as_secs_f64()
        });
        tell(format!("effect {}", kind.name()), far);
    }
    for kind in instruments::Kind::ALL {
        let mut p = instruments::Patch::new(kind);
        if kind == instruments::Kind::Sampler {
            p.zones = vec![instruments::Zone::new("A".into(), 0, 96_000, 60)];
        }
        let far = cost(&mut |rate| {
            let begun = worked();
            key(&p, rate, 57, 1.);
            (worked() - begun).as_secs_f64()
        });
        tell(format!("instrument {kind:?}"), far);
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// What belongs to no overtone of a tone, against all of the sound, in decibels.
/// Counts what lies between 40 Hz and 19 kHz.
fn strays(y: &[[f32; 2]], rate: Rate, hz: f64) -> f64 {
    // The same time at every rate, or nearly.
    let len = 1 << (15 + rate.fold().trailing_zeros());
    let y = &y[y.len() - len..];
    let (mut re, mut im) = (vec![0f64; len], vec![0f64; len]);
    for (i, f) in y.iter().enumerate() {
        // Whatever is six places away is 92 dB down with this window.
        let c = |k: f64| (TAU * k * i as f64 / len as f64).xcos();
        re[i] = f64::from(f[0]) * (0.358_75 - 0.488_29 * c(1.) + 0.141_28 * c(2.) - 0.011_68 * c(3.));
    }
    turn(&mut re, &mut im);
    let width = rate.f64() / len as f64;
    let (mut all, mut bad) = (0., 0.);
    for k in (40. / width) as usize..(19_000. / width) as usize {
        let e = re[k].powi(2) + im[k].powi(2);
        let n = k as f64 * width / hz;
        all += e;
        if n < 0.5 || (n - n.round()).abs() * hz > 7. * width {
            bad += e;
        }
    }
    10. * (bad / all).max(1e-30).xlog10()
}
fn sine(rate: Rate, hz: f64, level: f64) -> Vec<[f32; 2]> {
    let tone = |i: usize| ((TAU * hz * i as f64 / rate.f64()).xsin() * level) as f32;
    (0..rate.usize() * 3 / 2).map(|i| [tone(i); 2]).collect()
}
/// Devices that distort on purpose, each at a setting with much of it.
fn shapers() -> Vec<(String, Patch)> {
    use sound::Kind::*;
    let mut all = vec![];
    let mut add = |name: &str, kind: sound::Kind, set: &[(&str, f32)]| {
        let mut m = Module::new(kind);
        for (name, v) in set {
            let i = kind.specs().iter().position(|s| s.name == *name);
            m.params[i.unwrap_or_else(|| panic!("{kind:?} has no {name}"))] = *v;
        }
        let p = Patch {
            enabled: true,
            modules: vec![m],
            ..Default::default()
        };
        all.push((name.to_string(), p));
    };
    add("drive", Drive, &[]);
    for (n, times) in ["2x", "4x", "8x"].into_iter().enumerate() {
        let set = [("Drive", 18.), ("Oversample", n as f32), ("Output", 0.)];
        add(&format!("saturator {times}"), Saturator, &set);
    }
    add("folder", Folder, &[]);
    add("amplifier", Amp, &[]);
    let set = [("Cutoff", 20_000.), ("Resonance", 0.), ("Shaper", 1.)];
    add("shaper of the ladder", Ladder, &set);
    all
}
/// How much more may fold back than at 48 kHz, in decibels. At 44.1 kHz there is
/// less room above what is heard, so a little more comes back at that rate.
fn more(rate: Rate) -> f64 {
    match rate < Rate::FILE {
        true => 3.,
        false => 0.5,
    }
}
/// Below this nothing is heard of it, and it is the noise of the measurement.
const SILENT: f64 = -85.;

#[test]
#[cfg_attr(debug_assertions, ignore = "takes minutes unless optimized")]
fn no_more_folds_back_than_at_the_rate_of_files() {
    let mut wrong = vec![];
    let mut tell = |what: &str, hz: f64, make: &dyn Fn(Rate) -> Vec<[f32; 2]>| {
        let own = strays(&make(Rate::FILE), Rate::FILE, hz);
        let all = RATES.map(|i| {
            let rate = Rate::ALL[i];
            let got = strays(&make(rate), rate, hz);
            if got > (own + more(rate)).max(SILENT) {
                wrong.push(format!("{what} at {hz} Hz, {}: {got:.1}, not {own:.1}", rate.name()));
            }
            got
        });
        println!("MEASURE strays {what:34} {hz:6.0} Hz: {own:7.1} at 48, {all:7.1?} at 44.1, 96, 192");
    };
    // None of these is a simple part of any rate.
    for hz in [1_009.3, 3_010.7, 5_003.9] {
        for (name, p) in shapers() {
            tell(&name, hz, &|rate| through(&p, &sine(rate, hz, 0.7), rate));
        }
        for (name, p) in oscillators() {
            let near = 69. + 12. * (hz / 440.).xlog2();
            tell(&name, hz, &|rate| held(&p, rate, near));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
const HELD: [(&str, f32); 3] = [
    ("amp_env.attack", 0.),
    ("amp_env.sustain", 100.),
    ("amp_env.velocity", 0.),
];
const OPEN: [(&str, f32); 4] = [
    ("filter.cutoff", 20_000.),
    ("filter.envelope", 0.),
    ("filter.track", 0.),
    ("filter.resonance", 0.),
];
/// Instruments with nothing behind the oscillator that adds or takes away.
fn oscillators() -> Vec<(String, instruments::Patch)> {
    use instruments::Kind::*;
    let plain = |kind| instruments::Patch::new(kind).with(&HELD).with(&OPEN);
    let mut all = vec![];
    for (name, shape) in [("triangle", 100.), ("saw", 200.), ("pulse", 300.)] {
        let p = plain(Polysynth).with(&[("osc1.shape", shape), ("osc1.width", 30.)]);
        all.push((name.to_string(), p));
    }
    let sync = [("osc1.level", 0.), ("osc2.level", 100.), ("osc2.tune", 7.), ("mix.sync", 1.)];
    all.push(("synced saw".into(), plain(Polysynth).with(&sync)));
    for table in [0, 7] {
        let set = [("osc1.table", table as f32), ("osc1.position", 47.)];
        all.push((format!("wavetable {table}"), plain(Wavetable).with(&set)));
    }
    all.push(("operators".into(), instruments::Patch::new(Fm).with(&HELD)));
    all.push(("bent phase".into(), instruments::Patch::new(Phase).with(&HELD)));
    all
}
/// A held note at a pitch between the keys.
fn held(p: &instruments::Patch, rate: Rate, pitch: f64) -> Vec<[f32; 2]> {
    let key = pitch.round();
    let mut curves = still();
    curves[0] = instruments::Curve::flat((pitch - key) as f32);
    let mut host = Host::new(Program::at_rate(p, vec![], 7, 120, rate).unwrap());
    host.event(&Event {
        at: 0,
        act: Act::On {
            key: key as u8,
            velocity: 127,
            time: 0,
            curves,
            carry: Default::default(),
        },
        channel: 0,
        tag: 0,
        id: 0,
    });
    let mut y = vec![[0.; 2]; rate.usize() * 3 / 2];
    for out in y.chunks_mut(256) {
        host.render(out, None);
        host.program.finish(out);
    }
    y
}
