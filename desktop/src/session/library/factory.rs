// SPDX-License-Identifier: GPL-3.0-or-later
//! What comes with the program: every device there is, and the factory
//! settings of each. Nothing here is a list of its own. All of it is asked
//! from the devices.
use super::{
    preset::{
        content::Content,
        rack::{Rack, Voice},
        Kind,
    },
    supplied::Sort,
    *,
};
use crate::audio::{
    curves::built_in,
    instruments::{self, percussion},
    modular,
    modulation::{self, Home, Modulator},
    sound::{self, catalog, presets},
    wavetable::supply,
};
use std::sync::OnceLock;

/// A thing of the factory, by where the program has it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Thing {
    /// A sound device, as it comes or with one of its settings.
    Module(sound::Kind, Option<usize>),
    /// Several sound devices in a row.
    Row(usize),
    Instrument(instruments::Kind, Option<usize>),
    /// A container of instruments, with the plain synthesizer in it.
    Rig(rig::Kind),
    /// A sound for a pad.
    Drum(usize),
    Notes(notefx::Kind),
    NoteRow(usize),
    Patch(usize),
    Modulator(modulation::Kind),
    /// A drawn curve.
    Shape(usize),
    /// A wavetable, worked out when somebody takes it.
    Table(usize),
    /// One of those that were made to an aim, see `supplied`.
    Sound(usize),
}
const FROM: &str = "factory:";
/// The words that tell a category, the first that fits.
const TELLING: &[(&str, &str)] = &[
    ("bass", "Bass"),
    ("lead", "Lead"),
    ("sync", "Lead"),
    ("supersaw", "Lead"),
    ("line", "Lead"),
    ("pad", "Pad"),
    ("voice", "Choir"),
    ("choir", "Choir"),
    ("bell", "Bell"),
    ("glass", "Bell"),
    ("pluck", "Pluck"),
    ("muted", "Pluck"),
    ("brass", "Brass"),
    ("string", "Strings"),
    ("ensemble", "Strings"),
    ("piano", "Keys"),
    ("keys", "Keys"),
    ("poly", "Keys"),
    ("reed organ", "Organ"),
    ("kick", "Drums"),
    ("snare", "Drums"),
    ("clap", "Drums"),
    ("hat", "Drums"),
    ("tom", "Drums"),
    ("strike", "Percussion"),
    ("struck", "Percussion"),
    ("melody", "Percussion"),
    ("wind", "Texture"),
    ("sweep", "Texture"),
    ("riser", "Effect"),
    ("drawbar", "Organ"),
    ("moving table", "Pad"),
    ("slow swell", "Pad"),
    ("plain saw", "Lead"),
    ("plain", "Keys"),
];
fn told(name: &str) -> &'static str {
    let name = name.to_lowercase();
    let found = TELLING.iter().find(|(word, _)| name.contains(word));
    found.map_or("", |x| x.1)
}
impl Thing {
    pub fn all() -> Vec<Self> {
        let mut out = vec![];
        for kind in catalog::FAMILIES.iter().flat_map(|f| f.1) {
            out.push(Self::Module(*kind, None));
            let all = 0..presets::list(*kind).len();
            out.extend(all.map(|i| Self::Module(*kind, Some(i))));
        }
        out.extend((0..sound::PRESETS.len()).map(Self::Row));
        for kind in instruments::Kind::ALL {
            out.push(Self::Instrument(kind, None));
            let all = 0..instruments::factory(kind).len();
            out.extend(all.map(|i| Self::Instrument(kind, Some(i))));
        }
        out.extend(rig::Kind::ALL.map(Self::Rig));
        out.extend((1..percussion::NAMES.len()).map(Self::Drum));
        out.extend(notefx::Kind::ALL.map(Self::Notes));
        out.extend((0..notefx::Chain::FACTORY.len()).map(Self::NoteRow));
        out.extend((0..modular::PRESETS.len()).map(Self::Patch));
        out.extend(modulation::Kind::ALL.map(Self::Modulator));
        out.extend((0..built_in::all().len()).map(Self::Shape));
        out.extend((0..supply::ALL.len()).map(Self::Table));
        out.extend((0..supplied::all().len()).map(Self::Sound));
        out
    }
    /// One of the first patches, with a text that says how it works.
    fn patch(i: usize) -> modular::Patch {
        let mut p = modular::Patch::preset(i);
        p.remarks = supplied::older::canvas_of(modular::PRESETS[i]);
        p
    }
    /// Ready to be put into a project.
    pub fn content(self) -> Result<Content> {
        let mut rack = Rack::default();
        let kind = match self {
            Self::Sound(i) => return supplied::all()[i].content(),
            Self::Shape(i) => return Ok(Content::Shape(built_in::all()[i].drawing.clone())),
            Self::Table(i) => {
                let own = supply::own(i).context("This wavetable is gone")?;
                return Ok(Content::Table(own.clone()));
            }
            Self::Module(kind, preset) => {
                let mut m = sound::Module::new(kind);
                if let Some(i) = preset {
                    presets::apply(&mut m, i);
                }
                rack.sound.enabled = true;
                rack.sound.insert(None, m)?;
                Kind::Device
            }
            Self::Row(i) => {
                let p = sound::Patch::preset(i);
                let moved = crate::session::older::split_sheet(&p);
                (rack.sound, rack.modulation) = moved.unwrap_or((p, Default::default()));
                Kind::Chain
            }
            Self::Instrument(kind, preset) => {
                let patch = match preset {
                    Some(i) => instruments::factory(kind).into_iter().nth(i),
                    // Without a kit it would be silent on every key.
                    None if kind == instruments::Kind::Drums => {
                        instruments::factory(kind).into_iter().next()
                    }
                    None => Some(instruments::Patch::new(kind)),
                };
                let patch = patch.context("This factory sound is gone")?;
                rack.voice = Some(Voice::Collected(Box::new(patch), vec![]));
                match kind {
                    instruments::Kind::Drums => Kind::Kit,
                    _ => Kind::Instrument,
                }
            }
            Self::Rig(kind) => {
                let mut one = rig::Rig::new(kind);
                if one.cells.is_empty() {
                    one.add(crate::session::Lane::cell(String::new()));
                }
                if kind == rig::Kind::Pads {
                    one.cells[0].pad = Some(0);
                }
                rack.rig = Some((Box::new(one), vec![]));
                match kind.beside() {
                    true => Kind::Chain,
                    false => Kind::Instrument,
                }
            }
            Self::Drum(model) => {
                let mut p = instruments::Patch::new(instruments::Kind::Drums);
                p.dress(0, model);
                rack.pad = Some((Box::new(p), vec![]));
                Kind::Drum
            }
            Self::Notes(kind) => {
                rack.notes.0.push(notefx::Device::new(kind));
                Kind::Notes
            }
            Self::NoteRow(i) => {
                rack.notes = notefx::Chain::factory(i);
                match rack.notes.0.len() {
                    1 => Kind::Notes,
                    _ => Kind::Chain,
                }
            }
            Self::Patch(i) if modular::preset_is_notes(i) => {
                let mut d = notefx::Device::new(notefx::Kind::Patch);
                d.patch = Some(notefx::Program::new(Self::patch(i))?);
                rack.notes.0.push(d);
                Kind::Notes
            }
            Self::Patch(i) => {
                rack.modular = Self::patch(i);
                Kind::Patch
            }
            Self::Modulator(kind) => {
                let mut m = Modulator::new(kind, Home::Track);
                m.id = 1;
                rack.modulation.list.push(m);
                rack.modulation.last = 1;
                Kind::Modulator
            }
        };
        Ok(Content::Rack(kind, Box::new(rack)))
    }
    /// The part of a rack that it is, for a list of devices.
    #[cfg(test)]
    pub fn which(self) -> super::preset::rack::Which {
        use super::{preset::rack::Which, supplied::Role};
        match self {
            Self::Module(..) | Self::Row(_) | Self::NoteRow(_) => Which::All,
            Self::Instrument(..) => Which::Voice,
            Self::Rig(_) => Which::Rig,
            Self::Drum(_) => Which::Pad(0),
            Self::Notes(_) => Which::Notes(0),
            Self::Patch(i) if modular::preset_is_notes(i) => Which::Notes(0),
            Self::Patch(_) => Which::Patch,
            Self::Modulator(_) => Which::Modulator(1),
            Self::Sound(i) => match supplied::all()[i].sort {
                Sort::Instrument(_) | Sort::Kit => Which::Voice,
                Sort::Patch(Role::Notes) => Which::Notes(0),
                Sort::Patch(_) => Which::Patch,
                Sort::Modulator(_) => Which::Modulator(1),
                Sort::Effect(_) | Sort::Row | Sort::Notes => Which::All,
            },
            // It is no part of one.
            Self::Shape(_) | Self::Table(_) => Which::All,
        }
    }
    /// A plain device, not a setting of one.
    /// Its name is a word of the program, and not that of a sound.
    pub fn is_word(self) -> bool {
        self.plain() || matches!(self, Self::Drum(_) | Self::Shape(_))
    }
    pub fn plain(self) -> bool {
        matches!(
            self,
            Self::Module(_, None)
                | Self::Instrument(_, None)
                | Self::Rig(_)
                | Self::Notes(_)
                | Self::Modulator(_)
        )
    }
    /// What a plain device is. Of the others their content knows.
    pub fn kind(self) -> Kind {
        match self {
            Self::Module(..) => Kind::Device,
            Self::Instrument(instruments::Kind::Drums, _) => Kind::Kit,
            Self::Instrument(..) => Kind::Instrument,
            Self::Rig(kind) if kind.beside() => Kind::Chain,
            Self::Rig(_) => Kind::Instrument,
            Self::Drum(_) => Kind::Drum,
            Self::Notes(_) => Kind::Notes,
            Self::Patch(_) => Kind::Patch,
            Self::Modulator(_) => Kind::Modulator,
            Self::Shape(_) => Kind::Shape,
            Self::Table(_) => Kind::Table,
            Self::Row(_) | Self::NoteRow(_) => Kind::Chain,
            Self::Sound(i) => supplied::all()[i].kind(),
        }
    }
    fn name(self) -> String {
        match self {
            Self::Module(kind, None) => catalog::title(kind).into(),
            Self::Module(kind, Some(i)) => presets::list(kind)[i].0.into(),
            Self::Row(i) => sound::PRESETS[i].into(),
            Self::Instrument(kind, None) => kind.name().into(),
            Self::Rig(kind) => kind.name().into(),
            Self::Instrument(kind, Some(i)) => {
                let all = instruments::factory(kind);
                all.get(i).map_or(String::new(), |p| p.name.clone())
            }
            Self::Drum(model) => percussion::NAMES[model].into(),
            Self::Notes(kind) => kind.name().into(),
            Self::NoteRow(i) => notefx::Chain::FACTORY[i].into(),
            Self::Patch(i) => modular::PRESETS[i].into(),
            Self::Modulator(kind) => kind.name().into(),
            Self::Shape(i) => built_in::all()[i].name.into(),
            Self::Table(i) => supply::ALL[i].name.into(),
            Self::Sound(i) => supplied::all()[i].name.into(),
        }
    }
    /// Lasting, as the user's notes are kept under it.
    pub fn id(self) -> String {
        let name = self.name();
        let of = match self {
            Self::Module(kind, None) => return format!("{FROM}device:{kind:?}"),
            Self::Module(kind, _) => format!("device:{kind:?}"),
            Self::Row(_) => "chain".into(),
            Self::Instrument(kind, None) => return format!("{FROM}instrument:{kind:?}"),
            Self::Instrument(kind, _) => format!("instrument:{kind:?}"),
            Self::Rig(kind) => return format!("{FROM}container:{kind:?}"),
            Self::Drum(_) => "drum".into(),
            Self::Notes(kind) => return format!("{FROM}notes:{kind:?}"),
            Self::NoteRow(_) => "notes".into(),
            Self::Patch(_) => "patch".into(),
            Self::Modulator(kind) => return format!("{FROM}modulator:{kind:?}"),
            Self::Shape(_) => "curve".into(),
            Self::Table(_) => "wavetable".into(),
            Self::Sound(i) => match supplied::all()[i].sort {
                Sort::Instrument(kind) => format!("instrument:{kind:?}"),
                Sort::Kit => "kit".into(),
                Sort::Effect(kind) => format!("device:{kind:?}"),
                Sort::Row => "chain".into(),
                Sort::Notes => "notes".into(),
                Sort::Modulator(kind) => format!("modulator:{kind:?}"),
                Sort::Patch(_) => "patch".into(),
            },
        };
        format!("{FROM}{of}:{name}")
    }
    fn category(self) -> &'static str {
        use sound::Kind as K;
        match self {
            Self::Module(kind, _) => match catalog::FAMILIES[catalog::family(kind)].0 {
                "EQ, filter" => match kind {
                    K::EqPlus | K::Eq | K::Isolator | K::Tilt | K::Emphasis => "Equalizer",
                    _ => "Filter",
                },
                "Pitch, FFT" => "Pitch",
                "Split" | "Tools" => "Utility",
                family => family,
            },
            Self::Row(0) => "Bus",
            Self::Row(1 | 2) => "Space",
            Self::Row(_) => "Creative",
            Self::Instrument(instruments::Kind::Drums, None) => "",
            Self::Instrument(instruments::Kind::Drums, _) => "Electronic",
            Self::Instrument(instruments::Kind::Organ, _) => "Organ",
            Self::Instrument(instruments::Kind::Drum, _) => "Percussion",
            Self::Instrument(_, None) => "",
            Self::Rig(_) => "Container",
            Self::Instrument(..) => told(&self.name()),
            Self::Drum(_) => {
                let name = self.name().to_lowercase();
                let words = [
                    ("kick", "Kick"),
                    ("snare", "Snare"),
                    ("rim", "Snare"),
                    ("clap", "Clap"),
                    ("closed hat", "Closed hat"),
                    ("open hat", "Open hat"),
                    ("tom", "Tom"),
                    ("ride", "Cymbal"),
                    ("crash", "Cymbal"),
                    ("zap", "Effect"),
                    ("sweep", "Effect"),
                ];
                let found = words.iter().find(|(word, _)| name.contains(word));
                found.map_or("Percussion", |x| x.1)
            }
            Self::Notes(kind) => {
                use notefx::Kind as N;
                match kind {
                    N::Arpeggiator | N::StepPlayer => "Arpeggio",
                    N::Chord | N::Strum | N::ChordFit => "Chord",
                    N::Echo | N::Repeats | N::Bounce | N::Reflect | N::Delay => "Rhythm",
                    N::Velocity | N::Humanize | N::Length | N::Latch | N::Quantize => "Feel",
                    N::Transpose | N::Scale | N::NoteMap | N::Retune => "Scale",
                    N::Layers | N::Selector => "Container",
                    _ => "Creative",
                }
            }
            // Several in a row are a chain.
            Self::NoteRow(2 | 6 | 7) => "Creative",
            Self::NoteRow(i) => match i {
                0 | 1 | 11 => "Arpeggio",
                3 | 4 | 9 | 10 => "Rhythm",
                5 | 13 => "Feel",
                12 => "Scale",
                _ => "Creative",
            },
            Self::Patch(i) if modular::preset_is_notes(i) => "Creative",
            Self::Patch(i) if modular::preset_is_effect(i) => "Effect",
            Self::Patch(_) => told(&self.name()),
            Self::Shape(i) => built_in::all()[i].category,
            Self::Table(i) => supply::ALL[i].family(),
            Self::Sound(i) => match &supplied::all()[i] {
                // Settings stand where their device does.
                s if !s.category.is_empty() => s.category,
                s => match s.sort {
                    Sort::Effect(kind) => Self::Module(kind, None).category(),
                    Sort::Modulator(kind) => Self::Modulator(kind).category(),
                    _ => "",
                },
            },
            Self::Modulator(kind) => {
                use modulation::Kind as M;
                match kind {
                    M::Adsr | M::Ahdsr | M::Stages | M::Ramp | M::Drawn => "Envelope",
                    M::Steps | M::Gate | M::Swung | M::Count => "Rhythm",
                    M::Lfo | M::Path | M::Scan | M::Vibrato | M::Song => "Motion",
                    M::Random => "Random",
                    M::Follower | M::Signal | M::Pitches => "Follower",
                    _ => "Control",
                }
            }
        }
    }
    /// The entry of a wavetable, without the table itself.
    fn table_item(self, i: usize) -> Item {
        let mut about = About::named(&self.name());
        about.category = self.category().into();
        about.creator = "Factory".into();
        about.tags = supply::ALL[i].tags.iter().map(|t| (*t).into()).collect();
        let what = What::Preset(Kind::Table);
        let mut item = Item::new(self.id(), Origin::Factory(self), what, about);
        item.facts.picture = supply::ALL[i].picture(preset::PICTURE);
        item
    }
    fn item(self) -> Item {
        if let Self::Table(i) = self {
            return self.table_item(i);
        }
        let content = self.content();
        let what = match &content {
            _ if self.plain() => What::Device,
            Ok(c) => What::Preset(c.kind()),
            Err(_) => What::Device,
        };
        let mut about = About::named(&self.name());
        about.category = self.category().into();
        about.creator = "Factory".into();
        about.comment = match self {
            Self::Modulator(kind) => kind.about().into(),
            Self::Sound(i) => supplied::all()[i].about.into(),
            _ => String::new(),
        };
        if let Self::Sound(i) = self {
            let tags = supplied::all()[i].tags.iter();
            about.tags = tags.map(|t| (*t).into()).collect();
        } else if let Some(said) = supplied::older::all().get(&self.id()) {
            about.comment = said.about.into();
            about.tags = said.tags.iter().map(|t| (*t).into()).collect();
        }
        let mut i = Item::new(self.id(), Origin::Factory(self), what, about);
        if let Ok(Content::Shape(d)) = &content {
            i.facts.picture = preset::content::picture(d);
        }
        i.devices = content.map_or(vec![], |c| c.rack().map_or(vec![], |r| r.names()));
        i
    }
}
/// The entries of all of it.
pub fn all() -> Vec<Item> {
    static ALL: OnceLock<Vec<Item>> = OnceLock::new();
    let make = || Thing::all().into_iter().map(Thing::item).collect();
    ALL.get_or_init(make).clone()
}
