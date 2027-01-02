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
    /// The frame of files that is nearest to one here. The other way round is
    /// `long`, which is monotone: what comes later never comes sooner here.
    pub const fn back(self, n: u64) -> u64 {
        if self.0 == RATE {
            return n;
        }
        ((n as u128 * RATE as u128 + self.0 as u128 / 2) / self.0 as u128) as u64
    }
    /// The first frame of files that is no sooner than one here. What is drawn
    /// at a moment goes by this, as whatever comes with a beat comes on the
    /// first frame behind it: so the same is drawn at nearly every rate.
    pub const fn due(self, n: u64) -> u64 {
        (n as u128 * RATE as u128).div_ceil(self.0 as u128) as u64
    }
    /// `long` for places that may lie before the start.
    pub const fn signed(self, n: i64) -> i64 {
        if self.0 == RATE {
            return n;
        }
        let all = n as i128 * self.0 as i128 + RATE as i128 / 2;
        all.div_euclid(RATE as i128) as i64
    }
    /// So many frames of files take a whole number of frames here, and no fewer
    /// do.
    const fn turn(self) -> u64 {
        let (mut a, mut b) = (RATE, self.0);
        while b > 0 {
            (a, b) = (b, a % b);
        }
        (RATE / a) as u64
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
    /// The rate at which there is no more above what is heard than at that of
    /// files: this one without its `fold`.
    pub const fn base(self) -> Self {
        Self(self.0 / self.fold() as u32)
    }
    /// What makes a share of this rate one of the rate of files. A limit that is
    /// there so that nothing folds back goes by that share, or a sound would get
    /// brighter with the rate. Lower rates do have less room.
    pub fn room(self) -> f32 {
        (self.f32() / Self::FILE.f32()).max(1.)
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

/// How the frames of a clip's source are counted at another rate.
///
/// A place on the timeline goes to the frame there that is nearest to it. Where
/// frames count from the first one of a source, that has to come out as if they
/// counted from the start of the timeline: else two halves of a clip would not
/// meet, or a note would lie a frame before the clip that it begins. So this
/// knows where its source starts, as far as it matters: which part of a frame
/// is left there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Grid {
    rate: Rate,
    phase: u32,
}
impl From<Rate> for Grid {
    /// For what counts from the start of the timeline.
    fn from(rate: Rate) -> Self {
        Self { rate, phase: 0 }
    }
}
impl Grid {
    /// For a source whose first frame lies there on the timeline, which may be
    /// before its start.
    pub const fn new(rate: Rate, zero: i64) -> Self {
        Self {
            rate,
            phase: zero.rem_euclid(rate.turn() as i64) as u32,
        }
    }
    /// For a source that begins so many frames of files further on.
    pub const fn later(self, by: i64) -> Self {
        Self::new(self.rate, self.phase as i64 + by)
    }
    pub const fn rate(self) -> Rate {
        self.rate
    }
    /// The frame that one of files is.
    pub const fn to(self, x: u64) -> u64 {
        if self.rate.0 == RATE {
            return x;
        }
        let phase = self.phase as u64;
        self.rate.long(x + phase) - self.rate.long(phase)
    }
    pub const fn signed(self, x: i64) -> i64 {
        if self.rate.0 == RATE {
            return x;
        }
        let phase = self.phase as i64;
        self.rate.signed(x + phase) - self.rate.signed(phase)
    }
    /// The same between frames.
    pub fn place(self, x: f64) -> f64 {
        if self.rate == Rate::FILE {
            return x;
        }
        let phase = f64::from(self.phase);
        (x + phase) * self.rate.times() - self.rate.long(self.phase.into()) as f64
    }
    /// The place among the frames of files of one here.
    pub fn back(self, y: f64) -> f64 {
        if self.rate == Rate::FILE {
            return y;
        }
        let first = self.rate.long(self.phase.into()) as f64;
        (y + first) / self.rate.times() - f64::from(self.phase)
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

    #[test]
    fn places_go_to_the_nearest_frame_and_halves_meet() {
        for rate in Rate::ALL {
            let by = rate.times();
            for at in [0u64, 1, 79, 80, 159, 160, 161, 4_799, 999_983, MAX_FRAMES] {
                let there = rate.long(at);
                assert!((there as f64 - at as f64 * by).abs() <= 0.5, "{rate:?} {at}");
                assert!(rate.back(there).abs_diff(at) <= u64::from(by < 1.), "{rate:?} {at}");
                assert_eq!(rate.signed(at as i64), there as i64);
                // Times before the start go the same way.
                let (minus, whole) = (rate.signed(-(at as i64)), rate.turn() * 100_000_000);
                let whole = (whole as i64, rate.long(whole) as i64);
                assert_eq!(rate.signed(whole.0 - at as i64) - whole.1, minus);
            }
            for zero in [-1_234i64, -1, 0, 7, 48_001] {
                let g = Grid::new(rate, zero);
                for x in 0..2_000u64 {
                    // As on the timeline, to the frame.
                    let there = rate.signed(zero + x as i64) - rate.signed(zero);
                    assert_eq!(g.to(x) as i64, there);
                    assert_eq!(g.signed(x as i64), there);
                    assert!((g.place(x as f64) - there as f64).abs() <= 0.5 + 1e-9);
                    assert!((g.back(g.place(x as f64)) - x as f64).abs() < 1e-9);
                }
            }
        }
        assert_eq!(Rate(44_100).turn(), 160);
        assert_eq!(Rate(192_000).turn(), 1);
    }
}
