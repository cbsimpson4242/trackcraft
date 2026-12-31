// SPDX-License-Identifier: GPL-3.0-or-later
//! Commands for clips as things of their own, in the arrangement, the launcher
//! and the piano roll. What they do is in `studio/clips.rs`.
use super::super::clips::{patterns::Aim, Key};
use super::*;

fn busy(a: &Studio) -> Option<&'static str> {
    a.capturing().then_some(TAKING)
}
macro_rules! clip {
    ($r:ident, $id:literal, $keys:tt, $name:literal, $about:literal, $key:expr) => {
        $r.add($id, &$keys, $name, $about, Run::Call(|a| a.clip_do($key)))
            .when(|a| a.clip_refusal($key))
    };
}

#[rustfmt::skip]
pub(super) fn clips(r: &mut Rows) {
    r.section("Arrangement: contents of clips", Context::Arrange, 0);
    clip!(r, "clips.draw", ["E"], "New empty clip", "Make a clip without notes in the marked time, or in the bar of the playhead", Key::Draw);
    clip!(r, "clips.link", ["Ctrl+Alt+D"], "Duplicate as linked", "Copy the selected clips behind themselves. An edit of the notes in one shows in all linked clips", Key::Link);
    clip!(r, "clips.unlink", ["K"], "Make clip unique", "Give the selected clips notes of their own, apart from those they are linked to", Key::Unlink);
    clip!(r, "clips.join", ["J"], "Join clips", "Make one clip of the selected ones, or of this one and the next", Key::Join);
    clip!(r, "clips.loop", ["O"], "Loop inside clip", "Repeat what the clip shows until it ends, or play it once again", Key::Loop);
    clip!(r, "clips.repeat-longer", ["Alt+Shift+Right"], "Repeat clip longer", "Draw the clip out by a grid step and repeat what it shows", Key::LoopOut(1)).repeats();
    clip!(r, "clips.repeat-shorter", ["Alt+Shift+Left"], "Repeat clip shorter", "Take a grid step off the end of a clip that repeats", Key::LoopOut(-1)).repeats();
    clip!(r, "clips.fill", ["I"], "Repeat clips to fill", "Copy the selected clips up to the end of the marked time, the playhead behind them or the next clip", Key::Fill);
    clip!(r, "clips.end-later", ["."], "Clip end later", "Move the right edge of the selected clips to the next grid line", Key::Edge(false, 1)).repeats();
    clip!(r, "clips.end-earlier", [","], "Clip end earlier", "Move the right edge of the selected clips to the grid line before", Key::Edge(false, -1)).repeats();
    clip!(r, "clips.start-later", ["Shift+."], "Clip start later", "Move the left edge to the next grid line. The content stays where it is", Key::Edge(true, 1)).repeats();
    clip!(r, "clips.start-earlier", ["Shift+,"], "Clip start earlier", "Move the left edge to the grid line before. The content stays where it is", Key::Edge(true, -1)).repeats();
    clip!(r, "clips.stretch-end-later", [], "Stretch clips longer at the end", "Move the right edge a grid step later and stretch notes or sound up to it", Key::Stretch(false, 1)).repeats();
    clip!(r, "clips.stretch-end-earlier", [], "Squeeze clips at the end", "Move the right edge a grid step earlier and squeeze notes or sound up to it", Key::Stretch(false, -1)).repeats();
    clip!(r, "clips.stretch-start-earlier", [], "Stretch clips longer at the start", "Move the left edge a grid step earlier and stretch notes or sound from it", Key::Stretch(true, -1)).repeats();
    clip!(r, "clips.stretch-start-later", [], "Squeeze clips at the start", "Move the left edge a grid step later and squeeze notes or sound from it", Key::Stretch(true, 1)).repeats();
    clip!(r, "clips.slide-later", ["Ctrl+Alt+Right"], "Slide content later", "Move the notes or the sound inside the clip a grid step later. The clip stays", Key::Slide(1)).repeats();
    clip!(r, "clips.slide-earlier", ["Ctrl+Alt+Left"], "Slide content earlier", "Move the notes or the sound inside the clip a grid step earlier. The clip stays", Key::Slide(-1)).repeats();
    clip!(r, "clips.reverse", ["Shift+R"], "Reverse clips", "Play the notes of the selected clips backwards, or the sound of an audio clip", Key::Reverse);
    clip!(r, "clips.faster", ["X"], "Double speed of clips", "Play the notes twice as fast in half the time", Key::Speed(true));
    clip!(r, "clips.slower", ["Shift+X"], "Half speed of clips", "Play the notes half as fast in twice the time", Key::Speed(false));
    clip!(r, "clips.quantize", ["Shift+Q"], "Quantize clips", "Move the notes of the selected clips to the grid of the piano roll", Key::Quantize);
    clip!(r, "clips.transpose-up", ["Alt+Up"], "Transpose clips up", "Move the notes of the selected clips up a semitone", Key::Transpose(1)).repeats();
    clip!(r, "clips.transpose-down", ["Alt+Down"], "Transpose clips down", "Move the notes of the selected clips down a semitone", Key::Transpose(-1)).repeats();
    clip!(r, "clips.octave-up", ["Alt+Shift+Up"], "Transpose clips up an octave", "Move the notes of the selected clips up twelve semitones", Key::Transpose(12)).repeats();
    clip!(r, "clips.octave-down", ["Alt+Shift+Down"], "Transpose clips down an octave", "Move the notes of the selected clips down twelve semitones", Key::Transpose(-12)).repeats();
    clip!(r, "clips.fit", ["W"], "Fit clips to content", "End the clips on the beat behind their last note, or a loop after one round", Key::Fit);
    clip!(r, "clips.crop", ["Shift+W"], "Crop clips", "Cut the clips to the marked time, if any, and forget the notes that they do not show", Key::Crop);
    clip!(r, "clips.ring", ["Shift+O"], "Let notes ring on", "Notes held at the end of the clip go on to their own end, or stop with the clip", Key::Ring);
    clip!(r, "clips.to-slots", ["Y"], "Clips to launcher", "Copy the selected clips into the first free slots of their tracks", Key::ToSlots);
    clip!(r, "clips.to-scene", ["Shift+Y"], "Marked time to new scene", "Make a scene of what every track plays in the marked time", Key::ToScene);
    r.add("clips.pattern", &[], "Choose pattern of clips", "List every pattern of the project, and put another one into the selected clips", Run::Call(|a| a.pattern_choose(Aim::Clips)))
        .when(|a| a.pattern_refusal(Aim::Clips));
    r.add("clips.same", &[], "Link equal clips", "Link those of the selected clips that are equal note for note, or one clip with all equal ones of its track", Run::Call(|a| a.equal_link(Aim::Clips)))
        .when(|a| a.equal_refusal(Aim::Clips));
    r.add("clips.export", &[], "Export clips as MIDI", "Write one MIDI file for each selected clip of notes, into a new folder", Run::Call(Studio::export_note_clips))
        .when(|a| a.export_refusal(true));
    r.add("clips.export-track", &[], "Export track as MIDI", "Write one MIDI file with all clips of the selected track where the song has them", Run::Call(Studio::export_track_midi))
        .when(|a| a.export_refusal(false));
}

#[rustfmt::skip]
pub(super) fn slots(r: &mut Rows) {
    r.section("Clip launcher: contents of clips", Context::Launcher, 0);
    r.add("launcher.edit", &["E"], "Edit notes of slot", "Open the notes of this slot in the piano roll", Run::Call(Studio::slot_open))
        .when(|a| a.slot_refusal(false).filter(|_| a.sweep_here().is_none()));
    r.add("launcher.link", &["Shift+K"], "Duplicate slot as linked", "Copy the clip to the next free slot. An edit of the notes in one shows in both", Run::Call(Studio::slot_link))
        .when(|a| a.slot_refusal(false).or(busy(a)));
    r.add("launcher.unlink", &["K"], "Make slot unique", "Give the clip in this slot notes of its own", Run::Call(Studio::slot_unlink))
        .when(|a| a.slot_refusal(true).or(busy(a)));
    r.add("launcher.pattern", &[], "Choose pattern of slot", "List every pattern of the project, and put another one into this slot", Run::Call(|a| a.pattern_choose(Aim::Slot)))
        .when(|a| a.pattern_refusal(Aim::Slot));
    r.add("launcher.same", &[], "Link slot with equal clips", "Link the clip in this slot with all clips of its track that are equal to it note for note", Run::Call(|a| a.equal_link(Aim::Slot)))
        .when(|a| a.equal_refusal(Aim::Slot));

    // From wherever the clip is being worked on.
    r.section("Clip launcher: play again", Context::Global, 0);
    r.add("launcher.again", &[], "Start playing clip again", "Start the clip that plays from a slot of this track once more, at its next launch point", Run::Call(|a| a.again(false, false)))
        .when(|a| a.again_refusal(false));
    r.add("launcher.again-now", &[], "Start playing clip again at once", "The same without waiting for the launch point", Run::Call(|a| a.again(false, true)))
        .when(|a| a.again_refusal(false));
    r.add("launcher.again-cursor", &[], "Start playing clip at the cursor", "Start the clip that plays again where the cursor of its open editor is, at its next launch point", Run::Call(|a| a.again(true, false)))
        .when(|a| a.again_refusal(true));
    r.add("launcher.again-cursor-now", &[], "Start playing clip at the cursor at once", "The same without waiting for the launch point", Run::Call(|a| a.again(true, true)))
        .when(|a| a.again_refusal(true));

    // Without keys, so that they work wherever the roll is on show.
    r.section("Notes: patterns", Context::Global, 0);
    r.add("notes.pattern", &[], "Choose pattern of open clip", "List every pattern of the project, and put another one into the clip in the piano roll", Run::Call(|a| a.pattern_choose(Aim::Roll)))
        .when(|a| a.pattern_refusal(Aim::Roll));
    r.add("notes.same", &[], "Link open clip with equal clips", "Link the clip in the piano roll with all clips of its track that are equal to it note for note", Run::Call(|a| a.equal_link(Aim::Roll)))
        .when(|a| a.equal_refusal(Aim::Roll));

    r.section("Notes: clips", Context::Notes, 0);
    r.add("notes.next-clip", &["Ctrl+Alt+Page Down"], "Next clip in piano roll", "Open the clip that comes next on this track, or the next slot", Run::Call(|a| a.roll_clip_step(1)))
        .when(|a| a.roll_clip_refusal(1));
    r.add("notes.previous-clip", &["Ctrl+Alt+Page Up"], "Previous clip in piano roll", "Open the clip before this one on this track, or the slot before", Run::Call(|a| a.roll_clip_step(-1)))
        .when(|a| a.roll_clip_refusal(-1));
    r.add("notes.all-clips", &["Ctrl+Alt+/"], "All clips in piano roll", "Show the notes of all clips along the timeline, or those of one clip again", Run::Call(Studio::roll_all_clips));
}
