// SPDX-License-Identifier: GPL-3.0-or-later
//! The file a take is kept in: WAV as the device gave it. Its header is put
//! right every second, so that a take whose program has died can be opened. Past
//! 4 GiB it turns into RF64, in the space that is held for that.
use super::*;
use std::os::unix::fs::FileExt;

/// How samples are stored.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Depth {
    Bits24,
    #[default]
    Float,
}
impl Depth {
    pub fn name(self) -> &'static str {
        match self {
            Self::Bits24 => "24-bit",
            Self::Float => "32-bit float",
        }
    }
    fn bytes(self) -> u64 {
        match self {
            Self::Bits24 => 3,
            Self::Float => 4,
        }
    }
}

const HEAD: u64 = 80;
pub(super) struct Original {
    out: BufWriter<File>,
    depth: Depth,
    /// Bytes of one frame, and of all samples so far.
    frame: u64,
    bytes: u64,
}
/// A name that says little but can always be written.
fn safe(name: &str) -> String {
    let good = |c: char| if c.is_alphanumeric() { c } else { '-' };
    let name: String = name.chars().take(40).map(good).collect();
    match name.trim_matches('-') {
        "" => "Take".into(),
        name => name.into(),
    }
}
impl Original {
    pub fn create(keep: &Keep, name: &str, channels: usize, rate: u32) -> Result<(Self, PathBuf)> {
        let made = tempfile::Builder::new()
            .prefix(&format!("Take-{}-", safe(name)))
            .suffix(".wav")
            .tempfile_in(&keep.dir)
            .context("The folder for takes cannot be written")?;
        let (file, path) = made.keep()?;
        let frame = keep.depth.bytes() * channels as u64;
        let mut h = b"RIFF\0\0\0\0WAVEJUNK\x1c\0\0\0".to_vec();
        h.extend([0; 28]);
        h.extend(b"fmt \x10\0\0\0");
        let kind: u16 = if keep.depth == Depth::Float { 3 } else { 1 };
        h.extend(kind.to_le_bytes());
        h.extend((channels as u16).to_le_bytes());
        h.extend(rate.to_le_bytes());
        h.extend((rate * frame as u32).to_le_bytes());
        h.extend((frame as u16).to_le_bytes());
        h.extend((keep.depth.bytes() as u16 * 8).to_le_bytes());
        h.extend(b"data\0\0\0\0");
        debug_assert_eq!(h.len() as u64, HEAD);
        let mut out = BufWriter::with_capacity(1 << 17, file);
        out.write_all(&h)?;
        let new = Self {
            out,
            depth: keep.depth,
            frame,
            bytes: 0,
        };
        Ok((new, path))
    }
    /// Frames of the queue, `width` samples each, of which some are ours.
    pub fn put(&mut self, data: &[f32], width: usize, columns: &[usize]) -> Result<()> {
        for frame in data.chunks_exact(width) {
            for &c in columns {
                match self.depth {
                    Depth::Float => self.out.write_all(&frame[c].to_le_bytes())?,
                    Depth::Bits24 => {
                        let x = (f64::from(frame[c]) * 8_388_608.).round();
                        let x = x.clamp(-8_388_608., 8_388_607.) as i32;
                        self.out.write_all(&x.to_le_bytes()[..3])?;
                    }
                }
            }
        }
        self.bytes += (data.len() / width) as u64 * self.frame;
        Ok(())
    }
    /// Write what is held back, and a header that covers it.
    pub fn refresh(&mut self) -> Result<()> {
        self.out.flush()?;
        head(self.out.get_ref(), self.bytes, self.frame)
    }
    pub fn flush(&mut self) -> Result<()> {
        Ok(self.out.flush()?)
    }
    /// The file, to bring it to the disk elsewhere.
    pub fn file(&self) -> Result<File> {
        Ok(self.out.get_ref().try_clone()?)
    }
    pub fn finish(&mut self) -> Result<()> {
        if self.bytes % 2 == 1 {
            // Chunks have an even length.
            self.out.write_all(&[0])?;
        }
        self.refresh()
    }
}
fn head(file: &File, bytes: u64, frame: u64) -> Result<()> {
    let riff = bytes + bytes % 2 + HEAD - 8;
    let put = |at: u64, b: &[u8]| -> Result<()> { Ok(file.write_all_at(b, at)?) };
    if let (Ok(riff), Ok(data)) = (u32::try_from(riff), u32::try_from(bytes)) {
        put(4, &riff.to_le_bytes())?;
        return put(76, &data.to_le_bytes());
    }
    put(12, b"ds64")?;
    put(20, &riff.to_le_bytes())?;
    put(28, &bytes.to_le_bytes())?;
    put(36, &(bytes / frame).to_le_bytes())?;
    put(76, &[0xff; 4])?;
    put(0, b"RF64\xff\xff\xff\xff")
}
#[cfg(test)]
#[test]
fn a_take_past_four_gigabytes_can_be_opened() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let keep = Keep {
        dir: dir.path().into(),
        depth: Depth::Bits24,
        scratch: None,
    };
    let (mut take, path) = Original::create(&keep, "Long", 2, 192_000)?;
    take.put(&[0.5, -0.5], 2, &[0, 1])?;
    take.refresh()?;
    // Hours later, in a file that is mostly a hole.
    let frames = 800_000_000u64;
    take.out.get_ref().set_len(HEAD + frames * 6)?;
    take.bytes = frames * 6;
    take.refresh()?;
    let bytes = std::fs::File::open(&path)?;
    let mut h = [0u8; 80];
    bytes.read_exact_at(&mut h, 0)?;
    assert_eq!((&h[..4], &h[12..16]), (&b"RF64"[..], &b"ds64"[..]));
    let read = session::decode::open(&path)?.context("not a WAV file")?;
    let info = read.info();
    assert_eq!((info.frames, info.rate), (Some(frames), 192_000));
    // The same from a header that was never put right.
    take.out.get_ref().write_all_at(&[0; 4], 76)?;
    mend(&path)?;
    let read = session::decode::open(&path)?.context("not a WAV file")?;
    assert_eq!(read.info().frames, Some(frames));
    Ok(())
}
/// Let a header cover everything that was written before a program died.
/// Files that are not ours, or are whole, stay as they are.
pub(super) fn mend(path: &Path) -> Result<()> {
    let file = File::options().read(true).write(true).open(path)?;
    let mut h = [0u8; HEAD as usize];
    file.read_exact_at(&mut h, 0).context("The take is empty")?;
    let ours = matches!(&h[..4], b"RIFF" | b"RF64")
        && matches!(&h[12..16], b"JUNK" | b"ds64")
        && &h[72..76] == b"data";
    ensure!(ours, "This is no take of TrackCraft");
    let frame = u64::from(u16::from_le_bytes([h[68], h[69]])).max(1);
    let bytes = (file.metadata()?.len() - HEAD) / frame * frame;
    ensure!(bytes > 0, "The take is empty");
    head(&file, bytes, frame)?;
    Ok(file.sync_all()?)
}
