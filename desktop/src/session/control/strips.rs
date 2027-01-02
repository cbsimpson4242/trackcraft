// SPDX-License-Identifier: GPL-3.0-or-later
//! Pages of remote controls that belong to a track, a folder, a bus or the
//! whole project, and not to one device.
//!
//! Those of tracks and buses are kept beside their automation lanes, so they go
//! wherever a track goes, and their slots follow devices that move as curves do.
//! Those of a folder reach the bus of the folder and every track and bus in it,
//! and those of the project reach everything. Such a slot names the track or
//! bus by its lasting number.
use super::{Book, Page, Slot};
use crate::{
    audio::{
        automation::{self as auto, Owner, Param},
        routing::{self, Key},
    },
    session::{lanes::Shelf, rig::Way, Lane, Session},
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

/// The track or bus of a setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Whose {
    /// By its routing identity.
    Track(u16),
    Bus(u16),
}
/// What pages belong to, apart from devices.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Strip {
    /// By position.
    Track(usize),
    Folder(u16),
    Bus(u16),
    #[default]
    Project,
}

impl Shelf {
    /// Settings that the pages here name.
    pub(in crate::session) fn slots(&self) -> impl Iterator<Item = &Param> {
        let pages = self.remotes.0.iter().flat_map(|p| p.slots.iter().flatten());
        pages.filter(|s| s.of.is_none()).map(|s| &s.param)
    }
    /// Give the settings that slots name other addresses. A slot whose setting
    /// is lost is empty from then on, and its page stays.
    pub(in crate::session) fn rename_slots(&mut self, mut f: impl FnMut(&mut Param) -> bool) {
        let slots = self.remotes.0.iter_mut().flat_map(|p| &mut p.slots);
        for slot in slots {
            if slot
                .as_mut()
                .is_some_and(|s| s.of.is_none() && !f(&mut s.param))
            {
                *slot = None;
            }
        }
        for g in &mut self.guests {
            if g.as_mut().is_some_and(|p| !f(p)) {
                *g = None;
            }
        }
    }
    /// Take back what has become of the slots that name something behind a way,
    /// where they went by shorter addresses. The pages are the same ones.
    pub(in crate::session) fn unlead_slots(
        &mut self,
        way: Way,
        inner: Book,
        guests: Vec<Option<Param>>,
    ) {
        for (page, now) in self.remotes.0.iter_mut().zip(inner.0) {
            for (slot, now) in page.slots.iter_mut().zip(now.slots) {
                let mine = |s: &Slot| s.of.is_none() && s.param.past(way).is_some();
                if slot.as_ref().is_some_and(mine) {
                    *slot = now.map(|s| Slot {
                        param: s.param.under(way),
                        ..s
                    });
                }
            }
        }
        for (g, now) in self.guests.iter_mut().zip(guests) {
            if g.as_ref().is_some_and(|p| p.past(way).is_some()) {
                *g = now.map(|p| p.under(way));
            }
        }
    }
}
impl Lane {
    /// Nothing but the pages of this track, for a preset of it.
    pub(in crate::session) fn paged(&self) -> Shelf {
        let mut book = self.strands.remotes.clone();
        // Nothing around the track comes along.
        for slot in book.0.iter_mut().flat_map(|p| &mut p.slots) {
            if slot.as_ref().is_some_and(|s| s.of.is_some()) {
                *slot = None;
            }
        }
        Shelf {
            remotes: book,
            ..Shelf::default()
        }
    }
}
impl Book {
    /// Have slots that reach further find what they name among copies.
    pub(in crate::session) fn repoint(
        &mut self,
        track: &dyn Fn(u16) -> Option<u16>,
        bus: &dyn Fn(u16) -> Option<u16>,
    ) {
        for slot in self.0.iter_mut().flat_map(|p| &mut p.slots) {
            let Some(s) = slot else {
                continue;
            };
            let of = match s.of {
                Some(Whose::Track(id)) => track(id).map(|id| Some(Whose::Track(id))),
                Some(Whose::Bus(id)) => bus(id).map(|id| Some(Whose::Bus(id))),
                None => Some(None),
            };
            let mut param = Some(s.param.clone());
            if let Some(id) = param.as_mut().and_then(Param::sends_to_mut) {
                match bus(*id) {
                    Some(new) => *id = new,
                    None => param = None,
                }
            }
            match of.zip(param) {
                Some((of, param)) => (s.of, s.param) = (of, param),
                None => *slot = None,
            }
        }
    }
}

impl Session {
    /// Where the pages of something are kept. A folder shares those that it has
    /// with its bus. None if it is gone.
    pub fn strip_home(&self, strip: Strip) -> Option<Strip> {
        match strip {
            Strip::Track(i) => (i < self.tracks.len()).then_some(strip),
            Strip::Folder(id) => self.folder(id).map(|_| strip),
            Strip::Bus(id) => {
                self.routing.index(id)?;
                let around = self.folders.iter().find(|f| f.bus == id);
                Some(around.map_or(strip, |f| Strip::Folder(f.id)))
            }
            Strip::Project => Some(strip),
        }
    }
    pub fn strip_name(&self, strip: Strip) -> String {
        match strip {
            Strip::Track(i) => self.tracks.get(i).map(|t| t.lane.name.clone()),
            Strip::Folder(id) => self.folder(id).map(|f| f.name.clone()),
            Strip::Bus(id) => self.routing.bus(id).map(|b| b.name.clone()),
            Strip::Project => Some("Project".into()),
        }
        .unwrap_or_default()
    }
    pub fn strip_pages(&self, strip: Strip) -> &[Page] {
        match self.strip_home(strip) {
            Some(Strip::Track(i)) => &self.tracks[i].lane.strands.remotes.0,
            Some(Strip::Folder(id)) => self.folder(id).map_or(&[], |f| &f.remotes.0),
            Some(Strip::Bus(id)) => &self.strands.of(id).remotes.0,
            Some(Strip::Project) => &self.routing.master.remotes.0,
            None => &[],
        }
    }
    /// Change the pages of something.
    pub fn with_pages<T>(
        &mut self,
        strip: Strip,
        f: impl FnOnce(&mut Vec<Page>) -> T,
    ) -> Option<T> {
        match self.strip_home(strip)? {
            Strip::Track(i) => Some(f(&mut self.tracks[i].lane.strands.remotes.0)),
            Strip::Folder(id) => self.folder_mut(id).map(|x| f(&mut x.remotes.0)),
            Strip::Bus(id) => self.with_shelf(Owner::Bus(id), |s| f(&mut s.remotes.0)),
            Strip::Project => Some(f(&mut self.routing.master.remotes.0)),
        }
    }
    /// What the settings of a slot without a name of its own belong to.
    fn strip_owner(&self, strip: Strip) -> Option<Owner> {
        match self.strip_home(strip)? {
            Strip::Track(i) => Some(Owner::Track(i)),
            Strip::Folder(id) => {
                let bus = self.folder(id)?.bus;
                self.routing.bus(bus).map(|_| Owner::Bus(bus))
            }
            Strip::Bus(id) => Some(Owner::Bus(id)),
            Strip::Project => Some(Owner::PROJECT),
        }
    }
    /// Whatever pages of something can reach: its own settings first.
    pub fn strip_owners(&self, strip: Strip) -> Vec<Owner> {
        let mut out: Vec<Owner> = self.strip_owner(strip).into_iter().collect();
        match self.strip_home(strip) {
            Some(Strip::Project) => {
                out.extend((0..self.tracks.len()).map(Owner::Track));
                out.extend(self.routing.buses.iter().map(|b| Owner::Bus(b.id)));
            }
            Some(Strip::Folder(id)) => {
                let tree = crate::session::folders::Tree::new(self);
                let own = tree.marked(&[id]);
                let here = |i: &usize| tree.of(*i).is_some_and(|k| own[k]);
                out.extend((0..self.tracks.len()).filter(here).map(Owner::Track));
                let inside = |f: &&crate::session::folders::Folder| {
                    f.id != id && f.bus != 0 && tree.index(f.id).is_some_and(|k| own[k])
                };
                let buses = self
                    .folders
                    .iter()
                    .filter(inside)
                    .map(|f| Owner::Bus(f.bus));
                out.extend(
                    buses.filter(
                        |b| !matches!(b, Owner::Bus(id) if self.routing.bus(*id).is_none()),
                    ),
                );
            }
            _ => {}
        }
        out
    }
    /// Whose setting a slot names now. None if that is gone.
    pub fn slot_owner(&self, strip: Strip, slot: &Slot) -> Option<Owner> {
        match slot.of {
            None => self.strip_owner(strip),
            Some(Whose::Bus(id)) => self.routing.bus(id).map(|_| Owner::Bus(id)),
            Some(Whose::Track(id)) => {
                let at = self
                    .tracks
                    .iter()
                    .position(|t| id != 0 && t.lane.routing.id == id);
                at.map(Owner::Track)
            }
        }
    }
    /// A slot of something's page that names this setting. The track gets a
    /// lasting number and the device an identity if they need them.
    pub fn slot_for(&mut self, strip: Strip, owner: Owner, param: &Param) -> Result<Slot> {
        let owner = owner.host();
        let own = self.strip_owner(strip);
        ensure!(
            self.strip_owners(strip).contains(&owner),
            match self.strip_home(strip) {
                Some(Strip::Track(_)) =>
                    "The pages of a track reach the settings of this track only",
                Some(Strip::Bus(_)) => "The pages of a bus reach the settings of this bus only",
                Some(Strip::Folder(_)) => "The pages of a folder reach its bus and what lies in it",
                _ => "This is gone",
            }
        );
        auto::info(self, owner, param).context("This setting cannot be reached")?;
        let of = match owner {
            _ if own == Some(owner) => None,
            Owner::Track(i) => match routing::track_key(self, i)? {
                Key::Track(id) => Some(Whose::Track(id)),
                _ => None,
            },
            Owner::Bus(id) => Some(Whose::Bus(id)),
            Owner::Clip(..) | Owner::Slot(..) => None,
        };
        auto::settle(self, owner, param);
        Ok(Slot {
            of,
            ..Slot::new(param.clone())
        })
    }
    /// Every slot of folders and of the project.
    pub(in crate::session) fn far_slots(&mut self) -> impl Iterator<Item = &mut Option<Slot>> {
        let folders = self.folders.iter_mut().map(|f| &mut f.remotes);
        let books = folders.chain([&mut self.routing.master.remotes]);
        books.flat_map(|b| &mut b.0).flat_map(|p| &mut p.slots)
    }
    /// Whether a page names a track by this number, so that it is taken.
    pub(in crate::session) fn is_paged(&self, id: u16) -> bool {
        let folders = self.folders.iter().map(|f| &f.remotes);
        let mut books = folders.chain([&self.routing.master.remotes]);
        let named = |p: &Page| {
            p.slots
                .iter()
                .flatten()
                .any(|s| s.of == Some(Whose::Track(id)))
        };
        id != 0 && books.any(|b| b.0.iter().any(named))
    }
    /// Whether a page of a folder or of the project names this setting of a
    /// track.
    pub(in crate::session) fn is_paged_for(&self, id: u16, param: &Param) -> bool {
        let folders = self.folders.iter().map(|f| &f.remotes);
        let books = folders.chain([&self.routing.master.remotes]);
        let slots = books.flat_map(|b| &b.0).flat_map(|p| p.slots.iter().flatten());
        let named = |s: &Slot| s.of == Some(Whose::Track(id)) && s.param.base() == param;
        id != 0 && slots.into_iter().any(named)
    }
    /// Give the settings of a track or bus other addresses wherever a page names
    /// them. Slots of those that get none are emptied.
    pub(crate) fn repage(&mut self, owner: Owner, to: &dyn Fn(&Param) -> Option<Param>) {
        let whose = match owner.host() {
            Owner::Track(i) => self.tracks.get(i).map(|t| Whose::Track(t.lane.routing.id)),
            Owner::Bus(id) => Some(Whose::Bus(id)),
            Owner::Clip(..) | Owner::Slot(..) => None,
        };
        let turn = |p: &mut Param| to(p).map(|new| *p = new).is_some();
        // Its own, without making a shelf where there is none.
        match owner.host() {
            Owner::Track(i) => {
                if let Some(t) = self.tracks.get_mut(i) {
                    t.lane.strands.rename_slots(turn);
                }
            }
            Owner::Bus(id) => {
                let mut all = self.strands.buses.iter_mut();
                if let Some(b) = all.find(|b| b.0 == id) {
                    b.1.rename_slots(turn);
                }
                let own = self.folders.iter_mut().filter(|f| f.bus == id && id != 0);
                for slot in own
                    .flat_map(|f| &mut f.remotes.0)
                    .flat_map(|p| &mut p.slots)
                {
                    if slot
                        .as_mut()
                        .is_some_and(|s| s.of.is_none() && !turn(&mut s.param))
                    {
                        *slot = None;
                    }
                }
            }
            Owner::Clip(..) | Owner::Slot(..) => {}
        }
        // Those that are lent have been seen to.
        let lent = matches!(owner.host(), Owner::Track(i)
            if self.tracks.get(i).is_some_and(|t| !t.lane.strands.guests.is_empty()));
        let Some(whose) = whose.filter(|w| *w != Whose::Track(0) && !lent) else {
            return;
        };
        for slot in self.far_slots() {
            if slot
                .as_mut()
                .is_some_and(|s| s.of == Some(whose) && !turn(&mut s.param))
            {
                *slot = None;
            }
        }
    }
    /// Let a track have the slots elsewhere that name its settings, so that they
    /// follow whatever is done to its devices. `return_slots` takes them back,
    /// if there were any to lend and nobody has lent them before.
    pub fn lend_slots(&mut self, track: usize) -> bool {
        let Some(t) = self.tracks.get(track) else {
            return false;
        };
        let id = t.lane.routing.id;
        if !t.lane.strands.guests.is_empty() || !self.is_paged(id) {
            return false;
        }
        let own = |s: &&mut Slot| s.of == Some(Whose::Track(id));
        let all = self.far_slots().flatten().filter(own);
        let guests = all.map(|s| Some(s.param.clone())).collect();
        self.tracks[track].lane.strands.guests = guests;
        true
    }
    pub fn return_slots(&mut self, track: usize) {
        let Some(t) = self.tracks.get_mut(track) else {
            return;
        };
        let id = t.lane.routing.id;
        let mut now = std::mem::take(&mut t.lane.strands.guests).into_iter();
        if now.len() == 0 {
            return;
        }
        for slot in self.far_slots() {
            if slot
                .as_ref()
                .is_some_and(|s| s.of == Some(Whose::Track(id)))
            {
                let new = now.next().flatten();
                *slot = slot.take().zip(new).map(|(s, param)| Slot { param, ..s });
            }
        }
    }
}
