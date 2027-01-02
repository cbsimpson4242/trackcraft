// SPDX-License-Identifier: GPL-3.0-or-later
//! Pages of remote controls for every device of a kind. They belong to the user
//! and not to a project, and are kept in one file beside the other settings of
//! controllers. Every device of the kind that has no pages of its own shows
//! them. Settings are written down without the number of the device, and get
//! that of the one at hand when they are shown.
use super::*;
use serde::{Deserialize, Serialize};

/// A kind of device: how the file calls it, and how people do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kind {
    pub id: String,
    pub name: String,
}
/// The pages of one kind.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    kind: String,
    /// What it was called, for whoever reads the file.
    #[serde(default)]
    name: String,
    pages: Book,
}
#[derive(Default, Serialize, Deserialize)]
struct File {
    kinds: Vec<serde_json::Value>,
}
#[derive(Debug, Default)]
pub struct Kinds {
    all: Vec<Entry>,
    /// What another version of the program wrote. It stays in the file.
    foreign: Vec<serde_json::Value>,
}
impl Kinds {
    fn read(path: &Path) -> Result<Self> {
        let text = match std::fs::read(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e.into()),
        };
        let file: File = serde_json::from_slice(&text)?;
        let mut out = Self::default();
        for v in file.kinds {
            match serde_json::from_value::<Entry>(v.clone()) {
                Ok(e) if e.pages.valid() && out.of(&e.kind).is_empty() => out.all.push(e),
                _ => out.foreign.push(v),
            }
        }
        Ok(out)
    }
    fn write(&self, path: &Path) -> Result<()> {
        let mut kinds = vec![];
        for e in &self.all {
            kinds.push(serde_json::to_value(e)?);
        }
        kinds.extend(self.foreign.iter().cloned());
        std::fs::create_dir_all(path.parent().context("Missing settings folder")?)?;
        session::atomic_file(path, true, |file| {
            Ok(serde_json::to_writer_pretty(file, &File { kinds })?)
        })
    }
    fn of(&self, kind: &str) -> &[Page] {
        let mine = self.all.iter().find(|e| e.kind == kind);
        mine.map_or(&[], |e| &e.pages.0)
    }
}

/// Numbers by which a device is known on its track, which say nothing about
/// another one of the same kind.
fn bare(p: &Param) -> Option<Param> {
    let mut p = p.clone();
    match &mut p {
        Param::Module { module, .. } | Param::Hosted { module, .. } => *module = 0,
        Param::Notes { effect, .. } => *effect = 0,
        Param::Insert { device, .. } => *device = 0,
        Param::Player { id, .. } | Param::Plugin { id, .. } => {
            return Some(Param::Hosted { module: 0, id: *id })
        }
        Param::Instrument(_) | Param::Patch { .. } | Param::Rig(_) => {}
        // Zones, chains and nodes are there in one device only.
        _ => return None,
    }
    Some(p)
}
/// The same setting on the device in a place.
fn dressed(p: &Param, place: Place, plugin: Option<&str>) -> Option<Param> {
    let mut p = p.clone();
    match (&mut p, place) {
        (Param::Module { module, .. } | Param::Hosted { module, .. }, Place::Module(id)) => {
            *module = id
        }
        (Param::Hosted { id, .. }, Place::Player(at)) => {
            return Some(Param::Player { at, id: *id })
        }
        (Param::Hosted { id, .. }, Place::Plugin) => {
            let plugin = plugin?.into();
            return Some(Param::Plugin { plugin, id: *id });
        }
        (Param::Notes { effect, .. }, Place::Notes(id)) => *effect = id,
        (Param::Insert { device, .. }, Place::Insert(id)) => *device = id,
        (Param::Instrument(_) | Param::Patch { .. }, Place::Instrument) => {}
        (Param::Rig(_), Place::Container) => {}
        _ => return None,
    }
    Some(p)
}

impl Studio {
    /// Only the program itself calls this, as `load_control`.
    pub(in crate::studio::control) fn kinds_load(&mut self) {
        let Some(path) = self.kinds_file() else {
            return;
        };
        match Kinds::read(&path) {
            Ok(all) => self.control.kinds = all,
            Err(e) => {
                // Kept as it is until something new is stored.
                let _ = std::fs::copy(&path, path.with_extension("json.old"));
                self.status = said!("Pages for kinds of devices could not be read   •   {e:#}", e);
            }
        }
    }
    fn kinds_file(&self) -> Option<PathBuf> {
        Some(self.control.folder.as_ref()?.join("remotes.json"))
    }
    /// The kind of a device. None for those of which no two are alike: patches,
    /// modulators, instruments outside of the computer and the project.
    pub(in crate::studio) fn kind_of(&self, track: usize, place: Place) -> Option<Kind> {
        let l = &self.now.session.tracks.get(track)?.lane;
        if let Some(p) = guest_of(l, place) {
            return Some(Kind {
                id: format!("plugin:{}", p.id()),
                name: p.name(),
            });
        }
        let (way, place) = place.split();
        let l = l.within(way.path())?;
        match place {
            Place::Instrument => {
                let s = l.sequence.as_ref()?;
                match &s.patch {
                    Some(p) => word("instrument", &p.kind, p.kind.name()),
                    None => word("classic", &s.instrument, &format!("{:?}", s.instrument)),
                }
            }
            Place::Notes(id) => {
                let at = auto::note_ids(l).iter().position(|x| *x == id)?;
                let kind = l.sequence.as_ref()?.fx.all().get(at)?.kind;
                word("notes", &kind, kind.name())
            }
            Place::Module(id) => {
                let kind = l.sound.module(l.sound.index_of(id)?)?.kind;
                word("sound", &kind, kind.name())
            }
            Place::Insert(id) => {
                let at = auto::device_ids(l).iter().position(|x| *x == id)?;
                let fx = l.chain.get(at)?.fx;
                word("insert", &fx, &format!("{fx:?}"))
            }
            Place::Container => {
                let rig = l.rig.as_ref()?;
                word("container", &rig.kind, &rig.title())
            }
            _ => None,
        }
    }
    /// Whether there are pages for the kind of a device.
    pub(super) fn kind_known(&self, track: usize, place: Place) -> bool {
        if self.control.kinds.all.is_empty() {
            return false;
        }
        let kind = self.kind_of(track, place);
        kind.is_some_and(|k| !self.control.kinds.of(&k.id).is_empty())
    }
    /// The pages for the kind of a device, with the settings of this one. A
    /// setting that this one does not have leaves its place empty.
    pub(super) fn kind_pages(&self, track: usize, place: Place) -> Vec<Page> {
        if self.control.kinds.all.is_empty() {
            return vec![];
        }
        let Some(kind) = self.kind_of(track, place) else {
            return vec![];
        };
        let l = &self.now.session.tracks[track].lane;
        let plugin = guest_of(l, place).map(|p| p.id().to_string());
        let (way, own) = place.split();
        let mut out = self.control.kinds.of(&kind.id).to_vec();
        for page in &mut out {
            page.module = module_of(place);
            for slot in &mut page.slots {
                let there = slot
                    .as_ref()
                    .and_then(|s| dressed(&s.param, own, plugin.as_deref()));
                *slot = slot.take().zip(there).map(|(s, p)| Slot {
                    param: p.under(way),
                    ..s
                });
            }
        }
        out
    }
    /// Keep other pages for the kind of a device. None are as good as none
    /// made. Returns how many places cannot be said for a whole kind.
    pub(in crate::studio::control) fn kind_store(
        &mut self,
        track: usize,
        place: Place,
        mut pages: Vec<Page>,
    ) -> Result<usize> {
        let kind = self.kind_of(track, place).context(ALONE)?;
        let way = place.split().0;
        let mut lost = 0;
        for page in &mut pages {
            page.module = 0;
            for slot in &mut page.slots {
                let there = slot.as_ref().and_then(|s| bare(&*s.param.past(way)?));
                lost += usize::from(slot.is_some() && there.is_none());
                *slot = slot.take().zip(there).map(|(s, param)| Slot {
                    param,
                    of: None,
                    ..s
                });
            }
        }
        let pages = Book(pages);
        ensure!(pages.valid(), "This kind of device has too many pages");
        let all = &mut self.control.kinds.all;
        let before = all.clone();
        all.retain(|e| e.kind != kind.id);
        if !pages.is_empty() {
            all.push(Entry {
                kind: kind.id,
                name: kind.name,
                pages,
            });
        }
        if let Some(path) = self.kinds_file() {
            if let Err(e) = self.control.kinds.write(&path) {
                self.control.kinds.all = before;
                return Err(e.context("Pages for a kind of device could not be saved"));
            }
        }
        // Scripts and the network ask for the pages again.
        self.control.kinds_at += 1;
        Ok(lost)
    }
}
pub(super) const ALONE: &str = "No two of these are alike, so there are no pages for their kind";

/// The kind with the name that it has in files.
fn word(family: &str, kind: &impl Serialize, name: &str) -> Option<Kind> {
    match serde_json::to_value(kind).ok()? {
        serde_json::Value::String(word) => Some(Kind {
            id: format!("{family}:{word}"),
            name: name.into(),
        }),
        _ => None,
    }
}
