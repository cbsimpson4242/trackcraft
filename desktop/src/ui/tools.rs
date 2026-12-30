// SPDX-License-Identifier: GPL-3.0-or-later
//! Docked editor panel: tab switching, pattern editor, automation settings,
//! clip editing, take setup and routing.
use super::*;
use crate::{audio::Launch, session::Voice};

const STEPS: usize = 16;
const PITCHES: usize = 128;
const ROWS: u8 = 12;
const NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

#[derive(Clone, Copy, PartialEq, Default)]
pub enum Tab {
    #[default]
    Mixer,
    Launcher,
    Pattern,
    Devices,
    Automation,
    Clip,
    Takes,
    Routing,
}
impl Tab {
    const ALL: [(Self, Key, &'static str, &'static str); 8] = [
        (Self::Mixer, Key::Num1, "Mixer", "Levels, pan and inserts"),
        (
            Self::Launcher,
            Key::Num2,
            "Launcher",
            "Clip slots and scenes",
        ),
        (
            Self::Pattern,
            Key::Num3,
            "Pattern",
            "Step synth and MIDI files",
        ),
        (
            Self::Devices,
            Key::Num4,
            "Devices",
            "Effect chain and modulation",
        ),
        (Self::Automation, Key::Num5, "Automation", "Draw track gain"),
        (
            Self::Clip,
            Key::Num6,
            "Clip",
            "Position, fades, comping and stretch",
        ),
        (
            Self::Takes,
            Key::Num7,
            "Takes",
            "Latency, punch and recovery",
        ),
        (
            Self::Routing,
            Key::Num8,
            "Routing",
            "Room sends, group bus and ducking",
        ),
    ];
    pub fn from_key(key: Key) -> Option<Self> {
        Self::ALL.iter().find(|t| t.1 == key).map(|t| t.0)
    }
    /// Editors that work before the session has any track.
    fn standalone(self) -> bool {
        matches!(self, Self::Pattern | Self::Takes)
    }
}

pub struct Tools {
    pub open: bool,
    pub tab: Tab,
    /// Launcher slot that pin and clear act on.
    pub slot: usize,
    /// Launches sent but not yet heard, one per track.
    pub queued: Vec<(usize, Option<usize>)>,
    /// Automation point being dragged, and the timeline span frozen for it.
    pub point: Option<usize>,
    pub span: u64,
    voice: Voice,
    swing: u8,
    /// Launches confirmed as heard during the current transport run.
    pub heard: Vec<Launch>,
    /// Write performance to the arrangement when the transport pauses.
    pub capture: bool,
    pub compensation: u64,
    punching: bool,
    punch: (u64, u64),
    stretch: u64,
    /// Velocity per (pitch row, step); 0 means no note.
    grid: [[u8; STEPS]; PITCHES],
    velocity: u8,
    pub gain: f32,
    fade: u64,
    /// Opt-in software monitoring while recording (headphones only).
    pub monitor: bool,
    /// Reference frame for measuring latency compensation.
    mark: Option<u64>,
    /// Offline LADSPA print fields: library base name, plugin label, controls.
    pub library: String,
    pub label: String,
    pub controls: String,
    /// Absolute path of the MIDI file used by Import/Save.
    midi_path: String,
    /// Visible octave. Changing the view must never discard offscreen pitches.
    octave: i8,
}
impl Default for Tools {
    fn default() -> Self {
        Self {
            open: true,
            tab: Tab::Mixer,
            slot: 0,
            queued: vec![],
            point: None,
            span: 0,
            voice: Voice::default(),
            swing: 0,
            heard: vec![],
            capture: false,
            compensation: 0,
            punching: false,
            punch: (0, 0),
            stretch: 0,
            grid: [[0; STEPS]; PITCHES],
            velocity: 100,
            gain: 1.,
            fade: (RATE / 100) as u64,
            monitor: false,
            mark: None,
            library: String::new(),
            label: String::new(),
            controls: String::new(),
            midi_path: home().join("Music/pattern.mid").display().to_string(),
            octave: 4,
        }
    }
}
impl Tools {
    pub fn punch(&self) -> Option<(u64, u64)> {
        (self.punching && self.punch.0 < self.punch.1).then_some(self.punch)
    }
    /// The last page overlaps the previous one to end exactly at MIDI pitch 127.
    fn low(&self) -> u8 {
        (12 * (self.octave as i16 + 1)).clamp(0, 128 - ROWS as i16) as u8
    }
    fn notes(&self) -> Vec<(u8, u8, u8)> {
        let mut notes = vec![];
        for (key, steps) in self.grid.iter().enumerate() {
            for (step, &v) in steps.iter().enumerate() {
                if v > 0 {
                    notes.push((step as u8, key as u8, v));
                }
            }
        }
        notes.sort_unstable();
        notes
    }
    fn load(&mut self, notes: &[(u8, u8, u8)]) {
        self.grid = [[0; STEPS]; PITCHES];
        for &(step, pitch, v) in notes {
            let cell = &mut self.grid[pitch as usize][step as usize];
            *cell = (*cell).max(v);
        }
        let first = self.low();
        if !notes.iter().any(|n| (first..first + ROWS).contains(&n.1)) {
            if let Some(lowest) = notes.iter().map(|n| n.1).min() {
                self.octave = (lowest / 12) as i8 - 1;
            }
        }
    }
    fn transpose(&mut self, up: bool) -> bool {
        let edge = if up {
            &self.grid[PITCHES - 12..]
        } else {
            &self.grid[..12]
        };
        if edge.iter().flatten().any(|v| *v != 0) {
            return false;
        }
        if up {
            self.grid.rotate_right(12);
            self.octave = (self.octave + 1).min(9);
        } else {
            self.grid.rotate_left(12);
            self.octave = (self.octave - 1).max(-1);
        }
        true
    }
}

impl Studio {
    pub(super) fn transpose_pattern(&mut self, up: bool) {
        if self.tools.transpose(up) {
            self.message("Pattern transposed • apply to track to update the audio");
        } else {
            self.fail("Cannot transpose past the MIDI pitch range");
        }
    }
    /// Collect confirmed launch events from the running transport.
    pub(super) fn drain_launches(&mut self) {
        if let Some(p) = &self.playback {
            let events = p.drain_launches();
            for e in &events {
                self.tools.queued.retain(|q| *q != (e.track, e.slot));
            }
            self.tools.heard.extend(events);
        }
    }
    /// Called after the transport stopped at `end`: optionally write the heard
    /// performance into the arrangement, then forget it either way.
    /// Returns true when the session was changed.
    pub(super) fn finish_performance(&mut self, end: u64) -> bool {
        let heard = std::mem::take(&mut self.tools.heard);
        if !self.tools.capture || heard.is_empty() {
            return false;
        }
        let before = self.session.clone();
        match self.session.capture(&heard, end) {
            Ok(()) => {
                self.commit(before);
                self.selected = None;
                self.message(format!("Performance written • {} launches", heard.len()));
                true
            }
            Err(e) => {
                self.session = before;
                self.fail(e);
                false
            }
        }
    }
    /// Push a pre-edit snapshot as one undo step.
    pub(super) fn commit(&mut self, before: session::Session) {
        self.undo.push(before);
        if self.undo.len() > 64 {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.dirty = true;
        self.revision += 1;
    }
    /// Run a background edit on a session clone; its result is discarded if
    /// the session changes before it returns.
    pub(super) fn run_edit(
        &mut self,
        status: &str,
        job: impl FnOnce() -> anyhow::Result<Completed> + Send + 'static,
    ) {
        if self.task.is_some() {
            return;
        }
        self.edit_base = Some(self.revision);
        self.run(status, job);
    }
    pub(super) fn valid_selection(&mut self) {
        if let Some((i, j)) = self.selected {
            if self
                .session
                .tracks
                .get(i)
                .is_none_or(|t| j >= t.lane.clips.len())
            {
                self.selected = None;
            }
        }
    }
    pub(super) fn dock_visible(&self) -> bool {
        self.tools.open && (!self.session.tracks.is_empty() || self.tools.tab.standalone())
    }
    pub(super) fn show_tab(&mut self, tab: Tab) {
        if self.session.tracks.is_empty() && !tab.standalone() {
            self.message("Add a track first: import audio, record or write a pattern");
            return;
        }
        self.tools.tab = tab;
        self.tools.open = true;
    }
    pub(super) fn toggle_dock(&mut self) {
        if self.dock_visible() {
            self.tools.open = false;
        } else if self.session.tracks.is_empty() && !self.tools.tab.standalone() {
            self.show_tab(Tab::Pattern);
        } else {
            self.tools.open = true;
        }
    }

    /// Editor switches and session status, always at the window's lower edge.
    pub(super) fn footer(&mut self, ui: &mut Ui) {
        let shown = self.dock_visible();
        let empty = self.session.tracks.is_empty();
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 2.;
            ui.spacing_mut().button_padding.x = 8.;
            let (icon, hint) = if shown {
                (Icon::Down, "Hide the editor panel (T)")
            } else {
                (Icon::Up, "Show the editor panel (T)")
            };
            if icon_button(ui, icon, vec2(28., 24.), CELL, TEXT, hint).clicked() {
                self.toggle_dock();
            }
            ui.add_space(4.);
            for (n, (tab, _, name, hint)) in Tab::ALL.into_iter().enumerate() {
                let on = shown && self.tools.tab == tab;
                let r = ui
                    .add_enabled(
                        !empty || tab.standalone(),
                        Button::new(text(name, if on { HI } else { TEXT }))
                            .fill(if on {
                                Color32::from_rgb(44, 44, 48)
                            } else {
                                Color32::TRANSPARENT
                            })
                            .stroke(Stroke::NONE)
                            .min_size(vec2(0., 32.)),
                    )
                    .on_hover_text(format!("{hint} ({})", n + 1))
                    .on_disabled_hover_text("Add a track first");
                if on {
                    ui.painter()
                        .hline(r.rect.x_range(), r.rect.top() + 1., Stroke::new(2., RED));
                } else if r.hovered() {
                    ui.painter()
                        .hline(r.rect.x_range(), r.rect.top() + 1., Stroke::new(1., DIM));
                }
                if r.clicked() {
                    if on {
                        self.tools.open = false;
                    } else {
                        self.show_tab(tab);
                    }
                }
            }
            ui.add(Separator::default().vertical().spacing(12.));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.;
                if self.xruns > 0 {
                    ui.label(text(format!("{} underruns", self.xruns), RED).size(12.))
                        .on_hover_text("The audio device ran out of data during playback");
                } else if ui.available_width() > 420. {
                    ui.label(text("48 kHz", DIM).size(12.));
                }
                if self.task.is_some() {
                    ui.spinner();
                    if self.playback.is_some() && ui.button("Stop playback").clicked() {
                        self.pause();
                    }
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(
                        Label::new(
                            text(&self.status, if self.error { RED } else { TEXT }).size(12.),
                        )
                        .truncate(),
                    )
                    .on_hover_text(&self.status);
                });
            });
        });
    }

    pub(super) fn dock(&mut self, ui: &mut Ui) {
        // Claim the whole panel first so its height is the user's, not the
        // content's, then lay the editor out inside it.
        let body = ui.available_rect_before_wrap();
        ui.allocate_rect(body, Sense::hover());
        let mut inner = ui.new_child(
            UiBuilder::new()
                .id_salt(("dock", self.tools.tab as u8))
                .max_rect(body)
                .layout(Layout::top_down(Align::Min)),
        );
        let ui = &mut inner;
        ui.set_clip_rect(body.expand(2.).intersect(ui.clip_rect()));
        ui.spacing_mut().item_spacing = vec2(6., 5.);
        let enabled = self.task.is_none() && self.recording.is_none();
        ui.add_enabled_ui(enabled, |ui| match self.tools.tab {
            Tab::Mixer => self.mixer(ui),
            Tab::Launcher => self.launcher(ui),
            Tab::Pattern => self.pattern(ui),
            Tab::Devices => self.devices(ui),
            Tab::Automation => self.automation(ui),
            Tab::Clip => self.clip_editor(ui),
            Tab::Takes => self.takes(ui),
            Tab::Routing => self.routing(ui),
        });
    }

    fn takes(&mut self, ui: &mut Ui) {
        rail(ui, "takes", |ui| {
            card(ui, "Latency", 300., |ui| {
                ui.horizontal(|ui| {
                    ui.label("Compensation");
                    ui.add(
                        DragValue::new(&mut self.tools.compensation)
                            .range(0..=RATE as u64)
                            .speed(8.)
                            .suffix(" frames"),
                    )
                    .on_hover_text("Shifts new takes earlier by this many frames");
                    ui.label(text(
                        format!(
                            "{:.1} ms",
                            self.tools.compensation as f64 * 1000. / RATE as f64
                        ),
                        DIM,
                    ));
                });
                ui.label("To measure, record a click, then mark both transients:");
                let mark = self.tools.mark;
                ui.horizontal(|ui| {
                    if button(
                        ui,
                        "Mark reference",
                        "Mark the playhead at the reference transient",
                    ) {
                        self.tools.mark = Some(self.cursor);
                    }
                    if ui
                        .add_enabled(mark.is_some(), Button::new("Set from recorded"))
                        .on_hover_text("Place the playhead on the recorded transient, then click")
                        .clicked()
                    {
                        match mark.map(|m| self.cursor.checked_sub(m)) {
                            Some(Some(d)) if d <= RATE as u64 => {
                                self.tools.compensation = d;
                                self.message(format!("Compensation set to {d} frames"));
                            }
                            Some(Some(_)) => self.fail("Difference over one second • not applied"),
                            _ => self.fail("Recorded transient must be after the reference"),
                        }
                    }
                });
                if let Some(m) = mark {
                    ui.label(text(format!("Reference at {}", time(m)), TEXT));
                }
            });
            card(ui, "Punch", 330., |ui| {
                ui.checkbox(&mut self.tools.punching, "Punch in and out")
                    .on_hover_text("Trims the placed clip • the full WAV is kept");
                ui.add_enabled_ui(self.tools.punching, |ui| {
                    let cursor = self.cursor;
                    for (label, value) in [
                        ("In", &mut self.tools.punch.0),
                        ("Out", &mut self.tools.punch.1),
                    ] {
                        ui.horizontal(|ui| {
                            ui.add_sized([26., 22.], Label::new(label));
                            ui.add(DragValue::new(value).range(0..=MAX_FRAMES).speed(48.));
                            ui.label(text(time(*value), DIM).monospace());
                            if button(ui, "At playhead", "Use the playhead position") {
                                *value = cursor;
                            }
                        });
                    }
                    if self.tools.punching && self.tools.punch().is_none() {
                        ui.label(text("Out must be after In, or punch is ignored", RED));
                    }
                });
            });
            card(ui, "Monitoring", 210., |ui| {
                ui.checkbox(&mut self.tools.monitor, "Monitor input")
                    .on_hover_text("Software monitoring while recording • off by default");
                ui.label("Use headphones. Speakers will feed back.");
            });
            card(ui, "Recover", 210., |ui| {
                if button(
                    ui,
                    "Recover take…",
                    "Import a WAV from ~/Music/TrackCraft/Takes",
                ) {
                    let dir = home().join("Music/TrackCraft/Takes");
                    if dir.is_dir() {
                        self.dir = dir;
                    }
                    self.choose(FileAction::Import);
                }
                if button(
                    ui,
                    "Recover project…",
                    "Open a backup from ~/Music/TrackCraft/Recovery",
                ) {
                    let dir = home().join("Music/TrackCraft/Recovery");
                    if dir.is_dir() {
                        self.dir = dir;
                    }
                    self.choose(FileAction::Open);
                }
            });
        });
    }

    fn clip_editor(&mut self, ui: &mut Ui) {
        self.valid_selection();
        let Some((i, j)) = self.selected else {
            ui.label("Select a clip in the arrangement to edit it.");
            return;
        };
        let c = self.session.tracks[i].lane.clips[j].clone();
        ui.horizontal(|ui| {
            ui.label(
                text(
                    format!("{:02}  {}", i + 1, self.session.tracks[i].lane.name),
                    HI,
                )
                .size(14.),
            );
            ui.label(format!(
                "Clip {}  •  {} to {}",
                j + 1,
                time(c.start),
                time(c.end())
            ));
        });
        rail(ui, "clip", |ui| {
            card(ui, "Position", 236., |ui| self.clip_position(ui, i, j));
            card(ui, "Fades and splits", 250., |ui| {
                ui.horizontal(|ui| {
                    ui.label("Fade length");
                    ui.add(
                        DragValue::new(&mut self.tools.fade)
                            .range(1..=RATE as u64 * 10)
                            .speed(48.)
                            .suffix(" frames"),
                    );
                    ui.label(text(
                        format!("{:.0} ms", self.tools.fade as f64 * 1000. / RATE as f64),
                        DIM,
                    ));
                });
                let mut act = None;
                ui.horizontal(|ui| {
                    if button(ui, "Fade in", "Fade length from clip start") {
                        act = Some(("Fade in", self.tools.fade));
                    }
                    if button(ui, "Fade out", "Fade length before clip end") {
                        act = Some(("Fade out", self.tools.fade));
                    }
                    if button(
                        ui,
                        "Crossfade",
                        "Fade across the entire overlap with the next clip on this track",
                    ) {
                        act = Some(("Crossfade", self.tools.fade));
                    }
                });
                if button(ui, "Split all tracks", "Split every track at the playhead") {
                    act = Some(("Group split", self.cursor));
                }
                if let Some((name, frames)) = act {
                    self.clip_action(i, j, name, frames);
                }
            });
            // An action above may have changed the clip list.
            if self.selected != Some((i, j)) {
                return;
            }
            card(ui, "Stretch", 270., |ui| self.stretch(ui, i, j, &c));
            card(ui, "Comping", 230., |ui| {
                let mut group = self.session.tracks[i].lane.comp_group;
                ui.horizontal(|ui| {
                    ui.label("Comp group");
                    if group_value(ui, &mut group) {
                        let mut lane = self.session.tracks[i].lane.clone();
                        lane.comp_group = group;
                        self.change_lane(ui, i, lane);
                    }
                });
                if ui
                    .add_enabled(group > 0, Button::new("Use this clip"))
                    .on_hover_text("Silence the group's other tracks within this clip's span")
                    .on_disabled_hover_text("Give at least two takes the same group first")
                    .clicked()
                {
                    self.clip_action(i, j, "Comp", 0);
                }
            });
        });
    }
    fn clip_position(&mut self, ui: &mut Ui, i: usize, j: usize) {
        let Some(t) = self.session.tracks.get(i) else {
            return;
        };
        let mut clip = t.lane.clips[j].clone();
        let before = clip.clone();
        let media = match clip.reel {
            Some(_) => t.room(&clip),
            None => t.frames_of(&clip),
        };
        Grid::new("position").num_columns(3).show(ui, |ui| {
            let room = MAX_FRAMES - clip.len;
            position_row(ui, "Start", &mut clip.start, 0..=room);
            let longest = (media - clip.offset).min(MAX_FRAMES - clip.start);
            position_row(ui, "Length", &mut clip.len, 1..=longest);
            let latest = media - clip.len;
            position_row(ui, "Offset", &mut clip.offset, 0..=latest);
        });
        ui.label(text("In frames at 48 kHz", DIM));
        if clip != before && self.ready() {
            self.before_gesture(ui);
            self.session.tracks[i].lane.clips[j] = clip;
        }
    }
    fn stretch(&mut self, ui: &mut Ui, i: usize, j: usize, c: &session::Clip) {
        if self.tools.stretch == 0 {
            self.tools.stretch = c.len;
        }
        ui.horizontal(|ui| {
            ui.label("New length");
            ui.add(
                DragValue::new(&mut self.tools.stretch)
                    .range(1..=(MAX_FRAMES - c.start).max(1))
                    .speed(48.)
                    .suffix(" frames"),
            );
            ui.label(text(time(self.tools.stretch), DIM));
        });
        ui.horizontal(|ui| {
            if button(ui, "Clip length", "Start from the current length") {
                self.tools.stretch = c.len;
            }
            if button(ui, "Whole beats", "Round the target up to whole beats") {
                let s = &self.session;
                let beats = s.quarters(c.start, c.start + self.tools.stretch);
                // A length that rounds to a beat is one.
                let beats = (beats - 1e-3).ceil().max(1.);
                self.tools.stretch = s.stretch_of(c.start, beats).round() as u64;
            }
            if button(ui, "Stretch", "Keeps the pitch") {
                if !self.ready() {
                    return;
                }
                let mut s = self.session.clone();
                let target = self.tools.stretch;
                self.run_edit("Stretching clip…", move || {
                    s.edit(i, j, "Stretch", target)?;
                    Ok(Completed::Edited(s, "Clip stretched".into()))
                });
            }
        });
    }
    fn clip_action(&mut self, i: usize, j: usize, action: &str, frames: u64) {
        if self.pause() {
            self.message("Performance written • reselect a clip to edit");
            return;
        }
        let before = self.session.clone();
        match self.session.edit(i, j, action, frames) {
            Ok(()) => {
                self.commit(before);
                self.valid_selection();
                self.message(format!("{action} applied"));
            }
            Err(e) => {
                self.session = before;
                self.fail(e);
            }
        }
    }

    fn pattern(&mut self, ui: &mut Ui) {
        let size = ui.available_size();
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 14.;
            ui.allocate_ui_with_layout(vec2(276., size.y), Layout::top_down(Align::Min), |ui| {
                ui.set_width(276.);
                ScrollArea::vertical()
                    .id_salt("pattern-controls")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.x = 6.;
                        self.pattern_controls(ui);
                    });
            });
            ScrollArea::both()
                .id_salt("steps")
                .auto_shrink([false, false])
                .show(ui, |ui| self.steps(ui, size.y));
        });
    }

    fn pattern_controls(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.;
            for voice in [Voice::Sine, Voice::Triangle, Voice::Saw, Voice::Square] {
                if choice(
                    ui,
                    self.tools.voice == voice,
                    &format!("{voice:?}"),
                    "Oscillator waveform",
                ) {
                    self.tools.voice = voice;
                }
            }
        });
        param(ui, "Swing", &mut self.tools.swing, 0..=60, " %", false);
        param(ui, "Velocity", &mut self.tools.velocity, 1..=127, "", false);
        let notes = self.tools.notes();
        ui.horizontal(|ui| {
            ui.label("Octave");
            ui.add(
                DragValue::new(&mut self.tools.octave)
                    .range(-1..=9)
                    .speed(0.05),
            )
            .on_hover_text("View another octave • Ctrl+Up or Ctrl+Down transposes all notes");
            ui.label(format!(
                "{} note{}",
                notes.len(),
                if notes.len() == 1 { "" } else { "s" }
            ));
            if button(ui, "Clear", "Remove all notes across all octaves") {
                self.tools.grid = [[0; STEPS]; PITCHES];
            }
        });
        ui.add_space(2.);
        let synth = self
            .lane()
            .filter(|&i| !self.session.tracks[i].lane.notes.is_empty());
        let (voice, swing) = (self.tools.voice, self.tools.swing);
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!notes.is_empty(), primary("Add synth track"))
                .on_hover_text("Render this bar at the session tempo")
                .on_disabled_hover_text("Add notes to the grid first")
                .clicked()
            {
                self.pause();
                let bpm = self.session.bpm_at(self.cursor);
                if self.session.tracks.len() >= MAX_TRACKS {
                    self.fail("No room for another track");
                } else {
                    let notes = notes.clone();
                    self.run("Rendering pattern…", move || {
                        Ok(Completed::Imported(vec![session::synth(
                            bpm, notes, voice, swing,
                        )?]))
                    });
                }
            }
            if ui
                .add_enabled(
                    synth.is_some() && !notes.is_empty(),
                    Button::new("Apply to track"),
                )
                .on_hover_text(
                    "Re-render the selected synth track with this pattern. \
                     Length and clip placement stay as they are.",
                )
                .on_disabled_hover_text("Select a synth track and add notes")
                .clicked()
            {
                if let Some(i) = synth.filter(|_| self.ready()) {
                    let mut s = self.session.clone();
                    let notes = notes.clone();
                    self.run_edit("Rendering pattern…", move || {
                        s.revoice(i, notes, voice, swing)?;
                        Ok(Completed::Edited(s, "Pattern applied".into()))
                    });
                }
            }
        });
        if ui
            .add_enabled(synth.is_some(), Button::new("Load selected track"))
            .on_hover_text("Edit the notes, voice and swing of the selected synth track")
            .on_disabled_hover_text("Select a synth track")
            .clicked()
        {
            if let Some(i) = synth {
                let lane = self.session.tracks[i].lane.clone();
                self.tools.voice = lane.voice;
                self.tools.swing = lane.swing;
                self.load_notes(&lane.notes);
            }
        }
        self.midi_file(ui, &notes);
    }
    fn load_notes(&mut self, notes: &[(u8, u8, u8)]) {
        self.tools.load(notes);
        let low = self.tools.low();
        let visible = notes
            .iter()
            .filter(|n| (low..low + ROWS).contains(&n.1))
            .count();
        self.message(format!(
            "Loaded {} notes • {visible} visible in this octave",
            notes.len()
        ));
    }

    fn steps(&mut self, ui: &mut Ui, height: f32) {
        let velocity = self.tools.velocity;
        let low = self.tools.low() as usize;
        // Charcoal steps. Notes ahead of the cursor are red outlines, played
        // notes are filled red and the current step glows; velocity sets
        // width (played) or opacity (ahead).
        let label_w = 38.;
        let gap = 2.;
        let foot = 16.;
        let cell = ((ui.available_width() - label_w - gap * 16. - 10.) / 16.).clamp(20., 72.);
        let ch = ((height - foot - 2.) / ROWS as f32 - gap).clamp(13., 28.);
        let grid_w = label_w + 16. * (cell + gap);
        let (area, _) = ui.allocate_exact_size(
            vec2(grid_w, ROWS as f32 * (ch + gap) + foot),
            Sense::hover(),
        );
        let painter = ui.painter_at(area.expand(8.).intersect(ui.clip_rect()));
        let quarters = self.session.quarters(0, self.cursor);
        // Follows the real cursor, so scrubbing and pauses show progress too.
        let head = (quarters / 4. % 1. * STEPS as f64) as f32;
        let current = head.floor() as usize;
        for (n, row) in (0..ROWS as usize).rev().enumerate() {
            let y = area.top() + n as f32 * (ch + gap);
            let pitch = low + row;
            let name = NAMES[pitch % 12];
            let oct = (pitch / 12) as i16 - 1;
            let black = name.len() > 1;
            let used = self.tools.grid[pitch].iter().any(|&v| v > 0);
            painter.text(
                pos2(area.left(), y + ch / 2.),
                Align2::LEFT_CENTER,
                format!("{}{oct}", name),
                FontId::proportional(11.5),
                if used {
                    HI
                } else if black {
                    DIM
                } else {
                    TEXT
                },
            );
            for step in 0..STEPS {
                let v = self.tools.grid[pitch][step];
                let x = area.left() + label_w + step as f32 * (cell + gap);
                let rect = Rect::from_min_size(pos2(x, y), vec2(cell, ch));
                let id = ui.id().with(("step", pitch, step));
                let r = ui.interact(rect, id, Sense::click());
                let hovered = r.hovered();
                if r.clicked() {
                    self.tools.grid[pitch][step] = if v > 0 { 0 } else { velocity };
                }
                if r.secondary_clicked() {
                    self.tools.grid[pitch][step] = velocity;
                }
                let lit = current == step;
                let fill = if lit {
                    Color32::from_rgb(56, 56, 60)
                } else if step / 4 % 2 == 0 {
                    Color32::from_rgb(40, 40, 44)
                } else {
                    Color32::from_rgb(31, 31, 34)
                };
                painter.rect_filled(
                    rect,
                    1,
                    if black {
                        fill.gamma_multiply(0.8)
                    } else {
                        fill
                    },
                );
                if v > 0 {
                    let t = v as f32 / 127.;
                    let inner = rect.shrink2(vec2(2., 2.));
                    let sized = Rect::from_min_size(
                        inner.min,
                        vec2(inner.width() * (0.35 + 0.65 * t), inner.height()),
                    );
                    if lit {
                        for (grow, a) in [(4., 0.1), (2., 0.2)] {
                            painter.rect_filled(sized.expand(grow), 3, RED.gamma_multiply(a));
                        }
                        painter.rect_filled(sized, 1, Color32::from_rgb(255, 150, 138));
                    } else if (step as f32) < head.floor() {
                        painter.rect_filled(sized, 1, RED.gamma_multiply(0.72 + 0.28 * t));
                    } else {
                        painter.rect(
                            sized,
                            1,
                            RED.gamma_multiply(0.25),
                            Stroke::new(1.5, RED.gamma_multiply(0.5 + 0.5 * t)),
                            StrokeKind::Inside,
                        );
                    }
                }
                if hovered {
                    painter.rect_stroke(
                        rect,
                        1,
                        Stroke::new(1., Color32::from_gray(170)),
                        StrokeKind::Inside,
                    );
                    r.on_hover_text(if v > 0 {
                        format!(
                            "{}{oct}, step {}, velocity {v} • click to remove, right-click to set velocity",
                            name,
                            step + 1
                        )
                    } else {
                        format!("{}{oct}, step {} • click to add", name, step + 1)
                    });
                }
            }
        }
        // Beat numbers and the transport's position within the bar.
        let base = area.top() + ROWS as f32 * (ch + gap);
        for beat in 0..4 {
            let x = area.left() + label_w + (beat * 4) as f32 * (cell + gap);
            painter.text(
                pos2(x + 2., base),
                Align2::LEFT_TOP,
                format!("{}", beat + 1),
                FontId::proportional(11.5),
                TEXT,
            );
        }
        let x = area.left() + label_w + head * (cell + gap) - gap / 2.;
        painter.vline(
            x,
            area.top()..=base,
            Stroke::new(3., HI.gamma_multiply(0.14)),
        );
        painter.vline(x, area.top()..=base, Stroke::new(1., HI));
    }
    /// Compact MIDI file import/export for the step grid (standard MIDI
    /// type 0/1; first bar quantized to 16 steps).
    fn midi_file(&mut self, ui: &mut Ui, notes: &[(u8, u8, u8)]) {
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("MIDI");
            ui.add(
                TextEdit::singleline(&mut self.tools.midi_path)
                    .desired_width(210.)
                    .hint_text("/absolute/path/pattern.mid"),
            )
            .on_hover_text("Absolute path to a standard MIDI file (type 0/1, up to 1 MB)");
        });
        let path = PathBuf::from(self.tools.midi_path.trim());
        let valid = path.is_absolute();
        ui.horizontal(|ui| {
            if ui
                .add_enabled(valid, Button::new("Import MIDI"))
                .on_hover_text("Replace the grid with the first bar, quantized to 16 steps")
                .clicked()
            {
                match session::read_midi(&path) {
                    Ok(n) => self.load_notes(&n),
                    Err(e) => self.fail(e),
                }
            }
            if ui
                .add_enabled(valid && !notes.is_empty(), Button::new("Save MIDI"))
                .on_hover_text("Write this bar as a new MIDI file at the session tempo")
                .clicked()
            {
                if path.exists() {
                    self.fail(format!("{} already exists", path.display()));
                } else {
                    match session::write_midi(&path, self.session.bpm_at(self.cursor), notes) {
                        Ok(()) => self.message(format!("Saved {}", path.display())),
                        Err(e) => self.fail(e),
                    }
                }
            }
        });
    }

    fn routing(&mut self, ui: &mut Ui) {
        let mut bus = self.session.bus_gain as f64;
        ui.horizontal(|ui| {
            ui.label(text("Group bus", HI).size(14.));
            let mut changed = bar(ui, vec2(140., 20.), &mut bus, 0.0..=2.0, 0., 1.)
                .on_hover_text("Double-click for 0 dB")
                .changed();
            changed |= gain_value(ui, &mut bus, 2.).changed();
            if changed && self.ready() {
                self.before_gesture(ui);
                self.session.bus_gain = bus as f32;
            }
            ui.add_space(8.);
            ui.label("Grouped tracks sum here; ducked tracks dip when it is loud.");
        });
        let mut edit = None;
        let mut select = None;
        ScrollArea::both()
            .id_salt("routing")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                Grid::new("routes")
                    .num_columns(5)
                    .spacing(vec2(24., 5.))
                    .striped(true)
                    .show(ui, |ui| {
                        for title in ["Track", "Room send", "To group", "Duck", "Comp group"] {
                            ui.label(text(title, DIM));
                        }
                        ui.end_row();
                        let lane = self.lane();
                        for (i, t) in self.session.tracks.iter().enumerate() {
                            ui.push_id(i, |ui| {
                                let on = lane == Some(i);
                                if ui
                                    .add_sized(
                                        [170., 22.],
                                        Button::new(text(
                                            format!("{:02}  {}", i + 1, t.lane.name),
                                            if on { HI } else { TEXT },
                                        ))
                                        .truncate()
                                        .fill(if on { CELL } else { Color32::TRANSPARENT })
                                        .stroke(Stroke::NONE),
                                    )
                                    .clicked()
                                {
                                    select = Some(i);
                                }
                            });
                            let mut next = t.lane.clone();
                            ui.push_id((i, "send"), |ui| {
                                ui.horizontal(|ui| {
                                    bar(ui, vec2(110., 20.), &mut next.send, 0.0..=1.0, 0., 0.);
                                    ui.add(
                                        DragValue::new(&mut next.send)
                                            .range(0.0..=1.0)
                                            .speed(0.005)
                                            .fixed_decimals(2)
                                            .update_while_editing(false),
                                    );
                                });
                            });
                            ui.push_id((i, "bus"), |ui| {
                                ui.checkbox(&mut next.bus, "Group")
                                    .on_hover_text("Sum this track through the group bus");
                            });
                            ui.push_id((i, "duck"), |ui| {
                                ui.checkbox(&mut next.duck, "Duck")
                                    .on_hover_text("Sidechain this track from the group bus");
                            });
                            ui.push_id((i, "comp"), |ui| {
                                group_value(ui, &mut next.comp_group);
                            });
                            ui.end_row();
                            if next != t.lane {
                                edit = Some((i, next));
                            }
                        }
                    });
            });
        if let Some(i) = select {
            self.focus_lane(i);
        }
        if let Some((i, lane)) = edit {
            self.change_lane(ui, i, lane);
        }
    }
}

fn group_value(ui: &mut Ui, group: &mut u8) -> bool {
    ui.add(
        DragValue::new(group)
            .range(0..=16)
            .speed(0.05)
            .update_while_editing(false)
            .custom_formatter(|v, _| {
                if v < 0.5 {
                    "Off".into()
                } else {
                    format!("{v:.0}")
                }
            }),
    )
    .on_hover_text("Comping silences only other tracks in the same group. 0 is off.")
    .changed()
}
fn position_row(ui: &mut Ui, label: &str, v: &mut u64, range: std::ops::RangeInclusive<u64>) {
    ui.label(label);
    ui.add(
        DragValue::new(v)
            .range(range)
            .speed(48.)
            .update_while_editing(false),
    );
    ui.label(text(time(*v), DIM).monospace());
    ui.end_row();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grid_keeps_hidden_octaves_across_edits_and_midi_export() -> Result<()> {
        let mut tools = Tools::default();
        let mut notes = vec![(0, 0, 120), (4, 60, 85), (4, 79, 114), (15, 127, 75)];
        tools.load(&notes);
        tools.octave = 9;
        assert_eq!(tools.low() + ROWS - 1, 127);
        tools.grid[127][15] = 111;
        notes[3].2 = 111;
        tools.octave = -1;
        assert_eq!(tools.low(), 0);
        assert!(!tools.transpose(true));
        assert!(!tools.transpose(false));
        assert_eq!(tools.notes(), notes);
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("octaves.mid");
        session::write_midi(&path, 120, &tools.notes())?;
        assert_eq!(session::read_midi(&path)?, notes);
        tools.load(&notes[1..3]);
        assert!(tools.transpose(false));
        assert_eq!(tools.notes(), vec![(4, 48, 85), (4, 67, 114)]);
        assert!(tools.transpose(true));
        assert_eq!(tools.notes(), &notes[1..3]);
        Ok(())
    }
}
