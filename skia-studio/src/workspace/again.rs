// SPDX-License-Identifier: GPL-3.0-or-later
//! Two keys beside the clip in an editor while it plays from its slot. They
//! start it again, from its beginning or from the cursor.
use super::*;
use crate::studio::commands;

/// Draw them up to `right`, if there is something to start. Returns the room
/// that they take.
pub(super) fn keys(d: &mut Draw<'_>, v: &View<'_>, right: f32, y: f32, h: f32) -> f32 {
    if !v.studio.again_shown() {
        return 0.;
    }
    let mut at = right;
    for (id, label, w) in [
        ("launcher.again-cursor", "Here", room::or(34., 40.)),
        ("launcher.again", "Again", room::or(40., 46.)),
    ] {
        at -= w;
        let a = Action::Command(commands::index(id) as u16);
        key(d, at, y, w - 2., h, false, LIT, heat(v, a));
        d.center(at + w / 2. - 1., y + h / 2., 10., label, TEXT);
        d.hit(a, at, y, w - 2., h);
    }
    right - at
}
