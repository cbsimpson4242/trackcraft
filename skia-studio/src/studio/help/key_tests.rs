// SPDX-License-Identifier: GPL-3.0-or-later
//! Every key that a text of the help names by itself does what it says there.
//!
//! Most keys come out of the registry, since the help names the command and
//! the program puts its key there. Here are the others: keys that a text names
//! itself, and keys that are held while something is clicked or dragged. Each
//! has one or more commands with that key, or a test that presses it. Whoever
//! names another key in the help is told so.
use super::{
    super::{
        arrange, commands,
        inspector::{self, Field},
        keymap::Chord,
        shell_tests::*,
        tools::tests::{heard, in_roll, settle, studio},
        touch::{
            held::Mod,
            ring, ring_tests,
            tests::{slide, tap},
            Part,
        },
        *,
    },
    figure_tests::{on, texts},
};
use std::{collections::HashSet, path::Path};

enum Why {
    /// The keys of commands as the program comes.
    Keys(&'static [(&'static str, &'static str)]),
    /// A test that does it, with its file below `studio/`.
    Done(&'static str, &'static str),
    /// No key is meant, or none in particular.
    Word(&'static str),
}
use Why::{Done, Keys, Word};

const OUT: Why = Done(
    "outgoing/tests.rs",
    "escape_and_the_keys_that_take_it_out_at_once",
);
const HERE: &str = "help/key_tests.rs";
const TOOLS: &str = "tools/tests.rs";
const EDGES: &str = "clips/edge_tests.rs";
const LINES: &str = "lanes/tests.rs";
const BLOCKS: &str = "autoclips/tests.rs";
const FRAME: Why = Done(
    "envelope/tests.rs",
    "the_pointer_selects_groups_and_bends_lines",
);
const AUTOMATE: Why = Done(
    "device_tests.rs",
    "every_control_of_the_page_leads_to_its_curve_or_says_why_not",
);
const BENT: Why = Done(
    "curves/tests.rs",
    "points_are_added_dragged_bent_and_removed_with_the_pointer",
);
const CARRIED: Why = Done("carried/tests.rs", "the_pointer_edits_curves");
const MOVED: Why = Done(BLOCKS, "the_pointer_moves_copies_links_and_changes_clips");
const LENT: Why = Done(TOOLS, "modifiers_choose_another_tool_for_one_gesture");
const HELD: Why = Done(
    "touch/ring_tests.rs",
    "a_key_stays_for_one_gesture_or_until_it_is_let_go",
);
const NO_GRID: Why = Done(TOOLS, "edges_markers_and_the_playhead_hold_what_comes_near");
const FINE: Why = Done("instrument.rs", "turning_one_knob_is_one_undo_step");
const RING: Why = Done(HERE, "the_ring_goes_by_its_keys");
const WHEEL: Why = Done(HERE, "the_wheel_does_something_else_with_each_key");
const PALETTE: Why = Keys(&[
    ("Up", "list.up"),
    ("Down", "list.down"),
    ("Enter", "list.accept"),
]);

/// Topic, words that name the key, and why it is right.
#[rustfmt::skip]
const NAMED: &[(&str, &str, Why)] = &[
    ("page.devices", "Enter puts the result exactly there", Keys(&[("Enter", "browse.use")])),
    ("page.devices", "Esc leaves everything as it is", Keys(&[("Esc", "browse.close")])),
    ("page.devices", "Hold Ctrl while you drag", Done("nest/drag_tests.rs", "a_card_is_dragged_along_the_row_and_copied_in_one_step_each")),
    ("page.devices", "Esc ends the drag", Done("nest/drag_tests.rs", "a_card_is_dragged_along_the_row_and_copied_in_one_step_each")),
    ("page.files-out", "Hold Ctrl and Alt while you drag", OUT),
    ("page.files-out", "Escape gives up", OUT),
    ("page.display-system", "Escape ends the drag", Done("../display/outgoing/desk_tests.rs", "escape_cancels_and_a_drag_can_come_home_on_x11")),
    ("page.display-system", "so Escape may do nothing", Word("the key belongs to the desktop then")),
    ("panel.choices", "In the mixer Up and Down step, and Enter opens the list", Keys(&[("Up", "mixer.up"), ("Down", "mixer.down"), ("Enter", "mixer.up")])),
    ("panel.choices", "In the inspector Right and Left step", Keys(&[("Right", "inspector.raise"), ("Left", "inspector.lower")])),
    ("panel.choices", "In a dialog Left and Right step, and the space bar opens the list", Done("choices/tests.rs", "a_field_of_a_dialog_steps_and_lists")),
    ("page.browser", "The arrows go through the results", Keys(&[("Up", "browse.up"), ("Down", "browse.down")])),
    ("panel.preset-form", "Where there are arrows beside a field", Word("drawn beside the field")),
    ("panel.preset-form", "Left and Right go through", Done(HERE, "the_arrows_go_through_what_a_field_offers")),
    ("guide.devices-inside", "hold Alt and right-click the control", Done("nest/tests.rs", "a_value_goes_to_all_layers_in_one_step")),
    ("page.arranger", "by dragging with Alt held", Done("arrange_tests.rs", "marked_time_is_cut_pasted_rippled_and_looped")),
    ("page.arranger", "the arrows go from track to track", Keys(&[("Up", "arrange.up"), ("Down", "arrange.down")])),
    ("page.arranger", "With Shift it moves along the song, with Alt it changes", WHEEL),
    ("page.clips", "with Ctrl held to copy it", Done("arrange_tests.rs", "clips_are_framed_clicked_moved_and_copied_together")),
    ("page.clips", "dragging with Ctrl and Shift held", Done("clips/tests.rs", "with_ctrl_and_shift_a_dragged_copy_is_linked")),
    ("page.clips", "right edge with Ctrl held", Done("clips/tests.rs", "a_drag_at_the_right_edge_with_ctrl_repeats_and_plays")),
    ("page.clips", "Drag an edge with Alt held", Done(EDGES, "an_edge_does_what_the_clip_page_does_in_every_mode")),
    ("page.clips", "under the pointer with Shift held", Done(EDGES, "an_edge_lands_on_the_grid_or_without_it_under_the_pointer")),
    ("page.clips", "Esc leaves everything as it was, also with Alt still held", Done(EDGES, "with_alt_the_handle_of_a_fade_at_the_edge_is_the_edge")),
    ("page.clips", "belongs to the edge while Alt is held", Done(EDGES, "with_alt_the_handle_of_a_fade_at_the_edge_is_the_edge")),
    ("guide.fingers", "Drag the edge of a clip with Alt held on the strip", Done(HERE, "a_finger_stretches_a_clip_with_alt_on_the_strip")),
    ("page.random-ranges", "Hold Ctrl and Alt and drag up or down", Done("lanes/dice_tests.rs", "a_range_is_dragged_and_typed_for_several_points")),
    ("page.lanes", "Alt+drag between two points", Done(LINES, "points_are_added_moved_bent_and_removed_by_the_pointer")),
    ("page.lanes", "Shift+drag on an empty place", Done(LINES, "points_are_added_moved_bent_and_removed_by_the_pointer")),
    ("page.lanes", "Ctrl+drag moves it in time", Done("lanes/frame_tests.rs", "handles_change_selected_points_of_all_lanes")),
    ("page.lanes", "with Alt one at every grid line", Done("tools/strand_tests.rs", "every_tool_works_in_a_lane")),
    ("page.lanes", "Hold Shift to leave the grid", Done(LINES, "points_are_added_moved_bent_and_removed_by_the_pointer")),
    ("page.lanes", "the arrows go from point to point and change values", Keys(&[("Right", "lanes.next-point"), ("Left", "lanes.previous-point"), ("Up", "lanes.raise"), ("Down", "lanes.lower")])),
    ("page.events", "drag an edge with Ctrl held", Done("events/tests.rs", "the_pointer_does_what_keys_do_in_the_editor")),
    ("panel.track-head", "Ctrl+click or Shift+click selects", Done(HERE, "ctrl_and_shift_select_several_tracks")),
    ("panel.track-head", "Shift+click plays this one alone", Done("manners_tests.rs", "one_strip_alone_by_pointer_and_keys_and_everything_cleared")),
    ("panel.track-head", "Ctrl+click then adds a strip to the solos", Done("solo_tests.rs", "each_solo_ends_the_others_if_the_setting_says_so")),
    ("page.audio-clip", "with Shift it scrolls", Done("clip.rs", "wheel_scroll_bar_and_playhead")),
    ("page.piano", "Ctrl switches between the two", Done("notetools_tests.rs", "tools_are_used_with_the_pointer_over_what_is_drawn")),
    ("page.piano", "The arrows move it", Keys(&[("Left", "notes.left"), ("Right", "notes.right"), ("Up", "notes.up"), ("Down", "notes.down")])),
    ("page.piano", "Ctrl with the arrows moves the selected notes", Keys(&[("Ctrl+Left", "notes.nudge-left"), ("Ctrl+Right", "notes.nudge-right"), ("Ctrl+Up", "notes.transpose-up"), ("Ctrl+Down", "notes.transpose-down")])),
    ("page.piano", "Alt changes their length and velocity", Keys(&[("Alt+Left", "notes.shorten"), ("Alt+Right", "notes.lengthen"), ("Alt+Up", "notes.louder"), ("Alt+Down", "notes.softer")])),
    ("page.piano", "Shift makes a selection or finer steps", Keys(&[("Shift+Left", "notes.extend-left"), ("Shift+Up", "notes.extend-up"), ("Ctrl+Shift+Right", "notes.fine-right"), ("Alt+Shift+Up", "notes.louder-fine")])),
    ("page.piano", "with Shift the time, with Ctrl it zooms and with Alt it changes the height", WHEEL),
    ("page.expression", "Ctrl+drag to choose several", Done("roll/feel.rs", "a_frame_chooses_points_and_a_right_click_removes_one")),
    ("page.expression", "Alt+drag from a note to a later one", Done("roll/pitch_tests.rs", "a_glide_ends_on_the_next_note")),
    ("page.expression", "With Alt the pitch becomes a straight line", Done("roll/pitch_tests.rs", "a_vibrato_has_its_rate_and_depth_and_goes_away_again")),
    ("page.expression", "Shift leaves the steps", Done("roll/pitch_tests.rs", "points_on_a_note_are_added_moved_and_removed")),
    ("page.note-tools", "Up and Down choose a row, Left and Right change it", Keys(&[("Up", "tools.previous"), ("Down", "tools.next"), ("Left", "tools.lower"), ("Right", "tools.raise")])),
    ("page.step-rows", "Shift makes that finer", Done("notefx/rows_tests.rs", "shift_makes_a_drag_finer")),
    ("page.step-rows", "Tab goes on from the last control to the steps", Done("notefx/rows_tests.rs", "steps_are_reached_and_changed_with_keys_alone")),
    ("page.step-rows", "The arrows move between steps and rows", Keys(&[("Left", "rows.left"), ("Right", "rows.right"), ("Up", "rows.up"), ("Down", "rows.down")])),
    ("page.step-rows", "“Shift row”", Word("a button")),
    ("panel.take-lanes", "The arrows choose a take and a region", Keys(&[("Up", "takes.up"), ("Down", "takes.down"), ("Left", "takes.previous"), ("Right", "takes.next")])),
    ("page.automation", "Shift+drag selects several points, Alt+drag between two points", FRAME),
    ("page.automation", "Alt+click it", AUTOMATE),
    ("panel.ring", "the arrows choose, Tab shows the other half, Enter does it and Escape closes", RING),
    ("guide.modifiers", "Undo, Redo, Shift, Ctrl, Alt, No snap, Esc", Word("shown in the strip: see the test of it")),
    ("guide.modifiers", "A tap on Shift, Ctrl, Alt or No snap", HELD),
    ("guide.pen", "With Alt it takes only the time under it", Done("touch/line_tests.rs", "the_eraser_of_a_pen_takes_clips_and_points_that_it_touches")),
    ("page.templates", "The arrow keys choose a card", Keys(&[("Up", "stock.up"), ("Down", "stock.down"), ("Left", "stock.left"), ("Right", "stock.right")])),
    ("page.display-system", "The arrow keys turn the control", Keys(&[("Right", "tools.raise"), ("Left", "tools.lower")])),
    ("page.tempo", "by hundredths while you hold Ctrl", Done("tempo_tests.rs", "tempo_points_go_by_hundredths_with_ctrl")),
    ("panel.pins", "Enter puts one on the bar", Done("pins_tests.rs", "any_command_is_pinned_from_the_palette_and_the_shortcuts_page")),
    ("panel.pins", "Hold Ctrl and drag a button", Done("pins_tests.rs", "the_pointer_and_a_finger_run_move_and_ask")),
    ("panel.pins", "the arrows at the ends", Word("drawn at the ends of the bar")),
    ("panel.shortcuts", "Enter uses one at once", Done("keysets_tests.rs", "sets_are_worked_from_the_keyboard_and_with_the_pointer")),
    ("panel.shortcuts", "transport.play = F13", Word("an example, which is a key: see the test")),
    ("panel.inspector", "Shift makes small steps", Done(HERE, "shift_makes_small_steps_in_the_inspector")),
    ("panel.histograms", "hold Shift for small steps", Done("inspector/spread_tests.rs", "shift_turns_a_histogram_in_small_steps")),
    ("panel.histograms", "the arrows turn the centre, with Shift the spread and with Ctrl the chaos", Keys(&[("Right", "spread.up"), ("Left", "spread.down"), ("Shift+Right", "spread.wider"), ("Shift+Left", "spread.closer"), ("Ctrl+Right", "spread.wilder"), ("Ctrl+Left", "spread.calmer")])),
    ("page.mixer", "Up and Down change them", Keys(&[("Up", "mixer.up"), ("Down", "mixer.down")])),
    ("page.mixer-remotes", "and use Up and Down", Keys(&[("Up", "mixer.up"), ("Down", "mixer.down")])),
    ("page.mixer-remotes", "The arrows beside it", Word("drawn beside the name of the page")),
    ("page.mixer-lanes", "Shift with the wheel goes along in time", Done(HERE, "the_wheel_goes_along_or_nearer_over_lanes_in_the_mixer")),
    ("page.mixer-lanes", "The arrows for the lane above and below", Keys(&[("Page Up", "lanes.up"), ("Page Down", "lanes.down")])),
    ("page.mixer-lanes", "Escape gives the keys back", Done("strips/tests.rs", "a_lane_in_the_mixer_is_edited_as_in_the_arrangement")),
    ("page.device", "moved with the arrows", Keys(&[("Left", "device.left"), ("Right", "device.right"), ("Up", "device.up"), ("Down", "device.down")])),
    ("page.device", "Alt+click a knob", AUTOMATE),
    ("page.plugins", "numbers from F0 to F7", Word("bytes of MIDI")),
    ("page.instruments", "hold Ctrl for small steps", FINE),
    ("page.sampler", "with Ctrl and a click", Done("sampler_tests.rs", "ctrl_and_a_click_choose_zones_together")),
    ("panel.curves", "Hold Ctrl and drag to bend", BENT),
    ("panel.curves", "Hold Shift to leave the grid", BENT),
    ("panel.curves", "The arrows move it from one line of the grid to the next, and with Shift in small steps", Keys(&[("Left", "board.left"), ("Right", "board.right"), ("Up", "board.up"), ("Down", "board.down"), ("Shift+Left", "board.left-fine"), ("Shift+Up", "board.up-fine")])),
    ("panel.wavetable", "change it, and with Shift in small steps", Keys(&[("Left", "bench.left"), ("Right", "bench.right"), ("Up", "bench.up"), ("Down", "bench.down"), ("Shift+Up", "bench.up-fine"), ("Shift+Down", "bench.down-fine")])),
    ("panel.wavetable", "Shift and a click in the row of cycles marks", Done("tables_tests.rs", "it_is_drawn_with_the_pointer")),
    ("page.remotes", "Alt+click a knob", Done("control/remote_tests.rs", "alt_and_a_click_show_the_curve_of_a_knob")),
    ("page.track-midi", "Enter by how much", Word("to type it")),
    ("panel.piano", "keys with Ctrl or Alt and the function keys still work", Done("piano_tests.rs", "letters_belong_to_the_piano_and_all_other_keys_to_the_page")),
    ("panel.piano", "The row from A holds the white keys and the row above it the black ones. Z and X change the octave, C and V the velocity", Done("piano_tests.rs", "letters_are_a_piano_by_their_place_and_shortcuts_wait")),
    ("panel.piano", "Escape gives the letters back", Done("piano_tests.rs", "letters_play_where_modulators_have_keys_and_esc_ends_one_thing_at_a_time")),
    ("guide.keyboard", "with Shift, Ctrl and Alt they select, snap, zoom and choose layers", Keys(&[("4", "tool.pointer"), ("8", "tool.eraser"), ("Shift+6", "select.track"), ("Alt+Shift+4", "snap.relative"), ("Alt+0", "view.zoom-back"), ("Ctrl+4", "layers.show")])),
    ("guide.keyboard", "Type part of a name, then Enter", PALETTE),
    ("guide.pointer", "Hold Ctrl on instrument and modulator pages", FINE),
    ("guide.pointer", "Alt+click on a knob", AUTOMATE),
    ("guide.pointer", "Alt with a right click", Done("nest/tests.rs", "a_value_goes_to_all_layers_in_one_step")),
    ("guide.sounds", "Go through the list with the arrows", Keys(&[("Up", "browse.up"), ("Down", "browse.down")])),
    ("guide.stems-view", "click the fader with Alt", Done("stemview/tests.rs", "alt_and_a_click_show_the_curve_of_a_trim")),
    ("guide.fade-out", "click the fader of “Mix” with Alt held", AUTOMATE),
    ("guide.fade-out", "click its own fader with Alt held", AUTOMATE),
    ("guide.screen-reader", "with Up and Down, and press Enter", PALETTE),
    ("page.tools", "Shift extends what is marked", Done("arrange_tests.rs", "marked_time_is_cut_pasted_rippled_and_looped")),
    ("page.tools", "Hold Ctrl for the pointer", LENT),
    ("page.tools", "With the pencil and the spray tool Ctrl is the pointer and Alt the eraser, and with the pointer Alt marks time", LENT),
    ("guide.audition", "With Alt it plays from its start", Done("tools/listen_tests.rs", "a_clip_is_heard_from_the_place_under_the_pointer")),
    ("guide.audition", "Alt does the other of the two", Done("tools/listen_tests.rs", "a_clip_plays_on_from_the_line_in_time")),
    ("page.tools", "Ctrl+Alt is the knife", LENT),
    ("page.tools", "Alt gives the other tools their second way", Done(TOOLS, "the_knife_cuts_at_every_grid_line_of_a_range")),
    ("page.tools", "Shift lets go of the grid", NO_GRID),
    ("page.tools", "Shift or Ctrl selects", Done("roll.rs", "clicks_select_extend_and_narrow")),
    ("page.tools", "Alt leaves the grid", Done("roll.rs", "fine_drawing_and_moving_ignore_the_grid")),
    ("guide.grid", "Shift lets go of it", NO_GRID),
    ("page.event-curves", "Drag with Ctrl held to draw by hand, with Shift to choose several points, and with Alt to bend", CARRIED),
    ("page.automation-clips", "With Ctrl it is copied, with Ctrl+Alt the copy is linked, and with Alt the content slides", MOVED),
    ("page.automation-clips", "Ctrl repeats the content and Alt changes its pace", MOVED),
    ("page.automation-clips", "Alt+drag with the knife", Done("autoclips/tools_tests.rs", "the_knife_splits_automation_clips_and_changes_no_sound")),
    ("tour.piano", "note cursor with the arrows", Keys(&[("Left", "notes.left"), ("Up", "notes.up")])),
    ("tour.browser", "choose a result with the arrows", Keys(&[("Up", "browse.up"), ("Down", "browse.down")])),
    ("tour.mixer", "use the arrows", Keys(&[("Up", "mixer.up"), ("Down", "mixer.down")])),
    ("tour.palette", "Escape closes it again", Keys(&[("Esc", "list.close")])),
    ("panel.touch", "“Shift” and “Ctrl” hold for one touch", HELD),
    ("panel.touch", "“Alt” and “No snap” are there as well", HELD),
    ("panel.touch", "The arrows, “Less”, “More”, “Delete” and “Esc”", Done(HERE, "the_strip_has_the_keys_that_the_help_lists")),
    ("modulator.Pad", "with the arrow keys", Keys(&[("Up", "tools.previous"), ("Down", "tools.next"), ("Left", "tools.lower"), ("Right", "tools.raise")])),
    ("module.ToggleIn", "and the arrows", Keys(&[("T", "patch.whole"), ("Up", "patch.up"), ("Down", "patch.down"), ("Enter", "patch.enter")])),
    ("module.GearIn", "press Enter on it", Keys(&[("Enter", "focus.raise")])),
];

/// The words of a text that name a key, with their places. The settings of
/// devices have names such as Shift and Up, so fewer count there.
fn named(topic: &str, text: &str) -> Vec<(std::ops::Range<usize>, String)> {
    let kinds = [
        "device.", "module.", "modulator.", "notefx.", "shared.", "instrument.", "drum.",
        "container.",
    ];
    let thing = kinds.iter().any(|k| topic.starts_with(k));
    let mut words = vec![];
    let mut at = 0;
    for w in text.split(|c: char| !c.is_alphanumeric()) {
        words.push((at..at + w.len(), w));
        at += w.len();
        at += text[at..].chars().next().map_or(0, char::len_utf8);
    }
    let mut out = vec![];
    for (i, (place, w)) in words.iter().enumerate() {
        let next = |n: usize| words.get(i + n).map_or("", |w| w.1);
        let pair = matches!((*w, next(1), next(2)), ("Up", "and", "Down") | ("Left", "and", "Right"));
        let number = w.strip_prefix('F').is_some_and(|n| n.parse::<u8>().is_ok());
        let key = match *w {
            "Ctrl" | "Alt" | "Escape" | "Esc" | "Enter" | "Tab" => true,
            "Shift" => !thing,
            "arrows" => true,
            "arrow" => next(1) == "keys",
            _ => number || pair && !thing,
        };
        if key {
            out.push((place.clone(), w.to_string()));
        }
    }
    out
}
/// A test of the program by its name, without its comments.
fn body(file: &str, name: &str) -> Option<String> {
    let place = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/studio").join(file);
    let text = std::fs::read_to_string(place).ok()?;
    let from = text.find(&format!("fn {name}("))?;
    let marked = text[..from].lines().rev().take(4);
    if !marked.into_iter().any(|l| l.trim() == "#[test]") {
        return None;
    }
    let rest = &text[from..];
    let end = rest.find("#[test]").unwrap_or(rest.len());
    let code = rest[..end].lines().filter(|l| !l.trim().starts_with("//"));
    Some(code.collect::<Vec<_>>().join("\n"))
}

#[test]
fn every_key_in_the_help_has_a_command_or_a_test() {
    let list = &commands::registry().list;
    let has = |id: &str, key: &str| {
        let c = list.iter().find(|c| c.id == id);
        let c = c.with_context(|| format!("there is no command {id}"))?;
        let chord = Chord::parse(key).with_context(|| format!("{key} is no key"))?;
        let own: Vec<String> = c.defaults.iter().map(|c| c.to_string()).collect();
        ensure!(c.defaults.contains(&chord), "{id} has {own:?} and not {key}");
        Ok(())
    };
    let mut unused: HashSet<(&str, &str)> = NAMED.iter().map(|n| (n.0, n.1)).collect();
    let mut bad = vec![];
    for (t, _, text) in texts() {
        let mut known = vec![];
        for (topic, words, _) in NAMED.iter().filter(|n| on(n.0, &t.id)) {
            for (at, s) in text.match_indices(words) {
                known.push(at..at + s.len());
                unused.remove(&(*topic, *words));
            }
        }
        for (place, word) in named(&t.id, &text) {
            if !known.iter().any(|k| k.start <= place.start && place.end <= k.end) {
                bad.push(format!("{}: {word} in “{text}”", t.id));
            }
        }
    }
    bad.extend(unused.iter().map(|(t, w)| format!("{t} does not say “{w}” any more")));
    for (topic, words, why) in NAMED {
        match why {
            Keys(all) => {
                let wrong = all.iter().filter_map(|(key, id)| has(id, key).err());
                bad.extend(wrong.map(|e| format!("{topic}, “{words}”: {e}")));
            }
            Done(file, name) => {
                let Some(code) = body(file, name) else {
                    bad.push(format!("{topic}: {file} has no test {name}"));
                    continue;
                };
                // It has to hold the keys that it is there for.
                for key in ["Ctrl", "Alt", "Shift"].iter().filter(|k| words.contains(**k)) {
                    let field = format!("mods.{} = true", key.to_lowercase());
                    let big = key.to_uppercase();
                    let ways = [key, &*big, &*field, "modifiers(", "mods(&mut a"];
                    if !ways.iter().any(|w| code.contains(w)) {
                        bad.push(format!("{topic}: {name} does not hold {key}"));
                    }
                }
            }
            Word(why) => assert!(!why.is_empty()),
        }
    }
    bad.sort();
    assert!(bad.is_empty(), "\n  {}", bad.join("\n  "));
    // The example of a line in a file of shortcuts.
    assert!(Chord::parse("F13").is_some());
}
#[test]
fn the_wheel_does_something_else_with_each_key() -> Result<()> {
    let mut a = wide(6)?;
    see(&mut a);
    a.span = a.song() / 4;
    see(&mut a);
    let (x, y) = middle(find(&a, Action::Arrange(arrange::Part::Field)));
    let now = |a: &Studio| (a.span, a.start, a.arrange.heights.clone());
    let (span, start, rows) = now(&a);
    hold(&mut a, "Shift");
    assert!(a.shell_wheel(x, y, 0., -1.));
    see(&mut a);
    let there = now(&a);
    assert!(there.0 == span && there.1 > start && there.2 == rows, "{start} {there:?}");
    hold(&mut a, "Alt");
    assert!(a.shell_wheel(x, y, 0., 1.));
    see(&mut a);
    let there = now(&a);
    assert!(there.0 == span && there.2[0] > rows[0]);
    hold(&mut a, "");
    assert!(a.shell_wheel(x, y, 0., 1.));
    assert!(a.span < span);
    // Over the notes: the keys, the time, the zoom and the height of a row.
    let mut a = in_roll()?;
    let area = a.roll_grid();
    let (x, y) = (area.x + area.w / 2., area.y + area.h / 2.);
    let frame = |a: &Studio| {
        let f = a.midi.roll.frame(a.roll_grid());
        (f.top, f.start, f.span, f.row)
    };
    // Close enough that there is something on every side.
    hold(&mut a, "Ctrl");
    a.wheel(x, y, 0., 2.)?;
    let from = frame(&a);
    hold(&mut a, "");
    a.wheel(x, y, 0., -1.)?;
    let keys = frame(&a);
    assert!(keys.0 != from.0 && (keys.1, keys.2, keys.3) == (from.1, from.2, from.3));
    hold(&mut a, "Shift");
    a.wheel(x, y, 0., -1.)?;
    let time = frame(&a);
    assert!(time.1 != keys.1 && (time.0, time.2, time.3) == (keys.0, keys.2, keys.3));
    hold(&mut a, "Ctrl");
    a.wheel(x, y, 0., 1.)?;
    let zoom = frame(&a);
    assert!(zoom.2 < time.2 && zoom.3 == time.3);
    hold(&mut a, "Alt");
    a.wheel(x, y, 0., 1.)?;
    let tall = frame(&a);
    assert!(tall.3 > zoom.3 && tall.2 == zoom.2);
    Ok(())
}
#[test]
fn ctrl_and_shift_select_several_tracks() -> Result<()> {
    let mut a = wide(6)?;
    see(&mut a);
    click(&mut a, Select(1))?;
    hold(&mut a, "Ctrl");
    click(&mut a, Select(3))?;
    assert_eq!(a.arrange.tracks, [1, 3]);
    hold(&mut a, "");
    click(&mut a, Select(1))?;
    hold(&mut a, "Shift");
    click(&mut a, Select(4))?;
    assert_eq!(a.arrange.tracks, [1, 2, 3, 4]);
    Ok(())
}
#[test]
fn the_ring_goes_by_its_keys() -> Result<()> {
    let mut a = ring_tests::fingers(wide(3)?);
    let p = at(&a, 60_000, 1);
    let open = |a: &mut Studio, ms: u64| -> Result<()> {
        ring_tests::rest(a, ms, p)?;
        ring_tests::lift(a, ms + 700, p)
    };
    open(&mut a, 0)?;
    key(&mut a, "Tab")?;
    assert!(a.ring().context("a ring")?.more);
    key(&mut a, "Tab")?;
    assert!(!a.ring().unwrap().more);
    key(&mut a, "Right")?;
    assert_eq!(a.ring().unwrap().pick, Some(0));
    key(&mut a, "Left")?;
    assert_eq!(a.ring().unwrap().pick, Some(ring::AROUND - 1));
    key(&mut a, "Esc")?;
    assert!(a.ring().is_none() && a.undo.is_empty());
    // Enter does what is chosen, and the ring is gone.
    open(&mut a, 5_000)?;
    let under = a.ring().context("a ring")?.under;
    let k = (0..ring::AROUND).find(|k| under.usual()[*k].ends_with(".delete"));
    let k = k.context("nothing deletes")?;
    let clips = |a: &Studio| a.now.session.tracks.iter().map(|t| t.lane.clips.len()).sum::<usize>();
    let n = clips(&a);
    for _ in 0..=k {
        key(&mut a, "Down")?;
    }
    key(&mut a, "Enter")?;
    assert!(a.ring().is_none() && clips(&a) + 1 == n, "{}", a.status);
    Ok(())
}

#[test]
fn the_strip_has_the_keys_that_the_help_lists() -> Result<()> {
    let mut a = ring_tests::fingers(wide(2)?);
    // With something to undo and something to do again.
    a.action(Mute(0))?;
    a.action(Mute(1))?;
    a.action(Undo)?;
    a.touch_keys()?;
    see(&mut a);
    if !a.hits.iter().any(|h| h.action == Action::Touch(touch::Part::Escape)) {
        a.touch_keys()?;
        see(&mut a);
    }
    let of = |id| Action::Command(commands::index(id) as u16);
    let mut all = vec![Undo, Redo];
    all.extend(touch::held::Mod::ALL.map(|m| Action::Touch(touch::Part::Mod(m))));
    all.push(Action::Touch(touch::Part::Escape));
    all.extend(["go.keys", "help.palette", "go.touch"].map(of));
    // From left to right, as they are told.
    let at: Vec<f32> = all.iter().map(|k| find(&a, *k).x).collect();
    assert!(at.windows(2).all(|w| w[0] < w[1]), "{at:?}");
    // Those above the pages press the keys that they are called after.
    let pads = windows::PADS;
    for (name, chord) in [
        ("Left", "Left"),
        ("Up", "Up"),
        ("Down", "Down"),
        ("Right", "Right"),
        ("Less", "Shift+Enter"),
        ("More", "Enter"),
        ("Delete", "Delete"),
        ("Esc", "Esc"),
        ("Back", "Shift+Tab"),
        ("Next", "Tab"),
    ] {
        assert!(pads.contains(&(name, chord)), "{name}");
    }
    Ok(())
}
#[test]
fn the_arrows_go_through_what_a_field_offers() -> Result<()> {
    let mut a = Studio::new(None)?;
    let dir = tempfile::tempdir()?;
    browser::tests::begin(&mut a, dir.path());
    a.device_save(false)?;
    let stars = |a: &Studio| {
        let f = a.browser.form.as_ref().unwrap();
        (f.at, f.fields[f.at].text.clone())
    };
    let offers = |a: &Studio| {
        let f = a.browser.form.as_ref().unwrap();
        f.fields.iter().position(|x| x.name == "Rating")
    };
    let k = offers(&a).context("a field")?;
    for _ in 0..k {
        key(&mut a, "Tab")?;
    }
    assert_eq!(stars(&a).0, k);
    key(&mut a, "Right")?;
    let one = stars(&a).1;
    key(&mut a, "Right")?;
    let two = stars(&a).1;
    assert_eq!((&*one, &*two), ("1", "2"));
    key(&mut a, "Left")?;
    assert_eq!(stars(&a).1, "1");
    Ok(())
}
#[test]
fn shift_makes_small_steps_in_the_inspector() -> Result<()> {
    let mut a = in_roll()?;
    let volume = |a: &Studio| a.now.session.tracks[a.now.track].lane.volume;
    let track = a.now.track;
    click(&mut a, Select(track))?;
    let turned = |a: &mut Studio, held: &str| -> Result<f64> {
        see(a);
        let k = a.inspector.rows.iter().position(|r| r.field == Field::Volume);
        let row = Action::Inspect(inspector::Part::Row(k.context("a row")?));
        let (x, y) = middle(find(a, row));
        let old = volume(a);
        hold(a, held);
        a.press(x, y)?;
        a.motion(x, y - 24.);
        a.release()?;
        hold(a, "");
        let by = volume(a) / old;
        a.action(Undo)?;
        Ok(20. * by.log10())
    };
    let (whole, small) = (turned(&mut a, "")?, turned(&mut a, "Shift")?);
    assert!(small > 0. && small * 4. < whole, "{small} of {whole}");
    Ok(())
}
#[test]
fn the_wheel_goes_along_or_nearer_over_lanes_in_the_mixer() -> Result<()> {
    let mut a = strips::tests::rowed()?;
    a.span /= 8;
    see(&mut a);
    let part = Action::Arrange(arrange::Part::Strand(strands::Part::Graph(0)));
    let (x, y) = middle(find(&a, part));
    let (from, span, left) = (a.start, a.span, a.mixer.left);
    hold(&mut a, "Shift");
    assert!(a.shell_wheel(x, y, 0., -1.));
    assert!(a.start > from && (a.span, a.mixer.left) == (span, left));
    hold(&mut a, "");
    see(&mut a);
    assert!(a.shell_wheel(x, y, 0., 1.));
    assert!(a.span < span && a.mixer.left == left, "{} of {span}", a.span);
    Ok(())
}
#[test]
fn a_finger_stretches_a_clip_with_alt_on_the_strip() -> Result<()> {
    let mut a = ring_tests::fingers(studio()?);
    a.pick_clips(vec![(1, 0)]);
    see(&mut a);
    let c = a.now.session.tracks[1].lane.clips[0].clone();
    let was = heard(&a, 1);
    let alt = middle(find(&a, Action::Touch(Part::Mod(Mod::Alt))));
    tap(&mut a, 5_000, alt)?;
    see(&mut a);
    let (x, y) = middle(find(&a, Action::Right(1, 0)));
    let by = at(&a, c.end() + c.len, 1).0 - at(&a, c.end(), 1).0;
    slide(&mut a, 8_000, 30, &[((x, y), (x + by, y))])?;
    settle(&mut a);
    let now = &a.now.session.tracks[1].lane.clips[0];
    assert_eq!((now.start, now.len), (c.start, 2 * c.len), "{}", a.status);
    let twice: Vec<_> = was.iter().map(|n| (2. * n.0, n.1)).collect();
    assert_eq!(heard(&a, 1), twice, "the notes go along");
    Ok(())
}
