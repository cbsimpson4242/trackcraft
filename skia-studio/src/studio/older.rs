// SPDX-License-Identifier: GPL-3.0-or-later
//! Older names of commands. Pages that did the same as a newer one are gone,
//! and whatever still names a command of theirs, such as a file with keys, a
//! pinned button, a controller, a script or a message from the network, gets
//! the command that stands in for it. Such a name is never used for anything
//! else again.
use super::{
    commands::{registry, Registry},
    keymap::{Chord, Keymap},
};
use std::collections::BTreeMap;

/// The older name, the one of today, and the key that the older one had.
type Name = (&'static str, &'static str, &'static str);
#[rustfmt::skip]
const NAMES: [Name; 17] = [
    ("go.launch", "go.launcher", "F5"),
    ("launch.slot.scene", "launcher.next", ""),
    ("launch.slot.scene.lower", "launcher.previous", ""),
    ("launch.slot.pin-clip", "launcher.pin", ""),
    ("launch.slot.clear-slot", "launcher.clear", ""),
    ("launch.slot.length", "launcher.set.length", ""),
    ("launch.slot.length.lower", "launcher.set.length.lower", ""),
    ("launch.playback.grid", "launcher.set.default", ""),
    ("launch.playback.grid.lower", "launcher.set.default.lower", ""),
    ("launch.playback.print-on-stop", "launcher.set.print", ""),
    ("launch.playback.midi-pads", "launcher.set.pads", ""),
    ("launch.playback.midi-pads.lower", "sync.send", ""),
    ("launch.playback.clock-in", "sync.follow", ""),
    ("launch.playback.follow", "launcher.set.track-then", ""),
    ("launch.playback.follow.lower", "launcher.set.track-then.lower", ""),
    ("launch.bounce.slot-in-place", "bounce.in-place", ""),
    ("launch.bounce.slot-to-track", "bounce.new-track", ""),
];
/// The same for names of pages.
const PAGES: [(&str, &str); 1] = [("launch", "grid")];

/// The name of today for one that is gone.
pub fn now(id: &str) -> Option<&'static str> {
    NAMES.iter().find(|n| n.0 == id).map(|n| n.1)
}
/// The page of today for one that a window was left on.
pub fn page(name: &str) -> &str {
    PAGES.iter().find(|p| p.0 == name).map_or(name, |p| p.1)
}
/// Give the keys of older names to the commands of today, beside those that
/// they have. A key that is taken there, or not allowed, is left out: it was
/// chosen for a page of its own and must not take one away here.
pub fn give(own: &mut BTreeMap<String, Vec<Chord>>, older: BTreeMap<String, Vec<Chord>>) {
    let reg: &Registry = registry();
    for (id, chords) in older {
        let Some((_, to, had)) = NAMES.iter().find(|n| n.0 == id) else {
            continue;
        };
        let Some(i) = reg.find(to) else { continue };
        let c = &reg.list[i];
        let mut keys = own.get(*to).unwrap_or(&c.defaults).clone();
        // Somebody chose others in its place.
        if !own.contains_key(*to) {
            keys.retain(|k| Chord::parse(had) != Some(*k) || chords.contains(k));
        }
        for chord in chords {
            let map = Keymap::with(own.clone());
            if !keys.contains(&chord) && map.free(c, chord) {
                keys.push(chord);
            }
        }
        own.insert(to.to_string(), keys);
    }
}

#[cfg(test)]
#[path = "older_tests.rs"]
mod tests;
