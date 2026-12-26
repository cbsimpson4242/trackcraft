// SPDX-License-Identifier: GPL-3.0-or-later
//! What effects do to the pitch and place of a note while it sounds.
//!
//! It travels with the note from device to device as a few plain numbers, so
//! live keys need no memory for it. Only at the end of a chain does it become
//! part of the note's expression, as curves that every instrument, plug-in and
//! file takes from there.
use super::*;
use crate::session::expression::{Lane, Point, LIFE};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Shade {
    /// Retuned by so many cents.
    pub cents: i16,
    /// Thousandths to the left or right.
    pub pan: i16,
    /// Begins so many cents away from its pitch, stays there for a while and
    /// then takes `time` to arrive.
    pub from: i16,
    pub wait: u32,
    pub time: u32,
    /// Above zero it leaves late, below zero early.
    pub curve: i8,
}
impl Shade {
    pub fn plain(&self) -> bool {
        *self == Self::default()
    }
    /// How far through its bend a note is, from 0 to 1.
    fn way(&self, since: f64) -> f64 {
        let x = (since - self.wait as f64) / self.time.max(1) as f64;
        x.clamp(0., 1.).powf(2f64.powf(self.curve as f64 / 50.))
    }
    /// Cents away from the key so long after the attack.
    pub fn at(&self, since: f64) -> f32 {
        let bend = self.from as f64 * (1. - self.way(since));
        (self.cents as f64 + bend) as f32
    }
    /// Where a lane is that something else moves to `value`, so long after the
    /// attack.
    pub fn join(&self, (lane, value): (Lane, i16), since: Time) -> i16 {
        match lane {
            Lane::Pitch => lane.fit(value as f32 + self.at(since as f64)),
            Lane::Pan => lane.fit(value as f32 + self.pan as f32),
            _ => value,
        }
    }
    /// Whether it still moves then.
    pub fn moves(&self, since: f64) -> bool {
        self.from != 0 && since <= self.wait as f64 + self.time as f64
    }
}

/// Points of a bend that is not straight.
const FINE: usize = 32;
impl Event {
    /// The expression with everything effects have added, and the time its
    /// curves take.
    pub(super) fn shaded(&self) -> (Expression, u32) {
        let s = &self.shade;
        let mut x = self.expression;
        if s.plain() {
            return (x, self.glide);
        }
        if s.pan != 0 {
            let old = match x.points(Lane::Pan) {
                p if p.is_empty() => vec![(0, 0)],
                p => p,
            };
            let moved = |p: Point| (p.0, p.1.saturating_add(s.pan));
            x.draw(Lane::Pan, old.into_iter().map(moved).collect());
        }
        if s.from == 0 {
            if s.cents != 0 {
                let old = match x.points(Lane::Pitch) {
                    p if p.is_empty() => vec![(0, 0)],
                    p => p,
                };
                let moved = |p: Point| (p.0, p.1.saturating_add(s.cents));
                x.draw(Lane::Pitch, old.into_iter().map(moved).collect());
            }
            return (x, self.glide);
        }
        // Nothing else needs the length of the note, so the curves may last
        // as long as the bend alone.
        let still = |l: Lane| x.points(l).windows(2).all(|w| w[0].1 == w[1].1);
        let own = Lane::ALL.into_iter().all(still);
        let bend = (s.wait as u64 + s.time as u64).clamp(1, u32::MAX as u64) as u32;
        let life = if own { bend } else { self.glide.max(1) };
        let place = |t: f64| {
            (t / life as f64 * LIFE as f64)
                .round()
                .clamp(0., LIFE as f64) as u16
        };
        let mut times: Vec<u16> = x.points(Lane::Pitch).iter().map(|p| p.0).collect();
        times.extend([0, place(s.wait as f64), LIFE]);
        let steps = if s.curve == 0 && own { 1 } else { FINE };
        times.extend(
            (1..=steps).map(|i| place(s.wait as f64 + s.time as f64 * i as f64 / steps as f64)),
        );
        times.sort_unstable();
        times.dedup();
        let old = x;
        let points = times.into_iter().map(|t| {
            let share = t as f64 / LIFE as f64;
            let cents = old.at(Lane::Pitch, share) + s.at(share * life as f64);
            (t, Lane::Pitch.fit(cents))
        });
        let points = points.collect();
        x.draw(Lane::Pitch, points);
        (x, life)
    }
}
