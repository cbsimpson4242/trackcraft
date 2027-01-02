// SPDX-License-Identifier: GPL-3.0-or-later
//! What the scripts of the program say about themselves and their settings. A
//! script is read by the program and its texts stay English there; the page
//! shows them in its language, and finds them in this list.
use crate::lang::{known, say};

const _: [&str; 58] = crate::texts![
    "Pedals and buttons for the transport",
    "Up to six buttons or pedals, each with something of the transport to do",
    "First button, as a CC",
    "First button, as a key",
    "Pedals that stay down",
    "Play",
    "Stop",
    "Record",
    "Loop",
    "Click",
    "Tap",
    "Punch",
    "Undo",
    "Nothing",
    "Button {n}",
    "Mixer with eight motor faders",
    "Faders with motors and touch, knobs with rings, a display, meters and transport, with everything open to change",
    "Bank follows the track",
    "Meters",
    "Rounds of clips in the lower line",
    "Steps of a knob",
    "Grid of 64 pads",
    "Launches clips, plays notes in a scale, writes notes into a clip step by step, or plays the drum machine, with colors for all of it",
    "Rows of ten",
    "In a row",
    "Numbers of the pads",
    "First pad, if in a row",
    "Fourths",
    "Thirds",
    "Only the scale",
    "Layout of notes",
    "Key of the project",
    "Root without it",
    "Minor",
    "Scale without it",
    "Pressure plays",
    "White on the last beat of a wait",
    "Keyboard with 8 knobs and 8 pads",
    "Keys play notes, knobs move a device or the mixer, and pads launch scenes, play drums or choose tracks",
    "First knob, as a CC",
    "First pad, as a key",
    "Channel of the pads",
    "Device",
    "Levels",
    "Pans",
    "Sends",
    "Knobs move",
    "Drums",
    "Scenes",
    "Tracks",
    "Mutes",
    "Pads do",
    "Eight knobs for a device",
    "Eight knobs on the remote pages of the device, track and project, or on whatever they learn, with four buttons that turn pages and devices",
    "Say the page",
    "Remote pages",
    "User knobs",
    "The knobs turn",
];

/// What stands before a line about a station.
const _: [&str; 7] = crate::texts!["about", "client", "error", "file", "folder", "here", "moved"];

/// A text of a script, in the language of the program if it is one of these.
pub fn told(text: &str) -> String {
    match text.is_empty() {
        true => say("-").into(),
        false => known(text).words().into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        lang::{holding, made},
        studio::control::{script::lang::Range, stations::SHIPPED},
    };

    #[test]
    fn every_setting_of_our_own_scripts_can_be_translated() {
        let check = |t: &str| {
            let own = holding(Some(made::marked()), || told(t));
            assert!(own.contains(made::MARK), "{t}: add it to the list above");
        };
        for (id, text) in SHIPPED {
            let p = crate::studio::control::script::lang::read(text).unwrap_or_else(|e| panic!("{id}: {e}"));
            check(&p.name);
            check(&p.about);
            for s in &p.settings {
                check(&s.label);
                if let Range::Choice(all) = &s.range {
                    all.iter().for_each(|t| check(t));
                }
            }
        }
    }
}
