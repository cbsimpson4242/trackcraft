// SPDX-License-Identifier: GPL-3.0-or-later
//! Devices in the chains that send messages to a MIDI port: which port that is,
//! whether it is there, and why one of them may be silent.
use super::{control::posts, *};
use crate::{
    audio::{
        automation::Owner,
        midiout::letters::{self, Seat, Sender},
        sound::{midi_out, Kind, Module},
    },
    session::rig::Way,
};

impl Studio {
    /// Those of the project, in order.
    pub(super) fn senders(&self) -> Vec<Sender> {
        letters::senders(&self.now.session)
    }
    /// Why one of them may not send. A port has one clock and no more.
    fn sender_refused(&self, all: &[Sender], at: usize) -> Option<String> {
        let own = &all[at];
        let port = own.port.as_ref().filter(|_| own.kind == Kind::MidiClock)?;
        let setup = self.control.ports.setups.get(port);
        if setup.is_some_and(|s| s.roles.clock_out) {
            let key = self.key_text("go.ports");
            return Some(format!(
                "Silent, the program sends this port its clock already. {key} turns that off"
            ));
        }
        let same = |x: &&Sender| x.kind == Kind::MidiClock && x.port.as_ref() == Some(port);
        let other = all[..at].iter().find(same)?;
        let name = audio::io::bay::name(&self.now.session, other.seat.owner);
        let name = name.unwrap_or_default();
        Some(format!("Silent, a clock on {name} has this port already"))
    }
    /// What the thread at the ports has to know, and what to compare it by.
    pub(super) fn posts(&self) -> (Vec<(Sender, u64, u32)>, Vec<posts::Route>) {
        let all = self.senders();
        let (mut want, mut routes) = (vec![], vec![]);
        for (i, s) in all.iter().enumerate() {
            let Some(port) = s.port.as_ref() else {
                continue;
            };
            let Some(out) = self.control.ports.out(port) else {
                continue;
            };
            if self.sender_refused(&all, i).is_some() {
                continue;
            }
            let setup = self.control.ports.setups.get(port);
            let latency = setup.map_or(0., |s| s.latency);
            let serial = self.control.opening(port);
            want.push((s.clone(), serial, latency.to_bits()));
            routes.push(posts::Route {
                seat: s.seat,
                port: port.clone(),
                rest: s.rest.clone(),
                serial,
                out,
                latency,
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
                "Choose a MIDI port with “To port” under Slots".into(),
                false,
            ));
        };
        let name = self.port_name(port);
        if !self.control.ports.present(port) {
            return Some((format!("The port {name} is missing"), true));
        }
        if let Some(e) = self.control.ports.trouble(port) {
            return Some((format!("{name}: {e}"), true));
        }
        let module = m.id;
        let seat = Seat { owner, way, module };
        let all = self.senders();
        let own = all.iter().position(|s| s.seat == seat);
        if let Some(no) = own.and_then(|i| self.sender_refused(&all, i)) {
            return Some((no, true));
        }
        Some((format!("Sends to {name}"), false))
    }
}
