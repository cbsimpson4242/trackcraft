// SPDX-License-Identifier: GPL-3.0-or-later
//! What a finished file holds: format, rate, depth, dither and the encoders.
//! Loudness and peaks are taken from the samples that were delivered.
use crate::lang::say;
use super::{super::*, aiff, flac, packed, tags::Tags, Progress, Stage};
use std::{fmt, io::Seek, io::SeekFrom, io::Write, process::Command, process::Stdio};
use trackcraft_native::{
    dsp::Meter,
    media::{DecodeSpec, Decoder, Encoder, FrameSource},
    util,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Wav,
    Flac,
    Mp3,
    Vorbis,
    Opus,
    /// Whole numbers only.
    Aiff,
    /// AIFF-C, for floating point.
    Aifc,
    /// Lossy and lossless coding in an MP4 file.
    Aac,
    Alac,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quality {
    Kbps(u32),
    /// The encoder's own variable bitrate scale.
    Vbr(u8),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dither {
    Off,
    /// Triangular noise of one step either way removes rounding distortion.
    Tpdf,
    /// The same, with its noise moved away from where hearing is keenest.
    Shaped,
}
impl Dither {
    pub const ALL: [Self; 3] = [Self::Off, Self::Tpdf, Self::Shaped];
    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Tpdf => "TPDF",
            Self::Shaped => "TPDF shaped",
        }
    }
}

pub const RATES: [u32; 6] = [44_100, 48_000, 88_200, 96_000, 176_400, 192_000];
use Quality::{Kbps, Vbr};
impl Format {
    pub const ALL: [Self; 9] = [
        Self::Wav,
        Self::Flac,
        Self::Mp3,
        Self::Vorbis,
        Self::Opus,
        Self::Aiff,
        Self::Aifc,
        Self::Aac,
        Self::Alac,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Wav => "WAV",
            Self::Flac => "FLAC",
            Self::Mp3 => "MP3",
            Self::Vorbis => "Ogg Vorbis",
            Self::Opus => "Opus",
            Self::Aiff => "AIFF",
            Self::Aifc => "AIFF-C",
            Self::Aac => "AAC",
            Self::Alac => "ALAC",
        }
    }
    pub fn extension(self) -> &'static str {
        match self {
            Self::Wav => "wav",
            Self::Flac => "flac",
            Self::Mp3 => "mp3",
            Self::Vorbis => "ogg",
            Self::Opus => "opus",
            Self::Aiff => "aiff",
            Self::Aifc => "aifc",
            Self::Aac | Self::Alac => "m4a",
        }
    }
    /// Rates the format itself can hold.
    pub fn rates(self) -> &'static [u32] {
        match self {
            Self::Mp3 => &RATES[..2],
            Self::Opus => &RATES[1..2],
            Self::Aac => &RATES[..4],
            _ => &RATES,
        }
    }
    /// Empty for lossy formats, which have a quality instead.
    pub fn depths(self) -> &'static [u16] {
        match self {
            Self::Wav | Self::Aiff => &[16, 24, 32],
            Self::Flac | Self::Alac => &[16, 24],
            Self::Aifc => &[32],
            _ => &[],
        }
    }
    pub fn qualities(self) -> &'static [Quality] {
        match self {
            Self::Mp3 => &[Kbps(128), Kbps(192), Kbps(256), Kbps(320), Vbr(2), Vbr(0)],
            Self::Vorbis => &[Vbr(3), Vbr(5), Vbr(6), Vbr(8), Vbr(10)],
            Self::Aac => packed::AAC,
            Self::Opus => &[Kbps(96), Kbps(128), Kbps(160), Kbps(192), Kbps(256)],
            _ => &[],
        }
    }
    pub fn quality_name(self, quality: Quality) -> String {
        match quality {
            Kbps(n) => format!("{n} kbps"),
            Vbr(n) if self == Self::Mp3 => format!("VBR V{n}"),
            Vbr(n) => format!("q{n}"),
        }
    }
    fn encoder(self) -> Option<&'static str> {
        match self {
            Self::Mp3 => Some("libmp3lame"),
            Self::Vorbis => Some("libvorbis"),
            Self::Opus => Some("libopus"),
            Self::Aac => Some("aac"),
            Self::Alac => Some("alac"),
            _ => None,
        }
    }
    pub fn lossy(self) -> bool {
        matches!(self, Self::Mp3 | Self::Vorbis | Self::Opus | Self::Aac)
    }
    /// Another program writes the file.
    pub fn packed(self) -> bool {
        self.encoder().is_some()
    }
}

/// The encoders of the installed FFmpeg, or why there are none.
#[derive(Debug)]
pub struct Codecs(Result<Vec<String>, String>);
impl Codecs {
    pub fn find() -> Self {
        Self::ask(util::which("ffmpeg").as_deref())
    }
    /// Look only when a format depends on the answer.
    pub(in crate::audio) fn needed(format: Format) -> Self {
        if format.packed() {
            Self::find()
        } else {
            Self(Ok(vec![]))
        }
    }
    /// A computer without FFmpeg.
    #[cfg(test)]
    pub fn unavailable() -> Self {
        Self::ask(None)
    }
    fn ask(program: Option<&Path>) -> Self {
        let Some(program) = program else {
            return Self(Err(say("needs FFmpeg, which is not installed").into()));
        };
        let result = Command::new(program)
            .args(["-nostdin", "-hide_banner", "-encoders"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output();
        Self(match result {
            Ok(o) if o.status.success() => Ok(String::from_utf8_lossy(&o.stdout)
                .lines()
                .filter_map(|l| l.split_whitespace().nth(1))
                .map(String::from)
                .collect()),
            _ => Err(say("needs FFmpeg, but the installed one does not run").into()),
        })
    }
    pub fn check(&self, format: Format) -> Result<()> {
        let Some(encoder) = format.encoder() else {
            return Ok(());
        };
        let name = format.name();
        match &self.0 {
            Ok(list) if list.iter().any(|e| e == encoder) => Ok(()),
            Ok(_) => bail!(
                "The installed FFmpeg has no {name} encoder ({encoder}). Choose WAV or FLAC, \
                 or install an FFmpeg with {encoder}",
                name,
                encoder),
            Err(why) => bail!("{name} {why}. Choose WAV or FLAC, or install FFmpeg", name, why),
        }
    }
}

// ------------------------------------------------------------- rounding

/// Rounds to integer steps. 1.0 is one step past the largest value, as in
/// every reader, so levels are the same before and after.
pub(super) struct Quantizer {
    scale: f64,
    dither: Dither,
    shape: &'static [f64],
    error: [[f64; 5]; 2],
    seed: u64,
    pub clipped: u64,
}
impl Quantizer {
    /// Files printed together take different seeds, so that their noise does
    /// not line up when they are summed.
    pub fn new(bits: u16, rate: u32, dither: Dither, seed: u64) -> Self {
        Self {
            scale: f64::from(1u32 << (bits - 1)),
            dither,
            // Lipshitz's five-tap curve is meant for 44.1 kHz and near it. Faster
            // rates have room above hearing for a plain second-order slope.
            shape: match dither {
                Dither::Shaped if rate <= 48_000 => &[2.033, -2.165, 1.959, -1.590, 0.6149],
                Dither::Shaped => &[2., -1.],
                _ => &[],
            },
            error: [[0.; 5]; 2],
            seed: 0x9e37_79b9_7f4a_7c15 ^ seed.wrapping_mul(0xd134_2543_de82_ef95),
            clipped: 0,
        }
    }
    /// Uniform in 0..1, from SplitMix64.
    fn random(&mut self) -> f64 {
        self.seed = self.seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.seed;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }
    /// Convert interleaved stereo.
    pub fn run(&mut self, pcm: &[f32], out: &mut Vec<i32>) {
        for (i, v) in pcm.iter().enumerate() {
            let past = &self.error[i % 2];
            let back: f64 = self.shape.iter().zip(past).map(|(c, e)| c * e).sum();
            let want = f64::from(*v) * self.scale - back;
            let noise = match self.dither {
                Dither::Off => 0.,
                _ => self.random() - self.random(),
            };
            let got = (want + noise).round();
            if !self.shape.is_empty() {
                let past = &mut self.error[i % 2];
                past.copy_within(..4, 1);
                past[0] = got - want;
            }
            self.clipped += u64::from(v.abs() > 1.);
            out.push(got.clamp(-self.scale, self.scale - 1.) as i32);
        }
    }
}

// ----------------------------------------------------------------- files

/// WAV that turns into RF64 past 4 GiB, using the space held by `JUNK`.
struct Wav<W: Write + Seek> {
    out: W,
    frame: u32,
    bytes: u64,
    /// Chunks to follow the audio.
    more: Vec<u8>,
}
impl<W: Write + Seek> Wav<W> {
    fn new(mut out: W, rate: u32, bits: u16) -> Result<Self> {
        let frame = u32::from(bits / 8) * 2;
        let mut h = b"RIFF\0\0\0\0WAVEJUNK\x1c\0\0\0".to_vec();
        h.extend([0; 28]);
        h.extend(b"fmt \x10\0\0\0");
        h.extend(if bits == 32 { 3u16 } else { 1 }.to_le_bytes());
        h.extend(2u16.to_le_bytes());
        h.extend(rate.to_le_bytes());
        h.extend((rate * frame).to_le_bytes());
        h.extend((frame as u16).to_le_bytes());
        h.extend(bits.to_le_bytes());
        h.extend(b"data\0\0\0\0");
        out.write_all(&h)?;
        Ok(Self {
            out,
            frame,
            bytes: 0,
            more: vec![],
        })
    }
    fn write(&mut self, raw: &[u8]) -> Result<()> {
        self.out.write_all(raw)?;
        self.bytes += raw.len() as u64;
        Ok(())
    }
    fn finish(mut self) -> Result<W> {
        self.out.write_all(&self.more)?;
        let riff = self.bytes + 72 + self.more.len() as u64;
        let mut patch = |at: u64, bytes: &[u8]| -> Result<()> {
            self.out.seek(SeekFrom::Start(at))?;
            Ok(self.out.write_all(bytes)?)
        };
        if let (Ok(riff), Ok(data)) = (u32::try_from(riff), u32::try_from(self.bytes)) {
            patch(4, &riff.to_le_bytes())?;
            patch(76, &data.to_le_bytes())?;
        } else {
            patch(0, b"RF64\xff\xff\xff\xff")?;
            patch(12, b"ds64")?;
            patch(20, &riff.to_le_bytes())?;
            patch(28, &self.bytes.to_le_bytes())?;
            patch(36, &(self.bytes / u64::from(self.frame)).to_le_bytes())?;
            patch(76, &[0xff; 4])?;
        }
        self.out.flush()?;
        Ok(self.out)
    }
}

type Out = BufWriter<File>;
enum Sink {
    /// Measure only.
    None,
    Wav(Wav<Out>),
    Aiff(aiff::Writer<Out>),
    Flac(Box<flac::Writer<Out>>),
    Codec {
        encoder: Encoder,
        path: PathBuf,
        log: tempfile::NamedTempFile,
    },
}
/// The fixed part of a delivery, shared by a master and its stems.
#[derive(Clone, Copy, Debug)]
pub struct Spec {
    pub format: Format,
    pub rate: u32,
    /// Ignored by lossy formats.
    pub bits: u16,
    pub dither: Dither,
    /// Ignored by lossless formats.
    pub quality: Quality,
}
impl Default for Spec {
    fn default() -> Self {
        Self {
            format: Format::Wav,
            rate: Rate::FILE.hz(),
            bits: 32,
            dither: Dither::Off,
            quality: Kbps(320),
        }
    }
}
impl Spec {
    /// Refuse what the format cannot hold instead of changing it quietly.
    pub fn check(&self) -> Result<()> {
        let f = self.format;
        ensure!(
            f.rates().contains(&self.rate),
            "{what} cannot hold {with} kHz",
            what = f.name(),
            with = f64::from(self.rate) / 1000.
        );
        if f.lossy() {
            ensure!(
                f.qualities().contains(&self.quality),
                "Unsupported {what} quality",
                what = f.name()
            );
        } else {
            ensure!(
                f.depths().contains(&self.bits),
                "{what} cannot hold {bits} bits",
                what = f.name(),
                bits = self.bits
            );
        }
        Ok(())
    }
    /// True when samples leave as floating point.
    pub fn float(&self) -> bool {
        self.format.lossy() || self.bits == 32 && self.format != Format::Aiff
    }
    /// "24-bit", or "32-bit float" where the other kind exists as well.
    pub fn depth_name(&self) -> String {
        match self.bits == 32 && self.float() {
            true => told!("{bits}-bit float", bits = self.bits),
            false => told!("{bits}-bit", bits = self.bits),
        }
    }
}
impl fmt::Display for Spec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ", self.format.name())?;
        if self.format.lossy() {
            write!(f, "{}", self.format.quality_name(self.quality))?;
        } else {
            f.write_str(&told!("{bits}-bit", bits = self.bits))?;
        }
        f.write_str(&crate::lang::decimal(format!(" {} kHz", f64::from(self.rate) / 1000.)))
    }
}
crate::shows!(Spec, true);

/// What the finished file measures.
#[derive(Debug, Clone, Copy)]
pub struct Level {
    pub integrated: f64,
    pub peak: f64,
    pub range: f64,
    /// Samples beyond full scale: cut off in PCM, only counted otherwise.
    pub clipped: u64,
    pub frames: u64,
}
pub(super) fn level(m: &mut Meter, frames: u64) -> Level {
    // Drain the intersample peak interpolator at the final sample.
    m.push(&[0.; 24]);
    let r = m.result();
    Level {
        integrated: r.integrated,
        peak: r.true_peak_db.unwrap_or(r.peak_db),
        range: r.range,
        clipped: r.clipped,
        frames,
    }
}

/// One file, from finished floating-point samples to its measurements.
pub struct Printer {
    spec: Spec,
    sink: Sink,
    round: Quantizer,
    meter: Meter,
    ints: Vec<i32>,
    raw: Vec<u8>,
    frames: u64,
}
impl Printer {
    /// Write to a file that already exists and belongs to this export.
    pub fn new(path: Option<&Path>, spec: Spec, seed: u64) -> Result<Self> {
        Self::tagged(path, spec, seed, &Tags::default())
    }
    /// The same with what the file says about itself.
    pub fn tagged(path: Option<&Path>, spec: Spec, seed: u64, tags: &Tags) -> Result<Self> {
        spec.check()?;
        let open = |path: &Path| -> Result<Out> {
            let file = File::options()
                .write(true)
                .create(true)
                .truncate(true)
                .open(path)?;
            Ok(BufWriter::with_capacity(1 << 17, file))
        };
        let sink = match (path, spec.format) {
            (None, f) => {
                ensure!(!f.packed(), "Measuring {what} needs a file", what = f.name());
                Sink::None
            }
            (Some(p), Format::Wav) => Sink::Wav(Wav {
                more: tags.wav(),
                ..Wav::new(open(p)?, spec.rate, spec.bits)?
            }),
            (Some(p), Format::Aiff | Format::Aifc) => {
                let float = spec.float();
                let mut aiff = aiff::Writer::new(open(p)?, spec.rate, spec.bits, float)?;
                aiff.more = tags.aiff();
                Sink::Aiff(aiff)
            }
            (Some(p), Format::Flac) => {
                let more = match tags.is_empty() {
                    true => vec![],
                    false => tags.comments(),
                };
                let flac = flac::Writer::tagged(open(p)?, spec.rate, spec.bits, more)?;
                Sink::Flac(Box::new(flac))
            }
            (Some(p), f) => {
                let log = tempfile::NamedTempFile::new()?;
                // Only the extension picks the container. The path itself is
                // passed whole, behind FFmpeg's `file:` prefix.
                let kind = PathBuf::from("out").with_extension(f.extension());
                let options = packed::options(&spec, tags);
                let to = Some(log.path().to_owned());
                Sink::Codec {
                    encoder: Encoder::start(&kind, p, spec.rate, 2, &options, to)?,
                    path: p.to_owned(),
                    log,
                }
            }
        };
        Ok(Self {
            round: Quantizer::new(
                if spec.float() { 24 } else { spec.bits },
                spec.rate,
                spec.dither,
                seed,
            ),
            meter: Meter::new(spec.rate, 2, true),
            spec,
            sink,
            ints: vec![],
            raw: vec![],
            frames: 0,
        })
    }
    pub fn write(&mut self, pcm: &[f32]) -> Result<()> {
        ensure!(pcm.iter().all(|x| x.is_finite()), "Invalid mix sample");
        self.frames += pcm.len() as u64 / 2;
        self.raw.clear();
        if self.spec.float() {
            match &mut self.sink {
                // Lossy files are measured once they are complete.
                Sink::Codec { encoder, .. } => return Ok(encoder.write(pcm)?),
                Sink::Wav(wav) => {
                    self.raw.extend(pcm.iter().flat_map(|x| x.to_le_bytes()));
                    wav.write(&self.raw)?;
                }
                Sink::Aiff(aiff) => aiff.floats(pcm)?,
                _ => {}
            }
            self.meter.push(pcm);
            return Ok(());
        }
        self.ints.clear();
        self.round.run(pcm, &mut self.ints);
        match &mut self.sink {
            Sink::Wav(wav) => {
                flac::pack(&self.ints, self.spec.bits, &mut self.raw);
                wav.write(&self.raw)?;
            }
            Sink::Flac(flac) => flac.write(&self.ints)?,
            Sink::Aiff(aiff) => aiff.ints(&self.ints)?,
            Sink::Codec { encoder, .. } => {
                // Every step is a number that floating point has.
                let step = 1. / self.round.scale as f32;
                let pcm: Vec<f32> = self.ints.iter().map(|v| *v as f32 * step).collect();
                encoder.write(&pcm)?;
            }
            _ => {}
        }
        let step = 1. / self.round.scale as f32;
        let mut block = [0f32; 512];
        for part in self.ints.chunks(block.len()) {
            for (x, v) in block.iter_mut().zip(part) {
                *x = *v as f32 * step;
            }
            self.meter.push(&block[..part.len()]);
        }
        Ok(())
    }
    pub fn finish(mut self, progress: &Progress) -> Result<Level> {
        match self.sink {
            Sink::None => {}
            Sink::Wav(wav) => sync(wav.finish()?)?,
            Sink::Flac(flac) => sync(flac.finish()?)?,
            Sink::Aiff(aiff) => sync(aiff.finish()?)?,
            Sink::Codec { encoder, path, log } => {
                encoder.finish()?;
                drop(log);
                File::open(&path)?.sync_all()?;
                let mut level = measure(&path, self.spec, self.frames, progress)?;
                if !self.spec.float() {
                    level.clipped = self.round.clipped;
                }
                return Ok(level);
            }
        }
        let mut level = level(&mut self.meter, self.frames);
        if !self.spec.float() {
            level.clipped = self.round.clipped;
        }
        Ok(level)
    }
}
fn sync(out: Out) -> Result<()> {
    out.into_inner()
        .map_err(|e| anyhow!("Could not finish the file: {e}", e = e.error()))?
        .sync_all()?;
    Ok(())
}
/// Decode a lossy file to learn what listeners get. Coding moves peaks.
fn measure(path: &Path, spec: Spec, frames: u64, progress: &Progress) -> Result<Level> {
    let mut decoder = Decoder::start(DecodeSpec {
        path,
        seek: 0.,
        duration: None,
        channels: 2,
        out_rate: None,
        rubberband: None,
        log: None,
    })?;
    let mut meter = Meter::new(spec.rate, 2, true);
    let mut block = [0f32; 8192];
    let mut heard = 0;
    loop {
        let n = decoder.read(&mut block)?;
        if n == 0 {
            break;
        }
        meter.push(&block[..n * 2]);
        heard += n as u64;
        progress.step(Stage::Check, heard, frames)?;
    }
    decoder.finish()?;
    ensure!(
        heard.abs_diff(frames) <= u64::from(spec.rate) / 10,
        "The {format} encoder returned {heard} frames instead of {frames}",
        format = spec.format.name(),
        heard,
        frames
    );
    Ok(level(&mut meter, frames))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::f64::consts::TAU;

    /// The installed encoders, or a note that this test cannot run.
    pub fn codecs(format: Format) -> bool {
        match Codecs::find().check(format) {
            Ok(()) => true,
            Err(e) => {
                eprintln!("SKIPPED: {e}");
                false
            }
        }
    }
    fn round(bits: u16, rate: u32, dither: Dither, pcm: &[f32]) -> Vec<i32> {
        let mut out = vec![];
        Quantizer::new(bits, rate, dither, 0).run(pcm, &mut out);
        out
    }
    fn errors(bits: u16, rate: u32, dither: Dither, pcm: &[f32]) -> Vec<f64> {
        let scale = f64::from(1u32 << (bits - 1));
        let out = round(bits, rate, dither, pcm);
        out.iter()
            .zip(pcm)
            .map(|(y, x)| f64::from(*y) - f64::from(*x) * scale)
            .collect()
    }
    /// Mean power of a stream between two frequencies, per hertz.
    fn density(x: &[f64], rate: u32, low: f64, high: f64) -> f64 {
        const N: usize = 512;
        let bin = f64::from(rate) / N as f64;
        let bins = (low / bin).ceil() as usize..=(high / bin) as usize;
        let count = bins.clone().count() * (x.len() / N);
        let mut sum = 0.;
        for part in x.chunks_exact(N) {
            for k in bins.clone() {
                let (mut re, mut im) = (0., 0.);
                for (i, v) in part.iter().enumerate() {
                    let w = 0.5 - 0.5 * (TAU * i as f64 / N as f64).cos();
                    let (s, c) = (TAU * (k * i % N) as f64 / N as f64).sin_cos();
                    re += v * w * c;
                    im += v * w * s;
                }
                sum += re * re + im * im;
            }
        }
        sum / count as f64
    }

    #[test]
    fn undithered_rounding_is_exact_and_clips_cleanly() {
        for bits in [16, 24] {
            let top = (1i32 << (bits - 1)) - 1;
            let step = 1. / (1u32 << (bits - 1)) as f32;
            let pcm = [0., step, -step, 0.5, -1., 1., 1.5, -1.5];
            let half = (top + 1) / 2;
            let want = [0, 1, -1, half, -top - 1, top, top, -top - 1];
            assert_eq!(round(bits, 48_000, Dither::Off, &pcm), want);
            let mut q = Quantizer::new(bits, 48_000, Dither::Shaped, 0);
            q.run(&pcm, &mut vec![]);
            assert_eq!(q.clipped, 2);
        }
    }

    #[test]
    fn dither_noise_is_triangular_and_does_not_follow_the_signal() {
        for bits in [16, 24] {
            let step = 1. / f64::from(1u32 << (bits - 1));
            // Rounding alone would make the error of a steady value constant.
            for offset in [0., 0.25, 0.5, 0.8] {
                let pcm = vec![(offset * step) as f32; 400_000];
                let e = errors(bits, 48_000, Dither::Tpdf, &pcm);
                let n = e.len() as f64;
                let mean = e.iter().sum::<f64>() / n;
                let power = e.iter().map(|v| v * v).sum::<f64>() / n;
                assert!(mean.abs() < 0.01, "{bits} {offset} mean {mean}");
                // 1/12 from rounding and 1/6 from the dither.
                assert!((power - 0.25).abs() < 0.005, "{bits} {offset} {power}");
                assert!(e.iter().all(|v| v.abs() <= 1.5));
                let next = e.windows(2).map(|w| w[0] * w[1]).sum::<f64>() / n;
                assert!(next.abs() < 0.005, "noise repeats: {next}");
            }
            // A tone smaller than one step survives only with dither.
            let tone: Vec<f32> = (0..200_000)
                .map(|i| (0.4 * step * (TAU * 0.01 * (i / 2) as f64).sin()) as f32)
                .collect();
            assert!(round(bits, 48_000, Dither::Off, &tone)
                .iter()
                .all(|v| *v == 0));
            let out = round(bits, 48_000, Dither::Tpdf, &tone);
            let hear: f64 = out
                .iter()
                .enumerate()
                .map(|(i, v)| f64::from(*v) * (TAU * 0.01 * (i / 2) as f64).sin())
                .sum();
            assert!((hear * 2. / out.len() as f64 - 0.4).abs() < 0.02);
        }
        let quiet = vec![0f32; 1000];
        let mut other = vec![];
        Quantizer::new(16, 48_000, Dither::Tpdf, 1).run(&quiet, &mut other);
        assert_ne!(round(16, 48_000, Dither::Tpdf, &quiet), other);
        assert_eq!(
            round(16, 48_000, Dither::Tpdf, &quiet),
            round(16, 48_000, Dither::Tpdf, &quiet)
        );
    }

    #[test]
    fn shaping_moves_noise_out_of_the_sensitive_band() {
        for (rate, worst) in [
            (44_100, 0.1),
            (48_000, 0.1),
            (96_000, 0.02),
            (192_000, 0.002),
        ] {
            let pcm: Vec<f32> = (0..200_000)
                .map(|i| (0.3 * (TAU * 0.0123 * (i / 2) as f64).sin()) as f32)
                .collect();
            let left = |d| -> Vec<f64> {
                let e = errors(16, rate, d, &pcm);
                e.into_iter().step_by(2).collect()
            };
            let (flat, shaped) = (left(Dither::Tpdf), left(Dither::Shaped));
            // At least 10 dB less from 2 to 5 kHz, and far less at high rates.
            let ratio =
                density(&shaped, rate, 2_000., 5_000.) / density(&flat, rate, 2_000., 5_000.);
            assert!(ratio < worst, "{rate}: {ratio}");
            // The total grows, but stays bounded and centred on the signal.
            let power = |e: &[f64]| e.iter().map(|v| v * v).sum::<f64>() / e.len() as f64;
            let growth = power(&shaped) / power(&flat);
            assert!((1.0..25.).contains(&growth), "{rate}: {growth}");
            let mean = shaped.iter().sum::<f64>() / shaped.len() as f64;
            assert!(mean.abs() < 0.02, "{rate}: {mean}");
        }
    }

    #[test]
    fn formats_refuse_what_they_cannot_hold() {
        let ok = |format, rate, bits, quality| {
            Spec {
                format,
                rate,
                bits,
                quality,
                ..Spec::default()
            }
            .check()
            .is_ok()
        };
        for rate in RATES {
            assert!(ok(Format::Wav, rate, 32, Kbps(1)));
            assert!(ok(Format::Flac, rate, 24, Kbps(1)));
            assert!(ok(Format::Vorbis, rate, 32, Vbr(6)));
            assert_eq!(ok(Format::Mp3, rate, 32, Kbps(320)), rate <= 48_000);
            assert_eq!(ok(Format::Opus, rate, 32, Kbps(160)), rate == 48_000);
        }
        assert!(!ok(Format::Wav, 22_050, 16, Kbps(1)));
        assert!(!ok(Format::Flac, 48_000, 32, Kbps(1)));
        assert!(!ok(Format::Wav, 48_000, 20, Kbps(1)));
        assert!(!ok(Format::Opus, 48_000, 16, Kbps(9_999)));
    }

    #[test]
    fn missing_encoders_are_explained() -> Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let none = Codecs::ask(None);
        let text = none.check(Format::Mp3).unwrap_err().to_string();
        assert!(text.contains("MP3 needs FFmpeg") && text.contains("WAV or FLAC"));
        assert!(none.check(Format::Wav).is_ok() && none.check(Format::Flac).is_ok());
        // An FFmpeg built without Opus, and one that cannot start.
        let dir = tempfile::tempdir()?;
        let tool = |name: &str, body: &str| -> Result<PathBuf> {
            let path = dir.path().join(name);
            let text = format!("#!/bin/sh\n{body}\n");
            crate::audio::tests::write_program(&path, text.as_bytes())?;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700))?;
            Ok(path)
        };
        let small = tool(
            "small",
            "echo ' A....D libmp3lame  MP3'; echo ' A..X.D opus  Opus'",
        )?;
        let small = Codecs::ask(Some(&small));
        assert!(small.check(Format::Mp3).is_ok());
        let text = small.check(Format::Opus).unwrap_err().to_string();
        assert!(text.contains("no Opus encoder (libopus)"), "{text}");
        let broken = Codecs::ask(Some(&tool("broken", "exit 1")?));
        let text = broken.check(Format::Vorbis).unwrap_err().to_string();
        assert!(text.contains("does not run"), "{text}");
        Ok(())
    }

    #[test]
    fn wav_headers_hold_every_rate_depth_and_length() -> Result<()> {
        use std::io::Cursor;
        for rate in RATES {
            for bits in [16u16, 24, 32] {
                let mut wav = Wav::new(Cursor::new(vec![]), rate, bits)?;
                wav.write(&vec![0; usize::from(bits / 4) * 9])?;
                let bytes = wav.finish()?.into_inner();
                let reader = hound::WavReader::new(&bytes[..])?;
                let spec = reader.spec();
                assert_eq!((spec.sample_rate, spec.bits_per_sample), (rate, bits));
                assert_eq!((spec.channels, reader.duration()), (2, 9));
            }
        }
        // Past 4 GiB, without writing them.
        let mut wav = Wav::new(Cursor::new(vec![]), 192_000, 32)?;
        wav.bytes = 6 << 30;
        let bytes = wav.finish()?.into_inner();
        assert_eq!(&bytes[..4], b"RF64");
        assert_eq!(&bytes[12..20], b"ds64\x1c\0\0\0");
        let long = |at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap());
        assert_eq!((long(20), long(28)), ((6 << 30) + 72, 6 << 30));
        assert_eq!(long(36), (6 << 30) / 8);
        assert_eq!(&bytes[72..80], b"data\xff\xff\xff\xff");
        Ok(())
    }

    #[test]
    fn levels_come_from_the_rounded_samples() -> Result<()> {
        // Far below one 16-bit step: silent without dither, noise with it.
        let pcm = vec![1e-6f32; 48_000 * 4];
        let read = |bits, dither| -> Result<Level> {
            let spec = Spec {
                bits,
                dither,
                ..Spec::default()
            };
            let mut p = Printer::new(None, spec, 0)?;
            p.write(&pcm)?;
            p.finish(&Progress::default())
        };
        assert!(read(32, Dither::Off)?.peak.is_finite());
        assert_eq!(read(16, Dither::Off)?.peak, f64::NEG_INFINITY);
        let noise = read(16, Dither::Tpdf)?.peak;
        assert!((-92. ..-80.).contains(&noise), "{noise}");
        let deep = read(24, Dither::Tpdf)?.peak;
        assert!((-125. ..-115.).contains(&deep), "{deep}");
        Ok(())
    }
}
