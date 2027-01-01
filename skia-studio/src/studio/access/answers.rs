// SPDX-License-Identifier: GPL-3.0-or-later
//! What each answer to a question of the program brings about, for somebody who
//! hears one button after the other and has the question itself no longer in
//! the ear.

/// In the words of whoever asks where the answer is not known here.
pub(super) fn about(answer: &str, question: &str) -> String {
    let own = match answer {
        "Cancel" => "Leaves everything as it was",
        "Choose another file" => "Goes back to the choice of a file",
        "Choose another name" => "Goes back to the field for the name",
        "Delete for good" => "Takes it away. This cannot be undone",
        "Discard changes" => "Goes on without what was changed since the project was saved",
        "Make them plain" => "New ones are plain again, as they come with the program",
        "Overwrite" => "Writes over what the other program has saved",
        "Play and bounce" => "Plays the song once through the hardware and records it",
        "Recover" => "Opens the copy that was kept",
        "Replace" => "Writes over the file that has this name",
        "Save" => "Saves the project first and then goes on",
        "Save under another name" => "Asks for a new name and leaves the file as it is",
        "Try again" => "Saves to the same file once more",
        "Yes, use it" => "Goes on with this file",
        _ => question,
    };
    super::say::line(own)
}
