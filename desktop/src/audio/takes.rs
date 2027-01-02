// SPDX-License-Identifier: GPL-3.0-or-later
//! Recording from a device, from tracks and buses, and from the master.
//!
//! Whoever has the sound, the input callback or the render thread, only puts
//! frames into a queue. A thread of its own takes them out and writes two files
//! for every track: the original, just as the device gave it, and a scratch
//! file at the rate of files, which joins the project without another copy. If
//! the engine runs at another rate, a second one has the frames for that. Frames that find no room in the queue are counted, and silence takes
//! their place, so that everything after them is still where it was played.
//!
//! The first frame of a recording has a number: that of the device, or of the
//! performance. Where it belongs on the timeline is worked out from there, once
//! both clocks have been watched for a while.
use super::*;
pub use session::takes::Input;
use std::time::Instant;

mod file;
pub mod journal;
pub mod mix;
pub use file::Depth;
use file::Original;

/// Seconds of sound that the queue to the writer holds.
const ROOM: usize = 4;
/// Longest run of missing frames that is told apart from others.
const GAPS: usize = 1024;

/// What the queue and the writer know about a recording.
struct Health {
    /// Number of the first frame. `u64::MAX` until it has come.
    began: AtomicU64,
    /// The one of the engine, for a recording of the mix.
    own: AtomicU64,
    /// Frames given to the queue, whether or not there was room.
    offered: AtomicU64,
    /// Frames that found none, and how often that happened.
    lost: AtomicU64,
    gaps: AtomicU64,
    /// Timeline frames that can be read from the scratch files.
    written: AtomicU64,
    /// The longest take was reached. What came later is not kept.
    full: AtomicBool,
    done: AtomicBool,
    failed: AtomicBool,
    /// Where silence stands in for missing frames, once the writer was there.
    /// Only the writer and the window use it.
    holes: std::sync::Mutex<Vec<(u64, u64)>>,
    /// Stands in for a disk that does not answer.
    #[cfg(test)]
    stuck: AtomicBool,
}
impl Default for Health {
    fn default() -> Self {
        Self {
            began: AtomicU64::new(u64::MAX),
            own: AtomicU64::new(u64::MAX),
            offered: Default::default(),
            lost: Default::default(),
            gaps: Default::default(),
            written: Default::default(),
            full: Default::default(),
            done: Default::default(),
            failed: Default::default(),
            holes: Default::default(),
            #[cfg(test)]
            stuck: Default::default(),
        }
    }
}
impl Health {
    fn hole(&self, from: u64, len: u64) {
        if let Ok(mut all) = self.holes.lock() {
            if all.len() < GAPS {
                all.push((from, len));
            }
        }
    }
}

/// The end of the queue where sound is put in. Nothing here waits or allocates.
pub(super) struct Pipe {
    tx: Producer<f32>,
    /// First frame and length of each run of missing ones.
    holes: Producer<(u64, u64)>,
    /// Device channels that are wanted, in the order of the queue.
    picks: Vec<usize>,
    offered: u64,
    missing: u64,
    /// See `Health`.
    own: u64,
    health: Arc<Health>,
}
impl Pipe {
    fn new(picks: Vec<usize>, frames: usize) -> (Self, Drain) {
        let (tx, rx) = RingBuffer::new(frames * picks.len().max(1));
        let (holes, found) = RingBuffer::new(GAPS);
        let health = Arc::new(Health::default());
        let width = picks.len();
        let pipe = Self {
            tx,
            holes,
            picks,
            offered: 0,
            missing: 0,
            own: u64::MAX,
            health: health.clone(),
        };
        let drain = Drain {
            rx,
            holes: found,
            width,
            health,
            at: 0,
        };
        (pipe, drain)
    }
    /// Offer a block, the first frame of which has the number `at`. `sample`
    /// gives one channel of one of its frames.
    pub fn put(&mut self, at: u64, frames: usize, sample: impl Fn(usize, usize) -> f32) {
        if frames == 0 || self.tx.is_abandoned() {
            return;
        }
        let h = &self.health;
        if self.offered == 0 {
            h.own.store(self.own, Relaxed);
            h.began.store(at, Release);
        }
        let need = frames * self.picks.len();
        let room = self.tx.slots() >= need && (self.missing == 0 || self.holes.slots() > 0);
        if room {
            if self.missing > 0 {
                let from = self.offered - self.missing;
                let _ = self.holes.push((from, self.missing));
                self.missing = 0;
            }
            let picks = &self.picks;
            if let Ok(chunk) = self.tx.write_chunk_uninit(need) {
                let all = (0..frames).flat_map(|i| picks.iter().map(move |&c| (i, c)));
                chunk.fill_from_iter(all.map(|(i, c)| {
                    let x = sample(i, c);
                    if x.is_finite() {
                        x
                    } else {
                        0.
                    }
                }));
            }
        } else {
            self.lack(frames);
        }
        self.offered += frames as u64;
        self.health.offered.store(self.offered, Release);
    }
    fn lack(&mut self, frames: usize) {
        let h = &self.health;
        if self.missing == 0 {
            h.gaps.fetch_add(1, Relaxed);
        }
        self.missing += frames as u64;
        h.lost.fetch_add(frames as u64, Relaxed);
    }
    /// The device did not tell what came for so long. Silence stands for it.
    fn miss(&mut self, frames: usize) {
        // What has not begun yet has missed nothing.
        if self.offered > 0 && !self.tx.is_abandoned() {
            self.lack(frames);
            self.offered += frames as u64;
            self.health.offered.store(self.offered, Release);
        }
    }
}
use std::sync::atomic::Ordering::{Acquire, Release};

/// The end of the queue where frames are taken out, in blocks.
pub(super) struct Drain {
    rx: Consumer<f32>,
    holes: Consumer<(u64, u64)>,
    width: usize,
    health: Arc<Health>,
    /// Frames taken out so far, missing ones included.
    at: u64,
}
impl Drain {
    /// The number of the first frame, once there is one.
    pub fn began(&self) -> Option<u64> {
        Some(self.health.began.load(Relaxed)).filter(|b| *b < u64::MAX)
    }
    /// Up to `most` frames that follow each other, or silence for missing ones.
    /// False if there are none yet.
    pub fn take(&mut self, most: usize, out: &mut Vec<f32>) -> bool {
        out.clear();
        // Looked at first: a hole is told before the frames after it.
        let have = self.rx.slots() / self.width;
        let hole = self.holes.peek().ok().copied();
        if let Some((from, len)) = hole.filter(|h| h.0 <= self.at) {
            let left = from + len - self.at;
            let n = left.min(most as u64);
            out.resize(n as usize * self.width, 0.);
            if n == left {
                let _ = self.holes.pop();
                self.health.hole(from, len);
            }
            self.at += n;
            return true;
        }
        let until = hole.map_or(u64::MAX, |h| h.0 - self.at);
        let n = have.min(most).min(until.min(usize::MAX as u64) as usize);
        if n == 0 {
            return false;
        }
        if let Ok(chunk) = self.rx.read_chunk(n * self.width) {
            let (a, b) = chunk.as_slices();
            out.extend_from_slice(a);
            out.extend_from_slice(b);
            chunk.commit_all();
        }
        self.at += n as u64;
        true
    }
    /// Nothing more will come, and what came was taken.
    fn dry(&self) -> bool {
        self.rx.is_empty() && self.holes.is_empty()
    }
}

/// One track of a recording and where in the queue its channels are.
#[derive(Clone, Debug)]
pub struct Lane {
    /// For the name of the file.
    pub name: String,
    /// One channel, or left and right.
    pub picks: Vec<usize>,
}
/// Files of one track.
pub struct Files {
    pub original: PathBuf,
    /// The same for the project, in stereo.
    pub tape: session::takes::Tape,
}
/// How recordings are kept.
#[derive(Clone, Debug)]
pub struct Keep {
    pub dir: PathBuf,
    pub depth: Depth,
    /// Where scratch files go that end with the program, if not there.
    pub scratch: Option<PathBuf>,
}
/// A recording under way, or a finished one.
pub struct Reel {
    pub rate: u32,
    pub files: Vec<Files>,
    health: Arc<Health>,
    worker: Option<JoinHandle<Result<()>>>,
}
impl Reel {
    /// Open the files and start to write what comes out of a queue. `picks` are
    /// the channels in it, by their place at the source. `own` is the rate of the
    /// engine that will play them.
    fn start(keep: &Keep, rate: u32, lanes: &[Lane], own: Rate) -> Result<(Pipe, Self)> {
        let mut picks: Vec<usize> = lanes.iter().flat_map(|l| l.picks.clone()).collect();
        picks.sort_unstable();
        picks.dedup();
        ensure!(!picks.is_empty(), "Choose an input to record");
        std::fs::create_dir_all(&keep.dir)?;
        let mut files = vec![];
        let mut writers = vec![];
        for lane in lanes {
            let columns: Vec<usize> = lane
                .picks
                .iter()
                .filter_map(|c| picks.iter().position(|p| p == c))
                .collect();
            let (original, path) = Original::create(keep, &lane.name, columns.len(), rate)?;
            let dir = keep.scratch.as_ref().unwrap_or(&keep.dir);
            let tape = session::takes::Tape::at_rate(dir, own)?;
            let fine = tape.original()?.map(|f| Sink::new(f, rate, own));
            writers.push(Writer {
                original,
                tape: tape.clone(),
                plain: Sink::new(tape.file()?, rate, Rate::FILE),
                fine,
                columns,
            });
            files.push(Files {
                original: path,
                tape,
            });
        }
        let (pipe, mut drain) = Pipe::new(picks, rate as usize * ROOM);
        let health = drain.health.clone();
        let state = health.clone();
        let thread = thread::Builder::new().name("take-writer".into());
        let worker = thread.spawn(move || {
            let done = write(&mut drain, &mut writers);
            if done.is_err() {
                state.failed.store(true, Relaxed);
            }
            done
        })?;
        Ok((
            pipe,
            Self {
                rate,
                files,
                health,
                worker: Some(worker),
            },
        ))
    }
    /// The number of the first frame, once there is one.
    pub fn began(&self) -> Option<u64> {
        Some(self.health.began.load(Relaxed)).filter(|b| *b < u64::MAX)
    }
    /// Timeline frames that are written.
    pub fn written(&self) -> u64 {
        self.health.written.load(Relaxed)
    }
    /// Timeline frames that have come so far.
    pub fn received(&self) -> u64 {
        elapsed(self.health.offered.load(Relaxed), self.rate, Rate::FILE.hz())
    }
    /// Frames that were lost because the disk was too slow or the device had
    /// stopped for a moment, and how often.
    pub fn lost(&self) -> (u64, u64) {
        let h = &self.health;
        (h.lost.load(Relaxed), h.gaps.load(Relaxed))
    }
    /// Where frames were lost, as first frame and length at the device's rate.
    pub fn holes(&self) -> Vec<(u64, u64)> {
        let all = self.health.holes.lock();
        all.map(|h| h.clone()).unwrap_or_default()
    }
    pub fn full(&self) -> bool {
        self.health.full.load(Relaxed)
    }
    pub fn failed(&self) -> bool {
        self.health.failed.load(Relaxed)
    }
    /// Write what has come and close the files.
    pub fn stop(&mut self) -> Result<()> {
        self.health.done.store(true, Release);
        match self.worker.take() {
            Some(w) => w
                .join()
                .unwrap_or_else(|_| Err(anyhow!("Take writer failed"))),
            None => Ok(()),
        }
    }
}
impl Drop for Reel {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

/// A scratch file at one rate.
struct Sink {
    out: BufWriter<File>,
    convert: Option<Resampler>,
    /// Frames written, and how many there may be.
    frames: u64,
    most: u64,
}
impl Sink {
    fn new(file: File, from: u32, to: Rate) -> Self {
        Self {
            out: BufWriter::with_capacity(1 << 16, file),
            convert: Resampler::new(from, to.hz()),
            frames: 0,
            most: to.long(session::MAX_MEDIA),
        }
    }
    fn block(&mut self, frames: impl Iterator<Item = Frame>, health: &Health) -> Result<()> {
        for frame in frames {
            match &mut self.convert {
                None => self.put(frame, health)?,
                Some(convert) => {
                    convert.push(frame);
                    while let Some(frame) = self.convert.as_mut().and_then(Resampler::pull) {
                        self.put(frame, health)?;
                    }
                }
            }
        }
        // The launcher may already play the beginning of this take.
        Ok(self.out.flush()?)
    }
    fn finish(&mut self, health: &Health) -> Result<()> {
        while let Some(frame) = self.convert.as_mut().and_then(Resampler::flush) {
            self.put(frame, health)?;
        }
        Ok(self.out.flush()?)
    }
    fn put(&mut self, frame: Frame, health: &Health) -> Result<()> {
        if self.frames >= self.most {
            health.full.store(true, Relaxed);
            return Ok(());
        }
        for x in frame {
            self.out.write_all(&x.to_le_bytes())?;
        }
        self.frames += 1;
        Ok(())
    }
}
struct Writer {
    original: Original,
    tape: session::takes::Tape,
    plain: Sink,
    fine: Option<Sink>,
    columns: Vec<usize>,
}
impl Writer {
    fn block(&mut self, data: &[f32], width: usize, health: &Health) -> Result<()> {
        if self.plain.frames == 0 {
            let own = health.own.load(Relaxed);
            if own < u64::MAX {
                self.tape.begins(health.began.load(Relaxed), own);
            }
        }
        self.original.put(data, width, &self.columns)?;
        let (l, r) = (self.columns[0], *self.columns.last().unwrap_or(&0));
        let frames = || data.chunks_exact(width).map(|f| [f[l], f[r]]);
        for sink in self.sinks() {
            sink.block(frames(), health)?;
        }
        Ok(())
    }
    fn sinks(&mut self) -> impl Iterator<Item = &mut Sink> {
        std::iter::once(&mut self.plain).chain(&mut self.fine)
    }
    /// Frames for the project that whoever plays them finds in the files.
    fn frames(&self) -> u64 {
        let whole = |s: &Sink| self.tape.rate().back(s.frames).saturating_sub(1);
        self.fine.as_ref().map_or(u64::MAX, whole).min(self.plain.frames)
    }
}
use std::io::Write;

/// Brings files to the disk on a thread of its own. A busy disk can take many
/// seconds for that, and neither the queue nor the window waits so long.
struct Disk {
    files: mpsc::Sender<File>,
    busy: Arc<AtomicBool>,
    failed: Arc<AtomicBool>,
}
impl Disk {
    fn new() -> Result<Self> {
        let (files, all) = mpsc::channel::<File>();
        let (busy, failed): (Arc<AtomicBool>, Arc<AtomicBool>) = Default::default();
        let (on, bad) = (busy.clone(), failed.clone());
        let thread = thread::Builder::new().name("take-disk".into());
        // It ends by itself, once it has brought the last file there.
        thread.spawn(move || {
            for file in all {
                if file.sync_all().is_err() {
                    bad.store(true, Relaxed);
                }
                on.store(false, Relaxed);
            }
        })?;
        Ok(Self {
            files,
            busy,
            failed,
        })
    }
    /// One file, unless it still has to do with the one before.
    fn bring(&self, file: File) -> Result<()> {
        ensure!(
            !self.failed.load(Relaxed),
            "The disk does not keep the take"
        );
        if !self.busy.swap(true, Relaxed) {
            let _ = self.files.send(file);
        }
        Ok(())
    }
}
fn write(drain: &mut Drain, all: &mut [Writer]) -> Result<()> {
    const MOST: usize = 4096;
    let disk = Disk::new()?;
    let health = drain.health.clone();
    let mut block = Vec::with_capacity(MOST * drain.width);
    let (mut since, mut turn) = (Instant::now(), 0);
    let mut held = false;
    loop {
        // Read before looking, so that the last frames are not missed.
        let over = health.done.load(Acquire) || drain.rx.is_abandoned();
        #[cfg(test)]
        while health.stuck.load(Relaxed) {
            thread::sleep(Duration::from_millis(1));
        }
        if drain.take(MOST, &mut block) {
            for w in all.iter_mut() {
                w.block(&block, drain.width, &health)?;
            }
            let least = all.iter().map(Writer::frames).min().unwrap_or(0);
            health.written.store(least, Release);
            if since.elapsed() >= Duration::from_secs(1) {
                since = Instant::now();
                all.iter_mut().try_for_each(|w| w.original.refresh())?;
                // One of them at a time goes all the way to the disk.
                turn = (turn + 1) % all.len();
                disk.bring(all[turn].original.file()?)?;
            }
            held = true;
        } else if over && drain.dry() {
            break;
        } else {
            if std::mem::take(&mut held) {
                // Whatever has come is in the file if the program dies now.
                all.iter_mut().try_for_each(|w| w.original.flush())?;
            }
            thread::sleep(Duration::from_millis(2));
        }
    }
    // Missing frames at the very end were never told.
    let offered = health.offered.load(Acquire);
    if drain.at < offered {
        health.hole(drain.at, offered - drain.at);
    }
    while drain.at < offered {
        let n = (offered - drain.at).min(MOST as u64) as usize;
        block.clear();
        block.resize(n * drain.width, 0.);
        for w in all.iter_mut() {
            w.block(&block, drain.width, &health)?;
        }
        drain.at += n as u64;
    }
    for w in all.iter_mut() {
        w.sinks().try_for_each(|s| s.finish(&health))?;
        w.original.finish()?;
        let _ = disk.files.send(w.original.file()?);
    }
    let least = all.iter().map(|w| w.plain.frames).min().unwrap_or(0);
    health.written.store(least, Release);
    Ok(())
}

// --------------------------------------------------------------------- input

/// Which queue of the input callback: the tape, or the monitor.
const TAPE: usize = 0;
const THRU: usize = 1;
type Swap = (usize, Option<Box<Pipe>>);

/// The input callback's state.
pub(super) struct Ear {
    pub stats: Arc<Stats>,
    channels: usize,
    pipes: [Option<Box<Pipe>>; 2],
    news: Consumer<Swap>,
    /// Queues that are no longer fed, to be freed elsewhere.
    spent: Producer<Box<Pipe>>,
    peaks: Arc<[AtomicU32]>,
}
impl Ear {
    /// One callback. `late` is how long ago the first frame was heard, in
    /// frames, as far as the device can tell.
    pub fn hear<T: SizedSample>(&mut self, data: &[T], late: Option<u64>)
    where
        f32: FromSample<T>,
    {
        while self.spent.slots() > 0 {
            let Ok((which, pipe)) = self.news.pop() else {
                break;
            };
            if let Some(old) = std::mem::replace(&mut self.pipes[which], pipe) {
                let _ = self.spent.push(old);
            }
        }
        let ch = self.channels;
        let n = data.len() / ch;
        let at = self.stats.frames.load(Relaxed);
        let sample = |i: usize, c: usize| f32::from_sample(data[i * ch + c]);
        for pipe in self.pipes.iter_mut().flatten() {
            pipe.put(at, n, sample);
        }
        let mut all = 0f32;
        for (c, peak) in self.peaks.iter().enumerate().take(ch) {
            let top = (0..n).fold(0f32, |m, i| m.max(sample(i, c).abs()));
            peak.fetch_max(top.to_bits(), Relaxed);
            all = all.max(top);
        }
        if let Some(late) = late {
            // What the block itself holds is not a delay.
            let late = late.saturating_sub(n as u64).min(u32::MAX as u64);
            self.stats.late.store(late as u32, Relaxed);
        }
        self.stats.advance(n, all);
        self.stats.pulse.beat(self.stats.frames.load(Relaxed));
    }
}
impl Ear {
    /// Nothing came for so many frames, because the stream had stopped. A tape
    /// tells of it as it tells of what a slow disk has cost. Whoever listens was
    /// silent for as long, and would only be that much later from now on.
    pub fn miss(&mut self, frames: usize) {
        if let Some(tape) = &mut self.pipes[TAPE] {
            tape.miss(frames);
        }
        self.stats.advance(frames, 0.);
        self.stats.pulse.beat(self.stats.frames.load(Relaxed));
    }
}
/// An open input device. What it hears can be recorded and monitored, both or
/// neither, and changing that never interrupts it.
pub struct Line {
    /// Its place on a shared device.
    plug: Option<(io::rig::Plug, io::Rig)>,
    stats: Arc<Stats>,
    pub rate: u32,
    pub channels: usize,
    news: Producer<Swap>,
    spent: Consumer<Box<Pipe>>,
    peaks: Arc<[AtomicU32]>,
}
impl Line {
    /// Listen to all channels of a shared device, which has at least so many.
    pub fn through(rig: &io::Rig, channels: usize) -> Result<Self> {
        let shape = rig.input()?;
        ensure!(
            shape.channels >= channels.max(1),
            "Input {channels} is not there. This device has {}",
            shape.channels
        );
        let (mut line, ear) = Self::new(shape.rate, shape.channels);
        line.plug = Some((rig.hear(ear)?, rig.clone()));
        Ok(line)
    }
    /// The device frame at which the first one was heard here.
    pub(super) fn zero(&self) -> Option<i64> {
        self.stats.zero()
    }
    /// Take some channels out for those who listen to them while they play.
    pub(super) fn listen(&mut self, picks: Vec<usize>) -> Result<Drain> {
        let (pipe, drain) = Pipe::new(picks, self.rate as usize / 4);
        self.swap(THRU, Some(pipe))?;
        Ok(drain)
    }
    /// Take some channels out for something else than a recording.
    pub(super) fn overhear(&mut self, picks: Vec<usize>, frames: usize) -> Result<Drain> {
        let (pipe, drain) = Pipe::new(picks, frames);
        self.swap(TAPE, Some(pipe))?;
        Ok(drain)
    }
    pub(super) fn new(rate: u32, channels: usize) -> (Self, Ear) {
        let (news, inbox) = RingBuffer::new(8);
        let (outbox, spent) = RingBuffer::new(8);
        let stats: Arc<Stats> = Default::default();
        let peaks: Arc<[AtomicU32]> = (0..channels).map(|_| AtomicU32::new(0)).collect();
        let ear = Ear {
            stats: stats.clone(),
            channels,
            pipes: [None, None],
            news: inbox,
            spent: outbox,
            peaks: peaks.clone(),
        };
        let line = Self {
            plug: None,
            stats,
            rate,
            channels,
            news,
            spent,
            peaks,
        };
        (line, ear)
    }
    fn swap(&mut self, which: usize, pipe: Option<Pipe>) -> Result<()> {
        while self.spent.pop().is_ok() {}
        self.news
            .push((which, pipe.map(Box::new)))
            .map_err(|_| anyhow!("The audio input does not answer"))
    }
    /// Start to write lanes of this input to files, for an engine at some rate.
    pub fn record(&mut self, keep: &Keep, lanes: &[Lane], own: Rate) -> Result<Reel> {
        let most = lanes.iter().flat_map(|l| &l.picks).max();
        let most = most.map_or(0, |m| m + 1);
        ensure!(
            most <= self.channels,
            "Input {most} is not there. This device has {}",
            self.channels
        );
        let (pipe, reel) = Reel::start(keep, self.rate, lanes, own)?;
        self.swap(TAPE, Some(pipe))?;
        Ok(reel)
    }
    /// Stop feeding the recording. What has come is still written.
    pub fn finish(&mut self) {
        let _ = self.swap(TAPE, None);
    }
    /// Loudest sample of a channel since the last look.
    pub fn peak(&self, channel: usize) -> f32 {
        self.peaks
            .get(channel)
            .map_or(0., |p| f32::from_bits(p.swap(0, Relaxed)))
    }
    pub fn failed(&self) -> bool {
        self.stats.failed.load(Relaxed)
    }
    /// Timeline frames between a sound at the input and its arrival here,
    /// beyond the block it arrives in.
    pub fn latency(&self) -> f64 {
        self.scaled(self.stats.late.load(Relaxed) as f64)
    }
    /// Frames of the device as frames of the timeline.
    fn scaled(&self, frames: f64) -> f64 {
        frames * Rate::FILE.f64() / self.rate as f64
    }
    /// Device frames that had come at some moment near now.
    pub fn received_at(&self, at: Instant) -> Option<f64> {
        let (frames, then) = self.stats.pulse.read()?;
        let ahead = at.saturating_duration_since(then).as_secs_f64().min(0.25);
        let behind = then.saturating_duration_since(at).as_secs_f64();
        Some(frames as f64 + (ahead - behind) * self.rate as f64)
    }
}
impl Line {
    /// Performance frame minus input frame, both at the rate of the timeline,
    /// if a playback is on the same device.
    fn beside(&self, clock: &performance::Clock) -> Option<f64> {
        let (_, rig) = self.plug.as_ref()?;
        let gap = rig.health().gap()?;
        let heard = self.stats.zero()? + gap;
        clock.beside(heard, self.rate)
    }
}
/// Finds out which performance frame a frame of the input belongs to, from two
/// clocks that know nothing of each other. The median of what they say drops
/// the moments when a callback came late.
///
/// On one device there is nothing to find out: it numbers what it plays and
/// what it hears, and takes of several inputs begin where they should to the
/// frame.
#[derive(Clone, Debug, Default)]
pub struct Watch {
    seen: Vec<f64>,
    exact: Option<f64>,
    /// What both ways took, as the device told with one block and another.
    late: Vec<f64>,
}
fn middle(all: &[f64]) -> Option<f64> {
    let mut all = all.to_vec();
    all.sort_by(f64::total_cmp);
    all.get(all.len() / 2).copied()
}
impl Watch {
    /// How late both ways are now. A card that was asked late for a block tells
    /// a shorter way for it, so one answer alone is off by up to a block.
    pub fn lag(&mut self, line: &Line, output: f64) {
        if self.late.len() < 4096 {
            self.late.push(line.latency() + output);
        }
    }
    /// Look at both clocks now, if both are running.
    pub fn look(&mut self, clock: &performance::Clock, line: &Line, now: Instant) {
        if self.exact.is_none() {
            self.exact = line.beside(clock);
        }
        let fresh = |t: Instant| now.saturating_duration_since(t) < Duration::from_millis(250);
        let (Some((_, a)), Some((_, b))) = (clock.read(), line.stats.pulse.read()) else {
            return;
        };
        if !fresh(a) || !fresh(b) || self.seen.len() >= 4096 {
            return;
        }
        if let (Some(played), Some(heard)) = (clock.count_at(now), line.received_at(now)) {
            self.seen.push(played - line.scaled(heard));
        }
    }
    /// The performance frame that was heard when frame `began` of the input was
    /// played. Both devices tell their delay, and `offset` is what they do not
    /// know of.
    pub fn place(&self, line: &Line, output: f64, offset: i64, began: u64) -> Option<i64> {
        let gap = self.exact.or_else(|| middle(&self.seen))?;
        let late = middle(&self.late).unwrap_or_else(|| line.latency() + output);
        let at = line.scaled(began as f64) + gap;
        Some((at - late).round() as i64 - offset)
    }
}

// ------------------------------------------------------------------ the mix

/// A place in the mix that is recorded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Point {
    Track(usize),
    Bus(usize),
    Master,
}
pub struct Tap {
    point: Point,
    pipe: Pipe,
}
impl Tap {
    /// Record a track, a bus or the master, as they are heard. They are read
    /// once a block of the mix is finished, so no track waits for another.
    pub fn new(s: &Session, input: Input, keep: &Keep, name: &str) -> Result<(Self, Reel)> {
        let track = |id| s.tracks.iter().position(|t| t.lane.routing.id == id);
        let point = match input {
            Input::Track(id) => track(id).map(Point::Track),
            Input::Bus(id) => s.routing.index(id).map(Point::Bus),
            Input::Master => Some(Point::Master),
            _ => None,
        };
        let point = point.context("The track or bus that this track records is gone")?;
        let lane = Lane {
            name: name.into(),
            picks: vec![0, 1],
        };
        let (pipe, reel) = Reel::start(keep, s.chosen.hz(), &[lane], s.chosen)?;
        Ok((Self { point, pipe }, reel))
    }
    /// The node that it records, in a project with so many tracks.
    pub(super) fn node(&self, tracks: usize) -> Option<usize> {
        match self.point {
            Point::Track(i) => Some(i),
            Point::Bus(k) => Some(tracks + k),
            Point::Master => None,
        }
    }
    /// Take over a finished block, which begins with performance frame `own` of
    /// the engine, and that is `at` for the project.
    pub(super) fn hear(&mut self, graph: &Graph, (at, own): (u64, u64), mix: &[Frame]) {
        let n = mix.len();
        self.pipe.own = own;
        let (mixer, router) = (&graph.mixer, graph.router.as_ref());
        match (self.point, router) {
            (Point::Master, _) => self.pipe.put(at, n, |i, c| mix[i][c]),
            (Point::Track(k), Some(r)) => {
                let x = r.stem(k);
                self.pipe.put(at, n, |i, c| x[i * 2 + c]);
            }
            (Point::Bus(k), Some(r)) if r.tracks() + k < r.len() => {
                let x = r.stem(r.tracks() + k);
                self.pipe.put(at, n, |i, c| x[i * 2 + c]);
            }
            (Point::Track(k), None) => {
                let x = mixer.stem(k).unwrap_or(&[]);
                let post = graph.routed.then(|| &graph.sources[k].post);
                let level = |i: usize| post.map_or(1., |p| p[i]);
                let get = |j: usize| x.get(j).copied().unwrap_or(0.);
                self.pipe.put(at, n, |i, c| get(i * 2 + c) * level(i));
            }
            _ => self.pipe.put(at, n, |_, _| 0.),
        }
    }
}

/// What the transport does beyond playing, for a recording.
#[derive(Default)]
pub struct Roll {
    /// Timeline frames of clicks before the first frame is played.
    pub intro: u64,
    pub taps: Vec<Tap>,
    /// The mix, for a file of its own that no recording of takes touches.
    pub mix: Option<Tap>,
    /// Keep the notes that plug-ins send, from the first one on.
    pub notes: bool,
    /// Where the cue is heard.
    pub phones: phones::Setup,
    /// Whether the metronome is on from the first frame, and where it is heard.
    pub click: bool,
    pub beat: phones::Beat,
    pub style: click::Style,
    /// Keep what hardware devices give back, for exports.
    pub print: Option<Arc<io::bay::Print>>,
    /// When the first frame has to be heard. Without it that is as soon as the
    /// device is ready.
    pub begin: Option<super::Begin>,
    /// The first and the last track that clips open on, if those are neither
    /// one nor all.
    pub among: Option<((usize, usize), Option<u16>)>,
    /// Tracks that are played live, which are made in the callback of the
    /// device with everything behind them.
    pub live: Vec<usize>,
    /// The song stands still, see `Session::still`, and only what is played
    /// live is heard.
    pub stand: bool,
    /// Effects with a latency are left out behind those tracks.
    pub lean: bool,
    /// The playback before it, whose plug-ins go on in this one.
    pub tenant: Option<u64>,
    /// Beats by which launched clips are moved where one playback follows
    /// another that was not quite on the beat.
    pub slip: f64,
    /// Clips and scenes that go on from another playback.
    pub carried: Option<super::carry::Carried>,
    /// What opens is launched the second way.
    pub second: bool,
    /// Where clips stopped that were heard before.
    pub places: super::performance::Places,
}

#[cfg(test)]
mod tests;
