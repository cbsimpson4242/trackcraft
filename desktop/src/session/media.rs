// SPDX-License-Identifier: GPL-3.0-or-later
//! Track audio that grows without being copied. A track's media reads as one
//! run of frames. Behind the original WAV it may continue in pieces of an
//! append-only scratch file, so rendering part of a clip again writes only that
//! part, and earlier revisions keep reading what they always did. Projects
//! still store each track as one plain WAV file.
use super::*;
use std::{
    os::unix::fs::FileExt,
    sync::atomic::{AtomicI64, AtomicU64, Ordering::Relaxed},
};

pub(super) mod fine;
use fine::{Fine, Sheet};

/// What is said when a track has no room for more audio.
pub(super) const LONG: &str = "A track holds up to 24 hours of audio";
/// Frames fetched at a time while reading forward.
const AHEAD: usize = 1024;
/// Scratch space that may go unused before a fresh file is started, in frames.
const SLACK: u64 = RATE as u64 * 600;

/// Stereo float frames without a header, shared by revisions of a track.
struct Scratch {
    /// Never used twice.
    id: u64,
    file: File,
    len: AtomicU64,
    _path: TempPath,
}
impl Scratch {
    fn new() -> Result<Arc<Self>> {
        Ok(Self::keep(NamedTempFile::new()?))
    }
    fn keep(file: NamedTempFile) -> Arc<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let (file, path) = file.into_parts();
        Arc::new(Self {
            id: NEXT.fetch_add(1, Relaxed),
            file,
            len: AtomicU64::new(0),
            _path: path,
        })
    }
}
/// A recording at the rate of files, and also at that of an engine which has
/// another one. Media can go on in it without a copy once it is written.
#[derive(Clone)]
pub struct Tape {
    file: Arc<Scratch>,
    fine: Option<(Sheet, Arc<Begun>)>,
}
/// Where the first frame of a recording was, if that is known.
#[derive(Default)]
struct Begun {
    /// For the project, and how many frames of the engine later than that.
    at: AtomicU64,
    late: AtomicI64,
}
impl Tape {
    /// A new one in a folder with room for it.
    pub fn new(dir: &Path) -> Result<Self> {
        Self::at_rate(dir, Rate::FILE)
    }
    /// The same for an engine at some rate.
    pub fn at_rate(dir: &Path, rate: Rate) -> Result<Self> {
        let made = || tempfile::Builder::new().prefix(".tape-").tempfile_in(dir);
        let sheet = |file| Sheet { rate, file: Scratch::keep(file) };
        let fine = (rate != Rate::FILE).then(made).transpose()?;
        Ok(Self {
            file: Scratch::keep(made()?),
            fine: fine.map(|f| (sheet(f), Default::default())),
        })
    }
    /// The file, to write interleaved floats to its end or read from it.
    pub fn file(&self) -> Result<File> {
        Ok(self.file.file.try_clone()?)
    }
    /// That with the frames of the engine, if it has another rate.
    pub fn original(&self) -> Result<Option<File>> {
        self.fine.as_ref().map(|(s, _)| s.file()).transpose()
    }
    /// That of the engine it is for.
    pub fn rate(&self) -> Rate {
        self.fine.as_ref().map_or(Rate::FILE, |(s, _)| s.rate)
    }
    /// The first frame was this one of the project, and that one of the engine.
    pub fn begins(&self, at: u64, own: u64) {
        if let Some((sheet, begun)) = &self.fine {
            begun.at.store(at, Relaxed);
            begun.late.store(own as i64 - sheet.rate.long(at) as i64, Relaxed);
        }
    }
    pub fn frames(&self) -> Result<u64> {
        Ok(self.file.file.metadata()?.len() / 8)
    }
}

/// `len` frames that read from frame `from` of a file: the original WAV, or
/// scratch space.
#[derive(Clone)]
struct Piece {
    at: u64,
    len: u64,
    from: u64,
    file: Option<Arc<Scratch>>,
}
impl Piece {
    fn follows(&self, next: &Piece) -> bool {
        let same = match (&self.file, &next.file) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        same && self.from + self.len == next.from
    }
}

/// Where frames are. Empty for a plain WAV file.
#[derive(Clone, Default)]
pub(super) struct Layout {
    /// Owner of the WAV file at `path`.
    base: Option<Arc<Media>>,
    pieces: Vec<Piece>,
    /// Stretches that have frames of another rate as well, in their order.
    fine: Vec<Fine>,
}
impl Layout {
    /// Nothing but the originals of the first frames of other media.
    pub fn from(old: &Media, keep: u64) -> Self {
        let kept = old.layout.fine.iter().filter_map(|f| f.moved((0, keep), 0));
        Self {
            fine: kept.collect(),
            ..Self::default()
        }
    }
}

/// The bytes before the samples of a WAV file with this many frames.
pub(super) fn header(frames: u64) -> Result<Vec<u8>> {
    wave::head(frames)
}

impl Media {
    /// The part of `pieces` that holds a frame.
    fn piece(&self, at: u64) -> Piece {
        let pieces = &self.layout.pieces;
        match pieces.partition_point(|p| p.at <= at).checked_sub(1) {
            Some(i) => pieces[i].clone(),
            None => Piece {
                at: 0,
                len: self.frames,
                from: 0,
                file: None,
            },
        }
    }
    /// Checks that the file still holds what was loaded.
    pub fn reader(&self) -> Result<Reader> {
        let found = wave::open(&self.path)?;
        let whole = self.layout.base.as_ref().map_or(self.frames, |b| b.frames);
        ensure!(found.frames == whole, "Source audio changed on disk");
        Ok(Reader {
            frames: self.frames,
            pieces: self.layout.pieces.clone(),
            ..Reader::plain(found)
        })
    }
    /// Interleaved stereo frames.
    pub fn samples(&self, from: u64, len: u64) -> Result<Vec<f32>> {
        let mut out = vec![0.; len as usize * 2];
        self.reader()?.read(from, &mut out)?;
        Ok(out)
    }
    /// Append the WAV file a project stores.
    pub(super) fn store<W: Write>(&self, out: &mut W) -> Result<u64> {
        if self.layout.pieces.is_empty() {
            return Ok(io::copy(&mut File::open(&self.path)?, out)?);
        }
        let mut reader = self.reader()?;
        let head = header(self.frames)?;
        let mut out = BufWriter::with_capacity(1 << 18, out);
        out.write_all(&head)?;
        let mut block = vec![0f32; 1 << 15];
        let mut at = 0;
        while at < self.frames {
            let n = (self.frames - at).min(block.len() as u64 / 2);
            let block = &mut block[..n as usize * 2];
            reader.read(at, block)?;
            for x in block {
                out.write_all(&x.to_le_bytes())?;
            }
            at += n;
        }
        out.flush()?;
        Ok(head.len() as u64 + self.frames * 8)
    }
    /// Write the first `keep` frames to a file that goes on behind them.
    pub(super) fn copy(&self, keep: u64, out: &mut wave::Writer) -> Result<()> {
        let mut reader = self.reader()?;
        let mut block = vec![0f32; 1 << 15];
        for at in (0..keep).step_by(block.len() / 2) {
            let n = (keep - at).min(block.len() as u64 / 2);
            let block = &mut block[..n as usize * 2];
            reader.read(at, block)?;
            block.iter().try_for_each(|x| out.write_sample(*x))?;
        }
        Ok(())
    }
    /// The same audio as one WAV file, for programs that need a file.
    #[allow(dead_code)] // Only Classic prints an effect on its own.
    pub(super) fn flat(self: &Arc<Self>) -> Result<Arc<Self>> {
        if self.layout.pieces.is_empty() {
            return Ok(self.clone());
        }
        let mut file = NamedTempFile::new()?;
        let bytes = self.store(file.as_file_mut())?;
        Ok(Arc::new(Media {
            path: file.path().into(),
            rate: self.rate,
            frames: self.frames,
            bytes,
            peaks: self.peaks.clone(),
            layout: Layout::from(self, self.frames),
            _scratch: Some(file.into_temp_path()),
            loaded: Default::default(),
            turned: Default::default(),
        }))
    }
    /// Whether parts of it lie behind the file at its path.
    pub(super) fn pieced(&self) -> bool {
        !self.layout.pieces.is_empty()
    }
    /// The file that holds the original audio. Stays the same while rendered
    /// audio is added.
    pub fn origin(&self) -> &Path {
        &self.path
    }
    /// Where a range is read from, as (file, first frame there, frames). Equal
    /// places hold equal audio for as long as the application runs.
    pub fn places(&self, mut from: u64, to: u64) -> Vec<(u64, u64, u64)> {
        let mut out = vec![];
        while from < to {
            let p = self.piece(from);
            let n = (p.at + p.len).min(to) - from;
            out.push((p.file.map_or(0, |f| f.id), p.from + from - p.at, n));
            from += n;
        }
        out
    }
}

/// Anything that gives interleaved stereo frames by their position.
pub trait Frames {
    fn read(&mut self, at: u64, out: &mut [f32]) -> Result<()>;
}
impl Frames for Reader {
    fn read(&mut self, at: u64, out: &mut [f32]) -> Result<()> {
        Self::read(self, at, out)
    }
}
/// Reads frames from anywhere. Reading on from the last frame is cheapest.
pub struct Reader {
    file: File,
    /// Byte position of frame zero.
    data: u64,
    frames: u64,
    pieces: Vec<Piece>,
    /// Frames already fetched, from frame `at` on.
    at: u64,
    ahead: Vec<f32>,
    /// It gives frames at another rate than that of files.
    turn: Option<Box<fine::Turn>>,
}
impl Reader {
    /// A file as it is.
    pub(super) fn plain(found: wave::Opened) -> Self {
        Self {
            file: found.file,
            data: found.data,
            frames: found.frames,
            pieces: vec![],
            at: 0,
            ahead: Vec::with_capacity(AHEAD * 2),
            turn: None,
        }
    }
    /// The file that holds a frame, its byte, and how many frames follow it.
    fn place(&self, at: u64) -> (&File, u64, u64) {
        let i = self.pieces.partition_point(|p| p.at <= at);
        let Some(p) = i.checked_sub(1).map(|i| &self.pieces[i]) else {
            return (&self.file, self.data + at * 8, self.frames - at);
        };
        let (from, left) = ((p.from + at - p.at) * 8, p.at + p.len - at);
        match &p.file {
            Some(s) => (&s.file, from, left),
            None => (&self.file, self.data + from, left),
        }
    }
    fn fetch(&self, mut at: u64, mut out: &mut [f32]) -> Result<()> {
        if let Some(turn) = &self.turn {
            return turn.read(at, out);
        }
        let mut bytes = [0u8; 1 << 13];
        while !out.is_empty() {
            let (file, byte, left) = self.place(at);
            let n = (out.len() as u64 / 2).min(left).min(bytes.len() as u64 / 8);
            let bytes = &mut bytes[..n as usize * 8];
            file.read_exact_at(bytes, byte).context("Truncated audio")?;
            let (part, rest) = out.split_at_mut(n as usize * 2);
            for (x, b) in part.iter_mut().zip(bytes.as_chunks::<4>().0) {
                *x = f32::from_le_bytes(*b);
            }
            (out, at) = (rest, at + n);
        }
        Ok(())
    }
    /// Fill `out` with interleaved frames from `at` on.
    pub fn read(&mut self, mut at: u64, mut out: &mut [f32]) -> Result<()> {
        ensure!(
            at.checked_add(out.len() as u64 / 2)
                .is_some_and(|end| end <= self.frames),
            "Read past the end of the audio"
        );
        while !out.is_empty() {
            let have = self.at..self.at + self.ahead.len() as u64 / 2;
            if have.contains(&at) {
                let from = (at - self.at) as usize * 2;
                let n = out.len().min(self.ahead.len() - from);
                let (part, rest) = out.split_at_mut(n);
                part.copy_from_slice(&self.ahead[from..from + n]);
                (out, at) = (rest, at + n as u64 / 2);
            } else if out.len() >= AHEAD * 2 {
                return self.fetch(at, out);
            } else {
                let n = (self.frames - at).min(AHEAD as u64) as usize * 2;
                let mut ahead = std::mem::take(&mut self.ahead);
                ahead.resize(n, 0.);
                let done = self.fetch(at, &mut ahead);
                self.ahead = ahead;
                if done.is_err() {
                    self.ahead.clear();
                }
                done?;
                self.at = at;
            }
        }
        Ok(())
    }
}

/// Room for one rendered part, which threads may fill in any order.
#[derive(Clone)]
pub(super) struct Slot {
    file: Arc<Scratch>,
    from: u64,
    len: u64,
}
impl Slot {
    /// Fill it with silence.
    pub fn rest(&self) -> Result<()> {
        let none = vec![0f32; self.len.min(1 << 14) as usize * 2];
        for at in (0..self.len).step_by(1 << 14) {
            let n = (self.len - at).min(1 << 14) as usize * 2;
            self.write(at, &none[..n])?;
        }
        Ok(())
    }
    /// Write interleaved frames, `at` frames into this part.
    pub fn write(&self, at: u64, samples: &[f32]) -> Result<()> {
        ensure!(
            at + samples.len() as u64 / 2 <= self.len,
            "Render ran past its place"
        );
        ensure!(
            samples.iter().all(|x| x.is_finite()),
            "Non-finite sample in audio"
        );
        let mut bytes = Vec::with_capacity(samples.len() * 4);
        for x in samples {
            bytes.extend_from_slice(&x.to_le_bytes());
        }
        self.file
            .file
            .write_all_at(&bytes, (self.from + at) * 8)
            .context("Not enough space for rendered audio")
    }
}

/// New media made of parts of the old and freshly rendered parts.
pub(super) struct Build {
    old: Arc<Media>,
    pieces: Vec<Piece>,
    fine: Vec<Fine>,
    frames: u64,
    scratch: Option<Arc<Scratch>>,
}
impl Build {
    /// Starts with the first `keep` frames of `old`.
    pub fn new(old: &Arc<Media>, keep: u64) -> Self {
        // Go on in the same scratch file unless most of it is out of use.
        let mut scratch = None;
        let mut live = 0;
        for p in &old.layout.pieces {
            if let Some(file) = &p.file {
                live += p.len;
                scratch = Some(file.clone());
            }
        }
        let scratch = scratch.filter(|s| s.len.load(Relaxed) < live * 2 + SLACK);
        let mut out = Self {
            old: old.clone(),
            pieces: vec![],
            fine: vec![],
            frames: 0,
            scratch,
        };
        out.reuse(0, keep);
        out
    }
    pub fn frames(&self) -> u64 {
        self.frames
    }
    fn push(&mut self, len: u64, from: u64, file: Option<Arc<Scratch>>) {
        if len == 0 {
            return;
        }
        let next = Piece {
            at: self.frames,
            len,
            from,
            file,
        };
        self.frames += len;
        match self.pieces.last_mut() {
            Some(last) if last.follows(&next) => last.len += len,
            _ => self.pieces.push(next),
        }
    }
    /// Go on with frames of the old media, without copying them.
    pub fn reuse(&mut self, mut from: u64, len: u64) {
        let old = self.old.clone();
        let end = from + len;
        for f in &old.layout.fine {
            if let Some(f) = f.moved((from, end), self.frames) {
                f.push(&mut self.fine);
            }
        }
        while from < end {
            let p = old.piece(from);
            let skip = from - p.at;
            let n = (p.len - skip).min(end - from);
            self.push(n, p.from + skip, p.file);
            from += n;
        }
    }
    /// Go on with frames of a recording, which must be written by then.
    pub fn attach(&mut self, tape: &Tape, from: u64, len: u64) -> Result<()> {
        let frames = tape.frames()?;
        ensure!(from + len <= frames, "Truncated take");
        // Later renders go behind it.
        tape.file.len.fetch_max(frames, Relaxed);
        if let Some((sheet, begun)) = tape.fine.as_ref().filter(|_| len > 0) {
            let long = |x| sheet.rate.long(x) as i64;
            let first = begun.at.load(Relaxed);
            // As far into the recording as the engine was by then.
            let into = long(first + from) - long(first) - begun.late.load(Relaxed);
            let new = Fine {
                at: self.frames,
                len,
                shift: into - long(self.frames),
                sheet: sheet.clone(),
            };
            new.push(&mut self.fine);
        }
        self.push(len, from, Some(tape.file.clone()));
        Ok(())
    }
    /// Go on with `len` frames that are written later.
    pub fn reserve(&mut self, len: u64) -> Result<Slot> {
        let file = match &self.scratch {
            Some(s) => s.clone(),
            None => self.scratch.insert(Scratch::new()?).clone(),
        };
        let from = file.len.fetch_add(len, Relaxed);
        self.push(len, from, Some(file.clone()));
        Ok(Slot { file, from, len })
    }
    /// Call once every reserved part is written.
    pub fn finish(self) -> Result<Media> {
        ensure!(
            (1..=MAX_MEDIA).contains(&self.frames),
            LONG
        );
        let base = match &self.old.layout.base {
            Some(base) => base.clone(),
            None => self.old.clone(),
        };
        // A plain prefix that reaches the end is the original again.
        if self.frames == base.frames
            && self.pieces.len() == 1
            && self.pieces[0].file.is_none()
            && self.pieces[0].from == 0
        {
            let mut out = Media {
                path: base.path.clone(),
                rate: base.rate,
                frames: base.frames,
                bytes: base.bytes,
                peaks: base.peaks.clone(),
                layout: Layout {
                    base: Some(base),
                    pieces: vec![],
                    fine: self.fine,
                },
                _scratch: None,
                loaded: Default::default(),
                turned: Default::default(),
            };
            out.keep_turned(&self.old);
            return Ok(out);
        }
        let mut out = Media {
            path: base.path.clone(),
            rate: base.rate,
            frames: self.frames,
            bytes: header(self.frames)?.len() as u64 + self.frames * 8,
            peaks: vec![],
            layout: Layout {
                base: Some(base),
                pieces: self.pieces,
                fine: self.fine,
            },
            _scratch: None,
            loaded: Default::default(),
            turned: Default::default(),
        };
        out.peaks = out.summary(&self.old)?;
        out.keep_turned(&self.old);
        Ok(out)
    }
}
impl Media {
    /// Peaks of the whole audio. Bins that read the same places in `old` keep
    /// their values, so a small change costs little.
    fn summary(&self, old: &Media) -> Result<Vec<f32>> {
        let mut reader = self.reader()?;
        let mut block = vec![0f32; PEAK * 2];
        let mut peaks = Vec::with_capacity(self.frames.div_ceil(PEAK as u64) as usize);
        let mut at = 0;
        while at < self.frames {
            let len = (self.frames - at).min(PEAK as u64);
            // How far both read the same file at the same distance.
            let mut same = 0;
            if at < old.frames {
                let (a, b) = (self.piece(at), old.piece(at));
                let (x, y) = (a.from + at - a.at, b.from + at - b.at);
                let file = match (&a.file, &b.file) {
                    (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                    (None, None) => true,
                    _ => false,
                };
                if file && x == y {
                    same = (a.at + a.len).min(b.at + b.len) - at;
                }
            }
            let bins = same / PEAK as u64;
            if bins > 0 {
                let i = at as usize / PEAK;
                peaks.extend_from_slice(&old.peaks[i..i + bins as usize]);
                at += bins * PEAK as u64;
                continue;
            }
            let block = &mut block[..len as usize * 2];
            reader.read(at, block)?;
            peaks.push(block.iter().fold(0f32, |p, x| p.max(x.abs())));
            at += len;
        }
        Ok(peaks)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(frames: u64) -> Result<Arc<Media>> {
        let t = create("Ramp".into(), |w| {
            for i in 0..frames {
                w.write_sample(i as f32)?;
                w.write_sample(-(i as f32))?;
            }
            Ok(())
        })?;
        Ok(t.media)
    }
    fn left(m: &Media) -> Result<Vec<f32>> {
        let x = m.samples(0, m.frames)?;
        Ok(x.chunks_exact(2)
            .inspect(|f| assert_eq!(f[0], -f[1]))
            .map(|f| f[0])
            .collect())
    }
    fn part(from: f32, len: usize) -> Vec<f32> {
        (0..len)
            .flat_map(|i| [from + i as f32, -from - i as f32])
            .collect()
    }

    #[test]
    fn pieces_read_store_and_summarize_like_a_whole_file() -> Result<()> {
        let old = plain(10_000)?;
        let mut b = Build::new(&old, 7000);
        let slot = b.reserve(3000)?;
        slot.write(1000, &part(51_000., 2000))?;
        slot.write(0, &part(50_000., 1000))?;
        assert!(slot.write(2999, &part(0., 2)).is_err());
        assert!(slot.write(0, &[f32::NAN, 0.]).is_err());
        let one = Arc::new(b.finish()?);
        let mut want: Vec<f32> = (0..7000).map(|i| i as f32).collect();
        want.extend((0..3000).map(|i| 50_000. + i as f32));
        assert_eq!(left(&one)?, want);
        // Replace the middle of the rendered part and keep its ends.
        let mut b = Build::new(&one, 7500);
        let slot = b.reserve(100)?;
        slot.write(0, &part(0., 100))?;
        b.reuse(7600, 2400);
        let two = Arc::new(b.finish()?);
        want[7500..7600].copy_from_slice(&(0..100).map(|i| i as f32).collect::<Vec<_>>());
        assert_eq!(left(&two)?, want);
        assert_eq!(two.layout.pieces.len(), 4);
        // The file grew by the new part only, and the first revision is intact.
        let file = |m: &Media| m.layout.pieces[1].file.clone().unwrap();
        assert!(Arc::ptr_eq(&file(&one), &file(&two)));
        assert_eq!(file(&two).len.load(Relaxed), 3100);
        assert_eq!(left(&one)?[7500], 50_500.);
        let peaks: Vec<f32> = want
            .chunks(PEAK)
            .map(|c| c.iter().fold(0f32, |p, x| p.max(*x)))
            .collect();
        assert_eq!(two.peaks, peaks);
        // Reads of every size and order agree.
        let mut r = two.reader()?;
        for (at, n) in [(9990, 10), (0, 1), (6990, 1500), (7590, 20), (7550, 3)] {
            let mut x = vec![0.; n * 2];
            r.read(at, &mut x)?;
            for (i, f) in x.chunks_exact(2).enumerate() {
                assert_eq!(f[0], want[at as usize + i]);
            }
        }
        assert!(r.read(9999, &mut [0.; 4]).is_err());
        // Stored, it is an ordinary WAV file.
        let flat = two.flat()?;
        assert!(flat.layout.pieces.is_empty());
        assert_eq!(flat.bytes, two.bytes);
        assert_eq!(flat.path.metadata()?.len(), two.bytes);
        assert_eq!(left(&inspect(&flat.path, None)?)?, want);
        assert_eq!(inspect(&flat.path, None)?.peaks, peaks);
        // Dropping what was added gives the original back, to the byte.
        let back = Build::new(&two, 7000).finish()?;
        assert_eq!(left(&back)?, want[..7000]);
        let back = Arc::new(Build::new(&two, 7000).finish()?);
        let mut b = Build::new(&back, 7000);
        b.reserve(5)?.write(0, &part(1., 5))?;
        assert_eq!(
            left(&b.finish()?)?[6998..],
            [6998., 6999., 1., 2., 3., 4., 5.]
        );
        let mut whole = Build::new(&two, 0);
        whole.reuse(0, 7000);
        assert_eq!(whole.finish()?.frames, 7000);
        let mut b = Build::new(&old, 10_000);
        b.reserve(9)?.write(0, &part(1., 9))?;
        let longer = Arc::new(b.finish()?);
        let same = Arc::new(Build::new(&longer, 10_000).finish()?);
        let mut file = tempfile::tempfile()?;
        assert_eq!(same.store(&mut file)?, same.bytes);
        assert_eq!(same.bytes, old.bytes);
        assert_eq!(left(&same)?, left(&old)?);
        Ok(())
    }

    #[test]
    fn a_file_changed_on_disk_is_noticed() -> Result<()> {
        let old = plain(4000)?;
        let mut b = Build::new(&old, 4000);
        b.reserve(10)?.write(0, &[0.5; 20])?;
        let new = b.finish()?;
        std::fs::write(&old.path, b"short")?;
        assert!(old.reader().is_err() && new.reader().is_err());
        Ok(())
    }
}
