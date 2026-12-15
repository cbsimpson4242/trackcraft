# Optional DJ connections

The browser editor runs independently. These experimental helpers are Linux programs. Test using practice material. They never start automatically.

## Bring in four DeckCraft stems

Choose a completed stems folder containing vocals, melody, bass and drums in MP3, FLAC or WAV. Use Python 3 and FFmpeg.

    python3 bridge/stems.py /path/to/stems song.trackcraft --bpm 124

Open the resulting project in TrackCraft. The browser has a 256 MiB decoded-audio limit including all tracks, so start with short excerpts. For NI Stem files and Traktor NML cue markers see tools/README.md.

## Follow a clock

Use only one source at a time. Choose an unused file each time. The new file contains only timing metadata and remains on disk after you quit. Keep the clock running while the file is selected.

**Ableton Link.** Compile with a C++17 compiler, Ableton Link 3 headers and standalone Asio development headers. The optional helper is GPL-compatible source. No Link SDK, runtime or binary is bundled.

    bridge/build-link
    bridge/trackcraft-link --self-test
    TRACKCRAFT_CLOCK="$PWD/session-clock.json" python3 bridge/clock.py link

The last command joins the local Link session. The peer reads timing and never commits changes. Enable Link in the DJ application. Peer discovery across VM networking must be tested on the actual system. The helper writes only when peers are present.

**DeckCraft.** For versions supporting the DECKCRAFT_ENGINE override and the documented state and analysis events, run the following in a shell before starting the DJ application from that same shell.

    export TRACKCRAFT_CLOCK="$PWD/session-clock.json"
    export TRACKCRAFT_ENGINE=/path/to/original/deckcraft-engine
    export DECKCRAFT_ENGINE="$PWD/bridge/deck-engine"

The wrapper forwards commands to the original engine through inherited stdin, passes its output through and derives a beat from the playing leader's effective tempo and analyzed first beat. No audio, cue or track paths go to the clock file. This optional wrapper sits in the engine event path. Verify the paths, keep an independent launch method and test before using it during a set. The wrapper is separate from the browser. Closing TrackCraft should not terminate DeckCraft.

**In TrackCraft**, use Chromium and press Alt Shift L. Select the generated clock JSON. Press the same shortcut to disconnect. The follower can change project BPM and realign playback when the phase diverges. Audio edits are undoable. A stale signal disconnects automatically. Link uses four beats and DeckCraft uses a single beat. This is coarse synchronization with occasional seeks and possible interruptions. It does not stream audio, route headphones or synchronize track positions. A VM needs a separate audio route. Hardware, live controller behavior, network peer discovery and performance stability are unverified.
