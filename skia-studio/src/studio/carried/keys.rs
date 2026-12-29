// SPDX-License-Identifier: GPL-3.0-or-later
//! Commands for the curves that notes and events carry. Their keys only count
//! while the curves have them, and what they leave free goes to the piano roll
//! or to the events. What each does is in `studio/carried.rs`.
use super::super::carried::{Dial, Key};
use super::*;

/// Ways to the curves, from anywhere and from the events of a clip.
#[rustfmt::skip]
pub(super) fn ways(r: &mut Rows) {
    r.section("Notes and events: curves", Context::Global, 0);
    r.add("curves.open", &[], "Event curves", "Show the curves that notes or events carry for settings, and give them the keys", Run::Carried(Key::Open));
    r.section("Events: curves for settings", Context::Events, 0);
    r.add("events.curves", &["Alt+K"], "Curves of events for settings", "Show what the chosen events move on their track, and give these curves the keys", Run::Call(|a| a.carried_command(Key::Open)))
        .when(|a| a.carried_refusal(Key::Open));
}

#[rustfmt::skip]
pub(super) fn curves(r: &mut Rows) {
    use Run::Carried as C;
    let here = Context::Carried;
    r.section("Event curves: which one", here, 0);
    r.add("curves.choose", &["A", "Enter", "Keypad Enter"], "Add event curve", "Choose any setting of the track for the selected notes or events from a list", C(Key::Choose));
    r.add("curves.learn", &["M"], "Event curve for the control you move", "The next control of the track that is moved, on any page, gets a curve", C(Key::Learn));
    r.add("curves.next", &["Page Down"], "Next event curve", "Show the curve for the next setting", C(Key::Trace(1)));
    r.add("curves.previous", &["Page Up"], "Previous event curve", "Show the curve for the setting before", C(Key::Trace(-1)));
    r.add("curves.remove", &["Ctrl+Delete", "Ctrl+Backspace"], "Remove event curve", "Take the curve for this setting from the selected notes or events", C(Key::Drop));
    r.add("curves.clear", &["Ctrl+Shift+Delete"], "Remove all event curves", "Take every curve from the selected notes or events", C(Key::Clear));
    r.add("curves.same", &["E"], "Same event curve on all selected", "Give this curve to every selected note or event", C(Key::Same));
    r.add("curves.copy", &["Ctrl+C"], "Copy event curves", "Copy all curves of the first selected note or event", C(Key::Copy));
    r.add("curves.paste", &["Ctrl+V"], "Paste event curves", "Give the copied curves to every selected note or event, in place of theirs", C(Key::Paste));
    r.add("curves.leave", &["Esc"], "Leave event curves", "Cancel, choose no point, or give the keys back to the notes or events", C(Key::Escape)).loose(SHIFT);
    r.add("curves.help", &["H"], "Event curve keys", "Show or hide the list of keys for event curves", C(Key::Help)).loose(SHIFT);

    r.section("Event curves: points", here, 0);
    r.add("curves.next-point", &["Right"], "Next point of event curve", "Choose the next point", C(Key::Step(1)));
    r.add("curves.previous-point", &["Left"], "Previous point of event curve", "Choose the point before", C(Key::Step(-1)));
    r.add("curves.extend-next", &["Shift+Right"], "Choose next curve point too", "Keep the chosen points and add the next one", C(Key::Extend(1)));
    r.add("curves.extend-previous", &["Shift+Left"], "Choose previous curve point too", "Keep the chosen points and add the one before", C(Key::Extend(-1)));
    r.add("curves.all", &["Ctrl+A"], "Choose all points of event curve", "Choose every point of this curve", C(Key::All));
    r.add("curves.add", &["N"], "Add point to event curve", "Add a point halfway to the next one, without changing the curve", C(Key::Add)).loose(SHIFT);
    r.add("curves.delete", &["Delete", "Backspace"], "Remove points of event curve", "Delete the chosen points", C(Key::Delete)).loose(SHIFT);
    r.add("curves.up", &["Up"], "Raise points of event curve", "Raise the chosen points by a hundredth", C(Key::Raise(1, false)));
    r.add("curves.down", &["Down"], "Lower points of event curve", "Lower the chosen points by a hundredth", C(Key::Raise(-1, false)));
    r.add("curves.up-fine", &["Shift+Up"], "Raise curve points slightly", "Raise the chosen points by a thousandth", C(Key::Raise(1, true)));
    r.add("curves.down-fine", &["Shift+Down"], "Lower curve points slightly", "Lower the chosen points by a thousandth", C(Key::Raise(-1, true)));
    r.add("curves.later", &["Ctrl+Right"], "Move curve points later", "Move the chosen points later by the grid, or by 10 ms", C(Key::Shift(1, false)));
    r.add("curves.earlier", &["Ctrl+Left"], "Move curve points earlier", "Move the chosen points earlier by the grid, or by 10 ms", C(Key::Shift(-1, false)));
    r.add("curves.later-fine", &["Ctrl+Shift+Right"], "Move curve points slightly later", "Move the chosen points a little later", C(Key::Shift(1, true)));
    r.add("curves.earlier-fine", &["Ctrl+Shift+Left"], "Move curve points slightly earlier", "Move the chosen points a little earlier", C(Key::Shift(-1, true)));
    r.add("curves.shape", &["S"], "Shape of event curve", "Line, hold, curve or S-shape behind the chosen points, or all of them", C(Key::Shape(1)));
    r.add("curves.shape-previous", &["Shift+S"], "Previous shape of event curve", "Go through the shapes the other way", C(Key::Shape(-1)));
    r.add("curves.bend-up", &["Alt+Up"], "Bend event curve", "Bend the way behind the chosen points", C(Key::Turn(Dial::Bend, 1, false))).loose(SHIFT);
    r.add("curves.bend-down", &["Alt+Down"], "Bend event curve the other way", "Bend the way behind the chosen points the other way", C(Key::Turn(Dial::Bend, -1, false))).loose(SHIFT);

    r.section("Event curves: the whole curve", here, 0);
    r.add("curves.figure", &["F"], "Ready-made event curve", "Rise, fall, hill, dip, pulse, wave or flat, in place of the points", C(Key::Figure(1)));
    r.add("curves.figure-previous", &["Shift+F"], "Previous ready-made event curve", "Go through the ready-made curves the other way", C(Key::Figure(-1)));
    r.add("curves.more", &["Ctrl+Up"], "More of event curve", "Let the curve move its setting 5% of the range further", C(Key::Turn(Dial::Amount, 1, false)));
    r.add("curves.less", &["Ctrl+Down"], "Less of event curve", "Move the setting less. Below zero the curve works upside down", C(Key::Turn(Dial::Amount, -1, false)));
    r.add("curves.more-fine", &["Ctrl+Shift+Up"], "Slightly more of event curve", "Let the curve move its setting 1% further", C(Key::Turn(Dial::Amount, 1, true)));
    r.add("curves.less-fine", &["Ctrl+Shift+Down"], "Slightly less of event curve", "Move the setting 1% less", C(Key::Turn(Dial::Amount, -1, true)));
    r.add("curves.longer", &["Alt+Right"], "Longer event curve", "Let the curve end later, by the grid or by 10 ms", C(Key::Turn(Dial::Length, 1, false)));
    r.add("curves.shorter", &["Alt+Left"], "Shorter event curve", "Let the curve end earlier. Points behind its end are cut off", C(Key::Turn(Dial::Length, -1, false)));
    r.add("curves.longer-fine", &["Alt+Shift+Right"], "Slightly longer event curve", "Let the curve end a fifth of a step later", C(Key::Turn(Dial::Length, 1, true)));
    r.add("curves.shorter-fine", &["Alt+Shift+Left"], "Slightly shorter event curve", "Let the curve end a fifth of a step earlier", C(Key::Turn(Dial::Length, -1, true)));
    r.add("curves.clock", &["C"], "Event curve in beats or seconds", "Beats follow the tempo, seconds do not", C(Key::Clock)).loose(SHIFT);
    r.add("curves.loop", &["L"], "Loop event curve", "Start over at the end of the curve, or hold its last value", C(Key::Loop)).loose(SHIFT);
    r.add("curves.repeats", &["R"], "Event curves over repeats", "Repeats of a note or event start its curves over, or go on in them", C(Key::Steady)).loose(SHIFT);
}
