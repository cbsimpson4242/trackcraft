// SPDX-License-Identifier: GPL-3.0-or-later
//! The tables that come with the program besides the eight fixed ones of each
//! place. Each is a formula, worked out when somebody first wants it, and then
//! a table like one of the user's own: whoever takes it gets its cycles, so a
//! project with one opens where the formula is not known.
//!
//! They go by their names. A name is never changed or used for another table,
//! and a formula never changes, as it is what a preset of this name has.
use super::*;
use dsp::random;
use std::sync::OnceLock;

/// Cycles of each.
pub const CYCLES: usize = 32;
/// Points that a formula over the phase is worked out at.
const POINTS: usize = 8192;

pub const FAMILIES: [&str; 7] = crate::texts![
    "Moving width",
    "Added harmonics",
    "Vowels",
    "Sync",
    "Fold",
    "Bells and metal",
    "Noise bands",
];
/// What the library sorts tables by: these, and what people make.
pub const CATEGORIES: &[&str] = &[
    FAMILIES[0],
    FAMILIES[1],
    FAMILIES[2],
    FAMILIES[3],
    FAMILIES[4],
    FAMILIES[5],
    FAMILIES[6],
    MADE[0],
    MADE[1],
    MADE[2],
];
const MADE: [&str; 3] = crate::texts!["Drawn", "Formula", "Recorded"];
enum Make {
    /// From the phase and the place in the table, both from 0 to 1.
    Wave(fn(f64, f64) -> f64),
    /// Sine and cosine of a harmonic at a place in the table.
    Parts(fn(usize, f64) -> (f64, f64)),
}
use Make::{Parts, Wave};
pub struct Supply {
    pub name: &'static str,
    family: usize,
    pub tags: &'static [&'static str],
    make: Make,
}
impl Supply {
    pub fn family(&self) -> &'static str {
        FAMILIES[self.family]
    }
    /// The cycle in the middle, in so many heights from 0 to 255, without
    /// working out the whole table.
    pub fn picture(&self, count: usize) -> Vec<u8> {
        let phase = |i: usize| i as f64 / (count - 1) as f64;
        let all: Vec<f64> = match self.make {
            Wave(f) => (0..count).map(|i| f(phase(i), 0.5)).collect(),
            Parts(f) => {
                let all: Vec<_> = (1..count / 2).map(|h| (h as f64, f(h, 0.5))).collect();
                let at = |x: f64| -> f64 {
                    all.iter()
                        .map(|(h, (s, c))| s * sin(h * x) + c * sin(h * x + 0.25))
                        .sum()
                };
                (0..count).map(|i| at(phase(i))).collect()
            }
        };
        let peak = all.iter().fold(1e-6f64, |a, x| a.max(x.abs()));
        let high = |x: &f64| ((x / peak + 1.) * 127.5).round() as u8;
        all.iter().map(high).collect()
    }
}

fn sin(t: f64) -> f64 {
    (TAU * (t - t.floor())).xsin()
}
fn saw(t: f64) -> f64 {
    1. - 2. * (t - t.floor())
}
fn tri(t: f64) -> f64 {
    let t = t + 0.25;
    1. - 4. * (t - t.floor() - 0.5).abs()
}
fn square(t: f64) -> f64 {
    1. - 2. * f64::from(t - t.floor() >= 0.5)
}
fn mix(a: f64, b: f64, f: f64) -> f64 {
    a + (b - a) * f
}
/// From one to the other in even ratios.
fn grow(a: f64, b: f64, f: f64) -> f64 {
    a * (b / a).xpowf(f)
}
fn bump(x: f64, at: f64, wide: f64) -> f64 {
    (-((x - at) / wide).powi(2)).xexp()
}
/// How much of step `i` there is after so many.
fn added(steps: f64, i: f64) -> f64 {
    (steps - i).clamp(0., 1.)
}
fn is(all: &[usize], h: usize) -> Option<f64> {
    all.iter().position(|a| *a == h).map(|i| i as f64)
}
/// The way back at both ends, as often as it takes.
fn fold(x: f64) -> f64 {
    tri(x / 4.)
}
/// First three resonances of a voice, in hertz.
const VOICE: [[f64; 3]; 6] = [
    // A, E, I, O, U and one with a closed mouth.
    [740., 1180., 2600.],
    [510., 1780., 2480.],
    [290., 2210., 2950.],
    [500., 880., 2450.],
    [320., 760., 2250.],
    [250., 1050., 2150.],
];
/// A voice at this pitch on its way along some vowels.
fn voice(h: usize, y: f64, hertz: f64, way: &[usize], narrow: f64) -> (f64, f64) {
    let at = y * (way.len() - 1) as f64;
    let i = (at as usize).min(way.len() - 2);
    let f = at - i as f64;
    let n = h as f64;
    let loud: f64 = (0..3)
        .map(|k| {
            let peak = mix(VOICE[way[i]][k], VOICE[way[i + 1]][k], f);
            let wide = (80. + 50. * k as f64) * narrow;
            [1., 0.55, 0.3][k] * bump(n * hertz, peak, wide)
        })
        .sum();
    ((loud + 0.012) / n.sqrt(), 0.)
}
/// A tone moved by another, as many cycles of each as given.
fn moved(x: f64, tone: f64, by: f64, deep: f64) -> f64 {
    sin(tone * x + deep / TAU * sin(by * x))
}
/// Harmonics of random but lasting levels and phases.
fn hiss(seed: u64, h: usize, level: f64) -> (f64, f64) {
    let turn = f64::from(random(seed, h as u64)) * 0.5;
    let level = level * (0.55 + 0.45 * f64::from(random(seed + 50, h as u64)));
    (level * sin(turn), level * sin(turn + 0.25))
}

macro_rules! all {
    ($($family:literal $name:literal $tags:expr, $make:expr;)*) => {
        &[$(Supply { name: $name, family: $family, tags: &$tags, make: $make }),*]
    };
}
#[rustfmt::skip]
pub const ALL: &[Supply] = all! {
    // Classic shapes whose width or edge moves.
    0 "Pulse to needle" ["pulse", "thin"], Wave(|x, y| f64::from(x < grow(0.5, 0.01, y)));
    0 "Two saws apart" ["saw", "wide"], Wave(|x, y| saw(x) + saw(x + 0.5 * y));
    0 "Three saws apart" ["saw", "wide"], Wave(|x, y| saw(x) + saw(x + y / 3.) + saw(x + y * 2. / 3.));
    0 "Triangle leans over" ["triangle", "saw", "soft"], Wave(|x, y| {
        let top = mix(0.5, 0.01, y);
        if x < top { 2. * x / top - 1. } else { 1. - 2. * (x - top) / (1. - top) }
    });
    0 "Sine squeezed" ["sine", "thin", "soft"], Wave(|x, y| {
        let wide = grow(1., 0.06, y);
        if x < wide { sin(x / wide) } else { 0. }
    });
    0 "Triangle to square" ["triangle", "square"], Wave(|x, y| (tri(x) * grow(1., 60., y)).clamp(-1., 1.));
    0 "Saw to square" ["saw", "square"], Wave(|x, y| mix(saw(x), square(x), y));
    0 "Two pulses" ["pulse", "wide"], Wave(|x, y| {
        let late = x - mix(0.12, 0.5, y);
        f64::from(x < 0.1) - f64::from((0. ..0.1).contains(&late))
    });
    0 "Arch to spike" ["soft", "thin"], Wave(|x, y| (sin(x / 2.)).max(0.).xpowf(grow(1., 120., y)));
    0 "Steps of a stair" ["saw", "digital"], Wave(|x, y| {
        let steps = grow(2., 40., y);
        1. - 2. * (x * steps).floor() / (steps - 1.).max(1.)
    });
    // Harmonics that come in, go out or move.
    1 "All one by one" ["organ", "bright"], Parts(|h, y| (added(1. + 31. * y, h as f64 - 1.) / (h as f64).sqrt(), 0.));
    1 "Odd one by one" ["hollow", "organ"], Parts(|h, y| {
        let i = (h / 2) as f64;
        (if h % 2 == 1 { added(1. + 23. * y, i) / (h as f64).sqrt() } else { 0. }, 0.)
    });
    1 "Even ones join" ["hollow", "bright"], Parts(|h, y| {
        let i = h as f64;
        ((if h % 2 == 1 { 1. } else { added(48. * y, i / 2. - 1.) }) / i * f64::from(h < 200), 0.)
    });
    1 "Octaves stack up" ["organ", "clear"], Parts(|h, y| {
        let i = is(&[1, 2, 4, 8, 16, 32, 64], h);
        (i.map_or(0., |i| added(1. + 6. * y, i) * 0.85f64.powi(i as i32)), 0.)
    });
    1 "Octaves and fifths" ["organ", "clear"], Parts(|h, y| {
        let i = is(&[1, 2, 3, 4, 6, 8, 12, 16, 24, 32, 48], h);
        (i.map_or(0., |i| added(1. + 10. * y, i) * 0.86f64.powi(i as i32)), 0.)
    });
    1 "Primes come in" ["glass", "strange"], Parts(|h, y| {
        let i = is(&[1, 2, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37, 41, 43, 47], h);
        (i.map_or(0., |i| added(1. + 15. * y, i) * 0.9f64.powi(i as i32)), 0.)
    });
    1 "One climbs the row" ["whistle", "clear"], Parts(|h, y| {
        let at = 1. + 23. * y;
        (f64::from(h == 1) * 0.5 + (1. - (h as f64 - at).abs()).max(0.), 0.)
    });
    1 "A crowd climbs" ["bright", "resonant"], Parts(|h, y| {
        let i = h as f64;
        ((0.25 + 2. * bump(i, grow(2., 60., y), 3. + 4. * y)) / i.sqrt() * f64::from(h < 160), 0.)
    });
    1 "Saw opens up" ["saw", "filter"], Parts(|h, y| {
        let i = h as f64;
        (1. / i / (1. + (i / grow(1., 300., y)).powi(4)), 0.)
    });
    1 "Square opens up" ["square", "filter"], Parts(|h, y| {
        let i = h as f64;
        (f64::from(h % 2 == 1) / i / (1. + (i / grow(1., 300., y)).powi(4)), 0.)
    });
    1 "Every third" ["hollow", "strange"], Parts(|h, y| {
        let i = h as f64;
        let part = match h % 3 { 1 => 1., 2 => y, _ => 1. - y };
        (part / i.xpowf(0.8) * f64::from(h < 120), 0.)
    });
    1 "Gaps wander" ["comb", "motion"], Parts(|h, y| {
        let i = h as f64;
        ((0.5 + 0.5 * sin(i * (0.04 + 0.3 * y) + 0.25)) / i.xpowf(0.8) * f64::from(h < 300), 0.)
    });
    // Voices.
    2 "A to I" ["voice", "talk"], Parts(|h, y| voice(h, y, 110., &[0, 2], 1.));
    2 "U to A" ["voice", "talk"], Parts(|h, y| voice(h, y, 110., &[4, 0], 1.));
    2 "O to E" ["voice", "talk"], Parts(|h, y| voice(h, y, 110., &[3, 1], 1.));
    2 "I to U" ["voice", "talk"], Parts(|h, y| voice(h, y, 110., &[2, 4], 1.));
    2 "All five, low" ["voice", "deep"], Parts(|h, y| voice(h, y, 65., &[0, 1, 2, 3, 4], 1.));
    2 "All five, high" ["voice", "choir"], Parts(|h, y| voice(h, y, 220., &[4, 3, 0, 1, 2], 1.4));
    2 "Mouth opens" ["voice", "soft"], Parts(|h, y| voice(h, y, 110., &[5, 4, 3, 0], 1.2));
    2 "There and back" ["voice", "motion"], Parts(|h, y| voice(h, y, 98., &[4, 2, 4, 2, 4], 1.));
    2 "Throat" ["voice", "resonant"], Parts(|h, y| {
        let i = h as f64;
        ((bump(i * 80., grow(500., 2600., y), 70.) + 0.3 * bump(i * 80., 240., 120.) + 0.01) / i.sqrt(), 0.)
    });
    2 "Two throats cross" ["voice", "resonant"], Parts(|h, y| {
        let i = h as f64 * 80.;
        let two = bump(i, grow(350., 2800., y), 90.) + bump(i, grow(2800., 350., y), 90.);
        ((two + 0.01) / (h as f64).sqrt(), 0.)
    });
    2 "Through the nose" ["voice", "reed"], Parts(|h, y| {
        let i = h as f64 * 120.;
        let gap = 1. - 0.95 * bump(i, mix(500., 1500., y), 260.);
        ((bump(i, 280., 160.) + 0.6 * bump(i, 1200., 350.) + 0.5 * bump(i, 2500., 400.) + 0.02) * gap / (h as f64).sqrt(), 0.)
    });
    2 "Growl" ["voice", "bass", "rough"], Parts(|h, y| {
        let (a, _) = voice(h, y, 55., &[4, 0, 1, 3], 1.1);
        let rough = 1. + 0.7 * f64::from(random(3, h as u64));
        (a * rough + f64::from(h == 1) * 0.35, 0.)
    });
    // One cycle that starts over before it is done.
    3 "Saw over saw, near" ["saw", "sync"], Wave(|x, y| saw(x * mix(1., 4., y)));
    3 "Saw over saw, far" ["saw", "sync", "bright"], Wave(|x, y| saw(x * grow(1., 16., y)));
    3 "Sine starts over" ["sine", "sync"], Wave(|x, y| sin(x * mix(1., 6., y)));
    3 "Sine fades out" ["sine", "sync", "resonant"], Wave(|x, y| sin(x * grow(1., 24., y)) * (1. - x));
    3 "Square starts over" ["square", "sync"], Wave(|x, y| square(x * mix(1., 5., y)));
    3 "Square fades out" ["square", "sync", "resonant"], Wave(|x, y| square(x * grow(1., 20., y)) * (1. - x).powi(2));
    3 "Triangle starts over" ["triangle", "sync"], Wave(|x, y| tri(x * mix(1., 7., y)));
    3 "Bell of waves" ["sine", "sync", "soft"], Wave(|x, y| sin((x - 0.5) * grow(1., 32., y) + 0.25) * (0.5 - 0.5 * sin(x + 0.25)));
    3 "Pulse starts over" ["pulse", "sync", "thin"], Wave(|x, y| {
        let t = x * mix(1., 9., y);
        f64::from(t - t.floor() < 0.2)
    });
    3 "Two at once" ["saw", "sync", "wide"], Wave(|x, y| saw(x * mix(1., 3., y)) + saw(x * mix(1., 5., y)));
    // Shapes that are bent back on themselves.
    4 "Sine folds" ["sine", "fold"], Wave(|x, y| fold(sin(x) * grow(1., 9., y)));
    4 "Triangle folds" ["triangle", "fold"], Wave(|x, y| fold(tri(x) * grow(1., 9., y)));
    4 "Sine folds aside" ["sine", "fold", "rough"], Wave(|x, y| fold(sin(x) * grow(1., 7., y) + 0.8 * y));
    4 "Round folds" ["sine", "fold", "soft"], Wave(|x, y| sin(sin(x) * grow(0.2, 2.5, y)));
    4 "Folds of two" ["fold", "rough"], Wave(|x, y| fold((sin(x) + 0.5 * sin(2. * x)) * grow(0.6, 7., y)));
    4 "Folds in folds" ["fold", "bright"], Wave(|x, y| fold(2. * fold(sin(x) * grow(1., 4., y)) * mix(0.5, 1.6, y)));
    4 "Pressed flat" ["sine", "warm"], Wave(|x, y| (sin(x) * grow(0.5, 25., y)).xtanh());
    4 "Wraps round" ["saw", "digital"], Wave(|x, y| {
        let t = saw(x) * grow(1., 6., y);
        t - 2. * ((t + 1.) / 2.).floor()
    });
    4 "Fewer bits" ["sine", "digital"], Wave(|x, y| {
        let steps = grow(24., 1., y);
        (sin(x) * steps).round() / steps
    });
    4 "Leans on itself" ["sine", "saw", "soft"], Wave(|x, y| {
        let mut out = 0.;
        for _ in 0..12 {
            out = 0.5 * (out + sin(x + 0.15 * y * out));
        }
        out
    });
    // Tones that move each other quickly.
    5 "Small bell" ["bell", "clear"], Wave(|x, y| 0.6 * sin(x) + 0.4 * moved(x, 1., 7., 4. * y));
    5 "Large bell" ["bell", "deep"], Wave(|x, y| 0.5 * moved(x, 2., 5., 5. * y) + 0.3 * moved(x, 1., 3., 2. * y) + 0.2 * moved(x, 11., 7., 3. * y));
    5 "Glass" ["bell", "glass"], Wave(|x, y| 0.5 * sin(x) + 0.5 * moved(x, 14., 1., 3. * y));
    5 "Electric keys" ["keys", "soft"], Wave(|x, y| 0.7 * moved(x, 1., 1., 1.8 * y) + 0.3 * moved(x, 1., 14., 1.2 * y));
    5 "Sheet of metal" ["metal", "rough"], Wave(|x, y| moved(x, 5., 7., 9. * y) + 0.5 * moved(x, 3., 11., 6. * y));
    5 "Pipe struck" ["metal", "hollow"], Wave(|x, y| 0.6 * moved(x, 1., 2., 6. * y) + 0.4 * moved(x, 9., 4., 5. * y));
    5 "Brass swells" ["brass", "warm"], Wave(|x, y| moved(x, 1., 1., 7. * y));
    5 "Reed swells" ["reed", "hollow"], Wave(|x, y| moved(x, 1., 2., 5. * y));
    5 "Chain of three" ["metal", "bright"], Wave(|x, y| sin(x + 0.9 * y * sin(3. * x + 0.5 * y * sin(4. * x))));
    5 "Gong" ["metal", "deep", "bell"], Wave(|x, y| {
        0.4 * moved(x, 2., 3., 3. * y) + 0.35 * moved(x, 5., 8., 5. * y) + 0.25 * moved(x, 13., 9., 7. * y)
    });
    // Bands of random harmonics. In a cycle they are a rough tone.
    6 "Band climbs" ["noise", "motion"], Parts(|h, y| hiss(101, h, bump((h as f64).xlog2(), mix(1., 8., y), 0.7)));
    6 "Thin band climbs" ["noise", "resonant"], Parts(|h, y| hiss(102, h, bump((h as f64).xlog2(), mix(1., 8., y), 0.2)));
    6 "Noise opens up" ["noise", "filter"], Parts(|h, y| hiss(103, h, 1. / (1. + (h as f64 / grow(2., 400., y)).powi(4))));
    6 "Noise thins out" ["noise", "filter", "thin"], Parts(|h, y| hiss(104, h, 1. / (1. + (grow(1., 200., y) / h as f64).powi(4))));
    6 "Two bands cross" ["noise", "motion"], Parts(|h, y| {
        let i = (h as f64).xlog2();
        hiss(105, h, bump(i, mix(2., 8., y), 0.5) + bump(i, mix(8., 2., y), 0.5))
    });
    6 "Tone into noise" ["noise", "saw"], Parts(|h, y| {
        let (s, c) = hiss(106, h, y / (h as f64).sqrt());
        (s + (1. - y) / h as f64, c)
    });
    6 "Dust to storm" ["noise", "rough"], Parts(|h, y| {
        let there = f64::from(random(207, h as u64)) * 0.5 + 0.5;
        hiss(107, h, added(1.1 * y * 8. + 0.4, there * 8.) / (h as f64).xpowf(0.4))
    });
    6 "Wind over a pipe" ["noise", "hollow"], Parts(|h, y| {
        let odd = f64::from(h % 2 == 1);
        let (s, c) = hiss(108, h, y * 0.35 * bump((h as f64).xlog2(), 4.5, 1.5));
        (s + odd / (h as f64).powi(2), c)
    });
    6 "Combed noise" ["noise", "comb"], Parts(|h, y| {
        let i = h as f64;
        hiss(109, h, (0.5 + 0.5 * sin(i / grow(40., 4., y))).powi(4) / i.xpowf(0.3))
    });
    6 "Rumble" ["noise", "bass", "deep"], Parts(|h, y| hiss(110, h, (-(h as f64) / grow(1.5, 24., y)).xexp()));
};

fn frame(make: &Make, y: f64) -> Vec<f32> {
    let parts: Harmonics = match make {
        Parts(f) => (0..=RICH)
            .map(|h| if h == 0 { (0., 0.) } else { f(h, y) })
            .unzip(),
        Wave(f) => {
            let x = |i: usize| f(i as f64 / POINTS as f64, y) as f32;
            harmonics(&(0..POINTS).map(x).collect::<Vec<f32>>())
        }
    };
    sheet::cycle(&parts, sheet::SIZE)
}
/// One of them by its place in the list, which is for lists on the screen
/// alone.
pub fn own(i: usize) -> Option<&'static Own> {
    static MADE: [OnceLock<Option<Own>>; ALL.len()] = [const { OnceLock::new() }; ALL.len()];
    let (made, one) = (MADE.get(i)?, ALL.get(i)?);
    let make = || {
        let last = (CYCLES - 1) as f64;
        let all = (0..CYCLES).map(|k| frame(&one.make, k as f64 / last));
        let even = |mut c: Vec<f32>| {
            let peak = c.iter().fold(0f32, |a, x| a.max(x.abs())).max(1e-6);
            c.iter_mut().for_each(|x| *x /= peak);
            c
        };
        let all: Vec<Vec<f32>> = all.map(even).collect();
        Own::of(one.name, sheet::SIZE, &all).ok()
    };
    made.get_or_init(make).as_ref()
}
#[cfg(test)]
pub fn find(name: &str) -> Option<&'static Own> {
    own(ALL.iter().position(|s| s.name == name)?)
}
