// SPDX-License-Identifier: GPL-3.0-or-later
//! Ways from one device of a track to another, for a cursor that is on one of
//! them: into what a device holds, out of it again, and to its neighbours in
//! the same chain. The list of devices of the track says what is in what, so
//! both always agree.
use super::remote::{self, Place};
use crate::{
    audio::{automation as auto, sound},
    session::{notefx, rig::Way, Lane},
    studio::nest::tree::{self, Item, Row},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Step {
    /// The first device in this one, and the one around it.
    Into,
    Out,
    /// Neighbours in the same chain.
    Next,
    Previous,
    /// The first device of the chain beside the one it is in.
    NextChain,
    PreviousChain,
}

/// The device as the list of devices has it. Modulators and the project are in
/// no list.
pub fn row(l: &Lane, place: Place) -> Option<(Way, Item)> {
    let (way, own) = place.split();
    let item = match own {
        Place::Instrument => Item::Instrument,
        Place::Plugin => Item::Plugin,
        Place::Notes(id) => Item::Notes(id),
        Place::Player(i) => Item::Player(i as usize),
        Place::Patch => Item::Patch,
        Place::Module(id) => Item::Module(id),
        Place::Container => Item::Rig,
        Place::Insert(id) => {
            let l = l.within(way.path())?;
            Item::Insert(auto::device_ids(l).iter().position(|x| *x == id)?)
        }
        Place::External | Place::Modulators | Place::Project | Place::Within(..) => return None,
    };
    Some((way, item))
}

struct Map<'a> {
    lane: &'a Lane,
    rows: Vec<Row>,
    /// What each row is in, and which device it is.
    around: Vec<Option<usize>>,
    device: Vec<Option<usize>>,
    /// The way to each device, and its row if it has one.
    ways: Vec<Way>,
    at: Vec<Option<usize>>,
}
impl<'a> Map<'a> {
    fn new(lane: &'a Lane) -> Self {
        // Whatever is folded away can be gone to as well.
        let rows = tree::rows(lane, &|_, _, _| true);
        let mut path: Vec<usize> = vec![];
        let mut around = vec![];
        for (i, r) in rows.iter().enumerate() {
            while path.last().is_some_and(|p| rows[*p].depth >= r.depth) {
                path.pop();
            }
            around.push(path.last().copied());
            path.push(i);
        }
        let places = remote::places(lane);
        let find = |p: &Place| {
            let own = row(lane, *p)?;
            rows.iter().position(|r| (r.way, r.item) == own)
        };
        let at: Vec<_> = places.iter().map(|p| find(&p.0)).collect();
        let mut device = vec![None; rows.len()];
        for (k, i) in at.iter().enumerate() {
            if let Some(i) = i {
                device[*i] = Some(k);
            }
        }
        let ways = places.iter().map(|p| p.0.split().0).collect();
        Self {
            lane,
            rows,
            around,
            device,
            ways,
            at,
        }
    }
    /// The row that a device is in, listed itself or not.
    fn home(&self, device: usize) -> Option<usize> {
        if let Some(i) = self.at[device] {
            return self.around[i];
        }
        let (way, id) = self.ways[device].out()?;
        let cell = |r: &Row| (r.way, r.item) == (way, Item::Cell(id));
        self.rows.iter().position(cell)
    }
    /// The first device in a row.
    fn first(&self, row: usize) -> Option<usize> {
        let depth = self.rows[row].depth;
        let mut inside = (row + 1..self.rows.len()).take_while(|i| self.rows[*i].depth > depth);
        inside.find_map(|i| self.device[i])
    }
    /// Whether a row is one of several chains side by side.
    fn chain(&self, row: usize) -> bool {
        let r = &self.rows[row];
        let Some(l) = self.lane.within(r.way.path()) else {
            return false;
        };
        match r.item {
            Item::Cell(_) | Item::Chain(..) => true,
            Item::Module(id) => {
                let m = l.sound.index_of(id).and_then(|i| l.sound.module(i));
                m.is_some_and(|m| m.kind == sound::Kind::Layer)
            }
            Item::Notes(id) => {
                let at = auto::note_ids(l).iter().position(|x| *x == id);
                let fx = l.sequence.as_ref().map(|q| &q.fx);
                let d = at.and_then(|i| fx?.get(i));
                d.is_some_and(|d| d.kind == notefx::Kind::Layer)
            }
            _ => false,
        }
    }
    fn step(&self, from: usize, step: Step) -> Option<usize> {
        match step {
            Step::Into => self.first(self.at[from]?),
            Step::Out => {
                let mut at = self.home(from);
                while let Some(i) = at {
                    if self.device[i].is_some() {
                        return self.device[i];
                    }
                    at = self.around[i];
                }
                None
            }
            Step::Next | Step::Previous => {
                let home = self.home(from);
                let mut all: Vec<usize> = (0..self.at.len())
                    .filter(|k| self.home(*k) == home)
                    .collect();
                if step == Step::Previous {
                    all.reverse();
                }
                let here = all.iter().position(|k| *k == from)?;
                all.get(here + 1).copied()
            }
            Step::NextChain | Step::PreviousChain => {
                let mut at = self.home(from);
                while let Some(i) = at.filter(|i| !self.chain(*i)) {
                    at = self.around[i];
                }
                let own = at?;
                let beside = |i: &usize| self.around[*i] == self.around[own] && self.chain(*i);
                let mut all: Vec<usize> = (0..self.rows.len()).filter(beside).collect();
                if step == Step::PreviousChain {
                    all.reverse();
                }
                let mut rest = all.into_iter().skip_while(|i| *i != own).skip(1);
                // Without anything in it there is only the chain to be on.
                rest.find_map(|i| self.first(i).or(self.device[i]))
            }
        }
    }
}
/// Where a step leads from one device of a track, counted as `remote::places`
/// has them. None if there is nothing that way.
pub fn step(l: &Lane, from: usize, step: Step) -> Option<usize> {
    let map = Map::new(l);
    (from < map.at.len()).then(|| map.step(from, step))?
}
/// How many devices are around this one.
pub fn depth(l: &Lane, mut from: usize) -> usize {
    let map = Map::new(l);
    let mut n = 0;
    while let Some(out) = map.at.get(from).and_then(|_| map.step(from, Step::Out)) {
        (from, n) = (out, n + 1);
    }
    n
}

#[cfg(test)]
#[path = "walk_tests.rs"]
mod tests;
