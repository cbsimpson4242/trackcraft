// SPDX-License-Identifier: GPL-3.0-or-later
//! Hits: slices with a tail of their own. Every slice plays unstretched for as
//! long as it is kept. What is left of its time is filled by the tail: a fade,
//! the last sound held, or part of the slice again, on or back and forth.
use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum After {
    /// Dies away over the fade time, right after what is kept.
    #[default]
    Fade,
    /// Hold the last moment.
    Hold,
    /// Repeat the second half of what is kept.
    Loop,
    /// Play that half back and forth.
    PingPong,
}
impl After {
    pub const ALL: [Self; 4] = [Self::Fade, Self::Hold, Self::Loop, Self::PingPong];
    pub fn name(self) -> &'static str {
        match self {
            Self::Fade => "Fade",
            Self::Hold => "Hold",
            Self::Loop => "Loop",
            Self::PingPong => "Back and forth",
        }
    }
    pub fn step(self, d: i32) -> Self {
        let i = Self::ALL.iter().position(|m| *m == self).unwrap_or(0) as i32;
        Self::ALL[(i + d).rem_euclid(Self::ALL.len() as i32) as usize]
    }
}
/// What becomes of a slice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Cutting {
    #[serde(skip_serializing_if = "is")]
    pub after: After,
    /// How much of a slice plays before its tail, in percent.
    pub keep: u8,
}
impl Default for Cutting {
    fn default() -> Self {
        Self {
            after: After::Fade,
            keep: 100,
        }
    }
}
impl Cutting {
    pub const KEEP: (u8, u8) = (5, 100);
    pub fn valid(&self) -> bool {
        (Self::KEEP.0..=Self::KEEP.1).contains(&self.keep)
    }
}

/// Every size of this mode, from the rate alone. In frames.
pub(super) struct Sizes {
    /// Longest blend where a loop closes, and in a held sound.
    pub seam: f64,
    pub grain: f64,
    /// Least of a slice that plays.
    pub least: f64,
    /// Lead into the next slice, over the end of this one.
    pub lead: i64,
}
pub(super) fn sizes(rate: u32) -> Sizes {
    let ms = |x: f64| (x * rate as f64 / 1000.).round();
    Sizes {
        seam: ms(12.),
        grain: ms(40.),
        least: ms(5.),
        lead: ms(0.5) as i64,
    }
}

/// Where a place in the tail comes from: one source frame, or two and how far
/// the second has replaced the first.
type Spot = (f64, Option<(f64, f32, f32)>);

/// The end of what is kept of a slice, and how it goes on from there.
#[derive(Clone, Copy, Default)]
pub(super) struct Tail {
    /// The source frame of the part that its places are counted from.
    pub base: i64,
    pub kept: f64,
    pub seam: f64,
    pub grain: f64,
    /// How alike the sounds are that a blend joins.
    pub likes: [f32; TURNS.len()],
}
/// Places a held sound is taken from. They come round in an order in which no
/// distance repeats soon.
pub(super) const TURNS: [f64; 8] = [0., 0.62, 0.23, 0.87, 0.41, 0.1, 0.74, 0.33];
impl Tail {
    /// How long before the end of what is kept its first blend begins.
    pub fn overlap(&self, after: After) -> f64 {
        match after {
            After::Hold => self.grain * 0.5,
            After::Loop => self.seam,
            _ => 0.,
        }
    }
    /// Start of the `i`th grain of a held sound. The first goes on where the
    /// slice ends.
    fn grain(&self, i: usize) -> f64 {
        let room = (self.kept * 0.5 - self.grain).clamp(0., self.grain * 2.);
        self.kept - self.grain - (room * TURNS[i % TURNS.len()]).floor()
    }
    /// What its `i`th blend joins: two source frames of the part, and how many
    /// frames after them are blended.
    pub fn blend(&self, after: After, i: usize) -> Option<(f64, f64, f64)> {
        let half = self.grain * 0.5;
        match after {
            After::Loop if i == 0 => Some((self.kept - self.seam, self.kept * 0.5, self.seam)),
            After::Hold => Some((self.grain(i) + half, self.grain(i + 1), half)),
            _ => None,
        }
    }
    /// The source at pitched frame `u`, from `overlap` before the end of what
    /// is kept.
    pub fn place(&self, after: After, u: f64) -> Spot {
        let back = self.kept * 0.5;
        match after {
            After::Fade => (u, None),
            After::PingPong => {
                let lap = (self.kept - 1. - back).max(1.);
                let x = (u - self.kept + 1.).max(0.) % (2. * lap);
                let down = x <= lap;
                (
                    if down {
                        self.kept - 1. - x
                    } else {
                        back + x - lap
                    },
                    None,
                )
            }
            After::Loop => {
                let lap = back - self.seam;
                let x = (u - (self.kept - self.seam)) % lap;
                if x < self.seam {
                    let w = ease(x, 0., self.seam);
                    (
                        self.kept - self.seam + x,
                        Some((back + x, w, self.likes[0])),
                    )
                } else {
                    (back + x, None)
                }
            }
            After::Hold => {
                let half = self.grain * 0.5;
                let x = (u - (self.kept - half)) / half;
                let i = x as usize;
                let x = (x - i as f64) * half;
                (
                    self.grain(i) + half + x,
                    Some((
                        self.grain(i + 1) + x,
                        ease(x, 0., half),
                        self.likes[i % self.likes.len()],
                    )),
                )
            }
        }
    }
}
