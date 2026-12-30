# Handover: start page, templates, closed projects, export depth

Branch `fleet/tc-r27-start`, from `06dd65a`. The last commit with code is `ce56b73b`.

`item6-tags-aac-alac.patch` in this folder applies to commit `ce56b73b`
(`git apply tools/notes/start-page/item6-tags-aac-alac.patch`, from the root of the
repository). It was left out because it adds two formats, which changes the order that
the existing test `formats_explain_their_limits_and_give_choices_back` expects, and
because the export page has no quality setting for AAC yet.

The patch compiles in `skia-studio`, `desktop` and `native`. No test was run with it.
Known to need:

- `skia-studio/src/studio/mastering.rs`: a fourth entry in `quality` for AAC, also in
  `lossy()`, and the format order in the test named above (two formats were added at
  the end of `Format::ALL`).
- `desktop/src/audio/mastering.rs`: `packed()` in place of `lossy()` in `analyze`.
- `render`, `write` and the stems still call `Printer::new`. Tags go in through
  `Printer::tagged`.

No full suite, clippy, final release build, Python or native test run, or look at
screenshots was done on this branch. Items 1 to 5 passed their own tests in filtered
debug runs before each commit. `bed1b819` was never compiled by itself.

## Item by item

1. **Start page: done** (`43dcabe3`). Background scan and cache, search, sort, pin,
   remove, open folder, finding a moved project, template cards and recovery copies.
2. **Templates: done** (`b4bca29e`, on the shared code of `bed1b819`). Name,
   description, tags, the drawn track list, duplicate, trash and restore, the template
   new projects start from, and the choice of what to keep.
3. **Default per kind of track: done** (`b4bca29e`). Instrument track, audio track,
   folder and bus. Every existing action that adds a track uses the default, and one
   command adds a plain track.
4. **Parts of a closed project: done** (`7fa4e0d6`). Tracks, folders, buses, scenes and
   clips, preview, dragging, the missing-bus dialog and first-format files. Tests compare
   the rendered samples and check that the source file is unchanged.
5. **Track presets with content: done** (`05c61c3d`). The save form asks about clips,
   automation and, for a folder, the tracks in it.
6. **Export depth: started.**
   - On the branch, not connected to the export page (`ce56b73b`): the naming scheme
     with clash detection (`desktop/src/audio/mastering/names.rs`) and the ranges by
     marker (`desktop/src/audio/mastering/ranges.rs`). Their five tests pass.
   - In the patch: tags, AAC and ALAC.
   - Missing: the export page itself (naming preview, tags form, range choice), a
     quality setting for AAC, passing tags through `render` and the stems export, album
     and year fields, help, the stand-in encoder test, tag read-back, the check on 1 and
     8 threads, and the armed start of master recording (not assessed).
7. **Small faults: not started.** The nesting text of `page.sound` (the code allows 16,
   see `DEEP` in `desktop/src/audio/sound/nest.rs`), a help topic for the import of set
   files (`desktop/src/session/interchange/als.rs`), and the comment on whole-number
   tempos near the top of `desktop/src/session/interchange/song.rs`.

## The encoder

- **How it is found:** the existing lossy formats look for `ffmpeg` (or
  `TRACKCRAFT_FFMPEG`), then read the output of `ffmpeg -encoders`. A format is refused
  with a reason when its encoder is missing.
- **How it is called:** audio is piped in as 32-bit float. The finished file is decoded
  again to measure it. See `native/src/media.rs`.
- **The patch** uses the same path. ALAC samples are rounded and dithered in the program
  first.
- **Tags in the patch:** WAV, AIFF, FLAC, Ogg, Opus and MP3 take title, artist, album,
  year, comment, tempo and key. AAC and ALAC files take all but the key, with the tempo
  as a whole number.

## Rules a successor must know

- **Media:** audio lives inside the project file, so what is brought in is written with
  the next save. The source file is only read.
- **Missing buses:** a bus of the same name is used. Otherwise each missing bus is
  offered, or one switch covers all when there are more than eight. A track taken out of
  its folder counts the folder's bus as missing.
- **Trash:** deleted templates and defaults move to a trash folder inside the templates
  folder, and only the user empties it.
- **What is kept:** templates and defaults always keep devices and routing. Clips, audio
  and automation are by choice. Channel numbers, port names and plug-in paths are left
  out, and ports are found again by the user's own names.
- **Preset format:** a track preset with content is format 3, which earlier builds refuse
  with a message. A plain one stays format 1. Only the audio that clips play goes along,
  and takes stay behind.
- **Previews** never start plug-ins, last up to 30 seconds and refuse files over 400 MB.
- **Export names (planned):** empty fields drop their dash, `{take}` is the first number
  free for all files, and clashes are meant to refuse the export. The stem field exists,
  but nothing fills it yet.

## New commands, controls and pages

- **Pages:** Start page, Templates page, and the view inside a project in the browser.
- **Global commands, without keys:** `go.start`, `go.templates`, `track.new`,
  `track.new-instrument`, `track.new-audio`, `track.new-folder`, `track.new-bus`,
  `track.new-plain`, `track.save-default`.
- **Browser:** `browse.inside` (Alt+I) and an "Inside" button on project rows.
- **Start page:** `start.*` for open, close, search, pin, find, folder, inside, remove,
  restore, sort, rescan, add folder, templates and moving about.
- **Templates page:** `stock.*` for use, describe, duplicate, choose as base, delete,
  restore, empty trash, save and moving about.
- **Settings:** Start page, Project folders, Fewer folders.
- **Form for a track preset:** Clips, Automation, Tracks in it.
- **Network control:** tests check that it is refused a sample of the new file commands,
  not every one.

## Shared files edited

- `desktop/src/session.rs`, `desktop/src/workstation.rs`, `desktop/src/audio/mastering.rs`
- `desktop/src/session/`: `preset.rs`, `preset/content.rs`, `preset/ports.rs`,
  `preset/rig.rs`, `sequence.rs`, `transfer.rs`
- `skia-studio/src/`: `bridge.rs`, `studio.rs`, `workspace.rs`
- `skia-studio/src/studio/`: `browser.rs`, `browser/hear.rs`, `browser/keep.rs`,
  `browser/take.rs`, `commands.rs`, `control/net/host.rs`, `controls.rs`, `entry.rs`,
  `help.rs`, `help/focus.rs`, `help/hints.rs`, `help/pages.rs`, `midi.rs`, `palette.rs`,
  `panels.rs`, `patch.rs`, `projects.rs`, `record.rs`, `routing.rs`, `settings.rs`,
  `tracks.rs`, `windows.rs`, `wires.rs`
- `skia-studio/src/workspace/`: `browser.rs`, `rows.rs`, `tabs.rs`
- `skia-studio/src/help/en/`: `browser.txt`, `pages.txt`
- Tests with additions only: `desktop/src/session/preset/tests.rs`, and in
  `skia-studio/src/studio/`: `browser/tests.rs`, `control/net/tests.rs`,
  `help/text_tests.rs`, `shell_tests.rs`

Not touched: `audio.rs`, `stage_tests.rs`, `command_tests.rs` and the export page. Other
work changes the export page at the same time, so expect to merge there.
