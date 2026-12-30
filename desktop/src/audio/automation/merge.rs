// SPDX-License-Identifier: GPL-3.0-or-later
//! One curve that says what several of them came to: the absolute curve of a
//! setting, or where it stands, with everything that is laid over it.
//!
//! Where only one of them moves between two points, that way is kept with its
//! bend. Where several move at once, or where the range ends, the way is made
//! of straight lines that are never further off than `CLOSE`.
//!
//! A held step is crossed over `SOFT` frames when it is played. If anything else
//! moves meanwhile, no one step does the same, and its crossing is drawn.
use super::relative::{Mix, Sum};
use super::*;

/// The most that a straight line may be beside what it stands for: about
/// 110 dB below the whole range.
const CLOSE: f32 = 3e-6;

/// Something that takes part.
struct Voice {
    layer: Option<Layer>,
    drawn: Vec<Point>,
    /// The same with a point at every place where any of them has one.
    points: Vec<Point>,
    /// Steps whose crossing is drawn, by where the new value begins, with the
    /// way that they go.
    crossed: Vec<(u64, f32)>,
}
impl Voice {
    fn new(layer: Option<Layer>, drawn: Vec<Point>) -> Self {
        Self {
            layer,
            drawn,
            points: vec![],
            crossed: vec![],
        }
    }
    fn at(&self, frame: u64) -> f32 {
        let mut v = value(&self.drawn, frame).unwrap_or(0.);
        let i = self.crossed.partition_point(|s| s.0 <= frame);
        for (at, step) in self.crossed[..i].iter().rev() {
            let since = frame - at;
            if since >= SOFT {
                break;
            }
            v -= step * (SOFT - 1 - since) as f32 / SOFT as f32;
        }
        v
    }
    /// Where held values end, and by how much.
    fn steps(&self) -> impl Iterator<Item = (u64, f32)> + '_ {
        let all = self.drawn.windows(2);
        let held = all.filter(|w| w[0].shape == Shape::Hold && w[0].value != w[1].value);
        held.map(|w| (w[1].at, w[1].value - w[0].value))
    }
    /// It is not the same all through some frames, or still crosses a step.
    fn moves(&self, (from, to): (u64, u64)) -> bool {
        let from = from.saturating_sub(SOFT);
        let p = &self.drawn;
        let first = p.partition_point(|p| p.at <= from).max(1) - 1;
        let last = p.partition_point(|p| p.at <= to);
        let part = &p[first..(last + 1).min(p.len())];
        part.windows(2)
            .any(|w| w[0].value != w[1].value && (w[0].shape != Shape::Hold || w[1].at <= to))
    }
    fn holds(&self, k: usize) -> bool {
        self.points[k].shape == Shape::Hold
    }
    fn turns(&self, k: usize) -> bool {
        self.points[k].value != self.points[k + 1].value
    }
    /// A crossing goes on all the way between two frames.
    fn crosses(&self, (from, to): (u64, u64)) -> bool {
        let i = self.crossed.partition_point(|s| s.0 <= from + 1);
        let last = self.crossed[..i].last();
        last.is_some_and(|s| to < s.0 + SOFT)
    }
}
struct Merge {
    mix: Mix,
    voices: Vec<Voice>,
    /// Where the curve goes, held steps are hard ones, so none of them is left.
    hard: bool,
}
impl Merge {
    fn at(&self, frame: u64) -> f32 {
        let mut own = 0.;
        let mut sum = Sum::NONE;
        for v in &self.voices {
            let here = v.at(frame);
            match v.layer {
                None => own = here,
                Some(layer) => self.mix.join(&mut sum, layer, here),
            }
        }
        self.mix.lay(own, sum)
    }
    /// Steps that are not alone while they are crossed are drawn.
    fn cross(&mut self) {
        let of = |(i, v): (usize, &Voice)| {
            let steps: Vec<_> = v.steps().collect();
            let near = |at: u64| {
                let span = (at - 1, at + SOFT - 1);
                let mut others = self.voices.iter().enumerate();
                self.hard
                    || others.any(|(j, o)| j != i && o.moves(span))
                    || steps.iter().any(|s| s.0 != at && s.0.abs_diff(at) < SOFT)
            };
            steps.iter().filter(|s| near(s.0)).copied().collect()
        };
        let all: Vec<Vec<_>> = self.voices.iter().enumerate().map(of).collect();
        for (v, steps) in self.voices.iter_mut().zip(all) {
            v.crossed = steps;
        }
    }
    /// The way from one place to the next, without the point at its end. If a
    /// step follows, the value there stands until the frame before.
    fn way(&self, k: usize, (from, to): (u64, u64), out: &mut Vec<Point>) {
        let first = self.at(from);
        if self.voices.iter().any(|v| v.crosses((from, to))) {
            out.push(Point::new(from, first, Shape::Linear));
            return self.fill((from, first), (to, self.at(to)), out);
        }
        let drawn = |v: &Voice| v.crossed.iter().any(|s| s.0 == to);
        let step = |v: &Voice| v.holds(k) && v.turns(k) && !drawn(v);
        let jumps = self.voices.iter().any(step);
        let mut all = self.voices.iter().filter(|v| !v.holds(k) && v.turns(k));
        let (one, more) = (all.next(), all.next().is_some());
        let Some(one) = one else {
            let shape = if jumps { Shape::Hold } else { Shape::Linear };
            return out.push(Point::new(from, first, shape));
        };
        let last = if jumps { to - 1 } else { to };
        if last == from {
            return out.push(Point::new(from, first, Shape::Hold));
        }
        let end = Point::new(last, self.at(last), Shape::Hold);
        if !more && !self.mix.stepped() {
            // The same way at another height, unless it leaves the range.
            let mut way = vec![one.points[k], one.points[k + 1]];
            cut(&mut way, last);
            let start = Point::new(from, first, way[0].shape);
            let near = |i: u64| {
                let at = from + (last - from) * i / 32;
                (between(&start, &end, at) - self.at(at)).abs() <= CLOSE
            };
            if (1..32).all(near) {
                out.push(start);
                out.extend(jumps.then_some(end));
                return;
            }
        }
        out.push(Point::new(from, first, Shape::Linear));
        self.fill((from, first), (last, end.value), out);
        out.extend(jumps.then_some(end));
    }
    /// Points between two others, as many as are needed.
    fn fill(&self, a: (u64, f32), b: (u64, f32), out: &mut Vec<Point>) {
        if b.0 - a.0 < 2 {
            return;
        }
        let line = |at: u64| a.1 + (b.1 - a.1) * ((at - a.0) as f32 / (b.0 - a.0) as f32);
        // Not in even parts, so that no wave hides between them.
        let near = |t: &f64| {
            let at = a.0 + ((b.0 - a.0) as f64 * t) as u64;
            (self.at(at) - line(at)).abs() <= CLOSE
        };
        if [0.5, 0.25, 0.75, 0.13, 0.87, 0.38, 0.62].iter().all(near) {
            return;
        }
        let at = a.0 + (b.0 - a.0) / 2;
        let middle = (at, self.at(at));
        self.fill(a, middle, out);
        out.push(Point::new(middle.0, middle.1, Shape::Linear));
        self.fill(middle, b, out);
    }
    fn whole(mut self) -> Vec<Point> {
        // Steps of a setting with few of them stay steps.
        if !self.mix.stepped() {
            self.cross();
        }
        let drawn = self.voices.iter().flat_map(|v| &v.drawn).map(|p| p.at);
        let crossed = self.voices.iter().flat_map(|v| &v.crossed);
        let crossed = crossed.flat_map(|s| [s.0 - 1, s.0 + SOFT - 1]);
        let mut times: Vec<u64> = drawn.chain(crossed).collect();
        times.sort_unstable();
        times.dedup();
        for v in &mut self.voices {
            v.points = v.drawn.clone();
            for at in &times {
                cut(&mut v.points, *at);
            }
        }
        let mut out = vec![];
        for (k, t) in times.windows(2).enumerate() {
            self.way(k, (t[0], t[1]), &mut out);
        }
        out.extend(
            times
                .last()
                .map(|end| Point::new(*end, self.at(*end), Shape::Linear)),
        );
        // Along one value its two ends say all.
        let mut kept: Vec<Point> = Vec::with_capacity(out.len());
        for (i, p) in out.iter().enumerate() {
            let idle = match (kept.last(), out.get(i + 1)) {
                (Some(a), Some(b)) => a.value == p.value && p.value == b.value,
                _ => false,
            };
            if !idle {
                kept.push(*p);
            }
        }
        kept
    }
}

/// The points of a curve as any curve would have them that sounds the same. The
/// older envelopes jump at held steps, from one frame to the next.
pub fn soft(s: &Session, owner: Owner, param: &Param) -> Option<Vec<Point>> {
    let mut all = points(s, owner, param)?;
    let older = !curves(s, owner).iter().any(|c| c.param == *param);
    if param.envelope() && older && all.iter().any(|p| p.shape == Shape::Hold) {
        for k in (1..all.len()).rev() {
            let (a, b) = (all[k - 1], all[k].at);
            if b > a.at + 1 && a.shape == Shape::Hold {
                all.insert(k, Point::new(b - 1, a.value, a.shape));
            }
        }
        all.iter_mut().for_each(|p| p.shape = Shape::Linear);
    }
    Some(all)
}
/// What the curves of a setting come to on the timeline, those of the clips
/// there among them. None if nothing is laid over it. Curves that are switched
/// off should be left out of the project before.
pub fn merged(s: &Session, owner: Owner, param: &Param) -> Option<Vec<Point>> {
    let param = param.base();
    let of_clips = |p: &Param| match owner {
        Owner::Track(i) => laid(s, i, p),
        _ => None,
    };
    let mut over = vec![];
    for layer in Layer::ALL {
        let p = param.kind(Some(layer));
        let both = [points(s, owner, &p), of_clips(&p)];
        over.extend(both.into_iter().flatten().map(|p| (layer, p)));
    }
    let own = of_clips(param).or_else(|| soft(s, owner, param));
    together(s, owner, param, own, over)
}
/// The same for a clip on its own, by its source frames, over where the setting
/// stands.
pub fn merged_clip(s: &Session, owner: Owner, c: &Clip, param: &Param) -> Option<Vec<Point>> {
    let param = param.base();
    let find = |p: &Param| {
        let curve = c.curves.iter().find(|x| x.param == *p);
        curve.map(|x| x.points.clone())
    };
    let over = Layer::ALL.into_iter();
    let over = over.filter_map(|l| Some((l, find(&param.kind(Some(l)))?)));
    together(s, owner, param, find(param), over.collect())
}
fn together(
    s: &Session,
    owner: Owner,
    param: &Param,
    own: Option<Vec<Point>>,
    mut over: Vec<(Layer, Vec<Point>)>,
) -> Option<Vec<Point>> {
    over.retain(|(l, p)| !p.is_empty() && relative::takes(s, owner, *l, param));
    if over.is_empty() {
        return None;
    }
    let own = match own.filter(|p| !p.is_empty()) {
        Some(p) => p,
        None => vec![Point::new(0, read(s, owner, param)?, Shape::Linear)],
    };
    // What they come to is one curve without dice: that of the first pass.
    let first = Throw {
        seed: s.play.throws(),
        pass: Pass::FIRST,
    };
    let own = dice::thrown(&own, first);
    let over = over.into_iter();
    let over = over.map(|(l, p)| Voice::new(Some(l), dice::thrown(&p, first)));
    let merge = Merge {
        mix: relative::mix(s, owner, param)?,
        voices: over.chain([Voice::new(None, own)]).collect(),
        hard: param.envelope(),
    };
    Some(merge.whole())
}
