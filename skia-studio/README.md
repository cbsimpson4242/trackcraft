# TrackCraft Skia Studio · Linux 0.3.0-alpha.5

The default x86-64 desktop application uses Rust, Skia Ganesh with OpenGL, SDL2 and the desktop alpha's Rust session and audio modules. It opens the six-track **After Hours** loop at 120 BPM. Start at low volume.

## Run

Mark TrackCraft-0.3.0-alpha.5-x86_64.AppImage executable and launch it. Without FUSE, run it with `--appimage-extract-and-run`. Use `--install` to add TrackCraft to the application menu for your account. Launch with a .tcs session or audio file as the first argument to start with your own material. You can also drop a desktop .tcs project into a clean window, or drop audio to append a track at the beginning. Save pending changes before switching projects. File work on opening or dropping is synchronous.

The AppImage needs a recent Linux desktop with SDL2 (or compatible runtime), OpenGL 3.3 core, Fontconfig, FreeType, a sans-serif font and ALSA. The binary was built on Debian 13. Select a default stereo output that supports 48 kHz. Audio imported at other rates or in compressed formats may require FFmpeg. Use trusted source files.

## Try it

- **Space** starts or pauses. **Home** stops and rewinds. **L** toggles looping. Click the ruler to seek. Wheel or **+ / -** zooms. **F** fits the song. Left and right arrows pan the timeline, up and down scroll tracks.
- Drag the body of a clip to move it. Drag an edge to trim within the available source audio. **G** toggles sixteenth-note snapping. Click inside a clip and press **S** to split. **Ctrl+D** duplicates at the end of the current clip. Overlaps mix together. **Delete** keeps at least one clip per track. **Ctrl+Z** and **Ctrl+Shift+Z** undo and redo up to 32 changes.
- **1** shows Devices. Drag a dial vertically to adjust, or click its on/off switch. The graphs illustrate device settings. The panel shows the first three chain devices. Existing quick inserts still process sound. New audio tracks start with three bypassed devices.
- **2** shows the mixer. Drag volume vertically and pan horizontally. Volume, pan, mute and solo work during playback. Meters show channel peaks before group processing, and the final master peak. Effect settings take effect on release and structural edits restart an active stream at its current position. Brief interruptions are possible.
- **3** shows Notes. Select Prism Arp or Bell Echo. Click a cell to toggle a sixteenth note. This editor covers C4–B4. Other pitches remain intact. Changes update all repeats of that synth source. The pattern must keep at least one note.
- **Ctrl+S** writes a fresh self-contained .tcs copy. **Ctrl+E** exports a 48 kHz stereo float WAV through the end of the last clip. Find both under `~/Music/TrackCraft/Skia/`. No original is overwritten. Save before closing. No automatic recovery is provided here.

Use TrackCraft Classic for recording, the clip launcher, detailed automation and advanced routing. The installer preserves an existing Classic editor. Back up projects before editing. This alpha has no automatic recovery.

## Build from the repository root

Use a recent stable Rust toolchain with a C linker, pkg-config, ALSA, FreeType, Fontconfig, OpenGL and SDL2 development libraries. Cargo downloads the prebuilt rust-skia archive for supported targets. A fallback Skia source build needs its own additional toolchain.

```sh
cargo build --locked --release --manifest-path skia-studio/Cargo.toml
skia-studio/target/release/trackcraft-skia
cargo test --locked --release --manifest-path skia-studio/Cargo.toml
```

To build the AppImage, use squashfs-tools and the same x86-64 type2 runtime as the desktop alpha (revision fedfad51acc2860b2916a1eef32ba4a500ff31ef). Run `sh skia-studio/appimage.sh /path/to/runtime-x86_64`. The script checks the runtime digest before use.
