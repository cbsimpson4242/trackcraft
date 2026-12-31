// SPDX-License-Identifier: GPL-3.0-or-later
//! Two equalizers with one idea each: tilt the whole spectrum about a pivot,
//! or lift or lower one region of it.
use super::{
    kit::{on, Cell},
    *,
};

pub(super) const TILT: &[Spec] = &[
    MIX,
    lin("Tilt", -12., 12., 0., Db),
    log("Pivot", 100., 8000., 800., Hz),
    // How steeply the balance turns over at the pivot.
    log("Slope", 0.15, 0.9, 0.35, Number),
    lin("Output", -24., 12., 0., Db),
];
pub(super) const EMPHASIS: &[Spec] = &[
    MIX,
    log("Frequency", 20., 20000., 1000., Hz),
    lin("Gain", -24., 24., 0., Db),
    log("Octaves", 0.1, 5., 1., Number),
    // Only the region itself, to find it by ear.
    lin("Listen", 0., 1., 0., Switch),
    lin("Output", -24., 12., 0., Db),
];
/// Sharpness of a bell so many octaves wide.
fn sharp(octaves: f32) -> f64 {
    let w = 2f64.xpowf(octaves as f64);
    w.sqrt() / (w - 1.)
}
/// The filter of either device, and the gain beside it.
pub(super) fn filter(rate: Rate, kind: Kind, p: &[f32], cell: &mut Cell) -> f32 {
    if kind == Kind::Tilt {
        // A shelf passes its pivot at half its height in decibels.
        cell.shelf(rate, true, p[2] as f64, 2. * p[1] as f64, p[3] as f64);
        amp(-p[1])
    } else {
        cell.bell(rate, p[1] as f64, p[2] as f64, sharp(p[3]));
        1.
    }
}
/// Gain in decibels at a frequency, without mix and output.
pub(super) fn curve(kind: Kind, p: &[f32], rate: Rate) -> impl Fn(f64) -> f64 {
    let mut cell = Cell::default();
    let gain = filter(rate, kind, p, &mut cell) as f64;
    move |hz| {
        let w = std::f64::consts::TAU * hz / rate.f64();
        10. * (cell.power(w) * gain * gain).max(1e-12).xlog10()
    }
}

pub(super) struct Shape {
    kind: Kind,
    cell: Cell,
    alone: Cell,
    listen: f32,
    tuned: [f32; 3],
    fresh: bool,
}
impl Shape {
    pub fn new(kind: Kind) -> Self {
        Self {
            kind,
            cell: Cell::default(),
            alone: Cell::default(),
            listen: 0.,
            tuned: [f32::NAN; 3],
            fresh: true,
        }
    }
}
impl Device for Shape {
    fn tick(&mut self, p: &[f32], t: &Tick) {
        let now = [p[1], p[2], p[3]];
        if self.tuned != now {
            self.tuned = now;
            filter(t.rate, self.kind, p, &mut self.cell);
            if self.kind == Kind::Emphasis {
                self.alone.resonate(t.rate, p[1] as f64, sharp(p[3]));
            }
        }
    }
    fn run(&mut self, p: &Ramp, buf: &mut [f32], _: &Cue) {
        let tilt = self.kind == Kind::Tilt;
        let aim = f32::from(!tilt && on(p.to[4]));
        let fade = if self.fresh { 1. } else { pole(p.rate, 8.) };
        self.fresh = false;
        for (i, f) in buf.chunks_exact_mut(2).enumerate() {
            let output = p.amp(if tilt { 4 } else { 5 }, i);
            let level = if tilt { amp(-p.get(1, i)) } else { 1. };
            self.listen += (aim - self.listen) * fade;
            if (aim - self.listen).abs() < 1e-5 {
                self.listen = aim;
            }
            for (ch, x) in f.iter_mut().enumerate() {
                let mut y = self.cell.run(ch, *x as f64) as f32 * level;
                if !tilt {
                    let alone = self.alone.run(ch, *x as f64) as f32;
                    y += (alone - y) * self.listen;
                }
                *x = y * output;
            }
        }
        self.cell.rest();
        self.alone.rest();
    }
}
