// SPDX-License-Identifier: GPL-3.0-or-later
//! Where a sung or played line goes from one note to the next, and which note
//! each stretch of it holds. For cutting samples, never while they play.
//!
//! The pitch is followed in short steps. Then the notes are found that explain
//! it best when every change has its price, so that neither vibrato nor a slip
//! makes a note of its own.
#![allow(dead_code)] // Classic loads no samples.
use super::{analysis, stretch::Fft, *};
use crate::audio::instruments::{Zone, MAX_MARKS};

/// Frames from one look to the next.
const HOP: usize = 480;
/// Longest period that is found, in frames, and frames of a look.
const LAGS: usize = 1_200;
const LOOK: usize = 2 * LAGS;
/// Shortest period.
const LEAST: usize = 10;
/// Seconds of a sample that are followed.
const LONGEST: u64 = 600;

/// Follows the pitch of one voice.
struct Ear {
    fft: Fft,
    re: Vec<f32>,
    im: Vec<f32>,
}
impl Ear {
    fn new() -> Self {
        let n = (LOOK + LAGS).next_power_of_two();
        Self {
            fft: Fft::new(n),
            re: vec![0.; n],
            im: vec![0.; n],
        }
    }
    /// The key heard in one look, if the sound repeats itself.
    fn key(&mut self, x: &[f32]) -> Option<f32> {
        let n = self.re.len();
        self.re.fill(0.);
        self.im.fill(0.);
        self.re[..x.len()].copy_from_slice(x);
        self.fft.run(&mut self.re, &mut self.im);
        for (a, b) in self.re.iter_mut().zip(&mut self.im) {
            (*a, *b) = (*a * *a + *b * *b, 0.);
        }
        self.fft.run(&mut self.re, &mut self.im);
        let mut power: f64 = x.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() * 2.;
        let mut like = [0f32; LAGS];
        for (lag, y) in like.iter_mut().enumerate() {
            if power > 1e-9 {
                *y = (2. * f64::from(self.re[lag]) / n as f64 / power) as f32;
            }
            let (a, b) = (x[lag] as f64, x[x.len() - 1 - lag] as f64);
            power -= a * a + b * b;
        }
        // Everything is like itself at first. Peaks count after that has ended.
        let from = like.iter().position(|x| *x < 0.)?.max(LEAST);
        let tops = |i: &usize| like[*i] > like[i - 1] && like[*i] >= like[i + 1];
        let peaks = || (from..LAGS - 1).filter(tops);
        let best = peaks().map(|i| like[i]).fold(0f32, f32::max);
        if best < 0.6 {
            return None;
        }
        let i = peaks().find(|&i| like[i] >= best * 0.9)?;
        let (a, b, c) = (like[i - 1], like[i], like[i + 1]);
        let bend = a - 2. * b + c;
        let off = if bend < 0. { 0.5 * (a - c) / bend } else { 0. };
        let hertz = RATE as f32 / (i as f32 + off.clamp(-0.5, 0.5));
        Some(69. + 12. * (hertz / 440.).xlog2())
    }
}
/// Pitch at each look, or None where there is none.
fn follow(mono: &[f32]) -> Vec<Option<f32>> {
    let mut ear = Ear::new();
    let mut x = vec![0f32; LOOK];
    let looks = mono.len().div_ceil(HOP);
    let loud = |x: &[f32]| x.iter().map(|x| (*x as f64).powi(2)).sum::<f64>();
    let mut raw = vec![];
    let mut most = 0f64;
    for i in 0..looks {
        // Around the frame that the look stands for.
        let from = (i * HOP) as i64 - LOOK as i64 / 2;
        for (k, y) in x.iter_mut().enumerate() {
            let at = usize::try_from(from + k as i64).ok();
            *y = at.and_then(|at| mono.get(at)).copied().unwrap_or(0.);
        }
        let power = loud(&x);
        most = most.max(power);
        raw.push((ear.key(&x), power));
    }
    let heard = |(key, power): (Option<f32>, f64)| key.filter(|_| power > most * 1e-3);
    let raw: Vec<_> = raw.into_iter().map(heard).collect();
    // Single looks that went astray, often by an octave.
    let middle = |i: usize| {
        let near = &raw[i.saturating_sub(2)..(i + 3).min(raw.len())];
        let mut all: Vec<f32> = near.iter().flatten().copied().collect();
        raw[i]?;
        all.sort_by(f32::total_cmp);
        Some(all[all.len() / 2])
    };
    (0..raw.len()).map(middle).collect()
}
/// How far a line lies from the keys, so far as all of it agrees.
fn tuning(line: &[Option<f32>]) -> f32 {
    let turn = std::f32::consts::TAU;
    let sum = line.iter().flatten().fold((0f32, 0f32), |(a, b), k| {
        let (s, c) = (k * turn).xsin_cos();
        (a + c, b + s)
    });
    sum.1.xatan2(sum.0) / turn
}
/// The key that each look belongs to, or None where there is no note. A change
/// costs as much as `price` looks that are a semitone off.
fn notes(line: &[Option<f32>], price: f32) -> Vec<Option<u8>> {
    const SILENT: usize = 128;
    let off = tuning(line);
    let mut cost = [0f32; SILENT + 1];
    let mut back: Vec<[u8; SILENT + 1]> = Vec::with_capacity(line.len());
    for look in line {
        let least = |a: &usize, b: &usize| cost[*a].total_cmp(&cost[*b]);
        let best = (0..=SILENT).min_by(least).unwrap_or(SILENT);
        let change = cost[best] + price;
        let mut from = [0u8; SILENT + 1];
        for (state, cost) in cost.iter_mut().enumerate() {
            from[state] = state as u8;
            if change < *cost {
                (*cost, from[state]) = (change, best as u8);
            }
            *cost += match (look, state) {
                (Some(_), SILENT) => 0.8,
                (Some(k), key) => (k - off - key as f32).abs().min(2.),
                (None, SILENT) => 0.,
                (None, _) => 1.4,
            };
        }
        back.push(from);
    }
    let least = |a: &usize, b: &usize| cost[*a].total_cmp(&cost[*b]);
    let mut state = (0..=SILENT).min_by(least).unwrap_or(SILENT);
    let mut out = vec![None; line.len()];
    for (i, from) in back.iter().enumerate().rev() {
        out[i] = (state < SILENT).then_some(state as u8);
        state = from[state] as usize;
    }
    out
}
/// The frame near `at` where one pitch, in cents, ends and the next begins.
/// Before it the wave is as it was a period ago, after it as it will be one
/// period later.
fn seam(mono: &[f32], at: usize, (before, after): (u16, u16)) -> usize {
    const REACH: usize = 3 * HOP;
    let period = |cents: u16| RATE as f64 / analysis::hertz(cents as f64 / 100.);
    let (a, b) = (period(before), period(after));
    let get = |t: f64| -> Option<f64> {
        let i = usize::try_from(t.floor() as i64).ok()?;
        let (x, y) = (*mono.get(i)? as f64, *mono.get(i + 1)? as f64);
        Some(x + (y - x) * (t - t.floor()))
    };
    let off = |t: usize, by: f64| {
        let both = get(t as f64).zip(get(t as f64 + by));
        both.map_or(0., |(x, y)| (x - y) * (x - y))
    };
    let from = at.saturating_sub(REACH);
    let to = (at + REACH).min(mono.len());
    // All of it belongs to the second one at first.
    let mut cost = 0.;
    let mut best = (0., from);
    for t in from..to {
        cost += off(t, -a) - off(t, b);
        if cost < best.0 {
            best = (cost, t + 1);
        }
    }
    best.1
}
/// The nearest frame where the wave comes up through zero, so that a cut there
/// makes no step.
fn quiet(mono: &[f32], at: usize) -> usize {
    let rises = |i: usize| i > 0 && i < mono.len() && mono[i - 1] <= 0. && mono[i] > 0.;
    let near = (0..LAGS / 2).flat_map(|d| [at.saturating_sub(d), at + d]);
    near.into_iter().find(|i| rises(*i)).unwrap_or(at)
}

/// The notes of a line between two frames: where each begins, and its pitch in
/// cents above key 0, or zero where there is none. The first begins where the
/// line does. `sense` goes from 0 to 100: the more, the shorter the notes and
/// the smaller the slips that count.
pub fn line(media: &Media, (start, end): (u64, u64), sense: u8) -> Result<Vec<(u64, u16)>> {
    let len = end.saturating_sub(start).min(LONGEST * RATE as u64);
    ensure!(len >= LOOK as u64, "This is too short to find notes in");
    let frames = media.samples(start, len)?;
    let mono: Vec<f32> = (frames.chunks_exact(2).map(|f| (f[0] + f[1]) * 0.5)).collect();
    let line = follow(&mono);
    let price = 14. * (1. - sense.min(100) as f32 / 100.) + 0.8;
    let notes = notes(&line, price);
    let mut out: Vec<(u64, u16)> = vec![];
    let mut from = 0;
    let mut last: Option<(u8, usize)> = None;
    for stretch in notes.chunk_by(|a, b| a == b) {
        let to = from + stretch.len();
        let (a, b) = (from, to);
        from = to;
        let Some(key) = stretch[0] else { continue };
        // The middle of a note says best what it is.
        let edge = (b - a) / 5;
        let mut inside: Vec<f32> = line[a + edge..b - edge].iter().flatten().copied().collect();
        inside.sort_by(f32::total_cmp);
        let rough = inside.get(inside.len() / 2).copied().unwrap_or(key as f32);
        let part = (a + edge) * HOP..((b - edge) * HOP).min(mono.len());
        let exact = analysis::pitch(&frames[part.start * 2..part.end * 2]);
        let exact = exact.filter(|p| (p.key as f32 - rough).abs() < 0.5);
        let pitch = exact.map_or(rough as f64, |p| p.key);
        let cents = (pitch * 100.).round().clamp(1., 12_700.) as u16;
        // Right after another note, the wave itself says where this one begins.
        let joins = last.filter(|l| l.1 == a).and(out.last());
        let at = match (a, joins) {
            (0, _) => 0,
            (_, Some(l)) => quiet(&mono, seam(&mono, a * HOP, (l.1, cents))),
            _ => quiet(&mono, a * HOP),
        } as u64;
        // A line that begins with noise or a pause has that ahead of its notes.
        if out.is_empty() && at > EARLY {
            out.push((start, 0));
        }
        let at = if out.is_empty() { start } else { start + at };
        // Both sides of a breath can hold the same note.
        let same = last == Some((key, a));
        last = Some((key, b));
        if !same && out.last().is_none_or(|l| l.0 < at) {
            out.push((at, cents));
        }
    }
    ensure!(
        out.iter().any(|n| n.1 > 0),
        "No notes were found in it. Noise and chords have no single pitch"
    );
    ensure!(
        out.len() <= MAX_MARKS + 1,
        "This has more than {} notes. Choose a shorter part of it",
        MAX_MARKS + 1
    );
    Ok(out)
}
/// Frames of a slice that are too few to be one.
const EARLY: u64 = 480;
/// Cut a zone where its line goes to another note, and keep which note each
/// slice holds.
pub fn cut(media: &Media, z: &mut Zone, sense: u8) -> Result<()> {
    let notes = line(media, (z.start, z.end), sense)?;
    let marks: Vec<u64> = (notes[1..].iter().map(|n| n.0))
        .filter(|at| *at + 240 < z.end)
        .collect();
    ensure!(!marks.is_empty(), "It holds the same note all along");
    (z.marks, z.tones) = (marks, notes);
    Ok(())
}
/// Find the pitch of each slice that a zone has, however it was cut. Returns
/// how many have one.
pub fn name(media: &Media, z: &mut Zone) -> Result<usize> {
    let mut tones = vec![];
    for (a, b) in z.slices() {
        // The start of a slice says less about its pitch than what follows.
        let len = (b - a).min(4 * RATE as u64);
        let found = analysis::pitch(&media.samples(a, len)?);
        let found = found.filter(|p| p.certainty >= analysis::Pitch::LEAST);
        let cents = found.map_or(0., |p| (p.key * 100.).round());
        tones.push((a, cents.clamp(0., 12_700.) as u16));
    }
    let count = tones.iter().filter(|t| t.1 > 0).count();
    ensure!(count > 0, "None of its slices has a pitch");
    z.tones = tones;
    Ok(count)
}

#[cfg(test)]
#[path = "pitches_tests.rs"]
mod tests;
