// SPDX-License-Identifier: GPL-3.0-or-later
//! The short note about a control that appears when the pointer rests on it or
//! the focus stays there. It never comes during a drag, over an open list, or
//! while the user has turned it off.
use super::*;
use crate::audio::automation as auto;
use settings::Hints;
use std::time::Duration;

#[derive(Default)]
pub struct Hint {
    /// What the user is at, and since when.
    at: Option<(Action, Instant)>,
    pub shown: Option<Action>,
}
impl Hint {
    /// The next input begins the wait again.
    pub(in crate::studio) fn rest(&mut self) {
        self.at = self.at.map(|(a, _)| (a, Instant::now()));
        self.shown = None;
    }
}
fn wait(h: Hints) -> Option<Duration> {
    Some(Duration::from_millis(match h {
        Hints::Off => return None,
        Hints::Soon => 150,
        Hints::Rest => 800,
        Hints::Late => 2000,
    }))
}
impl Studio {
    /// The control that a note would be about.
    fn hint_target(&self) -> Option<Action> {
        let g = &self.desk.help;
        let busy = self.overlay()
            || self.pins_held().is_some()
            || self.entering()
            || self.desk.explain
            || self.drag.is_some()
            || self.out.holds()
            || self.out.pressed()
            || self.inspector.spread.holding()
            || g.grab.is_some()
            || g.manual.is_some()
            || self.midi.roll.mods.alt;
        if !g.live || busy {
            return None;
        }
        // A field full of other things is no control.
        let small = |a: &Action| {
            let whole = matches!(
                a,
                Action::Help(_)
                    | Action::Arrange(arrange::Part::Field | arrange::Part::Flags)
                    | Action::Inspect(inspector::Part::Panel)
                    | Action::Patch(patch::Part::Canvas | patch::Part::Popup)
                    | Action::Grid(launch::Part::Area)
                    | Action::Strip(mixer::Part::Master)
                    | Action::Device(device::Part::Row | device::Part::Plot)
                    | Action::Nest(nest::Part::List | nest::Part::Pad)
                    | Action::Curve
                    | Action::Rows(rows::Part::Cell(..))
                    | Action::Seek
                    | Action::Clip(..)
                    | Action::Resize
                    | Action::Piano(_)
                    | Action::Library(
                        browser::Part::Backdrop
                            | browser::Part::Panel
                            | browser::Part::Field
                            | browser::Part::Input(_)
                            | browser::Part::Row(_)
                            | browser::Part::Bar
                    )
                    | Action::Start(
                        start::Part::Panel | start::Part::Field | start::Part::Row(_)
                    )
                    | Action::Stock(
                        templates::Part::Panel | templates::Part::Field | templates::Part::Card(_)
                    )
                    | Action::Wave(clip::Part::Wave | clip::Part::Ruler | clip::Part::Markers)
                    | Action::Roll(
                        roll::Part::Grid
                            | roll::Part::Velocity
                            | roll::Part::Release
                            | roll::Part::Feel
                            | roll::Part::Keys
                            | roll::Part::Ruler
                            | roll::Part::Panel
                            | roll::Part::Keyboard
                    )
            );
            !whole
        };
        let a = match g.keyed {
            true => self.help_focus(),
            false => self.hover,
        };
        a.filter(small)
    }
    pub(in crate::studio) fn hint_tick(&mut self) {
        let target = self.hint_target();
        let delay = wait(self.prefs.set.hints);
        let h = &mut self.desk.help.hint;
        if h.at.map(|a| a.0) != target {
            h.at = target.map(|a| (a, Instant::now()));
            h.shown = None;
        }
        if let (Some((a, since)), Some(delay)) = (h.at, delay) {
            if since.elapsed() >= delay {
                h.shown = Some(a);
            }
        } else {
            h.shown = None;
        }
    }
    /// Frames are needed until the note is there.
    pub(in crate::studio) fn hint_due(&self) -> bool {
        let h = &self.desk.help.hint;
        h.at.is_some() && h.shown.is_none() && self.prefs.set.hints != Hints::Off
    }
    pub(in crate::studio) fn hints_toggle(&mut self) -> Result<()> {
        let next = match self.prefs.set.hints {
            Hints::Off => Hints::default(),
            _ => Hints::Off,
        };
        self.prefer(|s| s.hints = next);
        self.desk.help.hint.shown = None;
        self.status = format!("Hints: {}", next.name());
        Ok(())
    }
    /// The value of a control in words, with its unit.
    pub fn value_of(&self, a: Action) -> Option<String> {
        if let Tool(i) = a {
            let t = self.panel.tools.get(i)?;
            return Some(t.value.clone()).filter(|v| !v.is_empty());
        }
        let (owner, p) = self.parameter(a)?;
        let info = auto::info(&self.now.session, owner, &p)?;
        let norm = auto::read(&self.now.session, owner, &p)?;
        Some(info.scale.show(norm))
    }
    /// The name of a knob that no action stands for, with its device.
    pub fn name_of(&self, a: Action) -> Option<String> {
        let (owner, p) = self.parameter(a)?;
        Some(auto::info(&self.now.session, owner, &p)?.label())
    }
    #[cfg(test)]
    pub(in crate::studio) fn hint_wait_over(&mut self) {
        let past = Instant::now().checked_sub(Duration::from_secs(10));
        if let (Some((_, at)), Some(past)) = (&mut self.desk.help.hint.at, past) {
            *at = past;
        }
    }
}
