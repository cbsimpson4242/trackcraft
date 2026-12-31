// SPDX-License-Identifier: GPL-3.0-or-later
//! Drawbar organ: nine sines for each key, percussion on the first key of a
//! phrase, key click, a scanner that bends and doubles, and a turning speaker.
use super::{
    dsp::{
        increment, lerp, read, soften, step, tables, Adsr, Decay, Env, Lfo, Noise, Slow, TICK,
    },
    params::*,
    voices::{Mods, Rules, Sound as Voice, Start},
    Program,
};
use crate::audio::exact::Exact;
use crate::audio::modulation::rush::{runs, Rushes};

/// Harmonics of the 16 foot pipe that the drawbars add.
const BARS: usize = 9;
const HARMONICS: [f32; BARS] = [1., 3., 2., 4., 6., 8., 10., 12., 16.];

const fn bar(id: &'static str, name: &'static str, default: f32) -> Param {
    Param {
        id,
        name,
        min: 0.,
        max: 8.,
        default,
        unit: Unit::Level,
    }
}
pub const GROUPS: &[(&str, &str, &[Param])] = &[
    (
        "low",
        "Low drawbars",
        &[
            bar("bar16", "16'", 8.),
            bar("bar5", "5 1/3'", 8.),
            bar("bar8", "8'", 8.),
            bar("bar4", "4'", 0.),
            bar("bar2_2", "2 2/3'", 0.),
        ],
    ),
    (
        "high",
        "High drawbars",
        &[
            bar("bar2", "2'", 0.),
            bar("bar1_3", "1 3/5'", 0.),
            bar("bar1_1", "1 1/3'", 0.),
            bar("bar1", "1'", 0.),
        ],
    ),
    (
        "percussion",
        "Percussion",
        &[
            choice("on", "Percussion", &["Off", "2nd", "3rd"], 0),
            percent("level", "Level", 60.),
            time("decay", "Decay", 5_000., 400.),
            percent("click", "Key click", 25.),
            percent("click_off", "Release click", 10.),
        ],
    ),
    (
        "speaker",
        "Speaker",
        &[
            choice("speed", "Turns", &["Stopped", "Slow", "Fast"], 1),
            percent("depth", "Depth", 40.),
            percent("vibrato", "Vibrato", 0.),
            hertz("vibrato_rate", "Vibrato rate", 1., 12., 6.8),
            percent("chorus", "Chorus", 0.),
        ],
    ),
    (
        "keys",
        "Keys",
        &[
            time("attack", "Attack", 2_000., 3.),
            time("release", "Release", 5_000., 12.),
            percent("velocity", "Velocity", 0.),
            count("count", "Voices", super::MAX_VOICES, 32),
            Param {
                id: "bend",
                name: "Bend range",
                min: 0.,
                max: 48.,
                default: 2.,
                unit: Unit::Semitones,
            },
        ],
    ),
    (
        "out",
        "Output",
        &[
            percent("drive", "Drive", 10.),
            percent("swell", "Pressure swell", 50.),
            decibels("level", "Output", -6.),
        ],
    ),
];

#[derive(Clone, Default)]
pub struct Set {
    bars: [f32; BARS],
    percussion: usize,
    percussion_level: f32,
    percussion_decay: f32,
    click: f32,
    click_off: f32,
    turning: Slow,
    /// Turning speaker, stopped or not.
    depth: f32,
    vibrato: f32,
    scanner: Slow,
    chorus: f32,
    env: Adsr,
    pub release: f32,
    velocity: f32,
    voices: usize,
    bend: f32,
    drive: f32,
    swell: f32,
    level: f32,
}
impl Set {
    pub fn read(&mut self, r: &mut Reader) {
        // Each step of a drawbar is 3 dB.
        self.bars = std::array::from_fn(|_| match r.raw() {
            x if x <= 0. => 0.,
            x => 10f32.xpowf((x - 8.) * 3. / 20.),
        });
        self.percussion = r.index();
        self.percussion_level = r.share();
        self.percussion_decay = r.frames().max(r.rate().of(480) as f32);
        self.click = r.share();
        self.click_off = r.share();
        let turns = [0., 0.8, 6.7][r.index().min(2)];
        self.turning.rate = turns / r.rate().f32();
        self.depth = if turns > 0. {
            r.share()
        } else {
            r.share() * 0.
        };
        self.vibrato = r.share();
        self.scanner.rate = r.raw() / r.rate().f32();
        self.chorus = r.share();
        self.env = Adsr::ms(r.raw(), 1., 1., r.raw(), r.rate());
        self.release = self.env.release;
        self.velocity = r.share();
        self.voices = r.index();
        self.bend = r.raw();
        self.drive = r.share();
        self.swell = r.share();
        self.level = r.gain();
    }
    pub fn rules(&self) -> Rules {
        Rules {
            mode: 0,
            voices: self.voices,
            glide: 0.,
            bend: self.bend,
            ..Rules::default()
        }
    }
}

#[derive(Clone)]
pub struct Sound {
    phase: [u32; BARS],
    /// The same pipes, bent the other way, for the chorus.
    second: [u32; BARS],
    steps: [[u32; BARS]; 2],
    /// Drawbar levels, zero for what lies above hearing.
    bars: [f32; BARS],
    percussion: u32,
    percussion_step: u32,
    /// Both as they were looked at last.
    base: ([[u32; BARS]; 2], u32),
    ping: Decay,
    struck: bool,
    noise: Noise,
    click: Decay,
    click_level: f32,
    env: Env,
    turning: Lfo,
    scanner: Lfo,
    velocity: f32,
    gain: [[f32; 2]; 2],
    frame: usize,
}
impl Voice for Sound {
    type Set = Set;
    fn new(set: &Set, p: &Program, s: &Start) -> Self {
        Self {
            phase: [0; BARS],
            second: [0; BARS],
            steps: [[0; BARS]; 2],
            bars: [0.; BARS],
            percussion: 0,
            percussion_step: 0,
            base: ([[0; BARS]; 2], 0),
            ping: Decay::new(set.percussion_decay),
            struck: s.alone && set.percussion > 0,
            noise: Noise::at(s.seed, p.rate),
            click: Decay::new(p.rate.of(400) as f32),
            click_level: set.click,
            env: Env::default(),
            // One speaker for all keys, so both follow the material.
            turning: Lfo::new(&set.turning, s.when(), 0),
            scanner: Lfo::new(&set.scanner, s.when(), 0),
            velocity: s.velocity,
            gain: [[0.; 2]; 2],
            frame: 0,
        }
    }
    fn release(&mut self, set: &Set, p: &Program) {
        self.env.release();
        self.click = Decay::new(p.rate.of(300) as f32);
        self.click_level = set.click_off;
    }
    fn skip(&mut self, set: &Set, _: &Program, frames: u64) {
        let n = frames as f32;
        self.env.skip(&set.env, n);
        self.turning.next(&set.turning, n);
        self.scanner.next(&set.scanner, n);
    }
    fn look(&mut self, set: &Set, p: &Program, m: &Mods) {
        let turn = self.turning.next(&set.turning, TICK as f32) * set.depth;
        let scan = self.scanner.next(&set.scanner, TICK as f32);
        let pitch = m.pitch - 12. + turn * 0.12;
        let bent = scan * (set.vibrato.max(set.chorus)) * 0.35;
        for (steps, side) in self.steps.iter_mut().zip([1., -1.]) {
            let root = increment(pitch + bent * side, p.rate);
            for ((step_, k), (bar, level)) in steps
                .iter_mut()
                .zip(HARMONICS)
                .zip(self.bars.iter_mut().zip(set.bars))
            {
                let share = root * k;
                *step_ = step(share);
                *bar = level * ((0.45 - share) * 20.).clamp(0., 1.);
            }
        }
        let harmonic = if set.percussion == 1 { 4. } else { 6. };
        self.percussion_step = step(increment(pitch, p.rate) * harmonic);
        self.base = (self.steps, self.percussion_step);
        let level = set.level
            * lerp(1., self.velocity, set.velocity)
            * (1. + m.pressure * set.swell)
            * (1. + 0.25 * m.timbre);
        let wide = turn * 0.35;
        let gain = [level * (1. - wide), level * (1. + wide)];
        self.gain = [if self.frame == 0 { gain } else { self.gain[1] }, gain];
        self.frame = 0;
        // Both are over long before a held key is let go.
        self.ping.rest();
        self.click.rest();
    }
    fn rush(&mut self, set: &Set, _: &Program, out: &mut [[f32; 2]], rush: Rushes) {
        let n = out.len();
        let mut mix = [0f32; TICK];
        let mix = &mut mix[..n];
        runs(rush.pitch, n, |part, by| {
            if let Some(by) = by {
                let factor = (by as f64 / 12.).xexp2();
                let faster = |x: u32| (x as f64 * factor) as u32;
                self.steps = self.base.0.map(|side| side.map(faster));
                self.percussion_step = faster(self.base.1);
            }
            self.pipes(set, &mut mix[part]);
        });
        let mut env = [0f32; TICK];
        self.env.fill(&set.env, &mut env[..n]);
        let [a, b] = self.gain;
        let drive = 1. + set.drive * 6.;
        for (i, (y, x)) in out.iter_mut().zip(mix).enumerate() {
            let click = self.noise.next(0.6) * self.click.next() * self.click_level;
            let x = *x * env[i] * 0.16 + click * 0.5;
            let x = if set.drive > 0. {
                soften(x * drive) / drive.sqrt()
            } else {
                x
            };
            let t = (self.frame + i) as f32 / TICK as f32;
            y[0] += x * lerp(a[0], b[0], t);
            y[1] += x * lerp(a[1], b[1], t);
        }
        self.frame += n;
    }
}
impl Sound {
    /// The drawbars and the percussion.
    fn pipes(&mut self, set: &Set, mix: &mut [f32]) {
        let sine = &tables().sine;
        for i in 0..BARS {
            let level = self.bars[i];
            let mut add = |phase: &mut u32, step: u32, level: f32| {
                if level > 0. {
                    for y in mix.iter_mut() {
                        *y += read(sine, *phase) * level;
                        *phase = phase.wrapping_add(step);
                    }
                }
            };
            add(&mut self.phase[i], self.steps[0][i], level);
            add(&mut self.second[i], self.steps[1][i], level * set.chorus);
        }
        if self.struck {
            for y in mix.iter_mut() {
                let level = self.ping.next() * set.percussion_level * 3.;
                *y += read(sine, self.percussion) * level;
                self.percussion = self.percussion.wrapping_add(self.percussion_step);
            }
        }
    }
}
