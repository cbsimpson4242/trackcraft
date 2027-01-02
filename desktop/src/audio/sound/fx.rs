// SPDX-License-Identifier: GPL-3.0-or-later
//! Modulation, delay, pitch, stereo and dynamics processors for the rack.
//!
//! Buffers are allocated in `Fx::new`; `tick` and `run` only do arithmetic.
//! Dry signal is never delayed, so chains stay aligned; delays, pitch heads
//! and the frequency shifter's phase network colour the wet signal only.
use super::*;
use std::f32::consts::{FRAC_1_SQRT_2, PI, TAU};

pub(super) mod crush;
mod deep;
mod late;
pub(super) mod pace;
pub(super) mod shift;
pub(super) mod swirl;

/// Longest echo. Longer synced times are halved until they fit.
const ECHO_SECONDS: usize = 4;
const STAGES: usize = 12;
const VOICES: usize = 4;
/// Most stages in one chain of the network that turns by a quarter.
const POLES: usize = 8;

pub(super) const DIVISIONS: [f32; 17] = [
    0.125,
    1. / 6.,
    0.25,
    1. / 3.,
    0.375,
    0.5,
    2. / 3.,
    0.75,
    1.,
    4. / 3.,
    1.5,
    2.,
    3.,
    4.,
    6.,
    8.,
    16.,
];
/// The musical division closest to a free beat length.
pub(super) fn division(beats: f32) -> f32 {
    let distance = |d: f32| (d / beats.max(1e-3)).xln().abs();
    DIVISIONS
        .into_iter()
        .min_by(|a, b| distance(*a).total_cmp(&distance(*b)))
        .unwrap_or(1.)
}

const SYNC: Spec = lin("Sync", 0., 1., 0., Switch);
const STEREO: Spec = lin("Stereo", 0., 1., 0.5, Percent);
const POSITION: Spec = lin("Position", -1., 1., 0., Percent).later();
const HALF: Spec = lin("Mix", 0., 1., 0.5, Percent);

/// Positions are part of the file format. Mix always comes first.
pub(super) fn specs(kind: Kind) -> &'static [Spec] {
    match kind {
        Kind::Chorus => {
            const {
                &[
                    HALF,
                    log("Rate", 0.02, 10., 0.6, Hz),
                    lin("Depth", 0., 1., 0.5, Percent),
                    lin("Delay", 5., 40., 15., Ms),
                    lin("Voices", 1., VOICES as f32, 3., Number),
                    lin("Stereo", 0., 1., 1., Percent),
                    pick("Character", swirl::CHORUS, 0).later(),
                    pick("Sweep", swirl::SWEEPS, 0).later(),
                    POSITION,
                    SYNC.later(),
                    pace::BEATS,
                    pace::PHASE,
                ]
            }
        }
        Kind::Flanger => {
            const {
                &[
                    HALF,
                    log("Rate", 0.02, 5., 0.25, Hz),
                    lin("Depth", 0., 1., 0.7, Percent),
                    log("Delay", 0.1, 10., 1.5, Ms),
                    lin("Feedback", -0.95, 0.95, 0.5, Percent),
                    STEREO,
                    pick("Character", swirl::FLANGER, 0).later(),
                    pick("Sweep", swirl::SWEEPS, 0).later(),
                    POSITION,
                    SYNC.later(),
                    pace::BEATS,
                    pace::PHASE,
                ]
            }
        }
        Kind::Phaser => {
            const {
                &[
                    HALF,
                    log("Rate", 0.02, 10., 0.4, Hz),
                    SYNC,
                    log("Beats", 0.125, 16., 4., Beats),
                    log("Centre", 100., 8000., 800., Hz),
                    lin("Depth", 0., 1., 0.6, Percent),
                    lin("Stages", 2., STAGES as f32, 6., Number),
                    lin("Feedback", -0.95, 0.95, 0.3, Percent),
                    STEREO,
                    pick("Character", swirl::PHASER, 0).later(),
                    pick("Sweep", swirl::VOWELS, 0).later(),
                    POSITION,
                    pace::PHASE,
                ]
            }
        }
        Kind::Tremolo => {
            const {
                &[
                    MIX,
                    log("Rate", 0.05, 30., 5., Hz),
                    SYNC,
                    log("Beats", 0.125, 16., 0.5, Beats),
                    lin("Depth", 0., 1., 0.7, Percent),
                    lin("Shape", 0., 1., 0., Percent),
                    lin("Stereo", 0., 1., 0., Percent),
                    pace::PHASE,
                ]
            }
        }
        Kind::Echo => {
            const {
                &[
                    lin("Mix", 0., 1., 0.35, Percent),
                    log("Time", 1., 2000., 350., Ms),
                    lin("Sync", 0., 1., 1., Switch),
                    log("Beats", 0.125, 16., 0.75, Beats),
                    lin("Feedback", 0., 0.95, 0.4, Percent),
                    log("Low cut", 20., 2000., 120., Hz),
                    log("High cut", 500., 20000., 6000., Hz),
                    lin("Ping-pong", 0., 1., 0., Percent),
                    super::rounds::TIMELY,
                ]
            }
        }
        Kind::Stereo => {
            const {
                &[
                    MIX,
                    lin("Mid", -60., 12., 0., Db),
                    lin("Side", -60., 12., 0., Db),
                    lin("Bass mono", 0., 1., 0., Percent),
                    log("Crossover", 40., 1000., 150., Hz),
                    lin("Rotate", -1., 1., 0., Number),
                    lin("Haas", -20., 20., 0., Ms),
                ]
            }
        }
        Kind::Crusher => {
            const {
                &[
                    MIX,
                    lin("Bits", 1., 16., 8., Number),
                    log("Rate", 200., crush::EVERY, 12000., Hz),
                    lin("Jitter", 0., 1., 0., Percent),
                    lin("Output", -24., 12., 0., Db),
                    pick("Clock by", crush::CLOCKS, 0).fixed().later(),
                    log("Per cycle", 1., 256., 16., Number).later(),
                    lin("Gate", crush::OPEN, 0., crush::OPEN, Db).later(),
                    pick("Shaper", crush::SHAPES, 0).later(),
                    lin("Drive", 0., 36., 6., Db).later(),
                    pick("Rounding", crush::ROUNDS, 0).later(),
                    lin("Dither", 0., 1., 0., Percent).later(),
                ]
            }
        }
        Kind::RingMod => {
            const {
                &[
                    MIX,
                    log("Frequency", 1., 8000., 220., Hz),
                    lin("AM", 0., 1., 0., Percent),
                    lin("Stereo", 0., 1., 0., Percent),
                ]
            }
        }
        Kind::FreqShift => {
            const {
                &[
                    MIX,
                    lin("Shift", -2000., 2000., 100., Hz),
                    lin("Fine", -10., 10., 0., Hz),
                    lin("Feedback", 0., 0.9, 0., Percent),
                    lin("Stereo", 0., 1., 0., Percent),
                    lin("Sync", 0., 1., 0., Switch).later(),
                    log("Beats", 0.125, 16., 1., Beats).later(),
                    lin("Loop delay", 0., shift::LONGEST, 0., Ms).later(),
                    lin("Loop sync", 0., 1., 0., Switch).later(),
                    log("Loop beats", 0.125, 16., 0.5, Beats).later(),
                ]
            }
        }
        Kind::Pitch => {
            const {
                &[
                    MIX,
                    lin("Pitch", -24., 24., 12., Semitones),
                    lin("Cents", -100., 100., 0., Number),
                    log("Window", 20., 120., 60., Ms),
                    lin("Feedback", 0., 0.9, 0., Percent),
                ]
            }
        }
        Kind::Gate => {
            const {
                &[
                    MIX,
                    lin("Threshold", -80., 0., -40., Db),
                    lin("Hysteresis", 0., 12., 3., Db),
                    lin("Range", -80., 0., -60., Db),
                    log("Attack", 0.05, 100., 1., Ms),
                    lin("Hold", 0., 500., 30., Ms),
                    log("Release", 5., 2000., 100., Ms),
                    super::keyed::LISTEN,
                    super::keyed::LINE_UP,
                ]
            }
        }
        Kind::Transient => {
            const {
                &[
                    MIX,
                    lin("Attack", -18., 18., 6., Db),
                    lin("Sustain", -18., 18., 0., Db),
                    lin("Output", -24., 12., 0., Db),
                ]
            }
        }
        _ => &[],
    }
}

/// Timeline position of one modulation tick.
#[derive(Clone, Copy)]
pub(super) struct Tick {
    pub sources: [f32; 8],
    pub frame: u64,
    /// Beat-aligned frame offset of the current tempo section.
    pub origin: f64,
    /// A bar line and the length of the bars from there, in quarter notes.
    pub bar: [f64; 2],
    pub bpm: f64,
    pub snap: bool,
    pub jumped: bool,
    pub rate: Rate,
}

struct Delay {
    data: Box<[[f32; 2]]>,
    at: usize,
}
impl Delay {
    fn new(n: usize) -> Self {
        Self {
            data: vec![[0.; 2]; n].into(),
            at: 0,
        }
    }
    /// Add to the frames that were written last.
    fn add(&mut self, x: &[f32]) {
        let (n, len) = (x.len() / 2, self.data.len());
        for (i, x) in x.chunks_exact(2).enumerate() {
            for (y, x) in self.data[(self.at + len - n + i) % len].iter_mut().zip(x) {
                *y = flush((*y + x).clamp(-RAIL, RAIL));
            }
        }
    }
    /// The frame written `n` writes ago; 1 is the latest.
    fn past(&self, n: usize, ch: usize) -> f32 {
        let len = self.data.len();
        self.data[(self.at + len - n.min(len)) % len][ch]
    }
    /// Cubic read for use before this frame's write; `d` is in frames.
    fn read(&self, d: f32, ch: usize) -> f32 {
        self.behind(d, 0, ch)
    }
    /// The same after `behind` more writes, to the bit.
    fn behind(&self, d: f32, behind: usize, ch: usize) -> f32 {
        let d = d.clamp(2., (self.data.len() - behind) as f32 - 3.);
        let n = d as usize;
        let t = d - n as f32;
        let [a, b, c, e] = [n - 1, n, n + 1, n + 2].map(|n| self.past(n + behind, ch));
        let c1 = 0.5 * (c - a);
        let c2 = a - 2.5 * b + 2. * c - 0.5 * e;
        let c3 = 0.5 * (e - a) + 1.5 * (b - c);
        ((c3 * t + c2) * t + c1) * t + b
    }
    /// Linear read for use after this frame's write; 0 is exactly the input.
    fn near(&self, d: f32, ch: usize) -> f32 {
        let d = d.clamp(0., self.data.len() as f32 - 2.);
        let n = d as usize;
        let a = self.past(n + 1, ch);
        a + (self.past(n + 2, ch) - a) * (d - n as f32)
    }
    fn write(&mut self, x: [f32; 2]) {
        self.data[self.at] = x.map(|x| flush(x.clamp(-RAIL, RAIL)));
        self.at = (self.at + 1) % self.data.len();
    }
}

/// Two allpass chains whose outputs stay 90 degrees apart, from an elliptic
/// half-band design rotated by a quarter of the sample rate.
#[derive(Clone, Copy)]
struct Hilbert {
    coefs: [[f32; POLES]; 2],
    state: [[[[f32; 2]; 2]; POLES]; 2],
    /// How many of them each chain has.
    count: usize,
    late: f32,
}
/// The coefficients of both chains with so many stages each, for a transition as
/// a share of the sample rate.
pub(in crate::audio) fn quarters(transition: f64, count: usize) -> [[f32; POLES]; 2] {
    let k = ((1. - 2. * transition) * std::f64::consts::FRAC_PI_4)
        .xtan()
        .powi(2);
    let root = (1. - k * k).xpowf(0.25);
    let e = 0.5 * (1. - root) / (1. + root);
    let nome = e * (1. + 2. * e.powi(4) + 15. * e.powi(8) + 150. * e.powi(12));
    let order = (4 * count + 1) as f64;
    let mut coefs = [[0.; POLES]; 2];
    for i in 0..2 * count {
        let angle = (i + 1) as f64 * std::f64::consts::PI / order;
        let (mut top, mut bottom) = (0., 0.5);
        for n in 0..12 {
            let sign = if n % 2 == 0 { 1. } else { -1. };
            top += sign * nome.powi(n * (n + 1)) * ((2 * n + 1) as f64 * angle).xsin();
            if n > 0 {
                bottom += sign * nome.powi(n * n) * ((2 * n) as f64 * angle).xcos();
            }
        }
        let w = (top * nome.xpowf(0.25) / bottom).powi(2);
        let x = ((1. - w * k) * (1. - w / k)).max(0.).sqrt() / (1. + w);
        coefs[i % 2][i / 2] = ((1. - x) / (1. + x)) as f32;
    }
    coefs
}
impl Hilbert {
    fn new(rate: Rate) -> Self {
        // Accurate above 48 Hz. A narrower transition needs more stages to be as
        // exact.
        let count = 4 + rate.fold();
        Self {
            coefs: quarters(48. / rate.f64(), count),
            state: [[[[0.; 2]; 2]; POLES]; 2],
            count,
            late: 0.,
        }
    }
    fn clear(&mut self) {
        (self.state, self.late) = ([[[[0.; 2]; 2]; POLES]; 2], 0.);
    }
    /// In-phase and quadrature versions of the input.
    fn run(&mut self, x: f32) -> [f32; 2] {
        let mut out = [x, self.late];
        self.late = x;
        for (path, y) in out.iter_mut().enumerate() {
            let stages = self.coefs[path][..self.count].iter();
            for (c, [xs, ys]) in stages.zip(&mut self.state[path]) {
                let next = flush(c * (*y + ys[1]) - xs[1]);
                *xs = [*y, xs[0]];
                *ys = [next, ys[0]];
                *y = next;
            }
        }
        out
    }
}

enum State {
    Chorus(Delay),
    Flanger(Delay),
    /// Allpass states and last output per channel.
    Phaser([[f32; STAGES]; 2], [f32; 2]),
    Tremolo,
    /// Line, low cut, high cut.
    Echo(Delay, Svf, Svf),
    Stereo(Delay, Svf),
    Crusher {
        held: [f32; 2],
        clock: f32,
        seed: u32,
    },
    RingMod,
    /// Quadrature networks and last output per channel.
    FreqShift(Box<[Hilbert; 2]>, [f32; 2]),
    Pitch(Delay),
    Gate {
        envelope: f32,
        gain: f32,
        hold: f32,
        open: bool,
        /// How far its key is heard instead.
        heard: f32,
    },
    /// Quick, slow-attack and slow-release envelopes, then the gain in dB.
    Transient([f32; 4]),
}

impl State {
    /// Empty the lines of those that have a second form.
    fn clear(&mut self) {
        match self {
            State::Chorus(line) | State::Flanger(line) => line.data.fill([0.; 2]),
            State::Phaser(cells, last) => (*cells, *last) = ([[0.; STAGES]; 2], [0.; 2]),
            _ => {}
        }
    }
}

pub(super) struct Fx {
    state: State,
    deep: Option<deep::Deep>,
    /// For an echo with devices in a loop that keeps its time.
    late: Option<Box<late::Late>>,
    /// Oscillator positions and increments, in cycles.
    phase: [f64; 2],
    step: [f64; 2],
    /// Smoothed oscillator outputs or delay times, so timeline jumps and
    /// tempo changes glide instead of clicking.
    lag: [f32; VOICES * 2],
    fresh: bool,
}

/// Oscillator value, `offset` cycles ahead. A call of its own, as the loops over
/// channels around it are only unrolled while they are short.
#[inline(never)]
fn sine(phase: f64, offset: f32) -> f32 {
    (TAU * (phase as f32 + offset)).xsin()
}
fn glide(lag: &mut f32, target: f32, rate: f32) -> f32 {
    *lag = flush(*lag + (target - *lag) * rate);
    *lag
}
fn synced(p: &[f32]) -> Option<f32> {
    (p[2] >= 0.5).then(|| division(p[3]))
}

/// The line of an echo, with room for a block that is under way.
fn echo_line(rate: Rate) -> Delay {
    Delay::new(ECHO_SECONDS * rate.usize() + 8 + crate::audio::BLOCK)
}
/// The time of the echo in frames.
fn echo_frames(p: &[f32], t: &Tick) -> f64 {
    let rate = t.rate.f64();
    let mut frames = match synced(p) {
        Some(beats) => beats as f64 * 60. * rate / t.bpm.max(1.),
        None => p[1] as f64 * rate / 1000.,
    };
    while frames > (ECHO_SECONDS * t.rate.usize()) as f64 {
        frames /= 2.;
    }
    frames
}

impl Fx {
    pub fn new(kind: Kind, rate: Rate) -> Option<Self> {
        let ms = |ms: usize| Delay::new(ms * rate.usize() / 1000 + 8);
        let svf = Svf::default();
        let state = match kind {
            Kind::Chorus => State::Chorus(ms(45)),
            Kind::Flanger => State::Flanger(ms(20)),
            Kind::Phaser => State::Phaser([[0.; STAGES]; 2], [0.; 2]),
            Kind::Tremolo => State::Tremolo,
            Kind::Echo => State::Echo(echo_line(rate), svf, svf),
            Kind::Stereo => State::Stereo(ms(20), svf),
            Kind::Crusher => State::Crusher {
                held: [0.; 2],
                clock: 1.,
                seed: 0x9e37_79b9,
            },
            Kind::RingMod => State::RingMod,
            Kind::FreqShift => State::FreqShift(Box::new([Hilbert::new(rate); 2]), [0.; 2]),
            Kind::Pitch => State::Pitch(ms(120)),
            Kind::Gate => State::Gate {
                envelope: 0.,
                gain: 0.,
                hold: 0.,
                open: false,
                heard: 0.,
            },
            Kind::Transient => State::Transient([0.; 4]),
            _ => return None,
        };
        Some(Self {
            state,
            deep: deep::Deep::new(kind, rate),
            late: None,
            phase: [0.; 2],
            step: [0.; 2],
            lag: [0.; VOICES * 2],
            fresh: true,
        })
    }

    /// Update everything that follows parameters `p` once per tick.
    /// How far a gate is closed, for the screen.
    pub fn show(&self, tap: &super::tap::Tap, p: &[f32]) {
        if let State::Gate { gain, .. } = &self.state {
            let floor = amp(p[3]);
            let now = floor + (1. - floor) * gain;
            tap.level(0, 20. * now.max(1e-6).xlog10());
        }
    }
    pub fn tick(&mut self, p: &[f32], t: &Tick) {
        if let Some(deep) = &mut self.deep {
            if deep.tick(p, t) {
                // Nothing of what was heard before it was left is left in it.
                self.state.clear();
            }
        }
        let rate = t.rate.f64();
        // Free-running oscillators are placed from the absolute frame after a
        // jump. Audio-rate carriers and pitch heads only on the first tick.
        if let Some(kind) = self.sweeps() {
            let pace = pace::Pace::of(kind, p, t);
            let (phase, step) = pace.go(self.phase[0], pace.step, t, t.jumped);
            (self.phase, self.step) = ([phase; 2], [step; 2]);
            return;
        }
        let (step, place) = match &mut self.state {
            State::RingMod => ([p[1] as f64 / rate; 2], t.snap),
            State::FreqShift(..) => {
                let shift = (p[1] + p[2]) as f64 / rate;
                ([shift, shift * (1. - 2. * p[4] as f64)], t.snap)
            }
            State::Pitch(_) => {
                let ratio = ((p[1] + p[2] / 100.) as f64 / 12.).xexp2();
                let step = (1. - ratio) / (p[3] as f64 * rate / 1000.);
                ([step; 2], false)
            }
            State::Echo(_, low, high) => {
                low.pass(t.rate, Kind::Highpass, p[5], FRAC_1_SQRT_2);
                high.pass(t.rate, Kind::Lowpass, p[6], FRAC_1_SQRT_2);
                // Reused as the target delay in frames.
                self.step[0] = echo_frames(p, t);
                if let Some(late) = &mut self.late {
                    late.tick(p, t);
                }
                return;
            }
            State::Stereo(_, low) => {
                low.pass(t.rate, Kind::Lowpass, p[4], FRAC_1_SQRT_2);
                return;
            }
            _ => return,
        };
        self.step = step;
        if place {
            self.phase = self.step.map(|s| (t.frame as f64 * s).rem_euclid(1.));
        }
    }

    /// Process frames of the current tick from frame `at` within it. The rack
    /// blends in the dry signal afterwards.
    pub fn run(
        &mut self,
        p: &Ramp,
        buf: &mut [f32],
        key: u8,
        around: Option<super::nest::Around>,
        cue: &super::link::Cue,
    ) {
        let Some(deep) = self.deep.as_ref().filter(|d| d.busy()) else {
            self.first(p, buf, around, cue);
            return;
        };
        let mut x = [0.; TICK * 2];
        let x = &mut x[..buf.len()];
        x.copy_from_slice(buf);
        if deep.plain() {
            self.first(p, buf, None, cue);
        }
        if let Some(deep) = &mut self.deep {
            deep.run(p, x, buf, key);
        }
    }
    /// The first form of every effect.
    fn first(
        &mut self,
        p: &Ramp,
        buf: &mut [f32],
        around: Option<super::nest::Around>,
        cue: &super::link::Cue,
    ) {
        let Ramp { from, to, at, rate } = *p;
        let mut back = [0f32; TICK * 2];
        let Self {
            deep: _,
            late: _,
            state,
            phase,
            step,
            lag,
            fresh,
        } = self;
        let frame_ms = rate.f32() / 1000.;
        let pole = |ms: f32| pole(rate, ms);
        let own = rate;
        let smooth = pole(3.);
        // Worked out once, as every frame needs them.
        let tape = pole(80.);
        let [half, ten, late, fall, long_fall] = [0.5, 10., 25., 60., 600.].map(pole);
        for (i, f) in buf.chunks_exact_mut(2).enumerate() {
            let time = (at + i + 1) as f32 / TICK as f32;
            let p = |n: usize| from[n] + (to[n] - from[n]) * time;
            let rate = if *fresh { 1. } else { smooth };
            let x = [f[0], f[1]];
            match state {
                State::Chorus(line) => {
                    let (depth, delay, stereo) = (p(2) * 4.5, p(3), p(5) * 0.25);
                    let voices = p(4);
                    for (ch, y) in f.iter_mut().enumerate() {
                        *y = 0.;
                        for v in 0..VOICES {
                            // A fractional voice count fades the last one in.
                            let level = (voices - v as f32).clamp(0., 1.);
                            let offset = v as f32 / VOICES as f32 + ch as f32 * stereo;
                            let sweep = glide(&mut lag[v * 2 + ch], sine(phase[0], offset), rate);
                            if level > 0. {
                                let d = (delay + depth * sweep) * frame_ms;
                                *y += line.read(d, ch) * level / voices;
                            }
                        }
                    }
                    line.write(x);
                }
                State::Flanger(line) => {
                    let (depth, delay, feedback) = (p(2) * 0.9, p(3), p(4));
                    let level = (1. - feedback.abs()).sqrt();
                    let mut feed = x;
                    for ch in 0..2 {
                        let offset = ch as f32 * p(5) * 0.5;
                        let sweep = glide(&mut lag[ch], sine(phase[0], offset), rate);
                        let y = line.read(delay * (1. + depth * sweep) * frame_ms, ch);
                        feed[ch] += y * feedback;
                        f[ch] = y * level;
                    }
                    line.write(feed);
                }
                State::Phaser(cells, last) => {
                    // Tap an even number of stages; all run, so states stay warm.
                    let stages = ((p(6) / 2.).round() as usize * 2).clamp(2, STAGES);
                    let feedback = p(7);
                    let level = (1. - feedback.abs()).sqrt();
                    for ch in 0..2 {
                        let offset = ch as f32 * p(8) * 0.5;
                        let sweep = glide(&mut lag[ch], sine(phase[0], offset), rate);
                        let hz = (p(4) * (2. * p(5) * sweep).xexp2()).min(own.f32() * 0.45);
                        let g = (PI * hz / own.f32()).xtan();
                        let c = (g - 1.) / (g + 1.);
                        let mut y = (x[ch] + last[ch] * feedback).clamp(-RAIL, RAIL);
                        for (n, z) in cells[ch].iter_mut().enumerate() {
                            let out = c * y + *z;
                            *z = flush(y - c * out);
                            y = out;
                            if n + 1 == stages {
                                // What goes round and loses much each time is
                                // soon gone. The rest would get stuck just
                                // above nothing, so it ends here.
                                let stays = y.abs() > last[ch].abs() * 0.9;
                                last[ch] = if stays && y.abs() < 1e-30 { 0. } else { y };
                            }
                        }
                        f[ch] = last[ch] * level;
                    }
                }
                State::Tremolo => {
                    // Shape bends the sine towards a square.
                    let bend = 0.01 + 12. * p(5) * p(5);
                    for ch in 0..2 {
                        // Loudest on the beat; full stereo is an auto-pan.
                        let wave = sine(phase[0], 0.25 + ch as f32 * p(6) * 0.5);
                        let wave = (wave * bend).xtanh() / bend.xtanh();
                        let wave = glide(&mut lag[ch], wave, rate);
                        f[ch] *= 1. - p(4) * (0.5 - 0.5 * wave);
                    }
                }
                State::Echo(line, low, high) => {
                    // Slow enough for time changes to sound like tape.
                    let rate = if *fresh { 1. } else { tape };
                    let mut d = glide(&mut lag[0], step[0] as f32, rate);
                    if around.is_some() {
                        // What goes round is put back a tick late at most.
                        d = d.max(TICK as f32 + 4.);
                    }
                    let cross = p(7);
                    let wet = [0, 1].map(|ch| low.run(ch, high.run(ch, line.read(d, ch))));
                    let feed = [
                        x[0] + ((x[0] + x[1]) * 0.5 - x[0]) * cross,
                        x[1] * (1. - cross),
                    ];
                    if around.is_some() {
                        for ch in 0..2 {
                            back[i * 2 + ch] = (wet[ch] + (wet[1 - ch] - wet[ch]) * cross) * p(4);
                        }
                        line.write(feed);
                        f.copy_from_slice(&wet);
                        *fresh = false;
                        continue;
                    }
                    line.write(
                        [0, 1].map(|ch| {
                            feed[ch] + (wet[ch] + (wet[1 - ch] - wet[ch]) * cross) * p(4)
                        }),
                    );
                    f.copy_from_slice(&wet);
                }
                State::Stereo(line, svf) => {
                    let side = (x[0] - x[1]) * 0.5;
                    let low = svf.run(0, side);
                    let (a, b) = (amp(p(1)), amp(p(2)));
                    // Written so that neutral settings return the input exactly.
                    let side = side * (b - a) - low * p(3) * b;
                    let y = [x[0] * a + side, x[1] * a - side];
                    let (sin, cos) = (p(5) * PI / 4.).xsin_cos();
                    line.write([y[0] * cos - y[1] * sin, y[1] * cos + y[0] * sin]);
                    let haas = p(6) * frame_ms;
                    f[0] = line.near(-haas, 0);
                    f[1] = line.near(haas, 1);
                }
                State::Crusher { held, clock, seed } => {
                    if *clock >= 1. {
                        *clock -= clock.floor();
                        let levels = (p(1) - 1.).xexp2();
                        *held = x.map(|x| (x * levels).round() / levels);
                    }
                    // Xorshift: repeatable, and never zero.
                    *seed ^= *seed << 13;
                    *seed ^= *seed >> 17;
                    *seed ^= *seed << 5;
                    let random = (*seed >> 8) as f32 / (1u32 << 23) as f32 - 1.;
                    *clock += crush::step(own, p(2)) * (1. + p(3) * random);
                    let level = amp(p(4));
                    f.copy_from_slice(&held.map(|x| x * level));
                }
                State::RingMod => {
                    for (ch, sample) in f.iter_mut().enumerate() {
                        let wave = sine(phase[0], ch as f32 * p(3) * 0.25);
                        *sample *= wave + (0.5 - 0.5 * wave) * p(2);
                    }
                }
                State::FreqShift(nets, last) => {
                    for ch in 0..2 {
                        let feed = (x[ch] + last[ch] * p(3)).clamp(-RAIL, RAIL);
                        let [re, im] = nets[ch].run(feed);
                        let (sin, cos) = (TAU * phase[ch] as f32).xsin_cos();
                        last[ch] = re * cos - im * sin;
                        f[ch] = last[ch];
                    }
                }
                State::Pitch(line) => {
                    let window = p(3) * frame_ms;
                    if step[0].abs() < 1e-8 {
                        // Unison: settle on one head instead of a static comb.
                        phase[0] += (0.5 - phase[0]) * own.eased(0.0005);
                    }
                    let heads = [phase[0] as f32, (phase[0] as f32 + 0.5).fract()];
                    let mut feed = x;
                    for ch in 0..2 {
                        f[ch] = heads
                            .iter()
                            .map(|h| line.read(h * window, ch) * (PI * h).xsin().powi(2))
                            .sum();
                        feed[ch] += f[ch] * p(4);
                    }
                    line.write(feed);
                }
                State::Gate {
                    envelope,
                    gain,
                    hold,
                    open,
                    heard,
                } => {
                    let key = cue.through(i).unwrap_or(x);
                    let peak = key[0].abs().max(key[1].abs());
                    *envelope = peak.max(flush(*envelope * (1. - ten)));
                    let level = 20. * envelope.max(1e-6).xlog10();
                    if level >= p(1) {
                        *open = true;
                        *hold = p(5) * frame_ms;
                    } else if level < p(1) - p(2) {
                        *hold = (*hold - 1.).max(0.);
                        *open &= *hold > 0.;
                    }
                    let (target, ms) = if *open { (1., p(4)) } else { (0., p(6)) };
                    glide(gain, target, pole(ms));
                    let floor = amp(p(3));
                    for y in f.iter_mut() {
                        *y *= floor + (1. - floor) * *gain;
                    }
                    let listen = f32::from(to[7] >= 0.5);
                    super::keyed::hear(heard, listen, pole(8.), f, key);
                }
                State::Transient([quick, slow, long, gain]) => {
                    let peak = x[0].abs().max(x[1].abs());
                    let follow = |e: &mut f32, attack: f32, release: f32| {
                        let rate = if peak > *e { attack } else { release };
                        glide(e, peak, rate).max(1e-6)
                    };
                    let quick = follow(quick, half, fall);
                    let slow = follow(slow, late, fall);
                    let long = follow(long, half, long_fall);
                    let onset = (1. - slow / quick).clamp(0., 1.);
                    let tail = (1. - quick / long).clamp(0., 1.);
                    let db = glide(gain, p(1) * onset + p(2) * tail, half);
                    let level = amp(db + p(3));
                    for y in f {
                        *y *= level;
                    }
                }
            }
            if !matches!(state, State::Echo(..)) {
                for (phase, step) in phase.iter_mut().zip(&*step) {
                    *phase = (*phase + step).rem_euclid(1.);
                }
            }
            *fresh = false;
        }
        if let (Some(around), State::Echo(line, ..)) = (around, &mut self.state) {
            let back = &mut back[..buf.len()];
            around(back);
            line.add(back);
        }
    }
}
