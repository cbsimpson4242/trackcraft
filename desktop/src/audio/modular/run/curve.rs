// SPDX-License-Identifier: GPL-3.0-or-later
//! Curves drawn with a few points. Every line between two of them is a mix of
//! a straight one and a power, so their areas are exact, and a cycle of any
//! shape can be read without edges that alias.
use super::super::kinds::{Kind, FEW, POINT, POINTS};
use crate::audio::curves::{patched, Way};
use crate::audio::exact::Exact;

#[derive(Clone, Copy, Debug)]
pub struct Curve {
    count: usize,
    /// Where each point lies, its level and the bend of the line after it.
    at: [f32; POINTS],
    level: [f32; POINTS],
    bend: [f32; POINTS],
    /// How it gets there, see `Ways::codes`.
    way: [f32; POINTS],
}
/// Area under a bent line from 0 to x, and the area under that.
#[inline(always)]
fn areas(x: f64, bend: f64) -> (f64, f64) {
    let (x2, a) = (x * x, bend.abs());
    if a == 0. {
        return (x2 / 2., x2 * x / 6.);
    }
    let (one, two) = if bend > 0. {
        let u = 1. - x;
        let u5 = u * u * u * u * u;
        (x + (u5 - 1.) / 5., x2 / 2. - x / 5. + (1. - u5 * u) / 30.)
    } else {
        (x2 * x2 * x / 5., x2 * x2 * x2 / 30.)
    };
    let (flat, twice) = (x2 / 2., x2 * x / 6.);
    (flat + (one - flat) * a, twice + (two - twice) * a)
}
/// The same under a line of any other way.
pub fn areas_of(way: Way, x: f64, bend: f64) -> (f64, f64) {
    let (x2, x3) = (x * x, x * x * x);
    match way {
        Way::Own => areas(x, bend),
        Way::Hold => (0., 0.),
        Way::Smooth => (x3 - x2 * x2 / 2., x2 * x2 / 4. - x2 * x3 / 10.),
        Way::Other => {
            // x / (x + (1 - x) k), as the modulators bend.
            let k = (6. * bend).xexp2();
            let c = 1. - k;
            if c.abs() > 0.2 {
                let log = ((k + c * x) / k).xln();
                let one = x / c - k / (c * c) * log;
                let two = x2 / (2. * c) - k / (c * c) * ((k + c * x) / c * log - x);
                return (one, two);
            }
            // Near a straight line those two lose their last digits.
            let u = 1. - x;
            let (mut one, mut two) = (0., 0.);
            let (mut power, mut high) = (1., u);
            for n in 1..14 {
                let n = n as f64;
                let (a, b) = (high, high * u);
                one += power * ((1. - a) / n - (1. - b) / (n + 1.));
                two += power
                    * ((x - (1. - b) / (n + 1.)) / n - (x - (1. - b * u) / (n + 2.)) / (n + 1.));
                (power, high) = (power * c, high * u);
            }
            (one, two)
        }
    }
}
impl Curve {
    /// From the settings of a module that begin with the number of points.
    #[cfg(test)]
    pub fn new(p: &[f32]) -> Self {
        Self::with(p, &[])
    }
    /// The same for a node, whose ways between the points lie behind all of its
    /// settings, if there are any but the usual ones.
    pub fn of(kind: Kind, p: &[f32]) -> Self {
        let head = kind.drawn().unwrap_or(0);
        Self::with(&p[head..], &p[kind.info().params.len()..])
    }
    fn with(p: &[f32], ways: &[f32]) -> Self {
        let more = p.get(1 + POINTS * POINT).map_or(0, |x| *x as usize);
        let count = ((p[0] as usize).clamp(2, FEW) + more).min(POINTS);
        let mut out = Self {
            count,
            at: [1.; POINTS],
            level: [0.; POINTS],
            bend: [0.; POINTS],
            way: [0.; POINTS],
        };
        for (to, way) in out.way.iter_mut().zip(ways) {
            *to = *way;
        }
        let mut last = 0f32;
        for (k, q) in p[1..].chunks_exact(POINT).take(count).enumerate() {
            // Points never overtake each other.
            last = match k {
                0 => 0.,
                k if k == count - 1 => 1.,
                _ => q[0].clamp(last, 1.),
            };
            (out.at[k], out.level[k], out.bend[k]) = (last, q[1], q[2]);
        }
        out
    }
    pub fn count(&self) -> usize {
        self.count
    }
    /// Where a point lies.
    pub fn place(&self, k: usize) -> (f32, f32) {
        let k = k.min(self.count - 1);
        (self.at[k], self.level[k])
    }
    /// The level of a point stays until the next one.
    pub fn holds(&self, k: usize) -> bool {
        Way::of(self.way[k.min(POINTS - 1)]) == Way::Hold
    }
    /// The line that a place from 0 to 1 is on.
    #[inline(always)]
    fn piece(&self, t: f32) -> usize {
        let mut k = 0;
        while k + 2 < self.count && t >= self.at[k + 1] {
            k += 1;
        }
        k
    }
    #[inline(always)]
    pub fn read(&self, t: f32) -> f32 {
        let k = self.piece(t);
        let wide = self.at[k + 1] - self.at[k];
        if wide <= 0. {
            return self.level[k + 1];
        }
        let x = ((t - self.at[k]) / wide).clamp(0., 1.);
        self.level[k] + (self.level[k + 1] - self.level[k]) * patched(self.way[k], x, self.bend[k])
    }
}

/// A line of an endless wave: where it begins, one over how wide it is, its
/// level there without the mean, how far it goes, its bend, and the first and
/// second area up to its start.
#[derive(Clone, Copy, Default)]
struct Line {
    at: f64,
    wide: f64,
    over: f64,
    from: f64,
    by: f64,
    bend: f64,
    way: Way,
    one: f64,
    two: f64,
}
/// A curve as an endless wave around zero, with the areas that take its edges
/// off.
pub(super) struct Cycle {
    lines: [Line; POINTS],
    count: usize,
}
impl Cycle {
    pub fn new(c: Curve) -> Self {
        let mut lines = [Line::default(); POINTS];
        // Lines that take no time are left out.
        let mut count = 0;
        for k in 0..c.count - 1 {
            let wide = (c.at[k + 1] - c.at[k]) as f64;
            if wide > 0. {
                lines[count] = Line {
                    at: c.at[k] as f64,
                    wide,
                    over: 1. / wide,
                    from: c.level[k] as f64,
                    by: (c.level[k + 1] - c.level[k]) as f64,
                    bend: c.bend[k] as f64,
                    way: Way::of(c.way[k]),
                    ..Line::default()
                };
                count += 1;
            }
        }
        let part = |l: &Line| l.wide * (l.from + l.by * areas_of(l.way, 1., l.bend).0);
        let mean = lines[..count].iter().map(part).sum::<f64>();
        let (mut one, mut middle) = (0., 0.);
        for l in &mut lines[..count] {
            l.from -= mean;
            l.one = one;
            let (a, b) = areas_of(l.way, 1., l.bend);
            middle += l.wide * one + l.wide * l.wide * (l.from / 2. + l.by * b);
            one += l.wide * (l.from + l.by * a);
        }
        // Without a mean of its own, the second area comes round to where it
        // was, too.
        let mut two = 0.;
        for l in &mut lines[..count] {
            (l.one, l.two) = (l.one - middle, two);
            two = l.second(l.wide);
        }
        Self { lines, count }
    }
    /// The wave between two phases, in `n` places. Each is a mean over the step
    /// before it and the one after, the middle counting most.
    #[inline(always)]
    pub fn sweep(&self, from: f64, by: f64, out: &mut [f32]) {
        let h = by / out.len() as f64;
        let mut k = 0;
        let mut find = |t: f64| {
            let t = t - super::dsp::floor64(t);
            // Mostly the same line as before, or the next one.
            if t < self.lines[k].at {
                k = 0;
            }
            while k + 1 < self.count && t >= self.lines[k + 1].at {
                k += 1;
            }
            (&self.lines[k], t - self.lines[k].at)
        };
        if h.abs() < 1e-6 {
            let (l, off) = find(from);
            let far = patched(l.way.code(), (off * l.over) as f32, l.bend as f32);
            let y = l.from + l.by * far as f64;
            return out.fill(y as f32);
        }
        let scale = 1. / (h * h);
        let mut second = |t: f64| {
            let (l, off) = find(t);
            l.second(off)
        };
        let (mut a, mut b) = (second(from), second(from + h));
        for (j, y) in out.iter_mut().enumerate() {
            let c = second(from + h * (j + 2) as f64);
            *y = ((a - 2. * b + c) * scale) as f32;
            (a, b) = (b, c);
        }
    }
}
impl Line {
    /// The second area, so far into the line.
    #[inline(always)]
    fn second(&self, off: f64) -> f64 {
        let x = off * self.over;
        let (_, b) = areas_of(self.way, x, self.bend);
        self.two + self.one * off + self.wide * self.wide * (self.from * x * x / 2. + self.by * b)
    }
}
