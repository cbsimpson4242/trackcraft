// SPDX-License-Identifier: GPL-3.0-or-later
//! The plugins of this computer, found without a hand on each file.
//!
//! Looking runs the code of every plugin once, with the user's rights. So it is
//! never done before the user has agreed to that, and approves nothing: a plugin
//! that is chosen from the list is approved like any other.
//!
//! Each class of a file is opened in a process of its own with a limit in time.
//! One that crashes or never answers is blocked, with the reason, and is left
//! alone until its file changes or somebody asks for another try. A file is only
//! looked at again when its size or its time has changed.
use super::{twice::Prefer, *};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

const CENSUS: &str = "plugin-census.json";
pub const MAX_FOLDERS: usize = 32;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Kind {
    #[default]
    Effect,
    Instrument,
    /// Changes notes and has no sound.
    Notes,
}
impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Effect => "effect",
            Self::Instrument => "instrument",
            Self::Notes => "note effect",
        }
    }
}

/// One plugin of a file, or the whole file if it could not even be listed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Found {
    /// Empty for a whole file.
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "plain")]
    pub maker: String,
    #[serde(default, skip_serializing_if = "plain")]
    pub kind: Kind,
    /// It has a window of its own.
    #[serde(default, skip_serializing_if = "plain")]
    pub editor: bool,
    /// Why it cannot be used.
    #[serde(default, skip_serializing_if = "plain")]
    pub problem: String,
    /// It crashed or never answered, and is not run again unasked.
    #[serde(default, skip_serializing_if = "plain")]
    pub blocked: bool,
}

/// What is known about one file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    mark: Mark,
    pub found: Vec<Found>,
}
impl Entry {
    pub fn path(&self) -> &Path {
        &self.mark.path
    }
    /// The name of its format.
    pub fn format(&self) -> &'static str {
        match kind(&self.mark.path) {
            Some("clap") => "CLAP",
            _ => "VST3",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Census {
    /// The user knows that looking runs all of them, and wants that.
    pub agreed: bool,
    /// Look for new and changed files whenever the program starts.
    pub at_start: bool,
    /// Folders beside the usual ones.
    pub folders: Vec<PathBuf>,
    pub files: Vec<Entry>,
    /// Which format is offered of a plugin that is here in both.
    #[serde(skip_serializing_if = "plain")]
    pub prefer: Prefer,
}
impl Default for Census {
    fn default() -> Self {
        Self {
            agreed: false,
            at_start: true,
            folders: vec![],
            files: vec![],
            prefer: Prefer::Both,
        }
    }
}
/// It is changed by one at a time.
static CHANGING: Mutex<()> = Mutex::new(());
impl Census {
    /// An empty one if there is no file or a damaged one.
    pub fn load() -> Self {
        config().map(|d| Self::read(&d)).unwrap_or_default()
    }
    fn read(dir: &Path) -> Self {
        let text = fs::read(dir.join(CENSUS)).ok();
        text.and_then(|t| serde_json::from_slice(&t).ok())
            .unwrap_or_default()
    }
    /// It is read again first, as another window may have changed it.
    pub fn change(edit: impl FnOnce(&mut Self) -> Result<()>) -> Result<Self> {
        Self::change_in(&config()?, edit)
    }
    fn change_in(dir: &Path, edit: impl FnOnce(&mut Self) -> Result<()>) -> Result<Self> {
        let _turn = locked(&CHANGING);
        let mut now = Self::read(dir);
        edit(&mut now)?;
        now.files.sort_by(|a, b| a.mark.path.cmp(&b.mark.path));
        process::write_in(dir, CENSUS, &serde_json::to_vec_pretty(&now)?)?;
        Ok(now)
    }
    /// Look into another folder from now on.
    pub fn add_folder(path: &Path) -> Result<Self> {
        let path = fs::canonicalize(path).context("Folder not found")?;
        ensure!(
            path.is_dir() && path.parent().is_some() && path.to_str().is_some(),
            "Choose a folder"
        );
        Self::change(|c| {
            ensure!(
                !c.folders.contains(&path) && !usual_folders().contains(&path),
                "This folder is on the list already"
            );
            ensure!(
                c.folders.len() < MAX_FOLDERS,
                "Remove a folder before adding another"
            );
            c.folders.push(path);
            Ok(())
        })
    }
    pub fn remove_folder(path: &Path) -> Result<Self> {
        Self::change(|c| {
            c.folders.retain(|f| f != path);
            // What only lies there is forgotten.
            c.files.retain(|f| !f.path().starts_with(path));
            Ok(())
        })
    }
    /// Every plugin that can be used, with its file.
    pub fn usable(&self) -> impl Iterator<Item = (&Entry, &Found)> {
        self.all().filter(|x| x.1.problem.is_empty())
    }
    /// The same, without those that stand back behind another format.
    pub fn offered(&self) -> impl Iterator<Item = (&Entry, &Found)> {
        let all = self.usable().map(|(e, f)| (e.path(), f));
        let hidden = twice::hidden(self.prefer, all);
        self.usable().filter(move |(e, f)| !hidden(e.path(), f))
    }
    /// How many are here in two formats.
    pub fn doubled(&self) -> usize {
        let both = Self {
            prefer: Prefer::Clap,
            ..self.clone()
        };
        both.usable().count() - both.offered().count()
    }
    /// Those with a problem, whether they are blocked or not.
    pub fn troubled(&self) -> impl Iterator<Item = (&Entry, &Found)> {
        self.all().filter(|x| !x.1.problem.is_empty())
    }
    fn all(&self) -> impl Iterator<Item = (&Entry, &Found)> {
        self.files
            .iter()
            .flat_map(|e| e.found.iter().map(move |f| (e, f)))
    }
    /// The files that there are to look at. A test only has its own folders.
    fn paths(&self) -> Vec<PathBuf> {
        let mut roots = if cfg!(test) { vec![] } else { usual_folders() };
        roots.extend(self.folders.iter().cloned());
        find(&roots)
    }
}

/// How far a look has come. Shared with its thread.
#[derive(Default)]
struct Progress {
    done: AtomicUsize,
    all: AtomicUsize,
    stop: AtomicBool,
    /// The process that a plugin is in right now, to be ended with the look.
    now: Mutex<Option<Arc<process::Process>>>,
}
impl Progress {
    /// A process of its own for the next step, unless it is time to stop.
    fn link(&self) -> Result<Link> {
        let link = Link::spawn(None)?;
        let mut now = locked(&self.now);
        ensure!(!self.stop.load(Relaxed), "Stopped");
        *now = Some(link.process.clone());
        Ok(link)
    }
}

/// A look at the plugins of this computer, on a thread of its own.
pub struct Look {
    progress: Arc<Progress>,
    thread: Option<thread::JoinHandle<Result<()>>>,
}
impl Look {
    /// Look at what is new or has changed, or once more at one file alone.
    pub fn start(again: Option<PathBuf>) -> Result<Self> {
        let dir = config()?;
        ensure!(
            Census::read(&dir).agreed,
            "Looking runs every plugin once. Agree to that first"
        );
        let progress = Arc::<Progress>::default();
        let shared = progress.clone();
        let thread = thread::Builder::new()
            .name("plugin census".into())
            .spawn(move || look(&dir, again, &shared))?;
        Ok(Self {
            progress,
            thread: Some(thread),
        })
    }
    /// Files that are done, and all there are to do.
    pub fn progress(&self) -> (usize, usize) {
        let p = &self.progress;
        (p.done.load(Relaxed), p.all.load(Relaxed))
    }
    pub fn is_over(&self) -> bool {
        self.thread.as_ref().is_none_or(|t| t.is_finished())
    }
    /// What came of it, once it is over.
    pub fn end(mut self) -> Result<Census> {
        let thread = self.thread.take().context("It is over already")?;
        thread
            .join()
            .map_err(|_| anyhow!("The search for plugins stopped"))??;
        Ok(Census::load())
    }
}
impl Drop for Look {
    /// Ends it at once, even in the middle of a plugin that hangs.
    fn drop(&mut self) {
        self.progress.stop.store(true, Relaxed);
        if let Some(process) = locked(&self.progress.now).take() {
            process.end(0);
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn look(dir: &Path, again: Option<PathBuf>, progress: &Progress) -> Result<()> {
    let known = Census::read(dir);
    let paths = match &again {
        Some(path) => vec![path.clone()],
        None => known.paths(),
    };
    // Whoever is new or changed.
    let mut due = vec![];
    for path in &paths {
        let Ok(mark) = Mark::of(path) else { continue };
        let same = known.files.iter().any(|f| f.mark == mark);
        if again.is_some() || !same {
            due.push(mark);
        }
    }
    progress.all.store(due.len(), Relaxed);
    for mark in due {
        let found = file(&mark, progress);
        if progress.stop.load(Relaxed) {
            // Whatever it says now is about its end and not about the plugin.
            return Ok(());
        }
        let found = found?;
        // Kept at once, so that nothing is run twice because of a later one.
        Census::change_in(dir, |c| {
            c.files.retain(|f| f.mark.path != mark.path);
            c.files.push(Entry { mark, found });
            Ok(())
        })?;
        progress.done.fetch_add(1, Relaxed);
    }
    if again.is_none() {
        Census::change_in(dir, |c| {
            let here = |f: &Entry| paths.binary_search(&f.mark.path).is_ok();
            c.files.retain(here);
            Ok(())
        })?;
    }
    Ok(())
}
/// Why something cannot be used, and whether it may not be tried again.
fn trouble(e: anyhow::Error) -> (String, bool) {
    let blocked = e.downcast_ref::<Refusal>().is_none();
    (format!("{e:#}"), blocked)
}
/// Looks into one file. Only fails if no plugin is to blame.
fn file(mark: &Mark, progress: &Progress) -> Result<Vec<Found>> {
    let stem = mark.path.file_stem().unwrap_or_default().to_string_lossy();
    let classes = match shelf::scan_in(progress.link()?, mark) {
        Ok(classes) => classes,
        Err(e) => {
            let (problem, blocked) = trouble(e);
            return Ok(vec![Found {
                name: stem.into_owned(),
                problem,
                blocked,
                ..Found::default()
            }]);
        }
    };
    let mut out = vec![];
    for class in classes {
        let link = progress.link()?;
        let mut found = Found {
            id: class.id.clone(),
            name: class.name,
            maker: class.maker.trim().into(),
            ..Found::default()
        };
        match open(link, mark, class.id) {
            Ok(has) => {
                found.editor = has.editor;
                found.kind = match has {
                    Opened {
                        instrument: true,
                        sends: true,
                        silent: true,
                        ..
                    } => Kind::Notes,
                    Opened {
                        instrument: true, ..
                    } => Kind::Instrument,
                    _ => Kind::Effect,
                };
            }
            Err(e) => (found.problem, found.blocked) = trouble(e),
        }
        out.push(found);
    }
    Ok(out)
}
/// Opens one plugin and has it play a little silence.
fn open(link: Link, mark: &Mark, id: String) -> Result<Opened> {
    let request = OpenRequest {
        mark: mark.clone(),
        id,
        changes: vec![],
        editor: false,
        // It may have to make its editor.
        live: kind(&mark.path) == Some("vst3"),
        wanted: Wanted::default(),
        layout: None,
    };
    let mut host = Host::start(link, &request, &[])?;
    host.process(&mut [0.; 2 * MAX_FRAMES])?;
    let mut has = host.has.clone();
    if request.live && has.editor {
        // That only says that it could have one. Whatever goes wrong with it does
        // not keep the plugin from being used.
        let made = host.link().request(helper::WINDOW, &[], OPEN_TIMEOUT);
        has.editor = made.is_ok_and(|x| x == [1]);
    }
    Ok(has)
}
