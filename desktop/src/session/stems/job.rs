// SPDX-License-Identifier: GPL-3.0-or-later
//! A recording of any length, a stretch at a time.
//!
//! Every stretch is worked out from the recording alone, with some of what lies
//! around it, and goes over into the next one within a few hundredths of a
//! second. So the result is the same on any number of threads, and what is held
//! in memory does not grow with the length.
use super::{
    spectrum::{Sizes, Sound},
    split::{Chain, PARTS},
    Quality, Stem, Ways,
};
use crate::session::{stretch::Progress, Media};
use anyhow::{bail, Result};

/// Stems are multiples of this, so that they add up without rounding: the last
/// one is then as exact as the source. It is the step of audio with 24 bits.
const GRAIN: f32 = 1. / (1 << 23) as f32;
/// Threads that work at once at most. Each needs room for its own stretch.
pub const THREADS: usize = 4;

/// So many as leave the computer usable while music plays.
pub fn threads() -> usize {
    let all = std::thread::available_parallelism().map_or(1, |n| n.get());
    (all / 2).clamp(1, THREADS)
}
/// Frames of progress that so many frames of audio count as.
pub fn weight(frames: u64, quality: Quality) -> u64 {
    frames * steps(&Sizes::of(crate::session::RATE, quality))
}
/// How often `Chain::new` tells that it goes on, and once for the parts.
fn steps(s: &Sizes) -> u64 {
    s.rounds as u64 * 2 + 2
}

/// Takes the frames from `at` on of one of the stems, interleaved. Every stem
/// comes in order.
pub type Out<'a> = &'a mut dyn FnMut(usize, u64, &[f32]) -> Result<()>;

/// The stems of a range of some media, in the order of `Ways::stems`.
pub fn separate(
    media: &Media,
    range: (u64, u64),
    (ways, quality): (Ways, Quality),
    threads: usize,
    progress: &Progress,
    out: Out,
) -> Result<()> {
    let sizes = Sizes::of(crate::session::RATE, quality);
    in_stretches(media, range, ways, &sizes, threads, progress, out)
}
pub(super) fn in_stretches(
    media: &Media,
    (from, to): (u64, u64),
    ways: Ways,
    sizes: &Sizes,
    threads: usize,
    progress: &Progress,
    out: Out,
) -> Result<()> {
    let total = to - from;
    let count = ((total + sizes.core as u64 / 2) / sizes.core as u64).max(1);
    let line = |k: u64| total * k / count;
    let half = |k: u64| match k {
        0 => 0,
        k if k == count => 0,
        _ => sizes.seam as u64 / 2,
    };
    // One stretch with what it shares with its neighbours at both ends.
    let work = |k: u64| -> Result<(Sound, Vec<Sound>)> {
        let (a, b) = (line(k) - half(k), line(k + 1) + half(k + 1));
        let first = a.saturating_sub(sizes.margin as u64);
        let last = (b + sizes.margin as u64).min(total);
        let x = media.samples(from + first, last - first)?;
        let x = x.as_chunks::<2>().0.to_vec();
        let (i, j) = ((a - first) as usize, (b - first) as usize);
        let stems = ways.stems().len() - 1;
        if x.iter().all(|x| *x == [0.; 2]) {
            progress.step((line(k + 1) - line(k)) * steps(sizes))?;
            return Ok((x[i..j].to_vec(), vec![vec![[0.; 2]; j - i]; stems]));
        }
        let mut step = || progress.step(line(k + 1) - line(k)).is_ok();
        let Some(chain) = Chain::new(&x, sizes, &mut step) else {
            bail!("Cancelled. Nothing changed");
        };
        let mut parts = chain.part(&x);
        step();
        progress.step(0)?;
        let own = parts[..PARTS - 1][..stems].iter_mut();
        let own = own.map(|p| p[i..j].to_vec()).collect();
        Ok((x[i..j].to_vec(), own))
    };
    let mut tail: Vec<Sound> = vec![];
    let mut k = 0;
    let mut buffer = vec![];
    while k < count {
        let next = (k + threads.max(1) as u64).min(count);
        let done: Vec<Result<_>> = std::thread::scope(|s| {
            let work = &work;
            let all: Vec<_> = (k + 1..next).map(|k| s.spawn(move || work(k))).collect();
            // This thread takes the first one.
            let mut done = vec![work(k)];
            done.extend(all.into_iter().map(|h| {
                h.join()
                    .unwrap_or_else(|_| Err(anyhow::anyhow!("The split stopped")))
            }));
            done
        });
        for (n, done) in done.into_iter().enumerate() {
            let k = k + n as u64;
            let (x, mut stems) = done?;
            let a = line(k) - half(k);
            let cross = 2 * half(k) as usize;
            for (new, old) in stems.iter_mut().zip(&tail) {
                for (i, (y, was)) in new[..cross].iter_mut().zip(old).enumerate() {
                    let w = super::spectrum::rise(i as f32 + 0.5, 0., cross as f32);
                    *y = [0, 1].map(|c| was[c] + (y[c] - was[c]) * w);
                }
            }
            let keep = x.len() - 2 * half(k + 1) as usize;
            tail = stems.iter_mut().map(|s| s.split_off(keep)).collect();
            let mut rest: Vec<[f64; 2]> = x[..keep].iter().map(|x| x.map(f64::from)).collect();
            for (i, stem) in stems.iter_mut().enumerate() {
                for (y, rest) in stem.iter_mut().zip(&mut rest) {
                    *y = y.map(|y| (y / GRAIN).round() * GRAIN);
                    *rest = [0, 1].map(|c| rest[c] - f64::from(y[c]));
                }
                out(i, a, stem.as_flattened())?;
            }
            buffer.clear();
            buffer.extend(rest.iter().flatten().map(|x| *x as f32));
            out(stems.len(), a, &buffer)?;
        }
        k = next;
    }
    Ok(())
}

/// Whether both sides are the same, so that nothing tells the middle apart.
pub fn mono(media: &Media, (from, to): (u64, u64)) -> Result<bool> {
    let mut reader = media.reader()?;
    let mut block = vec![0f32; 1 << 15];
    let (mut both, mut apart) = (0f64, 0f64);
    for at in (from..to).step_by(block.len() / 2) {
        let n = (to - at).min(block.len() as u64 / 2) as usize * 2;
        reader.read(at, &mut block[..n])?;
        for [l, r] in block[..n].as_chunks::<2>().0 {
            both += f64::from(l + r).powi(2);
            apart += f64::from(l - r).powi(2);
        }
    }
    Ok(apart <= both * 1e-5)
}

/// The place of a stem among those of a split.
pub fn index(ways: Ways, stem: Stem) -> Option<usize> {
    ways.stems().iter().position(|s| *s == stem)
}
