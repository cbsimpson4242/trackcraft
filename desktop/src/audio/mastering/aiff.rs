// SPDX-License-Identifier: GPL-3.0-or-later
//! AIFF files: big-endian integers of 16, 24 and 32 bits, and AIFF-C for
//! floating point, which the older kind has no way to name.
//!
//! Sizes are known at the end only, so they are written twice, like those of a
//! WAV file. An exported mix has no loop points, and neither kind of file gets
//! any here.
use super::*;
use std::io::SeekFrom;

/// Bytes a chunk may count to in 32 bits, with room for all that is not audio.
const MOST: u64 = u32::MAX as u64 - 1024;

/// A sample rate as the 80-bit number that the format wants.
fn extended(rate: u32) -> [u8; 10] {
    let top = 31 - rate.max(1).leading_zeros();
    let mut out = [0; 10];
    out[..2].copy_from_slice(&(16_383 + top as u16).to_be_bytes());
    let mantissa = u64::from(rate) << (63 - top);
    out[2..].copy_from_slice(&mantissa.to_be_bytes());
    out
}

pub(super) struct Writer<W: Write + Seek> {
    out: W,
    /// Bytes of one frame, and of all samples so far.
    frame: u64,
    bytes: u64,
    /// Where the count of frames stands, and the size of the audio.
    count: u64,
    data: u64,
    raw: Vec<u8>,
    /// Chunks to follow the audio.
    pub more: Vec<u8>,
}
impl<W: Write + Seek> Writer<W> {
    pub fn new(mut out: W, rate: u32, bits: u16, float: bool) -> Result<Self> {
        let mut h = b"FORM\0\0\0\0".to_vec();
        h.extend(if float { b"AIFC" } else { b"AIFF" });
        let name = b"32-bit floating point";
        // One byte says how long the name is, and the whole is even.
        let kind = if float { 4 + 1 + name.len() as u32 } else { 0 };
        if float {
            // The day the format was settled. No other version exists.
            h.extend(b"FVER\0\0\0\x04\xa2\x80\x51\x40");
        }
        h.extend(b"COMM");
        h.extend((18 + kind).to_be_bytes());
        h.extend(2u16.to_be_bytes());
        let count = h.len() as u64;
        h.extend([0; 4]);
        h.extend(bits.to_be_bytes());
        h.extend(extended(rate));
        if float {
            h.extend(b"fl32");
            h.push(name.len() as u8);
            h.extend(name);
        }
        h.extend(b"SSND");
        let data = h.len() as u64;
        // Its size, and how far the audio is shifted against blocks of a disk.
        h.extend([0; 12]);
        debug_assert!(h.len().is_multiple_of(2));
        out.write_all(&h)?;
        Ok(Self {
            out,
            frame: u64::from(bits / 8) * 2,
            bytes: 0,
            count,
            data,
            raw: vec![],
            more: vec![],
        })
    }
    fn put(&mut self) -> Result<()> {
        self.bytes += self.raw.len() as u64;
        ensure!(
            self.bytes <= MOST,
            "An AIFF file holds up to 4 GB. Choose WAV or FLAC for one this long"
        );
        Ok(self.out.write_all(&self.raw)?)
    }
    /// Whole numbers of `bits` as they come from the quantizer.
    pub fn ints(&mut self, pcm: &[i32]) -> Result<()> {
        let size = self.frame as usize / 2;
        self.raw.clear();
        for v in pcm {
            self.raw
                .extend(&(v << (32 - size * 8)).to_be_bytes()[..size]);
        }
        self.put()
    }
    pub fn floats(&mut self, pcm: &[f32]) -> Result<()> {
        self.raw.clear();
        self.raw.extend(pcm.iter().flat_map(|x| x.to_be_bytes()));
        self.put()
    }
    pub fn finish(mut self) -> Result<W> {
        // Stereo frames have an even length at any depth.
        self.out.write_all(&self.more)?;
        let form = self.data + 12 + self.bytes - 8 + self.more.len() as u64;
        let frames = self.bytes / self.frame;
        for (at, v) in [(4, form), (self.count, frames), (self.data, self.bytes + 8)] {
            self.out.seek(SeekFrom::Start(at))?;
            self.out.write_all(&(v as u32).to_be_bytes())?;
        }
        self.out.flush()?;
        Ok(self.out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::BTreeMap, fs, io::Cursor};

    /// Chunks of a file by name, read by the letter of the format.
    fn chunks(raw: &[u8]) -> (String, BTreeMap<String, Vec<u8>>) {
        let word = |at: usize| u32::from_be_bytes(raw[at..at + 4].try_into().unwrap()) as usize;
        let name = |at: usize| String::from_utf8(raw[at..at + 4].to_vec()).unwrap();
        assert_eq!((name(0).as_str(), word(4)), ("FORM", raw.len() - 8));
        let mut out = BTreeMap::new();
        let mut at = 12;
        while at < raw.len() {
            let len = word(at + 4);
            out.insert(name(at), raw[at + 8..at + 8 + len].to_vec());
            at += 8 + len + len % 2;
        }
        assert_eq!(at, raw.len());
        (name(8), out)
    }

    #[test]
    fn rates_are_the_numbers_other_programs_write() {
        // As in the headers of files from elsewhere.
        assert_eq!(extended(44_100), [0x40, 0x0e, 0xac, 0x44, 0, 0, 0, 0, 0, 0]);
        assert_eq!(extended(48_000), [0x40, 0x0e, 0xbb, 0x80, 0, 0, 0, 0, 0, 0]);
        assert_eq!(
            extended(192_000),
            [0x40, 0x10, 0xbb, 0x80, 0, 0, 0, 0, 0, 0]
        );
    }

    #[test]
    fn chunks_say_what_is_in_them() -> Result<()> {
        for (bits, float) in [(16, false), (24, false), (32, false), (32, true)] {
            let mut w = Writer::new(Cursor::new(vec![]), 48_000, bits, float)?;
            if float {
                w.floats(&[0.5, -0.25, 1.5, 0.])?;
            } else {
                w.ints(&[1, -1, 2, -2])?;
            }
            let raw = w.finish()?.into_inner();
            let (kind, all) = chunks(&raw);
            assert_eq!(kind, if float { "AIFC" } else { "AIFF" });
            let comm = &all["COMM"];
            assert_eq!(comm[..8], [0, 2, 0, 0, 0, 2, 0, bits as u8]);
            assert_eq!(comm[8..18], extended(48_000));
            let sound = &all["SSND"];
            assert_eq!(sound[..8], [0; 8]);
            assert_eq!(sound.len(), 8 + 2 * bits as usize / 8 * 2);
            assert_eq!(all.contains_key("FVER"), float);
            match (bits, float) {
                (_, true) => {
                    assert_eq!(&comm[18..22], b"fl32");
                    assert_eq!(sound[8..12], 0.5f32.to_be_bytes());
                }
                (16, _) => assert_eq!(sound[8..], [0, 1, 0xff, 0xff, 0, 2, 0xff, 0xfe]),
                (24, _) => assert_eq!(sound[8..14], [0, 0, 1, 0xff, 0xff, 0xff]),
                _ => assert_eq!(sound[8..16], [0, 0, 0, 1, 0xff, 0xff, 0xff, 0xff]),
            }
        }
        Ok(())
    }

    #[test]
    fn a_render_reads_back_like_the_wav_of_it() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut s = Session::demo()?;
        for t in &mut s.tracks {
            t.lane.clips[0].len = 30_000;
        }
        let go = |format, rate, bits, name: &str| -> Result<(PathBuf, Report)> {
            let path = dir.path().join(name);
            let spec = Spec {
                format,
                rate,
                bits,
                dither: Dither::Tpdf,
                ..Spec::default()
            };
            let opts = Options {
                spec,
                ..Options::default()
            };
            let r = render(&s, &path, opts, &Progress::default())?;
            Ok((path, r))
        };
        for rate in [44_100, 48_000, 96_000] {
            for (format, bits) in [(Format::Aiff, 16), (Format::Aiff, 24), (Format::Aifc, 32)] {
                let (wav, a) = go(Format::Wav, rate, bits, &format!("{rate}-{bits}.wav"))?;
                let name = format!("{rate}-{bits}.{}", format.extension());
                let (aiff, b) = go(format, rate, bits, &name)?;
                assert_eq!((a.frames, a.peak, a.clipped), (b.frames, b.peak, b.clipped));
                let read = |p: &Path| -> Result<_> {
                    let mut file = session::decode::open(p)?.context("not read here")?;
                    let (frames, rate) = (file.info().frames, file.info().rate);
                    let mut pcm = vec![];
                    while file.read(&mut pcm)? > 0 {}
                    let bits: Vec<_> = pcm.iter().map(|x| x.to_bits()).collect();
                    Ok((frames, rate, bits))
                };
                let (one, two) = (read(&wav)?, read(&aiff)?);
                assert_eq!(one.0, Some(a.frames));
                assert!(one == two, "{rate} {bits}");
                // A second opinion from a decoder that is not ours.
                if codecs(Format::Mp3) {
                    let raw = |p: &Path| tests_raw(p);
                    assert!(raw(&wav)? == raw(&aiff)?, "{rate} {bits}");
                }
            }
        }
        // All 32 bits, against the floating point of the same render.
        let (float, _) = go(Format::Wav, 48_000, 32, "float.wav")?;
        let spec = Spec {
            format: Format::Aiff,
            bits: 32,
            ..Spec::default()
        };
        let opts = Options {
            spec,
            ..Options::default()
        };
        let path = dir.path().join("whole.aiff");
        render(&s, &path, opts, &Progress::default())?;
        let (_, all) = chunks(&fs::read(&path)?);
        let ints = all["SSND"][8..].chunks_exact(4);
        let ints = ints.map(|b| i32::from_be_bytes(b.try_into().unwrap()));
        let floats = WavReader::open(&float)?.into_samples::<f32>();
        let mut count = 0;
        for (a, b) in ints.zip(floats) {
            let want = (f64::from(b?) * 2147483648.).round();
            assert_eq!(f64::from(a), want.clamp(-2147483648., 2147483647.));
            count += 1;
        }
        assert_eq!(count as u64, s.end() * 2);
        Ok(())
    }
    fn tests_raw(path: &Path) -> Result<Vec<u8>> {
        let out = std::process::Command::new("ffmpeg")
            .args(["-nostdin", "-v", "error", "-i"])
            .arg(trackcraft_native::util::ffmpeg_path(path)?)
            .args(["-f", "f32le", "-c:a", "pcm_f32le", "pipe:1"])
            .output()?;
        ensure!(out.status.success(), "FFmpeg could not read the file");
        Ok(out.stdout)
    }
    use delivery::tests::codecs;
}
