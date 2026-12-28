// SPDX-License-Identifier: GPL-3.0-or-later
//! Delays that hold more than a minute, and a bank of tuned resonators.
use super::{
    kit::{choice, on, pole64, Cell, Tape},
    *,
};
use std::f32::consts::{PI, TAU};

/// Longest delay: eight bars of four beats at 30 BPM.
const SECONDS: usize = 96;
const TAPS: usize = 4;

macro_rules! delay {
    ([$($own:expr),* $(,)?]) => {
        &[
            lin("Mix", 0., 1., 0.35, Percent),
            $($own,)*
            log("Low cut", 20., 2000., 100., Hz),
            log("High cut", 500., 20000., 8000., Hz),
            lin("Diffusion", 0., 1., 0., Percent),
            lin("Mod depth", 0., 1., 0., Percent),
            log("Mod rate", 0.05, 10., 0.5, Hz),
            lin("Ducking", 0., 1., 0., Percent),
            lin("Drive", 0., 24., 0., Db),
            lin("Width", 0., 1.5, 1., Percent),
        ]
    };
}
/// Parameters every delay ends with.
const COMMON: usize = 8;
const FEEDBACK: Spec = lin("Feedback", 0., 0.98, 0.4, Percent);
const SYNC: Spec = lin("Sync", 0., 1., 1., Switch);
const fn time(name: &'static str, ms: f32) -> Spec {
    log(name, 1., 10_000., ms, Ms)
}
const fn length(name: &'static str, beats: f32) -> Spec {
    log(name, 0.0625, 32., beats, Bars)
}
const fn level(name: &'static str, db: f32) -> Spec {
    lin(name, -60., 6., db, Db)
}
const fn place(name: &'static str, pan: f32) -> Spec {
    lin(name, -1., 1., pan, Number)
}
pub(super) const SINGLE: &[Spec] =
    delay!([time("Time", 350.), SYNC, length("Length", 0.75), FEEDBACK]);
pub(super) const DUAL: &[Spec] = delay!([
    SYNC,
    time("L time", 250.),
    length("L length", 0.5),
    lin("L feedback", 0., 0.98, 0.4, Percent),
    time("R time", 375.),
    length("R length", 0.75),
    lin("R feedback", 0., 0.98, 0.4, Percent),
    lin("Crossfeed", 0., 1., 0., Percent),
]);
pub(super) const PONG: &[Spec] = delay!([
    time("Time", 250.),
    SYNC,
    length("Length", 0.5),
    FEEDBACK,
    pick("First side", &["Left", "Right"], 0),
]);
pub(super) const FOUR: &[Spec] = delay!([
    SYNC,
    // The fourth tap feeds the line again.
    lin("Feedback", 0., 0.98, 0.3, Percent),
    time("1 Time", 125.),
    length("1 Length", 0.25),
    level("1 Level", -3.),
    place("1 Pan", -0.6),
    time("2 Time", 250.),
    length("2 Length", 0.5),
    level("2 Level", -5.),
    place("2 Pan", 0.6),
    time("3 Time", 375.),
    length("3 Length", 0.75),
    level("3 Level", -7.),
    place("3 Pan", -0.3),
    time("4 Time", 500.),
    length("4 Length", 1.),
    level("4 Level", -9.),
    place("4 Pan", 0.3),
]);

/// The times of a delay in milliseconds: one, two, or four of them.
pub fn times(kind: Kind, p: &[f32], bpm: f64) -> Vec<f64> {
    let one = |sync: usize, ms: usize, beats: usize| delay_ms(p, sync, ms, beats, bpm);
    match kind {
        Kind::DualDelay => vec![one(1, 2, 3), one(1, 5, 6)],
        Kind::FourTap => (0..TAPS).map(|t| one(1, 3 + t * 4, 4 + t * 4)).collect(),
        _ => vec![one(2, 1, 3)],
    }
}
fn delay_ms(p: &[f32], sync: usize, ms: usize, beats: usize, bpm: f64) -> f64 {
    if on(p[sync]) {
        catalog::beats(p[beats]) as f64 * 60_000. / bpm.max(1.)
    } else {
        p[ms] as f64
    }
}

/// Four short allpasses that smear an echo a little more on every pass.
struct Smear {
    lines: [Box<[f32]>; 4],
    at: [usize; 4],
}
impl Smear {
    fn new(side: usize) -> Self {
        let line = |n: usize| -> Box<[f32]> { vec![0.; n + side * 26].into() };
        Self {
            lines: [line(149), line(389), line(251), line(607)],
            at: [0; 4],
        }
    }
    fn run(&mut self, mut x: f32, g: f32) -> f32 {
        for (line, at) in self.lines.iter_mut().zip(&mut self.at) {
            let old = line[*at];
            let v = flush(x - g * old);
            line[*at] = v;
            *at = (*at + 1) % line.len();
            x = old + g * v;
        }
        x
    }
}

pub(super) struct Echoes {
    kind: Kind,
    tape: Tape,
    cuts: [Cell; 2],
    smear: [Smear; 2],
    /// Wanted and present delays in frames.
    aim: [f64; TAPS],
    now: [f64; TAPS],
    phase: f64,
    step: f64,
    sway: [f32; 2],
    level: f32,
    last: [f32; 2],
    fresh: bool,
}
impl Echoes {
    pub fn new(kind: Kind) -> Self {
        Self {
            kind,
            // Memory the delay never reaches is never touched either.
            tape: Tape::new(SECONDS * RATE as usize + 1024),
            cuts: Default::default(),
            smear: [Smear::new(0), Smear::new(1)],
            aim: [0.; TAPS],
            now: [0.; TAPS],
            phase: 0.,
            step: 0.,
            sway: [0.; 2],
            level: 0.,
            last: [0.; 2],
            fresh: true,
        }
    }
}
impl Device for Echoes {
    fn tick(&mut self, p: &[f32], t: &Tick) {
        let c = &p[p.len() - COMMON..];
        if self.last != [c[0], c[1]] {
            self.last = [c[0], c[1]];
            let q = std::f64::consts::FRAC_1_SQRT_2;
            self.cuts[0].plain(true, c[0] as f64, q);
            self.cuts[1].cut(false, c[1] as f64, q);
        }
        let frames = |sync: usize, ms: usize, beats: usize| {
            let frames = delay_ms(p, sync, ms, beats, t.bpm) * RATE as f64 / 1000.;
            // Repeats that fall on a frame are exact, so round what is synced.
            if on(p[sync]) { frames.round() } else { frames }.max(3.)
        };
        match self.kind {
            Kind::DualDelay => self.aim[..2].copy_from_slice(&[frames(1, 2, 3), frames(1, 5, 6)]),
            Kind::FourTap => {
                for i in 0..TAPS {
                    self.aim[i] = frames(1, 3 + i * 4, 4 + i * 4);
                }
            }
            _ => self.aim[0] = frames(2, 1, 3),
        }
        self.step = c[4] as f64 / RATE as f64;
        if t.jumped {
            self.phase = (t.frame as f64 * self.step).rem_euclid(1.);
        }
        if self.fresh {
            self.now = self.aim;
            self.fresh = false;
        }
    }
    fn run(&mut self, p: &Ramp, buf: &mut [f32], _: &Cue) {
        self.echo(p, buf, None);
    }
    fn run_around(&mut self, p: &Ramp, buf: &mut [f32], _: &Cue, around: super::nest::Around) {
        self.echo(p, buf, Some(around));
    }
}
impl Echoes {
    fn echo(&mut self, p: &Ramp, buf: &mut [f32], around: Option<super::nest::Around>) {
        // What goes round through other devices is put back a tick late at
        // most, so nothing may be read sooner than that.
        let nearest = if around.is_some() {
            TICK as f64 + 4.
        } else {
            3.
        };
        let mut round = [0f32; TICK * 2];
        let n = p.to.len() - COMMON;
        let glide = pole64(90.);
        let (low, high) = (p.to[n] > 20.5, p.to[n + 1] < 19_990.);
        let smooth = pole(3.);
        let (up, down) = (pole(3.), pole(250.));
        for (i, f) in buf.chunks_exact_mut(2).enumerate() {
            for (now, aim) in self.now.iter_mut().zip(&self.aim) {
                *now += (aim - *now) * glide;
                if (aim - *now).abs() < 1e-3 {
                    *now = *aim;
                }
            }
            let x = [f[0], f[1]];
            let depth = p.get(n + 3, i);
            for (ch, sway) in self.sway.iter_mut().enumerate() {
                let wave = (TAU * (self.phase as f32 + ch as f32 * 0.25)).sin();
                *sway += (wave * depth * depth * 0.006 * RATE - *sway) * smooth;
                *sway = flush(*sway);
            }
            self.phase = (self.phase + self.step).fract();
            let tape = &self.tape;
            let sway = self.sway;
            let read = |d: f64, ch: usize| tape.far((d + sway[ch] as f64).max(nearest), ch);

            // What each kind reads, and what each side sends round again.
            let mut wet = [0f32; 2];
            let mut back = [0f32; 2];
            match self.kind {
                Kind::DualDelay => {
                    back = [read(self.now[0], 0), read(self.now[1], 1)];
                }
                Kind::FourTap => {
                    for t in 0..TAPS {
                        let gain = match p.get(5 + t * 4, i) {
                            v if v <= -59.9 => 0.,
                            v => amp(v),
                        };
                        let pan = p.get(6 + t * 4, i);
                        let y = [0, 1].map(|ch| read(self.now[t], ch));
                        wet[0] += y[0] * gain * (1. - pan).min(1.);
                        wet[1] += y[1] * gain * (1. + pan).min(1.);
                        if t == TAPS - 1 {
                            back = y;
                        }
                    }
                }
                _ => back = [0, 1].map(|ch| read(self.now[0], ch)),
            }
            let diffusion = p.get(n + 2, i);
            let drive = p.get(n + 6, i);
            let mut shape = |mut v: [f32; 2]| {
                for ch in 0..2 {
                    let mut x = v[ch] as f64;
                    if low {
                        x = self.cuts[0].run(ch, x);
                    }
                    if high {
                        x = self.cuts[1].run(ch, x);
                    }
                    let x = x as f32;
                    // Always runs, so turning it up finds it filled.
                    let soft = self.smear[ch].run(x, 0.62 * diffusion);
                    let mut y = x + (soft - x) * (diffusion * 12.).min(1.);
                    if drive > 0. {
                        // Never louder than it came, so the loop stays tame.
                        let d = amp(drive);
                        let warm = (y * d).tanh() / d;
                        y += (warm - y) * (drive / 2.).min(1.);
                    }
                    v[ch] = y;
                }
                v
            };
            let y = shape(back);
            // Without anything in the way it is added up in one go, which
            // rounds as it always has.
            let x_in = x;
            let x = if around.is_some() { [0.; 2] } else { x };
            let mut feed = match self.kind {
                Kind::DualDelay => {
                    let cross = p.get(8, i);
                    let own = [y[0] * p.get(4, i), y[1] * p.get(7, i)];
                    [
                        x[0] + own[0] + (own[1] - own[0]) * cross,
                        x[1] + own[1] + (own[0] - own[1]) * cross,
                    ]
                }
                Kind::PingPong => {
                    // Both sides enter on one, and change over on each pass.
                    let first = choice(p.to[5]);
                    let g = p.get(4, i);
                    let mut feed = [y[1] * g, y[0] * g];
                    feed[first] += (x[0] + x[1]) * 0.5;
                    feed
                }
                Kind::FourTap => {
                    let g = p.get(2, i);
                    [x[0] + y[0] * g, x[1] + y[1] * g]
                }
                _ => {
                    let g = p.get(4, i);
                    [x[0] + y[0] * g, x[1] + y[1] * g]
                }
            };
            let x = x_in;
            if around.is_some() {
                round[i * 2..i * 2 + 2].copy_from_slice(&feed);
                feed = x;
                if self.kind == Kind::PingPong {
                    feed = [0.; 2];
                    feed[choice(p.to[5])] = (x[0] + x[1]) * 0.5;
                }
            }
            self.tape.write(feed);
            if self.kind != Kind::FourTap {
                wet = y;
            }
            let peak = x[0].abs().max(x[1].abs());
            let rate = if peak > self.level { up } else { down };
            self.level = flush(self.level + (peak - self.level) * rate);
            let duck = 1. / (1. + p.get(n + 5, i) * 9. * self.level);
            let gain = duck * amp(drive * 0.4);
            let side = (wet[0] - wet[1]) * 0.5 * p.get(n + 7, i);
            let middle = (wet[0] + wet[1]) * 0.5;
            f[0] = (middle + side) * gain;
            f[1] = (middle - side) * gain;
        }
        if let Some(around) = around {
            let round = &mut round[..buf.len()];
            around(round);
            self.tape.add(round);
        }
        self.cuts.iter_mut().for_each(Cell::rest);
    }
}

// --------------------------------------------------------------- resonators

pub const VOICES: usize = 6;
pub(super) const RESONATORS: &[Spec] = &[
    lin("Mix", 0., 1., 0.5, Percent),
    lin("Root", 24., 96., 48., Key),
    pick("Key track", &["Off", "Last note", "Chord"], 0),
    pick("Model", &["String", "Pipe", "Bell"], 0),
    log("Decay", 0.05, 20., 1.5, Seconds),
    lin("Damping", 0., 1., 0.3, Percent),
    lin("Spread", 0., 1., 0.5, Percent),
    lin("Output", -24., 24., 0., Db),
    lin("1 Pitch", -24., 36., 0., Semitones),
    level("1 Level", 0.),
    lin("2 Pitch", -24., 36., 7., Semitones),
    level("2 Level", -3.),
    lin("3 Pitch", -24., 36., 12., Semitones),
    level("3 Level", -3.),
    lin("4 Pitch", -24., 36., 16., Semitones),
    level("4 Level", -60.),
    lin("5 Pitch", -24., 36., 19., Semitones),
    level("5 Level", -60.),
    lin("6 Pitch", -24., 36., 24., Semitones),
    level("6 Level", -60.),
];
/// Frequency of resonator `i`, before key tracking.
pub fn pitch(p: &[f32], i: usize) -> f32 {
    hertz(p[1] + p[8 + i * 2])
}
fn hertz(key: f32) -> f32 {
    (440. * ((key - 69.) / 12.).exp2()).min(9000.)
}

struct Voice {
    line: Tape,
    low: [f32; 2],
    bell: Cell,
    /// Delay in frames, loop gain, damping and input, moving and wanted.
    now: [f32; 4],
    aim: [f32; 4],
    /// What the bell is tuned to.
    tuned: [f32; 2],
}
pub(super) struct Bank {
    voices: Box<[Voice; VOICES]>,
    cut: Cell,
    fresh: bool,
    last: Box<[f32]>,
    heard: (u8, usize, [u8; 8]),
}
impl Bank {
    pub fn new() -> Self {
        let voice = |_| Voice {
            line: Tape::new(4096),
            low: [0.; 2],
            bell: Cell::default(),
            now: [0.; 4],
            aim: [0.; 4],
            tuned: [0.; 2],
        };
        let mut cut = Cell::default();
        cut.plain(true, 25., std::f64::consts::FRAC_1_SQRT_2);
        Self {
            voices: Box::new([0, 1, 2, 3, 4, 5].map(voice)),
            cut,
            fresh: true,
            last: vec![f32::NAN; RESONATORS.len()].into(),
            heard: (0, 0, [0; 8]),
        }
    }
    fn tune(&mut self, p: &[f32], keys: &super::link::Keys) {
        let (track, model) = (choice(p[2]), choice(p[3]));
        for (i, v) in self.voices.iter_mut().enumerate() {
            let offset = p[8 + i * 2];
            let key = match track {
                1 if keys.last > 0 => keys.last as f32 + offset,
                // In a chord the voices share the held keys between them.
                2 if keys.count > 0 => {
                    let held = keys.held[i % keys.count] as f32;
                    held + 12. * (i / keys.count) as f32
                }
                _ => p[1] + offset,
            };
            let hz = hertz(key);
            let w = std::f64::consts::TAU * hz as f64 / RATE as f64;
            // A pipe closed at one end turns the wave over: half as long.
            let period = RATE / hz * if model == 1 { 0.5 } else { 1. };
            // What each pass loses, part of it in a filter that takes more
            // from the overtones. The pitch itself decays as stated.
            let lost = 3. * period as f64 / (p[4] as f64 * RATE as f64);
            let share = 0.9 * p[5] as f64;
            let s = 10f64.powf(-2. * lost * share);
            let (m, n) = (1. - s * w.cos(), 1. - s);
            let a = if n > 1e-12 {
                (m - (m * m - n * n).max(0.).sqrt()) / n
            } else {
                0.
            };
            let late = (a * w.sin()).atan2(1. - a * w.cos()) / w;
            let g = 10f64.powf(-lost * (1. - share));
            let feed = (2. * lost as f32).max(1e-5).sqrt();
            v.aim = [(period - late as f32).max(3.), g as f32, a as f32, feed];
            let tuned = [hz, p[4]];
            if v.tuned != tuned {
                v.tuned = tuned;
                let q = PI * hz * p[4] / 6.907_755;
                v.bell.resonate(hz as f64, q.max(0.5) as f64);
            }
        }
    }
}
impl Device for Bank {
    fn tick(&mut self, p: &[f32], _: &Tick) {
        if self.last[..] != *p {
            self.last.copy_from_slice(p);
            self.heard.1 = usize::MAX;
        }
    }
    fn run(&mut self, p: &Ramp, buf: &mut [f32], cue: &Cue) {
        let keys = cue.keys();
        let heard = (keys.last, keys.count, keys.held);
        if heard != self.heard {
            self.heard = heard;
            self.tune(p.to, &keys);
            if self.fresh {
                self.voices.iter_mut().for_each(|v| v.now = v.aim);
                self.fresh = false;
            }
        }
        let glide = pole(12.);
        let model = choice(p.to[3]);
        let turn = if model == 1 { -1. } else { 1. };
        for (i, f) in buf.chunks_exact_mut(2).enumerate() {
            let x = [0, 1].map(|ch| self.cut.run(ch, f[ch] as f64) as f32);
            let spread = p.get(6, i);
            let mut out = [0f32; 2];
            for (n, v) in self.voices.iter_mut().enumerate() {
                for (now, aim) in v.now.iter_mut().zip(v.aim) {
                    *now += (aim - *now) * glide;
                }
                let level = p.get(9 + n * 2, i);
                if level <= -59.9 && p.from[9 + n * 2] <= -59.9 {
                    continue;
                }
                let gain = amp(level) * ((level + 60.) * 0.2).min(1.);
                let y = if model == 2 {
                    [0, 1].map(|ch| v.bell.run(ch, x[ch] as f64) as f32 * 4.)
                } else {
                    let mut feed = [0f32; 2];
                    let y = [0, 1].map(|ch| {
                        let y = v.line.read(v.now[0], ch);
                        v.low[ch] = flush(y + (v.low[ch] - y) * v.now[2]);
                        feed[ch] = x[ch] * v.now[3] + v.low[ch] * v.now[1] * turn;
                        y
                    });
                    v.line.write(feed);
                    y
                };
                // Voices fan out from the middle by turns.
                let pan = spread * (n as f32 / 5.) * if n % 2 == 0 { -1. } else { 1. };
                out[0] += y[0] * gain * (1. - pan).min(1.);
                out[1] += y[1] * gain * (1. + pan).min(1.);
            }
            let output = p.amp(7, i);
            f[0] = out[0] * output;
            f[1] = out[1] * output;
        }
        self.cut.rest();
        self.voices.iter_mut().for_each(|v| v.bell.rest());
    }
}
