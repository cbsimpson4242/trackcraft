// SPDX-License-Identifier: GPL-3.0-or-later
//! Changing and watching sound devices while they play. Values and taps go to
//! the playback worker between blocks, so the graph is not built again and no
//! tail is cut.
use crate::audio::{
    sound::{tap::Tap, Patch, Rack},
    Graph, Playback, Update,
};
use std::sync::Arc;

/// Whose sound devices are meant: those of a track, or of a bus, by position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Track(usize),
    Bus(usize),
}
/// The modules on screen, by address.
pub type Watched = Vec<(Place, u16, Arc<Tap>)>;

impl Graph {
    fn sound(&mut self, place: Place) -> Option<(&mut Rack, Option<&mut Patch>)> {
        match place {
            Place::Track(i) => Some((&mut self.sources.get_mut(i)?.rack, None)),
            Place::Bus(i) => {
                let router = self.router.as_mut()?;
                let node = router.nodes.get_mut(router.tracks + i)?;
                let (patch, rack) = node.rack.as_mut()?;
                Some((rack, Some(patch)))
            }
        }
    }
    pub(in crate::audio) fn set_sound(&mut self, place: Place, changes: &[(u16, usize, f32)]) {
        let Some((rack, mut patch)) = self.sound(place) else {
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
        let tracks = self.sources.len();
        let places = (0..tracks).map(Place::Track);
        for place in places.chain((0..buses).map(Place::Bus)) {
            if let Some((rack, _)) = self.sound(place) {
                rack.watch(all.iter().filter(|w| w.0 == place).map(|w| (w.1, &w.2)));
            }
        }
    }
}
impl Playback {
    /// Move parameters of a running sound, as `Patch::changes` lists them.
    pub fn set_sound(&self, place: Place, changes: Vec<(u16, usize, f32)>) {
        let _ = self.changes.send(Update::Sound(place, changes));
    }
    /// Send what these modules hear and do to their taps, from the next block
    /// on, and nothing to any other tap.
    pub fn watch(&self, all: Watched) {
        let _ = self.changes.send(Update::Watch(all));
    }
}
