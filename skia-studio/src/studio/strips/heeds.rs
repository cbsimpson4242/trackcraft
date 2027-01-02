// SPDX-License-Identifier: GPL-3.0-or-later
//! What the devices on the strips listen to: a compressor that goes by the kick
//! says so on its line, on a layer as on a track.
use super::super::{
    mixer::{Insert, Slot, Strip},
    nest::tree::Item,
    *,
};
use crate::{
    audio::automation::Owner,
    session::{
        hosted::Spot as Seated,
        listening::{Listener, Who},
        rig::Way,
    },
};
use mixer::Lane;
use std::collections::HashMap;

/// A place in a chain that can listen. The patch is one place for all of its
/// modules, as it is one insert.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    Device(u16),
    Own,
    Player(usize),
    Patch,
}
fn place(who: Who) -> Option<(Way, Place)> {
    let place = match who {
        Who::Device(_, _, id) => Place::Device(id),
        Who::Side(seat, _) => match seat.spot {
            Seated::Module(id) => Place::Device(id),
            Seated::Own => Place::Own,
            Seated::Player(k) => Place::Player(k),
        },
        Who::Module(..) => Place::Patch,
        Who::Channel(_) | Who::Modulator(..) => return None,
    };
    Some((who.way(), place))
}
/// Where a listener stands on its channel, and what it is told to hear.
type Heed = (Way, Place, Listener);
/// Tracks and buses, told apart without a search.
fn number(owner: Owner) -> (bool, usize) {
    match owner.host() {
        Owner::Bus(id) => (true, id.into()),
        Owner::Track(i) | Owner::Clip(i, _) => (false, i),
        Owner::Slot(..) => (false, usize::MAX),
    }
}

impl Studio {
    /// Say of each insert what it listens to, if that is not its own sound.
    pub(in crate::studio) fn strips_heed(&self, strips: &mut [Strip]) {
        let mut all: HashMap<_, Vec<Heed>> = HashMap::new();
        for l in self.now.session.listeners() {
            if let Some((way, at)) = place(l.who) {
                let of = all.entry(number(l.who.owner())).or_default();
                of.push((way, at, l));
            }
        }
        if all.is_empty() {
            return;
        }
        for x in strips {
            let of = match x.lane {
                Lane::Track(i) | Lane::Layer(i, _) => (false, i),
                Lane::Folder(_, id) | Lane::Bus(id) => (true, id.into()),
                Lane::Stem(_) | Lane::Pad(..) => continue,
            };
            let Some(of) = all.get(&of) else { continue };
            let lane = x.lane;
            for k in &mut x.inserts {
                let Some(mine) = self.heeds(lane, k) else {
                    continue;
                };
                let mut own = of.iter().filter(|x| (x.0, x.1) == mine);
                if let Some((_, _, l)) = own.next() {
                    k.key = self.tap_name(&l.tap);
                    // A plug-in can have several.
                    match own.count() {
                        0 => {}
                        n => k.key += &told!(" and {n} more", n),
                    }
                }
            }
        }
    }
    fn heeds(&self, lane: Lane, k: &Insert) -> Option<(Way, Place)> {
        if let Some((way, id)) = self.insert_device(lane, k.slot) {
            return Some((way, Place::Device(id)));
        }
        let top = Way::default();
        Some(match k.slot {
            Slot::Plugin => (top, Place::Own),
            Slot::Player(k) => (top, Place::Player(k)),
            Slot::Patch => (top, Place::Patch),
            Slot::Nested(way, Item::Plugin) => (way, Place::Own),
            Slot::Nested(way, Item::Player(k)) => (way, Place::Player(k)),
            Slot::Nested(way, Item::Patch) => (way, Place::Patch),
            _ => return None,
        })
    }
}

#[cfg(test)]
#[path = "heeds_tests.rs"]
mod tests;
