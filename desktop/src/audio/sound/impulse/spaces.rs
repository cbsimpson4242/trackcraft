// SPDX-License-Identifier: GPL-3.0-or-later
//! More spaces that are worked out here. Rooms with plain walls come from the
//! mirror images of a source in them, one for each way that the sound can take.
//! A wood is a number of trunks that each send a little back, a canyon two walls
//! far apart, and what is too dense to follow is noise that fades.
use super::*;
use crate::audio::exact::Exact;

/// The first leaves it to the setting before.
pub const SPACES: &[&str] = &[
    "As Impulse",
    "Glass box",
    "Cellar",
    "Stairwell",
    "Tunnel",
    "Cistern",
    "Forest",
    "Canyon",
    "Cut hall",
    "First room",
];
/// The room that every track of older projects could send to. It is as loud as
/// it was there, and made at the rate of the engine.
pub(super) const FIRST: usize = SPACES.len() - 1;
/// The second `pair` hears it from the other side.
pub(super) fn first(rate: Rate, pair: usize) -> Vec<f32> {
    let all = trackcraft_native::room::impulse(rate.hz());
    let (left, right) = all.split_at(all.len() / 2);
    let sides = left.iter().zip(right);
    match pair {
        0 => sides.flat_map(|(l, r)| [*l, *r]).collect(),
        _ => sides.flat_map(|(l, r)| [*r, *l]).collect(),
    }
}
/// Metres that sound goes in a second.
const SPEED: f64 = 343.;

/// A room with six plain walls, in metres.
struct Walls {
    size: [f64; 3],
    from: [f64; 3],
    /// Between the ears, which are `apart` from each other along the first side.
    to: [f64; 3],
    apart: f64,
    /// What a wall across each of the three directions gives back.
    back: [f64; 3],
    /// Seconds for which every image is heard.
    until: f64,
}
/// Noise that fades, faster in the treble.
struct Tail {
    /// Seconds to a thousandth, in the middle and in the treble, and those that
    /// it takes to grow.
    decay: f64,
    treble: f64,
    rise: f64,
    bright: f64,
    level: f64,
}

/// One of `SPACES`, counted from the first of them that is one. The second
/// `pair` stands at another place in it.
pub(super) fn make(which: usize, pair: usize) -> Vec<f32> {
    let seed = 9001 + which as u32 * 131 + pair as u32 * 17;
    let there = pair as f64;
    let mut out = match which {
        0 => {
            let walls = Walls {
                size: [2.9, 3.7, 2.4],
                from: [0.8 + 1.1 * there, 2.9, 1.5],
                to: [1.6, 1.1, 1.4],
                apart: 0.3,
                back: [0.95, 0.94, 0.9],
                until: 0.45,
            };
            images(&walls, 0.45, 15_000., 5_000.)
        }
        1 => {
            let walls = Walls {
                size: [6.8, 4.6, 2.1],
                from: [1.2 + 4.1 * there, 0.9, 1.1],
                to: [3.9, 3.2, 1.3],
                apart: 0.4,
                back: [0.9, 0.88, 0.84],
                until: 0.6,
            };
            images(&walls, 0.6, 2_600., 700.)
        }
        2 => {
            let walls = Walls {
                size: [2.6, 4.9, 15.],
                from: [1.9, 1. + 2.7 * there, 1.5],
                to: [1.1, 3.1, 6.2],
                apart: 0.3,
                back: [0.93, 0.92, 0.86],
                until: 0.7,
            };
            let mut out = images(&walls, 2.4, 9_000., 3_500.);
            let tail = Tail {
                decay: 2.1,
                treble: 0.9,
                rise: 0.25,
                bright: 6_000.,
                level: 0.5,
            };
            add(&mut out, &tail, seed);
            out
        }
        3 => {
            // Its ends are open, so little comes back from there. What goes
            // straight is first, what bounces most is last.
            let walls = Walls {
                size: [3.4, 3.1, 160.],
                from: [1.1 + 1.3 * there, 1.3, 55.],
                to: [1.8, 1.6, 95.],
                apart: 0.4,
                back: [0.95, 0.94, 0.25],
                until: 0.8,
            };
            let mut out = images(&walls, 2.6, 5_500., 1_800.);
            let tail = Tail {
                decay: 2.4,
                treble: 0.7,
                rise: 0.4,
                bright: 3_000.,
                level: 0.35,
            };
            add(&mut out, &tail, seed);
            out
        }
        4 => {
            let mut out = vec![0f32; frames(9.) * 2];
            let tail = Tail {
                decay: 8.5,
                treble: 4.,
                rise: 0.05,
                bright: 4_200.,
                level: 1.,
            };
            add(&mut out, &tail, seed);
            out
        }
        5 => forest(seed),
        6 => canyon(seed, there),
        _ => {
            let mut out = vec![0f32; frames(0.42) * 2];
            let tail = Tail {
                decay: 2.5,
                treble: 1.6,
                rise: 0.004,
                bright: 10_000.,
                level: 1.,
            };
            add(&mut out, &tail, seed);
            // It stands for as long as it lasts, and is shut at once.
            let (shut, n) = (frames(0.025), out.len() / 2);
            for i in 0..shut {
                let g = (i as f32 + 0.5) / shut as f32;
                let at = n - 1 - i;
                out[at * 2] *= g;
                out[at * 2 + 1] *= g;
            }
            return out;
        }
    };
    taper(&mut out);
    out
}
fn frames(seconds: f64) -> usize {
    (seconds * RATE as f64) as usize
}
/// A sound between two frames is shared by both.
fn put(out: &mut [f32], ch: usize, at: f64, level: f64) {
    let whole = at as usize;
    let part = at - whole as f64;
    if (whole + 1) * 2 + ch < out.len() {
        out[whole * 2 + ch] += (level * (1. - part)) as f32;
        out[(whole + 1) * 2 + ch] += (level * part) as f32;
    }
}
fn far(a: [f64; 3], b: [f64; 3]) -> f64 {
    let d = |i: usize| (a[i] - b[i]).powi(2);
    (d(0) + d(1) + d(2)).sqrt()
}
/// All mirror images of the source that are heard in time, in an impulse of so
/// many seconds. What is heard first has the treble up to `bright`, and what
/// comes at the end of them up to `dull`.
fn images(w: &Walls, seconds: f64, bright: f64, dull: f64) -> Vec<f32> {
    let mut out = vec![0f32; frames(seconds) * 2];
    let ear = |ch: usize| {
        let aside = (ch as f64 - 0.5) * w.apart;
        [w.to[0] + aside, w.to[1], w.to[2]]
    };
    // It begins with the first sound, wherever that comes from.
    let first = far(w.from, ear(0)).min(far(w.from, ear(1)));
    let reach = first + w.until * SPEED;
    // Along one direction: where each image is, and what the walls left of it.
    let line = |i: usize| -> Vec<(f64, f64)> {
        let most = (reach / (2. * w.size[i])).ceil() as i32 + 1;
        (-most..=most)
            .flat_map(|n| {
                [false, true].map(|turned| {
                    let place = 2. * n as f64 * w.size[i];
                    let side = if turned { -w.from[i] } else { w.from[i] };
                    let walls = (2 * n - i32::from(turned)).abs();
                    (place + side, w.back[i].powi(walls))
                })
            })
            .collect()
    };
    let (xs, ys, zs) = (line(0), line(1), line(2));
    for ch in 0..2 {
        let to = ear(ch);
        for (z, a) in &zs {
            let dz = (z - to[2]).powi(2);
            for (y, b) in &ys {
                let dy = dz + (y - to[1]).powi(2);
                if dy > reach * reach {
                    continue;
                }
                for (x, c) in &xs {
                    let d = (dy + (x - to[0]).powi(2)).sqrt();
                    if d < reach {
                        let at = (d - first) / SPEED * RATE as f64;
                        // The last ones fade, so that no edge is heard.
                        let late = at / (w.until * RATE as f64);
                        let fade = ((1. - late) * 6.).clamp(0., 1.);
                        put(&mut out, ch, at, a * b * c / d.max(0.3) * fade);
                    }
                }
            }
        }
    }
    let end = w.until * RATE as f64;
    let octaves = (bright / dull).xlog2();
    duller(&mut out, |i| {
        bright / (octaves * (i as f64 / end).min(1.5)).xexp2()
    });
    out
}
/// Two filters after each other whose cutoff changes with the frame.
fn duller(out: &mut [f32], hz: impl Fn(usize) -> f64) {
    let mut low = [[0f64; 2]; 2];
    let mut part = 0.;
    for (i, f) in out.chunks_exact_mut(2).enumerate() {
        if i % 32 == 0 {
            part = 1. - (-std::f64::consts::TAU * hz(i) / RATE as f64).xexp();
        }
        for (x, low) in f.iter_mut().zip(&mut low) {
            low[0] += (*x as f64 - low[0]) * part;
            low[1] += (low[0] - low[1]) * part;
            *x = low[1] as f32;
        }
    }
}
/// Lay noise that fades under an impulse. Its level is that of its loudest
/// moment, against the loudest tenth of a second of what is there.
fn add(out: &mut [f32], t: &Tail, seed: u32) {
    let power = |v: &[f32]| v.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / v.len() as f64;
    let there = out.chunks(frames(0.1) * 2).map(power);
    let there = there.fold(0f64, f64::max).sqrt();
    let level = t.level * if there > 0. { there } else { 1. };
    for ch in 0..2 {
        let mut dice = Dice::new(seed + ch as u32 * 7919);
        let (mut low, mut part) = ([0f64; 2], 0.);
        for i in 0..out.len() / 2 {
            let s = i as f64 / RATE as f64;
            if i % 32 == 0 {
                let octaves = s * (1. / t.treble - 1. / t.decay) * 3.;
                let hz = (t.bright / octaves.xexp2()).max(200.);
                part = 1. - (-std::f64::consts::TAU * hz / RATE as f64).xexp();
            }
            low[0] += (dice.roll() as f64 - low[0]) * part;
            low[1] += (low[0] - low[1]) * part;
            let fade = (-6.907_755 * s / t.decay).xexp() * (1. - (-s / t.rise).xexp());
            // Filtered noise is quieter, so make up for what was taken.
            out[i * 2 + ch] += (low[1] * fade * level * 2. / part.sqrt()) as f32;
        }
    }
}
/// Trunks all around, near ones first. None of them sends much back, and there
/// is nothing else that would.
fn forest(seed: u32) -> Vec<f32> {
    const TRUNKS: usize = 1400;
    let mut out = vec![0f32; frames(1.1) * 2];
    let mut dice = Dice::new(seed);
    let mut roll = || dice.roll() as f64 * 0.5 + 0.5;
    let from = [0., 6., 0.];
    for _ in 0..TRUNKS {
        // As many on every bit of the ground.
        let away = 170. * roll().sqrt();
        let turn = std::f64::consts::TAU * roll();
        let trunk = [away * turn.xcos(), away * turn.xsin(), 0.];
        let thick = 0.4 + 0.6 * roll();
        if away < 2.5 {
            continue;
        }
        for ch in 0..2 {
            let ear = [ch as f64 * 0.5 - 0.25, 0., 0.];
            let (a, b) = (far(from, trunk).max(1.), far(trunk, ear));
            let at = (a + b - 6.) / SPEED * RATE as f64;
            // A trunk is too thin for the bass and lets it pass.
            let level = thick / (a * b).sqrt() / b.sqrt();
            put(&mut out, ch, at, level);
            put(&mut out, ch, at + 9., -0.55 * level);
        }
    }
    duller(&mut out, |i| {
        12_000. / (i as f64 / RATE as f64 * 2.6).xexp2()
    });
    out
}
/// Two walls of rock. Each time the sound comes back it has been to rougher
/// places, so it is later, longer and duller.
fn canyon(seed: u32, there: f64) -> Vec<f32> {
    let mut out = vec![0f32; frames(3.6) * 2];
    let (left, right) = (58. + 9. * there, 96. - 9. * there);
    let around = 2. * (left + right);
    let mut hits = vec![];
    for round in 0..4 {
        let gone = round as f64 * around;
        // To the one wall, to the other, and to both.
        for (way, side, walls) in [(left, 0.8f64, 1), (right, -0.8, 1), (left + right, 0., 2)] {
            hits.push((gone + 2. * way, side, round * 2 + walls));
        }
    }
    let mut dice = Dice::new(seed);
    for (way, side, walls) in hits {
        let level = 0.74f64.powi(walls) * (60. / way).sqrt();
        let long = 0.012 + 0.03 * walls as f64;
        let n = frames(long * 3.);
        let start = frames(way / SPEED) - frames(2. * left.min(right) / SPEED);
        let part = 1. - (-std::f64::consts::TAU * 7_000. / walls as f64 / RATE as f64).xexp();
        for ch in 0..2 {
            let near = if (side > 0.) == (ch == 1) {
                1.
            } else {
                1. - side.abs() * 0.6
            };
            let mut low = 0f64;
            for i in 0..n {
                low += (dice.roll() as f64 - low) * part;
                let s = i as f64 / RATE as f64;
                let fade = (-s / long).xexp() * (s / 0.002).min(1.);
                let y = low * fade * level * near / (long * part).sqrt() * 0.1;
                if let Some(x) = out.get_mut((start + i) * 2 + ch) {
                    *x += y as f32;
                }
            }
        }
    }
    out
}
