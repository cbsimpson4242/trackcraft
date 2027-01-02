// SPDX-License-Identifier: GPL-3.0-or-later
//! The frame around selected points, with handles that change all of them at
//! once, over every lane that they are in. The one at the top or the bottom
//! gathers or spreads values and leaves the other end where it is, or with Ctrl
//! the middle. One at a corner leans that end. One at a side makes the time
//! between the points longer or shorter. Keys do the same, see `edit`.
use super::{
    edit::{swapped, Edits},
    envelope::land,
    pointer::{Held, How},
    *,
};
use crate::touch::room;

/// Room between points and the frame, and how close the pointer has to be.
const AROUND: f32 = 9.;
const NEAR: f32 = 7.;
/// Handles for fingers are so far apart, and as large.
const CELL: f32 = room::LEAST;

/// A handle of the frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pull {
    Top,
    Bottom,
    /// The start, or the end with true.
    Side(bool),
    /// The same, at the top or the bottom.
    Corner(bool),
}
impl Pull {
    pub fn label(self) -> &'static str {
        match self {
            Self::Top | Self::Bottom => "Scale points",
            Self::Side(_) => "Stretch points",
            Self::Corner(_) => "Tilt points",
        }
    }
    pub fn about(self) -> &'static str {
        match self {
            Self::Top => "Drag scales the points from the bottom, Ctrl+drag around their middle",
            Self::Bottom => "Drag scales the points from the top, Ctrl+drag around their middle",
            Self::Side(_) => "Drag spreads the points in time or brings them together",
            Self::Corner(_) => "Drag leans this end of the points up or down",
        }
    }
}
/// Where the frame is on the screen, and what it can do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    /// The points here are not all on one height, and not all at one time.
    pub high: bool,
    pub long: bool,
    /// For fingers: so many handles fit below each other. Otherwise zero.
    pub rows: u8,
}
impl Frame {
    /// The same for fingers, between points from `a` to `b` and inside of the
    /// view: handles stand beside the points, and a low lane has them side by
    /// side. None if nothing of it is in view.
    fn roomy(mut self, (a, b): (f32, f32), (l, r): (f32, f32), (top, bottom): (f32, f32)) -> Option<Self> {
        if b + CELL < l || a - CELL > r {
            return None;
        }
        self.rows = ((bottom - top) / CELL).clamp(1., 3.) as u8;
        let down = CELL * f32::from(self.rows - 1);
        if self.rows == 1 {
            (self.top, self.bottom) = ((top + bottom) / 2., (top + bottom) / 2.);
        } else {
            let (first, last) = (top + CELL / 2., bottom - CELL / 2.);
            self.top = self.top.clamp(first, (last - down).max(first));
            self.bottom = self.bottom.clamp(self.top + down, last.max(self.top + down));
        }
        // From the middle of the first one to that of the last.
        let (beside, across) = match (self.rows, self.long) {
            (1, true) => (2. * CELL, if self.high { 5. } else { 3. } * CELL),
            _ => (CELL, 2. * CELL),
        };
        let (first, last) = (l + CELL / 2., r - CELL / 2.);
        let short = ((across - (b - a) - 2. * beside) / 2.).max(0.);
        self.left = (a - beside - short).clamp(first, (last - across).max(first));
        self.right = (b + beside + short).clamp(self.left + across, last.max(self.left + across));
        Some(self)
    }
    /// The handles that there are, with their middles.
    pub fn pulls(&self) -> Vec<(Pull, f32, f32)> {
        let (x, y) = ((self.left + self.right) / 2., (self.top + self.bottom) / 2.);
        let mut out = vec![];
        if self.rows == 1 {
            if self.high {
                out.push((Pull::Top, x - CELL / 2., y));
                out.push((Pull::Bottom, x + CELL / 2., y));
            }
            if self.long {
                for (late, x, on) in [(false, self.left, CELL), (true, self.right, -CELL)] {
                    out.push((Pull::Side(late), x, y));
                    out.push((Pull::Corner(late), x + on, y));
                }
            }
            return out;
        }
        if self.high {
            out.push((Pull::Top, x, self.top));
            out.push((Pull::Bottom, x, self.bottom));
        }
        if self.long {
            for (late, x) in [(false, self.left), (true, self.right)] {
                if self.rows == 2 {
                    out.push((Pull::Side(late), x, self.bottom));
                    out.push((Pull::Corner(late), x, self.top));
                    continue;
                }
                out.push((Pull::Side(late), x, y));
                out.push((Pull::Corner(late), x, self.top));
                out.push((Pull::Corner(late), x, self.bottom));
            }
        }
        out
    }
}

/// First and last time of all selected points.
fn span(all: &[Chosen]) -> (u64, u64) {
    let first = all.iter().map(|c| c.times[0]).min().unwrap_or(0);
    let last = all.iter().filter_map(|c| c.times.last().copied()).max();
    (first, last.unwrap_or(first))
}
fn picked(points: &[Point], times: &[u64]) -> Vec<Point> {
    let mine = |p: &&Point| times.binary_search(&p.at).is_ok();
    points.iter().filter(mine).copied().collect()
}

impl Studio {
    /// The frame in a lane, once two points or more are selected.
    pub fn strand_frame(&self, n: usize) -> Option<Frame> {
        let title = self.strand_title(self.arrange.strands.seen.get(n)?);
        let (_, y, _, h) = self.strand_rect(n)?;
        let (x, up) = (|at| self.strand_x(n, at), |v| self.strand_height_of(n, v));
        self.strand_framed(n, &x, &up, (y + title, y + h))
    }
    /// The same where the lane is drawn just now: the place of a frame and of a
    /// value, and the room for it.
    pub fn strand_framed(
        &self,
        n: usize,
        x: &dyn Fn(u64) -> f32,
        up: &dyn Fn(f32) -> f32,
        (top, bottom): (f32, f32),
    ) -> Option<Frame> {
        let l = &self.arrange.strands;
        let s = l.seen.get(n)?;
        let (owner, param) = (s.place.owner, &s.place.param);
        let several = l.chosen.iter().map(|c| c.times.len()).sum::<usize>() > 1;
        let tempo = |p: &Param| *p == Param::Tempo;
        // With the time tool in hand, a press belongs to the marked time, also
        // while a modifier lends out the pointer.
        let hand = self.tool_of(Editor::Lane) == Some(Hand::Pointer)
            && self.strand_hand_tool() == Tool::Point;
        if !several || s.folded || !hand || self.blocky(&s.place) {
            return None;
        }
        if l.chosen.iter().any(|c| tempo(&c.param)) {
            return None;
        }
        let times = l.times(owner, param);
        let points = self.strand_points(owner, param);
        let mine = picked(&points, times);
        if mine.is_empty() {
            return None;
        }
        let (low, high) = session::lanes::stretch::reach(&mine);
        let (from, to) = span(&l.chosen);
        let frame = Frame {
            left: x(from) - AROUND,
            right: x(to) + AROUND,
            top: (up(high) - AROUND).max(top + 3.),
            bottom: (up(low) + AROUND).min(bottom - 5.),
            high: high - low > 1e-4,
            long: from < to,
            rows: 0,
        };
        if room::on() {
            let view = (x(self.start), x(self.start + self.span));
            return frame.roomy((x(from), x(to)), view, (top, bottom));
        }
        Some(frame)
    }
    /// The handle under the pointer, unless a point is closer. A finger always
    /// has the handle.
    pub(super) fn strand_pull(&self, n: usize, x: f32, y: f32) -> Option<Pull> {
        let far = |px: f32, py: f32| (px - x).hypot(py - y);
        let all = self.strand_frame(n)?.pulls().into_iter();
        let near = |px: f32, py: f32| match room::on() {
            true => (px - x).abs().max((py - y).abs()) <= CELL / 2.,
            false => far(px, py) <= NEAR,
        };
        let all = all.filter(|(_, px, py)| near(*px, *py));
        let all = all.map(|(p, px, py)| (p, far(px, py)));
        let (pull, d) = all.min_by(|a, b| a.1.total_cmp(&b.1))?;
        // In a low lane a handle for fingers may stand over a point. It is what
        // can be seen there, and any other point carries all of them.
        if room::on() {
            return Some(pull);
        }
        let place = &self.arrange.strands.seen[n].place;
        let points = self.strand_points(place.owner, &place.param);
        let point = self.strand_near(n, x, y).and_then(|at| {
            let i = points.binary_search_by_key(&at, |p| p.at).ok()?;
            Some(far(
                self.strand_x(n, at),
                self.strand_height_of(n, points[i].value),
            ))
        });
        point.is_none_or(|p| d <= p).then_some(pull)
    }
    /// What the selected points become while a handle is held.
    pub(super) fn strand_pulled(&mut self, pull: Pull, (frame, dx): (f64, f32), up: f32) -> Edits {
        let Some(h) = &self.arrange.strands.held else {
            return vec![];
        };
        let (was, chosen, place) = (h.was.clone(), h.chosen.clone(), h.at.clone());
        let (from, to) = span(&chosen);
        let mine = |w: &(Owner, Param, Vec<Point>)| place.is(w.0, &w.1);
        let held = was.iter().zip(&chosen).find(|(w, _)| mine(w));
        let Some((low, high)) = held.map(|(w, c)| {
            let all = picked(&w.2, &c.times);
            session::lanes::stretch::reach(&all)
        }) else {
            return vec![];
        };
        let ctrl = self.midi.roll.mods.ctrl;
        // Every lane is scaled by as much as the one that is held.
        let far = (high - low).max(1e-6) * if ctrl { 0.5 } else { 1. };
        let edit = match pull {
            Pull::Top | Pull::Bottom => {
                let up = if pull == Pull::Top { up } else { -up };
                let anchor = match pull {
                    _ if ctrl => Anchor::Middle,
                    Pull::Top => Anchor::Bottom,
                    _ => Anchor::Top,
                };
                Some(Edit::Scale(anchor, ((far + up) / far).max(0.)))
            }
            Pull::Corner(late) => Some(Edit::Tilt {
                by: up,
                from_end: !late,
            }),
            Pull::Side(_) => None,
        };
        let mut now = vec![];
        let mut out: Edits = vec![];
        let mut told = String::new();
        if let Some(Edit::Scale(_, by)) = edit {
            told = told!("Values at {by:.0}%", by = by * 100.);
        }
        // A handle stands beside its point, so the pointer may be before the start
        // of the project by the time the point is there.
        let wide = self
            .arrange
            .strands
            .seen
            .iter()
            .position(|s| s.place == place);
        let wide = wide.and_then(|n| self.strand_rect(n)).map_or(1., |r| r.2);
        let by = self.span as f64 * f64::from(dx / wide.max(1.));
        // The end that is held goes to a line of the grid, and does not get
        // past the other one.
        let (still, edge) = match pull {
            Pull::Side(false) => (to, from),
            _ => (from, to),
        };
        let line = self.strand_line((edge as f64 + by).max(0.));
        let line = match pull {
            Pull::Side(false) => line.min(still.saturating_sub(1)),
            _ => line.max(still + 1),
        };
        let pace = (line as f64 - still as f64) / (edge as f64 - still as f64);
        if edit.is_none() {
            told = told!("Times at {pace:.0}%", pace = pace * 100.);
        }
        for (w, c) in was.iter().zip(&chosen) {
            let scale = self.strand_scale(w.0, &w.1);
            let (all, times) = match edit {
                Some(edit) => {
                    let new = picked(&w.2, &c.times);
                    let new = edit.apply(&new, (from, to), |v| land(scale, v));
                    let find = |p: &Point| {
                        let i = new.binary_search_by_key(&p.at, |n| n.at);
                        i.map_or(*p, |i| new[i])
                    };
                    (w.2.iter().map(find).collect(), c.times.clone())
                }
                None => swapped(&w.2, &c.times, |p| {
                    let at = still as f64 + (p.at as f64 - still as f64) * pace;
                    Point {
                        at: (at.round().max(0.) as u64).min(MAX_FRAMES),
                        ..*p
                    }
                }),
            };
            now.push(Chosen { times, ..c.clone() });
            out.push((w.0, w.1.clone(), all));
        }
        self.arrange.strands.chosen = now;
        self.arrange.strands.over = None;
        self.status = match told.is_empty() {
            true => said!(
                "{pull}   •   {strand_time}",
                pull = pull.label(),
                strand_time = self.strand_time(self.strand_line(frame))
            ),
            false => told.into(),
        };
        out
    }
    /// The handle that is held or under the pointer, for the drawing.
    pub fn strand_pulls(&self, n: usize) -> Option<Pull> {
        let l = &self.arrange.strands;
        let mine = |h: &&Held| l.seen.get(n).is_some_and(|s| s.place == h.at);
        match l.held.as_ref().filter(mine).map(|h| &h.how) {
            Some(How::Pull(p)) => Some(*p),
            Some(_) => None,
            None => l.pull.filter(|p| p.0 == n).map(|p| p.1),
        }
    }
}
