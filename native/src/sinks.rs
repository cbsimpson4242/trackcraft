// SPDX-License-Identifier: GPL-3.0-or-later
//! Audio outputs: native WAV/RF64 writer, FFmpeg encoders, raw stdout and the
//! null sink used for analysis passes.

use crate::bail;
use crate::dsp::Dither;
use crate::media::{EncodeOptions, Encoder};
use crate::util::{PendingFile, Result};
use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

pub trait Sink {
    fn write(&mut self, interleaved: &[f32]) -> Result<()>;
    fn finish(self: Box<Self>) -> Result<()>;
}

pub struct NullSink;

impl Sink for NullSink {
    fn write(&mut self, _: &[f32]) -> Result<()> {
        Ok(())
    }
    fn finish(self: Box<Self>) -> Result<()> {
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SampleFormat {
    S16,
    S24,
    F32,
}

impl SampleFormat {
    pub fn parse(s: &str) -> Result<SampleFormat> {
        Ok(match s {
            "16" => SampleFormat::S16,
            "24" => SampleFormat::S24,
            "32f" | "32" | "float" | "f32" => SampleFormat::F32,
            _ => bail!("--bits must be 16, 24 or 32f"),
        })
    }
    pub fn bytes(self) -> usize {
        match self {
            SampleFormat::S16 => 2,
            SampleFormat::S24 => 3,
            SampleFormat::F32 => 4,
        }
    }
}

/// Streaming WAV writer. Headers are patched at the end; files above 4 GiB
/// become RF64 (the JUNK chunk reserved up front is turned into ds64).
pub struct WavWriter<W: Write + Seek> {
    w: W,
    fmt: SampleFormat,
    ch: usize,
    data_bytes: u64,
    dither: Dither,
    buf: Vec<u8>,
}

impl<W: Write + Seek> WavWriter<W> {
    pub fn new(mut w: W, rate: u32, ch: usize, fmt: SampleFormat) -> Result<Self> {
        let bps = fmt.bytes() as u32;
        let mut h = Vec::with_capacity(80);
        h.extend_from_slice(b"RIFF");
        h.extend_from_slice(&0u32.to_le_bytes());
        h.extend_from_slice(b"WAVE");
        h.extend_from_slice(b"JUNK");
        h.extend_from_slice(&28u32.to_le_bytes());
        h.extend_from_slice(&[0u8; 28]);
        h.extend_from_slice(b"fmt ");
        h.extend_from_slice(&16u32.to_le_bytes());
        h.extend_from_slice(&(if fmt == SampleFormat::F32 { 3u16 } else { 1u16 }).to_le_bytes());
        h.extend_from_slice(&(ch as u16).to_le_bytes());
        h.extend_from_slice(&rate.to_le_bytes());
        h.extend_from_slice(&(rate * ch as u32 * bps).to_le_bytes());
        h.extend_from_slice(&((ch as u32 * bps) as u16).to_le_bytes());
        h.extend_from_slice(&((bps * 8) as u16).to_le_bytes());
        h.extend_from_slice(b"data");
        h.extend_from_slice(&0u32.to_le_bytes());
        w.write_all(&h)?;
        Ok(WavWriter { w, fmt, ch, data_bytes: 0, dither: Dither::new(), buf: Vec::new() })
    }

    pub fn write(&mut self, x: &[f32]) -> Result<()> {
        self.buf.clear();
        match self.fmt {
            SampleFormat::F32 => {
                for v in x {
                    self.buf.extend_from_slice(&v.to_le_bytes());
                }
            }
            SampleFormat::S16 => {
                for v in x {
                    let s = (*v as f64 * 32767.0 + self.dither.tpdf()).round().clamp(-32768.0, 32767.0) as i16;
                    self.buf.extend_from_slice(&s.to_le_bytes());
                }
            }
            SampleFormat::S24 => {
                for v in x {
                    let s = (*v as f64 * 8388607.0).round().clamp(-8388608.0, 8388607.0) as i32;
                    self.buf.extend_from_slice(&s.to_le_bytes()[..3]);
                }
            }
        }
        self.w.write_all(&self.buf)?;
        self.data_bytes += self.buf.len() as u64;
        Ok(())
    }

    pub fn finish(mut self) -> Result<W> {
        let _ = self.ch;
        let riff = self.data_bytes + 72;
        if self.data_bytes > u32::MAX as u64 - 100 {
            self.w.seek(SeekFrom::Start(0))?;
            self.w.write_all(b"RF64")?;
            self.w.write_all(&u32::MAX.to_le_bytes())?;
            self.w.seek(SeekFrom::Start(12))?;
            self.w.write_all(b"ds64")?;
            self.w.write_all(&28u32.to_le_bytes())?;
            self.w.write_all(&riff.to_le_bytes())?;
            self.w.write_all(&self.data_bytes.to_le_bytes())?;
            let frames = self.data_bytes / (self.ch * self.fmt.bytes()) as u64;
            self.w.write_all(&frames.to_le_bytes())?;
            self.w.write_all(&0u32.to_le_bytes())?;
            self.w.seek(SeekFrom::Start(76))?;
            self.w.write_all(&u32::MAX.to_le_bytes())?;
        } else {
            self.w.seek(SeekFrom::Start(4))?;
            self.w.write_all(&(riff as u32).to_le_bytes())?;
            self.w.seek(SeekFrom::Start(76))?;
            self.w.write_all(&(self.data_bytes as u32).to_le_bytes())?;
        }
        self.w.flush()?;
        Ok(self.w)
    }
}

pub struct WavSink {
    writer: Option<WavWriter<BufWriter<File>>>,
    pending: PendingFile,
}

impl Sink for WavSink {
    fn write(&mut self, x: &[f32]) -> Result<()> {
        self.writer.as_mut().expect("open").write(x)
    }
    fn finish(mut self: Box<Self>) -> Result<()> {
        let w = self.writer.take().expect("open").finish()?;
        w.into_inner().map_err(|e| crate::util::Error(format!("write failed: {e}")))?.sync_all()?;
        self.pending.commit()
    }
}

pub struct EncoderSink {
    enc: Option<Encoder>,
    pending: PendingFile,
}

impl Sink for EncoderSink {
    fn write(&mut self, x: &[f32]) -> Result<()> {
        self.enc.as_mut().expect("open").write(x)
    }
    fn finish(mut self: Box<Self>) -> Result<()> {
        self.enc.take().expect("open").finish()?;
        self.pending.commit()
    }
}

pub struct RawStdout {
    out: BufWriter<std::io::Stdout>,
    buf: Vec<u8>,
}

impl Sink for RawStdout {
    fn write(&mut self, x: &[f32]) -> Result<()> {
        self.buf.clear();
        for v in x {
            self.buf.extend_from_slice(&v.to_le_bytes());
        }
        self.out.write_all(&self.buf)?;
        Ok(())
    }
    fn finish(mut self: Box<Self>) -> Result<()> {
        self.out.flush()?;
        Ok(())
    }
}

pub struct OutputSpec {
    pub fmt: SampleFormat,
    pub encode: EncodeOptions,
    pub overwrite: bool,
    pub log_dir: Option<PathBuf>,
}

pub fn is_wav(path: &Path) -> bool {
    matches!(path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref(), Some("wav") | Some("wave") | Some("rf64"))
}

/// Open an output by file extension. `-` streams raw f32le to stdout.
pub fn open_output(path: &Path, rate: u32, ch: usize, spec: &OutputSpec) -> Result<Box<dyn Sink>> {
    if path.as_os_str() == "-" {
        return Ok(Box::new(RawStdout { out: BufWriter::with_capacity(1 << 16, std::io::stdout()), buf: Vec::new() }));
    }
    let pending = PendingFile::new(path, spec.overwrite)?;
    if is_wav(path) {
        let f = File::create(&pending.tmp)?;
        let writer = WavWriter::new(BufWriter::with_capacity(1 << 20, f), rate, ch, spec.fmt)?;
        return Ok(Box::new(WavSink { writer: Some(writer), pending }));
    }
    crate::media::container_for(path)?;
    let log = spec.log_dir.as_ref().map(|d| d.join(format!("encode-{}.log", path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())));
    let mut enc_opts = spec.encode.clone();
    enc_opts.bits = match spec.fmt {
        SampleFormat::S16 => 16,
        _ => 24,
    };
    let enc = Encoder::start(path, &pending.tmp, rate, ch, &enc_opts, log)?;
    Ok(Box::new(EncoderSink { enc: Some(enc), pending }))
}
