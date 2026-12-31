// SPDX-License-Identifier: GPL-3.0-or-later
//! How a follower goes up to what it hears and back down: in one of three
//! shapes for each way. A shape looks only at where the level is and where it
//! has to go, so it does not matter when it began.
use crate::audio::exact::Exact;
use crate::session::rate::Rate;

pub const SHAPES: [&str; 3] = ["Rounded", "Straight", "Late"];
/// Settings of a follower for the way up and the way down.
pub const RISE: usize = 8;
pub const FALL: usize = 9;
/// How far from its end a late one begins. The less, the longer it waits.
const EDGE: f32 = 0.05;
/// What the meter keeps of a peak from frame to frame: a tenth is left after
/// about 0.4 seconds, at the rate of files.
pub(super) const KEEP: f32 = 0.99988;

/// One way, ready for every frame.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    /// This share of what is left.
    Share(f32),
    /// This much.
    Fixed(f32),
    /// This share of what lies behind.
    Behind(f32),
}
impl Step {
    fn new(shape: f32, ms: f32, rate: Rate) -> Self {
        let frames = rate.ms(ms);
        match shape as usize {
            0 => Self::Share(1. - (-1. / frames).xexp()),
            1 => Self::Fixed(1. / frames),
            // It covers the whole way in this time.
            _ => Self::Behind((((1. + EDGE) / EDGE).xln() / frames).xexp_m1()),
        }
    }
    /// How far it goes, if `left` is still to go and `behind` lies behind it.
    fn go(self, left: f32, behind: f32) -> f32 {
        match self {
            Self::Share(k) => left * k,
            Self::Fixed(k) => left.min(k),
            Self::Behind(k) => left.min((behind.max(0.) + EDGE) * k),
        }
    }
}
/// Both ways of a follower.
#[derive(Clone, Copy, Debug)]
pub struct Ways {
    up: Step,
    down: Step,
    /// The times are for the range behind this.
    gain: f32,
}
impl Ways {
    /// By its settings, or none if it goes as it always did.
    pub fn new(p: &[f32], rate: Rate) -> Option<Self> {
        let used = p[RISE] >= 0.5 || p[FALL] >= 0.5;
        used.then(|| Self {
            up: Step::new(p[RISE], p[1], rate),
            down: Step::new(p[FALL], p[2], rate),
            gain: 10f32.xpowf(p[3] / 20.),
        })
    }
    /// The level a frame later, ahead of the gain. The whole range is what the
    /// follower can give behind it.
    pub fn follow(&self, level: f32, to: f32) -> f32 {
        let [level, to] = [level, to].map(|x| (x * self.gain).min(1.));
        let now = if to > level {
            level + self.up.go(to - level, level)
        } else {
            level - self.down.go(level - to, 1. - level)
        };
        now / self.gain
    }
}
/// What the meter shows after it heard these frames, if it keeps so much from
/// one to the next.
pub fn peak(last: f32, heard: &[f32], keep: f32) -> f32 {
    let last = heard.iter().fold(last, |a, x| (a * keep).max(*x));
    if last < 1e-6 {
        0.
    } else {
        last
    }
}
