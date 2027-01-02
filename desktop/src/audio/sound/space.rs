// SPDX-License-Identifier: GPL-3.0-or-later
//! Algorithmic reverb. Early reflections come straight from the input, the
//! tail from sixteen delay lines that feed each other through a matrix which
//! loses nothing. All decay lies in the filter of each line, set from its
//! length, so the decay time holds at any size. Slow movement of the lines
//! keeps the tail from ringing.
use super::{
    kit::{on, Cell},
    *,
};

const LINES: usize = 16;
/// Line lengths in frames at full size and at the rate of files, as all here, primes spread evenly by ratio.
const LENGTHS: [f32; LINES] = [
    1433., 1559., 1693., 1831., 1987., 2153., 2333., 2531., 2741., 2971., 3221., 3491., 3779.,
    4099., 4441., 4813.,
];
/// Diffusers before the lines, for each side.
const DIFFUSERS: [[usize; 4]; 2] = [[229, 347, 503, 683], [241, 331, 523, 661]];
/// Early reflections: frames at full size and gain, for each side.
const EARLY: [[(f32, f32); 9]; 2] = [
    [
        (191., 0.84),
        (487., -0.71),
        (811., 0.62),
        (1171., 0.55),
        (1549., -0.47),
        (2053., 0.4),
        (2659., -0.34),
        (3307., 0.28),
        (4073., 0.22),
    ],
    [
        (227., 0.82),
        (433., 0.73),
        (877., -0.6),
        (1103., 0.54),
        (1657., 0.46),
        (1973., -0.41),
        (2797., 0.33),
        (3181., -0.29),
        (4211., 0.21),
    ],
];
/// Room in a line, times the length of a window at the rate.
const LINE: usize = 1 << 14;
/// Longest time before the last of the early ones, in frames.
const LATEST: usize = 32_500;

pub(super) const SPECS: &[Spec] = &[
    lin("Mix", 0., 1., 0.25, Percent),
    lin("Pre-delay", 0., 500., 15., Ms),
    lin("Size", 0.1, 2., 0.8, Percent),
    log("Decay", 0.1, 60., 2.2, Seconds),
    lin("Damping", 0., 1., 0.5, Percent),
    log("Damp freq", 500., 16000., 5000., Hz),
    lin("Bass decay", 0.25, 2., 1.1, Percent),
    lin("Diffusion", 0., 1., 0.8, Percent),
    lin("Early", 0., 1.5, 0.5, Percent),
    lin("Tail", 0., 1.5, 1., Percent),
    lin("Mod depth", 0., 1., 0.35, Percent),
    log("Mod rate", 0.05, 5., 0.6, Hz),
    lin("Width", 0., 1.5, 1., Percent),
    log("Low cut", 20., 2000., 60., Hz),
    log("High cut", 1000., 20000., 14000., Hz),
    lin("Freeze", 0., 1., 0., Switch),
];

/// Allpass over a short fixed line.
struct Diffuser {
    data: Box<[f32]>,
    at: usize,
}
impl Diffuser {
    fn new(n: usize) -> Self {
        Self {
            data: vec![0.; n].into(),
            at: 0,
        }
    }
    fn run(&mut self, x: f32, g: f32) -> f32 {
        let old = self.data[self.at];
        let v = flush(x - g * old);
        self.data[self.at] = v;
        self.at += 1;
        if self.at == self.data.len() {
            self.at = 0;
        }
        old + g * v
    }
}

pub(super) struct Space {
    pre: kit::Tape,
    cuts: [Cell; 2],
    diffusers: [[Diffuser; 4]; 2],
    /// The lines side by side, so one frame of all of them is one row.
    lines: Box<[[f32; LINES]]>,
    at: usize,
    /// Treble and bass states of the damping filters.
    treble: [f32; LINES],
    bass: [f32; LINES],
    /// Gain per pass for each line: middle, treble and bass.
    gains: [[f32; LINES]; 3],
    aims: [[f32; LINES]; 3],
    /// Movement of the lines, as rotating pairs.
    turn: [[f32; LINES]; 2],
    step: [[f32; LINES]; 2],
    feed: f32,
    aim: f32,
    size: f32,
    delay: f32,
    tone: [f32; 2],
    /// What stands for the first of them at another rate than that of files.
    soft: Option<even::Dull>,
    input: f32,
    last: [f32; 7],
    fresh: bool,
}
impl Space {
    pub fn new(rate: Rate) -> Self {
        let mut turn = [[0.; LINES]; 2];
        for i in 0..LINES {
            // Every line starts somewhere else in its movement.
            let a = std::f32::consts::TAU * (i * 7 % LINES) as f32 / LINES as f32;
            (turn[0][i], turn[1][i]) = (a.xcos(), a.xsin());
        }
        Self {
            pre: kit::Tape::new(rate.of(LATEST)),
            cuts: Default::default(),
            diffusers: DIFFUSERS.map(|side| side.map(|n| Diffuser::new(rate.of(n)))),
            lines: vec![[0.; LINES]; LINE * rate.fold()].into(),
            at: 0,
            treble: [0.; LINES],
            bass: [0.; LINES],
            gains: [[0.; LINES]; 3],
            aims: [[0.; LINES]; 3],
            turn,
            step: [[0.; LINES]; 2],
            feed: 0.,
            aim: 0.,
            size: 0.8,
            delay: 0.,
            tone: [0.; 2],
            soft: None,
            input: 1.,
            last: [f32::NAN; 7],
            fresh: true,
        }
    }
    /// Where the frame `n` after this one lies, in lines and early taps.
    fn early(pre: &kit::Tape, ch: usize, delay: f32, size: f32) -> f32 {
        EARLY[ch]
            .iter()
            .map(|(d, g)| pre.read(delay + d * size, ch) * g)
            .sum()
    }
}
/// Orthogonal mix of all lines, by sums and differences.
#[inline]
fn mix(x: &mut [f32; LINES]) {
    let mut h = LINES / 2;
    while h > 0 {
        let mut y = [0f32; LINES];
        for i in 0..LINES / 2 {
            // The pairs of each pass, always eight apart: this order lets the
            // same code serve all four passes.
            let (a, b) = (x[i], x[i + LINES / 2]);
            y[2 * i] = a + b;
            y[2 * i + 1] = a - b;
        }
        *x = y;
        h /= 2;
    }
    x.iter_mut().for_each(|v| *v *= 0.25);
}
impl Device for Space {
    fn tick(&mut self, p: &[f32], t: &Tick) {
        let (rate, times) = (t.rate.f32(), t.rate.times() as f32);
        let now = [p[2], p[3], p[4], p[5], p[6], p[13], p[14]];
        if now[..] != self.last[..] || self.fresh {
            self.last = now;
            self.cuts[0].plain(t.rate, true, p[13] as f64, std::f64::consts::FRAC_1_SQRT_2);
            self.cuts[1].cut(t.rate, false, p[14] as f64, std::f64::consts::FRAC_1_SQRT_2);
            let pass = |i: usize, seconds: f32| {
                // Sixty decibels over the decay time.
                (-6.907_755 * LENGTHS[i] * p[2] * times / (seconds * rate)).xexp()
            };
            let high = p[3] * (1. - 0.93 * p[4]);
            let mut lost = 0.;
            for i in 0..LINES {
                let middle = pass(i, p[3]);
                self.aims[0][i] = middle;
                self.aims[1][i] = pass(i, high.max(0.05));
                self.aims[2][i] = pass(i, p[3] * p[6]) / middle - 1.;
                lost += 1. - middle * middle;
            }
            // A long decay stores more, so feed it less.
            self.aim = (lost / LINES as f32).sqrt() * 0.55;
            self.tone = [
                1. - (-std::f32::consts::TAU * p[5] / rate).xexp(),
                1. - (-std::f32::consts::TAU * 220. / rate).xexp(),
            ];
            self.soft = Some(even::Dull::below(p[5], t.rate)).filter(|d| !d.plain());
        }
        for i in 0..LINES {
            // Rates a little apart keep the movements from meeting.
            let hz = p[11] * (0.7 + 0.6 * ((i * 5 % LINES) as f32 / LINES as f32));
            let a = std::f32::consts::TAU * hz / rate;
            (self.step[0][i], self.step[1][i]) = (a.xcos(), a.xsin());
            // Keep the rotation at unit size.
            let r = 1.5 - 0.5 * (self.turn[0][i].powi(2) + self.turn[1][i].powi(2));
            self.turn[0][i] *= r;
            self.turn[1][i] *= r;
        }
        if self.fresh {
            self.gains = self.aims;
            self.feed = self.aim;
            self.size = p[2];
            self.delay = p[1];
            self.fresh = false;
        }
    }
    fn run(&mut self, p: &Ramp, buf: &mut [f32], _: &Cue) {
        let q = p.to;
        let (glide, slow) = (pole(p.rate, 20.), pole(p.rate, 120.));
        let frozen = on(q[15]);
        let (rate, times) = (p.rate.f32(), p.rate.times() as f32);
        let mask = self.lines.len() - 1;
        let longest = self.lines.len() as f32 - 8.;
        for (i, f) in buf.chunks_exact_mut(2).enumerate() {
            self.size += (q[2] - self.size) * slow;
            self.delay = flush(self.delay + (q[1] - self.delay) * slow);
            self.feed += (self.aim - self.feed) * glide;
            self.input = flush(self.input + (f32::from(!frozen) - self.input) * glide);
            for (now, aim) in self.gains.iter_mut().zip(&self.aims) {
                for (now, aim) in now.iter_mut().zip(aim) {
                    *now = flush(*now + (aim - *now) * glide);
                }
            }
            let x = [0, 1].map(|ch| {
                let v = self.cuts[0].run(ch, f[ch] as f64);
                self.cuts[1].run(ch, v) as f32
            });
            let delay = self.delay * rate / 1000. + 3.;
            let size = self.size * times;
            let mut fed = [0f32; 2];
            let mut early = [0f32; 2];
            let diffusion = p.get(7, i) * 0.72;
            for ch in 0..2 {
                early[ch] = Self::early(&self.pre, ch, delay, size);
                let mut v = self.pre.read(delay, ch) * self.input;
                for d in &mut self.diffusers[ch] {
                    v = d.run(v, diffusion);
                }
                fed[ch] = v * self.feed;
            }
            self.pre.write(x);

            // Read every line at its own, slowly moving distance.
            let depth = p.get(10, i) * 26. * self.size.min(1.) * times;
            let mut y = [0f32; LINES];
            for (n, y) in y.iter_mut().enumerate() {
                let d = LENGTHS[n] * size + depth * self.turn[0][n];
                let d = d.clamp(3., longest);
                let whole = d as usize;
                let t = d - whole as f32;
                let at = |k: usize| self.lines[(self.at + mask + 1 - whole - k + 2) & mask][n];
                *y = kit::lagrange([at(0), at(1), at(2), at(3), at(4), at(5)], t);
            }
            let [cos, sin] = &mut self.turn;
            for n in 0..LINES {
                let (c, s) = (cos[n], sin[n]);
                cos[n] = c * self.step[0][n] - s * self.step[1][n];
                sin[n] = s * self.step[0][n] + c * self.step[1][n];
            }
            // Signs from two rows of the matrix keep the sides unrelated.
            let mut out = [0f32; 2];
            for n in 0..LINES {
                out[0] += if n & 2 == 0 { y[n] } else { -y[n] };
                out[1] += if (n ^ (n >> 2)) & 1 == 0 { y[n] } else { -y[n] };
            }
            // Frozen, nothing is lost and nothing comes in.
            if !frozen || self.input > 1e-4 {
                let [middle, high, bass] = &self.gains;
                let [a, b] = self.tone;
                let low: [f32; LINES] = match &self.soft {
                    Some(soft) => std::array::from_fn(|n| soft.next(&mut self.treble[n], y[n])),
                    None => {
                        for (low, y) in self.treble.iter_mut().zip(&y) {
                            *low += (y - *low) * a;
                        }
                        self.treble
                    }
                };
                for n in 0..LINES {
                    let v = low[n] * middle[n] + (y[n] - low[n]) * high[n];
                    self.bass[n] += (v - self.bass[n]) * b;
                    y[n] += (v + self.bass[n] * bass[n] - y[n]) * self.input;
                }
            }
            mix(&mut y);
            for (n, y) in y.iter_mut().enumerate() {
                *y += if n & 4 == 0 { fed[n & 1] } else { -fed[n & 1] };
                *y = if y.abs() < 1e-18 {
                    0.
                } else {
                    y.clamp(-RAIL, RAIL)
                };
            }
            self.lines[self.at] = y;
            self.at = (self.at + 1) & mask;

            let (tail, first) = (p.get(9, i) * 0.7, p.get(8, i) * 0.45);
            let wet = [0, 1].map(|ch| out[ch] * tail + early[ch] * first);
            let side = (wet[0] - wet[1]) * 0.5 * p.get(12, i);
            let middle = (wet[0] + wet[1]) * 0.5;
            f[0] = middle + side;
            f[1] = middle - side;
        }
        for v in self.treble.iter_mut().chain(&mut self.bass) {
            *v = flush(*v);
        }
        self.cuts.iter_mut().for_each(Cell::rest);
    }
}
