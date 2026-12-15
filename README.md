# TrackCraft

A first playable, offline loop workstation for Linux. The editor and Web Audio engine run in a desktop browser. No server, accounts, network downloads or package installations are needed if Chromium is already installed.

## Play the first session

Open TrackCraft.html in Chromium, or extract the source archive and run `./trackcraft` from the TrackCraft folder for a dedicated window. Opening `index.html` directly also works. Use desktop-sized windows. Start at low speaker volume.

1. Press Space to play or pause **Night Ferry**, an original eight-track demo synthesized locally. Home seeks to the beginning. Stop clears launcher overrides.
2. Select Bass and change the filter cutoff while it plays. Compare the bypassed device. Switch to Mix and adjust pan, mute, solo and level. Inserts are shared with Arrange.
3. For your own music choose New, then import or drop one or more files. Start with PCM WAV. Other formats depend on the browser decoder. Each file creates a track. Change the start and repeat count to build an arrangement. Set tempo before importing if you know the source tempo.
4. Save downloads a self-contained .trackcraft project with its source audio. Open restores that project. Check the download completed before closing. Browser downloads do not overwrite the original file automatically. There is no autosave.
5. Export downloads a 48 kHz, stereo, 16-bit PCM WAV of one pass through the arrangement from beat zero. Leave headroom to avoid clipping. Effects tails end at the arrangement boundary. Preview audio and temporary launcher choices are excluded.

## Limits of the first build

- One source per track, up to 48 tracks. Use a duplicate for another placement. The arrangement ends at the longest placement. Loop repeats the entire arrangement.
- Imported mono/stereo clips from 25 ms to 10 minutes. Allow 256 MiB total decoded audio. Export is capped at 10 minutes. Long files and many clips need more memory. Use shorter loops for the best results.
- The importer reads tempo hints such as 128bpm in filenames. Without a hint it snaps clips within 4.5 percent of a power-of-two beat length (1 to 64) at the current tempo. Other clips keep their natural duration at the import tempo. This is a duration estimate, not beat analysis. Tempo changes use resampling, so pitch changes too.
- Tracks may briefly interrupt playback when changing the arrangement or inserting/removing devices. This is a creative preview, not a live-performance release. It uses the browser's normal stereo output. Hardware latency and routing have not been verified.
- No plugin host, microphone recording, undo history, MIDI editing, DeckCraft bridge, Ableton Link or VM audio routing yet. Local audio stays in memory until you save or export.

## Development

The source uses classic scripts so files can open without a web server. engine.js owns audio, playback, session data and file formats. ui.js and style.css implement the views. Run `python3 package.py` to create dist/TrackCraft.html and the source ZIP. Run `node tests/check.mjs` and `node tests/check.mjs dist/TrackCraft.html` with Node 22+ and Chromium. Set CHROMIUM to a different browser executable if needed. Tests use an isolated temporary profile and a muted browser.

This initial release is offered under GPL-3.0-or-later. See LICENSE. The demo is synthesized by the included code. No commercial recordings, third-party samples or proprietary DAW assets are bundled. You retain your rights in your own music.

## Editing shortcuts

- Drag a clip horizontally to move it by beat. Hold Alt for quarter-beat increments. Drag its right edge to change repeat count.
- Click the timeline ruler to seek. The Import button uses the playhead rounded to a beat. Files dropped on the timeline use the drop position.
- Drag a knob vertically. Hold Shift for fine control, use the wheel or arrow keys, or double-click to reset it. Double-click a volume or pan control to reset it.
- Launcher starts an individual track loop on the next beat while playing. Back to Arrangement returns all tracks to their programmed positions. The Launcher is a performance override, not a second set of stored scenes.
- The Project Samples list contains the current tracks' source material. Audition plays the raw sample through your normal output, not a separate headphone channel. Stop ends the audition.

## Verification scope

The Chromium checks exercise transport, launching, sample import, mixer gain, pan, mute, solo, filter response, bypass, export, corrupt-file handling, and sample-by-sample save/reload parity. For a quick audio check on a new system, play the demo, solo Kick, pan hard left then right, reset pan and solo, and compare the first eight bars with the WAV export. The portable release uses the same code as the source folder.
