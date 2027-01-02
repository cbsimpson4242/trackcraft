// SPDX-License-Identifier: GPL-3.0-or-later
//! Folders of tracks, and the look of tracks. A track names the folder it lies
//! in, and a folder the one around it, so tracks may be added, removed and
//! moved by code that knows nothing of folders. `outline` turns this into rows.
//! Tracks of one folder always follow each other: `settle_folders` takes in
//! strangers that were put between them.
//!
//! A folder usually has a bus, which its tracks and inner folders feed. That
//! is ordinary routing: anything may be routed elsewhere, and only outputs
//! that follow the folder change when something moves in or out of it.
use super::*;
use crate::audio::{
    automation::Owner,
    routing::{self, Key, Output},
};
use std::{collections::HashSet, ops::Range};

mod tree;
pub use tree::Tree;

/// As many as there can be tracks, so each may lie in one of its own. Only the
/// first [`routing::MAX_BUSES`] can have a bus. No memory is taken for what a
/// project could have: a folder is an entry of a list.
pub const MAX_FOLDERS: usize = MAX_TRACKS;
/// How many folders may lie in each other, the innermost one included. Each
/// level is a step to the right in every list, and this many were possible when
/// a project could have no more folders than that.
pub const MAX_NESTED: usize = 128;
/// Colours a track or folder may choose. Zero goes by position, one to twelve
/// are those of clips, and the rest are the colours that positions give.
pub const MAX_HUE: u8 = launcher::MAX_COLOR + HUES;
/// How many colours tracks take turns with.
pub const HUES: u8 = 6;
const MAX_NAME: usize = 80;
/// Row heights in percent of the usual one.
pub const HEIGHTS: [u16; 7] = [50, 75, 100, 150, 200, 300, 400];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Look {
    pub color: u32,
    /// Percent of the usual row height. Zero stands for a hundred.
    pub height: u16,
}
impl Look {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
    pub fn valid(&self) -> bool {
        colors::valid(self.color, MAX_HUE) && (self.height == 0 || (50..=400).contains(&self.height))
    }
    pub fn percent(&self) -> u16 {
        if self.height == 0 {
            100
        } else {
            self.height
        }
    }
    pub fn set_percent(&mut self, percent: i32) {
        let p = percent.clamp(50, 400) as u16;
        self.height = if p == 100 { 0 } else { p };
    }
    /// The next of the fixed heights.
    pub fn step_height(&mut self, d: i32) {
        let now = self.percent();
        let at = if d > 0 {
            HEIGHTS.iter().find(|h| **h > now)
        } else {
            HEIGHTS.iter().rev().find(|h| **h < now)
        };
        if let Some(p) = at {
            self.set_percent(*p as i32);
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Folder {
    /// Unique and never zero.
    pub id: u16,
    pub name: String,
    /// The folder around this one, or zero.
    pub parent: u16,
    /// The bus its tracks feed, or zero.
    pub bus: u16,
    pub folded: bool,
    #[serde(skip_serializing_if = "Look::is_default")]
    pub look: Look,
    /// What part of the music is in it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stem: Option<stemtypes::Type>,
    /// Tracks before it. Only an empty folder needs this.
    pub at: usize,
    /// Pages of remote controls for what lies in it.
    #[serde(skip_serializing_if = "control::Book::is_empty")]
    pub remotes: control::Book,
}

/// One row of the arrangement, by position in `tracks` or `folders`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Row {
    Track(usize),
    Folder(usize),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Line {
    pub row: Row,
    /// Folders around it.
    pub depth: u8,
}
/// Where something is moved to: into a folder, or none with zero, ahead of
/// the track with this position now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub folder: u16,
    pub index: usize,
}

fn unused(id: &u16) -> bool {
    *id == 0
}
pub(super) fn no_folder(id: &u16) -> bool {
    unused(id)
}
fn short(name: &str) -> String {
    name.trim().chars().take(MAX_NAME).collect()
}

impl Session {
    pub fn folder(&self, id: u16) -> Option<&Folder> {
        self.folders.iter().find(|f| f.id == id)
    }
    pub fn folder_mut(&mut self, id: u16) -> Option<&mut Folder> {
        self.folders.iter_mut().find(|f| f.id == id)
    }
    /// The folders around `id`, itself included, from the outermost in.
    pub fn folder_path(&self, id: u16) -> Vec<u16> {
        let mut out = vec![];
        let mut at = id;
        while let Some(f) = self.folder(at).filter(|f| !out.contains(&f.id)) {
            out.push(f.id);
            at = f.parent;
        }
        out.reverse();
        out
    }
    pub fn in_folder(&self, track: usize, id: u16) -> bool {
        let own = self.tracks.get(track).map_or(0, |t| t.lane.folder);
        id != 0 && self.folder_path(own).contains(&id)
    }
    /// The tracks in a folder and in the folders inside it. Empty at its place
    /// if there are none.
    /// Who asks for more than one folder makes a [`Tree`].
    pub fn folder_tracks(&self, id: u16) -> Range<usize> {
        if id != 0 && self.folders.iter().any(|f| f.parent == id) {
            let tree = Tree::new(self);
            if let Some(k) = tree.index(id) {
                return tree.tracks(k);
            }
        }
        let own = self.folder(id);
        let here = |t: &Track| own.is_some() && t.lane.folder == id;
        match self.tracks.iter().position(here) {
            Some(a) => a..self.tracks.iter().rposition(here).unwrap_or(a) + 1,
            None => {
                let at = own.map_or(0, |f| f.at).min(self.tracks.len());
                at..at
            }
        }
    }
    /// Rows from top to bottom. What lies in folded folders is left out unless
    /// `all` is asked for.
    pub fn outline(&self, all: bool) -> Vec<Line> {
        if self.folders.is_empty() {
            let line = |i| Line {
                row: Row::Track(i),
                depth: 0,
            };
            return (0..self.tracks.len()).map(line).collect();
        }
        let tree = Tree::new(self);
        let mut children: Vec<Vec<usize>> = vec![vec![]; self.folders.len() + 1];
        for i in 0..self.tracks.len() {
            children[tree.of(i).map_or(0, |k| k + 1)].push(i);
        }
        let mut inner: Vec<Vec<usize>> = vec![vec![]; self.folders.len() + 1];
        for k in 0..self.folders.len() {
            inner[tree.around(k).map_or(0, |k| k + 1)].push(k);
        }
        // An empty folder may hold others that are not.
        let place = |k: usize| tree.first(k).unwrap_or(self.folders[k].at);
        let mut out = Vec::with_capacity(self.tracks.len() + self.folders.len());
        let mut stack: Vec<(Vec<Row>, u8)> = vec![];
        let level = |at: usize| {
            let mut rows: Vec<Row> = inner[at].iter().map(|&k| Row::Folder(k)).collect();
            rows.extend(children[at].iter().map(|&i| Row::Track(i)));
            // Last ones first, as they are taken from the end.
            rows.sort_by_key(|r| {
                std::cmp::Reverse(match *r {
                    Row::Folder(k) => (place(k), 0, k),
                    Row::Track(i) => (i, 1, i),
                })
            });
            rows
        };
        stack.push((level(0), 0));
        while let Some((rows, depth)) = stack.last_mut() {
            let depth = *depth;
            let Some(row) = rows.pop() else {
                stack.pop();
                continue;
            };
            out.push(Line { row, depth });
            if let Row::Folder(k) = row {
                if (all || !self.folders[k].folded) && stack.len() <= MAX_NESTED {
                    stack.push((level(k + 1), depth + 1));
                }
            }
        }
        out
    }
    /// The bus that whatever lies directly in this folder feeds.
    pub fn folder_output(&self, id: u16) -> Output {
        let mut at = id;
        for _ in 0..=self.folders.len() {
            match self.folder(at) {
                Some(f) if f.bus != 0 => return Output::Bus(f.bus),
                Some(f) => at = f.parent,
                None => break,
            }
        }
        Output::Master
    }
    pub(super) fn valid_folders(&self) -> bool {
        let tree = Tree::new(self);
        let buses: HashSet<u16> = self.routing.buses.iter().map(|b| b.id).collect();
        self.folders.len() <= MAX_FOLDERS
            && tree.sound()
            && self.folders.iter().all(|f| {
                f.id != 0
                    && f.name.chars().count() <= MAX_NAME
                    && f.look.valid()
                    && stemtypes::fits(&f.stem)
                    && (f.parent == 0 || tree.index(f.parent).is_some())
                    && (f.bus == 0 || buses.contains(&f.bus))
            })
            && self.tracks.iter().all(|t| {
                t.lane.look.valid()
                    && stemtypes::fits(&t.lane.stem)
                    && (t.lane.folder == 0 || tree.index(t.lane.folder).is_some())
            })
    }
    #[cfg(test)]
    pub fn check_folders(&self) -> bool {
        self.valid_folders()
    }
    /// Take tracks into the folder that surrounds them, and forget folders and
    /// buses that are gone. Never moves a track.
    pub fn settle_folders(&mut self) {
        if self.folders.is_empty() {
            for t in &mut self.tracks {
                t.lane.folder = 0;
            }
            return;
        }
        let buses: HashSet<u16> = self.routing.buses.iter().map(|b| b.id).collect();
        for f in &mut self.folders {
            if !buses.contains(&f.bus) {
                f.bus = 0;
            }
        }
        let mut tree = Tree::new(self);
        for i in 0..self.tracks.len() {
            if tree.of(i).is_none() {
                self.tracks[i].lane.folder = 0;
            }
        }
        // Outer folders first, so that inner ones win.
        let mut order: Vec<(usize, u16, usize)> =
            self.folders.iter().enumerate().map(|(k, f)| (tree.level(k), f.id, k)).collect();
        order.sort_unstable();
        for (_, id, k) in order {
            let range = tree.tracks(k);
            for i in range.clone() {
                if !tree.whole(k) && !tree.holds(k, i) {
                    let to = self.folder_output(id);
                    let old = self.folder_output(self.tracks[i].lane.folder);
                    let lane = &mut self.tracks[i].lane;
                    lane.folder = id;
                    if lane.routing.output == old {
                        lane.routing.output = to;
                    }
                }
            }
            self.folders[k].at = range.start;
            if !tree.whole(k) {
                tree = Tree::new(self);
            }
        }
    }
    fn free_folder(&self) -> u16 {
        let taken: HashSet<u16> = self.folders.iter().map(|f| f.id).collect();
        (1..=u16::MAX).find(|id| !taken.contains(id)).unwrap_or(0)
    }
    /// Whether `more` folders in each other can lie in this one.
    pub(super) fn fits_in(&self, folder: u16, more: usize) -> Result<()> {
        ensure!(
            self.folder_path(folder).len() + more <= MAX_NESTED,
            "Up to {MAX_NESTED} folders can lie in each other"
        );
        Ok(())
    }
    /// How many folders lie in each other from this one on, itself included.
    fn nested(&self, id: u16) -> usize {
        let inside = self.folders.iter().zip(Tree::new(self).marked(&[id]));
        let inside: Vec<Folder> = inside.filter(|f| f.1).map(|f| f.0.clone()).collect();
        deepest(&inside)
    }
    /// Give a folder a bus of its own, which everything in it that followed
    /// the surroundings now feeds.
    pub fn give_bus(&mut self, id: u16) -> Result<()> {
        let f = self.folder(id).context("Choose a folder")?;
        ensure!(f.bus == 0, "This folder has a bus already");
        let (name, parent) = (f.name.clone(), f.parent);
        let old = self.folder_output(id);
        let bus = self.routing.add(&name)?;
        let outer = self.folder_output(parent);
        if let Some(b) = self.routing.buses.last_mut() {
            b.output = outer;
        }
        for t in &mut self.tracks {
            if t.lane.folder == id && t.lane.routing.output == old {
                t.lane.routing.output = Output::Bus(bus);
            }
        }
        let inner: Vec<u16> = self
            .folders
            .iter()
            .filter(|f| f.parent == id && f.bus != 0)
            .map(|f| f.bus)
            .collect();
        for b in &mut self.routing.buses {
            if inner.contains(&b.id) && b.output == old {
                b.output = Output::Bus(bus);
            }
        }
        self.folder_mut(id).unwrap().bus = bus;
        routing::check(self)
    }
    /// Remove a folder's bus. What fed it feeds its former output.
    pub fn take_bus(&mut self, id: u16) -> Result<()> {
        let bus = self.folder(id).context("Choose a folder")?.bus;
        ensure!(bus != 0, "This folder has no bus");
        routing::remove_bus(self, bus)?;
        self.folder_mut(id).unwrap().bus = 0;
        Ok(())
    }
    /// Put tracks into a new folder at the place of the first one. Returns its
    /// identifier and where every track went.
    pub fn fold_tracks(&mut self, tracks: &[usize], name: &str) -> Result<(u16, Vec<usize>)> {
        ensure!(
            self.folders.len() < MAX_FOLDERS,
            "Up to {MAX_FOLDERS} folders"
        );
        let first = *tracks.iter().min().context("Select a track first")?;
        ensure!(
            tracks.iter().all(|i| *i < self.tracks.len()),
            "Select a track first"
        );
        // The innermost folder that holds all of them.
        let mut around = self.folder_path(self.tracks[first].lane.folder);
        around.retain(|id| tracks.iter().all(|i| self.in_folder(*i, *id)));
        let parent = around.last().copied().unwrap_or(0);
        self.fits_in(parent, 1)?;
        let id = self.free_folder();
        self.folders.push(Folder {
            id,
            name: short(name),
            parent,
            at: first,
            ..Folder::default()
        });
        if self.routing.buses.len() < routing::MAX_BUSES {
            self.give_bus(id)?;
        }
        let map = self.move_tracks(
            tracks,
            Place {
                folder: id,
                index: first,
            },
        )?;
        Ok((id, map))
    }
    /// An empty folder ahead of a track.
    pub fn add_folder(&mut self, name: &str, place: Place) -> Result<u16> {
        ensure!(
            self.folders.len() < MAX_FOLDERS,
            "Up to {MAX_FOLDERS} folders"
        );
        ensure!(
            place.folder == 0 || self.folder(place.folder).is_some(),
            "Choose a folder"
        );
        self.fits_in(place.folder, 1)?;
        let id = self.free_folder();
        self.folders.push(Folder {
            id,
            name: short(name),
            parent: place.folder,
            at: place.index.min(self.tracks.len()),
            ..Folder::default()
        });
        if self.routing.buses.len() < routing::MAX_BUSES {
            self.give_bus(id)?;
        }
        Ok(id)
    }
    /// The colours tracks have now, kept when their positions change.
    pub fn keep_colors(&mut self) {
        for (i, t) in self.tracks.iter_mut().enumerate() {
            if t.lane.look.color == 0 {
                t.lane.look.color = u32::from(launcher::MAX_COLOR) + 1 + (i % HUES as usize) as u32;
            }
        }
    }
    /// Reorder: `order` holds the present position of every track.
    fn arrange_tracks(&mut self, order: &[usize]) -> Vec<usize> {
        let mut map = vec![0; order.len()];
        for (new, old) in order.iter().enumerate() {
            map[*old] = new;
        }
        if order.windows(2).any(|w| w[0] > w[1]) {
            self.keep_colors();
            let mut old: Vec<Option<Track>> = self.tracks.drain(..).map(Some).collect();
            self.tracks = order.iter().filter_map(|i| old[*i].take()).collect();
        }
        map
    }
    /// Move tracks to a place, in the order they have now. Outputs that follow
    /// the folder follow the new one. Returns where every track went.
    pub fn move_tracks(&mut self, which: &[usize], to: Place) -> Result<Vec<usize>> {
        ensure!(
            to.folder == 0 || self.folder(to.folder).is_some(),
            "Choose a folder"
        );
        ensure!(
            which.iter().all(|i| *i < self.tracks.len()),
            "Select a track first"
        );
        let output = self.folder_output(to.folder);
        for &i in which {
            let old = self.folder_output(self.tracks[i].lane.folder);
            let lane = &mut self.tracks[i].lane;
            if lane.folder != to.folder {
                lane.folder = to.folder;
                if lane.routing.output == old {
                    lane.routing.output = output;
                }
            }
        }
        let moves: HashSet<usize> = which.iter().copied().collect();
        let stays = |i: &usize| !moves.contains(i);
        let at = to.index.min(self.tracks.len());
        let mut sorted = which.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        let order: Vec<usize> = (0..at)
            .filter(stays)
            .chain(sorted)
            .chain((at..self.tracks.len()).filter(stays))
            .collect();
        // Empty folders keep their neighbours.
        let mut left = vec![0];
        left.extend((0..self.tracks.len()).scan(0, |n, i| {
            *n += usize::from(stays(&i));
            Some(*n)
        }));
        let count = |n: usize| left[n.min(left.len() - 1)] + n.saturating_sub(left.len() - 1);
        let shift: Vec<usize> = self.folders.iter().map(|f| f.at).collect();
        let gone = self.arrange_tracks(&order);
        for (f, old) in self.folders.iter_mut().zip(shift) {
            let after = old > at || old == at && f.id != to.folder;
            f.at = count(old) + if after { which.len() } else { 0 };
        }
        self.settle_folders();
        routing::check(self)?;
        Ok(gone)
    }
    /// Move a whole folder. Returns where every track went.
    pub fn move_folder(&mut self, id: u16, to: Place) -> Result<Vec<usize>> {
        let f = self.folder(id).context("Choose a folder")?;
        let (bus, parent) = (f.bus, f.parent);
        ensure!(
            to.folder == 0 || self.folder(to.folder).is_some(),
            "Choose a folder"
        );
        ensure!(
            !self.folder_path(to.folder).contains(&id),
            "A folder cannot go into itself"
        );
        self.fits_in(to.folder, self.nested(id))?;
        let range = self.folder_tracks(id);
        let old = self.folder_output(id);
        let outer = self.folder_output(parent);
        self.folder_mut(id).unwrap().parent = to.folder;
        let new = self.folder_output(to.folder);
        if bus != 0 {
            let at = self.routing.index(bus).context("Missing bus")?;
            let b = &mut self.routing.buses[at];
            if b.output == outer {
                b.output = new;
            }
        } else {
            for i in range.clone() {
                let direct = self.folder_output(self.tracks[i].lane.folder) == new;
                let out = &mut self.tracks[i].lane.routing.output;
                if direct && *out == old {
                    *out = new;
                }
            }
        }
        let len = self.tracks.len();
        let at = to.index.min(len);
        let inside = |i: &usize| range.contains(i);
        let order: Vec<usize> = (0..at)
            .filter(|i| !inside(i))
            .chain(range.clone())
            .chain((at..len).filter(|i| !inside(i)))
            .collect();
        let map = self.arrange_tracks(&order);
        let before = at - (0..at).filter(inside).count();
        for (k, own) in Tree::new(self).marked(&[id]).into_iter().enumerate() {
            let old = self.folders[k].at;
            self.folders[k].at = if own {
                before + old.saturating_sub(range.start).min(range.len())
            } else {
                let old = old.min(len);
                let left = old - (old.min(range.end) - old.min(range.start));
                left + if left > before { range.len() } else { 0 }
            };
        }
        self.settle_folders();
        routing::check(self)?;
        Ok(map)
    }
    /// Take a folder away and leave its tracks where they are.
    pub fn unfold(&mut self, id: u16) -> Result<()> {
        let f = self.folder(id).context("Choose a folder")?;
        let (parent, bus) = (f.parent, f.bus);
        if bus != 0 {
            routing::remove_bus(self, bus)?;
        }
        for t in &mut self.tracks {
            if t.lane.folder == id {
                t.lane.folder = parent;
            }
        }
        for f in &mut self.folders {
            if f.parent == id {
                f.parent = parent;
            }
        }
        self.folders.retain(|f| f.id != id);
        self.settle_folders();
        Ok(())
    }
    /// Remove tracks, and folders with everything in them.
    pub fn remove_rows(&mut self, tracks: &[usize], folders: &[u16]) -> Result<()> {
        let tree = Tree::new(self);
        let away = tree.marked(folders);
        let mut gone: Vec<bool> =
            (0..self.tracks.len()).map(|i| tree.of(i).is_some_and(|k| away[k])).collect();
        for i in tracks {
            if let Some(g) = gone.get_mut(*i) {
                *g = true;
            }
        }
        let lost: Vec<(u16, u16)> = self
            .folders
            .iter()
            .zip(away)
            .filter(|(_, away)| *away)
            .map(|(f, _)| (f.id, f.bus))
            .collect();
        ensure!(
            gone.contains(&true) || !lost.is_empty(),
            "Select a track first"
        );
        if gone.contains(&true) {
            self.keep_colors();
        }
        let mut less = vec![0];
        less.extend(gone.iter().scan(0, |n, g| {
            *n += usize::from(*g);
            Some(*n)
        }));
        for f in &mut self.folders {
            f.at -= less[f.at.min(gone.len())].min(f.at);
        }
        let mut it = gone.iter();
        self.tracks.retain(|_| !it.next().unwrap());
        let away: HashSet<u16> = lost.iter().map(|l| l.0).collect();
        for (_, bus) in lost {
            if bus != 0 && self.routing.bus(bus).is_some() {
                routing::remove_bus(self, bus)?;
            }
        }
        self.folders.retain(|f| !away.contains(&f.id));
        self.settle_folders();
        Ok(())
    }
    /// Copies of tracks and folders right after the last of them, with
    /// everything on them. Returns the first new track.
    pub fn duplicate_rows(&mut self, tracks: &[usize], folder: Option<u16>) -> Result<usize> {
        let (which, at): (Vec<usize>, usize) = match folder {
            Some(id) => {
                let r = self.folder_tracks(id);
                (r.clone().collect(), r.end)
            }
            None => {
                let mut which = tracks.to_vec();
                which.sort_unstable();
                which.dedup();
                let at = which.last().context("Select a track first")? + 1;
                (which, at)
            }
        };
        ensure!(
            self.tracks.len() + which.len() <= MAX_TRACKS,
            "Track limit reached"
        );
        ensure!(
            which.iter().all(|i| *i < self.tracks.len()),
            "Select a track first"
        );
        self.keep_colors();
        let mut copies: Vec<Track> = which.iter().map(|i| self.tracks[*i].clone()).collect();
        // Keys that listen to a copied track follow its copy among copies, and
        // everything else goes on listening to the original.
        let mut ids: Vec<(u16, u16)> = vec![];
        // Whatever was taken for one copy is taken for the next one.
        let mut from = 1;
        let names = self.tracks.iter().map(|t| t.lane.name.as_str());
        let names: HashSet<&str> = names.collect();
        for c in &mut copies {
            c.lane.name = copy_name(&c.lane.name, |n| names.contains(n));
            let old = std::mem::take(&mut c.lane.routing.id);
            if old != 0 {
                let taken = |id: u16| {
                    self.tracks.iter().any(|t| {
                        t.lane.routing.id == id || t.lane.routing.dynamics.key == Key::Track(id)
                    }) || crate::audio::modulation::listened(self, id)
                        || ids.iter().any(|x| x.1 == id)
                        || self.is_heard(id)
                };
                let new = (from..=u16::MAX).find(|id| !taken(*id)).unwrap_or(0);
                from = new.max(from);
                c.lane.routing.id = new;
                ids.push((old, new));
            }
        }
        for c in &mut copies {
            if let Key::Track(id) = &mut c.lane.routing.dynamics.key {
                if let Some(x) = ids.iter().find(|x| x.0 == *id) {
                    *id = x.1;
                }
            }
            super::hosted::Renamed {
                track: &|id| ids.iter().find(|x| x.0 == id).map(|x| x.1),
                bus: &Some,
                home: true,
            }
            .lane(&mut c.lane);
            let copy = |id: u16| ids.iter().find(|x| x.0 == id).map_or(id, |x| x.1);
            c.lane.lanes_mut(&mut |l| {
                l.modular.relisten(copy);
                if let Some(q) = &mut l.sequence {
                    q.fx.relisten(copy);
                }
                l.modulation.repoint(Some, |id| Some(copy(id)));
            });
        }
        for f in &mut self.folders {
            if f.at >= at {
                f.at += copies.len();
            }
        }
        let count = copies.len();
        self.tracks.splice(at..at, copies);
        if let Some(id) = folder {
            self.copy_folders(id, at..at + count, &ids)?;
        }
        self.settle_folders();
        routing::check(self)?;
        Ok(at)
    }
    /// Folders and buses for copied tracks at `new`, as those of folder `id`.
    /// `ids` are the old and new numbers of the tracks.
    fn copy_folders(&mut self, id: u16, new: Range<usize>, names: &[(u16, u16)]) -> Result<()> {
        let inside: Vec<Folder> = self
            .folders
            .iter()
            .zip(Tree::new(self).marked(&[id]))
            .filter(|(_, inside)| *inside)
            .map(|(f, _)| f.clone())
            .collect();
        ensure!(
            self.folders.len() + inside.len() <= MAX_FOLDERS,
            "Up to {MAX_FOLDERS} folders"
        );
        let mut ids = vec![];
        let mut buses = vec![];
        for f in &inside {
            let mut next = Folder {
                id: self.free_folder(),
                ..f.clone()
            };
            if f.id == id {
                next.name = copy_name(&f.name, |n| self.folders.iter().any(|x| x.name == n));
            }
            if let Some(old) = self.routing.bus(f.bus).cloned() {
                next.bus = self.routing.add(&next.name)?;
                let new = self.routing.buses.last_mut().unwrap();
                *new = routing::Bus {
                    id: next.bus,
                    name: next.name.clone(),
                    ..old
                };
                buses.push((f.bus, next.bus));
            }
            next.at = new.start + f.at.saturating_sub(new.start - new.len()).min(new.len());
            ids.push((f.id, next.id));
            self.folders.push(next);
        }
        let folder = |x: u16| ids.iter().find(|p| p.0 == x).map_or(x, |p| p.1);
        let output = |o: Output| match o {
            Output::Bus(x) => Output::Bus(buses.iter().find(|p| p.0 == x).map_or(x, |p| p.1)),
            o => o,
        };
        for (old, new) in &ids {
            let to = self.folder(*old).map_or(0, |f| f.parent);
            if *old != id {
                self.folder_mut(*new).unwrap().parent = folder(to);
            }
        }
        for (old, new) in &buses {
            let at = self.routing.index(*new).unwrap();
            let b = &mut self.routing.buses[at];
            b.output = output(b.output);
            // What listens to a copied track goes on with its copy.
            let track = |x: u16| names.iter().find(|p| p.0 == x).map(|p| p.1);
            if let Key::Track(x) = b.dynamics.key {
                b.dynamics.key = Key::Track(track(x).unwrap_or(x));
            }
            super::hosted::Renamed {
                track: &track,
                bus: &Some,
                home: true,
            }
            .bus(b);
            b.modulation
                .repoint(Some, |x| Some(track(x).unwrap_or(x)));
            let shelf = self.strands.of(*old).clone();
            self.with_shelf(Owner::Bus(*new), |l| *l = shelf);
        }
        // Their pages find what was copied. Sends still lead where they did.
        let find = |all: &[(u16, u16)], x| all.iter().find(|p| p.0 == x).map(|p| p.1);
        for (_, new) in &ids {
            let book = &mut self.folder_mut(*new).unwrap().remotes;
            book.repoint(&|x| find(names, x), &|x| find(&buses, x).or(Some(x)));
        }
        for t in &mut self.tracks[new] {
            t.lane.folder = folder(t.lane.folder);
            t.lane.routing.output = output(t.lane.routing.output);
        }
        Ok(())
    }
}
/// How many of these lie in each other at most.
pub(super) fn deepest(folders: &[Folder]) -> usize {
    let tree = Tree::among(folders, &[]);
    (0..folders.len()).map(|k| tree.level(k) + 1).max().unwrap_or(0)
}
/// "Bass 2" for the first copy of "Bass", and so on.
pub fn copy_name(name: &str, taken: impl Fn(&str) -> bool) -> String {
    let base = match name.rsplit_once(' ') {
        Some((base, n)) if !base.is_empty() && n.parse::<u32>().is_ok() => base,
        _ => name,
    };
    let base: String = base.chars().take(MAX_NAME - 5).collect();
    let mut all = (2..10_000).map(|n| format!("{base} {n}"));
    all.find(|n| !taken(n)).unwrap_or(base)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio;

    fn session(n: usize) -> Session {
        let mut s = Session::default();
        for i in 0..n {
            let mut t = create(format!("T{i}"), |w| {
                for k in 0..4800 {
                    let x = ((k * (i as i32 + 3)) as f32 * 0.01).sin() * 0.1;
                    w.write_sample(x)?;
                    w.write_sample(x)?;
                }
                Ok(())
            })
            .unwrap();
            t.lane.name = format!("T{i}");
            s.tracks.push(t);
        }
        s
    }
    fn names(s: &Session) -> String {
        let name = |t: &Track| t.lane.name.trim_start_matches('T').to_string();
        s.tracks.iter().map(name).collect::<Vec<_>>().join(" ")
    }
    /// "a[0 1 b[2]] 3": folders by name around tracks.
    fn tree(s: &Session, all: bool) -> String {
        let mut out = String::new();
        let mut depth = 0;
        for l in s.outline(all) {
            while depth > l.depth {
                out.push(']');
                depth -= 1;
            }
            if !out.is_empty() && !out.ends_with('[') {
                out.push(' ');
            }
            match l.row {
                Row::Track(i) => out += s.tracks[i].lane.name.trim_start_matches('T'),
                Row::Folder(k) => {
                    let f = &s.folders[k];
                    let open = all || !f.folded;
                    out += &f.name;
                    if open {
                        out.push('[');
                        depth += 1;
                    }
                }
            }
        }
        out + &"]".repeat(depth as usize)
    }
    fn wave(s: &Session) -> Vec<f32> {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("x.wav");
        audio::export(s, &p).unwrap();
        let mut r = WavReader::open(p).unwrap();
        r.samples::<f32>().map(|x| x.unwrap()).collect()
    }
    fn close(a: &[f32], b: &[f32]) {
        assert_eq!(a.len(), b.len());
        let worst = a.iter().zip(b).map(|(a, b)| (a - b).abs());
        let worst = worst.fold(0f32, f32::max);
        assert!(worst < 1e-5, "differs by {worst}");
    }

    #[test]
    fn folders_nest_route_and_keep_the_sound() -> Result<()> {
        let mut s = session(6);
        let plain = wave(&s);
        let (a, map) = s.fold_tracks(&[1, 3], "a")?;
        assert_eq!(names(&s), "0 1 3 2 4 5");
        assert_eq!(map, [0, 1, 3, 2, 4, 5]);
        assert_eq!(tree(&s, true), "0 a[1 3] 2 4 5");
        let bus = s.folder(a).unwrap().bus;
        assert_eq!(s.tracks[1].lane.routing.output, Output::Bus(bus));
        assert_eq!(s.tracks[3].lane.routing.output, Output::Master);
        close(&wave(&s), &plain);
        // Another one inside it feeds the outer bus.
        let (b, _) = s.fold_tracks(&[2], "b")?;
        assert_eq!(tree(&s, true), "0 a[1 b[3]] 2 4 5");
        let inner = s.folder(b).unwrap().bus;
        assert_eq!(s.routing.bus(inner).unwrap().output, Output::Bus(bus));
        close(&wave(&s), &plain);
        // The bus is a fader for everything inside.
        s.routing.buses[0].mute = true;
        let quiet = wave(&s);
        assert!(quiet != plain);
        s.routing.buses[0].mute = false;
        s.folder_mut(a).unwrap().folded = true;
        assert_eq!(tree(&s, false), "0 a 2 4 5");
        assert_eq!(s.outline(false).len(), 5);
        // Out of it again: the output follows, wherever it had followed.
        s.move_tracks(
            &[1],
            Place {
                folder: 0,
                index: 6,
            },
        )?;
        assert_eq!(tree(&s, true), "0 a[b[3]] 2 4 5 1");
        assert_eq!(s.tracks[5].lane.routing.output, Output::Master);
        s.tracks[4].lane.routing.output = Output::Off;
        s.move_tracks(
            &[4],
            Place {
                folder: b,
                index: 1,
            },
        )?;
        assert_eq!(tree(&s, true), "0 a[b[5 3]] 2 4 1");
        assert_eq!(s.tracks[1].lane.routing.output, Output::Off);
        // An emptied folder stays where it was.
        s.move_tracks(
            &[1, 2],
            Place {
                folder: 0,
                index: 0,
            },
        )?;
        assert_eq!(tree(&s, true), "5 3 0 a[b[]] 2 4 1");
        s.move_folder(
            b,
            Place {
                folder: 0,
                index: 6,
            },
        )?;
        assert_eq!(tree(&s, true), "5 3 0 a[] 2 4 1 b[]");
        assert_eq!(s.routing.bus(inner).unwrap().output, Output::Master);
        assert!(s
            .move_folder(
                a,
                Place {
                    folder: a,
                    index: 0
                }
            )
            .is_err());
        s.move_folder(
            a,
            Place {
                folder: b,
                index: 6,
            },
        )?;
        assert_eq!(tree(&s, true), "5 3 0 2 4 1 b[a[]]");
        assert!(s.valid_folders());
        Ok(())
    }
    #[test]
    fn whole_folders_move_copy_and_go() -> Result<()> {
        let mut s = session(5);
        let (a, _) = s.fold_tracks(&[1, 2, 3], "a")?;
        let (_b, _) = s.fold_tracks(&[2, 3], "b")?;
        s.tracks[1].lane.routing.id = 7;
        s.tracks[2].lane.routing.dynamics.key = Key::Track(7);
        assert_eq!(tree(&s, true), "0 a[1 b[2 3]] 4");
        let before = wave(&s);
        let map = s.move_folder(
            a,
            Place {
                folder: 0,
                index: 0,
            },
        )?;
        assert_eq!(tree(&s, true), "a[1 b[2 3]] 0 4");
        assert_eq!(map, [3, 0, 1, 2, 4]);
        // Colours stay with their tracks.
        assert_eq!(s.tracks[3].lane.look.color, 13);
        close(&wave(&s), &before);
        s.duplicate_rows(&[], Some(a))?;
        assert_eq!(tree(&s, true), "a[1 b[2 3]] a 2[1 2 b[2 2 3 2]] 0 4");
        assert_eq!(s.routing.buses.len(), 4);
        let copy = &s.tracks[4].lane.routing;
        assert_eq!(copy.dynamics.key, Key::Track(s.tracks[3].lane.routing.id));
        assert_ne!(s.tracks[3].lane.routing.id, 7);
        // Unfolding keeps the tracks, removing does not.
        s.unfold(s.folders.iter().find(|f| f.name == "b").unwrap().id)?;
        assert_eq!(tree(&s, true), "a[1 2 3] a 2[1 2 b[2 2 3 2]] 0 4");
        s.remove_rows(&[6], &[a])?;
        assert_eq!(tree(&s, true), "a 2[1 2 b[2 2 3 2]] 4");
        assert_eq!(s.routing.buses.len(), 2);
        let at = s.duplicate_rows(&[3], None)?;
        assert_eq!((at, names(&s).as_str()), (4, "1 2 2 2 3 2 4 4 2"));
        Ok(())
    }
    #[test]
    fn strangers_inside_a_folder_are_taken_in() -> Result<()> {
        let mut s = session(4);
        let (a, _) = s.fold_tracks(&[1, 2], "a")?;
        let extra = session(1).tracks.remove(0);
        s.tracks.insert(2, extra);
        s.settle_folders();
        assert_eq!(tree(&s, true), "0 a[1 0 2] 3");
        assert_eq!(s.tracks[2].lane.routing.output, s.folder_output(a));
        // One added at the end stays outside.
        s.tracks.push(session(1).tracks.remove(0));
        s.settle_folders();
        assert_eq!(tree(&s, true), "0 a[1 0 2] 3 0");
        s.take_bus(a)?;
        assert!(s.routing.buses.is_empty());
        assert_eq!(s.tracks[1].lane.routing.output, Output::Master);
        s.give_bus(a)?;
        assert_eq!(s.tracks[1].lane.routing.output, s.folder_output(a));
        Ok(())
    }
    #[test]
    fn plain_projects_are_written_as_before_and_folders_come_back() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("a.tcs");
        let mut s = session(3);
        s.save(&path, false)?;
        let text = String::from_utf8_lossy(&std::fs::read(&path)?).to_string();
        let head = &text[..text.find("RIFF").unwrap()];
        for word in ["folder", "look", "cues", "info"] {
            assert!(!head.contains(word), "{word} in a plain project");
        }
        let (a, _) = s.fold_tracks(&[1, 2], "Drums")?;
        s.folder_mut(a).unwrap().folded = true;
        s.tracks[0].lane.look = Look {
            color: 3,
            height: 150,
        };
        let path = dir.path().join("b.tcs");
        s.save(&path, false)?;
        let t = Session::open(&path)?;
        assert_eq!(t.folders, s.folders);
        assert_eq!(t.tracks[0].lane, s.tracks[0].lane);
        assert_eq!(tree(&t, false), "0 Drums");
        // Folders that cannot be are refused.
        for spoil in [
            |s: &mut Session| s.folders[0].parent = s.folders[0].id,
            |s: &mut Session| s.folders[0].bus = 99,
            |s: &mut Session| s.tracks[0].lane.folder = 9,
            |s: &mut Session| s.tracks[0].lane.look.color = 99,
        ] {
            let mut bad = s.clone();
            spoil(&mut bad);
            assert!(!bad.valid_folders());
        }
        Ok(())
    }
    /// Names of everything that builds before folders wrote about a project and
    /// a track. They refuse files with anything else.
    const BEFORE: [&[&str]; 2] = [
        &[
            "play",
            "launcher",
            "routing",
            "markers",
            "meter",
            "quantum",
            "bus_gain",
            "extra_groups",
            "bpm",
            "master",
            "tracks",
            "samples",
        ],
        &[
            "modular",
            "routing",
            "sound",
            "plugin",
            "bypass",
            "group",
            "pan_curve",
            "stepped",
            "follow",
            "has_appended_audio",
            "slots",
            "chain",
            "depth",
            "pan_depth",
            "period",
            "voice",
            "swing",
            "name",
            "clips",
            "volume",
            "pan",
            "mute",
            "solo",
            "fx",
            "cutoff",
            "notes",
            "sequence",
            "effect_print",
            "send",
            "comp_group",
            "bus",
            "duck",
            "automation",
            "curves",
        ],
    ];
    fn header(path: &Path) -> serde_json::Value {
        let all = std::fs::read(path).unwrap();
        let n = u64::from_le_bytes(all[8..16].try_into().unwrap()) as usize;
        serde_json::from_slice(&all[16..16 + n]).unwrap()
    }
    #[test]
    fn earlier_builds_and_this_one_read_each_other() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let (one, two) = (dir.path().join("a.tcs"), dir.path().join("b.tcs"));
        let mut s = Session::demo()?;
        s.tracks[0].lane.group = 3;
        s.tracks[0].lane.bus = true;
        let bus = s.routing.add("Verb")?;
        let inner = s.routing.add("Inner")?;
        s.routing.buses[1].output = Output::Bus(bus);
        s.tracks[1].lane.routing.output = Output::Bus(inner);
        s.save(&one, false)?;
        let head = header(&one);
        let keys = |v: &serde_json::Value| -> Vec<String> {
            v.as_object().unwrap().keys().cloned().collect()
        };
        assert!(keys(&head).iter().all(|k| BEFORE[0].contains(&k.as_str())));
        for t in head["tracks"].as_array().unwrap() {
            assert!(keys(&t[0]).iter().all(|k| BEFORE[1].contains(&k.as_str())));
        }
        // Opened and saved again it is the same file, and sounds the same.
        let t = Session::open(&one)?;
        assert!(t.folders.is_empty() && t.cues.is_empty());
        t.save(&two, false)?;
        assert!(std::fs::read(&one)? == std::fs::read(&two)?);
        assert_eq!(wave(&s), wave(&t));
        Ok(())
    }
    /// Everything the newer devices do inside nested folders: automation, a
    /// device that comes late, a patch that hears another track, and a slot
    /// that is launched. The stems of it all add up.
    #[test]
    fn newer_devices_play_alike_in_folders_and_their_stems_add_up() -> Result<()> {
        use crate::audio::{
            automation::{self as auto, Owner, Param, Point, Shape},
            modular::{Cable, Kind as Node, Node as Unit, Patch},
            sound::{Kind, Module},
        };
        let mut s = session(5);
        let line = |a: f32, b: f32| {
            vec![
                Point::new(0, a, Shape::Linear),
                Point::new(4_000, b, Shape::Hold),
            ]
        };
        for (i, kind) in [
            (1, Kind::PitchPlus),
            (2, Kind::EqPlus),
            (2, Kind::DelayPlus),
        ] {
            let p = &mut s.tracks[i].lane.sound;
            p.enabled = true;
            p.insert(None, Module::new(kind))?;
        }
        assert!(s.tracks[1].lane.sound.latency() > 0);
        let m = s.tracks[2].lane.sound.module(1).context("no delay")?;
        let still = |k: &usize| !m.settled(*k);
        let param = Param::Module {
            module: m.id,
            kind: m.kind,
            param: (0..m.params.len()).rfind(still).context("no setting")? as u8,
        };
        auto::store(&mut s, Owner::Track(2), &param, line(0.1, 0.9))?;
        // Track 3 passes on what track 0 plays, through a moving filter.
        let Key::Track(heard) = routing::track_key(&mut s, 0)? else {
            bail!("no key");
        };
        let mut p = Patch {
            enabled: true,
            ..Patch::default()
        };
        for kind in [Node::Sidechain, Node::Filter, Node::Output] {
            p.add(Unit::new(kind))?;
        }
        p.nodes[0].params[0] = heard as f32;
        for (from, to) in [(0, 1), (1, 2)] {
            p.connect(Cable {
                from,
                output: 0,
                to,
                input: 0,
                amount: 1.,
            })?;
        }
        s.tracks[3].lane.modular = p;
        let cutoff = Param::Node {
            node: 1,
            kind: Node::Filter,
            param: 1,
        };
        assert!(auto::info(&s, Owner::Track(3), &cutoff).is_some());
        auto::store(&mut s, Owner::Track(3), &cutoff, line(0.3, 0.8))?;
        let plain = wave(&s);
        assert!(plain.iter().any(|x| x.abs() > 0.05));

        let (outer, _) = s.fold_tracks(&[1, 2, 3], "outer")?;
        let (inner, _) = s.fold_tracks(&[2, 3], "inner")?;
        close(&wave(&s), &plain);
        // Its patch is heard where it is now, too, and so is a copy of it all.
        let bus = s.folder(outer).context("no folder")?.bus;
        auto::store(&mut s, Owner::Bus(bus), &Param::Volume, line(0.2, 0.5))?;
        let effects = &mut s.routing.buses[0].effects;
        effects.enabled = true;
        effects.insert(None, Module::new(Kind::Chorus))?;
        let mix = wave(&s);
        assert!(mix != plain);
        let sum = |s: &Session| -> Result<Vec<f32>> {
            let dir = tempfile::tempdir()?;
            let folder = dir.path().join("all.stems");
            audio::export(s, &folder)?;
            let mut sum: Vec<f32> = vec![];
            for file in std::fs::read_dir(&folder)? {
                let path = file?.path();
                if path.is_file() {
                    let mut r = WavReader::open(path)?;
                    let pcm: Vec<f32> = r.samples::<f32>().collect::<hound::Result<_>>()?;
                    sum.resize(pcm.len(), 0.);
                    sum.iter_mut().zip(pcm).for_each(|(a, x)| *a += x);
                }
            }
            Ok(sum)
        };
        close(&sum(&s)?, &mix);
        // Launched from inside a folder, a slot plays its track's devices.
        s.set_slot(2, 0, Some(0))?;
        let play = |track| -> Result<f32> {
            use crate::audio::{performance::Opening, Playback};
            let opening: Opening = Some((Some(track), 0));
            let (p, mut out) = Playback::simulated_with(&s, 0, true, RATE, opening)?;
            let mut top = 0f32;
            for _ in 0..24 {
                let pcm = out.play(512, std::time::Instant::now());
                top = pcm.iter().fold(top, |m, x| m.max(x.abs()));
            }
            drop(p);
            Ok(top)
        };
        assert!(play(2)? > 0.01);

        // A great many tracks, in folders of sixteen.
        let one = s.tracks[0].clone();
        let mut all = Session {
            tracks: vec![one; 256],
            ..Session::default()
        };
        for t in &mut all.tracks {
            (t.lane.volume, t.lane.routing.id) = (0.05, 0);
        }
        for k in 0..16 {
            let mine: Vec<usize> = (k * 16..k * 16 + 16).collect();
            all.fold_tracks(&mine, &format!("f{k}"))?;
        }
        all.tracks[255].lane.sound = s.tracks[2].lane.sound.clone();
        assert_eq!((all.tracks.len(), all.folders.len()), (256, 16));
        let mix = wave(&all);
        close(&sum(&all)?, &mix);
        assert!(all.lift_tracks(&[0], &[])?.tracks.len() == 1);
        let _ = inner;
        Ok(())
    }
    #[test]
    fn copies_count_up() {
        let taken = ["Bass", "Bass 2"];
        let name = |n| copy_name(n, |x| taken.contains(&x));
        assert_eq!(
            (name("Bass"), name("Bass 2")),
            ("Bass 3".into(), "Bass 3".into())
        );
        assert_eq!(name("120"), "120 2");
    }
}
