// SPDX-License-Identifier: GPL-3.0-or-later
//! The WAV files that audio of a project is kept in: stereo floats at the rate
//! of the timeline. Up to 4 GiB, which is three hours and six minutes, they are
//! plain WAV files, the same to the byte as ever. A WAV file counts its bytes
//! in 32 bits, so a longer one is an RF64 file, which has room for the real
//! sizes ahead of its format. Programs that only know the plain form do not
//! take it for one.
use super::*;
use std::{io::Seek, os::unix::fs::FileExt};

/// Bytes of one frame.
const FRAME: u64 = 8;
/// The chunk that holds the real sizes, with its own head.
const SIZES: u64 = 36;
/// Where it is: behind the first twelve bytes of the file.
const AT: u64 = 12;
/// Chunks ahead of the audio that are looked at.
const CHUNKS: usize = 64;

/// The head of an empty plain file.
fn plain() -> Result<Vec<u8>> {
    let mut empty = io::Cursor::new(vec![]);
    WavWriter::new(&mut empty, spec())?.finalize()?;
    Ok(empty.into_inner())
}
/// The bytes before the samples of a file with this many frames.
pub(crate) fn head(frames: u64) -> Result<Vec<u8>> {
    head_at(Rate::FILE, frames)
}
/// The same for a file at another rate, for other programs.
pub(crate) fn head_at(rate: Rate, frames: u64) -> Result<Vec<u8>> {
    let mut head = plain()?;
    // Frames and bytes in a second, behind the count of channels.
    head[24..28].copy_from_slice(&rate.hz().to_le_bytes());
    head[28..32].copy_from_slice(&(rate.hz() * FRAME as u32).to_le_bytes());
    let n = head.len();
    let data = frames
        .checked_mul(FRAME)
        .context("Audio is too long for a file")?;
    let small = |bytes: u64| u32::try_from(bytes).ok();
    if let (Some(riff), Some(data)) = (small(n as u64 - 8 + data), small(data)) {
        head[4..8].copy_from_slice(&riff.to_le_bytes());
        head[n - 4..].copy_from_slice(&data.to_le_bytes());
        return Ok(head);
    }
    let mut long = b"RF64\xff\xff\xff\xffWAVE".to_vec();
    long.extend(sizes(n as u64, data));
    long.extend(&head[AT as usize..n - 4]);
    long.extend([0xff; 4]);
    Ok(long)
}
fn sizes(plain: u64, data: u64) -> Vec<u8> {
    let mut b = b"ds64\x1c\0\0\0".to_vec();
    b.extend((plain + SIZES - 8 + data).to_le_bytes());
    b.extend(data.to_le_bytes());
    b.extend((data / FRAME).to_le_bytes());
    b.extend([0; 4]);
    b
}
/// The frames of a file of this many bytes with the head from above.
pub(crate) fn frames_in(bytes: u64) -> Result<u64> {
    let frames = bytes.saturating_sub(plain()?.len() as u64) / FRAME;
    // With more than fit the old form, the head is the longer one.
    Ok(bytes.saturating_sub(head(frames)?.len() as u64) / FRAME)
}

/// A file with the place of its samples.
pub(crate) struct Opened {
    pub file: File,
    /// Byte position of frame zero.
    pub data: u64,
    /// As the file says. It may be shorter.
    pub frames: u64,
}
impl Opened {
    /// Whether all that the file speaks of is there.
    pub fn whole(&self) -> Result<bool> {
        let end = self.frames.checked_mul(FRAME);
        let end = end.and_then(|n| n.checked_add(self.data));
        let len = self.file.metadata()?.len();
        Ok(end.is_some_and(|end| end <= len))
    }
}
/// Open audio of a project. Whatever has another form is refused.
pub(crate) fn open(path: &Path) -> Result<Opened> {
    const OTHER: &str = "This is not 48 kHz stereo audio of a project";
    let mut file = File::open(path)?;
    let mut mark = [0; AT as usize];
    file.read_exact(&mut mark).context("Truncated audio")?;
    if &mark[..4] != b"RF64" {
        file.rewind()?;
        let wav = WavReader::new(BufReader::new(file))?;
        ensure!(wav.spec() == spec(), OTHER);
        let frames = wav.duration().into();
        let mut file = wav.into_inner();
        return Ok(Opened {
            data: file.stream_position()?,
            file: file.into_inner(),
            frames,
        });
    }
    ensure!(&mark[8..] == b"WAVE", OTHER);
    let word = |b: &[u8], at: usize| u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
    let (mut at, mut long, mut fits) = (AT, None, false);
    for _ in 0..CHUNKS {
        let mut head = [0; 8];
        file.read_exact_at(&mut head, at)
            .context("Truncated audio")?;
        let (body, len) = (at + 8, u64::from(word(&head, 4)));
        match &head[..4] {
            b"ds64" if len >= 28 => {
                let mut b = [0; 8];
                file.read_exact_at(&mut b, body + 8)?;
                long = Some(u64::from_le_bytes(b));
            }
            b"fmt " if len >= 16 => {
                let mut b = [0; 26];
                let n = len.min(26) as usize;
                file.read_exact_at(&mut b[..n], body)?;
                // The kind, or behind a mark the kind that is meant.
                let kind = match (b[0], b[1], n) {
                    (0xfe, 0xff, 26) => [b[24], b[25]],
                    (x, y, _) => [x, y],
                };
                let form = (word(&b, 4), b[12], b[14]);
                fits = kind == [3, 0] && b[2..4] == [2, 0] && form == (RATE, 8, 32);
            }
            b"data" => {
                ensure!(fits, OTHER);
                let len = match len {
                    0xffff_ffff => long.context("The audio does not say how long it is")?,
                    len => len,
                };
                return Ok(Opened {
                    data: body,
                    file,
                    frames: len / FRAME,
                });
            }
            _ => {}
        }
        at = body + len + len % 2;
    }
    bail!(OTHER)
}

/// Writes such a file from its start.
pub(crate) struct Writer {
    out: BufWriter<File>,
    /// Bytes of the head of a plain file.
    plain: u64,
    /// There is room for the real sizes behind the first bytes.
    room: bool,
    samples: u64,
}
impl Writer {
    /// `likely` frames are expected. A file that gets longer than a plain one
    /// can be is written faster if that is known.
    pub fn new(file: File, likely: u64) -> Result<Self> {
        let head = head(0)?;
        let long = self::head(likely)?.len() > head.len();
        Self::begin(file, &head, long)
    }
    /// For a file that others read while it is written: the samples never move.
    #[allow(dead_code)] // Only Classic records without a shared device.
    pub fn steady(file: File) -> Result<Self> {
        Self::begin(file, &head(0)?, true)
    }
    fn begin(file: File, head: &[u8], room: bool) -> Result<Self> {
        let mut out = BufWriter::with_capacity(1 << 16, file);
        out.write_all(&head[..AT as usize])?;
        if room {
            out.write_all(b"JUNK\x1c\0\0\0")?;
            out.write_all(&[0; SIZES as usize - 8])?;
        }
        out.write_all(&head[AT as usize..])?;
        Ok(Self {
            out,
            plain: head.len() as u64,
            room,
            samples: 0,
        })
    }
    pub fn write_sample(&mut self, x: f32) -> std::io::Result<()> {
        self.out.write_all(&x.to_le_bytes())?;
        self.samples += 1;
        Ok(())
    }
    /// Whole frames until now.
    pub fn frames(&self) -> u64 {
        self.samples / 2
    }
    fn data(&self) -> u64 {
        self.plain + if self.room { SIZES } else { 0 }
    }
    /// Make the file say what it holds until now. One that has no room to say
    /// it goes on saying what it did.
    pub fn flush(&mut self) -> Result<()> {
        self.out.flush()?;
        let bytes = self.frames() * FRAME;
        let (file, data) = (self.out.get_ref(), self.data());
        let small = |bytes: u64| u32::try_from(bytes).ok();
        if let (Some(riff), Some(len)) = (small(data - 8 + bytes), small(bytes)) {
            file.write_all_at(&len.to_le_bytes(), data - 4)?;
            file.write_all_at(&riff.to_le_bytes(), 4)?;
        } else if self.room {
            file.write_all_at(&sizes(self.plain, bytes), AT)?;
            file.write_all_at(&[0xff; 4], data - 4)?;
            file.write_all_at(b"RF64\xff\xff\xff\xff", 0)?;
        }
        Ok(())
    }
    /// Move everything behind the first bytes to make room for the real sizes.
    fn make_room(&mut self) -> Result<()> {
        self.out.flush()?;
        let file = self.out.get_ref();
        let mut end = self.plain + self.samples * 4;
        let mut block = vec![0; 1 << 20];
        while end > AT {
            let n = (end - AT).min(block.len() as u64);
            let block = &mut block[..n as usize];
            file.read_exact_at(block, end - n)?;
            file.write_all_at(block, end - n + SIZES)?;
            end -= n;
        }
        // What was there is behind it now.
        let mut empty = b"JUNK\x1c\0\0\0".to_vec();
        empty.resize(SIZES as usize, 0);
        file.write_all_at(&empty, AT)?;
        self.room = true;
        Ok(())
    }
    /// Complete the file. Returns its bytes and where its samples are.
    pub fn finalize(mut self) -> Result<(u64, u64)> {
        ensure!(self.samples.is_multiple_of(2), "Incomplete stereo audio");
        let long = head(self.frames())?.len() as u64 > self.plain;
        if long && !self.room {
            self.make_room()?;
        }
        self.flush()?;
        Ok((self.data() + self.samples * 4, self.data()))
    }
}

#[cfg(test)]
#[path = "wave_tests.rs"]
mod tests;
