// SPDX-License-Identifier: GPL-3.0-or-later
//! Where a signal stands in time and between the speakers.
//!
//! A track is moved earlier by stating a latency the device does not use: the
//! engine reads the track that far ahead, and what the device leaves of the
//! delay is how much earlier the signal is heard. `Look-ahead` sets how much of
//! that there is, and all moves within it are made while the track plays.
use super::{
    kit::{choice, whole, Cell, Tape},
    *,
};

pub const UNITS: &[&str] = &["Time", "Samples", "Beats"];
/// Look-ahead in milliseconds.
const AHEAD: [usize; 7] = [0, 5, 20, 50, 100, 250, 500];
/// Longest delay, so four beats need sixty of them a minute or more.
const SECONDS: usize = 4;

const MS: Grid = Grid {
    coarse: 1.,
    fine: 0.05,
    digits: 2,
    suffix: "ms",
};
const SAMPLES: Grid = Grid {
    coarse: 10.,
    fine: 1.,
    digits: 0,
    suffix: "smp",
};
/// A sixteenth, and a twelfth of one.
const BEAT: Grid = Grid {
    coarse: 0.25,
    fine: 1. / 48.,
    digits: 3,
    suffix: "beat",
};
pub(super) const NUDGE: &[Spec] = &[
    pick("Move by", UNITS, 0),
    lin("Time", -500., 500., 0., Steps(&MS)),
    lin("Samples", -24000., 24000., 0., Steps(&SAMPLES)),
    lin("Beats", -4., 4., 0., Steps(&BEAT)),
    pick("Side", &["Both", "Left", "Right"], 0),
    pick(
        "Look-ahead",
        &[
            "Off", "5 ms", "20 ms", "50 ms", "100 ms", "250 ms", "500 ms",
        ],
        4,
    )
    .fixed(),
];
/// Frames the device can move a signal ahead.
pub(super) fn latency(p: &[f32], rate: Rate) -> usize {
    whole(AHEAD[choice(p[5]).min(AHEAD.len() - 1)] * rate.usize() / 1000)
}
/// Frames the signal is asked to come late, or early below zero. A number of
/// samples is one at the rate of files, like all that a project holds.
pub fn wanted(p: &[f32], bpm: f64, rate: Rate) -> i64 {
    let frames = match choice(p[0]) {
        0 => p[1] as f64 * rate.f64() / 1000.,
        1 => p[2] as f64 * rate.times(),
        _ => p[3] as f64 * 60. * rate.f64() / bpm.max(1.),
    };
    frames.round() as i64
}
/// The same as far as it can be done.
pub fn moved(p: &[f32], bpm: f64, rate: Rate) -> i64 {
    let most = SECONDS * rate.usize();
    wanted(p, bpm, rate).clamp(-(latency(p, rate) as i64), most as i64)
}

pub(super) struct Nudge {
    tape: Tape,
    room: usize,
    want: [usize; 2],
    now: [usize; 2],
    old: [usize; 2],
    /// From zero at a change of place to one when it is done.
    fade: f32,
    fresh: bool,
}
impl Nudge {
    pub fn new(p: &[f32], rate: Rate) -> Self {
        let room = latency(p, rate);
        Self {
            tape: Tape::new(room + SECONDS * rate.usize() + 8),
            room,
            want: [room; 2],
            now: [room; 2],
            old: [room; 2],
            fade: 1.,
            fresh: true,
        }
    }
}
impl Device for Nudge {
    fn tick(&mut self, p: &[f32], t: &Tick) {
        let late = (self.room as i64 + moved(p, t.bpm, t.rate)) as usize;
        let side = choice(p[4]);
        self.want = [0, 1].map(|ch| if side == 2 - ch { self.room } else { late });
        if self.fresh {
            (self.now, self.old, self.fresh) = (self.want, self.want, false);
        }
    }
    fn run(&mut self, p: &Ramp, buf: &mut [f32], _: &Cue) {
        for f in buf.chunks_exact_mut(2) {
            self.tape.write([f[0], f[1]]);
            if self.fade >= 1. && self.now != self.want {
                // One place fades into the other, so nothing bends in pitch.
                (self.old, self.now, self.fade) = (self.now, self.want, 0.);
            }
            if self.fade < 1. {
                self.fade = (self.fade + 1. / (0.01 * p.rate.f32())).min(1.);
            }
            let t = self.fade * self.fade * (3. - 2. * self.fade);
            for (ch, x) in f.iter_mut().enumerate() {
                let now = self.tape.past(self.now[ch] + 1)[ch];
                *x = if t >= 1. {
                    now
                } else {
                    let old = self.tape.past(self.old[ch] + 1)[ch];
                    old + (now - old) * t
                };
            }
        }
    }
}

pub(super) const PLACES: &[Spec] = &[
    lin("Left to", -1., 1., -1., Number),
    lin("Right to", -1., 1., 1., Number),
    lin("Width", 0., 2., 1., Percent),
    lin("Mid to side", -1., 1., 0., Number),
    log("Mono below", 20., 500., 20., Hz),
    pick("Centre", &["-3 dB", "-6 dB", "0 dB"], 0),
    lin("Output", -24., 12., 0., Db),
];
/// Gains of one input channel into the left and right output.
fn pan(at: f32, law: usize) -> [f32; 2] {
    let t = (at.clamp(-1., 1.) + 1.) * 0.5;
    match law {
        // Exact at both ends, where sines are not.
        0 if t <= 0. => [1., 0.],
        0 if t >= 1. => [0., 1.],
        0 => {
            let (s, c) = (t * std::f32::consts::FRAC_PI_2).xsin_cos();
            [c, s]
        }
        1 => [1. - t, t],
        _ => [(2. - 2. * t).min(1.), (2. * t).min(1.)],
    }
}
/// Shares of the input's sides in each output, LL, RL, LR and RR, above the
/// frequency where the bottom is mono.
pub(super) fn matrix(p: &[f32]) -> [f32; 4] {
    let law = choice(p[5]);
    let (l, r) = (pan(p[0], law), pan(p[1], law));
    let mid = (1. - p[3]).min(1.);
    let side = (1. + p[3]).min(1.) * p[2];
    let (own, other) = ((mid + side) * 0.5, (mid - side) * 0.5);
    let g = amp(p[6]);
    [
        (own * l[0] + other * r[0]) * g,
        (other * l[0] + own * r[0]) * g,
        (own * l[1] + other * r[1]) * g,
        (other * l[1] + own * r[1]) * g,
    ]
}

pub(super) struct Places {
    cut: Cell,
    tuned: f32,
    mono: f32,
    /// The matrix at the last tick and at the next one.
    from: [f32; 4],
    to: [f32; 4],
    fresh: bool,
}
impl Places {
    pub fn new() -> Self {
        Self {
            cut: Cell::default(),
            tuned: 0.,
            mono: 0.,
            from: [0.; 4],
            to: [0.; 4],
            fresh: true,
        }
    }
}
impl Device for Places {
    fn tick(&mut self, p: &[f32], t: &Tick) {
        if self.tuned != p[4] {
            self.tuned = p[4];
            let q = std::f64::consts::FRAC_1_SQRT_2;
            self.cut.plain(t.rate, true, p[4] as f64, q);
        }
        self.from = self.to;
        let aim = matrix(p);
        if self.fresh {
            (self.from, self.to) = (aim, aim);
        }
        // A new law has other gains at once, so all of them take a while.
        let ease = t.rate.ease(0.3);
        for (now, aim) in self.to.iter_mut().zip(aim) {
            *now += (aim - *now) * ease;
            if (aim - *now).abs() < 1e-6 {
                *now = aim;
            }
        }
    }
    fn run(&mut self, p: &Ramp, buf: &mut [f32], _: &Cue) {
        let aim = f32::from(p.to[4] > 20.5);
        let fade = if self.fresh { 1. } else { pole(p.rate, 10.) };
        self.fresh = false;
        for (i, f) in buf.chunks_exact_mut(2).enumerate() {
            self.mono += (aim - self.mono) * fade;
            if (aim - self.mono).abs() < 1e-4 {
                self.mono = aim;
            }
            let side = (f[0] - f[1]) * 0.5;
            let above = self.cut.run(0, side as f64) as f32;
            let change = (above - side) * self.mono;
            let (l, r) = (f[0] + change, f[1] - change);
            let t = (p.at + i + 1) as f32 / TICK as f32;
            let g = |n: usize| self.from[n] + (self.to[n] - self.from[n]) * t;
            f[0] = l * g(0) + r * g(1);
            f[1] = l * g(2) + r * g(3);
        }
        self.cut.rest();
    }
}
