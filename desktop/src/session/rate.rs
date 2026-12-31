// SPDX-License-Identifier: GPL-3.0-or-later
//! The rate that something counts its frames at. Whoever computes sound is given
//! one when it is prepared, and works out from it whatever is a number of
//! frames, or an amount for each frame.
use super::{MAX_FRAMES, RATE};
use crate::audio::exact::Exact;
use serde::{Deserialize, Serialize};

/// Frames in a second.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "u32", into = "u32")]
pub struct Rate(u32);
impl From<Rate> for u32 {
    fn from(rate: Rate) -> Self {
        rate.0
    }
}
impl TryFrom<u32> for Rate {
    type Error = &'static str;
    fn try_from(hz: u32) -> Result<Self, Self::Error> {
        let mut all = Self::ALL.into_iter();
        all.find(|r| r.0 == hz).ok_or("The engine has no such rate")
    }
}
impl Default for Rate {
    fn default() -> Self {
        Self::FILE
    }
}
impl Rate {
    /// The rate at which project files count their frames. All numbers of frames
    /// in the program that are written as such are meant for it.
    pub const FILE: Self = Self(RATE);
    /// Those that the engine can run at.
    pub const ALL: [Self; 6] = [
        Self(44_100),
        Self(RATE),
        Self(88_200),
        Self(96_000),
        Self(176_400),
        Self(192_000),
    ];

    pub const fn hz(self) -> u32 {
        self.0
    }
    pub const fn f32(self) -> f32 {
        self.0 as f32
    }
    pub const fn f64(self) -> f64 {
        self.0 as f64
    }
    pub const fn u64(self) -> u64 {
        self.0 as u64
    }
    pub const fn usize(self) -> usize {
        self.0 as usize
    }
    /// As in "44.1 kHz".
    pub fn name(self) -> String {
        format!("{} kHz", f64::from(self.0) / 1000.)
    }
    /// How many frames take as long as `n` at the rate of files, to the nearest.
    pub const fn of(self, n: usize) -> usize {
        self.long(n as u64) as usize
    }
    /// The same for long ones.
    pub const fn long(self, n: u64) -> u64 {
        if self.0 == RATE {
            return n;
        }
        ((n as u128 * self.0 as u128 + RATE as u128 / 2) / RATE as u128) as u64
    }
    /// How many times as long a window over the sound has to be, to see as much
    /// of it as at 44.1 or 48 kHz: a power of two.
    pub const fn fold(self) -> usize {
        match self.0 {
            0..=64_000 => 1,
            64_001..=128_000 => 2,
            _ => 4,
        }
    }
    /// The longest arrangement, in frames.
    pub const fn most(self) -> u64 {
        self.long(MAX_FRAMES)
    }
    /// So many frames for a time in milliseconds.
    pub fn ms(self, ms: f32) -> f32 {
        ms * self.f32() / 1000.
    }
    /// The highest frequency there is, less a little.
    pub const fn top(self) -> f64 {
        self.0 as f64 / 2. - 10.
    }
    /// How many times as many frames there are as at the rate of files.
    pub fn times(self) -> f64 {
        f64::from(self.0) / f64::from(RATE)
    }
    /// The share `k` of the way that is left, covered with every frame at the
    /// rate of files, as the share that takes the same time here.
    pub fn ease(self, k: f32) -> f32 {
        self.ease64(f64::from(k)).map_or(k, |k| k as f32)
    }
    pub fn eased(self, k: f64) -> f64 {
        self.ease64(k).unwrap_or(k)
    }
    /// As `ease`, for an amount that is another one with every frame.
    pub fn brisk(self, k: f32) -> f32 {
        if self == Self::FILE {
            return k;
        }
        let fold = self.fold();
        let mut left = (1. - k).max(0.);
        for _ in 0..fold.trailing_zeros() {
            left = left.sqrt();
        }
        let more = (fold as f64 / self.times()) as f32;
        1. - if more == 1. { left } else { left.xpowf(more) }
    }
    /// White noise is this much louder than at the rate of files, so that every
    /// part of the band has as much of it.
    pub fn noise(self) -> f32 {
        (self.times() as f32).sqrt()
    }
    /// A number drawn from -1 to 1 with every frame is above this one as often
    /// in a second as it is above `k` at the rate of files.
    pub fn seldom(self, k: f32) -> f32 {
        match self == Self::FILE {
            true => k,
            false => 1. - self.step(1. - k),
        }
    }
    /// A step of the same size with every frame at the rate of files, as the
    /// one that gets as far in the same time here.
    pub fn step(self, k: f32) -> f32 {
        k / self.times() as f32
    }
    /// What is left of something that keeps the share `k` with every frame at
    /// the rate of files.
    pub fn keep(self, k: f32) -> f32 {
        match self == Self::FILE {
            true => k,
            false => f64::from(k).xpowf(1. / self.times()) as f32,
        }
    }
    fn ease64(self, k: f64) -> Option<f64> {
        (self != Self::FILE && k < 1.).then(|| -((-k).xln_1p() / self.times()).xexp_m1())
    }
}

/// An amount for each frame that follows a setting. It is worked out again only
/// where the setting moves, since that takes a power at every other rate.
#[derive(Clone, Copy, Debug)]
pub struct Kept {
    from: f32,
    made: f32,
}
impl Kept {
    pub const fn new() -> Self {
        Self { from: 0., made: 0. }
    }
    /// As `Rate::keep`.
    pub fn keep(&mut self, rate: Rate, k: f32) -> f32 {
        if rate == Rate::FILE {
            return k;
        }
        if self.from != k {
            (self.from, self.made) = (k, rate.keep(k));
        }
        self.made
    }
    /// As `Rate::ease`.
    pub fn ease(&mut self, rate: Rate, k: f32) -> f32 {
        if rate == Rate::FILE {
            return k;
        }
        if self.from != k {
            (self.from, self.made) = (k, rate.ease(k));
        }
        self.made
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_changes_at_the_rate_of_files_and_time_stays_elsewhere() {
        for k in [0f32, 1e-7, 0.0002, 0.055, 0.15, 0.999, 1.] {
            assert_eq!(Rate::FILE.ease(k).to_bits(), k.to_bits());
            assert_eq!(Rate::FILE.keep(k).to_bits(), k.to_bits());
        }
        assert_eq!((Rate::FILE.of(1116), Rate::FILE.times()), (1116, 1.));
        let double = Rate(RATE * 2);
        assert_eq!((double.of(1116), double.times()), (2232, 2.));
        // Two steps there go as far as one here.
        for k in [0.0002f32, 0.055, 0.15, 0.9] {
            let half = double.ease(k);
            assert!((1. - (1. - half) * (1. - half) - k).abs() < 1e-6);
            assert!((double.keep(k).powi(2) - k).abs() < 1e-6);
            for rate in Rate::ALL {
                assert!((rate.brisk(k) - rate.ease(k)).abs() < 1e-6, "{rate:?} {k}");
            }
        }
        assert_eq!((double.ease(1.), double.ease(0.)), (1., 0.));
        assert_eq!(Rate(44_100).of(480), 441);
    }
}
