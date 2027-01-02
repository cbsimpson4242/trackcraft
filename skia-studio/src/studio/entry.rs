// SPDX-License-Identifier: GPL-3.0-or-later
//! One line of text typed over the workspace, and questions with a few
//! answers. Whatever needs a name, a value or a decision opens one of them, and
//! gets the text or the answer back. Drawn by `workspace/entry.rs`.
use super::*;
use crate::bridge::Spot;

/// The key that adds a typed amount to every value.
pub const ADD: &str = "+\n";

/// What a text is for.
#[derive(Clone, Debug, PartialEq)]
pub enum What {
    /// Name of the selected clips.
    Clips,
    /// Name of a track, by its place and the name that it had.
    Track(usize, String),
    /// Name of the project.
    Project,
    /// Name of the clip in a slot of a track, or of a scene without one.
    Launch(Option<usize>, usize),
    /// Name of a knob of the page of remote controls, or of the page.
    Remote(bool),
    /// An exclusive message for a plug-in, by its instance.
    Message(u64),
    /// A folder that plug-ins are looked for in.
    PluginFolder,
    /// Name of the chosen events in a clip.
    Events,
    /// Name of a folder, and of its bus.
    Folder(u16),
    /// Name of the marker at this frame.
    Flag(u64),
    /// Shows only tracks that match.
    Filter,
    /// Value of a field of the inspector.
    Field(inspector::Field),
    /// One control of a histogram there, or all three.
    Spread(
        inspector::spread::Of,
        inspector::spread::Value,
        Option<inspector::spread::Dial>,
    ),
    /// Title or author of the project.
    Info(usize),
    /// File of the project.
    SaveAs,
    /// File that a self-contained copy goes to.
    Collect,
    /// Folder that the manual is written to.
    Manual,
    /// Name of a bus.
    Bus(u16),
    /// Name of a knob of the project.
    Knob(usize),
    /// Numbers of a polynomial, by the modulator.
    Numbers(u16),
    /// Tempo in force at a frame.
    Tempo(u64),
    /// Meter in force at a frame, or a new one from its bar on.
    Meter(u64, bool),
    /// Folder that bounces and recordings go to.
    /// Where new files of one sort go, or all of them.
    FolderFor(Option<filing::Sort>),
    /// Names of files for other programs.
    OutNames,
    /// The program that splits audio.
    Splitter,
    /// Stem type of what is selected.
    StemType,
    /// Name of an input or an output of the audio device.
    Port(bool, audio::io::Jack),
    /// Accents of the metronome for bars with so many beats.
    Accents(usize),
    /// Name of the calibration of a device, by the place of its chain.
    Tuning((audio::automation::Owner, session::rig::Way), u16),
    /// The user's own folder for presets, and another one for the browser.
    LibraryFolder,
    MoreFolder,
    /// A folder that projects are looked for in.
    ProjectFolder,
    /// Who is named in new presets.
    Creator,
    /// Name of a device, by the way to its chain.
    Device(session::rig::Way, nest::tree::Item),
    /// Name of a set of shortcuts, or its file.
    KeySet(keysets::Text),
    /// Name of an arrangement of windows. True for another in place of the old.
    Displays(bool),
    /// Network addresses that a controller script may use.
    Allowed(u64),
    /// Text for a setting of a controller script.
    Station(u64, usize),
    /// Port that network control listens at.
    Listen,
    /// Words that a page of remote controls is found by.
    RemoteTags,
    /// Value and time of points in an automation lane, or how often one repeats.
    Strand(strands::Ask),
    /// Time code of the first bar.
    CodeStart,
    /// How often the marked time comes again.
    Rounds,
    /// An expression that a wavetable is made from.
    Formula,
}
pub struct Entry {
    pub what: What,
    pub title: String,
    pub text: String,
    pub note: String,
    /// Suggested text. Typing replaces it and backspace edits it.
    pub fresh: bool,
    /// It may also be an amount to add to several values.
    pub adds: bool,
    limit: usize,
    /// Text to go back to on cancel, where typing works at once.
    before: String,
}

/// What is being decided.
#[derive(Clone, Debug, PartialEq)]
pub enum Matter {
    /// Close a project with changes, by position in the row of tabs.
    Close(usize),
    /// Put the project in place of the file of this name.
    Replace(PathBuf),
    /// Its file was changed by something else.
    Overwrite,
    /// Saving has failed.
    Unsaved,
    /// Bring back what an earlier run has left unsaved.
    Recover,
    /// A file is there that an export would be called like.
    Taken,
    /// Bounce a track for an edit that needs its sound.
    Bounce,
    /// A project of the same name may be the one that is missing.
    Moved(PathBuf, PathBuf),
    /// Move a template to the trash, and delete what is in there.
    Discard(PathBuf),
    EmptyTrash,
    /// New tracks of a kind have no default any more.
    Plain(usize),
    /// Delete a set of shortcuts.
    KeySet(String),
}
pub struct Ask {
    pub matter: Matter,
    pub title: String,
    pub lines: Vec<String>,
    pub choices: Vec<&'static str>,
    pub at: usize,
}

impl Studio {
    pub(super) fn enter(&mut self, what: What, title: &str, text: String, note: &str) {
        let limit = match what {
            What::Collect
            | What::SaveAs
            | What::FolderFor(_)
            | What::Splitter
            | What::Manual
            | What::LibraryFolder
            | What::MoreFolder
            | What::ProjectFolder
            | What::PluginFolder
            | What::Message(_) => 1024,
            What::KeySet(keysets::Text::Write | keysets::Text::Read) => 1024,
            What::KeySet(_) => keymap::sets::LONGEST,
            What::Allowed(_) => 400,
            What::OutNames => 160,
            What::Formula => crate::audio::wavetable::formula::TEXT,
            _ => 80,
        };
        let adds = matches!(what, What::Field(f) if f.adds());
        self.desk.entry = Some(Entry {
            adds,
            before: text.clone(),
            fresh: !text.is_empty(),
            title: title.into(),
            note: note.into(),
            what,
            text,
            limit,
        });
    }
    /// A text is being typed over the workspace.
    pub fn entering(&self) -> bool {
        self.desk.entry.is_some()
    }
    pub(super) fn entry_type(&mut self, text: &str) -> Result<()> {
        let Some(e) = &mut self.desk.entry else {
            return Ok(());
        };
        let new: String = text.chars().filter(|c| !c.is_control()).collect();
        if new.is_empty() {
            return Ok(());
        }
        if std::mem::take(&mut e.fresh) {
            e.text.clear();
        }
        let room = e.limit.saturating_sub(e.text.chars().count());
        e.text.extend(new.chars().take(room));
        self.entry_live();
        Ok(())
    }
    /// Enter, Escape or Backspace, as control characters.
    pub(super) fn entry_key(&mut self, key: &str) -> Result<()> {
        let Some(e) = &mut self.desk.entry else {
            return Ok(());
        };
        match key {
            "\u{8}" => {
                e.fresh = false;
                e.text.pop();
                self.entry_live();
                Ok(())
            }
            "\u{1b}" => {
                let e = self.desk.entry.take().unwrap();
                if e.what == What::Filter {
                    self.arrange.filter = e.before;
                    self.arrange_refresh();
                }
                self.status = "Cancelled".into();
                Ok(())
            }
            key => {
                let add = key == ADD && e.adds;
                // What is suggested is a value, not an amount.
                ensure!(!add || !e.fresh, "Type an amount first");
                // A refused text stays for another try.
                let e = self.desk.entry.take().unwrap();
                let done = match e.what {
                    What::Field(f) if add => self.inspect_added(f, e.text.trim()),
                    _ => self.entry_done(&e.what, e.text.trim()),
                };
                if done.is_err() && self.desk.entry.is_none() {
                    self.desk.entry = Some(e);
                }
                done
            }
        }
    }
    /// The filter works while it is typed.
    fn entry_live(&mut self) {
        let Some(e) = &self.desk.entry else { return };
        if e.what == What::Filter {
            self.arrange.filter = e.text.trim().to_lowercase();
            self.first = 0;
            self.arrange_refresh();
        }
    }
    fn entry_done(&mut self, what: &What, text: &str) -> Result<()> {
        match what {
            What::Clips => self.arrange_name(text),
            What::Track(i, old) => self.track_named(*i, old, text),
            What::Project => self.project_named(text),
            What::Launch(track, j) => self.grid_rename(*track, *j, text),
            What::Remote(knob) => self.remote_rename(*knob, text),
            What::Message(uid) => self.guest_send(*uid, text),
            What::PluginFolder => self.plugs_add_folder(&names::expand(text)?),
            What::Events => self.events_named(text),
            What::Folder(id) => self.folder_name(*id, text),
            What::Flag(at) => self.flag_name(*at, text),
            What::Filter => {
                self.status = match self.arrange.filter.is_empty() {
                    true => "All tracks shown".into(),
                    false => format!("Tracks with \"{text}\"   •   Clear the filter to see all"),
                };
                Ok(())
            }
            What::Field(f) => self.inspect_typed(*f, text),
            What::Spread(of, v, dial) => self.spread_typed((*of, *v), *dial, text),
            What::Info(n) => self.info_set(*n, text),
            What::Collect => self.collect(text),
            What::Manual => self.help_write(text),
            What::SaveAs => self.save_named(text),
            What::Bus(id) => self.bus_name(*id, text),
            What::Knob(k) => self.sway_knob_name(*k, text),
            What::Numbers(id) => self.sway_numbers(*id, text),
            What::Tempo(at) => self.tempo_typed(*at, text),
            What::Meter(at, new) => self.meter_typed(*at, *new, text),
            What::CodeStart => self.code_start_typed(text),
            What::FolderFor(of) => self.folder_typed(*of, text),
            What::OutNames => self.out_names_set(text),
            What::Splitter => self.split_program_set(text),
            What::StemType => self.stem_typed(text),
            What::Port(input, jack) => self.port_named(*input, *jack, text),
            What::Accents(meter) => self.click_typed(*meter, text),
            What::Tuning(place, id) => self.tuning_named(*place, *id, text),
            What::LibraryFolder => self.library_choose(text),
            What::MoreFolder => self.folder_add(text),
            What::ProjectFolder => self.start_add_folder(text),
            What::Creator => self.creator_set(text),
            What::Device(way, item) => self.nest_name(*way, *item, text),
            What::KeySet(what) => self.keysets_typed(*what, text),
            What::Displays(again) => self.profile_named(*again, text),
            What::Allowed(_) | What::Station(..) | What::Listen => self.station_typed(what, text),
            What::Strand(ask) => self.strand_typed(*ask, text),
            What::RemoteTags => self.remote_tag(text),
            What::Rounds => self.marked_repeat(text),
            What::Formula => self.tables_typed(text),
        }
    }

    pub(super) fn ask(&mut self, ask: Ask) {
        (self.desk.palette, self.desk.choices) = (None, None);
        self.desk.editor = None;
        self.desk.entry = None;
        self.desk.ask = Some(ask);
    }
    pub(super) fn ask_step(&mut self, step: commands::Step) -> Result<()> {
        use commands::Step;
        let Some(a) = &mut self.desk.ask else {
            return Ok(());
        };
        let n = a.choices.len() as i32;
        match step {
            Step::Move(d) | Step::Focus(d) | Step::Across(d) => {
                a.at = (a.at as i32 + d).rem_euclid(n) as usize
            }
            Step::First => a.at = 0,
            Step::Last => a.at = n as usize - 1,
            Step::Accept => return self.answer(self.desk.ask.as_ref().map_or(0, |a| a.at)),
            Step::Close => {
                self.desk.ask = None;
                self.filing_drop();
                self.closing = false;
                self.status = "Cancelled".into();
            }
            _ => {}
        }
        Ok(())
    }
    /// A click on a text field or a question.
    pub(super) fn entry_press(&mut self, spot: Spot, d: i32) -> Result<()> {
        if self.desk.ask.is_some() {
            return match spot {
                Spot::Choice(n) if d > 0 => self.answer(n as usize),
                _ => Ok(()),
            };
        }
        match spot {
            Spot::Choice(0) if d > 0 => self.entry_key("\n"),
            Spot::Choice(2) if d > 0 => self.entry_key(ADD),
            Spot::Choice(_) | Spot::Backdrop if d > 0 => self.entry_key("\u{1b}"),
            _ => Ok(()),
        }
    }
    fn answer(&mut self, n: usize) -> Result<()> {
        let Some(a) = self.desk.ask.take() else {
            return Ok(());
        };
        match a.matter {
            Matter::Close(tab) => self.close_answer(tab, n),
            Matter::Recover => self.recover_answer(n),
            Matter::Bounce => self.bounce_answer(n),
            Matter::Taken => self.taken_answer(a.choices.get(n).copied().unwrap_or("Cancel")),
            Matter::Moved(was, to) => self.moved_answer(was, to, n),
            Matter::Discard(path) => self.discard_answer(&path, n),
            Matter::EmptyTrash => self.trash_answer(n),
            Matter::Plain(k) => self.plain_answer(k, n),
            Matter::KeySet(name) => self.keysets_answer(&name, n),
            other => self.save_answer(&other, n),
        }
    }
}
