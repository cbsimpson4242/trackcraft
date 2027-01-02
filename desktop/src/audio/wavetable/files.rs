// SPDX-License-Identifier: GPL-3.0-or-later
//! Tables out of files: one with cycles in a row, or a folder with a file for
//! each cycle.
//!
//! Where nobody says how long a cycle is, the file is compared with itself, so
//! many samples later. Rows of the usual lengths come first, then every length
//! that goes into the file without a rest, then any length at all. A file that
//! is like itself nowhere is one cycle if it is short enough for that.
use super::*;
use crate::session::decode;
use std::path::{Path, PathBuf};

/// Lengths that files of cycles usually have.
const USUAL: [usize; 2] = [2048, 256];
/// Most samples of a file on one side, 16 million.
pub const LONG: usize = 1 << 24;
/// How much a row has to be like itself one cycle later.
const LIKE: f64 = 0.85;
/// The same where nothing but the likeness speaks for a length.
const SURE: f64 = 0.95;
/// Cycles that such a row has at least.
const FEW: usize = 4;
/// Samples that the likeness is looked for in.
const LOOK: usize = 1 << 16;
/// Most files that a folder of cycles is searched for.
const FOLDER: usize = 1 << 14;

/// Where one cycle of a file ends and the next begins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// Cycles of so many samples.
    Row(usize),
    /// The whole file is one.
    Single,
}
impl Layout {
    /// What a file most likely is. Rows of 2048 can be rows of a part
    /// of that as well. They are if each such part is much like the next one.
    pub fn guess(pcm: &[f32]) -> Self {
        let samples = pcm.len();
        let fits = |n: &&usize| samples >= **n && samples.is_multiple_of(**n);
        match USUAL.iter().find(fits) {
            Some(2048) if alike(pcm, 256) > LIKE => return Self::Row(256),
            Some(n) => {
                // Another length that leaves no rest has to be better: a part of
                // this one, or any where this one is not like itself at all.
                let better = |m: &usize| {
                    let part = n.is_multiple_of(*m) && *m >= USUAL[1];
                    samples.is_multiple_of(*m) && (part || alike(pcm, *n) < LIKE)
                };
                return Self::Row(found(pcm).filter(better).unwrap_or(*n));
            }
            None => {}
        }
        if let Some(n) = found(pcm) {
            return Self::Row(n);
        }
        match samples <= LONGEST {
            true => Self::Single,
            false => Self::Row(USUAL[0]),
        }
    }
}
/// How much sound is like itself so many samples later, up to 1.
fn alike(pcm: &[f32], lag: usize) -> f64 {
    let (mut same, mut all) = (0f64, 1e-12f64);
    for (a, b) in pcm.iter().zip(&pcm[lag.min(pcm.len())..]) {
        same += (*a * *b) as f64;
        all += (*a * *a + *b * *b) as f64 / 2.;
    }
    same / all
}
/// The shortest length after which a file goes on as before, if it does. One
/// that leaves no rest is taken before a surer one that does.
fn found(pcm: &[f32]) -> Option<usize> {
    let all = pcm.len();
    let part = &pcm[..all.min(LOOK)];
    let most = LONGEST.min(all / FEW).min(part.len() / 2);
    if most <= SHORTEST {
        return None;
    }
    // Likeness for every length at once, by way of the spectrum.
    let n = (part.len() * 2).next_power_of_two();
    let (mut re, mut im) = (vec![0.; n], vec![0.; n]);
    for (y, x) in re.iter_mut().zip(part) {
        *y = *x as f64;
    }
    let turns = dsp::Turns::new(n, 1.);
    turns.run(&mut re, &mut im);
    for (a, b) in re.iter_mut().zip(&mut im) {
        (*a, *b) = (*a * *a + *b * *b, 0.);
    }
    turns.run(&mut re, &mut im);
    // How much power there is up to each sample.
    let mut power = vec![0f64];
    let mut sum = 0.;
    for x in part {
        sum += (*x as f64).powi(2);
        power.push(sum);
    }
    if sum <= 1e-9 || !sum.is_finite() {
        return None;
    }
    let like = |lag: usize| {
        let both = power[part.len() - lag] + sum - power[lag];
        re[lag] / n as f64 * 2. / both.max(1e-12)
    };
    // A slow wave is like itself a few samples later as well. What counts is a
    // likeness that comes back after it was lost.
    let lost = (1..=most).find(|&lag| like(lag) < 0.5)?;
    let from = lost.max(SHORTEST);
    let top = |a: &usize| {
        let (a, y) = (*a, like(*a));
        y >= like(a - 1) && y >= like((a + 1).min(most))
    };
    let peaks = (from..=most).filter(top);
    let best = |fits: &dyn Fn(usize) -> bool| {
        let all: Vec<_> = peaks.clone().filter(|n| fits(*n)).collect();
        let most = all.iter().map(|n| like(*n)).fold(0f64, f64::max);
        let near = all.into_iter().find(|n| like(*n) > most - 0.02);
        near.filter(|_| most > SURE)
    };
    if let Some(n) = best(&|n| all.is_multiple_of(n)) {
        return Some(n);
    }
    // A cycle that changes from one to the next may be most like the next one a
    // sample beside its length. Over several of them only the length itself
    // stays in step.
    let n = best(&|_| true)?;
    let steps = (part.len() / 2 / (n + 2)).clamp(1, 8);
    let whole = |n: usize| (1..=steps).map(|k| like(k * n)).sum::<f64>();
    let around = (n - 2).max(SHORTEST)..=(n + 2).min(most);
    let first = (n, whole(n));
    let next = around.map(|n| (n, whole(n)));
    let first = next.fold(first, |a, b| if b.1 > a.1 { b } else { a });
    Some(first.0)
}

/// The samples of a file as they are, both sides together, at its own rate.
/// What the file says about its length is looked at before memory is taken.
pub fn read(path: &Path) -> Result<(Vec<f32>, u32)> {
    let source = decode::open(path)?;
    let mut source = source.context("Wavetables come from WAV, AIFF or FLAC files")?;
    let (channels, rate) = (source.info().channels.max(1), source.info().rate);
    let long = || told!("This file is too long for a wavetable. {LONG} samples are the most", LONG);
    if let Some(said) = source.info().frames {
        ensure!(said <= LONG as u64, long());
    }
    let (mut out, mut part) = (vec![], vec![]);
    while source.read(&mut part)? > 0 {
        let sides = channels.min(2);
        let frames = part.chunks_exact(channels);
        // A stream may have more than it said.
        ensure!(out.len() + frames.len() <= LONG, long());
        out.extend(frames.map(|f| f[..sides].iter().sum::<f32>() / sides as f32));
        part.clear();
    }
    Ok((out, rate))
}
/// Make a table of a file. Without a layout the file tells which it is.
pub fn import(path: &Path, layout: Option<Layout>) -> Result<Own> {
    let (pcm, _) = read(path)?;
    ensure!(pcm.len() >= SHORTEST, "This file is too short for a cycle");
    let size = match layout.unwrap_or_else(|| Layout::guess(&pcm)) {
        Layout::Row(n) => n,
        Layout::Single => {
            let n = pcm.len();
            ensure!(n <= LONGEST, "One cycle has {LONGEST} samples at most", LONGEST);
            n
        }
    };
    Own::new(&decode::stem(path), &pcm, size)
}

/// What a folder was made into.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// Files that became cycles, and those that could not.
    pub used: usize,
    pub refused: usize,
    /// More files than a table has room for, left out evenly.
    pub left: usize,
}
/// A name in the order in which people count, so that 10 comes after 9.
fn counted(path: &Path) -> Vec<(u8, u64, String)> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let mut out: Vec<(u8, u64, String)> = vec![];
    let mut digits = String::new();
    let end = |digits: &mut String, out: &mut Vec<_>| {
        if !digits.is_empty() {
            let n = digits.parse().unwrap_or(u64::MAX);
            out.push((0, n, std::mem::take(digits)));
        }
    };
    for c in name.to_lowercase().chars() {
        if c.is_ascii_digit() {
            digits.push(c);
        } else {
            end(&mut digits, &mut out);
            out.push((1, u64::from(c), String::new()));
        }
    }
    end(&mut digits, &mut out);
    out
}
/// The files of a folder that may each hold one cycle, in the order of their
/// names. What lies in folders inside of it does not count.
pub fn cycles_of(folder: &Path) -> Result<Vec<PathBuf>> {
    let mut all = vec![];
    for (i, entry) in std::fs::read_dir(folder)?.enumerate() {
        ensure!(i < FOLDER, "This folder has too many files");
        let path = entry?.path();
        let kind = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        let kind = kind.to_ascii_lowercase();
        let hidden = path
            .file_name()
            .is_none_or(|n| n.as_encoded_bytes()[0] == b'.');
        let sound = matches!(&*kind, "wav" | "wave" | "aif" | "aiff" | "aifc" | "flac");
        if sound && !hidden && path.is_file() {
            all.push(path);
        }
    }
    all.sort_by_cached_key(|p| (counted(p), p.clone()));
    Ok(all)
}
/// One cycle with as many samples as wanted, by its harmonics.
pub(super) fn sized(cycle: &[f32], size: usize) -> Vec<f32> {
    match cycle.len() == size {
        true => cycle.to_vec(),
        false => super::sheet::cycle(&harmonics(cycle), size),
    }
}
/// A table of a folder with a file for each cycle. Files that are no cycle are
/// counted and left out.
pub fn folder(path: &Path) -> Result<(Own, Found)> {
    let mut files = cycles_of(path)?;
    ensure!(
        !files.is_empty(),
        "This folder holds no WAV, AIFF or FLAC files"
    );
    let mut said = Found::default();
    let count = files.len();
    if count > MOST {
        said.left = count - MOST;
        files = (0..MOST)
            .map(|i| files[i * (count - 1) / (MOST - 1)].clone())
            .collect();
    }
    let mut why = None;
    let mut cycles: Vec<Vec<f32>> = vec![];
    for f in &files {
        let one = read(f).and_then(|(pcm, _)| {
            ensure!(
                (SHORTEST..=LONGEST).contains(&pcm.len()),
                "One cycle has {SHORTEST} to {LONGEST} samples",
                SHORTEST,
                LONGEST);
            ensure!(pcm.iter().all(|x| x.is_finite()), "Damaged audio");
            Ok(pcm)
        });
        match one {
            Ok(pcm) => cycles.push(pcm),
            Err(e) => {
                said.refused += 1;
                why.get_or_insert_with(|| format!("{}: {e}", decode::stem(f)));
            }
        }
    }
    said.used = cycles.len();
    if cycles.is_empty() {
        bail!(
            "No file here is a single cycle. {why}",
            why = why.unwrap_or_default()
        );
    }
    // All of one length stay as they are. Others get the usual one.
    let first = cycles[0].len();
    let same = cycles.iter().all(|c| c.len() == first) && first * cycles.len() <= ROOM;
    let size = if same { first } else { USUAL[0] };
    let pcm: Vec<f32> = cycles.iter().flat_map(|c| sized(c, size)).collect();
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    Ok((Own::new(&name, &pcm, size)?, said))
}
/// A table of whatever this is, and what there is to say about it.
pub fn load(path: &Path, layout: Option<Layout>) -> Result<(Own, Option<Found>)> {
    if path.is_dir() {
        return folder(path).map(|(own, found)| (own, Some(found)));
    }
    import(path, layout).map(|own| (own, None))
}
