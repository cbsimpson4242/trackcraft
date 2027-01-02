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
/// The rate at which the room has the level of that rule.
const LEVEL_AT: f64 = 48000.;
/// The impulse of the room at a rate: all of its left side, then the right one.
/// It is noise, whose power grows with the number of its frames and not with
/// the square of it, so the rule alone would make it quieter at higher rates.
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
    let noise = (rate as f64 / LEVEL_AT).sqrt();
    let scale = (0.00125 * 44100. / rate as f64 / rms.max(0.000125) * noise) as f32;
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
    /// For steps that are shorter than a block: how much of it is done, what
    /// came in so far, and what all earlier blocks add to this one.
    done: usize,
    input: [Vec<f32>; 2],
    past: [Vec<Bin>; 2],
    /// `past` is that of the block at hand.
    summed: bool,
}
impl Room {
    pub fn new(impulse: Arc<Kernel>) -> Self {
        let parts = impulse.sides[0].len();
        let (block, size) = (impulse.block, impulse.size);
        let ring = std::array::from_fn(|_| vec![vec![[0.; 2]; impulse.size]; parts]);
        let carry = std::array::from_fn(|_| vec![0.; impulse.block]);
        let scratch = vec![[0.; 2]; impulse.size];
        Self {
            impulse,
            ring,
            carry,
            scratch,
            head: 0,
            done: 0,
            input: std::array::from_fn(|_| vec![0.; block]),
            past: std::array::from_fn(|_| vec![[0.; 2]; size]),
            summed: false,
        }
    }
    /// Steps of any length up to a block do. Whole blocks are the quickest way,
    /// and the first step of a block gives the same bits as a whole one with
    /// silence after it, which is how a song ends within a block.
    pub fn mix(&mut self, stereo: &mut [f32], send: f32) {
        let parts = self.ring[0].len();
        if self.done > 0 || stereo.len() / 2 < self.impulse.block {
            return self.mix_part(stereo, send);
        }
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
    /// Work the block at hand out again with what has come in by now, and take
    /// the frames that are new.
    fn mix_part(&mut self, stereo: &mut [f32], send: f32) {
        let parts = self.ring[0].len();
        let (from, block) = (self.done, self.impulse.block);
        let to = from + stereo.len() / 2;
        if to > block {
            let (now, next) = stereo.split_at_mut((block - from) * 2);
            self.mix_part(now, send);
            return self.mix(next, send);
        }
        for c in 0..2 {
            let (plane, past) = (&mut self.ring[c], &mut self.past[c]);
            let add = |sum: &mut [Bin], lag: usize, plane: &Spectra| {
                let src = &plane[(self.head + parts - lag) % parts];
                let h = &self.impulse.sides[c][lag];
                for ((dest, a), b) in sum.iter_mut().zip(src).zip(h) {
                    let [r, i] = product(*a, *b);
                    dest[0] += r;
                    dest[1] += i;
                }
            };
            if from == 0 {
                self.input[c].fill(0.);
            } else if !self.summed {
                past.fill([0.; 2]);
                (1..parts).for_each(|lag| add(past, lag, plane));
            }
            for (y, frame) in self.input[c][from..].iter_mut().zip(stereo.chunks_exact(2)) {
                *y = frame[c] * send;
            }
            let x = &mut plane[self.head];
            x.fill([0.; 2]);
            for (b, y) in x.iter_mut().zip(&self.input[c]) {
                b[0] = *y;
            }
            fft(x, false);
            if from == 0 {
                // In the order of a whole block, for the sake of the last bit.
                self.scratch.fill([0.; 2]);
                (0..parts).for_each(|lag| add(&mut self.scratch, lag, plane));
            } else {
                self.scratch.copy_from_slice(past);
                add(&mut self.scratch, 0, plane);
            }
            fft(&mut self.scratch, true);
            for (i, frame) in stereo.chunks_exact_mut(2).enumerate() {
                frame[c] += self.scratch[from + i][0] + self.carry[c][from + i];
            }
            if to == block {
                let late = self.scratch[block..].iter();
                self.carry[c].iter_mut().zip(late).for_each(|(y, x)| *y = x[0]);
            }
        }
        self.summed = from > 0 && to < block;
        self.done = to % block;
        if self.done == 0 {
            self.head = (self.head + 1) % parts;
        }
    }
}

#[test]
fn the_room_is_as_loud_at_every_rate() {
    let power = |rate: u32| impulse(rate).iter().map(|x| (*x as f64).powi(2)).sum::<f64>();
    let own = power(48000);
    for rate in [44100, 88200, 96000, 176400, 192000] {
        let far = power(rate) / own;
        assert!((far - 1.).abs() < 1e-4, "{far} at {rate}");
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

#[test]
fn steps_shorter_than_a_block_give_the_same_room() {
    let sound = |steps: &[usize]| {
        let mut room = Room::new(Kernel::new(8000, 256));
        let mut seed = 5u32;
        let mut stereo: Vec<f32> = (0..16 * 512)
            .map(|_| {
                seed = seed.wrapping_mul(16807);
                seed as f32 / u32::MAX as f32 - 0.5
            })
            .collect();
        let (mut at, mut k) = (0, 0);
        while at < stereo.len() {
            let left = 512 - at % 512;
            let n = (steps[k % steps.len()] * 2).min(left);
            room.mix(&mut stereo[at..at + n], 0.5);
            (at, k) = (at + n, k + 1);
        }
        stereo
    };
    let whole = sound(&[256]);
    for steps in [&[64][..], &[1, 30, 100], &[255, 1, 256]] {
        let parts = sound(steps);
        let far = whole.iter().zip(&parts).map(|(a, b)| (a - b).abs());
        assert!(far.fold(0., f32::max) < 1e-6, "{steps:?}");
    }
}

#[test]
fn the_first_step_of_a_block_has_the_bits_of_a_whole_one() {
    let sound = |last: usize| {
        let mut room = Room::new(Kernel::new(8000, 256));
        let mut stereo: Vec<f32> = (0..9 * 512).map(|i| ((i * 7919) % 1013) as f32 / 1013. - 0.5).collect();
        stereo[8 * 512 + 192..].fill(0.);
        let (blocks, rest) = stereo.split_at_mut(8 * 512);
        blocks.chunks_mut(512).for_each(|b| room.mix(b, 0.7));
        room.mix(&mut rest[..last * 2], 0.7);
        stereo.truncate(8 * 512 + 192);
        stereo
    };
    let bits = |all: Vec<f32>| all.into_iter().map(f32::to_bits).collect::<Vec<_>>();
    assert_eq!(bits(sound(96)), bits(sound(256)));
}
