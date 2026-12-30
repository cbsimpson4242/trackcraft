// SPDX-License-Identifier: GPL-3.0-or-later
//! One finger or pen on the screen, and how large things are there.
use std::time::Duration;

/// Tells contacts apart: the device, and the finger on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Id(pub i64, pub i64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Finger,
    Pen,
    /// The other end of a pen.
    Eraser,
}
impl Kind {
    pub fn pen(self) -> bool {
        self != Self::Finger
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Down,
    Move,
    Up,
    /// The system took the contact away. Whatever it did is undone.
    Cancel,
    /// A pen near the screen that does not touch it.
    Hover,
    /// The pen is out of reach.
    Away,
}
/// What is known of a contact at one moment. Places are in units of the
/// interface, as everywhere in the editor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contact {
    pub id: Id,
    pub kind: Kind,
    pub phase: Phase,
    pub x: f32,
    pub y: f32,
    /// 0 to 1, and None where the device cannot tell.
    pub pressure: Option<f32>,
    /// Degrees to the right and towards the user.
    pub tilt: Option<(f32, f32)>,
    /// A button on the side of a pen is held.
    pub barrel: bool,
    /// Since the program began.
    pub at: Duration,
}
impl Contact {
    pub fn new(id: Id, kind: Kind, phase: Phase, (x, y): (f32, f32), at: Duration) -> Self {
        Self {
            id,
            kind,
            phase,
            x,
            y,
            pressure: None,
            tilt: None,
            barrel: false,
            at,
        }
    }
}

/// Units of the interface in a millimetre of glass. Everything that a finger
/// has to do with is measured with this one value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Density(f32);
const INCH: f32 = 25.4;
/// What is assumed of a display that does not say, in dots per inch.
pub const USUAL: f32 = 96.;
/// No display that a finger is used on is coarser or finer than this. Some
/// report nonsense, a size of zero for one.
const REAL: std::ops::RangeInclusive<f32> = 60. ..=800.;
impl Density {
    /// From the dots in an inch of the display, and how many of them one unit
    /// of the interface is drawn with.
    pub fn of(dpi: f32, dots: f32) -> Self {
        let dpi = if REAL.contains(&dpi) { dpi } else { USUAL };
        let dots = if dots.is_finite() && dots > 0.05 {
            dots
        } else {
            1.
        };
        Self(dpi / INCH / dots)
    }
    pub fn mm(self, n: f32) -> f32 {
        self.0 * n
    }
}
impl Default for Density {
    fn default() -> Self {
        Self::of(USUAL, 1.)
    }
}
