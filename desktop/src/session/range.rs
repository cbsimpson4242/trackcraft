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
use super::*;
use crate::audio::{
    automation::{self as auto, cut, value, Curve, Owner, Param, Point, Shape},
    routing,
};

pub const MAX_FLAGS: usize = 1024;

/// A named place on the timeline.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Flag {
    pub frame: u64,
    #[serde(default)]
    pub name: String,
}
/// What a project says about itself.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Info {
    pub title: String,
    pub author: String,
    pub comments: String,
}
impl Info {
    pub const LONGEST: usize = 4000;
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
    pub(super) fn valid(&self) -> bool {
        [&self.title, &self.author, &self.comments]
            .iter()
            .all(|t| t.chars().count() <= Self::LONGEST)
    }
}
pub(super) fn valid_flags(flags: &[Flag]) -> bool {
    flags.len() <= MAX_FLAGS
        && flags.windows(2).all(|w| w[0].frame < w[1].frame)
        && flags
            .iter()
            .all(|f| f.frame <= MAX_FRAMES && f.name.chars().count() <= 80)
}

/// Tracks a change of time is about. None means everything: all tracks, the
/// buses, tempo and meter, and the markers.
pub type Scope<'a> = Option<&'a [usize]>;

/// Part of the timeline, taken out of a project. Times count from its start.
#[derive(Clone)]
pub struct Piece {
    pub len: u64,
    /// Whether it holds every track, with tempo and markers.
    pub whole: bool,
    pub lanes: Vec<PieceLane>,
    buses: Vec<(u16, Vec<Curve>)>,
    timing: Vec<Marker>,
    flags: Vec<Flag>,
    tonal: Option<key::Tonal>,
}
#[derive(Clone)]
pub struct PieceLane {
    /// Where the track was.
    pub index: usize,
    /// The track it is from, with nothing but the clips of this piece.
    pub track: Track,
    curves: Vec<Curve>,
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
fn without(mut points: Vec<Point>, a: u64, b: u64) -> Vec<Point> {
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
        let v = value(&points, b).unwrap_or(last.value);
        points.retain(|p| p.at < b);
        points.push(Point::new(b, v, Shape::Linear));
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
fn with_rest(mut points: Vec<Point>, at: u64, len: u64) -> Vec<Point> {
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
        points.insert(i, Point::new(at, here.value, Shape::Linear));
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
        change: impl Fn(Vec<Point>) -> Vec<Point>,
    ) -> Result<()> {
        for c in self.held_curves(owner) {
            let next = change(c.points.clone());
            if next == c.points {
                continue;
            }
            if c.param.envelope() {
                auto::store(self, owner, &c.param, next)?;
                continue;
            }
            // A curve whose device is gone keeps its place in time as well.
            let list = match owner {
                Owner::Track(i) => &mut self.tracks[i].lane.curves,
                Owner::PROJECT => &mut self.globals.curves,
                Owner::Bus(id) => {
                    let at = self.routing.index(id).context("Choose a bus")?;
                    &mut self.routing.buses[at].curves
                }
                Owner::Clip(..) => bail!("Clips carry their own curves"),
            };
            if let Some(x) = list.iter_mut().find(|x| x.param == c.param) {
                x.points = next;
            }
        }
        Ok(())
    }
    fn change_time(
        &mut self,
        scope: Scope<'_>,
        change: impl Fn(Vec<Point>) -> Vec<Point>,
    ) -> Result<()> {
        for i in self.scoped(scope) {
            self.change_curves(Owner::Track(i), &change)?;
        }
        if scope.is_none() {
            let buses: Vec<u16> = self.routing.buses.iter().map(|b| b.id).collect();
            for id in buses {
                self.change_curves(Owner::Bus(id), &change)?;
            }
            self.change_curves(Owner::PROJECT, &change)?;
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
            let lane = &mut self.tracks[i].lane;
            if !lane
                .clips
                .iter()
                .any(|c| c.start < b && c.end() > a && !c.is_blank())
            {
                continue;
            }
            changed = true;
            let around = |c: &Clip| [c.slice(0, a), c.slice(b, u64::MAX)];
            lane.clips = lane.clips.iter().flat_map(around).flatten().collect();
            lane.settle_clips();
        }
        Ok(changed)
    }
    /// Take a stretch of time out. What follows moves up, with its curves.
    pub fn delete_range(&mut self, (a, b): (u64, u64), scope: Scope<'_>) -> Result<()> {
        ensure!(a < b, "Select a range of time first");
        self.clear_range((a, b), scope)?;
        for i in self.scoped(scope) {
            for c in &mut self.tracks[i].lane.clips {
                if c.start >= b {
                    c.start -= b - a;
                }
            }
        }
        self.change_time(scope, |p| without(p, a, b))?;
        if scope.is_none() {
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
        Ok(())
    }
    /// Put empty time in. Everything from `at` on moves back, with its curves.
    pub fn insert_range(&mut self, at: u64, len: u64, scope: Scope<'_>) -> Result<()> {
        ensure!(len > 0, "Select a range of time first");
        let tracks = self.scoped(scope);
        let end = tracks
            .iter()
            .flat_map(|i| &self.tracks[*i].lane.clips)
            .map(Clip::end)
            .max()
            .unwrap_or(0);
        ensure!(end.max(at) + len <= MAX_FRAMES, "Timeline limit reached");
        for i in tracks {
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
        self.change_time(scope, |p| with_rest(p, at, len))?;
        if scope.is_none() {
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
        Ok(())
    }
    pub fn copy_range(&self, (a, b): (u64, u64), scope: Scope<'_>) -> Result<Piece> {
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
            let inside = track.lane.clips.iter().filter(|c| !c.is_blank());
            let mut clips: Vec<Clip> = inside.filter_map(|c| c.slice(a, b)).collect();
            clips.iter_mut().for_each(|c| c.start -= a);
            track.lane.clips = clips;
            PieceLane {
                index: i,
                track,
                curves: curves(Owner::Track(i)),
            }
        });
        let lanes: Vec<_> = lanes.collect();
        ensure!(!lanes.is_empty(), "Select a track first");
        let whole = scope.is_none();
        let start = self.section(a);
        let mut timing = vec![];
        let mut flags = vec![];
        let mut buses = vec![];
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
            }));
            let all = self.routing.buses.iter();
            buses.extend(all.map(|x| (x.id, curves(Owner::Bus(x.id)))));
            // The project counts as the bus with no number.
            buses.push((0, curves(Owner::PROJECT)));
        }
        Ok(Piece {
            len: b - a,
            whole,
            lanes,
            buses,
            timing,
            flags,
            tonal: whole.then(|| self.tonal.slice(a, b)),
        })
    }
    /// Lay points over a curve from `at` on, for `len` frames.
    fn lay_curve(&mut self, owner: Owner, c: &Curve, at: u64, len: u64) -> Result<()> {
        // Only what this track has can be moved.
        if c.points.is_empty() || auto::info(self, owner, &c.param).is_none() {
            return Ok(());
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
    /// Put a piece on tracks: the first lane on `to[0]` and so on. It takes the
    /// place of what is there, unless its time was put in before.
    pub fn paste_range(&mut self, piece: &Piece, at: u64, to: &[usize]) -> Result<()> {
        ensure!(at + piece.len <= MAX_FRAMES, "Timeline limit reached");
        ensure!(to.len() == piece.lanes.len(), "Select a track first");
        self.clear_range((at, at + piece.len), Some(to))?;
        for (lane, &i) in piece.lanes.iter().zip(to) {
            for c in &lane.track.lane.clips {
                let mut c = self.graft(i, &lane.track, c)?;
                c.start += at;
                self.tracks[i].lane.clips.push(c);
            }
            self.tracks[i].lane.settle_clips();
            for c in &lane.curves {
                self.lay_curve(Owner::Track(i), c, at, piece.len)?;
            }
        }
        for (id, curves) in &piece.buses {
            if *id == 0 || self.routing.bus(*id).is_some() {
                for c in curves {
                    self.lay_curve(Owner::Bus(*id), c, at, piece.len)?;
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
        let mut out = vec![];
        let mut gone = vec![];
        for &(i, j) in &picked {
            let target = to(i).filter(|k| *k < self.tracks.len());
            let target = target.context("There is no track to move this clip to")?;
            let start = (self.tracks[i].lane.clips[j].start as i64 + dt) as u64;
            if target == i && !copy {
                self.tracks[i].lane.clips[j].start = start;
                out.push((i, j));
                continue;
            }
            let from = self.tracks[i].clone();
            let mut c = self.graft(target, &from, &from.lane.clips[j])?;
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
            if self.tracks[i].split(j, at) {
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
                self.cues.insert(i, Flag { frame, name });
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
        let live = self.played(from);
        let t = self.tracks.get_mut(track).context("Choose a track")?;
        let same = Arc::ptr_eq(&t.media, &from.media);
        if let Some(why) = live.filter(|_| !t.takes_notes() && !same) {
            bail!("Bounce {} first. {why}", from.lane.name);
        }
        t.graft(from, c)
    }
    /// Whether `graft` can put clips of one track on another.
    pub fn fits(&self, track: usize, from: &Track) -> bool {
        let Some(t) = self.tracks.get(track) else {
            return false;
        };
        Arc::ptr_eq(&t.media, &from.media)
            // Notes would turn into the audio they make.
            || from.takes_notes() == t.takes_notes()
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
            bpm: 90,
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
                name: "Chorus".into()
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
            bpm: 100,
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
