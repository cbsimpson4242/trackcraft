// SPDX-License-Identifier: GPL-3.0-or-later
//! Fourier transforms with every table made in advance. Real and imaginary
//! parts live in separate slices so the butterflies fill vector registers.
//!
//! The rack mostly transforms a stereo pair as one complex signal, left in the
//! real part and right in the imaginary. A real filter or an even mask then
//! acts on both channels at once.
use crate::audio::exact::Exact;

/// Up to this length all of it lies in the nearest cache, in whatever order.
const NATURAL: usize = 4096;
/// One size of complex transform. `run` never allocates.
pub(super) struct Fft {
    n: usize,
    /// Bit reversal, as pairs to swap.
    swaps: Box<[(u32, u32)]>,
    /// Twiddles for each pass of four, one after another.
    cos: Box<[f32]>,
    sin: Box<[f32]>,
}
impl Fft {
    pub fn new(n: usize) -> Self {
        assert!(n.is_power_of_two() && n >= 4);
        let bits = n.trailing_zeros();
        let mut swaps: Box<[_]> = (0..n as u32)
            .filter_map(|i| {
                let j = i.reverse_bits() >> (32 - bits);
                (i < j).then_some((i, j))
            })
            .collect();
        if n > NATURAL {
            // Eight places side by side with the eight that their swaps reach,
            // and not all over memory. In any order they give the same.
            swaps.sort_by_key(|&(i, _)| ((i & (n as u32 / 8 - 1)) >> 3, i));
        }
        let (mut cos, mut sin) = (vec![], vec![]);
        let mut h = 2;
        while h < n {
            for k in 0..h {
                let a = -std::f64::consts::PI * k as f64 / h as f64;
                cos.push(a.xcos() as f32);
                sin.push(a.xsin() as f32);
            }
            h *= 2;
        }
        Self {
            n,
            swaps,
            cos: cos.into(),
            sin: sin.into(),
        }
    }
    /// Take a quarter turn as exactly that. Rounding leaves 6e-17 of its
    /// cosine, which brings what is nearly silent below the normal range.
    pub fn square(&mut self) {
        let (mut h, mut table) = (2, 0);
        while h < self.n {
            self.cos[table + h / 2] = 0.;
            table += h;
            h *= 2;
        }
    }
    pub fn len(&self) -> usize {
        self.n
    }
    /// Forward transform, unscaled.
    pub fn run(&self, re: &mut [f32], im: &mut [f32]) {
        let n = self.n;
        let (re, im) = (&mut re[..n], &mut im[..n]);
        for part in [&mut *re, &mut *im] {
            for &(i, j) in &self.swaps {
                part.swap(i as usize, j as usize);
            }
        }
        // The first pass has no twiddles.
        for (r, i) in re.chunks_exact_mut(2).zip(im.chunks_exact_mut(2)) {
            (r[0], r[1]) = (r[0] + r[1], r[0] - r[1]);
            (i[0], i[1]) = (i[0] + i[1], i[0] - i[1]);
        }
        let (mut h, mut table) = (2, 0);
        while h < n {
            let (wr, wi) = (&self.cos[table..table + h], &self.sin[table..table + h]);
            for (r, i) in re.chunks_exact_mut(2 * h).zip(im.chunks_exact_mut(2 * h)) {
                let (ra, rb) = r.split_at_mut(h);
                let (ia, ib) = i.split_at_mut(h);
                for ((((a, b), (c, d)), wr), wi) in ra
                    .iter_mut()
                    .zip(rb.iter_mut())
                    .zip(ia.iter_mut().zip(ib.iter_mut()))
                    .zip(wr)
                    .zip(wi)
                {
                    let (x, y) = (*b * wr - *d * wi, *b * wi + *d * wr);
                    (*a, *b) = (*a + x, *a - x);
                    (*c, *d) = (*c + y, *c - y);
                }
            }
            table += h;
            h *= 2;
        }
    }
    /// Inverse transform, unscaled: a round trip multiplies by the length.
    pub fn back(&self, re: &mut [f32], im: &mut [f32]) {
        self.run(im, re);
    }
}

/// Raised cosine window that sums to a constant at any even overlap.
pub(super) fn hann(n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| {
            let a = std::f64::consts::TAU * i as f64 / n as f64;
            (0.5 - 0.5 * a.xcos()) as f32
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(n: usize) -> (Vec<f32>, Vec<f32>) {
        let mut seed = 3u32;
        let mut next = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            seed as i32 as f32 / i32::MAX as f32
        };
        (0..n).map(|_| (next(), next())).unzip()
    }

    #[test]
    fn transform_matches_a_direct_sum_and_inverts() {
        for n in [4, 8, 16, 64, 256, 1024] {
            let (a, b) = noise(n);
            let (mut re, mut im) = (a.clone(), b.clone());
            let fft = Fft::new(n);
            assert_eq!(fft.len(), n);
            fft.run(&mut re, &mut im);
            for k in 0..n {
                let (mut x, mut y) = (0f64, 0f64);
                for i in 0..n {
                    let w = -std::f64::consts::TAU * ((i * k) % n) as f64 / n as f64;
                    let (s, c) = w.sin_cos();
                    x += a[i] as f64 * c - b[i] as f64 * s;
                    y += a[i] as f64 * s + b[i] as f64 * c;
                }
                let error = (x - re[k] as f64).hypot(y - im[k] as f64);
                assert!(error < 2e-6 * n as f64, "{n} {k} {error}");
            }
            fft.back(&mut re, &mut im);
            for i in 0..n {
                assert!((re[i] / n as f32 - a[i]).abs() < 1e-6);
                assert!((im[i] / n as f32 - b[i]).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn large_transforms_keep_a_tone_in_its_bin() {
        for n in [2048usize, 8192, 32768] {
            let fft = Fft::new(n);
            let w = std::f64::consts::TAU * 100. / n as f64;
            let mut re: Vec<f32> = (0..n).map(|i| (w * i as f64).cos() as f32).collect();
            let mut im = vec![0.; n];
            fft.run(&mut re, &mut im);
            assert!((re[100] / n as f32 - 0.5).abs() < 1e-6);
            let rest = (0..n / 2).filter(|k| *k != 100);
            let worst = rest.map(|k| re[k].hypot(im[k])).fold(0f32, f32::max);
            assert!(worst / (n as f32) < 1e-6, "{n} {worst}");
        }
    }

    #[test]
    fn windows_overlap_to_a_constant() {
        let w = hann(256);
        for hop in [128, 64, 32] {
            for i in 0..hop {
                let sum: f32 = (i..256).step_by(hop).map(|j| w[j]).sum();
                assert!((sum - 128. / hop as f32).abs() < 1e-5);
            }
        }
    }
}
