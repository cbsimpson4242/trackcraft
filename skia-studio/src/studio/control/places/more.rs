// SPDX-License-Identifier: GPL-3.0-or-later
//! The rest of the table: places beyond strips, devices and the launcher. What
//! they do is in the files of the folder `reach`.
use super::{Kind, Row, Spot, Turn, BEATS, COUNT, PLACE};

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
    /// The clip of the launcher on the track of the pages.
    Clip,
    ClipTurn(Turn),
    Knob,
    Turn,
    Step,
    Find,
    /// The same among the pages of the device or of the track alone.
    FindOf(bool),
}

/// The notes of the open clip on a grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Steps {
    Ready,
    Clip,
    Count,
    Size,
    First,
    Key,
    Scale,
    Width,
    Height,
    Move,
    Playing,
    Clear,
    RowKey,
    State,
    On,
    Velocity,
    Length,
    Press,
}
/// What else there is of the song.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Song {
    Markers,
    Marker,
    MarkerName,
    MarkerAt,
    MarkerJump,
    MarkerAdd,
    Lane,
    LaneName,
    Points,
    PointAt,
    PointValue,
    PointText,
    PointRemove,
    PointAdd,
    Clips,
    ClipName,
    ClipStart,
    ClipLength,
    ClipChosen,
    ClipSelect,
    ClipMove,
    ClipSplit,
    ClipDuplicate,
    ClipDelete,
}
/// Modulators of the device in focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mover {
    Count,
    Add,
    Name,
    Kind,
    On,
    Remove,
    Assign,
    Goals,
    GoalName,
    Amount,
    Release,
}
/// Knobs outside of any device, and the message on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum User {
    Knob,
    Name,
    Text,
    Message,
}

/// Words that no place began with before these.
pub(super) const ROOTS: [&str; 7] = [
    "remote",
    "steps",
    "markers",
    "automation",
    "clips",
    "modulators",
    "user",
];
pub(super) const ROWS: &[Row] = {
    use Kind::*;
    use Mover as M;
    use Remote as R;
    use Song as G;
    use Steps as P;
    use User as U;
    const HALF: Kind = Number(0., 1., false);
    const KEYS: Kind = Number(0., 127., true);
    const MANY: Kind = Number(1., 64., true);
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
        ("remote.clip", Text, false, r(R::Clip), "The clip of the launcher that plays or waits on the track of the pages."),
        ("remote.progress", HALF, false, r(R::ClipTurn(Turn::Progress)), "How much of its round that clip has done, from 0 to 1."),
        ("remote.turn", Text, false, r(R::ClipTurn(Turn::Words)), "Which round it is in, or when it starts or ends, in a few words for a display."),
        ("remote.way", COUNT, false, r(R::ClipTurn(Turn::Way)), "1 if it was launched the first way, 2 after a launch the second way."),
        ("remote.release", Text, false, r(R::ClipTurn(Turn::Release)), "What happens to it once it is let go, while something holds it: stop, back or next."),
        ("remote.gone", Switch, false, r(R::ClipTurn(Turn::Gone)), "Whether it waits and was let go already."),
        ("remote.knob.#", Setting, true, r(R::Knob), "One of the eight settings of the page."),
        ("remote.next_page", Action(""), false, r(R::Turn), "The next page. Behind the last one of the device come those for its kind, then those of the track, then those of the project, and then the device again. Whatever has no pages is left out."),
        ("remote.previous_page", Action(""), false, r(R::Turn), "The page before, the same way back."),
        ("remote.next_level", Action(""), false, r(R::Step), "Straight on to the next of the four that has pages."),
        ("remote.previous_level", Action(""), false, r(R::Step), "Straight back to the one before."),
        ("remote.find", Action("tag"), false, r(R::Find), "Goes to the next page that has this tag, wherever it is. Asked again it goes on to the one after that."),
        ("device.find_page", Action("tag"), false, r(R::FindOf(false)), "Goes to the next page of the device that has this tag."),
        ("track.find_page", Action("tag"), false, r(R::FindOf(true)), "Goes to the next page of the cursor track that has this tag. The knobs of remote are on it then."),
        ("steps.ready", Switch, false, Spot::Steps(P::Ready), "Whether the selected track has notes. Then the places below are about the clip that its note editor is on: the selected clip, or the slot that is open there."),
        ("steps.clip", Text, false, Spot::Steps(P::Clip), "The name of that clip. None if there is no clip yet: the first step that is set makes one at the bar of the playhead."),
        ("steps.count", COUNT, false, Spot::Steps(P::Count), "How many steps the clip has."),
        ("steps.size", Number(0.03125, 4., false), true, Spot::Steps(P::Size), "How long a step is, in quarter notes. 0.25 at first, which is a sixteenth."),
        ("steps.first", PLACE, true, Spot::Steps(P::First), "The step that the first column of the window is on, counted from where the clip begins."),
        ("steps.key", KEYS, true, Spot::Steps(P::Key), "The key of the first row, the lowest one. 36 at first."),
        ("steps.scale", Switch, true, Spot::Steps(P::Scale), "Whether the rows are only keys of the scale of the project. Off at first, and without a key of the project they are all keys."),
        ("steps.width", MANY, true, Spot::Steps(P::Width), "Columns of the window. 8 at first."),
        ("steps.height", MANY, true, Spot::Steps(P::Height), "Rows of the window. 8 at first."),
        ("steps.move", Action("steps, rows"), false, Spot::Steps(P::Move), "Moves the window."),
        ("steps.playing", COUNT, false, Spot::Steps(P::Playing), "The column that the playhead is in, or 0. Only clips of the arrangement tell."),
        ("steps.clear", Action(""), false, Spot::Steps(P::Clear), "Takes away every note that begins in the window, in one step to undo."),
        ("steps.row.#.key", KEYS, false, Spot::Steps(P::RowKey), "The key of a row."),
        ("steps.cell.#.#.state", Text, false, Spot::Steps(P::State), "What there is at a step: start where a note begins, held where one sounds on, or empty. None outside of the clip. The first number is the column, the second the row from below."),
        ("steps.cell.#.#.on", Switch, true, Spot::Steps(P::On), "Whether a note begins there. On puts one as long as a step, and off takes it away."),
        ("steps.cell.#.#.velocity", HALF, true, Spot::Steps(P::Velocity), "How hard the note is. A step without one gets one, and 0 takes it away."),
        ("steps.cell.#.#.length", Number(0., 1e6, false), true, Spot::Steps(P::Length), "How many steps the note lasts, such as 0.5 or 3. It ends with the clip at the latest."),
        ("steps.cell.#.#.press", Gate, true, Spot::Steps(P::Press), "What a pad does: down puts a note as hard as the pad was hit, or takes away the one that is there."),
        ("markers.count", COUNT, false, Spot::Song(G::Markers), "How many markers the song has."),
        ("markers.number", PLACE, false, Spot::Song(G::Marker), "The last one before the playhead, or the one that it is on."),
        ("markers.add", Action("name"), false, Spot::Song(G::MarkerAdd), "Puts a marker at the playhead. Without a name it gets a number."),
        ("markers.#.name", Text, true, Spot::Song(G::MarkerName), "What a marker is called."),
        ("markers.#.position", BEATS, false, Spot::Song(G::MarkerAt), "Where it is, in beats from the start of the song."),
        ("markers.#.jump", Action(""), false, Spot::Song(G::MarkerJump), "Brings the playhead there."),
        ("automation.setting", Text, true, Spot::Song(G::Lane), "The setting whose automation curve the places below are about, by its address as param has it, such as track/1/mixer/volume. None at first."),
        ("automation.name", Text, false, Spot::Song(G::LaneName), "What that setting is called."),
        ("automation.count", COUNT, false, Spot::Song(G::Points), "How many points the automation curve has."),
        ("automation.add", Action("position, value"), false, Spot::Song(G::PointAdd), "Adds a point at a beat of the song, with a value from 0 to 1. One that is there already gets the value."),
        ("automation.point.#.position", BEATS, true, Spot::Song(G::PointAt), "Where a point is, in beats. It stays between those beside it."),
        ("automation.point.#.value", HALF, true, Spot::Song(G::PointValue), "Its value from 0 to 1."),
        ("automation.point.#.text", Text, false, Spot::Song(G::PointText), "The value in the unit of the setting."),
        ("automation.point.#.remove", Action(""), false, Spot::Song(G::PointRemove), "Deletes the point."),
        ("clips.count", COUNT, false, Spot::Song(G::Clips), "How many clips the cursor track has in the arrangement. They are counted in the order of time."),
        ("clips.#.name", Text, false, Spot::Song(G::ClipName), "The name of one."),
        ("clips.#.start", BEATS, false, Spot::Song(G::ClipStart), "Where it begins, in beats from the start of the song."),
        ("clips.#.length", BEATS, false, Spot::Song(G::ClipLength), "How many beats it lasts."),
        ("clips.#.selected", Switch, false, Spot::Song(G::ClipChosen), "Whether it is selected."),
        ("clips.#.select", Action(""), false, Spot::Song(G::ClipSelect), "Selects it, and its track."),
        ("clips.#.move", Action("beats"), false, Spot::Song(G::ClipMove), "Moves it by so many beats, as if it was dragged."),
        ("clips.#.split", Action("position"), false, Spot::Song(G::ClipSplit), "Cuts it in two at a beat of the song."),
        ("clips.#.duplicate", Action(""), false, Spot::Song(G::ClipDuplicate), "Copies it right behind itself."),
        ("clips.#.delete", Action(""), false, Spot::Song(G::ClipDelete), "Deletes it."),
        ("modulators.count", COUNT, false, Spot::Mover(M::Count), "How many modulators the device in focus has. With the focus on all modulators, those of the track itself."),
        ("modulators.add", Action("kind"), false, Spot::Mover(M::Add), "Adds one, by the name of its kind, such as LFO or Random."),
        ("modulators.#.name", Text, false, Spot::Mover(M::Name), "What one is called."),
        ("modulators.#.kind", Text, false, Spot::Mover(M::Kind), "The name of its kind."),
        ("modulators.#.on", Switch, true, Spot::Mover(M::On), "Whether it moves anything."),
        ("modulators.#.remove", Action(""), false, Spot::Mover(M::Remove), "Takes it away, with all that it moves."),
        ("modulators.#.assign", Action("setting, amount"), false, Spot::Mover(M::Assign), "Lets it move a setting of the cursor track, by group and name as track.param has it, such as mixer/volume. The amount goes from -1 to 1 and is 0.5 if it is left out."),
        ("modulators.#.goals", COUNT, false, Spot::Mover(M::Goals), "How many settings it moves."),
        ("modulators.#.goal.#.name", Text, false, Spot::Mover(M::GoalName), "What one of them is called."),
        ("modulators.#.goal.#.amount", Setting, true, Spot::Mover(M::Amount), "How far it is moved. 0.5 is not at all, 1 is all the way up and 0 all the way down."),
        ("modulators.#.goal.#.remove", Action(""), false, Spot::Mover(M::Release), "Lets go of it."),
        ("user.knob.#", Setting, true, Spot::User(U::Knob), "One of 64 knobs outside of any device, for a script to turn and show. The user gives it something to do: choose Learn for a setting or command, then turn the knob. From then on it moves that and stands where it is."),
        ("user.name.#", Text, true, Spot::User(U::Name), "What a knob is called. At first that is what it moves."),
        ("user.text.#", Text, true, Spot::User(U::Text), "What it says about its value. While it moves a setting, that is the value of the setting."),
        ("program.message", Text, true, Spot::User(U::Message), "A short message that lies over the windows for some seconds. It takes no keys and no clicks. The next one waits until this one was there for a second, and of several that wait only the newest is shown."),
    ]
};
