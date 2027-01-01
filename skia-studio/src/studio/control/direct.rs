// SPDX-License-Identifier: GPL-3.0-or-later
//! The short way of a key from its port to the sound.
//!
//! The windows look at what has come only when they draw, which is too late for
//! whoever plays. So the thread that reads a port hands each message to the
//! tracks that are played live by itself, and tells the windows about it, which
//! then do all the rest with it. A message that may belong to something else,
//! such as a mapping, a pad of a surface or a script, is left to the windows,
//! which alone know what becomes of it.
use super::{profile::Profile, *};
use crate::{
    audio::Board,
    session::{
        control::Signal,
        mpe::{Resolver, Zones},
        LiveMidi,
    },
};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// What a port may send that is not for the tracks.
#[derive(Clone, Default)]
pub struct Wall {
    /// Nothing of it goes the short way.
    pub all: bool,
    /// What mappings listen to. No channel stands for each of them.
    pub mapped: Vec<(Option<u8>, Signal)>,
    pub profile: Option<Arc<Profile>>,
}
impl PartialEq for Wall {
    fn eq(&self, other: &Self) -> bool {
        let same = match (&self.profile, &other.profile) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        same && self.all == other.all && self.mapped == other.mapped
    }
}
impl Wall {
    /// Whether something else may want this message.
    fn stops(&self, m: LiveMidi) -> bool {
        if self.all {
            return true;
        }
        let channel = m.channel() & 15;
        let signals: [Option<Signal>; 2] = match m {
            LiveMidi::On { key, .. } | LiveMidi::Off { key, .. } | LiveMidi::Lift { key, .. } => {
                [Some(Signal::Note(key)), None]
            }
            LiveMidi::Control { control, .. } => {
                let pair = (control < 64).then_some(Signal::Fine(control & 31));
                [Some(Signal::Cc(control)), pair]
            }
            LiveMidi::Bend { .. } => [Some(Signal::Bend), None],
            LiveMidi::Pressure { key: None, .. } => [Some(Signal::Pressure), None],
            _ => [None, None],
        };
        // These belong to a number that was told before.
        let entry = matches!(m, LiveMidi::Control { control: 6 | 38 | 96..=101, .. });
        let on = |c: &Option<u8>| c.is_none_or(|c| c == channel);
        let mapped = |x: &(Option<u8>, Signal)| {
            let number = entry && matches!(x.1, Signal::Nrpn(_));
            on(&x.0) && (number || signals.contains(&Some(x.1)))
        };
        let surface = |p: &Arc<Profile>| {
            let mine = |s: &Signal| p.find(channel, *s).is_some() || p.pad(channel, *s).is_some();
            let up = match m {
                // A release goes the way of its key.
                LiveMidi::Lift { channel, key, .. } => LiveMidi::Off { channel, key },
                m => m,
            };
            entry || p.takes(up) || signals.iter().flatten().any(mine)
        };
        self.mapped.iter().any(mapped) || self.profile.as_ref().is_some_and(surface)
    }
}

struct Gate {
    board: Board,
    /// The name of the port, and its first channel.
    port: (String, u8),
    resolver: Resolver,
    wall: Wall,
    /// The tracks are to be heard.
    open: bool,
}
/// The short way of one port. Its thread and the windows each have one end.
#[derive(Clone)]
pub struct Direct(Arc<Mutex<Gate>>);
impl Direct {
    pub fn new(port: &str, slot: usize, zones: Zones) -> Self {
        let wall = Wall {
            all: true,
            ..Wall::default()
        };
        Self(Arc::new(Mutex::new(Gate {
            board: Board::default(),
            port: (port.into(), (slot * 16) as u8),
            resolver: Resolver::new(zones),
            wall,
            open: false,
        })))
    }
    fn get(&self) -> MutexGuard<'_, Gate> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
    /// A message came. True if tracks play it already.
    pub fn hear(&self, at: Instant, m: LiveMidi) -> bool {
        let mut gate = self.get();
        let gate = &mut *gate;
        if gate.wall.stops(m) {
            return false;
        }
        let (port, base) = (gate.port.0.as_str(), gate.port.1);
        let (board, open) = (&gate.board, gate.open);
        let mut any = false;
        gate.resolver.feed(m, |m| {
            let m = m.on_channel(base + m.channel() % 16);
            any |= open && board.play(Some(port), m, at);
        });
        any
    }
    /// What holds from now on. `known` is how the windows read the port so far.
    pub fn set(&self, board: &Board, wall: Wall, open: bool, known: &Resolver) {
        let mut gate = self.get();
        if gate.wall.all && !wall.all {
            // It has heard nothing for a while.
            gate.resolver = known.clone();
        }
        gate.board = board.clone();
        (gate.wall, gate.open) = (wall, open);
    }
    pub fn zones(&self, zones: Zones) {
        self.get().resolver = Resolver::new(zones);
    }
}
impl Studio {
    /// Tell the threads that read ports what is played now.
    pub(in crate::studio) fn direct_tick(&mut self, board: &Board) {
        let open = self.midi.monitor;
        for slot in self.control.ports.slots() {
            let id = self.control.ports.id_of(slot).to_string();
            if id.is_empty() {
                continue;
            }
            let wall = self.direct_wall(slot, &id);
            self.control.ports.direct(slot, board, wall, open);
        }
    }
    fn direct_wall(&self, slot: usize, id: &str) -> Wall {
        let roles = self.control.ports.role(slot);
        let learning = self.control.learn.is_some() || self.control.fresh.is_some();
        if !roles.notes || learning || self.control.stations.hears(id) {
            return Wall {
                all: true,
                ..Wall::default()
            };
        }
        if !roles.surface {
            return Wall::default();
        }
        let own = self.profile_of(id);
        let all = self.now.session.mappings.iter().chain(&self.control.global);
        let all = all.chain(own.iter().flat_map(|p| &p.mappings));
        let mine = all.filter(|m| m.from.port.is_empty() || m.from.port == id);
        let unit = self.unit(id).map(|u| &self.control.units[u]);
        Wall {
            all: unit.is_some_and(|u| u.plays_nothing()),
            mapped: mine.map(|m| (m.from.channel, m.from.signal)).collect(),
            profile: unit.map(|u| u.profile.clone()),
        }
    }
}
