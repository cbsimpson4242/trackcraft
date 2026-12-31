// SPDX-License-Identifier: GPL-3.0-or-later
//! What modules of a patch hear of others: a track, a bus or an input of the
//! audio device, each module on its own.
//!
//! In older projects all of them hear the track that the first one names. That
//! stays so for those without a source of their own.
use super::{
    super::{
        before::{Heard, Inlet},
        plugins::Tap as Ear,
        routing::Key,
        BLOCK,
    },
    engine::{safe, Buf, N},
    Engine, Kind, Node, Patch,
};
use crate::session::Session;

/// One source for a block.
pub(super) struct Side {
    ear: Ear,
    /// Where it is found in this mix.
    heard: Option<Heard>,
    inlet: Option<Inlet>,
    /// What came for this block, and how far that has been heard.
    block: Vec<[f32; 2]>,
    at: usize,
    /// The frames at hand.
    pub key: Box<[Buf; 2]>,
}
impl Side {
    /// It is a connector of the audio device.
    pub fn wired(&self) -> bool {
        self.inlet.is_some()
    }
    /// The next frames, for an engine that works on `times` samples in each.
    pub fn listen(&mut self, frames: usize, times: usize) {
        let key = &mut self.key;
        let mut put = |i: usize, x: [f32; 2]| {
            for (key, x) in key.iter_mut().zip(x) {
                key[i * times..][..times].fill(safe(x));
            }
        };
        if let Some(inlet) = &mut self.inlet {
            return inlet.read(frames, put);
        }
        for i in 0..frames {
            put(i, self.block.get(self.at).copied().unwrap_or_default());
            self.at += 1;
        }
    }
}
/// All that a patch hears, each once.
pub(super) fn of(patch: &Patch) -> Vec<Side> {
    let mut out: Vec<Side> = vec![];
    for ear in patch.nodes.iter().filter_map(|n| patch.hears(n)) {
        if out.iter().all(|s| s.ear != ear) {
            out.push(Side {
                ear,
                heard: None,
                inlet: ear.jack().map(|_| Inlet::default()),
                block: Vec::with_capacity(BLOCK * 8),
                at: 0,
                key: Box::new([[0.; N]; 2]),
            });
        }
    }
    out
}
pub(super) fn which(patch: &Patch, all: &[Side], id: u16) -> Option<usize> {
    let ear = patch.hears(patch.node(id)?)?;
    all.iter().position(|s| s.ear == ear)
}

impl Node {
    /// The source that this one names, whoever goes by it.
    pub fn ear(&self) -> Option<Ear> {
        let id = *self.params.first()? as u16;
        let ear = self.tap.or(Ear::track(id));
        ear.filter(|e| self.kind == Kind::Sidechain && *e != Ear::NOTHING)
    }
    pub(super) fn valid_ear(&self) -> bool {
        self.tap.is_none_or(|t| {
            self.kind == Kind::Sidechain
                && self.params.first() == Some(&0.)
                && (t.valid() && t.key != Key::Own || t == Ear::NOTHING)
        })
    }
}
impl Patch {
    /// The first of those that go by a track in the way of older projects.
    fn leader(&self) -> Option<&Node> {
        let mut all = self.nodes.iter();
        all.find(|n| n.kind == Kind::Sidechain && n.tap.is_none())
    }
    /// What a module really hears.
    pub fn hears(&self, n: &Node) -> Option<Ear> {
        match n.kind == Kind::Sidechain && n.tap.is_none() {
            true => self.leader()?.ear(),
            false => n.ear(),
        }
    }
    /// Give a module a source. Alone with a track behind its fader, it is kept
    /// as it always was. The others go on hearing what they heard. One without
    /// a source among others says so, or it would go by the first of them.
    pub fn listen_to(&mut self, id: u16, ear: Option<Ear>) {
        let lead = self.leader().map(|n| n.id);
        let alone = lead.is_none_or(|n| n == id);
        let heard = self.leader().and_then(|n| n.ear());
        let mut rest = self.nodes.iter();
        let others = rest.any(|n| n.id != id && n.kind == Kind::Sidechain && n.tap.is_none());
        for n in self.nodes.iter_mut().filter(|n| n.kind == Kind::Sidechain) {
            if n.id == id {
                (n.params[0], n.tap) = match ear.and_then(|e| e.plain()) {
                    Some(track) if alone && !others => (f32::from(track), None),
                    _ if ear.is_none() && alone && !others => (0., None),
                    _ => (0., Some(ear.unwrap_or(Ear::NOTHING))),
                };
            } else if n.tap.is_none() && lead == Some(id) {
                // It went by the one that changes now.
                (n.params[0], n.tap) = (0., Some(heard.unwrap_or(Ear::NOTHING)));
            }
        }
    }
}
impl Engine {
    /// Find all that is heard in the project of this mix.
    pub(in crate::audio) fn seek_sides(&mut self, s: &Session) {
        for side in &mut self.sides {
            side.heard = Heard::find(s, side.ear);
        }
    }
    /// What others played, for the next frames.
    pub(in crate::audio) fn feed<'a>(&mut self, of: impl Fn(Heard) -> &'a [f32]) {
        for side in &mut self.sides {
            if let Some(heard) = side.heard {
                side.fill(of(heard));
            }
        }
    }
    pub(super) fn plug_sides(&mut self, place: Option<&super::gear::Place>) {
        for side in &mut self.sides {
            if let (Some(jack), Some(inlet)) = (side.ear.jack(), &mut side.inlet) {
                match place {
                    Some(p) => inlet.plug(p.seat.0, p.seat.1, jack, &p.bay),
                    None => *inlet = Inlet::default(),
                }
            }
        }
    }
    #[cfg(test)]
    pub fn feed_all(&mut self, stem: &[f32]) {
        self.sides.iter_mut().for_each(|s| s.fill(stem));
    }
    /// It hears something outside of its track.
    pub(in crate::audio) fn apart(&self) -> bool {
        self.sides.iter().any(|s| s.heard.is_some())
    }
    /// Where all that it hears is, in the mix that it is in.
    #[cfg(test)]
    pub(in crate::audio) fn found(&self) -> Vec<Heard> {
        self.sides.iter().filter_map(|s| s.heard).collect()
    }
    #[cfg(test)]
    pub fn listens_to(&self) -> Vec<Ear> {
        self.sides.iter().map(|s| s.ear).collect()
    }
}
impl Side {
    fn fill(&mut self, stem: &[f32]) {
        self.block.clear();
        let frames = stem.chunks_exact(2).take(self.block.capacity());
        self.block.extend(frames.map(|f| [f[0], f[1]]));
        self.at = 0;
    }
}
