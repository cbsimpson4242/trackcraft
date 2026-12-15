// SPDX-License-Identifier: GPL-3.0-or-later
//! Project model shared by `.trackcraft` files, JSON playlists and plain audio
//! files. Everything is resolved to seconds on load so the renderer never has
//! to think in beats.

use crate::bail;
use crate::media;
use crate::util::{err, Error, Result};
use serde_json::{Map, Value};
use std::fs::File;
use std::io::Read;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};

pub const MAGIC: &[u8; 8] = b"TRKCRF01";
pub const MAX_MANIFEST: u32 = 1_048_576;

#[derive(Clone, Debug)]
pub enum SourceKind {
    /// A local audio file decoded through FFmpeg.
    File(PathBuf),
    /// Planar little-endian f32 audio stored inside a `.trackcraft` file.
    Embedded { file: PathBuf, offset: u64 },
}

#[derive(Clone, Debug)]
pub struct Source {
    pub kind: SourceKind,
    pub label: String,
    pub rate: u32,
    /// Channels in the container. Decoding uses min(channels, 2).
    pub channels: u16,
    /// Exact frame count when known (embedded audio).
    pub frames: Option<u64>,
    pub duration: f64,
}

impl Source {
    pub fn decode_channels(&self) -> usize {
        (self.channels as usize).clamp(1, 2)
    }
}

#[derive(Clone, Debug)]
pub struct Device {
    pub kind: String,
    pub enabled: bool,
    pub params: Map<String, Value>,
}

#[derive(Clone, Debug)]
pub struct Clip {
    pub source: usize,
    /// Timeline start, seconds.
    pub start: f64,
    /// Source position of each repetition, seconds of the original audio.
    pub src_offset: f64,
    /// Source seconds consumed by each repetition.
    pub src_len: f64,
    /// Source seconds per timeline second (2.0 plays twice as fast).
    pub speed: f64,
    pub repeats: u32,
    pub gain: f64,
    /// Fade lengths within each repetition, timeline seconds.
    pub fade_in: f64,
    pub fade_out: f64,
    /// Pitch shift in semitones (rubberband, duration preserved).
    pub pitch: f64,
    pub reverse: bool,
    /// true: pitch-preserving time stretch (rubberband);
    /// false: varispeed resampling, so tempo changes alter pitch.
    pub stretch: bool,
}

impl Clip {
    pub fn rep_len(&self) -> f64 {
        self.src_len / self.speed
    }
    pub fn end(&self) -> f64 {
        self.start + self.rep_len() * self.repeats as f64
    }
}

#[derive(Clone, Debug)]
pub struct Track {
    pub name: String,
    pub volume: f64,
    pub pan: f64,
    pub mute: bool,
    pub solo: bool,
    pub devices: Vec<Device>,
    pub clips: Vec<Clip>,
    /// Polarity inversion before the device chain.
    pub phase: bool,
    /// Down-mix the track input to one channel.
    pub mono: bool,
    /// Gain envelope (timeline seconds, linear gain), sorted.
    pub automation: Vec<(f64, f64)>,
    /// Level sent to the browser's shared room reverb (unsupported if > 0).
    pub send: f64,
}

impl Track {
    pub fn automation_at(&self, t: f64) -> f64 {
        let a = &self.automation;
        match a.iter().position(|p| p.0 >= t) {
            None => a.last().map(|p| p.1).unwrap_or(1.0),
            Some(0) => a[0].1,
            Some(i) => {
                let (p, q) = (a[i - 1], a[i]);
                let span = if q.0 - p.0 > 0.0 { q.0 - p.0 } else { 1.0 };
                p.1 + (q.1 - p.1) * (t - p.0) / span
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct Project {
    pub name: String,
    pub bpm: f64,
    pub master: f64,
    pub sources: Vec<Source>,
    pub tracks: Vec<Track>,
    pub warnings: Vec<String>,
    /// Optional render defaults from a playlist (CLI flags override).
    pub sample_rate: Option<u32>,
    pub channels: Option<usize>,
    pub normalize_lufs: Option<f64>,
    pub ceiling_db: Option<f64>,
    /// Export range saved by the editor, timeline seconds.
    pub range: Option<(f64, f64)>,
}

impl Project {
    pub fn spb(&self) -> f64 {
        60.0 / self.bpm
    }
    pub fn end(&self) -> f64 {
        self.tracks.iter().flat_map(|t| t.clips.iter()).map(Clip::end).fold(0.0, f64::max)
    }
    pub fn clip_count(&self) -> usize {
        self.tracks.iter().map(|t| t.clips.len()).sum()
    }
}

pub const EFFECTS: &[&str] = &["filter", "drive", "delay"];

/// Load a project from a `.trackcraft` file, a JSON playlist or an audio file.
pub fn load(path: &Path) -> Result<Project> {
    let mut head = [0u8; 8];
    let mut f = File::open(path).map_err(|e| Error(format!("cannot open {}: {e}", path.display())))?;
    let n = f.read(&mut head)?;
    if n == 8 && &head == MAGIC {
        return load_trackcraft(path);
    }
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if ext == "json" || head.first().map(|b| *b == b'{').unwrap_or(false) {
        let text = std::fs::read_to_string(path)?;
        let v: Value = serde_json::from_str(&text).map_err(|e| Error(format!("{}: invalid JSON: {e}", path.display())))?;
        let base = path.parent().map(Path::to_path_buf).unwrap_or_default();
        return load_playlist(&v, &base);
    }
    if ext == "trackcraft" {
        bail!("{} is not a TrackCraft project (missing TRKCRF01 header)", path.display());
    }
    single_file(path)
}

/// Render or play a plain audio file as a one-clip project.
pub fn single_file(path: &Path) -> Result<Project> {
    let info = media::probe(path)?;
    let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Audio".into());
    let source = Source {
        kind: SourceKind::File(path.to_path_buf()),
        label: name.clone(),
        rate: info.rate,
        channels: info.channels,
        frames: None,
        duration: info.duration,
    };
    let clip = Clip {
        source: 0,
        start: 0.0,
        src_offset: 0.0,
        src_len: info.duration,
        speed: 1.0,
        repeats: 1,
        gain: 1.0,
        fade_in: 0.0,
        fade_out: 0.0,
        pitch: 0.0,
        reverse: false,
        stretch: false,
    };
    Ok(Project {
        name: name.clone(),
        bpm: 120.0,
        master: 1.0,
        sources: vec![source],
        tracks: vec![Track { name, volume: 1.0, pan: 0.0, mute: false, solo: false, devices: vec![], clips: vec![clip], phase: false, mono: false, automation: vec![], send: 0.0 }],
        warnings: vec![],
        sample_rate: Some(info.rate),
        channels: Some(info.channels.clamp(1, 2) as usize),
        normalize_lufs: None,
        ceiling_db: None,
        range: None,
    })
}

// ------------------------------------------------------------ JSON helpers

fn num(o: &Map<String, Value>, key: &str, default: Option<f64>, min: f64, max: f64, ctx: &str) -> Result<f64> {
    match o.get(key) {
        None | Some(Value::Null) => match default {
            Some(d) => Ok(d),
            None => err(format!("{ctx}: missing '{key}'")),
        },
        Some(Value::Number(n)) => {
            let v = n.as_f64().unwrap_or(f64::NAN);
            if !v.is_finite() || v < min || v > max {
                bail!("{ctx}: '{key}' = {v} is outside {min}..{max}");
            }
            Ok(v)
        }
        Some(other) => err(format!("{ctx}: '{key}' must be a number, found {other}")),
    }
}

fn opt_num(o: &Map<String, Value>, key: &str, min: f64, max: f64, ctx: &str) -> Result<Option<f64>> {
    match o.get(key) {
        None | Some(Value::Null) => Ok(None),
        _ => num(o, key, None, min, max, ctx).map(Some),
    }
}

fn boolean(o: &Map<String, Value>, key: &str, default: bool, ctx: &str) -> Result<bool> {
    match o.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(Value::Bool(b)) => Ok(*b),
        Some(other) => err(format!("{ctx}: '{key}' must be true or false, found {other}")),
    }
}

fn string(o: &Map<String, Value>, key: &str, default: &str) -> String {
    o.get(key).and_then(Value::as_str).unwrap_or(default).chars().take(200).collect()
}

fn obj<'a>(v: &'a Value, ctx: &str) -> Result<&'a Map<String, Value>> {
    v.as_object().ok_or_else(|| Error(format!("{ctx}: expected an object")))
}

fn stretch_flag(o: &Map<String, Value>, default: bool, ctx: &str) -> Result<bool> {
    match o.get("stretch") {
        None | Some(Value::Null) => Ok(default),
        Some(Value::Bool(b)) => Ok(*b),
        Some(Value::String(s)) => match s.as_str() {
            "rubberband" | "stretch" | "pitch-preserving" => Ok(true),
            "resample" | "varispeed" | "none" => Ok(false),
            _ => err(format!("{ctx}: unknown stretch mode '{s}' (use true/false, \"rubberband\" or \"resample\")")),
        },
        Some(other) => err(format!("{ctx}: 'stretch' must be a boolean, found {other}")),
    }
}

fn devices(t: &Map<String, Value>, ctx: &str, warnings: &mut Vec<String>) -> Result<Vec<Device>> {
    let mut out = Vec::new();
    for key in ["devices", "effects"] {
        let Some(list) = t.get(key) else { continue };
        let Some(list) = list.as_array() else { bail!("{ctx}: '{key}' must be an array") };
        if list.len() > 12 {
            warnings.push(format!("{ctx}: more than 12 devices; the browser editor allows at most 12"));
        }
        for (i, d) in list.iter().enumerate() {
            let d = obj(d, &format!("{ctx} device {i}"))?;
            let kind = d.get("type").and_then(Value::as_str).unwrap_or("").to_string();
            let params = match d.get("params") {
                Some(Value::Object(p)) => p.clone(),
                None | Some(Value::Null) => Map::new(),
                Some(_) => bail!("{ctx} device {i}: 'params' must be an object"),
            };
            let enabled = boolean(d, "enabled", true, ctx)?;
            out.push(Device { kind, enabled, params });
        }
    }
    Ok(out)
}

// ------------------------------------------------------------ .trackcraft

pub struct TrackcraftHeader {
    pub manifest: Value,
    pub data_start: u64,
}

pub fn read_trackcraft_header(path: &Path) -> Result<TrackcraftHeader> {
    let f = File::open(path)?;
    let size = f.metadata()?.len();
    if size < 12 {
        bail!("{}: truncated TrackCraft project", path.display());
    }
    let mut head = [0u8; 12];
    f.read_exact_at(&mut head, 0)?;
    if &head[..8] != MAGIC {
        bail!("{}: not a TrackCraft project", path.display());
    }
    let len = u32::from_le_bytes([head[8], head[9], head[10], head[11]]);
    if len == 0 || len > MAX_MANIFEST || 12 + len as u64 > size {
        bail!("{}: invalid manifest length {len}", path.display());
    }
    let mut buf = vec![0u8; len as usize];
    f.read_exact_at(&mut buf, 12)?;
    let text = String::from_utf8(buf).map_err(|_| Error("manifest is not UTF-8".into()))?;
    let manifest: Value = serde_json::from_str(&text).map_err(|e| Error(format!("invalid manifest JSON: {e}")))?;
    Ok(TrackcraftHeader { manifest, data_start: 12 + len as u64 })
}

pub fn load_trackcraft(path: &Path) -> Result<Project> {
    let hdr = read_trackcraft_header(path)?;
    let size = std::fs::metadata(path)?.len();
    let m = obj(&hdr.manifest, "manifest")?;
    let bpm = num(m, "bpm", None, 20.0, 999.0, "project")?;
    let master = num(m, "master", Some(1.0), 0.0, 4.0, "project")?;
    let srcs = m.get("sources").and_then(Value::as_array).ok_or_else(|| Error("manifest: missing sources".into()))?;
    let mut sources = Vec::new();
    let mut offset = hdr.data_start;
    for (i, s) in srcs.iter().enumerate() {
        let ctx = format!("source {i}");
        let s = obj(s, &ctx)?;
        let rate = num(s, "rate", None, 8000.0, 384000.0, &ctx)? as u32;
        let channels = num(s, "channels", None, 1.0, 2.0, &ctx)?;
        let frames = num(s, "frames", None, 1.0, 1e12, &ctx)?;
        if channels.fract() != 0.0 || frames.fract() != 0.0 {
            bail!("{ctx}: channels and frames must be integers");
        }
        let (channels, frames) = (channels as u16, frames as u64);
        sources.push(Source {
            kind: SourceKind::Embedded { file: path.to_path_buf(), offset },
            label: format!("embedded source {i}"),
            rate,
            channels,
            frames: Some(frames),
            duration: frames as f64 / rate as f64,
        });
        offset += frames * 4 * channels as u64;
        if offset > size {
            bail!("{ctx}: audio data is truncated");
        }
    }
    if offset != size {
        bail!("{}: {} unexpected bytes after audio data", path.display(), size - offset);
    }
    let spb = 60.0 / bpm;
    let mut warnings = Vec::new();
    let mut tracks = Vec::new();
    let list = m.get("tracks").and_then(Value::as_array).ok_or_else(|| Error("manifest: missing tracks".into()))?;
    for (ti, t) in list.iter().enumerate() {
        let name = t.get("name").and_then(Value::as_str).unwrap_or("Track").to_string();
        let ctx = format!("track {} '{}'", ti + 1, name);
        let t = obj(t, &ctx)?;
        let mut clips = Vec::new();
        if let Some(cl) = t.get("clips") {
            let cl = cl.as_array().ok_or_else(|| Error(format!("{ctx}: 'clips' must be an array")))?;
            for (ci, c) in cl.iter().enumerate() {
                let cctx = format!("{ctx} clip {}", ci + 1);
                clips.push(beat_clip(obj(c, &cctx)?, &sources, spb, &cctx)?);
            }
        } else {
            // First-build format: one looping placement per track.
            let si = num(t, "source", None, 0.0, sources.len() as f64 - 1.0, &ctx)? as usize;
            let src = &sources[si];
            let length = num(t, "length", None, 0.01, 1e7, &ctx)?;
            let start = num(t, "start", Some(0.0), 0.0, 1e7, &ctx)?;
            let repeats = num(t, "repeats", Some(1.0), 1.0, 1e6, &ctx)?.round() as u32;
            clips.push(Clip {
                source: si,
                start: start * spb,
                src_offset: 0.0,
                src_len: src.duration,
                speed: src.duration / (length * spb),
                repeats,
                gain: 1.0,
                fade_in: 0.0,
                fade_out: 0.0,
                pitch: 0.0,
                reverse: false,
                stretch: false,
            });
        }
        if t.get("instrument").map(|v| !v.is_null()).unwrap_or(false) {
            warnings.push(format!("{ctx}: instrument track rendered from its stored audio"));
        }
        tracks.push(Track {
            name,
            volume: num(t, "volume", Some(0.75), 0.0, 4.0, &ctx)?,
            pan: num(t, "pan", Some(0.0), -1.0, 1.0, &ctx)?,
            mute: boolean(t, "mute", false, &ctx)?,
            solo: boolean(t, "solo", false, &ctx)?,
            devices: devices(t, &ctx, &mut warnings)?,
            clips,
            phase: boolean(t, "phase", false, &ctx)?,
            mono: boolean(t, "mono", false, &ctx)?,
            automation: automation(t, "beat", spb, &ctx)?,
            send: num(t, "send", Some(0.0), 0.0, 1.0, &ctx)?,
        });
    }
    let range = match m.get("range") {
        Some(Value::Array(r)) if r.len() == 2 => {
            let (a, b) = (r[0].as_f64().unwrap_or(-1.0), r[1].as_f64().unwrap_or(-1.0));
            if !(a >= 0.0 && b > a) {
                bail!("project: invalid range");
            }
            Some((a * spb, b * spb))
        }
        None | Some(Value::Null) => None,
        Some(_) => bail!("project: 'range' must be [startBeat, endBeat]"),
    };
    Ok(Project {
        name: string(m, "name", "Untitled"),
        bpm,
        master,
        sources,
        tracks,
        warnings,
        sample_rate: None,
        channels: None,
        normalize_lufs: None,
        ceiling_db: None,
        range,
    })
}

/// Gain automation points `[{<key>: time, value: gain}]`, sorted by time.
fn automation(t: &Map<String, Value>, key: &str, unit: f64, ctx: &str) -> Result<Vec<(f64, f64)>> {
    let Some(list) = t.get("automation") else { return Ok(vec![]) };
    let Some(list) = list.as_array() else { bail!("{ctx}: 'automation' must be an array") };
    let mut out = Vec::new();
    for p in list.iter().take(4096) {
        let p = obj(p, ctx)?;
        out.push((num(p, key, None, 0.0, 1e7, ctx)? * unit, num(p, "value", None, 0.0, 4.0, ctx)?));
    }
    out.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    Ok(out)
}

/// Clip in `.trackcraft` beat semantics: `length` is the full source length in
/// beats, `offset` a position inside that, `duration` the per-repetition span.
fn beat_clip(c: &Map<String, Value>, sources: &[Source], spb: f64, ctx: &str) -> Result<Clip> {
    let si = num(c, "source", None, 0.0, (sources.len() as f64 - 1.0).max(0.0), ctx)? as usize;
    let src = sources.get(si).ok_or_else(|| Error(format!("{ctx}: no such source")))?;
    let length = num(c, "length", None, 1e-4, 1e7, ctx)?;
    let offset = num(c, "offset", Some(0.0), 0.0, 1e7, ctx)?;
    let duration = num(c, "duration", Some(length - offset), 1e-4, 1e7, ctx)?;
    if offset + duration > length * (1.0 + 1e-6) + 1e-9 {
        bail!("{ctx}: offset + duration ({}) exceeds the source length ({length} beats)", offset + duration);
    }
    let speed = src.duration / (length * spb);
    let reverse = boolean(c, "reverse", false, ctx)?;
    // The editor reverses the whole source, then applies the offset.
    let src_offset = if reverse { src.duration - (offset + duration) / length * src.duration } else { offset / length * src.duration };
    let duration_b = duration;
    let fade_in = num(c, "fadeIn", Some(0.0), 0.0, 1e7, ctx)?.min(duration_b);
    let fade_out = num(c, "fadeOut", Some(0.0), 0.0, 1e7, ctx)?.min(duration_b - fade_in);
    Ok(Clip {
        source: si,
        start: num(c, "start", Some(0.0), 0.0, 1e7, ctx)? * spb,
        src_offset: src_offset.max(0.0),
        src_len: duration / length * src.duration,
        speed,
        repeats: num(c, "repeats", Some(1.0), 1.0, 1e6, ctx)?.round() as u32,
        gain: num(c, "gain", Some(1.0), 0.0, 16.0, ctx)?,
        fade_in: fade_in * spb,
        fade_out: fade_out * spb,
        pitch: num(c, "pitch", Some(0.0), -48.0, 48.0, ctx)?,
        reverse,
        stretch: stretch_flag(c, false, ctx)?,
    })
}

// ------------------------------------------------------------ JSON playlist

struct Ctx<'a> {
    base: &'a Path,
    beats: bool,
    bpm: Option<f64>,
    sources: Vec<Source>,
    stretch_default: bool,
}

impl Ctx<'_> {
    fn unit(&self) -> f64 {
        if self.beats {
            60.0 / self.bpm.unwrap_or(120.0)
        } else {
            1.0
        }
    }

    fn source(&mut self, file: &str, ctx: &str) -> Result<usize> {
        if file.is_empty() {
            bail!("{ctx}: 'file' must name a local audio file");
        }
        let p = Path::new(file);
        let path = if p.is_absolute() { p.to_path_buf() } else { self.base.join(p) };
        if let Some(i) = self.sources.iter().position(|s| matches!(&s.kind, SourceKind::File(f) if *f == path)) {
            return Ok(i);
        }
        if !path.is_file() {
            bail!("{ctx}: audio file not found: {}", path.display());
        }
        let info = media::probe(&path).map_err(|e| Error(format!("{ctx}: {e}")))?;
        self.sources.push(Source {
            kind: SourceKind::File(path.clone()),
            label: file.to_string(),
            rate: info.rate,
            channels: info.channels,
            frames: None,
            duration: info.duration,
        });
        Ok(self.sources.len() - 1)
    }

    /// Resolve a clip object. `start` is supplied for sequence items.
    fn clip(&mut self, c: &Map<String, Value>, ctx: &str, start: Option<f64>) -> Result<Clip> {
        let file = c.get("file").and_then(Value::as_str).unwrap_or("").to_string();
        let si = self.source(&file, ctx)?;
        let src_dur = self.sources[si].duration;
        let u = self.unit();
        let speed = if let Some(len) = opt_num(c, "length", 1e-6, 1e7, ctx)? {
            src_dur / (len * u)
        } else if let Some(sbpm) = opt_num(c, "sourceBpm", 1.0, 999.0, ctx)? {
            match self.bpm {
                Some(b) => b / sbpm,
                None => bail!("{ctx}: 'sourceBpm' needs a project 'bpm'"),
            }
        } else {
            num(c, "speed", Some(1.0), 0.05, 20.0, ctx)?
        };
        let src_offset = match opt_num(c, "cue", 0.0, 1e7, ctx)? {
            Some(cue) => cue,
            None => num(c, "offset", Some(0.0), 0.0, 1e7, ctx)? * u * speed,
        };
        if src_offset >= src_dur {
            bail!("{ctx}: cue/offset {:.3}s is beyond the end of {file} ({:.3}s)", src_offset, src_dur);
        }
        let avail = (src_dur - src_offset) / speed;
        let rep = match opt_num(c, "duration", 1e-4, 1e7, ctx)? {
            Some(d) => d * u,
            None => avail,
        };
        if rep > avail * (1.0 + 1e-6) + 1e-6 {
            bail!("{ctx}: duration {:.3}s exceeds the {:.3}s available after the cue in {file}", rep, avail);
        }
        let gain = match opt_num(c, "gainDb", -120.0, 24.0, ctx)? {
            Some(db) => crate::util::db_to_gain(db),
            None => num(c, "gain", Some(1.0), 0.0, 16.0, ctx)?,
        };
        let start = match start {
            Some(s) => s,
            None => num(c, "start", Some(0.0), 0.0, 1e7, ctx)? * u,
        };
        Ok(Clip {
            source: si,
            start,
            src_offset,
            src_len: rep * speed,
            speed,
            repeats: num(c, "repeats", Some(1.0), 1.0, 1e6, ctx)?.round() as u32,
            gain,
            fade_in: num(c, "fadeIn", Some(0.0), 0.0, 1e7, ctx)? * u,
            fade_out: num(c, "fadeOut", Some(0.0), 0.0, 1e7, ctx)? * u,
            pitch: num(c, "pitch", Some(0.0), -48.0, 48.0, ctx)?,
            reverse: boolean(c, "reverse", false, ctx)?,
            stretch: stretch_flag(c, self.stretch_default, ctx)?,
        })
    }
}

pub fn load_playlist(v: &Value, base: &Path) -> Result<Project> {
    let m = obj(v, "playlist")?;
    let units = string(m, "units", "seconds");
    let beats = match units.as_str() {
        "seconds" => false,
        "beats" => true,
        _ => bail!("playlist: 'units' must be \"seconds\" or \"beats\""),
    };
    let bpm = opt_num(m, "bpm", 20.0, 999.0, "playlist")?;
    if beats && bpm.is_none() {
        bail!("playlist: units \"beats\" needs 'bpm'");
    }
    let mut cx = Ctx { base, beats, bpm, sources: Vec::new(), stretch_default: boolean(m, "stretch", true, "playlist")? };
    let mut warnings = Vec::new();
    let mut tracks = Vec::new();
    if let Some(list) = m.get("tracks") {
        let list = list.as_array().ok_or_else(|| Error("playlist: 'tracks' must be an array".into()))?;
        for (ti, t) in list.iter().enumerate() {
            let name = t.get("name").and_then(Value::as_str).unwrap_or("Track").to_string();
            let ctx = format!("track {} '{}'", ti + 1, name);
            let t = obj(t, &ctx)?;
            let mut clips = Vec::new();
            for (ci, c) in t.get("clips").and_then(Value::as_array).cloned().unwrap_or_default().iter().enumerate() {
                let cctx = format!("{ctx} clip {}", ci + 1);
                clips.push(cx.clip(obj(c, &cctx)?, &cctx, None)?);
            }
            tracks.push(track_from(t, name, clips, cx.unit(), &ctx, &mut warnings)?);
        }
    }
    if let Some(seq) = m.get("sequence") {
        let items = seq.as_array().ok_or_else(|| Error("playlist: 'sequence' must be an array".into()))?;
        let default_xf = num(m, "crossfade", Some(0.0), 0.0, 600.0, "playlist")? * cx.unit();
        let mut clips: Vec<Clip> = Vec::new();
        let mut at = num(m, "sequenceStart", Some(0.0), 0.0, 1e7, "playlist")? * cx.unit();
        for (i, item) in items.iter().enumerate() {
            let ctx = format!("sequence item {}", i + 1);
            let o = obj(item, &ctx)?;
            if o.contains_key("start") {
                bail!("{ctx}: sequence items are placed automatically; use 'crossfade' or 'gap' instead of 'start'");
            }
            let xf = num(o, "crossfade", Some(default_xf / cx.unit()), 0.0, 600.0, &ctx)? * cx.unit();
            let gap = num(o, "gap", Some(0.0), 0.0, 3600.0, &ctx)? * cx.unit();
            let mut start = at + gap;
            if let Some(prev) = clips.last_mut() {
                let xf = xf.min(prev.end() - prev.start).max(0.0);
                if gap == 0.0 && xf > 0.0 {
                    start = at - xf;
                    if !item_has(&items[i - 1], "fadeOut") {
                        prev.fade_out = xf;
                    }
                }
            }
            let mut clip = cx.clip(o, &ctx, Some(start.max(0.0)))?;
            if i > 0 && gap == 0.0 && xf > 0.0 && !o.contains_key("fadeIn") {
                clip.fade_in = xf.min(clip.end() - clip.start);
            }
            at = clip.end();
            clips.push(clip);
        }
        let st = match m.get("sequenceTrack") {
            Some(t) => obj(t, "sequenceTrack")?.clone(),
            None => Map::new(),
        };
        let name = string(&st, "name", "Sequence");
        tracks.push(track_from(&st, name, clips, cx.unit(), "sequence track", &mut warnings)?);
    }
    if tracks.iter().all(|t| t.clips.is_empty()) {
        bail!("playlist has no clips (add 'tracks' with 'clips' or a 'sequence')");
    }
    let norm = match m.get("normalize") {
        Some(n) => {
            let n = obj(n, "normalize")?;
            (opt_num(n, "lufs", -70.0, 0.0, "normalize")?, opt_num(n, "ceiling", -30.0, 0.0, "normalize")?)
        }
        None => (None, None),
    };
    Ok(Project {
        name: string(m, "name", "Playlist"),
        bpm: bpm.unwrap_or(120.0),
        master: num(m, "master", Some(1.0), 0.0, 4.0, "playlist")?,
        sources: cx.sources,
        tracks,
        warnings,
        sample_rate: opt_num(m, "sampleRate", 8000.0, 384000.0, "playlist")?.map(|r| r as u32),
        channels: opt_num(m, "channels", 1.0, 2.0, "playlist")?.map(|c| c as usize),
        normalize_lufs: norm.0,
        ceiling_db: norm.1,
        range: None,
    })
}

fn item_has(v: &Value, key: &str) -> bool {
    v.as_object().map(|o| o.contains_key(key)).unwrap_or(false)
}

fn track_from(t: &Map<String, Value>, name: String, clips: Vec<Clip>, unit: f64, ctx: &str, warnings: &mut Vec<String>) -> Result<Track> {
    let volume = match opt_num(t, "volumeDb", -120.0, 24.0, ctx)? {
        Some(db) => crate::util::db_to_gain(db),
        None => num(t, "volume", Some(1.0), 0.0, 4.0, ctx)?,
    };
    Ok(Track {
        name,
        volume,
        pan: num(t, "pan", Some(0.0), -1.0, 1.0, ctx)?,
        mute: boolean(t, "mute", false, ctx)?,
        solo: boolean(t, "solo", false, ctx)?,
        devices: devices(t, ctx, warnings)?,
        clips,
        phase: boolean(t, "phase", false, ctx)?,
        mono: boolean(t, "mono", false, ctx)?,
        automation: automation(t, "time", unit, ctx)?,
        send: num(t, "send", Some(0.0), 0.0, 1.0, ctx)?,
    })
}

/// Unsupported devices make a render wrong, so they are errors unless the
/// caller explicitly asks to bypass them (then they are reported).
pub fn check_devices(p: &mut Project, bypass_unsupported: bool) -> Result<()> {
    let mut problems = Vec::new();
    for t in &mut p.tracks {
        let mut kept = Vec::new();
        for d in t.devices.drain(..) {
            if EFFECTS.contains(&d.kind.as_str()) {
                kept.push(d);
            } else if !d.enabled {
                p.warnings.push(format!("track '{}': disabled '{}' device skipped", t.name, d.kind));
            } else {
                problems.push(format!("track '{}': unsupported effect type '{}'", t.name, d.kind));
            }
        }
        t.devices = kept;
        if t.send > 0.0 {
            problems.push(format!("track '{}': send {:.2} to the room reverb bus is not supported", t.name, t.send));
            t.send = 0.0;
        }
    }
    if problems.is_empty() {
        return Ok(());
    }
    if bypass_unsupported {
        for m in problems {
            p.warnings.push(format!("{m} was BYPASSED; the render differs from the project"));
        }
        Ok(())
    } else {
        err(format!("{}; refusing to render a result that would differ from the project (pass --bypass-unsupported to render without them)", problems.join("; ")))
    }
}

/// Read `frames` frames from embedded planar audio starting at `start`,
/// interleaving into `out` (channels from the source).
pub fn read_embedded(file: &File, offset: u64, src: &Source, start: u64, frames: usize, out: &mut Vec<f32>) -> Result<()> {
    let total = src.frames.unwrap_or(0);
    let ch = src.channels as usize;
    out.clear();
    out.resize(frames * ch, 0.0);
    if start >= total {
        return Ok(());
    }
    let n = frames.min((total - start) as usize);
    let mut bytes = vec![0u8; n * 4];
    for c in 0..ch {
        let pos = offset + (c as u64 * total + start) * 4;
        file.read_exact_at(&mut bytes, pos)?;
        for i in 0..n {
            let v = f32::from_le_bytes([bytes[4 * i], bytes[4 * i + 1], bytes[4 * i + 2], bytes[4 * i + 3]]);
            out[i * ch + c] = if v.is_finite() { v } else { 0.0 };
        }
    }
    Ok(())
}
