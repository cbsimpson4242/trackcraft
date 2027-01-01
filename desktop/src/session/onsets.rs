// SPDX-License-Identifier: GPL-3.0-or-later
//! Where things start in a recording, how fast it goes, and where its bars
//! begin. Work is done in fixed chunks of a source and kept, so any clip of
//! that source, at any sensitivity, reuses it.
use super::*;
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicUsize, Ordering::Relaxed},
        Mutex, OnceLock,
    },
};
use stretch::{Feed, Fft, Progress};

/// Frames between analysis windows: 5 ms.
const STRIDE: u64 = 240;
const SIZE: usize = 1024;
/// Windows in a chunk, about twenty seconds.
const CHUNK: u64 = 4096;
/// Windows of context on either side of a chunk.
const MARGIN: u64 = 48;
/// Closest onsets: 30 ms.
const APART: u64 = 1440;
/// Weakest rise worth remembering.
const FLOOR: f32 = 0.02;
/// Chunks kept, about eleven hours.
const KEEP: usize = 2048;
/// Windows per second.
const RATE_OF: f64 = RATE as f64 / STRIDE as f64;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Onset {
    /// Media frame where the attack begins.
    pub at: u64,
    /// How far the spectrum rises, in decades averaged over its bands.
    pub strength: f32,
    /// Rise in loudness, mostly below about 150 Hz. Tells bar starts.
    weight: f32,
}
struct Chunk {
    /// Rise in loudness at every window, less its surroundings. Loud hits
    /// count for more here, which is what tells a beat from the notes between.
    flux: Vec<f32>,
    onsets: Vec<Onset>,
}
type Key = (PathBuf, u64, Vec<(u64, u64, u64)>);
/// Chunks with when each was last used.
type Kept = HashMap<Key, (usize, Arc<Chunk>)>;
static KEPT: OnceLock<Mutex<Kept>> = OnceLock::new();
static CLOCK: AtomicUsize = AtomicUsize::new(0);

/// First bin of each band. Four to six bands per octave where the transform
/// can tell them apart.
fn bands() -> Vec<usize> {
    let mut edges = vec![1usize];
    while edges[edges.len() - 1] < 400 {
        let last = edges[edges.len() - 1];
        edges.push((last as f64 * 1.15).round().max(last as f64 + 1.) as usize);
    }
    edges
}

struct Worker<'a> {
    feed: Feed<'a>,
    fft: Fft,
    window: Vec<f32>,
    edges: Vec<usize>,
}
impl<'a> Worker<'a> {
    fn new(feed: Feed<'a>) -> Self {
        Self {
            feed,
            fft: Fft::new(SIZE),
            window: (0..SIZE)
                .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / SIZE as f32).xcos())
                .collect(),
            edges: bands(),
        }
    }
    /// Frames from a possibly negative position. Silent before the region, so
    /// that its first sound counts as an onset. Mirrored after it, so that a
    /// sudden end does not.
    fn read(&mut self, region: (u64, u64), from: i64, n: usize) -> Result<Vec<f32>> {
        let mut out = vec![0.; n * 2];
        let (first, last) = (region.0 as i64, region.1 as i64);
        let (a, b) = (from.max(first), (from + n as i64).min(last));
        if a < b {
            let part = (a - from) as usize * 2..(b - from) as usize * 2;
            self.feed.read(a, &mut out[part])?;
        }
        let past = (last - from).max(0) as usize;
        for i in past..n {
            let Some(j) = (2 * past).checked_sub(i + 1).filter(|_| a < b) else {
                break;
            };
            if j as i64 + from >= first {
                (out[i * 2], out[i * 2 + 1]) = (out[j * 2], out[j * 2 + 1]);
            }
        }
        Ok(out)
    }
    fn chunk(&mut self, region: (u64, u64), index: u64) -> Result<Chunk> {
        let first = (index * CHUNK) as i64 - MARGIN as i64;
        let count = (CHUNK + 2 * MARGIN) as usize;
        let origin = (first - 2) * STRIDE as i64 - SIZE as i64 / 2;
        let len = (count + 2) * STRIDE as usize + SIZE;
        let data = self.read(region, origin, len)?;
        let bands = self.edges.len() - 1;
        let mut levels = vec![0f32; (count + 2) * bands];
        let mut loud = vec![0f32; (count + 2) * bands];
        let (mut re, mut im) = (vec![0.; SIZE], vec![0.; SIZE]);
        let scale = 4. / SIZE as f32;
        for (w, (levels, loud)) in levels
            .chunks_exact_mut(bands)
            .zip(loud.chunks_exact_mut(bands))
            .enumerate()
        {
            let x = &data[w * STRIDE as usize * 2..][..SIZE * 2];
            if x.iter().all(|x| x.abs() < 1e-6) {
                continue;
            }
            for (i, f) in x.chunks_exact(2).enumerate() {
                (re[i], im[i]) = (f[0] * self.window[i], f[1] * self.window[i]);
            }
            self.fft.run(&mut re, &mut im);
            for (b, level) in levels.iter_mut().enumerate() {
                let (from, to) = (self.edges[b], self.edges[b + 1]);
                // Both channels at once: bins k and -k together hold both.
                let power: f32 = (from..to)
                    .map(|k| {
                        let j = SIZE - k;
                        (re[k] * re[k] + im[k] * im[k] + re[j] * re[j] + im[j] * im[j]) * 0.5
                    })
                    .sum();
                let size = power.sqrt() * scale;
                *level = (1. + 1000. * size).xlog10();
                loud[b] = size;
            }
        }
        // A rise counts against the loudest neighbour before it, so a partial
        // that slides from band to band is no onset.
        let rise = |of: &[f32], w: usize, over: std::ops::Range<usize>| -> f32 {
            let row = |w: usize| &of[w * bands..(w + 1) * bands];
            let (now, was) = (row(w + 2), row(w));
            let n = over.len() as f32;
            over.map(|b| {
                let near = &was[b.saturating_sub(1)..(b + 2).min(was.len())];
                let before = near.iter().fold(0f32, |m, x| m.max(*x));
                (now[b] - before).max(0.)
            })
            .sum::<f32>()
                / n
        };
        // Each value less the average around it.
        let proud = |of: &[f32]| -> (Vec<f32>, Vec<f32>) {
            let raw: Vec<f32> = (0..count).map(|w| rise(of, w, 0..bands)).collect();
            let mut sum = vec![0f64];
            for x in &raw {
                sum.push(sum[sum.len() - 1] + *x as f64);
            }
            let over = (0..count)
                .map(|w| {
                    let (a, b) = (w.saturating_sub(24), (w + 25).min(count));
                    raw[w] - ((sum[b] - sum[a]) / (b - a) as f64) as f32
                })
                .collect();
            (raw, over)
        };
        let (raw, over) = proud(&levels);
        let (_, beat) = proud(&loud);
        let mut out = Chunk {
            flux: vec![],
            onsets: vec![],
        };
        for w in MARGIN as usize..(MARGIN + CHUNK) as usize {
            out.flux.push(beat[w].max(0.));
            let near = &raw[w - 5..w + 6];
            let top =
                near[..5].iter().all(|x| *x < raw[w]) && near[6..].iter().all(|x| *x <= raw[w]);
            let strength = over[w];
            if !top || strength < FLOOR {
                continue;
            }
            let at = (first + w as i64) * STRIDE as i64;
            let Some(at) = attack(&data, at - origin).map(|i| (i + origin).max(0) as u64) else {
                continue;
            };
            if (region.0..region.1).contains(&at) {
                let weight = (w.saturating_sub(2)..(w + 3).min(count))
                    .map(|w| rise(&loud, w, 0..3) + 0.25 * rise(&loud, w, 0..bands))
                    .fold(0f32, f32::max);
                out.onsets.push(Onset {
                    at,
                    strength,
                    weight,
                });
            }
        }
        Ok(out)
    }
}

/// The frame where the sound around `near` begins to rise, to the sample for
/// a click and within a millisecond or two for a drum.
fn attack(data: &[f32], near: i64) -> Option<i64> {
    const BLOCK: i64 = 32;
    const BEFORE: i64 = 24;
    const AFTER: i64 = 40;
    let frames = data.len() as i64 / 2;
    // Differences favour the bright start of a sound over what hums below it.
    let sharp = |i: i64| -> f32 {
        if i < 1 || i >= frames {
            return 0.;
        }
        let i = i as usize * 2;
        let (a, b) = (data[i] - data[i - 2], data[i + 1] - data[i - 1]);
        a * a + b * b + 0.02 * (data[i] * data[i] + data[i + 1] * data[i + 1])
    };
    let first = near - BEFORE * BLOCK;
    let blocks: Vec<f32> = (0..BEFORE + AFTER)
        .map(|b| {
            (0..BLOCK)
                .map(|i| sharp(first + b * BLOCK + i))
                .sum::<f32>()
        })
        .collect();
    let top = blocks.iter().fold(0f32, |m, x| m.max(*x));
    if top <= 1e-9 {
        return None;
    }
    // The largest step up, comparing a few blocks on either side.
    let mean = |r: &[f32]| r.iter().sum::<f32>() / r.len().max(1) as f32;
    let step = |b: usize| {
        let after = mean(&blocks[b..(b + 4).min(blocks.len())]);
        let before = mean(&blocks[b.saturating_sub(8)..b]);
        (after - before).max(0.) * (after / (before + top * 1e-3)).max(1.).xln()
    };
    let best = (4..blocks.len() - 4).max_by(|a, b| step(*a).total_cmp(&step(*b)))?;
    let quiet = mean(&blocks[best.saturating_sub(8)..best]) / BLOCK as f32;
    let loud = blocks[best..(best + 4).min(blocks.len())]
        .iter()
        .fold(0f32, |m, x| m.max(*x))
        / BLOCK as f32;
    let over = (quiet * 6.).max(loud * 0.03);
    let from = first + (best as i64 - 2) * BLOCK;
    (from..from + 6 * BLOCK).find(|i| sharp(*i) > over)
}

/// What was found in part of a source.
pub struct Analysis {
    pub region: (u64, u64),
    onsets: Vec<Onset>,
    /// Rise at every window from the first one inside the region.
    flux: Vec<f32>,
    first: u64,
}

/// Looks at `region`, on a few threads. What surrounds it has no influence, so
/// the same region always gives the same answer. Parts seen before are free.
pub fn analyze(media: &Media, region: (u64, u64), progress: &Progress) -> Result<Analysis> {
    ensure!(
        region.0 < region.1 && region.1 <= media.frames,
        "Choose audio to analyze"
    );
    let span = CHUNK * STRIDE;
    let first = region.0.div_ceil(STRIDE);
    let last = region.1.div_ceil(STRIDE).max(first + 1);
    // A window just past the end can still be the one nearest to an attack.
    let wanted: Vec<u64> = (region.0 / span..=last / CHUNK).collect();
    let reach = MARGIN * STRIDE + SIZE as u64 * 2;
    let key = |c: u64| -> Key {
        let (from, to) = ((c * span).saturating_sub(reach), (c + 1) * span + reach);
        let (from, to) = (from.max(region.0), to.min(region.1));
        let mut places = media.places(from, to);
        places.push((u64::MAX, from, to));
        (media.origin().into(), c, places)
    };
    let kept = KEPT.get_or_init(Default::default);
    let lock = || kept.lock().unwrap_or_else(|e| e.into_inner());
    let find = |c: u64| {
        let mut kept = lock();
        let entry = kept.get_mut(&key(c))?;
        entry.0 = CLOCK.fetch_add(1, Relaxed);
        Some(entry.1.clone())
    };
    let mut chunks: Vec<Option<Arc<Chunk>>> = wanted.iter().map(|c| find(*c)).collect();
    let missing: Vec<usize> = (0..wanted.len()).filter(|i| chunks[*i].is_none()).collect();
    let made = look(&|| Feed::new(media, region, None), region, (&wanted, &missing), progress)?;
    {
        let mut kept = lock();
        for (i, chunk) in made {
            let chunk = Arc::new(chunk);
            chunks[i] = Some(chunk.clone());
            kept.insert(key(wanted[i]), (CLOCK.fetch_add(1, Relaxed), chunk));
        }
        while kept.len() > KEEP {
            let Some(oldest) = kept.iter().min_by_key(|e| e.1 .0).map(|e| e.0.clone()) else {
                break;
            };
            kept.remove(&oldest);
        }
    }
    Ok(gather(region, (&wanted, first, last), chunks.iter().flatten().map(|c| &**c)))
}
/// The same for a recording in memory. Nothing of it is kept.
pub(super) fn analyze_from<'a>(
    feed: &(dyn Fn() -> Result<Feed<'a>> + Sync),
    region: (u64, u64),
    progress: &Progress,
) -> Result<Analysis> {
    let first = region.0.div_ceil(STRIDE);
    let last = region.1.div_ceil(STRIDE).max(first + 1);
    let wanted: Vec<u64> = (region.0 / (CHUNK * STRIDE)..=last / CHUNK).collect();
    let all: Vec<usize> = (0..wanted.len()).collect();
    let mut made = look(feed, region, (&wanted, &all), progress)?;
    made.sort_by_key(|m| m.0);
    Ok(gather(region, (&wanted, first, last), made.iter().map(|m| &m.1)))
}
/// Look at those of the `wanted` chunks that are `missing`, on a few threads.
fn look<'a>(
    feed: &(dyn Fn() -> Result<Feed<'a>> + Sync),
    region: (u64, u64),
    (wanted, missing): (&[u64], &[usize]),
    progress: &Progress,
) -> Result<Vec<(usize, Chunk)>> {
    progress.begin(missing.len() as u64);
    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get() / 2);
    let threads = threads.clamp(1, 8).min(missing.len());
    std::thread::scope(|s| {
        let work = || -> Result<Vec<(usize, Chunk)>> {
            let mut worker = Worker::new(feed()?);
            let mut out = vec![];
            while let Some(&i) = missing.get(next.fetch_add(1, Relaxed)) {
                progress.step(0)?;
                out.push((i, worker.chunk(region, wanted[i])?));
                progress.step(1)?;
            }
            Ok(out)
        };
        let all: Vec<_> = (0..threads).map(|_| s.spawn(work)).collect();
        let mut out = vec![];
        for h in all {
            out.extend(
                h.join()
                    .map_err(|_| anyhow::anyhow!("Analysis stopped"))??,
            );
        }
        Ok(out)
    })
}
/// What the chunks of a region hold together.
fn gather<'a>(
    region: (u64, u64),
    (wanted, first, last): (&[u64], u64, u64),
    chunks: impl Iterator<Item = &'a Chunk>,
) -> Analysis {
    let mut onsets = vec![];
    let mut flux = Vec::with_capacity((last - first) as usize);
    for (c, chunk) in wanted.iter().zip(chunks) {
        onsets.extend(chunk.onsets.iter().copied());
        let base = c * CHUNK;
        let (a, b) = (first.max(base), last.min(base + CHUNK));
        if a < b {
            flux.extend_from_slice(&chunk.flux[(a - base) as usize..(b - base) as usize]);
        }
    }
    onsets.sort_by_key(|o| o.at);
    // Of onsets closer than can be told apart, the strongest stays.
    let beaten = |i: usize| {
        let o = &onsets[i];
        let close = |p: &&Onset| p.at.abs_diff(o.at) < APART;
        onsets[..i]
            .iter()
            .rev()
            .take_while(close)
            .any(|p| p.strength >= o.strength)
            || onsets[i + 1..]
                .iter()
                .take_while(close)
                .any(|p| p.strength > o.strength)
    };
    let apart = (0..onsets.len())
        .filter(|i| !beaten(*i))
        .map(|i| onsets[i])
        .collect();
    Analysis {
        region,
        onsets: apart,
        flux,
        first,
    }
}

/// How a recording keeps time.
#[derive(Clone, Debug, PartialEq)]
pub struct Tempo {
    pub bpm: f64,
    /// Every beat as a media frame.
    pub beats: Vec<u64>,
    /// Which of the first beats starts a bar.
    pub downbeat: usize,
    /// One tempo describes every beat to within about ten milliseconds.
    pub steady: bool,
    /// From 0 to 1.
    pub certainty: f32,
}
impl Analysis {
    /// The least strength that counts at a sensitivity from 0 to 100.
    pub(super) fn threshold(sense: f32) -> f32 {
        // From only the hardest hits to nearly every change.
        0.6 * 10f32.xpowf(-(sense.min(100.)) / 100. * 1.6)
    }
    pub fn found(&self, sense: u8) -> impl Iterator<Item = &Onset> {
        let least = Self::threshold(sense.into());
        self.onsets.iter().filter(move |o| o.strength >= least)
    }
    /// The same with how strong each is.
    pub fn strong(&self, sense: u8) -> Vec<(u64, f32)> {
        self.found(sense).map(|o| (o.at, o.strength)).collect()
    }
    pub fn onsets(&self, sense: u8) -> Vec<u64> {
        self.found(sense).map(|o| o.at).collect()
    }

    /// How well the rises repeat after `lag` windows, from 0 to 1.
    fn repeats(flux: &[f32]) -> impl Fn(f64) -> f64 + '_ {
        // Ten minutes tell enough.
        let flux = &flux[..flux.len().min((RATE_OF * 600.) as usize)];
        let most = (RATE_OF * 4.2) as usize;
        // A little blur forgives playing that is not to the window.
        let soft: Vec<f32> = (0..flux.len())
            .map(|i| {
                let at = |d: i64| {
                    let j = i as i64 + d;
                    flux.get(j as usize).copied().unwrap_or(0.)
                };
                0.4 * at(0) + 0.2 * (at(-1) + at(1)) + 0.1 * (at(-2) + at(2))
            })
            .collect();
        let table: Vec<f64> = (0..=most)
            .map(|lag| {
                if lag >= soft.len() {
                    return 0.;
                }
                let (a, b) = (&soft[..soft.len() - lag], &soft[lag..]);
                let mut dot = [0f32; 8];
                let mut total = 0f64;
                for (a, b) in a.chunks(4096).zip(b.chunks(4096)) {
                    dot.fill(0.);
                    for (a, b) in a.chunks_exact(8).zip(b.chunks_exact(8)) {
                        for k in 0..8 {
                            dot[k] += a[k] * b[k];
                        }
                    }
                    total += dot.iter().sum::<f32>() as f64;
                }
                // Short clips repeat fewer times at long lags.
                total * soft.len() as f64 / (soft.len() - lag) as f64
            })
            .collect();
        let whole = table[0].max(1e-12);
        move |lag| {
            let i = lag as usize;
            if i + 1 >= table.len() {
                return 0.;
            }
            let f = lag - i as f64;
            (table[i] + (table[i + 1] - table[i]) * f) / whole
        }
    }

    /// Tempo between 55 and 200 BPM, beats and bar starts for `meter` beats in
    /// a bar. None without a pulse.
    pub fn tempo(&self, meter: usize) -> Option<Tempo> {
        if self.flux.len() < RATE_OF as usize || self.onsets.len() < 4 {
            return None;
        }
        let repeats = Self::repeats(&self.flux);
        let room = self.flux.len() as f64 * 0.75;
        let score = |bpm: f64| {
            let lag = RATE_OF * 60. / bpm;
            let mut sum = 0.;
            let mut n = 0.;
            for k in 1..=4 {
                let lag = lag * k as f64;
                if lag < room && lag < RATE_OF * 4.1 {
                    // The best place close by, as long lags magnify small errors.
                    sum += (-1..=1)
                        .map(|d| repeats(lag + d as f64))
                        .fold(0f64, f64::max);
                    n += 1.;
                }
            }
            if n > 0. {
                sum / n
            } else {
                0.
            }
        };
        // Leans gently to the middle, as half and double both fit.
        let lean = |bpm: f64| (-0.5 * ((bpm / 120.).xlog2() / 1.5).powi(2)).xexp();
        let all = (0..)
            .map(|i| 55. * 1.004f64.powi(i))
            .take_while(|b| *b <= 200.);
        let mut bpm =
            all.max_by(|a, b| (score(*a) * lean(*a)).total_cmp(&(score(*b) * lean(*b))))?;
        let certainty = score(bpm);
        // Beats just as strong halfway between are beats too.
        if bpm * 2. <= 200. && score(bpm * 2.) >= certainty * 0.86 {
            bpm *= 2.;
        }
        if certainty < 0.05 {
            return None;
        }
        let beats = self.track(RATE_OF * 60. / bpm);
        if beats.len() < 3 {
            return None;
        }
        self.settle(beats, bpm, meter, certainty as f32)
    }

    /// The path of beats that best joins strong rises at an even pace.
    fn track(&self, period: f64) -> Vec<usize> {
        let n = self.flux.len();
        let mean = self.flux.iter().sum::<f32>() / n as f32;
        let spread = (self.flux.iter().map(|x| x * x).sum::<f32>() / n as f32 - mean * mean)
            .max(1e-12)
            .sqrt();
        let (near, far) = ((period * 0.6) as usize, (period * 1.7).ceil() as usize);
        let cost: Vec<f32> = (near.max(1)..=far)
            .map(|d| -400. * ((d as f64 / period).xln() as f32).powi(2) * 0.25)
            .collect();
        let near = near.max(1);
        let mut best = vec![0f32; n];
        let mut from = vec![u32::MAX; n];
        for i in 0..n {
            let own = (self.flux[i] / spread).min(8.);
            let (mut top, mut at) = (0f32, u32::MAX);
            for (k, c) in cost.iter().enumerate() {
                let Some(j) = i.checked_sub(near + k) else {
                    break;
                };
                let x = best[j] + c;
                if x > top {
                    (top, at) = (x, j as u32);
                }
            }
            best[i] = own + top;
            from[i] = at;
        }
        // End on the best beat of the last period.
        let tail = n.saturating_sub(period.ceil() as usize);
        let Some(mut i) = (tail..n).max_by(|a, b| best[*a].total_cmp(&best[*b])) else {
            return vec![];
        };
        let mut out = vec![i];
        while from[i] != u32::MAX {
            i = from[i] as usize;
            out.push(i);
        }
        out.reverse();
        out
    }

    /// Put beats on the attacks they stand for and fit one tempo to them.
    fn settle(&self, path: Vec<usize>, guess: f64, meter: usize, certainty: f32) -> Option<Tempo> {
        let least = Self::threshold(65.);
        let strong: Vec<&Onset> = self.onsets.iter().filter(|o| o.strength >= least).collect();
        let period = RATE as f64 * 60. / guess;
        let close = (period * 0.12).min(RATE as f64 * 0.045);
        let snap = |at: f64| -> Option<&Onset> {
            let i = strong.partition_point(|o| (o.at as f64) < at);
            strong[i.saturating_sub(1)..(i + 1).min(strong.len())]
                .iter()
                .copied()
                .min_by(|a, b| {
                    (a.at as f64 - at)
                        .abs()
                        .total_cmp(&(b.at as f64 - at).abs())
                })
                .filter(|o| (o.at as f64 - at).abs() <= close)
        };
        let places: Vec<f64> = path
            .iter()
            .map(|i| ((self.first + *i as u64) * STRIDE) as f64)
            .collect();
        // (beat number, frame) where there is an attack to go by. The number
        // counts periods, so a skipped beat does not shift the rest.
        let mut count = 0.;
        let mut held: Vec<(f64, f64, f32)> = vec![];
        for (i, at) in places.iter().enumerate() {
            if i > 0 {
                count += ((at - places[i - 1]) / period).round().max(1.);
            }
            if let Some(o) = snap(*at) {
                held.push((count, o.at as f64, o.weight));
            }
        }
        if held.len() < 3 {
            return None;
        }
        let line = |held: &[(f64, f64, f32)]| {
            let n = held.len() as f64;
            let (mx, my) = (
                held.iter().map(|h| h.0).sum::<f64>() / n,
                held.iter().map(|h| h.1).sum::<f64>() / n,
            );
            let (mut a, mut b) = (0., 0.);
            for h in held {
                a += (h.0 - mx) * (h.1 - my);
                b += (h.0 - mx) * (h.0 - mx);
            }
            let slope = a / b.max(1e-9);
            (slope, my - slope * mx)
        };
        // Once more without the beats that stand apart.
        let (slope, zero) = line(&held);
        let off = |h: &(f64, f64, f32), slope: f64, zero: f64| (h.1 - zero - slope * h.0).abs();
        let mut order: Vec<f64> = held.iter().map(|h| off(h, slope, zero)).collect();
        order.sort_by(f64::total_cmp);
        let usual = order[order.len() / 2].max(48.);
        let good: Vec<_> = held
            .iter()
            .filter(|h| off(h, slope, zero) <= usual * 3.)
            .copied()
            .collect();
        let (slope, zero) = if good.len() >= 3 {
            line(&good)
        } else {
            (slope, zero)
        };
        if slope.is_nan() || slope <= 0. {
            return None;
        }
        // Most music is made at a whole tempo. Take it if no beat moves by more
        // than a millisecond or two for that.
        let last = held[held.len() - 1].0;
        let middle = held[held.len() / 2].0;
        let near = [1., 2., 10.].into_iter().find_map(|n| {
            let whole = RATE as f64 * 60. / ((RATE as f64 * 60. / slope * n).round() / n);
            let far = last.max(1.) * 0.5 * (whole - slope).abs();
            (far <= 72.).then_some(whole)
        });
        let (slope, zero) = match near {
            Some(whole) => (whole, zero + (slope - whole) * middle),
            None => (slope, zero),
        };
        let far = order[(order.len() - 1) * 9 / 10];
        let steady = far <= RATE as f64 * 0.012;
        let bpm = RATE as f64 * 60. / slope;
        let (from, to) = (self.region.0 as f64, self.region.1 as f64);
        let mut beats: Vec<(f64, f64)> = vec![];
        if steady {
            // The whole region, from the first beat inside it.
            let first = ((from - zero - slope * 0.02) / slope).ceil();
            let mut k = first;
            while zero + slope * k < to {
                beats.push((k, (zero + slope * k).max(from)));
                k += 1.;
            }
        } else {
            // Follow the playing, evenly across beats without an attack.
            for w in held.windows(2) {
                let n = (w[1].0 - w[0].0).max(1.);
                for i in 0..n as usize {
                    beats.push((w[0].0 + i as f64, w[0].1 + (w[1].1 - w[0].1) * i as f64 / n));
                }
            }
            let last = held[held.len() - 1];
            beats.push((last.0, last.1));
        }
        let meter = meter.max(1);
        let base = beats.first()?.0;
        let mut weight = vec![(0f32, 0f32); meter];
        for h in &held {
            let w = &mut weight[(h.0 - base).rem_euclid(meter as f64) as usize];
            w.0 += h.2;
            w.1 += 1.;
        }
        let weight: Vec<f32> = weight.iter().map(|w| w.0 / w.1.max(1.)).collect();
        // The first beat unless another is clearly heavier.
        let mut downbeat = 0;
        for (i, w) in weight.iter().enumerate() {
            if *w > weight[downbeat] * 1.25 {
                downbeat = i;
            }
        }
        Some(Tempo {
            bpm,
            beats: beats.iter().map(|b| b.1.round() as u64).collect(),
            downbeat: downbeat.min(beats.len() - 1),
            steady,
            certainty: certainty.clamp(0., 1.),
        })
    }
}
