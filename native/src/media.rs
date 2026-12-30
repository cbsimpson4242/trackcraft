// SPDX-License-Identifier: GPL-3.0-or-later
//! FFmpeg/ffprobe integration. Processes are started with explicit argument
//! vectors (never a shell) and every path is passed as `file:/absolute/path`.

use crate::bail;
use crate::util::{ffmpeg_path, os, tool, Error, Proc, Result};
use serde_json::Value;
use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, ChildStdout, Stdio};

#[derive(Clone, Debug)]
pub struct ProbeInfo {
    pub rate: u32,
    pub channels: u16,
    pub duration: f64,
    pub codec: String,
}

pub fn probe(path: &Path) -> Result<ProbeInfo> {
    if !path.is_file() {
        bail!("audio file not found: {}", path.display());
    }
    let ffprobe = tool("ffprobe")?;
    let out = std::process::Command::new(&ffprobe)
        .args([
            os("-v"),
            os("error"),
            os("-select_streams"),
            os("a:0"),
            os("-show_entries"),
            os("stream=sample_rate,channels,duration,codec_name:format=duration"),
            os("-of"),
            os("json"),
            ffmpeg_path(path)?,
        ])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| Error(format!("cannot run ffprobe: {e}")))?;
    if !out.status.success() {
        bail!("ffprobe cannot read {}: {}", path.display(), String::from_utf8_lossy(&out.stderr).trim());
    }
    let v: Value = serde_json::from_slice(&out.stdout)?;
    let s = v["streams"].get(0).ok_or_else(|| Error(format!("{} has no audio stream", path.display())))?;
    let parse = |x: &Value| -> Option<f64> { x.as_str().and_then(|t| t.parse::<f64>().ok()).or_else(|| x.as_f64()) };
    let rate = parse(&s["sample_rate"]).unwrap_or(0.0) as u32;
    let channels = s["channels"].as_u64().unwrap_or(0) as u16;
    let duration = parse(&s["duration"]).or_else(|| parse(&v["format"]["duration"])).unwrap_or(0.0);
    if rate == 0 || channels == 0 {
        bail!("{}: cannot determine sample rate/channels", path.display());
    }
    if !(duration > 0.0) {
        bail!("{}: cannot determine duration (is it a stream or an empty file?)", path.display());
    }
    Ok(ProbeInfo { rate, channels, duration, codec: s["codec_name"].as_str().unwrap_or("").to_string() })
}

pub trait FrameSource {
    fn channels(&self) -> usize;
    /// Fill `out` (whole frames) and return the frame count; 0 means EOF.
    fn read(&mut self, out: &mut [f32]) -> Result<usize>;
}

pub struct DecodeSpec<'a> {
    pub path: &'a Path,
    pub seek: f64,
    pub duration: Option<f64>,
    pub channels: usize,
    pub out_rate: Option<u32>,
    /// rubberband (tempo, pitch ratio)
    pub rubberband: Option<(f64, f64)>,
    pub log: Option<PathBuf>,
}

pub struct Decoder {
    proc: Proc,
    stdout: ChildStdout,
    channels: usize,
    bytes: Vec<u8>,
    pending: usize,
    eof: bool,
}

pub fn has_filter(name: &str) -> bool {
    let Ok(ffmpeg) = tool("ffmpeg") else { return false };
    std::process::Command::new(ffmpeg)
        .args(["-hide_banner", "-filters"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).lines().any(|l| l.split_whitespace().nth(1) == Some(name)))
        .unwrap_or(false)
}

pub fn has_encoder(name: &str) -> bool {
    let Ok(ffmpeg) = tool("ffmpeg") else { return false };
    std::process::Command::new(ffmpeg)
        .args(["-hide_banner", "-encoders"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).lines().any(|l| l.split_whitespace().nth(1) == Some(name)))
        .unwrap_or(false)
}

impl Decoder {
    pub fn start(spec: DecodeSpec) -> Result<Decoder> {
        let ffmpeg = tool("ffmpeg")?;
        let mut a: Vec<OsString> = ["-nostdin", "-hide_banner", "-loglevel", "error"].iter().map(os).collect();
        if spec.seek > 0.0 {
            a.extend([os("-ss"), os(format!("{:.9}", spec.seek))]);
        }
        if let Some(d) = spec.duration {
            a.extend([os("-t"), os(format!("{:.9}", d.max(0.0)))]);
        }
        a.extend([os("-i"), ffmpeg_path(spec.path)?, os("-map"), os("0:a:0"), os("-vn"), os("-sn"), os("-dn")]);
        if let Some((tempo, pitch)) = spec.rubberband {
            // Rubberband accepts tempo 0.01..100 and pitch 0.01..100.
            a.extend([os("-af"), os(format!("rubberband=tempo={tempo:.9}:pitch={pitch:.9}:pitchq=quality"))]);
        }
        a.extend([os("-ac"), os(spec.channels.to_string())]);
        if let Some(r) = spec.out_rate {
            a.extend([os("-ar"), os(r.to_string())]);
        }
        a.extend([os("-f"), os("f32le"), os("-c:a"), os("pcm_f32le"), os("pipe:1")]);
        let label = format!("ffmpeg decode of {}", spec.path.display());
        let mut proc = Proc::spawn(&ffmpeg, &a, Stdio::null(), Stdio::piped(), spec.log, &label)?;
        let stdout = proc.child.as_mut().and_then(|c| c.stdout.take()).ok_or_else(|| Error("decoder has no stdout".into()))?;
        Ok(Decoder { proc, stdout, channels: spec.channels, bytes: Vec::new(), pending: 0, eof: false })
    }

    pub fn finish(self) -> Result<()> {
        let Decoder { proc, stdout, .. } = self;
        drop(stdout);
        proc.wait_ok()
    }
}

impl FrameSource for Decoder {
    fn channels(&self) -> usize {
        self.channels
    }

    fn read(&mut self, out: &mut [f32]) -> Result<usize> {
        let frame_bytes = 4 * self.channels;
        let want = out.len() / self.channels * frame_bytes;
        if self.bytes.len() < want {
            self.bytes.resize(want, 0);
        }
        while self.pending < want && !self.eof {
            match self.stdout.read(&mut self.bytes[self.pending..want]) {
                Ok(0) => self.eof = true,
                Ok(n) => self.pending += n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e.into()),
            }
        }
        let frames = self.pending / frame_bytes;
        for i in 0..frames * self.channels {
            let b = &self.bytes[4 * i..4 * i + 4];
            let v = f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
            out[i] = if v.is_finite() { v } else { 0.0 };
        }
        let used = frames * frame_bytes;
        self.bytes.copy_within(used..self.pending, 0);
        self.pending -= used;
        if frames == 0 && self.eof {
            // Surface hard decoder failures (missing codec, unreadable file).
            if let Some(c) = self.proc.child.as_mut() {
                if let Ok(st) = c.wait() {
                    if !st.success() {
                        let tail = self.proc.log_tail();
                        if !tail.is_empty() {
                            bail!("{} failed: {tail}", self.proc.label);
                        }
                    }
                }
            }
        }
        Ok(frames)
    }
}

// ------------------------------------------------------------ encoders

#[derive(Clone, Debug, Default)]
pub struct EncodeOptions {
    pub bits: u32,
    pub mp3_bitrate: Option<u32>,
    pub quality: Option<String>,
    /// In place of the usual codec of the container.
    pub codec: Option<&'static str>,
    /// More options for the file, such as tags, one argument each.
    pub extra: Vec<String>,
}

pub fn container_for(path: &Path) -> Result<(&'static str, Vec<&'static str>)> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    Ok(match ext.as_str() {
        "flac" => ("flac", vec!["-c:a", "flac"]),
        "mp3" => ("mp3", vec!["-c:a", "libmp3lame"]),
        "ogg" | "oga" => ("ogg", vec!["-c:a", "libvorbis"]),
        "opus" => ("opus", vec!["-c:a", "libopus"]),
        "m4a" | "aac" => ("ipod", vec!["-c:a", "aac"]),
        "aif" | "aiff" => ("aiff", vec![]),
        "" => bail!("output {} has no extension; use .wav, .flac, .mp3, .ogg, .opus, .m4a or .aiff", path.display()),
        other => bail!("unsupported output format .{other}; use .wav, .flac, .mp3, .ogg, .opus, .m4a or .aiff"),
    })
}

/// Streams interleaved f32 into an FFmpeg encoder writing `dest`.
pub struct Encoder {
    proc: Proc,
    stdin: Option<ChildStdin>,
    bytes: Vec<u8>,
}

impl Encoder {
    pub fn start(dest_format_from: &Path, write_to: &Path, rate: u32, channels: usize, opt: &EncodeOptions, log: Option<PathBuf>) -> Result<Encoder> {
        let ffmpeg = tool("ffmpeg")?;
        let (fmt, mut codec) = container_for(dest_format_from)?;
        if let Some(name) = opt.codec {
            codec = vec!["-c:a", name];
        }
        let mut a: Vec<OsString> = ["-nostdin", "-hide_banner", "-loglevel", "error", "-f", "f32le"].iter().map(os).collect();
        a.extend([os("-ar"), os(rate.to_string()), os("-ac"), os(channels.to_string()), os("-i"), os("pipe:0")]);
        a.extend(codec.iter().map(os));
        match fmt {
            "flac" => {
                if opt.bits > 16 {
                    a.extend([os("-sample_fmt"), os("s32"), os("-bits_per_raw_sample"), os("24")]);
                } else {
                    a.extend([os("-sample_fmt"), os("s16")]);
                }
                a.extend([os("-compression_level"), os(opt.quality.clone().unwrap_or_else(|| "5".into()))]);
            }
            "mp3" => match (&opt.quality, opt.mp3_bitrate) {
                (Some(q), _) => a.extend([os("-q:a"), os(q)]),
                (None, b) => a.extend([os("-b:a"), os(format!("{}k", b.unwrap_or(320)))]),
            },
            "ogg" | "opus" | "ipod" => {
                if let Some(b) = opt.mp3_bitrate {
                    a.extend([os("-b:a"), os(format!("{b}k"))]);
                } else if let Some(q) = &opt.quality {
                    a.extend([os("-q:a"), os(q)]);
                }
            }
            "aiff" => a.extend([os("-c:a"), os(if opt.bits > 16 { "pcm_s24be" } else { "pcm_s16be" })]),
            _ => {}
        }
        a.extend(opt.extra.iter().map(os));
        a.extend([os("-f"), os(fmt), os("-y"), ffmpeg_path(write_to)?]);
        let label = format!("ffmpeg {fmt} encoder");
        let mut proc = Proc::spawn(&ffmpeg, &a, Stdio::piped(), Stdio::null(), log, &label)?;
        let stdin = proc.child.as_mut().and_then(|c| c.stdin.take());
        Ok(Encoder { proc, stdin, bytes: Vec::new() })
    }

    pub fn write(&mut self, samples: &[f32]) -> Result<()> {
        self.bytes.clear();
        for s in samples {
            self.bytes.extend_from_slice(&s.to_le_bytes());
        }
        let w = self.stdin.as_mut().ok_or_else(|| Error("encoder closed".into()))?;
        if let Err(e) = w.write_all(&self.bytes) {
            let tail = self.proc.log_tail();
            bail!("{} stopped accepting audio ({e}) {tail}", self.proc.label);
        }
        Ok(())
    }

    pub fn finish(mut self) -> Result<()> {
        drop(self.stdin.take());
        let Encoder { proc, .. } = self;
        proc.wait_ok()
    }
}
