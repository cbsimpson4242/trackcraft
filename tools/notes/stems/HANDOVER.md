# Stems: hand-over notes

Four items were asked for. All four are written and committed, and no half-done
work was kept out of the tree, so there is no patch file beside these notes.
What is missing is one complete run of the editor's suite on the last commit.

Commits, oldest first, on top of `06dd65a0`:

| Commit | What |
| --- | --- |
| `f2c7a0ee` | Item 1, splitting |
| `6c1e6553` | Item 2, stem types |
| `5c7ea2ad` | Items 1 and 2: reasons in the palette, names in narrow headers, tidying |
| `a686c466` | Item 4, stems view and trims |
| `ca73d8e7` | Item 3, export by stem type |
| `24453e45` | One test expects the new words of a warning |

Item 3 comes after item 4 because it uses `audio::trim`.

## 1. Split a clip of audio into stems: done

Two, four or five parts, three qualities, a queue, progress on the clip, cancel,
resuming after a file was reopened, and a program of the user's own as an
alternative. One undo step.

Files: `desktop/src/session/stems.rs` and `desktop/src/session/stems/`,
`skia-studio/src/studio/stems.rs`, `skia-studio/src/workspace/stems.rs`.

How it separates, in this order:

1. A long window parts what holds on from what does not, with medians along time
   and along frequency (`masks.rs`). The bass is the lowest strong row of
   harmonics in what holds on, followed from step to step (`bass.rs`).
2. A short window takes the hits out of the remainder, and what is low there,
   which is the body of a drum.
3. The voice is a row of overtones with a pitch that is never still, in the
   middle between the sides (`voice.rs`). Its consonants are taken from the
   noise around it.
4. The rest is the source minus the others.

Fast makes one round, Normal two and Careful three. Later rounds look at the
source without the voice of the round before.

Rules:

- Stems are rounded to steps of 24 bits, and the rest is the difference. So they
  add up to the source to the sample. This is true of the recording. Clips that
  are stretched are stretched again part by part, and only come close.
- Every stretch of 12 seconds is worked out from the source alone, so neither
  the number of threads nor the length changes the result or the memory needed.
- All windows and bands come from `Sizes::of(rate, quality)` in `spectrum.rs`.
  Nothing else knows a rate.
- The folder takes over devices, fader, pan and sends of the source. If it
  cannot (older devices, modulators, some curves), each new track gets a copy.
- The queue is in the file as `stems.waiting`. Opening such a file starts those
  splits again from the beginning. If the clips are gone, nothing happens.
- The user's program is run as `program SOURCE FOLDER drums bass voice rest`. It
  is off unless a path is typed. It has 120 seconds plus 30 for each second of
  audio, its files are checked for rate and length, and its group of processes
  is ended with the split. Its parts need not add up. Network control cannot
  reach any command that begins with `stems.`.

Measured, in an optimized build, on made-up mixes only. Nobody has listened to
any of it, and real recordings are harder than these. The table is the share of
the energy of a source that arrives in its own stem, and in brackets the level
of the stem against what is wrong with it.

| Full mix | Drums | Bass | Voice | Chords in the rest |
| --- | --- | --- | --- | --- |
| Fast, wide | 60 % (6.4 dB) | 74 % (10.0) | 49 % (6.6) | 48 % (5.1) |
| Normal, wide | 57 % (7.0) | 80 % (10.6) | 59 % (6.9) | 61 % (5.9) |
| Careful, wide | 61 % (7.3) | 81 % (10.8) | 63 % (7.0) | 61 % (6.0) |
| Fast, mono | 59 % (6.5) | 76 % (10.3) | 59 % (5.1) | 47 % (4.2) |
| Normal, mono | 57 % (7.0) | 80 % (10.8) | 70 % (4.9) | 53 % (4.3) |
| Careful, mono | 61 % (7.2) | 81 % (11.0) | 76 % (5.0) | 53 % (4.3) |

In mono about a fifth of the chords goes into the voice. The program says so
after such a split. Lower bounds for all of this are in
`desktop/src/session/stems/tests.rs`.

| Quality | One minute of audio | Memory | Ten minutes |
| --- | --- | --- | --- |
| Fast | 6.3 s | 432 MiB | 44 s, 450 MiB |
| Normal | 10.2 s | 553 MiB | not measured |
| Careful | 26.3 s | 1081 MiB | not measured |

These times were taken while other builds ran on the same machine.

## 2. Stem types: done

An optional mark `stem` on tracks, folders and buses. Files:
`desktop/src/session/stemtypes.rs`, `skia-studio/src/studio/stemtypes.rs`.

- The type of a strip is its own mark, or that of the nearest marked folder
  around it, or that of the bus it plays into.
- A sign of two letters stands in track headers and on mixer strips: bright for
  a mark of its own, dim for one from outside. In a narrow header the sign of
  the selected track gives way to its name. The inspector has the type.
- Marking is an edit of the song, so it is refused during a performance: with
  the type a strip takes on the trim of that type.
- The comment at the top of `stemtypes.rs` still says that marks change nothing
  about the sound. That is true only while the type has no trim.

## 3. Export by stem type: done

Files: `desktop/src/audio/typed.rs`, `skia-studio/src/studio/mastering.rs`.

- The rule for shared effects is that of stems of single tracks: a bus that
  others send to is a channel of its own. It goes whole into the file of the
  type of that bus, or into the file "Without a type".
- A bus on the way to the master that several types play through is there once
  for each of them, with the same devices. Copies count as buses, and a clear
  error says so if there are too many.
- With only linear devices on those shared buses, the files add up to the mix.
  `typed::linear` lists the devices that are said to be linear, and a test holds
  each of them to it. A new device is taken as not linear until it is added.
- The page says "Not exactly" beforehand and names the device. The mix is
  rendered in the same pass, and the measured difference is told afterwards, so
  a limiter that has nothing to do is found to add up after all.
- No normalizing, as with stems of tracks.

## 4. Stems view in the mixer: done

Files: `desktop/src/audio/trim.rs`, `skia-studio/src/studio/stemview.rs`,
`skia-studio/src/workspace/stemview.rs`.

- A trim is a gain of its own behind the fader of every member. It never writes
  to a fader or a curve of a member. What is heard is the member's level, from
  its fader or its lane, times the trim.
- It is applied in one place, `Node::play` in `desktop/src/audio/routing.rs`, to
  what a strip has behind its fader, and at the time that is right for a strip
  that is late. The code that combines curves is untouched. Sends ahead of the
  fader do not have the trim.
- Members are those of `Session::members`. A bus that others of its type already
  play into is none, or they would be turned down twice.
- It is the parameter `Param::Trim(Type)` of the project, with a lane, on the
  scale of a fader up to +6 dB, with 0 dB in the middle.
- A bounce leaves out the trim of the type that the new track will have, because
  it still plays through that one. Other trims are printed.
- A project with a type always gets a router. A test holds its sound to that of
  the plain way, bit for bit.
- Strips of types come after the usual ones in `Mixer::strips`. The list `order`
  decides what is drawn. The switch is `Layout.stems`, kept for each window.
- Meters have room for 64 types.

## Format of projects

No new mark. All new fields are optional and left out while unused: `stem` on
tracks, folders and buses, `stems.waiting`, and `trims` of the master. A project
without them is saved byte for byte as before. An older build refuses a project
that has them, because it does not accept unknown fields. It does not misread
it. `Layout.stems` is an optional field of the settings of the program, by the
same rule.

## New commands, controls, settings and pages

No keys were assigned. `F` in the mixer (`mixer.fold`) also opens a stem type.

- `stems.split`, `stems.cancel`: split what is selected; stop splits.
- `stem.drums`, `.bass`, `.voice`, `.melody`, `.harmony`, `.effects`, `.other`:
  mark what is selected. `stem.none` takes the mark away, `stem.name` asks for
  one.
- `stem.select`, `.solo`, `.mute`, `.disarm`, `.color`: do that to everything of
  the type of what is selected.
- `stem.trim-up`, `.trim-down`, `.trim-reset`: move the trim of that type.
- `view.stems`: change over between the two views of the mixer.
- `file.export-types`: write one file for each stem type.
- Bounce page, card "Stems": Split into stems, Parts, Split quality, Split with,
  Cancel split. The three settings are kept with those of the program.
- Export page, card "By stem type": One file per type, Adds up to the mix.
- Inspector: row "Stem type". Mixer: button "Stems" on the master strip.
- Places for controllers: `stem.drums` to `stem.other`, the trims.
- Help: `guide.stems`, `guide.stem-types`, `guide.stems-view`, and additions to
  the Bounce, Export and Mixer pages.

## Shared files that were edited

Under `desktop/src/`: `audio.rs`, `audio/automation.rs`, `audio/levels.rs`,
`audio/master.rs`, `audio/routing.rs`, `session.rs`, `session/bounce.rs`,
`session/elastic.rs`, `session/folders.rs`, `session/interchange/song.rs`,
`session/preset/content.rs`.

Under `skia-studio/src/`: `studio.rs`, `workspace.rs`, `help/en/pages.txt`,
`help/en/sound.txt`, `help/en/start.txt`, `workspace/comment.rs`,
`workspace/mixer.rs`, `workspace/rows.rs`, and in `studio/`: `bounce.rs`,
`browser/take.rs`, `commands.rs`, `comment.rs`, `control/net/host.rs`,
`control/places.rs`, `control/reach.rs`, `controls.rs`, `cue.rs`, `edit.rs`,
`entry.rs`, `help/focus.rs`, `inspector.rs`, `lanes.rs`, `layout.rs`,
`manners.rs`, `mastering.rs`, `mixer.rs`, `panels.rs`, `projects.rs`, `rest.rs`,
`saving.rs`, `windows.rs`.

Existing tests that were changed, both because the page has more controls:

- `the_page_keeps_its_settings_and_explains_itself` in `studio/bounce/tests.rs`:
  22 controls in place of 17.
- `settings_stay_in_range_and_follow_the_song` in `studio/mastering.rs`: 23
  controls in place of 21, a sixth card, and 23 as the first number that is out
  of range.

## Checks

| Check | Commit | Result |
| --- | --- | --- |
| Classic suite, debug | `ca73d8e7` | 1,657 passed, 0 failed, 27 ignored |
| `native` suite, release | `ca73d8e7` | 27 passed |
| Python tests of the tools | `ca73d8e7` | 25 passed |
| Clippy for `skia-studio`, release, all targets | `ca73d8e7` | clean |
| Editor's suite, release, with the ignored tests | before `5c7ea2ad` | 2,653 passed, 4 failed |
| The same | `ca73d8e7` | stopped after 112 passed, 0 failed |
| Tests of these four items, help, layout, registry | `ca73d8e7` | 102 passed, 1 failed |
| Four tests that had failed, by name | `24453e45` | see below |

- The Classic suite met a time limit after 1,211 tests. The other 446 ran by
  exact name in a second command. Two of the 27 ignored tests are new. They
  take minutes unless optimized, and run in the release suite of the editor.
- `24453e45` changes one line of one test and nothing else. It was not put
  through clippy or the other suites.
- The complete run of the editor's suite was on a tree with all four items that
  was not committed yet. Changes since then: the reasons in the palette for
  `stems.split`, `file.export-types` and the marks, the words of two messages,
  the place of the "Stems" button, the names on strips of types, and the sign in
  narrow headers.
- Its four failures: `the_page_keeps_its_settings_and_explains_itself` (the
  count of controls) and `reasons_agree_with_what_the_actions_do` (reasons that
  were missing) are fixed and pass on `24453e45`.
  `another_latency_under_a_corrected_clock_neither_clicks_nor_moves_the_count`
  is known to depend on the load. It passed alone three times in a row there.
- The fourth is open:
  `the_sync_page_says_what_each_port_is_sent_and_which_one_leads` in
  `studio/control/tests.rs` fails about every second time, also alone: 13 of 25
  runs on that tree, and 7 of 20 on `24453e45`. It plays blocks faster than real
  time and wants a start message (`0xfa`). A sender that first looks at the
  clock after some blocks sends the position and "go on" instead, and another
  test in that file allows for just that. None of the code for stems touches
  this, so it is probably older, but it was not run on `06dd65a0` to make sure.
- The one failure among the tests of the four items was
  `files_of_stem_types_say_whether_they_add_up`, which expected the old words of
  a warning. It passes on `24453e45`.
- The program was looked at under a private display at 1440×900 and 1160×740, in
  all three themes and at 100 and 150 percent: a split with its progress, its
  folder, signs, the stems view, a trim moved with the pointer and its lane, the
  export page with its warning, and the help.

## Open

- Run the whole suite of the editor on the last commit.
- Find out about the test of the Sync page named above.
- Let somebody listen to splits of real recordings, and to a trim in motion.
