// SPDX-License-Identifier: GPL-3.0-or-later
//! What can be done to devices at any level: add, replace, remove, copy, move,
//! put into a container and take out of it. Every one of these is a single
//! step of the history, and leaves the new device chosen.
use super::{
    tree::{note_at, Family, Item, Row},
    *,
};
use crate::{
    audio::{
        automation as auto, instruments,
        plugins::Plugin,
        sound::{self, catalog, nest::Spot, Module},
    },
    session::{
        hosted, notefx,
        rig::{self, Berth, Parcel},
        Track,
    },
};
use arrange::{count, Copied};

const KEPT: &str = "A chain keeps an instrument. Shift+Insert replaces it";
const GONE: &str = "This device is gone";
const PLAYERS: &str =
    "Note plug-ins go into the chains of a container, each ahead of its instrument";
const LAYER: &str = "This chain is gone";
pub(super) const HOLDS_NOTHING: &str = "Nothing fits into this device";

/// Something new for a chain.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum New {
    Notes(notefx::Kind),
    Module(sound::Kind),
    Rig(rig::Kind),
    /// None is the plain synthesizer.
    Instrument(Option<instruments::Kind>),
    /// One more chain in the container around.
    Layer,
    /// A plug-in from a file that is chosen next.
    Plugin,
}
/// Where it goes, seen from the chosen device.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Where {
    #[default]
    Behind,
    Inside,
    Instead,
    /// Around what is chosen.
    Around,
}
/// A place that devices can be moved to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    Module(Way, Spot),
    Notes(Way, Berth),
    /// In this container, with so many chains before it.
    Cell(Way, usize),
    /// Among the hosted note effects of a chain, or the older devices.
    Player(Way, usize),
    Insert(usize),
}

fn lane(t: &mut Track, way: Way) -> Result<&mut Lane> {
    t.lane.within_mut(way.path()).context(LAYER)
}
fn rig_at(t: &mut Track, way: Way) -> Result<&mut rig::Rig> {
    let l = lane(t, way)?;
    Ok(l.rig.as_mut().context("There is no container here")?)
}
fn fx(l: &mut Lane) -> Result<&mut notefx::Chain> {
    let q = l.sequence.as_mut();
    Ok(&mut q.context("Only a track with notes has note effects")?.fx)
}
/// Where a sound device goes: into which chain, and what comes before it.
fn module_spot(l: &Lane, way: Way, item: Item, to: Where) -> Result<(Way, Spot)> {
    let end = |l: &Lane| Spot {
        home: None,
        at: l.sound.modules.len(),
    };
    let first = Spot { home: None, at: 0 };
    let p = &l.sound;
    let inside = |id: u16, n: usize| {
        let chain = p.chain(Some((id, n))).context(LAYER)?;
        anyhow::Ok(Spot {
            home: Some((id, n)),
            at: chain.len(),
        })
    };
    Ok(match item {
        Item::Cell(id) => {
            let inner = l.rig.as_ref().and_then(|r| r.cell(id)).context(LAYER)?;
            (way.then(id), end(&inner.lane))
        }
        Item::Chain(id, n) => (way, inside(id, n)?),
        Item::Module(id) => {
            let i = p.index_of(id).context(GONE)?;
            let m = p.module(i).context(GONE)?;
            // A layer holds devices and has only layers beside it.
            if to == Where::Inside || m.kind == sound::Kind::Layer {
                ensure!(m.contains(), HOLDS_NOTHING);
                (way, inside(id, 0)?)
            } else {
                let s = p.spot(i).context(GONE)?;
                (way, Spot { at: s.at + 1, ..s })
            }
        }
        Item::Rig if to == Where::Inside => {
            let (home, inner) = first_layer(l, way)?;
            (home, end(inner))
        }
        _ if to == Where::Inside => anyhow::bail!(HOLDS_NOTHING),
        Item::Insert(_) => (way, end(l)),
        _ => (way, first),
    })
}
/// What goes into a container of instruments goes into its first layer.
fn first_layer(l: &Lane, way: Way) -> Result<(Way, &Lane)> {
    let all = l.rig.as_ref().map(|r| r.cells.as_slice());
    let c = all.and_then(|c| c.first()).context(LAYER)?;
    Ok((way.then(c.id), &c.lane))
}
/// The same for a note effect.
fn note_berth(l: &Lane, way: Way, item: Item, to: Where) -> Result<(Way, Berth)> {
    let len = |l: &Lane| l.sequence.as_ref().map_or(0, |q| q.fx.0.len());
    let end = |l: &Lane| Berth {
        home: None,
        at: len(l),
    };
    Ok(match item {
        Item::Cell(id) => {
            let inner = l.rig.as_ref().and_then(|r| r.cell(id)).context(LAYER)?;
            (way.then(id), end(&inner.lane))
        }
        Item::Notes(id) => {
            let all = &l.sequence.as_ref().context(GONE)?.fx;
            let d = note_at(l, id).and_then(|at| all.get(at)).context(GONE)?;
            if to == Where::Inside || d.kind == notefx::Kind::Layer {
                ensure!(d.kind.holds(), HOLDS_NOTHING);
                let at = d.inside().len();
                (way, Berth { home: Some(id), at })
            } else {
                let b = all.berth(id).context(GONE)?;
                (way, Berth { at: b.at + 1, ..b })
            }
        }
        Item::Rig if to == Where::Inside => {
            let (home, inner) = first_layer(l, way)?;
            (home, end(inner))
        }
        _ if to == Where::Inside => anyhow::bail!(HOLDS_NOTHING),
        _ => (way, end(l)),
    })
}
/// An instrument with the first of its factory sounds.
fn fresh(kind: instruments::Kind) -> instruments::Patch {
    instruments::factory(kind).swap_remove(0)
}
/// A cell's own instrument.
fn instrument(kind: Option<instruments::Kind>) -> Lane {
    let mut l = Lane::cell(String::new());
    if let (Some(q), Some(k)) = (&mut l.sequence, kind) {
        q.play_with(fresh(k));
    }
    l
}
/// Let the instrument of a chain play this sound with its samples, if there is
/// one, and forget samples that nothing plays any more.
fn begin_with(
    t: &mut Track,
    way: Way,
    own: Option<(instruments::Patch, session::bank::Bank)>,
) -> Result<()> {
    if let Some((mut patch, bank)) = own {
        let first = t.bank.len() as u16;
        patch.renumber(|i| first + i);
        t.bank.extend(bank);
        let q = lane(t, way)?.sequence.as_mut();
        q.context("Only a track with notes has an instrument")?
            .play_with(patch);
    }
    t.compact_bank()
}
/// Random choices need a seed that no other track has.
fn seeded(t: &mut Track, seed: u32) {
    if let Some(q) = t.lane.sequence.as_mut().filter(|q| q.seed == 0) {
        q.seed = seed;
    }
}
/// What a new device is called.
pub fn title(new: New) -> &'static str {
    match new {
        New::Notes(notefx::Kind::Selector) => "Note selector",
        New::Notes(notefx::Kind::Receiver) => "Note receiver",
        New::Notes(k) => k.name(),
        New::Module(k) => catalog::title(k),
        New::Rig(k) => k.name(),
        New::Instrument(Some(k)) => k.name(),
        New::Instrument(None) => "Synth",
        New::Layer => "Layer",
        New::Plugin => "Hosted plug-in",
    }
}

impl Track {
    /// Put a checked plug-in where the chosen device is: an effect among the
    /// sound devices, an instrument in place of the one there or in a layer of
    /// its own, and a note effect ahead of the instrument.
    pub(in crate::studio) fn put_plugin(
        &mut self,
        way: Way,
        item: Item,
        to: Where,
        plugin: Plugin,
        bpm: session::Bpm,
    ) -> Result<(Way, Item)> {
        let home = match item {
            Item::Cell(id) => way.then(id),
            _ => way,
        };
        let role = hosted::role(&plugin);
        if role != hosted::Role::Effect {
            with_notes(self, bpm)?;
        }
        match role {
            hosted::Role::Effect => {
                let l = lane(self, way)?;
                let (home, spot) = match (to, item) {
                    (Where::Instead, Item::Module(id)) => {
                        let i = l.sound.index_of(id).context(GONE)?;
                        ensure!(
                            l.sound
                                .module(i)
                                .is_some_and(|m| m.kind != sound::Kind::Layer),
                            "Replace the devices in this layer, or its container"
                        );
                        let spot = l.sound.spot(i).context(GONE)?;
                        l.sound.remove(i);
                        (way, spot)
                    }
                    _ => module_spot(l, way, item, to)?,
                };
                host_module(self, home, spot, plugin)
            }
            hosted::Role::Instrument => {
                if to != Where::Instead && matches!(item, Item::Rig | Item::Cell(_)) {
                    let after = match item {
                        Item::Cell(id) => Some(id),
                        _ => None,
                    };
                    let mut l = Lane::cell(String::new());
                    l.plugin = Some(plugin);
                    let id = self.add_cell(way, after, l)?;
                    return Ok((way, Item::Cell(id)));
                }
                let l = lane(self, home)?;
                ensure!(
                    l.rigged().is_none(),
                    "Unwrap or remove this container first, or choose one of its layers"
                );
                (l.plugin, l.bypass) = (Some(plugin), false);
                Ok((home, Item::Plugin))
            }
            hosted::Role::Player => {
                let l = lane(self, home)?;
                ensure!(l.rigged().is_none(), PLAYERS);
                ensure!(
                    l.players.len() < hosted::MAX_PLAYERS,
                    "Up to {} note effects in front of an instrument",
                    hosted::MAX_PLAYERS
                );
                let last = l.players.len();
                l.players.push(hosted::Player {
                    plugin,
                    on: true,
                    off: false,
                });
                let at = match item {
                    Item::Player(n) => n + 1,
                    _ => last,
                };
                self.carry_player(home, last, home, at)?;
                Ok((home, Item::Player(at.min(last))))
            }
        }
    }
    /// Put a container around what plays the notes of a chain, or one that
    /// plays beside it. Returns the address of its first chain.
    pub fn add_rig(&mut self, way: Way, kind: rig::Kind, pad: usize) -> Result<u16> {
        if !kind.beside() {
            let mut one = self.inside(way)?;
            let id = one.enclose(kind)?;
            *self = self.outside(way, one)?;
            return Ok(id);
        }
        let l = lane(self, way)?;
        ensure!(
            l.rig.is_none(),
            "This chain has a container already. Put this one into one of its layers"
        );
        if kind == rig::Kind::Pads {
            let patch = l.sequence.as_ref().and_then(|q| q.patch.as_ref());
            let drums = patch.is_some_and(|p| p.kind == instruments::Kind::Drums);
            ensure!(
                drums,
                "Only the drum machine has pads. Choose it on the instrument page"
            );
        }
        l.rig = Some(Box::new(rig::Rig::new(kind)));
        let id = self.add_cell(way, None, Lane::cell(String::new()))?;
        if kind == rig::Kind::Pads {
            let c = rig_at(self, way)?.cell_mut(id).context(LAYER)?;
            c.pad = Some(pad.min(instruments::PADS - 1) as u8);
        }
        let deep = self.lane.rig.as_ref().is_none_or(|r| r.valid());
        ensure!(deep, rig::LIMIT);
        Ok(id)
    }
    /// A chain for this pad beside those that other pads have.
    pub(super) fn add_pad(&mut self, way: Way, pad: usize) -> Result<u16> {
        let rig = lane(self, way)?.rig.as_ref();
        let Some(kind) = rig.map(|r| r.kind) else {
            return self.add_rig(way, rig::Kind::Pads, pad);
        };
        ensure!(
            kind == rig::Kind::Pads,
            "This chain has another container. Wrap the drum machine first"
        );
        let id = self.add_cell(way, None, Lane::cell(String::new()))?;
        let c = rig_at(self, way)?.cell_mut(id).context(LAYER)?;
        c.pad = Some(pad.min(instruments::PADS - 1) as u8);
        Ok(id)
    }
}

impl Studio {
    /// Change the devices of the selected track in one step, and choose what
    /// the change says.
    pub(in crate::studio) fn nest_change(
        &mut self,
        label: &str,
        edit: impl FnOnce(&mut Track, &Session) -> Result<Option<(Way, Item)>>,
    ) -> Result<()> {
        self.nest_change_in(label, |s, i, around| {
            edit(s.tracks.get_mut(i).context(commands::NO_TRACKS)?, around)
        })
    }
    /// The same for an edit that has to know the other tracks.
    fn nest_change_in(
        &mut self,
        label: &str,
        edit: impl FnOnce(&mut Session, usize, &Session) -> Result<Option<(Way, Item)>>,
    ) -> Result<()> {
        ensure!(!self.now.session.tracks.is_empty(), commands::NO_TRACKS);
        let i = self.now.track;
        let around = self.now.session.clone();
        let next = self.arrange_change(label, |s| {
            let lent = s.lend_slots(i);
            let next = edit(s, i, &around)?;
            let t = s.tracks.get_mut(i).context(commands::NO_TRACKS)?;
            t.settle_kinds();
            let fits = t.lane.rig.as_ref().is_none_or(|r| r.valid());
            ensure!(fits && t.lane.sound.valid(), "This does not fit together");
            if lent {
                s.return_slots(i);
            }
            s.reprint(i, &around.tracks[i])?;
            Ok(next)
        })?;
        if let Some((way, item)) = next {
            self.tree_go(way, item);
        }
        Ok(())
    }
    /// The chosen row, or the end of the chain on show if there is none.
    pub(in crate::studio) fn chosen_device(&self) -> Option<Row> {
        let rows = self.tree();
        rows.get(self.tree_at(&rows)).cloned()
    }
    pub(in crate::studio) fn chosen_devices(&self) -> Vec<Row> {
        let rows = self.tree();
        let picked = self.tree_picked(&rows);
        picked.into_iter().map(|i| rows[i].clone()).collect()
    }
    /// Why something new cannot go where it is meant to.
    pub fn nest_refusal(&self, new: New, to: Where) -> Option<&'static str> {
        let t = self.now.session.tracks.get(self.now.track)?;
        let l = t.lane.within(self.way().path())?;
        // A track gets a place for notes when it needs one.
        let plays = l.sequence.is_some() || t.sequence().is_ok() || self.way().path().is_empty();
        let row = self.chosen_device();
        let family = row.as_ref().map(|r| r.item.family());
        match new {
            New::Notes(_) | New::Rig(rig::Kind::Pads) if !plays => {
                Some("Only a track with notes has these")
            }
            New::Rig(k) if !plays && !k.beside() => Some("Only a track with notes has these"),
            New::Notes(_) if to == Where::Instead && family != Some(Family::Notes) => {
                Some("Choose a note effect to replace")
            }
            New::Module(_) if to == Where::Instead && family != Some(Family::Modules) => {
                Some("Choose a sound device to replace")
            }
            New::Layer if !self.in_layers() => {
                Some("Choose a container with layers, or something in it")
            }
            New::Instrument(_)
                if to != Where::Instead
                    && !matches!(
                        row.as_ref().map(|r| r.item),
                        Some(Item::Rig | Item::Cell(_))
                    ) =>
            {
                Some("Wrap the instrument in layers first, or replace it")
            }
            New::Instrument(_) if !plays => Some("Only a track with notes has an instrument"),
            _ => None,
        }
    }
    /// Add a device where the chosen one is.
    pub fn nest_add(&mut self, new: New, to: Where) -> Result<()> {
        if self.on_bus() {
            return self.bus_add(new, to);
        }
        if let Some(why) = self.nest_refusal(new, to) {
            anyhow::bail!(why);
        }
        if to == Where::Around {
            return self.nest_wrap(new);
        }
        let row = self.chosen_device();
        let (way, item) = row.map_or((self.way(), Item::Instrument), |r| (r.way, r.item));
        let word = if to == Where::Instead {
            "Replace with"
        } else {
            "Add"
        };
        let label = format!("{word} {}", title(new));
        let seed = self.fresh_seed();
        let pad = self.midi.inst.pad;
        // It begins with what the user has saved as its default.
        match new {
            New::Module(kind) => {
                let new = self.fresh_module(kind);
                let new = new.unwrap_or_else(|| Module::new(kind));
                self.nest_change(&label, |t, _| {
                    let l = lane(t, way)?;
                    let (home, mut spot) = module_spot(l, way, item, to)?;
                    let (mut on, mut off) = (true, false);
                    if let (Where::Instead, Item::Module(id)) = (to, item) {
                        let i = l.sound.index_of(id).context(GONE)?;
                        let old = l.sound.module(i).context(GONE)?;
                        ensure!(
                            old.kind != sound::Kind::Layer,
                            "Replace the devices in this layer, or its container"
                        );
                        (on, off) = (old.on, old.off);
                        spot = l.sound.spot(i).context(GONE)?;
                        l.sound.remove(i);
                    }
                    let l = lane(t, home)?;
                    l.sound.enabled |= l.sound.is_empty();
                    let m = Module { on, off, ..new };
                    let at = l.sound.put(spot, vec![m])?;
                    Ok(Some((home, own_module(l, at)?)))
                })
            }
            New::Notes(kind) => {
                let new = self.fresh_notes(kind);
                let new = new.unwrap_or_else(|| notefx::Device::new(kind));
                self.nest_change(&label, |t, around| {
                    with_notes(t, around.pace())?;
                    auto::settle_notes(lane(t, way)?);
                    let l = lane(t, way)?;
                    let (home, mut berth) = note_berth(l, way, item, to)?;
                    let (mut on, mut off) = (true, false);
                    if let (Where::Instead, Item::Notes(id)) = (to, item) {
                        let all = fx(l)?;
                        berth = all.berth(id).context(GONE)?;
                        let at = all.place(id).context(GONE)?;
                        let (list, i) = tree::locate(&mut all.0, at).context(GONE)?;
                        ensure!(
                            list[i].kind != notefx::Kind::Layer,
                            "Replace the effects in this layer, or its container"
                        );
                        let old = list.remove(i);
                        (on, off) = (old.on, old.off);
                    }
                    let l = lane(t, home)?;
                    let d = notefx::Device {
                        on,
                        off,
                        id: 0,
                        ..new
                    };
                    // The lane finds an identity that no curve knows.
                    let id = place_note(l, berth, d)?;
                    seeded(t, seed);
                    Ok(Some((home, Item::Notes(id))))
                })
            }
            New::Rig(kind) => {
                let home = match item {
                    Item::Cell(id) => way.then(id),
                    _ => way,
                };
                self.nest_change(&label, |t, around| {
                    if kind != rig::Kind::Replacer {
                        with_notes(t, around.pace())?;
                    }
                    let id = t.add_rig(home, kind, pad)?;
                    seeded(t, seed);
                    let own = if kind.beside() {
                        Item::Cell(id)
                    } else {
                        Item::Rig
                    };
                    Ok(Some((home, own)))
                })
            }
            New::Instrument(kind) => {
                let own = kind.and_then(|k| self.fresh_voice(k));
                self.nest_change(&label, |t, around| {
                    with_notes(t, around.pace())?;
                    // Whichever it is, somebody chose it.
                    if t.lane.mute_keys() {
                        t.lane.rest.instrument = false;
                    }
                    if to == Where::Instead || !matches!(item, Item::Rig | Item::Cell(_)) {
                        ensure!(
                            to == Where::Instead,
                            "Choose a container of instruments or one of its layers, or replace this one"
                        );
                        let home = match item {
                            Item::Cell(id) => way.then(id),
                            _ => way,
                        };
                        let l = lane(t, home)?;
                        ensure!(
                            l.rigged().is_none(),
                            "Unwrap or remove this container first, or choose one of its layers"
                        );
                        if l.instrument().is_some() {
                            l.plugin = None;
                            l.bypass = false;
                        }
                        let q = l.sequence.as_mut().context("Only a track with notes has an instrument")?;
                        match kind {
                            Some(k) => q.play_with(fresh(k)),
                            None => {
                                q.patch = None;
                                q.instrument = session::sequence::Instrument::Synth;
                            }
                        }
                        begin_with(t, home, own)?;
                        return Ok(Some((home, Item::Instrument)));
                    }
                    let (home, after) = match item {
                        Item::Cell(id) => (way, Some(id)),
                        _ => (way, None),
                    };
                    let id = t.add_cell(home, after, instrument(kind))?;
                    begin_with(t, home.then(id), own)?;
                    Ok(Some((home, Item::Cell(id))))
                })
            }
            New::Layer => self.nest_layer(&label),
            New::Plugin => self.add_plugin_at(way, item, to),
        }
    }
    /// One more chain in the container that is chosen or lies around.
    fn nest_layer(&mut self, label: &str) -> Result<()> {
        let rows = self.tree();
        let mut at = self.tree_at(&rows);
        let none = "Choose a container with layers, or something in it";
        loop {
            let row = rows.get(at).context(none)?.clone();
            let (way, item) = (row.way, row.item);
            match item {
                Item::Rig | Item::Cell(_) => {
                    let after = match item {
                        Item::Cell(id) => Some(id),
                        _ => None,
                    };
                    return self.nest_change(label, |t, _| {
                        let id = t.add_cell(way, after, Lane::cell(String::new()))?;
                        Ok(Some((way, Item::Cell(id))))
                    });
                }
                Item::Module(id) => {
                    let l = self.lane_at(way)?;
                    let i = l.sound.index_of(id).context(GONE)?;
                    let m = l.sound.module(i).context(GONE)?;
                    let spot = match m.kind {
                        sound::Kind::Layer => l.sound.spot(i).map(|s| Spot { at: s.at + 1, ..s }),
                        k if k.layered() => Some(Spot {
                            home: Some((id, 0)),
                            at: m.chains[0].len(),
                        }),
                        _ => None,
                    };
                    if let Some(spot) = spot {
                        return self.nest_change(label, |t, _| {
                            let l = lane(t, way)?;
                            let at = l.sound.put(spot, vec![Module::layer(vec![])])?;
                            let id = l.sound.module(at).context(GONE)?.id;
                            Ok(Some((way, Item::Module(id))))
                        });
                    }
                }
                Item::Notes(id) => {
                    let l = self.lane_at(way)?;
                    let all = &l.sequence.as_ref().context(GONE)?.fx;
                    let d = note_at(l, id).and_then(|at| all.get(at)).context(GONE)?;
                    let layer = d.kind == notefx::Kind::Layer;
                    if layer || d.kind.layered() {
                        let len = d.inside().len();
                        return self.nest_change(label, |t, _| {
                            let l = lane(t, way)?;
                            auto::settle_notes(l);
                            let berth = match layer {
                                true => {
                                    let b = fx(l)?.berth(id).context(GONE)?;
                                    Berth { at: b.at + 1, ..b }
                                }
                                false => Berth {
                                    home: Some(id),
                                    at: len,
                                },
                            };
                            let id = place_note(l, berth, notefx::Device::layer(vec![]))?;
                            Ok(Some((way, Item::Notes(id))))
                        });
                    }
                }
                _ => {}
            }
            let around = rows[..at].iter().rposition(|r| r.depth < row.depth);
            at = around.context(none)?;
        }
    }
    /// A container with layers is chosen or lies around what is.
    fn in_layers(&self) -> bool {
        let rows = self.tree();
        let at = self.tree_at(&rows);
        let mut depth = usize::MAX;
        rows.iter().take(at + 1).rev().any(|r| {
            if r.depth >= depth {
                return false;
            }
            depth = r.depth;
            match r.item {
                Item::Rig | Item::Cell(_) => true,
                Item::Module(id) => {
                    let l = self.lane_at(r.way).ok();
                    let m = l.and_then(|l| l.sound.module(l.sound.index_of(id)?));
                    m.is_some_and(|m| m.kind.layered())
                }
                Item::Notes(id) => {
                    let l = self.lane_at(r.way).ok();
                    let d = l.and_then(|l| {
                        let at = note_at(l, id)?;
                        l.sequence.as_ref()?.fx.get(at)
                    });
                    d.is_some_and(|d| d.kind.layered())
                }
                _ => false,
            }
        })
    }
    pub(in crate::studio) fn lane_at(&self, way: Way) -> Result<&Lane> {
        let t = self.now.session.tracks.get(self.now.track);
        t.context(commands::NO_TRACKS)?
            .lane
            .within(way.path())
            .context(LAYER)
    }
    /// Put what is chosen into a new container.
    pub fn nest_wrap(&mut self, new: New) -> Result<()> {
        let rows = self.chosen_devices();
        let row = rows.first().context(NOTHING)?.clone();
        let label = format!("Wrap in {}", title(new));
        let (way, n) = (row.way, rows.len());
        let seed = self.fresh_seed();
        match (new, row.item) {
            (New::Module(kind), Item::Module(id)) => self.nest_change(&label, |t, _| {
                let l = lane(t, way)?;
                let i = l.sound.index_of(id).context(GONE)?;
                let at = l.sound.wrap(i, n, kind)?;
                Ok(Some((way, own_module(l, at)?)))
            }),
            (New::Notes(kind), Item::Notes(id)) => self.nest_change(&label, |t, _| {
                let l = lane(t, way)?;
                auto::settle_notes(l);
                let all = fx(l)?;
                let first = all.place(id).context(GONE)?;
                let at = all.wrap(first, n, kind)?;
                auto::settle_notes(l);
                let id = fx(l)?.get(at).context(GONE)?.id;
                seeded(t, seed);
                Ok(Some((way, Item::Notes(id))))
            }),
            (New::Rig(kind), item) => {
                let home = match item {
                    Item::Cell(_) if n > 1 => anyhow::bail!("Choose one layer to wrap"),
                    Item::Cell(id) => way.then(id),
                    Item::Instrument | Item::Rig | Item::Plugin | Item::Player(_) => way,
                    _ => anyhow::bail!("Choose an instrument to put into this container"),
                };
                ensure!(
                    !kind.beside(),
                    "This one plays beside an instrument. Add it instead"
                );
                self.nest_change(&label, |t, around| {
                    with_notes(t, around.pace())?;
                    t.add_rig(home, kind, 0)?;
                    seeded(t, seed);
                    Ok(Some((home, Item::Rig)))
                })
            }
            (New::Module(_), _) => anyhow::bail!("Choose sound devices to put into this container"),
            _ => anyhow::bail!("Choose note effects to put into this container"),
        }
    }
    /// The container that this row is, or that it is in. A chain or layer stands
    /// for the one it belongs to.
    pub(super) fn nest_holder<'a>(&self, rows: &'a [Row], mut at: usize) -> Option<&'a Row> {
        loop {
            let row = rows.get(at)?;
            let stands = match row.item {
                Item::Module(id) | Item::Notes(id) => {
                    row.folded.is_some() && !self.is_layer(row.way, row.item, id)
                }
                Item::Rig => true,
                _ => false,
            };
            if stands {
                return Some(row);
            }
            at = rows[..at].iter().rposition(|r| r.depth < row.depth)?;
        }
    }
    /// Put what is in a container in its place.
    pub fn nest_unwrap(&mut self) -> Result<()> {
        if self.on_bus() {
            return self.bus_unwrap();
        }
        let rows = self.tree();
        let row = self.nest_holder(&rows, self.tree_at(&rows));
        let row = row.context(NO_HOLDER)?.clone();
        let way = row.way;
        let label = format!("Unwrap {}", row.name);
        let mut lost = 0;
        self.nest_change(&label, |t, _| match row.item {
            Item::Module(id) => {
                let l = lane(t, way)?;
                let i = l.sound.index_of(id).context(GONE)?;
                ensure!(
                    l.sound.module(i).is_some_and(|m| m.kind.splits()),
                    "Only containers can be unwrapped. Move what is in this device out instead"
                );
                let at = l.sound.unwrap(i)?;
                let next = l.sound.module(at).map(|m| (way, Item::Module(m.id)));
                Ok(next.or(Some((way, Item::Instrument))))
            }
            Item::Notes(id) => {
                let l = lane(t, way)?;
                auto::settle_notes(l);
                let all = fx(l)?;
                let at = all.place(id).context(GONE)?;
                all.unwrap(at)?;
                let next = all.get(at.min(all.all().len().saturating_sub(1)));
                Ok(next.map(|d| (way, Item::Notes(d.id))))
            }
            _ => {
                let mut one = t.inside(way)?;
                lost = one.disclose()?;
                *t = t.outside(way, one)?;
                Ok(Some((way, Item::Instrument)))
            }
        })?;
        if lost > 0 {
            self.status = format!(
                "{label}   •   {} of the container had nowhere to go",
                count(lost, "curve or route")
            );
        }
        Ok(())
    }
    /// Whether the chosen devices can go.
    pub(in crate::studio) fn nest_free(&self) -> Result<()> {
        let rows = self.chosen_devices();
        ensure!(!rows.is_empty(), NOTHING);
        ensure!(rows.iter().all(|r| r.item != Item::Instrument), KEPT);
        if let Item::Cell(_) = rows[0].item {
            let r = self.lane_at(rows[0].way)?.rig.as_ref().context(GONE)?;
            ensure!(
                r.cells.len() >= rows.len() + r.kind.room().start(),
                "Unwrap or remove the container instead"
            );
        }
        Ok(())
    }
    /// Take the chosen devices away, with all that is in them.
    pub fn nest_delete(&mut self) -> Result<()> {
        let rows = self.chosen_devices();
        let names = match rows.as_slice() {
            [] => anyhow::bail!(NOTHING),
            [r] => r.name.clone(),
            all => count(all.len(), "device"),
        };
        let label = format!("Remove {names}");
        // What was before them is chosen next.
        let all = self.tree();
        let first = all.iter().position(|r| *r == rows[0]).unwrap_or(0);
        let next = first.checked_sub(1).map(|i| (all[i].way, all[i].item));
        self.nest_change(&label, |t, _| {
            for r in &rows {
                remove(t, r.way, r.item)?;
            }
            Ok(next)
        })
    }
    /// Switch the chosen devices on or off.
    pub fn nest_power(&mut self) -> Result<()> {
        let rows = self.chosen_devices();
        self.nest_switch(rows)
    }
    pub(in crate::studio) fn nest_switch(&mut self, rows: Vec<Row>) -> Result<()> {
        // A deactivated device comes back first.
        if rows.iter().any(|r| r.off) {
            return self.rows_rest(&rows, false);
        }
        let first = self.nest_switchable(&rows)?;
        let label = match rows.len() {
            1 => format!("Switch {}", first.name),
            n => format!("Switch {}", count(n, "device")),
        };
        let at = (first.way, first.item);
        let on = !first.on;
        let plugin = match first.item {
            Item::Module(_) | Item::Plugin | Item::Player(_) => self.plugin_of(first),
            _ => None,
        };
        if let (Some(seat), 1) = (plugin, rows.len()) {
            // A plug-in can wait for its approval.
            self.arrange_change(&label, |s| s.power_plugin(seat, on))?;
        } else {
            self.nest_change(&label, |t, _| {
                for r in &rows {
                    switch(t, r.way, r.item, on)?;
                }
                Ok(None)
            })?;
        }
        self.nest.cursor = Some(at).filter(|_| rows.len() == 1).or(self.nest.cursor);
        self.status = format!(
            "{} {}   •   Ctrl+Z to undo",
            label.trim_start_matches("Switch "),
            if on { "on" } else { "off" }
        );
        Ok(())
    }
    pub(in crate::studio) fn nest_switchable<'a>(&self, rows: &'a [Row]) -> Result<&'a Row> {
        let r = rows.first().context(NOTHING)?;
        if r.off {
            return Ok(r);
        }
        ensure!(r.power, "This has no switch. Remove it, or mute its layer");
        let sound = matches!(r.item, Item::Module(_));
        ensure!(
            !sound || self.lane_at(r.way)?.sound.enabled,
            "The sound of this chain is off. F7 switches it on"
        );
        Ok(r)
    }
    /// Where a hosted plug-in sits, if a row is one.
    pub(super) fn plugin_of(&self, row: &Row) -> Option<hosted::Seat> {
        let l = self.lane_at(row.way).ok()?;
        let spot = match row.item {
            Item::Plugin => hosted::Spot::Own,
            Item::Player(n) => hosted::Spot::Player(n),
            Item::Module(id) => {
                let m = l.sound.module(l.sound.index_of(id)?)?;
                m.hosted.as_ref()?;
                hosted::Spot::Module(id)
            }
            _ => return None,
        };
        Some(hosted::Seat {
            owner: auto::Owner::Track(self.now.track),
            way: row.way,
            spot,
        })
    }
    pub fn nest_rename(&mut self) -> Result<()> {
        let (row, text) = self.nest_named()?;
        let what = entry::What::Device(row.way, row.item);
        self.enter(
            what,
            "Name of the device",
            text,
            "Without a name it is called after its kind",
        );
        Ok(())
    }
    /// The chosen device with its own name, if it can have one.
    pub(in crate::studio) fn nest_named(&self) -> Result<(Row, String)> {
        let row = self.chosen_device().context(NOTHING)?;
        let l = self.lane_at(row.way)?;
        let text = match row.item {
            Item::Module(id) => {
                let m = l.sound.index_of(id).and_then(|i| l.sound.module(i));
                m.context(GONE)?.name.clone()
            }
            Item::Notes(id) => {
                let all = &l.sequence.as_ref().context(GONE)?.fx;
                let d = note_at(l, id).and_then(|at| all.get(at));
                d.context(GONE)?.name.clone()
            }
            Item::Rig => l.rig.as_ref().context(GONE)?.name.clone(),
            Item::Cell(id) => {
                let c = l.rig.as_ref().and_then(|r| r.cell(id));
                c.context(GONE)?.lane.name.clone()
            }
            _ => anyhow::bail!("Only containers, layers and devices of this program have names"),
        };
        Ok((row, text))
    }
    pub(in crate::studio) fn nest_name(&mut self, way: Way, item: Item, text: &str) -> Result<()> {
        self.nest_change("Rename device", |t, _| {
            let l = lane(t, way)?;
            let text = text.to_string();
            match item {
                Item::Module(id) => {
                    let i = l.sound.index_of(id).context(GONE)?;
                    l.sound.module_mut(i).context(GONE)?.name = text;
                }
                Item::Notes(id) => {
                    auto::settle_notes(l);
                    let all = fx(l)?;
                    let at = all.place(id).context(GONE)?;
                    all.get_mut(at).context(GONE)?.name = text;
                }
                Item::Rig => l.rig.as_mut().context(GONE)?.name = text,
                Item::Cell(id) => {
                    let c = l.rig.as_mut().and_then(|r| r.cell_mut(id));
                    c.context(GONE)?.lane.name = text;
                }
                _ => {}
            }
            Ok(None)
        })
    }

    // ---------------------------------------------------------- copy and paste

    pub(in crate::studio) fn nest_lift(&self) -> Result<Parcel> {
        let rows = self.chosen_devices();
        let track = self.now.session.tracks.get(self.now.track);
        lift(track.context(commands::NO_TRACKS)?, &rows)
    }
    pub fn nest_copy(&mut self) -> Result<()> {
        let mut new = self.nest_lift()?;
        new.name_sources(&self.now.session);
        self.status = match new.left.len() {
            0 => format!("{} copied", count(new.count(), "device")),
            _ => format!(
                "{} copied without {}",
                count(new.count(), "device"),
                new.left.join(", ")
            ),
        };
        self.copied_from_here(Copied::Nested(Box::new(new)));
        Ok(())
    }
    pub fn nest_cut(&mut self) -> Result<()> {
        self.nest_copy()?;
        self.nest_delete()
    }
    pub fn nest_paste(&mut self) -> Result<()> {
        let Some((from, Copied::Nested(new))) = self.shelf.copied.clone() else {
            return self.paste_copied_devices();
        };
        if from == self.key {
            return self.nest_put("Paste", &new);
        }
        let done = self.nest_put_from("Paste", *new, true)?;
        if !done.is_empty() {
            self.status += &format!("   •   Left behind: {}", done.join(", "));
        }
        Ok(())
    }
    /// A copy right behind what is chosen.
    pub fn nest_duplicate(&mut self) -> Result<()> {
        let new = self.nest_twin()?;
        self.nest_put("Duplicate", &new)
    }
    pub(in crate::studio) fn nest_twin(&self) -> Result<Parcel> {
        let rows = self.chosen_devices();
        let last = rows.last().context(NOTHING)?;
        ensure!(
            !matches!(last.item, Item::Instrument | Item::Rig | Item::Plugin),
            "A chain has one instrument. Wrap it in layers for more"
        );
        self.nest_lift()
    }
    fn nest_put(&mut self, word: &str, new: &Parcel) -> Result<()> {
        self.nest_put_from(word, new.clone(), false).map(|_| ())
    }
    /// With `abroad` it is from another project, and what its devices listened
    /// to there is looked for by name. Returns what is not here.
    fn nest_put_from(&mut self, word: &str, mut new: Parcel, abroad: bool) -> Result<Vec<String>> {
        // Copies go behind the last of several.
        let row = self.chosen_devices().pop();
        let (way, item) = row.map_or((self.way(), Item::Instrument), |r| (r.way, r.item));
        let label = format!("{word} {}", count(new.count(), "device"));
        let seed = self.fresh_seed();
        let mut lost = vec![];
        self.nest_change_in(&label, |s, i, around| {
            if abroad {
                lost = new.abroad(s)?;
            }
            let t = s.tracks.get_mut(i).context(commands::NO_TRACKS)?;
            let next = put_parcel(t, &new, way, item, seed, around.pace())?;
            if abroad {
                let ring = s.unring(auto::Owner::Track(i)).into_iter();
                lost.extend(ring.map(|n| format!("the source {n}, which would feed back")));
            }
            Ok(next)
        })?;
        Ok(lost)
    }

    // ------------------------------------------------------------------- moves

    /// Take the chosen devices to another place, in any chain.
    pub(in crate::studio) fn nest_carry(&mut self, rows: Vec<Row>, to: Place) -> Result<()> {
        let names = match rows.as_slice() {
            [] => anyhow::bail!(NOTHING),
            [r] => r.name.clone(),
            all => count(all.len(), "device"),
        };
        let label = format!("Move {names}");
        let mut lost = 0;
        self.nest_change(&label, |t, _| {
            let (next, gone) = carry_rows(t, &rows, to)?;
            lost = gone;
            Ok(next)
        })?;
        if lost > 0 {
            self.status = format!(
                "{label}   •   {} could not follow",
                count(lost, "modulation route")
            );
        }
        Ok(())
    }
    /// One place up or down in the same chain, or on to the chain beside it.
    pub fn nest_shift(&mut self, d: i32) -> Result<()> {
        let to = self.shift_place(d)?;
        self.nest_carry(self.chosen_devices(), to)
    }
    pub(in crate::studio) fn shift_place(&self, d: i32) -> Result<Place> {
        let rows = self.chosen_devices();
        let (first, last) = (
            rows.first().context(NOTHING)?,
            rows.last().context(NOTHING)?,
        );
        let way = first.way;
        let l = self.lane_at(way)?;
        Ok(match (first.item, last.item) {
            (Item::Module(a), Item::Module(b)) => {
                let spot = |id: u16| l.sound.index_of(id).and_then(|i| l.sound.spot(i));
                let (a, b) = (spot(a).context(GONE)?, spot(b).context(GONE)?);
                let len = l.sound.chain(a.home).map_or(0, <[Module]>::len);
                if d < 0 && a.at > 0 {
                    Place::Module(way, Spot { at: a.at - 1, ..a })
                } else if d > 0 && b.at + 1 < len {
                    Place::Module(way, Spot { at: b.at + 2, ..a })
                } else {
                    self.nest_beside(first, d)?
                }
            }
            (Item::Notes(a), Item::Notes(b)) => {
                let mut l = l.clone();
                auto::settle_notes(&mut l);
                let all = fx(&mut l)?;
                let (a, b) = (all.berth(a).context(GONE)?, all.berth(b).context(GONE)?);
                let len = match a.home {
                    None => all.0.len(),
                    Some(id) => {
                        let at = all.place(id).context(GONE)?;
                        all.get(at).context(GONE)?.inside().len()
                    }
                };
                if d < 0 && a.at > 0 {
                    Place::Notes(way, Berth { at: a.at - 1, ..a })
                } else if d > 0 && b.at + 1 < len {
                    Place::Notes(way, Berth { at: b.at + 2, ..a })
                } else {
                    self.nest_beside(first, d)?
                }
            }
            (Item::Cell(a), Item::Cell(b)) => {
                let r = l.rig.as_ref().context(GONE)?;
                let (a, b) = (r.index(a).context(GONE)?, r.index(b).context(GONE)?);
                if d < 0 {
                    ensure!(a > 0, "Already the first layer");
                    Place::Cell(way, a - 1)
                } else {
                    ensure!(b + 1 < r.cells.len(), "Already the last layer");
                    Place::Cell(way, b + 2)
                }
            }
            (Item::Insert(i), _) => {
                let to = i as i64 + if d < 0 { -1 } else { 2 };
                ensure!(
                    (0..=l.chain.len() as i64).contains(&to),
                    "Already at the end"
                );
                Place::Insert(to as usize)
            }
            (Item::Player(i), _) => {
                let to = i as i64 + if d < 0 { -1 } else { 2 };
                ensure!(
                    (0..=l.players.len() as i64).contains(&to),
                    "Already at the end"
                );
                Place::Player(way, to as usize)
            }
            _ => anyhow::bail!("This stays where it is in its chain"),
        })
    }
    /// The end of the chain before the one that a device is in, or the start of
    /// the next one.
    fn nest_beside(&self, row: &Row, d: i32) -> Result<Place> {
        let rows = self.tree();
        let at = rows.iter().position(|r| r == row).context(GONE)?;
        let end = if d < 0 {
            "Already the first in its chain"
        } else {
            "Already the last in its chain"
        };
        let chain = rows[..at].iter().rposition(|r| r.depth < row.depth);
        let chain = chain.context(end)?;
        let depth = rows[chain].depth;
        let kind = std::mem::discriminant(&rows[chain].item);
        let beside = |r: &Row| r.depth == depth && std::mem::discriminant(&r.item) == kind;
        let next = match d < 0 {
            true => rows[..chain]
                .iter()
                .rev()
                .take_while(|r| r.depth >= depth)
                .find(|r| beside(r)),
            false => rows[chain + 1..]
                .iter()
                .take_while(|r| r.depth >= depth)
                .find(|r| beside(r)),
        };
        let next = next.context(end)?;
        let is_chain = match next.item {
            Item::Cell(_) | Item::Chain(..) => true,
            Item::Module(id) | Item::Notes(id) => self.is_layer(next.way, next.item, id),
            _ => false,
        };
        ensure!(is_chain, end);
        self.nest_end(row.item.family(), next, d < 0).context(end)
    }
    /// The last or first place in what a row stands for, for devices of a
    /// family. None if they do not fit there.
    pub(super) fn nest_end(&self, family: Family, row: &Row, last: bool) -> Option<Place> {
        let l = self.lane_at(row.way).ok()?;
        match family {
            Family::Modules => {
                let inside = match row.item {
                    Item::Module(id) => {
                        let m = l.sound.module(l.sound.index_of(id)?)?;
                        m.contains()
                    }
                    Item::Cell(_) | Item::Chain(..) => true,
                    _ => false,
                };
                if !inside {
                    return None;
                }
                let (way, s) = module_spot(l, row.way, row.item, Where::Inside).ok()?;
                let at = if last { s.at } else { 0 };
                Some(Place::Module(way, Spot { at, ..s }))
            }
            Family::Notes => {
                let mut l = l.clone();
                auto::settle_notes(&mut l);
                let inside = match row.item {
                    Item::Notes(id) => {
                        let all = &l.sequence.as_ref()?.fx;
                        all.get(all.place(id)?)?.kind.holds()
                    }
                    Item::Cell(_) => true,
                    _ => false,
                };
                if !inside {
                    return None;
                }
                let (way, b) = note_berth(&l, row.way, row.item, Where::Inside).ok()?;
                let at = if last { b.at } else { 0 };
                Some(Place::Notes(way, Berth { at, ..b }))
            }
            Family::Players => {
                let Item::Cell(id) = row.item else {
                    return None;
                };
                let inner = &l.rig.as_ref()?.cell(id)?.lane;
                let at = if last { inner.players.len() } else { 0 };
                inner
                    .rigged()
                    .is_none()
                    .then_some(Place::Player(row.way.then(id), at))
            }
            Family::Cells => {
                let way = row.chain();
                let l = self.lane_at(way).ok()?;
                let r = l.rig.as_ref()?;
                (row.item == Item::Rig || matches!(row.item, Item::Cell(_)))
                    .then_some(Place::Cell(way, if last { r.cells.len() } else { 0 }))
            }
            _ => None,
        }
    }
    /// Into the container before the chosen devices, or else the one behind.
    pub fn nest_into(&mut self) -> Result<()> {
        let to = self.inner_place()?;
        self.nest_carry(self.chosen_devices(), to)
    }
    pub(in crate::studio) fn inner_place(&self) -> Result<Place> {
        let rows = self.tree();
        let picked = self.tree_picked(&rows);
        let none = "There is no container beside it to go into";
        let (first, last) = (
            *picked.first().context(NOTHING)?,
            *picked.last().context(NOTHING)?,
        );
        let own = &rows[first];
        let family = own.item.family();
        let before = rows[..first]
            .iter()
            .rev()
            .take_while(|r| r.depth >= own.depth);
        let before = before.filter(|r| r.depth == own.depth).take(1);
        let after = rows[last + 1..].iter().skip_while(|r| r.depth > own.depth);
        let after = after.take(1).filter(|r| r.depth == own.depth);
        let holds = |(r, last): (&Row, bool)| {
            // The nearest chain of a container with several.
            let i = rows.iter().position(|x| x == r)?;
            let inner = rows[i + 1..].iter().take_while(|x| x.depth > r.depth);
            let chains = inner.filter(|x| x.depth == r.depth + 1);
            let mut chains = chains.filter(|x| match x.item {
                Item::Cell(_) | Item::Chain(..) => true,
                Item::Module(id) | Item::Notes(id) => self.is_layer(x.way, x.item, id),
                _ => false,
            });
            let layer = matches!(own.item, Item::Cell(_));
            let near = if last { chains.last() } else { chains.next() };
            let to = near.filter(|_| !layer).unwrap_or(r);
            self.nest_end(family, to, last)
        };
        let all = before.map(|r| (r, true)).chain(after.map(|r| (r, false)));
        all.filter_map(holds).next().context(none)
    }
    /// Out of the container around, to the place behind it.
    pub fn nest_out(&mut self) -> Result<()> {
        let to = self.out_place()?;
        self.nest_carry(self.chosen_devices(), to)
    }
    pub(in crate::studio) fn out_place(&self) -> Result<Place> {
        let rows = self.chosen_devices();
        let row = rows.first().context(NOTHING)?;
        let outer = "This is in the outermost chain already";
        let l = self.lane_at(row.way)?;
        Ok(match row.item {
            Item::Module(id) => {
                let i = l.sound.index_of(id).context(GONE)?;
                match l.sound.path(i).as_slice() {
                    [] => {
                        // Behind the instrument container.
                        let (around, _) = row.way.out().context(outer)?;
                        Place::Module(around, Spot { home: None, at: 0 })
                    }
                    [.., (id, _)] => {
                        let mut around = l.sound.index_of(*id).context(GONE)?;
                        let m = l.sound.module(around).context(GONE)?;
                        let layer = l
                            .sound
                            .module(i)
                            .is_some_and(|m| m.kind == sound::Kind::Layer);
                        ensure!(!layer, "A layer stays in a container. Move what is in it");
                        if m.kind == sound::Kind::Layer {
                            let path = l.sound.path(around);
                            let (id, _) = *path.last().context(GONE)?;
                            around = l.sound.index_of(id).context(GONE)?;
                        }
                        let s = l.sound.spot(around).context(GONE)?;
                        Place::Module(row.way, Spot { at: s.at + 1, ..s })
                    }
                }
            }
            Item::Notes(id) => {
                let mut l = l.clone();
                auto::settle_notes(&mut l);
                let all = fx(&mut l)?;
                ensure!(
                    all.place(id)
                        .and_then(|at| all.get(at))
                        .is_none_or(|d| d.kind != notefx::Kind::Layer),
                    "A layer stays in a container. Move what is in it"
                );
                match all.berth(id).context(GONE)?.home {
                    None => {
                        let (around, _) = row.way.out().context(outer)?;
                        let l = self.lane_at(around)?;
                        let at = l.sequence.as_ref().map_or(0, |q| q.fx.0.len());
                        Place::Notes(around, Berth { home: None, at })
                    }
                    Some(home) => {
                        let mut b = all.berth(home).context(GONE)?;
                        let at = all.place(home).context(GONE)?;
                        if all.get(at).is_some_and(|d| d.kind == notefx::Kind::Layer) {
                            b = all.berth(b.home.context(GONE)?).context(GONE)?;
                        }
                        Place::Notes(row.way, Berth { at: b.at + 1, ..b })
                    }
                }
            }
            Item::Cell(_) => {
                let (around, id) = row.way.out().context(outer)?;
                let r = self.lane_at(around)?.rig.as_ref().context(GONE)?;
                Place::Cell(around, r.index(id).context(GONE)? + 1)
            }
            _ => anyhow::bail!("This stays where it is in its chain"),
        })
    }
    /// Show the page of the chosen device.
    pub fn nest_open(&mut self) -> Result<()> {
        let row = self.chosen_device().context(NOTHING)?;
        self.nest_show(&row)
    }
    pub(in crate::studio) fn nest_show(&mut self, row: &Row) -> Result<()> {
        self.tree_go(row.way, row.item);
        if let Some(seat) = self.plugin_of(row) {
            let uid = self.now.session.plugin(seat).context(GONE)?.uid();
            return self.show_plugin(uid);
        }
        match row.item {
            Item::Module(id) => {
                let i = self.lane_at(row.way)?.sound.index_of(id);
                self.open_device(i.context(GONE)?)
            }
            Item::Notes(id) => {
                let at = note_at(self.lane_at(row.way)?, id).context(GONE)?;
                self.open_notefx(midi::notefx::Page::Devices)?;
                self.midi.fx.device = at;
                Ok(())
            }
            Item::Instrument => {
                let patch = self.own_sequence().is_ok_and(|s| s.0.patch.is_some());
                if patch {
                    return self.open_instrument();
                }
                // The plain synthesizer is among the settings of the notes.
                self.action(Action::Tab(Tab::Tools(3)))?;
                self.midi.inst.close();
                Ok(())
            }
            Item::Rig | Item::Cell(_) => self.open_container(),
            Item::Patch => self.action(Action::Tab(Tab::Tools(11))),
            Item::Insert(k) => {
                self.mix.set_device(k);
                self.action(Action::Tab(Tab::Devices))
            }
            Item::Chain(..) => {
                self.nest
                    .folds
                    .insert((self.now.track, row.way, row.item), true);
                Ok(())
            }
            Item::Player(_) | Item::Plugin => anyhow::bail!(GONE),
        }
    }
}
/// The new device rather than the layer that it may have got around it.
/// Put a hosted effect among the sound devices.
pub(super) fn host_module(
    t: &mut Track,
    way: Way,
    spot: Spot,
    plugin: Plugin,
) -> Result<(Way, Item)> {
    let l = lane(t, way)?;
    l.sound.enabled |= l.sound.is_empty();
    let at = l.sound.put(spot, vec![Module::host(plugin)])?;
    Ok((way, own_module(l, at)?))
}
fn own_module(l: &Lane, at: usize) -> Result<Item> {
    let mut m = l.sound.module(at).context(GONE)?;
    // Between layers a device has got a layer of its own.
    if m.kind == sound::Kind::Layer {
        m = m.chains.first().and_then(|c| c.first()).unwrap_or(m);
    }
    Ok(Item::Module(m.id))
}
/// Put a note effect in, and return the identity that it gets.
fn place_note(l: &mut Lane, berth: Berth, mut d: notefx::Device) -> Result<u16> {
    d.id = u16::MAX;
    let mut one = notefx::Chain(vec![d]);
    auto::rename_notes(l, &mut one);
    let d = one.0.remove(0);
    let id = d.id;
    fx(l)?.put(berth, d)?;
    auto::settle_notes(l);
    Ok(id)
}
/// The oldest projects have their notes in another form until these are
/// changed for the first time. A track of audio gets a place for notes at a
/// tempo, beside its audio.
pub(super) fn with_notes(t: &mut Track, bpm: session::Bpm) -> Result<()> {
    if !t.takes_notes() {
        t.make_room(session::mixed::Kind::Notes, bpm)?;
    }
    if t.lane.sequence.is_none() {
        t.lane.sequence = Some(t.sequence()?);
        t.lane.notes.clear();
    }
    Ok(())
}
/// Copies of devices that stand in one list.
pub(super) fn lift(track: &Track, rows: &[Row]) -> Result<Parcel> {
    let row = rows.first().context(NOTHING)?;
    let l = track.lane.within(row.way.path()).context(LAYER)?;
    let ids: Vec<u16> = rows
        .iter()
        .filter_map(|r| match r.item {
            Item::Module(id) | Item::Notes(id) | Item::Cell(id) => Some(id),
            _ => None,
        })
        .collect();
    match row.item {
        Item::Module(_) => Parcel::of_modules(&l.sound, &l.modulation, &ids),
        Item::Notes(_) => {
            let mut l = l.clone();
            auto::settle_notes(&mut l);
            Parcel::of_notes(&l, &ids)
        }
        Item::Cell(_) => Parcel::of_cells(track, row.way, &ids),
        Item::Instrument | Item::Rig => Parcel::of_instrument(track, row.way),
        Item::Plugin if l.instrument().is_some() => Parcel::of_instrument(track, row.way),
        Item::Chain(..) => anyhow::bail!("Choose the devices in this chain, or its container"),
        _ => anyhow::bail!("Alt+E copies this one with all devices of the track"),
    }
}
/// Take devices of a track to another place of it. Returns where the first one
/// is then, and how many routes could not follow.
pub(super) fn carry_rows(
    t: &mut Track,
    rows: &[Row],
    to: Place,
) -> Result<(Option<(Way, Item)>, usize)> {
    let mut lost = 0;
    let mut next = None;
    for (n, r) in rows.iter().enumerate() {
        let own = match (r.item, to) {
            (Item::Module(id), Place::Module(way, spot)) => {
                let spot = module_step(t, r.way, id, way, spot, n)?;
                let (id, gone) = t.carry_module(r.way, id, way, spot)?;
                lost += gone;
                (way, Item::Module(id))
            }
            (Item::Notes(id), Place::Notes(way, berth)) => {
                let berth = note_step(t, r.way, id, way, berth, n)?;
                let (id, gone) = t.carry_note(r.way, id, way, berth)?;
                lost += gone;
                (way, Item::Notes(id))
            }
            (Item::Cell(id), Place::Cell(way, at)) => {
                let mut at = at + n;
                if r.way == way {
                    // It counts without the one that moves.
                    let i = rig_at(t, way)?.index(id).context(GONE)?;
                    at = if i < at { at - n - 1 } else { at };
                }
                let new = t.carry_cell(r.way.then(id), way, at)?;
                let (home, id) = new.out().context(LAYER)?;
                (home, Item::Cell(id))
            }
            (Item::Insert(from), Place::Insert(at)) => {
                let l = &mut t.lane;
                ensure!(rows.len() == 1, "Move these one at a time");
                let d = l.chain.remove(from);
                let at = if from < at { at - 1 } else { at };
                let at = at.min(l.chain.len());
                l.chain.insert(at, d);
                (r.way, Item::Insert(at))
            }
            (Item::Player(from), Place::Player(way, at)) => {
                ensure!(rows.len() == 1, "Move these one at a time");
                let at = if way == r.way && from < at {
                    at - 1
                } else {
                    at
                };
                let (at, gone) = t.carry_player(r.way, from, way, at)?;
                lost += gone;
                (way, Item::Player(at))
            }
            _ => anyhow::bail!("This does not fit there"),
        };
        next.get_or_insert(own);
    }
    Ok((next, lost))
}
/// Put copies at an exact place, which the kinds of the devices have to fit.
pub(super) fn place_parcel(
    t: &mut Track,
    new: &Parcel,
    to: Place,
    seed: u32,
) -> Result<(Way, Item)> {
    match to {
        Place::Module(way, spot) if !new.modules.is_empty() => {
            let l = lane(t, way)?;
            l.sound.enabled |= l.sound.is_empty();
            let (id, _) = new.put_sound(&mut l.sound, &mut l.modulation, spot)?;
            Ok((way, Item::Module(id)))
        }
        Place::Notes(way, berth) if !new.notes.is_empty() => {
            auto::settle_notes(lane(t, way)?);
            let id = t.put_notes(way, berth, new)?;
            seeded(t, seed);
            Ok((way, Item::Notes(id)))
        }
        Place::Cell(way, at) if !new.cells.is_empty() => {
            let before = at.checked_sub(1).and_then(|i| rig_at(t, way).ok()?.cells.get(i));
            let before = before.map(|c| c.id);
            let first = t.put_cells(way, before, new)?;
            if before.is_some() {
                return Ok((way, Item::Cell(first)));
            }
            // They came in at the end, and each goes to the front in turn.
            let from = rig_at(t, way)?.index(first).context(GONE)?;
            let ids: Vec<u16> = rig_at(t, way)?.cells[from..].iter().map(|c| c.id).collect();
            let mut own = None;
            for (k, id) in ids.into_iter().enumerate() {
                let new = t.carry_cell(way.then(id), way, k)?.out().context(LAYER)?;
                own.get_or_insert((new.0, Item::Cell(new.1)));
            }
            own.context(GONE)
        }
        _ => anyhow::bail!("This does not fit there"),
    }
}
/// Places in the same list count without the device that moves, and the
/// following ones go behind the first.
fn module_step(t: &Track, from: Way, id: u16, to: Way, s: Spot, n: usize) -> Result<Spot> {
    let l = t.lane.within(from.path()).context(LAYER)?;
    let own = l.sound.index_of(id).and_then(|i| l.sound.spot(i));
    let own = own.context(GONE)?;
    let at = match from == to && own.home == s.home {
        // All that have moved already are behind the others there.
        true if own.at < s.at => s.at - 1,
        _ => s.at + n,
    };
    Ok(Spot { at, ..s })
}
fn note_step(t: &mut Track, from: Way, id: u16, to: Way, b: Berth, n: usize) -> Result<Berth> {
    let l = lane(t, from)?;
    auto::settle_notes(l);
    let own = fx(l)?.berth(id).context(GONE)?;
    let at = match from == to && own.home == b.home {
        true if own.at < b.at => b.at - 1,
        _ => b.at + n,
    };
    Ok(Berth { at, ..b })
}
pub(in crate::studio) fn remove(t: &mut Track, way: Way, item: Item) -> Result<()> {
    if let Item::Rig = item {
        return t.remove_rig(way);
    }
    if let Item::Cell(id) = item {
        return t.remove_cell(way.then(id)).map(|_| ());
    }
    if let Item::Player(i) = item {
        return t.remove_player(way, i);
    }
    let l = lane(t, way)?;
    match item {
        Item::Module(id) => {
            let i = l.sound.index_of(id).context(GONE)?;
            l.sound.remove(i).context(GONE)?;
        }
        Item::Chain(id, n) => {
            let list = l.sound.chain(Some((id, n))).context(LAYER)?;
            let ids: Vec<u16> = list.iter().map(|m| m.id).collect();
            ensure!(!ids.is_empty(), "This chain is empty already");
            for id in ids {
                let i = l.sound.index_of(id).context(GONE)?;
                l.sound.remove(i);
            }
        }
        Item::Notes(id) => {
            auto::settle_notes(l);
            let all = fx(l)?;
            let at = all.place(id).context(GONE)?;
            let (list, i) = tree::locate(&mut all.0, at).context(GONE)?;
            list.remove(i);
        }
        Item::Plugin => (l.plugin, l.bypass) = (None, false),
        Item::Patch => l.modular = Default::default(),
        Item::Insert(i) => {
            ensure!(i < l.chain.len(), GONE);
            l.chain.remove(i);
        }
        _ => anyhow::bail!(KEPT),
    }
    Ok(())
}
fn switch(t: &mut Track, way: Way, item: Item, on: bool) -> Result<()> {
    let l = lane(t, way)?;
    match item {
        Item::Module(id) => {
            let i = l.sound.index_of(id).context(GONE)?;
            l.sound.module_mut(i).context(GONE)?.on = on;
        }
        Item::Notes(id) => {
            auto::settle_notes(l);
            let all = fx(l)?;
            let at = all.place(id).context(GONE)?;
            all.get_mut(at).context(GONE)?.on = on;
        }
        Item::Player(i) => l.players.get_mut(i).context(GONE)?.on = on,
        Item::Cell(id) => {
            let c = l.rig.as_mut().and_then(|r| r.cell_mut(id));
            c.context(GONE)?.on = on;
        }
        Item::Rig => l.rig.as_mut().context(GONE)?.on = on,
        Item::Plugin => l.bypass = !on,
        Item::Patch => l.modular.enabled = on,
        Item::Insert(i) => l.chain.get_mut(i).context(GONE)?.enabled = on,
        _ => anyhow::bail!("This has no switch"),
    }
    Ok(())
}

/// Put a parcel beside a row of the list of devices.
fn put_parcel(
    t: &mut Track,
    new: &Parcel,
    way: Way,
    item: Item,
    seed: u32,
    bpm: session::Bpm,
) -> Result<Option<(Way, Item)>> {
    if !new.modules.is_empty() {
        let l = lane(t, way)?;
        let layers = new.modules[0].kind == sound::Kind::Layer;
        let (home, mut spot) = module_spot(l, way, item, Where::Behind)?;
        if let (true, Item::Module(id)) = (layers, item) {
            // A layer goes beside another one.
            let own = l.sound.index_of(id).and_then(|i| l.sound.spot(i));
            let own = own.context(GONE)?;
            let around = own.home.and_then(|(id, _)| l.sound.index_of(id));
            let around = around.and_then(|i| l.sound.module(i));
            if around.is_some_and(|m| m.kind.layered()) {
                spot = Spot {
                    at: own.at + 1,
                    ..own
                };
            }
        }
        let l = lane(t, home)?;
        let (id, _) = new.put_sound(&mut l.sound, &mut l.modulation, spot)?;
        return Ok(Some((home, Item::Module(id))));
    }
    with_notes(t, bpm)?;
    if !new.notes.is_empty() {
        let l = lane(t, way)?;
        auto::settle_notes(l);
        let layers = new.notes[0].kind == notefx::Kind::Layer;
        let (home, mut berth) = note_berth(l, way, item, Where::Behind)?;
        if let (true, Item::Notes(id)) = (layers, item) {
            let all = fx(l)?;
            let own = all.berth(id).context(GONE)?;
            let around = own.home.and_then(|id| all.get(all.place(id)?));
            if around.is_some_and(|d| d.kind.layered()) {
                berth = Berth {
                    at: own.at + 1,
                    ..own
                };
            }
        }
        let id = t.put_notes(home, berth, new)?;
        seeded(t, seed);
        return Ok(Some((home, Item::Notes(id))));
    }
    match item {
        Item::Cell(id) => {
            let id = t.put_cells(way, Some(id), new)?;
            Ok(Some((way, Item::Cell(id))))
        }
        Item::Rig => {
            let id = t.put_cells(way, None, new)?;
            Ok(Some((way, Item::Cell(id))))
        }
        _ => {
            t.replace_instrument(way, new)?;
            let rig = lane(t, way)?.rig.is_some();
            let own = if rig { Item::Rig } else { Item::Instrument };
            Ok(Some((way, own)))
        }
    }
}
