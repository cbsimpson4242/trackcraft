# TrackCraft desktop DAW design

**Product decision:** build a standalone, offline Linux digital audio workstation. Ableton Live's clip performance and REAPER's multitrack recording, editing and routing are workflow benchmarks, not claims of feature parity. A musician must be able to start from an empty session, record, perform, edit, mix, recover and deliver a record without opening a browser, running a server or invoking a command-line tool.

**Status:** [0.3 desktop alpha](../desktop/README.md) implements the first native audio-editing workflow. The remaining design below describes the long-term target. The [0.2 browser preview](status.md) remains usable as a sketchpad and compatibility reference. The desktop release must not require Chromium, a WebView, Web Audio, browser storage, a network connection or an account. Wrapping the HTML in a desktop window does not meet this requirement.

**Workflow evidence:** the [DAW field study](daw-field-study.md) adds Bitwig as a benchmark for moving between composition and performance. Use its [arranged-fill reference](daw-field-study.md#a-reference-test-that-runs-today) to compare launcher behavior with the native renderer. The original reference uses prearranged placements. Alpha.2 adds a live launcher and an independent test comparing the heard mix with reopened performance edits. See the [desktop guide](../desktop/README.md#try-the-new-tools) for the current scope.

## Browser-free release test

Test the installed Linux package on a clean desktop with networking disabled, no browser installed, no project checkout and no development server. Start TrackCraft from the application menu, not a shell. Verify that the desktop entry starts the workstation executable and inspect the running processes and loaded libraries: the editor itself must use a native GUI toolkit, not Electron, a WebView, bundled Chromium or a hidden local web server. A native audio helper behind an HTML interface does not pass.

From that same window, create a session, import two tracks, record an overdub, edit and undo, mix, save, quit, reopen and export a WAV. Confirm the session and media survive restart as ordinary disk files without a browser profile. Keep the package identity, launch evidence, device details and audio comparison with the release results. Until this passes, label the browser build as a preview and the command-line engine as a component, not the desktop DAW.

## What runs where

| Owner | Responsibilities | Boundary |
| --- | --- | --- |
| Native desktop editor | Arrangement, session grid, mixer, piano roll, media browser, shortcuts, undo gestures, device setup, plugin windows and accessible controls. | Requests edits and displays confirmed state. No audio clock, audio buffers for playback or independent project truth. |
| Rust session core | Versioned project, media references, edits, undo/redo, snapshots, tempo and meter map, routing validation, transport requests, recording and recovery journal. | Single writer. Prepare changes off the audio thread. Persist acknowledged edits; distinguish applied from saved. |
| Rust audio engine | Device clock, transport position, sample-offset events, instruments, mixing, monitoring and meters. | One prepared processing graph for live playback, freeze, bounce, stems and master export. Offline rendering uses an independent instance at a fixed project revision, not another DSP implementation. |
| Media and storage workers | Read-ahead, decode, resampling preparation, analysis, waveform caches, recording writes, backups and encoding. | Bounded queues of complete frames. Never wait for the disk, decoder or UI in the audio callback. |
| Plugin helpers | Discovery, live effects and instruments, editor lifecycle, parameter and state recall, fault isolation. | Scan out of process. Bound live processing time and account for bridge latency. A hung plugin must not hang transport or discard a take. |

Start with a native desktop toolkit. Qualify Wayland/X11, keyboard focus, high-DPI drawing, accessibility and real plugin windows before committing to one. Reuse the alpha's **workflows and project data**, not its browser runtime. The engine must also run headlessly for tests and batch exports. Use typed in-process commands or private local IPC, not a public HTTP control service. Network sync and DJ integrations are optional adapters.

## Session and sound contracts

- **Editing:** give sources, placements, takes, notes, routes, devices and parameters stable IDs. Edits carry a target and expected revision. Validate a whole edit, reject stale or invalid requests without partial changes, and treat one drag as one undo step. Publish the applied revision and actual audio position back to the editor. Never replay an ambiguous record command after reconnect.
- **Time:** retain musical positions and absolute sample anchors separately. A tempo change moves beat-locked material without shifting time-locked recordings. Resolve events from the tempo map to integer sample frames, not accumulated UI timer ticks. Split blocks at loop, punch, tempo and launch boundaries. Flush stale prefetch and held notes on seek. Quantized scenes and the timeline use the same transport; define which owns each track and record the handoff as editable events.
- **Real time:** compile and allocate the graph off-thread. Swap at a block boundary, preserve compatible state, smooth audible parameter changes and retire old buffers off-thread. No allocation, blocking locks, file access, subprocess management, logging or UI calls in the callback. Count underruns, overruns and missed deadlines. Record a gap or stop the affected take visibly rather than silently shifting later audio.
- **Routing:** track and bus ports have explicit channel layouts. Support input monitoring, pre/post sends, returns, sidechains, groups, hardware sends, master and independent cue mixes. Reject instantaneous feedback. Align parallel paths using reported and measured delay, including plugin bridges. Show the latency of monitored paths. On output loss stop safely; never move private cue audio to main or resume automatically.
- **Projects:** store versioned session metadata, immutable source media, incremental takes, plugin state and recoverable edits on disk. Keep waveform caches disposable. Checkpoint with atomic replacement; retain the last good revision on a failed save. Journal committed recording extents while recording, not only on Stop. Recover to a new copy after a crash. Support missing-media relink, collect-and-save, templates and portable archives. Never overwrite an imported `TRKCRF01` file or silently flatten its MIDI, variations, automation or effects.
- **Export:** snapshot the graph, tempo map, device state and automation. Specify stem tap points, mute/solo policy, tails, sample rate, channel layout, dither and normalization. Compare deterministic mixes before encoding. Document tolerances or require a real-time print for nondeterministic plugins and external hardware. Never silently skip unsupported processing.

## Migration from the alpha

The [launcher](../trackcraft) opens `trackcraft-skia` by default and falls back to Classic (`trackcraft-desktop`) when only that editor is installed. The [desktop graph](../desktop/src/audio.rs) streams converted WAVs from a worker and shares block processing with the [Rust CLI](../native/src/main.rs). The CLI [render loop](../native/src/render.rs) opens files and decoders as voices become active; do **not** put that loop in a device callback. Its [JACK callback](../native/src/jack.rs) moves ring-buffer samples in one direction per client. The editor uses CPAL's ALSA backend and separate input/output streams, not the CLI or JACK. Physical full-duplex timing remains unverified.

Keep the editable document separate from the [resolved render model](../native/src/project.rs), which uses seconds, a single BPM and a limited insert list. Preserve the original project on import, report any unsupported feature by track and refuse a destructive conversion. Use the existing [room comparison](../tests/room.py) and [browser checks](../tests/check.mjs) as regression references, not as native release evidence.

## First implementation milestone: one working native session

1. **Implemented at the engine level:** the [Rust block mixer](../native/src/mixer.rs) and [frame transport](../native/src/transport.rs) back CLI play and render. [Simulated device tests](../native/tests/blocks.rs) cover gain, pan, mute, solo, read misses, seeks and mid-block loop wraps. A [two-track comparison](../native/tests/cli.rs) checks dry and filtered output against the CLI's reopened float export. This is not hardware verification.
2. **Editor implemented, device qualification open:** import, play, seek, edit, undo, save, quit, reopen and export without Chromium. Qualify physical ALSA, PipeWire and JACK separately. A stalled redraw must not interrupt playback.
3. Compare live graph output before the device against the reopened float export with identical input, settings, start state and tail policy. For a deterministic unity-gain fixture require matching sample positions, frame counts and samples. Repeat at different buffer sizes and report any numerical tolerance for other DSP. Reject unsupported inserts explicitly.
4. Stream four full-length stereo stems beyond the alpha's decoded-memory budget and export a timeline longer than ten minutes. Measure memory under repeated seeks; media buffers must stay within a declared budget as source duration grows. Keep current project import and CLI regression tests passing.

The [desktop tests](../desktop/src/audio/tests.rs) include a sample-exact comparison before the device clamp and after saving, reopening and exporting. Run `cargo test --release --locked --manifest-path desktop/Cargo.toml -- --include-ignored --nocapture` to include the four-track 601-second fixture with 200 seeks. Use a scratch filesystem with at least 2 GiB free. The application queues 4,096 stereo frames for playback and 96,000 for recording. Peak overview storage scales with duration; decoder and graphics memory are separate. This milestone tests the architecture, **not** DAW completeness.

## Full workstation acceptance

All items below are open desktop requirements. Verify them through the installed application, not just a library test, a command-line helper or a visible control.

| Workflow | Required demonstration |
| --- | --- |
| Record a band | Arm several inputs together, monitor through separate mixes, calibrate by physical loopback, count in, punch, loop takes and comp an overdub in time. Recover committed audio after a forced exit during recording. |
| Produce and perform | Play a live instrument; edit notes, velocity, expression, pedal and controller data. Warp audio, change tempo and meter, launch quantized clips and scenes, capture a performance, return to arrangement and edit it without losing source clips. |
| Edit a session | Group and ripple-edit multiple tracks, split and crossfade takes, slip-edit, audition media, navigate markers and alternate arrangements, undo and redo, save and reopen. Check all built-in alpha devices and instruments for migration differences. |
| Mix and automate | Route drums through a group, key a compressor from the kick, use parallel returns and a separate headphone mix. Verify impulse alignment, physical cue isolation, master metering and read/touch/latch/write automation after reopen. |
| Host plugins | Exercise live instrument and effect chains, UI, presets, parameter automation, multi-output routing, delay changes, state recall, freeze and thaw. Test CLAP, LV2 and VST3 separately. Kill or stall a helper; retain the session and offer recovery with the failed device disabled. |
| Deliver and exchange | Render ranges, full masters and aligned stems, with explicit tail and gain policies. Reimport and compare against the expected tap points. Verify MIDI and DAWproject interchange in another application and list losses. |
| Trust the installation | Install and start offline on a clean Linux desktop. Test disk-full, corrupt files, missing plugins and media, interface unplug/replug, restart and migration from the prior version. Preserve originals and recoverable takes. |

For each supported hardware profile, retain the build, device, driver, sample rate, buffer size, actual routing, fixture, measured round-trip latency, compensated overdub offset, peak memory and dropout counters. Require an hour of simultaneous playback, edits and recording on the target interface with no dropouts, missing frames or unintended rerouting. Cross-check with an independent capture. Simulated inputs, offline throughput and a backend that cannot report xruns are not proof of clean hardware playback.

DeckCraft stems, Traktor metadata, Link and controller integration extend these workflows. Test sync, clock loss and reconnect on real equipment separately. They must not be prerequisites for opening a project, making music or delivering a mix.
