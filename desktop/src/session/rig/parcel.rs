// SPDX-License-Identifier: GPL-3.0-or-later
//! Copies of devices from any chain on their way to another one: sound
//! devices, note effects, or chains with their instruments. The modulators
//! that live on them or move them come along, and so do the samples they play.
use super::{
    moves::{addresses, module, new, note, Names, GONE, LAYER},
    *,
};
use crate::audio::{
    modulation::{Home, Modulators},
    routing::Key,
    sound::{nest::Spot, Module, Patch},
};
use heard::Listens;
use notefx::Device;
use std::borrow::Cow;

#[derive(Clone, Default)]
pub struct Parcel {
    pub modules: Vec<Module>,
    pub notes: Vec<Device>,
    pub cells: Vec<Cell>,
    /// What the cells play.
    bank: bank::Bank,
    modulation: Modulators,
    /// Pages of remote controls that the modules have.
    pages: Vec<control::Page>,
    /// Routes that lead to something else, by name.
    pub left: Vec<String>,
    /// What its devices listen to, by name.
    heard: heard::Names,
}
impl Listens for Parcel {
    fn keys_mut(&mut self, f: &mut dyn FnMut(Key) -> Option<Key>) {
        let mut sound = Patch {
            modules: std::mem::take(&mut self.modules),
            ..Patch::default()
        };
        sound.keys_mut(f);
        self.modules = sound.modules;
        let mut notes = notefx::Chain(std::mem::take(&mut self.notes));
        notes.keys_mut(f);
        self.notes = notes.0;
        self.cells.iter_mut().for_each(|c| c.lane.keys_mut(f));
        self.modulation.keys_mut(f);
    }
}

impl Parcel {
    /// Sound devices of one list, by their addresses.
    pub fn of_modules(p: &Patch, m: &Modulators, ids: &[u16]) -> Result<Self> {
        let get = |id: &u16| p.module(p.index_of(*id)?).cloned();
        let modules: Option<Vec<Module>> = ids.iter().map(get).collect();
        let modules = modules.context(GONE)?;
        let mut all = vec![];
        modules.iter().for_each(|m| addresses(m, &mut all));
        let (modulation, left) = m.alongside(
            |h| matches!(h, Home::Module(id) if all.contains(&id)),
            |p| match p {
                Param::Module { module, .. } | Param::Hosted { module, .. } => all.contains(module),
                _ => false,
            },
        );
        let pages = p.remotes.0.iter().filter(|p| all.contains(&p.module));
        Ok(Self {
            pages: pages.cloned().collect(),
            modules,
            modulation,
            left,
            ..Self::default()
        })
    }
    /// Note effects of one list. The lane needs its identities settled.
    pub fn of_notes(l: &Lane, ids: &[u16]) -> Result<Self> {
        let fx = &l.sequence.as_ref().context(GONE)?.fx;
        let get = |id: &u16| fx.get(fx.place(*id)?).cloned();
        let notes: Option<Vec<Device>> = ids.iter().map(get).collect();
        let notes = notefx::Chain(notes.context(GONE)?);
        let all: Vec<u16> = notes.all().iter().map(|d| d.id).collect();
        let (modulation, left) = l.modulation.alongside(
            |h| matches!(h, Home::Notes(id) if all.contains(&id)),
            |p| match p {
                Param::Notes { effect, .. } | Param::NoteNode { effect, .. } => {
                    all.contains(effect)
                }
                _ => false,
            },
        );
        Ok(Self {
            notes: notes.0,
            modulation,
            left,
            ..Self::default()
        })
    }
    /// Chains of one container.
    pub fn of_cells(t: &Track, way: Way, ids: &[u16]) -> Result<Self> {
        let rig = t.lane.within(way.path()).and_then(|l| l.rig.as_ref());
        let rig = rig.context("There is no container here")?;
        let cells: Option<Vec<Cell>> = ids.iter().map(|id| rig.cell(*id).cloned()).collect();
        Self::packed(cells.context(LAYER)?, &t.bank)
    }
    /// What plays the notes of a chain, as a chain of its own.
    pub fn of_instrument(t: &Track, way: Way) -> Result<Self> {
        let mut one = t.inside(way)?;
        one.lane.players.clear();
        let id = one.enclose(Kind::Layers)?;
        let into = Way::new(&[id]);
        let (along, left) = one
            .lane
            .modulation
            .alongside(|h| h == Home::Rig, |p| p.past(into).is_some());
        let rig = one.lane.rig.as_mut().context(LAYER)?;
        let mut cell = rig.cells.pop().context(LAYER)?;
        cell.lane
            .modulation
            .graft(&along, |_| Home::Instrument, |p| p.past(into).map(Cow::into_owned))?;
        let mut out = Self::packed(vec![cell], &one.bank)?;
        out.left = left;
        Ok(out)
    }
    fn packed(mut cells: Vec<Cell>, all: &bank::Bank) -> Result<Self> {
        let mut used: Vec<u16> = vec![];
        for c in &mut cells {
            c.lane.lanes_mut(&mut |l| {
                let patch = l.sequence.as_ref().and_then(|q| q.patch.as_ref());
                used.extend(patch.iter().flat_map(|p| p.samples()));
            });
        }
        used.sort_unstable();
        used.dedup();
        let bank: Option<bank::Bank> = used.iter().map(|&i| all.get(i as usize).cloned()).collect();
        let mut out = Self {
            cells,
            bank: bank.context("Missing sample")?,
            ..Self::default()
        };
        out.renumber(&|i| used.binary_search(&i).unwrap_or(0) as u16);
        Ok(out)
    }
    fn renumber(&mut self, to: &dyn Fn(u16) -> u16) {
        for c in &mut self.cells {
            c.lane.lanes_mut(&mut |l| {
                if let Some(p) = l.sequence.as_mut().and_then(|q| q.patch.as_mut()) {
                    p.renumber(to);
                }
            });
        }
    }
    pub fn count(&self) -> usize {
        self.modules.len() + self.notes.len() + self.cells.len()
    }
    /// Take the names of what its devices listen to along.
    pub fn name_sources(&mut self, s: &Session) {
        self.heard = heard::Names::of(s, self);
    }
    /// It came to another project. What its devices listened to is looked for by
    /// name. Returns what is not here.
    pub fn abroad(&mut self, s: &mut Session) -> Result<Vec<String>> {
        let mut lost = vec![];
        let found = std::mem::take(&mut self.heard).find(s, &mut lost)?;
        self.keys_mut(&mut |key| found.key(key));
        Ok(lost)
    }
    /// Put its sound devices into a sound. Returns the address of the first
    /// one and how many routes were lost.
    pub fn put_sound(
        &self,
        sound: &mut Patch,
        modulation: &mut Modulators,
        spot: Spot,
    ) -> Result<(u16, usize)> {
        let (mut p, mut m) = (sound.clone(), modulation.clone());
        p.enabled |= p.is_empty();
        let mut names: Names = vec![];
        for (n, one) in self.modules.iter().enumerate() {
            let mut old = vec![];
            addresses(one, &mut old);
            let to = Spot {
                at: spot.at + n,
                ..spot
            };
            let at = p.put(to, vec![one.clone()])?;
            let mut fresh = vec![];
            addresses(p.module(at).context(GONE)?, &mut fresh);
            // It may have got a layer around it.
            let extra = fresh.len() - old.len();
            names.extend(old.into_iter().zip(fresh.into_iter().skip(extra)));
        }
        let first = names.first().context("Copy a device first")?.1;
        for page in &self.pages {
            let mut page = page.clone();
            page.module = new(&names, page.module).unwrap_or_default();
            for slot in page.slots.iter_mut().flatten() {
                if let Some(own) = module(&slot.param, &names) {
                    slot.param = own;
                }
            }
            p.remotes.0.push(page);
        }
        let home = |h: Home| match h {
            Home::Module(id) => new(&names, id).map_or(Home::Track, Home::Module),
            _ => Home::Track,
        };
        m.graft(&self.modulation, home, |p| module(p, &names))?;
        (*sound, *modulation) = (p, m);
        Ok((first, self.left.len()))
    }
}

impl Track {
    /// Put copied note effects into a chain. Returns the identity of the first.
    pub fn put_notes(&mut self, way: Way, to: super::Berth, p: &Parcel) -> Result<u16> {
        let t = &mut self.clone();
        let l = t.lane.within_mut(way.path()).context(LAYER)?;
        automation::settle_notes(l);
        let mut chain = notefx::Chain(p.notes.clone());
        automation::rename_notes(l, &mut chain);
        let ids = |c: &notefx::Chain| c.all().iter().map(|d| d.id).collect::<Vec<_>>();
        let old = ids(&notefx::Chain(p.notes.clone()));
        let names: Names = old.into_iter().zip(ids(&chain)).collect();
        let first = names.first().context("Copy a device first")?.1;
        let q = l.sequence.as_mut();
        let q = q.context("Only a track with notes has note effects")?;
        for (n, d) in chain.0.into_iter().enumerate() {
            q.fx.put(
                super::Berth {
                    at: to.at + n,
                    ..to
                },
                d,
            )?;
        }
        automation::settle_notes(l);
        let home = |h: Home| match h {
            Home::Notes(id) => new(&names, id).map_or(Home::Track, Home::Notes),
            _ => Home::Track,
        };
        l.modulation
            .graft(&p.modulation, home, |p| note(p, &names))?;
        *self = t.clone();
        Ok(first)
    }
    /// Add copied chains to a container, behind one of them. Returns the
    /// address of the first.
    pub fn put_cells(&mut self, way: Way, after: Option<u16>, p: &Parcel) -> Result<u16> {
        let t = &mut self.clone();
        let mut places = vec![];
        for m in &p.bank {
            let known = t.bank.iter().position(|x| Arc::ptr_eq(x, m));
            places.push(known.unwrap_or(t.bank.len()) as u16);
            if known.is_none() {
                t.bank.push(m.clone());
            }
        }
        let mut own = p.clone();
        own.renumber(&|i| places.get(i as usize).copied().unwrap_or(0));
        let (mut after, mut first) = (after, None);
        for c in own.cells {
            let id = t.add_cell(way, after, c.lane)?;
            let r = t.lane.within_mut(way.path()).and_then(|l| l.rig.as_mut());
            let r = r.context(LAYER)?;
            let used = r.cells.iter().any(|x| x.id != id && x.pad == c.pad);
            let new = r.cell_mut(id).context(LAYER)?;
            (new.on, new.off, new.bounds) = (c.on, c.off, c.bounds);
            // Its own pad, if that is free.
            if new.pad.is_some() && c.pad.is_some() && !used {
                new.pad = c.pad;
            }
            after = Some(id);
            first.get_or_insert(id);
        }
        t.compact_bank()?;
        *self = t.clone();
        first.context("Copy a device first")
    }
    /// Have a copied instrument play the notes of a chain, in place of what
    /// does so now.
    pub fn replace_instrument(&mut self, way: Way, p: &Parcel) -> Result<()> {
        ensure!(p.cells.len() == 1, "Copy one instrument first");
        let mut one = self.inside(way)?;
        let rest = std::mem::take(&mut one.lane.players);
        let old = one.enclose(Kind::Layers)?;
        let new = one.put_cells(Way::default(), Some(old), p)?;
        let r = one.lane.rig.as_mut().context(LAYER)?;
        let c = r.cell_mut(new).context(LAYER)?;
        (c.on, c.off) = (true, false);
        one.remove_cell(Way::new(&[old]))?;
        one.disclose()?;
        if one.lane.players.is_empty() {
            one.lane.players = rest;
        }
        *self = self.outside(way, one)?;
        Ok(())
    }
}
