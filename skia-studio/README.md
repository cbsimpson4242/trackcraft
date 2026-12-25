# TrackCraft Skia Studio · Linux 0.3.0-alpha.7

The default x86-64 desktop application uses Rust, Skia Ganesh with OpenGL, SDL2 and the desktop alpha's Rust session and audio modules. It opens the six-track **After Hours** loop at 120 BPM. Start at low volume.

## Run

Mark TrackCraft-0.3.0-alpha.7-x86_64.AppImage executable and launch it. Without FUSE, run it with `--appimage-extract-and-run`. Use `--install` to add TrackCraft to the application menu for your account. Launch with a .tcs session or audio file as the first argument to start with your own material. You can also drop a desktop .tcs project into a clean window, or drop audio to append a track at the beginning. Save pending changes before switching projects. File work on opening or dropping is synchronous.

The AppImage needs a recent Linux desktop with SDL2 (or compatible runtime), OpenGL 3.3 core, Fontconfig, FreeType, a sans-serif font and ALSA. The binary was built on Debian 13. Select a default stereo output that supports 48 kHz. Audio imported at other rates or in compressed formats may require FFmpeg. Use trusted source files.

## Try it

- **Space** starts or pauses. **Home** stops and rewinds. **L** toggles looping. Click the ruler to seek. Wheel or **+ / -** zooms. **F** fits the song. Left and right arrows pan the timeline, up and down scroll tracks.
- Drag the body of a clip to move it. Drag an edge to trim within the available source audio. **G** toggles sixteenth-note snapping. Click inside a clip and press **S** to split. **Ctrl+D** duplicates at the end of the current clip. Overlaps mix together. **Delete** keeps at least one clip per track. **Ctrl+Z** and **Ctrl+Shift+Z** undo and redo up to 32 changes.
- **1** shows Devices. Drag a dial vertically to adjust, or click its on/off switch. The graphs illustrate device settings. The panel shows the first three chain devices. Existing quick inserts still process sound. New audio tracks start with three bypassed devices.
- **2** shows the mixer. Drag volume vertically and pan horizontally. Meters show track peaks before group processing and the final master peak. The engine applies compatible edits at block boundaries. Changes to track count, timing or arrangement length can interrupt playback.
- **3** opens Notes. **F4** controls the sequence, instrument and MIDI input. Changes to a source affect all repeats.
- **Ctrl+S** writes a fresh self-contained project. **Ctrl+E** exports a stereo 48 kHz float WAV to the last clip boundary. Both go to `~/Music/TrackCraft/Skia/`. Save before switching projects. Older versions can reject projects saved by this build.
- Left click raises a setting. Right click lowers it. On a tool page use Tab and Shift+Tab to move focus, Enter and Shift+Enter to adjust. Drag the divider above the tabs to change dock height.

## New controls in alpha 7

| Control | Workflow |
| --- | --- |
| Ctrl+B | Search the indexed library, add folders, mark favorites and preview a selection for up to 30 seconds. Project preview strips external plug-ins. Escape closes a prompt or the library. |
| Ctrl+Shift+S | Save As. Type a new name or full path. Existing files are kept. |
| Ctrl+F2 / Ctrl+Shift+F2 | Rename the selected track or the project. Enter accepts, Escape cancels. Renaming a project leaves its filename alone. |
| Ctrl+Shift+B | Bounce the selected track through its inserts to a new audio track. The original is muted. The new lane takes over the fader, sends and sidechain identity. Wait until the bounce finishes before editing. Undo restores the original. |
| F3 | Right-click Stretch to edit markers, pitch and length. Select Fit to tempo to follow later tempo edits. Reset stretch goes back to the source. Bounce hosted or modular instruments before warping. |
| F4 | Right-click Record / cue to toggle a simple MIDI monitor. It responds to sustain, bend and pressure, independently of the selected instrument. It stays out of the recorded signal. |
| Ctrl+F6 | Open the bus and sidechain editor. Choose a page to work on buses, sends, dynamics, bus effects and meters. F6 returns to the regular mixer tools. |
| F10 | Pin the selected clip in an empty slot, launch a filled slot or start a whole scene from the top row. Right-click a slot to clear it. Tab changes tracks, left and right choose scenes, Enter triggers the cell, Shift+Enter launches the scene and Delete clears the cell. |
| F11 | Click or drag a gain or pan point. Right-click removes it. Tab switches curves. Shift+Enter changes the interpolation shape. Enter cycles Read, Touch, Latch and Write. Touch writes during a drag. Latch continues after release. Write replaces automation as soon as playback starts. Stop playback to finish. |
| F12 | Design a modular instrument or effect. Use Nodes to choose processors and Cables to connect them. The Library includes eight patches. A patch needs a connection to Audio out. Wire Audio in to include the incoming signal. |
| Ctrl+Shift+E | Measure or export the song, selected clip time range or cursor-defined range. The mix includes all audible tracks. Choose 16-bit, 24-bit or 32-bit float WAV and up to 30 seconds of tails when the range reaches the end. Normalization uses fixed gain capped by estimated true peak. It can finish below the target. F1 closes this page. |

## Start a project

1. Press **Ctrl+N**. Press **Ctrl+I** or **Ctrl+O** to browse folders, sessions, audio or MIDI. Use **F1** to choose the audio devices and buffer. Start with monitoring off and use headphones for software monitoring.
2. Press **R** to start or finish an audio take. Space finishes a take too. On **F2** choose stereo or one to sixteen discrete mono inputs. The device must expose the selected channel count at 48 kHz. Set both punch points or clear both. Compensation is a manual offset in frames. The monitor uses the first pair. Full recordings stay in `~/Music/TrackCraft/Takes/`.
3. Use **F3** to slip or stretch the selected clip, add fades or crossfade overlapping clips. Put alternate takes in the same nonzero comp group. Apply Comp region on the chosen clip to silence matching regions on the other takes. Group split cuts every clip under the cursor. For warp, set an anchor inside a clip on F2. Move the cursor and apply Move anchor, or nudge by 10 ms. This renders both sides into appended audio with FFmpeg. Undo restores the previous source.
4. Press **F4** and choose New sequence. Enter notes on the grid in **3**. On F4 choose a bar, octave, velocity and duration. Right click Quantize to change the grid, then left click to apply it. Select Drums for a kit or select an audio clip and use Make sampler for up to 30 seconds of source. Right click New sequence for note detail. Choose an event and edit its start and duration in ticks, pitch, pan, slide and end gain. Synth controls add a second sine oscillator and phase modulation. Back returns to MIDI.
5. Choose a Linux raw MIDI port under F4. Record MIDI starts a new take and Space ends it. Right click MIDI input to disconnect. Right click CC learn to choose a target, then left click and turn a controller. Use Export MIDI for standard note data. TrackCraft expression stays in the project. Imported MIDI uses the project tempo.
6. **F5** opens 16 scenes. An untouched bank follows the track’s clips. Pin a clip or change a slot length to freeze the bank. Launch a clip or a whole scene, then return a track or all tracks to the arrangement. Follow can loop, return or advance to the next populated slot. Enable MIDI pads for keys 36 through 51. Right click MIDI pads to send clock, transport and scene feedback on the selected duplex MIDI port. Feedback uses channel 16 and controllers 16 through 31. Clock follows consumed audio frames at UI refresh frequency and may have jitter. Arm Print on stop before triggering a scene. Space commits audible transitions as one undoable edit. Launch switches off the timeline loop and ends at the arrangement boundary.
7. **F6** sets the track’s group, route, room send and modulation. Group routes feed the group fader. Duck routes use that group as a sidechain key. Choose gain or pan, add a point at the cursor, then click again to adjust it. Choose linear or held values. Use Previous and Next to revisit points. Export stems on F2 for aligned post-routing WAVs.
8. Choose Page on **F6** for Inserts. Add, move or bypass chain devices. Find plugins lists files in the usual Linux CLAP and VST3 directories and the CLAP_PATH and VST3_PATH locations. Select a file and review its full path. **Trust & run executes native code with your account permissions.** Confirm only trusted files. Separate helper processes contain crashes and hangs. They provide no security sandbox. To recover an unavailable insert, bypass it or detach it. Approval belongs to this computer, and changed binaries need fresh approval. A note track can host an instrument. If the file offers multiple classes, right-click Trust & run after approval to cycle through them. Click Editor / path to open the plug-in's own X11 editor. Right-click it to see the path. The editor works on a separate silent instance. Close the window to apply changes and Ctrl+Z to undo. An unavailable or incompatible editor leaves the generic parameter controls available.
9. **F7** starts on Modules. Cycle Page to Modulation, Sources and Library. Add a split for parallel, mid/side, stereo or frequency-band processing. Select a module parameter before adding a modulation route. Adjust the two LFOs, envelope follower, random source or four macros. Copy between tracks or store a patch in an unused numbered slot under `~/Music/TrackCraft/Skia/Sounds/`.
10. **F8** lists shortcuts. **F9** starts a section at the cursor. Adjust tempo or quarter-note meter for the current section. This keeps audio at its absolute position. Use Fit to bar on F3 for a deliberate stretch. F9 also stores four workspace profiles covering devices, buffer, input mode, recording compensation, controller mapping, snapping, looping and dock height. Recall while stopped. Monitoring stays off.

## Recovery

Dirty projects get an atomic recovery copy when idle for file work, checked on a 30-second timer. Recording and active drags defer the copy. Use F1 to browse `~/Music/TrackCraft/Recovery/` or F9 to recover the latest readable snapshot and save a new copy. The writer flushes take WAV headers once per second. Check the Takes folder after an interrupted recording. Edits since the last copy and audio still in flight can be lost. Recovery files contain the project's media and can be large.

Read [alpha coverage](../docs/alpha-7.md) before relying on this build for a session.

## Build from the repository root

Use a recent stable Rust toolchain with a C linker, pkg-config, ALSA, FreeType, Fontconfig, OpenGL and SDL2 development libraries. Cargo downloads the prebuilt rust-skia archive for supported targets. A fallback Skia source build needs its own additional toolchain.

```sh
cargo build --locked --release --manifest-path skia-studio/Cargo.toml
skia-studio/target/release/trackcraft-skia
cargo test --locked --release --manifest-path skia-studio/Cargo.toml
```

To build the AppImage, use squashfs-tools and the same x86-64 type2 runtime as the desktop alpha (revision fedfad51acc2860b2916a1eef32ba4a500ff31ef). Run `sh skia-studio/appimage.sh /path/to/runtime-x86_64`. The script checks the runtime digest before use.
