// SPDX-License-Identifier: GPL-3.0-or-later
//! Gains that go to another value in a moment instead of at once, so that what
//! somebody sets while a song plays is not heard as a click. They begin where
//! they are first aimed at, so a mix in which nothing is set never moves one.

/// How far a fade has got after this part of its time, 0 to 1. It sets out and
/// arrives without a corner. A straight line has one at each end, as large as
/// the sound at that frame over the frames of the fade, so whether it is heard
/// would depend on where in its wave the sound is at that moment.
#[inline]
pub fn rounded(part: f32) -> f32 {
    part * part * (3.0 - 2.0 * part)
}

/// Some gains that go together, with a place on their way for every frame. It
/// does not depend on how many frames are made at once.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glide<const N: usize> {
    from: [f64; N],
    /// None before the first aim.
    to: Option<[f64; N]>,
    at: u32,
    len: u32,
}

impl<const N: usize> Glide<N> {
    /// One that takes `len` frames from one place to the next.
    pub fn new(len: usize) -> Self {
        let len = len.max(1) as u32;
        Self {
            from: [0.0; N],
            to: None,
            at: len,
            len,
        }
    }
    /// Where it goes from the next frame on.
    pub fn aim(&mut self, to: [f64; N]) {
        match self.to {
            None => {}
            Some(now) if now == to => return,
            Some(_) => {
                self.from = self.now();
                self.at = 0;
            }
        }
        self.to = Some(to);
    }
    /// Stand at a place.
    pub fn hold(&mut self, at: [f64; N]) {
        (self.to, self.at) = (Some(at), self.len);
    }
    /// Begin again at the next aim.
    pub fn forget(&mut self) {
        (self.to, self.at) = (None, self.len);
    }
    /// Go on from where another one is.
    pub fn follow(&mut self, old: &Self) {
        if old.to.is_some() {
            // One of another length would leap to another place.
            *self = match self.len == old.len {
                true => *old,
                false => Self {
                    from: old.now(),
                    to: Some(old.now()),
                    at: self.len,
                    ..*self
                },
            };
        }
    }
    pub fn moving(&self) -> bool {
        self.at < self.len
    }
    /// Whether one of them is open, or still closes.
    pub fn open(&self) -> bool {
        self.moving() || self.to.is_some_and(|to| to.iter().any(|g| *g != 0.0))
    }
    /// Where it is, if it was ever aimed.
    pub fn place(&self) -> Option<[f64; N]> {
        self.to.map(|_| self.now())
    }
    fn now(&self) -> [f64; N] {
        let to = self.to.unwrap_or(self.from);
        if !self.moving() {
            return to;
        }
        let part = f64::from(self.at) / f64::from(self.len);
        std::array::from_fn(|i| self.from[i] + (to[i] - self.from[i]) * part)
    }
    /// Leave out so many frames, which somebody else took.
    pub fn pass(&mut self, frames: usize) {
        self.at = self.at.saturating_add(frames as u32).min(self.len);
    }
    /// The gains of the next frame.
    #[allow(clippy::should_implement_trait)] // It never ends.
    pub fn next(&mut self) -> [f64; N] {
        self.at = (self.at + 1).min(self.len);
        self.now()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fade_sets_out_and_arrives_without_a_corner() {
        assert_eq!((rounded(0.0), rounded(1.0)), (0.0, 1.0));
        let all: Vec<f32> = (-2..=258).map(|i| rounded((i as f32 / 256.0).clamp(0.0, 1.0))).collect();
        assert!(all.windows(2).all(|w| w[0] <= w[1]));
        // A straight line has corners of 1 / 256 at its ends.
        let corner = |w: &[f32]| (w[2] - 2.0 * w[1] + w[0]).abs();
        assert!(all.windows(3).all(|w| corner(w) < 1e-4));
        // One way and back come to the whole, so two sounds may cross over.
        assert!((0..=256).all(|i| (rounded(i as f32 / 256.0) + rounded(1.0 - i as f32 / 256.0) - 1.0).abs() < 1e-6));
    }
    #[test]
    fn a_glide_begins_at_rest_and_arrives_at_the_value_itself() {
        let mut g = Glide::<1>::new(4);
        assert!(!g.moving() && !g.open() && g.place().is_none());
        g.aim([0.3]);
        assert!(!g.moving() && g.open() && g.next() == [0.3]);
        g.aim([0.0]);
        let all: Vec<f64> = (0..5).map(|_| g.next()[0]).collect();
        assert!(all.windows(2).all(|w| w[1] <= w[0]) && all[3..] == [0.0, 0.0]);
        assert!((all[0] - 0.225).abs() < 1e-12 && !g.open());
        // Another aim on the way goes on from there.
        g.aim([1.0]);
        g.next();
        g.next();
        g.aim([0.5]);
        assert_eq!(g.place(), Some([0.5]));
        assert!(g.moving());
    }
}
