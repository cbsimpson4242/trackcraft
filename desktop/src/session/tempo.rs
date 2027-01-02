// SPDX-License-Identifier: GPL-3.0-or-later
//! The tempo map: the only place where beats become frames and frames become
//! beats. A project keeps tempo points and meter changes on beats. From those
//! it makes a list of `Section`s, and everything that has to do with time in
//! music asks one of them.
//!
//! Between two points the tempo stands still or moves in a straight line over
//! the beats. The time a ramp takes is worked out in closed form, never by
//! adding up steps, so a place in the map is the same frame however it was
//! reached.
use super::*;
use serde::{de::Error as _, Deserializer, Serializer};

/// Parts of a quarter note that places in the map are counted in. A thousandth
/// of a frame at most, and a whole number for every note length and tick.
pub const QUARTER: u64 = 960_000_000;
/// The last place a map may mention: twelve hours at the fastest tempo.
const LAST: u64 = 500_000 * QUARTER;
pub const MAX_POINTS: usize = 4096;
pub const MAX_METERS: usize = 512;

// ---------------------------------------------------------------------- tempo

/// Quarter notes per minute, exact to a millionth. Whole ones are written as
/// whole numbers, as they always were.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Bpm(u32);
impl Bpm {
    const ONE: u32 = 1_000_000;
    pub const MIN: Self = Self(20 * Self::ONE);
    pub const MAX: Self = Self(666 * Self::ONE);
    pub const fn whole(bpm: u32) -> Self {
        Self(bpm.saturating_mul(Self::ONE))
    }
    /// The closest tempo there is, within the range of a project.
    pub fn near(bpm: f64) -> Self {
        Self::from(bpm).clamp(Self::MIN, Self::MAX)
    }
    /// The same with two decimals, as a hand sets it.
    pub fn neat(bpm: f64) -> Self {
        Self::near((bpm * 100.).round() / 100.)
    }
    pub fn f64(self) -> f64 {
        self.0 as f64 / Self::ONE as f64
    }
    pub fn f32(self) -> f32 {
        self.f64() as f32
    }
    pub fn of_micros(micros: u32) -> Self {
        Self(micros)
    }
    /// Millionths of a beat per minute.
    pub fn micros(self) -> u64 {
        self.0 as u64
    }
    #[cfg(test)]
    pub fn round(self) -> u32 {
        self.f64().round() as u32
    }
    pub fn valid(self) -> bool {
        (Self::MIN..=Self::MAX).contains(&self)
    }
    /// Whether notes can be kept at it. Those that stay on their beats may go
    /// at a fraction or a multiple of the project's tempo.
    pub fn playable(self) -> bool {
        (Self::whole(5)..=Self::whole(2664)).contains(&self)
    }
    /// Frames of a quarter note at the rate of files.
    pub fn beat(self) -> f64 {
        self.beat_at(Rate::FILE)
    }
    /// The same at another rate.
    pub fn beat_at(self, rate: Rate) -> f64 {
        rate.f64() * 60. / self.f64()
    }
    /// This many times the tempo, for notes that keep their beats.
    pub fn scaled(self, by: f64) -> Self {
        Self::from(self.f64() * by)
    }
    /// What someone typed.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim().replace(',', ".");
        let x: f64 = text.parse().ok()?;
        (20.0..=666.).contains(&x).then(|| Self::near(x))
    }
}
impl Default for Bpm {
    fn default() -> Self {
        Self::whole(120)
    }
}
impl From<f64> for Bpm {
    fn from(x: f64) -> Self {
        // Out of range, and not a number, saturate.
        Self((x * Self::ONE as f64).round() as u32)
    }
}
impl From<f32> for Bpm {
    fn from(x: f32) -> Self {
        Self::from(x as f64)
    }
}
impl From<u32> for Bpm {
    fn from(x: u32) -> Self {
        Self::whole(x)
    }
}
impl From<i32> for Bpm {
    fn from(x: i32) -> Self {
        Self::whole(x.max(0) as u32)
    }
}
impl PartialEq<u32> for Bpm {
    fn eq(&self, x: &u32) -> bool {
        *self == Self::whole(*x)
    }
}
impl PartialEq<i32> for Bpm {
    fn eq(&self, x: &i32) -> bool {
        *self == Self::from(*x)
    }
}
impl PartialEq<f64> for Bpm {
    fn eq(&self, x: &f64) -> bool {
        *self == Self::from(*x)
    }
}
shows!(Bpm, true);
impl std::fmt::Display for Bpm {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        if let Some(n) = f.precision() {
            return write!(f, "{:.*}", n, self.f64());
        }
        let (whole, rest) = (self.0 / Self::ONE, self.0 % Self::ONE);
        if rest == 0 {
            return write!(f, "{whole}");
        }
        let rest = format!("{rest:06}");
        write!(f, "{whole}.{}", rest.trim_end_matches('0'))
    }
}
impl std::fmt::Debug for Bpm {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        std::fmt::Display::fmt(self, f)
    }
}
impl Serialize for Bpm {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self.0.is_multiple_of(Self::ONE) {
            true => s.serialize_u32(self.0 / Self::ONE),
            false => s.serialize_f64(self.f64()),
        }
    }
}
impl<'de> Deserialize<'de> for Bpm {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let x = f64::deserialize(d)?;
        if !(0.0..=4000.).contains(&x) {
            return Err(D::Error::custom("impossible tempo"));
        }
        Ok(Self::from(x))
    }
}

// ---------------------------------------------------------------- saved places

/// One point of the tempo curve.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Point {
    /// Place in parts of a quarter note, see `QUARTER`.
    pub at: u64,
    pub bpm: Bpm,
    /// Moves in a straight line to the next point instead of standing still.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ramp: bool,
}
/// A time signature from some place on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Meter {
    pub at: u64,
    pub over: u8,
    pub under: u8,
}
impl Meter {
    /// Parts of a quarter note in one bar.
    pub fn bar(&self) -> u64 {
        self.beat() * self.over as u64
    }
    /// The same for one of its beats.
    pub fn beat(&self) -> u64 {
        4 * QUARTER / self.under.max(1) as u64
    }
    pub fn valid(&self) -> bool {
        (1..=32).contains(&self.over) && UNDER.contains(&self.under)
    }
}
/// Note values a beat may have.
pub const UNDER: [u8; 6] = [1, 2, 4, 8, 16, 32];
fn quarter() -> u8 {
    4
}
fn common(x: &u8) -> bool {
    *x == 4
}

/// Everything about time that a project with one whole tempo per section does
/// not need. Such a project keeps its older form, and is saved as it was.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tempo {
    /// In order of place. The first is at zero and agrees with the project's
    /// tempo. Two may share a place, for a jump at the end of a ramp.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<Point>,
    /// Changes after the project's first meter, in order of place.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub meters: Vec<Meter>,
    /// Note value of the first meter's beats.
    #[serde(default = "quarter", skip_serializing_if = "common")]
    pub under: u8,
}
impl Default for Tempo {
    fn default() -> Self {
        Self {
            points: vec![],
            meters: vec![],
            under: 4,
        }
    }
}
impl Tempo {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
    pub(super) fn valid(&self, bpm: Bpm) -> bool {
        let p = &self.points;
        p.len() <= MAX_POINTS
            && self.meters.len() <= MAX_METERS
            && UNDER.contains(&self.under)
            && p.first().is_none_or(|p| p.at == 0 && p.bpm == bpm)
            && p.iter().all(|p| p.bpm.valid() && p.at <= LAST)
            && p.windows(2).all(|w| w[0].at <= w[1].at)
            && p.windows(3).all(|w| w[0].at < w[2].at)
            && self.meters.iter().all(|m| m.valid())
            && self.meters.windows(2).all(|w| w[0].at < w[1].at)
            && self.meters.iter().all(|m| (1..=LAST).contains(&m.at))
    }
}

// ------------------------------------------------------------------- sections

/// A stretch of the timeline with one meter whose tempo stands still or moves
/// in one straight line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Section {
    /// Quarter notes before it.
    pub beats: f64,
    pub frame: u64,
    pub end: u64,
    /// Tempo at its start. See `bpm_at` for any other place.
    pub bpm: Bpm,
    pub meter: u8,
    /// Number of the bar at the last meter change.
    pub bar: u64,
    /// Tempo at its end.
    pub to: Bpm,
    /// Note value of a beat, four for quarter notes.
    pub under: u8,
    /// Where it starts, between frames.
    pub exact: f64,
    /// Quarter notes it lasts. Endless for the last one.
    pub span: f64,
    /// Quarter notes from the last meter change to its start. Bars are counted
    /// from there.
    pub lead: f64,
    /// What its frames are counted at.
    pub rate: Rate,
}
impl Default for Section {
    fn default() -> Self {
        Self::START
    }
}
impl Section {
    /// An endless one from the start, as a new project has it.
    pub const START: Self = Self {
        beats: 0.,
        frame: 0,
        end: MAX_FRAMES + 1,
        bpm: Bpm::whole(120),
        meter: 4,
        bar: 1,
        to: Bpm::whole(120),
        under: 4,
        exact: 0.,
        span: f64::INFINITY,
        lead: 0.,
        rate: Rate::FILE,
    };
    /// Such a one for frames at another rate.
    pub const fn begin(rate: Rate) -> Self {
        Self {
            end: rate.most() + 1,
            rate,
            ..Self::START
        }
    }
    /// Count its frames as the engine does. Nothing about its beats changes.
    pub(super) fn recount(&mut self, grid: Grid) {
        let most = grid.rate().most() + 1;
        self.end = match self.end > MAX_FRAMES {
            true => most,
            false => grid.to(self.end),
        };
        self.frame = grid.to(self.frame);
        self.exact = grid.place(self.exact);
        self.rate = grid.rate();
    }
    /// Frames a quarter note takes, times the tempo.
    fn minute(&self) -> f64 {
        self.rate.f64() * 60.
    }
    /// One tempo from start to end.
    pub fn steady(&self) -> bool {
        self.bpm == self.to
    }
    /// Starts on a frame, with bars of quarter notes of its own, in one tempo.
    pub fn plain(&self) -> bool {
        self.steady() && self.lead == 0. && self.under == 4 && self.exact == self.frame as f64
    }
    /// Change of tempo in every quarter note.
    fn slope(&self) -> f64 {
        (self.to.f64() - self.bpm.f64()) / self.span
    }
    /// Growth of the tempo in one frame, as a share of it.
    pub fn bend(&self) -> f64 {
        match self.steady() {
            true => 0.,
            false => self.slope() / self.minute(),
        }
    }
    /// Quarter notes from its start to a frame.
    pub fn gone(&self, frame: f64) -> f64 {
        let (t, b) = (frame - self.exact, self.bpm.f64());
        if self.steady() {
            return t * b / self.minute();
        }
        let k = self.slope();
        b / k * (t * k / self.minute()).xexp_m1()
    }
    /// This section as a device sees it at a frame: a plain one, in one tempo
    /// and with a beat known exactly at a whole frame. On a ramp it is the line
    /// that touches the curve there, good for as long as one tick of a device.
    /// It keeps `lead` and `beats`, so bars can still be counted.
    pub fn here(&self, frame: u64) -> Self {
        if self.steady() && self.exact == self.frame as f64 {
            return *self;
        }
        let f = frame as f64;
        let speed = self.speed(f);
        let gone = self.gone(f);
        Self {
            beats: self.beats + gone,
            frame,
            exact: f,
            bpm: speed.into(),
            to: speed.into(),
            span: self.span - gone,
            lead: self.lead + gone,
            ..*self
        }
    }
    /// Quarter notes from the start of the project to a frame.
    pub fn beat_at(&self, frame: f64) -> f64 {
        self.beats + self.gone(frame)
    }
    /// The place of a quarter note counted from its start, between frames.
    pub fn after(&self, quarters: f64) -> f64 {
        let b = self.bpm.f64();
        if self.steady() {
            return self.exact + quarters * self.minute() / b;
        }
        let k = self.slope();
        // Far before a ramp that speeds up there is no such place.
        let x = (k * quarters / b).max(-0.999);
        self.exact + self.minute() / k * x.xln_1p()
    }
    /// The place of a quarter note of the project, between frames.
    pub fn frame_at(&self, beat: f64) -> f64 {
        self.after(beat - self.beats)
    }
    /// Tempo at a frame.
    pub fn speed(&self, frame: f64) -> f64 {
        if self.steady() {
            return self.bpm.f64();
        }
        self.bpm.f64() + self.slope() * self.gone(frame)
    }
    pub fn bpm_at(&self, frame: u64) -> Bpm {
        match self.steady() {
            true => self.bpm,
            false => Bpm::near(self.speed(frame as f64)),
        }
    }
    /// Quarter notes in one beat of the meter.
    pub fn unit(&self) -> f64 {
        4. / self.under as f64
    }
    /// Quarter notes in a bar.
    pub fn measure(&self) -> f64 {
        self.meter.max(1) as f64 * self.unit()
    }
    /// The last line of a grid, `step` quarter notes apart from the meter
    /// change on, that is not after `frame`: its number and its frame. Lines
    /// before the section count as if its tempo had come sooner.
    pub fn line(&self, frame: u64, step: f64) -> (u64, i64) {
        let place = |n: f64| self.after(n * step - self.lead).round() as i64;
        let mut n = ((self.lead + self.gone(frame as f64)) / step)
            .floor()
            .max(0.);
        // A line that was rounded up to this frame is on it.
        if place(n + 1.) <= frame as i64 {
            n += 1.;
        } else if n > 0. && place(n) > frame as i64 {
            n -= 1.;
        }
        (n as u64, place(n))
    }
    /// The bar at a frame, its beat from zero, and frames since that beat.
    pub fn count(&self, frame: u64) -> (u64, u64, u64) {
        let (n, at) = self.line(frame, self.unit());
        let meter = self.meter.max(1) as u64;
        let since = (frame as i64 - at).max(0) as u64;
        (self.bar + n / meter, n % meter, since)
    }
    /// Bar, beat and sixteenth at a frame, all from one.
    pub fn spell(&self, frame: u64) -> (u64, u64, u64) {
        let n = self.line(frame, self.unit() / 4.).0;
        let meter = self.meter.max(1) as u64;
        (self.bar + n / (4 * meter), n / 4 % meter + 1, n % 4 + 1)
    }
    /// Tempo and meter in words.
    pub fn words(&self) -> String {
        match self.steady() {
            true => format!("{} BPM, {}", self.bpm, self.signature()),
            false => told!("{bpm} to {to} BPM, {signature}", bpm = self.bpm, to = self.to, signature = self.signature()),
        }
    }
    /// The meter as it is written.
    pub fn signature(&self) -> String {
        format!("{}/{}", self.meter, self.under)
    }
}

/// The section at a frame.
pub fn at(map: &[Section], frame: u64) -> &Section {
    &map[map.partition_point(|s| s.frame <= frame).max(1) - 1]
}
/// Quarter notes from the start of the project to a frame. Before the start,
/// the first tempo goes on.
pub fn beat(map: &[Section], frame: f64) -> f64 {
    let i = map.partition_point(|s| s.exact <= frame).max(1) - 1;
    let s = &map[i];
    match frame < s.exact && !s.steady() {
        true => s.beats + (frame - s.exact) / s.bpm.beat_at(s.rate),
        false => s.beat_at(frame),
    }
}
/// The place of a quarter note, between frames.
pub fn place(map: &[Section], beat: f64) -> f64 {
    let i = map.partition_point(|s| s.beats <= beat).max(1) - 1;
    let s = &map[i];
    match beat < s.beats && !s.steady() {
        true => s.exact + (beat - s.beats) * s.bpm.beat_at(s.rate),
        false => s.frame_at(beat),
    }
}
/// The frame something on a beat falls on.
pub fn frame(map: &[Section], beat: f64) -> u64 {
    place(map, beat).round().clamp(0., most(map) as f64) as u64
}
/// The frame a length in quarter notes from some frame ends on.
pub fn ahead(map: &[Section], from: u64, quarters: f64) -> u64 {
    frame(map, beat(map, from as f64) + quarters)
}
/// Where the meter in force at section `i` ends.
fn meter_end(map: &[Section], i: usize) -> u64 {
    let next = map[i + 1..].iter().find(|s| s.lead == 0.);
    next.map_or(most(map) + 1, |s| s.frame)
}
/// The last frame that there can be at the rate of a map.
fn most(map: &[Section]) -> u64 {
    map[0].rate.most()
}
/// The place of a line of the grid that section `i` belongs to.
fn ruled(map: &[Section], i: usize, quarters: f64) -> f64 {
    let s = &map[i];
    let mut j = i;
    let beat = s.beats - s.lead + quarters;
    while j + 1 < map.len() && map[j + 1].lead > 0. && map[j + 1].beats <= beat {
        j += 1;
    }
    while j > 0 && map[j].lead > 0. && map[j].beats > beat {
        j -= 1;
    }
    map[j].frame_at(beat)
}
/// The next line of a grid strictly after `at`. Every meter change starts the
/// grid again, and is a line itself. `step` gives its width in quarter notes.
pub fn next_line(map: &[Section], at: u64, step: impl Fn(&Section) -> f64) -> u64 {
    let i = map.partition_point(|s| s.frame <= at).max(1) - 1;
    let step = step(&map[i]);
    let mut n = map[i].line(at, step).0 as f64;
    let end = meter_end(map, i);
    loop {
        n += 1.;
        let line = ruled(map, i, n * step).round() as u64;
        if line > at {
            return line.min(end.max(at + 1));
        }
    }
}
/// The line of a grid at or before `at`.
pub fn last_line(map: &[Section], at: u64, step: impl Fn(&Section) -> f64) -> u64 {
    let i = map.partition_point(|s| s.frame <= at).max(1) - 1;
    let step = step(&map[i]);
    let mut n = map[i].line(at, step).0 as f64 + 1.;
    loop {
        let line = ruled(map, i, n * step).round().max(0.) as u64;
        if line <= at || n <= 0. {
            return line.min(at);
        }
        n -= 1.;
    }
}
/// The line of a grid closest to `at`.
pub fn nearest_line(map: &[Section], at: u64, step: impl Fn(&Section) -> f64) -> u64 {
    let before = last_line(map, at, &step);
    let after = next_line(map, at, &step);
    match at - before <= after - at {
        true => before,
        false => after,
    }
}
/// All bar lines from the first at or after `from` up to `to`, with the number
/// of the bar that starts there.
#[cfg(test)]
pub fn bars(map: &[Section], from: u64, to: u64) -> Vec<(u64, u64)> {
    let mut out = vec![];
    let mut at = last_line(map, from, Section::measure);
    while at < to {
        if at >= from {
            out.push((at, self::at(map, at).count(at).0));
        }
        at = next_line(map, at, Section::measure);
        if at >= most(map) {
            break;
        }
    }
    out
}
/// Lines for a ruler at least `gap` frames apart: beats, or else every bar or
/// every second, fourth and so on. Gives frame, bar and beat from zero.
#[allow(dead_code)] // Only the ruler of Classic.
pub fn ruler(map: &[Section], from: u64, to: u64, gap: f64) -> Vec<(u64, u64, u64)> {
    let step = |s: &Section| {
        let width = s.bpm.max(s.to).beat_at(s.rate);
        let mut step = s.unit();
        if step * width < gap {
            step = s.measure();
        }
        while step * width < gap {
            step *= 2.;
        }
        step
    };
    let mut out = vec![];
    let mut at = last_line(map, from, step);
    while at < to.min(most(map)) {
        let (bar, beat, _) = self::at(map, at).count(at);
        out.push((at, bar, beat));
        at = next_line(map, at, step);
    }
    out
}
/// Where bar `number` starts.
pub fn bar(map: &[Section], number: u64) -> u64 {
    let i = map.partition_point(|s| s.bar <= number).max(1) - 1;
    // All sections of one meter have the same first bar.
    let i = map.iter().position(|s| s.bar == map[i].bar).unwrap_or(i);
    let n = number.saturating_sub(map[i].bar) as f64;
    let at = ruled(map, i, n * map[i].measure()).round() as u64;
    at.min(meter_end(map, i)).min(most(map))
}

const PPQ: f64 = sequence::PPQ as f64;
/// Turns frames that passed since some place on the timeline into ticks. Under
/// a tempo curve those are the ticks of its beats. A project in the older form
/// keeps to the tempo of the sequence.
pub struct Counter {
    map: Option<Vec<Section>>,
    zero: f64,
    from: f64,
    per: f64,
}
impl Counter {
    pub fn ticks(&self, frames: f64) -> f64 {
        match &self.map {
            Some(map) => (beat(map, self.from + frames) - self.zero) * PPQ,
            None => frames * self.per,
        }
    }
}

/// The place of a beat in parts of a quarter note.
pub fn parts(beat: f64) -> u64 {
    (beat.max(0.) * QUARTER as f64).round() as u64
}
/// The beat of such a place.
pub fn beat_of(at: u64) -> f64 {
    at as f64 / QUARTER as f64
}
/// A beat that belongs to a frame: the closest tick if that falls on the very
/// same frame, and otherwise the exact place. Positions that go from beats to
/// frames and back are none the worse for it.
pub fn snapped(map: &[Section], frame: i64) -> f64 {
    let b = beat(map, frame as f64);
    let ticks = PPQ;
    let on = |b: f64| place(map, b).round() as i64 == frame;
    // Sixteenths and their triplets before single ticks.
    for grid in [4., 12., ticks] {
        let near = (b * grid).round() / grid;
        if on(near) {
            return near;
        }
    }
    b
}

// ---------------------------------------------------------------- the project

impl Session {
    /// The tempo map, compiled for everything that turns beats into frames.
    pub fn sections(&self) -> Vec<Section> {
        let mut out = match self.tempo.is_default() {
            true => self.classic_sections(),
            false => compile(&self.points(), &self.meters()),
        };
        // The engine has the sections of the project at its own rate, so that a
        // beat is at the same moment at each.
        if self.rate != Rate::FILE {
            out.iter_mut().for_each(|s| s.recount(self.rate.into()));
        }
        out
    }
    /// The section at a frame, with the number of the bar that it starts in.
    pub fn section(&self, frame: u64) -> Section {
        let mut s = *at(&self.sections(), frame);
        let bars = (s.lead / s.measure() + 1e-9).floor();
        s.bar += bars as u64;
        s.lead = (s.lead - bars * s.measure()).max(0.);
        s
    }
    pub fn bpm_at(&self, frame: u64) -> Bpm {
        self.section(frame).bpm_at(frame)
    }
    /// The frame that is so many quarter notes after another one, or before.
    pub fn ahead(&self, from: u64, quarters: f64) -> u64 {
        ahead(&self.sections(), from, quarters)
    }
    /// Frames of so many quarter notes from a frame on.
    pub fn stretch_of(&self, from: u64, quarters: f64) -> f64 {
        let map = self.sections();
        place(&map, beat(&map, from as f64) + quarters) - from as f64
    }
    /// Quarter notes between two frames.
    pub fn quarters(&self, from: u64, to: u64) -> f64 {
        let map = self.sections();
        beat(&map, to as f64) - beat(&map, from as f64)
    }
    /// How notes that are played from a frame on fall on the ticks of a
    /// sequence.
    pub fn counter(&self, seq: Bpm, from: u64) -> Counter {
        let map = (!self.tempo.is_default()).then(|| self.sections());
        Counter {
            zero: map.as_ref().map_or(0., |m| beat(m, from as f64)),
            from: from as f64,
            per: PPQ / seq.beat_at(self.rate),
            map,
        }
    }
    /// Whether time runs the same way in both.
    pub fn time_same(&self, other: &Self) -> bool {
        (self.bpm, self.meter, &self.markers, &self.tempo)
            == (other.bpm, other.meter, &other.markers, &other.tempo)
    }
    /// Whether tempo is the same from start to end.
    pub fn one_tempo(&self) -> bool {
        self.markers.iter().all(|m| m.bpm == self.bpm)
            && self.tempo.points.iter().all(|p| p.bpm == self.bpm)
    }
    /// Whether every bar has four quarter notes.
    pub fn common_time(&self) -> bool {
        let t = &self.tempo;
        (self.meter, t.under) == (4, 4)
            && self.markers.iter().all(|m| m.meter == 4)
            && t.meters.iter().all(|m| (m.over, m.under) == (4, 4))
    }
    /// Every tempo point, at least the one at the start. A section of the older
    /// form begins with one, also if it keeps the tempo so far.
    pub fn points(&self) -> Vec<Point> {
        if self.tempo.points.is_empty() {
            let mut out = vec![Point {
                at: 0,
                bpm: self.bpm,
                ramp: false,
            }];
            out.extend(self.classic_sections().iter().skip(1).map(|s| Point {
                at: parts(s.beats),
                bpm: s.bpm,
                ramp: false,
            }));
            return out;
        }
        self.tempo.points.clone()
    }
    /// Every meter, the first one included.
    pub fn meters(&self) -> Vec<Meter> {
        let mut out = vec![Meter {
            at: 0,
            over: self.meter,
            under: self.tempo.under,
        }];
        for s in self.classic_sections().iter().skip(1) {
            let last = out[out.len() - 1];
            let at = parts(s.beats);
            let off = (at - last.at) % last.bar();
            // Rounding of the older form to whole frames is no broken bar.
            let slack = QUARTER / 1000;
            let whole = off < slack || last.bar() - off < slack;
            if s.meter != last.over || !whole {
                out.push(Meter {
                    at,
                    over: s.meter,
                    under: 4,
                });
            }
        }
        out.extend(&self.tempo.meters);
        out
    }
    /// Take over a whole curve and all meters. A project that needs neither
    /// keeps its older form.
    pub fn set_tempo_map(&mut self, points: &[Point], meters: &[Meter]) -> Result<()> {
        let points = tidy(points);
        let mut meters = meters.to_vec();
        meters.sort_by_key(|m| m.at);
        meters.dedup_by(|b, a| {
            let same = a.at == b.at;
            if same {
                (a.over, a.under) = (b.over, b.under);
            }
            same
        });
        let (Some(p), Some(m)) = (points.first().copied(), meters.first().copied()) else {
            bail!("A project needs a tempo and a meter");
        };
        ensure!(p.at == 0 && m.at == 0, "The map must begin at the start");
        ensure!(
            points.iter().all(|p| p.bpm.valid()),
            "Choose a tempo from 20 to 666 BPM"
        );
        ensure!(points.len() <= MAX_POINTS, "Tempo point limit reached");
        ensure!(
            meters.iter().all(Meter::valid),
            "Choose 1 to 32 beats of a 1, 2, 4, 8, 16 or 32"
        );
        // One that says nothing new only stays where it starts a bar early.
        let mut kept: Vec<Meter> = vec![];
        for m in meters {
            let same = kept.last().is_some_and(|l| {
                (l.over, l.under) == (m.over, m.under) && (m.at - l.at).is_multiple_of(l.bar())
            });
            if !same {
                kept.push(m);
            }
        }
        ensure!(kept.len() <= MAX_METERS, "Meter limit reached");
        let tempo = Tempo {
            points: if points.len() > 1 { points } else { vec![] },
            meters: kept.split_off(1),
            under: m.under,
        };
        ensure!(tempo.valid(p.bpm), "That place is outside the timeline");
        // Launches that waited for a bar go on doing so, whatever its length.
        if self.launcher.quantum.is_none() {
            let q = self.launch_quantum();
            if q == launcher::Quantum::Bar && tempo.meters.iter().any(|m| m.over != 4) {
                self.set_launch_quantum(q);
            }
        }
        self.markers.clear();
        (self.bpm, self.meter, self.tempo) = (p.bpm, m.over, tempo);
        Ok(())
    }
}

/// Points in order, at most two at one place.
fn tidy(points: &[Point]) -> Vec<Point> {
    let mut all = points.to_vec();
    all.sort_by_key(|p| p.at);
    let mut out: Vec<Point> = Vec::with_capacity(all.len());
    for p in all {
        // Of several at one place, the first is arrived at and the last left.
        let n = out.len();
        if n >= 2 && out[n - 2].at == p.at {
            out[n - 1] = p;
        } else {
            out.push(p);
        }
    }
    let mut i = 0;
    while i < out.len() {
        let twin = out.get(i + 1).is_some_and(|q| q.at == out[i].at);
        let arrives = i > 0 && out[i - 1].ramp;
        // Nothing arrives at the first of two, or both are the same.
        if twin && (!arrives || out[i].bpm == out[i + 1].bpm) {
            out.remove(i);
            continue;
        }
        if twin {
            out[i].ramp = false;
        }
        i += 1;
    }
    if let Some(p) = out.last_mut() {
        p.ramp = false;
    }
    out
}

/// Sections from points and meters. Both start at zero.
fn compile(points: &[Point], meters: &[Meter]) -> Vec<Section> {
    let mut out: Vec<Section> = Vec::with_capacity(points.len() + meters.len());
    let mut turns: Vec<u64> = points.iter().map(|p| p.at).collect();
    turns.extend(meters.iter().map(|m| m.at));
    turns.sort_unstable();
    turns.dedup();
    let (mut p, mut m) = (0, 0);
    let mut bar = 1;
    let mut exact = 0f64;
    for (i, &at) in turns.iter().enumerate() {
        while points.get(p + 1).is_some_and(|q| q.at <= at) {
            p += 1;
        }
        let fresh = i > 0 && meters.get(m + 1).is_some_and(|q| q.at <= at);
        if fresh {
            let gone = at - meters[m].at;
            bar += gone.div_ceil(meters[m].bar()).max(1);
            m += 1;
        }
        let (q, meter) = (points[p], meters[m]);
        let next = points.get(p + 1).filter(|n| q.ramp && n.bpm != q.bpm);
        // Tempo at any place of the ramp, from the line through both points.
        let speed = |at: u64| match next {
            Some(n) => {
                let k = (at - q.at) as f64 / (n.at - q.at) as f64;
                q.bpm.f64() + (n.bpm.f64() - q.bpm.f64()) * k
            }
            None => q.bpm.f64(),
        };
        let end = turns.get(i + 1).copied();
        let span = end.map_or(f64::INFINITY, |e| (e - at) as f64 / QUARTER as f64);
        let s = Section {
            beats: beat_of(at),
            frame: exact.round() as u64,
            end: MAX_FRAMES + 1,
            bpm: Bpm::from(speed(at)),
            meter: meter.over,
            bar,
            to: Bpm::from(end.map_or(q.bpm.f64(), speed)),
            under: meter.under,
            exact,
            span,
            lead: beat_of(at - meter.at),
            rate: Rate::FILE,
        };
        if let Some(old) = out.last_mut() {
            old.end = s.frame;
        }
        if s.frame > MAX_FRAMES {
            if let Some(old) = out.last_mut() {
                old.end = MAX_FRAMES + 1;
            }
            break;
        }
        out.push(s);
        exact = s.after(span);
    }
    out
}
