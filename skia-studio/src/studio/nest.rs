// SPDX-License-Identifier: GPL-3.0-or-later
//! Devices inside of devices, as the editor sees them. A track with an
//! instrument container has a chain in each of its layers, and all pages of a
//! track can show the devices of any of them: `way` says which one that is.
//! Addresses that leave these pages always lead from the track.
use super::*;
use crate::{
    audio::automation::Param,
    session::{bank::Bank, rig::Way, sequence::Sequence, Lane},
};

#[path = "nest/bus.rs"]
mod bus;
#[path = "nest/cards.rs"]
pub mod cards;
#[path = "nest/drag.rs"]
pub mod drag;
#[path = "nest/edits.rs"]
pub mod edits;
#[path = "nest/layers.rs"]
mod layers;
#[path = "nest/loops.rs"]
pub mod loops;
#[path = "nest/pads.rs"]
mod pads;
#[path = "nest/page.rs"]
pub mod page;
#[path = "nest/panel.rs"]
pub mod panel;
#[cfg(test)]
#[path = "nest/drag_tests.rs"]
mod drag_tests;
#[cfg(test)]
#[path = "nest/play_tests.rs"]
mod play_tests;
#[cfg(test)]
#[path = "nest/row_tests.rs"]
mod row_tests;
#[cfg(test)]
#[path = "nest/tests.rs"]
mod tests;
#[path = "nest/plain.rs"]
mod plain;
#[path = "nest/row.rs"]
pub mod row;
#[path = "nest/seat.rs"]
pub mod seat;
#[path = "nest/swap.rs"]
pub mod swap;
#[cfg(test)]
#[path = "nest/swap_tests.rs"]
mod swap_tests;
#[path = "nest/tree.rs"]
pub mod tree;
pub use panel::Part;
use std::collections::HashMap;
use tree::Item;

const NOTHING: &str = "This track has no devices yet. Insert adds one";
pub const NO_HOLDER: &str = "Choose a container, or something in it";

/// Which chain is on show, and what is chosen in the list of all devices.
#[derive(Default)]
pub struct Nest {
    /// The track that `way` belongs to.
    track: usize,
    way: Way,
    /// The chosen device, that of the track `of`, and where a choice of
    /// several began.
    cursor: Option<(Way, Item)>,
    anchor: Option<(Way, Item)>,
    of: usize,
    /// Rows that were folded or unfolded by hand.
    folds: HashMap<(usize, Way, Item), bool>,
    /// How many tracks there were, as all of this goes by their places.
    tracks: usize,
    /// The list has the keys, or the row of devices if `cards` is set.
    pub focus: bool,
    pub cards: bool,
    /// First row in view, and how many fit, which the drawing finds out.
    pub scroll: usize,
    pub fits: std::cell::Cell<usize>,
    /// What the list was last scrolled to.
    seen: Option<(usize, Option<(Way, Item)>)>,
    held: Option<panel::Held>,
    /// A card that is pressed, and may be on its way to another place.
    pub carry: Option<drag::Carry>,
    /// A device that waits for an answer before it takes the place of another.
    swap: Option<Box<swap::Pending>>,
    turn: Option<Turn>,
    /// The knob of a plain device that the keys turn.
    knob: Option<plain::Held>,
    /// What the open list of new devices is for.
    pub wants: edits::Where,
}
/// A knob, or both directions of a pad, that follows the pointer.
struct Turn {
    from: (f32, f32),
    /// Travel from one end to the other.
    size: (f32, f32),
    start: [f32; 2],
    params: [Option<Param>; 2],
    across: bool,
    moved: bool,
    /// The step of the history that it has made.
    step: Option<u64>,
}

/// What every window that shows the list has for itself. What is chosen in it
/// is the same in all of them.
#[derive(Default)]
pub struct Sight {
    focus: bool,
    cards: bool,
    scroll: usize,
    fits: std::cell::Cell<usize>,
    seen: Option<(usize, Option<(Way, Item)>)>,
    held: Option<panel::Held>,
}
impl Nest {
    /// A knob in the row of devices is held.
    pub(super) fn turns(&self) -> bool {
        self.turn.is_some()
    }
    pub(super) fn trade(&mut self, s: &mut Sight) {
        use std::mem::swap;
        swap(&mut self.focus, &mut s.focus);
        swap(&mut self.cards, &mut s.cards);
        swap(&mut self.scroll, &mut s.scroll);
        swap(&mut self.fits, &mut s.fits);
        swap(&mut self.seen, &mut s.seen);
        swap(&mut self.held, &mut s.held);
    }
    /// What was chosen in the list for this track, once something was.
    pub(super) fn chosen(&self, track: usize) -> Option<Item> {
        self.cursor.filter(|_| self.of == track).map(|c| c.1)
    }
    /// Nothing is held any more.
    pub(super) fn rest(&mut self) {
        (self.held, self.turn, self.focus) = (None, None, false);
        self.carry = None;
    }
}

impl Studio {
    /// The way to the chain that the pages of the selected track are about.
    /// Chains can go with an undo, and then it ends where there is one.
    pub fn way(&self) -> Way {
        let t = self.now.session.tracks.get(self.now.track);
        let Some(t) = t.filter(|_| self.nest.track == self.now.track) else {
            return Way::default();
        };
        let mut way = self.nest.way;
        while t.lane.within(way.path()).is_none() {
            way = way.out().map_or(Way::default(), |w| w.0);
        }
        way
    }
    /// Show the devices of another chain.
    pub(super) fn walk_to(&mut self, way: Way) {
        self.nest.track = self.now.track;
        self.nest.way = way;
    }
    /// The lane whose devices are on show: that of the track or of a layer.
    pub fn lane(&self) -> Option<&Lane> {
        let t = self.now.session.tracks.get(self.now.track)?;
        t.lane.within(self.way().path())
    }
    pub(super) fn way_name(&self) -> String {
        let t = self.now.session.tracks.get(self.now.track);
        let name = t.and_then(|t| {
            let (out, id) = self.way().out()?;
            let around = t.lane.within(out.path())?;
            let rig = around.rig.as_ref()?;
            Some(tree::cell_name(around, rig, rig.index(id)?))
        });
        name.or(self.lane().map(|l| l.name.clone()))
            .unwrap_or_default()
    }
    /// The address of a setting of the chain on show, from its track.
    pub(super) fn on_track(&self, p: Param) -> Param {
        p.under(self.way())
    }
    /// The notes, note effects and instrument of the chain on show, with the
    /// samples it plays.
    pub(super) fn own_sequence(&self) -> Result<(Sequence, Bank)> {
        let t = self.now.session.tracks.get(self.now.track);
        t.context("Select a track first")?.own(self.way())
    }
    /// Change them as one undo step.
    pub(super) fn own_edit(
        &mut self,
        status: &str,
        change: impl FnOnce(&mut Sequence, &mut Bank) -> Result<()>,
    ) -> Result<bool> {
        let (before, own) = self.own_sequence()?;
        let (mut seq, mut bank) = (before.clone(), own.clone());
        change(&mut seq, &mut bank)?;
        if seq == before && bank.len() == own.len() {
            self.status = "Nothing to change".into();
            return Ok(false);
        }
        let way = self.way();
        self.midi_apply(status, |s, i| s.put_own(i, way, seq, bank))?;
        Ok(true)
    }
}
