// SPDX-License-Identifier: GPL-3.0-or-later
//! Files in and out: importing in the background, projects of other programs,
//! and exports beyond the mixdown. The page is drawn in place of F1's.
//!
//! One job runs at a time, on a thread of its own. What it made is put into
//! the project in one step that undo takes back, once nothing is being
//! recorded, performed or dragged. A file that fails says why and leaves the
//! others alone.
//!
//! This belongs to the program and moves along from tab to tab. Files that are
//! imported remember which project they were dropped on, and go there even if
//! another one is on show by then. Whole projects open in a tab of their own.
use super::{filing::Sort, *};
use crate::audio::takes::mix::unused;
use crate::{
    audio::mastering,
    bridge::Tool,
    session::{
        decode::{self, Layout},
        elastic::{Edit, Warp},
        interchange::{self, Fate, Imported, Report, Split},
        stretch::Progress,
        Track,
    },
};
use std::sync::{
    atomic::{AtomicUsize, Ordering::Relaxed},
    Arc, Mutex,
};

/// Files taken from one drop or folder.
const MAX_FILES: usize = session::MAX_TRACKS;
const CLOSED: &str = "The project these files were for is closed. Nothing was added";

/// Which tempo map a MIDI file brings.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Beat {
    /// The file's in an empty project, and otherwise the project's.
    #[default]
    Auto,
    File,
    Project,
}
#[derive(Clone, Copy, Debug)]
struct Settings {
    /// Several files go to one track, one after another.
    row: bool,
    layout: Layout,
    /// Loops that say how long they are follow the tempo at once.
    follow: bool,
    beat: Beat,
    split: Split,
    /// How files use their channels, where that is not left to them.
    zones: Option<session::mpe::Zones>,
    /// MIDI is written as it plays, with note effects.
    played: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            row: false,
            layout: Layout::Mix,
            follow: true,
            beat: Beat::Auto,
            split: Split::Channels,
            zones: None,
            played: true,
        }
    }
}

/// How far a job is, for the window.
#[derive(Default)]
struct Shared {
    progress: Progress,
    export: mastering::Progress,
    /// Files begun so far.
    at: AtomicUsize,
    count: usize,
    name: Mutex<String>,
}
impl Shared {
    fn begin(&self, name: &str) {
        self.progress.begin(0);
        self.at.fetch_add(1, Relaxed);
        if let Ok(mut n) = self.name.lock() {
            *n = name.into();
        }
    }
    fn cancel(&self) {
        self.progress.cancel();
        self.export.cancel();
    }
    fn cancelled(&self) -> bool {
        self.progress.cancelled()
    }
}
#[derive(Clone, Copy, PartialEq)]
enum Work {
    Import,
    Open,
    Export,
    /// An export that the mastering engine renders.
    Render,
}
/// Tracks from files, and what is to be said about them.
#[derive(Default)]
struct Added {
    tracks: Vec<Track>,
    beat: Beat,
    files: usize,
    /// A MIDI file's tempo map, which its notes need.
    time: Option<interchange::Tempos>,
    /// Named places of MIDI files.
    cues: Vec<session::range::Flag>,
    /// Its key signatures, which belong to that tempo map.
    tonal: Box<session::key::Tonal>,
    /// Loops with their length in beats, by their audio.
    loops: Vec<(Arc<session::Media>, f64)>,
    fitted: usize,
    report: Report,
    failed: Vec<String>,
}
enum Done {
    Added(Box<Added>),
    Opened(Box<Imported>, bool),
    Written(PathBuf, Report),
}
struct Job {
    handle: JoinHandle<Result<Done>>,
    shared: Arc<Shared>,
    work: Work,
    /// The project it was started for.
    key: u64,
    /// The last progress shown, so that newer messages are left alone.
    status: String,
}
#[derive(Default)]
pub(super) struct Exchange {
    pub active: bool,
    settings: Settings,
    /// Files that were dropped together, each with the project it is for, and
    /// whether Shift was held.
    waiting: Vec<(u64, PathBuf)>,
    shift: bool,
    job: Option<Job>,
    /// What the last import or export said, and the first line on show.
    pub last: Option<(String, Report)>,
    pub results: bool,
    pub top: usize,
    loops: Vec<(Arc<session::Media>, f64)>,
    /// Tests of the background work do not wait for it.
    #[cfg(test)]
    patient: bool,
}

impl Exchange {
    /// Another project comes on show, with a page of its own.
    pub fn leave(&mut self) {
        (self.active, self.results) = (false, false);
    }
    /// Files are on their way into this project.
    pub fn holds(&self, key: u64) -> bool {
        let job = self.job.as_ref();
        job.is_some_and(|j| j.work == Work::Import && j.key == key)
            || self.waiting.iter().any(|w| w.0 == key && !project(&w.1))
    }
}
fn short(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}
pub(super) fn audio_name(path: &Path) -> bool {
    let ext = path.extension().and_then(|e| e.to_str());
    ext.is_some_and(|e| {
        [
            "wav", "wave", "rf64", "bwf", "flac", "aif", "aiff", "aifc", "mp3", "ogg", "oga",
            "opus", "m4a", "aac",
        ]
        .iter()
        .any(|x| e.eq_ignore_ascii_case(x))
    })
}
/// What went wrong, without the words of the system for a file that ends.
fn why(e: &anyhow::Error) -> String {
    let short = |c: &&(dyn std::error::Error + 'static)| {
        let io = c.downcast_ref::<std::io::Error>();
        io.is_none_or(|e| e.kind() != std::io::ErrorKind::UnexpectedEof)
    };
    let parts: Vec<_> = e.chain().filter(short).map(|c| c.to_string()).collect();
    match parts.is_empty() {
        true => "The file is cut short".into(),
        false => parts.join(": "),
    }
}
fn session_file(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("tcs"))
}
/// A file or folder that is a whole project.
pub(super) fn project(path: &Path) -> bool {
    session_file(path) || session::snapshots::is(path) || interchange::is_project(path)
}
/// Whether the file list offers a file.
pub(super) fn offered(path: &Path) -> bool {
    let several = interchange::multisample::Format::of(path).is_some();
    let scale = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("scl"));
    audio_name(path) || midi_path(path) || project(path) || several || scale
}

/// Fit a loop to the project's tempo, so that it follows from now on.
fn fit(s: &Session, track: &mut Track, clip: usize, beats: f64, progress: &Progress) -> Result<()> {
    let mut desk = Session {
        bpm: s.bpm,
        meter: s.meter,
        markers: s.markers.clone(),
        tempo: s.tempo.clone(),
        tracks: vec![track.clone()],
        ..Session::default()
    };
    let done = desk.warped(0, clip, &[Edit::Fit(beats)], progress)?;
    desk.adopt(done)?;
    *track = desk.tracks.pop().context("Missing track")?;
    Ok(())
}

/// Read audio and MIDI files as tracks. `s` gives tempo and meter.
fn import(s: &Session, files: &[PathBuf], set: Settings, shared: &Shared) -> Result<Added> {
    let mut out = Added {
        beat: set.beat,
        ..Added::default()
    };
    let progress = &shared.progress;
    let mut row: Vec<(String, decode::Decoded)> = vec![];
    for path in files {
        progress.step(0)?;
        let name = short(path);
        shared.begin(&name);
        let done = if midi_path(path) {
            let own = match set.beat {
                Beat::Auto => s.tracks.is_empty() && out.time.is_none(),
                Beat::File => out.time.is_none(),
                Beat::Project => false,
            };
            let music = interchange::read_midi_as(path, s, own, set.split, set.zones, progress);
            music.map(|m| {
                out.cues.extend(m.cues);
                out.tracks.extend(m.tracks);
                if m.time.is_some() {
                    out.tonal = m.tonal;
                }
                out.time = m.time.or(out.time.take());
                for (fate, text) in m.report.0 {
                    out.report.0.push((fate, format!("{name}: {text}")));
                }
            })
        } else if set.row {
            let file = decode::decode_for(path, Layout::Mix, s.chosen, progress);
            file.map(|f| row.push((decode::stem(path), f)))
        } else {
            sound(s, path, set, shared, &mut out)
        };
        match done {
            Ok(()) => out.files += 1,
            Err(e) if progress.cancelled() => return Err(e),
            Err(e) => out.failed.push(format!("{name}: {}", why(&e))),
        }
    }
    if !row.is_empty() {
        shared.begin("one track");
        let parts: Vec<_> = row.iter().map(|r| r.1.parts[0].media.clone()).collect();
        let mut t = decode::join(row[0].0.clone(), &parts, progress)?;
        let mut at = 0;
        for (i, (name, file)) in row.iter().enumerate() {
            let c = &mut t.lane.clips[i];
            c.start = at;
            c.set_cue(|c| c.name.clone_from(name));
            if let Some((a, b)) = file.region() {
                c.brace = Some((c.offset + a, c.offset + b));
            }
            if let Some(beats) = file.beats().filter(|_| set.follow && loops(file)) {
                fit(s, &mut t, i, beats, progress)?;
                out.fitted += 1;
            }
            at = t.lane.clips[i].end();
        }
        out.tracks.push(t);
    }
    Ok(out)
}
/// Whether a file says that it is a loop, and not only what its tempo is.
fn loops(file: &decode::Decoded) -> bool {
    file.info.hint.beats.is_some() && file.beats().is_some()
}
fn sound(s: &Session, path: &Path, set: Settings, shared: &Shared, out: &mut Added) -> Result<()> {
    let (mut tracks, file) = decode::tracks(path, set.layout, s.chosen, &shared.progress)?;
    if let Some(beats) = file.beats() {
        let follow = set.follow && loops(&file);
        for t in &mut tracks {
            let media = t.media.clone();
            if follow {
                fit(s, t, 0, beats, &shared.progress)?;
                out.fitted += 1;
            } else {
                out.loops.push((media, beats));
            }
        }
    }
    let info = &file.info;
    if info.channels > 2 && set.layout == Layout::Mix {
        out.report.rough(format!(
            "{}: {} channels were mixed down to stereo",
            short(path),
            info.channels
        ));
    }
    if info.rate != s.chosen.hz() {
        out.report.kept(format!(
            "{}: converted from {} Hz to {}",
            short(path),
            info.rate,
            s.chosen.name()
        ));
    }
    out.tracks.extend(tracks);
    Ok(())
}
/// Dropped folders stand for the audio and MIDI files directly inside.
fn unfold(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut out = vec![];
    for p in paths {
        if !p.is_dir() || interchange::is_project(&p) {
            out.push(p);
            continue;
        }
        let list = std::fs::read_dir(&p).into_iter().flatten().flatten();
        let mut list: Vec<_> = list
            .map(|e| e.path())
            .filter(|p| p.is_file() && (audio_name(p) || midi_path(p)))
            .collect();
        list.sort();
        out.extend(list);
    }
    out
}

impl Studio {
    // ------------------------------------------------------------- import

    /// Take a file that was dropped on the window. Files of one drop arrive one
    /// by one and are imported together with the next `tick`.
    pub fn offer(&mut self, path: &Path) -> Result<()> {
        // A convolver, or the pads and zones of an instrument on show, take
        // sounds themselves.
        if self.scale_drop(path)? {
            return Ok(());
        }
        if self.exchange.waiting.is_empty()
            && (self.impulse_drop(path)? || self.inst_takes(path)?)
        {
            return Ok(());
        }
        self.exchange.shift |= self.midi.roll.mods.shift;
        self.exchange.waiting.push((self.key, path.to_owned()));
        if self.live.running || self.recording() || self.midi_recording() {
            self.status = "The files are imported once playing and recording stop".into();
        }
        Ok(())
    }
    /// The same for one file. Tests see the result at once.
    pub fn drop_file(&mut self, path: &Path) -> Result<()> {
        if self.scale_drop(path)? || self.impulse_drop(path)? || self.plugin_preset_file(path)? {
            return Ok(());
        }
        ensure!(!self.live.running, "Stop the performance before importing");
        ensure!(
            !self.busy() && !self.recording(),
            "Finish the current job or recording first"
        );
        self.release()?;
        ensure!(!self.midi_recording(), "Stop MIDI recording first");
        if self.inst_takes(path)? {
            return Ok(());
        }
        self.take_files(vec![path.to_owned()], false)
    }
    /// Import files in the background, or open a project. `other` turns the
    /// setting for several files round.
    pub(super) fn take_files(&mut self, paths: Vec<PathBuf>, other: bool) -> Result<()> {
        self.take_files_for(self.key, paths, other)
    }
    fn take_files_for(&mut self, key: u64, paths: Vec<PathBuf>, other: bool) -> Result<()> {
        ensure!(
            self.exchange.job.is_none(),
            "An import or export is running. Ctrl+Shift+F1 can cancel it"
        );
        let paths = unfold(paths);
        ensure!(
            !paths.is_empty(),
            "This folder holds no audio or MIDI files"
        );
        ensure!(
            paths.len() <= MAX_FILES,
            "Up to {MAX_FILES} files can be imported at once. These are {}",
            paths.len()
        );
        if paths.iter().any(|p| project(p)) {
            ensure!(paths.len() == 1, "Open projects one at a time");
            return self.read_project(paths[0].clone());
        }
        let mut set = self.exchange.settings;
        set.zones = self.midi_zones();
        set.row = (set.row != other) && paths.len() > 1;
        // Only tempo and meter matter, and whether there is anything yet.
        let s = self.project_of(key).context(CLOSED)?.now.session.clone();
        ensure!(s.tracks.len() < session::MAX_TRACKS, "Track limit reached");
        let count = paths.len() + usize::from(set.row);
        self.exchange_start(Work::Import, key, count, move |shared| {
            import(&s, &paths, set, shared).map(|a| Done::Added(Box::new(a)))
        })
    }
    /// Import one file at once, for a window that is not there yet.
    pub(super) fn import_now(&mut self, path: &Path) -> Result<()> {
        let mut set = self.exchange.settings;
        set.zones = self.midi_zones();
        let mut done = import(
            &self.now.session,
            &[path.to_owned()],
            set,
            &Shared::default(),
        )?;
        ensure!(done.failed.is_empty(), "{}", done.failed.remove(0));
        self.exchange_added(done, true)
    }
    /// Open a project in the background, in a tab of its own.
    fn read_project(&mut self, path: PathBuf) -> Result<()> {
        if session_file(&path) && self.show_open(&path)? {
            return Ok(());
        }
        self.tab_room()?;
        self.exchange_start(Work::Open, self.key, 1, move |shared| {
            shared.begin(&short(&path));
            if session_file(&path) {
                let session = Session::open(&path)?;
                let title = decode::stem(&path);
                let report = Report::default();
                let done = Imported {
                    session,
                    title,
                    report,
                    path,
                };
                return Ok(Done::Opened(Box::new(done), true));
            }
            if session::snapshots::is(&path) {
                let done = Imported {
                    session: Session::open(&path)?,
                    title: snapshots::title_of(&path),
                    report: Report::default(),
                    path,
                };
                return Ok(Done::Opened(Box::new(done), false));
            }
            let done = interchange::open(&path, &shared.progress)?;
            Ok(Done::Opened(Box::new(done), false))
        })
    }
    fn exchange_start(
        &mut self,
        work: Work,
        key: u64,
        count: usize,
        run: impl FnOnce(&Shared) -> Result<Done> + Send + 'static,
    ) -> Result<()> {
        ensure!(
            self.exchange.job.is_none(),
            "An import or export is running. Ctrl+Shift+F1 can cancel it"
        );
        let shared = Arc::new(Shared {
            count,
            ..Shared::default()
        });
        let inner = shared.clone();
        let handle = std::thread::Builder::new()
            .name("exchange".into())
            .spawn(move || run(&inner))?;
        self.exchange.job = Some(Job {
            handle,
            shared,
            work,
            key,
            status: String::new(),
        });
        self.status = String::new();
        self.exchange_progress();
        #[cfg(test)]
        if !self.exchange.patient {
            return self.exchange_wait();
        }
        Ok(())
    }
    #[cfg(test)]
    fn exchange_wait(&mut self) -> Result<()> {
        while let Some(j) = &self.exchange.job {
            if self.live.running && j.handle.is_finished() {
                // It is only told once the performance is over.
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
            self.exchange_tick()?;
        }
        Ok(())
    }
    /// A file is being written, which closing the window would cut short.
    pub(super) fn exchange_writing(&self) -> bool {
        let job = self.exchange.job.as_ref();
        job.is_some_and(|j| matches!(j.work, Work::Export | Work::Render))
    }
    pub(super) fn exchange_pending(&self) -> bool {
        self.exchange.job.is_some() || !self.exchange.waiting.is_empty()
    }
    fn exchange_percent(&self) -> Option<String> {
        let j = self.exchange.job.as_ref()?;
        Some(match j.work {
            Work::Render => j.shared.export.to_string(),
            _ => format!("{}%", j.shared.progress.percent().min(100)),
        })
    }
    /// Keep the footer current from any page, unless it says something else.
    fn exchange_progress(&mut self) {
        let Some(percent) = self.exchange_percent() else {
            return;
        };
        let Some(j) = &mut self.exchange.job else {
            return;
        };
        if self.status != j.status {
            return;
        }
        let name = j.shared.name.lock().map(|n| n.clone()).unwrap_or_default();
        let at = j.shared.at.load(Relaxed).clamp(1, j.shared.count.max(1));
        let place = match j.shared.count {
            0 | 1 => String::new(),
            n => format!("{at} of {n} • "),
        };
        let doing = match j.work {
            Work::Import => "Importing",
            Work::Open => "Opening",
            _ => "Exporting",
        };
        j.status = format!("{doing} {place}{name} • {percent} • Ctrl+Shift+F1 can cancel");
        self.status.clone_from(&j.status);
    }
    pub(super) fn exchange_tick(&mut self) -> Result<()> {
        self.exchange_progress();
        let idle = self.drag.is_none()
            && !self.recording()
            && !self.midi_recording()
            && !self.live.running;
        if idle && self.exchange.job.is_none() && !self.exchange.waiting.is_empty() {
            let shift = std::mem::take(&mut self.exchange.shift);
            let files = std::mem::take(&mut self.exchange.waiting);
            let key = files[0].0;
            let (now, later): (Vec<_>, _) = files.into_iter().partition(|f| f.0 == key);
            self.exchange.waiting = later;
            return self.take_files_for(key, now.into_iter().map(|f| f.1).collect(), shift);
        }
        // Another project can only come on show once this one is at rest.
        let ready = idle && !self.busy();
        let done = |j: &mut Job| {
            let ready = if j.work == Work::Open { ready } else { idle };
            j.handle.is_finished() && ready
        };
        let Some(j) = self.exchange.job.take_if(done) else {
            return Ok(());
        };
        let stopped = j.shared.cancelled();
        let result = j
            .handle
            .join()
            .unwrap_or_else(|_| Err(anyhow::anyhow!("The import worker stopped")));
        if stopped && result.is_err() {
            self.status = match j.work == Work::Import && self.project_of(j.key).is_none() {
                true => CLOSED.into(),
                false => "Cancelled. Nothing changed".into(),
            };
            return Ok(());
        }
        let key = j.key;
        match result.context(match j.work {
            Work::Import => "Import failed",
            Work::Open => "The project could not be opened",
            _ => "Export failed",
        })? {
            Done::Added(a) => self.exchange_landed(key, *a),
            Done::Opened(p, plain) => self.exchange_opened(*p, plain),
            Done::Written(path, report) => {
                let (files, said) = self.files_landed(vec![path]);
                self.status = format!("Exported • {}{said}", Self::told_at(&files[0]));
                self.exchange_note(short(&files[0]), report, false);
                self.out_made(files);
                Ok(())
            }
        }
    }
    /// Remember what a job said, and show it if something was lost.
    pub(super) fn exchange_note(&mut self, title: String, report: Report, show: bool) {
        if report.0.is_empty() {
            return;
        }
        let rough = report.count(Fate::Approximated);
        let lost = report.count(Fate::Dropped);
        match rough + lost {
            0 => {}
            1 => {
                // A single thing can be said at once.
                let line = report.0.iter().find(|l| l.0 != Fate::Kept);
                self.status += &line.map_or(String::new(), |l| format!(" • {}", l.1));
            }
            _ => self.status += &format!(" • {rough} approximated, {lost} dropped"),
        }
        self.exchange.last = Some((title, report));
        self.exchange.top = 0;
        if show && rough + lost > 0 {
            let _ = self.open_results();
        }
    }
    /// Put what was imported into the project it was meant for, wherever that
    /// is by now.
    fn exchange_landed(&mut self, key: u64, a: Added) -> Result<()> {
        if key == self.key {
            return self.exchange_added(a, true);
        }
        let Some(mut there) = self.lift_tab(key) else {
            self.status = CLOSED.into();
            return Ok(());
        };
        std::mem::swap(&mut self.exchange, &mut there.exchange);
        // Audio that follows a new tempo is made in the background, which only
        // the project on show has.
        let result = match a.time.is_some() && there.now.session.followers() > 0 {
            true => Err(anyhow::anyhow!(
                "The file would change the tempo of {}. Show it, then import again",
                there.title
            )),
            false => there.exchange_added(a, false),
        };
        std::mem::swap(&mut self.exchange, &mut there.exchange);
        let text = format!("{} • {}", there.title, there.status);
        self.return_tab(there);
        result?;
        self.status = text;
        Ok(())
    }
    /// `here` is whether this project is on show.
    fn exchange_added(&mut self, a: Added, here: bool) -> Result<()> {
        let mut failed = a.failed;
        if a.tracks.is_empty() {
            let why = failed.first().cloned().unwrap_or_default();
            anyhow::bail!("Nothing was imported. {why}");
        }
        let mut tracks = a.tracks;
        let room = session::MAX_TRACKS - self.now.session.tracks.len().min(session::MAX_TRACKS);
        if tracks.len() > room {
            failed.push(format!(
                "{} tracks beyond the limit of {}",
                tracks.len() - room,
                session::MAX_TRACKS
            ));
            tracks.truncate(room);
        }
        ensure!(!tracks.is_empty(), "Track limit reached");
        let before = self.now.session.tracks.len();
        for (i, t) in tracks.iter_mut().enumerate() {
            if t.lane.sequence.is_none() {
                t.lane.chain = rack(before + i);
                t.lane.chain.iter_mut().for_each(|d| d.enabled = false);
            }
        }
        let count = tracks.len();
        // Notes that were placed on the file's tempo map need it.
        let time = a
            .time
            .filter(|_| a.beat == Beat::File || self.now.session.tracks.is_empty());
        // Markers of the project stay where a file has one in the same place.
        let cues = a.cues;
        let mark = move |s: &mut Session| {
            let all = cues.iter();
            all.filter(|f| s.add_flag(f.frame, &f.name).is_err())
                .count()
        };
        let mut lost_cues = 0;
        let tonal = Some(a.tonal).filter(|t| !t.is_default());
        match time {
            Some(time) => self.change_inner(|r| {
                let s = &mut r.session;
                time.give(s);
                if let Some(keys) = tonal {
                    s.tonal = keys;
                }
                s.tracks.extend(tracks);
                lost_cues = mark(s);
                (r.track, r.clip) = (before, 0);
                Ok(())
            })?,
            None => {
                let base = self.now.clone();
                self.now.session.tracks.extend(tracks);
                lost_cues = mark(&mut self.now.session);
                (self.now.track, self.now.clip) = (before, 0);
                self.commit(base);
            }
        }
        self.now.track = self
            .now
            .track
            .min(self.now.session.tracks.len().saturating_sub(1));
        self.midi.last = None;
        let end = self.now.session.end().max(1);
        (self.start, self.span) = (0, end);
        self.rebuild()?;
        // What is new is chosen, so the keys are for it, unless somebody goes
        // on in the browser or the inspector.
        if here && self.arrangement_beside() && !self.browser.keys && !self.inspector.focus {
            self.pick_none();
            self.arrange.focus = true;
        }
        let mut text = match (count, a.files) {
            (1, 1) => "Track added".to_string(),
            (t, f) => format!(
                "{} added on {}",
                arrange::count(f, "file"),
                arrange::count(t, "track")
            ),
        };
        if a.fitted > 0 {
            text += &match a.fitted {
                1 => " • 1 loop follows the tempo".to_string(),
                n => format!(" • {n} loops follow the tempo"),
            };
        } else if let Some((_, beats)) = a.loops.first() {
            text += &format!(" • {:.4} beats long. F3 can fit it to the tempo", beats)
                .replace(".0000", "");
        }
        self.exchange.loops = a.loops;
        self.status = text;
        let mut report = a.report;
        if lost_cues > 0 {
            report.lost(format!("{lost_cues} markers beyond the limit"));
        }
        let lost = !failed.is_empty();
        if let Some(first) = failed.first() {
            self.status += &format!(" • {} failed: {first}", failed.len());
        }
        failed.into_iter().for_each(|f| report.lost(f));
        let status = self.status.clone();
        self.exchange_note("Import".into(), report, here && lost && a.files + 1 > 2);
        if lost {
            self.status = status;
        }
        Ok(())
    }
    fn exchange_opened(&mut self, p: Imported, plain: bool) -> Result<()> {
        if plain && self.show_open(&p.path)? {
            return Ok(());
        }
        // The list has done its work in the project it was opened from.
        let browser = self.panel.browser.take();
        let mut next = Self::from_session(p.session, p.title.clone());
        if plain {
            let done = self.show_read(next, &p.path);
            if done.is_err() {
                self.panel.browser = browser;
            }
            return done;
        }
        // There is no TrackCraft file of it yet.
        next.saved = u64::MAX;
        if session::snapshots::is(&p.path) {
            next.keep.copies.push(p.path.clone());
        }
        if let Err(e) = self.tab_open(next) {
            self.panel.browser = browser;
            return Err(e);
        }
        self.status = format!("Opened {}", p.title);
        let title = match interchange::is_experimental(&p.path) {
            true => format!("{} • experimental import", p.title),
            false => p.title,
        };
        self.exchange_note(title, p.report, true);
        Ok(())
    }

    // ------------------------------------------------------------- export

    /// Clips to export: those selected in the arrangement or on the page of a
    /// clip, or the one on show.
    fn clips_to_export(&self) -> Vec<(usize, usize)> {
        let i = self.now.track;
        let Some(t) = self.now.session.tracks.get(i) else {
            return vec![];
        };
        let all = self.picked();
        match self.wave.extent.filter(|e| e.0 == i && all.len() < 2) {
            Some((_, from, to)) => {
                let clips = t.lane.clips.iter().enumerate();
                let inside = clips.filter(|(_, c)| c.start < to && c.end() > from && !c.is_blank());
                let mut all: Vec<_> = inside.map(|(j, c)| (c.start, (i, j))).collect();
                all.sort_unstable();
                all.into_iter().map(|x| x.1).collect()
            }
            None => all,
        }
    }
    /// The name of the track that all of these clips are on.
    fn track_of(&self, clips: &[(usize, usize)]) -> String {
        let first = clips.first().map_or(0, |c| c.0);
        let one = clips.iter().all(|c| c.0 == first);
        let t = self.now.session.tracks.get(first).filter(|_| one);
        t.map_or(String::new(), |t| t.lane.name.clone())
    }
    fn export_ready(&self) -> Result<()> {
        ensure!(!self.now.session.tracks.is_empty(), commands::NO_TRACKS);
        ensure!(!self.busy(), "Wait for the current file to finish");
        Ok(())
    }
    pub(super) fn export_dawproject(&mut self) -> Result<()> {
        if self.stretch_first(Self::export_dawproject)? {
            return Ok(());
        }
        self.export_ready()?;
        let Some(path) = self.file_aimed(Sort::Exchange, "", "dawproject", Self::export_dawproject)? else {
            return Ok(());
        };
        let (s, title) = (self.now.session.clone(), self.title.clone());
        self.exchange_start(Work::Export, self.key, 1, move |shared| {
            shared.begin(&short(&path));
            let mut report = Report::default();
            interchange::write_dawproject(&s, &title, &path, &shared.progress, &mut report)?;
            Ok(Done::Written(path, report))
        })
    }
    pub(super) fn export_folder(&mut self) -> Result<()> {
        if self.stretch_first(Self::export_folder)? {
            return Ok(());
        }
        self.export_ready()?;
        let Some(path) = self.file_aimed(Sort::Exchange, "", "project", Self::export_folder)? else {
            return Ok(());
        };
        let (s, title) = (self.now.session.clone(), self.title.clone());
        self.exchange_start(Work::Export, self.key, 1, move |shared| {
            shared.begin(&short(&path));
            interchange::write_folder(&s, &title, &path, &shared.progress)?;
            Ok(Done::Written(path, Report::default()))
        })
    }
    pub(super) fn export_midi(&mut self) -> Result<()> {
        self.export_ready()?;
        let Some(path) = self.file_aimed(Sort::Midi, "", "mid", Self::export_midi)? else {
            return Ok(());
        };
        let (s, title) = (self.now.session.clone(), self.title.clone());
        let played = self.exchange.settings.played;
        self.exchange_start(Work::Export, self.key, 1, move |shared| {
            shared.begin(&short(&path));
            let mut report = Report::default();
            interchange::write_midi(&s, &title, &path, played, &mut report)?;
            Ok(Done::Written(path, report))
        })
    }
    pub(super) fn export_clips(&mut self) -> Result<()> {
        if self.stretch_first(Self::export_clips)? {
            return Ok(());
        }
        self.export_ready()?;
        let picks = self.clips_to_export();
        ensure!(!picks.is_empty(), "Select a clip first");
        let track = self.track_of(&picks);
        let Some(path) = self.file_aimed(Sort::Exchange, &track, "clips", Self::export_clips)? else {
            return Ok(());
        };
        let (s, spec) = (self.now.session.clone(), self.mastering_spec());
        self.exchange_start(Work::Render, self.key, picks.len(), move |shared| {
            let report = interchange::write_clips(&s, &picks, &path, spec, &shared.export, |i| {
                let t = &s.tracks[picks[i].0];
                shared.begin(&t.lane.name);
            })?;
            Ok(Done::Written(path, report))
        })
    }
    /// One MIDI file for each selected clip of notes.
    pub(super) fn export_note_clips(&mut self) -> Result<()> {
        self.export_ready()?;
        let picks = self.clips_to_export();
        ensure!(!picks.is_empty(), "Select a clip first");
        let track = self.track_of(&picks);
        let Some(path) = self.file_aimed(Sort::Midi, &track, "clips", Self::export_note_clips)? else {
            return Ok(());
        };
        let (s, played) = (self.now.session.clone(), self.exchange.settings.played);
        self.exchange_start(Work::Export, self.key, 1, move |shared| {
            shared.begin(&short(&path));
            let report = interchange::write_note_clips(&s, &picks, &path, played)?;
            Ok(Done::Written(path, report))
        })
    }
    /// All clips of the selected track in one MIDI file.
    pub(super) fn export_track_midi(&mut self) -> Result<()> {
        self.export_ready()?;
        let track = self.now.session.tracks[self.now.track].lane.name.clone();
        let Some(path) = self.file_aimed(Sort::Midi, &track, "mid", Self::export_track_midi)? else {
            return Ok(());
        };
        let (s, i) = (self.now.session.clone(), self.now.track);
        let played = self.exchange.settings.played;
        self.exchange_start(Work::Export, self.key, 1, move |shared| {
            shared.begin(&short(&path));
            let mut report = Report::default();
            interchange::write_track_midi(&s, i, &path, played, &mut report)?;
            Ok(Done::Written(path, report))
        })
    }
    /// Whether a clip of the arrangement holds notes.
    pub(super) fn notes_at(&self, (i, j): (usize, usize)) -> bool {
        let t = self.now.session.tracks.get(i);
        t.is_some_and(|t| t.takes_notes() && t.lane.clips.get(j).is_some_and(|c| t.keys(c)))
    }
    /// Why neither can be written now. True asks about clips.
    pub(super) fn export_refusal(&self, clips: bool) -> Option<&'static str> {
        let t = self.now.session.tracks.get(self.now.track);
        match t {
            None => Some(commands::NO_TRACKS),
            Some(_) if clips && self.picked().is_empty() => Some("Select a clip first"),
            Some(t) if !t.takes_notes() => Some("There are no notes on this track"),
            Some(_) if clips && !self.picked().iter().any(|c| self.notes_at(*c)) => {
                Some("The selected clips hold audio")
            }
            _ => self.busy().then_some(commands::BUSY),
        }
    }
    pub(super) fn export_parts(&mut self) -> Result<()> {
        self.export_ready()?;
        let options = self.mastering_options()?;
        let labels = self.stem_labels()?;
        let Some(path) = self.file_aimed(Sort::Stems, "", "parts", Self::export_parts)? else {
            return Ok(());
        };
        let (s, title) = (self.now.session.clone(), self.title.clone());
        let played = self.exchange.settings.played;
        self.exchange_start(Work::Render, self.key, 1, move |shared| {
            shared.begin("stems and MIDI");
            let how = (options, &labels);
            let report =
                interchange::write_parts(&s, &title, &path, how, played, &shared.export)?;
            Ok(Done::Written(path, report))
        })
    }
    /// A project closes. Whatever was on its way there is let go.
    pub(super) fn exchange_orphan(&mut self, key: u64) {
        self.exchange
            .waiting
            .retain(|w| w.0 != key || project(&w.1));
        let mine = |j: &&Job| j.work == Work::Import && j.key == key;
        if let Some(j) = self.exchange.job.as_ref().filter(mine) {
            j.shared.cancel();
        }
    }
    /// The program ends. Workers get the chance to remove what they had begun.
    pub(super) fn exchange_quit(&mut self) {
        self.exchange.waiting.clear();
        if let Some(j) = self.exchange.job.take() {
            j.shared.cancel();
            let _ = j.handle.join();
        }
    }
    pub(super) fn exchange_cancel(&mut self) -> Result<()> {
        let j = self.exchange.job.as_ref();
        j.context("No import or export is running")?.shared.cancel();
        self.exchange.waiting.clear();
        self.status = "Cancelling…".into();
        Ok(())
    }
    /// Fit the loop that was imported last to the tempo of the project.
    pub(super) fn fit_loop(&mut self) -> Result<()> {
        let (media, beats) = self
            .exchange
            .loops
            .first()
            .cloned()
            .context("Import a loop that says how long it is first")?;
        let tracks = &self.now.session.tracks;
        let at = tracks.iter().position(|t| Arc::ptr_eq(&t.media, &media));
        let at = at.context("The imported loop was changed or removed")?;
        let plain = |c: &session::Clip| {
            c.reel.is_none() && c.offset == 0 && c.len == media.frames
        };
        let clip = tracks[at].lane.clips.iter().position(plain);
        let clip = clip.context("The imported loop was changed or removed")?;
        ensure!(
            Warp::of(&tracks[at].lane.clips[clip])?.beats().is_none(),
            "This loop follows the tempo already"
        );
        self.action(Select(at))?;
        self.now.clip = clip;
        self.wave_warp(
            Edit::Fit(beats),
            "Fitting loop",
            format!("{beats} beats follow the tempo   •   Ctrl+Z to undo"),
        )?;
        self.exchange.loops.remove(0);
        Ok(())
    }

    // --------------------------------------------------------------- page

    pub fn open_exchange(&mut self) -> Result<()> {
        ensure!(
            !self.recording() && !self.midi_recording() && !self.performing(),
            "Stop recording and launching before import and export"
        );
        self.action(Action::Tab(Tab::Tools(0)))?;
        self.exchange.active = true;
        self.exchange.results = false;
        if self.exchange.job.is_none() {
            self.status =
                "Drop files on the window, or browse with Ctrl+I   •   F1 returns to Session"
                    .into();
        }
        Ok(())
    }
    pub fn open_results(&mut self) -> Result<()> {
        ensure!(
            self.exchange.last.is_some(),
            "Nothing was imported or exported yet"
        );
        let status = self.status.clone();
        self.open_exchange()?;
        self.exchange.results = true;
        self.exchange.top = 0;
        self.status = status;
        Ok(())
    }
    /// The lines on show and what they are about.
    pub(super) fn results(&self) -> Option<(&str, &[(Fate, String)])> {
        let x = &self.exchange;
        let shown = x.active && x.results && self.tab == Tab::Tools(0);
        let (title, report) = x.last.as_ref().filter(|_| shown)?;
        let top = x.top.min(report.0.len().saturating_sub(1));
        self.panel.browser.is_none()
            .then(|| (title.as_str(), &report.0[top..]))
    }
    pub(super) fn exchange_tools(&self) -> Vec<Tool> {
        let x = &self.exchange;
        if x.results {
            let n = x.last.as_ref().map_or(0, |l| l.1 .0.len());
            let place = format!("{} of {n}", (x.top + 1).min(n));
            return vec![
                tool("Results", "Back to options", "‹", false),
                tool("Results", "Earlier lines", place, false),
                tool("Results", "Later lines", "↓", false),
                tool("Results", "Save as text", "File", false),
            ];
        }
        let set = &x.settings;
        let key = |id: &str| self.key_text(id);
        let running = self.exchange_percent();
        let clips = match self.clips_to_export().len() {
            0 => "Select one".into(),
            1 => "1 clip".into(),
            n => format!("{n} clips"),
        };
        vec![
            tool("Import", "Import files", key("file.browse"), false),
            tool(
                "Import",
                "Several files",
                if set.row {
                    "One after another"
                } else {
                    "A track each"
                },
                set.row,
            ),
            tool(
                "Import",
                "More channels",
                match set.layout {
                    Layout::Mix => "Mix to stereo",
                    Layout::Split => "Split surround",
                    Layout::Mono => "Split all",
                },
                set.layout != Layout::Mix,
            ),
            tool(
                "Import",
                "Loops",
                if set.follow {
                    "Follow tempo"
                } else {
                    "Keep speed"
                },
                set.follow,
            ),
            tool(
                "Import",
                "Fit last loop",
                x.loops.first().map_or("No loop yet".into(), |l| {
                    format!("{:.2} beats", l.1).replace(".00", "")
                }),
                false,
            ),
            tool(
                "MIDI files",
                "Tempo map",
                match set.beat {
                    Beat::Auto => "Automatic",
                    Beat::File => "From the file",
                    Beat::Project => "The project's",
                },
                set.beat != Beat::Auto,
            ),
            tool(
                "MIDI files",
                "Tracks",
                match set.split {
                    Split::Channels => "By channel",
                    Split::Tracks => "As in the file",
                },
                false,
            ),
            tool(
                "MIDI files",
                "Write notes",
                if set.played {
                    "As they play"
                } else {
                    "As written"
                },
                set.played,
            ),
            tool("MIDI files", "Export all MIDI", "New file", false),
            tool("Projects", "Export DAWproject", "New file", false),
            tool("Projects", "Export folder", "New folder", false),
            tool(
                "Projects",
                "Results",
                x.last.as_ref().map_or("None yet".into(), |l| {
                    let noted = [Fate::Approximated, Fate::Dropped, Fate::Stayed];
                    let rough: usize = noted.iter().map(|f| l.1.count(*f)).sum();
                    match rough {
                        0 => "All kept".into(),
                        n => arrange::count(n, "note"),
                    }
                }),
                false,
            ),
            tool("Audio files", "Export clips", clips, false),
            tool("Audio files", "Stems and MIDI", "New folder", false),
            tool("Audio files", "Format", self.mastering_spec(), false),
            tool(
                "Audio files",
                "Cancel",
                running.clone().unwrap_or("Idle".into()),
                running.is_some(),
            ),
            self.folder_tool("Projects", "Goes to", Some(Sort::Exchange)),
            self.folder_tool("MIDI files", "MIDI folder", Some(Sort::Midi)),
        ]
    }
    pub(super) fn exchange_tool(&mut self, k: usize, d: i32) -> Result<()> {
        if self.exchange.results {
            return self.results_tool(k);
        }
        let set = &mut self.exchange.settings;
        match k {
            0 => return self.action(Browse),
            1 => set.row = !set.row,
            2 => {
                const ALL: [Layout; 3] = [Layout::Mix, Layout::Split, Layout::Mono];
                let at = ALL.iter().position(|l| *l == set.layout).unwrap_or(0) as i32;
                set.layout = ALL[(at + d).rem_euclid(3) as usize];
            }
            3 => set.follow = !set.follow,
            4 => return self.fit_loop(),
            5 => {
                const ALL: [Beat; 3] = [Beat::Auto, Beat::File, Beat::Project];
                let at = ALL.iter().position(|b| *b == set.beat).unwrap_or(0) as i32;
                set.beat = ALL[(at + d).rem_euclid(3) as usize];
            }
            6 => {
                set.split = match set.split {
                    Split::Channels => Split::Tracks,
                    Split::Tracks => Split::Channels,
                }
            }
            7 => set.played = !set.played,
            8 => return self.export_midi(),
            9 => return self.export_dawproject(),
            10 => return self.export_folder(),
            11 => return self.open_results(),
            16 => return self.folder_press(Some(Sort::Exchange), d),
            17 => return self.folder_press(Some(Sort::Midi), d),
            12 => return self.export_clips(),
            13 => return self.export_parts(),
            14 => return self.open_mastering(),
            15 => return self.exchange_cancel(),
            _ => anyhow::bail!("Control changed"),
        }
        self.status = match k {
            1 => "Holding Shift while dropping files turns this round once",
            2 => "Centre and surround channels are mixed in 3 dB lower, or get tracks of their own",
            3 => "Loops with a length in beats are stretched to the project's tempo, or kept as they are",
            5 => "Automatic takes the tempo of the file in an empty project only",
            6 => "A track for every channel, or whole tracks as the file has them",
            _ => "With note effects, repeats, chance and groove, or only the notes themselves",
        }
        .into();
        Ok(())
    }
    fn results_tool(&mut self, k: usize) -> Result<()> {
        let count = self.exchange.last.as_ref().map_or(0, |l| l.1 .0.len());
        match k {
            0 => self.exchange.results = false,
            1 => self.exchange.top = self.exchange.top.saturating_sub(3),
            2 => self.exchange.top = (self.exchange.top + 3).min(count.saturating_sub(1)),
            _ => {
                let (title, report) = self.exchange.last.as_ref().context("No results yet")?;
                let dir = self.folder_for(Sort::Exchange)?;
                let path = unused(&dir, &format!("{} results", self.title), "txt")?;
                std::fs::write(&path, format!("{title}\n\n{report}"))?;
                self.status = format!("Saved • {}", Self::told_at(&path));
                self.out_made([path]);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "interchange_tests.rs"]
mod tests;
