// SPDX-License-Identifier: GPL-3.0-or-later
//! Devices that stand for hardware outside of the computer: an effect that is
//! sent the signal and gives it back, and an instrument that is sent the notes.
//! They only read and write numbers; how those get to the connectors and back
//! in time is in `io::bay`. Without a device to reach they are silent.
use super::{
    super::io::bay::{self, Bay, Loop},
    kit::Ramp,
    *,
};
use crate::{
    audio::{automation, io::Jack},
    session::rig::Way,
};

/// Longest name of a MIDI port.
pub const PORT: usize = 256;
/// How many frames of the device's own delay are made up for, counted at the
/// rate of files like all that a project holds.
static FRAMES: Grid = Grid {
    coarse: 16.,
    fine: 1.,
    digits: 0,
    suffix: "smp",
};
static CHANNELS: Grid = Grid {
    coarse: 1.,
    fine: 1.,
    digits: 0,
    suffix: "",
};
const fn jack(name: &'static str) -> Spec {
    lin(name, 0., Jack::CODES, 0., Unit::Jack).fixed()
}
pub(super) const DELAY: Spec =
    lin("Delay", 0., bay::LATEST as f32, 0., Unit::Steps(&FRAMES)).fixed();
pub(super) const EFFECT: &[Spec] = &[
    MIX,
    lin("Send", -60., 24., 0., Db),
    lin("Level", -60., 24., 0., Db),
    jack("Send to"),
    jack("Return"),
    DELAY,
];
pub(super) const INSTRUMENT: &[Spec] = &[
    lin("Level", -60., 24., 0., Db),
    // What comes in from the track or the devices before it.
    lin("Layer", 0., 1., 0., Percent),
    jack("Return"),
    lin("Channel", 1., 16., 1., Unit::Steps(&CHANNELS)).fixed(),
    DELAY,
];
/// Position of the setting that a measured round trip goes to.
pub fn delay(kind: Kind) -> Option<usize> {
    let specs = kind.specs().iter();
    bay::hardware(kind).then(|| specs.len() - 1)
}
pub(super) fn latency(p: &[f32], rate: Rate) -> usize {
    // Both kinds have it at the end.
    bay::latency(p[p.len() - 1].round().max(0.) as usize, rate)
}

pub(super) struct Outboard {
    effect: bool,
    way: Option<Arc<Loop>>,
    /// Where the block of the engine began, and how much of it is done.
    began: u64,
    done: u64,
    /// The input, as late as the instrument that it is laid over.
    layer: Wait,
}
impl Outboard {
    pub fn new(m: &Module, rate: Rate) -> Self {
        match m.kind == Kind::HardwareFx {
            true => Self {
                effect: true,
                ..Self::laid(0)
            },
            false => Self::laid(latency(&m.params, rate)),
        }
    }
    /// An instrument over what comes in, which waits for it so long.
    pub fn laid(late: usize) -> Self {
        Self {
            effect: false,
            way: None,
            began: u64::MAX,
            done: 0,
            layer: Wait::new(late),
        }
    }
}
impl Device for Outboard {
    fn tick(&mut self, _: &[f32], _: &Tick) {}
    fn run(&mut self, p: &Ramp, buf: &mut [f32], _: &Cue) {
        if !self.effect {
            self.layer.run(buf);
        }
        let now = self.way.as_ref().map_or(0, |w| w.now());
        if now != self.began {
            (self.began, self.done) = (now, 0);
        }
        for (i, f) in buf.chunks_exact_mut(2).enumerate() {
            let at = now + self.done + i as u64;
            let back = self.way.as_ref().map_or([0.; 2], |w| w.hear(at));
            if self.effect {
                if let Some(way) = &self.way {
                    let gain = p.amp(1, i);
                    way.send(at, [f[0] * gain, f[1] * gain]);
                }
                let gain = p.amp(2, i);
                (f[0], f[1]) = (back[0] * gain, back[1] * gain);
            } else {
                let (gain, layer) = (p.amp(0, i), p.get(1, i));
                f[0] = f[0] * layer + back[0] * gain;
                f[1] = f[1] * layer + back[1] * gain;
            }
        }
        self.done += buf.len() as u64 / 2;
    }
    fn plug(&mut self, way: &Arc<Loop>) {
        self.way = Some(way.clone());
        self.began = u64::MAX;
    }
}

impl Rack {
    /// Some of its devices stand for hardware.
    pub(in crate::audio) fn outboard(&self) -> bool {
        self.outboard
    }
    /// Connect those devices, in a mix that is `lead` frames behind.
    pub(in crate::audio) fn plug(
        &mut self,
        owner: automation::Owner,
        way: Way,
        bay: &Bay,
        lead: usize,
    ) {
        self.plug_ears(owner, way, bay);
        let late = self.late + self.held.frames();
        for p in self.modules.iter_mut().filter(|_| self.outboard) {
            p.each(&mut |p| {
                if let (Dsp::Device(d), Some(way)) = (&mut p.dsp, bay.find(owner, way, p.id)) {
                    way.hold(late);
                    d.plug(&way);
                }
                let hub = bay.volts.find(owner, way, p.id);
                if let (Dsp::Device(d), Some(hub)) = (&mut p.dsp, hub) {
                    hub.hold(lead, late + p.lag);
                    d.wire(&hub);
                }
            });
        }
    }
    /// Frames that the signal is late when it gets here.
    pub(in crate::audio) fn lateness(&self) -> usize {
        self.late
    }
    /// Frames that the signal is late when it gets to a device.
    pub(in crate::audio) fn before(&mut self, module: u16) -> usize {
        let found = self.modules.iter_mut().find_map(|p| p.find(module));
        found.map_or(0, |p| p.lag) + self.late + self.held.frames()
    }
}
pub(super) fn any(patch: &Patch) -> bool {
    fn within(list: &[Module]) -> bool {
        let own = |m: &Module| bay::hardware(m.kind) || volts::plugged(m);
        list.iter()
            .any(|m| m.on && (own(m) || m.chains.iter().any(|c| within(c))))
    }
    patch.enabled && (within(&patch.modules) || ear::jacks(patch).next().is_some())
}
