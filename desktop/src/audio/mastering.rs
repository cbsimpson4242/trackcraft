// SPDX-License-Identifier: GPL-3.0-or-later
//! Render a song, or part of it, to a finished file and measure that file.
//!
//! The engine runs once per export, including plug-ins, so random sources are
//! never rendered twice. Normalization keeps that one render on disk.
use super::*;
use crate::audio::exact::Exact;
use std::{
    io::{Read, Seek, Write},
    ops::Range,
    sync::atomic::AtomicU8,
};
use tempfile::NamedTempFile;
use trackcraft_native::dsp::Meter;

// Classic only exports the default mix.
mod aiff;
mod delivery;
pub(crate) mod flac;
pub mod names;
mod packed;
pub mod parts;
pub mod ranges;
pub mod tags;
#[cfg(test)]
#[path = "mastering/depth_tests.rs"]
mod depth_tests;
pub use super::stems::names as stem_names;
#[cfg(test)]
pub use super::stems::render as render_stems;
pub use super::stems::{render_as as render_stems_as, Summary as Stems};
pub(super) use delivery::Printer;
#[cfg(test)]
pub use delivery::RATES;
use delivery::{level, Level};
pub use delivery::{Codecs, Dither, Format, Quality, Spec};

#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub spec: Spec,
    pub target: Option<i32>,
    pub ceiling: i32,
    pub tail: u32,
    pub range: Option<(u64, u64)>,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            spec: Spec::default(),
            target: None,
            ceiling: -1,
            tail: 0,
            range: None,
        }
    }
}
/// Measurements of the delivered samples, after every other step.
#[derive(Debug, Clone, Copy)]
pub struct Report {
    pub integrated: f64,
    pub peak: f64,
    pub range: f64,
    pub gain: f64,
    pub clipped: u64,
    /// At the delivered rate.
    pub frames: u64,
    pub rate: u32,
}
impl Report {
    fn new(l: Level, rate: u32, gain: f64) -> Self {
        Self {
            integrated: l.integrated,
            peak: l.peak,
            range: l.range,
            gain,
            clipped: l.clipped,
            frames: l.frames,
            rate,
        }
    }
}

/// Shared with the window: how far a render is, and a way to stop it.
#[derive(Default)]
pub struct Progress {
    stop: AtomicBool,
    stage: AtomicU8,
    percent: AtomicU8,
}
#[derive(Clone, Copy)]
pub(super) enum Stage {
    Render,
    Write,
    Check,
}
impl Progress {
    pub fn cancel(&self) {
        self.stop.store(true, Relaxed);
    }
    pub fn cancelled(&self) -> bool {
        self.stop.load(Relaxed)
    }
    /// Record progress, and end the work here if it was cancelled.
    pub(super) fn step(&self, stage: Stage, done: u64, total: u64) -> Result<()> {
        ensure!(!self.cancelled(), "Export cancelled");
        self.stage.store(stage as u8, Relaxed);
        let percent = done.min(total) * 100 / total.max(1);
        self.percent.store(percent as u8, Relaxed);
        Ok(())
    }
}
impl std::fmt::Display for Progress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let stage = match self.stage.load(Relaxed) {
            0 => "Rendering",
            1 => "Writing",
            _ => "Checking",
        };
        write!(f, "{} {}%", crate::lang::say(stage), self.percent.load(Relaxed))
    }
}
crate::shows!(Progress);
impl crate::lang::Show for Arc<Progress> {
    fn show(&self) -> std::borrow::Cow<'_, str> {
        (**self).show()
    }
}

/// What turns the engine's frames into those of a file, where they differ.
pub(super) fn converter(own: Rate, rate: u32) -> Result<Option<Arc<rate::Kernel>>> {
    (rate != own.hz())
        .then(|| rate::Kernel::new(own.hz(), rate))
        .transpose()
}
/// The requested frames of the engine and the converter they pass through, if
/// any.
pub(super) struct Plan {
    own: Rate,
    from: u64,
    to: u64,
    kernel: Option<Arc<rate::Kernel>>,
}
impl Plan {
    pub fn new(s: &Session, opts: &Options) -> Result<Self> {
        opts.spec.check()?;
        let rate = opts.spec.rate;
        let kernel = converter(s.chosen, rate)?;
        Self::with(s, opts, kernel)
    }
    /// The same with a converter that others use as well.
    fn with(s: &Session, opts: &Options, kernel: Option<Arc<rate::Kernel>>) -> Result<Self> {
        let (from, to) = opts.range.unwrap_or((0, s.end()));
        ensure!(
            from < to && to <= s.end(),
            "Choose a range inside the arrangement"
        );
        ensure!(
            opts.tail <= 30 && (opts.tail == 0 || to == s.end()),
            "Use tails at the end of the arrangement only"
        );
        // Plug-ins ring on for as long as they ask and may.
        let rings = match to == s.end() {
            true => super::hosted::longest(&s.awake(), false),
            false => 0,
        };
        let own = s.chosen;
        let (from, to) = (own.long(from), own.long(to));
        let to = to + (own.u64() * opts.tail as u64).max(own.long(rings));
        ensure!(to <= own.most(), "Render exceeds the session length limit");
        Ok(Self {
            own,
            from,
            to,
            kernel,
        })
    }
    /// The frames that a file is made from: the first, and the one behind.
    fn first(&self) -> u64 {
        self.from - self.context().min(self.from)
    }
    fn last(&self) -> u64 {
        (self.to + self.context()).min(self.own.most())
    }
    /// Frames either side of the range that shape its converted edges.
    fn context(&self) -> u64 {
        self.kernel.as_ref().map_or(0, |k| k.context() as u64)
    }
    pub fn feed(&self) -> Feed {
        let lead = self.context().min(self.from) as usize;
        Feed {
            convert: self
                .kernel
                .clone()
                .map(|k| rate::Converter::new(k, self.to - self.from, lead)),
            pcm: vec![],
        }
    }
    /// Run the song of the project and offer the frames of the range, with their context.
    pub fn play(
        &self,
        s: &Session,
        progress: &Progress,
        mut each: impl FnMut(&Graph, &[Frame; BLOCK], Range<usize>) -> Result<()>,
    ) -> Result<()> {
        let s = &*s.at_own();
        let (first, end) = (self.first(), self.last());
        let crane = io::bay::offline(s)?;
        let bay = io::bay::Stage::enter(crane.as_ref().map(|c| c.bay.clone()));
        let mut g = Graph::new(s, 0, false)?;
        drop(bay);
        g.crane = crane;
        g.pool = pool::Pool::offline(pool::threads());
        g.cursor = Transport::new(0..end as i64).map_err(|_| anyhow!("Invalid export length"))?;
        let mut buf = [[0.; 2]; BLOCK];
        let mut pos = 0;
        // Preroll preserves delay lines, sidechains and stateful plug-ins.
        while pos < end {
            progress.step(Stage::Render, pos, end)?;
            let n = g.block(&mut buf)?;
            ensure!(n > 0, "Unexpected end of mix");
            let offset = first.saturating_sub(pos).min(n as u64) as usize;
            if offset < n {
                each(&g, &buf, offset..n)?;
            }
            pos += n as u64;
        }
        Ok(())
    }
}
/// Engine frames in, frames at the delivered rate out.
pub(super) struct Feed {
    convert: Option<rate::Converter>,
    pcm: Vec<f32>,
}
impl Feed {
    pub fn push<'a>(&'a mut self, pcm: &'a [f32]) -> Result<&'a [f32]> {
        ensure!(pcm.iter().all(|x| x.is_finite()), "Invalid mix sample");
        let Some(convert) = &mut self.convert else {
            return Ok(pcm);
        };
        self.pcm.clear();
        convert.push(pcm, &mut self.pcm);
        Ok(&self.pcm)
    }
    /// What is still inside the converter once the song has ended.
    pub fn finish(&mut self) -> &[f32] {
        self.pcm.clear();
        if let Some(convert) = &mut self.convert {
            convert.finish(&mut self.pcm);
        }
        &self.pcm
    }
}

/// One file on its way, from the frames of the engine to its measurements.
struct Delivery {
    feed: Feed,
    out: Printer,
    kept: Option<Kept>,
}
/// Everything so far, until its loudness is known.
struct Kept {
    cache: BufWriter<File>,
    meter: Meter,
    frames: u64,
}
impl Delivery {
    fn new(
        plan: &Plan,
        path: Option<&Path>,
        scratch: &Path,
        opts: &Options,
        tags: &tags::Tags,
    ) -> Result<Self> {
        let out = Printer::tagged(path, opts.spec, 0, tags)?;
        let kept = || -> Result<Kept> {
            let temp = tempfile::tempfile_in(scratch)?;
            Ok(Kept {
                cache: BufWriter::with_capacity(1 << 17, temp),
                meter: Meter::new(opts.spec.rate, 2, true),
                frames: 0,
            })
        };
        Ok(Self {
            feed: plan.feed(),
            out,
            kept: opts.target.map(|_| kept()).transpose()?,
        })
    }
    fn push(&mut self, pcm: &[f32]) -> Result<()> {
        let pcm = self.feed.push(pcm)?;
        match &mut self.kept {
            None => self.out.write(pcm),
            Some(k) => k.push(pcm),
        }
    }
    fn finish(mut self, opts: &Options, progress: &Progress) -> Result<Report> {
        let rate = opts.spec.rate;
        let last = self.feed.finish();
        let Some(mut k) = self.kept else {
            self.out.write(last)?;
            return Ok(Report::new(self.out.finish(progress)?, rate, 0.));
        };
        k.push(last)?;
        let first = level(&mut k.meter, k.frames);
        ensure!(
            first.integrated.is_finite(),
            "Need at least 400 ms of measurable audio to normalize"
        );
        let target = f64::from(opts.target.unwrap_or_default());
        let db = (target - first.integrated).min(opts.ceiling as f64 - first.peak);
        let gain = 10f64.xpowf(db / 20.) as f32;
        let temp = k.cache.into_inner().map_err(|e| e.into_error())?;
        let mut input = BufReader::with_capacity(1 << 17, temp);
        input.rewind()?;
        let mut raw = [0; BLOCK * 8];
        let mut pcm = [0f32; BLOCK * 2];
        let mut done = 0;
        while done < k.frames {
            progress.step(Stage::Write, done, k.frames)?;
            let n = (k.frames - done).min(BLOCK as u64) as usize;
            input.read_exact(&mut raw[..n * 8])?;
            for (x, b) in pcm.iter_mut().zip(raw[..n * 8].chunks_exact(4)) {
                *x = f32::from_le_bytes([b[0], b[1], b[2], b[3]]) * gain;
            }
            self.out.write(&pcm[..n * 2])?;
            done += n as u64;
        }
        Ok(Report::new(self.out.finish(progress)?, rate, db))
    }
}
impl Kept {
    fn push(&mut self, pcm: &[f32]) -> Result<()> {
        self.meter.push(pcm);
        self.frames += pcm.len() as u64 / 2;
        for x in pcm {
            self.cache.write_all(&x.to_le_bytes())?;
        }
        Ok(())
    }
}
fn deliver(
    s: &Session,
    path: Option<&Path>,
    scratch: &Path,
    opts: &Options,
    progress: &Progress,
) -> Result<Report> {
    let plan = Plan::new(s, opts)?;
    let mut file = Delivery::new(&plan, path, scratch, opts, &Default::default())?;
    plan.play(s, progress, |_, mix, part| {
        file.push(mix[part].as_flattened())
    })?;
    file.finish(opts, progress)
}
fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}
/// What a file has to be called to be made.
fn new_file(path: &Path, spec: Spec) -> Result<()> {
    let ext = spec.format.extension();
    ensure!(
        path.extension().is_some_and(|s| s == ext),
        "Choose a .{ext} file",
        ext);
    ensure!(!path.try_exists()?, "Choose a new file name");
    Ok(())
}
impl Options {
    /// Everything that can be refused before a long render starts.
    pub(super) fn check(&self, codecs: &Codecs) -> Result<()> {
        ensure!(
            (-12..=0).contains(&self.ceiling)
                && self.target.is_none_or(|t| (-36..=-6).contains(&t)),
            "Invalid normalization levels"
        );
        self.spec.check()?;
        codecs.check(self.spec.format)
    }
}
/// Write a new file. It appears under its name only when it is complete, and
/// never replaces another.
pub fn render(s: &Session, path: &Path, opts: Options, progress: &Progress) -> Result<Report> {
    render_with(s, path, opts, &Codecs::needed(opts.spec.format), progress)
}
fn render_with(
    s: &Session,
    path: &Path,
    opts: Options,
    codecs: &Codecs,
    progress: &Progress,
) -> Result<Report> {
    opts.check(codecs)?;
    new_file(path, opts.spec)?;
    let dir = parent(path);
    let temp = NamedTempFile::new_in(dir)?;
    let report = deliver(s, Some(temp.path()), dir, &opts, progress)?;
    progress.step(Stage::Check, 1, 1)?;
    // The error would otherwise keep the unfinished file alive.
    temp.persist_noclobber(path)
        .map_err(|e| e.error)
        .with_context(|| told!("Could not create {path}", path = path.display()))?;
    File::open(dir)?.sync_all()?;
    Ok(report)
}
/// Write finished frames, which `each` offers, as a new file of any format:
/// so many of them, at this rate. The rules for files are those of `render`.
pub(super) fn write(
    path: &Path,
    spec: Spec,
    (frames, own): (u64, Rate),
    progress: &Progress,
    each: impl FnOnce(&mut dyn FnMut(&[f32]) -> Result<()>) -> Result<()>,
) -> Result<Report> {
    let opts = Options {
        spec,
        ..Options::default()
    };
    opts.check(&Codecs::needed(spec.format))?;
    let ext = spec.format.extension();
    ensure!(
        path.extension().is_some_and(|s| s == ext),
        "Choose a .{ext} file",
        ext);
    ensure!(!path.try_exists()?, "Choose a new file name");
    let dir = parent(path);
    let temp = NamedTempFile::new_in(dir)?;
    let kernel = converter(own, spec.rate)?;
    let mut feed = Feed {
        convert: kernel.map(|k| rate::Converter::new(k, frames, 0)),
        pcm: vec![],
    };
    let mut out = Printer::new(Some(temp.path()), spec, 0)?;
    let mut done = 0;
    each(&mut |pcm| {
        progress.step(Stage::Write, done, frames)?;
        done += pcm.len() as u64 / 2;
        out.write(feed.push(pcm)?)
    })?;
    out.write(feed.finish())?;
    let report = Report::new(out.finish(progress)?, spec.rate, 0.);
    progress.step(Stage::Check, 1, 1)?;
    temp.persist_noclobber(path)
        .map_err(|e| e.error)
        .with_context(|| told!("Could not create {path}", path = path.display()))?;
    File::open(dir)?.sync_all()?;
    Ok(report)
}
/// Measure what an export with these settings delivers and keep nothing.
/// Large temporary files go to `scratch`.
pub fn analyze(s: &Session, scratch: &Path, opts: Options, progress: &Progress) -> Result<Report> {
    opts.check(&Codecs::needed(opts.spec.format))?;
    let temp = opts
        .spec
        .format
        .packed()
        .then(|| NamedTempFile::new_in(scratch))
        .transpose()?;
    let path = temp.as_ref().map(|t| t.path());
    deliver(s, path, scratch, &opts, progress)
}
/// Print the selected lane through its instruments and inserts, before
/// the fader, room send and bus graph. Preserve the other tracks as-is.
#[cfg(test)]
pub fn bounce(s: &Session, i: usize) -> Result<session::Track> {
    ensure!(s.tracks.len() < session::MAX_TRACKS, "Track limit reached");
    ensure!(
        s.end() <= s.rate.long(session::MAX_MEDIA),
        "A bounce holds up to 24 hours"
    );
    let src = s.tracks.get(i).context("Select a track")?;
    let l = &src.lane;
    ensure!(!l.rest.track, "Activate this track before it is bounced");
    ensure!(
        l.feed.is_none(),
        "This track carries another track's output. Export stems, or bounce the other track"
    );
    // They would be printed with a fader that is put on again behind it.
    ensure!(
        !l.carried().into_iter().any(automation::Param::strip),
        "Event curves of {} move its mixer strip, so it cannot be bounced by itself",
        l.name
    );
    let mut track = src.clone();
    let mono = &mut track.lane;
    mono.mute = false;
    mono.solo = false;
    mono.bus = false;
    mono.duck = false;
    mono.send = 0.;
    mono.volume = 1.;
    mono.pan = 0.;
    mono.routing = Default::default();
    // Curves of the strip move on to the new track with its controls.
    let (before, strip) = automation::printed(&l.curves);
    mono.curves = before;
    mono.sweeps.clear();
    // So do modulators, which work on it again there.
    let carried = l.modulation.carried();
    let mine = &mut mono.modulation.list;
    mine.iter_mut()
        .for_each(|m| m.routes.retain(|r| !r.to.strip()));
    let song = Session {
        tracks: vec![track],
        master: 1.,
        bpm: s.bpm,
        meter: s.meter,
        markers: s.markers.clone(),
        tempo: s.tempo.clone(),
        play: s.play,
        rate: s.rate,
        ..Default::default()
    };
    let crane = io::bay::solo(i, || io::bay::offline(&song))??;
    let bay = io::bay::Stage::enter(crane.as_ref().map(|c| c.bay.clone()));
    let mut graph = Graph::new(&song, 0, false)?;
    drop(bay);
    graph.crane = crane;
    // Let track effects ring all the way to the original song boundary.
    graph.cursor = Transport::new(0..s.end() as i64).map_err(|_| anyhow!("Empty arrangement"))?;
    let mut printed = session::create(format!("{} (audio)", l.name), |wav| {
        let mut block = [[0.; 2]; BLOCK];
        loop {
            let n = graph.block(&mut block)?;
            if n == 0 {
                break;
            }
            for &x in block[..n].as_flattened() {
                ensure!(x.is_finite(), "Invalid audio while bouncing");
                wav.write_sample(x)?;
            }
        }
        Ok(())
    })?;
    let dest = &mut printed.lane;
    dest.send = l.send;
    dest.volume = l.volume;
    dest.pan = l.pan;
    dest.solo = l.solo;
    dest.group = l.group;
    dest.bus = l.bus;
    dest.duck = l.duck;
    dest.routing = l.routing.clone();
    dest.curves = strip;
    dest.sweeps = session::launcher::sweeps::only(&l.sweeps, automation::Param::strip);
    let own = l.curves.iter().filter(|c| carried.has(c.param.base()));
    dest.curves.extend(own.cloned());
    dest.modulation = carried;
    Ok(printed)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    pub use delivery::tests::codecs;
    use std::fs;
    #[test]
    fn bounce_reproduces_routed_track_without_doubling_processing() -> Result<()> {
        let d = tempfile::tempdir()?;
        let mut s = super::super::tests::fixture(d.path())?;
        let l = &mut s.tracks[0].lane;
        l.volume = 0.57;
        l.pan = 0.19;
        l.automation = vec![(0, 0.2), (600, 0.8)];
        l.fx = Fx::Filter;
        l.routing.output = routing::Output::Bus(s.routing.add("Group")?);
        let full = super::super::tests::render(&s)?;
        let printed = bounce(&s, 0)?;
        s.tracks[0].lane.mute = true;
        s.tracks.push(printed);
        let mix = super::super::tests::render(&s)?;
        assert_eq!(mix.len(), full.len());
        assert!(mix.iter().zip(full).all(|(x, y)| (x - y).abs() < 1e-6));
        Ok(())
    }
    fn long(dir: &Path) -> Result<Session> {
        let mut s = super::super::tests::fixture(dir)?;
        let c = s.tracks[0].lane.clips[0].clone();
        for i in 1..25 {
            s.tracks[0].lane.clips.push(session::Clip {
                start: c.start + c.len * i,
                ..c.clone()
            });
        }
        Ok(s)
    }
    fn with(format: Format, rate: u32, bits: u16) -> Options {
        Options {
            spec: Spec {
                format,
                rate,
                bits,
                quality: *format.qualities().last().unwrap_or(&Quality::Kbps(320)),
                ..Spec::default()
            },
            ..Options::default()
        }
    }
    fn go(s: &Session, path: &Path, opts: Options) -> Result<Report> {
        render(s, path, opts, &Progress::default())
    }
    fn ints(path: &Path) -> Result<Vec<i32>> {
        Ok(WavReader::open(path)?
            .samples::<i32>()
            .collect::<hound::Result<_>>()?)
    }
    /// Read a file with FFmpeg as raw samples.
    pub fn ffmpeg(path: &Path, kind: &str) -> Result<Vec<u8>> {
        let out = std::process::Command::new("ffmpeg")
            .args(["-nostdin", "-v", "error", "-i"])
            .arg(trackcraft_native::util::ffmpeg_path(path)?)
            .args(["-f", kind, "-c:a", &format!("pcm_{kind}"), "pipe:1"])
            .output()?;
        ensure!(out.status.success(), "FFmpeg could not read the file");
        Ok(out.stdout)
    }
    fn installed() -> bool {
        let found = trackcraft_native::util::which("ffmpeg").is_some();
        if !found {
            eprintln!("SKIPPED: FFmpeg is not installed");
        }
        found
    }

    #[test]
    fn range_matches_full_mix_and_refuses_overwrites() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let s = super::super::tests::fixture(dir.path())?;
        let full = super::super::tests::render(&s)?;
        let path = dir.path().join("extract.wav");
        let opts = Options {
            range: Some((155, 941)),
            ..Default::default()
        };
        let r = go(&s, &path, opts)?;
        assert_eq!(r.frames, 786);
        assert!(go(&s, &path, opts).is_err());
        let pcm = WavReader::open(path)?
            .samples::<f32>()
            .collect::<Result<Vec<_>, _>>()?;
        assert_eq!(pcm, &full[310..1882]);
        Ok(())
    }

    #[test]
    fn converted_ranges_match_the_same_part_of_the_whole_song() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let s = long(dir.path())?;
        for rate in RATES {
            let read = |name: &str, range| -> Result<Vec<f32>> {
                let path = dir.path().join(format!("{name}-{rate}.wav"));
                let opts = Options {
                    range,
                    ..with(Format::Wav, rate, 32)
                };
                let r = go(&s, &path, opts)?;
                let wav = WavReader::open(path)?;
                assert_eq!((wav.spec().sample_rate, r.rate), (rate, rate));
                assert_eq!(u64::from(wav.duration()), r.frames);
                Ok(wav.into_samples().collect::<hound::Result<_>>()?)
            };
            let whole = read("whole", None)?;
            let part = read("part", Some((8_000, 16_000)))?;
            let frame = rate as usize / 6;
            assert_eq!(part.len(), frame * 2);
            // An abrupt start would ring here without the audio before it.
            assert_eq!(part, &whole[frame * 2..frame * 4]);
            let frames = (s.end() as f64 * f64::from(rate) / 48_000.).round();
            assert_eq!(whole.len(), frames as usize * 2);
        }
        Ok(())
    }

    #[test]
    fn tails_formats_and_peak_ceiling() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let s = long(dir.path())?;
        for (bits, dither, rate) in [
            (16, Dither::Tpdf, 48_000),
            (16, Dither::Shaped, 44_100),
            (24, Dither::Off, 96_000),
            (24, Dither::Tpdf, 192_000),
            (32, Dither::Off, 48_000),
        ] {
            let path = dir.path().join(format!("out-{bits}-{rate}.wav"));
            let mut opts = Options {
                tail: 1,
                target: Some(-6),
                ceiling: -3,
                ..with(Format::Wav, rate, bits)
            };
            opts.spec.dither = dither;
            let r = go(&s, &path, opts)?;
            let frames = (s.end() + u64::from(RATE)) * u64::from(rate);
            assert_eq!(r.frames, (frames + 24_000) / 48_000);
            // Rounding, dither and shaping may move the peak by a few steps.
            assert!((-3.01..-2.99).contains(&r.peak), "{}", r.peak);
            assert!(r.integrated.is_finite());
            assert_eq!(r.clipped, 0);
            let wav = WavReader::open(&path)?;
            assert_eq!(wav.duration() as u64, r.frames);
            assert_eq!(wav.spec().bits_per_sample, bits);
            // The report describes the file, not the mix that went into it.
            let mut meter = Meter::new(rate, 2, true);
            let pcm: Vec<f32> = if bits == 32 {
                wav.into_samples().collect::<hound::Result<_>>()?
            } else {
                let step = 1. / (1u32 << (bits - 1)) as f32;
                ints(&path)?.iter().map(|v| *v as f32 * step).collect()
            };
            meter.push(&pcm);
            let file = level(&mut meter, 0);
            assert_eq!((file.peak, file.integrated), (r.peak, r.integrated));
            // Measuring without a file gives the same answer.
            let a = analyze(&s, dir.path(), opts, &Progress::default())?;
            assert_eq!(
                (a.peak, a.integrated, a.gain),
                (r.peak, r.integrated, r.gain)
            );
        }
        assert_eq!(fs::read_dir(dir.path())?.count(), 5);
        Ok(())
    }

    #[test]
    fn loudness_target_holds_after_conversion() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let s = long(dir.path())?;
        for rate in [44_100, 176_400] {
            let opts = Options {
                target: Some(-36),
                ..with(Format::Flac, rate, 24)
            };
            let path = dir.path().join(format!("quiet-{rate}.flac"));
            let r = go(&s, &path, opts)?;
            assert!((r.integrated + 36.).abs() < 0.001, "{}", r.integrated);
            assert!(r.gain < 0. && r.peak < -1.);
        }
        Ok(())
    }

    #[test]
    fn flac_holds_exactly_the_wav_samples() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let s = long(dir.path())?;
        for (rate, bits, dither) in [
            (44_100, 16, Dither::Tpdf),
            (48_000, 24, Dither::Off),
            (176_400, 24, Dither::Tpdf),
            (192_000, 16, Dither::Shaped),
        ] {
            let mut opts = with(Format::Wav, rate, bits);
            opts.spec.dither = dither;
            let wav = dir.path().join(format!("{rate}.wav"));
            let a = go(&s, &wav, opts)?;
            opts.spec.format = Format::Flac;
            let flac = dir.path().join(format!("{rate}.flac"));
            let b = go(&s, &flac, opts)?;
            assert_eq!((a.peak, a.integrated), (b.peak, b.integrated));
            let pcm = ints(&wav)?;
            assert!(flac::read(&fs::read(&flac)?)? == (rate, bits, pcm.clone()));
            assert!(fs::metadata(&flac)?.len() < fs::metadata(&wav)?.len());
            // A second opinion from a decoder that is not ours.
            if installed() {
                let mut raw = vec![];
                flac::pack(&pcm, bits, &mut raw);
                assert!(ffmpeg(&flac, &format!("s{bits}le"))? == raw, "{rate}");
            }
        }
        Ok(())
    }

    #[test]
    fn lossy_files_decode_to_the_right_length_rate_and_level() -> Result<()> {
        let mut s = Session::demo()?;
        for t in &mut s.tracks {
            t.lane.clips[0].len = 36_000;
        }
        let dir = tempfile::tempdir()?;
        // Names that a shell or an option parser would trip over.
        let dir = dir.path().join("-i %d $(x); 'a' \"b\"");
        fs::create_dir(&dir)?;
        for format in [Format::Mp3, Format::Vorbis, Format::Opus] {
            if !codecs(format) {
                continue;
            }
            for &rate in format.rates() {
                let source = analyze(&s, &dir, with(Format::Wav, rate, 32), &Progress::default())?;
                // Every quality at the first rate, then the best at the others.
                let all = format.qualities();
                let some = if rate == format.rates()[0] {
                    all
                } else {
                    &all[all.len() - 1..]
                };
                for &quality in some {
                    let mut opts = with(format, rate, 24);
                    opts.spec.quality = quality;
                    let (name, ext) = (format.quality_name(quality), format.extension());
                    let path = dir.join(format!("-y {rate} {name}.{ext}"));
                    let r = go(&s, &path, opts)?;
                    let frames = (s.end() * u64::from(rate) + 24_000) / 48_000;
                    assert_eq!((r.frames, r.rate), (frames, rate));
                    let info = trackcraft_native::media::probe(&path)?;
                    assert_eq!((info.rate, info.channels), (rate, 2));
                    let name = ["mp3", "vorbis", "opus"][format as usize - 2];
                    assert_eq!(info.codec, name);
                    let bytes = ffmpeg(&path, "f32le")?;
                    let heard = bytes.len() as u64 / 8;
                    assert!(heard.abs_diff(frames) <= u64::from(rate) / 20, "{heard}");
                    // The report is the decoded file, close to the source.
                    let near = (r.integrated - source.integrated).abs();
                    assert!(near < 0.6, "{format:?} {rate} {quality:?}: {near}");
                    assert_ne!(r.peak, source.peak);
                }
            }
            let files = fs::read_dir(&dir)?.count();
            let opts = with(format, format.rates()[0], 24);
            analyze(&s, &dir, opts, &Progress::default())?;
            assert_eq!(fs::read_dir(&dir)?.count(), files);
        }
        Ok(())
    }

    #[test]
    fn refused_and_cancelled_exports_leave_nothing_behind() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let s = long(dir.path())?;
        let kept = dir.path().join("kept.flac");
        fs::write(&kept, "mine")?;
        assert!(go(&s, &kept, with(Format::Flac, 48_000, 24)).is_err());
        let path = dir.path().join("new.opus");
        let error = go(&s, &path, with(Format::Opus, 44_100, 24)).unwrap_err();
        assert!(error.to_string().contains("cannot hold 44.1 kHz"));
        assert!(go(&s, &path, with(Format::Flac, 48_000, 24)).is_err());
        // Without the encoder, refuse before rendering anything.
        let opts = with(Format::Opus, 48_000, 24);
        let none = Codecs::needed(Format::Wav);
        let idle = Progress::default();
        let error = render_with(&s, &path, opts, &none, &idle).unwrap_err();
        assert!(error.to_string().contains("no Opus encoder"));
        assert_eq!(idle.to_string(), "Rendering 0%");
        for format in Format::ALL {
            if format.lossy() && !codecs(format) {
                continue;
            }
            let opts = Options {
                target: Some(-20),
                ..with(format, 48_000, 24)
            };
            let progress = Progress::default();
            progress.cancel();
            let path = dir.path().join("new").with_extension(format.extension());
            assert!(render(&s, &path, opts, &progress).is_err());
        }
        assert_eq!(fs::read(&kept)?, b"mine");
        assert_eq!(fs::read_dir(dir.path())?.count(), 1);
        Ok(())
    }

    /// Interrupt a render that is under way and return how it ended.
    fn interrupt(clips: u64, path: &Path, act: impl FnOnce(&Progress)) -> Result<Result<Report>> {
        let mut s = Session::demo()?;
        let clip = s.tracks[0].lane.clips[0].clone();
        for i in 1..clips {
            s.tracks[0].lane.clips.push(session::Clip {
                start: clip.start + clip.len * i,
                ..clip.clone()
            });
        }
        let progress = Progress::default();
        thread::scope(|scope| {
            let job = scope.spawn(|| render(&s, path, with(Format::Wav, 48_000, 24), &progress));
            while progress.percent.load(Relaxed) == 0 {
                ensure!(!job.is_finished(), "Finished before the interruption");
                thread::sleep(Duration::from_millis(1));
            }
            act(&progress);
            Ok(job.join().unwrap())
        })
    }

    #[test]
    fn a_running_export_can_be_cancelled_at_once() -> Result<()> {
        super::super::pace::undisturbed(Duration::from_millis(100), cancelled_at_once)
    }
    fn cancelled_at_once() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("long.wav");
        let mut asked = None;
        let result = interrupt(200, &path, |p| {
            asked = Some(std::time::Instant::now());
            p.cancel();
        })?;
        assert!(result.is_err());
        let took = asked.unwrap().elapsed();
        ensure!(took < Duration::from_secs(2), "it went on for {took:?}");
        assert_eq!(fs::read_dir(dir.path())?.count(), 0);
        Ok(())
    }

    #[test]
    fn a_name_taken_during_the_render_is_not_replaced() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("late.wav");
        let result = interrupt(20, &path, |_| fs::write(&path, "theirs").unwrap())?;
        assert!(result.is_err());
        assert_eq!(fs::read(&path)?, b"theirs");
        assert_eq!(fs::read_dir(dir.path())?.count(), 1);
        Ok(())
    }
}
