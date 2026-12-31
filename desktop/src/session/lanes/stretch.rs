// SPDX-License-Identifier: GPL-3.0-or-later
//! What can be done with a stretch of a curve: louder and quieter, higher and
//! lower, leaning, longer and shorter, backwards, upside down, and again.
//! Everything outside of the stretch stays as it is.
use super::draw::{inside, lay};
use super::*;
use crate::audio::automation::{cut, turned, unmet, Point, Shape};

pub type Span = (u64, u64);

/// What stays in its place while values are scaled.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Anchor {
    #[default]
    Middle,
    Top,
    Bottom,
}
impl Anchor {
    pub const ALL: [Self; 3] = [Self::Middle, Self::Top, Self::Bottom];
    pub fn name(self) -> &'static str {
        match self {
            Self::Middle => "Middle",
            Self::Top => "Top",
            Self::Bottom => "Bottom",
        }
    }
    fn of(self, points: &[Point]) -> f32 {
        let (low, high) = reach(points);
        match self {
            Self::Middle => (low + high) / 2.,
            Self::Top => high,
            Self::Bottom => low,
        }
    }
}
/// Lowest and highest of some points.
pub fn reach(points: &[Point]) -> (f32, f32) {
    let all = points.iter().map(|p| p.value);
    all.fold((1f32, 0f32), |(a, b), v| (a.min(v), b.max(v)))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Edit {
    Scale(Anchor, f32),
    Shift(f32),
    /// Lift the end of the stretch by this much while its start stays, or the
    /// other way round.
    Tilt {
        by: f32,
        from_end: bool,
    },
    Reverse,
    Mirror,
    /// Leave out points that make no more of a difference than this.
    Thin(f32),
}
impl Edit {
    /// Do it to points over a stretch. `land` gives a value that the setting
    /// can really take.
    pub fn apply(
        self,
        points: &[Point],
        (from, to): Span,
        land: impl Fn(f32) -> f32,
    ) -> Vec<Point> {
        let all = points.iter().copied();
        let long = to.saturating_sub(from).max(1) as f32;
        match self {
            Edit::Scale(anchor, by) => {
                let still = anchor.of(points);
                all.map(|p| Point {
                    value: land((still + (p.value - still) * by).clamp(0., 1.)),
                    ..p
                })
                .collect()
            }
            Edit::Shift(by) => all
                .map(|p| Point {
                    value: land((p.value + by).clamp(0., 1.)),
                    ..p
                })
                .collect(),
            Edit::Tilt { by, from_end } => all
                .map(|p| {
                    let share = (p.at.saturating_sub(from)) as f32 / long;
                    let share = if from_end { 1. - share } else { share };
                    Point {
                        value: land((p.value + by * share).clamp(0., 1.)),
                        ..p
                    }
                })
                .collect(),
            Edit::Mirror => {
                let (low, high) = reach(points);
                all.map(|p| Point {
                    value: land(low + (high - p.value)),
                    ..p
                })
                .collect()
            }
            Edit::Reverse => turned(points, |at| from + (to - at.clamp(from, to))),
            Edit::Thin(close) => draw::thin(points, close),
        }
    }
}
/// Change what a curve does between two frames.
pub fn within(points: &[Point], span: Span, edit: Edit, land: impl Fn(f32) -> f32) -> Vec<Point> {
    if points.is_empty() {
        return vec![];
    }
    let inner = edit.apply(&inside(points, span), span, land);
    lay(points, span, inner)
}
/// The way between two frames on its own, counted from the first. Both ends
/// have a point.
pub fn lift(points: &[Point], (from, to): Span) -> Vec<Point> {
    if points.is_empty() {
        return vec![];
    }
    let mut inner = inside(points, (from, to));
    inner.iter_mut().for_each(|p| p.at -= from);
    inner
}
/// Put such a way down again at another place, of which `len` frames are its
/// own.
pub fn put(points: &[Point], at: u64, len: u64, inner: &[Point]) -> Vec<Point> {
    let inner: Vec<Point> = inner
        .iter()
        .filter(|p| at + p.at <= MAX_FRAMES)
        .map(|p| Point {
            at: at + p.at,
            ..*p
        })
        .collect();
    lay(points, (at, (at + len).min(MAX_FRAMES)), inner)
}
/// Many ways laid down, each at its place and for so many frames. Later ones
/// win. It is quick if they are in order of time.
pub fn put_all(points: Vec<Point>, ways: &[(u64, u64, &[Point])]) -> Vec<Point> {
    let mut done: Vec<Point> = vec![];
    let mut rest = points;
    let mut end = 0;
    for &(at, len, inner) in ways {
        if at < end {
            done.append(&mut rest);
            rest = std::mem::take(&mut done);
        } else {
            // What is ahead of the last point before it stays as it is.
            let near = rest.partition_point(|p| p.at + 1 < at).saturating_sub(1);
            done.extend(rest.drain(..near));
        }
        rest = put(&rest, at, len, inner);
        end = at + len + 1;
    }
    done.append(&mut rest);
    done
}
/// Make a stretch longer or shorter. It keeps its start and covers what comes
/// after it. Where it gets shorter its last value goes on up to there.
pub fn pull(points: &[Point], (from, to): Span, new_to: u64) -> Vec<Point> {
    if points.is_empty() || to <= from {
        return points.to_vec();
    }
    let new_to = new_to.clamp(from + 1, MAX_FRAMES);
    let by = (new_to - from) as f64 / (to - from) as f64;
    let mut inner = inside(points, (from, to));
    for p in &mut inner {
        p.at = from + ((p.at - from) as f64 * by).round() as u64;
    }
    unmet(&mut inner);
    inner.retain(|p| p.at >= from);
    if new_to < to {
        if let Some(p) = inner.last_mut() {
            p.shape = Shape::Hold;
        }
        if let Some(p) = inner.last().copied() {
            inner.push(rest(p, to));
        }
    }
    lay(points, (from, to.max(new_to)), inner)
}
/// The same from the other end: it keeps its end and begins elsewhere. Where it
/// gets shorter its first value is there from the old start on.
pub fn push(points: &[Point], (from, to): Span, new_from: u64) -> Vec<Point> {
    if points.is_empty() || to <= from {
        return points.to_vec();
    }
    let new_from = new_from.min(to - 1);
    let by = (to - new_from) as f64 / (to - from) as f64;
    let mut inner = inside(points, (from, to));
    for p in &mut inner {
        p.at = to - ((to - p.at) as f64 * by).round() as u64;
    }
    unmet(&mut inner);
    inner.retain(|p| p.at >= new_from);
    if new_from > from {
        if let Some(p) = inner.first().copied() {
            inner.insert(0, rest(p, from));
        }
    }
    lay(points, (from.min(new_from), to), inner)
}
/// The stretch again right after itself, so many times.
pub fn again(points: &[Point], (from, to): Span, times: u32) -> Vec<Point> {
    if points.is_empty() || to <= from {
        return points.to_vec();
    }
    let len = to - from;
    let mut round = lift(points, (from, to));
    // Its last frame is the first one of the next round.
    let ends = |p: Option<&Point>| p.copied().unwrap_or(Point::new(0, 0., Shape::Linear));
    let (first, last) = (ends(round.first()), ends(round.last()));
    if (first.value - last.value).abs() > 1e-4 || first.dice != last.dice {
        cut(&mut round, len - 1);
        round.pop();
        if let Some(p) = round.last_mut() {
            p.shape = Shape::Hold;
        }
    } else {
        round.pop();
    }
    let most = (MAX_FRAMES - from) / len;
    let rounds = (u64::from(times) + 1).min(most);
    let mut row: Vec<Point> = vec![];
    for k in 0..rounds {
        let at = from + k * len;
        row.extend(round.iter().map(|p| Point {
            at: at + p.at,
            ..*p
        }));
    }
    let end = from + rounds * len;
    row.push(rest(last, end));
    lay(points, (from, end), row)
}
/// The value and the dice of a point at another place.
fn rest(p: Point, at: u64) -> Point {
    let shape = Shape::Linear;
    Point { at, shape, ..p }
}
