// SPDX-License-Identifier: GPL-3.0-or-later
//! Commands of the tools and of snapping. Digits, so that they work in every
//! editor, also while the letters play a piano.
use super::super::tools::{grid::Turn, Tool};
use super::*;

fn taking(a: &Studio) -> Option<&'static str> {
    a.capturing().then_some(TAKING)
}

#[rustfmt::skip]
pub(super) fn tools(r: &mut Rows) {
    use Run::Call;
    r.section("Tools", Context::Global, 0);
    r.add("tool.pointer", &["4"], "Pointer", "Select, move and resize in the editor that has the keys", Call(|a| a.tool_choose(Tool::Pointer)));
    r.add("tool.time", &["5"], "Time tool", "Mark a range of time by dragging over one or several tracks", Call(|a| a.tool_choose(Tool::Time)));
    r.add("tool.pencil", &["6"], "Pencil", "Draw clips, notes, fades and points of curves", Call(|a| a.tool_choose(Tool::Pencil)));
    r.add("tool.knife", &["7"], "Knife", "Split clips, notes and events where you click, or at every grid line with Alt", Call(|a| a.tool_choose(Tool::Knife)));
    r.add("tool.eraser", &["8"], "Eraser", "Delete what you drag over, or only that part of it with Alt", Call(|a| a.tool_choose(Tool::Eraser)));
    r.add("tool.use", &["9"], "Use tool at cursor", "Do what the tool does at the playhead and the selected tracks, or at the note cursor", Call(|a| a.tool_use(false)))
        .when(taking);
    r.add("tool.use-second", &["Shift+9"], "Use tool its second way", "The same as with Alt: all grid lines, only a part, or time on all tracks", Call(|a| a.tool_use(true)))
        .when(taking);

    r.section("Arrangement: marked time", Context::Arrange, 0);
    r.add("range.repeat", &["Shift+7"], "Repeat marked time", "Type how many times the marked time comes again. What follows moves later", Call(Studio::marked_ask))
        .when(Studio::marked_refusal);
    r.add("range.reverse", &["Shift+8"], "Reverse marked time", "Play the marked time backwards, clips and what is in them", Call(Studio::marked_turn))
        .when(Studio::marked_turn_refusal);

    r.section("Layers", Context::Global, 0);
    r.add("layers.show", &["Ctrl+4"], "Edit clips together", "Show the notes of all selected clips on the piano roll, each in the colour of its track", Call(Studio::layers_turn))
        .when(Studio::layers_turn_refusal);
    r.section("Notes: layers", Context::Notes, 0);
    r.add("layers.next", &["Ctrl+5"], "Next layer", "Make the next clip on the roll the one that gets new notes", Call(|a| a.layers_step(1))).repeats()
        .when(Studio::layers_refusal);
    r.add("layers.previous", &["Ctrl+Shift+5"], "Previous layer", "Make the clip before on the roll the one that gets new notes", Call(|a| a.layers_step(-1))).repeats()
        .when(Studio::layers_refusal);
    r.add("layers.hide", &["Ctrl+6"], "Hide layer", "Take the notes of the active layer off the roll, or bring them back", Call(|a| a.layers_own(true)))
        .when(Studio::layers_refusal);
    r.add("layers.lock", &["Ctrl+7"], "Lock layer", "Show the notes of the active layer, but let nothing change them", Call(|a| a.layers_own(false)))
        .when(Studio::layers_refusal);
    r.add("layers.others", &["Ctrl+8"], "Lock other layers", "Lock all layers but the active one, or free them all", Call(Studio::layers_alone))
        .when(Studio::layers_refusal);
    r.add("layers.keep", &["Ctrl+9"], "Keep active layer", "Whether choosing a note of another layer leaves the active one as it is", Call(Studio::layers_keep));
    r.add("layers.sound", &["Ctrl+0"], "Sound above notes", "Show the waves of selected audio clips above the notes of the layers", Call(Studio::layers_sound));

    r.section("Snapping", Context::Global, 0);
    r.add("snap.relative", &["Alt+4"], "Relative grid", "Move by whole steps, and keep the distance that something has from the grid", Call(|a| a.snap_turn(Turn::Relative)));
    r.add("snap.edges", &["Alt+5"], "Snap to edges", "Let edges of clips and events hold what comes near", Call(|a| a.snap_turn(Turn::Edges)));
    r.add("snap.marks", &["Alt+6"], "Snap to markers", "Let markers and the playhead hold what comes near", Call(|a| a.snap_turn(Turn::Marks)));
    r.add("snap.coarser", &["Alt+7"], "Coarser grid", "Make the grid of all editors coarser, up to one that follows the zoom", Call(|a| a.snap_turn(Turn::Value(-1)))).repeats();
    r.add("snap.finer", &["Alt+8"], "Finer grid", "Make the grid of all editors finer", Call(|a| a.snap_turn(Turn::Value(1)))).repeats();
    r.add("snap.division", &["Alt+9"], "Grid division", "Straight, triplet, dotted or quintuplet values", Call(|a| a.snap_turn(Turn::Division(1))));
}
