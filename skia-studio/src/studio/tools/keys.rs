// SPDX-License-Identifier: GPL-3.0-or-later
//! Commands of the tools and of snapping. Digits, so that they work in every
//! editor, also while the letters play a piano.
use super::super::tools::{grid::Turn, select::Choice, Tool};
use super::*;

fn taking(a: &Studio) -> Option<&'static str> {
    elsewhere(a).or(a.capturing().then_some(TAKING))
}
fn elsewhere(a: &Studio) -> Option<&'static str> {
    a.tool_elsewhere()
}

#[rustfmt::skip]
pub(super) fn tools(r: &mut Rows) {
    use Run::Call;
    r.section("Tools", Context::Global, 0);
    r.add("tool.pointer", &["4"], "Pointer", "Select, move and resize in the editor that has the keys", Call(|a| a.tool_choose(Tool::Pointer)))
        .when(elsewhere);
    r.add("tool.time", &["5"], "Time tool", "Mark a range of time by dragging over tracks, and over lanes with automation", Call(|a| a.tool_choose(Tool::Time)))
        .when(elsewhere);
    r.add("tool.pencil", &["6"], "Pencil", "Draw clips, notes, fades and points of curves", Call(|a| a.tool_choose(Tool::Pencil)))
        .when(elsewhere);
    r.add("tool.knife", &["7"], "Knife", "Split clips, notes and events where you click, or add a point in a lane. Alt does so at every grid line", Call(|a| a.tool_choose(Tool::Knife)))
        .when(elsewhere);
    r.add("tool.eraser", &["8"], "Eraser", "Delete what you drag over, or only that part of it with Alt", Call(|a| a.tool_choose(Tool::Eraser)))
        .when(elsewhere);
    r.add("tool.audition", &[], "Audition tool", "Hear a clip, a slot, a sound that was found or notes for as long as the button is held on them", Call(|a| a.tool_choose(Tool::Audition)))
        .when(|a| a.tool_missing(Tool::Audition));
    r.add("tool.spray", &[], "Spray tool", "Scatter notes, or copies of the selected clips, along the way of the pointer", Call(|a| a.tool_choose(Tool::Spray)))
        .when(|a| a.tool_missing(Tool::Spray));
    r.add("tool.use", &["9"], "Use tool at cursor", "Do what the tool does at the playhead and the selected tracks, or at the note cursor", Call(|a| a.tool_use(false)))
        .when(taking);
    r.add("tool.use-second", &["Shift+9"], "Use tool its second way", "The same as with Alt: all grid lines, only a part, or time on all tracks", Call(|a| a.tool_use(true)))
        .when(taking);

    r.section("Select", Context::Global, 0);
    r.add("select.track", &["Shift+6"], "Select all in track", "Select every clip on the selected tracks, or every note, event or point in the editor that has the keys", Call(|a| a.select(Choice::Track)))
        .when(|a| a.select_refusal(Choice::Track));
    r.add("select.to-end", &["Ctrl+Shift+6"], "Select to the end", "Select everything from the first selected clip, note or event on, or from the playhead", Call(|a| a.select(Choice::ToEnd)))
        .when(|a| a.select_refusal(Choice::ToEnd));
    r.add("select.invert", &["Shift+5"], "Invert selection", "Select what is not selected, and leave out what is", Call(|a| a.select(Choice::Invert)))
        .when(|a| a.select_refusal(Choice::Invert));
    r.section("Layers", Context::Global, 0);
    r.add("layers.show", &["Ctrl+4"], "Edit clips together", "Show the notes of all selected clips on the piano roll, each in the colour of its track", Call(Studio::layers_turn))
        .when(Studio::layers_turn_refusal);
    r.section("Views", Context::Global, 0);
    r.add("view.zoom-range", &["Ctrl+Shift+9"], "Zoom to marked time", "Fill the editor that has the keys with the marked time", Call(Studio::zoom_range))
        .when(Studio::zoom_range_refusal);
    r.add("view.zoom-back", &["Alt+0"], "Back to last view", "Show what this editor showed before the last zoom", Call(|a| a.view_back(false))).repeats()
        .when(|a| a.view_refusal(false));
    r.add("view.zoom-forward", &["Ctrl+Shift+0"], "Forward to next view", "Go to the view that was there before going back", Call(|a| a.view_back(true))).repeats()
        .when(|a| a.view_refusal(true));
    r.add("view.follow", &["Ctrl+Shift+8"], "Keep playhead in view", "Let the view go along with the playhead, or let it stay where it is", Call(Studio::follow_turn));
    super::super::notelook::commands(r);

    r.section("Snapping", Context::Global, 0);
    r.add("snap.relative", &["Alt+Shift+4"], "Relative grid", "Move by whole steps, and keep the distance that something has from the grid", Call(|a| a.snap_turn(Turn::Relative)));
    r.add("snap.edges", &["Alt+Shift+5"], "Snap to edges", "Let edges of clips and events, and points in lanes, hold what comes near", Call(|a| a.snap_turn(Turn::Edges)));
    r.add("snap.marks", &["Alt+Shift+6"], "Snap to markers", "Let markers and the playhead hold what comes near", Call(|a| a.snap_turn(Turn::Marks)));
    r.add("snap.coarser", &["Alt+Shift+7"], "Coarser grid", "Make the grid of all editors coarser, up to one that follows the zoom", Call(|a| a.snap_turn(Turn::Value(-1)))).repeats();
    r.add("snap.finer", &["Alt+Shift+8"], "Finer grid", "Make the grid of all editors finer", Call(|a| a.snap_turn(Turn::Value(1)))).repeats();
    r.add("snap.division", &["Alt+Shift+9"], "Grid division", "Straight, triplet, dotted or quintuplet values", Call(|a| a.snap_turn(Turn::Division(1))));
}
/// Those that one editor has for itself, listed behind the other keys of it.
#[rustfmt::skip]
pub(super) fn tools_inside(r: &mut Rows) {
    use Run::Call;
    r.section("Arrangement: marked time", Context::Arrange, 0);
    r.add("range.repeat", &["Shift+7"], "Repeat marked time", "Type how many times the marked time comes again. What follows moves later", Call(Studio::marked_ask))
        .when(Studio::marked_refusal);
    r.add("range.reverse", &["Shift+8"], "Reverse marked time", "Play the marked time backwards, clips and what is in them", Call(Studio::marked_turn))
        .when(Studio::marked_turn_refusal);

    r.section("Arrangement: select alike", Context::Arrange, 0);
    r.add("select.same-name", &["Shift+4"], "Select same name", "Select every clip that has the name of a selected one", Call(|a| a.select(Choice::Name)))
        .when(|a| a.select_refusal(Choice::Name));
    r.add("select.same-color", &["Ctrl+Shift+4"], "Select same color", "Select every clip that has the color of a selected one", Call(|a| a.select(Choice::Color)))
        .when(|a| a.select_refusal(Choice::Color));
    r.section("Notes: select alike", Context::Notes, 0);
    r.add("notes.same-pitch", &["Shift+4"], "Select same pitch", "Select every note on the keys of the selected ones, in all layers that are not locked", Call(|a| a.select(Choice::Pitch)))
        .when(|a| a.select_refusal(Choice::Pitch));
    r.add("notes.same-octaves", &["Ctrl+Shift+4"], "Select same pitch in all octaves", "Select every C if a C is selected, however high or low", Call(|a| a.select(Choice::Octaves)))
        .when(|a| a.select_refusal(Choice::Octaves));
    r.section("Events: choose alike", Context::Events, 0);
    r.add("events.same-name", &["Shift+4"], "Choose events of same name", "Choose every event that has the name of a chosen one", Call(|a| a.select(Choice::Name)))
        .when(|a| a.select_refusal(Choice::Name));
    r.add("events.same-color", &["Ctrl+Shift+4"], "Choose events of same color", "Choose every event that has the color of a chosen one", Call(|a| a.select(Choice::Color)))
        .when(|a| a.select_refusal(Choice::Color));

    r.section("Notes: layers", Context::Notes, 0);
    r.add("layers.next", &["Ctrl+5"], "Next layer", "Make the next clip on the roll the one that gets new notes", Call(|a| a.layers_step(1))).repeats()
        .when(Studio::sheet_layers_refusal);
    r.add("layers.previous", &["Ctrl+Shift+5"], "Previous layer", "Make the clip before on the roll the one that gets new notes", Call(|a| a.layers_step(-1))).repeats()
        .when(Studio::sheet_layers_refusal);
    r.add("layers.hide", &["Ctrl+6"], "Hide layer", "Take the notes of the active layer off the roll, or bring them back", Call(|a| a.layers_own(true)))
        .when(Studio::sheet_layers_refusal);
    r.add("layers.lock", &["Ctrl+7"], "Lock layer", "Show the notes of the active layer, but let nothing change them", Call(|a| a.layers_own(false)))
        .when(Studio::sheet_layers_refusal);
    r.add("layers.others", &["Ctrl+8"], "Lock other layers", "Lock all layers but the active one, or free them all", Call(Studio::layers_alone))
        .when(Studio::sheet_layers_refusal);
    r.add("layers.keep", &["Ctrl+9"], "Keep active layer", "Whether choosing a note of another layer leaves the active one as it is", Call(Studio::layers_keep));
    r.add("layers.sound", &["Ctrl+0"], "Sound above notes", "Show the waves of selected audio clips above the notes of the layers", Call(Studio::layers_sound));
}
