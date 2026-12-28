// SPDX-License-Identifier: GPL-3.0-or-later
use crate::{
    audio::{self, Playback},
    bridge::{Action, Action::*, Hit, Tab, View},
    session::{self, Device, Fx, Session, Voice, MAX_FRAMES, RATE},
};
use anyhow::{ensure, Context, Result};
use std::{
    path::{Path, PathBuf},
    thread::JoinHandle,
    time::{Instant, SystemTime, UNIX_EPOCH},
};
#[path = "studio/arrange.rs"]
pub mod arrange;
#[path = "studio/browser.rs"]
pub mod browser;
#[path = "studio/clip.rs"]
pub mod clip;
#[path = "studio/commands.rs"]
pub mod commands;
#[path = "studio/control.rs"]
mod control;
#[path = "studio/controls.rs"]
pub mod controls;
#[path = "studio/displays.rs"]
pub mod displays;
#[cfg(test)]
#[path = "studio/draw_tests.rs"]
mod draw_tests;
#[path = "studio/edit.rs"]
mod edit;
#[path = "studio/elastic.rs"]
mod elastic;
#[path = "studio/engine.rs"]
mod engine;
#[path = "studio/entry.rs"]
pub mod entry;
#[path = "studio/envelope.rs"]
pub mod envelope;
#[path = "studio/help.rs"]
pub mod help;
#[path = "studio/history.rs"]
mod history;
#[path = "studio/hosted.rs"]
mod hosted;
#[path = "studio/inspector.rs"]
pub mod inspector;
#[path = "studio/interchange.rs"]
mod interchange;
#[path = "studio/keymap.rs"]
pub mod keymap;
#[path = "studio/launch.rs"]
pub mod launch;
#[cfg(test)]
#[path = "studio/launch_tests.rs"]
pub mod launch_tests;
#[path = "studio/layout.rs"]
pub mod layout;
#[path = "studio/library.rs"]
mod library;
#[path = "studio/lists.rs"]
pub mod lists;
#[path = "studio/looper.rs"]
mod looper;
#[path = "studio/manners.rs"]
mod manners;
#[path = "studio/mastering.rs"]
mod mastering;
#[path = "studio/midi.rs"]
mod midi;
#[path = "studio/mix.rs"]
mod mix;
#[path = "studio/mixer.rs"]
pub mod mixer;
#[path = "studio/modular.rs"]
mod modular;
#[path = "studio/modulation.rs"]
pub mod modulation;
#[path = "studio/nest.rs"]
pub mod nest;
#[cfg(test)]
#[path = "studio/pages_tests.rs"]
mod pages_tests;
#[path = "studio/palette.rs"]
pub mod palette;
#[path = "studio/panels.rs"]
mod panels;
#[path = "studio/patch.rs"]
pub mod patch;
#[path = "studio/piano.rs"]
pub mod piano;
#[path = "studio/projects.rs"]
pub mod projects;
#[path = "studio/record.rs"]
mod record;
#[path = "studio/recovery.rs"]
mod recovery;
#[path = "studio/roll.rs"]
pub mod roll;
#[path = "studio/routing.rs"]
mod routing;
#[path = "studio/saving.rs"]
mod saving;
#[path = "studio/settings.rs"]
pub mod settings;
#[cfg(test)]
#[path = "studio/shell_tests.rs"]
pub mod shell_tests;
#[path = "studio/sound.rs"]
mod sound;
#[path = "studio/sync.rs"]
mod sync;
#[path = "studio/takes.rs"]
pub mod takes;
#[path = "studio/timeline.rs"]
mod timeline;
#[path = "studio/tracks.rs"]
mod tracks;
#[path = "studio/windows.rs"]
pub mod windows;
#[path = "studio/wires.rs"]
mod wires;
pub use midi::{
    instrument::{sampler, Page as InstrumentPage, Shown},
    notefx::Change,
    notefx::NoteDevice,
};
use panels::*;
use roll::Part;
pub use sound::device;
fn midi_path(p: &Path) -> bool {
    p.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("mid") || e.eq_ignore_ascii_case("midi"))
}

fn rack(i: usize) -> Vec<Device> {
    let mut filter = Device::new(Fx::Filter);
    filter.amount = [1850., 8400., 860., 4200., 16500., 2900.][i % 6];
    let mut drive = Device::new(Fx::Drive);
    drive.amount = 3.5;
    drive.enabled = i == 0 || i == 2;
    let mut delay = Device::new(Fx::Delay);
    delay.enabled = matches!(i, 0 | 3 | 5);
    delay.mix = 18.;
    vec![filter, drive, delay]
}
fn demo() -> Result<Session> {
    let mut s = Session::demo()?;
    let arp = vec![
        (0, 60, 104),
        (2, 67, 78),
        (3, 63, 85),
        (5, 70, 91),
        (6, 67, 74),
        (8, 63, 98),
        (10, 67, 82),
        (11, 65, 92),
        (13, 63, 78),
        (15, 62, 85),
    ];
    let bells = vec![
        (0, 67, 72),
        (4, 65, 60),
        (7, 70, 84),
        (10, 67, 66),
        (14, 63, 77),
    ];
    s.tracks
        .insert(0, session::synth(120, arp, Voice::Saw, 12)?);
    s.tracks
        .push(session::synth(120, bells, Voice::Triangle, 22)?);
    s.master = 0.57;
    let bar = RATE as u64 * 2;
    for (i, t) in s.tracks.iter_mut().enumerate() {
        let l = &mut t.lane;
        l.name = [
            "Prism Arp",
            "Deep Kick",
            "Sub Bass",
            "Glass Chords",
            "Closed Hats",
            "Bell Echo",
        ][i]
            .into();
        l.volume = [0.58, 0.8, 0.69, 0.52, 0.66, 0.57][i];
        l.pan = [-0.09, 0., 0., 0.16, 0.24, -0.27][i];
        l.chain = rack(i);
        let source = l.clips[0].clone();
        l.clips.clear();
        for b in 0..8 {
            if matches!(
                (i, b),
                (0, 6) | (1, 0) | (2, 0 | 1) | (3, 3) | (4, 0 | 1 | 4) | (5, 0 | 1 | 2 | 5 | 6)
            ) {
                continue;
            }
            let mut c = source.clone();
            c.start = b * bar;
            c.offset = c.start % t.media.frames;
            c.len = bar;
            l.clips.push(c);
        }
    }
    Ok(s)
}
#[derive(Clone)]
struct Revision {
    session: Session,
    track: usize,
    clip: usize,
    id: u64,
}
struct Drag {
    hit: Hit,
    x: f32,
    y: f32,
    base: Revision,
    changed: bool,
}
type OutputJob = JoinHandle<Result<saving::Written>>;

struct Bounce {
    id: u64,
    track: usize,
    worker: JoinHandle<Result<session::Track>>,
}
/// The project on show, with everything that edits it. `projects.rs` keeps the
/// other open ones and moves what they share. Each file in `studio/` holds one
/// part of it, and most of the fields below belong to one of those files.
pub struct Studio {
    /// Tells open projects apart.
    key: u64,
    /// File this project was opened from or saved to last.
    file: Option<PathBuf>,
    keep: saving::Keeping,
    prefs: settings::Prefs,
    playing: piano::Piano,
    manners: manners::Manners,
    shelf: projects::Shelf,
    windows: windows::Windows,
    layout: layout::Layout,
    arrange: arrange::Arrange,
    inspector: inspector::Inspector,
    mixer: mixer::Mixer,
    /// Words for the next undo step, where comparing would say less.
    saying: Option<String>,
    /// The window waits for open projects to be saved or let go.
    closing: bool,
    /// This tab closes once it is saved.
    leaving: bool,
    done: bool,
    desk: commands::Desk,
    control: control::Control,
    engine: engine::Engine,
    wires: wires::Wires,
    bounce: Option<Bounce>,
    envelope: envelope::Editor,
    panel: Panel,
    tape: record::Tape,
    midi: midi::MidiState,
    timeline: timeline::Settings,
    sync: sync::Sync,
    sound: sound::Editor,
    hosted: hosted::Rack,
    viewer: device::Viewer,
    library: library::Library,
    pub(crate) browser: browser::Browser,
    routing: routing::Editor,
    routes: bool,
    nest: nest::Nest,
    modular: modular::Editor,
    patch: patch::Canvas,
    sway: modulation::Rig,
    mastering: mastering::Editor,
    elastic: elastic::Editor,
    exchange: interchange::Exchange,
    mix: mix::MixState,
    live: launch::Live,
    wave: clip::Wave,
    now: Revision,
    serial: u64,
    saved: u64,
    undo: history::History,
    redo: history::History,
    title: String,
    pub status: String,
    tab: Tab,
    looping: bool,
    snap: bool,
    start: u64,
    span: u64,
    first: usize,
    cursor: u64,
    play: Option<Playback>,
    drag: Option<Drag>,
    pub hover: Option<Action>,
    pub hits: Vec<Hit>,
    peaks: Vec<f32>,
    master_peak: f32,
    meter_time: Instant,
    job: Option<OutputJob>,
}
impl Studio {
    pub fn new(path: Option<&Path>) -> Result<Self> {
        let (session, title) = if let Some(p) = path {
            let name = p
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            if midi_path(p) {
                let mut app = Self::from_session(Session::default(), name);
                app.midi_drop(p)?;
                return Ok(app);
            }
            if p.extension().is_some_and(|s| s.eq_ignore_ascii_case("tcs")) {
                let title = projects::unstamped(&name).to_string();
                let disk = session::saving::Stamp::of(p);
                let mut app = Self::from_session(Session::open(p)?, title);
                app.file = Some(std::fs::canonicalize(p)?);
                app.keep.disk = disk;
                return Ok(app);
            } else if session::interchange::is_project(p) {
                // It has no file of its own yet.
                let read = session::interchange::open(p, &Default::default())?;
                let mut app = Self::from_session(read.session, read.title.clone());
                app.saved = u64::MAX;
                app.status = format!("Opened {}", read.title);
                app.exchange_note(read.title, read.report, true);
                return Ok(app);
            } else {
                let mut t = session::import(p)?;
                t.lane.chain = rack(0);
                for d in &mut t.lane.chain {
                    d.enabled = false
                }
                (
                    Session {
                        tracks: vec![t],
                        ..Default::default()
                    },
                    name,
                )
            }
        } else {
            (demo()?, "After Hours".into())
        };
        Ok(Self::from_session(session, title))
    }
    fn from_session(session: Session, title: String) -> Self {
        let span = session.end().max(1);
        let span = if session.tracks.is_empty() {
            RATE as u64 * 16
        } else {
            span
        };
        let count = session.tracks.len();
        let mut a = Self {
            key: projects::new_key(),
            file: None,
            keep: Default::default(),
            prefs: Default::default(),
            playing: Default::default(),
            manners: Default::default(),
            shelf: Default::default(),
            windows: Default::default(),
            layout: Default::default(),
            arrange: Default::default(),
            inspector: Default::default(),
            mixer: Default::default(),
            saying: None,
            closing: false,
            leaving: false,
            done: false,
            desk: Default::default(),
            control: Default::default(),
            engine: Default::default(),
            wires: Default::default(),
            envelope: Default::default(),
            panel: Panel::default(),
            tape: Default::default(),
            midi: Default::default(),
            timeline: Default::default(),
            sync: Default::default(),
            sound: Default::default(),
            hosted: Default::default(),
            viewer: Default::default(),
            library: Default::default(),
            browser: Default::default(),
            routing: Default::default(),
            routes: false,
            nest: Default::default(),
            modular: Default::default(),
            patch: Default::default(),
            sway: Default::default(),
            mastering: Default::default(),
            elastic: Default::default(),
            exchange: Default::default(),
            mix: Default::default(),
            live: Default::default(),
            wave: Default::default(),
            now: Revision {
                session,
                track: 0,
                clip: 0,
                id: 0,
            },
            title,
            serial: 0,
            saved: 0,
            undo: Default::default(),
            redo: Default::default(),
            tab: Tab::Devices,
            looping: true,
            snap: true,
            status: "Space to play   •   Drag clip edges to trim   •   Drop audio to add a track"
                .into(),
            first: 0,
            cursor: 0,
            start: 0,
            span,
            play: None,
            drag: None,
            hover: None,
            hits: vec![],
            peaks: vec![0.; count],
            master_peak: 0.,
            meter_time: Instant::now(),
            bounce: None,
            job: None,
        };
        a.arrange_refresh();
        a
    }
    pub fn view(&self) -> View<'_> {
        View {
            studio: self,
            desk: &self.desk,
            arrange: &self.arrange,
            inspector: &self.inspector,
            mixer: &self.mixer,
            layout: &self.layout,
            look: self.look(),
            piano: &self.playing,
            settings: &self.prefs.set,
            tabs: self.tabs(),
            devices: [&self.panel.io.output, &self.panel.io.input].map(|d| d.as_deref()),
            sheet: self.sheet(),
            live: &self.live,
            auto: self.curve_page(),
            device: &self.viewer,
            patch: &self.patch,
            roll: &self.midi.roll,
            wave: &self.wave,
            instrument: self.inst(),
            load: self.load_shown(),
            note: self.note_device(),
            recording: self.recording() || self.midi_recording() || self.live.taping(),
            input_peak: self.panel.peak,
            dock_height: self.dock_want(),
            pages: PAGES,
            tools: &self.panel.tools,
            results: self.results(),
            focus: self.panel.focus,
            session: &self.now.session,
            title: &self.title,
            status: &self.status,
            selected: self.now.track,
            clip: self.now.clip,
            tab: self.tab,
            playing: self.play.is_some(),
            looping: self.looping,
            snap: self.snap,
            dirty: self.dirty(),
            can_undo: !self.undo.is_empty(),
            can_redo: !self.redo.is_empty(),
            cursor: self.cursor,
            start: self.start,
            span: self.span,
            first: self.first,
            peaks: &self.peaks,
            master_peak: self.master_peak,
            hover: self.hover,
            active: self.drag.as_ref().map(|d| d.hit.action),
        }
    }
    pub fn dirty(&self) -> bool {
        self.now.id != self.saved
    }
    pub fn busy(&self) -> bool {
        self.bounce.is_some()
            || self.mastering_busy()
            || self.exchange_writing()
            || self.writes()
            || self.panel.recovery.is_some()
            || self.mix.pending.is_some()
    }
    pub fn animating(&self) -> bool {
        self.bounce.is_some()
            || self.mastering_busy()
            || self.exchange_pending()
            || self.library_pending()
            || self.browser.active()
            || self.midi_active()
            || self.roll_active()
            || self.wave_active()
            || self.patch_settles()
            || self.recording()
            || self.tape.is_open()
            || self.arrange_active()
            || self.mixer_active()
            || self.hosted.active()
            || self.wires_active()
            || self.play.is_some()
            || self.help_moves()
            || self.master_peak > 0.001
            || self.peaks.iter().any(|v| *v > 0.001)
    }
    pub fn tick(&mut self) -> Result<()> {
        session::expression::restock();
        self.panel_tick()?;
        self.tree_tick();
        if self.bounce.as_ref().is_some_and(|b| b.worker.is_finished())
            && self.drag.is_none()
            && !self.recording()
            && !self.midi_recording()
            && !self.live.running
        {
            let b = self.bounce.take().unwrap();
            let audio = b
                .worker
                .join()
                .map_err(|_| anyhow::anyhow!("Bounce worker stopped"))??;
            ensure!(
                b.id == self.now.id,
                "Arrangement changed during bounce. Bounce again to print the latest version"
            );
            let base = self.now.clone();
            let src = &mut self.now.session.tracks[b.track].lane;
            src.mute = true;
            src.solo = false;
            src.routing.id = 0;
            self.now.track = b.track + 1;
            self.now.clip = 0;
            self.now.session.tracks.insert(self.now.track, audio);
            self.commit(base);
            self.rebuild()?;
            self.status = "Bounced to audio   •   Original muted   •   Ctrl+Z to undo".into();
        }
        self.mix_tick()?;
        self.hosted_tick();
        self.engine_tick();
        self.wires_tick()?;
        self.save_tick()?;
        self.library_tick()?;
        self.browser_tick()?;
        self.exchange_tick()?;
        self.projects_tick()?;
        self.mastering_tick()?;
        let decay = (-5.0 * self.meter_time.elapsed().as_secs_f32()).exp();
        self.meter_time = Instant::now();
        for (i, m) in self.peaks.iter_mut().enumerate() {
            *m = (*m * decay).max(self.play.as_ref().map_or(0., |p| p.track_peak(i)))
        }
        self.master_peak *= decay;
        if let Some(p) = &self.play {
            let seeking = |d: &Drag| matches!(d.hit.action, Seek | Roll(Part::Ruler));
            if !self.drag.as_ref().is_some_and(seeking) {
                self.cursor = p.position();
            }
            self.live.listen(p);
            let (peak, under) = p.meter();
            self.master_peak = self.master_peak.max(peak);
            if under > 0 && self.status.starts_with("Playing") {
                self.status = format!("Playing   •   {under} buffer underruns")
            }
            if p.done() && !self.recording() {
                self.pause()?;
                self.cursor = 0;
                self.status = "Stopped".into();
            }
            self.follow_playhead();
        }
        self.mixer_tick(decay);
        self.arrange_tick();
        self.write_tick();
        self.device_tick();
        self.sway_tick();
        self.grid_drift();
        self.patch_tick();
        self.sync_tick()?;
        self.tape_tick()?;
        self.take_tick()?;
        self.wave_tick()?;
        self.roll_tick();
        self.piano_tick();
        self.windows_tick();
        self.help_tick();
        self.midi_tick()
    }
    fn pause(&mut self) -> Result<()> {
        self.finish_write();
        self.sync.stop();
        self.control.external.stop();
        self.dub_end();
        if let Some(mut p) = self.play.take() {
            let clock = p.clock();
            let result = p.stop();
            self.cursor = p.position();
            self.live.listen(&p);
            let take = self.take_stop(p.performed(), &clock);
            self.finish_launch(p.performed(), p.lap().is_some())?;
            take?;
            result?;
        }
        Ok(())
    }
    fn start_playing(&mut self) -> Result<()> {
        self.start_with(None)
    }
    fn start_with(&mut self, opening: audio::performance::Opening) -> Result<()> {
        self.midi.idle_cue = None;
        self.midi.roll.follow = true;
        self.now.session.cycle = self.arrange.cycle.or(self.wave_cycle());
        if self.cursor >= self.now.session.end() {
            self.cursor = 0
        }
        self.play = Some(self.open_output(opening)?);
        self.sync.play(self.play.as_ref().unwrap().clock());
        self.control_play();
        self.live.base = Some(self.now.session.clone());
        self.sway_hold();
        self.status = "Playing   •   Space to pause".into();
        Ok(())
    }
    fn rebuild(&mut self) -> Result<()> {
        if !self.live.running {
            // A performance keeps the loop that it began with.
            self.now.session.cycle = self.arrange.cycle.or(self.wave_cycle());
        }
        if self.settled() {
            return Ok(());
        }
        if self.recording() {
            return self.tape_rebuild();
        }
        if self.sway_sync() {
            return Ok(());
        }
        self.patch_sync()?;
        // Plug-ins get their settings in any case.
        let hosted = self.hosted_follow();
        let whole = self.arrange.lanes_of.alone.is_none();
        if whole && (hosted || self.live_sync()? || self.sound_sync()) {
            return Ok(());
        }
        if let Some(p) = &self.play {
            let alone = self.lanes_heard()?;
            if p.replace_graph(alone.as_ref().unwrap_or(&self.now.session), self.looping)? {
                self.live.base = Some(self.now.session.clone());
                self.hold_on();
                return Ok(());
            }
        }
        if self.now.session.tracks.is_empty() {
            self.pause()?;
            self.cursor = 0;
            return Ok(());
        }
        if self.play.is_some() {
            self.pause()?;
            self.start_playing()?
        }
        Ok(())
    }
    fn update_mix(&self) {
        if let Some(p) = &self.play {
            p.update(&self.now.session)
        }
    }
    fn tidy(&mut self) {
        let s = &self.now.session;
        self.peaks.resize(s.tracks.len(), 0.);
        self.cursor = self.cursor.min(s.end());
        self.start = self.start.min(s.end().saturating_sub(self.span));
        self.grid_tidy();
        self.lanes_tidy();
        self.arrange_refresh();
    }
    fn commit(&mut self, base: Revision) {
        let base = self.trial_base(base);
        if !self.absorb(&base) {
            self.commit_step(base);
        }
    }
    fn commit_step(&mut self, base: Revision) {
        let label = self.saying.take();
        let label = label.unwrap_or_else(|| history::describe(&base.session, &self.now.session));
        let more = base.session.tracks.len() != self.now.session.tracks.len();
        if more {
            // Whatever was added inside a folder belongs to it.
            self.now.session.settle_folders();
        }
        self.now.session.settle_plugins();
        self.arrange_follow(&base.session);
        self.undo.push(base, label);
        self.redo.clear();
        self.serial += 1;
        self.now.id = self.serial;
        self.tidy();
        if more {
            self.reveal_row(session::folders::Row::Track(self.now.track));
        }
    }
    /// Keys go to the panel below the arrangement.
    fn focus_panel(&mut self) {
        self.arrange.focus = false;
        self.inspector.focus = false;
    }
    /// The selected clip is the only one of its track.
    fn last_clip(&self) -> bool {
        let t = self.now.session.tracks.get(self.now.track);
        t.is_some_and(|t| t.lane.clips.len() == 1)
    }
    pub fn hit(&self, x: f32, y: f32) -> Option<Hit> {
        self.hits
            .iter()
            .rev()
            .find(|h| x >= h.x && x < h.x + h.w && y >= h.y && y < h.y + h.h)
            .copied()
    }
    fn grid(&self, frames: f64) -> u64 {
        let x = frames.clamp(0., MAX_FRAMES as f64);
        if !self.snap {
            return x.round() as u64;
        }
        let segment = self.now.session.section(x as u64);
        let step = RATE as f64 * 15. / segment.bpm as f64;
        let grid =
            segment.frame + (((x - segment.frame as f64) / step).round() * step).round() as u64;
        grid.min(segment.end).min(MAX_FRAMES)
    }
    fn ruler(&self) -> Option<Hit> {
        self.hits.iter().find(|h| h.action == Seek).copied()
    }
    fn at(&self, x: f32) -> u64 {
        let Some(h) = self.ruler() else {
            return self.cursor;
        };
        self.grid(self.start as f64 + ((x - h.x) / h.w).clamp(0., 1.) as f64 * self.span as f64)
            .min(self.now.session.end())
    }
    pub fn press(&mut self, x: f32, y: f32) -> Result<()> {
        self.release()?;
        if let Some(hit) = self.hit(x, y) {
            if let Overlay(_) | Action::Command(_) = hit.action {
                return self.action(hit.action);
            }
            if let Action::Window(part) = hit.action {
                return self.window_part(part, y);
            }
            if let Action::Help(part) = hit.action {
                return self.help_press(part, x);
            }
            if let Action::Library(part) = hit.action {
                return self.browser_press(part, hit, x, y);
            }
            self.browser.keys = false;
            if let Action::Piano(part) = hit.action {
                return self.piano_press(part, x, y);
            }
            if hit.action == Action::Patch(patch::Part::Canvas) {
                self.patch_point(x, y);
            }
            // Ctrl makes small steps on the instrument pages. Alt does it there.
            let mods = self.midi.roll.mods;
            if let (Volume(i) | Pan(i), true) = (hit.action, mods.ctrl || mods.shift) {
                // Beside the name of a track these keys select several.
                let name = |h: &Hit| {
                    let across = h.x <= hit.x && hit.x + hit.w <= h.x + h.w;
                    h.action == Select(i) && across && h.y <= y && y < h.y + h.h
                };
                if !mods.alt && !self.capturing() && self.hits.iter().any(name) {
                    return self.head_press(session::folders::Row::Track(i), x, y);
                }
            }
            use controls::Sheet;
            let fine = [Sheet::Instrument, Sheet::Container, Sheet::Modulators];
            let steps = self.sway.assign || self.sheet().is_some_and(|s| fine.contains(&s));
            let wanted = mods.alt || mods.ctrl && !steps;
            if let (true, Some((owner, p))) = (wanted, self.parameter(hit.action)) {
                return self.automate(owner, p);
            }
            if let Sway(part) = hit.action {
                return self.sway_press(part, hit, x, y);
            }
            if self.sway_take(hit, x, y)? {
                return Ok(());
            }
            // A knob may be turned while its moves are written to a curve.
            let hand = self.armed() && self.parameter(hit.action).is_some();
            ensure!(
                !self.live.running
                    || hand
                    || !matches!(
                        hit.action,
                        Clip(..)
                            | Left(..)
                            | Right(..)
                            | FadeIn(..)
                            | FadeOut(..)
                            | Wave(_)
                            | Amount(_)
                            | Mix(_)
                            | Feedback(_)
                            | Seek
                            | Roll(_)
                    ),
                "Stop the performance before editing"
            );
            if let Grid(part) = hit.action {
                self.focus_panel();
                return self.grid_press(part, x, y);
            }
            if let Device(part) = hit.action {
                self.focus_panel();
                return self.device_press(part, x, y);
            }
            if let Action::Nest(part) = hit.action {
                self.focus_panel();
                return self.nest_press(part, hit, x, y);
            }
            if let Action::Sampler(part) = hit.action {
                self.focus_panel();
                return self.more_press(part, x, y);
            }
            if let Action::Patch(part) = hit.action {
                self.focus_panel();
                return self.patch_press(part, x, y);
            }
            if let (Volume(_) | Pan(_) | Mute(_) | Solo(_), Some(n)) =
                (hit.action, self.strip_under(x, y))
            {
                self.mixer_touch(n, hit.action)?;
            }
            match hit.action {
                Solo(i) if mods.shift => return self.solo_only(Some(i), None),
                Clip(i, j) if self.clip_twice(i, j)? => return Ok(()),
                Select(i) if self.track_twice(i)? => return Ok(()),
                Action::Project(part) => return self.tab_press(part, x),
                Action::Inspect(part) => return self.inspect_press(part, x, y),
                Strip(part) => return self.mixer_press(part, hit, x, y),
                Action::Arrange(part) => {
                    self.inspector.focus = false;
                    return self.arrange_press(part, x, y);
                }
                Select(i) if !self.capturing() => {
                    self.inspector.focus = false;
                    return self.head_press(session::folders::Row::Track(i), x, y);
                }
                Clip(..) | Left(..) | Right(..) if self.midi.roll.mods.alt => {
                    // Marks time over clips as well as beside them.
                    self.inspector.focus = false;
                    return self.arrange_press(arrange::Part::Field, x, y);
                }
                Clip(..) | Left(..) | Right(..) | FadeIn(..) | FadeOut(..) => {
                    self.inspector.focus = false
                }
                Resize | Seek | Volume(_) | Pan(_) | Mute(_) | Solo(_) | Master | ToggleFx(_) => {}
                Play | Stop | Loop | Record | Save | Export | Undo | Redo | Snap => {}
                Split | Duplicate | Delete | Fit | ZoomIn | ZoomOut | Previous | Next => {}
                ScrollUp | ScrollDown => {}
                _ => self.focus_panel(),
            }
            if hit.action == Resize {
                self.panel.resize = Some((y, self.panel.effective));
                return Ok(());
            }
            if (self.recording() || self.midi_recording())
                && !matches!(hit.action, Record | Play | Stop | Tab(_) | Tool(_))
            {
                anyhow::bail!("Stop recording first");
            }
            // SDL can batch a click with undo, deletion or track selection.
            // Never use indices from a previous frame after its target is gone.
            let tracks = &self.now.session.tracks;
            match hit.action {
                Left(i, j) | Right(i, j) | Clip(i, j) | FadeIn(i, j) | FadeOut(i, j)
                    if tracks.get(i).is_none_or(|t| j >= t.lane.clips.len()) =>
                {
                    return Ok(())
                }
                Volume(i) | Pan(i) | Select(i) | Mute(i) | Solo(i) if i >= tracks.len() => {
                    return Ok(())
                }
                ToggleFx(i) | Amount(i) | Mix(i) | Feedback(i)
                    if tracks
                        .get(self.now.track)
                        .is_none_or(|t| i >= t.lane.chain.len()) =>
                {
                    return Ok(())
                }
                _ => {}
            }
            match hit.action {
                Clip(i, j) | Left(i, j) | Right(i, j) | FadeIn(i, j) | FadeOut(i, j) => {
                    if !self.arrange_press_clip(hit.action, i, j) {
                        return Ok(());
                    }
                    if matches!(hit.action, Clip(..)) {
                        self.arrange_hold(hit.action, x, y);
                    }
                }
                Curve => return self.curve_press(hit, x, y, false),
                Roll(part) => return self.roll_press(part, hit, x, y),
                Wave(part) => return self.wave_press(part, hit, x, y),
                Seek => {
                    self.finish_write();
                    self.cursor = self.at(x);
                }
                Volume(_) | Pan(_) | Master | Amount(_) | Feedback(_) | Mix(_) => {
                    self.seed(hit.action)
                }
                a => return self.action(a),
            }
            self.drag = Some(Drag {
                hit,
                x,
                y,
                base: self.now.clone(),
                changed: false,
            });
        }
        Ok(())
    }
    pub fn motion(&mut self, x: f32, y: f32) {
        if let Some((from, base)) = self.panel.resize {
            self.panel.dock = (base + from - y).clamp(216., self.panel.limit);
            return;
        }
        if self.help_motion(x)
            || self.browser_motion(x, y)
            || self.piano_motion(x, y)
            || self.sway_motion(x, y)
            || self.grid_motion(x, y)
            || self.device_motion(x, y)
            || self.more_motion(x, y)
            || self.nest_motion(x, y)
            || self.tab_motion(x, y)
            || self.inspect_motion(x, y)
            || self.mixer_motion(x, y)
            || self.arrange_motion(x, y)
        {
            return;
        }
        match self.patch_motion(x, y) {
            Ok(true) => return,
            Ok(false) => {}
            Err(e) => self.status = format!("{e:#}"),
        }
        self.hover = self.hit(x, y).map(|h| h.action);
        let Some(d) = &self.drag else {
            self.roll_hover(x, y);
            self.wave_hover(x);
            return;
        };
        if matches!(d.hit.action, Roll(_)) {
            self.roll_motion(x, y);
            return;
        }
        if matches!(d.hit.action, Wave(_)) {
            self.wave_motion(x, y);
            return;
        }
        let dx = x - d.x;
        let dy = d.y - y;
        if !d.changed && dx.abs().max(dy.abs()) < 2. {
            return;
        }
        let a = d.hit.action;
        if a == Curve {
            self.curve_motion(x, y);
            return;
        }
        if matches!(a, Clip(..)) {
            self.arrange_drag(x, y);
            return;
        }
        let k = self.now.track;
        let dt = dx as f64 * self.span as f64 / self.ruler().map_or(1., |h| h.w.max(1.)) as f64;
        let travel = if d.hit.h > 130. && matches!(a, Volume(_) | Master) {
            d.hit.h - 24.
        } else {
            155.
        };
        let delta = (dy / travel) as f64;
        let base = &d.base.session;
        match a {
            Seek => self.cursor = self.at(x),
            Left(i, j) | Right(i, j) => {
                let t = &base.tracks[i];
                let c = &t.lane.clips[j];
                let mut out = c.clone();
                let (min, max) = c.elastic_bounds().unwrap_or((0, t.source_frames()));
                match a {
                    Left(..) => {
                        let start = self
                            .grid(c.start as f64 + dt)
                            .clamp(c.start.saturating_sub(c.offset - min), c.end() - 1);
                        out.offset = c.offset + start - c.start;
                        out.len = c.end() - start;
                        out.start = start;
                    }
                    _ => {
                        out.len = self
                            .grid(c.end() as f64 + dt)
                            .saturating_sub(c.start)
                            .clamp(
                                1,
                                (max.saturating_sub(c.offset).max(1)).min(MAX_FRAMES - c.start),
                            )
                    }
                }
                self.now.session.tracks[i].lane.clips[j] = out;
            }
            FadeIn(i, j) | FadeOut(i, j) => {
                let c = &base.tracks[i].lane.clips[j];
                let least = dt / dx as f64 * 6.;
                let least = if least.is_finite() { least } else { 0. };
                let fade = self.dragged_fade(c, matches!(a, FadeIn(..)), dt, least);
                self.now.session.tracks[i].lane.clips[j] = fade;
            }
            Volume(i) => {
                self.now.session.tracks[i].lane.volume =
                    (base.tracks[i].lane.volume + delta * 2.).clamp(0., 2.)
            }
            Pan(i) => {
                self.now.session.tracks[i].lane.pan = (base.tracks[i].lane.pan
                    + dx as f64 / ((d.hit.w - 8.) as f64 * 0.5).max(1.))
                .clamp(-1., 1.)
            }
            Master => self.now.session.master = (base.master + delta as f32 * 1.5).clamp(0., 1.5),
            Amount(i) | Feedback(i) | Mix(i) => {
                let before = &base.tracks[k].lane.chain[i];
                let fx = &mut self.now.session.tracks[k].lane.chain[i];
                match a {
                    Feedback(_) => fx.feedback = (before.feedback + delta * 85.).clamp(0., 85.),
                    Mix(_) => fx.mix = (before.mix + delta * 100.).clamp(0., 100.),
                    _ => {
                        fx.amount = match fx.fx {
                            Fx::Filter => {
                                (before.amount * (20000f64 / 30.).powf(delta)).clamp(30., 20000.)
                            }
                            Fx::Drive => (before.amount + delta * 24.).clamp(0., 24.),
                            Fx::Delay => (before.amount + delta * 2.).clamp(0.0625, 2.),
                            _ => before.amount,
                        }
                    }
                }
            }
            _ => return,
        }
        self.drag.as_mut().unwrap().changed = true;
        if matches!(a, Volume(_) | Pan(_) | Master) {
            self.update_mix();
        }
    }
    pub fn release(&mut self) -> Result<()> {
        self.panel.resize = None;
        self.help_release();
        self.browser_release()?;
        self.piano_release();
        self.tab_release();
        self.sway_release()?;
        self.grid_release()?;
        self.device_release()?;
        self.more_release()?;
        self.nest_release()?;
        self.patch_release()?;
        if self.inspect_release()? || self.mixer_release()? || self.arrange_release()? {
            return Ok(());
        }
        if let Some(d) = self.drag.take() {
            let a = d.hit.action;
            if matches!(a, Roll(p) if p != Part::Ruler) {
                return self.roll_release();
            }
            if matches!(a, Wave(_)) {
                return self.wave_release(d);
            }
            if a == Curve {
                self.curve_release(d);
                return Ok(());
            }
            if self.hand_released(&d) || self.arrange_drop(&d)? {
                return Ok(());
            }
            let seek = matches!(a, Seek | Roll(_));
            if seek || (!d.changed && matches!(a, Clip(..))) {
                let target = if seek { self.cursor } else { self.at(d.x) };
                if self.play.is_some() {
                    self.pause()?;
                    self.cursor = target;
                    self.start_playing()?
                } else if !seek {
                    self.cursor = self.at(d.x);
                }
            } else if d.changed {
                self.commit(d.base);
                if !matches!(a, Volume(_) | Pan(_) | Master) {
                    self.rebuild()?;
                }
            }
        }
        Ok(())
    }

    pub fn home(&mut self) -> Result<()> {
        self.pause()?;
        self.start = 0;
        self.cursor = 0;
        self.status = "Stopped".into();
        Ok(())
    }
    fn add_track(&mut self, t: session::Track) -> Result<()> {
        ensure!(
            self.now.session.tracks.len() < session::MAX_TRACKS,
            "Track limit reached"
        );
        let base = self.now.clone();
        self.now.track = self.now.session.tracks.len();
        self.now.clip = 0;
        self.now.session.tracks.push(t);
        self.commit(base);
        self.action(Fit)?;
        self.rebuild()?;
        self.status = "Track added".into();
        Ok(())
    }
    pub fn bounce_track(&mut self) -> Result<()> {
        ensure!(
            !self.busy() && !self.recording() && !self.midi_recording() && !self.live.running,
            "Finish recording, performance and file work first"
        );
        self.release()?;
        self.finish_write();
        let track = self.now.track;
        self.hosted_flush();
        let session = self.now.session.clone();
        ensure!(track < session.tracks.len(), "Select a track");
        let print = self.printed_of(track)?;
        self.bounce = Some(Bounce {
            id: self.now.id,
            track,
            worker: std::thread::spawn(move || {
                audio::io::bay::printed(print, || audio::mastering::bounce(&session, track))
            }),
        });
        self.status = "Bouncing track   •   Wait before editing".into();
        Ok(())
    }
    pub fn open_mastering(&mut self) -> Result<()> {
        ensure!(
            !self.recording() && !self.midi_recording() && !self.performing(),
            "Stop recording and launching before export"
        );
        if self.library_active() {
            self.library_close()?;
        }
        self.action(Action::Tab(Tab::Tools(0)))?;
        self.mastering.active = true;
        self.status = "Master export   •   F1 returns to Session".into();
        Ok(())
    }
    pub fn open_routing(&mut self) -> Result<()> {
        self.action(Action::Tab(Tab::Tools(5)))?;
        self.routes = true;
        self.status = "Buses and sends   •   Page changes section   •   F6 closes routing".into();
        Ok(())
    }
    /// What a key that works everywhere does on the page now on show. Tests use
    /// it where the registry would go through `perform`.
    #[cfg(test)]
    pub fn keyboard(&mut self, a: Action) -> Result<()> {
        let k = match (self.tab, a) {
            (Tab::Tools(10), Focus(d)) => envelope::Key::Focus(d),
            (Tab::Tools(10), Activate(d)) => envelope::Key::Adjust(d),
            (Tab::Tools(10), Delete) => envelope::Key::Delete,
            _ => return self.action(a),
        };
        self.curve_key(k, false)
    }
    pub fn action(&mut self, a: Action) -> Result<()> {
        match a {
            Action::Command(i) => return self.perform(i as usize),
            Overlay(spot) => return self.overlay_press(spot, 1),
            Tab(tab) if tab != Tab::Mixer && self.layout.mixing() => {
                // The page needs the panel that the mixer has taken.
                self.layout_show(layout::Kind::Arrange)?;
            }
            _ => {}
        }
        ensure!(
            !self.live.running
                || matches!(
                    a,
                    Play | Stop
                        | Grid(_)
                        | Mute(_)
                        | Solo(_)
                        | Tab(_)
                        | Tool(_)
                        | Select(_)
                        | Focus(_)
                        | Activate(_)
                        | Fit
                        | ZoomIn
                        | ZoomOut
                        | ScrollUp
                        | ScrollDown
                        | Previous
                        | Next
                        | Auto(_)
                )
                || matches!(a, Roll(Part::Do(k)) if k.views())
                || matches!(a, Wave(clip::Part::Do(k)) if k.views())
                || a == Undo && self.live_can_restore(self.undo.last().as_ref())
                || a == Redo && self.live_can_restore(self.redo.last().as_ref()),
            "Stop the performance before editing"
        );
        if self.midi_recording() {
            if matches!(a, Play | Stop | Record) {
                return self.midi_tool(13, 1);
            }
            ensure!(
                matches!(a, Tab(_) | Focus(_) | Activate(_) | Tool(_)),
                "Stop MIDI recording first"
            );
        }
        self.release()?;
        if self.recording()
            && !matches!(
                a,
                Play | Stop | Record | Tab(_) | Focus(_) | Activate(_) | Tool(_)
            )
        {
            anyhow::bail!("Finish the recording first");
        }
        let i = self.now.track;
        let j = self.now.clip;
        let end = self.song();
        if !matches!(
            a,
            Auto(_)
                | Grid(_)
                | Tab(_)
                | Tool(_)
                | Focus(_)
                | Activate(_)
                | Mute(_)
                | ZoomIn
                | ZoomOut
                | Fit
                | Previous
                | Next
                | ScrollUp
                | ScrollDown
        ) {
            self.finish_write();
            if matches!(a, Undo | Redo | Select(_)) {
                self.envelope.mode = 0;
            }
        }
        match a {
            Roll(Part::Do(k)) => return self.roll_command(k),
            Wave(clip::Part::Do(k)) => return self.wave_command(k),
            Record => self.toggle_record()?,
            Stop | Play if self.recording() => self.toggle_record()?,
            Focus(step) => self.move_focus(step),
            Activate(d) => {
                if let Some(i) = self.panel.focus {
                    self.adjust(i, d)?;
                }
            }
            Tool(k) => self.adjust(k, 1)?,
            Cell(i) => self.inst_cell(i)?,
            New => self.new_session()?,
            Browse => self.browse(home()?)?,
            _ if self.now.session.tracks.is_empty()
                && !matches!(a, Tab(_) | Undo | Redo | Stop | Loop | Snap | Save) =>
            {
                anyhow::bail!("Record or import a track first")
            }
            Curve => {}
            Auto(part) => self.curve_part(part, 1)?,
            Grid(part) => self.grid_do(part)?,
            Action::Patch(patch::Part::Do(k)) => return self.patch_key(k, false),
            Play => {
                if self.play.is_some() {
                    // Stopping may have more to say, about a take or a print.
                    self.status = "Paused".into();
                    self.pause_here()?
                } else {
                    self.manners.origin = Some(self.cursor);
                    self.start_playing()?
                }
            }
            Stop => self.stop_here()?,
            Loop => {
                self.looping = !self.looping;
                self.rebuild()?;
            }
            Export => self.mastering_start(mastering::Work::Master)?,
            Save => self.save()?,
            Snap => self.snap = !self.snap,
            Tab(tab) => {
                self.envelope.leave();
                self.elastic.active = false;
                self.mastering.active = false;
                self.exchange.active = false;
                self.engine.open = false;
                self.wires.open = false;
                self.routes = false;
                self.hosted.close();
                self.shelf.page = false;
                self.prefs.page = false;
                self.tape.page = false;
                self.arrange.focus = false;
                self.inspector.focus = false;
                self.midi.close_fx();
                self.control.page.open = None;
                // What was under the pointer may have left with the old page.
                self.hover = self.hover.filter(|h| matches!(h, Tab(_)));
                if self.tab == Tab::Notes && [roll::INTRO, clip::INTRO].contains(&&*self.status) {
                    self.status.clear();
                }
                if self.status == patch::INTRO {
                    self.status.clear();
                }
                self.tab = tab;
                self.panel.browser = None;
                self.panel.focus = None;
                self.panel.tools.clear();
                if tab == Tab::Notes {
                    self.status = if self.wave_shown() {
                        clip::INTRO
                    } else {
                        roll::INTRO
                    }
                    .into();
                }
                if tab == Tab::Tools(11) && !self.patch.list {
                    self.status = patch::INTRO.into();
                }
                if tab == Tab::Tools(9) {
                    self.status = launch::INTRO.into();
                }
            }
            Fit => {
                self.start = 0;
                self.span = self.song();
            }
            ZoomIn | ZoomOut => {
                let previous = self.span;
                self.span = if a == ZoomIn {
                    (previous / 2).max(480).min(end)
                } else {
                    (previous * 2).min(end)
                };
                let anchor = if (self.start..self.start + previous).contains(&self.cursor) {
                    self.cursor
                } else {
                    self.start + previous / 2
                };
                self.start = anchor
                    .saturating_sub((anchor - self.start) * self.span / previous)
                    .min(end.saturating_sub(self.span));
            }
            Previous => self.start = self.start.saturating_sub(self.span / 3),
            Next => self.start = (self.start + self.span / 3).min(end.saturating_sub(self.span)),
            ScrollUp => self.first = self.first.saturating_sub(1),
            ScrollDown => {
                self.arrange_refresh();
                self.first = (self.first + 1).min(self.last_row())
            }
            Select(track) => {
                ensure!(
                    track < self.now.session.tracks.len(),
                    "Select an available track"
                );
                self.now.track = track;
                self.now.clip = 0;
                self.arrange.folder = None;
                self.arrange.clips.clear();
                self.arrange.tracks.clear();
            }
            Undo | Redo => {
                // Unfinished clip edits go first: they were the last thing done.
                if self.wave_cancel() {
                    self.status = "Cancelled. Nothing changed".into();
                    return Ok(());
                }
                if let Some(what) = self.step_history(a == Undo, 1) {
                    self.settle_history()?;
                    let word = if a == Undo { "Undo" } else { "Redo" };
                    self.status = format!("{word}   •   {what}");
                }
            }
            Split if self.grouped() => self.arrange_split()?,
            Duplicate if self.grouped() => self.arrange_duplicate()?,
            Delete if self.grouped() || self.last_clip() => self.arrange_delete("Delete")?,
            _ => {
                let base = self.now.clone();
                let s = &mut self.now.session;
                let lane = &mut s.tracks[i].lane;
                match a {
                    Mute(k) => s.tracks[k].lane.mute = !s.tracks[k].lane.mute,
                    Solo(k) => s.tracks[k].lane.solo = !s.tracks[k].lane.solo,
                    ToggleFx(n) => lane.chain[n].enabled = !lane.chain[n].enabled,
                    Split => {
                        ensure!(
                            s.tracks[i].split(j, self.cursor),
                            "Move the playhead inside the selected clip"
                        );
                        self.now.clip += 1;
                    }
                    Duplicate => {
                        let mut clip = lane.clips[j].clone();
                        clip.start = clip.end();
                        ensure!(clip.end() <= MAX_FRAMES, "Timeline limit reached");
                        lane.clips.insert(j + 1, clip);
                        self.now.clip += 1;
                        if s.end() > end && self.span == end {
                            self.span = s.end();
                        }
                    }
                    Delete => {
                        ensure!(lane.clips.len() > 1, "Keep at least one clip per track");
                        lane.clips.remove(j);
                        self.now.clip = j.min(lane.clips.len() - 1);
                    }
                    _ => return Ok(()),
                }
                self.commit(base);
                if matches!(a, Mute(_) | Solo(_)) {
                    self.update_mix()
                } else {
                    self.rebuild()?
                }
                self.status = match a {
                    Split => "Clip split",
                    Delete => "Clip removed",
                    Duplicate => "Clip duplicated",
                    _ => "Updated",
                }
                .into()
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn hit(a: Action, x: f32, w: f32) -> Hit {
        Hit {
            action: a,
            x,
            y: 0.,
            w,
            h: 60.,
        }
    }
    #[test]
    fn trim_then_move_snap_and_restore() -> Result<()> {
        let mut a = Studio::new(None)?;
        let original = a.now.session.tracks[0].lane.clips[0].clone();
        a.hits = vec![hit(Seek, 0., 800.), hit(Left(0, 0), 0., 6.)];
        a.press(1., 10.)?;
        for dx in [5., 12., 25.] {
            a.motion(1. + dx, 10.)
        }
        a.release()?;
        let c = &a.now.session.tracks[0].lane.clips[0];
        assert_eq!((c.start, c.offset, c.end()), (24000, 24000, original.end()));
        assert_eq!(a.undo.len(), 1);
        a.action(Undo)?;
        assert_eq!(a.now.session.tracks[0].lane.clips[0], original);
        assert!(!a.dirty());
        a.action(Redo)?;
        a.hits = vec![hit(Seek, 0., 800.), hit(Clip(0, 0), 25., 75.)];
        a.press(55., 8.)?;
        a.motion(158., 8.);
        a.release()?;
        let c = &a.now.session.tracks[0].lane.clips[0];
        assert_eq!((c.start, c.offset), (120000, 24000));
        Ok(())
    }
    #[test]
    fn hints_leave_with_their_page() -> Result<()> {
        let mut a = Studio::new(None)?;
        a.action(Action::Tab(Tab::Notes))?;
        assert_eq!(a.status, roll::INTRO);
        a.hover = Some(Roll(Part::Grid));
        a.action(Action::Tab(Tab::Tools(0)))?;
        assert!(a.hover.is_none() && a.status.is_empty());
        // Other messages stay, and so does the tab under the pointer.
        a.status = "Exported".into();
        a.hover = Some(Action::Tab(Tab::Mixer));
        a.action(Action::Tab(Tab::Mixer))?;
        assert!(a.hover.is_some() && a.status == "Exported");
        Ok(())
    }
    #[test]
    fn split_duplicate_delete_and_zoom() -> Result<()> {
        let mut a = Studio::new(None)?;
        assert!(a.action(Split).is_err());
        a.cursor = 48000;
        a.action(Split)?;
        a.action(Duplicate)?;
        a.action(Delete)?;
        assert_eq!(a.now.session.tracks[0].lane.clips[1].offset, 48000);
        a.action(ZoomIn)?;
        assert_eq!((a.start, a.span), (24000, 384000));
        a.action(Fit)?;
        assert_eq!(a.start, 0);
        Ok(())
    }
    #[test]
    fn controls_reach_audio_and_session() -> Result<()> {
        let mut a = Studio::new(None)?;
        let folder = tempfile::tempdir()?;
        let wave = |a: &Studio, suffix: &str| -> Result<Vec<u8>> {
            let p = folder.path().join(format!("{suffix}.wav"));
            audio::export(&a.now.session, &p)?;
            Ok(std::fs::read(p)?)
        };
        let first = wave(&a, "first")?;
        a.hits = vec![hit(Amount(0), 0., 50.)];
        a.press(5., 35.)?;
        a.motion(5., 125.);
        a.release()?;
        let next = wave(&a, "second")?;
        assert!(first != next);
        a.action(Undo)?;
        assert!(first == wave(&a, "restored")?);
        a.roll_sync();
        a.midi.roll.cursor = (session::STEP, 61);
        a.action(Roll(Part::Do(roll::Key::Insert)))?;
        a.action(Mute(1))?;
        a.action(Solo(0))?;
        a.action(ToggleFx(2))?;
        let path = folder.path().join("demo.tcs");
        a.now.session.save(&path, false)?;
        let saved = Studio::new(Some(&path))?;
        assert!(saved.now.session.tracks[0]
            .lane
            .notes
            .contains(&(1, 61, 96)));
        assert!(saved.now.session.tracks[1].lane.mute && saved.now.session.tracks[0].lane.solo);
        assert!(!saved.now.session.tracks[0].lane.chain[2].enabled);
        assert!(wave(&a, "edited")? == wave(&saved, "saved")?);
        Ok(())
    }
}
