// SPDX-License-Identifier: GPL-3.0-or-later
//! Changes to the containers of a track that keep every address right: into a
//! cell and back out, an instrument into a container and out of it, and cells
//! from one container to another.
use crate::lang::say;
use super::*;
use crate::audio::{
    modulation::Home,
    sound::{self, nest::Spot, Module},
};

/// Whether something belongs to the instrument itself, and goes with it.
fn rides(p: &Param) -> bool {
    matches!(
        p,
        Param::Instrument(_)
            | Param::Patch { .. }
            | Param::Zone { .. }
            | Param::Plugin { .. }
            | Param::Player { .. }
            | Param::Control(_)
            | Param::Voice(_)
            | Param::Rig(_)
            | Param::Edge { .. }
            | Param::Within { .. }
    )
}
/// Whether curves differ from what they are in the cell, and put them back.
fn unlead(outer: &mut Vec<Curve>, id: u16, inner: Vec<Curve>) {
    if led(outer, &way(id)) == inner {
        return;
    }
    let mut inner: Vec<Curve> = inner
        .into_iter()
        .map(|c| Curve {
            param: c.param.under(Way::new(&[id])),
            ..c
        })
        .collect();
    // Those that were there keep their places.
    outer.retain_mut(|c| match c.param.base() {
        Param::Within { cell, .. } if *cell == id => {
            let at = inner.iter().position(|x| x.param == c.param);
            at.map(|i| *c = inner.remove(i)).is_some()
        }
        _ => true,
    });
    outer.extend(inner);
}

impl Lane {
    /// Every list of curves on this track: its own, and those of clips.
    pub(in crate::session) fn curve_lists(&mut self) -> impl Iterator<Item = &mut Vec<Curve>> {
        let slots = self.slots.iter_mut().flatten().flatten();
        let clips = self.clips.iter_mut().chain(slots).map(|c| &mut c.curves);
        let sweeps = launcher::sweeps::lists(&mut self.sweeps);
        clips.chain(sweeps).chain([&mut self.curves])
    }
    /// Give everything that is named by curves and modulators another address.
    /// What gets none goes. Returns how many were lost.
    pub fn readdress(&mut self, to: &dyn Fn(&Param) -> Option<Param>) -> usize {
        let mut lost = 0;
        // What is laid over a setting goes where that goes.
        let to = |p: &Param| p.through(to);
        let mut turn = |p: &mut Param| match to(p) {
            Some(new) => {
                *p = new;
                true
            }
            None => {
                lost += 1;
                false
            }
        };
        for list in self.curve_lists() {
            list.retain_mut(|c| turn(&mut c.param));
        }
        // Lanes go along. One without a curve is no loss.
        self.strands.rename(|p| to(p).map(|new| *p = new).is_some());
        for m in &mut self.modulation.list {
            m.routes.retain_mut(|r| turn(&mut r.to));
        }
        let gone = std::cell::Cell::new(0);
        self.rename_carried(|p| {
            let new = to(p).map(|new| *p = new).is_some();
            gone.set(gone.get() + !new as usize);
            new
        });
        lost + gone.get()
    }
}
/// How an address changes when what was behind one way is behind another.
fn moved(p: &Param, from: Way, to: Way) -> Option<Param> {
    Some(match p.past(from) {
        Some(p) => p.into_owned().under(to),
        None => p.clone(),
    })
}

impl Track {
    /// This track as if only the cell at the end of a way were on it. Whatever
    /// shows or changes a track can do so with a cell.
    pub fn inside(&self, path: Way) -> Result<Self> {
        let mut out = self.clone();
        for &id in path.path() {
            let mut lane = cell(&out, id, &way(id))?;
            // Where the track is, and what it takes its notes from.
            lane.folder = out.lane.folder;
            lane.look = out.lane.look;
            lane.record = out.lane.record;
            lane.group = out.lane.group;
            out.lane = lane;
        }
        Ok(out)
    }
    /// The whole track again, with what has become of the cell.
    pub fn outside(&self, path: Way, inner: Self) -> Result<Self> {
        let Some((around, id)) = path.out() else {
            return Ok(inner);
        };
        let same = self.inside(path)?;
        let banks = same.bank.iter().zip(&inner.bank);
        if same.lane == inner.lane
            && same.bank.len() == inner.bank.len()
            && banks.into_iter().all(|(a, b)| Arc::ptr_eq(a, b))
        {
            return Ok(self.clone());
        }
        let outer = self.inside(around)?;
        let was = outer.lane.rig.as_ref().and_then(|r| r.cell(id));
        let was = was.context("This layer is gone")?.lane.clone();
        let mut new = outer.clone();
        let Self { mut lane, bank, .. } = inner;
        unlead(&mut new.lane.curves, id, std::mem::take(&mut lane.curves));
        new.lane.strands.unlead(id, std::mem::take(&mut lane.strands));
        let carries = new.lane.carries().next().is_some();
        let carried = carries.then(|| lane.all_carried());
        let clips = std::mem::take(&mut lane.clips);
        for (to, from) in new.lane.clips.iter_mut().zip(clips) {
            unlead(&mut to.curves, id, from.curves);
        }
        let slots = lane.slots.take().into_iter().flatten();
        for (to, from) in new.lane.slots.iter_mut().flatten().zip(slots) {
            if let (Some(to), Some(from)) = (to, from) {
                unlead(&mut to.curves, id, from.curves);
            }
        }
        let own = std::mem::take(&mut lane.sweeps);
        for (to, from) in new.lane.sweeps.iter_mut().zip(own) {
            if let (Some(to), Some(from)) = (to, from) {
                unlead(&mut to.curves, id, from.curves);
            }
        }
        // Notes and events are those of the track, with what has become of the
        // curves that they carry into the chain.
        if let Some(inner) = carried {
            new.lane.unlead_carried(id, inner);
        }
        // What it only had from around it.
        let (q, old) = (lane.sequence.as_mut(), was.sequence.as_ref());
        let (q, old) = q.zip(old).context("This layer has no instrument")?;
        q.clear_notes();
        (q.bpm, q.bars, q.seed, q.straight) = (old.bpm, old.bars, old.seed, old.straight);
        lane.swing = was.swing;
        lane.routing = was.routing;
        lane.follow = was.follow;
        lane.folder = was.folder;
        lane.look = was.look;
        lane.record = was.record;
        lane.group = was.group;
        // Samples that came along, behind those that are there.
        let mut places = vec![];
        for m in &bank {
            let known = new.bank.iter().position(|x| Arc::ptr_eq(x, m));
            places.push(known.unwrap_or(new.bank.len()) as u16);
            if known.is_none() {
                new.bank.push(m.clone());
            }
        }
        lane.lanes_mut(&mut |l| {
            if let Some(p) = l.sequence.as_mut().and_then(|q| q.patch.as_mut()) {
                p.renumber(|i| places.get(i as usize).copied().unwrap_or(0));
            }
        });
        let rig = new.lane.rig.as_mut().context("This layer is gone")?;
        rig.cell_mut(id).context("This layer is gone")?.lane = lane;
        new.compact_bank()?;
        if around.path().is_empty() {
            let deep = new.lane.rig.as_ref().is_none_or(|r| r.depth() <= DEEP);
            ensure!(deep, LIMIT);
        }
        self.outside(around, new)
    }

    /// The notes and the instrument at the end of a way, with its own samples
    /// and none of the chains beside it.
    pub fn own(&self, path: Way) -> Result<(Sequence, bank::Bank)> {
        if self.lane.rig.is_none() {
            return Ok((self.sequence()?, self.bank.clone()));
        }
        let mut q = match path.out() {
            None => self.sequence()?,
            Some(_) => {
                let l = self
                    .lane
                    .within(path.path())
                    .context("This layer is gone")?;
                let q = l.sequence.clone();
                q.context("This layer has no instrument")?
            }
        };
        let used = q.patch.as_mut().map_or_else(Vec::new, |p| p.compact());
        let some = used.iter().map(|&i| self.bank.get(i as usize).cloned());
        let own: Option<bank::Bank> = some.collect();
        Ok((q, own.context("Missing sample")?))
    }

    /// Put the instrument of this track into a container of its own, with the
    /// note plug-ins in front of it. A container goes into another one.
    pub fn enclose(&mut self, kind: Kind) -> Result<u16> {
        // Corners are called after where they are.
        let name = match kind {
            Kind::Corners => String::new(),
            _ => self.sings(),
        };
        let l = &mut self.lane;
        let q = l.sequence.as_mut();
        let q = q.context("Only a track with notes has an instrument to put into a container")?;
        ensure!(
            q.sample.is_none(),
            "This sampler plays the audio of its track. Turn it into a sampler instrument first"
        );
        let deep = l.rig.as_ref().map_or(0, |r| r.depth());
        ensure!(deep < DEEP, LIMIT);
        ensure!(
            kind != Kind::Pads || l.rig.is_none(),
            "The pads have chains already"
        );
        let mut inner = Lane::cell(name);
        inner.voice = std::mem::take(&mut l.voice);
        let mut own = q.clone();
        own.clear_notes();
        own.fx = Default::default();
        own.program = None;
        inner.sequence = Some(own);
        let plain = Sequence::new(q.bpm, q.bars);
        (q.osc_mix, q.osc_interval, q.fm) = (plain.osc_mix, plain.osc_interval, plain.fm);
        (q.attack, q.release, q.inside) = (plain.attack, plain.release, plain.inside);
        (q.instrument, q.patch) = (plain.instrument, None);
        q.remotes = plain.remotes;
        if l.plugin.as_ref().is_some_and(|p| p.instrument()) {
            inner.plugin = l.plugin.take();
            inner.bypass = std::mem::take(&mut l.bypass);
            inner.rest.plugin = std::mem::take(&mut l.rest.plugin);
        }
        inner.rest.instrument = std::mem::take(&mut l.rest.instrument);
        inner.players = std::mem::take(&mut l.players);
        inner.rig = l.rig.take();
        let mut rig = Rig::new(kind);
        let id = match rig.cells.first_mut() {
            Some(c) => {
                c.lane = inner;
                c.id
            }
            None => rig.add(inner),
        };
        l.rig = Some(Box::new(rig));
        let into = Way::new(&[id]);
        l.readdress(&|p| {
            Some(match rides(p) {
                true => p.clone().under(into),
                false => p.clone(),
            })
        });
        for m in &mut l.modulation.list {
            if matches!(
                m.home,
                Home::Instrument | Home::Plugin | Home::Player(_) | Home::Rig
            ) {
                m.home = Home::Rig;
            }
        }
        Ok(id)
    }
    /// What plays its notes.
    pub fn sings(&self) -> String {
        let l = &self.lane;
        if let Some(r) = l.rigged() {
            return r.title().into();
        }
        if let Some(p) = l.instrument() {
            return p.name();
        }
        let q = l.sequence.as_ref();
        let patch = q.and_then(|q| q.patch.as_ref());
        patch.map_or_else(|| say("Synth").into(), |p| say(p.kind.name()).into())
    }
    /// Let the only instrument in the container play on the track again.
    /// Returns how many curves and modulators had nowhere to go.
    pub fn disclose(&mut self) -> Result<usize> {
        let t = &mut self.clone();
        let l = &mut t.lane;
        automation::settle_notes(l);
        let last = automation::note_ids(l).into_iter().max();
        let named = automation::named(l).filter_map(|p| match *p {
            Param::Notes { effect, .. } | Param::NoteNode { effect, .. } => Some(effect),
            _ => None,
        });
        let mut next = named.max().max(last).unwrap_or(0);
        let rig = l.rig.take().context("There is no container here")?;
        ensure!(
            rig.kind != Kind::Pads,
            "The pads of a drum machine stay where they are"
        );
        let mut cells: Vec<Cell> = rig.cells.into_iter().filter(Cell::plays).collect();
        ensure!(
            cells.len() == 1,
            "Several instruments play side by side here. Switch off or remove all but one first"
        );
        let Cell {
            id, lane: mut c, ..
        } = cells.remove(0);
        automation::settle_notes(&mut c);
        ensure!(
            c.routing.sends.is_empty(),
            "This layer has sends of its own, which would leave from elsewhere on the track. Remove them first"
        );
        ensure!(
            l.modular.nodes.is_empty() || c.modular.nodes.is_empty(),
            "Both this layer and the track have a patch"
        );
        ensure!(
            c.sound.routes.is_empty(),
            "The rack modulators of this layer have no place on the track"
        );
        let q = l.sequence.as_mut().context("Missing notes")?;
        let own = c.sequence.take().context("This layer has no instrument")?;
        // Its note effects come behind those of the track.
        let mut fx = own.fx;
        let mut effects = vec![];
        fx.each_mut(&mut |d| {
            next += 1;
            effects.push((d.id, next));
            d.id = next;
        });
        let mut all = std::mem::take(&mut q.fx);
        all.0.extend(fx.0);
        ensure!(all.valid(), notefx::Chain::full());
        *q = Sequence {
            bpm: q.bpm,
            bars: q.bars,
            notes: std::mem::take(&mut q.notes),
            phrases: std::mem::take(&mut q.phrases),
            seed: q.seed,
            straight: q.straight,
            program: q.program,
            fx: all,
            ..own
        };
        l.voice = c.voice;
        l.rig = c.rig.take();
        // What was deactivated as a whole does not come to life on its way out.
        if let Some(r) = &mut l.rig {
            r.off |= rig.off;
        }
        l.rest.instrument = c.rest.instrument || rig.off;
        l.players = std::mem::take(&mut c.players);
        // And its devices ahead of those.
        let mut devices = std::mem::take(&mut c.sound.modules);
        if !c.sound.enabled {
            devices.iter_mut().for_each(|m| m.on = false);
        }
        match c.plugin.take() {
            Some(p) if p.instrument() => {
                ensure!(l.plugin.is_none(), "The track has another plug-in");
                (l.plugin, l.bypass) = (Some(p), c.bypass);
                l.rest.plugin = c.rest.plugin || rig.off;
            }
            Some(p) => {
                let mut m = Module::host(p);
                (m.on, m.off) = (!c.bypass, c.rest.plugin);
                devices.push(m);
            }
            None => {}
        }
        let gain = c.volume.max(1e-3).xlog10() as f32 * 20. + rig.params[0];
        let set = |m: &mut Module, gain: f32, pan: f32| {
            for (v, spec) in m.params.iter_mut().zip(m.kind.specs()) {
                match spec.name {
                    "Gain" | "Level" => *v = gain.clamp(spec.min, spec.max),
                    "Pan" => *v = pan,
                    _ => {}
                }
            }
        };
        if c.pan != 0. {
            // Only a layer has the same pan.
            let mut m = Module::layer(std::mem::take(&mut devices));
            set(&mut m, gain, c.pan as f32);
            let mut all = Module::new(sound::Kind::Layers);
            all.chains = vec![vec![m]];
            // Nothing leads to these, and zero may be a device's own address.
            (all.id, all.chains[0][0].id) = (u16::MAX, u16::MAX);
            devices.push(all);
        } else if gain.abs() > 1e-3 {
            let mut m = Module::new(sound::Kind::Tool);
            set(&mut m, gain, 0.);
            m.id = u16::MAX;
            devices.push(m);
        }
        fn count(list: &[Module], ids: &mut Vec<u16>) {
            for m in list {
                ids.push(m.id);
                m.chains.iter().for_each(|c| count(c, ids));
            }
        }
        let mut modules = vec![];
        count(&devices, &mut modules);
        if !devices.is_empty() {
            if !l.sound.enabled {
                l.sound.modules.iter_mut().for_each(|m| m.on = false);
                l.sound.enabled = true;
            }
            let known: Vec<u16> = modules.clone();
            l.sound.put(Spot { home: None, at: 0 }, devices)?;
            let mut new = vec![];
            count(&l.sound.modules, &mut new);
            modules = new.into_iter().take(known.len()).collect();
            let pairs = known.into_iter().zip(modules).collect::<Vec<_>>();
            return t.land(id, c, &effects, &pairs, self);
        }
        t.land(id, c, &effects, &[], self)
    }
    /// The curves and modulators of a cell that is on the track now.
    fn land(
        &mut self,
        id: u16,
        mut c: Lane,
        effects: &[(u16, u16)],
        modules: &[(u16, u16)],
        to: &mut Self,
    ) -> Result<usize> {
        let of = |all: &[(u16, u16)], id: u16| all.iter().find(|x| x.0 == id).map(|x| x.1);
        let own = |p: &Param| -> Option<Param> {
            let mut p = p.clone();
            match &mut p {
                Param::Notes { effect, .. } | Param::NoteNode { effect, .. } => {
                    *effect = of(effects, *effect)?;
                }
                Param::Module { module, .. } | Param::Hosted { module, .. } => {
                    *module = of(modules, *module)?;
                }
                Param::Node { .. } => {}
                p if rides(p) => {}
                _ => return None,
            }
            Some(p)
        };
        if !c.modular.nodes.is_empty() {
            self.lane.modular = std::mem::take(&mut c.modular);
            self.lane.rest.patch = c.rest.patch;
        }
        let l = &mut self.lane;
        let mut lost = l.readdress(&|p| match p {
            Param::Within { cell, param } if *cell == id => own(param),
            Param::Within { .. } | Param::Rig(_) | Param::Edge { .. } => None,
            p => Some(p.clone()),
        });
        for m in &mut l.modulation.list {
            if m.home == Home::Rig {
                m.home = Home::Instrument;
            }
        }
        let routes = |m: &crate::audio::modulation::Modulators| {
            m.list.iter().map(|m| m.routes.len()).sum::<usize>()
        };
        let before = routes(&l.modulation) + routes(&c.modulation);
        l.modulation.graft(
            &c.modulation,
            |h| match h {
                Home::Notes(id) => of(effects, id).map_or(Home::Track, Home::Notes),
                Home::Module(id) => of(modules, id).map_or(Home::Track, Home::Module),
                Home::Insert(_) => Home::Track,
                h => h,
            },
            own,
        )?;
        lost += before.saturating_sub(routes(&l.modulation));
        self.compact_bank()?;
        *to = self.clone();
        Ok(lost)
    }

    /// Take a cell to a place in another container of this track, or in the
    /// same one. Returns the way to it there.
    pub fn carry_cell(&mut self, from: Way, to: Way, at: usize) -> Result<Way> {
        let t = &mut self.clone();
        let (home, id) = from.out().context("Choose a layer")?;
        if home == to {
            let r = t.lane.within_mut(home.path()).and_then(|l| l.rig.as_mut());
            let r = r.context("There is no container here")?;
            let i = r.index(id).context("This layer is gone")?;
            let c = r.cells.remove(i);
            let at = at.min(r.cells.len());
            r.cells.insert(at, c);
            *self = t.clone();
            return Ok(from);
        }
        ensure!(
            !to.path().starts_with(from.path()),
            "A container does not go into itself"
        );
        let r = t.lane.within_mut(home.path()).and_then(|l| l.rig.as_mut());
        let r = r.context("There is no container here")?;
        ensure!(
            r.cells.len() > *r.kind.room().start(),
            "This container keeps its {what}",
            what = match r.kind {
                Kind::Corners => "four corners",
                _ => "instrument",
            }
        );
        let i = r.index(id).context("This layer is gone")?;
        let c = r.cells.remove(i);
        let r = t.lane.within_mut(to.path()).and_then(|l| l.rig.as_mut());
        let r = r.context("There is no container here")?;
        ensure!(r.cells.len() < *r.kind.room().end(), r.kind.full());
        ensure!(
            r.kind != Kind::Pads && c.pad.is_none(),
            "Pads have places of their own"
        );
        let new = r.add(c.lane);
        let mut last = r.cells.pop().context("No layer")?;
        (last.on, last.off, last.bounds) = (c.on, c.off, c.bounds);
        let at = at.min(r.cells.len());
        r.cells.insert(at, last);
        let there = to.then(new);
        ensure!(t.lane.rig.as_ref().is_none_or(|r| r.depth() <= DEEP), LIMIT);
        // Curves of the track follow it, and so do modulators on every level
        // that has both places in it.
        let (a, b) = (from.path(), there.path());
        let both = home.path().iter().zip(to.path());
        for n in 0..=both.take_while(|(a, b)| a == b).count() {
            let (from, there) = (Way::new(&a[n..]), Way::new(&b[n..]));
            let l = t.lane.within_mut(&a[..n]).context("This layer is gone")?;
            l.readdress(&|p| moved(p, from, there));
        }
        *self = t.clone();
        Ok(there)
    }
    /// Take a cell away, with the curves for everything in it.
    pub fn remove_cell(&mut self, path: Way) -> Result<Lane> {
        let (home, id) = path.out().context("Choose a layer")?;
        let r = self
            .lane
            .within_mut(home.path())
            .and_then(|l| l.rig.as_mut());
        let r = r.context("There is no container here")?;
        ensure!(
            r.cells.len() > *r.kind.room().start(),
            "Unwrap or remove the container instead"
        );
        let i = r.index(id).context("This layer is gone")?;
        let c = r.cells.remove(i);
        self.rename(home, &|p| match p {
            Param::Within { cell, .. } | Param::Edge { cell, .. } if *cell == id => None,
            p => Some(p.clone()),
        })?;
        self.compact_bank()?;
        Ok(c.lane)
    }
}

impl Session {
    /// Give the chain at the end of a way other notes effects or another
    /// instrument, as `Track::own` hands them out.
    pub fn put_own(
        &mut self,
        track: usize,
        path: Way,
        mut q: Sequence,
        own: bank::Bank,
    ) -> Result<()> {
        let t = self.tracks.get(track).context("Select a track")?;
        if t.lane.rig.is_none() {
            return self.reinstrument(track, q, own);
        }
        let mut all = t.bank.clone();
        let mut places = vec![];
        for m in &own {
            let known = all.iter().position(|x| Arc::ptr_eq(x, m));
            places.push(known.unwrap_or(all.len()) as u16);
            if known.is_none() {
                all.push(m.clone());
            }
        }
        if let Some(p) = &mut q.patch {
            p.renumber(|i| places.get(i as usize).copied().unwrap_or(0));
        }
        if path.out().is_none() {
            return self.reinstrument(track, q, all);
        }
        let mut new = t.clone();
        new.bank = all;
        let l = new.lane.within_mut(path.path());
        l.context("This layer is gone")?.sequence = Some(q);
        new.compact_bank()?;
        let fits = new.lane.rig.as_ref().is_some_and(|r| r.valid());
        ensure!(fits, "This does not fit into a layer");
        self.tracks[track] = new;
        Ok(())
    }
}
