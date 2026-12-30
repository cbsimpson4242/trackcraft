// SPDX-License-Identifier: GPL-3.0-or-later
//! What a pen says beyond its place, on its way to what it draws. Each use has
//! its source in the settings, and none of it if the pen or the system does
//! not tell.
use super::*;
use crate::touch::pen::{lean, velocity};
use settings::{Barrel, Source};

/// A pen as the gestures under way know it.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Ink {
    /// The other end of the pen is near, which is the eraser wherever tools
    /// work.
    pub erases: bool,
    /// The button at its side was held above the glass already.
    barrel: bool,
    /// The most that a note was pressed so far.
    loud: u8,
    /// Level of a curve, where not the place counts.
    level: Option<f32>,
}

impl Studio {
    fn ink_of(&self, from: Source, c: &Contact) -> Option<f32> {
        if !c.kind.pen() {
            return None;
        }
        match from {
            Source::Pressure => c.pressure.map(|p| self.prefs.set.feel.shape(p)),
            Source::Tilt => c.tilt.map(lean),
            Source::Off => None,
        }
    }
    /// The level that a drawn curve gets, if the pen says it.
    pub(in crate::studio) fn touch_level(&self) -> Option<f32> {
        self.touch.ink.level
    }
    /// The other end of the pen is the eraser, whatever tool is in hand.
    pub(in crate::studio) fn touch_erases(&self) -> bool {
        self.touch.ink.erases
    }
    /// Before a pen moves what it draws.
    pub(super) fn ink_before(&mut self, c: &Contact) {
        self.touch.ink.level = self.ink_of(self.prefs.set.curves, c);
    }
    /// After it: a note is as loud as it was pressed at most. The pressure at
    /// the end is that of a pen that leaves.
    pub(super) fn ink_after(&mut self, c: &Contact) {
        let level = match self.prefs.set.notes {
            Source::Pressure if c.kind.pen() => {
                c.pressure.map(|p| velocity(self.prefs.set.feel, p))
            }
            from => self.ink_of(from, c).map(|v| (1. + v * 126.).round() as u8),
        };
        let Some(v) = level else { return };
        let v = v.max(self.touch.ink.loud);
        if self.midi.roll.pressed(v) {
            self.touch.ink.loud = v;
        }
    }
    pub(super) fn ink_over(&mut self) {
        self.touch.ink.loud = 0;
        self.touch.ink.level = None;
    }
    /// The pressure of a contact on a key, with the hand of the pen in mind.
    pub(super) fn ink_strike(&self, c: &Contact) -> Option<f32> {
        match c.kind.pen() {
            true => self.ink_of(Source::Pressure, c),
            false => c.pressure,
        }
    }
    /// The timbre of a note that a pen holds, from how far it leans.
    pub(super) fn ink_timbre(&self, c: &Contact) -> Option<f32> {
        let on = self.prefs.set.tilt;
        on.then(|| self.ink_of(Source::Tilt, c)).flatten()
    }
    /// The side button is held as the pen comes down.
    pub(super) fn ink_barrel(&self, c: &Contact) -> Option<Barrel> {
        (c.kind.pen() && c.barrel).then_some(self.prefs.set.barrel)
    }
    /// A pen above the glass shows what it would do there. Its side button
    /// opens the ring at that place.
    pub(super) fn ink_hover(&mut self, c: &Contact) -> Result<()> {
        let before = std::mem::replace(&mut self.touch.ink.barrel, c.barrel);
        if self.touch.busy() {
            return Ok(());
        }
        self.finger_motion(c.x, c.y);
        if c.barrel && !before && self.prefs.set.barrel == Barrel::Ring {
            if let Some(hit) = self.hit(c.x, c.y) {
                self.ring_open(&hit, (c.x, c.y), None)?;
            }
        }
        Ok(())
    }
}
