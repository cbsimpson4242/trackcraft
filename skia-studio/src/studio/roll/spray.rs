// SPDX-License-Identifier: GPL-3.0-or-later
//! The spray tool: many notes along the way of the pointer. Where they fall is
//! worked out from a seed and from where the stroke began, so the same stroke
//! is the same notes every time. `studio/tools/spray.rs` does this for clips.
use super::*;
use crate::audio::exact::Exact;
use crate::session::notefx::hash;

/// Settings of the tool, for notes and for clips.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spray {
    /// Notes in a beat, or copies of a clip in a bar.
    pub density: u8,
    /// How far they stray in time, in percent of the way to the next one.
    pub scatter: u8,
    /// How far they stray in pitch: notes of the key, or semitones without one.
    pub spread: u8,
    pub low: u8,
    pub high: u8,
    pub seed: u16,
}
impl Default for Spray {
    fn default() -> Self {
        Self {
            density: 4,
            scatter: 0,
            spread: 4,
            low: 60,
            high: 110,
            seed: 1,
        }
    }
}
/// Steps across that count like the way to the next note in time.
const ROWS: f64 = 4.;

/// One of them: where it comes from, and what chance does to it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dab {
    /// The share of the way to the next one that it strays, from -0.5 to 0.5.
    pub late: f64,
    /// Steps up, or down below zero.
    pub up: i32,
    pub velocity: u8,
    /// To choose one of several things.
    pub pick: u64,
}
impl Spray {
    pub fn dab(&self, salt: u64, k: u32) -> Dab {
        let own = hash(hash(self.seed.into(), salt), k.into());
        let at = |n: u64| hash(own, n);
        let share = |n: u64| (at(n) >> 11) as f64 / (1u64 << 53) as f64;
        let (low, high) = (self.low.min(self.high), self.low.max(self.high));
        let wide = u64::from(self.spread) * 2 + 1;
        Dab {
            late: (share(1) - 0.5) * f64::from(self.scatter) / 100.,
            up: (at(2) % wide) as i32 - i32::from(self.spread),
            velocity: low + (at(3) % u64::from(high - low + 1)) as u8,
            pick: at(4),
        }
    }
    /// What tells one stroke from another.
    pub fn salt(tick: u64, row: u64) -> u64 {
        hash(tick, row)
    }
}
/// Goes along the way of the pointer, and stops at even distances.
#[derive(Clone, Debug)]
pub struct Way {
    /// In ways to the next one, and in rows.
    last: (f64, f64),
    left: f64,
    pub count: u32,
}
impl Way {
    pub fn new(at: (f64, f64)) -> Self {
        Self {
            last: at,
            left: 0.,
            count: 0,
        }
    }
    /// Places on the way to here, with their numbers.
    pub fn to(&mut self, at: (f64, f64)) -> Vec<(u32, f64, f64)> {
        let (dx, dy) = (at.0 - self.last.0, at.1 - self.last.1);
        let long = dx.xhypot(dy / ROWS);
        let mut out = vec![];
        while self.left <= long && self.count < MAX_NOTES as u32 {
            let t = if long > 0. { self.left / long } else { 0. };
            out.push((self.count, self.last.0 + dx * t, self.last.1 + dy * t));
            self.count += 1;
            self.left += 1.;
        }
        self.left -= long;
        self.last = at;
        out
    }
}

impl Roll {
    fn spray_gap(&self) -> f64 {
        PPQ as f64 / f64::from(self.tools.spray.density.max(1))
    }
    fn spray_spot(&self, tick: f64, row: f32) -> (f64, f64) {
        (tick / self.spray_gap(), row.into())
    }
    /// A stroke begins at a tick and a height in rows.
    pub(super) fn spray_begin(&self, tick: f64, row: f32) -> Drag {
        let key = self.rows.key(row.floor() as i32);
        let first = self.near(tick).max(0) as u64;
        let mut drag = Drag::Spray {
            notes: vec![],
            way: spray::Way::new(self.spray_spot(tick, row)),
            salt: Spray::salt(first, key.max(0) as u64),
        };
        self.spray_on(&mut drag, tick, row);
        drag
    }
    pub(super) fn spray_on(&self, drag: &mut Drag, tick: f64, row: f32) {
        let Drag::Spray { notes, way, salt } = drag else {
            return;
        };
        for (k, at, row) in way.to(self.spray_spot(tick, row)) {
            if self.notes.len() + notes.len() >= MAX_NOTES {
                return;
            }
            let dab = self.tools.spray.dab(*salt, k);
            let new = self.sprayed(at * self.spray_gap(), row.floor() as i32, dab);
            let same = |n: &Note, m: &Note| (n.tick, n.key) == (m.tick, m.key);
            notes.extend(new.filter(|n| !notes.iter().chain(&self.notes).any(|m| same(n, m))));
        }
    }
    /// The note of one place, if there is room for it on the roll.
    fn sprayed(&self, tick: f64, row: i32, dab: Dab) -> Option<Note> {
        if !(0. ..f64::from(self.ticks)).contains(&tick) {
            return None;
        }
        let at = self.near(tick) as f64 + dab.late * self.spray_gap();
        let at = (at.round().max(0.) as u32).min(self.ticks - 1);
        let home = self.rows.key(row);
        let key = match self.key_at(at) {
            // Notes of the key, on whatever row the pointer is.
            Some(k) if (0..128).contains(&home) => {
                k.step(k.snap(home as u8, Pull::Nearest).into(), dab.up)
            }
            _ => self.rows.key(row + dab.up),
        };
        // Notes stay among the keys, and hits on the rows of the drums.
        let real = self.rows.holds(key) && (key < 128) == (home < 128);
        let key = u8::try_from(key).ok().filter(|_| real)?;
        let ops = self.blank(key).ok()?;
        Some(Note {
            tick: at,
            key,
            len: self.len.min(self.ticks - at).max(1),
            velocity: dab.velocity,
            expression: Default::default(),
            ops,
        })
    }
    /// The notes of a stroke, all of them chosen.
    pub(super) fn spray_done(&self, notes: &[Note]) -> Option<Edit> {
        if notes.is_empty() {
            return None;
        }
        let label = told!("Sprayed {plural}", plural = plural(notes.len()));
        let mut edit = self.replaced(&[], notes.to_vec(), label).ok()?;
        edit.cursor = (notes[0].tick, notes[0].key);
        Some(edit)
    }
    /// A stroke with the keys: a bar from the note cursor on, on its row.
    pub(in crate::studio) fn spray_here(&self) -> Result<Edit> {
        self.open()?;
        let row = self.rows.row(self.cursor.1.into()) as f32 + 0.5;
        let from = f64::from(self.cursor.0);
        let end = f64::from((self.cursor.0 + BAR).min(self.ticks));
        let mut drag = self.spray_begin(from, row);
        self.spray_on(&mut drag, end - 1., row);
        let Drag::Spray { notes, .. } = &drag else {
            bail!("There is no room here");
        };
        self.spray_done(notes).context("There is no room for more notes here")
    }
}

#[cfg(test)]
#[path = "spray_tests.rs"]
mod tests;
