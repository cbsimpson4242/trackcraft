// SPDX-License-Identifier: GPL-3.0-or-later
//! Audio files read without external programs: WAV, AIFF and FLAC in any
//! common rate, depth and channel count. Everything else goes to FFmpeg.
//!
//! Files come from elsewhere, so nothing is allocated from a length they
//! state before it is checked against the size of the file.
//!
//! More than two channels are either split, one track each, or mixed down as
//! ITU-R BS.775 has it: the centre and the surrounds reach their sides 3 dB
//! lower, rear centre and overhead channels reach both sides 6 dB lower, and
//! the low frequency channel is left out. Levels are not scaled down after
//! that, since floating point has room. Files that do not say where their
//! channels belong are taken to use the usual order for up to eight channels.
//! Beyond that, odd channels go left and even ones right, at equal power.
use super::{media::fine::Sheet, stretch::Progress, *};
use crate::audio::rate::{Converter, Kernel};
use std::io::{Seek, SeekFrom};
use trackcraft_native::media::{DecodeSpec, Decoder, FrameSource};

mod aiff;
mod flac;
#[cfg(test)]
mod tests;
mod wav;

pub const MAX_CHANNELS: usize = 64;
/// Frames handled at a time.
const BLOCK: usize = 4096;

/// What a file says about its musical length. All of it may be wrong.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hint {
    pub beats: Option<f64>,
    pub bpm: Option<f64>,
    /// Beats in a bar.
    pub meter: Option<u8>,
    /// Key at which it sounds as recorded.
    pub root: Option<u8>,
    /// A loop, in frames of the file.
    pub region: Option<(u64, u64)>,
    pub oneshot: bool,
}
impl Hint {
    /// Without anything that cannot be true.
    fn checked(mut self, frames: u64) -> Self {
        let sound = |x: &f64| x.is_finite() && (0.01..=100_000.).contains(x);
        self.beats = self.beats.filter(sound);
        self.bpm = self.bpm.filter(|x| (20. ..=999.).contains(x));
        self.meter = self.meter.filter(|m| (1..=16).contains(m));
        self.root = self.root.filter(|k| (1..128).contains(k));
        self.region = self.region.filter(|(a, b)| a < b && *b <= frames);
        self
    }
    /// Length in beats of `frames` at `rate`, if this is a loop with a tempo.
    pub fn length(&self, frames: u64, rate: u32) -> Option<f64> {
        if self.oneshot {
            return None;
        }
        let seconds = frames as f64 / f64::from(rate);
        self.beats.or(self.bpm.map(|bpm| seconds * bpm / 60.))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Info {
    pub kind: &'static str,
    pub rate: u32,
    pub channels: usize,
    pub bits: u16,
    pub float: bool,
    /// Unknown for some FLAC streams.
    pub frames: Option<u64>,
    /// Speaker positions as in WAV, or zero.
    pub mask: u32,
    pub hint: Hint,
}

/// A file or, in tests, bytes in memory.
pub trait Input: Read + Seek + Send {}
impl<T: Read + Seek + Send> Input for T {}

/// Frames in the channels of the file.
pub trait Source: Send {
    fn info(&self) -> &Info;
    /// Append whole frames, at most a block. Zero is the end.
    fn read(&mut self, out: &mut Vec<f32>) -> Result<usize>;
}

/// None if FFmpeg has to read this.
pub fn open(path: &Path) -> Result<Option<Box<dyn Source>>> {
    open_input(Box::new(BufReader::with_capacity(
        1 << 16,
        File::open(path)?,
    )))
}
fn open_input(mut input: Box<dyn Input>) -> Result<Option<Box<dyn Source>>> {
    let mut head = Vec::with_capacity(12);
    input.by_ref().take(12).read_to_end(&mut head)?;
    input.rewind()?;
    let start = |n: usize| head.get(..n).unwrap_or_default();
    let form = head.get(8..12).unwrap_or_default();
    let boxed = |raw: Option<Raw>| raw.map(|r| Box::new(r) as Box<dyn Source>);
    match (start(4), form) {
        (b"RIFF" | b"RF64" | b"BW64", b"WAVE") => Ok(boxed(wav::open(input)?)),
        (b"FORM", b"AIFF" | b"AIFC") => Ok(boxed(aiff::open(input)?)),
        (b"fLaC", _) => Ok(Some(Box::new(flac::Flac::open(input, 0)?))),
        _ if start(3) == b"ID3" && head.len() >= 10 => {
            // A tag that some programs put in front of FLAC as well as MP3.
            let size = head[6..10]
                .iter()
                .fold(0u64, |n, b| n << 7 | u64::from(b & 127));
            let mut mark = [0; 4];
            input.seek(SeekFrom::Start(size + 10))?;
            let flac = input.read_exact(&mut mark).is_ok() && &mark == b"fLaC";
            Ok(match flac {
                true => Some(Box::new(flac::Flac::open(input, size + 10)?)),
                false => None,
            })
        }
        _ => Ok(None),
    }
}

/// How one sample is stored.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Pcm {
    U8,
    S8,
    /// Two to four bytes.
    Int(usize),
    F32,
    F64,
    Alaw,
    Ulaw,
}
impl Pcm {
    fn size(self) -> usize {
        match self {
            Self::U8 | Self::S8 | Self::Alaw | Self::Ulaw => 1,
            Self::Int(n) => n,
            Self::F32 => 4,
            Self::F64 => 8,
        }
    }
    /// `b` holds one sample with its lowest byte first.
    fn value(self, b: [u8; 8]) -> f32 {
        let word = i32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        match self {
            Self::U8 => (f32::from(b[0]) - 128.) / 128.,
            Self::S8 => f32::from(b[0] as i8) / 128.,
            Self::Int(n) => {
                let bits = n as u32 * 8;
                let v = word << (32 - bits) >> (32 - bits);
                v as f32 / 2f32.powi(bits as i32 - 1)
            }
            Self::F32 => f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            Self::F64 => f64::from_le_bytes(b) as f32,
            Self::Alaw => f32::from(alaw(b[0])) / 32768.,
            Self::Ulaw => f32::from(ulaw(b[0])) / 32768.,
        }
    }
}
/// ITU-T G.711.
fn alaw(b: u8) -> i16 {
    let b = b ^ 0x55;
    let (exponent, low) = (b >> 4 & 7, i16::from(b & 15) << 4 | 8);
    let v = match exponent {
        0 => low,
        e => (low | 0x100) << (e - 1),
    };
    if b & 0x80 != 0 {
        v
    } else {
        -v
    }
}
fn ulaw(b: u8) -> i16 {
    let b = !b;
    let v = ((i16::from(b & 15) << 3 | 0x84) << (b >> 4 & 7)) - 0x84;
    if b & 0x80 != 0 {
        -v
    } else {
        v
    }
}

/// Plain samples at a known place of a file.
struct Raw {
    input: Box<dyn Input>,
    left: u64,
    pcm: Pcm,
    big: bool,
    channels: usize,
    bytes: Vec<u8>,
    info: Option<Info>,
}
impl Raw {
    /// `from` and `len` in bytes, already known to lie in the file.
    fn new(
        mut input: Box<dyn Input>,
        from: u64,
        len: u64,
        pcm: Pcm,
        big: bool,
        channels: usize,
    ) -> Result<Self> {
        input.seek(SeekFrom::Start(from))?;
        Ok(Self {
            input,
            left: len / (pcm.size() * channels) as u64,
            pcm,
            big,
            channels,
            bytes: vec![],
            info: None,
        })
    }
    fn frames(&self) -> u64 {
        self.left
    }
    fn with(mut self, info: Info) -> Self {
        self.info = Some(info);
        self
    }
}
impl Source for Raw {
    fn info(&self) -> &Info {
        self.info.as_ref().expect("set when opened")
    }
    fn read(&mut self, out: &mut Vec<f32>) -> Result<usize> {
        let frames = self.left.min(BLOCK as u64) as usize;
        let size = self.pcm.size();
        self.bytes.resize(frames * self.channels * size, 0);
        let read = self.input.read_exact(&mut self.bytes);
        read.context("The audio file is cut short")?;
        self.left -= frames as u64;
        for b in self.bytes.chunks_exact(size) {
            let mut word = [0; 8];
            word[..size].copy_from_slice(b);
            if self.big {
                word[..size].reverse();
            }
            out.push(self.pcm.value(word));
        }
        Ok(frames)
    }
}

/// FFmpeg's stereo output at the rate that was asked for.
struct External(Option<Decoder>, Info);
impl External {
    fn open(path: &Path, rate: Rate) -> Result<Self> {
        let mut head = vec![];
        File::open(path)?.take(512).read_to_end(&mut head)?;
        ensure!(!head.is_empty(), "This file is empty");
        // FFmpeg also reads playlists, which name other files.
        let text = |b: &u8| matches!(b, 9 | 10 | 13 | 32..=126);
        ensure!(!head.iter().all(text), "This is a text file, not audio");
        let decoder = Decoder::start(DecodeSpec {
            path,
            seek: 0.,
            duration: None,
            channels: 2,
            out_rate: Some(rate.hz()),
            rubberband: None,
            log: None,
        })
        .map_err(|e| {
            if e.to_string().contains("not found") {
                anyhow::anyhow!(
                    "FFmpeg is needed for this format and is not installed. \
                     WAV, AIFF and FLAC work without it"
                )
            } else {
                e.into()
            }
        })?;
        let info = Info {
            kind: "FFmpeg",
            rate: rate.hz(),
            channels: 2,
            bits: 32,
            float: true,
            frames: None,
            mask: 0,
            hint: Hint::default(),
        };
        Ok(Self(Some(decoder), info))
    }
}
impl Source for External {
    fn info(&self) -> &Info {
        &self.1
    }
    fn read(&mut self, out: &mut Vec<f32>) -> Result<usize> {
        let Some(decoder) = &mut self.0 else {
            return Ok(0);
        };
        let from = out.len();
        out.resize(from + BLOCK * 2, 0.);
        let n = decoder.read(&mut out[from..])?;
        out.truncate(from + n * 2);
        if n == 0 {
            if let Some(d) = self.0.take() {
                let done = d.finish();
                done.context("This is not audio that FFmpeg can read")?;
            }
        }
        Ok(n)
    }
}

/// Where each channel of a file goes, as (left, right), and what it is called.
fn speakers(channels: usize, mask: u32) -> Vec<([f32; 2], Option<&'static str>)> {
    const SIDE: f32 = std::f32::consts::FRAC_1_SQRT_2;
    const PLACES: [(&str, [f32; 2]); 18] = [
        ("L", [1., 0.]),
        ("R", [0., 1.]),
        ("C", [SIDE, SIDE]),
        ("LFE", [0., 0.]),
        ("Lb", [SIDE, 0.]),
        ("Rb", [0., SIDE]),
        ("Lc", [SIDE, 0.]),
        ("Rc", [0., SIDE]),
        ("Cb", [0.5, 0.5]),
        ("Ls", [SIDE, 0.]),
        ("Rs", [0., SIDE]),
        ("Top", [0.5, 0.5]),
        ("Ltf", [SIDE, 0.]),
        ("Ctf", [0.5, 0.5]),
        ("Rtf", [0., SIDE]),
        ("Ltb", [SIDE, 0.]),
        ("Ctb", [0.5, 0.5]),
        ("Rtb", [0., SIDE]),
    ];
    const USUAL: [u32; 9] = [0, 4, 3, 7, 0x33, 0x37, 0x3F, 0x70F, 0x63F];
    match channels {
        1 => return vec![([1., 1.], None)],
        2 => return vec![([1., 0.], Some("L")), ([0., 1.], Some("R"))],
        _ => {}
    }
    let known = mask & ((1 << PLACES.len()) - 1);
    let mask = if known.count_ones() as usize == channels && known == mask {
        mask
    } else {
        USUAL.get(channels).copied().unwrap_or(0)
    };
    if mask == 0 {
        let level = 1. / (channels.div_ceil(2) as f32).sqrt();
        return (0..channels)
            .map(|i| match i % 2 {
                0 => ([level, 0.], None),
                _ => ([0., level], None),
            })
            .collect();
    }
    let used = (0..PLACES.len()).filter(|i| mask >> i & 1 != 0);
    used.map(|i| (PLACES[i].1, Some(PLACES[i].0))).collect()
}

/// What becomes of more than one channel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layout {
    /// One stereo track. Files with more channels are mixed down.
    #[default]
    Mix,
    /// A track for every channel of files with more than two.
    Split,
    /// The same for stereo files too.
    Mono,
}

/// One track's worth of a decoded file.
pub struct Part {
    /// The channel it holds, if the file was split.
    pub channel: Option<String>,
    pub media: Arc<Media>,
}
pub struct Decoded {
    pub parts: Vec<Part>,
    pub info: Info,
}
impl Decoded {
    /// The file's loop in frames of the decoded audio.
    pub fn region(&self) -> Option<(u64, u64)> {
        let (a, b) = self.info.hint.region?;
        let scale = |x: u64| (x as f64 * f64::from(RATE) / f64::from(self.info.rate)).round();
        let frames = self.parts.first()?.media.frames;
        let (a, b) = (scale(a) as u64, (scale(b) as u64).min(frames));
        (a < b).then_some((a, b))
    }
    /// Its length in beats, if it is a loop.
    pub fn beats(&self) -> Option<f64> {
        let frames = self.parts.first()?.media.frames;
        self.info.hint.length(frames, RATE)
    }
}

const TOO_LONG: &str = "This file holds more than the 24 hours of audio that a track can";
/// A stereo file being written, converted to 48 kHz where needed.
struct Lane {
    left: Vec<[f32; 2]>,
    file: NamedTempFile,
    wav: Option<wave::Writer>,
    convert: Option<Converter>,
    mixed: Vec<f32>,
    ready: Vec<f32>,
    fine: Option<Own>,
}
/// Frames for an engine at another rate than that of files, as near to those of
/// the file as it can have them.
struct Own {
    sheet: Sheet,
    out: BufWriter<File>,
    convert: Option<Converter>,
    ready: Vec<f32>,
}
impl Own {
    fn new(rate: Rate, convert: Option<Converter>) -> Result<Self> {
        let sheet = Sheet::new(rate)?;
        let out = BufWriter::with_capacity(1 << 16, sheet.file()?);
        Ok(Self {
            sheet,
            out,
            convert,
            ready: vec![],
        })
    }
    fn write(&mut self, frames: &[f32]) -> Result<()> {
        let frames = match &mut self.convert {
            None => frames,
            Some(c) => {
                self.ready.clear();
                c.push(frames, &mut self.ready);
                &self.ready
            }
        };
        put(&mut self.out, frames)
    }
    fn finish(mut self) -> Result<Sheet> {
        if let Some(mut c) = self.convert.take() {
            self.ready.clear();
            c.finish(&mut self.ready);
            put(&mut self.out, &self.ready)?;
        }
        self.out.flush()?;
        Ok(self.sheet)
    }
}
fn put(out: &mut impl Write, frames: &[f32]) -> Result<()> {
    Ok(frames.iter().try_for_each(|x| out.write_all(&x.to_le_bytes()))?)
}
impl Lane {
    /// `likely` frames are expected in it.
    fn new(left: Vec<[f32; 2]>, convert: Option<Converter>, likely: u64) -> Result<Self> {
        let file = NamedTempFile::new()?;
        let wav = wave::Writer::new(file.reopen()?, likely)?;
        Ok(Self {
            left,
            file,
            wav: Some(wav),
            convert,
            mixed: vec![],
            ready: vec![],
            fine: None,
        })
    }
    fn write(&mut self, frames: &[f32]) -> Result<()> {
        self.mixed.clear();
        let n = self.left.len();
        for f in frames.chunks_exact(n) {
            let mut y = [0f32; 2];
            for (x, g) in f.iter().zip(&self.left) {
                // Channels that are left alone keep every bit.
                for (y, g) in y.iter_mut().zip(g) {
                    if *g != 0. {
                        *y += x * g;
                    }
                }
            }
            self.mixed.extend(y);
        }
        if let Some(own) = &mut self.fine {
            own.write(&self.mixed)?;
        }
        if let Some(c) = &mut self.convert {
            self.ready.clear();
            c.push(&self.mixed, &mut self.ready);
            std::mem::swap(&mut self.mixed, &mut self.ready);
        }
        self.put()
    }
    fn put(&mut self) -> Result<()> {
        let wav = self.wav.as_mut().context("Already finished")?;
        ensure!(
            wav.frames() + self.mixed.len() as u64 / 2 <= MAX_MEDIA,
            TOO_LONG
        );
        for &x in &self.mixed {
            wav.write_sample(x)?;
        }
        Ok(())
    }
    fn finish(mut self) -> Result<Media> {
        if let Some(mut c) = self.convert.take() {
            self.mixed.clear();
            c.finish(&mut self.mixed);
            self.put()?;
        }
        self.wav.take().context("Already finished")?.finalize()?;
        let path = self.file.path().to_owned();
        let media = inspect(&path, Some(self.file.into_temp_path()));
        let mut media = media.context("The audio cannot be used")?;
        if let Some(own) = self.fine.take() {
            media.set_original(own.finish()?);
        }
        Ok(media)
    }
}

/// Read a whole file as 48 kHz stereo. `progress` counts frames of the file,
/// and stops the work when it is cancelled.
pub fn decode(path: &Path, layout: Layout, progress: &Progress) -> Result<Decoded> {
    decode_for(path, layout, Rate::FILE, progress)
}
/// The same for a project at some rate. At any but that of files the frames that
/// the file has itself are kept as well, so that nothing is converted twice.
pub fn decode_for(path: &Path, layout: Layout, own: Rate, progress: &Progress) -> Result<Decoded> {
    ensure!(path.is_file(), "Not a regular audio file");
    let source = match open(path)? {
        Some(s) => s,
        None => Box::new(External::open(path, own)?),
    };
    run(source, layout, own, progress, |_| {
        open(path)?.context("The file changed")
    })
}
/// `again` opens the same source once more, for streams of unknown length.
fn run(
    mut source: Box<dyn Source>,
    layout: Layout,
    own: Rate,
    progress: &Progress,
    again: impl FnOnce(()) -> Result<Box<dyn Source>>,
) -> Result<Decoded> {
    let mut info = source.info().clone();
    let mut block = Vec::with_capacity(BLOCK * info.channels);
    let convert = info.rate != RATE;
    if convert && info.frames.is_none() {
        // The converter ends on the exact frame, so the length comes first.
        let mut frames = 0;
        while let n @ 1.. = source.read(&mut block)? {
            frames += n as u64;
            block.clear();
            progress.step(0)?;
        }
        info.frames = Some(frames);
        source = again(())?;
    }
    progress.begin(info.frames.unwrap_or(0));
    if let Some(n) = info.frames {
        ensure!(n > 0, "This file holds no audio");
        ensure!(
            n / u64::from(info.rate.max(1)) <= MAX_MEDIA / u64::from(RATE),
            TOO_LONG
        );
    }
    let kernel = match convert {
        true => Some(Kernel::new(info.rate, RATE)?),
        false => None,
    };
    let converter = || {
        let frames = info.frames.unwrap_or(0);
        kernel.clone().map(|k| Converter::new(k, frames, 0))
    };
    // What the engine will read: the file itself, if it has a rate that a project
    // can have. Converted for the timeline it is there in any case.
    let kept = match Rate::ALL.into_iter().find(|r| r.hz() == info.rate) {
        _ if own == Rate::FILE => None,
        Some(rate) => (rate != Rate::FILE).then_some((rate, None)),
        None => Some((own, Some(Kernel::new(info.rate, own.hz())?))),
    };
    let fine = || {
        let own = kept.as_ref().map(|(rate, kernel)| {
            let frames = info.frames.unwrap_or(0);
            Own::new(*rate, kernel.clone().map(|k| Converter::new(k, frames, 0)))
        });
        own.transpose()
    };
    // At the rate of the timeline.
    let likely = info.frames.map_or(0, |n| {
        (n as u128 * u128::from(RATE) / u128::from(info.rate.max(1))) as u64
    });
    let places = speakers(info.channels, info.mask);
    let split = match layout {
        Layout::Mix => false,
        Layout::Split => info.channels > 2,
        Layout::Mono => info.channels > 1,
    };
    let mut lanes = vec![];
    if split {
        for i in 0..info.channels {
            let mut only = vec![[0.; 2]; info.channels];
            only[i] = [1., 1.];
            lanes.push(Lane {
                fine: fine()?,
                ..Lane::new(only, converter(), likely)?
            });
        }
    } else {
        let gains = places.iter().map(|p| p.0).collect();
        lanes.push(Lane {
            fine: fine()?,
            ..Lane::new(gains, converter(), likely)?
        });
    }
    let mut frames = 0;
    loop {
        block.clear();
        let n = source.read(&mut block)?;
        if n == 0 {
            break;
        }
        frames += n as u64;
        for lane in &mut lanes {
            lane.write(&block)?;
        }
        progress.step(n as u64)?;
    }
    ensure!(frames > 0, "This file holds no audio");
    info.frames = Some(frames);
    let mut parts = vec![];
    for (i, lane) in lanes.into_iter().enumerate() {
        let name = places[i].1.map_or_else(|| (i + 1).to_string(), Into::into);
        parts.push(Part {
            channel: split.then_some(name),
            media: Arc::new(lane.finish()?),
        });
        progress.step(0)?;
    }
    Ok(Decoded { parts, info })
}

/// The name a file gives a track.
pub fn stem(path: &Path) -> String {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    stem.chars().filter(|c| !c.is_control()).take(80).collect()
}
/// A file as tracks at the start of the timeline.
pub fn tracks(
    path: &Path,
    layout: Layout,
    own: Rate,
    progress: &Progress,
) -> Result<(Vec<Track>, Decoded)> {
    let file = decode_for(path, layout, own, progress)?;
    let name = stem(path);
    let tracks = file.parts.iter().map(|p| {
        let name = match &p.channel {
            Some(c) => format!("{} {c}", name.chars().take(72).collect::<String>()),
            None => name.clone(),
        };
        let mut t = Track::whole(name, p.media.clone());
        t.lane.clips[0].brace = file.region();
        t
    });
    Ok((tracks.collect(), file))
}

/// Several pieces of audio on one track, one after another.
pub fn join(name: String, parts: &[Arc<Media>], progress: &Progress) -> Result<Track> {
    if let [one] = parts {
        return Ok(Track::whole(name, one.clone()));
    }
    let total: u64 = parts.iter().map(|m| m.frames).sum();
    ensure!(
        (1..=MAX_MEDIA).contains(&total),
        media::LONG
    );
    let mut t = create(name, |out| {
        let mut block = vec![0f32; 1 << 15];
        for m in parts {
            let mut reader = m.reader()?;
            for at in (0..m.frames).step_by(block.len() / 2) {
                let n = (m.frames - at).min(block.len() as u64 / 2) as usize;
                reader.read(at, &mut block[..n * 2])?;
                for x in &block[..n * 2] {
                    out.write_sample(*x)?;
                }
                progress.step(0)?;
            }
        }
        Ok(())
    })?;
    t.lane.has_appended_audio = true;
    if let Some(media) = Arc::get_mut(&mut t.media) {
        let mut at = 0;
        for m in parts {
            media.bring(m, (0, m.frames), at);
            at += m.frames;
        }
    }
    let mut at = 0;
    t.lane.clips = parts
        .iter()
        .map(|m| {
            let c = Clip {
                start: at,
                offset: at,
                len: m.frames,
                ..Clip::default()
            };
            at += m.frames;
            c
        })
        .collect();
    Ok(t)
}

/// The first seconds of a file, for listening before it is imported.
pub fn excerpt(path: &Path, seconds: u64) -> Result<Track> {
    ensure!(path.is_file(), "Not a regular audio file");
    let mut source = match open(path)? {
        Some(s) => s,
        None => Box::new(External::open(path, Rate::FILE)?) as Box<dyn Source>,
    };
    let info = source.info().clone();
    let mut left = seconds * u64::from(info.rate);
    let (mut data, mut block) = (vec![], vec![]);
    while left > 0 {
        block.clear();
        let n = (source.read(&mut block)? as u64).min(left);
        if n == 0 {
            break;
        }
        data.extend_from_slice(&block[..n as usize * info.channels]);
        left -= n;
    }
    drop(source);
    let frames = data.len() / info.channels;
    ensure!(frames > 0, "This file holds no audio");
    let short = Info {
        frames: Some(frames as u64),
        ..info
    };
    let source = Box::new(Memory(short, data, 0));
    let file = run(source, Layout::Mix, Rate::FILE, &Progress::default(), |_| {
        bail!("Unknown length")
    })?;
    Ok(Track::whole(stem(path), file.parts[0].media.clone()))
}
struct Memory(Info, Vec<f32>, usize);
impl Source for Memory {
    fn info(&self) -> &Info {
        &self.0
    }
    fn read(&mut self, out: &mut Vec<f32>) -> Result<usize> {
        let rest = &self.1[self.2..];
        let n = rest.len().min(BLOCK * self.0.channels);
        out.extend_from_slice(&rest[..n]);
        self.2 += n;
        Ok(n / self.0.channels)
    }
}
