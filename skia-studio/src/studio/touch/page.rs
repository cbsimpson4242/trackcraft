// SPDX-License-Identifier: GPL-3.0-or-later
//! The page with everything that can be set about fingers and pens. It belongs
//! to the settings of the program, so none of it is part of a project.
use super::super::settings::{on, turn, DOTS};
use super::*;
use crate::{bridge::Tool as Row, touch::pen::Feel};

impl Studio {
    pub(in crate::studio) fn open_touch(&mut self) -> Result<()> {
        self.action(Action::Tab(Tab::Tools(0)))?;
        self.touch.page = true;
        self.status = say("Touch and pen   •   They apply at once   •   F1 returns to Session").into();
        Ok(())
    }
    /// The next way of showing things for fingers.
    pub(in crate::studio) fn touch_mode_step(&mut self, d: i32) -> Result<()> {
        self.prefer(|s| s.fingers.step(d));
        self.status = said!("Touch mode   •   {fingers}", fingers = self.prefs.set.fingers.name());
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
        self.desk.palette = None;
        self.toggle_palette()?;
        self.touch.wants = Some(self.touch.edits);
        self.status = say("Pick a command for the ring   •   Esc leaves it as it is").into();
        Ok(())
    }
    pub(in crate::studio) fn touch_tools(&self) -> Vec<Row> {
        let s = &self.prefs.set;
        let fingers = s.fingers != settings::Fingers::Off;
        let dots = match s.dots {
            0 => told!("Auto • {mm:.0}", mm = self.touch.gestures.density.mm(25.4)),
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
            tool("Keys page", "Pads", self.pad_bank().map_or(say("No drum machine").into(), |n| told!("Bank {number} of 8", number = n + 1)), false),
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
        match (group, &*label) {
            (_, "Touch mode") => return self.touch_mode_step(d),
            (_, "Enlarge") => self.prefer(|s| s.glass = !s.glass),
            (_, "Knobs") => self.prefer(|s| s.turn.step(d)),
            (_, "Dots in an inch") => self.prefer(|s| s.dots = turn(&DOTS, s.dots, d)),
            (_, "Back to settings") => return self.open_settings(),
            (_, "Modifier keys") => return self.touch_keys(),
            (_, "Ring for") => {
                let under = &mut self.touch.edits.0;
                *under = turn(ring::Under::ALL, *under, d);
                (self.touch.edits.1, self.touch.wants) = (0, None);
            }
            (_, "Place") => {
                let n = &mut self.touch.edits.1;
                *n = (*n as i32 + d.signum()).rem_euclid(ring::PLACES as i32) as usize;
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
                self.status = said!("{under}   •   The usual actions", under = under.name());
                return Ok(());
            }
            (_, "Note velocity") => self.prefer(|s| s.notes.step(d)),
            (_, "Curve level") => self.prefer(|s| s.curves.step(d)),
            (_, "Pressure") => self.prefer(|s| s.feel = turn(Feel::ALL, s.feel, d)),
            (_, "Side button") => self.prefer(|s| s.barrel.step(d)),
            (_, "Tilt on keys") => self.prefer(|s| s.tilt = !s.tilt),
            (_, "Layout") => return self.board_step(d),
            (_, "Slides") => return self.board_slides(),
            (_, "Pads") => return self.pad_bank_step(d.signum()),
            (_, "Velocity") => return self.board_strike(d),
            (_, "Open") => return self.action(Action::Tab(Tab::Tools(board::KEYS))),
            _ => bail!("Control changed"),
        }
        if let Some(t) = self.touch_tools().into_iter().nth(k) {
            self.status = said!("{label}   •   {value}", label = t.label, value = t.value);
        }
        Ok(())
    }
}
