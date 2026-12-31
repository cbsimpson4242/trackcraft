// SPDX-License-Identifier: GPL-3.0-or-later
//! Clips three bands apart from each other, each at a ceiling of its own, so
//! that a loud bass does not tear the treble along. With look-ahead a quick
//! gain takes half of what is too much, and the corner only cuts the rest.
use super::{
    bands::{self, Bands},
    dynamics::{Lowest, Mean, FRAMES},
    kit::{choice, hold, whole, FALL},
    over::{Over, FACTORS, LATENCY},
    *,
};

const CEILING: Spec = lin("", -36., 0., -6., Db);
const fn ceiling(name: &'static str) -> Spec {
    Spec { name, ..CEILING }
}
pub(super) const SPECS: &[Spec] = &[
    MIX,
    lin("Input", -12., 36., 0., Db),
    log("Low cross", 40., 2000., 160., Hz),
    log("High cross", 400., 16000., 3500., Hz),
    ceiling("Low ceiling"),
    ceiling("Mid ceiling"),
    ceiling("High ceiling"),
    pick("Knee", &["Hard", "Soft"], 0),
    pick("Look-ahead", &["Off", "1 ms", "2 ms", "5 ms"], 0).fixed(),
    pick("Oversample", FACTORS, 1).fixed(),
    lin("Output", -24., 12., 0., Db),
];
const CEILINGS: usize = 4;

fn ahead(p: &[f32], rate: Rate) -> usize {
    whole(rate.of(FRAMES[choice(p[8]).min(3)]))
}
pub(super) fn latency(p: &[f32], rate: Rate) -> usize {
    LATENCY + ahead(p, rate)
}
/// The settings of the crossover this device shares with the split.
fn split(p: &[f32]) -> [f32; 4] {
    [p[2], p[3], 1., 0.]
}
pub(super) fn crossings(p: &[f32]) -> [f32; 2] {
    bands::crossings(Kind::BandSplit, &split(p))
}
/// The most that can come out of band `b` at a frequency, in decibels.
pub(super) fn most(p: &[f32], b: usize, hz: f64, rate: Rate) -> f64 {
    let share = bands::shape(Kind::BandSplit, &split(p), b, hz, rate);
    20. * share.max(1e-4).xlog10() + (p[CEILINGS + b] + p[10]) as f64
}
/// A level against its ceiling, between a hard corner and a soft one that
/// starts at half of it.
#[inline]
fn corner(x: f32, soft: f32) -> f32 {
    let hard = x.clamp(-1., 1.);
    if soft == 0. {
        return hard;
    }
    let over = x.abs() - 0.5;
    let round = if over > 0. {
        (0.5 + 0.5 * (over * 2.).xtanh()).copysign(x)
    } else {
        x
    };
    hard + (round - hard) * soft
}

/// The gain that comes before a peak.
struct Early {
    wait: Wait,
    lowest: Lowest,
    back: f32,
    mean: Mean,
}
struct Band {
    over: Over,
    early: Option<Early>,
}
pub(super) struct Clipper {
    bands: Bands,
    each: [Band; 3],
    /// The bands before anything was done to them.
    plain: Wait,
    soft: f32,
    fresh: bool,
    shown: [f32; 3],
}
impl Clipper {
    pub fn new(p: &[f32], rate: Rate) -> Self {
        let n = ahead(p, rate);
        let early = || Early {
            wait: Wait::new(n),
            lowest: Lowest::new(n + 1),
            back: 1.,
            mean: Mean::new(n),
        };
        let band = |_| Band {
            over: Over::new(choice(p[9]), 0),
            early: (n > 0).then(early),
        };
        Self {
            bands: Bands::new(Kind::BandSplit, &split(p), rate),
            each: [0, 1, 2].map(band),
            plain: Wait::new(latency(p, rate)),
            soft: 0.,
            fresh: true,
            shown: [0.; 3],
        }
    }
}
impl Device for Clipper {
    fn tick(&mut self, p: &[f32], t: &Tick) {
        self.bands.tick(Kind::BandSplit, &split(p), t.rate);
    }
    fn run(&mut self, p: &Ramp, buf: &mut [f32], _: &Cue) {
        let aim = f32::from(choice(p.to[7]) == 1);
        let fade = if self.fresh { 1. } else { pole(p.rate, 5.) };
        self.fresh = false;
        let release = pole(p.rate, 60.);
        let fall = p.rate.ease(FALL);
        for (i, f) in buf.chunks_exact_mut(2).enumerate() {
            self.soft += (aim - self.soft) * fade;
            if (aim - self.soft).abs() < 1e-5 {
                self.soft = aim;
            }
            let soft = self.soft;
            let (input, output, mix) = (p.amp(1, i), p.amp(10, i), p.get(0, i));
            let mut wet = [0f32; 2];
            let mut dry = [0f32; 2];
            let split = self.bands.run([f[0], f[1]]);
            for (b, (x, band)) in split.into_iter().zip(&mut self.each).enumerate() {
                dry = [dry[0] + x[0], dry[1] + x[1]];
                let top = p.amp(CEILINGS + b, i);
                // Levels against the ceiling.
                let mut x = x.map(|x| x * input / top);
                let mut taken = 1.;
                if let Some(e) = &mut band.early {
                    let peak = x[0].abs().max(x[1].abs());
                    let want = if peak > 1. { peak.xpowf(-0.5) } else { 1. };
                    let low = e.lowest.push(want);
                    e.back = if low < e.back {
                        low
                    } else {
                        e.back + (low - e.back) * release
                    };
                    taken = e.mean.push(e.back as f64) as f32;
                    e.wait.run(&mut x);
                    x = x.map(|x| x * taken);
                }
                let peak = x[0].abs().max(x[1].abs());
                hold(&mut self.shown[b], fall, peak.max(1.) / taken - 1.);
                for ch in 0..2 {
                    let over = &mut band.over;
                    wet[ch] += over.run(ch, x[ch], &mut |v| corner(v, soft)) * top;
                }
            }
            self.plain.run(&mut dry);
            for ch in 0..2 {
                f[ch] = (dry[ch] + (wet[ch] - dry[ch]) * mix) * output;
            }
        }
        self.bands.rest();
    }
    fn show(&mut self, tap: &Tap) {
        for (b, over) in self.shown.iter().enumerate() {
            tap.level(b, -20. * (over + 1.).xlog10());
        }
    }
}
