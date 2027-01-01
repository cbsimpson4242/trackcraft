// SPDX-License-Identifier: GPL-3.0-or-later
//! Playing a sound as pieces of its source, each at the source's own speed in
//! the pitched signal, one blended into the next.
use super::{steps::Slide, *};

/// Source that is played from `from` on, once it has replaced the piece before
/// at `to`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Piece {
    /// Pitched frames of the blend.
    pub from: f64,
    pub to: f64,
    /// Source frame of the part less pitched frame.
    pub shift: f64,
    /// How alike the two are over the blend, from -1 to 1.
    pub like: f32,
}
/// Shares of what comes and of what goes, `w` into a blend. They keep the
/// level even whether the two are alike or strangers to each other.
pub(super) fn shares(w: f32, like: f32) -> (f32, f32) {
    let v = 1. - w;
    let g = 1. / (w * w + v * v + 2. * like * w * v).max(0.3).sqrt();
    (w * g, v * g)
}

/// The source of one part, for comparing what two places of it sound like.
pub(super) struct Tape<'a, 'b> {
    feed: &'a mut Feed<'b>,
    slides: &'a mut [Slide; 2],
    zero: i64,
}
impl<'a, 'b> Tape<'a, 'b> {
    pub fn new(feed: &'a mut Feed<'b>, slides: &'a mut [Slide; 2], zero: i64) -> Self {
        Self { feed, slides, zero }
    }
    /// Have the frames of the part from `a` to `b` at hand, once for what ends
    /// and once for where it may go on.
    pub fn load(&mut self, which: usize, a: i64, b: i64) -> Result<()> {
        self.slides[which].load(self.feed, self.zero + a, self.zero + b)
    }
    pub fn get(&self, which: usize, from: i64, n: i64) -> &[f32] {
        self.slides[which].get(self.zero + from, n)
    }
    /// How alike `n` frames at two places are, from -1 to 1.
    pub fn alike(&mut self, a: i64, b: i64, n: i64) -> Result<f32> {
        self.load(0, a, a + n)?;
        self.load(1, b, b + n)?;
        let (x, y) = (self.get(0, a, n), self.get(1, b, n));
        let own = similarity(x, x);
        Ok((similarity(x, y) / own.max(1e-9)).clamp(-1., 1.))
    }
}
