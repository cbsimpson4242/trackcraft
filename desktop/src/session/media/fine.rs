// SPDX-License-Identifier: GPL-3.0-or-later
//! The audio of a track for an engine at another rate than that of files.
//!
//! Whatever is edited, shown and stored as the audio of a track counts at the
//! rate of files. Beside that a stretch of it can keep the frames that it was
//! made of: those of a file that was imported, of a take or of a bounce, at the
//! rate of each. An engine at just that rate plays them as they are. Everything
//! else is converted when it is read, by the filter that exports use, and kept
//! in a scratch file, so that it happens once.
//!
//! What is converted depends on nothing but its place in the audio. So it makes
//! no difference who reads first, in what order or how much at a time, and two
//! threads that come to the same part write the same into it.
//!
//! Stretched sound that is still being written is converted as it is made, see
//! `flow.rs`, and the samples are the same once more.
use super::*;
use crate::{
    audio::rate::Kernel,
    session::{Grid, Rate},
};
use std::{
    collections::HashMap,
    sync::{
        atomic::Ordering::{Acquire, Release},
        Mutex,
    },
};

mod flow;
use flow::Flows;

/// Frames that are converted at a time.
const BLOCK: u64 = 4096;
/// Frames of an original around what is needed of it that a project keeps, so
/// that the filter finds the same there.
const AROUND: u64 = 2048;

/// Frames at a rate of their own.
#[derive(Clone)]
pub(in crate::session) struct Sheet {
    pub rate: Rate,
    pub(super) file: Arc<Scratch>,
}
impl Sheet {
    pub fn new(rate: Rate) -> Result<Self> {
        let file = Scratch::new()?;
        Ok(Self { rate, file })
    }
    /// To write interleaved floats to its end.
    pub fn file(&self) -> Result<File> {
        Ok(self.file.file.try_clone()?)
    }
    /// Interleaved frames. There is silence before the first and after the last.
    fn read(&self, at: i64, out: &mut [f32]) -> Result<()> {
        out.fill(0.);
        let lead = at.min(0).unsigned_abs().min(out.len() as u64 / 2);
        let from = (at + lead as i64) as u64 * 8;
        let out = &mut out[lead as usize * 2..];
        let mut bytes = vec![0; out.len() * 4];
        let mut got = 0;
        while got < bytes.len() {
            match self.file.file.read_at(&mut bytes[got..], from + got as u64)? {
                0 => break,
                n => got += n,
            }
        }
        for (x, b) in out.iter_mut().zip(bytes[..got].as_chunks::<4>().0) {
            *x = f32::from_le_bytes(*b);
        }
        Ok(())
    }
}

/// A stretch of a track's audio that has its original frames.
#[derive(Clone)]
pub(in crate::session) struct Fine {
    /// In frames of files.
    pub at: u64,
    pub len: u64,
    /// The frame of the original for the first one of the media, counting at
    /// the rate of the original.
    pub shift: i64,
    pub sheet: Sheet,
}
impl Fine {
    fn end(&self) -> u64 {
        self.at + self.len
    }
    /// The part of it from `from` to `to`, which lies at `at` in other media.
    pub fn moved(&self, (from, to): (u64, u64), at: u64) -> Option<Self> {
        let (a, b) = (from.max(self.at), to.min(self.end()));
        let long = |x| self.sheet.rate.long(x) as i64;
        (a < b).then(|| Self {
            at: at + a - from,
            len: b - a,
            shift: self.shift + long(a) - long(at + a - from),
            sheet: self.sheet.clone(),
        })
    }
    fn follows(&self, next: &Self) -> bool {
        self.end() == next.at
            && self.shift == next.shift
            && Arc::ptr_eq(&self.sheet.file, &next.sheet.file)
    }
    pub fn push(self, all: &mut Vec<Self>) {
        match all.last_mut() {
            Some(last) if last.follows(&self) => last.len += self.len,
            _ => all.push(self),
        }
    }
}

/// Converted parts of a track's audio at one rate.
pub(in crate::session) struct Cache {
    rate: Rate,
    /// One more than the place of each block in the file, or nothing.
    blocks: Box<[AtomicU64]>,
    file: Arc<Scratch>,
    /// For whoever gets its frames without the file, see `audio/live/pages.rs`.
    number: u64,
}
pub(in crate::session) type Caches = Mutex<Vec<Arc<Cache>>>;

/// How many frames there are at a rate, with room for a clip that ends on the
/// next one.
fn length(frames: u64, rate: Rate) -> u64 {
    rate.long(frames) + 2
}
fn kernel(from: Rate, to: Rate) -> Result<Arc<Kernel>> {
    /// By the rate that it takes and the one that it gives.
    type Known = HashMap<(Rate, Rate), Arc<Kernel>>;
    static ALL: Mutex<Option<Known>> = Mutex::new(None);
    let mut all = ALL.lock().unwrap_or_else(|e| e.into_inner());
    let all = all.get_or_insert_with(HashMap::new);
    if let Some(k) = all.get(&(from, to)) {
        return Ok(k.clone());
    }
    let new = Kernel::new(from.hz(), to.hz())?;
    all.insert((from, to), new.clone());
    Ok(new)
}

impl Media {
    /// Reads it for an engine at `rate`, whose frames these are then.
    pub fn reader_at(&self, rate: Rate) -> Result<Reader> {
        let plain = self.reader()?;
        if rate == self.rate {
            return Ok(plain);
        }
        let frames = length(self.frames, rate);
        let mut fine = vec![];
        for f in &self.layout.fine {
            let kernel = match f.sheet.rate == rate {
                true => None,
                false => Some(kernel(f.sheet.rate, rate)?),
            };
            fine.push((f.clone(), kernel));
        }
        Ok(Reader {
            frames,
            turn: Some(Box::new(Turn {
                rate,
                kernel: kernel(self.rate, rate)?,
                cache: self.cache(rate)?,
                fine,
                plain: Reader { frames: self.frames, ..plain },
                flows: None,
            })),
            // The one inside reads the files.
            ..Reader::plain(wave::open(&self.path)?)
        })
    }
    fn cache(&self, rate: Rate) -> Result<Arc<Cache>> {
        let mut all = self.turned.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = all.iter().find(|c| c.rate == rate) {
            return Ok(c.clone());
        }
        let n = length(self.frames, rate).div_ceil(BLOCK);
        let new = Arc::new(Cache {
            rate,
            blocks: (0..n).map(|_| AtomicU64::new(0)).collect(),
            file: Scratch::new()?,
            number: pages::number(),
        });
        all.push(new.clone());
        Ok(new)
    }
    /// Convert what lies there, before somebody waits for it. Ends when it is
    /// told to.
    pub fn warm(&self, rate: Rate, (from, to): (u64, u64), stop: &dyn Fn() -> bool) -> Result<()> {
        if rate == self.rate {
            return Ok(());
        }
        let reader = self.reader_at(rate)?;
        let Some(turn) = reader.turn else {
            return Ok(());
        };
        let end = length(to.min(self.frames), rate);
        let mut block = vec![];
        for b in rate.long(from) / BLOCK..end.div_ceil(BLOCK) {
            if stop() {
                break;
            }
            // Nobody waits here for what is still being written.
            if turn.cache.at(b).is_none() && !turn.unwritten(b) {
                turn.make(b, &mut block)?;
            }
        }
        Ok(())
    }
    /// Whether two of them read the same between two places.
    fn alike(&self, old: &Self, mut from: u64, to: u64) -> bool {
        let to = to.min(self.frames.max(old.frames));
        let cut = |m: &Self| {
            let inside = m.layout.fine.iter().filter_map(|f| f.moved((from, to), from));
            let all = inside.map(|f| (f.at, f.len, f.shift, f.sheet.file.id));
            all.collect::<Vec<_>>()
        };
        if cut(self) != cut(old) {
            return false;
        }
        while from < to {
            if from >= self.frames || from >= old.frames {
                return false;
            }
            let (a, b) = (self.piece(from), old.piece(from));
            let id = |p: &Piece| p.file.as_ref().map_or(0, |f| f.id);
            if id(&a) != id(&b) || a.from + from - a.at != b.from + from - b.at {
                return false;
            }
            from = (a.at + a.len).min(b.at + b.len);
        }
        true
    }
    /// All of a stretch is there in the frames of a rate, and not converted.
    pub(in crate::session) fn has_at(&self, rate: Rate, from: u64, len: u64) -> bool {
        let (mut at, end) = (from, from.saturating_add(len).min(self.frames));
        if rate == self.rate {
            return true;
        }
        for f in self.layout.fine.iter().filter(|f| f.sheet.rate == rate) {
            if f.at <= at {
                at = at.max(f.end());
            }
        }
        at >= end
    }
    /// The same stretches of both have originals at the same rates. Where the
    /// audio is the same as well, those are too.
    pub(in crate::session) fn as_fine(&self, other: &Self, from: u64, to: u64) -> bool {
        let cut = |m: &Self| {
            let inside = m.layout.fine.iter().filter_map(|f| f.moved((from, to), from));
            inside.map(|f| (f.at, f.len, f.sheet.rate)).collect::<Vec<_>>()
        };
        cut(self) == cut(other)
    }
    /// Go on with what was converted of the media that this was made from.
    pub(super) fn keep_turned(&mut self, old: &Self) {
        let all = old.turned.lock().unwrap_or_else(|e| e.into_inner());
        let mut new = vec![];
        for c in all.iter() {
            let Ok(k) = kernel(self.rate, c.rate) else { continue };
            // Originals at a higher rate reach less far, and those at a lower
            // one no farther than this.
            let reach = k.context() as u64 * 2 + 2;
            let n = length(self.frames, c.rate).div_ceil(BLOCK);
            let mut held = 0;
            let blocks: Box<[AtomicU64]> = (0..n)
                .map(|b| {
                    let known = c.at(b).filter(|_| {
                        let place = |x: u64| c.rate.back(x);
                        let from = place(b * BLOCK).saturating_sub(reach);
                        self.alike(old, from, place((b + 1) * BLOCK) + reach)
                    });
                    held += known.is_some() as u64;
                    AtomicU64::new(known.map_or(0, |at| at + 1))
                })
                .collect();
            let used = c.file.len.load(Relaxed);
            if held > 0 && used < held * BLOCK * 2 + SLACK {
                new.push(Arc::new(Cache {
                    rate: c.rate,
                    blocks,
                    file: c.file.clone(),
                    number: pages::number(),
                }));
            }
        }
        self.turned = Mutex::new(new);
    }
}
impl Cache {
    fn at(&self, block: u64) -> Option<u64> {
        let place = self.blocks.get(block as usize)?.load(Acquire);
        place.checked_sub(1)
    }
}

/// What a reader at another rate reads through.
pub(super) struct Turn {
    rate: Rate,
    kernel: Arc<Kernel>,
    cache: Arc<Cache>,
    fine: Vec<(Fine, Option<Arc<Kernel>>)>,
    plain: Reader,
    /// What converts sound that may have to be made as it plays.
    flows: Option<Flows>,
}
impl Turn {
    /// See `Reader::same`.
    pub fn same(&self, other: &Self, from: u64, to: u64) -> bool {
        // As far as the conversion reaches around them.
        let reach = self.kernel.context() as u64 * 2 + 2;
        let end = self.plain.frames.max(other.plain.frames);
        let from = self.rate.back(from).saturating_sub(reach);
        let to = (self.rate.back(to) + reach).min(end);
        fn cut(t: &Turn, r: (u64, u64)) -> impl Iterator<Item = (u64, u64, i64, u64)> + '_ {
            let inside = t.fine.iter().filter_map(move |(f, _)| f.moved(r, r.0));
            inside.map(|f| (f.at, f.len, f.shift, f.sheet.file.id))
        }
        let range = (from, to);
        self.rate == other.rate
            && cut(self, range).eq(cut(other, range))
            && self.plain.same(&other.plain, from, to)
    }
    /// One that waits for what is not written yet.
    pub fn copy(&self) -> Self {
        Self {
            rate: self.rate,
            kernel: self.kernel.clone(),
            cache: self.cache.clone(),
            fine: self.fine.clone(),
            plain: self.plain.copy(),
            flows: None,
        }
    }
    /// See `Reader::scout`.
    pub fn scout(&mut self) -> Self {
        Self {
            plain: self.plain.scout(),
            flows: self.flows.take(),
            ..self.copy()
        }
    }
    /// Hand over what was read from `at` on.
    pub fn tell(&self, at: u64, all: &[f32]) {
        pages::tell(pages::made(self.cache.number), at * 8, all);
    }
    /// Read what somebody has handed over.
    pub fn read_told(&self, file: &File, mut at: u64, out: &mut [f32]) -> Result<()> {
        let mut bytes = [0u8; 1 << 13];
        for out in out.chunks_mut(bytes.len() / 4) {
            let bytes = &mut bytes[..out.len() * 4];
            let number = pages::made(self.cache.number);
            pages::read_exact_at(file, number, bytes, at * 8)?;
            for (x, b) in out.iter_mut().zip(bytes.as_chunks::<4>().0) {
                *x = f32::from_le_bytes(*b);
            }
            at += out.len() as u64 / 2;
        }
        Ok(())
    }
    /// Whether a block needs sound that is not written yet.
    fn unwritten(&self, block: u64) -> bool {
        let (from, len) = self.kernel.span(block * BLOCK, BLOCK);
        let to = (from + len as i64).max(0) as u64;
        self.plain.unwritten(from.max(0) as u64, to)
    }
    /// Frames from `at` on, which are all inside.
    pub fn read(&self, mut at: u64, mut out: &mut [f32]) -> Result<()> {
        let mut made = vec![];
        while !out.is_empty() {
            let (b, skip) = (at / BLOCK, at % BLOCK);
            let n = (out.len() as u64 / 2).min(BLOCK - skip);
            let (part, rest) = out.split_at_mut(n as usize * 2);
            match self.cache.at(b) {
                Some(place) => self.kept(place + skip, part)?,
                None => {
                    self.make(b, &mut made)?;
                    part.copy_from_slice(&made[skip as usize * 2..][..part.len()]);
                }
            }
            (out, at) = (rest, at + n);
        }
        Ok(())
    }
    fn kept(&self, at: u64, out: &mut [f32]) -> Result<()> {
        let mut bytes = [0u8; 1 << 13];
        let mut byte = at * 8;
        for out in out.chunks_mut(bytes.len() / 4) {
            let bytes = &mut bytes[..out.len() * 4];
            let file = &self.cache.file.file;
            file.read_exact_at(bytes, byte).context("Truncated audio")?;
            for (x, b) in out.iter_mut().zip(bytes.as_chunks::<4>().0) {
                *x = f32::from_le_bytes(*b);
            }
            byte += bytes.len() as u64;
        }
        Ok(())
    }
    /// Work out a block and keep it.
    fn make(&self, block: u64, out: &mut Vec<f32>) -> Result<()> {
        out.clear();
        out.resize(BLOCK as usize * 2, 0.);
        let (from, to) = (block * BLOCK, (block + 1) * BLOCK);
        let long = |x| self.rate.long(x);
        let mut at = from;
        for (f, kernel) in &self.fine {
            let (a, b) = (long(f.at).max(at), long(f.end()).min(to));
            if a >= b {
                continue;
            }
            self.plainly(at, &mut out[(at - from) as usize * 2..(a - from) as usize * 2])?;
            let part = &mut out[(a - from) as usize * 2..(b - from) as usize * 2];
            match kernel {
                None => f.sheet.read(a as i64 + f.shift, part)?,
                Some(k) => {
                    let read = |x: i64, y: &mut [f32]| f.sheet.read(x + f.shift, y);
                    k.render(a, part, read)?;
                }
            }
            at = b;
        }
        self.plainly(at, &mut out[(at - from) as usize * 2..])?;
        let file = &self.cache.file;
        let place = file.len.fetch_add(BLOCK, Relaxed);
        let bytes: Vec<u8> = out.iter().flat_map(|x| x.to_le_bytes()).collect();
        // Without room for it, it is worked out again the next time.
        if file.file.write_all_at(&bytes, place * 8).is_ok() {
            self.cache.blocks[block as usize].store(place + 1, Release);
        }
        Ok(())
    }
    /// What has no original.
    fn plainly(&self, at: u64, out: &mut [f32]) -> Result<()> {
        let frames = self.plain.frames as i64;
        self.kernel.render(at, out, |from, out| {
            out.fill(0.);
            let lead = (-from).clamp(0, out.len() as i64 / 2);
            let n = (frames - from - lead).clamp(0, out.len() as i64 / 2 - lead);
            if n == 0 {
                return Ok(());
            }
            let part = &mut out[lead as usize * 2..(lead + n) as usize * 2];
            let from = (from + lead) as u64;
            self.plain.settle(from, from + n as u64)?;
            self.plain.fetch(from, part)
        })
    }
}

/// What a project file says about the originals of one track's audio. Their
/// frames stand behind everything else, as 32-bit floats in stereo.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::session) struct Listing {
    pub track: usize,
    /// The audio of a track that has notes as well.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tape: bool,
    pub rate: Rate,
    /// Frames that are stored.
    pub frames: u64,
    /// Stretches: where and how long in frames of files, and `Fine::shift`.
    pub parts: Vec<(u64, u64, i64)>,
}
impl Media {
    /// What has to be stored of its originals, by rate, and from where.
    pub(in crate::session) fn originals(&self, track: usize, tape: bool) -> Vec<(Listing, Vec<Fine>)> {
        let mut out: Vec<(Listing, Vec<Fine>)> = vec![];
        for f in &self.layout.fine {
            let rate = f.sheet.rate;
            let i = out.iter().position(|(l, _)| l.rate == rate).unwrap_or_else(|| {
                let l = Listing {
                    track,
                    tape,
                    rate,
                    frames: 0,
                    parts: vec![],
                };
                out.push((l, vec![]));
                out.len() - 1
            });
            let (l, all) = &mut out[i];
            let (from, to) = around(f);
            // The part begins so many frames into what is stored.
            l.parts.push((f.at, f.len, l.frames as i64 - from + f.shift));
            l.frames += (to - from) as u64;
            all.push(f.clone());
        }
        out
    }
    /// Take back what a project had stored.
    pub(in crate::session) fn with_originals(&mut self, l: &Listing, sheet: Sheet) -> Result<()> {
        let mut last = 0;
        for &(at, len, shift) in &l.parts {
            ensure!(
                len > 0 && at >= last && len <= self.frames && at <= self.frames - len,
                "Invalid original audio"
            );
            last = at + len;
            self.layout.fine.push(Fine {
                at,
                len,
                shift,
                sheet: sheet.clone(),
            });
        }
        self.layout.fine.sort_by_key(|f| f.at);
        let mut pairs = self.layout.fine.windows(2);
        ensure!(pairs.all(|w| w[0].end() <= w[1].at), "Invalid original audio");
        Ok(())
    }
    /// If all of it is one original at this rate: how many frames of that make
    /// it up when they are converted as a file is.
    pub(in crate::session) fn original_at(&self, rate: Rate) -> Option<u64> {
        let [f] = &self.layout.fine[..] else {
            return None;
        };
        if f.sheet.rate != rate || (f.at, f.len) != (0, self.frames) {
            return None;
        }
        let kernel = kernel(rate, self.rate).ok()?;
        let near = rate.long(self.frames);
        // Rather a silent frame too many than one too few.
        let all = [near, near + 1, near.saturating_sub(1)];
        all.into_iter().find(|n| kernel.length(*n) == self.frames)
    }
    /// Some of it came from another rate, and those frames are kept beside it.
    pub(in crate::session) fn has_original(&self) -> bool {
        !self.layout.fine.is_empty()
    }
    /// Its first frames are those of an original that begins with them.
    pub(in crate::session) fn set_original(&mut self, sheet: Sheet) {
        self.layout.fine = vec![Fine {
            at: 0,
            len: self.frames,
            shift: 0,
            sheet,
        }];
    }
}
/// The frames of an original that are needed for a stretch.
fn around(f: &Fine) -> (i64, i64) {
    let long = |x| f.sheet.rate.long(x) as i64 + f.shift;
    (long(f.at) - AROUND as i64, long(f.end()) + AROUND as i64)
}
/// Write what `originals` has listed.
pub(in crate::session) fn store<W: Write>(all: &[Fine], out: &mut W) -> Result<()> {
    let mut block = vec![0f32; 1 << 14];
    for f in all {
        let (from, to) = around(f);
        let mut at = from;
        while at < to {
            let n = ((to - at) as usize).min(block.len() / 2);
            let block = &mut block[..n * 2];
            f.sheet.read(at, block)?;
            for x in block {
                out.write_all(&x.to_le_bytes())?;
            }
            at += n as i64;
        }
    }
    Ok(())
}
/// Read them again.
pub(in crate::session) fn load(l: &Listing, input: &mut impl Read) -> Result<Sheet> {
    ensure!(
        l.rate != Rate::FILE && l.frames <= l.rate.long(MAX_MEDIA) * 2 && !l.parts.is_empty(),
        "Invalid original audio"
    );
    let sheet = Sheet::new(l.rate)?;
    let mut out = BufWriter::with_capacity(1 << 16, sheet.file()?);
    let mut left = l.frames as usize * 8;
    let mut bytes = vec![0; 1 << 16];
    while left > 0 {
        let bytes = &mut bytes[..left.min(1 << 16)];
        input.read_exact(bytes).context("Truncated project audio")?;
        let mut all = bytes.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b));
        ensure!(all.all(f32::is_finite), "Non-finite sample in audio");
        out.write_all(bytes)?;
        left -= bytes.len();
    }
    out.flush()?;
    Ok(sheet)
}

impl Media {
    /// The originals of a part that was copied out of other media to `at`.
    pub(in crate::session) fn bring(&mut self, from: &Self, (a, b): (u64, u64), at: u64) {
        let all = from.layout.fine.iter().filter_map(|f| f.moved((a, b), at));
        self.layout.fine.extend(all);
        self.layout.fine.sort_by_key(|f| f.at);
    }
}
impl Build {
    /// Silence until the audio may go on with a recording from its frame `from`
    /// on, so that an engine at the rate of the recording finds every frame of
    /// it just where it was. The rates may have a frame in common only now and
    /// then, which takes up to 159 frames.
    pub fn settle(&mut self, tape: &Tape, from: i64) -> Result<()> {
        let Some((sheet, begun)) = &tape.fine else {
            return Ok(());
        };
        let grid = |at: i64| Grid::new(sheet.rate, at);
        let first = begun.at.load(Relaxed) as i64 + from;
        let n = (0..160).find(|n| grid(first - (self.frames + n) as i64) == grid(0));
        match n {
            None | Some(0) => Ok(()),
            Some(n) => self.reserve(n)?.rest(),
        }
    }
    /// The originals of a part that was copied out of other media to `at`.
    pub fn bring(&mut self, from: &Media, (a, b): (u64, u64), at: u64) {
        for f in &from.layout.fine {
            if let Some(f) = f.moved((a, b), at) {
                self.fine.push(f);
            }
        }
        self.fine.sort_by_key(|f| f.at);
    }
}

impl Tape {
    /// Fill in the frames for the project from those of the engine, which are
    /// all there. The first one is frame `at` of the project, just when the
    /// engine had it.
    pub fn derive(&self, at: u64, frames: u64) -> Result<()> {
        let Some((sheet, _)) = &self.fine else {
            return Ok(());
        };
        let own = sheet.rate.long(at);
        self.begins(at, own);
        let kernel = kernel(sheet.rate, Rate::FILE)?;
        let mut out = BufWriter::with_capacity(1 << 16, self.file()?);
        let mut pcm = vec![];
        for from in (0..frames).step_by(BLOCK as usize) {
            pcm.clear();
            pcm.resize((frames - from).min(BLOCK) as usize * 2, 0.);
            let read = |x: i64, y: &mut [f32]| sheet.read(x - own as i64, y);
            kernel.render(at + from, &mut pcm, read)?;
            for x in &pcm {
                out.write_all(&x.to_le_bytes())?;
            }
        }
        Ok(out.flush()?)
    }
}

#[cfg(test)]
mod tests;
