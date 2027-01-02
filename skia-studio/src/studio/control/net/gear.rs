// SPDX-License-Identifier: GPL-3.0-or-later
//! What nobody can do from the network: let sound or a voltage come out of a
//! connector where there was none, or let a device speak to a MIDI port that
//! nothing spoke to. Notes, and values of devices that are at work already, are
//! free.
//!
//! Which command or place it is does not matter. A message may switch on a
//! track, take back a step, or turn a choice that has the keys. So a setting that
//! is a connector cannot be written at all, and for everything else the program
//! notes down ahead of every message what is reached, and refuses a change that
//! reaches more before any of it is heard. A preset that a message asks for is
//! read for a while and comes later: it finds none of its connectors, as if they
//! had other names here.
use super::super::*;
use crate::audio::{
    io::{
        claims::{self, Who},
        Jack,
    },
    midiout::letters,
    modular, sound,
};

const WHY: &str =
    "This would reach a connector or a port that is silent now. Do that at the program itself";

/// Channels of outputs and inputs, and names of MIDI ports.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reached {
    outs: Vec<Jack>,
    ins: Vec<Jack>,
    ports: Vec<String>,
}
impl Reached {
    /// Whether all of it is part of the other one.
    fn within(&self, all: &Self) -> bool {
        // Two single ones cover a pair.
        let covered = |j: &Jack, list: &[Jack]| {
            let has = |n| list.iter().any(|o| o.first() <= n && n <= o.last());
            (j.first()..=j.last()).all(has)
        };
        self.outs.iter().all(|j| covered(j, &all.outs))
            && self.ins.iter().all(|j| covered(j, &all.ins))
            && self.ports.iter().all(|p| all.ports.contains(p))
    }
}
/// Whether a setting says which connector something uses.
pub fn connector(param: &Param) -> bool {
    let jack = |all: &[sound::Spec], at: u8| {
        let spec = all.get(at as usize);
        spec.is_some_and(|s| s.unit == sound::Unit::Jack)
    };
    // Also in a chain, and for a curve that is laid over it.
    match param.inmost() {
        Param::Module { kind, param, .. } => jack(kind.specs(), *param),
        Param::Modulator { kind, param, .. } => jack(kind.specs(), *param),
        Param::Node { kind, param, .. } | Param::NoteNode { kind, param, .. } => {
            kind.gear() && *param as usize == modular::gear::PORT
        }
        _ => false,
    }
}
/// What came of a message.
pub enum Step {
    Undo,
    Redo,
    Other,
}
impl Studio {
    fn net_reached(&self) -> Reached {
        let s = &self.now.session;
        // Speakers are not chosen by a project.
        let outs = self.claimed().into_iter();
        let outs = outs.filter(|c| c.who != Who::Monitor);
        let senders = letters::senders(s).into_iter();
        Reached {
            outs: outs.map(|c| c.jack).collect(),
            ins: claims::gear(s, true).iter().map(|c| c.jack).collect(),
            ports: senders.filter_map(|s| s.port).collect(),
        }
    }
    /// Nothing more than now is reached until `net_unguard`.
    pub(in crate::studio) fn net_guard(&mut self) {
        self.control.net.guard = Some((self.now.id, self.net_reached()));
    }
    /// Whether the change that is about to be heard is refused.
    pub(in crate::studio) fn net_guarded(&self) -> Result<()> {
        if let Some((id, was)) = &self.control.net.guard {
            ensure!(*id == self.now.id || self.net_reached().within(was), WHY);
        }
        Ok(())
    }
    /// Take back what a message did if it reached too much.
    pub(in crate::studio) fn net_unguard(
        &mut self,
        step: Step,
    ) -> std::result::Result<(), String> {
        let refused = self.net_guarded().is_err();
        self.control.net.guard = None;
        if !refused {
            return Ok(());
        }
        let back = match step {
            Step::Undo => Action::Redo,
            Step::Redo | Step::Other => Action::Undo,
        };
        if let Err(e) = self.action(back) {
            self.status = said!("{e:#}", e);
        } else {
            self.status = say("A network message wanted to reach a silent connector. It was refused").into();
        }
        Err(WHY.into())
    }
}
