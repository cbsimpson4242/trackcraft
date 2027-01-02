// SPDX-License-Identifier: GPL-3.0-or-later
//! Where a project has its hosted plug-ins, and what connects them to the
//! tracks and buses around them.
use super::*;
use crate::audio::{
    automation::Owner,
    plugins::{self, Plugin, Store},
    routing::{self, Key, Output},
    sound, wavetable,
};
use std::collections::HashSet;

/// Most note effects in front of one instrument.
pub const MAX_PLAYERS: usize = 8;

/// A plug-in that changes the notes of a track before its instrument plays them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Player {
    pub plugin: Plugin,
    pub on: bool,
    /// Deactivated.
    #[serde(default, skip_serializing_if = "sequence::is_false")]
    pub off: bool,
}
impl super::Lane {
    /// Plug-ins change its notes. What they make of them is only known while
    /// they play.
    pub fn changed_by_plugins(&self) -> bool {
        self.players.iter().any(|p| p.on && !p.off)
    }
}
/// A track that carries a further output of another track's instrument.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Feed {
    /// The routing identity of the track with the instrument.
    pub from: u16,
    /// Counted from the first output beyond the main one.
    pub out: u8,
}

/// A place for a plug-in on a track or bus.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Spot {
    /// A note effect, by position.
    Player(usize),
    /// The track's own: its instrument, or an effect behind all sound devices
    /// as older projects have it.
    Own,
    /// A device of the sound rack, by identity.
    Module(u16),
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seat {
    pub owner: Owner,
    /// The chain of an instrument container that has it, on a track.
    pub way: rig::Way,
    pub spot: Spot,
}

fn modules<'a>(p: &'a sound::Patch) -> impl Iterator<Item = (u16, bool, &'a Plugin)> + 'a {
    (0..p.len()).filter_map(|i| {
        let m = p.module(i)?;
        Some((m.id, m.on && p.enabled, m.hosted.as_deref()?))
    })
}
/// Every plug-in of a sound, also inside of splits.
pub fn modules_mut(p: &mut sound::Patch, f: &mut dyn FnMut(&mut Plugin)) {
    fn walk(list: &mut [sound::Module], f: &mut dyn FnMut(&mut Plugin)) {
        for m in list {
            if let Some(p) = &mut m.hosted {
                f(p);
            }
            m.chains.iter_mut().for_each(|c| walk(c, f));
        }
    }
    walk(&mut p.modules, f);
}
/// Everything in a sound that can listen to another track or a bus.
pub fn taps_mut(p: &mut sound::Patch, f: &mut dyn FnMut(&mut Option<plugins::Tap>)) {
    fn walk(list: &mut [sound::Module], f: &mut dyn FnMut(&mut Option<plugins::Tap>)) {
        for m in list {
            f(&mut m.tap);
            m.hosted.iter_mut().for_each(|p| p.taps_mut(f));
            m.chains.iter_mut().for_each(|c| walk(c, f));
        }
    }
    walk(&mut p.modules, f);
}
/// The same for all that a chain of a track has, but for its containers.
pub fn chain_taps_mut(l: &mut Lane, f: &mut dyn FnMut(&mut Option<plugins::Tap>)) {
    l.players.iter_mut().for_each(|p| p.plugin.taps_mut(f));
    l.plugin.iter_mut().for_each(|p| p.taps_mut(f));
    taps_mut(&mut l.sound, f);
    l.modulation.list.iter_mut().for_each(|m| f(&mut m.tap));
    for tap in l.modular.nodes.iter_mut().map(|n| &mut n.tap) {
        let own = tap.is_some();
        f(tap);
        if own && tap.is_none() {
            *tap = Some(plugins::Tap::NOTHING);
        }
    }
}
/// And for a bus.
pub fn bus_taps_mut(b: &mut routing::Bus, f: &mut dyn FnMut(&mut Option<plugins::Tap>)) {
    taps_mut(&mut b.effects, f);
    b.modulation.list.iter_mut().for_each(|m| f(&mut m.tap));
}
/// What receivers and devices with a key of their own take, and whether they
/// are on and listen.
fn received(p: &sound::Patch) -> impl Iterator<Item = (bool, plugins::Tap)> + '_ {
    (0..p.len()).filter_map(|i| {
        let m = p.module(i)?;
        Some((m.on && p.enabled && m.ear().is_some(), m.tap?))
    })
}
impl Lane {
    /// Everything on this track that can listen to another one, on all levels.
    pub fn taps_mut(&mut self, f: &mut dyn FnMut(&mut Option<plugins::Tap>)) {
        self.lanes_mut(&mut |l| chain_taps_mut(l, f));
    }
    /// Every plug-in of the track in signal order, and whether it is in use.
    /// Those in the chains of a container are not among them.
    pub fn hosted(&self) -> Vec<(Spot, bool, &Plugin)> {
        let players = self.players.iter().enumerate();
        let mut out: Vec<_> = players
            .map(|(i, p)| (Spot::Player(i), p.on, &p.plugin))
            .collect();
        let own = self.plugin.as_ref().map(|p| (Spot::Own, !self.bypass, p));
        let rack = modules(&self.sound).map(|(id, on, p)| (Spot::Module(id), on, p));
        if own.is_some_and(|o| !o.2.instrument()) {
            out.extend(rack);
            out.extend(own);
        } else {
            out.extend(own);
            out.extend(rack);
        }
        out
    }
    /// All of them, also in chains.
    pub fn hosted_mut(&mut self, f: &mut dyn FnMut(&mut Plugin)) {
        self.lanes_mut(&mut |l| {
            l.players.iter_mut().for_each(|p| f(&mut p.plugin));
            l.plugin.iter_mut().for_each(&mut *f);
            modules_mut(&mut l.sound, f);
        });
    }
    /// The hosted instrument, if it is what plays the track's notes.
    pub fn instrument(&self) -> Option<&Plugin> {
        self.plugin
            .as_ref()
            .filter(|p| p.instrument() && !self.bypass)
    }
}

impl Session {
    pub fn seats(&self) -> Vec<(Seat, bool, &Plugin)> {
        let mut out = vec![];
        for (i, t) in self.tracks.iter().enumerate() {
            let owner = Owner::Track(i);
            for (way, around, l) in t.lane.walk() {
                let all = l.hosted().into_iter();
                out.extend(all.map(|(spot, on, p)| (Seat { owner, way, spot }, around && on, p)));
            }
        }
        for b in &self.routing.buses {
            let owner = Owner::Bus(b.id);
            let seat = |id| Seat {
                owner,
                way: rig::Way::default(),
                spot: Spot::Module(id),
            };
            out.extend(modules(&b.effects).map(|(id, on, p)| (seat(id), on, p)));
        }
        out
    }
    pub fn taps_mut(&mut self, f: &mut dyn FnMut(&mut Option<plugins::Tap>)) {
        self.tracks.iter_mut().for_each(|t| t.lane.taps_mut(f));
        let buses = self.routing.buses.iter_mut();
        buses.for_each(|b| bus_taps_mut(b, f));
        let master = self.routing.master.modulation.list.iter_mut();
        master.for_each(|m| f(&mut m.tap));
    }
    pub fn hosted_mut(&mut self, f: &mut dyn FnMut(&mut Plugin)) {
        self.tracks.iter_mut().for_each(|t| t.lane.hosted_mut(f));
        for b in &mut self.routing.buses {
            modules_mut(&mut b.effects, f);
        }
    }
    pub fn plugin(&self, seat: Seat) -> Option<&Plugin> {
        let sound = match seat.owner.host() {
            Owner::Bus(id) => &self.routing.bus(id)?.effects,
            Owner::Slot(..) => return None,
            Owner::Track(i) | Owner::Clip(i, _) => {
                let l = self.tracks.get(i)?.lane.within(seat.way.path())?;
                match seat.spot {
                    Spot::Own => return l.plugin.as_ref(),
                    Spot::Player(n) => return l.players.get(n).map(|p| &p.plugin),
                    Spot::Module(_) => &l.sound,
                }
            }
        };
        match seat.spot {
            Spot::Module(id) => sound.module(sound.index_of(id)?)?.hosted.as_deref(),
            _ => None,
        }
    }
    pub fn plugin_mut(&mut self, seat: Seat) -> Option<&mut Plugin> {
        let sound = match seat.owner.host() {
            Owner::Bus(id) => {
                let at = self.routing.index(id)?;
                &mut self.routing.buses[at].effects
            }
            Owner::Slot(..) => return None,
            Owner::Track(i) | Owner::Clip(i, _) => {
                let l = self.tracks.get_mut(i)?.lane.within_mut(seat.way.path())?;
                match seat.spot {
                    Spot::Own => return l.plugin.as_mut(),
                    Spot::Player(n) => return l.players.get_mut(n).map(|p| &mut p.plugin),
                    Spot::Module(_) => &mut l.sound,
                }
            }
        };
        match seat.spot {
            Spot::Module(id) => {
                let at = sound.index_of(id)?;
                sound.module_mut(at)?.hosted.as_deref_mut()
            }
            _ => None,
        }
    }
    /// Where the instance with this number is.
    pub fn seat_of(&self, uid: u64) -> Option<Seat> {
        let mut all = self.seats().into_iter();
        all.find(|(_, _, p)| uid != 0 && p.uid() == uid)
            .map(|(seat, ..)| seat)
    }

    /// Give every plug-in a number of its own, so that copies run as instances
    /// of their own, and forget keys whose bus is gone.
    pub fn settle_plugins(&mut self) {
        let mut known = HashSet::new();
        let buses: Vec<u16> = self.routing.buses.iter().map(|b| b.id).collect();
        self.hosted_mut(&mut |p| {
            if p.uid() == 0 || !known.insert(p.uid()) {
                p.lend_uid();
                known.insert(p.uid());
            }
            p.taps_mut(&mut |tap| {
                *tap = tap.filter(|t| match t.key {
                    Key::Bus(id) => buses.contains(&id),
                    Key::Track(_) | Key::Input(_) | Key::Own => true,
                    Key::None => false,
                })
            });
        });
    }
    /// Switch off every plug-in that was not approved on this computer. Returns
    /// the names of those that were on.
    pub fn hold_plugins(&mut self) -> Vec<String> {
        let mut out = vec![];
        self.switch_plugins(&mut |p, on| {
            let held = on && !p.approved();
            if held {
                p.held = true;
                out.push(p.name());
            }
            on && !held
        });
        out
    }
    /// Switch off every plug-in, for listening to a project that somebody sent.
    pub fn rest_plugins(&mut self) {
        self.switch_plugins(&mut |_, _| false);
    }
    /// Decide for each plug-in, which is on or off now, whether it stays on.
    fn switch_plugins(&mut self, waits: &mut dyn FnMut(&mut Plugin, bool) -> bool) {
        fn walk(list: &mut [sound::Module], waits: &mut dyn FnMut(&mut Plugin, bool) -> bool) {
            for m in list {
                if let Some(p) = &mut m.hosted {
                    m.on = waits(p, m.on);
                }
                m.chains.iter_mut().for_each(|c| walk(c, waits));
            }
        }
        for l in self.tracks.iter_mut().map(|t| &mut t.lane) {
            l.lanes_mut(&mut |l| {
                for p in &mut l.players {
                    p.on = waits(&mut p.plugin, p.on);
                }
                if let Some(p) = &mut l.plugin {
                    l.bypass = !waits(p, !l.bypass);
                }
                walk(&mut l.sound.modules, waits);
            });
        }
        for b in &mut self.routing.buses {
            walk(&mut b.effects.modules, waits);
        }
    }
    /// Switch one plug-in on or off.
    pub fn power_plugin(&mut self, seat: Seat, on: bool) -> Result<()> {
        const GONE: &str = "This plug-in is gone";
        self.plugin_mut(seat).context(GONE)?.held = false;
        let sound = match seat.owner.host() {
            Owner::Bus(id) => {
                let at = self.routing.index(id).context(GONE)?;
                &mut self.routing.buses[at].effects
            }
            Owner::Slot(..) => bail!(GONE),
            Owner::Track(i) | Owner::Clip(i, _) => {
                let l = self.tracks[i].lane.within_mut(seat.way.path());
                let l = l.context(GONE)?;
                match seat.spot {
                    Spot::Own => {
                        l.bypass = !on;
                        return Ok(());
                    }
                    Spot::Player(n) => {
                        l.players[n].on = on;
                        return Ok(());
                    }
                    Spot::Module(_) => &mut l.sound,
                }
            }
        };
        let Spot::Module(id) = seat.spot else {
            bail!(GONE);
        };
        let at = sound.index_of(id).context(GONE)?;
        // All of them may be switched off together.
        sound.enabled |= on;
        sound.module_mut(at).context(GONE)?.on = on;
        Ok(())
    }
    /// Whether a plug-in or a receiver listens to this track, or a page of remote
    /// controls names it, so that its number is taken.
    pub fn is_heard(&self, id: u16) -> bool {
        let mut all = self.seats().into_iter();
        let lanes = self.tracks.iter().flat_map(|t| t.lane.lanes());
        let sounds = lanes.clone().map(|l| &l.sound);
        let mut sounds = sounds.chain(self.routing.buses.iter().map(|b| &b.effects));
        let mut notes = lanes.clone().filter_map(|l| l.sequence.as_ref());
        let on = |t: Option<plugins::Tap>| t.is_some_and(|t| t.key == Key::Track(id));
        let mut nodes = lanes.flat_map(|l| &l.modular.nodes);
        all.any(|(_, _, p)| p.taps().any(|t| t.1.key == Key::Track(id)))
            || sounds.any(|p| received(p).any(|t| t.1.key == Key::Track(id)))
            || notes.any(|q| q.fx.hears(id))
            || nodes.any(|n| on(n.tap))
            || crate::audio::modulation::followed(self, id)
            || self
                .tracks
                .iter()
                .any(|t| t.lane.feed.is_some_and(|f| f.from == id))
            || self.is_paged(id)
    }

    /// The track that sends to this one.
    pub fn feeder(&self, track: usize) -> Option<(usize, u8)> {
        let feed = self.tracks.get(track)?.lane.feed?;
        let mut all = self.tracks.iter();
        let from = all.position(|t| feed.from != 0 && t.lane.routing.id == feed.from)?;
        Some((from, feed.out))
    }
    /// How many further outputs of a track's instrument are in use, counted up
    /// to the last of them.
    pub fn outs_of(&self, track: usize) -> usize {
        let Some(id) = self.tracks.get(track).map(|t| t.lane.routing.id) else {
            return 0;
        };
        let feeds = self.tracks.iter().filter_map(|t| t.lane.feed);
        let mine = feeds.filter(|f| id != 0 && f.from == id);
        mine.map(|f| f.out as usize + 1).max().unwrap_or(0)
    }
    /// Tracks for the further outputs of a track's instrument that have none
    /// yet, right behind it. Returns their positions.
    pub fn spread_outputs(&mut self, track: usize) -> Result<Vec<usize>> {
        let t = self.tracks.get(track).context("Choose a track")?;
        let plugin = t.lane.instrument();
        let plugin = plugin.context("Put a plug-in instrument on this track first")?;
        let outs: Vec<(u8, String)> =
            plugin
                .has()
                .outs
                .iter()
                .enumerate()
                .fold(vec![], |mut all, (i, o)| {
                    if o.channels > 0 {
                        let name = match o.name.trim() {
                            "" => format!("{} {}", plugin.name(), i + 2),
                            name => name.chars().take(40).collect(),
                        };
                        all.push((i as u8, name));
                    }
                    all
                });
        ensure!(!outs.is_empty(), "This plug-in has no further outputs");
        let Key::Track(from) = routing::track_key(self, track)? else {
            bail!("No free track identity");
        };
        let used: Vec<u8> = self
            .tracks
            .iter()
            .filter_map(|t| t.lane.feed.filter(|f| f.from == from).map(|f| f.out))
            .collect();
        let free: Vec<_> = outs.into_iter().filter(|o| !used.contains(&o.0)).collect();
        ensure!(!free.is_empty(), "Every output has a track already");
        ensure!(
            self.tracks.len() + free.len() <= MAX_TRACKS,
            "Track limit reached"
        );
        let at = track + 1 + used.len();
        let like = self.tracks[track].lane.clone();
        let mut new = vec![];
        for (out, name) in free {
            let mut t = create(name, |w| {
                // As good as nothing: a track cannot be without audio.
                (0..2).try_for_each(|_| Ok(w.write_sample(0f32)?))
            })?;
            t.lane.clips[0].silent = true;
            t.lane.volume = 1.;
            t.lane.feed = Some(Feed { from, out });
            t.lane.folder = like.folder;
            t.lane.routing.output = match like.routing.output {
                Output::Off | Output::Port(_) => Output::Master,
                output => output,
            };
            new.push(t);
        }
        let at = at.min(self.tracks.len());
        for f in &mut self.folders {
            if f.at >= at {
                f.at += new.len();
            }
        }
        let places = (at..at + new.len()).collect();
        self.tracks.splice(at..at, new);
        self.settle_folders();
        routing::check(self)?;
        Ok(places)
    }

    pub(super) fn take_states(&mut self, store: &Store) {
        self.hosted_mut(&mut |p| store.take(p.state_mut()));
        self.waves_mut(&mut |w| wavetable::restore(store, w));
    }
}
/// Take long states out of everything that a project file begins with.
pub(super) fn store_states(lanes: &mut [Lane], routing: &mut routing::Routing) -> Store {
    let mut store = Store::default();
    let mut put = |p: &mut Plugin| store.put(p.state_mut());
    lanes.iter_mut().for_each(|l| l.hosted_mut(&mut put));
    let buses = routing.buses.iter_mut();
    buses.for_each(|b| modules_mut(&mut b.effects, &mut put));
    let mut put = |w: &mut wavetable::Own| wavetable::store(&mut store, w);
    let lanes = lanes.iter_mut();
    lanes.for_each(|l| wavetable::lane_waves(l, &mut put));
    let buses = routing.buses.iter_mut();
    buses.for_each(|b| wavetable::movers(&mut b.modulation, &mut put));
    store
}
impl Lane {
    pub(super) fn valid_plugins(&self) -> bool {
        self.players.len() <= MAX_PLAYERS && self.hosted().iter().all(|(_, _, p)| p.valid())
    }
}
/// Numbers that tracks and buses have in their new place, where they have one.
pub struct Renamed<'a> {
    pub track: &'a dyn Fn(u16) -> Option<u16>,
    pub bus: &'a dyn Fn(u16) -> Option<u16>,
    /// It is the same project, where others can be heard as before.
    pub home: bool,
}
impl Renamed<'_> {
    fn track(&self, id: u16) -> Option<u16> {
        (self.track)(id).or(self.home.then_some(id))
    }
    fn tap(&self, place: &mut Option<plugins::Tap>) {
        let Some(tap) = place else { return };
        let new = match tap.key {
            Key::Bus(id) => (self.bus)(id).map(Key::Bus),
            Key::Track(id) => self.track(id).map(Key::Track),
            key @ (Key::Input(_) | Key::Own) => Some(key),
            Key::None => None,
        };
        match new {
            Some(key) => tap.key = key,
            None => *place = None,
        }
    }
    /// And those of a bus.
    pub fn bus(&self, b: &mut routing::Bus) {
        bus_taps_mut(b, &mut |t| self.tap(t));
    }
    pub fn lane(&self, l: &mut Lane) {
        l.taps_mut(&mut |t| self.tap(t));
        l.feed = l.feed.and_then(|f| {
            let from = self.track(f.from)?;
            Some(Feed { from, ..f })
        });
    }
}
/// What a plug-in is good for on a track.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// Changes notes for an instrument behind it.
    Player,
    Instrument,
    Effect,
}
pub fn role(p: &Plugin) -> Role {
    if p.plays_notes() {
        Role::Player
    } else if p.instrument() {
        Role::Instrument
    } else {
        Role::Effect
    }
}
/// Put a plug-in where it belongs on a track or bus: a note effect in front of
/// the instrument, an instrument in its place, and an effect behind the module
/// with this position, or at the end of the rack.
pub fn insert(
    s: &mut Session,
    owner: Owner,
    mut plugin: Plugin,
    after: Option<usize>,
) -> Result<Seat> {
    plugin.renew();
    let owner = owner.host();
    let seat = |spot| Seat {
        owner,
        way: rig::Way::default(),
        spot,
    };
    let role = role(&plugin);
    let sound = match owner {
        Owner::Bus(id) => {
            ensure!(
                role == Role::Effect,
                "A bus takes effects only. Put {plugin} on a track with notes",
                plugin = plugin.name()
            );
            let at = s.routing.index(id).context("Choose a bus")?;
            &mut s.routing.buses[at].effects
        }
        Owner::Slot(..) => bail!("Choose a track"),
        Owner::Track(i) | Owner::Clip(i, _) => {
            let t = s.tracks.get_mut(i).context("Choose a track")?;
            let midi = t.sequence().is_ok();
            let l = &mut t.lane;
            if role != Role::Effect {
                ensure!(
                    midi,
                    "Create a MIDI sequence before inserting an instrument"
                );
                if role == Role::Instrument {
                    l.plugin = Some(plugin);
                    l.bypass = false;
                    return Ok(seat(Spot::Own));
                }
                ensure!(
                    l.players.len() < MAX_PLAYERS,
                    "Up to {MAX_PLAYERS} note effects in front of an instrument",
                    MAX_PLAYERS);
                l.players.push(Player {
                    plugin,
                    on: true,
                    off: false,
                });
                return Ok(seat(Spot::Player(l.players.len() - 1)));
            }
            &mut l.sound
        }
    };
    if sound.is_empty() {
        sound.enabled = true;
    }
    let at = sound.insert(after, sound::Module::host(plugin))?;
    let id = sound.module(at).map_or(0, |m| m.id);
    Ok(seat(Spot::Module(id)))
}
/// Everything that listens for itself, so that a mix can order its work.
pub fn keys(p: &sound::Patch) -> Vec<plugins::Tap> {
    let all = modules(p).filter(|(_, on, _)| *on);
    let all = all.flat_map(|(_, _, p)| p.ears()).map(|t| t.1);
    let own = received(p).filter(|t| t.0).map(|t| t.1);
    let mut out = vec![];
    for key in all.chain(own) {
        // Several that listen to the same get it once, and share it.
        if !out.contains(&key) {
            out.push(key);
        }
    }
    out
}
