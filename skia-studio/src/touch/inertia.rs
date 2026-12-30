// SPDX-License-Identifier: GPL-3.0-or-later
//! A view that runs on after a flick, slower and slower.
use super::Density;
use std::time::Duration;

/// The speed falls to a third in this time, in seconds.
const FADE: f32 = 0.325;
/// Slower than this, in millimetres a second, it stands still.
const STILL: f32 = 9.;
/// No flick is faster than this.
const MOST: f32 = 2600.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fling {
    /// Units of the interface in a second, when it began.
    speed: (f32, f32),
    began: Duration,
    /// How far it has gone so far.
    gone: (f32, f32),
    /// How long it lasts, in seconds.
    lasts: f32,
}
impl Fling {
    /// None if the hand was hardly moving.
    pub fn new(speed: (f32, f32), least: f32, density: Density, now: Duration) -> Option<Self> {
        let fast = speed.0.hypot(speed.1);
        if !fast.is_finite() || fast < density.mm(least) {
            return None;
        }
        let by = (density.mm(MOST) / fast).min(1.);
        let still = density.mm(STILL);
        Some(Self {
            speed: (speed.0 * by, speed.1 * by),
            began: now,
            gone: (0., 0.),
            lasts: (fast * by / still).max(1.).ln() * FADE,
        })
    }
    /// How far to move since the last call. None once it is over. What comes
    /// out does not depend on how often this is asked.
    pub fn step(&mut self, now: Duration) -> Option<(f32, f32)> {
        let t = now.saturating_sub(self.began).as_secs_f32();
        let share = |t: f32| FADE * (1. - (-t / FADE).exp());
        let far = share(t.min(self.lasts));
        let to = (self.speed.0 * far, self.speed.1 * far);
        let by = (to.0 - self.gone.0, to.1 - self.gone.1);
        self.gone = to;
        (t < self.lasts || by.0.abs().max(by.1.abs()) > 1e-3).then_some(by)
    }
}
