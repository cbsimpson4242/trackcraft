// SPDX-License-Identifier: GPL-3.0-or-later
//! Curves of stretch settings in the editor of events. Each is a lane there,
//! beside those of gain, pan, pitch and formants, and belongs to the sound of
//! its event. What they do is in `session/stretch/curved.rs`.
use super::*;
use crate::studio::events::{Key as Event, Lane, Scene};
use session::stretch::{Curved, Tail};

/// Where the lines of a lane with two, three and four choices are.
const CHOICES: [&[f32]; 3] = [&[1., 0.], &[1., 0.5, 0.], &[1., 2. / 3., 1. / 3., 0.]];

impl Setting {
    /// What can be moved by a curve. The shift of formants has had one of its
    /// own before.
    pub fn curve(self) -> Option<Curved> {
        Some(match self {
            Self::Formants => Curved::Formants,
            Self::Formant => return None,
            Self::Gaps => Curved::Gaps,
            Self::Length => Curved::Cycle,
            Self::Note => Curved::Note,
            Self::Blend => Curved::Blend,
            Self::Follow => Curved::Follow,
            Self::After => Curved::Tail,
            Self::Keep => Curved::Kept,
            Self::Fade => Curved::Fade,
            Self::Sense => Curved::Sense,
        })
    }
    /// The mode of a map has it.
    pub fn is_in(self, w: &Warp) -> bool {
        Self::of(w.style().mode).contains(&self)
    }
    /// A curve has it in hand, if the mode has it at all. That of a note stands
    /// for the length of the cycle too, and the other way around.
    pub fn moved(self, w: &Warp) -> bool {
        let has = |c: Curved| !w.curve(c).is_empty();
        self.is_in(w)
            && match self {
                Self::Length | Self::Note => has(Curved::Cycle) || has(Curved::Note),
                _ => self.curve().is_some_and(has),
            }
    }
    /// The name of its lane. Two are about formants.
    pub fn lane_name(self) -> &'static str {
        match self {
            Self::Formants => "Formants held",
            other => other.name(),
        }
    }
    /// What a height of its curve stands for.
    pub fn at(self, v: f32) -> String {
        let Some(what) = self.curve() else {
            return String::new();
        };
        let x = what.plain(v);
        match self {
            Self::Formants => told!("{number:.0}%", number = x * 100.),
            Self::Gaps => say(Tail::ALL[x as usize].name()).into(),
            Self::After => say(After::ALL[x as usize].name()).into(),
            Self::Follow => say(if x > 0. { "On" } else { "Off" }).into(),
            Self::Length => told!("{number:.1} ms", number = x / 10.),
            Self::Note => {
                let key = x.round();
                let name = session::key::note_name(key as u8, None);
                match ((x - key) * 100.).round() as i32 {
                    0 => name,
                    cents => told!("{name} {cents:+} ct", name, cents),
                }
            }
            Self::Fade => told!("{x:.0} ms", x),
            _ => told!("{x:.0}%", x),
        }
    }
    /// A step of a point with the keys.
    pub(in crate::studio) fn rung(self, fine: bool) -> f32 {
        let choices = self.curve().and_then(Curved::choices);
        match (choices, self) {
            (Some(n), _) => 1. / (n - 1) as f32,
            (_, Self::Note) => {
                let (a, b) = Loop::NOTE;
                (if fine { 0.1 } else { 1. }) / f32::from(b - a)
            }
            _ if fine => 0.0025,
            _ => 0.025,
        }
    }
    /// The nearest height with a whole value.
    pub(in crate::studio) fn round(self, v: f32) -> f32 {
        match (self, self.curve()) {
            (Self::Formants, _) => (v * 100.).round() / 100.,
            (_, Some(what)) => what.norm(what.plain(v).round()),
            _ => v,
        }
    }
    /// Heights that have a line.
    pub fn lines(self) -> &'static [f32] {
        let choices = self.curve().and_then(Curved::choices);
        choices.map_or(&[1., 0.5, 0.], |n| CHOICES[n - 2])
    }
}
impl Lane {
    /// The map of an event has what this lane shows.
    pub fn is_in(self, w: &Warp) -> bool {
        match self {
            Self::Setting(s) => s.is_in(w),
            _ => true,
        }
    }
    /// Where it is without a curve.
    pub fn rest(self, w: &Warp) -> f32 {
        match self {
            Self::Setting(s) => s.curve().map_or(0.5, |c| c.now(&w.style())),
            _ => 0.5,
        }
    }
    /// The height that is heard: of choices, the nearest one.
    pub fn heard(self, v: f32) -> f32 {
        let Self::Setting(s) = self else { return v };
        let choice = s.curve().filter(|c| c.choices().is_some());
        choice.map_or(v, |c| c.norm(c.plain(v)))
    }
}

impl Studio {
    /// What can be drawn over the events: what all have, and between that the
    /// settings of the modes of the chosen ones.
    pub(in crate::studio) fn events_lanes(&self, s: &Scene) -> Vec<Lane> {
        let picks = &self.event_desk().picks;
        let events = s.events().iter().enumerate();
        let about = events.filter(|(k, _)| picks.is_empty() || picks.contains(k));
        let mut modes: Vec<Mode> = vec![];
        for (_, e) in about {
            if let Ok(w) = self.now.session.warp_of(e) {
                let mode = w.style().mode;
                if !modes.contains(&mode) {
                    modes.push(mode);
                }
            }
        }
        let has = |s: &Setting| modes.iter().any(|m| Setting::of(*m).contains(s));
        let own = Setting::ALL.into_iter().filter(|s| s.curve().is_some());
        let own = own.filter(has).map(Lane::Setting);
        let first = [
            Lane::Events,
            Lane::Gain,
            Lane::Pan,
            Lane::Pitch,
            Lane::Formant,
        ];
        first.into_iter().chain(own).chain([Lane::Onsets]).collect()
    }
    /// Why the first chosen event, or the one under the cursor, has no curve of
    /// what is shown.
    pub(in crate::studio) fn events_lacks(&self, s: &Scene) -> Option<&'static str> {
        let Lane::Setting(what) = self.event_desk().lane else {
            return None;
        };
        let k = *self.events_picked(s, false).ok()?.first()?;
        let w = self.now.session.warp_of(s.events().get(k)?).ok()?;
        (!what.is_in(&w)).then_some(what.needs())
    }
    /// The setting on the marked row, if it can have a curve.
    fn stretch_marked(&self) -> Option<Setting> {
        match self.stretch_rows()[self.stretch_row()] {
            Row::Setting(s) => Some(s),
            _ => None,
        }
    }
    pub(super) fn stretch_uncurved(&self) -> Option<&'static str> {
        self.stretch_refusal()
            .or_else(|| match self.stretch_marked() {
                Some(_) => None,
                None => Some("Mark a setting of the mode first"),
            })
    }
    /// Show the lane of the marked setting and give it the keys.
    pub(super) fn stretch_curve(&mut self) -> Result<()> {
        if let Some(why) = self.stretch_uncurved() {
            bail!(why);
        }
        let what = self.stretch_marked().context("Mark a setting first")?;
        if !self.events_shown() {
            self.events_command(Event::Page)?;
        }
        let lane = match what.curve() {
            Some(_) => Lane::Setting(what),
            None => Lane::Formant,
        };
        self.events.show(lane);
        self.shape.focus = false;
        self.status = said!(
            "{lane} over time   •   Click an event to add a point",
            lane = lane.name()
        );
        Ok(())
    }
}
