// SPDX-License-Identifier: GPL-3.0-or-later
//! What the pressure of a pen changes while it draws.
use super::*;

impl Roll {
    /// The note under the pencil gets this velocity. False if none is drawn.
    pub fn pressed(&mut self, velocity: u8) -> bool {
        match self.held.as_mut().map(|h| &mut h.gesture) {
            Some(Gesture::Draw { note, .. }) => {
                note.velocity = velocity.clamp(1, 127);
                true
            }
            _ => false,
        }
    }
}
