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
//! - `desk` is what one playback knows of all this, and `bay` has the hardware inside of device chains.
//! - `volts` has the voltages that devices send to gear, and `claims` says who
//!   uses which channel.
//! - `loopback` measures a round trip.
#![allow(dead_code)] // Classic opens its own streams and has none of this.
use super::*;
use std::collections::BTreeMap;

pub mod bay;
pub mod calibrate;
pub mod claims;
pub mod desk;
pub mod direct;
#[cfg(test)]
pub mod double;
pub mod loopback;
pub mod ports;
pub mod rig;
pub mod server;
#[cfg(test)]
mod tests;
pub mod volts;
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
}
impl Kind {
    pub const ALL: [Kind; 2] = [Kind::Direct, Kind::Jack];
    pub fn name(self) -> &'static str {
        match self {
            Kind::Direct => "Sound card",
            Kind::Jack => "JACK server",
        }
    }
    pub fn is_direct(&self) -> bool {
        *self == Kind::Direct
    }
    pub fn make(self) -> Box<dyn rig::System> {
        match self {
            Kind::Direct => Box::new(direct::Direct),
            Kind::Jack => Box::new(server::Server::new()),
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
}
/// All devices that were ever set up.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Book {
    pub devices: BTreeMap<String, Machine>,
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
    /// What a device is remembered by.
    pub fn key(config: &AudioConfig, input: bool) -> String {
        let name = if input { &config.input } else { &config.output };
        match config.system {
            Kind::Direct => name.clone().unwrap_or_else(|| "default".into()),
            Kind::Jack => "jack".into(),
        }
    }
    pub fn inputs(&self, config: &AudioConfig) -> Side {
        let m = self.devices.get(&Self::key(config, true));
        m.map(|m| m.inputs.clone()).unwrap_or_default()
    }
    pub fn outputs(&self, config: &AudioConfig) -> Side {
        let m = self.devices.get(&Self::key(config, false));
        m.map(|m| m.outputs.clone()).unwrap_or_default()
    }
    pub fn section(&self, config: &AudioConfig) -> Section {
        let m = self.devices.get(&Self::key(config, false));
        m.map(|m| m.section).unwrap_or_default()
    }
    pub fn machine(&mut self, config: &AudioConfig, input: bool) -> &mut Machine {
        self.devices.entry(Self::key(config, input)).or_default()
    }
}
/// How many channels a device has, without playing on it.
pub fn count(input: bool, config: &AudioConfig) -> Result<usize> {
    match config.system {
        Kind::Direct => direct::count(input, config),
        Kind::Jack => server::count(input, config),
    }
}
