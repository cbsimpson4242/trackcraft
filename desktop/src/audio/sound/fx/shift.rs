// SPDX-License-Identifier: GPL-3.0-or-later
//! The second form of the frequency shifter: a shift in time with the song and
//! a delay on the way round.
use super::{deep::Form, *};

pub(in crate::audio::sound) const SYNC: usize = 5;
pub(in crate::audio::sound) const LOOP: usize = 7;
pub(in crate::audio::sound) const LOOP_SYNC: usize = 8;
/// Longest way round, in milliseconds.
pub(super) const LONGEST: f32 = 2000.;

/// The shift in hertz. In time with the song it turns once in so many beats, in
/// the direction that Shift has.
pub(in crate::audio::sound) fn hertz(p: &[f32], bpm: f64) -> f64 {
    let own = if p[SYNC] >= 0.5 {
        let hz = bpm / (60. * division(p[SYNC + 1]) as f64);
        if p[1] < 0. {
            -hz
        } else {
            hz
        }
    } else {
        p[1] as f64
    };
    own + p[2] as f64
}
/// The delay on the way round, in milliseconds.
pub(in crate::audio::sound) fn around(p: &[f32], bpm: f64) -> f32 {
    if p[LOOP_SYNC] < 0.5 {
        return p[LOOP];
    }
    let mut ms = (division(p[LOOP_SYNC + 1]) as f64 * 60_000. / bpm.max(1.)) as f32;
    while ms > LONGEST {
        ms /= 2.;
    }
    ms
}

pub(super) struct Shift {
    nets: Box<[Hilbert; 2]>,
    line: Delay,
    phase: [f64; 2],
    step: [f64; 2],
    late: f32,
    target: f32,
    fresh: bool,
}
impl Shift {
    pub fn new(rate: Rate) -> Self {
        Self {
            nets: Box::new([Hilbert::new(rate); 2]),
            line: Delay::new((LONGEST * rate.f32() / 1000.) as usize + 8),
            phase: [0.; 2],
            step: [0.; 2],
            late: 0.,
            target: 0.,
            fresh: true,
        }
    }
}
impl Form for Shift {
    fn wanted(&self, p: &[f32]) -> usize {
        (p[SYNC] >= 0.5 || p[LOOP] > 0. || p[LOOP_SYNC] >= 0.5) as usize
    }
    fn lead(&self) -> f32 {
        0.
    }
    fn begin(&mut self, _: usize) {
        self.nets.iter_mut().for_each(Hilbert::clear);
        self.line.data.fill([0.; 2]);
        self.fresh = true;
    }
    fn tick(&mut self, p: &[f32], t: &Tick) {
        let rate = t.rate.f64();
        let shift = hertz(p, t.bpm) / rate;
        self.step = [shift, shift * (1. - 2. * p[4] as f64)];
        if p[SYNC] >= 0.5 {
            // The turns stand at the same places of the song every time.
            let at = t.frame as f64 + t.origin;
            self.phase = self.step.map(|s| (at * s).rem_euclid(1.));
        } else if t.snap || self.fresh {
            self.phase = self.step.map(|s| (t.frame as f64 * s).rem_euclid(1.));
        }
        self.target = around(p, t.bpm) * t.rate.f32() / 1000.;
    }
    fn run(&mut self, p: &Ramp, buf: &mut [f32], _: u8) {
        for (i, f) in buf.chunks_exact_mut(2).enumerate() {
            let rate = if self.fresh { 1. } else { pole(p.rate, 80.) };
            self.fresh = false;
            glide(&mut self.late, self.target, rate);
            let back = p.get(3, i);
            for (ch, y) in f.iter_mut().enumerate() {
                let round = self.line.near(self.late, ch) * back;
                let [re, im] = self.nets[ch].run((*y + round).clamp(-RAIL, RAIL));
                let (sin, cos) = (TAU * self.phase[ch] as f32).xsin_cos();
                *y = re * cos - im * sin;
                self.phase[ch] = (self.phase[ch] + self.step[ch]).rem_euclid(1.);
            }
            self.line.write([f[0], f[1]]);
        }
    }
}
