// SPDX-License-Identifier: GPL-3.0-or-later
//! The page with everything that can be set about fingers and pens. It belongs
//! to the settings of the program, so none of it is part of a project.
use super::super::settings::{on, turn, DOTS};
use super::*;
use crate::bridge::Tool as Row;

impl Studio {
    pub(in crate::studio) fn open_touch(&mut self) -> Result<()> {
        if self.library_active() {
            self.library_close()?;
        }
        self.action(Action::Tab(Tab::Tools(0)))?;
        self.touch.page = true;
        self.status = "Touch and pen   •   They apply at once   •   F1 returns to Session".into();
        Ok(())
    }
    /// The next way of showing things for fingers.
    pub(in crate::studio) fn touch_mode_step(&mut self, d: i32) -> Result<()> {
        self.prefer(|s| s.fingers.step(d));
        self.status = format!("Touch mode   •   {}", self.prefs.set.fingers.name());
        Ok(())
    }
    pub(in crate::studio) fn touch_tools(&self) -> Vec<Row> {
        let s = &self.prefs.set;
        let fingers = s.fingers != settings::Fingers::Off;
        let dots = match s.dots {
            0 => format!("Auto • {:.0}", self.touch.gestures.density.mm(25.4)),
            n => n.to_string(),
        };
        vec![
            tool("Fingers", "Touch mode", s.fingers.name(), fingers),
            tool("Fingers", "Enlarge", on(s.glass), s.glass),
            tool("Fingers", "Knobs", s.turn.name(), false),
            tool("Fingers", "Dots in an inch", dots, s.dots != 0),
            tool("Fingers", "Back to settings", self.key_text("go.settings"), false),
            tool("Keys page", "Layout", s.board.name(), false),
            tool("Keys page", "Slides", on(s.slides), s.slides),
            tool("Keys page", "Velocity", s.strike.name(), false),
            tool("Keys page", "Open", self.key_text("go.keys"), false),
        ]
    }
    pub(in crate::studio) fn touch_tool(&mut self, k: usize, d: i32) -> Result<()> {
        let what = self.panel.tools.get(k).map(|t| (t.group, t.label.clone()));
        let (group, label) = what.context("Control changed")?;
        match (group, label.as_str()) {
            (_, "Touch mode") => return self.touch_mode_step(d),
            (_, "Enlarge") => self.prefer(|s| s.glass = !s.glass),
            (_, "Knobs") => self.prefer(|s| s.turn.step(d)),
            (_, "Dots in an inch") => self.prefer(|s| s.dots = turn(&DOTS, s.dots, d)),
            (_, "Back to settings") => return self.open_settings(),
            (_, "Layout") => return self.board_step(d),
            (_, "Slides") => return self.board_slides(),
            (_, "Velocity") => return self.board_strike(d),
            (_, "Open") => return self.action(Action::Tab(Tab::Tools(board::KEYS))),
            _ => anyhow::bail!("Control changed"),
        }
        if let Some(t) = self.touch_tools().into_iter().nth(k) {
            self.status = format!("{}   •   {}", t.label, t.value);
        }
        Ok(())
    }
}
