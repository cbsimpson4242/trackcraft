// SPDX-License-Identifier: GPL-3.0-or-later
//! The lane for what notes do over their life: a curve of pitch, pressure,
//! timbre, gain or pan for every selected note, drawn, dragged and scaled with
//! the pointer or the keyboard.
//!
//! As with the notes themselves, a gesture works on a draft and only its end
//! gives an `Edit`, so a long drag is one step back and leaves nothing behind.
use crate::lang::say;
use super::*;
use crate::session::expression::{read, Lane, Point, LIFE};

#[path = "pitch.rs"]
mod pitch;
pub use pitch::{Grain, Pen};

/// Distance in which the pointer finds a point.
const NEAR: f32 = 7.;
/// Distance between points of a line drawn by hand.
const APART: f32 = 5.;
/// Highest values that the pitch lane can show, in cents.
const SPANS: [i16; 5] = [200, 700, 1200, 2400, 4800];

/// Keys of the lane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// Show the next lane, or hide it after the last one.
    Lane(i8),
    /// Choose the next point, or add it to the chosen ones.
    Pick(i8),
    Join(i8),
    /// Move the chosen points in time and value, by steps or finely.
    Shift(i8),
    Raise(i8),
    ShiftFine(i8),
    RaiseFine(i8),
    /// Add a point in the middle of the way to the next one.
    Add,
    /// Remove the chosen points, or the whole curve.
    Remove,
    Clear,
    /// Make the movement larger or smaller around its rest.
    Scale(i8),
    /// Show a larger or smaller range of pitch.
    Span(i8),
    /// Wider or narrower random ranges for the chosen points, none with 0, and
    /// new dice for them.
    Range(i8),
    Dice,
}
impl Way {
    pub fn held(self) -> bool {
        use Way::*;
        matches!(
            self,
            Shift(_) | Raise(_) | ShiftFine(_) | RaiseFine(_) | Scale(_)
        )
    }
    pub fn views(self) -> bool {
        matches!(self, Self::Lane(_) | Self::Span(_))
    }
}

/// A point by its note and time. Points of a draft go by their new time.
pub(super) type Spot = (usize, u16);
/// The curve of one note while it is being changed.
struct Draft {
    note: usize,
    points: Vec<Point>,
    /// Random ranges by the time of their points.
    wide: Vec<(u16, i16)>,
}
fn wide_before(d: Option<&Draft>) -> bool {
    d.is_some_and(|d| !d.wide.is_empty())
}
enum Hold {
    /// Points carried by the one at the pointer.
    Move {
        at: Spot,
        value: i16,
    },
    /// A line drawn by hand, up to the last place.
    Draw {
        last: (f64, i16),
    },
    /// The random range of the chosen points, by its upper end or its lower
    /// one, from this value on.
    Range {
        up: bool,
        value: i32,
    },
    /// A frame around points, from one corner to the other, added to these.
    Frame {
        from: (f32, f32),
        to: (f32, f32),
        keep: Vec<Spot>,
    },
    /// From a time of a note to a later note, or waves along notes. Both are
    /// drawn on the notes.
    Glide {
        note: usize,
        from: u16,
    },
    Wave {
        from: f64,
        flat: bool,
    },
    /// A key is held.
    Keys,
}
#[derive(Default)]
pub struct Feel {
    pub lane: Option<Lane>,
    /// The points on the notes were touched last, and not those of the lane.
    over: bool,
    span: usize,
    chosen: Vec<Spot>,
    draft: Vec<Draft>,
    hold: Option<Hold>,
    /// Curves before the gesture, which moves are counted from.
    before: Vec<Draft>,
    /// Where the chosen points were then: note, new time and old one.
    origin: Vec<(usize, u16, u16)>,
    /// Steps of a held key so far, as ticks, value and scale.
    stepped: (f64, i32),
    /// Notes of the key that chosen points of pitch go up.
    climbed: i32,
    scaled: f32,
    /// Ticks that a line drawn by hand has gone over so far.
    cover: (f64, f64),
    moved: bool,
}
impl Feel {
    pub fn holding(&self) -> bool {
        self.hold.is_some()
    }
    pub(super) fn drafted(&self, note: usize) -> Option<&[(u16, i16)]> {
        let d = self.draft.iter().find(|d| d.note == note);
        d.map(|d| &d.wide[..])
    }
    /// Corners of the frame that is being drawn, in pixels.
    pub fn frame(&self) -> Option<[(f32, f32); 2]> {
        match &self.hold {
            Some(Hold::Frame { from, to, .. }) if !self.over => Some([*from, *to]),
            _ => None,
        }
    }
    /// The same on the notes.
    pub fn frame_over(&self) -> Option<[(f32, f32); 2]> {
        match &self.hold {
            Some(Hold::Frame { from, to, .. }) if self.over => Some([*from, *to]),
            _ => None,
        }
    }
    pub fn forget(&mut self) {
        self.chosen.clear();
        self.drop();
    }
    fn drop(&mut self) {
        self.draft.clear();
        self.before.clear();
        self.origin.clear();
        self.hold = None;
        self.moved = false;
        self.climbed = 0;
    }
}

impl Roll {
    /// Values at the bottom and the top of the lane.
    pub fn feel_range(&self) -> (i16, i16) {
        match self.feel.lane {
            Some(Lane::Pitch) => {
                let most = SPANS[self.feel.span.min(SPANS.len() - 1)];
                (-most, most)
            }
            Some(Lane::Gain) => (0, 2000),
            Some(lane) => lane.range(),
            None => (0, 1),
        }
    }
    /// The height of a value in the lane.
    pub fn feel_y(&self, area: &Area, value: i16) -> f32 {
        let (low, high) = self.feel_range();
        let share = (value - low) as f32 / (high - low) as f32;
        area.y + area.h - 3. - share.clamp(0., 1.) * (area.h - 6.)
    }
    fn feel_value(&self, area: &Area, y: f32) -> i16 {
        let (low, high) = self.feel_range();
        let share = (area.y + area.h - 3. - y) / (area.h - 6.).max(1.);
        let v = low as f32 + share.clamp(0., 1.) * (high - low) as f32;
        let v = match self.feel.lane {
            // Whole semitones are easy to find, and Shift or Alt leaves them.
            Some(Lane::Pitch) => {
                let first = self.feel_notes().first().copied();
                return first.map_or(0, |i| self.pitch_fit(i, 0, v));
            }
            _ => v,
        };
        self.feel.lane.map_or(0, |l| l.fit(v))
    }
    /// Notes whose curves are shown: the selected ones, or the one at the
    /// note cursor.
    pub fn feel_notes(&self) -> Vec<usize> {
        let picked: Vec<_> = (0..self.notes.len()).filter(|&i| self.picked[i]).collect();
        if picked.is_empty() {
            self.beneath().into_iter().collect()
        } else {
            picked
        }
    }
    /// The curve of a note in the lane as it stands now.
    pub fn feel_curve(&self, note: usize) -> Vec<Point> {
        if let Some(d) = self.feel.draft.iter().find(|d| d.note == note) {
            return d.points.clone();
        }
        self.kept_curve(note, self.feel_lane().unwrap_or(Lane::Pitch))
    }
    /// The pitch of a note over its life, for drawing it on the note.
    pub fn feel_pitch(&self, note: usize) -> Vec<Point> {
        if self.feel_lane() == Some(Lane::Pitch) {
            return self.feel_curve(note);
        }
        let n = self.notes.get(note);
        n.map_or(vec![], |n| n.expression.points(Lane::Pitch))
    }
    pub fn feel_chosen(&self, spot: Spot) -> bool {
        self.feel.chosen.contains(&spot)
    }
    /// The tick of a time in a note's life.
    pub fn feel_tick(&self, note: usize, t: u16) -> f64 {
        let n = &self.notes[note];
        n.tick as f64 + t as f64 / LIFE as f64 * n.len as f64
    }
    fn feel_time(&self, note: usize, tick: f64) -> u16 {
        let n = &self.notes[note];
        let t = (tick - n.tick as f64) / n.len.max(1) as f64;
        (t.clamp(0., 1.) * LIFE as f64).round() as u16
    }
    fn feel_near(&self, area: &Area, grid: Area, x: f32, y: f32) -> Option<Spot> {
        let f = self.frame(grid);
        let mut best: Option<(f32, Spot)> = None;
        for i in self.feel_notes() {
            for p in self.feel_curve(i) {
                let dx = f.x(self.feel_tick(i, p.0)) - x;
                let dy = self.feel_y(area, p.1) - y;
                let d = dx.hypot(dy);
                if d <= NEAR && best.is_none_or(|b| d < b.0) {
                    best = Some((d, (i, p.0)));
                }
            }
        }
        best.map(|b| b.1)
    }
    /// The chosen points, or all points of the shown notes if none are.
    fn feel_targets(&self) -> Vec<Spot> {
        let shown = self.feel_notes();
        let all = shown
            .iter()
            .flat_map(|&i| self.feel_curve(i).into_iter().map(move |p| (i, p.0)));
        let all: Vec<Spot> = all.collect();
        let chosen: Vec<Spot> = all
            .iter()
            .copied()
            .filter(|s| self.feel.chosen.contains(s))
            .collect();
        if chosen.is_empty() {
            all
        } else {
            chosen
        }
    }
    /// Take the curves of some notes into the draft.
    fn feel_take(&mut self, notes: impl IntoIterator<Item = usize>) {
        for i in notes {
            if !self.feel.draft.iter().any(|d| d.note == i) {
                let points = self.feel_curve(i);
                let wide = points.iter().map(|p| (p.0, self.feel_wide(i, p.0)));
                let wide: Vec<_> = wide.filter(|w| w.1 > 0).collect();
                self.feel.before.push(Draft {
                    note: i,
                    points: points.clone(),
                    wide: wide.clone(),
                });
                self.feel.draft.push(Draft {
                    note: i,
                    points,
                    wide,
                });
            }
        }
    }

    /// Whether the part under the pointer belongs to the lane.
    pub(super) fn feel_press(&mut self, area: Area, grid: Area, x: f32, y: f32) {
        self.feel.drop();
        if self.feel.lane.is_none() {
            return;
        }
        if self.feel_lane() != self.feel.lane {
            self.feel.chosen.clear();
        }
        self.feel.over = false;
        if self.feel_notes().is_empty() {
            // The note under the pointer in time comes to hand.
            let tick = self.frame(grid).tick(x);
            let here = |n: &Note| (n.tick as f64..(n.tick + n.len) as f64).contains(&tick);
            let Some(i) = self.notes.iter().position(here) else {
                return;
            };
            self.only(i);
        }
        let near = self.feel_near(&area, grid, x, y);
        let both = self.mods.ctrl && self.mods.alt;
        let cap = self.feel_cap(&area, grid, x, y);
        let cap = cap.filter(|_| !self.mods.add() && !self.mods.alt);
        if let Some(up) = cap.or(near.filter(|_| both).map(|_| true)) {
            if let (None, Some(spot)) = (cap, near) {
                if !self.feel.chosen.contains(&spot) {
                    self.feel.chosen = vec![spot];
                }
            }
            return self.feel_widen(up, self.feel_level(&area, y));
        }
        if let Some(spot) = near {
            return self.feel_grab(spot);
        }
        if self.mods.ctrl {
            let keep = if self.mods.shift {
                self.feel.chosen.clone()
            } else {
                vec![]
            };
            self.feel.hold = Some(Hold::Frame {
                from: (x, y),
                to: (x, y),
                keep,
            });
            return;
        }
        let at = (self.frame(grid).tick(x), self.feel_value(&area, y));
        let notes = self.feel_notes();
        self.feel_take(notes);
        self.feel.chosen.clear();
        self.feel.hold = Some(Hold::Draw { last: at });
        self.feel_draw(at, at, grid);
    }
    /// Take hold of an end of the ranges of the chosen points, at a value.
    fn feel_widen(&mut self, up: bool, value: i32) {
        let notes: Vec<_> = self.feel.chosen.iter().map(|s| s.0).collect();
        self.feel_take(notes);
        self.feel.hold = Some(Hold::Range { up, value });
    }
    /// Take hold of a point, or let go of a chosen one.
    fn feel_grab(&mut self, spot: Spot) {
        let on = self.feel.chosen.contains(&spot);
        if self.mods.add() && on {
            self.feel.chosen.retain(|s| *s != spot);
            return;
        }
        if !on && !self.mods.add() {
            self.feel.chosen.clear();
        }
        if !on {
            self.feel.chosen.push(spot);
        }
        let value = self.feel_curve(spot.0);
        let value = value.iter().find(|p| p.0 == spot.1).map_or(0, |p| p.1);
        let notes: Vec<_> = self.feel.chosen.iter().map(|s| s.0).collect();
        self.feel_take(notes);
        self.feel.hold = Some(Hold::Move { at: spot, value });
    }
    /// Replace what lies between two places with a straight line.
    fn feel_draw(&mut self, from: (f64, i16), to: (f64, i16), grid: Area) {
        let (a, b) = if from.0 <= to.0 {
            (from, to)
        } else {
            (to, from)
        };
        let per = self.span / grid.w.max(1.) as f64;
        let mut chosen = vec![];
        for k in 0..self.feel.draft.len() {
            let i = self.feel.draft[k].note;
            let n = self.notes[i];
            let (first, last) = (n.tick as f64, (n.tick + n.len) as f64);
            // A line may enter or leave a note on its way.
            if b.0 < first - 1e-6 || a.0 > last + 1e-6 {
                continue;
            }
            let value = |tick: f64| {
                let share = if b.0 > a.0 {
                    ((tick - a.0) / (b.0 - a.0)).clamp(0., 1.)
                } else {
                    1.
                };
                (a.1 as f64 + (b.1 - a.1) as f64 * share).round() as i16
            };
            let (l, r) = (a.0.max(first), b.0.min(last));
            let (tl, tr) = (self.feel_time(i, l), self.feel_time(i, r));
            let gap = (APART as f64 * per / n.len as f64 * LIFE as f64).max(1.) as u16;
            let points = &mut self.feel.draft[k].points;
            // Whatever is beside the line stays where it is.
            let mut beside = vec![];
            if from != to && !points.is_empty() {
                let left = tl.checked_sub(gap.saturating_add(1));
                let right = tr.checked_add(gap.saturating_add(1));
                let ends = left.into_iter().chain(right);
                let old = self.feel.before.iter().find(|b| b.note == i);
                let old = old.map_or(&points[..], |b| &b.points);
                beside.extend(ends.map(|t| {
                    let tick = first + t as f64 / LIFE as f64 * n.len as f64;
                    let drawn = self.feel.cover.0 <= tick && tick <= self.feel.cover.1;
                    let from = if drawn || old.is_empty() {
                        &points[..]
                    } else {
                        old
                    };
                    (t, read(from, t).round() as i16)
                }));
            }
            points.retain(|p| {
                let near = p.0.abs_diff(tl) < gap || p.0.abs_diff(tr) < gap;
                !((tl..=tr).contains(&p.0) || near)
            });
            points.push((tl, value(l)));
            if tr > tl {
                points.push((tr, value(r)));
            }
            beside.retain(|b| !points.iter().any(|p| p.0 == b.0));
            points.extend(beside);
            points.sort_by_key(|p| p.0);
            chosen.push((i, tr));
        }
        if from == to {
            self.feel.chosen = chosen;
            self.feel.cover = (a.0, a.0);
        }
        let cover = self.feel.cover;
        self.feel.cover = (cover.0.min(a.0), cover.1.max(b.0));
        self.feel.moved = true;
    }
    pub(super) fn feel_motion(&mut self, area: Area, grid: Area, x: f32, y: f32) {
        let tick = self.frame(grid).tick(x);
        let over = self.feel_over();
        let value = match &self.feel.hold {
            Some(Hold::Move { at, .. }) if over => self.over_value(grid, *at, y),
            _ => self.feel_value(&area, y),
        };
        match self.feel.hold.take() {
            Some(Hold::Draw { last }) => {
                let far = (x - self.frame(grid).x(last.0)).abs() >= APART;
                if far {
                    self.feel.chosen.clear();
                    self.feel_draw(last, (tick, value), grid);
                } else if self.feel.draft.iter().all(|d| d.points.is_empty()) {
                    self.feel_draw((tick, value), (tick, value), grid);
                }
                let last = if far { (tick, value) } else { last };
                self.feel.hold = Some(Hold::Draw { last });
            }
            Some(Hold::Move { at, value: from }) => {
                let start = self.feel_tick(at.0, at.1);
                self.feel_move(tick - start, value as i32 - from as i32);
                self.feel.hold = Some(Hold::Move { at, value: from });
            }
            Some(Hold::Range { up, value }) => {
                let level = match over {
                    true => self.over_level(grid, y),
                    false => self.feel_level(&area, y),
                };
                let by = level - value;
                let by = if up { by } else { -by };
                let most = self.feel_lane().map_or(0, |l| i32::from(l.widest()));
                let chosen = &self.feel.chosen;
                for (d, old) in self.feel.draft.iter_mut().zip(&self.feel.before) {
                    d.wide = old.points.iter().map(|p| {
                        let had = old.wide.iter().find(|w| w.0 == p.0).map_or(0, |w| w.1);
                        let to = (i32::from(had) + by).clamp(0, most) as i16;
                        let on = chosen.contains(&(d.note, p.0));
                        (p.0, if on { to } else { had })
                    }).collect();
                }
                self.feel.moved = true;
                self.feel.hold = Some(Hold::Range { up, value });
            }
            Some(Hold::Frame { from, keep, .. }) => {
                let f = self.frame(grid);
                let (l, r) = (from.0.min(x), from.0.max(x));
                let (t, b) = (from.1.min(y), from.1.max(y));
                let mut chosen = keep.clone();
                for i in self.feel_notes() {
                    for p in self.feel_curve(i) {
                        let at = match over {
                            true => self.pitch_spot(&f, i, p),
                            false => (f.x(self.feel_tick(i, p.0)), self.feel_y(&area, p.1)),
                        };
                        let inside = (l..=r).contains(&at.0) && (t..=b).contains(&at.1);
                        if inside && !chosen.contains(&(i, p.0)) {
                            chosen.push((i, p.0));
                        }
                    }
                }
                self.feel.chosen = chosen;
                let to = (x, y);
                self.feel.hold = Some(Hold::Frame { from, to, keep });
            }
            Some(hold @ (Hold::Glide { .. } | Hold::Wave { .. })) => {
                self.over_motion(&hold, grid, x, y);
                self.feel.hold = Some(hold);
            }
            other => self.feel.hold = other,
        }
    }
    /// Put the chosen points so far from where they were. They keep their
    /// order with the others, and the ends of the note hold them.
    fn feel_move(&mut self, ticks: f64, value: i32) {
        let lane = self.feel_lane().unwrap_or(Lane::Pitch);
        let climbed = self.feel.climbed;
        // Counted from the start of the gesture, whose spots are these.
        let chosen: Vec<Spot> = if self.feel.moved {
            self.feel.origin.iter().map(|o| (o.0, o.2)).collect()
        } else {
            self.feel.chosen.clone()
        };
        let mut news = vec![];
        for (d, old) in self.feel.draft.iter_mut().zip(&self.feel.before) {
            let len = self.notes[d.note].len.max(1) as f64;
            let shift = (ticks / len * LIFE as f64).round() as i32;
            let mine = |t: u16| chosen.contains(&(d.note, t));
            // How far all of them can go without passing another point.
            let (mut least, mut most) = (i32::MIN, i32::MAX);
            for (k, p) in old.points.iter().enumerate().filter(|(_, p)| mine(p.0)) {
                let before = k.checked_sub(1).map(|j| old.points[j]);
                let after = old.points.get(k + 1);
                let low = match before {
                    Some(q) if !mine(q.0) => q.0 as i32 + 1,
                    Some(_) => i32::MIN,
                    None => 0,
                };
                let high = match after {
                    Some(q) if !mine(q.0) => q.0 as i32 - 1,
                    Some(_) => i32::MAX,
                    None => LIFE as i32,
                };
                least = least.max(low.saturating_sub(p.0 as i32));
                most = most.min(high.saturating_sub(p.0 as i32));
            }
            let shift = shift.clamp(least.min(0), most.max(0));
            let along = |w: &(u16, i16)| match mine(w.0) {
                true => ((w.0 as i32 + shift) as u16, w.1),
                false => *w,
            };
            d.wide = old.wide.iter().map(along).collect();
            d.points = old
                .points
                .iter()
                .map(|p| {
                    if !mine(p.0) {
                        return *p;
                    }
                    let to = (p.0 as i32 + shift) as u16;
                    news.push((d.note, to, p.0));
                    let n = &self.notes[d.note];
                    let tick = n.tick + (to as f64 / LIFE as f64 * n.len as f64) as u32;
                    let key = tools::key_among(&self.tools.keys, tick);
                    let from = match key.filter(|_| climbed != 0) {
                        Some(k) => pitch::stepped(&k, n.key, p.1.into(), climbed),
                        None => p.1 as i32 + climbed * 100,
                    };
                    (to, lane.fit((from + value) as f32))
                })
                .collect();
        }
        self.feel.chosen = news.iter().map(|n| (n.0, n.1)).collect();
        self.feel.origin = news;
        self.feel.moved = true;
    }
    /// End the gesture. Returns a change only if a curve differs.
    pub(super) fn feel_release(&mut self) -> Option<Edit> {
        let hold = self.feel.hold.take()?;
        let lane = self.feel_lane()?;
        if matches!(hold, Hold::Frame { .. }) || !self.feel.moved {
            self.feel.drop();
            return None;
        }
        let mut notes = self.notes.clone();
        for d in &self.feel.draft {
            let old = self.notes[d.note].expression.points(lane);
            let before = self.feel.before.iter().find(|b| b.note == d.note);
            let wide = before.is_some_and(|b| b.wide != d.wide);
            if old == d.points && !wide {
                continue;
            }
            let points = match hold {
                // By hand there are more points than anybody needs.
                Hold::Draw { .. } if d.points.len() > 3 => {
                    crate::session::expression::thin(&d.points, 6., usize::MAX)
                }
                _ => d.points.clone(),
            };
            let wide = |t: u16| d.wide.iter().find(|w| w.0 == t).map_or(0, |w| w.1);
            let ranged = points.iter().map(|p| (*p, wide(p.0))).collect();
            let e = &mut notes[d.note].expression;
            e.draw(lane, points);
            if d.wide.iter().any(|w| w.1 > 0) || wide_before(before) {
                e.curves = e.curves.with_ranges(lane, ranged);
            }
        }
        let changed = notes.iter().zip(&self.notes).filter(|(a, b)| a != b);
        let what = match hold {
            Hold::Glide { .. } => "Glide",
            Hold::Wave { flat: false, .. } => "Vibrato",
            _ => lane.name(),
        };
        let label = match hold {
            Hold::Range { .. } => say("Random range").into(),
            _ => told!("{what} drawn for {plural}", what, plural = plural(changed.count())),
        };
        let kept = |s: &Spot| {
            let points = notes[s.0].expression.curves.points(lane);
            points.is_some_and(|p| p.iter().any(|p| p.0 == s.1))
        };
        self.feel.chosen.retain(kept);
        self.feel.drop();
        (notes != self.notes).then(|| Edit {
            notes,
            picked: self.picked.clone(),
            bars: self.ticks / BAR,
            cursor: self.cursor,
            label,
        })
    }
    /// Drop the running gesture. False if there was none.
    pub(super) fn feel_cancel(&mut self) -> bool {
        let was = self.feel.holding();
        if was {
            self.feel.forget();
        }
        was
    }
    /// The value at a height of the lane, without the grid.
    fn feel_level(&self, area: &Area, y: f32) -> i32 {
        let (low, high) = self.feel_range();
        let share = (area.y + area.h - 3. - y) / (area.h - 6.).max(1.);
        (low as f32 + share * (high - low) as f32).round() as i32
    }
    /// Whether the end of a range of a chosen point is there, and which.
    fn feel_cap(&self, area: &Area, grid: Area, x: f32, y: f32) -> Option<bool> {
        let f = self.frame(grid);
        self.cap_at((x, y), |i, p| (f.x(self.feel_tick(i, p.0)), self.feel_y(area, p.1)))
    }
    /// The same wherever points are drawn, as `place` says.
    fn cap_at(&self, (x, y): (f32, f32), place: impl Fn(usize, Point) -> (f32, f32)) -> Option<bool> {
        let mut best: Option<(f32, bool)> = None;
        for (i, t) in self.feel_picks() {
            let (wide, points) = (self.feel_wide(i, t), self.feel_curve(i));
            let Some(p) = points.iter().find(|p| p.0 == t).filter(|_| wide > 0) else {
                continue;
            };
            let own = (place(i, *p).1 - y).abs();
            for up in [true, false] {
                let to = if up { wide } else { -wide };
                let end = place(i, (t, p.1.saturating_add(to)));
                let (dx, dy) = ((end.0 - x).abs(), (end.1 - y).abs());
                if dx.max(dy) <= NEAR && dy < own && best.is_none_or(|b| dy < b.0) {
                    best = Some((dy, up));
                }
            }
        }
        best.map(|b| b.1)
    }
    /// The chosen points of the shown notes that are still there.
    pub(super) fn feel_picks(&self) -> Vec<Spot> {
        let shown = self.feel_notes();
        let there = |s: &&Spot| {
            shown.contains(&s.0) && self.feel_curve(s.0).iter().any(|p| p.0 == s.1)
        };
        self.feel.chosen.iter().filter(there).copied().collect()
    }
    /// Remove the point under the pointer.
    pub fn feel_erase(&mut self, area: Area, grid: Area, x: f32, y: f32) -> Option<Edit> {
        self.feel.lane?;
        let spot = self.feel_near(&area, grid, x, y)?;
        self.feel.chosen = vec![spot];
        self.feel_remove()
    }
    fn feel_remove(&mut self) -> Option<Edit> {
        let spots = self.feel.chosen.clone();
        self.feel_take(spots.iter().map(|s| s.0));
        for d in &mut self.feel.draft {
            d.points.retain(|p| !spots.contains(&(d.note, p.0)));
        }
        self.feel.chosen.clear();
        self.feel_done()
    }
    fn feel_done(&mut self) -> Option<Edit> {
        self.feel.moved = true;
        self.feel.hold = Some(Hold::Keys);
        self.feel_release()
    }

    /// Why a key of the lane has nothing to do now.
    pub fn feel_refusal(&self, way: Way) -> Option<&'static str> {
        if way.views() {
            return None;
        }
        if self.feel_lane().is_none() {
            return Some("Show the expression lane first");
        }
        let shown = self.feel_notes();
        if shown.is_empty() {
            return Some("Select notes first");
        }
        let points = || shown.iter().any(|&i| !self.feel_curve(i).is_empty());
        match way {
            Way::Add | Way::Clear => None,
            Way::Range(_) => self.feel_range_refusal(false),
            Way::Dice => self.feel_range_refusal(true),
            Way::Remove => {
                let chosen = self.feel.chosen.iter().any(|s| shown.contains(&s.0));
                (!chosen).then_some("Choose a point first")
            }
            _ => (!points()).then_some("Add a point first"),
        }
    }
    pub(super) fn feel_key(&mut self, way: Way) -> Result<Option<Edit>> {
        match way {
            Way::Lane(d) => {
                self.feel.forget();
                self.feel.over = false;
                // Hidden, then every lane in turn.
                let at = self.feel.lane.map_or(0, |l| l as i8 + 1);
                let n = Lane::ALL.len() as i8 + 1;
                let to = (at + d).rem_euclid(n);
                self.feel.lane = (to > 0).then(|| Lane::ALL[to as usize - 1]);
                // The lane takes its room from the notes.
                self.seek = 3;
                return Ok(None);
            }
            Way::Span(d) => {
                self.feel.span =
                    (self.feel.span as i8 + d).clamp(0, SPANS.len() as i8 - 1) as usize;
                return Ok(None);
            }
            _ => {}
        }
        let lane = self
            .feel_lane()
            .context("Show the expression lane first. K goes through its lanes")?;
        let shown = self.feel_notes();
        ensure!(!shown.is_empty(), "Select notes first");
        match way {
            Way::Pick(d) | Way::Join(d) => {
                let mut all: Vec<(u64, Spot)> = shown
                    .iter()
                    .flat_map(|&i| {
                        let at = |t| self.feel_tick(i, t).to_bits();
                        let points = self.feel_curve(i).into_iter();
                        points.map(move |p| (at(p.0), (i, p.0))).collect::<Vec<_>>()
                    })
                    .collect();
                // Positive ticks compare as their bits do.
                all.sort_unstable();
                ensure!(!all.is_empty(), "No points yet. U adds one");
                let last = self.feel.chosen.last();
                let at = last.and_then(|s| all.iter().position(|a| a.1 == *s));
                let next = match at {
                    Some(i) => (i as i64 + d as i64).clamp(0, all.len() as i64 - 1) as usize,
                    None if d < 0 => all.len() - 1,
                    None => 0,
                };
                let spot = all[next].1;
                if matches!(way, Way::Pick(_)) {
                    self.feel.chosen.clear();
                }
                self.feel.chosen.retain(|s| *s != spot);
                self.feel.chosen.push(spot);
                Ok(None)
            }
            Way::Add => {
                let from = self.feel.chosen.last().copied();
                let from = from.filter(|s| shown.contains(&s.0));
                self.feel_take(shown.clone());
                let mut chosen = vec![];
                for d in &mut self.feel.draft {
                    let p = &mut d.points;
                    let first = from.filter(|s| s.0 == d.note).map(|s| s.1);
                    let time = match first.and_then(|t| p.iter().position(|q| q.0 == t)) {
                        // Halfway to the next one, or to the end.
                        Some(k) => {
                            let next = p.get(k + 1).map_or(LIFE, |q| q.0);
                            p[k].0 + (next - p[k].0) / 2
                        }
                        // The cursor's place in the note.
                        None => {
                            let n = &self.notes[d.note];
                            let t = self.cursor.0.saturating_sub(n.tick) as f64;
                            ((t / n.len.max(1) as f64).min(1.) * LIFE as f64) as u16
                        }
                    };
                    if from.is_some() && first.is_none() {
                        continue;
                    }
                    if !p.iter().any(|q| q.0 == time) {
                        let value = self.notes[d.note]
                            .expression
                            .at(lane, time as f64 / LIFE as f64);
                        p.push((time, lane.fit(value)));
                        p.sort_by_key(|q| q.0);
                    }
                    chosen.push((d.note, time));
                }
                self.feel.chosen = chosen;
                Ok(self.feel_done())
            }
            Way::Remove => {
                let chosen = self.feel.chosen.iter().any(|s| shown.contains(&s.0));
                ensure!(chosen, "Choose a point first");
                Ok(self.feel_remove())
            }
            Way::Clear => {
                self.feel_take(shown);
                self.feel.draft.iter_mut().for_each(|d| d.points.clear());
                self.feel.chosen.clear();
                let edit = self.feel_done();
                Ok(edit.map(|e| Edit {
                    label: told!("{lane} cleared", lane = lane.name()),
                    ..e
                }))
            }
            Way::Shift(_) | Way::ShiftFine(_) | Way::Raise(_) | Way::RaiseFine(_) => {
                self.feel_begin()?;
                let (mut time, mut value) = self.feel.stepped;
                let (low, high) = self.feel_range();
                let grain = self.tools.pen.grain;
                let (big, fine) = match lane {
                    Lane::Pitch => (grain.step(), grain.fine()),
                    _ => {
                        let big = ((high as i32 - low as i32) / 20).max(1);
                        (big, (big / 20).max(1))
                    }
                };
                match way {
                    Way::Shift(d) => time += d as f64 * self.grid as f64 / 4.,
                    Way::ShiftFine(d) => time += (d as i32 * FINE) as f64,
                    Way::Raise(d) if lane == Lane::Pitch && grain == Grain::Key => {
                        self.feel.climbed += d as i32
                    }
                    Way::Raise(d) => value += d as i32 * big,
                    Way::RaiseFine(d) => value += d as i32 * fine,
                    _ => {}
                }
                self.feel.stepped = (time, value);
                self.feel_move(time, value);
                Ok(None)
            }
            Way::Scale(d) => {
                self.feel_begin()?;
                self.feel.scaled *= if d > 0 { 1.1 } else { 1. / 1.1 };
                let by = self.feel.scaled;
                let targets = self.feel_origin_or_all();
                let rest = lane.rest() as f32;
                for (d, old) in self.feel.draft.iter_mut().zip(&self.feel.before) {
                    for (p, q) in d.points.iter_mut().zip(&old.points) {
                        if targets.contains(&(d.note, q.0)) {
                            p.1 = lane.fit(rest + (q.1 as f32 - rest) * by);
                        }
                    }
                }
                self.feel.moved = true;
                Ok(None)
            }
            Way::Range(_) | Way::Dice => self.feel_range_key(way),
            Way::Lane(_) | Way::Span(_) => Ok(None),
        }
    }
    fn feel_origin_or_all(&self) -> Vec<Spot> {
        let before = self.feel.before.iter();
        let all = before.flat_map(|d| d.points.iter().map(move |p| (d.note, p.0)));
        let all: Vec<Spot> = all.collect();
        let chosen: Vec<Spot> = all
            .iter()
            .copied()
            .filter(|s| self.feel.chosen.contains(s))
            .collect();
        if chosen.is_empty() {
            all
        } else {
            chosen
        }
    }
    /// The first step of a held key takes the curves to hand.
    fn feel_begin(&mut self) -> Result<()> {
        if self.feel.holding() {
            return Ok(());
        }
        self.feel.drop();
        let targets = self.feel_targets();
        ensure!(!targets.is_empty(), "No points yet. U adds one");
        self.feel.chosen = targets.clone();
        self.feel_take(targets.iter().map(|s| s.0));
        self.feel.stepped = (0., 0);
        self.feel.scaled = 1.;
        self.feel.hold = Some(Hold::Keys);
        Ok(())
    }
    /// What the lane has to say about the chosen points.
    pub fn feel_says(&self) -> Option<String> {
        let lane = self.feel_lane()?;
        let spot = self.feel.chosen.last();
        let Some(&(i, t)) = spot.filter(|s| s.0 < self.notes.len()) else {
            let n = self.feel_notes().len();
            return Some(told!("{lane}   •   {plural}", lane = lane.name(), plural = plural(n)));
        };
        let points = self.feel_curve(i);
        let p = points.iter().find(|p| p.0 == t)?;
        let share = t as f32 / LIFE as f32 * 100.;
        let wide = match self.feel_wide(i, t) {
            0 => String::new(),
            s => told!(" {what}", what = super::super::dice::show_note(lane, s)),
        };
        Some(told!(
            "{lane} {show}{wide} at {share:.0}%   •   {chosen} chosen",
            lane = lane.name(),
            show = lane.show(p.1),
            wide,
            share,
            chosen = self.feel.chosen.len()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::sequence::Expression;

    const GRID: Area = Area {
        x: 100.,
        y: 0.,
        w: 960.,
        h: 200.,
    };
    /// The lane below the notes, 106 pixels high, so one is for the value.
    const LANE: Area = Area {
        x: 100.,
        y: 300.,
        w: 960.,
        h: 106.,
    };
    /// Two notes, of which the first is selected. One bar fills the view.
    fn roll(lane: Lane) -> Roll {
        let note = |tick, key, len| Note {
            tick,
            key,
            len,
            velocity: 100,
            expression: Expression::default(),
            ops: Default::default(),
        };
        let mut r = Roll::default();
        r.load((1, 0), vec![note(0, 60, 960), note(960, 64, 480)], BAR);
        r.start = 0.;
        r.span = BAR as f64;
        r.picked[0] = true;
        r.feel.lane = Some(lane);
        r.snap = false;
        r
    }
    fn x(tick: f64) -> f32 {
        100. + (tick / BAR as f64 * 960.) as f32
    }
    fn y(r: &Roll, value: i16) -> f32 {
        r.feel_y(&LANE, value)
    }
    /// Drag through these places and take the result.
    fn drag(r: &mut Roll, way: &[(f64, i16)]) -> Option<Edit> {
        let at = |r: &Roll, p: (f64, i16)| (x(p.0), y(r, p.1));
        let first = at(r, way[0]);
        r.press(Part::Feel, LANE, GRID, first.0, first.1);
        for p in &way[1..] {
            let to = at(r, *p);
            r.motion(LANE, GRID, to.0, to.1);
        }
        r.release()
    }
    fn commit(r: &mut Roll, e: Option<Edit>) -> bool {
        let done = e.is_some();
        if let Some(e) = e {
            assert!(e.label.contains("drawn") || e.label.contains("cleared"));
            r.accept((2, 0), e);
        }
        done
    }
    fn points(r: &Roll, i: usize) -> Vec<(u16, i16)> {
        let lane = r.feel.lane.unwrap();
        r.notes[i].expression.points(lane)
    }
    fn at(r: &Roll, i: usize, t: f64) -> f32 {
        r.notes[i].expression.at(r.feel.lane.unwrap(), t)
    }
    fn key(r: &mut Roll, way: Way) -> bool {
        let e = r.key(Key::Feel(way), GRID).unwrap();
        let e = e.or_else(|| r.release());
        commit(r, e)
    }

    #[test]
    fn a_line_drawn_by_hand_becomes_a_thin_curve_of_the_selected_note() {
        let mut r = roll(Lane::Pressure);
        let way: Vec<_> = (0..=48).map(|i| (i as f64 * 20., i as i16 * 20)).collect();
        let e = drag(&mut r, &way);
        assert!(commit(&mut r, e));
        assert!(points(&r, 0).len() <= 4, "{:?}", points(&r, 0));
        assert!((at(&r, 0, 0.5) - 480.).abs() < 12.);
        assert!(points(&r, 1).is_empty(), "only the selected one");
        // Drawing over a part leaves the rest as it was.
        let e = drag(&mut r, &[(480., 1000), (600., 1000), (720., 1000)]);
        assert!(commit(&mut r, e));
        assert!((at(&r, 0, 0.25) - 240.).abs() < 25.);
        assert!((at(&r, 0, 0.62) - 1000.).abs() < 12.);
        assert!((at(&r, 0, 0.99) - 955.).abs() < 25.);
        // A line that runs on past the end belongs to the note until there.
        let e = drag(&mut r, &[(900., 0), (1_300., 0)]);
        assert!(commit(&mut r, e));
        assert!(at(&r, 0, 1.) < 12.);
        // A click adds one point, and a curve that is the same is no edit.
        let before = points(&r, 0).len();
        let e = drag(&mut r, &[(300., 700)]);
        assert!(commit(&mut r, e));
        assert_eq!(points(&r, 0).len(), before + 1);
        r.press(Part::Feel, LANE, GRID, x(300.), y(&r, 700));
        assert!(r.release().is_none());
    }

    #[test]
    fn points_are_dragged_between_their_neighbours() {
        let mut r = roll(Lane::Timbre);
        let old = vec![(0, 0), (20_000, 500), (40_000, -500), (u16::MAX, 0)];
        r.notes[0].expression.draw(Lane::Timbre, old);
        let tick = |t: u16| t as f64 / LIFE as f64 * 960.;
        // Further than its neighbour allows.
        let e = drag(&mut r, &[(tick(20_000), 500), (tick(50_000), 200)]);
        assert!(commit(&mut r, e));
        assert_eq!(points(&r, 0)[1], (39_999, 200));
        assert_eq!(r.feel.chosen, [(0, 39_999)]);
        // Two together keep their distance, and the end holds them.
        r.feel.chosen = vec![(0, 40_000), (0, 65_535)];
        let e = drag(&mut r, &[(tick(40_000), -500), (tick(60_000), -400)]);
        assert!(commit(&mut r, e));
        let p = points(&r, 0);
        assert_eq!((p[2].0, p[3].0), (40_000, 65_535));
        assert!(
            (p[2].1 + 400).abs() < 25 && (p[3].1 - 100).abs() < 25,
            "{p:?}"
        );
        // Esc puts everything back.
        let before = points(&r, 0);
        r.press(Part::Feel, LANE, GRID, x(tick(40_000)), y(&r, p[2].1));
        r.motion(LANE, GRID, x(tick(45_000)), 310.);
        assert!(r.holding() && r.feel_curve(0) != before);
        assert!(r.cancel());
        assert_eq!(r.feel_curve(0), before);
        assert!(r.release().is_none());
    }

    #[test]
    fn a_frame_chooses_points_and_a_right_click_removes_one() {
        let mut r = roll(Lane::Pan);
        r.picked = vec![true, true];
        for i in 0..2 {
            let old = vec![(0, 0), (30_000, 400), (60_000, -400)];
            r.notes[i].expression.draw(Lane::Pan, old);
        }
        r.mods.ctrl = true;
        assert!(drag(&mut r, &[(300., 900), (1_300., 100)]).is_none());
        assert_eq!(r.feel.chosen, [(0, 30_000), (1, 30_000)]);
        // Shift and Ctrl add to them.
        r.mods.shift = true;
        assert!(drag(&mut r, &[(-20., 200), (20., -200)]).is_none());
        assert_eq!(r.feel.chosen.len(), 3);
        r.mods = Mods::default();
        let tick = 960. + 30_000. / LIFE as f64 * 480.;
        let at = (x(tick), y(&r, 400));
        let e = r.feel_erase(LANE, GRID, at.0, at.1);
        assert!(commit(&mut r, e));
        assert_eq!((points(&r, 0).len(), points(&r, 1).len()), (3, 2));
        assert!(r.feel_erase(LANE, GRID, at.0, at.1).is_none());
    }

    #[test]
    fn the_keyboard_does_what_the_pointer_does() {
        let mut r = roll(Lane::Pitch);
        r.feel.lane = None;
        assert!(r.feel_refusal(Way::Add).is_some());
        assert!(r.key(Key::Feel(Way::Add), GRID).is_err());
        r.key(Key::Feel(Way::Lane(1)), GRID).unwrap();
        assert_eq!(r.feel.lane, Some(Lane::Pitch));
        // At the note cursor, then halfway to the end, twice.
        r.cursor = (240, 60);
        assert!(r.key(Key::Feel(Way::Pick(1)), GRID).is_err());
        assert!(key(&mut r, Way::Add));
        let quarter = LIFE / 4;
        assert_eq!(points(&r, 0), [(quarter, 0)]);
        assert!(key(&mut r, Way::Raise(1)));
        assert_eq!(points(&r, 0), [(quarter, 100)]);
        assert!(key(&mut r, Way::Add));
        assert_eq!(points(&r, 0).len(), 2);
        // Steps of a held key are one gesture.
        for _ in 0..3 {
            r.key(Key::Feel(Way::Raise(1)), GRID).unwrap();
        }
        r.key(Key::Feel(Way::RaiseFine(-1)), GRID).unwrap();
        let e = r.release();
        assert!(commit(&mut r, e));
        assert_eq!(points(&r, 0)[1].1, 100 + 300 - 5);
        r.key(Key::Feel(Way::Shift(1)), GRID).unwrap();
        r.key(Key::Feel(Way::ShiftFine(1)), GRID).unwrap();
        let before = points(&r, 0)[1].0;
        let e = r.release();
        assert!(commit(&mut r, e));
        let by = (r.grid as f64 / 4. + 5.) / 960. * LIFE as f64;
        assert!((points(&r, 0)[1].0 as f64 - before as f64 - by).abs() < 2.);
        // Back to the first one, and both.
        key(&mut r, Way::Pick(-1));
        assert_eq!(r.feel.chosen, [(0, quarter)]);
        key(&mut r, Way::Join(1));
        assert_eq!(r.feel.chosen.len(), 2);
        assert!(r.feel_says().unwrap().contains("2 chosen"));
        // Scaling is around the rest of the lane.
        assert!(key(&mut r, Way::Scale(1)));
        assert_eq!(points(&r, 0)[0].1, 110);
        assert!(key(&mut r, Way::Scale(-1)));
        assert_eq!(points(&r, 0)[0].1, 100);
        key(&mut r, Way::Pick(-1));
        assert!(key(&mut r, Way::Remove));
        assert_eq!(points(&r, 0).len(), 1);
        assert!(key(&mut r, Way::Clear));
        assert!(points(&r, 0).is_empty());
        assert_eq!(r.notes[0].expression, Expression::default());
        // Through all lanes, and out of sight.
        for _ in 0..4 {
            r.key(Key::Feel(Way::Lane(1)), GRID).unwrap();
        }
        assert_eq!(r.feel.lane, Some(Lane::Pan));
        r.key(Key::Feel(Way::Lane(1)), GRID).unwrap();
        assert_eq!(r.feel.lane, None);
    }

    #[test]
    fn older_end_points_are_shown_and_become_a_curve_when_they_are_changed() {
        let mut r = roll(Lane::Pitch);
        r.notes[0].expression.slide = 700;
        r.notes[0].expression.cents = 50;
        r.notes[0].expression.pressure = -50;
        assert_eq!(r.feel_curve(0), [(0, 50), (LIFE, 750)]);
        r.feel.span = 2;
        let e = drag(&mut r, &[(960., 750), (960., 1200)]);
        assert!(commit(&mut r, e));
        let x = r.notes[0].expression;
        assert_eq!((x.slide, x.cents, x.pressure), (0, 0, -50));
        let p = points(&r, 0);
        assert!(p[0] == (0, 50) && (p[1].1 - 1200).abs() < 40, "{p:?}");
        // The end level stays what it is when pressure is drawn.
        r.feel.lane = Some(Lane::Pressure);
        let e = drag(&mut r, &[(0., 0), (960., 1000)]);
        assert!(commit(&mut r, e));
        let x = r.notes[0].expression;
        assert_eq!(x.points(Lane::Gain), [(0, 1000), (LIFE, 500)]);
        assert_eq!(x.pressure, 0);
        // Whole semitones while snapping, unless Shift is held.
        r.feel.lane = Some(Lane::Pitch);
        r.snap = true;
        assert_eq!(r.feel_value(&LANE, y(&r, 330)), 300);
        r.mods.shift = true;
        assert!((r.feel_value(&LANE, y(&r, 330)) - 330).abs() < 13);
    }
}
