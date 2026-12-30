// SPDX-License-Identifier: GPL-3.0-or-later
//! Keys of automation clips. They work in a lane that is about clips, and go
//! before those of the lanes there. What each does is in
//! `studio/autoclips.rs`.
use super::*;
use crate::studio::strands::{blocks::Deed, Key};

#[rustfmt::skip]
pub(super) fn register(r: &mut Rows) {
    use Run::Call;
    let mut ctx = Context::Strands;
    macro_rules! key {
        ($id:literal, $keys:expr, $name:literal, $about:literal, $deed:expr) => {
            r.add($id, &$keys, $name, $about, Call(|a| a.strand_key(Key::Block($deed)))).when(|a| a.strand_refusal(Key::Block($deed)))
        };
    }
    r.section("Automation lanes: clips", ctx, 0);
    key!("blocks.mode", ["P"], "Automation clips or points", "Let the pointer and the keys take hold of automation clips in this lane, or of points", Deed::Mode);
    key!("blocks.make", ["G"], "Make an automation clip", "Turn marked time, selected points or the bar at the playhead into a clip. It sounds the same", Deed::Make);
    key!("blocks.dissolve", ["Shift+G"], "Dissolve automation clips", "Turn the selected automation clips, or all of this lane, into points. It sounds the same", Deed::Dissolve);

    ctx = Context::Blocks;
    r.section("Automation clips: select and move", ctx, 0);
    key!("blocks.previous", ["Left"], "Previous automation clip", "Select the automation clip before", Deed::Step(-1)).repeats();
    key!("blocks.next", ["Right"], "Next automation clip", "Select the next automation clip", Deed::Step(1)).repeats();
    key!("blocks.extend-previous", ["Shift+Left"], "Add the automation clip before", "Take the one before into the selection", Deed::Extend(-1)).repeats();
    key!("blocks.extend-next", ["Shift+Right"], "Add the next automation clip", "Take the next one into the selection", Deed::Extend(1)).repeats();
    key!("blocks.all", ["Ctrl+A"], "Select all automation clips of a lane", "Select every automation clip in this lane", Deed::All);
    key!("blocks.earlier", ["Ctrl+Left"], "Move automation clips earlier", "Move them to the grid line before", Deed::Shift(-1)).repeats();
    key!("blocks.later", ["Ctrl+Right"], "Move automation clips later", "Move them to the next grid line", Deed::Shift(1)).repeats();
    key!("blocks.earlier-fine", ["Ctrl+Shift+Left"], "Move automation clips 1 ms earlier", "Move them by a millisecond", Deed::ShiftFine(-1)).repeats();
    key!("blocks.later-fine", ["Ctrl+Shift+Right"], "Move automation clips 1 ms later", "Move them by a millisecond", Deed::ShiftFine(1)).repeats();
    key!("blocks.lane-up", ["Ctrl+Up"], "Move automation clips to the lane above", "Put them into the lane above, at the same time", Deed::Across(-1));
    key!("blocks.lane-down", ["Ctrl+Down"], "Move automation clips to the lane below", "Put them into the lane below, at the same time", Deed::Across(1));
    key!("blocks.kind", ["K"], "Next kind of automation clip", "Move them to the lane of the value itself, the offset or the scale", Deed::Kind(1));
    key!("blocks.kind-back", ["Shift+K"], "Previous kind of automation clip", "The kind before", Deed::Kind(-1));
    key!("blocks.leave", ["Esc"], "Leave the automation clips", "Clear the selection, or give the keys back to the arrangement", Deed::Escape);
    r.add("blocks.help", &["H"], "List automation clip keys", "List the keys of automation clips, and change them", Call(|a| a.show_keys("Automation clips: select and move")));

    r.section("Automation clips: change", ctx, 0);
    key!("blocks.insert", ["N", "Insert"], "New automation clip", "Make one of the marked time or of the bar at the playhead", Deed::Make);
    key!("blocks.points", ["Enter", "Keypad Enter"], "Change the points of an automation clip", "Turn the lane to points and mark the time of this automation clip", Deed::Points);
    key!("blocks.end-earlier", ["Alt+Left"], "Trim the end earlier", "Move the right edge to the grid line before", Deed::End(-1)).repeats();
    key!("blocks.end-later", ["Alt+Right"], "Trim the end later", "Move the right edge to the next grid line", Deed::End(1)).repeats();
    key!("blocks.start-earlier", ["Alt+Shift+Left"], "Trim the start earlier", "Move the left edge to the grid line before", Deed::Start(-1)).repeats();
    key!("blocks.start-later", ["Alt+Shift+Right"], "Trim the start later", "Move the left edge to the next grid line", Deed::Start(1)).repeats();
    key!("blocks.slide-earlier", [","], "Slide the content earlier", "Move what is between the edges by a sixteenth", Deed::Slide(-1)).repeats();
    key!("blocks.slide-later", ["."], "Slide the content later", "Move what is between the edges by a sixteenth", Deed::Slide(1)).repeats();
    key!("blocks.loop", ["R"], "Loop an automation clip", "Repeat what is between the edges once the clip is longer, or stop that", Deed::Repeat);
    key!("blocks.round-more", ["]"], "One round more", "Repeat the content once more", Deed::Round(1)).repeats();
    key!("blocks.round-less", ["["], "One round less", "Take the last round away", Deed::Round(-1)).repeats();
    key!("blocks.slower", ["Shift+]"], "Stretch an automation clip", "Make the content slower, so that it ends on the next grid line", Deed::Stretch(1)).repeats();
    key!("blocks.faster", ["Shift+["], "Squeeze an automation clip", "Make the content faster, so that it ends on the grid line before", Deed::Stretch(-1)).repeats();
    key!("blocks.reverse", ["X"], "Reverse an automation clip", "Turn the content around in time, or marked time while no clip is selected", Deed::Reverse);
    key!("blocks.split", ["S"], "Split an automation clip", "Cut the selected ones at the playhead, or all at both ends of marked time", Deed::Split);
    key!("blocks.join", ["J"], "Join automation clips", "Make one of the selected ones, with what is heard between them", Deed::Join);
    key!("blocks.mute", ["M"], "Mute an automation clip", "Leave the selected ones out, or hear them again", Deed::Mute);
    key!("blocks.delete", ["Delete", "Backspace"], "Delete automation clips", "Delete the selected ones, or what is in marked time. The curve below is heard", Deed::Delete);

    r.section("Automation clips: copies and names", ctx, 0);
    key!("blocks.copy", ["Ctrl+C"], "Copy automation clips", "Copy the selected ones", Deed::Copy);
    key!("blocks.cut", ["Ctrl+X"], "Cut automation clips", "Copy the selected ones and delete them", Deed::Cut);
    key!("blocks.paste", ["Ctrl+V"], "Paste automation clips", "Put copied ones at the playhead, also into another lane", Deed::Paste { linked: false });
    key!("blocks.paste-linked", ["Shift+V"], "Paste linked automation clips", "Put copied ones at the playhead, linked with the original", Deed::Paste { linked: true });
    key!("blocks.duplicate", ["Ctrl+D"], "Duplicate automation clips", "Put a copy behind the selected ones", Deed::Duplicate { linked: false });
    key!("blocks.link", ["L"], "Duplicate as linked automation clips", "Put a linked copy behind. What is changed in one changes in all", Deed::Duplicate { linked: true });
    key!("blocks.unique", ["U"], "Make an automation clip unique", "Give linked ones content of their own", Deed::Unique);
    key!("blocks.name", ["E"], "Name automation clips", "Type a name for the selected ones", Deed::Name);
    key!("blocks.color", ["C"], "Next colour of automation clips", "Colour the selected ones", Deed::Color(1));
    key!("blocks.color-back", ["Shift+C"], "Previous colour of automation clips", "The colour before", Deed::Color(-1));
    key!("blocks.save", ["A"], "Save an automation clip", "Save the selected one in the library, by name", Deed::Save);
    key!("blocks.load", ["B"], "Automation clip from the library", "Find one in the library and put it at the playhead", Deed::Load);
}
