// SPDX-License-Identifier: GPL-3.0-or-later
//! What a note does while it sounds: curves of pitch, pressure, timbre, gain
//! and pan over its life, and the wire formats that carry them.
//!
//! A curve is kept as points from 0, the attack, to `LIFE`, the release, so it
//! goes with the note through any edit of its place and length. The points are
//! interned: equal curves are one block of memory that lives as long as the
//! program, and a note only holds a reference. Notes stay plain values, copies
//! cost nothing, and no thread ever has to free one. What effects draw while
//! the song plays goes to memory that was set aside before.
//!
//! The older end points in `sequence::Expression` go on working. A curve takes
//! the place of the end points of its own lane.
//!
//! A point can have a random range: every play of the note lands somewhere
//! inside of it. Whoever plans the notes of a pass throws the dice, and what
//! sounds has plain points.
use crate::lang::say;
use crate::audio::exact::Exact;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    sync::{
        atomic::{AtomicBool, Ordering::Relaxed},
        Mutex, MutexGuard, OnceLock,
    },
};

/// What can change while a note sounds.
///
/// As wide as the numbers that it lies beside in a voice, so that no bytes behind
/// it hold what was in the memory before. Compilers load them along with those
/// numbers, and then they can pass for a sound that fades.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[repr(u32)]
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
    /// The most that a point may land from its value.
    pub fn widest(self) -> i16 {
        let (low, high) = self.range();
        high.max(-low)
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
            Self::Pitch => told!("{what:+.2} st", what = value as f32 / 100.),
            Self::Pressure => told!("{what:.0}%", what = value as f32 / 10.),
            Self::Timbre => told!("{what:+.0}%", what = value as f32 / 10.),
            Self::Gain if value == 0 => say("-inf dB").into(),
            Self::Gain => told!("{level:+.1} dB", level = 20. * (value as f32 / 1000.).xlog10()),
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
    points: &'static [Point],
    /// For pitch, what `gained` has added up by each point, where the life of
    /// the note is one.
    areas: &'static [f64],
    /// How far each point may land from its value, or nothing at all.
    spreads: &'static [i16],
    /// Which dice they are thrown with. 0 without any ranges.
    dice: u32,
}
/// The points of a lane, their ranges and the number of their dice.
type Own<'a> = (&'a [Point], &'a [i16], u32);
/// The same while it is being changed.
type Loose = (Vec<Point>, Vec<i16>, u32);
impl PartialEq for Line {
    fn eq(&self, other: &Self) -> bool {
        self.own() == other.own()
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
        self.own().cmp(&other.own())
    }
}
/// Cents to a factor of frequency.
fn ratio(cents: f64) -> f64 {
    (cents / 1200.).xexp2()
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
    /// Points, and room for as many areas.
    fn new(
        points: &'static [Point],
        areas: &'static mut [f64],
        (spreads, dice): (&'static [i16], u32),
    ) -> Self {
        let (mut sum, mut from) = (0., (0, points[0].1));
        for (area, &p) in areas.iter_mut().zip(points) {
            let width = (p.0 - from.0) as f64 / LIFE as f64;
            sum += width * mean(from.1 as f64, p.1 as f64);
            from = p;
            *area = sum;
        }
        Self {
            points,
            areas,
            spreads,
            dice,
        }
    }
    fn own(&self) -> Own<'static> {
        (self.points, self.spreads, self.dice)
    }
    /// How far each point may land from its value. Empty if none has a range.
    pub fn spreads(&self) -> &'static [i16] {
        self.spreads
    }
    /// How far a point may land from its value.
    pub fn spread(&self, i: usize) -> i16 {
        self.spreads.get(i).copied().unwrap_or(0)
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
        self.points
    }
    /// How far from the line it may be at a time from 0 to 1.
    pub fn wide(&self, t: f64) -> f32 {
        let t = t.clamp(0., 1.) * LIFE as f64;
        let i = self.points.partition_point(|p| p.0 as f64 <= t);
        let one = |i: usize| (self.points[i].0, self.spread(i));
        match (i.checked_sub(1).map(one), (i < self.points.len()).then(|| one(i))) {
            (Some(a), Some(b)) => value(&[a, b], 1, t),
            (Some(a), None) => a.1 as f32,
            (None, b) => b.map_or(0., |b| b.1 as f32),
        }
    }
    pub fn lowest(&self) -> i16 {
        self.points.iter().map(|p| p.1).min().unwrap_or(0)
    }
    /// The value at a time from 0 to 1. The ends extend to both sides.
    pub fn at(&self, t: f64) -> f32 {
        let t = t.clamp(0., 1.) * LIFE as f64;
        let i = self.points.partition_point(|p| p.0 as f64 <= t);
        value(self.points, i, t)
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

#[derive(Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Shapes {
    lines: [Option<Line>; 5],
}
impl Shapes {
    fn own(&self) -> [Own<'static>; 5] {
        let own = self.lines.each_ref();
        own.map(|l| l.as_ref().map_or((&[][..], &[][..], 0), Line::own))
    }
    fn has(&self, lines: &[Own; 5]) -> bool {
        self.own() == *lines
    }
}

/// Curves by what they are, and memory for more.
struct Store {
    /// Each in the first free place from its hash on. Never more than half full.
    table: Vec<Option<&'static Shapes>>,
    count: usize,
    points: &'static mut [Point],
    areas: &'static mut [f64],
    shapes: &'static mut [Shapes],
    /// For the audio thread. The table keeps its size, and forgets what it has
    /// when it is full.
    live: bool,
}
/// The first of what is left of a block of memory.
fn cut<T>(from: &mut &'static mut [T], n: usize) -> Option<&'static mut [T]> {
    if from.len() < n {
        return None;
    }
    let (a, b) = std::mem::take(from).split_at_mut(n);
    *from = b;
    Some(a)
}
fn hash(lines: &[Own; 5]) -> usize {
    let mut h = 0xCBF2_9CE4_8422_2325u64;
    let mut add = |x: u64| h = (h ^ x).wrapping_mul(0x0000_0100_0000_01B3).rotate_left(23);
    for (l, spreads, dice) in lines {
        add(l.len() as u64);
        l.iter()
            .for_each(|p| add((p.0 as u64) << 16 | p.1 as u16 as u64));
        spreads.iter().for_each(|s| add(1 << 32 | *s as u16 as u64));
        add(*dice as u64);
    }
    (h ^ h >> 32) as usize
}
impl Store {
    const POINTS: usize = 65_536;
    const SHAPES: usize = 2_048;
    fn new(live: bool) -> Self {
        Self {
            table: vec![None; if live { 65_536 } else { 256 }],
            count: 0,
            points: &mut [],
            areas: &mut [],
            shapes: &mut [],
            live,
        }
    }
    fn place(&self, lines: &[Own; 5]) -> usize {
        let mask = self.table.len() - 1;
        let mut at = hash(lines) & mask;
        while self.table[at].is_some_and(|s| !s.has(lines)) {
            at = (at + 1) & mask;
        }
        at
    }
    fn low(&self) -> bool {
        let half = |have: usize, all: usize| have < all / 2;
        half(self.points.len(), Self::POINTS)
            || half(self.areas.len(), Self::POINTS)
            || half(self.shapes.len(), Self::SHAPES)
    }
    fn keep(&mut self, lines: [Own; 5]) -> &'static Shapes {
        let mut at = self.place(&lines);
        if let Some(old) = self.table[at] {
            return old;
        }
        if (self.count + 1) * 2 > self.table.len() {
            if self.live {
                self.table.fill(None);
                self.count = 0;
            } else {
                let more = vec![None; self.table.len() * 2];
                for old in std::mem::replace(&mut self.table, more)
                    .into_iter()
                    .flatten()
                {
                    let at = self.place(&old.own());
                    self.table[at] = Some(old);
                }
            }
            at = self.place(&lines);
        }
        let lines = lines.map(|(l, spreads, dice)| {
            if l.is_empty() {
                return None;
            }
            // Without any left it comes from the heap, as it does off the
            // audio thread.
            let points = cut(&mut self.points, l.len());
            let points = points.unwrap_or_else(|| vec![(0, 0); l.len()].leak());
            points.copy_from_slice(l);
            let areas = cut(&mut self.areas, l.len());
            let areas = areas.unwrap_or_else(|| vec![0.; l.len()].leak());
            // Nothing that is drawn while the song plays has any.
            let spreads = match spreads.is_empty() {
                true => &[][..],
                false => spreads.to_vec().leak(),
            };
            Some(Line::new(points, areas, (spreads, dice)))
        });
        let new = Shapes { lines };
        let new: &'static Shapes = match cut(&mut self.shapes, 1) {
            Some(place) => {
                place[0] = new;
                &place[0]
            }
            None => Box::leak(Box::new(new)),
        };
        self.table[at] = Some(new);
        self.count += 1;
        new
    }
}
/// Curves that were read, written or recorded.
fn drawn() -> MutexGuard<'static, Store> {
    static ALL: OnceLock<Mutex<Store>> = OnceLock::new();
    let all = ALL.get_or_init(|| Mutex::new(Store::new(false)));
    all.lock().unwrap_or_else(|e| e.into_inner())
}
/// Those that effects draw while the song plays. Nobody holds them for longer
/// than it takes to look one up, so it is not worth it to sleep.
fn live() -> MutexGuard<'static, Store> {
    static ALL: OnceLock<Mutex<Store>> = OnceLock::new();
    let all = ALL.get_or_init(|| Mutex::new(Store::new(true)));
    for _ in 0..10_000 {
        if let Ok(all) = all.try_lock() {
            return all;
        }
        std::hint::spin_loop();
    }
    all.lock().unwrap_or_else(|e| e.into_inner())
}
/// Whether memory for more curves is wanted.
static LOW: AtomicBool = AtomicBool::new(true);
/// Set memory aside for curves that effects draw while the song plays. This is
/// for any thread that has the time: who plans notes, and the page now and then.
pub fn stock() {
    if !LOW.load(Relaxed) || !live().low() {
        return;
    }
    let points = vec![(0, 0); Store::POINTS].leak();
    let areas = vec![0.; Store::POINTS].leak();
    let shapes: Vec<_> = (0..Store::SHAPES).map(|_| Shapes::default()).collect();
    let shapes = shapes.leak();
    let mut all = live();
    if all.low() {
        (all.points, all.areas, all.shapes) = (points, areas, shapes);
        LOW.store(false, Relaxed);
    }
}
/// The same, if some was used up since then.
pub fn restock() {
    if USED.load(Relaxed) {
        stock();
    }
}
/// Whether any was ever used.
static USED: AtomicBool = AtomicBool::new(false);
/// The curves of one note, if it has any.
#[derive(Clone, Copy, Default, Serialize, Deserialize)]
#[serde(try_from = "Stored", into = "Stored")]
pub struct Curves(Option<&'static Shapes>);
/// Lanes as they are stored.
type Stored = BTreeMap<Lane, Row>;
/// Times and values in turn, and how far each point may land from its value if
/// one of them has a range. Then the number of their dice, once they were given
/// new ones.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
enum Row {
    Plain(Vec<i32>),
    Random(Vec<i32>, Vec<i32>),
    Again(Vec<i32>, Vec<i32>, u32),
}

impl std::fmt::Debug for Curves {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_map()
            .entries(Lane::ALL.iter().filter_map(|&l| Some((l, self.points(l)?))))
            .finish()
    }
}
impl PartialEq for Curves {
    fn eq(&self, other: &Self) -> bool {
        // Equal curves are mostly the same memory.
        match (self.0, other.0) {
            (Some(a), Some(b)) => std::ptr::eq(a, b) || a == b,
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
        let flat = |line: &Line| {
            let pairs = line.points.iter().flat_map(|p| [p.0 as i32, p.1 as i32]);
            let wide = line.spreads.iter().map(|s| *s as i32);
            match (line.spreads, line.dice) {
                ([], _) => Row::Plain(pairs.collect()),
                (_, 0) => Row::Random(pairs.collect(), wide.collect()),
                (_, n) => Row::Again(pairs.collect(), wide.collect(), n),
            }
        };
        let lanes = Lane::ALL.iter();
        lanes
            .filter_map(|&l| Some((l, flat(c.line(l)?))))
            .collect()
    }
}
impl TryFrom<Stored> for Curves {
    type Error = anyhow::Error;
    fn try_from(all: Stored) -> Result<Self> {
        let mut lines = [const { (vec![], vec![], 0) }; 5];
        for (lane, row) in all {
            let (flat, spreads, dice) = match row {
                Row::Plain(flat) => (flat, None, 0),
                Row::Random(flat, spreads) => (flat, Some(spreads), 0),
                Row::Again(flat, spreads, dice) => (flat, Some(spreads), dice),
            };
            if let Some(all) = &spreads {
                let most = lane.widest() as i32;
                ensure!(
                    all.len() * 2 == flat.len()
                        && all.iter().all(|s| (0..=most).contains(s))
                        && all.iter().any(|s| *s > 0),
                    "Bad ranges of a note curve"
                );
            }
            let spreads = spreads.unwrap_or_default();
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
                lines[lane as usize].0.push((p[0] as u16, p[1] as i16));
            }
            lines[lane as usize].1 = spreads.iter().map(|s| *s as i16).collect();
            lines[lane as usize].2 = dice;
            let points = &lines[lane as usize].0;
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
    fn of(lines: [Loose; 5]) -> Self {
        if lines.iter().all(|l| l.0.is_empty()) {
            return Self(None);
        }
        let own = lines.each_ref().map(|(points, spreads, dice)| {
            match spreads.iter().any(|s| *s > 0) {
                true => (&points[..], &spreads[..], *dice),
                false => (&points[..], &[][..], 0),
            }
        });
        Self(Some(drawn().keep(own)))
    }
    /// The same with other points in some lanes, for the audio thread. They are
    /// in order of time already, one at a time and in range.
    pub(super) fn redrawn(&self, new: [Option<&Sketch>; 5]) -> Self {
        let mut short = [const { None }; 5];
        for (lane, (short, new)) in Lane::ALL.iter().zip(short.iter_mut().zip(new)) {
            *short = new
                .filter(|n| n.len > MAX_POINTS)
                .map(|n| n.thin(lane.close()));
        }
        let mut lines = Lane::ALL.map(|l| (self.points(l).unwrap_or_default(), &[][..], 0));
        for (i, line) in lines.iter_mut().enumerate() {
            if let Some(n) = short[i].as_ref().or(new[i]) {
                line.0 = n.points();
            }
        }
        if lines.iter().all(|l| l.0.is_empty()) {
            return Self(None);
        }
        USED.store(true, Relaxed);
        let mut all = live();
        let new = all.keep(lines);
        if all.low() {
            LOW.store(true, Relaxed);
        }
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
    fn lines(&self) -> [Loose; 5] {
        Lane::ALL.map(|l| match self.line(l) {
            Some(l) => (l.points.to_vec(), l.spreads.to_vec(), l.dice),
            None => Default::default(),
        })
    }
    /// The same with other points in one lane, or none. Values and times are
    /// put in order and range, and the last of several at one time counts. A
    /// point at a time that had one with a range before keeps that range.
    pub fn with(&self, lane: Lane, points: Vec<Point>) -> Self {
        let line = self.line(lane);
        let old = |at: u16| {
            let line = line.filter(|l| !l.spreads.is_empty())?;
            let i = line.points.binary_search_by_key(&at, |p| p.0).ok()?;
            Some(line.spread(i))
        };
        let all = points.into_iter();
        self.with_ranges(lane, all.map(|p| (p, old(p.0).unwrap_or(0))).collect())
    }
    /// The same where each point says how far from its value it may land.
    pub fn with_ranges(&self, lane: Lane, mut points: Vec<(Point, i16)>) -> Self {
        let (low, high) = lane.range();
        for (p, spread) in &mut points {
            p.1 = p.1.clamp(low, high);
            *spread = (*spread).clamp(0, lane.widest());
        }
        points.sort_by_key(|p| p.0 .0);
        points.reverse();
        points.dedup_by_key(|p| p.0 .0);
        points.reverse();
        let (mut points, mut spreads): (Vec<Point>, Vec<i16>) = points.into_iter().unzip();
        if points.len() > MAX_POINTS {
            let old = std::mem::take(&mut points);
            points = thin(&old, lane.close(), MAX_POINTS);
            let own = |p: &Point| old.binary_search_by_key(&p.0, |o| o.0).map_or(0, |i| spreads[i]);
            spreads = points.iter().map(own).collect();
        }
        let mut lines = self.lines();
        let own = &mut lines[lane as usize];
        (own.0, own.1) = (points, spreads);
        Self::of(lines)
    }
    /// The number that the dice of a lane are thrown with.
    pub fn dice(&self, lane: Lane) -> u32 {
        self.line(lane).map_or(0, |l| l.dice)
    }
    /// The same with other dice for its ranges.
    pub fn with_dice(&self, lane: Lane, dice: u32) -> Self {
        let mut lines = self.lines();
        lines[lane as usize].2 = dice;
        Self::of(lines)
    }
    /// Some point has a range.
    pub fn random(&self) -> bool {
        let line = |l: Lane| self.line(l).is_some_and(|l| !l.spreads.is_empty());
        self.0.is_some() && Lane::ALL.into_iter().any(line)
    }
    /// The curves of one play of the note, where everything with a range has
    /// landed somewhere. The numbers `play` and time of a point decide. Curves
    /// are kept for good, so a loop that runs all night may not make new ones
    /// for ever: there are 1,024 ways that a curve can fall.
    pub fn thrown(&self, play: u64) -> Self {
        if !self.random() {
            return *self;
        }
        use super::notefx::hash;
        let mut lines = self.lines();
        for (lane, (points, spreads, dice)) in Lane::ALL.into_iter().zip(&mut lines) {
            let play = match std::mem::take(dice) {
                0 => play >> 54,
                n => hash(play, n as u64) >> 54,
            };
            let (least, most) = lane.range();
            for (p, spread) in points.iter_mut().zip(spreads.drain(..)) {
                let low = (p.1 as i64 - spread as i64).max(least as i64);
                let high = (p.1 as i64 + spread as i64).min(most as i64);
                let h = hash(hash(play, lane as u64), p.0 as u64);
                p.1 = (low + (((h >> 32) * (high - low + 1) as u64) >> 32) as i64) as i16;
            }
        }
        Self::of(lines)
    }
    /// What is left of the curves between two shares of the note's life, as
    /// curves of the shorter note.
    pub fn cut(&self, from: f64, to: f64) -> Self {
        if self.is_empty() || (from <= 0. && to >= 1.) || to <= from {
            return *self;
        }
        let cut = |l: Lane| -> Loose {
            let Some(line) = self.line(l) else {
                return Default::default();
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
            let still = line.spreads.is_empty() && out.iter().all(|p| p.1 == out[0].1);
            if still {
                out.truncate(1);
            }
            // The ends may land as far as the way there does.
            let wide = |p: &Point| {
                let t = from + (to - from) * p.0 as f64 / LIFE as f64;
                line.wide(t).round() as i16
            };
            let spreads = match line.spreads.is_empty() {
                true => vec![],
                false => out.iter().map(wide).collect(),
            };
            (out, spreads, line.dice)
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
    let mut out = vec![(0, 0); points.len()];
    let n = follow(points, close, &mut out);
    out.truncate(n);
    out
}
/// Writes them to `out`, which has room for all, and returns how many.
fn follow(points: &[Point], close: f64, out: &mut [Point]) -> usize {
    let Some(&first) = points.first() else {
        return 0;
    };
    out[0] = first;
    let mut n = 1;
    let (mut low, mut high) = (f64::NEG_INFINITY, f64::INFINITY);
    let mut last = first;
    for &p in &points[1..] {
        let start = out[n - 1];
        let slope = |start: Point, v: f64| (v - start.1 as f64) / (p.0 - start.0).max(1) as f64;
        let s = slope(start, p.1 as f64);
        let mut from = start;
        if last != start && (s < low || s > high) {
            out[n] = last;
            n += 1;
            from = last;
            (low, high) = (f64::NEG_INFINITY, f64::INFINITY);
        }
        low = low.max(slope(from, p.1 as f64 - close));
        high = high.min(slope(from, p.1 as f64 + close));
        last = p;
    }
    if last != first {
        out[n] = last;
        n += 1;
    }
    // A line that does not move needs one point.
    if out[..n].iter().all(|p| p.1 == first.1) {
        return 1;
    }
    n
}

/// Points of one lane on their way to a curve, without the heap.
#[derive(Clone)]
pub(super) struct Sketch {
    len: usize,
    all: [Point; Self::ROOM],
}
impl Default for Sketch {
    fn default() -> Self {
        let all = [(0, 0); Self::ROOM];
        Self { len: 0, all }
    }
}
impl Sketch {
    /// A full lane, and what a bend adds to it.
    pub const ROOM: usize = MAX_POINTS + 64;
    pub fn push(&mut self, p: Point) {
        if self.len < Self::ROOM {
            self.all[self.len] = p;
            self.len += 1;
        }
    }
    pub fn points(&self) -> &[Point] {
        &self.all[..self.len]
    }
    pub fn points_mut(&mut self) -> &mut [Point] {
        &mut self.all[..self.len]
    }
    /// In order of time, with only one point at any time.
    pub fn sort(&mut self) {
        self.points_mut().sort_unstable();
        let mut n = 0;
        for i in 0..self.len {
            if n == 0 || self.all[n - 1].0 != self.all[i].0 {
                self.all[n] = self.all[i];
                n += 1;
            }
        }
        self.len = n;
    }
    /// As `thin`, to as many as a lane holds.
    fn thin(&self, close: f32) -> Self {
        let mut out = Self::default();
        let mut close = close as f64;
        loop {
            out.len = follow(self.points(), close, &mut out.all);
            if out.len <= MAX_POINTS {
                return out;
            }
            close *= 1.6;
        }
    }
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
    fn line(points: Vec<Point>) -> Line {
        let areas = vec![0.; points.len()].leak();
        Line::new(points.leak(), areas, (&[], 0))
    }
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
        let line = line(out);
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
        let line = line(vec![(6553, 0), (32768, 1200), (50000, -1200)]);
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
        let line = line(c);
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
    #[test]
    fn ranges_stay_with_their_points_and_every_play_lands_inside() -> Result<()> {
        let pairs = |c: &Curves, l: Lane| -> Vec<(Point, i16)> {
            let line = c.line(l).unwrap();
            let all = line.points().iter().enumerate();
            all.map(|(i, p)| (*p, line.spread(i))).collect()
        };
        let own = vec![((0, 900), 200), ((30_000, 3900), 400), ((LIFE, 500), 0)];
        let c = Curves::default()
            .with_ranges(Lane::Gain, own.clone())
            .with(Lane::Pan, vec![(0, -300)]);
        assert!(c.random() && pairs(&c, Lane::Gain) == own);
        // As text, and nothing but what makes sense.
        let text = serde_json::to_string(&c)?;
        assert_eq!(
            text,
            r#"{"gain":[[0,900,30000,3900,65535,500],[200,400,0]],"pan":[0,-300]}"#
        );
        assert_eq!(serde_json::from_str::<Curves>(&text)?, c);
        for bad in [
            r#"{"gain":[[0,900],[200,1]]}"#,
            r#"{"gain":[[0,900],[0]]}"#,
            r#"{"gain":[[0,900],[-1]]}"#,
            r#"{"gain":[[0,900],[4001]]}"#,
            r#"{"gain":[[0,900],[]]}"#,
            r#"{"gain":[[],[]]}"#,
        ] {
            assert!(serde_json::from_str::<Curves>(bad).is_err(), "{bad}");
        }
        // A plain curve is stored as it always was, and equal to itself only.
        let plain = c.with_ranges(Lane::Gain, own.iter().map(|p| (p.0, 0)).collect());
        assert!(!plain.random() && plain != c);
        assert!(serde_json::to_string(&plain)?.starts_with(r#"{"gain":[0,900,"#));
        // Points that stay where they are keep their ranges as others move.
        let moved = c.with(Lane::Gain, vec![(0, 100), (31_000, 3900), (LIFE, 500)]);
        assert_eq!(
            pairs(&moved, Lane::Gain),
            [((0, 100), 200), ((31_000, 3900), 0), ((LIFE, 500), 0)]
        );
        // Every play lands inside, also at the ends of the lane, and all of it
        // is used.
        let mut seen = [(i16::MAX, i16::MIN); 3];
        for play in 0..2_000u64 {
            let t = c.thrown(crate::session::notefx::hash(play, 3));
            assert!(!t.random() && t.points(Lane::Pan) == c.points(Lane::Pan));
            assert_eq!(t, c.thrown(crate::session::notefx::hash(play, 3)));
            for (s, p) in seen.iter_mut().zip(t.points(Lane::Gain).unwrap()) {
                *s = (s.0.min(p.1), s.1.max(p.1));
            }
        }
        assert!((700..720).contains(&seen[0].0) && (1080..=1100).contains(&seen[0].1));
        assert!((3500..3520).contains(&seen[1].0) && (3980..=4000).contains(&seen[1].1));
        assert_eq!(seen[2], (500, 500));
        assert_eq!(plain.thrown(5), plain);
        // Other dice are a number more, which goes along with every edit.
        let again = c.with_dice(Lane::Gain, 7);
        let text = serde_json::to_string(&again)?;
        assert!(text.contains("[200,400,0],7]"), "{text}");
        assert_eq!(serde_json::from_str::<Curves>(&text)?, again);
        assert!(again != c && again.dice(Lane::Gain) == 7 && again.dice(Lane::Pan) == 0);
        assert!((0..20).any(|k| again.thrown(k << 54) != c.thrown(k << 54)));
        assert_eq!(again.cut(0.25, 1.).dice(Lane::Gain), 7);
        assert_eq!(again.with(Lane::Gain, vec![(0, 1)]).dice(Lane::Gain), 7);
        assert_eq!(plain.with_dice(Lane::Gain, 7), plain);
        // A part of a note has the ranges of that part.
        let part = c.cut(0.25, 1.);
        let first = pairs(&part, Lane::Gain)[0];
        let share = 0.25 * LIFE as f64 / 30_000.;
        assert_eq!(first.1, (200. + 200. * share).round() as i16);
        // One that stands still does not lose its range.
        let still = Curves::default().with_ranges(Lane::Pitch, vec![((0, 0), 100)]);
        assert_eq!(pairs(&still.cut(0.5, 1.), Lane::Pitch)[0], ((0, 0), 100));
        Ok(())
    }
}
