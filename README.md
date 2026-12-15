# TrackCraft

A Linux loop workstation in development. Arrange audio, build MIDI patterns and mix in a self-contained desktop browser editor. A companion Rust command-line engine handles disk-streamed sets, file conversion and device I/O. These are separate playback paths. The standard desktop launcher runs the Web Audio editor.

## Start

Open the portable TrackCraft.html in a current desktop Chromium, or extract the source ZIP and run `./trackcraft` inside the TrackCraft folder. Opening index.html directly also works. If an extractor strips executable bits, run `sh trackcraft`. Use a desktop window and start at low speaker volume. The editor makes no network requests.

Optional Linux installation with `sh install-linux` copies the editor into the current user's application data folder and adds a menu entry and SVG icon. This requires no root access. Keep the source folder for the optional command-line tools. No installer runs automatically.

## First session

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
    RUSTFLAGS="--remap-path-prefix=$HOME=/build" cargo build --release --manifest-path native/Cargo.toml --locked

Automated editor tests run with an isolated, muted Chromium profile and generated microphone input. The browser test produces a short song and a portable session in ARTIFACTS. Native device and DJ network checks require real systems.

## License

Original TrackCraft code, SVG and included demo synthesis are GPL-3.0-or-later. See LICENSE. No third-party plugin binaries, commercial samples, proprietary DAW assets, FFmpeg or Link SDK are bundled. Optional third-party programs and build dependencies have their own terms. See [dependency notes](docs/dependencies.md). The application does not claim rights to your music.

## Linux bundle

The x86-64 archive also includes a command-line executable. Run `./trackcraft-native doctor` inside its extracted folder to check optional dependencies. The bundled editor and the optional native tool have different effect support. Render sessions with extended insert devices in the editor.

To produce this archive from a Linux x86-64 release build, run

    TRACKCRAFT_NATIVE=native/target/release/trackcraft-native python3 package.py

For a reproducible musical example, run `mkdir -p dist/song && SONG=dist/song node tests/check.mjs engine`. The script generates the 96-bar version of Night Ferry, saves the session and renders a 24-bit mix using the editor.
