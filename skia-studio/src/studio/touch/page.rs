// SPDX-License-Identifier: GPL-3.0-or-later
//! The page with everything that can be set about fingers and pens. It belongs
//! to the settings of the program, so none of it is part of a project.
use super::super::settings::{on, Turns, DOTS};
use super::*;
use crate::{bridge::Tool as Row, touch::pen::Feel};

impl Studio {
    pub(in crate::studio) fn open_touch(&mut self) -> Result<()> {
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
    /// The strip with modifier keys comes or goes.
    pub(in crate::studio) fn touch_keys(&mut self) -> Result<()> {
        self.prefer(|s| s.keys = !s.keys);
        self.refresh_tools(self.desk.height);
        self.status = match self.prefs.set.keys {
            true => "Touch mode has Shift, Ctrl, Alt and No snap at the lower end of the window",
            false => "The keys on the screen are hidden",
        }
        .into();
        Ok(())
    }
    fn ring_name(&self) -> String {
        let (under, n) = self.touch.edits;
        let i = self.ring_command(under, n);
        commands::registry().list[i].name.to_string()
    }
    /// The palette picks a command for the place that is shown.
    fn ring_choose(&mut self) -> Result<()> {
        (self.desk.palette, self.desk.choices) = (None, None);
        self.toggle_palette()?;
        self.touch.wants = Some(self.touch.edits);
        self.status = "Pick a command for the ring   •   Esc leaves it as it is".into();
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
            tool("Fingers", "Modifier keys", on(s.keys), s.keys),
            tool("Ring", "Ring for", self.touch.edits.0.name(), false),
            tool("Ring", "Place", ring::side(self.touch.edits.1), false),
            tool("Ring", "Action", self.ring_name(), s.ring.contains_key(self.touch.edits.0.key())),
            tool("Ring", "Usual ring", "", false),
            tool("Keys page", "Layout", s.board.name(), false),
            tool("Keys page", "Slides", on(s.slides), s.slides),
            tool("Keys page", "Velocity", s.strike.name(), false),
            tool("Keys page", "Pads", self.pad_bank().map_or("No drum machine".into(), |n| format!("Bank {} of 8", n + 1)), false),
            tool("Keys page", "Open", self.key_text("go.keys"), false),
            tool("Pen", "Note velocity", s.notes.name(), false),
            tool("Pen", "Curve level", s.curves.name(), false),
            tool("Pen", "Pressure", s.feel.name(), false),
            tool("Pen", "Side button", s.barrel.name(), false),
            tool("Pen", "Tilt on keys", on(s.tilt), s.tilt),
        ]
    }
    pub(in crate::studio) fn touch_tool(&mut self, k: usize, d: i32) -> Result<()> {
        let what = self.panel.tools.get(k).map(|t| (t.group, t.label.clone()));
        let (group, label) = what.context("Control changed")?;
        match (group, label.as_str()) {
            (_, "Touch mode") => return self.touch_mode_step(d),
            (_, "Enlarge") => self.prefer(|s| s.glass = !s.glass),
            (_, "Knobs") => self.prefer(|s| s.turn.step(d)),
            (_, "Dots in an inch") => {
                let name = |n: &u16| match n {
                    0 => "Automatic".into(),
                    n => n.to_string(),
                };
                self.prefer(|s| s.dots = choices::value(&DOTS, s.dots, d.signum(), name))
            }
            (_, "Back to settings") => return self.open_settings(),
            (_, "Modifier keys") => return self.touch_keys(),
            (_, "Ring for") => {
                let now = self.touch.edits.0;
                let next = choices::turn(ring::Under::ALL, &now, d.signum(), |u| u.name())?;
                (self.touch.edits, self.touch.wants) = ((next, 0), None);
            }
            (_, "Place") => {
                let now = self.touch.edits.1;
                self.touch.edits.1 = choices::pick(now, d.signum(), ring::PLACES, ring::side)?;
            }
            (_, "Action") if d < 0 => {
                let (under, n) = self.touch.edits;
                self.ring_set(under, n, None);
                return Ok(());
            }
            (_, "Action") => return self.ring_choose(),
            (_, "Usual ring") => {
                let under = self.touch.edits.0;
                self.prefer(|s| drop(s.ring.remove(under.key())));
                self.status = format!("{}   •   The usual actions", under.name());
                return Ok(());
            }
            (_, "Note velocity") => self.prefer(|s| s.notes.step(d)),
            (_, "Curve level") => self.prefer(|s| s.curves.step(d)),
            (_, "Pressure") => {
                self.prefer(|s| s.feel = choices::value(Feel::ALL, s.feel, d.signum(), |f| f.name()))
            },
            (_, "Side button") => self.prefer(|s| s.barrel.step(d)),
            (_, "Tilt on keys") => self.prefer(|s| s.tilt = !s.tilt),
            (_, "Layout") => return self.board_step(d),
            (_, "Slides") => return self.board_slides(),
            (_, "Pads") => return self.pad_bank_step(d.signum()),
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
