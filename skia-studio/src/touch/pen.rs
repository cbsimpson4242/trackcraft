// SPDX-License-Identifier: GPL-3.0-or-later
//! What a pen says beyond its place, and what that is used for.
//!
//! The version of the windowing library that is linked here, SDL 2, has no
//! events for pens. It reports one as mouse number 0: whole pixels, the tip as
//! the left button, buttons at its side as the right and middle ones, and
//! movement above the glass as movement without a button. Pressure, tilt and
//! the other end are not passed on, so a pen is a precise pointer there. The
//! layer above takes everything this file describes from any source that has
//! it, through `Contact`.
use super::{Contact, Phase};
use crate::audio::exact::Exact;
use std::time::Duration;

/// Fingers are taken for the ball of the hand for so long after a pen was
/// last seen near the glass.
const NEAR: Duration = Duration::from_millis(600);
/// Lighter than this is no more than a pen lying on the glass.
const FAINT: f32 = 0.02;

/// Where the pen is and what it does.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pen {
    pub seen: Option<Contact>,
    down: bool,
}
impl Pen {
    pub fn follow(&mut self, c: &Contact) {
        if !c.kind.pen() {
            return;
        }
        self.down = match c.phase {
            Phase::Down => true,
            Phase::Move => self.down,
            Phase::Up | Phase::Cancel | Phase::Hover | Phase::Away => false,
        };
        self.seen = Some(*c);
    }
    /// Whether fingers are the hand that holds the pen.
    pub fn near(&self, now: Duration) -> bool {
        let Some(c) = self.seen else { return false };
        // Once it hovers it is near until it says otherwise.
        let here = self.down || c.phase == Phase::Hover;
        here || now.saturating_sub(c.at) < NEAR
    }
}

/// How hard a pen has to be pressed for the most.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Feel {
    /// A light hand reaches everything.
    Soft,
    #[default]
    Even,
    Firm,
}
impl Feel {
    pub const ALL: &'static [Self] = &[Self::Soft, Self::Even, Self::Firm];
    pub fn name(self) -> &'static str {
        match self {
            Self::Soft => "Light hand",
            Self::Even => "Even",
            Self::Firm => "Firm hand",
        }
    }
    /// What a pressure stands for, from 0 to 1.
    pub fn shape(self, pressure: f32) -> f32 {
        let p = ((pressure - FAINT) / (1. - FAINT)).clamp(0., 1.);
        match self {
            Self::Soft => p.xpowf(0.55),
            Self::Even => p,
            Self::Firm => p.xpowf(1.8),
        }
    }
}
/// The velocity of a note that is drawn with so much pressure.
pub fn velocity(feel: Feel, pressure: f32) -> u8 {
    (1. + feel.shape(pressure) * 126.).round() as u8
}
/// How far a pen leans, from upright at 0 to 60 degrees at 1.
pub fn lean(tilt: (f32, f32)) -> f32 {
    (tilt.0.hypot(tilt.1) / 60.).clamp(0., 1.)
}
