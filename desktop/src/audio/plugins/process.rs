// SPDX-License-Identifier: GPL-3.0-or-later
//! Processes that plugins run in, and which plugins share one.
//!
//! Everybody can choose how plugins are kept apart, for all of them and for
//! single ones. A plugin that crashes or hangs takes along whatever shares its
//! process, and nothing else. What it took along is told.
//!
//! An export never runs a plugin inside of the program: those that would be
//! share a process instead.
use crate::lang::{own, say};
use super::*;
use std::{collections::BTreeMap, os::unix::process::ExitStatusExt, sync::Weak};

/// What a plugin shares its process with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Apart {
    /// Nothing.
    #[default]
    Own,
    /// The plugins of the same maker.
    Maker,
    /// The plugins of the same track.
    Track,
    /// All that say so.
    Together,
    /// The program itself, which ends with it.
    Inside,
}
impl Apart {
    pub const ALL: [Self; 5] = [
        Self::Own,
        Self::Maker,
        Self::Track,
        Self::Together,
        Self::Inside,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Own => "Own process",
            Self::Maker => "One process per maker",
            Self::Track => "One process per track",
            Self::Together => "One process for all",
            Self::Inside => "Inside the program",
        }
    }
    /// What a crash means then.
    pub fn risk(self) -> &'static str {
        match self {
            Self::Own => "A crash stops this plug-in only.",
            Self::Maker => "A crash stops the plug-ins of the same maker.",
            Self::Track => "A crash stops the plug-ins of the same track.",
            Self::Together => "A crash stops all plug-ins that share the process.",
            Self::Inside => "A crash ends TrackCraft. Save before you try this.",
        }
    }
}

/// How plugins are kept apart on this computer.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rules {
    #[serde(default)]
    pub all: Apart,
    /// By plugin, where it is not the same as for all.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    each: BTreeMap<String, Apart>,
}
const RULES: &str = "plugin-processes.json";
/// What a plugin is called in files of settings.
pub(super) fn name(p: &Plugin) -> String {
    format!("{}|{}", p.id, p.path.display())
}
impl Rules {
    /// Without a file, or with a damaged one, each has a process of its own.
    pub fn load() -> Self {
        let text = config().ok().and_then(|d| fs::read(d.join(RULES)).ok());
        text.and_then(|t| serde_json::from_slice(&t).ok())
            .unwrap_or_default()
    }
    fn store(&self) -> Result<()> {
        write_config(RULES, &serde_json::to_vec_pretty(self)?)
    }
    pub fn of(&self, p: &Plugin) -> Apart {
        self.own(p).unwrap_or(self.all)
    }
    /// What was chosen for this one alone.
    pub fn own(&self, p: &Plugin) -> Option<Apart> {
        self.each.get(&name(p)).copied()
    }
    pub fn set_all(to: Apart) -> Result<Self> {
        let mut now = Self::load();
        now.all = to;
        now.store().map(|_| now)
    }
    pub fn set_own(p: &Plugin, to: Option<Apart>) -> Result<Self> {
        let mut now = Self::load();
        match to {
            Some(to) => now.each.insert(name(p), to),
            None => now.each.remove(&name(p)),
        };
        now.store().map(|_| now)
    }
}
/// Replaces a file in the folder for settings as a whole.
pub fn write_config(name: &str, data: &[u8]) -> Result<()> {
    write_in(&config()?, name, data)
}
/// The same for somebody who was told where the folder is.
pub fn write_in(dir: &Path, name: &str, data: &[u8]) -> Result<()> {
    fs::create_dir_all(dir)?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(data)?;
    file.persist(dir.join(name))?;
    Ok(())
}

// ---- Neighbours on a track ------------------------------------------------------

/// Which instances are on the same track, by a number that the track keeps for
/// as long as one of them is known.
static TRACKS: Mutex<BTreeMap<u64, u64>> = Mutex::new(BTreeMap::new());
/// Tells which instances are neighbours. Each list is one track.
pub fn neighbours(tracks: impl Iterator<Item = Vec<u64>>) {
    let mut all = locked(&TRACKS);
    if all.len() > 1 << 14 {
        all.clear();
    }
    let mut taken = BTreeSet::new();
    for track in tracks.filter(|t| !t.is_empty()) {
        let old = track.iter().filter_map(|uid| all.get(uid).copied());
        let old = old.filter(|n| !taken.contains(n)).min();
        let number = old.unwrap_or_else(live::fresh);
        taken.insert(number);
        all.extend(track.iter().map(|uid| (*uid, number)));
    }
}

// ---- Processes ------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
enum Shared {
    Maker(String),
    Track(u64),
    Together,
}
#[derive(Clone, Debug, PartialEq)]
struct Key {
    what: Shared,
    offline: bool,
    /// Tests run beside each other, each with settings of its own.
    config: PathBuf,
}
/// Processes that others may still come to.
static OPEN: Mutex<Vec<(Key, Weak<Process>)>> = Mutex::new(vec![]);

struct Guest {
    who: u64,
    uid: u64,
    label: String,
}
/// Why a process ended.
#[derive(Clone, Debug)]
struct Fate {
    how: String,
    /// Crashed, rather than having been ended for not answering.
    crashed: bool,
    who: Option<u64>,
}
pub(super) struct Process {
    /// None inside of the program.
    child: Option<Mutex<Child>>,
    /// Guests come through it. A process for one plugin has none.
    door: Option<Arc<UnixStream>>,
    guests: Mutex<Vec<Guest>>,
    /// They are asked one after another, so only one waits at a time.
    opening: Mutex<()>,
    fate: Mutex<Option<Fate>>,
}
impl Process {
    pub fn own(child: Child) -> Arc<Self> {
        Arc::new(Self {
            child: Some(Mutex::new(child)),
            door: None,
            guests: Mutex::default(),
            opening: Mutex::default(),
            fate: Mutex::default(),
        })
    }
    fn shared() -> Result<Arc<Self>> {
        let (child, mut door) = Link::start(None)?;
        door.set_read_timeout(Some(OPEN_TIMEOUT))?;
        door.write_all(&[helper::SHARE, 0, 0, 0, 0])?;
        let mut done = [1; 5];
        let ready = door.read_exact(&mut done).is_ok() && done == [0; 5];
        let new = Self {
            child: Some(Mutex::new(child)),
            door: Some(Arc::new(door)),
            guests: Mutex::default(),
            opening: Mutex::default(),
            fate: Mutex::default(),
        };
        ensure!(ready, "The plugin process did not start");
        Ok(Arc::new(new))
    }
    fn inside() -> Result<Arc<Self>> {
        static INSIDE: Mutex<Option<Arc<Process>>> = Mutex::new(None);
        let mut inside = locked(&INSIDE);
        if let Some(known) = &*inside {
            return Ok(known.clone());
        }
        let new = Arc::new(Self {
            child: None,
            door: Some(house::inside()?),
            guests: Mutex::default(),
            opening: Mutex::default(),
            fate: Mutex::default(),
        });
        *inside = Some(new.clone());
        Ok(new)
    }
    /// The process that a plugin is to run in, unless it gets one of its own.
    pub fn of(plugin: &Plugin, offline: bool) -> Result<Option<Arc<Self>>> {
        let what = match Rules::load().of(plugin) {
            Apart::Own => return Ok(None),
            Apart::Inside if !offline => return Self::inside().map(Some),
            Apart::Together | Apart::Inside => Shared::Together,
            Apart::Track => match locked(&TRACKS).get(&plugin.uid()) {
                Some(track) => Shared::Track(*track),
                None => return Ok(None),
            },
            Apart::Maker => match shelf::maker(plugin) {
                Some(maker) => Shared::Maker(maker.to_lowercase()),
                None => return Ok(None),
            },
        };
        let key = Key {
            what,
            offline,
            config: config()?,
        };
        let mut open = locked(&OPEN);
        open.retain(|p| p.1.strong_count() > 0);
        let known = open.iter().filter(|p| p.0 == key);
        if let Some(p) = known.filter_map(|p| p.1.upgrade()).find(|p| p.lives()) {
            return Ok(Some(p));
        }
        let new = Self::shared()?;
        open.push((key, Arc::downgrade(&new)));
        Ok(Some(new))
    }
    pub fn is_inside(&self) -> bool {
        self.child.is_none()
    }
    /// Others may be in it as well.
    pub fn is_shared(&self) -> bool {
        self.door.is_some()
    }
    fn lives(&self) -> bool {
        // One lock at a time, whatever order others take them in.
        let fated = locked(&self.fate).is_some();
        !fated && self.status().is_none()
    }
    /// How it ended, if it did.
    pub fn status(&self) -> Option<std::process::ExitStatus> {
        locked(self.child.as_ref()?).try_wait().ok().flatten()
    }
    pub fn wait(&self, limit: Duration) -> Option<std::process::ExitStatus> {
        let end = Instant::now() + limit;
        self.child.as_ref()?;
        loop {
            match self.status() {
                None if Instant::now() < end => thread::sleep(Duration::from_millis(2)),
                status => return status,
            }
        }
    }
    /// Lets a guest in and returns the connections to it, for blocks and for
    /// everything else.
    pub fn enter(&self, uid: u64, label: &str) -> Result<(u64, [UnixStream; 2])> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let who = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let door = self.door.as_ref().context("This process has no room")?;
        let (first, a) = UnixStream::pair()?;
        let (second, b) = UnixStream::pair()?;
        pass::send(door, who, [&a, &b]).context("The plugin process has ended")?;
        locked(&self.guests).push(Guest {
            who,
            uid,
            label: label.into(),
        });
        Ok((who, [first, second]))
    }
    pub fn opening(&self) -> MutexGuard<'_, ()> {
        locked(&self.opening)
    }
    pub fn leave(&self, who: u64) {
        // Whoever was there when it ended stays on the list.
        if locked(&self.fate).is_none() {
            locked(&self.guests).retain(|g| g.who != who);
        }
    }
    /// Those that a guest shares or shared the process with.
    pub fn others(&self, who: u64) -> Vec<(u64, String)> {
        let all = locked(&self.guests);
        let others = all.iter().filter(|g| g.who != who);
        others.map(|g| (g.uid, g.label.clone())).collect()
    }
    pub fn blames_another(&self, who: u64) -> bool {
        let fate = locked(&self.fate);
        fate.as_ref()
            .is_some_and(|f| f.who.is_some_and(|w| w != who))
    }
    /// Ends it, on account of a guest that does not answer.
    pub fn end(&self, who: u64) {
        let Some(child) = &self.child else { return };
        let mut child = locked(child);
        if self.is_shared() && child.try_wait().is_ok_and(|s| s.is_none()) {
            self.condemn(who);
        }
        super::end(&mut child);
    }
    fn condemn(&self, who: u64) {
        locked(&self.fate).get_or_insert(Fate {
            how: late().to_string(),
            crashed: false,
            who: Some(who),
        });
    }
    /// A guest does not answer, so a process that it shares is about to end.
    /// What there is to say about that, unless something was said already.
    pub fn give_up(&self, who: u64) -> Option<String> {
        if !self.is_shared() || locked(&self.fate).is_some() {
            return None;
        }
        self.condemn(who);
        Some(self.words(who, locked(&self.fate).as_ref()?))
    }
    /// What there is to say to a guest whose connection has closed, after
    /// waiting that long for the end of the process.
    pub fn explain(&self, who: u64, limit: Duration) -> String {
        let status = self.wait(limit);
        let mut fate = locked(&self.fate);
        let Some(status) = status else {
            return say("The plugin process closed its connection").into();
        };
        if !self.is_shared() {
            return told!("The plugin process crashed ({status})", status);
        }
        let fate = fate.get_or_insert_with(|| {
            let mut words = [0; 9];
            let blamed = self.door.as_ref().is_some_and(|door| {
                let _ = door.set_read_timeout(Some(Duration::from_millis(1)));
                (&**door).read_exact(&mut words).is_ok() && words[0] == house::LAST_WORDS
            });
            let who = u64::from_ne_bytes(words[1..].try_into().unwrap());
            Fate {
                how: status.to_string(),
                crashed: status.signal().is_some(),
                who: Some(who).filter(|w| blamed && *w != 0),
            }
        });
        self.words(who, fate)
    }
    fn words(&self, who: u64, fate: &Fate) -> String {
        let all = locked(&self.guests);
        let label = |who: u64| all.iter().find(|g| g.who == who).map(|g| g.label.clone());
        let others: Vec<&str> = all
            .iter()
            .filter(|g| g.who != who)
            .map(|g| g.label.as_str())
            .collect();
        let along = match &others[..] {
            [] => String::new(),
            some => told!(". It took {list} along, in the same process", list = list(some)),
        };
        let how = &fate.how;
        match fate.who {
            Some(w) if w == who && fate.crashed => {
                told!("The plugin process crashed ({how}){along}", how, along)
            }
            Some(w) if w == who => format!("{how}{along}"),
            Some(w) => {
                let label = label(w).unwrap_or(told!("another plugin"));
                let what = if fate.crashed {
                    told!("crashed ({how})", how)
                } else {
                    told!("did not respond in time")
                };
                told!("Stopped along with {label}, which {what} in the same process", label, what)
            }
            // A thread that a plugin made on its own.
            None => told!(
                "The plugin process crashed ({how}). One of the plugins in it did it: {map}",
                how,
                map = list(&all.iter().map(|g| g.label.as_str()).collect::<Vec<_>>())
            ),
        }
    }
}
fn list(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => one.to_string(),
        [first @ .., last] => told!("{first} and {last}", first = first.join(", "), last = own(last)),
    }
}
impl Drop for Process {
    /// The last one to leave asks it to end in peace. One for a single plugin is
    /// ended by its `Link`.
    fn drop(&mut self) {
        let (Some(door), true) = (self.door.take(), self.child.is_some()) else {
            return;
        };
        let fated = locked(&self.fate).is_some() || self.status().is_some();
        let _ = door.shutdown(std::net::Shutdown::Both);
        let limit = Duration::from_millis(if cfg!(test) { 5000 } else { 250 });
        let status = self.wait(limit);
        #[cfg(test)]
        assert!(thread::panicking() || fated || status.is_some_and(|s| s.success()));
        let _ = (fated, status);
        if let Some(child) = &self.child {
            super::end(&mut locked(child));
        }
    }
}
