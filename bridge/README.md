# Optional DJ connections

The browser editor runs independently. These experimental helpers are Linux programs. Test using practice material. They never start automatically.

## Bring in four DeckCraft stems

Choose a completed stems folder containing vocals, melody, bass and drums in MP3, FLAC or WAV. Use Python 3 and FFmpeg.

    python3 bridge/stems.py /path/to/stems song.trackcraft --bpm 124

Open the resulting project in TrackCraft. The browser has a 256 MiB decoded-audio limit including all tracks, so start with short excerpts. For single files that hold four stems, and for cue markers in NML files, see tools/README.md.

## Follow a clock

Use only one source at a time. Choose an unused file each time. The new file contains only timing metadata and remains on disk after you quit. Keep the clock running while the file is selected.

**The shared beat of a local network.** Many music programs can join one beat over the local network under the name Link. The helper for that is optional. Compile it with a C++17 compiler, version 3 of the headers that `bridge/link.cpp` includes, and the development headers of the network library that they need, in the form that stands alone. The helper is GPL-compatible source. None of those headers, no library and no compiled program is bundled.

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

To import only a section of four long stems add `--start 32 --duration 90` to the stems command. Times are in seconds. To reduce decoded memory use add `--rate 32000`. This resamples the audio and limits high frequencies.

## Make a practice set from a playlist of a DJ library

Use an exported NML and a folder of local copies. This works across machines with different drive letters. The helper uses filenames, rejects ambiguous or missing files, preserves playlist order, reads the first nonnegative grid point and the stored BPM, and trims to whole bars. Check the grids first. It assumes steady 4/4. The generated JSON contains relative file paths. Keep it private with your media.

    python3 tools/dj.py nml-crates collection.nml
    python3 bridge/setlist.py collection.nml Sets/Warmup /path/to/music practice.json --bpm 124 --overlap 8
    ./trackcraft-native render practice.json -o practice.wav --normalize-lufs -16 --true-peak

Use `--allow-zero` only for tracks whose first beat starts at zero when grid data is missing. Overlap is in bars. The native mixer can also play the JSON directly. It uses FFmpeg and needs Rubber Band for tempo changes. This is a fixed sequence for rehearsal. The editor opens .trackcraft files, while the native tool reads these playlists.
