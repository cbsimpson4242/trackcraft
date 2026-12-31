// SPDX-License-Identifier: GPL-3.0-or-later
//! One drum voice as an instrument of its own, on every key.
use super::{
    dsp::{lerp, Adsr, Env, Filter, TICK},
    params::*,
    percussion::{self, Hit, Strike},
    voices::{Layer, Mods, Rules, Sound as Voice, Start, LAYERS},
    Program,
};
use crate::session::rate::Rate;
use crate::audio::exact::Exact;
use crate::audio::modulation::rush::Rushes;

const HIT: &[Param] = &[
    choice("model", "Sound", percussion::ALONE, 0),
    semitones("tune", "Tune", 36., 0.),
    cents("fine", "Fine"),
    time("decay", "Decay", 10_000., 420.),
    percent("track", "Key track", 0.),
    percent("accent", "Accent", 30.),
    choice("later", "Further sound", percussion::LATER, 0),
    choice("latest", "Latest sound", percussion::LATEST, 0),
];
/// They have the names that the sound gives them.
const KNOBS: &[Param] = &[
    percent("a", "Knob 1", 55.),
    percent("b", "Knob 2", 35.),
    percent("c", "Knob 3", 30.),
    percent("d", "Knob 4", 15.),
    percent("e", "Knob 5", 10.),
    percent("f", "Knob 6", 10.),
];
const TONE: &[Param] = &[
    choice("mode", "Type", super::dsp::FILTERS, 0),
    hertz("cutoff", "Cutoff", 20., 20_000., 20_000.),
    percent("resonance", "Resonance", 0.),
    percent("drive", "Drive", 0.),
    percent("track", "Key track", 0.),
    octaves("envelope", "Envelope", 0.),
];
const OUT: &[Param] = &[
    decibels("level", "Output", 0.),
    amount("pan", "Pan", 0.),
    percent("velocity", "Velocity", 80.),
];
pub const GROUPS: &[(&str, &str, &[Param])] = &[
    ("hit", "Drum", HIT),
    ("knob", "Character", KNOBS),
    ("filter", "Filter", TONE),
    ("filter_env", "Filter envelope", SHAPER),
    ("out", "Level", OUT),
    ("voice", "Voices", VOICE),
];
/// Key that plays a drum at its own pitch, when it follows the keys.
const MIDDLE: f32 = 60.;

#[derive(Clone, Default)]
pub struct Set {
    strike: Strike,
    tune: f32,
    track: f32,
    accent: f32,
    tone: Tone,
    shaper: (Adsr, f32),
    gain: [f32; 2],
    velocity: f32,
    pub rules: Rules,
    rate: Rate,
}
impl Set {
    pub fn read(&mut self, r: &mut Reader) {
        self.rate = r.rate();
        self.strike.model = r.index() + 1;
        self.tune = r.raw() + r.share();
        self.strike.decay = r.raw();
        self.track = r.share();
        self.accent = r.share();
        let early = self.strike.model;
        self.strike.model = percussion::chosen(early, r.index(), r.index());
        self.strike.knobs = std::array::from_fn(|_| r.share());
        self.tone = r.tone();
        self.shaper = r.envelope();
        let (gain, pan) = (r.gain(), r.share());
        self.gain = [gain * (1. - pan.max(0.)), gain * (1. + pan.min(0.))];
        self.velocity = r.share();
        self.rules = r.rules();
    }
    pub fn layers(&self, out: &mut [Layer; LAYERS]) -> usize {
        out[0] = Layer {
            once: true,
            most: self.strike.length(self.rate),
            ..Layer::default()
        };
        1
    }
    pub fn tail(&self) -> u64 {
        self.strike.length(self.rate)
    }
}
/// How much of the accent a hit gets: all of it at full velocity, and none
/// below three quarters of that.
pub fn punch(velocity: f32, accent: f32) -> f32 {
    let x = ((velocity - 0.75) / 0.25).clamp(0., 1.);
    x * x * accent
}
/// What an accent does: louder by up to 5 dB, and brighter by an octave.
pub fn stress(punch: f32) -> (f32, f32) {
    (1. + 0.8 * punch, punch)
}

#[derive(Clone)]
pub struct Sound {
    hit: Hit,
    shaper: Env,
    filter: Filter,
    /// Cutoff as it was looked at last.
    base: f32,
    velocity: f32,
    punch: f32,
    /// Of both channels, at both ends of this tick.
    gain: [[f32; 2]; 2],
    begun: bool,
    frame: usize,
}
impl Voice for Sound {
    type Set = Set;
    fn new(set: &Set, p: &Program, s: &Start) -> Self {
        Self {
            hit: Hit::new(&set.strike, s.seed, p.rate),
            shaper: Env::default(),
            filter: Filter::new(p.rate),
            base: 0.,
            velocity: s.velocity,
            punch: punch(s.velocity, set.accent),
            gain: [[0.; 2]; 2],
            begun: false,
            frame: 0,
        }
    }
    fn look(&mut self, set: &Set, _: &Program, m: &Mods) {
        let mut waste = [0f32; TICK];
        // Bends count in full, and the key itself as far as it is followed.
        let bend = m.pitch - m.key as f32;
        let pitch = set.tune + bend + (m.key as f32 - MIDDLE) * set.track;
        let bright = m.timbre * 2. + stress(self.punch).1;
        self.hit.look(&set.strike, pitch, bright);
        let env = self.shaper.level() * lerp(1., self.velocity, set.shaper.1);
        self.shaper.fill(&set.shaper.0, &mut waste);
        let t = &set.tone;
        let octaves = env * t.envelope + (m.pitch - MIDDLE) / 12. * t.track;
        let cutoff = (t.cutoff * octaves.xexp2()).clamp(16., 20_000.);
        self.filter.tune(t.mode, cutoff, t.resonance, t.drive);
        self.base = cutoff;
        let level = lerp(1., self.velocity, set.velocity) * stress(self.punch).0;
        let gain = set.gain.map(|g| g * level * (1. + m.pressure));
        let was = if self.begun { self.gain[1] } else { gain };
        (self.gain, self.begun) = ([was, gain], true);
        self.frame = 0;
    }
    fn rush(&mut self, set: &Set, _: &Program, out: &mut [[f32; 2]], rush: Rushes) {
        self.hit.rush(&set.strike, rush.pitch, out);
        let aim = (set.tone.mode, self.base, set.tone.resonance);
        self.filter.rush(aim, rush.cutoff, out);
        let [a, b] = self.gain;
        for (i, y) in out.iter_mut().enumerate() {
            let t = (self.frame + i) as f32 / TICK as f32;
            *y = [0, 1].map(|c| y[c] * lerp(a[c], b[c], t));
        }
        self.frame += out.len();
    }
}
