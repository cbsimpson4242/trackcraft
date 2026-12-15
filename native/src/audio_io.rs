// SPDX-License-Identifier: GPL-3.0-or-later
//! Device listing, playback and capture through PipeWire (pw-cat), PulseAudio
//! (pacat), ALSA (aplay/arecord or FFmpeg's ALSA device) and JACK (native
//! client). Tools are run with argument vectors; device names are passed as a
//! single `--opt=value` argument so they can never become extra options.

use crate::bail;
use crate::jack::JackClient;
use crate::media::FrameSource;
use crate::sinks::Sink;
use crate::util::{os, tool, which, Error, Proc, Result};
use serde_json::{json, Value};
use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{ChildStdin, ChildStdout, Stdio};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Backend {
    PipeWire,
    Pulse,
    Alsa,
    Jack,
    Lavfi,
}

impl Backend {
    pub fn name(self) -> &'static str {
        match self {
            Backend::PipeWire => "pipewire",
            Backend::Pulse => "pulse",
            Backend::Alsa => "alsa",
            Backend::Jack => "jack",
            Backend::Lavfi => "lavfi",
        }
    }
}

fn jack_running() -> bool {
    crate::jack::list_ports().is_ok()
}

pub fn choose(name: &str, playback: bool) -> Result<Backend> {
    Ok(match name {
        "pipewire" | "pw" => Backend::PipeWire,
        "pulse" | "pulseaudio" => Backend::Pulse,
        "alsa" => Backend::Alsa,
        "jack" => Backend::Jack,
        "lavfi" if !playback => Backend::Lavfi,
        "auto" => {
            if which("pw-cat").is_some() {
                Backend::PipeWire
            } else if which(if playback { "pacat" } else { "parec" }).is_some() || which("pacat").is_some() {
                Backend::Pulse
            } else if which(if playback { "aplay" } else { "arecord" }).is_some() || (std::path::Path::new("/proc/asound/pcm").exists() && which("ffmpeg").is_some()) {
                Backend::Alsa
            } else if jack_running() {
                Backend::Jack
            } else {
                bail!("no audio backend found: install pipewire-bin (pw-cat), pulseaudio-utils (pacat), alsa-utils (aplay/arecord) or run a JACK server; offline rendering still works");
            }
        }
        other => bail!("unknown backend '{other}' (use auto, pipewire, pulse, alsa, jack{})", if playback { "" } else { " or lavfi" }),
    })
}

pub struct StreamParams {
    pub rate: u32,
    pub channels: usize,
    pub buffer: usize,
    pub device: Option<String>,
}

fn latency_ms(p: &StreamParams) -> u64 {
    ((p.buffer as u64 * 1000) / p.rate.max(1) as u64).max(1)
}

fn command(backend: Backend, playback: bool, p: &StreamParams) -> Result<(PathBuf, Vec<OsString>)> {
    let mut a: Vec<OsString> = Vec::new();
    let prog = match backend {
        Backend::PipeWire => {
            let prog = tool("pw-cat")?;
            a.push(os(if playback { "--playback" } else { "--record" }));
            a.extend([os("--raw"), os("--format=f32"), os(format!("--rate={}", p.rate)), os(format!("--channels={}", p.channels))]);
            a.push(os(format!("--latency={}ms", latency_ms(p))));
            if let Some(d) = &p.device {
                a.push(os(format!("--target={d}")));
            }
            a.push(os("-"));
            prog
        }
        Backend::Pulse => {
            let prog = tool("pacat")?;
            a.push(os(if playback { "--playback" } else { "--record" }));
            a.extend([os("--raw"), os("--format=float32le"), os(format!("--rate={}", p.rate)), os(format!("--channels={}", p.channels))]);
            a.push(os(format!("--latency-msec={}", latency_ms(p))));
            if let Some(d) = &p.device {
                a.push(os(format!("--device={d}")));
            }
            prog
        }
        Backend::Alsa => {
            let util = if playback { "aplay" } else { "arecord" };
            if let Some(prog) = which(util) {
                a.extend([os("-q"), os("-t"), os("raw"), os("-f"), os("FLOAT_LE"), os(format!("--rate={}", p.rate)), os(format!("--channels={}", p.channels))]);
                a.push(os(format!("--buffer-size={}", p.buffer.max(64))));
                if let Some(d) = &p.device {
                    a.push(os(format!("--device={d}")));
                }
                a.push(os("-"));
                prog
            } else {
                let prog = tool("ffmpeg")?;
                a.extend(["-nostdin", "-hide_banner", "-loglevel", "error"].iter().map(os));
                let dev = os(p.device.clone().unwrap_or_else(|| "default".into()));
                if playback {
                    a.extend([os("-f"), os("f32le"), os("-ar"), os(p.rate.to_string()), os("-ac"), os(p.channels.to_string()), os("-i"), os("pipe:0"), os("-f"), os("alsa"), dev]);
                } else {
                    a.extend([os("-f"), os("alsa"), os("-sample_rate"), os(p.rate.to_string()), os("-channels"), os(p.channels.to_string()), os("-i"), dev]);
                    a.extend([os("-f"), os("f32le"), os("-c:a"), os("pcm_f32le"), os("pipe:1")]);
                }
                prog
            }
        }
        Backend::Lavfi => {
            let prog = tool("ffmpeg")?;
            let graph = p.device.clone().unwrap_or_else(|| "sine=frequency=1000".into());
            a.extend(["-nostdin", "-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i"].iter().map(os));
            a.push(os(graph));
            a.extend([os("-ac"), os(p.channels.to_string()), os("-ar"), os(p.rate.to_string()), os("-f"), os("f32le"), os("-c:a"), os("pcm_f32le"), os("pipe:1")]);
            prog
        }
        Backend::Jack => unreachable!(),
    };
    Ok((prog, a))
}

// ------------------------------------------------------------ playback

pub enum Player {
    Process { proc: Proc, stdin: Option<ChildStdin>, bytes: Vec<u8> },
    Jack(JackClient),
}

impl Player {
    /// Start an output stream. For JACK the server's rate wins and is returned.
    pub fn open(backend: Backend, p: &StreamParams, log: Option<PathBuf>) -> Result<(Player, u32)> {
        if backend == Backend::Jack {
            let client = JackClient::open(true, p.channels, p.device.as_deref(), p.buffer.max(4096))?;
            let rate = client.rate;
            if client.connected.is_empty() {
                eprintln!("warning: no JACK playback ports matched; connect trackcraft:out_* manually");
            }
            return Ok((Player::Jack(client), rate));
        }
        let (prog, args) = command(backend, true, p)?;
        let mut proc = Proc::spawn(&prog, &args, Stdio::piped(), Stdio::null(), log, &format!("{} playback", backend.name()))?;
        let stdin = proc.child.as_mut().and_then(|c| c.stdin.take());
        Ok((Player::Process { proc, stdin, bytes: Vec::new() }, p.rate))
    }

    pub fn xruns(&self) -> u64 {
        match self {
            Player::Jack(c) => c.xruns(),
            _ => 0,
        }
    }
}

impl Sink for Player {
    fn write(&mut self, x: &[f32]) -> Result<()> {
        match self {
            Player::Jack(c) => c.write(x),
            Player::Process { proc, stdin, bytes } => {
                bytes.clear();
                for v in x {
                    bytes.extend_from_slice(&v.to_le_bytes());
                }
                let w = stdin.as_mut().ok_or_else(|| Error("player closed".into()))?;
                w.write_all(bytes).map_err(|e| Error(format!("{} stopped ({e}): {}", proc.label, proc.log_tail())))
            }
        }
    }

    fn finish(self: Box<Self>) -> Result<()> {
        match *self {
            Player::Jack(c) => {
                c.drain();
                Ok(())
            }
            Player::Process { proc, mut stdin, .. } => {
                drop(stdin.take());
                proc.wait_ok()
            }
        }
    }
}

// ------------------------------------------------------------ capture

pub enum Recorder {
    Process { proc: Proc, stdout: ChildStdout, ch: usize, bytes: Vec<u8> },
    Jack(JackClient, usize),
}

impl Recorder {
    pub fn open(backend: Backend, p: &StreamParams, log: Option<PathBuf>) -> Result<(Recorder, u32)> {
        if backend == Backend::Jack {
            let client = JackClient::open(false, p.channels, p.device.as_deref(), (p.rate as usize).max(p.buffer * 8))?;
            let rate = client.rate;
            if client.connected.is_empty() {
                eprintln!("warning: no JACK capture ports matched; connect to trackcraft:in_* manually");
            }
            return Ok((Recorder::Jack(client, p.channels), rate));
        }
        let (prog, args) = command(backend, false, p)?;
        let mut proc = Proc::spawn(&prog, &args, Stdio::null(), Stdio::piped(), log, &format!("{} capture", backend.name()))?;
        let stdout = proc.child.as_mut().and_then(|c| c.stdout.take()).ok_or_else(|| Error("recorder has no stdout".into()))?;
        Ok((Recorder::Process { proc, stdout, ch: p.channels, bytes: Vec::new() }, p.rate))
    }

    pub fn xruns(&self) -> u64 {
        match self {
            Recorder::Jack(c, _) => c.xruns(),
            _ => 0,
        }
    }
}

impl FrameSource for Recorder {
    fn channels(&self) -> usize {
        match self {
            Recorder::Process { ch, .. } => *ch,
            Recorder::Jack(_, ch) => *ch,
        }
    }

    fn read(&mut self, out: &mut [f32]) -> Result<usize> {
        match self {
            Recorder::Jack(c, ch) => {
                c.read(out)?;
                Ok(out.len() / *ch)
            }
            Recorder::Process { proc, stdout, ch, bytes } => {
                let frame = 4 * *ch;
                bytes.resize(out.len() / *ch * frame, 0);
                let mut got = 0;
                while got < bytes.len() {
                    match stdout.read(&mut bytes[got..]) {
                        Ok(0) => break,
                        Ok(n) => got += n,
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {
                            if crate::util::stop_requested() {
                                break;
                            }
                        }
                        Err(e) => return Err(e.into()),
                    }
                }
                let frames = got / frame;
                if frames == 0 && !crate::util::stop_requested() {
                    let tail = proc.log_tail();
                    if !tail.is_empty() {
                        bail!("{} ended: {tail}", proc.label);
                    }
                }
                for i in 0..frames * *ch {
                    out[i] = f32::from_le_bytes([bytes[4 * i], bytes[4 * i + 1], bytes[4 * i + 2], bytes[4 * i + 3]]);
                }
                Ok(frames)
            }
        }
    }
}

// ------------------------------------------------------------ listing

fn run(prog: &str, args: &[&str]) -> Option<String> {
    let p = which(prog)?;
    let out = std::process::Command::new(p).args(args).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn alsa_devices() -> Value {
    let mut devices = Vec::new();
    if let Ok(text) = std::fs::read_to_string("/proc/asound/pcm") {
        for line in text.lines() {
            let parts: Vec<&str> = line.split(':').map(str::trim).collect();
            let Some((card, dev)) = parts.first().and_then(|id| id.split_once('-')) else { continue };
            let (Ok(card), Ok(dev)) = (card.parse::<u32>(), dev.parse::<u32>()) else { continue };
            let name = parts.get(1).copied().unwrap_or("");
            for (kind, dir) in [("playback", "playback"), ("capture", "capture")] {
                if parts.iter().any(|p| p.starts_with(kind)) {
                    devices.push(json!({"id": format!("plughw:{card},{dev}"), "raw": format!("hw:{card},{dev}"), "name": name, "direction": dir}));
                }
            }
        }
    }
    let tools = json!({"aplay": which("aplay").is_some(), "arecord": which("arecord").is_some(), "ffmpeg-alsa": which("ffmpeg").is_some()});
    let available = std::path::Path::new("/proc/asound").exists();
    json!({"backend": "alsa", "available": available, "note": if available { "" } else { "no ALSA sound cards (/proc/asound missing)" }, "tools": tools, "devices": devices})
}

fn pipewire_devices() -> Value {
    if which("pw-cat").is_none() {
        return json!({"backend": "pipewire", "available": false, "note": "pw-cat not installed (pipewire-bin)", "devices": []});
    }
    let mut devices = Vec::new();
    let mut note = String::new();
    match run("pw-dump", &[]).and_then(|t| serde_json::from_str::<Value>(&t).ok()) {
        Some(Value::Array(objs)) => {
            for o in objs {
                if o["type"] != "PipeWire:Interface:Node" {
                    continue;
                }
                let props = &o["info"]["props"];
                let class = props["media.class"].as_str().unwrap_or("");
                let dir = match class {
                    "Audio/Sink" => "playback",
                    "Audio/Source" | "Audio/Source/Virtual" => "capture",
                    _ => continue,
                };
                devices.push(json!({"id": props["node.name"], "name": props["node.description"], "direction": dir, "serial": props["object.serial"]}));
            }
        }
        _ => note = "pw-dump unavailable or no server; pass --device=<node.name> manually".into(),
    }
    json!({"backend": "pipewire", "available": true, "note": note, "devices": devices})
}

fn pulse_devices() -> Value {
    if which("pacat").is_none() {
        return json!({"backend": "pulse", "available": false, "note": "pacat not installed (pulseaudio-utils)", "devices": []});
    }
    let mut devices = Vec::new();
    for (what, dir) in [("sinks", "playback"), ("sources", "capture")] {
        if let Some(text) = run("pactl", &["list", "short", what]) {
            for line in text.lines() {
                let cols: Vec<&str> = line.split('\t').collect();
                if let Some(name) = cols.get(1) {
                    devices.push(json!({"id": name, "name": name, "direction": dir, "spec": cols.get(3).copied().unwrap_or("")}));
                }
            }
        }
    }
    json!({"backend": "pulse", "available": true, "devices": devices})
}

fn jack_devices() -> Value {
    match crate::jack::list_ports() {
        Ok((sinks, sources, rate, buf)) => {
            let mut devices: Vec<Value> = sinks.iter().map(|p| json!({"id": p, "name": p, "direction": "playback"})).collect();
            devices.extend(sources.iter().map(|p| json!({"id": p, "name": p, "direction": "capture"})));
            json!({"backend": "jack", "available": true, "sampleRate": rate, "bufferSize": buf, "devices": devices})
        }
        Err(e) => json!({"backend": "jack", "available": false, "note": e.0, "devices": []}),
    }
}

pub fn list(backend: &str) -> Result<Value> {
    let all = ["pipewire", "pulse", "alsa", "jack"];
    let wanted: Vec<&str> = if backend == "auto" || backend == "all" { all.to_vec() } else { vec![backend] };
    let mut out = Vec::new();
    for b in wanted {
        out.push(match b {
            "pipewire" => pipewire_devices(),
            "pulse" => pulse_devices(),
            "alsa" => alsa_devices(),
            "jack" => jack_devices(),
            other => bail!("unknown backend '{other}'"),
        });
    }
    Ok(Value::Array(out))
}
