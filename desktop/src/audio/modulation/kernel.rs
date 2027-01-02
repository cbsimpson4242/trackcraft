// SPDX-License-Identifier: GPL-3.0-or-later
//! What each kind of modulator gives at a frame.
//!
//! A `State` is moved on by any number of frames at once and then read. How
//! the way is divided makes no difference while the settings stand still, so
//! the size of a block never changes the outcome.
use super::{eased, fine, kinds::OUTS, Kind, STAGE_EACH, STAGE_HEAD, STEP_HEAD};
use crate::audio::exact::Exact;
use crate::{
    audio::{automation::ease, modular::dsp::Table},
    session::{carried::Carry, notefx, rate::Rate},
};

mod later;
pub use later::{chance, corner, lined, Tag};
#[cfg(test)]
pub use later::{curve, scan};

/// Beats of the lengths a modulator can follow.
pub struct Lengths;
impl Lengths {
    pub fn beats(i: f32) -> f64 {
        let last = notefx::RATES.len() - 1;
        let ticks = notefx::RATES[(i.max(0.) as usize).min(last)].0;
        ticks as f64 / crate::session::PPQ as f64
    }
}

/// The place in the song a state is moved to.
#[derive(Clone, Copy, Debug, Default)]
pub struct Moment {
    /// Timeline frame and beat.
    pub frame: f64,
    pub beat: f64,
    /// Beats in one frame here.
    pub tempo: f64,
    /// How that grows from frame to frame on a ramp of the tempo, as a share.
    pub bend: f64,
}
impl Moment {
    /// Beats in the last `frames` before it.
    pub fn gone(&self, frames: f64) -> f64 {
        if self.bend == 0. {
            return frames * self.tempo;
        }
        -(-self.bend * frames).xexp_m1() * self.tempo / self.bend
    }
    /// The same stretch in frames as long as those here.
    fn even(&self, frames: f64) -> f64 {
        match self.bend == 0. {
            true => frames,
            false => self.gone(frames) / self.tempo,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Stage {
    #[default]
    Idle,
    /// The key is down, and the first stage has not begun.
    Wait,
    /// Of the settings of the kind, by number.
    Run(u8),
    /// The key is still down and nothing moves.
    Held,
    Release,
}

/// Everything a modulator remembers.
#[derive(Clone, Copy, Debug)]
pub struct State {
    /// The rate that its frames are counted at.
    own: Rate,
    stage: Stage,
    /// Share of the stage that has passed, and the level it began at.
    t: f32,
    from: f32,
    /// Where it is, for all that move towards something.
    level: f32,
    /// Cycles passed, or how far those of the song have been moved.
    phase: f64,
    /// Cycles in one frame or beat when it was last looked at, and which.
    rate: f64,
    beats: bool,
    /// Frames since it was started over.
    age: f64,
    pub key: f32,
    velocity: f32,
    lift: Option<f32>,
    /// How fast the key will come up, if the note says so.
    known: Option<f32>,
    /// Pressure and timbre of the note.
    touch: [f32; 2],
    gate: bool,
    seed: u32,
    /// What only the later kinds need.
    more: later::More,
}
impl Default for State {
    fn default() -> Self {
        Self::at(Rate::default())
    }
}
impl State {
    /// One whose frames are counted at this rate.
    pub fn at(own: Rate) -> Self {
        Self {
            own,
            stage: Stage::Idle,
            t: 0.,
            from: 0.,
            level: 0.,
            phase: 0.,
            rate: f64::NAN,
            beats: false,
            age: 0.,
            key: 60.,
            velocity: 0.,
            lift: None,
            known: None,
            touch: [0.; 2],
            gate: false,
            seed: 0,
            more: later::More::at(own),
        }
    }
}

/// An even number from 0 to 1 that is always the same for these two.
fn draw(seed: u32, i: i64) -> f32 {
    let h = notefx::hash(seed as u64, i as u64);
    ((h >> 40) as f64 / (1u64 << 24) as f64) as f32
}
fn soft(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
/// Frames of a time setting. The shortest one counts as none.
fn frames(ms: f32, rate: Rate) -> f32 {
    if ms <= super::LEAST {
        0.
    } else {
        rate.ms(ms)
    }
}
/// A shape at a place in its cycle, from -1 to 1. Random ones count cycles.
pub fn shape(kind: usize, cycles: f64, width: f32, seed: u32) -> f32 {
    let p = cycles.rem_euclid(1.) as f32;
    let i = cycles.floor() as i64;
    match kind {
        0 => (std::f32::consts::TAU * p).xsin(),
        1 => 1. - 4. * ((p + 0.25).fract() - 0.5).abs(),
        2 => 2. * p - 1.,
        3 => 1. - 2. * p,
        4 => {
            if p < width {
                1.
            } else {
                -1.
            }
        }
        5 => 2. * draw(seed, i) - 1.,
        _ => 2. * lerp(draw(seed, i - 1), draw(seed, i), soft(p)) - 1.,
    }
}
/// Which of `count` steps comes at place `i`: forward, backward, there and back
/// or at random.
fn order(way: usize, i: i64, count: i64, seed: u32) -> usize {
    let i = match way {
        0 => i.rem_euclid(count),
        1 => count - 1 - i.rem_euclid(count),
        2 if count > 1 => {
            let way = i.rem_euclid(2 * count - 2);
            way.min(2 * count - 2 - way)
        }
        2 => 0,
        _ => ((draw(seed, i) * count as f32) as i64).min(count - 1),
    };
    i as usize
}
fn ranged(x: f32, unipolar: f32) -> f32 {
    if unipolar >= 0.5 {
        (x + 1.) / 2.
    } else {
        x
    }
}

/// Attack, hold, decay and release in frames, and the held level.
struct Hill {
    wait: f32,
    lens: [f32; 3],
    sustain: f32,
    release: f32,
    up: f32,
    down: f32,
}
impl Hill {
    fn new(kind: Kind, p: &[f32], rate: Rate) -> Self {
        let frames = |ms: f32| frames(ms, rate);
        match kind {
            Kind::Adsr => Self {
                wait: frames(p[6]),
                lens: [frames(p[0]), 0., frames(p[1])],
                sustain: p[2],
                release: frames(p[3]),
                up: p[4],
                down: p[5],
            },
            _ => Self {
                wait: frames(p[7]),
                lens: [frames(p[0]), frames(p[1]), frames(p[2])],
                sustain: p[3],
                release: frames(p[4]),
                up: p[5],
                down: p[6],
            },
        }
    }
    fn level(&self, s: &State) -> f32 {
        match s.stage {
            Stage::Idle => 0.,
            Stage::Wait => s.from,
            Stage::Run(0) => lerp(s.from, 1., ease(s.t, self.up)),
            Stage::Run(1) => 1.,
            Stage::Run(_) => lerp(1., self.sustain, ease(s.t, self.down)),
            Stage::Held => self.sustain,
            Stage::Release => lerp(s.from, 0., ease(s.t, self.down)),
        }
    }
    fn next(&self, stage: Stage) -> Stage {
        match stage {
            Stage::Wait => Stage::Run(0),
            Stage::Run(i) if i < 2 => Stage::Run(i + 1),
            Stage::Run(_) => Stage::Held,
            _ => Stage::Idle,
        }
    }
    fn len(&self, stage: Stage) -> Option<f32> {
        match stage {
            Stage::Wait => Some(self.wait),
            Stage::Run(i) => Some(self.lens[i as usize]),
            Stage::Release => Some(self.release),
            _ => None,
        }
    }
    /// Where a new note begins.
    fn first(&self) -> Stage {
        if self.wait > 0. {
            Stage::Wait
        } else {
            Stage::Run(0)
        }
    }
}
/// The long envelope.
struct Path<'a>(&'a [f32], Rate);
impl Path<'_> {
    fn count(&self) -> usize {
        self.0[0] as usize + 1
    }
    fn each(&self, i: u8) -> &[f32] {
        &self.0[STAGE_HEAD + i as usize * STAGE_EACH..][..STAGE_EACH]
    }
    fn level(&self, s: &State) -> f32 {
        match s.stage {
            Stage::Idle | Stage::Wait => 0.,
            Stage::Run(i) => {
                let e = self.each(i);
                lerp(s.from, e[1], ease(s.t, e[2]))
            }
            Stage::Held => self.each(self.count() as u8 - 1)[1],
            Stage::Release => lerp(s.from, 0., ease(s.t, self.0[7])),
        }
    }
    fn next(&self, s: &State) -> Stage {
        let Stage::Run(i) = s.stage else {
            return Stage::Idle;
        };
        let last = self.count() - 1;
        let (from, to) = (self.0[3] as usize, (self.0[4] as usize).min(last));
        let on = match self.0[2] as usize {
            0 => false,
            1 => s.gate,
            _ => true,
        };
        if on && i as usize == to && from <= to {
            Stage::Run(from as u8)
        } else if i as usize >= last {
            Stage::Held
        } else {
            Stage::Run(i + 1)
        }
    }
    fn len(&self, stage: Stage) -> Option<f32> {
        match stage {
            // A loop of stages without any length must still get on.
            Stage::Run(i) => Some(frames(self.each(i)[0], self.1).max(1.)),
            Stage::Release => Some(frames(self.0[6], self.1)),
            _ => None,
        }
    }
}

impl State {
    /// Cycles of a setting in hertz or in beats, by the place in the song. A
    /// rate that changes goes on from where it is.
    fn song(&mut self, now: &Moment, beats: bool, rate: f64) {
        let at = |beats: bool| if beats { now.beat } else { now.frame / self.own.f64() };
        if self.rate.is_nan() || self.beats != beats {
            self.phase = 0.;
        } else if self.rate != rate {
            self.phase += at(beats) * (self.rate - rate);
        }
        (self.rate, self.beats) = (rate, beats);
    }
    fn cycles(&self, now: &Moment, noted: bool) -> f64 {
        if noted {
            return self.phase;
        }
        let at = if self.beats { now.beat } else { now.frame / self.own.f64() };
        at * self.rate + self.phase
    }
    /// Move the clock of a repeating kind.
    fn turn(&mut self, now: &Moment, dt: f32, noted: bool, beats: bool, rate: f64) {
        if noted {
            self.phase += match beats {
                true if now.bend != 0. => now.gone(dt as f64) * rate,
                true => dt as f64 * now.tempo * rate,
                false => dt as f64 * (1. / self.own.f64()) * rate,
            };
            (self.rate, self.beats) = (rate, beats);
        } else {
            self.song(now, beats, rate);
        }
    }
    fn frames(&self, ms: f32) -> f32 {
        frames(ms, self.own)
    }
    /// Move on by `dt` frames, up to `now`. `heard` has the peaks of these
    /// frames for a follower.
    pub fn advance(&mut self, kind: Kind, p: &[f32], now: &Moment, dt: f32, heard: &[f32]) {
        self.advance_on(None, kind, p, now, dt, heard);
    }
    /// The same with a wavetable, for the kind that can read one.
    pub fn advance_on(
        &mut self,
        table: Option<&Table>,
        kind: Kind,
        p: &[f32],
        now: &Moment,
        dt: f32,
        heard: &[f32],
    ) {
        self.age += dt as f64;
        match kind {
            Kind::Lfo => {
                let beats = p[1] >= 0.5;
                let rate = match beats {
                    true if p[fine::OWN] >= 1. / 64. => 1. / p[fine::OWN] as f64,
                    true => 1. / Lengths::beats(p[3]),
                    false => p[2] as f64,
                };
                self.turn(now, dt, p[7] >= 0.5, beats, rate);
            }
            Kind::Steps => {
                self.turn(now, dt, p[5] >= 0.5, true, 1. / Lengths::beats(p[1]));
            }
            Kind::Random => {
                let beats = p[0] >= 0.5;
                let rate = match beats {
                    true if p[eased::LENGTH] >= 1. / 64. => 1. / p[eased::LENGTH] as f64,
                    true => 1. / Lengths::beats(p[2]),
                    false => p[1] as f64,
                };
                self.turn(now, dt, p[5] >= 0.5, beats, rate);
            }
            Kind::Adsr | Kind::Ahdsr => {
                let hill = Hill::new(kind, p, self.own);
                self.run(dt, |s| hill.len(s.stage), |s| hill.next(s.stage));
            }
            Kind::Stages => {
                let path = Path(p, self.own);
                let mut left = dt;
                while let Some(len) = path.len(self.stage).filter(|_| left > 0.) {
                    let need = (1. - self.t) * len;
                    if left < need {
                        self.t += left / len;
                        break;
                    }
                    left -= need;
                    let at = match self.stage {
                        Stage::Run(i) => path.each(i)[1],
                        _ => 0.,
                    };
                    (self.stage, self.t, self.from) = (path.next(self), 0., at);
                }
            }
            Kind::Follower if p[6] >= 0.5 => self.averaged(p, heard),
            Kind::Follower => {
                self.more.meter(heard);
                if let Some(ways) = super::shapes::Ways::new(p, self.own) {
                    let all = heard.iter();
                    self.level = all.fold(self.level, |level, x| ways.follow(level, *x));
                    return;
                }
                let pole = |ms: f32| 1. - (-1000. / (ms * self.own.f32())).xexp();
                let rates = [pole(p[1]), pole(p[2])];
                for x in heard {
                    let rate = rates[usize::from(*x <= self.level)];
                    self.level += (x - self.level) * rate;
                }
                if self.level < 1e-15 {
                    self.level = 0.;
                }
            }
            Kind::Gate | Kind::Button => {
                let (on, rise, fall) = match kind {
                    Kind::Gate => (self.gate, p[0], p[1]),
                    _ => (p[0] >= 0.5, p[1], p[2]),
                };
                let (to, len) = if on {
                    (1., self.frames(rise))
                } else {
                    (0., self.frames(fall))
                };
                // A button stood where it is before anything was heard.
                let first = kind == Kind::Button && self.rate.is_nan();
                self.rate = 0.;
                let step = if len > 0. && !first { dt / len } else { 1. };
                self.level += (to - self.level).clamp(-step, step);
            }
            Kind::Midi => {
                let to = if p[0] == 1. { p[3] * 2. - 1. } else { p[3] };
                self.glide(to, p[4], dt);
            }
            Kind::Pressure => self.glide(self.touch[0].clamp(0., 1.), p[1], dt),
            Kind::Timbre => self.glide(self.touch[1].clamp(-1., 1.), p[0], dt),
            _ => self.advance_later(table, kind, p, now, dt, heard),
        }
    }
    /// Move towards a value, two thirds of the way in `ms`.
    fn glide(&mut self, to: f32, ms: f32, dt: f32) {
        let len = self.frames(ms);
        if len <= 0. || self.rate.is_nan() {
            // It stood there before anything was heard.
            (self.level, self.rate) = (to, 0.);
        } else {
            self.level = to + (self.level - to) * (-dt / len).xexp();
        }
    }
    /// Go through stages of known lengths.
    fn run(
        &mut self,
        mut left: f32,
        len: impl Fn(&Self) -> Option<f32>,
        next: impl Fn(&Self) -> Stage,
    ) {
        while let Some(len) = len(self) {
            let need = (1. - self.t) * len;
            if left < need {
                self.t += left / len;
                return;
            }
            left -= need;
            (self.stage, self.t) = (next(self), 0.);
        }
    }
    /// Work the maths out, where this is one of the kinds that take others in.
    pub fn combine(&mut self, p: &[f32], [a, b]: [f32; 2], dt: f32) -> f32 {
        match p[0] as usize {
            0 => a + b,
            1 => a * b,
            2 => a.min(b),
            3 => a.max(b),
            4 => lerp(a, b, p[1]),
            5 => {
                let steps = p[2] + 1.;
                ((a + b) * steps).round() / steps
            }
            _ => {
                self.glide(a + b, p[3], dt);
                self.level
            }
        }
    }
    /// Everything it gives now.
    #[cfg(test)]
    pub fn give(&self, kind: Kind, p: &[f32], now: &Moment, own: u32, out: &mut [f32]) {
        self.give_on(None, kind, p, now, own, out);
    }
    /// The same with a wavetable, for the kind that can read one.
    pub fn give_on(
        &self,
        table: Option<&Table>,
        kind: Kind,
        p: &[f32],
        now: &Moment,
        own: u32,
        out: &mut [f32],
    ) {
        if !self.give_later(table, kind, p, now, own, out) {
            for (y, x) in out.iter_mut().zip(self.read(kind, p, now, own)) {
                *y = x;
            }
        }
    }
    /// How far an LFO that fades in has come.
    pub(super) fn faded(&self, ms: f32) -> f32 {
        match self.frames(ms) {
            n if n > 0. => (self.age as f32 / n).min(1.),
            _ => 1.,
        }
    }
    /// The wave of an LFO that goes with the song, on any frame near its last
    /// tick. Its sine is worked out in full.
    pub(super) fn trace(&self, p: &[f32], now: &Moment, own: u32) -> f32 {
        let cycles = self.cycles(now, false) + p[4] as f64;
        let x = match p[0] as usize {
            0 => (cycles * std::f64::consts::TAU).xsin() as f32,
            kind => shape(kind, cycles, p[5], own),
        };
        ranged(x, p[6])
    }
    /// What it gives now. A pad gives two values, and the first two of others
    /// that have more are here.
    pub fn read(&self, kind: Kind, p: &[f32], now: &Moment, own: u32) -> [f32; 2] {
        let one = |x: f32| [x, 0.];
        // Notes that start it over each draw numbers of their own.
        let seed = |noted: bool| if noted { own ^ self.seed } else { own };
        match kind {
            Kind::Lfo => {
                let noted = p[7] >= 0.5;
                let cycles = self.cycles(now, noted) + p[4] as f64;
                let x = shape(p[0] as usize, cycles, p[5], seed(noted));
                one(ranged(x, p[6]) * self.faded(p[8]))
            }
            Kind::Adsr | Kind::Ahdsr => one(Hill::new(kind, p, self.own).level(self)),
            Kind::Stages => one(Path(p, self.own).level(self)),
            Kind::Steps => {
                let noted = p[5] >= 0.5;
                let cycles = self.cycles(now, noted);
                let count = p[0] as i64 + 1;
                let level = |i: i64| {
                    let i = order(p[3] as usize, i, count, seed(noted));
                    p[STEP_HEAD + i]
                };
                let (i, f) = (cycles.floor() as i64, cycles.rem_euclid(1.) as f32);
                let mut x = level(i);
                // The first step after a note has none to come from.
                if f < p[2] && !(noted && i == 0) {
                    x = lerp(level(i - 1), x, f / p[2]);
                }
                one(ranged(2. * x - 1., p[4]))
            }
            Kind::Random if p[eased::FIXED] >= 0.5 && p[5] < 0.5 => {
                // Counted from one, as nothing stands for numbers of its own.
                let seed = p[eased::FIXED].round() as u32 - 1;
                let x = eased::series(seed, self.cycles(now, false), p[3]);
                one(if p[4] >= 0.5 { (x + 1.) / 2. } else { x })
            }
            Kind::Random => {
                let noted = p[5] >= 0.5;
                let own = own ^ (p[6] as u32).wrapping_mul(0x9E37_79B9);
                let x = if noted {
                    // One number for each note, on the way from the last one.
                    let to = draw(own ^ self.seed, 0);
                    let t = if p[3] > 0. {
                        soft(self.phase as f32 / p[3])
                    } else {
                        1.
                    };
                    lerp(self.from, to, t)
                } else {
                    let cycles = self.cycles(now, false);
                    let (i, f) = (cycles.floor() as i64, cycles.rem_euclid(1.) as f32);
                    let x = draw(own, i);
                    if f < p[3] {
                        lerp(draw(own, i - 1), x, soft(f / p[3]))
                    } else {
                        x
                    }
                };
                one(ranged(2. * x - 1., p[4]))
            }
            Kind::Follower => one((self.level * 10f32.xpowf(p[3] / 20.)).min(1.)),
            Kind::Macro => one(ranged(2. * p[0] - 1., p[1])),
            Kind::Pad => [0, 1].map(|i| ranged(2. * p[i] - 1., p[2])),
            Kind::Velocity => one(ease(self.velocity, p[0])),
            Kind::Pressure => one(ease(self.level.clamp(0., 1.), p[0])),
            Kind::Timbre => one(self.level),
            Kind::Key => one(super::keyed::value(p, self.key)),
            Kind::Lift => one(self.lift.unwrap_or(p[0])),
            Kind::Button | Kind::Gate | Kind::Midi | Kind::Maths => one(self.level),
            _ => {
                let mut out = [0.; OUTS];
                self.give_later(None, kind, p, now, own, &mut out);
                [out[0], out[1]]
            }
        }
    }
    /// A key goes down. `own` and the note's seed make its random numbers.
    pub fn strike(&mut self, kind: Kind, p: &[f32], note: &Struck, own: u32) {
        match kind {
            Kind::Adsr | Kind::Ahdsr => {
                let on = p[if kind == Kind::Adsr { 7 } else { 8 }] >= 0.5;
                if !(on && self.gate) {
                    // From wherever it is, so that nothing jumps.
                    let hill = Hill::new(kind, p, self.own);
                    self.from = hill.level(self);
                    (self.stage, self.t) = (hill.first(), 0.);
                }
            }
            Kind::Stages => {
                let now = Path(p, self.own).level(self);
                let idle = self.stage == Stage::Idle;
                self.from = if idle { p[1] } else { now };
                (self.stage, self.t) = (Stage::Run(0), 0.);
            }
            Kind::Random if p[5] >= 0.5 => {
                let seed = p[6] as u32;
                let own = own ^ seed.wrapping_mul(0x9E37_79B9);
                let first = self.velocity == 0.;
                let old = draw(own ^ self.seed, 0);
                let t = if p[3] > 0. {
                    soft(self.phase as f32 / p[3])
                } else {
                    1.
                };
                self.from = if first {
                    draw(own ^ note.seed, 0)
                } else {
                    lerp(self.from, old, t)
                };
                self.phase = 0.;
            }
            Kind::Lfo if p[7] >= 0.5 => self.phase = 0.,
            Kind::Steps if p[5] >= 0.5 => self.phase = 0.,
            Kind::Carried => self.carry(&note.carry, own),
            _ => self.strike_later(kind, p, note),
        }
        (self.age, self.gate, self.seed) = (0., true, note.seed);
        (self.key, self.velocity) = (note.key, note.velocity.max(1e-3));
        (self.lift, self.known, self.touch) = (None, note.lift, note.touch);
    }
    /// The key will come up this fast.
    pub fn expect(&mut self, speed: f32) {
        self.known = Some(speed);
    }
    /// The last key comes up, at some speed if that is known.
    pub fn lift(&mut self, kind: Kind, p: &[f32], speed: Option<f32>) {
        (self.gate, self.lift) = (false, speed.or(self.known));
        match kind {
            Kind::Adsr | Kind::Ahdsr if !matches!(self.stage, Stage::Idle | Stage::Release) => {
                self.from = Hill::new(kind, p, self.own).level(self);
                (self.stage, self.t) = (Stage::Release, 0.);
            }
            Kind::Stages if p[5] < 0.5 && !matches!(self.stage, Stage::Idle | Stage::Release) => {
                self.from = Path(p, self.own).level(self);
                (self.stage, self.t) = (Stage::Release, 0.);
            }
            _ => self.lift_later(kind, p),
        }
    }
    /// The finger on the key presses it harder, or slides along it.
    pub fn feel(&mut self, touch: [f32; 2]) {
        self.touch = touch;
    }
    /// Another key goes on with the same note.
    pub fn slide(&mut self, key: f32) {
        self.key = key;
    }
}

/// What a modulator hears of a note.
#[derive(Clone, Copy, Debug, Default)]
pub struct Struck {
    pub key: f32,
    /// 0 to 1.
    pub velocity: f32,
    pub seed: u32,
    /// Pressure from 0 to 1 and timbre from -1 to 1, where it begins.
    pub touch: [f32; 2],
    /// How fast the key comes up in the end, 0 to 1, if that is known.
    pub lift: Option<f32>,
    /// Place of the voice in the stack of its note, and how many there are.
    /// None at all where a whole track listens.
    pub stack: [u8; 2],
    /// Free values of the slice that a sampler plays with this voice.
    pub slice: [f32; 3],
    /// Its curves, where a voice has them for itself.
    pub carry: Carry,
}
