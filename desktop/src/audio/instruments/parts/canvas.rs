// SPDX-License-Identifier: GPL-3.0-or-later
//! The parts synth as the patch that it is.
use super::*;
use crate::audio::{
    instruments::{Kind, Patch},
    curves::places,
    modular::{self, Cable, Node, MAX_VOICES as MOST},
};
use anyhow::Result;

/// A setting of the instrument on the canvas.
#[derive(Clone, Debug, PartialEq)]
pub struct Heir {
    pub id: String,
    pub node: u16,
    pub kind: Module,
    pub param: u8,
    /// From one unit to the other.
    factor: f32,
    more: f32,
}
impl Heir {
    /// Where the module's setting is while that of the instrument is at a place
    /// in its range.
    pub fn norm(&self, norm: f32) -> f32 {
        let from = Kind::Parts.layout();
        let Some(i) = from.find(&self.id) else {
            return norm;
        };
        let to = &self.kind.info().params[self.param as usize];
        to.norm(from.param(i).plain(norm) * self.factor + self.more)
    }
    /// How much of the range of one is all of the other's, where both are even.
    pub fn share(&self) -> f32 {
        self.norm(1.) - self.norm(0.)
    }
}
#[derive(Clone, Debug)]
pub struct Converted {
    pub patch: modular::Patch,
    pub heirs: Vec<Heir>,
    /// Fewer voices than the instrument had, as a patch cannot have more.
    pub fewer: bool,
}
impl Converted {
}

struct Bench {
    patch: modular::Patch,
    heirs: Vec<Heir>,
}
impl Bench {
    fn node(&mut self, r: Recipe, name: &str) -> u16 {
        let id = self.patch.nodes.len() as u16 + 1;
        let specs = r.kind.info().params;
        let mut node = Node::new(r.kind);
        (node.id, node.name) = (id, name.into());
        for ((to, v), s) in node.params.iter_mut().zip(r.values()).zip(specs) {
            *to = if s.whole() { v.round() } else { *v };
        }
        self.patch.nodes.push(node);
        id
    }
    fn wire(&mut self, from: (u16, u8), to: (u16, u8), amount: f32) {
        self.patch.cables.push(Cable {
            from: from.0,
            output: from.1,
            to: to.0,
            input: to.1,
            amount,
        });
    }
    fn heir(&mut self, id: impl Into<String>, node: u16, param: usize, factor: f32, more: f32) {
        self.heirs.push(Heir {
            id: id.into(),
            node,
            kind: self.patch.nodes[node as usize - 1].kind,
            param: param as u8,
            factor,
            more,
        });
    }
    /// An envelope of the filter or of the level.
    fn envelope(&mut self, group: &str, form: &Form, name: &str) -> u16 {
        let node = self.node(form.recipe, name);
        let names: &[&str] = match form.recipe.kind {
            Module::Adsr => &["attack", "decay", "sustain", "release", "fall"],
            Module::Ahdsr => &[
                "attack", "hold", "decay", "sustain", "release", "rise", "fall",
            ],
            Module::Ad => &["attack", "decay", "fall", "repeat"],
            _ => &["decay", "release"],
        };
        for (i, name) in names.iter().enumerate() {
            let part = match *name {
                "rise" | "fall" | "repeat" => "form",
                _ => "env",
            };
            let factor = match *name {
                "sustain" | "rise" | "fall" => 0.01,
                _ => 1.,
            };
            self.heir(format!("{group}_{part}.{name}"), node, i, factor, 0.);
        }
        node
    }
    fn velocity(&mut self, group: &str, form: &Form, name: &str) -> u16 {
        let soften = Recipe::new(Module::VeloGain, &[form.velocity, 0.], Rate::FILE);
        let node = self.node(soften, name);
        self.heir(format!("{group}_env.velocity"), node, 0, 0.01, 0.);
        node
    }
}

/// Wire the instrument up on the canvas. `moved` tells which settings something
/// moves, so that their modules are there even while they do nothing.
pub fn convert(p: &Patch, moved: impl Fn(&str) -> bool) -> Result<Converted> {
    ensure!(
        p.kind == Kind::Parts,
        "Only the {what} can become a patch",
        what = Kind::Parts.name()
    );
    let mut set = Set::default();
    set.read(&mut Reader::new(p.values(), 120., Rate::FILE));
    let get = |id: &str| p.get(id).unwrap_or(0.);
    let voices = set.rules.voices.clamp(1, MOST as usize);
    let mut b = Bench {
        patch: modular::Patch {
            enabled: true,
            voices: if set.rules.mode == 0 { voices as u8 } else { 1 },
            legato: set.rules.mode == 2,
            glide_ms: get("voice.glide"),
            ..Default::default()
        },
        heirs: vec![],
    };
    let plain = |kind: Module| Recipe::new(kind, &[], Rate::FILE);
    let note = b.node(plain(Module::Note), "");
    let feel = b.node(plain(Module::Expression), "");

    // Sources. Tuning on a module goes in whole cents, and what is left over
    // comes in by a cable.
    let mut osc = set.osc;
    let cents = osc.values[0] * 100. + osc.values[1];
    let tune = (cents / 100.).round().clamp(-48., 48.);
    let fine = (cents - tune * 100.).round().clamp(-100., 100.);
    let rest = cents - tune * 100. - fine;
    if osc.values[0].fract() != 0. || osc.values[1].fract() != 0. {
        (osc.values[0], osc.values[1]) = (tune, fine);
    }
    let source = b.node(osc, "Oscillator");
    if osc.kind == Module::Wavetable {
        b.patch.nodes[source as usize - 1].waves = p.waves[0].clone();
    }
    if osc.kind == Module::DrawnWave {
        let node = &mut b.patch.nodes[source as usize - 1];
        if let Some(d) = &p.drawn {
            places::to_node(node, d)?;
        }
    }
    let pitch = |b: &mut Bench, to: u16| {
        b.wire((note, 0), (to, 0), 1.);
        b.wire((feel, 0), (to, 0), 1.);
    };
    pitch(&mut b, source);
    if rest.abs() > 1e-3 {
        let off = b.node(Recipe::new(Module::Constant, &[rest], Rate::FILE), "Rest of the tuning");
        b.wire((off, 0), (source, 0), 1. / 1200.);
    }
    for (i, (id, factor)) in [("osc.tune", 1.), ("osc.fine", 1.), ("osc.level", 0.01)]
        .into_iter()
        .enumerate()
    {
        b.heir(id, source, i, factor, 0.);
    }
    let own: &[(&str, f32)] = match osc.kind {
        Module::Pulse => &[("width", 0.01)],
        Module::Trio => &[
            ("width", 0.01),
            ("pulse", 0.01),
            ("saw", 0.01),
            ("triangle", 0.01),
            ("drift", 0.01),
        ],
        Module::PhaseWarp => &[("way", 1.), ("warp", 0.01)],
        Module::Wavetable => &[("table", 1.), ("position", 0.01)],
        Module::Swarm => &[("saws", 1.), ("detune", 0.01), ("spread", 0.01)],
        Module::Duo => &[
            ("a_shape", 1.),
            ("b_shape", 1.),
            ("offset", 1.),
            ("sync", 1.),
            ("bend", 1.),
            ("widen", 0.01),
            ("a_level", 0.01),
            ("b_level", 0.01),
            ("times", 0.01),
        ],
        _ => &[],
    };
    for (i, (name, factor)) in own.iter().enumerate() {
        let group = match osc.kind {
            Module::Swarm => "more",
            Module::Duo if i < 6 => "cross",
            Module::Duo => "levels",
            _ => "wave",
        };
        b.heir(format!("{group}.{name}"), source, 4 + i, *factor, 0.);
    }
    let unison = osc.kind.choir().unwrap_or(4);
    if osc.kind.choir().is_some() {
        b.heir("unison.voices", source, unison, 1., 0.);
        b.heir("unison.detune", source, unison + 1, 0.01, 0.);
        b.heir("unison.spread", source, unison + 2, 0.01, 0.);
    }
    if osc.kind == Module::Wavetable {
        b.heir("wave.blend", source, unison + 3, 1., 0.);
    }
    let shaped = shaper(osc.kind);
    if let Some(shaped) = shaped.filter(|_| set.timbre_shape != 0. || moved("touch.timbre_shape")) {
        let by = Recipe::new(Module::Attenuverter, &[set.timbre_shape * 2.], Rate::FILE);
        let by = b.node(by, "Timbre to shape");
        b.wire((feel, 2), (by, 0), 0.5);
        b.wire((by, 0), (source, shaped as u8), 1.);
        b.heir("touch.timbre_shape", by, 0, 0.02, 0.);
    }
    let filter = b.node(set.filter, "Filter");
    b.wire((source, 0), (filter, 0), 1.);
    if set.sub.values[2] > 0. || moved("sub.level") {
        let sub = b.node(set.sub, "Sub");
        pitch(&mut b, sub);
        b.wire((sub, 0), (filter, 0), 1.);
        b.heir("sub.shape", sub, 0, 1., 0.);
        b.heir("sub.octave", sub, 1, 1., 1.);
        b.heir("sub.level", sub, 2, 0.01, 0.);
    }
    if set.noise.values[1] > 0. || moved("noise.level") {
        let noise = b.node(set.noise, "Noise");
        b.wire((noise, 0), (filter, 0), 1.);
        b.heir("noise.colour", noise, 0, 1., 0.);
        b.heir("noise.level", noise, 1, 0.01, 0.);
    }

    // What moves the cutoff, in the order in which the instrument adds it up.
    let shaper = b.envelope("filter", &set.shaper, "Filter envelope");
    let soft = b.velocity("filter", &set.shaper, "Velocity to filter");
    b.wire((shaper, 0), (soft, 0), 1.);
    let mut octaves = |name: &str, id: &str, from: &[(u16, u8)], amount: f32, factor: f32| {
        // The knob of this module has a range of two either way.
        let by = b.node(Recipe::new(Module::Attenuverter, &[amount / factor], Rate::FILE), name);
        for f in from {
            b.wire(*f, (by, 0), factor);
        }
        b.wire((by, 0), (filter, 1), 1.);
        let unit = if id == "filter.track" { 0.01 } else { 1. };
        b.heir(id, by, 0, unit / factor, 0.);
    };
    let env = "filter.envelope";
    octaves("Envelope to cutoff", env, &[(soft, 0)], set.envelope, 4.);
    if set.track != 0. || moved("filter.track") {
        let from = [(note, 0), (feel, 0)];
        octaves("Keys to cutoff", "filter.track", &from, set.track, 1.);
    }
    if set.pressure != 0. || moved("touch.pressure_cutoff") {
        let id = "touch.pressure_cutoff";
        octaves("Pressure to cutoff", id, &[(feel, 5)], set.pressure, 4.);
    }
    if set.timbre != 0. || moved("touch.timbre_cutoff") {
        let id = "touch.timbre_cutoff";
        octaves("Timbre to cutoff", id, &[(feel, 2)], set.timbre, 4.);
    }
    let own: &[(&str, f32)] = match set.filter.kind {
        Module::Svf => &[("slope", 1.)],
        Module::Ladder => &[("drive", 1.), ("ladder", 1.)],
        Module::PoleMix => &[("drive", 1.), ("poles", 1.)],
        Module::WarmLadder => &[("drive", 1.), ("warmth", 0.01)],
        Module::SallenKey => &[("drive", 1.), ("model", 1.), ("clips", 1.)],
        Module::DriveSvf => &[("drive", 1.)],
        _ => &[
            ("drive", 1.),
            ("peaks", 1.),
            ("bright", 0.01),
            ("moves", 1.),
        ],
    };
    b.heir("filter.cutoff", filter, 0, 1., 0.);
    b.heir("filter.resonance", filter, 1, 0.01, 0.);
    for (i, (name, factor)) in own.iter().enumerate() {
        let group = if *name == "drive" { "filter" } else { "tone" };
        b.heir(format!("{group}.{name}"), filter, 2 + i, *factor, 0.);
    }

    let amp = b.envelope("amp", &set.amp, "Amp envelope");
    // A voice of the instrument is over once its level has closed.
    b.patch.closes = Some(amp);
    let vca = b.node(plain(Module::Vca), "Amplifier");
    b.wire((filter, set.pass as u8), (vca, 0), 1.);
    b.wire((amp, 0), (vca, 1), 1.);
    let soft = b.velocity("amp", &set.amp, "Velocity to level");
    b.wire((vca, 0), (soft, 0), 1.);
    // What the notes of the piano roll say about themselves.
    let own = b.node(plain(Module::Vca), "Level of the note");
    b.wire((soft, 0), (own, 0), 1.);
    b.wire((feel, 4), (own, 1), 1.);
    let place = b.node(plain(Module::Pan), "Place of the note");
    b.wire((own, 0), (place, 0), 1.);
    b.wire((feel, 3), (place, 1), 1.);
    let out = b.node(Recipe::new(Module::Output, &[get("out.level")], Rate::FILE), "");
    b.wire((place, 0), (out, 0), 1.);
    b.heir("out.level", out, 0, 1., 0.);
    b.patch.check()?;
    Ok(Converted {
        patch: b.patch,
        heirs: b.heirs,
        fewer: set.rules.mode == 0 && set.rules.voices > MOST as usize,
    })
}
