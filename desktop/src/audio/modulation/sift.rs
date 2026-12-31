// SPDX-License-Identifier: GPL-3.0-or-later
//! What a follower hears of a sound: only what lies between two cutoffs.
use crate::audio::exact::Exact;
use crate::session::rate::Rate;
use std::f32::consts::{PI, SQRT_2};

/// Two poles without a peak, which stay calm however their cutoff moves.
#[derive(Clone, Copy, Debug, Default)]
struct Cut {
    hz: f32,
    a: [f32; 3],
    s: [[f32; 2]; 2],
}
impl Cut {
    fn tune(&mut self, hz: f32, rate: Rate) {
        if self.hz != hz {
            self.hz = hz;
            let rate = rate.f32();
            let g = (PI * hz.min(0.49 * rate) / rate).xtan();
            let a = 1. / (1. + g * (g + SQRT_2));
            self.a = [a, g * a, g * g * a];
        }
    }
    /// What lies below the cutoff and what lies above.
    fn next(&mut self, side: usize, x: f32) -> [f32; 2] {
        let s = &mut self.s[side];
        let v = x - s[1];
        let band = self.a[0] * s[0] + self.a[1] * v;
        let low = s[1] + self.a[1] * s[0] + self.a[2] * v;
        *s = [2. * band - s[0], 2. * low - s[1]];
        [low, x - SQRT_2 * band - low]
    }
    fn settle(&mut self) {
        let small = |x: &&mut f32| x.abs() < 1e-15;
        self.s
            .iter_mut()
            .flatten()
            .filter(small)
            .for_each(|x| *x = 0.);
    }
}
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Sift {
    low: Cut,
    high: Cut,
}
impl Sift {
    /// Whether settings between these ends leave the sound alone.
    pub fn idle([low, high]: [f32; 2]) -> bool {
        low <= 20. && high >= 20_000.
    }
    /// The size of what is left on the louder side, for each frame.
    pub fn run(&mut self, ([low, high], rate): ([f32; 2], Rate), sound: &[[f32; 2]], out: &mut [f32]) {
        self.low.tune(low, rate);
        self.high.tune(high, rate);
        for (y, x) in out.iter_mut().zip(sound) {
            let side = |i: usize| {
                let mut v = x[i];
                if low > 20. {
                    v = self.low.next(i, v)[1];
                }
                if high < 20_000. {
                    v = self.high.next(i, v)[0];
                }
                v.abs()
            };
            let [a, b] = [0, 1].map(side);
            *y = a.max(b);
        }
        self.low.settle();
        self.high.settle();
    }
}
