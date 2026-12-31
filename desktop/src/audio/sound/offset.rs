// SPDX-License-Identifier: GPL-3.0-or-later
//! Adds a constant to the signal, for a distortion that treats both halves of a
//! wave differently, or to move a control signal up or down.
use super::{kit::on, *};

pub(super) const SPECS: &[Spec] = &[
    lin("Left", -1., 1., 0., Percent),
    lin("Right", -1., 1., 0., Percent),
    // The right side takes what is set for the left.
    lin("Link", 0., 1., 1., Switch),
];
/// What is added to each side as the settings stand.
pub(super) fn added(p: &[f32]) -> [f32; 2] {
    [p[0], if on(p[2]) { p[0] } else { p[1] }]
}

pub(super) struct Offset {
    /// Share of the right side's own setting.
    own: f32,
    fresh: bool,
}
impl Offset {
    pub fn new() -> Self {
        Self {
            own: 0.,
            fresh: true,
        }
    }
}
impl Device for Offset {
    fn tick(&mut self, _: &[f32], _: &Tick) {}
    fn run(&mut self, p: &Ramp, buf: &mut [f32], _: &Cue) {
        let aim = f32::from(!on(p.to[2]));
        let fade = if self.fresh { 1. } else { pole(p.rate, 5.) };
        self.fresh = false;
        for (i, f) in buf.chunks_exact_mut(2).enumerate() {
            self.own += (aim - self.own) * fade;
            if (aim - self.own).abs() < 1e-5 {
                self.own = aim;
            }
            let (left, right) = (p.get(0, i), p.get(1, i));
            f[0] += left;
            f[1] += left + (right - left) * self.own;
        }
    }
}
