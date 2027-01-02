// SPDX-License-Identifier: GPL-3.0-or-later
//! Folders in the grid of the launcher. The row of one has a key for every
//! scene, which is for the tracks in the folder and no others. The rows are
//! those of the arrangement, so a folded folder hides its tracks here as well.
//!
//! The focus on such a key is that of a scene with `Live::folder` set. What is
//! about a scene as such, its name and what follows it, stays with the scene.
//!
//! The bus of a folder can hold automation in the same slots. It is launched
//! together with the clips of the tracks. Other buses have rows of their own
//! below everything else, which hold nothing but automation.
use super::*;
use session::folders;
use std::ops::Range;

/// A row of the grid: a track or folder by position, or a bus by its number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Track(usize),
    Folder(usize),
    Bus(u16),
}

pub(super) const WHOLE: &str = "Choose a slot or a whole scene for this";
pub(super) const ONE: &str = "Choose one track of this folder first";
pub(super) const NONE: &str = "This folder has no clip in this scene";

impl Live {
    /// What several rows do about a scene, by their numbers: that of any of
    /// them, the most lively first.
    pub fn state_of(
        &self,
        rows: impl IntoIterator<Item = usize> + Clone,
        slot: usize,
    ) -> Now {
        let all = || rows.clone().into_iter().map(|i| self.state(i, slot));
        let order = [
            Now::Recording,
            Now::Armed,
            Now::Playing,
            Now::Queued,
            Now::Stopping,
        ];
        let found = order.into_iter().find(|n| all().any(|s| s == *n));
        found.unwrap_or(Now::Idle)
    }
}

/// The rows of a project from top to bottom.
pub fn rows_of(s: &Session) -> Vec<Row> {
    let mine = s.outline(false).into_iter().map(|l| match l.row {
        folders::Row::Track(i) => Row::Track(i),
        folders::Row::Folder(k) => Row::Folder(k),
    });
    let own = |id: u16| s.folders.iter().all(|f| f.bus != id);
    let buses = s.routing.buses.iter().map(|b| b.id);
    mine.chain(buses.filter(|id| own(*id)).map(Row::Bus)).collect()
}
/// The numbers under which clips play: those of a folder's tracks and its bus,
/// or of all tracks and buses.
pub fn numbers(s: &Session, folder: Option<u16>) -> Vec<usize> {
    let row = |id: u16| Rail::Bus(id).number();
    match folder {
        Some(id) => {
            let bus = s.folder(id).map(|f| f.bus).filter(|b| *b != 0);
            s.folder_tracks(id).chain(bus.map(row)).collect()
        }
        None => {
            let buses = s.routing.buses.iter().filter(|b| !b.sweeps.is_empty());
            (0..s.tracks.len()).chain(buses.map(|b| row(b.id))).collect()
        }
    }
}

impl Studio {
    /// Rows of the grid from top to bottom.
    pub fn grid_rows(&self) -> Vec<Row> {
        rows_of(&self.now.session)
    }
    /// The row with the focus. None while whole scenes have it.
    pub(super) fn grid_row(&self) -> Option<usize> {
        let s = &self.now.session;
        let wanted = match (self.live.head, self.live.folder, self.live.bus) {
            (true, None, None) => return None,
            (true, None, Some(id)) => Row::Bus(id),
            (true, Some(id), _) => Row::Folder(s.folders.iter().position(|f| f.id == id)?),
            (false, ..) => Row::Track(self.now.track),
        };
        self.grid_rows().iter().position(|row| *row == wanted)
    }
    /// Keep the focus on a row that is there. In a folded folder, that is the
    /// row of the folder.
    pub(super) fn grid_settle(&mut self) {
        if !self.live.head {
            self.live.bus = None;
        }
        if self.live.bus.is_some() && self.grid_row().is_none() {
            // Without it, its scene must not become a whole one.
            (self.live.head, self.live.bus) = (false, None);
        }
        let s = &self.now.session;
        if s.folders.is_empty() && self.live.folder.is_none() {
            return;
        }
        let lost = match self.live.folder {
            Some(id) if s.folder(id).is_some() => {
                // Another folder around it may be folded.
                (self.live.head && self.grid_row().is_none())
                    .then(|| s.folder(id).map_or(0, |f| f.parent))
            }
            Some(_) => {
                // Without it, its scene must not become a whole one.
                (self.live.head, self.live.folder) = (false, None);
                None
            }
            None => {
                let hidden = !self.live.head && self.grid_row().is_none();
                let own = s.tracks.get(self.now.track).map_or(0, |t| t.lane.folder);
                hidden.then_some(own)
            }
        };
        if let Some(id) = lost {
            let s = &self.now.session;
            let path = s.folder_path(id);
            let folded = |id: &&u16| s.folder(**id).is_some_and(|f| f.folded);
            if let Some(&id) = path.iter().find(folded) {
                self.live.look(Some(id), None);
            }
        }
        if !self.live.head {
            self.live.folder = None;
        }
    }
    /// The folder with the focus in the grid, if the keys go there.
    pub(in crate::studio) fn group_here(&self) -> Option<u16> {
        let here = self.grid_ready() && !self.arrange.focus && self.live.head;
        self.live.folder.filter(|_| here)
    }
    /// Tracks that a key of a scene with the focus is for.
    pub(in crate::studio) fn grid_tracks(&self) -> Range<usize> {
        let s = &self.now.session;
        match self.live.folder {
            Some(id) => s.folder_tracks(id),
            None => 0..s.tracks.len(),
        }
    }
    pub(in crate::studio) fn group_focus(&mut self, id: u16, slot: usize) {
        self.live.look(Some(id), None);
        (self.live.slot, self.live.chip) = (slot, None);
        self.grid_reveal();
    }
    fn grid_go(&mut self, row: Row) {
        let j = self.live.slot;
        match row {
            Row::Track(i) => self.grid_focus(i, j),
            Row::Folder(k) => self.group_focus(self.now.session.folders[k].id, j),
            Row::Bus(id) => self.bus_focus(id, j),
        }
    }
    /// The row below or above. Whole scenes come before the first one.
    pub(super) fn grid_walk(&mut self, d: i32) {
        let rows = self.grid_rows();
        let at = self.grid_row();
        let to = match at {
            None if d > 0 => Some(0),
            None => None,
            Some(r) => usize::try_from(r as i64 + d as i64).ok(),
        };
        match to {
            Some(r) => self.grid_go(rows[r.min(rows.len() - 1)]),
            None => {
                self.live.look(None, None);
                self.grid_reveal();
            }
        }
    }
    /// The track of a row above or below, past folders and what they hide.
    pub(super) fn grid_beside(&self, i: usize, d: i32) -> Option<usize> {
        let rows = self.grid_rows();
        let tracks: Vec<usize> = rows
            .iter()
            .filter_map(|row| match row {
                Row::Track(i) => Some(*i),
                _ => None,
            })
            .collect();
        let at = tracks.iter().position(|k| *k == i)? as i64 + d as i64;
        usize::try_from(at)
            .ok()
            .and_then(|at| tracks.get(at).copied())
    }
    /// Many rows at once, which never ends on whole scenes.
    pub(super) fn grid_leap(&mut self, d: i32) {
        let rows = self.grid_rows();
        let own = Row::Track(self.now.track);
        let at = self.grid_row();
        let at = at.or_else(|| rows.iter().position(|row| *row == own));
        let to = at.unwrap_or(0) as i64 + d as i64;
        self.grid_go(rows[to.clamp(0, rows.len() as i64 - 1) as usize]);
    }

    // ------------------------------------------------------- what they do

    /// The tracks of a folder, which has some.
    pub(super) fn group_own(&self, id: u16) -> Result<Range<usize>> {
        let s = &self.now.session;
        ensure!(s.folder(id).is_some(), "This folder is gone");
        let tracks = s.folder_tracks(id);
        ensure!(!tracks.is_empty(), "This folder is empty");
        Ok(tracks)
    }
    fn group_name(&self, id: u16) -> String {
        let f = self.now.session.folder(id);
        f.map_or(String::new(), |f| f.name.clone())
    }
    pub(super) fn group_filled(&self, id: u16, slot: usize) -> usize {
        let s = &self.now.session;
        let own = s.folder_tracks(id).filter(|i| !s.slot_free(*i, slot));
        own.count() + usize::from(self.group_sweep(id, slot).is_some())
    }
    /// The bus of a folder, if it has one.
    pub(in crate::studio) fn group_bus(&self, id: u16) -> Option<u16> {
        let bus = self.now.session.folder(id)?.bus;
        (bus != 0).then_some(bus)
    }
    /// The automation that its bus has in a scene.
    fn group_sweep(&self, id: u16, slot: usize) -> Option<&Sweep> {
        let bus = self.group_bus(id)?;
        self.now.session.sweep(Rail::Bus(bus), slot)
    }
    /// Launch what a folder has in a scene, all at the same moment, or give its
    /// tracks back to the arrangement.
    pub(super) fn group_launch(&mut self, id: Option<u16>, slot: Option<usize>) -> Result<()> {
        let id = id.context("Choose a folder first")?;
        let tracks = self.group_own(id)?;
        if let Some(j) = slot {
            ensure!(self.group_filled(id, j) > 0, NONE);
        }
        let ends = (tracks.start, tracks.end - 1);
        let bus = self.group_bus(id);
        self.live.among = Some((ends, bus));
        let begun = self.live_start(slot.map(|j| (None, j)));
        // Only a transport that starts now has used it.
        self.live.among = None;
        let begun = begun?;
        for i in tracks {
            self.take_make_way(Some(i), slot)?;
        }
        if !begun {
            self.player()?.among(ends, bus, slot, false, self.live.second && slot.is_some())?;
        }
        let name = self.group_name(id);
        let what = match slot {
            Some(j) => {
                let way = if self.live.second { " the second way" } else { "" };
                format!("Launching scene {} of {name}{way}", j + 1)
            }
            None => format!("Returning the tracks of {name}"),
        };
        self.live_status(&what);
        Ok(())
    }
    fn group_busy(&self, id: u16) -> bool {
        let busy = |i| self.live.holds(i) || self.live.waits(i) || self.taking(i);
        numbers(&self.now.session, Some(id)).into_iter().any(busy)
    }
    pub(super) fn group_halt(&mut self, id: Option<u16>) -> Result<()> {
        let id = id.context("Choose a folder first")?;
        let tracks = self.group_own(id)?;
        let any = self.group_busy(id) && self.play.is_some();
        ensure!(any, "No launched clip to stop");
        let ends = (tracks.start, tracks.end - 1);
        for i in tracks {
            self.take_make_way(Some(i), None)?;
        }
        let bus = self.group_bus(id);
        self.player()?.among(ends, bus, None, true, false)?;
        let name = self.group_name(id);
        self.live_status(&format!("Stopping the tracks of {name}"));
        Ok(())
    }
    /// Write what a folder has in a scene into the arrangement of its tracks.
    pub(super) fn group_arrange(&mut self, id: u16, slot: usize, at: u64) -> Result<()> {
        ensure!(
            !self.live.running,
            "Stop the performance before changing the arrangement"
        );
        let tracks = self.group_own(id)?;
        ensure!(self.group_filled(id, slot) > 0, NONE);
        let mut end = at;
        let label = format!(
            "Scene {} of {} written into the arrangement",
            slot + 1,
            self.group_name(id)
        );
        let bus = self.group_bus(id).map(Rail::Bus);
        self.grid_change(&label, |s| {
            for i in tracks.clone() {
                if s.tracks[i].lane.slot(slot).is_some() {
                    end = end.max(s.arrange_slot(i, slot, at)?);
                }
            }
            for rail in tracks.map(Rail::Track).chain(bus) {
                if s.sweep(rail, slot).is_some_and(|x| !x.curves.is_empty()) {
                    end = end.max(s.arrange_sweep(rail, slot, at)?);
                }
            }
            Ok(())
        })?;
        self.arrange_refresh();
        self.cursor = end.min(self.now.session.end());
        Ok(())
    }
    /// Empty the slots of a folder in a scene.
    pub(super) fn group_clear(&mut self, id: u16, slot: usize) -> Result<()> {
        let tracks = self.group_own(id)?;
        let n = self.group_filled(id, slot);
        ensure!(n > 0, NONE);
        let label = format!("{} cleared", arrange::count(n, "slot"));
        let bus = self.group_bus(id).map(Rail::Bus);
        self.grid_change(&label, |s| {
            for i in tracks.clone() {
                if s.tracks[i].lane.slot(slot).is_some() {
                    s.put_slot(i, slot, None)?;
                }
            }
            for rail in tracks.map(Rail::Track).chain(bus) {
                if s.sweep(rail, slot).is_some() {
                    s.put_sweep(rail, slot, None)?;
                }
            }
            Ok(())
        })
    }
    /// A click on something of a folder. None if it is about something else.
    pub(super) fn group_do(&mut self, part: Part) -> Option<Result<()>> {
        let id = match part {
            Part::Group(id, _)
            | Part::GroupLabel(id)
            | Part::GroupFold(id)
            | Part::GroupStop(id)
            | Part::GroupBack(id) => id,
            _ => return None,
        };
        if self.now.session.folder(id).is_none() {
            return Some(Ok(()));
        }
        Some(match part {
            Part::Group(_, j) if j < self.now.session.scene_count() => {
                self.group_focus(id, j);
                match self.group_filled(id, j) {
                    0 => {
                        self.grid_say();
                        Ok(())
                    }
                    _ => self.group_launch(Some(id), Some(j)),
                }
            }
            Part::GroupLabel(_) => {
                self.group_focus(id, self.live.slot);
                self.grid_say();
                Ok(())
            }
            Part::GroupFold(_) => {
                let done = self.fold_toggle(id);
                self.grid_reveal();
                done
            }
            Part::GroupStop(_) => self.group_halt(Some(id)),
            Part::GroupBack(_) => self.group_launch(Some(id), None),
            _ => Ok(()),
        })
    }
    /// Why a key does nothing on a folder's scene. None where that is no other
    /// matter than with a whole one.
    pub(super) fn group_refusal(&self, id: u16, k: Key) -> Option<Option<&'static str>> {
        let j = self.live.slot;
        let empty = (self.group_filled(id, j) == 0).then_some(NONE);
        Some(match k {
            Key::Enter(false) | Key::Copy | Key::Cut | Key::Delete => empty,
            Key::Arrange => {
                let live = self.live.running;
                live.then_some("Stop the performance first").or(empty)
            }
            Key::Duplicate | Key::Carry(..) => Some(WHOLE),
            Key::Arm | Key::Pin => Some(ONE),
            Key::Stop(false) => {
                let any = self.group_busy(id) && self.play.is_some();
                (!any).then_some("No launched clip to stop")
            }
            _ => return None,
        })
    }
    pub(super) fn group_say(&self, id: u16, slot: usize) -> String {
        let name = self.group_name(id);
        let rows = numbers(&self.now.session, Some(id));
        let what = match self.live.state_of(rows, slot) {
            Now::Idle => arrange::count(self.group_filled(id, slot), "clip"),
            now => format!("{now:?}").to_lowercase(),
        };
        format!("{name}, scene {}: {what}", slot + 1)
    }
}
