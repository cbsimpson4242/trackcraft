// SPDX-License-Identifier: GPL-3.0-or-later
//! What the devices of a rack listen to, each on its own.
//!
//! A device that can take a key takes that of its channel, until it is given a
//! source of its own. Those of other tracks and buses come from the router, a
//! block at a time. The two that need nobody else are taken here: what comes
//! into the rack itself, and an input of the audio device.
use super::{link::KeyRing, *};
use crate::audio::{
    automation::Owner,
    io::{
        bay::{Bay, Loop},
        Jack,
    },
    plugins::Tap as Ear,
    routing::Key,
};
use crate::session::rig::Way;

impl Ear {
    /// The sound that comes into the chain of the listener.
    pub const OWN: Self = Self {
        key: Key::Own,
        pre: false,
        first: false,
    };
    pub fn input(jack: Jack) -> Self {
        Self {
            key: Key::Input(jack),
            ..Self::OWN
        }
    }
    pub fn valid(&self) -> bool {
        match self.key {
            Key::None | Key::Track(0) | Key::Bus(0) => false,
            Key::Track(_) | Key::Bus(_) => true,
            Key::Input(jack) => jack.valid() && *self == Self::input(jack),
            Key::Own => *self == Self::OWN,
        }
    }
    /// Needs no other track or bus.
    pub fn local(&self) -> bool {
        matches!(self.key, Key::Own | Key::Input(_))
    }
    pub fn jack(&self) -> Option<Jack> {
        match self.key {
            Key::Input(jack) => Some(jack),
            _ => None,
        }
    }
}

impl Kind {
    /// Whether some setting of it makes it listen to a key.
    pub fn takes_key(self) -> bool {
        self.key_setting().is_some()
    }
    /// The setting that chooses between the signal of the device and a key, and
    /// its value for the key.
    pub fn key_setting(self) -> Option<(usize, f32)> {
        match self {
            Kind::Vocoder => Some((2, 3.)),
            Kind::Ladder | Kind::FilterPair => Some((filters::outside(self), 1.)),
            _ => dynamics::outside(self.specs()).map(|i| (i, 1.)),
        }
    }
    /// The setting that lets the key itself be heard, where there is one.
    pub fn listen_setting(self) -> Option<usize> {
        dynamics::outside(self.specs())?;
        self.specs().iter().position(|s| s.name == "SC listen")
    }
}
impl Module {
    /// It asks for a key, of its channel or of its own.
    pub fn asks(&self) -> bool {
        catalog::listens(self.kind, &self.params)
    }
    /// What it listens to on its own, while it does.
    pub fn ear(&self) -> Option<Ear> {
        self.tap.filter(|_| self.kind == Kind::Receiver || self.asks())
    }
}

/// Every source that something in a patch has on its own, once each, in the
/// order of the signal. What is switched off has none.
pub(super) fn list(patch: &Patch) -> Vec<Ear> {
    fn walk(list: &[Module], out: &mut Vec<Ear>) {
        for m in list.iter().filter(|m| m.on) {
            let hosted = m.hosted.as_deref().filter(|p| p.has().side);
            for ear in m.ear().into_iter().chain(hosted.and_then(|p| p.key)) {
                if !out.contains(&ear) {
                    out.push(ear);
                }
            }
            m.chains.iter().for_each(|c| walk(c, out));
        }
    }
    let mut out = vec![];
    if patch.enabled {
        walk(&patch.modules, &mut out);
    }
    out
}
/// The inputs of the audio device among them.
pub fn jacks(patch: &Patch) -> impl Iterator<Item = Jack> {
    list(patch).into_iter().filter_map(|e| e.jack())
}

/// One source, with enough of its past for devices that hear their input late.
pub(super) struct Ring {
    pub ear: Ear,
    pub ring: KeyRing,
    /// The input that it is, how much of the block at hand has come from there,
    /// and where that block began.
    way: Option<Arc<Loop>>,
    began: u64,
    done: u64,
}
impl Ring {
    pub fn all(patch: &Patch, latency: usize) -> Vec<Self> {
        let new = |ear| Self {
            ear,
            ring: KeyRing::new(latency),
            way: None,
            began: u64::MAX,
            done: 0,
        };
        list(patch).into_iter().map(new).collect()
    }
    /// Frames are about to go through the rack.
    pub fn take(&mut self, buf: &[f32]) {
        match self.ear.key {
            Key::Own => self.ring.write(buf),
            Key::Input(_) => {
                let frames = buf.len() / 2;
                let Some(way) = &self.way else {
                    return self.ring.fill(frames, |_| [0.; 2]);
                };
                if way.now() != self.began {
                    (self.began, self.done) = (way.now(), 0);
                }
                let from = self.began.wrapping_add(self.done);
                self.ring
                    .fill(frames, |i| way.hear(from.wrapping_add(i as u64)));
                self.done += frames as u64;
                way.heard(self.began.wrapping_add(self.done));
            }
            _ => {}
        }
    }
}

impl Rack {
    /// What its devices listen to, one by one.
    pub(in crate::audio) fn ears(&self) -> impl Iterator<Item = Ear> + '_ {
        self.ears.iter().map(|e| e.ear)
    }
    /// Whether one of these is another track or a bus.
    pub(in crate::audio) fn eared(&self) -> bool {
        self.ears().any(|e| !e.local())
    }
    /// What the ear with this number hears in the frames that come next.
    pub(in crate::audio) fn listen(&mut self, ear: usize, key: &[f32]) {
        if let Some(e) = self.ears.get_mut(ear) {
            e.ring.write(key);
        }
    }
    pub(super) fn rewind_ears(&mut self, frames: usize) {
        for e in self.ears.iter_mut().filter(|e| !e.ear.local()) {
            e.ring.back(frames);
        }
    }
    /// Go on with what waits in the rings of a rack that listens to the same.
    pub(super) fn adopt_ears(&mut self, old: &mut Self) {
        for (new, old) in self.ears.iter_mut().zip(&mut old.ears) {
            std::mem::swap(&mut new.ring, &mut old.ring);
        }
    }
    /// Connect those that hear an input.
    pub(super) fn plug_ears(&mut self, owner: Owner, way: Way, bay: &Bay) {
        for e in &mut self.ears {
            if let Some(jack) = e.ear.jack() {
                e.way = bay.find_key(owner, way, jack);
                e.began = u64::MAX;
            }
        }
    }
}
