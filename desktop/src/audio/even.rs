// SPDX-License-Identifier: GPL-3.0-or-later
//! Noise, damping and jumps that are the same at every rate.
//!
//! For damping see `Dull`, for jumps `between`, which whatever moves settings
//! uses between two ticks of the rate of files. As for noise, a number for each
//! frame is white noise up to half the rate. At a higher rate
//! than that of files most of it lies above what can be heard, and there it
//! still takes its part of whatever bends or limits: a drum with a drive is
//! duller and softer, and a detector sees more treble. So above 48 kHz the
//! numbers are drawn as often as at the rate of files and a short filter draws
//! a line through them. In the band that is left it is as loud as a number for
//! each frame would be, so whatever makes up for the rate stays as it is.
use super::{exact::Exact, modular::dsp::{self, flush}};
use crate::session::Rate;

/// The value after `n` of `all` steps from one to another.
#[inline(always)]
pub fn between(a: f32, b: f32, n: usize, all: usize) -> f32 {
    match n {
        0 => a,
        n if n == all => b,
        n => a + (b - a) * (n as f32 / all as f32),
    }
}

const TAPS: usize = 8;
/// Shares of the last numbers, the oldest first, for each frame between two of
/// them: a sine over its angle under half a turn of a cosine, with 1/2 or 1/4 as
/// the sum of the squares.
#[rustfmt::skip]
const TWO: [[f32; TAPS]; 2] = [
    [-0.005233235, 0.039821405, -0.132006619, 0.680906172, 0.131211911, -0.009546380, -0.004482686, 0.000335916],
    [0.000335916, -0.004482686, -0.009546380, 0.131211911, 0.680906172, -0.132006619, 0.039821405, -0.005233235],
];
#[rustfmt::skip]
const FOUR: [[f32; TAPS]; 4] = [
    [-0.005268251, 0.028623883, -0.076811019, 0.492910735, 0.009228008, 0.013125047, -0.005879161, 0.000078980],
    [-0.001945152, 0.022840411, -0.092601113, 0.440869915, 0.212474252, -0.037109392, 0.003291198, 0.000194140],
    [0.000194140, 0.003291198, -0.037109392, 0.212474252, 0.440869915, -0.092601113, 0.022840411, -0.001945152],
    [0.000078980, -0.005879161, 0.013125047, 0.009228008, 0.492910735, -0.076811019, 0.028623883, -0.005268251],
];
fn shares(fold: usize) -> &'static [[f32; TAPS]] {
    match fold {
        2 => &TWO,
        _ => &FOUR,
    }
}

/// One line of such noise.
#[derive(Clone, Copy, Debug)]
pub struct Grain {
    past: [f32; TAPS],
    at: u8,
    begun: bool,
}
impl Grain {
    pub const NEW: Self = Self {
        past: [0.; TAPS],
        at: 0,
        begun: false,
    };
    /// The next frame, where numbers are drawn for every `fold`th of them. With
    /// one for each frame it is the number.
    #[inline(always)]
    pub fn next(&mut self, fold: usize, mut draw: impl FnMut() -> f32) -> f32 {
        self.next_of(fold, |_| draw())
    }
    /// The same for numbers that go by their place, and how many further on that
    /// is.
    #[inline(always)]
    pub fn next_of(&mut self, fold: usize, mut draw: impl FnMut(u64) -> f32) -> f32 {
        if fold == 1 {
            return draw(0);
        }
        if !self.begun {
            // It is there from the first frame on.
            self.begun = true;
            for (k, x) in self.past[1..].iter_mut().enumerate() {
                *x = draw(k as u64);
            }
        }
        if self.at == 0 {
            self.past.copy_within(1.., 0);
            self.past[TAPS - 1] = draw(TAPS as u64 - 1);
        }
        let y = sum(&shares(fold)[self.at as usize], &self.past);
        self.at = (self.at + 1) % fold as u8;
        y
    }
}
#[inline(always)]
fn sum(shares: &[f32; TAPS], past: &[f32]) -> f32 {
    shares.iter().zip(past).map(|(a, b)| a * b).sum()
}
/// The same for noise whose numbers go by their place: a stretch of it from the
/// frame `from` on, no longer than `MOST`.
pub fn stretch(rate: Rate, from: u64, out: &mut [f32], number: impl Fn(u64) -> f32) {
    let fold = rate.fold();
    if fold == 1 {
        let all = out.iter_mut().enumerate();
        return all.for_each(|(i, y)| *y = number(from.wrapping_add(i as u64)));
    }
    let mut drawn = [0f32; MOST / 2 + TAPS + 1];
    let first = from / fold as u64;
    let n = (from % fold as u64) as usize + out.len();
    let drawn = &mut drawn[..n.div_ceil(fold) + TAPS - 1];
    for (k, x) in drawn.iter_mut().enumerate() {
        *x = number(first.wrapping_add(k as u64));
    }
    let shares = shares(fold);
    for (i, y) in out.iter_mut().enumerate() {
        let at = (from % fold as u64) as usize + i;
        *y = sum(&shares[at % fold], &drawn[at / fold..][..TAPS]);
    }
}
pub const MOST: usize = 64;

/// A filter with one pole, such as the damping in a loop, that is chosen by the
/// share of the way that it goes with each frame at the rate of files. At another
/// rate the pole that takes the same time is right in the bass alone. In the
/// treble it lets through more than a decibel less or more, and a loop goes
/// through it some hundred times a second. So there it gets a share of the last
/// frame as well, with which it is as loud as the one at the rate of files at
/// `MEET`. Up to there it is never further from it than 0.06 dB.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dull {
    k: f32,
    /// What it keeps, where that is the number that is known.
    keeps: Option<f32>,
    /// Shares of this frame and the last one, and of what came out.
    all: Option<[f32; 3]>,
}
/// Where both are the same, in hertz.
const MEET: f64 = 14_000.;
/// What such filters need to know of a rate.
#[derive(Clone, Copy, Debug)]
pub struct Damped {
    rate: Rate,
    times: f64,
    /// How far `MEET` is from standing still, in frames at the rate of files and
    /// at this one.
    turns: [f64; 2],
}
impl Damped {
    /// There nothing needs to be known.
    pub const FILE: Self = Self { rate: Rate::FILE, times: 1., turns: [0.; 2] };
    /// For `times` as many frames as the rate has, as a patch may take.
    pub fn new(rate: Rate, times: f64) -> Self {
        let turns = [Rate::FILE, rate].map(|r| {
            let s = (std::f64::consts::PI * MEET / (r.f64() * times)).xsin();
            4. * s * s
        });
        Self { rate, times, turns }
    }
    /// A filter that goes the share `k` of its way with each frame of files.
    pub fn dull(&self, k: f32) -> Dull {
        let k = dsp::dull(k, self.times);
        let keeps = None;
        let left = 1. - f64::from(k);
        if self.rate == Rate::FILE || left < 1e-5 {
            return Dull { k, keeps, all: None };
        }
        let back = left.xpowf(1. / self.rate.times());
        // The power that it lets through at `MEET`, and the product of both
        // shares that gives as much here. Their sum is what the pole leaves.
        let k2 = f64::from(k) * f64::from(k);
        let through = k2 / (k2 + left * self.turns[0]);
        let own = 1. - back;
        let both = (own * own * (1. - through) / self.turns[1]) - through * back;
        let root = (own * own - 4. * both).max(0.).sqrt();
        let all = [(own + root) / 2., (own - root) / 2., back].map(|x| x as f32);
        Dull { k, keeps, all: Some(all) }
    }
}
impl Dull {
    pub fn new(k: f32, rate: Rate) -> Self {
        Damped::new(rate, 1.).dull(k)
    }
    /// One that lets through half of what there is at a frequency, or nearly.
    pub fn below(hz: f32, rate: Rate) -> Self {
        Self::new(1. - (-std::f32::consts::TAU * hz / Rate::FILE.f32()).xexp(), rate)
    }
    /// Whether it is the one of the rate of files.
    pub fn plain(&self) -> bool {
        self.all.is_none()
    }
    /// The same, said by the share that is left after each frame.
    pub fn kept(share: f32, rate: Rate) -> Self {
        Self { keeps: Some(share), ..Self::new(1. - share, rate) }
    }
    /// The next frame. What it remembers belongs to this filter alone.
    #[inline(always)]
    pub fn next(&self, past: &mut f32, x: f32) -> f32 {
        match self.all {
            None => {
                *past = flush(match self.keeps {
                    None => *past + (x - *past) * self.k,
                    Some(share) => x + (*past - x) * share,
                });
                *past
            }
            Some([now, last, back]) => {
                let y = now * x + *past;
                *past = flush(last * x + back * y);
                y
            }
        }
    }
    /// The first frame, as if it had heard the same for ever.
    pub fn begin(&self, past: &mut f32, x: f32) -> f32 {
        *past = match self.all {
            None => x,
            Some([now, ..]) => x - now * x,
        };
        x
    }
    /// What it makes of a wave of `w` radians in a frame.
    pub fn answer(&self, w: f64) -> (f64, f64) {
        let [now, last, back] = self.all.unwrap_or([self.k, 0., 1. - self.k]).map(f64::from);
        let (c, s) = (w.xcos(), -w.xsin());
        let (a, b) = ((now + last * c, last * s), (1. - back * c, -back * s));
        let size = b.0 * b.0 + b.1 * b.1;
        ((a.0 * b.0 + a.1 * b.1) / size, (a.1 * b.0 - a.0 * b.1) / size)
    }
    /// Frames by which it holds up `f` cycles per frame.
    pub fn late(&self, f: f32) -> f32 {
        let w = std::f32::consts::TAU * f;
        let (sin, cos) = (w.xsin(), w.xcos());
        match self.all {
            None => {
                let q = 1. - self.k;
                (q * sin).xatan2(1. - q * cos) / w
            }
            Some([now, last, back]) => {
                ((back * sin).xatan2(1. - back * cos) + (last * sin).xatan2(now + last * cos)) / w
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn power(y: &[f32], hz: f64, rate: Rate) -> f64 {
        let (mut re, mut im) = (0., 0.);
        for (i, y) in y.iter().enumerate() {
            let a = std::f64::consts::TAU * hz * i as f64 / rate.f64();
            re += f64::from(*y) * a.xcos();
            im += f64::from(*y) * a.xsin();
        }
        10. * (re * re + im * im).xlog10()
    }
    #[test]
    fn noise_is_as_loud_as_before_in_what_is_heard_and_gone_above() {
        for rate in [Rate::ALL[2], Rate::ALL[3], Rate::ALL[4], Rate::ALL[5]] {
            // What one number leaves behind is the filter.
            let fold = rate.fold();
            let mut heard = vec![0.; fold * (TAPS + 2)];
            let mut n = 0;
            let mut g = Grain { begun: true, ..Grain::NEW };
            heard.iter_mut().for_each(|y| {
                *y = g.next(fold, || {
                    n += 1;
                    f32::from(u8::from(n == 1))
                })
            });
            let base = rate.base().f64() / Rate::FILE.f64();
            // One number stands for so many frames.
            let all = 10. * (fold as f64).xlog10();
            for hz in [50., 1_000., 5_000., 10_000., 14_000., 17_000.] {
                let far = power(&heard, hz * base, rate) - all;
                assert!(far.abs() < 0.6, "{far:.2} dB at {hz} Hz, {}", rate.name());
            }
            for hz in [36_000., 41_000.] {
                assert!(power(&heard, hz * base, rate) - all < -12., "{hz}");
            }
        }
    }
    #[test]
    fn a_stretch_of_noise_is_the_same_however_it_is_cut() {
        let number = |k: u64| ((k * 7_919) % 1_000) as f32 / 500. - 1.;
        for rate in Rate::ALL {
            let mut whole = [0.; MOST];
            stretch(rate, 1_003, &mut whole, number);
            let mut cut = [0.; MOST];
            let (a, b) = cut.split_at_mut(13);
            stretch(rate, 1_003, a, number);
            stretch(rate, 1_016, b, number);
            assert_eq!(whole, cut, "{}", rate.name());
        }
    }
    #[test]
    fn damping_lets_as_much_through_at_every_rate() {
        for rate in Rate::ALL {
            for k in [0.05, 0.3, 0.55, 0.8, 0.97, 1.] {
                let heard = |d: Dull, rate: Rate| {
                    let mut past = 0.;
                    let step = |i| d.next(&mut past, f32::from(u8::from(i == 0)));
                    let y: Vec<f32> = (0..rate.usize() / 20).map(step).collect();
                    [60., 500., 3_000., 8_000., 11_000., 14_000.].map(|hz| power(&y, hz, rate))
                };
                let want = heard(Dull::new(k, Rate::FILE), Rate::FILE);
                let got = heard(Dull::new(k, rate), rate);
                for (a, b) in want.iter().zip(got) {
                    assert!((a - b).abs() < 0.06, "{k} at {}: {want:.2?} {got:.2?}", rate.name());
                }
            }
        }
    }
}
