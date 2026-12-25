# Skia Studio alpha 7

Linux x86-64 development release. [Controls and installation](../skia-studio/README.md) · [Previous coverage and hardware checklist](alpha-6.md)

Keep copies of earlier projects. This version reads previous desktop projects and writes additional settings that an older build can reject. The local approval list for native plug-ins remains separate from the project. Approving a plug-in allows it to run with the permissions of the current account.

## Workflow coverage

| Area | Added in this build | Limits and open checks |
| --- | --- | --- |
| Editing | Search, filtering, favorites, folder indexing, previews, Save As and renaming | Up to 50,000 indexed files. Decoding and graph changes can still interrupt interaction. |
| Performance | A 16-scene clip matrix alongside the arrangement, keyboard launch and return controls | Six visible tracks at once. Playback and performance capture still end at the arrangement boundary. Hardware clock jitter and pad feedback need physical testing. |
| Automation | Graphical gain and pan editing, linear and held shapes, touch, latch and write | Curves are track based. Arbitrary plug-in and bus parameter automation, per-clip modulation and gesture timing at device sample resolution are open. |
| Audio | Editable warp markers, pitch, tempo fit, cache reuse, bounce to audio | Up to 62 internal markers and ±24 semitones. Tempo changes refit opted-in arrangement clips at their current starts. Edits can take time on long recordings. Full automatic tempo detection, independent headphone mixes and loopback calibration remain open. |
| MIDI | A 32-voice input monitor, sustain, pitch wheel and pressure capture | The cue uses a simple monitor voice. Bend assumes ±2 semitones. Pressure and pitch are recorded as expression endpoints. Full MPE curves, instrument-specific monitoring and controller profiles are open. |
| Routing | 32 nested buses, 16 sends per channel, pre/post fader taps, sidechain dynamics, grouped stems | No feedback paths. Buses support built-in sound effects. External multichannel sidechains, hardware sends and bus automation are open. |
| Instruments | CLAP and VST3 editor windows and note delivery, held-note chase after seeking and launch transitions, polyphonic modular patches | One external stereo insert per track. Embedded editor views require X11 or XWayland. Edits take effect on close. Floating-only CLAP editors and independent editor scaling remain open. Third-party compatibility and latency changes need validation across real plug-ins. Modular patches support 21 kinds of node, 32 nodes, 96 cables and 16 voices. |
| Devices | Chorus, flanger, phaser, tremolo, echo, pitch and frequency shifts, stereo processing, crusher, gate, transient processing and ring modulation | Four echoes per patch. Very long synced delays fold down to four seconds or less. Pitch shifting can add audible delay. Sound design and modulation coverage remain narrower than the reference. |
| Output | Range rendering, loudness analysis, true-peak estimate, normalization, configurable tails and bit depth | Measurement is before final PCM quantization. Only 16-bit WAV uses dither. Normalization needs 400 ms of measurable audio and temporary space for the floating-point render. Quick export and stems keep the previous song-end behavior. |

## Qualification

Use the [build and test commands](alpha-6.md#reproducible-checks) with a private Xvfb display available for editor tests. Run the packaged program at desktop and compact sizes. Verify the library, text input, warp, bus routing, launch matrix, curve editing, patch tools, bounce, undo, Save As and master analysis. Reopen a copy of the saved project. Keep private paths, captured sessions and test recordings out of source control.

The desktop engine still targets 48 kHz stereo, 64 tracks and three-hour arrangements. The [Bitwig Studio feature list](https://www.bitwig.com/feature-list/) covers additional platforms, devices, synchronization, editing and controller workflows. Full parity remains open. The [physical acceptance checks](alpha-6.md#physical-acceptance-still-required) require real interfaces, controllers and production plug-ins.
