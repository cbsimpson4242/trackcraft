// SPDX-License-Identifier: GPL-3.0-or-later
//! Only complete stereo frames cross the device boundary. Disk reads, mixing,
//! WAV writes and state changes happen away from both CPAL callbacks.
use crate::session::{self, Fx, Session, MAX_FRAMES, RATE};
use anyhow::{anyhow, bail, ensure, Context, Result};
use cpal::{
    traits::{DeviceTrait, HostTrait, StreamTrait},
    Device, FromSample, Sample, SampleFormat, SizedSample, Stream, StreamConfig,
};
use hound::{WavReader, WavWriter};
use rtrb::{Consumer, Producer, RingBuffer};
use std::{
    fs::File,
    io::{BufReader, BufWriter},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed},
        mpsc, Arc,
    },
    thread::{self, JoinHandle},
    time::Duration,
};
use trackcraft_native::{
    mixer::{BlockMixer, Controls},
    project::{Device as Insert, Project, Track},
    transport::Transport,
};

const BLOCK: usize = 256;
type Frame = [f32; 2];

#[cfg(test)]
mod tests;

pub mod audition;
pub mod mastering;
pub mod modular;
mod notes;
mod performance;
pub mod plugins;
pub mod rate;
pub mod routing;
pub mod sound;
mod stems;
pub use performance::{automation as curve_value, Launch};
struct Source {
    synth: modular::Engine,
    instrument: bool,
    notes: Option<notes::Notes>,
    rack: sound::Rack,
    host: Option<plugins::Host>,
    next: Option<i64>,
    sections: Arc<[session::Section]>,
    group: usize,
    gain: f32,
    post: [f32; BLOCK],
    pan_curve: Vec<(u64, f32)>,
    stepped: bool,
    follow: u8,
    feedback: Option<(usize, mpsc::Sender<Launch>)>,
    slots: Option<Vec<Option<session::Clip>>>,
    depth: f32,
    pan_depth: f32,
    radians_per_beat: f64,
    active: Option<Launch>,
    pending: std::collections::VecDeque<Launch>,
    automation: Vec<(u64, f32)>,
    bus: bool,
    duck: bool,
    wav: WavReader<BufReader<File>>,
    pos: u64,
    clips: Vec<session::Clip>,
}

pub struct Graph {
    router: Option<routing::Router>,
    spans: Vec<(u64, usize, session::Section)>,
    sections: Vec<session::Section>,
    quantum: u32,
    end: u64,
    envelope: [f32; session::MAX_TRACKS],
    routed: bool,
    mixer: BlockMixer,
    cursor: Transport,
    sources: Vec<Source>,
    master: f32,
}

/// Numbered groups and their ducking, from post-fader track signals.
fn group_gains<'a>(
    sources: &mut [Source],
    envelope: &mut [f32; session::MAX_TRACKS],
    frames: usize,
    stem: impl Fn(usize) -> &'a [f32],
) {
    for i in 0..frames {
        let mut groups = [[0f32; 2]; session::MAX_TRACKS];
        for (j, source) in sources.iter().enumerate().filter(|(_, s)| s.bus) {
            let stem = stem(j);
            for ch in 0..2 {
                groups[source.group][ch] += stem[2 * i + ch] * source.gain;
            }
        }
        for (pair, env) in groups.iter().zip(envelope.iter_mut()) {
            let peak = pair[0].abs().max(pair[1].abs());
            let rate = if peak > *env { 0.01 } else { 0.0002 };
            *env += rate * (peak - *env);
        }
        for source in sources.iter_mut() {
            source.post[i] = if source.bus {
                source.gain
            } else if source.duck {
                1. / (1. + 6. * envelope[source.group])
            } else {
                1.
            };
        }
    }
}

impl Graph {
    fn set_controls(&mut self, track: usize, controls: Controls) {
        match &mut self.router {
            Some(router) => router.set_controls(&mut self.mixer, track, controls),
            None => {
                self.mixer.set_controls(track, controls);
            }
        }
    }
    fn track_peak(&self, track: usize) -> f32 {
        if let Some(router) = &self.router {
            let [l, r] = router.level(track);
            return l.max(r);
        }
        let stem = self.mixer.stem(track).unwrap();
        stem.iter().fold(0f32, |max, v| max.max(v.abs()))
    }
    pub fn new(s: &Session, start: u64, cycle: bool) -> Result<Self> {
        let end = s.end();
        ensure!(start < end, "Move the cursor inside the arrangement");
        let mut cursor = Transport::new(0..end as i64).unwrap();
        cursor.seek(start as i64).unwrap();
        if cycle {
            cursor.set_loop(Some(0..end as i64)).unwrap();
        }
        let mut tracks = vec![];
        let mut sources = vec![];
        let map: Arc<[session::Section]> = s.sections().into();
        for t in &s.tracks {
            let lane = &t.lane;
            let mut devices = vec![];
            if lane.fx != Fx::Dry {
                let mut params = serde_json::Map::new();
                params.insert("cutoff".into(), lane.cutoff.into());
                let kind = match lane.fx {
                    Fx::Filter => "filter",
                    Fx::Drive => "drive",
                    Fx::Delay => "delay",
                    Fx::Dry => unreachable!(),
                };
                devices.push(Insert {
                    kind: kind.into(),
                    enabled: true,
                    params,
                });
            }
            for device in lane.chain.iter().filter(|d| d.enabled) {
                let mut params = serde_json::Map::new();
                let kind = match device.fx {
                    Fx::Dry => continue,
                    Fx::Filter => {
                        params.insert("cutoff".into(), device.amount.into());
                        "filter"
                    }
                    Fx::Drive => {
                        params.insert("drive".into(), device.amount.into());
                        "drive"
                    }
                    Fx::Delay => {
                        params.insert("time".into(), device.amount.into());
                        params.insert("feedback".into(), device.feedback.into());
                        params.insert("mix".into(), device.mix.into());
                        "delay"
                    }
                };
                devices.push(Insert {
                    kind: kind.into(),
                    enabled: true,
                    params,
                });
            }
            tracks.push(Track {
                name: lane.name.clone(),
                volume: lane.volume,
                pan: lane.pan,
                mute: lane.mute,
                solo: lane.solo,
                devices,
                clips: vec![],
                phase: false,
                mono: false,
                automation: vec![],
                send: lane.send,
            });
            let wav = WavReader::open(&t.media.path)?;
            ensure!(
                wav.spec() == session::spec() && u64::from(wav.duration()) == t.media.frames,
                "Source changed: {}",
                lane.name
            );
            let host = lane
                .plugin
                .as_ref()
                .filter(|_| !lane.bypass)
                .map(plugins::Host::open)
                .transpose()?;
            ensure!(
                host.as_ref().is_none_or(|p| p.latency() <= RATE * 2),
                "Plugin latency exceeds two seconds"
            );
            let instrument = !lane.bypass
                && lane
                    .plugin
                    .as_ref()
                    .is_some_and(plugins::Plugin::instrument);
            if instrument {
                ensure!(
                    t.sequence().is_ok(),
                    "Choose a MIDI track for {}",
                    lane.name
                );
            }
            sources.push(Source {
                instrument,
                synth: modular::Engine::new(&lane.modular, s.bpm)?,
                notes: (instrument || lane.modular.active()).then(|| notes::Notes::new(t)),
                rack: sound::Rack::new(&lane.sound, s.bpm)?,
                host,
                next: None,
                sections: map.clone(),
                group: lane.group as usize,
                gain: s.group_gain(lane.group),
                post: [1.; BLOCK],
                pan_curve: lane.pan_curve.clone(),
                stepped: lane.stepped,
                follow: lane.follow,
                feedback: None,
                depth: lane.depth,
                pan_depth: lane.pan_depth,
                slots: lane.slots.clone(),
                radians_per_beat: std::f64::consts::TAU / lane.period as f64,
                active: None,
                pending: Default::default(),
                automation: lane.automation.clone(),
                bus: lane.bus,
                duck: lane.duck,
                wav,
                pos: 0,
                clips: lane.clips.clone(),
            });
        }
        let p = Project {
            name: String::new(),
            bpm: s.bpm as f64,
            master: 1.,
            sources: vec![],
            tracks,
            warnings: vec![],
            sample_rate: Some(RATE),
            channels: Some(2),
            normalize_lufs: None,
            ceiling_db: None,
            range: None,
        };
        let mut mixer = BlockMixer::prepare(&p, RATE, BLOCK, &vec![2; s.tracks.len()], 2, 1.)?;
        let router = routing::Router::new(s, s.bpm)?;
        if let Some(router) = &router {
            router.prepare(&mut mixer);
        }
        Ok(Self {
            router,
            spans: Vec::with_capacity(BLOCK),
            end,

            sections: s.sections(),
            quantum: s.quantum,
            envelope: [0.; session::MAX_TRACKS],
            routed: sources.iter().any(|s| s.bus),
            mixer,
            cursor,
            sources,
            master: s.master,
        })
    }

    fn block(&mut self, out: &mut [Frame; BLOCK]) -> Result<usize> {
        let sources = &mut self.sources;
        let mut clock = self.cursor.clone();
        let pcm = self
            .mixer
            .process_timeline(&mut self.cursor, |track, span, dst| -> Result<()> {
                sources[track].read(span, dst)
            })?;
        let frames = pcm.len() / 2;
        if let Some(router) = &mut self.router {
            router.load(&self.mixer, frames);
            if self.routed {
                group_gains(sources, &mut self.envelope, frames, |i| router.track(i));
                for (i, source) in sources.iter().enumerate() {
                    router.scale(i, &source.post);
                }
            }
            // Bus effects follow the same loops and tempo sections as tracks.
            self.spans.clear();
            let mut left = frames;
            while let Some(mut span) = clock.next_span(left) {
                left -= (span.end - span.start) as usize;
                while span.start < span.end {
                    let at = span.start as u64;
                    let section =
                        self.sections[self.sections.partition_point(|s| s.frame <= at) - 1];
                    let end = (span.end as u64).min(section.end);
                    self.spans.push((at, (end - at) as usize, section));
                    span.start = end as i64;
                }
            }
            router.run(&self.spans, frames);
            for (i, dst) in out.iter_mut().take(frames).enumerate() {
                *dst = [0.; 2];
                for j in (0..router.len()).filter(|&j| router.direct(j)) {
                    let stem = router.stem(j);
                    dst[0] += stem[2 * i];
                    dst[1] += stem[2 * i + 1];
                }
                dst[0] *= self.master;
                dst[1] *= self.master;
            }
            return Ok(frames);
        }
        if !self.routed {
            for (dst, src) in out.iter_mut().zip(pcm.chunks_exact(2)) {
                *dst = [src[0] * self.master, src[1] * self.master];
            }
            return Ok(frames);
        }
        // Post-fader key sums and gains are shared with the stem writer.
        let mixer = &self.mixer;
        group_gains(sources, &mut self.envelope, frames, |i| {
            mixer.stem(i).unwrap()
        });
        for (i, dst) in out.iter_mut().take(frames).enumerate() {
            *dst = [0.; 2];
            for (j, source) in sources.iter().enumerate() {
                let stem = mixer.stem(j).unwrap();
                for ch in 0..2 {
                    dst[ch] += stem[2 * i + ch] * source.post[i];
                }
            }
            for channel in dst {
                *channel *= self.master;
            }
        }
        Ok(frames)
    }
}

pub fn export(s: &Session, path: &Path) -> Result<()> {
    if path.extension().is_some_and(|x| x == "stems") {
        return stems::write(s, path);
    }
    ensure!(
        path.extension().is_some_and(|x| x == "wav"),
        "Use .wav for the mix or .stems for separate tracks"
    );
    let mut graph = Graph::new(s, 0, false)?;
    let mut block = [[0.; 2]; BLOCK];
    session::atomic_file(path, false, |file| {
        let mut wav = WavWriter::new(BufWriter::new(file), session::spec())?;
        loop {
            let n = graph.block(&mut block)?;
            if n == 0 {
                break;
            }
            for frame in &block[..n] {
                wav.write_sample(frame[0])?;
                wav.write_sample(frame[1])?;
            }
        }
        wav.finalize()?;
        Ok(())
    })
}

#[derive(Default)]
struct Stats {
    frames: AtomicU64,
    peak: AtomicU32,
    failed: AtomicBool,
    finished: AtomicBool,
    underruns: AtomicU64,
}
impl Stats {
    fn advance(&self, n: usize, peak: f32) {
        self.frames.fetch_add(n as u64, Relaxed);
        self.peak.fetch_max(peak.to_bits(), Relaxed);
    }
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Debug)]
pub struct AudioConfig {
    pub input: Option<String>,
    pub output: Option<String>,
    pub buffer: u32,
    pub channels: u16,
}
pub fn devices(input: bool) -> Result<Vec<String>> {
    let h = cpal::default_host();
    let list = if input {
        h.input_devices()?
    } else {
        h.output_devices()?
    };
    Ok(list.filter_map(|d| d.name().ok()).collect())
}
fn device(input: bool, config: &AudioConfig) -> Result<(Device, StreamConfig, SampleFormat)> {
    let host = cpal::default_host();
    let name = if input { &config.input } else { &config.output };
    let buffer = config.buffer;
    let split = config.channels;
    let d = if let Some(name) = name {
        let mut options = if input {
            host.input_devices()?
        } else {
            host.output_devices()?
        };
        Some(
            options
                .find(|d| d.name().ok().as_ref() == Some(name))
                .context("Selected device missing; reselect in Session")?,
        )
    } else if input {
        host.default_input_device()
    } else {
        host.default_output_device()
    }
    .context("No default audio device")?;
    let options: Vec<_> = if input {
        d.supported_input_configs()?.collect()
    } else {
        d.supported_output_configs()?.collect()
    };
    let range = options
        .into_iter()
        .filter(|r| {
            (if input && split > 0 {
                r.channels() == split && split <= 16
            } else {
                r.channels() == 2 || (input && r.channels() == 1)
            }) && r.min_sample_rate().0 <= RATE
                && r.max_sample_rate().0 >= RATE
                && matches!(
                    r.sample_format(),
                    SampleFormat::F32 | SampleFormat::I16 | SampleFormat::I32
                )
        })
        .max_by_key(|r| (r.channels(), r.sample_format() == SampleFormat::F32))
        .context(
            "Default device needs 48 kHz PCM; select a compatible device in Linux audio settings",
        )?;
    let mut config = range.with_sample_rate(cpal::SampleRate(RATE)).config();
    if let cpal::SupportedBufferSize::Range { min, max } = *range.buffer_size() {
        config.buffer_size =
            cpal::BufferSize::Fixed((if buffer == 0 { 512 } else { buffer }).clamp(min, max));
    }
    Ok((d, config, range.sample_format()))
}

fn output<T: SizedSample + FromSample<f32>>(
    d: &Device,
    c: &StreamConfig,
    mut rx: Consumer<Frame>,
    stats: Arc<Stats>,
    mut keys: Option<audition::Reader>,
) -> Result<Stream> {
    let error = stats.clone();
    let mut drained = false;
    Ok(d.build_output_stream(
        c,
        move |data: &mut [T], _| {
            if let Some(k) = &mut keys {
                k.drain();
            }
            let mut n = 0;
            let mut peak = 0f32;
            for pair in data.chunks_exact_mut(2) {
                let values = match rx.pop() {
                    Ok(v) => {
                        n += 1;
                        v
                    }
                    Err(_) => [0., 0.],
                };
                let cue = keys.as_mut().map_or(0., |k| k.sample());
                for (x, s) in pair.iter_mut().zip(values) {
                    let s = s + cue;
                    peak = peak.max(s.abs());
                    *x = T::from_sample(s.clamp(-1., 1.));
                }
            }
            stats.advance(n, peak);
            if n < data.len() / 2 {
                if rx.is_abandoned() && rx.slots() == 0 {
                    if drained {
                        stats.finished.store(true, Relaxed);
                    }
                    drained = true;
                } else {
                    stats.underruns.fetch_add(1, Relaxed);
                }
            }
        },
        move |_| error.failed.store(true, Relaxed),
        None,
    )?)
}

enum Update {
    Curve(usize, Vec<(u64, f32)>, Vec<(u64, f32)>, bool),
    Replace(Box<Graph>, Session),
    Launch(Option<usize>, Option<usize>),
    Strip(usize, Controls),
    Master(f32),
}
pub struct Playback {
    pub cue: audition::Cue,
    feedback: performance::Feedback,
    slots: Vec<Vec<bool>>,
    sections: Vec<session::Section>,
    quantum: u32,
    peaks: Arc<[AtomicU32]>,
    routing: Arc<routing::Meters>,
    bpm: u32,
    stream: Option<Stream>,
    stats: Arc<Stats>,
    worker: Option<JoinHandle<Result<()>>>,
    changes: mpsc::Sender<Update>,
    start: u64,
    end: u64,
    cycle: bool,
}
impl Playback {
    pub fn start(s: &Session, start: u64, cycle: bool) -> Result<Self> {
        Self::configured(s, start, cycle, &AudioConfig::default())
    }
    pub fn configured(s: &Session, start: u64, cycle: bool, config: &AudioConfig) -> Result<Self> {
        let (d, c, fmt) = device(false, config)?;
        let mut graph = Graph::new(s, start, cycle)?;
        let (mut tx, rx) = RingBuffer::new(4096);
        let stats = Arc::new(Stats::default());
        let (events, feedback) = mpsc::channel();
        let (changes, updates) = mpsc::channel();
        let (ready, primed) = mpsc::sync_channel(1);
        let peaks: Arc<[AtomicU32]> = (0..s.tracks.len()).map(|_| AtomicU32::new(0)).collect();
        let meters = peaks.clone();
        let routing = Arc::new(routing::Meters::default());
        let routes = routing.clone();
        let snapshot = s.clone();
        let worker = thread::spawn(move || -> Result<()> {
            let mut _media = snapshot;
            let mut buf = [[0.; 2]; BLOCK];
            let mut startup = Some(ready);
            while !tx.is_abandoned() {
                if tx.slots() < BLOCK {
                    thread::sleep(Duration::from_millis(1));
                    continue;
                }
                for msg in updates.try_iter() {
                    match msg {
                        Update::Curve(i, g, p, stepped) => {
                            if let Some(t) = graph.sources.get_mut(i) {
                                t.automation = g;
                                t.pan_curve = p;
                                t.stepped = stepped;
                            }
                        }
                        Update::Strip(i, v) => {
                            graph.set_controls(i, v);
                        }
                        Update::Launch(track, slot) => graph.queue(track, slot, &events),
                        Update::Master(v) => graph.master = v,
                        Update::Replace(mut replacement, media) => {
                            let frame = graph.cursor.position();
                            if frame < replacement.end as i64 {
                                replacement
                                    .cursor
                                    .seek(frame)
                                    .map_err(|_| anyhow!("Replacement cursor outside project"))?;
                                if let (Some(new), Some(old)) =
                                    (&mut replacement.router, &mut graph.router)
                                {
                                    new.adopt(old);
                                }
                                graph = *replacement;
                                _media = media;
                            }
                        }
                    }
                }
                let n = graph.block(&mut buf)?;
                if n > 0 {
                    for (i, peak) in meters.iter().enumerate() {
                        peak.fetch_max(graph.track_peak(i).to_bits(), Relaxed);
                    }
                    routes.publish(graph.router.as_ref());
                }
                for &frame in &buf[..n] {
                    tx.push(frame).expect("reserved block");
                }
                if tx.slots() <= 2048 || n < BLOCK {
                    if let Some(r) = startup.take() {
                        let _ = r.send(());
                    }
                }
                if n < BLOCK {
                    break;
                }
            }
            Ok(())
        });
        let (cue, keys) = audition::Cue::pair();
        let mut p = Self {
            cue,
            feedback: performance::Feedback::new(feedback),
            peaks,
            routing,
            sections: s.sections(),
            quantum: s.quantum,
            slots: s
                .tracks
                .iter()
                .map(|t| {
                    (0..t.lane.slot_count())
                        .map(|j| t.lane.slot(j).is_some())
                        .collect()
                })
                .collect(),
            bpm: s.bpm,
            stream: None,
            stats,
            worker: Some(worker),
            changes,
            start,
            end: s.end(),
            cycle,
        };
        if primed.recv_timeout(Duration::from_secs(3)).is_err() {
            drop(rx);
            p.stop()?;
            bail!("Could not prime playback");
        }
        // ALSA can invoke the callback during construction, before play().
        let stream = match fmt {
            SampleFormat::F32 => output::<f32>(&d, &c, rx, p.stats.clone(), Some(keys)),
            SampleFormat::I16 => output::<i16>(&d, &c, rx, p.stats.clone(), Some(keys)),
            _ => output::<i32>(&d, &c, rx, p.stats.clone(), Some(keys)),
        }?;
        p.stream = Some(stream);
        p.stream.as_ref().unwrap().play()?;
        Ok(p)
    }
    /// Replace a prepared render graph on the next block without reopening the device.
    pub fn replace_graph(&self, s: &Session, cycle: bool) -> Result<bool> {
        if self.done()
            || self.cycle != cycle
            || self.end != s.end()
            || self.bpm != s.bpm
            || self.quantum != s.quantum
            || self.sections != s.sections()
            || self.slots.len() != s.tracks.len()
            || s.tracks.iter().zip(&self.slots).any(|(t, slots)| {
                t.lane.slot_count() != slots.len()
                    || slots
                        .iter()
                        .enumerate()
                        .any(|(i, v)| *v != t.lane.slot(i).is_some())
            })
        {
            return Ok(false);
        }
        let next = Graph::new(s, 0, cycle)?;
        Ok(self
            .changes
            .send(Update::Replace(Box::new(next), s.clone()))
            .is_ok())
    }
    pub fn curve(&self, i: usize, l: &session::Lane) {
        let _ = self.changes.send(Update::Curve(
            i,
            l.automation.clone(),
            l.pan_curve.clone(),
            l.stepped,
        ));
    }
    pub fn update(&self, s: &Session) {
        let _ = self.changes.send(Update::Master(s.master));
        for (i, t) in s.tracks.iter().enumerate() {
            let l = &t.lane;
            let _ = self.changes.send(Update::Strip(
                i,
                Controls {
                    volume: l.volume,
                    pan: l.pan,
                    mute: l.mute,
                    solo: l.solo,
                },
            ));
        }
    }
    pub fn position(&self) -> u64 {
        let at = self.start + self.stats.frames.load(Relaxed);
        if self.cycle {
            at % self.end
        } else {
            at.min(self.end)
        }
    }
    pub fn done(&self) -> bool {
        self.stats.finished.load(Relaxed) || self.stats.failed.load(Relaxed)
    }
    pub fn track_peak(&self, i: usize) -> f32 {
        self.peaks
            .get(i)
            .map_or(0., |p| f32::from_bits(p.swap(0, Relaxed)))
    }
    /// Bus levels and sidechain gain reduction.
    #[allow(dead_code)]
    pub fn routing(&self) -> &routing::Meters {
        &self.routing
    }
    pub fn meter(&self) -> (f32, u64) {
        (
            f32::from_bits(self.stats.peak.swap(0, Relaxed)),
            self.stats.underruns.load(Relaxed),
        )
    }
    pub fn stop(&mut self) -> Result<()> {
        self.stream.take();
        if let Some(w) = self.worker.take() {
            w.join().map_err(|_| anyhow!("Playback worker failed"))??;
        }
        ensure!(!self.stats.failed.load(Relaxed), "Audio output interrupted");
        Ok(())
    }
}
impl Drop for Playback {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

fn input<T: SizedSample>(
    d: &Device,
    c: &StreamConfig,
    mut tx: Vec<Producer<Frame>>,
    mut monitor: Option<Producer<Frame>>,
    stats: Arc<Stats>,
) -> Result<Stream>
where
    f32: FromSample<T>,
{
    let error = stats.clone();
    let ch = c.channels as usize;
    Ok(d.build_input_stream(
        c,
        move |data: &[T], _| {
            if stats.failed.load(Relaxed) {
                return;
            }
            let mut peak = 0f32;
            for frame in data.chunks_exact(ch) {
                let l = f32::from_sample(frame[0]);
                let r = f32::from_sample(frame[ch.min(2) - 1]);
                if !l.is_finite() || !r.is_finite() || tx.iter().any(|out| out.slots() == 0) {
                    stats.failed.store(true, Relaxed);
                    return;
                }
                if tx.len() == 1 {
                    let _ = tx[0].push([l, r]);
                } else {
                    for (out, &sample) in tx.iter_mut().zip(frame) {
                        let x = f32::from_sample(sample);
                        if !x.is_finite() {
                            stats.failed.store(true, Relaxed);
                            return;
                        }
                        peak = peak.max(x.abs());
                        let _ = out.push([x, x]);
                    }
                }
                if let Some(queue) = &mut monitor {
                    // Monitor dropouts must never interrupt the recorded take.
                    let _ = queue.push([l * 0.5, r * 0.5]);
                }
                peak = peak.max(l.abs()).max(r.abs());
            }
            stats.advance(data.len() / ch, peak);
        },
        move |_| error.failed.store(true, Relaxed),
        None,
    )?)
}

fn write_take(file: File, mut rx: Consumer<Frame>, stats: &Stats) -> Result<()> {
    let mut wav = WavWriter::new(BufWriter::new(&file), session::spec())?;
    loop {
        match rx.pop() {
            Ok([l, r]) => {
                wav.write_sample(l)?;
                wav.write_sample(r)?;
                if wav.duration() % RATE == 0 {
                    wav.flush()?;
                    file.sync_data()?;
                }
                if wav.duration() as u64 >= MAX_FRAMES {
                    stats.failed.store(true, Relaxed);
                    break;
                }
            }
            Err(_) if rx.is_abandoned() && rx.slots() == 0 => break,
            Err(_) => thread::sleep(Duration::from_millis(2)),
        }
    }
    wav.finalize()?;
    file.sync_all()?;
    Ok(())
}

struct Monitor {
    stream: Stream,
    stats: Arc<Stats>,
}
impl Monitor {
    fn open(config: &AudioConfig) -> Result<(Self, Producer<Frame>)> {
        let (d, c, fmt) = device(false, config)?;
        let (tx, rx) = RingBuffer::new(2048);
        let stats = Arc::new(Stats::default());
        let stream = match fmt {
            SampleFormat::F32 => output::<f32>(&d, &c, rx, stats.clone(), None),
            SampleFormat::I16 => output::<i16>(&d, &c, rx, stats.clone(), None),
            _ => output::<i32>(&d, &c, rx, stats.clone(), None),
        }
        .context("Monitor output unavailable. Disable monitoring or use a shared output")?;
        Ok((Self { stream, stats }, tx))
    }
}
pub struct Recording {
    monitor: Option<Monitor>,
    pub start: u64,
    pub path: PathBuf,
    pub paths: Vec<PathBuf>,
    stream: Option<Stream>,
    workers: Vec<JoinHandle<Result<()>>>,
    stats: Arc<Stats>,
}
impl Recording {
    pub fn start(dir: &Path, start: u64, listen: bool) -> Result<Self> {
        Self::configured(dir, start, listen, &AudioConfig::default())
    }
    pub fn configured(dir: &Path, start: u64, listen: bool, config: &AudioConfig) -> Result<Self> {
        let (d, c, fmt) = device(true, config)?;
        let (monitor, feed) = if listen {
            let (m, tx) = Monitor::open(config)?;
            (Some(m), Some(tx))
        } else {
            (None, None)
        };
        let stats = Arc::new(Stats::default());
        let (tx, receivers): (Vec<_>, Vec<_>) = (0..config.channels.max(1))
            .map(|_| RingBuffer::new(RATE as usize * 2))
            .unzip();
        let stream = match fmt {
            SampleFormat::F32 => input::<f32>(&d, &c, tx, feed, stats.clone()),
            SampleFormat::I16 => input::<i16>(&d, &c, tx, feed, stats.clone()),
            _ => input::<i32>(&d, &c, tx, feed, stats.clone()),
        }?;
        std::fs::create_dir_all(dir)?;
        let files = (0..receivers.len())
            .map(|i| {
                tempfile::Builder::new()
                    .prefix(&format!("Take-{}-", i + 1))
                    .suffix(".wav")
                    .tempfile_in(dir)
            })
            .collect::<std::io::Result<Vec<_>>>()?;
        let mut workers = Vec::new();
        let mut paths = Vec::new();
        for (temp, rx) in files.into_iter().zip(receivers) {
            let (file, path) = temp.keep()?;
            paths.push(path);
            let state = stats.clone();
            workers.push(thread::spawn(move || write_take(file, rx, &state)));
        }
        let take = Self {
            monitor,
            start,
            path: paths[0].clone(),
            paths,
            stream: Some(stream),
            workers,
            stats,
        };
        if let Some(m) = &take.monitor {
            m.stream.play()?;
        }
        take.stream.as_ref().unwrap().play()?;
        Ok(take)
    }
    pub fn position(&self) -> u64 {
        self.start + self.stats.frames.load(Relaxed)
    }
    pub fn peak(&self) -> f32 {
        f32::from_bits(self.stats.peak.swap(0, Relaxed))
    }
    pub fn monitor_failed(&self) -> bool {
        self.monitor
            .as_ref()
            .is_some_and(|m| m.stats.failed.load(Relaxed))
    }
    pub fn failed(&self) -> bool {
        self.stats.failed.load(Relaxed) || self.workers.iter().any(|w| w.is_finished())
    }
    pub fn stop(&mut self) -> Result<()> {
        self.stream.take();
        let mut result = Ok(());
        for w in self.workers.drain(..) {
            let finished = w
                .join()
                .unwrap_or_else(|_| Err(anyhow!("Take writer failed")));
            result = result.and(finished);
        }
        result?;
        ensure!(
            !self.stats.failed.load(Relaxed),
            "Input interrupted or overrun. Check the partial take."
        );
        Ok(())
    }
}
impl Drop for Recording {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}
