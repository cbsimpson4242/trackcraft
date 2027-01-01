// SPDX-License-Identifier: GPL-3.0-or-later
//! Rows of the registry for the cue, the crossfader, comments and what is
//! deactivated.
use super::{Run::Call, *};
use crate::studio::comment::{About, Go, Key as Pen};

fn some_track(a: &Studio) -> Option<&'static str> {
    a.now.session.tracks.is_empty().then_some(NO_TRACKS)
}
fn taking(a: &Studio) -> Option<&'static str> {
    a.capturing().then_some(TAKING)
}
fn strips(a: &Studio) -> Option<&'static str> {
    taking(a).or_else(|| a.aim_strips().is_err().then_some("Select a strip first"))
}
fn rests(a: &Studio) -> Option<&'static str> {
    some_track(a)
        .or_else(|| a.rest_refusal())
        .or_else(|| strips(a))
}
fn stopped(a: &Studio) -> Option<&'static str> {
    taking(a).or_else(|| {
        a.play
            .is_some()
            .then_some("Stop before choosing the outputs of the cue")
    })
}

#[rustfmt::skip]
pub(super) fn cue(r: &mut Rows) {
    use crate::audio::automation::Param;
    r.section("Cue and crossfader", Context::Global, 0);
    r.add("go.cue", &["Ctrl+Shift+F10"], "Go to crossfader and cue", "The crossfader, what is on the cue and where the cue is heard", Call(Studio::open_cue))
        .when(taking);
    r.add("cue.track", &["Ctrl+Shift+H"], "Track on cue", "Hear the selected tracks or bus on the cue. The mix and exports stay as they are", Call(Studio::cue_here))
        .when(strips);
    r.add("cue.clear", &["Ctrl+Alt+Shift+H"], "Clear cues", "Take every track and bus off the cue", Call(Studio::cues_clear))
        .when(|a| taking(a).or_else(|| (!a.cued()).then_some("Nothing is on the cue")));
    r.add("cue.louder", &[], "Cue louder", "Raise the level of the cue by a decibel", Call(|a| a.desk_turn(&Param::CueLevel, 1, false))).repeats().when(taking);
    r.add("cue.softer", &[], "Cue softer", "Lower the level of the cue by a decibel", Call(|a| a.desk_turn(&Param::CueLevel, -1, false))).repeats().when(taking);
    r.add("cue.mix-up", &[], "More cue in the headphones", "Blend more of the cue and less of the mix into a shared output", Call(|a| a.desk_turn(&Param::CueMix, 1, false))).repeats().when(taking);
    r.add("cue.mix-down", &[], "Less cue in the headphones", "Blend less of the cue and more of the mix into a shared output", Call(|a| a.desk_turn(&Param::CueMix, -1, false))).repeats().when(taking);
    r.add("cue.outputs", &[], "Next cue outputs", "Send the cue to the next pair of outputs of the device, or along with the mix", Call(|a| a.outputs_step(1))).when(stopped);
    r.add("cue.metronome", &[], "Metronome on cue", "Hear the metronome with the mix, on the cue only, or on both", Call(|a| a.beat_step(1)));
    r.add("cue.solo", &[], "Solo as cue on or off", "Solo buttons put a strip on the cue and leave the mix alone", Call(Studio::solo_cues));
    r.add("cue.late", &[], "Late effects while playing live", "Play effects that look ahead behind live tracks, or leave them out so that keys are heard at once", Call(Studio::late_step));
    r.add("fade.a", &["Ctrl+Shift+,"], "Crossfader towards A", "Move the crossfader a step to side A", Call(|a| a.desk_turn(&Param::Crossfade, -1, false))).repeats().when(taking);
    r.add("fade.b", &["Ctrl+Shift+."], "Crossfader towards B", "Move the crossfader a step to side B", Call(|a| a.desk_turn(&Param::Crossfade, 1, false))).repeats().when(taking);
    r.add("fade.centre", &["Ctrl+Shift+/"], "Crossfader to the centre", "Hear both sides of the crossfader", Call(|a| a.desk_reset(&Param::Crossfade))).when(taking);
    r.add("fade.all-a", &[], "Crossfader fully to A", "Hear side A only, with what is on neither side", Call(|a| a.desk_set(&Param::Crossfade, 0.))).when(taking);
    r.add("fade.all-b", &[], "Crossfader fully to B", "Hear side B only, with what is on neither side", Call(|a| a.desk_set(&Param::Crossfade, 1.))).when(taking);
    r.add("fade.curve", &[], "Next crossfader curve", "Constant power, linear or a sharp cut", Call(|a| a.law_step(1))).when(taking);
    r.add("track.side", &["Alt+X"], "Next crossfader side of track", "Put the selected tracks or bus on side A, side B or neither", Call(|a| a.side_here(1))).when(strips);
    r.add("track.side-back", &["Alt+Shift+X"], "Previous crossfader side of track", "The same choices the other way", Call(|a| a.side_here(-1))).when(strips);
}
#[rustfmt::skip]
pub(super) fn metronome(r: &mut Rows) {
    r.section("Metronome", Context::Global, 0);
    r.add("click.sound", &[], "Next metronome sound", "Choose what the beats sound like: beep, wood, stick, ping or thump", Call(|a| a.click_sound(1)));
    r.add("click.first", &[], "Next sound of the first beat", "Give the first beat of a bar another sound, or the same one on a higher pitch", Call(|a| a.click_first(1)));
    r.add("click.louder", &[], "Metronome louder", "Raise the metronome by a decibel", Call(|a| a.click_louder(1))).repeats();
    r.add("click.softer", &[], "Metronome softer", "Lower the metronome by a decibel", Call(|a| a.click_louder(-1))).repeats();
    r.add("click.accents", &[], "Accents of the metronome", "Type which beats of a bar stand out, for the meter at the cursor", Call(|a| a.click_ask()));
    r.add("click.usual", &[], "Usual accents of the metronome", "Only the first beat stands out again, for the meter at the cursor", Call(|a| a.click_usual()));
    r.add("file.export-click", &[], "Export click track", "Write the beats of the metronome to a file of its own, with the range and format of the export page", Call(Studio::click_export))
        .when(|a| a.click_export_refusal());
}
#[rustfmt::skip]
pub(super) fn rest(r: &mut Rows) {
    r.section("Deactivate", Context::Global, 0);
    r.add("rest.track", &["Alt+Shift+D"], "Deactivate track", "Take the selected tracks or bus out of the project's work, or bring them back as they were", Call(Studio::strips_turn_here))
        .when(rests);
    r.add("rest.device", &["Alt+Shift+J"], "Deactivate device", "Take the device with the focus out of the project's work, or bring it back as it was", Call(Studio::part_turn_here))
        .when(|a| a.part_refusal());
    r.add("rest.clip", &[], "Deactivate clip", "Leave the selected clips or the slot out, or bring them back", Call(Studio::clips_turn_here))
        .when(|a| a.clips_turn_refusal());
}
#[rustfmt::skip]
pub(super) fn comments(r: &mut Rows) {
    r.section("Comments", Context::Global, 0);
    r.add("comment.edit", &["Ctrl+Alt+Q"], "Edit comment", "Write about the track, clip, slot, scene or property with the focus", Call(Studio::comment_edit))
        .when(|a| a.comment_refusal(&a.comment_here()));
    r.add("comment.track", &[], "Comment on track", "Write about the selected tracks", Call(|a| a.comment_open(About::Tracks(a.chosen().0))))
        .when(|a| some_track(a).or_else(|| a.comment_refusal(&About::Tracks(a.chosen().0))));
    r.add("comment.clip", &[], "Comment on clip", "Write about the selected clips", Call(|a| a.comment_open(About::Clips(a.picked()))))
        .when(|a| a.comment_refusal(&About::Clips(a.picked())));
    r.add("comment.scene", &[], "Comment on scene", "Write about the chosen scene of the launcher", Call(|a| a.comment_open(About::Scene(a.live.slot))))
        .when(|a| a.comment_refusal(&About::Scene(a.live.slot)));
    r.add("comment.marker", &[], "Comment on marker", "Write about the marker at the playhead", Call(|a| {
        let marker = a.marker_here().context("Move the playhead to a marker first")?;
        a.comment_open(marker)
    })).when(|a| match a.marker_here() {
        None => Some("Move the playhead to a marker first"),
        Some(m) => a.comment_refusal(&m),
    });
    r.add("comment.project", &["Ctrl+Alt+Shift+Q"], "Comment on project", "Write about the whole project", Call(|a| a.comment_open(About::Project)))
        .when(|a| a.comment_refusal(&About::Project));
}
/// Keys of the field that comments are written in.
#[rustfmt::skip]
pub(super) fn writing(r: &mut Rows) {
    use Run::Write as W;
    r.section("Comment field", Context::Comment, 0);
    r.add("write.keep", &["Ctrl+Enter", "Ctrl+Keypad Enter"], "Keep comment", "Keep what was written and close the field", W(Pen::Keep));
    r.add("write.cancel", &["Esc"], "Cancel comment", "Close the field and change nothing", W(Pen::Cancel));
    r.add("write.break", &["Enter", "Keypad Enter"], "New line", "Begin a new line", W(Pen::Break)).loose(SHIFT).repeats();
    for (id, pick, keys, held, name, picks, about, go) in [
        ("write.left", "write.pick-left", "Left", "Shift+Left", "Letter back", "Select letter back", "One letter towards the start", Go::Letter(-1)),
        ("write.right", "write.pick-right", "Right", "Shift+Right", "Letter on", "Select letter on", "One letter towards the end", Go::Letter(1)),
        ("write.up", "write.pick-up", "Up", "Shift+Up", "Line up", "Select line up", "To the line above", Go::Line(-1)),
        ("write.down", "write.pick-down", "Down", "Shift+Down", "Line down", "Select line down", "To the line below", Go::Line(1)),
        ("write.word-left", "write.pick-word-left", "Ctrl+Left", "Ctrl+Shift+Left", "Word back", "Select word back", "To the start of the word", Go::Word(-1)),
        ("write.word-right", "write.pick-word-right", "Ctrl+Right", "Ctrl+Shift+Right", "Word on", "Select word on", "To the next word", Go::Word(1)),
        ("write.home", "write.pick-home", "Home", "Shift+Home", "Start of line", "Select to start of line", "To the start of the line", Go::Edge(-1)),
        ("write.end", "write.pick-end", "End", "Shift+End", "End of line", "Select to end of line", "To the end of the line", Go::Edge(1)),
        ("write.top", "write.pick-top", "Ctrl+Home", "Ctrl+Shift+Home", "Start of comment", "Select to start of comment", "To the first letter", Go::Whole(-1)),
        ("write.bottom", "write.pick-bottom", "Ctrl+End", "Ctrl+Shift+End", "End of comment", "Select to end of comment", "Behind the last letter", Go::Whole(1)),
        ("write.page-up", "write.pick-page-up", "Page Up", "Shift+Page Up", "Lines up", "Select lines up", "Up by several lines", Go::Leaf(-1)),
        ("write.page-down", "write.pick-page-down", "Page Down", "Shift+Page Down", "Lines down", "Select lines down", "Down by several lines", Go::Leaf(1)),
    ] {
        r.add(id, &[keys], name, about, W(Pen::Move(go, false))).repeats();
        r.add(pick, &[held], picks, about, W(Pen::Move(go, true))).repeats();
    }
    r.add("write.erase", &["Backspace"], "Delete letter before", "Delete the selection, or the letter before the cursor", W(Pen::Erase(Go::Letter(-1)))).loose(SHIFT).repeats();
    r.add("write.delete", &["Delete"], "Delete letter after", "Delete the selection, or the letter after the cursor", W(Pen::Erase(Go::Letter(1)))).repeats();
    r.add("write.erase-word", &["Ctrl+Backspace"], "Delete word before", "Delete back to the start of the word", W(Pen::Erase(Go::Word(-1)))).repeats();
    r.add("write.delete-word", &["Ctrl+Delete"], "Delete word after", "Delete up to the next word", W(Pen::Erase(Go::Word(1)))).repeats();
    r.add("write.all", &["Ctrl+A"], "Select whole comment", "Select everything that was written", W(Pen::All));
    r.add("write.copy", &["Ctrl+C", "Ctrl+Insert"], "Copy words", "Copy the selection for this and other programs", W(Pen::Copy));
    r.add("write.cut", &["Ctrl+X", "Shift+Delete"], "Cut words", "Copy the selection and delete it", W(Pen::Cut));
    r.add("write.paste", &["Ctrl+V", "Shift+Insert"], "Paste words", "Put copied words in place of the selection", W(Pen::Paste)).repeats();
    r.add("write.undo", &["Ctrl+Z"], "Undo writing", "Take back the last change in this field", W(Pen::Undo)).repeats();
    r.add("write.redo", &["Ctrl+Shift+Z", "Ctrl+Y"], "Redo writing", "Bring back what was taken back", W(Pen::Redo)).repeats();
}
