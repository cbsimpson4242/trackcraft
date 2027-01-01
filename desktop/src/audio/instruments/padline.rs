// SPDX-License-Identifier: GPL-3.0-or-later
//! The levels of single pads over a whole score, for meters of a drum track
//! whose audio was rendered ahead.
use super::{super::PADS, Player, Program, Score};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// How loud one pad is over the time of a score.
#[derive(Clone, Debug, PartialEq)]
pub struct PadLine {
    pub pad: u8,
    /// Its peak, and the average of the squares of the
    /// louder side, for each step.
    pub bins: Vec<(f32, f32)>,
}
impl PadLine {
    pub const STEP: u64 = 512;
}
impl Score {
    /// What every pad plays, or nothing if `stop` was set on the way.
    pub fn pads(&self, p: &Program, stop: &AtomicBool) -> Option<Vec<PadLine>> {
        const STEP: u64 = PadLine::STEP;
        let bins = self.len.div_ceil(STEP);
        let mut all: Vec<Option<Vec<(f32, f32)>>> = vec![None; PADS];
        // Strokes on one pad may ring over each other, so they go on side by
        // side, from the first to the last.
        let mut next: Vec<_> = self.scripts.iter().collect();
        next.sort_by_key(|s| s.at);
        let mut next = next.into_iter().peekable();
        let mut now = vec![];
        // Room only for those that play.
        let mut sums: Vec<Vec<[f32; 2]>> = vec![vec![]; PADS];
        for bin in 0..bins {
            if stop.load(Relaxed) {
                return None;
            }
            let (from, to) = (bin * STEP, (bin + 1) * STEP);
            while let Some(s) = next.next_if(|s| s.at < to) {
                now.push((s.end, Player::new(p, s)));
            }
            let mut used = [false; PADS];
            for (end, x) in &mut now {
                let Some(pad) = x.voice.pad().filter(|k| *k < PADS) else {
                    continue;
                };
                if !std::mem::replace(&mut used[pad], true) {
                    sums[pad].clear();
                    sums[pad].resize(STEP as usize, [0.; 2]);
                }
                x.run(p, from, to.min(*end));
                for (y, x) in sums[pad].iter_mut().skip(x.first).zip(&x.out) {
                    y[0] += x[0];
                    y[1] += x[1];
                }
            }
            now.retain(|(end, _)| *end > to);
            for (pad, sum) in sums.iter().enumerate().filter(|(k, _)| used[*k]) {
                let (mut peak, mut square) = (0f32, [0f32; 2]);
                for f in sum {
                    for c in 0..2 {
                        peak = peak.max(f[c].abs());
                        square[c] += f[c] * f[c];
                    }
                }
                let own = all[pad].get_or_insert_with(|| vec![(0., 0.); bins as usize]);
                own[bin as usize] = (peak, square[0].max(square[1]) / STEP as f32);
            }
        }
        let line = |(pad, own): (usize, Option<Vec<(f32, f32)>>)| {
            Some(PadLine {
                pad: pad as u8,
                bins: own?,
            })
        };
        Some(all.into_iter().enumerate().filter_map(line).collect())
    }
}
