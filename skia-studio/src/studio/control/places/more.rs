// SPDX-License-Identifier: GPL-3.0-or-later
//! The rest of the table: places beyond strips, devices and the launcher. What
//! they do is in the files of the folder `reach`.
use super::{Kind, Row, Spot, COUNT, PLACE};

/// The pages that eight knobs are on, of whatever level.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Remote {
    Level,
    LevelName,
    Owner,
    Page,
    Pages,
    Name,
    Tags,
    Knob,
    Turn,
    Step,
    Find,
    /// The same among the pages of the device or of the track alone.
    FindOf(bool),
}

/// Words that no place began with before these.
pub(super) const ROOTS: [&str; 1] = ["remote"];
pub(super) const ROWS: &[Row] = {
    use Kind::*;
    use Remote as R;
    const fn r(x: R) -> Spot {
        Spot::Remote(x)
    }
    &[
        ("remote.level", Number(1., 4., true), true, r(R::Level), "Which pages the knobs are on: 1 is those of the device, 2 those for every device of its kind, 3 those of the track, folder or bus, and 4 those of the project. A level without pages gives the knobs back to the device."),
        ("remote.level_name", Text, false, r(R::LevelName), "The same in words."),
        ("remote.owner", Text, false, r(R::Owner), "The name of the device, track, folder or bus that the pages belong to."),
        ("remote.pages", COUNT, false, r(R::Pages), "How many pages there are of this sort."),
        ("remote.page", PLACE, true, r(R::Page), "Which of them the knobs are on."),
        ("remote.page_name", Text, false, r(R::Name), "What the page is called."),
        ("remote.tags", Text, false, r(R::Tags), "The tags of the page, with commas between them."),
        ("remote.knob.#", Setting, true, r(R::Knob), "One of the eight settings of the page."),
        ("remote.next_page", Action(""), false, r(R::Turn), "The next page. Behind the last one of the device come those for its kind, then those of the track, then those of the project, and then the device again. Whatever has no pages is left out."),
        ("remote.previous_page", Action(""), false, r(R::Turn), "The page before, the same way back."),
        ("remote.next_level", Action(""), false, r(R::Step), "Straight on to the next of the four that has pages."),
        ("remote.previous_level", Action(""), false, r(R::Step), "Straight back to the one before."),
        ("remote.find", Action("tag"), false, r(R::Find), "Goes to the next page that has this tag, wherever it is. Asked again it goes on to the one after that."),
        ("device.find_page", Action("tag"), false, r(R::FindOf(false)), "Goes to the next page of the device that has this tag."),
        ("track.find_page", Action("tag"), false, r(R::FindOf(true)), "Goes to the next page of the cursor track that has this tag. The knobs of remote are on it then."),
    ]
};
