// SPDX-License-Identifier: GPL-3.0-or-later
//! Keys of the steps of a generator, and what can be done with them by name.
//! What each does is in `notefx/rows.rs`.
use super::*;

#[rustfmt::skip]
pub(super) fn register(r: &mut Rows) {
    use Run::Call;
    r.section("Step rows", Context::Rows, 0);
    r.add("rows.right", &["Right"], "Next step", "Go to the next step of the row, and from the last to the first", Call(|a| a.rows_move(1, 0))).repeats();
    r.add("rows.left", &["Left"], "Previous step", "Go to the step before", Call(|a| a.rows_move(-1, 0))).repeats();
    r.add("rows.down", &["Down"], "Next row", "Go to the row below", Call(|a| a.rows_move(0, 1))).repeats();
    r.add("rows.up", &["Up"], "Previous row", "Go to the row above", Call(|a| a.rows_move(0, -1))).repeats();
    r.add("rows.first", &["Home"], "First step", "Go to the first step of the row", Call(|a| a.rows_move(i32::MIN, 0)));
    r.add("rows.last", &["End"], "Last step", "Go to the last step of the row", Call(|a| a.rows_move(i32::MAX, 0)));
    r.add("rows.toggle", &["Space"], "Step on or off", "Turn the chosen step on or off. A stroke of a strum goes to its next kind: down, up, muted or a rest", Call(Studio::rows_toggle)).when(Studio::rows_refusal);
    r.add("rows.raise", &["Alt+Up"], "Raise the step", "Raise the value on the page for the chosen step", Call(|a| a.rows_nudge(1, false))).repeats().when(Studio::rows_refusal);
    r.add("rows.lower", &["Alt+Down"], "Lower the step", "Lower the value on the page for the chosen step", Call(|a| a.rows_nudge(-1, false))).repeats().when(Studio::rows_refusal);
    r.add("rows.raise-fine", &["Alt+Right"], "Raise the step a little", "Raise the value of the chosen step by one", Call(|a| a.rows_nudge(1, true))).repeats().when(Studio::rows_refusal);
    r.add("rows.lower-fine", &["Alt+Left"], "Lower the step a little", "Lower the value of the chosen step by one", Call(|a| a.rows_nudge(-1, true))).repeats().when(Studio::rows_refusal);
    r.add("rows.value", &["Page Down"], "Next value of the steps", "Show another value of the steps, such as velocity, chance or length", Call(|a| a.rows_value(1)));
    r.add("rows.value-back", &["Page Up"], "Previous value of the steps", "Show the value before", Call(|a| a.rows_value(-1)));
    r.add("rows.tie", &["T"], "Tie to the next step", "Let the step last up to the next one, and through it if that is on", Call(Studio::rows_tie)).when(Studio::rows_single);
    r.add("rows.mute", &["M"], "Mute the row", "Mute the row or let it play", Call(Studio::rows_mute)).when(Studio::rows_single);
    r.add("rows.later", &["."], "Turn the row later", "Move all steps of the row to the next place. The last one becomes the first", Call(|a| a.rows_shift(1))).repeats().when(Studio::rows_refusal);
    r.add("rows.earlier", &[","], "Turn the row earlier", "Move all steps of the row to the place before", Call(|a| a.rows_shift(-1))).repeats().when(Studio::rows_refusal);
    r.add("rows.random", &["R"], "Randomize the row", "Give the row other steps by chance", Call(|a| a.rows_random(1))).when(Studio::rows_refusal);
    r.add("rows.clear", &["Delete"], "Empty the row", "Turn all steps of the row off and forget their values", Call(|a| a.rows_random(-1))).when(Studio::rows_refusal);
    r.add("rows.leave", &["Esc"], "Leave the steps", "Give the keys to the controls beside the steps", Call(Studio::rows_leave));

    r.section("Step rows of the track", Context::Global, 0);
    r.add("rows.open", &[], "Steps of the step rows", "Open the steps of the Step rows or Strum effect of the selected track, with the keys on them", Call(Studio::rows_open));
    r.add("rows.write", &[], "Write step rows to a clip", "Make a clip of the notes that the open Step rows or Strum effect plays, from the bar at the playhead on, and turn it off", Call(Studio::rows_write)).when(Studio::rows_unwritten);
}
