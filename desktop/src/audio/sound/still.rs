// SPDX-License-Identifier: GPL-3.0-or-later
//! How loud every key is at one moment of a recording, for pictures of sound
//! behind notes. Low keys are close together and need a long look, high ones
//! change quickly and get a short one. Nothing of this runs with the audio.
use super::fft::{hann, Fft};
use crate::{audio::exact::Exact, session::Rate};

/// It looks at files, not at what the engine plays.
const RATE: f32 = Rate::FILE.f32();

/// Frames that one look takes, half of them ahead of its moment.
pub const REACH: usize = 1 << 14;
/// Decibels between black and the brightest.
pub const RANGE: f32 = 72.;
/// Length of a look, and the first key that a shorter one is for.
const LOOKS: [(usize, u8); 3] = [(REACH, 60), (REACH / 2, 84), (REACH / 8, 128)];

pub struct Keys {
    looks: Vec<(Fft, Vec<f32>)>,
    re: Vec<f32>,
    im: Vec<f32>,
    power: Vec<f32>,
}
impl Default for Keys {
    fn default() -> Self {
        Self {
            looks: LOOKS.map(|(n, _)| (Fft::new(n), hann(n))).into(),
            re: vec![0.; REACH],
            im: vec![0.; REACH],
            power: vec![0.; REACH / 2 + 1],
        }
    }
}
/// Pitch of a key, or of a place between two.
fn hertz(key: f32) -> f32 {
    440. * ((key - 69.) / 12.).xexp2()
}
impl Keys {
    /// `frames` are `REACH` interleaved ones. A sine at full scale gives 255 on
    /// its key, and what is `RANGE` below that or softer gives nothing.
    pub fn read(&mut self, frames: &[f32]) -> [u8; 128] {
        let mut out = [0; 128];
        if frames.iter().all(|x| *x == 0.) {
            return out;
        }
        let mut first = 0;
        for ((fft, window), (n, end)) in self.looks.iter().zip(LOOKS) {
            let (re, im) = (&mut self.re[..n], &mut self.im[..n]);
            let part = &frames[REACH - n..REACH + n];
            for (i, f) in part.chunks_exact(2).enumerate() {
                (re[i], im[i]) = (f[0] * window[i], f[1] * window[i]);
            }
            fft.run(re, im);
            let scale = (4. / n as f32).powi(2);
            for k in 0..=n / 2 {
                // Left and right together: the louder of the two counts.
                let j = (n - k) % n;
                let (a, b) = (re[k] + re[j], im[k] - im[j]);
                let (c, d) = (im[k] + im[j], re[j] - re[k]);
                self.power[k] = (a * a + b * b).max(c * c + d * d) * 0.25 * scale;
            }
            let bin = RATE / n as f32;
            for key in first..end {
                let at = |by: f32| hertz(f32::from(key) + by) / bin;
                let power = between(&self.power[..=n / 2], at(-0.5), at(0.5));
                let level = 10. * power.max(1e-14).xlog10();
                out[usize::from(key)] = ((1. + level / RANGE).clamp(0., 1.) * 255.) as u8;
            }
            first = end;
        }
        out
    }
}
/// The loudest between two places, whether or not a bin lies there.
fn between(power: &[f32], a: f32, b: f32) -> f32 {
    let last = power.len() - 1;
    let at = |x: f32| {
        let k = (x as usize).min(last - 1);
        power[k] + (power[k + 1] - power[k]) * (x - k as f32).clamp(0., 1.)
    };
    if a >= last as f32 {
        return 0.;
    }
    let inner = a.ceil() as usize..=(b as usize).min(last);
    inner.fold(at((a + b) / 2.), |m, k| m.max(power[k]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(all: &[(f32, f32)], right: bool) -> Vec<f32> {
        let wave = |i: usize| {
            let t = i as f32 / RATE;
            let part = |(key, level): &(f32, f32)| (std::f32::consts::TAU * hertz(*key) * t).xsin() * level;
            all.iter().map(part).sum::<f32>()
        };
        (0..REACH)
            .flat_map(|i| [if right { 0. } else { wave(i) }, wave(i)])
            .collect()
    }

    #[test]
    fn a_tone_is_loudest_on_its_own_key() {
        let mut k = Keys::default();
        for key in (33..=120).step_by(3) {
            for right in [false, true] {
                let all = k.read(&sine(&[(key as f32, 1.)], right));
                let top = (0..128).max_by_key(|i| all[*i]).unwrap();
                assert_eq!(top, key, "{all:?}");
                assert!(all[key] > 245, "{key}: {}", all[key]);
                assert!(all[key + 7] < 120 && all[key - 7] < 120, "{key}: {all:?}");
            }
        }
    }
    #[test]
    fn chords_come_apart_and_silence_is_black() {
        let mut k = Keys::default();
        let all = k.read(&sine(&[(48., 0.3), (52., 0.3), (55., 0.1), (79., 0.3)], false));
        let peak = |i: usize| all[i] > all[i - 1] && all[i] > all[i + 1];
        assert!([48, 52, 55, 79].into_iter().all(peak), "{all:?}");
        // Ten decibels are the same step everywhere.
        let step = f32::from(all[52]) - f32::from(all[55]);
        assert!((step / 255. * RANGE - 9.5).abs() < 1.5, "{step}");
        assert_eq!(k.read(&vec![0.; REACH * 2]), [0; 128]);
        assert_eq!(k.read(&sine(&[(60., 1e-5)], false)), [0; 128]);
    }
}
