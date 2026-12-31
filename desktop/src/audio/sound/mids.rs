// SPDX-License-Identifier: GPL-3.0-or-later
//! The companion of `passive.rs` for the middle of the spectrum: two wide
//! peaks that only raise, and between them a dip that only lowers.
use super::{
    kit::Cell,
    passive::{total, Slide},
    *,
};

const LOWS: &[&str] = &["200 Hz", "300 Hz", "500 Hz", "700 Hz", "1 kHz"];
const LOWS_HZ: [f32; 5] = [200., 300., 500., 700., 1e3];
const DIPS: &[&str] = &[
    "200 Hz", "300 Hz", "500 Hz", "700 Hz", "1 kHz", "1.5 kHz", "2 kHz", "3 kHz", "4 kHz", "5 kHz",
    "7 kHz",
];
const DIPS_HZ: [f32; 11] = [200., 300., 500., 700., 1e3, 1.5e3, 2e3, 3e3, 4e3, 5e3, 7e3];
const HIGHS: &[&str] = &["1.5 kHz", "2 kHz", "3 kHz", "4 kHz", "5 kHz"];
const HIGHS_HZ: [f32; 5] = [1.5e3, 2e3, 3e3, 4e3, 5e3];
pub(super) const SPECS: &[Spec] = &[
    MIX,
    pick("Low freq", LOWS, 1),
    lin("Low boost", 0., 12., 0., Db),
    pick("Dip freq", DIPS, 4),
    lin("Dip", -12., 0., 0., Db),
    pick("High freq", HIGHS, 2),
    lin("High boost", 0., 12., 0., Db),
    lin("Output", -24., 12., 0., Db),
];
/// Sharpness of the peaks and of the dip, which is wider.
const SHARP: [f64; 3] = [0.9, 0.65, 0.9];

fn slid(rate: Rate, p: &[f32], s: &mut [Slide; 3]) -> [f32; 3] {
    [
        s[0].to(rate, &LOWS_HZ, p[1]),
        s[1].to(rate, &DIPS_HZ, p[3]),
        s[2].to(rate, &HIGHS_HZ, p[5]),
    ]
}
fn tune(rate: Rate, p: &[f32], hz: [f32; 3], cells: &mut [Cell; 3]) {
    for (i, c) in cells.iter_mut().enumerate() {
        c.bell(rate, hz[i] as f64, p[2 + i * 2] as f64, SHARP[i]);
    }
}
/// The frequencies chosen: low peak, dip and high peak.
pub(super) fn chosen(p: &[f32]) -> [f32; 3] {
    slid(Rate::FILE, p, &mut [Slide::default(); 3])
}
/// Gain in decibels at a frequency, without mix and output.
pub(super) fn curve(p: &[f32], rate: Rate) -> impl Fn(f64) -> f64 {
    let mut cells = [Cell::default(); 3];
    tune(rate, p, chosen(p), &mut cells);
    move |hz| total(rate, &cells, hz)
}

pub(super) struct Mids {
    cells: [Cell; 3],
    slides: [Slide; 3],
    tuned: [f32; 6],
}
impl Mids {
    pub fn new() -> Self {
        Self {
            cells: Default::default(),
            slides: Default::default(),
            tuned: [f32::NAN; 6],
        }
    }
}
impl Device for Mids {
    fn tick(&mut self, p: &[f32], t: &Tick) {
        let hz = slid(t.rate, p, &mut self.slides);
        let now = [hz[0], hz[1], hz[2], p[2], p[4], p[6]];
        if self.tuned != now {
            self.tuned = now;
            tune(t.rate, p, hz, &mut self.cells);
        }
    }
    fn run(&mut self, p: &Ramp, buf: &mut [f32], _: &Cue) {
        for (i, f) in buf.chunks_exact_mut(2).enumerate() {
            let output = p.amp(7, i);
            for (ch, x) in f.iter_mut().enumerate() {
                let y = self.cells.iter_mut().fold(*x as f64, |x, c| c.run(ch, x));
                *x = y as f32 * output;
            }
        }
        self.cells.iter_mut().for_each(Cell::rest);
    }
}
