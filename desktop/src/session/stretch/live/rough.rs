// SPDX-License-Identifier: GPL-3.0-or-later
//! What is heard where the sound itself cannot be made in time: short pieces of
//! the source, each in its place and at its pitch, one fading into the next.
//! It costs a few operations for each frame and needs nothing before it, so it
//! can begin anywhere. It is plain, but it is the right music at the right
//! moment, and it is heard for a fraction of a second.
use super::{
    super::{cells::Pin, steps::Slide},
    *,
};
use crate::audio::exact::Exact;

pub(super) struct Rough([Slide; 2]);
/// Frames between two pieces at the rate of files.
const HOP: usize = 960;

impl Rough {
    pub fn new() -> Self {
        Self([Slide::new(64), Slide::new(64)])
    }
    pub fn clear(&mut self) {
        self.0.iter_mut().for_each(Slide::clear);
    }
    /// Frames `t..` of part `i`.
    pub fn play(
        &mut self,
        (score, i): (&Score, usize),
        feed: &mut Feed,
        t: u64,
        out: &mut [f32],
    ) -> Result<()> {
        let hop = score.recipe.rate.of(HOP) as u64;
        let mut done = 0;
        let n = out.len() as u64 / 2;
        while done < n {
            let t = t + done;
            let k = t / hop;
            let m = (hop - t % hop).min(n - done);
            let pair = [k * hop, (k + 1) * hop].map(|c| {
                let s = place(score, i, c as f64);
                (c as f64, s, pace(score, i, s))
            });
            for j in 0..m {
                let t = (t + j) as f64;
                let mut y = [[0f32; 2]; 2];
                for ((y, slide), (c, s, r)) in y.iter_mut().zip(&mut self.0).zip(pair) {
                    let x = s + (t - c) * r;
                    let from = x.floor();
                    let w = (x - from) as f32;
                    let from = from as i64;
                    slide.load(feed, from, from + 2)?;
                    let d = slide.get(from, 2);
                    *y = [d[0] + (d[2] - d[0]) * w, d[1] + (d[3] - d[1]) * w];
                }
                let y = blend(y[0], y[1], ease(t, pair[0].0, pair[1].0));
                let at = (done + j) as usize * 2;
                out[at..at + 2].copy_from_slice(&y);
            }
            done += m;
        }
        Ok(())
    }
}
/// The source frame that belongs to frame `t` of a part.
fn place(score: &Score, i: usize, t: f64) -> f64 {
    let p = &score.parts[i];
    if let Some(map) = score.course() {
        return map.source(t);
    }
    if let Some(cell) = score.recipe.cell(p) {
        let t = p.t.0 as f64 + t;
        let k = cell.pins.partition_point(|p| p.t as f64 <= t);
        if let Some([a, b]) = cell.pins.get(k.wrapping_sub(1)..k + 1) {
            let (a, b): (&Pin, &Pin) = (a, b);
            let share = (t - a.t as f64) / (b.t - a.t).max(1) as f64;
            return a.s as f64 + (b.s - a.s) as f64 * share;
        }
    }
    p.s.0 as f64 + p.span() as f64 * t / p.len().max(1) as f64
}
/// Source frames for each frame there.
fn pace(score: &Score, i: usize, s: f64) -> f64 {
    let p = &score.parts[i];
    match score.recipe.style.mode {
        Mode::Raw => p.span() as f64 / p.len().max(1) as f64,
        _ => 2f64.xpowf(score.recipe.cents_at(s) / 1200.),
    }
}
