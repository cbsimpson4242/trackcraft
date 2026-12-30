// SPDX-License-Identifier: GPL-3.0-or-later
//! The curves that come with the program. All of them are worked out here.
use super::{Dot, Drawing, Line};
use crate::audio::exact::Exact;
use std::{f64::consts::TAU, sync::OnceLock};

/// A name, a category and the curve.
pub struct Known {
    pub name: &'static str,
    pub category: &'static str,
    pub drawing: Drawing,
}
/// What the categories of curves are called.
pub const CATEGORIES: &[&str] = &["Rise", "Fall", "Pulse", "Wave", "Steps", "Shape"];

fn up(points: &[(f64, f64, f32)]) -> Drawing {
    let dots = points.iter().map(|(at, y, bend)| Dot::bent(*at, *y, *bend));
    Drawing::new(false, dots.collect())
}
fn lines(both: bool, points: &[(f64, f64, Line)]) -> Drawing {
    let dots = points
        .iter()
        .map(|(at, y, line)| Dot::new(*at, *y, *line))
        .collect();
    Drawing::new(both, dots)
}
/// Straight lines through a function at even places.
fn through(both: bool, count: usize, f: impl Fn(f64) -> f64) -> Drawing {
    let one = |i: usize| {
        let at = i as f64 / (count - 1) as f64;
        let low = if both { -1. } else { 0. };
        Dot::new(at, f(at).clamp(low, 1.), Line::Straight)
    };
    Drawing::new(both, (0..count).map(one).collect())
}
fn stairs(levels: &[f64]) -> Drawing {
    let n = levels.len() as f64;
    let one = |(i, y): (usize, &f64)| Dot::new(i as f64 / n, *y, Line::Hold);
    Drawing::new(false, levels.iter().enumerate().map(one).collect())
}
/// Numbers that are the same every time, from 0 to 1.
fn chance(seed: u64) -> f64 {
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x51_7CC1;
    x = (x ^ x >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ x >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
    ((x ^ x >> 31) >> 40) as f64 / ((1 << 24) - 1) as f64
}
pub fn all() -> &'static [Known] {
    static ALL: OnceLock<Vec<Known>> = OnceLock::new();
    ALL.get_or_init(make)
}
fn make() -> Vec<Known> {
    use Line::{Hold, Smooth, Straight};
    let mut out = vec![];
    let mut add = |category, name, drawing| {
        out.push(Known {
            name,
            category,
            drawing,
        });
    };
    add("Rise", "Straight up", up(&[(0., 0., 0.), (1., 1., 0.)]));
    add("Rise", "Early rise", up(&[(0., 0., 0.8), (1., 1., 0.)]));
    add("Rise", "Late rise", up(&[(0., 0., -0.8), (1., 1., 0.)]));
    let soft = [(0., 0., Smooth), (1., 1., Straight)];
    add("Rise", "Soft rise", lines(false, &soft));
    add(
        "Rise",
        "Two-stage rise",
        up(&[(0., 0., 0.6), (0.5, 0.45, -0.6), (1., 1., 0.)]),
    );
    add("Fall", "Straight down", up(&[(0., 1., 0.), (1., 0., 0.)]));
    add("Fall", "Pluck", up(&[(0., 1., 1.), (1., 0., 0.)]));
    add("Fall", "Long hold", up(&[(0., 1., -1.), (1., 0., 0.)]));
    let soft = [(0., 1., Smooth), (1., 0., Straight)];
    add("Fall", "Soft fall", lines(false, &soft));
    add(
        "Fall",
        "Hit and body",
        up(&[
            (0., 0., 0.4),
            (0.03, 1., 0.9),
            (0.25, 0.45, 0.5),
            (1., 0., 0.),
        ]),
    );
    add(
        "Fall",
        "Swell",
        up(&[(0., 0., -0.5), (0.7, 1., 0.3), (1., 0., 0.)]),
    );
    let dip = [(0., 0., Smooth), (0.55, 1., Straight), (1., 1., Straight)];
    add("Pulse", "Duck on the beat", lines(false, &dip));
    let half = [(0., 1., Hold), (0.5, 0., Hold), (1., 0., Straight)];
    add("Pulse", "Half on", lines(false, &half));
    let quarter = [(0., 1., Hold), (0.25, 0., Hold), (1., 0., Straight)];
    add("Pulse", "Quarter on", lines(false, &quarter));
    let round = [
        (0., 0., Smooth),
        (0.1, 1., Straight),
        (0.4, 1., Smooth),
        (0.5, 0., Straight),
        (1., 0., Straight),
    ];
    add("Pulse", "Rounded gate", lines(false, &round));
    let gallop = [
        (0., 1., Hold),
        (0.3, 0., Hold),
        (0.5, 1., Hold),
        (0.65, 0., Hold),
        (0.75, 1., Hold),
        (0.9, 0., Hold),
        (1., 0., Straight),
    ];
    add("Pulse", "Gallop", lines(false, &gallop));
    add(
        "Pulse",
        "Heartbeat",
        up(&[
            (0., 0., 0.5),
            (0.05, 1., 0.7),
            (0.22, 0., 0.),
            (0.28, 0., 0.5),
            (0.33, 0.65, 0.7),
            (0.55, 0., 0.),
            (1., 0., 0.),
        ]),
    );
    let bounce = |x: f64| {
        // Each jump takes 0.7 of the time of the one before.
        let (mut from, mut wide, mut high) = (0., 0.34, 1.);
        while x > from + wide && wide > 0.01 {
            (from, wide, high) = (from + wide, wide * 0.7, high * 0.6);
        }
        let t = ((x - from) / wide).clamp(0., 1.);
        high * 4. * t * (1. - t)
    };
    add("Pulse", "Bouncing ball", through(false, 64, bounce));
    let sine = |x: f64| (TAU * x).xsin();
    add("Wave", "Sine", through(true, 33, sine));
    let triangle = [
        (0., 0., Straight),
        (0.25, 1., Straight),
        (0.75, -1., Straight),
        (1., 0., Straight),
    ];
    add("Wave", "Triangle", lines(true, &triangle));
    let saw = [(0., 1., Straight), (1., -1., Straight)];
    add("Wave", "Falling saw", lines(true, &saw));
    let square = [(0., 1., Hold), (0.5, -1., Hold), (1., -1., Straight)];
    add("Wave", "Square", lines(true, &square));
    let arch = [(0., 0., Smooth), (0.5, 1., Smooth), (1., 0., Straight)];
    add("Wave", "Arch", lines(false, &arch));
    let two = |x: f64| 0.6 * (TAU * x).xsin() + 0.4 * (3. * TAU * x).xsin();
    add("Wave", "First and third", through(true, 64, two));
    let hollow = |x: f64| (TAU * x).xsin() * (0.35 + 0.65 * (5. * TAU * x).xcos());
    add("Wave", "Vowel ripple", through(true, 64, hollow));
    let faster = |x: f64| (TAU * 5. * x * x).xsin() * 0.5 + 0.5;
    add("Wave", "Faster and faster", through(false, 64, faster));
    let four = |n: usize| {
        (0..n)
            .map(|i| i as f64 / (n - 1) as f64)
            .collect::<Vec<_>>()
    };
    add("Steps", "Four stairs up", stairs(&four(4)));
    add("Steps", "Eight stairs up", stairs(&four(8)));
    let mut down = four(8);
    down.reverse();
    add("Steps", "Eight stairs down", stairs(&down));
    let zigzag: Vec<f64> = (0..8)
        .map(|i| {
            if i % 2 == 0 {
                1. - i as f64 / 16.
            } else {
                0.25
            }
        })
        .collect();
    add("Steps", "Zigzag", stairs(&zigzag));
    let any: Vec<f64> = (1..=16).map(chance).collect();
    add("Steps", "Sixteen by chance", stairs(&any));
    let wander = |x: f64| {
        let at = x * 8.;
        let i = (at as u64).min(7);
        let t = at - i as f64;
        let level = |k: u64| chance(100 + k % 8);
        level(i) + (level(i + 1) - level(i)) * t * t * (3. - 2. * t)
    };
    add("Steps", "Wandering", through(false, 57, wander));
    let line = [(0., -1., Straight), (1., 1., Straight)];
    add("Shape", "Unchanged", lines(true, &line));
    let clip = [
        (0., -1., Straight),
        (0.3, -1., Straight),
        (0.7, 1., Straight),
        (1., 1., Straight),
    ];
    add("Shape", "Hard limit", lines(true, &clip));
    let round = |x: f64| (3. * (2. * x - 1.)).xtanh() / 3f64.xtanh();
    add("Shape", "Soft limit", through(true, 33, round));
    let fold = [
        (0., 0., Smooth),
        (0.17, -1., Smooth),
        (0.5, 0.6, Smooth),
        (0.83, -1., Smooth),
        (1., 1., Straight),
    ];
    add("Shape", "Fold over", lines(true, &fold));
    let size = [(0., 1., Straight), (0.5, 0., Straight), (1., 1., Straight)];
    add("Shape", "Both ways up", lines(false, &size));
    add(
        "Shape",
        "Soft touch",
        up(&[(0., 0.15, 0.6), (0.6, 0.85, 0.), (1., 1., 0.)]),
    );
    add(
        "Shape",
        "Firm touch",
        up(&[(0., 0., -0.6), (0.75, 0.6, 0.), (1., 1., 0.)]),
    );
    out
}
