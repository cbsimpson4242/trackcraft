// SPDX-License-Identifier: GPL-3.0-or-later
//! Hits: slices with a tail of their own. Every slice plays unstretched for as
//! long as it is kept. What is left of its time is filled by the tail: a fade,
//! the last sound held, or part of the slice again, on or back and forth.
use super::{pieces::shares, *};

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
struct Sizes {
    /// Longest blend where a loop closes, and in a held sound.
    seam: f64,
    grain: f64,
    /// Least of a slice that plays.
    least: f64,
    /// Lead into the next slice, over the end of this one.
    lead: i64,
}
fn sizes(rate: u32) -> Sizes {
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

impl Renderer {
    pub(super) fn hits(
        &mut self,
        recipe: &Recipe,
        part: &Part,
        mut emit: impl FnMut(&[f32]) -> Result<()>,
    ) -> Result<()> {
        let size = sizes(recipe.rate.hz());
        let set = recipe.style.cutting;
        let clock = Clock::new(recipe, part);
        let sinc = self.sincs.get(clock.fastest());
        let (len, span, end) = (part.len() as i64, part.span() as f64, clock.end());
        // Pitched frames that are kept.
        let kept = (span * set.keep as f64 / 100.).max(size.least.min(span));
        let whole = end == span && kept >= span;
        let fills = set.after != After::Fade && kept < end;
        let fade = recipe.style.fade as f64 * recipe.rate.f64() / 1000.;
        let fade = fade.max(size.lead as f64 * 2.);
        // Frames of the output over which the sound goes.
        let (from, to) = if set.after == After::Fade {
            // The slice itself has to have ended where its source does.
            let to = clock.when((kept + fade).min(span).min(end));
            let from = clock.when(kept.min(end)).min(to - fade);
            (from.max(0.), to)
        } else {
            ((len as f64 - fade).max(0.), len as f64)
        };
        let mut tail = Tail {
            tape: Vec::new(),
            base: 0,
            kept,
            seam: size.seam.min(kept * 0.125).floor(),
            grain: size.grain.min(kept * 0.4).floor(),
            likes: vec![],
        };
        if fills {
            let first = (kept * 0.5) as i64 - sinc.half - 2;
            let last = kept.ceil() as i64 + sinc.half + 2;
            tail.base = first;
            tail.tape = vec![0.; (last - first) as usize * 2];
            self.feed.read(part.s.0 as i64 + first, &mut tail.tape)?;
            tail.listen(set.after);
        }
        let mut lead = vec![0.; size.lead as usize * 2];
        self.feed.read(part.s.1 as i64 - size.lead, &mut lead)?;
        let (mut data, mut out) = (vec![], vec![]);
        for t in (0..len).step_by(CHUNK) {
            let n = (len - t).min(CHUNK as i64);
            let (a, b) = (
                clock.at(t as f64) as i64 - sinc.half,
                clock.at((t + n) as f64) as i64 + sinc.half + 2,
            );
            data.resize((b - a) as usize * 2, 0.);
            self.feed.read(part.s.0 as i64 + a, &mut data)?;
            out.clear();
            for t in t..t + n {
                let u = clock.at(t as f64);
                let begin = kept - tail.overlap(set.after);
                let mut y = if fills && u >= begin {
                    let (x, second) = tail.place(set.after, u);
                    let at = |x: f64| sinc.at(&tail.tape, x - tail.base as f64);
                    match second {
                        None => at(x),
                        Some((x2, w, like)) => {
                            let (a, b) = (at(x), at(x2));
                            let (v, w) = shares(w, like);
                            [a[0] * w + b[0] * v, a[1] * w + b[1] * v]
                        }
                    }
                } else {
                    sinc.at(&data, u - a as f64)
                };
                if !whole {
                    let w = 1. - ease(t as f64, from, to - 1.);
                    y = [y[0] * w, y[1] * w];
                    // Lead into the next slice, which starts at full level.
                    let left = len - t;
                    if left <= size.lead {
                        let i = (size.lead - left) as usize * 2;
                        let w = ease((size.lead - left) as f64, 0., size.lead as f64);
                        y = [y[0] + lead[i] * w, y[1] + lead[i + 1] * w];
                    }
                }
                out.extend(y);
            }
            emit(&out)?;
        }
        Ok(())
    }
}

/// The end of what is kept of a slice, and how it goes on from there.
struct Tail {
    tape: Vec<f32>,
    base: i64,
    kept: f64,
    seam: f64,
    grain: f64,
    /// How alike the sounds are that a blend joins.
    likes: Vec<f32>,
}
/// Places a held sound is taken from. They come round in an order in which no
/// distance repeats soon.
const TURNS: [f64; 8] = [0., 0.62, 0.23, 0.87, 0.41, 0.1, 0.74, 0.33];
impl Tail {
    /// How long before the end of what is kept its first blend begins.
    fn overlap(&self, after: After) -> f64 {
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
    fn listen(&mut self, after: After) {
        let alike = |a: f64, b: f64, n: f64| {
            let n = n as usize / 4 * 4;
            let at = |x: f64| {
                let i = (x as i64 - self.base).max(0) as usize * 2;
                &self.tape[i..i + n * 2]
            };
            let own = similarity(at(a), at(a)).max(1e-9);
            (similarity(at(a), at(b)) / own).clamp(-1., 1.)
        };
        let half = self.grain * 0.5;
        self.likes = match after {
            After::Loop => vec![alike(self.kept - self.seam, self.kept * 0.5, self.seam)],
            After::Hold => (0..TURNS.len())
                .map(|i| alike(self.grain(i) + half, self.grain(i + 1), half))
                .collect(),
            _ => vec![],
        };
    }
    /// The source at pitched frame `u`, from `overlap` before the end of what
    /// is kept.
    fn place(&self, after: After, u: f64) -> Spot {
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
