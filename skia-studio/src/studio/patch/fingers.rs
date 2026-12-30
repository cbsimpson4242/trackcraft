// SPDX-License-Identifier: GPL-3.0-or-later
//! Several fingers on the pads of a patch, each with one of its own.
use super::{marks::drawn_area, *};

impl Studio {
    /// The pad with two ways at a place of the canvas.
    pub(in crate::studio) fn pad_at(&self, (x, y): (f32, f32)) -> Option<u16> {
        let c = &self.patch;
        if !self.patch_ready() || c.help || c.popup.is_some() || c.drag.is_some() {
            return None;
        }
        match c.find(self.patch_now().ok()?, x, y) {
            Spot::Pad(id) => Some(id),
            _ => None,
        }
    }
    /// Its dot goes to a finger, and both settings are heard at once.
    pub(in crate::studio) fn pad_move(&mut self, id: u16, (x, y): (f32, f32)) -> Result<()> {
        ensure!(!self.recording() && !self.midi_recording(), "Stop recording first");
        let mut up = None;
        self.patch_with(|c, p| {
            let mut work = c.shown(p).clone();
            let Some((a, at)) = drawn_area(&work, id) else {
                return Ok(Outcome::Nothing);
            };
            let (wx, wy) = c.world(x, y);
            let across = ((wx - at.0 - a.x) / a.w).clamp(0., 1.);
            let level = (1. - (wy - at.1 - a.y) / a.h).clamp(0., 1.);
            put(&mut work, id, 0, across);
            put(&mut work, id, 1, level);
            c.focus = Some(id);
            if work == *c.shown(p) {
                return Ok(Outcome::Nothing);
            }
            c.work = Some(work);
            up = Some(level);
            Ok(Outcome::Turn(id, 0, across))
        })?;
        match up {
            Some(level) => self.patch_do(Outcome::Turn(id, 1, level)),
            None => Ok(()),
        }
    }
    /// The last finger has lifted: all that they did is one step.
    pub(in crate::studio) fn pads_done(&mut self) -> Result<()> {
        let work = self.patch.work.take();
        if std::mem::take(&mut self.patch.written) {
            self.let_go();
            return Ok(());
        }
        match work {
            Some(next) if next != *self.patch_now()? => {
                self.patch_do(edit("Setting changed", next))
            }
            _ => Ok(()),
        }
    }
}
impl Studio {
    /// Choose the module at a place. New ones go to that place as well.
    pub(in crate::studio) fn patch_choose(&mut self, x: f32, y: f32) -> Result<()> {
        self.focus_panel();
        self.patch_point(x, y);
        self.patch_with(|c, p| {
            match c.find(p, x, y) {
                Spot::Node(id)
                | Spot::In(id, _)
                | Spot::Out(id, _)
                | Spot::Knob(id, _)
                | Spot::Step(id, _)
                | Spot::Curve(id)
                | Spot::Point(id, _)
                | Spot::Pad(id) => {
                    (c.focus, c.at, c.cable) = (Some(id), At::Body, None);
                    if !c.chosen.contains(&id) {
                        c.chosen = vec![id];
                    }
                }
                Spot::Cable(cable) => c.cable = Some(cable),
                _ => {}
            }
            Ok(Outcome::Nothing)
        })
    }
}
