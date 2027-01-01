// SPDX-License-Identifier: GPL-3.0-or-later
//! Offline sample rate conversion for finished audio.
//!
//! A long Kaiser-windowed sinc is evaluated at the exact rational position of
//! every output frame, so no error builds up over a long render. The filter is
//! linear phase and its delay is removed: output frame 0 is input frame 0.
//! Everything the output rate cannot hold is gone by its Nyquist frequency.
//! Only a filter length of input stays in memory.
use crate::audio::exact::Exact;
use anyhow::{ensure, Result};
use std::{f64::consts::PI, sync::Arc};

/// Design attenuation. The tests hold the 32-bit float output to 120 dB.
const STOP_DB: f64 = 140.;
/// Flat up to 20 kHz when the lower rate is 44.1 kHz, and in proportion above.
const PASS: f64 = 20_000. / 22_050.;
/// Above this many positions, coefficients are worked out as they are needed.
const MAX_PHASES: u64 = 2048;

fn bessel(x: f64) -> f64 {
    let (mut sum, mut term, q) = (1., 1., x * x / 4.);
    for k in 1..200 {
        term *= q / (k * k) as f64;
        sum += term;
        if term < 1e-17 * sum {
            break;
        }
    }
    sum
}
fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

/// The filter for one pair of rates, shared by every file that uses it.
pub struct Kernel {
    up: u64,
    down: u64,
    /// Input frames used on each side of an output frame.
    half: usize,
    cutoff: f64,
    beta: f64,
    bank: Vec<f64>,
}
impl Kernel {
    pub fn new(from: u32, to: u32) -> Result<Arc<Self>> {
        ensure!(
            (1000..=768_000).contains(&from) && (1000..=768_000).contains(&to),
            "Unsupported sample rate"
        );
        let (from, to) = (u64::from(from), u64::from(to));
        let common = gcd(from, to);
        // In cycles per input frame.
        let stop = 0.5 * from.min(to) as f64 / from as f64;
        let band = stop * (1. - PASS);
        let taps = (STOP_DB - 7.95) / (2.285 * 2. * PI * band);
        let mut kernel = Self {
            up: to / common,
            down: from / common,
            half: (taps / 2.).ceil() as usize + 1,
            cutoff: stop - band / 2.,
            beta: 0.1102 * (STOP_DB - 8.7),
            bank: vec![],
        };
        // Whole groups of eight taps let the compiler use vector registers.
        kernel.half = kernel.half.next_multiple_of(4);
        if kernel.up <= MAX_PHASES {
            for phase in 0..kernel.up {
                let row = kernel.row(phase);
                kernel.bank.extend(row);
            }
        }
        Ok(Arc::new(kernel))
    }
    fn row(&self, phase: u64) -> Vec<f64> {
        let half = self.half as f64;
        let i0 = bessel(self.beta);
        let shift = phase as f64 / self.up as f64;
        (0..2 * self.half)
            .map(|j| {
                let t = j as f64 - (half - 1.) - shift;
                let edge = 1. - (t / half) * (t / half);
                if edge <= 0. {
                    return 0.;
                }
                let x = 2. * PI * self.cutoff * t;
                let sinc = if x == 0. { 1. } else { x.xsin() / x };
                2. * self.cutoff * sinc * bessel(self.beta * edge.sqrt()) / i0
            })
            .collect()
    }
    /// Work out output frames from `at` on by themselves, just as a converter
    /// gives them. `read` fills in input frames from a place on, which may lie
    /// before the first one or behind the last.
    pub fn render(
        &self,
        at: u64,
        out: &mut [f32],
        mut read: impl FnMut(i64, &mut [f32]) -> Result<()>,
    ) -> Result<()> {
        let n = out.len() as u64 / 2;
        if n == 0 {
            return Ok(());
        }
        let (from, len) = self.span(at, n);
        let mut pcm = vec![0f32; len * 2];
        read(from, &mut pcm)?;
        let side = [0, 1].map(|ch| {
            let all = pcm.iter().skip(ch).step_by(2);
            all.map(|x| f64::from(*x)).collect::<Vec<_>>()
        });
        self.shape(at, out, [&side[0], &side[1]]);
        Ok(())
    }
    /// The first input frame that output frame `at` needs.
    fn first(&self, at: u64) -> i64 {
        (at * self.down / self.up) as i64 - (self.half as i64 - 1)
    }
    /// The first input frame for `n` output frames from `at` on, at least one,
    /// and how many it takes.
    pub fn span(&self, at: u64, n: u64) -> (i64, usize) {
        let from = self.first(at);
        let len = (self.first(at + n - 1) - from) as usize + 2 * self.half;
        (from, len)
    }
    /// Those output frames out of both channels of that input.
    pub fn shape(&self, at: u64, out: &mut [f32], side: [&[f64]; 2]) {
        let taps = 2 * self.half;
        let from = self.first(at);
        for (k, frame) in (at..).zip(out.chunks_exact_mut(2)) {
            let start = (self.first(k) - from) as usize;
            let phase = k * self.down % self.up;
            let spare;
            let row = if self.bank.is_empty() {
                spare = self.row(phase);
                &spare[..]
            } else {
                &self.bank[phase as usize * taps..][..taps]
            };
            for (x, side) in frame.iter_mut().zip(side) {
                *x = dot(row, &side[start..start + taps]) as f32;
            }
        }
    }
    /// Input frames that shape the output on either side of a cut. Real audio
    /// there lets part of a song convert exactly like the whole.
    pub fn context(&self) -> usize {
        self.half
    }
    /// Output frames for this many input frames, to the nearest frame.
    pub fn length(&self, frames: u64) -> u64 {
        if frames == 0 {
            return 0;
        }
        ((frames * self.up + self.down / 2) / self.down).max(1)
    }
}

/// One interleaved stereo stream.
pub struct Converter {
    kernel: Arc<Kernel>,
    side: [Vec<f64>; 2],
    /// Input frame held at the start of `side`.
    first: i64,
    made: u64,
    total: u64,
}
impl Converter {
    /// Convert `frames` input frames. The first `lead` frames pushed are the
    /// audio just before them, at most `Kernel::context`. Anything pushed after
    /// them shapes the last frames of the output. Silence is assumed otherwise.
    pub fn new(kernel: Arc<Kernel>, frames: u64, lead: usize) -> Self {
        let lead = lead.min(kernel.half);
        let quiet = vec![0.; kernel.half - lead];
        Self {
            side: [quiet.clone(), quiet],
            first: -(kernel.half as i64),
            made: 0,
            total: kernel.length(frames),
            kernel,
        }
    }
    /// Append every output frame that is now complete.
    pub fn push(&mut self, input: &[f32], out: &mut Vec<f32>) {
        for frame in input.chunks_exact(2) {
            self.side[0].push(f64::from(frame[0]));
            self.side[1].push(f64::from(frame[1]));
        }
        let k = &*self.kernel;
        let taps = 2 * k.half;
        while self.made < self.total {
            let at = self.made * k.down;
            let (frame, phase) = ((at / k.up) as i64, at % k.up);
            let start = (frame - (k.half as i64 - 1) - self.first) as usize;
            if start + taps > self.side[0].len() {
                break;
            }
            let spare;
            let row = if k.bank.is_empty() {
                spare = k.row(phase);
                &spare[..]
            } else {
                &k.bank[phase as usize * taps..][..taps]
            };
            for side in &self.side {
                out.push(dot(row, &side[start..start + taps]) as f32);
            }
            self.made += 1;
        }
        let next = (self.made * k.down / k.up) as i64 - (k.half as i64 - 1);
        let used = (next - self.first).clamp(0, self.side[0].len() as i64) as usize;
        // Moving the tail in large steps keeps the copying negligible.
        if used > 4096 || self.made == self.total {
            for side in &mut self.side {
                side.drain(..used);
            }
            self.first += used as i64;
        }
    }
    /// Complete the exact output length after the last input.
    pub fn finish(&mut self, out: &mut Vec<f32>) {
        while self.made < self.total {
            self.push(&[0.; 512], out);
        }
    }
}
fn dot(a: &[f64], b: &[f64]) -> f64 {
    let mut sums = [0f64; 8];
    for (a, b) in a.chunks_exact(8).zip(b.chunks_exact(8)) {
        for ((sum, a), b) in sums.iter_mut().zip(a).zip(b) {
            *sum += a * b;
        }
    }
    sums.iter().sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    const RATES: [u32; 5] = [44_100, 88_200, 96_000, 176_400, 192_000];

    fn convert(from: u32, to: u32, input: &[f32]) -> Vec<f32> {
        let kernel = Kernel::new(from, to).unwrap();
        let mut c = Converter::new(kernel, input.len() as u64 / 2, 0);
        let mut out = vec![];
        // Uneven blocks must not show in the result.
        for part in input.chunks(2 * 317) {
            c.push(part, &mut out);
        }
        c.finish(&mut out);
        out
    }
    fn sine(rate: u32, freq: f64, level: f64, frames: usize) -> Vec<f32> {
        (0..frames)
            .flat_map(|i| {
                let v = level * (2. * PI * freq * i as f64 / rate as f64).sin();
                [v as f32, -v as f32]
            })
            .collect()
    }
    /// Level at `freq` and the RMS of everything else, from the left channel.
    /// Solving for both phases at once keeps the split exact.
    fn split(pcm: &[f32], rate: u32, freq: f64) -> (f64, f64) {
        let skip = pcm.len() / 2 / 8;
        let x: Vec<f64> = pcm.iter().step_by(2).map(|v| f64::from(*v)).collect();
        let x = &x[skip..x.len() - skip];
        let w = 2. * PI * freq / rate as f64;
        let basis = |i: usize| (w * (i + skip) as f64).sin_cos();
        let (mut ss, mut cc, mut sc, mut xs, mut xc) = (0., 0., 0., 0., 0.);
        for (i, v) in x.iter().enumerate() {
            let (s, c) = basis(i);
            ss += s * s;
            cc += c * c;
            sc += s * c;
            xs += v * s;
            xc += v * c;
        }
        let det = ss * cc - sc * sc;
        let (a, b) = ((xs * cc - xc * sc) / det, (xc * ss - xs * sc) / det);
        let rest = x.iter().enumerate().map(|(i, v)| {
            let (s, c) = basis(i);
            (v - a * s - b * c).powi(2)
        });
        // A phase error would show in b.
        assert!(b.abs() < 1e-6, "{rate} Hz moved the phase by {b}");
        (a.hypot(b), (rest.sum::<f64>() / x.len() as f64).sqrt())
    }
    fn db(x: f64) -> f64 {
        20. * x.max(1e-30).log10()
    }

    #[test]
    fn tones_keep_frequency_level_and_purity_at_every_rate() {
        for to in RATES {
            for freq in [23., 997., 6_000., 12_345., 17_000., 19_000., 20_000.] {
                let out = convert(48_000, to, &sine(48_000, freq, 0.5, 9_600));
                let (level, rest) = split(&out, to, freq);
                assert!(
                    (db(level / 0.5)).abs() < 0.0001,
                    "{to} Hz, {freq} Hz tone: {} dB",
                    db(level / 0.5)
                );
                // Images, aliases, distortion and noise together.
                assert!(db(rest / 0.3536) < -120., "{to} {freq} {}", db(rest));
                assert!(out.chunks_exact(2).all(|f| f[0] == -f[1]));
            }
        }
    }

    #[test]
    fn nothing_folds_back_from_above_the_new_nyquist() {
        for freq in [22_050., 22_300., 23_000., 23_900.] {
            let out = convert(48_000, 44_100, &sine(48_000, freq, 0.9, 9_600));
            let middle = &out[out.len() / 4..out.len() * 3 / 4];
            let peak = middle.iter().fold(0f32, |m, v| m.max(v.abs()));
            assert!(db(f64::from(peak) / 0.9) < -120., "{freq}: {peak}");
        }
        for (from, to) in [(96_000, 48_000), (192_000, 44_100), (48_000, 32_000)] {
            let freq = f64::from(to) * 0.5 + 40.;
            let out = convert(from, to, &sine(from, freq, 0.9, 9_600));
            let middle = &out[out.len() / 4..out.len() * 3 / 4];
            let peak = middle.iter().fold(0f32, |m, v| m.max(v.abs()));
            assert!(db(f64::from(peak) / 0.9) < -120., "{from} {to}: {peak}");
        }
    }

    #[test]
    fn lengths_are_exact_for_any_ratio_and_size() {
        for to in RATES.into_iter().chain([48_000, 32_000, 22_050, 47_999]) {
            for frames in [1usize, 2, 7, 256, 1103, 4_801] {
                let out = convert(48_000, to, &vec![0.25; frames * 2]);
                let want = (frames as f64 * f64::from(to) / 48_000.).round().max(1.);
                assert_eq!(out.len(), want as usize * 2, "{to} {frames}");
            }
        }
        // Three hours at the largest ratio, without rendering them.
        let k = Kernel::new(48_000, 176_400).unwrap();
        assert_eq!(k.length(48_000 * 10_800), 176_400 * 10_800);
        assert_eq!(k.length(0), 0);
        assert!(Kernel::new(0, 48_000).is_err());
    }

    #[test]
    fn impulses_stay_symmetric_and_in_place() {
        for to in RATES {
            // 160 input frames land on a whole output frame at every rate.
            let at = 160 * 5;
            let mut x = vec![0f32; at * 4];
            x[at * 2] = 1.;
            let out = convert(48_000, to, &x);
            let mid = at * to as usize / 48_000;
            let left: Vec<f32> = out.iter().step_by(2).copied().collect();
            let peak = left.iter().fold(0f32, |m, v| m.max(v.abs()));
            assert_eq!(left[mid], peak);
            for n in 1..mid.min(left.len() - mid) {
                assert!((left[mid - n] - left[mid + n]).abs() < 1e-9, "{to} {n}");
            }
            // The energy of the filter, not only its outline, is centred.
            assert!(out.iter().skip(1).step_by(2).all(|v| *v == 0.));
            let gain = f64::from(to) / 48_000.;
            let sum: f64 = left.iter().map(|v| f64::from(*v)).sum();
            assert!((sum / gain - 1.).abs() < 1e-6, "{to} {sum}");
        }
    }

    #[test]
    fn a_cut_with_context_matches_the_whole_without_edge_clicks() {
        let song: Vec<f32> = (0..6_400)
            .flat_map(|i| {
                let t = i as f64 / 48_000.;
                let v = 0.4 * (2. * PI * 220. * t).cos() + 0.2 * (2. * PI * 5_000. * t).sin();
                [v as f32, 0.5]
            })
            .collect();
        for to in RATES {
            let whole = convert(48_000, to, &song);
            let kernel = Kernel::new(48_000, to).unwrap();
            let (from, frames) = (160 * 10, 160 * 20);
            let lead = kernel.context();
            let mut c = Converter::new(kernel.clone(), frames as u64, lead);
            let mut cut = vec![];
            c.push(
                &song[(from - lead) * 2..(from + frames + lead) * 2],
                &mut cut,
            );
            c.finish(&mut cut);
            let start = from * to as usize / 48_000 * 2;
            assert_eq!(cut.len() as u64, kernel.length(frames as u64) * 2);
            assert_eq!(cut, &whole[start..start + cut.len()]);
            // The steady channel is steady up to both cuts.
            assert!(cut.chunks_exact(2).all(|f| (f[1] - 0.5).abs() < 1e-6));
        }
    }

    #[test]
    fn long_streams_hold_only_a_filter_length() {
        let kernel = Kernel::new(48_000, 44_100).unwrap();
        let mut c = Converter::new(kernel, 48_000 * 10, 0);
        let mut out = vec![];
        let mut made = 0;
        for _ in 0..48_000 * 10 / 256 + 1 {
            out.clear();
            c.push(&[0.1; 512], &mut out);
            made += out.len();
            assert!(c.side[0].len() < 8_192);
        }
        c.finish(&mut out);
        assert_eq!(made / 2, 44_100 * 10);
    }
}
