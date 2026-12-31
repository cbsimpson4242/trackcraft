// SPDX-License-Identifier: GPL-3.0-or-later
//! Finds the pitch of a single voice.
//!
//! The windowed signal is compared with itself at every distance through its
//! power spectrum, and the result divided by what the window alone gives.
//! Every harmonic lines up again after one period of the fundamental, so the
//! first distance where the signal matches itself nearly as well as it ever
//! does is the period, however weak the fundamental is beside its overtones.
//! That distance is then measured over as many periods as the window holds,
//! which divides what is left of the error by their number.
use super::{
    fft::{hann, Fft},
    tap::Tap,
};

/// What was heard: hertz, and how much of it repeats, up to one.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pitch {
    pub hz: f32,
    pub sure: f32,
}

pub struct Finder {
    rate: Rate,
    n: usize,
    fft: Fft,
    window: Box<[f32]>,
    x: Box<[f32]>,
    re: Box<[f32]>,
    im: Box<[f32]>,
}
/// The window compared with itself, `t` windows apart.
fn overlap(t: f64) -> f64 {
    let a = std::f64::consts::TAU * t;
    (1. - t) * (2. / 3. + a.xcos() / 3.) + a.xsin() / std::f64::consts::TAU
}
/// Where a parabola through three values has its top, and how high it is.
fn crest(a: f64, b: f64, c: f64) -> (f64, f64) {
    let bend = a - 2. * b + c;
    if bend >= -1e-15 {
        return (0., b);
    }
    let at = (0.5 * (a - c) / bend).clamp(-1., 1.);
    (at, b - 0.25 * (a - c) * at)
}
impl Finder {
    /// Looks at `n` frames at a time and hears pitches with two periods in
    /// them.
    pub fn new(n: usize, rate: Rate) -> Self {
        let zeros = |n: usize| vec![0f32; n].into_boxed_slice();
        Self {
            rate,
            n,
            fft: Fft::new(n * 2),
            window: hann(n).into(),
            x: zeros(n),
            re: zeros(n * 2),
            im: zeros(n * 2),
        }
    }
    pub fn len(&self) -> usize {
        self.n
    }
    /// How well the signal matches itself `lag` frames on.
    fn alike(&self, lag: usize, whole: f64) -> f64 {
        if lag + 2 > self.n {
            return 0.;
        }
        let pairs = self.x.iter().zip(&self.x[lag..]);
        let sum: f64 = pairs.map(|(a, b)| *a as f64 * *b as f64).sum();
        sum / whole / overlap(lag as f64 / self.n as f64) * overlap(0.)
    }
    /// The pitch of the frames `x(0)` to `x(n - 1)` between two limits in
    /// hertz. None in silence, and where nothing repeats. Allocates nothing.
    pub fn find(&mut self, x: impl Fn(usize) -> f32, low: f32, high: f32) -> Option<Pitch> {
        let (n, rate) = (self.n, self.rate.f32());
        let (mut mean, mut weight) = (0f64, 0f64);
        for (i, w) in self.window.iter().enumerate() {
            let v = x(i);
            self.x[i] = v;
            mean += (v * w) as f64;
            weight += *w as f64;
        }
        let mean = (mean / weight) as f32;
        let mut whole = 0f64;
        for (v, w) in self.x.iter_mut().zip(&self.window) {
            *v = (*v - mean) * w;
            whole += (*v as f64).powi(2);
        }
        // Eighty decibels below full scale.
        if !whole.is_finite() || whole < n as f64 * 2e-9 {
            return None;
        }
        self.re[..n].copy_from_slice(&self.x);
        self.re[n..].fill(0.);
        self.im.fill(0.);
        self.fft.run(&mut self.re, &mut self.im);
        for (re, im) in self.re.iter_mut().zip(self.im.iter_mut()) {
            (*re, *im) = (*re * *re + *im * *im, 0.);
        }
        self.fft.back(&mut self.re, &mut self.im);
        let scale = overlap(0.) / self.re[0].max(1e-30) as f64;
        let value = |lag: usize| self.re[lag] as f64 * scale / overlap(lag as f64 / n as f64);
        // The first hill is the signal beside itself. It ends below zero.
        let last = ((rate / low.max(1.)).ceil() as usize + 1).min(n / 2);
        let begin = (1..last).find(|&i| value(i) < 0.)?;
        let from = begin.max((rate / high.max(1.)).floor() as usize);
        let hills = |from: usize| {
            (from.max(2)..last).filter_map(|i| {
                let (a, b, c) = (value(i - 1), value(i), value(i + 1));
                (b > a && b >= c).then(|| (i, crest(a, b, c)))
            })
        };
        let best = hills(from).map(|h| h.1 .1).fold(0f64, f64::max);
        if best < 0.3 {
            return None;
        }
        let (lag, (at, _)) = hills(from).find(|h| h.1 .1 >= best * 0.9)?;
        let mut period = lag as f64 + at;
        // Over two periods, then four, and so on.
        let mut count = 1;
        loop {
            let next = (count * 2).min((n as f64 * 0.5 / period) as usize);
            if next <= count {
                break;
            }
            let mut middle = (period * next as f64).round() as usize;
            let mut near = [-1i64, 0, 1].map(|d| self.alike((middle as i64 + d) as usize, whole));
            for _ in 0..3 {
                if near[0] > near[1] {
                    middle -= 1;
                    near = [self.alike(middle - 1, whole), near[0], near[1]];
                } else if near[2] > near[1] {
                    middle += 1;
                    near = [near[1], near[2], self.alike(middle + 1, whole)];
                } else {
                    break;
                }
            }
            let (at, high) = crest(near[0], near[1], near[2]);
            // What no longer repeats so far on would only mislead.
            if high < best * 0.7 || near[1] < near[0].max(near[2]) {
                break;
            }
            period = (middle as f64 + at) / next as f64;
            count = next;
        }
        Some(Pitch {
            hz: (self.rate.f64() / period) as f32,
            sure: best.min(1.) as f32,
        })
    }
}

/// A pitch as a note: its key, and how many cents it is off.
pub fn note(hz: f32, reference: f32) -> (i32, f32) {
    let at = 69. + 12. * (hz.max(1.) / reference).xlog2();
    let key = at.round();
    (key as i32, (at - key) * 100.)
}

/// What the tuner's page shows. It listens to the device's tap, where the
/// screen is drawn, so tuning costs the audio thread nothing.
pub struct Reading {
    fast: Finder,
    slow: Finder,
    frames: Vec<[f32; 4]>,
    seen: u64,
    /// The last pitches, for a needle that does not tremble.
    recent: [f32; 3],
    count: usize,
    /// Nothing while there is nothing to tune.
    pub now: Option<Heard>,
    /// Seconds since a pitch was heard.
    pub since: f32,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heard {
    pub hz: f32,
    pub key: i32,
    pub cents: f32,
    /// Where the wave stands against the note it should be, in turns. It
    /// stands still when the pitch is right, for the strobe.
    pub phase: f32,
}
impl Reading {
    /// For a tap that sees frames at this rate.
    pub fn new(rate: Rate) -> Self {
        let long = 16384 * rate.fold();
        Self {
            fast: Finder::new(long / 2, rate),
            slow: Finder::new(long, rate),
            frames: vec![[0.; 4]; long],
            seen: 0,
            recent: [0.; 3],
            count: 0,
            now: None,
            since: 0.,
        }
    }
    /// Take what is new. `p` are the tuner's parameters.
    pub fn update(&mut self, tap: &Tap, p: &[f32], seconds: f32) {
        self.since += seconds;
        let head = tap.count();
        let long = self.slow.len();
        if head < self.seen + long as u64 / 16 {
            if self.since > 0.6 {
                (self.now, self.count) = (None, 0);
            }
            return;
        }
        if !tap.read(&mut self.frames) {
            // Not enough yet for the long look. A short one may do.
            let short = &mut self.frames[long / 2..];
            if !tap.read(short) {
                return;
            }
        }
        self.seen = head;
        let steady = p[3] >= 0.5;
        let known = head >= long as u64;
        let finder = if steady && known {
            &mut self.slow
        } else {
            &mut self.fast
        };
        let skip = self.frames.len() - finder.len();
        let frames = &self.frames[skip..];
        let side = p[2].round() as usize;
        let pick = |i: usize| match side {
            0 => (frames[i][0] + frames[i][1]) * 0.5,
            n => frames[i][(n - 1).min(1)],
        };
        let Some(found) = finder.find(pick, p[4], 5000.).filter(|f| f.sure > 0.8) else {
            if self.since > 0.6 {
                (self.now, self.count) = (None, 0);
            }
            return;
        };
        // A new note is shown at once, the same one settles.
        let last = self.recent[self.count.saturating_sub(1) % 3];
        if self.count > 0 && (found.hz / last).xlog2().abs() > 0.04 {
            self.count = 0;
        }
        self.recent[self.count % 3] = found.hz;
        self.count += 1;
        let known = self.count.min(3);
        let hz = self.recent[..known].iter().sum::<f32>() / known as f32;
        let (key, cents) = note(hz, p[0]);
        // The part of the last few periods that beats with the right note.
        let right = p[0] as f64 * ((key - 69) as f64 / 12.).xexp2();
        let (mut re, mut im) = (0f64, 0f64);
        let all = long / 4;
        let from = frames.len() - all;
        for i in 0..all {
            let n = head as f64 - (all - i) as f64;
            let a = std::f64::consts::TAU * (n * right / self.slow.rate.f64()).fract();
            let w = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / all as f64).xcos();
            let v = pick(from + i) as f64 * w;
            re += v * a.xcos();
            im += v * a.xsin();
        }
        let phase = (im.xatan2(re) / std::f64::consts::TAU).rem_euclid(1.) as f32;
        self.now = Some(Heard {
            hz,
            key,
            cents,
            phase,
        });
        self.since = 0.;
    }
}

use super::{
    kit::{on, Ramp},
    *,
};
pub(super) const TUNER: &[Spec] = &[
    lin("Reference", 400., 480., 440., Steps(&TENTH)),
    lin("Mute", 0., 1., 0., Switch),
    pick("Listen to", &["Both", "Left", "Right"], 0),
    pick("Response", &["Fast", "Steady"], 1),
    log("Lowest", 24., 500., 25., Hz),
];
const TENTH: Grid = Grid {
    coarse: 1.,
    fine: 0.1,
    digits: 1,
    suffix: "Hz",
};
/// Passes its signal on, or mutes it. The rest happens on the page.
pub(super) struct Tuner {
    open: f32,
    fresh: bool,
}
impl Tuner {
    pub fn new() -> Self {
        Self {
            open: 1.,
            fresh: true,
        }
    }
}
impl Device for Tuner {
    fn tick(&mut self, _: &[f32], _: &Tick) {}
    fn run(&mut self, p: &Ramp, buf: &mut [f32], _: &Cue) {
        let aim = f32::from(!on(p.to[1]));
        let fade = if self.fresh { 1. } else { pole(p.rate, 5.) };
        self.fresh = false;
        for f in buf.chunks_exact_mut(2) {
            self.open += (aim - self.open) * fade;
            if (aim - self.open).abs() < 1e-5 {
                self.open = aim;
            }
            f[0] *= self.open;
            f[1] *= self.open;
        }
    }
}
