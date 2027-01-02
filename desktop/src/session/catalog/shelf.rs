// SPDX-License-Identifier: GPL-3.0-or-later
//! The folder of templates: project files, each with a small file of the same
//! name beside it that says what it is for. What is deleted goes to a folder of
//! its own in there, and only the user empties that.
//!
//! Every change is made to one of these files and to nothing else. A link is
//! moved or deleted as a link, and what it leads to stays as it is.
use super::{usual::Kind, *};
use crate::lang;
use std::fs;

pub const TRASH: &str = "Trash";
/// Longest texts, in characters.
pub const MAX_NAME: usize = 60;
pub const MAX_TEXT: usize = 500;
pub const MAX_TAGS: usize = 12;
const MAX_NOTE: u64 = 1 << 16;

/// What people say about a template, and names that it needs.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct About {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// The user's names of inputs and outputs, see `Session::uproot`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ports: Vec<String>,
    /// It is what new tracks of a kind begin like, and no template.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usual: Option<Kind>,
}
impl About {
    pub fn tidy(mut self) -> Self {
        let line = |s: &str, most: usize| {
            let clean = s.chars().map(|c| if c.is_control() { ' ' } else { c });
            let clean: String = clean.take(most).collect();
            clean.trim().to_string()
        };
        self.text = line(&self.text, MAX_TEXT);
        let mut tags: Vec<String> = vec![];
        for t in &self.tags {
            let t = line(t, 40);
            if !t.is_empty() && !tags.iter().any(|x| x.eq_ignore_ascii_case(&t)) {
                tags.push(t);
            }
        }
        tags.truncate(MAX_TAGS);
        self.tags = tags;
        self
    }
    /// Tags as people type them.
    pub fn tagged(text: &str) -> Vec<String> {
        text.split(',').map(|t| t.trim().to_string()).collect()
    }
    /// A note that is damaged or not there says nothing.
    pub fn read(project: &Path) -> Self {
        let path = note(project);
        let small = |m: &fs::Metadata| m.is_file() && m.len() <= MAX_NOTE;
        let known = fs::metadata(&path).ok().filter(small);
        let text = known.and_then(|_| fs::read(&path).ok());
        let about: Option<Self> = text.and_then(|t| serde_json::from_slice(&t).ok());
        about.unwrap_or_default().tidy()
    }
    pub fn write(&self, project: &Path) -> Result<()> {
        let about = self.clone().tidy();
        let path = note(project);
        if about == Self::default() {
            return match fs::remove_file(&path) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e.into()),
                _ => Ok(()),
            };
        }
        swap_file(&path, |f| Ok(serde_json::to_writer_pretty(f, &about)?))
    }
}
fn note(project: &Path) -> PathBuf {
    project.with_extension("json")
}

#[derive(Clone, Debug)]
pub struct Template {
    pub name: String,
    pub path: PathBuf,
    pub stamp: Stamp,
    pub about: About,
    /// None if it cannot be opened, and why.
    pub sketch: Option<Sketch>,
    pub trouble: String,
}
impl Template {
    pub fn fits(&self, words: &[String]) -> bool {
        let mut text = vec![self.name.to_lowercase(), self.about.text.to_lowercase()];
        text.extend(self.about.tags.iter().map(|t| t.to_lowercase()));
        words.iter().all(|w| text.iter().any(|t| t.contains(w)))
    }
}

/// The templates in a folder, by name. Those in `known` that are still the same
/// are not read again.
pub fn read(dir: &Path, known: &[Arc<Template>]) -> Vec<Arc<Template>> {
    let files = fs::read_dir(dir).into_iter().flatten().flatten();
    let mut out: Vec<Arc<Template>> = files
        .filter_map(|e| {
            let path = e.path();
            path.extension().filter(|e| e.eq_ignore_ascii_case("tcs"))?;
            let m = fs::metadata(&path).ok().filter(|m| m.is_file())?;
            let (stamp, about) = (stamp(&m), About::read(&path));
            let same = |t: &&Arc<Template>| t.path == path && t.stamp == stamp;
            if let Some(t) = known.iter().find(same) {
                return Some(match t.about == about {
                    true => t.clone(),
                    false => Arc::new(Template {
                        about,
                        ..(**t).clone()
                    }),
                });
            }
            let (sketch, trouble) = match sketch(&path) {
                Ok(s) => (Some(s), String::new()),
                Err(e) => (None, format!("{e:#}")),
            };
            let name = path.file_stem().unwrap_or_default();
            Some(Arc::new(Template {
                name: name.to_string_lossy().into_owned(),
                stamp,
                about,
                sketch,
                trouble,
                path,
            }))
        })
        .collect();
    out.sort_by_cached_key(|t| (lang::order(&t.name), t.path.clone()));
    out
}

/// Give a file another name in the same or another folder. Nothing that has
/// that name already is ever written over.
fn moved(from: &Path, to: &Path) -> Result<()> {
    let taken = || {
        told!(
            "{to} is there already",
            to = to.file_name().unwrap_or_default().display()
        )
    };
    match fs::hard_link(from, to) {
        Ok(()) => Ok(fs::remove_file(from)?),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => bail!(taken()),
        // Some file systems know only one name for a file.
        Err(_) => {
            ensure!(fs::symlink_metadata(to).is_err(), taken());
            Ok(fs::rename(from, to)?)
        }
    }
}
/// The file and what is said about it.
fn moved_both(from: &Path, to: &Path) -> Result<()> {
    moved(from, to)?;
    let (a, b) = (note(from), note(to));
    if fs::symlink_metadata(&a).is_ok() && fs::symlink_metadata(&b).is_err() {
        moved(&a, &b)?;
    }
    Ok(())
}
/// A path in a folder that nothing has yet, called like this one.
fn free(dir: &Path, name: &str) -> Result<PathBuf> {
    let is_free = |n: &str| {
        let p = dir.join(format!("{n}.tcs"));
        fs::symlink_metadata(&p).is_err() && fs::symlink_metadata(note(&p)).is_err()
    };
    let name = match is_free(name) {
        true => name.to_string(),
        false => folders::copy_name(name, |n| !is_free(n)),
    };
    ensure!(is_free(&name), "No free file name");
    Ok(dir.join(format!("{name}.tcs")))
}
fn named(path: &Path) -> String {
    let name = path.file_stem().unwrap_or_default();
    name.to_string_lossy().into_owned()
}
fn around(path: &Path) -> Result<&Path> {
    path.parent().context("This file is in no folder")
}
pub fn rename(path: &Path, name: &str) -> Result<PathBuf> {
    ensure!(!name.is_empty() && !name.contains('/'), "Type another name");
    let to = around(path)?.join(format!("{name}.tcs"));
    if to != path {
        moved_both(path, &to)?;
    }
    Ok(to)
}
pub fn duplicate(path: &Path) -> Result<PathBuf> {
    let to = free(around(path)?, &named(path))?;
    let mut input = File::open(path)?;
    atomic_file(&to, false, |f| {
        io::copy(&mut input, f)?;
        Ok(())
    })?;
    About::read(path).write(&to)?;
    Ok(to)
}
/// A folder in that of the templates. It has to be a folder and not a link.
fn inner(dir: &Path, name: &str) -> Result<PathBuf> {
    let inner = dir.join(name);
    if fs::symlink_metadata(&inner).is_err() {
        fs::create_dir(&inner)?;
    }
    let plain = fs::symlink_metadata(&inner)?.is_dir();
    ensure!(plain, "{inner} is no folder", inner = inner.display());
    Ok(inner)
}
fn discard_to(dir: &Path, path: &Path) -> Result<PathBuf> {
    let to = free(&inner(dir, TRASH)?, &named(path))?;
    moved_both(path, &to)?;
    Ok(to)
}
/// Move a template out of the way. It can be brought back.
pub fn discard(path: &Path) -> Result<PathBuf> {
    discard_to(around(path)?, path)
}
/// Bring one back from there, under another name if its own is taken. What new
/// tracks began like goes to its old place, and what is there to the trash.
pub fn restore(path: &Path) -> Result<PathBuf> {
    let dir = around(around(path)?)?;
    let to = match About::read(path).usual {
        Some(kind) => {
            discard_usual(dir, kind)?;
            kind.file(dir)
        }
        None => free(dir, &named(path))?,
    };
    moved_both(path, &to)?;
    Ok(to)
}
/// Let new tracks of a kind begin like this from now on.
pub fn keep_usual(dir: &Path, kind: Kind, piece: &Session, about: &About) -> Result<()> {
    // The one before goes once the new one is there.
    let new = inner(dir, usual::SHELF)?.join(format!(".{}.tcs", kind.name()));
    piece.save(&new, false)?;
    discard_usual(dir, kind)?;
    let to = kind.file(dir);
    moved(&new, &to)?;
    about.write(&to)
}
/// New tracks of a kind are plain again. False if they were.
pub fn discard_usual(dir: &Path, kind: Kind) -> Result<bool> {
    let shelf = inner(dir, usual::SHELF)?;
    let path = kind.file(dir);
    debug_assert!(path.starts_with(shelf));
    let there = fs::symlink_metadata(&path).is_ok();
    if there {
        discard_to(dir, &path)?;
    }
    Ok(there)
}
/// Delete for good what is in there. Anything that is no template stays.
pub fn empty(dir: &Path) -> Result<usize> {
    let bin = inner(dir, TRASH)?;
    let mut count = 0;
    for e in fs::read_dir(&bin)?.flatten() {
        let path = e.path();
        let own = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("tcs"));
        if !own || e.file_type()?.is_dir() {
            continue;
        }
        fs::remove_file(&path)?;
        let note = note(&path);
        if fs::symlink_metadata(&note).is_ok_and(|m| !m.is_dir()) {
            fs::remove_file(&note)?;
        }
        count += 1;
    }
    Ok(count)
}
