# TrackCraft command-line tools

Optional Linux command-line add-ons for moving TrackCraft projects in and out
of other software. They need only **Python 3 (standard library)**. **FFmpeg**
(`ffmpeg` and `ffprobe` on `PATH`) is used for plugin rendering, stem files and
non-WAV audio. The tools have no web UI, start no servers, make no network
connections and never change system settings.

These tools give **partial** interoperability. They do not promise full
compatibility with any other application. Whenever something cannot be carried
across, they print a `WARNING:` line on stderr.

| Tool | What it does |
| --- | --- |
| `dawproject.py` | `.trackcraft` ⇄ [DAWproject](https://github.com/bitwig/dawproject) `.dawproject` ZIP |
| `plugins.py` | Scan LADSPA, LV2 and CLAP plugins; render audio offline through LADSPA/LV2 |
| `dj.py` | Read Traktor `.nml` crates and cue points; extract NI Stem (`.stem.mp4`) files |
| `trackcraft_io.py` | Shared library: `.trackcraft` and WAV reading/writing |

Every tool refuses to overwrite an existing output unless you pass `--force`,
and writes through a temporary file so a failed run never leaves half a file.

## The `.trackcraft` format handled here

`TRKCRF01` magic, a little-endian `uint32` manifest length, a UTF-8 JSON
manifest, then planar Float32LE audio for each entry of `manifest.sources`.
The tools read and write these optional extensions (all times in beats):

* `track.clips: [{source, start, length, offset, duration, repeats, fadeIn, fadeOut, gain, pitch, reverse, stretch, name}]`
  — `length` is the full source length in beats, `duration` the part played on
  each repeat starting at `offset`. `track.source`/`start`/`length`/`repeats`
  mirror the first clip so older TrackCraft builds still open the file.
* `track.automation: [{beat, value}]` — track gain automation.
* `manifest.markers: [{beat, name}]`.

Limits match the browser engine: mono or stereo sources, 8–192 kHz, at most 10
minutes per source, 512 sources, 48 tracks, 256 MiB audio, 8 MiB manifest.

## DAWproject

```sh
python3 tools/dawproject.py export song.trackcraft song.dawproject
python3 tools/dawproject.py import song.dawproject song.trackcraft
python3 tools/dawproject.py inspect song.dawproject
python3 tools/dawproject.py export --strict song.trackcraft song.dawproject   # exit 3, nothing written, if anything is lost
```

Mapping: tempo, track name/colour/volume/pan/mute/solo, master volume, audio
clips (position, play start, loop repeats, fades, linear warp), volume
automation and arrangement markers. Audio is stored as 32-bit float WAV, so
samples survive a round trip exactly.

What is **not** carried over, with a warning:

* TrackCraft built-in effects, clip gain, pitch and reverse have no DAWproject
  1.0 equivalent. They are stored in a `trackcraft:` JSON `comment` attribute,
  so a TrackCraft → DAWproject → TrackCraft round trip keeps them, but other
  DAWs ignore them.
* On import: MIDI/note clips, nested clip containers, clip launcher scenes,
  plugin devices, sends, bus routing, tempo automation, time signatures other
  than 4/4, multi-point warps (reduced to one linear stretch), partial loop
  passes, audio outside the archive, non-volume automation, and empty tracks.
* Older TrackCraft builds without multi-clip support play only the first clip
  of each track, untrimmed.

Archive safety on import: members are read in memory by name (never
extracted), and the importer refuses absolute paths, `..`, symbolic links,
encrypted or unusually compressed members, more than 2048 members, more than
1 GiB expanded or 512 MiB per member, compression ratios above 200:1 for
members larger than 1 MiB, duplicate names, and XML with a DTD or entities.
Non-WAV audio (FLAC and others) is decoded by FFmpeg from a private temporary
folder with a time limit.

## Plugins

```sh
python3 tools/plugins.py scan                         # LADSPA_PATH/LV2_PATH/CLAP_PATH, else system folders
python3 tools/plugins.py scan --ladspa-path ~/.ladspa --clap-path ~/.clap --json
python3 tools/plugins.py info --ladspa /usr/lib/ladspa/amp.so
python3 tools/plugins.py render in.wav out.wav --ladspa /usr/lib/ladspa/amp.so --label amp_mono --param Gain=0.5
python3 tools/plugins.py render in.wav out.wav --ladspa plugin.so --engine ctypes --param 0=0.5
python3 tools/plugins.py render in.flac out.wav --lv2 http://example.org/plugin --param gain=0.5
```

* Each LADSPA and CLAP binary is loaded in its own child Python process
  (`python3 -I`) with a timeout (`--timeout`, default 20 s per binary), so a
  plugin that crashes or hangs is reported and the scan continues. **This is
  crash isolation, not a sandbox**: loading a plugin runs its code. Only scan
  and render plugins you trust.
* LV2 bundles are scanned by reading their Turtle text only (best effort: URI,
  name, input control symbols and ranges). Nothing is loaded.
* CLAP scanning reads `clap_entry` and the plugin factory descriptors (id,
  name, vendor, version, features). See print_fx.py below for separate offline rendering.
* `--param` accepts a port name, a port index or FFmpeg's `cN` name for
  LADSPA, and a control symbol for LV2. Unknown names are an error; values
  outside the advertised range produce a warning.
* Rendering: `--engine ffmpeg` (default) uses FFmpeg's `ladspa`/`lv2` filters
  and accepts any input/output FFmpeg handles; WAV output is 32-bit float.
  `--engine ctypes` is a small built-in LADSPA host for WAV in/out (mono
  plugins are run once per channel). `--timeout` (default 300 s) bounds the
  whole render.
* User plugin folders under your home directory are scanned only when you
  name them or set the environment variables.

## DJ libraries

```sh
python3 tools/dj.py nml-crates collection.nml
python3 tools/dj.py nml-cues collection.nml --crate "Sets/Warmup" --csv
python3 tools/dj.py nml-markers collection.nml --match "Artist - Title" --from-grid \
    --project song.trackcraft --out song-with-cues.trackcraft
python3 tools/dj.py stem-info track.stem.mp4
python3 tools/dj.py stem-extract track.stem.mp4 stems/ --trackcraft stems.trackcraft --bpm 124
```

* NML files are only read. Pass an exported copy of your collection if you
  prefer; nothing is written back to Traktor.
* `nml-markers` converts cue points (milliseconds) to TrackCraft markers at
  the project tempo. `--from-grid` measures from the first beatgrid marker,
  `--offset` shifts by beats, `--types` selects cue kinds. The track's own BPM
  is not used for conversion; a warning is shown when it differs.
* `stem-extract` writes each stem stream to a 32-bit float WAV and can build a
  `.trackcraft` with one track per stem. Stem names come from the file's `stem`
  metadata box when present. Stems are downmixed or upmixed to stereo.
* For DeckCraft stem folders and clock following see [the bridge](../bridge/README.md).

## Tests

From the repository root:

```sh
python3 -m unittest discover -s tools/tests -v
```

The suite generates all audio in memory, compiles three tiny C fixtures (a
LADSPA gain, a CLAP descriptor-only binary and a deliberately crashing LADSPA
binary) with `cc` into a temporary folder, and builds a five-stream stem file
with FFmpeg. Plugin tests are skipped without a C compiler, FFmpeg tests
without FFmpeg. All output goes to temporary folders that are removed
afterwards. Typical run time is a few seconds.

Covered: `.trackcraft` and WAV byte round trips; DAWproject export → import
round trip of clips, automation, markers, mixer and exact audio; `--strict`
mode; rejection of path traversal, absolute references, symlinks, entity
expansion and compression bombs; foreign-project warnings and unit
conversion; FLAC via FFmpeg; plugin scan of all three formats; crash
isolation; LADSPA rendering via both engines with parameter control; Traktor
crates, cues, CSV and marker import; stem extraction.

## Print a stereo CLAP or VST3 effect

Use only plugins you trust. Native plugins run with your account permissions. The rendering process is separate from the editor. It has a three-minute timeout and no sandbox. An incompatible plugin can still crash that process. These commands create new WAV files. Drag the resulting stem back onto a fresh lane with the original muted.

For CLAP, use a C++17 compiler and headers from the [CLAP SDK](https://github.com/free-audio/clap/tree/1.2.6). Start at the repository root.

    c++ -std=c++17 -O2 -I/path/to/clap/include tools/clap.cpp -ldl -o tools/trackcraft-clap
    python3 tools/plugins.py info --clap /path/to/ZaMultiCompX2.clap
    python3 tools/print_fx.py /path/to/ZaMultiCompX2.clap stem.wav printed.wav --id com.zamaudio.ZaMultiCompX2

The CLAP helper supports a stereo effect with an optional silent auxiliary input. It compensates up to ten seconds of reported plugin latency. It supplies a fixed 120 BPM transport. If an effect requires more than two restarts or does not support offline processing, choose another effect.

For VST3, use the optional [Pedalboard host](https://spotify.github.io/pedalboard/reference/pedalboard.html) in a separate Python environment.

    python3 -m venv fx-env
    fx-env/bin/python -m pip install pedalboard==0.9.26
    fx-env/bin/python tools/print_fx.py /path/to/ZaMultiCompX2.vst3 stem.wav printed.wav

Both paths print default effect settings at 48 kHz stereo, retain input duration and trim effect tails. Allow extra silence at the end of the input if needed. Each render is limited to ten minutes. VST3 loads the entire signal into memory. There is no support yet for plugin editors, plugin instruments or live inserts.
