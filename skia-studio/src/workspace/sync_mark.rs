// SPDX-License-Identifier: GPL-3.0-or-later
//! What the program keeps in step with, as a small mark beside the time: a
//! ring while it looks for that, and a full dot once it holds it.
use super::*;

/// The part of the page that is about it.
fn open(name: &str) -> Action {
    let page = match name {
        "Session" => "go.sync",
        _ => "go.sync-midi",
    };
    Action::Command(commands::index(page) as u16)
}
pub(super) fn at(a: Action) -> bool {
    a == open("Session") || a == open("")
}
/// The cell of the time ends at `right`. Its second line is at `y`.
pub(super) fn draw(d: &mut Draw<'_>, v: &View<'_>, right: f32, y: f32) {
    let Some(mark) = v.studio.sync_mark() else {
        return;
    };
    let open = open(mark.name);
    let hot = heat(v, open);
    let ink = if mark.locked { TEXT } else { MID };
    let ink = mix(ink, HOT, hot * 0.5);
    d.right(right, y, 10., mark.name, ink);
    let x = right - d.measure(mark.name, 10.) - 8.;
    d.circle(x, y, 3., if mark.locked { HOT } else { MID });
    if !mark.locked {
        d.circle(x, y, 2., WELL);
    }
    d.hit(open, x - 6., y - 8., right - x + 8., 15.);
}
/// The same in words.
pub(super) fn describe(v: &View<'_>) -> String {
    let Some(mark) = v.studio.sync_mark() else {
        return String::new();
    };
    let held = if mark.locked { "locked" } else { "not locked" };
    told!("{words}, {held}. Click for the Sync page", words = mark.words, held)
}
