// SPDX-License-Identifier: GPL-3.0-or-later
//! Parts synth: one oscillator with a sub and noise, a filter and an
//! amplifier, each moved by an envelope. The way is fixed, but what stands at
//! each place of it is chosen, and does its work with the code of the patch
//! canvas. [`canvas`] turns the instrument into the patch that it is.
use super::{
    dsp::{hash, lerp, TICK},
    params::*,
    voices::{Mods, Rules, last, Sound as Voice, Start},
    Program,
};
use crate::session::rate::Rate;
use crate::audio::{
    modular::{
        part::{self, Buf, Cell, Ins, Rates, Recipe, Span, State, FRAMES, LINES},
        Kind as Module,
    },
    modulation::rush::Rushes,
};
use std::array::from_fn;

mod canvas;
pub mod draw;
mod unfold;
#[cfg(test)]
pub use canvas::convert;
#[cfg(test)]
pub use unfold::Unfolded;
pub use unfold::{unfold, STACKED};

/// What can stand at the place of the oscillator, by the setting's names.
pub const OSCILLATORS: [Module; 7] = [
    Module::Sine,
    Module::Triangle,
    Module::Saw,
    Module::Pulse,
    Module::Trio,
    Module::PhaseWarp,
    Module::Wavetable,
];
/// Those that came later. They have a setting of their own, as a curve of the
/// first one would otherwise choose something else than it did.
pub const LATER: [Module; 3] = [Module::Swarm, Module::Duo, Module::DrawnWave];
/// What `more.type` holds for the last of them.
pub const DRAWN: f32 = LATER.len() as f32;
/// Groups of settings that came with them.
pub const FURTHER: [&str; 3] = ["more", "cross", "levels"];
pub const FILTERS: [Module; 7] = [
    Module::Svf,
    Module::Ladder,
    Module::PoleMix,
    Module::WarmLadder,
    Module::SallenKey,
    Module::DriveSvf,
    Module::Peaks,
];
pub const ENVELOPES: [Module; 4] = [Module::Adsr, Module::Ahdsr, Module::Ad, Module::Pluck];

const LINEAR: Unit = Unit::Percent;
const fn p(id: &'static str, name: &'static str, min: f32, max: f32, default: f32) -> Param {
    Param {
        id,
        name,
        min,
        max,
        default,
        unit: LINEAR,
    }
}
const OSC: &[Param] = &[
    choice(
        "type",
        "Type",
        &[
            "Sine",
            "Triangle",
            "Saw",
            "Pulse",
            "Wave blend",
            "Warped sine",
            "Wavetable",
        ],
        2,
    ),
    semitones("tune", "Tune", 48., 0.),
    cents("fine", "Fine"),
    percent("level", "Level", 50.),
];
/// What only some of the types have.
const WAVE: &[Param] = &[
    p("width", "Width", 2., 98., 50.),
    percent("pulse", "Pulse level", 50.),
    percent("saw", "Saw level", 50.),
    percent("triangle", "Triangle level", 0.),
    percent("drift", "Drift", 10.),
    choice(
        "way",
        "Warp to",
        &["Saw", "Square", "Pulse", "Double", "Peak", "Stairs"],
        0,
    ),
    percent("warp", "Warp", 50.),
    choice("table", "Table", crate::audio::modular::TABLES, 0),
    percent("position", "Position", 0.),
    choice("blend", "Blend", part::BLENDS, 0),
];
/// Oscillators of the patch canvas that take the place of the chosen type.
const MORE: &[Param] = &[
    choice(
        "type",
        "Instead",
        &["Nothing", "Swarm", "Cross pair", "Drawn wave"],
        0,
    ),
    count("saws", "Saws", 9, 7),
    percent("detune", "Saws detune", 25.),
    percent("spread", "Saws spread", 70.),
];
const SHAPES: &[&str] = &["Sine", "Triangle", "Saw", "Pulse"];
const CROSS: &[Param] = &[
    choice("a_shape", "A shape", SHAPES, 0),
    choice("b_shape", "B shape", SHAPES, 0),
    semitones("offset", "B offset", 48., 0.),
    choice("sync", "Sync B to A", &["Off", "On"], 0),
    Param {
        unit: Unit::Octaves,
        ..p("bend", "A bends B", 0., 4., 0.)
    },
    percent("widen", "B widens A", 0.),
];
const LEVELS: &[Param] = &[
    percent("a_level", "A level", 50.),
    percent("b_level", "B level", 50.),
    percent("times", "A times B", 0.),
];
/// The type of oscillator that reads tables.
pub const TABLED: f32 = 6.;
const UNISON: &[Param] = &[
    count("voices", "Lines", LINES, 1),
    Param {
        unit: Unit::Cents,
        ..p("detune", "Detune", 0., 100., 20.)
    },
    percent("spread", "Spread", 60.),
];
const SUB: &[Param] = &[
    choice("shape", "Shape", &["Sine", "Triangle", "Square"], 0),
    choice("octave", "Octave", &["-1", "-2", "-3"], 0),
    percent("level", "Level", 0.),
];
const NOISE: &[Param] = &[
    choice(
        "colour",
        "Colour",
        &["White", "Pink", "Brown", "Blue", "Violet"],
        0,
    ),
    percent("level", "Level", 0.),
];
const FILTER: &[Param] = &[
    choice(
        "type",
        "Type",
        &[
            "Multi",
            "Ladder",
            "Pole mix",
            "Warm ladder",
            "Sallen-Key",
            "Driven multi",
            "Peaks",
        ],
        0,
    ),
    hertz("cutoff", "Cutoff", 20., 20_000., 6_000.),
    percent("resonance", "Resonance", 15.),
    Param {
        unit: Unit::Decibels,
        ..p("drive", "Drive", 0., 36., 0.)
    },
    percent("track", "Key track", 40.),
    octaves("envelope", "Envelope", 1.5),
];
const TONE: &[Param] = &[
    choice("pass", "Pass", &["Low", "Band", "High", "Notch"], 0),
    choice("slope", "Slope", &["12 dB", "24 dB"], 1),
    choice(
        "ladder",
        "Ladder mode",
        &["Low 24 dB", "Low 12 dB", "Band 12 dB", "High 24 dB"],
        0,
    ),
    choice(
        "poles",
        "Pole mode",
        &[
            "Low 6 dB",
            "Low 12 dB",
            "Low 18 dB",
            "Low 24 dB",
            "High 6 dB",
            "High 12 dB",
            "High 18 dB",
            "High 24 dB",
            "Band 6 dB",
            "Band 12 dB",
            "Low-band",
            "High-band",
            "Notch",
            "Notch-low",
            "Phase",
        ],
        3,
    ),
    choice(
        "model",
        "Model",
        &[
            "Low 12 dB",
            "Low 24 dB",
            "High 12 dB",
            "High 24 dB",
            "Band 6 dB",
            "Band 12 dB",
        ],
        0,
    ),
    choice("clips", crate::lang::twice::WAVE_CLIPS, &["Softly", "Hard", "One side"], 0),
    percent("warmth", "Warmth", 30.),
    choice("peaks", "Peaks from", &["Low-pass", "Band-pass"], 0),
    amount("bright", "Bright", 0.),
    choice("moves", "Peaks move", &["Slide", "Pull", "Both"], 0),
];
const FORM: &[Param] = &[
    choice("type", "Type", &["ADSR", "AHDSR", "AD", "Pluck"], 0),
    amount("rise", "Rise curve", 0.),
    amount("fall", "Fall curve", 40.),
    choice("repeat", "Repeat", &["Off", "On"], 0),
];
const fn shape(decay: f32, sustain: f32, release: f32, velocity: f32) -> [Param; 6] {
    [
        time("attack", "Attack", 10_000., 2.),
        time("hold", "Hold", 10_000., 20.),
        time("decay", "Decay", 20_000., decay),
        percent("sustain", "Sustain", sustain),
        time("release", "Release", 20_000., release),
        percent("velocity", "Velocity", velocity),
    ]
}
const SHAPER: &[Param] = &shape(500., 20., 300., 30.);
const AMP: &[Param] = &shape(300., 70., 200., 60.);
const TOUCH: &[Param] = &[
    octaves("pressure_cutoff", "Pressure", 1.),
    octaves("timbre_cutoff", "Timbre", 2.),
    amount("timbre_shape", "Timbre shape", 0.),
];
const OUT: &[Param] = &[decibels("level", "Output", -6.)];

pub const GROUPS: &[(&str, &str, &[Param])] = &[
    ("osc", "Oscillator", OSC),
    ("wave", "Wave", WAVE),
    ("unison", "Unison", UNISON),
    ("sub", "Sub", SUB),
    ("noise", "Noise", NOISE),
    ("filter", "Filter", FILTER),
    ("tone", "Filter character", TONE),
    ("filter_form", "Filter envelope type", FORM),
    ("filter_env", "Filter envelope", SHAPER),
    ("amp_form", "Amp envelope type", FORM),
    ("amp_env", "Amp envelope", AMP),
    ("voice", "Voices", VOICE),
    ("touch", "Expression", TOUCH),
    ("out", "Output", OUT),
    ("more", "Further oscillators", MORE),
    ("cross", "Cross pair", CROSS),
    ("levels", "Pair levels", LEVELS),
];
/// What plays at the place of the oscillator.
#[cfg(test)]
pub fn source(p: &super::Patch) -> Module {
    let at = |id: &str| p.get(id).unwrap_or(0.) as usize;
    match at("more.type").checked_sub(1) {
        Some(i) => LATER[i.min(LATER.len() - 1)],
        None => OSCILLATORS[at("osc.type").min(OSCILLATORS.len() - 1)],
    }
}
/// The input of an oscillator that changes its shape.
fn shaper(kind: Module) -> Option<usize> {
    match kind {
        // How far the saws are apart, and how much one bends the other.
        Module::Swarm | Module::Duo => Some(1),
        Module::DrawnWave => None,
        kind => (kind.info().ins.len() > 5).then_some(5),
    }
}

/// The settings that do something while a type is chosen, for the page. Others
/// keep what they are set to.
pub fn shows(p: &super::Patch, id: &str) -> bool {
    let (group, name) = id.split_once('.').unwrap_or((id, ""));
    let kind = |id: &str| p.get(id).unwrap_or(0.) as usize;
    let (osc, filter) = (kind("osc.type"), kind("filter.type"));
    let later = kind("more.type");
    let form = match group {
        "filter_form" | "filter_env" => kind("filter_form.type"),
        "amp_form" | "amp_env" => kind("amp_form.type"),
        _ => 0,
    };
    match (group, name) {
        ("more", "type") => true,
        ("more", _) => later == 1,
        ("cross" | "levels", _) => later == 2,
        ("osc", "type") => later == 0,
        ("wave" | "unison", _) if later != 0 => false,
        ("touch", "timbre_shape") => later != 3,
        ("wave", "width") => matches!(osc, 3 | 4),
        ("wave", "way" | "warp") => osc == 5,
        ("wave", "table" | "position" | "blend") => osc == 6,
        ("wave", _) => osc == 4,
        ("filter", "drive") => filter != 0,
        ("tone", "pass") => matches!(filter, 0 | 5),
        ("tone", "slope") => filter == 0,
        ("tone", "ladder") => filter == 1,
        ("tone", "poles") => filter == 2,
        ("tone", "warmth") => filter == 3,
        ("tone", "model" | "clips") => filter == 4,
        ("tone", _) => filter == 6,
        ("filter_env" | "amp_env", "attack") => form != 3,
        ("filter_env" | "amp_env", "hold") => form == 1,
        ("filter_env" | "amp_env", "sustain") => form < 2,
        ("filter_env" | "amp_env", "release") => form != 2,
        ("filter_form" | "amp_form", "rise") => form == 1,
        ("filter_form" | "amp_form", "fall") => form != 3,
        ("filter_form" | "amp_form", "repeat") => form == 2,
        _ => true,
    }
}

/// An envelope, and how much velocity matters to it.
#[derive(Clone, Copy, Default)]
struct Form {
    recipe: Recipe,
    velocity: f32,
}
impl Form {
    fn read(r: &mut Reader) -> Self {
        let rate = r.rate();
        let kind = ENVELOPES[r.index().min(ENVELOPES.len() - 1)];
        let (rise, fall, repeat) = (r.share(), r.share(), r.raw());
        let [attack, hold, decay] = [r.raw(), r.raw(), r.raw()];
        let (sustain, release) = (r.share(), r.raw());
        let recipe = match kind {
            Module::Adsr => Recipe::new(kind, &[attack, decay, sustain, release, fall], rate),
            Module::Ahdsr => {
                let all = [attack, hold, decay, sustain, release, rise, fall];
                Recipe::new(kind, &all, rate)
            }
            Module::Ad => Recipe::new(kind, &[attack, decay, fall, repeat], rate),
            _ => Recipe::new(kind, &[decay, release], rate),
        };
        Self {
            recipe,
            velocity: r.share(),
        }
    }
    /// Frames until it has closed after the key is up, at most.
    fn tail(&self) -> u64 {
        let at = |i| self.recipe.frames(i).round().max(1.) as u64;
        match self.recipe.kind {
            Module::Adsr => at(3),
            Module::Ahdsr => at(4),
            Module::Ad => at(0) + at(1),
            _ => at(1),
        }
    }
}

#[derive(Clone, Default)]
pub struct Set {
    osc: Recipe,
    sub: Recipe,
    noise: Recipe,
    filter: Recipe,
    /// Which output of the filter is heard, for one that has several.
    pass: usize,
    track: f32,
    envelope: f32,
    shaper: Form,
    amp: Form,
    pub rules: Rules,
    /// How much of the way to a new pitch is done on each frame.
    slide: f32,
    pressure: f32,
    timbre: f32,
    timbre_shape: f32,
    level: f32,
}
impl Set {
    pub fn read(&mut self, r: &mut Reader) {
        let rate = r.rate();
        let kind = OSCILLATORS[r.index().min(OSCILLATORS.len() - 1)];
        let (tune, fine, level) = (r.raw(), r.raw(), r.share());
        let width = r.share();
        let blend = [r.share(), r.share(), r.share(), r.share()];
        let (way, warp) = (r.raw(), r.share());
        let (table, position, how) = (r.raw(), r.share(), r.raw());
        let unison = [r.raw(), r.share(), r.share()];
        let mut all = [0.; part::SETTINGS];
        let own: &[f32] = match kind {
            Module::Pulse => &[width],
            Module::Trio => &[width, blend[0], blend[1], blend[2], blend[3]],
            Module::PhaseWarp => &[way, warp],
            Module::Wavetable => &[table, position],
            _ => &[],
        };
        all[..3].copy_from_slice(&[tune, fine, level]);
        all[4..][..own.len()].copy_from_slice(own);
        all[4 + own.len()..][..3].copy_from_slice(&unison);
        // Behind the unison, as it came later.
        all[7 + own.len()] = how;
        self.osc = Recipe::new(kind, &all[..8 + own.len()], rate);
        self.sub = Recipe::new(Module::Sub, &[r.raw(), r.raw() + 1., r.share()], rate);
        self.noise = Recipe::new(Module::Colour, &[r.raw(), r.share(), 1.], rate);
        let kind = FILTERS[r.index().min(FILTERS.len() - 1)];
        let (cutoff, resonance, drive) = (r.raw(), r.share(), r.raw());
        (self.track, self.envelope) = (r.share(), r.raw());
        let (pass, slope, ladder, poles) = (r.index(), r.raw(), r.raw(), r.raw());
        let (model, clips, warmth) = (r.raw(), r.raw(), r.share());
        let (peaks, bright, moves) = (r.raw(), r.share(), r.raw());
        let first = [cutoff, resonance, drive];
        self.filter = match kind {
            Module::Svf => Recipe::new(kind, &[cutoff, resonance, slope], rate),
            Module::DriveSvf => Recipe::new(kind, &first, rate),
            Module::Ladder => Recipe::new(kind, &[cutoff, resonance, drive, ladder], rate),
            Module::PoleMix => Recipe::new(kind, &[cutoff, resonance, drive, poles], rate),
            Module::WarmLadder => Recipe::new(kind, &[cutoff, resonance, drive, warmth], rate),
            Module::SallenKey => Recipe::new(kind, &[cutoff, resonance, drive, model, clips], rate),
            _ => Recipe::new(kind, &[cutoff, resonance, drive, peaks, bright, moves], rate),
        };
        self.pass = if matches!(kind, Module::Svf | Module::DriveSvf) {
            pass
        } else {
            0
        };
        self.shaper = Form::read(r);
        self.amp = Form::read(r);
        self.rules = r.rules();
        self.slide = part::slide(self.rules.glide * 1000. / rate.f32(), rate);
        (self.pressure, self.timbre) = (r.raw(), r.raw());
        self.timbre_shape = r.share();
        self.level = part::amp(r.raw());
        let later = r.index();
        let swarm = [r.raw(), r.share(), r.share()];
        let pair = [r.raw(), r.raw(), r.raw(), r.raw(), r.raw()];
        let pair = pair.into_iter().chain([r.share(), r.share(), r.share(), r.share()]);
        if let Some(i) = later.checked_sub(1) {
            let kind = LATER[i.min(LATER.len() - 1)];
            let mut all = [0.; part::SETTINGS];
            all[..3].copy_from_slice(&[tune, fine, level]);
            let count = match kind {
                Module::Swarm => {
                    all[4..7].copy_from_slice(&swarm);
                    7
                }
                Module::Duo => {
                    all[4..].iter_mut().zip(pair).for_each(|(to, v)| *to = v);
                    13
                }
                // Its points lie beside the settings.
                _ => 4,
            };
            self.osc = Recipe::new(kind, &all[..count], rate);
        }
    }
    /// Frames a note rings after its key. The last ones are faded, so there
    /// have to be some behind the end of the envelope.
    pub fn tail(&self) -> u64 {
        self.amp.tail() + last(self.amp.recipe.rate) + 2
    }
    fn lines(&self) -> usize {
        let at = self.osc.kind.choir();
        at.map_or(1, |at| self.osc.values[at] as usize)
    }
}
/// Make everything that playing reads.
pub fn prepare() {
    OSCILLATORS.into_iter().for_each(part::prepare);
    LATER.into_iter().for_each(part::prepare);
    part::prepare(Module::Sub);
}

/// One module of a voice, and what it was when it was looked at last.
#[derive(Clone)]
struct Place {
    kind: Module,
    cell: Cell,
}
impl Place {
    fn new(r: &Recipe) -> Self {
        Self {
            kind: r.kind,
            cell: Cell::NEW,
        }
    }
    /// Another module takes over. An oscillator goes on from its phase, and an
    /// envelope from its level.
    fn turn(&mut self, r: &Recipe) -> bool {
        let new = self.kind != r.kind;
        if new {
            (self.kind, self.cell) = (r.kind, self.cell.successor());
        }
        new
    }
}
#[derive(Clone)]
pub struct Sound {
    seed: u64,
    at: u64,
    /// Octaves from middle C: where the glide is, and where it goes.
    pitch: f32,
    target: f32,
    /// What bends add to it.
    bend: f32,
    gate: bool,
    /// The gate closes for a frame, so that the envelopes start over.
    again: bool,
    velocity: f32,
    osc: Place,
    lines: [Cell; LINES - 1],
    fast: [Rates; LINES * 2],
    sub: Cell,
    noise: Cell,
    filter: Place,
    around: [Rates; 2],
    shaper: Place,
    amp: Place,
    /// Octaves that are added to the cutoff, and what is added to the shape.
    cutoff: f32,
    shape: f32,
    /// Level at both ends of a tick.
    level: [f32; 2],
    frame: usize,
}
fn octave(key: f32) -> f32 {
    (key - 60.) / 12.
}
impl Voice for Sound {
    type Set = Set;
    fn new(set: &Set, _: &Program, s: &Start) -> Self {
        let rates = part::rates();
        Self {
            seed: (hash(s.seed, 0x9A27) as u64) << 8,
            at: 0,
            pitch: octave(s.from),
            target: octave(s.key as f32),
            bend: 0.,
            gate: true,
            again: false,
            velocity: s.velocity,
            osc: Place::new(&set.osc),
            lines: [Cell::NEW; LINES - 1],
            fast: from_fn(|_| rates.clone()),
            sub: Cell::NEW,
            noise: Cell::NEW,
            filter: Place::new(&set.filter),
            around: [rates.clone(), rates],
            shaper: Place::new(&set.shaper.recipe),
            amp: Place::new(&set.amp.recipe),
            cutoff: 0.,
            shape: 0.,
            level: [0.; 2],
            frame: 0,
        }
    }
    fn strike(&mut self, velocity: f32) {
        self.velocity = velocity;
        self.again = self.gate;
        self.gate = true;
    }
    fn slide(&mut self, key: f32, jump: bool) {
        self.target = octave(key);
        if jump {
            self.pitch = self.target;
        }
    }
    fn release(&mut self, _: &Set, _: &Program) {
        self.gate = false;
    }
    fn skip(&mut self, set: &Set, _: &Program, frames: u64) {
        let mut left = frames;
        while left > 0 {
            let n = left.min(FRAMES as u64) as usize;
            self.envelopes(set, n);
            self.at += n as u64;
            left -= n as u64;
        }
        self.pitch = self.target;
    }
    fn look(&mut self, set: &Set, _: &Program, m: &Mods) {
        // The glide is this voice's own business.
        self.bend = (m.pitch - m.key as f32) / 12.;
        self.cutoff = m.pressure * set.pressure + m.timbre * set.timbre;
        self.shape = m.timbre * set.timbre_shape;
        self.level[0] = self.level[1];
        self.level[1] = set.level;
        if self.frame == 0 {
            self.level[0] = set.level;
        }
        self.frame = 0;
        if self.osc.turn(&set.osc) {
            self.fast.iter_mut().for_each(Rates::reset);
        }
        if self.filter.turn(&set.filter) {
            self.around.iter_mut().for_each(Rates::reset);
        }
        self.shaper.turn(&set.shaper.recipe);
        self.amp.turn(&set.amp.recipe);
    }
    fn rush(&mut self, set: &Set, p: &Program, out: &mut [[f32; 2]], rush: Rushes) {
        let n = out.len();
        let lines = set.lines();
        let mut x: Ins = part::SILENT;
        let mut pitch = [0.; FRAMES];
        for y in &mut pitch[..n] {
            if self.pitch != self.target {
                part::glide(&mut self.pitch, self.target, set.slide);
            }
            *y = self.pitch + self.bend;
        }
        if let Some(by) = rush.pitch {
            for (y, by) in pitch.iter_mut().zip(by) {
                *y += by / 12.;
            }
        }
        let span = Span {
            at: self.at,
            frames: n,
            on: 0,
            used: 1,
            sides: if lines > 1 || set.osc.kind == Module::Swarm { 2 } else { 1 },
            seed: self.seed,
        };
        // The sources, in the order in which a patch adds them up.
        x[0][0] = pitch;
        x[4] = [[1.; FRAMES]; 2];
        if set.osc.kind == Module::Swarm {
            x[2] = x[4];
        }
        let mut shaped = 0;
        if let Some(i) = shaper(set.osc.kind).filter(|_| self.shape != 0.) {
            x[i] = [[self.shape; FRAMES]; 2];
            shaped = 1 << i;
        }
        let table = set.osc.kind == Module::Wavetable;
        if let Some(by) = rush.position[0].filter(|_| table) {
            for side in &mut x[5] {
                for (y, by) in side.iter_mut().zip(by) {
                    *y += by;
                }
            }
            shaped = 1 << 5;
        }
        let mut sum = [[0.; FRAMES]; 2];
        let state = State {
            cell: &mut self.osc.cell,
            more: &mut self.lines,
            fast: &mut self.fast,
            table: p.tables[0].as_deref(),
            drawn: p.drawn.as_deref().unwrap_or(&[]),
        };
        let on = shaped;
        part::play(&set.osc, state, Span { on, ..span }, &x, &mut sum);
        let mut add = |own: &[Buf; 2]| {
            for (y, x) in sum.iter_mut().zip(own).take(span.sides) {
                for (y, x) in y[..n].iter_mut().zip(&x[..n]) {
                    *y += x;
                }
            }
        };
        if set.sub.values[2] > 0. {
            x[1] = x[4];
            let mut own = [[0.; FRAMES]; 2];
            part::play(&set.sub, alone(&mut self.sub), span, &x, &mut own);
            add(&own);
        }
        if set.noise.values[1] > 0. {
            x[0] = x[4];
            let mut own = [[0.; FRAMES]; 2];
            let seed = self.seed | 1;
            let sides = 1;
            let span = Span {
                seed,
                sides,
                ..span
            };
            part::play(&set.noise, alone(&mut self.noise), span, &x, &mut own);
            own[1] = own[0];
            add(&own);
        }
        let [shaper, amp] = self.envelopes(set, n);
        let mut x: Ins = part::SILENT;
        x[0] = sum;
        let open = soften(set.shaper.velocity, self.velocity);
        for i in 0..n {
            let mut octaves = shaper[i] * open * set.envelope;
            octaves += pitch[i] * set.track;
            x[1][0][i] = octaves + self.cutoff;
        }
        if let Some(by) = rush.cutoff {
            for (y, by) in x[1][0].iter_mut().zip(by) {
                *y += by;
            }
        }
        let state = State {
            cell: &mut self.filter.cell,
            more: &mut [],
            fast: &mut self.around,
            table: None,
            drawn: &[],
        };
        let filter = Span {
            on: 0b11,
            used: 1 << set.pass,
            ..span
        };
        let mut all = [[0.; FRAMES]; 8];
        part::play(&set.filter, state, filter, &x, &mut all);
        let passed = &all[set.pass * 2..][..2];
        let gain = soften(set.amp.velocity, self.velocity);
        let [a, b] = self.level;
        for (i, y) in out.iter_mut().enumerate() {
            let level = lerp(a, b, (self.frame + i) as f32 / TICK as f32);
            let of = |side: usize| passed[side][i] * amp[i] * gain * level;
            let left = of(0);
            *y = [left, if span.sides > 1 { of(1) } else { left }];
        }
        self.frame += n;
        self.at += n as u64;
    }
}
/// A level that velocity takes part of.
fn soften(amount: f32, velocity: f32) -> f32 {
    1. - amount + amount * velocity
}
fn alone(cell: &mut Cell) -> State<'_> {
    State {
        cell,
        more: &mut [],
        fast: &mut [],
        table: None,
        drawn: &[],
    }
}
impl Sound {
    /// Both envelopes for the next frames, of the filter and of the level.
    fn envelopes(&mut self, set: &Set, n: usize) -> [Buf; 2] {
        let mut x: Ins = part::SILENT;
        x[0][0] = [f32::from(u8::from(self.gate)); FRAMES];
        if std::mem::take(&mut self.again) {
            x[0][0][0] = 0.;
        }
        x[1] = [[1.; FRAMES]; 2];
        let span = Span {
            at: self.at,
            frames: n,
            on: 0,
            used: 1,
            sides: 1,
            seed: self.seed,
        };
        let forms = [
            (&set.shaper.recipe, &mut self.shaper.cell),
            (&set.amp.recipe, &mut self.amp.cell),
        ];
        forms.map(|(recipe, cell)| {
            let mut out = [[0.; FRAMES]; 4];
            part::play(recipe, alone(cell), span, &x, &mut out);
            out[0]
        })
    }
}

#[cfg(test)]
mod further_tests;
#[cfg(test)]
mod tests;
