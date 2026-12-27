// SPDX-License-Identifier: GPL-3.0-or-later
//! Samples kept beside a track for its instrument. Each is a file of its own
//! that every revision shares, so an edit never copies them.
use super::*;
use crate::audio::instruments::{copied, Wave};
use std::{collections::HashMap, ops::Deref, sync::Mutex};

/// Samples in the order that an instrument names them.
pub type Bank = Vec<Arc<Media>>;
pub const MAX_SAMPLES: usize = 4096;
/// Longest part of a sample that is played from memory while keys are heard.
/// The audio callback cannot wait for a disk.
pub const LIVE: u64 = RATE as u64 * 300;

/// Decoded audio of a sample, read once and kept until `Media::rest`.
#[derive(Default)]
pub(super) struct Loaded {
    wave: Mutex<Option<Wave>>,
    live: Mutex<Option<Wave>>,
}
fn kept(slot: &Mutex<Option<Wave>>) -> std::sync::MutexGuard<'_, Option<Wave>> {
    // A reader that failed has left nothing half done.
    slot.lock().unwrap_or_else(|e| e.into_inner())
}

/// Part of a file, read by the system as it is needed.
struct Mapped {
    base: *mut u8,
    size: usize,
    data: *const f32,
    count: usize,
}
// SAFETY: the pages are private, read only, and stay until `drop`.
unsafe impl Send for Mapped {}
unsafe impl Sync for Mapped {}
impl Deref for Mapped {
    type Target = [f32];
    fn deref(&self) -> &[f32] {
        // SAFETY: `Mapped::new` has checked bounds and alignment.
        unsafe { std::slice::from_raw_parts(self.data, self.count) }
    }
}
extern "C" {
    fn mmap(at: *mut u8, size: usize, protect: i32, flags: i32, file: i32, offset: i64) -> *mut u8;
    fn munmap(at: *mut u8, size: usize) -> i32;
}
impl Mapped {
    /// None if the system cannot do it, or the samples are not aligned.
    fn new(file: &File, skip: u64, count: usize) -> Option<Self> {
        use std::os::fd::AsRawFd;
        const READ: i32 = 1;
        const PRIVATE: i32 = 2;
        let size = usize::try_from(file.metadata().ok()?.len()).ok()?;
        let skip = usize::try_from(skip).ok()?;
        let end = skip.checked_add(count.checked_mul(4)?)?;
        if end > size || !skip.is_multiple_of(4) || cfg!(target_endian = "big") {
            return None;
        }
        // SAFETY: a new private mapping of an open file. The file is the
        // session's own scratch copy, which nothing shortens.
        let base = unsafe {
            mmap(
                std::ptr::null_mut(),
                size,
                READ,
                PRIVATE,
                file.as_raw_fd(),
                0,
            )
        };
        if base as isize == -1 || base.is_null() {
            return None;
        }
        // SAFETY: `skip` is inside the mapping, and pages are aligned.
        let data = unsafe { base.add(skip) }.cast();
        Some(Self {
            base,
            size,
            data,
            count,
        })
    }
}
impl Drop for Mapped {
    fn drop(&mut self) {
        // SAFETY: made by `mmap` with this size, and no longer borrowed.
        unsafe { munmap(self.base, self.size) };
    }
}

impl Media {
    /// The frames for rendering. Long files are not copied into memory.
    pub fn wave(&self) -> Result<Wave> {
        let mut kept = kept(&self.loaded.wave);
        if let Some(w) = &*kept {
            return Ok(w.clone());
        }
        let mut wave = None;
        if !copied(self.frames) {
            let mut wav = WavReader::open(&self.path)?;
            wav.seek(0)?;
            let mut inner = wav.into_inner();
            // The samples start here, whatever has been read ahead.
            let skip = io::Seek::stream_position(&mut inner)?;
            let file = inner.into_inner();
            let mapped = Mapped::new(&file, skip, self.frames as usize * 2);
            wave = mapped.map(|m| Wave::File(Arc::new(m)));
        }
        let wave = match wave {
            Some(w) => w,
            None => Wave::Memory(self.samples(0, self.frames)?.into()),
        };
        Ok(kept.insert(wave).clone())
    }
    /// The frames for the audio callback, all in memory. A very long sample
    /// ends after its first five minutes there.
    pub fn live(&self) -> Result<Wave> {
        if copied(self.frames) {
            return self.wave();
        }
        let mut kept = kept(&self.loaded.live);
        if let Some(w) = &*kept {
            return Ok(w.clone());
        }
        let data = self.samples(0, self.frames.min(LIVE))?;
        Ok(kept.insert(Wave::Memory(data.into())).clone())
    }
    /// Let go of decoded audio. It is read again when it is needed.
    #[allow(dead_code)]
    pub fn rest(&self) {
        *kept(&self.loaded.wave) = None;
        *kept(&self.loaded.live) = None;
    }
    /// Decoded audio is in memory.
    #[allow(dead_code)]
    pub fn is_awake(&self) -> bool {
        kept(&self.loaded.wave).is_some() || kept(&self.loaded.live).is_some()
    }
}
impl Track {
    #[allow(dead_code)]
    pub fn rest(&self) {
        self.media.rest();
        self.bank.iter().for_each(|m| m.rest());
    }
}
pub fn waves(bank: &Bank) -> Result<Vec<Wave>> {
    bank.iter().map(|m| m.wave()).collect()
}
/// A sample file as it goes into a bank, with a name for it.
pub fn load(path: &Path) -> Result<(String, Arc<Media>)> {
    let t = import(path)?;
    Ok((t.lane.name, t.media))
}
impl Track {
    /// A clip as a sample of its own, with its fades and level, whatever its
    /// length.
    pub fn sample(&self, clip: usize) -> Result<Arc<Media>> {
        let c = self.lane.clips.get(clip).context("Select a clip")?;
        ensure!(!c.silent, "Select a clip that is not silenced");
        const PART: u64 = 1 << 16;
        let mut media = self.media.reader()?;
        let (mut block, mut scratch) =
            (vec![0f32; PART as usize * 2], vec![0f32; PART as usize * 2]);
        let t = create(String::new(), |out| {
            for from in (0..c.len).step_by(PART as usize) {
                let block = &mut block[..PART.min(c.len - from) as usize * 2];
                block.fill(0.);
                c.mix(&mut media, c.offset + from, block, &mut scratch)?;
                block.iter().try_for_each(|x| out.write_sample(*x))?;
            }
            Ok(())
        })?;
        Ok(t.media)
    }
}
/// Frames that were made or cut here, interleaved.
pub fn keep(frames: &[f32]) -> Result<Arc<Media>> {
    let t = create(String::new(), |out| {
        frames.iter().try_for_each(|x| Ok(out.write_sample(*x)?))
    })?;
    Ok(t.media)
}

/// How a project lists the samples of its tracks: sizes in bytes, and which
/// of them each track uses. Tracks often share them.
#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Listing {
    bytes: Vec<u64>,
    tracks: Vec<Vec<usize>>,
}
impl Listing {
    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }
    /// Sizes in bytes, in the order of the samples.
    pub fn sizes(&self) -> &[u64] {
        &self.bytes
    }
    pub fn resize(&mut self, bytes: Vec<u64>) {
        self.bytes = bytes;
    }
    pub fn new(tracks: &[Track]) -> (Self, Vec<Arc<Media>>) {
        let (mut out, mut all) = (Self::default(), vec![]);
        let mut index = HashMap::new();
        for t in tracks {
            let mine = t.bank.iter().map(|m| {
                *index.entry(Arc::as_ptr(m)).or_insert_with(|| {
                    all.push(m.clone());
                    out.bytes.push(m.bytes);
                    all.len() - 1
                })
            });
            out.tracks.push(mine.collect());
        }
        if all.is_empty() {
            out = Self::default();
        }
        (out, all)
    }
    /// Read the samples that follow the tracks and hand them out.
    pub fn read(self, input: &mut impl Read, tracks: &mut [Track]) -> Result<()> {
        ensure!(
            self.bytes.len() <= MAX_TRACKS * MAX_SAMPLES
                && self.tracks.iter().all(|t| t.len() <= MAX_SAMPLES)
                && (self.is_empty() || self.tracks.len() == tracks.len()),
            "Bad sample list"
        );
        let mut all = vec![];
        for bytes in self.bytes {
            ensure!(bytes <= MAX_MEDIA * 8 + 4096, "Sample too large");
            let mut file = NamedTempFile::new()?;
            ensure!(
                io::copy(&mut input.by_ref().take(bytes), &mut file)? == bytes,
                "Truncated project samples"
            );
            let path = file.path().to_owned();
            all.push(Arc::new(inspect(&path, Some(file.into_temp_path()))?));
        }
        for (t, mine) in tracks.iter_mut().zip(self.tracks) {
            for i in mine {
                t.bank
                    .push(all.get(i).context("Missing project sample")?.clone());
            }
        }
        for t in tracks {
            let lanes = t.lane.lanes().into_iter();
            let mut patches = lanes.filter_map(|l| l.sequence.as_ref()?.patch.as_ref());
            let frames: Vec<_> = t.bank.iter().map(|m| m.frames).collect();
            ensure!(
                patches.all(|p| p.fits(&frames)),
                "Missing sample for an instrument"
            );
        }
        Ok(())
    }
}
