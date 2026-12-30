// SPDX-License-Identifier: GPL-3.0-or-later
//! Spectra of a stretch of stereo sound, and what is measured in them.
//!
//! Every size and every limit in here and in the files beside it comes from
//! `Sizes::of`, which takes the rate. Nothing else knows one.
use super::super::stretch::Fft;
use super::Quality;
use crate::audio::exact::Exact;

/// Left and right, one after another.
pub type Sound = Vec<[f32; 2]>;

/// Windows, medians and bands for one rate and quality.
#[derive(Clone, Copy, Debug)]
pub struct Sizes {
    /// Frames in a second.
    pub rate: f64,
    /// Window and step that hold tones, that hold hits, and that a voice is
    /// followed with.
    pub long: (usize, usize),
    pub short: (usize, usize),
    pub sung: (usize, usize),
    /// Halves of the medians along time, in steps, and along frequency, in
    /// bins, for the long window and for the short one.
    pub hold: (usize, usize),
    pub strike: (usize, usize),
    /// Rounds in which every part is looked for again without the others.
    pub rounds: usize,
    /// Frames that are worked out at a time, those around them that they need,
    /// and over how many one such stretch goes over into the next.
    pub core: usize,
    pub margin: usize,
    pub seam: usize,
}
impl Sizes {
    pub fn of(rate: u32, quality: Quality) -> Self {
        let rate = rate as f64;
        let window = |ms: f64| {
            let n = (rate * ms / 1000.).xlog2().round() as u32;
            1usize << n.clamp(5, 16)
        };
        let (long, short, sung, over, rounds) = match quality {
            Quality::Fast => (85., 21., 85., 4, 1),
            Quality::Normal => (170., 21., 85., 4, 2),
            Quality::Careful => (170., 21., 85., 8, 3),
        };
        let pair = |ms: f64| (window(ms), window(ms) / over);
        let (long, short, sung) = (pair(long), pair(short), pair(sung));
        let steps = |s: f64, (_, hop): (usize, usize)| (s * rate / hop as f64).round() as usize;
        let bins = |hz: f64, (n, _): (usize, usize)| (hz * n as f64 / rate).round() as usize;
        Self {
            rate,
            long,
            short,
            sung,
            hold: (steps(0.17, long).max(1), bins(170., long).max(3)),
            strike: (steps(0.037, short).max(1), bins(1000., short).max(3)),
            rounds,
            core: (12. * rate) as usize,
            margin: (1.6 * rate) as usize,
            seam: (0.05 * rate) as usize,
        }
    }
    /// The bin of a frequency for a window, with its fraction.
    pub fn bin(&self, hz: f64, n: usize) -> f64 {
        hz * n as f64 / self.rate
    }
}

/// One value for every bin of every step.
#[derive(Clone, Default)]
pub struct Grid {
    pub bins: usize,
    pub data: Vec<f32>,
}
impl Grid {
    pub fn new(steps: usize, bins: usize) -> Self {
        Self {
            bins,
            data: vec![0.; steps * bins],
        }
    }
    pub fn steps(&self) -> usize {
        self.data.len() / self.bins.max(1)
    }
    pub fn row(&self, t: usize) -> &[f32] {
        &self.data[t * self.bins..(t + 1) * self.bins]
    }
    pub fn row_mut(&mut self, t: usize) -> &mut [f32] {
        &mut self.data[t * self.bins..(t + 1) * self.bins]
    }
}

/// What both channels hold together, and what they hold against each other.
pub struct Power {
    pub mid: Grid,
    pub side: Grid,
}

/// One window size with its transform.
pub struct Look {
    pub n: usize,
    pub hop: usize,
    fft: Fft,
    window: Vec<f32>,
    /// What overlapping windows multiply a sound by.
    gain: f32,
}
impl Look {
    pub fn new((n, hop): (usize, usize)) -> Self {
        let turn = std::f64::consts::TAU / n as f64;
        let window = (0..n).map(|i| (0.5 - 0.5 * (turn * i as f64).xcos()) as f32);
        Self {
            n,
            hop,
            fft: Fft::new(n),
            window: window.collect(),
            gain: (0.375 * n as f64 / hop as f64) as f32,
        }
    }
    pub fn bins(&self) -> usize {
        self.n / 2 + 1
    }
    /// Steps that touch so many frames. Step `t` has its middle at `t * hop`.
    pub fn steps(&self, frames: usize) -> usize {
        frames.div_ceil(self.hop) + 1
    }
    /// The spectrum of the left channel in the real part and of the right one in
    /// the imaginary part.
    fn load(&self, x: &[[f32; 2]], t: usize, re: &mut [f32], im: &mut [f32]) {
        let from = (t * self.hop) as i64 - self.n as i64 / 2;
        for (i, w) in self.window.iter().enumerate() {
            let at = from + i as i64;
            let [l, r] = match at >= 0 && at < x.len() as i64 {
                true => x[at as usize],
                false => [0.; 2],
            };
            (re[i], im[i]) = (l * w, r * w);
        }
        self.fft.run(re, im);
    }
    pub fn power(&self, x: &[[f32; 2]]) -> Power {
        let (steps, bins) = (self.steps(x.len()), self.bins());
        let (mut mid, mut side) = (Grid::new(steps, bins), Grid::new(steps, bins));
        let (mut re, mut im) = (vec![0.; self.n], vec![0.; self.n]);
        for t in 0..steps {
            self.load(x, t, &mut re, &mut im);
            let (m, s) = (mid.row_mut(t), side.row_mut(t));
            for k in 0..bins {
                let j = (self.n - k) & (self.n - 1);
                let (a, b, c, d) = (re[k], im[k], re[j], im[j]);
                let (l, r) = ([a + c, b - d], [b + d, c - a]);
                let half = |x: f32, y: f32| x * x + y * y;
                m[k] = half(l[0] + r[0], l[1] + r[1]) / 8.;
                s[k] = half(l[0] - r[0], l[1] - r[1]) / 8.;
            }
        }
        Power { mid, side }
    }
    /// The sound behind each of some masks. All of them act on both channels
    /// alike, so what is left keeps its place between them.
    pub fn through(&self, x: &[[f32; 2]], masks: &[&Grid]) -> Vec<Sound> {
        let mut out = vec![vec![[0f32; 2]; x.len()]; masks.len()];
        let n = self.n;
        let (mut re, mut im) = (vec![0.; n], vec![0.; n]);
        let (mut a, mut b) = (vec![0.; n], vec![0.; n]);
        let scale = 1. / (n as f32 * self.gain);
        for t in 0..self.steps(x.len()) {
            self.load(x, t, &mut re, &mut im);
            for (mask, out) in masks.iter().zip(&mut out) {
                let m = mask.row(t);
                if m.iter().all(|m| *m == 0.) {
                    continue;
                }
                for k in 0..n {
                    let gain = m[k.min(n - k)];
                    (a[k], b[k]) = (re[k] * gain, im[k] * gain);
                }
                // The inverse is the transform of the swapped parts.
                self.fft.run(&mut b, &mut a);
                let from = (t * self.hop) as i64 - n as i64 / 2;
                let first = (-from).max(0) as usize;
                let last = (x.len() as i64 - from).clamp(0, n as i64) as usize;
                for i in first..last.max(first) {
                    let w = self.window[i] * scale;
                    let y = &mut out[(from + i as i64) as usize];
                    *y = [y[0] + a[i] * w, y[1] + b[i] * w];
                }
            }
        }
        out
    }
}

/// `x` without `y`.
pub fn without(x: &[[f32; 2]], y: &[[f32; 2]]) -> Sound {
    let pairs = x.iter().zip(y);
    pairs.map(|(a, b)| [a[0] - b[0], a[1] - b[1]]).collect()
}
pub fn add(x: &mut [[f32; 2]], y: &[[f32; 2]]) {
    for (a, b) in x.iter_mut().zip(y) {
        *a = [a[0] + b[0], a[1] + b[1]];
    }
}
/// From 0 at `a` to 1 at `b`, without a corner at either end.
pub fn rise(x: f32, a: f32, b: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}
