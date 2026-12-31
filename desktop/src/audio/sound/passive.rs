// SPDX-License-Identifier: GPL-3.0-or-later
//! A wide equalizer for both ends of the spectrum, after circuits without
//! amplifying parts. The bass is raised and lowered by two shelves that do not
//! meet: the one that lowers begins higher up, which leaves a dip above the
//! bass when both are in use.
use super::{
    kit::{choice, Cell},
    *,
};

const LOWS: &[&str] = &["20 Hz", "30 Hz", "60 Hz", "100 Hz"];
const LOWS_HZ: [f32; 4] = [20., 30., 60., 100.];
const PEAKS: &[&str] = &[
    "3 kHz", "4 kHz", "5 kHz", "8 kHz", "10 kHz", "12 kHz", "16 kHz",
];
const PEAKS_HZ: [f32; 7] = [3e3, 4e3, 5e3, 8e3, 1e4, 1.2e4, 1.6e4];
const HIGHS: &[&str] = &["5 kHz", "10 kHz", "20 kHz"];
const HIGHS_HZ: [f32; 3] = [5e3, 1e4, 2e4];
pub(super) const SPECS: &[Spec] = &[
    MIX,
    pick("Low freq", LOWS, 2),
    lin("Low boost", 0., 14., 0., Db),
    lin("Low cut", -18., 0., 0., Db),
    pick("Peak freq", PEAKS, 3),
    lin("Peak boost", 0., 18., 0., Db),
    lin("Peak width", 0., 1., 0.5, Percent),
    pick("High freq", HIGHS, 1),
    lin("High cut", -16., 0., 0., Db),
    lin("Output", -24., 12., 0., Db),
];
/// Middles of the two bass shelves, over the frequency on the dial.
const RAISE: f32 = 2.2;
const LOWER: f32 = 6.6;

/// A frequency from a list, on its way to the one chosen now.
#[derive(Clone, Copy, Default)]
pub(super) struct Slide(f32);
impl Slide {
    /// `list` in hertz, `v` the position in it.
    pub fn to(&mut self, rate: Rate, list: &[f32], v: f32) -> f32 {
        let aim = list[choice(v).min(list.len() - 1)];
        if self.0 == 0. || (self.0 / aim).xln().abs() < 1e-3 {
            self.0 = aim;
        } else {
            self.0 *= (aim / self.0).xpowf(rate.ease(0.06));
        }
        self.0
    }
}
fn sharp(width: f32) -> f64 {
    // From a narrow peak to one of three octaves.
    2.6 * 0.16f64.xpowf(width as f64)
}
/// The four filters as they are set, with their frequencies in hertz.
pub(super) fn tune(rate: Rate, p: &[f32], hz: [f32; 3], cells: &mut [Cell; 4]) {
    let [low, peak, high] = hz;
    cells[0].gentle(rate, false, (low * RAISE) as f64, p[2] as f64);
    cells[1].gentle(rate, false, (low * LOWER) as f64, p[3] as f64);
    cells[2].bell(rate, peak as f64, p[5] as f64, sharp(p[6]));
    cells[3].gentle(rate, true, high as f64, p[8] as f64);
}
/// The frequencies chosen: bass, peak and treble.
pub(super) fn chosen(p: &[f32]) -> [f32; 3] {
    let mut s = [Slide::default(); 3];
    slid(Rate::FILE, p, &mut s)
}
fn slid(rate: Rate, p: &[f32], s: &mut [Slide; 3]) -> [f32; 3] {
    [
        s[0].to(rate, &LOWS_HZ, p[1]),
        s[1].to(rate, &PEAKS_HZ, p[4]),
        s[2].to(rate, &HIGHS_HZ, p[7]),
    ]
}
/// Gain in decibels at a frequency, without mix and output.
pub(super) fn curve(p: &[f32], rate: Rate) -> impl Fn(f64) -> f64 {
    let mut cells = [Cell::default(); 4];
    tune(rate, p, chosen(p), &mut cells);
    move |hz| total(rate, &cells, hz)
}
pub(super) fn total(rate: Rate, cells: &[Cell], hz: f64) -> f64 {
    let w = std::f64::consts::TAU * hz / rate.f64();
    let power: f64 = cells.iter().map(|c| c.power(w)).product();
    10. * power.max(1e-12).xlog10()
}

pub(super) struct Passive {
    cells: [Cell; 4],
    slides: [Slide; 3],
    tuned: [f32; 8],
}
impl Passive {
    pub fn new() -> Self {
        Self {
            cells: Default::default(),
            slides: Default::default(),
            tuned: [f32::NAN; 8],
        }
    }
}
impl Device for Passive {
    fn tick(&mut self, p: &[f32], t: &Tick) {
        let hz = slid(t.rate, p, &mut self.slides);
        let now = [hz[0], hz[1], hz[2], p[2], p[3], p[5], p[6], p[8]];
        if self.tuned != now {
            self.tuned = now;
            tune(t.rate, p, hz, &mut self.cells);
        }
    }
    fn run(&mut self, p: &Ramp, buf: &mut [f32], _: &Cue) {
        for (i, f) in buf.chunks_exact_mut(2).enumerate() {
            let output = p.amp(9, i);
            for (ch, x) in f.iter_mut().enumerate() {
                let y = self.cells.iter_mut().fold(*x as f64, |x, c| c.run(ch, x));
                *x = y as f32 * output;
            }
        }
        self.cells.iter_mut().for_each(Cell::rest);
    }
}
