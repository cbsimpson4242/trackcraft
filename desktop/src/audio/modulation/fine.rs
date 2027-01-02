// SPDX-License-Identifier: GPL-3.0-or-later
//! An LFO that is worked out for every frame, and routes that turn a level down
//! instead of moving it.
//!
//! Modulators are looked at once in 16 frames, and what they move goes in a
//! straight line in between. For a wave that turns a whole track up and down
//! those lines can be heard in the end. An LFO with “Every frame” on writes its
//! wave down frame by frame, already times the amount of the route, for every
//! setting whose line is read on every frame anyway (`rush::reach`). All others
//! get it on ticks as before.
//!
//! A route that turns down does not add to its level but takes a share of it:
//! nothing at the top of the wave and all of the amount at its lowest place. So
//! a curve of that level keeps its shape under a tremolo.
use super::{
    rush::{self, Reach},
    Kind, Modulator, Route,
};
use crate::{
    audio::{automation::Param, even},
    session::Lane,
};

/// Places of the two settings of an LFO that belong to this.
pub const EVERY: usize = 9;
pub const OWN: usize = 10;

/// A route that is worked out for every frame.
pub(super) struct Fine {
    pub wire: u16,
    pub unit: u16,
    /// Where its frames are kept.
    pub lane: u16,
    pub down: bool,
}
/// Its amount as it was on the last two ticks: where its knob stands, and what
/// others add to that.
#[derive(Clone, Copy, Default)]
pub(super) struct Amount {
    pub base: [f32; 2],
    pub add: [f32; 2],
    /// What others added on the last two ticks that count, see `Tide::around`.
    seen: [f32; 2],
}
impl Amount {
    /// The next tick, which is the `n`th of `all` that are as long as one at the
    /// rate of files.
    pub fn step(&mut self, base: f32, add: f32, first: bool, (n, all): (usize, usize)) {
        self.base = [if first { base } else { self.base[1] }, base];
        if first {
            self.seen = [add; 2];
        } else if n == 0 {
            self.seen = [self.seen[1], add];
        }
        let [a, b] = self.seen;
        self.add = [n, n + 1].map(|n| even::between(a, b, n, all));
    }
    /// The amount on a frame after the last tick, from -1 to 1. A curve is read
    /// on every frame.
    pub fn at(&self, part: f32, curve: Option<f32>) -> f32 {
        let along = |[a, b]: [f32; 2]| if a == b { b } else { a + (b - a) * part };
        let base = curve.unwrap_or_else(|| along(self.base));
        (base + along(self.add)).clamp(0., 1.) * 2. - 1.
    }
}
/// Whether this level can be turned down by a route.
pub fn meets(kind: Kind, to: &Param) -> bool {
    kind == Kind::Lfo && matches!(to, Param::Gain | Param::Volume)
}
/// How a route is worked out for every frame: whether it turns down, or none if
/// ticks do for it.
pub(super) fn of(lane: Option<&Lane>, m: &Modulator, r: &Route) -> Option<bool> {
    let down = r.down && meets(m.kind, &r.to);
    let on = m.kind == Kind::Lfo && !m.noted() && (down || m.param(EVERY) >= 0.5);
    (on && !r.around && rush::reach(lane, &r.to) == Some(Reach::Line)).then_some(down)
}
/// What is kept for a frame: what is added, or by how much less than all of the
/// level is left. Where nothing is kept, neither changes anything.
pub(super) fn kept(amount: f32, wave: f32, low: f32, down: bool) -> f32 {
    match down {
        true => -(amount * (1. - wave) * if low < 0. { 0.5 } else { 1. }),
        false => amount * wave,
    }
}
