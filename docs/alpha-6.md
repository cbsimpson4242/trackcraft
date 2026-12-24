# Skia Studio alpha 6

This is a development build for Linux x86-64. The [quick start and key map](../skia-studio/README.md) cover the native editor. Use project copies. A versioned project contains audio, edit lists, notes and effect settings. External plug-in binaries, device configuration and controller profiles stay on the local system.

## What to try and where the boundaries are

| Area | Available in Skia | Open work |
| --- | --- | --- |
| Workstation | Empty projects, file browser, saves, recovery, device selection, adjustable dock and four preferences profiles | File import and some graph edits can still stall the interface. Full panel rearrangement, renaming, indexed search and all Classic workflows remain open. |
| Production | 48 kHz recording, mono input splits, punch, comp groups, offset correction, fades, slip, split, stretch, warp, WAV and aligned stems | Automatic loopback calibration, independent cue mixes, editable nondestructive warp maps and automatic tempo following for recorded audio remain open. Warp edits append rendered audio to the track. |
| MIDI | Multibar sequences, tick editing, per-note pitch slides, end gain and pan, MIDI file I/O, raw ALSA input, sustain, CC mapping, synth, drum kit and sampler | Live software-instrument monitoring, external MPE, changing MIDI-file tempos, per-note curve editing, hardware profiles and sample zones remain open. The note editor uses four-quarter bars and 480 ticks per beat. Notes render at the sequence tempo. |
| Performance | 16 scenes, per-track slots, quantized launch and return, loop, next and return actions, launch capture, opt-in MIDI clock output and pad feedback | Arrangement length bounds the performance. Clock output depends on UI updates. External clock following, controller-specific lights and tight jitter bounds need further work. |
| Mixing | 64 track and group numbers, one shared room send, group sidechain ducking, gain and pan envelopes, automation hold, peaks, serial devices and one isolated stereo insert per track | Free-form bus graphs, extra returns, external sidechain ports, hosted instruments, plug-in editor windows, touch/latch automation, live parameter curves, multichannel hosting, loudness metering and full tail rendering remain open. |
| Sound | EQ, dynamics, filters, drive, reverb, limiter, splits, macros, two LFOs, follower, random, four factory patches and numbered user slots | Modulation covers rack parameters. The rack allows 32 modules, 32 routes, 4 reverbs and 4 nested levels. A free-form modular instrument environment and modulation of every host control remain open. |
| Timing | Section markers, tempo and quarter-note meter, grid, snapping, launch quantization, synchronized rack modulation and host timing | Existing MIDI renders, delay inserts and audio clips do not retime automatically. Tempo ramps, alternate denominators and free-standing clip tempo maps remain open. |

## Reproducible checks

Use the dependencies in the [build guide](../skia-studio/README.md). Plug-in tests compile synthetic CLAP and VST3 fixtures with a C compiler. The full suite also needs FFmpeg with LADSPA, the SDK amp effect in its search path and at least 1.5 GB of temporary space.

```sh
cargo test --locked --release --manifest-path skia-studio/Cargo.toml -- --include-ignored --nocapture --test-threads=2
cargo clippy --locked --release --manifest-path skia-studio/Cargo.toml --all-targets -- -D warnings
cargo test --locked --manifest-path desktop/Cargo.toml
cargo test --locked --release --manifest-path native/Cargo.toml
python3 -m unittest discover -s tools/tests
```

The accelerated endurance check renders 172,800,000 frames across 60 graphs using two short looping test signals with edits, seeks and six save/reopen cycles. A separate test renders four 601-second sources and performs 200 seeks. Fixtures exercise insert state, gain, a real 17-frame test delay, binary changes, crashes and hangs. An automated pass cannot establish compatibility with an arbitrary third-party plug-in.

## Physical acceptance still required

1. Record from actual stereo and multichannel interfaces at 48 kHz. Measure loopback offset, compensate and repeat across buffer sizes. Confirm monitor routing at safe levels.
2. Run an uninterrupted hour of simultaneous playback, recording, editing, scene changes and recovery saves. Check the captured files, memory and dropout counters. Repeat with device loss and application interruption on disposable sessions.
3. Exercise a physical controller with sustain, CC mapping, repeated triggers and clock output. Measure clock drift and jitter on a receiver. Verify the behavior after unplugging and reconnecting.
4. Exercise representative commercial CLAP and VST3 effects, updates, latency changes, state restore, crash containment, bypass and restart. Verify the installed application on each supported display and audio backend.

Keep Classic available for existing workflows until those checks pass. This build does not establish full Bitwig parity or production readiness.
