// SPDX-License-Identifier: GPL-3.0-or-later
//! Edits of several clips at once and of stretches of time across tracks.
//!
//! Clips carry their own curves, fades and envelopes, which count frames of
//! the source, so these go wherever a clip goes. Curves of tracks and buses
//! count frames of the timeline: they stay in place when clips move, and move
//! with the time when time itself is taken out or put in.
//!
//! A project's track always has a clip. Where every clip was deleted, a silent
//! one of a single frame stands in for them, which older versions read too.
use super::{tempo::snapped, *};
use crate::audio::{
    automation::{self as auto, cut, Curve, Owner, Param, Point, Shape},
    routing,
};
use autoclips::travel::{Lot, Shift};

pub const MAX_FLAGS: usize = 1024;

/// A named place on the timeline.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Flag {
    pub frame: u64,
    #[serde(default)]
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub comment: String,
    /// As a clip chooses one. Zero is the one that all markers have.
    #[serde(default, skip_serializing_if = "plain")]
    pub color: u32,
}
fn plain(color: &u32) -> bool {
    *color == 0
}
/// What a project says about itself.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Info {
    pub title: String,
    pub author: String,
    pub comments: String,
    // For the tags of exported files. Left out while empty.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub album: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub year: String,
}
impl Info {
    pub const LONGEST: usize = 4000;
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
    pub(super) fn valid(&self) -> bool {
        let (album, year) = (&self.album, &self.year);
        [&self.title, &self.author, &self.comments, album, year]
            .iter()
            .all(|t| t.chars().count() <= Self::LONGEST)
    }
}
pub(super) fn valid_flags(flags: &[Flag]) -> bool {
    flags.len() <= MAX_FLAGS
        && flags.windows(2).all(|w| w[0].frame < w[1].frame)
        && flags.iter().all(|f| {
            f.frame <= MAX_FRAMES
                && f.name.chars().count() <= 80
                && rest::fits(&f.comment)
                && colors::valid(f.color, launcher::MAX_COLOR)
        })
}

/// Tracks a change of time is about. None means everything: all tracks, the
/// buses, tempo and meter, and the markers.
pub type Scope<'a> = Option<&'a [usize]>;

/// Curves of an owner without its track, with the automation clips in them.
type Loose<'a> = (Owner, &'a [Curve], &'a [Lot]);

/// Part of the timeline, taken out of a project. Times count from its start.
#[derive(Clone)]
pub struct Piece {
    pub len: u64,
    /// Whether it holds every track, with tempo and markers.
    pub whole: bool,
    pub lanes: Vec<PieceLane>,
    buses: Vec<(u16, Vec<Curve>)>,
    /// Curves that were marked beside whole tracks.
    loose: Vec<(Owner, Vec<Curve>, Vec<Lot>)>,
    bus_lots: Vec<(u16, Vec<Lot>)>,
    timing: Vec<Marker>,
    flags: Vec<Flag>,
    tonal: Option<key::Tonal>,
    /// Where its project has a tempo curve or other meters: the map there and
    /// the frame that this piece began at.
    time: Option<Time>,
}
#[derive(Clone)]
struct Time {
    map: Arc<[Section]>,
    at: u64,
    points: Vec<tempo::Point>,
    meters: Vec<tempo::Meter>,
}
#[derive(Clone)]
pub struct PieceLane {
    /// Where the track was.
    pub index: usize,
    /// The track it is from, with nothing but the clips of this piece.
    pub track: Track,
    curves: Vec<Curve>,
    /// Automation clips, by the lane they are in.
    lots: Vec<Lot>,
}

impl Clip {
    /// Stands in for no clip at all.
    pub fn blank() -> Self {
        Self {
            len: 1,
            silent: true,
            ..Self::default()
        }
    }
    pub fn is_blank(&self) -> bool {
        self.silent && self.len == 1
    }
}
impl Lane {
    /// Leave at least one clip, and no stand-in beside a real one.
    pub fn settle_clips(&mut self) {
        if self.clips.iter().any(|c| !c.is_blank()) {
            self.clips.retain(|c| !c.is_blank());
        } else {
            self.clips.truncate(1);
            if self.clips.is_empty() {
                self.clips.push(Clip::blank());
            }
        }
    }
    pub fn is_blank(&self) -> bool {
        self.clips.iter().all(Clip::is_blank)
    }
}

/// End one stretch of points where the next begins on the frame after.
fn join(points: &mut [Point], next: &[Point]) {
    if let (Some(a), Some(b)) = (points.last_mut(), next.first()) {
        let step = (a.value - b.value).abs() > 1e-3;
        a.shape = if step { Shape::Hold } else { Shape::Linear };
    }
}
/// A curve without the time between two frames.
pub(super) fn without(mut points: Vec<Point>, a: u64, b: u64) -> Vec<Point> {
    let (Some(first), Some(last)) = (points.first().copied(), points.last().copied()) else {
        return points;
    };
    if last.at < a {
        return points;
    }
    if first.at < a && a > 0 {
        cut(&mut points, a - 1);
    }
    if last.at > b && first.at < b {
        cut(&mut points, b);
    } else if last.at <= b {
        // Its last value goes on after the gap.
        points.retain(|p| p.at < b);
        let shape = Shape::Linear;
        points.push(Point { at: b, shape, ..last });
    }
    let mut head: Vec<Point> = points.iter().filter(|p| p.at < a).copied().collect();
    let tail: Vec<Point> = points
        .iter()
        .filter(|p| p.at >= b)
        .map(|p| Point {
            at: p.at - (b - a),
            ..*p
        })
        .collect();
    join(&mut head, &tail);
    head.extend(tail);
    head
}
/// A curve that rests for `len` frames from `at` on, and then goes on.
pub(super) fn with_rest(mut points: Vec<Point>, at: u64, len: u64) -> Vec<Point> {
    let (Some(first), Some(last)) = (points.first().copied(), points.last().copied()) else {
        return points;
    };
    if last.at < at {
        return points;
    }
    if first.at < at {
        cut(&mut points, at);
    }
    let i = points.partition_point(|p| p.at < at);
    let here = points[i];
    for p in &mut points[i..] {
        p.at += len;
    }
    if i > 0 && len > 0 {
        let shape = Shape::Linear;
        points.insert(i, Point { at, shape, ..here });
    }
    points.retain(|p| p.at <= MAX_FRAMES);
    points
}
/// The part of a curve between two frames, counted from the first.
fn part(points: &[Point], a: u64, b: u64) -> Vec<Point> {
    if points.is_empty() {
        return vec![];
    }
    let mut points = points.to_vec();
    cut(&mut points, a);
    cut(&mut points, b.max(a + 1) - 1);
    points.retain(|p| (a..b.max(a + 1)).contains(&p.at));
    points.iter_mut().for_each(|p| p.at -= a);
    points
}

/// Quarter notes between two frames, as someone means them.
fn beats(map: &[Section], a: u64, b: u64) -> f64 {
    snapped(map, b as i64) - snapped(map, a as i64)
}
type Reshape = Box<dyn FnOnce(&mut Session) -> Result<()>>;

/// Changes of time in a project whose tempo or meter changes. Time that is
/// taken out or put in takes its part of the curve along.
impl Session {
    fn curve_without(
        &self,
        (a, b): (u64, u64),
        scope: Scope<'_>,
    ) -> Result<Option<(Vec<Section>, Reshape)>> {
        if self.tempo.is_default() {
            return Ok(None);
        }
        let map = self.sections();
        if scope.is_some() {
            return Ok(Some((map, Box::new(|_| Ok(())))));
        }
        let (points, meters) = (self.points(), self.meters());
        let (from, to) = (spot(&map, a), spot(&map, b));
        let cut = to - from;
        let mut next = curve_until(&points, from);
        next.extend(curve_from(&points, to).into_iter().map(|p| tempo::Point {
            at: p.at - cut,
            ..p
        }));
        let mut signs: Vec<_> = meters.iter().filter(|m| m.at < from).copied().collect();
        signs.extend(meters_from(&meters, to).into_iter().map(|m| tempo::Meter {
            at: m.at - cut,
            ..m
        }));
        let change = move |s: &mut Session| s.set_tempo_map(&next, &signs);
        Ok(Some((map, Box::new(change))))
    }
    fn curve_with(
        &self,
        at: u64,
        len: u64,
        scope: Scope<'_>,
    ) -> Result<Option<(Vec<Section>, Reshape)>> {
        if self.tempo.is_default() {
            return Ok(None);
        }
        let map = self.sections();
        if scope.is_some() {
            return Ok(Some((map, Box::new(|_| Ok(())))));
        }
        let (points, meters) = (self.points(), self.meters());
        let from = spot(&map, at);
        let more = spot(&map, at + len) - from;
        let later = curve_from(&points, from);
        let mut next = curve_until(&points, from);
        // The new time has one tempo, the one that is reached there.
        let here = next.last().map_or(later[0].bpm, |p| p.bpm);
        next.push(tempo::Point {
            at: from,
            bpm: here,
            ramp: false,
        });
        next.extend(later.into_iter().map(|p| tempo::Point {
            at: p.at + more,
            ..p
        }));
        let mut signs = meters;
        for m in &mut signs {
            if m.at >= from.max(1) {
                m.at += more;
            }
        }
        let change = move |s: &mut Session| s.set_tempo_map(&next, &signs);
        Ok(Some((map, Box::new(change))))
    }
    /// Bring everything from some frame on to where its beats are, clips of
    /// notes too, which are laid out there when the edit ends.
    fn settle_time(&mut self, from: u64, to: &dyn Fn(u64) -> u64, scope: Scope<'_>) -> Result<()> {
        for i in self.scoped(scope) {
            let t = &mut self.tracks[i];
            if t.takes_notes() {
                let late = t.lane.clips.iter_mut();
                let late = late.filter(|c| c.start >= from && !c.audio);
                late.for_each(|c| c.start = to(c.start));
            }
        }
        self.carry(to, scope)
    }
    /// The curve and the meters of a loop written out up to `end`, and what
    /// comes after that as it was.
    pub(super) fn lap_curve(
        &self,
        lap: launcher::Lap,
        laps: u64,
        end: u64,
    ) -> (Vec<tempo::Point>, Vec<tempo::Meter>) {
        let map = self.sections();
        let (points, meters) = (self.points(), self.meters());
        let (mut curve, mut signs) = (vec![], vec![]);
        let mut base = 0;
        let mut add = |(from, to): (u64, u64)| {
            let place = |at: u64| at - from + base;
            let part = curve_until(&curve_from(&points, from), to);
            curve.extend(part.into_iter().map(|p| tempo::Point {
                at: place(p.at),
                ..p
            }));
            let part = meters_from(&meters, from).into_iter();
            signs.extend(part.filter(|m| m.at < to).map(|m| tempo::Meter {
                at: place(m.at),
                ..m
            }));
            base = place(to);
        };
        for k in 0..laps {
            let from = if k == 0 { 0 } else { lap.from };
            let to = lap.to.min(end - k * lap.len());
            add((spot(&map, from), spot(&map, to)));
        }
        if end < self.end() {
            add((spot(&map, end), 1 << 62));
        }
        (curve, signs)
    }
    /// The curve and the meters between two frames, counted from the first.
    fn time_of(&self, (a, b): (u64, u64), whole: bool) -> Time {
        let map: Arc<[Section]> = self.sections().into();
        let (mut points, mut meters) = (vec![], vec![]);
        if whole {
            let (from, to) = (spot(&map, a), spot(&map, b));
            let all = curve_until(&curve_from(&self.points(), from), to);
            points.extend(all.into_iter().map(|p| tempo::Point {
                at: p.at - from,
                ..p
            }));
            let all = meters_from(&self.meters(), from);
            let inside = all.into_iter().filter(|m| m.at < to);
            meters.extend(inside.map(|m| tempo::Meter {
                at: m.at - from,
                ..m
            }));
        }
        Time {
            map,
            at: a,
            points,
            meters,
        }
    }
    /// Paste on the beats, however long they take here.
    fn paste_beats(&mut self, piece: &Piece, at: u64, to: &[usize]) -> Result<()> {
        let steady: Arc<[Section]>;
        let (map, first) = match &piece.time {
            Some(t) => (&t.map, t.at),
            None => {
                // From a project with one tempo after another.
                let mut s = Session::default();
                let mut marks = piece.timing.iter();
                match marks.next() {
                    Some(m) => {
                        (s.bpm, s.meter) = (m.bpm, m.meter);
                        s.markers = marks.copied().collect();
                    }
                    None => s.bpm = self.bpm_at(at),
                }
                steady = s.sections().into();
                (&steady, 0)
            }
        };
        let zero = snapped(map, first as i64);
        let size = snapped(map, (first + piece.len) as i64) - zero;
        let here = self.sections();
        let base = snapped(&here, at as i64);
        if piece.whole {
            let own = match &piece.time {
                Some(t) => (t.points.clone(), t.meters.clone()),
                None => {
                    let marks: Vec<_> = map.iter().collect();
                    let point = |s: &&Section| tempo::Point {
                        at: tempo::parts(s.beats),
                        bpm: s.bpm,
                        ramp: false,
                    };
                    let sign = |s: &&Section| tempo::Meter {
                        at: tempo::parts(s.beats),
                        over: s.meter,
                        under: s.under,
                    };
                    (
                        marks.iter().map(point).collect(),
                        marks.iter().map(sign).collect(),
                    )
                }
            };
            self.lay_time(own, tempo::parts(base), tempo::parts(size))?;
        }
        let after: Arc<[Section]> = self.sections().into();
        let place = |x: u64| {
            let b = snapped(map, (first + x) as i64) - zero;
            tempo::frame(&after, base + b)
        };
        let start = tempo::frame(&after, base);
        let mut piece = piece.clone();
        let rel = |x: u64| place(x).saturating_sub(start);
        for lane in &mut piece.lanes {
            for c in &mut lane.track.lane.clips {
                c.start = rel(c.start);
            }
            for p in lane.curves.iter_mut().flat_map(|c| &mut c.points) {
                p.at = rel(p.at);
            }
            lane.curves
                .iter_mut()
                .for_each(|c| auto::unmet(&mut c.points));
        }
        let lots = piece.lanes.iter_mut().flat_map(|l| &mut l.lots);
        for lot in lots.chain(piece.bus_lots.iter_mut().flat_map(|b| &mut b.1)) {
            lot.carry(&rel);
        }
        for c in piece.buses.iter_mut().flat_map(|b| &mut b.1) {
            c.points.iter_mut().for_each(|p| p.at = rel(p.at));
            auto::unmet(&mut c.points);
        }
        for (_, curves, lots) in &mut piece.loose {
            for c in curves {
                c.points.iter_mut().for_each(|p| p.at = rel(p.at));
                auto::unmet(&mut c.points);
            }
            lots.iter_mut().for_each(|l| l.carry(&rel));
        }
        piece.flags.iter_mut().for_each(|f| f.frame = rel(f.frame));
        piece.len = rel(piece.len).max(1);
        piece.timing.clear();
        self.paste_frames(&piece, start, to)?;
        self.conform()
    }
    /// Put a stretch of curve and meters in place of what is there. Everything
    /// after it stays on its beats.
    fn lay_time(
        &mut self,
        (points, meters): (Vec<tempo::Point>, Vec<tempo::Meter>),
        at: u64,
        len: u64,
    ) -> Result<()> {
        let end = at + len;
        let (old, signs) = (self.points(), self.meters());
        let mut next = curve_until(&old, at);
        next.extend(
            points
                .into_iter()
                .map(|p| tempo::Point { at: p.at + at, ..p }),
        );
        next.extend(curve_from(&old, end));
        let mut all: Vec<_> = signs.iter().filter(|m| m.at < at).copied().collect();
        all.extend(
            meters
                .into_iter()
                .map(|m| tempo::Meter { at: m.at + at, ..m }),
        );
        all.extend(meters_from(&signs, end));
        self.retime(&next, &all)?;
        Ok(())
    }
}
/// The place in the map that a frame stands for.
fn spot(map: &[Section], frame: u64) -> u64 {
    tempo::parts(snapped(map, frame as i64))
}
/// Tempo at a place of a curve, before a jump there or after it.
fn tempo_at(points: &[tempo::Point], at: u64, after: bool) -> Bpm {
    let i = match after {
        true => points.partition_point(|p| p.at <= at),
        false => points.partition_point(|p| p.at < at),
    };
    let p = points[i.max(1) - 1];
    match points.get(i.max(1)).filter(|n| p.ramp && n.at > p.at) {
        Some(n) => {
            let k = (at.max(p.at) - p.at) as f64 / (n.at - p.at) as f64;
            (p.bpm.f64() + (n.bpm.f64() - p.bpm.f64()) * k).into()
        }
        None => p.bpm,
    }
}
/// The points before a place, and one that ends a ramp there.
fn curve_until(points: &[tempo::Point], at: u64) -> Vec<tempo::Point> {
    let mut out: Vec<_> = points.iter().filter(|p| p.at < at).copied().collect();
    if out.last().is_some_and(|p| p.ramp) {
        out.push(tempo::Point {
            at,
            bpm: tempo_at(points, at, false),
            ramp: false,
        });
    }
    out
}
/// One at a place and those after it.
fn curve_from(points: &[tempo::Point], at: u64) -> Vec<tempo::Point> {
    let i = points.partition_point(|p| p.at <= at).max(1) - 1;
    let mut out = vec![tempo::Point {
        at,
        bpm: tempo_at(points, at, true),
        ramp: points[i].ramp,
    }];
    out.extend(&points[i + 1..]);
    out
}
/// The meter at a place and those after it.
fn meters_from(meters: &[tempo::Meter], at: u64) -> Vec<tempo::Meter> {
    let i = meters.partition_point(|m| m.at <= at).max(1) - 1;
    let mut out = vec![tempo::Meter { at, ..meters[i] }];
    out.extend(&meters[i + 1..]);
    out
}

impl Session {
    /// Every curve of a track or bus with points, the two old envelopes too.
    fn held_curves(&self, owner: Owner) -> Vec<Curve> {
        let mut out = vec![];
        if let Owner::Track(_) = owner {
            for param in [Param::Gain, Param::Pan] {
                let points = auto::points(self, owner, &param).unwrap_or_default();
                if !points.is_empty() {
                    out.push(Curve {
                        param,
                        label: String::new(),
                        points,
                    });
                }
            }
        }
        let rest = auto::curves(self, owner).iter();
        out.extend(
            rest.filter(|c| !c.points.is_empty() && !c.param.envelope())
                .cloned(),
        );
        out
    }
    fn change_curves(
        &mut self,
        owner: Owner,
        shift: Shift,
        change: impl Fn(Vec<Point>) -> Vec<Point>,
    ) -> Result<()> {
        self.shift_blocks(owner, shift, &change)?;
        for c in self.held_curves(owner) {
            if self.held(owner, &c.param).is_some() {
                continue;
            }
            let next = change(c.points.clone());
            if next == c.points {
                continue;
            }
            if c.param.envelope() {
                auto::store(self, owner, &c.param, next)?;
                continue;
            }
            // A curve whose device is gone keeps its place in time as well.
            let list = auto::curves_mut(self, owner, &c.param).context("Choose a track or bus")?;
            if let Some(x) = list.iter_mut().find(|x| x.param == c.param) {
                x.points = next;
            }
        }
        Ok(())
    }
    fn change_time(
        &mut self,
        scope: Scope<'_>,
        shift: Shift,
        change: impl Fn(Vec<Point>) -> Vec<Point>,
    ) -> Result<()> {
        for i in self.scoped(scope) {
            self.change_curves(Owner::Track(i), shift, &change)?;
        }
        if scope.is_none() {
            let buses: Vec<u16> = self.routing.buses.iter().map(|b| b.id).collect();
            for id in buses {
                self.change_curves(Owner::Bus(id), shift, &change)?;
            }
            self.change_curves(Owner::PROJECT, shift, &change)?;
        }
        Ok(())
    }
    fn scoped(&self, scope: Scope<'_>) -> Vec<usize> {
        match scope {
            None => (0..self.tracks.len()).collect(),
            Some(list) => {
                let all = list.iter().copied();
                all.filter(|i| *i < self.tracks.len()).collect()
            }
        }
    }

    // --------------------------------------------------------------- time

    /// Empty a stretch of time. Curves stay.
    pub fn clear_range(&mut self, (a, b): (u64, u64), scope: Scope<'_>) -> Result<bool> {
        ensure!(a < b, "Select a range of time first");
        let mut changed = false;
        for i in self.scoped(scope) {
            self.tracks[i].cut_covered((a, b));
            let lane = &mut self.tracks[i].lane;
            if !lane
                .clips
                .iter()
                .any(|c| c.start < b && c.end() > a && !c.is_blank())
            {
                continue;
            }
            changed = true;
            self.keep_passes(i, |c| c.start < b && b < c.end());
            let lane = &mut self.tracks[i].lane;
            let around = |c: &Clip| [c.slice(0, a), c.slice(b, u64::MAX)];
            lane.clips = lane.clips.iter().flat_map(around).flatten().collect();
            lane.settle_clips();
        }
        Ok(changed)
    }
    /// Take a stretch of time out. What follows moves up, with its curves, but
    /// for those that are locked.
    pub fn delete_range(&mut self, range: (u64, u64), scope: Scope<'_>) -> Result<()> {
        self.around_locks(|s| s.take_out(range, scope))
    }
    fn take_out(&mut self, (a, b): (u64, u64), scope: Scope<'_>) -> Result<()> {
        ensure!(a < b, "Select a range of time first");
        let curve = self.curve_without((a, b), scope)?;
        self.clear_range((a, b), scope)?;
        for i in self.scoped(scope) {
            for c in &mut self.tracks[i].lane.clips {
                if c.start >= b {
                    c.start -= b - a;
                }
            }
        }
        self.change_time(scope, Shift::Out(a, b), |p| without(p, a, b))?;
        if scope.is_none() && curve.is_some() {
            self.cues.retain(|f| !(a..b).contains(&f.frame));
            for f in self.cues.iter_mut().filter(|f| f.frame >= b) {
                f.frame -= b - a;
            }
        } else if scope.is_none() {
            let (before, after) = (self.section(a.max(1) - 1), self.section(b));
            let inside = |m: &Marker| (a..=b).contains(&m.frame);
            self.markers.retain(|m| !inside(m));
            for m in &mut self.markers {
                if m.frame > b {
                    m.frame -= b - a;
                }
            }
            if (before.bpm, before.meter) != (after.bpm, after.meter) || a == 0 {
                self.timing(Marker {
                    frame: a,
                    bpm: after.bpm,
                    meter: after.meter,
                })?;
            }
            self.tonal.close(a, b);
            self.cues.retain(|f| !(a..b).contains(&f.frame));
            for f in &mut self.cues {
                if f.frame >= b {
                    f.frame -= b - a;
                }
            }
        }
        if let Some((before, change)) = curve {
            // The beats that followed are here now. In frames they may be off by
            // a rounding, or by more if the curve itself stays.
            let gone = beats(&before, a, b);
            change(self)?;
            let after = self.sections();
            let to = |x: u64| match x < a {
                true => x,
                false => tempo::frame(&after, snapped(&before, (x + b - a) as i64) - gone),
            };
            self.settle_time(a, &to, scope)?;
        }
        Ok(())
    }
    /// Put empty time in. Everything from `at` on moves back, with its curves,
    /// but for those that are locked.
    pub fn insert_range(&mut self, at: u64, len: u64, scope: Scope<'_>) -> Result<()> {
        self.around_locks(|s| s.put_in(at, len, scope))
    }
    fn put_in(&mut self, at: u64, len: u64, scope: Scope<'_>) -> Result<()> {
        ensure!(len > 0, "Select a range of time first");
        let curve = self.curve_with(at, len, scope)?;
        let tracks = self.scoped(scope);
        let end = tracks
            .iter()
            .flat_map(|i| &self.tracks[*i].lane.clips)
            .map(Clip::end)
            .max()
            .unwrap_or(0);
        ensure!(end.max(at) + len <= MAX_FRAMES, "Timeline limit reached");
        for i in tracks {
            self.tracks[i].cut_covered((at, at));
            self.keep_passes(i, |c| c.start < at && at < c.end());
            let lane = &mut self.tracks[i].lane;
            let around = |c: &Clip| {
                let later = c.slice(at, u64::MAX).map(|mut c| {
                    c.start += len;
                    c
                });
                [c.slice(0, at), later]
            };
            if !lane.is_blank() {
                lane.clips = lane.clips.iter().flat_map(around).flatten().collect();
                lane.settle_clips();
            }
        }
        self.change_time(scope, Shift::In(at, len), |p| with_rest(p, at, len))?;
        if scope.is_none() {
            // Empty for a project with a curve, and moved below.
            for m in &mut self.markers {
                if m.frame >= at.max(1) {
                    m.frame += len;
                }
            }
            self.markers.retain(|m| m.frame < MAX_FRAMES);
            self.tonal.open(at, len);
            for f in &mut self.cues {
                if f.frame >= at {
                    f.frame += len;
                }
            }
            self.cues.retain(|f| f.frame <= MAX_FRAMES);
        }
        if let Some((before, change)) = curve {
            let more = beats(&before, at, at + len);
            change(self)?;
            let after = self.sections();
            let to = |x: u64| match x < at + len {
                true => x,
                false => tempo::frame(&after, snapped(&before, (x - len) as i64) + more),
            };
            self.settle_time(at + len, &to, scope)?;
        }
        Ok(())
    }
    pub fn copy_range(&self, range: (u64, u64), scope: Scope<'_>) -> Result<Piece> {
        self.copy_marked(range, scope, &[])
    }
    /// The same with some curves that are marked beside these tracks.
    pub fn copy_marked(
        &self,
        (a, b): (u64, u64),
        scope: Scope<'_>,
        beside: &[(Owner, Param)],
    ) -> Result<Piece> {
        ensure!(a < b, "Select a range of time first");
        let curves = |owner| -> Vec<Curve> {
            let all = self.held_curves(owner).into_iter();
            all.map(|c| Curve {
                points: part(&c.points, a, b),
                ..c
            })
            .collect()
        };
        let lanes = self.scoped(scope).into_iter().map(|i| {
            let mut track = self.tracks[i].clone();
            track.cut_covered((a, b));
            let inside = track.lane.clips.iter().filter(|c| !c.is_blank());
            let mut clips: Vec<Clip> = inside.filter_map(|c| c.slice(a, b)).collect();
            clips.iter_mut().for_each(|c| c.start -= a);
            track.lane.clips = clips;
            PieceLane {
                index: i,
                track,
                curves: curves(Owner::Track(i)),
                lots: self.lots(Owner::Track(i), (a, b)),
            }
        });
        let lanes: Vec<_> = lanes.collect();
        ensure!(!lanes.is_empty(), "Select a track first");
        let whole = scope.is_none();
        let mut loose: Vec<(Owner, Vec<Curve>, Vec<Lot>)> = vec![];
        for (owner, param) in beside {
            let mut own = curves(*owner);
            own.retain(|c| c.param == *param);
            let mut lots = self.lots(*owner, (a, b));
            lots.retain(|l| l.param == *param);
            loose.push((*owner, own, lots));
        }
        let start = self.section(a);
        let mut timing = vec![];
        let mut flags = vec![];
        let (mut buses, mut bus_lots) = (vec![], vec![]);
        let time = (!self.tempo.is_default()).then(|| self.time_of((a, b), whole));
        if whole {
            timing.push(Marker {
                frame: 0,
                bpm: start.bpm,
                meter: start.meter,
            });
            let inside = self.markers.iter().filter(|m| a < m.frame && m.frame < b);
            timing.extend(inside.map(|m| Marker {
                frame: m.frame - a,
                ..*m
            }));
            let inside = self.cues.iter().filter(|f| (a..b).contains(&f.frame));
            flags.extend(inside.map(|f| Flag {
                frame: f.frame - a,
                name: f.name.clone(),
                comment: f.comment.clone(),
                color: f.color,
            }));
            let all = self.routing.buses.iter();
            buses.extend(all.map(|x| (x.id, curves(Owner::Bus(x.id)))));
            // The project counts as the bus with no number.
            buses.push((0, curves(Owner::PROJECT)));
            let ids: Vec<u16> = buses.iter().map(|b| b.0).collect();
            bus_lots.extend(
                ids.into_iter()
                    .map(|id| (id, self.lots(Owner::Bus(id), (a, b)))),
            );
        }
        Ok(Piece {
            len: b - a,
            whole,
            lanes,
            buses,
            loose,
            bus_lots,
            timing,
            flags,
            tonal: whole.then(|| self.tonal.slice(a, b)),
            time,
        })
    }
    /// Lay points over a curve from `at` on, for `len` frames.
    fn lay_curve(
        &mut self,
        owner: Owner,
        c: &Curve,
        lots: &[Lot],
        (at, len): (u64, u64),
    ) -> Result<()> {
        // Only what this track has can be moved.
        if c.points.is_empty() || auto::info(self, owner, &c.param).is_none() {
            return Ok(());
        }
        let lot = lots.iter().find(|l| l.param == c.param);
        if lot.is_some() || self.held(owner, &c.param).is_some() {
            let bare = Lot::bare(&c.param, &c.points);
            return self.lay_lot(owner, lot.unwrap_or(&bare), (at, len));
        }
        let rest = auto::read(self, owner, &c.param).unwrap_or(0.5);
        let mut out = auto::points(self, owner, &c.param).unwrap_or_default();
        if out.is_empty() {
            out.push(Point::new(at.max(1) - 1, rest, Shape::Linear));
        }
        let head = at.checked_sub(1).and_then(|k| cut(&mut out, k));
        let after = cut(&mut out, at + len).unwrap_or(out.len());
        let tail = out.split_off(after);
        out.truncate(head.map_or(0, |i| i + 1));
        let mut inner = c.points.clone();
        inner.iter_mut().for_each(|p| p.at += at);
        join(&mut out, &inner);
        join(&mut inner, &tail);
        out.extend(inner);
        out.extend(tail);
        out.retain(|p| p.at <= MAX_FRAMES);
        auto::store(self, owner, &c.param, out)
    }
    /// Curves that a piece has beside its tracks, with the owners that they go
    /// to: as many tracks further down as its first track.
    fn loose_of<'a>(&self, piece: &'a Piece, to: &[usize]) -> Vec<Loose<'a>> {
        let first = piece.lanes.first().zip(to.first());
        let by = first.map_or(0, |(l, i)| *i as i64 - l.index as i64);
        let place = |o: Owner| match o {
            Owner::Track(i) => {
                let i = usize::try_from(i as i64 + by).ok()?;
                (i < self.tracks.len()).then_some(Owner::Track(i))
            }
            Owner::Bus(id) => (id == 0 || self.routing.bus(id).is_some()).then_some(o),
            o => Some(o),
        };
        let all = piece.loose.iter();
        all.filter_map(|(o, c, l)| Some((place(*o)?, &c[..], &l[..])))
            .collect()
    }
    /// Put empty time into those curves, before a piece is pasted into it.
    pub fn insert_beside(&mut self, piece: &Piece, at: u64, to: &[usize]) -> Result<()> {
        let all = self.loose_of(piece, to).into_iter();
        let all = all.flat_map(|(o, c, _)| c.iter().map(move |c| (o, c.param.clone())));
        let all: Vec<_> = all.collect();
        let time = (at, at + piece.len);
        self.time_curves(time, super::ranges::curves::Time::Insert, &all)?;
        Ok(())
    }
    /// Put a piece on tracks: the first lane on `to[0]` and so on. It takes the
    /// place of what is there, unless its time was put in before.
    pub fn paste_range(&mut self, piece: &Piece, at: u64, to: &[usize]) -> Result<()> {
        self.around_locks(|s| s.lay_piece(piece, at, to))
    }
    fn lay_piece(&mut self, piece: &Piece, at: u64, to: &[usize]) -> Result<()> {
        if piece.time.is_some() || !self.tempo.is_default() {
            return self.paste_beats(piece, at, to);
        }
        self.paste_frames(piece, at, to)
    }
    fn paste_frames(&mut self, piece: &Piece, at: u64, to: &[usize]) -> Result<()> {
        ensure!(at + piece.len <= MAX_FRAMES, "Timeline limit reached");
        ensure!(to.len() == piece.lanes.len(), "Select a track first");
        self.clear_range((at, at + piece.len), Some(to))?;
        let mut carry = clips::Carry::default();
        for (lane, &i) in piece.lanes.iter().zip(to) {
            for c in &lane.track.lane.clips {
                let mut c = self.graft_with(i, &lane.track, c, &mut carry)?;
                c.start += at;
                self.tracks[i].lane.clips.push(c);
            }
            self.tracks[i].lane.settle_clips();
            for c in &lane.curves {
                self.lay_curve(Owner::Track(i), c, &lane.lots, (at, piece.len))?;
            }
        }
        for (owner, curves, lots) in self.loose_of(piece, to) {
            for c in curves {
                self.lay_curve(owner, c, lots, (at, piece.len))?;
            }
        }
        for (id, curves) in &piece.buses {
            let lots = piece.bus_lots.iter().find(|b| b.0 == *id);
            let lots = lots.map_or(&[][..], |b| &b.1);
            if *id == 0 || self.routing.bus(*id).is_some() {
                for c in curves {
                    self.lay_curve(Owner::Bus(*id), c, lots, (at, piece.len))?;
                }
            }
        }
        for f in &piece.flags {
            self.add_flag(at + f.frame, &f.name)?;
        }
        if let Some(keys) = &piece.tonal {
            self.tonal.lay(keys, at, piece.len)?;
        }
        if !piece.timing.is_empty() {
            let end = at + piece.len;
            let after = self.section(end);
            self.markers.retain(|m| !(at..end).contains(&m.frame));
            for m in &piece.timing {
                let here = self.section(at + m.frame);
                if (here.bpm, here.meter) != (m.bpm, m.meter) {
                    self.timing(Marker {
                        frame: at + m.frame,
                        ..*m
                    })?;
                }
            }
            let here = self.section(end);
            if (here.bpm, here.meter) != (after.bpm, after.meter) && end < MAX_FRAMES {
                self.timing(Marker {
                    frame: end,
                    bpm: after.bpm,
                    meter: after.meter,
                })?;
            }
        }
        Ok(())
    }
    /// Repeat a stretch of time right after itself.
    pub fn duplicate_range(&mut self, (a, b): (u64, u64), scope: Scope<'_>) -> Result<()> {
        let piece = self.copy_range((a, b), scope)?;
        self.insert_range(b, b - a, scope)?;
        let to: Vec<usize> = piece.lanes.iter().map(|l| l.index).collect();
        self.paste_range(&piece, b, &to)
    }

    // -------------------------------------------------------------- clips

    fn picked(&self, clips: &[(usize, usize)]) -> Result<Vec<(usize, usize)>> {
        let mut out = clips.to_vec();
        out.sort_unstable();
        out.dedup();
        let real = |&(i, j): &(usize, usize)| {
            let c = self.tracks.get(i).and_then(|t| t.lane.clips.get(j));
            c.is_some_and(|c| !c.is_blank())
        };
        out.retain(real);
        ensure!(!out.is_empty(), "Select a clip first");
        Ok(out)
    }
    /// First start and last end of some clips.
    pub fn clip_span(&self, clips: &[(usize, usize)]) -> Option<(u64, u64)> {
        let picked = self.picked(clips).ok()?;
        let all = || picked.iter().map(|&(i, j)| &self.tracks[i].lane.clips[j]);
        Some((all().map(|c| c.start).min()?, all().map(Clip::end).max()?))
    }
    pub fn delete_clips(&mut self, clips: &[(usize, usize)]) -> Result<usize> {
        let picked = self.picked(clips)?;
        for &(i, j) in picked.iter().rev() {
            self.tracks[i].lane.clips.remove(j);
        }
        for &(i, _) in &picked {
            self.tracks[i].lane.settle_clips();
        }
        Ok(picked.len())
    }
    /// Where clips begin that are moved by `dt` frames, the first of which is at
    /// `first`. Under a tempo curve they stay as many beats apart as they are.
    pub(super) fn places(&self, first: u64, dt: i64) -> impl Fn(u64) -> u64 {
        let map = (!self.tempo.is_default()).then(|| self.sections());
        move |start: u64| match &map {
            Some(map) if dt != 0 => {
                let by = beats(map, first, (first as i64 + dt) as u64);
                tempo::frame(map, snapped(map, start as i64) + by)
            }
            _ => (start as i64 + dt) as u64,
        }
    }
    /// Move or copy clips by `dt` frames, and to the track that `to` gives for
    /// their own. Returns where they are now.
    pub fn move_clips(
        &mut self,
        clips: &[(usize, usize)],
        dt: i64,
        to: impl Fn(usize) -> Option<usize>,
        copy: bool,
    ) -> Result<Vec<(usize, usize)>> {
        let picked = self.picked(clips)?;
        let (first, last) = self.clip_span(&picked).context("Select a clip first")?;
        ensure!(
            first as i64 + dt >= 0 && last as i64 + dt <= MAX_FRAMES as i64,
            "Timeline limit reached"
        );
        // They stay as far apart as they are, whatever they hold.
        let place = self.places(first, dt);
        if self.apart(&picked, &to) {
            let one = |s: &mut Self, own: clips::Picks| Ok((s.shift(own, &place, &to, copy)?, ()));
            return Ok(self.by_kind(&picked, &to, one)?.0);
        }
        self.shift(&picked, &place, &to, copy)
    }
    fn shift(
        &mut self,
        picked: clips::Picks,
        place: &dyn Fn(u64) -> u64,
        to: &dyn Fn(usize) -> Option<usize>,
        copy: bool,
    ) -> Result<Vec<(usize, usize)>> {
        let mut out = vec![];
        let mut gone = vec![];
        let mut carry = clips::Carry::default();
        let mut source: Option<(usize, Track)> = None;
        for &(i, j) in picked {
            let target = to(i).filter(|k| *k < self.tracks.len());
            let target = target.context("There is no track to move this clip to")?;
            let start = place(self.tracks[i].lane.clips[j].start);
            if target == i && !copy {
                self.tracks[i].lane.clips[j].start = start;
                out.push((i, j));
                continue;
            }
            // As it was: what is copied onto a track is not copied again.
            if source.as_ref().is_none_or(|s| s.0 != i) {
                source = Some((i, self.tracks[i].clone()));
            }
            let Some((_, from)) = &source else { continue };
            let mut c = self.graft_with(target, from, &from.lane.clips[j], &mut carry)?;
            c.start = start;
            let lane = &mut self.tracks[target].lane;
            // The stand-in for no clip goes, before places are counted.
            lane.clips.retain(|c| !c.is_blank());
            lane.clips.push(c);
            out.push((target, lane.clips.len() - 1));
            if !copy {
                gone.push((i, j));
            }
        }
        gone.sort_unstable();
        for &(i, j) in gone.iter().rev() {
            self.tracks[i].lane.clips.remove(j);
            for p in &mut out {
                if p.0 == i && p.1 > j {
                    p.1 -= 1;
                }
            }
            self.tracks[i].lane.settle_clips();
        }
        out.sort_unstable();
        Ok(out)
    }
    /// Cut clips at a frame. Returns both halves of each, and how many were
    /// cut.
    pub fn split_clips(
        &mut self,
        clips: &[(usize, usize)],
        at: u64,
    ) -> Result<(Vec<(usize, usize)>, usize)> {
        let picked = self.picked(clips)?;
        let mut out: Vec<(usize, usize)> = vec![];
        let mut count = 0;
        for &(i, j) in picked.iter().rev() {
            // Behind the start of a clip that covers it there is nothing to cut.
            let covered = self.tracks[i].clip_ends()[j] <= at;
            if !covered && self.tracks[i].split(j, at) {
                count += 1;
                for p in out.iter_mut().filter(|p| p.0 == i && p.1 > j) {
                    p.1 += 1;
                }
                out.push((i, j + 1));
            }
            out.push((i, j));
        }
        out.sort_unstable();
        Ok((out, count))
    }

    // ------------------------------------------------------------ markers

    /// Add a marker. One that is there already keeps its name.
    pub fn add_flag(&mut self, frame: u64, name: &str) -> Result<usize> {
        ensure!(frame <= MAX_FRAMES, "Timeline limit reached");
        match self.cues.binary_search_by_key(&frame, |f| f.frame) {
            Ok(i) => Ok(i),
            Err(i) => {
                ensure!(self.cues.len() < MAX_FLAGS, "Up to {MAX_FLAGS} markers");
                let name = name.trim().chars().take(80).collect();
                let flag = Flag {
                    frame,
                    name,
                    ..Flag::default()
                };
                self.cues.insert(i, flag);
                Ok(i)
            }
        }
    }
    /// Move a marker. Returns its new position in the list.
    pub fn move_flag(&mut self, i: usize, frame: u64) -> Result<usize> {
        ensure!(i < self.cues.len(), "Choose a marker first");
        ensure!(frame <= MAX_FRAMES, "Timeline limit reached");
        if self.cues[i].frame == frame {
            return Ok(i);
        }
        let taken = self.cues.iter().any(|f| f.frame == frame);
        ensure!(!taken, "There is a marker already");
        let mut f = self.cues.remove(i);
        f.frame = frame;
        let at = self.cues.partition_point(|x| x.frame < frame);
        self.cues.insert(at, f);
        Ok(at)
    }

    /// Bring a clip of another track, or another project, onto a track with
    /// its audio or notes. It keeps its start.
    pub fn graft(&mut self, track: usize, from: &Track, c: &Clip) -> Result<Clip> {
        self.graft_with(track, from, c, &mut clips::Carry::default())
    }
    pub(super) fn graft_with(
        &mut self,
        track: usize,
        from: &Track,
        c: &Clip,
        carry: &mut clips::Carry,
    ) -> Result<Clip> {
        let bpm = self.pace();
        let t = self.tracks.get_mut(track).context("Choose a track")?;
        t.graft_any(from, c, bpm, (track, carry))
    }
    /// Reject anything a project file could not hold.
    pub fn check_whole(&self) -> Result<()> {
        ensure!(
            valid_flags(&self.cues)
                && self.info.valid()
                && self.valid_folders()
                && self.tonal.valid(),
            "Invalid project"
        );
        routing::check(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::automation::value;
    use crate::audio;

    fn tone(frames: u32, hz: f32) -> Track {
        create("Tone".into(), |w| {
            for k in 0..frames {
                let x = (k as f32 * hz / 48_000. * std::f32::consts::TAU).sin() * 0.2;
                w.write_sample(x)?;
                w.write_sample(x)?;
            }
            Ok(())
        })
        .unwrap()
    }
    fn session() -> Session {
        let mut s = Session {
            tracks: vec![tone(96_000, 220.), tone(96_000, 330.)],
            master: 1.,
            ..Session::default()
        };
        for t in &mut s.tracks {
            t.lane.volume = 1.;
            t.lane.clips = (0..4)
                .map(|k| Clip {
                    start: k * 24_000,
                    offset: k * 24_000,
                    len: 24_000,
                    ..Clip::default()
                })
                .collect();
        }
        s
    }
    fn wave(s: &Session) -> Vec<f32> {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("x.wav");
        audio::export(s, &p).unwrap();
        let mut r = WavReader::open(p).unwrap();
        r.samples::<f32>().map(|x| x.unwrap()).step_by(2).collect()
    }
    fn near(a: &[f32], b: &[f32]) {
        assert_eq!(a.len(), b.len());
        let worst = a.iter().zip(b).map(|(a, b)| (a - b).abs());
        let worst = worst.fold(0f32, f32::max);
        assert!(worst < 2e-3, "differs by {worst}");
    }
    fn ramp() -> Vec<Point> {
        vec![
            Point::new(0, 0., Shape::Linear),
            Point::new(96_000, 1., Shape::Linear),
        ]
    }

    #[test]
    fn ripple_moves_clips_curves_tempo_and_markers() -> Result<()> {
        let mut s = session();
        auto::store(&mut s, Owner::Track(0), &Param::Gain, ramp())?;
        auto::store(&mut s, Owner::Track(1), &Param::Volume, ramp())?;
        s.timing(Marker {
            frame: 48_000,
            bpm: 90.into(),
            meter: 3,
        })?;
        s.add_flag(24_000, "Verse")?;
        s.add_flag(72_000, "Chorus")?;
        let before = wave(&s);
        let mut t = s.clone();
        t.delete_range((12_000, 60_000), None)?;
        let after = wave(&t);
        // It sounds as if that time had been cut out of the tape.
        let want = [&before[..12_000], &before[60_000..]].concat();
        near(&after[..11_900], &want[..11_900]);
        near(&after[12_100..], &want[12_100..]);
        assert_eq!(
            t.cues,
            [Flag {
                frame: 24_000,
                name: "Chorus".into(),
                ..Flag::default()
            }]
        );
        assert_eq!(t.section(12_000).bpm, 90);
        assert_eq!(t.section(11_999).bpm, 120);
        // Putting time in is the opposite, and the curves rest meanwhile.
        let mut u = s.clone();
        u.insert_range(30_000, 20_000, None)?;
        let wide = wave(&u);
        assert!(wide[30_100..50_000].iter().all(|x| *x == 0.));
        near(&wide[..30_000], &before[..30_000]);
        near(&wide[50_100..], &before[30_100..]);
        assert_eq!(u.section(68_000).bpm, 90);
        assert_eq!(u.section(67_999).bpm, 120);
        u.delete_range((30_000, 50_000), None)?;
        near(&wave(&u)[30_100..], &before[30_100..]);
        assert_eq!(u.markers, s.markers);
        assert_eq!(u.cues, s.cues);
        // Chosen tracks leave the others, the tempo and the markers alone.
        let mut v = s.clone();
        v.delete_range((12_000, 60_000), Some(&[1]))?;
        assert_eq!(v.tracks[0].lane, s.tracks[0].lane);
        assert_eq!((v.markers.len(), v.cues.len()), (1, 2));
        assert_eq!(v.tracks[1].lane.clips.last().unwrap().end(), 48_000);
        Ok(())
    }
    #[test]
    fn pieces_come_back_with_their_curves() -> Result<()> {
        let mut s = session();
        auto::store(&mut s, Owner::Track(0), &Param::Gain, ramp())?;
        s.timing(Marker {
            frame: 36_000,
            bpm: 100.into(),
            meter: 4,
        })?;
        let before = wave(&s);
        let mut t = s.clone();
        t.duplicate_range((24_000, 48_000), None)?;
        let twice = wave(&t);
        let part = &before[24_000..48_000];
        near(&twice[48_100..72_000], &part[100..]);
        near(&twice[72_100..], &before[48_100..]);
        assert_eq!(t.section(59_000).bpm, 120);
        assert_eq!(t.section(61_000).bpm, 100);
        // Over what is there, on one track.
        let piece = s.copy_range((0, 24_000), Some(&[0]))?;
        assert!(!piece.whole);
        let mut u = s.clone();
        u.paste_range(&piece, 60_000, &[1])?;
        assert_eq!(u.tracks[0].lane, s.tracks[0].lane);
        let heard = &u.tracks[1];
        let c = heard.lane.clips.last().unwrap();
        assert_eq!((c.start, c.len), (60_000, 24_000));
        let source = heard.media.samples(c.offset, 24_000)?;
        assert_eq!(source, s.tracks[0].media.samples(0, 24_000)?);
        let gain = |at| {
            value(
                &auto::points(&u, Owner::Track(1), &Param::Gain).unwrap(),
                at,
            )
        };
        assert!(gain(72_000).unwrap() < 0.13 && gain(90_000).unwrap() == 0.5);
        Ok(())
    }
    #[test]
    fn clips_move_copy_split_and_go_together() -> Result<()> {
        let mut s = session();
        let all = [(0, 1), (0, 2), (1, 0)];
        assert_eq!(s.clip_span(&all), Some((0, 72_000)));
        let same = |i| Some(i);
        assert!(s.clone().move_clips(&all, -1, same, false).is_err());
        let at = s.move_clips(&all, 96_000, same, true)?;
        assert_eq!(at, [(0, 4), (0, 5), (1, 4)]);
        assert_eq!(s.tracks[1].lane.clips[4].start, 96_000);
        // Down one track, with the audio.
        let low = s.move_clips(&[(0, 4), (0, 0)], 0, |i| Some(i + 1), false)?;
        assert_eq!(low, [(1, 5), (1, 6)]);
        assert_eq!(s.tracks[0].lane.clips.len(), 4);
        let c = &s.tracks[1].lane.clips[6];
        let moved = s.tracks[1].media.samples(c.offset, c.len)?;
        assert_eq!(moved, s.tracks[0].media.samples(24_000, 24_000)?);
        assert!(s.move_clips(&low, 0, |i| Some(i + 1), false).is_err());
        let (halves, n) = s.split_clips(&[(0, 0), (0, 1), (1, 1)], 36_000)?;
        assert_eq!((halves.len(), n), (5, 2));
        // The last clip leaves a silent stand-in, which later versions hide
        // and earlier ones can open.
        let every: Vec<_> = (0..s.tracks[0].lane.clips.len()).map(|j| (0, j)).collect();
        s.delete_clips(&every)?;
        assert!(s.tracks[0].lane.is_blank());
        assert!(s.delete_clips(&[(0, 0)]).is_err());
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("x.tcs");
        s.save(&path, false)?;
        assert!(Session::open(&path)?.tracks[0].lane.is_blank());
        let back = s.move_clips(&[(1, 0)], 0, |_| Some(0), true)?;
        assert_eq!(back, [(0, 0)]);
        assert_eq!(s.tracks[0].lane.clips.len(), 1);
        Ok(())
    }
    #[test]
    fn markers_stay_in_order() -> Result<()> {
        let mut s = session();
        for at in [30_000, 10_000, 20_000] {
            s.add_flag(at, &format!("{at}"))?;
        }
        assert_eq!(s.move_flag(0, 25_000)?, 1);
        assert!(s.move_flag(0, 25_000).is_err());
        let frames: Vec<u64> = s.cues.iter().map(|f| f.frame).collect();
        assert_eq!(frames, [20_000, 25_000, 30_000]);
        assert_eq!(s.cues[1].name, "10000");
        s.check_whole()
    }
}
