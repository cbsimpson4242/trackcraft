// SPDX-License-Identifier: GPL-3.0-or-later
use crate::{
    audio::{self, Playback, Recording},
    session::{self, Fx, Session, Track, MAX_FRAMES, MAX_TRACKS, PEAK, RATE},
};
use anyhow::{ensure, Result};
use eframe::egui::*;
mod automation;
mod devices;
mod launcher;
mod mixer;
mod recovery;
mod tools;
mod widgets;
use widgets::*;

use std::{
    path::PathBuf,
    thread::{self, JoinHandle},
    time::Duration,
};

// Noir palette: matte near-black canvas, charcoal cells, hairline rules,
// white for focus/selection and a single restrained red for signal.
/// Primary highlight (white). Used for focus, primary actions and selection.
const HI: Color32 = Color32::from_rgb(242, 242, 240);
const TEXT: Color32 = Color32::from_rgb(222, 222, 220);
/// Secondary labels: kept at or above #999 so small type stays legible.
const DIM: Color32 = Color32::from_rgb(158, 158, 162);
const BG: Color32 = Color32::from_rgb(13, 13, 14);
const PANEL: Color32 = Color32::from_rgb(20, 20, 22);
/// Charcoal square / control fill.
const CELL: Color32 = Color32::from_rgb(33, 33, 36);
/// Hairline rules.
const RULE: Color32 = Color32::from_rgb(42, 42, 46);
const RED: Color32 = Color32::from_rgb(234, 66, 58);
/// Lane signal colour: one red, slightly varied in depth per lane.
fn accent(i: usize) -> Color32 {
    [
        RED,
        Color32::from_rgb(214, 58, 52),
        Color32::from_rgb(244, 98, 88),
    ][i % 3]
}
/// Small uppercase label with wide tracking.
fn tracked(s: impl Into<String>, size: f32, color: Color32) -> RichText {
    RichText::new(s.into().to_uppercase())
        .size(size)
        .color(color)
        .extra_letter_spacing(size * 0.22)
}
/// Compact square toggle with a distinct active colour.
fn toggle(ui: &mut Ui, on: &mut bool, label: &str, active: Color32, hint: &str) {
    let r = ui
        .add(
            Button::new(
                RichText::new(label)
                    .size(12.)
                    .color(if *on { BG } else { TEXT }),
            )
            .fill(if *on { active } else { CELL })
            .stroke(Stroke::new(1., if *on { active } else { RULE }))
            .min_size(vec2(24., 22.)),
        )
        .on_hover_text(hint);
    if r.clicked() {
        *on = !*on;
    }
}
fn time(f: u64) -> String {
    let ms = f * 1000 / RATE as u64;
    format!("{:02}:{:02}.{:03}", ms / 60000, ms / 1000 % 60, ms % 1000)
}
fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}
fn text(s: impl Into<String>, color: Color32) -> RichText {
    RichText::new(s).color(color)
}
fn button(ui: &mut Ui, label: &str, hint: &str) -> bool {
    ui.button(label).on_hover_text(hint).clicked()
}

#[derive(Clone, Copy, PartialEq)]
enum FileAction {
    Open,
    Import,
    Save,
    Export,
}
impl FileAction {
    fn title(self) -> &'static str {
        match self {
            Self::Open => "Open session",
            Self::Import => "Import audio",
            Self::Save => "Save session",
            Self::Export => "Export audio",
        }
    }
}
struct Picker {
    kind: FileAction,
    dir: PathBuf,
    path: String,
    entries: Vec<(String, bool)>,
    focus: bool,
    /// Export one WAV per track instead of the stereo mix.
    stems: bool,
    error: String,
}
impl Picker {
    fn browse(&mut self, dir: PathBuf) {
        let Ok(items) = dir.read_dir() else {
            self.error = "Cannot read directory".into();
            return;
        };
        self.entries = items
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().into_string().ok()?;
                if name.starts_with('.') {
                    return None;
                }
                Some((name, e.path().is_dir()))
            })
            .collect();
        self.entries
            .sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        self.dir = dir;
        self.error.clear();
        self.path.clear();
        self.focus = true;
    }
    fn show(&mut self, ctx: &Context) -> Option<Option<PathBuf>> {
        let mut answer = None;
        let modal = Modal::new(Id::new("files")).show(ctx, |ui| {
            ui.set_width(540.);
            ui.heading(self.kind.title());
            ui.horizontal(|ui| {
                if ui.button("Home").clicked() {
                    self.browse(home());
                }
                if ui.button("Up").clicked() {
                    if let Some(p) = self.dir.parent() {
                        self.browse(p.into());
                    }
                }
                ui.add(Label::new(text(self.dir.display().to_string(), DIM)).truncate());
            });
            let mut folder = None;
            let mut submit = false;
            ScrollArea::vertical()
                .id_salt(&self.dir)
                .max_height(225.)
                .auto_shrink([false, false])
                .show_rows(ui, 22., self.entries.len(), |ui, rows| {
                    for index in rows {
                        let (name, dir) = &self.entries[index];
                        let label = if *dir {
                            text(format!("{name}/"), HI)
                        } else {
                            text(name, TEXT)
                        };
                        let res = ui.selectable_label(self.path == *name, label);
                        if res.clicked() {
                            if *dir {
                                folder = Some(self.dir.join(name));
                            } else {
                                self.path = name.clone();
                                submit = res.double_clicked();
                            }
                        }
                    }
                });
            if let Some(dir) = folder {
                self.browse(dir);
            }
            let field = ui.add(
                TextEdit::singleline(&mut self.path)
                    .desired_width(f32::INFINITY)
                    .hint_text("Filename or absolute path"),
            );
            if self.kind == FileAction::Export {
                let mut path = PathBuf::from(&self.path);
                if field.changed() {
                    match path.extension().and_then(|x| x.to_str()) {
                        Some("stems") => self.stems = true,
                        Some("wav") => self.stems = false,
                        _ => {}
                    }
                }
                if ui
                    .checkbox(
                        &mut self.stems,
                        "Separate stems in a new folder (one WAV per track)",
                    )
                    .changed()
                    && matches!(
                        path.extension().and_then(|x| x.to_str()),
                        Some("wav" | "stems")
                    )
                {
                    path.set_extension(if self.stems { "stems" } else { "wav" });
                    self.path = path.display().to_string();
                }
            }
            if self.focus {
                field.request_focus();
                self.focus = false;
            }
            submit |= field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            ui.horizontal(|ui| {
                submit |= ui.button(text(self.kind.title(), HI)).clicked();
                if ui.button("Cancel").clicked() {
                    answer = Some(None);
                }
                ui.label(text(&self.error, RED));
            });
            if submit && !self.path.is_empty() {
                let mut path = self.dir.join(&self.path);
                if path.is_dir() {
                    self.browse(path);
                    return;
                }
                if path.extension().is_none() {
                    match self.kind {
                        FileAction::Save => {
                            path.set_extension("tcs");
                        }
                        FileAction::Export => {
                            path.set_extension(if self.stems { "stems" } else { "wav" });
                        }
                        _ => {}
                    }
                }
                if matches!(self.kind, FileAction::Save | FileAction::Export) && path.exists() {
                    self.error = "Already exists. Use a new name.".into();
                } else {
                    answer = Some(Some(path));
                }
            }
        });
        if modal.should_close() {
            Some(None)
        } else {
            answer
        }
    }
}

enum Completed {
    Opened(Session, Option<PathBuf>),
    Imported(Vec<Track>),
    Saved(PathBuf),
    Exported(PathBuf),
    Edited(Session, String),
}
enum Replace {
    New,
    Demo,
    Open(PathBuf),
    Quit,
}
pub struct Studio {
    session: Session,
    path: Option<PathBuf>,
    dir: PathBuf,
    dirty: bool,
    undo: Vec<Session>,
    redo: Vec<Session>,
    gesture: bool,
    selected: Option<(usize, usize)>,
    /// Track whose header was used last; editors follow it when no clip is selected.
    focus: usize,
    /// Header name being edited.
    rename: Option<(usize, String)>,
    /// Mixer name edit in progress, so typing a name is one undo step.
    naming: Option<usize>,
    cursor: u64,
    zoom: f32,
    snap: bool,
    follow: bool,
    cycle: bool,
    playback: Option<Playback>,
    recording: Option<Recording>,
    peak: f32,
    /// Decaying per-track meters. `Playback::track_peak` clears on read.
    levels: Vec<f32>,
    xruns: u64,
    status: String,
    error: bool,
    save_error: Option<String>,
    saving: bool,
    picker: Option<Picker>,
    confirm: Option<Replace>,
    quitting: bool,
    task: Option<JoinHandle<Result<Completed>>>,
    tools: tools::Tools,
    /// Bumped on every undoable change; background edits check it on return.
    recovery: recovery::Recovery,
    revision: u64,
    edit_base: Option<u64>,
}
impl Studio {
    pub fn new(ctx: &Context, initial: Option<PathBuf>) -> Self {
        let mut v = Visuals::dark();
        v.panel_fill = BG;
        v.window_fill = PANEL;
        v.window_stroke = Stroke::new(1., RULE);
        v.window_corner_radius = CornerRadius::same(2);
        v.window_shadow = Shadow {
            offset: [0, 10],
            blur: 28,
            spread: 0,
            color: Color32::from_black_alpha(150),
        };
        v.popup_shadow = Shadow::NONE;
        v.menu_corner_radius = CornerRadius::same(2);
        v.extreme_bg_color = Color32::from_rgb(9, 9, 10);
        v.faint_bg_color = Color32::from_rgb(18, 18, 20);
        v.code_bg_color = CELL;
        v.hyperlink_color = HI;
        v.warn_fg_color = RED;
        v.error_fg_color = RED;
        v.slider_trailing_fill = true;
        v.handle_shape = style::HandleShape::Rect { aspect_ratio: 0.45 };
        let flat = |w: &mut style::WidgetVisuals, fill: Color32, line: Color32, fg: Color32| {
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
            w.bg_stroke = Stroke::new(1., line);
            w.fg_stroke = Stroke::new(1., fg);
            w.corner_radius = CornerRadius::same(1);
            w.expansion = 0.;
        };
        flat(&mut v.widgets.noninteractive, PANEL, RULE, TEXT);
        flat(&mut v.widgets.inactive, CELL, RULE, TEXT);
        flat(
            &mut v.widgets.hovered,
            Color32::from_rgb(44, 44, 48),
            Color32::from_gray(96),
            HI,
        );
        flat(&mut v.widgets.active, Color32::from_rgb(54, 54, 58), HI, HI);
        flat(&mut v.widgets.open, CELL, Color32::from_gray(96), HI);
        v.selection.bg_fill = Color32::from_rgb(150, 38, 34);
        v.selection.stroke = Stroke::new(1., HI);
        v.override_text_color = Some(TEXT);
        ctx.set_visuals(v);
        ctx.style_mut(|style| {
            style.spacing.interact_size.y = 24.;
            style.spacing.button_padding = vec2(9., 4.);
            style.spacing.item_spacing = vec2(6., 6.);
            style.spacing.slider_rail_height = 2.;
            style.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1., RULE);
            for (ts, size) in [
                (TextStyle::Body, 13.),
                (TextStyle::Button, 12.5),
                (TextStyle::Small, 11.),
                (TextStyle::Heading, 18.),
                (TextStyle::Monospace, 12.),
            ] {
                if let Some(f) = style.text_styles.get_mut(&ts) {
                    f.size = size;
                }
            }
        });
        let mut app = Self {
            session: Session::default(),
            path: None,
            dir: home(),
            dirty: false,
            undo: vec![],
            redo: vec![],
            gesture: false,
            selected: None,
            focus: 0,
            rename: None,
            naming: None,
            cursor: 0,
            zoom: 1.,
            snap: true,
            follow: true,
            cycle: false,
            playback: None,
            recording: None,
            peak: 0.,
            levels: vec![],
            xruns: 0,
            status: "Drop audio here or load the demo to begin".into(),
            error: false,
            save_error: None,
            saving: false,
            picker: None,
            confirm: None,
            quitting: false,
            task: None,
            tools: tools::Tools::default(),
            recovery: Default::default(),
            revision: 0,
            edit_base: None,
        };
        if let Some(file) = initial {
            app.drop_files(vec![file]);
        }
        app
    }
    fn message(&mut self, s: impl Into<String>) {
        self.status = s.into();
        self.error = false;
    }
    fn fail(&mut self, e: impl std::fmt::Display) {
        self.status = format!("{e:#}");
        self.error = true;
    }
    fn run(&mut self, status: &str, job: impl FnOnce() -> Result<Completed> + Send + 'static) {
        if self.task.is_some() {
            return;
        }
        self.message(status);
        self.task = Some(thread::spawn(job));
    }
    fn poll(&mut self) {
        session::expression::restock();
        if self.task.as_ref().is_some_and(|t| t.is_finished()) {
            let result = self
                .task
                .take()
                .unwrap()
                .join()
                .unwrap_or_else(|_| Err(anyhow::anyhow!("Media worker failed")));
            if self.saving {
                self.save_error = result.as_ref().err().map(|e| format!("Save failed: {e:#}"));
                self.saving = false;
            }
            let base = self.edit_base.take();
            match result {
                Ok(Completed::Opened(s, path)) => {
                    self.save_error = None;
                    self.session = s;
                    self.revision += 1;

                    self.undo.clear();
                    self.redo.clear();
                    self.cursor = 0;
                    self.zoom = 1.;
                    self.selected = (!self.session.tracks.is_empty()).then_some((0, 0));
                    self.focus = 0;
                    self.rename = None;
                    self.message("Ready  /  Space to play");
                    self.opened_path(path);
                }
                Ok(Completed::Imported(tracks)) => {
                    self.checkpoint();
                    self.selected = Some((self.session.tracks.len(), 0));
                    self.session.tracks.extend(tracks);
                    self.message("Tracks added  /  Save to keep a self-contained copy");
                }
                Ok(Completed::Saved(p)) => {
                    self.message(format!("Saved {}", p.display()));
                    self.path = Some(p);
                    self.dirty = false;
                }
                Ok(Completed::Exported(p)) => self.message(format!("Exported {}", p.display())),
                Ok(Completed::Edited(_, _)) if base.is_some_and(|b| b != self.revision) => {
                    self.fail("Edit discarded • the session changed while it was rendering");
                }
                Ok(Completed::Edited(s, note)) => {
                    let before = std::mem::replace(&mut self.session, s);
                    self.commit(before);
                    self.valid_selection();
                    self.cursor = self.cursor.min(MAX_FRAMES);
                    self.message(note);
                }
                Err(e) => self.fail(e),
            }
        }
        self.peak *= 0.87;
        self.levels.resize(self.session.tracks.len(), 0.);
        for level in &mut self.levels {
            *level *= 0.87;
        }
        self.drain_launches();
        if let Some(p) = &self.playback {
            self.cursor = p.position();
            let (peak, xruns) = p.meter();
            self.peak = self.peak.max(peak);
            for (i, level) in self.levels.iter_mut().enumerate() {
                *level = (*level).max(p.track_peak(i));
            }
            self.xruns = xruns;
            if p.done() {
                self.pause();
            }
        }
        if let Some(r) = &self.recording {
            self.cursor = r.position();
            self.peak = self.peak.max(r.peak());
            let failed = r.failed() || r.full() || self.cursor >= MAX_FRAMES;
            if r.monitor_failed() {
                self.fail("Monitor output lost • still recording");
            }
            if failed {
                self.stop();
            }
        }
    }
    /// Stop playback. Returns true when a captured performance changed the
    /// session, so callers holding clip indexes or cloned state must re-read.
    fn pause(&mut self) -> bool {
        self.drain_launches();
        let mut changed = false;
        if let Some(mut p) = self.playback.take() {
            let stopped = p.stop();
            self.cursor = p.position();
            self.tools.heard.extend(p.drain_launches());
            if let Err(e) = stopped {
                self.fail(e);
            } else if self.status == "Playing" {
                self.message("Stopped");
            }
            changed = self.finish_performance(self.cursor);
        }
        self.tools.heard.clear();
        self.tools.queued.clear();
        changed
    }
    fn stop(&mut self) {
        self.pause();
        if let Some(mut r) = self.recording.take() {
            let path = r.path.clone();
            let start = r.start;
            if let Err(e) = r.stop() {
                self.fail(format!("{e} • {}", path.display()));
                return;
            }
            self.cursor = start;
            let compensation = self.tools.compensation;
            let punch = self.tools.punch();
            self.run("Finalizing recording…", move || {
                Ok(Completed::Imported(vec![Track::punch(
                    &path,
                    start,
                    compensation,
                    punch,
                )?]))
            });
        }
    }
    fn play(&mut self) {
        if self.recording.is_some() {
            self.stop();
            return;
        }
        if self.playback.is_some() {
            self.pause();
            return;
        }
        if self.cursor >= self.session.end() {
            self.cursor = 0;
        }
        self.tools.heard.clear();
        self.tools.queued.clear();
        match Playback::start(&self.session, self.cursor, self.cycle) {
            Ok(p) => {
                self.playback = Some(p);
                self.message("Playing");
            }
            Err(e) => self.fail(e),
        }
    }
    fn record(&mut self) {
        if self.recording.is_some() {
            self.stop();
            return;
        }
        self.pause();
        if self.session.tracks.len() >= MAX_TRACKS || self.cursor >= MAX_FRAMES {
            self.fail("No room for another take");
            return;
        }
        let dir = home().join("Music/TrackCraft/Takes");
        let backing = if self.cursor < self.session.end() {
            match Playback::start(&self.session, self.cursor, false) {
                Ok(p) => Some(p),
                Err(e) => {
                    self.fail(e);
                    return;
                }
            }
        } else {
            None
        };
        match Recording::start(&dir, self.cursor, self.tools.monitor) {
            Ok(r) => {
                self.playback = backing;
                self.message(format!("Recording • {}", r.path.display()));
                self.recording = Some(r);
            }
            Err(e) => self.fail(e),
        }
    }
    fn checkpoint(&mut self) {
        self.revision += 1;
        self.undo.push(self.session.clone());
        if self.undo.len() > 64 {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.dirty = true;
    }
    fn history(&mut self, redo: bool) {
        self.pause();
        let (src, dst) = if redo {
            (&mut self.redo, &mut self.undo)
        } else {
            (&mut self.undo, &mut self.redo)
        };
        if let Some(s) = src.pop() {
            dst.push(std::mem::replace(&mut self.session, s));
            self.revision += 1;
            self.selected = None;
            self.rename = None;
            self.dirty = true;
            self.cursor = self.cursor.min(self.session.end());
        }
    }
    fn replace(&mut self, action: Replace) {
        self.pause();
        if self.dirty {
            self.confirm = Some(action);
            return;
        }
        self.proceed(action);
    }
    fn proceed(&mut self, action: Replace) {
        match action {
            Replace::New => self.run("New session", || {
                Ok(Completed::Opened(Session::default(), None))
            }),
            Replace::Demo => self.run("Building demo…", || {
                Ok(Completed::Opened(Session::demo()?, None))
            }),
            Replace::Open(p) => self.run("Opening session…", move || {
                Ok(Completed::Opened(Session::open(&p)?, Some(p)))
            }),
            Replace::Quit => self.quitting = true,
        }
    }
    fn drop_files(&mut self, files: Vec<PathBuf>) {
        if files.is_empty() {
            return;
        }
        if files.len() == 1
            && files[0]
                .extension()
                .is_some_and(|x| x == "tcs" || x == "trackcraft")
        {
            self.replace(Replace::Open(files[0].clone()));
            return;
        }
        self.pause();
        let count = self.session.tracks.len() + files.len();
        self.run("Importing audio…", move || {
            ensure!(count <= MAX_TRACKS, "Up to {MAX_TRACKS} tracks per session");
            Ok(Completed::Imported(
                files
                    .iter()
                    .map(|p| session::import(p))
                    .collect::<Result<_>>()?,
            ))
        });
    }
    fn choose(&mut self, kind: FileAction) {
        let mut picker = Picker {
            kind,
            dir: self.dir.clone(),
            path: String::new(),
            entries: vec![],
            focus: true,
            stems: false,
            error: String::new(),
        };
        picker.browse(self.dir.clone());
        self.picker = Some(picker);
    }
    fn file(&mut self, kind: FileAction, path: PathBuf, replace: bool) {
        if let Some(dir) = path.parent() {
            self.dir = dir.into();
        }
        if self.tools.capture && matches!(kind, FileAction::Save | FileAction::Export) {
            self.pause();
        }
        let s = self.session.clone();
        match kind {
            FileAction::Import => self.drop_files(vec![path]),
            FileAction::Open => self.replace(Replace::Open(path)),
            FileAction::Save => {
                self.saving = true;
                self.run("Saving session…", move || {
                    s.save(&path, replace)?;
                    Ok(Completed::Saved(path))
                });
            }
            FileAction::Export => self.run("Rendering 48 kHz float audio…", move || {
                audio::export(&s, &path)?;
                Ok(Completed::Exported(path))
            }),
        }
    }
    fn save(&mut self) {
        if let Some(p) = self.path.clone() {
            self.file(FileAction::Save, p, true);
        } else {
            self.choose(FileAction::Save);
        }
    }
    fn edit_clip(&mut self, op: &str) {
        if self.pause() {
            self.message("Performance written • reselect a clip to edit");
            return;
        }
        let Some((i, j)) = self.selected else {
            self.fail("Select a clip first");
            return;
        };
        let Some(c) = self
            .session
            .tracks
            .get(i)
            .and_then(|t| t.lane.clips.get(j))
            .cloned()
        else {
            self.selected = None;
            return;
        };
        if op == "Split" && !(c.start < self.cursor && self.cursor < c.end()) {
            self.fail("Place the playhead inside the selected clip");
            return;
        }
        if op == "Duplicate" && c.end() + c.len > MAX_FRAMES {
            self.fail("Outside timeline");
            return;
        }
        self.checkpoint();
        let t = &mut self.session.tracks[i];
        match op {
            "Split" => {
                t.split(j, self.cursor);
                self.selected = Some((i, j + 1));
            }
            "Duplicate" => {
                let mut next = c;
                next.start = next.end();
                t.lane.clips.push(next);
                self.selected = Some((i, t.lane.clips.len() - 1));
            }
            _ => {
                t.lane.clips.remove(j);
                if t.lane.clips.is_empty() {
                    self.session.tracks.remove(i);
                }
                self.selected = None;
            }
        }
    }
    /// The track every editor works on: the selected clip's, else the last
    /// header clicked.
    fn lane(&self) -> Option<usize> {
        let i = self.selected.map_or(self.focus, |(i, _)| i);
        (i < self.session.tracks.len()).then_some(i)
    }
    fn focus_lane(&mut self, i: usize) {
        self.focus = i;
        if self.selected.is_some_and(|(s, _)| s != i) {
            self.selected = None;
        }
    }
    /// Stop the transport before an edit. False when that wrote a captured
    /// performance, which makes any index or clone held by the caller stale.
    fn ready(&mut self) -> bool {
        if self.pause() {
            self.message("Performance written • check the arrangement and repeat the edit");
            return false;
        }
        true
    }
    fn change_lane(&mut self, ui: &Ui, i: usize, lane: session::Lane) {
        if !self.ready() || i >= self.session.tracks.len() {
            return;
        }
        self.before_gesture(ui);
        self.session.tracks[i].lane = lane;
    }
    fn toggle_loop(&mut self) {
        self.cycle = !self.cycle;
        if self.playback.is_some() {
            self.pause();
            self.play();
        }
    }
    fn file_menu(&mut self, ui: &mut Ui) {
        ui.set_min_width(190.);
        let item = |ui: &mut Ui, label: &str, keys: &str| {
            let clicked = ui
                .add(
                    Button::new(label.to_owned())
                        .shortcut_text(keys.to_owned())
                        .min_size(vec2(190., 26.)),
                )
                .clicked();
            if clicked {
                ui.close_menu();
            }
            clicked
        };
        if item(ui, "New session", "Ctrl+N") {
            self.replace(Replace::New);
        }
        if item(ui, "Open…", "Ctrl+O") {
            self.choose(FileAction::Open);
        }
        if item(ui, "Load demo", "") {
            self.replace(Replace::Demo);
        }
        ui.separator();
        if item(ui, "Save", "Ctrl+S") {
            self.save();
        }
        if item(ui, "Save as…", "") {
            self.choose(FileAction::Save);
        }
        ui.separator();
        if item(ui, "Import audio…", "Ctrl+I") {
            self.choose(FileAction::Import);
        }
        if item(ui, "Export mix or stems…", "Ctrl+E") {
            self.choose(FileAction::Export);
        }
        ui.separator();
        if item(ui, "Quit", "Ctrl+Q") {
            self.replace(Replace::Quit);
        }
    }
    fn toolbar(&mut self, ui: &mut Ui) {
        let recording = self.recording.is_some();
        let running = self.playback.is_some();
        let wide = ui.available_width() > 1100.;
        let beats = self.cursor as f64 * self.session.bpm.max(1) as f64 / (RATE as f64 * 60.);
        let bar_no = (beats / 4.).floor() as u64 + 1;
        let beat = beats.floor() as u64 % 4 + 1;
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 6.;
            if wide {
                ui.label(tracked("TrackCraft", 11., RED));
                ui.add_space(8.);
            }
            ui.add_enabled_ui(!recording, |ui| {
                ui.menu_button("File", |ui| self.file_menu(ui));
                if wide {
                    if button(ui, "Import", "Ctrl+I • or drop audio files") {
                        self.choose(FileAction::Import);
                    }
                    if button(ui, "Export", "Ctrl+E • stereo mix or stems") {
                        self.choose(FileAction::Export);
                    }
                }
            });
            ui.add_space(4.);
            let name = self
                .path
                .as_ref()
                .and_then(|p| p.file_stem())
                .map(|s| s.to_string_lossy().into_owned())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "Untitled".into());
            let (title, r) = ui.allocate_exact_size(
                vec2(if wide { 190. } else { 124. }, 36.),
                Sense::hover(),
            );
            let p = ui.painter();
            clipped(ui, p, title.min + vec2(0., 1.), title.width(), &name, 15., HI);
            let (note, tone) = if self.dirty {
                ("Unsaved changes".to_string(), RED)
            } else {
                let n = self.session.tracks.len();
                (format!("{n} track{}", if n == 1 { "" } else { "s" }), DIM)
            };
            clipped(ui, p, title.min + vec2(0., 20.), title.width(), &note, 11.5, tone);
            r.on_hover_text(&name);
            ui.add(Separator::default().vertical().spacing(10.));

            // Transport.
            let size = vec2(32., 30.);
            ui.add_enabled_ui(!recording, |ui| {
                ui.spacing_mut().item_spacing.x = 4.;
                if icon_button(ui, Icon::Home, size, CELL, TEXT, "Return to start (Home)")
                    .clicked()
                {
                    self.pause();
                    self.cursor = 0;
                }
                let (icon, hint) = if running {
                    (Icon::Pause, "Pause (Space)")
                } else {
                    (Icon::Play, "Play (Space)")
                };
                if icon_button(ui, icon, vec2(44., 30.), HI, BG, hint).clicked() {
                    self.play();
                }
            });
            if icon_button(ui, Icon::Stop, size, CELL, TEXT, "Stop").clicked() {
                self.stop();
            }
            let (fill, dot, hint) = if recording {
                (RED, HI, "Finish take (R)")
            } else {
                (CELL, RED, "Record the default input to a new track (R). Use headphones.")
            };
            if icon_button(ui, Icon::Record, size, fill, dot, hint).clicked() {
                self.record();
            }
            ui.add_enabled_ui(!recording, |ui| {
                let (fill, color) = if self.cycle { (HI, BG) } else { (CELL, TEXT) };
                if icon_button(ui, Icon::Loop, size, fill, color, "Loop the arrangement (L)")
                    .clicked()
                {
                    self.toggle_loop();
                }
            });
            ui.add(Separator::default().vertical().spacing(10.));

            // Position: bar.beat large, clock and length beside it.
            let (rect, r) = ui.allocate_exact_size(vec2(158., 36.), Sense::hover());
            let p = ui.painter();
            let font = FontId::proportional(27.);
            let end = p.text(
                rect.left_center(),
                Align2::LEFT_CENTER,
                format!("{bar_no:02}"),
                font.clone(),
                if recording { RED } else { HI },
            );
            p.text(end.right_center(), Align2::LEFT_CENTER, format!(".{beat}"), font, RED);
            let mono = FontId::monospace(11.5);
            p.text(
                rect.right_top() + vec2(0., 3.),
                Align2::RIGHT_TOP,
                time(self.cursor),
                mono.clone(),
                TEXT,
            );
            p.text(
                rect.right_bottom() - vec2(0., 3.),
                Align2::RIGHT_BOTTOM,
                time(self.session.end()),
                mono,
                DIM,
            );
            r.on_hover_text("Bar . beat at the playhead (4/4), elapsed time and arrangement length");
            ui.add(Separator::default().vertical().spacing(10.));
            let mut bpm = self.session.bpm;
            if ui
                .add_enabled(
                    !recording,
                    DragValue::new(&mut bpm)
                        .range(30..=300)
                        .speed(0.25)
                        .update_while_editing(false)
                        .suffix(" BPM"),
                )
                .on_hover_text(
                    "Session tempo: drag, or click to type. Sets the grid and synced effects; audio keeps its rate.",
                )
                .changed()
                && self.ready()
            {
                self.before_gesture(ui);
                self.session.bpm = bpm;
            }

            // Output, pinned right.
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (rect, r) =
                    ui.allocate_exact_size(vec2(if wide { 84. } else { 44. }, 18.), Sense::hover());
                meter(
                    ui.painter(),
                    Rect::from_center_size(rect.center(), vec2(rect.width(), 6.)),
                    self.peak,
                    false,
                );
                r.on_hover_text("Output level • red at or above 0 dBFS");
                ui.add_enabled_ui(!recording, |ui| {
                    let mut gain = self.session.master as f64;
                    let mut changed = gain_value(ui, &mut gain, 1.5).changed();
                    changed |= bar(
                        ui,
                        vec2(if wide { 96. } else { 58. }, 20.),
                        &mut gain,
                        0.0..=1.5,
                        0.,
                        1.,
                    )
                    .on_hover_text("Master level • double-click for 0 dB")
                    .changed();
                    if changed {
                        self.before_gesture(ui);
                        self.session.master = gain as f32;
                        self.sync();
                    }
                });
                if wide {
                    ui.label(text("Master", TEXT).size(12.));
                }
            });
        });
    }
    fn before_gesture(&mut self, ui: &Ui) {
        if !self.gesture {
            self.checkpoint();
            self.gesture = ui.input(|i| i.pointer.primary_down());
        }
    }
    fn sync(&self) {
        if let Some(player) = &self.playback {
            player.update(&self.session);
        }
    }

    fn grid(&self, frame: f64) -> u64 {
        let beat = RATE as f64 * 60. / self.session.bpm as f64;
        if self.snap {
            ((frame / beat).round() * beat).round() as u64
        } else {
            frame.round() as u64
        }
    }
    fn edit_bar(&mut self, ui: &mut Ui) {
        let wide = ui.available_width() > 1100.;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            if ui
                .add_enabled(!self.undo.is_empty(), Button::new("Undo"))
                .on_hover_text("Ctrl+Z")
                .clicked()
            {
                self.history(false);
            }
            if ui
                .add_enabled(!self.redo.is_empty(), Button::new("Redo"))
                .on_hover_text("Ctrl+Shift+Z")
                .clicked()
            {
                self.history(true);
            }
            ui.add(Separator::default().vertical().spacing(8.));
            for (name, hint) in [
                ("Split", "Split at the playhead (S)"),
                ("Duplicate", "Repeat after itself (Ctrl+D)"),
                ("Delete", "Remove the clip (Delete)"),
            ] {
                if ui
                    .add_enabled(self.selected.is_some(), Button::new(name))
                    .on_hover_text(hint)
                    .on_disabled_hover_text("Select a clip first")
                    .clicked()
                {
                    self.edit_clip(name);
                }
            }
            if wide {
                if let Some(i) = self.lane() {
                    ui.add_space(8.);
                    ui.label(text(
                        match self.selected {
                            Some((_, j)) => {
                                format!("{}  •  clip {}", self.session.tracks[i].lane.name, j + 1)
                            }
                            None => self.session.tracks[i].lane.name.clone(),
                        },
                        TEXT,
                    ));
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.menu_button("Keys", |ui| {
                    Grid::new("keys").num_columns(2).show(ui, |ui| {
                        for (key, what) in [
                            ("Space", "Play or pause"),
                            ("R", "Record or finish take"),
                            ("L", "Loop"),
                            ("Home", "Return to start"),
                            ("S", "Split clip at playhead"),
                            ("Delete", "Remove clip"),
                            ("Ctrl+D", "Duplicate clip"),
                            ("Ctrl+Z", "Undo (Shift: redo)"),
                            ("T", "Show or hide the editor panel"),
                            ("1 – 8", "Switch editor"),
                            ("Ctrl+wheel", "Zoom the arrangement"),
                        ] {
                            ui.label(text(key, HI));
                            ui.label(what);
                            ui.end_row();
                        }
                    });
                });
                if ui.button("Fit").on_hover_text("Show everything").clicked() {
                    self.zoom = 1.;
                }
                if ui.button("+").on_hover_text("Zoom in").clicked() {
                    self.zoom = (self.zoom * 2.).min(256.);
                }
                if ui.button("−").on_hover_text("Zoom out").clicked() {
                    self.zoom = (self.zoom / 2.).max(1.);
                }
                ui.add(Separator::default().vertical().spacing(8.));
                toggle(
                    ui,
                    &mut self.follow,
                    "Follow",
                    HI,
                    "Keep the playhead in view while playing",
                );
                toggle(
                    ui,
                    &mut self.snap,
                    "Snap",
                    HI,
                    "Snap moves, seeks and automation to beats",
                );
            });
        });
    }
    fn timeline(&mut self, ui: &mut Ui) {
        if self.session.tracks.is_empty() {
            // Scroll so the entry buttons stay reachable in short windows.
            let avail = ui.available_size();
            ScrollArea::vertical()
                .id_salt("empty")
                .auto_shrink([false, false])
                .show(ui, |ui| self.empty_state(ui, avail));
            return;
        }
        self.edit_bar(ui);
        ui.add_space(2.);
        const RULER: f32 = 22.;
        let head_w = if ui.available_width() > 1100. {
            184.
        } else {
            156.
        };
        let room = ui.available_size();
        let width = (room.x - head_w - 8.).max(100.) * self.zoom;
        let duration = self.session.end().max(RATE as u64 * 4) as f32 * 1.04;
        let scale = width / duration;
        let beat = RATE as f32 * 60. / self.session.bpm as f32;
        let mut stride = 1.;
        while stride * beat * scale < 52. {
            stride *= 2.;
        }
        let count = self.session.tracks.len();
        let h = ((room.y - RULER - 8.) / count as f32).clamp(50., 104.);
        ScrollArea::both()
            .id_salt("arrangement")
            .auto_shrink([false, false])
            .drag_to_scroll(false)
            .show_viewport(ui, |ui, shown| {
                let (area, _) = ui.allocate_exact_size(
                    vec2(head_w + width, RULER + h * count as f32),
                    Sense::hover(),
                );
                // Headers and ruler stay pinned while the lanes scroll beneath.
                let view = Rect::from_min_size(area.min + shown.min.to_vec2(), shown.size());
                let lanes = Rect::from_min_max(view.min + vec2(head_w, RULER), view.max);
                let strip = Rect::from_min_max(
                    pos2(lanes.left(), view.top()),
                    pos2(view.right(), lanes.top()),
                );
                let painter = ui.painter_at(lanes);
                let ruler = ui.painter_at(strip);
                let left = area.left() + head_w;
                let top = area.top() + RULER;
                let bottom = area.bottom();
                let pos = |f: u64| left + f as f32 * scale;
                for i in 0..count {
                    painter.rect_filled(
                        Rect::from_min_size(
                            pos2(lanes.left(), top + i as f32 * h),
                            vec2(lanes.width(), h),
                        ),
                        0,
                        if i % 2 == 1 {
                            Color32::from_rgb(17, 17, 19)
                        } else {
                            PANEL
                        },
                    );
                }
                ruler.rect_filled(strip, 0, BG);
                let mut index = ((lanes.left() - left) / (beat * scale * stride))
                    .max(0.)
                    .floor() as u64;
                loop {
                    let x = left + index as f32 * beat * stride * scale;
                    if x > view.right() {
                        break;
                    }
                    let n = (index as f32 * stride) as u64;
                    let downbeat = n.is_multiple_of(4);
                    painter.vline(
                        x,
                        top..=bottom,
                        Stroke::new(1., Color32::from_gray(if downbeat { 42 } else { 28 })),
                    );
                    ruler.vline(
                        x,
                        strip.bottom() - if downbeat { 8. } else { 4. }..=strip.bottom(),
                        Stroke::new(1., Color32::from_gray(70)),
                    );
                    ruler.text(
                        pos2(x + 4., strip.top() + 3.),
                        Align2::LEFT_TOP,
                        if downbeat {
                            format!("{}", n / 4 + 1)
                        } else {
                            format!("{}.{}", n / 4 + 1, n % 4 + 1)
                        },
                        FontId::proportional(11.5),
                        if downbeat { TEXT } else { DIM },
                    );
                    index += 1;
                }
                let mut seek = None;
                let mut scrub = None;
                let mut drag = None;
                let mut open = None;
                let mut edit = None;
                let back = ui.interact(lanes, ui.id().with("seek"), Sense::click());
                if back.clicked() {
                    seek = back.interact_pointer_pos();
                }
                let bar = ui
                    .interact(strip, ui.id().with("ruler"), Sense::click_and_drag())
                    .on_hover_text("Click to seek, drag to scrub");
                if bar.clicked() {
                    seek = bar.interact_pointer_pos();
                } else if bar.dragged() {
                    scrub = bar.interact_pointer_pos();
                }
                // Waveforms read as progress: spent signal red, upcoming gray.
                // At rest on zero everything stays red so the arrangement is legible.
                let head_x = pos(self.cursor);
                let fresh = self.cursor == 0 && self.playback.is_none() && self.recording.is_none();
                for (i, t) in self.session.tracks.iter().enumerate() {
                    let y = top + i as f32 * h;
                    if y + h < lanes.top() || y > lanes.bottom() {
                        continue;
                    }
                    let color = if t.lane.mute { DIM } else { accent(i) };
                    painter.hline(lanes.x_range(), y + h, Stroke::new(1., RULE));
                    for (j, c) in t.lane.clips.iter().enumerate() {
                        let rect = Rect::from_min_max(
                            pos2(pos(c.start), y + 3.),
                            pos2(pos(c.end()).max(pos(c.start) + 3.), y + h - 3.),
                        );
                        let visible = lanes.intersect(rect);
                        if !visible.is_positive() {
                            continue;
                        }
                        let selected = self.selected == Some((i, j));
                        let p = painter.with_clip_rect(visible);
                        p.rect_filled(
                            rect,
                            1,
                            if selected {
                                Color32::from_rgb(40, 40, 44)
                            } else {
                                Color32::from_rgb(29, 29, 32)
                            },
                        );
                        let title = if h >= 62. { 18. } else { 0. };
                        let mid = (rect.top() + title + rect.bottom()) / 2.;
                        p.hline(
                            visible.x_range(),
                            mid,
                            Stroke::new(1., Color32::from_gray(52)),
                        );
                        for x in visible.left() as i32..visible.right().ceil() as i32 {
                            let sample = |px: f32| {
                                ((px - rect.left()).max(0.) / scale) as usize + c.offset as usize
                            };
                            let a = sample(x as f32) / PEAK;
                            let b = (sample(x as f32 + 1.) / PEAK + 1).min(t.media.peaks.len());
                            if a >= b {
                                continue;
                            }
                            let peak = t.media.peaks[a..b].iter().copied().fold(0f32, f32::max);
                            let extent = (peak * 1.7).clamp(0.012, 1.)
                                * (rect.height() - title - 6.).max(16.)
                                * 0.5;
                            let px = x as f32 + 0.5;
                            let (body, bright) = if fresh || px < head_x {
                                // Spent: signal colour, warming toward white just behind the head.
                                let near = 1. - ((head_x - px) / 18.).clamp(0., 1.);
                                let bright = if fresh || t.lane.mute {
                                    color
                                } else {
                                    color.lerp_to_gamma(HI, near * 0.45)
                                };
                                (color.gamma_multiply(0.78), bright)
                            } else if t.lane.mute {
                                (Color32::from_gray(64), Color32::from_gray(82))
                            } else {
                                (Color32::from_gray(98), Color32::from_gray(134))
                            };
                            // Body plus a brighter core for detail.
                            p.vline(px, mid - extent..=mid + extent, Stroke::new(1., body));
                            let core = extent * 0.45;
                            p.vline(px, mid - core..=mid + core, Stroke::new(1., bright));
                        }
                        if title > 0. {
                            p.text(
                                visible.min + vec2(7., 3.),
                                Align2::LEFT_TOP,
                                &t.lane.name,
                                FontId::proportional(12.),
                                if selected { HI } else { TEXT },
                            );
                        }
                        if c.silent {
                            p.rect_filled(rect, 1, BG.gamma_multiply(0.72));
                            p.text(
                                rect.center_bottom() - vec2(0., 6.),
                                Align2::CENTER_BOTTOM,
                                "Muted by comp",
                                FontId::proportional(12.),
                                TEXT,
                            );
                        }
                        // Fade ranges are in source frames; map them through the clip offset.
                        let at = |f: u64| pos(c.start + f.saturating_sub(c.offset).min(c.len));
                        let fade = Stroke::new(1., HI.gamma_multiply(0.7));
                        if let Some((a, b)) = c.fade_in.filter(|(a, b)| a < b) {
                            p.line_segment(
                                [pos2(at(a), rect.bottom()), pos2(at(b), rect.top())],
                                fade,
                            );
                        }
                        if let Some((a, b)) = c.fade_out.filter(|(a, b)| a < b) {
                            p.line_segment(
                                [pos2(at(a), rect.top()), pos2(at(b), rect.bottom())],
                                fade,
                            );
                        }
                        p.rect_stroke(
                            rect,
                            1,
                            if selected {
                                Stroke::new(2., HI)
                            } else {
                                Stroke::new(1., Color32::from_gray(52))
                            },
                            StrokeKind::Inside,
                        );
                        let response = ui
                            .interact(visible, ui.id().with((i, j)), Sense::click_and_drag())
                            .on_hover_cursor(CursorIcon::Grab);
                        if response.double_clicked() {
                            open = Some(tools::Tab::Clip);
                        }
                        if response.clicked() {
                            self.selected = Some((i, j));
                            seek = response.interact_pointer_pos();
                        }
                        if response.dragged_by(PointerButton::Primary) {
                            if let (Some(pointer), Some(start)) = (
                                response.interact_pointer_pos(),
                                ui.input(|input| input.pointer.press_origin()),
                            ) {
                                drag = Some((i, j, (pointer.x - start.x) / scale));
                            }
                        }
                    }
                    // Gain automation, legible at a glance without opening the editor.
                    if let (Some(first), Some(last)) =
                        (t.lane.automation.first(), t.lane.automation.last())
                    {
                        let gy = |g: f32| y + h - 5. - g / 2. * (h - 10.);
                        let mut path = vec![pos2(left, gy(first.1))];
                        path.extend(t.lane.automation.iter().map(|q| pos2(pos(q.0), gy(q.1))));
                        path.push(pos2(area.right().max(pos(last.0)), gy(last.1)));
                        painter.line(path, Stroke::new(1.5, HI.gamma_multiply(0.6)));
                    }
                }
                if view.bottom() - bottom > 40. {
                    painter.text(
                        pos2(lanes.left() + 14., bottom + 14.),
                        Align2::LEFT_TOP,
                        "Drop audio here to add a track",
                        FontId::proportional(12.5),
                        DIM,
                    );
                }
                // Playhead through every row, with a grip in the ruler.
                let x = pos(self.cursor);
                let head = if self.recording.is_some() { RED } else { HI };
                painter.vline(
                    x,
                    lanes.y_range(),
                    Stroke::new(3., head.gamma_multiply(0.14)),
                );
                painter.vline(x, lanes.y_range(), Stroke::new(1., head));
                ruler.hline(
                    strip.left()..=x.clamp(strip.left(), strip.right()),
                    strip.bottom() - 1.,
                    Stroke::new(2., RED),
                );
                ruler.add(Shape::convex_polygon(
                    vec![
                        pos2(x - 5., strip.bottom() - 8.),
                        pos2(x + 5., strip.bottom() - 8.),
                        pos2(x, strip.bottom()),
                    ],
                    head,
                    Stroke::NONE,
                ));

                // Pinned track headers, interactive above any clip beneath them.
                let heads = Rect::from_min_max(
                    pos2(view.left(), lanes.top()),
                    pos2(lanes.left(), view.bottom()),
                );
                let clip = ui.clip_rect();
                ui.painter()
                    .rect_filled(Rect::from_min_max(view.min, heads.right_top()), 0, BG);
                ui.painter().text(
                    view.min + vec2(10., 4.),
                    Align2::LEFT_TOP,
                    format!("{count} track{}", if count == 1 { "" } else { "s" }),
                    FontId::proportional(11.5),
                    DIM,
                );
                ui.set_clip_rect(clip.intersect(heads));
                ui.painter().rect_filled(heads, 0, BG);
                for (i, t) in self.session.tracks.iter().enumerate() {
                    let row = Rect::from_min_size(
                        pos2(heads.left(), top + i as f32 * h),
                        vec2(head_w, h),
                    );
                    if !row.intersects(heads) {
                        continue;
                    }
                    let focused = self.selected.map_or(self.focus, |(s, _)| s) == i;
                    let level = self.levels.get(i).copied().unwrap_or(0.);
                    header(
                        ui,
                        row,
                        i,
                        &t.lane,
                        focused,
                        level,
                        &mut self.rename,
                        &mut edit,
                    );
                }
                ui.set_clip_rect(clip);
                ui.painter().vline(
                    lanes.left(),
                    view.top()..=bottom.min(view.bottom()),
                    Stroke::new(1., Color32::from_gray(60)),
                );

                if self.follow && self.playback.is_some() && !lanes.x_range().contains(x) {
                    ui.scroll_to_rect(
                        Rect::from_x_y_ranges(
                            x - head_w - 24.0..=x + lanes.width() * 0.7,
                            view.center().y..=view.center().y,
                        ),
                        None,
                    );
                }
                if ui.rect_contains_pointer(view) {
                    let zoom = ui.input(|i| i.zoom_delta());
                    if zoom != 1. {
                        self.zoom = (self.zoom * zoom).clamp(1., 256.);
                    }
                }
                if let Some(pointer) = seek {
                    let playing = self.playback.is_some();
                    self.pause();
                    self.cursor = self
                        .grid(((pointer.x - left).max(0.) / scale) as f64)
                        .min(MAX_FRAMES);
                    if playing && self.cursor < self.session.end() {
                        self.play();
                    }
                } else if let Some(pointer) = scrub {
                    self.pause();
                    self.cursor = self
                        .grid(((pointer.x - left).max(0.) / scale) as f64)
                        .min(MAX_FRAMES);
                }
                if let Some((i, j, delta)) = drag.filter(|_| !self.pause()) {
                    self.selected = Some((i, j));
                    self.before_gesture(ui);
                    if let Some(c) = self
                        .undo
                        .last()
                        .and_then(|s| s.tracks.get(i))
                        .and_then(|t| t.lane.clips.get(j))
                    {
                        let start = self
                            .grid(c.start as f64 + delta as f64)
                            .min(MAX_FRAMES - c.len);
                        if let Some(clip) = self
                            .session
                            .tracks
                            .get_mut(i)
                            .and_then(|t| t.lane.clips.get_mut(j))
                        {
                            clip.start = start;
                        }
                    }
                }
                if let Some((i, action)) = edit {
                    self.header_edit(ui, i, action);
                }
                if let Some(tab) = open {
                    self.show_tab(tab);
                }
            });
    }

    fn header_edit(&mut self, ui: &Ui, i: usize, action: HeadEdit) {
        if i >= self.session.tracks.len() {
            return;
        }
        match action {
            HeadEdit::Select => self.focus_lane(i),
            HeadEdit::Open(tab) => {
                self.focus_lane(i);
                self.show_tab(tab);
            }
            HeadEdit::Mute => {
                self.checkpoint();
                let lane = &mut self.session.tracks[i].lane;
                lane.mute = !lane.mute;
                self.sync();
            }
            HeadEdit::Solo => {
                self.checkpoint();
                let lane = &mut self.session.tracks[i].lane;
                lane.solo = !lane.solo;
                self.sync();
            }
            HeadEdit::Volume(v) => {
                self.before_gesture(ui);
                self.session.tracks[i].lane.volume = v;
                self.sync();
            }
            HeadEdit::Rename(name) => {
                if !name.is_empty() && self.session.tracks[i].lane.name != name {
                    self.checkpoint();
                    self.session.tracks[i].lane.name = name;
                }
            }
            HeadEdit::Remove => {
                if self.ready() {
                    self.checkpoint();
                    let t = self.session.tracks.remove(i);
                    self.selected = None;
                    self.rename = None;
                    self.message(format!("Removed {} • Ctrl+Z restores it", t.lane.name));
                }
            }
        }
    }

    /// First-run canvas: the real entry points and nothing else.
    fn empty_state(&mut self, ui: &mut Ui, avail: Vec2) {
        ui.add_space(((avail.y - 270.) * 0.42).clamp(8., 220.));
        ui.vertical_centered(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(284., 14.), Sense::hover());
            for k in 0..16 {
                let r = Rect::from_min_size(rect.min + vec2(k as f32 * 18., 0.), vec2(14., 14.));
                ui.painter()
                    .rect_filled(r, 1, if k % 4 == 0 { RED } else { CELL });
            }
            ui.add_space(18.);
            ui.label(RichText::new("Start with sound").size(26.).color(HI));
            ui.add_space(2.);
            ui.label("Drop audio files anywhere, record a take, or build a pattern.");
            ui.add_space(12.);
            if ui
                .add_sized([260., 34.], primary("Load the four-track demo"))
                .clicked()
            {
                self.replace(Replace::Demo);
            }
            if ui
                .add_sized([260., 30.], Button::new("Import audio…"))
                .on_hover_text("Ctrl+I")
                .clicked()
            {
                self.choose(FileAction::Import);
            }
            if ui
                .add_sized([260., 30.], Button::new("Open a saved session…"))
                .on_hover_text("Ctrl+O")
                .clicked()
            {
                self.choose(FileAction::Open);
            }
            if ui
                .add_sized([260., 30.], Button::new("Write a synth pattern"))
                .on_hover_text("Opens the step editor")
                .clicked()
            {
                self.show_tab(tools::Tab::Pattern);
            }
        });
    }

    fn shortcuts(&mut self, ctx: &Context) {
        if self.task.is_some()
            || self.picker.is_some()
            || self.confirm.is_some()
            || ctx.wants_keyboard_input()
        {
            return;
        }
        // Ctrl can be released before the frame that handles the keystroke.
        let pressed = ctx.input(|i| {
            i.events.iter().find_map(|event| match event {
                Event::Key {
                    key,
                    pressed: true,
                    repeat: false,
                    modifiers,
                    ..
                } => Some((*key, *modifiers)),
                _ => None,
            })
        });
        let key = |k| pressed.is_some_and(|(code, _)| code == k);
        if self.recording.is_some() {
            if key(Key::Space) || key(Key::R) {
                self.stop();
            }
            return;
        }
        let files: Vec<_> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        if !files.is_empty() {
            self.drop_files(files);
            return;
        }
        let Some((code, modifiers)) = pressed else {
            return;
        };
        if modifiers.command {
            if self.tools.open
                && self.tools.tab == tools::Tab::Pattern
                && (key(Key::ArrowUp) || key(Key::ArrowDown))
            {
                self.transpose_pattern(key(Key::ArrowUp));
            } else if key(Key::O) {
                self.choose(FileAction::Open);
            } else if key(Key::S) {
                self.save();
            } else if key(Key::E) {
                self.choose(FileAction::Export);
            } else if key(Key::I) {
                self.choose(FileAction::Import);
            } else if key(Key::N) {
                self.replace(Replace::New);
            } else if key(Key::D) {
                self.edit_clip("Duplicate");
            } else if key(Key::Z) {
                self.history(modifiers.shift);
            } else if key(Key::Q) {
                self.replace(Replace::Quit);
            }
        } else if key(Key::Space) {
            self.play();
        } else if key(Key::R) {
            self.record();
        } else if key(Key::L) {
            self.toggle_loop();
        } else if key(Key::Home) {
            self.pause();
            self.cursor = 0;
        } else if key(Key::Delete) {
            self.edit_clip("Delete");
        } else if key(Key::S) {
            self.edit_clip("Split");
        } else if key(Key::T) {
            self.toggle_dock();
        } else if let Some(tab) = tools::Tab::from_key(code) {
            self.show_tab(tab);
        }
    }
}

enum HeadEdit {
    Select,
    Mute,
    Solo,
    Volume(f64),
    Rename(String),
    Open(tools::Tab),
    Remove,
}

/// One pinned track header: name, mute, solo, level and live meter.
#[allow(clippy::too_many_arguments)]
fn header(
    ui: &mut Ui,
    row: Rect,
    i: usize,
    lane: &session::Lane,
    focused: bool,
    level: f32,
    rename: &mut Option<(usize, String)>,
    edit: &mut Option<(usize, HeadEdit)>,
) {
    let id = ui.id().with(("header", i));
    // Claim drags too, so they never reach a clip scrolled underneath.
    let r = ui.interact(row, id, Sense::click_and_drag());
    let p = ui.painter().clone();
    p.rect_filled(
        row,
        0,
        if focused {
            Color32::from_rgb(36, 36, 40)
        } else if r.hovered() {
            Color32::from_rgb(30, 30, 33)
        } else {
            RAISED
        },
    );
    p.hline(row.x_range(), row.bottom(), Stroke::new(1., RULE));
    if focused {
        p.vline(row.left() + 1.5, row.y_range(), Stroke::new(3., RED));
    }
    let y = row.top() + 6.;
    p.text(
        pos2(row.left() + 10., y + 1.),
        Align2::LEFT_TOP,
        format!("{:02}", i + 1),
        FontId::proportional(12.),
        if lane.mute { DIM } else { accent(i) },
    );
    let name = Rect::from_min_max(
        pos2(row.left() + 31., y - 1.),
        pos2(row.right() - 18., y + 18.),
    );
    let mut renaming = false;
    if let Some((_, value)) = rename.as_mut().filter(|(k, _)| *k == i) {
        renaming = true;
        let field = ui.put(
            name,
            TextEdit::singleline(value)
                .id(id.with("rename"))
                .char_limit(80)
                .margin(Margin::symmetric(2, 0)),
        );
        if field.lost_focus() {
            if !ui.input(|i| i.key_pressed(Key::Escape)) {
                *edit = Some((i, HeadEdit::Rename(value.trim().to_owned())));
            }
            *rename = None;
        } else if !field.has_focus() {
            field.request_focus();
        }
    }
    if !renaming {
        clipped(
            ui,
            &p,
            name.min,
            name.width(),
            &lane.name,
            13.5,
            if focused { HI } else { TEXT },
        );
    }
    if r.double_clicked() {
        *rename = Some((i, lane.name.clone()));
    }
    if r.clicked() {
        *edit = Some((i, HeadEdit::Select));
    }
    r.widget_info(|| {
        WidgetInfo::selected(WidgetType::Button, ui.is_enabled(), focused, &lane.name)
    });
    r.context_menu(|ui| {
        let mut act = |ui: &mut Ui, label: &str, action: HeadEdit| {
            if ui.button(label).clicked() {
                *edit = Some((i, action));
                ui.close_menu();
            }
        };
        act(ui, "Edit devices", HeadEdit::Open(tools::Tab::Devices));
        act(
            ui,
            "Edit automation",
            HeadEdit::Open(tools::Tab::Automation),
        );
        act(ui, "Edit routing", HeadEdit::Open(tools::Tab::Routing));
        if ui.button("Rename").clicked() {
            *rename = Some((i, lane.name.clone()));
            ui.close_menu();
        }
        ui.separator();
        if ui.button(text("Remove track", RED)).clicked() {
            *edit = Some((i, HeadEdit::Remove));
            ui.close_menu();
        }
    });
    let y = row.top() + 26.;
    let mute = Rect::from_min_size(pos2(row.left() + 10., y), vec2(23., 19.));
    let solo = mute.translate(vec2(26., 0.));
    if chip_at(ui, mute, id.with("mute"), "M", lane.mute, RED, "Mute") {
        *edit = Some((i, HeadEdit::Mute));
    }
    if chip_at(ui, solo, id.with("solo"), "S", lane.solo, HI, "Solo") {
        *edit = Some((i, HeadEdit::Solo));
    }
    let slider = Rect::from_min_max(pos2(solo.right() + 8., y), pos2(row.right() - 20., y + 19.));
    let mut volume = lane.volume;
    if bar_at(
        ui,
        slider,
        id.with("volume"),
        &mut volume,
        0.0..=2.0,
        0.,
        1.,
    )
    .on_hover_text(format!("Gain {} • double-click for 0 dB", db(lane.volume)))
    .changed()
    {
        *edit = Some((i, HeadEdit::Volume(volume)));
    }
    if row.height() >= 72. {
        let mut parts = vec![];
        if lane.fx != Fx::Dry {
            parts.push(format!("{:?}", lane.fx));
        }
        parts.extend(
            lane.chain
                .iter()
                .filter(|d| d.enabled)
                .map(|d| format!("{:?}", d.fx)),
        );
        if lane.depth > 0. {
            parts.push("Tremolo".into());
        }
        if lane.pan_depth > 0. {
            parts.push("Auto-pan".into());
        }
        clipped(
            ui,
            &p,
            pos2(row.left() + 10., row.top() + 51.),
            row.width() - 30.,
            &parts.join(" • "),
            11.5,
            DIM,
        );
    }
    meter(
        &p,
        Rect::from_min_max(
            pos2(row.right() - 11., row.top() + 6.),
            pos2(row.right() - 6., row.bottom() - 6.),
        ),
        level,
        true,
    );
}

impl eframe::App for Studio {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.poll();
        self.poll_recovery(ctx);
        self.focus = self
            .selected
            .map_or(self.focus, |(i, _)| i)
            .min(self.session.tracks.len().saturating_sub(1));
        if !ctx.input(|i| i.pointer.primary_down()) {
            self.gesture = false;
        }
        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting {
            if self.tools.capture {
                self.pause();
            }
            if self.task.is_some() || self.dirty || self.recording.is_some() {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                if self.recording.is_some() {
                    self.stop();
                } else if self.task.is_none() {
                    self.picker = None;
                    self.replace(Replace::Quit);
                }
            }
        }
        self.shortcuts(ctx);
        let height = ctx.screen_rect().height();
        let flat = |fill: Color32, x: i8, y: i8| {
            Frame::new()
                .fill(fill)
                .inner_margin(Margin::symmetric(x, y))
        };
        TopBottomPanel::top("controls")
            .exact_height(50.)
            .frame(flat(PANEL, 12, 0))
            .show(ctx, |ui| {
                let edge = ui.max_rect().expand2(vec2(12., 0.));
                ui.add_enabled_ui(self.task.is_none(), |ui| self.toolbar(ui));
                let end = self.session.end();
                if end > 0 {
                    // Whole-song progress along the header's lower edge.
                    let done = (self.cursor as f32 / end as f32).min(1.);
                    ui.painter().rect_filled(
                        Rect::from_min_size(
                            pos2(edge.left(), edge.bottom() - 2.),
                            vec2(edge.width() * done, 2.),
                        ),
                        0,
                        RED,
                    );
                }
            });
        if let Some(message) = self.save_error.clone() {
            TopBottomPanel::top("save-error")
                .frame(flat(Color32::from_rgb(48, 18, 17), 12, 5))
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        if ui.button("Dismiss").clicked() {
                            self.save_error = None;
                        }
                        ui.add(Label::new(text(message.as_str(), HI)).truncate())
                            .on_hover_text(message.as_str());
                    });
                });
        }
        TopBottomPanel::bottom("status")
            .exact_height(32.)
            .frame(flat(PANEL, 8, 0))
            .show(ctx, |ui| self.footer(ui));
        if self.dock_visible() {
            TopBottomPanel::bottom("dock")
                .resizable(true)
                .default_height(if height < 670. { 224. } else { 290. })
                .height_range(150.0..=(height - 280.).max(180.))
                .frame(flat(PANEL, 12, 8))
                .show(ctx, |ui| self.dock(ui));
        }
        CentralPanel::default()
            .frame(flat(BG, 8, 6))
            .show(ctx, |ui| {
                ui.add_enabled_ui(self.recording.is_none() && self.task.is_none(), |ui| {
                    self.timeline(ui)
                });
            });
        if let Some(picker) = &mut self.picker {
            if let Some(answer) = picker.show(ctx) {
                let kind = picker.kind;
                self.picker = None;
                if let Some(path) = answer {
                    self.file(kind, path, false);
                }
            }
        }
        if self.confirm.is_some() {
            let modal = Modal::new(Id::new("discard")).show(ctx, |ui| {
                ui.heading("Discard unsaved edits?");
                ui.horizontal(|ui| {
                    if ui.button("Keep editing").clicked() {
                        self.confirm = None;
                    }
                    if ui.button(text("Discard", RED)).clicked() {
                        if let Some(action) = self.confirm.take() {
                            self.proceed(action);
                        }
                    }
                });
            });
            if modal.should_close() {
                self.confirm = None;
            }
        }
        if self.quitting {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        if self.task.is_some()
            || self.playback.is_some()
            || self.recording.is_some()
            || self.peak > 0.001
            || self.levels.iter().any(|&l| l > 0.001)
        {
            ctx.request_repaint_after(Duration::from_millis(25));
        }
    }
}
