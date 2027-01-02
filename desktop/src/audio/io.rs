// SPDX-License-Identifier: GPL-3.0-or-later
//! Audio inputs and outputs: every channel of a device, whichever way the
//! program reaches it.
//!
//! - `ports` puts channels together and names them.
//! - `wiring` says which channels each part of the sound goes to: the master,
//!   the monitor section, a cue, direct outputs and hardware sends.
//! - `rig` is one open device that everybody shares.
//! - `direct` and `server` are the ways to reach one, `double` stands in for
//!   them in tests.
//! - `joint` makes one device out of several, each with a clock of its own.
//! - `shelf` has the cards to choose from, and `identity` says what each of
//!   them is known by.
//! - `desk` is what one playback knows of all this, and `bay` has the hardware inside of device chains.
//! - `volts` has the voltages that devices send to gear, and `claims` says who
//!   uses which channel.
//! - `tone` is a soft tone to hear whether anything is heard, and `volume` reads
//!   how loud a card is set.
//! - `loopback` measures a round trip, `silent` counts gaps, and `checkup` reads
//!   what the system says about itself.
use super::*;
use std::collections::BTreeMap;

pub mod bay;
pub mod calibrate;
#[cfg(test)]
pub mod card_tests;
pub mod checkup;
pub mod claims;
pub mod desk;
pub mod direct;
#[cfg(test)]
pub mod double;
pub mod identity;
pub mod joint;
pub mod loopback;
pub mod ports;
pub mod rig;
pub mod server;
pub mod shelf;
pub mod silent;
pub mod tone;
#[cfg(test)]
mod tests;
pub mod volts;
pub mod volume;
pub mod wiring;
pub use ports::{Jack, Port, Side};
pub use rig::{News, Report, Rig};
pub use wiring::{Feed, Lost, Monitor, Place, Section};

/// How the program reaches sound cards.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Direct,
    /// A server with the JACK interface.
    Jack,
    /// Several sound cards as one.
    Joint,
}
impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Direct, Kind::Joint, Kind::Jack];
    pub fn name(self) -> &'static str {
        match self {
            Kind::Direct => "Sound card",
            Kind::Jack => "JACK server",
            Kind::Joint => "Several cards",
        }
    }
    pub fn is_direct(&self) -> bool {
        *self == Kind::Direct
    }
    pub fn make(self) -> Box<dyn rig::System> {
        match self {
            Kind::Direct => Box::new(direct::Direct),
            Kind::Jack => Box::new(server::Server::new()),
            Kind::Joint => Box::new(joint::Joint::new(Box::new(direct::Direct))),
        }
    }
}

pub fn whole(channels: &u16) -> bool {
    *channels == 0
}

/// What the user has set for one device. Kept with the program, never in a
/// project.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Machine {
    #[serde(skip_serializing_if = "Side::is_empty")]
    pub inputs: Side,
    #[serde(skip_serializing_if = "Side::is_empty")]
    pub outputs: Side,
    pub section: Section,
    /// The name that it was last chosen by, if it is known by something better.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub called: String,
}
impl Machine {
    fn side(&self, input: bool) -> &Side {
        if input {
            &self.inputs
        } else {
            &self.outputs
        }
    }
}
/// All devices that were ever set up.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Book {
    pub devices: BTreeMap<String, Machine>,
    /// What the devices in use are known by, by their names.
    #[serde(skip)]
    pub known: BTreeMap<String, String>,
    /// Start and stop with the transport of a server, and make it do the same.
    pub follow: bool,
    pub lead: bool,
    /// What oscillators outside need to be in tune, by name.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tunings: Vec<sound::volts::tuning::Tuning>,
}
impl Book {
    pub fn sane(mut self) -> Self {
        for m in self.devices.values_mut() {
            m.inputs = std::mem::take(&mut m.inputs).sane();
            m.outputs = std::mem::take(&mut m.outputs).sane();
            m.section = m.section.sane();
        }
        self.tunings.retain(|t| t.valid() && !t.name.is_empty());
        self
    }
    /// What a device is remembered by. A set has settings of its own for what is
    /// heard where, and the names of ports are those of its devices.
    fn key(&self, config: &AudioConfig, input: bool) -> String {
        let name = if input { &config.input } else { &config.output };
        match config.system {
            Kind::Direct => self.slot(name.as_deref().unwrap_or("default")),
            Kind::Jack => "jack".into(),
            Kind::Joint => "several".into(),
        }
    }
    /// Under what a device is kept.
    fn slot(&self, name: &str) -> String {
        self.known.get(name).cloned().unwrap_or_else(|| name.into())
    }
    /// Find out what the devices in use are. One that has another name than when
    /// it was chosen is followed there, unless it was `chosen` just now. True if
    /// one was.
    pub fn learn(
        &mut self,
        shelf: &dyn shelf::Shelf,
        config: &mut AudioConfig,
        chosen: bool,
    ) -> bool {
        let sides = [&mut config.output, &mut config.input];
        let names = sides.into_iter().filter_map(Option::as_mut);
        let names = names.chain(config.parts.iter_mut().map(|p| &mut p.device));
        // All of them first, since two may have swapped their names.
        let was = |name: &str| {
            let own = self.devices.iter().find(|(_, m)| m.called == name);
            own.map(|(key, _)| key.clone()).filter(|_| !chosen)
        };
        let all: Vec<_> = names.map(|n| (was(n), n)).collect();
        let mut moved = false;
        for (was, name) in all {
            let now = shelf.identity(name);
            let Some(id) = was.or(now.clone()) else {
                self.known.remove(name);
                continue;
            };
            if now.as_ref() != Some(&id) {
                if let Some(new) = shelf.renamed(name, &id) {
                    *name = new;
                    moved = true;
                } else if let Some(other) = now {
                    // Something else has this name, and is used under it.
                    self.known.insert(name.clone(), other);
                    continue;
                }
            }
            self.known.insert(name.clone(), id.clone());
            for (key, m) in &mut self.devices {
                if m.called == *name && *key != id {
                    m.called.clear();
                }
            }
            // An older version kept it under the name.
            if !self.devices.contains_key(&id) {
                let old = self.devices.remove(name).unwrap_or_default();
                self.devices.insert(id.clone(), old);
            }
            if let Some(m) = self.devices.get_mut(&id) {
                m.called = name.clone();
            }
        }
        moved
    }
    fn side(&self, key: &str, input: bool) -> Side {
        let m = self.devices.get(key);
        m.map_or(Side::default(), |m| m.side(input).clone())
    }
    fn sides(&self, config: &AudioConfig, input: bool) -> Side {
        if config.system != Kind::Joint {
            return self.side(&self.key(config, input), input);
        }
        let own = config.parts.iter().map(|p| {
            let count = if input { p.ins } else { p.outs };
            (self.side(&self.slot(&p.device), input), count.into())
        });
        Side::beside(own)
    }
    pub fn inputs(&self, config: &AudioConfig) -> Side {
        self.sides(config, true)
    }
    pub fn outputs(&self, config: &AudioConfig) -> Side {
        self.sides(config, false)
    }
    /// Change something about a port. In a set it is a port of one of the
    /// devices, with the number that it has there. `count` channels are there.
    pub fn edit<T>(
        &mut self,
        config: &AudioConfig,
        input: bool,
        (jack, count): (Jack, usize),
        change: impl FnOnce(&mut Side, Jack, usize) -> T,
    ) -> T {
        let own = (config.system == Kind::Joint)
            .then(|| joint::find(&config.parts, input, jack.first()))
            .flatten();
        let (key, jack, count) = match own {
            Some((n, first)) => {
                let p = &config.parts[n];
                let count = if input { p.ins } else { p.outs };
                (self.slot(&p.device), jack.to(first), count.into())
            }
            None => (self.key(config, input), jack, count),
        };
        let m = self.devices.entry(key).or_default();
        let side = if input { &mut m.inputs } else { &mut m.outputs };
        change(side, jack, count)
    }
    pub fn section(&self, config: &AudioConfig) -> Section {
        let m = self.devices.get(&self.key(config, false));
        m.map(|m| m.section).unwrap_or_default()
    }
    pub fn section_mut(&mut self, config: &AudioConfig) -> &mut Section {
        let key = self.key(config, false);
        &mut self.devices.entry(key).or_default().section
    }
}
/// How many channels a device has, without playing on it.
pub fn count(input: bool, config: &AudioConfig) -> Result<usize> {
    match config.system {
        Kind::Direct => direct::count(input, config),
        Kind::Jack => server::count(input, config),
        Kind::Joint => Ok(joint::count(&config.parts, input)),
    }
}
