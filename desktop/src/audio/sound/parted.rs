// SPDX-License-Identifier: GPL-3.0-or-later
//! What the split of hits and tones can do besides telling them apart: open
//! before a hit comes, stay open after it, listen to the bass, the middle and
//! the treble with ears of their own, and show what goes where.
use super::{spectral::zeros, *};
use crate::audio::exact::Exact;

/// Where these settings begin, behind the first ones.
const AHEAD: usize = 4;
const HOLD: usize = 5;
/// For the bass, the middle and the treble.
const SENSE: usize = 6;
/// In hertz, where each of the three is at its strongest.
const PLACES: [f32; 3] = [200., 1000., 5000.];
/// What decides between two bands on the meter.
const BORDERS: [f32; 2] = [450., 2200.];
/// Lowest level that the meter shows, in decibels.
pub const FLOOR: f32 = -60.;

/// Whole frames of `hop` that it looks ahead.
pub(super) fn ahead(p: &[f32], hop: usize, rate: Rate) -> usize {
    (p[AHEAD] * rate.f32() / 1000. / hop as f32).ceil() as usize
}
/// How much each of the three has to say at a frequency. It adds up to one.
pub fn weights(hz: f32) -> [f32; 3] {
    let up = |i: usize| {
        let (low, high) = (PLACES[i].xlog2(), PLACES[i + 1].xlog2());
        ((hz.max(1.).xlog2() - low) / (high - low)).clamp(0., 1.)
    };
    let (a, b) = (up(0), up(1));
    [1. - a, a - b, b]
}
/// How far a share of the hits reaches into the time around it. What is as
/// much a tone as a hit does not reach at all.
fn reach(share: f32) -> f32 {
    (share * 2. - 1.).max(0.)
}

pub(super) struct Hits {
    rate: Rate,
    bins: usize,
    hop: usize,
    /// What the frames that come next give to the hits, the newest at `head`.
    coming: Vec<Box<[f32]>>,
    head: usize,
    /// What is held, and for how many frames more.
    held: Box<[f32]>,
    left: Box<[u32]>,
    /// The ears by bin, and what they were set to.
    bias: Box<[f32]>,
    tuned: [f32; 4],
    /// Which band of the meter a bin belongs to.
    bands: Box<[u8]>,
    /// Decibels of the hits in three bands, then of the tones, the level of a
    /// full sine being zero.
    pub shown: [f32; 6],
}
impl Hits {
    pub fn new(n: usize, p: &[f32], rate: Rate) -> Self {
        let (bins, hop) = (n / 2 + 1, n / 4);
        let hz = |k: usize| k as f32 * rate.f32() / n as f32;
        let band = |k| BORDERS.iter().filter(|b| hz(k) >= **b).count() as u8;
        let ahead = ahead(p, hop, rate);
        Self {
            rate,
            bins,
            hop,
            coming: (0..if ahead > 0 { ahead + 1 } else { 0 })
                .map(|_| zeros(bins))
                .collect(),
            head: 0,
            held: zeros(bins),
            left: vec![0; bins].into(),
            bias: zeros(bins),
            tuned: [f32::NAN; 4],
            bands: (0..bins).map(band).collect(),
            shown: [-100.; 6],
        }
    }
    /// Frames that wait here for the ones after them.
    pub fn waits(&self) -> usize {
        self.coming.len().saturating_sub(1)
    }
    /// By how much a hit is favoured in each bin.
    pub fn bias(&mut self, p: &[f32]) -> &[f32] {
        let now = [p[1], p[SENSE], p[SENSE + 1], p[SENSE + 2]];
        if self.tuned != now {
            self.tuned = now;
            let n = (self.bins - 1) * 2;
            for (k, bias) in self.bias.iter_mut().enumerate() {
                let own = weights(k as f32 * self.rate.f32() / n as f32);
                let own: f32 = own.iter().zip(&now[1..]).map(|(w, s)| w * s).sum();
                *bias = amp((p[1] + own) * 18.);
            }
        }
        &self.bias
    }
    /// Turn what is judged of the newest frame into what the oldest one that
    /// waits gives to the hits.
    pub fn shape(&mut self, p: &[f32], mask: &mut [f32]) {
        let count = self.coming.len();
        if count > 0 {
            self.head = (self.head + 1) % count;
            self.coming[self.head].copy_from_slice(mask);
            mask.copy_from_slice(&self.coming[(self.head + 1) % count]);
        }
        let hold = (p[HOLD] * self.rate.f32() / 1000. / self.hop as f32).round() as u32;
        if count == 0 && hold == 0 && self.left.iter().all(|l| *l == 0) {
            return;
        }
        for (k, m) in mask.iter_mut().enumerate() {
            let near = self.coming.iter().fold(*m, |a, c| a.max(c[k]));
            let near = reach(near);
            if near >= self.held[k] {
                (self.held[k], self.left[k]) = (near, hold);
            } else if self.left[k] > 0 {
                self.left[k] = (self.left[k] - 1).min(hold);
            } else {
                self.held[k] = near;
            }
            *m = m.max(self.held[k]);
        }
    }
    /// Hand the meter to the screen, as decibels above its floor, so that
    /// nothing at all stands for silence.
    pub fn show(&self, tap: &tap::Tap) {
        for (i, db) in self.shown.into_iter().enumerate() {
            tap.level(i, (db - FLOOR).max(0.));
        }
    }
    /// Measure what both chains get of a frame.
    pub fn measure(&mut self, re: &[f32], im: &[f32], mask: &[f32]) {
        let n = re.len();
        let mut sums = [0f32; 6];
        for (k, m) in mask.iter().enumerate() {
            let j = (n - k) % n;
            let power = re[k].powi(2) + im[k].powi(2) + re[j].powi(2) + im[j].powi(2);
            let band = self.bands[k] as usize;
            sums[band] += power * m * m;
            sums[band + 3] += power * (1. - m) * (1. - m);
        }
        // Of both channels, through a window that leaves half of the power.
        let scale = 2. / (n as f32).powi(2);
        self.shown = sums.map(|s| 10. * (s * scale).max(1e-10).xlog10());
    }
}
