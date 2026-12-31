// SPDX-License-Identifier: GPL-3.0-or-later
//! What the devices of a rack listen to, each on its own.
//!
//! A device that can take a key takes that of its channel, until it is given a
//! source of its own. Those of other tracks and buses come from the router, a
//! block at a time. The two that need nobody else are taken here: what comes
//! into the rack itself, and an input of the audio device.
use super::{link::KeyRing, *};
use crate::audio::{
    before::Inlet,
    automation::Owner,
    io::{bay::Bay, Jack},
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
    /// No source at all, for modules of a patch, which would go by another one.
    pub const NOTHING: Self = Self {
        key: Key::None,
        ..Self::OWN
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
    /// Behind the fader of a track or bus.
    pub fn at(key: Key) -> Option<Self> {
        (key != Key::None).then_some(Self { key, ..Self::OWN })
    }
    /// A track behind its fader, by its number, which is all that modulators
    /// and patches of older projects have.
    pub fn track(id: u16) -> Option<Self> {
        (id != 0).then_some(Self {
            key: Key::Track(id),
            ..Self::OWN
        })
    }
    pub fn plain(&self) -> Option<u16> {
        match *self {
            Self {
                key: Key::Track(id),
                pre: false,
                first: false,
            } => Some(id),
            _ => None,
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
            let hosted = m.hosted.iter().flat_map(|p| p.ears()).map(|t| t.1);
            for ear in m.ear().into_iter().chain(hosted) {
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
    /// For one that is an input.
    inlet: Inlet,
}
impl Ring {
    pub fn all(patch: &Patch, latency: usize) -> Vec<Self> {
        let new = |ear| Self {
            ear,
            ring: KeyRing::new(latency),
            inlet: Inlet::default(),
        };
        list(patch).into_iter().map(new).collect()
    }
    /// Frames are about to go through the rack.
    pub fn take(&mut self, buf: &[f32]) {
        match self.ear.key {
            Key::Own => self.ring.write(buf),
            Key::Input(_) => {
                let inlet = &mut self.inlet;
                let frames = buf.len() / 2;
                self.ring.fill(|put| inlet.read(frames, |_, x| put(x)));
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
                e.inlet.plug(owner, way, jack, bay);
            }
        }
    }
}
