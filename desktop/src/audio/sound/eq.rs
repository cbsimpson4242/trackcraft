// SPDX-License-Identifier: GPL-3.0-or-later
//! Equalizer of sixteen bands. The curve on screen comes from the same cells that
//! process the sound.
use super::{
    kit::{choice, on, steep, Cell},
    *,
};

/// Bands from the start, and all of them.
pub const BANDS: usize = 8;
pub const ALL: usize = 16;
/// Parameters before the first band, and in each.
pub const HEAD: usize = 4;
pub const EACH: usize = 6;
pub const TYPES: &[&str] = &[
    "Off",
    "Bell",
    "Low shelf",
    "High shelf",
    "Low cut",
    "High cut",
    "Notch",
    "Band-pass",
];
/// What a band may be instead of its type, numbered on from there.
const SHAPES: &[&str] = &["By type", "Tilt", "All-pass"];
pub const TILT: usize = 8;
pub const TURN: usize = 9;
/// Where those begin, one for each of the first bands.
pub const SHAPE: usize = HEAD + BANDS * EACH;
/// Where the other bands begin, each with its shape as the last of its fields.
const MORE: usize = SHAPE + BANDS;
/// Settings of a band, together with its shape.
pub const FIELDS: usize = EACH + 1;
const COUNT: usize = MORE + (ALL - BANDS) * FIELDS;
/// Where a setting of a band stands: type, frequency, gain, Q, slope, channel
/// and shape.
pub const fn place(band: usize, field: usize) -> usize {
    if band >= BANDS {
        MORE + (band - BANDS) * FIELDS + field
    } else if field < EACH {
        HEAD + band * EACH + field
    } else {
        SHAPE + band
    }
}
/// The band that a setting belongs to, and which of its settings that is.
pub fn band_of(n: usize) -> Option<(usize, usize)> {
    Some(match n {
        _ if n < HEAD => return None,
        _ if n < SHAPE => ((n - HEAD) / EACH, (n - HEAD) % EACH),
        _ if n < MORE => (n - SHAPE, EACH),
        _ => (BANDS + (n - MORE) / FIELDS, (n - MORE) % FIELDS),
    })
    .filter(|(band, _)| *band < ALL)
}
/// What a band is: a type or one of the later shapes. Zero is off.
pub fn kind(p: &[f32], band: usize) -> usize {
    match choice(p[place(band, EACH)]) {
        0 => choice(p[place(band, 0)]),
        n => TILT - 1 + n,
    }
}
/// Whether a kind raises or lowers something.
pub fn gains(kind: usize) -> bool {
    matches!(kind, 1..=3 | TILT)
}
pub const SLOPES: &[&str] = &["6 dB", "12 dB", "18 dB", "24 dB", "36 dB", "48 dB"];
const ORDERS: [usize; 6] = [1, 2, 3, 4, 6, 8];
pub const SIDES: &[&str] = &["Stereo", "Left", "Right", "Mid", "Side"];

macro_rules! band {
    ($kind:literal $hz:literal $gain:literal $q:literal $slope:literal $side:literal
     $type:literal $at:literal) => {
        [
            pick($kind, TYPES, $type),
            log($hz, 20., 20000., $at, Hz),
            lin($gain, -24., 24., 0., Db),
            log($q, 0.1, 30., 0.71, Number),
            pick($slope, SLOPES, 1),
            pick($side, SIDES, 0),
        ]
    };
}
const fn specs() -> [Spec; COUNT] {
    let [a0, a1, a2, a3, a4, a5] =
        band!("1 Type" "1 Freq" "1 Gain" "1 Q" "1 Slope" "1 Channel" 0 30.);
    let [b0, b1, b2, b3, b4, b5] =
        band!("2 Type" "2 Freq" "2 Gain" "2 Q" "2 Slope" "2 Channel" 2 100.);
    let [c0, c1, c2, c3, c4, c5] =
        band!("3 Type" "3 Freq" "3 Gain" "3 Q" "3 Slope" "3 Channel" 1 300.);
    let [d0, d1, d2, d3, d4, d5] =
        band!("4 Type" "4 Freq" "4 Gain" "4 Q" "4 Slope" "4 Channel" 1 1000.);
    let [e0, e1, e2, e3, e4, e5] =
        band!("5 Type" "5 Freq" "5 Gain" "5 Q" "5 Slope" "5 Channel" 1 3000.);
    let [f0, f1, f2, f3, f4, f5] =
        band!("6 Type" "6 Freq" "6 Gain" "6 Q" "6 Slope" "6 Channel" 3 8000.);
    let [g0, g1, g2, g3, g4, g5] =
        band!("7 Type" "7 Freq" "7 Gain" "7 Q" "7 Slope" "7 Channel" 0 12000.);
    let [h0, h1, h2, h3, h4, h5] =
        band!("8 Type" "8 Freq" "8 Gain" "8 Q" "8 Slope" "8 Channel" 0 18000.);
    [
        MIX,
        lin("Output", -24., 24., 0., Db),
        lin("Auto gain", 0., 1., 0., Switch),
        lin("Scale", 0., 2., 1., Percent),
        a0,
        a1,
        a2,
        a3,
        a4,
        a5,
        b0,
        b1,
        b2,
        b3,
        b4,
        b5,
        c0,
        c1,
        c2,
        c3,
        c4,
        c5,
        d0,
        d1,
        d2,
        d3,
        d4,
        d5,
        e0,
        e1,
        e2,
        e3,
        e4,
        e5,
        f0,
        f1,
        f2,
        f3,
        f4,
        f5,
        g0,
        g1,
        g2,
        g3,
        g4,
        g5,
        h0,
        h1,
        h2,
        h3,
        h4,
        h5,
        pick("1 Shape", SHAPES, 0).later(),
        pick("2 Shape", SHAPES, 0).later(),
        pick("3 Shape", SHAPES, 0).later(),
        pick("4 Shape", SHAPES, 0).later(),
        pick("5 Shape", SHAPES, 0).later(),
        pick("6 Shape", SHAPES, 0).later(),
        pick("7 Shape", SHAPES, 0).later(),
        pick("8 Shape", SHAPES, 0).later(),
        pick("9 Type", TYPES, 0).later(),
        log("9 Freq", 20., 20000., 45., Hz).later(),
        lin("9 Gain", -24., 24., 0., Db).later(),
        log("9 Q", 0.1, 30., 0.71, Number).later(),
        pick("9 Slope", SLOPES, 1).later(),
        pick("9 Channel", SIDES, 0).later(),
        pick("9 Shape", SHAPES, 0).later(),
        pick("10 Type", TYPES, 0).later(),
        log("10 Freq", 20., 20000., 70., Hz).later(),
        lin("10 Gain", -24., 24., 0., Db).later(),
        log("10 Q", 0.1, 30., 0.71, Number).later(),
        pick("10 Slope", SLOPES, 1).later(),
        pick("10 Channel", SIDES, 0).later(),
        pick("10 Shape", SHAPES, 0).later(),
        pick("11 Type", TYPES, 0).later(),
        log("11 Freq", 20., 20000., 180., Hz).later(),
        lin("11 Gain", -24., 24., 0., Db).later(),
        log("11 Q", 0.1, 30., 0.71, Number).later(),
        pick("11 Slope", SLOPES, 1).later(),
        pick("11 Channel", SIDES, 0).later(),
        pick("11 Shape", SHAPES, 0).later(),
        pick("12 Type", TYPES, 0).later(),
        log("12 Freq", 20., 20000., 500., Hz).later(),
        lin("12 Gain", -24., 24., 0., Db).later(),
        log("12 Q", 0.1, 30., 0.71, Number).later(),
        pick("12 Slope", SLOPES, 1).later(),
        pick("12 Channel", SIDES, 0).later(),
        pick("12 Shape", SHAPES, 0).later(),
        pick("13 Type", TYPES, 0).later(),
        log("13 Freq", 20., 20000., 1700., Hz).later(),
        lin("13 Gain", -24., 24., 0., Db).later(),
        log("13 Q", 0.1, 30., 0.71, Number).later(),
        pick("13 Slope", SLOPES, 1).later(),
        pick("13 Channel", SIDES, 0).later(),
        pick("13 Shape", SHAPES, 0).later(),
        pick("14 Type", TYPES, 0).later(),
        log("14 Freq", 20., 20000., 5000., Hz).later(),
        lin("14 Gain", -24., 24., 0., Db).later(),
        log("14 Q", 0.1, 30., 0.71, Number).later(),
        pick("14 Slope", SLOPES, 1).later(),
        pick("14 Channel", SIDES, 0).later(),
        pick("14 Shape", SHAPES, 0).later(),
        pick("15 Type", TYPES, 0).later(),
        log("15 Freq", 20., 20000., 10000., Hz).later(),
        lin("15 Gain", -24., 24., 0., Db).later(),
        log("15 Q", 0.1, 30., 0.71, Number).later(),
        pick("15 Slope", SLOPES, 1).later(),
        pick("15 Channel", SIDES, 0).later(),
        pick("15 Shape", SHAPES, 0).later(),
        pick("16 Type", TYPES, 0).later(),
        log("16 Freq", 20., 20000., 15000., Hz).later(),
        lin("16 Gain", -24., 24., 0., Db).later(),
        log("16 Q", 0.1, 30., 0.71, Number).later(),
        pick("16 Slope", SLOPES, 1).later(),
        pick("16 Channel", SIDES, 0).later(),
        pick("16 Shape", SHAPES, 0).later(),
    ]
}
pub(super) static SPECS: [Spec; COUNT] = specs();

#[derive(Clone, Copy, Default)]
struct Band {
    cells: [Cell; 4],
    used: usize,
    side: usize,
    /// What the cells were tuned for: type, frequency, gain, Q, slope.
    tuned: [f32; 5],
    /// Fades the band in and out as it is switched.
    level: f32,
    live: bool,
}
impl Band {
    fn tune(&mut self, rate: Rate, all: &[f32], band: usize, scale: f32) {
        let p = &all[place(band, 0)..][..EACH];
        let kind = kind(all, band);
        let want = [kind as f32, p[1], p[2] * scale, p[3], p[4].round()];
        self.side = choice(p[5]);
        // A flat bell or shelf does nothing at all, to the last bit.
        self.live = match kind {
            0 => false,
            _ if gains(kind) => want[2] != 0.,
            _ => true,
        };
        // While it fades out, a band keeps its last shape.
        if !self.live || want == self.tuned {
            return;
        }
        self.tuned = want;
        let [_, hz, db, q, _] = want.map(f64::from);
        self.used = 1;
        let cell = &mut self.cells[0];
        match kind {
            1 => cell.bell(rate, hz, db, q),
            2 | 3 => cell.shelf(rate, want[0] == 3., hz, db, q),
            4 | 5 => {
                let order = ORDERS[choice(want[4]).min(5)];
                self.used = steep(rate, &mut self.cells, want[0] == 4., hz, order, q);
            }
            6 => cell.notch(rate, hz, q),
            TILT => cell.tilt(rate, hz, db),
            TURN => {
                // As many turns as a cut of this slope has.
                let order = ORDERS[choice(want[4]).min(5)];
                self.used = order.div_ceil(2);
                for (i, c) in self.cells.iter_mut().take(self.used).enumerate() {
                    if i < order / 2 {
                        c.turn(rate, hz, q);
                    } else {
                        c.turn_once(rate, hz);
                    }
                }
            }
            _ => cell.band(rate, hz, q),
        }
    }
    fn power(&self, w: f64) -> f64 {
        if !self.live {
            return 1.;
        }
        self.cells[..self.used].iter().map(|c| c.power(w)).product()
    }
    fn filter(&mut self, ch: usize, x: f64) -> f64 {
        self.cells[..self.used]
            .iter_mut()
            .fold(x, |x, c| c.run(ch, x))
    }
    fn run(&mut self, x: &mut [f64; 2], fade: f32) {
        let goal = f32::from(self.live);
        self.level += (goal - self.level) * fade;
        if (goal - self.level).abs() < 1e-4 {
            self.level = goal;
        }
        let level = self.level as f64;
        let [l, r] = *x;
        match self.side {
            0 => {
                for (ch, x) in x.iter_mut().enumerate() {
                    *x += (self.filter(ch, *x) - *x) * level;
                }
            }
            1 | 2 => {
                let ch = self.side - 1;
                x[ch] += (self.filter(ch, x[ch]) - x[ch]) * level;
            }
            side => {
                let sign = if side == 3 { 1. } else { -1. };
                let v = (l + sign * r) * 0.5;
                let change = (self.filter(0, v) - v) * level;
                *x = [l + change, r + sign * change];
            }
        }
    }
}

/// The equalizer's curve, from the coefficients in use.
pub struct Curve {
    bands: [Band; ALL],
    gain: f64,
    rate: Rate,
}
/// Which signal a curve is for: what stereo, left and mid bands do together,
/// or stereo, right and side.
#[derive(Clone, Copy, PartialEq)]
pub enum View {
    First,
    Second,
}
impl Curve {
    pub fn new(params: &[f32], rate: Rate) -> Self {
        let mut c = Self {
            bands: [Band::default(); ALL],
            gain: 0.,
            rate,
        };
        c.tune(params);
        c.gain = params[1] as f64;
        if on(params[2]) {
            c.gain += c.makeup();
        }
        c
    }
    fn tune(&mut self, p: &[f32]) {
        for (i, b) in self.bands.iter_mut().enumerate() {
            b.tune(self.rate, p, i, 1.);
        }
    }
    /// Whether the two views differ.
    pub fn divided(&self) -> bool {
        self.bands.iter().any(|b| b.live && b.side > 0)
    }
    fn shown(view: View, side: usize) -> bool {
        match view {
            View::First => matches!(side, 0 | 1 | 3),
            View::Second => matches!(side, 0 | 2 | 4),
        }
    }
    /// Combined gain in decibels, without the mix.
    pub fn db(&self, view: View, hz: f64) -> f64 {
        let w = std::f64::consts::TAU * hz / self.rate.f64();
        let shown = self.bands.iter().filter(|b| Self::shown(view, b.side));
        10. * shown
            .map(|b| b.power(w))
            .product::<f64>()
            .max(1e-20)
            .xlog10()
            + self.gain
    }
    pub fn band(&self, i: usize, hz: f64) -> f64 {
        let w = std::f64::consts::TAU * hz / self.rate.f64();
        10. * self.bands[i].power(w).max(1e-20).xlog10()
    }
    fn makeup(&self) -> f64 {
        makeup(self.rate, &self.bands)
    }
}
/// Gain that gives pink noise the loudness it had. Pink noise carries the
/// same power in every octave.
fn makeup(rate: Rate, bands: &[Band; ALL]) -> f64 {
    const POINTS: usize = 32;
    let mut sum = 0.;
    for i in 0..POINTS {
        let hz = 25. * 800f64.xpowf((i as f64 + 0.5) / POINTS as f64);
        let w = std::f64::consts::TAU * hz / rate.f64();
        for view in [View::First, View::Second] {
            let shown = bands.iter().filter(|b| Curve::shown(view, b.side));
            sum += shown.map(|b| b.power(w)).product::<f64>();
        }
    }
    -10. * (sum / (2 * POINTS) as f64).max(1e-6).xlog10()
}

pub(super) struct Eq {
    bands: Box<[Band; ALL]>,
    /// Automatic gain in decibels, and where it is now.
    aim: f32,
    auto: f32,
    last: [f32; COUNT],
    fresh: bool,
}
impl Eq {
    pub fn new() -> Self {
        Self {
            bands: Box::new([Band::default(); ALL]),
            aim: 0.,
            auto: 0.,
            last: [f32::NAN; COUNT],
            fresh: true,
        }
    }
}
impl Device for Eq {
    fn tick(&mut self, p: &[f32], t: &Tick) {
        if self.last == p {
            return;
        }
        self.last.copy_from_slice(p);
        for (i, b) in self.bands.iter_mut().enumerate() {
            b.tune(t.rate, p, i, p[3]);
            if self.fresh {
                b.level = f32::from(b.live);
            }
        }
        self.aim = if on(p[2]) {
            makeup(t.rate, &self.bands) as f32
        } else {
            0.
        };
        if self.fresh {
            self.auto = self.aim;
            self.fresh = false;
        }
    }
    fn run(&mut self, p: &Ramp, buf: &mut [f32], _: &Cue) {
        let (fade, glide) = (pole(p.rate, 5.), pole(p.rate, 20.));
        for (i, f) in buf.chunks_exact_mut(2).enumerate() {
            let mut x = [f[0] as f64, f[1] as f64];
            for b in self.bands.iter_mut() {
                if b.live || b.level > 0. {
                    b.run(&mut x, fade);
                }
            }
            if self.auto != self.aim {
                self.auto += (self.aim - self.auto) * glide;
                if (self.aim - self.auto).abs() < 1e-4 {
                    self.auto = self.aim;
                }
            }
            let db = p.get(1, i) + self.auto;
            let gain = if db == 0. { 1. } else { amp(db) };
            f[0] = x[0] as f32 * gain;
            f[1] = x[1] as f32 * gain;
        }
        for b in self.bands.iter_mut() {
            b.cells.iter_mut().for_each(Cell::rest);
        }
    }
}
