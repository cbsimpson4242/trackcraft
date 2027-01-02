// SPDX-License-Identifier: GPL-3.0-or-later
//! Devices from one place on a track to another, whichever chains lie between.
//! What was set for them goes along: their curves, the modulators that live on
//! them, and every route that can still reach them. The chain of the track and
//! those in a container are the same to all of this.
use super::*;
use crate::audio::{
    modulation::Home,
    sound::{nest::Spot, Module},
};
use notefx::{nest as notes, Device};

/// Where a note effect goes: into this one, or on the chain itself, and how
/// many come before it there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Berth {
    pub home: Option<u16>,
    pub at: usize,
}
pub(super) const GONE: &str = "This device is gone";
pub(super) const LAYER: &str = "This layer is gone";

/// Old and new addresses of the devices that move.
pub(super) type Names = Vec<(u16, u16)>;
pub(super) fn new(all: &Names, id: u16) -> Option<u16> {
    all.iter().find(|x| x.0 == id).map(|x| x.1)
}

impl notefx::Chain {
    /// The place of the effect with this identity among all.
    pub fn place(&self, id: u16) -> Option<usize> {
        self.all().iter().position(|d| d.id == id)
    }
    /// The list in an effect, or that of the chain itself.
    fn list(&mut self, home: Option<u16>) -> Option<&mut Vec<Device>> {
        match home {
            None => Some(&mut self.0),
            Some(id) => {
                let at = self.place(id)?;
                self.get_mut(at)?.inside_mut()
            }
        }
    }
    /// Where one is.
    pub fn berth(&self, id: u16) -> Option<Berth> {
        fn walk(list: &[Device], home: Option<u16>, id: u16) -> Option<Berth> {
            if let Some(at) = list.iter().position(|d| d.id == id) {
                return Some(Berth { home, at });
            }
            list.iter().find_map(|d| walk(d.inside(), Some(d.id), id))
        }
        walk(&self.0, None, id)
    }
    /// Put an effect somewhere, in a layer of its own where there are layers.
    /// Every effect needs its identity by then. Returns the place of it.
    pub fn put(&mut self, to: Berth, mut d: Device) -> Result<usize> {
        let mut out = self.clone();
        let kind = match to.home {
            Some(id) => {
                let home = out.place(id).and_then(|at| out.get(at));
                Some(home.context("This container is gone")?.kind)
            }
            None => None,
        };
        let layered = kind.is_some_and(notefx::Kind::layered);
        if d.kind == notefx::Kind::Layer && !layered {
            // Outside of its container a layer is a plain group.
            d = Device {
                chains: d.chains,
                name: d.name,
                id: d.id,
                on: d.on,
                off: d.off,
                ..Device::new(notefx::Kind::Group)
            };
        }
        let id = d.id;
        if layered && d.kind != notefx::Kind::Layer {
            d = Device::layer(vec![d]);
        }
        let list = out.list(to.home).context("This effect holds no others")?;
        let at = to.at.min(list.len());
        list.insert(at, d);
        ensure!(out.valid(), Self::full());
        *self = out;
        self.place(id).context(GONE)
    }
    /// Put effects that follow each other into a container, in place of the
    /// first. Returns the place of the container.
    pub fn wrap(&mut self, first: usize, count: usize, kind: notefx::Kind) -> Result<usize> {
        ensure!(
            kind.holds() && kind != notefx::Kind::Layer,
            "Choose a container"
        );
        let mut out = self.clone();
        let (list, at) = notes::locate(&mut out.0, first).context(GONE)?;
        let last = (at + count.max(1)).min(list.len());
        let inside: Vec<_> = list.drain(at..last).collect();
        ensure!(
            inside.iter().all(|d| d.kind != notefx::Kind::Layer),
            "Wrap the layers' container, or the effects in a layer"
        );
        let inside = match kind.layered() {
            true => vec![Device::layer(inside)],
            false => inside,
        };
        let mut d = Device::new(kind);
        *d.inside_mut().context("Choose a container")? = inside;
        list.insert(at, d);
        ensure!(out.valid(), Self::full());
        *self = out;
        Ok(first)
    }
    /// Put what is in a container in its place.
    pub fn unwrap(&mut self, at: usize) -> Result<usize> {
        let (list, i) = notes::locate(&mut self.0, at).context(GONE)?;
        let d = &list[i];
        ensure!(d.kind.holds(), "Choose a container to unwrap");
        ensure!(
            d.kind != notefx::Kind::Layer,
            "Unwrap the container of this layer"
        );
        let mut lists = match d.kind.layered() {
            true => d.inside().iter().map(|l| l.inside().to_vec()).collect(),
            false => vec![d.inside().to_vec()],
        };
        lists.retain(|l| !l.is_empty());
        ensure!(
            lists.len() <= 1,
            "Several layers play side by side here. Empty all but one first"
        );
        list.splice(i..=i, lists.pop().unwrap_or_default());
        Ok(at)
    }
}

/// Every address in a device, itself first.
pub(super) fn addresses(m: &Module, out: &mut Vec<u16>) {
    out.push(m.id);
    m.chains.iter().flatten().for_each(|m| addresses(m, out));
}
/// What an address of a device that moved is called now.
pub(super) fn module(p: &Param, all: &Names) -> Option<Param> {
    let mut p = p.clone();
    match &mut p {
        Param::Module { module, .. } | Param::Hosted { module, .. } => *module = new(all, *module)?,
        _ => return None,
    }
    Some(p)
}
pub(super) fn note(p: &Param, all: &Names) -> Option<Param> {
    let mut p = p.clone();
    match &mut p {
        Param::Notes { effect, .. } | Param::NoteNode { effect, .. } => {
            *effect = new(all, *effect)?;
        }
        _ => return None,
    }
    Some(p)
}

impl Track {
    /// Take a sound device to another place, in any chain. Returns the address
    /// it has there and how many routes could not follow.
    pub fn carry_module(
        &mut self,
        from: Way,
        id: u16,
        to: Way,
        spot: Spot,
    ) -> Result<(u16, usize)> {
        let t = &mut self.clone();
        let l = t.lane.within_mut(from.path()).context(LAYER)?;
        let i = l.sound.index_of(id).context(GONE)?;
        if from == to {
            l.sound.carry(i, spot)?;
            *self = t.clone();
            return Ok((id, 0));
        }
        let m = l.sound.module(i).context(GONE)?.clone();
        ensure!(
            !l.sound
                .routes
                .iter()
                .any(|r| r.module == id || m.holds(r.module)),
            "A rack modulator of its sound moves this device. Clear that route first"
        );
        l.sound.remove(i);
        let mut old = vec![];
        addresses(&m, &mut old);
        let l = t.lane.within_mut(to.path()).context(LAYER)?;
        let at = l.sound.put(spot, vec![m])?;
        let mut fresh = vec![];
        addresses(l.sound.module(at).context(GONE)?, &mut fresh);
        // It may have got a layer around it.
        let extra = fresh.len() - old.len();
        let names: Names = old.into_iter().zip(fresh.into_iter().skip(extra)).collect();
        let there = new(&names, id).context(GONE)?;
        let home = |h: Home| match h {
            Home::Module(id) => new(&names, id).map(Home::Module),
            _ => None,
        };
        let lost = t.follow(from, to, &home, &|p| module(p, &names))?;
        *self = t.clone();
        Ok((there, lost))
    }
    /// The same for a note effect. Those of both chains need their identities.
    pub fn carry_note(
        &mut self,
        from: Way,
        id: u16,
        to: Way,
        berth: Berth,
    ) -> Result<(u16, usize)> {
        let t = &mut self.clone();
        let l = t.lane.within_mut(from.path()).context(LAYER)?;
        automation::settle_notes(l);
        let fx = &mut l.sequence.as_mut().context(GONE)?.fx;
        let at = fx.place(id).context(GONE)?;
        let (list, i) = notes::locate(&mut fx.0, at).context(GONE)?;
        let d = list.remove(i);
        let one = notefx::Chain(vec![d.clone()]);
        if from == to {
            ensure!(
                berth.home.is_none_or(|h| one.place(h).is_none()),
                "A container cannot go into itself"
            );
            fx.put(berth, d)?;
            automation::settle_notes(l);
            *self = t.clone();
            return Ok((id, 0));
        }
        let l = t.lane.within_mut(to.path()).context(LAYER)?;
        automation::settle_notes(l);
        let mut chain = one.clone();
        automation::rename_notes(l, &mut chain);
        let ids = |c: &notefx::Chain| c.all().iter().map(|d| d.id).collect::<Vec<_>>();
        let names: Names = ids(&one).into_iter().zip(ids(&chain)).collect();
        let q = l
            .sequence
            .as_mut()
            .context("This layer has no instrument")?;
        q.fx.put(berth, chain.0.remove(0))?;
        automation::settle_notes(l);
        let there = new(&names, id).context(GONE)?;
        let home = |h: Home| match h {
            Home::Notes(id) => new(&names, id).map(Home::Notes),
            _ => None,
        };
        let lost = t.follow(from, to, &home, &|p| note(p, &names))?;
        *self = t.clone();
        Ok((there, lost))
    }
    /// Have everything that knows a device find it in another chain. `own` says
    /// what its settings are called there, and `home` what the device itself is.
    fn follow(
        &mut self,
        from: Way,
        to: Way,
        home: &dyn Fn(Home) -> Option<Home>,
        own: &dyn Fn(&Param) -> Option<Param>,
    ) -> Result<usize> {
        let mut lost = 0;
        // Modulators that live on it go first.
        let l = self.lane.within_mut(from.path()).context(LAYER)?;
        let mine: Vec<u16> = l
            .modulation
            .list
            .iter()
            .filter(|m| home(m.home).is_some())
            .map(|m| m.id)
            .collect();
        let routes = |all: &crate::audio::modulation::Modulators| {
            all.list.iter().map(|m| m.routes.len()).sum::<usize>()
        };
        if !mine.is_empty() {
            let mut along = l.modulation.clone();
            along.list.retain(|m| mine.contains(&m.id));
            for id in &mine {
                l.modulation.remove(*id);
            }
            let l = self.lane.within_mut(to.path()).context(LAYER)?;
            let before = routes(&l.modulation) + routes(&along);
            l.modulation
                .graft(&along, |h| home(h).unwrap_or(Home::Track), own)?;
            lost += before.saturating_sub(routes(&l.modulation));
        }
        // Then every level that has both places in it, and those that have
        // only the old one.
        let (a, b) = (from.path(), to.path());
        let both = a.iter().zip(b).take_while(|(a, b)| a == b).count();
        for n in 0..=a.len() {
            let there = (n <= both).then(|| Way::new(&b[n..]));
            let here = Way::new(&a[n..]);
            let l = self.lane.within_mut(&a[..n]).context(LAYER)?;
            lost += l.readdress(&|p| match p.past(here).and_then(|p| own(&p)) {
                Some(new) => there.map(|way| new.under(way)),
                None => Some(p.clone()),
            });
        }
        Ok(lost)
    }
    /// Take the whole container away. The track plays its notes with the plain
    /// synthesizer again.
    pub fn remove_rig(&mut self, path: Way) -> Result<()> {
        let l = self.lane.within_mut(path.path()).context(LAYER)?;
        l.rig.take().context("There is no container here")?;
        for m in &mut l.modulation.list {
            if m.home == Home::Rig {
                m.home = Home::Track;
            }
        }
        self.rename(path, &|p| {
            let gone = matches!(p, Param::Within { .. } | Param::Rig(_) | Param::Edge { .. });
            (!gone).then(|| p.clone())
        })?;
        self.compact_bank()
    }
    /// Give the settings of a chain other addresses, wherever they are named:
    /// on the track, its clips, and every level between. Those that get none
    /// are forgotten. Returns how many were.
    pub fn rename(&mut self, path: Way, to: &dyn Fn(&Param) -> Option<Param>) -> Result<usize> {
        let mut lost = 0;
        let all = path.path();
        for n in 0..=all.len() {
            let here = Way::new(&all[n..]);
            let l = self.lane.within_mut(&all[..n]).context(LAYER)?;
            lost += l.readdress(&|p| match p.past(here) {
                Some(own) => to(&own).map(|p| p.under(here)),
                None => Some(p.clone()),
            });
        }
        Ok(lost)
    }
    /// The same for hosted note effects, which are named by their positions.
    /// `to` gives the new one.
    fn renumber_players(&mut self, path: Way, to: &dyn Fn(u8) -> Option<u8>) -> Result<()> {
        self.rename(path, &|p| match p {
            Param::Player { at, id } => to(*at).map(|at| Param::Player { at, id: *id }),
            p => Some(p.clone()),
        })?;
        let l = self.lane.within_mut(path.path()).context(LAYER)?;
        for m in &mut l.modulation.list {
            if let Home::Player(at) = m.home {
                m.home = to(at).map_or(Home::Track, Home::Player);
            }
        }
        Ok(())
    }
    pub fn remove_player(&mut self, path: Way, i: usize) -> Result<()> {
        let l = self.lane.within_mut(path.path()).context(LAYER)?;
        ensure!(i < l.players.len(), GONE);
        l.players.remove(i);
        let i = i as u8;
        self.renumber_players(path, &|at| match at.cmp(&i) {
            std::cmp::Ordering::Less => Some(at),
            std::cmp::Ordering::Equal => None,
            std::cmp::Ordering::Greater => Some(at - 1),
        })
    }
    /// Take a hosted note effect to a place in any chain that has an instrument
    /// of its own. `at` counts without it. Returns where it is there, and how
    /// many routes could not follow.
    pub fn carry_player(
        &mut self,
        from: Way,
        i: usize,
        to: Way,
        at: usize,
    ) -> Result<(usize, usize)> {
        const MOVING: u8 = u8::MAX;
        let t = &mut self.clone();
        let l = t.lane.within_mut(from.path()).context(LAYER)?;
        ensure!(i < l.players.len(), GONE);
        let player = l.players.remove(i);
        let l = t.lane.within_mut(to.path()).context(LAYER)?;
        ensure!(
            l.rigged().is_none(),
            "Note plug-ins go into the chains of a container, each ahead of its instrument"
        );
        ensure!(
            l.players.len() < hosted::MAX_PLAYERS,
            "Up to {what} note effects in front of an instrument",
            what = hosted::MAX_PLAYERS
        );
        let at = at.min(l.players.len());
        l.players.insert(at, player);
        let (i, new) = (i as u8, at as u8);
        t.renumber_players(from, &|at| {
            Some(match at.cmp(&i) {
                std::cmp::Ordering::Less => at,
                std::cmp::Ordering::Equal => MOVING,
                std::cmp::Ordering::Greater => at - 1,
            })
        })?;
        t.renumber_players(to, &|at| {
            Some(if at >= new && at != MOVING {
                at + 1
            } else {
                at
            })
        })?;
        let lost = if from == to {
            t.renumber_players(to, &|at| Some(if at == MOVING { new } else { at }))?;
            0
        } else {
            let home = |h: Home| (h == Home::Player(MOVING)).then_some(Home::Player(new));
            t.follow(from, to, &home, &|p| match p {
                Param::Player { at: MOVING, id } => Some(Param::Player { at: new, id: *id }),
                _ => None,
            })?
        };
        *self = t.clone();
        Ok((at, lost))
    }
    /// Add a chain with an instrument to a container, behind another one.
    /// Returns its address.
    pub fn add_cell(&mut self, path: Way, after: Option<u16>, lane: Lane) -> Result<u16> {
        let l = self.lane.within_mut(path.path()).context(LAYER)?;
        let r = l.rig.as_mut().context("There is no container here")?;
        ensure!(
            r.cells.len() < *r.kind.room().end(),
            match r.kind {
                Kind::Chain => "This container holds one instrument. Wrap it in layers for more",
                Kind::Corners => "This container has its four corners already",
                _ => FULL,
            }
        );
        let pad = match r.kind {
            Kind::Pads => {
                let free = |p: &u8| r.cells.iter().all(|c| c.pad != Some(*p));
                let mut all = 0..crate::audio::instruments::PADS as u8;
                Some(all.find(free).context("Every pad has a chain")?)
            }
            _ => None,
        };
        let at = after.and_then(|id| r.index(id));
        let id = r.add(lane);
        let mut c = r.cells.pop().context(LAYER)?;
        c.pad = pad;
        r.cells.insert(at.map_or(r.cells.len(), |i| i + 1), c);
        let deep = self.lane.rig.as_ref().is_none_or(|r| r.depth() <= DEEP);
        ensure!(deep, LIMIT);
        Ok(id)
    }
    /// Make a container another kind that holds the same chains.
    pub fn retype_rig(&mut self, path: Way, kind: Kind) -> Result<()> {
        let l = self.lane.within_mut(path.path()).context(LAYER)?;
        let r = l.rig.as_mut().context("There is no container here")?;
        let old = r.kind;
        if old == kind {
            return Ok(());
        }
        ensure!(
            old.beside() == kind.beside() && old != Kind::Pads && kind != Kind::Pads,
            "This container plays beside the instrument of its track. Unwrap it first"
        );
        let mut new = Rig::new(kind);
        let names = |r: &Rig| r.specs().iter().map(|s| s.name).collect::<Vec<_>>();
        let (from, to) = (names(r), names(&new));
        // Settings that both have keep their values.
        for (k, name) in to.iter().enumerate() {
            if let Some(i) = from.iter().position(|n| n == name) {
                new.params[k] = r.params[i];
            }
        }
        while r.cells.len() < *kind.room().start() {
            r.add(Lane::cell(String::new()));
        }
        ensure!(
            r.cells.len() <= *kind.room().end(),
            "It holds more chains than that. Remove some first"
        );
        (r.kind, r.params) = (kind, new.params);
        let map: Vec<Option<u8>> = from
            .iter()
            .map(|n| to.iter().position(|x| x == n).map(|k| k as u8))
            .collect();
        self.rename(path, &|p| match p {
            Param::Rig(k) => map.get(*k as usize).copied().flatten().map(Param::Rig),
            p => Some(p.clone()),
        })?;
        Ok(())
    }
}
