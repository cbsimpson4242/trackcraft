// SPDX-License-Identifier: GPL-3.0-or-later
//! The one list of everything the user can do, with its name, description,
//! place and default keys. Key presses, the command palette, the shortcuts
//! page, the F8 list, hints and the exported key list all read it.
//!
//! To give a new page or editor its keys:
//! 1. add a variant to `Context` and its line in `Context::name` and `how`,
//! 2. return it from `Studio::layers_below` while its keys apply,
//! 3. add a section of rows, one per action, called from `build`.
//!
//! `Run::Call` takes any function of `Studio`, so a row needs no new types.
//! An editor with key actions of its own, like the piano roll and the clip
//! launcher, has a variant of `Run` for them instead: `Studio::key` passes held
//! keys on, `Studio::perform` runs one from the palette, and `blocked_in` says
//! why it cannot run now.
use super::{
    clip::{self, Key as Audio, Knob as Dial, Slices},
    controls::{self, Sheet},
    device::Key as Points,
    envelope::{Control, Key as Curves, Part as Piece},
    keymap::{Chord, Keymap, ALT, ANY, CTRL, SHIFT},
    launch::{Key as Clips, Knob},
    patch::{Key as Nodes, SETTINGS as WHOLE},
    roll::{Key as Note, Way},
    *,
};
use crate::bridge::Tab as Page;
use anyhow::Context as _;
use sdl2::keyboard::Keycode;
use std::{borrow::Cow, collections::HashMap, sync::OnceLock};

/// Where a key works. Contexts in force are searched in the order given by
/// `Studio::layers`, and `Global` comes last.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Context {
    Global,
    Notes,
    Launcher,
    Curve,
    /// The editor of an audio clip.
    Audio,
    /// The graph of the device page.
    Device,
    /// The row of devices on the Devices tab.
    Devices,
    /// Nodes and cables on the patch canvas.
    Canvas,
    Library,
    /// Controls of one tool page.
    Sheet(Sheet),
    // Fixed keys of text fields and lists.
    Text,
    /// The list that finds a parameter to automate.
    Chooser,
    /// The lists of modules, patches and clips on the patch canvas.
    Modules,
    List,
}
impl Context {
    pub fn name(self) -> &'static str {
        match self {
            Self::Global => "Everywhere",
            Self::Notes => "Piano roll",
            Self::Launcher => "Clip launcher",
            Self::Curve => "Automation page",
            Self::Audio => "Audio clip editor",
            Self::Device => "Device graph",
            Self::Devices => "Devices tab",
            Self::Canvas => "Patch canvas",
            Self::Library => "Library list",
            Self::Sheet(s) => s.name(),
            Self::Text => "Text fields",
            Self::Chooser => "Parameter list",
            Self::Modules => "Lists on the patch canvas",
            Self::List => "Palette and shortcuts",
        }
    }
    /// How to get there, shown beside actions that need it.
    fn how(self) -> &'static str {
        match self {
            Self::Global => "Not available now",
            Self::Notes => "Open Notes on a track with an instrument first",
            Self::Launcher => "Open the clip launcher first",
            Self::Curve => "Open the automation page first",
            Self::Audio => "Open Notes on an audio clip first",
            Self::Device => "Open a device with points in its graph first",
            Self::Devices => "Open the Devices tab first",
            Self::Canvas => "Open the patch canvas first",
            Self::Library => "Open the library first",
            Self::Sheet(_) => "Open its page first",
            Self::Text | Self::Chooser | Self::Modules | Self::List => "Only while typing",
        }
    }
    /// These keys cannot be changed, so typing and Esc always work.
    pub fn fixed(self) -> bool {
        matches!(
            self,
            Self::Text | Self::Chooser | Self::Modules | Self::List
        )
    }
    /// A key that keeps its meaning elsewhere while this list takes the text:
    /// pages and files stay in reach of the parameter list.
    pub fn passes(self, chord: Chord) -> bool {
        let page = (i32::from(Keycode::F1)..=i32::from(Keycode::F12)).contains(&chord.key.into());
        self == Self::Chooser && (chord.mods & CTRL != 0 || page)
    }
}

/// Keys of the palette and the shortcuts page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Move(i32),
    Leaf(i32),
    First,
    Last,
    Across(i32),
    Focus(i32),
    Accept,
    Other,
    Erase,
    Wipe,
    Clear,
    Reset,
    FindKey,
    Close,
}

#[derive(Clone, Copy)]
pub enum Run {
    /// The same action a button gives.
    Do(Action),
    Note(Note),
    /// A key of the automation page, or of its parameter list.
    Curve(Curves),
    /// A key of the audio clip editor.
    Wave(Audio),
    /// A key of the device page or of the row of devices.
    Device(Points),
    /// A key of the patch canvas, or of a list on it.
    Patch(Nodes),
    /// A key of the clip launcher.
    Grid(Clips),
    /// A setting under the launcher's grid. 1 raises, -1 lowers.
    Knob(Knob, i32),
    Call(fn(&mut Studio) -> Result<()>),
    /// A control on a tool page, by heading and label. 1 raises, -1 lowers.
    Control(Sheet, &'static str, &'static str, i32),
    Text(&'static str),
    List(Step),
}

pub struct Command {
    /// Stored in the user's shortcut file. Never change or reuse one.
    pub id: Cow<'static, str>,
    pub name: Cow<'static, str>,
    pub about: Cow<'static, str>,
    pub category: &'static str,
    pub context: Context,
    pub defaults: Vec<Chord>,
    /// Modifiers a default key ignores when nothing else uses them.
    pub loose: u8,
    /// Runs again while its key is held.
    pub repeats: bool,
    /// Works inside text fields and lists too.
    pub typing: bool,
    pub run: Run,
    /// Why the action cannot run now, beyond what its kind already tells.
    when: Option<fn(&Studio) -> Option<&'static str>>,
}
impl Command {
    fn loose(&mut self, mods: u8) -> &mut Self {
        self.loose = mods;
        self
    }
    fn repeats(&mut self) -> &mut Self {
        self.repeats = true;
        self
    }
    fn typing(&mut self) -> &mut Self {
        self.typing = true;
        self
    }
    fn when(&mut self, why: fn(&Studio) -> Option<&'static str>) -> &mut Self {
        self.when = Some(why);
        self
    }
}

pub struct Registry {
    pub list: Vec<Command>,
    ids: HashMap<&'static str, usize>,
}
impl Registry {
    pub fn find(&self, id: &str) -> Option<usize> {
        self.ids.get(id).copied()
    }
    pub fn categories(&self) -> Vec<&'static str> {
        let mut all: Vec<_> = self.list.iter().map(|c| c.category).collect();
        all.dedup();
        all
    }
}
/// Position of an action that must exist. Used by buttons and tests.
pub fn index(id: &str) -> usize {
    registry().find(id).expect("a registered action")
}
pub fn registry() -> &'static Registry {
    static ALL: OnceLock<Registry> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut rows = Rows {
            list: vec![],
            category: "",
            context: Context::Global,
            loose: 0,
        };
        build(&mut rows);
        // The registry lives as long as the program, and so may its ids.
        let mut ids = HashMap::new();
        for (i, c) in rows.list.iter_mut().enumerate() {
            let id: &'static str = match &c.id {
                Cow::Borrowed(id) => id,
                Cow::Owned(id) => Box::leak(id.clone().into_boxed_str()),
            };
            c.id = Cow::Borrowed(id);
            assert!(ids.insert(id, i).is_none(), "{id} is registered twice");
        }
        Registry {
            list: rows.list,
            ids,
        }
    })
}

struct Rows {
    list: Vec<Command>,
    category: &'static str,
    context: Context,
    loose: u8,
}
impl Rows {
    /// Rows that follow belong to this category and context. A default key
    /// still works with the `loose` modifiers held.
    fn section(&mut self, category: &'static str, context: Context, loose: u8) {
        (self.category, self.context, self.loose) = (category, context, loose);
    }
    fn add(
        &mut self,
        id: &'static str,
        keys: &[&str],
        name: &'static str,
        about: &'static str,
        run: Run,
    ) -> &mut Command {
        let chord = |k: &&str| Chord::parse(k).unwrap_or_else(|| panic!("{id}: bad key {k}"));
        self.list.push(Command {
            id: id.into(),
            name: name.into(),
            about: about.into(),
            category: self.category,
            context: self.context,
            defaults: keys.iter().map(chord).collect(),
            loose: self.loose,
            repeats: false,
            typing: false,
            run,
            when: None,
        });
        self.list.last_mut().unwrap()
    }
}
fn build(r: &mut Rows) {
    transport(r);
    files(r);
    editing(r);
    tracks(r);
    views(r);
    pages(r);
    controllers(r);
    focus(r);
    help(r);
    notes(r);
    launcher(r);
    curve(r);
    audio(r);
    devices(r);
    canvas(r);
    library(r);
    page_controls(r);
    fixed(r);
}

const SHIFT_ALT: u8 = SHIFT | ALT;
#[rustfmt::skip]
fn transport(r: &mut Rows) {
    use Run::Do;
    r.section("Transport", Context::Global, SHIFT_ALT);
    r.add("transport.play", &["Space"], "Play or pause", "Start at the playhead, or pause there", Do(Play));
    r.add("transport.stop", &["Home"], "Stop and rewind", "Stop and return to the start of the song", Do(Stop));
    r.add("transport.record", &["R"], "Record audio", "Start or finish a take on new tracks", Do(Record));
    r.add("transport.loop", &["L"], "Loop", "Repeat the arrangement while playing", Do(Loop));
    r.add("transport.click", &["Ctrl+Shift+M"], "Metronome", "Hear every beat while playing. It stays out of exports", Run::Call(Studio::toggle_click));
}
#[rustfmt::skip]
fn files(r: &mut Rows) {
    use Run::{Call, Do};
    r.section("Files", Context::Global, SHIFT_ALT);
    r.add("file.new", &["Ctrl+N"], "New session", "Start an empty session. Save first if there are changes", Do(New));
    r.add("file.browse", &["Ctrl+I", "Ctrl+O"], "Open or import", "Browse for sessions, audio and MIDI files", Do(Browse));
    r.add("file.save", &["Ctrl+S"], "Save a copy", "Write a new session file in Music/TrackCraft/Skia", Do(Save));
    r.add("file.save-as", &["Ctrl+Shift+S"], "Save as", "Choose a name or full path for the session file", Call(|a| a.library_open(1)))
        .when(prompts);
    r.add("file.export", &["Ctrl+E"], "Export master", "Render the song with the settings of the export page", Do(Export));
    r.add("file.export-options", &["Ctrl+Shift+E"], "Export and loudness options", "Choose range, format, loudness and tails, or measure the song", Call(Studio::open_mastering))
        .when(recording_or_live);
    r.add("file.library", &["Ctrl+B"], "Open the library", "Search samples, MIDI files and projects", Call(|a| a.library_open(0)))
        .when(prompts);
    r.add("file.rename-project", &["Ctrl+Shift+F2"], "Rename project", "Change the project name. Save as then suggests it", Call(|a| a.library_open(3)))
        .when(prompts);
}
#[rustfmt::skip]
fn editing(r: &mut Rows) {
    use Run::{Call, Do};
    r.section("Edit", Context::Global, SHIFT_ALT);
    r.add("edit.undo", &["Ctrl+Z"], "Undo", "Take back the last change", Do(Undo));
    r.add("edit.redo", &["Ctrl+Shift+Z", "Ctrl+Y"], "Redo", "Bring back the last change taken back", Do(Redo));
    r.add("edit.split", &["S"], "Split clip", "Cut the selected clip at the playhead", Do(Split));
    r.add("edit.duplicate", &["Ctrl+D"], "Duplicate clip", "Repeat the selected clip right after itself", Do(Duplicate));
    r.add("edit.delete", &["Delete", "Backspace"], "Delete clip", "Delete the selected clip. A track keeps at least one", Do(Delete));
    r.add("edit.snap", &["G"], "Snap to grid", "Hold clip and note edits to the grid", Do(Snap));
    r.add("edit.next-clip", &[], "Select next clip", "Select the following clip on this track", Call(|a| a.step_clip(1)))
        .when(|a| recording_or_live(a).or_else(|| a.clip_beside(1).is_none().then_some("There is no later clip")));
    r.add("edit.previous-clip", &[], "Select previous clip", "Select the clip before this one", Call(|a| a.step_clip(-1)))
        .when(|a| recording_or_live(a).or_else(|| a.clip_beside(-1).is_none().then_some("There is no earlier clip")));
}
#[rustfmt::skip]
fn tracks(r: &mut Rows) {
    use Run::Call;
    fn some_track(a: &Studio) -> Option<&'static str> {
        a.now.session.tracks.is_empty().then_some(NO_TRACKS)
    }
    fn mixable(a: &Studio) -> Option<&'static str> {
        some_track(a).or_else(|| a.capturing().then_some(TAKING))
    }
    r.section("Track", Context::Global, SHIFT_ALT);
    r.add("track.rename", &["Ctrl+F2"], "Rename track", "Change the name of the selected track", Call(|a| a.library_open(2)))
        .when(|a| prompts(a).or_else(|| some_track(a)));
    r.add("track.bounce", &["Ctrl+Shift+B"], "Bounce track to audio", "Print the track and its effects to a new track, and mute this one", Call(Studio::bounce_track))
        .when(|a| {
            recording_or_live(a)
                .or_else(|| some_track(a))
                .or_else(|| a.busy().then_some(BUSY))
        });
    r.add("track.next", &[], "Select next track", "Select the track below and scroll to it", Call(|a| a.step_track(1)))
        .when(mixable);
    r.add("track.previous", &[], "Select previous track", "Select the track above and scroll to it", Call(|a| a.step_track(-1)))
        .when(mixable);
    r.add("track.mute", &[], "Mute track", "Silence the selected track, or bring it back", Call(|a| a.action(Mute(a.now.track))))
        .when(mixable);
    r.add("track.solo", &[], "Solo track", "Hear only the selected track and other solos", Call(|a| a.action(Solo(a.now.track))))
        .when(mixable);
}
#[rustfmt::skip]
fn views(r: &mut Rows) {
    use Run::Do;
    r.section("View", Context::Global, ANY);
    r.add("view.zoom-in", &["+", "="], "Zoom in", "Show less time in the arrangement", Do(ZoomIn));
    r.add("view.zoom-out", &["-"], "Zoom out", "Show more time in the arrangement", Do(ZoomOut));
    r.add("view.fit", &["F"], "Fit arrangement", "Show the whole song", Do(Fit)).loose(SHIFT_ALT);
    r.add("view.left", &["Left"], "Scroll left", "Move the view earlier in the song", Do(Previous));
    r.add("view.right", &["Right"], "Scroll right", "Move the view later in the song", Do(Next));
    r.add("view.up", &["Up"], "Scroll tracks up", "Show earlier tracks", Do(ScrollUp));
    r.add("view.down", &["Down"], "Scroll tracks down", "Show later tracks", Do(ScrollDown));
}
#[rustfmt::skip]
fn pages(r: &mut Rows) {
    use Run::{Call, Do};
    let tools = |n| Do(Tab(Page::Tools(n)));
    r.section("Go to", Context::Global, SHIFT_ALT);
    r.add("go.devices", &["1"], "Go to Devices", "Effects of the selected track", Do(Tab(Page::Devices)));
    r.add("go.mixer", &["2"], "Go to Mixer", "Faders, pan and meters of every track", Do(Tab(Page::Mixer)));
    r.add("go.notes", &["3"], "Go to Notes", "Piano roll of the selected track, or the editor of its audio clip", Do(Tab(Page::Notes)));
    r.add("go.session", &["F1"], "Go to Session page", "Files, audio devices, tempo and export", tools(0));
    r.add("go.takes", &["F2"], "Go to Takes page", "Recording, punch points, inputs and warp anchors", tools(1));
    r.add("go.clip", &["F3"], "Go to Clip page", "Slip, fades, comping, stretch and track edits", tools(2));
    r.add("go.stretch", &[], "Go to stretch markers", "Warp markers, pitch and tempo of the selected audio clip", Call(|a| a.open_sheet(Sheet::Stretch)));
    r.add("go.midi", &["F4"], "Go to MIDI page", "Sequences, instruments, MIDI input and learning", tools(3));
    r.add("go.note-effects", &["Ctrl+F4"], "Go to note effects", "Arpeggiator, chords, echo, operators and groove", Call(Studio::open_note_effects))
        .when(|a| a.midi_recording().then_some(TAKING));
    r.add("go.instrument", &["Shift+F4"], "Go to instrument pages", "Sound settings, pads, samples and presets of this track's instrument", Call(Studio::open_instrument))
        .when(|a| a.midi_recording().then_some(TAKING).or_else(|| a.unplayed()));
    r.add("go.ports", &["Ctrl+F9"], "Go to MIDI ports", "Every port with its roles, MPE zones and controller profile", Call(|a| a.open_control(control::pages::Kind::Ports)))
        .when(|a| a.midi_recording().then_some(TAKING));
    r.add("go.mappings", &["Ctrl+F5"], "Go to mappings", "Knobs, faders and buttons that move parameters", Call(|a| a.open_control(control::pages::Kind::Mappings)))
        .when(|a| a.midi_recording().then_some(TAKING));
    r.add("go.remotes", &["Ctrl+F7"], "Go to remote controls", "Eight knobs for the device in focus, page by page", Call(|a| a.open_control(control::pages::Kind::Remote)))
        .when(|a| a.midi_recording().then_some(TAKING));
    r.add("go.track-midi", &["Ctrl+F3"], "Go to track MIDI", "Where the notes of this track come from, and an instrument outside that plays them", Call(|a| a.open_control(control::pages::Kind::Track)))
        .when(|a| a.midi_recording().then_some(TAKING));
    r.add("go.launch", &["F5"], "Go to Launch page", "Scenes, slot length, follow actions, MIDI pads and clock", tools(4));
    r.add("go.mix", &["F6"], "Go to Mix page", "Groups, room send, automation, inserts and plug-ins", tools(5));
    r.add("go.routing", &["Ctrl+F6"], "Go to buses and sends", "Buses, sends, sidechains, bus effects and meters", Call(Studio::open_routing));
    r.add("go.sound", &["F7"], "Go to Sound page", "Sound modules, modulation, LFOs and presets", tools(6));
    r.add("go.device", &[], "Go to Device page", "Graph and every setting of the chosen device of this track", Call(|a| {
        let (at, _) = a.sound_at();
        a.open_device(at)
    }))
        .when(|a| a.now.session.tracks.is_empty().then_some(NO_TRACKS));
    r.add("go.help", &["F8"], "Go to Help page", "The most used actions and their keys", tools(7));
    r.add("go.time", &["F9"], "Go to Time page", "Tempo and meter sections, stored workspaces and recovery", tools(8));
    r.add("go.launcher", &["F10"], "Go to clip launcher", "Grid of clips and scenes", tools(9));
    r.add("go.automation", &["F11"], "Go to automation page", "Curves for every parameter of a track, a clip or a bus", tools(10));
    r.add("go.automate", &["A"], "Automate focused control", "Show the curve of the control with the focus, or choose a parameter", Do(Auto(Piece::Focused)));
    r.add("go.patch", &["F12"], "Go to Patch page", "Canvas of nodes and cables for modular instruments and effects", tools(11));
}
#[rustfmt::skip]
fn controllers(r: &mut Rows) {
    use Run::Call;
    fn devices(a: &Studio) -> Option<&'static str> {
        let t = a.now.session.tracks.get(a.now.track);
        match t {
            None => Some(NO_TRACKS),
            Some(t) => control::remote::places(&t.lane).is_empty().then_some("This track has no devices"),
        }
    }
    r.section("Controllers", Context::Global, 0);
    r.add("midi.panic", &["Ctrl+Shift+P"], "All notes off", "Let go of every note, here and on instruments outside", Call(Studio::panic));
    r.add("remote.next-page", &[], "Next remote page", "Put the eight knobs on the next page of the device", Call(|a| a.remote_turn(1))).when(devices);
    r.add("remote.previous-page", &[], "Previous remote page", "Put the eight knobs on the page before", Call(|a| a.remote_turn(-1))).when(devices);
    r.add("remote.next-device", &[], "Next remote device", "Put the eight knobs on the next device of the track", Call(|a| a.remote_device(1))).when(devices);
    r.add("remote.previous-device", &[], "Previous remote device", "Put the eight knobs on the device before", Call(|a| a.remote_device(-1))).when(devices);
    r.add("remote.take", &["Ctrl+Shift+R"], "Add focused control to remotes", "Put the control with the focus on a free knob of its device", Call(Studio::remote_take))
        .when(|a| recording_or_live(a).or_else(|| a.focused_parameter().is_none().then_some("Move the focus to a control with a parameter first")));
    r.add("control.learn", &["Ctrl+L"], "Learn focused control", "Bind the next knob that moves to the control with the focus", Call(Studio::learn_focused))
        .when(|a| a.focused_parameter().is_none().then_some("Move the focus to a control with a parameter first")
            .or_else(|| (!a.midi_ready_to_learn()).then_some("Choose a MIDI input on F4 first")));
}
#[rustfmt::skip]
fn focus(r: &mut Rows) {
    use Run::Do;
    r.section("Tool pages", Context::Global, ALT);
    r.add("focus.next", &["Tab"], "Next control", "Move the focus to the next control on a tool page", Do(Focus(1)));
    r.add("focus.previous", &["Shift+Tab"], "Previous control", "Move the focus to the control before", Do(Focus(-1)));
    r.add("focus.raise", &["Enter", "Keypad Enter"], "Raise focused control", "Use the control with the focus, like a left click", Do(Activate(1)));
    r.add("focus.lower", &["Shift+Enter", "Shift+Keypad Enter"], "Lower focused control", "Lower the control with the focus, like a right click", Do(Activate(-1)));
}
#[rustfmt::skip]
fn help(r: &mut Rows) {
    use Run::Call;
    r.section("Help", Context::Global, 0);
    r.add("help.palette", &["Ctrl+K", "Ctrl+Enter", "Ctrl+Keypad Enter"], "Command palette", "Find and run any action, control, track, marker or scene by name", Call(Studio::toggle_palette))
        .typing();
    r.add("help.shortcuts", &["Ctrl+F8"], "Shortcuts", "See every shortcut and change it", Call(Studio::toggle_shortcuts))
        .typing();
    r.add("help.explain", &["Ctrl+F1"], "What does this do?", "Show a card about the control under the pointer or focus", Call(Studio::toggle_explain));
    r.add("help.notes", &[], "Piano roll key list", "Open Notes with the list of its keys", Call(|a| {
        a.action(Tab(Page::Notes))?;
        a.midi.roll.help = true;
        Ok(())
    }));
    r.add("help.launcher", &[], "Clip launcher key list", "Open the clip launcher with the list of its keys", Call(|a| {
        a.action(Tab(Page::Tools(9)))?;
        a.live.help = true;
        Ok(())
    }));
    r.add("help.patch", &[], "Patch canvas key list", "Open the patch canvas with the list of its keys", Call(|a| {
        ensure!(!a.now.session.tracks.is_empty(), NO_TRACKS);
        a.action(Tab(Page::Tools(11)))?;
        (a.patch.list, a.patch.help) = (false, true);
        Ok(())
    }))
        .when(|a| a.now.session.tracks.is_empty().then_some(NO_TRACKS));
    r.add("help.automation", &[], "Automation key list", "Open the automation page with the list of its keys", Call(|a| {
        ensure!(!a.now.session.tracks.is_empty(), NO_TRACKS);
        a.action(Tab(Page::Tools(10)))?;
        a.envelope.help = true;
        Ok(())
    }))
        .when(|a| a.now.session.tracks.is_empty().then_some(NO_TRACKS));
    r.add("help.audio", &[], "Audio clip key list", "Open the editor of the selected audio clip with the list of its keys", Call(|a| {
        ensure!(a.wave_clip().is_some(), "Select an audio clip first");
        a.action(Tab(Page::Notes))?;
        a.wave.help = true;
        Ok(())
    }))
        .when(|a| a.wave_clip().is_none().then_some("Select an audio clip first"));
    r.add("help.write-keys", &[], "Write key list", "Save every action and its keys as a Markdown file in Music/TrackCraft/Skia", Call(Studio::write_key_list));
}

#[rustfmt::skip]
fn notes(r: &mut Rows) {
    use Run::Note as N;
    let here = Context::Notes;
    r.section("Notes: find and select", here, 0);
    r.add("notes.left", &["Left"], "Note cursor left", "Move the note cursor one grid step earlier", N(Note::Cursor(-1, 0)));
    r.add("notes.right", &["Right"], "Note cursor right", "Move the note cursor one grid step later", N(Note::Cursor(1, 0)));
    r.add("notes.up", &["Up"], "Note cursor up", "Move the note cursor up a semitone", N(Note::Cursor(0, 1)));
    r.add("notes.down", &["Down"], "Note cursor down", "Move the note cursor down a semitone", N(Note::Cursor(0, -1)));
    r.add("notes.octave-up", &["Page Up"], "Note cursor up an octave", "Move the note cursor up twelve semitones", N(Note::Cursor(0, 12)));
    r.add("notes.octave-down", &["Page Down"], "Note cursor down an octave", "Move the note cursor down twelve semitones", N(Note::Cursor(0, -12)));
    r.add("notes.start", &["Ctrl+Home"], "Note cursor to start", "Move the note cursor to the first step", N(Note::Edge(false)));
    r.add("notes.end", &["Ctrl+End"], "Note cursor to end", "Move the note cursor to the last step", N(Note::Edge(true)));
    r.add("notes.next", &["Tab"], "Select next note", "Select the next note and hear it", N(Note::Pick(1)));
    r.add("notes.previous", &["Shift+Tab"], "Select previous note", "Select the note before and hear it", N(Note::Pick(-1)));
    r.add("notes.join-next", &["N"], "Add next note to selection", "Keep the selection and add the next note", N(Note::Join(1)));
    r.add("notes.join-previous", &["Shift+N"], "Add previous note to selection", "Keep the selection and add the note before", N(Note::Join(-1)));
    r.add("notes.extend-left", &["Shift+Left"], "Select area to the left", "Stretch the selected area one step earlier", N(Note::Extend(-1, 0)));
    r.add("notes.extend-right", &["Shift+Right"], "Select area to the right", "Stretch the selected area one step later", N(Note::Extend(1, 0)));
    r.add("notes.extend-up", &["Shift+Up"], "Select area upward", "Stretch the selected area up a semitone", N(Note::Extend(0, 1)));
    r.add("notes.extend-down", &["Shift+Down"], "Select area downward", "Stretch the selected area down a semitone", N(Note::Extend(0, -1)));
    r.add("notes.extend-octave-up", &["Shift+Page Up"], "Select area up an octave", "Stretch the selected area up twelve semitones", N(Note::Extend(0, 12)));
    r.add("notes.extend-octave-down", &["Shift+Page Down"], "Select area down an octave", "Stretch the selected area down twelve semitones", N(Note::Extend(0, -12)));
    r.add("notes.toggle", &["Shift+Enter", "Shift+Keypad Enter"], "Select or skip this note", "Add the note at the cursor to the selection, or take it out", N(Note::Toggle));
    r.add("notes.all", &["Ctrl+A"], "Select all notes", "Select every note in the sequence", N(Note::All));
    r.add("notes.clear", &["Esc"], "Select no notes", "Cancel a drag or close the key list, or else clear the selection", N(Note::Escape)).loose(SHIFT);

    r.section("Notes: edit", here, 0);
    r.add("notes.insert", &["Enter", "Keypad Enter"], "Add note", "Add a note at the note cursor", N(Note::Insert));
    r.add("notes.delete", &["Delete", "Backspace"], "Delete notes", "Delete the selected notes", N(Note::Delete)).loose(SHIFT);
    r.add("notes.nudge-left", &["Ctrl+Left"], "Move notes earlier", "Move the selected notes one grid step earlier", N(Note::Nudge(-1)));
    r.add("notes.nudge-right", &["Ctrl+Right"], "Move notes later", "Move the selected notes one grid step later", N(Note::Nudge(1)));
    r.add("notes.fine-left", &["Ctrl+Shift+Left"], "Move notes slightly earlier", "Move the selected notes 5 ticks earlier", N(Note::NudgeFine(-1)));
    r.add("notes.fine-right", &["Ctrl+Shift+Right"], "Move notes slightly later", "Move the selected notes 5 ticks later", N(Note::NudgeFine(1)));
    r.add("notes.transpose-up", &["Ctrl+Up"], "Transpose up", "Move the selected notes up a semitone", N(Note::Transpose(1)));
    r.add("notes.transpose-down", &["Ctrl+Down"], "Transpose down", "Move the selected notes down a semitone", N(Note::Transpose(-1)));
    r.add("notes.transpose-octave-up", &["Ctrl+Shift+Up"], "Transpose up an octave", "Move the selected notes up twelve semitones", N(Note::Transpose(12)));
    r.add("notes.transpose-octave-down", &["Ctrl+Shift+Down"], "Transpose down an octave", "Move the selected notes down twelve semitones", N(Note::Transpose(-12)));
    r.add("notes.shorten", &["Alt+Left"], "Shorten notes", "Shorten the selected notes by a grid step", N(Note::Length(-1)));
    r.add("notes.lengthen", &["Alt+Right"], "Lengthen notes", "Lengthen the selected notes by a grid step", N(Note::Length(1)));
    r.add("notes.shorten-fine", &["Alt+Shift+Left"], "Shorten notes slightly", "Shorten the selected notes by 5 ticks", N(Note::LengthFine(-1)));
    r.add("notes.lengthen-fine", &["Alt+Shift+Right"], "Lengthen notes slightly", "Lengthen the selected notes by 5 ticks", N(Note::LengthFine(1)));
    r.add("notes.louder", &["Alt+Up"], "Raise velocity", "Raise the velocity of the selected notes by 8", N(Note::Velocity(8)));
    r.add("notes.softer", &["Alt+Down"], "Lower velocity", "Lower the velocity of the selected notes by 8", N(Note::Velocity(-8)));
    r.add("notes.louder-fine", &["Alt+Shift+Up"], "Raise velocity slightly", "Raise the velocity of the selected notes by 1", N(Note::Velocity(1)));
    r.add("notes.softer-fine", &["Alt+Shift+Down"], "Lower velocity slightly", "Lower the velocity of the selected notes by 1", N(Note::Velocity(-1)));
    r.add("notes.ramp", &["V"], "Velocity ramp", "Draw a line from the first selected velocity to the last", N(Note::Ramp)).loose(SHIFT);
    r.add("notes.duplicate", &["Ctrl+D"], "Duplicate notes", "Repeat the selected notes after themselves", N(Note::Duplicate));
    r.add("notes.copy", &["Ctrl+C"], "Copy notes", "Copy the selected notes", N(Note::Copy));
    r.add("notes.cut", &["Ctrl+X"], "Cut notes", "Copy the selected notes and delete them", N(Note::Cut));
    r.add("notes.paste", &["Ctrl+V"], "Paste notes", "Add the copied notes at the note cursor", N(Note::Paste));
    r.add("notes.quantize", &["Q"], "Quantize starts", "Move starts to the grid. With no selection, all of them", N(Note::Quantize(true, false)));
    r.add("notes.quantize-lengths", &["Shift+Q"], "Quantize lengths", "Round lengths to the grid", N(Note::Quantize(false, true)));
    r.add("notes.quantize-both", &["Alt+Q"], "Quantize starts and lengths", "Move starts and ends to the grid", N(Note::Quantize(true, true)));
    r.add("notes.mute", &["M"], "Mute notes", "Keep the selected notes from playing, or bring them back", N(Note::Operate(Change::Mute)));
    r.add("notes.chance-down", &["C"], "Less chance", "Make the selected notes play less often", N(Note::Operate(Change::Chance(-1))));
    r.add("notes.chance-up", &["Shift+C"], "More chance", "Make the selected notes play more often", N(Note::Operate(Change::Chance(1))));
    r.add("notes.repeats-up", &["E"], "More repeats", "Repeat the selected notes inside their length", N(Note::Operate(Change::Repeats(1))));
    r.add("notes.repeats-down", &["Shift+E"], "Fewer repeats", "Take away a repeat", N(Note::Operate(Change::Repeats(-1))));
    r.add("notes.condition-next", &["O"], "Next playing condition", "Play the selected notes on a first pass, a fill and so on", N(Note::Operate(Change::When(1))));
    r.add("notes.condition-previous", &["Shift+O"], "Previous playing condition", "Go back one playing condition", N(Note::Operate(Change::When(-1))));

    r.section("Notes: expression", here, 0);
    let w = |way| N(Note::Feel(way));
    r.add("notes.lane-next", &["K"], "Next expression lane", "Show pitch, pressure, timbre, gain or pan of the selected notes over their life, or hide the lane", w(Way::Lane(1)));
    r.add("notes.lane-previous", &["Shift+K"], "Previous expression lane", "Go through the expression lanes the other way", w(Way::Lane(-1)));
    r.add("notes.point-next", &["W"], "Next point", "Choose the next point in the expression lane", w(Way::Pick(1)));
    r.add("notes.point-previous", &["Shift+W"], "Previous point", "Choose the point before", w(Way::Pick(-1)));
    r.add("notes.point-join-next", &["Alt+W"], "Add next point", "Keep the chosen points and add the next one", w(Way::Join(1)));
    r.add("notes.point-join-previous", &["Alt+Shift+W"], "Add previous point", "Keep the chosen points and add the one before", w(Way::Join(-1)));
    r.add("notes.point-add", &["U"], "Add point", "Add a point at the note cursor, or halfway from the chosen point to the next one", w(Way::Add));
    r.add("notes.point-remove", &["Shift+U"], "Remove points", "Remove the chosen points from the curve", w(Way::Remove));
    r.add("notes.curve-clear", &["Alt+U"], "Clear curve", "Remove the whole curve of the selected notes in this lane", w(Way::Clear));
    r.add("notes.point-raise", &["B"], "Raise points", "Raise the chosen points, or the whole curve. Pitch moves by a semitone", w(Way::Raise(1)));
    r.add("notes.point-lower", &["Shift+B"], "Lower points", "Lower the chosen points, or the whole curve", w(Way::Raise(-1)));
    r.add("notes.point-raise-fine", &["Alt+B"], "Raise points slightly", "Raise the chosen points by 5 cents or a small step", w(Way::RaiseFine(1)));
    r.add("notes.point-lower-fine", &["Alt+Shift+B"], "Lower points slightly", "Lower the chosen points by 5 cents or a small step", w(Way::RaiseFine(-1)));
    r.add("notes.point-later", &["Z"], "Move points later", "Move the chosen points by a quarter of the grid", w(Way::Shift(1)));
    r.add("notes.point-earlier", &["Shift+Z"], "Move points earlier", "Move the chosen points back by a quarter of the grid", w(Way::Shift(-1)));
    r.add("notes.point-later-fine", &["Alt+Z"], "Move points slightly later", "Move the chosen points 5 ticks later", w(Way::ShiftFine(1)));
    r.add("notes.point-earlier-fine", &["Alt+Shift+Z"], "Move points slightly earlier", "Move the chosen points 5 ticks earlier", w(Way::ShiftFine(-1)));
    r.add("notes.curve-larger", &["X"], "Larger movement", "Scale the chosen points, or the whole curve, away from its rest", w(Way::Scale(1)));
    r.add("notes.curve-smaller", &["Shift+X"], "Smaller movement", "Scale the chosen points, or the whole curve, towards its rest", w(Way::Scale(-1)));
    r.add("notes.pitch-wider", &["Y"], "Wider pitch lane", "Show a larger range of pitch in the expression lane", w(Way::Span(1)));
    r.add("notes.pitch-closer", &["Shift+Y"], "Closer pitch lane", "Show a smaller range of pitch in the expression lane", w(Way::Span(-1)));

    r.section("Notes: tools and view", here, 0);
    r.add("notes.grid-coarser", &["["], "Coarser note grid", "Use longer grid steps", N(Note::Grid(-1))).loose(SHIFT);
    r.add("notes.grid-finer", &["]"], "Finer note grid", "Use shorter grid steps", N(Note::Grid(1))).loose(SHIFT);
    r.add("notes.tool", &["T"], "Draw or select tool", "Choose what a drag on the empty grid does", N(Note::Tool)).loose(SHIFT);
    r.add("notes.listen", &["P"], "Hear note cursor", "Play the key under the note cursor", N(Note::Listen));
    r.add("notes.preview", &["Shift+P"], "Note preview on or off", "Hear the track's instrument while editing notes", N(Note::Audition));
    r.add("notes.locate", &["J"], "Playhead to note cursor", "Move the playhead to the note cursor", N(Note::Locate)).loose(SHIFT);
    r.add("notes.operators", &["I"], "Note operators", "Chance, repeats and conditions of the selected notes", N(Note::Operators));
    r.add("notes.effects", &["Shift+I"], "Note effects of this track", "Arpeggiator, chords, echo and other note effects", N(Note::Effects));
    r.add("notes.zoom-in", &["+", "=", "Keypad +"], "Zoom in on notes", "Show less time in the piano roll", N(Note::Zoom(1))).loose(SHIFT);
    r.add("notes.zoom-out", &["-", "Keypad -"], "Zoom out of notes", "Show more time in the piano roll", N(Note::Zoom(-1))).loose(SHIFT);
    r.add("notes.taller", &["Ctrl++", "Ctrl+=", "Ctrl+Keypad +", "Ctrl+Shift+=", "Ctrl+Shift++"], "Taller keys", "Make the rows of the piano roll taller", N(Note::Height(1)));
    r.add("notes.shorter", &["Ctrl+-", "Ctrl+Keypad -"], "Shorter keys", "Show more keys at once", N(Note::Height(-1)));
    r.add("notes.scroll-left", &["Ctrl+Page Up"], "Scroll notes left", "Move the view earlier", N(Note::Scroll(-3, 0)));
    r.add("notes.scroll-right", &["Ctrl+Page Down"], "Scroll notes right", "Move the view later", N(Note::Scroll(3, 0)));
    r.add("notes.scroll-up", &["Alt+Page Up"], "Scroll notes up", "Show higher keys", N(Note::Scroll(0, 6)));
    r.add("notes.scroll-down", &["Alt+Page Down"], "Scroll notes down", "Show lower keys", N(Note::Scroll(0, -6)));
    r.add("notes.fit", &["F"], "Show all notes", "Fit the whole sequence in the piano roll", N(Note::Fit)).loose(SHIFT);
    r.add("notes.help", &["H"], "Piano roll keys", "Show or hide the list of piano roll keys", N(Note::Help)).loose(SHIFT);
}
/// The grid of the clip launcher. What each does is in `launch.rs`, and so are
/// the reasons why it cannot.
#[rustfmt::skip]
fn launcher(r: &mut Rows) {
    use Run::Grid as G;
    let here = Context::Launcher;
    r.section("Clip launcher: move", here, 0);
    r.add("launcher.previous", &["Left"], "Previous scene", "Choose the scene to the left, or the setting if one has the focus", G(Clips::Move(-1, 0))).loose(SHIFT);
    r.add("launcher.next", &["Right"], "Next scene", "Choose the scene to the right, or the setting if one has the focus", G(Clips::Move(1, 0))).loose(SHIFT);
    r.add("launcher.previous-track", &["Up"], "Previous launcher track", "Choose the track above. Whole scenes come before the first track", G(Clips::Move(0, -1))).loose(SHIFT);
    r.add("launcher.next-track", &["Down"], "Next launcher track", "Choose the track below", G(Clips::Move(0, 1))).loose(SHIFT);
    r.add("launcher.page-up", &["Page Up"], "Launcher tracks up", "Move up by as many tracks as are in view", G(Clips::Page(0, -1)));
    r.add("launcher.page-down", &["Page Down"], "Launcher tracks down", "Move down by as many tracks as are in view", G(Clips::Page(0, 1)));
    r.add("launcher.page-left", &["Shift+Page Up"], "Scenes left", "Move left by as many scenes as are in view", G(Clips::Page(-1, 0)));
    r.add("launcher.page-right", &["Shift+Page Down"], "Scenes right", "Move right by as many scenes as are in view", G(Clips::Page(1, 0)));
    r.add("launcher.first", &["Ctrl+Home"], "First scene", "Choose the first scene", G(Clips::Edge(false))).loose(SHIFT);
    r.add("launcher.last", &["Ctrl+End"], "Last scene", "Choose the last scene", G(Clips::Edge(true))).loose(SHIFT);
    r.add("launcher.next-setting", &["Tab"], "Next launcher setting", "Go through the settings under the grid. Enter raises, Shift+Enter lowers", G(Clips::Tab(1)));
    r.add("launcher.previous-setting", &["Shift+Tab"], "Previous launcher setting", "Go through the settings under the grid the other way", G(Clips::Tab(-1)));
    r.add("launcher.leave", &["Esc"], "Back to the grid", "Drop a drag, close the key list or leave the settings", G(Clips::Escape)).loose(SHIFT);
    r.add("launcher.help", &["H"], "Clip launcher keys", "Show or hide the list of launcher keys", G(Clips::Help)).loose(SHIFT);

    r.section("Clip launcher: play", here, 0);
    r.add("launcher.launch", &["Enter", "Keypad Enter"], "Launch, record or pin", "Launch this slot. An empty one records if its track is armed, or takes the selected clip", G(Clips::Enter(false)));
    r.add("launcher.scene", &["Shift+Enter", "Shift+Keypad Enter"], "Launch scene", "Launch the chosen scene on every track", G(Clips::Enter(true)));
    r.add("launcher.stop", &["X"], "Stop launched clip", "Stop the launched clip on this track at the next launch point", G(Clips::Stop(false)));
    r.add("launcher.stop-all", &["Shift+X"], "Stop all launched clips", "Stop every launched clip at the next launch point", G(Clips::Stop(true)));
    r.add("launcher.return", &["B"], "Return track to arrangement", "Stop the launched clip and follow the arrangement", G(Clips::Back(false)));
    r.add("launcher.return-all", &["Shift+B"], "Return all tracks to arrangement", "Stop every launched clip and follow the arrangement", G(Clips::Back(true)));
    r.add("launcher.arm", &["A"], "Arm track for slots", "Let empty slots of this track record", G(Clips::Arm)).loose(SHIFT);
    r.add("launcher.overdub", &["O"], "Overdub notes", "Add the notes you play to the note clip that is playing, or stop adding", G(Clips::Overdub)).loose(SHIFT);

    r.section("Clip launcher: edit", here, 0);
    r.add("launcher.copy", &["Ctrl+C"], "Copy slot or scene", "Copy the clip in this slot, or the whole scene", G(Clips::Copy)).loose(SHIFT);
    r.add("launcher.cut", &["Ctrl+X"], "Cut slot or scene", "Copy the slot or scene and remove it", G(Clips::Cut)).loose(SHIFT);
    r.add("launcher.paste", &["Ctrl+V"], "Paste slot or scene", "Put the copied clip here, or the copied scene after this one", G(Clips::Paste)).loose(SHIFT);
    r.add("launcher.duplicate", &["Ctrl+D"], "Duplicate slot or scene", "Copy the clip to the next free slot, or the scene after itself", G(Clips::Duplicate)).loose(SHIFT);
    r.add("launcher.clear", &["Delete", "Backspace"], "Clear slot or remove scene", "Empty this slot, or remove the scene if its name has the focus", G(Clips::Delete)).loose(SHIFT);
    r.add("launcher.carry-left", &["Alt+Left"], "Move slot or scene left", "Move the clip or the scene one place to the left", G(Clips::Carry(-1, 0))).loose(SHIFT);
    r.add("launcher.carry-right", &["Alt+Right"], "Move slot or scene right", "Move the clip or the scene one place to the right", G(Clips::Carry(1, 0))).loose(SHIFT);
    r.add("launcher.carry-up", &["Alt+Up"], "Move slot up", "Move the clip to the track above", G(Clips::Carry(0, -1))).loose(SHIFT);
    r.add("launcher.carry-down", &["Alt+Down"], "Move slot down", "Move the clip to the track below", G(Clips::Carry(0, 1))).loose(SHIFT);
    r.add("launcher.insert", &["Insert"], "Insert scene here", "Add an empty scene before the chosen one", G(Clips::Insert(false)));
    r.add("launcher.append", &["Shift+Insert"], "Add scene at the end", "Add an empty scene after the last one", G(Clips::Insert(true)));
    r.add("launcher.name", &["N"], "Name clip or scene", "Type a name for the clip in this slot, or for the scene", G(Clips::Name)).loose(SHIFT);
    r.add("launcher.color-next", &["C"], "Next clip color", "Give the clip or scene its next color", G(Clips::Color(1)));
    r.add("launcher.color-previous", &["Shift+C"], "Previous clip color", "Give the clip or scene the color before", G(Clips::Color(-1)));
    r.add("launcher.arrange", &["P"], "Slot to arrangement", "Write one pass of this slot into the arrangement at the playhead", G(Clips::Arrange)).loose(SHIFT);
    r.add("launcher.pin", &["I"], "Arrangement clip to slot", "Put the selected arrangement clip into this slot", G(Clips::Pin)).loose(SHIFT);

    r.section("Clip launcher: settings", here, 0);
    for (id, lower, knob, name, about) in KNOBS {
        r.add(id, &[], name, about, Run::Knob(knob, 1));
        if let Some(lower) = lower {
            r.add(lower, &[], "", about, Run::Knob(knob, -1)).name = format!("{name}, lower").into();
        }
    }
}
type Setting = (
    &'static str,
    Option<&'static str>,
    Knob,
    &'static str,
    &'static str,
);
/// Settings under the grid that have no key of their own.
#[rustfmt::skip]
const KNOBS: [Setting; 13] = [
    ("launcher.set.length", Some("launcher.set.length.lower"), Knob::Length, "Slot length", "How much of the source this slot holds"),
    ("launcher.set.launch-at", Some("launcher.set.launch-at.lower"), Knob::Quantum, "Slot launch point", "Where a launch of this slot waits for. Default follows the project"),
    ("launcher.set.mode", Some("launcher.set.mode.lower"), Knob::Mode, "Slot launch mode", "Trigger starts, Gate plays while held, Toggle starts and stops"),
    ("launcher.set.loop", None, Knob::Loop, "Slot loop on or off", "Repeat the clip in this slot, or play it once"),
    ("launcher.set.loop-from", Some("launcher.set.loop-from.lower"), Knob::LoopFrom, "Slot loop start", "Where the loop of this slot begins"),
    ("launcher.set.loop-for", Some("launcher.set.loop-for.lower"), Knob::LoopFor, "Slot loop length", "How long the loop of this slot is"),
    ("launcher.set.start-at", Some("launcher.set.start-at.lower"), Knob::Entry, "Slot start", "Where a launch of this slot starts to play"),
    ("launcher.set.legato", None, Knob::Legato, "Slot legato on or off", "Go on from the position of the clip it replaces"),
    ("launcher.set.then", Some("launcher.set.then.lower"), Knob::Then, "Slot next action", "What follows after its plays, within neighbouring slots"),
    ("launcher.set.after", Some("launcher.set.after.lower"), Knob::Plays, "Plays before next action", "How often the clip plays before its next action"),
    ("launcher.set.default", Some("launcher.set.default.lower"), Knob::Global, "Default launch point", "Where launches wait for, unless a clip says otherwise"),
    ("launcher.set.record-for", Some("launcher.set.record-for.lower"), Knob::TakeBars, "Slot recording length", "Length of a recording. An open end stops on the next launch"),
    ("launcher.set.print", None, Knob::Print, "Print performance on stop", "Write the performance into the arrangement when it stops"),
];
/// Keys of the automation page. What each does is in `envelope.rs`, and so
/// are the reasons why it cannot.
#[rustfmt::skip]
fn curve(r: &mut Rows) {
    use Run::{Call, Curve as C, Do};
    let here = Context::Curve;
    r.section("Automation: find and select", here, 0);
    r.add("automation.next-point", &["Right"], "Select next point", "Select the next point of the curve, from the playhead on", C(Curves::Step(1)));
    r.add("automation.previous-point", &["Left"], "Select previous point", "Select the point before", C(Curves::Step(-1)));
    r.add("automation.extend-next", &["Shift+Right"], "Add next point to selection", "Keep the selection and add the next point", C(Curves::Extend(1)));
    r.add("automation.extend-previous", &["Shift+Left"], "Add previous point to selection", "Keep the selection and add the point before", C(Curves::Extend(-1)));
    r.add("automation.all", &["Ctrl+A"], "Select all points", "Select every point of this curve", C(Curves::All));
    r.add("automation.none", &["Esc"], "Select no points", "Clear the selection, close the key list and leave the controls", C(Curves::Escape)).loose(ANY);
    r.add("automation.next", &["Page Down"], "Next curve", "Show the next curve of this track, clip or bus", C(Curves::Lane(1))).loose(SHIFT_ALT);
    r.add("automation.previous", &["Page Up"], "Previous curve", "Show the curve before", C(Curves::Lane(-1))).loose(SHIFT_ALT);
    r.add("automation.owner-next", &["Ctrl+Page Down"], "Curves of the next owner", "Go from the track to its selected clip, and on to the buses", C(Curves::Owner(1))).loose(SHIFT_ALT);
    r.add("automation.owner-previous", &["Ctrl+Page Up"], "Curves of the previous owner", "Go through the track, its selected clip and the buses the other way", C(Curves::Owner(-1))).loose(SHIFT_ALT);
    r.add("automation.focus-next", &["Tab"], "Next automation control", "Go through the controls of this page. Enter raises, Shift+Enter lowers", C(Curves::Focus(1)));
    r.add("automation.focus-previous", &["Shift+Tab"], "Previous automation control", "Go through the controls of this page the other way", C(Curves::Focus(-1)));
    r.add("automation.raise", &["Enter", "Keypad Enter"], "Raise automation control", "Use the control with the focus. Without one this changes the mode", C(Curves::Adjust(1)));
    r.add("automation.lower", &["Shift+Enter", "Shift+Keypad Enter"], "Lower automation control", "Lower the control with the focus. Without one this changes the shape", C(Curves::Adjust(-1)));
    r.add("automation.scroll-left", &["["], "Scroll curve left", "Move the view earlier in the song", C(Curves::Scroll(-1))).loose(SHIFT);
    r.add("automation.scroll-right", &["]"], "Scroll curve right", "Move the view later in the song", C(Curves::Scroll(1))).loose(SHIFT);
    r.add("automation.help", &["H"], "Automation keys", "Show or hide the list of automation keys", C(Curves::Help)).loose(SHIFT);

    r.section("Automation: edit", here, 0);
    r.add("automation.choose", &["A"], "Add automation curve", "Choose any parameter of this track, clip or bus from a list", C(Curves::Choose)).loose(SHIFT);
    r.add("automation.insert", &["N", "Insert"], "Add point at playhead", "Add a point to the curve without changing it", C(Curves::Insert)).loose(SHIFT);
    r.add("automation.remove", &["Delete", "Backspace"], "Remove points", "Delete the selected points", C(Curves::Delete)).loose(SHIFT);
    r.add("automation.up", &["Up"], "Raise points", "Raise the selected points by a hundredth", C(Curves::Raise(1)));
    r.add("automation.down", &["Down"], "Lower points", "Lower the selected points by a hundredth", C(Curves::Raise(-1)));
    r.add("automation.up-fine", &["Shift+Up"], "Raise points slightly", "Raise the selected points by a thousandth", C(Curves::RaiseFine(1)));
    r.add("automation.down-fine", &["Shift+Down"], "Lower points slightly", "Lower the selected points by a thousandth", C(Curves::RaiseFine(-1)));
    r.add("automation.later", &["Ctrl+Right"], "Move points later", "Move the selected points a sixteenth later", C(Curves::Shift(1)));
    r.add("automation.earlier", &["Ctrl+Left"], "Move points earlier", "Move the selected points a sixteenth earlier", C(Curves::Shift(-1)));
    r.add("automation.later-fine", &["Ctrl+Shift+Right"], "Move points slightly later", "Move the selected points a millisecond later", C(Curves::ShiftFine(1)));
    r.add("automation.earlier-fine", &["Ctrl+Shift+Left"], "Move points slightly earlier", "Move the selected points a millisecond earlier", C(Curves::ShiftFine(-1)));
    r.add("automation.spread", &["Ctrl+Up"], "Spread values", "Move the selected values away from their middle", C(Curves::Grow(1))).loose(SHIFT);
    r.add("automation.gather", &["Ctrl+Down"], "Gather values", "Move the selected values towards their middle", C(Curves::Grow(-1))).loose(SHIFT);
    r.add("automation.longer", &["Alt+Right"], "Stretch points in time", "Move the selected points apart, from the first one on", C(Curves::Stretch(1))).loose(SHIFT);
    r.add("automation.shorter", &["Alt+Left"], "Squeeze points in time", "Move the selected points together, towards the first one", C(Curves::Stretch(-1))).loose(SHIFT);
    r.add("automation.bend-up", &["Alt+Up"], "Bend curve one way", "Bend the lines after the selected points", C(Curves::Bend(1))).loose(SHIFT);
    r.add("automation.bend-down", &["Alt+Down"], "Bend curve the other way", "Bend the lines after the selected points the other way", C(Curves::Bend(-1))).loose(SHIFT);
    r.add("automation.copy", &["Ctrl+C"], "Copy points", "Copy the selected points", C(Curves::Copy));
    r.add("automation.cut", &["Ctrl+X"], "Cut points", "Copy the selected points and delete them", C(Curves::Cut));
    r.add("automation.paste", &["Ctrl+V"], "Paste points", "Put the copied points at the playhead", C(Curves::Paste));

    r.section("Automation: controls", here, 0);
    let control = |c| Do(Auto(Piece::Do(c)));
    r.add("automation.mode", &[], "Automation write mode", "Cycle read, touch, latch and write", control(Control::Mode));
    r.add("automation.shape", &[], "Shape after points", "Line, hold or curve after the selected points", control(Control::Shape));
    r.add("automation.clear", &[], "Remove automation curve", "Remove this curve with all of its points", control(Control::Remove));
    r.add("automation.learn", &[], "Learn controller for curve", "Move this parameter with a MIDI controller", control(Control::Learn));
    r.add("automation.forget", &[], "Forget controller of curve", "No controller moves this parameter any more", Call(|a| a.curve_part(Piece::Do(Control::Learn), -1)))
        .when(|a| a.control_refusal(Control::Learn, -1));

    r.section("Parameter list", Context::Chooser, 0);
    r.add("choose.up", &["Up"], "Previous parameter", "Move up the list", C(Curves::Lane(-1))).loose(ANY);
    r.add("choose.down", &["Down"], "Next parameter", "Move down the list", C(Curves::Lane(1))).loose(ANY);
    r.add("choose.page-up", &["Page Up"], "Parameters up", "Move up by eight", C(Curves::Lane(-8))).loose(SHIFT_ALT);
    r.add("choose.page-down", &["Page Down"], "Parameters down", "Move down by eight", C(Curves::Lane(8))).loose(SHIFT_ALT);
    r.add("choose.next-device", &["Tab"], "Next device", "Go to the first parameter of the next device", C(Curves::Focus(1)));
    r.add("choose.previous-device", &["Shift+Tab"], "Previous device", "Go to the first parameter of the device before", C(Curves::Focus(-1)));
    r.add("choose.owner-next", &["Ctrl+Page Down"], "Parameters of the next owner", "Go from the track to its clip, and on to the buses", C(Curves::Owner(1))).loose(SHIFT_ALT);
    r.add("choose.owner-previous", &["Ctrl+Page Up"], "Parameters of the previous owner", "Go through the track, its clip and the buses the other way", C(Curves::Owner(-1))).loose(SHIFT_ALT);
    r.add("choose.accept", &["Enter", "Keypad Enter"], "Automate parameter", "Add a curve for the marked parameter and show it", C(Curves::Adjust(1))).loose(SHIFT);
    r.add("choose.erase", &["Backspace"], "Delete a character of the filter", "Delete the last character", C(Curves::Erase)).loose(ANY);
    r.add("choose.close", &["Esc"], "Close parameter list", "Go back to the curve and add nothing", C(Curves::Escape)).loose(ANY);
}
/// Keys of the audio clip editor. What each does is in `clip.rs`, and so are
/// the reasons why it cannot.
#[rustfmt::skip]
fn audio(r: &mut Rows) {
    use Run::Wave as W;
    let here = Context::Audio;
    r.section("Audio clip: find and select", here, 0);
    r.add("audio.left", &["Left"], "Clip cursor left", "Move the cursor to the grid line before", W(Audio::Cursor(-1)));
    r.add("audio.right", &["Right"], "Clip cursor right", "Move the cursor to the next grid line", W(Audio::Cursor(1)));
    r.add("audio.start", &["Ctrl+Home"], "Clip cursor to start", "Move the cursor to the start of the clip", W(Audio::Edge(false)));
    r.add("audio.end", &["Ctrl+End"], "Clip cursor to end", "Move the cursor to the end of the clip", W(Audio::Edge(true)));
    r.add("audio.extend-left", &["Shift+Left"], "Mark region to the left", "Stretch the marked region to the grid line before", W(Audio::Extend(-1)));
    r.add("audio.extend-right", &["Shift+Right"], "Mark region to the right", "Stretch the marked region to the next grid line", W(Audio::Extend(1)));
    r.add("audio.next", &["Tab"], "Next marker or point", "Select the next warp marker, or the next point of an envelope", W(Audio::Pick(1)));
    r.add("audio.previous", &["Shift+Tab"], "Previous marker or point", "Select the marker or point before", W(Audio::Pick(-1)));
    r.add("audio.next-onset", &["N"], "Next onset", "Move the cursor to the next attack in the recording", W(Audio::Onset(1)));
    r.add("audio.previous-onset", &["Shift+N"], "Previous onset", "Move the cursor to the attack before", W(Audio::Onset(-1)));
    r.add("audio.next-clip", &["Shift+X"], "Add next clip to selection", "Select the following clip on this track too", W(Audio::Next));
    r.add("audio.clear", &["Esc"], "Cancel or select nothing", "Cancel an edit, close the key list, or clear the selection and then the region", W(Audio::Escape)).loose(SHIFT);

    r.section("Audio clip: warp and slice", here, 0);
    r.add("audio.add", &["Enter", "Keypad Enter", "Shift+Enter", "Shift+Keypad Enter"], "Add marker or point", "Hold the sound under the cursor in time, or add a point to the envelope", W(Audio::Add));
    r.add("audio.remove", &["Delete", "Backspace"], "Remove marker or point", "Remove the selected warp marker or envelope point", W(Audio::Remove)).loose(SHIFT);
    r.add("audio.nudge-left", &["Ctrl+Left"], "Move marker earlier", "Move the selected marker or point 5 ms earlier", W(Audio::Nudge(-1, false)));
    r.add("audio.nudge-right", &["Ctrl+Right"], "Move marker later", "Move the selected marker or point 5 ms later", W(Audio::Nudge(1, false)));
    r.add("audio.fine-left", &["Ctrl+Shift+Left"], "Move marker slightly earlier", "Move the selected marker or point 1 ms earlier", W(Audio::Nudge(-1, true)));
    r.add("audio.fine-right", &["Ctrl+Shift+Right"], "Move marker slightly later", "Move the selected marker or point 1 ms later", W(Audio::Nudge(1, true)));
    r.add("audio.quantize", &["Q"], "Quantize onsets", "Move attacks towards the grid by the strength", W(Audio::Quantize)).loose(SHIFT);
    r.add("audio.strength-down", &[";"], "Less quantize strength", "Quantize less strictly", W(Audio::Knob(Dial::Strength, -1, false))).loose(SHIFT);
    r.add("audio.strength-up", &["'"], "More quantize strength", "Quantize more strictly", W(Audio::Knob(Dial::Strength, 1, false))).loose(SHIFT);
    r.add("audio.onsets-more", &["O"], "More onsets", "Listen for weaker attacks too", W(Audio::Knob(Dial::Sense, 1, false)));
    r.add("audio.onsets-fewer", &["Shift+O"], "Fewer onsets", "Listen for strong attacks only", W(Audio::Knob(Dial::Sense, -1, false)));
    r.add("audio.follow", &["W"], "Follow project tempo", "Find the tempo of the recording and fit it to the project's", W(Audio::Follow));
    r.add("audio.fit", &["Shift+W"], "Fit clip to tempo", "Keep the beats of this clip and take the project tempo", W(Audio::Fit));
    r.add("audio.mode-next", &["M"], "Next stretch mode", "Stretch, raw, slice or grain", W(Audio::Mode(1)));
    r.add("audio.mode-previous", &["Shift+M"], "Previous stretch mode", "Go back one stretch mode", W(Audio::Mode(-1)));
    r.add("audio.option-next", &["A"], "Formants or gap filling", "Hold formants in Stretch mode, choose what fills gaps in Slice mode", W(Audio::Option(1)));
    r.add("audio.option-previous", &["Shift+A"], "Formants or gap filling, back", "Go back one choice of gap filling", W(Audio::Option(-1)));
    r.add("audio.slice", &["C"], "Slice clip at onsets", "Cut the clip into clips at its attacks", W(Audio::Slice(Slices::Onsets)));
    r.add("audio.slice-grid", &["Alt+C"], "Slice clip on the grid", "Cut the clip into clips at grid lines", W(Audio::Slice(Slices::Grid)));
    r.add("audio.slice-markers", &["Shift+C", "Alt+Shift+C"], "Slice clip at markers", "Cut the clip into clips at its warp markers", W(Audio::Slice(Slices::Markers)));
    r.add("audio.kit", &["K"], "Drum kit from onsets", "Make a drum machine track with a pad for each attack, and notes that replay the clip", W(Audio::Kit(Slices::Onsets)));
    r.add("audio.kit-grid", &["Alt+K"], "Drum kit from the grid", "Make a drum machine track with a pad for each grid step", W(Audio::Kit(Slices::Grid)));
    r.add("audio.kit-markers", &["Shift+K", "Alt+Shift+K"], "Drum kit from markers", "Make a drum machine track with a pad for each part between markers", W(Audio::Kit(Slices::Markers)));

    r.section("Audio clip: level and pitch", here, 0);
    r.add("audio.lane-next", &["E"], "Edit warp, gain or pitch", "Choose what clicks on the waveform edit", W(Audio::Lane(1)));
    r.add("audio.lane-previous", &["Shift+E"], "Edit pitch, gain or warp", "Choose what clicks on the waveform edit, the other way", W(Audio::Lane(-1)));
    r.add("audio.point-up", &["Up"], "Raise envelope point", "Raise the selected point by 1 dB or a semitone", W(Audio::Level(1, false)));
    r.add("audio.point-down", &["Down"], "Lower envelope point", "Lower the selected point by 1 dB or a semitone", W(Audio::Level(-1, false)));
    r.add("audio.point-up-fine", &["Shift+Up"], "Raise envelope point slightly", "Raise the selected point by 0.1 dB or 10 cents", W(Audio::Level(1, true)));
    r.add("audio.point-down-fine", &["Shift+Down"], "Lower envelope point slightly", "Lower the selected point by 0.1 dB or 10 cents", W(Audio::Level(-1, true)));
    r.add("audio.gain-up", &["Alt+Up"], "Raise clip gain", "Make the clip 1 dB louder", W(Audio::Knob(Dial::Gain, 1, false)));
    r.add("audio.gain-down", &["Alt+Down"], "Lower clip gain", "Make the clip 1 dB quieter", W(Audio::Knob(Dial::Gain, -1, false)));
    r.add("audio.gain-up-fine", &["Alt+Shift+Up"], "Raise clip gain slightly", "Make the clip 0.1 dB louder", W(Audio::Knob(Dial::Gain, 1, true)));
    r.add("audio.gain-down-fine", &["Alt+Shift+Down"], "Lower clip gain slightly", "Make the clip 0.1 dB quieter", W(Audio::Knob(Dial::Gain, -1, true)));
    r.add("audio.pitch-up", &["Ctrl+Up"], "Raise clip pitch", "Raise the pitch by a semitone", W(Audio::Knob(Dial::Pitch, 1, false)));
    r.add("audio.pitch-down", &["Ctrl+Down"], "Lower clip pitch", "Lower the pitch by a semitone", W(Audio::Knob(Dial::Pitch, -1, false)));
    r.add("audio.pitch-up-fine", &["Ctrl+Shift+Up"], "Raise clip pitch slightly", "Raise the pitch by 10 cents", W(Audio::Knob(Dial::Pitch, 1, true)));
    r.add("audio.pitch-down-fine", &["Ctrl+Shift+Down"], "Lower clip pitch slightly", "Lower the pitch by 10 cents", W(Audio::Knob(Dial::Pitch, -1, true)));
    r.add("audio.pan-right", &["."], "Pan clip right", "Move the clip to the right", W(Audio::Knob(Dial::Pan, 1, false))).loose(SHIFT);
    r.add("audio.pan-left", &[","], "Pan clip left", "Move the clip to the left", W(Audio::Knob(Dial::Pan, -1, false))).loose(SHIFT);
    r.add("audio.normalize", &["Z"], "Normalize clip peak", "Set the clip gain for a 0 dB peak", W(Audio::Normalize(false)));
    r.add("audio.normalize-loudness", &["Shift+Z"], "Normalize clip loudness", "Set the clip gain for -14 LUFS", W(Audio::Normalize(true)));

    r.section("Audio clip: trim, loop and view", here, 0);
    r.add("audio.end-left", &["Alt+Left"], "Clip end earlier", "Trim the end to the grid line before", W(Audio::Trim(false, -1)));
    r.add("audio.end-right", &["Alt+Right"], "Clip end later", "Show more at the end, to the next grid line", W(Audio::Trim(false, 1)));
    r.add("audio.start-left", &["Alt+Shift+Left"], "Clip start earlier", "Show more at the start, to the grid line before", W(Audio::Trim(true, -1)));
    r.add("audio.start-right", &["Alt+Shift+Right"], "Clip start later", "Trim the start to the next grid line", W(Audio::Trim(true, 1)));
    r.add("audio.reverse", &["V"], "Reverse clip", "Play the clip backwards. The recording is kept", W(Audio::Reverse)).loose(SHIFT);
    r.add("audio.consolidate", &["X"], "Consolidate into one clip", "Print the region, the selected clips or this clip into one", W(Audio::Consolidate));
    r.add("audio.crop", &["U"], "Crop clip to region", "Keep only the marked region", W(Audio::Crop)).loose(SHIFT);
    r.add("audio.loop", &["P"], "Loop region", "Repeat the region, or the clip, while playing", W(Audio::Loop)).loose(SHIFT);
    r.add("audio.locate", &["J"], "Playhead to clip cursor", "Move the playhead to the cursor", W(Audio::Locate)).loose(SHIFT);
    r.add("audio.grid-coarser", &["["], "Coarser clip grid", "Use longer grid steps", W(Audio::Grid(-1))).loose(SHIFT);
    r.add("audio.grid-finer", &["]"], "Finer clip grid", "Use shorter grid steps", W(Audio::Grid(1))).loose(SHIFT);
    r.add("audio.scroll-left", &["Page Up"], "Scroll clip left", "Move the view earlier", W(Audio::Scroll(-1))).loose(SHIFT);
    r.add("audio.scroll-right", &["Page Down"], "Scroll clip right", "Move the view later", W(Audio::Scroll(1))).loose(SHIFT);
    r.add("audio.zoom-in", &["+", "=", "Keypad +"], "Zoom in on clip", "Show less time around the cursor", W(Audio::Zoom(1))).loose(SHIFT);
    r.add("audio.zoom-out", &["-", "Keypad -"], "Zoom out of clip", "Show more time around the cursor", W(Audio::Zoom(-1))).loose(SHIFT);
    r.add("audio.whole", &["F"], "Show whole clip", "Fit the clip in the editor", W(Audio::Whole)).loose(SHIFT);
    r.add("audio.help", &["H"], "Audio clip keys", "Show or hide the list of audio clip keys", W(Audio::Help)).loose(SHIFT);
}
/// The graph of the device page, and the row on the Devices tab. What each does
/// is in `device.rs`, and so are the reasons why it cannot.
#[rustfmt::skip]
fn devices(r: &mut Rows) {
    use Run::Device as D;
    const REST: u8 = CTRL | ALT;
    r.section("Device graph", Context::Device, REST);
    r.add("device.next-point", &["Ctrl+Right"], "Next point of the graph", "Choose the next band or point, which the arrows then move", D(Points::Point(1))).loose(SHIFT_ALT);
    r.add("device.previous-point", &["Ctrl+Left"], "Previous point of the graph", "Choose the band or point before", D(Points::Point(-1))).loose(SHIFT_ALT);
    r.add("device.right", &["Right"], "Move point right", "Raise the frequency or threshold of the chosen point", D(Points::Across(1, false))).loose(ALT);
    r.add("device.left", &["Left"], "Move point left", "Lower the frequency or threshold of the chosen point", D(Points::Across(-1, false))).loose(ALT);
    r.add("device.right-fine", &["Shift+Right"], "Move point slightly right", "The same in small steps", D(Points::Across(1, true))).loose(ALT);
    r.add("device.left-fine", &["Shift+Left"], "Move point slightly left", "The same in small steps", D(Points::Across(-1, true))).loose(ALT);
    r.add("device.up", &["Up"], "Raise point", "Raise the level of the chosen point by half a decibel", D(Points::Up(1, false)));
    r.add("device.down", &["Down"], "Lower point", "Lower the level of the chosen point by half a decibel", D(Points::Up(-1, false)));
    r.add("device.up-fine", &["Shift+Up"], "Raise point slightly", "Raise the level of the chosen point by a tenth of a decibel", D(Points::Up(1, true)));
    r.add("device.down-fine", &["Shift+Down"], "Lower point slightly", "Lower the level of the chosen point by a tenth of a decibel", D(Points::Up(-1, true)));
    r.add("device.narrower", &["+", "="], "Narrower band", "Raise the Q of the chosen point, or its other setting", D(Points::Wide(1, false)));
    r.add("device.wider", &["-"], "Wider band", "Lower the Q of the chosen point, or its other setting", D(Points::Wide(-1, false)));
    r.add("device.narrower-fine", &["Shift++", "Shift+="], "Slightly narrower band", "The same in small steps", D(Points::Wide(1, true)));
    r.add("device.wider-fine", &["Shift+-"], "Slightly wider band", "The same in small steps", D(Points::Wide(-1, true)));
    r.add("device.add-band", &["Insert"], "Add equalizer band", "Switch on the next free band at 1 kHz, ready to be moved", D(Points::Add));
    r.section("Devices tab", Context::Devices, REST);
    r.add("device.row-next", &["Shift+Right"], "Later devices", "Scroll the row of devices to the right", D(Points::Row(1)));
    r.add("device.row-previous", &["Shift+Left"], "Earlier devices", "Scroll the row of devices to the left", D(Points::Row(-1)));
}
/// The patch canvas. What each does is in `patch.rs`, and so are the reasons why
/// it cannot.
#[rustfmt::skip]
fn canvas(r: &mut Rows) {
    use Run::{Do, Patch as P};
    let here = Context::Canvas;
    r.section("Patch: find and select", here, 0);
    r.add("patch.left", &["Left"], "Focus node to the left", "Move the focus to the next node on the left, or to the step before", P(Nodes::Move(-1, 0)));
    r.add("patch.right", &["Right"], "Focus node to the right", "Move the focus to the next node on the right, or to the next step", P(Nodes::Move(1, 0)));
    r.add("patch.up", &["Up"], "Focus node above", "Move the focus up, or to the setting above beside the canvas", P(Nodes::Move(0, -1)));
    r.add("patch.down", &["Down"], "Focus node below", "Move the focus down, or to the setting below beside the canvas", P(Nodes::Move(0, 1)));
    r.add("patch.extend-left", &["Shift+Left"], "Choose node to the left too", "Keep the chosen nodes and add the one on the left", P(Nodes::Extend(-1, 0)));
    r.add("patch.extend-right", &["Shift+Right"], "Choose node to the right too", "Keep the chosen nodes and add the one on the right", P(Nodes::Extend(1, 0)));
    r.add("patch.extend-up", &["Shift+Up"], "Choose node above too", "Keep the chosen nodes and add the one above", P(Nodes::Extend(0, -1)));
    r.add("patch.extend-down", &["Shift+Down"], "Choose node below too", "Keep the chosen nodes and add the one below", P(Nodes::Extend(0, 1)));
    r.add("patch.toggle", &["Shift+Enter", "Shift+Keypad Enter"], "Choose or skip this node", "Add the node with the focus to the chosen ones, or take it out", P(Nodes::Toggle));
    r.add("patch.all", &["Ctrl+A"], "Choose all nodes", "Choose every node of this patch", P(Nodes::All)).loose(SHIFT);
    r.add("patch.next", &["Tab"], "Next port or setting", "Go through the ports and settings of the node with the focus", P(Nodes::Tab(1)));
    r.add("patch.previous", &["Shift+Tab"], "Previous port or setting", "Go through the ports and settings the other way", P(Nodes::Tab(-1)));
    r.add("patch.next-cable", &["C"], "Next cable here", "Pick a cable of this port or node, then the next one", P(Nodes::NextCable)).loose(SHIFT);
    r.add("patch.whole", &["T"], "Settings of the whole patch", "Move the focus to voices, stack, glide and macro knobs, or back", P(Nodes::Settings)).loose(SHIFT);
    r.add("patch.escape", &["Esc"], "Drop, close or choose nothing", "Drop a cable or drag, close the key list, or choose no nodes", P(Nodes::Escape)).loose(SHIFT);

    r.section("Patch: edit", here, 0);
    r.add("patch.add", &["A", "Insert"], "Add module", "Search all modules and add one to the patch", P(Nodes::Add)).loose(SHIFT);
    r.add("patch.enter", &["Enter", "Keypad Enter"], "Connect port or step choice", "Start or finish a cable at a port, or take the next choice of a setting", P(Nodes::Enter));
    r.add("patch.raise", &["Alt+Up", "Alt+Right"], "Raise setting or cable", "Turn up the setting with the focus, or the amount of a cable", P(Nodes::Adjust(1, false)));
    r.add("patch.lower", &["Alt+Down", "Alt+Left"], "Lower setting or cable", "Turn down the setting with the focus, or the amount of a cable", P(Nodes::Adjust(-1, false)));
    r.add("patch.raise-fine", &["Alt+Shift+Up", "Alt+Shift+Right"], "Raise setting or cable slightly", "The same in small steps", P(Nodes::Adjust(1, true)));
    r.add("patch.lower-fine", &["Alt+Shift+Down", "Alt+Shift+Left"], "Lower setting or cable slightly", "The same in small steps", P(Nodes::Adjust(-1, true)));
    r.add("patch.reset", &["0", "Keypad 0"], "Reset setting or cable", "Put the setting back to its default, or the cable to 100%", P(Nodes::Reset)).loose(SHIFT);
    r.add("patch.automate", &["Shift+A"], "Automate this setting", "Show the curve of the setting with the focus, or choose a parameter", Do(Auto(Piece::Focused)));
    r.add("patch.unplug", &["X"], "Unplug", "Remove the picked cable, or every cable of this port", P(Nodes::Unplug)).loose(SHIFT);
    r.add("patch.power", &["B"], "Bypass nodes", "Switch the chosen nodes off, or on again", P(Nodes::Power)).loose(SHIFT);
    r.add("patch.name", &["N"], "Name node", "Give the node with the focus a name of its own", P(Nodes::Rename)).loose(SHIFT);
    r.add("patch.record", &["W"], "Take a clip into a Sample module", "Choose a clip whose audio this module plays", P(Nodes::Record)).loose(SHIFT);
    r.add("patch.nudge-left", &["Ctrl+Left"], "Move nodes left", "Move the chosen nodes one grid step to the left", P(Nodes::Nudge(-1, 0)));
    r.add("patch.nudge-right", &["Ctrl+Right"], "Move nodes right", "Move the chosen nodes one grid step to the right", P(Nodes::Nudge(1, 0)));
    r.add("patch.nudge-up", &["Ctrl+Up"], "Move nodes up", "Move the chosen nodes one grid step up", P(Nodes::Nudge(0, -1)));
    r.add("patch.nudge-down", &["Ctrl+Down"], "Move nodes down", "Move the chosen nodes one grid step down", P(Nodes::Nudge(0, 1)));
    r.add("patch.push-left", &["Ctrl+Shift+Left"], "Move nodes far left", "Move the chosen nodes four grid steps to the left", P(Nodes::Nudge(-4, 0)));
    r.add("patch.push-right", &["Ctrl+Shift+Right"], "Move nodes far right", "Move the chosen nodes four grid steps to the right", P(Nodes::Nudge(4, 0)));
    r.add("patch.push-up", &["Ctrl+Shift+Up"], "Move nodes far up", "Move the chosen nodes four grid steps up", P(Nodes::Nudge(0, -4)));
    r.add("patch.push-down", &["Ctrl+Shift+Down"], "Move nodes far down", "Move the chosen nodes four grid steps down", P(Nodes::Nudge(0, 4)));
    r.add("patch.delete", &["Delete", "Backspace"], "Remove nodes or cable", "Delete the picked cable, or else the chosen nodes", P(Nodes::Delete)).loose(SHIFT);
    r.add("patch.copy", &["Ctrl+C"], "Copy nodes", "Copy the chosen nodes, also for another track", P(Nodes::Copy)).loose(SHIFT);
    r.add("patch.cut", &["Ctrl+X"], "Cut nodes", "Copy the chosen nodes and remove them", P(Nodes::Cut)).loose(SHIFT);
    r.add("patch.paste", &["Ctrl+V"], "Paste nodes", "Add the copied nodes under the pointer", P(Nodes::Paste)).loose(SHIFT);
    r.add("patch.duplicate", &["Ctrl+D"], "Duplicate nodes", "Add a copy of the chosen nodes beside them", P(Nodes::Duplicate)).loose(SHIFT);

    r.section("Patch: files and view", here, 0);
    r.add("patch.load", &["P"], "Load patch", "Choose a factory patch or one of your own", P(Nodes::Load));
    r.add("patch.save", &["Shift+P"], "Save patch", "Keep this patch in Music/TrackCraft/Skia/Patches", P(Nodes::Save));
    r.add("patch.full", &["O"], "Whole window", "Use the whole window for the canvas, or give the arrangement back", P(Nodes::Full)).loose(SHIFT);
    r.add("patch.list", &["V"], "Patch as rows of controls", "Edit the patch with rows of controls instead of the canvas", P(Nodes::List)).loose(SHIFT);
    r.add("patch.fit", &["F"], "Show whole patch", "Fit every node into view", P(Nodes::Fit)).loose(SHIFT);
    r.add("patch.zoom-in", &["+", "=", "Keypad +"], "Zoom in on patch", "Show the nodes larger", P(Nodes::Zoom(1))).loose(SHIFT);
    r.add("patch.zoom-out", &["-", "Keypad -"], "Zoom out of patch", "Show more of the patch", P(Nodes::Zoom(-1))).loose(SHIFT);
    r.add("patch.scroll-up", &["Page Up"], "Scroll patch up", "Move the view up by half its height", P(Nodes::Pan(0, -1)));
    r.add("patch.scroll-down", &["Page Down"], "Scroll patch down", "Move the view down by half its height", P(Nodes::Pan(0, 1)));
    r.add("patch.scroll-left", &["Shift+Page Up"], "Scroll patch left", "Move the view left by half its width", P(Nodes::Pan(-1, 0)));
    r.add("patch.scroll-right", &["Shift+Page Down"], "Scroll patch right", "Move the view right by half its width", P(Nodes::Pan(1, 0)));
    r.add("patch.help", &["H"], "Patch canvas keys", "Show or hide the list of patch canvas keys", P(Nodes::Help)).loose(SHIFT);

    r.section("Patch: whole patch", here, 0);
    let about = [
        "Turn the patch on or off. On, it replaces the track's own audio",
        "Notes that can sound at once, up to 32",
        "Copies of the patch that each note starts",
        "How far the outer copies are out of tune, in cents",
        "How far apart the copies are, from left to right",
        "Time a voice takes to reach a new note",
        "Rate the patch runs at. Higher ones make distortion cleaner",
    ];
    for (k, (name, about)) in WHOLE.into_iter().zip(about).enumerate() {
        for d in [1, -1] {
            // Power and rate go around with one click.
            if d < 0 && k == 0 {
                continue;
            }
            let row = r.add("", &[], "", about, P(Nodes::Set(k, d)));
            let id = name.to_lowercase();
            (row.id, row.name) = match (k, d) {
                (0, _) => ("patch.set.power".into(), "Patch on or off".into()),
                (_, 1) => (format!("patch.set.{id}").into(), format!("Patch {id}").into()),
                _ => (format!("patch.set.{id}.lower").into(), format!("Patch {id}, lower").into()),
            };
        }
    }
}
fn library(r: &mut Rows) {
    r.section("Library", Context::Library, ANY);
    r.add(
        "library.close",
        &["Esc"],
        "Close library",
        "Close the library and return to the page before",
        Run::Call(|a| a.library_text("\u{1b}")),
    )
    .repeats();
}
/// The way back from the rows of controls to the canvas.
fn rows_of_controls(r: &mut Rows) {
    let run = Run::Patch(Nodes::List);
    r.section("Patch: rows", Context::Sheet(Sheet::Patch), 0);
    let about = "Show the patch as nodes and cables again";
    r.add("patch.canvas", &["V"], "Back to patch canvas", about, run)
        .loose(SHIFT);
}
const INSTRUMENT: &str = "Instrument pages";
/// Ctrl makes small steps on these pages, with the pointer and with the keys.
#[rustfmt::skip]
fn instrument(r: &mut Rows) {
    use Run::Call;
    fn focused(a: &Studio) -> Option<&'static str> {
        recording_or_live(a).or_else(|| {
            a.panel.focus.is_none().then_some("Move the focus to a control first")
        })
    }
    r.section(INSTRUMENT, Context::Sheet(Sheet::Instrument), ALT);
    r.add("instrument.raise-finely", &["Ctrl+Enter", "Ctrl+Keypad Enter"], "Raise focused control finely", "Make a small step up, like a left click with Ctrl held", Call(|a| a.fine_step(1)))
        .when(focused);
    r.add("instrument.lower-finely", &["Ctrl+Shift+Enter", "Ctrl+Shift+Keypad Enter"], "Lower focused control finely", "Make a small step down, like a right click with Ctrl held", Call(|a| a.fine_step(-1)))
        .when(focused);
}
/// Every named control on a tool page is an action too. None has a key until
/// the user gives it one.
fn page_controls(r: &mut Rows) {
    // The library's own category continues here.
    let mut all: Vec<_> = controls::all().collect();
    let place = |c: &controls::Control| {
        let own = c.sheet == Sheet::Instrument;
        (c.sheet != Sheet::Library, c.sheet.page(), own)
    };
    all.sort_by_key(place);
    let (mut fine, mut rows) = (false, false);
    for c in all {
        if c.sheet == Sheet::Patch && !std::mem::replace(&mut rows, true) {
            rows_of_controls(r);
        }
        if c.sheet == Sheet::Instrument && !std::mem::replace(&mut fine, true) {
            instrument(r);
        }
        if !c.named() || c.alias().is_some() {
            continue;
        }
        let category = match c.sheet {
            Sheet::Library => "Library",
            Sheet::Instrument => INSTRUMENT,
            s => match s.page() {
                0 => "Session page",
                1 => "Takes page",
                2 => "Clip page",
                3 => "MIDI page",
                4 => "Launch page",
                5 => "Mix page",
                6 => "Sound page",
                8 => "Time page",
                _ => "Patch page",
            },
        };
        r.section(category, Context::Sheet(c.sheet), 0);
        let name = format!("{}: {}", c.group, c.label);
        for d in [1, -1] {
            if d < 0 && !c.lowers() {
                continue;
            }
            let row = r.add("", &[], "", "", Run::Control(c.sheet, c.group, c.label, d));
            let (id, name) = (c.id(), name.clone());
            if d > 0 {
                (row.id, row.name, row.about) = (id.into(), name.into(), c.about().into());
            } else {
                let right = c.right().unwrap_or_default();
                row.id = format!("{id}.lower").into();
                row.name = format!("{name}, lower").into();
                row.about = format!("{}. {right}", c.about()).into();
            }
        }
    }
}
#[rustfmt::skip]
fn fixed(r: &mut Rows) {
    use Run::{List, Text};
    r.section("Typing", Context::Text, ANY);
    r.add("text.accept", &["Enter", "Keypad Enter"], "Accept text", "Keep what was typed", Text("\n"));
    r.add("text.cancel", &["Esc"], "Cancel typing", "Leave the field and change nothing", Text("\u{1b}")).repeats();
    r.add("text.erase", &["Backspace"], "Delete a character", "Delete the last character", Text("\u{8}")).repeats();
    r.section("Lists on the patch canvas", Context::Modules, ANY);
    r.add("modules.up", &["Up"], "Module above", "Mark the row above", Run::Patch(Nodes::Pick(-1)));
    r.add("modules.down", &["Down"], "Module below", "Mark the row below", Run::Patch(Nodes::Pick(1)));
    r.add("modules.page-up", &["Page Up"], "Module list up", "Move up by a page", Run::Patch(Nodes::Pick(-8)));
    r.add("modules.page-down", &["Page Down"], "Module list down", "Move down by a page", Run::Patch(Nodes::Pick(8)));
    r.add("modules.next", &["Tab"], "Next module", "Mark the row below", Run::Patch(Nodes::Pick(1)));
    r.add("modules.previous", &["Shift+Tab"], "Previous module", "Mark the row above", Run::Patch(Nodes::Pick(-1)));
    r.add("modules.accept", &["Enter", "Keypad Enter"], "Take module", "Add the marked module, or load the marked patch", Run::Patch(Nodes::Accept(false)));
    r.add("modules.beside", &["Shift+Enter", "Shift+Keypad Enter"], "Take patch beside this one", "Add the marked patch to the nodes that are there", Run::Patch(Nodes::Accept(true)));
    r.add("modules.erase", &["Backspace"], "Delete a character of the list's search", "Delete the last character", Run::Patch(Nodes::Erase));
    r.add("modules.close", &["Esc"], "Close module list", "Close the list and change nothing", Run::Patch(Nodes::Escape));
    r.section("Palette and shortcuts", Context::List, 0);
    r.add("list.up", &["Up"], "Previous row", "Move up the list", List(Step::Move(-1))).repeats();
    r.add("list.down", &["Down"], "Next row", "Move down the list", List(Step::Move(1))).repeats();
    r.add("list.page-up", &["Page Up"], "Page up", "Move up by a page", List(Step::Leaf(-1))).repeats();
    r.add("list.page-down", &["Page Down"], "Page down", "Move down by a page", List(Step::Leaf(1))).repeats();
    r.add("list.first", &["Home"], "First row", "Go to the top of the list", List(Step::First));
    r.add("list.last", &["End"], "Last row", "Go to the end of the list", List(Step::Last));
    r.add("list.accept", &["Enter", "Keypad Enter"], "Use row", "Run the action, or change its key on the shortcuts page", List(Step::Accept));
    r.add("list.other", &["Shift+Enter", "Shift+Keypad Enter"], "Use row the other way", "Lower a control, or add a second key on the shortcuts page", List(Step::Other));
    r.add("list.erase", &["Backspace", "Shift+Backspace"], "Delete a character of the search", "Delete the last character", List(Step::Erase)).repeats();
    r.add("list.wipe", &["Ctrl+Backspace"], "Clear the search", "Start the search again", List(Step::Wipe));
    r.add("list.left", &["Left"], "Previous category", "Shortcuts page: show the category above", List(Step::Across(-1))).repeats();
    r.add("list.right", &["Right"], "Next category", "Shortcuts page: show the category below", List(Step::Across(1))).repeats();
    r.add("list.focus-next", &["Tab"], "Next button", "Shortcuts page: move to the next button", List(Step::Focus(1))).repeats();
    r.add("list.focus-previous", &["Shift+Tab"], "Previous button", "Shortcuts page: move to the button before", List(Step::Focus(-1))).repeats();
    r.add("list.clear-key", &["Delete"], "Remove keys", "Shortcuts page: leave the action without a key", List(Step::Clear));
    r.add("list.reset-key", &["Ctrl+Delete"], "Reset keys", "Shortcuts page: give the action its default keys", List(Step::Reset));
    r.add("list.find-key", &["Ctrl+F"], "Find by key", "Shortcuts page: press a key to see what it does", List(Step::FindKey));
    r.add("list.close", &["Esc"], "Close", "Close the palette or the shortcuts page", List(Step::Close));
}

pub(super) const NO_TRACKS: &str = "Record or import a track first";
pub(super) const TAKING: &str = "Stop recording first";
pub(super) const LIVE: &str = "Stop the performance first";
const BUSY: &str = "Wait for the current file to finish";
fn recording_or_live(a: &Studio) -> Option<&'static str> {
    let live = a.live.running.then_some(LIVE);
    live.or_else(|| a.capturing().then_some(TAKING))
}
/// The library and its prompts.
fn prompts(a: &Studio) -> Option<&'static str> {
    recording_or_live(a)
}

/// Actions on the F8 page, in cards by category.
pub(super) const QUICK: [&str; 34] = [
    "help.palette",
    "help.shortcuts",
    "help.explain",
    "help.write-keys",
    "help.notes",
    "help.launcher",
    "help.audio",
    "help.automation",
    "help.patch",
    "transport.play",
    "transport.stop",
    "transport.record",
    "transport.loop",
    "focus.next",
    "file.new",
    "file.browse",
    "file.library",
    "file.save",
    "file.save-as",
    "file.export",
    "edit.undo",
    "edit.redo",
    "edit.split",
    "edit.duplicate",
    "edit.delete",
    "view.zoom-in",
    "view.zoom-out",
    "view.fit",
    "go.mixer",
    "go.notes",
    "go.note-effects",
    "go.instrument",
    "go.launcher",
    "go.automation",
];

/// Shortcuts, the overlays and what they remember.
#[derive(Default)]
pub struct Desk {
    pub map: Keymap,
    pub palette: Option<palette::Palette>,
    pub editor: Option<palette::Editor>,
    /// Show a card about whatever is under the pointer or has the focus.
    pub explain: bool,
    /// Palette choices, latest first.
    pub(super) recent: Vec<usize>,
    /// Window height at the last frame, in logical pixels.
    pub(super) height: f32,
    /// The key that holds down a launcher slot.
    held: Option<sdl2::keyboard::Keycode>,
}

impl Studio {
    /// Read the user's shortcuts. Only the program itself calls this, so tests
    /// never touch a real settings folder.
    pub fn load_keys(&mut self, path: Option<PathBuf>) {
        let Some(path) = path else { return };
        let (map, note) = Keymap::load(path);
        self.desk.map = map;
        if let Some(note) = note {
            self.status = note;
        }
    }
    /// A take is running, from audio or MIDI.
    pub(super) fn capturing(&self) -> bool {
        self.recording() || self.midi_recording()
    }
    /// The controls now on show, if a tool page draws them.
    pub(super) fn sheet(&self) -> Option<Sheet> {
        let Page::Tools(page) = self.tab else {
            return None;
        };
        let first = self.panel.tools.first().map(|t| t.group);
        Some(match page {
            0 if self.panel.browser.is_some() => Sheet::Files,
            0 if self.library_active() => Sheet::Library,
            0 if self.mastering.active => Sheet::Master,
            0 => Sheet::Session,
            1 => Sheet::Takes,
            2 if self.elastic.active => Sheet::Stretch,
            2 => Sheet::Clip,
            3 if self.control_page().is_some() => match self.control_page()? {
                control::pages::Kind::Ports => Sheet::Ports,
                control::pages::Kind::Mappings => Sheet::Mappings,
                control::pages::Kind::Remote => Sheet::Remotes,
                control::pages::Kind::Track => Sheet::TrackMidi,
            },
            3 => match first {
                Some("Note effects") => Sheet::NoteFx,
                Some("Instrument") if self.panel.tools[0].label == "Page" => Sheet::Instrument,
                Some("Detail") => Sheet::Detail,
                _ => Sheet::Midi,
            },
            4 => Sheet::Launch,
            5 if self.routes => Sheet::Buses,
            5 => Sheet::Mix,
            6 => Sheet::Sound,
            8 => Sheet::Time,
            // Otherwise the canvas is on show, with a context of its own.
            11 if !self.patch_ready() => Sheet::Patch,
            _ => return None,
        })
    }
    /// Contexts whose keys work now, strongest first. The last is `Global`.
    pub fn layers(&self) -> Vec<Context> {
        if self.overlay() {
            return vec![Context::List, Context::Global];
        }
        if self.patch_typing() {
            return vec![Context::Modules, Context::Global];
        }
        if self.library_typing() {
            return vec![Context::Text, Context::Global];
        }
        if self.choosing() {
            return vec![Context::Chooser, Context::Global];
        }
        self.layers_below()
    }
    /// The same without the palette and text fields.
    pub(super) fn layers_below(&self) -> Vec<Context> {
        let own = match self.tab {
            _ if self.library_active() => Some(Context::Library),
            Page::Notes if self.roll_ready() => Some(Context::Notes),
            Page::Notes if self.wave_ready() => Some(Context::Audio),
            _ if self.grid_ready() => Some(Context::Launcher),
            _ if self.curve_ready() => Some(Context::Curve),
            _ if self.device_ready_for_keys() => Some(Context::Device),
            Page::Devices => Some(Context::Devices),
            _ if self.patch_ready() => Some(Context::Canvas),
            _ => None,
        };
        let sheet = self.sheet().map(Context::Sheet);
        own.into_iter()
            .chain(sheet)
            .chain([Context::Global])
            .collect()
    }
    /// Text input belongs to a field while this is true.
    pub fn typing(&self) -> bool {
        match &self.desk.editor {
            _ if self.desk.palette.is_some() => true,
            Some(e) => e.typing(),
            None => self.library_typing() || self.choosing(),
        }
    }
    pub fn type_text(&mut self, text: &str) -> Result<()> {
        if self.overlay() {
            self.overlay_text(text);
            return Ok(());
        }
        if self.choosing() && !self.library_typing() {
            return self.choose_text(text);
        }
        self.library_text(text)
    }
    /// The action a key runs on the page now on show.
    pub(super) fn resolve(&self, chord: Chord) -> Option<usize> {
        let (map, layers) = (&self.desk.map, self.layers());
        if !layers[0].fixed() {
            return map.find(&layers, chord);
        }
        // Fields and lists come first, and let only a few actions through.
        map.find(&layers[..1], chord).or_else(|| {
            let i = map.find(&layers[1..], chord);
            i.filter(|i| registry().list[*i].typing || layers[0].passes(chord))
        })
    }
    /// One key press, from any page.
    pub fn key(&mut self, chord: Chord, repeat: bool) -> Result<()> {
        if self.capture(chord, repeat) {
            return Ok(());
        }
        let Some(i) = self.resolve(chord) else {
            return Ok(());
        };
        let c = &registry().list[i];
        let own = matches!(
            c.run,
            Run::Note(_) | Run::Grid(_) | Run::Curve(_) | Run::Wave(_) | Run::Patch(_)
        );
        if repeat && !c.repeats && !own {
            return Ok(());
        }
        match c.run {
            Run::Note(k) => self.roll_key(k, repeat),
            Run::Curve(k) => self.curve_key(k, repeat),
            Run::Wave(k) => self.wave_key(k, repeat),
            Run::Patch(k) => self.patch_key(k, repeat),
            Run::Grid(k) => {
                if let (Clips::Enter(_), false) = (k, repeat) {
                    self.desk.held = Some(chord.key);
                }
                self.grid_key(k, repeat)
            }
            Run::Text(t) => self.library_text(t),
            Run::List(step) => self.overlay_step(step),
            _ => self.perform(i),
        }
    }
    /// A key was let go, whatever it had done.
    pub fn key_up(&mut self, key: Option<sdl2::keyboard::Keycode>) -> Result<()> {
        let notes = self.wave_key_up().and(self.roll_key_up());
        if self.desk.held.take_if(|held| Some(*held) == key).is_some() {
            return notes.and(self.grid_key_up());
        }
        notes
    }
    /// Turn the control with the focus as if Ctrl were held.
    fn fine_step(&mut self, d: i32) -> Result<()> {
        let held = std::mem::replace(&mut self.midi.roll.mods.ctrl, true);
        let done = self.action(Activate(d));
        self.midi.roll.mods.ctrl = held;
        done
    }
    /// Run one action as a single complete gesture.
    pub fn perform(&mut self, i: usize) -> Result<()> {
        match registry().list[i].run {
            Run::Do(a) => self.action(a),
            Run::Note(k) => self.roll_command(k),
            Run::Curve(k) => {
                // From the palette, over a parameter list that is still open.
                self.envelope.finder = None;
                self.curve_key(k, false)
            }
            Run::Wave(k) => self.wave_command(k),
            Run::Device(k) => self.device_key(k),
            Run::Patch(k) => self.patch_key(k, false),
            Run::Grid(k) => self.grid_command(k),
            Run::Knob(knob, d) => self.grid_knob(knob, d),
            Run::Call(f) => f(self),
            Run::Control(sheet, group, label, d) => {
                let k = self.show_control(sheet, group, label)?;
                self.adjust(k, d)
            }
            Run::Text(_) | Run::List(_) => Ok(()),
        }
    }
    /// Why an action cannot run now. The reasons follow the checks that the
    /// action itself makes, and a test holds the two together.
    pub(super) fn blocked_in(&self, i: usize, layers: &[Context]) -> Option<&'static str> {
        let c = &registry().list[i];
        let jump = matches!(c.run, Run::Control(..));
        if !jump && !layers.contains(&c.context) {
            return Some(c.context.how());
        }
        let kind = match c.run {
            Run::Do(a) => self.refusal(a),
            Run::Curve(k) => self.curve_refusal(k),
            Run::Wave(k) => self.wave_refusal(k),
            Run::Device(k) => self.device_refusal(k),
            Run::Patch(k) => self.patch_refusal(k),
            Run::Note(k) => self.refusal_note(k),
            Run::Grid(Clips::Help | Clips::Escape) => None,
            Run::Grid(_) | Run::Knob(..) if self.capturing() => Some(TAKING),
            Run::Grid(k) => self.grid_refusal(k),
            Run::Knob(k, _) => self.knob_refusal(k),
            Run::Control(sheet, group, label, _) => self.missing(sheet, group, label),
            _ => None,
        };
        kind.or_else(|| c.when.and_then(|why| why(self)))
    }
    fn refusal(&self, a: Action) -> Option<&'static str> {
        let s = &self.now.session;
        if let Auto(Piece::Do(c)) = a {
            return self.control_refusal(c, 1);
        }
        if a == Auto(Piece::Focused) {
            if let Some(why) = self.focused_refusal() {
                return Some(why);
            }
        }
        let live = matches!(
            a,
            Play | Stop
                | Auto(_)
                | Tab(_)
                | Focus(_)
                | Activate(_)
                | Fit
                | ZoomIn
                | ZoomOut
                | ScrollUp
                | ScrollDown
                | Previous
                | Next
        );
        let back = match a {
            Undo => self.live_can_restore(self.undo.last()),
            Redo => self.live_can_restore(self.redo.last()),
            _ => false,
        };
        if self.live.running && !live && !back {
            return Some(LIVE);
        }
        let take = matches!(
            a,
            Play | Stop | Record | Tab(_) | Focus(_) | Activate(_) | Auto(_)
        );
        if self.capturing() {
            return (!take).then_some(TAKING);
        }
        let bare = matches!(
            a,
            Record
                | New
                | Browse
                | Focus(_)
                | Activate(_)
                | Tab(_)
                | Undo
                | Redo
                | Stop
                | Loop
                | Snap
                | Save
        );
        if s.tracks.is_empty() && !bare {
            return Some(NO_TRACKS);
        }
        let clip = s
            .tracks
            .get(self.now.track)
            .and_then(|t| Some((t, t.lane.clips.get(self.now.clip)?)));
        match a {
            Undo if self.undo.is_empty() => Some("Nothing to undo"),
            Redo if self.redo.is_empty() => Some("Nothing to redo"),
            New if self.dirty() => Some("Save your changes first"),
            New | Save | Export | Record if self.busy() => Some(BUSY),
            Split => match clip {
                Some((_, c)) if c.start < self.cursor && self.cursor < c.end() => None,
                _ => Some("Move the playhead inside the selected clip"),
            },
            Delete if clip.is_none_or(|(t, _)| t.lane.clips.len() < 2) => {
                Some("Keep at least one clip per track")
            }
            Activate(_) if !matches!(self.tab, Page::Tools(_)) || self.panel.focus.is_none() => {
                Some("Move the focus to a control first")
            }
            _ => None,
        }
    }
    /// The selected track has no instrument with pages of its own.
    fn unplayed(&self) -> Option<&'static str> {
        let t = self.now.session.tracks.get(self.now.track);
        let patch = t.and_then(|t| t.lane.sequence.as_ref()?.patch.as_ref());
        match t {
            None => Some(NO_TRACKS),
            _ => patch
                .is_none()
                .then_some("Choose an instrument from the collection on F4 first"),
        }
    }
    /// Why the selected track has no such control, for those that come and go
    /// with its instrument.
    pub(super) fn missing(&self, sheet: Sheet, group: &str, label: &str) -> Option<&'static str> {
        let own = match (sheet, group, label) {
            (Sheet::Instrument, ..) => {
                return self.unplayed().or_else(|| {
                    let t = self.now.session.tracks.get(self.now.track)?;
                    let patch = t.lane.sequence.as_ref()?.patch.as_ref()?;
                    if !controls::plays(patch.kind, group, label) {
                        return Some("The instrument of this track has no such control");
                    }
                    let knob = group == "Sound" && !matches!(label, "Tune" | "Decay");
                    let pad = self.midi.inst.pad;
                    (knob && !patch.pad_knobs(pad).contains(&label))
                        .then_some("The chosen pad has no such control")
                })
            }
            (Sheet::Stretch, "Sound", "Fill gaps" | "Formants") => {
                use crate::session::stretch::Mode;
                let slices = |c: &session::Clip| {
                    let warp = c.elastic.as_ref();
                    warp.is_some_and(|w| w.style().mode == Mode::Slice)
                };
                let t = self.now.session.tracks.get(self.now.track)?;
                let on = t.lane.clips.get(self.now.clip).is_some_and(slices);
                return match (label, on) {
                    ("Fill gaps", false) => {
                        Some("Only slices have gaps to fill. Choose Slice mode")
                    }
                    ("Formants", true) => Some("Slices keep their formants. Choose another mode"),
                    _ => None,
                };
            }
            (Sheet::Sound, ..) => return self.sound_missing(group, label),
            (Sheet::Midi, "Instrument", "Preset" | "Listen") => true,
            (Sheet::Detail, "Touch", _) => true,
            (Sheet::Midi, "Instrument", "Voice" | "Attack" | "Release") => false,
            (Sheet::Detail, "Synth", _) => false,
            _ => return None,
        };
        let why = self.unplayed();
        match own {
            true => why,
            false => why
                .is_none()
                .then_some("This track's instrument has pages of its own"),
        }
    }
    fn refusal_note(&self, k: Note) -> Option<&'static str> {
        if !k.views() {
            if let Some(why) = recording_or_live(self) {
                return Some(why);
            }
        }
        let roll = &self.midi.roll;
        if !roll.ready() {
            return Some(Context::Notes.how());
        }
        let (tick, key) = roll.cursor;
        let under = |n: &session::Note| n.key == key && n.tick <= tick && tick < n.tick + n.len;
        let aimed = roll.count() > 0 || roll.notes().iter().any(under);
        match k {
            Note::Pick(_) | Note::Join(_) | Note::Quantize(..) if roll.notes().is_empty() => {
                Some("There are no notes yet")
            }
            Note::Paste if roll.clipboard() == 0 => Some("Copy notes first"),
            Note::Toggle if !roll.notes().iter().any(under) => Some("No note at the note cursor"),
            Note::Ramp if roll.count() < 2 => Some("Select two or more notes first"),
            Note::Feel(way) => roll.feel_refusal(way),
            Note::Nudge(_)
            | Note::NudgeFine(_)
            | Note::Transpose(_)
            | Note::Length(_)
            | Note::LengthFine(_)
            | Note::Velocity(_)
            | Note::Delete
            | Note::Duplicate
            | Note::Copy
            | Note::Cut
            | Note::Operate(_)
                if !aimed =>
            {
                Some("Select notes first")
            }
            _ => None,
        }
    }

    // ------------------------------------------------- actions of their own

    /// Select a track and bring it into view.
    pub(super) fn show_track(&mut self, i: usize) -> Result<()> {
        self.action(Select(i))?;
        self.first = self.first.min(i).max(i.saturating_sub(5));
        Ok(())
    }
    fn step_track(&mut self, d: i32) -> Result<()> {
        let n = self.now.session.tracks.len();
        ensure!(n > 0, NO_TRACKS);
        self.show_track((self.now.track as i32 + d).rem_euclid(n as i32) as usize)
    }
    /// The clip before or after the selected one in time.
    fn clip_beside(&self, d: i32) -> Option<usize> {
        let clips = &self.now.session.tracks.get(self.now.track)?.lane.clips;
        let place = |i: usize| (clips[i].start, i);
        let here = place(self.now.clip.min(clips.len().checked_sub(1)?));
        let all = (0..clips.len()).map(place);
        let next = if d > 0 {
            all.filter(|p| *p > here).min()
        } else {
            all.filter(|p| *p < here).max()
        };
        next.map(|p| p.1)
    }
    fn step_clip(&mut self, d: i32) -> Result<()> {
        ensure!(!self.live.running, LIVE);
        ensure!(!self.capturing(), TAKING);
        self.release()?;
        let i = self.clip_beside(d).context("No clip in that direction")?;
        self.now.clip = i;
        let c = &self.now.session.tracks[self.now.track].lane.clips[i];
        let (from, to) = (c.start, c.end());
        if from < self.start || to > self.start + self.span {
            let last = self.now.session.end().saturating_sub(self.span);
            self.start = from.saturating_sub(self.span / 8).min(last);
        }
        self.status = format!("Clip {} selected", i + 1);
        Ok(())
    }
    /// Open the page that draws a set of controls.
    pub(super) fn open_sheet(&mut self, sheet: Sheet) -> Result<()> {
        self.refresh_tools(self.desk.height);
        if self.sheet() == Some(sheet) {
            return Ok(());
        }
        if self.library_active() {
            self.library_close()?;
        }
        match sheet {
            Sheet::Files => self.action(Browse)?,
            Sheet::Library => self.library_open(0)?,
            Sheet::Master => self.open_mastering()?,
            Sheet::NoteFx => self.open_note_effects()?,
            Sheet::Instrument => self.open_instrument()?,
            Sheet::Ports => self.open_control(control::pages::Kind::Ports)?,
            Sheet::Mappings => self.open_control(control::pages::Kind::Mappings)?,
            Sheet::Remotes => self.open_control(control::pages::Kind::Remote)?,
            Sheet::TrackMidi => self.open_control(control::pages::Kind::Track)?,
            Sheet::Buses => self.open_routing()?,
            _ => {
                self.action(Tab(Page::Tools(sheet.page())))?;
                self.elastic.active = sheet == Sheet::Stretch;
                self.patch.list |= sheet == Sheet::Patch;
            }
        }
        self.refresh_tools(self.desk.height);
        let detail = self.sheet() == Some(Sheet::Detail);
        if matches!(sheet, Sheet::Midi | Sheet::Detail) && detail != (sheet == Sheet::Detail) {
            // The first control leads to note detail and back.
            self.midi_tool(0, if detail { 1 } else { -1 })?;
            self.refresh_tools(self.desk.height);
        }
        ensure!(self.sheet() == Some(sheet), "Select a track first");
        Ok(())
    }
    /// Position of a control among the ones on show.
    pub(super) fn control(&self, sheet: Sheet, group: &str, label: &str) -> Option<usize> {
        if self.sheet() != Some(sheet) {
            return None;
        }
        let tools = &self.panel.tools;
        tools
            .iter()
            .position(|t| t.group == group && t.label == label)
    }
    /// Bring a control into view, turning pages as needed, and focus it.
    pub(super) fn show_control(&mut self, sheet: Sheet, group: &str, label: &str) -> Result<usize> {
        self.open_sheet(sheet)?;
        let page = |a: &Self| {
            let first = a.panel.tools.first();
            first.filter(|t| t.label == "Page").map(|t| t.value.clone())
        };
        let from = page(self);
        let k = loop {
            if let Some(k) = self.control(sheet, group, label) {
                break k;
            }
            ensure!(page(self).is_some(), "{label} is not on this page now");
            self.adjust(0, 1)?;
            // Past its last page lies the canvas.
            self.patch.list |= sheet == Sheet::Patch;
            self.refresh_tools(self.desk.height);
            ensure!(page(self) != from, "{label} is not on this page now");
        };
        self.panel.focus = Some(k);
        let t = &self.panel.tools[k];
        self.status = format!("{} • {}   Enter +   Shift+Enter −", t.label, t.value);
        Ok(k)
    }
    fn toggle_explain(&mut self) -> Result<()> {
        self.desk.explain = !self.desk.explain;
        self.status = if self.desk.explain {
            "Point at anything, or move the focus with Tab, to see what it does"
        } else {
            "Explanations off"
        }
        .into();
        Ok(())
    }
    fn write_key_list(&mut self) -> Result<()> {
        let path = output_path("md")?;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let path = path.with_file_name(name.replacen("Studio", "Shortcuts", 1));
        self.desk.map.write_list(&path)?;
        self.status = format!("Key list written   •   {}", path.display());
        Ok(())
    }

    // --------------------------------------------------------- F8 quick list

    pub(super) fn quick_tools(&self) -> Vec<crate::bridge::Tool> {
        let row = |id: &&str| {
            let c = &registry().list[index(id)];
            let on = match *id {
                "transport.play" => self.play.is_some(),
                "transport.record" => self.recording(),
                "transport.loop" => self.looping,
                "help.explain" => self.desk.explain,
                _ => false,
            };
            // The card says already that these are places to go.
            let name = match c.name.strip_prefix("Go to ") {
                Some(place) => {
                    let (first, rest) = place.split_at(1);
                    first.to_uppercase() + rest
                }
                None => c.name.to_string(),
            };
            tool(quick_card(c.category), &name, self.key_text(id), on)
        };
        QUICK.iter().map(row).collect()
    }
    /// The key of an action as tool pages show it, such as "Ctrl S".
    pub(super) fn key_text(&self, id: &str) -> String {
        let key = self.desk.map.label(id);
        for held in ["Ctrl+", "Alt+", "Shift+"] {
            if key.starts_with(held) && key.len() > held.len() {
                return key.replace("++", " +").replace('+', " ");
            }
        }
        key
    }
}
fn quick_card(category: &'static str) -> &'static str {
    match category {
        "Tool pages" => "Transport",
        "Go to" => "Pages",
        other => other,
    }
}

/// What one spot on the screen does, for hints and the explain card.
pub struct Help {
    pub title: String,
    pub about: String,
    /// Right-click note and value, where a control has them.
    pub extra: Vec<String>,
    pub keys: String,
}
/// The action a button or key gives, if it is in the registry.
fn action_of(a: Action) -> Option<usize> {
    use launch::Part as Spot;
    let clips = match a {
        Grid(Spot::Arm(_)) => Some(Clips::Arm),
        Grid(Spot::Stop(_)) => Some(Clips::Stop(false)),
        Grid(Spot::StopAll) => Some(Clips::Stop(true)),
        Grid(Spot::Back(_)) => Some(Clips::Back(false)),
        Grid(Spot::BackAll) => Some(Clips::Back(true)),
        Grid(Spot::AddScene) => Some(Clips::Insert(true)),
        Grid(Spot::Help) => Some(Clips::Help),
        _ => None,
    };
    // Controls of the automation page and the clip editor turn both ways. The
    // table of controls names the action that a left click gives.
    let turned = controls::action_of(a);
    if turned.is_some() {
        return turned.and_then(|id| registry().find(id));
    }
    let same = |c: &Command| match c.run {
        Run::Do(b) => a == b,
        Run::Wave(k) => a == Wave(clip::Part::Do(k)),
        Run::Patch(k) => a == Action::Patch(patch::Part::Do(k)),
        Run::Note(k) => a == Roll(Part::Do(k)),
        Run::Grid(k) => clips == Some(k),
        _ => false,
    };
    match a {
        Action::Command(i) => Some(i as usize),
        _ => registry().list.iter().position(same),
    }
}
/// The action a setting under the launcher's grid stands for.
fn knob_action(knob: Knob) -> Option<usize> {
    let key = match knob {
        Knob::Name | Knob::SceneName => Some(Clips::Name),
        Knob::Color | Knob::SceneColor => Some(Clips::Color(1)),
        Knob::SceneAdd => Some(Clips::Insert(false)),
        Knob::SceneCopy => Some(Clips::Duplicate),
        Knob::SceneRemove => Some(Clips::Delete),
        Knob::PinClip => Some(Clips::Pin),
        Knob::Take => Some(Clips::Enter(false)),
        Knob::Overdub => Some(Clips::Overdub),
        _ => None,
    };
    registry().list.iter().position(|c| match c.run {
        Run::Grid(k) => key == Some(k),
        Run::Knob(k, 1) => key.is_none() && k == knob,
        _ => false,
    })
}
/// Main key of whatever a button does, or nothing.
pub fn key_of(v: &View<'_>, a: Action) -> String {
    let i = action_of(a);
    let key = i.and_then(|i| v.desk.map.keys(i).first());
    key.map_or(String::new(), Chord::to_string)
}
pub fn explain(v: &View<'_>, a: Action) -> Option<Help> {
    let map = &v.desk.map;
    let of = |i: usize| {
        let c = &registry().list[i];
        Help {
            title: c.name.to_string(),
            about: c.about.to_string(),
            extra: vec![],
            keys: keymap::brief(map.keys(i)),
        }
    };
    if let Grid(launch::Part::Chip(k)) = a {
        return knob_action(v.live.chips.get(k)?.knob).map(of);
    }
    let Action::Tool(i) = a else {
        let mut help = action_of(a).map(of)?;
        help.extra
            .extend(controls::row_of(a).and_then(|c| c.right()));
        return Some(help);
    };
    let t = v.tools.get(i)?;
    if v.tab == Page::Tools(7) {
        return QUICK.get(i).map(|id| of(index(id)));
    }
    let c = controls::find(v.sheet?, t.group, &t.label);
    let id = c.as_ref().map(|c| match c.alias() {
        Some(id) => id.to_string(),
        None => c.id(),
    });
    let mut help = Help {
        title: format!("{}: {}", t.group, t.label),
        about: c.as_ref().map_or(String::new(), |c| c.about().into()),
        extra: c.as_ref().and_then(|c| c.right()).into_iter().collect(),
        keys: String::new(),
    };
    if let Some(i) = id.and_then(|id| registry().find(&id)) {
        help.keys = keymap::brief(map.keys(i));
        if help.about.is_empty() {
            help.about = registry().list[i].about.to_string();
        }
    }
    Some(help)
}

#[cfg(test)]
#[path = "command_tests.rs"]
pub(super) mod tests;
