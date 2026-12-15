# Dependencies and distribution

The browser editor uses platform Web Audio, IndexedDB, MediaRecorder, media device and Web MIDI APIs. It needs no external JS libraries, fonts, sample packs or CDNs. Browser support and media permissions vary. The SVG is original artwork. Python packaging and command-line exchange utilities use the standard library. Node is required for the browser checks only.

The Rust executable uses the version-pinned native/Cargo.lock. The current dependency notices are in third-party-notices.md. Crates other than unicode-ident offer MIT alone or an MIT option, with unicode-ident also requiring Unicode-3.0. The optional Rust build uses the software installed by the person building the release. The Linux binary is intended for x86-64 and should be rebuilt from source on incompatible platforms.

Optional system programs are installed separately, including Chromium, FFmpeg and ffprobe, PipeWire, PulseAudio, ALSA utilities and JACK. FFmpeg capabilities depend on the local build, particularly Rubber Band, LV2 and encoding formats. Only load plugins you trust. Native code in a plugin is not sandboxed by scanning it in a subprocess.

The clock helper is supplied as source. Its build uses GPL-2.0-or-later Ableton Link headers and standalone Asio. The optional dependency test used Debian's Link 3.1.2 and Asio 1.30.2 development packages. They are not included. No third-party names or marks convey affiliation or endorsement.

Review all notices, dependency updates, release packaging and project branding again before public distribution.

Optional offline effect printing uses user-supplied CLAP headers or the separately installed Pedalboard package with NumPy. The SDK headers, Python packages and Zam test plugins are not distributed. See [the plugin workflow](../tools/README.md) for commands. To reproduce the optional plugin check, set TRACKCRAFT_CLAP to the compiled helper and run `python tests/plugins.py /usr/lib` in the Pedalboard environment with the Zam CLAP and VST3 plugins installed under that folder.
