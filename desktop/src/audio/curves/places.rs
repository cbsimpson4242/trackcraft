// SPDX-License-Identifier: GPL-3.0-or-later
//! Every place that draws a curve, and the way from its settings to a drawing
//! and back. What came from a place goes back to it bit for bit.
use super::{Dot, Drawing, Line, Way, MOST};
use crate::audio::{
    modular::{self, Node, POINT},
    modulation::{self, kinds, Modulator, LEAST},
    sound::{self, contour, Module},
};
use anyhow::Result;

/// What a place can do with a curve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    /// Its first and last point stay at the ends.
    pub ends: bool,
    /// Its points stand at even distances, and there are always as many.
    pub even: bool,
    /// It has steps instead of lines.
    pub steps: bool,
    /// Fewest and most points.
    pub least: usize,
    pub most: usize,
    /// It lies around zero, so that a picture shows where that is.
    pub both: bool,
}
const POINTS: Limits = Limits {
    ends: false,
    even: false,
    steps: false,
    least: 2,
    most: MOST,
    both: false,
};

/// Which formula bends the lines of a place.
#[derive(Clone, Copy, PartialEq)]
enum Bends {
    Patch,
    Modulator,
}
fn line_of(bends: Bends, way: Way, bend: f32) -> Line {
    let (own, other) = match bends {
        Bends::Patch => (Line::Bent, Line::Curved),
        Bends::Modulator => (Line::Curved, Line::Bent),
    };
    match way {
        Way::Own if bend == 0. => Line::Straight,
        Way::Own => own,
        Way::Hold => Line::Hold,
        Way::Smooth => Line::Smooth,
        Way::Other => other,
    }
}
fn way_of(bends: Bends, d: &Dot) -> (Way, f32) {
    let own = match bends {
        Bends::Patch => Line::Bent,
        Bends::Modulator => Line::Curved,
    };
    match d.line {
        Line::Straight => (Way::Own, 0.),
        Line::Hold => (Way::Hold, d.bend),
        Line::Smooth => (Way::Smooth, d.bend),
        l if l == own => (Way::Own, d.bend),
        _ => (Way::Other, d.bend),
    }
}
/// The levels of a place that goes from 0 to 1.
fn heights(points: &[Dot]) -> Vec<f64> {
    points.iter().map(|d| d.level).collect()
}
/// A step sequence from the drawing: its steps, if it is one, or what the curve
/// has in the middle of each.
fn sampled(d: &Drawing, now: usize, most: usize) -> Vec<f64> {
    match d.stairs().filter(|n| *n <= most) {
        Some(_) => heights(&d.points),
        None => (0..now)
            .map(|i| d.read((i as f64 + 0.5) / now as f64))
            .collect(),
    }
}
fn stairs(both: bool, levels: &[f32]) -> Drawing {
    let n = levels.len() as f64;
    let dot = |(i, v): (usize, &f32)| Dot::new(i as f64 / n, *v as f64, Line::Hold);
    Drawing::new(both, levels.iter().enumerate().map(dot).collect())
}

// ------------------------------------------------------------- the patch

/// Curves of these modules go around zero whatever they are drawn from. Others
/// take a curve from 0 to 1 as it is.
fn around(kind: modular::Kind) -> bool {
    use modular::Kind as K;
    matches!(kind, K::DrawnWave | K::DrawnLfo | K::DrawnShape)
}
fn stepped(kind: modular::Kind) -> bool {
    matches!(kind, modular::Kind::Steps | modular::Kind::Array)
}
pub fn node_limits(n: &Node) -> Option<Limits> {
    if stepped(n.kind) {
        return Some(Limits {
            steps: true,
            even: true,
            least: 1,
            most: modular::STEPS,
            both: true,
            ..POINTS
        });
    }
    n.kind.drawn().map(|_| Limits {
        ends: true,
        both: true,
        ..POINTS
    })
}
pub fn of_node(n: &Node) -> Option<Drawing> {
    if stepped(n.kind) {
        let count = (n.params[0] as usize).clamp(1, modular::STEPS);
        return Some(stairs(true, &n.params[modular::STEP_HEAD..][..count]));
    }
    let head = n.kind.drawn()?;
    let count = n.points();
    let mut last = 0f32;
    let points = (0..count).map(|k| {
        let q = &n.params[head + 1 + k * POINT..][..POINT];
        // As they are played: none overtakes another.
        last = match k {
            0 => 0.,
            k if k == count - 1 => 1.,
            _ => q[0].clamp(last, 1.),
        };
        Dot {
            at: last as f64,
            level: q[1] as f64,
            line: line_of(Bends::Patch, n.ways.get(k), q[2]),
            bend: q[2],
        }
    });
    let points: Vec<Dot> = points.collect();
    let both = around(n.kind) || points.iter().any(|d| d.level < 0.);
    Some(Drawing::new(both, points))
}
pub fn to_node(n: &mut Node, d: &Drawing) -> Result<()> {
    d.check()?;
    if stepped(n.kind) {
        let now = (n.params[0] as usize).clamp(1, modular::STEPS);
        let all = sampled(d, now, modular::STEPS);
        n.params[0] = all.len() as f32;
        for (to, v) in n.params[modular::STEP_HEAD..].iter_mut().zip(all) {
            *to = v as f32;
        }
        return Ok(());
    }
    let head = n.kind.drawn();
    ensure!(head.is_some(), "This module draws no curve");
    let d = match around(n.kind) {
        true => d.around(),
        false => d.clone(),
    }
    .closed()?;
    n.use_points(d.points.len());
    for (k, q) in d.points.iter().enumerate() {
        let (way, bend) = way_of(Bends::Patch, q);
        n.ways.set(k, way);
        let at = head.unwrap_or(0) + 1 + k * POINT;
        n.params[at..at + POINT].copy_from_slice(&[q.at as f32, q.level as f32, bend]);
    }
    Ok(())
}

// ------------------------------------------------------------ modulators

pub fn modulator_limits(m: &Modulator) -> Option<Limits> {
    use modulation::Kind as K;
    match m.kind {
        K::Drawn | K::Reshape => Some(Limits {
            both: m.both(),
            ..POINTS
        }),
        // Its times are kept as lengths, so its first point is at the start.
        K::Path => Some(Limits {
            ends: true,
            both: m.both(),
            ..POINTS
        }),
        K::Steps => Some(Limits {
            steps: true,
            even: true,
            least: 1,
            most: modulation::STEPS,
            both: m.both(),
            ..POINTS
        }),
        _ if m.drawn() => Some(Limits {
            most: m.rows().map_or(MOST, |r| r.most),
            both: m.both(),
            ..POINTS
        }),
        _ => None,
    }
}
pub fn of_modulator(m: &Modulator) -> Option<Drawing> {
    modulator_limits(m)?;
    let bends = Bends::Modulator;
    let points = match m.kind {
        modulation::Kind::Steps => {
            let all: Vec<f32> = (0..m.used())
                .map(|i| m.param(modulation::STEP_HEAD + i))
                .collect();
            return Some(stairs(false, &all));
        }
        modulation::Kind::Path => {
            let parts: Vec<[f32; 3]> = (0..m.used()).map(|i| m.point(i)).collect();
            let all: f64 = parts.iter().map(|p| p[0] as f64).sum();
            let mut gone = 0.;
            let mut level = m.param(1);
            let mut out = vec![];
            for (i, [ms, to, bend]) in parts.into_iter().enumerate() {
                out.push(Dot {
                    at: gone / all,
                    level: level as f64,
                    line: line_of(bends, m.ways.get(i), bend),
                    bend,
                });
                gone += ms as f64;
                level = to;
            }
            out.push(Dot::new(1., level as f64, Line::Straight));
            out
        }
        _ => {
            let mut last = 0f32;
            let one = |i: usize| {
                let [at, level, bend] = m.point(i);
                last = at.max(last);
                Dot {
                    at: last as f64,
                    level: level as f64,
                    line: line_of(bends, m.ways.get(i), bend),
                    bend,
                }
            };
            (0..m.used()).map(one).collect()
        }
    };
    Some(Drawing::new(false, points))
}
pub fn to_modulator(m: &mut Modulator, d: &Drawing) -> Result<()> {
    d.check()?;
    let limits = modulator_limits(m);
    ensure!(limits.is_some(), "This modulator has no curve");
    let most = limits.map_or(MOST, |l| l.most);
    ensure!(
        d.points.len() <= most || m.kind == modulation::Kind::Steps,
        "This curve has {points} points, and {most} fit here",
        points = d.points.len(),
        most
    );
    let bends = Bends::Modulator;
    let d = d.upward();
    match m.kind {
        modulation::Kind::Steps => {
            let all = sampled(&d, m.used(), modulation::STEPS);
            m.params[0] = all.len() as f32 - 1.;
            for (to, v) in m.params[modulation::STEP_HEAD..].iter_mut().zip(all) {
                *to = v as f32;
            }
        }
        modulation::Kind::Path => {
            let d = d.closed()?;
            // It takes as long as before, unless a segment would be too long.
            let all: f64 = (0..m.used()).map(|i| m.point(i)[0] as f64).sum();
            let wide = d.points.windows(2).map(|w| w[1].at - w[0].at);
            let widest = wide.clone().fold(0., f64::max);
            let most = m.kind.specs()[kinds::PATH_HEAD].max as f64;
            let all = all.min(most / widest.max(1e-9));
            m.params[1] = d.points[0].level as f32;
            m.use_points(d.points.len() - 1);
            for (i, (w, part)) in d.points.windows(2).zip(wide).enumerate() {
                let (way, bend) = way_of(bends, &w[0]);
                m.ways.set(i, way);
                let at = kinds::PATH_HEAD + i * modulation::STAGE_EACH;
                let ms = ((part * all) as f32).clamp(LEAST, most as f32);
                m.params[at..at + 3].copy_from_slice(&[ms, w[1].level as f32, bend]);
            }
        }
        _ => {
            let head = m.rows().map_or(0, |r| r.head);
            m.use_points(d.points.len());
            for (i, q) in d.points.iter().enumerate() {
                let (way, bend) = way_of(bends, q);
                m.ways.set(i, way);
                let at = head + i * kinds::POINT_EACH;
                m.params[at..at + 3].copy_from_slice(&[q.at as f32, q.level as f32, bend]);
            }
        }
    }
    Ok(())
}

// ----------------------------------------------------- the spectral curve

const DEEP: f64 = -48.;
const WIDE: f64 = 72.;
pub fn module_limits(m: &Module) -> Option<Limits> {
    (m.kind == sound::Kind::Contour).then_some(Limits {
        even: true,
        ends: true,
        least: contour::POINTS,
        most: contour::POINTS,
        ..POINTS
    })
}
fn spot(i: usize) -> f64 {
    i as f64 / (contour::POINTS - 1) as f64
}
/// Either of the two curves of the spectral curve, its lowest gain at 0 and its
/// highest at 1.
pub fn of_module(m: &Module, which: usize) -> Option<Drawing> {
    module_limits(m)?;
    let from = contour::HEAD + which.min(1) * contour::POINTS;
    let dot = |i: usize| {
        let level = (m.params[from + i] as f64 - DEEP) / WIDE;
        Dot::new(spot(i), level, Line::Straight)
    };
    let points = (0..contour::POINTS).map(dot).collect();
    Some(Drawing::new(false, points))
}
pub fn to_module(m: &mut Module, which: usize, d: &Drawing) -> Result<()> {
    d.check()?;
    ensure!(module_limits(m).is_some(), "This device draws no curve");
    let d = d.upward();
    let from = contour::HEAD + which.min(1) * contour::POINTS;
    for i in 0..contour::POINTS {
        let db = d.read(spot(i)) * WIDE + DEEP;
        m.params[from + i] = (db as f32).clamp(DEEP as f32, (DEEP + WIDE) as f32);
    }
    Ok(())
}
