// SPDX-License-Identifier: GPL-3.0-or-later
//! Devices that send voltages to gear. They only write numbers; how those get to
//! the connectors in time, and why nobody can hear them, is in `io::volts`.
//! What goes through the chain passes them unchanged. Without a device to reach
//! they do nothing.
use super::{
    super::io::{volts::Hub, Jack},
    *,
};

pub mod clock;
pub mod out;
pub mod pulses;
pub mod score;
pub mod synth;
pub mod tuning;

/// A voltage goes to a single channel.
const LAST: f32 = super::super::io::ports::MOST as f32;
const fn outlet(name: &'static str) -> Spec {
    lin(name, 0., LAST, 0., Unit::Jack).fixed()
}
static OFFSETS: Grid = Grid {
    coarse: 1.,
    fine: 0.1,
    digits: 1,
    suffix: "ms",
};
const OFFSET: Spec = lin("Offset", -100., 100., 0., Unit::Steps(&OFFSETS)).fixed();

/// Frames that a device keeps the sound back, so that what it sends can leave
/// ahead of it.
pub(super) fn latency(kind: Kind, p: &[f32], rate: Rate) -> usize {
    match kind {
        Kind::VoltSynth => synth::latency(p, rate),
        Kind::VoltClock => {
            let late = super::super::io::volts::frames(p[clock::OFFSET_AT], rate);
            kit::whole((-late).max(0) as usize)
        }
        _ => 0,
    }
}
/// Where a device has a connector for a voltage, if any is set.
pub fn plugged(m: &Module) -> bool {
    let count = super::super::io::volts::outlets(m.kind).len();
    (0..count).any(|slot| {
        let at = super::super::io::volts::place(m.kind, slot);
        at.is_some_and(|i| Jack::of_code(m.params[i]).is_some())
    })
}

/// The hub of a device, and where in it the next frame goes.
#[derive(Default)]
pub(super) struct Line {
    hub: Option<Arc<Hub>>,
    began: u64,
    done: u64,
    /// Nothing was worked on yet.
    fresh: bool,
    /// It went on where another one had stopped.
    pub takes_over: bool,
}
impl Line {
    pub fn plug(&mut self, hub: &Arc<Hub>) {
        *self = Self {
            hub: Some(hub.clone()),
            began: u64::MAX,
            fresh: true,
            ..Self::default()
        };
    }
    /// The hub, and the first of `frames` that are worked on now. True in
    /// front of the first ones ever.
    pub fn open(&mut self, frames: usize) -> Option<(Arc<Hub>, u64, bool)> {
        let hub = self.hub.clone()?;
        let now = hub.now();
        if now != self.began {
            (self.began, self.done) = (now, 0);
        }
        let at = now.wrapping_add(self.done);
        if self.fresh && hub.has(at) {
            // The one before it did this run-up as part of the song.
            self.done += frames as u64;
            return None;
        }
        let first = std::mem::take(&mut self.fresh);
        if first {
            self.takes_over = hub.follows(at);
        }
        Some((hub, at, first))
    }
    pub fn close(&mut self, hub: &Hub, frames: usize) {
        self.done += frames as u64;
        hub.written(self.began.wrapping_add(self.done));
    }
}
