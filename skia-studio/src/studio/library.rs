// SPDX-License-Identifier: GPL-3.0-or-later
//! Searchable samples, MIDI and projects, plus the Save As and rename prompts.
//! Indexing and preview decoding run off the UI thread. Nothing is decoded or
//! played until the user asks, and a project preview never hosts its plugins.
use super::*;
use crate::bridge::Tool;
use hound::{SampleFormat, WavReader, WavWriter};
use std::{
    collections::{BTreeSet, HashSet},
    fs,
    io::BufWriter,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
        Arc,
    },
};
use trackcraft_native::media::{DecodeSpec, Decoder, FrameSource};

const RESULTS: usize = 8;
const MAX_FILES: usize = 50_000;
const MAX_DEPTH: usize = 32;
const MAX_FOLDERS: usize = 32;
const MAX_NAME: usize = 80;
const MAX_PATH: usize = 1024;
const PREVIEW: u64 = 30;
const PREVIEW_BARS: u32 = 16;
const PREVIEW_PROJECT: u64 = 1 << 30;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Sample,
    Midi,
    Project,
}
impl Kind {
    fn of(path: &Path) -> Option<Self> {
        Some(
            match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
                "tcs" => Self::Project,
                "mid" | "midi" => Self::Midi,
                "wav" | "flac" | "mp3" | "ogg" | "opus" | "aif" | "aiff" | "m4a" => Self::Sample,
                _ => return None,
            },
        )
    }
    fn name(self) -> &'static str {
        match self {
            Self::Sample => "Audio",
            Self::Midi => "MIDI",
            Self::Project => "Project",
        }
    }
}
const SHOW: [&str; 5] = ["All", "Audio", "MIDI", "Projects", "Favorites"];

struct Entry {
    path: PathBuf,
    kind: Kind,
    /// Lowercase path below the indexed folder.
    key: String,
}
#[derive(Default)]
struct Index {
    entries: Vec<Entry>,
    limited: bool,
    skipped: usize,
}
struct Scan {
    worker: Option<JoinHandle<Index>>,
    stop: Arc<AtomicBool>,
    found: Arc<AtomicUsize>,
}
impl Drop for Scan {
    fn drop(&mut self) {
        // Never wait here. A folder may be on a stalled network drive.
        self.stop.store(true, Relaxed);
    }
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    folders: Vec<PathBuf>,
    favorites: BTreeSet<PathBuf>,
}
impl Settings {
    fn load(path: &Path) -> Result<Self> {
        if !path.try_exists()? {
            return Ok(Self {
                folders: vec![home()?.join("Music")],
                favorites: BTreeSet::new(),
            });
        }
        let read = || -> Result<Self> {
            ensure!(path.metadata()?.len() < 4 << 20, "File too large");
            let s: Self = serde_json::from_slice(&fs::read(path)?)?;
            ensure!(
                s.folders.len() <= MAX_FOLDERS
                    && s.folders
                        .iter()
                        .chain(&s.favorites)
                        .all(|p| p.is_absolute()),
                "Invalid folders"
            );
            Ok(s)
        };
        read().with_context(|| format!("Library settings unreadable: {}", path.display()))
    }
    fn save(&self, path: &Path) -> Result<()> {
        fs::create_dir_all(path.parent().context("Missing settings folder")?)?;
        session::atomic_file(path, true, |file| {
            Ok(serde_json::to_writer_pretty(file, self)?)
        })
    }
}

#[derive(Clone, PartialEq, Debug)]
enum Field {
    Search,
    Folder,
    SaveAs,
    /// Position and name when the prompt opened.
    Track(usize, String),
    Project,
    /// Track and slot of a clip, or a scene without a track.
    Launch(Option<usize>, usize),
    /// A page of remote controls, or one of its knobs.
    Remote(bool),
}
struct Edit {
    field: Field,
    text: String,
    /// Suggested text. Typing replaces it and backspace edits it.
    fresh: bool,
    /// Search to restore on cancel.
    before: String,
}
#[derive(Default)]
pub(super) struct Library {
    open: bool,
    back: Option<crate::bridge::Tab>,
    edit: Option<Edit>,
    config: Option<PathBuf>,
    settings: Settings,
    entries: Vec<Entry>,
    /// Positions of matching entries.
    view: Vec<usize>,
    query: String,
    show: usize,
    page: usize,
    selected: Option<PathBuf>,
    scan: Option<Scan>,
    decode: Option<JoinHandle<Result<Session>>>,
    /// File waiting for its decoder. Cleared when the user cancels.
    wanted: Option<String>,
    preview: Option<(Playback, u64)>,
    saving: Option<(PathBuf, u64, Arc<AtomicBool>)>,
}

impl Library {
    fn config(&self) -> Result<PathBuf> {
        if let Some(p) = &self.config {
            return Ok(p.clone());
        }
        let dir = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or(home()?.join(".config"));
        Ok(dir.join("trackcraft/library.json"))
    }
    /// Reads the file again first, so another window's changes and an
    /// unreadable file are both kept.
    fn configure(&mut self, change: impl FnOnce(&mut Settings) -> Result<()>) -> Result<()> {
        let path = self.config()?;
        let mut next = Settings::load(&path)?;
        change(&mut next)?;
        next.save(&path)?;
        self.settings = next;
        Ok(())
    }
    fn rescan(&mut self) {
        let (stop, found) = (Arc::<AtomicBool>::default(), Arc::<AtomicUsize>::default());
        let (settings, halt, count) = (self.settings.clone(), stop.clone(), found.clone());
        self.scan = Some(Scan {
            worker: Some(std::thread::spawn(move || index(&settings, &halt, &count))),
            stop,
            found,
        });
    }
    fn refilter(&mut self) {
        let query = self.query.to_lowercase();
        let words: Vec<_> = query.split_whitespace().collect();
        self.view = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                let shown = match self.show {
                    1 => e.kind == Kind::Sample,
                    2 => e.kind == Kind::Midi,
                    3 => e.kind == Kind::Project,
                    4 => self.settings.favorites.contains(&e.path),
                    _ => true,
                };
                shown && words.iter().all(|w| e.key.contains(w))
            })
            .map(|(i, _)| i)
            .collect();
        self.page = self.page.min(self.pages() - 1);
    }
    fn pages(&self) -> usize {
        self.view.len().div_ceil(RESULTS).max(1)
    }
    fn results(&self) -> impl Iterator<Item = &Entry> {
        self.view
            .iter()
            .skip(self.page * RESULTS)
            .take(RESULTS)
            .filter_map(|&i| self.entries.get(i))
    }
    fn quiet(&mut self) -> Result<()> {
        self.wanted = None;
        match self.preview.take() {
            Some((mut p, _)) => p.stop(),
            None => Ok(()),
        }
    }
    fn begin(&mut self, field: Field, text: String) {
        self.edit = Some(Edit {
            fresh: !text.is_empty(),
            before: self.query.clone(),
            field,
            text,
        });
    }
    fn prompt(&self) -> Option<&Edit> {
        self.edit
            .as_ref()
            .filter(|e| !matches!(e.field, Field::Search | Field::Folder))
    }
}

fn index(settings: &Settings, stop: &AtomicBool, found: &AtomicUsize) -> Index {
    let mut out = Index::default();
    let mut dirs = HashSet::new();
    'folders: for root in &settings.folders {
        let root = fs::canonicalize(root).unwrap_or_else(|_| root.clone());
        let mut stack = vec![(root.clone(), 0)];
        while let Some((dir, depth)) = stack.pop() {
            if !dirs.insert(dir.clone()) {
                continue;
            }
            let Ok(list) = fs::read_dir(&dir) else {
                out.skipped += 1;
                continue;
            };
            for item in list.flatten() {
                if stop.load(Relaxed) {
                    return out;
                }
                if item.file_name().as_encoded_bytes().starts_with(b".") {
                    continue;
                }
                let (path, Ok(ty)) = (item.path(), item.file_type()) else {
                    continue;
                };
                // Linked folders are not followed, which also rules out cycles.
                if ty.is_dir() {
                    if depth < MAX_DEPTH {
                        stack.push((path, depth + 1));
                    } else {
                        out.skipped += 1;
                    }
                    continue;
                }
                let Some(kind) = Kind::of(&path) else {
                    continue;
                };
                if !(ty.is_file() || ty.is_symlink() && path.is_file()) {
                    continue;
                }
                if out.entries.len() == MAX_FILES {
                    out.limited = true;
                    break 'folders;
                }
                let key = path.strip_prefix(&root).unwrap_or(&path);
                out.entries.push(Entry {
                    key: key.to_string_lossy().to_lowercase(),
                    kind,
                    path,
                });
                found.store(out.entries.len(), Relaxed);
            }
        }
    }
    // Favorites stay reachable after their folder leaves the library.
    let known: HashSet<_> = out.entries.iter().map(|e| e.path.clone()).collect();
    for path in &settings.favorites {
        if stop.load(Relaxed) {
            return out;
        }
        if let Some(kind) = Kind::of(path).filter(|_| !known.contains(path) && path.is_file()) {
            out.entries.push(Entry {
                key: file_name(path).to_lowercase(),
                kind,
                path: path.clone(),
            });
        }
    }
    out.entries
        .sort_by_cached_key(|e| (file_name(&e.path).to_lowercase(), e.path.clone()));
    out
}
fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}
fn stem(path: &Path) -> String {
    path.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}
/// End of the text being typed, with a caret.
fn typed(e: &Edit) -> String {
    if e.fresh {
        return format!("[{}]", e.text);
    }
    let n = e.text.chars().count();
    if n > 28 {
        format!("…{}|", e.text.chars().skip(n - 27).collect::<String>())
    } else {
        format!("{}|", e.text)
    }
}
fn expand(text: &str) -> Result<PathBuf> {
    let path = match text.strip_prefix("~/") {
        Some(rest) => home()?.join(rest),
        None if text == "~" => home()?,
        None => PathBuf::from(text),
    };
    ensure!(path.is_absolute(), "Type a full path starting with / or ~/");
    Ok(path)
}
fn clean_name(text: &str) -> Result<String> {
    let name = text.trim();
    ensure!(!name.is_empty(), "Type a name first");
    ensure!(
        name.chars().count() <= MAX_NAME && !name.chars().any(char::is_control),
        "Use a name up to {MAX_NAME} characters"
    );
    Ok(name.into())
}
/// A bare name goes in `dir`. A path must name an existing folder. Existing
/// files are refused here and again when the finished file is put in place.
fn target(text: &str, dir: impl FnOnce() -> Result<PathBuf>) -> Result<PathBuf> {
    let text = text.trim();
    ensure!(
        !text.is_empty() && !text.ends_with('/'),
        "Type a file name first"
    );
    let mut path = if text.contains('/') {
        expand(text)?
    } else {
        dir()?.join(text)
    };
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .context("Type a file name")?;
    let base = match name.rsplit_once('.') {
        Some((base, ext)) if ext.eq_ignore_ascii_case("tcs") => base,
        _ => name,
    }
    .trim();
    ensure!(
        !base.is_empty() && !base.starts_with('.') && base.len() <= 200,
        "Choose a visible file name up to 200 bytes"
    );
    let name = format!("{base}.tcs");
    path.set_file_name(name);
    ensure!(
        path.parent().is_some_and(Path::is_dir),
        "That folder does not exist"
    );
    ensure!(
        path.symlink_metadata().is_err(),
        "{} already exists. Choose another name",
        file_name(&path)
    );
    Ok(path)
}

/// The first seconds of a file, without decoding or storing the rest.
fn excerpt(path: &Path) -> Result<session::Track> {
    ensure!(path.is_file(), "Not a regular audio file");
    let limit = (RATE as u64 * PREVIEW) as usize;
    let temp = tempfile::NamedTempFile::new()?;
    let mut out = WavWriter::new(BufWriter::new(temp.as_file()), session::spec())?;
    let native = WavReader::open(path)
        .ok()
        .filter(|w| w.spec().sample_rate == RATE && matches!(w.spec().channels, 1 | 2));
    if let Some(mut wav) = native {
        let s = wav.spec();
        let count = limit * s.channels as usize;
        let mut emit = |x: f32| -> Result<()> {
            for _ in 0..3 - s.channels {
                out.write_sample(x)?;
            }
            Ok(())
        };
        if s.sample_format == SampleFormat::Float {
            for x in wav.samples::<f32>().take(count) {
                emit(x?)?;
            }
        } else {
            let scale = 2f32.powi(s.bits_per_sample as i32 - 1);
            for x in wav.samples::<i32>().take(count) {
                emit(x? as f32 / scale)?;
            }
        }
    } else {
        let mut decoder = Decoder::start(DecodeSpec {
            path,
            seek: 0.,
            duration: Some(PREVIEW as f64),
            channels: 2,
            out_rate: Some(RATE),
            rubberband: None,
            log: None,
        })
        .context("This format or rate needs FFmpeg")?;
        let mut block = [0.; 8192];
        loop {
            let n = decoder.read(&mut block)?;
            if n == 0 {
                break;
            }
            for &x in &block[..n * 2] {
                out.write_sample(x)?;
            }
        }
        decoder.finish()?;
    }
    out.finalize()?;
    session::Track::take(temp.path(), 0)
}
/// A session used only for listening. External plugins are removed before any
/// audio graph exists, so previewing a received project runs none of them.
fn prepare(path: &Path, kind: Kind) -> Result<Session> {
    let mut s = Session::default();
    match kind {
        Kind::Sample => s.tracks.push(excerpt(path)?),
        Kind::Midi => {
            let file = session::read_sequence(path, s.bpm)?;
            s.bpm = file.bpm.unwrap_or(s.bpm).clamp(30, 300);
            for mut part in file.parts {
                part.bpm = s.bpm;
                part.resize(part.bars.min(PREVIEW_BARS));
                if !part.notes.is_empty() {
                    s.tracks.push(session::sequence_track(
                        "Preview".into(),
                        part,
                        Voice::Saw,
                        0,
                        &[],
                    )?);
                }
            }
            ensure!(!s.tracks.is_empty(), "No notes in the first bars");
        }
        Kind::Project => {
            ensure!(
                path.metadata()?.len() <= PREVIEW_PROJECT,
                "This project is too large to preview. Load it instead"
            );
            s = Session::open(path)?;
            for t in &mut s.tracks {
                t.lane.plugin = None;
            }
            ensure!(!s.tracks.is_empty(), "This project is empty");
        }
    }
    Ok(s)
}

impl Studio {
    /// The library or one of its prompts is shown in place of the F1 page.
    pub fn library_active(&self) -> bool {
        self.library.open
            && self.tab == crate::bridge::Tab::Tools(0)
            && self.panel.browser.is_none()
    }
    /// Key presses belong to a text field while this is true.
    pub fn library_typing(&self) -> bool {
        self.library_active() && self.library.edit.is_some() || self.patch_typing()
    }
    /// Background work or a preview will change the page without input.
    #[allow(dead_code)]
    pub fn library_pending(&self) -> bool {
        let l = &self.library;
        l.scan.is_some() || l.wanted.is_some() || l.preview.is_some() || l.saving.is_some()
    }
    /// Opens the library (0), Save As (1), rename track (2), rename project (3)
    /// or rename the focused clip or scene (4).
    pub fn library_open(&mut self, mode: usize) -> Result<()> {
        ensure!(
            !self.live.running || mode == 4,
            "Stop the performance first"
        );
        ensure!(
            !self.recording() && !self.midi_recording(),
            "Stop recording first"
        );
        self.release()?;
        self.finish_write();
        self.envelope.mode = 0;
        let (field, text, status) = match mode {
            0 => (None, String::new(), ""),
            1 => (
                Some(Field::SaveAs),
                self.title.replace('/', "-"),
                "Type a name or full path • Enter saves • Esc cancels • Existing files are kept",
            ),
            2 => {
                let t = self
                    .now
                    .session
                    .tracks
                    .get(self.now.track)
                    .context("Select a track first")?;
                (
                    Some(Field::Track(self.now.track, t.lane.name.clone())),
                    t.lane.name.clone(),
                    "Type a track name • Backspace edits • Enter renames • Esc cancels",
                )
            }
            3 => (
                Some(Field::Project),
                self.title.clone(),
                "Type a project name • Backspace edits • Enter renames • Esc cancels",
            ),
            4 => {
                let (track, j, name) = self.grid_label();
                (
                    Some(Field::Launch(track, j)),
                    name,
                    "Type a name • Backspace edits • Enter keeps it, also empty • Esc cancels",
                )
            }
            5 | 6 => (
                Some(Field::Remote(mode == 6)),
                self.remote_label(mode == 6),
                "Type a name • Backspace edits • Enter renames • Esc cancels",
            ),
            _ => anyhow::bail!("Unknown library page"),
        };
        if !self.library_active() {
            self.library.back = Some(self.tab);
        }
        self.library.quiet()?;
        self.library.open = true;
        self.library.edit = None;
        self.tab = crate::bridge::Tab::Tools(0);
        self.panel.browser = None;
        self.panel.tools.clear();
        self.panel.focus = None;
        self.status = status.into();
        if let Some(field) = field {
            self.library.begin(field, text);
            self.panel.focus = Some(0);
            return Ok(());
        }
        // Opening again also picks up new files.
        let path = self.library.config()?;
        let loaded = Settings::load(&path);
        let failed = loaded.as_ref().err().map(|e| format!("{e:#}"));
        if let Ok(s) = loaded {
            self.library.settings = s;
        }
        self.library.rescan();
        self.status = failed.unwrap_or("Indexing library…".into());
        Ok(())
    }
    pub(super) fn library_close(&mut self) -> Result<()> {
        if self.library_active() {
            if let Some(tab) = self.library.back.take() {
                self.tab = tab;
            }
            self.panel.focus = None;
            self.panel.tools.clear();
        }
        self.library.open = false;
        self.library.edit = None;
        self.library.quiet()
    }
    pub(super) fn library_tools(&self) -> Vec<Tool> {
        let l = &self.library;
        if let Some(e) = l.prompt() {
            let (group, label, confirm) = match e.field {
                Field::SaveAs => ("Save as", "File", "Save"),
                Field::Track(..) => ("Rename track", "Name", "Rename"),
                Field::Launch(Some(_), _) => ("Rename clip", "Name", "Rename"),
                Field::Launch(..) => ("Rename scene", "Name", "Rename"),
                Field::Remote(false) => ("Rename page", "Name", "Rename"),
                Field::Remote(true) => ("Rename knob", "Name", "Rename"),
                _ => ("Rename project", "Name", "Rename"),
            };
            return vec![
                tool(group, label, typed(e), true),
                tool(group, confirm, "Enter", false),
                tool(group, "Cancel", "Esc", false),
            ];
        }
        let field = |f: Field| l.edit.as_ref().filter(|e| e.field == f);
        let search = field(Field::Search);
        let folder = field(Field::Folder);
        let favorite = |p: &Path| l.settings.favorites.contains(p);
        let selected = l.selected.as_deref();
        let mut list = vec![
            tool(
                "Library",
                "Search",
                match search {
                    Some(e) => typed(e),
                    None if l.query.is_empty() => "Type".into(),
                    None => l.query.clone(),
                },
                search.is_some() || !l.query.is_empty(),
            ),
            tool("Library", "Show", SHOW[l.show], l.show > 0),
            tool(
                "Library",
                "Page",
                match &l.scan {
                    Some(s) if l.entries.is_empty() => {
                        format!("Indexing {}", s.found.load(Relaxed))
                    }
                    _ => format!("{}/{}", l.page + 1, l.pages()),
                },
                false,
            ),
            tool(
                "Library",
                "Add folder",
                folder.map_or_else(|| format!("{} in use", l.settings.folders.len()), typed),
                folder.is_some(),
            ),
            tool(
                "Selected",
                "Preview",
                if l.wanted.is_some() {
                    "Preparing"
                } else if l.preview.is_some() {
                    "Stop"
                } else {
                    "Play"
                },
                l.wanted.is_some() || l.preview.is_some(),
            ),
            tool(
                "Selected",
                "Load",
                selected.map_or("Select a file".into(), file_name),
                false,
            ),
            tool(
                "Selected",
                "Favorite",
                if selected.is_some_and(favorite) {
                    "On"
                } else {
                    "Off"
                },
                selected.is_some_and(favorite),
            ),
            tool("Selected", "Close", "×", false),
        ];
        for (i, e) in l.results().enumerate() {
            list.push(tool(
                ["Files", "More files"][i / 4],
                &file_name(&e.path),
                if favorite(&e.path) {
                    format!("Favorite • {}", e.kind.name())
                } else {
                    e.kind.name().into()
                },
                selected == Some(e.path.as_path()),
            ));
        }
        list
    }
    pub(super) fn library_tool(&mut self, i: usize, d: i32) -> Result<()> {
        ensure!(self.library_active(), "Open the library first");
        ensure!(!self.live.running, "Stop the performance first");
        ensure!(
            !self.recording() && !self.midi_recording(),
            "Stop recording first"
        );
        if self.library.prompt().is_some() {
            return match i {
                0 => Ok(()),
                1 => self.library_enter(),
                2 => self.library_cancel(),
                _ => anyhow::bail!("Control changed"),
            };
        }
        // Leaving a field keeps the search and drops a half-typed folder.
        self.library.edit = None;
        match i {
            0 => {
                let query = self.library.query.clone();
                self.library.begin(Field::Search, query);
                self.status = "Type to search names and folders • Enter keeps • Esc cancels".into();
            }
            1 => {
                self.library.show =
                    (self.library.show as i32 + d).rem_euclid(SHOW.len() as i32) as usize;
                self.library.page = 0;
                self.library.refilter();
                self.library_count();
            }
            2 => {
                let pages = self.library.pages() as i32;
                self.library.page = (self.library.page as i32 + d).rem_euclid(pages) as usize;
            }
            3 if d < 0 => {
                let mut gone = None;
                self.library.configure(|s| {
                    gone = Some(s.folders.pop().context("No folders to remove")?);
                    Ok(())
                })?;
                self.library.rescan();
                self.status = format!(
                    "Removed {} from the library. Its files are untouched",
                    gone.unwrap_or_default().display()
                );
            }
            3 => {
                self.library.begin(Field::Folder, String::new());
                self.status =
                    "Type a folder path, then Enter • Right-click removes the last folder".into();
            }
            4 => self.library_preview()?,
            5 => self.library_load()?,
            6 => {
                let path = self.library_selection()?;
                ensure!(path.to_str().is_some(), "Rename this file to use Unicode");
                let mut on = false;
                self.library.configure(|s| {
                    on = !s.favorites.remove(&path);
                    if on {
                        s.favorites.insert(path.clone());
                    }
                    Ok(())
                })?;
                self.library.refilter();
                self.status = if on {
                    "Added to favorites"
                } else {
                    "Removed from favorites"
                }
                .into();
            }
            7 => {
                self.library_close()?;
                self.status = "Library closed".into();
            }
            _ => {
                let path = self
                    .library
                    .results()
                    .nth(i - 8)
                    .context("File list changed")?
                    .path
                    .clone();
                if self.library.selected.as_ref() != Some(&path) {
                    self.library.quiet()?;
                }
                self.status = path.display().to_string();
                self.library.selected = Some(path);
            }
        }
        Ok(())
    }
    fn library_selection(&self) -> Result<PathBuf> {
        self.library
            .selected
            .clone()
            .context("Select a file from the list first")
    }
    fn library_count(&mut self) {
        let l = &self.library;
        self.status = format!("{} of {} files", l.view.len(), l.entries.len());
    }
    fn library_preview(&mut self) -> Result<()> {
        if self.library.wanted.is_some() || self.library.preview.is_some() {
            self.library.quiet()?;
            self.status = "Preview stopped".into();
            return Ok(());
        }
        let path = self.library_selection()?;
        ensure!(
            self.library.decode.is_none(),
            "The last preview is still closing. Try again"
        );
        let kind = Kind::of(&path).context("Unsupported file")?;
        self.pause()?;
        let name = file_name(&path);
        self.status = format!("Preparing {name}…");
        self.library.wanted = Some(name);
        self.library.decode = Some(std::thread::spawn(move || prepare(&path, kind)));
        Ok(())
    }
    fn library_load(&mut self) -> Result<()> {
        let path = self.library_selection()?;
        self.library.quiet()?;
        let project = Kind::of(&path) == Some(Kind::Project);
        // Opening a project replaces the whole studio. Keep the library.
        let library = std::mem::take(&mut self.library);
        let result = self.drop_file(&path);
        self.library = library;
        result?;
        if project {
            self.library.open = false;
            self.library.back = None;
            self.library.saving = None;
            self.status = format!("Opened {}", path.display());
        }
        Ok(())
    }
    pub(super) fn library_tick(&mut self) -> Result<()> {
        if self.library.open && !self.library_active() {
            self.library_close()?;
        }
        self.library_index_tick()?;
        if self.job.is_none() {
            if let Some((path, id, done)) = self.library.saving.take() {
                if done.load(Relaxed) && self.saved == id {
                    self.title = stem(&path);
                    self.status = format!("Saved as {}", path.display());
                }
            }
        }
        if self
            .library
            .decode
            .as_ref()
            .is_some_and(|w| w.is_finished())
        {
            let result = self
                .library
                .decode
                .take()
                .unwrap()
                .join()
                .unwrap_or_else(|_| Err(anyhow::anyhow!("Preview worker stopped")));
            if let Some(name) = self.library.wanted.take() {
                let s = result.with_context(|| format!("Could not preview {name}"))?;
                if self.play.is_none() && !self.recording() && !self.midi_recording() {
                    let start = s
                        .tracks
                        .iter()
                        .flat_map(|t| &t.lane.clips)
                        .map(|c| c.start)
                        .min()
                        .unwrap_or(0);
                    let p = Playback::configured(&s, start, false, &self.panel.io)
                        .context("Check the audio output")?;
                    self.library.preview = Some((p, start + RATE as u64 * PREVIEW));
                    self.status = format!("Previewing {name} • External plugins stay off");
                }
            }
        }
        // The song and recordings always win over a preview.
        let ended = self.library.preview.as_ref().is_some_and(|(p, end)| {
            p.done()
                || p.position() >= *end
                || self.play.is_some()
                || self.recording()
                || self.midi_recording()
        });
        if ended {
            self.library.quiet()?;
            if self.status.starts_with("Previewing") {
                self.status = "Preview finished".into();
            }
        }
        Ok(())
    }
    fn library_index_tick(&mut self) -> Result<()> {
        let finished = self
            .library
            .scan
            .as_ref()
            .and_then(|s| s.worker.as_ref())
            .is_some_and(|w| w.is_finished());
        if !finished {
            return Ok(());
        }
        let worker = self.library.scan.take().and_then(|mut s| s.worker.take());
        let index = worker
            .unwrap()
            .join()
            .map_err(|_| anyhow::anyhow!("Library index stopped"))?;
        let l = &mut self.library;
        l.entries = index.entries;
        if l.selected
            .as_ref()
            .is_some_and(|p| !l.entries.iter().any(|e| &e.path == p))
        {
            l.selected = None;
        }
        l.refilter();
        if self.library_active() && self.status.starts_with("Indexing") {
            self.library_count();
            if index.limited {
                self.status += &format!(" • Only the first {MAX_FILES} are listed");
            }
            if index.skipped > 0 {
                self.status += &format!(" • {} folders could not be read", index.skipped);
            }
        }
        Ok(())
    }
    /// One SDL text event, or backspace, Enter or Escape as a control character.
    pub fn library_text(&mut self, text: &str) -> Result<()> {
        if self.patch_typing() {
            self.patch_text(text);
            return Ok(());
        }
        if !self.library_typing() {
            return if text == "\u{1b}" && self.library_active() {
                self.library_close()
            } else {
                Ok(())
            };
        }
        match text {
            "\n" | "\r" | "\r\n" => return self.library_enter(),
            "\u{1b}" => return self.library_cancel(),
            _ => {}
        }
        let Some(e) = &mut self.library.edit else {
            return Ok(());
        };
        if text == "\u{8}" {
            e.fresh = false;
            e.text.pop();
        } else {
            let limit = match e.field {
                Field::Folder | Field::SaveAs => MAX_PATH,
                _ => MAX_NAME,
            };
            let mut new = text.chars().filter(|c| !c.is_control()).peekable();
            if new.peek().is_none() {
                return Ok(());
            }
            if std::mem::take(&mut e.fresh) {
                e.text.clear();
            }
            let room = limit.saturating_sub(e.text.chars().count());
            e.text.extend(new.take(room));
        }
        if e.field == Field::Search {
            self.library.query = e.text.clone();
            self.library.page = 0;
            self.library.refilter();
            self.library_count();
        }
        Ok(())
    }
    fn library_cancel(&mut self) -> Result<()> {
        if self.library.prompt().is_some() {
            self.library_close()?;
        } else if let Some(e) = self.library.edit.take() {
            if e.field == Field::Search {
                self.library.query = e.before;
                self.library.refilter();
            }
        }
        self.status = "Cancelled".into();
        Ok(())
    }
    /// Applies the field. A failure keeps the typed text for another try.
    fn library_enter(&mut self) -> Result<()> {
        let Some((field, text)) = self
            .library
            .edit
            .as_ref()
            .map(|e| (e.field.clone(), e.text.clone()))
        else {
            return Ok(());
        };
        self.release()?;
        match field {
            Field::Search => {
                self.library.edit = None;
                self.library_count();
            }
            Field::Folder => {
                let path = fs::canonicalize(expand(text.trim())?).context("Folder not found")?;
                ensure!(
                    path.is_dir() && path.parent().is_some() && path.to_str().is_some(),
                    "Choose a folder"
                );
                self.library.configure(|s| {
                    ensure!(!s.folders.contains(&path), "Already in the library");
                    ensure!(
                        s.folders.len() < MAX_FOLDERS,
                        "Remove a folder before adding another"
                    );
                    s.folders.push(path.clone());
                    Ok(())
                })?;
                self.library.edit = None;
                self.library.rescan();
                self.status = format!("Indexing {}…", path.display());
            }
            Field::SaveAs => {
                ensure!(!self.busy(), "Wait for the current file to finish");
                let path = target(&text, || folder("Skia"))?;
                self.library_close()?;
                let (s, id) = (self.now.session.clone(), self.now.id);
                let done = Arc::<AtomicBool>::default();
                self.library.saving = Some((path.clone(), id, done.clone()));
                self.status = format!("Saving {}…", file_name(&path));
                self.job = Some(std::thread::spawn(move || {
                    s.save(&path, false)?;
                    done.store(true, Relaxed);
                    Ok((path, id))
                }));
            }
            Field::Track(i, old) => {
                let name = clean_name(&text)?;
                ensure!(
                    self.now
                        .session
                        .tracks
                        .get(i)
                        .is_some_and(|t| t.lane.name == old),
                    "That track changed. Press Esc and select it again"
                );
                self.library_close()?;
                if name != old {
                    let base = self.now.clone();
                    self.now.session.tracks[i].lane.name = name.clone();
                    self.commit(base);
                    self.status = format!("Track renamed to {name} • Ctrl+Z to undo");
                } else {
                    self.status = "Name unchanged".into();
                }
            }
            Field::Launch(track, j) => {
                self.library_close()?;
                self.grid_rename(track, j, &text)?;
            }
            Field::Remote(knob) => {
                self.library_close()?;
                self.remote_rename(knob, &text)?;
            }
            Field::Project => {
                let name = clean_name(&text)?;
                ensure!(!self.busy(), "Wait for the current file to finish");
                self.library_close()?;
                if name != self.title {
                    // The name lives in the file name, so it is unsaved work.
                    self.title = name;
                    self.serial += 1;
                    self.now.id = self.serial;
                    self.status =
                        "Project renamed • Save As writes a file with this name".to_string();
                } else {
                    self.status = "Name unchanged".into();
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn press(a: &mut Studio, text: &str) -> Result<()> {
        text.chars()
            .try_for_each(|c| a.library_text(&c.to_string()))
    }
    fn wait(a: &mut Studio) -> Result<()> {
        let limit = Instant::now() + Duration::from_secs(30);
        while a.library.scan.is_some() || a.job.is_some() || a.library.saving.is_some() {
            ensure!(Instant::now() < limit, "Timed out");
            a.tick()?;
            a.library_tick()?;
            std::thread::sleep(Duration::from_millis(2));
        }
        Ok(())
    }
    /// A studio whose library settings and only folder are in `dir`.
    fn studio(dir: &Path) -> Result<Studio> {
        let mut a = Studio::new(None)?;
        let config = dir.join("config/library.json");
        let files = dir.join("files");
        fs::create_dir_all(&files)?;
        Settings {
            folders: vec![fs::canonicalize(files)?],
            favorites: BTreeSet::new(),
        }
        .save(&config)?;
        a.library.config = Some(config);
        Ok(a)
    }
    fn names(a: &Studio) -> Vec<String> {
        a.library.results().map(|e| file_name(&e.path)).collect()
    }
    fn select(a: &mut Studio, name: &str) -> Result<()> {
        let i = names(a).iter().position(|n| n == name).context("Missing")?;
        a.library_tool(8 + i, 1)
    }

    #[test]
    fn index_search_filter_and_page() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut a = studio(dir.path())?;
        let files = dir.path().join("files");
        fs::create_dir_all(files.join("Drums/Deep"))?;
        fs::create_dir_all(files.join(".hidden"))?;
        for i in 0..18 {
            fs::write(files.join(format!("Drums/Kick {i:02}.wav")), "")?;
        }
        for name in [
            "Drums/Deep/Snare.FLAC",
            "Song.tcs",
            "Lead.mid",
            "notes.txt",
            ".hidden/Kick.wav",
        ] {
            fs::write(files.join(name), "")?;
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(&files, files.join("Drums/loop"))?;
        a.library_open(0)?;
        assert!(a.library_active() && !a.library_typing());
        wait(&mut a)?;
        a.refresh_tools(740.);
        commands::tests::documented(&a);
        assert_eq!(a.library.entries.len(), 21);
        assert_eq!(a.library_tools().len(), 16);
        a.library_tool(2, -1)?;
        assert_eq!(a.library.page, 2);
        assert_eq!(a.library_tools().len(), 13);
        a.library_tool(2, 1)?;
        assert_eq!(a.library.page, 0);
        // Folder names match too, and a cancelled search is put back.
        a.library_tool(0, 1)?;
        assert!(a.library_typing());
        press(&mut a, "snare DRUMS")?;
        assert_eq!(names(&a), ["Snare.FLAC"]);
        press(&mut a, "\n")?;
        assert!(!a.library_typing());
        a.library_tool(0, 1)?;
        press(&mut a, "zzz")?;
        assert!(names(&a).is_empty());
        press(&mut a, "\u{1b}")?;
        assert_eq!(names(&a), ["Snare.FLAC"]);
        a.library_tool(0, 1)?;
        press(&mut a, &"\u{8}".repeat(20))?;
        press(&mut a, "\n")?;
        for (kind, count) in [(1, 19), (2, 1), (3, 1), (4, 0)] {
            a.library_tool(1, 1)?;
            assert_eq!((a.library.show, a.library.view.len()), (kind, count));
        }
        // Leaving the page ends typing.
        a.library_tool(0, 1)?;
        a.action(Tab(crate::bridge::Tab::Mixer))?;
        assert!(!a.library_typing());
        a.library_tick()?;
        assert!(!a.library.open);
        Ok(())
    }

    #[test]
    fn favorites_and_folders_persist() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut a = studio(dir.path())?;
        fs::write(dir.path().join("files/One.wav"), "")?;
        let extra = dir.path().join("extra");
        fs::create_dir(&extra)?;
        fs::write(extra.join("Two.wav"), "")?;
        a.library_open(0)?;
        wait(&mut a)?;
        assert!(a.library_tool(6, 1).is_err());
        a.library_tool(3, 1)?;
        press(&mut a, "missing")?;
        assert!(press(&mut a, "\n").is_err() && a.library_typing());
        press(&mut a, &"\u{8}".repeat(7))?;
        a.library_text(extra.to_str().unwrap())?;
        press(&mut a, "\n")?;
        wait(&mut a)?;
        assert_eq!(names(&a), ["One.wav", "Two.wav"]);
        select(&mut a, "Two.wav")?;
        a.library_tool(6, 1)?;
        // Dropping the folder keeps the favorite and its file.
        a.library_tool(3, -1)?;
        wait(&mut a)?;
        assert!(extra.join("Two.wav").is_file());
        a.library_tool(1, -1)?;
        assert_eq!(names(&a), ["Two.wav"]);
        let config = a.library.config.clone().unwrap();
        assert_eq!(Settings::load(&config)?.favorites.len(), 1);
        // A damaged settings file is reported and never replaced.
        fs::write(&config, "{broken")?;
        assert!(a.library_tool(6, 1).is_err());
        a.library_open(0)?;
        assert!(a.status.contains("unreadable"));
        assert_eq!(fs::read_to_string(&config)?, "{broken");
        Ok(())
    }

    #[test]
    fn save_as_names_the_project_and_never_overwrites() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let base = || Ok(dir.path().to_owned());
        assert_eq!(target("Mix v1.2", base)?, dir.path().join("Mix v1.2.tcs"));
        assert_eq!(target(" Mix.TCS ", base)?, dir.path().join("Mix.tcs"));
        for bad in ["", "  ", "a/", "../x", ".hidden", ".tcs", "/", "/no/such/x"] {
            assert!(target(bad, base).is_err(), "{bad:?}");
        }
        let mut a = Studio::new(None)?;
        a.action(Mute(0))?;
        assert!(a.dirty());
        let taken = dir.path().join("Taken.tcs");
        fs::write(&taken, "keep")?;
        a.library_open(1)?;
        assert!(a.library_typing());
        assert_eq!(a.library_tools()[0].value, "[After Hours]");
        a.library_text(taken.to_str().unwrap())?;
        assert!(press(&mut a, "\n").is_err() && a.library_typing());
        assert_eq!(fs::read_to_string(&taken)?, "keep");
        press(&mut a, &"\u{8}".repeat("Taken.tcs".len()))?;
        press(&mut a, "Night Drive\n")?;
        assert_eq!(a.tab, crate::bridge::Tab::Devices);
        wait(&mut a)?;
        assert_eq!(a.title, "Night Drive");
        assert!(!a.dirty());
        let saved = Session::open(&dir.path().join("Night Drive.tcs"))?;
        assert!(saved.tracks[0].lane.mute);
        // A failed write leaves the name and the unsaved state alone.
        a.action(Mute(0))?;
        a.library.saving = Some((taken, a.now.id, Default::default()));
        a.library_tick()?;
        assert!(a.title == "Night Drive" && a.dirty());
        Ok(())
    }

    #[test]
    fn rename_track_and_project() -> Result<()> {
        let mut a = Studio::new(None)?;
        a.action(Select(1))?;
        a.library_open(2)?;
        press(&mut a, "\u{8}s\n")?;
        assert_eq!(a.now.session.tracks[1].lane.name, "Deep Kics");
        a.action(Undo)?;
        assert_eq!(a.now.session.tracks[1].lane.name, "Deep Kick");
        assert!(!a.dirty());
        a.library_open(2)?;
        a.library_text(&"x".repeat(200))?;
        assert_eq!(a.library.edit.as_ref().unwrap().text.len(), MAX_NAME);
        press(&mut a, "\u{1b}")?;
        assert!(!a.library_active() && !a.dirty());
        a.library_open(2)?;
        press(&mut a, " \n").unwrap_err();
        assert!(a.library_typing());
        press(&mut a, "\u{1b}")?;
        a.library_open(3)?;
        a.library_text("Sunrise\u{7}")?;
        a.library_tool(1, 1)?;
        assert!(a.title == "Sunrise" && a.dirty());
        assert!(a.action(New).is_err());
        a.library_open(9).unwrap_err();
        Ok(())
    }

    #[test]
    fn loading_follows_the_unsaved_work_rule() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut a = studio(dir.path())?;
        let files = dir.path().join("files");
        fs::copy(&a.now.session.tracks[0].media.path, files.join("Loop.wav"))?;
        a.now.session.save(&files.join("Song.tcs"), false)?;
        a.library_open(0)?;
        wait(&mut a)?;
        let count = a.now.session.tracks.len();
        select(&mut a, "Song.tcs")?;
        assert_eq!(a.now.session.tracks.len(), count);
        select(&mut a, "Loop.wav")?;
        a.library_tool(5, 1)?;
        assert_eq!(a.now.session.tracks.len(), count + 1);
        assert!(a.library_active() && a.dirty());
        select(&mut a, "Song.tcs")?;
        assert!(a.library_tool(5, 1).is_err());
        assert_eq!(a.now.session.tracks.len(), count + 1);
        a.action(Undo)?;
        a.library_tool(5, 1)?;
        assert_eq!(a.title, "Song");
        assert!(!a.library_active() && a.library.entries.len() == 2);
        Ok(())
    }

    #[test]
    fn preview_is_short_and_hosts_no_plugins() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let long = dir.path().join("long.wav");
        let mut wav = WavWriter::create(
            &long,
            hound::WavSpec {
                channels: 1,
                sample_rate: RATE,
                bits_per_sample: 16,
                sample_format: SampleFormat::Int,
            },
        )?;
        for _ in 0..RATE * 31 {
            wav.write_sample(16384i16)?;
        }
        wav.finalize()?;
        let s = prepare(&long, Kind::Sample)?;
        assert_eq!(s.end(), RATE as u64 * PREVIEW);
        assert!((s.tracks[0].media.peaks[0] - 0.5).abs() < 1e-4);

        let mut project = Studio::new(None)?.now.session;
        project.tracks[0].lane.plugin = Some(serde_json::from_str(
            r#"{"path":"/untrusted.clap","id":"x","label":"Untrusted"}"#,
        )?);
        let path = dir.path().join("received.tcs");
        project.save(&path, false)?;
        let before = fs::read(&path)?;
        let s = prepare(&path, Kind::Project)?;
        assert!(s.tracks.iter().all(|t| t.lane.plugin.is_none()));
        audio::Graph::new(&s, 0, false)?;
        assert!(fs::read(&path)? == before);

        let midi = dir.path().join("riff.mid");
        session::write_midi(&midi, 90, &[(0, 60, 100), (8, 67, 90)])?;
        let s = prepare(&midi, Kind::Midi)?;
        assert!(s.bpm == 90 && s.end() > 0);
        assert!(prepare(dir.path(), Kind::Sample).is_err());
        Ok(())
    }
}
