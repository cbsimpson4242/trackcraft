// SPDX-License-Identifier: GPL-3.0-or-later
//! Values of the selected notes as plain numbers, and notes shown with other
//! ones. While somebody turns a control of the inspector the roll shows a cast:
//! copies with the new values, over notes that stay as they are.
use super::{Edit, Note, Roll};
use crate::audio::exact::Exact;
use crate::{
    session::{
        expression::{Lane, Point, LIFE},
        spread::Range,
    },
    studio::inspector::spread::Value,
};
use std::{
    collections::HashSet,
    hash::{DefaultHasher, Hash, Hasher},
};

/// Decibels at which a note counts as silent, and the loudest one.
pub const QUIET: f64 = -60.;
/// Four times the level, as `Lane::Gain` has it.
const LOUDEST: f64 = 12.041_199_826_559_248;

/// Notes as they would be, and what their curves in one lane would become.
/// Curves live as long as the program once a note has them, so they are worked
/// out for the picture alone until the edit is made.
pub struct Cast {
    notes: Vec<Note>,
    curved: Option<(Lane, Vec<Option<f64>>)>,
}

fn lane_of(v: Value) -> Option<Lane> {
    Some(match v {
        Value::Gain => Lane::Gain,
        Value::Pan => Lane::Pan,
        Value::Timbre => Lane::Timbre,
        Value::Pressure => Lane::Pressure,
        _ => return None,
    })
}
/// The value that stands for a whole lane: the loudest or strongest point of
/// gain and pressure, and where pan and timbre begin.
fn level(n: &Note, lane: Lane) -> f64 {
    let e = &n.expression;
    let peak = || match e.curves.points(lane) {
        Some(p) => p.iter().map(|p| p.1).max().unwrap_or(0),
        None => e.ends(lane).0.max(e.ends(lane).1),
    };
    match lane {
        Lane::Gain => match peak() {
            ..=0 => QUIET,
            p => (20. * (f64::from(p) / 1000.).xlog10()).max(QUIET),
        },
        Lane::Pressure => f64::from(peak()) / 10.,
        _ => {
            let first = e.curves.points(lane).and_then(|p| p.first());
            f64::from(first.map_or(e.ends(lane).0, |p| p.1)) / 10.
        }
    }
}
/// The points of a lane once its value is another one. Gain and pressure keep
/// their shape, pan and timbre move as a whole.
fn moved(n: &Note, lane: Lane, to: f64) -> Vec<Point> {
    let mut points = n.expression.points(lane);
    let raw = match lane {
        Lane::Gain if to <= QUIET => 0.,
        Lane::Gain => 1000. * 10f64.xpowf(to / 20.),
        _ => to * 10.,
    };
    if points.is_empty() {
        points = vec![(0, lane.rest())];
    }
    if matches!(lane, Lane::Gain | Lane::Pressure) {
        let peak = points.iter().map(|p| p.1).max().unwrap_or(0);
        if peak <= 0 {
            return match lane {
                Lane::Pressure => vec![(0, 0), (LIFE, lane.fit(raw as f32))],
                _ => vec![(0, lane.fit(raw as f32))],
            };
        }
        let by = raw / f64::from(peak);
        for p in &mut points {
            p.1 = lane.fit((f64::from(p.1) * by) as f32);
        }
    } else {
        let by = raw - f64::from(points[0].1);
        for p in &mut points {
            p.1 = lane.fit((f64::from(p.1) + by) as f32);
        }
    }
    points
}

impl Roll {
    fn chosen(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.notes.len()).filter(|&i| self.picked[i])
    }
    /// The grid line that a note belongs to.
    fn line_of(&self, n: &Note) -> i64 {
        self.meters.near(n.tick.into(), self.grid)
    }
    /// Values of the selected notes, in their order.
    pub fn spread_values(&self, v: Value) -> Vec<f64> {
        let one = |i: usize| {
            let n = &self.notes[i];
            match (v, lane_of(v)) {
                (_, Some(lane)) => level(n, lane),
                (Value::Velocity, _) => n.velocity.into(),
                (Value::Release, _) => super::level_of(n, true).into(),
                (Value::Chance, _) => n.ops.chance.into(),
                (Value::Length, _) => n.len.into(),
                (Value::Offset, _) => (i64::from(n.tick) - self.line_of(n)) as f64,
                _ => 0.,
            }
        };
        self.chosen().map(one).collect()
    }
    pub fn spread_range(&self, v: Value) -> Range {
        let whole = |low: f64, high: f64| Range {
            low,
            high,
            whole: true,
        };
        match v {
            Value::Velocity | Value::Release => whole(1., 127.),
            Value::Pan | Value::Timbre => whole(-100., 100.),
            Value::Pressure | Value::Chance => whole(0., 100.),
            Value::Length => whole(1., self.ticks.max(1).into()),
            Value::Offset => {
                let half = f64::from(self.grid / 2);
                whole(-half, half)
            }
            _ => Range {
                low: QUIET,
                high: LOUDEST,
                whole: false,
            },
        }
    }
    /// Changes whenever the values may be others.
    pub fn spread_print(&self) -> u64 {
        let mut h = DefaultHasher::new();
        (self.source, self.notes.len(), self.ticks, self.grid).hash(&mut h);
        self.picked.hash(&mut h);
        h.finish()
    }
    /// All notes, with new values for the selected ones. Curves are left to
    /// whoever asks, by the position of the note.
    fn recast(
        &self,
        v: Value,
        new: &[f64],
        mut curve: impl FnMut(&mut Note, usize, Lane, f64),
    ) -> Vec<Note> {
        let mut notes = self.notes.clone();
        // Starts that are taken, by key. Nothing falls together with another.
        let mut taken: HashSet<(u32, u8)> = HashSet::new();
        if v == Value::Offset {
            let others = self.notes.iter().zip(&self.picked).filter(|n| !n.1);
            taken.extend(others.map(|(n, _)| (n.tick, n.key)));
        }
        for (i, &to) in self.chosen().zip(new) {
            let n = &mut notes[i];
            if let Some(lane) = lane_of(v) {
                if level(n, lane) == to {
                    continue;
                }
                let plain = n.expression.curves.line(lane).is_none();
                let small = to.round() as i8;
                match lane {
                    Lane::Pan if plain => n.expression.pan = small,
                    Lane::Timbre if plain => n.expression.timbre = small,
                    Lane::Pressure if plain => n.expression.touch = small,
                    _ => curve(n, i, lane, to),
                }
                continue;
            }
            match v {
                Value::Velocity => n.velocity = to as u8,
                Value::Release if to as u8 != super::level_of(n, true) => {
                    n.expression.lift = Some(to as u8);
                }
                Value::Chance => n.ops.chance = to as u8,
                Value::Length => {
                    let room = self.ticks.saturating_sub(n.tick).max(1);
                    n.len = (to as u32).clamp(1, room.max(n.len));
                }
                Value::Offset => {
                    let last = i64::from(self.ticks.saturating_sub(n.len)).max(n.tick.into());
                    let tick = (self.line_of(n) + to as i64).clamp(0, last) as u32;
                    if taken.contains(&(tick, n.key)) && !taken.contains(&(n.tick, n.key)) {
                        taken.insert((n.tick, n.key));
                        continue;
                    }
                    n.tick = tick;
                    taken.insert((tick, n.key));
                }
                _ => {}
            }
        }
        notes
    }
    /// Show the selected notes with these values.
    pub fn spread_show(&mut self, v: Value, new: &[f64]) {
        let mut lines = lane_of(v).map(|l| (l, vec![None; self.notes.len()]));
        let notes = self.recast(v, new, |_, i, _, to| {
            if let Some((_, all)) = &mut lines {
                all[i] = Some(to);
            }
        });
        let curved = lines.filter(|l| l.1.iter().any(Option::is_some));
        self.cast = Some(Cast { notes, curved });
    }
    pub fn spread_drop(&mut self) {
        self.cast = None;
    }
    /// The notes of the cast, and the curve it gives to one of them.
    pub(super) fn cast_note(&self, i: usize) -> Option<Note> {
        self.cast.as_ref()?.notes.get(i).copied()
    }
    pub(super) fn cast_curve(&self, i: usize, lane: Lane) -> Option<Vec<Point>> {
        let c = self.cast.as_ref()?;
        match &c.curved {
            Some((l, to)) if *l == lane => {
                let to = (*to.get(i)?)?;
                Some(moved(self.notes.get(i)?, lane, to))
            }
            _ => None,
        }
        .or_else(|| Some(c.notes.get(i)?.expression.points(lane)))
    }
    /// The edit that gives the selected notes these values, if any differs.
    pub fn spread_edit(&self, v: Value, new: &[f64], label: &str) -> Option<Edit> {
        let notes = self.recast(v, new, |n, _, lane, to| {
            let points = moved(n, lane, to);
            n.expression.draw(lane, points);
        });
        if notes == self.notes {
            return None;
        }
        let all = notes.into_iter().zip(self.picked.iter().copied());
        Some(self.edit(all.collect(), label))
    }
}
