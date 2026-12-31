// SPDX-License-Identifier: GPL-3.0-or-later
//! Four operators that move each other's phase, for the FM synth and the
//! phase distortion synth. In the second one each operator also bends its own
//! phase, which turns its sine into brighter shapes.
use super::{
    dsp::{hash, increment, lerp, read, step, tables, Adsr, Env, Filter, Lfo, Noise, TICK},
    params::*,
    voices::{Mods, Rules, Sound as Voice, Start},
    Program,
};
use crate::audio::exact::Exact;
use crate::audio::modulation::rush::Rushes;
use std::array::from_fn;

const N: usize = 4;
/// Phase turns that a modulator at 100% adds, an index of 8.
const DEPTH: f32 = 8. / std::f32::consts::TAU;
/// Steps of a phase in one turn.
const WHOLE: f32 = 4294967296.;

const fn tuning(times: f32, out: f32) -> [Param; 5] {
    [
        ratio("ratio", "Ratio", times),
        cents("fine", "Fine"),
        choice("fixed", "Follows", &["Keys", "Fixed"], 0),
        hertz("hertz", "Fixed at", 1., 12_000., 440.),
        percent("out", "Output", out),
    ]
}
const fn curve(decay: f32, sustain: f32) -> [Param; 5] {
    [
        time("attack", "Attack", 10_000., 1.),
        time("decay", "Decay", 20_000., decay),
        percent("sustain", "Sustain", sustain),
        time("release", "Release", 20_000., 250.),
        percent("velocity", "Velocity", 50.),
    ]
}
const SHAPES: &[&str] = &[
    "Sine",
    "Saw",
    "Square",
    "Pulse",
    "Double sine",
    "Saw pulse",
    "Peak",
    "Trapeze",
];
const fn bend(shape: usize, depth: f32) -> [Param; 2] {
    [
        choice("shape", "Shape", SHAPES, shape),
        percent("bend", "Distortion", depth),
    ]
}
const fn inputs(a: f32, b: f32, c: f32, d: f32) -> [Param; N] {
    [
        percent("from1", "From 1", a),
        percent("from2", "From 2", b),
        percent("from3", "From 3", c),
        percent("from4", "From 4", d),
    ]
}
const EXTRA: &[Param] = &[
    percent("noise", "Noise level", 0.),
    amount("noise_tilt", "Noise tilt", 0.),
    time("noise_decay", "Noise decay", 5_000., 60.),
    percent("noise_hold", "Noise sustain", 0.),
    percent("key", "Key softening", 40.),
];
const OPEN: &[Param] = &[
    choice("mode", "Type", super::dsp::FILTERS, 0),
    hertz("cutoff", "Cutoff", 20., 20_000., 20_000.),
    percent("resonance", "Resonance", 0.),
    percent("drive", "Drive", 0.),
    percent("track", "Key track", 0.),
    octaves("envelope", "Envelope", 0.),
];
const FEEL: &[Param] = &[
    percent("pressure_depth", "Pressure", 30.),
    amount("timbre_depth", "Timbre", 60.),
    octaves("timbre_cutoff", "Timbre cutoff", 0.),
    decibels("level", "Output", -6.),
];
const SWAY: &[Param] = &[
    semitones("pitch", "Pitch", 24., 0.),
    octaves("cutoff", "Cutoff", 0.),
    amount("depth", "Modulation", 0.),
    percent("level", "Level", 0.),
];
type Groups = &'static [(&'static str, &'static str, &'static [Param])];
pub const FM: Groups = &[
    ("op1", "Operator 1", &tuning(1., 80.)),
    ("op1_env", "Envelope 1", &curve(900., 50.)),
    ("op2", "Operator 2", &tuning(2., 0.)),
    ("op2_env", "Envelope 2", &curve(600., 20.)),
    ("op3", "Operator 3", &tuning(1., 0.)),
    ("op3_env", "Envelope 3", &curve(600., 0.)),
    ("op4", "Operator 4", &tuning(7., 0.)),
    ("op4_env", "Envelope 4", &curve(300., 0.)),
    ("to1", "Into operator 1", &inputs(0., 25., 0., 0.)),
    ("to2", "Into operator 2", &inputs(0., 0., 0., 0.)),
    ("to3", "Into operator 3", &inputs(0., 0., 0., 0.)),
    ("to4", "Into operator 4", &inputs(0., 0., 0., 0.)),
    ("extra", "Noise and keys", EXTRA),
    ("filter", "Filter", OPEN),
    ("filter_env", "Filter envelope", SHAPER),
    ("lfo1", "LFO 1", LFO),
    ("lfo1_to", "LFO 1 to", SWAY),
    ("voice", "Voices", VOICE),
    ("feel", "Expression", FEEL),
];
pub const PHASE: Groups = &[
    ("op1", "Operator 1", &tuning(1., 80.)),
    ("op1_bend", "Distortion 1", &bend(1, 70.)),
    ("op1_env", "Envelope 1", &curve(900., 60.)),
    ("op2", "Operator 2", &tuning(1., 0.)),
    ("op2_bend", "Distortion 2", &bend(2, 60.)),
    ("op2_env", "Envelope 2", &curve(900., 60.)),
    ("op3", "Operator 3", &tuning(2., 0.)),
    ("op3_bend", "Distortion 3", &bend(3, 60.)),
    ("op3_env", "Envelope 3", &curve(600., 30.)),
    ("op4", "Operator 4", &tuning(4., 0.)),
    ("op4_bend", "Distortion 4", &bend(6, 60.)),
    ("op4_env", "Envelope 4", &curve(600., 30.)),
    ("bend_env", "Bend envelope", SHAPER),
    ("to1", "Into operator 1", &inputs(0., 0., 0., 0.)),
    ("to2", "Into operator 2", &inputs(0., 0., 0., 0.)),
    ("to3", "Into operator 3", &inputs(0., 0., 0., 0.)),
    ("to4", "Into operator 4", &inputs(0., 0., 0., 0.)),
    ("extra", "Noise and keys", EXTRA),
    ("filter", "Filter", OPEN),
    ("filter_env", "Filter envelope", SHAPER),
    ("lfo1", "LFO 1", LFO),
    ("lfo1_to", "LFO 1 to", SWAY),
    ("voice", "Voices", VOICE),
    ("feel", "Expression", FEEL),
];

/// One frame of a bent sine. `d` is 0 for a plain one and 1 for the brightest
/// shape. `cosine` starts at its lowest point.
#[inline(always)]
fn distort(shape: usize, p: f32, d: f32, cosine: impl Fn(f32) -> f32) -> f32 {
    // Steepest part of a cycle.
    let edge = 0.5 * (1. - d) + 0.02 * d;
    let bent = |p: f32| {
        if p < edge {
            0.5 * p / edge
        } else {
            0.5 + 0.5 * (p - edge) / (1. - edge)
        }
    };
    match shape {
        1 => cosine(bent(p)),
        // Rests at the end of each half cycle.
        2 => {
            let x = (p * 2.).fract();
            cosine(0.5 * ((p * 2.).floor() + (x / (2. * edge)).min(1.)))
        }
        // One quick cycle, then a rest below the middle.
        3 => cosine((p / (2. * edge)).min(1.)) + 1. - 2. * edge,
        4 => cosine(bent(p) * 2.),
        5 => {
            let q = if p < 0.5 {
                p
            } else {
                0.5 + ((p - 0.5) / (2. * edge)).min(0.5)
            };
            cosine(q) + 0.5 - edge
        }
        // A faster sine under a window that starts over with each cycle.
        6 => (cosine(p * (1. + d * 11.)) + 1.) * (1. - p) - 0.5,
        7 => {
            let window = (2. - 4. * (p - 0.5).abs()).min(1.);
            (cosine(p * (1. + d * 11.)) + 1.) * window - 0.75
        }
        _ => cosine(p),
    }
}
/// How much faster than the plain phase the bent one can move.
fn steepness(shape: usize, d: f32) -> f32 {
    let edge = 0.5 * (1. - d) + 0.02 * d;
    match shape {
        0 => 1.,
        4 => 1. / edge,
        6 | 7 => 1. + d * 11.,
        _ => 0.5 / edge,
    }
}

#[derive(Clone, Copy, Default)]
struct Op {
    /// Semitones above the key, or a fixed share of the sample rate.
    tune: f32,
    fixed: Option<f32>,
    out: f32,
    env: Adsr,
    velocity: f32,
    shape: usize,
    bend: f32,
}
#[derive(Clone, Default)]
pub struct Set {
    phase: bool,
    ops: [Op; N],
    /// Into each operator, from each operator, in turns.
    matrix: [[f32; N]; N],
    /// Operators that can be heard, or that move one that can.
    used: [usize; N],
    count: usize,
    bend_env: (Adsr, f32),
    noise: f32,
    tilt: f32,
    noise_decay: f32,
    /// The shortest time that a voice is given after its key.
    least: f32,
    noise_hold: f32,
    key: f32,
    tone: Tone,
    shaper: (Adsr, f32),
    sway: Sway,
    pub rules: Rules,
    pressure: f32,
    timbre: f32,
    timbre_cutoff: f32,
    level: f32,
}
impl Set {
    pub fn new(phase: bool) -> Self {
        Self {
            phase,
            ..Self::default()
        }
    }
    pub fn read(&mut self, r: &mut Reader) {
        for op in &mut self.ops {
            let times = r.raw();
            op.tune = 12. * times.xlog2() + r.share();
            let fixed = r.index() == 1;
            let hertz = r.raw();
            op.fixed = fixed.then_some(hertz / r.rate().f32());
            op.out = r.share();
            if self.phase {
                op.shape = r.index();
                op.bend = r.share();
            }
            (op.env, op.velocity) = r.envelope();
        }
        if self.phase {
            self.bend_env = r.envelope();
        }
        for x in self.matrix.iter_mut().flatten() {
            let depth = r.share();
            // Fine control where it matters.
            *x = depth * depth * DEPTH;
        }
        let mut heard = self.ops.map(|op| op.out > 0.);
        for _ in 0..N {
            for i in 0..N {
                let moves = |to: usize| heard[to] && self.matrix[to][i] > 0.;
                heard[i] |= (0..N).any(moves);
            }
        }
        self.count = 0;
        for i in (0..N).filter(|i| heard[*i]) {
            self.used[self.count] = i;
            self.count += 1;
        }
        self.noise = r.share();
        self.tilt = r.share();
        self.noise_decay = r.frames().max(r.rate().of(48) as f32);
        self.least = r.rate().of(480) as f32;
        self.noise_hold = r.share();
        self.key = r.share();
        self.tone = r.tone();
        self.shaper = r.envelope();
        self.sway = r.sway();
        self.rules = r.rules();
        self.pressure = r.share();
        self.timbre = r.share();
        self.timbre_cutoff = r.raw();
        self.level = r.gain();
    }
    /// The longest release that can be heard.
    pub fn tail(&self) -> u64 {
        let heard = |op: &&Op| op.out > 0.;
        let out = self.ops.iter().filter(heard).map(|op| op.env.release);
        out.fold(self.least, f32::max) as u64 + 1
    }
}

#[derive(Clone)]
pub struct Sound {
    phase: [u32; N],
    /// Last two outputs of each operator.
    past: [[f32; N]; 2],
    env: [Env; N],
    bend_env: Env,
    shaper: Env,
    lfo: Lfo,
    noise: Noise,
    noise_env: f32,
    fading: Env,
    filter: Filter,
    velocity: f32,
    steps: [u32; N],
    /// Steps and cutoff as they were looked at last.
    base: ([u32; N], f32),
    bend: [f32; N],
    /// Scales the matrix, for keys, touch and the slow oscillator.
    depth: f32,
    gain: [f32; 2],
    frame: usize,
}
impl Voice for Sound {
    type Set = Set;
    fn new(set: &Set, p: &Program, s: &Start) -> Self {
        Self {
            phase: [0; N],
            past: [[0.; N]; 2],
            env: from_fn(|_| Env::default()),
            bend_env: Env::default(),
            shaper: Env::default(),
            lfo: Lfo::new(&set.sway.slow, s.when(), hash(s.seed, 100)),
            noise: Noise::at(s.seed, p.rate),
            noise_env: 1.,
            fading: Env::default(),
            filter: Filter::new(p.rate),
            velocity: s.velocity,
            steps: [0; N],
            base: ([0; N], 0.),
            bend: [0.; N],
            depth: 1.,
            gain: [0.; 2],
            frame: 0,
        }
    }
    fn strike(&mut self, velocity: f32) {
        self.velocity = velocity;
        self.env.iter_mut().for_each(Env::strike);
        self.bend_env.strike();
        self.shaper.strike();
        self.noise_env = 1.;
    }
    fn release(&mut self, _: &Set, _: &Program) {
        self.env.iter_mut().for_each(Env::release);
        self.bend_env.release();
        self.shaper.release();
        self.fading.release();
    }
    fn skip(&mut self, set: &Set, _: &Program, frames: u64) {
        let n = frames as f32;
        for (env, op) in self.env.iter_mut().zip(&set.ops) {
            env.skip(&op.env, n);
        }
        self.bend_env.skip(&set.bend_env.0, n);
        self.shaper.skip(&set.shaper.0, n);
        self.lfo.next(&set.sway.slow, n);
        self.noise_env = set.noise_hold;
    }
    fn look(&mut self, set: &Set, p: &Program, m: &Mods) {
        let mut waste = [0f32; TICK];
        let lfo = self.lfo.next(&set.sway.slow, TICK as f32);
        let felt = |x: (Adsr, f32), env: &Env| env.level() * lerp(1., self.velocity, x.1);
        let bend = felt(set.bend_env, &self.bend_env);
        let env = felt(set.shaper, &self.shaper);
        self.bend_env.fill(&set.bend_env.0, &mut waste);
        self.shaper.fill(&set.shaper.0, &mut waste);
        let pitch = m.pitch + lfo * set.sway.pitch;
        let touch = 1. + m.pressure * set.pressure + m.timbre * set.timbre + lfo * set.sway.shape;
        let high = ((pitch - 60.) / 12.).max(0.);
        self.depth = touch.max(0.) * (-high * set.key).xexp2();
        for (i, op) in set.ops.iter().enumerate() {
            let share = op.fixed.unwrap_or(increment(pitch + op.tune, p.rate));
            self.steps[i] = step(share);
            let mut d = (op.bend * (touch * lerp(0.15, 1., bend))).clamp(0., 1.);
            // Bright shapes give way before they fold back into view.
            for _ in 0..6 {
                if steepness(op.shape, d) * share > 0.3 {
                    d *= 0.7;
                }
            }
            self.bend[i] = d;
        }
        let octaves = env * set.tone.envelope
            + lfo * set.sway.cutoff
            + m.timbre * set.timbre_cutoff
            + (pitch - 60.) / 12. * set.tone.track;
        let cutoff = (set.tone.cutoff * octaves.xexp2()).clamp(16., 20_000.);
        let tone = &set.tone;
        self.filter
            .tune(tone.mode, cutoff, tone.resonance, tone.drive);
        self.base = (self.steps, cutoff);
        let gain = set.level * (1. - set.sway.level * (0.5 - 0.5 * lfo));
        self.gain = [if self.frame == 0 { gain } else { self.gain[1] }, gain];
        self.frame = 0;
        let fall = (-6.9 * TICK as f32 / set.noise_decay).xexp();
        self.noise_env = set.noise_hold + (self.noise_env - set.noise_hold) * fall;
        if self.noise_env < 1e-18 {
            self.noise_env = 0.;
        }
    }
    fn rush(&mut self, set: &Set, _: &Program, out: &mut [[f32; 2]], rush: Rushes) {
        let sine = &tables().sine;
        let n = out.len();
        let mut env = [[0f32; TICK]; N];
        for ((e, env), op) in env.iter_mut().zip(&mut self.env).zip(&set.ops) {
            env.fill(&op.env, &mut e[..n]);
            let level = lerp(1., self.velocity, op.velocity);
            e.iter_mut().for_each(|x| *x *= level);
        }
        let mut matrix = set.matrix;
        for (i, row) in matrix.iter_mut().enumerate() {
            for (j, x) in row.iter_mut().enumerate() {
                // Feedback past this only makes noise.
                *x *= if i == j {
                    self.depth.min(1.) * 0.35
                } else {
                    self.depth
                };
            }
        }
        for (f, y) in out.iter_mut().enumerate() {
            if let Some(all) = rush.pitch.filter(|all| f == 0 || all[f] != all[f - 1]) {
                let factor = (all[f] as f64 / 12.).xexp2();
                for ((step, base), op) in self.steps.iter_mut().zip(self.base.0).zip(&set.ops) {
                    if op.fixed.is_none() {
                        *step = (base as f64 * factor) as u32;
                    }
                }
            }
            let past = &self.past;
            let mut now = [0f32; N];
            for &i in &set.used[..set.count] {
                let row = &matrix[i];
                let mut turn = 0.;
                for j in 0..N {
                    // Feedback settles down when two frames are averaged.
                    let x = if i == j {
                        (past[0][j] + past[1][j]) * 0.5
                    } else {
                        past[0][j]
                    };
                    turn += row[j] * x;
                }
                let p = self.phase[i].wrapping_add((turn * WHOLE) as i64 as u32);
                now[i] = env[i][f]
                    * if set.phase {
                        let p = p as f32 * (1. / WHOLE);
                        distort(set.ops[i].shape, p, self.bend[i], |q| {
                            let q = (q * WHOLE) as i64 as u32;
                            -read(sine, q.wrapping_add(1 << 30))
                        })
                    } else {
                        read(sine, p)
                    };
                self.phase[i] = self.phase[i].wrapping_add(self.steps[i]);
            }
            self.past = [now, self.past[0]];
            let x: f32 = now.iter().zip(&set.ops).map(|(x, op)| x * op.out).sum();
            *y = [y[0] + x * 0.6, y[1] + x * 0.6];
        }
        if set.noise > 0. {
            let level = set.noise * self.noise_env * 0.5;
            let mut fade = [0f32; TICK];
            let whole = Adsr {
                sustain: 1.,
                ..set.ops[0].env
            };
            self.fading.fill(&whole, &mut fade[..n]);
            for (y, e) in out.iter_mut().zip(fade) {
                let x = self.noise.next(set.tilt) * level * e;
                *y = y.map(|y| y + x);
            }
        }
        let aim = (set.tone.mode, self.base.1, set.tone.resonance);
        self.filter.rush(aim, rush.cutoff, out);
        let [a, b] = self.gain;
        for (i, y) in out.iter_mut().enumerate() {
            let gain = lerp(a, b, (self.frame + i) as f32 / TICK as f32);
            *y = y.map(|x| x * gain);
        }
        self.frame += n;
    }
}

/// One cycle of a distorted operator, for its picture.
pub fn picture(shape: usize, bend: f32, p: f32) -> f32 {
    distort(shape, p, bend, |q| -(std::f32::consts::TAU * q).xcos())
}
