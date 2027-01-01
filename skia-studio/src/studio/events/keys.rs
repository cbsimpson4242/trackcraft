// SPDX-License-Identifier: GPL-3.0-or-later
//! Commands for the events inside a clip of sound. They work in the editor on
//! the Notes tab, and in the arrangement while events there have the keys. What
//! each does is in `studio/events.rs`, and so are the reasons why it cannot.
use super::super::events::{Act, Dial, Key};
use super::*;

/// Ways to the events of a clip.
#[rustfmt::skip]
pub(super) fn ways(r: &mut Rows) {
    r.section("Audio clip: events", Context::Audio, 0);
    r.add("audio.events", &["I"], "Edit events in clip", "Show the clip as events that can be split, moved and shaped inside it", Run::Event(Key::Page));
    r.section("Arrangement: events in clips", Context::Arrange, 0);
    r.add("clips.events", &["Alt+I"], "Give keys to events", "Choose events inside the selected clip with the keys. Notes are bounced for it. Esc gives the keys back", Run::Call(|a| a.events_enter()))
        .when(|a| a.events_enter_refusal());
    r.add("clips.write-out", &[], "Write out operators in marked time", "Make plain events of what the operators play in the marked stretch, on the chosen tracks", Run::Event(Key::WriteOut(true)))
        .when(|a| a.events_stretch_refusal());
}

#[rustfmt::skip]
pub(super) fn events(r: &mut Rows) {
    use Run::Event as E;
    let here = Context::Events;
    r.section("Events: find and choose", here, 0);
    r.add("events.next", &["Tab"], "Next event or point", "Choose the next event, or the next point of its curve", E(Key::Pick(1)));
    r.add("events.previous", &["Shift+Tab"], "Previous event or point", "Choose the event before, or the point before", E(Key::Pick(-1)));
    r.add("events.extend-next", &["Shift+Right"], "Choose next event too", "Keep the chosen events and add the next one", E(Key::Extend(1)));
    r.add("events.extend-previous", &["Shift+Left"], "Choose previous event too", "Keep the chosen events and add the one before", E(Key::Extend(-1)));
    r.add("events.all", &["Ctrl+A"], "Choose all events", "Choose every event of this clip", E(Key::All));
    r.add("events.clear", &["Esc"], "Cancel or choose no event", "Cancel an edit, close the key list, or choose nothing. Then the keys go back to the clips", E(Key::Escape)).loose(SHIFT);
    r.add("events.left", &["Left"], "Event cursor left", "Move the cursor to the grid line before", E(Key::Cursor(-1)));
    r.add("events.right", &["Right"], "Event cursor right", "Move the cursor to the next grid line", E(Key::Cursor(1)));
    r.add("events.start", &["Ctrl+Home"], "Event cursor to start of clip", "Move the cursor to where the clip begins", E(Key::Edge(false)));
    r.add("events.end", &["Ctrl+End"], "Event cursor to end of clip", "Move the cursor to where the clip ends", E(Key::Edge(true)));
    r.add("events.next-onset", &["N"], "Next onset in events", "Move the cursor to the next attack in the chosen events", E(Key::Onset(1)));
    r.add("events.previous-onset", &["Shift+N"], "Previous onset in events", "Move the cursor to the attack before", E(Key::Onset(-1)));

    r.section("Events: move and trim", here, 0);
    r.add("events.later", &["Ctrl+Right"], "Move events later", "Move the chosen events to the next grid line inside the clip", E(Key::Move(1, false)));
    r.add("events.earlier", &["Ctrl+Left"], "Move events earlier", "Move the chosen events to the grid line before", E(Key::Move(-1, false)));
    r.add("events.later-fine", &["Ctrl+Shift+Right"], "Move events slightly later", "Move the chosen events 1 ms later", E(Key::Move(1, true)));
    r.add("events.earlier-fine", &["Ctrl+Shift+Left"], "Move events slightly earlier", "Move the chosen events 1 ms earlier", E(Key::Move(-1, true)));
    r.add("events.end-later", &["Alt+Right"], "Event end later", "Show more at the end of the event, to the next grid line", E(Key::Trim(false, 1)));
    r.add("events.end-earlier", &["Alt+Left"], "Event end earlier", "Trim the end of the event to the grid line before", E(Key::Trim(false, -1)));
    r.add("events.start-later", &["Alt+Shift+Right"], "Event start later", "Trim the start of the event to the next grid line", E(Key::Trim(true, 1)));
    r.add("events.start-earlier", &["Alt+Shift+Left"], "Event start earlier", "Show more at the start of the event, to the grid line before", E(Key::Trim(true, -1)));
    r.add("events.slide-later", &["Ctrl+Alt+Right"], "Slide audio in events later", "Move the sound inside the chosen events 10 ms later. The events stay", E(Key::Slide(1)));
    r.add("events.slide-earlier", &["Ctrl+Alt+Left"], "Slide audio in events earlier", "Move the sound inside the chosen events 10 ms earlier. The events stay", E(Key::Slide(-1)));
    r.add("events.quantize", &["Q"], "Quantize events", "Move the starts of the chosen events towards the grid by the strength", E(Key::Quantize)).loose(SHIFT);
    r.add("events.strength-down", &[";"], "Less quantize strength for events", "Quantize less strictly", E(Key::Dial(Dial::Strength, -1, false))).loose(SHIFT);
    r.add("events.strength-up", &["'"], "More quantize strength for events", "Quantize more strictly", E(Key::Dial(Dial::Strength, 1, false))).loose(SHIFT);
    r.add("events.swap", &["W"], "Swap two events", "Two chosen events trade places", E(Key::Swap)).loose(SHIFT);
    r.add("events.shuffle", &["R"], "Shuffle events", "Put the chosen events into another order", E(Key::Shuffle)).loose(SHIFT);
    r.add("events.order-earlier", &["B"], "Event earlier in order", "Trade places with the event before", E(Key::Order(false)));
    r.add("events.order-later", &["Shift+B"], "Event later in order", "Trade places with the event behind", E(Key::Order(true)));

    r.section("Events: cut and join", here, 0);
    r.add("events.split", &["S"], "Split event at cursor", "Cut the event under the cursor in two", E(Key::Split)).loose(SHIFT);
    r.add("events.slice", &["C"], "Slice events at onsets", "Cut the chosen events, or all, at every attack. They stay in the clip", E(Key::Slice(Slices::Onsets)));
    r.add("events.slice-grid", &["Alt+C"], "Slice events on the grid", "Cut the chosen events, or all, at every grid line", E(Key::Slice(Slices::Grid)));
    r.add("events.slice-markers", &["Shift+C", "Alt+Shift+C"], "Slice events at warp markers", "Cut the chosen events, or all, at their warp markers", E(Key::Slice(Slices::Markers)));
    r.add("events.join", &["G"], "Join events", "Make one event of the chosen ones. Pieces of one recording go back together, others are printed", E(Key::Join));
    r.add("events.print", &["Shift+G"], "Print events as one", "Write the chosen events into new audio, as one event", E(Key::Print));
    r.add("events.duplicate", &["D"], "Duplicate events", "Copy the chosen events right behind themselves", E(Key::Duplicate)).loose(SHIFT);
    r.add("events.delete", &["Delete", "Backspace"], "Delete events or point", "Remove the chosen events and leave a gap, or the chosen point or onset", E(Key::Delete(false)));
    r.add("events.delete-close", &["Shift+Delete", "Shift+Backspace"], "Delete events and close gap", "Remove the chosen events and move the rest up", E(Key::Delete(true)));
    r.add("events.copy", &["Ctrl+C"], "Copy events", "Copy the chosen events", E(Key::Copy));
    r.add("events.cut", &["Ctrl+X"], "Cut events", "Copy the chosen events and remove them", E(Key::Cut));
    r.add("events.paste", &["Ctrl+V"], "Paste events", "Put the copied events at the cursor, over what is there", E(Key::Paste));
    r.add("events.bounce", &["X"], "Bounce events to one file", "Print the whole clip into one new recording", E(Key::Bounce)).loose(SHIFT);
    r.add("events.kit", &["K"], "Drum kit from events", "Make a drum machine track with a pad for each event, and notes that replay the clip", E(Key::Kit)).loose(SHIFT);
    r.add("events.sampler", &["Y"], "Sampler from events", "Make a sampler track with a key for each event, and notes that replay the clip", E(Key::Sampler)).loose(SHIFT);

    r.section("Events: stretch and pitch", here, 0);
    r.add("events.stretch-longer", &["T"], "Stretch event end later", "Move the end to the next grid line. The event behind gives the time, the rest stays", E(Key::Stretch(false, 1)));
    r.add("events.stretch-shorter", &["Shift+T"], "Stretch event end earlier", "Move the end to the grid line before. The event behind takes the time, the rest stays", E(Key::Stretch(false, -1)));
    r.add("events.stretch-start-later", &["Alt+T"], "Stretch event start later", "Move the start to the next grid line. The event before takes the time, the rest stays", E(Key::Stretch(true, 1)));
    r.add("events.stretch-start-earlier", &["Alt+Shift+T"], "Stretch event start earlier", "Move the start to the grid line before. The event before gives the time, the rest stays", E(Key::Stretch(true, -1)));
    r.add("events.even", &["L"], "Make events one length", "Stretch the chosen events to the same length, in the time they take together", E(Key::Even)).loose(SHIFT);
    r.add("events.mode-next", &["M"], "Next stretch mode of events", "Stretch, raw, slice or grain, for the chosen events", E(Key::Mode(1)));
    r.add("events.mode-previous", &["Shift+M"], "Previous stretch mode of events", "Go back one stretch mode", E(Key::Mode(-1)));
    r.add("events.option", &["Shift+F"], "Formants or gap filling of events", "Hold formants in Stretch mode, choose what fills gaps in Slice mode", E(Key::Option(1)));
    r.add("events.pitch-up", &["Ctrl+Up"], "Raise event pitch", "Raise the chosen events by a semitone", E(Key::Dial(Dial::Pitch, 1, false)));
    r.add("events.pitch-down", &["Ctrl+Down"], "Lower event pitch", "Lower the chosen events by a semitone", E(Key::Dial(Dial::Pitch, -1, false)));
    r.add("events.pitch-up-fine", &["Ctrl+Shift+Up"], "Raise event pitch slightly", "Raise the chosen events by 10 cents", E(Key::Dial(Dial::Pitch, 1, true)));
    r.add("events.pitch-down-fine", &["Ctrl+Shift+Down"], "Lower event pitch slightly", "Lower the chosen events by 10 cents", E(Key::Dial(Dial::Pitch, -1, true)));
    r.add("events.formant-up", &["Ctrl+Page Up"], "Raise event formants", "Shift the formants up a semitone, in Stretch mode", E(Key::Dial(Dial::Formant, 1, false))).loose(SHIFT);
    r.add("events.formant-down", &["Ctrl+Page Down"], "Lower event formants", "Shift the formants down a semitone, in Stretch mode", E(Key::Dial(Dial::Formant, -1, false))).loose(SHIFT);
    r.add("events.reverse", &["V"], "Reverse events", "Play the chosen events backwards. The recording is kept", E(Key::Reverse)).loose(SHIFT);
    r.add("events.onsets-more", &["O"], "More onsets in events", "Listen for weaker attacks in the chosen events too", E(Key::Dial(Dial::Sense, 1, false)));
    r.add("events.onsets-fewer", &["Shift+O"], "Fewer onsets in events", "Listen for strong attacks only", E(Key::Dial(Dial::Sense, -1, false)));
    r.add("events.reset", &["0", "Keypad 0"], "Undo stretch or curve of events", "Play the events at their own speed and pitch, or remove the curve or the moved onsets on show", E(Key::Reset)).loose(SHIFT);

    r.section("Events: level, fades and curves", here, 0);
    r.add("events.gain-up", &["Alt+Up"], "Raise event gain", "Make the chosen events 1 dB louder", E(Key::Dial(Dial::Gain, 1, false)));
    r.add("events.gain-down", &["Alt+Down"], "Lower event gain", "Make the chosen events 1 dB quieter", E(Key::Dial(Dial::Gain, -1, false)));
    r.add("events.gain-up-fine", &["Alt+Shift+Up"], "Raise event gain slightly", "Make the chosen events 0.1 dB louder", E(Key::Dial(Dial::Gain, 1, true)));
    r.add("events.gain-down-fine", &["Alt+Shift+Down"], "Lower event gain slightly", "Make the chosen events 0.1 dB quieter", E(Key::Dial(Dial::Gain, -1, true)));
    r.add("events.pan-right", &["."], "Pan events right", "Move the chosen events to the right", E(Key::Dial(Dial::Pan, 1, false))).loose(SHIFT);
    r.add("events.pan-left", &[","], "Pan events left", "Move the chosen events to the left", E(Key::Dial(Dial::Pan, -1, false))).loose(SHIFT);
    r.add("events.mute", &["U"], "Mute events", "Silence the chosen events, or let them be heard", E(Key::Mute));
    r.add("events.normalize", &["Z"], "Normalize peak of events", "Set the gain of each chosen event for a 0 dB peak", E(Key::Normalize(false)));
    r.add("events.normalize-loudness", &["Shift+Z"], "Normalize loudness of events", "Set the gain of each chosen event for -14 LUFS", E(Key::Normalize(true)));
    r.add("events.cross", &["A"], "Crossfade events", "Fade the chosen events into each other, or one into the next", E(Key::Cross));
    r.add("events.cross-shape", &["Shift+A"], "Shape of crossfades", "Equal power, equal gain or another shape", E(Key::Shape(1)));
    r.add("events.cross-auto", &["Alt+A"], "Crossfade on split", "Make a crossfade at every split and slice, or cut hard", E(Key::Auto));
    r.add("events.cross-longer", &["Alt+]"], "Longer crossfades", "Make new crossfades longer", E(Key::Dial(Dial::Cross, 1, false)));
    r.add("events.cross-shorter", &["Alt+["], "Shorter crossfades", "Make new crossfades shorter, down to the overlap", E(Key::Dial(Dial::Cross, -1, false)));
    r.add("events.fade-in-longer", &["Ctrl+]"], "Longer event fade in", "Fade the chosen events in over 5 ms more", E(Key::Fade(false, 1)));
    r.add("events.fade-in-shorter", &["Ctrl+["], "Shorter event fade in", "Fade the chosen events in over 5 ms less", E(Key::Fade(false, -1)));
    r.add("events.fade-out-longer", &["Ctrl+Shift+]"], "Longer event fade out", "Fade the chosen events out over 5 ms more", E(Key::Fade(true, 1)));
    r.add("events.fade-out-shorter", &["Ctrl+Shift+["], "Shorter event fade out", "Fade the chosen events out over 5 ms less", E(Key::Fade(true, -1)));
    r.add("events.fade-in-shape", &["Alt+F"], "Shape of event fade in", "Take the next shape for the fade in", E(Key::FadeShape(false)));
    r.add("events.fade-out-shape", &["Alt+Shift+F"], "Shape of event fade out", "Take the next shape for the fade out", E(Key::FadeShape(true)));
    r.add("events.lane-next", &["E"], "Next curve of events", "Show events, gain, pan, pitch, formants, a setting of the stretch mode or onsets", E(Key::Lane(1)));
    r.add("events.lane-previous", &["Shift+E"], "Previous curve of events", "Go through the curves of events the other way", E(Key::Lane(-1)));
    r.add("events.add", &["Enter", "Keypad Enter"], "Add point or onset at cursor", "Add a point to the curve on show without changing it, or an onset", E(Key::Add));
    r.add("events.bend", &["Shift+Enter", "Shift+Keypad Enter"], "Shape behind point", "Hold, go straight, bend or make an S from the chosen point to the next", E(Key::Bend));
    r.add("events.point-up", &["Up"], "Raise point of event", "Raise the chosen point by a fortieth, or half a semitone", E(Key::Level(1, false)));
    r.add("events.point-down", &["Down"], "Lower point of event", "Lower the chosen point by a fortieth, or half a semitone", E(Key::Level(-1, false)));
    r.add("events.point-up-fine", &["Shift+Up"], "Raise point of event slightly", "Raise the chosen point by a small step", E(Key::Level(1, true)));
    r.add("events.point-down-fine", &["Shift+Down"], "Lower point of event slightly", "Lower the chosen point by a small step", E(Key::Level(-1, true)));

    r.section("Events: chance and repeats", here, 0);
    let act = |a: Act, d: i8, fine: bool| E(Key::Dial(Dial::Act(a), d, fine));
    r.add("events.panel", &["/", "Keypad /"], "Next page beside the events", "Show the values of the chosen events, their operators, or what they move on the track", E(Key::Panel(1))).loose(SHIFT);
    r.add("events.chance-up", &["Alt+L"], "Events play more often", "Raise the chance of the chosen events by a tenth", act(Act::Chance, 1, false));
    r.add("events.chance-down", &["Alt+Shift+L"], "Events play less often", "Lower the chance of the chosen events by a tenth", act(Act::Chance, -1, false));
    r.add("events.when-next", &["Ctrl+Alt+E"], "Next condition of events", "Always, first pass or not, on fills or not, or by whether the event before played", E(Key::When(1)));
    r.add("events.when-previous", &["Ctrl+Alt+Shift+E"], "Previous condition of events", "Go through the conditions the other way", E(Key::When(-1)));
    r.add("events.passes-more", &["Ctrl+Alt+B"], "Longer pattern of passes", "Raise the number of loop passes after which the pattern of the chosen events begins again", act(Act::Passes, 1, false));
    r.add("events.passes-fewer", &["Ctrl+Alt+Shift+B"], "Shorter pattern of passes", "Lower the number of loop passes in the pattern of the chosen events", act(Act::Passes, -1, false));
    r.add("events.pass", &["Alt+Z"], "Next pass of the pattern", "Mark the next of the eight loop passes for the switch", E(Key::Pass(1)));
    r.add("events.pass-switch", &["Alt+Shift+Z"], "Switch the marked pass", "Let the chosen events play in the marked pass, or rest", E(Key::Turn(None)));
    r.add("events.repeats-more", &["Alt+R"], "More repeats of events", "Start the chosen events once more inside their length", act(Act::Repeats, 1, false));
    r.add("events.repeats-fewer", &["Alt+Shift+R"], "Fewer repeats of events", "Start the chosen events once less inside their length", act(Act::Repeats, -1, false));
    r.add("events.rate-up", &["Alt+G"], "Longer steps between repeats", "Start the chosen events again at a steady rate, and take the next longer one", act(Act::Rate, 1, false));
    r.add("events.rate-down", &["Alt+Shift+G"], "Shorter steps between repeats", "Take the next shorter rate, down to a number of repeats", act(Act::Rate, -1, false));
    r.add("events.timing-up", &["Alt+S"], "Repeats speed up", "Bunch the repeats towards the end of the event", act(Act::Timing, 1, false));
    r.add("events.timing-down", &["Alt+Shift+S"], "Repeats slow down", "Bunch the repeats towards the start of the event", act(Act::Timing, -1, false));
    r.add("events.louder", &["Ctrl+Alt+S"], "Repeats grow louder", "Let the level of the repeats rise, or fall less", act(Act::Loudness, 1, false));
    r.add("events.softer", &["Ctrl+Alt+Shift+S"], "Repeats fade", "Let the level of the repeats fall, or rise less", act(Act::Loudness, -1, false));
    r.add("events.plain", &["Ctrl+Shift+O"], "Remove operators of events", "The chosen events play once in every pass again", E(Key::Plain));
    r.add("events.seed", &["Ctrl+Shift+N"], "New seed for clip", "Let the random choices of this clip fall another way", E(Key::Reseed));
    r.add("events.write-out", &["Ctrl+Alt+O"], "Write out operators", "Make plain events of all that the operators of this clip play, so that it can be kept and changed", E(Key::WriteOut(false)));
    r.add("events.write-stretch", &["Ctrl+Alt+Shift+O"], "Write out operators in the marked time", "Make plain events of what the operators play in the marked stretch only. The rest stays as it is", E(Key::WriteOut(true)));
    r.add("events.slice-operators", &["Ctrl+Shift+I"], "Operators for slices", "Choose a chance or a number of repeats that slices get when they are cut", E(Key::OnSlices(1)));
    r.add("events.fills", &["Ctrl+Shift+Y"], "Fills of the project", "Choose when the project plays fills, for conditions of notes and events", E(Key::Fills(1)));

    r.section("Events: names and view", here, 0);
    r.add("events.name", &["Alt+N"], "Name events", "Type a name for the chosen events", Run::Call(|a| a.events_name()))
        .when(|a| a.events_refusal(Key::Color(1)));
    r.add("events.color", &["Shift+U"], "Colour of events", "Take the next colour for the chosen events", E(Key::Color(1)));
    r.add("events.loop", &["P"], "Loop clip of events", "Repeat what the clip shows until it ends, or play it once again", E(Key::Loop)).loose(SHIFT);
    r.add("events.locate", &["J"], "Playhead to event cursor", "Move the playhead to the cursor", E(Key::Locate)).loose(SHIFT);
    r.add("events.grid-coarser", &["["], "Coarser grid for events", "Use longer grid steps", E(Key::Grid(-1))).loose(SHIFT);
    r.add("events.grid-finer", &["]"], "Finer grid for events", "Use shorter grid steps", E(Key::Grid(1))).loose(SHIFT);
    r.add("events.scroll-left", &["Page Up"], "Scroll events left", "Move the view earlier", E(Key::Scroll(-1))).loose(SHIFT);
    r.add("events.scroll-right", &["Page Down"], "Scroll events right", "Move the view later", E(Key::Scroll(1))).loose(SHIFT);
    r.add("events.zoom-in", &["+", "=", "Keypad +"], "Zoom in on events", "Show less time around the cursor", E(Key::Zoom(1))).loose(SHIFT);
    r.add("events.zoom-out", &["-", "Keypad -"], "Zoom out of events", "Show more time around the cursor", E(Key::Zoom(-1))).loose(SHIFT);
    r.add("events.whole", &["F"], "Show all events", "Fit the clip in the editor", E(Key::Whole));
    r.add("events.page", &["I"], "Back to clip page", "Show the clip as one recording again, if it has no events of its own", E(Key::Page)).loose(SHIFT);
    r.add("events.help", &["H"], "Event keys", "Show or hide the list of keys for events", E(Key::Help)).loose(SHIFT);
}
