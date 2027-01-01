// SPDX-License-Identifier: GPL-3.0-or-later
//! Messages that devices in a chain send to a MIDI port: controllers, programs,
//! songs and a clock.
//!
//! A device writes a letter: a few bytes, the performance frame they belong to
//! and why it wrote them. The board hands the letters of a block on in the
//! order of the project, whatever thread made them. Whether one is sent is up
//! to the thread at the port, which alone knows what the gear was told last: an
//! edit builds a device again, and the gear must not notice.
use super::*;
use crate::audio::sound::{midi_out, Kind, Module};
use automation::Owner;

/// One message, or a few that belong together.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bytes {
    all: [u8; 12],
    count: u8,
}
impl Bytes {
    pub fn of(all: &[u8]) -> Self {
        let mut own = Self::default();
        own.all[..all.len()].copy_from_slice(all);
        own.count = all.len() as u8;
        own
    }
    pub fn get(&self) -> &[u8] {
        &self.all[..self.count as usize]
    }
}

/// Why a device wrote.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// This is how one of its values stands now. `first` after the device came
    /// to life, which may be the start of the song or an edit. The value is
    /// meant to be sent when the song starts, or when it changes.
    State {
        slot: u8,
        first: bool,
        start: bool,
        change: bool,
    },
    /// The song leaves the place where it was.
    Halt,
    /// It goes on here. `first` as above.
    Begin { first: bool },
    /// The clock ticks. `loose` where the device does not know whether the
    /// receiver runs.
    Tick { loose: bool },
}
/// Which device wrote a letter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seat {
    pub owner: Owner,
    /// The way to the chain with it, inside containers.
    pub way: Way,
    pub module: u16,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Letter {
    /// Performance frame.
    pub at: i64,
    pub why: Why,
    /// Its place among others for the same frame, see `rank`.
    pub rank: u8,
    pub bytes: Bytes,
}
/// The order of everything that a port gets for one frame. The receiver stops
/// before it is told of another song, and starts after that; the clock ticks
/// ahead of all that changes a sound, a program comes before its controllers,
/// and all of that before the notes. Notes end before others begin.
/// Letters of the same rank keep the order of the project.
pub mod rank {
    pub const HALT: u8 = 0;
    pub const SONG: u8 = 1;
    pub const BEGIN: u8 = 2;
    pub const TICK: u8 = 3;
    pub const PROGRAM: u8 = 4;
    pub const CONTROL: u8 = 5;
    pub const OFF: u8 = 6;
    pub const ON: u8 = 7;
}
/// The same for what an instrument outside is sent.
pub fn rank_of(what: &What) -> u8 {
    match what {
        What::Reset { .. } => rank::HALT,
        What::Control { .. } | What::Touch { .. } => rank::CONTROL,
        What::Off { .. } => rank::OFF,
        What::On { .. } => rank::ON,
    }
}

/// A device of a project that sends letters, with what it says at rest.
#[derive(Clone, Debug, PartialEq)]
pub struct Sender {
    pub seat: Seat,
    pub kind: Kind,
    pub port: Option<String>,
    pub rest: Vec<midi_out::Rest>,
    /// The setting that lets it start and stop the gear, and whether that is on.
    pub starts: Option<(usize, bool)>,
}
/// All of them, in the order of the project.
pub fn senders(s: &Session) -> Vec<Sender> {
    let mut all = vec![];
    io::bay::each(s, &mut |owner, way, m: &Module| {
        if midi_out::sends(m.kind) {
            let module = m.id;
            all.push(Sender {
                seat: Seat { owner, way, module },
                kind: m.kind,
                port: m.port.clone(),
                rest: midi_out::rest(m),
                starts: midi_out::transport(m.kind).map(|i| (i, m.params[i] >= 0.5)),
            });
        }
    });
    all
}

impl Graph {
    /// Tell the devices that write letters where the performance is. To be done
    /// ahead of every block. Tracks read ahead of it, each as far as it has to,
    /// and say themselves where they are.
    pub(in crate::audio) fn stamp(&mut self) {
        let (now, scene) = (self.now, self.scenes.latest());
        for s in &mut self.sources {
            s.all(&mut |s| s.rack.scene(scene));
        }
        if let Some(router) = &mut self.router {
            router.racks(&mut |_, rack| {
                rack.stamp(now);
                rack.scene(scene);
            });
        }
    }
    /// Go through what they wrote, in the order of the project.
    pub(in crate::audio) fn letters(&mut self, f: &mut dyn FnMut(Seat, Letter)) {
        for (i, s) in self.sources.iter_mut().enumerate() {
            let owner = Owner::Track(i);
            s.each(Way::default(), &mut |way, s| {
                s.rack
                    .letters(&mut |module, l| f(Seat { owner, way, module }, l));
            });
        }
        if let Some(router) = &mut self.router {
            router.racks(&mut |owner, rack| {
                let way = Way::default();
                rack.letters(&mut |module, l| f(Seat { owner, way, module }, l));
            });
        }
    }
}
impl performance::Board {
    /// The same at the frame of the project at which it is heard.
    pub(in crate::audio) fn told_letter(&self, letter: Letter) -> Letter {
        let at = self.gauge().early(letter.at);
        Letter { at, ..letter }
    }
    /// Pass on what was written in the last block.
    pub(in crate::audio) fn collect_letters(&self, graph: &mut Graph) {
        let mut all = None;
        graph.letters(&mut |seat, letter| {
            let all = all.get_or_insert_with(|| self.letters.lock());
            let letter = self.told_letter(letter);
            if let Ok(all) = all {
                if all.len() < MOST {
                    all.push_back((seat, letter));
                }
            }
        });
    }
    /// Letters for the one thread that sends them.
    pub fn letters(&self) -> Vec<(Seat, Letter)> {
        let all = self.letters.lock();
        all.map(|mut m| m.drain(..).collect()).unwrap_or_default()
    }
}
