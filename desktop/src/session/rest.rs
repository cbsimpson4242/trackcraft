// SPDX-License-Identifier: GPL-3.0-or-later
//! Deactivation. Unlike a muted track or a bypassed device, what is
//! deactivated is not there for the engine: it takes no processing, adds no
//! latency and is left out of the work plan. The project keeps everything
//! about it. `awake` is the project as the engine sees it, with every
//! deactivated part taken out and nothing else changed.
use super::*;
use crate::audio::{
    automation, instruments,
    modulation::{self, Home},
    routing, sound,
};
use std::{
    borrow::Cow,
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
};

/// What of a track is deactivated. Devices in its lists carry their own flag.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Rest {
    #[serde(skip_serializing_if = "sequence::is_false")]
    pub track: bool,
    /// The program's own instrument.
    #[serde(skip_serializing_if = "sequence::is_false")]
    pub instrument: bool,
    /// The hosted instrument or effect in the track's plug-in slot.
    #[serde(skip_serializing_if = "sequence::is_false")]
    pub plugin: bool,
    /// The modular patch.
    #[serde(skip_serializing_if = "sequence::is_false")]
    pub patch: bool,
}
impl Rest {
    pub fn is_none(&self) -> bool {
        *self == Self::default()
    }
}

impl Clip {
    /// Neither silenced nor deactivated.
    pub fn heard(&self) -> bool {
        !self.silent && !self.off
    }
}
/// Whether a comment is short enough to be kept.
pub fn fits(comment: &str) -> bool {
    comment.chars().count() <= range::Info::LONGEST
}

/// Whether a sound device is deactivated, by itself or with one it is in.
fn rests(p: &sound::Patch, id: u16) -> bool {
    fn within(list: &[sound::Module], id: u16, off: bool) -> bool {
        list.iter().any(|m| {
            let off = off || m.off;
            off && m.id == id || m.chains.iter().any(|c| within(c, id, off))
        })
    }
    within(&p.modules, id, false)
}
/// The same for the note effect at this place among all, counted as
/// `notefx::Chain::all` does.
pub(super) fn note_rests(fx: &notefx::Chain, at: usize) -> bool {
    fn within(list: &[notefx::Device], off: bool, left: &mut usize) -> Option<bool> {
        for d in list {
            let off = off || d.off;
            if *left == 0 {
                return Some(off);
            }
            *left -= 1;
            if let Some(found) = within(d.inside(), off, left) {
                return Some(found);
            }
        }
        None
    }
    within(&fx.0, false, &mut { at }) == Some(true)
}
fn sleeps(p: &sound::Patch) -> bool {
    fn any(list: &[sound::Module]) -> bool {
        list.iter()
            .any(|m| m.off || m.chains.iter().any(|c| any(c)))
    }
    any(&p.modules)
}
/// Devices that are switched off are not built, whatever is nested in them.
fn settle(p: &mut sound::Patch) {
    fn walk(list: &mut [sound::Module]) {
        for m in list {
            m.on &= !m.off;
            m.chains.iter_mut().for_each(|c| walk(c));
        }
    }
    walk(&mut p.modules);
}
/// The same for note effects. What is in a layer or group that is deactivated
/// listens to nobody.
fn settle_notes(list: &mut [notefx::Device], off: bool) {
    for d in list {
        let off = off || d.off;
        d.on &= !off;
        d.chains
            .iter_mut()
            .for_each(|c| settle_notes(&mut c.0, off));
    }
}
impl rig::Rig {
    /// Whether anything in it is deactivated, or all of it. `kit` is the drum
    /// machine whose pads these chains stand in for.
    fn drowsy(&self, kit: Option<&instruments::Patch>) -> bool {
        let one = |c: &rig::Cell| c.off || c.rests_with(kit) || c.lane.drowsy();
        self.off || self.cells.iter().any(one)
    }
    /// A deactivated container or chain keeps its place, its number and its
    /// strip, with nothing in it. So a selector goes on counting it, and no
    /// other chain gets its notes.
    fn wake(&mut self, kit: Option<&instruments::Patch>) {
        self.on &= !self.off;
        for c in &mut self.cells {
            if self.off || c.off || c.rests_with(kit) {
                c.on = false;
                c.lane = Lane {
                    volume: c.lane.volume,
                    pan: c.lane.pan,
                    ..Lane::cell(std::mem::take(&mut c.lane.name))
                };
            } else {
                c.lane.wake();
            }
        }
    }
}
impl rig::Cell {
    /// The pad it stands in for is deactivated.
    fn rests_with(&self, kit: Option<&instruments::Patch>) -> bool {
        let pad = self.pad.map(usize::from);
        pad.zip(kit).is_some_and(|(pad, kit)| kit.pad_off(pad))
    }
}
impl Lane {
    /// Whether what plays its notes is deactivated.
    pub fn voice_rests(&self) -> bool {
        match (self.rigged(), self.instrument()) {
            (Some(r), _) => r.off,
            (_, Some(_)) => self.rest.plugin,
            _ => self.rest.instrument,
        }
    }
    pub fn rest_voice(&mut self, off: bool) {
        let plays = self.instrument().is_some();
        match self.rig.as_mut().filter(|r| !r.kind.beside()) {
            Some(r) => r.off = off,
            None if plays => self.rest.plugin = off,
            None => self.rest.instrument = off,
        }
    }
    /// The drum machine on this track.
    fn kit(&self) -> Option<&instruments::Patch> {
        let p = self.sequence.as_ref()?.patch.as_deref()?;
        (p.kind == instruments::Kind::Drums).then_some(p)
    }
    /// Whether a chain is deactivated, with the pad it stands in for, or with
    /// any container around it.
    pub fn chain_rests(&self, way: rig::Way) -> bool {
        let mut l = self;
        way.path().iter().any(|id| {
            let kit = l.kit();
            let Some((r, c)) = l.rig.as_ref().and_then(|r| Some((r, r.cell(*id)?))) else {
                return true;
            };
            l = &c.lane;
            r.off || c.off || c.rests_with(kit)
        })
    }
    /// Whether a sound device of this chain is deactivated, by itself or with
    /// one that it is in.
    pub fn module_rests(&self, id: u16) -> bool {
        rests(&self.sound, id)
    }
    /// Its container as the engine sees it.
    pub(crate) fn rig_awake(&self) -> Option<Box<rig::Rig>> {
        let mut rig = self.rig.clone()?;
        if rig.drowsy(self.kit()) {
            rig.wake(self.kit());
        }
        Some(rig)
    }
    /// Nothing of the track sounds for the notes it plays: neither a hosted
    /// instrument nor the program's own. Notes that were printed to audio need
    /// no instrument.
    pub fn hollow(&self) -> bool {
        let own = match self.rigged() {
            Some(r) => r.off,
            None => self.rest.instrument && self.instrument().is_none(),
        };
        own && !self.printed()
    }
    /// Its clips are audio, whatever notes and instrument it still has.
    pub(crate) fn printed(&self) -> bool {
        self.has_appended_audio || self.effect_print.is_some()
    }
    /// The container that the engine plays. An instrument outside of the
    /// computer plays instead of one, and so does audio, unless the container
    /// goes beside it.
    pub(crate) fn rig_played(&self) -> Option<&rig::Rig> {
        let rig = self.rig.as_deref().filter(|_| self.midi.output.is_none());
        rig.filter(|r| r.kind.beside() || !self.printed())
    }
    /// Whether any part of the track is deactivated.
    fn drowsy(&self) -> bool {
        !self.rest.is_none()
            || self.chain.iter().any(|d| d.off)
            || self.players.iter().any(|p| p.off)
            || self.effects().iter().any(|d| d.off)
            || self.rig.as_ref().is_some_and(|r| r.drowsy(self.kit()))
            || sleeps(&self.sound)
            || self.clips.iter().any(|c| c.off)
            || self.slots.iter().flatten().flatten().any(|c| c.off)
            || launcher::sweeps::drowsy(&self.sweeps)
    }
    /// Those in others as well.
    fn effects(&self) -> Vec<&notefx::Device> {
        self.sequence.as_ref().map_or(vec![], |s| s.fx.all())
    }
    /// Whether the device that a modulator lives in, or reads, is deactivated.
    pub(super) fn homeless(&self, m: &modulation::Modulator) -> bool {
        // Values of the patch come from there, wherever the modulator is.
        if m.kind == modulation::Kind::Offered && self.rest.patch {
            return true;
        }
        match m.home {
            Home::Track => false,
            Home::Instrument => self.rest.instrument,
            Home::Patch => self.rest.patch,
            Home::Plugin => self.rest.plugin,
            Home::Player(n) => self.players.get(usize::from(n)).is_some_and(|p| p.off),
            Home::Module(id) => rests(&self.sound, id),
            Home::Insert(id) => automation::devices(self).any(|(own, d)| own == id && d.off),
            Home::Notes(id) => {
                let at = automation::note_ids(self)
                    .into_iter()
                    .position(|own| own == id);
                let fx = self.sequence.as_ref().map(|s| &s.fx);
                at.zip(fx).is_some_and(|(at, fx)| note_rests(fx, at))
            }
            Home::Rig => self.rig.as_ref().is_some_and(|r| r.off),
        }
    }
    /// Whether the device that a setting belongs to is deactivated, by itself or
    /// with anything around it. A curve of it is kept, and moves nothing.
    pub fn setting_rests(&self, p: &automation::Param) -> bool {
        use automation::Param as P;
        let note = |id: &u16| {
            let at = automation::note_ids(self).iter().position(|x| x == id);
            let fx = self.sequence.as_ref().map(|s| &s.fx);
            at.zip(fx).is_some_and(|(at, fx)| note_rests(fx, at))
        };
        let cell = |id: &u16| {
            let r = self.rig.as_ref()?;
            let c = r.cell(*id)?;
            Some((r.off || c.off || c.rests_with(self.kit()), &c.lane))
        };
        self.rest.track
            || match p {
                P::Module { module, .. } | P::Hosted { module, .. } => rests(&self.sound, *module),
                P::Insert { device, .. } => {
                    automation::devices(self).any(|(own, d)| own == *device && d.off)
                }
                P::Node { .. } => self.rest.patch,
                P::Notes { effect, .. } | P::NoteNode { effect, .. } => note(effect),
                P::Instrument(_) | P::Patch { .. } | P::Zone { .. } | P::Voice(_) => {
                    self.rest.instrument
                }
                P::Plugin { .. } => self.rest.plugin,
                P::Player { at, .. } => {
                    let player = self.players.get(usize::from(*at));
                    player.is_some_and(|p| p.off)
                }
                P::Modulator { modulator, .. } | P::Route { modulator, .. } => {
                    let mut all = self.modulation.list.iter();
                    all.find(|m| m.id == *modulator)
                        .is_some_and(|m| self.homeless(m))
                }
                P::Rig(_) => self.rig.as_ref().is_some_and(|r| r.off),
                P::Edge { cell: id, .. } => cell(id).is_some_and(|c| c.0),
                P::Within { cell: id, param } => {
                    cell(id).is_some_and(|(off, l)| off || l.setting_rests(param))
                }
                _ => false,
            }
    }
    fn wake(&mut self) {
        match &mut self.slots {
            Some(bank) => {
                let off = |slot: &&mut Option<Clip>| slot.as_ref().is_some_and(|c| c.off);
                bank.iter_mut().filter(off).for_each(|slot| *slot = None);
            }
            // The arrangement doubles as the slots until there are any.
            None if self.clips.iter().any(|c| c.off) => {
                let slot = |c: &Clip| (!c.off && !c.is_blank()).then(|| c.clone());
                self.slots = Some(self.clips.iter().map(slot).collect());
            }
            None => {}
        }
        launcher::sweeps::wake(&mut self.sweeps);
        self.clips.iter_mut().for_each(|c| c.silent |= c.off);
        if self.rest.track {
            return self.lie_down();
        }
        // Modulators at home in a device go with it. What they moved rests
        // where its own setting is.
        let list = &self.modulation.list;
        let gone: Vec<_> = list.iter().map(|m| self.homeless(m)).collect();
        let list = self.modulation.list.iter_mut();
        list.zip(gone).for_each(|(m, gone)| m.on &= !gone);
        if let Some(seq) = &mut self.sequence {
            settle_notes(&mut seq.fx.0, false);
        }
        self.chain.iter_mut().for_each(|d| d.enabled &= !d.off);
        self.players.iter_mut().for_each(|p| p.on &= !p.off);
        settle(&mut self.sound);
        self.modular.enabled &= !self.rest.patch;
        self.rig = self.rig_awake();
        if self.rest.plugin {
            let plays = self.instrument().is_some();
            self.bypass = true;
            // The program's own instrument does not step in for it.
            self.rest.instrument |= plays;
        }
        if self.hollow() {
            self.midi.output = None;
            if !self.modular.active() {
                self.players.clear();
            }
        }
    }
    /// A track that is there by name only. It keeps its number, for those that
    /// listen to it, and the length of its clips.
    fn lie_down(&mut self) {
        self.clips.iter_mut().for_each(|c| {
            c.silent = true;
            c.curves.clear();
        });
        self.slots = Some(vec![None; self.slot_count()]);
        self.sweeps.clear();
        self.chain.clear();
        self.players.clear();
        self.plugin = None;
        self.sound = Default::default();
        self.modular = Default::default();
        self.sequence = None;
        self.rig = None;
        self.feed = None;
        self.midi = Default::default();
        self.modulation = Default::default();
        self.curves.clear();
        self.automation.clear();
        self.pan_curve.clear();
        self.fx = Fx::Dry;
        (self.send, self.depth, self.pan_depth) = (0., 0., 0.);
        (self.bus, self.duck, self.solo, self.mute) = (false, false, false, true);
        self.routing = routing::Channel {
            id: self.routing.id,
            ..Default::default()
        };
    }
}
impl Lane {
    /// Only the place of a track that another graph plays: nothing sounds here,
    /// and its strip, its groups and its ways are as they are.
    pub(crate) fn leave(&mut self) {
        let routing = self.routing.clone();
        let (bus, duck, solo) = (self.bus, self.duck, self.solo);
        self.lie_down();
        self.routing = routing;
        (self.bus, self.duck, self.solo) = (bus, duck, solo);
        self.rest = Rest {
            track: true,
            ..Default::default()
        };
    }
}
impl routing::Bus {
    /// The same for a bus.
    pub(crate) fn leave(&mut self) {
        self.effects = Default::default();
        self.modulation = Default::default();
        self.sweeps.clear();
        self.curves.clear();
        self.off = true;
    }
    fn wake(&mut self) {
        if !self.off {
            launcher::sweeps::wake(&mut self.sweeps);
            for m in &mut self.modulation.list {
                m.on &= !matches!(m.home, Home::Module(id) if rests(&self.effects, id));
            }
            return settle(&mut self.effects);
        }
        *self = Self {
            id: self.id,
            name: std::mem::take(&mut self.name),
            output: self.output,
            mute: true,
            off: true,
            ..Default::default()
        };
    }
}
impl Track {
    /// The track as the engine sees it.
    pub fn awake(&self) -> Cow<'_, Self> {
        Self::heard(self.woken())
    }
    fn woken(&self) -> Cow<'_, Self> {
        if !self.lane.drowsy() {
            return Cow::Borrowed(self);
        }
        let mut t = self.clone();
        t.lane.wake();
        Cow::Owned(t)
    }
}
impl Session {
    /// Whether a hosted plug-in is deactivated, by itself or with anything that
    /// it is in.
    pub fn plugin_rests(&self, seat: hosted::Seat) -> bool {
        use hosted::Spot;
        match (seat.owner.host(), seat.spot) {
            (automation::Owner::Bus(id), Spot::Module(m)) => {
                let bus = self.routing.bus(id);
                bus.is_none_or(|b| b.off || rests(&b.effects, m))
            }
            (automation::Owner::Bus(_), _) => true,
            (automation::Owner::Slot(..), _) => true,
            (automation::Owner::Track(i) | automation::Owner::Clip(i, _), spot) => {
                let Some(t) = self.tracks.get(i) else {
                    return true;
                };
                let Some(l) = t.lane.within(seat.way.path()) else {
                    return true;
                };
                t.lane.rest.track
                    || t.lane.chain_rests(seat.way)
                    || match spot {
                        Spot::Own => l.rest.plugin,
                        Spot::Player(n) => l.players.get(n).is_none_or(|p| p.off),
                        Spot::Module(id) => rests(&l.sound, id),
                    }
            }
        }
    }
    /// Whether a setting of a track or bus belongs to something deactivated.
    pub fn setting_rests(&self, owner: automation::Owner, p: &automation::Param) -> bool {
        use automation::{Owner, Param};
        match owner.host() {
            _ if p.project() => false,
            Owner::Bus(id) => self.routing.bus(id).is_some_and(|b| {
                b.off
                    || match p {
                        Param::Module { module, .. } | Param::Hosted { module, .. } => {
                            rests(&b.effects, *module)
                        }
                        Param::Modulator { modulator, .. } | Param::Route { modulator, .. } => {
                            let mut all = b.modulation.list.iter();
                            all.any(|m| {
                                let own = matches!(m.home, Home::Module(id) if rests(&b.effects, id));
                                m.id == *modulator && own
                            })
                        }
                        _ => false,
                    }
            }),
            Owner::Slot(..) => true,
            Owner::Track(i) | Owner::Clip(i, _) => {
                self.tracks.get(i).is_some_and(|t| t.lane.setting_rests(p))
            }
        }
    }
    /// The project as the engine sees it. Tracks, buses, clips and slots keep
    /// their places.
    pub fn awake(&self) -> Cow<'_, Self> {
        Self::heard(self.woken())
    }
    /// The same with every curve, whether it is listened to or not.
    pub fn woken(&self) -> Cow<'_, Self> {
        let mut buses = self.routing.buses.iter();
        let sleepy = |b: &routing::Bus| launcher::sweeps::drowsy(&b.sweeps);
        if !buses.any(|b| b.off || sleeps(&b.effects) || sleepy(b))
            && !self.tracks.iter().any(|t| t.lane.drowsy())
        {
            return Cow::Borrowed(self);
        }
        let mut s = self.clone();
        for t in s.tracks.iter_mut().filter(|t| t.lane.drowsy()) {
            t.lane.wake();
        }
        // The whole mix does not end because its effects are deactivated.
        if s.routing.bus(s.routing.main).is_some_and(|b| b.off) {
            s.routing.main = 0;
        }
        s.routing.buses.iter_mut().for_each(routing::Bus::wake);
        Cow::Owned(s)
    }
}

/// What is deactivated on every track and bus, in short, where each of them goes
/// and which devices play there. Where that differs between two states of a
/// project, the engine fades from one to the other.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Marks {
    pub tracks: Vec<u64>,
    pub buses: Vec<(u16, u64)>,
    /// Of the tracks, then of the buses.
    ways: Vec<Goes>,
    inserts: Vec<Vec<(usize, Fx, u64)>>,
    /// The devices of the tracks, then of the buses.
    racks: Vec<Racks>,
}
/// A device that plays: where it is, what it is built from and whether it is
/// late.
#[derive(Clone, Debug, PartialEq)]
struct Seat {
    id: u16,
    /// The container that it is in, and its chain.
    within: Option<(u16, usize)>,
    built: u64,
    late: bool,
}
/// All of a sound in their order.
fn seats(p: &sound::Patch, rate: Rate) -> Vec<Seat> {
    fn all(list: &[sound::Module], within: Option<(u16, usize)>, rate: Rate, out: &mut Vec<Seat>) {
        for m in list.iter().filter(|m| m.on && !m.off) {
            let mut hash = DefaultHasher::new();
            (m.kind as usize, m.routing as usize, m.chains.len()).hash(&mut hash);
            let built = m.params.iter().enumerate().filter(|(i, _)| m.settled(*i));
            built.for_each(|(i, v)| (i, v.to_bits()).hash(&mut hash));
            let late = m.latency_at(rate) > 0;
            out.push(Seat { id: m.id, within, built: hash.finish(), late });
            for (i, c) in m.chains.iter().enumerate() {
                all(c, Some((m.id, i)), rate, out);
            }
        }
    }
    let mut out = vec![];
    if p.enabled {
        all(&p.modules, None, rate, &mut out);
    }
    out
}
/// Whether one sound becomes the other by devices that come and go alone. Each of
/// them does so softly in its place, and nothing around it notices. Where anything
/// is late, the whole sound moves.
fn mild(new: &[Seat], old: &[Seat]) -> bool {
    if new == old {
        return true;
    }
    let known = |list: &[Seat], s: &Seat| list.iter().any(|x| x.id == s.id);
    let both = new.iter().filter(|s| known(old, s));
    let late = |list: &[Seat], other: &[Seat]| {
        list.iter().any(|s| s.late && (s.within.is_none() || !known(other, s)))
    };
    both.eq(old.iter().filter(|s| known(new, s))) && !late(new, old) && !late(old, new)
}
/// The sounds of a track and of every chain of its container, and what else
/// there is in those chains.
#[derive(Clone, Debug, Default, PartialEq)]
struct Racks {
    sounds: Vec<Vec<Seat>>,
    beside: u64,
}
impl Racks {
    fn of(l: &Lane, rate: Rate) -> Self {
        fn all(l: &Lane, rate: Rate, out: &mut Racks, hash: &mut DefaultHasher) {
            out.sounds.push(seats(&l.sound, rate));
            for c in l.rig.iter().flat_map(|r| &r.cells) {
                (c.id, c.on, inserts(&c.lane)).hash(hash);
                all(&c.lane, rate, out, hash);
            }
        }
        let (mut out, mut hash) = (Self::default(), DefaultHasher::new());
        all(l, rate, &mut out, &mut hash);
        out.beside = hash.finish();
        out
    }
    fn mild(&self, old: &Self) -> bool {
        let same = self.beside == old.beside && self.sounds.len() == old.sounds.len();
        same && self.sounds.iter().zip(&old.sounds).all(|(a, b)| mild(a, b))
    }
}
/// The inserts of a track that are on, in their order, and how late each echo
/// comes. They begin with nothing in them.
fn inserts(l: &Lane) -> Vec<(usize, Fx, u64)> {
    let quick = (usize::MAX, l.fx, 0);
    let time = |d: &Device| if d.fx == Fx::Delay { d.amount.to_bits() } else { 0 };
    let all = l.chain.iter().enumerate().filter(|(_, d)| d.enabled && !d.off);
    let all = all.map(|(i, d)| (i, d.fx, time(d)));
    [quick].into_iter().chain(all).filter(|d| d.1 != Fx::Dry).collect()
}
/// Where a track or bus goes: its output, and its sends with their taps.
#[derive(Clone, Debug, Default, PartialEq)]
struct Goes(routing::Output, Vec<(u16, bool)>);
impl Goes {
    fn of(out: routing::Output, sends: &[routing::Send]) -> Self {
        Self(out, sends.iter().map(|s| (s.bus, s.pre)).collect())
    }
    /// Something that it went to has no more of it. A send that comes opens by
    /// itself.
    fn lost(&self, old: &Self) -> bool {
        self.0 != old.0 || old.1.iter().any(|s| !self.1.contains(s))
    }
}
impl Marks {
    pub fn of(s: &Session) -> Self {
        let resting = |hash: &mut DefaultHasher, p: &sound::Patch| {
            let all = (0..p.len()).filter_map(|i| p.module(i));
            all.filter(|m| m.off).for_each(|m| m.id.hash(hash));
        };
        // Every chain in a container, with the way to it by the order in which
        // they come.
        fn within(hash: &mut DefaultHasher, l: &Lane, own: &dyn Fn(&mut DefaultHasher, &Lane)) {
            own(hash, l);
            let Some(r) = &l.rig else { return };
            ("container", r.off).hash(hash);
            for c in &r.cells {
                (c.id, c.off, c.lane.rest.instrument, c.lane.rest.plugin).hash(hash);
                c.lane.rest.patch.hash(hash);
                for (i, _) in c.lane.players.iter().enumerate().filter(|p| p.1.off) {
                    ("player", i).hash(hash);
                }
                within(hash, &c.lane, own);
            }
        }
        let inside = |hash: &mut DefaultHasher, l: &Lane| {
            within(hash, l, &|hash, l| {
                for (i, _) in l.effects().iter().enumerate().filter(|d| d.1.off) {
                    ("notes", i).hash(hash);
                }
                resting(hash, &l.sound);
            });
        };
        let track = |t: &Track| {
            let (l, mut hash) = (&t.lane, DefaultHasher::new());
            if !l.drowsy() {
                return 0;
            }
            (l.rest.track, l.rest.instrument, l.rest.plugin, l.rest.patch).hash(&mut hash);
            for (i, _) in l.chain.iter().enumerate().filter(|d| d.1.off) {
                ("chain", i).hash(&mut hash);
            }
            for (i, _) in l.players.iter().enumerate().filter(|p| p.1.off) {
                ("player", i).hash(&mut hash);
            }
            inside(&mut hash, l);
            for c in l.clips.iter().filter(|c| c.off) {
                (c.start, c.offset, c.len).hash(&mut hash);
            }
            hash.finish()
        };
        let racks = s.tracks.iter().map(|t| Racks::of(&t.lane, s.rate));
        let beds = s.routing.buses.iter().map(|b| Racks {
            sounds: vec![seats(&b.effects, s.rate)],
            beside: 0,
        });
        let bus = |b: &routing::Bus| {
            let mut hash = DefaultHasher::new();
            b.off.hash(&mut hash);
            resting(&mut hash, &b.effects);
            (b.id, hash.finish())
        };
        let tracks = s.tracks.iter().map(|t| &t.lane.routing);
        let tracks = tracks.map(|c| Goes::of(c.output, &c.sends));
        let buses = s.routing.buses.iter();
        let buses = buses.map(|b| Goes::of(b.output, &b.sends));
        Self {
            ways: tracks.chain(buses).collect(),
            inserts: s.tracks.iter().map(|t| inserts(&t.lane)).collect(),
            racks: racks.chain(beds).collect(),
            tracks: s.tracks.iter().map(track).collect(),
            buses: s.routing.buses.iter().map(bus).collect(),
        }
    }
}
/// Tracks, by place, and buses where something is deactivated or comes back.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Turning {
    pub tracks: Vec<usize>,
    pub buses: Vec<u16>,
}
impl Turning {
    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty() && self.buses.is_empty()
    }
}
impl Marks {
    /// How late the devices of a track are, which has to be another track for
    /// the listener as well: it goes on at another moment.
    pub fn pace(&mut self, track: usize, late: [usize; 3]) {
        if late != [0; 3] {
            let mut hash = DefaultHasher::new();
            (self.tracks[track], late).hash(&mut hash);
            self.tracks[track] = hash.finish();
        }
    }
    /// Give these and those of the other part of a project the same of every
    /// track, as it is where it plays. `there` tells whether that is the other
    /// part.
    pub fn share(&mut self, other: &mut Self, there: impl Fn(usize) -> bool) {
        for (i, (own, other)) in self.tracks.iter_mut().zip(&mut other.tracks).enumerate() {
            let (to, from) = if there(i) { (own, other) } else { (other, own) };
            *to = *from;
        }
    }
    /// Where this state differs from another one.
    pub fn against(&self, old: &Self) -> Turning {
        let lost = |i: usize, j: usize| match (self.ways.get(i), old.ways.get(j)) {
            (Some(new), Some(old)) => new.lost(old),
            _ => false,
        };
        let wild = |i: usize, j: usize| match (self.racks.get(i), old.racks.get(j)) {
            (Some(new), Some(old)) => !new.mild(old),
            _ => false,
        };
        let other = |i: usize| self.inserts.get(i) != old.inserts.get(i) || wild(i, i);
        let pairs = self.tracks.iter().zip(&old.tracks).enumerate();
        let places: HashMap<u16, usize> = old.buses.iter().map(|b| b.0).zip(0..).collect();
        let (here, there) = (self.tracks.len(), old.tracks.len());
        let known = |(i, b): &(usize, &(u16, u64))| {
            let j = places.get(&b.0);
            j.is_some_and(|&j| {
                let (i, j) = (here + i, there + j);
                old.buses[j - there].1 != b.1 || lost(i, j) || wild(i, j)
            })
        };
        Turning {
            tracks: pairs.filter(|(i, (a, b))| a != b || lost(*i, *i) || other(*i)).map(|x| x.0).collect(),
            buses: self.buses.iter().enumerate().filter(known).map(|b| b.1 .0).collect(),
        }
    }
}
