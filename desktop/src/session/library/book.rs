// SPDX-License-Identifier: GPL-3.0-or-later
//! What the user keeps about the things in the library. Presets of the user
//! carry their own description in their files. What has no place for one, such
//! as a sample or a factory setting, has it here.
use super::{query::Filter, *};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

/// Words about something that cannot hold them itself. None leaves them as
/// they are.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Words {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub creator: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rating: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tempo: Option<f32>,
}
impl Words {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
    pub fn lay_over(&self, to: &mut About) {
        fn lay<T: Clone>(from: &Option<T>, to: &mut T) {
            if let Some(x) = from {
                to.clone_from(x);
            }
        }
        lay(&self.category, &mut to.category);
        lay(&self.tags, &mut to.tags);
        lay(&self.creator, &mut to.creator);
        lay(&self.comment, &mut to.comment);
        lay(&self.rating, &mut to.rating);
        lay(&self.key, &mut to.key);
        lay(&self.tempo, &mut to.tempo);
    }
    /// What `new` says otherwise than `old`.
    pub fn learn(&mut self, old: &About, new: &About) {
        fn learn<T: Clone + PartialEq>(to: &mut Option<T>, old: &T, new: &T) {
            if old != new {
                *to = Some(new.clone());
            }
        }
        learn(&mut self.category, &old.category, &new.category);
        learn(&mut self.tags, &old.tags, &new.tags);
        learn(&mut self.creator, &old.creator, &new.creator);
        learn(&mut self.comment, &old.comment, &new.comment);
        learn(&mut self.rating, &old.rating, &new.rating);
        learn(&mut self.key, &old.key, &new.key);
        learn(&mut self.tempo, &old.tempo, &new.tempo);
    }
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mark {
    #[serde(skip_serializing_if = "not")]
    pub favourite: bool,
    #[serde(skip_serializing_if = "none")]
    pub uses: u32,
    /// Seconds since 1970.
    #[serde(skip_serializing_if = "never")]
    pub used: u64,
    #[serde(skip_serializing_if = "Words::is_empty")]
    pub about: Words,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}
fn not(x: &bool) -> bool {
    !x
}
fn none(x: &u32) -> bool {
    *x == 0
}
fn never(x: &u64) -> bool {
    *x == 0
}
/// Things under one name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Collection {
    pub name: String,
    /// Picked by hand.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub items: BTreeSet<String>,
    /// Whatever this search finds, in place of things picked by hand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search: Option<Filter>,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}
impl Collection {
    pub fn smart(&self) -> bool {
        self.search.is_some()
    }
}
/// A preset that a plug-in of a file has told of when it ran.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Offer {
    pub file: PathBuf,
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub instrument: bool,
    #[serde(default)]
    pub presets: Vec<plugins::presets::Preset>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Book {
    pub marks: BTreeMap<String, Mark>,
    pub collections: Vec<Collection>,
    /// Which preset stands for a numbered slot of earlier versions, as in
    /// `Sound-03`.
    pub slots: BTreeMap<String, String>,
    /// Slot files that were taken over, by name. None is taken over twice.
    pub imported: BTreeSet<String>,
    /// Plug-ins that were running here, with the presets they offer.
    pub offers: Vec<Offer>,
    /// Favourites of the file list of earlier versions were taken over.
    pub settled: bool,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}
/// The largest file that is read.
const MAX_BOOK: u64 = 256 << 20;
pub const MAX_COLLECTIONS: usize = 1000;
impl Book {
    /// What is in the file. One that is not there is an empty book, and one
    /// that cannot be read is an error, so that nobody writes over it.
    pub fn load(path: &Path) -> Result<Self> {
        if !path.try_exists()? {
            return Ok(Self::default());
        }
        let read = || -> Result<Self> {
            ensure!(path.metadata()?.len() < MAX_BOOK, "File too large");
            Ok(serde_json::from_slice(&fs::read(path)?)?)
        };
        read().with_context(|| told!("Library notes unreadable: {path}", path = path.display()))
    }
    pub fn save(&self, path: &Path) -> Result<()> {
        fs::create_dir_all(path.parent().context("Missing settings folder")?)?;
        atomic_file(path, true, |file| {
            let mut out = std::io::BufWriter::new(file);
            serde_json::to_writer(&mut out, self)?;
            Ok(out.flush()?)
        })
    }
    pub fn mark(&mut self, id: &str) -> &mut Mark {
        self.marks.entry(id.into()).or_default()
    }
    /// Notes that say nothing need no room.
    pub fn tidy(&mut self, id: &str) {
        if self.marks.get(id) == Some(&Mark::default()) {
            self.marks.remove(id);
        }
    }
    pub fn collection(&self, name: &str) -> Option<&Collection> {
        self.collections.iter().find(|c| c.name == name)
    }
    /// A new collection, or the search of one that is there already.
    pub fn collect(&mut self, name: &str, search: Option<Filter>) -> Result<()> {
        let name = name.trim();
        ensure!(!name.is_empty(), "Type a name first");
        if let Some(c) = self.collections.iter_mut().find(|c| c.name == name) {
            ensure!(
                c.smart() && search.is_some(),
                "There is a collection of this name"
            );
            c.search = search;
            return Ok(());
        }
        ensure!(
            self.collections.len() < MAX_COLLECTIONS,
            "There are too many collections"
        );
        self.collections.push(Collection {
            name: name.into(),
            items: BTreeSet::new(),
            search,
            other: Map::new(),
        });
        self.collections
            .sort_by_cached_key(|c| (lang::order(&c.name), c.name.clone()));
        Ok(())
    }
    /// A file has another name now.
    pub fn renamed(&mut self, old: &str, new: &str) {
        if let Some(m) = self.marks.remove(old) {
            self.marks.insert(new.into(), m);
        }
        for c in &mut self.collections {
            if c.items.remove(old) {
                c.items.insert(new.into());
            }
        }
        let slots = self.slots.values_mut().filter(|v| *v == old);
        slots.for_each(|v| *v = new.into());
    }
}
