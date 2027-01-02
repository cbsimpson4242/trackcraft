// SPDX-License-Identifier: GPL-3.0-or-later
//! Lists that open like the command palette and are searched the same way:
//! undo history, recent projects, templates, snapshots, tracks and markers.
use super::*;
use crate::studio::clips::patterns::Aim;
use crate::studio::palette::{Entry, Pick};
use session::folders::Row;

/// What a palette lists. `All` is the command palette itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scope {
    #[default]
    All,
    History,
    Recent,
    Templates,
    Versions,
    Tracks,
    Flags,
    /// Every key, for the place of the playhead or to begin there.
    Keys,
    KeyHere,
    /// Tracks whose notes lie behind those of the piano roll.
    Ghosts,
    /// Tracks whose sound can lie there.
    Behind,
    /// Devices and containers that can be put into a chain.
    Devices,
    /// Where a panel can go, and the display profiles.
    Panels,
    Displays,
    /// About the plug-in on show: a menu that it opened, and what it offers.
    PluginMenu,
    PluginPrograms,
    PluginPresets,
    PluginWords,
    /// Those of this computer, the ones that do not work, and where they are.
    Plugins,
    PluginTroubles,
    PluginFolders,
    /// Pages of remote controls, and the settings that a knob can be on.
    Remotes,
    RemoteSettings,
    /// Automation clips in the library.
    Curves,
    /// Sets of shortcuts, and what can be done with them.
    KeySets,
    /// Every command, for the bar of pinned ones, and what one button can do.
    Pins,
    PinMenu,
    /// What clips play, for one or more of them.
    Patterns(Aim),
    /// What a device, side input, module or modulator can listen to.
    Sources,
    /// Languages of the program, and what the one in use lacks.
    Languages,
    LanguageGaps,
}
impl Scope {
    /// Shown in the empty search field.
    pub fn hint(self) -> &'static str {
        match self {
            Self::All => "Find an action, control, track, marker or scene",
            Self::History => "Undo history   •   Enter goes back or ahead to a step",
            Self::Recent => "Recent projects   •   Enter opens one",
            Self::Templates => "Templates   •   Enter starts a new project from one",
            Self::Versions => "Snapshots   •   Enter opens one in a new tab",
            Self::Tracks => "Find a track or folder by name",
            Self::Flags => "Markers   •   Enter moves the playhead there",
            Self::Keys => "Key at the playhead   •   Type a root and a scale, like D Dorian",
            Self::KeyHere => "Key from the playhead on   •   Type a root and a scale",
            Self::Devices => "Devices and containers   •   Enter adds one",
            Self::Panels => "Windows   •   Enter moves the panel with the keys",
            Self::Displays => "Display profiles   •   Enter shows one",
            Self::Ghosts => "Tracks behind the notes   •   Enter shows or hides one",
            Self::Behind => "Sound behind the notes   •   Enter shows that of a track",
            Self::PluginMenu => "Menu   •   Enter does what it says",
            Self::PluginPrograms => "Programs of the plug-in   •   Enter chooses one",
            Self::PluginPresets => "Presets of the plug-in   •   Enter loads one",
            Self::PluginWords => "What the plug-in said, the last first",
            Self::Plugins => "Plug-ins by name, maker or kind   •   Enter adds one here",
            Self::PluginTroubles => "Plug-ins that do not work   •   Enter tries one again",
            Self::Remotes => "Remote pages by name or tag   •   Enter puts the knobs on one",
            Self::RemoteSettings => "Settings for this knob   •   Enter puts it on one",
            Self::PluginFolders => "Folders with plug-ins   •   Enter takes one off the list",
            Self::Patterns(_) => "Patterns of the project   •   Enter puts one into the clip",
            Self::Sources => "Listen to a track, bus or input   •   Enter chooses it",
            Self::Curves => "Automation clips in the library   •   Enter puts one at the playhead",
            Self::Languages => "Languages   •   Enter speaks one",
            Self::LanguageGaps => "What is missing or wrong in the file of this language",
            Self::KeySets => "Sets of shortcuts   •   Enter uses one",
            Self::Pins => "Pin a command   •   Enter puts one on the bar or takes it off",
            Self::PinMenu => "Pinned command   •   Enter does what it says",
        }
    }
    pub fn none(self) -> &'static str {
        match self {
            Self::Recent => "No projects were saved or opened yet",
            Self::Templates => "Save a project as a template first",
            Self::Versions => "Snapshots appear while there are unsaved changes",
            Self::Flags => "Add a marker at the playhead first",
            Self::Patterns(_) => "A pattern is there as soon as a clip has notes or audio",
            _ => "Try fewer letters, or part of another word",
        }
    }
}

impl Studio {
    pub(super) fn show_list(&mut self, scope: Scope) -> Result<()> {
        self.release()?;
        self.hover = None;
        self.desk.editor = None;
        self.palette_open(scope);
        Ok(())
    }
    pub(super) fn list_entries(&self, scope: Scope) -> Vec<Entry> {
        let taking = self.capturing().then_some("Stop recording first");
        let why = taking.or(self.live.running.then_some("Stop the performance first"));
        let entry = |n: usize, name: String, category: String, about: String| Entry {
            name,
            category,
            about,
            keys: String::new(),
            why,
            pick: Pick::Listed(scope, n),
        };
        let s = &self.now.session;
        match scope {
            Scope::All => vec![],
            Scope::History => {
                let (all, at) = self.history();
                let line = |(i, name): (usize, String)| {
                    let about = match i.cmp(&at) {
                        std::cmp::Ordering::Equal => say("The project is here now").to_string(),
                        std::cmp::Ordering::Less => {
                            told!("{what} back", what = arrange::count(at - i, "step"))
                        }
                        _ => told!("{what} ahead, undone", what = arrange::count(i - at, "step")),
                    };
                    entry(i, name, told!("Step {i}", i), about)
                };
                all.into_iter().enumerate().map(line).collect()
            }
            Scope::Recent => {
                let line = |(i, p): (usize, &PathBuf)| {
                    let gone = !p.is_file();
                    let name = p.file_stem().unwrap_or_default().to_string_lossy();
                    let mut e = entry(
                        i,
                        name.into_owned(),
                        say("Project").into(),
                        p.display().to_string(),
                    );
                    e.why = e.why.or(gone.then_some("The file is missing"));
                    e
                };
                self.recent_files().iter().enumerate().map(line).collect()
            }
            Scope::Templates => {
                let own = self.shelf.settings.template.as_ref();
                let line = |(i, (name, path)): (usize, (String, PathBuf))| {
                    let note = match own == Some(&name) {
                        true => say("New projects start with it").into(),
                        false => path.display().to_string(),
                    };
                    entry(i, name, say("Template").into(), note)
                };
                self.templates().into_iter().enumerate().map(line).collect()
            }
            Scope::Versions => {
                let line = |(i, v): (usize, projects::Version)| {
                    let about = told!(
                        "{what}   •   {with}",
                        what = projects::ago(v.time),
                        with = projects::bytes(v.bytes)
                    );
                    entry(i, v.title, say("Snapshot").into(), about)
                };
                self.versions().into_iter().enumerate().map(line).collect()
            }
            Scope::Tracks => {
                let rows = s.outline(true);
                let line = |(i, l): (usize, &session::folders::Line)| {
                    let (name, category, id) = match l.row {
                        Row::Track(i) => {
                            let t = &s.tracks[i].lane;
                            (t.name.clone(), told!("Track {number}", number = i + 1), t.folder)
                        }
                        Row::Folder(k) => {
                            let f = &s.folders[k];
                            (f.name.clone(), say("Folder").into(), f.parent)
                        }
                    };
                    let path = s.folder_path(id);
                    let path = path.iter().filter_map(|id| s.folder(*id));
                    let path: Vec<&str> = path.map(|f| f.name.as_str()).collect();
                    let about = match path.is_empty() {
                        true => say("Select it and scroll to it").into(),
                        false => told!("In {path}", path = path.join(" / ")),
                    };
                    entry(i, name, category, about)
                };
                rows.iter().enumerate().map(line).collect()
            }
            Scope::Flags => {
                let line = |(i, f): (usize, &session::range::Flag)| {
                    let secs = f.frame / RATE as u64;
                    let place = s.position(f.frame);
                    let about = told!("At {place}   •   {secs}:{what:02}", place, secs = secs / 60, what = secs % 60);
                    entry(i, f.name.clone(), told!("Marker {number}", number = i + 1), about)
                };
                s.cues.iter().enumerate().map(line).collect()
            }
            Scope::Curves => {
                let line = |(i, (name, about))| entry(i, name, say("Automation clip").into(), about);
                self.blocks_files()
                    .into_iter()
                    .enumerate()
                    .map(line)
                    .collect()
            }
            Scope::Keys | Scope::KeyHere | Scope::Ghosts | Scope::Behind => {
                self.note_entries(scope, why)
            }
            Scope::Patterns(to) => self.pattern_entries(to),
            Scope::Devices => self.nest_entries(why),
            Scope::KeySets => self.keysets_entries(),
            Scope::Languages | Scope::LanguageGaps => self.languages_entries(scope),
            Scope::Pins | Scope::PinMenu => self.pins_entries(scope),
            Scope::Sources => self.source_entries(why),
            Scope::Panels | Scope::Displays => self.window_entries(scope),
            Scope::Plugins | Scope::PluginTroubles | Scope::PluginFolders => {
                self.plugs_entries(scope, why)
            }
            Scope::Remotes | Scope::RemoteSettings => self.remote_entries(scope),
            _ => self.guest_entries(scope, why),
        }
    }
    /// The row to begin on.
    pub(super) fn list_start(&self, scope: Scope) -> usize {
        match scope {
            Scope::History => self.undo.len(),
            Scope::Tracks => {
                let row = self.focus_row();
                let rows = self.now.session.outline(true);
                rows.iter().position(|l| l.row == row).unwrap_or(0)
            }
            Scope::Flags => {
                let here = self.flag_here();
                here.unwrap_or(0)
            }
            Scope::Keys | Scope::KeyHere => self.note_entry_start(),
            Scope::Patterns(to) => self.pattern_start(to),
            Scope::Devices => self.nest_start(),
            Scope::Sources => self.source_start(),
            Scope::Displays => self.window_entry_start(),
            Scope::KeySets => self.keysets_start(),
            Scope::Languages => self.languages_start(),
            Scope::Remotes | Scope::RemoteSettings => self.remote_entry_start(scope),
            _ => 0,
        }
    }
    /// Use one row of a list, by its place before any search.
    pub(super) fn list_run(&mut self, scope: Scope, n: usize, name: &str) -> Result<()> {
        let gone = "This is no longer available";
        match scope {
            Scope::All => Ok(()),
            Scope::History => self.history_jump(n),
            Scope::Recent => {
                let path = self.recent_files().get(n).context(gone)?.clone();
                self.open_recent(&path)
            }
            Scope::Templates => self.template_open(name),
            Scope::Versions => {
                let all = self.versions();
                let v = all.get(n).filter(|v| v.title == name).context(gone)?;
                let path = v.path.clone();
                self.restore(&path)
            }
            Scope::Tracks => {
                let row = self.now.session.outline(true).get(n).context(gone)?.row;
                // What is folded away comes into view.
                let s = &mut self.now.session;
                let around = match row {
                    Row::Track(i) => s.tracks[i].lane.folder,
                    Row::Folder(k) => s.folders[k].parent,
                };
                for id in s.folder_path(around) {
                    if let Some(f) = s.folder_mut(id) {
                        f.folded = false;
                    }
                }
                self.arrange.filter.clear();
                match row {
                    Row::Track(i) => {
                        self.arrange.folder = None;
                        self.action(Select(i))?;
                    }
                    Row::Folder(k) => self.pick_folder(self.now.session.folders[k].id),
                }
                self.arrange.focus = true;
                self.arrange.on = arrange::On::Tracks;
                self.reveal_row(row);
                self.status = said!("{name} selected", name = known(name));
                Ok(())
            }
            Scope::Flags => {
                let f = self.now.session.cues.get(n).context(gone)?.clone();
                self.flag_go(&f)
            }
            Scope::Curves => self.blocks_load(name),
            Scope::Keys | Scope::KeyHere | Scope::Ghosts | Scope::Behind => {
                self.note_entry_run(scope, n)
            }
            Scope::Patterns(to) => self.pattern_run(to, n, name),
            Scope::Devices => self.nest_run(n),
            Scope::KeySets => self.keysets_run(n, name),
            Scope::Languages | Scope::LanguageGaps => self.languages_run(scope, n),
            Scope::Pins | Scope::PinMenu => self.pins_picked(scope, n),
            Scope::Sources => self.source_run(n, name),
            Scope::Panels | Scope::Displays => self.window_entry_run(scope, n),
            Scope::Plugins | Scope::PluginTroubles | Scope::PluginFolders => {
                self.plugs_run(scope, n, name)
            }
            Scope::Remotes | Scope::RemoteSettings => self.remote_entry_run(scope, n),
            _ => self.guest_entry_run(scope, n, name),
        }
    }
}
