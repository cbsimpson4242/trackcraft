// SPDX-License-Identifier: GPL-3.0-or-later
//! The folder with the pieces that snapshots share. Each piece is a file called
//! after the sum of what is in it, so a file says by itself whether it is still
//! as it was written. That is how the program knows which ones are its own:
//! whatever does not match its name is never deleted and never read as audio.
//!
//! Several programs may use one folder at once. Whoever writes a snapshot holds
//! the folder's lock together with others that do, and whoever takes pieces away
//! holds it alone.
use super::{
    sum::{Hasher, Sum},
    *,
};
use crate::session::{
    media::runs::{Anchor, Mark},
    saving::Stamp,
};
use std::{
    collections::{HashMap, HashSet},
    fs::TryLockError,
    sync::{Arc, Mutex},
    time::Duration,
};

/// The folder beside the snapshots.
pub const FOLDER: &str = "Audio";
pub const PIECE: &str = "piece";
/// Files on their way there.
const PART: &str = ".part-";
/// What does not match its name is moved here when its place is needed.
const ASIDE: &str = "damaged";
/// How often a lock is asked for before it is left to the next time.
const TRIES: u32 = 100;

/// What is known of files and audio, so that nothing is read twice. It belongs
/// to the running program. Losing it costs time and nothing else.
#[derive(Clone, Default)]
pub struct Memory(Arc<Mutex<Known>>, Arc<Mutex<()>>);
#[derive(Default)]
struct Known {
    runs: HashMap<Mark, (Anchor, Sum)>,
    /// Pieces that were as their names say when they looked like this.
    files: HashMap<PathBuf, Stamp>,
    lists: HashMap<PathBuf, (Stamp, Arc<List>)>,
}
impl Memory {
    fn known(&self) -> std::sync::MutexGuard<'_, Known> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// Whoever writes a snapshot has this for as long as it takes.
    pub(super) fn turn(&self) -> std::sync::MutexGuard<'_, ()> {
        self.1.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// Forget audio that is gone.
    pub(super) fn clean(&self) {
        let there = |a: &Anchor| a.as_ref().is_none_or(|a| a.strong_count() > 0);
        self.known().runs.retain(|_, (a, _)| there(a));
    }
    pub(super) fn sum(&self, mark: &Mark) -> Option<Sum> {
        self.known().runs.get(mark).map(|r| r.1)
    }
    pub(super) fn learn(&self, (mark, anchor): (Mark, Anchor), sum: Sum) {
        self.known().runs.insert(mark, (anchor, sum));
    }
    /// The list of a snapshot, read once for as long as its file stays as it is.
    pub fn look(&self, path: &Path) -> std::result::Result<Arc<List>, Trouble> {
        let stamp = Stamp::of(path);
        if let (Some((old, list)), Some(now)) = (self.known().lists.get(path), stamp) {
            if *old == now {
                return Ok(list.clone());
            }
        }
        let list = Arc::new(List::read(path)?.0);
        if let Some(stamp) = stamp.filter(|s| Stamp::of(path) == Some(*s)) {
            self.known().lists.insert(path.into(), (stamp, list.clone()));
        }
        Ok(list)
    }
    fn sound(&self, path: &Path) -> bool {
        let known = self.known().files.get(path).copied();
        known.is_some() && known == Stamp::of(path)
    }
    fn saw(&self, path: &Path, stamp: Option<Stamp>) {
        let files = &mut self.known().files;
        match stamp {
            Some(s) => files.insert(path.into(), s),
            None => files.remove(path),
        };
    }
}

pub struct Store {
    dir: PathBuf,
}
/// The folder's lock, until it is dropped.
pub(super) struct Held {
    /// Only its being open counts.
    _open: File,
}

impl Store {
    /// That of the snapshots in a folder.
    pub fn of(folder: &Path) -> Self {
        Self {
            dir: folder.join(FOLDER),
        }
    }
    pub fn dir(&self) -> &Path {
        &self.dir
    }
    pub fn file(&self, sum: &Sum) -> PathBuf {
        self.dir.join(format!("{sum}.{PIECE}"))
    }
    /// The piece that a file of this name should be.
    fn named(path: &Path) -> Option<Sum> {
        let name = path.file_name()?.to_str()?;
        let (sum, ending) = name.split_once('.')?;
        (ending == PIECE).then(|| Sum::read(sum).ok()).flatten()
    }
    /// The pieces that have a file, going by the names.
    pub fn sums(&self) -> HashSet<Sum> {
        let all = std::fs::read_dir(&self.dir).into_iter().flatten().flatten();
        all.filter_map(|e| Self::named(&e.path())).collect()
    }
    /// Nothing is taken away while somebody holds this. A disk without locks
    /// gives none, and nobody takes anything away there either.
    pub(super) fn share(&self) -> Result<Option<Held>> {
        std::fs::create_dir_all(&self.dir)?;
        let dir = File::open(&self.dir)?;
        Ok(dir.lock_shared().is_ok().then_some(Held { _open: dir }))
    }
    /// Nobody else uses the folder meanwhile. None if that cannot be had soon.
    fn alone(&self) -> Result<Option<Held>> {
        let dir = File::open(&self.dir)?;
        for _ in 0..TRIES {
            match dir.try_lock() {
                Ok(()) => return Ok(Some(Held { _open: dir })),
                Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(20)),
                Err(TryLockError::Error(_)) => break,
            }
        }
        Ok(None)
    }
    /// Whether a piece is there in its length. What is in it is looked at when
    /// it is read.
    pub(super) fn has(&self, sum: &Sum, bytes: u64) -> bool {
        let m = self.file(sum).symlink_metadata();
        m.is_ok_and(|m| m.is_file() && m.len() == bytes)
    }
    /// The same piece was written or compared before, and nobody touched it.
    pub(super) fn kept(&self, sum: &Sum, memory: &Memory) -> bool {
        memory.sound(&self.file(sum))
    }
    /// All of a piece, if it is what its name says.
    pub(super) fn read(&self, sum: &Sum, bytes: u64) -> Option<Vec<u8>> {
        // Its length goes by what is there, not by what a list claims.
        let all = self.has(sum, bytes).then(|| std::fs::read(self.file(sum)).ok())?;
        all.filter(|b| b.len() as u64 == bytes && Sum::of(b) == *sum)
    }
    /// Keep a piece: the file that is there, if it holds the same bytes, or else
    /// a new one. `n` counts the pieces for whoever watches.
    pub(super) fn put(&self, bytes: &[u8], n: u64, memory: &Memory, watch: Watch<'_>) -> Result<(Sum, bool)> {
        let sum = Sum::of(bytes);
        let path = self.file(&sum);
        let mut new = None;
        loop {
            let before = Stamp::of(&path);
            match std::fs::read(&path) {
                Ok(there) if there == bytes => {
                    memory.saw(&path, before.filter(|s| Stamp::of(&path) == Some(*s)));
                    return Ok((sum, false));
                }
                Ok(there) => {
                    ensure!(
                        Sum::of(&there) != sum,
                        "Two different pieces of audio have the same sum"
                    );
                    self.aside(&path)?;
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e).with_context(|| format!("Cannot read {}", path.display())),
            }
            let file = match new.take() {
                Some(file) => file,
                None => self.part(bytes, n, watch)?,
            };
            match file.persist_noclobber(&path) {
                Ok(file) => {
                    memory.saw(&path, Some(Stamp::told(&file.metadata()?)));
                    watch(Step::Named(n))?;
                    return Ok((sum, true));
                }
                // Another program was faster. What it wrote is compared as well.
                Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => new = Some(e.file),
                Err(e) => return Err(e.error.into()),
            }
        }
    }
    fn part(&self, bytes: &[u8], n: u64, watch: Watch<'_>) -> Result<NamedTempFile> {
        watch(Step::Piece(n))?;
        let mut file = tempfile::Builder::new().prefix(PART).tempfile_in(&self.dir)?;
        let (a, b) = bytes.split_at(bytes.len() / 2);
        file.write_all(a)?;
        watch(Step::Half(n))?;
        file.write_all(b)?;
        file.as_file().sync_all()?;
        watch(Step::Whole(n))?;
        Ok(file)
    }
    /// Make room where a damaged file has the name of a piece. It is not as the
    /// program wrote it, so it stays.
    fn aside(&self, path: &Path) -> Result<()> {
        for k in 1..10_000 {
            let to = path.with_extension(format!("{ASIDE}-{k}"));
            if to.symlink_metadata().is_err() {
                return Ok(std::fs::rename(path, to)?);
            }
        }
        bail!("Too many damaged files in {}", self.dir.display())
    }
    pub(super) fn sync(&self) -> Result<()> {
        Ok(File::open(&self.dir)?.sync_all()?)
    }

    /// Whether the file is just what the program once wrote under this name.
    fn own(&self, path: &Path, sum: &Sum, memory: &Memory) -> bool {
        let m = path.symlink_metadata();
        if !m.is_ok_and(|m| m.is_file() && m.len() <= SIZE) {
            return false;
        }
        memory.sound(path) || sum_of(path).is_ok_and(|s| s == *sum)
    }
}
/// The sum of a file without room for all of it.
pub(super) fn sum_of(path: &Path) -> io::Result<Sum> {
    let (mut file, mut h) = (File::open(path)?, Hasher::new());
    let mut block = vec![0; 1 << 16];
    loop {
        match io::Read::read(&mut file, &mut block)? {
            0 => return Ok(h.finish()),
            n => h.push(&block[..n]),
        }
    }
}

/// What was taken away.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Swept {
    pub pieces: usize,
    pub bytes: u64,
}
/// Take away every piece that no snapshot of a folder needs any more, and what
/// a program that broke off has left half written. Nothing goes while there is a
/// snapshot that cannot be understood, such as one of a later build: nobody
/// could say what it needs.
pub fn sweep(folder: &Path, memory: &Memory, watch: Watch<'_>) -> Result<Swept> {
    let store = Store::of(folder);
    let mut done = Swept::default();
    if !store.dir.is_dir() {
        return Ok(done);
    }
    let Some(_held) = store.alone()? else {
        return Ok(done);
    };
    let mut needed = HashSet::new();
    for e in std::fs::read_dir(folder)? {
        let path = e?.path();
        if leftover(&path, WRITING) {
            std::fs::remove_file(&path)?;
        } else if is(&path) && path.is_file() {
            match memory.look(&path) {
                Ok(list) => needed.extend(list.pieces().map(|p| p.0)),
                // It can never be opened again, so it needs nothing.
                Err(Trouble::Damaged(_)) => {}
                Err(e) => return Err(e.into()),
            }
        }
    }
    let mut n = 0;
    for e in std::fs::read_dir(&store.dir)? {
        let path = e?.path();
        if leftover(&path, PART) {
            std::fs::remove_file(&path)?;
            continue;
        }
        let Some(sum) = Store::named(&path).filter(|s| !needed.contains(s)) else {
            continue;
        };
        if store.own(&path, &sum, memory) {
            watch(Step::Gone(n))?;
            let bytes = path.metadata()?.len();
            std::fs::remove_file(&path)?;
            memory.saw(&path, None);
            (n, done.pieces, done.bytes) = (n + 1, done.pieces + 1, done.bytes + bytes);
        }
    }
    Ok(done)
}
/// A file that nobody is writing any more, as nobody else holds the lock.
fn leftover(path: &Path, mark: &str) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    name.starts_with(mark) && path.symlink_metadata().is_ok_and(|m| m.is_file())
}
