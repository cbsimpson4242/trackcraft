# Hand-over: note tools

Four pieces of work: a histogram for a selection, a step generator, strum
patterns, and humanize that can play early. The start was commit `06dd65a`.
Work was stopped early on request, before the full suites and before the
finished program was looked at in a window.

Nobody has listened to any of this.

## Where it stands

| Item | Code | Own tests | Full suites, looked at in a window |
| --- | --- | --- | --- |
| 1. Histogram for a selection | complete | pass | not done |
| 2. Step generator ("Step rows") | complete | pass | not done |
| 3. Strum patterns | complete | pass | not done |
| 4. Humanize that may be early | complete | pass | not done |

Commits, oldest first:

1. "Show and shape how the values of a selection are spread": item 1 alone.
2. "Work in progress: step generator, strum patterns and early humanize":
   items 2 to 4. They share the settings, the page and the wait of note
   effects, so they are one commit. It is marked as work in progress because
   the checks below are missing, not because a part is known to be absent.
3. "Tidy new tests as clippy asks".
4. "Work in progress: hand-over notes": this folder.

No half-done work was kept out of the tree, so there is no patch file here.

## Checks that ran, and those that did not

`b42e640` is item 1, `039b0a4` items 2 to 4, and `b035849` tidies a few tests. All
test runs were filtered. Most ran on the sources shortly before they were
committed, in a build without optimisation, so times in them mean nothing.

| Check | State it ran on | Result |
| --- | --- | --- |
| `cargo check --locked`, both crates | `b42e640` | passes, nothing new reported |
| `cargo check --locked`, both crates | `039b0a4` | passes, nothing new reported |
| `cargo clippy --locked --all-targets` of the Skia crate, debug profile, without `-D warnings` | `b035849` | nothing in new files; 16 older places are reported by this newer clippy |
| 36 tests: the engine of rows, strokes and early notes, the Steps page, the value table of the histogram | `b035849` | 36 pass |
| 157 tests: all of the note effects' engine with old behaviour bit for bit, curves and modulators on note effects, presets, and a topic for every spot on every page | `b035849` | 157 pass |
| 67 tests: the Steps page, all of the histogram, all page tests of note effects, keys of the modulator strip | sources of `039b0a4` | 67 pass |
| 262 tests: rows, strums and early notes on 1, 2, 3, 4 and 8 threads, export against live play, memory, histogram, help texts, all command tests | shortly before `039b0a4` | 259 pass, 3 failed, 1 ignored |
| 226 tests: also the inspector, all help tests and network control | before that | 219 pass, 7 failed |
| 283 tests of the Classic crate: note effects, old behaviour bit for bit, presets | before that | 277 pass, 5 failed, 1 ignored |

Every test that failed in one of these runs passed in a later one, in the Skia
crate. After the 262 tests only the controls of the Steps page were put into
other groups, and the tests of pages, controls and help topics passed after
that. The Classic crate has not run its tests since its five failures were
mended; it compiles the same engine code, which passes in the Skia crate.

The two known faults of the starting commit on the build machine were left
alone.

Not done, in the order to do it:

1. The five checks on the last commit: the Skia crate in release with ignored
   tests, clippy in release with `-D warnings`, the Classic crate, `native`,
   and `tools/tests`. `native` and `tools` were not changed.
2. The program in a window at 1440 by 900 and 1160 by 740, in two themes and at
   another scale: the inspector in the middle of a drag with the preview in the
   piano roll, the generator with rows of other lengths while it plays, the row
   of strokes, and humanize with its early amount. So far only pictures made by
   tests were looked at: the generator and the strum, in the dark theme alone,
   at both sizes. They looked right, but the controls of the generator have been
   put into other groups since. The histogram and the picture of humanize
   have been seen by nobody.
3. Times for 200,000 notes in a release build. The test asks for less than
   150 ms for the first step and 5 ms for each one after it, and allows twenty
   times that in a debug build. Only debug builds have run it.
4. `reasons_agree_with_what_the_actions_do` and
   `every_control_is_described_and_every_description_is_used` in release.
5. Format check of the new files with `rustfmt` on each one. Shared files were
   not reformatted on purpose.

## Item 1: histogram for a selection

### What it does

With two or more notes, audio events or clips selected, the inspector shows a
histogram for each value they carry. Notes: velocity, release velocity, gain,
pan, timbre, pressure, chance, length, start offset from the grid. Events and
clips: gain, pan, pitch, formants and fades; clips of notes have no pitch.

### Rules

- With `c` the average of the old values, each value `v` becomes
  `c + shift + (v - c) * width + chaos * r`. `r` lies between -1 and 1 and
  depends only on the seed and on the place in the selection.
- Everything counts from the values at the beginning of the change, so going
  back to the start gives exactly the old values.
- If the farthest value would pass a limit, all values on that side of the new
  centre are drawn together evenly until it fits. Order is kept.
- The centre itself stops at the limit. Values below it then keep their
  distances from it, those above it become equal to it.
- Gain and pressure of a note with a curve count at its highest point and keep
  their shape. Pan and timbre count at the beginning and move as a whole.
- Offset lies within half a grid step. Two notes of one key never fall on the
  same start: the second one stays where it is. Length ends with the clip.
- The change stays open while the keys turn it. Any other action keeps it as one
  undo step first (`spread_yields` in `commands/spread.rs`). Esc gives it up.
- Pitch and formants of audio are rendered only when the change is kept.
- Controller scripts may use `spread.*` except `spread.type`. They may not use
  `values.*`, because those open a dialog.

### Files

- `desktop/src/session/spread.rs`: the arithmetic, on plain numbers.
- `desktop/src/session/events/spread.rs`: the same for events and clips.
- `skia-studio/src/studio/roll/spread.rs`: values of notes and the preview.
- `skia-studio/src/studio/inspector/spread.rs`, `spread_tests.rs`: the rows.
- `skia-studio/src/studio/commands/spread.rs`: commands.
- `skia-studio/src/workspace/inspector/spread.rs`: drawing.

### Two things changed on the way

- The view of all clips of a track now takes edits of up to 65,536 notes, which
  is what a track holds. It refused more than one clip holds before.
- The help looked up the wrong row of the inspector when that was scrolled.

## Item 2: step generator

### What it does

A note effect, "Step rows", with eight rows of 1 to 64 steps. A row has a key of
its own or follows held keys (all, lowest, highest, latest, moved by so many
semitones), and its own rate, direction, swing, seed, channel and mute. A step is
on or off and has velocity, chance, repeats, length and tie.

### Rules

- Step `k` of a row begins at `k * rate`, later by the swing if `k` is odd. The
  count starts at the beginning of the song, at the first key, or at every key.
- A tied step lasts up to the next one, and through it if that one is on.
- Repeats share the time of the step. Chance is a hash of the seed and `k`, so
  it is the same in every pass, on every thread and in an export.
- Rows end when the last key is let go, unless Hold is on. "All the time" plays
  from the beginning of a clip to its end without any key. Under live keys it
  still needs one.
- "Into the key" moves notes to the nearest one of the project's key.
- "Write to a clip" makes a clip of what comes out of the effect, from the bar at
  the playhead on. It replaces what the track has there and turns the effect and
  those before it off, so that nothing plays twice. Without a clip it acts as if
  C4 were held. It is refused inside of a container.
- A chain with this effect has four times the usual room for events in a block
  (`rows::room`), so that eight full rows under many keys take no memory.
- Steps have parameter addresses from 1024 on (`rows::address`), so every value
  of every step can have a curve or a modulator.
- `places.rs` has no place for a grid of steps in a note effect. Controller pads
  therefore reach steps through their parameters, and scripts may use `rows.*`.

### Files

- `desktop/src/session/notefx/rows.rs`, `rows_tests.rs`: the engine.
- `desktop/src/session/notefx/written.rs`, `written_tests.rs`: writing a clip,
  and `Probe`, which tells the page where the play heads are.
- `desktop/src/audio/rows_tests.rs`: threads, export, live play, memory.
- `skia-studio/src/studio/notefx/rows.rs`, `rows_tests.rs`: the page.
- `skia-studio/src/studio/commands/rows.rs`: commands.
- `skia-studio/src/workspace/notefx/rows.rs`: drawing, for strokes as well.

## Item 3: strum patterns

### What it does

The strum effect can go on in a pattern of up to 32 strokes while a chord is
held. A stroke goes down, up, is muted or rests, and has velocity, speed and
strings (all, upper, lower). Ten patterns are built in. A pattern is part of the
device, so it is stored with a chain in its slots and in the library. Nothing
new was needed for that; a test that saves one from the page is still missing.

### Rules

- Every held key is a string. It rings until it is struck again, damped or let
  go. Down starts with the lowest one, up with the highest.
- A muted stroke lasts at most 40 ms and half a step, has 45% of the level, and
  damps everything. A rest lets everything ring.
- Upper and lower are the two halves. The one in the middle belongs to both.
- Strokes count from the song or from the first key. A chord that comes up to 24
  ticks late still gets its stroke, and a finger that is late joins it.
- Without a pattern the old code runs, bit for bit. The new code runs only when
  the pattern is on or something moves that switch (`strokes::may`). Notes then
  keep their length while the pattern is off, as in the old code.
- Changing a stroke on the page turns the pattern on.
- Strokes have parameter addresses from 8192 on.

### Files

- `desktop/src/session/notefx/strokes.rs`, `strokes_tests.rs`: the engine.
- `desktop/src/audio/strum_tests.rs`: threads, export, live play and memory,
  for strums and for early notes.
- The page, the commands and the drawing are those of item 2.

## Item 4: humanize that may be early

### Rules

- A note lands evenly spread between "May be early" before its time and "Timing"
  after it, always in the same place for the same seed.
- The device waits as long as "May be early" says, counted at the fastest tempo
  of the clip. A song makes its notes that much ahead, so nothing is late. Only
  live keys wait.
- Milliseconds stay milliseconds across a change of the tempo.
- No note begins before its clip does.
- At zero the old code runs, nothing waits and nothing more is written down.
- "Timing shape" sets timing, velocity and earliness together: Rushed (4 ms, 8,
  18 ms), Laid back (26 ms, 8, 0 ms), Loose (16 ms, 14, 16 ms).

### Files

- `desktop/src/session/notefx/early.rs`, `early_tests.rs`: the engine.
- `skia-studio/src/workspace/notefx/early.rs`: the picture.

## How old projects stay the same

- `Kind::first()` says how many settings a device always writes. Humanize has
  four and strum two; the ones behind them came later. `Device::trim()` drops
  them again while they are at rest, and the editor calls it on every edit.
- So `values` can be shorter than the list of settings. Use `get`, `with` or
  `put`. Writing to `values[i]` for a later setting would panic.
- Rows and strokes are left out of the file while they are empty.
- No format mark was added. A project with none of this is written as before.
- `notefx/same_tests.rs` compares the old effects bit for bit. It was not
  changed and passes.

## New names

- Device: "Step rows" (`Kind::Rows`, the last one in `Kind::ALL`, now 30).
- Settings of humanize: "May be early". Settings of strum: "Pattern", "Strokes",
  "Stroke rate", "Stroke swing", "Pattern start".
- Settings of step rows: "Start", "Plays", "Hold", "Into the key", "Velocity",
  "Length", "Seed", and for each of eight rows "mute", "plays", "key",
  "moved by", "steps", "rate", "direction", "swing", "seed", "channel".
- Help topics: `panel.histograms`, `page.step-rows`, `notefx.Rows`. Topics made
  longer: `panel.inspector`, `page.notefx`, `notefx.Strum`, `notefx.Humanize`.
- Key contexts: `Spread` (a histogram) and `Rows` (the steps).
- Controls of the Steps page: "Row", "Value", "Mute row", "Randomize row",
  "Shift row", "Row channel", "Plays", "Key" or "Moved by", "Steps", "Rate",
  "Direction", "Swing", "Row seed", "Start", "Rows play", "Hold",
  "Into the key", "Bars to write", "Write to a clip". For a strum: "Pattern",
  "Use pattern", "Strokes", "Stroke rate", "Swing", "Start", "Time per note",
  "Without pattern". On the page of devices: "Timing shape".

| Command | Key in its own editor | What it does |
| --- | --- | --- |
| `spread.up`, `spread.down` | Right, Left | Move the centre |
| `spread.wider`, `spread.closer` | Shift+Right, Shift+Left | Widen or narrow |
| `spread.wilder`, `spread.calmer` | Ctrl+Right, Ctrl+Left | More or less chaos |
| `spread.type` | Enter | Type all three numbers |
| `spread.reseed` | N | Take the next seed |
| `spread.drop` | Esc | Give the change up |
| `values.centre`, `values.spread`, `values.chaos` | none | Ask for one number, from anywhere |
| `values.histograms` | none | Show or hide the histograms |
| `rows.right`, `rows.left`, `rows.down`, `rows.up` | arrows | Go to another step or row |
| `rows.first`, `rows.last` | Home, End | Go to the ends of the row |
| `rows.toggle` | Space | Step on or off, or the next kind of stroke |
| `rows.raise`, `rows.lower` | Alt+Up, Alt+Down | Change the value on the page |
| `rows.raise-fine`, `rows.lower-fine` | Alt+Right, Alt+Left | The same by one |
| `rows.value`, `rows.value-back` | Page Down, Page Up | Show another value |
| `rows.tie`, `rows.mute` | T, M | Tie the step, mute the row |
| `rows.later`, `rows.earlier` | full stop, comma | Shift the row by one step |
| `rows.random`, `rows.clear` | R, Delete | Randomize or empty the row |
| `rows.leave` | Esc | Give the keys to the controls |
| `rows.open` | none | Open the steps, from anywhere |
| `rows.write` | none | Write what is heard to a clip |

## Randomly built test songs

They choose from `Kind::ALL`, so the new device takes part by itself and the
songs of a given seed are others than before. Nothing else was done about it.
The songs compare an engine with itself, so no stored numbers changed. The full
run of these songs is still missing.

One test puts every kind into one chain and one more patch behind them. That is
31 of the 32 a chain may hold: with two more kinds from elsewhere it will no
longer fit.

## Existing tests that were changed

- `preset/tests.rs`, `every_note_effect_comes_back_with_every_setting`: it wrote
  to `values[k]`, which later settings do not have yet. It uses `with` now.
- `notefx/moving_tests.rs`, `addresses_reach_every_setting_and_step`: it counts
  the addresses of a generator's steps as well.
- `notefx/more_tests.rs`: `more::wait` takes the length of a millisecond now.
- `command_tests.rs`: the new context is in the list of the modulator-strip test,
  and the described-controls test also looks at the two new pages.
- `control/net/tests.rs`: new commands in the lists of what is allowed and not.

## Shared files that were edited

Item 1: `desktop/src/session.rs`, `session/events.rs`, `session/events/edit.rs`;
in `skia-studio/src/studio/`: `inspector.rs`, `roll.rs`, `roll/feel.rs`,
`events.rs`, `entry.rs`, `panels.rs`, `arrange.rs`, `commands.rs`,
`clips/sheet.rs`, `control/net/host.rs`, `control/net/tests.rs`,
`help/pages.rs`, `help/focus.rs`; and `skia-studio/src/workspace/inspector.rs`,
`skia-studio/src/help/en/pages.txt`.

Items 2 to 4: `desktop/src/audio.rs`, `audio/automation.rs` (`note_ahead`),
`session/notefx.rs`, `session/notefx/more.rs`, `moving.rs`, `nest.rs`,
`pass.rs`, `receive.rs`; `skia-studio/src/bridge.rs`, `studio.rs`,
`workspace.rs`, `workspace/notefx.rs`; in `skia-studio/src/studio/`:
`notefx.rs`, `midi.rs`, `envelope.rs`, `panels.rs`, `commands.rs`,
`command_tests.rs`, `controls.rs`, `control/net/host.rs`,
`control/net/tests.rs`, `help/focus.rs`, `help/hints.rs`, `help/pages.rs`; and
`skia-studio/src/help/en/notefx.txt`, `editors.txt`.

`inspector.rs` and `notefx.rs` were edited only where new parts are called.
`places.rs`, `stored.rs`, `roll/tools.rs` and `stage_tests.rs` were not touched.
