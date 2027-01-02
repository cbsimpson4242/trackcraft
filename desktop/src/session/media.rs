// SPDX-License-Identifier: GPL-3.0-or-later
//! Track audio that grows without being copied. A track's media reads as one
//! run of frames. Behind the original WAV it may continue in pieces of an
//! append-only scratch file, so rendering part of a clip again writes only that
//! part, and earlier revisions keep reading what they always did. Projects
//! still store each track as one plain WAV file.
use super::{
    stretch::live::{Fresh, Haste, Live, Sort},
    *,
};
use crate::audio::pages;
use std::{
    os::unix::fs::FileExt,
    sync::atomic::{AtomicI64, AtomicU64, Ordering::Relaxed},
};

pub(super) mod fine;
use fine::{Fine, Sheet};
mod peaks;
pub use peaks::Peaks;
pub(super) mod runs;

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
        let (file, path) = file.into_parts();
        Arc::new(Self {
            id: crate::audio::pages::number(),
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
    /// It lies where this is being written.
    fresh: Option<Arc<Fresh>>,
}
impl Piece {
    /// Who still writes it, and where it lies there.
    fn pending(&self, at: u64) -> Option<(&Arc<Fresh>, u64)> {
        let fresh = self.fresh.as_ref().filter(|f| !f.done())?;
        Some((fresh, self.from + at - self.at - fresh.first()))
    }
    fn follows(&self, next: &Piece) -> bool {
        let same = match (&self.file, &next.file) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        let same = same
            && match (&self.fresh, &next.fresh) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            };
        same && self.from + self.len == next.from
    }
}
fn settle(pieces: &[Piece], from: u64, to: u64) -> Result<()> {
    for p in pieces.iter().filter(|p| p.at < to && p.at + p.len > from) {
        let (a, b) = (from.max(p.at), to.min(p.at + p.len));
        if let Some((fresh, at)) = p.pending(a) {
            fresh.settle(at, at + b - a)?;
        }
    }
    Ok(())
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
                fresh: None,
            },
        }
    }
    /// Checks that the file still holds what was loaded.
    pub fn reader(&self) -> Result<Reader> {
        let found = wave::open(&self.path)?;
        let whole = self.layout.base.as_ref().map_or(self.frames, |b| b.frames);
        ensure!(found.frames == whole, "Source audio changed on disk");
        let pieces = self.layout.pieces.clone();
        Ok(Reader {
            frames: self.frames,
            fresh: pieces.iter().any(|p| p.fresh.is_some()),
            pieces,
            ..Reader::plain(found)
        })
    }
    /// Have all audio between two frames written, if some of it still is not.
    pub(super) fn settle_range(&self, from: u64, to: u64) -> Result<()> {
        settle(&self.layout.pieces, from, to)
    }
    /// The same for all of it. Its peaks are true then.
    pub(super) fn settle(&self) -> Result<()> {
        self.settle_range(0, self.frames)?;
        self.look_again();
        Ok(())
    }
    /// Whether some of its audio is still being written.
    pub fn pending(&self) -> bool {
        let mut pieces = self.layout.pieces.iter();
        pieces.any(|p| {
            let fresh = p.pending(p.at);
            fresh.is_some_and(|(f, at)| !f.written(at, at + p.len))
        })
    }
    /// Find the true peaks once all is written.
    pub(super) fn look_again(&self) {
        if !self.peaks.exact() && !self.pending() {
            // Without them those of the source stay.
            if let Ok((all, true)) = self.summary(self) {
                self.peaks.set(all);
            }
        }
    }
    /// The audio up to a frame, for whoever only reads it.
    pub(super) fn view(&self, to: u64) -> Result<Arc<Self>> {
        let mut pieces = self.layout.pieces.clone();
        pieces.retain(|p| p.at < to);
        for p in &mut pieces {
            p.fresh = None;
        }
        let base = self.layout.base.as_ref().map_or(self.frames, |b| b.frames);
        ensure!(to <= self.frames, "Choose audio to stretch");
        Ok(Arc::new(Media {
            path: self.path.clone(),
            rate: self.rate,
            frames: pieces.last().map_or(self.frames, |p| p.at + p.len),
            bytes: self.bytes,
            peaks: Peaks::default(),
            layout: Layout {
                base: self.layout.base.clone(),
                pieces,
                // What is stretched is made from the frames of files.
                fine: vec![],
            },
            _scratch: None,
            loaded: Default::default(),
            turned: Default::default(),
        }))
        .inspect(|m| debug_assert!(!m.layout.pieces.is_empty() || m.frames == base))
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
        self.settle()?;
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
        self.settle()?;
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
    file: Arc<File>,
    /// Never used twice, except by its copies.
    id: u64,
    /// The file itself, whoever opened it: its device and number there.
    which: Option<(u64, u64)>,
    /// Byte position of frame zero.
    data: u64,
    frames: u64,
    pieces: Vec<Piece>,
    /// Some of it may still be written.
    fresh: bool,
    /// What plays that as it goes.
    live: Option<Box<Live>>,
    /// Frames already fetched, from frame `at` on.
    at: u64,
    ahead: Vec<f32>,
    /// It gives frames at another rate than that of files.
    turn: Option<Box<fine::Turn>>,
}
impl Reader {
    /// A file as it is.
    pub(super) fn plain(found: wave::Opened) -> Self {
        use std::os::unix::fs::MetadataExt;
        let which = found.file.metadata().ok().map(|m| (m.dev(), m.ino()));
        Self {
            which,
            file: Arc::new(found.file),
            id: crate::audio::pages::number(),
            data: found.data,
            frames: found.frames,
            pieces: vec![],
            fresh: false,
            live: None,
            at: 0,
            ahead: Vec::with_capacity(AHEAD * 2),
            turn: None,
        }
    }
    /// Play what is not written yet instead of waiting for it. Everything that
    /// takes is made here.
    pub fn play_live(&mut self, haste: &Haste) -> Result<()> {
        if let Some(turn) = &mut self.turn {
            return turn.play_live(haste);
        }
        let mut all: Vec<Arc<Fresh>> = vec![];
        for (fresh, _) in self.pieces.iter().filter_map(|p| p.pending(p.at)) {
            if !all.iter().any(|f| Arc::ptr_eq(f, fresh)) {
                all.push(fresh.clone());
            }
        }
        self.live = match all.is_empty() {
            true => None,
            false => Some(Box::new(Live::new(all, haste.clone())?)),
        };
        Ok(())
    }
    /// Whether another one gives the same audio between two frames.
    pub fn same(&self, other: &Self, mut from: u64, to: u64) -> bool {
        if let (Some(a), Some(b)) = (&self.turn, &other.turn) {
            return a.same(b, from, to);
        }
        let end = self.frames.min(other.frames);
        if self.turn.is_some() != other.turn.is_some() || self.which != other.which || to > end {
            return false;
        }
        // The file, where a frame lies in it, and where that stops.
        let place = |r: &Self, at: u64| {
            let i = r.pieces.partition_point(|p| p.at <= at);
            i.checked_sub(1).map_or((0, at, r.frames), |i| {
                let p = &r.pieces[i];
                (p.file.as_ref().map_or(0, |f| f.id), p.from + at - p.at, p.at + p.len)
            })
        };
        while from < to {
            let (a, b) = (place(self, from), place(other, from));
            if (a.0, a.1) != (b.0, b.1) || a.2.min(b.2) <= from {
                return false;
            }
            from = a.2.min(b.2);
        }
        self.which.is_some()
    }
    /// Whether it may have to make some of what it reads.
    pub fn waits(&self) -> bool {
        self.live.is_some() || self.turn.as_ref().is_some_and(|t| t.waits())
    }
    /// Frame `at` will be read in so many frames.
    pub fn expect(&mut self, at: u64, far: u64) -> Result<()> {
        if let Some(turn) = &mut self.turn {
            return turn.expect(at, far);
        }
        let i = self.pieces.partition_point(|p| p.at <= at);
        let fresh = i.checked_sub(1).and_then(|i| self.pieces[i].pending(at));
        match (fresh, &mut self.live) {
            (Some((fresh, at)), Some(live)) => live.expect(fresh, at, far),
            _ => Ok(()),
        }
    }
    /// Make what is needed to go on from frame `at`, however long that takes.
    pub fn prepare(&mut self, at: u64) -> Result<()> {
        if let Some(turn) = &mut self.turn {
            return turn.prepare(at);
        }
        self.prepare_for(at, 0)
    }
    /// The same, with what begins within `beyond` frames from there.
    fn prepare_for(&mut self, at: u64, beyond: u64) -> Result<()> {
        let i = self.pieces.partition_point(|p| p.at <= at);
        let fresh = i.checked_sub(1).and_then(|i| self.pieces[i].pending(at));
        match (fresh, &mut self.live) {
            (Some((fresh, at)), Some(live)) => live.prepare(fresh, at, beyond),
            _ => Ok(()),
        }
    }
    /// Have what lies between two frames written.
    fn settle(&self, from: u64, to: u64) -> Result<()> {
        settle(&self.pieces, from, to)
    }
    /// Whether some of that is not written yet.
    fn unwritten(&self, from: u64, to: u64) -> bool {
        let pieces = self.pieces.iter();
        let mut pieces = pieces.filter(|p| p.at < to && p.at + p.len > from);
        pieces.any(|p| {
            let (a, b) = (from.max(p.at), to.min(p.at + p.len));
            p.pending(a).is_some_and(|(f, at)| !f.written(at, at + b - a))
        })
    }
    /// Where the piece begins that holds a frame.
    fn begun(&self, at: u64) -> u64 {
        let i = self.pieces.partition_point(|p| p.at <= at);
        i.checked_sub(1).map_or(0, |i| self.pieces[i].at)
    }
    /// What is read at a frame does not go on from what was read before.
    fn cut(&mut self, at: u64) {
        if let Some(live) = &mut self.live {
            live.cut(at);
        }
    }
    /// `read` where some of it may not be written yet.
    fn read_fresh(&mut self, mut at: u64, mut out: &mut [f32]) -> Result<()> {
        while !out.is_empty() {
            let i = self.pieces.partition_point(|p| p.at <= at);
            let Some(p) = i.checked_sub(1).map(|i| &self.pieces[i]) else {
                bail!("Read past the end of the audio");
            };
            let n = (p.at + p.len - at).min(out.len() as u64 / 2);
            let (part, rest) = out.split_at_mut(n as usize * 2);
            match (p.pending(at), &mut self.live) {
                (Some((fresh, from)), Some(live)) => live.read(fresh, from, part, at)?,
                (Some((fresh, from)), None) => {
                    fresh.settle(from, from + n)?;
                    fresh.read(from, part)?;
                }
                (None, _) => {
                    self.read_ahead(at, part, n)?;
                    if let Some(live) = &mut self.live {
                        live.join(at, Sort::True, part);
                    }
                }
            }
            (out, at) = (rest, at + n);
        }
        Ok(())
    }
    /// The file that holds a frame with its number, its byte, and how many
    /// frames follow it.
    fn place(&self, at: u64) -> ((&File, u64), u64, u64) {
        let i = self.pieces.partition_point(|p| p.at <= at);
        let Some(p) = i.checked_sub(1).map(|i| &self.pieces[i]) else {
            return ((&self.file, self.id), self.data + at * 8, self.frames - at);
        };
        let (from, left) = ((p.from + at - p.at) * 8, p.at + p.len - at);
        match &p.file {
            Some(s) => ((&s.file, s.id), from, left),
            None => ((&self.file, self.id), self.data + from, left),
        }
    }
    fn fetch(&self, mut at: u64, mut out: &mut [f32]) -> Result<()> {
        if let Some(turn) = &self.turn {
            return turn.read(at, out);
        }
        let mut bytes = [0u8; 1 << 13];
        while !out.is_empty() {
            let ((file, id), byte, left) = self.place(at);
            let n = (out.len() as u64 / 2).min(left).min(bytes.len() as u64 / 8);
            let bytes = &mut bytes[..n as usize * 8];
            let id = if self.fresh { pages::made(id) } else { id };
            pages::read_exact_at(file, id, bytes, byte).context("Truncated audio")?;
            let (part, rest) = out.split_at_mut(n as usize * 2);
            for (x, b) in part.iter_mut().zip(bytes.as_chunks::<4>().0) {
                *x = f32::from_le_bytes(*b);
            }
            (out, at) = (rest, at + n);
        }
        Ok(())
    }
    /// Hand over what was read from `at` on, some of which was made for that.
    fn tell(&self, mut at: u64, mut all: &[f32]) {
        while !all.is_empty() {
            let ((_, id), byte, left) = self.place(at);
            let n = (all.len() as u64 / 2).min(left);
            let (part, rest) = all.split_at(n as usize * 2);
            pages::tell(pages::made(id), byte, part);
            (all, at) = (rest, at + n);
        }
    }
    /// One that goes along with this one and makes for it what is not written
    /// yet. This one cannot do that any more.
    pub fn scout(&mut self) -> Self {
        Self {
            live: self.live.take(),
            turn: self.turn.as_mut().map(|t| Box::new(t.scout())),
            ..self.copy()
        }
    }
    /// One that waits for what is not written yet.
    pub fn copy(&self) -> Self {
        Self {
            which: self.which,
            file: self.file.clone(),
            id: self.id,
            data: self.data,
            frames: self.frames,
            pieces: self.pieces.clone(),
            fresh: self.fresh,
            live: None,
            at: 0,
            ahead: Vec::with_capacity(AHEAD * 2),
            turn: self.turn.as_ref().map(|t| Box::new(t.copy())),
        }
    }
    /// Fill `out` with interleaved frames from `at` on.
    pub fn read(&mut self, at: u64, out: &mut [f32]) -> Result<()> {
        ensure!(
            at.checked_add(out.len() as u64 / 2)
                .is_some_and(|end| end <= self.frames),
            "Read past the end of the audio"
        );
        if self.turn.is_some() {
            return self.read_turned(at, out);
        }
        if self.fresh && pages::scouts() {
            // Whoever plays it has neither the time nor the files to make it.
            pages::openly(|| self.read_fresh(at, out))?;
            self.tell(at, out);
            return Ok(());
        }
        if pages::aside() {
            return self.fetch(at, out);
        }
        match self.fresh {
            true => self.read_fresh(at, out),
            false => self.read_ahead(at, out, self.frames - at),
        }
    }
    /// The same at another rate. What is converted is never converted in the
    /// callback of a device: a scout does it, and hands over the frames.
    fn read_turned(&mut self, at: u64, out: &mut [f32]) -> Result<()> {
        let Some(turn) = &mut self.turn else {
            return Ok(());
        };
        let scouts = pages::scouts();
        if pages::aside() && !scouts {
            return turn.read_told(&self.file, at, out);
        }
        // It goes its own way for as long as some of it is made here.
        let done = match turn.waits() {
            true => pages::openly(|| turn.read_live(at, out)),
            false => pages::openly(|| self.read_ahead(at, out, self.frames - at)),
        };
        done?;
        if let Some(turn) = self.turn.as_ref().filter(|_| scouts) {
            turn.tell(at, out);
        }
        Ok(())
    }
    /// The same where `left` frames from there on are written.
    fn read_ahead(&mut self, mut at: u64, mut out: &mut [f32], left: u64) -> Result<()> {
        let end = at + left;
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
                let n = (end - at).min(AHEAD as u64) as usize * 2;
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
    /// Its first frame in the file.
    pub fn first(&self) -> u64 {
        self.from
    }
    /// Frames that have been written.
    pub fn read(&self, at: u64, mut out: &mut [f32]) -> Result<()> {
        ensure!(
            at + out.len() as u64 / 2 <= self.len,
            "Read past the end of the audio"
        );
        let mut byte = (self.from + at) * 8;
        let mut bytes = [0u8; 1 << 13];
        while !out.is_empty() {
            let n = out.len().min(bytes.len() / 4);
            let bytes = &mut bytes[..n * 4];
            let file = &self.file.file;
            file.read_exact_at(bytes, byte).context("Truncated audio")?;
            let (part, rest) = out.split_at_mut(n);
            for (x, b) in part.iter_mut().zip(bytes.as_chunks::<4>().0) {
                *x = f32::from_le_bytes(*b);
            }
            (out, byte) = (rest, byte + n as u64 * 4);
        }
        Ok(())
    }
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
    fn push(
        &mut self,
        len: u64,
        from: u64,
        file: Option<Arc<Scratch>>,
        fresh: Option<Arc<Fresh>>,
    ) {
        if len == 0 {
            return;
        }
        let next = Piece {
            at: self.frames,
            len,
            from,
            file,
            fresh: fresh.filter(|f| !f.done()),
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
            self.push(n, p.from + skip, p.file, p.fresh);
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
        self.push(len, from, Some(tape.file.clone()), None);
        Ok(())
    }
    /// Go on with `len` frames that are written later.
    pub fn reserve(&mut self, len: u64) -> Result<Slot> {
        let file = match &self.scratch {
            Some(s) => s.clone(),
            None => self.scratch.insert(Scratch::new()?).clone(),
        };
        let from = file.len.fetch_add(len, Relaxed);
        self.push(len, from, Some(file.clone()), None);
        Ok(Slot { file, from, len })
    }
    /// A place for `len` frames that `settle` or others write later. They come
    /// in with `place`.
    pub fn aside(&mut self, len: u64) -> Result<Slot> {
        let (frames, pieces) = (self.frames, self.pieces.clone());
        let slot = self.reserve(len);
        (self.frames, self.pieces) = (frames, pieces);
        slot
    }
    /// Go on with `len` frames from `at` on of what is being written.
    pub fn place(&mut self, fresh: &Arc<Fresh>, slot: &Slot, at: u64, len: u64) {
        let file = Some(slot.file.clone());
        self.push(len, slot.from + at, file, Some(fresh.clone()));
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
            peaks: Peaks::default(),
            layout: Layout {
                base: Some(base),
                pieces: self.pieces,
                fine: self.fine,
            },
            _scratch: None,
            loaded: Default::default(),
            turned: Default::default(),
        };
        let (peaks, exact) = out.summary(&self.old)?;
        out.peaks = match exact {
            true => peaks.into(),
            false => Peaks::rough(peaks),
        };
        out.keep_turned(&self.old);
        Ok(out)
    }
}
impl Media {
    /// Peaks of the whole audio. Bins that read the same places in `old` keep
    /// their values, so a small change costs little. Also tells whether all of
    /// them are true, which they are not where audio is still being written.
    fn summary(&self, old: &Media) -> Result<(Vec<f32>, bool)> {
        let trusted = old.peaks.exact();
        let mut exact = true;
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
                let known = trusted || a.fresh.is_none() && b.fresh.is_none();
                let open = a.pending(at).is_some_and(|(f, x)| !f.written(x, x + a.at + a.len - at));
                if file && x == y && known && !open {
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
            // Of every piece in this window, where some of it is missing.
            let (mut from, mut most, mut open) = (at, 0f32, false);
            while from < at + len {
                let p = self.piece(from);
                let to = (p.at + p.len).min(at + len);
                let open_here = p.pending(from);
                if let Some((fresh, x)) = open_here.filter(|(f, x)| !f.written(*x, x + to - from)) {
                    most = most.max(fresh.guess(x, x + to - from));
                    open = true;
                }
                from = to;
            }
            if open {
                peaks.push(most);
                exact = false;
                at += len;
                continue;
            }
            let block = &mut block[..len as usize * 2];
            reader.read(at, block)?;
            peaks.push(block.iter().fold(0f32, |p, x| p.max(x.abs())));
            at += len;
        }
        Ok((peaks, exact))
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
