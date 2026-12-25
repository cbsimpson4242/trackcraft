# TrackCraft release status

**Default Linux editor 0.3.0-alpha.7** · [Skia Studio](../skia-studio/README.md) now includes recording, recovery, clip launching, automation, nested bus routing, editable warp maps, modular instruments and mastering tools. [Current coverage and open tests](alpha-7.md) lists what still needs qualification.

**TrackCraft Classic 0.3.0-alpha.4** — [Desktop guide and limits](../desktop/README.md). Its `.tcs` sessions are separate from browser projects. Desktop acceptance remains in progress; the historical feature list below is **not** native feature coverage.

## Browser listening build · 0.2 alpha

The goal for this build is a complete practice session. Import loops, arrange them across tracks, add instruments, capture a performance, mix, save, reopen and export. Start with the editor in a desktop Chromium window. For the full example, open Night-Ferry.trackcraft. This is a 96-bar arrangement at 124 BPM, with ten tracks, nine section markers, automation and a break starting at bar 41. The shorter built-in demo uses the same original source loops. The guide lists shortcuts and current limits.

This page describes the listening build only. See the [native desktop DAW design](native-daw.md) for the product requirements, first implementation milestone and hardware acceptance criteria. Browser features and CLI tests do not count as shipped desktop features.

## What works and what is left

| Area | In this build | Still needed |
| --- | --- | --- |
| 1. Audio and projects | Web Audio editor, self-contained sessions, undo/redo, two local recovery copies. Separate Rust Linux mixer, streaming playlists, CLI playback and capture. | A common native playback engine behind the editor, latency calibration, hardware stress tests, crash recovery during recording. |
| 2. Loop timing | BPM and key estimates, manual timing correction, stretch, pitch, reverse, transient and grid cuts. | Editable warp markers and downbeat correction across changing tempos. Evaluate quality on a varied music library. |
| 3. Timeline | Multiple clips per lane, trim, fades, overlapping clips, splits, markers, loop ranges, arrangement variations, bounce. | Track groups, ripple and multi-clip edits, tempo and time signature changes. |
| 4. Browser | Import and drag/drop, folder indexing, filtering, favorites and separate-device audition. | Persistent relinking of sample folders, background analysis and cueing through different channels on one interface. |
| 5. Mixing | Stereo faders, meters, pan, mute/solo, polarity, mono, track inserts and a shared reverb send. Native offline loudness measurements and normalization. | Arbitrary buses and returns, sidechain routing, per-track headphone mixes, multiple bus outputs and plugin delay compensation throughout the mixer. |
| 6. Devices | Reorderable bottom chain with filter, drive, delay, EQ, compressor, limiter, reverb, chorus, flanger, phaser, tremolo, width and bit reduction. | Saved chains and presets, parallel chains, oversampling choices and consistent effects on the native path. |
| 7. Automation | Linear track gain envelopes and effect modulation inside selected devices. | Touch, latch and write recording, editable device and send envelopes, macros and external modulation. |
| 8. Recording | Browser input capture as a new track, system input selection, separate native recorder. | Punch ranges, count-in, calibrated takes, comping, monitoring and simultaneous inputs. |
| 9. MIDI | Note editing and capture, quantize and humanize, MIDI files, keyboard notes, synth, bass, pad, drums and sampler. Session MIDI learn for mixer, device and clip actions. | Per-note expression, sustain, instrument plugins, saved controller profiles and physical device tests. |
| 10. Plugins | Optional offline LADSPA, LV2, CLAP and VST3 effects. Scan tools for LADSPA, LV2 and CLAP. | Live plugin chains, interactive editors, preset recall and restart after faults. |
| 11. Launcher | Beat-quantized clip and scene triggers, return to timeline and capture to a new editable arrangement. | Independent slot storage, selectable quantization, follow actions and recording of live knob moves. |
| 12. DJ | Traktor NML cue and playlist reading, grid-aligned practice sets, NI stem extraction, DeckCraft stem import, experimental DeckCraft clock wrapper and optional Link follower. | Direct Serato library support, deck audio exchange, private cue, a tested DDJ-REV1 map, reliable sync with the Windows VM and full-set rehearsal. |
| 13. Exchange | Embedded session files, MIDI, stereo 16/24-bit and float WAV, range export and ZIP stems. Audio-focused DAWproject interchange. Native encoded output with FFmpeg. | Validate exchange in external DAWs. Preserve more automation and plugin state. MIDI instrument clips are flattened in the DAWproject path. |
| 14. Release | GPL-3.0-or-later source, SVG, portable editor, Linux launcher, optional local installer, Rust source and binary, test workflow and contributor notes. | Resolve the existing product name overlap, review distribution and notices, scan all outgoing history, publish the repository, test installations and sign release artifacts. |

## Checks for this build

- Automated Chromium exercises playback, audio level, pan, solo, mute, filter bypass, tempo and pitch, arrangements, save and reload, damaged files, simulated microphone input, MIDI and live launch capture. A 440 Hz tone measured 439.58 Hz after changing 120 to 100 BPM. The octave test measured 880 Hz. One reference mix produced identical PCM before and after reopening.
- Rust tests cover rendering, media conversion, generated capture, metering, invalid inputs and missing devices. The [native library tests](../native/tests/blocks.rs) also exercise simulated device blocks, transport and mixer controls. Twenty-five Python tool tests and four bridge tests cover the file formats, plugin fixtures, stem extraction and simulated deck events. The Link helper passed its offline self-test.
- A separate native stress run mixed twelve overlapping clips from three files into 172,800,000 stereo frames at 48 kHz. The room reference mix differed from the browser by 0.16% in relative RMS. The hour-long WAV had no samples above full scale and no period of a second or longer below −65 dB. This measures offline rendering only.
- Separate plugin tests used the Linux Zam 4.2 effects in CLAP and VST3, with the CLAP 1.2.6 headers and Pedalboard 0.9.26. Both ZaMultiCompX2 and ZaMaximX2 preserved all 101,713 frames. Both formats of the multiband compressor produced identical processed audio. The VST3 plugins logged cleanup warnings on exit. Other plugins can behave differently. None are included.

## Before using this live

1. Work from a copy of the set. Render a stereo fallback and check its duration, level, first beat, transitions and ending. Allow room for tails. The editor loads source audio into memory and limits each export to ten minutes.
2. Use the editor to export the full sound of Night Ferry. The native tool implements filter, drive, delay and the shared room send. It refuses unsupported inserts unless explicitly told to bypass them. Night Ferry rendered in full on both paths. Native stretching uses a different algorithm.
3. On the intended Linux system, check the audio interface at several buffer sizes, record a loopback click and measure its offset. Verify left/right assignment. Audition defaults to main. Choose a separate output and check it before opening the main fader. Never assume it is private.
4. Test Link discovery with each DJ application separately and check tempo changes, drift, clock loss and recovery. The bridge follows timing only. It cannot route audio from a VM. Test controller pickup and ensure a controller is not triggering both programs unintentionally.
5. Rehearse a full set while recording the output independently. Resolve glitches, CPU spikes and reconnect behavior before relying on this build in front of an audience.
