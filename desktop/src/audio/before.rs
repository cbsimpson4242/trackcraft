// SPDX-License-Identifier: GPL-3.0-or-later
//! What modulators and modules of patches hear of others.
//!
//! They hear the block before, so they never decide the order in which tracks
//! and buses are worked out, and no ring can come from them. A track behind its
//! fader is heard as it always was. Everything else is taken from the router,
//! which is there for it even where nothing else needs one.
use super::{
    automation::Owner,
    io::{
        bay::{Bay, Loop},
        Jack,
    },
    modulation::Modulators,
    plugins::{sides::Sides, Host, Plugin, Tap},
    routing::{Key, Router},
    sound::{self, overheard::Over},
    BLOCK,
};
use crate::session::{rate::Rate, rest::Marks, rig::Way, Lane, Session};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    sync::Arc,
};
use trackcraft_native::mixer::BlockMixer;

/// Where one of them finds its source.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Heard {
    /// A track behind its fader, by position.
    Track(usize),
    /// Any other place at a track or a bus, by its node.
    Node(usize, Tap),
}
impl Heard {
    /// None for what is not there, and for what needs no one else.
    pub fn find(s: &Session, tap: Tap) -> Option<Self> {
        Some(match tap.key {
            Key::Track(id) => {
                let mut all = s.tracks.iter();
                let at = all.position(|t| id != 0 && t.lane.routing.id == id)?;
                match tap.pre || tap.first {
                    false => Self::Track(at),
                    true => Self::Node(at, tap),
                }
            }
            Key::Bus(id) => Self::Node(s.tracks.len() + s.routing.index(id)?, tap),
            _ => return None,
        })
    }
    /// What it played in the last block, where there may be no router.
    pub fn of<'a>(self, router: Option<&'a Router>, mixer: &'a BlockMixer) -> &'a [f32] {
        match (router, self) {
            (Some(router), _) => router.aside(self),
            (None, Self::Track(i)) => mixer.stem(i).unwrap_or(&[]),
            (None, Self::Node(..)) => &[],
        }
    }
}
/// Everything on a track or bus whose sound hears something else, with what it
/// hears. Another source comes in at once, so where these differ between two
/// states of a project the engine fades from one to the other.
pub(crate) fn mark(s: &Session, marks: &mut Marks) {
    type Heard = (&'static str, u16, usize, Tap);
    let sound = |all: &mut Vec<Heard>, p: &sound::Patch| {
        for m in (0..p.len()).filter_map(|i| p.module(i)).filter(|m| m.on) {
            all.extend(m.ear().map(|t| ("device", m.id, 0, t)));
            let sides = m.hosted.iter().flat_map(|p| p.ears());
            all.extend(sides.map(|(at, t)| ("plug-in", m.id, at, t)));
        }
    };
    for (t, mark) in s.tracks.iter().zip(&mut marks.tracks) {
        let mut all: Vec<Heard> = vec![];
        for l in t.lane.lanes() {
            sound(&mut all, &l.sound);
            for n in &l.modular.nodes {
                all.extend(l.modular.hears(n).map(|t| ("module", n.id, 0, t)));
            }
            let own = l.plugin.iter().chain(l.players.iter().map(|p| &p.plugin));
            for (i, p) in own.enumerate() {
                all.extend(p.ears().map(|(at, t)| ("ahead", i as u16, at, t)));
            }
        }
        blend(mark, &all);
    }
    for (b, mark) in s.routing.buses.iter().zip(&mut marks.buses) {
        let mut all: Vec<Heard> = vec![];
        sound(&mut all, &b.effects);
        blend(&mut mark.1, &all);
    }
}
/// Nothing is another project than it was if nobody in it listens.
fn blend(mark: &mut u64, all: &[impl Hash]) {
    if !all.is_empty() {
        let mut hash = DefaultHasher::new();
        *mark ^= {
            all.hash(&mut hash);
            hash.finish()
        };
    }
}
/// The side inputs of a plug-in that has to be ahead of the sound of its track:
/// an instrument, or one that makes notes for it. It hears the block before.
pub(super) struct Asides {
    all: Vec<Aside>,
    which: u32,
    pcm: Vec<f32>,
}
struct Aside {
    at: usize,
    tap: Tap,
    heard: Option<Heard>,
    inlet: Inlet,
    block: Vec<f32>,
    done: usize,
}
impl Asides {
    /// As the plug-in turned out to be in this mix.
    pub fn new(s: &Session, plugin: &Plugin, host: &Host) -> Self {
        let mut plugin = plugin.clone();
        plugin.note_at(host.has().clone(), s.rate);
        let new = |(at, tap)| Aside {
            at,
            tap,
            heard: Heard::find(s, tap),
            inlet: Inlet::default(),
            block: Vec::with_capacity(BLOCK * 2),
            done: 0,
        };
        let all: Vec<_> = plugin.ears().map(new).collect();
        Self {
            which: plugin.side_bits(),
            pcm: Vec::with_capacity(all.len() * BLOCK * 2),
            all,
        }
    }
    pub fn apart(&self) -> bool {
        self.all.iter().any(|a| a.heard.is_some())
    }
    pub fn wired(&self) -> bool {
        self.all.iter().any(|a| a.tap.jack().is_some())
    }
    pub fn plug(&mut self, owner: Owner, chain: Way, bay: &Bay) {
        for a in &mut self.all {
            if let Some(jack) = a.tap.jack() {
                a.inlet.plug(owner, chain, jack, bay);
            }
        }
    }
    pub fn feed<'a>(&mut self, of: impl Fn(Heard) -> &'a [f32]) {
        for a in &mut self.all {
            a.block.clear();
            a.done = 0;
            if let Some(heard) = a.heard {
                let stem = of(heard);
                let room = stem.len().min(a.block.capacity());
                a.block.extend_from_slice(&stem[..room]);
            }
        }
    }
    /// The next frames for the plug-in, up to a block of them.
    pub fn take(&mut self, frames: usize) -> Sides<'_> {
        self.pcm.clear();
        for a in &mut self.all {
            let from = self.pcm.len();
            self.pcm.resize(from + frames * 2, 0.);
            let to = &mut self.pcm[from..];
            if a.tap.jack().is_some() {
                a.inlet
                    .read(frames, |i, x| to[i * 2..][..2].copy_from_slice(&x));
                continue;
            }
            let rest = &a.block[a.done.min(a.block.len())..];
            for (y, x) in to.iter_mut().zip(rest) {
                *y = if x.is_finite() { *x } else { 0. };
            }
            a.done += frames * 2;
        }
        Sides {
            which: self.which,
            pcm: &self.pcm,
        }
    }
}
impl Asides {
    /// The frames that were taken last, for whoever looks at one of the inputs.
    pub fn show(&self, over: &mut Over, rate: Rate, dst: &mut [f32]) {
        let n = dst.len();
        let at = self.all.iter().position(|a| a.at == over.side());
        let key = at.and_then(|at| self.pcm.get(at * n..(at + 1) * n));
        over.run(rate, dst, |i| key.map_or([0.; 2], |k| [k[i * 2], k[i * 2 + 1]]));
    }
}
/// The sources of everything in a chain of a track that hears the block before.
/// What is switched off has none.
pub(super) fn chain(l: &Lane) -> impl Iterator<Item = Tap> + '_ {
    let nodes = l.modular.nodes.iter().filter(|_| l.modular.enabled);
    let nodes = nodes.filter(|n| n.on).filter_map(|n| n.ear());
    let players = l.players.iter().filter(|p| p.on).map(|p| &p.plugin);
    let own = l.plugin.iter().filter(|p| !l.bypass && p.instrument());
    let hosts = players.chain(own).flat_map(|p| p.ears()).map(|t| t.1);
    list(&l.modulation).chain(nodes).chain(hosts)
}
pub(super) fn list(all: &Modulators) -> impl Iterator<Item = Tap> + '_ {
    all.list.iter().filter(|m| m.on).filter_map(|m| m.ear())
}
/// Places of the router that somebody in a project hears like this.
pub(crate) fn all(s: &Session) -> Vec<(Tap, usize)> {
    let lanes = s.tracks.iter().flat_map(|t| t.lane.lanes());
    let mut taps: Vec<Tap> = lanes.flat_map(chain).collect();
    for b in &s.routing.buses {
        taps.extend(list(&b.modulation));
    }
    taps.extend(list(&s.routing.master.modulation));
    let place = |tap| match Heard::find(s, tap)? {
        Heard::Node(i, tap) => Some((tap, i)),
        Heard::Track(_) => None,
    };
    let mut out: Vec<(Tap, usize)> = vec![];
    for found in taps.into_iter().filter_map(place) {
        if !out.contains(&found) {
            out.push(found);
        }
    }
    out
}

/// An input of the audio device, read a block at a time. What comes in belongs
/// to the mix that was heard then, so it is late by what waits for the speakers.
#[derive(Default)]
pub(super) struct Inlet {
    way: Option<Arc<Loop>>,
    began: u64,
    done: u64,
}
impl Inlet {
    /// Everybody in a chain who hears the same input goes by one loop.
    pub fn plug(&mut self, owner: Owner, chain: Way, jack: Jack, bay: &Bay) {
        self.way = bay.find_key(owner, chain, jack);
        self.began = u64::MAX;
    }
    /// The next frames, one by one. Without a device there is silence.
    pub fn read(&mut self, frames: usize, mut to: impl FnMut(usize, [f32; 2])) {
        let Some(way) = &self.way else {
            return (0..frames).for_each(|i| to(i, [0.; 2]));
        };
        if way.now() != self.began {
            (self.began, self.done) = (way.now(), 0);
        }
        let from = self.began.wrapping_add(self.done);
        for i in 0..frames {
            to(i, way.hear(from.wrapping_add(i as u64)));
        }
        self.done += frames as u64;
        way.heard(self.began.wrapping_add(self.done));
    }
}
