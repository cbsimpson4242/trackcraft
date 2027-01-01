// SPDX-License-Identifier: GPL-3.0-or-later
//! Polysynth and wavetable synth: two oscillators with unison, a second pair
//! of simple sources, a filter, two envelopes and two slow oscillators. They
//! differ only in what an oscillator reads.
use super::{
    deeper::{self, shares as sides, How, Two, Way},
    dsp::{
        self, hash, increment, lerp, read, spread, step, tables, Adsr, Env, Filter, Lfo, Mip,
        Noise, EDGE, SIZE, TICK, WIDE,
    },
    params::*,
    voices::{Mods, Rules, Sound as Voice, Start},
    Program,
};
use crate::audio::exact::Exact;
use crate::audio::{
    modular::{
        dsp::{aligned, Harmonics, Wave},
        part::{Blend, BLENDS},
    },
    modulation::rush::{runs, Rushes},
};
use std::{array::from_fn, sync::OnceLock};

const SHAPES: Unit = Unit::Blend(&["Sine", "Tri", "Saw", "Pulse"]);
const fn oscillator(level: f32, tune: f32) -> [Param; 5] {
    [
        // Sine, triangle, saw and pulse, with everything in between.
        Param {
            id: "shape",
            name: "Shape",
            min: 0.,
            max: 300.,
            default: 200.,
            unit: SHAPES,
        },
        Param {
            id: "width",
            name: "Pulse width",
            min: 2.,
            max: 98.,
            default: 50.,
            unit: Unit::Percent,
        },
        semitones("tune", "Tune", 36., tune),
        cents("fine", "Fine"),
        percent("level", "Level", level),
    ]
}
const fn wave(level: f32, table: usize) -> [Param; 5] {
    [
        choice("table", "Table", WAVETABLES, table),
        percent("position", "Position", 0.),
        semitones("tune", "Tune", 36., 0.),
        cents("fine", "Fine"),
        percent("level", "Level", level),
    ]
}
const OSC1: &[Param] = &oscillator(80., 0.);
const OSC2: &[Param] = &oscillator(0., 0.);
const WAVE1: &[Param] = &wave(80., 0);
const WAVE2: &[Param] = &wave(0., 1);
const MIX: &[Param] = &[
    choice("sync", "Sync 2 to 1", &["Off", "On"], 0),
    percent("sub", "Sub level", 0.),
    choice("sub_shape", "Sub shape", &["Sine", "Square"], 0),
    choice("sub_octave", "Sub octave", &["-1", "-2"], 0),
    percent("noise", "Noise level", 0.),
    amount("noise_tilt", "Noise tilt", 0.),
];
const UNISON: &[Param] = &[
    count("voices", "Voices", WIDE, 1),
    Param {
        id: "detune",
        name: "Detune",
        min: 0.,
        max: 100.,
        default: 20.,
        unit: Unit::Cents,
    },
    percent("spread", "Spread", 60.),
    amount("env_shape", "Env to shape", 0.),
];
const OUT: &[Param] = &[decibels("level", "Output", -6.)];

type Groups = &'static [(&'static str, &'static str, &'static [Param])];
macro_rules! groups {
    ($one:expr, $two:expr $(, $more:expr)*) => {
        &[
            ("osc1", "Oscillator 1", $one),
            ("osc2", "Oscillator 2", $two),
            ("mix", "Mixer", MIX),
            ("unison", "Unison", UNISON),
            ("filter", "Filter", FILTER),
            ("filter_env", "Filter envelope", SHAPER),
            ("amp_env", "Amp envelope", ENVELOPE),
            ("lfo1", "LFO 1", LFO),
            ("lfo1_to", "LFO 1 to", LFO_TO),
            ("lfo2", "LFO 2", LFO),
            ("lfo2_to", "LFO 2 to", LFO_TO),
            ("voice", "Voices", VOICE),
            ("touch", "Expression", TOUCH),
            ("out", "Output", OUT),
            $($more,)*
            ("pair", "Pair", deeper::PAIR),
            ("filter2", "Filter 2", deeper::FILTER2),
            ("paths", "Filter paths", deeper::PATHS),
            ("curves", "Envelope curves", deeper::CURVES),
            ("env3", "Envelope 3", deeper::THIRD),
            ("env3_to", "Envelope 3 to", deeper::THIRD_TO),
            ("play", "Keys and force", deeper::PLAY),
        ]
    };
}
pub const POLYSYNTH: Groups = groups!(OSC1, OSC2);
pub const WAVETABLE: Groups = groups!(WAVE1, WAVE2, ("waves", "Waves", WAVES));
/// It came later, and so it stands behind everything.
const WAVES: &[Param] = &[
    choice("blend", "Blend", BLENDS, 0),
    // How a new place in a table is reached. Later still.
    choice("moves", "Position moves", &["In steps", "Smoothly"], 0),
];

// ------------------------------------------------------------ wavetables

pub const WAVETABLES: &[&str] = &[
    "Classic",
    "Pulse",
    "Harmonics",
    "Vowels",
    "Bell",
    "Digital",
    "Comb",
    "Reed",
];
/// Waveforms along a table.
pub const FRAMES: usize = 16;

/// Sine and cosine amplitude of harmonic `k` at place `t` of a table.
fn part(table: usize, t: f32, k: usize) -> (f32, f32) {
    let n = k as f32;
    let odd = k % 2 == 1;
    let bump = |centre: f32, width: f32| (-((n - centre) / width).powi(2)).xexp();
    let a = match table {
        // A sine opens up through a triangle and a square to a saw.
        0 => {
            let triangle = if odd {
                let sign = if k % 4 == 1 { 1. } else { -1. };
                sign / (n * n)
            } else {
                0.
            };
            let square = if odd { 1. / n } else { 0. };
            let sine = if k == 1 { 1. } else { 0. };
            let stops = [sine, triangle, square, 1. / n];
            let x = t * 3.;
            let i = (x as usize).min(2);
            lerp(stops[i], stops[i + 1], x - i as f32)
        }
        // From a square to a needle.
        1 => {
            let width = lerp(0.5, 0.04, t);
            let angle = std::f32::consts::PI * n * width;
            return (0., angle.xsin() / n * 1.2);
        }
        // Each step adds the next harmonic at full strength.
        2 => {
            let top = 1. + t * 15.;
            (top + 1. - n).clamp(0., 1.) * 0.8 / n.sqrt()
        }
        // A saw through the resonances of five vowels, for a voice near A2.
        3 => {
            const VOWELS: [[f32; 3]; 5] = [
                [730., 1090., 2440.],
                [530., 1840., 2480.],
                [270., 2290., 3010.],
                [570., 840., 2410.],
                [300., 870., 2240.],
            ];
            let x = t * 4.;
            let i = (x as usize).min(3);
            let gain = (0..3).map(|j| {
                let centre = lerp(VOWELS[i][j], VOWELS[i + 1][j], x - i as f32) / 110.;
                bump(centre, 1.1 + 0.35 * j as f32) * [1., 0.6, 0.35][j]
            });
            (gain.sum::<f32>() + 0.03) / n.sqrt()
        }
        // Few and far harmonics that move apart.
        4 => {
            let peaks = [1., 3. + 2. * t, 7. + 5. * t, 13. + 9. * t, 21. + 17. * t];
            let levels = peaks.iter().zip([1., 0.7, 0.55, 0.4, 0.3]);
            levels.map(|(&c, l)| bump(c, 0.7) * l).sum()
        }
        // A random but fixed spectrum, denser along the table.
        5 => {
            let pick = |f: u32| {
                let h = hash(k as u32 * 77, f);
                let on = (h >> 8) % 100 < 25 + 50 * f / FRAMES as u32;
                if on || k == 1 {
                    spread(h) / n.xpowf(0.7)
                } else {
                    0.
                }
            };
            pick((t * (FRAMES - 1) as f32).round() as u32)
        }
        // A saw with notches that sweep down.
        6 => {
            let delay = lerp(0.02, 0.35, t);
            (std::f32::consts::PI * n * delay).xcos().abs() / n
        }
        // Odd harmonics with a soft top that brightens.
        _ => {
            let top = (-n / lerp(3., 40., t)).xexp();
            top * if odd { 1. } else { 0.25 * t } / n.xpowf(0.6)
        }
    };
    (a, 0.)
}
/// The waveforms of one table.
type Row = [OnceLock<Vec<Mip>>; WAVETABLES.len()];
/// The same with every harmonic at one phase, for a blend in which none of them
/// cancel each other.
fn level_table(table: usize) -> &'static [Mip] {
    static ALL: Row = [const { OnceLock::new() }; WAVETABLES.len()];
    let table = table.min(WAVETABLES.len() - 1);
    let plain = wavetable(table);
    ALL[table].get_or_init(|| {
        let frame = |f: usize| -> Harmonics {
            let t = f as f32 / (FRAMES - 1) as f32;
            let all = (0..=dsp::FULL).map(|k| if k == 0 { (0., 0.) } else { part(table, t, k) });
            all.map(|(s, c)| (s as f64, c as f64)).unzip()
        };
        let all: Vec<Harmonics> = (0..FRAMES).map(frame).collect();
        let level = aligned(&all).unwrap_or(all);
        let sine = &tables().sine;
        let made = level.iter().zip(plain).map(|((s, c), plain)| {
            let mut mip = Mip::new(sine, |k| (s[k] as f32, c[k] as f32));
            mip.scale(plain.gain());
            mip
        });
        made.collect()
    })
}
pub fn warm() {
    (0..WAVETABLES.len()).for_each(|i| {
        level_table(i);
    });
}
/// A table's waveforms, made when it is first chosen.
pub fn wavetable(table: usize) -> &'static [Mip] {
    static ALL: Row = [const { OnceLock::new() }; WAVETABLES.len()];
    ALL[table.min(WAVETABLES.len() - 1)].get_or_init(|| {
        let sine = &tables().sine;
        (0..FRAMES)
            .map(|f| {
                let t = f as f32 / (FRAMES - 1) as f32;
                let mut mip = Mip::new(sine, |k| part(table, t, k));
                let peak = mip.peak().max(1e-6);
                mip.scale(1. / peak);
                mip
            })
            .collect()
    })
}

/// Two reads that together make an oscillator.
#[derive(Clone, Copy)]
struct Taps<'a> {
    a: &'a [f32; SIZE + 1],
    b: &'a [f32; SIZE + 1],
    wa: f32,
    wb: f32,
    /// Phase of the second read.
    offset: u32,
}
impl Taps<'_> {
    #[inline(always)]
    fn at(&self, phase: u32) -> f32 {
        self.wa * read(self.a, phase) + self.wb * read(self.b, phase.wrapping_add(self.offset))
    }
}
/// The same out of a table of the user's own.
#[derive(Clone, Copy)]
struct Pair<'a> {
    a: &'a Wave,
    b: &'a Wave,
    share: f32,
}
impl Pair<'_> {
    #[inline(always)]
    fn at(&self, phase: u32) -> f32 {
        // As many bits as fit, so that it never becomes a whole turn.
        let t = (phase >> 8) as f32 * (1. / (1u32 << 24) as f32);
        let a = self.a.read(t);
        a + (self.b.read(t) - a) * self.share
    }
}
#[derive(Clone, Copy)]
enum Tap<'a> {
    Two(Taps<'a>),
    Own(Pair<'a>),
}
impl Tap<'_> {
    #[inline(always)]
    fn at(&self, phase: u32) -> f32 {
        match self {
            Self::Two(t) => t.at(phase),
            Self::Own(t) => t.at(phase),
        }
    }
}
/// An oscillator that starts over with each cycle of another one. Tables are
/// no help here, as the cut falls anywhere. The plain shape is used instead,
/// and every step in it is corrected on its own.
struct Edges<'a> {
    /// Levels of sine, triangle, saw and the later saw that makes a pulse.
    parts: [f32; 4],
    /// Phase where the later saw starts over.
    late: f32,
    /// Wavetables have no plain shape.
    taps: Option<Tap<'a>>,
}
impl<'a> Edges<'a> {
    fn new(set: &Set, shape: f32, width: f32, taps: Tap<'a>) -> Self {
        let x = shape.clamp(0., 3.);
        let f = x.fract();
        let parts = match x as usize {
            0 => [1. - f, f, 0., 0.],
            1 => [0., 1. - f, f, 0.],
            2 => [0., 0., 1., f],
            _ => [0., 0., 1., 1.],
        };
        Self {
            parts: if set.wavetable { [0.; 4] } else { parts },
            late: 1. - width.clamp(0.02, 0.98),
            taps: set.wavetable.then_some(taps),
        }
    }
    fn at(&self, p: f32) -> f32 {
        if let Some(taps) = &self.taps {
            return taps.at((p * WHOLE) as i64 as u32);
        }
        let [a, b, c, d] = self.parts;
        let mut y = 0.;
        if a > 0. {
            y += a * (std::f32::consts::TAU * p).xsin();
        }
        if b > 0. {
            y += b * (1. - 4. * ((p + 0.25).fract() - 0.5).abs());
        }
        let later = if p >= self.late {
            p - self.late
        } else {
            p - self.late + 1.
        };
        y + c * (1. - 2. * p) - d * (1. - 2. * later)
    }
    /// Add frames to `out`, `EDGE` samples late, and return the phase after.
    fn follow(
        &self,
        ring: &mut [f32; 2 * EDGE],
        at: usize,
        (master, slave): (u32, u32),
        steps: [u32; 2],
        level: f32,
        out: &mut [f32],
    ) -> u32 {
        let t = tables();
        let [_, _, saw, later] = self.parts;
        let step = steps[1] as f32 / WHOLE;
        let (mut p, mut q) = (master, slave as f32 / WHOLE);
        for (i, y) in out.iter_mut().enumerate() {
            let at = (at + i) % (2 * EDGE);
            ring[(at + EDGE) % (2 * EDGE)] += self.at(q);
            *y += level * ring[at];
            ring[at] = 0.;
            let next = (at + 1) % (2 * EDGE);
            p = p.wrapping_add(steps[0]);
            let over = p < steps[0];
            // Share of this step that lies after the master started over.
            let ago = if over { p as f32 / steps[0] as f32 } else { 0. };
            let end = q + step * (1. - ago);
            let mut jump = |place: f32, size: f32| {
                if size != 0. && q < place && place <= end {
                    t.correct(ring, next, size, ago + (end - place) / step.max(1e-9));
                }
            };
            jump(self.late, -2. * later);
            jump(1., 2. * saw);
            jump(1. + self.late, -2. * later);
            let end = if end >= 1. { end - 1. } else { end };
            q = end;
            if over {
                t.correct(ring, next, self.at(0.) - self.at(end), ago);
                q = step * ago;
            }
        }
        (q * WHOLE) as i64 as u32
    }
}
/// Steps of a phase in one turn.
const WHOLE: f32 = 4294967296.;
#[derive(Clone, Copy, Default)]
struct Osc {
    /// 0 to 3 for the polysynth and 0 to 1 for a table.
    shape: f32,
    width: f32,
    table: usize,
    tune: f32,
    level: f32,
}
impl Osc {
    fn taps(
        &self,
        (tabled, how): (Option<&'static [Mip]>, Blend),
        shape: f32,
        width: f32,
        share: f32,
    ) -> Taps<'static> {
        let level = dsp::level(share);
        if let Some(frames) = tabled {
            let x = shape.clamp(0., 1.) * (FRAMES - 1) as f32;
            let i = (x as usize).min(FRAMES - 2);
            let f = how.share(x - i as f32);
            return Taps {
                a: frames[i].at(level),
                b: frames[i + 1].at(level),
                wa: 1. - f,
                wb: f,
                offset: 0,
            };
        }
        let t = tables();
        let x = shape.clamp(0., 3.);
        let f = x.fract();
        match x as usize {
            0 => Taps {
                a: &t.sine,
                b: t.triangle.at(level),
                wa: 1. - f,
                wb: f,
                offset: 0,
            },
            1 => Taps {
                a: t.triangle.at(level),
                b: t.saw.at(level),
                wa: 1. - f,
                wb: f,
                offset: 0,
            },
            // A pulse is a saw less a later one.
            n => Taps {
                a: t.saw.at(level),
                b: t.saw.at(level),
                wa: 1.,
                wb: -if n == 2 { f } else { 1. },
                offset: (width.clamp(0.02, 0.98) * 4294967296.) as u32,
            },
        }
    }
}

#[derive(Clone, Default)]
pub struct Set {
    wavetable: bool,
    osc: [Osc; 2],
    sources: [Option<&'static [Mip]>; 2],
    /// How the waves of a table go over into each other.
    how: Blend,
    /// The place in a table goes straight from one look to the next.
    smooth: bool,
    sync: bool,
    sub: f32,
    sub_square: bool,
    sub_octave: f32,
    noise: f32,
    tilt: f32,
    unison: usize,
    /// Pitch factor, and gain left and right, of each unison voice.
    lines: deeper::Lines,
    env_shape: f32,
    tone: Tone,
    shaper: Adsr,
    shaper_velocity: f32,
    pub amp: Adsr,
    velocity: f32,
    sways: [Sway; 2],
    pub rules: Rules,
    touch: Touch,
    level: f32,
    deeper: deeper::Set,
}
impl Set {
    pub fn new(wavetable: bool) -> Self {
        deeper::warm();
        Self {
            wavetable,
            ..Self::default()
        }
    }
    pub fn read(&mut self, r: &mut Reader) {
        for osc in &mut self.osc {
            if self.wavetable {
                osc.table = r.index();
                osc.shape = r.share();
            } else {
                osc.shape = r.share();
                osc.width = r.share();
            }
            osc.tune = r.raw() + r.share();
            osc.level = r.share();
        }
        self.sync = r.index() == 1;
        self.sub = r.share();
        self.sub_square = r.index() == 1;
        self.sub_octave = 12. * (r.raw() + 1.);
        self.noise = r.share();
        self.tilt = r.share();
        self.unison = r.index().clamp(1, WIDE);
        let detune = r.share();
        let width = r.share();
        self.lines = deeper::lines(self.unison, detune, width);
        self.env_shape = r.share();
        self.tone = r.tone();
        (self.shaper, self.shaper_velocity) = r.envelope();
        (self.amp, self.velocity) = r.envelope();
        self.sways = [r.sway(), r.sway()];
        self.rules = r.rules();
        self.touch = r.touch();
        self.level = r.gain();
        if self.wavetable {
            self.how = Blend::of(r.raw());
            self.smooth = r.index() == 1;
            let made = match self.how {
                Blend::Spectral => level_table,
                _ => wavetable,
            };
            self.sources = self.osc.map(|o| Some(made(o.table)));
        }
        self.deeper = deeper::Set::read(r);
        self.deeper.bend(&mut self.amp, &mut self.shaper);
    }
    /// Frames that a voice needs after its key came up.
    pub fn tail(&self) -> u64 {
        self.deeper.longest(self.amp.release) as u64 + 1
    }
    /// Unison lines of an oscillator.
    fn count(&self, o: usize) -> usize {
        match self.deeper.second {
            Some((n, _)) if o == 1 => n,
            _ => self.unison,
        }
    }
    fn lines(&self, o: usize) -> &deeper::Lines {
        match &self.deeper.second {
            Some((_, lines)) if o == 1 => lines,
            _ => &self.lines,
        }
    }
}

#[derive(Clone)]
pub struct Sound {
    phase: [[u32; WIDE]; 2],
    /// Coming output of the synced oscillator, with its corrected steps.
    ring: [[f32; 2 * EDGE]; WIDE],
    at: usize,
    sub: u32,
    noise: Noise,
    amp: Env,
    shaper: Env,
    lfo: [Lfo; 2],
    filter: Filter,
    velocity: f32,
    /// Found at the last look, for the frames up to the next one.
    share: [f32; 2],
    shape: [f32; 2],
    /// Where the shape was at the last look, if there was one.
    was: Option<[f32; 2]>,
    looked: bool,
    /// What is played now comes from there, and so many frames on the way to
    /// the next look have passed.
    on_way: Option<([f32; 2], usize)>,
    width: [f32; 2],
    tremolo: [f32; 2],
    frame: usize,
    /// Pitch and cutoff as they were looked at last.
    base: ([f32; 2], f32),
    key: u8,
    deeper: deeper::Voice,
}
impl Voice for Sound {
    type Set = Set;
    fn new(set: &Set, p: &Program, s: &Start) -> Self {
        let random = |k: u32| hash(s.seed, k);
        Self {
            // One line starts at zero. More start apart, or they would beat.
            phase: from_fn(|o| {
                from_fn(|u| {
                    if set.count(o) == 1 {
                        0
                    } else {
                        random((o * WIDE + u) as u32)
                    }
                })
            }),
            ring: [[0.; 2 * EDGE]; WIDE],
            at: 0,
            sub: 0,
            noise: Noise::at(s.seed, p.rate),
            amp: Env::default(),
            shaper: Env::default(),
            lfo: from_fn(|i| Lfo::new(&set.sways[i].slow, s.when(), random(100 + i as u32))),
            filter: Filter::new(p.rate),
            velocity: s.velocity,
            share: [0.; 2],
            shape: [0.; 2],
            was: None,
            looked: false,
            on_way: None,
            width: [0.5; 2],
            tremolo: [1.; 2],
            frame: 0,
            base: ([0.; 2], 0.),
            key: s.key,
            deeper: deeper::Voice::new(
                &set.deeper,
                (&set.amp, &set.shaper),
                (s.key, s.velocity),
                p.rate,
            ),
        }
    }
    fn strike(&mut self, velocity: f32) {
        self.velocity = velocity;
        self.deeper.strike();
        self.amp.strike();
        self.shaper.strike();
    }
    fn release(&mut self, _: &Set, _: &Program) {
        self.amp.release();
        self.shaper.release();
        self.deeper.release();
    }
    fn skip(&mut self, set: &Set, _: &Program, frames: u64) {
        self.amp.skip(&self.deeper.amp, frames as f32);
        self.shaper.skip(&self.deeper.shaper, frames as f32);
        let (key, velocity) = (self.key, self.velocity);
        self.deeper.skip(&set.deeper, key, velocity, frames as f32);
        for (lfo, s) in self.lfo.iter_mut().zip(&set.sways) {
            lfo.next(&s.slow, frames as f32);
        }
    }
    fn look(&mut self, set: &Set, p: &Program, m: &Mods) {
        let mut waste = [0f32; TICK];
        let lfo: [f32; 2] = from_fn(|i| self.lfo[i].next(&set.sways[i].slow, TICK as f32));
        let sum = |f: fn(&Sway) -> f32| lfo[0] * f(&set.sways[0]) + lfo[1] * f(&set.sways[1]);
        let env = self.shaper.level() * lerp(1., self.velocity, set.shaper_velocity);
        let deeper = &set.deeper;
        self.key = m.key;
        self.deeper.amp = deeper.fit(&set.amp, m.key, self.velocity);
        self.deeper.shaper = deeper.fit(&set.shaper, m.key, self.velocity);
        self.shaper.fill(&self.deeper.shaper, &mut waste);
        let third = self.deeper.look(deeper, m.key, self.velocity);
        let to = |f: fn(&deeper::Third) -> f32| deeper.third.as_ref().map_or(0., |t| third * f(t));
        let pitch = m.pitch + sum(|s| s.pitch) + to(|t| t.pitch);
        let shape = sum(|s| s.shape) + env * set.env_shape + m.timbre * set.touch.timbre_shape;
        let shape = shape + to(|t| t.wave) + deeper.play.shape * self.velocity;
        let apart = [0., self.deeper.pitch2];
        // The first look has nothing to come from.
        let was = std::mem::replace(&mut self.looked, true).then_some(self.shape);
        for (i, (osc, apart)) in set.osc.iter().zip(apart).enumerate() {
            self.share[i] = increment(pitch + osc.tune + apart, p.rate);
            if set.wavetable {
                self.shape[i] = osc.shape + shape;
            } else if osc.shape >= 2.5 {
                // A pulse moves its width instead.
                self.shape[i] = osc.shape;
                self.width[i] = osc.width + shape * 0.5;
            } else {
                self.shape[i] = osc.shape + shape * 3.;
                self.width[i] = osc.width;
            }
        }
        let octaves = env * set.tone.envelope
            + sum(|s| s.cutoff)
            + m.pressure * set.touch.pressure_cutoff
            + m.timbre * set.touch.timbre_cutoff
            + (pitch - 60.) / 12. * set.tone.track
            + deeper.play.cutoff * self.velocity;
        let cutoff = (set.tone.cutoff * octaves.xexp2()).clamp(16., 20_000.);
        let tone = &set.tone;
        self.filter
            .tune(tone.mode, cutoff, tone.resonance, tone.drive);
        self.was = was;
        self.base = (self.share, cutoff);
        if let Some(tone) = &deeper.tone {
            let octaves = env * tone.envelope
                + to(|t| t.cutoff2)
                + (pitch - 60.) / 12. * tone.track
                + deeper.play.cutoff * self.velocity;
            let cutoff = (tone.cutoff * octaves.xexp2()).clamp(16., 20_000.);
            let filter = &mut self.deeper.filter;
            filter.tune(tone.mode, cutoff, tone.resonance, tone.drive);
        }
        let dip = |i: usize| 1. - set.sways[i].level * (0.5 - 0.5 * lfo[i]);
        let louder = 1. + m.pressure * set.touch.pressure_level;
        let level = dip(0) * dip(1) * louder * lerp(1., self.velocity, set.velocity) * set.level;
        let level = level * deeper.loud(m.key);
        self.tremolo[0] = self.tremolo[1];
        self.tremolo[1] = level;
        if self.frame == 0 {
            self.tremolo[0] = level;
        }
        self.frame = 0;
    }
    fn rush(&mut self, set: &Set, p: &Program, out: &mut [[f32; 2]], rush: Rushes) {
        let n = out.len();
        let shape = self.shape;
        let was = self.was.filter(|was| set.smooth && *was != shape);
        // Where the oscillators only add up, both ends of the way are read and
        // one fades into the other. Otherwise each frame has its own place.
        let sync = set.sync || set.deeper.how == How::Sync;
        let fades = set.deeper.how.adds() && !sync && rush.position == [None; 2];
        let slides = was.is_some() && !fades;
        // What the second filter gets for itself, if there are two ways.
        let mut second = [[0f32; 2]; TICK];
        let second = &mut second[..n];
        let each = set.deeper.tone.is_some() && set.deeper.way == Way::Each;
        runs(rush.pitch, n, |part, by| {
            if let Some(by) = by {
                let factor = (by / 12.).xexp2();
                self.share = self.base.0.map(|x| x * factor);
            }
            if rush.position == [None; 2] && !slides {
                let apart = each.then_some(&mut second[part.clone()]);
                self.on_way = was.map(|was| (was, self.frame + part.start));
                self.sources(set, p, &mut out[part], apart);
                self.on_way = None;
                return;
            }
            for i in part {
                for ((now, base), by) in self.shape.iter_mut().zip(shape).zip(rush.position) {
                    *now = base + by.map_or(0., |by| by[i]);
                }
                if let Some(was) = was {
                    // What is still missing on the way from the last look.
                    let left = 1. - (self.frame + i + 1) as f32 / TICK as f32;
                    for (now, (was, to)) in self.shape.iter_mut().zip(was.iter().zip(shape)) {
                        *now += (was - to) * left.max(0.);
                    }
                }
                let apart = each.then_some(&mut second[i..i + 1]);
                self.sources(set, p, &mut out[i..i + 1], apart);
            }
        });
        self.shape = shape;
        let aim = (set.tone.mode, self.base.1, set.tone.resonance);
        if set.deeper.tone.is_some() {
            if set.deeper.way == Way::Beside {
                second.copy_from_slice(out);
            }
            self.filter.rush(aim, rush.cutoff, out);
            if set.deeper.way == Way::Row {
                self.deeper.filter.run(out);
            } else {
                self.deeper.filter.run(second);
                let [a, b] = sides(set.deeper.across);
                for (y, x) in out.iter_mut().zip(second) {
                    *y = [0, 1].map(|c| y[c] * a + x[c] * b);
                }
            }
        } else if set.count(0) == 1 && set.count(1) == 1 {
            let mut mono = [[0f32]; TICK];
            let mono = &mut mono[..n];
            for (x, y) in mono.iter_mut().zip(&*out) {
                x[0] = y[0];
            }
            self.filter.rush(aim, rush.cutoff, mono);
            for (y, x) in out.iter_mut().zip(mono) {
                *y = [x[0]; 2];
            }
        } else {
            self.filter.rush(aim, rush.cutoff, out);
        }
        let mut env = [0f32; TICK];
        let amp = match set.deeper.fits() {
            true => &self.deeper.amp,
            false => &set.amp,
        };
        self.amp.fill(amp, &mut env[..n]);
        let [a, b] = self.tremolo;
        for (i, (y, e)) in out.iter_mut().zip(env).enumerate() {
            let gain = e * lerp(a, b, (self.frame + i) as f32 / TICK as f32);
            *y = y.map(|x| x * gain);
        }
        self.frame += n;
    }
}
/// The same on the way from one look to the next, so many frames after it.
#[inline(always)]
fn lay_from(
    mix: &mut [f32],
    level: f32,
    (tap, from): (Tap, Option<(Tap, usize)>),
    phase: &mut u32,
    step: u32,
) {
    let Some((from, at)) = from else {
        return lay(mix, level, tap, phase, step);
    };
    for (i, y) in mix.iter_mut().enumerate() {
        let share = (at + i + 1) as f32 / TICK as f32;
        let (a, b) = (from.at(*phase), tap.at(*phase));
        *y += level * (a + (b - a) * share.min(1.));
        *phase = phase.wrapping_add(step);
    }
}
/// Add an oscillator to a mix that begins as silence.
#[inline(always)]
fn lay(mix: &mut [f32], level: f32, tap: Tap, phase: &mut u32, step: u32) {
    match tap {
        Tap::Two(t) => read_on(mix, level, |p| t.at(p), phase, step),
        Tap::Own(t) => read_on(mix, level, |p| t.at(p), phase, step),
    }
}
#[inline(always)]
fn read_on(mix: &mut [f32], level: f32, read: impl Fn(u32) -> f32, phase: &mut u32, step: u32) {
    for y in mix {
        *y += level * read(*phase);
        *phase = phase.wrapping_add(step);
    }
}
fn add(out: &mut [[f32; 2]], mix: &[f32], gain: [f32; 2]) {
    for (y, x) in out.iter_mut().zip(mix) {
        y[0] += *x * gain[0];
        y[1] += *x * gain[1];
    }
}
impl Sound {
    /// What an oscillator reads at this pitch.
    #[inline(always)]
    fn tap<'a>(&self, set: &Set, p: &'a Program, i: usize, share: f32) -> Tap<'a> {
        self.tap_at(set, p, i, share, self.shape[i])
    }
    /// What it read at the last look, while it is on its way from there.
    #[inline(always)]
    fn tap_from<'a>(
        &self,
        set: &Set,
        p: &'a Program,
        i: usize,
        share: f32,
    ) -> Option<(Tap<'a>, usize)> {
        let (was, at) = self.on_way?;
        Some((self.tap_at(set, p, i, share, was[i]), at))
    }
    #[inline(always)]
    fn tap_at<'a>(&self, set: &Set, p: &'a Program, i: usize, share: f32, shape: f32) -> Tap<'a> {
        match p.tables[i].as_deref().filter(|_| set.wavetable) {
            Some(t) => {
                let (a, b, share) = t.pick(set.how, shape, t.top(share));
                Tap::Own(Pair { a, b, share })
            }
            None => {
                let source = (set.sources[i], set.how);
                Tap::Two(set.osc[i].taps(source, shape, self.width[i], share))
            }
        }
    }
    /// Both oscillators where they do more than add up, or where they differ in
    /// their unison or their way through the filters.
    fn pairs(
        &mut self,
        set: &Set,
        p: &Program,
        sync: bool,
        out: &mut [[f32; 2]],
        apart: Option<&mut [[f32; 2]]>,
    ) {
        let (n, how) = (out.len(), set.deeper.how);
        let sides = sides(self.deeper.balance);
        let level = |i: usize, share: f32| {
            if share < 0.5 {
                set.osc[i].level * 0.5
            } else {
                0.
            }
        };
        if !how.adds() {
            // Both on a finer grid, each line with one of the other side.
            let mut fine = [deeper::SILENT; 2];
            let counts = [set.count(0), set.count(1)];
            let wide = usize::from(counts[1] > counts[0]);
            for u in 0..counts[wide] {
                let factor = [0, 1].map(|i| set.lines(i)[u % counts[i]].0);
                let shares = [0, 1].map(|i| self.share[i] * factor[i]);
                let levels = [0, 1].map(|i| level(i, shares[i]));
                let bend = match how {
                    How::Frequency => 0.5 + deeper::DEEP * 2. * levels[1] * levels[1],
                    _ => 1.,
                };
                let first = self.tap(set, p, 0, shares[0] * bend);
                let second = self.tap(set, p, 1, shares[1]);
                let two = Two {
                    read: &|phase| first.at(phase),
                    other: &|phase| second.at(phase),
                    shares: shares.map(|s| s.min(0.49)),
                    levels,
                    gain: set.lines(wide)[u].1,
                    sync,
                };
                let [a, b] = &mut self.phase;
                let [side, other] = &mut fine;
                let phase = [&mut a[u], &mut b[u]];
                self.deeper.cross(how, u, &two, phase, [side, other], n);
            }
            self.deeper.settle(0, &fine[0], sides[0], out);
            self.deeper
                .settle(1, &fine[1], sides[1], apart.unwrap_or(out));
            return;
        }
        let masters = self.phase[0];
        for u in 0..set.count(0) {
            let (factor, gain) = set.lines(0)[u];
            let share = self.share[0] * factor;
            let mut mix = [0f32; TICK];
            let level = level(0, share) * sides[0];
            let tap = (self.tap(set, p, 0, share), self.tap_from(set, p, 0, share));
            lay_from(
                &mut mix[..n],
                level,
                tap,
                &mut self.phase[0][u],
                step(share),
            );
            add(out, &mix, gain);
        }
        let out = apart.unwrap_or(out);
        for u in 0..set.count(1) {
            let (factor, gain) = set.lines(1)[u];
            let share = self.share[1] * factor;
            let mut mix = [0f32; TICK];
            let level = level(1, share) * sides[1];
            let tap = self.tap(set, p, 1, share);
            if sync {
                // Each line starts over with one of the first oscillator.
                let v = u % set.count(0);
                let first = step(self.share[0] * set.lines(0)[v].0);
                let edges = Edges::new(set, self.shape[1], self.width[1], tap);
                let phases = (masters[v], self.phase[1][u]);
                let ring = &mut self.ring[u];
                let steps = [first, step(share)];
                let mix = &mut mix[..n];
                self.phase[1][u] = edges.follow(ring, self.at, phases, steps, level, mix);
            } else {
                let tap = (tap, self.tap_from(set, p, 1, share));
                lay_from(
                    &mut mix[..n],
                    level,
                    tap,
                    &mut self.phase[1][u],
                    step(share),
                );
            }
            add(out, &mix, gain);
        }
    }
    /// What goes into the filter. The second oscillator goes somewhere else if
    /// it has a place of its own.
    fn sources(
        &mut self,
        set: &Set,
        p: &Program,
        out: &mut [[f32; 2]],
        apart: Option<&mut [[f32; 2]]>,
    ) {
        let t = tables();
        let n = out.len();
        let how = set.deeper.how;
        let sync = set.sync || how == How::Sync;
        let sides = sides(self.deeper.balance);
        let plain = how.adds() && set.deeper.second.is_none() && apart.is_none();
        if !plain {
            self.pairs(set, p, sync, out, apart);
        }
        for u in 0..if plain { set.unison } else { 0 } {
            let (factor, gain) = set.lines[u];
            let shares = self.share.map(|s| s * factor);
            let steps = shares.map(step);
            let taps = [0, 1].map(|i| self.tap(set, p, i, shares[i]));
            let from = [0, 1].map(|i| self.tap_from(set, p, i, shares[i]));
            // What passes half of the sample rate cannot be heard.
            let level = [0, 1].map(|i| {
                if shares[i] < 0.5 {
                    set.osc[i].level * 0.5 * sides[i]
                } else {
                    0.
                }
            });
            let mut mix = [0f32; TICK];
            let mix = &mut mix[..n];
            let [mut p, mut q] = [self.phase[0][u], self.phase[1][u]];
            if level[0] > 0. {
                lay_from(mix, level[0], (taps[0], from[0]), &mut p, steps[0]);
            } else {
                p = p.wrapping_add(steps[0].wrapping_mul(n as u32));
            }
            if sync && level[1] > 0. {
                let edges = Edges::new(set, self.shape[1], self.width[1], taps[1]);
                let master = self.phase[0][u];
                q = edges.follow(
                    &mut self.ring[u],
                    self.at,
                    (master, q),
                    steps,
                    level[1],
                    mix,
                );
            } else if level[1] > 0. {
                lay_from(mix, level[1], (taps[1], from[1]), &mut q, steps[1]);
            } else {
                q = q.wrapping_add(steps[1].wrapping_mul(n as u32));
            }
            (self.phase[0][u], self.phase[1][u]) = (p, q);
            for (y, x) in out.iter_mut().zip(mix) {
                y[0] += *x * gain[0];
                y[1] += *x * gain[1];
            }
        }
        self.at = (self.at + n) % (2 * EDGE);
        if set.sub > 0. {
            let share = self.share[0] * (-set.sub_octave / 12.).xexp2();
            let (add, saw) = (step(share), t.saw.at(dsp::level(share)));
            for y in out.iter_mut() {
                let x = if set.sub_square {
                    read(saw, self.sub) - read(saw, self.sub.wrapping_add(1 << 31))
                } else {
                    read(&t.sine, self.sub)
                };
                self.sub = self.sub.wrapping_add(add);
                *y = y.map(|y| y + x * set.sub * 0.5);
            }
        }
        let noise = set.noise + self.deeper.noise;
        if noise > 0. {
            for y in out.iter_mut() {
                let x = self.noise.next(set.tilt) * noise * 0.4;
                *y = y.map(|y| y + x);
            }
        }
    }
}

/// One cycle of an oscillator without a limit on its harmonics.
pub fn shape_picture(shape: f32, width: f32, t: f32) -> f32 {
    let set = Set::default();
    let sine = &tables().sine;
    let unused = Taps {
        a: sine,
        b: sine,
        wa: 0.,
        wb: 0.,
        offset: 0,
    };
    let y = Edges::new(&set, shape, width, Tap::Two(unused)).at(t.fract());
    // The mean of a narrow pulse moves with its width.
    y.clamp(-2., 2.) / if shape > 2.5 { 1.4 } else { 1. }
}
pub fn table_picture(table: usize, how: Blend, position: f32, t: f32) -> f32 {
    let osc = Osc::default();
    let source = (Some(wavetable(table)), how);
    let taps = osc.taps(source, position, 0.5, 0.002);
    taps.at((t.fract() * WHOLE) as i64 as u32)
}
