// SPDX-License-Identifier: GPL-3.0-or-later
//! Presets: files that hold one thing of a project, from a single device to a
//! whole track, with a name and a description.
//!
//! A preset file is text that says what it is, followed by the audio that it
//! needs:
//!
//! * a line of JSON, the [`Head`]: the version of the format, the sort of thing,
//!   its description, which devices are in it, and the sizes of what follows.
//!   Reading a library takes no more than these lines,
//! * a line of JSON with the thing itself. Devices are a tree of nodes that
//!   name their settings, see [`rack::Node`],
//! * samples as WAV files, and long states of plug-ins, one after the other,
//! * for tracks that keep what is on their timeline, a small project.
//!
//! Settings that a file does not have take their defaults. What a version does
//! not know is left out when the preset is used and stays in the file when its
//! description changes. Nothing in it says where or by whom it was made, unless
//! someone writes that into the description.
use crate::lang::{known, Show};
use super::{head::MAX_HEADER, *};
use crate::audio::plugins::{self, Plugin, Store};
use serde_json::{Map, Value};
use std::io::BufRead;

pub mod content;
mod named;
pub mod ports;
pub mod rack;
mod rig;
pub mod whole;
#[cfg(test)]
mod tests;
mod wire;
pub use content::Content;
pub(super) use rig::unplug as rig_unplug;
pub use rack::{Done, Put, Rack, Voice, Which};
pub use rig::Site;

/// Without the dot.
pub const SUFFIX: &str = "tcpreset";
/// Files of a later version than this one cannot be used. More settings, kinds
/// and fields do not need a new version. The second one has clips that loop their
/// notes or have events, the third one tracks with what is on their timeline,
/// and the fourth one the names of what devices listen to. Only
/// presets of those say so.
pub const FORMAT: u32 = 4;
/// The longest description. Whoever reads a library stops here.
const MAX_HEAD: u64 = 1 << 20;
const MAX_PARTS: usize = 1 << 13;

/// What a preset is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// One sound device, or a filter, drive or delay of the older chain.
    Device,
    Instrument,
    /// A drum machine with all its pads.
    Kit,
    /// One pad of it.
    Drum,
    /// A note effect.
    Notes,
    /// A modular patch.
    Patch,
    Modulator,
    /// A plug-in, wherever it is.
    Plugin,
    /// Several devices.
    Chain,
    Track,
    Clip,
    /// The notes of a drum clip, for any kit.
    Pattern,
    /// The shape of an automation curve.
    Curve,
    /// A curve drawn for a modulator, a module or a device.
    Shape,
    /// The cycles that an oscillator reads.
    Table,
}
impl Kind {
    pub const ALL: [Self; 15] = [
        Self::Device,
        Self::Instrument,
        Self::Kit,
        Self::Drum,
        Self::Notes,
        Self::Patch,
        Self::Modulator,
        Self::Plugin,
        Self::Chain,
        Self::Track,
        Self::Clip,
        Self::Pattern,
        Self::Curve,
        Self::Shape,
        Self::Table,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Device => "Sound device",
            Self::Instrument => "Instrument",
            Self::Kit => "Drum kit",
            Self::Drum => "Drum",
            Self::Notes => "Note effect",
            Self::Patch => "Patch",
            Self::Modulator => "Modulator",
            Self::Plugin => "Plug-in",
            Self::Chain => "Chain",
            Self::Track => "Track",
            Self::Clip => "Clip",
            Self::Pattern => "Drum pattern",
            Self::Curve => "Automation curve",
            Self::Shape => "Drawn curve",
            Self::Table => "Wavetable",
        }
    }
    /// The folder of a library that new files of this kind go to. It is the name,
    /// but for a kind that was called otherwise when the first ones were saved.
    pub fn folder(self) -> &'static str {
        match self {
            Self::Curve => "Curve",
            kind => kind.name(),
        }
    }
    /// Categories to choose from. Any other text will do as well.
    pub fn categories(self) -> &'static [&'static str] {
        const SOUNDS: &[&str] = &[
            "Bass",
            "Lead",
            "Pad",
            "Keys",
            "Organ",
            "Bell",
            "Pluck",
            "Strings",
            "Brass",
            "Choir",
            "Guitar",
            "Winds",
            "Drums",
            "Percussion",
            "Texture",
            "Effect",
            "Container",
            "Reed",
            "Rhythm",
        ];
        const EFFECTS: &[&str] = &[
            "Dynamics",
            "Equalizer",
            "Filter",
            "Distortion",
            "Modulation",
            "Delay",
            "Reverb",
            "Space",
            "Pitch",
            "Mastering",
            "Utility",
            "Creative",
            "Container",
        ];
        match self {
            Self::Device => EFFECTS,
            Self::Instrument | Self::Plugin | Self::Patch | Self::Track => SOUNDS,
            Self::Kit | Self::Pattern => &[
                "Acoustic",
                "Electronic",
                "House",
                "Techno",
                "Hip hop",
                "Breaks",
                "Percussion",
                "Fill",
            ],
            Self::Drum => &[
                "Kick",
                "Snare",
                "Clap",
                "Closed hat",
                "Open hat",
                "Tom",
                "Cymbal",
                "Percussion",
                "Effect",
            ],
            Self::Notes => &[
                "Arpeggio",
                "Chord",
                "Rhythm",
                "Feel",
                "Scale",
                "Creative",
                "Container",
            ],
            Self::Modulator => &[
                "Envelope", "Rhythm", "Motion", "Random", "Follower", "Control",
            ],
            Self::Chain => &[
                "Vocals",
                "Drums",
                "Bass",
                "Guitar",
                "Keys",
                "Bus",
                "Mastering",
                "Space",
                "Creative",
                "Container",
                "Arpeggio",
                "Chord",
                "Rhythm",
                "Feel",
                "Scale",
            ],
            Self::Clip => &[
                "Drums",
                "Bass",
                "Chords",
                "Melody",
                "Vocals",
                "Percussion",
                "Texture",
                "Effect",
            ],
            Self::Curve => &["Rise", "Fall", "Pulse", "Wave", "Steps"],
            Self::Shape => crate::audio::curves::built_in::CATEGORIES,
            Self::Table => crate::audio::wavetable::supply::CATEGORIES,
        }
    }
}

/// What people write about a preset.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct About {
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub category: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub creator: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub comment: String,
    /// Up to five. Zero for none.
    #[serde(skip_serializing_if = "none")]
    pub rating: u8,
    /// The day it was made, as in 2026-01-31.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub date: String,
    /// As in `C# minor`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    /// Beats a minute. Zero for none.
    #[serde(skip_serializing_if = "still")]
    pub tempo: f32,
    /// What later versions say, kept for them.
    #[serde(flatten)]
    pub other: Map<String, Value>,
}
fn none(x: &u8) -> bool {
    *x == 0
}
fn still(x: &f32) -> bool {
    *x == 0.
}
/// Longest texts of a description, in characters.
pub const MAX_NAME: usize = 80;
pub const MAX_COMMENT: usize = 2000;
pub const MAX_TAGS: usize = 32;
impl About {
    pub fn named(name: &str) -> Self {
        Self {
            name: name.into(),
            ..Self::default()
        }
    }
    /// Shorten what is too long, and leave out what says nothing.
    pub fn tidy(&mut self) {
        let line = |s: &mut String, most: usize| {
            let clean = s.chars().map(|c| if c.is_control() { ' ' } else { c });
            *s = clean
                .collect::<String>()
                .trim()
                .chars()
                .take(most)
                .collect();
        };
        line(&mut self.name, MAX_NAME);
        line(&mut self.category, MAX_NAME);
        line(&mut self.creator, MAX_NAME);
        line(&mut self.key, MAX_NAME);
        line(&mut self.date, 10);
        self.comment = self.comment.trim().chars().take(MAX_COMMENT).collect();
        let mut tags: Vec<String> = vec![];
        for mut t in std::mem::take(&mut self.tags) {
            line(&mut t, MAX_NAME);
            let known = tags.iter().any(|x| x.eq_ignore_ascii_case(&t));
            if !t.is_empty() && !known && tags.len() < MAX_TAGS {
                tags.push(t);
            }
        }
        self.tags = tags;
        self.rating = self.rating.min(5);
        if !(1. ..=1000.).contains(&self.tempo) {
            self.tempo = 0.;
        }
    }
}
/// A plug-in that a preset cannot do without.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Need {
    pub id: String,
    pub name: String,
    /// The name of its file, without the folder.
    pub file: String,
}
/// Facts for a list of presets.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Facts {
    #[serde(skip_serializing_if = "slow")]
    pub seconds: f64,
    #[serde(skip_serializing_if = "slow")]
    pub beats: f64,
    #[serde(skip_serializing_if = "nil")]
    pub notes: u32,
    #[serde(skip_serializing_if = "nil")]
    pub samples: u32,
    /// Heights of a curve or a cycle from 0 to 255, for a small picture.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub picture: Vec<u8>,
}
/// How many heights a picture has.
pub const PICTURE: usize = 49;
fn slow(x: &f64) -> bool {
    *x == 0.
}
fn empty(x: &u64) -> bool {
    *x == 0
}
fn nil(x: &u32) -> bool {
    *x == 0
}
/// The first line of a preset.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Head {
    /// Always `preset`.
    pub trackcraft: String,
    pub format: u32,
    pub kind: Kind,
    pub about: About,
    /// What the devices in it are called, the main one first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub devices: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub needs: Vec<Need>,
    #[serde(default)]
    pub facts: Facts,
    /// Sizes in bytes: of the second line, of each sample, and of each state.
    body: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    media: Vec<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    states: Vec<u64>,
    /// The size of the project behind them. Zero for none.
    #[serde(default, skip_serializing_if = "empty")]
    piece: u64,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}
/// The same as far as any version can be sure of.
#[derive(Deserialize)]
struct Sign {
    trackcraft: String,
    format: u32,
    #[serde(default)]
    about: About,
}

/// Why a file is not a preset for this version, and what it says it is called.
#[derive(Clone, Debug, PartialEq)]
pub struct Refusal {
    pub name: Option<String>,
    pub why: String,
}
impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.why)
    }
}
impl std::error::Error for Refusal {}

const LARGE: &str = "This preset is too large";
/// The first line of a file, and how long it is.
fn head(input: &mut impl BufRead) -> std::result::Result<Head, Refusal> {
    let refuse = |name, why: &str| Refusal {
        name,
        why: known(why).show().into(),
    };
    let mut line = vec![];
    let read = input.take(MAX_HEAD).read_until(b'\n', &mut line);
    read.map_err(|e| refuse(None, &told!("Cannot be read: {e}", e)))?;
    let sign: Option<Sign> = serde_json::from_slice(&line).ok();
    let Some(sign) = sign.filter(|s| s.trackcraft == "preset") else {
        return Err(refuse(None, "Not a preset, or damaged"));
    };
    let name = Some(sign.about.name);
    if sign.format > FORMAT {
        return Err(refuse(name, "Made by a later version of the program"));
    }
    let head: std::result::Result<Head, _> = serde_json::from_slice(&line);
    let mut head =
        head.map_err(|_| refuse(name, "This version does not know this sort of preset"))?;
    if head.media.len() + head.states.len() > MAX_PARTS {
        return Err(refuse(Some(head.about.name), "Damaged preset"));
    }
    head.about.tidy();
    Ok(head)
}
/// The description of a preset file. Reads no more than its first line.
pub fn peek(path: &Path) -> std::result::Result<Head, Refusal> {
    let file = File::open(path).map_err(|e| Refusal {
        name: None,
        why: told!("Cannot be read: {e}", e),
    })?;
    head(&mut BufReader::with_capacity(4096, file))
}

/// A preset in memory. It holds on to its samples, wherever they came from.
#[derive(Clone)]
pub struct Preset {
    pub head: Head,
    body: Value,
    media: Vec<Arc<Media>>,
    states: Arc<Store>,
    piece: Option<Arc<whole::Packed>>,
}
/// Strings that are places on a disk have no business in a preset, wherever
/// they come from.
fn uproot(v: &mut Value) {
    // Encoded audio and states may look like anything.
    const CODED: [&str; 3] = ["pcm", "data", "state"];
    match v {
        Value::String(s) => {
            let place = s.starts_with('/') && s[1..].contains('/') && !s.contains('\n');
            if place || s.starts_with("~/") || s.starts_with("file://") {
                *s = s.rsplit('/').next().unwrap_or_default().into();
            }
        }
        Value::Array(all) => all.iter_mut().for_each(uproot),
        Value::Object(all) => {
            let plain = all.iter_mut().filter(|(k, _)| !CODED.contains(&k.as_str()));
            plain.for_each(|(_, v)| uproot(v));
        }
        _ => {}
    }
}
impl Preset {
    pub fn new(mut about: About, content: &Content) -> Result<Self> {
        let mut content = content.clone();
        content.uproot();
        about.tidy();
        let mut freight = rack::Freight::default();
        let mut body = Value::Object(content.tree(&mut freight)?);
        uproot(&mut body);
        let kind = content.kind();
        let mut needs: Vec<Need> = vec![];
        if let Content::Whole(w) = &mut content {
            w.tighten()?;
        }
        let (piece, inside) = match &content {
            Content::Whole(w) => (Some(Arc::new(whole::Packed::new(&w.piece)?)), Some(w)),
            _ => (None, None),
        };
        let racks = content.rack().into_iter().flat_map(Rack::plugins);
        for p in racks.chain(inside.into_iter().flat_map(|w| w.plugins())) {
            let need = Need {
                id: p.id().into(),
                name: p.name(),
                file: p.path().to_string_lossy().into(),
            };
            if !needs.contains(&need) {
                needs.push(need);
            }
        }
        let facts = content.facts(freight.media.len());
        Ok(Self {
            head: Head {
                trackcraft: "preset".into(),
                format: content.format(),
                kind,
                about,
                devices: match inside {
                    Some(w) => w.names(),
                    None => content.rack().map_or(vec![], Rack::names),
                },
                needs,
                facts,
                body: 0,
                media: vec![],
                states: vec![],
                piece: 0,
                other: Map::new(),
            },
            body,
            media: freight.media,
            states: Arc::new(freight.states),
            piece,
        })
    }
    /// The thing itself, and the names of settings that this version does not
    /// know. Plug-ins still have to be found, see [`Rack::locate`].
    pub fn content(&self) -> Result<(Content, Vec<String>)> {
        let freight = rack::Freight {
            media: self.media.clone(),
            states: self.states.as_ref().clone(),
        };
        let mut unknown = vec![];
        let Value::Object(body) = self.body.clone() else {
            bail!("Damaged preset");
        };
        if let Some(piece) = &self.piece {
            let whole = whole::Whole::read(piece, &body);
            return Ok((Content::Whole(Box::new(whole)), unknown));
        }
        let content = Content::read(self.head.kind, body, &freight, &mut unknown)?;
        unknown.sort();
        unknown.dedup();
        Ok((content, unknown))
    }
    /// Take over what `old` says that this version does not know, for a preset
    /// that takes its place.
    pub fn succeed(&mut self, old: &Self) {
        fn fill(new: &mut Value, old: &Value) {
            match (new, old) {
                (Value::Object(new), Value::Object(old)) => {
                    let same = |k: &str| new.get(k) == old.get(k);
                    if !same("kind") || !same("family") {
                        return;
                    }
                    for (k, v) in old {
                        match new.get_mut(k) {
                            Some(x) => fill(x, v),
                            None => {
                                new.insert(k.clone(), v.clone());
                            }
                        }
                    }
                }
                (Value::Array(new), Value::Array(old)) if new.len() == old.len() => {
                    new.iter_mut().zip(old).for_each(|(a, b)| fill(a, b));
                }
                _ => {}
            }
        }
        /// Only what is not known. The rest was left out on purpose.
        fn strange(v: &Value, unknown: &[String]) -> Option<Value> {
            match v {
                Value::Object(all) => {
                    let keep = |(k, v): (&String, &Value)| {
                        let own = unknown
                            .iter()
                            .any(|u| u == k || u.ends_with(&format!(": {k}")));
                        let label = k == "kind" || k == "family";
                        if own || label {
                            return Some((k.clone(), v.clone()));
                        }
                        Some((k.clone(), strange(v, unknown)?))
                    };
                    let map: Map<String, Value> = all.iter().filter_map(keep).collect();
                    let some = map.keys().any(|k| k != "kind" && k != "family");
                    some.then_some(Value::Object(map))
                }
                Value::Array(all) => {
                    let each: Vec<_> = all.iter().map(|v| strange(v, unknown)).collect();
                    let some = each.iter().any(Option::is_some);
                    let all = each.into_iter().map(Option::unwrap_or_default);
                    some.then(|| Value::Array(all.collect()))
                }
                _ => None,
            }
        }
        for (k, v) in &old.head.other {
            self.head.other.entry(k).or_insert(v.clone());
        }
        for (k, v) in &old.head.about.other {
            self.head.about.other.entry(k).or_insert(v.clone());
        }
        let Ok((_, unknown)) = old.content() else {
            return;
        };
        if let Some(v) = strange(&old.body, &unknown).filter(|_| !unknown.is_empty()) {
            fill(&mut self.body, &v);
        }
    }

    // ---------------------------------------------------------------- files

    pub fn write(&self, path: &Path, replace: bool) -> Result<()> {
        atomic_file(path, replace, |out| self.write_to(out))
    }
    pub fn write_to(&self, out: &mut impl Write) -> Result<()> {
        let mut body = serde_json::to_vec(&self.body)?;
        body.push(b'\n');
        ensure!(body.len() as u64 <= MAX_HEADER, LARGE);
        let head = Head {
            body: body.len() as u64,
            media: self.media.iter().map(|m| m.bytes).collect(),
            states: self.states.sizes(),
            piece: self.piece.as_ref().map_or(0, |p| p.size),
            ..self.head.clone()
        };
        out.write_all(&line(&head)?)?;
        out.write_all(&body)?;
        for (m, size) in self.media.iter().zip(&head.media) {
            ensure!(m.store(out)? == *size, "A sample changed on the way");
        }
        self.states.write(out)?;
        match &self.piece {
            Some(p) => p.write(out),
            None => Ok(()),
        }
    }
    pub fn read(path: &Path) -> Result<Self> {
        let mut input = BufReader::new(File::open(path)?);
        Self::read_from(&mut input)
    }
    pub fn read_from(input: &mut impl BufRead) -> Result<Self> {
        let head = head(input)?;
        ensure!(head.body <= MAX_HEADER, LARGE);
        let mut body = vec![];
        input.take(head.body).read_to_end(&mut body)?;
        ensure!(body.len() as u64 == head.body, "This preset is cut short");
        let body = serde_json::from_slice(&body).context("Damaged preset")?;
        let mut media = vec![];
        for &size in &head.media {
            ensure!(size <= MAX_MEDIA * 8 + 4096, "A sample is too long");
            let mut file = NamedTempFile::new()?;
            let got = io::copy(&mut input.take(size), &mut file)?;
            ensure!(got == size, "This preset is cut short");
            let path = file.path().to_owned();
            media.push(Arc::new(inspect(&path, Some(file.into_temp_path()))?));
        }
        let states = Store::read(&head.states, input)?;
        let piece = match head.piece {
            0 => None,
            size => Some(Arc::new(whole::Packed::read(input, size)?)),
        };
        Ok(Self {
            head,
            body,
            media,
            states: Arc::new(states),
            piece,
        })
    }
}
fn line(head: &Head) -> Result<Vec<u8>> {
    let mut line = serde_json::to_vec(head)?;
    line.push(b'\n');
    ensure!(
        line.len() as u64 <= MAX_HEAD,
        "This description is too long"
    );
    Ok(line)
}
/// Change what a preset file says about itself. The rest of the file is copied
/// as it is, whatever version wrote it.
pub fn describe(path: &Path, change: impl FnOnce(&mut About)) -> Result<Head> {
    let mut input = BufReader::new(File::open(path)?);
    let mut head = head(&mut input)?;
    change(&mut head.about);
    head.about.tidy();
    ensure!(!head.about.name.is_empty(), "A preset needs a name");
    let first = line(&head)?;
    // On its way to the disk it need not wait for it: the old file is whole
    // until the new one is there.
    swap_file(path, |out| {
        out.write_all(&first)?;
        io::copy(&mut input, out)?;
        Ok(())
    })?;
    Ok(head)
}

impl Rack {
    /// Find the plug-ins of a preset on this computer by the names of their
    /// files. Nothing is started. `trusted` are the files that were approved,
    /// and `there` all others that are installed.
    pub fn locate(&mut self, trusted: &[PathBuf], there: &[PathBuf]) {
        self.plugins_mut(&mut |p| {
            let name = p.path().file_name().map(|n| n.to_owned());
            let same = |x: &&PathBuf| x.file_name().map(|n| n.to_owned()) == name;
            let found = trusted.iter().find(same).or(there.iter().find(same));
            if let Some(path) = found {
                p.relocate(path.clone());
            }
        });
    }
    /// Why it cannot sound as it should on this computer.
    #[cfg(test)]
    pub fn trouble(&self) -> Option<String> {
        self.plugins().iter().find_map(trouble)
    }
}
/// What keeps a plug-in from running here.
pub fn trouble(p: &Plugin) -> Option<String> {
    if p.approved() {
        return None;
    }
    let name = p.name();
    Some(match p.path().is_absolute() && p.path().exists() {
        true => told!("{name} is not approved on this computer", name),
        false => told!("{name} is not installed on this computer", name),
    })
}
/// The same for what a preset says it needs.
pub fn missing(needs: &[Need], trusted: &[PathBuf], there: &[PathBuf]) -> Option<String> {
    let has = |all: &[PathBuf], n: &Need| {
        all.iter()
            .any(|p| p.file_name().is_some_and(|f| f == n.file.as_str()))
    };
    needs.iter().find_map(|n| {
        if has(trusted, n) {
            None
        } else if has(there, n) {
            Some(told!("{name} is not approved on this computer", name = n.name))
        } else {
            Some(told!("{name} is not installed on this computer", name = n.name))
        }
    })
}
/// The files of plug-ins that may run here, and of all that are installed.
pub fn installed() -> (Vec<PathBuf>, Vec<PathBuf>) {
    let all = plugins::candidates().unwrap_or_default();
    let trusted = plugins::approved_files().unwrap_or_default();
    (trusted, all)
}
