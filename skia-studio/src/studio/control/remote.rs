// SPDX-License-Identifier: GPL-3.0-or-later
//! Remote controls: pages of eight named places for knobs. Every device has
//! them. Until somebody changes one, they follow from the device's own
//! parameters, in order and by group. Changed pages are kept inside the
//! device, so they go along with its presets.
use super::*;
use crate::{
    audio::modulation::Kind as Mover,
    session::{
        control::{Book, Page, Slot, MAX_PAGES, SLOTS},
        rig::Way,
    },
};

/// A device of a track, as far as knobs go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// The built-in instrument, a plug-in, or one outside of the computer.
    Instrument,
    Plugin,
    /// A note effect ahead of the instrument, by identity, and a plug-in that
    /// is one, by position.
    Notes(u16),
    Player(u8),
    External,
    /// The modular patch.
    Patch,
    /// A module of the sound rack, and a device of the chain, by identity.
    Module(u16),
    Insert(u16),
    /// All modulators of the track.
    Modulators,
    /// Tempo, crossfader, cue and knobs of the project, on every track.
    Project,
    /// Chains with instruments of their own: how they are mixed or chosen.
    Container,
    /// One of these in such a chain, by the way to it.
    Within(Way, Inner),
}
/// What a chain in a container can have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Inner {
    Instrument,
    Plugin,
    Notes(u16),
    Player(u8),
    Patch,
    Module(u16),
    Modulators,
    Container,
}
impl Place {
    /// The chain it is in, and what it is there.
    pub(super) fn split(self) -> (Way, Self) {
        let Self::Within(way, inner) = self else {
            return (Way::default(), self);
        };
        let own = match inner {
            Inner::Instrument => Self::Instrument,
            Inner::Plugin => Self::Plugin,
            Inner::Notes(id) => Self::Notes(id),
            Inner::Player(i) => Self::Player(i),
            Inner::Patch => Self::Patch,
            Inner::Module(id) => Self::Module(id),
            Inner::Modulators => Self::Modulators,
            Inner::Container => Self::Container,
        };
        (way, own)
    }
    /// The same in a chain. Nothing outside of the computer is in one.
    fn put(self, way: Way) -> Option<Self> {
        if way.path().is_empty() {
            return Some(self);
        }
        let inner = match self {
            Self::Instrument => Inner::Instrument,
            Self::Plugin => Inner::Plugin,
            Self::Notes(id) => Inner::Notes(id),
            Self::Player(i) => Inner::Player(i),
            Self::Patch => Inner::Patch,
            Self::Module(id) => Inner::Module(id),
            Self::Modulators => Inner::Modulators,
            Self::Container => Inner::Container,
            Self::External | Self::Insert(_) | Self::Project | Self::Within(..) => return None,
        };
        Some(Self::Within(way, inner))
    }
}

/// The devices of a track in signal order, with their names. What is in a
/// chain of a container follows that, with the name of the chain ahead.
pub fn places(l: &session::Lane) -> Vec<(Place, String)> {
    fn walk(l: &session::Lane, way: Way, name: &str, out: &mut Vec<(Place, String)>) {
        for (place, title) in own(l) {
            let title = format!("{name}{title}");
            out.extend(place.put(way).map(|p| (p, title)));
            if place != Place::Container {
                continue;
            }
            for c in l.rig.iter().flat_map(|r| &r.cells) {
                let name = format!("{name}{} \u{203a} ", c.title());
                walk(&c.lane, way.then(c.id), &name, out);
            }
        }
    }
    let mut out = vec![];
    walk(l, Way::default(), "", &mut out);
    out
}
/// A focus is a number in the list of devices. This is which one it was on, and
/// in which version of the project.
#[derive(Debug, Default)]
pub struct Stay {
    /// Version, track and number.
    of: Option<(u64, usize, usize)>,
    on: Option<Place>,
}
impl Stay {
    /// The number of the same device in this version. It stays as it is where
    /// that is gone, or where the focus was moved.
    pub fn find(&mut self, s: &Session, id: u64, track: usize, device: usize) -> usize {
        if self.of == Some((id, track, device)) {
            return device;
        }
        let all = s.tracks.get(track).map_or(vec![], |t| places(&t.lane));
        let of = |on: Place| all.iter().position(|p| p.0 == on);
        let same = self.of.is_some_and(|x| (x.1, x.2) == (track, device));
        let at = self.on.filter(|_| same).and_then(of).unwrap_or(device);
        self.of = Some((id, track, at));
        let last = all.len().saturating_sub(1);
        self.on = all.get(at.min(last)).map(|p| p.0);
        at
    }
    /// The track is another one by its number only.
    pub fn moved(&mut self, track: usize) {
        self.of.iter_mut().for_each(|of| of.1 = track);
    }
}
/// The devices on one level.
fn own(l: &session::Lane) -> Vec<(Place, String)> {
    let mut out = vec![];
    let plays = l.rigged().is_none();
    if let Some(s) = &l.sequence {
        let name = match &s.patch {
            Some(p) => p.kind.name().into(),
            None => format!("{:?}", s.instrument),
        };
        if plays {
            out.push((Place::Instrument, name));
        }
        for (id, d) in auto::note_ids(l).into_iter().zip(s.fx.all()) {
            out.push((Place::Notes(id), d.kind.name().into()));
        }
    }
    for (i, p) in l.players.iter().enumerate() {
        out.push((Place::Player(i as u8), p.plugin.name()));
    }
    if let Some(rig) = &l.rig {
        out.push((Place::Container, rig.title().into()));
    }
    if let Some(p) = l.plugin.as_ref().filter(|p| plays || !p.instrument()) {
        out.push((Place::Plugin, p.name()));
    }
    if l.midi.output.is_some() {
        out.push((Place::External, "External".into()));
    }
    if !l.modular.nodes.is_empty() {
        out.push((Place::Patch, "Patch".into()));
    }
    for m in (0..l.sound.len()).filter_map(|i| l.sound.module(i)) {
        out.push((Place::Module(m.id), m.title()));
    }
    for (id, d) in auto::device_ids(l).into_iter().zip(&l.chain) {
        out.push((Place::Insert(id), format!("{:?}", d.fx)));
    }
    if !l.modulation.list.is_empty() {
        out.push((Place::Modulators, "Modulators".into()));
    }
    out.push((Place::Project, "Project".into()));
    out
}
/// Settings of a chain itself.
fn strip(p: &Param) -> bool {
    let motion = matches!(p, Param::Tremolo | Param::AutoPan | Param::Macro(_));
    motion || p.strip() || p.envelope()
}
/// Every parameter of one of them, in order.
pub fn params(s: &Session, track: usize, place: Place) -> Vec<Param> {
    if place == Place::Project {
        return auto::list(s, Owner::PROJECT);
    }
    let tracks = s.tracks.get(track);
    let outside = tracks.is_some_and(|t| t.lane.midi.output.is_some());
    let (way, own) = place.split();
    let mine = |p: &Param| match (own, p) {
        (Place::Plugin, Param::Control(_)) => !outside,
        (Place::Notes(id), Param::Notes { effect, .. } | Param::NoteNode { effect, .. }) => {
            *effect == id
        }
        (Place::Player(i), Param::Player { at, .. }) => *at == i,
        (Place::Module(id), Param::Hosted { module, .. }) => *module == id,
        (Place::Instrument, p) => p.played(),
        (Place::Plugin, Param::Plugin { .. })
        | (Place::External, Param::Control(_))
        | (Place::Patch, Param::Node { .. })
        | (Place::Modulators, Param::Modulator { .. } | Param::Route { .. }) => true,
        (Place::Module(id), Param::Module { module, .. }) => *module == id,
        (Place::Container, Param::Rig(_) | Param::Edge { .. }) => true,
        // The strips of its chains, which are on no other device.
        (Place::Container, Param::Within { param, .. }) => strip(param),
        (Place::Module(_), Param::Macro(_)) => false,
        (Place::Insert(id), Param::Insert { device, .. }) => *device == id,
        _ => false,
    };
    let mut all = auto::list(s, Owner::Track(track));
    all.retain(|p| p.past(way).as_deref().is_some_and(mine));
    if own == Place::Modulators {
        // With the knobs of the project that they read.
        let lane = tracks.and_then(|t| t.lane.within(way.path()));
        let list = lane.into_iter().flat_map(|l| &l.modulation.list);
        let read = list.filter(|m| m.kind == Mover::Global);
        for knob in read.map(|m| Param::Global(m.param(0) as u8)) {
            if !all.contains(&knob) {
                all.push(knob);
            }
        }
    }
    all
}
/// Whose parameter it is: the track's, or the project's.
pub fn owner_of(track: usize, param: &Param) -> Owner {
    match param {
        p if p.project() => Owner::PROJECT,
        _ => Owner::Track(track),
    }
}
fn module_of(place: Place) -> u16 {
    match place.split().1 {
        Place::Module(id) => id,
        _ => 0,
    }
}
fn book(l: &session::Lane, place: Place) -> Option<&Book> {
    let (way, place) = place.split();
    let l = l.within(way.path())?;
    Some(match place {
        Place::Instrument => {
            let s = l.sequence.as_ref()?;
            s.patch.as_ref().map_or(&s.remotes, |p| &p.remotes)
        }
        Place::Plugin => &l.plugin.as_ref()?.remotes,
        Place::Notes(id) => {
            let at = auto::note_ids(l).iter().position(|x| *x == id)?;
            &l.sequence.as_ref()?.fx.all().get(at)?.remotes
        }
        Place::Player(i) => &l.players.get(i as usize)?.plugin.remotes,
        Place::External => &l.midi.output.as_ref()?.remotes,
        Place::Patch => &l.modular.remotes,
        Place::Module(_) => &l.sound.remotes,
        Place::Insert(id) => {
            let at = auto::device_ids(l).iter().position(|x| *x == id)?;
            &l.chain.get(at)?.remotes
        }
        Place::Modulators => &l.modulation.remotes,
        Place::Container => &l.rig.as_ref()?.remotes,
        // The project is in no track.
        Place::Project | Place::Within(..) => return None,
    })
}
fn book_mut(l: &mut session::Lane, place: Place) -> Option<&mut Book> {
    let (way, place) = place.split();
    let l = l.within_mut(way.path())?;
    Some(match place {
        Place::Instrument => {
            let s = l.sequence.as_mut()?;
            match &mut s.patch {
                Some(p) => &mut p.remotes,
                None => &mut s.remotes,
            }
        }
        Place::Plugin => &mut l.plugin.as_mut()?.remotes,
        Place::Notes(id) => {
            let at = auto::note_ids(l).iter().position(|x| *x == id)?;
            let fx = &mut l.sequence.as_mut()?.fx;
            &mut fx.get_mut(at)?.remotes
        }
        Place::Player(i) => &mut l.players.get_mut(i as usize)?.plugin.remotes,
        Place::External => &mut l.midi.output.as_mut()?.remotes,
        Place::Patch => &mut l.modular.remotes,
        Place::Module(_) => &mut l.sound.remotes,
        Place::Insert(id) => {
            let at = auto::device_ids(l).iter().position(|x| *x == id)?;
            &mut l.chain.get_mut(at)?.remotes
        }
        Place::Modulators => &mut l.modulation.remotes,
        Place::Container => &mut l.rig.as_mut()?.remotes,
        Place::Project | Place::Within(..) => return None,
    })
}
/// Pages made from the parameters: a new one for each group, and wherever one
/// is full.
fn made(s: &Session, track: usize, place: Place) -> Vec<Page> {
    let mut out: Vec<Page> = vec![];
    let mut at = SLOTS;
    let mut group = String::new();
    for param in params(s, track, place) {
        let Some(info) = auto::info(s, owner_of(track, &param), &param) else {
            continue;
        };
        // Groups of one or two settings share a page.
        let fresh = info.group != group;
        if at >= SLOTS || fresh && at > 5 {
            if out.len() == MAX_PAGES {
                break;
            }
            at = 0;
            out.push(Page {
                module: module_of(place),
                name: info.group.clone(),
                ..Page::default()
            });
        }
        group = info.group;
        let page = out.last_mut().expect("a page was just made");
        page.slots[at] = Some(Slot {
            name: String::new(),
            param,
        });
        at += 1;
    }
    // Pages of one group after another are told apart by number.
    let names: Vec<String> = out.iter().map(|p| p.name.clone()).collect();
    for (i, p) in out.iter_mut().enumerate() {
        let same = |n: &&String| **n == names[i];
        if names.iter().filter(same).count() > 1 {
            let n = names[..i].iter().filter(same).count();
            p.name = format!("{} {}", names[i], n + 1);
        }
    }
    out
}
/// The pages of a device, its own or the ones that are made for it.
pub fn pages(s: &Session, track: usize, place: Place) -> Vec<Page> {
    let Some(l) = s.tracks.get(track).map(|t| &t.lane) else {
        return vec![];
    };
    let book = match place {
        Place::Project => Some(&s.routing.master.remotes),
        place => book(l, place),
    };
    let mut own: Vec<Page> = book
        .into_iter()
        .flat_map(|b| &b.0)
        .filter(|p| p.module == module_of(place))
        .cloned()
        .collect();
    // A chain does not know where it is, so that it can go elsewhere.
    let way = place.split().0;
    for slot in own.iter_mut().flat_map(|p| p.slots.iter_mut().flatten()) {
        if !matches!(slot.param, Param::Global(_)) {
            slot.param = slot.param.clone().under(way);
        }
    }
    if !own.is_empty() {
        return own;
    }
    // Then those that a plug-in has arranged itself.
    let declared = guest_of(l, place).map_or(vec![], |p| declared(p, place));
    match declared.is_empty() {
        true => made(s, track, place),
        false => declared,
    }
}
/// The plug-in in a place, if there is one.
fn guest_of(l: &session::Lane, place: Place) -> Option<&audio::plugins::Plugin> {
    let (way, place) = place.split();
    let l = l.within(way.path())?;
    match place {
        Place::Plugin => l.plugin.as_ref(),
        Place::Player(i) => l.players.get(i as usize).map(|p| &p.plugin),
        Place::Module(id) => l.sound.module(l.sound.index_of(id)?)?.hosted.as_deref(),
        _ => None,
    }
}
/// The pages that a running plug-in offers for its own parameters.
fn declared(p: &audio::plugins::Plugin, place: Place) -> Vec<Page> {
    let Some(i) = audio::plugins::live::find(p.uid()) else {
        return vec![];
    };
    let (way, place) = place.split();
    let param = |id: u32| match place {
        Place::Player(at) => Param::Player { at, id },
        Place::Module(module) => Param::Hosted { module, id },
        _ => Param::Plugin {
            plugin: p.id().into(),
            id,
        },
    };
    let slot = |id: Option<u32>| {
        let id = id.filter(|id| p.params().iter().any(|x| x.id == *id))?;
        Some(Slot {
            name: String::new(),
            param: param(id).under(way),
        })
    };
    let page = |x: &audio::plugins::offers::Page| Page {
        module: module_of(place),
        name: match x.section.is_empty() {
            true => x.name.clone(),
            false => format!("{} {}", x.section, x.name),
        },
        slots: x.params.map(slot),
    };
    i.offered(|o| o.pages.iter().take(MAX_PAGES).map(page).collect())
}
/// Change the pages of a device. What was made for it so far becomes its own.
fn change(
    s: &mut Session,
    track: usize,
    place: Place,
    edit: impl FnOnce(&mut Vec<Page>) -> Result<()>,
) -> Result<()> {
    let mut mine = pages(s, track, place);
    edit(&mut mine)?;
    ensure!(mine.len() <= MAX_PAGES, "This device has too many pages");
    // A device has to have its identity stored before anything names it.
    for slot in mine.iter().flat_map(|p| p.slots.iter().flatten()) {
        auto::settle(s, owner_of(track, &slot.param), &slot.param);
    }
    let way = place.split().0;
    for slot in mine.iter_mut().flat_map(|p| p.slots.iter_mut().flatten()) {
        if let Some(own) = slot.param.past(way).map(|p| p.into_owned()) {
            slot.param = own;
        }
    }
    let id = module_of(place);
    let book = match place {
        Place::Project => Some(&mut s.routing.master.remotes),
        place => book_mut(&mut s.tracks[track].lane, place),
    };
    let book = book.context("This device is gone")?;
    book.0.retain(|p| p.module != id);
    book.0.extend(mine);
    ensure!(book.valid(), "This device has too many pages");
    Ok(())
}

/// What the knobs are on now.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Focus {
    pub device: usize,
    pub page: usize,
    /// The place being edited.
    pub slot: usize,
}
/// A place as a knob or the page shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub owner: Owner,
    pub param: Param,
    pub name: String,
    pub value: f32,
    pub text: String,
    pub steps: u32,
}

impl Studio {
    /// Notes of an older kind have no instrument among the devices until they
    /// get a clip of their own. The focus stays on the device it is on.
    pub(in crate::studio) fn remote_keep(&mut self, old: &Session) {
        let i = self.now.track;
        let (Some(was), Some(is)) = (old.tracks.get(i), self.now.session.tracks.get(i)) else {
            return;
        };
        if was.lane.sequence.is_some() != is.lane.sequence.is_some() {
            let place = places(&was.lane).into_iter().nth(self.control.focus.device);
            let now = places(&is.lane);
            if let Some(at) = place.and_then(|p| now.iter().position(|q| q.0 == p.0)) {
                self.control.focus.device = at;
            }
        }
    }
    /// The device in focus, with its name.
    pub(super) fn remote_place(&self) -> Option<(Place, String)> {
        let l = &self.now.session.tracks.get(self.now.track)?.lane;
        let all = places(l);
        let at = self.control.focus.device.min(all.len().checked_sub(1)?);
        all.into_iter().nth(at)
    }
    /// Keep the focus on its device where others came or went ahead of it.
    pub(super) fn remote_stay(&mut self) {
        let (s, control) = (&self.now, &mut self.control);
        let at = control.focus.device;
        control.focus.device = control.stay.find(&s.session, s.id, s.track, at);
    }
    pub(in crate::studio) fn remote_pages(&self) -> Vec<Page> {
        let place = self.remote_place().map(|p| p.0);
        place.map_or(vec![], |p| pages(&self.now.session, self.now.track, p))
    }
    /// The page in focus with its position and their number.
    pub(super) fn remote_page(&self) -> Option<(Page, usize, usize)> {
        if let Some(page) = &self.control.glance {
            return Some(page.clone());
        }
        let mut all = self.remote_pages();
        let n = all.len();
        let at = self.control.focus.page.min(n.checked_sub(1)?);
        Some((all.swap_remove(at), at, n))
    }
    /// What one of the eight knobs is on.
    pub(in crate::studio) fn remote(&self, i: usize) -> Option<Shown> {
        self.remote_on(&self.remote_page()?.0, i)
    }
    /// The same of a page that is at hand. A large patch has very many.
    pub(super) fn remote_on(&self, page: &Page, i: usize) -> Option<Shown> {
        let slot = page.slots.get(i)?.clone()?;
        let owner = owner_of(self.now.track, &slot.param);
        self.shown(owner, slot.param, slot.name)
    }
    /// A parameter with its value, under this name or its own.
    pub(super) fn shown(&self, owner: Owner, param: Param, name: String) -> Option<Shown> {
        let info = auto::info(&self.now.session, owner, &param)?;
        let value = self.param_now(owner, &param)?;
        Some(Shown {
            name: if name.is_empty() { info.name } else { name },
            text: info.scale.show(value),
            steps: info.scale.steps(),
            owner,
            param,
            value,
        })
    }
    /// How many steps ahead the last plug-in of the track is.
    #[cfg(test)]
    pub(in crate::studio) fn remote_devices_for_test(&self) -> usize {
        let l = &self.now.session.tracks[self.now.track].lane;
        let all = places(l);
        all.iter()
            .rposition(|p| guest_of(l, p.0).is_some())
            .unwrap_or(0)
    }
    pub(in crate::studio) fn remote_device(&mut self, d: i32) -> Result<()> {
        let t = self.now.session.tracks.get(self.now.track);
        let n = t.map_or(0, |t| places(&t.lane).len());
        ensure!(n > 0, "This track has no devices");
        let at = self.control.focus.device.min(n - 1) as i32;
        self.control.focus = Focus {
            device: (at + d).rem_euclid(n as i32) as usize,
            ..Focus::default()
        };
        self.remote_says();
        Ok(())
    }
    /// A plug-in asks for one of the pages that it has arranged. The knobs
    /// follow if they are on that plug-in, and on its own pages.
    pub(in crate::studio) fn remote_follow(&mut self, uid: u64, page: usize) {
        let l = self.now.session.tracks.get(self.now.track).map(|t| &t.lane);
        let place = self.remote_place().map(|p| p.0);
        let on = l.zip(place).is_some_and(|(l, place)| {
            let own =
                book(l, place).is_none_or(|b| b.0.iter().all(|p| p.module != module_of(place)));
            own && guest_of(l, place).is_some_and(|p| p.uid() == uid)
        });
        if on && self.control.focus.page != page {
            self.control.focus.page = page;
            self.remote_says();
        }
    }
    pub(in crate::studio) fn remote_turn(&mut self, d: i32) -> Result<()> {
        let n = self.remote_pages().len();
        ensure!(n > 0, "This device has no remote controls");
        let at = self.control.focus.page.min(n - 1) as i32;
        self.control.focus.page = (at + d).rem_euclid(n as i32) as usize;
        self.remote_says();
        Ok(())
    }
    fn remote_says(&mut self) {
        let device = self.remote_place().map(|p| p.1).unwrap_or_default();
        self.status = match self.remote_page() {
            Some((page, i, n)) => {
                format!(
                    "Remote controls   •   {device}   •   {} {}/{n}",
                    page.name,
                    i + 1
                )
            }
            None => format!("Remote controls   •   {device} has none"),
        };
    }
    /// Change the page in focus as one undo step.
    fn remote_edit(
        &mut self,
        status: &str,
        edit: impl FnOnce(&mut Vec<Page>, &mut Focus) -> Result<()>,
    ) -> Result<()> {
        ensure!(!self.live.running, commands::LIVE);
        ensure!(!self.capturing(), commands::TAKING);
        let place = self.remote_place().context("This track has no devices")?.0;
        let track = self.now.track;
        let mut focus = self.control.focus;
        let base = self.now.clone();
        let result = change(&mut self.now.session, track, place, |all| {
            focus.page = focus.page.min(all.len().saturating_sub(1));
            edit(all, &mut focus)
        });
        if let Err(e) = result {
            self.now = base;
            return Err(e);
        }
        self.control.focus = focus;
        self.commit(base);
        self.status = status.into();
        Ok(())
    }
    /// Put a parameter on the chosen place, or the next free one.
    fn remote_put(&mut self, param: Param) -> Result<()> {
        let owner = owner_of(self.now.track, &param);
        let name = auto::info(&self.now.session, owner, &param)
            .context("This parameter no longer exists")?
            .label();
        let slot = Slot {
            name: String::new(),
            param,
        };
        self.remote_edit(&format!("Remote control set to {name}"), |all, f| {
            if all.is_empty() {
                all.push(Page {
                    name: "Page 1".into(),
                    ..Page::default()
                });
            }
            all[f.page].slots[f.slot % SLOTS] = Some(slot);
            Ok(())
        })
    }
    /// Give the place being edited the next or previous parameter.
    pub(super) fn remote_choose(&mut self, d: i32) -> Result<()> {
        let place = self.remote_place().context("This track has no devices")?.0;
        let all = params(&self.now.session, self.now.track, place);
        ensure!(!all.is_empty(), "This device has no parameters");
        let slot = self.control.focus.slot % SLOTS;
        let now = self.remote_page().and_then(|p| p.0.slots[slot].clone());
        let at = now.and_then(|n| all.iter().position(|p| *p == n.param));
        let n = all.len() as i32;
        let next = match at {
            Some(i) => (i as i32 + d).rem_euclid(n),
            None if d < 0 => n - 1,
            None => 0,
        };
        self.remote_put(all[next as usize].clone())
    }
    pub(super) fn remote_clear(&mut self) -> Result<()> {
        self.remote_edit("Remote control removed", |all, f| {
            let page = all.get_mut(f.page).context("This device has no pages")?;
            page.slots[f.slot % SLOTS] = None;
            Ok(())
        })
    }
    pub(super) fn remote_add(&mut self) -> Result<()> {
        let module = self.remote_place().map_or(0, |p| module_of(p.0));
        self.remote_edit("Page added", |all, f| {
            f.page = (f.page + 1).min(all.len());
            let page = Page {
                module,
                name: format!("Page {}", all.len() + 1),
                ..Page::default()
            };
            all.insert(f.page, page);
            Ok(())
        })
    }
    pub(super) fn remote_remove(&mut self) -> Result<()> {
        self.remote_edit("Page removed", |all, f| {
            ensure!(all.len() > 1, "Keep at least one page");
            all.remove(f.page);
            f.page = f.page.min(all.len() - 1);
            Ok(())
        })
    }
    /// Back to the pages that are made for the device.
    pub(super) fn remote_reset(&mut self) -> Result<()> {
        self.remote_edit("Pages follow the device again", |all, f| {
            all.clear();
            f.page = 0;
            Ok(())
        })
    }
    /// The name of the page, or of the place being edited.
    pub(in crate::studio) fn remote_label(&self, slot: bool) -> String {
        let Some((page, ..)) = self.remote_page() else {
            return String::new();
        };
        if !slot {
            return page.name;
        }
        let shown = self.remote(self.control.focus.slot % SLOTS);
        shown.map_or(String::new(), |s| s.name)
    }
    pub(in crate::studio) fn remote_rename(&mut self, slot: bool, name: &str) -> Result<()> {
        let name: String = name.trim().chars().take(80).collect();
        self.remote_edit("Renamed", |all, f| {
            let page = all.get_mut(f.page).context("This device has no pages")?;
            if slot {
                let slot = page.slots[f.slot % SLOTS].as_mut();
                slot.context("Choose a parameter first")?.name = name;
            } else {
                page.name = name;
            }
            Ok(())
        })
    }
    /// The parameter with the keyboard focus: that of a control, of a point in
    /// a device's graph, or of a setting on the patch canvas.
    pub(in crate::studio) fn focused_parameter(&self) -> Option<(Owner, Param)> {
        self.focused()
    }
    /// Bind the next control that moves to the one with the keyboard focus.
    pub(in crate::studio) fn learn_focused(&mut self) -> Result<()> {
        let (owner, param) = self
            .focused_parameter()
            .context("Move the focus to a control with a parameter first")?;
        self.learn(owner, param, 1)
    }
    /// Bind the next control that moves to the knob that was last turned in a
    /// plug-in's own window.
    pub(in crate::studio) fn learn_touched(&mut self) -> Result<()> {
        let (owner, param) = self
            .hosted_touched()
            .context("Turn a knob in the window of a plug-in first")?;
        self.learn(owner, param, 1)
    }
    /// Put the control with the keyboard focus on the page of its device.
    pub(in crate::studio) fn remote_take(&mut self) -> Result<()> {
        let (owner, param) = self
            .focused_parameter()
            .context("Move the focus to a control with a parameter first")?;
        ensure!(
            owner == owner_of(self.now.track, &param),
            "Only devices of the selected track have remote controls"
        );
        let l = &self.now.session.tracks[self.now.track].lane;
        let all = places(l);
        let of =
            |p: &(Place, String)| params(&self.now.session, self.now.track, p.0).contains(&param);
        let device = all.iter().position(of);
        let device = device.context("This control belongs to the track, not to a device")?;
        if device != self.control.focus.device {
            self.control.focus = Focus {
                device,
                ..Focus::default()
            };
        }
        let free = self.remote_page().and_then(|p| {
            let mut slots = p.0.slots.iter();
            slots.position(Option::is_none)
        });
        self.control.focus.slot = free.unwrap_or(self.control.focus.slot);
        self.remote_put(param)
    }
}
