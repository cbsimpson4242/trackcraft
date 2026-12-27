// SPDX-License-Identifier: GPL-3.0-or-later
//! Deactivation by hand: of tracks and buses, of clips and launcher slots, and
//! of single devices. What a deactivated part means for the engine is in
//! `session/rest.rs`. Here a device is found from whatever has the focus, and
//! plug-ins are asked for their settings before they are let go.
use super::{inspector::Field, *};
use crate::audio::{automation::Owner, sound};
use anyhow::bail;
use session::hosted::{Seat, Spot};

/// A device that can be deactivated by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The program's own instrument.
    Instrument,
    /// The plug-in slot, the modular patch, and a player by position.
    Plugin,
    Patch,
    Player(usize),
    /// A note effect by position, and a pad of the drum kit.
    Notes(usize),
    Pad(usize),
    /// One of the plain devices, by position.
    Device(usize),
    /// A sound device by its lasting address, also inside of splits.
    Module(u16),
}
impl Part {
    /// Whether the notes of the track are printed anew without it.
    fn printed(self) -> bool {
        matches!(self, Part::Notes(_) | Part::Pad(_))
    }
}
const NONE: &str = "Move the focus to a device first";

/// The switch of a device.
fn switch(s: &mut Session, owner: Owner, part: Part) -> Option<&mut bool> {
    fn module(p: &mut sound::Patch, id: u16) -> Option<&mut bool> {
        let at = p.index_of(id)?;
        Some(&mut p.module_mut(at)?.off)
    }
    match (owner, part) {
        (Owner::Bus(id), Part::Module(m)) => {
            let at = s.routing.index(id)?;
            module(&mut s.routing.buses[at].effects, m)
        }
        (Owner::Track(i) | Owner::Clip(i, _), part) => {
            let l = &mut s.tracks.get_mut(i)?.lane;
            match part {
                Part::Instrument => l.sequence.is_some().then_some(&mut l.rest.instrument),
                Part::Plugin => l.plugin.is_some().then_some(&mut l.rest.plugin),
                Part::Patch => (!l.modular.nodes.is_empty()).then_some(&mut l.rest.patch),
                Part::Player(n) => Some(&mut l.players.get_mut(n)?.off),
                // Those have a way of their own, as notes are printed anew.
                Part::Notes(_) | Part::Pad(_) => None,
                Part::Device(n) => Some(&mut l.chain.get_mut(n)?.off),
                Part::Module(id) => module(&mut l.sound, id),
            }
        }
        _ => None,
    }
}

/// The switch of what the notes of a track go through.
fn turn_notes(s: &mut session::Sequence, part: Part) -> Option<()> {
    match part {
        Part::Notes(n) => {
            let d = s.fx.0.get_mut(n)?;
            d.off = !d.off;
        }
        Part::Pad(n) => {
            let p = s.patch.as_mut()?;
            p.rest_pad(n, !p.pad_off(n));
        }
        _ => return None,
    }
    Some(())
}

impl Studio {
    /// Whether a device is deactivated, if there is one.
    fn part_state(&self, owner: Owner, part: Part) -> Option<bool> {
        let s = &self.now.session;
        let module = |p: &sound::Patch, id| Some(p.module(p.index_of(id)?)?.off);
        match (owner, part) {
            (Owner::Bus(id), Part::Module(m)) => module(&s.routing.bus(id)?.effects, m),
            (Owner::Track(i) | Owner::Clip(i, _), part) => {
                let l = &s.tracks.get(i)?.lane;
                match part {
                    Part::Instrument => l.sequence.is_some().then_some(l.rest.instrument),
                    Part::Plugin => l.plugin.is_some().then_some(l.rest.plugin),
                    Part::Patch => (!l.modular.nodes.is_empty()).then_some(l.rest.patch),
                    Part::Player(n) => Some(l.players.get(n)?.off),
                    Part::Notes(n) => Some(l.sequence.as_ref()?.fx.0.get(n)?.off),
                    Part::Pad(n) => {
                        let patch = l.sequence.as_ref()?.patch.as_ref()?;
                        let kit = patch.kind == audio::instruments::Kind::Drums;
                        kit.then(|| patch.pad_off(n))
                    }
                    Part::Device(n) => Some(l.chain.get(n)?.off),
                    Part::Module(id) => module(&l.sound, id),
                }
            }
            _ => None,
        }
    }
    pub(super) fn part_off(&self, owner: Owner, part: Part) -> bool {
        self.part_state(owner, part) == Some(true)
    }
    /// A hosted plug-in that is deactivated, by itself or with its track.
    pub(super) fn seat_off(&self, seat: Seat) -> bool {
        let s = &self.now.session;
        let whole = match seat.owner.host() {
            Owner::Bus(id) => s.routing.bus(id).is_some_and(|b| b.off),
            Owner::Track(i) | Owner::Clip(i, _) => {
                s.tracks.get(i).is_some_and(|t| t.lane.rest.track)
            }
        };
        let part = match seat.spot {
            Spot::Own => Part::Plugin,
            Spot::Player(n) => Part::Player(n),
            Spot::Module(id) => Part::Module(id),
        };
        whole || self.part_off(seat.owner.host(), part)
    }
    /// The device with the focus, wherever that is.
    pub(super) fn part_here(&self) -> Option<(Owner, Part)> {
        let (owner, part) = self.part_aimed()?;
        self.part_state(owner, part).map(|_| (owner, part))
    }
    fn part_aimed(&self) -> Option<(Owner, Part)> {
        let track = Owner::Track(self.now.track);
        let lane = self.now.session.tracks.get(self.now.track);
        let lane = lane.map(|t| &t.lane);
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
                Some((seat.owner.host(), spot_part(seat.spot)))
            }
            Tab::Tools(6) => Some((self.sound_owner(), Part::Module(self.sound_here()?))),
            Tab::Tools(11) => match self.patch_home() {
                super::patch::Home::Track => Some((track, Part::Patch)),
                super::patch::Home::Notes(k) => Some((track, Part::Notes(k))),
            },
            Tab::Tools(3) => {
                let pad = self.inst().filter(|s| {
                    use super::midi::instrument::Page;
                    matches!(s.page, Page::Pads | Page::Mixer)
                });
                let part = match (self.fx_at(), pad) {
                    (Some(k), _) => Part::Notes(k),
                    (_, Some(s)) => Part::Pad(s.pad),
                    _ => Part::Instrument,
                };
                Some((track, part))
            }
            Tab::Devices if lane.is_some_and(|l| !l.chain.is_empty()) => {
                Some((track, Part::Device(self.device_at())))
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
            Field::Knob(uid, _) => return self.part_of(uid),
            _ => return None,
        };
        let here = self.arrange.folder.is_none();
        here.then_some((Owner::Track(self.now.track), part))
    }
    fn part_of(&self, uid: u64) -> Option<(Owner, Part)> {
        let seat = self.now.session.seat_of(uid)?;
        Some((seat.owner.host(), spot_part(seat.spot)))
    }
    /// The device behind an insert of a strip.
    pub(super) fn insert_part(&self, n: usize, slot: mixer::Slot) -> Option<(Owner, Part)> {
        use mixer::{Lane, Slot};
        let s = &self.now.session;
        let lane = self.mixer.strips.get(n)?.lane;
        let (owner, sound) = match lane {
            Lane::Track(i) => (Owner::Track(i), &s.tracks.get(i)?.lane.sound),
            Lane::Folder(_, id) | Lane::Bus(id) => (Owner::Bus(id), &s.routing.bus(id)?.effects),
        };
        let part = match slot {
            Slot::Plugin => Part::Plugin,
            Slot::Player(n) => Part::Player(n),
            Slot::Patch => Part::Patch,
            Slot::Module(k) => Part::Module(sound.modules.get(k)?.id),
            Slot::Device(k) => Part::Device(k),
        };
        Some((owner, part))
    }
    pub(super) fn part_turn(&mut self, owner: Owner, part: Part) -> Result<()> {
        self.restable()?;
        let on = self.part_off(owner, part);
        self.rest_change(
            if on {
                "Reactivate device"
            } else {
                "Deactivate device"
            },
            |s| {
                const GONE: &str = "This device is gone";
                if let (Owner::Track(i) | Owner::Clip(i, _), true) = (owner, part.printed()) {
                    let t = s.tracks.get(i).context(GONE)?;
                    let (voice, swing) = (t.lane.voice, t.lane.swing);
                    let mut seq = t.sequence()?;
                    turn_notes(&mut seq, part).context(GONE)?;
                    return s.resequence(i, seq, voice, swing);
                }
                let off = switch(s, owner, part).context(GONE)?;
                *off = !*off;
                Ok(())
            },
        )?;
        self.status = match on {
            true => "Device active again, as it was",
            false => "Device deactivated   •   It takes no processing and keeps its settings",
        }
        .into();
        Ok(())
    }
    pub(super) fn part_turn_here(&mut self) -> Result<()> {
        let (owner, part) = self.part_here().context(NONE)?;
        self.part_turn(owner, part)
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
        self.grid_change(says, |s| s.edit_slot(i, j, |c| c.off = off))
    }
    /// Keys of the launcher go to its slots.
    pub(super) fn slot_first(&self) -> bool {
        self.grid_ready() && !self.arrange.focus && !self.inspector.focus && !self.live.head
    }
    pub(super) fn clips_turn_refusal(&self) -> Option<&'static str> {
        if let Some(why) = self.rest_refusal() {
            return Some(why);
        }
        if self.slot_first() {
            let t = self.now.session.tracks.get(self.now.track);
            let c = t.and_then(|t| t.lane.slot(self.live.slot));
            return c.is_none().then_some("This slot is empty");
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
                "{} is deactivated. Reactivate it before recording on it",
                t.lane.name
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
            self.status = format!("{label}   •   Ctrl+Z to undo");
        } else {
            self.arrange_change(label, change)?;
        }
        self.hosted_release_off();
        Ok(())
    }
}
fn spot_part(spot: Spot) -> Part {
    match spot {
        Spot::Own => Part::Plugin,
        Spot::Player(n) => Part::Player(n),
        Spot::Module(id) => Part::Module(id),
    }
}

#[cfg(test)]
#[path = "rest_tests.rs"]
mod tests;
