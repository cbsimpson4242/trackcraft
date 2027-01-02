// SPDX-License-Identifier: GPL-3.0-or-later
//! Sets of keys with a name, and their form as a file.
//!
//! The keys in force are those of `keys.json`, which also says which set they
//! are from. All sets are in `key-sets.json` beside it. The set in use follows
//! every change to its keys. Keys without a name are kept as a set of their own
//! before another one takes their place, so changing sets loses nothing.
//!
//! A set in a file of its own is plain text, with a line for each key:
//! ```text
//! TrackCraft shortcuts 1
//! Program: 0.3.0
//! Name: Left hand
//!
//! transport.play = F13
//! transport.play = Ctrl+P
//! edit.split =
//! ```
//! Only actions that differ from the program are in it, and one with nothing
//! behind it has no key. Such a file may come from anywhere, so it is checked
//! against every rule of the registry before any of it is used.
use crate::lang;
use super::*;
use std::{fs::File, io::Read as _};

/// Most sets, and letters in the name of one.
pub const MOST_SETS: usize = 64;
pub const LONGEST: usize = 40;
/// What the keys of the program are called among the sets.
pub const PROGRAM: &str = "Keys of the program";
/// Keys that had no name when another set was chosen.
const OWN: &str = "Own keys";
const TITLE: &str = "TrackCraft shortcuts ";
const FORM: u32 = 1;
const LARGEST_SHELF: u64 = 1 << 24;

/// All sets, as their file has them.
#[derive(Default)]
pub struct Shelf {
    all: BTreeMap<String, Map<String, Value>>,
    /// The file has something that would be lost. Keep a copy of it first.
    keep: bool,
}
/// A set from a file that passed every check.
#[derive(Debug)]
pub struct Set {
    pub name: String,
    own: BTreeMap<String, Vec<Chord>>,
    /// Actions that this version does not know, which were left out.
    pub left: usize,
}

/// A name that a set can have.
pub fn name(text: &str) -> Result<&str> {
    let text = text.trim();
    ensure!(!text.is_empty(), "Type a name first");
    ensure!(
        text.chars().count() <= LONGEST,
        "A name has up to {LONGEST} letters",
        LONGEST);
    ensure!(
        !text.chars().any(char::is_control),
        "A name has letters, digits and signs only"
    );
    ensure!(!same(text, PROGRAM), "The keys of the program have this name");
    Ok(text)
}
fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

impl Keymap {
    fn shelf_path(&self) -> Option<PathBuf> {
        Some(self.path.as_ref()?.with_file_name("key-sets.json"))
    }
    /// The sets as they are now. Another window may have changed them.
    fn shelf_read(&mut self) {
        let Some(path) = self.shelf_path() else {
            return;
        };
        let data = match std::fs::metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                self.shelf = Shelf::default();
                return;
            }
            Ok(m) if m.is_file() && m.len() <= LARGEST_SHELF => std::fs::read(&path).ok(),
            _ => None,
        };
        let value = data.and_then(|d| serde_json::from_slice::<Value>(&d).ok());
        let Some(Value::Object(sets)) = value.as_ref().and_then(|v| v.get("sets")) else {
            // Unreadable now, but this window still knows good ones.
            self.shelf.keep = true;
            return;
        };
        let newer = value.as_ref().and_then(|v| v.get("version")?.as_u64()) != Some(VERSION);
        self.shelf = Shelf {
            all: BTreeMap::new(),
            keep: newer,
        };
        for (title, keys) in sets {
            match (name(title), keys) {
                (Ok(n), Value::Object(keys)) if self.shelf.all.len() < MOST_SETS => {
                    self.shelf.all.insert(n.into(), keys.clone());
                }
                _ => self.shelf.keep = true,
            }
        }
    }
    fn shelf_write(&mut self) -> Result<()> {
        let Some(path) = self.shelf_path() else {
            return Ok(());
        };
        let mut write = || -> Result<()> {
            std::fs::create_dir_all(path.parent().context("Missing settings folder")?)?;
            if self.shelf.keep && path.is_file() {
                std::fs::copy(&path, path.with_extension("json.bak"))?;
                self.shelf.keep = false;
            }
            let data = json!({ "version": VERSION, "sets": self.shelf.all });
            session::atomic_file(&path, true, |f| Ok(serde_json::to_writer_pretty(f, &data)?))
        };
        write().with_context(|| told!("Shortcut sets not saved in {path}", path = path.display()))
    }
    /// The set in use gets the keys as they are now.
    pub(super) fn keep_set(&mut self) -> Result<()> {
        let Some(name) = self.set.clone() else {
            return Ok(());
        };
        self.shelf_read();
        let keys = self.written();
        if self.shelf.all.get(&name) == Some(&keys) {
            return Ok(());
        }
        self.shelf.all.insert(name, keys);
        self.shelf_write()
    }
    /// Read the names again, for a list that shows them.
    pub fn sets_again(&mut self) {
        self.refresh();
        self.shelf_read();
    }
    /// Every set by name, with how many actions have other keys in it.
    pub fn sets(&self) -> Vec<(&str, usize)> {
        let all = self.shelf.all.iter();
        all.map(|(name, keys)| {
            let n = match self.set.as_ref() == Some(name) {
                true => self.changes(),
                false => keys.keys().filter(|id| registry().find(id).is_some()).count(),
            };
            (name.as_str(), n)
        })
        .collect()
    }
    /// The set in use. None for the keys of the program, and for changed ones
    /// that have no name yet.
    pub fn set(&self) -> Option<&str> {
        self.set.as_deref()
    }
    /// What the keys in use are called.
    pub fn set_name(&self) -> lang::Name<'_> {
        match &self.set {
            Some(name) => lang::Name::Own(name),
            None if self.own.is_empty() => lang::Name::Word(PROGRAM),
            None => lang::Name::Word("Without a name"),
        }
    }
    fn known(&self, name: &str) -> bool {
        self.shelf.all.keys().any(|k| same(k, name))
    }
    /// A name like this that no set has.
    pub fn free_name(&self, like: &str) -> String {
        if !self.known(like) && !same(like, PROGRAM) {
            return like.into();
        }
        // Cut before the number, so that it always fits.
        let base: String = like.chars().take(LONGEST - 4).collect();
        let next = (2..).map(|n| format!("{} {n}", base.trim_end()));
        next.into_iter().find(|n| !self.known(n)).unwrap_or_default()
    }
    fn room(&self) -> Result<()> {
        let n = self.shelf.all.len();
        ensure!(n < MOST_SETS, "There are {MOST_SETS} sets already. Delete one first", MOST_SETS);
        Ok(())
    }
    /// Keep the keys in use as a set of this name, and go on with that.
    pub fn save_set(&mut self, title: &str) -> Result<()> {
        let title = name(title)?.to_string();
        self.sets_again();
        ensure!(!self.known(&title), "There is a set of this name already");
        self.room()?;
        self.set = Some(title);
        self.save()
    }
    pub fn rename_set(&mut self, title: &str) -> Result<()> {
        let title = name(title)?.to_string();
        self.sets_again();
        let old = self.set.clone().context(NAMELESS)?;
        ensure!(
            same(&old, &title) || !self.known(&title),
            "There is a set of this name already"
        );
        self.shelf.all.remove(&old);
        self.shelf.all.insert(title.clone(), self.written());
        self.shelf_write()?;
        self.set = Some(title);
        self.save()
    }
    /// Delete the set in use, and go back to the keys of the program.
    pub fn delete_set(&mut self) -> Result<String> {
        self.sets_again();
        let old = self.set.clone().context(NAMELESS)?;
        self.shelf.all.remove(&old);
        self.shelf_write()?;
        self.reset_all()?;
        Ok(old)
    }
    /// Before other keys come: those in use stay with their set, or get one.
    /// The name of a new one is told.
    fn leave_set(&mut self) -> Result<Option<String>> {
        self.sets_again();
        if self.set.is_some() {
            self.keep_set()?;
            return Ok(None);
        }
        if self.own.is_empty() {
            return Ok(None);
        }
        self.room()?;
        let name = self.free_name(OWN);
        let keys = self.written();
        self.shelf.all.insert(name.clone(), keys);
        self.shelf_write()?;
        Ok(Some(name))
    }
    /// Use the keys of a set, or those of the program. Told is the name that
    /// keys without one were given.
    pub fn use_set(&mut self, title: Option<&str>) -> Result<Option<String>> {
        let kept = self.leave_set()?;
        let Some(title) = title else {
            self.reset_all()?;
            return Ok(kept);
        };
        let keys = self.shelf.all.get(title).context("This set is gone")?;
        let read = Self::understand(keys);
        (self.own, self.stale) = (read.own, read.stale);
        self.set = Some(title.into());
        self.settle();
        self.save()?;
        Ok(kept)
    }

    // ------------------------------------------------------ files of a set

    /// The keys in use as the text of a file.
    pub fn text(&self) -> String {
        let name = match &self.set {
            Some(name) => name,
            None => say("Shortcuts"),
        };
        let version = env!("CARGO_PKG_VERSION");
        let mut out = format!("{TITLE}{FORM}\nProgram: {version}\nName: {name}\n\n");
        out += "# Actions with other keys than the program has. A line for each key,\n";
        out += "# and nothing behind an action that has none.\n";
        for (c, keys) in registry().list.iter().zip(&self.live) {
            if *keys == c.defaults {
                continue;
            }
            if keys.is_empty() {
                out += &told!("{id} =\n", id = c.id);
            }
            for k in keys {
                out += &format!("{id} = {k}\n", id = c.id);
            }
        }
        out
    }
    pub fn write_set(&self, path: &Path) -> Result<()> {
        use std::io::Write;
        // Keys from an older version may break a rule that is newer.
        Set::parse(&self.text(), "").context("Give one of these another key first")?;
        ensure!(!path.exists(), "There is a file of this name already");
        let text = self.text();
        session::atomic_file(path, false, |f| Ok(f.write_all(text.as_bytes())?))
    }
    /// Add a set from a file and use it. If anything in it is wrong, nothing
    /// changes.
    pub fn read_set(&mut self, path: &Path) -> Result<(Set, Option<String>)> {
        let file = std::fs::metadata(path).context("This file cannot be read")?;
        ensure!(file.is_file(), "This is not a file");
        ensure!(file.len() <= LARGEST, "This file is too large for shortcuts");
        let mut data = vec![];
        let from = File::open(path).context("This file cannot be read")?;
        from.take(LARGEST + 1).read_to_end(&mut data)?;
        ensure!(data.len() as u64 <= LARGEST, "This file is too large for shortcuts");
        let text = String::from_utf8(data).ok();
        let text = text.context("This is not a file with shortcuts")?;
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        let mut set = Set::parse(&text, &stem)?;
        self.sets_again();
        let new = usize::from(self.set.is_none() && !self.own.is_empty());
        ensure!(
            self.shelf.all.len() + new < MOST_SETS,
            "There are {MOST_SETS} sets already. Delete one first",
            MOST_SETS);
        let kept = self.leave_set()?;
        set.name = self.free_name(&set.name);
        (self.own, self.stale) = (set.own.clone(), Map::new());
        self.set = Some(set.name.clone());
        self.settle();
        self.save()?;
        Ok((set, kept))
    }
}
pub const NAMELESS: &str = "Save the keys as a set first";

impl Set {
    /// Everything about a file is checked here, and it is all taken or none.
    pub fn parse(text: &str, stem: &str) -> Result<Self> {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let mut lines = text.lines().enumerate();
        let first = lines.next().map_or("", |l| l.1).trim();
        let form = first.strip_prefix(TITLE.trim_end()).map(str::trim);
        let form = form.context("This is not a file with shortcuts")?;
        let form: u32 = form.parse().ok().context("This is not a file with shortcuts")?;
        ensure!(form == FORM, "This file is from another version of the program");
        let (mut program, mut title) = (false, None);
        let mut own: BTreeMap<String, Vec<Chord>> = BTreeMap::new();
        let mut places: Vec<(usize, Chord, usize)> = vec![];
        let mut empty: Vec<usize> = vec![];
        let mut unknown: Vec<&str> = vec![];
        let mut gone: BTreeMap<String, Vec<Chord>> = BTreeMap::new();
        for (n, line) in lines {
            let (n, line) = (n + 1, line.trim());
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(v) = line.strip_prefix("Program:") {
                ensure!(!program && !v.trim().is_empty(), "Line {n}: one version is expected", n);
                program = true;
                continue;
            }
            if let Some(v) = line.strip_prefix("Name:") {
                ensure!(title.is_none(), "Line {n}: the set has a name already", n);
                title = Some(name(v).with_context(|| told!("Line {n}", n))?.to_string());
                continue;
            }
            let told = || told!("Line {n}: an action, = and a key are expected", n);
            let (id, key) = line.split_once('=').with_context(told)?;
            let (id, key) = (id.trim(), key.trim());
            let fine = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || "-.".contains(c);
            ensure!(!id.is_empty() && id.chars().all(fine), "{told}", told = told());
            if older::now(id).is_some() {
                let keys = gone.entry(id.into()).or_default();
                if !key.is_empty() {
                    let chord = Chord::parse(key);
                    keys.push(chord.with_context(|| told!("Line {n}: no such key", n))?);
                }
                continue;
            }
            let Some(i) = registry().find(id) else {
                if !unknown.contains(&id) {
                    unknown.push(id);
                }
                continue;
            };
            let c = &registry().list[i];
            if key.is_empty() {
                if let Some(why) = locked(c) {
                    bail!("Line {n}: {why}", n, why);
                }
                ensure!(!own.contains_key(id), "Line {n}: {name} is there twice", n, name = c.name);
                own.insert(id.into(), vec![]);
                empty.push(i);
                continue;
            }
            let chord = Chord::parse(key).with_context(|| told!("Line {n}: no such key", n))?;
            ensure!(!empty.contains(&i), "Line {n}: {name} is there twice", n, name = c.name);
            if let Some(why) = refuse(c, chord).or_else(|| muffled(c, chord)) {
                bail!("Line {n}: {chord} for {name}: {why}", n, chord, name = c.name, why);
            }
            let keys = own.entry(id.into()).or_default();
            ensure!(!keys.contains(&chord), "Line {n}: {name} is there twice", n, name = c.name);
            ensure!(keys.len() < MOST, "Line {n}: an action has at most {MOST} keys", n, MOST);
            keys.push(chord);
            places.push((i, chord, n));
        }
        ensure!(program, "The file does not say which version it is from");
        ensure!(
            unknown.is_empty() || !own.is_empty() || !gone.is_empty(),
            "This version knows none of the actions in this file"
        );
        // The keys as they would be in force, with those of the program that the
        // file does not mention.
        let mut map = Keymap {
            own: own.clone(),
            ..Keymap::default()
        };
        map.settle();
        for (i, chord, n) in places {
            let list = &registry().list;
            let other = match map.live[i].contains(&chord) {
                true => map.rival(i, chord),
                // Two lines give it away in the same place.
                false => holder(&map.live, registry(), list[i].context, chord),
            };
            if let Some(other) = other {
                let (a, b) = (&list[i], &list[other]);
                bail!(
                    "Line {n}: {chord} is for {name} and for {name2} ({context})",
                    n,
                    chord,
                    name = a.name,
                    name2 = b.name,
                    context = b.context.name()
                );
            }
        }
        older::give(&mut own, gone);
        let stem: String = stem.chars().filter(|c| !c.is_control()).take(LONGEST).collect();
        let stem = name(&stem).unwrap_or("Shortcuts").to_string();
        Ok(Self {
            name: title.unwrap_or(stem),
            own,
            left: unknown.len(),
        })
    }
}
