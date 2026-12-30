// SPDX-License-Identifier: GPL-3.0-or-later
//! Three free values of each slice of a zone, which modulators can read.
//!
//! A value belongs to the place where its slice was cut. So it stays with the
//! sound when slices before it come or go, and moves with its cut. What lies
//! before the first cut, and a zone without any, has the place zero.
use super::{
    pieces,
    sampler::{Set, Zone, MAX_MARKS},
    voices::Start,
};
use std::sync::Arc;

/// How many there are.
pub const VALUES: usize = 3;
pub type Values = [f32; VALUES];
/// Values with the frame of the cut that they belong to, in order.
pub type Worth = Vec<(u64, Values)>;

impl Zone {
    /// The cut that a frame lies behind, or zero.
    fn cut_of(&self, frame: u64) -> u64 {
        let behind = self.marks.partition_point(|m| *m <= frame);
        behind.checked_sub(1).map_or(0, |i| self.marks[i])
    }
    fn values_at(&self, frame: u64) -> Values {
        let cut = self.cut_of(frame);
        let found = self.values.iter().find(|v| v.0 == cut);
        found.map_or([0.; VALUES], |v| v.1)
    }
    /// The values of a slice, counted from zero in the order of the file.
    pub fn worth(&self, slice: usize) -> Values {
        let start = self.slices().get(slice).map_or(self.start, |s| s.0);
        self.values_at(start)
    }
    /// The slice of the file that a note plays, from the number it is played
    /// by: from one in the order that is heard, or zero for the whole zone.
    fn in_file(&self, part: u16) -> usize {
        let count = self.slices().len();
        match part as usize {
            0 => 0,
            n if self.turned => count.saturating_sub(n),
            n => n - 1,
        }
    }
    /// Change one of them.
    pub fn set_worth(&mut self, slice: usize, which: usize, to: f32) {
        let Some(&(start, _)) = self.slices().get(slice) else {
            return;
        };
        let cut = self.cut_of(start);
        let at = match self.values.binary_search_by_key(&cut, |v| v.0) {
            Ok(at) => at,
            Err(at) => {
                self.values.insert(at, (cut, [0.; VALUES]));
                at
            }
        };
        if let Some(v) = self.values[at].1.get_mut(which) {
            *v = to.clamp(-1., 1.);
        }
        self.tidy_worth();
    }
    /// A cut that has moved takes its values along.
    pub fn carry_worth(&mut self, from: u64, to: u64) {
        if let Some(v) = self.values.iter_mut().find(|v| v.0 == from) {
            v.0 = to;
        }
        self.tidy_worth();
    }
    /// Forget the values of cuts that are gone, and those that say nothing.
    pub fn tidy_worth(&mut self) {
        let marks = &self.marks;
        self.values.retain(|(at, v)| {
            v.iter().any(|v| *v != 0.) && (*at == 0 || marks.binary_search(at).is_ok())
        });
        self.values.sort_by_key(|v| v.0);
    }
    pub(super) fn worth_valid(&self) -> bool {
        self.values.len() <= MAX_MARKS + 1
            && self.values.windows(2).all(|w| w[0].0 < w[1].0)
            && (self.values.iter().flat_map(|v| v.1)).all(|v| (-1. ..=1.).contains(&v))
    }
}
/// The values of every zone by the number that a note is played by: those of
/// the whole zone, then of each slice in the order they are heard. Nothing for
/// a zone that has none.
pub(super) fn heard(zones: &[Zone]) -> Arc<[Vec<Values>]> {
    let of = |z: &Zone| match z.values.is_empty() {
        true => vec![],
        false => (0..=z.slices().len() as u16)
            .map(|part| z.worth(z.in_file(part)))
            .collect(),
    };
    match zones.iter().any(|z| !z.values.is_empty()) {
        true => zones.iter().map(of).collect(),
        false => Arc::new([]),
    }
}
impl Set {
    /// The values of the slice that a voice is about to play.
    pub fn worth(&self, s: &Start) -> Values {
        let zone = s.layer as usize;
        let found = self.worths.get(zone).filter(|w| !w.is_empty());
        let (Some(all), Some(z)) = (found, self.zones.get(zone)) else {
            return [0.; VALUES];
        };
        let part = pieces::part_of(z, self.slices(zone).len(), self.place, s);
        all.get(part as usize).copied().unwrap_or(all[0])
    }
}
