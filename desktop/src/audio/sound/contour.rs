// SPDX-License-Identifier: GPL-3.0-or-later
//! A gain curve drawn over the spectrum: thirty-two points in each of two
//! curves, and a morph from one to the other.
use super::{
    kit::{choice, Ramp},
    spectral::{zeros, Frames},
    *,
};

/// Points of a curve, evenly spaced by pitch over the audible range.
pub const POINTS: usize = 32;
/// Where the points begin, after the settings for all of them.
pub const HEAD: usize = 7;
/// Points on one card of the page.
pub const EACH: usize = 8;
const LOW: f32 = -48.;

macro_rules! points {
    ($($set:literal)*) => { [$(points!(@ $set)),*] };
    (@ $set:literal) => {
        [
            lin(concat!($set, " Point 1"), LOW, 24., 0., Db),
            lin(concat!($set, " Point 2"), LOW, 24., 0., Db),
            lin(concat!($set, " Point 3"), LOW, 24., 0., Db),
            lin(concat!($set, " Point 4"), LOW, 24., 0., Db),
            lin(concat!($set, " Point 5"), LOW, 24., 0., Db),
            lin(concat!($set, " Point 6"), LOW, 24., 0., Db),
            lin(concat!($set, " Point 7"), LOW, 24., 0., Db),
            lin(concat!($set, " Point 8"), LOW, 24., 0., Db),
        ]
    };
}
pub(super) static SPECS: [Spec; HEAD + POINTS * 2] = {
    let all = points!["1" "2" "3" "4" "5" "6" "7" "8"];
    let mut out = [const { lin("Mix", 0., 1., 1., Percent) }; HEAD + POINTS * 2];
    out[1] = lin("Morph", 0., 1., 0., Percent);
    out[2] = lin("Smooth", 0., 1., 0.3, Percent);
    out[3] = lin("Tilt", -6., 6., 0., Db);
    out[4] = lin("Amount", 0., 2., 1., Percent);
    out[5] = lin("Output", -24., 24., 0., Db);
    out[6] = pick("Window", &["1024", "2048", "4096", "8192"], 1).fixed();
    let mut i = 0;
    while i < POINTS * 2 {
        let s = &all[i / EACH][i % EACH];
        out[HEAD + i] = lin(s.name, LOW, 24., 0., Db);
        i += 1;
    }
    out
};
pub(super) fn latency(p: &[f32], rate: Rate) -> usize {
    (1024 << choice(p[6]).min(3)) * rate.fold()
}
/// Frequency of a point.
pub fn place(i: usize) -> f32 {
    20. * 1000f32.xpowf(i as f32 / (POINTS - 1) as f32)
}
/// The point nearest to a frequency.
pub fn nearest(hz: f32) -> usize {
    let at = (hz.max(20.) / 20.).xln() / 1000f32.xln();
    ((at * (POINTS - 1) as f32).round() as usize).min(POINTS - 1)
}

/// The curve that is heard, ready to be read anywhere.
#[derive(Clone)]
pub struct Curve {
    /// Decibels at the points between the two curves, twice smoothed.
    db: [f32; POINTS],
    smooth: f32,
    tilt: f32,
}
impl Curve {
    pub fn new(p: &[f32]) -> Self {
        let one = |i: usize| {
            let (a, b) = (p[HEAD + i], p[HEAD + POINTS + i]);
            (a + (b - a) * p[1]) * p[4]
        };
        Self::of(std::array::from_fn(one), p)
    }
    /// One of the two on its own, as it was drawn.
    pub fn drawn(p: &[f32], which: usize) -> Self {
        Self::of(std::array::from_fn(|i| p[HEAD + which * POINTS + i]), p)
    }
    fn of(mut db: [f32; POINTS], p: &[f32]) -> Self {
        // A soft filter over the neighbours, wider the smoother.
        let wide = p[2] * p[2] * 4.;
        if wide > 0.01 {
            let plain = db;
            for (i, y) in db.iter_mut().enumerate() {
                let (mut sum, mut all) = (0f32, 0f32);
                for (k, x) in plain.iter().enumerate() {
                    let far = (k as f32 - i as f32) / wide;
                    let w = (-0.5 * far * far).xexp();
                    sum += x * w;
                    all += w;
                }
                *y = sum / all;
            }
        }
        Self {
            db,
            smooth: p[2],
            tilt: p[3],
        }
    }
    /// Gain in decibels at a frequency.
    pub fn at(&self, hz: f32) -> f32 {
        let hz = hz.clamp(20., 20_000.);
        let at = (hz / 20.).xln() / 1000f32.xln() * (POINTS - 1) as f32;
        let i = (at as usize).min(POINTS - 2);
        let t = at - i as f32;
        // From steps with short ramps to a curve without corners.
        let hard = ((t - 0.5) * 6. + 0.5).clamp(0., 1.);
        let soft = t * t * (3. - 2. * t);
        let share = (self.smooth * 4.).min(1.);
        let t = hard + (soft - hard) * share;
        let (a, b) = (self.db[i], self.db[i + 1]);
        a + (b - a) * t + self.tilt * (hz / 1000.).xlog2()
    }
}

pub(super) struct Contour {
    frames: Frames,
    re: Box<[f32]>,
    im: Box<[f32]>,
    mask: Box<[f32]>,
    /// What the mask was made from.
    made: Box<[f32]>,
    rate: Rate,
}
impl Contour {
    pub fn new(p: &[f32], rate: Rate) -> Self {
        let n = latency(p, rate);
        Self {
            frames: Frames::new(n, 4, 1, 1),
            re: zeros(n),
            im: zeros(n),
            mask: zeros(n / 2 + 1),
            made: vec![f32::NAN; p.len()].into(),
            rate,
        }
    }
    fn frame(&mut self, p: &[f32]) {
        self.frames.analyse(&mut self.re, &mut self.im);
        let n = self.re.len();
        if *self.made != *p {
            self.made.copy_from_slice(p);
            let curve = Curve::new(p);
            let bin = self.rate.f32() / n as f32;
            for (k, m) in self.mask.iter_mut().enumerate() {
                let db = curve.at(k as f32 * bin);
                // The bottom of the curve is silence.
                *m = if db <= LOW + 0.05 {
                    0.
                } else {
                    amp(db.min(48.))
                };
            }
        }
        for k in 0..n {
            let m = self.mask[k.min(n - k)];
            self.re[k] *= m;
            self.im[k] *= m;
        }
        self.frames.synthesize(0, &mut self.re, &mut self.im);
    }
}
impl Device for Contour {
    fn tick(&mut self, _: &[f32], _: &Tick) {}
    fn run(&mut self, p: &Ramp, buf: &mut [f32], _: &Cue) {
        for (i, f) in buf.chunks_exact_mut(2).enumerate() {
            let mut y = [[0f32; 2]];
            let full = self.frames.step([f[0], f[1]], &mut y);
            let gain = p.amp(5, i);
            f[0] = y[0][0] * gain;
            f[1] = y[0][1] * gain;
            if full {
                self.frame(p.to);
            }
        }
    }
}
