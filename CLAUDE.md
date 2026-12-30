# TrackCraft: guide for coding agents

TrackCraft is a native Rust digital audio workstation for Linux (Linux is the only platform wanted). This file is the standing brief for every agent session in this repository. A task brief adds to it and never loosens it.

## Layout

- `skia-studio/` is the default editor: Rust, Skia (`skia-safe`, OpenGL) and SDL2. Its binary root is `desktop/src/workstation.rs`, which pulls in `skia-studio/src/{bridge,paint,studio,workspace}.rs` by `#[path]`, plus the shared `desktop/src/audio*` and `desktop/src/session*` modules.
- `desktop/` is the older "Classic" editor. It compiles the same `desktop/src/audio` and `desktop/src/session` modules, so both crates must keep compiling and passing.
- `native/` is the low-level engine library and command-line tool. `tools/` holds Python tools and their tests. `tests/plugins/` holds the C sources of the synthetic CLAP and VST3 plug-ins that the tests build. `bridge/` holds optional helpers.
- In-program help lives in `skia-studio/src/help/en/*.txt` and is part of the program. `docs/` and the READMEs lag the code; trust the code and the help texts. Do not edit `docs/`, the READMEs or version numbers unless the task says so.

## Build machine

In a cloud session the start hook (`.claude/hooks/session-start.sh`) sets the commit identity, installs the system packages and the Rust version of the merge gate, and prints what it found. If something is missing, install it yourself and say so in your report: `xvfb xauth xdotool ffmpeg libsdl2-dev libasound2-dev libgl-dev libegl-dev libgl1-mesa-dri libfontconfig1-dev libfreetype-dev fonts-dejavu-core ladspa-sdk pkg-config clang zip unzip gzip`, and Rust through rustup with `clippy`. Without `ffmpeg`, `zip`, `unzip` or `gzip` some tests pass without testing anything.

- The Rust version stands once, as `RUST_VERSION` in `.github/workflows/checks.yml`. Clippy of 1.97 and later has complaints about the current code, so a newer version needs those answered first. Never use another version for a check that you report without saying so.
- Not every cloud session can reach the usual address of the rustup installer. `https://static.rust-lang.org/rustup/dist/x86_64-unknown-linux-gnu/rustup-init` is the same program from the host that also serves the toolchains. Cargo's registry and the prebuilt Skia archive, which the build fetches by itself, can be reached.
- A cloud session has had 4 cores and 16 GB. There a cold release build of the Skia tests took 7 minutes and the Skia suite with ignored tests 43; the Classic suite built in 2 minutes and ran in 74, in one command.
- Start the long suites in the background with their output in a file outside the repository, and build nothing else while one runs.
- Cloud sessions run as root, so the program's audio threads are given real-time priority, which the machines of the merge gate do not give. Then `the_sound_is_the_same_wherever_plugins_run` and `a_crash_takes_along_what_shares_the_process_and_nothing_else` fail even alone: a waiting audio thread can keep a core from the plug-in process that it waits for. That is a fault of the program and stays open until it is fixed. To show that a failure is this one, run the test under `setpriv --inh-caps=-sys_nice --bounding-set=-sys_nice`, and report both results.
- `sixty_four_voices_render_faster_than_they_play` fails on some processors, here and in the merge gate, however quiet the machine is. The organ's key click decays into numbers that those processors are slow with. That is a fault of the program as well and stays open until it is fixed. Another machine may pass; that does not make it a fluke.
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
- Look at your work in the real program: run it under a private X display (`Xvfb`), drive it with `xdotool`, capture with FFmpeg's `x11grab`, and look at the screenshots at about 1440×900 and 1160×740, in two themes and at one interface scale other than 100%. Keep screenshots, exports and logs out of git.

## Merge gate

`.github/workflows/checks.yml` runs for pull requests, for pushes to `main` and to branches named `ci/**`, and by hand. A branch may be merged when its job `Merge gate` is green; that job needs all others but the one whose name says that it is known to fail.

- The gate runs the checks above with the same commands. A test that fails there is run alone three times on the same machine; the summary of the run names it. It is never skipped.
- The hosted machines have 4 cores and processors of more than one make, and the summary of the machine stands at the top of each job. The whole gate takes 45 to 60 minutes. The build cache saves less than a minute, since the program itself is most of every build.
- The Classic suite is split by test names in `tools/ci/classic_shards.json`. The last shard takes whatever no other one takes, so a new test needs no change there, and the gate fails unless the shards together ran every test exactly once. Split a shard when it gets much longer than the others.
- Every commit of a pull request needs the project's address as author and committer. A merge or an update of the branch made on the hosting site has another one and fails: rebase or merge in your own clone.
- Only actions published by the hosting site itself, no secrets, and read access alone.

## Engineering rules

- All interface drawing goes through Skia like the rest of the editor. Keep text and lines pixel-aligned with the helpers in `skia-studio/src/paint.rs`. Never write a raw `0xRRGGBB` in drawing code; add a named entry to `skia-studio/src/theme.rs`. An overlay must be drawn in every window layout, not only the main one.
- Every pointer action has a keyboard equivalent. Preserve accessibility, keyboard navigation and responsive input.
- The audio thread never allocates, locks or makes system calls. Engine output is bit-identical on 1, 2, 3, 4 and 8 render threads, and export equals live play.
- The program sounds the same, to the bit, on every machine. The last bit of the system's sine, power, logarithm and the like differs between machines, so code of `desktop/src/audio*`, `desktop/src/session*` and `native/src` never calls them: use `crate::audio::exact::Exact` (in `native`, `crate::exact::Exact`), whose methods have the same names with an `x` in front (`x.xsin()`, `f32::xexp2`). The same goes for interface code that works out a value which is saved or heard. `sqrt`, `floor`, `round`, `%` and `powi` are exact and stay as they are. The guard test `nothing_new_that_sounds_asks_the_system_for_its_maths` finds a call that slipped in; its list `LEFT` is only for what is shown and never heard, with the reason. `another_maths_library_changes_no_sound` plays the sounds under other maths libraries; the head of `desktop/src/audio/same_tests.rs` says how to compare two machines. Never change a result in `audio/exact`: projects depend on its bits, and `exact/tests.rs` pins them.
- Stored sounds (`kept.json`, `kept_players.json`, `sounds-before.json`, both `compat` files, the `*-mix.json` of the stages) are compared to the bit, with no tolerance for the machine. Record one again only when a deliberate change of the arithmetic moves nothing but the rounding: first measure how far every sound moves with `SAME_SOUNDS`, find out why wherever it is more than -100 dBFS, then write the files with `AGAIN=/path/to/folder cargo test --release sounds_again -- --ignored --nocapture` (it refuses a movement above -100 dBFS unless the sound is named in `MOVED`), copy over those that moved, and commit them together with the change and the measured difference. The settings in these files stay as they are, as they are what older projects hold. A sound that changes audibly is a mistake in the change, not a reason to record it again.
- A project that does not use a new feature saves byte-identically and sounds identical. Every existing fixture opens unchanged. New settings are marked `Spec.later` in `stored.rs`, and every later setting gets an automation lane. Do not invent a new project format mark; the marks in use are `TCSTUD01`, `02`, `03` and `05` (nothing writes `04`).
- The first edit of an old project moves its notes into clips; in tests compare against `Session::phrased()`.
- Tests need no audio or MIDI hardware and no network beyond loopback. No demo music or sample content. In tests that play several blocks at once, let the first block be heard before checking what was sent.
- Keys: register every new command. The registry's duplicate test and the test that no page takes a modulator-strip key must pass. While the computer-keyboard piano is on, all letters plus `;` and `'` belong to the piano on every page (a focused text field wins). Nearly every global, arranger and editor key is taken: give each new command a name in the command palette and an on-screen control, and assign keys only inside your own focused pages and editors. Never add or move a global key unless the task says so.
- Help: every device, module, modulator, command, control, setting and page needs a topic. A command has a `!` line, a page has a line in `skia-studio/src/studio/help/pages.rs`, a new key context inside the arranger goes into `help_within` in `help/focus.rs`, and the allow-list of things without help stays empty. Say "automation curve" (lanes and clips) or "drawn curve" (modulators, modules, the curve window), never just "curve".
- New pages go in `Inset` (`skia-studio/src/studio/windows.rs`) so each window remembers them. Controllable values go in `skia-studio/src/studio/control/places.rs`. Every new command is checked against `allowed` in `skia-studio/src/studio/control/net/host.rs`: nothing that opens, writes, deletes or loads files, and nothing that reconfigures hardware, is reachable from the network.
- A new device changes every randomly built test song; follow how the last added devices handled that and say what you did.
- Wrap-around ("Comes round") belongs to a modulation route, never to automation. A patch module with an unwired pitch input runs per voice.
- Put new code in new files where you can, keep edits to shared files (`session.rs`, `audio.rs`, `studio.rs`, `workspace.rs`, `workstation.rs`, `commands.rs`, `command_tests.rs`, `stage_tests.rs`, the kind lists) small and local, and do not reformat or reorder code you are not changing. Other branches are changing this program at the same time.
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
