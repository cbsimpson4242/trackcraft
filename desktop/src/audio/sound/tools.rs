// SPDX-License-Identifier: GPL-3.0-or-later
//! Gain and phase tools, a test signal, and three devices that only show what
//! passes through them. Those leave every bit alone. Their pages read the
//! rack's tap, and their parameters say how to draw it.
use super::{
    kit::{choice, on, Cell, Dice},
    *,
};

pub(super) const TOOL: &[Spec] = &[
    lin("Gain", -60., 36., 0., Db),
    lin("Invert L", 0., 1., 0., Switch),
    lin("Invert R", 0., 1., 0., Switch),
    lin("Width", 0., 2., 1., Percent),
    lin("Balance", -1., 1., 0., Number),
    log("Mono below", 20., 500., 20., Hz),
    lin("DC block", 0., 1., 0., Switch),
    lin("Swap", 0., 1., 0., Switch),
];
pub const SIGNALS: &[&str] = &[
    "Sine", "Triangle", "Square", "Saw", "White", "Pink", "Clicks", "Sweep",
];
pub(super) const TONE: &[Spec] = &[
    lin("Level", -90., 0., -18., Db),
    pick("Signal", SIGNALS, 0),
    log("Frequency", 20., 20000., 1000., Hz),
    pick("Side", &["Both", "Left", "Right"], 0),
    // The track's own signal beside the test signal.
    lin("Through", 0., 1., 0., Switch),
];
pub(super) const SCOPE: &[Spec] = &[
    log("Time", 1., 300., 20., Ms),
    lin("Zoom", -24., 60., 0., Db),
    pick("Trigger", &["Free", "Rising", "Falling"], 1),
    lin("Level", -1., 1., 0., Number),
    pick("View", &["Overlay", "Left", "Right", "Mid", "Side"], 0),
    lin("Hold", 0., 1., 0., Switch),
];
pub(super) const SPECTRUM: &[Spec] = &[
    pick("Range", &["60 dB", "90 dB", "120 dB"], 1),
    log("Average", 10., 5000., 200., Ms),
    lin("Tilt", 0., 6., 3., Db),
    lin("Peak hold", 0., 1., 1., Switch),
    pick("View", &["Left/right", "Mid/side", "Sum"], 0),
    pick("Window", &["2048", "4096", "8192", "16384"], 2),
    lin("Hold", 0., 1., 0., Switch),
];
pub(super) const VECTOR: &[Spec] = &[
    lin("Zoom", -24., 48., 0., Db),
    log("Memory", 10., 340., 100., Ms),
    pick("Style", &["Dots", "Lines"], 0),
    log("Average", 50., 5000., 600., Ms),
    lin("Hold", 0., 1., 0., Switch),
];

/// Shows its signal and passes it on.
pub(super) struct Window;
impl Device for Window {
    fn tick(&mut self, _: &[f32], _: &Tick) {}
    fn run(&mut self, _: &Ramp, _: &mut [f32], _: &Cue) {}
}

pub(super) struct Tool {
    /// Side signal above the mono range.
    cut: Cell,
    tuned: f32,
    /// Fades for the mono range, the block, the swap and both signs.
    fades: [f32; 5],
    still: [f32; 2],
    fresh: bool,
}
impl Tool {
    pub fn new() -> Self {
        Self {
            cut: Cell::default(),
            tuned: 0.,
            fades: [0.; 5],
            still: [0.; 2],
            fresh: true,
        }
    }
}
impl Device for Tool {
    fn tick(&mut self, p: &[f32], t: &Tick) {
        if self.tuned != p[5] {
            self.tuned = p[5];
            self.cut
                .plain(t.rate, true, p[5] as f64, std::f64::consts::FRAC_1_SQRT_2);
        }
    }
    fn run(&mut self, p: &Ramp, buf: &mut [f32], _: &Cue) {
        let q = p.to;
        let aims = [q[5] > 20.5, on(q[6]), on(q[7]), on(q[1]), on(q[2])].map(f32::from);
        let glide = if self.fresh { 1. } else { pole(p.rate, 10.) };
        // Five hertz.
        let calm = p.rate.ease(6.5e-4);
        self.fresh = false;
        for (i, f) in buf.chunks_exact_mut(2).enumerate() {
            for (now, aim) in self.fades.iter_mut().zip(aims) {
                *now += (aim - *now) * glide;
                if (aim - *now).abs() < 1e-4 {
                    *now = aim;
                }
            }
            let [mono, block, swap, left, right] = self.fades;
            let gain = p.amp(0, i);
            // Written so that settings at rest return the input exactly.
            f[0] *= gain * (1. - 2. * left);
            f[1] *= gain * (1. - 2. * right);
            for (x, still) in f.iter_mut().zip(&mut self.still) {
                *still = flush(*still + (*x - *still) * calm);
                *x -= *still * block;
            }
            if swap > 0. {
                let [l, r] = [f[0], f[1]];
                f[0] += (r - l) * swap;
                f[1] += (l - r) * swap;
            }
            let side = (f[0] - f[1]) * 0.5;
            let above = self.cut.run(0, side as f64) as f32;
            let width = p.get(3, i);
            let kept = side + (above - side) * mono;
            let change = kept * width - side;
            f[0] += change;
            f[1] -= change;
            let balance = p.get(4, i);
            f[0] *= (1. - balance).min(1.);
            f[1] *= (1. + balance).min(1.);
        }
        self.cut.rest();
    }
}

pub(super) struct Tone {
    phase: f64,
    dice: Dice,
    pink: [f32; 7],
    /// A square summed up makes a triangle.
    sum: f32,
    sweep: f64,
    /// Frames that a click still lasts.
    click: usize,
}
/// Seconds a sweep takes from 20 Hz to 20 kHz.
pub const SWEEP: f64 = 10.;
impl Tone {
    pub fn new() -> Self {
        Self {
            phase: 0.,
            dice: Dice::new(1234567),
            pink: [0.; 7],
            sum: 0.,
            sweep: 0.,
            click: 0,
        }
    }
    /// White noise through poles spread over the band, which falls by three
    /// decibels an octave. At another rate the whole slope moves, and what is
    /// there at one frequency stays.
    fn pink(&mut self) -> f32 {
        const POLES: [(f32, f32); 6] = [
            (0.99886, 0.0555179),
            (0.99332, 0.0750759),
            (0.969, 0.153852),
            (0.8665, 0.3104856),
            (0.55, 0.5329522),
            (-0.7616, -0.016898),
        ];
        let w = self.dice.roll();
        let mut sum = self.pink[6] + w * 0.5362;
        for (z, (pole, gain)) in self.pink.iter_mut().zip(POLES) {
            *z = *z * pole + w * gain;
            sum += *z;
        }
        self.pink[6] = w * 0.115926;
        sum * 0.1
    }
}
/// Rounds off a step so it does not alias.
pub(super) fn corner(phase: f64, step: f64) -> f64 {
    if phase < step {
        let t = phase / step;
        t + t - t * t - 1.
    } else if phase > 1. - step {
        let t = (phase - 1.) / step;
        t * t + t + t + 1.
    } else {
        0.
    }
}
impl Device for Tone {
    fn tick(&mut self, _: &[f32], t: &Tick) {
        if t.jumped {
            self.sweep = (t.frame as f64 / (SWEEP * t.rate.f64())).fract();
        }
    }
    fn run(&mut self, p: &Ramp, buf: &mut [f32], _: &Cue) {
        let kind = choice(p.to[1]);
        let side = choice(p.to[3]);
        let (rate, loud) = (p.rate.f64(), p.rate.noise());
        for (i, f) in buf.chunks_exact_mut(2).enumerate() {
            let mut hz = p.get(2, i) as f64;
            if kind == 7 {
                hz = 20. * 1000f64.xpowf(self.sweep);
                self.sweep = (self.sweep + 1. / (SWEEP * rate)).fract();
            }
            let step = hz / rate;
            self.phase += step;
            let turned = self.phase >= 1.;
            self.phase = self.phase.fract();
            let t = self.phase;
            let square = || {
                let up = if t < 0.5 { 1. } else { -1. };
                up + corner(t, step) - corner((t + 0.5).fract(), step)
            };
            let x = match kind {
                1 => {
                    // Leaks a little, so it always finds its middle again.
                    let leak = 1. - (step * 0.05).min(0.01);
                    self.sum = (self.sum as f64 * leak + square() * step * 4.) as f32;
                    self.sum
                }
                2 => square() as f32,
                3 => (2. * t - 1. - corner(t, step)) as f32,
                4 => self.dice.roll() * loud,
                5 => self.pink(),
                6 => {
                    // As long at every rate, or it would be quieter at a higher.
                    if turned {
                        self.click = p.rate.fold();
                    }
                    let on = self.click > 0;
                    self.click = self.click.saturating_sub(1);
                    f32::from(on)
                }
                _ => (std::f64::consts::TAU * t).xsin() as f32,
            };
            let x = x * p.amp(0, i);
            let through = f32::from(on(p.to[4]));
            f[0] = f[0] * through + if side == 2 { 0. } else { x };
            f[1] = f[1] * through + if side == 1 { 0. } else { x };
        }
        self.pink.iter_mut().for_each(|v| *v = flush(*v));
        self.sum = flush(self.sum);
    }
}
