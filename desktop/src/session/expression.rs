// SPDX-License-Identifier: GPL-3.0-or-later
//! What a note does while it sounds: curves of pitch, pressure, timbre, gain
//! and pan over its life, and the wire formats that carry them.
//!
//! A curve is kept as points from 0, the attack, to `LIFE`, the release, so it
//! goes with the note through any edit of its place and length. The points are
//! interned: equal curves are one block of memory that lives as long as the
//! program, and a note only holds a reference. Notes stay plain values, copies
//! cost nothing, and no thread ever has to free one.
//!
//! The older end points in `sequence::Expression` go on working. A curve takes
//! the place of the end points of its own lane.
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    sync::{Mutex, OnceLock},
};

/// What can change while a note sounds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lane {
    /// Cents, up to eight octaves either way.
    Pitch,
    /// Thousandths, from 0.
    Pressure,
    /// Thousandths to either side of 0.
    Timbre,
    /// Thousandths of the note's own level.
    Gain,
    /// Thousandths to either side of the middle.
    Pan,
}
impl Lane {
    pub const ALL: [Self; 5] = [
        Self::Pitch,
        Self::Pressure,
        Self::Timbre,
        Self::Gain,
        Self::Pan,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Pitch => "Pitch",
            Self::Pressure => "Pressure",
            Self::Timbre => "Timbre",
            Self::Gain => "Gain",
            Self::Pan => "Pan",
        }
    }
    /// Lowest and highest value.
    pub fn range(self) -> (i16, i16) {
        match self {
            Self::Pitch => (-9600, 9600),
            Self::Pressure => (0, 1000),
            Self::Timbre | Self::Pan => (-1000, 1000),
            Self::Gain => (0, 4000),
        }
    }
    /// The value of a note without a curve.
    pub fn rest(self) -> i16 {
        match self {
            Self::Gain => 1000,
            _ => 0,
        }
    }
    /// In semitones, or as a share of one.
    pub fn plain(self, value: f32) -> f32 {
        match self {
            Self::Pitch => value / 100.,
            _ => value / 1000.,
        }
    }
    pub fn fit(self, value: f32) -> i16 {
        let (low, high) = self.range();
        value.round().clamp(low as f32, high as f32) as i16
    }
    pub fn show(self, value: i16) -> String {
        match self {
            Self::Pitch => format!("{:+.2} st", value as f32 / 100.),
            Self::Pressure => format!("{:.0}%", value as f32 / 10.),
            Self::Timbre => format!("{:+.0}%", value as f32 / 10.),
            Self::Gain if value == 0 => "-inf dB".into(),
            Self::Gain => format!("{:+.1} dB", 20. * (value as f32 / 1000.).log10()),
            Self::Pan => match value / 10 {
                0 => "C".into(),
                n if n < 0 => format!("{} L", -n),
                n => format!("{n} R"),
            },
        }
    }
    /// How far a recorded line may be from what was played. Nobody hears two
    /// cents, and the rest comes in 127 steps.
    fn close(self) -> f32 {
        match self {
            Self::Pitch => 2.,
            Self::Gain => 10.,
            _ => 5.,
        }
    }
}

/// The time of the release. The attack is at 0.
pub const LIFE: u16 = u16::MAX;
/// Most points in one lane of a note.
pub const MAX_POINTS: usize = 512;
pub type Point = (u16, i16);

/// One lane of one note, with what playing it needs.
#[derive(Debug)]
pub struct Line {
    points: Box<[Point]>,
    /// For pitch, what `gained` has added up by each point, where the life of
    /// the note is one.
    areas: Box<[f64]>,
}
impl PartialEq for Line {
    fn eq(&self, other: &Self) -> bool {
        self.points == other.points
    }
}
impl Eq for Line {}
impl PartialOrd for Line {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Line {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.points.cmp(&other.points)
    }
}
impl std::hash::Hash for Line {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.points.hash(state)
    }
}
/// Cents to a factor of frequency.
fn ratio(cents: f64) -> f64 {
    (cents / 1200.).exp2()
}
/// The mean factor over a straight line from one pitch to another.
fn mean(from: f64, to: f64) -> f64 {
    let bend = (to - from) / 1200. * std::f64::consts::LN_2;
    if bend.abs() < 1e-6 {
        return ratio((from + to) / 2.);
    }
    (ratio(to) - ratio(from)) / bend
}
impl Line {
    fn new(points: Vec<Point>) -> Self {
        let (mut sum, mut from) = (0., (0, points[0].1));
        let add = |&p: &Point| {
            let width = (p.0 - from.0) as f64 / LIFE as f64;
            sum += width * mean(from.1 as f64, p.1 as f64);
            from = p;
            sum
        };
        let areas = points.iter().map(add).collect();
        Self {
            areas,
            points: points.into(),
        }
    }
    /// What an oscillator has gained after `at` frames of a note of so many,
    /// and the factor of its frequency there. It is worked out from the attack
    /// for any frame, so every stretch of a note comes out the same.
    pub fn gained(&self, frames: f64, at: f64) -> (f64, f64) {
        let life = LIFE as f64;
        let t = at / frames * life;
        let i = self.points.partition_point(|p| p.0 as f64 <= t);
        let (a, sum) = match i.checked_sub(1) {
            Some(j) => (self.points[j], self.areas[j]),
            None => ((0, self.points[0].1), 0.),
        };
        let (cents, past) = (a.1 as f64, t - a.0 as f64);
        let here = match self.points.get(i) {
            Some(b) if b.0 > a.0 => cents + (b.1 as f64 - cents) * past / (b.0 - a.0) as f64,
            _ => cents,
        };
        (
            (sum + past / life * mean(cents, here)) * frames,
            ratio(here),
        )
    }
    pub fn points(&self) -> &[Point] {
        &self.points
    }
    pub fn lowest(&self) -> i16 {
        self.points.iter().map(|p| p.1).min().unwrap_or(0)
    }
    /// The value at a time from 0 to 1. The ends extend to both sides.
    pub fn at(&self, t: f64) -> f32 {
        let t = t.clamp(0., 1.) * LIFE as f64;
        let i = self.points.partition_point(|p| p.0 as f64 <= t);
        value(&self.points, i, t)
    }
}
/// The value of any points at a time. The ends extend to both sides.
pub fn read(points: &[Point], t: u16) -> f32 {
    value(points, points.partition_point(|p| p.0 <= t), t as f64)
}
fn value(points: &[Point], next: usize, t: f64) -> f32 {
    match (next.checked_sub(1).map(|i| points[i]), points.get(next)) {
        (Some(a), Some(b)) => {
            let share = (t - a.0 as f64) / (b.0 - a.0) as f64;
            a.1 as f32 + (b.1 as f32 - a.1 as f32) * share as f32
        }
        (Some(a), None) => a.1 as f32,
        (None, b) => b.map_or(0., |b| b.1 as f32),
    }
}

#[derive(Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct Shapes {
    lines: [Option<Line>; 5],
}
/// The curves of one note, if it has any.
#[derive(Clone, Copy, Default, Serialize, Deserialize)]
#[serde(try_from = "Stored", into = "Stored")]
pub struct Curves(Option<&'static Shapes>);
/// Times and values in turn, by lane.
type Stored = BTreeMap<Lane, Vec<i32>>;

impl std::fmt::Debug for Curves {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_map()
            .entries(Lane::ALL.iter().filter_map(|&l| Some((l, self.points(l)?))))
            .finish()
    }
}
impl PartialEq for Curves {
    fn eq(&self, other: &Self) -> bool {
        // Equal curves are the same memory.
        match (self.0, other.0) {
            (Some(a), Some(b)) => std::ptr::eq(a, b),
            (a, b) => a.is_none() == b.is_none(),
        }
    }
}
impl Eq for Curves {}
impl PartialOrd for Curves {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Curves {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        if self == other {
            return std::cmp::Ordering::Equal;
        }
        self.0.cmp(&other.0)
    }
}
impl From<Curves> for Stored {
    fn from(c: Curves) -> Self {
        let flat = |points: &[Point]| {
            let pairs = points.iter().flat_map(|p| [p.0 as i32, p.1 as i32]);
            pairs.collect()
        };
        let lanes = Lane::ALL.iter();
        lanes
            .filter_map(|&l| Some((l, flat(c.points(l)?))))
            .collect()
    }
}
impl TryFrom<Stored> for Curves {
    type Error = anyhow::Error;
    fn try_from(all: Stored) -> Result<Self> {
        let mut lines = [const { vec![] }; 5];
        for (lane, flat) in all {
            ensure!(
                flat.len().is_multiple_of(2) && (2..=MAX_POINTS * 2).contains(&flat.len()),
                "Bad note curve"
            );
            let (low, high) = lane.range();
            for p in flat.chunks_exact(2) {
                ensure!(
                    (0..=LIFE as i32).contains(&p[0]) && (low as i32..=high as i32).contains(&p[1]),
                    "Note curve out of range"
                );
                lines[lane as usize].push((p[0] as u16, p[1] as i16));
            }
            let points = &lines[lane as usize];
            ensure!(
                points.windows(2).all(|w| w[0].0 < w[1].0),
                "Note curve out of order"
            );
        }
        Ok(Self::of(lines))
    }
}

impl Curves {
    /// Keep these points, in order of time and one at a time, for good. Empty
    /// lanes have no curve.
    fn of(lines: [Vec<Point>; 5]) -> Self {
        if lines.iter().all(Vec::is_empty) {
            return Self(None);
        }
        let shapes = Shapes {
            lines: lines.map(|points| (!points.is_empty()).then(|| Line::new(points))),
        };
        static ALL: OnceLock<Mutex<HashSet<&'static Shapes>>> = OnceLock::new();
        let mut all = ALL
            .get_or_init(Default::default)
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(old) = all.get(&shapes) {
            return Self(Some(old));
        }
        let new: &'static Shapes = Box::leak(Box::new(shapes));
        all.insert(new);
        Self(Some(new))
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }
    pub fn line(&self, lane: Lane) -> Option<&'static Line> {
        self.0?.lines[lane as usize].as_ref()
    }
    pub fn points(&self, lane: Lane) -> Option<&'static [Point]> {
        self.line(lane).map(Line::points)
    }
    fn lines(&self) -> [Vec<Point>; 5] {
        Lane::ALL.map(|l| self.points(l).unwrap_or_default().to_vec())
    }
    /// The same with other points in one lane, or none. Values and times are
    /// put in order and range, and the last of several at one time counts.
    pub fn with(&self, lane: Lane, mut points: Vec<Point>) -> Self {
        let (low, high) = lane.range();
        points.iter_mut().for_each(|p| p.1 = p.1.clamp(low, high));
        points.sort_by_key(|p| p.0);
        points.reverse();
        points.dedup_by_key(|p| p.0);
        points.reverse();
        if points.len() > MAX_POINTS {
            points = thin(&points, lane.close(), MAX_POINTS);
        }
        let mut lines = self.lines();
        lines[lane as usize] = points;
        Self::of(lines)
    }
    /// What is left of the curves between two shares of the note's life, as
    /// curves of the shorter note.
    pub fn cut(&self, from: f64, to: f64) -> Self {
        if self.is_empty() || (from <= 0. && to >= 1.) || to <= from {
            return *self;
        }
        let cut = |l: Lane| -> Vec<Point> {
            let Some(line) = self.line(l) else {
                return vec![];
            };
            let place = |t: f64| ((t - from) / (to - from) * LIFE as f64).round() as u16;
            let inside = |p: &&Point| {
                let t = p.0 as f64 / LIFE as f64;
                t > from && t < to
            };
            let kept = line.points.iter().filter(inside);
            let kept = kept.map(|p| (place(p.0 as f64 / LIFE as f64), p.1));
            let mut out = vec![(0, l.fit(line.at(from)))];
            out.extend(kept);
            out.push((LIFE, l.fit(line.at(to))));
            out.dedup_by_key(|p| p.0);
            if out.iter().all(|p| p.1 == out[0].1) {
                out.truncate(1);
            }
            out
        };
        Self::of(Lane::ALL.map(cut))
    }
}

/// Points that stay within `close` of all given ones, and at most `most`.
pub fn thin(points: &[Point], close: f32, most: usize) -> Vec<Point> {
    let mut close = close as f64;
    loop {
        let out = corridor(points, close);
        if out.len() <= most.max(2) {
            return out;
        }
        close *= 1.6;
    }
}
fn corridor(points: &[Point], close: f64) -> Vec<Point> {
    let Some(&first) = points.first() else {
        return vec![];
    };
    let mut out = vec![first];
    let (mut low, mut high) = (f64::NEG_INFINITY, f64::INFINITY);
    let mut last = first;
    for &p in &points[1..] {
        let start = out[out.len() - 1];
        let slope = |start: Point, v: f64| (v - start.1 as f64) / (p.0 - start.0).max(1) as f64;
        let s = slope(start, p.1 as f64);
        let mut from = start;
        if last != start && (s < low || s > high) {
            out.push(last);
            from = last;
            (low, high) = (f64::NEG_INFINITY, f64::INFINITY);
        }
        low = low.max(slope(from, p.1 as f64 - close));
        high = high.min(slope(from, p.1 as f64 + close));
        last = p;
    }
    if last != first {
        out.push(last);
    }
    // A line that does not move needs one point.
    if out.iter().all(|p| p.1 == first.1) {
        out.truncate(1);
    }
    out
}

// -------------------------------------------------------------- recording

/// Collects one lane of a held note as it comes in. The lanes that a device
/// can move all rest at zero.
#[derive(Clone, Debug, Default)]
pub struct Trail {
    /// Ticks from the attack, and values.
    all: Vec<(u32, i16)>,
}
impl Trail {
    /// A line of one short note can come in a thousand times a second for
    /// minutes. Ends of long straight parts are all that is ever needed.
    const ROOM: usize = 8192;
    pub fn push(&mut self, tick: u32, value: i16) {
        if self.all.is_empty() && tick > 0 {
            self.all.push((0, 0));
        }
        if let Some(last) = self.all.last_mut() {
            if last.1 == value {
                return;
            }
            if last.0 >= tick {
                last.1 = value;
                return;
            }
        }
        if self.all.len() < Self::ROOM {
            // It stood still until just before.
            if let Some(&(at, old)) = self.all.last() {
                if tick - at > 24 {
                    self.all.push((tick - 1, old));
                }
            }
            self.all.push((tick, value));
        }
    }
    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }
    pub fn last(&self) -> Option<i16> {
        self.all.last().map(|p| p.1)
    }
    /// The curve over a note of this length, thinned.
    pub fn curve(&self, lane: Lane, len: u32) -> Vec<Point> {
        let len = len.max(1) as f64;
        let place = |t: u32| ((t as f64 / len).min(1.) * LIFE as f64).round() as u16;
        let mut points: Vec<Point> = vec![];
        for &(t, v) in &self.all {
            let p = (place(t), v);
            match points.last_mut() {
                Some(last) if last.0 == p.0 => *last = p,
                _ => points.push(p),
            }
        }
        if points.iter().all(|p| p.1 == lane.rest()) {
            return vec![];
        }
        thin(&points, lane.close(), MAX_POINTS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equal_curves_are_one_and_unequal_ones_keep_an_order() -> Result<()> {
        let a = Curves::default().with(Lane::Pitch, vec![(0, 0), (LIFE, 200)]);
        let b = Curves::default().with(Lane::Pitch, vec![(LIFE, 200), (0, 0)]);
        assert_eq!(a, b);
        assert!(std::ptr::eq(a.0.unwrap(), b.0.unwrap()));
        let c = a.with(Lane::Gain, vec![(0, 500)]);
        assert!(a != c && (a < c) != (c < a));
        assert_eq!(c.with(Lane::Gain, vec![]), a);
        assert_eq!(a.with(Lane::Pitch, vec![]), Curves::default());
        // The last value given for one moment counts.
        let d = Curves::default().with(Lane::Pan, vec![(9, 10), (9, 20), (3, 5000)]);
        assert_eq!(d.points(Lane::Pan).unwrap(), [(3, 1000), (9, 20)]);
        Ok(())
    }

    #[test]
    fn stored_curves_come_back_and_bad_ones_are_refused() -> Result<()> {
        let c = Curves::default()
            .with(Lane::Pitch, vec![(0, -4800), (100, 4800)])
            .with(Lane::Timbre, vec![(40, 1)]);
        let text = serde_json::to_string(&c)?;
        assert_eq!(text, r#"{"pitch":[0,-4800,100,4800],"timbre":[40,1]}"#);
        assert_eq!(serde_json::from_str::<Curves>(&text)?, c);
        for bad in [
            r#"{"pitch":[0]}"#,
            r#"{"pitch":[]}"#,
            r#"{"pitch":[5,0,5,1]}"#,
            r#"{"pitch":[0,9601]}"#,
            r#"{"pressure":[0,-1]}"#,
            r#"{"pan":[70000,0]}"#,
            r#"{"smell":[0,0]}"#,
        ] {
            assert!(serde_json::from_str::<Curves>(bad).is_err(), "{bad}");
        }
        Ok(())
    }

    #[test]
    fn thinning_stays_close_and_keeps_corners() {
        // Straight parts with corners and a jump, sampled densely.
        let shape = |t: f64| match t {
            t if t < 0.25 => t * 4000.,
            t if t < 0.5 => 1000. - (t - 0.25) * 2000.,
            t if t < 0.6 => 900.,
            t => 900. - ((t - 0.6) * 9.).sin() * 700.,
        };
        let raw: Vec<Point> = (0..4000u32)
            .map(|i| {
                let t = i as f64 / 3999.;
                ((t * LIFE as f64) as u16, shape(t).round() as i16)
            })
            .collect();
        let out = thin(&raw, 5., MAX_POINTS);
        assert!(out.len() < 40, "{} points", out.len());
        let line = Line::new(out);
        for p in &raw {
            let off = line.at(p.0 as f64 / LIFE as f64) - p.1 as f32;
            assert!(off.abs() <= 6., "{off} at {}", p.0);
        }
        // Noise that no line is close to still fits.
        let wild: Vec<Point> = (0..5000u32)
            .map(|i| (i as u16 * 13, ((i * 7919) % 2000) as i16 - 1000))
            .collect();
        assert!(thin(&wild, 5., 64).len() <= 64);
        assert_eq!(thin(&[(0, 7), (9, 7), (LIFE, 7)], 1., 9), [(0, 7)]);
    }

    #[test]
    fn a_part_of_a_curve_sounds_like_that_part() {
        let c = Curves::default()
            .with(Lane::Pitch, vec![(0, 0), (LIFE / 2, 1200), (LIFE, -300)])
            .with(Lane::Gain, vec![(0, 700)]);
        let part = c.cut(0.25, 0.75);
        let (whole, cut) = (
            c.line(Lane::Pitch).unwrap(),
            part.line(Lane::Pitch).unwrap(),
        );
        for i in 0..=20 {
            let t = i as f64 / 20.;
            let off = whole.at(0.25 + t / 2.) - cut.at(t);
            assert!(off.abs() < 1., "{off} at {t}");
        }
        assert_eq!(part.points(Lane::Gain).unwrap(), [(0, 700)]);
        assert_eq!(c.cut(0., 1.), c);
    }

    #[test]
    fn the_phase_gained_is_the_area_under_the_ratio() {
        let line = Line::new(vec![(6553, 0), (32768, 1200), (50000, -1200)]);
        let frames = 48_000.;
        // Sum small steps and compare, at places inside every part.
        let mut sum = 0.;
        let mut before = line.gained(frames, 0.).1;
        for i in 1..=60_000 {
            let (area, ratio) = line.gained(frames, i as f64);
            sum += (before + ratio) / 2.;
            before = ratio;
            assert!((area - sum).abs() < 0.02, "{area} against {sum} at {i}");
        }
        assert!((line.gained(frames, 24_000.).1 - 2.).abs() < 1e-3);
        let half = line.gained(frames, (6553. + 32768.) / 2. / LIFE as f64 * frames);
        assert!((half.1 - 2f64.sqrt()).abs() < 1e-3);
        assert!((before - 0.5).abs() < 1e-9);
    }

    #[test]
    fn a_trail_becomes_a_curve_over_the_life_of_its_note() {
        let mut t = Trail::default();
        assert!(t.curve(Lane::Pressure, 480).is_empty());
        t.push(0, 0);
        for i in 0..=100u32 {
            t.push(100 + i, i as i16 * 10);
        }
        t.push(300, 0);
        let c = t.curve(Lane::Pressure, 400);
        let line = Line::new(c);
        assert!(line.points.len() <= 6, "{:?}", line.points);
        assert_eq!(line.at(0.), 0.);
        assert!((line.at(0.25)).abs() < 6.);
        assert!((line.at(0.375) - 500.).abs() < 8.);
        assert!((line.at(0.7) - 1000.).abs() < 8.);
        assert_eq!(line.at(1.), 0.);
        // What never leaves its rest is no curve.
        let mut still = Trail::default();
        still.push(0, 0);
        assert!(still.curve(Lane::Pitch, 480).is_empty());
    }
}
