#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Smoke test for trackcraft-native: offline build, tool report, device
# listing, and a real one-hour streamed render from an FFmpeg-generated
# fixture with loudness normalisation. All media lives in a private
# temporary directory that is removed on exit; the script fails if the
# engine leaves temporary files behind.
#
#   native/tests/smoke.sh            # full run, about 30-60 s
#   native/tests/smoke.sh --quick    # 10-minute mix instead of one hour
set -eu

here=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
seconds=3600
[ "${1:-}" = "--quick" ] && seconds=600

for t in cargo ffmpeg ffprobe; do
    command -v "$t" >/dev/null 2>&1 || { echo "smoke: $t not found in PATH" >&2; exit 1; }
done

work=$(mktemp -d "${TMPDIR:-/tmp}/trackcraft-smoke.XXXXXX")
cleanup() { rm -rf -- "$work"; }
trap cleanup EXIT INT TERM
mkdir "$work/engine-tmp"

echo "== build (offline)"
cargo build --release --offline --quiet --manifest-path "$here/Cargo.toml"
bin="$here/target/release/trackcraft-native"
"$bin" version

echo "== doctor and devices"
"$bin" doctor > "$work/doctor.json"
"$bin" devices > "$work/devices.json"
grep -q '"rubberband": true' "$work/doctor.json" || echo "note: FFmpeg lacks rubberband; pitch/stretch clips will fail"

echo "== fixtures ($seconds s streamed source)"
ffmpeg -nostdin -v error -f lavfi -i "sine=frequency=220:sample_rate=44100:duration=$seconds" \
       -f lavfi -i "sine=frequency=331:sample_rate=44100:duration=$seconds" \
       -filter_complex "[0][1]amerge=inputs=2,volume=0.4" -c:a flac "$work/long.flac"
ffmpeg -nostdin -v error -f lavfi -i "aevalsrc=0.3*sin(2*PI*660*t)*exp(-6*mod(t\,0.5)):s=48000:d=4" "$work/loop.wav"
ffmpeg -nostdin -v error -f lavfi -i "sine=frequency=990:sample_rate=48000:duration=8" -c:a libmp3lame -b:a 128k "$work/sting.mp3"
repeats=$((seconds / 4))
cat > "$work/hour.json" <<EOF
{
  "name": "Smoke mix",
  "bpm": 120,
  "sampleRate": 48000,
  "tracks": [
    {"name": "Bed", "volumeDb": -2,
     "clips": [{"file": "long.flac", "fadeIn": 10, "fadeOut": 20}]},
    {"name": "Loop", "pan": -0.3,
     "devices": [{"type": "filter", "params": {"cutoff": 3000, "resonance": 2}},
                 {"type": "delay", "params": {"time": 0.75, "feedback": 30, "mix": 20}}],
     "clips": [{"file": "loop.wav", "start": 0, "repeats": $repeats}]},
    {"name": "Stings", "pan": 0.4,
     "clips": [{"file": "sting.mp3", "start": 60, "cue": 1, "duration": 4, "pitch": 3, "fadeOut": 1},
               {"file": "sting.mp3", "start": 300, "sourceBpm": 100, "duration": 5, "reverse": true}]}
  ]
}
EOF

echo "== render $seconds s mix (two-pass loudness normalisation)"
TMPDIR="$work/engine-tmp" "$bin" render "$work/hour.json" -o "$work/hour.flac" --bits 16 \
    --normalize-lufs -16 --report "$work/report.json" --quiet > /dev/null
frames=$((seconds * 48000))
grep -q "\"frames\": $frames," "$work/report.json" || { echo "smoke: wrong frame count"; cat "$work/report.json"; exit 1; }
"$bin" probe "$work/hour.flac" > "$work/probe.json"
grep -q "\"durationSeconds\": $seconds.0" "$work/probe.json" || { echo "smoke: wrong duration"; cat "$work/probe.json"; exit 1; }
"$bin" analyze "$work/hour.flac" > "$work/analyze.json"
lufs=$(sed -n 's/.*"integratedLufs": \(-*[0-9.]*\).*/\1/p' "$work/analyze.json")
awk -v l="$lufs" 'BEGIN { exit !(l > -16.3 && l < -15.7) }' || { echo "smoke: loudness $lufs not near -16"; exit 1; }
sed -n 's/^  "\(duration\|elapsedSeconds\|realtimeFactor\|peakConcurrentDecoders\|cachedSegments\)": \(.*\),$/  \1: \2/p' "$work/report.json"
echo "  decoded integrated loudness: $lufs LUFS"

echo "== playback without a device fails cleanly"
if "$bin" play "$work/hour.json" --backend jack --to 1 >/dev/null 2>"$work/play.err"; then
    echo "  (a JACK server is running; played one second)"
else
    grep -q JACK "$work/play.err" && echo "  ok: $(cat "$work/play.err")"
fi

echo "== no leftovers"
if [ -n "$(ls -A "$work/engine-tmp")" ]; then
    echo "smoke: engine left temporary files:"; ls -la "$work/engine-tmp"; exit 1
fi
if ls -a "$work" | grep -q '\.partial-'; then
    echo "smoke: partial output left behind"; exit 1
fi
echo "smoke: OK"
