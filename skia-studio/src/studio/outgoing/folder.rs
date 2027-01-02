// SPDX-License-Identifier: GPL-3.0-or-later
//! The folder that files for other programs lie in, and which of them are ours.
//!
//! A list beside the files says what the program has written, with a key of what
//! is in each. So the same thing taken out twice is the same file, and only files
//! of the list are ever taken away: whatever else someone puts there stays, and
//! so does a file that was changed since. Several programs may use one folder at
//! once. Whoever changes the list holds the folder's lock.
use crate::{
    audio::mastering::{
        names::{Facts, Field, Scheme},
        Spec,
    },
    session::{atomic_file, interchange::outgoing::Goods, stretch::Progress},
};
use crate::lang::Context;
use anyhow::Result;
use std::{
    fs::{self, File},
    io::{BufWriter, Write},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

const LIST: &str = ".dragged-out.json";
/// Files on their way there.
const PART: &str = ".dragged-out-";
const DAY: u64 = 86_400;
/// More files than this are never listed.
const MOST: usize = 100_000;
/// What the program calls files if no other names were chosen.
pub const USUAL: &str = "{project} - {track} - {marker}";

/// One file of the list.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
struct Kept {
    name: String,
    /// Of its name and of all that is in it.
    key: String,
    bytes: u64,
    /// When it was written, in nanoseconds since 1970, to see changes.
    stamp: i64,
    /// Counts up with every use of the folder.
    used: u64,
}
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct List {
    files: Vec<Kept>,
    uses: u64,
}
fn stamp(m: &fs::Metadata) -> i64 {
    m.mtime().saturating_mul(1_000_000_000) + m.mtime_nsec()
}
impl Kept {
    /// It is there as it was written.
    fn intact(&self, dir: &Path) -> bool {
        let there = dir.join(&self.name).symlink_metadata();
        there.is_ok_and(|m| m.is_file() && m.len() == self.bytes && stamp(&m) == self.stamp)
    }
}

/// Tells contents apart. Not for secrets: it only has to find out whether the
/// program has written the same before.
struct Digest {
    lanes: [u64; 2],
    rest: [u8; 8],
    held: usize,
    count: u64,
}
impl Digest {
    fn new() -> Self {
        Self {
            lanes: [0x9e37_79b9_7f4a_7c15, 0xc2b2_ae3d_27d4_eb4f],
            rest: [0; 8],
            held: 0,
            count: 0,
        }
    }
    fn word(&mut self, x: u64) {
        let [a, b] = &mut self.lanes;
        *a = (*a ^ x).wrapping_mul(0x0000_0100_0000_01b3 ^ 0x9fb2_1c65_1e98_df25);
        *a ^= *a >> 32;
        *b = b.wrapping_add(x).rotate_left(27);
        *b = b.wrapping_mul(0xa076_1d64_78bd_642f) ^ (*b >> 29);
    }
    fn text(&mut self, text: &str) {
        self.take(&(text.len() as u64).to_le_bytes());
        self.take(text.as_bytes());
    }
    fn take(&mut self, mut bytes: &[u8]) {
        self.count += bytes.len() as u64;
        if self.held > 0 {
            let n = bytes.len().min(8 - self.held);
            self.rest[self.held..self.held + n].copy_from_slice(&bytes[..n]);
            self.held += n;
            bytes = &bytes[n..];
            if self.held < 8 {
                return;
            }
            self.word(u64::from_le_bytes(self.rest));
            self.held = 0;
        }
        let (words, rest) = bytes.as_chunks::<8>();
        words.iter().for_each(|w| self.word(u64::from_le_bytes(*w)));
        self.rest[..rest.len()].copy_from_slice(rest);
        self.held = rest.len();
    }
    fn end(mut self) -> String {
        self.rest[self.held..].fill(0);
        self.word(u64::from_le_bytes(self.rest));
        self.word(self.count);
        self.word(0);
        format!("{what:016x}{with:016x}", what = self.lanes[0], with = self.lanes[1])
    }
}
/// Hands bytes on and takes their digest.
struct Tee<W>(Digest, W);
impl<W: Write> Write for Tee<W> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let n = self.1.write(bytes)?;
        self.0.take(&bytes[..n]);
        Ok(n)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.1.flush()
    }
}

/// What a file is to be called.
pub struct Called<'a> {
    pub scheme: &'a Scheme,
    pub facts: Facts,
}
impl Called<'_> {
    fn spec() -> Spec {
        Spec {
            bits: 32,
            ..Spec::default()
        }
    }
    fn name(&self, take: u32) -> String {
        self.scheme.name(&self.facts, &Self::spec(), take)
    }
    /// The same thing keeps its file on another day too.
    fn begin(&self, ending: &str) -> Digest {
        let mut d = Digest::new();
        let facts = Facts {
            date: String::new(),
            ..self.facts.clone()
        };
        d.text(ending);
        d.text(&self.scheme.name(&facts, &Self::spec(), 0));
        d
    }
}

pub struct Folder {
    dir: PathBuf,
}
impl Folder {
    /// The folder itself is made with its first file.
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }
    /// The first of several places that files can be written to.
    pub fn first(dirs: &[PathBuf]) -> Result<Self> {
        let mut why = None;
        for dir in dirs {
            let made = fs::create_dir_all(dir);
            let tried = made.and_then(|_| tempfile::Builder::new().prefix(PART).tempfile_in(dir));
            match tried {
                Ok(_) => return Ok(Self::new(dir.clone())),
                Err(e) => why = Some((dir, e)),
            }
        }
        let (dir, e) = why.context("There is no folder for dragged-out files")?;
        Err(e).with_context(|| told!("Cannot write to {dir}", dir = dir.display()))
    }
    #[cfg(test)]
    pub fn path(&self) -> &Path {
        &self.dir
    }
    fn lock(&self) -> Result<File> {
        let dir = File::open(&self.dir)?;
        // A disk without locks belongs to one program at a time.
        let _ = dir.lock();
        Ok(dir)
    }
    fn list(&self) -> List {
        let path = self.dir.join(LIST);
        let small = fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() < 64 << 20);
        let text = small.then(|| fs::read(&path).ok()).flatten();
        let mut list: List = text
            .and_then(|t| serde_json::from_slice(&t).ok())
            .unwrap_or_default();
        // A name leads nowhere else, whoever has written the list.
        let plain = |f: &Kept| Path::new(&f.name).file_name() == Some(f.name.as_ref());
        list.files.retain(plain);
        list
    }
    fn keep(&self, list: &List) -> Result<()> {
        let text = serde_json::to_vec_pretty(list)?;
        atomic_file(&self.dir.join(LIST), true, |f| Ok(f.write_all(&text)?))
    }
    /// The file with these goods: the one that is there, or a new one.
    /// `progress` counts its frames twice, since a file that may be there already
    /// is compared before it is written.
    pub fn put(&self, goods: &Goods, called: &Called, progress: &Progress) -> Result<PathBuf> {
        fs::create_dir_all(&self.dir)?;
        let ending = goods.ending();
        let known = {
            let _lock = self.lock()?;
            // Without a file of this length there is nothing to compare with.
            let (size, list) = (goods.size(), self.list());
            let alike = |f: &Kept| f.name.ends_with(ending) && size.is_none_or(|n| n == f.bytes);
            list.files.iter().any(alike)
        };
        if !known {
            progress.step(goods.frames())?;
        } else {
            let mut look = Tee(called.begin(ending), std::io::sink());
            goods.pour(&mut look, progress)?;
            let key = look.0.end();
            if let Some(found) = self.again(&key)? {
                progress.step(goods.frames())?;
                return Ok(found);
            }
        }
        let part = tempfile::Builder::new()
            .prefix(PART)
            .permissions(std::os::unix::fs::PermissionsExt::from_mode(0o644))
            .tempfile_in(&self.dir)?;
        let mut out = Tee(
            called.begin(ending),
            BufWriter::with_capacity(1 << 18, part),
        );
        goods.pour(&mut out, progress)?;
        let Tee(digest, out) = out;
        let mut part = out.into_inner().map_err(|e| e.into_error())?;
        part.flush()?;
        let (key, meta) = (digest.end(), part.as_file().metadata()?);
        let _lock = self.lock()?;
        let mut list = self.list();
        if let Some(found) = self.found(&mut list, &key)? {
            // Another window or program was faster.
            return Ok(found);
        }
        let numbered = called.scheme.has(Field::Take);
        for take in 1.. {
            ensure!(
                take < 10_000,
                "Empty the folder for dragged-out files first"
            );
            let name = match numbered || take == 1 {
                true => format!("{}.{ending}", called.name(take)),
                false => told!("{called} {take}.{ending}", called = called.name(1), take, ending),
            };
            let path = self.dir.join(&name);
            match part.persist_noclobber(&path) {
                Ok(_) => {
                    list.uses += 1;
                    list.files.retain(|f| f.name != name);
                    list.files.push(Kept {
                        name,
                        key,
                        bytes: meta.len(),
                        stamp: stamp(&meta),
                        used: list.uses,
                    });
                    self.keep(&list)?;
                    return Ok(path);
                }
                Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => part = e.file,
                Err(e) => return Err(e.error.into()),
            }
        }
        unreachable!()
    }
    fn again(&self, key: &str) -> Result<Option<PathBuf>> {
        let _lock = self.lock()?;
        self.found(&mut self.list(), key)
    }
    fn found(&self, list: &mut List, key: &str) -> Result<Option<PathBuf>> {
        let now = list.uses + 1;
        let here = |f: &&mut Kept| f.key == key && f.intact(&self.dir);
        let Some(f) = list.files.iter_mut().find(here) else {
            return Ok(None);
        };
        f.used = now;
        let path = self.dir.join(&f.name);
        list.uses = now;
        self.keep(list)?;
        Ok(Some(path))
    }
    /// Take the files away that were not used for longest, until all of them
    /// together are no larger than `most`. Those in `held` stay. Returns how many
    /// went.
    pub fn tidy(&self, most: u64, held: &[PathBuf]) -> Result<usize> {
        if !self.dir.is_dir() {
            return Ok(0);
        }
        let _lock = self.lock()?;
        self.sweep();
        let mut list = self.list();
        let before = list.files.len();
        // What was changed or taken away by others is no longer ours.
        list.files.retain(|f| f.intact(&self.dir));
        list.files.sort_by_key(|f| f.used);
        let mut size: u64 = list.files.iter().map(|f| f.bytes).sum();
        let (mut gone, mut count) = (0, list.files.len());
        list.files.retain(|f| {
            let path = self.dir.join(&f.name);
            if size <= most && count <= MOST || held.contains(&path) {
                return true;
            }
            if fs::remove_file(&path).is_err() {
                return true;
            }
            (size, count, gone) = (size - f.bytes, count - 1, gone + 1);
            false
        });
        if list.files.len() != before {
            self.keep(&list)?;
        }
        Ok(gone)
    }
    /// What was left of files that could not be finished.
    fn sweep(&self) {
        for e in fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let ours = e.file_name().to_string_lossy().starts_with(PART);
            let age = e.metadata().and_then(|m| m.modified()).ok();
            let old = age.and_then(|t| t.elapsed().ok());
            if ours && old.is_some_and(|t| t.as_secs() > DAY) {
                let _ = fs::remove_file(e.path());
            }
        }
    }
    /// Take all of them away.
    pub fn empty(&self) -> Result<usize> {
        let gone = self.tidy(0, &[])?;
        if self.dir.is_dir() && self.list().files.is_empty() {
            let _ = fs::remove_file(self.dir.join(LIST));
            // Only if nothing else is in it.
            let _ = fs::remove_dir(&self.dir);
        }
        Ok(gone)
    }
    /// How many files there are, and their bytes.
    pub fn size(&self) -> (usize, u64) {
        let all = self.list().files;
        let ours = || all.iter().filter(|f| f.intact(&self.dir));
        (ours().count(), ours().map(|f| f.bytes).sum())
    }
}

#[cfg(test)]
#[path = "folder_tests.rs"]
mod tests;
