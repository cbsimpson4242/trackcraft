// SPDX-License-Identifier: GPL-3.0-or-later
//! Deactivation. Unlike a muted track or a bypassed device, what is
//! deactivated is not there for the engine: it takes no processing, adds no
//! latency and is left out of the work plan. The project keeps everything
//! about it. `awake` is the project as the engine sees it, with every
//! deactivated part taken out and nothing else changed.
use super::*;
use crate::audio::{
    automation,
    modulation::{self, Home},
    routing, sound,
};
use std::{
    borrow::Cow,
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
impl Lane {
    /// Nothing of the track sounds for the notes it plays: neither a hosted
    /// instrument nor the program's own. Notes that were printed to audio need
    /// no instrument.
    pub fn hollow(&self) -> bool {
        let printed = self.has_appended_audio || self.effect_print.is_some();
        self.rest.instrument && !printed && self.instrument().is_none()
    }
    /// Whether any part of the track is deactivated.
    fn drowsy(&self) -> bool {
        !self.rest.is_none()
            || self.chain.iter().any(|d| d.off)
            || self.players.iter().any(|p| p.off)
            || self.effects().iter().any(|d| d.off)
            || sleeps(&self.sound)
            || self.clips.iter().any(|c| c.off)
            || self.slots.iter().flatten().flatten().any(|c| c.off)
    }
    fn effects(&self) -> &[notefx::Device] {
        self.sequence.as_ref().map_or(&[], |s| &s.fx.0)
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
                let mut all = automation::note_ids(self).into_iter().zip(self.effects());
                all.any(|(own, d)| own == id && d.off)
            }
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
            seq.fx.0.iter_mut().for_each(|d| d.on &= !d.off);
        }
        self.chain.iter_mut().for_each(|d| d.enabled &= !d.off);
        self.players.iter_mut().for_each(|p| p.on &= !p.off);
        settle(&mut self.sound);
        self.modular.enabled &= !self.rest.patch;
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
        self.chain.clear();
        self.players.clear();
        self.plugin = None;
        self.sound = Default::default();
        self.modular = Default::default();
        self.sequence = None;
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
impl routing::Bus {
    fn wake(&mut self) {
        if !self.off {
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
    /// The project as the engine sees it. Tracks, buses, clips and slots keep
    /// their places.
    pub fn awake(&self) -> Cow<'_, Self> {
        Self::heard(self.woken())
    }
    /// The same with every curve, whether it is listened to or not.
    pub fn woken(&self) -> Cow<'_, Self> {
        let mut buses = self.routing.buses.iter();
        if !buses.any(|b| b.off || sleeps(&b.effects))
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

/// What is deactivated on every track and bus, in short. Where it differs
/// between two states of a project, the engine fades from one to the other.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Marks {
    pub tracks: Vec<u64>,
    pub buses: Vec<(u16, u64)>,
}
impl Marks {
    pub fn of(s: &Session) -> Self {
        let devices = |hash: &mut DefaultHasher, p: &sound::Patch| {
            let all = (0..p.len()).filter_map(|i| p.module(i));
            all.filter(|m| m.off).for_each(|m| m.id.hash(hash));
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
            for (i, _) in l.effects().iter().enumerate().filter(|d| d.1.off) {
                ("notes", i).hash(&mut hash);
            }
            devices(&mut hash, &l.sound);
            for c in l.clips.iter().filter(|c| c.off) {
                (c.start, c.offset, c.len).hash(&mut hash);
            }
            hash.finish()
        };
        let bus = |b: &routing::Bus| {
            let mut hash = DefaultHasher::new();
            b.off.hash(&mut hash);
            devices(&mut hash, &b.effects);
            (b.id, hash.finish())
        };
        Self {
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
    /// Where this state differs from another one.
    pub fn against(&self, old: &Self) -> Turning {
        let pairs = self.tracks.iter().zip(&old.tracks).enumerate();
        let known = |b: &&(u16, u64)| old.buses.iter().any(|o| o.0 == b.0 && o.1 != b.1);
        Turning {
            tracks: pairs.filter(|(_, (a, b))| a != b).map(|x| x.0).collect(),
            buses: self.buses.iter().filter(known).map(|b| b.0).collect(),
        }
    }
}
