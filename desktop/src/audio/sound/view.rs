// SPDX-License-Identifier: GPL-3.0-or-later
//! Measurements for the screen from what a tap has seen. All of this runs
//! where the screen is drawn.
use super::{
    fft::{hann, Fft},
    tap::Tap,
};
use crate::session::Rate;

/// Two spectra at once, such as before and after a device or left and right.
pub struct Spectrum {
    rate: Rate,
    fft: Fft,
    window: Vec<f32>,
    frames: Vec<[f32; 4]>,
    re: Vec<f32>,
    im: Vec<f32>,
    /// Averaged power by bin, and the highest level seen lately.
    power: [Vec<f32>; 2],
    peaks: [Vec<f32>; 2],
    seen: u64,
}
impl Spectrum {
    /// `size` is the number of frames at the rate of files. At a higher one it
    /// looks at as much sound with more of them.
    pub fn new(size: usize, rate: Rate) -> Self {
        let size = size * rate.fold();
        let bins = || vec![0.; size / 2 + 1];
        Self {
            rate,
            fft: Fft::new(size),
            window: hann(size),
            frames: vec![[0.; 4]; size],
            re: vec![0.; size],
            im: vec![0.; size],
            power: [bins(), bins()],
            peaks: [bins(), bins()],
            seen: 0,
        }
    }
    /// In frames at the rate of files, as it was made.
    pub fn size(&self) -> usize {
        self.fft.len() / self.rate.fold()
    }
    /// Take what is new. `pick` chooses the two signals from the frames
    /// before and after the device. False when nothing has come.
    pub fn update(
        &mut self,
        tap: &Tap,
        pick: impl Fn(&[f32; 4]) -> [f32; 2],
        average_ms: f32,
        seconds: f32,
    ) -> bool {
        let count = tap.count();
        if count == self.seen || !tap.read(&mut self.frames) {
            return false;
        }
        self.seen = count;
        for (i, f) in self.frames.iter().enumerate() {
            let [a, b] = pick(f);
            self.re[i] = a * self.window[i];
            self.im[i] = b * self.window[i];
        }
        self.fft.run(&mut self.re, &mut self.im);
        let n = self.fft.len();
        // A sine at full scale reads zero decibels.
        let scale = (4. / n as f32).powi(2);
        let rate = 1. - (-seconds * 1000. / average_ms.max(1.)).exp();
        let fall = 10f32.powf(-1.2 * seconds);
        for k in 0..=n / 2 {
            let j = (n - k) % n;
            let (a, b) = (self.re[k] + self.re[j], self.im[k] - self.im[j]);
            let (c, d) = (self.im[k] + self.im[j], self.re[j] - self.re[k]);
            for (side, power) in [(a * a + b * b) * 0.25, (c * c + d * d) * 0.25]
                .into_iter()
                .enumerate()
            {
                let power = power * scale;
                let now = &mut self.power[side][k];
                *now += (power - *now) * rate;
                let peak = &mut self.peaks[side][k];
                *peak = (*peak * fall).max(*now);
            }
        }
        true
    }
    pub fn clear(&mut self) {
        for v in self.power.iter_mut().chain(&mut self.peaks) {
            v.fill(0.);
        }
    }
    /// Level in decibels between two frequencies: the loudest bin there, or
    /// what lies between two bins.
    pub fn level(&self, side: usize, from: f32, to: f32, peak: bool) -> f32 {
        let data = if peak { &self.peaks } else { &self.power };
        let data = &data[side];
        let bin = self.rate.f32() / self.fft.len() as f32;
        let (a, b) = (from / bin, to / bin);
        let last = data.len() - 1;
        let power = if b - a < 1. {
            let at = (a + b) * 0.5;
            let k = (at as usize).min(last - 1);
            let t = at - k as f32;
            data[k] + (data[k + 1] - data[k]) * t.clamp(0., 1.)
        } else {
            let range = (a as usize).min(last)..=(b as usize).min(last);
            data[range].iter().fold(0f32, |m, v| m.max(*v))
        };
        10. * power.max(1e-14).log10()
    }
}

/// How alike left and right are: one for mono, minus one for opposite sides,
/// near zero for unrelated ones. None in silence.
pub fn correlation(frames: &[[f32; 4]]) -> Option<f32> {
    let (mut same, mut left, mut right) = (0f64, 0f64, 0f64);
    for f in frames {
        same += (f[2] * f[3]) as f64;
        left += (f[2] * f[2]) as f64;
        right += (f[3] * f[3]) as f64;
    }
    let size = (left * right).sqrt();
    (size > 1e-9).then(|| (same / size) as f32)
}
/// Where a scope begins to draw: the last place that crosses `level` in the
/// wanted direction and still leaves `span` frames after it.
pub fn trigger(
    signal: impl Fn(usize) -> f32,
    count: usize,
    span: usize,
    level: f32,
    up: bool,
) -> Option<usize> {
    let last = count.checked_sub(span + 1)?;
    (1..=last).rev().find(|&i| {
        let (a, b) = (signal(i - 1), signal(i));
        if up {
            a < level && b >= level
        } else {
            a > level && b <= level
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spectra_read_levels_and_keep_the_pair_apart() {
        let tap = Tap::default();
        let mut s = Spectrum::new(4096, Rate::FILE);
        const RATE: f32 = Rate::FILE.f32();
        assert!(!s.update(&tap, |f| [f[0], f[2]], 1., 0.02));
        let wave = |hz: f32, i: usize| (std::f32::consts::TAU * hz * i as f32 / RATE).sin();
        let before: Vec<f32> = (0..8192).flat_map(|i| [wave(1000., i); 2]).collect();
        let after: Vec<f32> = (0..8192).flat_map(|i| [wave(5000., i) * 0.1; 2]).collect();
        tap.write(&before, &after);
        assert!(s.update(&tap, |f| [f[0], f[2]], 1., 0.02));
        assert!(!s.update(&tap, |f| [f[0], f[2]], 1., 0.02));
        let at = |side, hz: f32| s.level(side, hz * 0.98, hz * 1.02, false);
        assert!(at(0, 1000.).abs() < 1.5 && (at(1, 5000.) + 20.).abs() < 1.5);
        assert!(at(0, 5000.) < -90. && at(1, 1000.) < -90.);
        assert!(s.level(0, 60., 61., false) < -80.);
        // The peak stays a while after the level has gone.
        tap.write(&[0.; 16384], &[0.; 16384]);
        s.update(&tap, |f| [f[0], f[2]], 1., 0.1);
        assert!(s.level(0, 980., 1020., false) < -100.);
        assert!((s.level(0, 980., 1020., true) + 1.2).abs() < 1.5);
        s.clear();
        assert!(s.level(0, 980., 1020., true) < -130.);
    }

    #[test]
    fn stereo_and_trigger_measures() {
        let of = |f: fn(f32) -> [f32; 2]| -> Vec<[f32; 4]> {
            (0..480)
                .map(|i| {
                    let [l, r] = f(i as f32 * 0.0654498);
                    [0., 0., l, r]
                })
                .collect()
        };
        let near = |v: Option<f32>, want: f32| assert!((v.unwrap() - want).abs() < 0.01);
        near(correlation(&of(|a| [a.sin(), a.sin()])), 1.);
        near(correlation(&of(|a| [a.sin(), -a.sin()])), -1.);
        near(correlation(&of(|a| [a.sin(), a.cos()])), 0.);
        assert_eq!(correlation(&[[0.; 4]; 10]), None);
        let wave = |i: usize| (i as f32 * 0.1).sin();
        let up = trigger(wave, 1000, 200, 0., true).unwrap();
        assert!(wave(up) >= 0. && wave(up - 1) < 0. && up <= 799 && up > 700);
        let down = trigger(wave, 1000, 200, 0.5, false).unwrap();
        assert!(wave(down) <= 0.5 && wave(down - 1) > 0.5);
        assert_eq!(trigger(|_| 0., 1000, 200, 0.5, true), None);
        assert_eq!(trigger(wave, 100, 200, 0., true), None);
    }
}
