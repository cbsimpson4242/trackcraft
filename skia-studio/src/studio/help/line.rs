// SPDX-License-Identifier: GPL-3.0-or-later
//! Topics of what is there for tools, for what events carry, for lanes with
//! automation clips and for fingers.
use super::*;
use crate::studio::strands;

impl Studio {
    /// A part of one of those. The command that it stands for comes first.
    pub(super) fn help_line(&self, a: Action) -> Place {
        if let Some(i) = commands::action_at(a) {
            return focus::of_command(i);
        }
        use touch::Part as F;
        Place::topic(match a {
            Action::Hand(_) => "page.tools",
            Action::Carried(_) => "page.event-curves",
            Action::Event(events::Part::Knob(events::Dial::Act(_))) => "page.event-operators",
            Action::Event(_) => "page.events",
            Action::Touch(F::Board | F::Shape(_)) => "page.keys",
            Action::Touch(F::Ring(_) | F::Around) => "panel.ring",
            Action::Touch(F::Mod(_) | F::Escape) => "guide.modifiers",
            _ => "guide.fingers",
        })
    }
    /// A part of a lane.
    pub(super) fn help_strand(&self, part: strands::Part) -> &'static str {
        use strands::Part as S;
        let blocks = |n: u16| {
            let lane = self.arrange.strands.seen.get(usize::from(n));
            lane.is_some_and(|l| self.blocky(&l.place))
        };
        match part {
            S::Blocks(_) => "page.automation-clips",
            S::Graph(n) if blocks(n) => "page.automation-clips",
            S::Kind(_) => "page.relative",
            S::Rule(_) | S::Do(strands::Do::Rule | strands::Do::Follow) => "page.lane-rules",
            S::Do(strands::Do::Range | strands::Do::Dice) => "page.random-ranges",
            _ => "page.lanes",
        }
    }
}
