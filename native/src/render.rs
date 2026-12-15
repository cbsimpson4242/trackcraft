// SPDX-License-Identifier: GPL-3.0-or-later
//! Streaming mixer. Clips become voices that open an FFmpeg decoder (or an
//! embedded-audio reader) shortly before they start and close as soon as they
//! end, so memory stays bounded regardless of mix length. Repeated or
//! reversed segments are processed once into a private temporary cache file.

use crate::bail;
use crate::dsp::{pan_matrix, Effect, Meter, Resampler};
use crate::media::{DecodeSpec, Decoder, FrameSource};
use crate::project::{read_embedded, Clip, Project, Source, SourceKind};
use crate::sinks::{Sink, WavWriter, SampleFormat};
use crate::util::{stop_requested, Error, Result};
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};

pub struct RenderOptions {
    pub rate: u32,
    pub channels: usize,
    pub block: usize,
    pub from: f64,
    pub to: Option<f64>,
    pub tail: f64,
    pub true_peak: bool,
    pub gain: f64,
    pub max_streams: usize,
    pub lookahead: f64,
    pub progress: bool,
}

impl FrameSource for Box<dyn FrameSource> {
    fn channels(&self) -> usize {
        (**self).channels()
    }
    fn read(&mut self, out: &mut [f32]) -> Result<usize> {
        (**self).read(out)
    }
}

struct EmbeddedReader {
    file: File,
    offset: u64,
    src: Source,
    pos: u64,
    end: u64,
    tmp: Vec<f32>,
}

impl FrameSource for EmbeddedReader {
    fn channels(&self) -> usize {
        self.src.channels as usize
    }
    fn read(&mut self, out: &mut [f32]) -> Result<usize> {
        let ch = self.src.channels as usize;
        let n = (out.len() / ch).min(self.end.saturating_sub(self.pos) as usize);
        if n == 0 {
            return Ok(0);
        }
        read_embedded(&self.file, self.offset, &self.src, self.pos, n, &mut self.tmp)?;
        out[..n * ch].copy_from_slice(&self.tmp[..n * ch]);
        self.pos += n as u64;
        Ok(n)
    }
}

/// Embedded sources that need rubberband are extracted once to a float WAV.
pub struct Workspace {
    pub temp: PathBuf,
    extracted: HashMap<usize, PathBuf>,
    caches: HashMap<String, (PathBuf, u64)>,
    counter: usize,
}

impl Workspace {
    pub fn new(temp: &Path) -> Workspace {
        Workspace { temp: temp.to_path_buf(), extracted: HashMap::new(), caches: HashMap::new(), counter: 0 }
    }

    fn log(&mut self, what: &str) -> PathBuf {
        self.counter += 1;
        self.temp.join(format!("{what}-{}.log", self.counter))
    }

    fn source_path(&mut self, p: &Project, si: usize) -> Result<PathBuf> {
        let src = &p.sources[si];
        match &src.kind {
            SourceKind::File(f) => Ok(f.clone()),
            SourceKind::Embedded { file, offset } => {
                if let Some(path) = self.extracted.get(&si) {
                    return Ok(path.clone());
                }
                let path = self.temp.join(format!("source-{si}.wav"));
                let f = File::open(file)?;
                let ch = src.channels as usize;
                let mut w = WavWriter::new(BufWriter::new(File::create(&path)?), src.rate, ch, SampleFormat::F32)?;
                let total = src.frames.unwrap_or(0);
                let mut pos = 0;
                let mut buf = Vec::new();
                while pos < total {
                    let n = (total - pos).min(65536) as usize;
                    read_embedded(&f, *offset, src, pos, n, &mut buf)?;
                    w.write(&buf)?;
                    pos += n as u64;
                }
                w.finish()?;
                self.extracted.insert(si, path.clone());
                Ok(path)
            }
        }
    }

    /// Open a reader producing the clip's processed audio at `rate`, starting
    /// `skip` timeline seconds into one repetition.
    pub fn open_stream(&mut self, p: &Project, clip: &Clip, rate: u32, skip: f64) -> Result<Box<dyn FrameSource>> {
        let src = p.sources[clip.source].clone();
        let src_pos = clip.src_offset + skip * clip.speed;
        let remaining = (clip.src_len - skip * clip.speed).max(0.0);
        let ch = src.decode_channels();
        let unity = (clip.speed - 1.0).abs() < 1e-12;
        let needs_rb = clip.pitch.abs() > 1e-9 || (clip.stretch && !unity);
        let pitch_ratio = 2f64.powf(clip.pitch / 12.0);
        if needs_rb {
            if !(0.01..=100.0).contains(&clip.speed) || !(0.01..=100.0).contains(&pitch_ratio) {
                bail!("time-stretch ratio {:.4} or pitch ratio {:.4} outside rubberband's 0.01..100 range", clip.speed, pitch_ratio);
            }
            let path = self.source_path(p, clip.source)?;
            let log = Some(self.log("decode"));
            if clip.stretch || unity {
                let d = Decoder::start(DecodeSpec { path: &path, seek: src_pos, duration: Some(remaining), channels: ch, out_rate: Some(rate), rubberband: Some((if clip.stretch { clip.speed } else { 1.0 }, pitch_ratio)), log })?;
                return Ok(Box::new(d));
            }
            // Varispeed plus an independent pitch shift.
            let d = Decoder::start(DecodeSpec { path: &path, seek: src_pos, duration: Some(remaining), channels: ch, out_rate: None, rubberband: Some((1.0, pitch_ratio)), log })?;
            let step = src.rate as f64 * clip.speed / rate as f64;
            return Ok(Box::new(Resampler::new(Box::new(d) as Box<dyn FrameSource>, step, 0.0)));
        }
        match &src.kind {
            SourceKind::File(path) => {
                let log = Some(self.log("decode"));
                if unity {
                    let d = Decoder::start(DecodeSpec { path, seek: src_pos, duration: Some(remaining), channels: ch, out_rate: Some(rate), rubberband: None, log })?;
                    Ok(Box::new(d))
                } else {
                    let d = Decoder::start(DecodeSpec { path, seek: src_pos, duration: Some(remaining), channels: ch, out_rate: None, rubberband: None, log })?;
                    let step = src.rate as f64 * clip.speed / rate as f64;
                    Ok(Box::new(Resampler::new(Box::new(d) as Box<dyn FrameSource>, step, 0.0)))
                }
            }
            SourceKind::Embedded { file, offset } => {
                let start = src_pos * src.rate as f64;
                let first = start.floor().max(0.0) as u64;
                let frac = start - first as f64;
                let end = ((clip.src_offset + clip.src_len) * src.rate as f64).ceil() as u64;
                let end = end.min(src.frames.unwrap_or(0));
                let reader = EmbeddedReader { file: File::open(file)?, offset: *offset, src: src.clone(), pos: first, end, tmp: Vec::new() };
                let step = src.rate as f64 * clip.speed / rate as f64;
                if (step - 1.0).abs() < 1e-12 && frac.abs() < 1e-9 {
                    Ok(Box::new(reader))
                } else {
                    Ok(Box::new(Resampler::new(Box::new(reader) as Box<dyn FrameSource>, step, frac)))
                }
            }
        }
    }

    fn cache_key(clip: &Clip) -> String {
        format!("{}|{:.9}|{:.9}|{:.12}|{:.6}|{}|{}", clip.source, clip.src_offset, clip.src_len, clip.speed, clip.pitch, clip.stretch, clip.reverse)
    }

    /// Process one repetition into a raw interleaved f32 file (reversed when
    /// requested). Returns path and frame count.
    fn cache(&mut self, p: &Project, clip: &Clip, rate: u32) -> Result<(PathBuf, u64)> {
        let key = Self::cache_key(clip);
        if let Some(c) = self.caches.get(&key) {
            return Ok(c.clone());
        }
        // Reversed segments must start exactly on the last real frame.
        let frames = if clip.reverse { ((clip.rep_len() * rate as f64).round() as u64).max(1) } else { (clip.rep_len() * rate as f64).ceil() as u64 + 1 };
        let mut reader = self.open_stream(p, clip, rate, 0.0)?;
        let ch = reader.channels();
        let id = self.caches.len();
        let fwd = self.temp.join(format!("segment-{id}.f32"));
        let mut w = BufWriter::with_capacity(1 << 20, File::create(&fwd)?);
        let mut buf = vec![0f32; 8192 * ch];
        let mut done = 0u64;
        let mut bytes = Vec::new();
        while done < frames {
            if stop_requested() {
                bail!("interrupted");
            }
            let want = ((frames - done) as usize).min(8192);
            let got = read_full(&mut reader, &mut buf[..want * ch])?;
            for v in &mut buf[got * ch..want * ch] {
                *v = 0.0;
            }
            bytes.clear();
            for v in &buf[..want * ch] {
                bytes.extend_from_slice(&v.to_le_bytes());
            }
            w.write_all(&bytes)?;
            done += want as u64;
        }
        w.flush()?;
        drop(w);
        drop(reader);
        let path = if clip.reverse {
            let rev = self.temp.join(format!("segment-{id}-reversed.f32"));
            let src = File::open(&fwd)?;
            let mut out = BufWriter::with_capacity(1 << 20, File::create(&rev)?);
            let fb = 4 * ch as u64;
            let mut end = frames;
            let mut chunk = Vec::new();
            while end > 0 {
                let n = end.min(8192);
                chunk.resize((n * fb) as usize, 0);
                src.read_exact_at(&mut chunk, (end - n) * fb)?;
                for f in (0..n as usize).rev() {
                    out.write_all(&chunk[f * fb as usize..(f + 1) * fb as usize])?;
                }
                end -= n;
            }
            out.flush()?;
            std::fs::remove_file(&fwd)?;
            rev
        } else {
            fwd
        };
        self.caches.insert(key, (path.clone(), frames));
        Ok((path, frames))
    }
}

/// Read until `out` is full or the source ends.
pub fn read_full(src: &mut dyn FrameSource, out: &mut [f32]) -> Result<usize> {
    let ch = src.channels();
    let want = out.len() / ch;
    let mut got = 0;
    while got < want {
        let n = src.read(&mut out[got * ch..want * ch])?;
        if n == 0 {
            break;
        }
        got += n;
    }
    Ok(got)
}

enum Reader {
    Stream(Box<dyn FrameSource>),
    Cached { file: File, frames: u64, bytes: Vec<u8> },
}

struct Voice {
    track: usize,
    clip: Clip,
    ch: usize,
    start_f: i64,
    end_f: i64,
    reader: Option<Reader>,
}

impl Voice {
    fn rep_bounds(&self, rate: f64, t: i64) -> (i64, i64) {
        let s0 = self.clip.start * rate;
        let rl = self.clip.rep_len() * rate;
        let mut k = ((t as f64 - s0) / rl).floor().max(0.0);
        let b = |k: f64| (s0 + k * rl).round() as i64;
        while k > 0.0 && t < b(k) {
            k -= 1.0;
        }
        while t >= b(k + 1.0) && k + 1.0 < self.clip.repeats as f64 {
            k += 1.0;
        }
        (b(k), b(k + 1.0).min(self.end_f))
    }

    /// Gain and per-repetition fades, as the editor's clip envelope.
    fn envelope(&self, rate: f64, t: i64, rep_start: i64) -> f64 {
        let c = &self.clip;
        let x = (t - rep_start) as f64 / rate;
        let total = c.rep_len();
        let fi = c.fade_in.min(total);
        let fo = c.fade_out.min(total - fi);
        let mut g = c.gain;
        if fi > 0.0 && x < fi {
            g *= (x / fi).clamp(0.0, 1.0);
        }
        if fo > 0.0 && total - x < fo {
            g *= ((total - x) / fo).clamp(0.0, 1.0);
        }
        g
    }
}

pub struct RenderResult {
    pub frames: u64,
    pub seconds: f64,
    pub loudness: crate::dsp::Loudness,
    pub approximations: Vec<String>,
    pub peak_streams: usize,
    pub cached_segments: usize,
}

pub struct Stem {
    pub track: usize,
    pub sink: Box<dyn Sink>,
}

pub fn audible_tracks(p: &Project) -> Vec<bool> {
    let solo = p.tracks.iter().any(|t| t.solo);
    p.tracks.iter().map(|t| !t.mute && (!solo || t.solo) && t.volume > 0.0).collect()
}

pub fn timeline_end(p: &Project, o: &RenderOptions) -> f64 {
    o.to.unwrap_or(p.end() + o.tail)
}

/// Render the project into `sink` (and optional per-track stems).
pub fn render(p: &Project, o: &RenderOptions, ws: &mut Workspace, sink: &mut dyn Sink, stems: &mut [Stem]) -> Result<RenderResult> {
    if !(1..=2).contains(&o.channels) {
        bail!("mix output supports 1 or 2 channels");
    }
    let rate = o.rate as f64;
    let f0 = (o.from * rate).round() as i64;
    let f1 = (timeline_end(p, o) * rate).round() as i64;
    if f1 <= f0 {
        bail!("nothing to render: range {:.3}s..{:.3}s is empty", o.from, timeline_end(p, o));
    }
    let audible = audible_tracks(p);
    let mut voices: Vec<Voice> = Vec::new();
    for (ti, t) in p.tracks.iter().enumerate() {
        if !audible[ti] {
            continue;
        }
        for c in &t.clips {
            let start_f = (c.start * rate).round() as i64;
            let end_f = (c.end() * rate).round() as i64;
            if end_f <= f0 || start_f >= f1 || c.gain <= 0.0 {
                continue;
            }
            voices.push(Voice { track: ti, ch: p.sources[c.source].decode_channels(), clip: c.clone(), start_f, end_f, reader: None });
        }
    }
    voices.sort_by_key(|v| v.start_f);
    // Track buses use the widest source on the track, like Web Audio's
    // "max" channel-count mode.
    let bus_ch: Vec<usize> = (0..p.tracks.len())
        .map(|ti| if p.tracks[ti].mono { 1 } else { voices.iter().filter(|v| v.track == ti).map(|v| v.ch).max().unwrap_or(1) })
        .collect();
    let mut effects: Vec<Vec<Effect>> = p.tracks.iter().enumerate().map(|(ti, t)| t.devices.iter().map(|d| Effect::new(d, o.rate, p.bpm, bus_ch[ti])).collect()).collect();
    let mut approximations: Vec<String> = Vec::new();
    for (ti, fx) in effects.iter().enumerate() {
        if !audible[ti] {
            continue;
        }
        for e in fx {
            if let Some(a) = e.approximation() {
                let m = format!("track '{}': {a}", p.tracks[ti].name);
                if !approximations.contains(&m) {
                    approximations.push(m);
                }
            }
        }
    }
    // Pre-build caches for repeated or reversed clips.
    let mut cached = HashMap::new();
    for (i, v) in voices.iter().enumerate() {
        if v.clip.repeats > 1 || v.clip.reverse {
            cached.insert(i, ws.cache(p, &v.clip, o.rate)?);
        }
    }
    let mut meter = Meter::new(o.rate, o.channels, o.true_peak);
    let block = o.block.clamp(64, 65536);
    let lookahead = (o.lookahead * rate) as i64;
    let mut buses: Vec<Vec<f32>> = bus_ch.iter().map(|c| vec![0.0; block * c]).collect();
    let mut master = vec![0f32; block * 2];
    let mut processed = vec![0f32; block * 2];
    let mut kernel = None;
    let mut rooms: Vec<_> = p.tracks.iter().enumerate().map(|(ti,t)|{
        (audible[ti] && t.send > 0.0).then(|| {
            let impulse = kernel.get_or_insert_with(|| crate::room::Kernel::new(o.rate,block));
            crate::room::Room::new(impulse.clone())
        })
    }).collect();
    let mut out = vec![0f32; block * o.channels];
    let mut stem_buf = vec![0f32; block * o.channels];
    let mut tmp = vec![0f32; block * 2];
    let mut next = 0usize;
    let mut active: Vec<usize> = Vec::new();
    let mut peak_streams = 0;
    let started = std::time::Instant::now();
    let mut last_progress = started;
    let mut pos = f0;
    while pos < f1 {
        if stop_requested() {
            bail!("interrupted");
        }
        let n = ((f1 - pos) as usize).min(block);
        let b1 = pos + n as i64;
        while next < voices.len() && voices[next].start_f < b1 + lookahead {
            active.push(next);
            next += 1;
        }
        for &vi in &active {
            let v = &mut voices[vi];
            if v.reader.is_none() {
                let open_f = v.start_f.max(f0);
                v.reader = Some(match cached.get(&vi) {
                    Some((path, frames)) => Reader::Cached { file: File::open(path)?, frames: *frames, bytes: Vec::new() },
                    None => Reader::Stream(ws.open_stream(p, &v.clip, o.rate, (open_f - v.start_f) as f64 / rate)?),
                });
            }
        }
        let streams = active.iter().filter(|&&vi| matches!(voices[vi].reader, Some(Reader::Stream(_)))).count();
        peak_streams = peak_streams.max(streams);
        if streams > o.max_streams {
            bail!("{streams} clips overlap at {:.3}s, above the limit of {} concurrent decoders (raise --max-streams)", pos as f64 / rate, o.max_streams);
        }
        for b in buses.iter_mut() {
            b.iter_mut().for_each(|x| *x = 0.0);
        }
        for &vi in &active {
            let v = &mut voices[vi];
            let s = v.start_f.max(pos);
            let e = v.end_f.min(b1);
            if s >= e {
                continue;
            }
            let ch = v.ch;
            let bc = bus_ch[v.track];
            let mut t = s;
            while t < e {
                // Segment that stays within one repetition.
                let (rs, re) = v.rep_bounds(rate, t);
                let seg_end = e.min(re.max(t + 1));
                let len = (seg_end - t) as usize;
                let buf = &mut tmp[..len * ch];
                match v.reader.as_mut().expect("opened") {
                    Reader::Stream(r) => {
                        let got = read_full(r.as_mut(), buf)?;
                        buf[got * ch..].iter_mut().for_each(|x| *x = 0.0);
                    }
                    Reader::Cached { file, frames, bytes } => {
                        let off = (t - rs) as u64;
                        let avail = frames.saturating_sub(off).min(len as u64) as usize;
                        bytes.resize(avail * ch * 4, 0);
                        file.read_exact_at(bytes, off * ch as u64 * 4)?;
                        for i in 0..avail * ch {
                            buf[i] = f32::from_le_bytes([bytes[4 * i], bytes[4 * i + 1], bytes[4 * i + 2], bytes[4 * i + 3]]);
                        }
                        buf[avail * ch..].iter_mut().for_each(|x| *x = 0.0);
                    }
                }
                let bus = &mut buses[v.track];
                let track = &p.tracks[v.track];
                let auto = !track.automation.is_empty();
                for i in 0..len {
                    let ti = t + i as i64;
                    let mut g = v.envelope(rate, ti, rs);
                    if auto {
                        g *= track.automation_at(ti as f64 / rate);
                    }
                    let g = g as f32;
                    let bi = (t - pos) as usize + i;
                    if ch == bc {
                        for c in 0..ch {
                            bus[bi * bc + c] += buf[i * ch + c] * g;
                        }
                    } else if bc == 1 {
                        // Mono track: Web Audio "speakers" down-mix.
                        bus[bi] += (buf[2 * i] + buf[2 * i + 1]) * 0.5 * g;
                    } else {
                        // Mono clip on a stereo bus: Web Audio "speakers" up-mix.
                        bus[bi * bc] += buf[i] * g;
                        bus[bi * bc + 1] += buf[i] * g;
                    }
                }
                t = seg_end;
            }
        }
        active.retain(|&vi| {
            if voices[vi].end_f <= b1 {
                voices[vi].reader = None;
                false
            } else {
                true
            }
        });
        master[..n * 2].iter_mut().for_each(|x| *x = 0.0);
        let mg = (p.master * o.gain) as f32;
        for (ti, t) in p.tracks.iter().enumerate() {
            if !audible[ti] {
                continue;
            }
            let bc = bus_ch[ti];
            let bus = &mut buses[ti][..n * bc];
            if t.phase {
                bus.iter_mut().for_each(|x| *x = -*x);
            }
            for e in effects[ti].iter_mut() {
                e.process(bus, bc);
            }
            let m = pan_matrix(t.pan, bc);
            let vol = t.volume;
            let stem = stems.iter_mut().find(|s| s.track == ti);
            for i in 0..n {
                let (l, r) = if bc == 1 { (bus[i] as f64, 0.0) } else { (bus[2 * i] as f64, bus[2 * i + 1] as f64) };
                let (ol, or) = if o.channels == 1 {
                    // Mono mixes skip the panner: mono stays unity, stereo is (L+R)/2.
                    let mono = (if bc == 1 { l } else { (l + r) * 0.5 } * vol) as f32;
                    (mono, mono)
                } else {
                    (((m[0] * l + m[1] * r) * vol) as f32, ((m[2] * l + m[3] * r) * vol) as f32)
                };
                processed[2 * i] = ol;
                processed[2 * i + 1] = or;
            }
            if let Some(room) = &mut rooms[ti] {
                room.mix(&mut processed[..n * 2], t.send as f32);
            }
            for i in 0..n {
                let (ol, or) = (processed[2 * i], processed[2 * i + 1]);
                master[2 * i] += ol;
                master[2 * i + 1] += or;
                if stem.is_some() {
                    if o.channels == 1 {
                        stem_buf[i] = (ol + or) * 0.5 * mg;
                    } else {
                        stem_buf[2 * i] = ol * mg;
                        stem_buf[2 * i + 1] = or * mg;
                    }
                }
            }
            if let Some(s) = stem {
                s.sink.write(&stem_buf[..n * o.channels])?;
            }
        }
        for i in 0..n {
            let (l, r) = (master[2 * i] * mg, master[2 * i + 1] * mg);
            if o.channels == 1 {
                out[i] = (l + r) * 0.5;
            } else {
                out[2 * i] = l;
                out[2 * i + 1] = r;
            }
        }
        meter.push(&out[..n * o.channels]);
        sink.write(&out[..n * o.channels])?;
        pos = b1;
        if o.progress && last_progress.elapsed().as_secs_f64() > 2.0 {
            last_progress = std::time::Instant::now();
            let done = (pos - f0) as f64 / (f1 - f0) as f64;
            eprintln!("  {:5.1}%  {} of {}  ({:.0}x realtime)", done * 100.0, crate::util::fmt_time(pos as f64 / rate), crate::util::fmt_time(f1 as f64 / rate), (pos - f0) as f64 / rate / started.elapsed().as_secs_f64().max(1e-6));
        }
    }
    Ok(RenderResult {
        frames: (f1 - f0) as u64,
        seconds: (f1 - f0) as f64 / rate,
        loudness: meter.result(),
        approximations,
        peak_streams,
        cached_segments: ws.caches.len(),
    })
}

/// Decode any audio file through FFmpeg (or a float/PCM WAV natively) and
/// feed it to a meter.
pub fn analyze_file(path: &Path, true_peak: bool, temp: &Path) -> Result<(crate::dsp::Loudness, f64, u32, usize)> {
    let info = crate::media::probe(path)?;
    let ch = info.channels.clamp(1, 8) as usize;
    let mut dec = Decoder::start(DecodeSpec { path, seek: 0.0, duration: None, channels: ch, out_rate: None, rubberband: None, log: Some(temp.join("analyze.log")) })?;
    let mut meter = Meter::new(info.rate, ch, true_peak);
    let mut buf = vec![0f32; 16384 * ch];
    loop {
        if stop_requested() {
            bail!("interrupted");
        }
        let n = dec.read(&mut buf)?;
        if n == 0 {
            break;
        }
        meter.push(&buf[..n * ch]);
    }
    let frames = meter.frames;
    dec.finish().map_err(|e| Error(format!("analysis decode failed: {e}")))?;
    Ok((meter.result(), frames as f64 / info.rate as f64, info.rate, ch))
}

/// Copy embedded `.trackcraft` sources out as float WAV files.
pub fn extract_sources(p: &Project, dir: &Path) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for (i, s) in p.sources.iter().enumerate() {
        let SourceKind::Embedded { file, offset } = &s.kind else { continue };
        let path = dir.join(format!("source-{i}.wav"));
        if path.exists() {
            bail!("{} already exists", path.display());
        }
        let f = File::open(file)?;
        let mut w = WavWriter::new(BufWriter::new(File::create(&path)?), s.rate, s.channels as usize, SampleFormat::F32)?;
        let total = s.frames.unwrap_or(0);
        let mut pos = 0;
        let mut buf = Vec::new();
        while pos < total {
            let n = (total - pos).min(65536) as usize;
            read_embedded(&f, *offset, s, pos, n, &mut buf)?;
            w.write(&buf)?;
            pos += n as u64;
        }
        w.finish()?;
        out.push(path);
    }
    Ok(out)
}
