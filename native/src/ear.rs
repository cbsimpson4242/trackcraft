// SPDX-License-Identifier: GPL-3.0-or-later
//! What a tall meter says of a single stereo signal: its loudness over the last
//! three seconds, and its highest true peak. Both are worked out as for a whole
//! mix, see `Meter` in `dsp.rs`, but nothing is ever allocated here, and what
//! cannot raise the true peak is not looked at closely. So it can run beside
//! the engine for many strips.
use crate::dsp::{energy_to_lufs, phases, weighting, Biquad};

/// Tenths of a second that the loudness goes back.
const TENTHS: usize = 30;
/// Samples from before that a place between two samples depends on.
const PAST: usize = 11;
/// Most frames taken in one go.
const PART: usize = 256;
/// Energy of a tenth of a second far below hearing, where the filters rest.
const REST: f64 = 1e-30;

#[derive(Clone)]
pub struct Ear {
    k: [Biquad; 2],
    phases: [[f64; 12]; 4],
    /// The most that a true peak can be above the samples it lies between.
    most: f64,
    tenth: usize,
    state: [[[f64; 2]; 2]; 2],
    sum: f64,
    count: usize,
    energy: [f64; TENTHS],
    /// Tenths that were heard, up to a full round.
    heard: usize,
    at: usize,
    past: [[f64; PAST]; 2],
    highest: f64,
}
impl Ear {
    pub fn new(rate: u32) -> Self {
        let phases = phases();
        let most = phases
            .iter()
            .map(|p| p.iter().map(|x| x.abs()).sum::<f64>());
        Self {
            k: weighting(rate),
            most: most.fold(1., f64::max),
            phases,
            tenth: (rate as usize / 10).max(1),
            state: Default::default(),
            sum: 0.,
            count: 0,
            energy: [0.; TENTHS],
            heard: 0,
            at: 0,
            past: Default::default(),
            highest: 0.,
        }
    }
    /// Begin again, with silence before.
    pub fn clear(&mut self) {
        self.state = Default::default();
        (self.sum, self.count, self.heard, self.at) = (0., 0, 0, 0);
        self.past = Default::default();
        self.highest = 0.;
    }
    /// Begin the true peak again. The loudness goes on.
    pub fn forget(&mut self) {
        self.highest = 0.;
    }
    /// Hear interleaved stereo.
    pub fn push(&mut self, x: &[f32]) {
        for part in x.chunks(2 * PART) {
            let n = part.len() / 2;
            for f in part.chunks_exact(2) {
                for ch in 0..2 {
                    let mut y = f[ch] as f64;
                    for (s, k) in self.state[ch].iter_mut().zip(&self.k) {
                        y = k.step(y, s);
                    }
                    self.sum += y * y;
                }
                self.count += 1;
                if self.count == self.tenth {
                    self.energy[self.at] = self.sum / self.tenth as f64;
                    self.at = (self.at + 1) % TENTHS;
                    self.heard = (self.heard + 1).min(TENTHS);
                    if self.sum < REST {
                        self.state = Default::default();
                    }
                    (self.sum, self.count) = (0., 0);
                }
            }
            for ch in 0..2 {
                let mut line = [0f64; PAST + PART];
                line[..PAST].copy_from_slice(&self.past[ch]);
                for (to, f) in line[PAST..].iter_mut().zip(part.chunks_exact(2)) {
                    *to = f[ch] as f64;
                }
                self.peak(&line[..PAST + n]);
                self.past[ch].copy_from_slice(&line[n..n + PAST]);
            }
        }
    }
    fn peak(&mut self, line: &[f64]) {
        let top = line.iter().fold(0f64, |m, x| m.max(x.abs()));
        self.highest = self
            .highest
            .max(line[PAST..].iter().fold(0f64, |m, x| m.max(x.abs())));
        if top * self.most <= self.highest {
            return;
        }
        for w in line.windows(PAST + 1) {
            for p in &self.phases {
                let x: f64 = p.iter().zip(w.iter().rev()).map(|(a, b)| a * b).sum();
                self.highest = self.highest.max(x.abs());
            }
        }
    }
    /// Loudness of the last three seconds in LUFS. Nothing is said before
    /// there have been that many.
    pub fn short(&self) -> f64 {
        if self.heard < TENTHS {
            return f64::NEG_INFINITY;
        }
        energy_to_lufs(self.energy.iter().sum::<f64>() / TENTHS as f64)
    }
    /// Highest true peak as linear gain.
    pub fn highest(&self) -> f64 {
        self.highest
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{dsp::Meter, exact::Exact};
    use std::f64::consts::{FRAC_1_SQRT_2, TAU};

    const RATE: u32 = 48_000;
    fn wave(hz: f64, turn: f64, gain: f64, frames: usize) -> Vec<f32> {
        let at = |n: usize| ((n as f64 * hz / RATE as f64 + turn) * TAU).xsin() * gain;
        (0..frames)
            .flat_map(|n| [at(n) as f32, at(n) as f32 * 0.5])
            .collect()
    }
    fn db(x: f64) -> f64 {
        20. * x.xlog10()
    }

    #[test]
    fn it_agrees_with_the_meter_of_a_whole_mix() {
        let mut noise = 1u32;
        let mut x: Vec<f32> = wave(997., 0., 0.4, 5 * RATE as usize);
        for v in &mut x {
            noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            *v += (noise as f32 / u32::MAX as f32 - 0.5) * 0.6;
        }
        let mut whole = Meter::new(RATE, 2, true);
        whole.push(&x);
        // However long the blocks are.
        for part in [64, 254, 512, 9_600] {
            let mut ear = Ear::new(RATE);
            x.chunks(part).for_each(|c| ear.push(c));
            let all = whole.energies();
            let short = energy_to_lufs(all[all.len() - 30..].iter().sum::<f64>() / 30.);
            assert!(
                (ear.short() - short).abs() < 1e-9,
                "{} {short}",
                ear.short()
            );
            assert_eq!(ear.highest(), whole.highest());
        }
    }
    /// The worst that samples can hide of a steady tone below half of the band:
    /// a quarter of the rate, met an eighth of a turn beside its tops, is 3 dB
    /// higher than any sample of it.
    #[test]
    fn a_peak_between_two_samples_is_found() {
        let x = wave(12_000., 0.125, 1., RATE as usize);
        let top = x.iter().fold(0f32, |m, x| m.max(x.abs())) as f64;
        assert!((top - FRAC_1_SQRT_2).abs() < 1e-6);
        let mut ear = Ear::new(RATE);
        ear.push(&x);
        assert!(db(ear.highest()).abs() < 0.2, "{}", db(ear.highest()));
        // Up to 20 kHz a steady tone is told within half a decibel, wherever
        // the samples fall.
        for hz in [50., 997., 6_000., 11_025., 15_000., 18_000., 20_000.] {
            for turn in [0., 0.05, 0.125, 0.2] {
                let mut ear = Ear::new(RATE);
                let x = wave(hz, turn, 0.5, RATE as usize / 2);
                // The beginning of a tone is a step, which is higher.
                ear.push(&x[..4_800]);
                ear.forget();
                ear.push(&x[4_800..]);
                let off = db(ear.highest()) - db(0.5);
                assert!((-0.5..0.2).contains(&off), "{hz} Hz, {turn}: {off:.3} dB");
            }
        }
    }
    #[test]
    fn it_begins_again_and_rests_in_silence() {
        let mut ear = Ear::new(RATE);
        ear.push(&wave(997., 0., 1., 4 * RATE as usize));
        let loud = ear.short();
        assert!(loud > -5. && ear.highest() > 0.99);
        ear.forget();
        ear.push(&vec![0.; 8 * RATE as usize]);
        let now = (ear.highest(), ear.short());
        assert!(now.0 < 1.2 && now.1 == f64::NEG_INFINITY, "{now:?}");
        assert!(ear.state.iter().flatten().flatten().all(|x| *x == 0.));
        ear.forget();
        ear.push(&wave(997., 0., 0.1, 4 * RATE as usize));
        assert!((loud - ear.short() - 20.).abs() < 0.05);
        assert!((db(ear.highest()) + 20.).abs() < 0.1);
        ear.clear();
        assert_eq!((ear.highest(), ear.short()), (0., f64::NEG_INFINITY));
    }
}
