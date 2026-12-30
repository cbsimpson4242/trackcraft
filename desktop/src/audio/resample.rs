// SPDX-License-Identifier: GPL-3.0-or-later
//! Streaming conversion between the device clock and the 48 kHz timeline.
//!
//! Every supported pair of rates is an exact ratio of small integers, so a
//! Kaiser-windowed sinc is tabulated once per output phase and never
//! interpolated. Position is counted in whole frames, which leaves nothing to
//! drift however long a stream runs.
//!
//! The filter is symmetric and centred on the output instant. Output `k`
//! stands for input time `k * from / to` with no offset, so a converted file
//! or a queue filled ahead of the speakers needs no compensation. A live
//! signal waits for the later half of the filter: see [`Resampler::delay`].
//!
//! Tables are built by `new`. Nothing after that allocates, locks or fails.
use super::Frame;
use crate::audio::exact::Exact;

/// Device rates that can be opened, lowest first.
pub const RATES: [u32; 6] = [44_100, 48_000, 88_200, 96_000, 176_400, 192_000];

/// The band up to 20 kHz at 44.1 kHz, and the same share of faster rates.
const PASSBAND: f64 = 20_000. / 22_050.;
/// Design attenuation in dB from the lower of the two Nyquist limits upward.
const REJECTION: f64 = 120.;
/// Filter lengths are whole multiples of this, for the vector units.
const LANES: usize = 8;

/// Whole frames at rate `to` that have passed after `frames` at rate `from`.
pub fn elapsed(frames: u64, from: u32, to: u32) -> u64 {
    if from == to {
        return frames;
    }
    (u128::from(frames) * u128::from(to) / u128::from(from)) as u64
}

pub struct Resampler {
    /// Output over input rate, in lowest terms.
    up: usize,
    down: usize,
    taps: usize,
    /// One filter of `taps` coefficients for each of `up` output phases.
    bank: Vec<f32>,
    /// The last `taps` frames per channel, stored twice so that they can be
    /// read in one piece from any starting point.
    past: [Vec<f32>; 2],
    head: usize,
    phase: usize,
    /// Input frames wanted before the next output.
    need: usize,
    fed: u64,
    made: u64,
}

/// Zeroth order modified Bessel function, for the Kaiser window.
fn bessel(x: f64) -> f64 {
    let (mut sum, mut term, mut n) = (1., 1., 1.);
    while term > sum * 1e-18 {
        term *= (x / (2. * n)) * (x / (2. * n));
        sum += term;
        n += 1.;
    }
    sum
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut sum = [0f32; LANES];
    for (x, y) in a.chunks_exact(LANES).zip(b.chunks_exact(LANES)) {
        for ((s, x), y) in sum.iter_mut().zip(x).zip(y) {
            *s += x * y;
        }
    }
    sum.iter().sum()
}

impl Resampler {
    /// None when the rates already agree and samples can pass untouched.
    pub fn new(from: u32, to: u32) -> Option<Self> {
        if from == to {
            return None;
        }
        let (mut a, mut b) = (from, to);
        while b != 0 {
            (a, b) = (b, a % b);
        }
        let (up, down) = ((to / a) as usize, (from / a) as usize);
        // Frequencies relative to the input rate.
        let stop = from.min(to) as f64 / 2. / from as f64;
        let pass = stop * PASSBAND;
        let taps = (REJECTION - 7.95) / (14.36 * (stop - pass)) + 1.;
        let taps = (taps.ceil() as usize).next_multiple_of(LANES);
        let half = (taps / 2) as f64;
        let beta = 0.1102 * (REJECTION - 8.7);
        let peak = bessel(beta);
        let cutoff = stop + pass;
        let mut bank = Vec::with_capacity(up * taps);
        let mut row = vec![0f64; taps];
        for phase in 0..up {
            for (j, h) in row.iter_mut().enumerate() {
                let t = j as f64 + 1. - half - phase as f64 / up as f64;
                let window = bessel(beta * (1. - (t / half).powi(2)).max(0.).sqrt()) / peak;
                let x = std::f64::consts::PI * cutoff * t;
                *h = window * if x == 0. { 1. } else { x.xsin() / x };
            }
            // Every phase passes a constant level exactly.
            let sum: f64 = row.iter().sum();
            bank.extend(row.iter().map(|h| (h / sum) as f32));
        }
        Some(Self {
            up,
            down,
            taps,
            bank,
            past: [vec![0.; taps * 2], vec![0.; taps * 2]],
            head: 0,
            phase: 0,
            need: taps / 2 + 1,
            fed: 0,
            made: 0,
        })
    }

    /// Input frames between a live input and the output that stands for it.
    pub fn delay(&self) -> usize {
        self.taps / 2
    }

    /// Most output frames that `frames` of input can release at once.
    pub fn most(&self, frames: usize) -> usize {
        (frames * self.up).div_ceil(self.down) + 1
    }

    fn store(&mut self, frame: Frame) {
        debug_assert!(self.need > 0, "take the waiting output first");
        for (past, x) in self.past.iter_mut().zip(frame) {
            past[self.head] = x;
            past[self.head + self.taps] = x;
        }
        self.head = (self.head + 1) % self.taps;
        self.need -= 1;
    }

    /// Add one input frame. Call only after `pull` has returned None.
    pub fn push(&mut self, frame: Frame) {
        self.store(frame);
        self.fed += 1;
    }

    /// The next output frame, or None until more input arrives.
    pub fn pull(&mut self) -> Option<Frame> {
        if self.need > 0 {
            return None;
        }
        let filter = &self.bank[self.phase * self.taps..][..self.taps];
        let out = [0, 1].map(|ch| dot(filter, &self.past[ch][self.head..][..self.taps]));
        self.step();
        Some(out)
    }
    /// Move on by one output frame.
    fn step(&mut self) {
        self.phase += self.down;
        self.need = self.phase / self.up;
        self.phase %= self.up;
        self.made += 1;
    }

    /// After the last input, the outputs still owed for it. Yields one for
    /// every output instant before the end of the input, then None.
    pub fn flush(&mut self) -> Option<Frame> {
        let owed = (u128::from(self.fed) * self.up as u128).div_ceil(self.down as u128);
        if u128::from(self.made) >= owed {
            return None;
        }
        loop {
            if let Some(out) = self.pull() {
                return Some(out);
            }
            self.store([0.; 2]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::RATE;
    use std::f64::consts::TAU;

    fn pairs() -> impl Iterator<Item = (u32, u32)> {
        RATES
            .into_iter()
            .flat_map(|a| RATES.map(|b| (a, b)))
            .filter(|(a, b)| a != b)
    }
    fn tone(hz: f64, rate: u32, n: u64) -> f64 {
        (TAU * (hz / rate as f64 * n as f64).fract()).sin()
    }
    /// A left tone at half scale through the whole stream, with a different
    /// one on the right to catch crossed channels.
    fn convert(from: u32, to: u32, hz: f64, frames: u64) -> Vec<Frame> {
        let mut r = Resampler::new(from, to).unwrap();
        let mut out = vec![];
        for n in 0..frames {
            r.push([
                (tone(hz, from, n) * 0.5) as f32,
                (tone(1234.5, from, n) * 0.25) as f32,
            ]);
            while let Some(f) = r.pull() {
                out.push(f);
            }
        }
        while let Some(f) = r.flush() {
            out.push(f);
        }
        out
    }
    /// Fit one frequency. Returns its level, its phase against the original
    /// tone in turns, and the RMS of everything else, all relative to `full`.
    fn fit(x: impl Iterator<Item = (u64, f64)>, hz: f64, rate: u32, full: f64) -> [f64; 3] {
        let x: Vec<_> = x.collect();
        let angle = |n: u64| TAU * (hz / rate as f64 * n as f64).fract();
        let (mut ss, mut sc, mut cc, mut xs, mut xc) = (0., 0., 0., 0., 0.);
        for &(n, x) in &x {
            let (s, c) = angle(n).sin_cos();
            (ss, sc, cc) = (ss + s * s, sc + s * c, cc + c * c);
            (xs, xc) = (xs + x * s, xc + x * c);
        }
        let det = ss * cc - sc * sc;
        let (a, b) = ((xs * cc - xc * sc) / det, (xc * ss - xs * sc) / det);
        let rest: f64 = x
            .iter()
            .map(|&(n, x)| {
                let (s, c) = angle(n).sin_cos();
                (x - a * s - b * c).powi(2)
            })
            .sum();
        [
            a.hypot(b) / full,
            b.atan2(a) / TAU,
            (rest / x.len() as f64).sqrt() / full,
        ]
    }
    fn db(x: f64) -> f64 {
        20. * x.max(1e-20).log10()
    }
    /// Ends of the stream hold the filter's response to a sudden start.
    fn middle(out: &[Frame], ch: usize) -> impl Iterator<Item = (u64, f64)> + '_ {
        let edge = out.len() / 4;
        let x = out.iter().enumerate().take(out.len() - edge).skip(edge);
        x.map(move |(n, f)| (n as u64, f[ch] as f64))
    }

    #[test]
    fn every_pair_keeps_frequency_level_and_time_and_adds_nothing() {
        let (mut ripple, mut worst) = (0f64, -400f64);
        for (from, to) in pairs() {
            for hz in [20., 997., 9_999., 15_000., 18_500., 20_000.] {
                let out = convert(from, to, hz, from as u64 / 12);
                assert_eq!(out.len() as u64, to as u64 / 12, "{from} to {to}");
                let [level, phase, rest] = fit(middle(&out, 0), hz, to, 0.5);
                let case = format!("{from} to {to}, {hz} Hz: {level} {phase} {}", db(rest));
                ripple = ripple.max(db(level).abs());
                worst = worst.max(db(rest));
                assert!(db(level).abs() < 0.001, "{case}");
                // The tone is where it was, to a thousandth of a sample.
                assert!(phase.abs() < 0.001 * hz / to as f64 + 1e-6, "{case}");
                // Images, aliases, noise and any other frequency.
                assert!(db(rest) < -115., "{case}");
                let [level, _, rest] = fit(middle(&out, 1), 1234.5, to, 0.25);
                assert!(db(level).abs() < 0.001 && db(rest) < -115., "{case}, right");
            }
        }
        println!("ripple to 20 kHz {ripple:.6} dB, residue {worst:.1} dB");
    }

    #[test]
    fn nothing_above_the_output_band_folds_back() {
        let mut worst = -400f64;
        for (from, to) in pairs().filter(|(a, b)| a > b) {
            let (low, high) = (to as f64 / 2., from as f64 / 2.);
            for i in 0..24 {
                let hz = low + (high - low) * i as f64 / 24.;
                let out = convert(from, to, hz, from as u64 / 24);
                let x: Vec<_> = middle(&out, 0).map(|x| x.1).collect();
                let rms = (x.iter().map(|x| x * x).sum::<f64>() / x.len() as f64).sqrt();
                let left = db(rms / (0.5 / 2f64.sqrt()));
                worst = worst.max(left);
                assert!(left < -110., "{from} to {to}, {hz} Hz: {left} dB");
            }
        }
        println!("strongest alias {worst:.1} dB");
    }

    #[test]
    fn images_above_the_input_band_are_absent() {
        // Read the filter itself across the band that images would occupy.
        let mut worst = -400f64;
        for (from, to) in pairs().filter(|(a, b)| a < b) {
            let r = Resampler::new(from, to).unwrap();
            // Beyond half of the common rate the response only repeats.
            let (low, high) = (from as f64 / 2., from as f64 * r.up as f64 / 2.);
            for i in 0..200 {
                let hz = low + (high - low) * i as f64 / 200.;
                let (mut re, mut im) = (0., 0.);
                for phase in 0..r.up {
                    for j in 0..r.taps {
                        let t = j as f64 - phase as f64 / r.up as f64;
                        let (s, c) = (TAU * hz / from as f64 * t).sin_cos();
                        let h = r.bank[phase * r.taps + j] as f64 / r.up as f64;
                        (re, im) = (re + h * c, im + h * s);
                    }
                }
                worst = worst.max(db(re.hypot(im)));
                assert!(db(re.hypot(im)) < -110., "{from} to {to}, {hz} Hz");
            }
        }
        println!("strongest image {worst:.1} dB");
    }

    #[test]
    fn live_delay_is_constant_and_reported() {
        for (from, to) in pairs() {
            let mut r = Resampler::new(from, to).unwrap();
            // Half a second of input never waits longer than its first frame.
            for n in 0..from as u64 / 2 {
                r.push([0.; 2]);
                while r.need == 0 {
                    r.step();
                }
                // Outputs up to this input instant, less the reported delay.
                let ready = (n + 1).saturating_sub(r.delay() as u64);
                let owed = (ready * r.up as u64).div_ceil(r.down as u64);
                assert_eq!(r.made, owed, "{from} to {to} after {n}");
            }
            let ms = r.delay() as f64 * 1000. / from as f64;
            assert!((0.4..2.5).contains(&ms), "{from} to {to}: {ms} ms");
        }
    }

    #[test]
    fn hours_of_audio_keep_exact_time() {
        let run = |from: u32, to: u32, seconds: u64, extra: u64| {
            let mut r = Resampler::new(from, to).unwrap();
            for _ in 0..from as u64 * seconds + extra {
                r.push([0.; 2]);
                while r.need == 0 {
                    r.step();
                }
            }
            while r.flush().is_some() {}
            r.made
        };
        // An hour through each direction of the least convenient ratio, or as
        // much as an unoptimized build gets through in a few seconds.
        let long = if cfg!(debug_assertions) { 300 } else { 3600 };
        assert_eq!(run(44_100, RATE, long, 0), 48_000 * long);
        assert_eq!(run(RATE, 44_100, long, 0), 44_100 * long);
        for rate in RATES.into_iter().filter(|&r| r != RATE) {
            let seconds = 11;
            assert_eq!(run(rate, RATE, seconds, 0), RATE as u64 * seconds);
            assert_eq!(run(RATE, rate, seconds, 0), rate as u64 * seconds);
            // One more frame owes every output that begins inside it.
            let more = |from: u32, to: u32| to as u64 + (to as u64).div_ceil(from as u64);
            assert_eq!(run(RATE, rate, 1, 1), more(RATE, rate));
            assert_eq!(run(rate, RATE, 1, 1), more(rate, RATE));
        }
        // The clock that reads device frames as timeline frames.
        for rate in RATES {
            for hours in [1, 12, 24 * 365] {
                let device = rate as u64 * 3600 * hours;
                let whole = RATE as u64 * 3600 * hours;
                assert_eq!(elapsed(device, rate, RATE), whole);
                // The last device frame has not played yet.
                let step = (RATE as u64).div_ceil(rate as u64);
                assert_eq!(elapsed(device - 1, rate, RATE), whole - step);
            }
        }
    }

    #[test]
    fn a_long_tone_ends_on_its_original_phase() {
        for (from, to) in [(44_100, RATE), (RATE, 44_100), (176_400, RATE)] {
            let seconds = if cfg!(debug_assertions) { 5 } else { 30 };
            let hz = 4_321.;
            let mut r = Resampler::new(from, to).unwrap();
            let mut end = vec![];
            for n in 0..from as u64 * seconds {
                r.push([(tone(hz, from, n) * 0.5) as f32; 2]);
                while let Some(f) = r.pull() {
                    if r.made > to as u64 * seconds - 4000 {
                        end.push((r.made - 1, f[0] as f64));
                    }
                }
            }
            assert!(end.len() > 3000);
            let [level, phase, rest] = fit(end.into_iter(), hz, to, 0.5);
            assert!(db(level).abs() < 0.001 && phase.abs() < 1e-5 && db(rest) < -110.);
        }
    }
}
