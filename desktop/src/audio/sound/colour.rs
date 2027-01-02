// SPDX-License-Identifier: GPL-3.0-or-later
//! Distortion: a saturator, a wavefolder, and an amplifier with a cabinet
//! worked out from a few resonances.
use super::{
    conv::{Convolver, Kernel},
    fft::Fft,
    kit::{choice, Cell},
    over::{Over, FACTORS, PHASES},
    *,
};
use crate::audio::exact::Exact;

pub const CURVES: &[&str] = &["Soft", "Tube", "Tape", "Hard", "Diode", "Warm"];
pub const FOLDS: &[&str] = &["Triangle", "Sine", "Circuit"];
pub const MODELS: &[&str] = &["Clean", "Crunch", "Lead", "Bass"];
pub const CABINETS: &[&str] = &["Off", "1x12 open", "2x12", "4x12", "1x15 bass", "Radio"];
const OVER: Spec = pick("Oversample", FACTORS, 1).fixed();
const PHASE: Spec = pick("Phase", PHASES, 0).fixed();

pub(super) const SATURATE: &[Spec] = &[
    MIX,
    lin("Drive", 0., 48., 9., Db),
    pick("Curve", CURVES, 0),
    lin("Bias", -1., 1., 0., Number),
    lin("Tone", -1., 1., 0., Number),
    lin("Output", -36., 12., -3., Db),
    OVER,
    PHASE,
    pick("Levels", &["One", "Two"], 0).later(),
    lin("Cross level", -60., 0., -18., Db).later(),
    pick("Quiet curve", CURVES, 0).later(),
    lin("Quiet drive", -24., 48., 0., Db).later(),
];
/// Where those begin that treat what is quiet by itself.
pub(super) const LEVELS: usize = 8;
pub(super) const FOLD: &[Spec] = &[
    MIX,
    lin(crate::lang::twice::WAVE_FOLD, 0., 1., 0.35, Percent),
    pick("Shape", FOLDS, 0),
    lin("Symmetry", -1., 1., 0., Number),
    log("High cut", 500., 20000., 16000., Hz),
    lin("Output", -36., 12., -6., Db),
    pick("Oversample", FACTORS, 2).fixed(),
    PHASE,
];
pub(super) const AMP: &[Spec] = &[
    MIX,
    lin("Gain", 0., 60., 20., Db),
    pick("Model", MODELS, 1),
    log("Tight", 20., 800., 80., Hz),
    lin("Pre mid", -12., 12., 0., Db),
    lin("Bass", -12., 12., 0., Db),
    lin("Middle", -12., 12., 0., Db),
    lin("Treble", -12., 12., 0., Db),
    lin("Presence", -12., 12., 0., Db),
    lin("Sag", 0., 1., 0.2, Percent),
    pick("Cabinet", CABINETS, 2).fixed(),
    lin("Mic", 0., 1., 0.4, Percent),
    lin("Output", -36., 12., -6., Db),
    OVER,
    PHASE,
];

pub(super) fn latency(kind: Kind, p: &[f32]) -> usize {
    Over::latency(p[kind.first() - 1])
}

/// A saturation curve with a slope of one through the origin.
#[inline]
pub(super) fn bend(kind: usize, x: f32) -> f32 {
    match kind {
        1 => {
            // One side gives way sooner, as in a triode.
            if x >= 0. {
                1. - (-x).xexp()
            } else {
                ((1.7 * x).xexp() - 1.) / 1.7
            }
        }
        2 => {
            // To the power of 2.5, by way of a root.
            let a = x.abs() as f64;
            x / (1. + (a * a * a.sqrt()) as f32).xpowf(0.4)
        }
        3 => x.clamp(-1., 1.),
        4 => x.xasinh(),
        5 => {
            let v = x.clamp(-1.5, 1.5);
            v - v * v * v * 4. / 27.
        }
        _ => x.xtanh(),
    }
}
/// The part of a wave up to a level, with a soft corner. The rest is what is
/// loud, so both add up to the wave.
#[inline]
fn low_part(x: f32, level: f32) -> f32 {
    let r = (x / level) * (x / level);
    x / (1. + r * r).sqrt().sqrt()
}
/// The curve for two levels: each part of the wave has one of its own.
struct Two {
    level: f32,
    kinds: [usize; 2],
    gains: [f32; 2],
    bias: f32,
    rest: f32,
}
impl Two {
    fn new(p: &[f32]) -> Self {
        let kinds = [choice(p[LEVELS + 2]), choice(p[2])];
        Self {
            level: amp(p[LEVELS + 1]),
            kinds,
            gains: [amp(p[LEVELS + 3]), amp(p[1])],
            bias: p[3],
            rest: bend(kinds[1], p[3]),
        }
    }
    #[inline]
    fn at(&self, x: f32) -> f32 {
        let low = low_part(x, self.level);
        bend(self.kinds[0], low * self.gains[0])
            + bend(self.kinds[1], (x - low) * self.gains[1] + self.bias)
            - self.rest
    }
}
/// What the saturator makes of a level, without tone and output.
pub fn saturate(p: &[f32], x: f32) -> f32 {
    if choice(p[LEVELS]) == 1 {
        return Two::new(p).at(x);
    }
    let (kind, bias) = (choice(p[2]), p[3]);
    bend(kind, x * amp(p[1]) + bias) - bend(kind, bias)
}
#[inline]
pub(super) fn crease(kind: usize, x: f32) -> f32 {
    let triangle = || 1. - 4. * ((x * 0.25 + 0.25).rem_euclid(1.) - 0.5).abs();
    match kind {
        1 => (x * std::f32::consts::FRAC_PI_2).xsin(),
        // Folds that shrink the further out they lie.
        2 => triangle() / (1. + 0.12 * x.abs()),
        _ => triangle(),
    }
}
/// What the folder makes of a level.
pub fn fold(p: &[f32], x: f32) -> f32 {
    let (kind, bias) = (choice(p[2]), p[3]);
    let gain = 24f32.xpowf(p[1]);
    fold_at(kind, x * gain, bias)
}
#[inline]
fn fold_at(kind: usize, x: f32, bias: f32) -> f32 {
    crease(kind, x + bias) - crease(kind, bias)
}

/// Removes the constant part an uneven curve leaves behind.
#[derive(Clone, Copy)]
pub(super) struct Block([f32; 2], f32);
impl Block {
    pub fn new(rate: Rate) -> Self {
        // Four hertz.
        Self([0.; 2], rate.ease(5.2e-4))
    }
    pub fn run(&mut self, ch: usize, x: f32) -> f32 {
        self.0[ch] = flush(self.0[ch] + (x - self.0[ch]) * self.1);
        x - self.0[ch]
    }
}

pub(super) struct Shaper {
    folds: bool,
    over: Over,
    block: Block,
    tone: [Cell; 2],
    last: f32,
    /// How far the curve for two levels has taken over. None before the start.
    two: Option<f32>,
}
impl Shaper {
    pub fn new(kind: Kind, p: &[f32], rate: Rate) -> Self {
        Self {
            folds: kind == Kind::Folder,
            over: Over::new(choice(p[6]), choice(p[7])),
            block: Block::new(rate),
            tone: Default::default(),
            last: f32::NAN,
            two: None,
        }
    }
}
impl Device for Shaper {
    fn tick(&mut self, p: &[f32], t: &Tick) {
        if self.two.is_none() {
            let two = !self.folds && choice(p[LEVELS]) == 1;
            self.two = Some(two as u8 as f32);
        }
        if self.last == p[4] {
            return;
        }
        self.last = p[4];
        if self.folds {
            self.tone[0].cut(t.rate, false, p[4] as f64, std::f64::consts::FRAC_1_SQRT_2);
        } else {
            // Tilts around the middle of the band.
            let db = p[4] as f64 * 6.;
            self.tone[0].shelf(t.rate, false, 400., -db, 0.5);
            self.tone[1].shelf(t.rate, true, 2000., db, 0.5);
        }
    }
    fn run(&mut self, p: &Ramp, buf: &mut [f32], _: &Cue) {
        let kind = choice(p.to[2]);
        let toned = if self.folds {
            p.to[4] < 19_990.
        } else {
            p.to[4] != 0.
        };
        let goal = (!self.folds && choice(p.to[LEVELS]) == 1) as u8 as f32;
        let mut two = self.two.unwrap_or(goal);
        let step = p.rate.step(0.004);
        for (i, f) in buf.chunks_exact_mut(2).enumerate() {
            if two > 0. || goal > 0. {
                two += (goal - two).clamp(-step, step);
                self.parts(p, i, f, two);
                continue;
            }
            let bias = p.get(3, i);
            let output = p.amp(5, i);
            let gain = if self.folds {
                24f32.xpowf(p.get(1, i))
            } else {
                p.amp(1, i)
            };
            let rest = bend(kind, bias);
            for (ch, x) in f.iter_mut().enumerate() {
                let y = if self.folds {
                    self.over
                        .run(ch, *x, &mut |v| fold_at(kind, v * gain, bias))
                } else {
                    self.over
                        .run(ch, *x, &mut |v| bend(kind, v * gain + bias) - rest)
                };
                let mut y = self.block.run(ch, y);
                if toned {
                    let mut v = self.tone[0].run(ch, y as f64);
                    if !self.folds {
                        v = self.tone[1].run(ch, v);
                    }
                    y = v as f32;
                }
                *x = y * output;
            }
        }
        self.two = Some(two);
        self.tone.iter_mut().for_each(Cell::rest);
    }
}
impl Shaper {
    /// One frame of the saturator while two curves are in use, or one is on its
    /// way there.
    fn parts(&mut self, p: &Ramp, i: usize, f: &mut [f32], two: f32) {
        let (kind, bias, gain) = (choice(p.to[2]), p.get(3, i), p.amp(1, i));
        let rest = bend(kind, bias);
        let curve = Two {
            level: p.amp(LEVELS + 1, i),
            kinds: [choice(p.to[LEVELS + 2]), kind],
            gains: [p.amp(LEVELS + 3, i), gain],
            bias,
            rest,
        };
        for (ch, x) in f.iter_mut().enumerate() {
            let y = self.over.run(ch, *x, &mut |v| {
                let new = curve.at(v);
                if two >= 1. {
                    return new;
                }
                let old = bend(kind, v * gain + bias) - rest;
                old + (new - old) * two
            });
            let mut y = self.block.run(ch, y);
            if p.to[4] != 0. {
                let v = self.tone[0].run(ch, y as f64);
                y = self.tone[1].run(ch, v) as f32;
            }
            *x = y * p.amp(5, i);
        }
    }
}

// ---------------------------------------------------------------- amplifier

/// Speaker resonances: frequency, gain in decibels and width, then where the
/// cone gives up at both ends.
struct Cabinet {
    peaks: [(f64, f64, f64); 6],
    low: (f64, f64),
    high: f64,
}
const BUILT: [Cabinet; 5] = [
    Cabinet {
        peaks: [
            (115., 4., 2.),
            (420., -3., 1.2),
            (1100., 2., 1.5),
            (2500., 5., 1.6),
            (3700., 3., 3.),
            (4600., -7., 4.),
        ],
        low: (85., 0.9),
        high: 5200.,
    },
    Cabinet {
        peaks: [
            (105., 4., 2.),
            (380., -4., 1.1),
            (1300., 1., 1.5),
            (2300., 4., 1.5),
            (3300., 4., 2.5),
            (4900., -8., 4.),
        ],
        low: (78., 1.),
        high: 5000.,
    },
    Cabinet {
        peaks: [
            (110., 6., 1.8),
            (320., -5., 1.),
            (800., -1., 1.5),
            (1900., 3., 1.5),
            (2900., 5., 2.2),
            (4100., -9., 4.),
        ],
        low: (82., 1.2),
        high: 4600.,
    },
    Cabinet {
        peaks: [
            (62., 5., 1.6),
            (250., -3., 1.),
            (700., 1., 1.2),
            (1500., 2., 1.4),
            (2400., -2., 2.),
            (3400., -6., 3.),
        ],
        low: (46., 1.),
        high: 3600.,
    },
    Cabinet {
        peaks: [
            (420., 5., 2.),
            (900., 6., 1.4),
            (1500., -4., 3.),
            (2100., 7., 3.),
            (2900., -6., 4.),
            (3600., 4., 5.),
        ],
        low: (330., 1.4),
        high: 4200.,
    },
];
/// Taps of a cabinet, and those over which it ends, at the rate of files.
const CAB_TAPS: usize = 1024;
const CAB_EDGE: usize = 128;
/// Gain of a cabinet in decibels.
pub fn cabinet(which: usize, hz: f64) -> f64 {
    let Some(c) = which.checked_sub(1).and_then(|i| BUILT.get(i)) else {
        return 0.;
    };
    let hz = hz.max(1.);
    let x = c.low.0 / hz;
    // Fourth order below the box, fifth above the cone.
    let mut db = -10. * ((1. - x * x).powi(2) + (x / c.low.1).powi(2)).xlog10();
    db -= 10. * (1. + (hz / c.high).powi(10)).xlog10();
    for (f, gain, q) in c.peaks {
        let d = (hz / f - f / hz) * q;
        db += gain / (1. + d * d);
    }
    db.max(-90.)
}
/// The impulse with that gain which answers soonest, by way of the cepstrum.
fn enclosure(which: usize, rate: Rate) -> Vec<f32> {
    let n = 8192 * rate.fold();
    let fft = Fft::new(n);
    let mut re: Vec<f32> = (0..n)
        .map(|k| {
            let k = k.min(n - k) as f64;
            (cabinet(which, k * rate.f64() / n as f64) / 20. * std::f64::consts::LN_10) as f32
        })
        .collect();
    let mut im = vec![0.; n];
    fft.back(&mut re, &mut im);
    for (i, x) in re.iter_mut().enumerate() {
        // Fold what comes before zero onto what comes after.
        let fold = match i {
            0 => 1.,
            i if i < n / 2 => 2.,
            i if i == n / 2 => 1.,
            _ => 0.,
        };
        *x *= fold / n as f32;
    }
    im.fill(0.);
    fft.run(&mut re, &mut im);
    for (r, i) in re.iter_mut().zip(&mut im) {
        let (size, (sin, cos)) = (r.xexp(), i.xsin_cos());
        (*r, *i) = (size * cos, size * sin);
    }
    fft.back(&mut re, &mut im);
    let taps = rate.of(CAB_TAPS);
    let last = rate.of(CAB_EDGE) as f32;
    (0..taps)
        .flat_map(|i| {
            let edge = (taps - i) as f32 / last;
            [re[i] / n as f32 * edge.min(1.); 2]
        })
        .collect()
}

fn stack(p: &[f32], rate: Rate) -> [Cell; 7] {
    let mut c = [Cell::default(); 7];
    for (i, n) in [3, 4, 5, 6, 7, 8, 11].into_iter().enumerate() {
        set(rate, &mut c[i], i, p[n] as f64);
    }
    c
}
/// Tune one of the amplifier's filters: tight, pre mid, bass, middle, treble,
/// presence and microphone.
fn set(rate: Rate, c: &mut Cell, i: usize, v: f64) {
    match i {
        0 => c.plain(rate, true, v, std::f64::consts::FRAC_1_SQRT_2),
        1 => c.bell(rate, 720., v, 0.6),
        2 => c.shelf(rate, false, 130., v, 0.7),
        3 => c.bell(rate, 550., v, 0.7),
        4 => c.shelf(rate, true, 2200., v, 0.7),
        5 => c.bell(rate, 4200., v, 0.9),
        // Away from the middle of the cone the treble goes.
        _ => c.shelf(rate, true, 2800., 4. - 16. * v, 0.6),
    }
}
/// Gain in decibels of all filters around the tubes, without the cabinet.
pub fn tone(p: &[f32], rate: Rate) -> impl Fn(f64) -> f64 {
    let cells = stack(p, rate);
    let mic = usize::from(choice(p[10]) > 0);
    move |hz| {
        let w = std::f64::consts::TAU * hz / rate.f64();
        let all = cells[..6 + mic].iter().map(|c| c.power(w)).product::<f64>();
        10. * all.max(1e-12).xlog10()
    }
}

pub(super) struct Amplifier {
    over: Over,
    pre: [Cell; 2],
    post: [Cell; 5],
    cabinet: Option<Box<Convolver>>,
    block: Block,
    /// Supply voltage that a loud passage pulls down.
    supply: f32,
    last: [f32; 7],
}
impl Amplifier {
    pub fn new(p: &[f32], rate: Rate) -> Self {
        let which = choice(p[10]);
        Self {
            over: Over::new(choice(p[13]), choice(p[14])),
            pre: Default::default(),
            post: Default::default(),
            cabinet: (which > 0).then(|| {
                let kernel = Kernel::new(&enclosure(which, rate), rate);
                Box::new(Convolver::new(Arc::new(kernel)))
            }),
            block: Block::new(rate),
            supply: 0.,
            last: [f32::NAN; 7],
        }
    }
}
impl Device for Amplifier {
    fn tick(&mut self, p: &[f32], t: &Tick) {
        let now = [p[3], p[4], p[5], p[6], p[7], p[8], p[11]];
        for (i, v) in now.into_iter().enumerate() {
            if self.last[i] == v {
                continue;
            }
            self.last[i] = v;
            let cell = match i {
                0 | 1 => &mut self.pre[i],
                _ => &mut self.post[i - 2],
            };
            set(t.rate, cell, i, v as f64);
        }
    }
    fn run(&mut self, p: &Ramp, buf: &mut [f32], _: &Cue) {
        // Gain and bias of the first tube, gain into the second, its curve,
        // and what brings the models to one loudness.
        let (g1, b1, g2, hard, trim) = match choice(p.to[2]) {
            0 => (0.35, 0.1, 0.9, 0, 1.5),
            1 => (1., 0.25, 1.8, 0, 0.8),
            2 => (3.2, 0.35, 4., 2, 0.6),
            _ => (0.6, 0.15, 1.4, 2, 1.1),
        };
        let (down, up) = (pole(p.rate, 12.), pole(p.rate, 180.));
        for (i, f) in buf.chunks_exact_mut(2).enumerate() {
            let gain = p.amp(1, i) * g1;
            let output = p.amp(12, i) * trim;
            let peak = f[0].abs().max(f[1].abs()) * gain;
            let load = (peak * 0.5).min(1.);
            let rate = if load > self.supply { down } else { up };
            self.supply = flush(self.supply + (load - self.supply) * rate);
            // Less headroom, and less gain into the second tube.
            let room = 1. - 0.45 * p.get(9, i) * self.supply;
            let rest = bend(1, b1);
            for (ch, x) in f.iter_mut().enumerate() {
                let mut v = *x as f64;
                for c in &mut self.pre {
                    v = c.run(ch, v);
                }
                let y = self.over.run(ch, v as f32, &mut |v| {
                    let first = bend(1, v * gain + b1) - rest;
                    // The second tube turns the wave over once more.
                    -bend(hard, -first * g2) * room
                });
                let mut v = self.block.run(ch, y) as f64;
                for c in &mut self.post[..4] {
                    v = c.run(ch, v);
                }
                *x = v as f32 * output;
            }
            if let Some(c) = &mut self.cabinet {
                let y = c.run([f[0], f[1]]);
                for ch in 0..2 {
                    f[ch] = self.post[4].run(ch, y[ch] as f64) as f32;
                }
            }
        }
        self.pre
            .iter_mut()
            .chain(&mut self.post)
            .for_each(Cell::rest);
    }
}
