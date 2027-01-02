// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::bridge::Tool;
use std::{fs, time::Duration};
pub(super) const PAGES: &[&str] = &[
    "Session", "Takes", "Clip", "MIDI", "Keys", "Inserts", "Sound", "Help", "Time", "Grid", "Auto",
    "Patch", "Mod",
];
pub(super) fn tool(group: &'static str, label: &str, value: impl ToString, active: bool) -> Tool {
    Tool {
        group,
        label: label.into(),
        value: value.to_string(),
        active,
        level: 0.,
    }
}
pub(super) fn home() -> Result<PathBuf> {
    Ok(PathBuf::from(
        std::env::var_os("HOME").context("Missing home directory")?,
    ))
}
pub(super) fn folder(name: &str) -> Result<PathBuf> {
    let dir = home()?.join("Music/TrackCraft").join(name);
    fs::create_dir_all(&dir)?;
    Ok(dir)
}
pub(super) fn output_path(ext: &str) -> Result<PathBuf> {
    Ok(folder("Skia")?.join(format!(
        "Studio-{}.{}",
        SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos(),
        ext
    )))
}
pub(super) struct Browser {
    dir: PathBuf,
    entries: Vec<PathBuf>,
    offset: usize,
    /// A project that was moved. The file that is chosen takes its place.
    finding: Option<PathBuf>,
}
#[derive(Default)]
pub(super) struct Panel {
    pub io: audio::AudioConfig,
    /// Rate the output last ran at, or would now open with.
    pub output_rate: Option<u32>,
    warp: Option<(u64, usize, usize, u64)>,
    pub dock: f32,
    pub effective: f32,
    pub limit: f32,
    pub resize: Option<(f32, f32)>,
    pub tools: Vec<Tool>,
    pub focus: Option<usize>,
    pub browser: Option<Browser>,
    /// The folder of the file that was taken last from the list.
    taken: Option<PathBuf>,
    pub peak: f32,
    pub listen: bool,
    pub punch_in: Option<u64>,
    pub punch_out: Option<u64>,
    pub recovery: Option<JoinHandle<Result<()>>>,
    last_copy: Option<u64>,
    next: Option<Instant>,
    path: Option<PathBuf>,
    /// The recovery copy that is being written.
    writing: Option<(u64, PathBuf)>,
    /// Since when plug-ins are waited for ahead of one.
    since: Option<Instant>,
}
impl Panel {
    /// This state of the project is in a snapshot already.
    pub fn copied(&mut self, id: u64) {
        self.last_copy = Some(id);
    }
    pub fn uncopied(&mut self) {
        self.last_copy = None;
    }
    pub fn is_copied(&self, id: u64) -> bool {
        self.last_copy == Some(id)
    }
    /// Count from now again, with a new interval.
    pub fn restart(&mut self) {
        self.next = None;
    }
    /// The timer has run out.
    #[cfg(test)]
    pub fn hurry(&mut self) {
        self.soon();
    }
    /// Write a recovery copy at the next occasion.
    pub fn soon(&mut self) {
        self.next = Some(Instant::now());
    }
}
impl Studio {
    /// An empty project, or one from the chosen template, in a tab of its own.
    pub(super) fn new_session(&mut self) -> Result<()> {
        ensure!(!self.busy(), "Wait for output first");
        if let Some(name) = self.shelf.settings.template.clone() {
            return self.template_open(&name);
        }
        self.new_blank()
    }
    /// An empty project, whatever others begin with.
    pub(super) fn new_blank(&mut self) -> Result<()> {
        ensure!(!self.busy(), "Wait for output first");
        self.tab_open(Self::from_session(Session::default(), "Untitled".into()))?;
        self.tab = Tab::Tools(0);
        self.status = "Empty session  •  R record  •  Ctrl+I browse  •  Drop audio".into();
        Ok(())
    }
    pub(super) fn browse(&mut self, dir: PathBuf) -> Result<()> {
        let mut entries: Vec<_> = fs::read_dir(&dir)?
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                !p.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .starts_with('.')
                    && (p.is_dir() || self.hosted_wants(p) || interchange::offered(p))
            })
            .collect();
        entries.sort_by_cached_key(|p| (!p.is_dir(), p.file_name().unwrap_or_default().to_owned()));
        self.status = dir.display().to_string();
        if self.panel.browser.is_none() {
            self.midi.inst.forget();
        }
        self.panel.browser = Some(Browser {
            dir,
            entries,
            offset: 0,
            finding: None,
        });
        self.tab = Tab::Tools(0);
        self.panel.focus = None;
        Ok(())
    }
    /// Where a list of files begins that somebody asks for: in the folder that
    /// the last file came from, or else where music is kept.
    pub(super) fn files_start(&self) -> Result<PathBuf> {
        self.files_last(home()?.join("Music"))
    }
    fn files_last(&self, or: PathBuf) -> Result<PathBuf> {
        let mut known = self.panel.taken.iter().chain([&or]);
        known.find(|p| p.is_dir()).cloned().map_or_else(home, Ok)
    }
    /// What is chosen in the list of files is where this project is now.
    pub(super) fn files_find(&mut self, dir: PathBuf, was: Option<PathBuf>) -> Result<()> {
        self.browse(dir)?;
        if let Some(b) = &mut self.panel.browser {
            b.finding = was;
        }
        Ok(())
    }
    fn file_button(&mut self, i: usize) -> Result<()> {
        let b = self.panel.browser.as_mut().unwrap();
        match i {
            0 => {
                let dir = b.dir.parent().unwrap_or(&b.dir).to_owned();
                let was = b.finding.take();
                self.files_find(dir, was)?;
            }
            1 => b.offset = b.offset.saturating_sub(12),
            2 => {
                if b.offset + 12 < b.entries.len() {
                    b.offset += 12;
                }
            }
            3 => {
                self.panel.browser = None;
                self.status = "Browser closed".into()
            }
            _ => {
                let path = b
                    .entries
                    .get(b.offset + i - 4)
                    .context("File list changed")?
                    .clone();
                if path.is_dir() {
                    let was = b.finding.take();
                    self.files_find(path, was)?;
                } else if let Some(was) = b.finding.clone() {
                    self.start_moved(&was, &path)?;
                } else {
                    if interchange::project(&path) {
                        // Another project is on show afterwards.
                        let browser = self.panel.browser.take();
                        let done = self.drop_file(&path);
                        if done.is_err() {
                            self.panel.browser = browser;
                        }
                        return done;
                    }
                    self.drop_file(&path)?;
                    self.panel.taken = path.parent().map(Path::to_owned);
                    self.panel.browser = None;
                }
            }
        }
        Ok(())
    }
    pub(super) fn panel_tick(&mut self) -> Result<()> {
        if self.recording() {
            return Ok(());
        }
        if self
            .panel
            .recovery
            .as_ref()
            .is_some_and(|w| w.is_finished())
        {
            let result = self
                .panel
                .recovery
                .take()
                .unwrap()
                .join()
                .unwrap_or_else(|_| Err(anyhow::anyhow!("Recovery worker stopped")));
            if let Err(e) = result {
                self.panel.last_copy = None;
                return Err(e.context("No recovery copy was written"));
            }
            let written = self.panel.writing.take();
            self.keep.copies.extend(written.iter().map(|w| w.1.clone()));
            if !self.dirty() {
                // It was saved while the copy was being written.
                self.copies_named();
            }
            if let Some((id, path)) = written.filter(|_| self.dirty()) {
                self.journal_note(self.key, self.lost(path));
                if id == self.now.id {
                    self.takes_settled(Some(self.key));
                }
            }
            self.prune_versions();
        }
        if !self.dirty()
            || self.busy()
            || self.envelope_writing()
            || self.drag.is_some()
            || self.panel.last_copy == Some(self.now.id)
            || self.prefs.set.autosave == 0
        {
            return Ok(());
        }
        let now = Instant::now();
        let delay = Duration::from_secs(60 * self.prefs.set.autosave as u64);
        if now < *self.panel.next.get_or_insert(now + delay) {
            return Ok(());
        }
        // Plug-ins say what they have not told yet, while the window goes on.
        let mut since = self.panel.since;
        let ready = self.hosted_ready(&mut since);
        self.panel.since = since;
        if !ready {
            return Ok(());
        }
        self.panel.next = Some(now + delay);
        let path = match self.panel.path.take() {
            Some(p) => p,
            None => self.next_version()?,
        };
        let snapshot = self.with_splits(self.truth().clone());
        self.panel.last_copy = Some(self.now.id);
        self.panel.writing = Some((self.now.id, path.clone()));
        self.panel.recovery = Some(std::thread::spawn(move || snapshot.save(&path, true)));
        Ok(())
    }
    pub(super) fn move_focus(&mut self, step: i32) {
        if !matches!(self.tab, Tab::Tools(_)) {
            self.tab = Tab::Tools(0);
            self.panel.focus = Some(0);
            return;
        }
        if self.rows_tab(step) {
            return;
        }
        let len = self.panel.tools.len().max(1) as i32;
        self.panel.focus = Some(
            (self
                .panel
                .focus
                .map_or(if step > 0 { -1 } else { 0 }, |i| i as i32)
                + step)
                .rem_euclid(len) as usize,
        );
        if let Some(t) = self.panel.tools.get(self.panel.focus.unwrap()) {
            self.status = format!("{} • {}   Enter uses it   Shift+Enter −", t.label, t.value);
        }
    }
    pub fn adjust_at(&mut self, x: f32, y: f32, d: i32) -> Result<()> {
        self.release()?;
        if let Some(hit) = self.hit(x, y) {
            if self.sway_secondary(hit, x, y)? {
                return Ok(());
            }
            match hit.action {
                Curve => return self.curve_press(hit, x, y, true),
                Overlay(spot) => return self.overlay_press(spot, d),
                Action::Pins(part) => return self.pins_menu(part),
                Action::Library(part) => return self.browser_secondary(part),
                Action::Stock(part) => {
                    self.stock_secondary(part);
                    return Ok(());
                }
                Action::Start(part) => {
                    self.start_secondary(part);
                    return Ok(());
                }
                Auto(part) => return self.curve_part(part, -1),
                Wave(part) => return self.wave_secondary(part, x, y),
                Action::Event(part) => return self.events_secondary(part, x, y),
                Action::Arrange(part) => return self.arrange_secondary(part, x, y),
                Action::Tempo(part) => return self.tempo_secondary(part, hit, x, y, d),
                Strip(part) => return self.mixer_secondary(part),
                Solo(i) => return self.solo_safe(Some(i), None),
                Volume(_) | Pan(_) => {
                    if let Some(n) = self.strip_under(x, y) {
                        let part = match hit.action {
                            Volume(_) => mixer::Part::Volume(n as u16),
                            _ => mixer::Part::Pan(n as u16),
                        };
                        return self.mixer_secondary(part);
                    }
                }
                Action::Inspect(inspector::Part::Row(k)) => {
                    self.inspector.at = k;
                    return self.inspect_adjust(d, false);
                }
                Action::Inspect(inspector::Part::Dial(k, dial)) => {
                    return self.spread_click(k, dial, d);
                }
                Action::Project(projects::Part::Tab(k)) => return self.tab_close(k),
                FadeIn(i, j) => return self.fade_shape(i, j, true),
                FadeOut(i, j) => return self.fade_shape(i, j, false),
                _ => {}
            }
        }
        if let Some(Hit {
            action: Tool(i), ..
        }) = self.hit(x, y)
        {
            self.adjust(i, d)?
        }
        Ok(())
    }
    pub fn refresh_tools(&mut self, height: f32) {
        self.desk.height = height;
        self.touch_settle();
        let height = height - self.piano_room();
        let least = self.layout.least();
        self.panel.limit = crate::workspace::dock(height, f32::MAX, least);
        self.panel.effective = crate::workspace::dock(height, self.dock_want(), least);
        self.tempo_refresh();
        let room = crate::workspace::lanes(height, self.panel.effective);
        self.arrange.room = (room - self.strand_head(room)).max(22.);
        self.arrange_refresh();
        self.bounce_refresh();
        self.mixer_refresh();
        self.inspect_refresh();
        self.rows_refresh();
        if let Some(p) = &self.play {
            self.panel.output_rate = Some(p.rate());
        }
        self.curve_refresh();
        let Tab::Tools(page) = self.tab else {
            self.panel.tools.clear();
            return;
        };
        if page == 9 {
            self.grid_follow();
            self.live.chips = self.grid_chips();
        }
        self.panel.tools = if let Some(b) = &self.panel.browser {
            let mut list = vec![
                tool("Browse", "Parent", "↑", false),
                tool("Browse", "Previous", "‹", false),
                tool(
                    "Browse",
                    "Next",
                    format!(
                        "{}/{}",
                        b.offset / 12 + 1,
                        b.entries.len().div_ceil(12).max(1)
                    ),
                    false,
                ),
                tool("Browse", "Close", "×", false),
            ];
            for (i, f) in b.entries.iter().skip(b.offset).take(12).enumerate() {
                list.push(tool(
                    ["Files", "More", "Items"][i / 4],
                    &f.file_name().unwrap_or_default().to_string_lossy(),
                    if f.is_dir() { "Open" } else { "Load" },
                    false,
                ))
            }
            list
        } else {
            self.page(page)
        };
        if self
            .panel
            .focus
            .is_some_and(|i| i >= self.panel.tools.len())
        {
            self.panel.focus = None
        }
    }
    fn page(&self, page: usize) -> Vec<Tool> {
        let p = &self.panel;
        let s = &self.now.session;
        let key = |id: &str| self.key_text(id);
        match page {
            0 if self.exchange.active => self.exchange_tools(),
            0 if self.mastering.active => self.mastering_tools(),
            // It is drawn whole, and has no controls of this sort.
            0 if self.front.open || self.stock.open => vec![],
            0 if self.shelf.page => self.project_tools(),
            0 if self.engine.open => self.engine_tools(),
            0 if self.wires.open => self.wires_tools(),
            0 if self.prefs.display.open => self.display_page(),
            0 if self.prefs.page => self.settings_tools(),
            0 if self.touch.page => self.touch_tools(),
            0 if self.phones.open => self.cue_tools(),
            0 if self.out.page => self.outgoing_tools(),
            0 if self.sync.open => self.sync_tools(),
            0 => vec![
                tool("Project", "New session", key("file.new"), false),
                tool("Project", "Open or import", key("file.browse"), false),
                tool("Project", "Save", key("file.save"), self.dirty()),
                tool("Project", "Export master", key("file.export"), false),
                tool("Library", "Library / sessions", key("file.library"), false),
                tool("Library", "Recovery", "Browse", false),
                tool("Library", "Takes", "Browse", false),
                tool("Library", "Demo", "Load", false),
                tool(
                    "Audio",
                    "Input",
                    self.device_title(true),
                    false,
                ),
                tool(
                    "Audio",
                    "Output",
                    self.device_title(false),
                    false,
                ),
                tool(
                    "Audio",
                    "Buffer",
                    if p.io.buffer == 0 { 512 } else { p.io.buffer },
                    false,
                ),
                tool("Audio", "Rate", self.rate_text(), p.io.rate != 0),
                tool(
                    "Audio",
                    "Monitor",
                    if p.listen { "On" } else { "Off" },
                    p.listen,
                ),
                tool("Timeline", "Tempo", s.bpm, false),
                tool("Timeline", "Snap", key("edit.snap"), self.snap),
                tool("Timeline", "Loop", key("transport.loop"), self.looping),
                tool("Timeline", "Fit", key("view.fit"), false),
                tool("Exchange", "File formats", key("file.exchange"), false),
                tool("Exchange", "DAWproject", "Export", false),
                tool("Exchange", "All MIDI", "Export", false),
                tool("Program", "Settings", key("go.settings"), false),
                tool("Program", "Shortcuts", key("help.shortcuts"), false),
                tool(
                    "Program",
                    "Computer keys",
                    key("keys.piano"),
                    self.playing.on,
                ),
                tool(
                    "Program",
                    "Piano panel",
                    key("keys.panel"),
                    self.playing.panel,
                ),
            ]
            .into_iter()
            .chain(self.engine_rows("Engine"))
            .chain([tool(
                "Mix",
                "Crossfader and cue",
                key("go.cue"),
                self.cued(),
            )])
            .chain([tool(
                "Other programs",
                "Files out",
                key("go.files-out"),
                false,
            )])
            .collect(),
            1 if self.tape.page => self.recording_tools(),
            1 => {
                let mut all = vec![
                    tool(
                        "Capture",
                        "Record / stop",
                        key("transport.record"),
                        self.recording(),
                    ),
                    tool(
                        "Capture",
                        "Headphone thru",
                        if p.listen { "On" } else { "Off" },
                        p.listen,
                    ),
                    tool("Capture", "Offset frames", self.recorder().offset, false),
                    tool("Capture", "Takes", "Browse", false),
                    tool(
                        "Punch",
                        "In at cursor",
                        point(p.punch_in),
                        p.punch_in.is_some(),
                    ),
                    tool(
                        "Punch",
                        "Out at cursor",
                        point(p.punch_out),
                        p.punch_out.is_some(),
                    ),
                    tool("Punch", "Clear range", "Reset", false),
                    tool("Punch", "Go to in", "Seek", false),
                    tool(
                        "Inputs",
                        "Track mode",
                        if p.io.channels == 0 {
                            "Stereo".into()
                        } else {
                            format!("{} mono", p.io.channels)
                        },
                        p.io.channels > 0,
                    ),
                    tool("Inputs", "Export stems", "Render", false),
                    tool("Inputs", "Meter", s.section(0).signature(), false),
                    tool("Inputs", "Tempo", s.bpm, false),
                    tool(
                        "Warp",
                        "Set anchor",
                        point(p.warp.map(|x| x.3)),
                        p.warp.is_some(),
                    ),
                    tool("Warp", "Move anchor", "To cursor", false),
                    tool("Warp", "Nudge left", "10 ms", false),
                    tool("Warp", "Nudge right", "10 ms", false),
                ];
                all.extend(self.record_track_tools());
                all
            }
            2 if self.printer.page => self.bounce_tools(),
            2 if self.elastic.active => self.elastic_tools(),
            2 => self.clip_tools(),
            3 => self.midi_tools(),
            // Otherwise the canvas is on show.
            11 if self.patch.list => self.modular_tools(),
            8 => self.timeline_tools(),
            6 if self.hosted_open() => self.hosted_tools(),
            6 => self.sound_tools(),
            5 if self.routes => self.routing_tools(),
            5 => self.mix_tools(),
            7 => self.quick_tools(),
            modulation::PAGE => self.sway_tools(),
            _ => vec![],
        }
    }
    /// The setting, and the rate the device really runs at when they differ.
    fn rate_text(&self) -> String {
        let p = &self.panel;
        let output = p.output_rate;
        let input = self.tape.rate();
        let set = p.io.rate;
        match (input, output) {
            (Some(i), Some(o)) if i != o => {
                format!("In {} • Out {}", audio::khz(i), audio::khz(o))
            }
            _ if set != 0 => audio::khz(set),
            (Some(rate), _) | (_, Some(rate)) => format!("Auto • {}", audio::khz(rate)),
            _ => "Auto".into(),
        }
    }
    /// The rate of the device, where that is another than that of the project.
    pub(super) fn converted(&self) -> Option<u32> {
        let own = self.now.session.chosen.hz();
        self.panel.output_rate.filter(|rate| *rate != own)
    }
    /// Ask the output what it can do. Keeps a chosen rate only if it is there.
    fn check_rate(&mut self) -> Result<Vec<u32>> {
        self.panel.output_rate = None;
        let offer = audio::Offer::of(false, &self.clock_io())?;
        let rates = offer.rates();
        if !rates.contains(&self.panel.io.rate) {
            self.panel.io.rate = 0;
        }
        self.panel.output_rate = Some(offer.negotiate(self.panel.io.rate)?);
        Ok(rates)
    }
    /// The next sample rate that the output offers.
    pub(super) fn rate_step(&mut self, d: i32) -> Result<()> {
        // The cue may hold the device. It reopens at the new rate.
        self.hand_close();
        let set = self.panel.io.rate;
        let known = audio::Offer::of(false, &self.clock_io()).map(|o| o.rates());
        let all = audio::resample::RATES.to_vec();
        let all = known.as_ref().unwrap_or(&all);
        let place = |rate: u32| all.iter().position(|r| *r == rate).map_or(0, |i| i + 1);
        let name = |i: usize| i.checked_sub(1).map_or("Automatic".into(), |i| audio::khz(all[i]));
        let next = || Ok(place(step_rate(set, d, all)));
        let rate = choices::choose(Some(place(set)), all.len() + 1, name, next)?;
        let rate = rate.checked_sub(1).map_or(0, |i| all[i]);
        (self.panel.io.rate, self.panel.output_rate) = (rate, None);
        let name = if rate == 0 {
            "Automatic rate".into()
        } else {
            audio::khz(rate)
        };
        self.status = match known.and_then(|_| self.check_rate()) {
            Ok(_) => {
                let own = audio::khz(self.now.session.chosen.hz());
                match self.converted() {
                    None => format!("{name} • device and project both at {own}"),
                    Some(actual) => {
                        let actual = audio::khz(actual);
                        format!("{name} • device at {actual}, project at {own}")
                    }
                }
            }
            Err(e) => format!("{name} • could not check the output: {e:#}"),
        };
        Ok(())
    }
    /// The next audio device for the input or the output.
    pub(super) fn device_step(&mut self, input: bool, d: i32) -> Result<()> {
        ensure!(self.play.is_none(), "Stop before switching devices");
        ensure!(
            !self.set_used(),
            "Several devices are used as one   •   The audio page has them"
        );
        let list = self.wires.shelf.names(input)?;
        let io = &mut self.panel.io;
        let slot = if input { &mut io.input } else { &mut io.output };
        *slot = choices::maybe(&list, slot, d, "Default device", |n| n.clone())?;
        self.status = slot.clone().unwrap_or("Default device".into());
        if !input {
            self.hand_close();
            let set = self.panel.io.rate;
            if self.check_rate().is_ok() && set != self.panel.io.rate {
                self.status += &format!(" • no {}, Rate set to Auto", audio::khz(set));
            }
        }
        Ok(())
    }
    pub(super) fn adjust(&mut self, i: usize, d: i32) -> Result<()> {
        let Tab::Tools(page) = self.tab else {
            return Ok(());
        };
        ensure!(
            !self.live.running
                || page == 7
                || self.engine_control(page, i)
                || page == 0
                    && (self.prefs.page
                        || self.touch.page
                        || self.phones.open
                        || self.out.page
                        || self.wires.open
                        || self.sync.open)
                || page == 0 && self.prefs.display.open
                || self.armed() && self.parameter(Tool(i)).is_some(),
            "Stop the performance before editing"
        );
        ensure!(i < self.panel.tools.len(), "Control changed");
        self.panel.focus = Some(i);
        if page == 7 {
            // These are actions, and make their own checks.
            return self.perform(commands::index(commands::QUICK[i]));
        }
        if self.recording() {
            ensure!(
                (page, i) == (1, 0) && !self.tape.page,
                "Stop recording first"
            );
            return self.toggle_record();
        }
        ensure!(
            !self.midi_recording() || (page == 3 && i == 13),
            "Stop MIDI recording first"
        );
        if self.panel.browser.is_some() {
            return self.file_button(i);
        }
        match (page, i) {
            (0, k) if self.exchange.active => self.exchange_tool(k, d)?,
            (0, k) if self.mastering.active => self.mastering_tool(k, d)?,
            (0, k) if self.shelf.page => self.project_tool(k, d)?,
            (0, k) if self.engine.open => self.engine_tool(k, d)?,
            (0, k) if self.wires.open => self.wires_tool(k, d)?,
            (0, k) if self.prefs.display.open => self.display_tool(k, d)?,
            (0, k) if self.prefs.page => self.settings_tool(k, d)?,
            (0, k) if self.touch.page => self.touch_tool(k, d)?,
            (0, k) if self.phones.open => self.cue_tool(k, d)?,
            (0, k) if self.out.page => self.outgoing_tool(k, d)?,
            (0, k) if self.sync.open => self.sync_tool(k, d)?,
            (0, 27) => self.open_cue()?,
            (0, 28) => self.open_outgoing()?,
            (0, 0) if d < 0 => self.open_project_page()?,
            (0, k) if k >= engine::FIRST => self.engine_row(k - engine::FIRST, d)?,
            (0, 3) if d < 0 => self.open_mastering()?,
            (0, 4) if d > 0 => self.browser_panel()?,
            (1, k) if self.tape.page => self.recording_tool(k, d)?,
            (1, k @ 16..) => self.track_record_tool(k - 16, d)?,
            (1, 8) => {
                let name = |i: usize| match i {
                    0 => "All".to_string(),
                    n => n.to_string(),
                };
                let now = self.panel.io.channels.into();
                self.panel.io.channels = choices::pick(now, d, 17, name)? as u16;
            }
            (1, 9) => self.stems()?,
            (1, 10) => self.meter_step(self.cursor, d)?,
            (1, 12) => {
                let c = self
                    .now
                    .session
                    .tracks
                    .get(self.now.track)
                    .context("Select a clip")?
                    .lane
                    .clips
                    .get(self.now.clip)
                    .context("Select a clip")?;
                ensure!(
                    c.start < self.cursor && self.cursor < c.end(),
                    "Move cursor inside the clip"
                );
                self.panel.warp = Some((self.now.id, self.now.track, self.now.clip, self.cursor));
            }
            (1, 13..=15) => {
                let (id, t, c, from) = self.panel.warp.context("Set an anchor first")?;
                ensure!(
                    (id, t, c) == (self.now.id, self.now.track, self.now.clip),
                    "Reselect an anchor after changing clips"
                );
                let to = match i {
                    14 => from.saturating_sub(480),
                    15 => from + 480,
                    _ => self.cursor,
                };
                self.wave_cut_and_warp(from, to)?;
                self.panel.warp = None;
            }
            (11, k) => self.modular_tool(k, d)?,
            (modulation::PAGE, k) => self.sway_tool(k, d)?,
            (2, k) if self.printer.page => self.bounce_tool(k, d)?,
            (2, k) if self.elastic.active => self.elastic_tool(k, d)?,
            (2, 10) if d < 0 => self.elastic.active = true,
            (2, k) => self.clip_tool(k, d)?,
            (3, k) => self.midi_tool(k, d)?,
            (8, k) => self.timeline_tool(k, d)?,
            (6, k) if self.hosted_open() => self.hosted_tool(k, d)?,
            (6, k) => self.sound_tool(k, d)?,
            (5, k) if self.routes => self.routing_tool(k, d)?,
            (5, k) => self.mix_tool(k, d)?,
            (0, 0) => self.new_session()?,
            (0, 1) => self.browse(self.files_last(home()?)?)?,
            (0, 2) if d < 0 => self.save_as()?,
            (0, 2) => self.action(Save)?,
            (0, 3) => self.action(Export)?,
            (0, 4) => self.browse(folder("Skia")?)?,
            (0, 5) => self.browse(folder("Recovery")?)?,
            (0, 6) | (1, 3) => self.browse(folder("Takes")?)?,
            (0, 7) => {
                let demo = Self::new(None)?;
                self.tab_open(demo)?;
            }
            (0, 8 | 9) => {
                self.device_step(i == 8, d)?;
            }
            (0, 10) => {
                ensure!(self.play.is_none(), "Stop playback first");
                let n = self.panel.io.buffer.max(1);
                self.panel.io.buffer = match (n, d > 0) {
                    (1, true) => 1024,
                    (1, false) => 256,
                    (1024.., true) => 128,
                    (..=128, false) => 1024,
                    (_, true) => n * 2,
                    _ => n / 2,
                };
            }
            (0, 11) => {
                ensure!(self.play.is_none(), "Stop playback first");
                self.rate_step(d)?;
            }
            (0, 12) | (1, 1) => {
                self.listen_toggle();
            }
            (0, 13) | (1, 11) => {
                self.tempo_nudge(d as f64)?;
            }
            (0, 14) => self.action(Snap)?,
            (0, 15) => self.action(Loop)?,
            (0, 16) => self.action(Fit)?,
            (0, 17) => self.open_exchange()?,
            (0, 18) => self.export_dawproject()?,
            (0, 19) => self.export_midi()?,
            (0, 20) => self.open_settings()?,
            (0, 21) => self.perform(commands::index("help.shortcuts"))?,
            (0, 22) => self.piano_toggle()?,
            (0, 23) => self.piano_panel()?,
            (1, 0) => self.toggle_record()?,
            (1, 2) => {
                let far = record::Settings::FAR;
                self.recorder_set(|r| r.offset = (r.offset + 48 * d as i64).clamp(-far, far));
            }
            (1, 4) => self.panel.punch_in = Some(self.cursor),
            (1, 5) => self.panel.punch_out = Some(self.cursor),
            (1, 6) => {
                self.panel.punch_in = None;
                self.panel.punch_out = None;
            }
            (1, 7) => {
                self.pause()?;
                self.cursor = self.panel.punch_in.unwrap_or(0);
            }
            _ => {}
        }
        Ok(())
    }
}
/// Cycle through Auto and the rates on offer, lowest first.
fn step_rate(now: u32, d: i32, offered: &[u32]) -> u32 {
    let at = offered.iter().position(|&r| r == now).map_or(0, |i| i + 1);
    let next = (at as i32 + d.signum()).rem_euclid(offered.len() as i32 + 1);
    (next as usize).checked_sub(1).map_or(0, |i| offered[i])
}
fn point(p: Option<u64>) -> String {
    p.map_or("Set".into(), |x| format!("{:.2}s", x as f64 / RATE as f64))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn device_rate_follows_the_tool_conventions_and_shows_what_runs() -> Result<()> {
        let all = audio::resample::RATES;
        // Up from Auto through every rate and back to Auto, then down.
        let mut seen = vec![];
        let mut rate = 0;
        for _ in 0..=all.len() {
            rate = step_rate(rate, 1, &all);
            seen.push(rate);
        }
        assert_eq!(seen, [&all[..], &[0]].concat());
        assert_eq!(step_rate(0, -1, &all), 192_000);
        assert_eq!(step_rate(96_000, -1, &[44_100, 96_000]), 44_100);
        assert_eq!(step_rate(44_100, -1, &[44_100, 96_000]), 0);
        // A rate that has gone away counts as Auto. No rates leaves only Auto.
        assert_eq!(step_rate(88_200, 1, &[44_100, 96_000]), 44_100);
        assert_eq!(step_rate(48_000, 1, &[]), 0);

        let mut app = Studio::new(None)?;
        app.tab = Tab::Tools(0);
        app.refresh_tools(800.);
        let at = |app: &Studio, label: &str| {
            let i = app.panel.tools.iter().position(|t| t.label == label);
            i.unwrap()
        };
        let i = at(&app, "Rate");
        assert_eq!(app.panel.tools[i].group, "Audio");
        assert_eq!(app.panel.tools[i].value, "Auto");
        app.panel.output_rate = Some(44_100);
        app.refresh_tools(800.);
        assert_eq!(app.panel.tools[i].value, "Auto • 44.1 kHz");
        assert!(!app.panel.tools[i].active);
        app.panel.io.rate = 96_000;
        app.refresh_tools(800.);
        assert_eq!(app.panel.tools[i].value, "96 kHz");
        assert!(app.panel.tools[i].active);
        // Keyboard focus reaches it, and neither button needs a device.
        app.panel.focus = Some(i - 1);
        app.move_focus(1);
        assert_eq!(app.panel.focus, Some(i));
        assert!(app.status.starts_with("Rate • 96 kHz"));
        app.panel.io.rate = 0;
        for d in [1, 1, -1, -1] {
            app.adjust(i, d)?;
            assert!(app.panel.io.valid_rate());
        }
        assert!(app.panel.io.rate == 0 && app.status.starts_with("Automatic rate"));
        // The controls after it still do what they say.
        app.refresh_tools(800.);
        let (listen, snap, looping, bpm) =
            (app.panel.listen, app.snap, app.looping, app.now.session.bpm);
        for label in ["Monitor", "Snap", "Loop", "Tempo"] {
            app.adjust(at(&app, label), 1)?;
        }
        assert!(app.panel.listen != listen && app.snap != snap && app.looping != looping);
        assert_eq!(app.now.session.bpm.f64(), bpm.f64() + 1.);
        app.span = 1_000;
        app.adjust(at(&app, "Fit"), 1)?;
        assert_eq!(app.span, app.now.session.end());
        Ok(())
    }
    #[test]
    fn blank_session_browse_and_recover() -> Result<()> {
        let mut app = Studio::new(None)?;
        let dir = tempfile::tempdir()?;
        let input = dir.path().join("test.wav");
        fs::copy(&app.now.session.tracks[0].media.path, &input)?;
        app.action(New)?;
        assert!(app.now.session.tracks.is_empty());
        app.browse(dir.path().to_owned())?;
        app.refresh_tools(800.);
        app.action(Tool(4))?;
        assert_eq!(app.now.session.tracks.len(), 1);
        // Another one opens beside unsaved work, which stays as it is.
        app.action(New)?;
        assert!(app.now.session.tracks.is_empty() && app.tab_count() == 2);
        app.tab_step(-1)?;
        assert_eq!(app.now.session.tracks.len(), 1);
        let path = dir.path().join("recovery.tcs");
        app.panel.path = Some(path.clone());
        app.panel.next = Some(Instant::now());
        app.panel_tick()?;
        app.panel.recovery.take().unwrap().join().unwrap()?;
        assert!(app.dirty());
        assert_eq!(Session::open(&path)?.end(), app.now.session.end());
        app.action(Undo)?;
        assert!(app.now.session.tracks.is_empty());
        app.action(Redo)?;
        assert_eq!(app.now.session.tracks.len(), 1);
        Ok(())
    }
}
