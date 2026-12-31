// SPDX-License-Identifier: GPL-3.0-or-later
//! Commands of what the mixer shows beside its faders. What each does is in
//! `studio/strips.rs` and the files beside it.
use super::*;
use crate::studio::mixer::Key;
use crate::studio::strips::{knobs::Leaf, row::Of, Piece, View};

type Way = fn(&Studio) -> Option<&'static str>;
const AUTO: Way = |a| a.strip_auto_refusal();
const HELD: Way = |a| a.strip_back_refusal();
const DEVICE: Way = |a| a.insert_refusal();
const KNOBS: Way = |a| a.knobs_refusal();
const ROW: Way = |a| a.strip_row_refusal();

#[rustfmt::skip]
pub(super) fn register(r: &mut Rows) {
    use Run::Call;
    r.section("Mixer", Context::Mixer, 0);
    r.add("mixer.auto-mode", &["W"], "Write mode of this strip", "Step through off, touch, latch and write for the curves of this strip", Call(|a| a.strip_mode(1))).when(AUTO);
    r.add("mixer.auto-mode-back", &["Shift+W"], "Previous write mode of this strip", "The same choices the other way", Call(|a| a.strip_mode(-1))).when(AUTO);
    r.add("mixer.auto-read", &["Shift+Q"], "Strip follows its curves", "Let this strip follow its curves, or leave it as it is set", Call(Studio::strip_read)).when(AUTO);
    r.add("mixer.auto-back", &["Q"], "Hand this strip back to its curves", "Settings of this strip that were moved by hand follow their curves again", Call(Studio::strip_back)).when(HELD);
    r.add("mixer.lanes", &["V"], "Automation lanes below the strips", "Show one lane below every strip, for the same setting of all, or hide them", Call(Studio::row_toggle));
    r.add("mixer.lane-here", &["K"], "Lane of this strip control", "Show the lanes of the control with the focus, and give the keys to that of this strip", Call(Studio::row_mine));
    r.add("mixer.lane-find", &["Shift+K"], "Find a setting for the lanes of the mixer", "List every setting of this strip. The lanes below the strips show the chosen one", Call(|a| a.row_about(Of::Find, 1))).when(AUTO);
    r.add("mixer.lane-next", &["."], "Next setting of the lanes", "From the faders to the pans, the mutes and the sends of this strip", Call(|a| a.row_turn(1))).when(ROW);
    r.add("mixer.lane-previous", &[","], "Previous setting of the lanes", "The same settings the other way", Call(|a| a.row_turn(-1))).when(ROW);
    r.add("mixer.lane-moved", &["J"], "Lanes of what was moved last", "The lanes below the strips show the setting that was moved last", Call(|a| a.row_about(Of::Last, 1)));
    r.add("mixer.lanes-higher", &["Shift+."], "Higher lanes in the mixer", "Give the lanes below the strips more height", Call(|a| a.row_taller(1))).when(ROW).repeats();
    r.add("mixer.lanes-lower", &["Shift+,"], "Lower lanes in the mixer", "Give the lanes below the strips less height", Call(|a| a.row_taller(-1))).when(ROW).repeats();
    r.add("mixer.tall", &["L"], "Tall meters in the mixer", "Give most of each strip to its meter, with loudness, true peak and gain reduction, or go back", Call(Studio::strips_tall));
    r.add("mixer.pictures", &["I"], "Pictures of devices on strips", "Show what each device of a strip does in a small picture, or its name alone", Call(Studio::strips_pictures));
    r.add("mixer.solo-add", &["Shift+P"], "Add strip to the solos", "Solo this strip beside others, or end its solo, whatever the settings say about other solos", Call(Studio::solo_add_strip)).when(|a| a.mixer_refusal(Key::Solo));
    r.add("mixer.knobs", &["Y"], "Remote controls on strips", "Show the eight remote controls of each strip on it, or hide them", Call(Studio::strips_knobs));
    r.add("mixer.knobs-next", &["Page Down"], "Next remote page of this strip", "Turn the remote controls on this strip to the next page", Call(|a| a.knobs_turn(1))).when(KNOBS).repeats();
    r.add("mixer.knobs-previous", &["Page Up"], "Previous remote page of this strip", "Turn the remote controls on this strip to the page before", Call(|a| a.knobs_turn(-1))).when(KNOBS).repeats();
    r.add("mixer.carry-left", &["Alt+Left"], "Move insert to previous strip", "Take the sound device with the focus to the strip at the left, behind its devices", Call(|a| a.insert_aside(-1))).when(DEVICE);
    r.add("mixer.carry-right", &["Alt+Right"], "Move insert to next strip", "Take the sound device with the focus to the strip at the right, behind its devices", Call(|a| a.insert_aside(1))).when(DEVICE);
    r.add("mixer.show", &["Shift+V"], "What the mixer shows", "Open or close the list of what this mixer shows", Call(Studio::strips_menu));
}
/// The command that a part of the mixer stands for.
pub(super) fn of(part: mixer::Part) -> Option<&'static str> {
    use mixer::Part as M;
    Some(match part {
        M::Auto(_, Piece::Mode) => "mixer.auto-mode",
        M::Auto(_, Piece::Read) => "mixer.auto-read",
        M::Auto(_, Piece::Back) => "mixer.auto-back",
        M::View(View::Tall) => "mixer.tall",
        M::View(View::Pictures) => "mixer.pictures",
        M::View(View::Knobs) => "mixer.knobs",
        M::Page(_, Leaf::On) => "mixer.knobs-next",
        M::Page(_, Leaf::Back) => "mixer.knobs-previous",
        M::View(View::Lanes) => "mixer.lanes",
        M::View(View::Menu) => "mixer.show",
        M::View(View::Row(Of::Find)) => "mixer.lane-find",
        M::View(View::Row(Of::Last)) => "mixer.lane-moved",
        _ => return None,
    })
}
