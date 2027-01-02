// SPDX-License-Identifier: GPL-3.0-or-later
//! The sounds that were made to an aim: settings of the devices that the
//! program has, each with a category, tags and a line that says what it is for.
//! What came with the program before them stands with the devices themselves and
//! stays there, see `factory`; what is said about it is in `older`.
//!
//! They are written down as text in `supplied/text`, one file for each sort of
//! thing. A line that begins at the margin names a sound:
//!
//! ```text
//! ** settings that every sound of the file begins with
//! == Bass
//! * settings that every sound of this category begins with
//! Name | tags | what it is for
//!   its settings
//! ```
//!
//! A setting of one device can stand behind a fourth bar in the same line, and
//! effects and modulators have the name of their device in place of a category.
//! What the settings look like is said by the file here that reads them: `tone`
//! for instruments, `kit` for drum kits, and so on. A name is never changed or
//! used again, as notes and favourites of users are kept under it. `aims` says
//! what a sound of a category has to be like, and `tests` measures every one.
use super::*;
use crate::audio::{instruments, modulation, sound};
use preset::{content::Content, rack::Rack};
use std::sync::OnceLock;

mod kit;
pub mod older;
mod patch;
mod rows;
mod tone;
pub use tone::sounding;

/// What a sound is a setting of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Instrument(instruments::Kind),
    Kit,
    Effect(sound::Kind),
    /// Several devices.
    Row,
    /// Note effects, one or several.
    Notes,
    Modulator(modulation::Kind),
    Patch(Role),
}
/// What a patch is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Instrument,
    Effect,
    Notes,
}
/// One sound.
#[derive(Clone, Debug)]
pub struct Sound {
    pub sort: Sort,
    pub name: &'static str,
    pub category: &'static str,
    pub tags: Vec<&'static str>,
    /// What it is meant to be, in one line.
    pub about: &'static str,
    /// Its settings, those of its category first.
    lines: Vec<&'static str>,
}
/// The texts, and what is in each.
#[rustfmt::skip]
const TEXTS: &[(Sort, &str, &str)] = {
    use instruments::Kind as I;
    use Sort::Instrument as T;
    &[
        (T(I::Polysynth), "polysynth", include_str!("supplied/text/polysynth.txt")),
        (T(I::Wavetable), "wavetable", include_str!("supplied/text/wavetable.txt")),
        (T(I::Fm), "fm", include_str!("supplied/text/fm.txt")),
        (T(I::Phase), "phase", include_str!("supplied/text/phase.txt")),
        (T(I::Organ), "organ", include_str!("supplied/text/organ.txt")),
        (T(I::Parts), "parts", include_str!("supplied/text/parts.txt")),
        (T(I::Sampler), "sampler", include_str!("supplied/text/sampler.txt")),
        (T(I::Drum), "drum", include_str!("supplied/text/drum.txt")),
        (Sort::Kit, "kits", include_str!("supplied/text/kits.txt")),
        (Sort::Effect(sound::Kind::Gain), "effects", include_str!("supplied/text/effects.txt")),
        (Sort::Row, "chains", include_str!("supplied/text/chains.txt")),
        (Sort::Notes, "notes", include_str!("supplied/text/notes.txt")),
        (Sort::Modulator(modulation::Kind::Macro), "modulators", include_str!("supplied/text/modulators.txt")),
        (Sort::Patch(Role::Instrument), "patches", include_str!("supplied/text/patches.txt")),
        (Sort::Patch(Role::Effect), "patch-effects", include_str!("supplied/text/patch-effects.txt")),
        (Sort::Patch(Role::Notes), "patch-notes", include_str!("supplied/text/patch-notes.txt")),
    ]
};
/// The text itself, or for whoever tunes sounds the file as it is now.
fn text(name: &str, built: &'static str) -> &'static str {
    #[cfg(test)]
    if let Some(folder) = std::env::var_os("SUPPLIED") {
        let path = Path::new(&folder).join(format!("{name}.txt"));
        return Box::leak(std::fs::read_to_string(path).unwrap().into_boxed_str());
    }
    let _ = name;
    built
}
fn read(mut sort: Sort, text: &'static str) -> Vec<Sound> {
    let (mut category, mut common, mut always) = ("", vec![], vec![]);
    let mut out: Vec<Sound> = vec![];
    for line in text.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(name) = line.strip_prefix("== ") {
            (category, common) = (name.trim(), always.clone());
            // Effects and modulators stand under the name of their device.
            sort = match sort {
                Sort::Effect(_) => {
                    let kind = sound::Kind::ALL.into_iter().find(|k| format!("{k:?}") == category);
                    category = "";
                    Sort::Effect(kind.expect("an effect"))
                }
                Sort::Modulator(_) => {
                    let all = modulation::Kind::ALL.into_iter();
                    let kind = { all }.find(|k| format!("{k:?}") == category);
                    category = "";
                    Sort::Modulator(kind.expect("a modulator"))
                }
                sort => sort,
            };
        } else if let Some(line) = line.strip_prefix("** ") {
            always.push(line.trim());
        } else if let Some(line) = line.strip_prefix("* ") {
            common.push(line.trim());
        } else if line.starts_with(' ') {
            if let Some(s) = out.last_mut() {
                s.lines.push(line.trim());
            }
        } else {
            let mut parts = line.splitn(4, '|').map(str::trim);
            let name = parts.next().unwrap_or_default();
            let tags = parts.next().unwrap_or_default().split_whitespace();
            let about = parts.next().unwrap_or_default();
            let mut lines = common.clone();
            lines.extend(parts.next());
            out.push(Sound {
                sort,
                name,
                category,
                tags: tags.collect(),
                about,
                lines,
            });
        }
    }
    out
}
/// All of them, in the order of the texts.
pub fn all() -> &'static [Sound] {
    static ALL: OnceLock<Vec<Sound>> = OnceLock::new();
    ALL.get_or_init(|| {
        let each = TEXTS.iter();
        let each = each.flat_map(|(sort, name, built)| read(*sort, text(name, built)));
        each.collect()
    })
}
impl Sound {
    /// What it is for the library.
    pub fn kind(&self) -> preset::Kind {
        use preset::Kind as K;
        match self.sort {
            Sort::Instrument(_) => K::Instrument,
            Sort::Kit => K::Kit,
            Sort::Effect(_) => K::Device,
            Sort::Row => K::Chain,
            Sort::Notes if self.lines.len() > 1 => K::Chain,
            Sort::Notes | Sort::Patch(Role::Notes) => K::Notes,
            Sort::Modulator(_) => K::Modulator,
            Sort::Patch(_) => K::Patch,
        }
    }
    /// Ready to be put into a project.
    pub fn content(&self) -> Result<Content> {
        // The text of a sound names settings and values in English.
        let made = crate::lang::plainly(|| match self.sort {
            Sort::Instrument(kind) => tone::content(self, kind),
            Sort::Kit => kit::content(self),
            Sort::Effect(kind) => rows::effect(self, kind),
            Sort::Row => rows::row(self),
            Sort::Notes => rows::notes(self),
            Sort::Modulator(kind) => rows::mover(self, kind),
            Sort::Patch(Role::Notes) => patch::notes(self),
            Sort::Patch(_) => patch::sound(self),
        });
        made.with_context(|| format!("The sound {} cannot be read", self.name))
    }
}

/// A list of things with commas between them.
fn listed(text: &str) -> impl Iterator<Item = &str> {
    text.split(',').map(str::trim).filter(|x| !x.is_empty())
}
/// The first word, and what follows it.
fn headed(text: &str) -> Result<(&str, &str)> {
    let (a, b) = text.split_once(char::is_whitespace).context("one word is not enough")?;
    Ok((a, b.trim()))
}
fn number(text: &str) -> Result<f32> {
    text.parse().with_context(|| format!("{text} is no number"))
}
/// A setting as it is written down: its name, its ends and the names of its
/// choices.
type Told = (&'static str, (f32, f32), &'static [&'static str]);
/// A setting by its name, which can have several words, and its value: a number
/// or the name of a choice.
fn setting(specs: &[sound::Spec], text: &str) -> Result<(usize, f32)> {
    let told = |s: &sound::Spec| {
        let names = match s.unit {
            sound::Unit::Choice(names) => names,
            _ => &[],
        };
        (s.name, (s.min, s.max), names)
    };
    chosen(specs.iter().map(told), text)
}
fn chosen(specs: impl Iterator<Item = Told>, text: &str) -> Result<(usize, f32)> {
    let named = |name: &str| {
        let rest = text.strip_prefix(name)?;
        rest.starts_with(' ').then(|| rest.trim())
    };
    let found = specs.enumerate();
    let found = found.filter_map(|(i, s)| Some((i, s, named(s.0)?)));
    let found = found.max_by_key(|f| f.1 .0.len());
    let (i, (_, (min, max), names), word) =
        found.with_context(|| format!("nothing is called {text}"))?;
    let value = match names.iter().position(|n| *n == word) {
        Some(n) => n as f32,
        None => number(word)?,
    };
    anyhow::ensure!((min..=max).contains(&value), "{text} is out of range");
    Ok((i, value))
}
/// A modulator from `Kind | settings | where to`, which `route` reads.
fn modulator(
    text: &str,
    home: modulation::Home,
    route: impl Fn(&str) -> Result<crate::audio::automation::Param>,
) -> Result<modulation::Modulator> {
    let mut parts = text.splitn(3, '|').map(str::trim);
    let kind = parts.next().unwrap_or_default();
    let found = modulation::Kind::ALL.into_iter();
    let found = found.clone().find(|k| k.name() == kind || format!("{k:?}") == kind);
    let mut m = modulation::Modulator::new(found.with_context(|| format!("no {kind}"))?, home);
    for one in listed(parts.next().unwrap_or_default()) {
        let (i, value) = setting(m.kind.specs(), one)?;
        *m.params.get_mut(i).context("no such setting")? = value;
    }
    for (i, one) in listed(parts.next().unwrap_or_default()).enumerate() {
        let (to, amount) = one.rsplit_once(' ').context("no amount")?;
        m.routes.push(modulation::Route {
            id: i as u16 + 1,
            to: route(to.trim())?,
            amount: number(amount)?,
            on: true,
            output: 0,
            label: String::new(),
            around: false,
            down: false,
            eased: false,
        });
    }
    Ok(m)
}
/// Give modulators their numbers.
fn hold(rack: &mut Rack, all: Vec<modulation::Modulator>) {
    for mut m in all {
        rack.modulation.last += 1;
        m.id = rack.modulation.last;
        rack.modulation.list.push(m);
    }
}

#[cfg(test)]
mod aims;
#[cfg(test)]
pub(crate) mod kept;
#[cfg(test)]
mod manner;
#[cfg(test)]
mod measure;
#[cfg(test)]
mod sheet;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod worth;
