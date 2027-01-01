// SPDX-License-Identifier: GPL-3.0-or-later
//! Parts of the delays: where the tape is read, and what the sound meets on its
//! way round.
use super::*;

/// How long one place of the tape gives way to another.
fn fading(rate: Rate) -> f32 {
    0.04 * rate.f32()
}
/// Overlap of two reversed pieces.
fn joining(rate: Rate) -> f64 {
    0.012 * rate.f64()
}

/// Reads a tape backwards, one piece after the other. A piece is as long as the
/// delay, and pieces begin where the timeline has multiples of that.
#[derive(Clone, Copy, Default)]
struct Turn {
    /// Frames since this piece and the one before began.
    now: f64,
    old: f64,
    /// How far the new piece has taken over.
    fade: f32,
    length: f64,
}
impl Turn {
    fn begin(&mut self, at: f64) {
        (self.old, self.now, self.fade) = (self.now, at, 0.);
    }
    fn tick(&mut self, length: f64, t: &Tick) {
        let length = length.max(8.);
        let due = (t.frame as f64 + t.origin).rem_euclid(length);
        if t.jumped {
            // The first frame comes right after this.
            (self.now, self.fade) = (due - 1., 1.);
        } else if self.length == length && self.fade >= 1. {
            // After a change of length or tempo the pieces fall in step again.
            let off = (self.now + 1. - due).abs();
            if off.min(length - off) > 2. {
                self.begin(due - 1.);
            }
        }
        self.length = length;
    }
    fn step(&mut self, join: f64) {
        self.now += 1.;
        self.old += 1.;
        if self.now >= self.length {
            self.begin(self.now - self.length);
        }
        if self.fade < 1. {
            let join = join.min(self.length * 0.4) as f32;
            self.fade = (self.fade + 1. / join.max(1.)).min(1.);
        }
    }
    /// The tape moves one way and the head the other, twice as far apart.
    fn read(&self, tape: &Tape, sway: f64, ch: usize, nearest: f64, behind: usize) -> f32 {
        let at = |place: f64| {
            let d = (place.round() * 2. + 3. + sway).max(nearest);
            tape.behind(d, behind, ch)
        };
        let new = at(self.now);
        if self.fade < 1. {
            let old = at(self.old);
            old + (new - old) * smooth(self.fade)
        } else {
            new
        }
    }
}
pub(super) fn smooth(t: f32) -> f32 {
    t * t * (3. - 2. * t)
}

/// The places at which a tape is read, one for each time of the delay.
pub(super) struct Heads {
    /// Wanted and present delays in frames.
    pub aim: [f64; TAPS],
    now: [f64; TAPS],
    /// The delay that a new one takes over from, and how far it has.
    old: [f64; TAPS],
    fade: [f32; TAPS],
    turns: [Turn; TAPS],
    /// Nothing is read closer to the end of the tape than this.
    pub nearest: f64,
    /// How much sooner the tape is read, for what still has to go through
    /// devices, and how many frames have been written since the one that it is
    /// read for. Both are zero on the plain way; see `late.rs`.
    pub early: f64,
    pub behind: usize,
    fresh: bool,
    /// Share of the way with every frame, step of a crossfade, and the overlap
    /// of reversed pieces.
    glide: f64,
    step: f32,
    join: f64,
}
impl Heads {
    pub fn new(rate: Rate) -> Self {
        Self {
            aim: [0.; TAPS],
            now: [0.; TAPS],
            old: [0.; TAPS],
            fade: [1.; TAPS],
            turns: [Turn::default(); TAPS],
            nearest: 3.,
            early: 0.,
            behind: 0,
            fresh: true,
            glide: pole64(rate, 90.),
            step: 1. / fading(rate),
            join: joining(rate),
        }
    }
    /// `exact` are the lengths before they were rounded to frames.
    pub fn tick(&mut self, exact: [f64; TAPS], t: &Tick) {
        for (turn, length) in self.turns.iter_mut().zip(exact) {
            // Pieces end where the tape does.
            turn.tick(length.min((SECONDS * t.rate.usize() * 5 / 8) as f64), t);
        }
        if self.fresh {
            self.now = self.aim;
            self.fresh = false;
        }
    }
    /// Go on by a frame: `cut` jumps to a new delay in a crossfade, otherwise
    /// the head travels there.
    pub fn step(&mut self, cut: bool, turned: bool) {
        if cut {
            for i in 0..TAPS {
                if self.fade[i] >= 1. && self.now[i] != self.aim[i] {
                    self.old[i] = self.now[i];
                    self.now[i] = self.aim[i];
                    self.fade[i] = 0.;
                }
            }
        } else {
            let glide = self.glide;
            for (now, aim) in self.now.iter_mut().zip(&self.aim) {
                *now += (aim - *now) * glide;
                if (aim - *now).abs() < 1e-3 {
                    *now = *aim;
                }
            }
        }
        for fade in self.fade.iter_mut().filter(|f| **f < 1.) {
            *fade = (*fade + self.step).min(1.);
        }
        if turned {
            self.turns.iter_mut().for_each(|t| t.step(self.join));
        }
    }
    #[inline]
    fn at(&self, tape: &Tape, i: usize, ch: usize, place: impl Fn(f64) -> f64) -> f32 {
        let new = tape.behind(place(self.now[i]), self.behind, ch);
        if self.fade[i] < 1. {
            let old = tape.behind(place(self.old[i]), self.behind, ch);
            old + (new - old) * smooth(self.fade[i])
        } else {
            new
        }
    }
    #[inline]
    pub fn read(&self, tape: &Tape, i: usize, sway: [f32; 2], ch: usize) -> f32 {
        self.at(tape, i, ch, |d| {
            (d - self.early + sway[ch] as f64).max(self.nearest)
        })
    }
    pub fn reversed(&self, tape: &Tape, i: usize, sway: [f32; 2], ch: usize) -> f32 {
        self.turns[i].read(tape, sway[ch] as f64, ch, self.nearest, self.behind)
    }
    /// What came a round ago, frame for frame.
    pub fn held(&self, tape: &Tape, i: usize, ch: usize) -> f32 {
        let still = self.now[i] == self.aim[i];
        let place = |d: f64| if still { d.round() } else { d };
        self.at(tape, i, ch, |d| place(d).max(self.nearest))
    }
}

/// Four allpasses, long enough to turn a repeat into a cloud.
pub(super) struct Cloud {
    lines: [Box<[[f32; 2]]>; 4],
    at: [usize; 4],
    /// The size in use, and how much of it is heard.
    size: usize,
    share: f32,
    /// Lengths of the lines, how much later the right side is, and the step in
    /// which it comes and goes.
    sizes: [[usize; 4]; 2],
    aside: [usize; 4],
    step: f32,
}
const SIZES: [[usize; 4]; 2] = [[367, 811, 1277, 1931], [1583, 2903, 4349, 6491]];
impl Cloud {
    pub fn new(rate: Rate) -> Self {
        Self {
            // The right side is as much as 37 frames later.
            lines: SIZES[1].map(|n| vec![[0.; 2]; rate.of(n + 37) + 1].into()),
            at: [0; 4],
            size: 0,
            share: 0.,
            sizes: SIZES.map(|s| s.map(|n| rate.of(n))),
            aside: [0, 1, 2, 3].map(|i| rate.of(13 + i * 8)),
            step: 1. / (0.015 * rate.f32()),
        }
    }
    /// `size` counts from one, zero is none.
    #[inline]
    pub fn run(&mut self, x: [f32; 2], size: usize) -> [f32; 2] {
        if size == 0 && self.share == 0. {
            return x;
        }
        let step = self.step;
        if self.share == 0. {
            self.size = size.min(2) - 1;
            self.lines.iter_mut().for_each(|l| l.fill([0.; 2]));
        }
        self.share = if size == self.size + 1 {
            (self.share + step).min(1.)
        } else {
            (self.share - step).max(0.)
        };
        let mut y = x;
        for (i, (line, at)) in self.lines.iter_mut().zip(&mut self.at).enumerate() {
            let len = line.len();
            let n = self.sizes[self.size][i];
            let mut put = [0.; 2];
            for ch in 0..2 {
                let old = line[(*at + len - n - ch * self.aside[i]) % len][ch];
                let g = 0.62;
                put[ch] = flush(y[ch] - g * old);
                y[ch] = old + g * put[ch];
            }
            line[*at] = put;
            *at = (*at + 1) % len;
        }
        [0, 1].map(|ch| x[ch] + (y[ch] - x[ch]) * smooth(self.share))
    }
}

/// The filters and the bend that every round goes through.
pub(super) struct Back {
    pub cuts: [Cell; 2],
    smear: [Smear; 2],
    cloud: Cloud,
    pub veil: Veil,
}
/// What `Back` does, on one frame.
#[derive(Clone, Copy)]
pub(super) struct Way {
    pub low: bool,
    pub high: bool,
    pub diffusion: f32,
    pub drive: f32,
    pub cloud: usize,
    /// Takes the place of the cloud, if it is not zero.
    pub veil: usize,
}
impl Back {
    pub fn new(rate: Rate) -> Self {
        Self {
            cuts: Default::default(),
            smear: [Smear::new(0, rate), Smear::new(1, rate)],
            cloud: Cloud::new(rate),
            veil: Veil::new(rate),
        }
    }
    #[inline]
    pub fn run(&mut self, mut v: [f32; 2], w: Way) -> [f32; 2] {
        for ch in 0..2 {
            let mut x = v[ch] as f64;
            if w.low {
                x = self.cuts[0].run(ch, x);
            }
            if w.high {
                x = self.cuts[1].run(ch, x);
            }
            let x = x as f32;
            // Always runs, so turning it up finds it filled.
            let soft = self.smear[ch].run(x, 0.62 * w.diffusion);
            let mut y = x + (soft - x) * (w.diffusion * 12.).min(1.);
            if w.drive > 0. {
                // Never louder than it came, so the loop stays tame.
                let d = amp(w.drive);
                let warm = (y * d).xtanh() / d;
                y += (warm - y) * (w.drive / 2.).min(1.);
            }
            v[ch] = y;
        }
        let v = self.cloud.run(v, if w.veil > 0 { 0 } else { w.cloud });
        self.veil.run(v, w.veil)
    }
}

/// Keeps a loop that gains on every round at a level, without a constant part.
pub(super) struct Guard {
    level: f32,
    constant: [f32; 2],
    /// How fast the constant part is found, and what the level keeps.
    find: f32,
    keep: f32,
}
/// The highest level that comes out of it.
pub(super) const CEILING: f32 = 0.7;
impl Guard {
    pub fn new(rate: Rate) -> Self {
        Self {
            level: 0.,
            constant: [0.; 2],
            find: rate.ease(1.3e-3),
            keep: 1. - rate.ease(1.4e-4),
        }
    }
    #[inline]
    pub fn run(&mut self, mut x: [f32; 2], boost: f32) -> [f32; 2] {
        // All of it is there before the loop can gain at all.
        let share = (boost / 0.15).min(1.);
        let y = [0, 1].map(|ch| {
            let c = &mut self.constant[ch];
            *c = flush(*c + (x[ch] - *c) * self.find);
            x[ch] - *c
        });
        let peak = y[0].abs().max(y[1].abs());
        self.level = flush(peak.max(self.level * self.keep));
        let gain = (CEILING / self.level.max(CEILING)).min(1.);
        for ch in 0..2 {
            x[ch] += (y[ch] * gain - x[ch]) * share;
        }
        x
    }
}
