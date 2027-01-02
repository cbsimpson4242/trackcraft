// SPDX-License-Identifier: GPL-3.0-or-later
//! Flexible mixer routing. `Routing` is the serializable set of buses,
//! `Channel` one track's place in it, and `Router` their prepared runtime.
//!
//! A bus is a group when tracks or other buses output to it and a return when
//! they send to it; it can be both. Outputs, sends and sidechain keys together
//! form an acyclic graph, so every key is heard sample for sample without a
//! block of delay, and playback and export agree. A `Router` allocates when it
//! is built, never while processing.
//!
//! Signal order for a track is source, plugin, sound, inserts, room, sidechain
//! dynamics, fader; for a bus it is inputs, effects, sidechain dynamics,
//! fader. "Pre" taps sit just before the fader. Mute silences every tap. Solo
//! silences what is not needed to hear the soloed channels, but never a key.
use super::{
    before::{self, Heard},
    automation::{self, crossing, follow, Curve, Line, Owner, Param, Visit, TICK},
    load::Costs,
    master,
    modulation::{
        self,
        run::{Engine, Tap},
        Modulators,
    },
    live, sound, trim, BLOCK,
};
use crate::audio::exact::Exact;
use crate::session::{Bpm, Rate, Section, Session};
use anyhow::{ensure, Context, Result};
pub use master::{Law, Master, Side};
use serde::{Deserialize, Serialize};
use std::{
    sync::atomic::{AtomicU32, Ordering::Relaxed},
    time::Instant,
};
use trackcraft_native::{
    dsp::pan_matrix,
    glide::{rounded, Glide},
    mixer::{BlockMixer, Controls},
    room::{Kernel, Room},
};

pub(super) mod align;
#[cfg(test)]
mod align_tests;
pub(super) mod beat;
mod edit;
mod given;
mod order;
pub mod ring;
pub(super) mod seam;
pub(super) mod shared;
use super::{
    cells::Row,
    plugins::Tap as Ear,
    rig::sends::{sent, To},
};
use align::Waits;
pub use edit::{Looked, Place, Watched};
use order::{sorted, Ids};

pub const MAX_BUSES: usize = 1024;
pub const MAX_SENDS: usize = 64;
pub const MAX_GAIN: f32 = 2.;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Output {
    #[default]
    Master,
    Bus(u16),
    /// Heard only through sends or as a sidechain key.
    Off,
    /// Straight to channels of the device, past the master.
    Port(super::io::Jack),
}
impl Output {
    fn valid(self) -> bool {
        match self {
            Output::Bus(id) => id != 0,
            Output::Port(jack) => jack.valid(),
            _ => true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Send {
    pub bus: u16,
    pub level: f32,
    pub pre: bool,
}

/// Tracks are identified by their `Channel::id`, which survives reordering.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Key {
    #[default]
    None,
    Track(u16),
    Bus(u16),
    /// An input of the audio device. Only for what has a source of its own.
    Input(super::io::Jack),
    /// What comes into the chain of devices that the listener is in. The same.
    Own,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    /// Turn down while the key is above the threshold.
    #[default]
    Compress,
    /// Turn down while the key is below the threshold.
    Gate,
    /// Turn down by a share that grows with the level of the key, from silence
    /// on. The ratio says how much, and there is no threshold.
    Duck,
}

/// Gain control driven by another channel. Does nothing without a key.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Dynamics {
    pub key: Key,
    pub pre: bool,
    pub mode: Mode,
    pub threshold_db: f32,
    pub ratio: f32,
    /// Most gain reduction that can be applied.
    pub range_db: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
}
impl Default for Dynamics {
    fn default() -> Self {
        Self {
            key: Key::None,
            pre: false,
            mode: Mode::Compress,
            threshold_db: -24.,
            ratio: 4.,
            range_db: 24.,
            attack_ms: 5.,
            release_ms: 120.,
        }
    }
}
impl Dynamics {
    // Range checks also reject NaN.
    pub fn valid(&self) -> bool {
        !matches!(
            self.key,
            Key::Track(0) | Key::Bus(0) | Key::Input(_) | Key::Own
        )
            && (-60. ..=0.).contains(&self.threshold_db)
            && (1. ..=20.).contains(&self.ratio)
            && (0. ..=60.).contains(&self.range_db)
            && (0.1..=200.).contains(&self.attack_ms)
            && (1. ..=2000.).contains(&self.release_ms)
    }
    /// Steady gain reduction in dB for a key level in dBFS.
    fn target(&self, level_db: f32) -> f32 {
        let over = level_db - self.threshold_db;
        match self.mode {
            Mode::Compress => over.max(0.) * (1. - 1. / self.ratio),
            Mode::Gate => (-over).max(0.) * (self.ratio - 1.),
            // See `duck`.
            Mode::Duck => 0.,
        }
        .min(self.range_db)
    }
    /// What is left of the sound while the level of the key is followed as `e`.
    fn duck(&self, e: f32) -> f32 {
        let least = match self.range_db < 60. {
            true => 10f32.xpowf(-self.range_db / 20.),
            false => 0.,
        };
        (1. / (1. + self.ratio * e)).max(least)
    }
}

fn valid_sends(sends: &[Send]) -> bool {
    sends.len() <= MAX_SENDS
        && sends.iter().enumerate().all(|(i, s)| {
            s.bus != 0
                && (0. ..=MAX_GAIN).contains(&s.level)
                && sends[..i].iter().all(|x| x.bus != s.bus)
        })
}

/// One track's routing. The default is the plain path to the master, along
/// with whatever the older numbered groups do to it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Channel {
    /// Zero until another channel uses this track as a sidechain key.
    pub id: u16,
    pub output: Output,
    pub sends: Vec<Send>,
    pub dynamics: Dynamics,
    /// Heard whatever else is soloed. Left out while off, as before it existed.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub safe: bool,
    /// Heard on the cue output.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub cue: bool,
    /// Side of the crossfader.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub side: Option<Side>,
}
impl Channel {
    pub fn valid(&self) -> bool {
        self.output.valid() && valid_sends(&self.sends) && self.dynamics.valid()
    }
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Bus {
    /// Unique and never zero.
    pub id: u16,
    pub name: String,
    pub output: Output,
    pub gain: f32,
    pub pan: f32,
    pub mute: bool,
    pub solo: bool,
    pub sends: Vec<Send>,
    pub effects: sound::Patch,
    pub dynamics: Dynamics,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub curves: Vec<Curve>,
    /// Modulators of the bus and of its effects.
    #[serde(skip_serializing_if = "Modulators::is_empty")]
    pub modulation: Modulators,
    /// Heard whatever else is soloed, as returns often need.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub safe: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub cue: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub side: Option<Side>,
    /// Deactivated.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub off: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub comment: String,
    /// What part of the music it carries.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stem: Option<crate::session::stemtypes::Type>,
    /// Automation clips in its slots.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sweeps: Vec<Option<crate::session::launcher::Sweep>>,
}
impl Default for Bus {
    fn default() -> Self {
        Self {
            id: 0,
            name: String::new(),
            output: Output::Master,
            gain: 1.,
            pan: 0.,
            mute: false,
            solo: false,
            sends: vec![],
            effects: Default::default(),
            dynamics: Default::default(),
            curves: vec![],
            modulation: Modulators::default(),
            safe: false,
            cue: false,
            side: None,
            off: false,
            comment: String::new(),
            stem: None,
            sweeps: vec![],
        }
    }
}
fn unused(id: &u16) -> bool {
    *id == 0
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Routing {
    pub buses: Vec<Bus>,
    /// Highest identifier of a removed bus. No new bus takes it, so curves
    /// of sends to the old one never reach a different bus.
    #[serde(skip_serializing_if = "unused")]
    pub retired: u16,
    /// The bus that everything on its way to the master goes through, or zero.
    /// Its effects are those of the whole mix.
    #[serde(skip_serializing_if = "unused")]
    pub main: u16,
    /// The crossfader, and how the cue is heard.
    #[serde(skip_serializing_if = "Master::is_default")]
    pub master: Master,
}
impl Routing {
    /// Bus references must resolve and must not loop. A sidechain key naming a
    /// track may outlive that track and is then ignored.
    pub fn valid(&self) -> bool {
        let ids = self.ids();
        let known = |id| ids.at(id).is_some();
        self.buses.len() <= MAX_BUSES
            && self.buses.iter().enumerate().all(|(i, b)| {
                b.id != 0
                    && ids.at(b.id) == Some(i)
                    && b.name.chars().count() <= 80
                    && crate::session::rest::fits(&b.comment)
                    && crate::session::stemtypes::fits(&b.stem)
                    && b.output.valid()
                    && match b.output {
                        Output::Bus(id) => known(id),
                        _ => true,
                    }
                    && match b.dynamics.key {
                        Key::Bus(id) => known(id),
                        _ => true,
                    }
                    && b.sends.iter().all(|s| known(s.bus))
                    && valid_sends(&b.sends)
                    && b.dynamics.valid()
                    && b.effects.valid()
                    && automation::valid(&b.curves)
                    && crate::session::launcher::sweeps::valid(&b.sweeps)
                    && b.modulation.valid()
                    && (0. ..=MAX_GAIN).contains(&b.gain)
                    && (-1. ..=1.).contains(&b.pan)
            })
            && (self.main == 0 || known(self.main))
            && self.master.valid()
            && plan(self, &[], &[], &[]).is_ok()
    }
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
    /// The bus for effects on the whole mix, made if there is none.
    pub fn whole_mix(&mut self) -> Result<u16> {
        if self.bus(self.main).is_none() {
            self.main = self.add("Mix")?;
        }
        Ok(self.main)
    }
    fn ids(&self) -> Ids {
        Ids::new(self.buses.iter().map(|b| b.id))
    }
    pub fn index(&self, id: u16) -> Option<usize> {
        self.buses.iter().position(|b| b.id == id)
    }
    pub fn bus(&self, id: u16) -> Option<&Bus> {
        self.buses.iter().find(|b| b.id == id)
    }
    /// Add an empty bus feeding the master. Returns its identifier.
    pub fn add(&mut self, name: &str) -> Result<u16> {
        ensure!(self.buses.len() < MAX_BUSES, "Up to {MAX_BUSES} buses");
        let ids = self.ids();
        let free = |id: &u16| ids.at(*id).is_none();
        let id = (self.retired.saturating_add(1)..=u16::MAX)
            .find(free)
            .or_else(|| (1..=u16::MAX).find(free))
            .unwrap();
        self.buses.push(Bus {
            id,
            name: name.chars().take(80).collect(),
            ..Bus::default()
        });
        Ok(id)
    }
}

/// Reject loops that only appear once tracks and buses are put together.
pub fn check(s: &Session) -> Result<()> {
    s.check_posts()?;
    let channels: Vec<_> = s.tracks.iter().map(|t| &t.lane.routing).collect();
    let plan = plan(&s.routing, &channels, &ears(s), &spouts(s));
    plan.map(|_| ()).map_err(|e| ring::named(e, s))
}
/// Where the layers of each track's instrument send to.
fn spouts(s: &Session) -> Vec<Vec<To>> {
    s.tracks.iter().map(|t| sent(&t.lane)).collect()
}
/// Everything that is part of what these channels sound like, by position with
/// the tracks first and the buses behind them: the channels themselves, what
/// leads there, and what their dynamics, devices, patches and modulators listen
/// to. Those of `raw` are only meant up to where their devices begin.
pub(super) fn upstream(s: &Session, full: &[usize], raw: &[usize]) -> Result<Vec<bool>> {
    use super::modulation::Kind;
    let channels: Vec<_> = s.tracks.iter().map(|t| &t.lane.routing).collect();
    let tracks = channels.len();
    let ids = Ids::new(channels.iter().map(|c| c.id));
    let track = |id: u16| ids.at(id);
    let (links, _) = plan(&s.routing, &channels, &ears(s), &spouts(s))?;
    let mut from = vec![vec![]; links.len()];
    for (k, l) in links.iter().enumerate() {
        if let Out::Node(to) = l.out {
            from[to].push(k);
        }
        l.sends.iter().for_each(|s| from[s.0].push(k));
    }
    let place = |tap: Ear| match tap.key {
        Key::Track(id) => track(id),
        Key::Bus(id) => s.routing.index(id).map(|k| tracks + k),
        _ => None,
    };
    let modulators = |i: usize| match i.checked_sub(tracks) {
        None => &s.tracks[i].lane.modulation.list,
        Some(b) => &s.routing.buses[b].modulation.list,
    };
    let whole = &s.routing.master.modulation.list;
    let mut found = vec![false; links.len()];
    let mut seen = vec![false; tracks];
    let mut todo: Vec<_> = full.iter().map(|&i| (i, true)).collect();
    todo.extend(raw.iter().map(|&i| (i, false)));
    while let Some((i, all)) = todo.pop() {
        let known = match all {
            true => &mut found[i],
            false => &mut seen[i],
        };
        if std::mem::replace(known, true) {
            continue;
        }
        let own = modulators(i).iter().filter(|m| m.on);
        let global = own.clone().any(|m| m.kind == Kind::Global);
        let own = own.chain(whole.iter().filter(|m| m.on && global));
        let own = own.map(|m| (track(m.key), m.ear().and_then(place)));
        let own = own.flat_map(|(notes, sound)| [notes, sound]);
        todo.extend(own.flatten().map(|k| (k, true)));
        if i < tracks {
            for lane in s.tracks[i].lane.lanes() {
                let patch = lane.modular.nodes.iter();
                let keys = patch.filter_map(|n| place(n.ear()?));
                todo.extend(keys.map(|k| (k, true)));
            }
            todo.extend(s.feeder(i).map(|f| (f.0, false)));
        }
        if !all {
            continue;
        }
        todo.extend(links[i].key.map(|k| (k, true)));
        todo.extend(links[i].ears.iter().map(|e| (e.1, true)));
        todo.extend(from[i].iter().map(|&k| (k, true)));
    }
    Ok(found)
}
/// Every way of a project, and the order in which its channels are worked out.
pub(super) type Net = (Vec<Links>, Vec<usize>);
pub(super) fn net(s: &Session) -> Result<Net> {
    let channels: Vec<_> = s.tracks.iter().map(|t| &t.lane.routing).collect();
    plan(&s.routing, &channels, &ears(s), &spouts(s))
}
/// For each channel, by position with the tracks first, those that its sound
/// reaches next: where it goes, where it is sent, and who waits for it as a key.
pub(super) fn followers((links, _): &Net) -> Vec<Vec<usize>> {
    let mut after = vec![vec![]; links.len()];
    for (i, needs) in needs(links).iter().enumerate() {
        needs.iter().for_each(|&n| after[n].push(i));
    }
    after
}
/// What the plug-ins of each track listen to.
fn ears(s: &Session) -> Vec<Vec<Ear>> {
    let all = s.tracks.iter();
    let of = |t: &crate::session::Track| {
        let lanes = t.lane.lanes().into_iter();
        lanes
            .flat_map(|l| crate::session::hosted::keys(&l.sound))
            .collect()
    };
    all.map(of).collect()
}

/// Remove a bus. Whatever fed it now feeds its former output.
pub fn remove_bus(s: &mut Session, id: u16) -> Result<()> {
    let at = s.routing.index(id).context("Choose a bus")?;
    let output = s.routing.buses.remove(at).output;
    s.routing.retired = s.routing.retired.max(id);
    if s.routing.main == id {
        s.routing.main = 0;
    }
    s.taps_mut(&mut |t| {
        if t.is_some_and(|t| t.key == Key::Bus(id)) {
            *t = None;
        }
    });
    let repair = |out: &mut Output, sends: &mut Vec<Send>, dynamics: &mut Dynamics| {
        if *out == Output::Bus(id) {
            *out = output;
        }
        sends.retain(|s| s.bus != id);
        if dynamics.key == Key::Bus(id) {
            dynamics.key = Key::None;
        }
    };
    for b in &mut s.routing.buses {
        repair(&mut b.output, &mut b.sends, &mut b.dynamics);
    }
    for t in &mut s.tracks {
        let c = &mut t.lane.routing;
        repair(&mut c.output, &mut c.sends, &mut c.dynamics);
        if t.lane.rig.is_some() {
            t.lane.lanes_mut(&mut |l| l.routing.sends.retain(|s| s.bus != id));
        }
    }
    Ok(())
}

/// The sidechain key for a track, giving the track an identity if needed.
pub fn track_key(s: &mut Session, track: usize) -> Result<Key> {
    let now = s.tracks.get(track).context("Choose a track")?;
    let mut id = now.lane.routing.id;
    let others = s.tracks.iter().enumerate().filter(|(i, _)| *i != track);
    let taken = Ids::new(others.map(|(_, t)| t.lane.routing.id));
    let taken = |id: u16| taken.at(id).is_some();
    if id == 0 || taken(id) {
        // Skip identities that removed tracks have left behind in keys, so a
        // stale key can never attach itself to a different track.
        let keys = s.tracks.iter().map(|t| t.lane.routing.dynamics.key);
        let keys = keys.chain(s.routing.buses.iter().map(|b| b.dynamics.key));
        let keys = Ids::new(keys.map(|k| if let Key::Track(id) = k { id } else { 0 }));
        let stale = |id| keys.at(id).is_some() || modulation::listened(s, id) || s.is_heard(id);
        id = (1..=u16::MAX)
            .find(|&id| !taken(id) && !stale(id))
            .context("No free track identity")?;
        s.tracks[track].lane.routing.id = id;
    }
    Ok(Key::Track(id))
}

/// Destination by node position: tracks first, then buses.
#[derive(Clone, Copy, PartialEq)]
enum Out {
    Master,
    Node(usize),
    Off,
    Port(super::io::Jack),
}
#[derive(Clone)]
pub(super) struct Links {
    out: Out,
    /// Destination, level and pre-fader tap. Behind its own sends come those of
    /// the layers in its instrument, whose levels are in what they bring.
    sends: Vec<(usize, f32, bool)>,
    /// The bus each of its own goes to.
    buses: Vec<u16>,
    /// What the others bring.
    spouts: Vec<To>,
    key: Option<usize>,
    /// What plug-ins listen to, and whether ahead of its fader.
    ears: Vec<(Ear, usize)>,
}

/// Resolve references and find an order in which every input and key of a
/// node is ready before the node itself. A track's reference to a missing bus
/// falls back to the master, or is ignored for a send or key.
fn plan(
    routing: &Routing,
    channels: &[&Channel],
    heard: &[Vec<Ear>],
    inner: &[Vec<To>],
) -> Result<(Vec<Links>, Vec<usize>)> {
    let first = channels.len();
    let (buses, tracks) = (routing.ids(), Ids::new(channels.iter().map(|c| c.id)));
    let node = |id| buses.at(id).map(|i| first + i);
    let source = |key: Key| match key {
        Key::None | Key::Input(_) | Key::Own => None,
        Key::Bus(id) => node(id),
        Key::Track(id) => tracks.at(id),
    };
    let master = node(routing.main).map_or(Out::Master, Out::Node);
    let link = |output: Output, sends: &[Send], d: &Dynamics, ears: &[Ear]| Links {
        ears: ears
            .iter()
            .filter_map(|e| Some((*e, source(e.key)?)))
            .collect(),
        out: match output {
            Output::Master => master,
            Output::Off => Out::Off,
            Output::Port(jack) => Out::Port(jack),
            Output::Bus(id) => node(id).map_or(master, Out::Node),
        },
        sends: sends
            .iter()
            .filter_map(|s| Some((node(s.bus)?, s.level, s.pre)))
            .collect(),
        buses: sends
            .iter()
            .map(|s| s.bus)
            .filter(|&bus| node(bus).is_some())
            .collect(),
        spouts: vec![],
        key: source(d.key),
    };
    let none = vec![];
    let ears = |i: usize| heard.get(i).unwrap_or(&none);
    let tracks = channels.iter().enumerate();
    let mut links: Vec<_> = tracks
        .map(|(i, c)| {
            let mut l = link(c.output, &c.sends, &c.dynamics, ears(i));
            for &to in inner.get(i).into_iter().flatten() {
                let bus = node(to.0);
                l.sends.extend(bus.map(|b| (b, 1., to.1)));
                l.spouts.extend(bus.map(|_| to));
            }
            l
        })
        .collect();
    links.extend(routing.buses.iter().map(|b| {
        let ears = crate::session::hosted::keys(&b.effects);
        let mut links = link(b.output, &b.sends, &b.dynamics, &ears);
        if b.id == routing.main && b.output == Output::Master {
            links.out = Out::Master;
        }
        links
    }));
    let needs = needs(&links);
    let order = sorted(&needs).ok_or_else(|| ring::Ring::find(&needs))?;
    Ok((links, order))
}
/// Who has to be worked out ahead of each.
fn needs(links: &[Links]) -> Vec<Vec<usize>> {
    let mut needs = vec![vec![]; links.len()];
    for (i, l) in links.iter().enumerate() {
        if let Out::Node(to) = l.out {
            needs[to].push(i);
        }
        for s in &l.sends {
            needs[s.0].push(i);
        }
        needs[i].extend(l.key);
        needs[i].extend(l.ears.iter().map(|e| e.1));
    }
    needs
}

/// Curves on a mixer strip.
struct Strip {
    volume: Line,
    pan: Line,
    mute: Option<Line>,
    /// How far open the strip is while mute moves, and how much of that is one
    /// frame.
    gate: Option<f32>,
    step: f32,
    room: Option<Hall>,
    /// Aligned with the node's sends.
    sends: Vec<Option<Line>>,
    response: Vec<Line>,
    /// Pan of `sides`, so that a resting pan costs nothing.
    side: f64,
    sides: [f64; 4],
}
/// The shared room of one track while the send to it moves.
struct Hall {
    send: Line,
    room: Room,
    wet: Vec<f32>,
}
impl Strip {
    fn new(
        links: &Links,
        c: Controls,
        lines: &mut Vec<Line>,
        kernel: &mut Option<Kern>,
        r: Rate,
    ) -> Self {
        let rest = |v: f64, min: f64, max: f64| ((v - min) / (max - min)) as f32;
        let mut find = |param: Param| {
            let at = lines.iter().position(|l| l.param == param)?;
            Some(lines.remove(at))
        };
        let volume = rest(c.volume, 0., 2.);
        let pan = rest(c.pan, -1., 1.);
        Self {
            volume: find(Param::Volume).unwrap_or_else(|| Line::fixed(Param::Volume, volume, r)),
            pan: find(Param::Balance).unwrap_or_else(|| Line::fixed(Param::Balance, pan, r)),
            mute: find(Param::Mute),
            gate: None,
            step: 1. / crossing(r) as f32,
            room: find(Param::Room).map(|send| Hall {
                send,
                room: Room::new(
                    kernel
                        .get_or_insert_with(|| Kernel::new(r.hz(), BLOCK))
                        .clone(),
                ),
                wet: vec![0.; BLOCK * 2],
            }),
            sends: {
                let own = links.buses.iter().map(|&b| find(Param::Send(b)));
                own.chain(links.spouts.iter().map(|_| None)).collect()
            },
            response: automation::take(lines, |p| matches!(p, Param::Sidechain(_))),
            side: f64::NAN,
            sides: [0.; 4],
        }
    }
    fn visit(&mut self, f: Visit) {
        self.fader(f);
        self.sends.iter_mut().flatten().for_each(&mut *f);
        self.response.iter_mut().for_each(f);
    }
    /// What acts ahead of the taps behind the fader.
    fn fader(&mut self, f: Visit) {
        f(&mut self.volume);
        f(&mut self.pan);
        self.mute.iter_mut().for_each(&mut *f);
        self.room.iter_mut().for_each(|r| f(&mut r.send));
    }
    fn matrix(&mut self, now: Now) -> [f32; 4] {
        let volume = read(&mut self.volume, now) as f64 * 2.;
        let pan = read(&mut self.pan, now) as f64 * 2. - 1.;
        if self.side != pan {
            self.side = pan;
            self.sides = pan_matrix(pan, 2);
        }
        self.sides.map(|x| (x * volume) as f32)
    }
    /// Close smoothly around mutes, ahead of every tap.
    fn mute(&mut self, now: Now) -> f32 {
        let Some(line) = &mut self.mute else {
            return 1.;
        };
        turn(line, now);
        let to = if line.hard(now.0) >= 0.5 { 0. } else { 1. };
        let step = self.step;
        let gate = self.gate.map_or(to, |g| g + (to - g).clamp(-step, step));
        self.gate = Some(gate);
        gate
    }
}
type Kern = std::sync::Arc<Kernel>;
/// A piece of the timeline inside one tempo section: where it starts, its
/// length, the section, and how far the performance is ahead of it.
pub(super) type Stretch = (u64, usize, Section, u64);
/// The pieces of one block.
type Spans<'a> = &'a [Stretch];
/// A timeline frame, and how far the performance is ahead of it.
#[derive(Clone, Copy)]
struct Now(u64, u64);
fn frames(spans: Spans<'_>) -> impl Iterator<Item = Now> + '_ {
    spans
        .iter()
        .flat_map(|&(at, n, _, shift)| (at..at + n as u64).map(move |at| Now(at, shift)))
}
/// Let a line know when the timeline has started over.
fn turn(line: &mut Line, now: Now) {
    line.enter(now.0 + now.1, now.1, &automation::Scene::Arrangement);
}
fn read(line: &mut Line, now: Now) -> f32 {
    turn(line, now);
    line.at(now.0)
}

struct Node {
    rate: Rate,
    /// Bus identifier, zero for a track.
    id: u16,
    strip: Option<Box<Strip>>,
    links: Links,
    /// Fader handled here. Otherwise the mixer has already applied it.
    fader: bool,
    /// Its instrument also plays on tracks of their own, so it keeps running
    /// while this one is silent, and mute is handled here as well.
    shared: bool,
    controls: Controls,
    /// Fader matrix at the end of the last block, for smooth live changes.
    gain: Option<[f32; 4]>,
    rack: Option<(sound::Patch, sound::Rack)>,
    dynamics: Dynamics,
    /// Current gain reduction in dB.
    reduction: f32,
    /// The level of the key, as one that ducks follows it.
    follows: f32,
    open: bool,
    open_sends: Vec<bool>,
    /// The same on their way from one block to the next, with the level of
    /// every send beside it. What goes to the output while that moves is kept
    /// in `leaving`.
    opens: Glide<1>,
    sent: Vec<[Glide<1>; 2]>,
    /// The number of the bus that each send goes to, whether it is taken ahead
    /// of the fader, and where several do that, which of them this is.
    goals: Vec<(u16, bool, usize)>,
    leaving: Vec<f32>,
    swings: bool,
    /// Never silenced by the solo of another.
    safe: bool,
    pre: Vec<f32>,
    post: Vec<f32>,
    /// What comes ahead of its devices, if someone listens to that.
    raw: Vec<f32>,
    /// What layers of its instrument send, in the order of `Links::spouts`.
    spouts: Vec<Vec<f32>>,
    /// How far open it is where a mute is handled here.
    shut: Glide<1>,
    level: [f32; 2],
    /// Deepest reduction in the last block, in dB.
    worst: f32,
    waits: Waits,
    /// The key of its dynamics, where that goes through devices first.
    given: Option<Box<given::Given>>,
    /// How far the performance was ahead when the rack was last told.
    shift: u64,
    /// Modulators of a bus. Those of a track work with its source.
    modulation: Option<Box<Engine>>,
    /// Deactivated: nothing is worked out, and every signal stays silent.
    asleep: bool,
    /// Another graph works it out. What those here hear of it comes from there:
    /// ahead of its devices, of its fader or behind it, a block late, and what
    /// goes to the output by itself.
    away: bool,
    past: [Vec<f32>; 3],
    ghost: Vec<f32>,
    /// Side of the crossfader, and the output behind it.
    side: Option<Side>,
    faded: Vec<f32>,
    /// Whether the bus is cued, how far open its tap is, and what it had.
    /// Tracks are tapped in the mixer.
    cued: bool,
    tap: f32,
    cue: Vec<f32>,
    /// Gains at the start and the end of the next block of a bus.
    veil: Option<[f32; 2]>,
    /// Closed for the mix of a bounce only. Whoever listens hears it as ever.
    apart: bool,
    /// What its dynamics did to the last block, for a bounce.
    gains: Option<Box<[f32; BLOCK]>>,
    /// The signal ahead of a mute that moves, if a bounce wants that.
    bare: Option<Vec<f32>>,
    /// The signal behind the fader and ahead of the trim, if a bounce wants
    /// that.
    plain: Option<Vec<f32>>,
    /// The trim of its stem type.
    trim: trim::Hold,
}
/// What the layers send behind the fader takes it as well, one frame at a time.
fn lead(spouts: &mut [Vec<f32>], taps: &[To], i: usize, m: [f32; 4]) {
    for (x, _) in spouts.iter_mut().zip(taps).filter(|x| !x.1 .1) {
        let [a, b] = [x[2 * i], x[2 * i + 1]];
        x[2 * i] = m[0] * a + m[1] * b;
        x[2 * i + 1] = m[2] * a + m[3] * b;
    }
}
/// Whether a send opens, closes or gets another level.
fn moving(sent: &[Glide<1>; 2]) -> bool {
    sent.iter().any(Glide::moving)
}
/// What it takes of the next frame.
fn along(sent: &mut [Glide<1>; 2]) -> f32 {
    let [open, level] = sent;
    (open.next()[0] * level.next()[0]) as f32
}
/// The gain of every frame on the way over one block, or over a part of one.
fn ramp([from, to]: [f32; 2], frames: usize) -> impl Iterator<Item = f32> {
    (1..=frames).map(move |i| rounded(from + (to - from) * i as f32 / frames as f32))
}
impl Node {
    /// Whether those who follow this track hear it.
    fn speaks(&self) -> bool {
        self.open || self.apart
    }
    /// Whether the output has something of it.
    fn goes(&self) -> bool {
        self.open || self.swings
    }
    /// What is given to the output, where the crossfader has been over it.
    fn given(&self) -> &[f32] {
        if self.swings {
            return &self.leaving;
        }
        self.whole()
    }
    fn whole(&self) -> &[f32] {
        match self.side {
            Some(_) => &self.faded,
            None => &self.post,
        }
    }
    /// What the cue hears of a bus: everything ahead of its fader and mute.
    fn listen_in(&mut self, frames: usize) {
        let to = if self.cued { 1. } else { 0. };
        let from = std::mem::replace(&mut self.tap, to);
        if from == 0. && to == 0. {
            self.cue[..frames * 2].fill(0.);
            return;
        }
        let pairs = self.cue.chunks_exact_mut(2).zip(self.pre.chunks_exact(2));
        for ((y, x), gain) in pairs.zip(ramp([from, to], frames)) {
            y[0] = x[0] * gain;
            y[1] = x[1] * gain;
        }
    }
    fn matrix(&self) -> [f32; 4] {
        pan_matrix(self.controls.pan, 2).map(|x| (x * self.controls.volume) as f32)
    }
    /// A track's signal from the mixer.
    fn load(&mut self, stem: &[f32], spans: Spans<'_>, frames: usize) {
        let stem = &stem[..frames * 2];
        self.pre[..frames * 2].copy_from_slice(stem);
        if self.given.is_some() {
            self.squeeze(spans, frames);
        }
        if self.fader {
            self.ahead(spans, frames);
            self.fade(spans, frames);
        } else {
            self.post[..frames * 2].copy_from_slice(stem);
        }
        self.hush(frames);
        self.waits.early[0].run(&mut self.pre[..frames * 2]);
        self.waits.early[1].run(&mut self.post[..frames * 2]);
    }
    /// The signal ahead of a track's devices, as late as what comes out of them.
    fn load_raw(&mut self, raw: &[f32]) {
        if !self.raw.is_empty() {
            let own = &mut self.raw[..raw.len()];
            own.copy_from_slice(raw);
            self.waits.raw.run(own);
        }
    }
    /// What layers of its instrument send to a bus, ahead of `load`.
    fn load_spout(&mut self, to: To, sound: &[f32]) {
        let at = self.links.spouts.iter().position(|t| *t == to);
        if let Some(own) = at.and_then(|k| self.spouts.get_mut(k)) {
            own[..sound.len()].copy_from_slice(sound);
        }
    }
    /// Mute what does not come through the mixer: a bus, a track that others
    /// play from, and what layers send.
    fn hush(&mut self, frames: usize) {
        self.shut.aim([if self.controls.mute { 0. } else { 1. }]);
        if self.shut.moving() || self.controls.mute {
            let own = self.id != 0 || self.shared;
            for i in 0..frames {
                let gain = self.shut.next()[0] as f32;
                let whole = [&mut self.pre, &mut self.post].into_iter().filter(|_| own);
                for x in whole.chain(&mut self.spouts) {
                    x[2 * i] *= gain;
                    x[2 * i + 1] *= gain;
                }
            }
        }
        for (own, wait) in self.spouts.iter_mut().zip(&mut self.waits.spouts) {
            wait.run(&mut own[..frames * 2]);
        }
    }
    /// What goes to the output while a solo opens or closes it.
    fn leave(&mut self, frames: usize) {
        self.opens.aim([if self.open { 1. } else { 0. }]);
        self.swings = self.opens.moving();
        if self.swings {
            let mut way = self.opens;
            let mut out = std::mem::take(&mut self.leaving);
            let pairs = out.chunks_exact_mut(2).zip(self.whole().chunks_exact(2));
            for (y, x) in pairs.take(frames) {
                let gain = way.next()[0] as f32;
                (y[0], y[1]) = (x[0] * gain, x[1] * gain);
            }
            (self.leaving, self.opens) = (out, way);
        }
    }
    /// Where send `s` goes in this block, which may be nowhere.
    fn sends(&mut self, s: usize) -> bool {
        let level = f64::from(self.links.sends[s].1);
        let [open, own] = &mut self.sent[s];
        open.aim([if self.open_sends[s] { 1. } else { 0. }]);
        own.aim([level]);
        open.open()
    }
    /// Those behind the fader.
    fn behind(&mut self) -> impl Iterator<Item = &mut Vec<f32>> {
        let taps = self.links.spouts.iter();
        let own = self.spouts.iter_mut().zip(taps).filter(|x| !x.1 .1);
        own.map(|x| x.0)
    }
    /// The signal of a send, by its place.
    fn tap(&self, s: usize, early: bool) -> &[f32] {
        match (s.checked_sub(self.links.buses.len()), early) {
            (Some(k), _) => &self.spouts[k],
            (_, true) => &self.pre,
            _ => &self.post,
        }
    }
    /// The signal that someone listens to.
    fn heard(&self, ear: Ear) -> &[f32] {
        match (ear.first, ear.pre) {
            (true, _) => &self.raw,
            (_, true) => &self.pre,
            _ => &self.post,
        }
    }
    /// What a plug-in here listens to on its own, by its place in the list, as
    /// late as the input of this bus is.
    fn listen(&mut self, e: usize, key: &[f32], frames: usize, desk: &mut Desk) {
        let heard = &mut desk.scratch[..frames * 2];
        heard.copy_from_slice(&key[..frames * 2]);
        if let Some(wait) = self.waits.ears.get_mut(e) {
            wait.run(heard);
        }
        if let Some((_, rack)) = &mut self.rack {
            let ear = self.links.ears[e].0;
            let found = rack.ears().position(|x| x == ear);
            if let Some(n) = found {
                rack.listen(n, heard);
            }
        }
    }
    /// Devices, dynamics and fader, once every input is there and the signal
    /// of the key is finished. What it feeds comes later.
    fn play(
        &mut self,
        key: Option<&[f32]>,
        spans: Spans<'_>,
        frames: usize,
        desk: &mut Desk,
        master: &master::Desk,
    ) {
        let n = self;
        // Only buses have an identifier.
        let bus = n.id != 0;
        if let Some(key) = key.filter(|_| bus) {
            // Devices that listen hear the key as late as their input.
            let heard = &mut desk.scratch[..frames * 2];
            heard.copy_from_slice(&key[..frames * 2]);
            n.waits.hear.run(heard);
            if let Some((_, rack)) = &mut n.rack {
                rack.hear(heard);
            }
        }
        if let Some(m) = &mut n.modulation {
            m.run_bus(spans);
            m.hear(Tap::Whole, &n.pre[..frames * 2]);
            m.hear(Tap::Came, &n.pre[..frames * 2]);
        }
        if bus && !n.raw.is_empty() {
            let raw = &mut n.raw[..frames * 2];
            raw.copy_from_slice(&n.pre[..frames * 2]);
            n.waits.raw.run(raw);
        }
        if let Some((_, rack)) = &mut n.rack {
            let mut rest = &mut n.pre[..frames * 2];
            for &(start, count, section, shift) in spans {
                if n.shift != shift {
                    n.shift = shift;
                    rack.visit(&mut |l| turn(l, Now(start, shift)));
                }
                let (chunk, tail) = std::mem::take(&mut rest).split_at_mut(count * 2);
                rack.section(section);
                rack.process(chunk, start);
                rest = tail;
            }
        }
        if let (Some(given), Some((_, rack)), true) = (&mut n.given, &mut n.rack, bus) {
            given.take_in(rack.take_strip_key(frames), &mut n.waits, frames);
        }
        // A track with a key from its own devices has done this by now.
        if let Some(key) = key.filter(|_| bus || n.given.is_none()) {
            n.detect(key, spans, frames, desk);
            let gains = &desk.gains[..frames];
            if let Some(kept) = &mut n.gains {
                kept[..frames].copy_from_slice(gains);
            }
            for (f, g) in n.pre.chunks_exact_mut(2).zip(gains) {
                f[0] *= g;
                f[1] *= g;
            }
            if !bus {
                for x in std::iter::once(&mut n.post).chain(&mut n.spouts) {
                    for (f, g) in x.chunks_exact_mut(2).zip(gains) {
                        f[0] *= g;
                        f[1] *= g;
                    }
                }
            }
            if let Some(given) = &n.given {
                given.show(&mut n.pre[..frames * 2]);
            }
        }
        if bus {
            if let Some(veil) = n.veil.take() {
                for (f, gain) in n.pre.chunks_exact_mut(2).zip(ramp(veil, frames)) {
                    f[0] *= gain;
                    f[1] *= gain;
                }
            }
            n.listen_in(frames);
            n.ahead(spans, frames);
            n.fade(spans, frames);
            n.hush(frames);
        }
        // Behind its own fader and all that moves it.
        for (x, to) in n.spouts.iter_mut().zip(&n.links.spouts) {
            if !to.1 {
                n.trim.pass(&master.trims, n.waits.own, x);
            }
        }
        if let Some(plain) = &mut n.plain {
            plain.copy_from_slice(&n.post);
        }
        n.trim.apply(&master.trims, n.waits.own, &mut n.post);
        n.level = [0.; 2];
        if n.open || n.open_sends.contains(&true) {
            for f in n.post[..frames * 2].chunks_exact(2) {
                n.level[0] = n.level[0].max(f[0].abs());
                n.level[1] = n.level[1].max(f[1].abs());
            }
        }
        if let Some(side) = n.side {
            let len = frames * 2;
            master.fade(side, n.waits.own, &n.post[..len], &mut n.faded[..len]);
        }
        n.leave(frames);
    }
    fn scale(&mut self, gains: &[f32; BLOCK]) {
        let by = |x: &mut [f32]| {
            for (f, g) in x.chunks_exact_mut(2).zip(gains) {
                f[0] *= g;
                f[1] *= g;
            }
        };
        by(&mut self.post);
        self.behind().for_each(|x| by(x));
    }
    /// Keep what stems and the master read, where that has to wait.
    fn print(&mut self, silence: &[f32], frames: usize) {
        if !self.waits.printed.is_empty() {
            let heard = match (self.goes(), self.swings, self.side) {
                (false, ..) => silence,
                (_, true, _) => &self.leaving,
                (.., None) => &self.post,
                (.., Some(_)) => &self.faded,
            };
            self.waits.printed.copy_from_slice(heard);
            self.waits.stem.run(&mut self.waits.printed[..frames * 2]);
        }
    }
    /// Fill the gains on the desk from the signal of the key.
    fn detect(&mut self, key: &[f32], spans: Spans<'_>, frames: usize, desk: &mut Desk) {
        let mut moving = self.strip.as_mut().map(|s| &mut s.response);
        let mut times = self::frames(spans);
        let mut d = self.dynamics;
        let mut reduction = self.reduction;
        let mut worst = 0f32;
        let rate = self.rate.f32();
        let pole = |ms: f32| 1. - (-1000. / (ms * rate)).xexp();
        // Worked out in full, as the least difference in a slow one adds up.
        let fine = |ms: f32| -(-1000. / (ms as f64 * rate as f64)).xexp_m1() as f32;
        // Attack is the reaction to a key, so it opens a gate.
        let poles = |d: &Dynamics| match d.mode {
            Mode::Compress => (pole(d.attack_ms), pole(d.release_ms)),
            Mode::Gate => (pole(d.release_ms), pole(d.attack_ms)),
            Mode::Duck => (fine(d.attack_ms), fine(d.release_ms)),
        };
        let (mut up, mut down) = poles(&d);
        let mut first = true;
        desk.scratch[..frames * 2].copy_from_slice(&key[..frames * 2]);
        self.waits.key.run(&mut desk.scratch[..frames * 2]);
        if let Some(given) = &self.given {
            desk.scratch[..frames * 2].copy_from_slice(&given.key()[..frames * 2]);
        }
        let key = desk.scratch[..frames * 2].chunks_exact(2);
        for (g, f) in desk.gains.iter_mut().zip(key) {
            if let Some(lines) = moving.as_mut().filter(|l| !l.is_empty()) {
                // The gain reduction has its own smoothing.
                let Now(at, shift) = times.next().unwrap_or(Now(0, 0));
                let first = std::mem::take(&mut first);
                if first || at.is_multiple_of(TICK) {
                    for l in lines.iter_mut() {
                        if let Param::Sidechain(r) = l.param {
                            turn(l, Now(at, shift));
                            let v = automation::response(r, l.at(at | (TICK - 1)));
                            *automation::response_mut(&mut d, r) = v;
                        }
                    }
                    (up, down) = poles(&d);
                }
            }
            if d.mode == Mode::Duck {
                let peak = f[0].abs().max(f[1].abs());
                let e = &mut self.follows;
                *e += if peak > *e { up } else { down } * (peak - *e);
                if *e < 1e-9 {
                    *e = 0.;
                }
                *g = d.duck(*e);
                worst = worst.max(-20. * g.xlog10());
                continue;
            }
            let peak = f[0].abs().max(f[1].abs()).max(1e-6);
            let target = d.target(20. * peak.xlog10());
            reduction += (target - reduction) * if target > reduction { up } else { down };
            if reduction < 1e-6 {
                reduction = 0.;
            }
            worst = worst.max(reduction);
            *g = 10f32.xpowf(-reduction / 20.);
        }
        self.reduction = reduction;
        self.worst = worst;
    }
    /// What moves ahead of the fader: mute, and the send to the room.
    fn ahead(&mut self, spans: Spans<'_>, count: usize) {
        let Some(strip) = &mut self.strip else {
            return;
        };
        let pre = &mut self.pre[..count * 2];
        if let Some(hall) = &mut strip.room {
            let wet = &mut hall.wet[..count * 2];
            wet.copy_from_slice(pre);
            for (w, at) in wet.chunks_exact_mut(2).zip(frames(spans)) {
                let level = read(&mut hall.send, at);
                w[0] *= level;
                w[1] *= level;
            }
            for (y, x) in pre.iter_mut().zip(&*wet) {
                *y -= x;
            }
            // Returns its input with the room added to it.
            hall.room.mix(wet, 1.);
            for (y, x) in pre.iter_mut().zip(&*wet) {
                *y += x;
            }
        }
        if let Some(bare) = &mut self.bare {
            bare[..count * 2].copy_from_slice(pre);
        }
        if strip.mute.is_some() {
            for (i, (f, at)) in pre.chunks_exact_mut(2).zip(frames(spans)).enumerate() {
                let gate = strip.mute(at);
                f[0] *= gate;
                f[1] *= gate;
                for x in &mut self.spouts {
                    x[2 * i] *= gate;
                    x[2 * i + 1] *= gate;
                }
            }
        }
    }
    fn fade(&mut self, spans: Spans<'_>, frames: usize) {
        if let Some(strip) = &mut self.strip {
            if !(strip.volume.still() && strip.pan.still()) {
                let times = self::frames(spans);
                let pairs = self
                    .post
                    .chunks_exact_mut(2)
                    .zip(self.pre.chunks_exact(2))
                    .take(frames);
                for (i, ((y, x), at)) in pairs.zip(times).enumerate() {
                    let m = strip.matrix(at);
                    y[0] = m[0] * x[0] + m[1] * x[1];
                    y[1] = m[2] * x[0] + m[3] * x[1];
                    lead(&mut self.spouts, &self.links.spouts, i, m);
                    self.gain = Some(m);
                }
                return;
            }
        }
        let to = self.matrix();
        let from = self.gain.replace(to).unwrap_or(to);
        for (i, (y, x)) in self
            .post
            .chunks_exact_mut(2)
            .zip(self.pre.chunks_exact(2))
            .take(frames)
            .enumerate()
        {
            let t = (i + 1) as f32 / frames as f32;
            let m = |k: usize| {
                if from[k] == to[k] {
                    to[k]
                } else {
                    from[k] + (to[k] - from[k]) * t
                }
            };
            y[0] = m(0) * x[0] + m(1) * x[1];
            y[1] = m(2) * x[0] + m(3) * x[1];
            if !self.spouts.is_empty() {
                let m = std::array::from_fn(m);
                lead(&mut self.spouts, &self.links.spouts, i, m);
            }
        }
    }
}

pub(super) struct Router {
    nodes: Vec<Node>,
    order: Vec<usize>,
    tracks: usize,
    /// Where each bus is among them.
    ids: Ids,
    silence: [f32; BLOCK * 2],
    /// How late each node takes its input.
    into: Vec<usize>,
    /// For steps shorter than a block.
    late: Vec<beat::Late>,
    keys: beat::Keys,
    /// Frames the mix is behind the cursor.
    pub lead: usize,
    /// Frames of that which nothing needs yet.
    pub spare: usize,
    /// It may be any number of them, and not only whole blocks.
    pub exact: bool,
    /// How late some buses take their input at least, by number.
    pub floor: Vec<(u16, usize)>,
    desk: Desk,
}
/// Room to work on one node.
struct Desk {
    gains: [f32; BLOCK],
    scratch: [f32; BLOCK * 2],
}
impl Desk {
    fn new() -> Self {
        Self {
            gains: [1.; BLOCK],
            scratch: [0.; BLOCK * 2],
        }
    }
}

impl Router {
    /// None when nothing uses flexible routing, leaving the original mixer
    /// path untouched.
    pub fn new(s: &Session, bpm: Bpm) -> Result<Option<Self>> {
        Self::wanted(s, bpm, false, None)
    }
    /// The same, or a router whether or not anything uses one. One `part` of a
    /// project always has one.
    pub fn wanted(
        s: &Session,
        bpm: Bpm,
        always: bool,
        part: Option<&live::Part>,
    ) -> Result<Option<Self>> {
        let always = always || part.is_some();
        ensure!(
            s.routing.valid() && s.tracks.iter().all(|t| t.lane.routing.valid()),
            "Invalid routing"
        );
        let channels: Vec<_> = s.tracks.iter().map(|t| &t.lane.routing).collect();
        let (links, order) = match part {
            Some(p) => p.links.clone(),
            None => plan(&s.routing, &channels, &ears(s), &spouts(s))?,
        };
        let tracks = channels.len();
        let mut lines: Vec<_> = (0..tracks)
            .map(Owner::Track)
            .chain(s.routing.buses.iter().map(|b| Owner::Bus(b.id)))
            .map(|owner| automation::lines(s, owner))
            .collect();
        let strips = |l: &Vec<Line>| l.iter().any(|l| l.param.strip());
        // Those who hear the block before have no say in the order.
        let mut loose = before::all(s);
        loose.extend(part.iter().flat_map(|p| p.taps()));
        if !always
            && s.routing.buses.is_empty()
            && !channels.iter().any(|c| c.safe || c.side.is_some())
            && !lines.iter().any(strips)
            && loose.is_empty()
            && links.iter().all(|l| {
                l.out == Out::Master && l.sends.is_empty() && l.key.is_none() && l.ears.is_empty()
            })
        {
            return Ok(None);
        }
        // Only tracks tapped before their fader, or with a moving one, need it
        // taken out of the mixer.
        let ahead = [Param::Volume, Param::Balance, Param::Mute, Param::Room];
        let mut early: Vec<_> = links
            .iter()
            .zip(&lines)
            .map(|(l, c)| {
                l.sends.iter().any(|s| s.2)
                    || !l.spouts.is_empty()
                    || c.iter().any(|c| ahead.contains(&c.param))
            })
            .collect();
        let mut kernel = None;
        let dynamics: Vec<_> = channels
            .iter()
            .map(|c| c.dynamics)
            .chain(s.routing.buses.iter().map(|b| b.dynamics))
            .collect();
        for (l, d) in links.iter().zip(&dynamics) {
            if let (Some(k), true) = (l.key, d.pre) {
                early[k] = true;
            }
            for (_, k) in l.ears.iter().filter(|(e, _)| e.pre) {
                early[*k] = true;
            }
        }
        // What a strip hears of its key comes ahead of the fader.
        let racks = s.tracks.iter().map(|t| &t.lane.sound);
        let racks = racks.chain(s.routing.buses.iter().map(|b| &b.effects));
        let given: Vec<_> = links
            .iter()
            .zip(racks)
            .map(|(l, r)| l.key.is_some() && r.strip_key().is_some())
            .collect();
        early.iter_mut().zip(&given).for_each(|(e, g)| *e |= g);
        let mut raw = vec![false; links.len()];
        for (_, k) in links.iter().flat_map(|l| &l.ears).filter(|e| e.0.first) {
            raw[*k] = true;
        }
        for (tap, k) in &loose {
            early[*k] |= tap.pre;
            raw[*k] |= tap.first;
        }
        let moment = trackcraft_native::mixer::moment(s.rate.hz());
        let mut nodes = Vec::with_capacity(links.len());
        let trims = trim::Parts::new(s);
        for (i, links) in links.into_iter().enumerate() {
            let bus = i.checked_sub(tracks).map(|b| &s.routing.buses[b]);
            let side = bus.map_or_else(|| channels[i].side, |b| b.side);
            let mut modulation = None;
            let (controls, rack) = if i < tracks {
                let l = &s.tracks[i].lane;
                (
                    Controls {
                        volume: l.volume,
                        pan: l.pan,
                        mute: l.mute,
                        solo: l.solo,
                    },
                    None,
                )
            } else {
                let b = &s.routing.buses[i - tracks];
                modulation = Engine::new(s, Owner::Bus(b.id), &mut lines[i]);
                let modules = |p: &Param| matches!(p, Param::Module { .. } | Param::Macro(_));
                let mut rack = sound::Rack::at(&b.effects, bpm, s.rate)?;
                rack.bind(automation::take(&mut lines[i], modules));
                rack.follow_near(modulation.iter().flat_map(|m| m.near()));
                (
                    Controls {
                        volume: b.gain as f64,
                        pan: b.pan as f64,
                        mute: b.mute,
                        solo: b.solo,
                    },
                    Some((b.effects.clone(), rack)),
                )
            };
            let own = &mut lines[i];
            let strip = strips(own)
                .then(|| Box::new(Strip::new(&links, controls, own, &mut kernel, s.rate)));
            nodes.push(Node {
                rate: s.rate,
                away: part.is_some_and(|p| !p.split.has(p.side, i)),
                past: Default::default(),
                ghost: vec![],
                strip,
                id: i.checked_sub(tracks).map_or(0, |b| s.routing.buses[b].id),
                open: true,
                safe: match i.checked_sub(tracks) {
                    Some(b) => s.routing.buses[b].safe,
                    None => channels[i].safe,
                },
                open_sends: vec![true; links.sends.len()],
                spouts: links.spouts.iter().map(|_| vec![0.; BLOCK * 2]).collect(),
                goals: (0..links.sends.len())
                    .map(|k| {
                        let to = |k: usize| (links.sends[k].0, links.sends[k].2);
                        let before = (0..k).filter(|o| to(*o) == to(k)).count();
                        let bus = to(k).0.checked_sub(tracks);
                        (bus.map_or(0, |b| s.routing.buses[b].id), to(k).1, before)
                    })
                    .collect(),
                shut: Glide::new(moment),
                opens: Glide::new(moment),
                sent: vec![[Glide::new(moment); 2]; links.sends.len()],
                leaving: vec![0.; BLOCK * 2],
                swings: false,
                links,
                fader: i >= tracks || early[i] || s.outs_of(i) > 0,
                shared: i < tracks && s.outs_of(i) > 0,
                controls,
                gain: None,
                rack,
                dynamics: dynamics[i],
                reduction: 0.,
                follows: 0.,
                pre: vec![0.; BLOCK * 2],
                post: vec![0.; BLOCK * 2],
                raw: vec![0.; if raw[i] { BLOCK * 2 } else { 0 }],
                level: [0.; 2],
                worst: 0.,
                waits: Waits::default(),
                given: given[i].then(|| Box::new(given::Given::new(i < tracks))),
                shift: 0,
                modulation,
                asleep: bus.map_or_else(|| s.tracks[i].lane.rest.track, |b| b.off),
                side,
                faded: vec![0.; side.map_or(0, |_| BLOCK * 2)],
                cued: bus.is_some_and(|b| b.cue),
                tap: 0.,
                cue: vec![0.; bus.map_or(0, |_| BLOCK * 2)],
                veil: None,
                apart: false,
                gains: None,
                bare: None,
                plain: None,
                trim: trims.hold(i),
            });
        }
        let mut router = Self {
            into: vec![0; nodes.len()],
            late: vec![],
            keys: Default::default(),
            nodes,
            order,
            tracks,
            ids: s.routing.ids(),
            silence: [0.; BLOCK * 2],
            lead: 0,
            spare: 0,
            exact: false,
            floor: vec![],
            desk: Desk::new(),
        };
        router.solo();
        Ok(Some(router))
    }

    /// Some node is later than the same one of a part, and not by a number of
    /// whole blocks.
    #[cfg(test)]
    pub fn shifted(&self, part: &Self) -> bool {
        let both = self.nodes.iter().zip(&part.nodes).filter(|(_, b)| !b.away);
        both.into_iter().any(|(a, b)| !a.waits.own.abs_diff(b.waits.own).is_multiple_of(BLOCK))
    }
    /// A bus that is cued and not in the mix is later than all of that.
    #[cfg(test)]
    pub fn cues_late(&self) -> bool {
        let buses = &self.nodes[self.tracks..];
        buses.iter().any(|n| n.cued && n.waits.own > self.lead)
    }
    /// Hand the mixer what it still does for each track: everything except
    /// solo, and the fader where this router needs the signal ahead of it.
    pub fn prepare(&self, mixer: &mut BlockMixer) {
        for (i, n) in self.nodes[..self.tracks].iter().enumerate() {
            mixer.set_controls(i, Self::strip(n));
        }
    }
    fn strip(n: &Node) -> Controls {
        let mut c = Controls {
            solo: false,
            ..n.controls
        };
        if n.fader {
            (c.volume, c.pan) = (1., 0.);
        }
        c.mute &= !n.shared;
        c
    }
    pub fn set_controls(&mut self, mixer: &mut BlockMixer, i: usize, c: Controls) {
        if i >= self.tracks {
            return;
        }
        let solo = self.nodes[i].controls.solo != c.solo;
        self.nodes[i].controls = c;
        if let Some(strip) = &mut self.nodes[i].strip {
            strip.volume.move_rest((c.volume / 2.) as f32);
            strip.pan.move_rest(((c.pan + 1.) / 2.) as f32);
        }
        mixer.set_controls(i, Self::strip(&self.nodes[i]));
        if solo {
            self.solo();
        }
    }

    /// Keep tails, envelopes and fader ramps across an edit where the same
    /// processor continues.
    /// The node of a bus.
    fn bus(&self, id: u16) -> Option<usize> {
        self.ids.at(id).map(|i| self.tracks + i)
    }
    /// The nodes that both have, here and there.
    fn known(&self, old: &Self) -> Vec<(usize, usize)> {
        let mut pairs: Vec<_> = (0..self.tracks.min(old.tracks)).map(|i| (i, i)).collect();
        for i in self.tracks..self.nodes.len() {
            pairs.extend(old.bus(self.nodes[i].id).map(|j| (i, j)));
        }
        pairs
    }
    /// End softly wherever `new` goes on at another moment.
    pub fn finish(&mut self, new: &mut Self, more: usize) -> bool {
        let mut any = false;
        for (i, j) in new.known(self) {
            let (old, new) = (&mut self.nodes[j], &mut new.nodes[i]);
            if new.away || old.away {
                continue;
            }
            any |= old.waits.finish(&mut new.waits, more);
            if let (Some(a), Some(b)) = (&mut new.rack, &mut old.rack) {
                any |= a.0 != b.0 && b.1.part(&a.1) | b.1.finish_pads(&mut a.1);
            }
        }
        any
    }
    #[cfg(test)]
    pub fn adopt(&mut self, old: &mut Self) {
        self.take_over(old, 0);
    }
    /// Go on with what is under way in `old`, while the whole mix is run `more`
    /// frames further ahead.
    pub fn take_over(&mut self, old: &mut Self, more: usize) {
        for (i, j) in self.known(old) {
            let (new, old) = (&mut self.nodes[i], &mut old.nodes[j]);
            if new.away || old.away {
                continue;
            }
            if new.links.key.is_some() && old.links.key.is_some() {
                new.reduction = old.reduction;
                new.follows = old.follows;
            }
            new.gain = old.gain;
            new.shut.follow(&old.shut);
            new.opens.follow(&old.opens);
            // A send is known by where it goes.
            for (k, goal) in new.goals.iter().enumerate() {
                match old.goals.iter().position(|o| o == goal) {
                    Some(j) => {
                        let pairs = new.sent[k].iter_mut().zip(&old.sent[j]);
                        pairs.for_each(|(new, old)| new.follow(old));
                    }
                    None => new.sent[k][0].hold([0.]),
                }
            }
            new.tap = old.tap;
            new.trim.follow(&old.trim);
            if let (Some(a), Some(b)) = (&mut new.modulation, &mut old.modulation) {
                a.adopt(b);
                let mut lines = vec![];
                b.visit(&mut |l| lines.push(std::mem::replace(l, l.blank())));
                a.visit(&mut |l| follow(l, &mut lines));
            }
            if let (Some(a), Some(b)) = (&mut new.rack, &mut old.rack) {
                if a.0 != b.0 {
                    a.1.follow_pads(&mut b.1);
                    a.1.keep_devices(&mut b.1, true);
                } else if !a.1.resume(&mut b.1) {
                    // A curve came or went.
                    a.1.keep_devices(&mut b.1, true);
                } else {
                    // The rack that goes on still speaks to the old followers.
                    for (id, ear) in new.modulation.iter().flat_map(|m| m.modules()) {
                        a.1.overhear(*id, ear);
                    }
                }
                new.shift = old.shift;
            }
            new.waits.adopt(&mut old.waits, more);
            if let (Some(a), Some(b)) = (&mut new.strip, &mut old.strip) {
                if a.mute.is_some() {
                    a.gate = b.gate;
                }
                if let (Some(a), Some(b)) = (&mut a.room, &mut b.room) {
                    std::mem::swap(&mut a.room, &mut b.room);
                }
                a.visit(&mut |new| b.visit(&mut |old| follow(new, [old])));
            }
        }
    }

    /// What goes on in the modulators is counted for another performance.
    pub(super) fn move_on(&mut self, anew: super::live::carry::Anew) {
        for m in self.nodes.iter_mut().filter_map(|n| n.modulation.as_mut()) {
            m.move_on(anew.was, anew.now);
        }
    }
    /// Work out which outputs and sends are heard while anything is soloed.
    fn solo(&mut self) {
        let any = self.nodes.iter().any(|n| n.controls.solo);
        let count = self.nodes.len();
        // Soloing a group solos what is in it, and a safe one keeps it.
        let within = |chosen: fn(&Node) -> bool| -> Vec<bool> {
            (0..count)
                .map(|mut i| loop {
                    if chosen(&self.nodes[i]) {
                        break true;
                    }
                    match self.nodes[i].links.out {
                        Out::Node(to) => i = to,
                        _ => break false,
                    }
                })
                .collect()
        };
        let heard = within(|n| n.controls.solo);
        let kept = within(|n| n.safe);
        // Leads to a soloed bus, so must be fed even if not heard directly.
        let mut wanted = heard.clone();
        for &i in self.order.iter().rev() {
            let l = &self.nodes[i].links;
            wanted[i] |=
                l.sends.iter().any(|s| wanted[s.0]) || matches!(l.out, Out::Node(to) if wanted[to]);
        }
        // Holds soloed signal, so must pass it on.
        let mut holds = heard;
        for (h, k) in holds.iter_mut().zip(kept) {
            *h |= k;
        }
        for &i in &self.order {
            let n = &mut self.nodes[i];
            n.open = !any || holds[i] || matches!(n.links.out, Out::Node(to) if wanted[to]);
            for (open, s) in n.open_sends.iter_mut().zip(&n.links.sends) {
                *open = !any || holds[i] || wanted[s.0];
            }
            if holds[i] {
                if let Out::Node(to) = n.links.out {
                    holds[to] = true;
                }
                for s in &n.links.sends {
                    holds[s.0] = true;
                }
            }
        }
    }

    /// Reach the lines of a track's strip, or of a bus.
    pub fn visit(&mut self, owner: Owner, f: Visit) {
        let node = match owner {
            Owner::Track(i) if i < self.tracks => &mut self.nodes[i],
            Owner::Track(_) | Owner::Clip(..) | Owner::Slot(..) => return,
            Owner::Bus(id) => match self.bus(id) {
                Some(i) => &mut self.nodes[i],
                None => return,
            },
        };
        if let Some(strip) = &mut node.strip {
            strip.visit(f);
        }
        if let Some((_, rack)) = &mut node.rack {
            rack.visit(f);
        }
        if let Some(m) = &mut node.modulation {
            m.visit(f);
        }
    }
    pub(super) fn engines(&mut self) -> impl Iterator<Item = &mut Box<Engine>> {
        self.nodes.iter_mut().filter_map(|n| n.modulation.as_mut())
    }
    pub(super) fn engine(&mut self, owner: Owner) -> Option<&mut Box<Engine>> {
        let Owner::Bus(id) = owner else { return None };
        let i = self.bus(id)?;
        self.nodes[i].modulation.as_mut()
    }
    /// Tie the lines of buses to their modulators.
    pub(super) fn tie(&mut self) {
        for i in self.tracks..self.nodes.len() {
            let Some(mut m) = self.nodes[i].modulation.take() else {
                continue;
            };
            let owner = Owner::Bus(self.nodes[i].id);
            let mut late = 0;
            self.visit(owner, &mut |l| late = l.late().max(late));
            m.reach(late);
            self.visit(owner, &mut |l| m.tie(l));
            if let Some((_, rack)) = &mut self.nodes[i].rack {
                m.modules()
                    .iter()
                    .for_each(|(id, ear)| rack.overhear(*id, ear));
            }
            self.nodes[i].modulation = Some(m);
        }
    }
    /// Let followers on buses hear what others played in the last block.
    pub(super) fn overhear(&mut self) {
        for i in self.tracks..self.nodes.len() {
            // Lent out, so that every node can be asked. Moves only.
            if let Some(mut m) = self.nodes[i].modulation.take() {
                m.feed(|h| self.aside(h));
                self.nodes[i].modulation = Some(m);
            }
        }
    }
    /// What someone who hears the block before hears of a node.
    pub(super) fn aside(&self, heard: Heard) -> &[f32] {
        if let Some(past) = self.past(heard) {
            return past;
        }
        match heard {
            Heard::Track(i) => self.track(i),
            Heard::Node(i, tap) => self.nodes[i].heard(tap),
        }
    }

    /// Take this block's track signals from the mixer.
    pub fn load(&mut self, mixer: &BlockMixer, spans: Spans<'_>, frames: usize) {
        let (tracks, buses) = self.nodes.split_at_mut(self.tracks);
        for (i, n) in tracks.iter_mut().enumerate().filter(|n| !n.1.asleep) {
            n.load(mixer.stem(i).unwrap(), spans, frames);
        }
        for n in buses {
            n.pre[..frames * 2].fill(0.);
        }
    }
    /// What came to a track's devices.
    pub fn load_raw(&mut self, i: usize, raw: &[f32]) {
        self.nodes[i].load_raw(raw);
    }
    /// The key of a track's dynamics behind devices of its own, ahead of `load`.
    pub fn load_given(&mut self, i: usize, given: [&[f32]; 2]) {
        self.nodes[i].load_given(given);
    }
    /// What layers of its instrument send, ahead of `load`.
    pub fn load_spout(&mut self, i: usize, to: To, sound: &[f32]) {
        self.nodes[i].load_spout(to, sound);
    }
    /// A track's post-fader signal as the older groups should see it.
    pub fn track(&self, i: usize) -> &[f32] {
        let n = &self.nodes[i];
        if n.speaks() {
            &n.post
        } else {
            &self.silence
        }
    }
    /// Apply the older group gain or ducking to a track.
    pub fn scale(&mut self, i: usize, gains: &[f32; BLOCK]) {
        self.nodes[i].scale(gains);
    }

    /// Run dynamics, buses and sends. `spans` are the timeline pieces of this
    /// block, each inside one tempo section.
    pub fn run(
        &mut self,
        master: &master::Desk,
        spans: Spans<'_>,
        frames: usize,
        costs: Option<&Costs>,
    ) {
        for at in 0..self.order.len() {
            let i = self.order[at];
            let n = &mut self.nodes[i];
            if n.asleep {
                // Others have sent to it, which nobody may hear from here.
                n.pre[..frames * 2].fill(0.);
                continue;
            }
            let began = costs.map(|_| Instant::now());
            if i >= self.tracks {
                for e in 0..self.nodes[i].links.ears.len() {
                    let (ear, k) = self.nodes[i].links.ears[e];
                    let pair = self.nodes.get_disjoint_mut([i, k]);
                    let [n, key] = pair.expect("no node listens to itself");
                    n.listen(e, key.heard(ear), frames, &mut self.desk);
                }
            }
            match self.nodes[i].links.key {
                None => self.nodes[i].play(None, spans, frames, &mut self.desk, master),
                Some(k) => {
                    let pair = self.nodes.get_disjoint_mut([i, k]);
                    let [n, key] = pair.expect("no node listens to itself");
                    let key = if n.dynamics.pre { &key.pre } else { &key.post };
                    n.play(Some(key), spans, frames, &mut self.desk, master);
                }
            }
            self.feed(i, spans, frames);
            self.nodes[i].print(&self.silence, frames);
            if let Some((costs, began)) = costs.zip(began) {
                costs.add(i, began);
            }
        }
    }
    /// The plug-ins on buses.
    pub fn hosts(&mut self) -> impl Iterator<Item = &mut super::plugins::Host> {
        let racks = self.nodes.iter_mut().filter_map(|n| n.rack.as_mut());
        racks.flat_map(|r| r.1.hosts())
    }
    /// What kept a plug-in on a bus from working, in a mix that insists on it.
    pub fn trouble(&mut self) -> Result<()> {
        let racks = self.nodes.iter_mut().filter_map(|n| n.rack.as_mut());
        for (_, rack) in racks {
            rack.trouble()?;
        }
        Ok(())
    }
    fn feed(&mut self, i: usize, spans: Spans<'_>, frames: usize) {
        if !self.nodes[i].waits.printed.is_empty() {
            return self.feed_late(i, spans, frames);
        }
        // Lend the buffers out so another node can be written. Moves only.
        let pre = std::mem::take(&mut self.nodes[i].pre);
        let post = std::mem::take(&mut self.nodes[i].post);
        let spouts = std::mem::take(&mut self.nodes[i].spouts);
        let own = self.nodes[i].links.buses.len();
        if let (Out::Node(to), true) = (self.nodes[i].links.out, self.nodes[i].goes()) {
            let pair = self.nodes.get_disjoint_mut([i, to]);
            let [n, to] = pair.expect("no node feeds itself");
            let given = match (n.swings, n.side) {
                (true, _) => &n.leaving,
                (_, Some(_)) => &n.faded,
                _ => &post,
            };
            for (y, x) in to.pre.iter_mut().zip(&given[..frames * 2]) {
                *y += x;
            }
        }
        for s in 0..self.nodes[i].links.sends.len() {
            if !self.nodes[i].sends(s) {
                continue;
            }
            let (to, level, early) = self.nodes[i].links.sends[s];
            let tap = match (s.checked_sub(own), early) {
                (Some(k), _) => &spouts[k],
                (_, true) => &pre,
                _ => &post,
            };
            // Lent out for the same reason.
            let mut strip = self.nodes[i].strip.take();
            let line = strip.as_mut().and_then(|x| x.sends[s].as_mut());
            if let Some(line) = line.filter(|l| !l.still()) {
                let pair = self.nodes.get_disjoint_mut([i, to]);
                let [n, to] = pair.expect("no node feeds itself");
                let pairs = to
                    .pre
                    .chunks_exact_mut(2)
                    .zip(tap[..frames * 2].chunks_exact(2));
                let [open, _] = &mut n.sent[s];
                for ((y, x), at) in pairs.zip(self::frames(spans)) {
                    let level = read(line, at) * MAX_GAIN * open.next()[0] as f32;
                    y[0] += x[0] * level;
                    y[1] += x[1] * level;
                }
                self.nodes[i].strip = strip;
                continue;
            }
            self.nodes[i].strip = strip;
            if moving(&self.nodes[i].sent[s]) {
                let pair = self.nodes.get_disjoint_mut([i, to]);
                let [n, to] = pair.expect("no node feeds itself");
                let pairs = to.pre.chunks_exact_mut(2).zip(tap.chunks_exact(2));
                for (y, x) in pairs.take(frames) {
                    let level = along(&mut n.sent[s]);
                    y[0] += x[0] * level;
                    y[1] += x[1] * level;
                }
                continue;
            }
            for (y, x) in self.nodes[to].pre.iter_mut().zip(&tap[..frames * 2]) {
                *y += x * level;
            }
        }
        self.nodes[i].pre = pre;
        self.nodes[i].post = post;
        self.nodes[i].spouts = spouts;
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }
    /// Is this node one of the parts whose sum is the master?
    pub fn direct(&self, i: usize) -> bool {
        self.nodes[i].links.out == Out::Master
    }
    /// The channels of the device that a node plays to by itself.
    pub fn port(&self, i: usize) -> Option<super::io::Jack> {
        match self.nodes[i].links.out {
            Out::Port(jack) => Some(jack),
            _ => None,
        }
    }
    /// Go to the devices of every bus.
    pub(super) fn racks(&mut self, f: &mut dyn FnMut(Owner, &mut super::sound::Rack)) {
        for n in &mut self.nodes {
            let owner = Owner::Bus(n.id);
            n.rack.iter_mut().for_each(|r| f(owner, &mut r.1));
        }
    }
    /// Connect hardware on buses.
    pub(super) fn plug(&mut self, bay: &super::io::bay::Bay, lead: usize) {
        for n in &mut self.nodes {
            let owner = Owner::Bus(n.id);
            let way = crate::session::rig::Way::default();
            n.rack
                .iter_mut()
                .for_each(|r| r.1.plug(owner, way, bay, lead));
            if let Some(m) = &mut n.modulation {
                m.plug(owner, way, bay);
            }
        }
    }
    /// What the node passes to its output: silence when soloed away.
    pub fn stem(&self, i: usize) -> &[f32] {
        let n = &self.nodes[i];
        if n.away {
            // Where another one has it all, this one has none of it.
            return match n.ghost.is_empty() {
                true => &self.silence,
                false => &n.ghost,
            };
        }
        match (n.waits.printed.is_empty(), n.goes()) {
            (false, _) => &n.waits.printed,
            (true, true) => n.given(),
            (true, false) => &self.silence,
        }
    }
    /// Let only some channels reach the mix, with what they send to, while
    /// every key and follower hears all of them.
    pub fn only(&mut self, keep: &[usize]) {
        for (i, n) in self.nodes.iter_mut().enumerate() {
            n.controls.solo = keep.contains(&i);
            (n.safe, n.apart) = (false, true);
        }
        self.solo();
    }
    /// Keep what the dynamics of a node do, if they have a key.
    pub fn listen(&mut self, i: usize) {
        let n = &mut self.nodes[i];
        n.gains = n.links.key.map(|_| Box::new([1.; BLOCK]));
    }
    pub fn gains(&self, i: usize) -> Option<&[f32; BLOCK]> {
        self.nodes[i].gains.as_deref()
    }
    /// Keep what a bus has ahead of a mute that moves, which belongs to its
    /// strip.
    pub fn lay_bare(&mut self, i: usize) {
        let n = &mut self.nodes[i];
        let moves = n.strip.as_ref().is_some_and(|s| s.mute.is_some());
        n.bare = moves.then(|| vec![0.; n.pre.len()]);
    }
    /// A bus behind its devices and ahead of its fader, in this block.
    pub fn bare(&self, i: usize) -> &[f32] {
        let n = &self.nodes[i];
        n.bare.as_deref().unwrap_or(&n.pre)
    }
    /// Whether a node is turned down by the trim of this type itself, and not
    /// only by what comes into it.
    pub(super) fn trimmed(&self, i: usize, of: &crate::session::stemtypes::Type) -> bool {
        self.nodes[i].trim.is(of)
    }
    /// Keep what a node has ahead of that.
    pub fn lay_plain(&mut self, i: usize) {
        let n = &mut self.nodes[i];
        n.plain = Some(vec![0.; n.post.len()]);
    }
    /// It in this block, silent if the node is not heard.
    pub fn plain(&self, i: usize) -> &[f32] {
        let n = &self.nodes[i];
        let heard = n.plain.as_deref().filter(|_| n.open);
        heard.unwrap_or(&self.silence)
    }
    /// Frames that a node is behind the cursor, and how many of them it waits
    /// on its way from the mixer.
    pub fn late(&self, i: usize) -> (usize, usize) {
        let w = &self.nodes[i].waits;
        (w.own, w.early[0].frames())
    }
    /// Whether a node is one of the parts that leave the whole: in the main mix,
    /// or on an output of its own.
    pub fn meets(&self, i: usize, main: u16) -> bool {
        let is_main = |k: usize| main != 0 && self.nodes[k].id == main;
        match self.nodes[i].links.out {
            Out::Master => !is_main(i),
            Out::Node(to) => is_main(to),
            Out::Off => false,
            // It leaves the computer on its own, next to the main mix.
            Out::Port(_) => true,
        }
    }
    pub fn asleep(&self, i: usize) -> bool {
        self.nodes[i].asleep
    }
    /// Add up everything that is cued, in step with the finished mix.
    pub fn cued(&mut self, mixer: &BlockMixer, out: &mut [super::Frame], frames: usize) {
        for (i, n) in self.nodes.iter_mut().enumerate() {
            let late = n.waits.cue.frames() > 0;
            let own = match i < self.tracks {
                true => mixer.cue(i),
                false => Some(&n.cue[..frames * 2]),
            };
            if !late {
                super::graph::add(out, own.unwrap_or(&[]));
                continue;
            }
            // Runs on, so that nothing old waits in it.
            let heard = &mut self.desk.scratch[..frames * 2];
            match own {
                Some(own) => heard.copy_from_slice(own),
                None => heard.fill(0.),
            }
            n.waits.cue.run(heard);
            super::graph::add(out, heard);
        }
    }
    /// Cue a bus or not, by its identifier.
    pub fn cue(&mut self, id: u16, on: bool) {
        if let Some(i) = self.bus(id) {
            self.nodes[i].cued = on;
        }
    }
    /// Take the next block of a bus from one gain to another, and what its
    /// devices hear in so many frames.
    pub fn veil(&mut self, id: u16, gains: [f32; 2], frames: usize) {
        if let Some(i) = self.bus(id) {
            let n = &mut self.nodes[i];
            n.veil = Some(gains);
            if let Some((_, rack)) = &mut n.rack {
                rack.brim(Some((gains, frames)));
            }
        }
    }
    /// The block is over, whoever had nothing to do in it.
    pub fn unveil(&mut self) {
        for n in &mut self.nodes {
            n.veil = None;
            if let Some((_, rack)) = &mut n.rack {
                rack.brim(None);
            }
        }
    }
    pub fn level(&self, i: usize) -> [f32; 2] {
        self.nodes[i].level
    }
    /// For the meter of its stem type: which that is, how late the strip is, and
    /// what it plays.
    pub(super) fn member(&self, i: usize) -> Option<(usize, usize, &[f32])> {
        let n = &self.nodes[i];
        let of = n.trim.of()?;
        (n.open && !n.asleep).then(|| (of, n.waits.own, n.given()))
    }
    pub fn reduction(&self, i: usize) -> f32 {
        self.nodes[i].worst
    }
    pub fn tracks(&self) -> usize {
        self.tracks
    }
    /// How late each bus takes its input, by its number.
    pub fn inputs(&self) -> impl Iterator<Item = (u16, usize)> + '_ {
        let all = self.nodes.iter().zip(&self.into).skip(self.tracks);
        all.map(|(n, late)| (n.id, *late))
    }
    /// Whether a bus is played in another part of the project.
    pub(super) fn gone(&self, id: u16) -> bool {
        self.bus(id).is_some_and(|i| self.away(i))
    }
    /// The same for any node.
    pub fn away(&self, i: usize) -> bool {
        self.nodes.get(i).is_some_and(|n| n.away)
    }
}

/// Levels published by the playback worker with a steady fall, so readers of
/// any frame rate see the same meter and never consume it.
pub struct Meters {
    buses: Row<[AtomicU32; 3]>,
    tracks: Row<AtomicU32>,
}
impl Meters {
    pub fn new(tracks: usize, buses: usize) -> Self {
        Self {
            buses: Row::new(buses, MAX_BUSES),
            tracks: Row::new(tracks, tracks),
        }
    }
    /// Another graph is about to have this many.
    pub(super) fn grow(&self, buses: usize) {
        self.buses.grow(buses);
    }
    fn hold(cell: &AtomicU32, value: f32, fall: f32) {
        let held = f32::from_bits(cell.load(Relaxed)) * fall;
        let next = if held < 1e-5 { value } else { value.max(held) };
        cell.store(next.to_bits(), Relaxed);
    }
    /// After so many frames. What another part of the project plays is told
    /// over there.
    pub(super) fn publish(&self, router: Option<&Router>, rate: Rate, frames: usize) {
        let fall = (-(frames as f32) / (rate.f32() * 0.25)).xexp();
        let tracks = router.map_or(0, Router::tracks);
        let away = |i: usize| router.is_some_and(|r| r.away(i));
        for (i, cell) in self.tracks.iter().enumerate().filter(|x| !away(x.0)) {
            let on = router.filter(|_| i < tracks);
            Self::hold(cell, on.map_or(0., |r| r.reduction(i)), fall);
        }
        let buses = self.buses.iter().enumerate();
        for (i, cells) in buses.filter(|x| !away(tracks + x.0)) {
            let on = router.filter(|r| tracks + i < r.len());
            let [l, r] = on.map_or([0.; 2], |r| r.level(tracks + i));
            let gr = on.map_or(0., |r| r.reduction(tracks + i));
            for (cell, v) in cells.iter().zip([l, r, gr]) {
                Self::hold(cell, v, fall);
            }
        }
    }
    /// Left peak, right peak and gain reduction in dB, by bus position.
    pub fn bus(&self, i: usize) -> [f32; 3] {
        self.buses.get(i).map_or([0.; 3], |b| {
            [0, 1, 2].map(|k| f32::from_bits(b[k].load(Relaxed)))
        })
    }
    /// Sidechain gain reduction of a track in dB.
    pub fn track(&self, i: usize) -> f32 {
        self.tracks
            .get(i)
            .map_or(0., |t| f32::from_bits(t.load(Relaxed)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{export, Graph};
    use hound::{WavReader, WavWriter};
    use std::{collections::BTreeMap, path::Path};
    use tempfile::tempdir;

    const LEN: usize = 6000;

    /// Three tracks at constant, exactly representable levels.
    fn fixture() -> Result<Session> {
        let dir = tempdir()?;
        let mut s = Session {
            master: 1.,
            ..Session::default()
        };
        for (i, level) in [0.5, 0.25, 0.125].into_iter().enumerate() {
            let path = dir.path().join(format!("{i}.wav"));
            let mut wav = WavWriter::create(&path, crate::session::spec())?;
            for _ in 0..LEN {
                wav.write_sample(level)?;
                wav.write_sample(-level / 2.)?;
            }
            wav.finalize()?;
            let mut t = crate::session::import(&path)?;
            t.lane.volume = 1.;
            s.tracks.push(t);
        }
        Ok(s)
    }
    fn render(s: &Session) -> Result<Vec<[f32; 2]>> {
        let mut graph = Graph::new(s, 0, false)?;
        let mut out = vec![];
        let mut block = [[0.; 2]; BLOCK];
        loop {
            let n = graph.block(&mut block)?;
            if n == 0 {
                return Ok(out);
            }
            out.extend(&block[..n]);
        }
    }
    fn send(bus: u16, level: f32, pre: bool) -> Send {
        Send { bus, level, pre }
    }
    /// The whole render is one constant left level.
    fn level(s: &Session) -> Result<f32> {
        let out = render(s)?;
        assert_eq!(out.len(), LEN);
        assert!(
            out.iter().all(|f| (f[0] - out[0][0]).abs() < 1e-6),
            "not constant"
        );
        Ok(out[0][0])
    }
    fn near(a: f32, b: f32) {
        assert!((a - b).abs() < 1e-6, "{a} is not {b}");
    }

    #[test]
    fn unused_routing_leaves_the_legacy_render_bit_exact() -> Result<()> {
        let mut s = fixture()?;
        s.master = 0.57;
        s.bus_gain = 0.64;
        s.tracks[0].lane.bus = true;
        s.tracks[0].lane.pan = 0.3;
        s.tracks[1].lane.duck = true;
        s.tracks[1].lane.send = 0.2;
        s.tracks[2].lane.volume = 0.71;
        let before = render(&s)?;
        assert!(Router::new(&s, 120.into())?.is_none());
        s.tracks[2].lane.routing.id = 9;
        assert!(Router::new(&s, 120.into())?.is_none());
        // An idle bus runs the new path without moving a single sample.
        s.routing.add("Idle")?;
        assert!(Router::new(&s, 120.into())?.is_some());
        assert_eq!(before, render(&s)?);
        s.tracks[1].lane.solo = true;
        let solo = render(&s)?;
        s.routing.buses.clear();
        assert_eq!(solo, render(&s)?);
        Ok(())
    }

    #[test]
    fn nested_groups_multiply_and_off_is_silent() -> Result<()> {
        let mut s = fixture()?;
        let outer = s.routing.add("Outer")?;
        let inner = s.routing.add("Inner")?;
        s.routing.buses[0].gain = 0.5;
        s.routing.buses[1].gain = 0.25;
        s.routing.buses[1].output = Output::Bus(outer);
        s.tracks[0].lane.routing.output = Output::Bus(inner);
        s.tracks[1].lane.routing.output = Output::Bus(outer);
        near(level(&s)?, 0.5 * 0.125 + 0.25 * 0.5 + 0.125);
        s.tracks[2].lane.routing.output = Output::Off;
        near(level(&s)?, 0.0625 + 0.125);
        s.routing.buses[1].mute = true;
        near(level(&s)?, 0.125);
        s.routing.buses[0].pan = 1.;
        assert!(render(&s)?.iter().all(|f| f[0].abs() < 1e-6));
        Ok(())
    }

    #[test]
    fn sends_tap_before_or_after_the_fader() -> Result<()> {
        let mut s = fixture()?;
        s.tracks.truncate(1);
        let first = s.routing.add("Return")?;
        let second = s.routing.add("Second")?;
        s.tracks[0].lane.volume = 0.5;
        s.tracks[0].lane.routing.sends = vec![send(first, 0.5, false)];
        near(level(&s)?, 0.25 + 0.125);
        s.tracks[0].lane.routing.sends[0].pre = true;
        near(level(&s)?, 0.25 + 0.25);
        s.tracks[0].lane.volume = 0.;
        near(level(&s)?, 0.25);
        // A return can feed another return, also ahead of its own fader.
        s.routing.buses[0].gain = 0.;
        s.routing.buses[0].sends = vec![send(second, 2., true)];
        near(level(&s)?, 0.5);
        s.tracks[0].lane.mute = true;
        near(level(&s)?, 0.);
        Ok(())
    }

    #[test]
    fn solo_keeps_the_path_and_the_sends_of_what_is_soloed() -> Result<()> {
        let mut s = fixture()?;
        let group = s.routing.add("Group")?;
        let verb = s.routing.add("Return")?;
        for t in &mut s.tracks[..2] {
            t.lane.routing.output = Output::Bus(group);
        }
        s.tracks[0].lane.routing.sends = vec![send(verb, 0.5, false)];
        s.tracks[2].lane.routing.sends = vec![send(verb, 1., false)];
        near(level(&s)?, 0.75 + 0.25 + 0.125 + 0.125);
        s.tracks[0].lane.solo = true;
        near(level(&s)?, 0.5 + 0.25);
        s.tracks[0].lane.solo = false;
        s.routing.buses[0].solo = true;
        near(level(&s)?, 0.75 + 0.25);
        s.routing.buses[0].solo = false;
        s.routing.buses[1].solo = true;
        near(level(&s)?, 0.25 + 0.125);
        Ok(())
    }

    #[test]
    fn safe_strips_are_heard_through_the_solo_of_others() -> Result<()> {
        let mut s = fixture()?;
        let group = s.routing.add("Group")?;
        let verb = s.routing.add("Return")?;
        for t in &mut s.tracks[..2] {
            t.lane.routing.output = Output::Bus(group);
        }
        s.tracks[0].lane.routing.sends = vec![send(verb, 0.5, false)];
        s.tracks[2].lane.routing.sends = vec![send(verb, 1., false)];
        let all = level(&s)?;
        s.tracks[1].lane.routing.safe = true;
        near(level(&s)?, all);
        s.tracks[2].lane.solo = true;
        near(level(&s)?, 0.125 + 0.125 + 0.25);
        s.tracks[1].lane.mute = true;
        near(level(&s)?, 0.125 + 0.125);
        s.tracks[1].lane.mute = false;
        s.tracks[1].lane.routing.safe = false;
        // A safe group keeps what is in it, with its sends.
        s.routing.buses[0].safe = true;
        near(level(&s)?, 0.125 + 0.125 + 0.75 + 0.25);
        s.routing.buses[0].safe = false;
        // A safe return still only gets what is heard.
        s.routing.buses[1].safe = true;
        near(level(&s)?, 0.125 + 0.125);
        // Without any bus it works as well.
        let mut s = fixture()?;
        s.tracks[0].lane.routing.safe = true;
        s.tracks[1].lane.solo = true;
        near(level(&s)?, 0.5 + 0.25);
        Ok(())
    }

    #[test]
    fn sidechain_compresses_gates_and_survives_reordering() -> Result<()> {
        let mut s = fixture()?;
        // Key silent for the first half, then full.
        s.tracks[0].lane.clips[0].start = 3000;
        s.tracks[0].lane.clips[0].len = 3000;
        s.tracks[0].lane.routing.output = Output::Off;
        s.tracks.truncate(2);
        let key = track_key(&mut s, 0)?;
        assert_eq!(track_key(&mut s, 0)?, key);
        let set = Dynamics {
            key,
            threshold_db: -26.0206,
            ratio: 2.,
            attack_ms: 0.1,
            release_ms: 1.,
            ..Dynamics::default()
        };
        s.tracks[1].lane.routing.dynamics = set;
        // The key is 20 dB over, so half of that comes off.
        let out = render(&s)?;
        assert!(out[..3000].iter().all(|f| f[0] == 0.25));
        assert!(out[3000][0] < 0.25, "reacts on the key's first frame");
        assert!((out[LEN - 1][0] - 0.25 * 10f32.powf(-0.5)).abs() < 1e-4);
        // Soloing the ducked track still ducks it.
        s.tracks[1].lane.solo = true;
        assert_eq!(out, render(&s)?);
        s.tracks[1].lane.solo = false;
        s.tracks.swap(0, 1);
        assert_eq!(out, render(&s)?);
        s.tracks.swap(0, 1);
        // Post-fader keys follow the fader and pre-fader keys do not.
        s.tracks[0].lane.volume = 0.;
        assert!(render(&s)?.iter().all(|f| f[0] == 0.25));
        s.tracks[1].lane.routing.dynamics.pre = true;
        assert_eq!(out, render(&s)?);
        s.tracks[0].lane.volume = 1.;
        s.tracks[1].lane.routing.dynamics = Dynamics {
            mode: Mode::Gate,
            ratio: 20.,
            range_db: 60.,
            ..set
        };
        let out = render(&s)?;
        assert!(out[2999][0] < 0.0003 && out[LEN - 1][0] > 0.249);
        // A bus can hold the dynamics, and a removed key simply lets go.
        let bus = s.routing.add("Bass")?;
        s.tracks[1].lane.routing = Channel {
            output: Output::Bus(bus),
            ..Channel::default()
        };
        s.routing.buses[0].dynamics = set;
        assert!(render(&s)?[LEN - 1][0] < 0.08);
        s.tracks.remove(0);
        assert!(s.routing.valid());
        near(level(&s)?, 0.25);
        // The next key is a new identity, not the one left behind.
        assert_ne!(track_key(&mut s, 0)?, key);
        Ok(())
    }

    #[test]
    fn loops_and_bad_values_are_refused() -> Result<()> {
        let mut s = fixture()?;
        let a = s.routing.add("A")?;
        let b = s.routing.add("B")?;
        s.routing.buses[0].output = Output::Bus(b);
        assert!(s.routing.valid());
        s.routing.buses[1].sends = vec![send(a, 0.5, false)];
        assert!(!s.routing.valid() && Graph::new(&s, 0, false).is_err());
        s.routing.buses[1].sends.clear();
        s.routing.buses[0].dynamics.key = Key::Bus(a);
        assert!(!s.routing.valid());
        s.routing.buses[0].dynamics.key = Key::None;
        // Each half is fine alone; together the track would key itself.
        s.tracks[0].lane.routing.output = Output::Bus(a);
        s.tracks[0].lane.routing.dynamics.key = Key::Bus(b);
        assert!(s.routing.valid() && s.tracks[0].lane.routing.valid());
        assert!(check(&s).is_err() && Graph::new(&s, 0, false).is_err());
        s.tracks[0].lane.routing = Channel::default();
        check(&s)?;

        type Edit = fn(&mut Bus);
        let bad: [Edit; 8] = [
            |b| b.id = 0,
            |b| b.gain = f32::NAN,
            |b| b.gain = 2.1,
            |b| b.pan = -1.1,
            |b| b.output = Output::Bus(77),
            |b| b.dynamics.ratio = 0.5,
            |b| b.name = "x".repeat(81),
            |b| b.sends = vec![send(b.id + 1, f32::INFINITY, false)],
        ];
        for edit in bad {
            let mut r = s.routing.clone();
            edit(&mut r.buses[0]);
            assert!(!r.valid(), "{r:?}");
        }
        let c = Channel {
            sends: vec![send(a, 0.1, false); 2],
            ..Channel::default()
        };
        assert!(!c.valid());
        assert!(serde_json::from_str::<Routing>(r#"{"buses":[{"typo":1}]}"#).is_err());
        assert_eq!(serde_json::from_str::<Channel>("{}")?, Channel::default());
        while s.routing.add("More").is_ok() {}
        assert!(s.routing.buses.len() == MAX_BUSES && s.routing.valid());
        Ok(())
    }

    #[test]
    fn removing_a_group_reparents_what_fed_it() -> Result<()> {
        let mut s = fixture()?;
        let outer = s.routing.add("Outer")?;
        let inner = s.routing.add("Inner")?;
        s.routing.buses[1].output = Output::Bus(outer);
        s.tracks[0].lane.routing.output = Output::Bus(inner);
        s.tracks[1].lane.routing.sends = vec![send(inner, 1., false)];
        s.tracks[1].lane.routing.dynamics.key = Key::Bus(inner);
        remove_bus(&mut s, inner)?;
        assert_eq!(s.tracks[0].lane.routing.output, Output::Bus(outer));
        assert_eq!(s.tracks[1].lane.routing, Channel::default());
        assert!(s.routing.valid() && remove_bus(&mut s, inner).is_err());
        // A stray reference from a track plays through the master.
        s.tracks[0].lane.routing.output = Output::Bus(500);
        near(level(&s)?, 0.875);
        Ok(())
    }

    /// Everything at once, with state in the effects and dynamics.
    fn busy() -> Result<Session> {
        let mut s = Session::demo()?;
        s.master = 0.6;
        for t in &mut s.tracks {
            for c in &mut t.lane.clips {
                c.len = 48_123;
            }
        }
        let drums = s.routing.add("Drums")?;
        let all = s.routing.add("All")?;
        let verb = s.routing.add("Verb")?;
        s.routing.buses[0].output = Output::Bus(all);
        s.routing.buses[0].effects = sound::Patch::preset(0);
        s.routing.buses[1].pan = -0.2;
        s.routing.buses[1].sends = vec![send(verb, 0.2, true)];
        s.routing.buses[2].effects = sound::Patch::preset(2);
        s.tracks[0].lane.routing.output = Output::Bus(drums);
        s.tracks[3].lane.routing.output = Output::Bus(drums);
        s.tracks[1].lane.routing.output = Output::Bus(all);
        s.tracks[2].lane.routing.sends = vec![send(verb, 0.4, true)];
        s.tracks[0].lane.bus = true;
        s.bus_gain = 0.8;
        s.tracks[2].lane.duck = true;
        let key = track_key(&mut s, 0)?;
        s.tracks[1].lane.routing.dynamics.key = key;
        s.routing.buses[2].dynamics.key = key;
        s.timing(crate::session::Marker {
            frame: 20_001,
            bpm: 97.into(),
            meter: 3,
        })?;
        Ok(s)
    }
    fn read(dir: &Path) -> Result<BTreeMap<String, Vec<f32>>> {
        let mut all = BTreeMap::new();
        for entry in std::fs::read_dir(dir)? {
            let path = entry?.path();
            if path.is_file() {
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                let wav = WavReader::open(&path)?.into_samples::<f32>();
                all.insert(name, wav.collect::<hound::Result<_>>()?);
            }
        }
        Ok(all)
    }

    #[test]
    fn stems_sum_to_the_master_and_the_project_reopens_identically() -> Result<()> {
        let s = busy()?;
        let dir = tempdir()?;
        let master: Vec<f32> = render(&s)?.into_iter().flatten().collect();
        assert!(master.iter().any(|x| x.abs() > 0.05));
        let folder = dir.path().join("mix.stems");
        export(&s, &folder)?;
        let top = read(&folder)?;
        let names: Vec<_> = top.keys().map(String::as_str).collect();
        assert_eq!(names, ["03 Chords.wav", "B02 All.wav", "B03 Verb.wav"]);
        for (i, x) in master.iter().enumerate() {
            let sum: f32 = top.values().map(|v| v[i]).sum();
            assert!((x - sum).abs() < 1e-5, "sample {i}: {x} {sum}");
        }
        let inside = read(&folder.join("Grouped"))?;
        assert_eq!(inside.len(), 4);
        assert!(inside
            .values()
            .all(|v| v.len() == master.len() && v.iter().any(|x| *x != 0.)));

        let path = dir.path().join("mix.tcs");
        s.save(&path, false)?;
        let open = Session::open(&path)?;
        assert_eq!(open.routing, s.routing);
        for (a, b) in open.tracks.iter().zip(&s.tracks) {
            assert_eq!(a.lane, b.lane);
        }
        let again: Vec<f32> = render(&open)?.into_iter().flatten().collect();
        assert!(again == master);
        Ok(())
    }

    #[test]
    fn looping_blocks_stay_finite_and_meter_every_bus() -> Result<()> {
        let s = busy()?;
        let mut graph = Graph::new(&s, s.end() - 100, true)?;
        let mut block = [[0.; 2]; BLOCK];
        let meters = Meters::new(3, 3);
        for _ in 0..400 {
            assert_eq!(graph.block(&mut block)?, BLOCK);
            assert!(block.iter().flatten().all(|x| x.is_finite()));
            meters.publish(graph.router.as_ref(), Rate::FILE, BLOCK);
        }
        for i in 0..3 {
            assert!(meters.bus(i)[0] > 0.001 && meters.bus(i)[1] > 0.001);
        }
        assert!(meters.track(1) > 0.5 && meters.bus(2)[2] > 0.5);
        assert_eq!(meters.track(0), 0.);
        assert_eq!((meters.bus(3), meters.bus(99)), ([0.; 3], [0.; 3]));
        let held = meters.bus(0)[0];
        meters.publish(None, Rate::FILE, BLOCK);
        assert!(meters.bus(0)[0] > 0.9 * held && meters.bus(0)[0] < held);
        Ok(())
    }

    #[test]
    fn live_faders_ramp_and_edits_keep_reverb_tails() -> Result<()> {
        let mut s = fixture()?;
        s.tracks.truncate(1);
        let bus = s.routing.add("Return")?;
        s.tracks[0].lane.routing.sends = vec![send(bus, 1., true)];
        s.routing.buses[0].gain = 0.;
        let mut graph = Graph::new(&s, 0, false)?;
        let mut block = [[0.; 2]; BLOCK];
        graph.block(&mut block)?;
        let mut c = Controls {
            volume: 0.,
            pan: 0.,
            mute: false,
            solo: false,
        };
        graph.set_controls(0, c);
        graph.block(&mut block)?;
        assert!(block.windows(2).all(|w| (w[0][0] - w[1][0]).abs() < 0.003));
        near(block[BLOCK - 1][0], 0.);
        graph.block(&mut block)?;
        assert!(block.iter().all(|f| f[0] == 0.));
        c.volume = 1.;
        graph.set_controls(0, c);
        graph.block(&mut block)?;
        near(block[BLOCK - 1][0], 0.5);

        // The same reverb continues when an unrelated setting changes.
        s.routing.buses[0].gain = 1.;
        s.routing.buses[0].effects = sound::Patch::preset(2);
        s.tracks[0].lane.routing.output = Output::Off;
        let mut graph = Graph::new(&s, 0, false)?;
        for _ in 0..15 {
            graph.block(&mut block)?;
        }
        let edited = |keep: bool, graph: &mut Graph| -> Result<f32> {
            let mut s = s.clone();
            s.tracks[0].lane.mute = true;
            s.routing.buses[0].gain = 0.9;
            let mut next = Graph::new(&s, 15 * BLOCK as u64, false)?;
            if keep {
                let old = graph.router.as_mut().unwrap();
                next.router.as_mut().unwrap().adopt(old);
            }
            let mut block = [[0.; 2]; BLOCK];
            next.block(&mut block)?;
            Ok(block.iter().map(|f| f[0].abs()).fold(0., f32::max))
        };
        assert_eq!(edited(false, &mut graph)?, 0.);
        assert!(edited(true, &mut graph)? > 0.001);
        Ok(())
    }
}
