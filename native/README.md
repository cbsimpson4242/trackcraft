# trackcraft-native

A command line audio engine for TrackCraft on Linux. It renders `.trackcraft` projects saved by the browser editor, JSON playlists that reference local audio files, and plain audio files. It can stream the mix to PipeWire, PulseAudio, ALSA or JACK, record from an input device, and measure loudness. There is no user interface.

The engine streams. Clips open an FFmpeg decoder just before they start and close it as soon as they end. Memory use therefore does not grow with the length of the mix, and a one-hour mix built from hour-long sources renders at roughly 100–200× realtime on a desktop CPU.

## Reusable engine

The `trackcraft_native` Rust library backs both `play` and `render`. Prepare a [BlockMixer](src/mixer.rs) off-thread for one sample rate, fixed block size and set of mono/stereo track buses. `process` consumes aligned track inputs, runs inserts, panning, room returns and summing, and exposes post-master stems. Inputs are cleared between blocks. Use only the valid prefix of a zero-padded final block.

For a callback-style driver, `process_timeline` uses a [frame transport](src/transport.rs) to fill that same mixer from prepared audio. A loop can wrap several times in one block. Readers must be non-blocking and retryable; on a miss, silence the device block and count the underrun. Seek changes the source position, not the insert history. For a cold start prepare a fresh graph. Control changes apply at block boundaries without smoothing yet.

The [block tests](tests/blocks.rs) simulate device requests, and the [CLI tests](tests/cli.rs) compare those samples to a reopened two-track float export. The streaming CLI still performs blocking media and sink I/O outside the mixer. It is **not** a desktop device callback or a full-duplex workstation. See the [desktop requirements](../docs/native-daw.md).

## Build and test

```sh
cd native
cargo build --release --offline                 # binary: target/release/trackcraft-native
cargo test --release --offline                  # unit + CLI tests, about 10 s
tests/smoke.sh                                  # one-hour streamed render, about 40 s
tests/smoke.sh --quick                          # the same with a 10-minute mix
```

The only Rust dependency is `serde_json` (it pulls in `serde`, `serde_core`, `itoa`, `memchr` and `zmij`). The crates are pinned in `Cargo.lock` and build offline from the local cargo cache. JACK support loads `libjack.so.0` with `dlopen` at run time, so building does not need any `-dev` packages.

Tests generate every fixture themselves. The Rust tests use `target/tmp/`, the smoke script uses `mktemp -d`, and both remove what they create. The smoke script also fails if the engine leaves temporary or partial files behind.

## Run-time requirements

| Feature | Needs |
| --- | --- |
| Rendering `.trackcraft` files with no pitch/stretch, writing WAV | nothing (pure Rust) |
| Decoding audio files (`file` clips), `probe`, `analyze` | `ffmpeg`, `ffprobe` |
| FLAC / MP3 / OGG / Opus / M4A / AIFF output | `ffmpeg` with the encoder (`flac`, `libmp3lame`, `libvorbis`, `libopus`, `aac`) |
| `pitch`, and `stretch: true` tempo changes | `ffmpeg` built with the `rubberband` filter |
| PipeWire play/capture | `pw-cat` (pipewire-bin); `pw-dump` for device lists |
| PulseAudio play/capture | `pacat` (pulseaudio-utils); `pactl` for device lists |
| ALSA play/capture | `aplay`/`arecord` (alsa-utils), or FFmpeg's `alsa` device as a fallback |
| JACK play/capture | `libjack.so.0` and a running server (jackd or pipewire-jack) |

`trackcraft-native doctor` prints what this machine has. You can point at specific binaries with environment variables such as `TRACKCRAFT_FFMPEG=/opt/ffmpeg/bin/ffmpeg` (and `TRACKCRAFT_FFPROBE`, `TRACKCRAFT_PW_CAT` and so on).

## Commands

```sh
trackcraft-native render song.trackcraft -o song.wav
trackcraft-native render set.json -o set.flac --bits 16 --normalize-lufs -14 --true-peak --stems stems/
trackcraft-native render set.json -o set.mp3 --mp3-bitrate 256 --from 10:00 --to 20:00
trackcraft-native render set.json -o - | aplay -t raw -f FLOAT_LE -r 48000 -c 2   # raw f32le on stdout
trackcraft-native render set.json --analyze-only --true-peak                       # measure only
trackcraft-native render song.mp3 -o song.flac --normalize-lufs -16                # convert + normalise one file

trackcraft-native play set.json --backend pipewire --device alsa_output.pci-0000_00_1f.3.analog-stereo --buffer 1024
trackcraft-native play song.trackcraft --backend jack --device 'system:playback_.*' --from 32b
trackcraft-native capture -o take.wav --backend alsa --device plughw:1,0 --rate 96000 --channels 2 --duration 5:00
trackcraft-native devices --backend all
trackcraft-native analyze master.flac --true-peak
trackcraft-native inspect song.trackcraft          # resolved timeline in seconds, warnings, errors
trackcraft-native unpack song.trackcraft extracted/  # source-N.wav + project.json playlist
trackcraft-native probe song.mp3
```

Every command prints a JSON report on stdout. Progress goes to stderr unless you pass `--quiet`. `render --report FILE` saves the report as well. When the output is `-`, the report goes to stderr. The exit code is 0 on success, 1 on error and 130 after Ctrl-C.

### Render options

| Option | Meaning |
| --- | --- |
| `-o FILE` | Format comes from the extension: `.wav` (RF64 above 4 GiB), `.flac`, `.mp3`, `.ogg`, `.opus`, `.m4a`, `.aiff`. `-` sends raw interleaved f32le to stdout. |
| `--rate HZ`, `--channels 1\|2` | Output format. Defaults: the playlist's `sampleRate`, otherwise the source rate for a single audio file, otherwise 48000; stereo. |
| `--bits 16\|24\|32f` | Depth for WAV, FLAC and AIFF (default 24). 16-bit WAV gets TPDF dither. |
| `--buffer FRAMES` | Processing block size (64–65536, default 4096). |
| `--from T`, `--to T` | Render range: `90`, `1:30`, `1:02:03.5` or `64b` (beats at the project tempo). |
| `--tail SECONDS` | Keep rendering after the last clip (for example for delay tails). The default 0 matches the browser export. |
| `--gain-db DB` | Fixed trim after the project's master gain. |
| `--normalize-lufs L` | Two passes: measure integrated loudness, then render with `L - measured` gain. |
| `--normalize-peak DB` | Two passes: scale the sample (or true) peak to `DB`. |
| `--ceiling DB` | Limit for loudness gain (default -1.0). If the target would push the peak above the ceiling, the gain is reduced and a warning says so. No limiter or compressor is ever applied. |
| `--true-peak` | Measure 4× oversampled true peak (dBTP). The ceiling then uses it. |
| `--stems DIR`, `--stem-format EXT` | One file per audible track: post-fader, post-pan, including master and normalisation gain, so the stems add up to the mix. |
| `--mp3-bitrate KBPS`, `--quality Q` | Encoder settings. `--quality` is `-q:a` for MP3/OGG and the compression level for FLAC. |
| `--analyze-only` | Render and measure without writing audio. |
| `--overwrite` | Replace an existing output. Without it the render refuses. |
| `--bypass-unsupported` | Render without unknown effects (see below) instead of failing. |
| `--temp-dir DIR` | Where the private temporary directory goes (default `$TMPDIR`). |
| `--max-streams N` | Fail if more than N decoders would run at once (default 128). |

The report contains the integrated loudness (LUFS), loudness range (LU), maximum momentary and short-term loudness, sample peak, true peak (with `--true-peak`), the number of clipped samples, the gain applied, duration and frame count, how many decoders ran at once, how many segments were cached, the realtime factor and any warnings.

## Input formats

### `.trackcraft` projects

The file layout matches `engine.js`: the 8 bytes `TRKCRF01`, then a `u32` little-endian manifest length, then the UTF-8 JSON manifest, then each source's audio as planar little-endian `f32` (all of channel 0, then channel 1). Sources appear in the same order as `manifest.sources[]`, which gives `{channels (1-2), rate, frames}` for each. The engine checks the file size exactly and reads embedded audio in place without loading it into memory.

All times are in beats at `manifest.bpm`. Two track layouts are accepted:

- **First-build tracks**: `{source, start, length, repeats, volume, pan, mute, solo, devices}`. The source is resampled to fill `length` beats (varispeed, as with the browser's `playbackRate`), and the placement is repeated `repeats` times from `start`.
- **Clip tracks**: `clips: [{source, start, length, offset, duration, repeats, gain, fadeIn, fadeOut, pitch, reverse, stretch}]`.
  - `length` is the full length of the source in beats. It sets the speed: `speed = sourceSeconds / (length × 60/bpm)`.
  - `offset` is a position within that length.
  - `duration` is the span of one repetition. `offset + duration` must not exceed `length`.
  - `repeats` plays the same span back to back.
  - `gain` is linear.
  - `fadeIn`/`fadeOut` are linear ramps in beats inside **each repetition**, clamped like the editor does (`fadeIn ≤ duration`, `fadeOut ≤ duration - fadeIn`).
  - `pitch` is in semitones. The shift uses rubberband and keeps the duration.
  - `reverse` follows the editor: the whole source is reversed first and `offset` is measured from the reversed start. A reversed clip with `offset` 0 therefore begins at the end of the file.
  - `stretch: true` changes tempo with rubberband and keeps pitch. `false` (the default) resamples like the first build, so pitch follows speed.

Track fields from newer editor builds:

- `phase` inverts polarity before the devices.
- `mono` down-mixes the track input to one channel, `(L+R)/2`.
- `automation: [{beat, value}]` is a linear gain envelope applied to the track's clips. The value is held before the first point and after the last.
- `send` greater than 0 feeds the editor's shared convolution "room" bus. The renderer regenerates the impulse at the output sample rate, partitions it into FFT blocks and includes each send in its track stem.
- Instrument tracks play the rendered audio stored in the file. A warning notes this.
- Alternate arrangements (`versions`/`alternates`) are ignored; the current arrangement is rendered.
- `range: [startBeat, endBeat]` is the editor's saved export range. Pass `render --project-range` to use it.

The arrangement ends at the end of the longest placement, including muted tracks, as in the browser export. Effect tails stop at that point unless you pass `--tail`.

### JSON playlists

```json
{
  "format": "trackcraft-playlist", "version": 1,
  "name": "Friday set",
  "bpm": 124,
  "units": "seconds",
  "sampleRate": 48000,
  "master": 1.0,
  "stretch": true,
  "normalize": {"lufs": -14, "ceiling": -1},
  "tracks": [
    {"name": "Pads", "volumeDb": -3, "pan": -0.2, "mute": false, "solo": false,
     "devices": [{"type": "filter", "enabled": true, "params": {"cutoff": 2400, "resonance": 1}}],
     "clips": [
       {"file": "audio/pad.flac", "start": 0, "cue": 12.5, "duration": 60, "fadeIn": 4, "fadeOut": 8, "gainDb": -2},
       {"file": "audio/loop-128bpm.wav", "start": 60, "sourceBpm": 128, "repeats": 32, "pitch": -2},
       {"file": "audio/riser.wav", "start": 120, "reverse": true}
     ]}
  ],
  "crossfade": 6,
  "sequence": [
    {"file": "tracks/one.mp3", "cue": 15, "sourceBpm": 122},
    {"file": "tracks/two.flac", "duration": 300, "sourceBpm": 126},
    {"file": "tracks/three.flac", "crossfade": 12, "gainDb": -1.5}
  ],
  "sequenceTrack": {"name": "DJ", "volume": 1.0}
}
```

- `file` paths are relative to the playlist's folder, or absolute. Only local files are opened. Every path is handed to FFmpeg as `file:/absolute/path`, so it can never be read as a URL or an option.
- `units` is `"seconds"` (the default) or `"beats"` (which needs `bpm`). It applies to `start`, `offset`, `duration`, `length`, `fadeIn`, `fadeOut`, `crossfade` and `gap`.
- Speed is chosen in this order:
  1. `length` (the full source length, as in `.trackcraft`);
  2. `sourceBpm` (tempo sync: `speed = bpm / sourceBpm`);
  3. `speed`;
  4. 1.
- `stretch` defaults to `true` in playlists (pitch-preserving sync). Set it to `false` for a varispeed or vinyl-style speed change. It can also be the string `"rubberband"` or `"resample"`.
- `cue` is the in-point in seconds of the original file and ignores `units`. `offset` is an in-point in timeline units at the clip's speed. `duration` is the timeline length of one repetition and defaults to the rest of the file.
- `gain` (linear) or `gainDb`; `volume` (linear) or `volumeDb`; `pan` from -1 to 1. Tracks also accept `phase`, `mono` and `automation: [{time, value}]` (time in `units`). Fades apply inside each repetition. `reverse` plays the selected cue span backwards.
- `sequence` places items one after another on their own track. Each item overlaps the previous one by `crossfade` (taken from the item, or from the top-level `crossfade`). Unless an item sets its own fades, the overlap gets a linear fade-out and fade-in. `gap` inserts silence instead of a crossfade. Sequence items cannot set `start`.
- `normalize` (`lufs`, `ceiling`) and `sampleRate`/`channels` are defaults that command line options override.

### Plain audio files

Any file FFmpeg can decode becomes a one-clip project at its own sample rate and channel count, so `render in.mp3 -o out.flac --normalize-lufs -16` works as a converter and normaliser.

## Mixing model

The engine reproduces the browser engine's graph:

- **Clip**: decode, then resample or stretch, then gain and fade envelope.
- **Track bus**: clips are summed. The bus has as many channels as the widest source on the track, so a mono clip on a stereo bus is copied to both channels.
- **Track chain**: the devices in order, then the Web Audio `StereoPannerNode` equal-power law (separate mono and stereo forms), then `volume`.
- **Master**: the sum of all tracks, times `master` gain, times trim or normalisation gain, then the output.
- **Mute and solo**: these behave as in the editor.
- **Mono output** (`--channels 1`) skips the panner and uses `(L+R)/2`, so a mono file converted to mono passes through unchanged.

Supported devices match `engine.js`:

| Type | Implementation |
| --- | --- |
| `filter` | The Web Audio lowpass biquad, using the specification's formula with Q in dB (`cutoff` 30–20000 Hz, clamped below 0.49 × the sample rate; `resonance` -6 to 16 dB). Exact. |
| `drive` | Pre-gain, the same 4097-point `tanh` curve with linear interpolation, then post-gain. Rendered **without** the browser's 2× oversampling, so the report always carries a warning about this approximation. |
| `delay` | Feedback delay with dry/wet mix and linear interpolation; `time` is in beats. Exact apart from the browser's 128-frame minimum delay in feedback loops, which a 0.0625-beat delay never reaches. |

Parameters are clamped to the editor's ranges. Any other device `type` is an **error**. This includes the newer editor devices `eq`, `compressor`, `limiter`, `reverb`, `chorus`, `flanger`, `phaser`, `tremolo`, `width` and `crusher`, as inserts. Enabled ones are rejected, because rendering without them would silently produce a different mix; disabled ones only pass audio through, so they are skipped with a warning. `inspect` lists such problems. `--bypass-unsupported` renders anyway and puts a `BYPASSED` warning in the report. Disabled devices pass audio through unchanged.

### How long mixes stay bounded

- A clip that plays once and forwards streams straight from its FFmpeg decoder (`-ss` seek, `-t` limit, optional `rubberband`, optional `-ar`).
- Clips with `repeats > 1`, and reversed clips, are processed once per unique (source, cue, span, speed, pitch, mode) into a raw f32 file in a private `0700` temporary directory. That file is read with positional reads. Reversing happens on disk in 8192-frame chunks.
- Speed changes without rubberband, and embedded sources whose rate differs from the output, use a built-in Kaiser-windowed sinc resampler (24 zero crossings, anti-aliased when slowing down or downsampling) with an exact fractional ratio. Unity-speed files are resampled by FFmpeg.
- Decoders start 2 s ahead of their clip and are killed and reaped when the clip ends or the program exits.
- Ctrl-C and SIGTERM stop cleanly. Outputs are written to a hidden `.name.partial-PID` file and renamed into place only after success. On failure, interruption or error the partial file and temporary directory are deleted. SIGKILL cannot be cleaned up after.

## Devices, playback and capture

- `--backend auto` picks the first available of `pw-cat`, `pacat`, ALSA (`aplay`/`arecord`, or FFmpeg's ALSA device when `/proc/asound` exists) and a running JACK server.
- `--rate`, `--channels` and `--buffer` (frames) map to each tool's options:
  - pw-cat `--latency=Nms`;
  - pacat `--latency-msec`;
  - aplay/arecord `--buffer-size`;
  - for JACK, the server's rate wins, and the ring buffer holds at least 4× the server period.
- `--device` is a PipeWire `node.name`, a PulseAudio sink or source name, an ALSA PCM (`plughw:1,0`, `default`) or a JACK port regular expression. It is always passed as a single `--opt=value` argument. No shell is involved anywhere.
- JACK uses a native client (`trackcraft:out_N` / `trackcraft:in_N`) with a lock-free ring buffer. It connects automatically to physical ports, or to the ports your `--device` regex matches, and reports xruns.
- Capture writes any output format and reports loudness. `--duration` bounds the recording; otherwise it runs until Ctrl-C, and the file is still finalised.
- `--backend lavfi --device '<filtergraph>'` captures from an FFmpeg test source. The tests use it to exercise the capture path without hardware.
- `devices` lists ALSA PCMs (from `/proc/asound/pcm`), PipeWire nodes (from `pw-dump`), PulseAudio sinks and sources (from `pactl`) and JACK ports, with a note on why each backend is unavailable.

## Limitations

- Pitch shifting and pitch-preserving stretch need FFmpeg's `rubberband` filter. Ratios must stay within 0.01–100. Rubberband output may differ from the browser, which has no pitch or stretch support of its own.
- `drive` lacks 2× oversampling (reported as a warning). Only `filter`, `drive` and `delay` are rendered; the shared room send works, other insert types are rejected (see above). Effect tails are cut at the arrangement end unless you pass `--tail`.
- Loudness follows ITU-R BS.1770-4 / EBU R128: K-weighting, 400 ms blocks with 75 % overlap, absolute and relative gates. Loudness range uses 3 s windows with a 100 ms hop and the 10th–95th percentiles. True peak is a 4× oversampled estimate (48-tap Kaiser FIR), not a certified meter.
- Mixes are mono or stereo. Sources with more than two channels are downmixed to stereo by FFmpeg. Playback and capture accept up to 32 channels.
- Durations of compressed files come from ffprobe. If a decoder delivers less audio than expected, the clip ends early with silence instead of failing.
- MP3 output carries the usual encoder delay and padding.
- The PipeWire, PulseAudio and ALSA command lines were written against those tools' documented options, but this build machine has no sound hardware or audio servers, so live playback and capture through them was not exercised here. Only device listing, error handling and the FFmpeg `lavfi` capture path are covered by tests. The JACK client was tested only for its "no server" handling.
- `.trackcraft` loop playback (`manifest.loop`) is a browser transport setting; renders always produce one pass.
