// SPDX-License-Identifier: GPL-3.0-or-later
//! Containers in presets: whole ones, with everything in every chain, and
//! devices on their way into a chain or out of one.
//!
//! In a file an instrument container is a node like any other. Each of its
//! chains is a rack of its own, which `inside` holds in the order of the
//! chains, so names of settings, samples and states of plug-ins are kept there
//! as they are on a track. What a chain has besides its devices, its strip and
//! the modulators in it, is in `chains`. All addresses stay what they are.
use super::{
    named, ports,
    rack::{node, tree, Done, Freight, Node, Put, Rack, Voice, Which},
    wire,
};
use crate::{
    audio::{
        automation::{self, Curve, Owner, Param, Point},
        io::Jack,
        modular,
        modulation::Home,
        plugins::Plugin,
        sound::{self, Module},
    },
    session::{
        heard::{self, Listens},
        bank::Bank,
        control::Goal,
        notefx::{self, nest::DEEP},
        older,
        rig::{Cell, Kind, Rig, Way, LIMIT},
        sequence::Sequence,
        Lane, Session, Track,
    },
};
use crate::lang::{say, Context};
use anyhow::Result;
use serde_json::{Map, Value};
use std::{borrow::Cow, sync::Arc};

type Tree = Map<String, Value>;

/// Where devices are: on a track or a bus, and there in which chain of its
/// instrument containers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Site {
    pub owner: Owner,
    pub way: Way,
}
impl From<Owner> for Site {
    fn from(owner: Owner) -> Self {
        let way = Way::default();
        Self { owner, way }
    }
}
impl From<(Owner, Way)> for Site {
    fn from((owner, way): (Owner, Way)) -> Self {
        Self { owner, way }
    }
}

/// A container by itself, with the samples that its chains play.
pub type Rigged = (Box<Rig>, Bank);

/// Have samples of another list play from this one, with those that it lacks.
fn merge(all: &mut Bank, own: &Bank, rig: &mut Rig) {
    let mut places = vec![];
    for m in own {
        let known = all.iter().position(|x| Arc::ptr_eq(x, m));
        places.push(known.unwrap_or(all.len()) as u16);
        if known.is_none() {
            all.push(m.clone());
        }
    }
    for c in &mut rig.cells {
        c.lane.lanes_mut(&mut |l| {
            if let Some(p) = l.sequence.as_mut().and_then(|q| q.patch.as_mut()) {
                p.renumber(|i| places.get(i as usize).copied().unwrap_or(0));
            }
        });
    }
}
/// The container of a lane, with nothing but its own samples.
pub(super) fn lift(l: &Lane, bank: &Bank) -> Result<Option<Rigged>> {
    l.rig.clone().map(|r| packed(r, bank)).transpose()
}
fn packed(mut rig: Box<Rig>, bank: &Bank) -> Result<Rigged> {
    let mut used: Vec<u16> = vec![];
    let mut each = |f: &mut dyn FnMut(&mut crate::audio::instruments::Patch)| {
        for c in &mut rig.cells {
            c.lane.lanes_mut(&mut |l| {
                let p = l.sequence.as_mut().and_then(|q| q.patch.as_mut());
                p.into_iter().for_each(|p| f(p));
            });
        }
    };
    each(&mut |p| used.extend(p.samples()));
    used.sort_unstable();
    used.dedup();
    each(&mut |p| p.renumber(|i| used.binary_search(&i).unwrap_or(0) as u16));
    let own = used.iter().map(|&i| bank.get(i as usize).cloned());
    let own: Option<Bank> = own.collect();
    Ok((rig, own.context("Missing sample")?))
}
/// The chain that stands in for a pad, as that of the first one.
pub(super) fn of_pad(all: &Rack, pad: usize) -> Result<Option<Rigged>> {
    let Some((rig, bank)) = &all.rig else {
        return Ok(None);
    };
    let there = |c: &&Cell| rig.kind == Kind::Pads && c.pad == Some(pad as u8);
    let Some(cell) = rig.cells.iter().find(there) else {
        return Ok(None);
    };
    let mut own = Rig::new(Kind::Pads);
    own.last = cell.id;
    own.cells.push(Cell {
        pad: Some(0),
        ..cell.clone()
    });
    packed(Box::new(own), bank).map(Some)
}
/// Put a container on a track, in place of the one that it may have.
pub(super) fn mount(t: &mut Track, (mut rig, own): Rigged) -> Result<()> {
    merge(&mut t.bank, &own, &mut rig);
    t.lane.rig = Some(rig);
    t.compact_bank()
}

impl Rack {
    /// What the notes of a track go to is a container.
    pub fn rigged(&self) -> Option<&Rig> {
        self.rig
            .as_ref()
            .map(|r| &*r.0)
            .filter(|r| !r.kind.beside())
    }
    /// Every lane inside the container.
    pub(super) fn lanes_mut(&mut self, f: &mut dyn FnMut(&mut Lane)) {
        let cells = self.rig.iter_mut().flat_map(|r| &mut r.0.cells);
        cells.for_each(|c| c.lane.lanes_mut(f));
    }
    /// Let its layers send to the buses as they are called here. Returns what
    /// has none.
    pub(super) fn lead_sends(&mut self, buses: &[(u16, u16)]) -> Vec<String> {
        let here = |id: u16| buses.iter().find(|x| x.0 == id).map(|x| x.1);
        let (names, mut lost) = (self.buses.clone(), vec![]);
        self.lanes_mut(&mut |l| {
            let mut seen = vec![];
            l.routing.sends.retain_mut(|s| match here(s.bus) {
                Some(new) => {
                    s.bus = new;
                    let first = !seen.contains(&new);
                    seen.push(new);
                    first
                }
                None => {
                    let name = names.iter().find(|x| x.0 == s.bus);
                    let name = name.map_or(told!("a bus"), |x| x.1.clone());
                    lost.push(told!("the send of a layer to {name}", name));
                    false
                }
            });
            lost.extend(l.modulation.repoint(here, Some));
        });
        lost.dedup();
        lost
    }
    /// Devices in the container, itself counted.
    pub fn held(&self) -> usize {
        fn count(r: &Rig) -> usize {
            let one = |l: &Lane| {
                l.sequence.as_ref().map_or(0, |q| q.fx.all().len())
                    + l.players.len()
                    + l.sound.len()
                    + usize::from(!l.modular.nodes.is_empty())
                    + usize::from(l.plugin.is_some())
                    + l.rig.as_ref().map_or(0, |r| count(r))
            };
            1 + r.cells.iter().map(|c| one(&c.lane)).sum::<usize>()
        }
        self.rig.as_ref().map_or(0, |r| count(&r.0))
    }
    /// The devices of one chain.
    fn of_cell(l: &Lane, bank: &Bank) -> Result<Self> {
        let mut l = l.clone();
        automation::settle_notes(&mut l);
        let rig = lift(&l, bank)?;
        let q = l.sequence.take().context("This layer has no instrument")?;
        let voice = match q.patch.clone() {
            _ if l.rigged().is_some() => None,
            Some(mut p) => {
                let used = p.compact();
                let own = used.iter().map(|&i| bank.get(i as usize).cloned());
                let own = own.collect::<Option<_>>().context("Missing sample")?;
                Some(Voice::Collected(p, own))
            }
            None => Some(Voice::Classic(
                Box::new(super::rack::bare(&q)),
                l.voice,
                None,
            )),
        };
        Ok(Self {
            notes: q.fx,
            players: l.players,
            voice,
            rig,
            modular: l.modular,
            sound: l.sound,
            plugin: l.plugin.map(|p| (p, !l.bypass)),
            rest: l.rest,
            modulation: l.modulation,
            ..Self::default()
        })
    }
    /// The devices of a chain back on a lane that has none.
    fn dress(self, l: &mut Lane, all: &mut Bank) -> Result<()> {
        let mut q = Sequence::new(120, 1);
        match self.voice {
            Some(Voice::Collected(mut p, own)) => {
                let first = all.len() as u16;
                all.extend(own);
                p.renumber(|i| first + i);
                q.play_with(*p);
            }
            Some(Voice::Classic(s, voice, source)) => {
                ensure!(
                    source.is_none() && s.sample.is_none() && s.pads.is_empty(),
                    super::rack::OLD_SAMPLER
                );
                q = *s;
                l.voice = voice;
            }
            None => {}
        }
        q.fx = self.notes;
        l.sequence = Some(q);
        if let Some((mut rig, own)) = self.rig {
            merge(all, &own, &mut rig);
            l.rig = Some(rig);
        }
        l.rest = self.rest;
        l.players = self.players;
        l.modular = self.modular;
        l.sound = self.sound;
        l.modulation = self.modulation;
        if let Some((p, on)) = self.plugin {
            (l.plugin, l.bypass) = (Some(p), !on);
        }
        Ok(())
    }
    /// What the devices in the container are called, those of a chain in the
    /// order that sound passes them.
    pub(super) fn names_inside(&self, add: &mut dyn FnMut(String)) {
        let Some((rig, bank)) = &self.rig else { return };
        add(rig.kind.name().into());
        for c in &rig.cells {
            if let Ok(r) = Self::of_cell(&c.lane, bank) {
                r.names().into_iter().for_each(&mut *add);
            }
        }
    }
    pub(super) fn check_rig(&self) -> Result<()> {
        let Some((rig, _)) = &self.rig else {
            return Ok(());
        };
        ensure!(rig.depth() <= DEEP, LIMIT);
        ensure!(rig.valid(), "Settings of this container are out of range");
        Ok(())
    }
}

// ------------------------------------------------------------------- the file

pub(super) fn rig_node((rig, bank): &Rigged, freight: &mut Freight) -> Result<Node> {
    let mut inside = vec![];
    let mut chains = vec![];
    for c in &rig.cells {
        let rack = Rack::of_cell(&c.lane, bank)?;
        inside.push(rack.nodes(freight)?);
        let l = c.lane.clone();
        let mut map = tree(&Cell {
            lane: Lane {
                sequence: None,
                rig: None,
                players: vec![],
                modular: Default::default(),
                sound: Default::default(),
                modulation: Default::default(),
                plugin: None,
                bypass: false,
                rest: Default::default(),
                // These come from around it.
                swing: 0,
                routing: crate::audio::routing::Channel {
                    sends: l.routing.sends.clone(),
                    ..Default::default()
                },
                ..l
            },
            ..c.clone()
        })?;
        map.extend(rack.around()?);
        chains.push(Value::Object(map));
    }
    let mut map = tree(&Rig {
        cells: vec![],
        ..(**rig).clone()
    })?;
    map.remove("cells");
    named::open(&mut map, "params", &named::rig(rig.kind));
    map.insert("chains".into(), chains.into());
    let mut out = node("container", map);
    out.inside = inside;
    Ok(out)
}
pub(super) fn rig_of(n: Node, freight: &Freight, unknown: &mut Vec<String>) -> Result<Rigged> {
    let kind: Kind = named::known(&n.kind, "container")?;
    let inside = n.inside.clone();
    let mut map = n.map();
    map.remove("id");
    let chains = match map.remove("chains") {
        Some(Value::Array(all)) => all,
        _ => vec![],
    };
    ensure!(chains.len() == inside.len(), "Damaged preset");
    named::close(&mut map, "params", &named::rig(kind), "container", unknown);
    map.insert("cells".into(), Value::Array(vec![]));
    let mut rig: Rig = wire::read(Value::Object(map), unknown)?;
    let mut bank = vec![];
    for (chain, nodes) in chains.into_iter().zip(inside) {
        let Value::Object(mut chain) = chain else {
            bail!("Damaged preset");
        };
        let mut own = Tree::new();
        for part in ["sound", "modulation", "buses", "ports"] {
            if let Some(v) = chain.remove(part) {
                own.insert(part.into(), v);
            }
        }
        let rack = Rack::build(nodes, &mut own, freight, unknown)?;
        let mut cell: Cell = wire::read(Value::Object(chain), unknown)?;
        rack.dress(&mut cell.lane, &mut bank)?;
        rig.cells.push(cell);
    }
    Ok((Box::new(rig), bank))
}

// ------------------------------------------------------------- the hardware

/// Every sound device of a rack with hardware behind it, wherever it is. The
/// path leads through the chains of containers.
pub(super) fn wired(rack: &mut Rack, f: &mut dyn FnMut(&[u16], &mut Module)) {
    fn lanes(l: &mut Lane, path: &mut Vec<u16>, f: &mut dyn FnMut(&[u16], &mut Module)) {
        ports::each(&mut l.sound.modules, &mut |m| f(path, m));
        for c in l.rig.iter_mut().flat_map(|r| &mut r.cells) {
            path.push(c.id);
            lanes(&mut c.lane, path, f);
            path.pop();
        }
    }
    ports::each(&mut rack.sound.modules, &mut |m| f(&[], m));
    for c in rack.rig.iter_mut().flat_map(|r| &mut r.0.cells) {
        lanes(&mut c.lane, &mut vec![c.id], f);
    }
}
/// Every patch of a rack that sounds, by the same paths.
pub(super) fn patched(rack: &mut Rack, f: &mut dyn FnMut(&[u16], &mut modular::Patch)) {
    fn lanes(l: &mut Lane, path: &mut Vec<u16>, f: &mut dyn FnMut(&[u16], &mut modular::Patch)) {
        f(path, &mut l.modular);
        for c in l.rig.iter_mut().flat_map(|r| &mut r.cells) {
            path.push(c.id);
            lanes(&mut c.lane, path, f);
            path.pop();
        }
    }
    f(&[], &mut rack.modular);
    for c in rack.rig.iter_mut().flat_map(|r| &mut r.0.cells) {
        lanes(&mut c.lane, &mut vec![c.id], f);
    }
}
/// No device knows where it is connected.
pub(in crate::session) fn unplug(m: &mut Module) {
    m.port = None;
    // The gear that a table was measured on is not in the preset, but its name
    // finds the table again where the user has one of that name.
    if let Some(t) = &mut m.tuning {
        t.points.clear();
    }
    m.tuning = m.tuning.take().filter(|t| !t.name.is_empty());
    let (send, back) = ports::places(m.kind);
    let volts = ports::outlets(m.kind);
    for at in [send, back].into_iter().flatten().chain(volts) {
        m.params[at] = Jack::code(None);
    }
}

// ----------------------------------------------------------------- onto a track

/// Curves that stand in for routes from around a chain while it changes. No
/// other one is that far along.
const FAR: u64 = u64::MAX / 2;

impl Session {
    /// The devices of a track, bus or chain as they are, or one of them.
    pub fn rack(&self, site: impl Into<Site>, what: Which) -> Result<Rack> {
        let Site { owner, way } = site.into();
        let all = match owner.host() {
            Owner::Slot(..) => bail!("Select a track first"),
            Owner::Track(i) | Owner::Clip(i, _) => {
                let t = self.tracks.get(i).context("Select a track first")?;
                match way.path() {
                    [] => Rack::of(t)?,
                    _ => Rack::of(&t.inside(way)?)?,
                }
            }
            Owner::Bus(id) => Rack::of_bus(self.routing.bus(id).context("Choose a bus")?),
        };
        let mut out = all.only(what)?;
        let mut sends: Vec<u16> = out.modulation.sends().collect();
        let layers = out.rig.iter().flat_map(|r| &r.0.cells);
        for l in layers.flat_map(|c| c.lane.lanes()) {
            sends.extend(l.routing.sends.iter().map(|s| s.bus));
            sends.extend(l.modulation.sends());
        }
        let known = self.routing.buses.iter();
        let known = known.filter(|b| sends.contains(&b.id));
        out.buses = known.map(|b| (b.id, b.name.clone())).collect();
        out.heard = heard::Names::of(self, &mut out);
        Ok(out)
    }
    /// Put devices on a track or bus, or into one chain of a track. On an
    /// error, some of them may be there: work on a copy, as every edit does.
    pub fn put_rack(&mut self, site: impl Into<Site>, rack: &Rack, to: Put) -> Result<Done> {
        let site = site.into();
        let owner = site.owner.host();
        let before = older::sheeted(self, owner);
        let done = self.put_from(site, rack, to)?;
        if !before {
            // Chains inside of it may come from an older release.
            older::arrived(self, owner);
        }
        Ok(done)
    }
    fn put_from(&mut self, site: Site, rack: &Rack, to: Put) -> Result<Done> {
        if !rack.away {
            return self.put_here(site, rack, to);
        }
        // What its devices listened to is looked for by name.
        let mut rack = rack.clone();
        rack.away = false;
        let mut left = std::mem::take(&mut rack.left);
        let names = std::mem::take(&mut rack.heard);
        let found = names.find(self, &mut left)?;
        rack.keys_mut(&mut |key| found.key(key));
        rack.left = left;
        let mut done = self.put_here(site, &rack, to)?;
        let ring = self.unring(site.owner).into_iter();
        let ring = ring.map(|n| told!("the source {n}, which would feed back", n));
        done.lost.extend(ring);
        Ok(done)
    }
    fn put_here(&mut self, Site { owner, way }: Site, rack: &Rack, to: Put) -> Result<Done> {
        let owner = owner.host();
        let lent = matches!(owner, Owner::Track(i) if self.lend_slots(i));
        let (Owner::Track(i), false) = (owner, way.path().is_empty()) else {
            let done = self.put_on(owner, rack, to);
            if let (Owner::Track(i), true) = (owner, lent) {
                self.return_slots(i);
            }
            return done;
        };
        let outer = self.tracks.get(i).context("Choose a track")?.clone();
        let mut inner = outer.inside(way)?;
        let mut rack = rack.clone();
        if !rack.chain.is_empty() {
            rack.left
                .push(say("the filters, drives and delays of a track").into());
            rack.chain.clear();
        }
        if let Some(Voice::Classic(s, ..)) = &rack.voice {
            ensure!(s.sample.is_none(), super::rack::OLD_SAMPLER);
        }
        ensure!(rack.count() > 0 || !rack.modulation.list.is_empty(), {
            "A chain of a container does not take this"
        });
        // Modulators of the track, and of chains around this one, follow what
        // they move as curves do.
        let path = way.path().to_vec();
        let mut around: Vec<Param> = vec![];
        for n in 0..path.len() {
            let here = Way::new(&path[n..]);
            let l = outer.lane.within(&path[..n]);
            let routes = l.into_iter().flat_map(|l| &l.modulation.list);
            let led = routes
                .flat_map(|m| &m.routes)
                .filter_map(|r| r.to.past(here));
            for p in led {
                if !around.contains(&p) {
                    around.push(p.into_owned());
                }
            }
        }
        let stand = |(n, p): (usize, &Param)| Curve {
            param: p.clone(),
            label: String::new(),
            points: vec![Point::new(FAR + n as u64, 0., Default::default())],
        };
        let stands: Vec<_> = around.iter().enumerate().map(stand).collect();
        inner.lane.curves.extend(stands);
        let id = outer.lane.routing.id;
        let all = std::mem::take(&mut self.mappings);
        let own = |g: &Goal| match g {
            Goal::Track(t, p) if *t == id && id != 0 => p.past(way).map(Cow::into_owned),
            _ => None,
        };
        // Mappings of other things keep their places and wait.
        let mut kept = vec![];
        for (n, mut m) in all.into_iter().enumerate() {
            match own(&m.to) {
                Some(p) => {
                    m.to = Goal::Track(id, p);
                    self.mappings.push(m);
                }
                None => kept.push((n, m)),
            }
        }
        self.tracks[i] = inner;
        let done = self.put_on(owner, &rack, to);
        let mut inner = std::mem::replace(&mut self.tracks[i], outer.clone());
        for m in &mut self.mappings {
            if let Goal::Track(t, p) = &mut m.to {
                if *t == id {
                    *p = p.clone().under(way);
                }
            }
        }
        for (n, m) in kept {
            let at = n.min(self.mappings.len());
            self.mappings.insert(at, m);
        }
        let done = done?;
        let mut now: Vec<Option<Param>> = vec![None; around.len()];
        inner.lane.curves.retain(|c| {
            let at = c.points.first().and_then(|p| p.at.checked_sub(FAR));
            if let Some(to) = at.and_then(|n| now.get_mut(n as usize)) {
                *to = Some(c.param.clone());
            }
            at.is_none()
        });
        let mut t = outer.outside(way, inner)?;
        for n in 0..path.len() {
            let here = Way::new(&path[n..]);
            let l = t.lane.within_mut(&path[..n]);
            let l = l.context("This layer is gone")?;
            for m in &mut l.modulation.list {
                m.routes.retain_mut(|r| {
                    let Some(p) = r.to.past(here) else {
                        return true;
                    };
                    let at = around.iter().position(|x| *x == *p);
                    match at.and_then(|n| now[n].clone()) {
                        Some(p) => {
                            r.to = p.under(here);
                            true
                        }
                        None => false,
                    }
                });
            }
            l.modulation.prune();
        }
        let fits = t.lane.rig.as_ref().is_none_or(|r| r.valid());
        ensure!(fits, "This does not fit into a chain of a container");
        self.tracks[i] = t;
        if lent {
            self.return_slots(i);
        }
        self.settle_plugins();
        self.share_waves();
        Ok(done)
    }
    /// Take the container of a track away, with all that is named in it. A new
    /// one may have settings of the same name.
    pub(super) fn unrig(&mut self, i: usize, new: Option<Kind>) -> Result<()> {
        let t = self.tracks.get_mut(i).context("Choose a track")?;
        let Some(old) = t.lane.rig.as_ref().map(|r| r.kind) else {
            return Ok(());
        };
        let to = |p: &Param| match p {
            Param::Rig(k) => {
                let new = new?;
                let at = named::alike(&named::rig(old), (*k).into(), &named::rig(new))?;
                Some(Param::Rig(at as u8))
            }
            Param::Within { .. } | Param::Edge { .. } => None,
            p => Some(p.clone()),
        };
        t.lane.rig = None;
        t.lane.readdress(&to);
        if new.is_none() {
            for m in t.lane.modulation.list.iter_mut() {
                if m.home == Home::Rig {
                    m.home = Home::Instrument;
                }
            }
        }
        t.lane.modulation.prune();
        t.compact_bank()?;
        let id = t.lane.routing.id;
        self.mappings.retain_mut(|m| match &mut m.to {
            Goal::Track(t, p) if *t == id && id != 0 => to(p).map(|new| *p = new).is_some(),
            _ => true,
        });
        Ok(())
    }
    /// A container in the place of the instrument, or beside it.
    pub(super) fn put_rig(&mut self, i: usize, rig: Rigged) -> Result<()> {
        let kind = rig.0.kind;
        if kind == Kind::Pads {
            let q = self.tracks[i].lane.sequence.as_ref();
            let kit = q.and_then(|q| q.patch.as_ref());
            ensure!(
                kit.is_some_and(|p| p.kind == crate::audio::instruments::Kind::Drums),
                "Choose a drum machine for these chains of pads"
            );
        }
        if !kind.beside() {
            // The track plays nothing by itself any more.
            let t = &mut self.tracks[i];
            let q = t.lane.sequence.as_mut();
            let q = q.context("This belongs on a track with notes")?;
            ensure!(q.sample.is_none(), super::rack::OLD_SAMPLER);
            let plain = Sequence {
                bpm: q.bpm,
                bars: q.bars,
                notes: std::mem::take(&mut q.notes),
                phrases: std::mem::take(&mut q.phrases),
                fx: std::mem::take(&mut q.fx),
                seed: q.seed,
                straight: q.straight,
                program: q.program,
                ..Sequence::new(q.bpm, q.bars)
            };
            *q = plain;
            t.lane.voice = Default::default();
            let hosted = t.lane.plugin.as_ref().is_some_and(Plugin::instrument);
            let gone = |p: &Param| p.played() || hosted && matches!(p, Param::Plugin { .. });
            t.lane.readdress(&|p| (!gone(p)).then(|| p.clone()));
            t.lane.modulation.prune();
            for m in &mut t.lane.modulation.list {
                if m.home == Home::Instrument || hosted && m.home == Home::Plugin {
                    m.home = Home::Rig;
                }
            }
            // The container says by itself whether it is deactivated.
            t.lane.rest.instrument = false;
            if hosted {
                (t.lane.plugin, t.lane.bypass) = (None, false);
                t.lane.rest.plugin = false;
            }
        }
        mount(&mut self.tracks[i], rig)
    }
    /// The chain that stands in for a pad, or none.
    pub(super) fn put_chain(&mut self, i: usize, pad: usize, new: Option<Rigged>) -> Result<()> {
        let t = &mut self.tracks[i];
        let there = t.lane.rig.as_ref().filter(|r| r.kind == Kind::Pads);
        let old = there.and_then(|r| r.cells.iter().find(|c| c.pad == Some(pad as u8)));
        if let Some(id) = old.map(|c| c.id) {
            t.remove_cell(Way::new(&[id]))?;
        }
        let empty = t.lane.rig.as_ref();
        if empty.is_some_and(|r| r.kind == Kind::Pads && r.cells.is_empty()) && new.is_none() {
            return self.unrig(i, None);
        }
        let Some((mut rig, own)) = new else {
            return Ok(());
        };
        let cell = rig.cells.pop().context("This pad has no chain")?;
        if t.lane.rig.is_none() {
            t.lane.rig = Some(Box::new(Rig::new(Kind::Pads)));
        }
        let here = t.lane.rig.as_mut().context("This pad has no chain")?;
        ensure!(
            here.kind == Kind::Pads,
            "This track has a container already, so its pads take no chains"
        );
        ensure!(
            here.cells.len() < *Kind::Pads.room().end(),
            Kind::Pads.full()
        );
        rig.cells.push(cell);
        merge(&mut t.bank, &own, &mut rig);
        let cell = rig.cells.pop().context("This pad has no chain")?;
        let id = here.add(cell.lane);
        let new = here.cell_mut(id).context("This pad has no chain")?;
        (new.on, new.off) = (cell.on, cell.off);
        (new.bounds, new.pad) = (cell.bounds, Some(pad as u8));
        t.compact_bank()
    }
}

// ----------------------------------------------- into chains of other devices

/// An address that neither this sound nor these devices use.
fn fresh(p: &sound::Patch, also: &[Module]) -> u16 {
    let first = p.retired.saturating_add(1);
    (first..=u16::MAX)
        .chain(0..first)
        .find(|id| p.index_of(*id).is_none() && !also.iter().any(|m| m.id == *id || m.holds(*id)))
        .unwrap_or_default()
}
/// Devices as they go into this list: together in one new layer where there are
/// layers, and a layer as a plain chain everywhere else.
pub(super) fn layered(
    p: &sound::Patch,
    mut new: Vec<Module>,
    layers: bool,
    plain: &mut Vec<u16>,
) -> Vec<Module> {
    use sound::Kind as K;
    if layers && new.iter().any(|m| m.kind != K::Layer) {
        let id = fresh(p, &new);
        return vec![Module {
            id,
            ..Module::layer(new)
        }];
    }
    for m in new.iter_mut().filter(|m| !layers && m.kind == K::Layer) {
        let usual = Module::new(K::Chain);
        (m.kind, m.params) = (usual.kind, usual.params);
        plain.push(m.id);
    }
    new
}
/// The same for note effects. The layer gets its identity later.
pub(super) fn layered_notes(mut new: Vec<notefx::Device>, layers: bool) -> Vec<notefx::Device> {
    use notefx::Kind as K;
    if layers && new.iter().any(|d| d.kind != K::Layer) {
        return vec![notefx::Device::layer(new)];
    }
    for d in new.iter_mut().filter(|d| !layers && d.kind == K::Layer) {
        *d = notefx::Device {
            chains: std::mem::take(&mut d.chains),
            name: std::mem::take(&mut d.name),
            id: d.id,
            on: d.on,
            off: d.off,
            ..notefx::Device::new(K::Group)
        };
    }
    new
}
impl Rack {
    /// Leave out what a chain inside of a device cannot take.
    pub(super) fn squeeze(&mut self, home: Which, done: &mut Done) -> Result<()> {
        if self.count() == 0 {
            return Ok(());
        }
        let all = std::mem::take(self);
        *self = match home {
            Which::Module(_) => {
                let plugin = all.plugin.clone().filter(|p| !p.0.instrument());
                ensure!(
                    !all.sound.is_empty() || plugin.is_some(),
                    "Only sound devices go into this chain"
                );
                Self {
                    sound: all.sound.clone(),
                    plugin,
                    ..Self::default()
                }
            }
            Which::Notes(_) => {
                ensure!(
                    !all.notes.is_empty(),
                    "Only note effects go into this container"
                );
                Self {
                    notes: all.notes.clone(),
                    ..Self::default()
                }
            }
            _ => bail!("This device holds no others"),
        };
        if self.count() < all.count() {
            done.lost.push(say("devices that do not go in here").into());
        }
        self.modulation = all.modulation;
        (self.buses, self.left, self.ports) = (all.buses, all.left, all.ports);
        Ok(())
    }
}
/// Settings of containers and the addresses in them.
pub(super) fn of_rig(p: &Param) -> bool {
    matches!(p, Param::Rig(_) | Param::Edge { .. } | Param::Within { .. })
}
