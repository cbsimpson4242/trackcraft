// SPDX-License-Identifier: GPL-3.0-or-later
//! What each answer to a question of the program brings about, for somebody who
//! hears one button after the other and has the question itself no longer in
//! the ear.

/// In the words of whoever asks where the answer is not known here.
pub(super) fn about(answer: &str, question: &str) -> String {
    let own = match answer {
        "Add key" => "Waits for one more key for the chosen action, which keeps the others",
        "Cancel" => "Leaves everything as it was",
        "Change key" => "Waits for a key, which takes the place of those that the chosen action has",
        "Choose another file" => "Goes back to the choice of a file",
        "Choose another name" => "Goes back to the field for the name",
        "Close" => "Goes back to where you were",
        "Delete for good" => "Takes it away. This cannot be undone",
        "Discard changes" => "Goes on without what was changed since the project was saved",
        "Find by key" => "Waits for a key and lists what it does on every page",
        "Make them plain" => "New ones are plain again, as they come with the program",
        "Overwrite" => "Writes over what the other program has saved",
        "Pin to the bar" => "Keeps a button for the chosen action on the bar of this window, or takes it away",
        "Play and bounce" => "Plays the song once through the hardware and records it",
        "Recover" => "Opens the copy that was kept",
        "Remove keys" => "Leaves the chosen action without a key",
        "Replace" => "Writes over the file that has this name",
        "Replace device" => "Puts the new device there. What was listed as lost goes, and one undo brings it back",
        "Reset" => "Gives the chosen action the key back that it came with",
        "Reset all" => "Gives every action the key back that it came with",
        "Save" => "Saves the project first and then goes on",
        "Save under another name" => "Asks for a new name and leaves the file as it is",
        "Shortcut sets" => "Opens the sets of keys, to choose, keep or share one",
        "Swap keys" => "Each of the two actions gets the key of the other one",
        "Try again" => "Saves to the same file once more",
        "Use it here" => "The other action loses this key",
        "Write key list" => "Writes a file with every action and its keys",
        "Yes, use it" => "Goes on with this file",
        _ => question,
    };
    super::say::line(own)
}
