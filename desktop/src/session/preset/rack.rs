// SPDX-License-Identifier: GPL-3.0-or-later
//! Devices on their way into a preset and out of it. A rack holds any of what
//! a track or bus does to notes and sound, from one device to all of them, with
//! the modulators that belong to it.
//!
//! In a file every device is a [`Node`]: a tree, as devices that hold others
//! have them as chains of nodes in `inside`. Splits do so today.
use super::{
    named,
    ports::{self, Ports},
    rig::{self, Rigged},
    wire, Media,
};
use crate::{
    audio::{
        automation::{self, Owner, Param},
        instruments::{self, pad_place, PADS, PAD_SIZE},
        modular,
        modulation::{Home, Modulators},
        plugins::{Plugin, Store},
        sound, wavetable,
    },
    session::{
        self,
        bank::Bank,
        control::Goal,
        heard,
        hosted::{self, Player},
        notefx,
        older::settle,
        rest::Rest,
        rig::Kind,
        sequence::{Instrument, Sequence},
        Device, Lane, Session, Track,
    },
};
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::sync::Arc;

type Tree = Map<String, Value>;

/// One device in a file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Node {
    /// What sort of device it is, see [`FAMILIES`].
    pub family: String,
    /// The lasting name of its kind.
    pub kind: String,
    /// What routes and curves of the same preset call it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<u16>,
    #[serde(default = "yes")]
    pub on: bool,
    /// Its settings by name.
    #[serde(default)]
    pub settings: Tree,
    /// Everything else that it has.
    #[serde(default, skip_serializing_if = "Tree::is_empty")]
    pub parts: Tree,
    /// The devices in it, one list for each of its chains.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inside: Vec<Vec<Node>>,
}
fn yes() -> bool {
    true
}

/// What plays the notes of a track.
#[derive(Clone)]
pub enum Voice {
    /// One of the collection, with its samples.
    Collected(Box<instruments::Patch>, Bank),
    /// One of the three that came before. The sequence holds its settings and
    /// no notes, and the audio is what its sampler plays.
    Classic(Box<Sequence>, session::Voice, Option<Arc<Media>>),
}
/// Devices, in the order sound passes them.
#[derive(Clone, Default)]
pub struct Rack {
    pub notes: notefx::Chain,
    pub players: Vec<Player>,
    pub voice: Option<Voice>,
    /// One sound of the drum machine: a kit with nothing but its first pad.
    pub pad: Option<(Box<instruments::Patch>, Bank)>,
    /// A container in place of the instrument or beside it, or, with a pad, the
    /// chain that stands in for that.
    pub rig: Option<Rigged>,
    pub chain: Vec<Device>,
    pub modular: modular::Patch,
    pub sound: sound::Patch,
    /// The plug-in behind it all, or in place of the instrument, and whether it
    /// is on.
    pub plugin: Option<(Plugin, bool)>,
    /// Which of the instrument, the plug-in and the patch are deactivated.
    /// Other devices say so themselves.
    pub rest: Rest,
    pub modulation: Modulators,
    /// The buses whose sends these modulators move, as they call them.
    pub buses: Vec<(u16, String)>,
    /// Routes that lead to something else, by name.
    pub left: Vec<String>,
    /// Ports by the names that the user gave them.
    pub ports: Ports,
    /// What its devices listen to, by name.
    pub heard: heard::Names,
    /// It comes from a file, and its sources have to be looked for.
    pub away: bool,
}

/// Which device of a track or bus is meant.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Which {
    All,
    /// By position, where those in others come behind the one that holds them.
    Notes(usize),
    Player(usize),
    /// What plays the notes: an instrument, with the chains of its pads, or a
    /// container in its place.
    Voice,
    /// The instrument container alone.
    Rig,
    /// A pad of the drum machine.
    Pad(usize),
    Insert(usize),
    Patch,
    /// By identity, with everything in it.
    Module(u16),
    Plugin,
    /// By identity.
    Modulator(u16),
}

/// Samplers of old play the audio of their track.
pub(super) const OLD_SAMPLER: &str =
    "This sampler plays the audio of its track. Turn it into a sampler instrument first";
/// The settings of an instrument without its notes.
pub(super) fn bare(seq: &Sequence) -> Sequence {
    let mut s = Sequence::new(120, 1);
    s.instrument = seq.instrument;
    (s.attack, s.release, s.inside) = (seq.attack, seq.release, seq.inside);
    (s.osc_mix, s.osc_interval, s.fm) = (seq.osc_mix, seq.osc_interval, seq.fm);
    (s.sample, s.pads) = (seq.sample, seq.pads.clone());
    s.remotes = seq.remotes.clone();
    s
}
fn module_ids(m: &sound::Module, out: &mut Vec<u16>) {
    out.push(m.id);
    let inside = m.chains.iter().flatten();
    inside.for_each(|m| module_ids(m, out));
}
/// Only this pad of a kit, as the first one.
pub fn lone_pad(kit: &instruments::Patch, bank: &Bank, pad: usize) -> (instruments::Patch, Bank) {
    let mut out = instruments::Patch::new(instruments::Kind::Drums);
    for k in 0..PAD_SIZE {
        out.put(pad_place(0, k), kit.at(pad_place(pad, k)));
    }
    out.pads = vec![kit.pad(pad)];
    let used = out.compact();
    let own = used.iter().filter_map(|&i| bank.get(i as usize).cloned());
    let own: Bank = own.collect();
    if own.len() != used.len() {
        out.pads[0].play(&[], false);
    }
    (out, own)
}
/// Put such a pad on a kit. What nothing plays any more stays in the bank
/// until the track is written.
pub fn put_pad(
    kit: &mut instruments::Patch,
    bank: &mut Bank,
    pad: usize,
    (one, own): (&instruments::Patch, &Bank),
) {
    for k in 0..PAD_SIZE {
        kit.put(pad_place(pad, k), one.at(pad_place(0, k)));
    }
    let mut new = one.pad(0);
    let kept = new.takes().filter_map(|i| own.get(i as usize));
    let first = bank.len() as u16;
    bank.extend(kept.cloned());
    let all: Vec<u16> = (first..bank.len() as u16).collect();
    new.play(&all, new.random);
    *kit.pad_mut(pad) = new;
}

impl Rack {
    pub fn is_empty(&self) -> bool {
        self.count() == 0 && self.modulation.list.is_empty()
    }
    /// Devices, where a patch counts as one.
    pub fn count(&self) -> usize {
        self.notes.all().len()
            + self.held()
            + self.players.len()
            + usize::from(self.voice.is_some())
            + usize::from(self.pad.is_some())
            + self.chain.len()
            + usize::from(!self.modular.nodes.is_empty())
            + self.sound.len()
            + usize::from(self.plugin.is_some())
    }
    /// Whether it can only be on a track with notes.
    pub fn wants_notes(&self) -> bool {
        let own = self.plugin.as_ref();
        self.voice.is_some()
            || self.pad.is_some()
            || self
                .rig
                .as_ref()
                .is_some_and(|r| r.0.kind != Kind::Replacer)
            || !self.notes.is_empty()
            || !self.players.is_empty()
            || own.is_some_and(|p| p.0.instrument())
    }
    /// Everything on a track.
    pub fn of(t: &Track) -> Result<Self> {
        let mut l = t.lane.clone();
        if !l.modulation.list.is_empty() {
            // Modulators name devices by what they are called for good.
            automation::settle_notes(&mut l);
            let ids = automation::device_ids(&l);
            l.chain.iter_mut().zip(ids).for_each(|(d, id)| d.id = id);
        }
        let seq = t.sequence().ok();
        let rig = rig::lift(&l, &t.bank)?;
        let voice = match seq {
            None => None,
            Some(_) if l.rigged().is_some() => None,
            Some(s) => Some(match s.patch.clone() {
                Some(mut p) => {
                    let used = p.compact();
                    let bank = used.iter().map(|&i| t.bank.get(i as usize).cloned());
                    let bank = bank.collect::<Option<_>>().context("Missing sample")?;
                    Voice::Collected(p, bank)
                }
                None => {
                    let source = match s.sample {
                        Some(x) => {
                            let data = t.media.samples(s.frames(), x.len)?;
                            Some(session::bank::keep(&data)?)
                        }
                        None => None,
                    };
                    Voice::Classic(Box::new(bare(&s)), l.voice, source)
                }
            }),
        };
        // Its notes may have been printed. The effects are kept all the same.
        let notes = l.sequence.take().map(|s| s.fx).unwrap_or_default();
        Ok(Self {
            notes,
            players: l.players,
            voice,
            pad: None,
            rig,
            chain: l.chain,
            modular: l.modular,
            sound: l.sound,
            plugin: l.plugin.map(|p| (p, !l.bypass)),
            rest: Rest {
                track: false,
                ..l.rest
            },
            modulation: l.modulation,
            buses: vec![],
            left: vec![],
            ports: Ports::default(),
            heard: Default::default(),
            away: false,
        })
    }
    /// The effects of a bus.
    pub fn of_bus(b: &crate::audio::routing::Bus) -> Self {
        Self {
            sound: b.effects.clone(),
            modulation: b.modulation.clone(),
            ..Self::default()
        }
    }
    /// Only this part, with what modulates it.
    pub fn only(mut self, what: Which) -> Result<Self> {
        let all = std::mem::take(&mut self);
        let mut out = Self::default();
        let gone = "This device is gone";
        // What modulators can be at home on or lead to.
        let mut homes: Vec<Home> = vec![];
        let mut modules = vec![];
        match what {
            Which::All => {
                out = all.clone();
                homes.extend(all.notes.all().iter().map(|d| Home::Notes(d.id)));
                homes.extend((0..all.players.len()).map(|i| Home::Player(i as u8)));
                homes.extend(all.chain.iter().map(|d| Home::Insert(d.id)));
                homes.extend([
                    Home::Instrument,
                    Home::Patch,
                    Home::Plugin,
                    Home::Rig,
                    Home::Track,
                ]);
                let list = all.sound.modules.iter();
                list.for_each(|m| module_ids(m, &mut modules));
            }
            Which::Notes(i) => {
                let d = all.notes.get(i).context(gone)?;
                out.notes.0.push(d.clone());
                homes.extend(out.notes.all().iter().map(|d| Home::Notes(d.id)));
            }
            Which::Player(i) => {
                homes.push(Home::Player(i as u8));
                out.players.push(all.players.get(i).context(gone)?.clone());
            }
            Which::Voice if all.rigged().is_none() => {
                homes.push(Home::Instrument);
                out.voice = Some(all.voice.clone().context("Select a track with notes")?);
                out.rest.instrument = all.rest.instrument;
                let pads = |r: &&Rigged| r.0.kind == Kind::Pads;
                out.rig = all.rig.as_ref().filter(pads).cloned();
                homes.extend(out.rig.as_ref().map(|_| Home::Rig));
            }
            Which::Voice | Which::Rig => {
                homes.push(Home::Rig);
                out.rig = Some(all.rig.clone().context("There is no container here")?);
            }
            Which::Pad(i) => {
                let Some(Voice::Collected(p, bank)) = &all.voice else {
                    bail!("Select a pad of a drum machine");
                };
                ensure!(
                    p.kind == instruments::Kind::Drums && i < PADS,
                    "Select a pad of a drum machine"
                );
                ensure!(p.pad_name(i).is_some(), "This pad is empty");
                let (one, bank) = lone_pad(p, bank, i);
                out.pad = Some((Box::new(one), bank));
                out.rig = rig::of_pad(&all, i)?;
            }
            Which::Insert(i) => {
                let d = all.chain.get(i).context(gone)?;
                homes.push(Home::Insert(d.id));
                out.chain.push(d.clone());
            }
            Which::Patch => {
                homes.push(Home::Patch);
                ensure!(!all.modular.nodes.is_empty(), "This track has no patch");
                out.modular = all.modular.clone();
                out.rest.patch = all.rest.patch;
            }
            Which::Module(id) => {
                let at = all.sound.index_of(id).context(gone)?;
                let m = all.sound.module(at).context(gone)?.clone();
                module_ids(&m, &mut modules);
                out.sound = all.sound.clone();
                out.sound.modules = vec![m];
                out.sound.enabled = true;
                out.sound.retired = 0;
                out.sound.prune();
                let pages = &mut out.sound.remotes.0;
                pages.retain(|p| modules.contains(&p.module));
            }
            Which::Plugin => {
                homes.push(Home::Plugin);
                out.plugin = Some(all.plugin.clone().context(gone)?);
                out.rest.plugin = all.rest.plugin;
            }
            Which::Modulator(id) => {
                ensure!(all.modulation.get(id).is_some(), "This modulator is gone");
                let mut keep = vec![id];
                let mut at = 0;
                while let Some(m) = keep.get(at).and_then(|id| all.modulation.get(*id)) {
                    // Those that it takes in come along.
                    for i in m.inputs.iter().chain(&m.more).flatten() {
                        if !keep.contains(&i.modulator) {
                            keep.push(i.modulator);
                        }
                    }
                    at += 1;
                }
                // Routes stay as they are. They find their way where the
                // modulator is loaded.
                out.modulation.last = all.modulation.last;
                let list = all.modulation.list.iter();
                out.modulation.list = list.filter(|m| keep.contains(&m.id)).cloned().collect();
                for m in &mut out.modulation.list {
                    m.routes.retain(|r| match r.to {
                        Param::Modulator { modulator, .. } | Param::Route { modulator, .. } => {
                            keep.contains(&modulator)
                        }
                        _ => true,
                    });
                }
                // The one that was asked for is the first.
                let at = out.modulation.index(id).unwrap_or(0);
                out.modulation.list[..=at].rotate_right(1);
                return Ok(out);
            }
        }
        homes.extend(modules.iter().map(|id| Home::Module(*id)));
        let has = |h: Home| homes.contains(&h);
        let whole = what == Which::All;
        let target = |p: &Param| match *p {
            Param::Module { module, .. } | Param::Hosted { module, .. } => {
                has(Home::Module(module))
            }
            Param::Macro(_) => !modules.is_empty(),
            Param::Insert { device, .. } => has(Home::Insert(device)),
            Param::Node { .. } => has(Home::Patch),
            Param::Notes { effect, .. } | Param::NoteNode { effect, .. } => {
                has(Home::Notes(effect))
            }
            Param::Instrument(_) | Param::Patch { .. } | Param::Zone { .. } | Param::Voice(_) => {
                has(Home::Instrument)
            }
            Param::Plugin { .. } => has(Home::Plugin),
            Param::Player { at, .. } => has(Home::Player(at)),
            Param::Rig(_) | Param::Edge { .. } | Param::Within { .. } => has(Home::Rig),
            // Those between modulators are looked after where they are copied.
            Param::Modulator { .. } | Param::Route { .. } => false,
            _ => whole,
        };
        (out.modulation, out.left) = all.modulation.alongside(has, target);
        if let Which::Player(_) = what {
            // It is the first one where it is now.
            for m in &mut out.modulation.list {
                m.home = Home::Player(0);
                for r in &mut m.routes {
                    if let Param::Player { at, .. } = &mut r.to {
                        *at = 0;
                    }
                }
            }
        }
        Ok(out)
    }
    /// Every plug-in in it.
    pub fn plugins_mut(&mut self, f: &mut dyn FnMut(&mut Plugin)) {
        self.players.iter_mut().for_each(|p| f(&mut p.plugin));
        hosted::modules_mut(&mut self.sound, f);
        if let Some((p, _)) = &mut self.plugin {
            f(p);
        }
        self.lanes_mut(&mut |l| {
            l.players.iter_mut().for_each(|p| f(&mut p.plugin));
            hosted::modules_mut(&mut l.sound, f);
            l.plugin.iter_mut().for_each(&mut *f);
        });
    }
    /// Every wavetable of its own in it.
    pub fn waves_mut(&mut self, f: &mut dyn FnMut(&mut wavetable::Own)) {
        let notes = &mut self.notes;
        notes.each_mut(&mut |d| wavetable::effect_waves(d, f));
        let voice = match &mut self.voice {
            Some(Voice::Collected(p, _)) => Some(p),
            _ => None,
        };
        let pad = self.pad.as_mut().map(|p| &mut p.0);
        let own = voice.into_iter().chain(pad);
        own.flat_map(|p| p.waves.iter_mut().flatten())
            .for_each(&mut *f);
        wavetable::node_waves(&mut self.modular, f);
        wavetable::movers(&mut self.modulation, f);
        self.lanes_mut(&mut |l| wavetable::own_waves(l, f));
    }
    pub fn plugins(&self) -> Vec<Plugin> {
        let mut out = vec![];
        self.clone().plugins_mut(&mut |p| out.push(p.outline()));
        out
    }
    /// Forget everything that only means something in its project or on this
    /// computer.
    pub fn uproot(&mut self) {
        self.plugins_mut(&mut |p| {
            let file = p.path().file_name().map(std::path::PathBuf::from);
            p.uproot(file.unwrap_or_default());
        });
        // Whatever they listen to has a name, or stays behind.
        let heard = std::mem::take(&mut self.heard);
        heard.uproot(self);
        self.heard = heard;
        rig::wired(self, &mut |_, m| rig::unplug(m));
        rig::patched(self, &mut |_, p| ports::loosen(p));
        let still = |all: &mut Modulators| {
            for m in &mut all.list {
                m.port.clear();
                if m.kind == crate::audio::modulation::Kind::VoltIn {
                    // Which input it is says nothing on another computer.
                    m.params[crate::audio::modulation::volts::INPUT] = 0.;
                }
            }
        };
        still(&mut self.modulation);
        self.lanes_mut(&mut |l| still(&mut l.modulation));
    }
    /// What its devices are called, each once.
    pub fn names(&self) -> Vec<String> {
        let mut out: Vec<String> = vec![];
        let mut add = |name: String| {
            if !out.contains(&name) {
                out.push(name);
            }
        };
        let notes = self.notes.all().into_iter();
        let own = notes.filter(|d| d.kind != notefx::Kind::Layer);
        own.for_each(|d| add(d.kind.name().into()));
        self.players.iter().for_each(|p| add(p.plugin.name()));
        match &self.voice {
            Some(Voice::Collected(p, _)) => add(p.kind.name().into()),
            Some(Voice::Classic(s, ..)) => add(classic_name(s.instrument).into()),
            None => {}
        }
        if let Some((p, _)) = &self.pad {
            add(match p.pad_model(0) {
                0 => "Drum machine".into(),
                model => instruments::percussion::NAMES[model].into(),
            });
        }
        self.names_inside(&mut add);
        self.chain.iter().for_each(|d| add(format!("{:?}", d.fx)));
        if !self.modular.nodes.is_empty() {
            add("Patch".into());
        }
        (0..self.sound.len())
            .filter_map(|i| self.sound.module(i))
            .filter(|m| m.kind != sound::Kind::Layer)
            // Not what the user calls it.
            .for_each(|m| match &m.hosted {
                Some(p) => add(p.name()),
                None => add(m.kind.name().into()),
            });
        if let Some((p, _)) = &self.plugin {
            add(p.name());
        }
        if self.count() == 0 {
            let list = self.modulation.list.iter();
            list.for_each(|m| add(m.kind.name().into()));
        }
        out
    }
}
pub fn classic_name(i: Instrument) -> &'static str {
    match i {
        Instrument::Synth => "Synth",
        Instrument::Drums => "Drums",
        Instrument::Sampler => "Sampler",
        Instrument::Patch => "Instrument",
    }
}

// ----------------------------------------------------------------- to a file

/// Samples and long states of plug-ins that go behind the text.
#[derive(Default)]
pub struct Freight {
    pub media: Vec<Arc<Media>>,
    pub states: Store,
}
impl Freight {
    /// The number a sample has in the file.
    pub fn add(&mut self, m: &Arc<Media>) -> usize {
        let known = self.media.iter().position(|x| Arc::ptr_eq(x, m));
        known.unwrap_or_else(|| {
            self.media.push(m.clone());
            self.media.len() - 1
        })
    }
    fn bank(&mut self, bank: &Bank) -> Value {
        bank.iter().map(|m| self.add(m)).collect::<Vec<_>>().into()
    }
    pub fn find(&self, at: &Value) -> Result<Arc<Media>> {
        let at = at.as_u64().and_then(|i| self.media.get(i as usize));
        Ok(at.context("A sample of this preset is missing")?.clone())
    }
    fn find_all(&self, list: Option<Value>) -> Result<Bank> {
        let list = list.as_ref().and_then(Value::as_array);
        list.into_iter().flatten().map(|x| self.find(x)).collect()
    }
}
pub(super) fn tree(x: &impl Serialize) -> Result<Tree> {
    match serde_json::to_value(x)? {
        Value::Object(map) => Ok(map),
        _ => bail!("This device cannot be described"),
    }
}
fn text(map: &mut Tree, key: &str) -> String {
    match map.remove(key) {
        Some(Value::String(s)) => s,
        _ => String::new(),
    }
}
/// A node from what a project would write of a device, whose settings have
/// their names already.
pub(super) fn node(family: &str, mut map: Tree) -> Node {
    Node {
        family: family.into(),
        kind: text(&mut map, "kind"),
        id: map
            .remove("id")
            .and_then(|x| x.as_u64())
            .map(|x| x as u16)
            .filter(|x| *x != 0 || family == "device"),
        on: map.remove("on").is_none_or(|x| x == Value::Bool(true)),
        settings: match map.remove("settings") {
            Some(Value::Object(s)) => s,
            _ => Tree::new(),
        },
        parts: map,
        inside: vec![],
    }
}
impl Node {
    /// The same again as a project has it.
    pub(super) fn map(self) -> Tree {
        let mut map = self.parts;
        map.insert("kind".into(), self.kind.into());
        map.insert("on".into(), self.on.into());
        map.insert("id".into(), self.id.unwrap_or(0).into());
        map.insert("settings".into(), Value::Object(self.settings));
        map
    }
}
/// Say that a device is deactivated, which is left out while it is not.
fn rested(map: &mut Tree, off: bool) {
    if off {
        map.insert("off".into(), true.into());
    }
}
fn hosted_tree(p: &Plugin, freight: &mut Freight) -> Result<Value> {
    let mut p = p.clone();
    freight.states.put(p.state_mut());
    Ok(serde_json::to_value(p)?)
}
fn module_node(m: &sound::Module, freight: &mut Freight) -> Result<Node> {
    let mut one = m.clone();
    one.chains.clear();
    one.hosted = None;
    let mut map = tree(&one)?;
    named::open(&mut map, "params", &named::sound(m.kind));
    if let Some(p) = &m.hosted {
        map.insert("hosted".into(), hosted_tree(p, freight)?);
    }
    let mut out = node("device", map);
    for chain in &m.chains {
        let inside = chain.iter().map(|m| module_node(m, freight));
        out.inside.push(inside.collect::<Result<_>>()?);
    }
    Ok(out)
}
fn module(n: Node, freight: &Freight, unknown: &mut Vec<String>) -> Result<sound::Module> {
    let kind: sound::Kind = named::known(&n.kind, "device")?;
    let inside = n.inside.clone();
    let mut n = n;
    // A preset from before there was a choice sounds as it did.
    let used = inside.first().is_some_and(|c| !c.is_empty());
    if let Some((name, v)) = sound::rounds::unsaid_name(kind, used) {
        n.settings.entry(name).or_insert_with(|| v.into());
    }
    let mut map = n.map();
    named::close(&mut map, "params", &named::sound(kind), "device", unknown);
    let mut m: sound::Module = wire::read(Value::Object(map), unknown)?;
    if let Some(p) = &mut m.hosted {
        freight.states.take(p.state_mut());
    }
    m.chains = inside
        .into_iter()
        .map(|c| c.into_iter().map(|n| module(n, freight, unknown)).collect())
        .collect::<Result<_>>()?;
    let usual = sound::Module::new(kind).chains;
    if m.chains.len() < usual.len() {
        m.chains.resize(usual.len(), vec![]);
    }
    Ok(m)
}
fn notes_node(d: &notefx::Device) -> Result<Node> {
    let mut map = tree(&notefx::Device {
        chains: vec![],
        ..d.clone()
    })?;
    named::open(&mut map, "values", &named::notes(d.kind));
    if let Some(Value::Object(p)) = map.get_mut("patch") {
        named::open_nodes(p);
    }
    let mut out = node("notes", map);
    for chain in &d.chains {
        let inside = chain.0.iter().map(notes_node);
        out.inside.push(inside.collect::<Result<_>>()?);
    }
    Ok(out)
}
fn notes_of(n: Node, unknown: &mut Vec<String>) -> Result<notefx::Device> {
    let kind: notefx::Kind = named::known(&n.kind, "note effect")?;
    let inside = n.inside.clone();
    let mut map = n.map();
    named::close(&mut map, "values", &named::notes(kind), "notes", unknown);
    if let Some(Value::Object(p)) = map.get_mut("patch") {
        named::close_nodes(p, unknown)?;
    }
    let mut out: notefx::Device = wire::read(Value::Object(map), unknown)?;
    // A preset names every setting. A project leaves out later ones at rest.
    out.trim();
    for chain in inside {
        let all = chain.into_iter().map(|n| notes_of(n, unknown));
        out.chains.push(notefx::Chain(all.collect::<Result<_>>()?));
    }
    if kind.holds() && out.chains.is_empty() {
        out.chains.push(notefx::Chain::default());
    }
    Ok(out)
}
fn patch_tree(p: &modular::Patch) -> Result<Tree> {
    let mut map = tree(p)?;
    named::open_nodes(&mut map);
    Ok(map)
}
fn instrument_node(p: &instruments::Patch, bank: &Bank, freight: &mut Freight) -> Result<Node> {
    let mut map = tree(p)?;
    let values = map.remove("values").and_then(|v| match v {
        Value::Object(v) => Some(v),
        _ => None,
    });
    let round = |(id, v): (String, Value)| {
        let v = v.as_f64().map_or(v, |x| named::number(x as f32));
        (id, v)
    };
    let values: Tree = values.into_iter().flatten().map(round).collect();
    map.insert("settings".into(), Value::Object(values));
    if !bank.is_empty() {
        map.insert("samples".into(), freight.bank(bank));
    }
    Ok(node("instrument", map))
}
fn instrument(
    n: Node,
    prefix: &str,
    freight: &Freight,
    unknown: &mut Vec<String>,
) -> Result<(instruments::Patch, Bank)> {
    let mut map = n.map();
    map.remove("on");
    map.remove("id");
    let bank = freight.find_all(map.remove("samples"))?;
    named::close_instrument(&mut map, prefix, unknown)?;
    let p: instruments::Patch = wire::read(Value::Object(map), unknown)?;
    let frames: Vec<u64> = bank.iter().map(|m| m.frames).collect();
    ensure!(p.fits(&frames), "A sample of this preset is missing");
    Ok((p, bank))
}
const FIRST_PAD: &str = "pad01.";

impl Rack {
    /// The devices as they go into a file.
    pub fn nodes(&self, freight: &mut Freight) -> Result<Vec<Node>> {
        let mut out = vec![];
        for d in &self.notes.0 {
            out.push(notes_node(d)?);
        }
        for p in &self.players {
            let mut map = Tree::new();
            map.insert("kind".into(), p.plugin.name().into());
            map.insert("on".into(), p.on.into());
            map.insert("hosted".into(), hosted_tree(&p.plugin, freight)?);
            rested(&mut map, p.off);
            out.push(node("player", map));
        }
        match &self.voice {
            Some(Voice::Collected(p, bank)) => {
                let mut n = instrument_node(p, bank, freight)?;
                rested(&mut n.parts, self.rest.instrument);
                out.push(n);
            }
            Some(Voice::Classic(s, voice, source)) => {
                let mut map = tree(s)?;
                for of_notes in ["bpm", "bars", "notes", "instrument"] {
                    map.remove(of_notes);
                }
                let set = ["osc_mix", "osc_interval", "fm", "attack", "release"];
                let settings: Tree = set
                    .iter()
                    .filter_map(|k| Some((k.to_string(), map.remove(*k)?)))
                    .collect();
                map.insert("settings".into(), Value::Object(settings));
                map.insert("kind".into(), serde_json::to_value(s.instrument)?);
                map.insert("voice".into(), serde_json::to_value(voice)?);
                if let Some(m) = source {
                    map.insert("source".into(), freight.add(m).into());
                }
                rested(&mut map, self.rest.instrument);
                out.push(node("classic", map));
            }
            None => {}
        }
        if let Some((p, bank)) = &self.pad {
            let mut n = instrument_node(p, bank, freight)?;
            n.family = "pad".into();
            n.settings = std::mem::take(&mut n.settings)
                .into_iter()
                .filter_map(|(id, v)| Some((id.strip_prefix(FIRST_PAD)?.to_string(), v)))
                .collect();
            out.push(n);
        }
        if let Some(rig) = &self.rig {
            out.push(rig::rig_node(rig, freight)?);
        }
        for d in &self.chain {
            let mut map = tree(d)?;
            let settings: Tree = ["amount", "feedback", "mix"]
                .iter()
                .filter_map(|k| Some((k.to_string(), map.remove(*k)?)))
                .collect();
            map.insert("settings".into(), Value::Object(settings));
            let kind = map.remove("fx").unwrap_or_default();
            map.insert("kind".into(), kind);
            let on = map.remove("enabled").unwrap_or(true.into());
            map.insert("on".into(), on);
            out.push(node("insert", map));
        }
        if !self.modular.nodes.is_empty() {
            let mut map = patch_tree(&self.modular)?;
            map.insert("kind".into(), "Patch".into());
            let on = map.remove("enabled").unwrap_or(true.into());
            map.insert("on".into(), on);
            rested(&mut map, self.rest.patch);
            out.push(node("patch", map));
        }
        for m in &self.sound.modules {
            out.push(module_node(m, freight)?);
        }
        if let Some((p, on)) = &self.plugin {
            let mut map = Tree::new();
            map.insert("kind".into(), p.name().into());
            map.insert("on".into(), (*on).into());
            map.insert("hosted".into(), hosted_tree(p, freight)?);
            rested(&mut map, self.rest.plugin);
            out.push(node("plugin", map));
        }
        Ok(out)
    }
    /// Everything of the rack: its devices, what moves them, and what a sound
    /// has apart from its devices.
    pub fn tree(&self, freight: &mut Freight) -> Result<Tree> {
        // Long wavetables go behind the text, each once.
        let mut all = self.clone();
        let mut known = wavetable::Shared::default();
        all.waves_mut(&mut |w| {
            known.share(w);
            wavetable::store(&mut freight.states, w);
        });
        let nodes = serde_json::to_value(all.nodes(freight)?)?;
        let mut out = Tree::new();
        out.insert("devices".into(), nodes);
        out.extend(all.around()?);
        Ok(out)
    }
    /// All of that but its devices.
    pub(super) fn around(&self) -> Result<Tree> {
        let mut out = Tree::new();
        let mut around = tree(&sound::Patch {
            modules: vec![],
            ..self.sound.clone()
        })?;
        around.remove("modules");
        if !self.sound.is_empty() {
            out.insert("sound".into(), Value::Object(around));
        }
        if !self.modulation.is_empty() {
            let mut map = tree(&self.modulation)?;
            let list = map.get_mut("list").and_then(Value::as_array_mut);
            for (v, m) in list.into_iter().flatten().zip(&self.modulation.list) {
                if let Value::Object(v) = v {
                    named::open(v, "params", &named::modulator(m.kind));
                }
            }
            out.insert("modulation".into(), Value::Object(map));
        }
        if !self.buses.is_empty() {
            out.insert("buses".into(), serde_json::to_value(&self.buses)?);
        }
        if !self.ports.is_empty() {
            out.insert("ports".into(), serde_json::to_value(&self.ports)?);
        }
        if !self.heard.is_empty() {
            out.insert("heard".into(), serde_json::to_value(&self.heard)?);
        }
        Ok(out)
    }
    /// The rack of a file. Names of settings that this version does not know
    /// are collected. Anything else that is wrong is an error with the reason.
    pub fn read(map: &mut Tree, freight: &Freight, unknown: &mut Vec<String>) -> Result<Self> {
        let nodes: Vec<Node> = match map.remove("devices") {
            Some(v) => wire::read(v, unknown)?,
            None => vec![],
        };
        let mut out = Self::build(nodes, map, freight, unknown)?;
        let mut whole = true;
        out.waves_mut(&mut |w| {
            wavetable::restore(&freight.states, w);
            whole &= w.valid() && w.cycles() > 0;
        });
        ensure!(whole, "A wavetable of this preset is missing or damaged");
        out.check()?;
        Ok(out)
    }
    /// The same with the devices in `nodes`, and only the rest in `map`.
    pub(super) fn build(
        nodes: Vec<Node>,
        map: &mut Tree,
        freight: &Freight,
        unknown: &mut Vec<String>,
    ) -> Result<Self> {
        let mut out = Self::default();
        if let Some(v) = map.remove("sound") {
            out.sound = wire::read(v, unknown)?;
        }
        for mut n in nodes {
            let on = n.on;
            // The rest of them have it among their own fields.
            let whole = ["instrument", "classic", "patch", "player", "plugin"];
            let off = whole.contains(&&*n.family)
                && n.parts
                    .remove("off")
                    .is_some_and(|x| x == Value::Bool(true));
            match &*n.family {
                "notes" => out.notes.0.push(notes_of(n, unknown)?),
                "container" => out.rig = Some(rig::rig_of(n, freight, unknown)?),
                "instrument" => {
                    let (p, bank) = instrument(n, "", freight, unknown)?;
                    out.voice = Some(Voice::Collected(Box::new(p), bank));
                    out.rest.instrument = off;
                }
                "pad" => {
                    let (p, bank) = instrument(n, FIRST_PAD, freight, unknown)?;
                    out.pad = Some((Box::new(p), bank));
                }
                "classic" => {
                    let mut map = tree(&Sequence::new(120, 1))?;
                    let mut own = n.parts;
                    let source = own.remove("source");
                    let source = source.map(|x| freight.find(&x)).transpose()?;
                    let voice = own.remove("voice").unwrap_or(json!("Sine"));
                    let voice = wire::read(voice, unknown)?;
                    map.extend(own);
                    map.extend(n.settings);
                    map.insert("instrument".into(), n.kind.into());
                    let mut s: Sequence = wire::read(Value::Object(map), unknown)?;
                    s.sample = s.sample.and_then(|x| {
                        let len = source.as_ref()?.frames;
                        Some(session::Sample { len, ..x })
                    });
                    ensure!(s.valid(), "Settings of this instrument are out of range");
                    out.voice = Some(Voice::Classic(Box::new(s), voice, source));
                    out.rest.instrument = off;
                }
                "insert" => {
                    let kind: session::Fx = named::known(&n.kind, "device")?;
                    let mut map = tree(&Device::new(kind))?;
                    map.extend(n.settings);
                    map.extend(n.parts);
                    map.insert("enabled".into(), on.into());
                    map.insert("id".into(), n.id.unwrap_or(0).into());
                    out.chain.push(wire::read(Value::Object(map), unknown)?);
                }
                "patch" => {
                    let mut map = n.parts;
                    named::close_nodes(&mut map, unknown)?;
                    map.insert("enabled".into(), on.into());
                    out.modular = wire::read(Value::Object(map), unknown)?;
                    out.rest.patch = off;
                }
                "device" => out.sound.modules.push(module(n, freight, unknown)?),
                "player" | "plugin" => {
                    let mut map = n.parts;
                    let p = map.remove("hosted").context("The plug-in is missing")?;
                    let mut p: Plugin = wire::read(p, unknown)?;
                    freight.states.take(p.state_mut());
                    if n.family == "player" {
                        out.players.push(Player { plugin: p, on, off });
                    } else {
                        out.plugin = Some((p, on));
                        out.rest.plugin = off;
                    }
                }
                other => bail!("This version has no devices of the sort {other}"),
            }
        }
        if let Some(Value::Object(mut m)) = map.remove("modulation") {
            let list = m.get_mut("list").and_then(Value::as_array_mut);
            for v in list.into_iter().flatten().filter_map(Value::as_object_mut) {
                let kind = v.get("kind").and_then(Value::as_str).unwrap_or_default();
                let kind = named::known(kind, "modulator")?;
                let slots = named::modulator(kind);
                named::close(v, "params", &slots, "modulator", unknown);
            }
            out.modulation = wire::read(Value::Object(m), unknown)?;
        }
        if let Some(v) = map.remove("buses") {
            out.buses = wire::read(v, unknown)?;
        }
        if let Some(v) = map.remove("ports") {
            out.ports = wire::read(v, unknown)?;
        }
        if let Some(v) = map.remove("heard") {
            out.heard = wire::read(v, unknown)?;
        }
        // Without its name, a number means nothing here.
        let heard = std::mem::take(&mut out.heard);
        heard.uproot(&mut out);
        (out.heard, out.away) = (heard, true);
        Ok(out)
    }
    fn check(&self) -> Result<()> {
        self.modular.check()?;
        self.check_rig()?;
        let mut l = blank();
        (l.chain, l.players) = (self.chain.clone(), self.players.clone());
        l.plugin = self.plugin.as_ref().map(|p| p.0.clone());
        ensure!(
            self.sound.valid()
                && self.notes.valid()
                && self.modulation.valid()
                && l.valid_studio_settings()
                && l.valid_plugins(),
            "Settings of this preset are out of range"
        );
        Ok(())
    }
}

// ------------------------------------------------------------- onto a track

/// A lane with nothing on it, for work on something that is not one.
pub(super) fn blank() -> Lane {
    let lane = json!({
        "name": "", "clips": [], "volume": 0.75, "pan": 0, "mute": false,
        "solo": false, "fx": "Dry", "cutoff": 2400,
    });
    serde_json::from_value(lane).expect("a plain lane")
}

/// Where a rack goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Put {
    /// Behind this device, or behind all others.
    After(Option<Which>),
    /// Right ahead of this device, in the chain that it is in. Only sound
    /// devices, note effects and older devices have such a place.
    Before(Which),
    /// In place of this device. It keeps its place and whether it is on or
    /// deactivated, and
    /// with `keep` also what modulates it, curves on it and controllers, as far
    /// as the new one has a setting of the same name.
    Instead { old: Which, keep: bool },
    /// At the end of this chain of a device that holds others.
    Inside(Which, usize),
    /// Right behind the instrument, ahead of the other sound devices.
    Front,
}
/// What became of it.
#[derive(Clone, Debug, Default)]
pub struct Done {
    /// The first of the new devices.
    pub at: Option<Which>,
    /// What had to be left out.
    pub lost: Vec<String>,
    /// Plug-ins that are off until their file is approved.
    pub held: Vec<String>,
    names: Moved,
}
impl Done {
    /// What a parameter of the rack is called where it is now.
    pub fn param(&self, p: &Param) -> Option<Param> {
        self.names.param(p)
    }
}
type Ids = Vec<(u16, u16)>;
fn new_of(all: &Ids, id: u16) -> Option<u16> {
    all.iter().find(|x| x.0 == id).map(|x| x.1)
}
/// How devices of a rack are called where they are now.
#[derive(Clone, Debug, Default)]
struct Moved {
    notes: Ids,
    players: Ids,
    inserts: Ids,
    modules: Ids,
    /// The module that took in what used to be the track's own plug-in.
    own: Option<u16>,
    /// The macros of the sound came along.
    macros: bool,
    /// The modulators that stand in for them.
    knobs: [Option<u16>; 4],
    voice: bool,
    rig: bool,
    patch: bool,
    buses: Ids,
    /// Modulators, if they came along.
    modulators: Option<Ids>,
    /// What came as a layer and is none here, so it has other settings.
    plain: Vec<u16>,
}
impl Moved {
    fn home(&self, h: Home) -> Option<Home> {
        Some(match h {
            Home::Notes(id) => Home::Notes(new_of(&self.notes, id)?),
            Home::Player(i) => Home::Player(new_of(&self.players, i.into())? as u8),
            Home::Insert(id) => Home::Insert(new_of(&self.inserts, id)?),
            Home::Module(id) => Home::Module(new_of(&self.modules, id)?),
            Home::Plugin => self.own.map_or(h, Home::Module),
            Home::Instrument => return self.voice.then_some(h),
            Home::Patch => return self.patch.then_some(h),
            Home::Rig => return self.rig.then_some(h),
            Home::Track => h,
        })
    }
    fn param(&self, p: &Param) -> Option<Param> {
        let mut p = p.clone();
        if let Param::Macro(n) = p {
            if let Some(modulator) = self.knobs.get(n as usize).copied().flatten() {
                p = Param::Modulator {
                    modulator,
                    kind: crate::audio::modulation::Kind::Macro,
                    param: 0,
                };
            }
        }
        match &mut p {
            Param::Module { module, .. } | Param::Hosted { module, .. } => {
                *module = new_of(&self.modules, *module)?;
                if self.plain.contains(module) {
                    return None;
                }
            }
            Param::Insert { device, .. } => *device = new_of(&self.inserts, *device)?,
            Param::Notes { effect, .. } | Param::NoteNode { effect, .. } => {
                *effect = new_of(&self.notes, *effect)?;
            }
            Param::Player { at, .. } => *at = new_of(&self.players, (*at).into())? as u8,
            Param::Rig(_) | Param::Edge { .. } | Param::Within { .. } if !self.rig => return None,
            Param::Macro(_) if !self.macros => return None,
            Param::Node { .. } if !self.patch => return None,
            Param::Patch { .. } | Param::Zone { .. } | Param::Voice(_) | Param::Instrument(_)
                if !self.voice =>
            {
                return None;
            }
            Param::Plugin { id, .. } => {
                if let Some(module) = self.own {
                    p = Param::Hosted { module, id: *id };
                }
            }
            Param::Modulator { modulator, .. } | Param::Route { modulator, .. } => {
                if let Some(all) = &self.modulators {
                    *modulator = new_of(all, *modulator)?;
                }
            }
            _ => {}
        }
        if let Some(bus) = p.sends_to_mut() {
            *bus = new_of(&self.buses, *bus)?;
        }
        Some(p)
    }
}
/// The list that holds a module, and its place there.
fn spot(list: &mut Vec<sound::Module>, id: u16) -> Option<(&mut Vec<sound::Module>, usize)> {
    if let Some(at) = list.iter().position(|m| m.id == id) {
        return Some((list, at));
    }
    let mut inside = list.iter_mut().flat_map(|m| &mut m.chains);
    inside.find_map(|c| spot(c, id))
}
/// Work on a track or a bus as if both were a lane. A bus has nothing but
/// sound devices and modulators.
fn on_lane<T>(s: &mut Session, owner: Owner, f: impl FnOnce(&mut Lane) -> Result<T>) -> Result<T> {
    match owner.host() {
        Owner::Slot(..) => anyhow::bail!("Choose a track"),
        Owner::Track(i) | Owner::Clip(i, _) => {
            f(&mut s.tracks.get_mut(i).context("Choose a track")?.lane)
        }
        Owner::Bus(id) => {
            let at = s.routing.index(id).context("Choose a bus")?;
            let mut l = blank();
            let b = &mut s.routing.buses[at];
            std::mem::swap(&mut l.sound, &mut b.effects);
            std::mem::swap(&mut l.modulation, &mut b.modulation);
            std::mem::swap(&mut l.sweeps, &mut b.sweeps);
            let out = f(&mut l);
            (b.effects, b.modulation) = (l.sound, l.modulation);
            b.sweeps = l.sweeps;
            out
        }
    }
}
/// Every place where a lane keeps the address of a parameter, apart from pages
/// of remote controls, which devices bring along.
fn addresses(l: &mut Lane, f: &mut dyn FnMut(&mut Param)) {
    let clips = l
        .clips
        .iter_mut()
        .chain(l.slots.iter_mut().flatten().flatten());
    let mut curves: Vec<&mut automation::Curve> = l.curves.iter_mut().collect();
    for c in clips {
        curves.extend(&mut c.curves);
        let takes = c.takes.iter_mut().flat_map(|t| &mut t.takes);
        curves.extend(takes.flat_map(|t| &mut t.lines));
    }
    curves.extend(crate::session::launcher::sweeps::curves_mut(&mut l.sweeps));
    curves.into_iter().for_each(|c| f(&mut c.param));
    let routes = l.modulation.list.iter_mut().flat_map(|m| &mut m.routes);
    routes.for_each(|r| f(&mut r.to));
}
/// Drop the curves of these parameters, in every place that has any.
fn stills(l: &mut Lane, of: &dyn Fn(&Param) -> bool) {
    l.curves.retain(|c| !of(&c.param));
    let slots = l.slots.iter_mut().flatten().flatten();
    for c in l.clips.iter_mut().chain(slots) {
        c.curves.retain(|c| !of(&c.param));
        for t in c.takes.iter_mut().flat_map(|t| &mut t.takes) {
            t.lines.retain(|c| !of(&c.param));
        }
    }
    let sweeps = crate::session::launcher::sweeps::lists(&mut l.sweeps);
    sweeps.for_each(|all| all.retain(|c| !of(&c.param)));
}
/// The address of the setting that is called the same on another device in the
/// same place, or none.
pub(super) fn same_setting(p: &Param, old: &Rack, new: &Rack) -> Option<Param> {
    match p {
        Param::Module {
            module,
            kind,
            param,
        } => {
            let to = new.sound.modules.first()?.kind;
            let at = named::alike(&named::sound(*kind), (*param).into(), &named::sound(to))?;
            Some(Param::Module {
                module: *module,
                kind: to,
                param: at as u8,
            })
        }
        Param::Notes {
            effect,
            kind,
            param,
        } => {
            let to = new.notes.0.first()?.kind;
            if to == *kind {
                return Some(p.clone());
            }
            let at = named::alike(&named::notes(*kind), (*param).into(), &named::notes(to))?;
            Some(Param::Notes {
                effect: *effect,
                kind: to,
                param: at as u16,
            })
        }
        Param::Insert { device, fx, knob } => {
            let to = new.chain.first()?.fx;
            // Their amounts are different things.
            let same = to == *fx || *knob != automation::Knob::Amount;
            same.then_some(Param::Insert {
                device: *device,
                fx: to,
                knob: *knob,
            })
        }
        Param::Patch { id, .. } => match &new.voice {
            Some(Voice::Collected(p, _)) => {
                p.kind.layout().find(id)?;
                Some(Param::Patch {
                    kind: p.kind,
                    id: id.clone(),
                })
            }
            _ => None,
        },
        // Containers see to theirs when one takes the place of the other.
        Param::Rig(_) | Param::Edge { .. } | Param::Within { .. } => None,
        Param::Node { node, kind, .. } => {
            let same = |r: &Rack| {
                r.modular
                    .node(*node)
                    .map(|n| (n.kind, n.title().to_string()))
            };
            let here = same(new).filter(|n| n.0 == *kind)?;
            (same(old) == Some(here)).then(|| p.clone())
        }
        _ => Some(p.clone()),
    }
}
/// Whether an address names a setting of this device.
pub(super) fn is_on(p: &Param, l: &Lane, what: Which) -> bool {
    match (p, what) {
        (_, Which::All) => !(p.strip() || p.envelope()),
        (Param::Module { module, .. } | Param::Hosted { module, .. }, Which::Module(id)) => {
            let mut inside = vec![];
            let at = l.sound.index_of(id).and_then(|i| l.sound.module(i));
            at.into_iter().for_each(|m| module_ids(m, &mut inside));
            inside.contains(module)
        }
        (Param::Insert { device, .. }, Which::Insert(i)) => {
            automation::device_ids(l).get(i) == Some(device)
        }
        (Param::Notes { effect, .. } | Param::NoteNode { effect, .. }, Which::Notes(i)) => {
            // Those in it stand right behind it.
            let fx = l.sequence.as_ref().map(|q| &q.fx);
            let count = fx.and_then(|c| c.get(i)).map_or(0, |d| d.count());
            let ids = automation::note_ids(l);
            ids.iter().skip(i).take(count).any(|id| id == effect)
        }
        (_, Which::Rig) => rig::of_rig(p),
        (_, Which::Voice) if l.rigged().is_some() => rig::of_rig(p),
        (Param::Player { at, .. }, Which::Player(i)) => usize::from(*at) == i,
        (Param::Node { .. }, Which::Patch) | (Param::Plugin { .. }, Which::Plugin) => true,
        (_, Which::Voice) => {
            let pads = l.rig.as_ref().map(|r| r.kind) == Some(Kind::Pads);
            p.played() || pads && rig::of_rig(p)
        }
        _ => false,
    }
}
/// Give a note effect another identity, also on its own pages.
fn rename_effect(d: &mut notefx::Device, id: u16) {
    d.id = id;
    let slots = d.remotes.0.iter_mut().flat_map(|p| p.slots.iter_mut());
    for s in slots.flatten() {
        if let Param::Notes { effect, .. } | Param::NoteNode { effect, .. } = &mut s.param {
            *effect = id;
        }
    }
}
/// What modulators of a device call it.
pub fn home_of(l: &Lane, what: Which) -> Home {
    match what {
        Which::Notes(i) => automation::note_ids(l)
            .get(i)
            .map_or(Home::Track, |id| Home::Notes(*id)),
        Which::Insert(i) => {
            let ids = automation::device_ids(l);
            ids.get(i).map_or(Home::Track, |id| Home::Insert(*id))
        }
        Which::Player(i) => Home::Player(i as u8),
        Which::Rig => Home::Rig,
        Which::Voice if l.rigged().is_some() => Home::Rig,
        Which::Voice | Which::Pad(_) => Home::Instrument,
        Which::Patch => Home::Patch,
        Which::Module(id) => Home::Module(id),
        Which::Plugin => Home::Plugin,
        Which::Modulator(id) => l.modulation.get(id).map_or(Home::Track, |m| m.home),
        Which::All => Home::Track,
    }
}

impl Session {
    /// Put devices on a track or bus, see `put_rack`.
    pub(super) fn put_on(&mut self, owner: Owner, rack: &Rack, to: Put) -> Result<Done> {
        let owner = owner.host();
        let mut rack = rack.clone();
        let mut done = Done::default();
        done.lost.extend(rack.left.iter().cloned());
        let old = match to {
            Put::Instead { old, .. } => Some(old),
            _ => None,
        };
        let keep = matches!(to, Put::Instead { keep: true, .. });
        // What cannot be here.
        if let Put::Inside(home, _) = to {
            rack.squeeze(home, &mut done)?;
        }
        let track = match owner {
            Owner::Track(i) => Some(i),
            _ => None,
        };
        let t = track.and_then(|i| self.tracks.get(i));
        ensure!(t.is_some() || track.is_none(), "Choose a track");
        let mut keys = t.is_some_and(|t| t.takes_notes());
        if rack.wants_notes() && !keys {
            // Sound devices go to clips of audio without what works on notes.
            // Anything else makes room for notes beside them.
            let rest = !rack.sound.is_empty()
                || track.is_some()
                    && (!rack.chain.is_empty()
                        || !rack.modular.nodes.is_empty()
                        || rack
                            .rig
                            .as_ref()
                            .is_some_and(|r| r.0.kind == Kind::Replacer));
            match track.filter(|_| !rest) {
                Some(i) => {
                    let bpm = self.pace();
                    self.tracks[i].make_room(crate::session::mixed::Kind::Notes, bpm)?;
                    keys = true;
                }
                None => {
                    ensure!(rest, "This belongs on a track");
                    done.lost.push("what works on notes".into());
                    (rack.voice, rack.pad) = (None, None);
                    rack.rig = rack.rig.filter(|r| r.0.kind == Kind::Replacer);
                    rack.notes.0.clear();
                    rack.players.clear();
                    rack.plugin = rack.plugin.filter(|p| !p.0.instrument());
                }
            }
        }
        let more = !(rack.chain.is_empty() && rack.modular.nodes.is_empty());
        if track.is_none() && (more || rack.rig.is_some()) {
            ensure!(!rack.sound.is_empty(), "A bus takes sound devices only");
            done.lost.push("devices that a bus does not have".into());
            rack.chain.clear();
            rack.modular = Default::default();
            rack.rig = None;
        }
        // Every copy runs as a plug-in of its own, and only once it may.
        rack.plugins_mut(&mut |p| {
            p.renew();
            p.held = !p.approved();
            if p.held {
                done.held.push(p.name());
            }
        });
        fn wait(list: &mut [sound::Module]) {
            for m in list {
                m.on &= m.hosted.as_ref().is_none_or(|p| !p.held);
                m.chains.iter_mut().for_each(|c| wait(c));
            }
        }
        wait(&mut rack.sound.modules);
        rack.players.iter_mut().for_each(|p| p.on &= !p.plugin.held);
        if let Some((p, on)) = &mut rack.plugin {
            *on &= !p.held;
        }
        rack.lanes_mut(&mut |l| {
            wait(&mut l.sound.modules);
            l.players.iter_mut().for_each(|p| p.on &= !p.plugin.held);
            l.bypass |= l.plugin.as_ref().is_some_and(|p| p.held);
        });
        let knobs = settle(&mut rack.sound, &mut rack.modulation);
        let mut moved = Moved {
            knobs,
            ..Moved::default()
        };
        for (id, name) in &rack.buses {
            let all = self.routing.buses.iter();
            let mut all = all.filter(|b| b.name.eq_ignore_ascii_case(name));
            // Of several with that name the very same one, if it is here.
            let first = all.clone().find(|b| b.id == *id).or_else(|| all.next());
            if let Some(b) = first {
                moved.buses.push((*id, b.id));
            }
        }
        done.lost.extend(rack.lead_sends(&moved.buses));
        // An effect goes among the sound devices, unless the track has one in
        // its own place already.
        if old != Some(Which::Plugin) && old != Some(Which::All) {
            if let Some((p, on)) = rack.plugin.take_if(|p| !p.0.instrument()) {
                let mut m = sound::Module::host(p);
                (m.on, m.off) = (on, std::mem::take(&mut rack.rest.plugin));
                let at = rack.sound.insert(None, m)?;
                rack.sound.enabled = true;
                // Its name in the rack, which is translated below.
                moved.own = rack.sound.module(at).map(|m| m.id);
            }
        }
        if let (Some(i), true) = (track, keys) {
            if self.tracks[i].lane.sequence.is_none() {
                // A pattern of one bar becomes a sequence, as with any edit.
                let l = &self.tracks[i].lane;
                let (voice, swing) = (l.voice, l.swing);
                let seq = self.tracks[i].sequence()?;
                self.resequence(i, seq, voice, swing)?;
            }
        }
        if rack.count() == 0 && !rack.modulation.list.is_empty() {
            self.put_modulators(owner, &rack, to, &moved, &mut done)?;
            self.whole(owner)?;
            return Ok(done);
        }
        // What the old device was, and what becomes of its settings.
        let was = match old {
            Some(Which::Pad(_)) | None => Rack::default(),
            Some(what) => self.rack(owner, what)?,
        };
        if let Some(what) = old {
            let id = self.track_of(owner);
            let mut mappings = std::mem::take(&mut self.mappings);
            let mut before = blank();
            on_lane(self, owner, |l| {
                l.clone_ids();
                let first = home_of(l, what);
                let there = l.clone();
                let new = |p: &Param| {
                    let own = match p {
                        Param::Module { module, .. } => first == Home::Module(*module),
                        Param::Notes { effect, .. } | Param::NoteNode { effect, .. } => {
                            first == Home::Notes(*effect)
                        }
                        _ => true,
                    };
                    own.then(|| same_setting(p, &was, &rack)).flatten()
                };
                if keep {
                    let turn = |p: &Param| is_on(p, &there, what).then(|| new(p)).flatten();
                    let turn = |p: &mut Param| {
                        // What is laid over a setting goes where that goes.
                        if let Some(n) = p.through(turn) {
                            *p = n;
                        }
                    };
                    addresses(l, &mut |p| turn(p));
                    let kept = |p: &mut Param| {
                        turn(p);
                        true
                    };
                    l.strands.rename_lanes(kept);
                    l.rename_carried(kept);
                    for m in &mut mappings {
                        let own = match (&mut m.to, owner) {
                            (Goal::Track(t, p), Owner::Track(_)) if *t == id && id != 0 => Some(p),
                            (Goal::Bus(b, p), Owner::Bus(id)) if *b == id => Some(p),
                            _ => None,
                        };
                        let own = own.filter(|p| is_on(p, &there, what));
                        if let Some((p, n)) = own.and_then(|p| new(p).map(|n| (p, n))) {
                            *p = n;
                        }
                    }
                } else {
                    // Its modulators go with it, and so does all that moves it.
                    let list = l.modulation.list.iter();
                    let gone: Vec<u16> = match what {
                        Which::Pad(_) => vec![],
                        Which::All => list.map(|m| m.id).collect(),
                        _ => list.filter(|m| m.home == first).map(|m| m.id).collect(),
                    };
                    for id in gone {
                        l.modulation.remove(id);
                    }
                    for m in &mut l.modulation.list {
                        m.routes.retain(|r| !is_on(&r.to, &there, what));
                    }
                    let gone = |p: &Param| is_on(p.base(), &there, what);
                    stills(l, &gone);
                    l.strands.rename_lanes(|p| !gone(p));
                    l.rename_carried(|p| !gone(p));
                    mappings.retain(|m| match (&m.to, owner) {
                        (Goal::Track(t, p), Owner::Track(_)) if *t == id && id != 0 => {
                            !is_on(p, &there, what)
                        }
                        (Goal::Bus(b, p), Owner::Bus(id)) if *b == id => !is_on(p, &there, what),
                        _ => true,
                    });
                }
                before = there;
                Ok(())
            })?;
            self.mappings = mappings;
            // Pages of remote controls do as curves do.
            let first = home_of(&before, what);
            let head = |p: &Param| match p {
                Param::Module { module, .. } => first == Home::Module(*module),
                Param::Notes { effect, .. } | Param::NoteNode { effect, .. } => {
                    first == Home::Notes(*effect)
                }
                _ => true,
            };
            self.repage(owner, &|p| match (is_on(p, &before, what), keep) {
                (false, _) => Some(p.clone()),
                (true, false) => None,
                (true, true) => {
                    let new = head(p).then(|| same_setting(p, &was, &rack)).flatten();
                    Some(new.unwrap_or_else(|| p.clone()))
                }
            });
        }
        if let Some(i) = track {
            self.put_voice(i, &mut rack, to, &mut moved, &mut done)?;
        }
        on_lane(self, owner, |l| rack.settle(l, to, &mut moved, &mut done))?;
        // What modulates the new devices. Those that the old one had stay in
        // charge if they were to be kept.
        let had = !was.modulation.list.is_empty();
        if !(keep && had && old != Some(Which::All)) {
            let names = on_lane(self, owner, |l| {
                let mut all = rack.modulation.clone();
                let bus = |id: u16| new_of(&moved.buses, id);
                done.lost.extend(all.repoint(bus, |_| None));
                let lost = |m: &Moved| {
                    let list = rack.modulation.list.iter().flat_map(|x| &x.routes);
                    let between =
                        |p: &Param| matches!(p, Param::Modulator { .. } | Param::Route { .. });
                    list.filter(|r| !between(&r.to) && m.param(&r.to).is_none())
                        .filter(|r| r.to.sends_to().is_none())
                        .map(|r| r.label.clone())
                        .collect::<Vec<_>>()
                };
                done.lost.extend(lost(&moved));
                l.modulation.graft(
                    &all,
                    |h| moved.home(h).unwrap_or(Home::Track),
                    |p| match p {
                        // These have their names here already.
                        Param::Send(_) => Some(p.clone()),
                        Param::Within { .. } if p.sends_to().is_some() => {
                            moved.rig.then(|| p.clone())
                        }
                        p => moved.param(p),
                    },
                )
            })?;
            moved.modulators = Some(names);
        }
        done.lost.retain(|x| !x.is_empty());
        done.names = moved;
        self.whole(owner)?;
        Ok(done)
    }
    fn track_of(&self, owner: Owner) -> u16 {
        match owner {
            Owner::Track(i) => self.tracks.get(i).map_or(0, |t| t.lane.routing.id),
            _ => 0,
        }
    }
    /// Refuse anything a project could not hold.
    fn whole(&mut self, owner: Owner) -> Result<()> {
        self.settle_plugins();
        self.share_waves();
        on_lane(self, owner, |l| {
            l.sound.check()?;
            ensure!(l.sound.valid(), "These sound devices do not fit here");
            let rig = l.rig.as_ref();
            ensure!(
                rig.is_none_or(|r| r.depth() <= notefx::nest::DEEP),
                session::rig::LIMIT
            );
            ensure!(
                rig.is_none_or(|r| r.valid()),
                "This container does not fit here"
            );
            ensure!(l.chain.len() <= 8, "Eight devices per chain");
            ensure!(
                l.players.len() <= hosted::MAX_PLAYERS,
                "Up to {} note effects in front of an instrument",
                hosted::MAX_PLAYERS
            );
            let notes = l.sequence.as_ref().is_none_or(|s| s.fx.valid());
            ensure!(notes, notefx::Chain::full());
            ensure!(l.modulation.valid(), "These modulators do not fit here");
            l.modular.check()
        })
    }
    /// The instrument, or one sound of a kit.
    fn put_voice(
        &mut self,
        i: usize,
        rack: &mut Rack,
        to: Put,
        moved: &mut Moved,
        done: &mut Done,
    ) -> Result<()> {
        let before = self.tracks[i].clone();
        let mut rig = rack.rig.take();
        if let Some((one, own)) = rack.pad.take() {
            let mut seq = self.tracks[i].sequence()?;
            let mut bank = self.tracks[i].bank.clone();
            let kit = seq.patch.as_mut();
            let kit = kit.filter(|p| p.kind == instruments::Kind::Drums);
            let kit = kit.context("Choose a drum machine for this drum")?;
            let free = (0..PADS).find(|k| kit.pad_name(*k).is_none());
            let pad = match to {
                Put::Instead {
                    old: Which::Pad(k), ..
                }
                | Put::After(Some(Which::Pad(k))) => k,
                _ => free.context("Every pad is in use")?,
            };
            ensure!(pad < PADS, "Select a pad");
            put_pad(kit, &mut bank, pad, (&one, &own));
            self.reinstrument(i, seq, bank)?;
            self.put_chain(i, pad, rig.take())?;
            done.at = Some(Which::Pad(pad));
        }
        let plays = matches!(&rack.plugin, Some((p, _)) if p.instrument());
        // What played the notes until now goes, with the chains of its pads.
        let new = rig.as_ref().map(|r| r.0.kind);
        let voiced = rack.voice.is_some();
        let instead = plays || voiced || new.is_some_and(|k| !k.beside());
        let there = before.lane.rig.as_ref().map(|r| r.kind);
        let own = matches!(
            to,
            Put::Instead {
                old: Which::All | Which::Rig | Which::Voice,
                ..
            }
        );
        let whole = matches!(
            to,
            Put::Instead {
                old: Which::All | Which::Rig,
                ..
            }
        );
        let goes = |k| whole || instead && k != Kind::Replacer || new.is_some() && own;
        if there.is_some_and(goes) {
            self.unrig(i, new)?;
        }
        ensure!(
            new.is_none() || self.tracks[i].lane.rig.is_none(),
            "This track has a container already. Put this into one of its chains, or replace it"
        );
        if plays {
            let (p, on) = rack.plugin.take().context("Choose a plug-in")?;
            let l = &mut self.tracks[i].lane;
            (l.plugin, l.bypass) = (Some(p), !on);
            if !matches!(
                to,
                Put::Instead {
                    old: Which::Plugin | Which::Voice,
                    ..
                }
            ) {
                l.rest.plugin = rack.rest.plugin;
            }
            moved.voice = true;
            done.at = Some(Which::Plugin);
        }
        if let Some(voice) = rack.voice.take() {
            self.set_voice(i, voice)?;
            let l = &mut self.tracks[i].lane;
            if !plays && l.plugin.as_ref().is_some_and(|p| p.instrument()) {
                // The plug-in played these notes until now.
                (l.plugin, l.bypass) = (None, false);
                l.rest.plugin = false;
            }
            if !matches!(
                to,
                Put::Instead {
                    old: Which::Plugin | Which::Voice,
                    ..
                }
            ) {
                l.rest.instrument = rack.rest.instrument;
            }
            moved.voice = true;
            done.at = done.at.or(Some(Which::Voice));
        }
        if let Some(rig) = rig {
            self.put_rig(i, rig)?;
            moved.rig = true;
            done.at = done.at.or(Some(Which::Rig));
        }
        // What plays the notes stays deactivated when something else does.
        let old = match to {
            Put::Instead {
                old: old @ (Which::Plugin | Which::Voice | Which::Rig),
                ..
            } => Some(old),
            _ => None,
        };
        let l = &mut self.tracks[i].lane;
        let beside = |l: &Lane| l.rig.as_ref().filter(|r| r.kind.beside()).map(|r| r.off);
        match (beside(&before.lane), &mut l.rig) {
            (Some(off), Some(r)) if old == Some(Which::Rig) => r.off = off,
            _ if old.is_some() && instead => l.rest_voice(before.lane.voice_rests()),
            _ => {}
        }
        let rigged = |t: &Track| t.lane.rigged().is_some();
        if !voiced && rigged(&before) && !rigged(&self.tracks[i]) {
            // Its notes are heard from the disk again.
            self.reprint(i, &before)?;
        }
        Ok(())
    }
    /// Let another instrument play the notes of a track. They stay, and so do
    /// its clips and note effects.
    pub fn set_voice(&mut self, i: usize, voice: Voice) -> Result<()> {
        let t = self.tracks.get(i).context("Select a track with notes")?;
        let kind = t.lane.rig.as_ref().map(|r| r.kind);
        if kind.is_some_and(|k| k != Kind::Replacer) {
            let lent = self.lend_slots(i);
            self.unrig(i, None)?;
            if lent {
                self.return_slots(i);
            }
        }
        // The samples of its chains are not those of the new instrument.
        let l = &mut self.tracks[i];
        let beside = rig::lift(&l.lane, &l.bank)?;
        l.lane.rig = None;
        self.voice_on(i, voice)?;
        match beside {
            Some(rig) => rig::mount(&mut self.tracks[i], rig),
            None => Ok(()),
        }
    }
    fn voice_on(&mut self, i: usize, voice: Voice) -> Result<()> {
        let t = self.tracks.get(i).context("Select a track with notes")?;
        let mut seq = t.sequence()?;
        let (name, swing) = (t.lane.name.clone(), t.lane.swing);
        let next = match voice {
            Voice::Collected(p, bank) => {
                seq.play_with(*p);
                if seq.sample.is_none() {
                    return self.reinstrument(i, seq, bank);
                }
                (seq.sample, seq.pads) = (None, vec![]);
                session::sequence::instrument_track(name, seq, swing, bank)?
            }
            Voice::Classic(s, voice, source) => {
                let from = *s;
                seq.instrument = from.instrument;
                seq.patch = None;
                (seq.attack, seq.release, seq.inside) = (from.attack, from.release, from.inside);
                (seq.osc_mix, seq.osc_interval, seq.fm) =
                    (from.osc_mix, from.osc_interval, from.fm);
                (seq.sample, seq.pads) = (from.sample, from.pads);
                seq.remotes = from.remotes;
                let source = match source {
                    Some(m) => m.samples(0, m.frames)?,
                    None => vec![],
                };
                session::sequence::sequence_track(name, seq, voice, swing, &source)?
            }
        };
        let t = &mut self.tracks[i];
        // As long as before, so every clip still finds its notes.
        (t.media, t.bank) = (next.media, next.bank);
        t.lane.sequence = next.lane.sequence;
        t.lane.voice = next.lane.voice;
        t.lane.notes.clear();
        Ok(())
    }
    /// Modulators by themselves. Their routes look for a device like the one
    /// that they led to.
    fn put_modulators(
        &mut self,
        owner: Owner,
        rack: &Rack,
        to: Put,
        moved: &Moved,
        done: &mut Done,
    ) -> Result<()> {
        let mut all = rack.modulation.clone();
        done.lost
            .extend(all.repoint(|id| new_of(&moved.buses, id), |_| None));
        let from = all.list.first().map_or(Home::Track, |m| m.home);
        let known = automation::every(self, owner);
        let (old, keep) = match to {
            Put::Instead {
                old: Which::Modulator(id),
                keep,
            } => (Some(id), keep),
            _ => (None, false),
        };
        on_lane(self, owner, |l| {
            l.clone_ids();
            let home = match to {
                Put::After(Some(what))
                | Put::Before(what)
                | Put::Instead { old: what, .. }
                | Put::Inside(what, _) => {
                    home_of(l, what)
                }
                Put::After(None) | Put::Front => Home::Track,
            };
            let first = all.list.first().map(|m| m.id);
            let there = l.clone();
            let find = |p: &Param| -> Option<Param> {
                if let (true, Some(own)) = (home != Home::Track, on_home(&there, home, p, from)) {
                    return Some(own);
                }
                known.iter().find(|k| similar(p, k)).cloned()
            };
            let mut lost: Vec<String> = vec![];
            for m in &mut all.list {
                m.routes.retain(|r| {
                    let between = matches!(r.to, Param::Modulator { .. } | Param::Route { .. });
                    let there = between || find(&r.to).is_some();
                    if !there {
                        lost.push(r.label.clone());
                    }
                    there
                });
            }
            let mut place = None;
            if let Some(old) = old {
                let was = l
                    .modulation
                    .get(old)
                    .context("This modulator is gone")?
                    .clone();
                place = l.modulation.index(old);
                if keep {
                    if let Some(m) = all.list.first_mut() {
                        let outputs = m.kind.outputs().len() as u8;
                        m.routes = was.routes.clone();
                        m.routes
                            .iter_mut()
                            .for_each(|r| r.output = r.output.min(outputs - 1));
                        m.on = was.on;
                    }
                }
            } else {
                done.lost.append(&mut lost);
            }
            let before = l.modulation.last;
            let kept = old.filter(|_| keep);
            l.modulation.graft(
                &all,
                |_| home,
                |p| {
                    if kept.is_some() {
                        return Some(p.clone());
                    }
                    find(p)
                },
            )?;
            let mut id = before + 1;
            if let (Some(old), Some(place)) = (old, place) {
                // It takes over the number of the old one, and its place, so
                // that curves and other modulators still find it.
                let at = l.modulation.index(id).context("This modulator is gone")?;
                let mut new = l.modulation.list.remove(at);
                new.id = old;
                l.modulation.list[place] = new;
                for m in &mut l.modulation.list {
                    let inputs = m.inputs.iter_mut().chain(&mut m.more).flatten();
                    inputs
                        .filter(|i| i.modulator == id)
                        .for_each(|i| i.modulator = old);
                }
                id = old;
                l.modulation.prune();
            }
            if first.is_some() {
                done.at = Some(Which::Modulator(id));
            }
            Ok(())
        })
    }
}
/// The same setting of a device like the one it was on.
pub(super) fn similar(p: &Param, k: &Param) -> bool {
    match (p, k) {
        (
            Param::Module {
                kind: a, param: x, ..
            },
            Param::Module {
                kind: b, param: y, ..
            },
        ) => (a, x) == (b, y),
        (
            Param::Notes {
                kind: a, param: x, ..
            },
            Param::Notes {
                kind: b, param: y, ..
            },
        ) => (a, x) == (b, y),
        (Param::Insert { fx: a, knob: x, .. }, Param::Insert { fx: b, knob: y, .. }) => {
            (a, x) == (b, y)
        }
        (Param::Patch { id: a, .. }, Param::Patch { id: b, .. }) => a == b,
        _ => p == k,
    }
}
/// The setting on the device that a modulator is put on, if its route led to
/// the device it was on before.
fn on_home(l: &Lane, home: Home, p: &Param, from: Home) -> Option<Param> {
    match (p, from, home) {
        (
            Param::Module {
                module,
                kind,
                param,
            },
            Home::Module(old),
            Home::Module(new),
        ) if *module == old => {
            let to = l.sound.module(l.sound.index_of(new)?)?.kind;
            let at = named::alike(&named::sound(*kind), (*param).into(), &named::sound(to))?;
            Some(Param::Module {
                module: new,
                kind: to,
                param: at as u8,
            })
        }
        (
            Param::Notes {
                effect,
                kind,
                param,
            },
            Home::Notes(old),
            Home::Notes(new),
        ) if *effect == old => {
            let ids = automation::note_ids(l);
            let at = ids.iter().position(|id| *id == new)?;
            let to = l.sequence.as_ref()?.fx.get(at)?.kind;
            let k = named::alike(&named::notes(*kind), (*param).into(), &named::notes(to))?;
            Some(Param::Notes {
                effect: new,
                kind: to,
                param: k as u16,
            })
        }
        _ => None,
    }
}
impl Lane {
    /// Write down what its devices are called, so that they keep it.
    fn clone_ids(&mut self) {
        automation::settle_notes(self);
        let ids = automation::device_ids(self);
        self.chain.iter_mut().zip(ids).for_each(|(d, id)| d.id = id);
    }
}
impl Rack {
    /// Everything but the instrument, which has its own audio.
    fn settle(&mut self, l: &mut Lane, to: Put, moved: &mut Moved, done: &mut Done) -> Result<()> {
        let old = match to {
            Put::Instead { old, .. } => Some(old),
            _ => None,
        };
        let after = match to {
            Put::After(x) => x,
            Put::Before(x) => Some(x),
            Put::Instead { old, .. } => Some(old),
            Put::Inside(..) | Put::Front => None,
        };
        // How far behind the place of that one.
        let past = usize::from(!matches!(to, Put::Before(_)));
        let all = old == Some(Which::All);
        if all {
            // What is left on its instrument stays: a chain may have none.
            if let Some(s) = &mut l.sequence {
                s.fx.0.clear();
            }
            l.players.clear();
            l.chain.clear();
            let retired = l
                .modular
                .retired
                .max(l.modular.nodes.iter().map(|n| n.id).max().unwrap_or(0));
            l.modular = modular::Patch {
                retired,
                ..Default::default()
            };
            l.rest.patch = false;
            let mut last = l.sound.retired;
            (0..l.sound.len()).for_each(|i| last = last.max(l.sound.module(i).map_or(0, |m| m.id)));
            l.sound = sound::Patch {
                retired: last,
                ..Default::default()
            };
            if l.plugin.as_ref().is_some_and(|p| !p.instrument()) {
                (l.plugin, l.bypass) = (None, false);
                l.rest.plugin = false;
            }
        }
        // Note effects.
        if !self.notes.is_empty() {
            let fx = l.sequence.as_ref().map(|q| &q.fx);
            let fx = fx.context("This belongs on a track with notes")?;
            let kind = |i: usize| fx.get(i).map(|d| d.kind);
            let layers = match (after, to) {
                (Some(Which::Notes(i)), _) => kind(i) == Some(notefx::Kind::Layer),
                (_, Put::Inside(Which::Notes(i), _)) => kind(i).is_some_and(notefx::Kind::layered),
                _ => false,
            };
            let own = std::mem::take(&mut self.notes.0);
            let mut chain = notefx::Chain(rig::layered_notes(own, layers));
            let mut n = 60_000;
            chain.each_mut(&mut |d| {
                if d.id == 0 {
                    // Any number will do. It gets its own right away.
                    n += 1;
                    d.id = n;
                }
            });
            let ids = |c: &notefx::Chain| c.all().iter().map(|d| d.id).collect::<Vec<u16>>();
            let before = ids(&chain);
            automation::rename_notes(l, &mut chain);
            let fx = l.sequence.as_mut().map(|q| &mut q.fx);
            let fx = fx.context("This belongs on a track with notes")?;
            if let Some(Which::Notes(i)) = old {
                let was = fx.get(i).context("This note effect is gone")?.clone();
                let first = &mut chain.0[0];
                (first.on, first.off) = (was.on, was.off);
                rename_effect(first, was.id);
            }
            moved.notes = before.into_iter().zip(ids(&chain)).collect();
            let id = chain.0[0].id;
            match (after, to) {
                (Some(Which::Notes(i)), _) => {
                    let end = fx.0.len();
                    match notefx::nest::locate(&mut fx.0, i) {
                        Some((list, at)) if old.is_some() => {
                            list.splice(at..=at, chain.0);
                        }
                        Some((list, at)) => {
                            list.splice(at + past..at + past, chain.0);
                        }
                        None => {
                            fx.0.splice(end..end, chain.0);
                        }
                    }
                }
                (_, Put::Inside(Which::Notes(i), _)) => {
                    let list = fx.get_mut(i).and_then(|d| d.inside_mut());
                    list.context("This effect holds no others")?.extend(chain.0);
                }
                _ => fx.0.extend(chain.0),
            }
            done.at = done.at.or(fx.place(id).map(Which::Notes));
        }
        // Plug-ins that change notes.
        if !self.players.is_empty() {
            let mut at = l.players.len();
            if let Some(Which::Player(i)) = old {
                let was = l.players.get(i).context("This plug-in is gone")?;
                self.players[0].on &= was.on || was.plugin.held;
                self.players[0].off = was.off;
                l.players.remove(i);
                at = i;
            }
            let ids = (0..self.players.len()).map(|k| (k as u16, (at + k) as u16));
            moved.players = ids.collect();
            done.at = done.at.or(Some(Which::Player(at)));
            l.players.splice(at..at, self.players.iter().cloned());
        }
        // The older chain.
        if !self.chain.is_empty() {
            let used = automation::device_ids(l);
            let mut next = used.iter().copied().max().unwrap_or(0);
            let named = l
                .modulation
                .list
                .iter()
                .flat_map(|m| &m.routes)
                .map(|r| &r.to);
            let swept = crate::session::launcher::sweeps::curves(&l.sweeps);
            let named = named.chain(l.curves.iter().chain(swept).map(|c| &c.param));
            for p in named {
                if let Param::Insert { device, .. } = p {
                    next = next.max(*device);
                }
            }
            let mut at = match after {
                Some(Which::Insert(i)) => (i + past).min(l.chain.len()),
                _ => l.chain.len(),
            };
            let mut new = self.chain.clone();
            let mut taken = None;
            if let Some(Which::Insert(i)) = old {
                let was = l.chain.get(i).context("This device is gone")?;
                (new[0].enabled, new[0].off) = (was.enabled, was.off);
                taken = Some(was.id);
                l.chain.remove(i);
                at = i;
            }
            for (k, d) in new.iter_mut().enumerate() {
                let id = match taken.filter(|id| k == 0 && *id != 0) {
                    Some(id) => id,
                    None => {
                        next = next.checked_add(1).context("Too many devices")?;
                        next
                    }
                };
                moved.inserts.push((d.id, id));
                d.id = id;
            }
            done.at = done.at.or(Some(Which::Insert(at)));
            l.chain.splice(at..at, new);
        }
        // The patch.
        if !self.modular.nodes.is_empty() {
            let there = !l.modular.nodes.is_empty();
            ensure!(
                !there || old == Some(Which::Patch),
                "This track has a patch already"
            );
            let most = l.modular.nodes.iter().map(|n| n.id).max().unwrap_or(0);
            let retired = l.modular.retired.max(most).max(self.modular.retired);
            let on = !there || l.modular.enabled;
            l.modular = self.modular.clone();
            l.modular.retired = retired;
            l.modular.enabled &= on;
            if old != Some(Which::Patch) {
                l.rest.patch = self.rest.patch;
            }
            moved.patch = true;
            done.at = done.at.or(Some(Which::Patch));
        }
        // Sound devices.
        if !self.sound.is_empty() {
            let first = l.sound.modules.len();
            let bare = l.sound.is_empty();
            if !bare && !self.sound.routes.is_empty() {
                done.lost
                    .push("the macros and modulation of the sound".into());
            }
            moved.modules = l.sound.append(&self.sound)?;
            moved.macros = bare;
            if bare {
                l.sound.enabled = true;
            }
            moved.own = moved.own.and_then(|id| new_of(&moved.modules, id));
            let mut id = l.sound.modules[first].id;
            if let Put::Inside(Which::Module(home), chain) = to {
                let new: Vec<_> = l.sound.modules.drain(first..).collect();
                let i = l.sound.index_of(home).context("This container is gone")?;
                let kind = l.sound.module(i).map(|m| m.kind);
                let layers = kind.is_some_and(sound::Kind::layered);
                let new = rig::layered(&l.sound, new, layers, &mut moved.plain);
                id = new[0].id;
                let list = l.sound.module_mut(i).and_then(|m| m.room(chain));
                list.context("This chain is gone")?.extend(new);
            } else if let Some(Which::Module(target)) = after {
                let new: Vec<_> = l.sound.modules.drain(first..).collect();
                let i = l.sound.index_of(target).context("This device is gone")?;
                let layers = l.sound.module(i).map(|m| m.kind) == Some(sound::Kind::Layer);
                let mut new = rig::layered(&l.sound, new, layers, &mut moved.plain);
                id = new[0].id;
                let (list, at) =
                    spot(&mut l.sound.modules, target).context("This device is gone")?;
                if old.is_some() {
                    let was = list.remove(at);
                    let head = &mut new[0];
                    head.off = was.off;
                    head.on = was.on && head.hosted.as_ref().is_none_or(|p| !p.held)
                        || head.on && was.hosted.as_ref().is_some_and(|p| p.held);
                    moved
                        .modules
                        .iter_mut()
                        .filter(|x| x.1 == id)
                        .for_each(|x| x.1 = target);
                    head.id = target;
                    let pages = l.sound.remotes.0.iter_mut();
                    let mut inner = vec![];
                    was.chains
                        .iter()
                        .flatten()
                        .for_each(|m| module_ids(m, &mut inner));
                    for p in pages {
                        if p.module == target {
                            // Pages of the old device.
                            p.module = u16::MAX;
                        } else if p.module == id {
                            p.module = target;
                            for s in p.slots.iter_mut().flatten() {
                                if let Param::Module { module, .. } | Param::Hosted { module, .. } =
                                    &mut s.param
                                {
                                    if *module == id {
                                        *module = target;
                                    }
                                }
                            }
                        }
                    }
                    l.sound
                        .remotes
                        .0
                        .retain(|p| p.module != u16::MAX && !inner.contains(&p.module));
                    let last = inner.into_iter().max().unwrap_or(0);
                    l.sound.retired = l.sound.retired.max(last).max(id);
                    list.splice(at..at, new);
                    id = target;
                    l.sound.prune();
                } else {
                    list.splice(at + past..at + past, new);
                }
            } else {
                let new: Vec<_> = l.sound.modules.drain(first..).collect();
                let new = rig::layered(&l.sound, new, false, &mut moved.plain);
                let at = if to == Put::Front { 0 } else { first };
                l.sound.modules.splice(at..at, new);
            }
            done.at = done.at.or(Some(Which::Module(id)));
        }
        // An effect in the track's own place.
        if let Some((p, on)) = self.plugin.take() {
            let was = l.plugin.is_none() || !l.bypass || l.plugin.as_ref().is_some_and(|p| p.held);
            if old != Some(Which::Plugin) {
                l.rest.plugin = self.rest.plugin;
            }
            (l.plugin, l.bypass) = (Some(p), !(on && was));
            done.at = done.at.or(Some(Which::Plugin));
        }
        Ok(())
    }
}
