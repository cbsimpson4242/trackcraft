// SPDX-License-Identifier: GPL-3.0-or-later
//! Changing and watching sound devices while they play. Values and taps go to
//! the playback worker between blocks, so the graph is not built again and no
//! tail is cut.
use crate::{
    audio::{
        sound::{
            overheard::{Keyhole, Over, INSTRUMENT, PLAYER},
            tap::Tap,
            Patch, Rack,
        },
        Graph, Playback, Update,
    },
    session::rig::Way,
};
use std::sync::Arc;

/// Whose sound devices are meant: those of a track, or of a bus, by position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Track(usize),
    Bus(usize),
}
/// The modules on screen, by address, and the way to the chain they are in.
pub type Watched = Vec<(Place, Way, u16, Arc<Tap>)>;
/// Devices whose key is on screen or heard. Instruments and note effects have
/// numbers of their own.
pub type Looked = Vec<(Place, Way, u16, Arc<Keyhole>)>;

impl Graph {
    fn sound(&mut self, place: Place, way: Way) -> Option<(&mut Rack, Option<&mut Patch>)> {
        match place {
            Place::Track(i) => {
                let s = self.sources.get_mut(i)?.within(way.path())?;
                Some((&mut s.rack, None))
            }
            Place::Bus(i) => {
                let router = self.router.as_mut()?;
                let node = router.nodes.get_mut(router.tracks + i)?;
                let (patch, rack) = node.rack.as_mut()?;
                Some((rack, Some(patch)))
            }
        }
    }
    pub(in crate::audio) fn set_sound(
        &mut self,
        place: Place,
        way: Way,
        changes: &[(u16, usize, f32)],
    ) {
        let Some((rack, mut patch)) = self.sound(place, way) else {
            return;
        };
        for &(module, param, value) in changes {
            rack.set(module, param, value);
            // The patch beside a bus decides whether its rack lives on.
            if let Some(p) = &mut patch {
                let m = p.index_of(module).and_then(|i| p.module_mut(i));
                if let Some(v) = m.and_then(|m| m.params.get_mut(param)) {
                    *v = value;
                }
            }
        }
    }
    pub(in crate::audio) fn watch(&mut self, all: &Watched) {
        let buses = self.router.as_ref().map_or(0, |r| r.len() - r.tracks);
        for (i, s) in self.sources.iter_mut().enumerate() {
            s.each(Way::default(), &mut |way, s| {
                let own = all.iter().filter(|w| (w.0, w.1) == (Place::Track(i), way));
                s.rack.watch(own.map(|w| (w.2, &w.3)));
            });
        }
        for place in (0..buses).map(Place::Bus) {
            if let Some((rack, _)) = self.sound(place, Way::default()) {
                rack.watch(all.iter().filter(|w| w.0 == place).map(|w| (w.2, &w.3)));
            }
        }
    }
    pub(in crate::audio) fn look(&mut self, all: &Looked) {
        for (i, s) in self.sources.iter_mut().enumerate() {
            s.each(Way::default(), &mut |way, s| {
                let own = all.iter().filter(|w| (w.0, w.1) == (Place::Track(i), way));
                let own = own.map(|w| (w.2, &w.3));
                let find = |id: u16| own.clone().find(|w| w.0 == id).map(|w| w.1);
                Over::look(&mut s.over, find(INSTRUMENT));
                for p in &mut s.players {
                    Over::look(&mut p.over, find(PLAYER - p.at as u16));
                }
                s.rack.look(own);
            });
        }
        let buses = self.router.as_ref().map_or(0, |r| r.len() - r.tracks);
        for place in (0..buses).map(Place::Bus) {
            if let Some((rack, _)) = self.sound(place, Way::default()) {
                rack.look(all.iter().filter(|w| w.0 == place).map(|w| (w.2, &w.3)));
            }
        }
    }
}
impl Playback {
    /// Look at the keys of these devices from the next block on, and at no
    /// others.
    #[allow(dead_code)] // Classic does not show them.
    pub fn look(&self, all: Looked) {
        let _ = self.changes.send(Update::Look(all));
    }
    /// Move parameters of a running sound, as `Patch::changes` lists them.
    pub fn set_sound(&self, place: Place, way: Way, changes: Vec<(u16, usize, f32)>) {
        let _ = self.changes.send(Update::Sound(place, way, changes));
    }
    /// Send what these modules hear and do to their taps, from the next block
    /// on, and nothing to any other tap.
    pub fn watch(&self, all: Watched) {
        let _ = self.changes.send(Update::Watch(all));
    }
}
