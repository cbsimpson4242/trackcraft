// SPDX-License-Identifier: GPL-3.0-or-later
//! The index of project files, on a thread of its own. Whoever wants the list
//! says where to look and takes what is there. Nobody ever waits for it.
//!
//! It begins with what the cache remembers and looks only into files that are
//! new or changed. The cache can be deleted at any time.
use super::*;
use std::{
    collections::{HashMap, HashSet},
    fs,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
        mpsc::{self, Receiver, Sender},
        Mutex,
    },
    time::{Duration, Instant},
};

/// Projects that an index holds, entries of folders it looks at for them, and
/// how deep it goes.
const MOST: usize = 20_000;
const ENTRIES: usize = 1_000_000;
const DEPTH: usize = 16;
/// While folders are read, the list grows this often.
const SHOW: Duration = Duration::from_millis(400);
const CACHE_BYTES: u64 = 256 << 20;
const CACHE: u32 = 1;

/// Where to look for projects.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wish {
    /// Folders whose projects are listed, with all folders in them. Links in
    /// them are not followed.
    pub folders: Vec<PathBuf>,
    /// Folders that are left out.
    pub skip: Vec<PathBuf>,
    /// Files that are listed wherever they are, also when they are gone.
    pub files: Vec<PathBuf>,
}
/// All projects that were found.
#[derive(Clone, Debug, Default)]
pub struct List {
    pub all: Vec<Arc<Found>>,
    /// Folders that could not be read, and why.
    pub trouble: Vec<(PathBuf, String)>,
    /// There are more than an index holds.
    pub full: bool,
    /// Everything was looked at for the last wish.
    pub done: bool,
    /// How long that took.
    pub took: Duration,
}
#[derive(Default)]
struct Shared {
    list: Mutex<Arc<List>>,
    /// Counts the lists that were put there.
    number: AtomicU64,
    /// Wishes that wait or are being looked after.
    waiting: AtomicU64,
    /// Files that were looked into so far.
    read: AtomicU64,
    stop: AtomicBool,
}
pub struct Index {
    shared: Arc<Shared>,
    orders: Sender<Wish>,
}
impl Drop for Index {
    fn drop(&mut self) {
        self.shared.stop.store(true, Relaxed);
    }
}
impl Index {
    /// Start the thread. What it finds is remembered in the file `cache`.
    pub fn open(cache: Option<PathBuf>) -> Self {
        let shared = Arc::<Shared>::default();
        let (orders, wishes) = mpsc::channel();
        let mine = shared.clone();
        let run = move || Keeper::new(mine, cache).run(&wishes);
        // Without a thread the list stays empty.
        let _ = std::thread::Builder::new()
            .name("projects".into())
            .spawn(run);
        Self { shared, orders }
    }
    /// Look for projects here from now on, and look again if it is the same.
    pub fn ask(&self, wish: Wish) {
        self.shared.waiting.fetch_add(1, Relaxed);
        if self.orders.send(wish).is_err() {
            self.shared.waiting.store(0, Relaxed);
        }
    }
    pub fn list(&self) -> Arc<List> {
        let list = self.shared.list.lock();
        list.map_or_else(|e| e.into_inner().clone(), |l| l.clone())
    }
    /// It is another number after every change of the list.
    pub fn number(&self) -> u64 {
        self.shared.number.load(Relaxed)
    }
    pub fn busy(&self) -> bool {
        self.shared.waiting.load(Relaxed) > 0
    }
    /// How many files were looked into since the start.
    #[cfg(test)]
    pub fn read(&self) -> u64 {
        self.shared.read.load(Relaxed)
    }
}

struct Keeper {
    shared: Arc<Shared>,
    cache: Option<PathBuf>,
    /// Everything that was ever read, by its file.
    known: HashMap<PathBuf, Arc<Found>>,
    /// The cache does not have all of it.
    news: bool,
}
impl Keeper {
    fn new(shared: Arc<Shared>, cache: Option<PathBuf>) -> Self {
        Self {
            shared,
            cache,
            known: HashMap::new(),
            news: false,
        }
    }
    fn run(mut self, wishes: &Receiver<Wish>) {
        self.remember();
        while let Ok(mut wish) = wishes.recv() {
            let mut taken = 1;
            while let Ok(later) = wishes.try_recv() {
                (wish, taken) = (later, taken + 1);
            }
            if self.look(&wish).is_none() {
                return;
            }
            if std::mem::take(&mut self.news) {
                // It is made again if it cannot be written.
                let _ = self.keep();
            }
            self.shared.waiting.fetch_sub(taken, Relaxed);
        }
    }
    fn stopped(&self) -> Option<()> {
        (!self.shared.stop.load(Relaxed)).then_some(())
    }
    fn show(&self, list: List) {
        let list = Arc::new(list);
        match self.shared.list.lock() {
            Ok(mut l) => *l = list,
            Err(e) => *e.into_inner() = list,
        }
        self.shared.number.fetch_add(1, Relaxed);
    }
    /// Go through all folders of a wish. None if the program ends.
    fn look(&mut self, wish: &Wish) -> Option<()> {
        let begun = Instant::now();
        let mut out = List::default();
        let mut have = HashSet::new();
        // What is known already is there at once. Whether it still is as it
        // was turns out later.
        let before = self.shared.list.lock().ok()?.all.len();
        if before == 0 {
            let under = |p: &Path| {
                wish.folders.iter().any(|f| p.starts_with(f))
                    && !wish.skip.iter().any(|f| p.starts_with(f))
                    || wish.files.iter().any(|f| f == p)
            };
            let all = self.known.values().filter(|f| under(&f.path));
            let all: Vec<_> = all.cloned().collect();
            if !all.is_empty() {
                self.show(List {
                    all,
                    ..List::default()
                });
            }
        }
        for path in &wish.files {
            self.stopped()?;
            if !have.insert(path.clone()) {
                continue;
            }
            match fs::metadata(path).ok().filter(|m| m.is_file()) {
                Some(m) => out.all.push(self.found(path, stamp(&m))),
                None => {
                    let old = self.known.get(path).map(|f| (**f).clone());
                    let old = old.unwrap_or_else(|| Found {
                        path: path.clone(),
                        stamp: (0, 0),
                        seen: None,
                        trouble: String::new(),
                        gone: true,
                    });
                    out.all.push(Arc::new(Found { gone: true, ..old }));
                }
            }
        }
        // The first of them may be a link that the user chose. Further down
        // links are left alone.
        let folders = wish.folders.iter().rev();
        let mut open: Vec<(PathBuf, usize)> = folders.map(|f| (f.clone(), 0)).collect();
        let (mut entries, mut shown) = (0, begun);
        let mut been = HashSet::new();
        while let Some((dir, depth)) = open.pop() {
            self.stopped()?;
            if wish.skip.contains(&dir) || !been.insert(dir.clone()) {
                continue;
            }
            let list = match fs::read_dir(&dir) {
                Ok(l) => l,
                Err(e) => {
                    out.trouble.push((dir, e.to_string()));
                    continue;
                }
            };
            for e in list.flatten() {
                entries += 1;
                if entries > ENTRIES || out.all.len() >= MOST {
                    out.full = true;
                    break;
                }
                let Ok(kind) = e.file_type() else { continue };
                let name = e.file_name();
                if name.as_encoded_bytes().first() == Some(&b'.') {
                    continue;
                }
                let path = e.path();
                if kind.is_dir() {
                    if depth < DEPTH {
                        open.push((path, depth + 1));
                    }
                    continue;
                }
                let tcs = path
                    .extension()
                    .is_some_and(|x| x.eq_ignore_ascii_case("tcs"));
                if !kind.is_file() || !tcs || !have.insert(path.clone()) {
                    continue;
                }
                self.stopped()?;
                let Ok(m) = e.metadata() else { continue };
                out.all.push(self.found(&path, stamp(&m)));
                if shown.elapsed() > SHOW && out.all.len() > before {
                    self.show(out.clone());
                    shown = Instant::now();
                }
            }
            if out.full {
                break;
            }
        }
        out.done = true;
        out.took = begun.elapsed();
        self.show(out);
        Some(())
    }
    /// What is in a file, read again only if it changed.
    fn found(&mut self, path: &Path, stamp: Stamp) -> Arc<Found> {
        if let Some(f) = self.known.get(path).filter(|f| f.stamp == stamp) {
            return f.clone();
        }
        let f = Arc::new(Found::read(path, stamp));
        self.shared.read.fetch_add(1, Relaxed);
        self.known.insert(path.into(), f.clone());
        self.news = true;
        f
    }

    /// One line for the form, then one for each file. A line that cannot be
    /// read only costs a look into that file.
    fn remember(&mut self) {
        let Some(path) = &self.cache else { return };
        let small = fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() < CACHE_BYTES);
        let Some(text) = small.then(|| fs::read(path).ok()).flatten() else {
            return;
        };
        let mut lines = text.split(|b| *b == b'\n');
        if lines.next() != Some(CACHE.to_string().as_bytes()) {
            return;
        }
        let all = lines.filter_map(|l| serde_json::from_slice::<Found>(l).ok());
        self.known = all.map(|f| (f.path.clone(), Arc::new(f))).collect();
    }
    fn keep(&mut self) -> Result<()> {
        let Some(path) = &self.cache else {
            return Ok(());
        };
        if self.known.len() > MOST {
            self.known.retain(|p, _| p.is_file());
        }
        fs::create_dir_all(path.parent().context("Missing cache folder")?)?;
        swap_file(path, |file| {
            let mut out = BufWriter::new(file);
            writeln!(out, "{CACHE}")?;
            for f in self.known.values() {
                // A name that is no text is looked at again every time.
                if let Ok(line) = serde_json::to_string(&**f) {
                    writeln!(out, "{line}")?;
                }
            }
            Ok(out.flush()?)
        })
    }
}
