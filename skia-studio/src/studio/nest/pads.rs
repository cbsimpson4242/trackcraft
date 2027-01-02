// SPDX-License-Identifier: GPL-3.0-or-later
//! Chains on the pads of the drum machine, as the pad mixer shows them.
use super::{
    edits::Where,
    tree::{cell_name, Row},
    *,
};
use crate::{audio::instruments, session::rig::Kind};

const NO_KIT: &str = "Open a drum machine and choose a pad first";

impl crate::session::Track {
    /// Give a pad a chain that begins with a drum machine for its own sound.
    pub(in crate::studio) fn pad_with(
        &mut self,
        way: Way,
        pad: usize,
        own: instruments::Patch,
    ) -> Result<u16> {
        let id = self.add_pad(way, pad)?;
        let l = self.lane.within_mut(way.then(id).path());
        let l = l.context("This chain is gone")?;
        let q = l.sequence.as_mut().context(NO_KIT)?;
        q.play_with(own);
        Ok(id)
    }
}
impl Studio {
    /// The chain that plays instead of a pad on show, by its address.
    pub fn pad_cell(&self, pad: usize) -> Option<u16> {
        let rig = self.lane()?.rig.as_ref().filter(|r| r.kind == Kind::Pads)?;
        let cell = rig.cells.iter().find(|c| c.pad == Some(pad as u8))?;
        Some(cell.id)
    }
    pub fn pad_chain_name(&self, pad: usize) -> Option<String> {
        let id = self.pad_cell(pad)?;
        let l = self.lane()?;
        let rig = l.rig.as_ref()?;
        Some(cell_name(l, rig, rig.index(id)?))
    }
    /// Where the chain of a pad and all that is in it are in the list of all
    /// devices.
    pub fn pad_rows(&self, pad: usize) -> Vec<(usize, Row)> {
        let (Some(id), way) = (self.pad_cell(pad), self.way()) else {
            return vec![];
        };
        let rows = self.tree();
        let own = |r: &Row| (r.way, r.item) == (way, Item::Cell(id));
        let Some(at) = rows.iter().position(own) else {
            return vec![];
        };
        let depth = rows[at].depth;
        let inside = rows[at + 1..]
            .iter()
            .take_while(|r| r.depth > depth)
            .count();
        let all = rows.into_iter().enumerate().skip(at).take(inside + 1);
        all.map(|(i, mut r)| {
            r.depth -= depth;
            (i, r)
        })
        .collect()
    }
    /// Give the pad a chain, open the one it has, or take that away.
    pub(in crate::studio) fn pad_chain(&mut self, d: i32) -> Result<()> {
        let (pad, way) = (self.midi.inst.pad, self.way());
        let n = pad + 1;
        let Some(id) = self.pad_cell(pad) else {
            ensure!(d > 0, "Pad {n} has no chain", n);
            self.nest_change(&told!("Chain on pad {n}", n), |t, _| {
                t.add_pad(way, pad)?;
                Ok(None)
            })?;
            self.status =
                said!("Pad {n} plays a chain now   •   Add device puts something into it", n);
            return Ok(());
        };
        if d > 0 {
            self.tree_go(way, Item::Cell(id));
            return self.action(Action::Tab(Tab::Devices));
        }
        self.nest_change(&told!("Chain off pad {n}", n), |t, _| {
            // The container goes with its last chain.
            let l = t.lane.within(way.path()).context("This chain is gone")?;
            if l.rig.as_ref().is_some_and(|r| r.cells.len() == 1) {
                t.remove_rig(way)?;
            } else {
                t.remove_cell(way.then(id))?;
            }
            Ok(None)
        })?;
        self.status = said!("Pad {n} plays its own sound again   •   Ctrl+Z to undo", n);
        Ok(())
    }
    /// Put devices behind the sound that the pad has: its chain begins with a
    /// drum machine that plays this pad alone. If it has a chain, that is asked
    /// for a device.
    pub(in crate::studio) fn pad_effects(&mut self) -> Result<()> {
        let (pad, way) = (self.midi.inst.pad, self.way());
        if self.pad_cell(pad).is_none() {
            let n = pad + 1;
            let s = self.inst().context(NO_KIT)?;
            ensure!(s.patch.kind == instruments::Kind::Drums, NO_KIT);
            let own = s.patch.lone_pad(pad);
            let own = own.with_context(|| told!("Pad {n} has no sound yet", n))?;
            self.nest_change(&told!("Effects on pad {n}", n), |t, _| {
                t.pad_with(way, pad, own)?;
                Ok(None)
            })?;
        }
        self.pad_fill()
    }
    /// Why the chosen pad cannot have effects.
    pub(in crate::studio) fn padless(&self) -> Option<&'static str> {
        let kit = self.inst();
        let kit = kit.filter(|s| s.patch.kind == instruments::Kind::Drums);
        kit.is_none().then_some(NO_KIT)
    }
    /// Search for a device to put into the chain of the pad.
    pub(in crate::studio) fn pad_fill(&mut self) -> Result<()> {
        let pad = self.midi.inst.pad;
        if self.pad_cell(pad).is_none() {
            self.pad_chain(1)?;
        }
        let id = self.pad_cell(pad).context("This pad has no chain")?;
        self.editable()?;
        self.tree_go(self.way(), Item::Cell(id));
        self.nest.wants = Where::Inside;
        self.show_list(lists::Scope::Devices)
    }
}
