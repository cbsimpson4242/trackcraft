// SPDX-License-Identifier: GPL-3.0-or-later
//! Uniform partitioned convolution with the deterministic stereo impulse from
//! engine.js. Linearity lets us include each track's room contribution in its
//! stem while sharing all precomputed impulse spectra across channels.
use crate::exact::Exact;
use std::sync::Arc;
type Bin = [f32; 2];
fn product([x, y]: Bin, [a, b]: Bin) -> Bin {
    [x * a - y * b, x * b + y * a]
}

fn fft(a: &mut [Bin], inverse: bool) {
    let n = a.len();
    debug_assert!(n.is_power_of_two());
    for i in 1..n {
        let j = i.reverse_bits() >> (usize::BITS - n.trailing_zeros());
        if i < j {
            a.swap(i, j)
        }
    }
    let mut h = 1;
    while h < n {
        let step = std::f64::consts::PI / h as f64 * if inverse { 1.0 } else { -1.0 };
        let (sin, cos) = step.xsin_cos();
        let (mut re, mut im) = (1., 0.);
        for k in 0..h {
            for j in (k..n).step_by(h * 2) {
                let [x, y] = a[j];
                let [u, v] = product(a[j + h], [re as f32, im as f32]);
                a[j] = [x + u, y + v];
                a[j + h] = [x - u, y - v];
            }
            (re, im) = (re * cos - im * sin, re * sin + im * cos);
        }
        h *= 2;
    }
    if inverse {
        for b in a {
            b[0] /= n as f32;
            b[1] /= n as f32
        }
    }
}

type Spectra = Vec<Vec<Bin>>;
pub struct Kernel {
    sides: [Spectra; 2],
    block: usize,
    size: usize,
}
/// The impulse of the room at a rate: all of its left side, then the right one.
pub fn impulse(rate: u32) -> Vec<f32> {
    let frames = rate as usize * 18 / 10;
    let mut seed = 715u32;
    let mut samples: Vec<f32> = (0..2 * frames)
        .map(|i| {
            seed = seed.wrapping_mul(16807);
            ((seed as f64 / 2147483648.0 - 1.)
                * (1. - (i % frames) as f64 / frames as f64).powi(3)) as f32
        })
        .collect();
    // Web Audio ConvolverNode normalization, https://www.w3.org/TR/webaudio-1.0/#dom-convolvernode-normalize
    let rms = (samples.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / samples.len() as f64)
        .sqrt();
    let scale = (0.00125 * 44100. / rate as f64 / rms.max(0.000125)) as f32;
    samples.iter_mut().for_each(|x| *x *= scale);
    samples
}
impl Kernel {
    pub fn new(rate: u32, block: usize) -> Arc<Self> {
        let samples = impulse(rate);
        let frames = samples.len() / 2;
        let size = (2 * block).next_power_of_two();
        let sides = std::array::from_fn(|c| {
            samples[c * frames..(c + 1) * frames]
                .chunks(block)
                .map(|part| {
                    let mut bins = vec![[0.; 2]; size];
                    for (bin, x) in bins.iter_mut().zip(part) {
                        bin[0] = *x;
                    }
                    fft(&mut bins, false);
                    bins
                })
                .collect()
        });
        Arc::new(Self { sides, block, size })
    }
}
pub struct Room {
    impulse: Arc<Kernel>,
    ring: [Spectra; 2],
    carry: [Vec<f32>; 2],
    scratch: Vec<Bin>,
    head: usize,
}
impl Room {
    pub fn new(impulse: Arc<Kernel>) -> Self {
        let parts = impulse.sides[0].len();
        let ring = std::array::from_fn(|_| vec![vec![[0.; 2]; impulse.size]; parts]);
        let carry = std::array::from_fn(|_| vec![0.; impulse.block]);
        let scratch = vec![[0.; 2]; impulse.size];
        Self {
            impulse,
            ring,
            carry,
            scratch,
            head: 0,
        }
    }
    pub fn mix(&mut self, stereo: &mut [f32], send: f32) {
        let parts = self.ring[0].len();
        for c in 0..2 {
            let plane = &mut self.ring[c];
            let x = &mut plane[self.head];
            x.fill([0.; 2]);
            for (b, frame) in x.iter_mut().zip(stereo.chunks_exact(2)) {
                b[0] = frame[c] * send;
            }
            fft(x, false);
            self.scratch.fill([0.; 2]);
            for (lag, h) in self.impulse.sides[c].iter().enumerate() {
                let src = &plane[(self.head + parts - lag) % parts];
                for ((dest, a), b) in self.scratch.iter_mut().zip(src).zip(h) {
                    let [r, i] = product(*a, *b);
                    dest[0] += r;
                    dest[1] += i;
                }
            }
            fft(&mut self.scratch, true);
            for (i, frame) in stereo.chunks_exact_mut(2).enumerate() {
                frame[c] += self.scratch[i][0] + self.carry[c][i];
                self.carry[c][i] = self.scratch[i + self.impulse.block][0];
            }
        }
        self.head = (self.head + 1) % parts;
    }
}

#[test]
fn impulse_across_block_sizes() {
    fn signal(block: usize) -> Vec<f32> {
        let mut room = Room::new(Kernel::new(8000, block));
        let mut stereo = vec![0.; 32000];
        stereo[510] = 1.;
        stereo[511] = 0.5;
        for buf in stereo.chunks_mut(block * 2) {
            room.mix(buf, 0.5);
        }
        stereo
    }
    let a = signal(257);
    let b = signal(1024);
    assert!(a[512..].iter().any(|x| x.abs() > 0.001));
    assert!(a[..510].iter().chain(&a[30000..]).all(|x| x.abs() < 1e-6));
    assert!(a.iter().zip(b).all(|(l, r)| (*l - r).abs() < 1e-5));
}
