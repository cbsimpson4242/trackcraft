// SPDX-License-Identifier: GPL-3.0-or-later
//! Inputs and outputs of the audio device in a preset.
//!
//! Which channels a hardware device, a track input or a direct output uses says
//! something about one machine, so a preset never has their numbers, and never
//! the name of a device or of a MIDI port. A name that the user gave a port is
//! the user's own word for what is connected there. That is what a preset keeps.
//! Where it is loaded, a port that the user calls the same is taken. Without one
//! the choice is open, as on a new device.
use super::{content::Content, rig};
use crate::audio::{
    io::{bay, volts, Jack, Side},
    routing::Output,
    sound::{Kind, Module},
};
use crate::session::takes::Input;
use serde::{Deserialize, Serialize};

/// The ports of one device with hardware behind it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tie {
    pub device: u16,
    /// The chains that lead to it, where it is in an instrument container.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub way: Vec<u16>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub send: String,
    #[serde(rename = "return", skip_serializing_if = "String::is_empty")]
    pub back: String,
    /// Where each voltage of the device goes, in their order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub volts: Vec<String>,
}
/// Every port of a preset that has a name of the user's.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ports {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub devices: Vec<Tie>,
    /// What the track records.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub input: String,
    /// Where the track plays to.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub output: String,
}
impl Ports {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}
/// Where a hardware device has its send and its return.
pub(super) fn places(kind: Kind) -> (Option<usize>, Option<usize>) {
    let at = |name: &str| kind.specs().iter().position(|s| s.name == name);
    match bay::hardware(kind) {
        true => (at("Send to"), at("Return")),
        false => (None, None),
    }
}
/// The channel that `Side::named` gives this name as one side of a pair.
fn single(side: &Side, name: &str) -> Option<Jack> {
    let all = (0..crate::audio::io::ports::MOST as u8).map(Jack::Mono);
    let mut all = all.filter(|_| !name.is_empty());
    all.find(|j| side.named(*j).is_some_and(|n| n == name))
}
/// Settings that say where the voltages of a device go.
pub(super) fn outlets(kind: Kind) -> impl Iterator<Item = usize> {
    let count = volts::outlets(kind).len();
    (0..count).filter_map(move |slot| volts::place(kind, slot))
}
pub(super) fn each(list: &mut [Module], f: &mut dyn FnMut(&mut Module)) {
    for m in list {
        f(m);
        m.chains.iter_mut().for_each(|c| each(c, f));
    }
}
impl Content {
    /// Put the user's names in place of channels, as they are in the file.
    pub fn name_ports(&mut self, inputs: &Side, outputs: &Side) {
        let mut ports = Ports::default();
        let named = |side: &Side, jack| side.named(jack).unwrap_or_default();
        if let Self::Track(t) = self {
            if let Output::Port(jack) = t.lane.routing.output {
                ports.output = named(outputs, jack);
            }
            ports.input = match t.lane.record.input {
                Input::Mono(n) => named(inputs, Jack::Mono(n)),
                Input::Pair(n) => named(inputs, Jack::Pair(n)),
                _ => String::new(),
            };
            t.unplug();
        }
        let Some(rack) = self.rack_mut() else { return };
        rig::wired(rack, &mut |way, m| {
            let (send, back) = places(m.kind);
            let name = |side, at: Option<usize>| {
                let jack = at.and_then(|at| Jack::of_code(m.params[at]));
                jack.map_or(String::new(), |j| named(side, j))
            };
            let tie = Tie {
                device: m.id,
                way: way.to_vec(),
                send: name(outputs, send),
                back: name(inputs, back),
                volts: {
                    let all = outlets(m.kind).map(|at| name(outputs, Some(at)));
                    let mut all: Vec<_> = all.collect();
                    let used = all.iter().rposition(|n| !n.is_empty());
                    all.truncate(used.map_or(0, |n| n + 1));
                    all
                },
            };
            if !(tie.send.is_empty() && tie.back.is_empty() && tie.volts.is_empty()) {
                ports.devices.push(tie);
            }
        });
        rig::wired(rack, &mut |_, m| rig::unplug(m));
        rack.ports = ports;
    }
    /// Take the ports that have those names here. What is not here is left open
    /// and listed with what else had to be left out.
    pub fn find_ports(&mut self, inputs: &Side, outputs: &Side) {
        let Some(rack) = self.rack_mut() else { return };
        let ports = std::mem::take(&mut rack.ports);
        let mut lost = vec![];
        let mut find = |side: &Side, name: &str, what: &str| {
            let jack = side.find(name);
            if jack.is_none() && !name.is_empty() {
                lost.push(format!("the {what} {name}"));
            }
            jack
        };
        rig::wired(rack, &mut |way, m| {
            let mut ties = ports.devices.iter();
            let Some(tie) = ties.find(|t| t.device == m.id && t.way == way) else {
                return;
            };
            let (send, back) = places(m.kind);
            if let Some(at) = send {
                m.params[at] = Jack::code(find(outputs, &tie.send, "output"));
            }
            if let Some(at) = back {
                m.params[at] = Jack::code(find(inputs, &tie.back, "input"));
            }
            for (at, name) in outlets(m.kind).zip(&tie.volts) {
                // Half of a pair has the name of the pair, and which side.
                let jack = single(outputs, name).or_else(|| find(outputs, name, "output"));
                m.params[at] = Jack::code(jack.filter(|j| j.width() == 1));
            }
        });
        let input = find(inputs, &ports.input, "input");
        let output = find(outputs, &ports.output, "output");
        lost.dedup();
        rack.left.extend(lost);
        if let Self::Track(t) = self {
            match input {
                Some(Jack::Mono(n)) => t.lane.record.input = Input::Mono(n),
                Some(Jack::Pair(n)) => t.lane.record.input = Input::Pair(n),
                None => {}
            }
            if let Some(jack) = output {
                t.lane.routing.output = Output::Port(jack);
            }
        }
    }
}
