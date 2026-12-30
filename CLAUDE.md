# TrackCraft: guide for coding agents

TrackCraft is a native Rust digital audio workstation for Linux (Linux is the only platform wanted). This file is the standing brief for every agent session in this repository. A task brief adds to it and never loosens it.

## Layout

- `skia-studio/` is the default editor: Rust, Skia (`skia-safe`, OpenGL) and SDL2. Its binary root is `desktop/src/workstation.rs`, which pulls in `skia-studio/src/{bridge,paint,studio,workspace}.rs` by `#[path]`, plus the shared `desktop/src/audio*` and `desktop/src/session*` modules.
- `desktop/` is the older "Classic" editor. It compiles the same `desktop/src/audio` and `desktop/src/session` modules, so both crates must keep compiling and passing.
- `native/` is the low-level engine library and command-line tool. `tools/` holds Python tools and their tests. `tests/plugins/` holds the C sources of the synthetic CLAP and VST3 plug-ins that the tests build. `bridge/` holds optional helpers.
- In-program help lives in `skia-studio/src/help/en/*.txt` and is part of the program. `docs/` and the READMEs lag the code; trust the code and the help texts. Do not edit `docs/`, the READMEs or version numbers unless the task says so.

## Build machine

In a cloud session the start hook (`.claude/hooks/session-start.sh`) sets the commit identity, installs the system packages and the Rust version of the merge gate, and prints what it found. If something is missing, install it yourself and say so in your report: `xvfb xauth xdotool ffmpeg libsdl2-dev libasound2-dev libgl-dev libegl-dev libgl1-mesa-dri libfontconfig1-dev libfreetype-dev fonts-dejavu-core ladspa-sdk pkg-config clang zip unzip gzip dbus`, and Rust through rustup with `clippy`. Without `ffmpeg`, `zip`, `unzip` or `gzip` some tests pass without testing anything. Without `dbus` the tests of the screen reader support fail, since they start a private message bus.

- The Rust version stands once, as `RUST_VERSION` in `.github/workflows/checks.yml`. Clippy of 1.97 and later has complaints about the current code, so a newer version needs those answered first. Never use another version for a check that you report without saying so.
- Not every cloud session can reach the usual address of the rustup installer. `https://static.rust-lang.org/rustup/dist/x86_64-unknown-linux-gnu/rustup-init` is the same program from the host that also serves the toolchains. Cargo's registry and the prebuilt Skia archive, which the build fetches by itself, can be reached.
- A cloud session has had 4 cores and 16 GB. There a cold release build of the Skia tests took 7 minutes and the Skia suite with ignored tests 43; the Classic suite built in 2 minutes and ran in 74, in one command.
- Start the long suites in the background with their output in a file outside the repository, and build nothing else while one runs.
- Cloud sessions run as root, so the program's audio threads are given real-time priority, which the machines of the merge gate do not give. Tests of how the mix waits for plug-ins play both ways where they can; one that prints `NOT RUN: the real-time part of ...` had no right to that priority. To run a test the way the gate does, put `setpriv --inh-caps=-sys_nice --bounding-set=-sys_nice` before the command. A change to how threads wait for each other needs both, and `taskset -c 0,1` as well.
- Many processors, here and in the merge gate, take dozens of times as long for numbers below the normal range. So whatever decays or glides to nothing has to rest at exactly zero long before, far below hearing and at a place that does not depend on the length of a block: use `flush`, `Decay::rest` or `Cell::rest`. The tests in `desktop/src/audio/tail_tests.rs` let every instrument, effect, patch module and modulator ring out and fail where one does not come to rest; they run in optimized builds only. `sixty_four_voices_render_faster_than_they_play` failed on some processors until the organ kept to this. If it fails alone on a quiet machine now, that is a new fault of the program.
- Newer versions of cargo put test programs and build output into other folders below `target/`. Take the path from cargo's output instead of guessing it.

Builds use `--locked`. Never add a crate dependency and never change a `Cargo.lock`.

## Checks

Run these one at a time, never two suites at once and never one suite split into parallel parts (the plug-in fixture folder is shared, and load makes the timing tests fail):

```
xvfb-run -a cargo test --locked --release --manifest-path skia-studio/Cargo.toml -- --include-ignored --nocapture --test-threads=2
cargo clippy --locked --release --manifest-path skia-studio/Cargo.toml --all-targets -- -D warnings
xvfb-run -a cargo test --locked --manifest-path desktop/Cargo.toml -- --test-threads=2
cargo test --locked --release --manifest-path native/Cargo.toml
python3 -m unittest discover -s tools/tests
```

- The Classic suite (`desktop/`) is slow in a debug build. It may be run as two commands, one with the test filter `audio::` and one with `--skip audio::`; add the counts.
- Use a test-name filter while iterating. Run every suite in full on your final commit and report pass, fail and ignored counts with the commit they ran on. If you could not run something, say so plainly; never report a check you did not run.
- `python3 tools/ci/retry_alone.py -- cargo test ... -- ...` runs a suite as given and then every failed test alone, three times, and says whether that makes it pass.
- A few wall-clock tests fail now and then on a loaded machine (controller learn, control surface, playback priming, drawing speed, plug-in crash and latency tests, export cancel, some save and undo time limits). If one fails, show that it passes alone three times in a row. Never loosen a time limit or a tolerance, and never weaken or delete a test to get green. Where an existing test describes behaviour that is now deliberately different, change it and list it with the reason.
- Look at your work in the real program: run it under a private X display (`Xvfb`), drive it with `xdotool`, capture with FFmpeg's `x11grab`, and look at the screenshots at about 1440×900 and 1160×740, in two themes and at one interface scale other than 100%. For Wayland use a headless compositor with XWayland in the same way. Keep screenshots, exports and logs out of git.

## Merge gate

`.github/workflows/checks.yml` runs for pull requests, for pushes to `main` and to branches named `ci/**`, and by hand. A branch may be merged when its job `Merge gate` is green; that job needs all others.

- The gate runs the checks above with the same commands. A test that fails there is run alone three times on the same machine; the summary of the run names it. It is never skipped.
- The hosted machines have 4 cores and processors of more than one make, and the summary of the machine stands at the top of each job. The whole gate takes 45 to 60 minutes. The build cache saves less than a minute, since the program itself is most of every build.
- The Classic suite is split by test names in `tools/ci/classic_shards.json`. The last shard takes whatever no other one takes, so a new test needs no change there, and the gate fails unless the shards together ran every test exactly once. Split a shard when it gets much longer than the others.
- Every commit of a pull request needs the project's address as author and committer. A merge or an update of the branch made on the hosting site has another one and fails: rebase or merge in your own clone.
- Only actions published by the hosting site itself, no secrets, and read access alone.

## Engineering rules

- All interface drawing goes through Skia like the rest of the editor. Keep text and lines pixel-aligned with the helpers in `skia-studio/src/paint.rs`. Never write a raw `0xRRGGBB` in drawing code; add a named entry to `skia-studio/src/theme.rs`. An overlay must be drawn in every window layout, not only the main one.
- Every pointer action has a keyboard equivalent. Preserve accessibility, keyboard navigation and responsive input.
- The audio thread never allocates, locks or makes system calls. Engine output is bit-identical on 1, 2, 3, 4 and 8 render threads, and export equals live play.
- A project that does not use a new feature saves byte-identically and sounds identical. Every existing fixture opens unchanged. New settings are marked `Spec.later` in `stored.rs`, and every later setting gets an automation lane. Do not invent a new project format mark; the marks in use are `TCSTUD01`, `02`, `03` and `05` (nothing writes `04`).
- The first edit of an old project moves its notes into clips; in tests compare against `Session::phrased()`.
- Tests need no audio or MIDI hardware and no network beyond loopback. No demo music or sample content. In tests that play several blocks at once, let the first block be heard before checking what was sent.
- Everything that has the focus or can be clicked is told to screen readers, see `skia-studio/src/studio/access/`. A new kind of control or a new part of a page needs a role and a name in `names.rs`, a list or an item of its own drawing goes into `things.rs`, and the tests in `access/tests.rs` that walk the registry and the pages must pass. The tree is made on the main thread, and only while something listens.
- Keys: register every new command. The registry's duplicate test and the test that no page takes a modulator-strip key must pass. While the computer-keyboard piano is on, all letters plus `;` and `'` belong to the piano on every page (a focused text field wins). Nearly every global, arranger and editor key is taken: give each new command a name in the command palette and an on-screen control, and assign keys only inside your own focused pages and editors. Never add or move a global key unless the task says so.
- Help: every device, module, modulator, command, control, setting and page needs a topic. A command has a `!` line, a page has a line in `skia-studio/src/studio/help/pages.rs`, a new key context inside the arranger goes into `help_within` in `help/focus.rs`, and the allow-list of things without help stays empty. Say "automation curve" (lanes and clips), "drawn curve" (modulators, modules, the curve window) or "event curve" (carried by a note or an audio event), never just "curve".
- Digits belong to the editors' tools: 4 to 8 choose one, 9 uses it. Each window keeps its own tools, in its shell and in its display profile. Tools do not work in the curve window or the patch editor.
- Fingers and pens: a contact belongs to the pane that it came down in (`touch/panes.rs`). A new page needs a class for its parts in `touch/aim.rs`, a view in `touch/views.rs` if it scrolls, a ring in `touch/ring.rs` if it has things to choose, and a place in the size test (`touch/sizes.rs`: nine millimetres at 1160×740).
- New pages go in `Inset` (`skia-studio/src/studio/windows.rs`) so each window remembers them. Controllable values go in `skia-studio/src/studio/control/places.rs`. Every new command is checked against `allowed` in `skia-studio/src/studio/control/net/host.rs`: nothing that opens, writes, deletes or loads files, and nothing that reconfigures hardware, is reachable from the network.
- A new device changes every randomly built test song; follow how the last added devices handled that and say what you did.
- A project or preset holds the name of a kind (device, module, modulator, instrument), never its place in a list. A new kind may stand anywhere in its list, but no name is ever changed or used again, and settings are only added at the end.
- A MIDI port has one source of clock ticks and one of start, stop, continue and song position. The program comes first where the Sync page sends that to the port, nobody sends to a port that leads the program, then the first MIDI clock device in project order, and for start and stop that clock if it sends them, else the first song device that does. The others write their messages and the port gets none of them (`skia-studio/src/studio/clocks.rs`). Whoever gives a port up stops the gear before the next one starts it.
- Nothing on the network chooses a connector or port, or lets a silent one sound: `skia-studio/src/studio/control/net/gear.rs` compares what a message reaches before and after. New ways to reach hardware go into `Reached` and `connector` there.
- The hardware modules of a patch (hardware in and out, voltage in and out, pitch CV in and out) run once for all voices.
- With hardware bound, a graph is made with a reserve of latency (`SPARE` in `desktop/src/audio/io/bay.rs`), so a plug-in that gets later while the song plays does not move what is sent outside. State that has to go on sounding in a new graph is handed over in `Rack::take_over`.
- Parts of the Audio page are kept per window as `Inset::Audio(Face)`. The plain name "Audio" stays the device part, as older layouts have it.
- Wrap-around ("Comes round") belongs to a modulation route, never to automation. A patch module with an unwired pitch input runs per voice.
- The program runs on Wayland and on X11 (`skia-studio/src/display/`, `screens.rs`). Whatever a window does has to work on both, or has a line under "Limited here" on the Display system page (`traits` in `display/mod.rs`) and in `page.display-system` of the help. `TRACKCRAFT_DISPLAY=x11` or `wayland` chooses one for a run. Apart from the window of a plug-in (`plugins/window.rs`), do not call X11 or Wayland from anywhere else. Activating the graphics context of a window already allocates its next picture. On Wayland a window must not change its size between that and showing the picture, or the compositor ends the program at every scale between whole ones.
- Displays differ in scale, and 125% and 150% are as usual as 100%. Whatever is moved on the canvas moves by whole pixels (`d.py`, or `below` in `workspace.rs`). A new page, list or overlay gets a line in `SHOWN` of `windows_sharp_tests.rs`, which looks for soft edges in every window layout.
- A text field draws its caret with `d.caret`, which is also where an input method opens. A knob that goes by how far the pointer moves belongs into `turning`, and a canvas that scrolls smoothly into `wheel_smooth`, both in `display_page.rs`.
- Editors of plug-ins are opened by `Window::open` in `plugins/window.rs` alone. On Wayland a plug-in's own window for that comes first, then the framed one through XWayland. Only the framed one has rules for sizes, a remembered size and keys that come back.
- The trim of a stem type is a setting of the project (`Param::Trim`) with an automation lane of its own. It is a gain behind the fader of each member and is never written into a member's fader, lane or clip. A mark of a type alone changes nothing that is heard.
- The export by stem type says beforehand when its files cannot add up to the mix. Every new device and modulator is decided in `linear` and `uneven` of `desktop/src/audio/typed.rs`, also with its own choices and with what is nested inside of it.
- A split hands over everything that a track has: lanes, what is switched off or put away, clip automation curves, routes, loops and links. Whatever a track learns to hold is added to `desktop/src/session/stems/place.rs`.
- Random test songs carry stem types, trims and routes around the ends through `desktop/src/audio/graph_tests/marks.rs`, which draws from dice of its own so that the rest of each song stays as it was.
- Limits: a project has at most 4,096 tracks, 1,024 buses, 4,096 groups and 64 sends on a channel (`MAX_TRACKS` and `MAX_GROUPS` in `session.rs`, `MAX_BUSES` and `MAX_SENDS` in `audio/routing.rs`). Use these constants and never a number of your own. What does not fit is refused with a message that names the limit, never cut silently, and a length read from a file is checked before memory is taken for it. Memory for tracks and buses is taken away from the audio thread for what the project has, not for the most it could have. A limit named in the help is compared with the program in `help/number_tests.rs`; add yours there. `size_tests.rs`, in the engine and in the editor, builds, plays, saves and draws 1,000 tracks with 200 buses and 32 sends: what is done for every track must not search all tracks again.
- Automation combines in one order: the absolute curve (a clip's own replaces the track's), then the multiplying one, then the adding one, then the ends of the setting, then modulation. Event curves count as modulation and never come round. A route starts from where all of them leave the setting. The tempo has no relative curves.
- `Param::Over` (a relative curve) is always the outermost address, around `Param::Within` (a place in a container). Use `base`, `under`, `past`, `split` and `inmost` of `Param` instead of taking addresses apart by hand.
- A curve of a setting always holds what is heard; the automation clips of a lane lie beside it in the shelf. Change curves through `automation::store` and `edit_blocks`, so that both stay in step.
- Project marks: `05` for later stretch modes, a mode for new clips, operators or curves on events, curves on notes, relative curves or lanes, and automation clips; else `03` for clips with events; else `02` for clips with notes of their own; else `01`. Everything else that is new needs no mark, because every part of an edit list refuses words that it does not know: give each new stored type `deny_unknown_fields`.
- Put new code in new files where you can, keep edits to shared files (`session.rs`, `audio.rs`, `studio.rs`, `workspace.rs`, `workstation.rs`, `commands.rs`, `command_tests.rs`, `stage_tests.rs`, the kind lists) small and local, and do not reformat or reorder code you are not changing. Other branches are changing this program at the same time.
- A note effect or module saved before it got more settings has fewer `values` than settings. Read and write them with `get`, `with` and `put`, never `values[i]`, and call `trim()` on whatever loads or builds a device, or an old project no longer saves as it was.
- The number of note effects in a chain grows with the kinds (`MAX_DEVICES`), and a test compares it with the number in the help. A new kind that says nothing until it is filled in gets something to play in `effect()` in `automation/tests/effects.rs`, and its own data is shaken in `audio/graph_tests/steps.rs`.
- An effect that can strike many notes in one block counts in `Plan::crowd()`, which sizes the lists that the audio thread fills. A control that is there only for some effects gets its reason in `notefx_missing`, or the command palette leads nowhere.
- A note effect that plays early reports it as latency. No note begins before its clip does, nor before the round of a loop that it belongs to.
- What a page remembers (its chosen row, a drag) belongs to its window: trade it in `windows.rs` with the page. A gesture that shows a preview also keeps hints away (`busy` in `help/hints.rs`).
- The rate of the engine is `session::RATE`, and every other constant for it is defined by that one. `session/rate_tests.rs` fails where the number is written out again. A new list of rates of files or devices gets a line in its `KNOWN`.
- Several devices as one: `desktop/src/audio/io/joint.rs` has the parts, `joint/line.rs` follows the clock of each and `joint/deck.rs` turns them into one stream. The first part gives the clock, the others are resampled. The error that is promised, what happens when a part runs dry or goes away, and the latency of each are held by `joint/tests.rs`, which plays stand-in devices that drift.
- What the user says about a port (its name, hidden, favourite, carries voltage) is kept under the identity of the device (`io/identity.rs`), never under its number or its place. Every chooser of an input or output takes its list from `port_choice`, `port_singles` or `input_choice` in `studio/wires.rs`. A hidden port that is in use stays in the list of what uses it.
- The check of the system (`io/checkup.rs`, `studio/wires/check.rs`) only reads. What it reads comes through the trait `Look`, so each line has a test in both states. It finds the audio threads by their names: `playback` and `mix N`. Give a new audio thread a name and tell `mixes` in `check.rs` about it.
- The sound of the metronome belongs to the program and is kept with how one listens, not in a project. It is worked out from the frames since the beat alone. No mix, stem or take has it; `file.export-click` writes a file of the beats alone.
- Do not stub or fake behaviour. If something cannot be finished, leave the code working and say exactly what is open.

## Commits, branches and privacy

- Commit as `Desktop Development <trackcraft@users.noreply.github.com>` (author and committer). The start hook sets this in cloud sessions; check `git config user.email` before your first commit. Never commit with a personal name or email address.
- Work on the branch the task names, push only that branch, and never push to `main`, force-push, or merge on the hosting site. The maintainers merge after the checks pass.
- Clear plain-English commit messages, one or more commits per item, each one building.
- This repository is public. Nothing private goes into code, comments, tests, fixtures, help texts, commit messages, branch names, pull requests or issues: no personal names or email addresses, no home-directory paths, no machine names, hostnames, IP addresses (loopback is fine) or addresses of private services, no credentials or keys, no screenshots or logs from a real machine. Use generic paths such as `/path/to/project`.
- No names of other companies' products or of operating-system distributions in the program, its help, code, tests or commit messages. Name every feature in your own words.
- Original code only, under GPL-3.0-or-later with the SPDX line the other files carry. Do not copy code, text, presets, sounds or artwork from other products.

## Final report

Say in plain English: the branch and commit hashes; item by item what is done and verified, done but unverified, started, or not started; the rules you settled; new commands, controls, settings and pages with one true line each; every existing test you changed and why; the exact check commands with counts and the commit they ran on; every edit to the shared files named above; limits and open items (nothing has been tried on real audio hardware or by ear unless you did so: say so).
