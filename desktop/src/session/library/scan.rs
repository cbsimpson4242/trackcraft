// SPDX-License-Identifier: GPL-3.0-or-later
//! The index of the library's folders, on a thread of its own.
//!
//! It begins with what the cache remembers, so that the library is there at
//! once, then reads the folders and looks into files that are new or changed.
//! After that it watches: a folder tells by its time that something came, went
//! or was put in its place, and files that were written over are found by
//! looking at some of them on every round. When nothing else is to be done, it
//! listens to samples for their tempo and pitch.
//!
//! The cache can be deleted at any time.
use crate::lang::say;
use super::*;
#[cfg(test)]
use std::sync::atomic::Ordering::{Acquire, Release};
use std::{
    collections::{HashMap, HashSet},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
        Mutex,
    },
    time::{Duration, Instant},
};

/// Files that an index holds, and how deep folders are looked into.
pub const MAX_FILES: usize = 1_000_000;
const MAX_DEPTH: usize = 32;
/// What the names of things in the user's own folder begin with. They stay the
/// same when the folder moves.
pub const OWN: &str = "library:";
/// Between two rounds of watching.
const ROUND: Duration = Duration::from_millis(1500);
/// Files looked at on every round.
const GLANCE: usize = 4000;
/// While folders are read, the list grows this often.
const SHOW: Duration = Duration::from_millis(700);
/// Samples up to this length are listened to.
const LISTEN: u64 = 60;
const CACHE: u32 = 1;

/// Whether a file is still the same: its time in nanoseconds, and its size.
type Stamp = (u64, u64);
fn stamp(m: &fs::Metadata) -> Stamp {
    let since = m
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok());
    (since.map_or(0, |d| d.as_nanos() as u64), m.len())
}
/// What was read from one file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Read {
    stamp: Stamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    kind: Option<preset::Kind>,
    #[serde(default)]
    about: About,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    devices: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    needs: Vec<Need>,
    #[serde(default)]
    facts: Facts,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sound: Option<Sound>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    trouble: Option<String>,
    /// It was listened to, or there is nothing to hear.
    #[serde(default)]
    heard: bool,
}
/// Where the library is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Places {
    /// The user's own folder. It is made when something is saved.
    pub own: Option<PathBuf>,
    pub more: Vec<PathBuf>,
    /// The file that remembers all of it between two runs.
    pub cache: Option<PathBuf>,
    /// Look for plug-ins as well.
    pub plugins: bool,
}
enum Order {
    Places(Places),
    Book(Arc<Book>),
    /// Read all folders again.
    #[cfg(test)]
    Again,
    /// These files were written by the program itself.
    Look(Vec<PathBuf>),
    /// Another language was chosen: say again what is wrong with something.
    Words,
}
#[derive(Default)]
struct Shared {
    now: Mutex<Arc<Catalogue>>,
    /// Goes up with every new catalogue.
    number: AtomicU64,
    /// Something needs the processor more than listening to samples does.
    quiet: AtomicBool,
    closed: AtomicBool,
    /// Orders that were given and not carried out yet.
    #[cfg(test)]
    ahead: AtomicU64,
}
/// The thread that knows what there is.
pub struct Library {
    shared: Arc<Shared>,
    orders: Sender<Order>,
}
impl Library {
    pub fn open(places: Places, book: Arc<Book>) -> Self {
        let shared = Arc::new(Shared {
            now: Mutex::new(Arc::new(Catalogue {
                busy: true,
                ..Catalogue::default()
            })),
            ..Shared::default()
        });
        let (orders, inbox) = mpsc::channel();
        let own = shared.clone();
        std::thread::spawn(move || {
            Keeper::new(own, places, book).run(&inbox);
        });
        Self { shared, orders }
    }
    pub fn number(&self) -> u64 {
        self.shared.number.load(Relaxed)
    }
    /// The latest list. This only takes a pointer.
    pub fn catalogue(&self) -> Arc<Catalogue> {
        let now = self.shared.now.lock();
        now.map(|n| n.clone()).unwrap_or_default()
    }
    fn order(&self, order: Order) {
        #[cfg(test)]
        self.shared.ahead.fetch_add(1, Relaxed);
        let _ = self.orders.send(order);
    }
    pub fn places(&self, places: Places) {
        self.order(Order::Places(places));
    }
    pub fn book(&self, book: Arc<Book>) {
        self.order(Order::Book(book));
    }
    #[cfg(test)]
    pub fn again(&self) {
        self.order(Order::Again);
    }
    /// Whether the latest list knows of every order so far.
    #[cfg(test)]
    pub fn caught_up(&self) -> bool {
        self.shared.ahead.load(Acquire) == 0
    }
    pub fn look(&self, files: Vec<PathBuf>) {
        self.order(Order::Look(files));
    }
    /// The program speaks another language now.
    pub fn words(&self) {
        self.order(Order::Words);
    }
    pub fn quiet(&self, on: bool) {
        self.shared.quiet.store(on, Relaxed);
    }
}
impl Drop for Library {
    fn drop(&mut self) {
        // Never wait here. A folder may be on a drive that does not answer.
        self.shared.closed.store(true, Relaxed);
    }
}

#[derive(Default)]
struct Dir {
    /// None until it was read.
    time: Option<u64>,
    files: Vec<PathBuf>,
    dirs: Vec<PathBuf>,
    depth: usize,
}
struct Keeper {
    shared: Arc<Shared>,
    places: Places,
    book: Arc<Book>,
    dirs: HashMap<PathBuf, Dir>,
    files: HashMap<PathBuf, Arc<Item>>,
    reads: HashMap<PathBuf, Read>,
    /// What does not come from the user's folders.
    given: Vec<Arc<Item>>,
    /// The files of plug-ins that may run here, and of all that are installed.
    installed: (Vec<PathBuf>, Vec<PathBuf>),
    skipped: usize,
    limited: bool,
    busy: bool,
    /// The cache is behind.
    stale: bool,
    glanced: usize,
    deaf: HashSet<PathBuf>,
}

/// The name under which the user's notes on a file are kept.
pub fn id_of(own: Option<&Path>, path: &Path) -> String {
    match own.and_then(|o| path.strip_prefix(o).ok()) {
        Some(rest) => format!("{OWN}{}", rest.display()),
        None => path.display().to_string(),
    }
}
/// The other way round.
pub fn path_of(own: Option<&Path>, id: &str) -> Option<PathBuf> {
    match id.strip_prefix(OWN) {
        Some(rest) => Some(own?.join(rest)),
        None => Some(PathBuf::from(id)).filter(|p| p.is_absolute()),
    }
}
fn letter(key: f64) -> String {
    key::Key::new((key.round().rem_euclid(12.)) as u8, 0)
        .letter(key.round() as i32)
        .into()
}
/// What another program says about a file that this one cannot read by itself.
/// It is only asked about files that it has just read.
fn ask(path: &Path) -> Option<(Sound, f64)> {
    let tool = trackcraft_native::util::which("ffprobe")?;
    let out = std::process::Command::new(tool)
        .args(["-v", "error", "-protocol_whitelist", "file"])
        .args(["-select_streams", "a:0", "-of", "json"])
        .args([
            "-show_entries",
            "stream=channels,sample_rate:format=duration",
        ])
        .arg("-i")
        .arg(path)
        .stdin(std::process::Stdio::null())
        .output()
        .ok()?;
    let told: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    let stream = told.get("streams")?.get(0)?;
    let sound = Sound {
        channels: stream.get("channels")?.as_u64()? as u16,
        rate: stream.get("sample_rate")?.as_str()?.parse().ok()?,
        bits: 0,
    };
    let seconds = told.get("format")?.get("duration")?.as_str()?;
    Some((sound, seconds.parse().ok()?))
}
/// Look into a file. Never more than its beginning.
fn read(path: &Path, what: What, stamp: Stamp) -> Read {
    let mut out = Read {
        stamp,
        about: About::named(&stem(path)),
        heard: true,
        ..Read::default()
    };
    out.about.date = day(stamp.0 / 1_000_000_000);
    match what {
        What::Preset(_) if path.extension().is_some_and(|e| e == preset::SUFFIX) => {
            // The index is kept for later, whatever the language is then.
            match crate::lang::plainly(|| preset::peek(path)) {
                Ok(head) => {
                    let date = std::mem::take(&mut out.about.date);
                    out.kind = Some(head.kind);
                    out.about = head.about;
                    if out.about.date.is_empty() {
                        out.about.date = date;
                    }
                    if out.about.name.is_empty() {
                        out.about.name = stem(path);
                    }
                    (out.devices, out.needs, out.facts) = (head.devices, head.needs, head.facts);
                }
                Err(e) => {
                    out.about.name = e.name.unwrap_or(out.about.name);
                    out.trouble = Some(e.why);
                }
            }
        }
        What::Preset(_) => out.kind = Some(preset::Kind::Plugin),
        What::Sample => {
            out.heard = false;
            match decode::open(path) {
                Ok(Some(source)) => out.hear_of(source.info()),
                // Another program has to read it, which waits for later.
                Ok(None) => {}
                Err(e) => {
                    (out.trouble, out.heard) = (Some(told!("Cannot be read: {e:#}", e)), true);
                }
            }
        }
        _ => {}
    }
    out
}
impl Read {
    fn hear_of(&mut self, info: &decode::Info) {
        self.sound = Some(Sound {
            channels: info.channels as u16,
            rate: info.rate,
            bits: info.bits,
        });
        let Some(frames) = info.frames.filter(|_| info.rate > 0) else {
            return;
        };
        self.facts.seconds = frames as f64 / f64::from(info.rate);
        if let Some(beats) = info.hint.length(frames, info.rate) {
            self.facts.beats = beats;
            self.about.tempo = (beats * 60. / self.facts.seconds) as f32;
        }
        // Many files say that they are at middle C without meaning it.
        if let Some(root) = info.hint.root.filter(|k| *k != 60) {
            self.about.key = letter(root.into());
        }
        self.about.tidy();
    }
    /// Listen for tempo and pitch, which takes a while.
    fn listen(&mut self, path: &Path) -> Result<()> {
        self.heard = true;
        let t = decode::excerpt(path, LISTEN)?;
        let frames = t.media.frames;
        if self.sound.is_none() {
            // Read by another program, which has told nothing until now.
            if let Some((sound, seconds)) = ask(path) {
                (self.sound, self.facts.seconds) = (Some(sound), seconds);
            }
        }
        if self.facts.seconds == 0. {
            self.facts.seconds = frames as f64 / RATE as f64;
        }
        if self.facts.seconds > LISTEN as f64 {
            return Ok(());
        }
        // The same rules by which the sampler takes a sample in.
        let part = t.media.samples(0, frames.min(RATE as u64 * 4))?;
        let pitch = analysis::pitch(&part).filter(|p| p.certainty >= analysis::Pitch::LEAST);
        // What has a pitch throughout is hardly a loop.
        let tuned = pitch.is_some_and(|p| p.certainty > 0.85);
        if self.about.tempo == 0. && !tuned && self.facts.seconds >= 1. {
            let found = analysis::beats(&t.media, (0, frames), None)?;
            if let Some(b) = found.filter(|b| b.certainty > 0.55) {
                self.about.tempo = b.bpm as f32;
                self.facts.beats = b.count;
            }
        }
        // A chord can look like a note that nobody played, though never clearly.
        let pitch = pitch.filter(|_| tuned);
        if let (true, 0., Some(p)) = (self.about.key.is_empty(), self.about.tempo, pitch) {
            self.about.key = letter(p.key);
        }
        self.about.tidy();
        Ok(())
    }
}

impl Keeper {
    fn new(shared: Arc<Shared>, places: Places, book: Arc<Book>) -> Self {
        Self {
            shared,
            places,
            book,
            dirs: HashMap::new(),
            files: HashMap::new(),
            reads: HashMap::new(),
            given: vec![],
            installed: Default::default(),
            skipped: 0,
            limited: false,
            busy: true,
            stale: false,
            glanced: 0,
            deaf: HashSet::new(),
        }
    }
    fn closed(&self) -> bool {
        self.shared.closed.load(Relaxed)
    }
    fn run(mut self, inbox: &Receiver<Order>) {
        // The factory is there before anything is read.
        self.give();
        self.publish();
        self.recall();
        self.publish();
        self.locate();
        self.walk();
        let mut next = Instant::now() + ROUND;
        loop {
            let left = next.saturating_duration_since(Instant::now());
            let order = match inbox.recv_timeout(left.min(Duration::from_millis(100))) {
                Ok(order) => order,
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {
                    if self.closed() {
                        return;
                    }
                    if Instant::now() >= next {
                        self.watch();
                        next = Instant::now() + ROUND;
                    } else {
                        self.listen();
                    }
                    continue;
                }
            };
            match order {
                Order::Places(p) if p == self.places => {}
                Order::Places(p) => {
                    let cache = self.places.cache != p.cache;
                    self.places = p;
                    self.dirs.clear();
                    self.files.clear();
                    if cache {
                        self.recall();
                    }
                    self.walk();
                }
                Order::Book(b) => self.note(b),
                #[cfg(test)]
                Order::Again => {
                    self.dirs.clear();
                    self.locate();
                    self.walk();
                }
                Order::Words => {
                    self.give();
                    let all: Vec<PathBuf> = self.files.keys().cloned().collect();
                    all.iter().for_each(|p| self.make(p));
                    self.publish();
                }
                Order::Look(files) => {
                    for f in files {
                        self.look(&f);
                    }
                    self.publish();
                }
            }
            #[cfg(test)]
            self.shared.ahead.fetch_sub(1, Release);
        }
    }
    fn publish(&mut self) {
        let mut items: Vec<Arc<Item>> = Vec::with_capacity(self.given.len() + self.files.len());
        items.extend(self.given.iter().cloned());
        items.extend(self.files.values().cloned());
        items.sort_unstable_by(|a, b| {
            let names = a.small_name().cmp(b.small_name());
            names.then_with(|| a.id.cmp(&b.id))
        });
        let new = Arc::new(Catalogue {
            items,
            busy: self.busy,
            files: self.files.len(),
            skipped: self.skipped,
            limited: self.limited,
        });
        let old = match self.shared.now.lock() {
            Ok(mut now) => std::mem::replace(&mut *now, new),
            Err(_) => return,
        };
        self.shared.number.fetch_add(1, Relaxed);
        // Whoever drops it last has some work with it, so let it be this one.
        drop(old);
    }
    fn noted(&self, mut item: Item) -> Arc<Item> {
        if let Some(m) = self.book.marks.get(&item.id) {
            item.note(m);
        }
        item.settle();
        Arc::new(item)
    }
    /// Everything that is not a file of the user: factory settings, plug-ins
    /// and what those offer.
    fn give(&mut self) {
        let mut all = factory::all();
        for path in &self.installed.1 {
            let origin = Origin::File(path.clone());
            let mut i = Item::new(
                path.display().to_string(),
                origin,
                What::Plugin,
                About::named(&stem(path)),
            );
            let known = self.book.offers.iter().filter(|o| o.file == *path);
            i.devices = known.map(|o| o.name.clone()).collect();
            let kind = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or_default();
            i.about.category = kind.to_uppercase();
            if !self.installed.0.contains(path) {
                i.trouble = Some(say("Not approved on this computer yet").into());
            }
            all.push(i);
        }
        for o in &self.book.offers {
            let there = self.installed.1.contains(&o.file);
            for (n, p) in o.presets.iter().enumerate() {
                let id = format!("offer:{}:{n}:{}", o.id, p.name);
                let origin = Origin::Offered(o.file.clone(), o.id.clone(), p.clone());
                let what = What::Preset(preset::Kind::Plugin);
                let mut i = Item::new(id, origin, what, About::named(&p.name));
                i.devices = vec![o.name.clone()];
                i.trouble = match () {
                    _ if !there => Some(told!("{name} is not installed on this computer", name = o.name)),
                    _ if !self.installed.0.contains(&o.file) => {
                        Some(told!("{name} is not approved on this computer", name = o.name))
                    }
                    _ => None,
                };
                all.push(i);
            }
        }
        self.given = all.into_iter().map(|i| self.noted(i)).collect();
    }
    /// See which plug-ins there are. Nothing is started for that.
    fn locate(&mut self) {
        if self.places.plugins {
            self.installed = preset::installed();
            self.give();
        }
    }
    /// New notes of the user.
    fn note(&mut self, book: Arc<Book>) {
        let old = std::mem::replace(&mut self.book, book);
        if old.offers != self.book.offers {
            self.locate();
        }
        if old.marks == self.book.marks {
            // Another collection, which is not a matter of the entries.
            return;
        }
        let new = self.book.clone();
        let same = |id: &str| old.marks.get(id) == new.marks.get(id);
        let changed: Vec<PathBuf> = self
            .files
            .iter()
            .filter(|(_, i)| !same(&i.id))
            .map(|(p, _)| p.clone())
            .collect();
        for p in changed {
            self.make(&p);
        }
        if self.given.iter().any(|i| !same(&i.id)) {
            self.give();
        }
        self.publish();
    }
    fn roots(&self) -> Vec<PathBuf> {
        self.places
            .own
            .iter()
            .chain(&self.places.more)
            .cloned()
            .collect()
    }

    // ------------------------------------------------------------- folders

    /// Read everything that was not read yet.
    fn walk(&mut self) {
        self.busy = true;
        (self.skipped, self.limited) = (0, false);
        let mut shown = Instant::now();
        let mut stack: Vec<(PathBuf, usize)> =
            self.roots().into_iter().rev().map(|r| (r, 0)).collect();
        let mut seen = HashSet::new();
        while let Some((dir, depth)) = stack.pop() {
            // A folder of the library may lie in another one.
            if self.closed() || !seen.insert(dir.clone()) {
                continue;
            }
            self.enter(&dir, depth);
            if let Some(d) = self.dirs.get(&dir) {
                stack.extend(d.dirs.iter().map(|d| (d.clone(), depth + 1)));
            }
            if shown.elapsed() > SHOW {
                self.publish();
                shown = Instant::now();
            }
        }
        // What the cache had and the folders do not.
        self.dirs.retain(|d, _| seen.contains(d));
        let there: HashSet<&PathBuf> = self.dirs.values().flat_map(|d| &d.files).collect();
        self.files.retain(|p, _| there.contains(p));
        self.reads.retain(|p, _| there.contains(p));
        self.busy = false;
        self.publish();
        self.remember();
    }
    /// Read one folder, and look into the files that are new or changed.
    fn enter(&mut self, dir: &Path, depth: usize) {
        let time = fs::metadata(dir).map(|m| stamp(&m).0);
        let list = fs::read_dir(dir);
        let (Ok(time), Ok(list)) = (time, list) else {
            // One of the user's own that is not there yet is no trouble.
            let own = self.places.own.as_deref() == Some(dir) && !dir.exists();
            self.skipped += usize::from(!own);
            self.leave(dir);
            return;
        };
        let mut new = Dir {
            time: Some(time),
            depth,
            ..Dir::default()
        };
        for e in list.flatten() {
            if self.closed() {
                return;
            }
            if e.file_name().as_encoded_bytes().starts_with(b".") {
                continue;
            }
            let Ok(ty) = e.file_type() else { continue };
            let path = e.path();
            // Linked folders are not followed, which also rules out circles.
            if ty.is_dir() {
                match depth < MAX_DEPTH {
                    true => new.dirs.push(path),
                    false => self.skipped += 1,
                }
                continue;
            }
            if what_of(&path).is_none() {
                continue;
            }
            let Ok(m) = fs::metadata(&path) else { continue };
            if !m.is_file() {
                continue;
            }
            if self.files.len() >= MAX_FILES && !self.files.contains_key(&path) {
                self.limited = true;
                continue;
            }
            self.take(&path, stamp(&m));
            new.files.push(path);
        }
        let old = self.dirs.insert(dir.into(), new).unwrap_or_default();
        let now = &self.dirs[dir];
        let files: HashSet<&PathBuf> = now.files.iter().collect();
        let dirs: HashSet<&PathBuf> = now.dirs.iter().collect();
        let gone: Vec<_> = old
            .files
            .into_iter()
            .filter(|f| !files.contains(f))
            .collect();
        let left: Vec<_> = old.dirs.into_iter().filter(|d| !dirs.contains(d)).collect();
        for f in gone {
            self.forget(&f);
        }
        for d in left {
            self.leave(&d);
        }
    }
    fn forget(&mut self, file: &Path) {
        self.files.remove(file);
        self.reads.remove(file);
        self.stale = true;
    }
    /// A folder is gone, with everything in it.
    fn leave(&mut self, dir: &Path) {
        let Some(old) = self.dirs.remove(dir) else {
            return;
        };
        old.files.iter().for_each(|f| self.forget(f));
        old.dirs.iter().for_each(|d| self.leave(d));
    }
    /// A file is there. It is read unless that was done before.
    fn take(&mut self, path: &Path, stamp: Stamp) {
        let known = self.reads.get(path).is_some_and(|r| r.stamp == stamp);
        if known && self.files.contains_key(path) {
            return;
        }
        if !known {
            let Some(what) = what_of(path) else { return };
            self.reads.insert(path.into(), read(path, what, stamp));
            self.deaf.remove(path);
            self.stale = true;
        }
        self.make(path);
    }
    /// The entry of a file from what was read, with the user's notes.
    fn make(&mut self, path: &Path) {
        let (Some(r), Some(what)) = (self.reads.get(path), what_of(path)) else {
            return;
        };
        let what = r.kind.map_or(what, What::Preset);
        let id = id_of(self.places.own.as_deref(), path);
        let mut i = Item::new(id, Origin::File(path.into()), what, r.about.clone());
        (i.devices, i.needs) = (r.devices.clone(), r.needs.clone());
        (i.facts, i.sound, i.bytes) = (r.facts.clone(), r.sound, r.stamp.1);
        let missing = || preset::missing(&i.needs, &self.installed.0, &self.installed.1);
        let waits = || missing().filter(|_| self.places.plugins);
        i.trouble = r.trouble.clone().or_else(waits);
        let foreign = path
            .extension()
            .is_some_and(|e| e == "vstpreset" || e == "clap-preset");
        if foreign {
            self.of_vendor(path, &mut i);
        }
        let item = self.noted(i);
        self.files.insert(path.into(), item);
    }
    /// A preset file in the format of a plug-in: which one it is for.
    fn of_vendor(&self, path: &Path, i: &mut Item) {
        let class = plugins::presets::class_of(path);
        let known = self.book.offers.iter().find(|o| {
            class
                .as_ref()
                .is_some_and(|c| c.eq_ignore_ascii_case(&o.id))
        });
        match known {
            Some(o) => {
                i.devices = vec![o.name.clone()];
                i.needs = vec![Need {
                    id: o.id.clone(),
                    name: o.name.clone(),
                    file: o
                        .file
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into(),
                }];
                i.trouble = preset::missing(&i.needs, &self.installed.0, &self.installed.1);
            }
            None if class.is_some() => {
                i.trouble = Some(say("Its plug-in has not run on this computer yet").into());
            }
            None => {}
        }
    }
    /// The program has written or removed a file itself.
    fn look(&mut self, path: &Path) {
        let Some(dir) = path.parent() else { return };
        match fs::metadata(path) {
            Ok(m) if m.is_file() => {
                self.take(path, stamp(&m));
                // Its folder is read on the next round.
                if let Some(d) = self.dirs.get_mut(dir) {
                    if !d.files.iter().any(|f| f == path) {
                        d.files.push(path.into());
                    }
                }
            }
            _ => {
                self.forget(path);
                if let Some(d) = self.dirs.get_mut(dir) {
                    d.files.retain(|f| f != path);
                }
            }
        }
    }

    // ------------------------------------------------------------ watching

    fn watch(&mut self) {
        let before = self.reads.len();
        let mut changed = false;
        // Folders that came or went are found through the one they are in.
        let roots = self
            .roots()
            .into_iter()
            .filter(|r| !self.dirs.contains_key(r));
        let mut again: Vec<(PathBuf, usize)> =
            roots.filter(|r| r.is_dir()).map(|r| (r, 0)).collect();
        for (dir, d) in &self.dirs {
            if self.closed() {
                return;
            }
            let time = fs::metadata(dir).map(|m| stamp(&m).0).ok();
            if time != d.time {
                again.push((dir.clone(), d.depth));
            }
        }
        while let Some((dir, depth)) = again.pop() {
            if self.closed() {
                return;
            }
            changed = true;
            self.enter(&dir, depth);
            if let Some(d) = self.dirs.get(&dir) {
                let new = d.dirs.iter().filter(|d| !self.dirs.contains_key(*d));
                again.extend(new.map(|d| (d.clone(), depth + 1)));
            }
        }
        changed |= self.glance();
        changed |= before != self.reads.len();
        if changed {
            self.publish();
        }
        if self.stale {
            self.remember();
        }
    }
    /// Look at some files, to see whether they were written over.
    fn glance(&mut self) -> bool {
        if self.files.is_empty() {
            return false;
        }
        self.glanced %= self.files.len();
        let some: Vec<PathBuf> = self
            .files
            .keys()
            .skip(self.glanced)
            .take(GLANCE)
            .cloned()
            .collect();
        self.glanced += some.len();
        let mut changed = false;
        for p in some {
            let Ok(m) = fs::metadata(&p) else { continue };
            if self.reads.get(&p).is_some_and(|r| r.stamp != stamp(&m)) {
                self.take(&p, stamp(&m));
                changed = true;
            }
        }
        changed
    }
    /// Listen to one sample, and rest for as long as that took.
    fn listen(&mut self) {
        if self.shared.quiet.load(Relaxed) {
            return;
        }
        let waits = |(p, r): &(&PathBuf, &Read)| !r.heard && !self.deaf.contains(*p);
        let next = self.reads.iter().find(waits).map(|(p, _)| p.clone());
        let Some(path) = next else { return };
        let begun = Instant::now();
        let mut r = self.reads[&path].clone();
        if r.listen(&path).is_err() {
            // It may be of use all the same.
            self.deaf.insert(path.clone());
        }
        self.reads.insert(path.clone(), r);
        self.make(&path);
        self.stale = true;
        // The list is not made anew for each of thousands.
        let more = self.reads.iter().any(|(_, r)| !r.heard);
        self.busy = false;
        if !more || self.files.len() < 2000 {
            self.publish();
        }
        std::thread::sleep(begun.elapsed().min(Duration::from_millis(400)));
    }

    // --------------------------------------------------------------- cache

    fn recall(&mut self) {
        let Some(path) = self.places.cache.clone() else {
            return;
        };
        let Ok(file) = File::open(path) else { return };
        let mut lines = std::io::BufRead::lines(BufReader::with_capacity(1 << 16, file));
        let first = lines.next().and_then(|l| l.ok());
        if first.and_then(|l| l.parse().ok()) != Some(CACHE) {
            return;
        }
        let roots = self.roots();
        for line in lines.map_while(|l| l.ok()) {
            if self.closed() {
                return;
            }
            let Ok((path, read)) = serde_json::from_str::<(PathBuf, Read)>(&line) else {
                continue;
            };
            let ours = roots.iter().any(|r| path.starts_with(r));
            self.reads.insert(path.clone(), read);
            if ours {
                self.make(&path);
            }
        }
    }
    fn remember(&mut self) {
        self.stale = false;
        let Some(path) = &self.places.cache else {
            return;
        };
        let write = || -> Result<()> {
            fs::create_dir_all(path.parent().context("Missing cache folder")?)?;
            swap_file(path, |out| {
                let mut out = std::io::BufWriter::with_capacity(1 << 16, out);
                writeln!(out, "{CACHE}")?;
                for one in &self.reads {
                    // A name that is no text cannot be kept. It is read again.
                    if let Ok(line) = serde_json::to_string(&one) {
                        writeln!(out, "{line}")?;
                    }
                }
                Ok(out.flush()?)
            })
        };
        // It is only a help for the next start.
        let _ = write();
    }
}
