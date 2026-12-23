# Native workstation review · alpha 4

This review concerns the Linux desktop application. The old browser sketchpad and standalone command-line features do not count toward desktop coverage. The comparison uses public Bitwig workflow documentation. It does not represent a hands-on compatibility test or a claim of product equivalence.

## What a musician can do

| Workflow and reference | TrackCraft scope | Next acceptance test |
| --- | --- | --- |
| [Compose and perform](https://www.bitwig.com/userguide/latest/one_daw_two_sequencers/) | Independent per-lane slots, quantized scene changes and capture of heard launches into timeline placements. One source per lane. | Perform beyond the last arrangement event, record into an empty slot, then edit that take independently. |
| [Launcher](https://www.bitwig.com/userguide/latest/the_clip_launcher/) | Choose unquantized, beat, two-beat or four-beat launches. Missing scene entries leave their lanes alone. The current arrangement bounds playback. | Add per-clip follow actions, scene names, arbitrary clip lengths and controller feedback. |
| [Device chains](https://www.bitwig.com/userguide/latest/introduction_to_devices/) | One quick insert plus eight serial effects with individual bypass. Filter, drive and tempo delay share the playback and export graph. | Insert a third-party instrument and effects, automate parameters and reopen the same state after a plugin crash. |
| [Modulation](https://www.bitwig.com/userguide/latest/modulator/) | One beat-synced sine source per lane controls tremolo and stereo balance before inserts. Gain automation uses straight lines. | Route several independent modulators to arbitrary parameters, edit mapping ranges and preserve per-note expression. |
| [Note and envelope editing](https://www.bitwig.com/stories/on-another-level-bitwig-studio-6-is-out-now-416/) | One-bar 16-step synth, polyphonic editing across all 128 pitches, four waveforms, swing, velocity, MIDI file exchange. Pattern edits render new audio while preserving existing clip positions. | Record polyphonic hardware MIDI, edit note lengths over several bars, edit multiple clips together and export expression without quantizing it away. |
| [Routing](https://www.bitwig.com/userguide/latest/routing/) | One group, keyed ducking, room sends and aligned mix stems. | Verify arbitrary buses, separate headphone mixes, hardware sends, latency compensation and feedback prevention. |

## Release checks

- Check a previous project at 1280×800 and 900×560. Inspect the timeline, track controls, pattern grid, launcher, device and automation panels. Check that keyboard shortcuts leave typed text alone.
- In a two-track session, pin an alternate clip, trim the original and launch a scene with a missing entry on the other track. Capture, save and reopen. Compare the actual audio sample by sample.
- Reverse two inserts, bypass both, and verify the original signal returns. Seek into modulated audio and compare against a continuous render.
- Export both WAV and stems. Sum the stereo files at unity with no additional panning or effects. Compare the result to the master within floating-point tolerance.
- Before using real sessions, qualify an actual audio interface for sustained recording, buffer changes, clock drift, disconnects and recoverable interruptions. A virtual desktop cannot establish hardware performance.
