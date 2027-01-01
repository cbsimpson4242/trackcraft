// SPDX-License-Identifier: GPL-3.0-or-later
//! Fast convolution. `Convolver` answers at once: the first taps are summed
//! directly and the rest is transformed in blocks of two sizes, the larger
//! spread over its whole period so no moment is much busier than another.
//! At the higher rates an impulse of the same time has more frames. There the
//! last blocks are longer and a third size comes between, or the work would
//! grow with the square of the rate.
//! `Bank` runs a few symmetric filters over one signal, one block late.
use super::fft::Fft;
use crate::session::Rate;
use std::sync::Arc;

/// Taps summed directly, and the block of the first stage.
const NEAR: usize = 128;
/// Blocks of the later stages. Each begins two of its blocks into the impulse.
fn later(rate: Rate) -> &'static [usize] {
    match rate.fold() {
        1 => &[2048],
        _ => &[1024, 8192],
    }
}

/// Spectra of equal parts of an impulse, or of the last blocks of a signal:
/// for each part left and right, real and imaginary, up to half the size.
struct Spectra {
    data: Box<[f32]>,
    parts: usize,
    bins: usize,
}
impl Spectra {
    fn new(parts: usize, bins: usize) -> Self {
        Self {
            data: vec![0.; parts * bins * 4].into(),
            parts,
            bins,
        }
    }
    fn part(&self, i: usize) -> &[f32] {
        let n = self.bins * 4;
        &self.data[i * n..][..n]
    }
    /// Transform a stereo block held as left in `re` and right in `im`.
    fn store(&mut self, i: usize, fft: &Fft, re: &mut [f32], im: &mut [f32]) {
        fft.run(re, im);
        let (n, b) = (fft.len(), self.bins);
        let out = &mut self.data[i * b * 4..][..b * 4];
        for k in 0..b {
            let j = (n - k) % n;
            out[k] = (re[k] + re[j]) * 0.5;
            out[b + k] = (im[k] - im[j]) * 0.5;
            out[2 * b + k] = (im[k] + im[j]) * 0.5;
            out[3 * b + k] = (re[j] - re[k]) * 0.5;
        }
    }
    /// Add the product of two parts to a sum of the same layout.
    fn multiply(sum: &mut [f32], x: &[f32], h: &[f32], bins: usize) {
        for ch in 0..2 {
            let at = ch * 2 * bins;
            let (xr, xi) = x[at..][..2 * bins].split_at(bins);
            let (hr, hi) = h[at..][..2 * bins].split_at(bins);
            let (sr, si) = sum[at..][..2 * bins].split_at_mut(bins);
            for (((s, x), y), (a, b)) in sr.iter_mut().zip(xr).zip(xi).zip(hr.iter().zip(hi)) {
                *s += x * a - y * b;
            }
            for (((s, x), y), (a, b)) in si.iter_mut().zip(xr).zip(xi).zip(hr.iter().zip(hi)) {
                *s += x * b + y * a;
            }
        }
    }
    /// Back to a stereo block, scaled.
    fn restore(sum: &[f32], bins: usize, fft: &Fft, re: &mut [f32], im: &mut [f32]) {
        let (n, b) = (fft.len(), bins);
        let scale = 1. / n as f32;
        for k in 0..b {
            let [lr, li, rr, ri] = [0, 1, 2, 3].map(|p| sum[p * b + k] * scale);
            re[k] = lr - ri;
            im[k] = li + rr;
            let j = (n - k) % n;
            re[j] = lr + ri;
            im[j] = rr - li;
        }
        fft.back(re, im);
    }
}

/// An impulse made ready, shared by everything that uses it.
pub(super) struct Kernel {
    head: [[f32; NEAR]; 2],
    near: Spectra,
    fft: Fft,
    /// The later stages that the impulse reaches.
    far: Vec<(usize, Spectra, Fft)>,
}
impl Kernel {
    /// From interleaved stereo at the rate that it is played at.
    pub fn new(impulse: &[f32], rate: Rate) -> Self {
        let frames = impulse.len() / 2;
        let mut head = [[0.; NEAR]; 2];
        for (i, f) in impulse.chunks_exact(2).take(NEAR).enumerate() {
            // Reversed, to be summed against history in order.
            head[0][NEAR - 1 - i] = f[0];
            head[1][NEAR - 1 - i] = f[1];
        }
        let split = |fft: &Fft, block: usize, from: usize, to: usize| {
            let parts = to.saturating_sub(from).div_ceil(block);
            let mut out = Spectra::new(parts, block + 1);
            for p in 0..parts {
                let (mut re, mut im) = (vec![0.; block * 2], vec![0.; block * 2]);
                let at = from + p * block;
                let end = (at + block).min(to);
                for (i, f) in impulse[at * 2..end * 2].chunks_exact(2).enumerate() {
                    (re[i], im[i]) = (f[0], f[1]);
                }
                out.store(p, fft, &mut re, &mut im);
            }
            out
        };
        let later = later(rate);
        // Each stage goes on to where the next one begins.
        let end = |i: usize| later.get(i).map_or(frames, |block| frames.min(2 * block));
        let fft = Fft::new(NEAR * 2);
        let far = later.iter().enumerate().filter(|(_, block)| frames > 2 * **block);
        Self {
            head,
            near: split(&fft, NEAR, NEAR, end(0)),
            fft,
            far: far
                .map(|(i, &block)| {
                    let fft = Fft::new(block * 2);
                    (block, split(&fft, block, 2 * block, end(i + 1)), fft)
                })
                .collect(),
        }
    }
}

struct Stage {
    block: usize,
    /// The last two blocks of input, and the output being played.
    input: [Box<[f32]>; 2],
    output: [Box<[f32]>; 2],
    past: Spectra,
    head: usize,
    sum: Box<[f32]>,
    re: Box<[f32]>,
    im: Box<[f32]>,
}
impl Stage {
    fn new(block: usize, parts: usize) -> Self {
        let zero = |n: usize| -> Box<[f32]> { vec![0.; n].into() };
        Self {
            block,
            input: [zero(block * 2), zero(block * 2)],
            output: [zero(block), zero(block)],
            past: Spectra::new(parts.max(1), block + 1),
            head: 0,
            sum: zero((block + 1) * 4),
            re: zero(block * 2),
            im: zero(block * 2),
        }
    }
    /// Take the spectrum of the block just completed and make room.
    fn take(&mut self, fft: &Fft) {
        self.re.copy_from_slice(&self.input[0]);
        self.im.copy_from_slice(&self.input[1]);
        self.head = (self.head + 1) % self.past.parts;
        self.past.store(self.head, fft, &mut self.re, &mut self.im);
        for x in &mut self.input {
            x.copy_within(self.block.., 0);
        }
        self.sum.fill(0.);
    }
    fn add(&mut self, kernel: &Spectra, parts: std::ops::Range<usize>) {
        let n = self.past.parts;
        for p in parts {
            let x = self.past.part((self.head + n - p) % n);
            Spectra::multiply(&mut self.sum, x, kernel.part(p), self.block + 1);
        }
    }
    fn give(&mut self, fft: &Fft) {
        Spectra::restore(&self.sum, self.block + 1, fft, &mut self.re, &mut self.im);
        self.output[0].copy_from_slice(&self.re[self.block..]);
        self.output[1].copy_from_slice(&self.im[self.block..]);
    }
}

/// A stage whose work is spread over the time of one of its blocks.
struct Later {
    stage: Stage,
    /// Finished work, waiting for its turn.
    next: [Box<[f32]>; 2],
    slice: usize,
}
impl Later {
    fn new(block: usize, parts: usize) -> Self {
        let wait = || vec![0.; block].into();
        Self {
            stage: Stage::new(block, parts),
            next: [wait(), wait()],
            slice: 0,
        }
    }
    /// `NEAR` more frames came in.
    fn block(&mut self, kernel: &Spectra, fft: &Fft) {
        let stage = &mut self.stage;
        let slices = stage.block / NEAR;
        self.slice = (self.slice + 1) % slices;
        // The first slice transforms, the last returns, the rest multiply.
        let (work, parts) = (slices - 2, kernel.parts);
        match self.slice {
            0 => {
                stage.output.swap_with_slice(&mut self.next);
                stage.take(fft);
            }
            s if s <= work => stage.add(kernel, (s - 1) * parts / work..s * parts / work),
            _ => {
                // Written beside what is still playing.
                stage.output.swap_with_slice(&mut self.next);
                stage.give(fft);
                stage.output.swap_with_slice(&mut self.next);
            }
        }
    }
}

/// Stereo convolution without latency.
pub(super) struct Convolver {
    kernel: Arc<Kernel>,
    /// Twice the history the head needs, written twice, so it always lies in
    /// one piece.
    recent: [[f32; NEAR * 2]; 2],
    near: Stage,
    far: Vec<Later>,
    at: usize,
}
impl Convolver {
    pub fn new(kernel: Arc<Kernel>) -> Self {
        let far = kernel.far.iter();
        Self {
            near: Stage::new(NEAR, kernel.near.parts),
            far: far.map(|(block, k, _)| Later::new(*block, k.parts)).collect(),
            recent: [[0.; NEAR * 2]; 2],
            at: 0,
            kernel,
        }
    }
    pub fn run(&mut self, x: [f32; 2]) -> [f32; 2] {
        let i = self.at;
        let mut y = [0f32; 2];
        let x = x.map(super::flush);
        for ch in 0..2 {
            self.recent[ch][i] = x[ch];
            self.recent[ch][i + NEAR] = x[ch];
            // The latest sample lies last.
            let past = &self.recent[ch][i + 1..i + 1 + NEAR];
            y[ch] = dot(past, &self.kernel.head[ch]) + self.near.output[ch][i];
            self.near.input[ch][NEAR + i] = x[ch];
        }
        for far in &mut self.far {
            let j = far.slice * NEAR + i;
            for ch in 0..2 {
                y[ch] += far.stage.output[ch][j];
                far.stage.input[ch][far.stage.block + j] = x[ch];
            }
        }
        self.at += 1;
        if self.at == NEAR {
            self.at = 0;
            self.block();
        }
        y
    }
    fn block(&mut self) {
        let kernel = &*self.kernel;
        if kernel.near.parts > 0 {
            self.near.take(&kernel.fft);
            self.near.add(&kernel.near, 0..kernel.near.parts);
            self.near.give(&kernel.fft);
        }
        for (far, (_, parts, fft)) in self.far.iter_mut().zip(&kernel.far) {
            far.block(parts, fft);
        }
    }
}
#[inline]
pub(super) fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut sums = [0f32; 8];
    for (a, b) in a.chunks_exact(8).zip(b.chunks_exact(8)) {
        for ((s, a), b) in sums.iter_mut().zip(a).zip(b) {
            *s += a * b;
        }
    }
    sums.iter().sum()
}

/// Several real filters over one stereo signal, answering a block late.
pub(super) struct Bank {
    block: usize,
    fft: Fft,
    /// For each filter its parts, real then imaginary.
    kernels: Vec<Vec<[Box<[f32]>; 2]>>,
    past: Vec<[Box<[f32]>; 2]>,
    head: usize,
    input: [Box<[f32]>; 2],
    output: Vec<[Box<[f32]>; 2]>,
    work: [Box<[f32]>; 2],
    at: usize,
}
impl Bank {
    /// As long at every rate, or a filter of the same time would have more parts
    /// and each of them more often to do.
    pub const fn block(rate: Rate) -> usize {
        256 * rate.fold()
    }
    pub fn new(filters: &[Vec<f32>], rate: Rate) -> Self {
        let block = Self::block(rate);
        let n = block * 2;
        let zero = || -> [Box<[f32]>; 2] { [vec![0.; n].into(), vec![0.; n].into()] };
        let fft = Fft::new(n);
        let kernels: Vec<Vec<_>> = filters
            .iter()
            .map(|h| {
                h.chunks(block)
                    .map(|part| {
                        let mut k = zero();
                        for (x, h) in k[0].iter_mut().zip(part) {
                            *x = h / n as f32;
                        }
                        let [re, im] = &mut k;
                        fft.run(re, im);
                        k
                    })
                    .collect()
            })
            .collect();
        let parts = kernels.iter().map(Vec::len).max().unwrap_or(1);
        Self {
            block,
            fft,
            output: kernels.iter().map(|_| zero()).collect(),
            kernels,
            past: (0..parts).map(|_| zero()).collect(),
            head: 0,
            input: zero(),
            work: zero(),
            at: 0,
        }
    }
    /// One frame in, one frame of every filter out.
    pub fn run(&mut self, x: [f32; 2], out: &mut [[f32; 2]]) {
        let (i, block) = (self.at, self.block);
        for (y, o) in out.iter_mut().zip(&self.output) {
            // The second half of a block is free of wrapped-around tails.
            *y = [o[0][block + i], o[1][block + i]];
        }
        self.input[0][block + i] = x[0];
        self.input[1][block + i] = x[1];
        self.at += 1;
        if self.at < block {
            return;
        }
        self.at = 0;
        let n = self.past.len();
        self.head = (self.head + 1) % n;
        let [re, im] = &mut self.past[self.head];
        re.copy_from_slice(&self.input[0]);
        im.copy_from_slice(&self.input[1]);
        self.fft.run(re, im);
        for x in &mut self.input {
            x.copy_within(block.., 0);
        }
        for (kernel, out) in self.kernels.iter().zip(&mut self.output) {
            let [sr, si] = &mut self.work;
            sr.fill(0.);
            si.fill(0.);
            for (p, [hr, hi]) in kernel.iter().enumerate() {
                let [xr, xi] = &self.past[(self.head + n - p) % n];
                for (((s, x), y), (a, b)) in sr.iter_mut().zip(xr).zip(xi).zip(hr.iter().zip(hi)) {
                    *s += x * a - y * b;
                }
                for (((s, x), y), (a, b)) in si.iter_mut().zip(xr).zip(xi).zip(hr.iter().zip(hi)) {
                    *s += x * b + y * a;
                }
            }
            self.fft.back(sr, si);
            out[0].copy_from_slice(sr);
            out[1].copy_from_slice(si);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(frames: usize, seed: u32) -> Vec<f32> {
        let mut dice = super::super::kit::Dice::new(seed);
        (0..frames * 2).map(|_| dice.roll()).collect()
    }
    fn direct(x: &[f32], h: &[f32], at: usize, ch: usize) -> f64 {
        (0..=at.min(h.len() / 2 - 1))
            .map(|k| x[(at - k) * 2 + ch] as f64 * h[k * 2 + ch] as f64)
            .sum()
    }

    #[test]
    fn convolution_matches_a_direct_sum_at_every_length() {
        let x = noise(16000, 5);
        for (frames, rate) in [1usize, 100, 128, 129, 700, 4096, 4097, 9000]
            .into_iter()
            .map(|n| (n, Rate::FILE))
            .chain([1024, 1025, 8192, 8193, 12_500].map(|n| (n, Rate::ALL[3])))
            .chain([2048, 2049, 15_900].map(|n| (n, Rate::ALL[5])))
        {
            let h = noise(frames, 8);
            let mut c = Convolver::new(Arc::new(Kernel::new(&h, rate)));
            let y: Vec<_> = x.chunks(2).map(|f| c.run([f[0], f[1]])).collect();
            let scale = (frames as f64).sqrt();
            let mut worst = 0f64;
            for at in (0..16000).step_by(37).chain([0, 127, 128, 4095, 4096]) {
                for ch in 0..2 {
                    let error = (y[at][ch] as f64 - direct(&x, &h, at, ch)).abs();
                    worst = worst.max(error / scale);
                }
            }
            eprintln!(
                "MEASURE convolution of {frames} frames at {}, error {:.1} dB",
                rate.name(),
                20. * worst.log10()
            );
            assert!(worst < 3e-6, "{frames} {worst}");
        }
    }

    #[test]
    fn banks_answer_a_block_late() {
        let x = noise(3000, 2);
        let filters: Vec<Vec<f32>> = [1usize, 300, 1000]
            .iter()
            .map(|n| noise(*n, 9).iter().step_by(2).copied().collect())
            .collect();
        for rate in [Rate::FILE, Rate::ALL[3]] {
        let mut bank = Bank::new(&filters, rate);
        let mut out = [[0.; 2]; 3];
        for at in 0..3000 {
            bank.run([x[at * 2], x[at * 2 + 1]], &mut out);
            for (h, y) in filters.iter().zip(out) {
                for ch in 0..2 {
                    let n = at as i64 - Bank::block(rate) as i64;
                    let want: f64 = (0..h.len() as i64)
                        .filter(|k| n - k >= 0)
                        .map(|k| h[k as usize] as f64 * x[(n - k) as usize * 2 + ch] as f64)
                        .sum();
                    assert!((y[ch] as f64 - want).abs() < 1e-4, "{at}");
                }
            }
        }
        }
    }
}
