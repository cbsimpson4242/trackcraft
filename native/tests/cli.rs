// SPDX-License-Identifier: GPL-3.0-or-later
//! End-to-end tests of the trackcraft-native binary. Every fixture is
//! generated here into a private directory that is removed afterwards.

use serde_json::{json, Value};
use std::f64::consts::PI;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_trackcraft-native");

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let p = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("cli-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Dir(p)
    }
    fn p(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn have_ffmpeg() -> bool {
    let ok = |t: &str| Command::new(t).arg("-version").output().map(|o| o.status.success()).unwrap_or(false);
    let r = ok("ffmpeg") && ok("ffprobe");
    if !r {
        eprintln!("ffmpeg/ffprobe not found; skipping FFmpeg-dependent checks");
    }
    r
}

fn run(args: &[&str]) -> Output {
    Command::new(BIN).args(args).output().unwrap()
}

fn ok(args: &[&str]) -> Value {
    let o = run(args);
    assert!(o.status.success(), "{args:?} failed: {}", String::from_utf8_lossy(&o.stderr));
    serde_json::from_slice(&o.stdout).unwrap_or(Value::Null)
}

fn fails(args: &[&str]) -> String {
    let o = run(args);
    assert!(!o.status.success(), "{args:?} unexpectedly succeeded");
    String::from_utf8_lossy(&o.stderr).into_owned()
}

/// Interleaved float WAV.
fn write_wav(path: &Path, rate: u32, ch: usize, samples: &[f32]) {
    let mut b = Vec::new();
    let data = samples.len() * 4;
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&((36 + data) as u32).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&3u16.to_le_bytes());
    b.extend_from_slice(&(ch as u16).to_le_bytes());
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * ch as u32 * 4).to_le_bytes());
    b.extend_from_slice(&((ch * 4) as u16).to_le_bytes());
    b.extend_from_slice(&32u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&(data as u32).to_le_bytes());
    for s in samples {
        b.extend_from_slice(&s.to_le_bytes());
    }
    std::fs::write(path, b).unwrap();
}

/// Returns (rate, channels, interleaved samples) of a PCM/float WAV.
fn read_wav(path: &Path) -> (u32, usize, Vec<f32>) {
    let b = std::fs::read(path).unwrap();
    assert!(&b[0..4] == b"RIFF" && &b[8..12] == b"WAVE");
    let mut pos = 12;
    let (mut rate, mut ch, mut fmt, mut bits) = (0, 0, 0, 0);
    loop {
        let id = &b[pos..pos + 4];
        let len = u32::from_le_bytes(b[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let body = &b[pos + 8..];
        if id == b"fmt " {
            fmt = u16::from_le_bytes([body[0], body[1]]);
            ch = u16::from_le_bytes([body[2], body[3]]) as usize;
            rate = u32::from_le_bytes(body[4..8].try_into().unwrap());
            bits = u16::from_le_bytes([body[14], body[15]]);
        } else if id == b"data" {
            let d = &body[..len];
            let s = match (fmt, bits) {
                (3, 32) => d.chunks_exact(4).map(|x| f32::from_le_bytes(x.try_into().unwrap())).collect(),
                (1, 16) => d.chunks_exact(2).map(|x| i16::from_le_bytes([x[0], x[1]]) as f32 / 32768.0).collect(),
                (1, 24) => d.chunks_exact(3).map(|x| (i32::from_le_bytes([0, x[0], x[1], x[2]]) >> 8) as f32 / 8388608.0).collect(),
                _ => panic!("unexpected WAV format {fmt}/{bits}"),
            };
            return (rate, ch, s);
        }
        pos += 8 + len + (len & 1);
    }
}

/// `.trackcraft` file: TRKCRF01, u32 LE manifest length, JSON, planar f32.
fn write_trackcraft(path: &Path, manifest: &Value, sources: &[Vec<Vec<f32>>]) {
    let text = serde_json::to_vec(manifest).unwrap();
    let mut b = b"TRKCRF01".to_vec();
    b.extend_from_slice(&(text.len() as u32).to_le_bytes());
    b.extend_from_slice(&text);
    for s in sources {
        for ch in s {
            for v in ch {
                b.extend_from_slice(&v.to_le_bytes());
            }
        }
    }
    std::fs::write(path, b).unwrap();
}

fn ramp(n: usize) -> Vec<f32> {
    (0..n).map(|i| ((i % 1000) as f32 / 1000.0) - 0.5).collect()
}

fn sine(rate: u32, f: f64, amp: f64, n: usize) -> Vec<f32> {
    (0..n).map(|i| (amp * (2.0 * PI * f * i as f64 / rate as f64).sin()) as f32).collect()
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-5
}

fn assert_dir_has_only(dir: &Path, expect: &[&str]) {
    let mut names: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    let mut e: Vec<String> = expect.iter().map(|s| s.to_string()).collect();
    e.sort();
    assert_eq!(names, e, "unexpected files in {}", dir.display());
}

/// Device-style reads and the real CLI reopen the same two-track session.
/// A stateful insert must survive block boundaries, including a short last block.
#[test]
fn two_track_device_blocks_match_reopened_float_export() {
    use trackcraft_native::{mixer::BlockMixer, project, transport::Transport};

    let d = Dir::new("blocks");
    let session = d.p("session.trackcraft");
    let wav = d.p("mix.wav");
    let n = 12000;
    let sources = [vec![ramp(n)], vec![sine(48000, 331.0, 0.25, n)]];
    let source = json!({"channels":1, "rate":48000, "frames":n});
    for filtered in [false, true] {
        let manifest = json!({"bpm":120, "master":1, "sources":[source,source], "tracks":[
            {"name":"Ramp", "source":0, "length":0.5, "volume":1, "pan":-1},
            {"name":"Tone", "source":1, "length":0.5, "volume":1, "pan":1,
             "devices":[{"type":"filter", "enabled":filtered, "params":{"cutoff":240}}]}
        ]});
        write_trackcraft(&session, &manifest, &sources);
        let project = project::load(&session).unwrap();
        ok(&["render", session.to_str().unwrap(), "-o", wav.to_str().unwrap(), "--bits", "32f",
             "--buffer", "1024", "--overwrite", "--quiet"]);
        let (rate, channels, export) = read_wav(&wav);
        assert_eq!((rate, channels, export.len()), (48000, 2, n * 2));
        let mut right_changed = false;
        for (i, frame) in export.chunks_exact(2).enumerate() {
            assert!(close(frame[0], sources[0][0][i]));
            right_changed |= !close(frame[1], sources[1][0][i]);
        }
        assert_eq!(right_changed, filtered);
        for quantum in [64, 127, 256, 4096] {
            let mut mixer = BlockMixer::prepare(&project, rate, quantum, &[1, 1], channels, 1.0).unwrap();
            let mut cursor = Transport::new(0..n as i64).unwrap();
            let mut offset = 0;
            loop {
                let samples = mixer.process_timeline(&mut cursor, |track, span, dst| {
                    dst.copy_from_slice(&sources[track][0][span.start as usize..span.end as usize]);
                    Ok::<_, ()>(())
                }).unwrap();
                if samples.is_empty() {
                    break;
                }
                assert_eq!(samples, &export[offset..offset + samples.len()], "block {quantum} at {offset}");
                offset += samples.len();
            }
            assert_eq!(offset, export.len());
        }
    }
}

#[test]
fn legacy_trackcraft_renders_sample_exact() {
    let d = Dir::new("legacy");
    // 120 bpm: one beat = 0.5 s = 24000 frames at 48 kHz.
    let src = ramp(24000);
    let manifest = json!({"name": "Legacy", "bpm": 120, "loop": true, "master": 0.8,
        "sources": [{"channels": 1, "rate": 48000, "frames": 24000}],
        "tracks": [{"name": "Ramp", "color": "#ff7758", "start": 1, "length": 1, "repeats": 3, "volume": 0.5, "pan": 0,
                    "solo": false, "mute": false, "devices": [], "source": 0},
                   {"name": "Muted", "color": "#ffa943", "start": 0, "length": 1, "repeats": 8, "volume": 1, "pan": 0,
                    "solo": false, "mute": true, "devices": [{"type": "reverb", "enabled": true, "params": {}}], "source": 0}]});
    // Unsupported devices on a muted track still make the project unsupported.
    write_trackcraft(&d.p("p.trackcraft"), &manifest, &[vec![src.clone()]]);
    let msg = fails(&["render", d.p("p.trackcraft").to_str().unwrap(), "-o", d.p("x.wav").to_str().unwrap(), "--quiet"]);
    assert!(msg.contains("unsupported effect type 'reverb'"), "{msg}");
    let mut m2 = manifest.clone();
    m2["tracks"][1]["devices"] = json!([]);
    write_trackcraft(&d.p("p.trackcraft"), &m2, &[vec![src.clone()]]);
    let out = d.p("mix.wav");
    let r = ok(&["render", d.p("p.trackcraft").to_str().unwrap(), "-o", out.to_str().unwrap(), "--bits", "32f", "--quiet"]);
    // Like the browser export, the arrangement ends at the longest
    // placement, muted tracks included (8 beats).
    assert_eq!(r["frames"], 192000);
    assert_eq!(r["sampleRate"], 48000);
    let (rate, ch, s) = read_wav(&out);
    assert_eq!((rate, ch, s.len()), (48000, 2, 384000));
    assert!(s[192000..].iter().all(|v| *v == 0.0));
    let g = (0.5 * 0.8 * 0.5f64.sqrt()) as f32;
    for f in 0..24000 {
        assert_eq!(s[2 * f], 0.0);
    }
    for f in 24000..96000 {
        let want = src[(f - 24000) % 24000] * g;
        assert!(close(s[2 * f], want) && close(s[2 * f + 1], want), "frame {f}: {} vs {want}", s[2 * f]);
    }
    assert_dir_has_only(&d.0, &["mix.wav", "p.trackcraft"]);
}

#[test]
fn clips_format_offsets_reverse_fades_and_pan() {
    let d = Dir::new("clips");
    let src = ramp(48000); // 1 s mono = 2 beats at 120 bpm
    let manifest = json!({"name": "Clips", "bpm": 120, "master": 1,
        "sources": [{"channels": 1, "rate": 48000, "frames": 48000}],
        "tracks": [
          {"name": "Fwd", "color": "#ff7758", "volume": 1, "pan": -1, "devices": [],
           "clips": [{"source": 0, "start": 0, "length": 2, "offset": 0.5, "duration": 0.5, "repeats": 2, "gain": 1,
                      "fadeIn": 0, "fadeOut": 0, "pitch": 0, "reverse": false, "stretch": false}]},
          {"name": "Rev", "color": "#ffa943", "volume": 1, "pan": 1, "devices": [],
           "clips": [{"source": 0, "start": 0, "length": 2, "offset": 1, "duration": 1, "repeats": 1, "gain": 0.5,
                      "fadeIn": 0, "fadeOut": 0.5, "pitch": 0, "reverse": true, "stretch": false}]}]});
    write_trackcraft(&d.p("c.trackcraft"), &manifest, &[vec![src.clone()]]);
    let out = d.p("c.wav");
    let r = ok(&["render", d.p("c.trackcraft").to_str().unwrap(), "-o", out.to_str().unwrap(), "--bits", "32f", "--quiet"]);
    assert_eq!(r["frames"], 24000);
    let (_, _, s) = read_wav(&out);
    // Left: source frames 12000..24000 twice (offset 0.5 beat = 0.25 s).
    for f in 0..24000 {
        let want = src[12000 + f % 12000];
        assert!(close(s[2 * f], want), "L frame {f}: {} vs {want}", s[2 * f]);
    }
    // Right: the editor reverses the whole source and then applies the
    // offset, so offset 1 beat of a reversed 2-beat source plays original
    // frames 23999 down to 0. Gain 0.5, 0.25 s linear fade out.
    for f in [0usize, 5000, 11999, 12000, 18000, 23999] {
        let raw = src[23999 - f];
        let fade = (((24000 - f) as f32) / 12000.0).min(1.0);
        let want = raw * 0.5 * fade;
        assert!((s[2 * f + 1] - want).abs() < 2e-4, "R frame {f}: {} vs {want}", s[2 * f + 1]);
    }
}

#[test]
fn varispeed_and_solo() {
    let d = Dir::new("varispeed");
    let rate = 48000;
    let manifest = json!({"name": "Speed", "bpm": 120, "master": 1,
        "sources": [{"channels": 1, "rate": 48000, "frames": 24000}, {"channels": 1, "rate": 48000, "frames": 24000}],
        "tracks": [
          {"name": "Slow", "color": "#ff7758", "volume": 1, "pan": 0, "solo": true, "devices": [], "source": 0, "start": 0, "length": 2, "repeats": 1},
          {"name": "Other", "color": "#ffa943", "volume": 1, "pan": 0, "devices": [], "source": 1, "start": 0, "length": 1, "repeats": 2}]});
    write_trackcraft(&d.p("v.trackcraft"), &manifest, &[vec![sine(rate, 1000.0, 0.5, 24000)], vec![vec![0.9; 24000]]]);
    let out = d.p("v.wav");
    let r = ok(&["render", d.p("v.trackcraft").to_str().unwrap(), "-o", out.to_str().unwrap(), "--bits", "32f", "--channels", "1", "--quiet"]);
    assert_eq!(r["frames"], 48000);
    let (_, ch, s) = read_wav(&out);
    assert_eq!(ch, 1);
    // Length 2 beats for a 1-beat source: half speed, an octave down (500 Hz).
    let mid = &s[4800..43200];
    let zc = mid.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count() as f64 / (mid.len() as f64 / 48000.0);
    assert!((zc - 500.0).abs() < 3.0, "{zc}");
    let peak = mid.iter().fold(0f32, |a, b| a.max(b.abs()));
    assert!((peak - 0.5).abs() < 0.01, "solo track only, unity mono: {peak}");
}

#[test]
fn effects_are_applied_and_unknown_ones_flagged() {
    let d = Dir::new("effects");
    let rate = 48000;
    let mk = |devices: Value| {
        json!({"name": "Fx", "bpm": 120, "master": 1, "sources": [{"channels": 1, "rate": 48000, "frames": 48000}],
          "tracks": [{"name": "T", "color": "#ff7758", "volume": 1, "pan": 0, "devices": devices, "source": 0, "start": 0, "length": 2, "repeats": 1}]})
    };
    let src = vec![sine(rate, 9000.0, 0.5, 48000)];
    write_trackcraft(&d.p("f.trackcraft"), &mk(json!([{"type": "filter", "enabled": true, "params": {"cutoff": 400, "resonance": 0}},
                                                       {"type": "drive", "enabled": true, "params": {"drive": 3, "output": -3}}])), &[src.clone()]);
    let r = ok(&["render", d.p("f.trackcraft").to_str().unwrap(), "--analyze-only", "--quiet"]);
    assert!(r["loudness"]["samplePeakDbfs"].as_f64().unwrap() < -30.0, "{r}");
    assert!(r["warnings"].as_array().unwrap().iter().any(|w| w.as_str().unwrap().contains("oversampling")));
    // Disabled devices pass audio through.
    write_trackcraft(&d.p("f.trackcraft"), &mk(json!([{"type": "filter", "enabled": false, "params": {"cutoff": 400}}])), &[src.clone()]);
    let r = ok(&["render", d.p("f.trackcraft").to_str().unwrap(), "--analyze-only", "--quiet"]);
    assert!(r["loudness"]["samplePeakDbfs"].as_f64().unwrap() > -9.5);
    write_trackcraft(&d.p("f.trackcraft"), &mk(json!([{"type": "chorus", "params": {}}])), &[src.clone()]);
    let o = run(&["inspect", d.p("f.trackcraft").to_str().unwrap()]);
    assert!(!o.status.success());
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert!(v["errors"][0].as_str().unwrap().contains("chorus"));
    let r = ok(&["render", d.p("f.trackcraft").to_str().unwrap(), "--analyze-only", "--quiet", "--bypass-unsupported"]);
    assert!(r["warnings"][0].as_str().unwrap().contains("BYPASSED"));
}

#[test]
fn corrupt_projects_are_rejected_and_leave_nothing_behind() {
    let d = Dir::new("corrupt");
    let manifest = json!({"name": "Bad", "bpm": 120, "sources": [{"channels": 1, "rate": 48000, "frames": 1000}],
        "tracks": [{"name": "T", "source": 0, "length": 1, "start": 0, "repeats": 1, "devices": []}]});
    write_trackcraft(&d.p("short.trackcraft"), &manifest, &[vec![vec![0.0; 999]]]);
    let msg = fails(&["render", d.p("short.trackcraft").to_str().unwrap(), "-o", d.p("o.wav").to_str().unwrap()]);
    assert!(msg.contains("truncated"), "{msg}");
    std::fs::write(d.p("junk.trackcraft"), b"NOTRACKCRAFT").unwrap();
    fails(&["inspect", d.p("junk.trackcraft").to_str().unwrap()]);
    let mut bad = manifest.clone();
    bad["tracks"][0]["clips"] = json!([{"source": 0, "length": 1, "offset": 0.8, "duration": 0.5}]);
    write_trackcraft(&d.p("bad.trackcraft"), &bad, &[vec![vec![0.0; 1000]]]);
    let msg = fails(&["render", d.p("bad.trackcraft").to_str().unwrap(), "-o", d.p("o.wav").to_str().unwrap()]);
    assert!(msg.contains("exceeds the source length"), "{msg}");
    // Existing outputs are protected; failed renders leave no partial files.
    write_trackcraft(&d.p("good.trackcraft"), &manifest, &[vec![vec![0.1; 1000]]]);
    std::fs::write(d.p("exists.wav"), b"keep").unwrap();
    fails(&["render", d.p("good.trackcraft").to_str().unwrap(), "-o", d.p("exists.wav").to_str().unwrap()]);
    assert_eq!(std::fs::read(d.p("exists.wav")).unwrap(), b"keep");
    fails(&["render", d.p("good.trackcraft").to_str().unwrap(), "-o", d.p("o.xyz").to_str().unwrap()]);
    let tmp = d.p("tmp");
    std::fs::create_dir(&tmp).unwrap();
    ok(&["render", d.p("good.trackcraft").to_str().unwrap(), "-o", d.p("good.wav").to_str().unwrap(), "--temp-dir", tmp.to_str().unwrap(), "--quiet"]);
    assert_dir_has_only(&tmp, &[]);
    assert_dir_has_only(&d.0, &["bad.trackcraft", "exists.wav", "good.trackcraft", "good.wav", "junk.trackcraft", "short.trackcraft", "tmp"]);
}

#[test]
fn playlist_with_ffmpeg_sources_rubberband_normalisation_and_formats() {
    if !have_ffmpeg() {
        return;
    }
    let d = Dir::new("playlist");
    let rate = 44100;
    // 4 s stereo 1 kHz at 44.1 kHz and a 2 s mono 500 Hz loop at 48 kHz.
    let a: Vec<f32> = sine(rate, 1000.0, 0.25, 4 * 44100).iter().flat_map(|v| [*v, *v]).collect();
    write_wav(&d.p("a.wav"), 44100, 2, &a);
    write_wav(&d.p("b.wav"), 48000, 1, &sine(48000, 500.0, 0.25, 96000));
    let ff = |args: &[&str]| assert!(Command::new("ffmpeg").args(["-v", "error", "-y"]).args(args).status().unwrap().success());
    ff(&["-i", d.p("a.wav").to_str().unwrap(), "-c:a", "flac", d.p("a.flac").to_str().unwrap()]);
    let pl = json!({"name": "Mix", "bpm": 120, "sampleRate": 48000,
        "tracks": [
          {"name": "Bed", "clips": [{"file": "a.flac", "start": 0.5, "cue": 1, "duration": 2, "fadeIn": 0.25, "fadeOut": 0.25}]},
          {"name": "Loop", "volumeDb": -3, "pan": 0.25, "clips": [
              {"file": "b.wav", "start": 0, "duration": 1, "repeats": 3, "sourceBpm": 100, "pitch": -2},
              {"file": "b.wav", "start": 3, "stretch": false, "speed": 2}]}],
        "sequence": [{"file": "a.flac", "duration": 1}, {"file": "b.wav", "duration": 1, "crossfade": 0.5}]});
    std::fs::write(d.p("mix.json"), serde_json::to_vec(&pl).unwrap()).unwrap();
    let v = ok(&["inspect", d.p("mix.json").to_str().unwrap()]);
    assert!((v["endSeconds"].as_f64().unwrap() - 4.0).abs() < 1e-6, "{v}");
    let seq = &v["tracks"][2]["clips"];
    assert!((seq[1]["start"].as_f64().unwrap() - 0.5).abs() < 1e-9 && (seq[0]["fadeOut"].as_f64().unwrap() - 0.5).abs() < 1e-9);
    let r = ok(&["render", d.p("mix.json").to_str().unwrap(), "-o", d.p("mix.wav").to_str().unwrap(), "--normalize-lufs", "-20", "--true-peak",
                 "--stems", d.p("stems").to_str().unwrap(), "--quiet"]);
    assert_eq!(r["frames"], 192000);
    assert!((r["loudness"]["integratedLufs"].as_f64().unwrap() + 20.0).abs() < 0.15, "{r}");
    assert_eq!(r["normalization"]["limitedByCeiling"], false);
    assert_eq!(r["stems"].as_array().unwrap().len(), 3);
    assert_eq!(r["cachedSegments"], 1);
    // Stems sum to the mix.
    let (_, _, mix) = read_wav(&d.p("mix.wav"));
    let stems: Vec<Vec<f32>> = ["01-Bed.wav", "02-Loop.wav", "03-Sequence.wav"].iter().map(|n| read_wav(&d.p("stems").join(n)).2).collect();
    for i in (0..mix.len()).step_by(997) {
        let sum: f32 = stems.iter().map(|s| s[i]).sum();
        assert!((sum - mix[i]).abs() < 1e-4, "sample {i}: {sum} vs {}", mix[i]);
    }
    // A loud target is held back by the ceiling and reported.
    let r = ok(&["render", d.p("mix.json").to_str().unwrap(), "--analyze-only", "--normalize-lufs", "-3", "--ceiling", "-1", "--quiet"]);
    assert_eq!(r["normalization"]["limitedByCeiling"], true);
    assert!((r["loudness"]["samplePeakDbfs"].as_f64().unwrap() + 1.0).abs() < 0.05, "{r}");
    // Encoded outputs.
    for (name, extra) in [("m.flac", vec!["--bits", "16"]), ("m.mp3", vec!["--mp3-bitrate", "192"])] {
        let mut args: Vec<String> = vec!["render".into(), d.p("mix.json").to_str().unwrap().into(), "-o".into(), d.p(name).to_str().unwrap().into(), "--quiet".into()];
        args.extend(extra.iter().map(|s| s.to_string()));
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let r = ok(&refs);
        let p = ok(&["probe", d.p(name).to_str().unwrap()]);
        assert!((p["durationSeconds"].as_f64().unwrap() - 4.0).abs() < 0.08, "{name}: {p}");
        let a = ok(&["analyze", d.p(name).to_str().unwrap()]);
        let (x, y) = (a["loudness"]["integratedLufs"].as_f64().unwrap(), r["loudness"]["integratedLufs"].as_f64().unwrap());
        // MP3 adds encoder delay and a lowpass; FLAC is lossless.
        let tol = if name.ends_with(".mp3") { 0.5 } else { 0.05 };
        assert!((x - y).abs() < tol, "{name}: decoded {x} vs rendered {y}");
    }
    // Range render and raw stdout.
    let o = Command::new(BIN).args(["render", d.p("mix.json").to_str().unwrap(), "-o", "-", "--from", "1", "--to", "4b", "--quiet"]).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(o.stdout.len(), 48000 * 2 * 4);
}

#[test]
fn unpack_round_trip_matches_direct_render() {
    if !have_ffmpeg() {
        return;
    }
    let d = Dir::new("unpack");
    let src = sine(48000, 300.0, 0.4, 24000);
    let manifest = json!({"name": "Round", "bpm": 120, "master": 0.9, "sources": [{"channels": 1, "rate": 48000, "frames": 24000}],
        "tracks": [{"name": "T", "color": "#ff7758", "volume": 0.7, "pan": 0.3, "devices": [{"type": "delay", "enabled": true, "params": {"time": 0.25}}],
                    "source": 0, "start": 2, "length": 1, "repeats": 4}]});
    write_trackcraft(&d.p("r.trackcraft"), &manifest, &[vec![src]]);
    ok(&["unpack", d.p("r.trackcraft").to_str().unwrap(), d.p("out").to_str().unwrap()]);
    ok(&["render", d.p("r.trackcraft").to_str().unwrap(), "-o", d.p("direct.wav").to_str().unwrap(), "--bits", "32f", "--quiet"]);
    ok(&["render", d.p("out/project.json").to_str().unwrap(), "-o", d.p("unpacked.wav").to_str().unwrap(), "--bits", "32f", "--quiet"]);
    let (_, _, a) = read_wav(&d.p("direct.wav"));
    let (_, _, b) = read_wav(&d.p("unpacked.wav"));
    assert_eq!(a.len(), b.len());
    let worst = a.iter().zip(&b).map(|(x, y)| (x - y).abs()).fold(0f32, f32::max);
    assert!(worst < 1e-6, "{worst}");
}

#[test]
fn capture_devices_and_playback_errors() {
    let d = Dir::new("capture");
    let v = ok(&["devices"]);
    assert_eq!(v.as_array().unwrap().len(), 4);
    let msg = fails(&["play", "nonexistent.json", "--backend", "nope"]);
    assert!(msg.contains("nonexistent") || msg.contains("unknown backend"), "{msg}");
    if !have_ffmpeg() {
        return;
    }
    let r = ok(&["capture", "--backend", "lavfi", "--device", "aevalsrc=0.5*sin(2*PI*1000*t)|0.5*sin(2*PI*1000*t):s=44100", "--rate", "44100", "--channels", "2",
                 "--duration", "1.5", "-o", d.p("cap.wav").to_str().unwrap()]);
    assert_eq!(r["frames"], 66150);
    let (rate, ch, s) = read_wav(&d.p("cap.wav"));
    assert_eq!((rate, ch, s.len()), (44100, 2, 132300));
    assert!((r["loudness"]["samplePeakDbfs"].as_f64().unwrap() + 6.02).abs() < 0.1, "{r}");
    // JACK without a server is a clear error, not a hang.
    let o = run(&["capture", "--backend", "jack", "--duration", "1", "-o", d.p("j.wav").to_str().unwrap()]);
    if !o.status.success() {
        let e = String::from_utf8_lossy(&o.stderr);
        assert!(e.contains("JACK"), "{e}");
        assert!(!d.p("j.wav").exists());
    }
}

#[test]
fn phase_mono_automation_and_send() {
    let d = Dir::new("trackopts");
    let n = 48000;
    let l: Vec<f32> = vec![0.6; n];
    let r: Vec<f32> = vec![0.2; n];
    let mk = |send: f64| json!({"name": "Opts", "bpm": 120, "master": 1, "range": [1, 2],
        "sources": [{"channels": 2, "rate": 48000, "frames": n}],
        "tracks": [{"name": "T", "color": "#ff7758", "volume": 1, "pan": 0, "phase": true, "mono": true, "send": send, "devices": [],
                    "automation": [{"beat": 0, "value": 0}, {"beat": 2, "value": 1}],
                    "clips": [{"source": 0, "start": 0, "length": 2, "offset": 0, "duration": 2, "repeats": 1}]}]});
    write_trackcraft(&d.p("o.trackcraft"), &mk(0.0), &[vec![l, r]]);
    let out = d.p("o.wav");
    ok(&["render", d.p("o.trackcraft").to_str().unwrap(), "-o", out.to_str().unwrap(), "--bits", "32f", "--quiet"]);
    let (_, _, s) = read_wav(&out);
    // Mono input (0.6+0.2)/2 = 0.4, inverted, centre-panned mono (x0.7071),
    // times the automation ramp 0 -> 1 over the second.
    for f in [0usize, 12000, 24000, 47999] {
        let want = -0.4 * 0.5f32.sqrt() * (f as f32 / 48000.0);
        assert!((s[2 * f] - want).abs() < 1e-4 && (s[2 * f + 1] - want).abs() < 1e-4, "frame {f}: {} vs {want}", s[2 * f]);
    }
    let r = ok(&["render", d.p("o.trackcraft").to_str().unwrap(), "--analyze-only", "--project-range", "--quiet"]);
    assert_eq!(r["frames"], 24000);
    write_trackcraft(&d.p("o.trackcraft"), &mk(0.5), &[vec![vec![0.6; n], vec![0.2; n]]]);
    ok(&["render", d.p("o.trackcraft").to_str().unwrap(), "-o", d.p("wet.wav").to_str().unwrap(), "--bits", "32f", "--tail", "2", "--quiet"]);
    let (_, _, wet) = read_wav(&d.p("wet.wav"));
    assert_eq!(wet.len(), 6*n);
    assert!(wet[2*n..3*n].iter().any(|v|v.abs()>0.001));
    assert!(wet[5*n+30000..].iter().all(|v|v.abs()<1e-5));
}
