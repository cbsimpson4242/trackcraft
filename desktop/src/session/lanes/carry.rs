// SPDX-License-Identifier: GPL-3.0-or-later
//! Automation that goes along with clips. Nothing here knows what a clip is:
//! `carry_curves` is told which stretches of time went where, and moves what
//! the curves of those tracks do there.
use super::*;
use crate::audio::automation::{Point, Shape};

/// A stretch of a track's time that went, or was copied, somewhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Went {
    pub track: usize,
    pub from: u64,
    pub to: u64,
    /// The track and frame where it begins now. None if it is gone.
    pub now: Option<(usize, u64)>,
    /// It is still where it was as well.
    pub copy: bool,
}
/// Curves over a stretch, for a track that may be in another project.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bundle {
    pub len: u64,
    pub curves: Vec<(Param, Vec<Point>)>,
}

fn moves(points: &[Point]) -> bool {
    points.iter().any(|p| p.value != points[0].value)
}
/// A curve that has nothing of its own between two frames any more: it stays
/// where it was before them.
pub fn rest(points: &[Point], (from, to): (u64, u64)) -> Vec<Point> {
    let before = from.saturating_sub(1);
    let v = auto::value(points, if from > 0 { before } else { to }).unwrap_or(0.);
    let inner = vec![
        Point::new(from, v, Shape::Hold),
        Point::new(to, v, Shape::Linear),
    ];
    let mut out = draw::lay(points, (from, to), inner);
    // Two points that say the same need only one to say it.
    let mut i = 1;
    while i + 1 < out.len() {
        let (a, b, c) = (out[i - 1], out[i], out[i + 1]);
        let ours = (from.saturating_sub(1)..=to + 1).contains(&b.at);
        let held = a.shape == Shape::Hold && b.shape == Shape::Hold;
        if ours && a.value == b.value && (held || b.value == c.value) {
            out.remove(i);
        } else {
            i += 1;
        }
    }
    out
}

impl Session {
    /// Every curve of a track over a stretch of its time.
    pub fn bundle(&self, track: usize, (from, to): (u64, u64)) -> Bundle {
        // Its last frame, as the one after belongs to what follows.
        let to = to.max(from + 1) - 1;
        let owner = Owner::Track(track);
        let all = self.drawn(owner).into_iter();
        let curves = all.filter_map(|p| {
            let points = auto::points(self, owner, &p)?;
            // One value all the way is the same everywhere.
            moves(&points).then(|| (p, stretch::lift(&points, (from, to))))
        });
        Bundle {
            len: to - from,
            curves: curves.collect(),
        }
    }
    /// Lay curves over those of a track from a frame on. Returns how many
    /// belong to settings that the track does not have.
    pub fn unpack(&mut self, track: usize, at: u64, what: &Bundle) -> Result<usize> {
        let owner = Owner::Track(track);
        let mut lost = 0;
        for (param, points) in &what.curves {
            let known = auto::info(self, owner, param).is_some();
            if !known || auto::fixed(self, owner, param).is_some() {
                lost += 1;
                continue;
            }
            let mut old = auto::points(self, owner, param).unwrap_or_default();
            if old.is_empty() {
                // Outside of the stretch it goes on standing where its knob is.
                let own = auto::read(self, owner, param).unwrap_or(0.5);
                old.push(Point::new(at.saturating_sub(1), own, Shape::Linear));
            }
            let all = stretch::put(&old, at, what.len, points);
            auto::store(self, owner, param, all)?;
        }
        Ok(lost)
    }
    /// Take what the curves of tracks do in some stretches of time to other
    /// ones. All of them are read before any is written. A curve for a setting
    /// that the other track does not have stays where it is. Returns how many
    /// of those there were.
    pub fn carry_curves(&mut self, all: &[Went]) -> Result<usize> {
        // Neighbours that go the same way go as one, without a seam.
        let mut whole: Vec<Went> = vec![];
        let mut sorted = all.to_vec();
        sorted.retain(|w| w.from < w.to && w.now != Some((w.track, w.from)));
        sorted.sort_by_key(|w| (w.track, w.from, w.to));
        for w in sorted {
            let goes_on = |a: &Went| {
                let along = match (a.now, w.now) {
                    (Some(x), Some(y)) => x.0 == y.0 && x.1 + (w.from - a.from) == y.1,
                    (None, None) => true,
                    _ => false,
                };
                a.track == w.track && a.copy == w.copy && w.from <= a.to && along
            };
            match whole.last_mut().filter(|a| goes_on(a)) {
                Some(a) => a.to = a.to.max(w.to),
                None => whole.push(w),
            }
        }
        let lifted: Vec<Bundle> = whole
            .iter()
            .map(|w| self.bundle(w.track, (w.from, w.to)))
            .collect();
        let mut left = 0;
        for (w, b) in whole.iter().zip(&lifted).filter(|(w, _)| !w.copy) {
            let owner = Owner::Track(w.track);
            for (param, _) in &b.curves {
                let fits = |(i, _): (usize, u64)| {
                    i == w.track || auto::info(self, Owner::Track(i), param).is_some()
                };
                if !w.now.is_none_or(fits) {
                    continue;
                }
                let old = auto::points(self, owner, param).unwrap_or_default();
                auto::store(self, owner, param, rest(&old, (w.from, w.to - 1)))?;
            }
        }
        for (w, b) in whole.iter().zip(&lifted) {
            if let Some((track, at)) = w.now {
                left += self.unpack(track, at, b)?;
            }
        }
        Ok(left)
    }
    fn stretches(&self, clips: &[(usize, usize)]) -> Vec<(usize, u64, u64)> {
        let find = |&(i, j): &(usize, usize)| {
            let c = self.tracks.get(i)?.lane.clips.get(j)?;
            (!c.is_blank()).then(|| (i, c.start, c.end()))
        };
        clips.iter().filter_map(find).collect()
    }
    /// As `move_clips`, with the curves above them if they go along here.
    pub fn move_clips_along(
        &mut self,
        clips: &[(usize, usize)],
        dt: i64,
        to: impl Fn(usize) -> Option<usize>,
        copy: bool,
    ) -> Result<Vec<(usize, usize)>> {
        self.along(clips, &to, copy, |s| s.move_clips(clips, dt, &to, copy))
    }
    /// As `copy_clips`, in the same way.
    pub fn copy_clips_along(
        &mut self,
        clips: &[(usize, usize)],
        dt: i64,
        to: impl Fn(usize) -> Option<usize>,
        linked: bool,
    ) -> Result<Vec<(usize, usize)>> {
        self.along(clips, &to, true, |s| s.copy_clips(clips, dt, &to, linked))
    }
    fn along(
        &mut self,
        clips: &[(usize, usize)],
        to: &dyn Fn(usize) -> Option<usize>,
        copy: bool,
        edit: impl FnOnce(&mut Self) -> Result<Vec<(usize, usize)>>,
    ) -> Result<Vec<(usize, usize)>> {
        if !self.strands.follow {
            return edit(self);
        }
        let mut sorted = clips.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        let mut went = vec![];
        for &(i, j) in &sorted {
            let Some(&(_, from, end)) = self.stretches(&[(i, j)]).first() else {
                continue;
            };
            // Where one clip goes on its own is where it goes with the others,
            // but for a tempo that changes: that is read from the result.
            went.push(((i, j), from, end, to(i)));
        }
        let before = self.clip_span(&sorted);
        let out = edit(self)?;
        let after = self.clip_span(&out);
        let shift = |from: u64| match (before, after) {
            (Some((a, b)), Some((c, d))) if b > a => {
                // Clips keep their order, and mostly their distances.
                let share = (from - a) as f64 / (b - a) as f64;
                let near = (c as f64 + share * (d - c) as f64).round() as u64;
                let starts = out.iter().map(|&(i, j)| self.tracks[i].lane.clips[j].start);
                starts.min_by_key(|s| s.abs_diff(near)).unwrap_or(near)
            }
            _ => from,
        };
        let all: Vec<Went> = went
            .iter()
            .filter_map(|&((i, _), from, end, to)| {
                Some(Went {
                    track: i,
                    from,
                    to: end,
                    now: Some((to?, shift(from))),
                    copy,
                })
            })
            .collect();
        self.carry_curves(&all)?;
        Ok(out)
    }
    /// As `delete_clips`, in the same way.
    pub fn delete_clips_along(&mut self, clips: &[(usize, usize)]) -> Result<usize> {
        let went: Vec<Went> = self
            .stretches(clips)
            .into_iter()
            .map(|(track, from, to)| Went {
                track,
                from,
                to,
                now: None,
                copy: false,
            })
            .collect();
        let n = self.delete_clips(clips)?;
        if self.strands.follow {
            self.carry_curves(&went)?;
        }
        Ok(n)
    }
    /// As `split_clips`. A curve gets a point where its clip is cut, so that
    /// each half keeps its own part of a bend.
    pub fn split_clips_along(
        &mut self,
        clips: &[(usize, usize)],
        at: u64,
    ) -> Result<(Vec<(usize, usize)>, usize)> {
        let mut tracks: Vec<usize> = self
            .stretches(clips)
            .into_iter()
            .filter(|&(_, from, to)| from < at && at < to)
            .map(|s| s.0)
            .collect();
        tracks.dedup();
        let out = self.split_clips(clips, at)?;
        if self.strands.follow {
            for i in tracks {
                self.cut_curves(i, at)?;
            }
        }
        Ok(out)
    }
    /// A point in every curve of a track where a clip is cut.
    pub fn cut_curves(&mut self, track: usize, at: u64) -> Result<()> {
        let owner = Owner::Track(track);
        for p in self.drawn(owner) {
            let mut points = auto::points(self, owner, &p).unwrap_or_default();
            if moves(&points) {
                auto::cut(&mut points, at);
                auto::store(self, owner, &p, points)?;
            }
        }
        Ok(())
    }
}
