// SPDX-License-Identifier: GPL-3.0-or-later
//! Three bands: a crossover that an isolator and a split share, and the
//! isolator with its gains and kill switches.
//!
//! The quick crossover pairs Butterworth cuts with their own squares, so its
//! bands add up to the input with its phase turned and its level untouched. The
//! linear one takes each band as the difference of two long symmetric filters:
//! it is late, and its bands add up to the input itself.
use super::{
    conv::Bank,
    dynamics::{linear_late, linear_taps},
    kit::{choice, on, sinc, Cell},
    *,
};

pub const SLOPES: &[&str] = &["12 dB", "24 dB", "48 dB"];
const PHASES: &[&str] = &["Minimum", "Linear"];
/// Bottom of the gains, which stands for nothing at all.
const FLOOR: f32 = -60.;

pub(super) const ISOLATOR: &[Spec] = &[
    lin("Low", FLOOR, 12., 0., Db),
    lin("Mid", FLOOR, 12., 0., Db),
    lin("High", FLOOR, 12., 0., Db),
    lin("Kill low", 0., 1., 0., Switch),
    lin("Kill mid", 0., 1., 0., Switch),
    lin("Kill high", 0., 1., 0., Switch),
    log("Low cross", 40., 1200., 250., Hz),
    log("High cross", 800., 12000., 2500., Hz),
    pick("Slope", SLOPES, 1),
    pick("Phase", PHASES, 0).fixed(),
    lin("Output", -24., 12., 0., Db),
];
pub(super) const SPLIT: &[Spec] = &[
    log("Low cross", 40., 2000., 250., Hz),
    log("High cross", 400., 16000., 2500., Hz),
    pick("Slope", SLOPES, 1),
    pick("Phase", PHASES, 0).fixed(),
];
/// The same with one crossover.
pub(super) const HALVES: &[Spec] = &[
    log("Crossover", 40., 16000., 800., Hz),
    pick("Slope", SLOPES, 1),
    pick("Phase", PHASES, 0).fixed(),
];
/// Where the crossover's settings begin.
fn head(kind: Kind) -> usize {
    if kind == Kind::Isolator {
        6
    } else {
        0
    }
}
/// Both crossovers in order, a third of an octave apart at least.
pub fn crossings(kind: Kind, p: &[f32]) -> [f32; 2] {
    if kind == Kind::TwoWay {
        return [p[0]; 2];
    }
    let at = head(kind);
    [p[at], p[at + 1].max(p[at] * 1.26)]
}
/// Where its slope and its phase are.
fn slope(kind: Kind) -> usize {
    if kind == Kind::TwoWay {
        1
    } else {
        head(kind) + 2
    }
}
fn last(kind: Kind) -> usize {
    slope(kind) + 1
}
pub(super) fn linear(kind: Kind, p: &[f32]) -> bool {
    choice(p[last(kind)]) == 1
}
pub(super) fn latency(kind: Kind, p: &[f32], rate: Rate) -> usize {
    if linear(kind, p) {
        linear_late(rate)
    } else {
        0
    }
}
/// Gains of the bands as they stand, without the output.
pub(super) fn gains(p: &[f32]) -> [f32; 3] {
    [0, 1, 2].map(|b| if on(p[3 + b]) { 0. } else { level(p[b]) })
}
fn level(db: f32) -> f32 {
    if db <= FLOOR + 0.1 {
        0.
    } else {
        amp(db)
    }
}
/// Level of band `b` at a frequency, for the screen.
pub(super) fn shape(kind: Kind, p: &[f32], b: usize, hz: f64, rate: Rate) -> f64 {
    let f = crossings(kind, p).map(f64::from);
    // Of two bands, the upper one is all that is not in the lower.
    let two = kind == Kind::TwoWay;
    if linear(kind, p) {
        // Long filters turn within some fifty hertz.
        let under = |f: f64| 0.5 - 0.5 * ((hz - f) / 18.).xtanh();
        return match b {
            0 => under(f[0]),
            1 if two => 1. - under(f[0]),
            1 => (1. - under(f[0])) * under(f[1]),
            _ => 1. - under(f[1]),
        };
    }
    let order = [2, 4, 8][choice(p[slope(kind)]).min(2)];
    let warp = |hz: f64| (std::f64::consts::PI * hz.min(rate.top()) / rate.f64()).xtan();
    let under = |f: f64| 1. / (1. + (warp(hz) / warp(f)).powi(order));
    let over = |f: f64| 1. / (1. + (warp(f) / warp(hz)).powi(order));
    match b {
        0 => under(f[0]),
        1 if two => over(f[0]),
        1 => over(f[0]) * under(f[1]),
        _ => over(f[0]) * over(f[1]),
    }
}

/// Sharpness of the sections of each slope, for one side.
const SHARP: [&[f64]; 3] = [
    &[0.5],
    &[std::f64::consts::FRAC_1_SQRT_2; 2],
    &[0.541_196_1, 0.541_196_1, 1.306_563, 1.306_563],
];
#[derive(Clone, Copy, Default)]
struct Edge {
    low: [Cell; 4],
    high: [Cell; 4],
}
/// A whole crossover of one slope.
#[derive(Clone, Copy, Default)]
struct Set {
    edges: [Edge; 2],
    /// Gives the low band the phase that the second edge gives the others.
    turn: [Cell; 2],
    slope: usize,
    tuned: [f32; 2],
    /// Only the first crossover is in use.
    two: bool,
}
impl Set {
    fn tune(&mut self, rate: Rate, f: [f32; 2]) {
        if self.tuned == f {
            return;
        }
        self.tuned = f;
        for (edge, hz) in self.edges.iter_mut().zip(f) {
            for (i, q) in SHARP[self.slope].iter().enumerate() {
                edge.low[i].plain(rate, false, hz as f64, *q);
                edge.high[i].plain(rate, true, hz as f64, *q);
            }
        }
        let hz = f[1] as f64;
        match self.slope {
            0 => self.turn[0].turn_once(rate, hz),
            1 => self.turn[0].turn(rate, hz, SHARP[1][0]),
            _ => {
                self.turn[0].turn(rate, hz, SHARP[2][0]);
                self.turn[1].turn(rate, hz, SHARP[2][2]);
            }
        }
    }
    fn cross(&mut self, edge: usize, ch: usize, x: f64) -> (f64, f64) {
        let n = SHARP[self.slope].len();
        let e = &mut self.edges[edge];
        let low = e.low[..n].iter_mut().fold(x, |x, c| c.run(ch, x));
        let high = e.high[..n].iter_mut().fold(x, |x, c| c.run(ch, x));
        // The gentlest pair only adds up with one half upside down.
        (low, if self.slope == 0 { -high } else { high })
    }
    fn run(&mut self, x: [f32; 2]) -> [[f32; 2]; 3] {
        let mut out = [[0.; 2]; 3];
        let turns = if self.slope == 2 { 2 } else { 1 };
        for ch in 0..2 {
            let (low, rest) = self.cross(0, ch, x[ch] as f64);
            if self.two {
                (out[0][ch], out[1][ch]) = (low as f32, rest as f32);
                continue;
            }
            let (mid, high) = self.cross(1, ch, rest);
            let low = self.turn[..turns].iter_mut().fold(low, |x, c| c.run(ch, x));
            (out[0][ch], out[1][ch], out[2][ch]) = (low as f32, mid as f32, high as f32);
        }
        out
    }
    fn rest(&mut self) {
        let cells = self.edges.iter_mut();
        cells
            .flat_map(|e| e.low.iter_mut().chain(&mut e.high))
            .chain(&mut self.turn)
            .for_each(Cell::rest);
    }
}
enum How {
    /// The slope in use, the one before it, and how far the change has gone.
    Minimum(Box<[Set; 2]>, f32),
    Linear(Box<Bank>, Wait),
}
/// Splits a stereo signal into three bands.
pub(super) struct Bands {
    how: How,
    two: bool,
    begun: bool,
    /// How much of a change of the slope is done with every frame.
    step: f32,
}
impl Bands {
    pub fn new(kind: Kind, p: &[f32], rate: Rate) -> Self {
        let step = 1. / (0.02 * rate.f32());
        if linear(kind, p) {
            let filter = |hz: f32| -> Vec<f32> {
                let h = sinc(linear_taps(rate), hz as f64 / rate.f64(), 70.);
                h.into_iter().map(|x| x as f32).collect()
            };
            let bank = Bank::new(&crossings(kind, p).map(filter), rate);
            return Self {
                how: How::Linear(Box::new(bank), Wait::new(linear_late(rate))),
                two: kind == Kind::TwoWay,
                begun: false,
                step,
            };
        }
        let set = Set {
            slope: choice(p[slope(kind)]).min(2),
            two: kind == Kind::TwoWay,
            ..Set::default()
        };
        Self {
            how: How::Minimum(Box::new([set; 2]), 1.),
            two: kind == Kind::TwoWay,
            begun: false,
            step,
        }
    }
    pub fn tick(&mut self, kind: Kind, p: &[f32], rate: Rate) {
        let How::Minimum(sets, fade) = &mut self.how else {
            return;
        };
        let two = kind == Kind::TwoWay;
        let slope = choice(p[slope(kind)]).min(2);
        if !self.begun {
            // Nothing has been heard, so there is nothing to glide from. A
            // curve may have it elsewhere than the setting from the start.
            let set = Set {
                slope,
                two,
                ..Set::default()
            };
            **sets = [set; 2];
        }
        if slope != sets[0].slope && *fade >= 1. {
            sets.swap(0, 1);
            sets[0] = Set {
                slope,
                two,
                ..Set::default()
            };
            *fade = 0.;
        }
        let f = crossings(kind, p);
        sets.iter_mut().for_each(|s| s.tune(rate, f));
    }
    pub fn run(&mut self, x: [f32; 2]) -> [[f32; 2]; 3] {
        self.begun = true;
        match &mut self.how {
            How::Minimum(sets, fade) => {
                let mut out = sets[0].run(x);
                if *fade < 1. {
                    let old = sets[1].run(x);
                    let t = *fade * *fade * (3. - 2. * *fade);
                    for (y, old) in out.iter_mut().flatten().zip(old.iter().flatten()) {
                        *y = old + (*y - old) * t;
                    }
                    *fade += self.step;
                }
                out
            }
            How::Linear(bank, wait) => {
                let mut low = [[0f32; 2]; 2];
                bank.run(x, &mut low);
                let mut all = x;
                wait.run(&mut all);
                [0, 1, 2].map(|b| {
                    [0, 1].map(|ch| match b {
                        0 => low[0][ch],
                        1 if self.two => all[ch] - low[0][ch],
                        _ if self.two => 0.,
                        1 => low[1][ch] - low[0][ch],
                        _ => all[ch] - low[1][ch],
                    })
                })
            }
        }
    }
    pub fn rest(&mut self) {
        if let How::Minimum(sets, _) = &mut self.how {
            sets.iter_mut().for_each(Set::rest);
        }
    }
}

pub(super) struct Isolator {
    bands: Bands,
    /// Fades of the kill switches.
    open: [f32; 3],
    fresh: bool,
    shown: [f32; 3],
}
impl Isolator {
    pub fn new(p: &[f32], rate: Rate) -> Self {
        Self {
            bands: Bands::new(Kind::Isolator, p, rate),
            open: [1.; 3],
            fresh: true,
            shown: [0.; 3],
        }
    }
}
impl Device for Isolator {
    fn tick(&mut self, p: &[f32], t: &Tick) {
        self.bands.tick(Kind::Isolator, p, t.rate);
    }
    fn run(&mut self, p: &Ramp, buf: &mut [f32], _: &Cue) {
        let fade = if self.fresh { 1. } else { pole(p.rate, 4.) };
        let fall = p.rate.ease(kit::FALL);
        self.fresh = false;
        for (i, f) in buf.chunks_exact_mut(2).enumerate() {
            let bands = self.bands.run([f[0], f[1]]);
            let output = p.amp(10, i);
            let mut sum = [0f32; 2];
            for (b, x) in bands.iter().enumerate() {
                let aim = f32::from(!on(p.to[3 + b]));
                let open = &mut self.open[b];
                *open += (aim - *open) * fade;
                if (aim - *open).abs() < 1e-5 {
                    *open = aim;
                }
                let gain = level(p.get(b, i)) * *open;
                for ch in 0..2 {
                    sum[ch] += x[ch] * gain;
                }
                kit::hold(&mut self.shown[b], fall, (x[0].abs().max(x[1].abs())) * gain);
            }
            (f[0], f[1]) = (sum[0] * output, sum[1] * output);
        }
        self.bands.rest();
    }
    fn show(&mut self, tap: &Tap) {
        for (b, v) in self.shown.iter().enumerate() {
            tap.level(b, *v);
        }
    }
}
