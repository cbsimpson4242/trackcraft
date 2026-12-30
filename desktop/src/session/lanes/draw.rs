// SPDX-License-Identifier: GPL-3.0-or-later
//! What the drawing tools put into a curve: a freehand stroke with no more
//! points than it needs, straight lines, and shapes that repeat on the grid.
use super::*;
use crate::audio::automation::{cut, value, Point, Shape};

/// Smaller jumps than this leave no point behind.
const SAME: f32 = 1e-4;

/// Points in time of a stroke, in any order: whoever draws back over a place
/// means what was drawn last.
#[derive(Clone, Debug, Default)]
pub struct Stroke {
    all: Vec<(u64, f32)>,
    last: Option<(u64, f32)>,
}
impl Stroke {
    /// Go on to a place. What lies between it and the last one is drawn over.
    pub fn to(&mut self, at: u64, v: f32) {
        let from = self.last.map_or(at, |l| l.0);
        let (a, b) = (from.min(at), from.max(at));
        self.all.retain(|p| p.0 < a || p.0 > b);
        self.all.extend(self.last);
        self.all.retain(|p| p.0 != at);
        self.all.push((at, v));
        self.all.sort_by_key(|p| p.0);
        self.last = Some((at, v));
    }
    pub fn samples(&self) -> &[(u64, f32)] {
        &self.all
    }
    pub fn span(&self) -> Option<(u64, u64)> {
        Some((self.all.first()?.0, self.all.last()?.0))
    }
}

/// Fewer points for the same way, none of which is further than `close` from
/// the lines between them. A setting that only takes steps keeps each of them.
pub fn freehand(samples: &[(u64, f32)], close: f32, steps: bool) -> Vec<Point> {
    let Some((&first, rest)) = samples.split_first() else {
        return vec![];
    };
    let shape = if steps { Shape::Hold } else { Shape::Linear };
    let mut out = vec![Point::new(first.0, first.1, shape)];
    if steps {
        for &(at, v) in rest {
            if out.last().is_some_and(|p| p.value != v) {
                out.push(Point::new(at, v, shape));
            }
        }
        return out;
    }
    // Slopes from the last point kept that pass close to everything since.
    let open = (f64::NEG_INFINITY, f64::INFINITY);
    let (mut start, mut end, mut cone) = (first, None::<(u64, f32)>, open);
    for &(at, v) in rest {
        let slope =
            |from: (u64, f32), v: f32| (f64::from(v) - f64::from(from.1)) / (at - from.0) as f64;
        let s = slope(start, v);
        if let Some(e) = end.filter(|_| s < cone.0 || s > cone.1) {
            out.push(Point::new(e.0, e.1, shape));
            (start, cone) = (e, open);
        }
        cone.0 = cone.0.max(slope(start, v - close));
        cone.1 = cone.1.min(slope(start, v + close));
        end = Some((at, v));
    }
    out.extend(end.map(|e| Point::new(e.0, e.1, shape)));
    out
}
/// Leave out points that straight lines do without. Bends and held values are
/// what someone made on purpose, and stay.
pub fn thin(points: &[Point], close: f32) -> Vec<Point> {
    let mut out: Vec<Point> = vec![];
    let mut run: Vec<(u64, f32)> = vec![];
    for p in points {
        run.push((p.at, p.value));
        if p.shape != Shape::Linear {
            let mut some = freehand(&run, close, false);
            if let Some(last) = some.last_mut() {
                last.shape = p.shape;
            }
            out.extend(some);
            run.clear();
        }
    }
    out.extend(freehand(&run, close, false));
    out
}

/// A way from one place to another. Two points on one frame are the later one.
pub fn line(a: (u64, f32), b: (u64, f32), shape: Shape) -> Vec<Point> {
    let (a, b) = if a.0 <= b.0 { (a, b) } else { (b, a) };
    let mut out = vec![
        Point::new(a.0, a.1, shape),
        Point::new(b.0, b.1, Shape::Linear),
    ];
    if a.0 == b.0 {
        out.remove(0);
    }
    out
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Wave {
    #[default]
    Rise,
    Fall,
    Triangle,
    Sine,
    Square,
    Random,
}
impl Wave {
    pub const ALL: [Self; 6] = [
        Self::Rise,
        Self::Fall,
        Self::Triangle,
        Self::Sine,
        Self::Square,
        Self::Random,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Rise => "Ramp up",
            Self::Fall => "Ramp down",
            Self::Triangle => "Triangle",
            Self::Sine => "Sine",
            Self::Square => "Square",
            Self::Random => "Random steps",
        }
    }
}
/// Always the same number from 0 to 1 for a seed and a place in the row.
fn chance(seed: u32, n: u32) -> f32 {
    let mut x = seed.wrapping_mul(0x9E37_79B1) ^ n.wrapping_mul(0x85EB_CA77);
    x = (x ^ (x >> 16)).wrapping_mul(0x7FEB_352D);
    x = (x ^ (x >> 15)).wrapping_mul(0x846C_A68B);
    ((x ^ (x >> 16)) >> 8) as f32 / (1u32 << 24) as f32
}
/// Points that one half of a sine is drawn with.
const FACETS: u32 = 4;

/// A shape once for every period between two frames, from `low` to `high`.
/// `next` gives the frame a period after another one, on the grid of the song.
pub fn wave(
    kind: Wave,
    (from, to): (u64, u64),
    next: impl Fn(u64) -> u64,
    (low, high): (f32, f32),
    seed: u32,
) -> Vec<Point> {
    let mut out: Vec<Point> = vec![];
    let mut put = |at: u64, v: f32, shape: Shape| {
        // A way that is too short for all of its points keeps the last ones.
        while out.last().is_some_and(|p: &Point| p.at >= at) {
            out.pop();
        }
        out.push(Point::new(at, v.clamp(0., 1.), shape));
    };
    let (mut at, mut n) = (from, 0u32);
    while at < to {
        let end = next(at).max(at + 1);
        let long = (end - at) as f64;
        let place = |share: f64| at + (long * share).round() as u64;
        let middle = (low + high) / 2.;
        match kind {
            // The jump back is a held step, which is crossed softly.
            Wave::Rise => {
                put(at, low, Shape::Linear);
                put(end - 1, high, Shape::Hold);
            }
            Wave::Fall => {
                put(at, high, Shape::Linear);
                put(end - 1, low, Shape::Hold);
            }
            Wave::Triangle => {
                put(at, low, Shape::Linear);
                put(place(0.5), high, Shape::Linear);
            }
            Wave::Sine => {
                let turn = std::f32::consts::TAU / (4 * FACETS) as f32;
                let y = |k: f32| (k * turn).xsin();
                for k in 0..4 * FACETS {
                    let k0 = k as f32;
                    // Bent so that the middle of each part is on the sine too.
                    let half = (y(k0 + 0.5) - y(k0)) / (y(k0 + 1.) - y(k0));
                    let bend = (1. / half - 1.).xlog2() / 6.;
                    let v = middle + (high - low) / 2. * y(k0);
                    put(
                        place(f64::from(k) / f64::from(4 * FACETS)),
                        v,
                        Shape::bent(bend),
                    );
                }
            }
            Wave::Square => {
                put(at, high, Shape::Hold);
                put(place(0.5), low, Shape::Hold);
            }
            Wave::Random => put(at, low + (high - low) * chance(seed, n), Shape::Hold),
        }
        (at, n) = (end, n + 1);
    }
    // How the last period ends, or where it was cut off.
    let last = match kind {
        Wave::Triangle => Some(low),
        Wave::Sine => Some((low + high) / 2.),
        _ => None,
    };
    if let Some(v) = last {
        put(at, v, Shape::Linear);
    }
    if at > to || last.is_none() {
        cut(&mut out, to);
        out.retain(|p| p.at <= to);
        if let Some(p) = out.last_mut().filter(|p| p.at == to) {
            p.shape = Shape::Linear;
        }
    }
    if last.is_none() && out.last().is_some_and(|p| p.at == to) {
        // A step just at the end belongs to what comes after it.
        out.pop();
    }
    out
}

/// What a curve does from one frame to another, with a point at each end.
pub(super) fn inside(points: &[Point], (from, to): (u64, u64)) -> Vec<Point> {
    let mut all = points.to_vec();
    if !all.is_empty() {
        cut(&mut all, from);
        cut(&mut all, to);
    }
    all.retain(|p| (from..=to).contains(&p.at));
    all
}
/// Points in the place of what a curve does between two frames, both of them
/// included. Outside of them nothing changes: where the new way does not meet
/// the old one there is a step.
pub fn lay(points: &[Point], (from, to): (u64, u64), mut inner: Vec<Point>) -> Vec<Point> {
    let (Some(first), Some(last)) = (inner.first().copied(), inner.last().copied()) else {
        return erase(points, (from, to));
    };
    if points.is_empty() {
        return inner;
    }
    let split = |at: u64| {
        let mut all = points.to_vec();
        cut(&mut all, at);
        all
    };
    let meets = |p: &Point, at: u64| {
        p.at == at && value(points, at).is_some_and(|v| (v - p.value).abs() <= SAME)
    };
    let mut out = vec![];
    if meets(&first, from) {
        out = split(from);
        out.retain(|p| p.at < from);
    } else if let Some(before) = from.checked_sub(1) {
        out = split(before);
        out.retain(|p| p.at <= before);
        if let Some(p) = out.last_mut() {
            p.shape = Shape::Hold;
        }
    }
    let mut tail = vec![];
    if meets(&last, to) {
        tail = split(to);
        tail.retain(|p| p.at >= to);
        let end = tail.remove(0);
        if let Some(p) = inner.last_mut() {
            p.shape = end.shape;
        }
    } else if to < MAX_FRAMES {
        tail = split(to + 1);
        tail.retain(|p| p.at > to);
        if let Some(p) = inner.last_mut() {
            p.shape = Shape::Hold;
        }
    }
    out.extend(inner);
    out.extend(tail);
    out
}
/// Take away every point between two frames.
pub fn erase(points: &[Point], (from, to): (u64, u64)) -> Vec<Point> {
    let left = points.iter().filter(|p| p.at < from || p.at > to);
    left.copied().collect()
}
