// SPDX-License-Identifier: GPL-3.0-or-later
//! Snapshots of unsaved work, as the editor makes, lists and thins them. What a
//! snapshot is made of stands in `session/snapshots.rs`: it shares its audio
//! with all others, so one that follows another costs what has changed.
//!
//! They are written by threads of their own, one after the other, and nobody
//! waits for them, whether the timer, a tab that goes away or a person asked.
//! Another thread gives them the name of the project's file once there is one,
//! takes away the old ones and then the audio that no other needs. Recovery
//! copies are the same files: the ones that a record of unsaved work names.
use super::{
    projects::{plain, stem},
    *,
};
use session::snapshots::{self as shared, List, Memory, Store, Sum};
use std::{
    collections::HashSet,
    fs,
    sync::{
        atomic::{AtomicBool, Ordering::Relaxed},
        Arc,
    },
};

/// Snapshots kept of one project.
pub(super) const VERSIONS: usize = 24;
/// The room that those of one project may take on the disk, with their audio.
pub(super) const ROOM: u64 = 4 << 30;
/// A project that needs about as much by itself has this for older ones.
pub(super) const MORE: u64 = 1 << 30;
/// The latest snapshots are kept as they come. Older ones lie this far apart.
pub(super) const LATEST: usize = 4;
const APART: u64 = 300;
/// The ending of those that hold everything by themselves, as earlier versions
/// of the program wrote them.
const WHOLE: &str = "tcs";

/// The project a snapshot is of: "Skia-1700000000-Name".
pub(super) fn version_of(path: &Path) -> Option<(u64, String)> {
    let name = stem(path);
    let rest = name.strip_prefix("Skia-")?;
    let (time, title) = rest.split_once('-').unwrap_or((rest, ""));
    Some((time.parse().ok()?, title.to_string()))
}
/// The title of the project that a snapshot holds.
pub(super) fn title_of(path: &Path) -> String {
    let title = version_of(path).map_or_else(|| stem(path), |v| v.1);
    match title.is_empty() {
        true => "Untitled".into(),
        false => title,
    }
}

/// A snapshot that is there.
#[derive(Clone)]
pub struct Version {
    pub path: PathBuf,
    pub title: String,
    pub time: SystemTime,
    /// Of its file alone.
    pub bytes: u64,
    /// What it shares with others, once somebody has looked. None for those
    /// that hold everything by themselves, and for damaged ones.
    pub list: Option<Arc<List>>,
}
impl Version {
    /// One with its audio beside it that nobody can read any more, or that a
    /// later version of the program wrote.
    pub fn is_odd(&self) -> bool {
        shared::is(&self.path) && self.list.is_none()
    }
    /// Bytes of audio that it shares.
    pub fn shared(&self) -> u64 {
        let mut seen = HashSet::new();
        let all = self.list.iter().flat_map(|l| l.pieces());
        all.filter(|p| seen.insert(p.0)).map(|p| p.1).sum()
    }
}
/// All snapshots in a folder, latest first.
fn versions_in(dir: &Path) -> Vec<Version> {
    let files = fs::read_dir(dir).into_iter().flatten().flatten();
    let mut out: Vec<Version> = files
        .filter_map(|e| {
            let path = e.path();
            let old = path.extension()?.eq_ignore_ascii_case(WHOLE);
            let mine = old || shared::is(&path);
            let m = e.metadata().ok().filter(|m| m.is_file() && mine)?;
            Some(Version {
                title: title_of(&path),
                time: m.modified().ok()?,
                bytes: m.len(),
                path,
                list: None,
            })
        })
        .collect();
    out.sort_by(|a, b| (b.time, &b.path).cmp(&(a.time, &a.path)));
    out
}
/// Read what each of them shares.
fn weigh(all: &mut [Version], memory: &Memory) {
    for v in all.iter_mut().filter(|v| shared::is(&v.path)) {
        v.list = memory.look(&v.path).ok();
    }
}
/// Which snapshots of one project to let go: old ones that lie close together,
/// and the oldest beyond a number and a size. The size is what is on the disk,
/// so audio counts once for all that share it. One that cannot be read counts
/// for nothing and stays: it is not as the program wrote it.
pub(super) fn stale(all: &[Version], title: &str) -> Vec<PathBuf> {
    let named = |v: &&Version| version_of(&v.path).is_some_and(|x| !x.1.is_empty());
    let own = all.iter().filter(|v| v.title == title && !v.is_odd());
    let (mut kept, mut size, mut last) = (0, 0, None::<SystemTime>);
    let (mut most, mut there) = (ROOM, HashSet::<Sum>::new());
    let mut gone = vec![];
    for v in own.filter(named) {
        let near =
            last.is_some_and(|l| l.duration_since(v.time).unwrap_or_default().as_secs() < APART);
        // What it takes beside the later ones.
        let mut seen = HashSet::new();
        let pieces = v.list.iter().flat_map(|l| l.pieces());
        let new = pieces.filter(|p| !there.contains(&p.0) && seen.insert(p.0));
        let adds = v.bytes + new.map(|p| p.1).sum::<u64>();
        if kept >= LATEST && near || kept >= VERSIONS || kept > 0 && size + adds > most {
            gone.push(v.path.clone());
            continue;
        }
        size += adds;
        there.extend(seen);
        if kept == 0 {
            most = ROOM.max(size + MORE);
        }
        kept += 1;
        last = Some(v.time);
    }
    gone
}

/// A snapshot on its way.
struct Writing {
    /// The project, and the state of it.
    key: u64,
    id: u64,
    title: String,
    path: PathBuf,
    /// Somebody asked for it and wants to know.
    asked: bool,
    work: JoinHandle<Result<()>>,
}
/// What is to be looked after once files are there.
#[derive(Default)]
struct Chore {
    key: u64,
    /// The project whose old snapshots go.
    title: String,
    /// Snapshots that are of this title from now on.
    names: Vec<PathBuf>,
}
/// Snapshots of all projects, as the program looks after them.
#[derive(Default)]
pub struct Desk {
    memory: Memory,
    writing: Vec<Writing>,
    chores: Vec<Chore>,
    /// Gives the files that could not be renamed, with their projects.
    tidy: Option<JoinHandle<Vec<(u64, PathBuf)>>>,
    /// The program ends, and everything in the background with it.
    halt: Arc<AtomicBool>,
}
impl Desk {
    /// Give snapshots their names, let old ones go, and then the audio that no
    /// other needs. Runs on a thread of its own.
    fn tidied(
        dir: &Path,
        chores: Vec<Chore>,
        held: &[PathBuf],
        memory: &Memory,
        halt: &AtomicBool,
    ) -> Vec<(u64, PathBuf)> {
        let mut left = vec![];
        for c in &chores {
            for old in &c.names {
                let Some((time, title)) = version_of(old) else {
                    continue;
                };
                let end = old.extension().unwrap_or_default().to_string_lossy();
                let new = old.with_file_name(format!("Skia-{time}-{}.{end}", c.title));
                // One that cannot be renamed stays as it is, which loses nothing.
                if title != c.title && shared::rename(old, &new).is_err() && old.exists() {
                    left.push((c.key, old.clone()));
                }
            }
        }
        let on = || !halt.load(Relaxed);
        if !on() {
            return left;
        }
        let mut all = versions_in(dir);
        weigh(&mut all, memory);
        for c in chores {
            for path in stale(&all, &c.title) {
                if !held.contains(&path) && on() {
                    let _ = fs::remove_file(path);
                }
            }
        }
        // What is left over costs room and nothing else. The next time takes it.
        let _ = shared::sweep(dir, memory, &|_| match on() {
            true => Ok(()),
            false => Err(std::io::ErrorKind::Interrupted.into()),
        });
        left
    }
}

impl Studio {
    /// Snapshots of unsaved work, latest first.
    pub(super) fn versions(&self) -> Vec<Version> {
        self.place("Recovery").map_or(vec![], |d| versions_in(&d))
    }
    /// The same with what they share, and what is to be said of each.
    pub(super) fn versions_told(&self) -> Vec<(Version, String)> {
        let mut all = self.versions();
        weigh(&mut all, &self.shelf.versions.memory);
        let folder = all.first().and_then(|v| v.path.parent());
        let there = folder.map_or(HashSet::new(), |d| Store::of(d).sums());
        let told = |v: Version| {
            let size = projects::bytes(v.bytes);
            let what = match &v.list {
                _ if v.is_odd() => "Cannot be read".into(),
                Some(l) if l.lacks(&there) => "Lacks some of its audio".into(),
                Some(_) if v.shared() > 0 => {
                    format!("{size} and {} of shared audio", projects::bytes(v.shared()))
                }
                _ => size,
            };
            let text = format!("{}   •   {what}", projects::ago(v.time));
            (v, text)
        };
        all.into_iter().map(told).collect()
    }
    fn version_path(&self, title: &str) -> Result<PathBuf> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let name = format!("Skia-{now}-{}.{}", plain(title), shared::ENDING);
        Ok(self.place("Recovery")?.join(name))
    }
    /// Once a project has a file, the copies of its earlier work go by the name
    /// of that file, or the start page takes them for work that was lost.
    pub(super) fn copies_named(&mut self) {
        self.copies_named_of(self.key);
    }
    fn copies_named_of(&mut self, key: u64) {
        let Some(p) = self.project_mut(key) else {
            return;
        };
        let Some(title) = p.file.as_deref().map(stem).map(|n| plain(&n)) else {
            return;
        };
        let names = std::mem::take(&mut p.keep.copies);
        self.shelf.versions.chores.push(Chore { key, title, names });
        self.tidy_tick();
    }
    #[cfg(test)]
    pub(super) fn prune_versions(&mut self) {
        self.prune_titled(&self.title.clone());
    }
    fn prune_titled(&mut self, title: &str) {
        self.shelf.versions.chores.push(Chore {
            title: plain(title),
            ..Default::default()
        });
        self.tidy_tick();
    }
    /// What is noted about unsaved work whose copy is at `copy`.
    pub(super) fn lost(&self, copy: PathBuf) -> recovery::Lost {
        recovery::Lost {
            copy,
            title: self.title.clone(),
            file: self.file.clone(),
            version: self.keep.disk,
        }
    }

    // ------------------------------------------------------------ writing

    /// Write a snapshot now instead of waiting for the timer.
    pub fn snapshot(&mut self) -> Result<()> {
        ensure!(!self.capturing(), "Stop recording first");
        self.snapshot_now()?;
        self.shelf.versions.writing.last_mut().unwrap().asked = true;
        self.status = "Writing a snapshot…".into();
        Ok(())
    }
    /// Begin one of the project on show, whatever it shares with earlier ones.
    pub(super) fn snapshot_now(&mut self) -> Result<()> {
        self.hosted_flush();
        let s = self.with_splits(self.truth().clone());
        self.panel.copied(self.now.id);
        self.version_begin((self.key, self.now.id), self.title.clone(), s)
    }
    /// The timer only looks after the project on show, so unsaved work gets a
    /// snapshot before it goes out of sight.
    pub(super) fn back_up(&mut self, old: &mut Self) {
        // Tests without a folder of their own never write to the user's.
        let nowhere = cfg!(test) && self.shelf.root.is_none();
        if !nowhere && self.prefs.set.autosave != 0 {
            self.back_up_always(old);
        }
    }
    pub(super) fn back_up_always(&mut self, old: &mut Self) {
        if !old.dirty() || old.panel.is_copied(old.now.id) {
            return;
        }
        let s = old.with_splits(old.now.session.clone());
        old.panel.copied(old.now.id);
        let of = (old.key, old.now.id);
        if let Err(e) = self.version_begin(of, old.title.clone(), s) {
            old.panel.uncopied();
            self.status = format!("No snapshot of {}: {e:#}", old.title);
        }
    }
    pub(super) fn version_begin(
        &mut self,
        (key, id): (u64, u64),
        title: String,
        s: Session,
    ) -> Result<()> {
        let path = self.version_path(&title)?;
        let desk = &mut self.shelf.versions;
        let (to, memory, halt) = (path.clone(), desk.memory.clone(), desk.halt.clone());
        let work = std::thread::Builder::new().name("snapshot".into());
        let work = work.spawn(move || {
            let watch = |_| match halt.load(Relaxed) {
                false => Ok(()),
                true => Err(std::io::ErrorKind::Interrupted.into()),
            };
            shared::write(&s, &to, &memory, &watch).map(|_| ())
        })?;
        desk.writing.push(Writing {
            key,
            id,
            title,
            path,
            asked: false,
            work,
        });
        Ok(())
    }
    /// A snapshot of the project on show is being written.
    pub(super) fn snapshots(&self) -> bool {
        let all = &self.shelf.versions.writing;
        all.iter().any(|w| w.key == self.key)
    }
    #[cfg(test)]
    pub(super) fn backing_up(&self) -> bool {
        let desk = &self.shelf.versions;
        !desk.writing.is_empty() || desk.tidy.is_some() || !desk.chores.is_empty()
    }
    /// Look after the snapshots under way, and wait for them if asked to.
    pub(super) fn backups_tick(&mut self, wait: bool) -> Result<()> {
        let mut result = Ok(());
        // Those of one project in their order, so that the latest is noted last.
        let mut behind = HashSet::new();
        for w in std::mem::take(&mut self.shelf.versions.writing) {
            if !wait && (behind.contains(&w.key) || !w.work.is_finished()) {
                behind.insert(w.key);
                self.shelf.versions.writing.push(w);
                continue;
            }
            result = result.and(self.version_done(w));
        }
        self.tidy_tick();
        result
    }
    fn version_done(&mut self, w: Writing) -> Result<()> {
        let done = w.work.join();
        let done = done.unwrap_or_else(|_| Err(anyhow::anyhow!("The writer stopped")));
        if let Err(e) = done {
            // It is tried again with the next round of the timer, or when the
            // project is next shown or left.
            if let Some(p) = self.project_mut(w.key).filter(|p| p.panel.is_copied(w.id)) {
                p.panel.uncopied();
            }
            return Err(e.context(format!("No snapshot of {}", w.title)));
        }
        if w.asked {
            self.status = "Snapshot written   •   Snapshots lists them all".into();
        }
        // It may have been saved, changed or closed meanwhile.
        if let Some(p) = self.project_mut(w.key) {
            p.keep.copies.push(w.path.clone());
            let (dirty, same) = (p.dirty(), p.now.id == w.id);
            let lost = p.lost(w.path);
            if dirty {
                self.journal_note(w.key, lost);
                if same {
                    self.takes_settled(Some(w.key));
                }
            } else {
                self.copies_named_of(w.key);
            }
        }
        self.prune_titled(&w.title);
        Ok(())
    }
    /// See to the chores, one round of them after the other.
    fn tidy_tick(&mut self) {
        if self.shelf.versions.tidy.as_ref().is_some_and(|t| t.is_finished()) {
            self.tidy_join();
        }
        let desk = &self.shelf.versions;
        if desk.tidy.is_some() || desk.chores.is_empty() {
            return;
        }
        // Asking for the folder makes it, so only once there is work in it.
        let Ok(dir) = self.place("Recovery") else {
            return;
        };
        let desk = &mut self.shelf.versions;
        let chores = std::mem::take(&mut desk.chores);
        let (memory, halt) = (desk.memory.clone(), desk.halt.clone());
        let held = self.prefs.journal.held();
        let work = move || Desk::tidied(&dir, chores, &held, &memory, &halt);
        let thread = std::thread::Builder::new().name("snapshots".into());
        self.shelf.versions.tidy = thread.spawn(work).ok();
    }
    fn tidy_join(&mut self) {
        let Some(t) = self.shelf.versions.tidy.take() else {
            return;
        };
        for (key, path) in t.join().unwrap_or_default() {
            if let Some(p) = self.project_mut(key) {
                p.keep.copies.push(path);
            }
        }
    }
    /// The program ends and everything is saved. What is being written breaks
    /// off, but files still get their names.
    pub(super) fn versions_end(&mut self) {
        self.shelf.versions.halt.store(true, Relaxed);
        let _ = self.backups_tick(true);
        self.tidy_join();
        self.tidy_tick();
        self.tidy_join();
    }

    // ------------------------------------------------------------ opening

    /// What a snapshot holds, as a project that is in no file yet.
    pub(super) fn from_snapshot(path: &Path) -> Result<Self> {
        let mut next = Self::from_session(Session::open(path)?, title_of(path));
        next.saved = u64::MAX;
        next.keep.copies.push(path.into());
        Ok(next)
    }
    /// Open a snapshot beside whatever is open now.
    pub(super) fn restore(&mut self, path: &Path) -> Result<()> {
        self.tab_open(Self::from_snapshot(path)?)?;
        self.status = format!("Recovered {}   •   Save As keeps it", path.display());
        Ok(())
    }
}

#[cfg(test)]
#[path = "snapshots/tests.rs"]
mod tests;
