// SPDX-License-Identifier: GPL-3.0-or-later
//! How a sound is measured. It is put on a track of an empty project, as the
//! browser does it, a few notes play it, and what the whole engine gives is
//! looked at: how loud it is, when it comes and goes, where its weight lies,
//! how true its pitch is, how wide it is and how it moves.
use super::*;
use crate::{
    audio::{exact::Exact, pace, tests::until_still},
    session::{folders, preset::content::TrackSound, sequence::Expression, Note, Session, RATE},
};
use std::time::Duration;
use trackcraft_native::dsp::Meter;

const HZ: f64 = RATE as f64;
/// Ticks in a beat, at 120 beats a minute half a second.
const BEAT: f64 = crate::session::PPQ as f64;

/// A key that is struck at a time and held for a time, in seconds.
#[derive(Clone, Copy)]
pub struct Key {
    pub at: f64,
    pub long: f64,
    pub key: u8,
    pub velocity: u8,
    /// How hard it is pressed and how far the finger slides, from the start to
    /// the end of the note, as the note editor has them.
    pub touch: i8,
    pub timbre: i8,
}
pub fn keys(all: &[u8], velocity: u8, long: f64) -> Vec<Key> {
    let one = |key: &u8| Key {
        at: 0.,
        long,
        key: *key,
        velocity,
        touch: 0,
        timbre: 0,
    };
    all.iter().map(one).collect()
}
/// An empty project with the sound on its only track.
pub fn stage(rack: &Rack, keys: &[Key], long: f64) -> Result<Session> {
    let mut s = Session {
        master: 1.,
        ..Session::default()
    };
    let mut sound = TrackSound::with("Measured", sounding(rack.clone())?);
    (sound.keys, sound.lane.volume) = (true, 1.);
    let top = folders::Place {
        folder: 0,
        index: 0,
    };
    s.put_track(&sound, top)?;
    let ticks = |x: f64| (x * 2. * BEAT).round() as u32;
    let note = |k: &Key| Note {
        tick: ticks(k.at),
        key: k.key,
        len: ticks(k.long).max(1),
        velocity: k.velocity,
        expression: Expression {
            timbre: k.timbre,
            touch: k.touch,
            ..Expression::default()
        },
        ops: Default::default(),
    };
    let notes = keys.iter().map(note).collect();
    let clip = s.tracks[0].append_notes(notes, (long * HZ) as u64)?;
    s.tracks[0].lane.clips = vec![clip];
    s.conform()?;
    Ok(s)
}
/// What the engine gives, in stereo, and the processor time that it took.
/// Ends early once nothing has sounded for a while behind `from`.
pub fn hear(s: &Session, from: f64, most: f64) -> Result<(Vec<f32>, Duration)> {
    let begun = pace::worked();
    let frames = |x: f64| (x * HZ) as usize;
    let pcm = until_still(s, frames(from), frames(most))?;
    Ok((pcm, pace::worked() - begun))
}

pub fn db(x: f64) -> f64 {
    20. * x.max(1e-9).xlog10()
}
/// The loudest four tenths of a second in LUFS, and the highest sample in dB.
pub fn loud(pcm: &[f32]) -> (f64, f64) {
    let mut m = Meter::new(RATE, 2, false);
    m.push(pcm);
    // What is shorter than the window counts as if silence followed.
    if pcm.len() < RATE as usize {
        m.push(&vec![0.; RATE as usize - pcm.len()]);
    }
    (m.result().momentary_max, db(m.peak))
}
/// Levels of every hundredth of a second, in dB.
pub fn envelope(pcm: &[f32]) -> Vec<f64> {
    let each = pcm.chunks(RATE as usize / 100 * 2);
    let level = |c: &[f32]| c.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / c.len() as f64;
    each.map(|c| db(level(c).sqrt())).collect()
}

/// Frames that one picture of the spectrum takes in, and how far they lie apart.
const WINDOW: usize = 4096;
pub const HOP: usize = 2048;
/// Bands in an octave, from 25 Hz on.
pub const EACH: usize = 6;
pub const BANDS: usize = EACH * 9 + 2;
const LOW: f64 = 25.;
pub type Bands = [f64; BANDS];
pub fn middle(band: usize) -> f64 {
    LOW * ((band as f64 + 0.5) / EACH as f64).xexp2()
}
/// A Fourier transform in place, of a length that is a power of two.
fn transform(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    for i in 0..n {
        let j = i.reverse_bits() >> (usize::BITS - n.trailing_zeros());
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut half = 1;
    while half < n {
        let turns: Vec<(f64, f64)> = (0..half)
            .map(|k| -std::f64::consts::PI * k as f64 / half as f64)
            .map(|a| (a.xcos(), a.xsin()))
            .collect();
        for from in (0..n).step_by(half * 2) {
            for (k, (c, s)) in turns.iter().enumerate() {
                let (a, b) = (from + k, from + k + half);
                let (x, y) = (re[b] * c - im[b] * s, re[b] * s + im[b] * c);
                (re[b], im[b]) = (re[a] - x, im[a] - y);
                (re[a], im[a]) = (re[a] + x, im[a] + y);
            }
        }
        half *= 2;
    }
}
/// Power by frequency of one channel pair, `n` frames from a
/// place on and silence up to `size`.
pub fn power(pcm: &[f32], from: usize, n: usize, size: usize) -> Vec<f64> {
    let (mut re, mut im) = (vec![0.; size], vec![0.; size]);
    for i in 0..n {
        let Some(f) = pcm.get((from + i) * 2..(from + i) * 2 + 2) else {
            break;
        };
        let w = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n as f64).xcos();
        (re[i], im[i]) = (f[0] as f64 * w, f[1] as f64 * w);
    }
    transform(&mut re, &mut im);
    // Left and right lie in the real and the imaginary part. The power of both
    // is what lies at a place and at its mirror.
    let at = |i: usize| re[i] * re[i] + im[i] * im[i];
    let scale = 1. / (n as f64 * n as f64);
    (0..size / 2)
        .map(|i| (at(i) + at((size - i) % size)) * scale)
        .collect()
}
/// Levels of the bands in dB, one picture after another.
pub fn pictures(pcm: &[f32]) -> Vec<Bands> {
    let n = (pcm.len() / 2).saturating_sub(WINDOW) / HOP + 1;
    (0..n)
        .map(|i| bands(&power(pcm, i * HOP, WINDOW, WINDOW)))
        .collect()
}
fn bands(p: &[f64]) -> Bands {
    let step = HZ / 2. / p.len() as f64;
    std::array::from_fn(|b| {
        let edge = |b: usize| LOW * (b as f64 / EACH as f64).xexp2() / step;
        let (from, to) = (edge(b), edge(b + 1));
        // A band narrower than one place takes its share of it.
        let (mut sum, mut i) = (0., from.floor());
        while i < to {
            let part = (to.min(i + 1.) - from.max(i)).max(0.);
            sum += part * p.get(i as usize).copied().unwrap_or(0.);
            i += 1.;
        }
        10. * sum.max(1e-18).xlog10()
    })
}
/// How far two takes are apart: the mean difference in dB of everything that
/// one of them has within 50 dB of the loudest.
pub fn change(a: &[Bands], b: &[Bands]) -> f64 {
    let all = a.iter().chain(b).flatten();
    let floor = all.fold(-180f64, |m, x| m.max(*x)) - 50.;
    let silent = [-180.; BANDS];
    let (mut sum, mut n) = (0., 0);
    for i in 0..a.len().max(b.len()) {
        let (a, b) = (a.get(i).unwrap_or(&silent), b.get(i).unwrap_or(&silent));
        for (x, y) in a.iter().zip(b) {
            if x.max(*y) > floor {
                sum += (x.max(floor) - y.max(floor)).abs();
                n += 1;
            }
        }
    }
    sum / n.max(1) as f64
}
/// The mean power of some pictures, in dB.
pub fn mean(all: &[Bands]) -> Bands {
    std::array::from_fn(|b| {
        let sum: f64 = all
            .iter()
            .map(|p| (p[b] / 10. * 10f64.xlog2()).xexp2())
            .sum();
        10. * (sum / all.len().max(1) as f64).max(1e-18).xlog10()
    })
}
/// Where the weight of a spectrum lies, in hertz: the middle of the amplitudes
/// over the octaves.
pub fn weight(b: &Bands) -> f64 {
    let amp = |x: f64| (x / 20. * 10f64.xlog2()).xexp2();
    let (mut sum, mut all) = (0., 0.);
    for (i, x) in b.iter().enumerate() {
        sum += amp(*x) * middle(i).xlog2();
        all += amp(*x);
    }
    (sum / all).xexp2()
}
/// How much the bands that can be heard go up and down, in dB, apart from
/// what rises or falls all the time.
pub fn motion(all: &[Bands]) -> f64 {
    if all.len() < 4 {
        return 0.;
    }
    let m = mean(all);
    let floor = m.iter().fold(-180f64, |a, x| a.max(*x)) - 35.;
    let n = all.len() as f64;
    let (mut sum, mut weight) = (0., 0.);
    for b in (0..BANDS).filter(|b| m[*b] > floor) {
        let y = |i: usize| all[i][b].max(floor - 15.);
        let my = (0..all.len()).map(y).sum::<f64>() / n;
        let x = |i: usize| i as f64 - (n - 1.) / 2.;
        let slope = (0..all.len()).map(|i| x(i) * y(i)).sum::<f64>();
        let slope = slope / (0..all.len()).map(|i| x(i) * x(i)).sum::<f64>();
        let off = |i: usize| (y(i) - my - slope * x(i)).powi(2);
        let w = m[b] - floor;
        sum += w * ((0..all.len()).map(off).sum::<f64>() / n).sqrt();
        weight += w;
    }
    sum / weight.max(1e-9)
}
/// How far the pitch is off in cents, and which share of the sound belongs to
/// the key: its harmonics, and those of the two octaves below.
pub fn pitch(pcm: &[f32], from: f64, key: u8) -> (f64, f64) {
    const LONG: usize = 1 << 15;
    // Silence behind it makes the places finer.
    let from = ((from * HZ) as usize * 2).min(pcm.len());
    let p = power(&pcm[from..], 0, LONG, LONG * 4);
    let step = HZ / (LONG * 4) as f64;
    let hertz = 440. * ((key as f64 - 69.) / 12.).xexp2();
    let at = |i: usize| p.get(i).map_or(0., |x| x.sqrt());
    let amp = |f: f64| {
        let i = (f / step).round().max(1.) as usize;
        let (a, b, c) = (at(i - 1), at(i), at(i + 1));
        let d = f / step - i as f64;
        b + d * (c - a) / 2. + d * d * ((a + c) / 2. - b)
    };
    let parts = [0.25, 0.5, 1., 2., 3., 4., 5., 6., 8.];
    let score = |c: i32| {
        let f = hertz * (c as f64 / 1200.).xexp2();
        parts.iter().map(|k| amp(f * k)).sum::<f64>()
    };
    let best = (-100..=100).max_by(|a, b| score(*a).total_cmp(&score(*b)));
    let low = (28. / step) as usize;
    let all: f64 = p.iter().skip(low).sum();
    let near = |i: usize| {
        let k = i as f64 * step / (hertz / 4.);
        let off = (k - k.round()).abs() * hertz / 4.;
        // A place counts within 45 cents, or the width of what is heard so short.
        off < i as f64 * step * 0.026 || off < 2. * HZ / LONG as f64
    };
    let own = p.iter().enumerate().skip(low);
    let own: f64 = own.filter(|(i, _)| near(*i)).map(|x| x.1).sum();
    (best.unwrap_or(0) as f64, own / all.max(1e-18))
}
/// How much there is at the sides against the middle, in dB, and how much is
/// lost where both sides are heard as one.
pub fn width(pcm: &[f32]) -> (f64, f64) {
    let (mut mid, mut side, mut all) = (1e-12, 1e-12, 1e-12);
    for f in pcm.chunks(2) {
        let (l, r) = (f[0] as f64, f[1] as f64);
        mid += ((l + r) / 2.).powi(2);
        side += ((l - r) / 2.).powi(2);
        all += (l * l + r * r) / 2.;
    }
    let ten = |x: f64| 10. * x.xlog10();
    (ten(side / mid), ten(all / mid))
}
/// So many numbers below the normal range may be met where a sound ends. It is
/// five milliseconds of both sides.
const PASSING: usize = 480;
/// Whether the sound comes to rest, and nothing below the normal range was left
/// on the way. Gives the second at which the last sample sounds. What takes
/// longer than was listened to, as the repeats of a long delay do, has to be far
/// below hearing by then and still on its way down. That it ends at exactly zero
/// is what `audio/tail_tests.rs` holds every device to.
pub fn rest(pcm: &[f32]) -> Result<f64> {
    // A few on the way to zero cost nothing that could be noticed.
    let mut small = (0, 0);
    for (i, x) in pcm.iter().enumerate() {
        ensure!(x.is_finite(), "no number at {:.3} s", i as f64 / 2. / HZ);
        if x.is_subnormal() {
            small = (small.0 + 1, i);
        }
    }
    ensure!(
        small.0 <= PASSING,
        "{} numbers below the normal range, up to {:.3} s",
        small.0,
        small.1 as f64 / 2. / HZ
    );
    let last = pcm.iter().rposition(|x| *x != 0.).map_or(0, |i| i / 2);
    if last + RATE as usize / 2 >= pcm.len() / 2 {
        let second = RATE as usize * 2;
        let end = |back: usize| {
            let part = &pcm[pcm.len() - (back + 1) * second..][..second];
            let most = part.iter().fold(1e-40f32, |m, x| m.max(x.abs()));
            20. * (most as f64).xlog10()
        };
        let (now, before) = (end(0), end(4));
        ensure!(
            now < -110. && now < before - 3.,
            "it never comes to rest: {now:.0} dB at the end, {before:.0} dB before"
        );
    }
    Ok(last as f64 / HZ)
}
