// SPDX-License-Identifier: GPL-3.0-or-later
//! Who gives a MIDI port its clock, and who starts and stops the gear there.
//!
//! The program can do both, as chosen on the Sync page, and so can devices in
//! the chains. Gear that got two clocks would run at twice the speed, and two
//! that start it would fight over where it is. So of the ticks, and of start,
//! stop, continue and song position together, each port has one source:
//!
//! 1. The program, where the Sync page sends that to the port.
//! 2. Nobody, where the program follows the port. Two clocks would chase each
//!    other.
//! 3. For ticks the first clock in the order of the project that has the port.
//! 4. For start and stop the clock that gives the ticks, if its “Transport” is
//!    on, and otherwise the first song device whose “Transport” is.
//!
//! All others write what they would send, but the port gets nothing of it. When
//! a source changes, the old one stops the gear before the new one starts it.
use super::{control::posts::May, senders::Posted, *};
use crate::audio::{
    automation::{Owner, Param},
    io::claims::{self, Claim, Who},
    midiout::letters::{Seat, Sender},
    sound::{Kind, Module},
};

/// Where something that a port has only once comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum By {
    Nobody,
    Program,
    /// It comes from there, and nothing goes back.
    Leads,
    /// One of the devices, by its place in `Studio::senders`.
    Device(usize),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Beat {
    pub ticks: By,
    pub transport: By,
}
/// A device that sends a clock to somewhere, for a list.
pub(super) struct Row {
    pub name: String,
    /// The port or connector, and what it is sent, or why it is not.
    pub words: String,
    pub silent: bool,
    pub seat: Seat,
}

impl Studio {
    /// Whether a sender starts and stops its gear at any time.
    fn starts(&self, s: &Sender) -> bool {
        let Some((at, on)) = s.starts else {
            return false;
        };
        let param = Param::Module {
            module: s.seat.module,
            kind: s.kind,
            param: at as u8,
        };
        let song = &self.now.session;
        let clips = || match s.seat.owner {
            Owner::Track(i) => song.tracks.get(i).is_some_and(|t| {
                let mut all = t.lane.all_clips().flat_map(|c| &c.curves);
                all.any(|c| c.param == param)
            }),
            _ => false,
        };
        on || song.steers(s.seat.owner, &param) || clips()
    }
    /// What the program itself sends to a port: ticks, and start and stop.
    fn program_sends(&self, port: &str) -> May {
        let setup = self.control.ports.setups.get(port);
        if !setup.is_some_and(|s| s.roles.clock_out) {
            return May::default();
        }
        let way = self.sync.prefs.way_to(port);
        May {
            ticks: way.clock,
            transport: way.transport,
        }
    }
    /// The one source of each for a port.
    pub(super) fn port_beat(&self, all: &[Sender], port: &str) -> Beat {
        let program = self.program_sends(port);
        let setup = self.control.ports.setups.get(port);
        let leads = self.following() && setup.is_some_and(|s| s.roles.clock_in);
        let first = |kind: Kind, starts: bool| {
            let own = |s: &Sender| {
                s.port.as_deref() == Some(port) && s.kind == kind && (!starts || self.starts(s))
            };
            all.iter().position(own).map(By::Device)
        };
        let clock = first(Kind::MidiClock, false);
        let ticks = match () {
            _ if program.ticks => By::Program,
            _ if leads => By::Leads,
            _ => clock.unwrap_or(By::Nobody),
        };
        let transport = match ticks {
            _ if program.transport => By::Program,
            _ if leads => By::Leads,
            By::Device(i) if self.starts(&all[i]) => ticks,
            _ => first(Kind::MidiSong, true).unwrap_or(By::Nobody),
        };
        Beat { ticks, transport }
    }
    /// What the port of a device takes from it.
    pub(super) fn may(&self, all: &[Sender], at: usize) -> May {
        let Some(port) = &all[at].port else {
            return May::default();
        };
        let beat = self.port_beat(all, port);
        May {
            ticks: beat.ticks == By::Device(at),
            transport: beat.transport == By::Device(at),
        }
    }
    /// In words, for a sentence.
    fn source(&self, all: &[Sender], by: By) -> String {
        match by {
            By::Device(i) => {
                let owner = all[i].seat.owner;
                let name = audio::io::bay::name(&self.now.session, owner).unwrap_or_default();
                match all[i].kind {
                    Kind::MidiClock => told!("a clock on {name}", name),
                    _ => told!("a song device on {name}", name),
                }
            }
            By::Program => say("the program").into(),
            By::Leads => say("gear that leads the program").into(),
            By::Nobody => say("nobody").into(),
        }
    }
    /// What a device does not send to its port because somebody else does.
    /// True if nothing is left that it does.
    pub(super) fn sender_refused(&self, all: &[Sender], at: usize) -> Option<(String, bool)> {
        let own = &all[at];
        let port = own.port.as_ref()?;
        let beat = self.port_beat(all, port);
        let mine = By::Device(at);
        let key = self.key_text("go.sync-midi");
        if own.kind == Kind::MidiClock && beat.ticks != mine {
            return Some(match beat.ticks {
                By::Program => (
                    told!("Silent, the program sends this port its clock already. {key} turns that off", key),
                    true,
                ),
                By::Leads => (
                    say("Silent, the program follows this port. Two clocks would chase each other").into(),
                    true,
                ),
                by => {
                    let other = self.source(all, by);
                    (told!("Silent, {other} has this port already", other), true)
                }
            });
        }
        if self.starts(own) && beat.transport != mine {
            let other = self.source(all, beat.transport);
            return Some((told!("Does not start and stop this port, as {other} does", other), false));
        }
        None
    }
    /// Who gives a port its clock and starts it, for the Sync page.
    pub(super) fn beat_words(&self, port: &str) -> (String, bool) {
        let all = self.senders();
        let beat = self.port_beat(&all, port);
        let name = |by: By| match by {
            By::Program => say("This page").into(),
            By::Leads => say("It leads").into(),
            By::Nobody => say("Nobody").into(),
            By::Device(i) => {
                let s = &all[i];
                let name = audio::io::bay::name(&self.now.session, s.seat.owner);
                told!("{name}, {kind}", name = name.unwrap_or_default(), kind = s.kind.name())
            }
        };
        let device = matches!(beat.ticks, By::Device(_)) || matches!(beat.transport, By::Device(_));
        let words = match beat.ticks == beat.transport {
            true => name(beat.ticks),
            false => told!("{what} • starts: {with}", what = name(beat.ticks), with = name(beat.transport)),
        };
        (words, device)
    }
    /// Every device that sends a clock: to a port, or as a voltage.
    pub(super) fn clock_rows(&self) -> Vec<Row> {
        let (s, all) = (&self.now.session, self.senders());
        let voltages = self.claimed();
        let mut out = vec![];
        audio::io::bay::each(s, &mut |owner, way, m| {
            let module = m.id;
            let seat = Seat { owner, way, module };
            let (words, silent) = match m.kind {
                Kind::VoltClock => self.volt_clock_words(&voltages, seat, m),
                Kind::MidiClock => self
                    .sender_note(owner, way, m)
                    .unwrap_or((say("No port").into(), true)),
                Kind::MidiSong if all.iter().any(|x| x.seat == seat && self.starts(x)) => self
                    .sender_note(owner, way, m)
                    .unwrap_or((say("No port").into(), true)),
                _ => return,
            };
            out.push(Row {
                name: audio::io::claims::called(s, owner, m),
                words,
                silent,
                seat,
            });
        });
        out
    }
    /// The same for one that sends voltages.
    fn volt_clock_words(&self, all: &[Claim], seat: Seat, m: &Module) -> (String, bool) {
        let mine = |c: &Claim| {
            matches!(c.who, Who::Device { owner, way, module, .. }
                if (owner, way, module) == (seat.owner, seat.way, seat.module))
        };
        let own: Vec<usize> = (0..all.len()).filter(|&i| mine(&all[i])).collect();
        if own.is_empty() {
            return (say("No output").into(), true);
        }
        let silent = own.iter().find_map(|&i| Some((i, claims::clash(all, i)?)));
        if let Some((i, other)) = silent {
            let jack = self.jack_name(false, all[i].jack);
            return (told!("Silent, {name} has {jack}", name = other.name, jack), true);
        }
        let jacks: Vec<_> = own.iter().map(|&i| self.jack_name(false, all[i].jack)).collect();
        (told!("Voltage at {jacks}", jacks = jacks.join(", ")), !m.on)
    }
    /// Whether any device of the song sends a clock that is heard somewhere.
    pub(super) fn clock_devices(&self) -> bool {
        self.clock_rows().iter().any(|r| !r.silent)
    }
    /// Whether a device may send more than it was told last.
    pub(super) fn clocks_gain(&self, new: &[Posted]) -> bool {
        let gains = |new: &Posted| {
            let mut old = self.control.posted.iter();
            let old = old.find(|o| (o.0.seat, &o.0.port, o.1) == (new.0.seat, &new.0.port, new.1));
            new.3.gains(old.map_or_else(May::default, |o| o.3))
        };
        new.iter().any(gains)
    }
    /// The Sync page sends something else to its ports. Whoever gives up a port
    /// does so before another one has it.
    pub(super) fn clocks_share(&mut self, ways: Vec<sync::Way>, tape: sync::Tape) {
        if self.clocks_gain(&self.posts().0) {
            self.sync.ways(ways, tape);
            self.sync.settle();
            self.instruments_connect();
        } else {
            self.clocks_make_way();
            self.sync.ways(ways, tape);
        }
    }
    /// Let the devices know what they may send now, before anybody else goes on
    /// at their ports.
    pub(super) fn clocks_make_way(&mut self) {
        self.instruments_connect();
        self.control.external.settle();
    }
    /// Devices that got their port only now say where the song is.
    pub(super) fn clocks_begin(&mut self) {
        if self.recording() || self.live.running {
            // Nothing is touched while something is taken. The gear starts with
            // the next jump.
            return;
        }
        let Some(p) = &self.play else { return };
        let Ok(alone) = self.lanes_heard() else { return };
        let s = alone.as_ref().unwrap_or(&self.now.session);
        if let Err(e) = p.replace_graph(s, self.looping) {
            self.status = said!("{e:#}", e);
        }
    }
}

#[cfg(test)]
#[path = "clocks_tests.rs"]
mod tests;
