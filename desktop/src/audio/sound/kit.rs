// SPDX-License-Identifier: GPL-3.0-or-later
//! Parts shared by the rack's devices: delays, filters that follow their
//! analogue models up to the end of the band, oversampling and small helpers.
//! Whatever needs memory takes it in `new`.
use super::*;
use std::f64::consts::PI;
use trackcraft_native::glide::rounded;

/// The values of a device's parameters across one tick.
pub(super) struct Ramp<'a> {
    pub from: &'a [f32],
    pub to: &'a [f32],
    /// Position of the first frame within the tick.
    pub at: usize,
    pub rate: Rate,
}
impl Ramp<'_> {
    /// Parameter `p` as frame `i` of this call ends.
    pub fn get(&self, p: usize, i: usize) -> f32 {
        let (a, b) = (self.from[p], self.to[p]);
        a + (b - a) * ((self.at + i + 1) as f32 / TICK as f32)
    }
    /// A decibel parameter as a gain.
    pub fn amp(&self, p: usize, i: usize) -> f32 {
        let (a, b) = (self.from[p], self.to[p]);
        if a == b {
            amp(b)
        } else {
            amp(self.get(p, i))
        }
    }
}

/// Round up to whole ticks, so every device starts its ticks where the
/// timeline does whatever comes before it.
pub(super) const fn whole(frames: usize) -> usize {
    frames.div_ceil(TICK) * TICK
}
/// Position of a choice parameter.
pub(super) fn choice(v: f32) -> usize {
    v.max(0.).round() as usize
}
pub(super) fn on(v: f32) -> bool {
    v >= 0.5
}
/// Coefficient of a one-pole follower that covers 63 percent in `ms`.
pub(super) fn pole64(rate: Rate, ms: f64) -> f64 {
    1. - (-1000. / (ms.max(1e-3) * rate.f64())).xexp()
}

/// Fixed delay for interleaved stereo. Of no length it does nothing.
#[derive(Default)]
pub(in crate::audio) struct Wait {
    data: Box<[f32]>,
    at: usize,
    turn: Option<Turn>,
}
/// Where what comes out does not follow what came before.
#[derive(Clone, Copy)]
enum Turn {
    /// It ends with the next block, of which so many frames have gone by.
    Out(usize),
    /// It begins after so many frames, of which some more have gone by.
    In { hold: usize, gone: usize },
}
/// Frames that a beginning takes. As an end takes one block, this is one as
/// well, at every rate.
const TURN: usize = 256;
impl Wait {
    pub fn new(frames: usize) -> Self {
        Self {
            data: vec![0.; frames * 2].into(),
            at: 0,
            turn: None,
        }
    }
    pub fn frames(&self) -> usize {
        self.data.len() / 2
    }
    /// Whether the sound leaps where this one takes the place of `old`, while
    /// `more` frames are run that nobody hears.
    pub fn leaps(&self, old: &Self, more: usize) -> bool {
        self.frames() != old.frames() + more
    }
    /// The next block is the last one before the sound leaps.
    pub fn finish(&mut self) {
        self.turn = Some(Turn::Out(0));
    }
    /// Go on with what is under way in another one, whatever its length. Of
    /// what comes out, the first `more` frames are not heard. Where the sound
    /// leaps it begins softly.
    pub fn adopt(&mut self, old: &mut Self, more: usize) {
        let leaps = self.leaps(old, more);
        if self.frames() == old.frames() {
            std::mem::swap(&mut self.data, &mut old.data);
            self.at = old.at;
            self.turn = old.turn.filter(|t| matches!(t, Turn::In { .. }));
        } else {
            let (new, len) = (self.data.len(), old.data.len());
            let kept = new.min(len);
            for i in 0..kept {
                self.data[new - kept + i] = old.data[(old.at + len - kept + i) % len];
            }
            self.at = 0;
        }
        if leaps {
            // There is nothing for the frames that a longer one has more.
            let hold = more.max(self.frames().saturating_sub(old.frames()));
            self.turn = Some(Turn::In { hold, gone: 0 });
        }
    }
    /// Nothing comes out for so many frames, and then it begins softly.
    pub fn begin(&mut self, hold: usize) {
        self.turn = Some(Turn::In { hold, gone: 0 });
    }
    pub fn run(&mut self, buf: &mut [f32]) {
        self.pass(buf);
        let frames = buf.len() / 2;
        let frame = buf.chunks_exact_mut(2).enumerate();
        match &mut self.turn {
            None => {}
            Some(Turn::Out(gone)) => {
                for (i, f) in frame {
                    let past = (*gone + i + 1).min(TURN);
                    let gain = 1. - rounded(past as f32 / TURN as f32);
                    f.iter_mut().for_each(|x| *x *= gain);
                }
                *gone += frames;
            }
            Some(Turn::In { hold, gone }) => {
                for (i, f) in frame {
                    let past = (*gone + i + 1).saturating_sub(*hold).min(TURN);
                    let gain = rounded(past as f32 / TURN as f32);
                    f.iter_mut().for_each(|x| *x *= gain);
                }
                *gone += frames;
                if *gone >= *hold + TURN {
                    self.turn = None;
                }
            }
        }
    }
    fn pass(&mut self, buf: &mut [f32]) {
        let len = self.data.len();
        if len == 0 {
            return;
        }
        for x in buf {
            std::mem::swap(x, &mut self.data[self.at]);
            self.at += 1;
            if self.at == len {
                self.at = 0;
            }
        }
    }
}

/// Stereo recording of the recent past, read at any distance.
pub(super) struct Tape {
    data: Box<[[f32; 2]]>,
    mask: usize,
    at: usize,
}
impl Tape {
    /// Can be read up to `frames` back.
    pub fn new(frames: usize) -> Self {
        let n = (frames + 8).next_power_of_two();
        Self {
            data: vec![[0.; 2]; n].into(),
            mask: n - 1,
            at: 0,
        }
    }
    pub fn clear(&mut self) {
        self.data.fill([0.; 2]);
    }
    pub fn longest(&self) -> f32 {
        self.mask as f32 - 4.
    }
    pub fn write(&mut self, x: [f32; 2]) {
        self.data[self.at & self.mask] = x.map(|x| flush(x.clamp(-RAIL, RAIL)));
        self.at = self.at.wrapping_add(1);
    }
    /// Add to the frames that were written last.
    pub fn add(&mut self, x: &[f32]) {
        let n = x.len() / 2;
        for (i, x) in x.chunks_exact(2).enumerate() {
            let y = &mut self.data[self.at.wrapping_sub(n - i) & self.mask];
            for ch in 0..2 {
                y[ch] = flush((y[ch] + x[ch]).clamp(-RAIL, RAIL));
            }
        }
    }
    /// The frame written `n` writes ago; 1 is the latest.
    #[inline]
    pub fn past(&self, n: usize) -> [f32; 2] {
        self.data[self.at.wrapping_sub(n) & self.mask]
    }
    /// Before this frame's write: channel `ch` exactly `d` frames ago, from
    /// two up. Whole distances are exact, others use a six point polynomial
    /// that keeps treble through many passes.
    #[inline]
    pub fn read(&self, d: f32, ch: usize) -> f32 {
        let d = d.clamp(3., self.longest());
        let n = d as usize;
        self.point(n, d - n as f32, ch)
    }
    /// As `read`, for distances too long for a single float.
    #[inline]
    pub fn far(&self, d: f64, ch: usize) -> f32 {
        let d = d.clamp(3., self.longest() as f64);
        let n = d as usize;
        self.point(n, (d - n as f64) as f32, ch)
    }
    /// The same after `behind` more writes, to the bit.
    #[inline]
    pub fn behind(&self, d: f64, behind: usize, ch: usize) -> f32 {
        let d = d.clamp(3., self.longest() as f64 - behind as f64);
        let n = d as usize;
        self.point(n + behind, (d - n as f64) as f32, ch)
    }
    #[inline]
    fn point(&self, n: usize, t: f32, ch: usize) -> f32 {
        let y = |k: usize| self.past(n + k - 2)[ch];
        if t == 0. {
            return y(2);
        }
        lagrange([y(0), y(1), y(2), y(3), y(4), y(5)], t)
    }
}
/// Six point Lagrange interpolation between the third and fourth value.
#[inline]
pub(super) fn lagrange(y: [f32; 6], t: f32) -> f32 {
    let [a, b, c, d, e, f] = [t + 2., t + 1., t, t - 1., t - 2., t - 3.];
    let (ab, cd, ef) = (a * b, c * d, e * f);
    y[0] * (b * cd * ef) * (-1. / 120.)
        + y[1] * (a * cd * ef) * (1. / 24.)
        + y[2] * (ab * d * ef) * (-1. / 12.)
        + y[3] * (ab * c * ef) * (1. / 12.)
        + y[4] * (ab * cd * f) * (-1. / 24.)
        + y[5] * (ab * cd * e) * (1. / 120.)
}

/// Squared magnitude of an analogue model, by frequency over its own.
type Model<'a> = &'a dyn Fn(f64) -> f64;
/// Which of a section's gains a fit may move.
#[derive(Clone, Copy, PartialEq)]
enum Free {
    /// The high and middle outputs.
    Two,
    /// The high output alone: a high-pass must keep both zeros at nothing.
    High,
    /// None: the notch must stay at its frequency.
    Notch,
}

/// Second order section as a trapezoidal state variable filter. Its
/// coefficients may change at any time without instability. They start from the
/// bilinear transform and are then fitted to the magnitude of the analogue
/// model over the audible band, which leaves nothing of its cramped treble.
#[derive(Clone, Copy, Default)]
pub(super) struct Cell {
    /// Tuning and damping of the poles.
    g: f64,
    k: f64,
    /// Gains of the high, middle and low outputs.
    mix: [f64; 3],
    /// Coefficients wanted, and for each channel those in use, on their way
    /// there over the length of a tick.
    aim: [f64; 6],
    now: [[f64; 6]; 2],
    left: [u8; 2],
    ready: bool,
    state: [[f64; 2]; 2],
}
impl Cell {
    fn set(&mut self, g: f64, k: f64, mix: [f64; 3]) {
        (self.g, self.k, self.mix) = (g, k, mix);
        let [h, b, l] = mix;
        let a = 1. / (1. + g * (g + k));
        self.aim = [a, g * a, g * g * a, h, b - k * h, l - h];
        if self.ready {
            self.left = [TICK as u8; 2];
        } else {
            self.now = [self.aim; 2];
            self.ready = true;
        }
    }
    fn tuned(rate: Rate, hz: f64) -> f64 {
        2. * PI * hz / rate.f64()
    }
    /// Fit the section to a model by damped least squares on the error in
    /// decibels. `pole` is where the analogue poles lie, `k` their damping and
    /// `mix` their gains there. Cheap enough to follow modulation.
    fn fit(
        &mut self,
        rate: Rate,
        (hz, pole): (f64, f64),
        k: f64,
        mix: [f64; 3],
        free: Free,
        model: Model,
    ) {
        const SIDES: [f64; 13] = [
            0.02, 0.1, 0.3, 0.5, 0.7, 0.85, 0.94, 1., 1.06, 1.18, 1.4, 2., 4.,
        ];
        const N: usize = SIDES.len() + 7;
        const DB: f64 = 4.342944819032518;
        let (w, top) = (Self::tuned(rate, hz), Self::tuned(rate, 20_300.));
        let mut points = [(0f64, 0f64); N];
        for (i, p) in points.iter_mut().enumerate() {
            let x = match SIDES.get(i) {
                Some(r) => (w * r).min(top),
                None => {
                    // From the last of those, or the middle, to the top.
                    let from = (w * 5.).min(top * 0.4);
                    from * (top / from).xpowf((i - SIDES.len()) as f64 / 6.)
                }
            };
            // Far down a skirt the depth no longer matters.
            *p = ((x / 2.).xtan().powi(2), DB * model(x / w).max(1e-6).xln());
        }
        let zero = (w / 2.).xtan().powi(2);
        let [h, b, l] = mix;
        let start = (Self::tuned(rate, pole).min(2.75) / 2.).xtan().powi(2);
        // Logarithms of tuning, damping, high and middle gain.
        let end = model(PI / w).sqrt().max(1e-6);
        let h0 = if h > 0. { h } else { end };
        let mut at = [start, k * k, h0, b.max(0.05)].map(f64::xln);
        let count = match free {
            Free::Two => 4,
            Free::High => 3,
            Free::Notch => 2,
        };
        // Squared error, normal matrix and gradient. The error at each point is
        // written down without sums, and read again with them: the logarithms
        // take most of the time.
        let look = |at: &[f64; 4], off: &mut [f64; N], sums: Option<&mut [[f64; 5]; 4]>| {
            let [g, k2, mut h, mut b] = at.map(f64::xexp);
            match free {
                Free::Two => {}
                Free::High => b = 0.,
                Free::Notch => (h, b) = (l * g / zero, 0.),
            }
            let mut error = 0.;
            let mut sums = sums;
            for ((t, want), e) in points.into_iter().zip(off) {
                let (z, y) = (l * g - h * t, b * b * g * t);
                let (n, d) = (z * z + y, (g - t).powi(2) + k2 * g * t);
                if sums.is_none() {
                    *e = DB * ((n + 1e-6 * d) / d).xln() - want;
                    error += *e * *e;
                }
                if let Some(m) = sums.as_deref_mut() {
                    let (n, d) = (DB / (n + 1e-6 * d), DB / d);
                    let tie = if free == Free::Notch {
                        -2. * z * h * t
                    } else {
                        0.
                    };
                    let slope = [
                        (2. * z * l * g + y + tie) * n - (2. * (g - t) * g + k2 * g * t) * d,
                        -k2 * g * t * d,
                        -2. * z * h * t * n,
                        2. * y * n,
                    ];
                    for i in 0..count {
                        for j in 0..count {
                            m[i][j] += slope[i] * slope[j];
                        }
                        m[i][4] -= slope[i] * *e;
                    }
                }
            }
            error
        };
        let mut damp = 1e-2;
        let mut off = [0f64; N];
        let mut best = look(&at, &mut off, None);
        for _ in 0..40 {
            let mut m = [[0f64; 5]; 4];
            look(&at, &mut off, Some(&mut m));
            let mut improved = 0.;
            for _ in 0..6 {
                let mut a = m;
                for (i, row) in a.iter_mut().enumerate().take(count) {
                    row[i] = row[i] * (1. + damp) + 1e-9;
                }
                for i in 0..count {
                    let row = a[i];
                    for (j, other) in a.iter_mut().enumerate().take(count) {
                        if j != i {
                            let f = other[i] / row[i];
                            other.iter_mut().zip(row).for_each(|(x, y)| *x -= f * y);
                        }
                    }
                }
                let mut next = at;
                for i in 0..count {
                    next[i] = (next[i] + (a[i][4] / a[i][i]).clamp(-1.5, 1.5)).clamp(-30., 12.);
                }
                let mut far = [0f64; N];
                let error = look(&next, &mut far, None);
                if error < best {
                    (improved, best, at, off) = (best - error, error, next, far);
                    damp *= 0.2;
                    break;
                }
                damp *= 8.;
            }
            if improved < 1e-6 + best * 1e-4 || best < 1e-5 {
                break;
            }
        }
        let [g, k2, h, b] = at.map(f64::xexp);
        let mix = match free {
            Free::Two => [h, b, l],
            Free::High => [h, 0., l],
            Free::Notch => [l * g / zero, 0., l],
        };
        self.set(g.sqrt(), k2.sqrt(), mix);
    }
    pub fn bell(&mut self, rate: Rate, hz: f64, db: f64, q: f64) {
        let a = 10f64.xpowf(db / 40.);
        let model = |x: f64| {
            let c = (1. - x * x).powi(2);
            (c + (x * a / q).powi(2)) / (c + (x / (a * q)).powi(2))
        };
        self.fit(rate, (hz, hz), 1. / (a * q), [1., a / q, 1.], Free::Two, &model);
    }
    pub fn shelf(&mut self, rate: Rate, high: bool, hz: f64, db: f64, q: f64) {
        let a = 10f64.xpowf(db / 40.);
        let model = |x: f64| {
            // The high shelf is the low one read backwards.
            let x2 = x * x;
            let mid = a * x2 / (q * q);
            let (n, d) = if high {
                ((1. - a * x2).powi(2) + mid, (a - x2).powi(2) + mid)
            } else {
                ((a - x2).powi(2) + mid, (1. - a * x2).powi(2) + mid)
            };
            a * a * n / d
        };
        let (pole, ends) = if high {
            (hz * a.sqrt(), [a * a, a / q, 1.])
        } else {
            (hz / a.sqrt(), [1., a / q, a * a])
        };
        self.fit(rate, (hz, pole), 1. / q, ends, Free::Two, &model);
    }
    /// Shelf of the first order, half its height in decibels at `hz`.
    pub fn gentle(&mut self, rate: Rate, high: bool, hz: f64, db: f64) {
        let a = 10f64.xpowf(db / 40.);
        let gain = a * a;
        if high {
            let model = |x: f64| (1. + gain * x * x) / (1. + x * x / gain);
            let mix = [gain, gain + 1., 1.];
            self.fit(rate, (hz, hz * a), 2., mix, Free::Two, &model);
        } else {
            let g = (PI * hz / a / rate.f64()).xtan();
            self.set(g, 2., [1., 1. + gain, gain]);
        }
    }
    /// Everything over `hz` up by as much as what is under it goes down, half
    /// of the way within an octave or so.
    pub fn tilt(&mut self, rate: Rate, hz: f64, db: f64) {
        let ready = self.ready;
        self.gentle(rate, true, hz, db * 2.);
        let down = 10f64.xpowf(-db / 20.);
        self.ready = ready;
        self.set(self.g, self.k, self.mix.map(|m| m * down));
    }
    /// One second order section of a cut filter.
    pub fn cut(&mut self, rate: Rate, high: bool, hz: f64, q: f64) {
        let model = |x: f64| {
            let d = (1. - x * x).powi(2) + (x / q).powi(2);
            let n = if high { x.powi(4) } else { 1. };
            n / d
        };
        if high {
            self.fit(rate, (hz, hz), 1. / q, [1., 0., 0.], Free::High, &model);
        } else {
            self.fit(rate, (hz, hz), 1. / q, [0., 0., 1.], Free::Two, &model);
        }
    }
    pub fn notch(&mut self, rate: Rate, hz: f64, q: f64) {
        let model = |x: f64| {
            let c = (1. - x * x).powi(2);
            c / (c + (x / q).powi(2))
        };
        self.fit(rate, (hz, hz), 1. / q, [1., 0., 1.], Free::Notch, &model);
    }
    pub fn band(&mut self, rate: Rate, hz: f64, q: f64) {
        let model = |x: f64| {
            let b = (x / q).powi(2);
            b / ((1. - x * x).powi(2) + b)
        };
        self.fit(rate, (hz, hz), 1. / q, [0., 1. / q, 0.], Free::Two, &model);
    }
    /// A cut filter of the first order. The spare pole and zero go to the fit.
    pub fn slope(&mut self, rate: Rate, high: bool, hz: f64) {
        let model = |x: f64| {
            let n = if high { x * x } else { 1. };
            n / (1. + x * x)
        };
        let mix = if high { [1., 1., 0.] } else { [0., 1., 1.] };
        self.fit(rate, (hz, hz), 2., mix, Free::Two, &model);
    }
    /// Second order allpass with the phase of two stacked cuts.
    pub fn turn(&mut self, rate: Rate, hz: f64, q: f64) {
        let g = (PI * hz / rate.f64()).xtan();
        self.set(g, 1. / q, [1., -1. / q, 1.]);
    }
    /// Allpass with the phase of two stacked cuts of the first order.
    pub fn turn_once(&mut self, rate: Rate, hz: f64) {
        let g = (PI * hz / rate.f64()).xtan();
        self.set(g, 2., [-1., 0., 1.]);
    }
    /// Low, high, band or notch by number, plain and cheap to move.
    pub fn pass(&mut self, rate: Rate, kind: usize, hz: f64, q: f64) {
        let g = (PI * hz / rate.f64()).xtan();
        let mix = match kind {
            0 => [0., 0., 1.],
            1 => [1., 0., 0.],
            2 => [0., 1. / q, 0.],
            _ => [1., 0., 1.],
        };
        self.set(g, 1. / q, mix);
    }
    /// Resonator with a gain of one at its centre, however sharp.
    pub fn resonate(&mut self, rate: Rate, hz: f64, q: f64) {
        let g = (PI * hz / rate.f64()).xtan();
        self.set(g, 1. / q, [0., 1. / q, 0.]);
    }
    /// Plain bilinear cut. Two of them and `turn` add up exactly.
    pub fn plain(&mut self, rate: Rate, high: bool, hz: f64, q: f64) {
        let g = (PI * hz / rate.f64()).xtan();
        let ends = if high { [1., 0., 0.] } else { [0., 0., 1.] };
        self.set(g, 1. / q, ends);
    }
    /// Squared magnitude at `w` radians per sample.
    pub fn power(&self, w: f64) -> f64 {
        let t = (w.min(PI - 1e-9) / 2.).xtan().powi(2);
        let ([h, b, l], g2) = (self.mix, self.g * self.g);
        let n = (l * g2 - h * t).powi(2) + b * b * g2 * t;
        n / ((g2 - t).powi(2) + self.k * self.k * g2 * t)
    }
    #[inline]
    pub fn run(&mut self, ch: usize, x: f64) -> f64 {
        if self.left[ch] > 0 {
            let share = 1. / self.left[ch] as f64;
            self.left[ch] -= 1;
            for (now, aim) in self.now[ch].iter_mut().zip(self.aim) {
                *now += (aim - *now) * share;
            }
        }
        let s = &mut self.state[ch];
        let [a, b, c, m0, m1, m2] = self.now[ch];
        let v3 = x - s[1];
        let v1 = a * s[0] + b * v3;
        let v2 = s[1] + b * s[0] + c * v3;
        *s = [2. * v1 - s[0], 2. * v2 - s[1]];
        m0 * x + m1 * v1 + m2 * v2
    }
    /// Clear what has decayed below any use, before it becomes a denormal.
    pub fn rest(&mut self) {
        for x in self.state.iter_mut().flatten() {
            if x.abs() < 1e-25 {
                *x = 0.;
            }
        }
    }
}

/// Butterworth sections for a slope of `order` times 6 dB per octave.
/// Returns how many cells are used. `q` raises the sharpest one.
pub(super) fn steep(
    rate: Rate,
    cells: &mut [Cell; 4],
    high: bool,
    hz: f64,
    order: usize,
    q: f64,
) -> usize {
    let order = order.clamp(1, 8);
    let pairs = order / 2;
    for (i, c) in cells.iter_mut().take(pairs).enumerate() {
        let angle = PI * (2 * i + 1) as f64 / (2 * order) as f64;
        // The first pair lies closest to the edge.
        let sharp = 0.5 / angle.xsin();
        let boost = if i == 0 { q * 2f64.sqrt() } else { 1. };
        c.cut(rate, high, hz, sharp * boost);
    }
    if order % 2 == 1 {
        cells[pairs].slope(rate, high, hz);
    }
    order.div_ceil(2)
}

/// Zeroth order modified Bessel function, for Kaiser windows.
pub(super) fn bessel(x: f64) -> f64 {
    let (mut sum, mut term, q) = (1., 1., x * x / 4.);
    for k in 1..100 {
        term *= q / (k * k) as f64;
        sum += term;
        if term < 1e-15 * sum {
            break;
        }
    }
    sum
}
/// Low-pass of odd length with its delay in the middle and unity gain at zero.
/// `cut` is in cycles per sample.
pub(super) fn sinc(taps: usize, cut: f64, stop_db: f64) -> Vec<f64> {
    let beta = if stop_db > 50. {
        0.1102 * (stop_db - 8.7)
    } else {
        0.5842 * (stop_db - 21.).xpowf(0.4) + 0.07886 * (stop_db - 21.)
    };
    let mid = (taps - 1) as f64 / 2.;
    let mut h: Vec<f64> = (0..taps)
        .map(|i| {
            let t = i as f64 - mid;
            let r = t / (mid + 1.);
            let x = 2. * PI * cut * t;
            let s = if t == 0. { 1. } else { x.xsin() / x };
            s * bessel(beta * (1. - r * r).max(0.).sqrt())
        })
        .collect();
    let sum: f64 = h.iter().sum();
    h.iter_mut().for_each(|x| *x /= sum);
    h
}

/// Repeatable white noise in -1..1.
#[derive(Clone)]
pub(super) struct Dice(u32);
impl Dice {
    pub fn new(seed: u32) -> Self {
        Self(seed | 1)
    }
    pub fn roll(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / (1u32 << 23) as f32 - 1.
    }
}

/// How much of the way down a meter goes with every frame, at the rate of files.
pub(super) const FALL: f32 = 0.02;
/// Follows a level up at once and falls at a steady rate.
pub(super) fn hold(meter: &mut f32, fall: f32, level: f32) {
    *meter = if level > *meter {
        level
    } else {
        flush(*meter + (level - *meter) * fall)
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waiting_and_reading_back_are_exact() {
        let x: Vec<f32> = (0..200).map(|i| i as f32).collect();
        for n in [0, 1, 16, 48] {
            let mut w = Wait::new(n);
            assert_eq!(w.frames(), n);
            let mut y = x.clone();
            y.chunks_mut(14).for_each(|c| w.run(c));
            assert!(y[..n * 2].iter().all(|v| *v == 0.));
            assert_eq!(y[n * 2..], x[..200 - n * 2]);
        }
        let mut t = Tape::new(100);
        for i in 0..100 {
            t.write([i as f32, -(i as f32)]);
        }
        assert_eq!(t.read(10., 0), 90.);
        assert_eq!(t.far(10., 1), -90.);
        assert!((t.read(10.25, 0) - 89.75).abs() < 1e-4);
    }

    #[test]
    fn interpolation_keeps_treble() {
        for hz in [1000f64, 8000., 12000.] {
            let w = 2. * PI * hz / Rate::FILE.f64();
            for t in [0.25f32, 0.5, 0.9] {
                let at = |k: i32| (w * k as f64 + 0.3).sin() as f32;
                let y = lagrange([-2, -1, 0, 1, 2, 3].map(at), t);
                let want = (w * t as f64 + 0.3).sin() as f32;
                let limit = if hz < 9000. { 0.02 } else { 0.1 };
                assert!((y - want).abs() < limit, "{hz} {t} {y} {want}");
            }
        }
    }
}
