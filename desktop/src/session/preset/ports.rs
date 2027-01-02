// SPDX-License-Identifier: GPL-3.0-or-later
//! Inputs and outputs of the audio device in a preset.
//!
//! Which channels a hardware device, a track input or a direct output uses says
//! something about one machine, so a preset never has their numbers, and never
//! the name of a device or of a MIDI port. A name that the user gave a port is
//! the user's own word for what is connected there. That is what a preset keeps.
//! Where it is loaded, a port that the user calls the same is taken. Without one
//! the choice is open, as on a new device.
use crate::lang::known;
use super::{content::Content, rig};
use crate::audio::{
    io::{bay, volts, Jack, Side},
    modular::{gear::PORT, Patch},
    routing::Output,
    sound::{volts::tuning::Tuning, Kind, Module},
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
/// The connector of one module of a patch.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Knot {
    pub module: u16,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub way: Vec<u16>,
    pub name: String,
}
/// Every port of a preset that has a name of the user's.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ports {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub devices: Vec<Tie>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub modules: Vec<Knot>,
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
pub(in crate::session) fn places(kind: Kind) -> (Option<usize>, Option<usize>) {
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
/// One channel for a voltage that has this name here. Half of a pair has the
/// name of the pair, and which side.
pub(in crate::session) fn channel(side: &Side, name: &str) -> Option<Jack> {
    let jack = single(side, name).or_else(|| side.find(name));
    jack.filter(|j| j.width() == 1)
}
/// The connector of a module of a patch that has this name here.
pub(in crate::session) fn node_jack(side: &Side, name: &str, most: f32) -> Option<Jack> {
    let jack = single(side, name).or_else(|| side.find(name));
    jack.filter(|j| Jack::code(Some(*j)) <= most)
}
/// Settings that say where the voltages of a device go.
pub(in crate::session) fn outlets(kind: Kind) -> impl Iterator<Item = usize> {
    let count = volts::outlets(kind).len();
    (0..count).filter_map(move |slot| volts::place(kind, slot))
}
/// No module knows where it is connected, and a calibration has only its name.
pub(in crate::session) fn loosen(p: &mut Patch) {
    for n in p.nodes.iter_mut().filter(|n| n.kind.gear()) {
        n.params[PORT] = Jack::code(None);
        n.tuning.iter_mut().for_each(|t| t.points.clear());
        n.tuning = n.tuning.take().filter(|t| !t.name.is_empty());
    }
}
/// Put the table of this name in place of a name alone.
pub(in crate::session) fn retune(t: &mut Option<Tuning>, all: &[Tuning]) {
    let Some(t) = t.as_mut().filter(|t| t.points.is_empty()) else {
        return;
    };
    if let Some(own) = all.iter().find(|x| x.name == t.name) {
        *t = own.clone();
    }
}
pub(in crate::session) fn each(list: &mut [Module], f: &mut dyn FnMut(&mut Module)) {
    for m in list {
        f(m);
        m.chains.iter_mut().for_each(|c| each(c, f));
    }
}
impl Content {
    /// Put the user's names in place of channels, as they are in the file.
    pub fn name_ports(&mut self, inputs: &Side, outputs: &Side) {
        if let Self::Whole(w) = self {
            return w.name_ports(inputs, outputs);
        }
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
        let mut heard = std::mem::take(&mut rack.heard);
        heard.name_inputs(rack, inputs);
        rack.heard = heard;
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
        rig::patched(rack, &mut |way, p| {
            for n in p.nodes.iter().filter(|n| n.kind.gear()) {
                let side = if n.kind.hears_gear() { inputs } else { outputs };
                let jack = Jack::of_code(n.params[PORT]);
                let name = jack.map_or(String::new(), |j| named(side, j));
                if !name.is_empty() {
                    ports.modules.push(Knot {
                        module: n.id,
                        way: way.to_vec(),
                        name,
                    });
                }
            }
            loosen(p);
        });
        rack.ports = ports;
    }
    /// Take the calibrations of those names that this computer has.
    pub fn find_tunings(&mut self, all: &[Tuning]) {
        if let Self::Whole(w) = self {
            return w.piece.find_tunings(all);
        }
        let Some(rack) = self.rack_mut() else { return };
        let find = |t: &mut Option<Tuning>| retune(t, all);
        rig::wired(rack, &mut |_, m| find(&mut m.tuning));
        rig::patched(rack, &mut |_, p| {
            p.nodes.iter_mut().for_each(|n| find(&mut n.tuning));
        });
    }
    /// Take the ports that have those names here. What is not here is left open
    /// and listed with what else had to be left out.
    pub fn find_ports(&mut self, inputs: &Side, outputs: &Side) {
        if let Self::Whole(w) = self {
            return w.find_ports(inputs, outputs);
        }
        let Some(rack) = self.rack_mut() else { return };
        let ports = std::mem::take(&mut rack.ports);
        let mut heard = std::mem::take(&mut rack.heard);
        let mut lost = heard.find_inputs(rack, inputs);
        lost.iter_mut()
            .for_each(|n| *n = told!("the input {n}", n));
        rack.heard = heard;
        let mut find = |side: &Side, name: &str, what: &str| {
            let jack = side.find(name);
            if jack.is_none() && !name.is_empty() {
                lost.push(told!("the {what} {name}", what = known(what), name = known(name)));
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
        rig::patched(rack, &mut |way, p| {
            for k in ports.modules.iter().filter(|k| k.way == way) {
                let node = p.node_mut(k.module).filter(|n| n.kind.gear());
                let Some(n) = node else { continue };
                let (side, what) = match n.kind.hears_gear() {
                    true => (inputs, "input"),
                    false => (outputs, "output"),
                };
                let jack = single(side, &k.name).or_else(|| find(side, &k.name, what));
                let most = n.kind.info().params[PORT].max;
                n.params[PORT] = Some(Jack::code(jack)).filter(|c| *c <= most).unwrap_or(0.);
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
