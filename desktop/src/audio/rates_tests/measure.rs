// SPDX-License-Identifier: GPL-3.0-or-later
//! The same sound at every rate, measured: what every instrument and effect
//! gives at 44.1, 96 and 192 kHz is held against what it gives at 48 kHz. The
//! tables come out with `--nocapture`.
use super::super::{
    exact::Exact,
    instruments::{self, still, Act, Event, Host, Program, Wave},
    modular::{self, Engine, Node},
    pace::worked,
    sound::{self, Module, Patch, Rack},
    tail_tests::around,
};
use crate::session::Rate;
use std::{cell::RefCell, collections::HashMap, f64::consts::TAU, rc::Rc};

mod supplied;

/// Those that are compared with the rate of files.
const RATES: [usize; 3] = [0, 3, 5];
/// The middles of bands a third of an octave wide, up to where every rate has
/// something to say.
fn bands() -> Vec<f64> {
    (-2..27).map(|i| 40. * (f64::from(i) / 3.).xexp2()).filter(|f| *f < 16_000.).collect()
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
    /// The level in each 20 ms of what can be heard.
    course: Vec<f64>,
    /// The middle of each 20 ms, which is what a knob is turned by.
    slow: Vec<f64>,
}
fn look(y: &[[f32; 2]], rate: Rate) -> Seen {
    let step = rate.usize() / 50;
    let level = |part: &[[f32; 2]]| {
        let sum = part.iter().flatten().map(|x| f64::from(*x).powi(2));
        (sum.sum::<f64>() / part.len().max(1) as f64).sqrt()
    };
    let course = audible(y, rate).chunks_exact(step).map(level).collect();
    let middle = |part: &[[f32; 2]]| {
        part.iter().map(|f| f64::from(f[0])).sum::<f64>() / part.len() as f64
    };
    let slow = y.chunks_exact(step).map(middle).collect();
    let power = spectrum(y, rate);
    let width = rate.f64() / ((power.len() - 1) * 2) as f64;
    let sum = |mid: f64| {
        // Bands go over into each other, or a tone at the edge of one would
        // count for much or little.
        let third = (1f64 / 3.).xexp2();
        let all = (mid / third / width) as usize..(mid * third / width) as usize + 1;
        let share = |k: usize| {
            let far = (k.max(1) as f64 * width / mid).xlog2().abs() * 3.;
            (far.min(1.) * TAU / 4.).xcos().powi(2)
        };
        let all = all.map(|k| power[k.min(power.len() - 1)] * share(k));
        all.sum::<f64>().sqrt()
    };
    Seen {
        bands: bands().into_iter().map(sum).collect(),
        course,
        slow,
    }
}
/// Without what lies above 19 kHz, where a higher rate has room for more.
fn audible(y: &[[f32; 2]], rate: Rate) -> Vec<[f32; 2]> {
    let len = (y.len() + rate.usize() / 20).next_power_of_two();
    let (mut re, mut im) = (vec![0f64; len], vec![0f64; len]);
    for (i, f) in y.iter().enumerate() {
        (re[i], im[i]) = (f[0].into(), f[1].into());
    }
    turn(&mut re, &mut im);
    for k in 0..len {
        let hz = k.min(len - k) as f64 * rate.f64() / len as f64;
        let share = ((19_000. - hz) / 2_000.).clamp(0., 1.) / len as f64;
        re[k] *= share;
        im[k] *= share;
    }
    // Backwards is forwards with both parts exchanged.
    turn(&mut im, &mut re);
    (0..y.len()).map(|i| [re[i] as f32, im[i] as f32]).collect()
}
/// The power at each frequency of the left and right side together.
fn spectrum(y: &[[f32; 2]], rate: Rate) -> Vec<f64> {
    // Windows of the same time at every rate, a third of a second or so, with
    // nothing behind them up to a length that can be halved again and again.
    let len = 1 << (14 + rate.fold().trailing_zeros());
    let time = f64::from(1 << 14) / 48_000.;
    let span = (time * rate.f64()).round() as usize;
    let windows = ((y.len() as f64 / rate.f64() / time - 1.) * 2. + 1e-6).max(0.) as usize + 1;
    let mut all = vec![0.; len / 2 + 1];
    for n in 0..windows {
        let at = (n as f64 * time / 2. * rate.f64()).round() as usize;
        // Left and right go as one, and the sum of both is what two places far
        // from each other have together.
        let (mut re, mut im) = (vec![0f64; len], vec![0f64; len]);
        for (i, f) in y.iter().skip(at).take(span).enumerate() {
            let w = 0.5 - 0.5 * (TAU * (i as f64 + 0.5) / span as f64).xcos();
            (re[i], im[i]) = (f64::from(f[0]) * w, f64::from(f[1]) * w);
        }
        turn(&mut re, &mut im);
        for (k, p) in all.iter_mut().enumerate() {
            let power = |k: usize| re[k].powi(2) + im[k].powi(2);
            *p += (power(k) + power((len - k) % len)) / 2. / (len as f64 * span as f64);
        }
    }
    all
}
type Turns = Rc<[(f64, f64)]>;
thread_local! {
    /// The turns of each step of the transform, made once.
    static TURNS: RefCell<HashMap<usize, Turns>> = RefCell::default();
}
fn turns(len: usize) -> Turns {
    let turn = |k: usize| {
        let a = -TAU * k as f64 / len as f64;
        (a.xcos(), a.xsin())
    };
    TURNS.with_borrow_mut(|all| all.entry(len).or_insert_with(|| (0..len / 2).map(turn).collect()).clone())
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
        let w = turns(len);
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
    /// What turns a knob is no sound: how far its course is from the other one,
    /// as a share of the farthest it goes.
    slow: Option<(f64, f64)>,
}
/// How far a sound may be from what it is at 48 kHz.
#[derive(Clone, Copy, Debug)]
struct Room {
    /// All of it, a band and a moment, in decibels.
    level: f64,
    band: f64,
    moment: f64,
    /// Poles of the steepest filter in it. All filters that turn with the rate
    /// close a little early below half of it, and the later the higher that is.
    poles: f64,
    /// The same as `band` for what lies below 120 Hz, where a band is only a few
    /// steps of the transform wide.
    low: f64,
}
const ROOM: Room = Room {
    level: 0.5,
    band: 1.5,
    moment: 3.,
    poles: 2.,
    low: 2.,
};
impl Room {
    /// What a low-pass far below loses at 48 kHz in a band, and no longer at a
    /// rate without an end.
    fn early(&self, hz: f64) -> f64 {
        let a = TAU / 2. * hz / Rate::FILE.f64();
        20. * self.poles * (a.xtan() / a).xlog10()
    }
    /// How far beyond the room a band is, if it is.
    fn over(&self, hz: f64, far: f64) -> f64 {
        let least = if hz < 120. { self.low } else { self.band };
        (far - least - self.early(hz)).max(-far - least).max(0.)
    }
}
impl Apart {
    fn far(&self, room: Room) -> bool {
        if let Some((by, _)) = self.slow {
            return by > 0.05;
        }
        self.level.abs() > room.level
            || room.over(self.band.1, self.band.0) > 0.
            || self.moment.0.abs() > room.moment
    }
}
impl std::fmt::Display for Apart {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        if let Some((by, at)) = self.slow {
            return write!(f, "course {:5.2}% at {at:.2}", by * 100.);
        }
        let Self { level, band, moment, .. } = self;
        write!(
            f,
            "level {level:+6.2} band {:+6.2} at {:6.0} moment {:+6.2} at {:.2}",
            band.0, band.1, moment.0, moment.1
        )
    }
}
/// The worst band is the one farthest beyond the room for it, or else the one
/// with the largest difference.
fn compare(a: &Seen, b: &Seen, room: Room) -> Apart {
    compared(a, b, room, false)
}
/// The same, where it may be known that both turn a knob.
fn compared(a: &Seen, b: &Seen, room: Room, knob: bool) -> Apart {
    let all = |x: &[f64], y: &[f64]| -> Vec<f64> {
        let top = x.iter().chain(y).fold(0f64, |m, v| m.max(*v));
        // Nothing below a hundred decibels is a sound at all.
        let floor = (top * 10f64.xpowf(-45. / 20.)).max(1e-5);
        let far = x.iter().zip(y).map(|(p, q)| db(q.max(floor)) - db(p.max(floor)));
        far.collect()
    };
    let whole = |s: &Seen| s.bands.iter().map(|x| x * x).sum::<f64>().sqrt();
    let worst = |all: Vec<(f64, f64)>, by: &dyn Fn(&(f64, f64)) -> f64| {
        all.into_iter().max_by(|a, b| by(a).total_cmp(&by(b))).unwrap()
    };
    let bands = all(&a.bands, &b.bands).into_iter().zip(bands()).collect();
    let moments = all(&a.course, &b.course).into_iter().enumerate();
    let size = |s: &Seen| (s.slow.iter().map(|x| x * x).sum::<f64>() / s.slow.len() as f64).sqrt();
    let knob = knob || whole(a) < 0.3 * size(a) && whole(b) < 0.3 * size(b);
    let slow = knob.then(|| {
        let top = a.slow.iter().fold(1e-5f64, |m, v| m.max(v.abs()));
        let far = a.slow.iter().zip(&b.slow).enumerate();
        let far = far.map(|(i, (p, q))| ((p - q).abs() / top, i as f64 / 50.));
        worst(far.collect(), &|v| v.0)
    });
    Apart {
        level: db(whole(b)) - db(whole(a)),
        band: worst(bands, &|v| room.over(v.1, v.0) * 1e3 + v.0.abs()),
        moment: worst(moments.map(|(i, v)| (v, i as f64 / 50.)).collect(), &|v| v.0.abs()),
        slow,
    }
}
/// Every effect as it comes, and with everything else that can be chosen in it.
fn effects() -> Vec<(String, Patch)> {
    let mut all = vec![];
    for kind in sound::Kind::ALL {
        all.push((kind.name().to_string(), alone(kind)));
        for (i, s) in kind.specs().iter().enumerate() {
            let sound::Unit::Choice(names) = s.unit else {
                continue;
            };
            for (n, name) in names.iter().enumerate().filter(|n| n.0 as f32 != s.default) {
                let mut p = alone(kind);
                p.modules[0].params[i] = n as f32;
                all.push((format!("{} {}: {name}", kind.name(), s.name), p));
            }
        }
    }
    all
}
/// When the sound that goes through an effect ends: not where a step of the
/// comparison does, or one frame would count as much as a whole step.
const ENDS: f64 = 1.99;
fn through(p: &Patch, x: &[[f32; 2]], rate: Rate) -> Vec<[f32; 2]> {
    let mut rack = Rack::at(p, 120, rate).unwrap();
    // The engine makes up for what a device says that it is late.
    let late = rack.latency();
    let mut y = x.to_vec();
    y.resize(x.len() + late, [0.; 2]);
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
    y.split_off(late)
}
fn alone(kind: sound::Kind) -> Patch {
    Patch {
        enabled: true,
        modules: vec![Module::new(kind)],
        ..Default::default()
    }
}

/// The room that something by this name needs, from a list of what the names
/// begin with. The longest one that fits counts.
fn room(all: &[(&str, Room)], name: &str) -> Room {
    let fits = all.iter().filter(|r| name.starts_with(r.0));
    fits.max_by_key(|r| r.0.len()).map_or(ROOM, |r| r.1)
}
/// Effects that need more room than all others, and why.
const EFFECTS: &[(&str, Room)] = &[
    // Each way of turning a wave by a quarter has a phase of its own in the bass,
    // so that the notches are elsewhere at a moment. Over time they pass alike.
    ("Flanger Sweep: Rising", Room { low: 9., band: 6., moment: 8., ..ROOM }),
    ("Flanger Sweep: Falling", Room { low: 9., band: 6., moment: 8., ..ROOM }),
    ("Phaser Sweep: Rising", Room { low: 9., band: 2.5, moment: 8., ..ROOM }),
    ("Phaser Sweep: Falling", Room { low: 9., band: 2.5, moment: 8., ..ROOM }),
    // Its notches in the treble stand a little higher.
    ("Phaser", Room { band: 2.5, ..ROOM }),
    // What folds back from the rate that it makes falls elsewhere where that is
    // no whole part of the engine's.
    ("Crusher", Room { low: 6., band: 3.5, moment: 4.5, ..ROOM }),
    // The end of what the turned wave leaves, 40 dB down.
    ("Freq shift", Room { moment: 4., ..ROOM }),
    // The impulse goes through a filter that waits for nothing, which turns the
    // treble a little against the untouched sound.
    ("Convolver", Room { band: 2.5, ..ROOM }),
    ("Dual echo Blur: Coil", Room { band: 2.5, ..ROOM }),
    // Two filters one behind the other for each band.
    ("Vocoder", Room { poles: 4., band: 2.5, low: 3., ..ROOM }),
    // Noise is as strong at the top as anywhere, so there the same filters make
    // it half a decibel louder as a whole. A tenth more or less is chance.
    ("Vocoder Carrier: Noise", Room { level: 0.8, poles: 4., band: 2.5, low: 3., ..ROOM }),
    ("Twin filt 1 Type: Ladder", Room { poles: 4., ..ROOM }),
    // What goes by chance. A window of other frames catches another moment.
    ("Freeze", Room { band: 2.5, low: 4., ..ROOM }),
    ("Pitch+ Window: 1024", Room { low: 6., ..ROOM }),
    ("Test tone Signal: White", Room { low: 4., ..ROOM }),
    ("Test tone Signal: Pink", Room { low: 4., moment: 7., ..ROOM }),
    // One frame each, which is longer at 44.1 kHz.
    ("Test tone Signal: Clicks", Room { level: 1., band: 9., low: 9., ..ROOM }),
];
#[test]
#[cfg_attr(debug_assertions, ignore = "takes minutes unless optimized")]
fn every_effect_is_the_same_sound_at_every_rate() {
    every_other_effect(0);
}
/// The other half of them, so that two threads share the work.
#[test]
#[cfg_attr(debug_assertions, ignore = "takes minutes unless optimized")]
fn every_second_effect_is_the_same_sound_at_every_rate() {
    every_other_effect(1);
}
fn every_other_effect(from: usize) {
    let base = choir(Rate::FILE, ENDS, 1.01);
    let others = RATES.map(|i| (Rate::ALL[i], choir(Rate::ALL[i], ENDS, 1.01)));
    let mut wrong = vec![];
    for (name, p) in effects().into_iter().skip(from).step_by(2) {
        let room = room(EFFECTS, &name);
        let own = look(&through(&p, &base, Rate::FILE), Rate::FILE);
        for (rate, x) in &others {
            let far = compare(&own, &look(&through(&p, x, *rate), *rate), room);
            println!("MEASURE effect {name:36} {:>9} {far}", rate.name());
            if far.far(room) {
                wrong.push(format!("{name} at {}: {far:?}", rate.name()));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

fn key(p: &instruments::Patch, rate: Rate, key: u8, seconds: f64, seed: u32) -> Vec<[f32; 2]> {
    let wave = || {
        let tone = |i: usize| ((i / 2) as f64 * TAU * 261.625_565 / 48_000.).xsin() as f32 * 0.5;
        Wave::Memory((0..192_000).map(tone).collect())
    };
    let mut host = Host::new(Program::at_rate(p, vec![wave()], seed, 120, rate).unwrap());
    let mut y = vec![[0.; 2]; (seconds * rate.f64()) as usize];
    let up = (seconds * 0.6 * rate.f64()).round() as usize;
    // An event is heard on the frame that is rendered next.
    let on = Act::On {
        key,
        velocity: 100,
        time: 0,
        curves: still(),
        carry: Default::default(),
    };
    let (down, rest) = y.split_at_mut(up);
    for (at, act, part) in [(0, on, down), (up, Act::Off, rest)] {
        host.event(&Event {
            at: at as u64,
            act,
            channel: 0,
            tag: 0,
            id: 0,
        });
        for out in part.chunks_mut(256) {
            host.render(out, None);
            host.program.finish(out);
        }
    }
    y
}
/// The strongest tone, to a small part of a cent: the place where the spectrum
/// of a long window has its top. Near a tone that is known, if there is one.
/// None for noise, which has no such place. Measured over a second that begins
/// after some share of one.
fn pitch(y: &[[f32; 2]], rate: Rate, near: Option<f64>, after: f64) -> Option<f64> {
    let from = (rate.f64() * after) as usize;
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
    let (first, last) = match near {
        Some(hz) => ((hz / width) as usize - 2, (hz / width) as usize + 4),
        None => (8, (5_000. / width) as usize),
    };
    let top = (first.max(1)..last).max_by(|a, b| power[*a].total_cmp(&power[*b])).unwrap();
    let mut around = power[top.saturating_sub(24)..top + 25].to_vec();
    around.sort_by(f64::total_cmp);
    // Several voices that beat have no such place either.
    let beside = |k: usize| k.abs_diff(top) > 3 && power[k] > power[top] / 30.;
    let crowd = (top.saturating_sub(12)..top + 13).any(beside);
    if crowd || power[top] < 300. * around[24] || power[top] < 1e-9 {
        return None;
    }
    let (mut low, mut high) = ((top as f64 - 1.) * width, (top as f64 + 1.) * width);
    for _ in 0..40 {
        let (a, b) = (low + (high - low) / 3., high - (high - low) / 3.);
        if at(a) < at(b) {
            low = a;
        } else {
            high = b;
        }
    }
    let hz = (low + high) / 2.;
    // Other tones close by, which the short window does not tell apart.
    let close = (10..32).flat_map(|d| [-1., 1.].map(|side| hz + side * f64::from(d) / 4.));
    let most = close.map(at).fold(0., f64::max);
    (most < at(hz) / 10.).then_some(hz)
}
/// The first frame that is no silence.
fn first(y: &[[f32; 2]]) -> Option<usize> {
    y.iter().position(|f| *f != [0.; 2])
}
/// Several of them taken together, as noise is another one every time.
fn together(all: Vec<Seen>) -> Seen {
    let mean = |of: &dyn Fn(&Seen) -> &Vec<f64>| {
        let at = |i: usize| all.iter().map(|s| of(s)[i].powi(2)).sum::<f64>() / all.len() as f64;
        (0..of(&all[0]).len()).map(|i| at(i).sqrt()).collect()
    };
    Seen {
        bands: mean(&|s| &s.bands),
        course: mean(&|s| &s.course),
        // What is another one every time has no course.
        slow: vec![0.; all[0].slow.len()],
    }
}

/// Instruments that need more room than all others, and why.
const INSTRUMENTS: &[(&str, Room)] = &[
    // Their overtones are held below half the rate, so a lower one has fewer.
    ("Drum Ringing rim", Room { band: 5.5, ..ROOM }),
    ("Drum Glass tick", Room { band: 2.5, ..ROOM }),
    ("Drum Glass hats", Room { band: 2.5, ..ROOM }),
    ("Drum Beating cymbal", Room { band: 2.5, ..ROOM }),
    // Each frame is bent by the one before, which comes sooner.
    ("Drums Street hammer", Room { band: 3., ..ROOM }),
    // White noise has more above what is heard, and that takes its part of what
    // a limit lets through.
    ("Drum Tin tick", Room { level: 1., ..ROOM }),
];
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
                instruments::Kind::Drums => p.base() + 12,
                _ => 57,
            };
            let many = |rate: Rate, from: u32, to: u32| {
                together((from..to).map(|n| look(&key(&p, rate, note, 2.5, 7 + n * 31), rate)).collect())
            };
            let base = key(&p, Rate::FILE, note, 2.5, 7);
            if first(&base).is_none() {
                // A new kit is empty.
                assert_eq!((kind, name.as_str()), (instruments::Kind::Drums, "as it comes"));
                continue;
            }
            // A few voices a little apart have a top that wanders.
            let tone = pitch(&base, Rate::FILE, None, 0.25).filter(|a| {
                let b = pitch(&base, Rate::FILE, Some(*a), 0.45);
                b.is_some_and(|b| (1200. * (b / a).xlog2()).abs() < 3.)
            });
            let name = format!("{kind:?} {name}");
            let room = room(INSTRUMENTS, &name);
            let own = look(&base, Rate::FILE);
            let mut noisy = None;
            for rate in RATES.map(|i| Rate::ALL[i]) {
                let y = key(&p, rate, note, 2.5, 7);
                let mut far = compare(&own, &look(&y, rate), room);
                let mut strokes = 1;
                if far.far(room) {
                    // By chance or not? Noise is compared over many strokes.
                    strokes = 24;
                    let own = noisy.get_or_insert_with(|| many(Rate::FILE, 0, strokes));
                    far = compare(own, &many(rate, 0, strokes), room);
                }
                let cents = tone.zip(pitch(&y, rate, tone, 0.25)).map(|(a, b)| 1200. * (b / a).xlog2());
                let begins = [first(&base), first(&y)];
                println!(
                    "MEASURE instrument {name:32} {:>9} cents {:>7} begins {:?} {far} of {strokes}",
                    rate.name(),
                    cents.map_or("noise".into(), |c| format!("{c:+.3}")),
                    begins.map(|b| b.unwrap_or(0))
                );
                let late = begins[0].zip(begins[1]).is_none_or(|(a, b)| a.abs_diff(b) > 1);
                if cents.is_some_and(|c| c.abs() > 0.5) || late || far.far(room) {
                    wrong.push(format!("{name} at {}: {cents:?} {begins:?} {far:?}", rate.name()));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Patches and modules that need more room than all others, and why.
const PATCHES: &[(&str, Room)] = &[
    // A burst of noise that rings on: every one is different.
    ("Plucked string", Room { level: 1., band: 4.5, low: 4.5, ..ROOM }),
    ("Struck wood", Room { band: 4., ..ROOM }),
    // White noise into a limit, as with the drum above.
    ("Crack snare", Room { level: 1.5, band: 4., low: 4., ..ROOM }),
    // Blue and violet rise up to half the rate, and bend a little before it.
    ("Colour", Room { level: 1.5, band: 2., low: 3., ..ROOM }),
    // A table with more overtones has less that folds back.
    ("PhaseTable Table: Growl", Room { level: 1., band: 2., ..ROOM }),
    // Reads between two frames, which is no pure delay near half the rate.
    ("Diffuser", Room { level: 1., band: 2.5, ..ROOM }),
    ("Slope", Room { band: 2., ..ROOM }),
    // Notches and edges in the treble stand a little higher.
    ("Slow phaser", Room { band: 2., ..ROOM }),
    ("Phaser", Room { band: 2.5, ..ROOM }),
    ("PassGate", Room { band: 2., ..ROOM }),
    ("PhaseWarp", Room { band: 2., ..ROOM }),
    // A howl that never repeats.
    ("LoopFilter Nature: Rough", Room { band: 2.5, ..ROOM }),
    ("FreqShift", Room { band: 2., moment: 4., low: 3., ..ROOM }),
    // Sound shakes its pitch and its grains here. The more frames there are to
    // jump between, the more of that lies above what is heard.
    ("PitchShift", Room { level: 2., band: 3.5, moment: 6., ..ROOM }),
];
/// Play patches at every rate, each with a note over quiet sound, and give those
/// that are too far from what they are at 48 kHz.
fn patches(all: Vec<(String, modular::Patch)>, slow: bool) -> Vec<String> {
    let quiet = |rate: Rate| -> Vec<_> {
        if slow {
            let wave = |i: usize| {
                let at = TAU * i as f64 / rate.f64();
                ((1.7 * at).xsin() * 0.6 + (4.1 * at).xsin() * 0.4) as f32
            };
            // Not to where it stands still on a whole number.
            return (0..rate.usize() * 12 / 5).map(|i| [wave(i); 2]).collect();
        }
        choir(rate, ENDS, 0.51).into_iter().map(|f| f.map(|x| x * 0.3)).collect()
    };
    let inputs = [1, 0, 3, 5].map(|i| (Rate::ALL[i], quiet(Rate::ALL[i])));
    let mut wrong = vec![];
    for (name, p) in all {
        let sound = |(rate, x): &(Rate, Vec<[f32; 2]>), key: u8, second: u64| {
            let mut engine = Engine::wide(&p, 120, *rate, false).unwrap();
            // Noise goes by the place in the song.
            let from = second * 4 * rate.u64();
            let mut y = x.clone();
            let up = (1.2 * rate.f64()).round() as usize;
            for (i, block) in y.chunks_mut(256).enumerate() {
                let notes: &[_] = match i {
                    0 => &[(0, key, 100)],
                    i if i == up / 256 => &[((up % 256) as u16, key, 0)],
                    _ => &[],
                };
                engine.process(block.as_flattened_mut(), notes, from + (i * 256) as u64);
            }
            look(&y, *rate)
        };
        let room = room(PATCHES, &name);
        let many = |x: &_| together((0..24).map(|n| sound(x, 45 + n, n.into())).collect());
        let own = sound(&inputs[0], 57, 0);
        let mut noisy = None;
        for x in &inputs[1..] {
            let mut far = compared(&own, &sound(x, 57, 0), room, slow);
            let mut notes = 1;
            if far.far(room) && !slow {
                notes = 24;
                far = compare(noisy.get_or_insert_with(|| many(&inputs[0])), &many(x), room);
            }
            let rate = x.0.name();
            println!("MEASURE patch {name:36} {rate:>9} {far} of {notes}");
            if far.far(room) {
                wrong.push(format!("{name} at {rate}: {far:?}"));
            }
        }
    }
    wrong
}
#[test]
#[cfg_attr(debug_assertions, ignore = "takes minutes unless optimized")]
fn every_patch_is_the_same_sound_at_every_rate() {
    let all = modular::PRESETS.iter().enumerate();
    let wrong = patches(all.map(|(i, n)| (n.to_string(), modular::Patch::preset(i))).collect(), false);
    assert!(wrong.is_empty(), "{wrong:#?}");
}
/// Every patch module with something at each input, with each of its choices.
#[test]
#[cfg_attr(debug_assertions, ignore = "takes minutes unless optimized")]
fn every_patch_module_is_the_same_sound_at_every_rate() {
    // What makes or changes sound hears sound, and all else what turns a knob.
    let (mut loud, mut slow) = (vec![], vec![]);
    for &kind in modular::Kind::ALL {
        let info = kind.info();
        let sounds = info.outs.first().is_some_and(|o| o.signal == modular::Signal::Audio);
        let all = if sounds { &mut loud } else { &mut slow };
        let mut add = |name: String, n: Node| {
            let p = around(n).map(|p| p.0);
            all.extend(p.filter(|p| Engine::wide(p, 120, Rate::FILE, false).is_ok()).map(|p| (name, p)));
        };
        add(format!("{kind:?}"), Node::new(kind));
        for (i, s) in info.params.iter().enumerate() {
            // Of many steps that are alike one is enough, and a few of many vowels.
            let further = s.name.split(' ').any(|n| n.parse::<u8>().is_ok_and(|n| n > 1));
            let modular::Unit::Choice(names) = s.unit else {
                continue;
            };
            let all = names.iter().enumerate().step_by(names.len().div_ceil(12));
            for (k, name) in all.filter(|n| !further && n.0 as f32 != s.default) {
                let mut n = Node::new(kind);
                n.params[i] = k as f32;
                add(format!("{kind:?} {}: {name}", s.name), n);
            }
        }
    }
    let mut wrong = patches(loud, false);
    wrong.extend(patches(slow, true));
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Where it fails: between twice the work and four times as much, which is what
/// grows with the square of the rate. Close to two lies what the caches of a
/// machine do with more frames, which is no fault of a device.
const SQUARE: f64 = 3.2;
/// What a device takes at 96 kHz, next to 48. Above 2.3 on a machine with large
/// caches are only the short spaces of the convolver, which need a third size of
/// transform, and what looks at the longest windows, whose transform grows a
/// little faster than they do.
#[test]
#[cfg_attr(debug_assertions, ignore = "only optimized programs are timed")]
fn twice_the_rate_takes_about_twice_the_work() {
    let cost = |make: &mut dyn FnMut(Rate) -> f64| {
        // The best of several, by turns, as other work shares the machine. What
        // would fail is measured for some seconds, which outlasts a disturbance
        // and changes nothing for a device that really takes that much.
        let (mut one, mut two) = (f64::MAX, f64::MAX);
        for n in 0..200 {
            one = one.min(make(Rate::FILE));
            two = two.min(make(Rate::ALL[3]));
            if n >= 4 && two < one * 2.2 || n >= 19 && two < one * SQUARE {
                break;
            }
        }
        (one, two / one)
    };
    let mut wrong = vec![];
    let mut tell = |what: String, (one, times): (f64, f64)| {
        println!("MEASURE speed {what:32} {:7.3}% {times:5.2} times", one * 100.);
        if times > SQUARE {
            wrong.push(format!("{what}: {times:.2}"));
        }
    };
    let inputs = [1, 3].map(|i| (Rate::ALL[i], choir(Rate::ALL[i], 0.5, 0.)));
    for (name, p) in effects() {
        let far = cost(&mut |rate| {
            let x = &inputs.iter().find(|i| i.0 == rate).unwrap().1;
            let mut y = x.clone();
            let mut rack = Rack::at(&p, 120, rate).unwrap();
            let begun = worked();
            for (i, block) in y.chunks_mut(256).enumerate() {
                rack.process(block.as_flattened_mut(), (i * 256) as u64);
            }
            (worked() - begun).as_secs_f64() * 2.
        });
        tell(format!("effect {name}"), far);
    }
    for kind in instruments::Kind::ALL {
        let mut p = instruments::Patch::new(kind);
        if kind == instruments::Kind::Sampler {
            p.zones = vec![instruments::Zone::new("A".into(), 0, 96_000, 60)];
        }
        let far = cost(&mut |rate| {
            let begun = worked();
            key(&p, rate, 57, 1., 7);
            (worked() - begun).as_secs_f64()
        });
        tell(format!("instrument {kind:?}"), far);
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// What belongs to no overtone of a tone, against all of the sound, in decibels.
/// Counts what lies between 40 Hz and some frequency.
fn strays(y: &[[f32; 2]], rate: Rate, hz: f64, top: f64) -> f64 {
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
    for k in (40. / width) as usize..(top / width) as usize {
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
/// Below this nothing is heard of it, and it is the noise of the measurement.
const SILENT: f64 = -85.;
/// Up to where it is counted.
const TOP: f64 = 19_000.;

#[test]
#[cfg_attr(debug_assertions, ignore = "takes minutes unless optimized")]
fn no_more_folds_back_than_at_the_rate_of_files() {
    let mut wrong = vec![];
    let mut tell = |what: &str, hz: f64, make: &dyn Fn(Rate, f64) -> Vec<[f32; 2]>| {
        let own = strays(&make(Rate::FILE, hz), Rate::FILE, hz, TOP);
        let mut alike = 0.;
        let all = RATES.map(|i| {
            let rate = Rate::ALL[i];
            let got = strays(&make(rate, hz), rate, hz, TOP);
            // At 44.1 kHz there is less room above what is heard, and more comes
            // back from there whatever a device does. It must do as well as at
            // 48 kHz with everything as far from half the rate.
            let same = match rate < Rate::FILE {
                true => {
                    let less = rate.times();
                    strays(&make(rate, hz * less), rate, hz * less, TOP * less)
                }
                false => got,
            };
            if rate < Rate::FILE {
                alike = same;
            }
            // A window holds other parts of a turn at 44.1 kHz.
            let near = if rate < Rate::FILE { 1.5 } else { 0.5 };
            if same > (own + near).max(SILENT) {
                wrong.push(format!("{what} at {hz} Hz, {}: {same:.1}, not {own:.1}", rate.name()));
            }
            got
        });
        println!("MEASURE strays {what:34} {hz:6.0} Hz: {own:7.1} at 48, {all:7.1?} at 44.1, 96, 192, {alike:7.1} at 44.1 alike");
    };
    // None of these is a simple part of any rate.
    for hz in [1_009.3, 3_010.7, 5_003.9] {
        for (name, p) in shapers() {
            tell(&name, hz, &|rate, hz| through(&p, &sine(rate, hz, 0.7), rate));
        }
        for (name, p) in oscillators() {
            tell(&name, hz, &|rate, hz| held(&p, rate, 69. + 12. * (hz / 440.).xlog2()));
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
    let steady = |kind| {
        let set = [1, 2, 3, 4].map(|i| format!("op{i}_env.sustain"));
        instruments::Patch::new(kind).with(&set.each_ref().map(|id| (id.as_str(), 100.)))
    };
    all.push(("operators".into(), steady(Fm)));
    all.push(("bent phase".into(), steady(Phase)));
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
