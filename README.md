# TrackCraft

TrackCraft is being designed as a standalone, offline Linux digital audio workstation for recording, editing, clip performance and mixing. The [desktop DAW design and acceptance tests](docs/native-daw.md) define the target: a native editor and a shared Rust engine for playback, recording and export, with no browser dependency.

**Linux desktop alpha 0.3.0-alpha.4:** [Launch and first session](desktop/README.md). The native editor handles multitrack audio, waveform editing, beat-quantized performance capture, punch placement, swing and four synth voices, device chains, modulation, stem export, group ducking, recovery copies, self-contained `.tcs` sessions and WAV export. It uses Rust, eframe and CPAL, not a browser. Use test projects: real interface timing, long-running recording, live plugins, advanced routing and native MIDI editing are not qualified or complete.

## Start the native editor

Mark the x86-64 AppImage executable and open it, or run `./trackcraft` in the extracted Linux binary bundle. Select **File → Load demo**, then press **Space** at low volume. **Ctrl+I** imports audio. Use **Ctrl+S** to save and **Ctrl+E** to export. Set your Linux default input and output to support 48 kHz PCM. See the [desktop guide](desktop/README.md) for limitations and recovery.

From source, install current stable Rust, a linker, pkg-config and ALSA development headers, then run `cargo build --locked --release --manifest-path desktop/Cargo.toml` and `./trackcraft`. Optional `sh install-linux` installs the native executable and menu entry for the current user. No root access or server required.

## Start the 0.2 browser preview

Open TrackCraft.html or index.html directly in a current desktop Chromium. The browser preview is a separate compatibility tool for `.trackcraft` projects. Export audio stems to transfer sound to the native editor; this does not transfer editable devices, MIDI or arrangements.

### First session in the browser preview

1. Press Space to hear **Night Ferry**. The original eight-track demo is synthesized locally. Select Bass and change the filter cutoff. Switch to Mix to balance the channels. Select an insert to bypass it. The bottom chain belongs to the same channel in both views.
2. Select New and drag a loop onto the timeline. Drop another on the same lane to place two clips on a single track. A drop in empty space creates a new track. Use WAV to start. Other formats depend on installed browser decoders.
3. Move clips, drag a right edge to change repeats, select a clip and use its settings for pitch, trim and fades. Set the source BPM manually if automatic analysis guesses the wrong pulse. Turn on stretch to retain pitch while changing tempo. Use the full project or a chosen range as a loop.
4. Add a synth, drums or a sampler. Edit a pattern in the piano roll. For the sampler select an audio clip before adding the instrument. The sampler maps the source root to MIDI 60. MIDI input and microphone capture require browser and hardware permissions.
5. Save downloads a self-contained .trackcraft project including audio, patterns and arrangements. Open restores a saved copy. Make sure the download completed before closing. Autosave stores the two latest recovery copies in IndexedDB when supported. It is local to that browser and origin. Keep manual backups.
6. Export WAV renders the timeline with effects and volume automation. Use the range for a selection and stems for a ZIP of aligned tracks. The browser includes master gain on individual stems, renders all tracks regardless of mute or solo in stems mode and stops at the range boundary. Peak normalizing individual stems changes their balance.

See [the user guide](docs/guide.md) for editing shortcuts and limits, [native audio](native/README.md) for the Rust CLI, [DJ connections](bridge/README.md) for Link and DeckCraft, [file exchange and plugins](tools/README.md) for optional tools, and [release status](docs/status.md) for remaining work. Try experimental features on copies of sessions.

## Build and test

Use Python 3 for packaging, Node 22+ and Chromium for automated editor checks, and Rust with Cargo for the native engine. Tests of file conversion use FFmpeg and ffprobe. A C compiler is needed for the synthetic plugin fixtures. Set CHROMIUM to override the Chromium executable.

    python3 package.py
    mkdir -p dist/qa
    node tests/check.mjs
    ARTIFACTS=dist/qa node tests/check.mjs dist/TrackCraft.html
    ARTIFACTS=dist/qa python3 tests/bridge.py
    python3 -m unittest discover -s tools/tests -v
    cargo test --manifest-path native/Cargo.toml --locked
    cargo test --manifest-path desktop/Cargo.toml --locked
    RUSTFLAGS="--remap-path-prefix=$HOME=/build" cargo build --release --manifest-path desktop/Cargo.toml --locked
    RUSTFLAGS="--remap-path-prefix=$HOME=/build" cargo build --release --manifest-path native/Cargo.toml --locked

Automated editor tests run with an isolated, muted Chromium profile and generated microphone input. The browser test produces a short song and a portable session in ARTIFACTS. Native device and DJ network checks require real systems.

## License

Original TrackCraft code, SVG and included demo synthesis are GPL-3.0-or-later. See LICENSE. No third-party plugin binaries, commercial samples, proprietary DAW assets, FFmpeg or Link SDK are bundled. Optional third-party programs and build dependencies have their own terms. See [dependency notes](docs/dependencies.md). The application does not claim rights to your music.

## Linux bundle

The x86-64 archive also includes a command-line executable. Run `./trackcraft-native doctor` inside its extracted folder to check optional dependencies. The CLI does not open `.tcs`; use the desktop editor to export those sessions. Use the browser preview to render `.trackcraft` projects with devices unsupported by the CLI.

To produce this archive after both Linux x86-64 release builds above, run

    TRACKCRAFT_NATIVE=native/target/release/trackcraft-native python3 package.py

For a reproducible musical example, run `mkdir -p dist/song && SONG=dist/song node tests/check.mjs engine`. The script generates the 96-bar version of Night Ferry, saves the session and renders a 24-bit mix using the editor.
