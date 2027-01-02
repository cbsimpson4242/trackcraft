// SPDX-License-Identifier: GPL-3.0-or-later
//! Tracks and folders as rows of the arrangement: choosing several, grouping,
//! moving by pointer and keys, copying, colour and height. What this means for
//! the project is in `session/folders.rs` and `session/transfer.rs`.
use super::{
    arrange::{count, Carried, Copied, Drop, On},
    *,
};
use session::{
    catalog::usual::Kind,
    folders::{Place, Row, MAX_HUE},
    transfer::Tracks,
};

impl Studio {
    /// Chosen tracks, and the chosen folder. Either may be empty.
    pub(super) fn chosen(&self) -> (Vec<usize>, Vec<u16>) {
        if let Some(id) = self.arrange.folder {
            return (vec![], vec![id]);
        }
        if !self.arrange.tracks.is_empty() {
            return (self.arrange.tracks.clone(), vec![]);
        }
        let i = self.now.track;
        let here = (i < self.now.session.tracks.len()).then_some(i);
        (here.into_iter().collect(), vec![])
    }
    /// Every track that a change of the chosen rows reaches.
    pub(super) fn reached(&self) -> Vec<usize> {
        match self.chosen() {
            (tracks, folders) if folders.is_empty() => tracks,
            (_, folders) => self.now.session.folder_tracks(folders[0]).collect(),
        }
    }
    pub(super) fn pick_tracks(&mut self, mut tracks: Vec<usize>) {
        tracks.sort_unstable();
        tracks.dedup();
        if let Some(first) = tracks.first().copied() {
            if !tracks.contains(&self.now.track) {
                self.finish_write();
                self.envelope.mode = 0;
                (self.now.track, self.now.clip) = (first, 0);
            }
            self.status = said!("{count} selected", count = count(tracks.len(), "track"));
        }
        let a = &mut self.arrange;
        a.on = On::Tracks;
        a.folder = None;
        a.clips.clear();
        a.tracks = if tracks.len() > 1 { tracks } else { vec![] };
    }
    pub(super) fn pick_folder(&mut self, id: u16) {
        let Some(f) = self.now.session.folder(id) else {
            return;
        };
        self.status = said!("{name} selected", name = f.name);
        let a = &mut self.arrange;
        a.folder = Some(id);
        a.on = On::Tracks;
        a.clips.clear();
        a.tracks.clear();
    }
    /// The row with the focus.
    pub(super) fn focus_row(&self) -> Row {
        let s = &self.now.session;
        let id = self.arrange.folder;
        match id.and_then(|id| s.folders.iter().position(|f| f.id == id)) {
            Some(k) => Row::Folder(k),
            None => Row::Track(self.now.track),
        }
    }
    /// Select the row below or above, and keep the others with `more`.
    pub(super) fn step_row(&mut self, d: i32, more: bool) -> Result<()> {
        self.release()?;
        self.arrange_refresh();
        ensure!(!self.arrange.rows.is_empty(), commands::NO_TRACKS);
        let last = self.arrange.rows.len() as i64 - 1;
        let at = self.row_of(self.focus_row());
        let to = at.map_or(0, |at| (at as i64 + d as i64).clamp(0, last)) as usize;
        let row = self.arrange.rows[to].row;
        if !more {
            self.arrange.tracks.clear();
            match row {
                Row::Track(i) => {
                    self.arrange.folder = None;
                    if i != self.now.track {
                        self.action(Select(i))?;
                    }
                    self.arrange.clips.clear();
                    self.arrange.on = On::Tracks;
                    let name = &self.now.session.tracks[i].lane.name;
                    self.status = said!("Track {number} selected   •   {name}", number = i + 1, name);
                }
                Row::Folder(k) => self.pick_folder(self.now.session.folders[k].id),
            }
        } else if let Row::Track(i) = row {
            if self.arrange.on == On::Time && self.arrange.range.is_some() {
                // The marked time spreads over more tracks.
                let mut lanes = self.arrange.lanes.clone().unwrap_or(vec![self.now.track]);
                lanes.push(i);
                lanes.sort_unstable();
                lanes.dedup();
                self.now.track = i;
                self.now.clip = 0;
                self.status = said!("Time marked on {count}", count = count(lanes.len(), "track"));
                self.arrange.mark_on(Some(lanes));
            } else {
                let mut tracks = self.chosen().0;
                tracks.push(i);
                self.pick_tracks(tracks);
                (self.now.track, self.now.clip) = (i, 0);
            }
        }
        self.reveal_row(row);
        Ok(())
    }
    pub(super) fn fold_toggle(&mut self, id: u16) -> Result<()> {
        let s = &mut self.now.session;
        let f = s.folder_mut(id).context("Select a folder first")?;
        f.folded = !f.folded;
        let (on, name) = (f.folded, f.name.clone());
        if on && s.in_folder(self.now.track, id) {
            // What cannot be seen any more should not be edited either.
            self.pick_folder(id);
        }
        self.arrange_refresh();
        self.status = said!("{name} {what}", name, what = if on { "folded" } else { "unfolded" });
        Ok(())
    }
    /// Fold or unfold the chosen folder, or the one around the chosen track.
    pub fn fold_here(&mut self) -> Result<()> {
        let id = match self.group_here().or(self.arrange.folder) {
            Some(id) => id,
            None => {
                let t = self.now.session.tracks.get(self.now.track);
                t.map_or(0, |t| t.lane.folder)
            }
        };
        ensure!(id != 0, "Select a folder first");
        self.fold_toggle(id)?;
        self.pick_folder(id);
        Ok(())
    }
    pub fn fold_all(&mut self) -> Result<()> {
        let all = &mut self.now.session.folders;
        ensure!(!all.is_empty(), "There are no folders yet");
        let on = all.iter().any(|f| !f.folded);
        all.iter_mut().for_each(|f| f.folded = on);
        self.arrange_refresh();
        let words = if on { "folded" } else { "unfolded" };
        self.status = said!("All folders {words}", words);
        Ok(())
    }
    /// Put the chosen tracks into a new folder. A chosen folder goes into one.
    pub fn group_tracks(&mut self) -> Result<()> {
        let (tracks, folders) = self.chosen();
        let n = self.now.session.folders.len() + 1;
        let name = told!("Folder {n}", n);
        let like = self.usual_piece(Kind::Folder).ok().flatten();
        let id = self.arrange_change("Group tracks", |s| match folders.first() {
            Some(inner) => {
                let f = s.folder(*inner).context("Select a track first")?;
                let place = Place {
                    folder: f.parent,
                    index: s.folder_tracks(*inner).start,
                };
                let id = s.add_folder(&name, place)?;
                let index = place.index;
                s.move_folder(*inner, Place { folder: id, index })?;
                Ok(id)
            }
            None => {
                let Some(like) = &like else {
                    return Ok(s.fold_tracks(&tracks, &name)?.0);
                };
                // What was grouped goes behind the tracks that a new folder has.
                let first = tracks.iter().min().context("Select a track first")?;
                let place = Place {
                    folder: s.tracks[*first].lane.folder,
                    index: *first,
                };
                let new = s.begin(Kind::Folder, Some(like), place)?;
                let id = new.folder.context("No folder was made")?;
                let n = new.tracks.len();
                let tracks: Vec<usize> = tracks
                    .iter()
                    .map(|i| if *i >= new.tracks.start { i + n } else { *i })
                    .collect();
                let index = s.folder_tracks(id).end;
                s.move_tracks(&tracks, Place { folder: id, index })?;
                Ok(id)
            }
        })?;
        self.pick_folder(id);
        if self.now.session.folder(id).is_some_and(|f| f.bus == 0) {
            self.status = say("Grouped without a bus, as all buses are in use").into();
        }
        self.reveal_row(self.focus_row());
        Ok(())
    }
    fn some_folder(&self) -> Result<u16> {
        let own = self.now.session.tracks.get(self.now.track);
        let own = own.map(|t| t.lane.folder).filter(|id| *id != 0);
        self.arrange.folder.or(own).context("Select a folder first")
    }
    pub fn ungroup_tracks(&mut self) -> Result<()> {
        let id = self.some_folder()?;
        let tracks: Vec<usize> = self.now.session.folder_tracks(id).collect();
        self.arrange_change("Remove folder, keep tracks", |s| s.unfold(id))?;
        self.arrange.folder = None;
        self.pick_tracks(tracks);
        Ok(())
    }
    /// Give the chosen folder a bus, or take it away.
    pub fn folder_bus(&mut self) -> Result<()> {
        let id = self.some_folder()?;
        let has = self.now.session.folder(id).is_some_and(|f| f.bus != 0);
        let label = if has {
            "Folder without bus"
        } else {
            "Folder with bus"
        };
        self.arrange_change(label, |s| if has { s.take_bus(id) } else { s.give_bus(id) })
    }
    pub(super) fn folder_name(&mut self, id: u16, name: &str) -> Result<()> {
        ensure!(!name.is_empty(), "Type a name first");
        self.arrange_mark("Rename folder", |s| {
            let f = s.folder_mut(id).context("This folder is gone")?;
            f.name = name.into();
            let bus = f.bus;
            if let Some(b) = s.routing.buses.iter_mut().find(|b| b.id == bus) {
                b.name = name.into();
            }
            Ok(())
        })
    }
    pub(super) fn bus_name(&mut self, id: u16, name: &str) -> Result<()> {
        ensure!(!name.is_empty(), "Type a name first");
        self.arrange_mark("Rename bus", |s| {
            let b = s.routing.buses.iter_mut().find(|b| b.id == id);
            b.context("This bus is gone")?.name = name.into();
            Ok(())
        })
    }
    /// Rename whatever has the focus: a folder, or the track.
    pub fn rename_row(&mut self) -> Result<()> {
        match self
            .arrange
            .folder
            .and_then(|id| self.now.session.folder(id))
        {
            Some(f) => {
                let (id, name) = (f.id, f.name.clone());
                self.enter(entry::What::Folder(id), "Name of this folder", name, "");
                Ok(())
            }
            None => self.track_name_open(),
        }
    }

    // --------------------------------------------------------------- moving

    /// Where a row would go if it were dropped at a height below the first.
    pub(super) fn drop_at(&self, what: Row, y: f32) -> Option<Drop> {
        let s = &self.now.session;
        let a = &self.arrange;
        let count = s.tracks.len();
        let moving = |row: Row| -> bool {
            let many = a.tracks.len() > 1;
            match (what, row) {
                (Row::Track(i), Row::Track(j)) => {
                    i == j || many && a.tracks.contains(&i) && a.tracks.contains(&j)
                }
                (Row::Folder(k), Row::Track(j)) => s.in_folder(j, s.folders[k].id),
                (Row::Folder(k), Row::Folder(l)) => {
                    s.folder_path(s.folders[l].id).contains(&s.folders[k].id)
                }
                _ => false,
            }
        };
        let bottom: f32 = a.heights.iter().sum();
        let root = Drop {
            y: bottom,
            into: None,
            depth: 0,
            place: Place {
                folder: 0,
                index: count,
            },
        };
        let Some(at) = a.row_at(y.max(0.)) else {
            return Some(root);
        };
        let line = a.rows[at];
        if moving(line.row) {
            return None;
        }
        let (top, h) = (a.above(at), a.heights[at]);
        let part = ((y.max(0.) - top) / h).clamp(0., 1.);
        Some(match line.row {
            Row::Track(i) => {
                let folder = s.tracks[i].lane.folder;
                let low = part >= 0.5;
                Drop {
                    y: top + if low { h } else { 0. },
                    into: None,
                    depth: line.depth,
                    place: Place {
                        folder,
                        index: i + usize::from(low),
                    },
                }
            }
            Row::Folder(k) => {
                let f = &s.folders[k];
                let inside = s.folder_tracks(f.id);
                let open = !f.folded && !inside.is_empty();
                match part {
                    p if p < 0.25 => Drop {
                        y: top,
                        into: None,
                        depth: line.depth,
                        place: Place {
                            folder: f.parent,
                            index: inside.start,
                        },
                    },
                    p if p > 0.75 && !open => Drop {
                        y: top + h,
                        into: None,
                        depth: line.depth,
                        place: Place {
                            folder: f.parent,
                            index: inside.end,
                        },
                    },
                    _ => Drop {
                        y: top + h,
                        into: Some(at),
                        depth: line.depth + 1,
                        place: Place {
                            folder: f.id,
                            // Into a folded one at its end, else where the
                            // pointer is.
                            index: if open { inside.start } else { inside.end },
                        },
                    },
                }
            }
        })
    }
    /// Move a row, or all chosen tracks if it is one of them.
    pub(super) fn move_rows(&mut self, what: Row, to: Place) -> Result<()> {
        let s = &self.now.session;
        let tracks = match what {
            Row::Track(i) if self.arrange.tracks.contains(&i) => self.arrange.tracks.clone(),
            Row::Track(i) => vec![i],
            Row::Folder(_) => vec![],
        };
        let folder = match what {
            Row::Folder(k) => Some(s.folders.get(k).context("This folder is gone")?.id),
            _ => None,
        };
        let here = self.now.track;
        let label = match folder {
            Some(_) => say("Move folder").to_string(),
            None => told!("Move {count}", count = count(tracks.len(), "track")),
        };
        let map = self.arrange_change(&label, |s| match folder {
            Some(id) => s.move_folder(id, to),
            None => s.move_tracks(&tracks, to),
        })?;
        // The change has followed the tracks by their looks. This is exact.
        self.now.track = map.get(here).copied().unwrap_or(0);
        self.now.clip = 0;
        if folder.is_none() {
            self.pick_tracks(tracks.iter().map(|i| map[*i]).collect());
            self.status = said!("{label}   •   Ctrl+Z to undo", label);
        }
        self.reveal_row(self.focus_row());
        Ok(())
    }
    /// Move the chosen rows one place up or down, into and out of folders.
    pub fn move_chosen(&mut self, d: i32) -> Result<()> {
        self.editable()?;
        let to = self.next_place(d).map_err(|why| anyhow!(why))?;
        self.move_rows(self.focus_row(), to)
    }
    /// Where the chosen rows would go, or why they cannot.
    pub(super) fn next_place(&self, d: i32) -> std::result::Result<Place, &'static str> {
        let s = &self.now.session;
        let what = self.focus_row();
        let rows = s.outline(false);
        let own = |row: Row| match (what, row) {
            (Row::Track(i), Row::Track(j)) => i == j || self.arrange.tracks.contains(&j),
            (Row::Folder(k), Row::Track(j)) => s.in_folder(j, s.folders[k].id),
            (Row::Folder(k), Row::Folder(l)) => {
                s.folder_path(s.folders[l].id).contains(&s.folders[k].id)
            }
            _ => false,
        };
        let first = rows.iter().position(|l| own(l.row));
        let last = rows.iter().rposition(|l| own(l.row));
        let (first, last) = first.zip(last).ok_or("Select a track first")?;
        let around = match what {
            Row::Track(i) => s.tracks[i].lane.folder,
            Row::Folder(k) => s.folders[k].parent,
        };
        let after = |id: u16| Place {
            folder: s.folder(id).map_or(0, |f| f.parent),
            index: s.folder_tracks(id).end,
        };
        Ok(if d < 0 {
            let above = first.checked_sub(1).ok_or("Already at the top")?;
            match rows[above].row {
                Row::Folder(k) => {
                    let f = &s.folders[k];
                    let inside = s.folder_tracks(f.id);
                    // Out of the folder it was first in, or past a folded one.
                    let empty = inside.is_empty() && !f.folded && f.id != around;
                    match empty {
                        true => Place {
                            folder: f.id,
                            index: inside.start,
                        },
                        false => Place {
                            folder: f.parent,
                            index: inside.start,
                        },
                    }
                }
                Row::Track(i) => {
                    let folder = s.tracks[i].lane.folder;
                    let level = s.folder_path(around).len();
                    match s.folder_path(folder).get(level) {
                        // The end of the folder above. Go in there first.
                        Some(inner) => Place {
                            folder: *inner,
                            index: i + 1,
                        },
                        None => Place { folder, index: i },
                    }
                }
            }
        } else {
            let below = rows.get(last + 1).map(|l| l.row);
            let sibling = match below {
                None => false,
                Some(Row::Track(i)) => s.tracks[i].lane.folder == around,
                Some(Row::Folder(k)) => s.folders[k].parent == around,
            };
            match below {
                _ if !sibling && around != 0 => after(around),
                None | Some(_) if !sibling => return Err("Already at the end"),
                Some(Row::Track(i)) => Place {
                    folder: around,
                    index: i + 1,
                },
                Some(Row::Folder(k)) => {
                    let f = &s.folders[k];
                    let inside = s.folder_tracks(f.id);
                    match f.folded {
                        true => after(f.id),
                        false => Place {
                            folder: f.id,
                            index: inside.start,
                        },
                    }
                }
                None => return Err("Already at the end"),
            }
        })
    }

    // -------------------------------------------------------------- editing

    pub fn delete_tracks(&mut self) -> Result<()> {
        let (tracks, folders) = self.chosen();
        let reached = self.reached();
        let what = match folders.first() {
            Some(id) => {
                let f = self
                    .now
                    .session
                    .folder(*id)
                    .context("Select a track first")?;
                told!("folder {name} with {count}", name = f.name, count = count(reached.len(), "track"))
            }
            None if tracks.len() == 1 => self.now.session.tracks[tracks[0]].lane.name.clone(),
            None => count(tracks.len(), "track"),
        };
        let first = reached.first().copied().unwrap_or(0);
        self.arrange_change(&told!("Delete {what}", what), |s| {
            s.remove_rows(&tracks, &folders)
        })?;
        let left = self.now.session.tracks.len();
        self.arrange.folder = None;
        self.arrange.tracks.clear();
        (self.now.track, self.now.clip) = (first.min(left.saturating_sub(1)), 0);
        if left == 0 {
            self.pause()?;
            self.cursor = 0;
        }
        self.arrange.on = On::Tracks;
        self.reveal_row(self.focus_row());
        Ok(())
    }
    pub fn duplicate_tracks(&mut self) -> Result<()> {
        let (tracks, folders) = self.chosen();
        let n = self.reached().len();
        let label = match folders.is_empty() {
            true => told!("Duplicate {count}", count = count(n, "track")),
            false => say("Duplicate folder").into(),
        };
        let folder = folders.first().copied();
        let at = self.arrange_change(&label, |s| s.duplicate_rows(&tracks, folder))?;
        if folder.is_some() {
            let s = &self.now.session;
            // The copy is the outermost new folder around the new tracks.
            let new = s
                .folders
                .iter()
                .filter(|f| s.folder_tracks(f.id).start == at);
            let new = new.min_by_key(|f| s.folder_path(f.id).len()).map(|f| f.id);
            if let Some(id) = new {
                self.pick_folder(id);
            }
        } else {
            (self.now.track, self.now.clip) = (at, 0);
            self.pick_tracks((at..at + n).collect());
        }
        self.reveal_row(self.focus_row());
        self.status = said!("{label}   •   Ctrl+Z to undo", label);
        Ok(())
    }
    pub fn copy_tracks(&mut self) -> Result<()> {
        let (tracks, folders) = self.chosen();
        let lifted = self.now.session.lift_tracks(&tracks, &folders)?;
        self.status = said!(
            "{count} copied with everything on it",
            count = count(lifted.tracks.len(), "track")
        );
        self.copied_from_here(Copied::Tracks(lifted));
        Ok(())
    }
    pub fn paste_copied_tracks(&mut self) -> Result<()> {
        match self.shelf.copied.clone() {
            Some((home, Copied::Tracks(t))) => self.paste_tracks(&t, home == self.key),
            _ => bail!("Copy a track first"),
        }
    }
    /// Below the row with the focus, in the same folder.
    pub(super) fn paste_tracks(&mut self, what: &Tracks, home: bool) -> Result<()> {
        let place = self.below_focus();
        let n = what.tracks.len();
        let label = told!("Paste {count}", count = count(n, "track"));
        let (at, lost) = self.arrange_change(&label, |s| s.drop_tracks(what, place, home))?;
        self.arrange.folder = None;
        (self.now.track, self.now.clip) = (at, 0);
        self.pick_tracks((at..at + n).collect());
        self.reveal_row(Row::Track(at + n - 1));
        self.status = match lost.is_empty() {
            true => said!("{label}   •   Ctrl+Z to undo", label),
            false => said!("{label}   •   Left behind: {lost}", label, lost = lost.join(", ")),
        };
        Ok(())
    }
    /// Everything that shapes the sound of the selected track, for another one.
    pub fn copy_devices(&mut self) -> Result<()> {
        let t = self.now.session.tracks.get(self.now.track);
        let all = Carried::of(&t.context(commands::NO_TRACKS)?.lane).named(&self.now.session);
        ensure!(all.count() > 0, "This track has no devices");
        self.status = said!("{count} copied", count = count(all.count(), "device"));
        self.copied_from_here(Copied::Devices(Box::new(all)));
        Ok(())
    }
    pub fn paste_copied_devices(&mut self) -> Result<()> {
        match self.shelf.copied.clone() {
            Some((from, Copied::Devices(list))) => self.paste_devices(&list, from == self.key),
            _ => bail!("Copy devices first"),
        }
    }
    /// After the devices that are there.
    pub(super) fn paste_devices(&mut self, new: &Carried, home: bool) -> Result<()> {
        let tracks = self.reached();
        ensure!(!tracks.is_empty(), "Select a track first");
        let label = told!("Paste {count}", count = count(new.count(), "device"));
        let lost = self.arrange_change(&label, |s| {
            if home {
                let mut lost = vec![];
                for i in tracks {
                    lost = new.put(&mut s.tracks[i].lane)?;
                }
                return Ok(lost);
            }
            let new = new.abroad(s)?;
            let mut lost: Vec<String> = vec![];
            for i in tracks {
                let own = new.put(&mut s.tracks[i].lane)?;
                let ring = s.unring(audio::automation::Owner::Track(i)).into_iter();
                let ring = ring.map(|n| told!("the source {n}, which would feed back", n));
                for text in own.into_iter().chain(ring) {
                    if !lost.contains(&text) {
                        lost.push(text);
                    }
                }
            }
            Ok(lost)
        })?;
        if !lost.is_empty() {
            self.status = said!("{label}   •   Left behind: {lost}", label, lost = lost.join(", "));
        }
        Ok(())
    }
    /// The next colour for the chosen tracks, or for the folder.
    pub fn track_color(&mut self, d: i32) -> Result<()> {
        let (tracks, folders) = self.chosen();
        let s = &self.now.session;
        let now = match folders.first() {
            Some(id) => s.folder(*id).map_or(0, |f| f.look.color),
            None => {
                let i = *tracks.first().context("Select a track first")?;
                s.tracks[i].lane.look.color
            }
        };
        let next = (now as i32 + d).rem_euclid(MAX_HUE as i32 + 1) as u8;
        self.set_color(next)
    }
    pub(super) fn set_color(&mut self, color: u8) -> Result<()> {
        let (tracks, folders) = self.chosen();
        self.arrange_mark("Track color", |s| {
            for i in tracks {
                s.tracks[i].lane.look.color = color;
            }
            for id in folders {
                s.folder_mut(id).context("This folder is gone")?.look.color = color;
            }
            Ok(())
        })
    }
    pub fn track_height(&mut self, d: i32) -> Result<()> {
        let (tracks, folders) = self.chosen();
        ensure!(
            !tracks.is_empty() || !folders.is_empty(),
            "Select a track first"
        );
        self.arrange_mark("Track height", |s| {
            for i in tracks {
                s.tracks[i].lane.look.step_height(d);
            }
            for id in folders {
                s.folder_mut(id)
                    .context("This folder is gone")?
                    .look
                    .step_height(d);
            }
            Ok(())
        })?;
        self.reveal_row(self.focus_row());
        Ok(())
    }
    pub fn filter_tracks(&mut self) -> Result<()> {
        ensure!(!self.now.session.tracks.is_empty(), commands::NO_TRACKS);
        self.release()?;
        let text = self.arrange.filter.clone();
        let note = "Only tracks and folders with this in their name are shown";
        self.enter(entry::What::Filter, "Show tracks named", text, note);
        Ok(())
    }
}

#[cfg(test)]
#[path = "arrange_tests.rs"]
mod tests;
