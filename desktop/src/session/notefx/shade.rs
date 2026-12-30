// SPDX-License-Identifier: GPL-3.0-or-later
//! What effects do to the pitch and place of a note while it sounds.
//!
//! It travels with the note from device to device as a few plain numbers, so
//! live keys need no memory for it. Only at the end of a chain does it become
//! part of the note's expression, as curves that every instrument, plug-in and
//! file takes from there.
use super::*;
use crate::session::expression::{Lane, Point, Sketch, LIFE};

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
    /// Thousandths that the timbre and the pressure are moved by, and
    /// hundredths of a decibel.
    pub timbre: i16,
    pub pressure: i16,
    pub gain: i16,
}
impl Shade {
    pub fn plain(&self) -> bool {
        *self == Self::default()
    }
    /// How far through its bend a note is, from 0 to 1.
    fn way(&self, since: f64) -> f64 {
        let x = (since - self.wait as f64) / self.time.max(1) as f64;
        x.clamp(0., 1.).xpowf(2f64.xpowf(self.curve as f64 / 50.))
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
            Lane::Timbre => lane.fit(value as f32 + self.timbre as f32),
            Lane::Pressure => lane.fit(value as f32 + self.pressure as f32),
            Lane::Gain => lane.fit(value as f32 * self.level()),
        }
    }
    /// Factor for the level of the note.
    fn level(&self) -> f32 {
        match self.gain {
            0 => 1.,
            by => 10f32.xpowf(by as f32 / 2000.),
        }
    }
    /// Whether it still moves then.
    pub fn moves(&self, since: f64) -> bool {
        self.from != 0 && since <= self.wait as f64 + self.time as f64
    }
}

/// Points of a bend that is not straight.
pub(super) const FINE: usize = 32;
/// A lane with all of it moved by so much.
fn shifted(x: &Expression, lane: Lane, by: i16) -> Sketch {
    let (low, high) = lane.range();
    changed(x, lane, |v| v.saturating_add(by).clamp(low, high))
}
fn changed(x: &Expression, lane: Lane, to: impl Fn(i16) -> i16) -> Sketch {
    let mut all = x.sketch(lane);
    if all.points().is_empty() {
        all.push((0, lane.rest()));
    }
    for p in all.points_mut() {
        p.1 = to(p.1);
    }
    all
}
impl Shade {
    /// Draw what it does to timbre, pressure and level.
    #[inline(never)]
    fn touch(&self, x: &mut Expression) {
        let timbre = (self.timbre != 0).then(|| shifted(x, Lane::Timbre, self.timbre));
        let pressure = (self.pressure != 0).then(|| shifted(x, Lane::Pressure, self.pressure));
        // An end level of its own stays what it is beside a new pressure.
        let own = pressure.is_some() && !x.sketch(Lane::Gain).points().is_empty();
        let level = self.level();
        let fit = |v: i16| Lane::Gain.fit(v as f32 * level);
        let gain = (self.gain != 0 || own).then(|| changed(x, Lane::Gain, fit));
        let mut new = [None; 5];
        new[Lane::Timbre as usize] = timbre.as_ref();
        new[Lane::Pressure as usize] = pressure.as_ref();
        new[Lane::Gain as usize] = gain.as_ref();
        x.redraw(new);
    }
}
impl Event {
    /// The expression with everything effects have added, and the time its
    /// curves take. Notes come here while the song plays, so this takes nothing
    /// from the heap.
    pub(super) fn shaded(&self) -> (Expression, u32) {
        let s = &self.shade;
        let mut x = self.expression;
        if s.plain() {
            return (x, self.glide);
        }
        if s.timbre != 0 || s.pressure != 0 || s.gain != 0 {
            s.touch(&mut x);
        }
        let pan = (s.pan != 0).then(|| shifted(&x, Lane::Pan, s.pan));
        let both = |pitch, pan| {
            let mut new = [None; 5];
            (new[Lane::Pitch as usize], new[Lane::Pan as usize]) = (pitch, pan);
            new
        };
        if s.from == 0 {
            let pitch = (s.cents != 0).then(|| shifted(&x, Lane::Pitch, s.cents));
            if pitch.is_some() || pan.is_some() {
                x.redraw(both(pitch.as_ref(), pan.as_ref()));
            }
            return (x, self.glide);
        }
        // Nothing else needs the length of the note, so the curves may last
        // as long as the bend alone.
        let flat = |p: &[Point]| p.windows(2).all(|w| w[0].1 == w[1].1);
        let still = |l: Lane| match &pan {
            Some(p) if l == Lane::Pan => flat(p.points()),
            _ => flat(x.sketch(l).points()),
        };
        let own = Lane::ALL.into_iter().all(still);
        let bend = (s.wait as u64 + s.time as u64).clamp(1, u32::MAX as u64) as u32;
        let life = if own { bend } else { self.glide.max(1) };
        let place = |t: f64| {
            (t / life as f64 * LIFE as f64)
                .round()
                .clamp(0., LIFE as f64) as u16
        };
        let mut pitch = x.sketch(Lane::Pitch);
        for t in [0, place(s.wait as f64), LIFE] {
            pitch.push((t, 0));
        }
        let steps = if s.curve == 0 && own { 1 } else { FINE };
        for i in 1..=steps {
            let t = s.wait as f64 + s.time as f64 * i as f64 / steps as f64;
            pitch.push((place(t), 0));
        }
        pitch.sort();
        for p in pitch.points_mut() {
            let share = p.0 as f64 / LIFE as f64;
            let cents = x.at(Lane::Pitch, share) + s.at(share * life as f64);
            p.1 = Lane::Pitch.fit(cents);
        }
        x.redraw(both(Some(&pitch), pan.as_ref()));
        (x, life)
    }
}
