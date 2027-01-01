// SPDX-License-Identifier: GPL-3.0-or-later
//! Rooms of a fixed size that frames go through, and the kernels they are read
//! with.
use super::super::*;
use std::sync::OnceLock;

/// Kernels by semitone of cutoff. Each is made once and then kept, so that
/// whoever asks for one again only reads it.
static KERNELS: [OnceLock<Sinc>; 64] = [const { OnceLock::new() }; 64];
/// The kernel for reading `step` source frames per frame.
pub(in super::super) fn kernel(step: f64) -> &'static Sinc {
    let i = (step.max(1.).xlog2() * 12. - 1e-6).ceil().max(0.) as usize;
    let i = i.min(KERNELS.len() - 1);
    KERNELS[i].get_or_init(|| Sinc::new(2f64.xpowf(i as f64 / 12.)))
}

/// Frames that are made and not taken away yet.
pub(in super::super) struct Out {
    data: Vec<f32>,
    /// Frames at the front that have been taken.
    gone: usize,
    room: usize,
}
impl Out {
    /// Room for so many frames.
    pub fn new(room: usize) -> Self {
        Self {
            data: Vec::with_capacity(room * 4),
            gone: 0,
            room,
        }
    }
    pub fn clear(&mut self) {
        self.data.clear();
        self.gone = 0;
    }
    pub fn len(&self) -> usize {
        self.data.len() / 2 - self.gone
    }
    pub fn all(&self) -> &[f32] {
        &self.data[self.gone * 2..]
    }
    /// Frames that still fit.
    pub fn free(&self) -> usize {
        self.room - self.len().min(self.room)
    }
    pub fn push(&mut self, x: [f32; 2]) {
        debug_assert!(self.data.len() + 2 <= self.room * 4);
        self.data.extend(x);
    }
    /// Take `n` frames from the front away.
    pub fn take(&mut self, n: usize) {
        self.gone += n.min(self.len());
        if self.gone >= self.room {
            self.data.copy_within(self.gone * 2.., 0);
            self.data.truncate(self.data.len() - self.gone * 2);
            self.gone = 0;
        }
    }
}

/// A window on the source, which moves along with what is asked for.
pub(in super::super) struct Slide {
    /// The source frame that the data begins with.
    base: i64,
    data: Vec<f32>,
    room: usize,
    /// Frames that are kept behind what was asked for last.
    past: usize,
}
impl Slide {
    /// For requests of up to `most` frames.
    pub fn new(most: usize) -> Self {
        // A few requests in a row are served by one read.
        let past = (most / 2).max(2048);
        let room = most * 2 + CHUNK + past;
        Self {
            base: 0,
            data: Vec::with_capacity(room * 2),
            room,
            past,
        }
    }
    /// Forget everything, as the source may be another one.
    pub fn clear(&mut self) {
        self.data.clear();
    }
    fn end(&self) -> i64 {
        self.base + self.data.len() as i64 / 2
    }
    /// Have the frames from `from` to `to` at hand.
    pub fn load(&mut self, feed: &mut Feed, from: i64, to: i64) -> Result<()> {
        if from >= self.base && to <= self.end() {
            return Ok(());
        }
        let need = (to - from) as usize;
        ensure!(
            need <= self.room - self.past,
            "Too much of the source at once"
        );
        let begin = from - self.past as i64;
        if from >= self.base && from <= self.end() && !self.data.is_empty() {
            // A little of what was is kept, as grains go back again.
            let gone = (begin - self.base).max(0) as usize;
            self.data.copy_within(gone * 2.., 0);
            self.data.truncate(self.data.len() - gone * 2);
            self.base += gone as i64;
        } else {
            // Backwards, what comes next lies before it.
            let back = match !self.data.is_empty() && from < self.base && to >= self.base {
                true => (self.room - need) as i64,
                false => 0,
            };
            self.data.clear();
            self.base = from - back;
        }
        let pos = self.end();
        let room = self.room as i64 - (pos - self.base);
        let more = (to - pos).max(CHUNK as i64).min(room);
        let had = self.data.len();
        self.data.resize(had + more as usize * 2, 0.);
        let read = feed.read(pos, &mut self.data[had..]);
        if read.is_err() {
            self.data.clear();
        }
        read
    }
    /// Loaded frames `from..from + n`.
    pub fn get(&self, from: i64, n: i64) -> &[f32] {
        let i = (from - self.base) as usize * 2;
        &self.data[i..i + n as usize * 2]
    }
    /// The source at a place that was counted from frame `from` on. Places are
    /// kept that way because the last bit of a fraction depends on it.
    pub fn at(&mut self, feed: &mut Feed, sinc: &Sinc, from: i64, x: f64) -> Result<[f32; 2]> {
        let whole = x.floor();
        let first = from + whole as i64 - sinc.half + 1;
        self.load(feed, first, first + sinc.half * 2)?;
        let taps = self.get(first, sinc.half * 2);
        Ok(sinc.mix(taps, x - whole))
    }
}
