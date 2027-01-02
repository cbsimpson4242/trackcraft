// SPDX-License-Identifier: GPL-3.0-or-later
//! An oscillator that sings along: it follows the pitch and the level of a
//! single voice, at an interval, beside the voice or multiplied with it.
use super::{
    kit::{choice, Ramp},
    pitch::Finder,
    tools::corner,
    *,
};

pub const SHAPES: &[&str] = &["Sine", "Triangle", "Saw", "Square", "Pulse"];
pub(super) const SPECS: &[Spec] = &[
    lin("Mix", 0., 1., 0.5, Percent),
    pick("Shape", SHAPES, 2),
    pick("Octave", &["-3", "-2", "-1", "0", "+1", "+2"], 2),
    lin("Interval", -12., 12., 0., Semitones),
    lin("Cents", -100., 100., 0., Number),
    log("Glide", 1., 1000., 15., Ms),
    pick("Tracking", &["Fast", "Normal", "Careful"], 1),
    log("Lowest", 25., 500., 70., Hz),
    log("Highest", 200., 4000., 1200., Hz),
    pick("Combine", &[crate::lang::twice::MATHS_ADD, "Ring mod"], 0),
    lin("Follow level", 0., 1., 1., Percent),
    log("Attack", 0.5, 200., 5., Ms),
    log("Release", 5., 2000., 80., Ms),
    lin("Gate", -80., -20., -55., Db),
    lin("Output", -36., 24., 0., Db),
];
/// Frames the finders look at, times the length of a window at the rate.
const LOOKS: [usize; 3] = [1024, 2048, 4096];
/// Level of the oscillator when it does not follow the voice.
const OWN: f32 = 0.25;

/// One frame of a shape at a place in its cycle.
pub(super) fn wave(shape: usize, t: f64, step: f64) -> f32 {
    let square = |wide: f64| {
        let up = if t < wide { 1. } else { -1. };
        up + corner(t, step) - corner((t + 1. - wide).fract(), step)
    };
    (match shape {
        0 => (std::f64::consts::TAU * t).xsin(),
        1 => 1. - 4. * ((t + 0.25).fract() - 0.5).abs(),
        2 => 2. * t - 1. - corner(t, step),
        3 => square(0.5),
        // Without the level that a lopsided pulse stands on.
        _ => square(0.2) + 0.6,
    }) as f32
}

pub(super) struct Tracker {
    finders: [Finder; 3],
    past: Box<[f32]>,
    at: usize,
    wait: usize,
    /// The voice's pitch in octaves above one hertz, once there is any.
    heard: Option<f32>,
    /// A leap that has been seen once and may be a mistake.
    leap: Option<f32>,
    aim: f32,
    now: f32,
    phase: f64,
    level: f32,
    open: f32,
    /// The shape before the last change, and how far the change has gone.
    shapes: [usize; 2],
    turn: f32,
    ring: f32,
    fresh: bool,
}
impl Tracker {
    pub fn new(rate: Rate) -> Self {
        Self {
            finders: LOOKS.map(|n| Finder::new(n * rate.fold(), rate)),
            past: vec![0.; LOOKS[2] * rate.fold()].into(),
            at: 0,
            wait: 0,
            heard: None,
            leap: None,
            aim: 0.,
            now: 0.,
            phase: 0.,
            level: 0.,
            open: 0.,
            shapes: [0; 2],
            turn: 1.,
            ring: 0.,
            fresh: true,
        }
    }
    fn listen(&mut self, p: &[f32], rate: Rate) {
        // The slowest pitch needs two periods in the window.
        let need = (2.2 * rate.f32() / p[7]) as usize;
        let fit = self.finders.iter().position(|f| f.len() >= need).unwrap_or(2);
        let which = choice(p[6]).min(2).max(fit);
        let n = self.finders[which].len();
        self.wait = n / 4;
        let (past, at) = (&self.past, self.at);
        let len = past.len();
        let x = |i: usize| past[(at + len - n + i) % len];
        let found = self.finders[which].find(x, p[7], p[8].max(p[7] * 1.1));
        let Some(found) = found.filter(|f| f.sure > 0.72) else {
            // The last pitch goes on while the voice fades.
            self.leap = None;
            return;
        };
        let new = found.hz.xlog2();
        let far = |old: f32| (new - old).abs() > 0.4;
        if self.heard.is_some_and(far) && self.leap.is_none_or(far) {
            self.leap = Some(new);
            return;
        }
        self.leap = None;
        if self.heard.is_none() {
            // The first note is not reached from anywhere.
            self.now = f32::NAN;
        }
        self.heard = Some(new);
    }
}
impl Device for Tracker {
    fn tick(&mut self, p: &[f32], _: &Tick) {
        let shape = choice(p[1]).min(SHAPES.len() - 1);
        if self.fresh {
            self.shapes = [shape; 2];
            self.ring = f32::from(choice(p[9]) == 1);
            self.fresh = false;
        }
        if shape != self.shapes[0] && self.turn >= 1. {
            (self.shapes, self.turn) = ([shape, self.shapes[0]], 0.);
        }
        if let Some(heard) = self.heard {
            let up = p[2].round() - 3. + (p[3] + p[4] / 100.) / 12.;
            self.aim = heard + up;
            if self.now.is_nan() {
                self.now = self.aim;
            }
        }
    }
    fn run(&mut self, p: &Ramp, buf: &mut [f32], _: &Cue) {
        let q = p.to;
        let glide = pole(p.rate, q[5]);
        let (up, down) = (pole(p.rate, q[11]), pole(p.rate, q[12]));
        let gate = amp(q[13]);
        let ringing = f32::from(choice(q[9]) == 1);
        let swift = pole(p.rate, 5.);
        let own = p.rate.f32();
        for (i, f) in buf.chunks_exact_mut(2).enumerate() {
            let mono = (f[0] + f[1]) * 0.5;
            self.past[self.at] = mono;
            self.at = (self.at + 1) % self.past.len();
            self.wait = self.wait.saturating_sub(1);
            if self.wait == 0 {
                self.listen(q, p.rate);
                if self.now.is_nan() {
                    // Tuned with the next tick, from silence.
                    self.aim = self.heard.unwrap_or(0.) + q[2].round() - 3. + q[3] / 12.;
                    self.now = self.aim;
                }
            }
            let peak = f[0].abs().max(f[1].abs());
            let rate = if peak > self.level { up } else { down };
            self.level = flush(self.level + (peak - self.level) * rate);
            let heard = self.heard.is_some() && self.level > gate;
            self.open = flush(self.open + (f32::from(heard) - self.open) * swift);
            self.now += (self.aim - self.now) * glide;
            let hz = self.now.xexp2().clamp(1., 15_000.) as f64;
            let step = hz / p.rate.f64();
            self.phase = (self.phase + step).fract();
            let mut y = wave(self.shapes[0], self.phase, step);
            if self.turn < 1. {
                self.turn = (self.turn + 1. / (0.006 * own)).min(1.);
                let old = wave(self.shapes[1], self.phase, step);
                y = old + (y - old) * self.turn;
            }
            self.ring += (ringing - self.ring) * swift;
            if (ringing - self.ring).abs() < 1e-5 {
                self.ring = ringing;
            }
            let follow = p.get(10, i);
            let level = OWN + (self.level - OWN) * follow;
            let gain = p.amp(14, i) * self.open;
            let alone = y * level * gain;
            // The voice brings its own level along.
            for x in f.iter_mut() {
                let ring = *x * y * gain;
                *x = alone + (ring - alone) * self.ring;
            }
        }
    }
    fn show(&mut self, tap: &Tap) {
        let on = self.open > 0.5;
        let hz = |v: Option<f32>| v.filter(|_| on).map_or(0., f32::xexp2);
        tap.level(0, hz(self.heard));
        tap.level(1, hz(Some(self.now)));
        tap.level(2, self.level);
    }
}
