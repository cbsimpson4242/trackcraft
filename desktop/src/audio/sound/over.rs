// SPDX-License-Identifier: GPL-3.0-or-later
//! Runs a waveshaper at two, four or eight times the rate, so the overtones
//! it makes do not fold back. Each doubling uses a half-band filter: symmetric
//! ones that keep all phases and take three ticks, or allpass pairs that
//! answer at once and turn the phase near the end of the band.
use super::{conv::dot, kit::sinc, *};

pub(super) const FACTORS: &[&str] = &["2x", "4x", "8x"];
pub(super) const PHASES: &[&str] = &["Linear", "Minimum"];
/// Delay of the symmetric filters, the same for every factor.
pub(super) const LATENCY: usize = 48;
/// Half the filters' nonzero taps, for the first doubling to the last.
const HALVES: [usize; 3] = [20, 6, 5];
/// Allpass sections of the other kind, and the width of their transition.
const SECTIONS: [(usize, f64); 3] = [(8, 0.0833), (4, 0.29), (3, 0.39)];

/// Coefficients of an elliptic half-band filter made of two allpass chains.
pub(super) fn halfband(count: usize, transition: f64) -> Vec<f32> {
    let k = ((1. - 2. * transition) * std::f64::consts::FRAC_PI_4)
        .xtan()
        .powi(2);
    let root = (1. - k * k).xpowf(0.25);
    let e = 0.5 * (1. - root) / (1. + root);
    let nome = e * (1. + 2. * e.powi(4) + 15. * e.powi(8) + 150. * e.powi(12));
    let order = (2 * count + 1) as f64;
    (0..count)
        .map(|i| {
            let angle = (i + 1) as f64 * std::f64::consts::PI / order;
            let (mut top, mut bottom) = (0., 0.5);
            for n in 0..12 {
                let sign = if n % 2 == 0 { 1. } else { -1. };
                top += sign * nome.powi(n * (n + 1)) * ((2 * n + 1) as f64 * angle).xsin();
                if n > 0 {
                    bottom += sign * nome.powi(n * n) * ((2 * n) as f64 * angle).xcos();
                }
            }
            let w = (top * nome.xpowf(0.25) / bottom).powi(2);
            let x = ((1. - w * k) * (1. - w / k)).max(0.).sqrt() / (1. + w);
            ((1. - x) / (1. + x)) as f32
        })
        .collect()
}

/// History that is always contiguous, latest last.
#[derive(Clone)]
struct Past {
    data: Box<[f32]>,
    len: usize,
    at: usize,
}
impl Past {
    fn new(len: usize) -> Self {
        Self {
            data: vec![0.; len * 2].into(),
            len,
            at: 0,
        }
    }
    fn push(&mut self, x: f32) {
        self.data[self.at] = x;
        self.data[self.at + self.len] = x;
        self.at = (self.at + 1) % self.len;
    }
    fn all(&self) -> &[f32] {
        &self.data[self.at..self.at + self.len]
    }
}

/// One doubling and its return, for one channel.
#[derive(Clone)]
enum Stage {
    Linear {
        taps: Box<[f32]>,
        half: usize,
        up: Past,
        /// Samples between the filtered ones going down, and those filtered.
        plain: Past,
        down: Past,
    },
    Minimum {
        coefs: Box<[f32]>,
        /// Last input and output of every section, up and down.
        up: Box<[[f32; 2]]>,
        down: Box<[[f32; 2]]>,
    },
}
impl Stage {
    fn new(level: usize, linear: bool) -> Self {
        if linear {
            let half = HALVES[level];
            // Padded to whole vectors with zeros in front.
            let room = (2 * half).next_multiple_of(8);
            let all = sinc(4 * half - 1, 0.25, 100.);
            let mut taps = vec![0.; room];
            for i in 0..2 * half {
                taps[room - 2 * half + i] = 2. * all[2 * i] as f32;
            }
            Self::Linear {
                taps: taps.into(),
                half,
                up: Past::new(room),
                plain: Past::new(half),
                down: Past::new(room),
            }
        } else {
            let (count, transition) = SECTIONS[level];
            let zero: Box<[[f32; 2]]> = vec![[0.; 2]; count].into();
            Self::Minimum {
                coefs: halfband(count, transition).into(),
                up: zero.clone(),
                down: zero,
            }
        }
    }
    fn up(&mut self, x: f32) -> [f32; 2] {
        match self {
            Self::Linear { taps, half, up, .. } => {
                up.push(x);
                let past = up.all();
                [dot(past, taps), past[past.len() - *half]]
            }
            Self::Minimum { coefs, up, .. } => {
                let mut y = [x, x];
                chains(&mut y, coefs, up);
                y
            }
        }
    }
    fn down(&mut self, x: [f32; 2]) -> f32 {
        match self {
            Self::Linear {
                taps, plain, down, ..
            } => {
                down.push(x[0]);
                let middle = plain.all()[0];
                plain.push(x[1]);
                0.5 * (dot(down.all(), taps) + middle)
            }
            Self::Minimum { coefs, down, .. } => {
                let mut y = [x[1], x[0]];
                chains(&mut y, coefs, down);
                0.5 * (y[0] + y[1])
            }
        }
    }
}
fn chains(y: &mut [f32; 2], coefs: &[f32], state: &mut [[f32; 2]]) {
    for (i, (c, s)) in coefs.iter().zip(state).enumerate() {
        let x = y[i % 2];
        let out = flush((x - s[1]) * c + s[0]);
        *s = [x, out];
        y[i % 2] = out;
    }
}

/// Oversampling for both channels.
pub(super) struct Over {
    stages: [Vec<Stage>; 2],
    /// Fills the symmetric filters' delay up to whole ticks, at the rate
    /// inside the last doubling but one, where it is a whole number.
    pads: [Wait1; 2],
    #[cfg(test)]
    level: usize,
}
/// Plain delay of one channel.
struct Wait1 {
    data: Box<[f32]>,
    at: usize,
}
impl Wait1 {
    fn run(&mut self, x: &mut f32) {
        if !self.data.is_empty() {
            std::mem::swap(x, &mut self.data[self.at]);
            self.at = (self.at + 1) % self.data.len();
        }
    }
}
impl Over {
    /// `factor` and `phase` as positions in `FACTORS` and `PHASES`.
    pub fn new(factor: usize, phase: usize) -> Self {
        let (doublings, linear) = (factor.min(2) + 1, phase == 0);
        let stages = || {
            (0..doublings)
                .map(|level| Stage::new(level, linear))
                .collect()
        };
        // Up and down through a stage takes 2h-1 samples of its lower rate.
        let last = doublings - 1;
        let used: usize = (0..doublings)
            .map(|l| (2 * HALVES[l] - 1) << (last - l))
            .sum();
        let pad = if linear { (LATENCY << last) - used } else { 0 };
        let pads = || Wait1 {
            data: vec![0.; pad].into(),
            at: 0,
        };
        Self {
            stages: [stages(), stages()],
            pads: [pads(), pads()],
            #[cfg(test)]
            level: last,
        }
    }
    #[cfg(test)]
    pub fn times(&self) -> f32 {
        (2 << self.level) as f32
    }
    pub fn latency(phase: f32) -> usize {
        if kit::choice(phase) == 0 {
            LATENCY
        } else {
            0
        }
    }
    pub fn run(&mut self, ch: usize, x: f32, shape: &mut impl FnMut(f32) -> f32) -> f32 {
        let pad = &mut self.pads[ch];
        Self::step(&mut self.stages[ch], pad, x, shape)
    }
    fn step(
        stages: &mut [Stage],
        pad: &mut Wait1,
        mut x: f32,
        shape: &mut impl FnMut(f32) -> f32,
    ) -> f32 {
        let (first, rest) = stages.split_first_mut().expect("at least one doubling");
        if rest.is_empty() {
            pad.run(&mut x);
            let y = first.up(x).map(&mut *shape);
            return first.down(y);
        }
        let y = first.up(x);
        let y = y.map(|x| Self::step(rest, pad, x, shape));
        first.down(y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oversampling_is_transparent_and_as_late_as_stated() {
        for factor in 0..3 {
            for phase in 0..2 {
                let mut o = Over::new(factor, phase);
                assert_eq!(o.times(), [2., 4., 8.][factor]);
                let late = Over::latency(phase as f32);
                let mut answer = |x| o.run(1, x, &mut |v| v);
                let y: Vec<f32> = (0..400)
                    .map(|i| answer(if i == 0 { 1. } else { 0. }))
                    .collect();
                if phase == 0 {
                    let top = y.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1));
                    assert_eq!(top.unwrap().0, late);
                    for i in 1..late {
                        assert!((y[late - i] - y[late + i]).abs() < 1e-6);
                    }
                } else {
                    assert!(y[0] != 0.);
                }
                for hz in [0f64, 100., 1000., 10000., 18000., 20000.] {
                    let w = std::f64::consts::TAU * hz / 48000.;
                    let part = |f: fn(f64) -> f64| -> f64 {
                        let all = y.iter().enumerate();
                        all.map(|(i, v)| *v as f64 * f(w * i as f64)).sum()
                    };
                    let gain = 20. * part(f64::cos).hypot(part(f64::sin)).log10();
                    assert!(gain.abs() < 0.02, "{factor} {phase} {hz} {gain}");
                }
            }
        }
    }
}
