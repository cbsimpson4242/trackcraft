// SPDX-License-Identifier: GPL-3.0-or-later
//! What the two synths with a pair of oscillators can do beyond their first
//! settings: other ways to bring the oscillators together than a mix, a unison
//! for the second one alone, a second filter, bent envelopes, a third envelope,
//! and more that follows the key and how hard it is struck.
//!
//! All of it stands behind the older settings, and none of it is worked out
//! while it is left alone, so that sounds from before stay as they were.
use super::{
    dsp::{lerp, Adsr, Env, Filter, FILTERS, TICK, WIDE},
    params::*,
};
use crate::audio::exact::Exact;
use crate::audio::modular::part::{line, rates, Rates};
use std::sync::OnceLock;

/// How the second oscillator works on the first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum How {
    #[default]
    Mix,
    Ring,
    Sync,
    Frequency,
    Level,
    Lower,
    Higher,
    Flip,
}
pub const HOW: &[&str] = &[
    "Mix",
    "Ring",
    "Sync",
    "FM",
    "AM",
    "Lower",
    "Higher",
    "Sign flip",
];
impl How {
    pub const ALL: [Self; 8] = [
        Self::Mix,
        Self::Ring,
        Self::Sync,
        Self::Frequency,
        Self::Level,
        Self::Lower,
        Self::Higher,
        Self::Flip,
    ];
    /// Whether both oscillators still are what they were, only added up.
    pub fn adds(self) -> bool {
        matches!(self, Self::Mix | Self::Sync)
    }
}
const LINES: &[&str] = &["Like 1", "1", "2", "3", "4", "5", "6", "7", "8"];
pub const PAIR: &[Param] = &[
    choice("how", "Combine", HOW, 0),
    amount("balance", "Balance", 0.),
    choice("voices", "Unison 2", LINES, 0),
    p("detune", "Detune 2", 0., 100., 20., Unit::Cents),
    percent("spread", "Spread 2", 60.),
];
const KINDS: &[&str] = &{
    // The filters there are, behind none at all.
    let mut all = ["Off"; FILTERS.len() + 1];
    let mut i = 0;
    while i < FILTERS.len() {
        all[i + 1] = FILTERS[i];
        i += 1;
    }
    all
};
pub const FILTER2: &[Param] = &[
    choice("mode", "Type", KINDS, 0),
    hertz("cutoff", "Cutoff", 20., 20_000., 1_000.),
    percent("resonance", "Resonance", 15.),
    percent("drive", "Drive", 0.),
    percent("track", "Key track", 0.),
    octaves("envelope", "Envelope", 0.),
];
pub const PATHS: &[Param] = &[
    choice(
        "way",
        "Filters",
        &["In a row", "Side by side", "One each"],
        0,
    ),
    amount("across", "Filter balance", 0.),
];
pub const CURVES: &[Param] = &[
    amount("amp_rise", "Amp attack", 0.),
    amount("amp_fall", "Amp fall", 0.),
    amount("filter_rise", "Filter attack", 0.),
    amount("filter_fall", "Filter fall", 0.),
];
pub const THIRD: &[Param] = &[
    time("attack", "Attack", 10_000., 2.),
    time("decay", "Decay", 20_000., 300.),
    percent("sustain", "Sustain", 0.),
    time("release", "Release", 20_000., 200.),
    percent("velocity", "Velocity", 0.),
];
pub const THIRD_TO: &[Param] = &[
    p("pitch", "Pitch", -48., 48., 0., Unit::Semitones),
    p("pitch2", "Pitch of 2", -48., 48., 0., Unit::Semitones),
    amount("shape", "Shape", 0.),
    amount("balance", "Balance", 0.),
    octaves("cutoff2", "Cutoff 2", 0.),
    amount("noise", "Noise", 0.),
];
pub const PLAY: &[Param] = &[
    octaves("velocity_cutoff", "Hard to cutoff", 0.),
    amount("velocity_shape", "Hard to shape", 0.),
    percent("velocity_attack", "Hard to attack", 0.),
    amount("key_time", "Key to times", 0.),
    amount("key_level", "Key to level", 0.),
];
/// Beginnings of the ids of all of them.
pub const GROUPS: [&str; 7] = [
    "pair", "filter2", "paths", "curves", "env3", "env3_to", "play",
];

/// Pitch factor, and gain left and right, of each unison line.
pub type Lines = [(f32, [f32; 2]); WIDE];
pub fn lines(n: usize, detune: f32, width: f32) -> Lines {
    std::array::from_fn(|u| {
        if n == 1 || u >= n {
            return (1., [1.; 2]);
        }
        let (x, side) = line(u, n);
        let side = side * width;
        let gain = 1. / (n as f32).sqrt();
        (
            (x * detune / 12.).xexp2(),
            [gain * (1. - side).sqrt(), gain * (1. + side).sqrt()],
        )
    })
}
/// Which sound goes through which filter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Way {
    #[default]
    Row,
    Beside,
    Each,
}
#[derive(Clone, Copy, Default)]
pub struct Third {
    pub shape: Adsr,
    velocity: f32,
    pub pitch: f32,
    pub pitch2: f32,
    pub wave: f32,
    pub balance: f32,
    pub cutoff2: f32,
    pub noise: f32,
}
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Play {
    pub cutoff: f32,
    pub shape: f32,
    pub attack: f32,
    pub time: f32,
    pub level: f32,
}
#[derive(Clone, Copy, Default)]
pub struct Set {
    pub how: How,
    pub balance: f32,
    /// The second oscillator has a unison of its own.
    pub second: Option<(usize, Lines)>,
    /// The second filter, if it is on.
    pub tone: Option<Tone>,
    pub way: Way,
    pub across: f32,
    /// Rise and fall of the amp, then of the filter envelope.
    curves: [f32; 4],
    /// Only if it moves anything.
    pub third: Option<Third>,
    pub play: Play,
    /// Worked out once: compilers begin to compare the two settings above before
    /// they ask which instrument it is, and then read what another one has there.
    fits: bool,
}
impl Set {
    pub fn read(r: &mut Reader) -> Self {
        let how = How::ALL[r.index() % HOW.len()];
        let balance = r.share();
        let (n, detune, width) = (r.index().min(WIDE), r.share(), r.share());
        let mut tone = r.tone();
        let on = tone.mode > 0;
        tone.mode = tone.mode.saturating_sub(1);
        let way = [Way::Row, Way::Beside, Way::Each][r.index() % 3];
        let across = r.share();
        let curves = std::array::from_fn(|_| r.share());
        let (shape, velocity) = r.envelope();
        let third = Third {
            shape,
            velocity,
            pitch: r.raw(),
            pitch2: r.raw(),
            wave: r.share(),
            balance: r.share(),
            cutoff2: r.raw(),
            noise: r.share(),
        };
        let moves = [
            third.pitch,
            third.pitch2,
            third.wave,
            third.balance,
            third.cutoff2,
            third.noise,
        ];
        let play = Play {
            cutoff: r.raw(),
            shape: r.share(),
            attack: r.share(),
            time: r.share(),
            level: r.share(),
        };
        Self {
            how,
            balance,
            second: (n > 0).then(|| (n, lines(n, detune, width))),
            tone: on.then_some(tone),
            way,
            across,
            curves,
            third: moves.iter().any(|x| *x != 0.).then_some(third),
            fits: play.time != 0. || play.attack != 0.,
            play,
        }
    }
    /// Both envelopes with their bends.
    pub fn bend(&self, amp: &mut Adsr, shaper: &mut Adsr) {
        (amp.rise, amp.bend) = (self.curves[0], self.curves[1]);
        (shaper.rise, shaper.bend) = (self.curves[2], self.curves[3]);
    }
    /// An envelope as this key, struck this hard, has it.
    pub fn fit(&self, e: &Adsr, key: u8, velocity: f32) -> Adsr {
        let play = &self.play;
        if !self.fits() {
            return *e;
        }
        // At full tracking an octave up is twice as fast.
        let time = (play.time * (60. - key as f32) / 12.).xexp2();
        // At full reach the hardest note rises sixteen times as fast.
        let attack = (-4. * play.attack * velocity).xexp2();
        e.scaled(time * attack, time)
    }
    /// Whether a voice has envelopes of its own.
    pub fn fits(&self) -> bool {
        self.fits
    }
    /// The longest that a time gets on any key.
    pub fn longest(&self, frames: f32) -> f32 {
        let by = self.play.time;
        frames * (by * 5.).max(by * -5.6).xexp2()
    }
    /// Gain by the key: 6 dB for each octave at most.
    pub fn loud(&self, key: u8) -> f32 {
        match self.play.level {
            0. => 1.,
            by => (by * (key as f32 - 60.) / 12.).clamp(-8., 2.).xexp2(),
        }
    }
}
/// How much is heard of the first side and the second one. In the middle both
/// are as loud as they were set, and at either end only one is left.
pub fn shares(balance: f32) -> [f32; 2] {
    [(1. - balance).clamp(0., 1.), (1. + balance).clamp(0., 1.)]
}

/// Filters of the finer grid that have not heard anything yet.
fn filters() -> &'static Rates {
    static FRESH: OnceLock<Rates> = OnceLock::new();
    FRESH.get_or_init(rates)
}
/// Have them before the first note.
pub fn warm() {
    filters();
}

/// Steps of the finer grid that combinations are worked out on. What they make
/// goes far beyond hearing, and is taken away before it can fold back.
const FINE: usize = 4;
/// Furthest that a full second oscillator bends the first, against its own
/// frequency.
pub const DEEP: f32 = 4.;
/// Keeps a level that does not swing out of the filters.
const CALM: f32 = 0.999_35;

/// Two oscillators of one line, each by its phase.
pub struct Two<'a, A, B> {
    pub read: &'a A,
    pub other: &'a B,
    /// Turns per frame of the usual grid, below a half.
    pub shares: [f32; 2],
    pub levels: [f32; 2],
    pub gain: [f32; 2],
    /// The second starts over with the first.
    pub sync: bool,
}
#[derive(Clone)]
pub struct Voice {
    /// Phase of the first oscillator where the second bends it.
    bent: [u32; WIDE],
    down: [[Rates; 2]; 2],
    /// What went in and came out last, for `CALM`.
    calm: [[[f32; 2]; 2]; 2],
    pub filter: Filter,
    env: Env,
    pub balance: f32,
    pub pitch2: f32,
    pub noise: f32,
    /// Envelopes as this voice has them.
    pub amp: Adsr,
    pub shaper: Adsr,
}
impl Voice {
    pub fn new(set: &Set, amp: &Adsr, shaper: &Adsr, key: u8, velocity: f32) -> Self {
        let fresh = || filters().clone();
        Self {
            bent: [0; WIDE],
            down: [[fresh(), fresh()], [fresh(), fresh()]],
            calm: Default::default(),
            filter: Filter::default(),
            env: Env::default(),
            balance: set.balance,
            pitch2: 0.,
            noise: 0.,
            amp: set.fit(amp, key, velocity),
            shaper: set.fit(shaper, key, velocity),
        }
    }
    pub fn strike(&mut self) {
        self.env.strike();
    }
    pub fn release(&mut self) {
        self.env.release();
    }
    pub fn skip(&mut self, set: &Set, key: u8, velocity: f32, frames: f32) {
        if let Some(third) = &set.third {
            self.env.skip(&set.fit(&third.shape, key, velocity), frames);
        }
    }
    /// Level of the third envelope for the next frames, which it moves on by.
    /// What it does to this voice is kept here, apart from pitch and shape.
    pub fn look(&mut self, set: &Set, key: u8, velocity: f32) -> f32 {
        let Some(third) = &set.third else {
            (self.balance, self.pitch2, self.noise) = (set.balance, 0., 0.);
            return 0.;
        };
        let level = self.env.level() * lerp(1., velocity, third.velocity);
        let mut waste = [0f32; TICK];
        self.env
            .fill(&set.fit(&third.shape, key, velocity), &mut waste);
        self.balance = (set.balance + level * third.balance).clamp(-1., 1.);
        self.pitch2 = level * third.pitch2;
        self.noise = level * third.noise;
        level
    }
    /// Work out one line, and add it to both sides on the finer grid.
    #[inline(always)]
    pub fn cross<A: Fn(u32) -> f32, B: Fn(u32) -> f32>(
        &mut self,
        how: How,
        u: usize,
        two: &Two<A, B>,
        phase: [&mut u32; 2],
        out: [&mut Fine; 2],
        n: usize,
    ) {
        let step = |x: f32| (x as f64 * 4_294_967_296.) as u32;
        let steps = two.shares.map(|s| step(s / FINE as f32));
        let [a, b] = two.levels;
        let [first, second] = phase;
        let [side, other] = out;
        let mut bent = self.bent[u];
        let (read, reads) = (two.read, two.other);
        // A sign that turns within one step or two, not at once.
        let sharp = 1. / (std::f32::consts::TAU * two.shares[1] / FINE as f32 * 1.5).max(1e-6);
        let deep = DEEP * (2. * b) * (2. * b);
        for i in 0..n * FINE {
            let (x, y) = (read(*first), reads(*second));
            let both = match how {
                How::Ring => 2. * a * b * x * y,
                How::Level => a * x * (1. + 2. * b * y) / (1. + 2. * b),
                How::Lower => (a * x).min(b * y),
                How::Higher => (a * x).max(b * y),
                How::Flip => a * x * lerp(1., (y * sharp).clamp(-1., 1.), 2. * b),
                How::Frequency => {
                    let z = a * read(bent);
                    let by = steps[0] as f32 * (1. + deep * y);
                    bent = bent.wrapping_add(by as i64 as u32);
                    z
                }
                How::Mix | How::Sync => b * y,
            };
            for c in 0..2 {
                side[i][c] += a * x * two.gain[c];
                other[i][c] += both * two.gain[c];
            }
            *first = first.wrapping_add(steps[0]);
            *second = second.wrapping_add(steps[1]);
            if two.sync && *first < steps[0] {
                let ago = *first as f32 / steps[0].max(1) as f32;
                *second = (ago * steps[1] as f32) as u32;
            }
        }
        self.bent[u] = bent;
    }
    /// Bring the finer grid of one side back to frames, and add it.
    pub fn settle(&mut self, side: usize, fine: &Fine, gain: f32, out: &mut [[f32; 2]]) {
        for (y, part) in out.iter_mut().zip(fine.chunks_exact(FINE)) {
            for c in 0..2 {
                let x = self.down[side][c].down(&[part[0][c], part[1][c], part[2][c], part[3][c]]);
                let [was, come] = &mut self.calm[side][c];
                *come = x - *was + CALM * *come;
                *was = x;
                y[c] += *come * gain;
            }
        }
    }
}
/// Frames of one look on the finer grid.
pub type Fine = [[f32; 2]; TICK * FINE];
pub const SILENT: Fine = [[0.; 2]; TICK * FINE];
