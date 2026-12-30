// SPDX-License-Identifier: GPL-3.0-or-later
//! Curves that people draw, wherever in the program they do so.
//!
//! Every place that draws one keeps it in settings of its own: modules of a
//! patch, modulators, the spectral curve. A [`Drawing`] is the same curve
//! without its place, so that it can be kept in a file and used anywhere.
//! [`places`] has the way there and back, and [`built_in`] the curves that come
//! with the program.
//!
//! The line from one point to the next is one of a few kinds. The modules of a
//! patch and the modulators bend theirs by different formulas, and keep doing
//! so. A curve that comes from the other side brings its formula along, which
//! is what a [`Way`] beside the settings of a point says.
use super::automation::ease;
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

pub mod built_in;
pub mod places;
#[cfg(test)]
mod tests;

/// Most points of a curve.
pub const MOST: usize = 64;

/// How a place gets from a point to the next, apart from its settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Way {
    /// By its bend, in the way of that place.
    #[default]
    Own,
    /// Stays, and jumps at the end.
    Hold,
    /// Slow at both ends.
    Smooth,
    /// By its bend, in the way of the other places.
    Other,
}
impl Way {
    pub fn code(self) -> f32 {
        self as usize as f32
    }
    pub fn of(x: f32) -> Self {
        [Self::Own, Self::Hold, Self::Smooth, Self::Other][(x as usize).min(3)]
    }
}
/// The ways of all points, up to the last one that is not that of its place.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Ways(Vec<Way>);
impl Ways {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn valid(&self) -> bool {
        self.0.len() <= MOST && self.0.last() != Some(&Way::Own)
    }
    pub fn get(&self, i: usize) -> Way {
        self.0.get(i).copied().unwrap_or_default()
    }
    pub fn set(&mut self, i: usize, way: Way) {
        if i >= MOST {
            return;
        }
        if self.0.len() <= i {
            self.0.resize(i + 1, Way::Own);
        }
        self.0[i] = way;
        self.tidy();
    }
    /// Make room for a new point.
    pub fn insert(&mut self, i: usize) {
        if i < self.0.len() {
            self.0.insert(i, Way::Own);
            self.0.truncate(MOST);
            self.tidy();
        }
    }
    pub fn remove(&mut self, i: usize) {
        if i < self.0.len() {
            self.0.remove(i);
            self.tidy();
        }
    }
    /// Nothing is known of points from here on.
    pub fn cut(&mut self, count: usize) {
        self.0.truncate(count);
        self.tidy();
    }
    fn tidy(&mut self) {
        while self.0.last() == Some(&Way::Own) {
            self.0.pop();
        }
    }
    /// As numbers behind the settings of a curve, for whoever plays it. None at
    /// all where every line is that of its place.
    pub fn codes(&self) -> impl Iterator<Item = f32> + '_ {
        let count = if self.is_empty() { 0 } else { MOST };
        (0..count).map(|i| self.get(i).code())
    }
}

/// Bent early for positive values and late for negative ones: a mix of a
/// straight line and a power. This is how the modules of a patch bend.
#[inline(always)]
pub fn power(x: f32, bend: f32) -> f32 {
    let p = if bend > 0. {
        let u = 1. - x;
        1. - u * u * u * u
    } else {
        x * x * x * x
    };
    x + (p - x) * bend.abs()
}
/// Slow at both ends.
#[inline(always)]
pub fn smooth(x: f32) -> f32 {
    x * x * (3. - 2. * x)
}
/// How far the way to the next point has got in a module of a patch. `way` is
/// one of [`Ways::codes`].
#[inline(always)]
pub fn patched(way: f32, x: f32, bend: f32) -> f32 {
    if way < 0.5 {
        power(x, bend)
    } else {
        other(way, x, || ease(x, bend))
    }
}
/// The same in a modulator, which is late for positive bends.
#[inline(always)]
pub fn modulated(way: f32, x: f32, bend: f32) -> f32 {
    if way < 0.5 {
        ease(x, bend)
    } else {
        other(way, x, || power(x, bend))
    }
}
#[inline(always)]
fn other(way: f32, x: f32, bent: impl FnOnce() -> f32) -> f32 {
    match Way::of(way) {
        Way::Hold => f32::from(x >= 1.),
        Way::Smooth => smooth(x),
        _ => bent(),
    }
}

/// The line from a point to the next one, as a file has it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Line {
    Hold,
    #[default]
    #[serde(rename = "line")]
    Straight,
    /// Bent as in a patch.
    Bent,
    /// Bent as in a modulator.
    Curved,
    Smooth,
}
impl Line {
    /// What a person chooses among. Both bent ones are the same to them.
    pub const NAMES: [&'static str; 4] = ["Hold", "Line", "Bent", "S-shape"];
    pub fn choice(self) -> usize {
        match self {
            Self::Hold => 0,
            Self::Straight => 1,
            Self::Bent | Self::Curved => 2,
            Self::Smooth => 3,
        }
    }
    pub fn name(self) -> &'static str {
        Self::NAMES[self.choice()]
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "Wire", into = "Wire")]
pub struct Dot {
    /// Place from 0 to 1.
    pub at: f64,
    /// 0 to 1, or -1 to 1 for a curve around zero.
    pub level: f64,
    pub line: Line,
    pub bend: f32,
}
type Wire = (f64, f64, Line, f32);
impl From<Wire> for Dot {
    fn from((at, level, line, bend): Wire) -> Self {
        Self {
            at,
            level,
            line,
            bend,
        }
    }
}
impl From<Dot> for Wire {
    fn from(d: Dot) -> Self {
        (d.at, d.level, d.line, d.bend)
    }
}
impl Dot {
    pub fn new(at: f64, level: f64, line: Line) -> Self {
        Self {
            at,
            level,
            line,
            bend: 0.,
        }
    }
    pub fn bent(at: f64, level: f64, bend: f32) -> Self {
        Self {
            at,
            level,
            line: if bend == 0. {
                Line::Straight
            } else {
                Line::Bent
            },
            bend,
        }
    }
    /// How far the way to the next point has got.
    fn way(&self, x: f64) -> f64 {
        let t = x as f32;
        match self.line {
            Line::Hold => f64::from(x >= 1.),
            Line::Straight => x,
            Line::Bent => power(t, self.bend) as f64,
            Line::Curved => ease(t, self.bend) as f64,
            Line::Smooth => x * x * (3. - 2. * x),
        }
    }
}

/// A curve without its place. Its ends extend to both sides.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Drawing {
    /// It lies around zero. Otherwise it goes from 0 to 1.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub both: bool,
    pub points: Vec<Dot>,
}
impl Drawing {
    pub fn new(both: bool, points: Vec<Dot>) -> Self {
        Self { both, points }
    }
    pub fn low(&self) -> f64 {
        if self.both {
            -1.
        } else {
            0.
        }
    }
    pub fn check(&self) -> Result<()> {
        let p = &self.points;
        ensure!(!p.is_empty(), "This curve has no points");
        ensure!(p.len() <= MOST, "A curve has up to {MOST} points");
        let low = self.low();
        ensure!(
            p.windows(2).all(|w| w[0].at <= w[1].at)
                && p.iter().all(|d| (0. ..=1.).contains(&d.at)
                    && (low..=1.).contains(&d.level)
                    && (-1. ..=1.).contains(&d.bend)),
            "Points of this curve are out of range"
        );
        Ok(())
    }
    pub fn read(&self, x: f64) -> f64 {
        let next = self.points.iter().position(|d| d.at > x);
        let next = next.unwrap_or(self.points.len());
        let from = next.checked_sub(1).map(|i| self.points[i]);
        match (from, self.points.get(next)) {
            (Some(a), Some(b)) => a.level + (b.level - a.level) * a.way((x - a.at) / (b.at - a.at)),
            (Some(a), None) => a.level,
            (None, Some(b)) => b.level,
            (None, None) => 0.,
        }
    }
    /// Its heights from 0 to 1 at so many places, for a small picture.
    pub fn picture(&self, count: usize) -> Vec<f32> {
        let low = self.low();
        let one = |i: usize| self.read(i as f64 / (count - 1).max(1) as f64);
        (0..count)
            .map(|i| ((one(i) - low) / (1. - low)) as f32)
            .collect()
    }
    /// The same between 0 and 1.
    pub fn upward(&self) -> Self {
        let mut out = self.clone();
        if out.both {
            out.points
                .iter_mut()
                .for_each(|d| d.level = (d.level + 1.) / 2.);
            out.both = false;
        }
        out
    }
    /// The same around zero.
    pub fn around(&self) -> Self {
        let mut out = self.clone();
        if !out.both {
            out.points
                .iter_mut()
                .for_each(|d| d.level = 2. * d.level - 1.);
            out.both = true;
        }
        out
    }
    /// With a point at either end, for places that need them there.
    pub fn closed(&self) -> Result<Self> {
        let mut out = self.clone();
        if let Some(a) = self.points.first().filter(|d| d.at > 0.) {
            out.points.insert(0, Dot::new(0., a.level, Line::Straight));
        }
        if let Some(b) = self
            .points
            .last()
            .filter(|d| d.at < 1. || out.points.len() < 2)
        {
            out.points.push(Dot::new(1., b.level, Line::Straight));
        }
        ensure!(
            out.points.len() <= MOST,
            "This curve needs a point more than fits here"
        );
        Ok(out)
    }
    /// How many even steps it is made of, if it is made of nothing else.
    pub fn stairs(&self) -> Option<usize> {
        let n = self.points.len();
        let even = |(i, d): (usize, &Dot)| d.at == i as f64 / n as f64 && d.line == Line::Hold;
        (n > 0 && self.points.iter().enumerate().all(even)).then_some(n)
    }

    // -------------------------------------------------------------- editing

    /// Add a point, on the curve unless it has a level. Returns its place among
    /// the others.
    pub fn add(&mut self, at: f64, level: Option<f64>) -> Option<usize> {
        if self.points.len() >= MOST {
            return None;
        }
        let at = at.clamp(0., 1.);
        let level = level.unwrap_or_else(|| self.read(at));
        let i = self.points.iter().position(|d| d.at > at);
        let i = i.unwrap_or(self.points.len());
        let line = match i.checked_sub(1).map(|j| self.points[j].line) {
            Some(Line::Hold) => Line::Hold,
            Some(Line::Smooth) => Line::Smooth,
            _ => Line::Straight,
        };
        let level = level.clamp(self.low(), 1.);
        self.points.insert(i, Dot::new(at, level, line));
        Some(i)
    }
    /// Move a point, between those beside it. `ends` stay where they are.
    pub fn shift(&mut self, i: usize, at: f64, level: f64, ends: bool) {
        let n = self.points.len();
        if i >= n {
            return;
        }
        let low = i.checked_sub(1).map_or(0., |j| self.points[j].at);
        let high = self.points.get(i + 1).map_or(1., |d| d.at);
        let level = level.clamp(self.low(), 1.);
        let d = &mut self.points[i];
        d.level = level;
        if !(ends && (i == 0 || i + 1 == n)) {
            d.at = at.clamp(low, high.max(low));
        }
    }
    /// The time the other way round.
    pub fn backward(&self) -> Self {
        let n = self.points.len();
        let mut out = self.clone();
        for (i, d) in self.points.iter().rev().enumerate() {
            // A line belongs to the point it starts from, so it changes hands.
            let line = (n - 1 - i).checked_sub(1).map(|j| self.points[j]);
            let line = line.unwrap_or_default();
            out.points[i] = Dot {
                at: 1. - d.at,
                level: d.level,
                line: line.line,
                bend: -line.bend,
            };
        }
        // One that stays before it jumps would now jump first.
        for i in 0..n.saturating_sub(1) {
            if out.points[i].line == Line::Hold {
                out.points[i].level = out.points[i + 1].level;
            }
        }
        // It went on with the last level up to the end, which comes first now.
        let last = self.points.last().filter(|d| d.at < 1.);
        if let (Some(last), Some(Line::Hold)) = (last, out.points.first().map(|d| d.line)) {
            out.points.insert(0, Dot::new(0., last.level, Line::Hold));
            // The one at the other end then says nothing new.
            let spare = out.points[n].at == 1. && out.points[n - 1].line == Line::Hold;
            if spare || n == MOST {
                out.points.pop();
            }
        }
        out
    }
    /// Upside down.
    pub fn turned(&self) -> Self {
        let mut out = self.clone();
        let top = 1. + self.low();
        out.points.iter_mut().for_each(|d| d.level = top - d.level);
        out
    }
}

/// So many parts across and up that points keep to. Zero for none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grid {
    pub across: usize,
    pub up: usize,
}
impl Default for Grid {
    fn default() -> Self {
        Self { across: 16, up: 0 }
    }
}
impl Grid {
    pub const PARTS: [usize; 11] = [0, 2, 3, 4, 6, 8, 12, 16, 24, 32, 64];
    pub fn time(self, at: f64) -> f64 {
        Self::near(self.across, at)
    }
    /// Levels are divided between the lowest and the highest.
    pub fn level(self, low: f64, level: f64) -> f64 {
        low + Self::near(self.up, (level - low) / (1. - low)) * (1. - low)
    }
    fn near(parts: usize, x: f64) -> f64 {
        match parts {
            0 => x,
            n => (x * n as f64).round() / n as f64,
        }
    }
}
