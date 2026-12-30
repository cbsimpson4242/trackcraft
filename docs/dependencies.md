# Dependencies and distribution

The browser editor uses platform Web Audio, IndexedDB, MediaRecorder, media device and Web MIDI APIs. It needs no external JS libraries, fonts, sample packs or CDNs. Browser support and media permissions vary. The SVG is original artwork. Python packaging and command-line exchange utilities use the standard library. Node is required for the browser checks only.

Skia Studio uses skia-studio/Cargo.lock, including skia-safe, SDL2 and the shared Rust audio dependencies. The Linux packages include LICENSE_SKIA and use system SDL2, OpenGL, Fontconfig, FreeType and ALSA.

The command-line executable uses native/Cargo.lock. Its notices are in third-party-notices.md. The desktop build has a separate desktop/Cargo.lock, including eframe/egui, CPAL, rtrb, hound, midly, serde, tempfile and anyhow. The desktop browser-free runtime needs a supported OpenGL driver, X11 or Wayland and ALSA. The optional AppImage uses the official [type 2 runtime](https://github.com/AppImage/type2-runtime/tree/fedfad51acc2860b2916a1eef32ba4a500ff31ef) pinned in desktop/appimage.sh. Rebuild on incompatible platforms. Review desktop dependency and font notices separately before redistribution; the CLI notices do not cover the GUI.

Optional system programs are installed separately, including Chromium, FFmpeg and ffprobe, PipeWire, PulseAudio, ALSA utilities and JACK. FFmpeg capabilities depend on the local build, particularly Rubber Band, LV2 and encoding formats. Only load plugins you trust. Native code in a plugin is not sandboxed by scanning it in a subprocess.

The editor speaks to screen readers over the message bus of the desktop, and to its speech service over a local socket. Both are written out in skia-studio/src/studio/access and add no crate, so skia-studio/Cargo.lock and the notices stay as they were. Neither service is needed: the program starts and works without a bus, a screen reader or a voice. Only the tests need the program dbus-daemon, with which they start a private bus.

The clock helper is supplied as source. Its build uses GPL-2.0-or-later Ableton Link headers and standalone Asio. The optional dependency test used Debian's Link 3.1.2 and Asio 1.30.2 development packages. They are not included. No third-party names or marks convey affiliation or endorsement.

Review all notices, dependency updates, release packaging and project branding again before public distribution.

Optional offline effect printing uses user-supplied CLAP headers or the separately installed Pedalboard package with NumPy. The SDK headers, Python packages and Zam test plugins are not distributed. See [the plugin workflow](../tools/README.md) for commands. To reproduce the optional plugin check, set TRACKCRAFT_CLAP to the compiled helper and run `python tests/plugins.py /usr/lib` in the Pedalboard environment with the Zam CLAP and VST3 plugins installed under that folder.
