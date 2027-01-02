// SPDX-License-Identifier: GPL-3.0-or-later
//! The library: everything that can be put into a project, in one list.
//!
//! * [`factory`] has what comes with the program,
//! * [`scan`] keeps an index of the folders on a thread of its own,
//! * [`query`] searches, filters and sorts, on another thread,
//! * [`book`] is what the user keeps about things: favourites, collections and
//!   what the old numbered slots have become.
//!
//! The thread that draws never waits for any of them. It hands over what it
//! wants, and picks up the latest answer when there is one.
use super::{
    preset::{self, About, Facts, Need},
    *,
};
use crate::audio::plugins;
use crate::lang;
use std::{fs, time::UNIX_EPOCH};

pub mod book;
pub mod factory;
pub mod query;
pub mod supplied;
pub mod scan;
#[cfg(test)]
mod tests;
pub use book::{Book, Collection, Mark};
#[cfg(test)]
pub use query::{Facet, Filter, Found, Order};
#[cfg(test)]
pub use scan::Library;

/// What an entry of the library is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum What {
    /// A device as it comes, to be added.
    Device,
    Preset(preset::Kind),
    Sample,
    Midi,
    Project,
    /// A file with plug-ins.
    Plugin,
}
impl What {
    pub fn all() -> impl Iterator<Item = Self> {
        let presets = preset::Kind::ALL.into_iter().map(Self::Preset);
        let rest = [Self::Sample, Self::Midi, Self::Project, Self::Plugin];
        [Self::Device].into_iter().chain(presets).chain(rest)
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Device => "Device to add",
            Self::Preset(preset::Kind::Plugin) => "Plug-in preset",
            Self::Preset(kind) => kind.name(),
            Self::Sample => "Sample",
            Self::Midi => "MIDI file",
            Self::Project => "Project",
            Self::Plugin => "Plug-in",
        }
    }
    pub fn categories(self) -> &'static [&'static str] {
        match self {
            Self::Preset(kind) => kind.categories(),
            Self::Sample => &[
                "Drums",
                "Percussion",
                "Bass",
                "Chords",
                "Melody",
                "Vocals",
                "Texture",
                "Effect",
                "Loop",
                "One shot",
            ],
            Self::Midi => preset::Kind::Clip.categories(),
            _ => &[],
        }
    }
}
/// Where an entry comes from.
#[derive(Clone, Debug, PartialEq)]
pub enum Origin {
    File(PathBuf),
    Factory(factory::Thing),
    /// A preset that a plug-in has told of: the file and identity of the
    /// plug-in, and the preset.
    Offered(PathBuf, String, plugins::presets::Preset),
}
/// What is known of the audio in a file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sound {
    pub channels: u16,
    pub rate: u32,
    pub bits: u16,
}
/// One entry, with what the user has noted about it.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// Lasting name, under which the user's notes are kept.
    pub id: String,
    pub origin: Origin,
    pub what: What,
    pub about: About,
    pub devices: Vec<String>,
    pub needs: Vec<Need>,
    pub facts: Facts,
    pub sound: Option<Sound>,
    pub bytes: u64,
    /// Why it cannot be used.
    pub trouble: Option<String>,
    pub favourite: bool,
    pub uses: u32,
    /// Seconds since 1970.
    pub used: u64,
    /// Everything that a search looks at, in small letters. The name is first.
    pub text: String,
}
impl Item {
    pub fn new(id: String, origin: Origin, what: What, about: About) -> Self {
        Self {
            id,
            origin,
            what,
            about,
            devices: vec![],
            needs: vec![],
            facts: Facts::default(),
            sound: None,
            bytes: 0,
            trouble: None,
            favourite: false,
            uses: 0,
            used: 0,
            text: String::new(),
        }
    }
    pub fn path(&self) -> Option<&Path> {
        match &self.origin {
            Origin::File(p) => Some(p),
            _ => None,
        }
    }
    /// It is a preset file whose description can be written into it.
    pub fn describes_itself(&self) -> bool {
        let ours = |p: &Path| p.extension().is_some_and(|e| e == preset::SUFFIX);
        self.path().is_some_and(ours)
    }
    /// Work out what a search looks at, once everything else is known.
    pub fn settle(&mut self) {
        let a = &self.about;
        let mut text = a.name.to_lowercase();
        let more = [&a.creator, &a.category, &a.comment].into_iter();
        for part in more.chain(&a.tags).chain(&self.devices) {
            if !part.is_empty() {
                text.push('\n');
                text.push_str(&part.to_lowercase());
            }
        }
        self.text = text;
    }
    /// What a search looks at besides in the language in use: the words that
    /// came with the program, in small letters. The name is first.
    pub(super) fn local_text(&self) -> String {
        let a = &self.about;
        let mut text = self.called().to_lowercase();
        let known = [&a.category, &a.comment].into_iter().chain(&self.devices);
        let known = known.map(|part| lang::known(part).words());
        for said in known.chain(a.tags.iter().map(|t| lang::tag(t))) {
            if !said.is_empty() {
                text.push('\n');
                text.push_str(&said.to_lowercase());
            }
        }
        text
    }
    /// Take over what the user has noted.
    pub fn note(&mut self, mark: &Mark) {
        (self.favourite, self.uses, self.used) = (mark.favourite, mark.uses, mark.used);
        if !self.describes_itself() {
            mark.about.lay_over(&mut self.about);
        }
    }
    /// Its name on the screen. What comes with the program has one in every
    /// language, and the name in `about` stays the one for looking it up.
    pub fn called(&self) -> lang::Words<'_> {
        match self.origin {
            Origin::File(_) => lang::own(&self.about.name).words(),
            // The name of a sound stays what it is.
            Origin::Factory(t) if !t.is_word() => lang::own(&self.about.name).words(),
            _ => lang::known(&self.about.name).words(),
        }
    }
    /// The words in small letters, for sorting.
    pub fn small_name(&self) -> &str {
        self.text.split('\n').next().unwrap_or_default()
    }
}

/// Everything there is, sorted by name.
#[derive(Default)]
pub struct Catalogue {
    pub items: Vec<Arc<Item>>,
    /// Folders are still being read.
    pub busy: bool,
    /// Files found so far, folders that could not be read, and whether there
    /// was more than an index holds.
    pub files: usize,
    pub skipped: usize,
    pub limited: bool,
}
impl Catalogue {
    #[cfg(test)]
    pub fn get(&self, id: &str) -> Option<&Arc<Item>> {
        self.items.iter().find(|i| i.id == id)
    }
}

/// The type of a file, by its ending.
pub fn what_of(path: &Path) -> Option<What> {
    let ending = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match ending.as_str() {
        preset::SUFFIX => What::Preset(preset::Kind::Device),
        "vstpreset" | "clap-preset" => What::Preset(preset::Kind::Plugin),
        "tcs" | "dawproject" | "als" => What::Project,
        "mid" | "midi" => What::Midi,
        "wav" | "wave" | "flac" | "mp3" | "ogg" | "oga" | "opus" | "aif" | "aiff" | "aifc"
        | "m4a" | "aac" => What::Sample,
        _ => return None,
    })
}
pub fn stem(path: &Path) -> String {
    path.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into()
}
fn seconds(at: std::io::Result<std::time::SystemTime>) -> u64 {
    let since = at.ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok());
    since.map_or(0, |d| d.as_secs())
}
pub fn now() -> u64 {
    seconds(Ok(std::time::SystemTime::now()))
}
/// A day as presets write it.
pub fn day(seconds: u64) -> String {
    // Days since 1970 to a date of the Gregorian calendar.
    let z = (seconds / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (
        doy - (153 * mp + 2) / 5 + 1,
        if mp < 10 { mp + 3 } else { mp - 9 },
    );
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}
/// A name as part of a file name.
pub fn plain(name: &str) -> String {
    let ok = |c: char| {
        if c.is_alphanumeric() || " -_.()+#&".contains(c) {
            c
        } else {
            ' '
        }
    };
    let s: String = name.chars().map(ok).take(60).collect();
    let words: Vec<_> = s.split_whitespace().collect();
    match words.join(" ").trim_matches(['.', ' ']) {
        "" => "Preset".into(),
        s => s.into(),
    }
}
