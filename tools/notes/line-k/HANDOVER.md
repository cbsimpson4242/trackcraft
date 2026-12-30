# Hand-over: touch and pen support merged into the line with lanes, clips and operators

This branch is published as `work/tools-touch-line`. Paths are relative to the repository. Both files in `tools/notes`
are for the people who continue; whoever writes the help texts removes them.

- `tools/notes/line-commands.md` lists every command, control, gesture, setting, page and key of the
  whole line. Parts 0 to 4 are the complete list of the earlier line (stretching, operators, event
  curves, relative curves, automation clips). Parts 5 and 6 are what this merge brought. The earlier
  list exists nowhere else in the repository.
- There is no patch of half-done work. Everything that was begun is committed and tested.

## Commits, on top of e5da838

| Commit | What |
|---|---|
| ac51b17 | Merge of `tc-r24-touch` (3a84137). One conflict, in `skia-studio/src/studio/events.rs` |
| aab73b2 | The program draws only for recorded contacts, not all the time |
| 9753b76 | It ends when a signal asks for it, and keeps unsaved work |
| f07f6b1 | Automation clips, lanes, frames, event curves, operators and the stretch page with fingers and pens; four new rings |
| 733072e | Names in the ring and the glass are whole; nothing stays behind a finger |
| 16b1d62 | The list in `tools/notes/line-commands.md` |
| this one | These notes. No program file changes |

## Which checks ran on which commit

| Check | Commit | Result |
|---|---|---|
| Skia editor, release, all tests with the ignored ones, two threads | 16b1d62 | 2,370 passed, 0 failed, 0 ignored, 2,444 s |
| Lints of the Skia editor, release, all targets, warnings as errors | 16b1d62 | clean |
| Test names of both sides against the merged ones | 16b1d62 | none of 2,284 and none of 2,145 is missing, 27 are new |
| Classic editor | **not run here** | At e5da838: 1,384 passed, 23 ignored |
| `native` | **not run here** | At e5da838: 26 passed |
| Python tests in `tools/tests` | **not run here** | At e5da838: 25 passed |
| Pictures with touch mode off, e5da838 against the merge: 29 pages, 3 themes, 2 sizes | f07f6b1 | the same but for the row of tabs, which has the new tab "Keys" |
| Real program: ends on a signal, ends without its display, draws nothing while idle | 9753b76 and f07f6b1 | as described below |
| Real program with recorded contacts, looked at | f07f6b1 and 733072e | as described below |

Why the three that did not run should be as before: since e5da838 nothing changed in `native`,
`tools/tests`, any `Cargo.toml` or `Cargo.lock`. In `desktop` only `desktop/src/workstation.rs` changed,
and that is the main file of the Skia editor, which Classic does not compile. This is an argument and not
a run. Run them once before a release.

Not repeated after 733072e: the comparison of pictures. What that commit draws differently is
behind touch mode, or part of the ring and the glass, which only touch, a pen or the ring key open.

## Point by point

### Settled and verified by tests

Tests are in `skia-studio/src/studio/touch/line_tests.rs` unless another file is named.

1. **Everything of this line can be worked by fingers.** Move, copy, linked copy, slide, trim, loop and
   stretch of automation clips, making one over empty time, and muting by the ring; frames; relative
   lanes; event curves; pages beside the events; rows of the stretch page.
   `a_finger_does_with_an_automation_clip_what_the_mouse_does`, `the_edges_and_the_middle_of_a_clip_are_as_large_as_a_finger`,
   `every_handle_of_the_frame_takes_a_finger_and_none_covers_another`, `a_finger_changes_all_chosen_points_with_a_handle`,
   `a_relative_lane_takes_fingers_and_its_points_have_a_ring`, `a_finger_adds_moves_bends_and_removes_points_of_event_curves`,
   `dials_of_the_pages_beside_the_events_turn_under_a_finger`, `rows_of_the_stretch_page_do_what_they_say_at_a_tap`.
   Sizes at 1160 x 740 are tested in `skia-studio/src/studio/touch/sizes.rs`, with the new pages.
2. **The ring knows the new things**: "Automation clip", "Automation" (points and marked time), "Event curve",
   "Event with operators". The stretch page is in the rings of events and audio clips.
   `a_rest_on_an_automation_clip_opens_a_ring_that_mutes_it`, `an_event_with_operators_has_a_ring_for_them`,
   `every_action_of_the_new_rings_has_its_place_there`, `every_name_in_a_ring_is_whole` (`skia-studio/src/workspace/radial.rs`),
   `a_ring_that_is_closed_takes_its_words_along` (`ring_tests.rs`).
3. **Pen.** `a_light_hand_changes_little_in_a_relative_lane`, `pressure_draws_event_curves_from_their_middle`,
   `the_eraser_of_a_pen_takes_clips_and_points_that_it_touches`.
4. **Gestures and renders.** `a_pinch_and_a_flick_over_lanes_of_clips_only_move_the_view`,
   `fingers_on_a_clip_that_waits_for_its_audio_lose_nothing`, `audio_that_is_ready_waits_for_a_curve_in_the_hand`.
5. **Keys.** `the_key_of_the_ring_opens_it_for_what_has_the_keys`, `letters_are_a_piano_on_these_pages_too`,
   `letters_and_fingers_play_side_by_side_on_the_keys_page` (`play_tests.rs`), and the older tests for duplicate keys
   and for the keys of the modulator strip.
6. **Mouse and keyboard with touch mode off** are as before: all older tests pass and the pictures are the same.
7. **Constant redraw.** With the developer switch on, the loop drew on every turn. It now draws when a contact is due.
   `a_script_only_wakes_the_window_for_its_contacts` (`skia-studio/src/touch/replay.rs`).
8. **Ignored stop signal.** The windowing library turned the signal into a click on the close button. With unsaved
   work the program then asked, and waited for an answer that nobody could give. Now it keeps copies, asks nothing and ends.
   `a_signal_is_told_once_and_the_next_one_ends_the_program` (`skia-studio/src/stop.rs`),
   `ending_by_a_signal_asks_nothing_and_loses_nothing` (`saving_tests.rs`).

### Looked at in the real program, with recorded contacts

- Dark theme, 1440 x 900: lane chooser, an automation clip trimmed and copied by a finger, the ring on it, frame
  handles in high and low lanes, modifier strip, event curve editor with its ring, stretch page, Operators page,
  rings of an event with and without operators, Keys page.
- Light theme, 1160 x 740: piano roll, event curve editor. The same size at 125 %: lane with a clip, trimming, frame,
  ring on the clip, Keys page.
- No real touch screen and no real pen was used, here or in the incoming branch.

### Settled but not verified

- Classic, `native` and Python on this commit, as told above.
- The page "Curves" beside the events in touch mode: tested, but not looked at in the real program.
- Pressure, tilt, the eraser end and the side button of a real pen. They do nothing until an input source reports
  them; only recorded contacts have them now.
- The third theme was compared with touch mode off, and not looked at with touch mode on.

### Started and unfinished

Nothing.

### Not started

- Help texts for all of this. `tools/notes/line-commands.md` is meant for that.
- Small things that were noticed and left: `Esc` does not close the glass (a tap beside it does, and it goes
  after five seconds).

## Keys as they stand

- New: `Menu` opens and closes the ring, everywhere. It was free in every place.
- The other seven commands of the touch side have no key: touch mode, modifier keys on screen, Keys page,
  touch and pen settings, and layout, slides and velocity of the Keys page.
- This merge moved no key. Those that moved in the merges before it are in part 0 of
  `tools/notes/line-commands.md`; every key of the new places is in part 4.
- While the letters are a piano, all letters, `;` and `'` belong to it on every page. A field that takes text wins.

## Lists of the new rings

First eight from the top clockwise, then the eight behind "More". They are in `skia-studio/src/studio/touch/ring.rs`.

| Ring | First half | Second half |
|---|---|---|
| Automation clip (`block`) | `blocks.` split, duplicate, copy, mute, delete, name, cut, points | `blocks.` paste, link, reverse, loop, unique, color, join, all |
| Automation (`points`) | `lanes.` shape, duplicate, copy, type, delete, reverse, cut, mirror | `lanes.` raise, paste, longer, thin, lower, relative, shorter, then `blocks.make` |
| Event with operators (`operators`) | `events.` write-out, chance-up, repeats-more, seed, plain, when-next, repeats-fewer, chance-down | `events.` split, duplicate, copy, panel, delete, then `stretch.page`, `events.` cut, mute |
| Event curve (`curve`) | `curves.` shape, figure, copy, same, delete, loop, paste, all | `curves.` up, more, later, longer, down, less, earlier, choose |

`stretch.page` took the place of `events.all` in the ring of events and of `audio.whole` in that of audio clips.

## Decisions a successor must know

- **A finger is a mouse with a tool.** Gestures end in `press`, `motion` and `release`. Only what a mouse cannot do has
  code of its own. New controls need nothing but a hit area, and an entry in `touch/aim.rs` if they are ground that
  other things lie on.
- **Sizes.** Nine millimetres are 34 units. `skia-studio/src/touch/room.rs` has `on()`, `or(plain, roomy)` and `reach(plain)`.
  Drawing with touch mode off must stay the same to the pixel, so every larger size goes through these.
- **Where 34 units do not fit** (stretch page with many rows, pages beside the events, keys in lane headers) the glass
  enlarges the place. `touch/sizes.rs` states each exception; add new pages to its `pages()`.
- **Frame handles** always win over points for a finger, and stand beside the points in one to three rows by the height
  of the lane (`skia-studio/src/studio/lanes/frame.rs`).
- **The fold triangle** of a lane is 12 units further right in touch mode, as the wider edge of the side panel covered it.
- **Pressure of a pen in relative curves** starts where the curve changes nothing. For curves that add, and for event curves,
  that is the middle, and the half in which the pen is says which way it goes. For curves that scale it is the top.
  So a light hand never makes a jump. The setting "Curve level" is off at first.
- **A clip that waits for its audio** can be dragged, and finished audio waits until nothing is held. If the clip was
  changed meanwhile its audio is dropped, and the program says "The clip changed meanwhile. Repeat the edit". That is an
  older rule with two tests of its own (`warp_tests.rs`, `clip.rs`); letting the audio follow a moved clip was tried and
  taken back for that reason.
- **Signals.** The windowing library must not take them (`stop::listen()` in `desktop/src/workstation.rs`). A second signal ends the
  program at once, a stuck one ends after ten seconds, a signal that was ignored at the start stays ignored. If a copy cannot be
  written the program stays open and says so.
- **The developer switch** for recorded contacts is described in `skia-studio/src/touch/replay.rs`. It is off unless set, and no text for users
  may name it. Its coordinates are units of the interface and not pixels of the screen.
- **Ring names** are split by width. `every_name_in_a_ring_is_whole` measures the name of every command, as the settings may put
  any of them in a ring. A new command with a very long name will fail there.

## Rules of the project that hold on

- No new dependencies, no change to `Cargo.lock`, builds with `--locked`.
- All of the interface is drawn through Skia. Colours only by name from `skia-studio/src/theme.rs`, lines and text on whole pixels
  with the helpers in `skia-studio/src/paint.rs`. Every pointer or finger action has a key or a command.
- No allocation, lock or system call on the audio thread. The same output for 1, 2, 3, 4 and 8 threads, and live play
  equals export.
- Tests need no audio or MIDI device, touch screen, pen or network beyond loopback. None is weakened or removed to pass.
- One build or suite at a time in a worktree: tests share the folder of plug-in fixtures, and load makes timing tests fail.
  One that fails under load must pass alone three times in a row.
- Nothing private in code, comments, tests or messages.

## Files that both sides had changed

Look here first when another branch is merged:
`skia-studio/src/{bridge,studio,workspace}.rs`,
`skia-studio/src/studio/{clip,command_tests,commands,controls,envelope,events,launch,midi,panels,roll,tools}.rs`,
`skia-studio/src/studio/{envelope/record,events/pointer,lanes/pointer}.rs`, `skia-studio/src/workspace/{roll,tools}.rs`.

Shared files that the fixes after the merge touched: `desktop/src/workstation.rs` (loop, signals),
`skia-studio/src/studio/{projects,clip,envelope,carried,lanes}.rs`, `skia-studio/src/studio/{lanes/frame,lanes/pointer,autoclips/pointer,carried/pointer,events/fingers}.rs`,
`skia-studio/src/workspace/{lanes,stretch,carried,roll,radial}.rs`, and most of `skia-studio/src/studio/touch/`.
