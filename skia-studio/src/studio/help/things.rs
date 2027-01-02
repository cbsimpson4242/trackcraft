// SPDX-License-Identifier: GPL-3.0-or-later
//! What the help has to speak about, straight from the tables of the program:
//! every kind of device, modulator, module, note effect, instrument and drum
//! sound, with its settings, their ranges and its inputs and outputs. Nothing
//! here is written a second time, so ranges and units cannot go out of date.
use super::text::Kind as Mark;
use crate::{
    audio::{
        automation::{knob_scale, Knob},
        instruments::{self, percussion, ENGINES, KNOBS, PADS},
        modular, modulation, sound,
    },
    session::{self, notefx, rig, Fx},
};
use crate::lang::say;
use std::{collections::HashSet, sync::OnceLock};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Thing {
    Device(sound::Kind),
    /// One of the small effects of the inserts page.
    Insert(Fx),
    Modulator(modulation::Kind),
    Module(modular::Kind),
    NoteFx(notefx::Kind),
    Instrument(instruments::Kind),
    /// What holds instruments, each with devices of its own.
    Container(rig::Kind),
    /// A way in which the sampler plays a zone.
    Way(instruments::Way),
    /// A sound that a pad had from the start, and one of the later voices.
    Pad(usize),
    Voice(usize),
}
/// From where to where a setting goes, in the words that its page uses.
#[derive(Clone, Debug, PartialEq)]
pub struct Range {
    pub low: String,
    pub high: String,
    pub normal: String,
    /// Instead of a range, where there are only these.
    pub names: Vec<String>,
    /// The device is built anew for it.
    pub fixed: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Fact {
    pub mark: Mark,
    pub group: Option<String>,
    pub name: String,
    pub range: Option<Range>,
}

/// Names of all settings that devices have, and those of modulators.
pub fn of_devices() -> &'static HashSet<&'static str> {
    static ALL: OnceLock<HashSet<&str>> = OnceLock::new();
    let specs = || sound::Kind::ALL.into_iter().flat_map(|k| k.specs());
    ALL.get_or_init(|| specs().map(|s| s.name).collect())
}
pub fn of_modulators() -> &'static HashSet<&'static str> {
    static ALL: OnceLock<HashSet<&str>> = OnceLock::new();
    let specs = || modulation::Kind::ALL.into_iter().flat_map(|k| k.specs());
    ALL.get_or_init(|| specs().map(|s| s.name).collect())
}

fn slug(name: &str) -> String {
    name.to_lowercase().replace(' ', "-")
}
impl Thing {
    /// Everything there is, in the order of its table.
    pub fn all() -> Vec<Thing> {
        let mut all = vec![];
        all.extend(instruments::Kind::ALL.map(Self::Instrument));
        all.extend(instruments::Way::ALL.map(Self::Way));
        all.extend((0..ENGINES.len()).map(Self::Pad));
        all.extend((1..percussion::NAMES.len()).map(Self::Voice));
        all.extend(rig::Kind::ALL.map(Self::Container));
        all.extend(notefx::Kind::ALL.map(Self::NoteFx));
        // It is only ever in a container, so no menu has it.
        all.push(Self::NoteFx(notefx::Kind::Layer));
        all.extend(sound::Kind::ALL.map(Self::Device));
        all.push(Self::Device(sound::Kind::Layer));
        all.push(Self::Device(sound::Kind::Plugin));
        all.extend([Fx::Filter, Fx::Drive, Fx::Delay].map(Self::Insert));
        all.extend(modulation::Kind::ALL.map(Self::Modulator));
        all.extend(modular::Kind::ALL.iter().map(|k| Self::Module(*k)));
        all
    }
    /// The name of its topic.
    pub fn id(self) -> String {
        match self {
            Self::Device(k) => format!("device.{k:?}"),
            Self::Insert(k) => format!("insert.{k:?}"),
            Self::Modulator(k) => format!("modulator.{k:?}"),
            Self::Module(k) => format!("module.{k:?}"),
            Self::NoteFx(k) => format!("notefx.{k:?}"),
            Self::Instrument(k) => format!("instrument.{k:?}"),
            Self::Container(k) => format!("container.{k:?}"),
            Self::Way(w) => format!("sampler-mode.{w:?}"),
            Self::Pad(i) => format!("drum.{}", slug(ENGINES[i])),
            Self::Voice(i) => format!("drum.{}", slug(percussion::NAMES[i])),
        }
    }
    /// What its page calls it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Device(k) => sound::catalog::title(k),
            Self::Insert(Fx::Filter) => "Filter",
            Self::Insert(Fx::Drive) => "Drive",
            Self::Insert(Fx::Delay) => "Delay",
            Self::Insert(Fx::Dry) => "Dry",
            Self::Modulator(k) => k.name(),
            Self::Module(k) => k.name(),
            Self::NoteFx(k) => k.name(),
            Self::Instrument(k) => k.name(),
            Self::Container(k) => k.name(),
            Self::Way(w) => w.name(),
            Self::Pad(i) => ENGINES[i],
            Self::Voice(i) => percussion::NAMES[i],
        }
    }
    /// Where it stands among others of its sort, for the contents.
    pub fn family(self) -> Option<&'static str> {
        match self {
            Self::Device(sound::Kind::Plugin) => None,
            Self::Device(k) => Some(sound::catalog::FAMILIES[sound::catalog::family(k)].0),
            Self::Module(k) => Some(k.family().name()),
            _ => None,
        }
    }
    /// Its settings, inputs and outputs.
    pub fn facts(self) -> Vec<Fact> {
        let setting = |name: &str, range| Fact {
            mark: Mark::Setting,
            group: None,
            name: name.into(),
            range: Some(range),
        };
        let port = |mark, name: &str| Fact {
            mark,
            group: None,
            name: name.into(),
            range: None,
        };
        let sounds = |specs: &[sound::Spec]| -> Vec<Fact> {
            let rows = specs.iter();
            rows.map(|s| setting(s.name, of_sound(s))).collect()
        };
        match self {
            Self::Device(k) => sounds(k.specs()),
            Self::Insert(k) => {
                let knobs = [Knob::Amount, Knob::Feedback, Knob::Mix].into_iter();
                let row = |knob| of_insert(k, knob).map(|(name, range)| setting(name, range));
                knobs.filter_map(row).collect()
            }
            Self::Modulator(k) => {
                let mut all = sounds(k.specs());
                all.extend(k.feeds().iter().map(|n| port(Mark::Input, n)));
                // A single output is the modulator itself.
                let outs = k.outputs();
                if outs.len() > 1 {
                    all.extend(outs.iter().map(|n| port(Mark::Output, n)));
                }
                all
            }
            Self::Module(k) => {
                let info = k.info();
                let mut all: Vec<_> = info.ins.iter().map(|p| port(Mark::Input, p.name)).collect();
                all.extend(info.outs.iter().map(|p| port(Mark::Output, p.name)));
                let params = info.params.iter().enumerate();
                all.extend(params.map(|(i, s)| setting(s.name, of_module(s, k.settled(i)))));
                all
            }
            Self::NoteFx(k) => {
                let rows = k.specs().iter();
                rows.map(|s| setting(s.name, of_note(s))).collect()
            }
            Self::Instrument(k) => {
                let layout = k.layout();
                // The pads of the drum machine are alike, and one stands for all.
                let others = |i: &usize| {
                    let pads = instruments::pad_place(1, 0)..instruments::pad_place(PADS, 0);
                    // The voice stack of the kit stands between them.
                    let stack = layout.id(*i).starts_with("stack");
                    k != instruments::Kind::Drums || stack || !pads.contains(i)
                };
                let row = |i| Fact {
                    group: Some(layout.title(i).into()),
                    ..setting(layout.param(i).name, of_instrument(layout.param(i)))
                };
                (0..layout.len()).filter(others).map(row).collect()
            }
            Self::Container(k) => sounds(rig::Rig::new(k).specs()),
            Self::Way(_) => vec![],
            Self::Pad(i) => {
                let knobs = KNOBS[i].iter().enumerate();
                let knobs = knobs.filter(|k| *k.1 != "-");
                let layout = instruments::Kind::Drums.layout();
                let usual = |k| layout.param(instruments::pad_place(0, 3 + k)).default;
                knobs.map(|(k, n)| setting(n, share(usual(k)))).collect()
            }
            Self::Voice(i) => {
                let knobs = percussion::MODELS[i].knobs.iter();
                let knobs = knobs.filter(|k| k.0 != "-");
                knobs.map(|k| setting(k.0, share(k.1))).collect()
            }
        }
    }
}

/// A knob of a drum.
fn share(usual: f32) -> Range {
    Range {
        low: told!("{number}%", number = 0),
        high: told!("{number}%", number = 100),
        normal: told!("{usual}%", usual),
        names: vec![],
        fixed: false,
    }
}
fn of_sound(s: &sound::Spec) -> Range {
    let names = match s.unit {
        sound::Unit::Choice(all) => all.iter().map(|n| say(n).to_string()).collect(),
        sound::Unit::Switch => [s.min, s.max].map(|v| s.show(v)).to_vec(),
        // Single channels first, then pairs. The first and the last would
        // read like a range of channels.
        sound::Unit::Jack => (0..=s.steps()).map(|n| s.show(n as f32)).collect(),
        _ => vec![],
    };
    Range {
        low: s.show(s.min),
        high: s.show(s.max),
        normal: s.show(s.default),
        names,
        fixed: s.fixed,
    }
}
fn of_insert(fx: Fx, knob: Knob) -> Option<(&'static str, Range)> {
    let (name, scale) = knob_scale(fx, knob)?;
    let new = session::Device::new(fx);
    let usual = match knob {
        Knob::Amount => new.amount,
        Knob::Feedback => new.feedback / 100.,
        Knob::Mix => new.mix / 100.,
    };
    let range = Range {
        low: scale.show(0.),
        high: scale.show(1.),
        normal: scale.show(scale.norm(usual)),
        names: vec![],
        fixed: false,
    };
    Some((name, range))
}
fn of_module(s: &modular::Spec, settled: bool) -> Range {
    let names = match s.unit {
        modular::Unit::Choice(all) => all.iter().map(|n| say(n).to_string()).collect(),
        _ => vec![],
    };
    Range {
        low: s.show(s.min),
        high: s.show(s.max),
        normal: s.show(s.default),
        names,
        fixed: settled,
    }
}
fn of_note(s: &notefx::Spec) -> Range {
    // Words for every value are a choice, unless they are the keys of a piano.
    let all = || (s.min..=s.max).map(|v| s.show(v));
    let words =
        s.max - s.min < 100 && all().all(|n| !n.starts_with(|c: char| "+-0123456789".contains(c)));
    let names = if words { all().collect() } else { vec![] };
    Range {
        low: s.show(s.min),
        high: s.show(s.max),
        normal: s.show(s.default),
        names,
        fixed: false,
    }
}
fn of_instrument(p: &instruments::Param) -> Range {
    let names = match p.unit {
        instruments::Unit::Choice(all) => all.iter().map(|n| say(n).to_string()).collect(),
        // From the first of them to the last, and all between.
        instruments::Unit::Blend(all) => {
            let shown = |i: usize| p.show((i as f32 * 100.).min(p.max));
            let count = (p.max / 100.) as usize + 1;
            (0..count.min(all.len())).map(shown).collect()
        }
        _ => vec![],
    };
    Range {
        low: p.show(p.min),
        high: p.show(p.max),
        normal: p.show(p.default),
        names,
        fixed: false,
    }
}
