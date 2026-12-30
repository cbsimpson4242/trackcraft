// SPDX-License-Identifier: GPL-3.0-or-later
//! What the network may do with the smaller tools of the editors. Each of their
//! commands was decided on here, so one that is added has to be as well.
use super::super::host::allowed;
use crate::studio::commands;

/// A message may run these: they change what is seen, and nothing else.
const FREE: &[&str] = &["view.note-colors", "view.note-colors-back"];
/// The pages of the note tools are for whoever sits here, as they were.
const PAGES: &[&str] = &[
    "tools.colors",
    "tools.legend",
    "tools.pitch-tool",
    "tools.pitch-steps",
    "tools.glide",
    "tools.glide-length",
    "tools.vibrato-tool",
    "tools.vibrato-rate",
    "tools.vibrato-depth",
    "tools.vibrato",
    "tools.vibrato-clear",
];

#[test]
fn every_command_of_the_smaller_tools_was_decided_on() {
    let all = &commands::registry().list;
    for id in FREE.iter().chain(PAGES) {
        assert!(all.iter().any(|c| c.id == *id), "{id} is no command");
    }
    for id in FREE {
        assert!(allowed(id), "{id}");
    }
    for id in PAGES {
        // A setting has a command that lowers it as well.
        assert!(!allowed(id) && !allowed(&format!("{id}.lower")), "{id}");
    }
    // The page for drawing has none that is not named above.
    for c in all.iter().filter(|c| c.category == "Note tools: draw") {
        let id = c.id.trim_end_matches(".lower");
        assert!(PAGES.contains(&id), "{}", c.id);
    }
}
