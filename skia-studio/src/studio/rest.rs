// SPDX-License-Identifier: GPL-3.0-or-later
//! Deactivation by hand: of tracks and buses, of clips and launcher slots, and
//! of single devices. What a deactivated part means for the engine is in
//! `session/rest.rs`. Here a device is found from whatever has the focus, and
//! plug-ins are asked for their settings before they are let go.
use super::{
    inspector::Field,
    nest::tree::{note_at, Item},
    *,
};
use crate::audio::{
    automation::{self, Owner},
    sound,
};
use session::{
    hosted::{Seat, Spot},
    rig::Way,
};

/// A device that can be deactivated by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// What plays the notes: the program's own instrument or a container.
    Instrument,
    /// The plug-in slot, the modular patch, and a player by position.
    Plugin,
    Patch,
    Player(usize),
    /// A note effect by its place among all, those in others as well, and a pad
    /// of the drum kit.
    Notes(usize),
    Pad(usize),
    /// One of the plain devices, by position.
    Device(usize),
    /// A sound device by its lasting address, also inside of others.
    Module(u16),
    /// A device in a chain of a container, the container, or such a chain, as
    /// the list of devices names them. And a pad of a drum kit in there.
    Within(Way, Item),
    PadIn(Way, usize),
}
impl Part {
    /// The same thing on another chain of the track.
    fn under(self, way: Way, l: &session::Lane) -> Self {
        if way == Way::default() {
            return self;
        }
        let item = match self {
            Part::Instrument => Item::Instrument,
            Part::Plugin => Item::Plugin,
            Part::Patch => Item::Patch,
            Part::Player(n) => Item::Player(n),
            Part::Notes(n) => match automation::note_ids(l).get(n) {
                Some(id) => Item::Notes(*id),
                None => return self,
            },
            Part::Pad(n) => return Part::PadIn(way, n),
            Part::Device(n) => Item::Insert(n),
            Part::Module(id) => Item::Module(id),
            Part::Within(..) | Part::PadIn(..) => return self,
        };
        Part::Within(way, item)
    }
    /// The chain it is in, and what it is there.
    fn split(self) -> (Way, Self) {
        match self {
            Part::Within(way, item) => (
                way,
                match item {
                    Item::Instrument => Part::Instrument,
                    Item::Plugin => Part::Plugin,
                    Item::Patch => Part::Patch,
                    Item::Player(n) => Part::Player(n),
                    Item::Insert(n) => Part::Device(n),
                    Item::Module(id) => Part::Module(id),
                    _ => self,
                },
            ),
            Part::PadIn(way, n) => (way, Part::Pad(n)),
            _ => (Way::default(), self),
        }
    }
}
const NONE: &str = "Move the focus to a device first";
const GONE: &str = "This device is gone";

fn module(p: &mut sound::Patch, id: u16) -> Option<&mut bool> {
    let at = p.index_of(id)?;
    Some(&mut p.module_mut(at)?.off)
}
/// Whether a device of a chain is deactivated, by itself.
fn state(l: &session::Lane, part: Part) -> Option<bool> {
    Some(match part {
        Part::Instrument => match l.rigged() {
            Some(r) => r.off,
            None => l.sequence.is_some().then_some(l.rest.instrument)?,
        },
        Part::Plugin => l.plugin.is_some().then_some(l.rest.plugin)?,
        Part::Patch => (!l.modular.nodes.is_empty()).then_some(l.rest.patch)?,
        Part::Player(n) => l.players.get(n)?.off,
        Part::Notes(n) => l.sequence.as_ref()?.fx.get(n)?.off,
        Part::Pad(n) => {
            let patch = l.sequence.as_ref()?.patch.as_ref()?;
            let kit = patch.kind == audio::instruments::Kind::Drums;
            kit.then(|| patch.pad_off(n))?
        }
        Part::Device(n) => l.chain.get(n)?.off,
        Part::Module(id) => l.sound.module(l.sound.index_of(id)?)?.off,
        Part::Within(_, Item::Notes(id)) => return state(l, Part::Notes(note_at(l, id)?)),
        Part::Within(_, Item::Rig) => l.rig.as_ref()?.off,
        Part::Within(_, Item::Cell(id)) => l.rig.as_ref()?.cell(id)?.off,
        Part::Within(..) | Part::PadIn(..) => return None,
    })
}
/// Switch it over.
fn turn(l: &mut session::Lane, part: Part, off: bool) -> Option<()> {
    let old = match part {
        Part::Instrument => match l.rig.as_mut().filter(|r| !r.kind.beside()) {
            Some(r) => &mut r.off,
            None => l.sequence.is_some().then_some(&mut l.rest.instrument)?,
        },
        Part::Plugin => l.plugin.is_some().then_some(&mut l.rest.plugin)?,
        Part::Patch => (!l.modular.nodes.is_empty()).then_some(&mut l.rest.patch)?,
        Part::Player(n) => &mut l.players.get_mut(n)?.off,
        Part::Notes(n) => &mut l.sequence.as_mut()?.fx.get_mut(n)?.off,
        Part::Pad(n) => {
            l.sequence.as_mut()?.patch.as_mut()?.rest_pad(n, off);
            return Some(());
        }
        Part::Device(n) => &mut l.chain.get_mut(n)?.off,
        Part::Module(id) => module(&mut l.sound, id)?,
        Part::Within(_, Item::Notes(id)) => {
            let at = note_at(l, id)?;
            return turn(l, Part::Notes(at), off);
        }
        Part::Within(_, Item::Rig) => &mut l.rig.as_mut()?.off,
        Part::Within(_, Item::Cell(id)) => &mut l.rig.as_mut()?.cell_mut(id)?.off,
        Part::Within(..) | Part::PadIn(..) => return None,
    };
    *old = off;
    Some(())
}
/// The same for any owner. Notes that are kept as audio are printed anew.
fn turn_in(s: &mut Session, owner: Owner, part: Part, off: bool) -> Result<()> {
    let i = match (owner, part) {
        (Owner::Bus(id), Part::Module(m)) => {
            let at = s.routing.index(id).context(GONE)?;
            *module(&mut s.routing.buses[at].effects, m).context(GONE)? = off;
            return Ok(());
        }
        (Owner::Track(i) | Owner::Clip(i, _), _) => i,
        _ => bail!(GONE),
    };
    let old = s.tracks.get(i).context(GONE)?.clone();
    let (way, part) = part.split();
    let l = s.tracks[i].lane.within_mut(way.path()).context(GONE)?;
    turn(l, part, off).context(GONE)?;
    s.reprint(i, &old)
}

impl Studio {
    /// Whether a device is deactivated, if there is one.
    pub(super) fn part_state(&self, owner: Owner, part: Part) -> Option<bool> {
        let s = &self.now.session;
        match (owner, part) {
            (Owner::Bus(id), Part::Module(m)) => {
                let p = &s.routing.bus(id)?.effects;
                Some(p.module(p.index_of(m)?)?.off)
            }
            (Owner::Track(i) | Owner::Clip(i, _), part) => {
                let (way, part) = part.split();
                state(s.tracks.get(i)?.lane.within(way.path())?, part)
            }
            _ => None,
        }
    }
    pub(super) fn part_off(&self, owner: Owner, part: Part) -> bool {
        self.part_state(owner, part) == Some(true)
    }
    /// A hosted plug-in that is deactivated, by itself or with what it is in.
    pub(super) fn seat_off(&self, seat: Seat) -> bool {
        self.now.session.plugin_rests(seat)
    }
    /// A device of the chain on show.
    fn on_show(&self, part: Part) -> Part {
        match self.lane() {
            Some(l) => part.under(self.way(), l),
            None => part,
        }
    }
    fn seat_part(&self, seat: Seat) -> Part {
        let part = match seat.spot {
            Spot::Own => Part::Plugin,
            Spot::Player(n) => Part::Player(n),
            Spot::Module(id) => Part::Module(id),
        };
        match self.lane_at(seat.way) {
            Ok(l) => part.under(seat.way, l),
            Err(_) => part,
        }
    }
    /// The rows of the list of devices that are chosen, if the focus is there.
    fn rows_aimed(&self) -> Vec<Part> {
        let chosen = self.tree_ready() || self.tab == Tab::Devices && self.tree_cursor().is_some();
        let away = self.inspector.focus || self.mixer_ready();
        if !chosen || away {
            return vec![];
        }
        let rows = self.chosen_devices().into_iter();
        rows.map(|r| Part::Within(r.way, r.item)).collect()
    }
    /// The device with the focus, wherever that is.
    pub(super) fn part_here(&self) -> Option<(Owner, Part)> {
        let (owner, part) = self.part_aimed()?;
        self.part_state(owner, part).map(|_| (owner, part))
    }
    fn part_aimed(&self) -> Option<(Owner, Part)> {
        let track = Owner::Track(self.now.track);
        let lane = self.lane();
        if self.inspector.focus {
            return self.part_of_field(self.inspector.rows.get(self.inspector.at)?.field);
        }
        if self.mixer_ready() {
            let mixer::Spot::Insert(k) = self.mixer.spot else {
                return None;
            };
            let slot = self.mixer.strips.get(self.mixer.at)?.inserts.get(k)?.slot;
            return self.insert_part(self.mixer.at, slot);
        }
        match self.tab {
            Tab::Tools(6) if self.hosted_open() => {
                let seat = self.hosted_seat()?.0;
                Some((seat.owner.host(), self.seat_part(seat)))
            }
            Tab::Tools(6) => {
                let part = Part::Module(self.sound_here()?);
                Some(match self.sound_owner() {
                    Owner::Bus(id) => (Owner::Bus(id), part),
                    owner => (owner, self.on_show(part)),
                })
            }
            Tab::Tools(11) => match self.patch_home() {
                super::patch::Home::Track => Some((track, self.on_show(Part::Patch))),
                super::patch::Home::Notes(k) => Some((track, self.on_show(Part::Notes(k)))),
            },
            Tab::Tools(3) if self.container_open() => {
                let (way, r, at) = self.container()?;
                let cell = matches!(self.tree_cursor(), Some(Item::Cell(_)));
                let item = match r.cells.get(at).filter(|_| cell) {
                    Some(c) => Item::Cell(c.id),
                    None => Item::Rig,
                };
                Some((track, Part::Within(way, item)))
            }
            Tab::Tools(3) => {
                let pad = self.inst().filter(|s| {
                    use super::midi::instrument::Page;
                    matches!(s.page, Page::Pads | Page::Mixer | Page::PadStretch)
                });
                let part = match (self.fx_at(), pad) {
                    (Some(k), _) => Part::Notes(k),
                    (_, Some(s)) => Part::Pad(s.pad),
                    _ => Part::Instrument,
                };
                Some((track, self.on_show(part)))
            }
            Tab::Devices if !self.rows_aimed().is_empty() => {
                Some((track, *self.rows_aimed().first()?))
            }
            Tab::Devices if lane.is_some_and(|l| !l.chain.is_empty()) => {
                Some((track, self.on_show(Part::Device(self.device_at()))))
            }
            _ => None,
        }
    }
    /// The device behind a row of the inspector.
    pub(super) fn part_of_field(&self, field: Field) -> Option<(Owner, Part)> {
        let part = match field {
            Field::Instrument | Field::Preset => Part::Instrument,
            Field::Device | Field::Power | Field::Amount => Part::Device(self.device_at()),
            Field::Module(id) => Part::Module(id),
            Field::Patch => Part::Patch,
            Field::Plugin => Part::Plugin,
            Field::Player(n) => Part::Player(n),
            Field::Nested(way, item) => Part::Within(way, item),
            Field::Knob(uid, _) => return self.part_of(uid),
            _ => return None,
        };
        let here = self.arrange.folder.is_none();
        here.then_some((Owner::Track(self.now.track), part))
    }
    fn part_of(&self, uid: u64) -> Option<(Owner, Part)> {
        let seat = self.now.session.seat_of(uid)?;
        Some((seat.owner.host(), self.seat_part(seat)))
    }
    /// The device behind an insert of a strip.
    pub(super) fn insert_part(&self, n: usize, slot: mixer::Slot) -> Option<(Owner, Part)> {
        use mixer::{Lane, Slot};
        let s = &self.now.session;
        let lane = self.mixer.strips.get(n)?.lane;
        let (owner, sound) = match lane {
            Lane::Track(i) => (Owner::Track(i), &s.tracks.get(i)?.lane.sound),
            Lane::Folder(_, id) | Lane::Bus(id) => (Owner::Bus(id), &s.routing.bus(id)?.effects),
            Lane::Layer(i, way) => (
                Owner::Track(i),
                &s.tracks.get(i)?.lane.within(way.path())?.sound,
            ),
            Lane::Stem(_) | Lane::Pad(..) => return None,
        };
        let part = match slot {
            Slot::Plugin => Part::Plugin,
            Slot::Player(n) => Part::Player(n),
            Slot::Patch => Part::Patch,
            Slot::Module(k) => Part::Module(sound.modules.get(k)?.id),
            Slot::Device(k) => Part::Device(k),
            Slot::Nested(way, item) => Part::Within(way, item),
        };
        Some((owner, part))
    }
    pub(super) fn part_turn(&mut self, owner: Owner, part: Part) -> Result<()> {
        self.parts_turn(owner, &[part])
    }
    pub(super) fn item_rest(&mut self, way: Way, item: Item, off: bool) -> Result<()> {
        let part = Part::Within(way, item);
        self.parts_rest(Owner::Track(self.now.track), &[part], off)
    }
    /// Rows of the list of devices.
    pub(super) fn rows_rest(&mut self, rows: &[nest::tree::Row], off: bool) -> Result<()> {
        let parts: Vec<_> = rows.iter().map(|r| Part::Within(r.way, r.item)).collect();
        self.parts_rest(Owner::Track(self.now.track), &parts, off)
    }
    /// Deactivate devices or bring them back. They all follow the first.
    fn parts_turn(&mut self, owner: Owner, parts: &[Part]) -> Result<()> {
        let first = *parts.first().context(NONE)?;
        let off = self.part_state(owner, first).context(NONE)?;
        self.parts_rest(owner, parts, !off)
    }
    pub(super) fn parts_rest(&mut self, owner: Owner, parts: &[Part], off: bool) -> Result<()> {
        self.restable()?;
        let (on, parts) = (!off, parts.to_vec());
        self.rest_change(
            if on {
                "Reactivate device"
            } else {
                "Deactivate device"
            },
            |s| parts.iter().try_for_each(|p| turn_in(s, owner, *p, off)),
        )?;
        self.status = match (parts.len(), on) {
            (1, true) => say("Device active again, as it was").into(),
            (1, false) => {
                say("Device deactivated   •   It takes no processing and keeps its settings").into()
            }
            (n, true) => said!("{n} devices active again, as they were", n),
            (n, false) => said!("{n} devices deactivated   •   They keep their settings", n),
        };
        Ok(())
    }
    pub(super) fn part_turn_here(&mut self) -> Result<()> {
        let (owner, part) = self.part_here().context(NONE)?;
        match self.rows_aimed() {
            rows if rows.first() == Some(&part) => self.parts_turn(owner, &rows),
            _ => self.part_turn(owner, part),
        }
    }
    pub(super) fn part_refusal(&self) -> Option<&'static str> {
        let none = || self.part_here().is_none().then_some(NONE);
        self.rest_refusal().or_else(none)
    }

    // ------------------------------------------------- tracks, buses, clips

    /// Deactivate the selected tracks, or bring them back. They all follow the
    /// first.
    pub(super) fn strips_turn_here(&mut self) -> Result<()> {
        let (tracks, buses) = self.aim_strips()?;
        self.strips_turn(&tracks, &buses)
    }
    pub(super) fn strips_turn(&mut self, tracks: &[usize], buses: &[u16]) -> Result<()> {
        self.restable()?;
        let s = &self.now.session;
        let track = tracks.first().and_then(|i| s.tracks.get(*i));
        let bus = buses.first().and_then(|id| s.routing.bus(*id));
        let off = track.map(|t| t.lane.rest.track).or(bus.map(|b| b.off));
        let off = !off.context("Select a track first")?;
        self.strips_off(tracks, buses, off)?;
        self.status = match off {
            true => "Deactivated   •   It takes no processing until it is active again",
            false => "Active again, as it was",
        }
        .into();
        Ok(())
    }
    pub(super) fn strips_off(&mut self, tracks: &[usize], buses: &[u16], off: bool) -> Result<()> {
        self.rest_change(if off { "Deactivate" } else { "Reactivate" }, |s| {
            for i in tracks {
                let t = s.tracks.get_mut(*i).context("This track is gone")?;
                t.lane.rest.track = off;
            }
            let mine = |b: &&mut audio::routing::Bus| buses.contains(&b.id);
            s.routing
                .buses
                .iter_mut()
                .filter(mine)
                .for_each(|b| b.off = off);
            Ok(())
        })
    }
    /// The selected clips, or the slot with the focus on the launcher page.
    pub(super) fn clips_turn_here(&mut self) -> Result<()> {
        if self.slot_first() {
            let (i, j) = (self.now.track, self.live.slot);
            if let Some((_, x)) = self.sweep_shown() {
                return self.slot_off(i, j, !x.off);
            }
            let t = self.now.session.tracks.get(i);
            let c = t
                .and_then(|t| t.lane.slot(j))
                .context("This slot is empty")?;
            return self.slot_off(i, j, !c.off);
        }
        let clips = self.picked();
        let (i, j) = *clips.first().context("Select a clip first")?;
        let off = !self.now.session.tracks[i].lane.clips[j].off;
        self.rest_change(
            if off {
                "Deactivate clip"
            } else {
                "Reactivate clip"
            },
            |s| {
                for &(i, j) in &clips {
                    s.tracks[i].lane.clips[j].off = off;
                }
                Ok(())
            },
        )
    }
    pub(super) fn slot_off(&mut self, i: usize, j: usize, off: bool) -> Result<()> {
        let says = match off {
            true => "Slot deactivated",
            false => "Slot active again",
        };
        match self.sweep_here() {
            Some((rail, j)) => self.grid_change(says, |s| s.edit_sweep(rail, j, |x| x.off = off)),
            None => self.grid_change(says, |s| s.edit_slot(i, j, |c| c.off = off)),
        }
    }
    /// Keys of the launcher go to its slots.
    pub(super) fn slot_first(&self) -> bool {
        let slot = !self.live.head || self.sweep_here().is_some();
        self.grid_ready() && !self.arrange.focus && !self.inspector.focus && slot
    }
    pub(super) fn clips_turn_refusal(&self) -> Option<&'static str> {
        if let Some(why) = self.rest_refusal() {
            return Some(why);
        }
        if self.slot_first() {
            let t = self.now.session.tracks.get(self.now.track);
            let c = t.and_then(|t| t.lane.slot(self.live.slot));
            let empty = c.is_none() && self.sweep_here().is_none();
            return empty.then_some("This slot is empty");
        }
        let none = self.picked().is_empty();
        none.then_some("Select a clip first")
    }
    /// Why nothing can be deactivated or brought back now.
    pub(super) fn rest_refusal(&self) -> Option<&'static str> {
        let live = self.live.take.is_some() || self.live.dub.is_some();
        let taking = self.capturing() || live;
        taking.then_some(commands::TAKING)
    }
    /// Nothing is recorded onto a track that is not there for the engine.
    pub(super) fn recordable(&self, track: usize) -> Result<()> {
        let t = self.now.session.tracks.get(track);
        match t.filter(|t| t.lane.rest.track) {
            Some(t) => bail!(
                "{name} is deactivated. Reactivate it before recording on it",
                name = t.lane.name
            ),
            None => Ok(()),
        }
    }
    fn restable(&self) -> Result<()> {
        self.rest_refusal().map_or(Ok(()), |why| bail!(why))
    }
    /// One undoable change to what is deactivated. Plug-ins say what they have
    /// not told yet, and those that are not needed any more are let go. Clips
    /// of the launcher play on: the engine takes a new plan while it runs.
    fn rest_change(
        &mut self,
        label: &str,
        change: impl FnOnce(&mut Session) -> Result<()>,
    ) -> Result<()> {
        self.restable()?;
        self.hosted_flush();
        if self.live.running {
            let mut next = self.now.clone();
            change(&mut next.session)?;
            next.session.check_whole()?;
            let base = std::mem::replace(&mut self.now, next);
            self.saying = Some(label.into());
            self.commit_step(base);
            self.saying = None;
            self.rebuild()?;
            self.status = said!("{label}   •   Ctrl+Z to undo", label = known(label));
        } else {
            self.arrange_change(label, change)?;
        }
        self.hosted_release_off();
        Ok(())
    }
}
#[cfg(test)]
#[path = "rest_tests.rs"]
mod tests;
