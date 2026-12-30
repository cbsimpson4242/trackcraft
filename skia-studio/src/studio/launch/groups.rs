// SPDX-License-Identifier: GPL-3.0-or-later
//! Folders in the grid of the launcher. The row of one has a key for every
//! scene, which is for the tracks in the folder and no others. The rows are
//! those of the arrangement, so a folded folder hides its tracks here as well.
//!
//! The focus on such a key is that of a scene with `Live::folder` set. What is
//! about a scene as such, its name and what follows it, stays with the scene.
use super::*;
use session::folders::{Line, Row};
use std::ops::Range;

pub(super) const WHOLE: &str = "Choose a slot or a whole scene for this";
pub(super) const ONE: &str = "Choose one track of this folder first";
pub(super) const NONE: &str = "This folder has no clip in this scene";

impl Live {
    /// What the tracks of a folder do about a scene: that of any of them, the
    /// most lively first.
    pub fn state_of(&self, tracks: Range<usize>, slot: usize) -> Now {
        let all = || tracks.clone().map(|i| self.state(i, slot));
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

impl Studio {
    /// Rows of the grid from top to bottom.
    pub fn grid_rows(&self) -> Vec<Line> {
        self.now.session.outline(false)
    }
    /// The row with the focus. None while whole scenes have it.
    pub(super) fn grid_row(&self) -> Option<usize> {
        let s = &self.now.session;
        let wanted = match (self.live.head, self.live.folder) {
            (true, None) => return None,
            (true, Some(id)) => Row::Folder(s.folders.iter().position(|f| f.id == id)?),
            (false, _) => Row::Track(self.now.track),
        };
        self.grid_rows().iter().position(|l| l.row == wanted)
    }
    /// Keep the focus on a row that is there. In a folded folder, that is the
    /// row of the folder.
    pub(super) fn grid_settle(&mut self) {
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
                (self.live.head, self.live.folder) = (true, Some(id));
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
        (self.live.head, self.live.folder) = (true, Some(id));
        (self.live.slot, self.live.chip) = (slot, None);
        self.grid_reveal();
    }
    fn grid_go(&mut self, row: Row) {
        let j = self.live.slot;
        match row {
            Row::Track(i) => self.grid_focus(i, j),
            Row::Folder(k) => self.group_focus(self.now.session.folders[k].id, j),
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
            Some(r) => self.grid_go(rows[r.min(rows.len() - 1)].row),
            None => {
                (self.live.head, self.live.folder) = (true, None);
                self.grid_reveal();
            }
        }
    }
    /// The track of a row above or below, past folders and what they hide.
    pub(super) fn grid_beside(&self, i: usize, d: i32) -> Option<usize> {
        let rows = self.grid_rows();
        let tracks: Vec<usize> = rows
            .iter()
            .filter_map(|l| match l.row {
                Row::Track(i) => Some(i),
                Row::Folder(_) => None,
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
        let at = at.or_else(|| rows.iter().position(|l| l.row == own));
        let to = at.unwrap_or(0) as i64 + d as i64;
        self.grid_go(rows[to.clamp(0, rows.len() as i64 - 1) as usize].row);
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
    fn group_filled(&self, id: u16, slot: usize) -> usize {
        let s = &self.now.session;
        let own = &s.tracks[s.folder_tracks(id)];
        own.iter().filter(|t| t.lane.slot(slot).is_some()).count()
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
        self.live.among = Some(ends);
        let begun = self.live_start(slot.map(|j| (None, j)));
        // Only a transport that starts now has used it.
        self.live.among = None;
        let begun = begun?;
        for i in tracks {
            self.take_make_way(Some(i), slot)?;
        }
        if !begun {
            self.player()?.among(ends, slot, false)?;
        }
        let name = self.group_name(id);
        let what = match slot {
            Some(j) => format!("Launching scene {} of {name}", j + 1),
            None => format!("Returning the tracks of {name}"),
        };
        self.live_status(&what);
        Ok(())
    }
    fn group_busy(&self, tracks: Range<usize>) -> bool {
        let busy = |i| self.live.owns(i) || self.live.queued(i) || self.taking(i);
        tracks.into_iter().any(busy)
    }
    pub(super) fn group_halt(&mut self, id: Option<u16>) -> Result<()> {
        let id = id.context("Choose a folder first")?;
        let tracks = self.group_own(id)?;
        let any = self.group_busy(tracks.clone()) && self.play.is_some();
        ensure!(any, "No launched clip to stop");
        let ends = (tracks.start, tracks.end - 1);
        for i in tracks {
            self.take_make_way(Some(i), None)?;
        }
        self.player()?.among(ends, None, true)?;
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
        self.grid_change(&label, |s| {
            for i in tracks {
                if s.tracks[i].lane.slot(slot).is_some() {
                    end = end.max(s.arrange_slot(i, slot, at)?);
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
        self.grid_change(&label, |s| {
            for i in tracks {
                if s.tracks[i].lane.slot(slot).is_some() {
                    s.put_slot(i, slot, None)?;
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
                let any = self.group_busy(self.grid_tracks()) && self.play.is_some();
                (!any).then_some("No launched clip to stop")
            }
            _ => return None,
        })
    }
    pub(super) fn group_say(&self, id: u16, slot: usize) -> String {
        let name = self.group_name(id);
        let tracks = self.now.session.folder_tracks(id);
        let what = match self.live.state_of(tracks, slot) {
            Now::Idle => arrange::count(self.group_filled(id, slot), "clip"),
            now => format!("{now:?}").to_lowercase(),
        };
        format!("{name}, scene {}: {what}", slot + 1)
    }
}
