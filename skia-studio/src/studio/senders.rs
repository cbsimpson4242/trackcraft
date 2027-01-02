// SPDX-License-Identifier: GPL-3.0-or-later
//! Devices in the chains that send messages to a MIDI port: which port that is,
//! whether it is there, and why one of them may be silent.
use super::{control::posts, *};
use crate::{
    audio::{
        automation::Owner,
        midiout::letters::{self, Seat, Sender},
        sound::{midi_out, Module},
    },
    session::rig::Way,
};

/// A device as the thread at the ports was told of it: with the opening of its
/// port, the latency of that, and what it may send there.
pub(super) type Posted = (Sender, u64, u32, posts::May);

impl Studio {
    /// Those of the project, in order.
    pub(super) fn senders(&self) -> Vec<Sender> {
        letters::senders(&self.now.session)
    }
    /// What the thread at the ports has to know, and what to compare it by.
    pub(super) fn posts(&self) -> (Vec<Posted>, Vec<posts::Route>) {
        let all = self.senders();
        let (mut want, mut routes) = (vec![], vec![]);
        for (i, s) in all.iter().enumerate() {
            let Some(port) = s.port.as_ref() else {
                continue;
            };
            let Some(out) = self.control.ports.out(port) else {
                continue;
            };
            let setup = self.control.ports.setups.get(port);
            let latency = setup.map_or(0., |s| s.latency);
            let serial = self.control.opening(port);
            let may = self.may(&all, i);
            want.push((s.clone(), serial, latency.to_bits(), may));
            routes.push(posts::Route {
                seat: s.seat,
                port: port.clone(),
                rest: s.rest.clone(),
                serial,
                out,
                latency,
                may,
            });
        }
        (want, routes)
    }
    /// What the user has to know about the port of a device, and whether
    /// something is wrong with it.
    pub(super) fn sender_note(&self, owner: Owner, way: Way, m: &Module) -> Option<(String, bool)> {
        if !midi_out::sends(m.kind) {
            return None;
        }
        let Some(port) = &m.port else {
            return Some((
                say("Choose a MIDI port with “To port” under Slots").into(),
                false,
            ));
        };
        let name = self.port_name(port);
        if !self.control.ports.present(port) {
            return Some((told!("The port {name} is missing", name), true));
        }
        if let Some(e) = self.control.ports.trouble(port) {
            return Some((format!("{}: {e}", name), true));
        }
        let module = m.id;
        let seat = Seat { owner, way, module };
        let all = self.senders();
        let own = all.iter().position(|s| s.seat == seat);
        if let Some(no) = own.and_then(|i| self.sender_refused(&all, i)) {
            return Some(no);
        }
        Some((told!("Sends to {name}", name), false))
    }
}
