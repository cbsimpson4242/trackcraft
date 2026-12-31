// SPDX-License-Identifier: GPL-3.0-or-later
//! Random ranges of points, as far as a whole project knows of them. What they
//! are is written in `audio/automation/dice.rs`.
use super::{launcher::sweeps, *};
use crate::audio::automation::{
    dice::{self, Pass, Throw},
    Curve,
};

impl Session {
    /// Every curve on the timeline and in the slots.
    fn all_curves(&self) -> impl Iterator<Item = &Curve> {
        let lanes = self.tracks.iter().map(|t| &t.lane);
        let swept = self.rails().flat_map(|r| sweeps::curves(self.sweeps(r)));
        lanes
            .flat_map(|l| l.curves.iter().chain(l.all_clips().flat_map(|c| &c.curves)))
            .chain(self.routing.buses.iter().flat_map(|b| &b.curves))
            .chain(swept)
            .chain(&self.routing.master.curves)
            .chain(&self.globals.curves)
    }
    /// Some point of a curve has a random range.
    pub fn diced(&self) -> bool {
        self.all_curves().any(|c| dice::diced(&c.points))
    }
    /// Some point of a curve or of a note has one.
    pub fn any_range(&self) -> bool {
        let seq = self.tracks.iter().filter_map(|t| t.lane.sequence.as_ref());
        let mut notes = seq.flat_map(|s| &s.notes);
        self.diced() || notes.any(|n| n.expression.curves.random())
    }
    /// The same project without any ranges, for programs that do not know them:
    /// every point is where it lands on the first pass. None if there are none.
    pub fn without_ranges(&self) -> Option<Self> {
        if !self.diced() {
            return None;
        }
        let mut s = self.clone();
        let first = Throw {
            seed: s.play.throws(),
            pass: Pass::FIRST,
        };
        let lanes = s.tracks.iter_mut().flat_map(|t| {
            let l = &mut t.lane;
            let slots = l.slots.iter_mut().flatten().flatten();
            let clips = l.clips.iter_mut().chain(slots);
            let own = l.curves.iter_mut().chain(clips.flat_map(|c| &mut c.curves));
            own.chain(sweeps::curves_mut(&mut l.sweeps))
        });
        let buses = s.routing.buses.iter_mut();
        let buses = buses.flat_map(|b| b.curves.iter_mut().chain(sweeps::curves_mut(&mut b.sweeps)));
        let all = lanes
            .chain(buses)
            .chain(&mut s.routing.master.curves)
            .chain(&mut s.globals.curves);
        for c in all.filter(|c| dice::diced(&c.points)) {
            c.points = dice::thrown(&c.points, first);
        }
        for owner in s.owners() {
            // Automation clips would still have them.
            s.with_shelf(owner, |f| f.clips.clear());
        }
        Some(s)
    }
}
