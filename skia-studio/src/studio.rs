// SPDX-License-Identifier: GPL-3.0-or-later
use crate::audio::exact::Exact;
use crate::{
    audio::{self, Playback},
    bridge::{Action, Action::*, Hit, Tab, View},
    session::{self, tempo, Bpm, Device, Fx, Section, Session, Voice, MAX_FRAMES, RATE},
};
use anyhow::{ensure, Context, Result};
use std::{
    path::{Path, PathBuf},
    thread::JoinHandle,
    time::{Instant, SystemTime, UNIX_EPOCH},
};
#[path = "studio/access.rs"]
pub mod access;
#[path = "studio/arrange.rs"]
pub mod arrange;
#[path = "studio/asked.rs"]
mod asked;
#[path = "studio/bounce.rs"]
mod bounce;
#[path = "studio/browser.rs"]
pub mod browser;
#[path = "studio/census.rs"]
mod census;
#[path = "studio/clip.rs"]
pub mod clip;
#[path = "studio/choices.rs"]
pub mod choices;
#[path = "studio/clips.rs"]
pub mod clips;
#[path = "studio/commands.rs"]
pub mod commands;
#[path = "studio/colors.rs"]
pub mod colors;
#[path = "studio/comment.rs"]
pub mod comment;
#[path = "studio/control.rs"]
pub(crate) mod control;
#[path = "studio/controls.rs"]
pub mod controls;
#[path = "studio/cue.rs"]
pub mod cue;
#[path = "studio/curves.rs"]
pub mod curves;
#[path = "studio/tables.rs"]
pub mod tables;
#[path = "studio/dice.rs"]
pub mod dice;
#[path = "studio/display_page.rs"]
pub mod display_page;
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
#[path = "studio/dialog.rs"]
pub mod dialog;
#[path = "studio/newtracks.rs"]
pub mod newtracks;
#[path = "studio/entry.rs"]
pub mod entry;
#[path = "studio/envelope.rs"]
pub mod envelope;
#[path = "studio/events.rs"]
pub mod events;
#[cfg(test)]
#[path = "studio/follow_tests.rs"]
pub mod follow_tests;
#[path = "studio/help.rs"]
pub mod help;
#[path = "studio/guests.rs"]
pub mod guests;
#[path = "studio/history.rs"]
mod history;
#[path = "studio/hosted.rs"]
mod hosted;
#[path = "studio/hosting.rs"]
mod hosting;
#[path = "studio/inspector.rs"]
pub mod inspector;
#[path = "studio/interchange.rs"]
mod interchange;
#[path = "studio/keyed.rs"]
mod keyed;
#[path = "studio/keymap.rs"]
pub mod keymap;
#[path = "studio/keysets.rs"]
pub mod keysets;
#[cfg(test)]
#[path = "studio/gear_lanes_tests.rs"]
mod gear_lanes_tests;
#[cfg(test)]
#[path = "studio/joint_tests.rs"]
mod joint_tests;
#[path = "studio/names.rs"]
mod names;
#[path = "studio/older.rs"]
mod older;
#[path = "studio/launch.rs"]
pub mod launch;
#[cfg(test)]
#[path = "studio/launch_tests.rs"]
pub mod launch_tests;
#[path = "studio/layout.rs"]
pub mod layout;
#[path = "studio/lists.rs"]
pub mod lists;
#[path = "studio/looper.rs"]
mod looper;
#[path = "studio/manners.rs"]
mod manners;
#[path = "studio/solos.rs"]
mod solos;
#[path = "studio/carried.rs"]
pub mod carried;
#[path = "studio/mastering.rs"]
mod mastering;
#[path = "studio/metronome.rs"]
mod metronome;
#[path = "studio/handplay.rs"]
mod handplay;
#[cfg(test)]
#[path = "studio/handplay_tests.rs"]
mod handplay_tests;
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
#[path = "studio/tempo.rs"]
pub mod pace;
#[path = "studio/start.rs"]
pub mod start;
#[path = "studio/templates.rs"]
pub mod templates;
#[cfg(test)]
#[path = "studio/ears_tests.rs"]
mod ears_tests;
#[cfg(test)]
#[path = "studio/first_tests.rs"]
mod first_tests;
#[cfg(test)]
#[path = "studio/steps_tests.rs"]
mod steps_tests;
#[cfg(test)]
#[path = "studio/note_tools_tests.rs"]
mod note_tools_tests;
#[cfg(test)]
#[path = "studio/used_notes_tests.rs"]
mod used_notes_tests;
#[path = "studio/notelook.rs"]
pub mod notelook;
#[cfg(test)]
#[path = "studio/pages_tests.rs"]
mod pages_tests;
#[path = "studio/palette.rs"]
pub mod palette;
#[path = "studio/outgoing.rs"]
pub mod outgoing;
#[path = "studio/panels.rs"]
mod panels;
#[path = "studio/patch.rs"]
pub mod patch;
#[path = "studio/pins.rs"]
pub mod pins;
#[path = "studio/whereis.rs"]
pub mod whereis;
#[path = "studio/piano.rs"]
pub mod piano;
#[path = "studio/projects.rs"]
pub mod projects;
#[path = "studio/record.rs"]
mod record;
#[path = "studio/recovery.rs"]
mod recovery;
#[path = "studio/rest.rs"]
mod rest;
#[path = "studio/roll.rs"]
pub mod roll;
#[path = "studio/routing.rs"]
mod routing;
#[path = "studio/sources.rs"]
mod sources;
#[path = "studio/saving.rs"]
mod saving;
#[path = "studio/senders.rs"]
mod senders;
#[path = "studio/settings.rs"]
pub mod settings;
#[cfg(test)]
#[path = "studio/sharp_tests.rs"]
mod sharp_tests;
#[cfg(test)]
#[path = "studio/shell_tests.rs"]
pub mod shell_tests;
#[path = "studio/sound.rs"]
mod sound;
#[path = "studio/stems.rs"]
mod stems;
#[path = "studio/stemtypes.rs"]
mod stemtypes;
#[path = "studio/stemview.rs"]
pub mod stemview;
#[path = "studio/strips.rs"]
pub mod strips;
#[path = "studio/lanes.rs"]
pub mod strands;
#[path = "studio/stretch.rs"]
pub mod stretch;
#[path = "studio/sync.rs"]
mod sync;
#[path = "studio/takes.rs"]
pub mod takes;
#[path = "studio/timeline.rs"]
mod timeline;
#[path = "studio/tools.rs"]
pub mod tools;
#[path = "studio/touch.rs"]
pub mod touch;
#[path = "studio/tracks.rs"]
mod tracks;
#[path = "studio/plug_windows.rs"]
pub mod plug_windows;
#[path = "studio/clocks.rs"]
mod clocks;
#[path = "studio/volts.rs"]
mod volts;
#[path = "studio/windows.rs"]
pub mod windows;
#[path = "studio/wires.rs"]
mod wires;
pub use midi::{
    behind,
    instrument::{sampler, variants, Page as InstrumentPage, Shown},
    notefx::Change,
    notefx::{lane_name, rows, NoteDevice},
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
    /// Events of that clip that were chosen.
    chosen: Vec<usize>,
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
    handplay: handplay::HandPlay,
    phones: cue::Listening,
    out: outgoing::Out,
    manners: manners::Manners,
    shelf: projects::Shelf,
    pub(crate) front: start::Start,
    pub(crate) stock: templates::Stock,
    windows: windows::Windows,
    layout: layout::Layout,
    arrange: arrange::Arrange,
    hands: tools::Hands,
    touch: touch::Touch,
    inspector: inspector::Inspector,
    mixer: mixer::Mixer,
    /// Words for the next undo step, where comparing would say less.
    saying: Option<String>,
    /// Why the last edit was taken back, for whoever builds the mix next.
    refused: Option<String>,
    /// What the last edit did besides what was asked for.
    slowed: Option<String>,
    /// The window waits for open projects to be saved or let go.
    closing: bool,
    /// This tab closes once it is saved.
    leaving: bool,
    done: bool,
    desk: commands::Desk,
    control: control::Control,
    engine: engine::Engine,
    wires: wires::Wires,
    bounce: Option<bounce::Worker>,
    splits: stems::Splits,
    envelope: envelope::Editor,
    panel: Panel,
    tape: record::Tape,
    midi: midi::MidiState,
    timeline: timeline::Settings,
    tempo: pace::Lane,
    sync: sync::Sync,
    sound: sound::Editor,
    hosted: hosted::Rack,
    viewer: device::Viewer,
    pub(crate) browser: browser::Browser,
    routing: routing::Editor,
    routes: bool,
    sources: sources::Sources,
    nest: nest::Nest,
    modular: modular::Editor,
    patch: patch::Canvas,
    sway: modulation::Rig,
    printer: bounce::Printer,
    mastering: mastering::Editor,
    elastic: elastic::Editor,
    shape: stretch::Page,
    exchange: interchange::Exchange,
    mix: mix::MixState,
    live: launch::Live,
    wave: clip::Wave,
    events: events::Events,
    access: access::Access,
    carried: carried::Desk,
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
            handplay: Default::default(),
            phones: Default::default(),
            out: Default::default(),
            manners: Default::default(),
            shelf: Default::default(),
            front: Default::default(),
            stock: Default::default(),
            windows: Default::default(),
            layout: Default::default(),
            arrange: Default::default(),
            hands: Default::default(),
            touch: Default::default(),
            inspector: Default::default(),
            mixer: Default::default(),
            saying: None,
            refused: None,
            slowed: None,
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
            tempo: Default::default(),
            sync: Default::default(),
            sound: sound::Editor::first(),
            hosted: Default::default(),
            viewer: Default::default(),
            browser: Default::default(),
            routing: Default::default(),
            routes: false,
            sources: Default::default(),
            nest: Default::default(),
            modular: Default::default(),
            patch: Default::default(),
            sway: Default::default(),
            printer: Default::default(),
            mastering: Default::default(),
            elastic: Default::default(),
            shape: Default::default(),
            exchange: Default::default(),
            mix: Default::default(),
            live: Default::default(),
            wave: Default::default(),
            events: Default::default(),
            access: Default::default(),
            carried: Default::default(),
            now: Revision {
                session,
                track: 0,
                clip: 0,
                chosen: vec![],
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
            splits: Default::default(),
            job: None,
        };
        a.arrange_refresh();
        a.split_resume();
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
            converted: self.converted(),
            devices: [false, true].map(|input| Some(self.device_title(input))),
            sheet: self.sheet(),
            live: &self.live,
            auto: self.curve_page(),
            tempo: self.tempo_lane(),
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
            || self.splitting()
            || self.mastering_busy()
            || self.exchange_pending()
            || self.browser.active()
            || self.start_active()
            || self.stock_active()
            || self.touch.active()
            || self.midi_active()
            || self.roll_active()
            || self.wave_active()
            || self.events_active()
            || self.patch_settles()
            || self.recording()
            || self.out.busy()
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
        let shown = |a: &Self| (a.now.id, a.now.track, a.now.clip, a.cursor, a.tab);
        let (before, said) = (shown(self), self.status.clone());
        let done = self.look_after();
        if done.is_err() || before != shown(self) || said != self.status {
            self.stirs();
        }
        done
    }
    fn look_after(&mut self) -> Result<()> {
        session::expression::restock();
        self.panel_tick()?;
        self.snap_tick();
        self.bounce_tick()?;
        self.out_tick()?;
        self.split_tick()?;
        self.tree_tick();
        self.mix_tick()?;
        self.hosted_tick();
        self.engine_tick();
        self.wires_tick()?;
        self.save_tick()?;
        self.browser_tick()?;
        self.exchange_tick()?;
        self.projects_tick()?;
        self.start_tick();
        self.stock_tick();
        self.mastering_tick()?;
        let decay = (-5.0 * self.meter_time.elapsed().as_secs_f32()).exp();
        self.meter_time = Instant::now();
        for (i, m) in self.peaks.iter_mut().enumerate() {
            *m = (*m * decay).max(self.handplay.sounding(&self.play).map_or(0., |p| p.track_peak(i)))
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
                self.sync.meet.ended = true;
                self.pause()?;
                self.cursor = 0;
                self.status = "Stopped".into();
            }
            self.follow_playhead();
        } else if let Some(p) = self.sounding() {
            self.master_peak = self.master_peak.max(p.meter().0);
        }
        self.left_on();
        self.mixer_tick(decay);
        self.arrange_tick();
        self.write_tick();
        self.strand_tick();
        self.device_tick();
        self.source_tick(decay);
        self.sway_tick();
        self.grid_drift();
        self.patch_tick();
        self.sync_tick()?;
        self.tape_tick()?;
        self.take_tick()?;
        self.wave_tick()?;
        self.events_tick()?;
        self.roll_tick();
        self.carried_tick()?;
        self.piano_tick();
        self.windows_tick();
        self.help_tick();
        // Behind whatever the command said that did it.
        if let Some(text) = self.slowed.take() {
            self.status = text;
        }
        self.midi_tick()
    }
    fn pause(&mut self) -> Result<()> {
        self.finish_write();
        self.sync.stop();
        self.control.external.stop();
        self.dub_end();
        if let Some(mut p) = self.play.take() {
            let clock = p.clock();
            let kept = self.hand_stops(&p);
            let (at, performed, looped) = (p.position(), p.performed(), p.lap().is_some());
            let result = if kept { p.rest() } else { p.stop() };
            self.live.listen(&p);
            let (at, performed) = match kept {
                true => (at, performed),
                false => (p.position(), p.performed()),
            };
            self.cursor = at;
            match kept && result.is_ok() {
                true => self.hand_keep(p),
                false => drop(p),
            }
            let mix = self.master_close(performed, &clock);
            let take = self.take_stop(performed, &clock);
            self.finish_launch(performed, looped)?;
            take?;
            mix?;
            result?;
        }
        Ok(())
    }
    fn start_playing(&mut self) -> Result<()> {
        self.start_with(None)
    }
    fn start_with(&mut self, opening: audio::performance::Opening) -> Result<()> {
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
        let refused = self.refused.take();
        let done = self.rebuild_now();
        match refused {
            // The project is as it was, and so is what plays.
            Some(why) => anyhow::bail!(why),
            None => done,
        }
    }
    fn rebuild_now(&mut self) -> Result<()> {
        self.net_guarded()?;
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
        self.hand_stale();
        self.patch_sync()?;
        // Plug-ins get their settings in any case.
        let hosted = self.hosted_follow();
        let whole = self.arrange.lanes_of.alone.is_none();
        // At another rate everything is made anew.
        let base = self.live.base.as_ref();
        let paced = base.is_none_or(|b| b.chosen == self.now.session.chosen);
        if whole && paced && (hosted || self.live_sync()? || self.sound_sync()) {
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
        if self.play.is_some() && !self.meet_rebuild()? {
            self.pause()?;
            self.time_resume();
            self.start_playing()?
        }
        Ok(())
    }
    fn update_mix(&self) {
        if let Some(p) = self.sounding() {
            // A take that is heard alone stays where it is.
            let alone = self.lanes_heard().ok().flatten();
            p.update(alone.as_ref().unwrap_or(&self.now.session))
        }
    }
    fn tidy(&mut self) {
        self.cursor = self.cursor.min(self.song());
        let s = &self.now.session;
        self.peaks.resize(s.tracks.len(), 0.);
        self.start = self.start.min(s.end().saturating_sub(self.span));
        self.grid_tidy();
        self.lanes_tidy();
        self.strand_tidy();
        self.arrange_refresh();
    }
    fn commit(&mut self, base: Revision) {
        // Whatever somebody does, nothing gets into its own signal.
        self.refused = audio::routing::ring::made(&base.session, &self.now.session);
        if let Some(why) = &self.refused {
            self.status = why.clone();
            self.now = base;
            self.saying = None;
            self.tidy();
            return;
        }
        self.slowed = nest::loops::slowed(&base.session, &self.now.session);
        let base = self.trial_base(base);
        self.strand_left();
        if !self.absorb(&base) {
            self.strand_moved(&base);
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
        if !more {
            // Clips of audio that got notes beside them, and now an instrument.
            let pairs = self.now.session.tracks.iter_mut().zip(&base.session.tracks);
            pairs.for_each(|(new, old)| new.wake_keys(old));
        }
        // Notes live in clips from the first edit on, whatever it was.
        let s = &mut self.now.session;
        if let Err(e) = s.use_phrases_everywhere().and_then(|()| s.tidy_phrases()) {
            self.status = format!("{e:#}");
        }
        self.renew_changed(&base.session);
        self.arrange_follow(&base.session);
        let base = self.first_base(base);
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
        if !self.snap || self.tool_free() {
            return x.round() as u64;
        }
        self.snap_to(x)
    }
    fn ruler(&self) -> Option<Hit> {
        self.hits.iter().find(|h| h.action == Seek).copied()
    }
    fn at(&self, x: f32) -> u64 {
        let Some(h) = self.ruler() else {
            return self.cursor;
        };
        self.grid(self.start as f64 + ((x - h.x) / h.w).clamp(0., 1.) as f64 * self.span as f64)
            .min(self.song())
    }
    pub fn press(&mut self, x: f32, y: f32) -> Result<()> {
        self.release()?;
        if self.choices_twice(x, y)? {
            return Ok(());
        }
        let hit = self.hit(x, y);
        let Some(hit) = hit else { return self.press_on(x, y) };
        self.by_hand(choices::Hand::Pointer(hit, x, y), |a| {
            a.by_choice(move |a| a.press_on(x, y))
        })
    }
    fn press_on(&mut self, x: f32, y: f32) -> Result<()> {
        self.tools_used();
        self.touch_loose(true);
        if let Some(hit) = self.hit(x, y).map(|h| self.events_hit(self.edge_hit(h), x, y)) {
            if self.commenting() && !self.overlay() {
                return self.comment_press(hit, x, y);
            }
            if !matches!(hit.action, Overlay(_) | Action::Pins(_)) {
                self.desk.pins.focus = None;
            }
            if self.midi.roll.mods.ctrl && self.solo_ends() && self.solo_button(hit.action) {
                return self.solo_adding(|a| a.press(x, y));
            }
            if let Overlay(_) | Action::Command(_) | Action::Step(_) = hit.action {
                return self.action(hit.action);
            }
            if let Action::Window(part) = hit.action {
                return self.window_part(part, y);
            }
            if let Action::Help(part) = hit.action {
                return self.help_press(part, x);
            }
            if let Some(done) = self.listen_try(hit, x, y) {
                return done;
            }
            if let Action::Library(part) = hit.action {
                return self.browser_press(part, hit, x, y);
            }
            if let Action::Pins(part) = hit.action {
                return self.pins_press(part);
            }
            self.browser.keys = false;
            self.shape.focus = false;
            if let Action::Start(part) = hit.action {
                self.focus_panel();
                return self.start_press(part);
            }
            if let Action::Stock(part) = hit.action {
                self.focus_panel();
                return self.stock_press(part);
            }
            if self.strand_finder_shut(hit.action) || self.carried_finder_shut(hit.action) {
                return Ok(());
            }
            if let Action::Mixing(part) = hit.action {
                return self.color_press(part, x, y);
            }
            if let Action::Curves(part) = hit.action {
                return self.curves_press(part, x, y);
            }
            if let Action::Tables(part) = hit.action {
                return self.tables_press(part, x, y);
            }
            if let Action::Piano(part) = hit.action {
                return self.piano_press(part, x, y);
            }
            if let Action::Touch(part) = hit.action {
                return self.touch_press(part, x, y);
            }
            if hit.action == Action::Patch(patch::Part::Canvas) {
                self.patch_point(x, y);
            }
            if self.remote_touch(hit.action)? {
                return Ok(());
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
                if mods.alt && mods.ctrl {
                    return self.strand_show(owner, p);
                }
                return self.automate(owner, p);
            }
            ensure!(!(mods.alt && hit.action == Master), commands::WHOLE_SONG);
            if let Sway(part) = hit.action {
                return self.sway_press(part, hit, x, y);
            }
            if self.sway_take(hit, x, y)? {
                return Ok(());
            }
            // A knob may be turned while its moves are written to a curve.
            let hand = self.parameter(hit.action);
            let hand = hand.is_some_and(|(owner, _)| self.strand_writes(owner));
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
                            | Action::Event(_)
                            | Amount(_)
                            | Mix(_)
                            | Feedback(_)
                            | Seek
                            | Roll(_)
                    ),
                "Stop the performance before editing"
            );
            if let Action::Carried(part) = hit.action {
                return self.carried_press(part, x, y);
            }
            self.carried.focus = false;
            if self.tool_press(hit, x, y)? {
                return Ok(());
            }
            if let Action::Event(part) = hit.action {
                return self.events_press(part, hit, x, y);
            }
            self.events.focus = false;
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
            if self.out_press(hit.action, x, y) {
                return Ok(());
            }
            if let Action::Rows(part) = hit.action {
                self.focus_panel();
                return self.rows_press(part, x, y);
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
                Mute(i) if mods.shift => return self.strips_turn(&[i], &[]),
                Clip(i, j) if self.clip_twice(i, j)? => return Ok(()),
                Select(i) if self.track_twice(i)? => return Ok(()),
                Action::Project(part) => return self.tab_press(part, x),
                Action::Tempo(part) => return self.tempo_press(part, hit, x, y),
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
                Clip(..) if mods.alt && !mods.ctrl => {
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
                && !self.writes_beside_takes(hit.action)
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
            || self.comment_motion(x, y)
            || self.color_motion(x, y)
            || self.curves_motion(x, y)
            || self.tables_motion(x, y)
            || self.piano_motion(x, y)
            || self.sway_motion(x, y)
            || self.carried_motion(x, y)
            || self.grid_motion(x, y)
            || self.device_motion(x, y)
            || self.more_motion(x, y)
            || self.nest_motion(x, y)
            || self.rows_motion(x, y)
            || self.out_motion(x, y)
            || self.tab_motion(x, y)
            || self.pins_motion(x)
            || self.tool_motion(x, y)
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
        self.hover = self.hit(x, y).map(|h| self.edge_hit(h).action);
        self.strand_hover(x, y);
        if self.tempo_motion(x, y) {
            return;
        }
        let Some(d) = &self.drag else {
            self.roll_hover(x, y);
            self.wave_hover(x);
            self.events_hover(x, y);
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
        if self.events_motion(x, y) {
            return;
        }
        let Some(d) = &self.drag else { return };
        let dx = x - d.x;
        let dy = d.y - y;
        if !d.changed && dx.abs().max(dy.abs()) < 2. {
            return;
        }
        let a = d.hit.action;
        if a == Curve || a == Action::Tempo(pace::Part::Graph) {
            self.curve_motion(x, y);
            return;
        }
        if self.clip_pull(x) {
            return;
        }
        let Some(d) = &self.drag else { return };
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
                                (before.amount * (20000f64 / 30.).xpowf(delta)).clamp(30., 20000.)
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
        let done = self.release_all();
        self.touch_loose(false);
        self.lane_over();
        self.strand_say_left();
        done
    }
    fn release_all(&mut self) -> Result<()> {
        self.panel.resize = None;
        self.help_release();
        self.browser_release()?;
        self.comment_release();
        self.color_release();
        self.curves_release()?;
        self.tables_release()?;
        self.piano_release();
        self.tab_release();
        self.pins_release();
        self.sway_release()?;
        self.carried_release()?;
        self.grid_release()?;
        self.device_release()?;
        self.more_release()?;
        self.nest_release()?;
        self.rows_release()?;
        self.out_release()?;
        self.patch_release()?;
        if self.tool_release()? {
            return Ok(());
        }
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
            if matches!(a, Action::Event(_)) {
                return self.events_release(d);
            }
            if matches!(a, Action::Tempo(pace::Part::Speed | pace::Part::Meter(_))) {
                return self.tempo_release(d);
            }
            if a == Curve || a == Action::Tempo(pace::Part::Graph) {
                self.curve_release(d);
                if a != Curve {
                    self.strand_tempo_picked();
                }
                return Ok(());
            }
            if self.hand_released(&d) || self.clip_pulled(&d)? || self.arrange_drop(&d)? {
                return Ok(());
            }
            let seek = matches!(a, Seek | Roll(_));
            if seek || (!d.changed && matches!(a, Clip(..))) {
                let target = if seek { self.cursor } else { self.at(d.x) };
                if self.play.is_none() {
                    self.cursor = target;
                } else if seek {
                    self.pause()?;
                    self.cursor = target;
                    self.start_playing()?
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
    pub fn open_mastering(&mut self) -> Result<()> {
        ensure!(
            !self.recording() && !self.midi_recording() && !self.performing(),
            "Stop recording and launching before export"
        );
        self.action(Action::Tab(Tab::Tools(0)))?;
        self.mastering.active = true;
        self.status = "Master export   •   F1 returns to Session".into();
        Ok(())
    }
    pub fn open_routing(&mut self) -> Result<()> {
        self.action(Action::Tab(Tab::Tools(5)))?;
        self.routes = true;
        self.status = "Buses and sends   •   Page changes section   •   F6 goes to the mixer".into();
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
            Action::Command(i) => return self.command_by_hand(i as usize),
            Action::Step(i) => return choices::by_steps(|| self.perform(i as usize)),
            Action::Hand(part) => return self.tool_action(part),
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
                || matches!(a, Action::Event(events::Part::Do(k)) if k.views())
                || matches!(a, Action::Carried(carried::Part::Do(k)) if k.views())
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
            Action::Event(events::Part::Do(k)) => return self.events_command(k),
            Action::Carried(carried::Part::Do(k)) => return self.carried_command(k),
            Record => self.toggle_record()?,
            Stop | Play if self.recording() => self.toggle_record()?,
            Focus(step) => self.move_focus(step),
            Activate(d) => {
                if let Some(i) = self.panel.focus {
                    self.adjust(i, d)?;
                }
            }
            Tool(k) => return self.by_choice(move |a| a.adjust(k, 1)),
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
                self.front.open = false;
                self.stock.open = false;
                self.prefs.page = false;
                self.prefs.display.open = false;
                self.touch.page = false;
                self.phones.open = false;
                self.out.page = false;
                self.sync.open = false;
                self.tape.page = false;
                self.printer.page = false;
                self.arrange.focus = false;
                self.inspector.focus = false;
                self.midi.close_fx();
                self.control.page.open = None;
                // What was under the pointer may have left with the old page.
                self.hover = self.hover.filter(|h| matches!(h, Tab(_)));
                if self.tab == Tab::Notes && [roll::INTRO, clip::INTRO, events::INTRO].contains(&&*self.status) {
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
                    self.status = if self.events_shown() {
                        events::INTRO
                    } else if self.wave_shown() {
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
                self.view_keep(tools::Editor::Arrange, false);
                self.start = 0;
                self.span = self.song();
            }
            ZoomIn | ZoomOut => {
                self.view_keep(tools::Editor::Arrange, true);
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
            Solo(k) if self.solo_ends() => self.solo_only(Some(k), None)?,
            Solo(k) if self.phones.solo => self.cue_these(&(vec![k], vec![]))?,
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
                self.strand_clip(a, (i, j), &base);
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
        let notes = saved.now.session.tracks[0].content(session::takes::Place::Clip(0))?;
        assert!(notes
            .notes
            .iter()
            .any(|n| (n.tick, n.key, n.velocity) == (session::STEP, 61, 96)));
        assert!(saved.now.session.tracks[1].lane.mute && saved.now.session.tracks[0].lane.solo);
        assert!(!saved.now.session.tracks[0].lane.chain[2].enabled);
        assert!(wave(&a, "edited")? == wave(&saved, "saved")?);
        Ok(())
    }
}
