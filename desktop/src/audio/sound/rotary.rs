// SPDX-License-Identifier: GPL-3.0-or-later
//! Rotary speaker: a horn and a drum turn at speeds of their own in front of
//! two microphones. Distance, level and tone all follow the angle.
use super::{
    kit::{choice, Cell, Tape},
    *,
};
use std::f32::consts::{FRAC_1_SQRT_2, PI, TAU};

pub(super) const SPECS: &[Spec] = &[
    MIX,
    pick("Speed", &["Brake", "Slow", "Fast"], 1),
    log("Slow rate", 0.1, 3., 0.8, Hz),
    log("Fast rate", 3., 12., 6.7, Hz),
    log("Inertia", 0.05, 10., 1.2, Seconds),
    lin("Horn", -60., 6., 0., Db),
    lin("Drum", -60., 6., 0., Db),
    log("Crossover", 300., 2000., 800., Hz),
    lin("Doppler", 0., 1., 0.6, Percent),
    lin("Tremble", 0., 1., 0.5, Percent),
    lin("Mic angle", 0., 1., 0.6, Percent),
    lin("Drive", 0., 24., 0., Db),
    lin("Output", -24., 12., 0., Db),
];

/// Turns a second the horn settles at.
pub(super) fn speed(p: &[f32]) -> f32 {
    [0., p[2], p[3]][choice(p[1]).min(2)]
}

struct Rotor {
    phase: f32,
    speed: f32,
    tape: Tape,
    tone: [f32; 2],
}
pub(super) struct Rotary {
    cross: [[Cell; 2]; 2],
    /// Horn, then drum.
    rotors: [Rotor; 2],
    aim: f32,
    tuned: f32,
    fresh: bool,
}
impl Rotary {
    pub fn new() -> Self {
        let rotor = |phase| Rotor {
            phase,
            speed: 0.,
            tape: Tape::new(512),
            tone: [0.; 2],
        };
        Self {
            cross: Default::default(),
            rotors: [rotor(0.), rotor(0.35)],
            aim: 0.,
            tuned: 0.,
            fresh: true,
        }
    }
}
/// Distance to the middle, and how far each rotor's mouth lies out, as time
/// in milliseconds.
const AWAY: f32 = 1.2;
const REACH: [f32; 2] = [0.45, 0.7];

impl Device for Rotary {
    fn tick(&mut self, p: &[f32], t: &Tick) {
        self.aim = speed(p);
        if self.tuned != p[7] {
            self.tuned = p[7];
            for (high, cells) in self.cross.iter_mut().enumerate() {
                for c in cells {
                    let q = std::f64::consts::FRAC_1_SQRT_2;
                    c.plain(t.rate, high == 1, p[7] as f64, q);
                }
            }
        }
        if self.fresh {
            // The drum is heavier and a little slower.
            self.rotors[0].speed = self.aim;
            self.rotors[1].speed = self.aim * 0.88;
            self.fresh = false;
        }
    }
    fn run(&mut self, p: &Ramp, buf: &mut [f32], _: &Cue) {
        let q = p.to;
        let turn = [0.4, 1.3].map(|k| pole(p.rate, q[4] * 1000. * k));
        let rate = p.rate.f32();
        for (i, f) in buf.chunks_exact_mut(2).enumerate() {
            let mut x = (f[0] + f[1]) * 0.5;
            let drive = p.get(11, i);
            if drive > 0. {
                let d = amp(drive);
                let warm = (x * d).xtanh() / d.sqrt();
                x += (warm - x) * (drive / 3.).min(1.);
            }
            let spread = p.get(10, i) * PI * 0.5;
            let mut out = [0f32; 2];
            for (n, r) in self.rotors.iter_mut().enumerate() {
                let aim = self.aim * [1., 0.88][n];
                r.speed = flush(r.speed + (aim - r.speed) * turn[n]);
                // They turn against each other.
                let step = r.speed / rate * [1., -1.][n];
                r.phase = (r.phase + step).rem_euclid(1.);
                let cells = &mut self.cross[1 - n];
                let part = cells.iter_mut().fold(x as f64, |x, c| c.run(0, x)) as f32;
                let level = match p.get(5 + n, i) {
                    v if v <= -59.9 => 0.,
                    v => amp(v),
                };
                for (ch, out) in out.iter_mut().enumerate() {
                    let side = if ch == 0 { -spread } else { spread };
                    // One when the mouth points at the microphone.
                    let facing = (TAU * r.phase + side).xcos();
                    let far = AWAY - REACH[n] * p.get(8, i) * facing;
                    let y = r.tape.read(far * rate / 1000., 0);
                    let toward = 0.5 + 0.5 * facing;
                    // Treble leaves the mouth in a narrower beam.
                    let open = 1. - p.get(9, i) * (1. - toward) * [0.75, 0.35][n];
                    r.tone[ch] = flush(r.tone[ch] + (y - r.tone[ch]) * p.rate.brisk(open.max(0.05)));
                    let loud = 1. - p.get(9, i) * (1. - toward) * [0.7, 0.45][n];
                    *out += r.tone[ch] * loud * level;
                }
                r.tape.write([part, part]);
            }
            let output = p.amp(12, i) * (1. + (1. - FRAC_1_SQRT_2) * p.get(9, i));
            f[0] = out[0] * output;
            f[1] = out[1] * output;
        }
        self.cross.iter_mut().flatten().for_each(Cell::rest);
    }
}
