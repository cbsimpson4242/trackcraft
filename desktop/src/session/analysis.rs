// SPDX-License-Identifier: GPL-3.0-or-later
//! What a sample says about itself: the pitch it was played at, how many beats
//! it lasts, and where it can be repeated. Used when samples are loaded, never
//! while they play.
#![allow(dead_code)] // Classic loads no samples.
use super::{onsets, stretch::Fft, *};
use crate::audio::instruments::{Zone, MAX_MARKS};
use std::f64::consts::TAU;

/// A pitch, and how sure it is, from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pitch {
    /// In semitones, as keys are counted. Middle C is 60.
    pub key: f64,
    pub certainty: f32,
}
impl Pitch {
    /// Below this a sample is taken to have no pitch.
    pub const LEAST: f32 = 0.6;
    /// The key closest to it, and the cents that a zone needs to be in tune
    /// there.
    pub fn root(&self) -> (u8, i16) {
        let key = self.key.round().clamp(0., 127.);
        (key as u8, ((key - self.key) * 100.).round() as i16)
    }
}
pub fn hertz(key: f64) -> f64 {
    440. * ((key - 69.) / 12.).xexp2()
}
fn key_of(hertz: f64) -> f64 {
    69. + 12. * (hertz / 440.).xlog2()
}

/// Frames that are looked at together. Two periods of the lowest key fit.
const WINDOW: usize = 4096;
/// Pitches that can be found.
const LOWEST: f64 = 24.;
const HIGHEST: f64 = 5_000.;
/// Places in a sample that are looked at.
const PLACES: usize = 24;

/// How alike a window is to itself after some frames, from -1 to 1.
struct Likeness {
    fft: Fft,
    re: Vec<f32>,
    im: Vec<f32>,
}
impl Likeness {
    fn new() -> Self {
        let n = WINDOW * 4;
        Self {
            fft: Fft::new(n),
            re: vec![0.; n],
            im: vec![0.; n],
        }
    }
    /// For every delay up to `WINDOW`, from a stretch twice as long.
    fn of(&mut self, x: &[f32]) -> Vec<f32> {
        let n = self.re.len();
        self.re.fill(0.);
        self.im.fill(0.);
        self.re[..x.len()].copy_from_slice(x);
        self.fft.run(&mut self.re, &mut self.im);
        for (a, b) in self.re.iter_mut().zip(&mut self.im) {
            (*a, *b) = (*a * *a + *b * *b, 0.);
        }
        self.fft.run(&mut self.re, &mut self.im);
        let scale = 1. / n as f32;
        // Against the power of both parts that are compared.
        let mut power: f64 = x.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() * 2.;
        let mut out = Vec::with_capacity(WINDOW);
        for (lag, same) in self.re.iter().take(WINDOW).enumerate() {
            let same = f64::from(same * scale);
            out.push(if power > 1e-9 {
                (2. * same / power) as f32
            } else {
                0.
            });
            let (a, b) = (x[lag] as f64, x[x.len() - 1 - lag] as f64);
            power -= a * a + b * b;
        }
        out
    }
}
/// The top of a peak between frames, and how high it is.
fn summit(x: &[f32], i: usize) -> (f64, f32) {
    let (a, b, c) = (x[i - 1] as f64, x[i] as f64, x[i + 1] as f64);
    let bend = a - 2. * b + c;
    if bend >= 0. {
        return (i as f64, x[i]);
    }
    let off = (0.5 * (a - c) / bend).clamp(-0.5, 0.5);
    (i as f64 + off, (b - 0.25 * (a - c) * off) as f32)
}
/// Frames in a period, and how much alike periods are.
fn period(like: &[f32]) -> Option<(f64, f32)> {
    let least = (RATE as f64 / HIGHEST) as usize;
    // Everything is like itself at first. Peaks count after that has ended.
    let from = like.iter().position(|x| *x < 0.)?.max(least).max(1);
    let peaks: Vec<usize> = (from..like.len() - 1)
        .filter(|&i| like[i] > like[i - 1] && like[i] >= like[i + 1] && like[i] > 0.)
        .collect();
    let top = peaks.iter().map(|&i| like[i]).fold(0f32, f32::max);
    if top < 0.3 {
        return None;
    }
    // The first that is nearly as high as any. Later ones are its multiples.
    let first = *peaks.iter().find(|&&i| like[i] >= top * 0.9)?;
    let (mut at, height) = summit(like, first);
    // Several periods together tell the length of one more closely.
    let mut count = 1.;
    while at * (count * 2.) < WINDOW as f64 * 0.8 {
        count *= 2.;
        let near = (at * count).round() as usize;
        let wide = (at * 0.2).max(1.) as usize;
        let range = near.saturating_sub(wide).max(1)..(near + wide + 1).min(like.len() - 1);
        let best = range.max_by(|a, b| like[*a].total_cmp(&like[*b]))?;
        if like[best] < height * 0.8 {
            break;
        }
        at = summit(like, best).0 / count;
    }
    Some((at, height))
}
/// The exact frequency of a partial close to `about`, and how loud it is. From
/// how far its phase moves between two windows.
fn partial(x: &[f32], about: f64) -> (f64, f64) {
    let hop = 256.min(x.len() / 8);
    let size = x.len() - hop;
    let look = |from: usize| {
        let (mut re, mut im) = (0f64, 0f64);
        let (sin, cos) = (TAU * about / RATE as f64).xsin_cos();
        let (mut c, mut s) = (1f64, 0f64);
        for (i, x) in x[from..from + size].iter().enumerate() {
            let w = 0.5 - 0.5 * (TAU * i as f64 / size as f64).xcos();
            let y = *x as f64 * w;
            (re, im) = (re + y * c, im - y * s);
            (c, s) = (c * cos - s * sin, s * cos + c * sin);
        }
        (im.xatan2(re), re.xhypot(im) * 4. / size as f64)
    };
    let ((a, loud), (b, _)) = (look(0), look(hop));
    let turn = TAU * about * hop as f64 / RATE as f64;
    let off = (b - a - turn).rem_euclid(TAU);
    let off = if off > TAU / 2. { off - TAU } else { off };
    (about + off / TAU * RATE as f64 / hop as f64, loud)
}

/// The pitch of a sample that holds one note, from interleaved stereo frames.
/// None for silence, noise and chords without a common period.
pub fn pitch(frames: &[f32]) -> Option<Pitch> {
    let mono: Vec<f32> = frames
        .chunks_exact(2)
        .map(|f| (f[0] + f[1]) * 0.5)
        .collect();
    let whole = WINDOW * 2;
    // Short ones are followed by silence.
    let len = mono.len();
    if len < 512 {
        return None;
    }
    // Without what does not swing at all, which would drown the rest.
    let (mut low, mut slow) = (mono[0], 0.);
    let mut mono: Vec<f32> = mono
        .iter()
        .map(|x| {
            low += (x - low) * 0.0013;
            slow += (low - slow) * 0.0013;
            x - low - (low - slow)
        })
        .collect();
    mono.resize(len.max(whole), 0.);
    let loud = |x: &[f32]| x.iter().map(|x| (*x as f64).powi(2)).sum::<f64>();
    let last = mono.len() - whole;
    let count = (last / 1024 + 1).min(PLACES);
    let places: Vec<usize> = (0..count).map(|i| i * last / count.max(1)).collect();
    let most = places
        .iter()
        .map(|&p| loud(&mono[p..p + whole]))
        .fold(0f64, f64::max);
    if most < 1e-6 {
        return None;
    }
    let mut like = Likeness::new();
    // Key, how sure and how loud, for each place that is loud enough.
    let mut seen: Vec<(f64, f32, f64)> = vec![];
    for p in places {
        let x = &mono[p..p + whole];
        let power = loud(x);
        if power < most * 1e-3 {
            continue;
        }
        let Some((frames, sure)) = period(&like.of(x)) else {
            seen.push((f64::NAN, 0., power));
            continue;
        };
        let rough = RATE as f64 / frames;
        if !(LOWEST..=HIGHEST).contains(&rough) {
            seen.push((f64::NAN, 0., power));
            continue;
        }
        // Low partials say it best. High ones of a string are sharp.
        let (mut sum, mut all) = (0., 0.);
        for k in 1..=4 {
            let about = rough * k as f64;
            if about > RATE as f64 * 0.45 {
                break;
            }
            let (found, loud) = partial(x, about);
            let near = (found / about).xlog2().abs() < 0.03;
            if near {
                let weight = loud / (k * k * k) as f64;
                sum += (found / k as f64).xln() * weight;
                all += weight;
            }
        }
        let exact = if all > 0. { (sum / all).xexp() } else { rough };
        // Too far apart, the partials belong to something else.
        let exact = match (exact / rough).xlog2().abs() < 0.02 {
            true => exact,
            false => rough,
        };
        seen.push((key_of(exact), sure, power));
    }
    // The key that most of the sound agrees on.
    let weight = |s: &(f64, f32, f64)| s.1 as f64 * s.2.sqrt();
    let total: f64 = seen.iter().map(|s| s.2.sqrt()).sum();
    let mut sorted: Vec<_> = seen.iter().filter(|s| s.0.is_finite()).collect();
    sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
    let votes = |k: f64| -> f64 {
        let near = sorted.iter().filter(|s| (s.0 - k).abs() < 0.5);
        near.map(|s| weight(s)).sum()
    };
    let best = sorted
        .iter()
        .max_by(|a, b| votes(a.0).total_cmp(&votes(b.0)))?;
    let near: Vec<_> = sorted
        .iter()
        .filter(|s| (s.0 - best.0).abs() < 0.5)
        .collect();
    let sure: f64 = near.iter().map(|s| weight(s)).sum();
    // The middle one, so that a slide into the note does not count.
    let (mut left, mut key) = (sure / 2., best.0);
    for s in &near {
        key = s.0;
        left -= weight(s);
        if left <= 0. {
            break;
        }
    }
    Some(Pitch {
        key,
        certainty: (sure / total.max(1e-12)).clamp(0., 1.) as f32,
    })
}

/// The highest level, for bringing a sample up to 0 dB.
pub fn peak(frames: &[f32]) -> f32 {
    frames.iter().fold(0., |p, x| p.max(x.abs()))
}
/// Decibels that bring a sample with this peak to 0 dB, within what a zone can
/// do.
pub fn normal(peak: f32) -> f32 {
    match peak > 1e-6 {
        true => ((-20. * peak.xlog10()) * 10.).floor().clamp(-600., 240.) / 10.,
        false => 0.,
    }
}
/// The frame next to `at` where the sound passes zero on its way up, within
/// `reach` frames. `at` itself if there is none.
pub fn crossing(frames: &[f32], at: u64, reach: u64) -> u64 {
    let get = |i: u64| {
        let i = i as usize * 2;
        frames.get(i..i + 2).map_or(0., |f| f[0] + f[1])
    };
    let len = frames.len() as u64 / 2;
    let rises = |i: u64| i > 0 && i < len && get(i - 1) < 0. && get(i) >= 0.;
    (0..=reach)
        .flat_map(|d| [at.checked_add(d), at.checked_sub(d)])
        .flatten()
        .find(|i| rises(*i))
        .unwrap_or(at)
}

/// A loop: where it starts and ends, how long to fade, and how well both ends
/// fit, from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Turn {
    pub from: u64,
    pub to: u64,
    pub fade: u64,
    pub fit: f32,
}
/// Where a held note can be repeated without being heard to. `key` is its
/// pitch. None if it changes too much.
pub fn turn(frames: &[f32], key: f64) -> Option<Turn> {
    // Where it is loud is best, and further on only if nothing fits there.
    let mut best: Option<Turn> = None;
    for floor in [0.7, 0.4, 0.2] {
        let Some(found) = turn_above(frames, key, floor) else {
            continue;
        };
        if best.is_none_or(|b| found.fit > b.fit) {
            best = Some(found);
        }
        if found.fit > 0.95 {
            break;
        }
    }
    best
}
/// The same within the part that is at least `floor` times as loud as its
/// loudest.
fn turn_above(frames: &[f32], key: f64, floor: f32) -> Option<Turn> {
    let mono: Vec<f32> = frames.chunks_exact(2).map(|f| f[0] + f[1]).collect();
    let len = mono.len();
    let period = RATE as f64 / hertz(key);
    let half = ((period * 2.) as usize).clamp(256, 4_096);
    if len < half * 8 {
        return None;
    }
    // After the attack, and before the sound has died away.
    let block = 1024.min(len / 8);
    let level = |at: usize| -> f32 {
        let part = &mono[at..(at + block).min(len)];
        (part.iter().map(|x| x * x).sum::<f32>() / part.len().max(1) as f32).sqrt()
    };
    let levels: Vec<f32> = (0..len / block).map(|b| level(b * block)).collect();
    let top = levels.iter().fold(0f32, |a, b| a.max(*b));
    let held = levels.iter().rposition(|x| *x > top * floor)? * block;
    let first = levels.iter().position(|x| *x > top * 0.5)? * block + block * 2;
    let to = held.min(len - half - 1);
    let to = crossing(frames, to as u64, half as u64) as usize;
    if to < first + half * 4 || to + half >= len {
        return None;
    }
    let after = &mono[to - half..to + half];
    let power = |x: &[f32]| x.iter().map(|x| (*x as f64).powi(2)).sum::<f64>();
    let own = power(after).max(1e-12);
    let fit = |from: usize| -> f64 {
        let before = &mono[from - half..from + half];
        let same: f64 = before
            .iter()
            .zip(after)
            .map(|(a, b)| *a as f64 * *b as f64)
            .sum();
        // As loud as each other, too.
        2. * same / (power(before) + own)
    };
    // Whole periods away, and then the best frame around there.
    let least = (RATE as f64 * 0.05).max(period * 2.);
    let turns = ((to - first.max(half)) as f64 / period) as usize;
    let step = (turns / 400).max(1);
    let mut best: Option<(f64, usize)> = None;
    for k in (1..=turns).step_by(step) {
        let away = k as f64 * period;
        if away < least {
            continue;
        }
        let at = (to as f64 - away).round() as usize;
        let score = fit(at);
        // Longer loops are heard less often, if they fit as well.
        let lean = score + 0.02 * (away / (to - first) as f64);
        if best.is_none_or(|b| lean > b.0) {
            best = Some((lean, at));
        }
    }
    let (_, around) = best?;
    let reach = (period * 0.5).ceil().max(4.) as usize;
    let range = around.saturating_sub(reach).max(half)..(around + reach).min(to - 64);
    let from = range.max_by(|a, b| fit(*a).total_cmp(&fit(*b)))?;
    let score = fit(from).clamp(0., 1.) as f32;
    let room = Zone::room(0, from as u64, to as u64);
    let fade = ((period * 4.) as u64).clamp(240, 4_800).min(room / 2);
    (score > 0.5).then_some(Turn {
        from: from as u64,
        to: to as u64,
        fade,
        fit: score,
    })
}
/// How long a loop is in quarter notes, and how sure that is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Beats {
    pub count: f64,
    pub bpm: f64,
    pub certainty: f32,
}
/// The tempo of a loop. `hint` is what its file says, if anything, and `whole`
/// its length in frames. Loops hold whole bars, which narrows down what was
/// heard.
pub fn beats(media: &Media, region: (u64, u64), hint: Option<f64>) -> Result<Option<Beats>> {
    let seconds = (region.1 - region.0) as f64 / RATE as f64;
    let of = |count: f64, certainty: f32| Beats {
        count,
        bpm: count * 60. / seconds,
        certainty,
    };
    if let Some(count) = hint.filter(|b| (0.25..=4_096.).contains(b)) {
        return Ok(Some(of(count, 1.)));
    }
    if !(0.4..=120.).contains(&seconds) {
        return Ok(None);
    }
    let found = onsets::analyze(media, region, &Default::default())?;
    let hits = found.onsets(50);
    if hits.len() < 2 {
        return Ok(None);
    }
    // How well the attacks lie on a grid of sixteenths.
    let grid = |count: f64| -> f64 {
        let step = (region.1 - region.0) as f64 / (count * 4.);
        let off = |at: &u64| {
            let x = (*at - region.0) as f64 / step;
            (x - x.round()).abs() * 2.
        };
        let sum: f64 = hits.iter().map(off).sum();
        1. - sum / hits.len() as f64
    };
    let heard = found.tempo(4).map(|t| (t.bpm, t.certainty as f64));
    let mut best: Option<(f64, f64)> = None;
    for bars in [0.25, 0.5, 1., 2., 3., 4., 6., 8., 12., 16., 32.] {
        let count = bars * 4.;
        let bpm = count * 60. / seconds;
        if !(60. ..=200.).contains(&bpm) {
            continue;
        }
        // Gently towards usual tempos, and strongly towards what was heard.
        let usual = (-0.5 * ((bpm / 120.).xlog2() / 0.7).powi(2)).xexp();
        let near = heard.map_or(0., |(b, sure)| {
            let apart = (bpm / b).xlog2().abs();
            sure.min(1.) * (-0.5 * (apart / 0.03).powi(2)).xexp()
        });
        let even = if matches!(bars as u32, 3 | 6 | 12) {
            0.85
        } else {
            1.
        };
        let score = (grid(count).max(0.) * (0.4 + 0.6 * usual) + near) * even;
        if best.is_none_or(|b| score > b.0) {
            best = Some((score, count));
        }
    }
    Ok(best.map(|(score, count)| of(count, (score / 1.6).clamp(0., 1.) as f32)))
}

/// Where a zone is cut.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cuts {
    /// At its attacks, with this sensitivity from 0 to 100.
    Onsets(u8),
    /// Every so many quarter notes. The zone needs a length in beats.
    Beats(f64),
    /// Into equal parts.
    Parts(usize),
}
/// Frames between the start and the end of a zone where slices begin, without
/// the start itself.
pub fn cuts(media: &Media, z: &Zone, how: Cuts) -> Result<Vec<u64>> {
    let len = z.end - z.start;
    let even = |step: f64| -> Vec<u64> {
        let all = (1..).map(|i| z.start + (i as f64 * step).round() as u64);
        all.take_while(|at| *at + 64 < z.end)
            .take(MAX_MARKS + 1)
            .collect()
    };
    let mut out = match how {
        Cuts::Onsets(sense) => {
            let found = onsets::analyze(media, (z.start, z.end), &Default::default())?;
            // Attacks within a few milliseconds of the start are its own.
            found
                .onsets(sense)
                .into_iter()
                .filter(|at| *at > z.start + 480 && *at + 240 < z.end)
                .collect()
        }
        Cuts::Beats(step) => {
            ensure!(z.beats > 0., "Set the length of the sample in beats first");
            ensure!(step > 0., "Choose a length for slices");
            even(len as f64 * step / z.beats as f64)
        }
        Cuts::Parts(n) => {
            ensure!(n >= 1, "Choose a number of slices");
            even(len as f64 / n as f64)
        }
    };
    out.dedup();
    ensure!(
        out.len() <= MAX_MARKS,
        "This gives more than {} slices. Choose longer ones or a lower sensitivity",
        MAX_MARKS + 1
    );
    ensure!(!out.is_empty(), "There is nothing to cut here");
    Ok(out)
}
/// Frames that a slice plays into the next one.
const SEAM: u64 = 30;
/// What a key does with its slice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger {
    /// Plays the slice to its end.
    Slice,
    /// Plays while the key is down, and no further than the slice.
    Held,
    /// Plays on through the slices after it.
    Through,
    /// Repeats the slice while the key is down.
    Repeat,
}
impl Trigger {
    pub const ALL: [Self; 4] = [Self::Slice, Self::Held, Self::Through, Self::Repeat];
    pub fn name(self) -> &'static str {
        match self {
            Self::Slice => "Slice",
            Self::Held => "While held",
            Self::Through => "On to the end",
            Self::Repeat => "Loop slice",
        }
    }
    /// Set up a slice that ends at `end` of a recording that ends at `last`.
    pub fn set(self, z: &mut Zone, end: u64, last: u64) {
        z.end = match self {
            Self::Through => last,
            // Voices fade out at the end, while the next slice fades in.
            Self::Slice => (end + SEAM).min(last),
            _ => end,
        };
        z.once = matches!(self, Self::Slice);
        z.repeat = (self == Self::Repeat).then_some((z.start, z.end));
        (z.fade, z.bounce, z.leave) = (0, false, false);
    }
}
/// A zone for every slice, on keys of their own from `first` up. All of them
/// play the same sample.
pub fn apart(z: &Zone, marks: &[u64], first: u8, trigger: Trigger) -> Result<Vec<Zone>> {
    let inside = marks.iter().copied().filter(|m| z.start < *m && *m < z.end);
    let mut edges: Vec<u64> = std::iter::once(z.start).chain(inside).collect();
    edges.push(z.end);
    let count = edges.len() - 1;
    ensure!(count > 1, "Cut the sample into slices first");
    ensure!(
        count <= 128,
        "{count} slices, but there are 128 keys. Choose fewer cuts"
    );
    let first = first.min((128 - count) as u8);
    let whole = (z.end - z.start) as f32;
    Ok(edges
        .windows(2)
        .enumerate()
        .map(|(i, w)| {
            let key = first + i as u8;
            let name: String = z.name.chars().take(60).collect();
            let tone = z.tone(w[0], w[1]);
            // In tune, a slice goes to the note that is closest to it.
            let tuned = |c: u16| ((c + 50) / 100 * 100) as i16 - c as i16;
            let off = tone.filter(|_| z.tuned).map_or(0, tuned);
            let mut s = Zone {
                name: format!("{name} {}", i + 1),
                id: 0,
                low: key,
                high: key,
                root: key,
                soft: 1,
                loud: 127,
                turn: 0,
                fades: [0; 4],
                chance: None,
                start: w[0],
                marks: vec![],
                pick: Default::default(),
                tuned: false,
                // A slice by itself is the first and only one.
                values: vec![],
                tones: tone.map(|c| (w[0], c)).into_iter().collect(),
                cents: (z.cents + off).clamp(-1200, 1200),
                beats: z.beats * (w[1] - w[0]) as f32 / whole,
                ..z.clone()
            };
            let worth = z.worth(i);
            (0..worth.len()).for_each(|k| s.set_worth(0, k, worth[k]));
            trigger.set(&mut s, w[1], z.end);
            s
        })
        .collect())
}
/// Notes that play slices one after the other as they were recorded, over so
/// many quarter notes in all. Zones that play another sample are left out.
pub fn replay(zones: &[Zone], beats: f64) -> Vec<Note> {
    let Some(first) = zones.first() else {
        return vec![];
    };
    let mut mine: Vec<&Zone> = zones
        .iter()
        .filter(|z| z.sample == first.sample && z.low == z.high)
        .collect();
    mine.sort_by_key(|z| z.start);
    let (from, to) = (
        mine.iter().map(|z| z.start).min().unwrap_or(0),
        mine.iter().map(|z| z.end).max().unwrap_or(1),
    );
    let per = beats * PPQ as f64 / (to - from).max(1) as f64;
    let tick = |at: u64| ((at - from) as f64 * per).round() as u32;
    let end = (beats * PPQ as f64).round() as u32;
    let starts: Vec<u32> = mine.iter().map(|z| tick(z.start)).collect();
    mine.iter()
        .enumerate()
        .map(|(i, z)| Note {
            tick: starts[i],
            key: z.low,
            len: (starts.get(i + 1).copied().unwrap_or(end))
                .saturating_sub(starts[i])
                .max(1),
            velocity: 127,
            expression: Default::default(),
            ops: Default::default(),
        })
        .collect()
}

#[cfg(test)]
#[path = "analysis_tests.rs"]
mod tests;
