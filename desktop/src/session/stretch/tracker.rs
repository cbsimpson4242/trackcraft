// SPDX-License-Identifier: GPL-3.0-or-later
//! The pitch of one voice over time, and a mark on every one of its periods.
//!
//! Nothing of this is saved. Results stay in memory, named by the audio they
//! were made from, so they are made again whenever that is other audio.
use super::*;
use crate::audio::exact::Exact;
use std::sync::{Mutex, OnceLock};

/// One period of a voiced sound.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::session) struct Mark {
    /// Media frame of its middle.
    pub at: f64,
    /// Frames to the next one.
    pub period: f64,
}
/// What is known about a stretch of audio: its voiced runs, in order.
#[derive(Debug, Default, PartialEq)]
pub(in crate::session) struct Voice {
    pub runs: Vec<Vec<Mark>>,
}

/// Every size of the analysis, from the rate alone.
struct Sizes {
    /// Frames in a second.
    rate: f64,
    /// Frames per frame of the thinned copy.
    thin: i64,
    /// Between two looks, and what one compares, in thinned frames.
    stride: i64,
    window: i64,
    /// Shortest and longest period, in thinned frames.
    lags: (i64, i64),
}
fn sizes(rate: u32) -> Sizes {
    let thin = (rate / 16_000).max(1);
    let own = rate as f64 / thin as f64;
    Sizes {
        rate: rate as f64,
        thin: thin as i64,
        stride: (own * 0.01).round() as i64,
        window: (own * 0.022).round() as i64 / 4 * 4,
        // 2 kHz down to 55 Hz.
        lags: ((own / 2000.) as i64, (own / 55.).ceil() as i64),
    }
}

/// Looks of the tracker in one chunk of work.
const LOOKS: usize = 256;
/// Possible periods remembered for each look.
const GUESSES: usize = 6;
/// Fewest looks that make a voiced run.
const SHORT: usize = 3;
/// Quietest sound that has a pitch.
const FAINT: f32 = 1e-4;

#[derive(Clone, Copy, Default)]
struct Guess {
    lag: f32,
    /// How well the sound repeats after it.
    fit: f32,
}

/// Recordings kept, and what they are named by.
const KEEP: usize = 64;
type Key = (PathBuf, Vec<(u64, u64, u64)>, (u64, u64));
type Kept = Vec<(Key, Arc<Voice>)>;
static KEPT: OnceLock<Mutex<Kept>> = OnceLock::new();

/// Find the voice between two media frames. What was found before is free.
pub(in crate::session) fn listen(
    media: &Media,
    region: (u64, u64),
    progress: &Progress,
) -> Result<Arc<Voice>> {
    let key: Key = (
        media.origin().into(),
        media.places(region.0, region.1),
        region,
    );
    let kept = KEPT.get_or_init(Default::default);
    let lock = || kept.lock().unwrap_or_else(|e| e.into_inner());
    {
        let mut kept = lock();
        if let Some(i) = kept.iter().position(|k| k.0 == key) {
            let found = kept.remove(i);
            let voice = found.1.clone();
            kept.push(found);
            return Ok(voice);
        }
    }
    let feed = || Feed::new(media, region, None);
    let voice = Arc::new(find(&feed, media.rate, region, progress)?);
    let mut kept = lock();
    kept.push((key, voice.clone()));
    if kept.len() > KEEP {
        kept.remove(0);
    }
    Ok(voice)
}

pub(super) fn find<'a>(
    source: &(dyn Fn() -> Result<Feed<'a>> + Sync),
    rate: Rate,
    region: (u64, u64),
    progress: &Progress,
) -> Result<Voice> {
    let size = sizes(rate.hz());
    let hop = (size.stride * size.thin) as u64;
    let count = ((region.1 - region.0) / hop + 1) as usize;
    let chunks = count.div_ceil(LOOKS);
    progress.begin(chunks as u64);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get() / 2);
    let threads = threads.clamp(1, 8).min(chunks);
    // Every look is a function of the audio around it alone.
    let mut made = std::thread::scope(|s| {
        let work = || -> Result<Vec<(usize, Vec<[Guess; GUESSES]>)>> {
            let mut feed = source()?;
            let mut out = vec![];
            loop {
                let c = next.fetch_add(1, Relaxed);
                if c >= chunks {
                    return Ok(out);
                }
                progress.step(0)?;
                let looks = c * LOOKS..((c + 1) * LOOKS).min(count);
                out.push((c, guesses(&mut feed, region.0, looks, &size)?));
                progress.step(1)?;
            }
        };
        let all: Vec<_> = (0..threads).map(|_| s.spawn(work)).collect();
        let mut out = vec![];
        for h in all {
            let r = h.join();
            out.extend(r.map_err(|_| anyhow::anyhow!("Analysis stopped"))??);
        }
        Ok::<_, anyhow::Error>(out)
    })?;
    made.sort_by_key(|m| m.0);
    let looks: Vec<[Guess; GUESSES]> = made.into_iter().flat_map(|m| m.1).collect();
    let track = follow(&looks);
    let mut voice = Voice::default();
    let mut feed = source()?;
    let mut i = 0;
    while i < track.len() {
        if track[i] == 0. {
            i += 1;
            continue;
        }
        let from = i;
        while i < track.len() && track[i] > 0. {
            i += 1;
        }
        if i - from >= SHORT {
            ensure!(!progress.cancelled(), "Cancelled. Nothing changed");
            let run: Vec<f64> = track[from..i]
                .iter()
                .map(|l| *l as f64 * size.thin as f64)
                .collect();
            let first = region.0 as i64 + (from as u64 * hop) as i64;
            let marks = mark(&mut feed, region, first, hop as f64, &run)?;
            if marks.len() >= SHORT {
                voice.runs.push(marks);
            }
        }
    }
    Ok(voice)
}

/// Periods that a sound may have at some looks, best first.
fn guesses(
    feed: &mut Feed,
    zero: u64,
    looks: std::ops::Range<usize>,
    size: &Sizes,
) -> Result<Vec<[Guess; GUESSES]>> {
    let Sizes {
        rate,
        thin,
        stride,
        window,
        lags: (short, long),
    } = *size;
    let reach = (window + long) / 2 + 4;
    let first = looks.start as i64 * stride - reach;
    let frames = (looks.len() as i64 * stride + 2 * reach) as usize;
    // A thinned copy of both channels, free of what is above its range.
    let half = 2 * thin;
    let from = zero as i64 + first * thin - half;
    let mut data = vec![0.; (frames as i64 * thin + 2 * half) as usize * 2];
    feed.read(from, &mut data)?;
    let taper: Vec<f32> = (0..=2 * half)
        .map(|i| (0.5 - 0.5 * (TAU * (i + 1) as f64 / (2 * half + 2) as f64).xcos()) as f32)
        .collect();
    let whole: f32 = taper.iter().sum();
    let mut x = vec![0f32; frames * 2];
    for (i, y) in x.chunks_exact_mut(2).enumerate() {
        let at = &data[i * thin as usize * 2..];
        for (f, w) in at.chunks_exact(2).zip(&taper) {
            y[0] += f[0] * w;
            y[1] += f[1] * w;
        }
        y[0] /= whole;
        y[1] /= whole;
    }
    // A rumble or an offset would look like a pitch.
    let mut slow = [0f32; 2];
    let mut flat = x.clone();
    let ease = 1. - (-(TAU * 40.) * thin as f64 / rate).xexp() as f32;
    for f in flat.chunks_exact_mut(2) {
        for c in 0..2 {
            slow[c] += (f[c] - slow[c]) * ease;
            f[c] -= slow[c];
        }
    }
    let mut fits = vec![0f32; (long - short + 3) as usize];
    let mut out = Vec::with_capacity(looks.len());
    for k in 0..looks.len() as i64 {
        let centre = k * stride + reach;
        let mut best = [Guess::default(); GUESSES];
        for (i, fit) in fits.iter_mut().enumerate() {
            let lag = short - 1 + i as i64;
            // The two windows lie evenly around the look.
            let a = centre - (window + lag) / 2;
            let part = |a: i64| &flat[a as usize * 2..(a + window) as usize * 2];
            *fit = close(part(a), part(a + lag));
        }
        for i in 1..fits.len() - 1 {
            let (a, b, c) = (fits[i - 1], fits[i], fits[i + 1]);
            if b < 0.3 || b < a || b <= c {
                continue;
            }
            // The top of a parabola through the three.
            let bend = a - 2. * b + c;
            let off = if bend < -1e-9 {
                0.5 * (a - c) / bend
            } else {
                0.
            };
            let guess = Guess {
                lag: (short - 1 + i as i64) as f32 + off,
                fit: (b - 0.25 * (a - c) * off).min(1.),
            };
            let place = best.iter().position(|g| worth(&guess) > worth(g));
            if let Some(p) = place {
                best[p..].rotate_right(1);
                best[p] = guess;
            }
        }
        out.push(best);
    }
    Ok(out)
}
/// Twice a period repeats as well as the period does. Prefer the short one.
fn worth(g: &Guess) -> f32 {
    match g.lag > 0. {
        true => g.fit - 0.05 * (g.lag / 10.).max(1.).xlog2(),
        false => -1.,
    }
}
/// Correlation of two equally long pieces from -1 to 1, and nothing where
/// either is as good as silent.
fn close(a: &[f32], b: &[f32]) -> f32 {
    let mut sums = [[0f32; 8]; 3];
    for (x, y) in a.chunks_exact(8).zip(b.chunks_exact(8)) {
        for k in 0..8 {
            sums[0][k] += x[k] * y[k];
            sums[1][k] += x[k] * x[k];
            sums[2][k] += y[k] * y[k];
        }
    }
    let [dot, p, q] = sums.map(|s| s.iter().sum::<f32>());
    if p.min(q) < FAINT * FAINT * a.len() as f32 {
        return 0.;
    }
    dot / (p * q).sqrt()
}

/// The most likely course of the pitch: a period for every look, in thinned
/// frames, or zero where there is none.
fn follow(looks: &[[Guess; GUESSES]]) -> Vec<f32> {
    const NONE: usize = GUESSES;
    /// A step between voiced and unvoiced, and one of a whole octave.
    const TURN: f32 = 0.12;
    const OCTAVE: f32 = 0.9;
    let mut cost = [0f32; GUESSES + 1];
    let mut back: Vec<[u8; GUESSES + 1]> = Vec::with_capacity(looks.len());
    let mut was = [Guess::default(); GUESSES];
    for (n, look) in looks.iter().enumerate() {
        let mut next = [f32::MAX; GUESSES + 1];
        let mut from = [NONE as u8; GUESSES + 1];
        for j in 0..=NONE {
            let own = match j {
                NONE => look.iter().map(worth).fold(0f32, f32::max).max(0.) * 0.9,
                _ if look[j].lag > 0. => 1. - worth(&look[j]),
                _ => continue,
            };
            for i in 0..=NONE {
                if i < NONE && (n == 0 || was[i].lag <= 0.) {
                    continue;
                }
                let step = match (i, j) {
                    (NONE, NONE) => 0.,
                    (NONE, _) | (_, NONE) => TURN,
                    _ => OCTAVE * (was[i].lag / look[j].lag).xlog2().abs(),
                };
                let all = cost[i] + step + own;
                if all < next[j] {
                    (next[j], from[j]) = (all, i as u8);
                }
            }
        }
        // Only differences count.
        let least = next.iter().fold(f32::MAX, |m, c| m.min(*c));
        cost = next.map(|c| if c == f32::MAX { 1e9 } else { c - least });
        was = *look;
        back.push(from);
    }
    let mut at = (0..=NONE)
        .min_by(|a, b| cost[*a].total_cmp(&cost[*b]))
        .unwrap_or(NONE);
    let mut out = vec![0f32; looks.len()];
    for n in (0..looks.len()).rev() {
        if at < NONE {
            out[n] = looks[n][at].lag;
        }
        at = back[n][at] as usize;
    }
    out
}

/// Marks a period apart, all at the same place of the wave. `periods` are for
/// looks from media frame `first`, `hop` apart.
fn mark(
    feed: &mut Feed,
    region: (u64, u64),
    first: i64,
    hop: f64,
    periods: &[f64],
) -> Result<Vec<Mark>> {
    let last = first + ((periods.len() - 1) as f64 * hop) as i64;
    let longest = periods.iter().fold(0f64, |m, p| m.max(*p));
    // The first and last mark may lie half a hop outside, and look on from there.
    let margin = (longest * 3. + hop) as i64 + 16;
    let base = first - margin;
    let mut data = vec![0.; (last + margin - base) as usize * 2];
    feed.read(base, &mut data)?;
    let period = |at: f64| {
        let x = ((at - first as f64) / hop).clamp(0., (periods.len() - 1) as f64);
        let i = (x as usize).min(periods.len().saturating_sub(2));
        let next = periods[(i + 1).min(periods.len() - 1)];
        periods[i] + (next - periods[i]) * (x - i as f64)
    };
    let loud = |i: i64| {
        let i = (i - base) as usize * 2;
        data[i] * data[i] + data[i + 1] * data[i + 1]
    };
    // Begin in the loudest part, at the strongest pulse there.
    let middle = (0..periods.len())
        .map(|i| {
            let at = first + (i as f64 * hop) as i64;
            let p = periods[i] as i64;
            let sum: f32 = (at - p / 2..at + p / 2).map(loud).sum();
            (sum / p as f32, at)
        })
        .fold((-1f32, first), |b, x| if x.0 > b.0 { x } else { b })
        .1;
    let p = period(middle as f64) as i64;
    let wide = (p / 12).max(1);
    let start = (middle - p / 2..middle + p / 2)
        .map(|i| ((i - wide..=i + wide).map(loud).sum::<f32>(), i))
        .fold((-1f32, middle), |b, x| if x.0 > b.0 { x } else { b })
        .1;
    // One period further, to where the wave looks the same again.
    let step = |from: f64, way: f64| -> f64 {
        let p = period(from + way * period(from) * 0.5);
        let half = (p * 0.5) as i64 / 2 * 2;
        let about = from.round() as i64;
        let to = about + (way * p).round() as i64;
        let reach = (p * 0.12).max(2.) as i64;
        let part = |at: i64| {
            let i = (at - half - base) as usize * 2;
            &data[i..i + half as usize * 4]
        };
        let own = part(about);
        let score = |at: i64| match at - half < base || at + half >= last + margin {
            true => -1.,
            false => close(own, part(at)),
        };
        let coarse = (p / 100.).max(1.) as i64;
        let (mut best, mut at) = (score(to), to);
        for k in 1..=reach / coarse {
            for i in [to - k * coarse, to + k * coarse] {
                let s = score(i);
                if s > best {
                    (best, at) = (s, i);
                }
            }
        }
        for i in at - coarse + 1..at + coarse {
            let s = score(i);
            if s > best {
                (best, at) = (s, i);
            }
        }
        // Too unlike: go on by what the track says.
        if best < 0.4 {
            return from + way * p;
        }
        let (a, c) = (score(at - 1), score(at + 1));
        let bend = a - 2. * best + c;
        let off = if bend < -1e-9 {
            0.5 * (a - c) / bend
        } else {
            0.
        };
        at as f64 + (off as f64).clamp(-0.5, 0.5) + from - about as f64
    };
    let (lo, hi) = (
        (first as f64 - hop * 0.5).max(region.0 as f64),
        (last as f64 + hop * 0.5).min(region.1 as f64),
    );
    let mut places = vec![start as f64];
    loop {
        let at = places[places.len() - 1];
        let next = step(at, -1.);
        if next < lo || next >= at {
            break;
        }
        places.push(next);
    }
    places.reverse();
    loop {
        let at = places[places.len() - 1];
        let next = step(at, 1.);
        if next > hi || next <= at {
            break;
        }
        places.push(next);
    }
    // Fine enough, and the same after any sum with whole frames.
    let fine = |x: f64| (x * 64.).round() / 64.;
    let mut marks: Vec<Mark> = places
        .windows(2)
        .map(|w| Mark {
            at: fine(w[0]),
            period: fine(w[1]) - fine(w[0]),
        })
        .collect();
    if let (Some(m), Some(at)) = (marks.last().copied(), places.last()) {
        marks.push(Mark {
            at: fine(*at),
            period: m.period,
        });
    }
    Ok(marks)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every period of a sawtooth whose pitch wavers, and where each begins.
    fn saw(frames: usize) -> (Vec<f32>, Vec<f64>) {
        let (mut phase, mut out, mut starts) = (0f64, vec![], vec![]);
        for i in 0..frames {
            let t = i as f64 / RATE as f64;
            let hz = 180. * 2f64.powf(0.5 / 12. * (TAU * 5.5 * t).sin());
            out.push((0.4 - 0.8 * phase) as f32);
            phase += hz / RATE as f64;
            if phase >= 1. {
                phase -= 1.;
                starts.push(i as f64 + 1. - phase / (hz / RATE as f64));
            }
        }
        (out, starts)
    }
    fn media(x: &[f32]) -> Result<Arc<Media>> {
        let track = create("Voice".into(), |w| {
            for x in x {
                w.write_sample(*x)?;
                // The other way round, which a sum of both would lose.
                w.write_sample(-*x)?;
            }
            Ok(())
        })?;
        Ok(track.media.clone())
    }

    #[test]
    fn a_wavering_sawtooth_has_one_mark_in_every_period() -> Result<()> {
        let (x, starts) = saw(96_000);
        let voice = listen(&*media(&x)?, (0, 96_000), &Progress::default())?;
        assert_eq!(voice.runs.len(), 1);
        let marks = &voice.runs[0];
        assert!(marks[0].at < 700. && marks[marks.len() - 1].at > 95_000.);
        // The same place of the wave, to within two frames.
        let phase = |m: &Mark| {
            let i = starts.partition_point(|s| *s <= m.at).max(1);
            m.at - starts[i - 1]
        };
        let mut all: Vec<f64> = marks
            .iter()
            .filter(|m| (1_000. ..95_000.).contains(&m.at))
            .map(|m| {
                let i = starts.partition_point(|s| *s <= m.at).max(1);
                let p = phase(m);
                // A mark at the jump may fall on either side of it.
                let length = starts.get(i).map_or(267., |s| s - starts[i - 1]);
                if p > length / 2. {
                    p - length
                } else {
                    p
                }
            })
            .collect();
        let inside = starts
            .iter()
            .filter(|s| (1_000. ..95_000.).contains(*s))
            .count();
        assert!(all.len().abs_diff(inside) <= 1, "{} {inside}", all.len());
        all.sort_by(f64::total_cmp);
        let spread = all[all.len() - 1] - all[0];
        assert!(
            spread < 4.,
            "{spread}: {} to {}",
            all[0],
            all[all.len() - 1]
        );
        Ok(())
    }

    #[test]
    fn noise_and_silence_have_no_pitch() -> Result<()> {
        let noise = |i: u64| {
            let mut x = (i + 5).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            x = (x ^ x >> 31).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            (x >> 40) as f32 / (1 << 23) as f32 - 1.
        };
        let x: Vec<f32> = (0..96_000)
            .map(|i| if i < 48_000 { noise(i) * 0.3 } else { 0. })
            .collect();
        let voice = listen(&*media(&x)?, (0, 96_000), &Progress::default())?;
        assert!(voice.runs.is_empty(), "{:?}", voice.runs);
        Ok(())
    }

    #[test]
    fn a_rewritten_recording_is_listened_to_again() -> Result<()> {
        let tone = |hz: f64| -> Vec<f32> {
            (0..48_000)
                .map(|i| (TAU * hz * i as f64 / RATE as f64).sin() as f32 * 0.4)
                .collect()
        };
        for hz in [150., 300., 150.] {
            let voice = listen(&*media(&tone(hz))?, (0, 48_000), &Progress::default())?;
            let marks = &voice.runs[0];
            let period = marks[marks.len() / 2].period;
            assert!((period - 48_000. / hz).abs() < 0.2, "{hz}: {period}");
        }
        let stopped = Progress::default();
        stopped.cancel();
        assert!(listen(&*media(&tone(222.))?, (0, 48_000), &stopped).is_err());
        Ok(())
    }
}
