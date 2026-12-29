// SPDX-License-Identifier: GPL-3.0-or-later
//! What a finger rests on among events. The pointer has its own file.
use super::*;

impl Studio {
    /// Choose the event at a place, as a click does, and change nothing. False
    /// where there is none.
    pub(in crate::studio) fn events_point_at(&mut self, part: Part, x: f32, y: f32) -> Result<bool> {
        match part {
            Part::Clip(i, j) => {
                self.inspector.focus = false;
                self.arrange.focus = true;
                self.pick_clips(vec![(i, j)]);
                (self.now.track, self.now.clip) = (i, j);
                self.events.slot = None;
                self.events.focus = true;
                self.events_tidy();
            }
            _ => {
                self.focus_panel();
                self.events.focus = false;
            }
        }
        self.events_hover(x, y);
        let found = self.events.hover.take().and_then(|h| h.2.event());
        let Some(k) = found else {
            return Ok(false);
        };
        if !self.events.is_picked(k) {
            self.events.picks = vec![k];
            self.events.point = None;
        }
        Ok(true)
    }
}
