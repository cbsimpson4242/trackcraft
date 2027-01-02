// SPDX-License-Identifier: GPL-3.0-or-later
//! The numbered slots of earlier versions. Their files are taken over into the
//! library once, as presets with names, and are left as they are. The controls
//! that save and load a slot go on working: a slot is a name in the user's
//! notes that stands for a preset.
use super::*;
use crate::audio::{instruments, modular, modulation::Modulators, sound};
use session::{
    library::scan,
    notefx,
    preset::{
        content::Content,
        rack::{Rack, Voice},
    },
};

/// The three rows of slots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shelf {
    Sound,
    Instrument,
    Notes,
}
/// What a slot can be asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pull {
    Save,
    Load,
    Next,
}
impl Shelf {
    /// The name of a slot in the notes, which was the name of its file.
    fn key(self, slot: usize) -> String {
        let name = match self {
            Self::Sound => "Sound",
            Self::Instrument => "Instrument",
            Self::Notes => "Notes",
        };
        format!("{name}-{:02}", slot + 1)
    }
}
pub const SLOTS: usize = 32;

/// One file of an earlier version.
struct Moved {
    /// Its folder and name, so that it is never taken over again.
    file: String,
    slot: Option<String>,
    /// The preset that it is now, or what is wrong with it.
    to: Result<PathBuf>,
}
/// Folders and favorites of the file list of earlier versions.
#[derive(Default, serde::Deserialize)]
#[serde(default)]
struct Listed {
    folders: Vec<PathBuf>,
    favorites: Vec<PathBuf>,
}
#[derive(Default)]
struct Import {
    all: Vec<Moved>,
    listed: Option<Listed>,
}
#[derive(Default)]
pub struct Slots {
    work: Option<JoinHandle<Import>>,
}
impl Slots {
    pub(in crate::studio) fn active(&self) -> bool {
        self.work.is_some()
    }
}

pub(in crate::studio) fn of_sound(
    p: sound::Patch,
    modulation: Modulators,
    device: bool,
) -> Content {
    let rack = Rack {
        sound: p,
        modulation,
        ..Rack::default()
    };
    Content::Rack(
        if device { Kind::Device } else { Kind::Chain },
        Box::new(rack),
    )
}
pub(in crate::studio) fn of_voice(patch: instruments::Patch, bank: session::bank::Bank) -> Content {
    let kind = match patch.kind {
        instruments::Kind::Drums => Kind::Kit,
        _ => Kind::Instrument,
    };
    let rack = Rack {
        voice: Some(Voice::Collected(Box::new(patch), bank)),
        ..Rack::default()
    };
    Content::Rack(kind, Box::new(rack))
}
pub(in crate::studio) fn of_notes(notes: notefx::Chain) -> Content {
    let kind = match notes.0.len() {
        1 => Kind::Notes,
        _ => Kind::Chain,
    };
    let rack = Rack {
        notes,
        ..Rack::default()
    };
    Content::Rack(kind, Box::new(rack))
}
pub(in crate::studio) fn of_patch(p: modular::Patch) -> Content {
    let rack = Rack {
        modular: p,
        ..Rack::default()
    };
    Content::Rack(Kind::Patch, Box::new(rack))
}
/// The slot page for one device wrote nothing but that device.
fn lone(p: &sound::Patch) -> bool {
    let mut rest = p.clone();
    rest.modules.clear();
    let plain = sound::Patch {
        enabled: p.enabled,
        ..sound::Patch::default()
    };
    p.modules.len() == 1 && rest == plain
}

/// Write a preset under this name, or the next one that is free. A file that
/// says the same already is taken as it is, as when the last start ended
/// before it was noted.
fn add(folder: &Path, about: &About, content: &Content) -> Result<PathBuf> {
    let kind = content.kind();
    for n in 1..1000 {
        let mut about = about.clone();
        if n > 1 {
            about.name = told!("{name} {n}", name = about.name, n);
        }
        let path = keep::path_for(folder, kind, &about.name);
        if path.exists() {
            let mut new = vec![];
            Preset::new(about, content)?.write_to(&mut new)?;
            if std::fs::read(&path).is_ok_and(|old| old == new) {
                return Ok(path);
            }
            continue;
        }
        keep::write(&path, about, content, false)?;
        return Ok(path);
    }
    bail!("There are too many presets called {name}", name = about.name)
}
/// Take over whatever is in the folders of earlier versions and is not in
/// `known`.
fn import(old: &Path, folder: &Path, known: &BTreeSet<String>, creator: &str) -> Vec<Moved> {
    let mut out = vec![];
    let mut take =
        |dir: &str, path: PathBuf, slot, read: &dyn Fn() -> Result<(String, Content)>| {
            let file = path.file_name().unwrap_or_default().to_string_lossy();
            let file = format!("{dir}/{file}");
            if known.contains(&file) || !path.is_file() {
                return;
            }
            let to = read().and_then(|(name, content)| {
                let mut about = About::named(&name);
                about.creator = creator.into();
                about.tags = vec!["Imported".into()];
                let made = path.metadata().and_then(|m| m.modified()).ok();
                let since = made.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
                about.date = lib::day(since.map_or(0, |d| d.as_secs()));
                add(folder, &about, &content)
            });
            out.push(Moved { file, slot, to });
        };
    for n in 0..SLOTS {
        let dir = old.join("Sounds");
        let key = Some(Shelf::Sound.key(n));
        take(
            "Sounds",
            super::super::sound::slot_path(&dir, n),
            key,
            &|| {
                let (p, movers) = super::super::sound::recall(&dir, n)?;
                let one = lone(&p);
                let name = match (one, p.modules.first()) {
                    (true, Some(m)) => told!("{what} slot {number}", what = m.title(), number = n + 1),
                    _ => told!("Sound slot {number}", number = n + 1),
                };
                Ok((name, of_sound(p, movers, one)))
            },
        );
        let dir = old.join("Instruments");
        // The one with samples was loaded where there are both.
        let [plain, project] = super::super::midi::instrument::slot_paths(&dir, n);
        let both = project.is_file();
        let slot = |other: bool| (both == other).then(|| Shelf::Instrument.key(n));
        let read = |whole: bool| {
            let (p, bank) = match whole {
                true => super::super::midi::instrument::recall(&dir, n)?,
                false => (
                    super::super::midi::instrument::recall_plain(&dir, n)?,
                    vec![],
                ),
            };
            let name = match p.name.as_str() {
                "" => told!("{kind} slot {number}", kind = p.kind.name(), number = n + 1),
                name => name.to_string(),
            };
            Ok((name, of_voice(p, bank)))
        };
        take("Instruments", project, slot(true), &|| read(true));
        take("Instruments", plain, slot(false), &|| read(false));
        let dir = old.join("NoteEffects");
        let key = Some(Shelf::Notes.key(n));
        take(
            "NoteEffects",
            super::super::midi::notefx::slot_path(&dir, n),
            key,
            &|| {
                let chain = super::super::midi::notefx::recall(&dir, n)?;
                Ok((told!("Note effects slot {number}", number = n + 1), of_notes(chain)))
            },
        );
    }
    let list = std::fs::read_dir(old.join("Patches")).into_iter().flatten();
    let mut patches: Vec<PathBuf> = list.flatten().map(|e| e.path()).collect();
    patches.retain(|p| p.extension().is_some_and(|e| e == "json"));
    patches.sort();
    for path in patches.into_iter().take(2000) {
        let of = path.clone();
        take("Patches", path, None, &|| {
            Ok((lib::stem(&of), of_patch(super::super::patch::recall(&of)?)))
        });
    }
    out
}

impl Studio {
    /// Slots are presets in the library now. Without a folder for them they
    /// are files of their own, as before.
    pub(in crate::studio) fn slots_on(&self) -> bool {
        self.library_folder().is_some()
    }
    fn slot_path(&self, shelf: Shelf, slot: usize) -> Option<PathBuf> {
        let id = self.browser.book.slots.get(&shelf.key(slot % SLOTS))?;
        scan::path_of(self.library_folder().as_deref(), id)
    }
    pub(in crate::studio) fn slot_used(&self, shelf: Shelf, slot: usize) -> bool {
        self.slot_path(shelf, slot).is_some_and(|p| p.is_file())
    }
    pub(in crate::studio) fn slot_next(&self, shelf: Shelf, from: usize) -> Result<usize> {
        let mut all = (0..SLOTS).map(|n| (from + n) % SLOTS);
        all.find(|s| !self.slot_used(shelf, *s))
            .context("Every slot is in use")
    }
    /// Write a preset and have the slot stand for it.
    pub(in crate::studio) fn slot_save(
        &mut self,
        shelf: Shelf,
        slot: usize,
        name: &str,
        content: &Content,
    ) -> Result<()> {
        let slot = slot % SLOTS;
        ensure!(
            !self.slot_used(shelf, slot),
            "Slot {slot} is in use. Choose another",
            slot = slot + 1
        );
        let folder = self
            .library_folder()
            .context("Choose a library folder first")?;
        self.hosted_flush();
        let mut about = About::named(name);
        about.creator = self.prefs.set.browser.creator.clone();
        about.date = lib::day(lib::now());
        let mut content = content.clone();
        self.ports_name(&mut content);
        let path = add(&folder, &about, &content)?;
        let id = scan::id_of(Some(&folder), &path);
        self.browser.note(|b| b.slots.insert(shelf.key(slot), id));
        self.status = said!(
            "Slot {slot} is the preset {what} in your library",
            slot = slot + 1,
            what = lib::stem(&path)
        );
        self.library_look(vec![path]);
        Ok(())
    }
    /// The devices that a slot stands for. A preset that has none of the right
    /// sort is refused, so nothing is lost by a wrong one.
    pub(in crate::studio) fn slot_load(&self, shelf: Shelf, slot: usize) -> Result<Rack> {
        let slot = slot % SLOTS;
        let path = self.slot_path(shelf, slot).filter(|p| p.is_file());
        let path = path.with_context(|| told!("Slot {slot} is empty", slot = slot + 1))?;
        let (content, _) = Preset::read(&path)?.content()?;
        let mut content = self.ports_find(content);
        let what = content.kind();
        let rack = content.rack_mut().map(std::mem::take).unwrap_or_default();
        let right = match shelf {
            Shelf::Sound => rack.sound != sound::Patch::default(),
            Shelf::Instrument => matches!(rack.voice, Some(Voice::Collected(..))),
            Shelf::Notes => !rack.notes.is_empty(),
        };
        ensure!(
            right,
            "Slot {slot} stands for a preset of another kind: {what}",
            slot = slot + 1,
            what = lang::lower(what.name())
        );
        let mut rack = rack;
        if !rack.plugins().is_empty() {
            let (trusted, there) = preset::installed();
            rack.locate(&trusted, &there);
            // Nothing starts without approval.
            for m in &mut rack.sound.modules {
                let held = |m: &sound::Module| {
                    m.hosted
                        .as_ref()
                        .is_some_and(|p| preset::trouble(p).is_some())
                };
                m.on &= !held(m);
                for m in m.chains.iter_mut().flatten() {
                    m.on &= !held(m);
                }
            }
        }
        Ok(rack)
    }

    /// Take over what earlier versions have saved.
    pub(in crate::studio) fn slots_import(
        &mut self,
        old: Option<PathBuf>,
        listed: Option<PathBuf>,
    ) {
        let Some(folder) = self.library_folder() else {
            return;
        };
        let (book, set) = (self.browser.book.clone(), &self.prefs.set.browser);
        let creator = set.creator.clone();
        self.browser.slots.work = Some(std::thread::spawn(move || {
            let read = |p: PathBuf| {
                let data = std::fs::read(p).ok()?;
                serde_json::from_slice(&data).ok()
            };
            Import {
                all: old.map_or(vec![], |old| {
                    import(&old, &folder, &book.imported, &creator)
                }),
                listed: listed
                    .filter(|_| !book.settled)
                    .map(|p| read(p).unwrap_or_default()),
            }
        }));
    }
    pub(in crate::studio) fn slots_tick(&mut self) {
        let work = self.browser.slots.work.take_if(|w| w.is_finished());
        let Some(Ok(done)) = work.map(JoinHandle::join) else {
            return;
        };
        if let Some(listed) = done.listed {
            let folders: Vec<_> = listed
                .folders
                .into_iter()
                .filter(|f| f.is_absolute())
                .collect();
            if !folders.is_empty() {
                let mut left = 0;
                self.prefer(|s| {
                    for f in folders {
                        let mine = &mut s.browser.folders;
                        if mine.contains(&f) {
                            continue;
                        }
                        match mine.len() < MAX_FOLDERS {
                            true => mine.push(f),
                            false => left += 1,
                        }
                    }
                });
                if left > 0 {
                    self.status =
                        said!("Up to {MAX_FOLDERS} folders. {left} more were left out", MAX_FOLDERS, left);
                }
                self.browser_moved();
            }
            let own = self.library_folder();
            self.browser.note(|book| {
                for f in &listed.favorites {
                    book.mark(&scan::id_of(own.as_deref(), f)).favourite = true;
                }
                book.settled = true;
            });
        }
        if done.all.is_empty() {
            return;
        }
        let own = self.library_folder();
        let (mut files, mut bad) = (vec![], vec![]);
        self.browser.note(|book| {
            for m in done.all {
                match m.to {
                    Ok(path) => {
                        if let Some(slot) = m.slot {
                            book.slots.insert(slot, scan::id_of(own.as_deref(), &path));
                        }
                        book.imported.insert(m.file);
                        files.push(path);
                    }
                    // Tried again next time: the folder may be full or away.
                    Err(e) if e.downcast_ref::<std::io::Error>().is_some() => bad.push(m.file),
                    Err(_) => {
                        book.imported.insert(m.file.clone());
                        bad.push(m.file);
                    }
                }
            }
        });
        let n = files.len();
        self.library_look(files);
        self.status = said!(
            "{what} from earlier versions in your library",
            what = arrange::count(n, "sound")
        );
        if let Some(first) = bad.first() {
            self.status += &told!("   •   {bad} could not be read, such as {first}", bad = bad.len(), first);
        }
    }
}
