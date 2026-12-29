// SPDX-License-Identifier: GPL-3.0-or-later
//! Rows of the registry for drawn curves and the window that edits them.
use super::{Run::Call, *};
use crate::studio::curves::Key as K;

/// Actions that work on while the window is open, as they change no page
/// behind it.
const THROUGH: [&str; 9] = [
    "transport.play",
    "transport.stop",
    "file.save",
    "edit.undo",
    "edit.redo",
    "view.scale-up",
    "view.scale-down",
    "view.scale-auto",
    "help.focus",
];
pub(super) fn through(c: &Command) -> bool {
    c.typing || THROUGH.contains(&&*c.id)
}

#[rustfmt::skip]
pub(super) fn all(r: &mut Rows) {
    use Run::Board as B;
    r.section("Drawn curves", Context::Global, 0);
    r.add("shape.edit", &[], "Edit drawn curve", "Open a large window for the curve of the modulator, module or device with the focus", Call(Studio::curves_open))
        .when(Studio::curves_refusal);
    r.add("shape.choose", &[], "Choose drawn curve", "Choose among pictures of the curves of the program and those that you saved", Call(Studio::curves_choose))
        .when(Studio::curves_refusal);
    r.add("shape.save", &[], "Save drawn curve", "Keep the curve with the focus in the library, for every place that draws one", Call(Studio::curves_save))
        .when(|a| a.curves_refusal().or_else(|| a.no_library()));

    r.section("Curve window", Context::Board, 0);
    r.add("board.next", &["Tab"], "Next point or picture", "Move to the next point, or to the next picture in the list", B(K::Point(1))).repeats();
    r.add("board.previous", &["Shift+Tab"], "Previous point or picture", "Move to the point or picture before", B(K::Point(-1))).repeats();
    r.add("board.first", &["Home"], "First point or picture", "Move to the first one", B(K::Edge(false)));
    r.add("board.last", &["End"], "Last point or picture", "Move to the last one", B(K::Edge(true)));
    for (id, keys, name, about, key) in [
        ("board.left", "Left", "Point earlier", "Move the point to the grid line before, or a little without a grid", K::Across(-1, false)),
        ("board.right", "Right", "Point later", "Move the point to the next grid line, or a little without a grid", K::Across(1, false)),
        ("board.up", "Up", "Point up", "Raise the point to the next grid line, or a little without a grid", K::Up(1, false)),
        ("board.down", "Down", "Point down", "Lower the point to the grid line below, or a little without a grid", K::Up(-1, false)),
        ("board.left-fine", "Shift+Left", "Point a little earlier", "Move the point in small steps, past the grid", K::Across(-1, true)),
        ("board.right-fine", "Shift+Right", "Point a little later", "Move the point in small steps, past the grid", K::Across(1, true)),
        ("board.up-fine", "Shift+Up", "Point a little up", "Raise the point in small steps, past the grid", K::Up(1, true)),
        ("board.down-fine", "Shift+Down", "Point a little down", "Lower the point in small steps, past the grid", K::Up(-1, true)),
        ("board.earlier", "Ctrl+Up", "Bend early", "Have the line behind the point do most of its way first", K::Bend(1, false)),
        ("board.later", "Ctrl+Down", "Bend late", "Have the line behind the point do most of its way last", K::Bend(-1, false)),
        ("board.earlier-fine", "Ctrl+Shift+Up", "Bend a little early", "The same in small steps", K::Bend(1, true)),
        ("board.later-fine", "Ctrl+Shift+Down", "Bend a little late", "The same in small steps", K::Bend(-1, true)),
    ] {
        r.add(id, &[keys], name, about, B(key)).repeats();
    }
    r.add("board.add", &["Enter", "Keypad Enter"], "Add point or use picture", "Add a point in the middle of the line behind this one. In the list, use the picture", B(K::Add));
    r.add("board.remove", &["Delete", "Backspace"], "Remove point", "Take the point with the focus away", B(K::Remove)).repeats();
    r.add("board.line", &["B"], "Next kind of line", "Hold, line, bent or S-shape, for the way from this point to the next", B(K::Line(1))).loose(ANY);
    r.add("board.line-back", &["Shift+B"], "Previous kind of line", "The same the other way round", B(K::Line(-1)));
    r.add("board.time", &["T"], "Finer time grid", "Points keep to more lines across. After the finest comes none", B(K::Time(1)));
    r.add("board.time-back", &["Shift+T"], "Coarser time grid", "Points keep to fewer lines across", B(K::Time(-1)));
    r.add("board.level", &["V"], "Finer level grid", "Points keep to more lines up. After the finest comes none", B(K::Level(1)));
    r.add("board.level-back", &["Shift+V"], "Coarser level grid", "Points keep to fewer lines up", B(K::Level(-1)));
    r.add("board.backward", &["R"], "Curve backwards", "Turn the whole curve round in time", B(K::Backward));
    r.add("board.turn", &["I"], "Curve upside down", "Turn high to low and low to high", B(K::Turned));
    r.add("board.other", &["O"], "Other curve of the device", "Go to the second curve of a device that has two, and back", B(K::Other))
        .when(|a| (!a.curves_two()).then_some("There is only one curve here"));
    r.add("board.pictures", &["P"], "Pictures of curves", "Give the keys to the list of curves, or back to the points", B(K::Side));
    r.add("board.sort", &["C"], "Next sort of curves", "Show the curves of another category in the list", B(K::Category(1)));
    r.add("board.sort-back", &["Shift+C"], "Previous sort of curves", "Show the curves of the category before", B(K::Category(-1)));
    r.add("board.save", &["S"], "Save curve from its window", "Keep this curve in the library under a name", B(K::Save));
    r.add("board.close", &["Esc"], "Close curve window", "Go back to the page. The curve stays as it is", B(K::Close));
}
