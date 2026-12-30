// SPDX-License-Identifier: GPL-3.0-or-later
//! Loudness and true peak of single strips, for the tall meters of the mixer.
//!
//! Peaks and averages are measured of every strip all the time. These two cost
//! more, so only strips that some window shows with a tall meter are listened to.
//! The renderer has a fixed number of ears, which are made before playback
//! begins. A window says who is to be heard, and the renderer finds that out
//! with its next block. The audio callback has no part in it.
#[cfg(test)]
use super::Frame;
use super::RATE;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use trackcraft_native::ear::Ear;

/// Strips that can be heard at once.
pub const EARS: usize = 64;

/// A strip, by its place in the project.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    Track(usize),
    Bus(usize),
}
impl At {
    fn code(self) -> u32 {
        match self {
            Self::Track(i) => 2 * i as u32 + 2,
            Self::Bus(i) => 2 * i as u32 + 3,
        }
    }
    fn of(code: u32) -> Option<Self> {
        let i = code.checked_sub(2)? as usize / 2;
        Some(match code % 2 {
            0 => Self::Track(i),
            _ => Self::Bus(i),
        })
    }
}
#[derive(Default)]
struct Cell {
    /// Who is listened to, or zero.
    at: AtomicU32,
    /// Whose readings these are.
    of: AtomicU32,
    short: AtomicU32,
    peak: AtomicU32,
    /// Begin the true peak again.
    again: AtomicBool,
}
/// What windows see of them.
pub struct Ears([Cell; EARS]);
impl Default for Ears {
    fn default() -> Self {
        Self(std::array::from_fn(|_| Cell::default()))
    }
}
/// Loudness over three seconds in LUFS, and the highest true peak as linear gain.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Told {
    pub short: f32,
    pub peak: f32,
}
impl Ears {
    /// Listen to these and to no others. Who was heard already goes on. What
    /// there is no ear left for is not heard.
    pub fn want(&self, all: &[At]) {
        let all = &all[..all.len().min(EARS)];
        let kept = |code: u32| all.iter().any(|a| a.code() == code);
        for c in &self.0 {
            let now = c.at.load(Relaxed);
            if now != 0 && !kept(now) {
                c.at.store(0, Relaxed);
            }
        }
        for a in all {
            if self.find(*a).is_none() {
                if let Some(c) = self.0.iter().find(|c| c.at.load(Relaxed) == 0) {
                    c.at.store(a.code(), Relaxed);
                }
            }
        }
    }
    fn find(&self, a: At) -> Option<&Cell> {
        self.0.iter().find(|c| c.at.load(Relaxed) == a.code())
    }
    /// What is heard of a strip, if somebody listens to it.
    pub fn told(&self, a: At) -> Option<Told> {
        let c = self.find(a).filter(|c| c.of.load(Relaxed) == a.code())?;
        let read = |c: &AtomicU32| f32::from_bits(c.load(Relaxed));
        Some(Told {
            short: read(&c.short),
            peak: read(&c.peak),
        })
    }
    /// Begin the true peaks again.
    pub fn again(&self) {
        self.0.iter().for_each(|c| c.again.store(true, Relaxed));
    }
}

/// The renderer's side.
pub(super) struct Heads(Vec<Ear>);
impl Heads {
    pub fn new() -> Self {
        Self(vec![Ear::new(RATE); EARS])
    }
    /// Hear a block of whoever is wanted. `stem` finds what a strip plays.
    pub fn hear<'a>(&mut self, out: &Ears, n: usize, stem: impl Fn(At) -> Option<&'a [f32]>) {
        for (c, ear) in out.0.iter().zip(&mut self.0) {
            let code = c.at.load(Relaxed);
            let Some(at) = At::of(code) else { continue };
            let new = c.of.load(Relaxed) != code;
            if new {
                ear.clear();
            }
            if c.again.swap(false, Relaxed) {
                ear.forget();
            }
            match stem(at) {
                Some(s) => ear.push(&s[..s.len().min(2 * n)]),
                None => ear.clear(),
            }
            c.short.store((ear.short() as f32).to_bits(), Relaxed);
            c.peak.store((ear.highest() as f32).to_bits(), Relaxed);
            c.of.store(code, Relaxed);
        }
    }
    #[cfg(test)]
    pub fn listen(&mut self, out: &Ears, mix: &[Frame]) {
        self.hear(out, mix.len(), |_| Some(mix.as_flattened()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::BLOCK;

    fn tone(level: f32, at: &mut u32) -> Vec<Frame> {
        let wave = |n: u32| (n as f32 * 997. / RATE as f32 * std::f32::consts::TAU).sin();
        let block = (0..BLOCK as u32)
            .map(|k| [wave(*at + k) * level; 2])
            .collect();
        *at = (*at + BLOCK as u32) % RATE;
        block
    }
    #[test]
    fn an_ear_belongs_to_one_strip_until_nobody_looks() {
        let (out, mut heads) = (Ears::default(), Heads::new());
        let (a, b) = (At::Track(7), At::Bus(7));
        assert!(out.told(a).is_none());
        out.want(&[a]);
        // Nothing was heard yet.
        assert!(out.told(a).is_none());
        let mut at = 0;
        for _ in 0..4 * RATE as usize / BLOCK {
            heads.listen(&out, &tone(0.5, &mut at));
        }
        let first = out.told(a).unwrap();
        // Two channels of a tone at half of full scale.
        assert!((first.short + 6.02).abs() < 0.1, "{first:?}");
        assert!((20. * first.peak.log10() + 6.02).abs() < 0.1, "{first:?}");
        // It stays as somebody else joins, and the other begins by itself.
        out.want(&[b, a]);
        heads.listen(&out, &tone(0.5, &mut at));
        assert_eq!(out.told(a).unwrap().short, first.short);
        assert_eq!(out.told(b).unwrap().short, f32::NEG_INFINITY);
        out.again();
        heads.listen(&out, &[[0.; 2]; BLOCK]);
        assert!(out.told(a).unwrap().peak < 0.6);
        heads.listen(&out, &[[0.; 2]; BLOCK]);
        out.want(&[b]);
        assert!(out.told(a).is_none() && out.told(b).is_some());
        // Nobody is heard twice, and no more than there are ears for.
        let many: Vec<At> = (0..2 * EARS).map(At::Track).collect();
        out.want(&many);
        heads.listen(&out, &tone(0.5, &mut at));
        let heard = many.iter().filter(|a| out.told(**a).is_some()).count();
        assert_eq!(heard, EARS);
        assert!(out.told(b).is_none());
    }
    /// What it costs, against the time that a block lasts. Run it with
    /// `--ignored --nocapture` in an optimized build to see the number.
    #[test]
    #[ignore = "measures"]
    fn cost_of_the_ears() {
        let (out, mut heads) = (Ears::default(), Heads::new());
        let mut at = 0;
        let blocks: Vec<_> = (0..RATE as usize / BLOCK)
            .map(|_| tone(0.5, &mut at))
            .collect();
        for count in [0, 1, 16, EARS] {
            out.want(&(0..count).map(At::Track).collect::<Vec<_>>());
            heads.listen(&out, &blocks[0]);
            let begin = std::time::Instant::now();
            for _ in 0..4 {
                blocks.iter().for_each(|b| heads.listen(&out, b));
            }
            let part =
                begin.elapsed().as_secs_f64() * RATE as f64 / (4 * blocks.len() * BLOCK) as f64;
            println!("{count} ears take {:.3}% of the time", part * 100.);
        }
    }
}
