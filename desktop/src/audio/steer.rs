// SPDX-License-Identifier: GPL-3.0-or-later
//! Playing a very little faster or slower, to stay with another device.
//!
//! Two clocks never agree exactly. While the transport follows another one,
//! the output callback reads the finished mix at one frame and a tiny part of
//! a frame at a time. The part changes so slowly, and stays so small, that no
//! change of pitch can be heard and nothing ever jumps.
//!
//! Until it is first asked for, frames pass untouched. Tables are made before
//! playback starts. Nothing after that allocates, locks or fails.
use super::Frame;
use crate::{audio::exact::Exact, session::rate::Rate};
use rtrb::Consumer;
use std::sync::OnceLock;

/// The most it departs from the speed of the mix: under seven cents.
pub const MOST: f64 = 0.004;

const TAPS: usize = 32;
const HALF: usize = TAPS / 2;
const PHASES: usize = 256;

/// One filter for each fraction of a frame, and one more for the next frame.
fn table() -> &'static [[f32; TAPS]] {
    static TABLE: OnceLock<Vec<[f32; TAPS]>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let bessel = |x: f64| {
            let (mut sum, mut term) = (1f64, 1f64);
            for n in 1..60 {
                term *= (x / (2 * n) as f64).powi(2);
                sum += term;
            }
            sum
        };
        let peak = bessel(8.);
        (0..=PHASES)
            .map(|p| {
                let mut row = [0f64; TAPS];
                for (j, h) in row.iter_mut().enumerate() {
                    let t = j as f64 + 1. - HALF as f64 - p as f64 / PHASES as f64;
                    let window = (1. - (t / HALF as f64).powi(2)).max(0.).sqrt();
                    let x = std::f64::consts::PI * t;
                    let sinc = if t.fract() != 0. {
                        x.xsin() / x
                    } else {
                        // Whole frames are the frames themselves.
                        f64::from(u8::from(t == 0.))
                    };
                    *h = sinc * bessel(8. * window) / peak;
                }
                let sum: f64 = row.iter().sum();
                row.map(|h| (h / sum) as f32)
            })
            .collect()
    })
}

pub struct Steer {
    table: &'static [[f32; TAPS]],
    /// The last frames of each strand, stored twice to be read in one piece.
    past: Vec<[[f32; TAPS * 2]; 2]>,
    head: usize,
    /// It has been asked for, so frames go through the filter from now on.
    on: bool,
    speed: f64,
    /// Change of speed per frame. It takes about a second to the most there is.
    slew: f64,
    /// Part of a frame that the next output is past a whole one.
    part: f64,
    /// Frames to take in before the next output.
    need: usize,
    /// Frames of silence after the end of the mix.
    after: usize,
}
impl Steer {
    /// For a queue in which so many strands lie side by side. All of them stay
    /// in step.
    pub fn new(width: usize, rate: Rate) -> Self {
        Self {
            slew: MOST / rate.f64(),
            table: table(),
            past: vec![[[0.; TAPS * 2]; 2]; width],
            head: 0,
            on: false,
            speed: 0.,
            part: 0.,
            need: 0,
            after: 0,
        }
    }
    /// Go as slowly in a mix at another rate.
    pub fn at(&mut self, rate: Rate) {
        self.slew = MOST / rate.f64();
    }
    /// Strands side by side.
    pub fn width(&self) -> usize {
        self.past.len()
    }
    /// Take the next frame of every strand, or none if they are not all there.
    fn take(&mut self, rx: &mut Consumer<Frame>) -> bool {
        if self.past.len() > 1 && rx.slots() < self.past.len() {
            return false;
        }
        for strand in &mut self.past {
            let Ok(frame) = rx.pop() else { return false };
            for (past, x) in strand.iter_mut().zip(frame) {
                past[self.head] = x;
                past[self.head + TAPS] = x;
            }
        }
        self.head = (self.head + 1) % TAPS;
        true
    }
    fn rest(&mut self) {
        for past in self.past.as_flattened_mut() {
            past[self.head] = 0.;
            past[self.head + TAPS] = 0.;
        }
        self.head = (self.head + 1) % TAPS;
    }
    /// Frames that have to be there for the next one at a speed.
    pub fn wants(&self, to: f64) -> usize {
        match self.on {
            true => self.need.max(1),
            false if to != 0. => TAPS + 1,
            false => 1,
        }
    }
    /// The next frame of every strand at a speed that is on its way to `1 + to`,
    /// and how many frames of the mix it moves on by.
    pub fn next(&mut self, to: f64, rx: &mut Consumer<Frame>, out: &mut [Frame]) -> Option<usize> {
        let width = self.past.len();
        if !self.on {
            // The filter looks a little ahead.
            if to != 0. && rx.slots() > TAPS * width {
                self.on = true;
                self.need = HALF + 1;
            } else {
                if !self.take(rx) {
                    return None;
                }
                let last = (self.head + TAPS - 1) % TAPS;
                for (out, past) in out.iter_mut().zip(&self.past) {
                    *out = [past[0][last], past[1][last]];
                }
                return Some(1);
            }
        }
        while self.need > 0 {
            if !self.take(rx) {
                if !(rx.is_abandoned() && rx.slots() < width && self.after < HALF) {
                    return None;
                }
                self.after += 1;
                self.rest();
            }
            self.need -= 1;
        }
        let at = self.part * PHASES as f64;
        let (row, mix) = (at as usize, at.fract() as f32);
        let (a, b) = (&self.table[row], &self.table[row + 1]);
        for (out, past) in out.iter_mut().zip(&self.past) {
            *out = [0, 1].map(|ch| {
                let past = &past[ch][self.head..][..TAPS];
                let rows = a.iter().zip(b).zip(past);
                rows.map(|((a, b), x)| (a + (b - a) * mix) * x).sum()
            });
        }
        let to = to.clamp(-MOST, MOST);
        self.speed += (to - self.speed).clamp(-self.slew, self.slew);
        self.part += 1. + self.speed;
        self.need = self.part as usize;
        self.part -= self.need as f64;
        Some(self.need)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(speed: impl Fn(usize) -> f64, input: &[Frame]) -> (Vec<Frame>, usize) {
        let (mut tx, mut rx) = rtrb::RingBuffer::new(input.len());
        input.iter().for_each(|f| tx.push(*f).unwrap());
        drop(tx);
        let (mut steer, mut out, mut moved) = (Steer::new(1, Rate::FILE), vec![], 0);
        let mut frame = [[0.; 2]];
        while let Some(n) = steer.next(speed(out.len()), &mut rx, &mut frame) {
            moved += n;
            out.push(frame[0]);
        }
        (out, moved)
    }
    fn tone(n: usize, hz: f64) -> Vec<Frame> {
        let x = |i: usize| (std::f64::consts::TAU * hz * i as f64 / 48_000.).sin() as f32;
        (0..n).map(|i| [x(i), x(i + 12)]).collect()
    }

    #[test]
    fn frames_pass_untouched_until_it_is_asked_for() {
        let input = tone(5_000, 997.);
        let (out, moved) = run(|_| 0., &input);
        assert!(out == input && moved == 5_000);
        // The filter comes in without a step.
        let (out, _) = run(|n| if n < 1_000 { 0. } else { 1e-12 }, &input);
        assert_eq!(out.len(), input.len());
        let apart = out.iter().zip(&input).map(|(a, b)| (a[0] - b[0]).abs());
        assert!(apart.fold(0., f32::max) < 1e-5);
    }

    #[test]
    fn a_second_signal_stays_in_step() {
        let input = tone(9_000, 997.);
        let other = |i: usize| input[i].map(|x| x * -0.5);
        let queue = rtrb::RingBuffer::<Frame>::new(input.len() * 2);
        let ((mut tx, mut rx), mut steer) = (queue, Steer::new(2, Rate::FILE));
        let (mut sent, mut out) = (0, 0);
        let mut one = [[0.; 2]; 2];
        while out < 8_000 {
            while sent < input.len() && tx.buffer().capacity() - tx.slots() < 80 {
                tx.push(input[sent]).unwrap();
                tx.push(other(sent)).unwrap();
                sent += 1;
            }
            if sent < input.len() && sent.is_multiple_of(7) {
                // The writer is in the middle of a frame.
                while rx.slots() >= 2 {
                    let Some(_) = steer.next(0.002, &mut rx, &mut one) else {
                        break;
                    };
                    assert_eq!(one[1], one[0].map(|x| x * -0.5));
                    out += 1;
                }
                tx.push(input[sent]).unwrap();
                assert_eq!(steer.next(0.002, &mut rx, &mut one), None);
                tx.push(other(sent)).unwrap();
                sent += 1;
            }
            let speed = if out < 500 { 0. } else { 0.002 };
            if steer.next(speed, &mut rx, &mut one).is_some() {
                assert_eq!(one[1], one[0].map(|x| x * -0.5));
                out += 1;
            }
        }
        assert!(steer.on);
    }

    #[test]
    fn it_moves_on_by_the_speed_it_was_told_and_never_steps() {
        let input = tone(480_000, 997.);
        for speed in [0.003, -0.003, 0.02] {
            let (out, moved) = run(|n| if n < 100 { 0. } else { speed }, &input);
            assert!(moved.abs_diff(480_000) <= 2, "{moved}");
            let ratio = 480_000. / out.len() as f64;
            let told = 1. + speed.clamp(-MOST, MOST);
            assert!((ratio - told).abs() < MOST / 15., "{ratio} for {told}");
            // A tone of this pitch changes by at most so much from one frame to
            // the next.
            let most = (std::f64::consts::TAU * 997. * (1. + MOST) / 48_000.) as f32;
            let end = out.len() - 40;
            for w in out[..end].windows(2) {
                assert!((w[1][0] - w[0][0]).abs() < most * 1.0005);
            }
            // And keeps its level.
            let power = out[..end].iter().map(|f| f64::from(f[0]).powi(2));
            let level = (power.sum::<f64>() / end as f64 * 2.).sqrt();
            assert!((level - 1.).abs() < 1e-3, "{level}");
        }
    }
}
