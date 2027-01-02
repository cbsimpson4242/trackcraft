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
    arrange::Key as Lanes,
    clip::{self, Key as Audio, Knob as Dial, Slices},
    controls::{self, Sheet},
    device::Key as Points,
    envelope::{Control, Key as Curves, Part as Piece},
    help::Key as Pages,
    events::{self, Key as Inside},
    keymap::{Chord, Keymap, ALT, ANY, CTRL, SHIFT},
    launch::{Key as Clips, Knob},
    layout::Kind,
    lists::Scope,
    mixer::Key as Desk_,
    modulation::Key as Sway,
    patch::{Key as Nodes, SETTINGS as WHOLE},
    roll::{
        tools::{
            desk::{Look, ITEMS, PAGES, STEPPING},
            Act,
        },
        Key as Note, Way,
    },
    settings::Rows as Heights,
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
    /// The page of note tools beside the piano roll, and step input.
    NoteTools,
    NoteSteps,
    Launcher,
    Curve,
    /// The editor of an audio clip.
    Audio,
    /// The page of stretch modes beside either editor of audio.
    Stretch,
    /// The events inside a clip, in the editor and in the arrangement.
    Events,
    /// Curves that notes and events carry, while they have the keys.
    Carried,
    /// The graph of the device page.
    Device,
    /// The row of devices on the Devices tab.
    Devices,
    /// The list of every device of a track, on the same tab.
    Tree,
    /// Nodes and cables on the patch canvas.
    Canvas,
    /// The arrangement, once it was clicked or given the keys.
    Arrange,
    /// The lanes with the takes of a clip.
    Takes,
    /// The lanes with automation.
    Strands,
    /// A lane that is about automation clips.
    Blocks,
    /// The panel at the left.
    Inspector,
    /// A histogram in it.
    Spread,
    Mixer,
    /// The steps of a generator on its page.
    Rows,
    /// The row of modulators under a page.
    Modulators,
    /// The page of one modulator, where its curve can be drawn.
    Drawn,
    /// Knobs while a modulator is being assigned to them.
    Assigning,
    /// The sampler's zones over keys and velocities, and the sample of one.
    ZoneMap,
    Sample,
    /// Controls of one tool page.
    Sheet(Sheet),
    // Fixed keys of text fields and lists.
    Text,
    /// The field for comments, with several lines.
    Comment,
    /// The window for drawn curves.
    Board,
    /// The window for wavetables.
    Bench,
    /// The window for colours.
    Mixing,
    /// The list that finds a parameter to automate.
    Chooser,
    /// The browser, while it takes the text.
    Browser,
    /// The start page, where letters go to its search.
    Start,
    /// The page of templates, which is worked in the same way.
    Stock,
    /// The lists of modules, patches and clips on the patch canvas.
    Modules,
    List,
    /// The bar of pinned commands, while it has the keys.
    Pins,
    /// The help beside the workspace while it has the keys, and the manual.
    Help,
    Manual,
}
impl Context {
    pub fn name(self) -> &'static str {
        match self {
            Self::Global => "Everywhere",
            Self::Notes => "Piano roll",
            Self::NoteTools => "Note tools",
            Self::NoteSteps => "Step input",
            Self::Launcher => "Clip launcher",
            Self::Curve => "Automation page",
            Self::Audio => "Audio clip editor",
            Self::Stretch => "Stretch page",
            Self::Events => "Events in a clip",
            Self::Carried => "Event curves",
            Self::Device => "Device graph",
            Self::Devices => "Devices tab",
            Self::Tree => "List of devices",
            Self::Canvas => "Patch canvas",
            Self::Arrange => "Arrangement",
            Self::Takes => "Take lanes",
            Self::Strands => "Automation lanes",
            Self::Blocks => "Automation clips",
            Self::Inspector => "Inspector",
            Self::Spread => "Histograms",
            Self::Mixer => "Mixer",
            Self::Rows => "Step rows",
            Self::Modulators => "Pages with modulators",
            Self::Drawn => "Page of a modulator",
            Self::Assigning => "Assigning a modulator",
            Self::ZoneMap => "Zone map",
            Self::Sample => "Waveform of a sample",
            Self::Sheet(s) => s.name(),
            Self::Text => "Text fields",
            Self::Comment => "Comment field",
            Self::Board => "Curve window",
            Self::Bench => "Wavetable window",
            Self::Mixing => "Color window",
            Self::Chooser => "Parameter list",
            Self::Browser => "Browser",
            Self::Start => "Start page",
            Self::Stock => "Templates page",
            Self::Pins => "Pinned commands",
            Self::Modules => "Lists on the patch canvas",
            Self::List => "Palette and shortcuts",
            Self::Help => "Help panel",
            Self::Manual => "Manual",
        }
    }
    /// How to get there, shown beside actions that need it.
    pub(super) fn how(self) -> &'static str {
        match self {
            Self::Global => "Not available now",
            Self::Notes | Self::NoteTools | Self::NoteSteps => {
                "Open Notes on a clip of notes first"
            }
            Self::Launcher => "Open the clip launcher first",
            Self::Curve => "Open the automation page first",
            Self::Audio => "Open Notes on an audio clip first",
            Self::Stretch => "Open Stretch modes and settings first",
            Self::Events => "Show the events of an audio clip first",
            Self::Carried => "Show the event curves of notes or events first",
            Self::Device => "Open a device with points in its graph first",
            Self::Devices => "Open the Devices tab first",
            Self::Tree => "Give the list of devices the keys first",
            Self::Canvas => "Open the patch canvas first",
            Self::Arrange => "Click the arrangement first, or press ` for its keys",
            Self::Takes => "Show the takes of a recorded clip first",
            Self::Strands => "Open an automation lane first",
            Self::Blocks => "Press P in an automation lane first",
            Self::Inspector => "Give the inspector the keys first",
            Self::Spread => "Choose a histogram in the inspector first",
            Self::Mixer => "Open the mixer first",
            Self::Rows => "Give the steps of a Step rows or Strum effect the keys first",
            Self::Modulators => "Open a page of a device or track first",
            Self::Drawn => "Open the page of a modulator first",
            Self::Assigning => "Assign a modulator first",
            Self::Board => "Open the curve window first",
            Self::Bench => "Open the wavetable window first",
            Self::Mixing => "Open the color window first",
            Self::ZoneMap => "Open the zone map of a sampler first",
            Self::Sample => "Open the waveform page of a sampler first",
            Self::Browser => "Open the browser first",
            Self::Start => "Open the start page first",
            Self::Stock => "Open the templates page first",
            Self::Sheet(_) => "Open its page first",
            Self::Text | Self::Comment | Self::Chooser | Self::Modules | Self::List => {
                "Only while typing"
            }
            Self::Pins => "Go to the pinned commands first",
            Self::Help => "Open the help panel first",
            Self::Manual => "Open the manual first",
        }
    }
    /// These keys cannot be changed, so typing and Esc always work.
    pub fn fixed(self) -> bool {
        matches!(
            self,
            Self::Text
                | Self::Comment
                | Self::Chooser
                | Self::Browser
                | Self::Start
                | Self::Stock
                | Self::Modules
                | Self::List
                | Self::Manual
        )
    }
    /// A key that keeps its meaning elsewhere while this list takes the text:
    /// pages and files stay in reach of the parameter list.
    pub fn passes(self, chord: Chord) -> bool {
        let page = (i32::from(Keycode::F1)..=i32::from(Keycode::F12)).contains(&chord.key.into());
        matches!(self, Self::Chooser | Self::Browser | Self::Start | Self::Stock) && (chord.mods & CTRL != 0 || page)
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
    /// Put the command of the row on the bar, or take it off.
    Pin,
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
    /// A key of the events in a clip.
    Event(Inside),
    /// A key of the curves that notes and events carry.
    Carried(carried::Key),
    /// A key of the device page or of the row of devices.
    Device(Points),
    /// A key of the patch canvas, or of a list on it.
    Patch(Nodes),
    /// A key of the arrangement, and one of the mixer.
    Arrange(Lanes),
    Mixer(Desk_),
    /// A key of the clip launcher.
    Grid(Clips),
    /// A setting under the launcher's grid. 1 raises, -1 lowers.
    Knob(Knob, i32),
    Call(fn(&mut Studio) -> Result<()>),
    /// Add a modulator of this kind.
    Mover(crate::audio::modulation::Kind),
    /// A control on a tool page, by heading and label. 1 raises, -1 lowers.
    Control(Sheet, &'static str, &'static str, i32),
    Text(&'static str),
    /// A key of the field for comments.
    Write(comment::Key),
    /// A key of the window for drawn curves.
    Board(crate::studio::curves::Key),
    /// A key of the window for wavetables.
    Bench(crate::studio::tables::Key),
    /// A key of the window for colours.
    Tint(crate::studio::colors::Key),
    List(Step),
    /// A key of the help panel, the manual or the tour.
    Help(Pages),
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
    pub(super) fn loose(&mut self, mods: u8) -> &mut Self {
        self.loose = mods;
        self
    }
    pub(super) fn repeats(&mut self) -> &mut Self {
        self.repeats = true;
        self
    }
    fn typing(&mut self) -> &mut Self {
        self.typing = true;
        self
    }
    pub(super) fn when(&mut self, why: fn(&Studio) -> Option<&'static str>) -> &mut Self {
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
        let known = self.ids.get(id).copied();
        known.or_else(|| self.ids.get(older::now(id)?).copied())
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

pub(super) struct Rows {
    list: Vec<Command>,
    category: &'static str,
    context: Context,
    loose: u8,
}
impl Rows {
    /// Rows that follow belong to this category and context. A default key
    /// still works with the `loose` modifiers held.
    pub(super) fn section(&mut self, category: &'static str, context: Context, loose: u8) {
        (self.category, self.context, self.loose) = (category, context, loose);
    }
    pub(super) fn add(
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
    tempo(r);
    engine(r);
    device(r);
    files(r);
    presets(r);
    projects(r);
    editing(r);
    hands::tools(r);
    markers(r);
    project_key(r);
    tracks(r);
    newtracks::tracks(r);
    ahead::cue(r);
    ahead::metronome(r);
    ahead::rest(r);
    ahead::comments(r);
    glass::touch(r);
    sync::sync(r);
    drawn::all(r);
    tabled::all(r);
    bounces(r);
    leaving::files(r);
    stem_types(r);
    views(r);
    windows(r);
    pages(r);
    controllers(r);
    remotes(r);
    scripts(r);
    keys(r);
    keysets::register(r);
    pins::register(r);
    colors::register(r);
    hosted(r);
    focus(r);
    help(r);
    arrangement(r);
    contents::clips(r);
    recording(r);
    lanes::register(r);
    blocks::register(r);
    inspector(r);
    spread::register(r);
    rows::register(r);
    mixer(r);
    beside::register(r);
    notes(r);
    note_tools(r);
    launcher(r);
    contents::slots(r);
    curve(r);
    audio(r);
    inside::ways(r);
    inside::events(r);
    hands::tools_inside(r);
    stretch::register(r);
    curves::ways(r);
    curves::curves(r);
    sampler(r);
    devices(r);
    nested::all(r);
    canvas(r);
    modulators(r);
    page_controls(r);
    fixed(r);
    ahead::writing(r);
    browser(r);
    start::start(r);
    templates::templates(r);
}

const SHIFT_ALT: u8 = SHIFT | ALT;
#[rustfmt::skip]
fn transport(r: &mut Rows) {
    use Run::Do;
    r.section("Transport", Context::Global, SHIFT_ALT);
    r.add("transport.play", &["Space"], "Play or pause", "Start at the playhead, or pause there", Do(Play));
    r.add("transport.stop", &["Home"], "Stop and rewind", "Stop and return to the start of the song", Do(Stop));
    r.add("transport.record", &["R"], "Record audio", "Start or finish recording onto the armed tracks, or a new one if none is armed", Do(Record));
    r.add("transport.loop", &["L"], "Loop", "Repeat the arrangement while playing", Do(Loop));
    r.add("transport.click", &["Ctrl+Shift+M"], "Metronome", "Hear every beat while playing. It stays out of exports", Run::Call(Studio::toggle_click));
    r.add("transport.tap", &["Ctrl+Space"], "Tap tempo", "Tap the beat, and the tempo under the playhead follows", Run::Call(Studio::tap_tempo))
        .when(Studio::tempo_bound)
        .loose(0);
}
/// Tempo and meter. See `tempo.rs`.
#[rustfmt::skip]
fn tempo(r: &mut Rows) {
    use Run::Call;
    fn free(a: &Studio) -> Option<&'static str> {
        a.tempo_bound().or_else(|| a.tempo_led().then_some(super::pace::FOLLOWING))
    }
    fn song(a: &Studio) -> &Session {
        &a.now.session
    }
    fn point(a: &Studio) -> Option<&'static str> {
        free(a).or_else(|| (song(a).point_at(a.cursor) == 0).then_some(session::flow::FIRST_TEMPO))
    }
    fn ramp(a: &Studio) -> Option<&'static str> {
        let last = || song(a).point_at(a.cursor) + 1 >= song(a).points().len();
        free(a).or_else(|| last().then_some(session::flow::LAST_TEMPO))
    }
    fn meter(a: &Studio) -> Option<&'static str> {
        a.tempo_bound()
            .or_else(|| (song(a).meter_at(a.cursor) == 0).then_some(session::flow::FIRST_METER))
    }
    fn later(a: &Studio) -> Option<&'static str> {
        recording_or_live(a).or_else(|| {
            let none = !song(a).sections().iter().any(|s| s.frame > a.cursor);
            none.then_some(super::pace::NO_LATER)
        })
    }
    fn earlier(a: &Studio) -> Option<&'static str> {
        recording_or_live(a).or_else(|| (a.cursor == 0).then_some(super::pace::NO_EARLIER))
    }
    r.section("Tempo and meter", Context::Global, 0);
    r.add("tempo.up", &["Alt+'", "Alt+Keypad +"], "Faster", "Raise the tempo at the playhead by one beat per minute", Call(|a| a.tempo_nudge(1.)))
        .when(free).repeats();
    r.add("tempo.down", &["Alt+;", "Alt+Keypad -"], "Slower", "Lower the tempo at the playhead by one beat per minute", Call(|a| a.tempo_nudge(-1.)))
        .when(free).repeats();
    r.add("tempo.up-fine", &["Alt+Shift+'", "Alt+Shift+Keypad +"], "Slightly faster", "Raise the tempo at the playhead by a hundredth", Call(|a| a.tempo_nudge(0.01)))
        .when(free).repeats();
    r.add("tempo.down-fine", &["Alt+Shift+;", "Alt+Shift+Keypad -"], "Slightly slower", "Lower the tempo at the playhead by a hundredth", Call(|a| a.tempo_nudge(-0.01)))
        .when(free).repeats();
    r.add("tempo.type", &["Ctrl+Alt+Shift+T"], "Type tempo", "Enter the tempo at the playhead, with decimals", Call(Studio::tempo_ask))
        .when(free);
    r.add("tempo.point", &["Alt+Shift+I"], "Add tempo point", "Let the tempo change from the playhead on. Nothing moves yet", Call(Studio::tempo_point))
        .when(free);
    r.add("tempo.remove", &["Ctrl+Alt+Shift+U"], "Remove tempo point", "Take away the tempo point that is in force at the playhead", Call(Studio::tempo_remove))
        .when(point);
    r.add("tempo.ramp", &["Ctrl+Alt+Shift+G"], "Ramp to next tempo", "Move smoothly from this tempo point to the next one, or jump there", Call(Studio::tempo_ramp))
        .when(ramp);
    r.add("tempo.curve", &["Ctrl+Alt+Shift+C"], "Edit tempo curve", "Show the tempo of the song on the automation page, with all of its keys", Call(Studio::tempo_page));
    r.add("tempo.lane", &["Ctrl+Alt+Shift+L"], "Show tempo lane", "Show or hide tempo and meter below the ruler", Call(Studio::tempo_lane_toggle));
    r.add("tempo.next", &["Ctrl+Alt+'"], "Next tempo or meter change", "Move the playhead to where tempo or meter change next", Call(|a| a.tempo_step(1)))
        .when(later);
    r.add("tempo.previous", &["Ctrl+Alt+;"], "Previous tempo or meter change", "Move the playhead to the change before", Call(|a| a.tempo_step(-1)))
        .when(earlier);
    r.add("meter.type", &["Ctrl+Alt+Shift+M"], "Type meter", "Enter the time signature at the playhead, such as 7/8", Call(|a| a.meter_ask(a.cursor, false)))
        .when(Studio::tempo_bound);
    r.add("meter.add", &["Alt+M"], "Change meter from this bar", "Enter another time signature for the bar at the playhead and those after it", Call(|a| a.meter_ask(a.cursor, true)))
        .when(Studio::tempo_bound);
    r.add("meter.remove", &["Ctrl+Alt+Shift+V"], "Remove meter change", "Take away the time signature change that is in force at the playhead", Call(|a| a.meter_remove(a.cursor)))
        .when(meter);
    r.add("meter.later", &[], "Move meter change later", "Begin the time signature in force at the playhead a bar later", Call(|a| a.meter_move(a.cursor, 1)))
        .when(meter).repeats();
    r.add("meter.earlier", &[], "Move meter change earlier", "Begin the time signature in force at the playhead a bar earlier", Call(|a| a.meter_move(a.cursor, -1)))
        .when(meter).repeats();
    r.add("meter.more", &[], "More beats in a bar", "Add a beat to the bars at the playhead", Call(|a| a.meter_step(a.cursor, 1)))
        .when(Studio::tempo_bound).repeats();
    r.add("meter.fewer", &[], "Fewer beats in a bar", "Take a beat off the bars at the playhead", Call(|a| a.meter_step(a.cursor, -1)))
        .when(Studio::tempo_bound).repeats();
    r.add("meter.shorter", &[], "Shorter beats", "Count the next shorter note value", Call(|a| a.meter_unit(a.cursor, 1)))
        .when(Studio::tempo_bound);
    r.add("meter.longer", &[], "Longer beats", "Count the next longer note value", Call(|a| a.meter_unit(a.cursor, -1)))
        .when(Studio::tempo_bound);
}
#[rustfmt::skip]
fn engine(r: &mut Rows) {
    use Run::Call;
    r.section("Engine", Context::Global, 0);
    r.add("go.engine", &["Ctrl+Shift+F9"], "Go to engine load", "How hard the processor works, and which tracks and buses that goes to", Call(Studio::open_engine))
        .when(|a| a.capturing().then_some(TAKING));
    r.add("engine.more-cores", &[], "Mix on more cores", "Share the mix between more processor cores. Playback goes on", Call(|a| a.step_cores(1)));
    r.add("engine.fewer-cores", &[], "Mix on fewer cores", "Leave more of the processor to other programs. Playback goes on", Call(|a| a.step_cores(-1)));
    r.add("engine.auto-cores", &[], "Choose cores automatically", "Mix on every processor core but one", Call(Studio::auto_cores));
    r.add("engine.reset", &[], "Reset peak load", "Forget the highest load, the count of late blocks and how much was stretched simply", Call(Studio::forget_load));
}
#[rustfmt::skip]
fn device(r: &mut Rows) {
    use audio::io::Place;
    use wires::Face;
    use Run::Call;
    r.section("Audio device", Context::Global, 0);
    r.add("go.audio", &["Ctrl+F10"], "Go to audio device", "Sound system, device, latency, connectors, monitors and hardware", Call(Studio::open_audio))
        .when(|a| a.capturing().then_some(TAKING));
    for (id, name, about, face) in [
        ("go.audio-device", "Audio page: device", "Sound system, device, rate, buffer, channels, latency and dropouts", Face::Device),
        ("go.audio-set", "Audio page: several devices", "Use several sound cards as one, with the clock of one of them", Face::Set),
        ("go.audio-monitors", "Audio page: monitors", "Two pairs of speakers, headphones and the outputs for previews", Face::Monitors),
        ("go.audio-connectors", "Audio page: connectors", "Name the inputs and outputs of the device and put them together", Face::Connectors),
        ("go.audio-hardware", "Audio page: hardware", "Measure a round trip, and play a song with hardware once in real time", Face::Hardware),
        ("go.audio-used", "Audio page: in use", "Which speakers, tracks, devices and modules use a connector, where two clash, and the offsets of clocks", Face::Used),
        ("go.audio-missing", "Audio page: missing routes", "What the project asks for and this device does not have", Face::Missing),
        ("go.audio-check", "Audio page: system check", "What the computer has for sound without gaps, and a silent test of the device", Face::Check),
    ] {
        r.add(id, &[], name, about, Call(match face {
            Face::Device => |a| a.open_face(Face::Device),
            Face::Set => |a| a.open_face(Face::Set),
            Face::Check => |a| a.open_face(Face::Check),
            Face::Monitors => |a| a.open_face(Face::Monitors),
            Face::Connectors => |a| a.open_face(Face::Connectors),
            Face::Hardware => |a| a.open_face(Face::Hardware),
            Face::Used => |a| a.open_face(Face::Used),
            Face::Missing => |a| a.open_face(Face::Missing),
        }))
            .when(|a| a.capturing().then_some(TAKING));
    }
    r.add("audio.dim", &["Ctrl+Shift+F5"], "Dim speakers", "Turn both pairs of speakers down, and up again. Exports stay as they are", Call(Studio::dim_toggle));
    r.add("audio.mono", &["Ctrl+Shift+F11"], "Mono speakers", "Hear both pairs of speakers in mono. Exports stay as they are", Call(Studio::mono_toggle));
    r.add("audio.main", &[], "Main speakers on or off", "Mute or hear the first pair of speakers", Call(|a| a.place_toggle(Place::Main)));
    r.add("audio.second", &["Ctrl+Shift+F7"], "Second speakers on or off", "Hear the mix on another pair of outputs", Call(|a| a.place_toggle(Place::Second)));
    r.add("audio.phones", &["Ctrl+Shift+F8"], "Headphones on or off", "Hear the mix on the outputs for headphones", Call(|a| a.place_toggle(Place::Phones)));
    r.add("audio.measure", &[], "Measure round trip", "Play a test signal and find it in an input, to the sample", Call(Studio::measure))
        .when(|a| a.capturing().then_some(TAKING).or_else(|| a.play.is_some().then_some("Stop playback first")));
    r.add("file.export-live", &["Ctrl+Shift+F12"], "Export in real time", "Play the song once with its hardware devices, then export the master", Call(Studio::export_live))
        .when(|a| recording_or_live(a).or_else(|| a.unwired()));
    r.add("file.stems-live", &[], "Export stems in real time", "Play the song once with its hardware devices, then export a file for every track", Call(Studio::stems_live))
        .when(|a| recording_or_live(a).or_else(|| a.unwired()));
    r.add("track.bounce-live", &[], "Bounce track in real time", "Play the song once with its hardware devices, then turn the track into audio", Call(Studio::bounce_live))
        .when(|a| recording_or_live(a).or_else(|| a.unwired()));
}
#[rustfmt::skip]
fn files(r: &mut Rows) {
    use Run::{Call, Do};
    r.section("Files", Context::Global, SHIFT_ALT);
    r.add("file.new", &["Ctrl+N", "Ctrl+T"], "New session", "Start a new project in a tab of its own", Do(New));
    r.add("file.browse", &["Ctrl+I", "Ctrl+O"], "Open or import", "Browse for sessions, audio and MIDI files", Do(Browse));
    r.add("file.save", &["Ctrl+S"], "Save", "Write the project over its file, and keep the version before as a backup", Do(Save));
    r.add("file.save-as", &["Ctrl+Shift+S"], "Save as", "Write the project under a new name, and go on with that file", Call(Studio::save_as))
        .when(prompts);
    r.add("file.save-copy", &[], "Save a copy", "Write a copy with the time in its name. The project keeps its own file", Call(Studio::save_copy))
        .when(|a| a.filing().then_some(BUSY));
    r.add("file.open-backup", &[], "Open version before last save", "Open the backup beside the project's file in a tab of its own", Call(Studio::open_backup))
        .when(|a| recording_or_live(a).or_else(|| a.no_backup()));
    r.add("file.export", &["Ctrl+E"], "Export master", "Render the song with the settings of the export page", Do(Export));
    r.add("file.export-options", &["Ctrl+Shift+E"], "Export and loudness options", "Choose range, format, loudness and tails, or measure the song", Call(Studio::open_mastering))
        .when(recording_or_live);
    r.add("file.export-which", &[], "Choose what is exported", "One file of a range, the loop or the marked time, or a file for each part between markers", Call(Studio::export_which));
    r.add("file.export-names", &[], "Names of exported files", "Make names from fields such as {project} and {take}, and see what comes of them", Call(Studio::names_ask))
        .when(|a| a.filing().then_some(BUSY));
    r.add("file.export-tags", &[], "Tags of exported files", "Title, artist, album and year of the song, and whether files say its tempo and key", Call(Studio::tags_ask))
        .when(recording_or_live);
    r.add("file.exchange", &["Ctrl+Shift+F1"], "Import and export page", "Options for imported files, projects of other programs and MIDI", Call(Studio::open_exchange))
        .when(recording_or_live);
    r.add("file.export-types", &[], "Export by stem type", "Write one file for each stem type to a new folder, through the effects on their way to the master", Call(Studio::export_types))
        .when(Studio::types_refusal);
    r.add("file.export-dawproject", &[], "Export DAWproject", "Write the project in the format that many other DAWs open", Call(Studio::export_dawproject))
        .when(writable);
    r.add("file.renew", &[], "Bring project up to date", "Turn what older projects had, such as groups with numbers and the room, into what does the same now", Call(Studio::renew_project))
        .when(Studio::renew_refusal);
    r.add("file.export-folder", &[], "Export project folder", "Unpack the project into audio files and a readable description", Call(Studio::export_folder))
        .when(writable);
    r.add("file.export-midi", &[], "Export all MIDI", "Write every track of notes with tempo and meter to one MIDI file", Call(Studio::export_midi))
        .when(writable);
    r.add("file.export-clips", &[], "Export selected clips", "Write the selected clips as audio files, without track effects", Call(Studio::export_clips))
        .when(writable);
    r.add("file.export-parts", &[], "Export stems and MIDI", "Write stems of every track and a MIDI file to a new folder", Call(Studio::export_parts))
        .when(writable);
    r.add("file.results", &[], "Import and export results", "See what the last import or export kept, changed and left out, or what became of older parts", Call(Studio::open_results))
        .when(|a| recording_or_live(a).or_else(|| a.exchange.last.is_none().then_some("Nothing was imported or exported yet")));
    r.add("file.cancel-exchange", &[], "Cancel import or export", "Stop the import or export that is running. Nothing changes", Call(Studio::exchange_cancel))
        .when(|a| (!a.exchange_pending()).then_some("No import or export is running"));
    r.add("file.library", &["Ctrl+B"], "Browser", "Find devices, presets, samples, clips and plug-ins in a panel beside the work", Call(Studio::browser_panel));
    r.add("file.rename-project", &["Ctrl+Shift+F2"], "Rename project", "Change the project name. Save as then suggests it", Call(Studio::project_name_open))
        .when(prompts);
}
/// The browser and named presets. See `browser.rs`.
#[rustfmt::skip]
fn presets(r: &mut Rows) {
    use Run::Call;
    fn device(a: &Studio) -> Option<&'static str> {
        recording_or_live(a).or_else(|| a.no_device())
    }
    fn pad(a: &Studio) -> Option<&'static str> {
        recording_or_live(a).or_else(|| a.pad_here().is_none().then_some("Open the pads of a drum machine first"))
    }
    /// Saving goes on during playback, but not into a take.
    fn save(a: &Studio, why: Option<&'static str>) -> Option<&'static str> {
        a.capturing().then_some(TAKING).or_else(|| a.no_library()).or(why)
    }
    r.section("Presets", Context::Global, 0);
    r.add("browser.popup", &["Ctrl+Shift+W"], "Find something to add", "Open the browser as a window: devices, presets, samples, clips and plug-ins", Call(Studio::browser_popup))
        .when(recording_or_live);
    r.add("preset.replace", &["Ctrl+Shift+J"], "Try other presets here", "Browse for the device in focus. Each preset is tried in its place, and Esc undoes it", Call(Studio::browser_replace))
        .when(device);
    r.add("preset.replace-pad", &[], "Try other sounds on this pad", "Browse for the chosen pad of the drum machine", Call(Studio::browser_replace_pad))
        .when(pad);
    r.add("preset.next", &["Ctrl+Alt+7"], "Next preset", "Load the next preset of the device in focus", Call(|a| a.preset_step(1)))
        .when(device);
    r.add("preset.previous", &["Ctrl+Alt+6"], "Previous preset", "Load the preset before for the device in focus", Call(|a| a.preset_step(-1)))
        .when(device);
    r.add("preset.save", &["Ctrl+Shift+K"], "Save device as preset", "Keep the device in focus in your library, under a name", Call(|a| a.device_save(false)))
        .when(|a| save(a, a.no_device()));
    r.add("preset.save-pad", &[], "Save pad as preset", "Keep the chosen sound of the drum machine in your library", Call(|a| a.device_save(true)))
        .when(|a| save(a, pad(a)));
    r.add("preset.save-chain", &[], "Save chain as preset", "Keep all devices of this channel with their modulators, in order", Call(Studio::chain_save))
        .when(|a| save(a, a.no_chain()));
    r.add("preset.save-track", &[], "Save track as preset", "Keep the track or folder with its devices and mixer settings, and what it plays if you like", Call(Studio::track_save))
        .when(|a| save(a, a.now.session.tracks.is_empty().then_some(NO_TRACKS)));
    r.add("preset.save-clip", &[], "Save clip as preset", "Keep the selected clip with its notes or audio and its own curves", Call(Studio::clip_save))
        .when(|a| save(a, a.no_clip()));
    r.add("preset.save-pattern", &[], "Save drum pattern as preset", "Keep the notes of the selected clip for any drum machine", Call(Studio::pattern_save))
        .when(|a| save(a, a.no_pattern()));
    r.add("preset.save-curve", &[], "Save automation curve as preset", "Keep the selected points of the automation page, or its whole curve", Call(Studio::curve_save))
        .when(|a| save(a, a.curve_drawn().is_err().then_some("Choose a curve with two points first")));
    r.add("preset.default", &[], "Save as default", "New devices of this sort begin like the one in focus", Call(Studio::default_save))
        .when(|a| save(a, a.no_default(false)));
    r.add("preset.default-forget", &[], "Forget default", "New devices of this sort begin with the settings of the factory again", Call(Studio::default_forget))
        .when(|a| save(a, a.no_default(true)));
}
/// Keys of the browser. They stay as they are, like those of every list.
#[rustfmt::skip]
fn browser(r: &mut Rows) {
    use super::browser::Key as B;
    r.section("Browser", Context::Browser, 0);
    let mut add = |id: &'static str, keys: &[&str], name, about, run: fn(&mut Studio) -> Result<()>| {
        r.add(id, keys, name, about, Run::Call(run)).typing = false;
    };
    add("browse.use", &["Enter", "Keypad Enter"], "Use result", "Put it on the track, in place of a device, or choose a filter", |a| a.browser_key(B::Use(false)));
    add("browse.use-new", &["Shift+Enter"], "Use result on a new track", "Leave the selected track as it is", |a| a.browser_key(B::Use(true)));
    add("browse.close", &["Esc"], "Leave browser", "Cancel the window, or give the keys back to the project", |a| a.browser_key(B::Close));
    add("browse.side", &["Tab"], "Between filters and results", "Go to the columns of filters, or back", |a| a.browser_key(B::Side(1)));
    add("browse.side-back", &["Shift+Tab"], "Between results and filters", "Go to the columns of filters, or back", |a| a.browser_key(B::Side(-1)));
    add("browse.erase", &["Backspace"], "Delete a character of the search", "Delete the last character", |a| a.browser_key(B::Erase));
    add("browse.wipe", &["Ctrl+Backspace"], "Clear search and filters", "Show everything again", |a| a.browser_key(B::Wipe));
    add("browse.hear", &["Ctrl+Space"], "Hear result", "Play the chosen result, or stop. The project is not changed", |a| a.browser_key(B::Hear));
    add("browse.all", &["Alt+H"], "Hear all results", "Play what the filters leave one after the other, a few seconds each, or stop", |a| a.browser_key(B::All));
    add("browse.auto", &["Alt+A"], "Hear while choosing", "Play every result as it is chosen, or only when asked", |a| a.browser_key(B::Auto));
    add("browse.fit", &["Alt+B"], "Samples in tempo", "Samples follow the tempo of the song and begin on a beat, or stay as they are", |a| a.browser_key(B::Fit));
    add("browse.keep", &["Alt+R"], "Keep mappings", "Whether curves, mappings and modulation go on with a new device", |a| a.browser_key(B::Keep));
    add("browse.mark", &["Insert"], "Mark result", "Change several results at once: descriptions, favorites, collections", |a| a.browser_key(B::Mark));
    add("browse.favorite", &["Alt+F"], "Favorite", "Add the result to your favorites, or take it out", |a| a.browser_key(B::Favorite));
    add("browse.describe", &["Alt+E"], "Describe result", "Change name, category, tags, creator, comment, rating, key and tempo", |a| a.browser_key(B::Describe));
    add("browse.collect", &["Alt+C"], "Add to collection", "Put the marked results into a collection of yours, or take them out", |a| a.browser_key(B::Collect));
    add("browse.search", &["Alt+S"], "Save search as collection", "A collection that always holds what this search finds", |a| a.browser_key(B::Search));
    add("browse.sort", &["Alt+O"], "Sort by something else", "Name, date, rating, use and more", |a| a.browser_key(B::Order(1)));
    add("browse.sort-back", &["Alt+Shift+O"], "Sort by the one before", "Go back through the ways to sort", |a| a.browser_key(B::Order(-1)));
    add("browse.swap", &["Alt+W"], "Panel or window", "Go from the panel to the window and back", |a| a.browser_key(B::Swap));
    add("browse.delete", &["Alt+Delete"], "Delete preset or collection", "Delete your own preset from disk, or the chosen collection. It asks first", |a| a.browser_key(B::Delete));
    add("browse.inside", &["Alt+I"], "Look into project", "List the tracks, buses, scenes and clips of the chosen project, to bring some of them in", |a| a.browser_key(B::Inside));
    let mut held = |id: &'static str, keys: &[&str], name, about, run: fn(&mut Studio) -> Result<()>| {
        r.add(id, keys, name, about, Run::Call(run)).repeats();
    };
    held("browse.up", &["Up"], "Previous result", "Move up the results or the column", |a| a.browser_key(B::Move(-1)));
    held("browse.down", &["Down"], "Next result", "Move down the results or the column", |a| a.browser_key(B::Move(1)));
    held("browse.page-up", &["Page Up"], "Results up", "Move up by a page", |a| a.browser_key(B::Leaf(-1)));
    held("browse.page-down", &["Page Down"], "Results down", "Move down by a page", |a| a.browser_key(B::Leaf(1)));
    held("browse.first", &["Home"], "First result", "Move to the first line", |a| a.browser_key(B::Edge(false)));
    held("browse.last", &["End"], "Last result", "Move to the last line", |a| a.browser_key(B::Edge(true)));
    held("browse.left", &["Left"], "Column to the left", "Go to the column before, or turn a choice back", |a| a.browser_key(B::Across(-1)));
    held("browse.right", &["Right"], "Column to the right", "Go to the next column or the results, or turn a choice on", |a| a.browser_key(B::Across(1)));
    held("browse.louder", &["Alt+Up"], "Preview louder", "Raise the level of what is heard here. The song stays as it is", |a| a.browser_key(B::Level(1)));
    held("browse.quieter", &["Alt+Down"], "Preview quieter", "Lower the level of what is heard here", |a| a.browser_key(B::Level(-1)));
}
/// Open projects and what belongs to them. See `projects.rs`.
#[rustfmt::skip]
fn projects(r: &mut Rows) {
    use Run::Call;
    fn away(a: &Studio) -> Option<&'static str> {
        recording_or_live(a).or_else(|| (a.bounce.is_some() || a.mastering_busy() || a.mix.pending.is_some() || a.job.is_some()).then_some(BUSY))
    }
    fn several(a: &Studio) -> Option<&'static str> {
        (a.tab_count() < 2).then_some("No other project is open")
    }
    fn quiet(a: &Studio) -> Option<&'static str> {
        recording_or_live(a).or_else(|| a.busy().then_some(BUSY))
    }
    r.section("Projects", Context::Global, 0);
    r.add("project.next", &["Ctrl+Tab"], "Next open project", "Show the project in the next tab", Call(|a| a.tab_step(1)))
        .when(|a| away(a).or_else(|| several(a)));
    r.add("project.previous", &["Ctrl+Shift+Tab"], "Previous open project", "Show the project in the tab before", Call(|a| a.tab_step(-1)))
        .when(|a| away(a).or_else(|| several(a)));
    r.add("project.close", &["Ctrl+W"], "Close project", "Close this tab. Unsaved changes are asked about", Call(|a| a.tab_close(a.shelf.at)))
        .when(away);
    r.add("project.reopen", &["Ctrl+Shift+T"], "Reopen closed project", "Open the project again that was closed last", Call(Studio::tab_reopen))
        .when(|a| away(a).or_else(|| (a.closed_files() == 0).then_some("No closed project with a file")));
    r.add("project.move-left", &["Alt+["], "Move tab left", "Move this project's tab one place to the left", Call(|a| a.tab_carry(-1)))
        .when(|a| (a.shelf.at == 0).then_some("Already at the end"));
    r.add("project.move-right", &["Alt+]"], "Move tab right", "Move this project's tab one place to the right", Call(|a| a.tab_carry(1)))
        .when(|a| (a.shelf.at + 1 == a.tab_count()).then_some("Already at the end"));
    r.add("project.recent", &["Ctrl+R"], "Recent projects", "Choose one of the projects that were open lately", Call(|a| a.show_list(Scope::Recent)));
    r.add("project.reopen-all", &[], "Open last projects on start", "Open the projects of the last session again when the program starts", Call(Studio::toggle_reopen));
    r.add("project.page", &["Alt+P"], "Project page", "Notes about the project, templates, snapshots and self-contained copies", Call(Studio::open_project_page))
        .when(|a| a.capturing().then_some(TAKING));
    r.add("project.rate-up", &[], "Higher sample rate for the project", "Work everything out at the next higher rate. Nothing in the project moves", Call(|a| a.project_rate_step(1)))
        .when(quiet);
    r.add("project.rate-down", &[], "Lower sample rate for the project", "Work everything out at the next lower rate. Nothing in the project moves", Call(|a| a.project_rate_step(-1)))
        .when(quiet);
    r.add("project.collect", &["Ctrl+Shift+L"], "Collect and save", "Write one file with everything in it, and check it by reading it back", Call(Studio::collect_ask))
        .when(quiet);
    r.add("project.save-template", &["Alt+Shift+T"], "Save as template", "Keep this project as a starting point for new ones", Call(Studio::template_ask))
        .when(|a| a.busy().then_some(BUSY));
    r.add("project.templates", &["Alt+T"], "New from template", "Choose a template and start a new project from it", Call(|a| a.show_list(Scope::Templates)));
    r.add("project.versions", &["Alt+V"], "Snapshots", "Choose one of the automatic snapshots and open it in a new tab", Call(|a| a.show_list(Scope::Versions)));
    r.add("project.snapshot", &["Alt+Shift+V"], "Snapshot now", "Write a snapshot without waiting for the timer", Call(Studio::snapshot))
        .when(quiet);
}
#[rustfmt::skip]
fn editing(r: &mut Rows) {
    use Run::{Call, Do};
    r.section("Edit", Context::Global, SHIFT_ALT);
    r.add("edit.undo", &["Ctrl+Z"], "Undo", "Take back the last change", Do(Undo));
    r.add("edit.redo", &["Ctrl+Shift+Z", "Ctrl+Y"], "Redo", "Bring back the last change taken back", Do(Redo));
    r.add("edit.split", &["S"], "Split clip", "Cut the selected clips at the playhead, or at both ends of the marked time", Do(Split));
    r.add("edit.duplicate", &["Ctrl+D"], "Duplicate clip", "Repeat the selected clips, tracks or marked time right after themselves", Do(Duplicate));
    r.add("edit.delete", &["Delete", "Backspace"], "Delete clip", "Delete the selected clips, tracks, or what lies in the marked time", Do(Delete));
    r.add("edit.snap", &["G"], "Snap to grid", "Hold clip and note edits to the grid", Do(Snap));
    r.add("edit.next-clip", &[], "Select next clip", "Select the following clip on this track", Call(|a| a.step_clip(1)))
        .when(|a| recording_or_live(a).or_else(|| a.clip_beside(1).is_none().then_some("There is no later clip")));
    r.add("edit.previous-clip", &[], "Select previous clip", "Select the clip before this one", Call(|a| a.step_clip(-1)))
        .when(|a| recording_or_live(a).or_else(|| a.clip_beside(-1).is_none().then_some("There is no earlier clip")));
    r.add("edit.history", &["Ctrl+H"], "Edit history", "List every step that can be undone, and go back or ahead to any of them", Call(|a| a.show_list(Scope::History)));
}
#[rustfmt::skip]
fn markers(r: &mut Rows) {
    use Run::Call;
    fn some(a: &Studio) -> Option<&'static str> {
        recording_or_live(a).or_else(|| a.flag_here().is_none().then_some("Add a marker first"))
    }
    r.section("Markers", Context::Global, 0);
    r.add("marker.add", &["Ctrl+M"], "Add marker", "Add a named marker at the playhead", Call(Studio::flag_add))
        .when(|a| recording_or_live(a).or_else(|| {
            let taken = a.now.session.cues.iter().any(|f| f.frame == a.cursor);
            taken.then_some("There is a marker already")
        }));
    r.add("marker.next", &["Ctrl+."], "Next marker", "Move the playhead to the next marker", Call(|a| a.flag_step(1)))
        .when(|a| recording_or_live(a).or_else(|| {
            let later = a.now.session.cues.iter().any(|f| f.frame > a.cursor);
            (!later).then_some("No later marker")
        }));
    r.add("marker.previous", &["Ctrl+,"], "Previous marker", "Move the playhead to the marker before", Call(|a| a.flag_step(-1)))
        .when(|a| recording_or_live(a).or_else(|| {
            let earlier = a.now.session.cues.iter().any(|f| f.frame < a.cursor);
            (!earlier).then_some("No earlier marker")
        }));
    r.add("marker.list", &["Ctrl+J"], "Jump to marker", "Choose a marker by name", Call(|a| a.show_list(Scope::Flags)));
    r.add("marker.rename", &["Alt+N"], "Rename marker", "Rename the chosen marker, or the last one before the playhead", Call(Studio::flag_rename))
        .when(some);
    r.add("marker.move", &["Alt+Shift+M"], "Move marker to playhead", "Bring the chosen marker, or the last one before it, to the playhead", Call(Studio::flag_move))
        .when(|a| some(a).or_else(|| {
            let taken = a.now.session.cues.iter().any(|f| f.frame == a.cursor);
            let own = a.flag_here().is_some_and(|i| a.now.session.cues[i].frame == a.cursor);
            (taken && !own).then_some("There is a marker already")
        }));
    r.add("marker.remove", &["Alt+Shift+N"], "Remove marker", "Remove the chosen marker, or the last one before the playhead", Call(Studio::flag_remove))
        .when(some);
}
/// The key of the project and its changes. See `notetools.rs`.
#[rustfmt::skip]
fn project_key(r: &mut Rows) {
    use Run::Call;
    fn beside(a: &Studio, d: i32) -> Option<&'static str> {
        let none = a.key_beside(d).is_none();
        recording_or_live(a).or_else(|| none.then_some(if d > 0 { "No later key change" } else { "No earlier key change" }))
    }
    r.section("Key of the project", Context::Global, 0);
    r.add("key.choose", &[], "Project key", "Choose root and scale at the playhead. Everything that knows about keys follows", Call(Studio::key_choose))
        .when(recording_or_live);
    r.add("key.change", &[], "Add key change", "Begin another key at the playhead", Call(Studio::key_change))
        .when(recording_or_live);
    r.add("key.remove", &[], "Remove key change", "Take away the change before the playhead, or the key of the project", Call(Studio::key_remove))
        .when(|a| recording_or_live(a).or_else(|| a.no_key_here()));
    r.add("key.next", &[], "Next key change", "Move the playhead to the next key change", Call(|a| a.key_step(1)))
        .when(|a| beside(a, 1));
    r.add("key.previous", &[], "Previous key change", "Move the playhead to the key change before", Call(|a| a.key_step(-1)))
        .when(|a| beside(a, -1));
    r.add("key.earlier", &[], "Move key change earlier", "Move the change before the playhead a grid step earlier", Call(|a| a.key_nudge(-1)))
        .when(|a| recording_or_live(a).or_else(|| a.key_place(-1).err()));
    r.add("key.later", &[], "Move key change later", "Move the change before the playhead a grid step later", Call(|a| a.key_nudge(1)))
        .when(|a| recording_or_live(a).or_else(|| a.key_place(1).err()));
}
#[rustfmt::skip]
fn tracks(r: &mut Rows) {
    use Run::Call;
    fn some_track(a: &Studio) -> Option<&'static str> {
        a.now.session.tracks.is_empty().then_some(NO_TRACKS)
    }
    fn changeable(a: &Studio) -> Option<&'static str> {
        some_track(a).or_else(|| recording_or_live(a))
    }
    fn rowed(a: &Studio) -> Option<&'static str> {
        some_track(a).or_else(|| a.capturing().then_some(TAKING))
    }
    fn foldered(a: &Studio) -> Option<&'static str> {
        let own = a.now.session.tracks.get(a.now.track).is_some_and(|t| t.lane.folder != 0);
        (a.arrange.folder.is_none() && a.group_here().is_none() && !own).then_some("Select a folder first")
    }
    fn mixable(a: &Studio) -> Option<&'static str> {
        some_track(a).or_else(|| a.capturing().then_some(TAKING))
    }
    r.section("Track", Context::Global, SHIFT_ALT);
    r.add("track.rename", &["Ctrl+F2"], "Rename track", "Change the name of the selected track or folder", Call(Studio::rename_row))
        .when(|a| prompts(a).or_else(|| some_track(a)));
    r.add("track.bounce", &["Ctrl+Shift+B"], "Bounce track to audio", "Print the track and its effects to a new track, and mute this one", Call(Studio::bounce_track))
        .when(|a| {
            recording_or_live(a)
                .or_else(|| some_track(a))
                .or_else(|| a.busy().then_some(BUSY))
        });
    r.add("track.next", &["Alt+."], "Select next track", "Select the track or folder below and scroll to it", Call(|a| a.step_row(1, false)))
        .when(rowed);
    r.add("track.previous", &["Alt+,"], "Select previous track", "Select the track or folder above and scroll to it", Call(|a| a.step_row(-1, false)))
        .when(rowed);
    r.add("track.find", &["Ctrl+F"], "Find track", "Choose a track or folder by name", Call(|a| a.show_list(Scope::Tracks)))
        .when(mixable);
    r.add("track.filter", &["Ctrl+Shift+F"], "Filter tracks", "Show only tracks and folders with a name you type. Nothing shows all", Call(Studio::filter_tracks))
        .when(mixable);
    r.add("track.duplicate", &["Alt+D"], "Duplicate track", "Copy the selected tracks or folder with everything on them", Call(Studio::duplicate_tracks))
        .when(changeable);
    r.add("track.delete", &["Ctrl+Delete"], "Delete track", "Delete the selected tracks, or the folder with everything in it", Call(Studio::delete_tracks))
        .when(changeable);
    r.add("track.copy", &["Ctrl+Alt+C"], "Copy track", "Copy the selected tracks or folder, for this project or another", Call(Studio::copy_tracks))
        .when(some_track);
    r.add("track.paste", &["Ctrl+Alt+V"], "Paste track", "Add the copied tracks below the selected one, with their audio", Call(Studio::paste_copied_tracks))
        .when(|a| recording_or_live(a).or_else(|| {
            let ready = matches!(a.shelf.copied, Some((_, arrange::Copied::Tracks(_))));
            (!ready).then_some("Copy a track first")
        }));
    r.add("track.up", &["Alt+Shift+,"], "Move track up", "Move the selected tracks or folder up, into and out of folders", Call(|a| a.move_chosen(-1)))
        .when(|a| changeable(a).or_else(|| a.next_place(-1).err()));
    r.add("track.down", &["Alt+Shift+."], "Move track down", "Move the selected tracks or folder down, into and out of folders", Call(|a| a.move_chosen(1)))
        .when(|a| changeable(a).or_else(|| a.next_place(1).err()));
    r.add("track.group", &["Ctrl+G"], "Group tracks in folder", "Put the selected tracks into a new folder with a bus of its own", Call(Studio::group_tracks))
        .when(changeable);
    r.add("track.ungroup", &["Ctrl+Shift+G"], "Remove folder", "Take the folder away and keep its tracks", Call(Studio::ungroup_tracks))
        .when(|a| changeable(a).or_else(|| foldered(a)));
    r.add("track.folder-bus", &[], "Folder bus on or off", "Give the folder a bus that its tracks feed, or take it away", Call(Studio::folder_bus))
        .when(|a| changeable(a).or_else(|| foldered(a)));
    r.add("track.fold", &["Alt+O"], "Fold or unfold", "Hide or show the tracks of the selected folder", Call(Studio::fold_here))
        .when(foldered);
    r.add("track.fold-all", &["Alt+Shift+O"], "Fold or unfold all", "Hide or show the tracks of every folder", Call(Studio::fold_all))
        .when(|a| a.now.session.folders.is_empty().then_some("There are no folders yet"));
    r.add("track.color-next", &["Alt+H"], "Next track color", "Give the selected tracks or folder the next color", Call(|a| a.track_color(1)))
        .when(changeable);
    r.add("track.color-previous", &["Alt+Shift+H"], "Previous track color", "Give the selected tracks or folder the color before", Call(|a| a.track_color(-1)))
        .when(changeable);
    r.add("track.taller", &["Ctrl+Shift+]"], "Taller track", "Make the rows of the selected tracks taller", Call(|a| a.track_height(1)))
        .when(changeable);
    r.add("track.shorter", &["Ctrl+Shift+["], "Shorter track", "Make the rows of the selected tracks shorter", Call(|a| a.track_height(-1)))
        .when(changeable);
    r.add("source.choose", &[], "Listen to", "Choose what this device, side input, module or modulator listens to from a list with a search", Call(Studio::source_list))
        .when(Studio::source_refusal);
    r.add("source.place", &[], "Listen at another place", "Hear the source after its fader, before it, or before its devices", Call(Studio::source_place_now))
        .when(Studio::source_place_refusal);
    r.add("source.hear", &[], "Hear the key", "Hear the key of this device in its place until you leave its page, or hear the device again", Call(Studio::source_hear))
        .when(Studio::source_hear_refusal);
    r.add("source.listeners", &[], "Who listens", "Show everything that listens to this track or bus", Call(Studio::listeners_now))
        .when(Studio::listeners_refusal);
    r.add("track.copy-devices", &["Alt+E"], "Copy devices", "Copy the devices, sound devices and patch of the selected track", Call(Studio::copy_devices))
        .when(|a| some_track(a).or_else(|| {
            let t = a.now.session.tracks.get(a.now.track);
            t.is_some_and(|t| arrange::Carried::of(&t.lane).count() == 0).then_some("This track has no devices")
        }));
    r.add("track.paste-devices", &["Alt+Shift+E"], "Paste devices", "Add the copied devices after those of the selected tracks", Call(Studio::paste_copied_devices))
        .when(|a| changeable(a).or_else(|| {
            let Some((_, arrange::Copied::Devices(list))) = &a.shelf.copied else {
                return Some("Copy devices first");
            };
            a.reached().into_iter().find_map(|i| list.refusal(&a.now.session.tracks[i].lane))
        }));
    r.add("track.mute", &[], "Mute track", "Silence the selected track, or bring it back", Call(|a| a.action(Mute(a.now.track))))
        .when(mixable);
    r.add("track.solo", &[], "Solo track", "Hear only the selected track and other solos, or it alone if the settings say so", Call(|a| a.action(Solo(a.now.track))))
        .when(mixable);
    r.add("track.solo-only", &[], "Solo track alone", "Hear only the selected track, and clear every other solo", Call(Studio::solo_here))
        .when(mixable);
    r.add("track.solo-add", &[], "Add track to the solos", "Solo the selected track beside others, or end its solo, whatever the settings say about other solos", Call(Studio::solo_add_here))
        .when(mixable);
    r.add("track.solo-safe", &[], "Solo safe track", "Keep the selected track heard whatever else is soloed", Call(Studio::solo_safe_here))
        .when(changeable);
    r.add("track.clear-solos", &["Ctrl+U"], "Clear all solos", "Turn off every solo of tracks and buses", Call(Studio::solos_clear))
        .when(|a| mixable(a).or_else(|| (!a.soloed()).then_some("Nothing is soloed")));
    r.add("track.clear-mutes", &["Ctrl+Shift+U"], "Clear all mutes", "Turn off every mute of tracks and buses", Call(Studio::mutes_clear))
        .when(|a| mixable(a).or_else(|| (!a.muted()).then_some("Nothing is muted")));
}
/// What part of the music a strip is. See `stemtypes.rs`.
#[rustfmt::skip]
fn stem_types(r: &mut Rows) {
    use super::stemtypes::All;
    use session::stemtypes::Type;
    use Run::Call;
    r.section("Stem types", Context::Global, 0);
    r.add("stem.drums", &[], "Mark as drums", "Say that the selected tracks, folder or bus are drums. Nothing sounds different unless drums have a trim", Call(|a| a.stem_mark(Some(Type::Drums))))
        .when(Studio::stem_mark_refusal);
    r.add("stem.bass", &[], "Mark as bass", "Say that the selected tracks, folder or bus are the bass", Call(|a| a.stem_mark(Some(Type::Bass))))
        .when(Studio::stem_mark_refusal);
    r.add("stem.voice", &[], "Mark as voice", "Say that the selected tracks, folder or bus are voices", Call(|a| a.stem_mark(Some(Type::Voice))))
        .when(Studio::stem_mark_refusal);
    r.add("stem.melody", &[], "Mark as melody", "Say that the selected tracks, folder or bus are the melody", Call(|a| a.stem_mark(Some(Type::Melody))))
        .when(Studio::stem_mark_refusal);
    r.add("stem.harmony", &[], "Mark as harmony", "Say that the selected tracks, folder or bus are the harmony", Call(|a| a.stem_mark(Some(Type::Harmony))))
        .when(Studio::stem_mark_refusal);
    r.add("stem.effects", &[], "Mark as effects", "Say that the selected tracks, folder or bus are effects, such as a reverb that others send to", Call(|a| a.stem_mark(Some(Type::Effects))))
        .when(Studio::stem_mark_refusal);
    r.add("stem.other", &[], "Mark as other", "Say that the selected tracks, folder or bus are something else than the usual types", Call(|a| a.stem_mark(Some(Type::Other))))
        .when(Studio::stem_mark_refusal);
    r.add("stem.none", &[], "Remove stem type", "Take the mark of the selected tracks, folder or bus away. A folder around them still counts", Call(|a| a.stem_mark(None)))
        .when(Studio::stem_mark_refusal);
    r.add("stem.name", &[], "Name a stem type", "Type a stem type for the selected tracks, folder or bus, also one of your own", Call(Studio::stem_name))
        .when(|a| prompts(a).or_else(|| a.stem_mark_refusal()));
    r.add("stem.select", &[], "Select all of this stem type", "Select every track of the type that the selected one has", Call(|a| a.stem_all(All::Select)))
        .when(Studio::stem_all_refusal);
    r.add("stem.solo", &[], "Solo all of this stem type", "Hear only what has the type of the selected track, or end that", Call(|a| a.stem_all(All::Solo)))
        .when(Studio::stem_all_refusal);
    r.add("stem.mute", &[], "Mute all of this stem type", "Silence everything of the type of the selected track, or bring all of it back", Call(|a| a.stem_all(All::Mute)))
        .when(Studio::stem_all_refusal);
    r.add("stem.disarm", &[], "Disarm all of this stem type", "Tracks of the type of the selected one no longer record", Call(|a| a.stem_all(All::Disarm)))
        .when(Studio::stem_all_refusal);
    r.add("stem.color", &[], "Color all of this stem type", "Give every track of this type the color of the selected one", Call(|a| a.stem_all(All::Color)))
        .when(Studio::stem_all_refusal);
    r.add("stem.trim-up", &[], "Raise trim of this stem type", "Make everything of the type of the selected track louder by a decibel", Call(|a| a.stem_trim(1))).repeats()
        .when(Studio::stem_all_refusal);
    r.add("stem.trim-down", &[], "Lower trim of this stem type", "Make everything of the type of the selected track softer by a decibel", Call(|a| a.stem_trim(-1))).repeats()
        .when(Studio::stem_all_refusal);
    r.add("stem.trim-reset", &[], "Reset trim of this stem type", "Play everything of the type of the selected track at the level of its own faders", Call(Studio::stem_trim_reset))
        .when(Studio::stem_all_refusal);
}
/// Audio made of what is there. See `bounce.rs`.
#[rustfmt::skip]
fn bounces(r: &mut Rows) {
    use Run::Call;
    r.section("Bounce", Context::Global, 0);
    r.add("bounce.page", &["Ctrl+Alt+Shift+P"], "Go to Bounce page", "What is bounced, where it is taken, its tail, files and recording of the master", Call(Studio::open_bounce))
        .when(|a| a.capturing().then_some(TAKING));
    r.add("bounce.new-track", &["Alt+Shift+Y"], "Bounce selection to new track", "Print the selected clips, time, tracks, folder or slot to new audio tracks, as the Bounce page has it", Call(|a| a.bounce_go(bounce::Way::Tracks)))
        .when(Studio::bounce_refusal);
    r.add("bounce.in-place", &["Ctrl+Alt+Shift+K"], "Bounce in place", "Turn the selection into audio on its own track, and deactivate the devices it went through", Call(|a| a.bounce_go(bounce::Way::Inside)))
        .when(Studio::bounce_refusal);
    r.add("bounce.files", &["Ctrl+Alt+Shift+F"], "Bounce selection to files", "Write the selection to audio files in the format of the Export page. The project stays as it is", Call(|a| a.bounce_go(bounce::Way::Files)))
        .when(Studio::bounce_refusal);
    r.add("bounce.join", &["Ctrl+Alt+Shift+J"], "Consolidate selected clips", "Join the selected clips, or the marked time, into one clip on every track. Only notes alone stay notes", Call(Studio::consolidate))
        .when(Studio::bounce_refusal);
    r.add("bounce.cancel", &[], "Cancel bounce", "Stop the bounce that is running. Nothing changes", Call(Studio::bounce_cancel))
        .when(|a| (a.bounce.is_none() && !a.master_ending()).then_some("No bounce is running"));
    r.add("stems.split", &[], "Split into stems", "Take clips, or marked time, apart into tracks for drums, bass, voice and the rest", Call(Studio::split_go))
        .when(Studio::stems_refusal);
    r.add("stems.cancel", &[], "Cancel splitting", "Stop the split that is under way, and those that wait for it. Nothing changes", Call(Studio::split_cancel))
        .when(|a| (!a.splitting()).then_some("Nothing is being split"));
    r.add("master.record", &["Ctrl+Alt+Shift+R"], "Record the master", "Begin or end a recording of what leaves the master, whether or not the transport runs", Call(Studio::master_toggle));
    r.add("master.add", &["Ctrl+Alt+Shift+A"], "Add recording of the master", "Put the last recording of the master on a new muted track", Call(Studio::master_add))
        .when(Studio::master_add_refusal);
    r.add("master.begin", &[], "Recordings of the master begin", "With the transport, or with the first sound that is heard", Call(Studio::master_begin));
    r.add("master.holds", &[], "One recording of the master holds", "Everything until it is switched off, the same without pauses, or one run of the transport", Call(|a| a.master_holds(1)));
}
#[rustfmt::skip]
fn views(r: &mut Rows) {
    use Run::{Call, Do};
    r.section("View", Context::Global, ANY);
    r.add("view.zoom-in", &["+", "="], "Zoom in", "Show less time in the arrangement", Do(ZoomIn));
    r.add("view.zoom-out", &["-"], "Zoom out", "Show more time in the arrangement", Do(ZoomOut));
    r.add("view.fit", &["F"], "Fit arrangement", "Show the whole song", Do(Fit)).loose(SHIFT_ALT);
    r.add("view.left", &["Left"], "Scroll left", "Move the view earlier in the song", Do(Previous));
    r.add("view.right", &["Right"], "Scroll right", "Move the view later in the song", Do(Next));
    r.add("view.up", &["Up"], "Scroll tracks up", "Show earlier tracks", Do(ScrollUp));
    r.add("view.down", &["Down"], "Scroll tracks down", "Show later tracks", Do(ScrollDown));
    r.section("Layout", Context::Global, 0);
    r.add("view.arrange", &["Ctrl+1"], "Arrange layout", "The arrangement above a panel", Call(|a| a.layout_show(Kind::Arrange)))
        .when(|a| a.capturing().then_some(TAKING));
    r.add("view.mix", &["Ctrl+2"], "Mix layout", "The mixer in the whole window", Call(|a| a.layout_show(Kind::Mix)))
        .when(|a| a.capturing().then_some(TAKING));
    r.add("view.stems", &[], "Stems view", "Show a strip for each stem type in the mixer of this window, or one for each track again", Call(Studio::stems_view));
    r.add("view.edit", &["Ctrl+3"], "Edit layout", "A tall panel for notes, clips and devices", Call(|a| a.layout_show(Kind::Edit)))
        .when(|a| a.capturing().then_some(TAKING));
    r.add("view.inspector", &["Alt+I"], "Show or hide inspector", "Hide the panel at the left, or bring it back", Call(Studio::layout_side));
    r.add("view.inspect", &["Alt+J"], "Keys to inspector", "Move through the properties of the selection with Tab and the arrows", Call(Studio::inspect_enter));
    r.add("view.switch", &["`"], "Keys to arrangement or panel", "Switch between the keys of the arrangement and those of the panel below", Call(Studio::switch_focus));
    r.add("view.dock-taller", &["Ctrl+Alt+]"], "Taller panel", "Move the divider above the lower panel up", Call(|a| a.dock_step(1)))
        .when(|a| a.layout.mixing().then_some("The mixer has the whole window"));
    r.add("view.dock-shorter", &["Ctrl+Alt+["], "Shorter panel", "Move the divider above the lower panel down", Call(|a| a.dock_step(-1)))
        .when(|a| a.layout.mixing().then_some("The mixer has the whole window"));
    r.add("view.side-wider", &["Ctrl+Alt+End"], "Wider inspector", "Move the divider beside the inspector to the right", Call(|a| a.side_step(1)));
    r.add("view.side-narrower", &["Ctrl+Alt+Home"], "Narrower inspector", "Move the divider beside the inspector to the left", Call(|a| a.side_step(-1)));
    r.add("view.rows-taller", &["Ctrl+]"], "Taller rows", "Make every row of the arrangement taller", Call(|a| {
        a.zoom_rows(1);
        Ok(())
    }));
    r.add("view.rows-shorter", &["Ctrl+["], "Shorter rows", "Show more tracks at once", Call(|a| {
        a.zoom_rows(-1);
        Ok(())
    }));
    r.add("view.zoom-selection", &["Ctrl+Alt+F"], "Zoom to selection", "Fill the view with the selected clips, notes or marked time", Call(Studio::zoom_selection))
        .when(|a| a.zoom_refusal());
    r.add("view.rows-fit", &["Ctrl+Alt+H"], "Fit all rows", "Make the rows of the arrangement as low as it takes to see every track", Call(Studio::rows_fit))
        .when(|a| a.now.session.tracks.is_empty().then_some(NO_TRACKS));
    r.add("view.rows-small", &["Ctrl+Alt+1"], "Small rows", "Rows of the arrangement at 60 percent of their height", Call(|a| a.rows_preset(Heights::Small)));
    r.add("view.rows-medium", &["Ctrl+Alt+2"], "Medium rows", "Rows of the arrangement at their normal height", Call(|a| a.rows_preset(Heights::Medium)));
    r.add("view.rows-large", &["Ctrl+Alt+3"], "Large rows", "Rows of the arrangement at 160 percent of their height", Call(|a| a.rows_preset(Heights::Large)));
    r.add("view.rows-huge", &["Ctrl+Alt+4"], "Very large rows", "Rows of the arrangement at 260 percent of their height", Call(|a| a.rows_preset(Heights::Huge)));
    r.add("view.scale-up", &["Ctrl+Alt+9"], "Larger interface", "Draw everything one step larger", Call(|a| a.scale_step(1)))
        .when(|a| a.scale_beside(1).is_none().then_some("This is the largest scale"));
    r.add("view.scale-down", &["Ctrl+Alt+8"], "Smaller interface", "Draw everything one step smaller", Call(|a| a.scale_step(-1)))
        .when(|a| a.scale_beside(-1).is_none().then_some("This is the smallest scale"));
    r.add("view.scale-auto", &["Ctrl+Alt+0"], "Automatic interface scale", "Let the size of everything follow the window", Call(Studio::scale_auto));
    r.add("view.theme", &[], "Next theme", "Go from dark to light to high contrast", Call(|a| a.theme_step(1)));
}
/// The windows of the program. See `windows.rs` and `displays.rs`.
#[rustfmt::skip]
fn windows(r: &mut Rows) {
    use Run::Call;
    fn alone(a: &Studio) -> Option<&'static str> {
        (a.window_count() < 2).then_some("No other window is open")
    }
    fn missing(a: &Studio) -> Option<&'static str> {
        (a.window_count() < 2).then_some("Open the second window first")
    }
    r.section("Windows", Context::Global, 0);
    r.add("window.open-2", &["Ctrl+Alt+Shift+2"], "Open second window", "Another window for this program, with the mixer and the launcher or whatever is not on show yet", Call(|a| a.window_open(2)))
        .when(|a| (a.window_count() > 1).then_some("This window is open already"));
    r.add("window.open-3", &["Ctrl+Alt+Shift+3"], "Open third window", "A second and a third window for this program", Call(|a| a.window_open(3)))
        .when(|a| (a.window_count() > 2).then_some("This window is open already"));
    r.add("window.send", &["Ctrl+Alt+Shift+."], "Send panel to next window", "Move the panel with the keys to the next window, or to a new one", Call(|a| a.window_send(None)));
    r.add("window.send-2", &[], "Send panel to second window", "Move the panel with the keys to the second window, or to a new one", Call(|a| a.window_send(Some(1))));
    r.add("window.send-3", &[], "Send panel to third window", "Move the panel with the keys to the third window", Call(|a| a.window_send(Some(2)))).when(missing);
    r.add("window.bring", &["Ctrl+Alt+Shift+1"], "Bring panel back", "Move the panel with the keys to the main window, or fetch one from there", Call(Studio::window_bring)).when(alone);
    r.add("window.swap", &["Ctrl+Alt+Shift+/"], "Swap windows", "This window and the next change what they show", Call(Studio::window_swap)).when(alone);
    r.add("window.close", &["Ctrl+Alt+Shift+0"], "Close window", "Close an extra window. Its panels return to the main one", Call(Studio::window_close_here))
        .when(|a| alone(a).or_else(|| (a.window_focus() == a.window_ids()[0]).then_some("This is the main window. It closes with the program")));
    r.add("window.next", &["Ctrl+Alt+Shift+,"], "Keys to next window", "Go to the next window of this program", Call(Studio::window_next)).when(alone);
    r.add("window.full", &["Ctrl+Alt+Shift+9"], "Full screen", "Let this window fill its display, or make it an ordinary one again", Call(Studio::window_full))
        .when(|a| a.window_unplaced().then_some("The window has no place yet"));
    r.add("window.panels", &["Ctrl+Alt+Shift+4"], "Panels and windows", "List everything that can be done with the windows and the panel with the keys", Call(|a| a.show_list(lists::Scope::Panels)));
    r.add("display.choose", &["Ctrl+Alt+Shift+5"], "Choose display profile", "List every arrangement of windows, built in or your own", Call(|a| a.show_list(lists::Scope::Displays)));
    r.add("display.next", &["Ctrl+Alt+Shift+7"], "Next display profile", "Go on to the next arrangement of windows", Call(|a| a.profile_step(1)));
    r.add("display.previous", &["Ctrl+Alt+Shift+6"], "Previous display profile", "Go back to the arrangement of windows before", Call(|a| a.profile_step(-1)));
    r.add("display.save", &["Ctrl+Alt+Shift+8"], "Save windows under a name", "Keep the windows, their panels and places as an arrangement of your own", Call(Studio::profile_save));
    r.add("display.rename", &[], "Rename window arrangement", "Give your own arrangement of windows another name", Call(Studio::profile_rename)).when(|a| a.profile_refusal());
    r.add("display.delete", &[], "Delete window arrangement", "Forget your own arrangement on show and go back to one window", Call(Studio::profile_delete)).when(|a| a.profile_refusal());
    r.add("display.reset", &[], "Reset display profile", "Put a built-in profile back to how it came", Call(Studio::profile_reset)).when(|a| a.profile_reset_refusal());
    r.add("display.large", &[], "Single display, large", "Arrangement or mixer above a page, in one window", Call(|a| a.windows_use("")));
    r.add("display.small", &[], "Single display, small", "One window with one panel at a time in all of it", Call(|a| a.windows_use("small")));
    r.add("display.tablet", &[], "Tablet", "One window with large buttons and keys on the screen", Call(|a| a.windows_use("tablet")));
    r.add("display.dual-mixer", &[], "Dual display, arranger and mixer", "Arrangement with devices, and a window with mixer and launcher", Call(|a| a.windows_use("dual-mixer")));
    r.add("display.dual-edit", &[], "Dual display, edit", "Arrangement, and a window with clip editor and devices", Call(|a| a.windows_use("dual-edit")));
    r.add("display.dual-studio", &[], "Dual display, studio", "Arrangement with launcher and inspector, and a window with mixer, devices and editor", Call(|a| a.windows_use("dual-studio")));
    r.add("display.triple", &[], "Triple display", "Arrangement, a window with mixer and launcher, and one with editor and devices", Call(|a| a.windows_use("triple")));
}
#[rustfmt::skip]
fn pages(r: &mut Rows) {
    use Run::{Call, Do};
    let tools = |n| Do(Tab(Page::Tools(n)));
    r.section("Go to", Context::Global, SHIFT_ALT);
    r.add("go.devices", &["1"], "Go to Devices", "Effects of the selected track", Do(Tab(Page::Devices)));
    r.add("go.mixer", &["2", "F6"], "Go to Mixer", "Faders, pan and meters of every track", Do(Tab(Page::Mixer)));
    r.add("go.notes", &["3"], "Go to Notes", "Piano roll of the selected track, or the editor of its audio clip", Do(Tab(Page::Notes)));
    r.add("go.session", &["F1"], "Go to Session page", "Files, audio devices, tempo and export", tools(0));
    r.add("go.settings", &["Ctrl+F12"], "Go to Settings", "Appearance, scale, autosave, playhead, mouse and new notes", Call(Studio::open_settings));
    r.add("go.display", &[], "Go to display system", "Wayland or X11, the scale of every display and window, and what does not work here", Call(Studio::open_display));
    r.add("go.takes", &["F2"], "Go to Takes page", "Recording, punch points, inputs and warp anchors", tools(1));
    r.add("go.clip", &["F3"], "Go to Clip page", "Slip, fades, comping, stretch and track edits", tools(2));
    r.add("go.stretch", &[], "Go to stretch markers", "Warp markers, pitch and tempo of the selected audio clip", Call(|a| a.open_sheet(Sheet::Stretch)));
    r.add("go.midi", &["F4"], "Go to MIDI page", "Sequences, instruments, MIDI input and learning", tools(3));
    r.add("go.note-effects", &["Ctrl+F4"], "Go to note effects", "Arpeggiator, chords, echo, operators and groove", Call(Studio::open_note_effects))
        .when(|a| a.midi_recording().then_some(TAKING));
    r.add("go.instrument", &["Shift+F4"], "Go to instrument pages", "Sound settings, pads, samples and presets of this track's instrument", Call(Studio::go_instrument))
        .when(|a| a.midi_recording().then_some(TAKING).or_else(|| a.instrument_refusal()));
    r.add("go.ports", &["Ctrl+F9"], "Go to MIDI ports", "Every port with its roles, MPE zones and controller profile", Call(|a| a.open_control(control::pages::Kind::Ports)))
        .when(|a| a.midi_recording().then_some(TAKING));
    r.add("go.mappings", &["Ctrl+F5"], "Go to mappings", "Knobs, faders and buttons that move parameters", Call(|a| a.open_control(control::pages::Kind::Mappings)))
        .when(|a| a.midi_recording().then_some(TAKING));
    r.add("go.remotes", &["Ctrl+F7"], "Go to remote controls", "Eight knobs for the device in focus, page by page", Call(|a| a.open_control(control::pages::Kind::Remote)))
        .when(|a| a.midi_recording().then_some(TAKING));
    r.add("go.track-midi", &["Ctrl+F3"], "Go to track MIDI", "Where the notes of this track come from, and an instrument outside that plays them", Call(|a| a.open_control(control::pages::Kind::Track)))
        .when(|a| a.midi_recording().then_some(TAKING));
    r.add("go.inserts", &[], "Go to Inserts page", "Plug-in files, and the small effects of the selected track", tools(5));
    r.add("go.routing", &["Ctrl+F6"], "Go to buses and sends", "Buses, sends, sidechains, bus effects and meters", Call(Studio::open_routing));
    r.add("go.key-devices", &[], "Go to devices in the key", "Open what the key of this channel goes through before the dynamics hear it, or make a place for it", Call(Studio::open_key_devices)).when(Studio::key_devices_refusal);
    r.add("go.sound", &["F7"], "Go to Sound page", "Sound modules and presets", tools(6));
    r.add("go.device", &[], "Go to Device page", "Graph and every setting of the chosen device of this track", Call(|a| {
        let (at, _) = a.sound_at();
        a.open_device(at)
    }))
        .when(|a| a.now.session.tracks.is_empty().then_some(NO_TRACKS));
    r.add("go.help", &["F8"], "Go to Help page", "The most used actions and their keys", tools(7));
    r.add("go.time", &["F9"], "Go to Time page", "Tempo and meter sections, stored workspaces and recovery", tools(8));
    r.add("go.launcher", &["F10", "F5"], "Go to clip launcher", "Grid of clips and scenes", tools(9));
    r.add("go.automation", &["F11"], "Go to automation page", "Curves for every parameter of a track, a clip or a bus", tools(10));
    r.add("go.automate", &["A"], "Automate focused control", "Show the curve of the control with the focus, or choose a parameter", Do(Auto(Piece::Focused)));
    r.add("go.modulators", &["Ctrl+F11"], "Go to Modulator page", "Settings and routes of the modulators of this device or track", Call(Studio::open_modulators))
        .when(|a| a.now.session.tracks.is_empty().then_some(NO_TRACKS));
    r.add("go.patch", &["F12"], "Go to Patch page", "Canvas of nodes and cables for modular instruments and effects", tools(11));
    start::go(r);
    templates::go(r);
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
    r.add("midi.heard", &[], "Next way to hear what you play", "Hear keys on the selected tracks as they are armed, always, or never", Call(Studio::keys_heard_step)).when(Studio::keys_heard_refusal);
    r.add("midi.split", &[], "Split the keyboard", "The first of two selected tracks gets the keys below the one played last, the second the rest", Call(Studio::split_keys)).when(Studio::keys_split_refusal);
    r.add("midi.whole", &[], "Whole keyboard again", "The selected tracks take every key and every velocity", Call(Studio::whole_keys)).when(Studio::keys_whole_refusal);
    r.add("remote.next-page", &[], "Next remote page", "Put the eight knobs on the next page of the device, and after those on the pages of the track and the project", Call(|a| a.remote_turn(1))).when(devices);
    r.add("remote.previous-page", &[], "Previous remote page", "Put the eight knobs on the page before", Call(|a| a.remote_turn(-1))).when(devices);
    r.add("remote.next-device", &[], "Next remote device", "Put the eight knobs on the next device of the track", Call(|a| a.remote_device(1))).when(devices);
    r.add("remote.previous-device", &[], "Previous remote device", "Put the eight knobs on the device before", Call(|a| a.remote_device(-1))).when(devices);
    r.add("remote.next-level", &[], "Next kind of remote pages", "Go on from the pages of the device to those for its kind, of the track and of the project", Call(|a| a.remote_level_step(1)))
        .when(Studio::remote_alone);
    r.add("remote.previous-level", &[], "Previous kind of remote pages", "Go back from the pages of the project to those of the track and of the device", Call(|a| a.remote_level_step(-1)))
        .when(Studio::remote_alone);
    r.add("remote.list", &[], "Find remote page", "Choose a page of the device, the track or the project by its name or tag", Call(|a| a.show_list(Scope::Remotes)));
    r.add("control.learn-last", &["Ctrl+Alt+G"], "Learn last touched plug-in knob", "Bind the next knob that moves to the one last turned in a plug-in's own window", Call(Studio::learn_touched))
        .when(|a| a.hosted_touched().is_none().then_some("Turn a knob in the window of a plug-in first")
            .or_else(|| (!a.midi_ready_to_learn()).then_some("Choose a MIDI input on F4 first")));
    r.add("remote.take", &["Ctrl+Shift+R"], "Add focused control to remotes", "Put the control with the focus on a free knob of its device", Call(Studio::remote_take))
        .when(|a| recording_or_live(a).or_else(|| a.focused_parameter().is_none().then_some("Move the focus to a control with a parameter first")));
    r.add("control.learn", &["Ctrl+L"], "Learn focused control", "Bind the next knob that moves to the control with the focus", Call(Studio::learn_focused))
        .when(|a| a.focused_parameter().is_none().then_some("Move the focus to a control with a parameter first")
            .or_else(|| (!a.midi_ready_to_learn()).then_some("Choose a MIDI input on F4 first")));
}
/// Keys of the Remotes page. No message from the network may run these, as some
/// of the pages are kept in a file.
#[rustfmt::skip]
fn remotes(r: &mut Rows) {
    use Run::Call;
    r.section(control::remote::SHEET, Context::Sheet(Sheet::Remotes), 0);
    r.add("remote.touch", &["Alt+C"], "Touch a control for a remote", "Put the next control that is clicked on any page, or turned in a plug-in's window, on the chosen knob", Call(Studio::remote_catch))
        .when(recording_or_live);
    r.add("remote.pick", &["Alt+F"], "Find setting for a remote", "Choose the setting of a knob from a list that can be searched", Call(|a| a.show_list(Scope::RemoteSettings)))
        .when(recording_or_live);
    r.add("remote.page-down", &["Page Down"], "Next page here", "Show the next page of the Remotes page", Call(|a| a.view_turn(1))).repeats();
    r.add("remote.page-up", &["Page Up"], "Previous page here", "Show the page before on the Remotes page", Call(|a| a.view_turn(-1))).repeats();
    r.add("remote.knob-later", &["Alt+Right"], "Move remote to next knob", "Change places with the knob behind it", Call(|a| a.remote_swap(1))).when(recording_or_live);
    r.add("remote.knob-earlier", &["Alt+Left"], "Move remote to previous knob", "Change places with the knob before it", Call(|a| a.remote_swap(-1))).when(recording_or_live);
    r.add("remote.knob-name", &["Alt+Shift+R"], "Rename remote", "Give the chosen knob a name of its own", Call(|a| a.remote_name_open(true))).when(recording_or_live);
    r.add("remote.knob-clear", &["Delete"], "Clear remote", "Leave the chosen knob without a setting", Call(Studio::remote_clear)).when(recording_or_live);
    r.add("remote.page-add", &["Insert"], "Add remote page", "Add an empty page after this one", Call(Studio::remote_add)).when(recording_or_live);
    r.add("remote.page-copy", &["Shift+Insert"], "Duplicate remote page", "Add the same page once more after this one", Call(Studio::remote_double)).when(recording_or_live);
    r.add("remote.page-name", &["Alt+R"], "Rename remote page", "Give the page another name", Call(|a| a.remote_name_open(false))).when(recording_or_live);
    r.add("remote.page-tags", &["Alt+G"], "Tag remote page", "Give the page words that it is found by", Call(Studio::remote_tag_open)).when(recording_or_live);
    r.add("remote.page-later", &["Alt+Page Down"], "Move remote page back", "Put the page after the next one", Call(|a| a.remote_shift(1))).when(recording_or_live);
    r.add("remote.page-earlier", &["Alt+Page Up"], "Move remote page forward", "Put the page before the one before", Call(|a| a.remote_shift(-1))).when(recording_or_live);
    r.add("remote.page-remove", &["Shift+Delete"], "Remove remote page", "Remove the page on show", Call(Studio::remote_remove)).when(recording_or_live);
}
/// Controllers with a script of their own, and the network. No message from
/// the network may run these.
#[rustfmt::skip]
fn scripts(r: &mut Rows) {
    use Run::Call;
    r.section("Controller scripts", Context::Global, 0);
    r.add("go.controllers", &[], "Go to controllers", "Devices that a script drives, their settings, messages and errors", Call(|a| a.open_control(control::pages::Kind::Controllers)))
        .when(|a| a.midi_recording().then_some(TAKING));
    r.add("go.network", &[], "Go to network control", "Let other programs and tablets move this one", Call(|a| a.open_control(control::pages::Kind::Network)))
        .when(|a| a.midi_recording().then_some(TAKING));
    r.add("controllers.reload", &[], "Reload controller scripts", "Read all scripts again and start those in use anew", Call(Studio::stations_reload));
    r.add("network.toggle", &[], "Network control on or off", "Take messages of other programs, or not", Call(Studio::net_toggle));
}
/// Playing without a MIDI keyboard. See `piano.rs`.
#[rustfmt::skip]
fn keys(r: &mut Rows) {
    use Run::Call;
    r.section("Playing notes", Context::Global, 0);
    r.add("keys.piano", &["Ctrl+Alt+P"], "Play with computer keys", "Turn two rows of letters into a piano for the selected track, or back into shortcuts", Call(Studio::piano_toggle));
    r.add("keys.panel", &["Ctrl+Alt+J"], "Show or hide piano keys", "Keys along the lower edge that play with the pointer and show what arrives", Call(Studio::piano_panel));
    r.add("keys.latch", &["Ctrl+Alt+L"], "Latch notes", "Let played notes go on until they are played again", Call(Studio::piano_latch));
    r.add("keys.record", &["Ctrl+Alt+M"], "Record notes", "Record notes from MIDI and the computer keys onto armed tracks, the selected or a new one", Call(|a| a.notes_record()))
        .when(|a| if a.capturing() { None } else { recording_or_live(a).or_else(|| a.filing().then_some(BUSY)) });
    r.add("keys.octave-up", &[], "Computer keys octave up", "Let the letters play an octave higher", Call(|a| a.piano_octave(1)));
    r.add("keys.octave-down", &[], "Computer keys octave down", "Let the letters play an octave lower", Call(|a| a.piano_octave(-1)));
    r.add("keys.louder", &[], "Computer keys louder", "Raise the velocity of the letters", Call(|a| a.piano_velocity(8)));
    r.add("keys.softer", &[], "Computer keys softer", "Lower the velocity of the letters", Call(|a| a.piano_velocity(-8)));
    r.add("keys.range-up", &[], "Piano keys range up", "Move the range of the piano panel up an octave", Call(|a| a.piano_range(1, 0)));
    r.add("keys.range-down", &[], "Piano keys range down", "Move the range of the piano panel down an octave", Call(|a| a.piano_range(-1, 0)));
    r.add("keys.range-wider", &[], "More piano keys", "Show one more octave on the piano panel", Call(|a| a.piano_range(0, 1)));
    r.add("keys.range-narrower", &[], "Fewer piano keys", "Show one octave less on the piano panel, with wider keys", Call(|a| a.piano_range(0, -1)));
}
#[rustfmt::skip]
fn hosted(r: &mut Rows) {
    use Run::Call;
    fn tracks(a: &Studio) -> Option<&'static str> {
        recording_or_live(a).or_else(|| a.now.session.tracks.is_empty().then_some(NO_TRACKS))
    }
    r.section("Plug-ins", Context::Global, 0);
    r.add("plugin.page", &["Ctrl+Alt+X"], "Plug-in page", "Show the hosted plug-ins of the channel on the sound pages", Call(Studio::open_plugins)).when(|a| a.now.session.tracks.is_empty().then_some(NO_TRACKS));
    r.add("plugin.add", &["Ctrl+Alt+Shift+X"], "Add plug-in", "Choose a CLAP or VST3 file for this track or bus", Call(Studio::add_plugin)).when(tracks);
    r.add("plugin.window", &["Ctrl+Alt+W"], "Plug-in's own window", "Open or close the window of the plug-in on show", Call(Studio::plugin_window_now)).when(|a| tracks(a).or_else(|| a.hosted_refusal()));
    r.add("plugin.reload", &["Ctrl+Alt+Shift+W"], "Reload plug-in", "Start the plug-in on show again with the settings of the project", Call(Studio::plugin_reload_now)).when(|a| tracks(a).or_else(|| a.hosted_refusal()));
    r.add("plugin.exchange", &[], "Use the other format of a plug-in", "Put the plug-in on show in its other format in the same place, with all settings that both know by name", Call(Studio::plugin_exchange_now)).when(|a| tracks(a).or_else(|| a.twin_refusal()));
    r.add("plugin.bring-back", &[], "Bring back stopped plug-ins", "Start every plug-in again that has stopped, with the sound that it had", Call(Studio::plugins_bring_back)).when(|a| tracks(a).or_else(|| a.stopped_refusal()));
    r.add("plugin.controls", &[], "Plug-in parameters", "Show the parameters of the plug-in on show as controls of the program", Call(Studio::plugin_controls_now)).when(|a| tracks(a).or_else(|| a.hosted_refusal()));
    r.add("plugin.bypass", &[], "Bypass plug-in", "Let through what the plug-in on show gets, by its own switch if it has one", Call(Studio::plugin_bypass_now)).when(|a| tracks(a).or_else(|| a.hosted_refusal()));
    r.add("plugin.list", &[], "List of plug-ins", "Choose from the plug-ins of this computer and add one to the channel on show", Call(Studio::plugs_list)).when(tracks);
    r.add("plugin.look", &[], "Look for plug-ins", "Find new and changed plug-ins. Each of them is run once, with your permissions", Call(Studio::plugs_look_now)).when(recording_or_live);
    r.add("plugin.look-at-start", &[], "Look for plug-ins at start", "Whether new plug-ins are found by themselves whenever the program starts", Call(Studio::plugs_at_start));
    r.add("plugin.format", &[], "Plug-ins in two formats", "Whether the list offers both formats of the same plug-in, or only one of them", Call(Studio::plugs_format));
    r.add("plugin.troubles", &[], "Plug-ins that do not work", "See what is wrong with them, and try one again", Call(Studio::plugs_troubles)).when(|a| recording_or_live(a).or_else(|| a.plugs_well()));
    r.add("plugin.folders", &[], "Folders with plug-ins", "See where plug-ins are looked for beside the usual places, and take a folder off the list", Call(Studio::plugs_folders));
    r.add("plugin.add-folder", &[], "Add plug-in folder", "Type a folder to look for plug-ins in", Call(Studio::plugs_type_folder)).when(recording_or_live);
    r.add("plugin.presets", &[], "List plug-in presets", "Choose from all presets that the plug-in on show offers", Call(Studio::guest_presets)).when(|a| tracks(a).or_else(|| a.guest_refusal()));
    r.add("plugin.programs", &[], "List plug-in programs", "Choose from the programs of the plug-in on show", Call(Studio::guest_programs)).when(|a| tracks(a).or_else(|| a.guest_refusal()));
    r.add("plugin.menu", &[], "Plug-in's own menu", "Open the menu that the plug-in on show offers", Call(|a| a.guest_menu(None))).when(|a| tracks(a).or_else(|| a.guest_refusal()));
    r.add("plugin.parameter-menu", &[], "Menu of a plug-in parameter", "What can be done with the parameter that has the focus or was touched last", Call(Studio::touched_menu)).when(|a| tracks(a).or_else(|| a.guest_refusal()));
    r.add("plugin.send-message", &[], "Send message to plug-in", "Type an exclusive MIDI message for the plug-in on show", Call(Studio::guest_message)).when(|a| tracks(a).or_else(|| a.guest_refusal()));
    r.add("plugin.next-preset", &["Ctrl+Alt+."], "Next plug-in preset", "Load the next preset that the plug-in on show offers", Call(|a| a.plugin_preset_now(1))).when(|a| tracks(a).or_else(|| a.hosted_refusal()));
    r.add("plugin.previous-preset", &["Ctrl+Alt+,"], "Previous plug-in preset", "Load the preset before", Call(|a| a.plugin_preset_now(-1))).when(|a| tracks(a).or_else(|| a.hosted_refusal()));
    r.add("plugin.outputs", &["Ctrl+Alt+T"], "Tracks for plug-in outputs", "Add a track for every further output of this track's plug-in instrument", Call(Studio::plugin_outputs)).when(|a| tracks(a).or_else(|| a.outputs_refusal()));
    r.add("plugin.record", &["Ctrl+Alt+K"], "Record plug-in notes", "Note down what the plug-ins of this track play, or end it", Call(Studio::capture_notes)).when(|a| tracks(a).or_else(|| a.capture_refusal()));
    r.add("plugin.mix", &["Ctrl+Alt+U"], "Effects on the whole mix", "Show the bus that everything goes through on its way to the master", Call(Studio::mix_effects)).when(tracks);
}
#[rustfmt::skip]
fn focus(r: &mut Rows) {
    use Run::Do;
    r.section("Tool pages", Context::Global, ALT);
    r.add("focus.next", &["Tab"], "Next control", "Move the focus to the next control on a tool page", Do(Focus(1)));
    r.add("focus.previous", &["Shift+Tab"], "Previous control", "Move the focus to the control before", Do(Focus(-1)));
    r.add("focus.raise", &["Enter", "Keypad Enter"], "Raise focused control", "Use the control with the focus, like a left click. A choice opens its list", Do(Activate(1)));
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
    help_pages(r);
}

/// The help panel, the manual and the tour.
#[rustfmt::skip]
fn help_pages(r: &mut Rows) {
    use Run::{Call, Help as H};
    fn touring(a: &Studio) -> Option<&'static str> {
        a.desk.help.tour.is_none().then_some("Start the tour first")
    }
    r.add("help.focus", &["Shift+F1"], "Help for this", "Open the help panel on the control, device or page that has the focus or is under the pointer", Call(Studio::help_here))
        .typing();
    r.add("help.manual", &["Shift+F8"], "Manual", "Read about everything in the program, or search it", Call(|a| a.help_manual(false)))
        .typing();
    r.add("help.keys", &["Alt+Shift+Q"], "Key reference", "See every action with its keys, or only those that work here", Call(|a| a.help_manual(true)))
        .typing();
    r.add("help.write-manual", &[], "Write manual", "Save the manual and the key reference as text and web pages in a folder you choose", Call(Studio::help_ask_folder));
    r.add("help.hints", &[], "Hints on or off", "Show a short note when the pointer rests on a control or the focus stays there", Call(Studio::hints_toggle));
    r.add("help.speak", &[], "Say what has the focus", "Say the name, value and help of what has the focus aloud, through the speech service of the desktop", Call(Studio::access_speak)).when(Studio::access_mute);
    r.add("help.language", &[], "Next help language", "Read the help in the next language that is in the folder languages beside the settings", Call(|a| a.language_step(1)));
    r.add("help.tour", &[], "Start the tour", "Go through the main parts of the program step by step", Call(Studio::tour_start));
    r.add("help.tour-next", &["Ctrl+Alt+Space"], "Next step of the tour", "Go on without doing what the card says", H(Pages::Step(1))).typing().when(touring);
    r.add("help.tour-back", &["Ctrl+Shift+F3"], "Step before in the tour", "Go back to the step before", H(Pages::Step(-1))).typing().when(touring);
    r.add("help.tour-leave", &["Ctrl+Shift+Q"], "Leave the tour", "Close the card. The tour can be started again at any time", H(Pages::Leave)).typing().when(touring);

    r.section("Help panel", Context::Help, 0);
    r.add("panel.next-link", &["Tab"], "Next link", "Move to the next link in the text", H(Pages::Link(1))).repeats();
    r.add("panel.previous-link", &["Shift+Tab"], "Previous link", "Move to the link before", H(Pages::Link(-1))).repeats();
    r.add("panel.follow", &["Enter", "Keypad Enter"], "Follow link", "Open the topic of the marked link", H(Pages::Follow));
    r.add("panel.back", &["Alt+Left", "Backspace"], "Back to the topic before", "Go back the way you came", H(Pages::Back));
    r.add("panel.forward", &["Alt+Right"], "Forward to the next topic", "Undo a step back", H(Pages::Forward));
    r.add("panel.down", &["Down"], "Scroll help down", "Move the text on by a few lines", H(Pages::Scroll(1))).repeats();
    r.add("panel.up", &["Up"], "Scroll help up", "Move the text back by a few lines", H(Pages::Scroll(-1))).repeats();
    r.add("panel.page-down", &["Page Down"], "Help one page down", "Move the text on by as much as is in view", H(Pages::Leaf(1))).repeats();
    r.add("panel.page-up", &["Page Up"], "Help one page up", "Move the text back by as much as is in view", H(Pages::Leaf(-1))).repeats();
    r.add("panel.top", &["Home"], "Start of the help text", "Go to the first line", H(Pages::Top));
    r.add("panel.end", &["End"], "End of the help text", "Go to the last line", H(Pages::End));
    r.add("panel.pin", &["Alt+Enter", "Alt+Keypad Enter"], "Follow the focus", "Keep the panel open and show whatever has the focus, or stop doing so", H(Pages::Pin));
    r.add("panel.side", &["Alt+Home"], "Other side", "Move the panel to the other side of the window", H(Pages::Side));
    r.add("panel.wider", &["Shift+Left"], "Wider help panel", "Give the text more room", H(Pages::Wider(1))).repeats();
    r.add("panel.narrower", &["Shift+Right"], "Narrower help panel", "Give the workspace more room", H(Pages::Wider(-1))).repeats();
    r.add("panel.show", &["Ctrl+Enter", "Ctrl+Keypad Enter"], "Show me", "Open the page that the topic is about and mark the control", H(Pages::Show));
    r.add("panel.close", &["Esc"], "Close help panel", "Close the panel and give the keys back", H(Pages::Close));

    r.section("Manual", Context::Manual, 0);
    r.add("manual.down", &["Down"], "Next entry", "Move down the list", H(Pages::Move(1))).repeats();
    r.add("manual.up", &["Up"], "Previous entry", "Move up the list", H(Pages::Move(-1))).repeats();
    r.add("manual.page-down", &["Page Down"], "Text or list on a page", "Manual: read on by a page. Key reference: move down by a page", H(Pages::Leaf(1))).repeats();
    r.add("manual.page-up", &["Page Up"], "Text or list back a page", "Manual: read back by a page. Key reference: move up by a page", H(Pages::Leaf(-1))).repeats();
    r.add("manual.first", &["Home"], "First entry", "Go to the start of the list", H(Pages::First));
    r.add("manual.last", &["End"], "Last entry", "Go to the end of the list", H(Pages::Last));
    r.add("manual.open", &["Right"], "Open area", "Show the topics of the marked area", H(Pages::Fold(true)));
    r.add("manual.fold", &["Left"], "Close area", "Hide the topics of the area again", H(Pages::Fold(false)));
    r.add("manual.follow", &["Enter", "Keypad Enter"], "Use entry", "Open an area, follow the marked link, or read about an action", H(Pages::Follow));
    r.add("manual.next-link", &["Tab"], "Next link in the manual", "Move to the next link in the text", H(Pages::Link(1))).repeats();
    r.add("manual.previous-link", &["Shift+Tab"], "Previous link in the manual", "Move to the link before", H(Pages::Link(-1))).repeats();
    r.add("manual.back", &["Alt+Left"], "Back in the manual", "Go back to the topic before", H(Pages::Back));
    r.add("manual.forward", &["Alt+Right"], "Forward in the manual", "Undo a step back", H(Pages::Forward));
    r.add("manual.erase", &["Backspace", "Shift+Backspace"], "Delete a character of the manual's search", "Delete the last character", H(Pages::Erase)).repeats();
    r.add("manual.wipe", &["Ctrl+Backspace"], "Clear the manual's search", "Go back to the contents or to the whole list", H(Pages::Wipe));
    r.add("manual.show", &["Ctrl+Enter", "Ctrl+Keypad Enter"], "Show in the program", "Close the manual, open the page and mark the control", H(Pages::Show));
    r.add("manual.here", &["Ctrl+F"], "Keys that work here", "Key reference: only show keys that work on the page below", H(Pages::Here));
    r.add("manual.close", &["Esc"], "Close manual", "Close the manual or the key reference", H(Pages::Close));
}

/// Keys of the arrangement while it has them. What each does is in
/// `arrange.rs`, and so are the reasons why it cannot.
#[rustfmt::skip]
fn arrangement(r: &mut Rows) {
    use Run::Arrange as K;
    let here = Context::Arrange;
    r.section("Arrangement: select", here, 0);
    r.add("arrange.next-clip", &["Tab"], "Next clip", "Select the following clip on this track", K(Lanes::Clip(1)));
    r.add("arrange.previous-clip", &["Shift+Tab"], "Previous clip", "Select the clip before", K(Lanes::Clip(-1)));
    r.add("arrange.more-next", &["N"], "Add next clip to selection", "Keep the selection and add the next clip", K(Lanes::MoreClips(1)));
    r.add("arrange.more-previous", &["Shift+N"], "Add previous clip to selection", "Keep the selection and add the clip before", K(Lanes::MoreClips(-1)));
    r.add("arrange.down", &["Down"], "Track below", "Select the track or folder below", K(Lanes::Track(1)));
    r.add("arrange.up", &["Up"], "Track above", "Select the track or folder above", K(Lanes::Track(-1)));
    r.add("arrange.more-down", &["Shift+Down"], "Add track below", "Add the track below to the selection, or to the marked time", K(Lanes::MoreTracks(1)));
    r.add("arrange.more-up", &["Shift+Up"], "Add track above", "Add the track above to the selection, or to the marked time", K(Lanes::MoreTracks(-1)));
    r.add("arrange.all", &["Ctrl+A"], "Select all clips", "Select every clip on the tracks in view", K(Lanes::All));
    r.add("arrange.in-range", &["Q"], "Select all in range", "Select every clip in the marked time", K(Lanes::InRange));
    r.add("arrange.none", &["Esc"], "Select nothing", "Drop a drag, or clear the selection and the marked time", K(Lanes::Escape)).loose(SHIFT);
    r.add("arrange.help", &["H"], "List arrangement keys", "List the keys of the arrangement, and change them", Run::Call(|a| a.show_keys("Arrangement")));
    r.add("arrange.open", &["Enter", "Keypad Enter"], "Open clip", "Show the selected clip in its editor", K(Lanes::Open));

    r.section("Arrangement: clips", here, 0);
    r.add("arrange.copy", &["Ctrl+C"], "Copy", "Copy the selected clips, tracks or marked time", K(Lanes::Copy));
    r.add("arrange.cut", &["Ctrl+X"], "Cut", "Copy the selection and delete it", K(Lanes::Cut));
    r.add("arrange.paste", &["Ctrl+V"], "Paste", "Put what was copied at the playhead on the selected track", K(Lanes::Paste));
    r.add("arrange.nudge-left", &["Ctrl+Left"], "Move clips earlier", "Move the selected clips to the grid line before", K(Lanes::Nudge(-1)));
    r.add("arrange.nudge-right", &["Ctrl+Right"], "Move clips later", "Move the selected clips to the next grid line", K(Lanes::Nudge(1)));
    r.add("arrange.fine-left", &["Ctrl+Shift+Left"], "Move clips slightly earlier", "Move the selected clips a millisecond earlier", K(Lanes::NudgeFine(-1)));
    r.add("arrange.fine-right", &["Ctrl+Shift+Right"], "Move clips slightly later", "Move the selected clips a millisecond later", K(Lanes::NudgeFine(1)));
    r.add("arrange.carry-up", &["Ctrl+Up"], "Move clips to track above", "Move the selected clips up a track, with their audio or notes", K(Lanes::Carry(-1)));
    r.add("arrange.carry-down", &["Ctrl+Down"], "Move clips to track below", "Move the selected clips down a track, with their audio or notes", K(Lanes::Carry(1)));
    r.add("arrange.rest", &["Shift+M"], "Deactivate clips", "Leave the selected clips out, or bring them back", Run::Call(Studio::clips_turn_here))
        .when(|a| a.clips_turn_refusal());
    r.add("arrange.mute", &["M"], "Mute clips", "Silence the selected clips, or bring them back", K(Lanes::MuteClips));
    r.add("arrange.name", &["Alt+Enter"], "Rename clips", "Type a name for the selected clips", K(Lanes::Name));
    r.add("arrange.color-next", &["C"], "Next arrangement clip color", "Give the selected clips the next color", K(Lanes::Color(1)));
    r.add("arrange.color-previous", &["Shift+C"], "Previous arrangement clip color", "Give the selected clips the color before", K(Lanes::Color(-1)));

    r.section("Arrangement: time", here, 0);
    r.add("arrange.cursor-left", &["Alt+Left"], "Playhead a step earlier", "Move the playhead to the grid line before", K(Lanes::Cursor(-1)));
    r.add("arrange.cursor-right", &["Alt+Right"], "Playhead a step later", "Move the playhead to the next grid line", K(Lanes::Cursor(1)));
    r.add("arrange.range-left", &["Shift+Left"], "Mark time to the left", "Stretch the marked time to the grid line before", K(Lanes::Range(-1)));
    r.add("arrange.range-right", &["Shift+Right"], "Mark time to the right", "Stretch the marked time to the next grid line", K(Lanes::Range(1)));
    r.add("arrange.range-clips", &["T"], "Mark time of clips", "Mark the time from the first selected clip to the last", K(Lanes::RangeOfClips));
    r.add("arrange.loop", &["P"], "Loop marked time", "Repeat the marked time while playing, or the whole song again", K(Lanes::LoopRange));
    r.add("arrange.insert-time", &["Insert"], "Insert silence", "Put empty time in where time is marked, and move the rest later", K(Lanes::InsertTime));
    r.add("arrange.delete-time", &["Shift+Delete", "Shift+Backspace"], "Delete time", "Take the marked time out and move the rest up, with its automation", K(Lanes::DeleteTime));
    r.add("arrange.duplicate-time", &["Ctrl+Shift+D"], "Duplicate time", "Repeat the marked time after itself and move the rest later", K(Lanes::DuplicateTime));
    r.add("arrange.paste-time", &["Ctrl+Shift+V"], "Insert copied time", "Put copied time in at the playhead and move the rest later", K(Lanes::PasteTime));
}
/// Keys of the panel at the left. See `inspector.rs`.
#[rustfmt::skip]
fn inspector(r: &mut Rows) {
    use Run::Call;
    r.section("Inspector", Context::Inspector, 0);
    r.add("inspector.next", &["Tab", "Down"], "Next property", "Move to the next property of the selection", Call(|a| {
        a.inspect_focus(1);
        Ok(())
    })).repeats();
    r.add("inspector.previous", &["Shift+Tab", "Up"], "Previous property", "Move to the property before", Call(|a| {
        a.inspect_focus(-1);
        Ok(())
    })).repeats();
    r.add("inspector.raise", &["Enter", "Keypad Enter", "Right"], "Raise property", "Raise the value, or take the next choice, for everything selected. Enter lists the choices", Call(|a| a.inspect_adjust(1, false)))
        .repeats().when(|a| a.inspect_refusal(false));
    r.add("inspector.lower", &["Shift+Enter", "Shift+Keypad Enter", "Left"], "Lower property", "Lower the value, or go back one choice, for everything selected", Call(|a| a.inspect_adjust(-1, false)))
        .repeats().when(|a| a.inspect_refusal(false));
    r.add("inspector.raise-fine", &["Shift+Right"], "Raise property finely", "Raise the value by a small step", Call(|a| a.inspect_adjust(1, true)))
        .repeats().when(|a| a.inspect_refusal(false));
    r.add("inspector.lower-fine", &["Shift+Left"], "Lower property finely", "Lower the value by a small step", Call(|a| a.inspect_adjust(-1, true)))
        .repeats().when(|a| a.inspect_refusal(false));
    r.add("inspector.type", &["T"], "Type property", "Type a value for everything selected", Call(Studio::inspect_type))
        .when(|a| a.inspect_refusal(true));
    r.add("inspector.open", &["O"], "Open property's page", "Show the page that edits the device, patch, instrument, clip or notes behind the property", Call(Studio::inspect_open))
        .when(|a| a.inspect_open_refusal());
    r.add("inspector.help", &["H"], "List inspector keys", "List the keys of the inspector, and change them", Call(|a| a.show_keys("Inspector")));
    r.add("inspector.leave", &["Esc"], "Leave inspector", "Give the keys back to the arrangement", Call(Studio::inspect_leave));
}
/// Keys of the mixer. What each does is in `mixer.rs`, and so are the reasons
/// why it cannot.
#[rustfmt::skip]
fn mixer(r: &mut Rows) {
    use Run::Mixer as K;
    r.section("Mixer", Context::Mixer, 0);
    r.add("mixer.left", &["Left"], "Previous strip", "Move to the strip at the left", K(Desk_::Strip(-1)));
    r.add("mixer.right", &["Right"], "Next strip", "Move to the strip at the right. The master comes last", K(Desk_::Strip(1)));
    r.add("mixer.first", &["Ctrl+Home"], "First strip", "Go to the first strip", K(Desk_::Edge(false)));
    r.add("mixer.last", &["Ctrl+End"], "Master strip", "Go to the master strip", K(Desk_::Edge(true)));
    r.add("mixer.next-part", &["Tab"], "Next strip control", "Go through fader, pan, output, group, sends and inserts of a strip", K(Desk_::Spot(1)));
    r.add("mixer.previous-part", &["Shift+Tab"], "Previous strip control", "Go through the controls of a strip the other way", K(Desk_::Spot(-1)));
    r.add("mixer.up", &["Up", "Enter", "Keypad Enter"], "Raise strip control", "Raise the control by a decibel or a step, or take the next choice. Enter lists the choices", K(Desk_::Turn(1)));
    r.add("mixer.down", &["Down", "Shift+Enter", "Shift+Keypad Enter"], "Lower strip control", "Lower the control by a decibel or a step, or go back one", K(Desk_::Turn(-1)));
    r.add("mixer.up-fine", &["Shift+Up"], "Raise strip control finely", "Raise the control by a tenth of a step", K(Desk_::Fine(1)));
    r.add("mixer.down-fine", &["Shift+Down"], "Lower strip control finely", "Lower the control by a tenth of a step", K(Desk_::Fine(-1)));
    r.add("mixer.reset", &["0"], "Reset strip control", "Set a fader or send to 0 dB, or a pan to the middle", K(Desk_::Reset));
    r.add("mixer.clear", &["Backspace"], "Clear clip marks", "Forget which strips were too loud and their true peaks, and measure loudness from now on", K(Desk_::Clear));
    r.add("mixer.mute", &["M"], "Mute strip", "Silence the track, folder or bus, or bring it back", K(Desk_::Mute));
    r.add("mixer.solo", &["O"], "Solo strip", "Hear only this strip and other solos, or it alone if the settings say so", K(Desk_::Solo));
    r.add("mixer.solo-only", &["Shift+O"], "Solo strip alone", "Hear only this strip, and clear every other solo", K(Desk_::SoloOnly));
    r.add("mixer.solo-safe", &["P"], "Solo safe strip", "Keep this strip heard whatever else is soloed, as returns often need", K(Desk_::SoloSafe));
    r.add("mixer.cue", &["C"], "Cue strip", "Hear this strip on the cue. The mix goes on as it is", K(Desk_::Cue));
    r.add("mixer.side", &["X"], "Next crossfader side", "Put the strip on side A, side B or neither", K(Desk_::Side(1)));
    r.add("mixer.side-back", &["Shift+X"], "Previous crossfader side", "The same choices the other way", K(Desk_::Side(-1)));
    r.add("mixer.rest", &["Shift+M"], "Deactivate strip", "Take the strip out of the project's work, or bring it back as it was", K(Desk_::RestStrip));
    r.add("mixer.arm", &["E"], "Arm strip", "Let empty launcher slots of this track record", K(Desk_::Arm));
    r.add("mixer.help", &["H"], "List mixer keys", "List the keys of the mixer, and change them", Run::Call(|a| a.show_keys("Mixer")));
    r.add("mixer.fold", &["F"], "Fold strip", "Hide or show the strips in this folder or stem type, or those of the layers or pads of an instrument", K(Desk_::Fold));
    r.add("mixer.bypass", &["B"], "Insert on or off", "Switch the insert with the focus", K(Desk_::Bypass));
    r.add("mixer.rest-insert", &["Shift+B"], "Deactivate insert", "Take the insert with the focus out of the project's work, or bring it back as it was", K(Desk_::Rest));
    r.add("mixer.open", &["Ctrl+Up"], "Open insert", "Show the page that edits the insert with the focus, or where the remote controls of the strip are chosen", K(Desk_::Open));
    r.add("mixer.carry-up", &["Alt+Up"], "Move insert up", "Move the insert ahead of the one before it", K(Desk_::Carry(-1)));
    r.add("mixer.carry-down", &["Alt+Down"], "Move insert down", "Move the insert after the next one", K(Desk_::Carry(1)));
    r.add("mixer.add-send", &["N"], "Add strip send", "List the buses that this strip, or all selected tracks, can send to, with a new one first", K(Desk_::AddSend));
    r.add("mixer.remove-send", &["Shift+Delete"], "Remove strip send", "Remove the send with the focus", K(Desk_::RemoveSend));
    r.add("mixer.tap", &["T"], "Send before or after fader", "Take the send with the focus before or after the fader", K(Desk_::Tap));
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
    r.add("notes.channel-up", &[], "Next channel of notes", "Give the selected notes the next MIDI channel, which instruments, note effects and conditions can go by", N(Note::Operate(Change::Channel(1)))).repeats();
    r.add("notes.channel-down", &[], "Previous channel of notes", "Give the selected notes the MIDI channel before", N(Note::Operate(Change::Channel(-1)))).repeats();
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

    r.add("notes.range-wider", &[], "Wider random range of points", "Let the chosen points of the expression lane land further from their values, anew for every note that plays", w(Way::Range(1)));
    r.add("notes.range-narrower", &[], "Narrower random range of points", "Keep the chosen points closer to their values", w(Way::Range(-1)));
    r.add("notes.range-none", &[], "No random range for points", "Let the chosen points land on their values again", w(Way::Range(0)));
    r.add("notes.range-dice", &[], "New dice for the points of notes", "Throw the ranges in this expression lane anew for the selected notes", w(Way::Dice));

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
    r.add("notes.tools", &["D"], "Note tools", "Open the page of note tools and give it the keys, or give them back to the notes", N(Note::Desk(Act::Open, 1)));
    r.add("notes.steps", &["Shift+D"], "Step input on or off", "Write each note or chord from a keyboard at the note cursor, and go on by a step", N(Note::Desk(Act::Steps, 1)));
}
/// The page of note tools. What it lists is in `roll/desk.rs`. Its keys work
/// while it has them, and come before those of the piano roll.
#[rustfmt::skip]
fn note_tools(r: &mut Rows) {
    let n = |act, way| Run::Note(Note::Desk(act, way));
    r.section("Note tools: page", Context::NoteTools, 0);
    r.add("tools.leave", &["D"], "Keys back to notes", "Leave the page open and give the keys back to the notes", n(Act::Open, 1));
    r.add("tools.close", &["Esc"], "Close note tools", "Close the page of note tools", n(Act::Close, 1)).loose(SHIFT);
    r.add("tools.next", &["Down"], "Next tool", "Mark the row below", n(Act::Row, 1));
    r.add("tools.previous", &["Up"], "Previous tool", "Mark the row above", n(Act::Row, -1));
    r.add("tools.next-page", &["Tab"], "Next page of tools", "Show the next page of note tools", n(Act::Page, 1));
    r.add("tools.previous-page", &["Shift+Tab"], "Previous page of tools", "Show the page of note tools before", n(Act::Page, -1));
    r.add("tools.raise", &["Right"], "Raise tool setting", "Raise the setting on the marked row, or take the next choice", n(Act::Turn, 1));
    r.add("tools.lower", &["Left"], "Lower tool setting", "Lower the setting on the marked row, or go back one choice", n(Act::Turn, -1));
    r.add("tools.use", &["Enter", "Keypad Enter"], "Use marked tool", "Do what the marked row says", n(Act::Use, 1));
    r.add("tools.use-back", &["Shift+Enter", "Shift+Keypad Enter"], "Lower marked tool", "Lower the marked row, like a right click", n(Act::Use, -1));
    const NAMES: [&str; PAGES.len()] = ["Note tools: edit", "Note tools: velocity", "Note tools: quantize", "Note tools: key", "Note tools: steps", "Note tools: view", "Note tools: draw"];
    for (page, name) in NAMES.iter().enumerate() {
        r.section(name, Context::NoteTools, 0);
        for i in ITEMS.iter().filter(|i| i.page == page) {
            r.add(i.id, i.keys, i.name, i.about, n(i.act, i.way));
            if i.look == Look::Value {
                let row = r.add("", i.lower, "", i.about, n(i.act, -1));
                row.id = format!("{}.lower", i.id).into();
                row.name = format!("{}, lower", i.name).into();
            }
        }
    }
    r.section("Step input", Context::NoteSteps, 0);
    for (id, keys, act, way, name, about) in STEPPING {
        r.add(id, keys, name, about, n(act, way));
    }
}
/// Recording, and the take lanes while they have the keys. What each does is in
/// `record.rs` and `takes.rs`.
#[rustfmt::skip]
fn recording(r: &mut Rows) {
    use Run::Call;
    let some_track = |a: &Studio| a.now.session.tracks.is_empty().then_some(NO_TRACKS);
    r.section("Recording", Context::Global, 0);
    r.add("record.arm", &["Ctrl+Alt+A"], "Arm tracks", "Let the selected tracks record, or no longer", Call(Studio::arm_chosen)).when(some_track);
    r.add("record.phrase", &["Ctrl+Alt+R"], "Keep what was just played", "Make a clip of the last phrase that was played on MIDI or the computer keys while nothing recorded", Call(Studio::capture_phrase)).when(Studio::phrase_refusal);
    r.add("record.punch", &[], "Punch over marked time", "Record only inside the marked time, or else the loop", Call(Studio::punch_marked)).when(Studio::punch_refusal);
    r.add("record.punch-clear", &[], "Clear punch points", "Record from the playhead until the recording ends", Call(Studio::punch_clear)).when(|a| a.capturing().then_some(TAKING));
    r.add("record.page", &[], "Recording settings", "Count-in, pre-roll, how notes are recorded, and how takes are kept", Call(Studio::open_recording));
    r.add("record.recover", &[], "Recover takes", "Bring back takes of a program that ended in the middle of a recording", Call(Studio::takes_recover)).when(Studio::recover_refusal);
    r.section("Arrangement: takes", Context::Arrange, 0);
    r.add("arrange.takes", &["V"], "Show or hide takes", "Open the lanes with every take of the clips on this track", Call(Studio::lanes_toggle)).when(Studio::lanes_refusal);
    let here = Context::Takes;
    r.section("Take lanes", here, 0);
    r.add("takes.up", &["Up"], "Take above", "Choose the take above", Call(|a| a.lanes_take(-1))).repeats();
    r.add("takes.down", &["Down"], "Take below", "Choose the take below", Call(|a| a.lanes_take(1))).repeats();
    r.add("takes.previous", &["Left"], "Previous region", "Choose the region of the comp before", Call(|a| a.lanes_region(-1))).repeats();
    r.add("takes.next", &["Right"], "Next region", "Choose the following region of the comp", Call(|a| a.lanes_region(1))).repeats();
    r.add("takes.use", &["Enter", "Keypad Enter"], "Use take in this region", "Let the chosen take play in the chosen region", Call(Studio::lanes_use));
    r.add("takes.use-marked", &["Shift+Enter", "Shift+Keypad Enter"], "Use take over marked time", "Let the chosen take play in the marked time, or all through the clip", Call(Studio::lanes_use_marked));
    r.add("takes.alone", &["I"], "Hear take alone", "Play the chosen take in place of the comp, or the comp again", Call(Studio::lanes_audition));
    r.add("takes.split", &["X"], "Split region at playhead", "Cut the comp at the playhead, so that both sides can have a take", Call(Studio::lanes_split));
    r.add("takes.split-bars", &["B"], "Split takes at bars", "Cut the comp at every bar line", Call(Studio::lanes_bars));
    r.add("takes.split-onsets", &["O"], "Split takes at onsets", "Cut the comp where the chosen take has its notes or hits", Call(Studio::lanes_onsets));
    r.add("takes.join", &["J"], "Join with region before", "Take the boundary before this region away", Call(Studio::lanes_join));
    r.add("takes.rest", &["Shift+Delete", "Shift+Backspace"], "Silence region", "Let no take play in this region", Call(Studio::lanes_rest));
    r.add("takes.left", &["Ctrl+Left"], "Boundary to the left", "Move the start of this region to the grid line before", Call(|a| a.lanes_shift(-1, false))).repeats();
    r.add("takes.right", &["Ctrl+Right"], "Boundary to the right", "Move the start of this region to the next grid line", Call(|a| a.lanes_shift(1, false))).repeats();
    r.add("takes.fine-left", &["Ctrl+Shift+Left"], "Boundary 1 ms left", "Move the start of this region by a millisecond", Call(|a| a.lanes_shift(-1, true))).repeats();
    r.add("takes.fine-right", &["Ctrl+Shift+Right"], "Boundary 1 ms right", "Move the start of this region by a millisecond", Call(|a| a.lanes_shift(1, true))).repeats();
    r.add("takes.fade-longer", &["]"], "Longer crossfades", "Fade longer from one take to the next", Call(|a| a.lanes_fade(1)));
    r.add("takes.fade-shorter", &["["], "Shorter crossfades", "Fade shorter from one take to the next", Call(|a| a.lanes_fade(-1)));
    r.add("takes.mark", &["K"], "Mark take", "Say how good the chosen take is, with up to three marks. After the third there is none", Call(|a| a.lanes_mark(1)));
    r.add("takes.unmark", &["Shift+K"], "Lower mark of take", "Take one mark away from the chosen take", Call(|a| a.lanes_mark(-1)));
    r.add("takes.best", &[], "Use best take", "Let the take with the most marks play all through the clip, the later one among equals", Call(Studio::lanes_best));
    r.add("takes.remove", &["Delete", "Backspace"], "Remove take", "Take the chosen take away. Its regions go to the one above", Call(Studio::lanes_remove));
    r.add("takes.flatten", &["W"], "Flatten comp", "Keep what the comp plays and let go of its takes. Notes let go of them the second time", Call(Studio::lanes_flatten));
    r.add("takes.leave", &["Esc"], "Leave take lanes", "Drop a drag, or give the keys back to the arrangement", Call(Studio::lanes_leave));
    r.add("takes.help", &["H"], "List take keys", "List the keys of the take lanes, and change them", Call(|a| a.show_keys("Take lanes")));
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
    r.add("launcher.previous-track", &["Up"], "Previous launcher track", "Choose the row above, which is a track, a folder or a bus. Whole scenes come before the first one", G(Clips::Move(0, -1))).loose(SHIFT);
    r.add("launcher.next-track", &["Down"], "Next launcher track", "Choose the row below, which is a track, a folder or a bus", G(Clips::Move(0, 1))).loose(SHIFT);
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
    r.add("launcher.launch", &["Enter", "Keypad Enter"], "Launch, record or pin", "Launch this slot, or a folder's scene. An empty slot records if armed, or takes the selected clip", G(Clips::Enter(false)));
    r.add("launcher.scene", &["Shift+Enter", "Shift+Keypad Enter"], "Launch scene", "Launch the chosen scene on every track", G(Clips::Enter(true)));
    r.add("launcher.stop", &["X"], "Stop launched clip", "Stop the launched clip on this track, or those of this folder, at the next launch point", G(Clips::Stop(false)));
    r.add("launcher.stop-all", &["Shift+X"], "Stop all launched clips", "Stop every launched clip at the next launch point", G(Clips::Stop(true)));
    r.add("launcher.return", &["B"], "Return track to arrangement", "Stop the launched clip and follow the arrangement. On a folder, all its tracks do", G(Clips::Back(false)));
    r.add("launcher.return-all", &["Shift+B"], "Return all tracks to arrangement", "Stop every launched clip and follow the arrangement", G(Clips::Back(true)));
    r.add("launcher.arm", &["A"], "Arm track for slots", "Let empty slots of this track record", G(Clips::Arm)).loose(SHIFT);
    r.add("launcher.record", &["T"], "Record into slots", "Record into this scene, or the next free slot, on every armed track. Again to finish", G(Clips::Record(false)));
    r.add("launcher.record-take", &["Shift+T"], "Record another take", "Record over the clips of this scene on every armed track. The old takes stay", G(Clips::Record(true)));
    r.add("launcher.mark", &["J"], "Mark round or take", "Say how good the round being recorded is, or the take that plays here. After three marks there is none", Run::Call(|a| a.take_mark(1)))
        .when(|a| a.mark_refusal());
    r.add("launcher.best", &[], "Use best take in slot", "Let the take with the most marks play in this slot", Run::Call(Studio::take_best))
        .when(|a| a.slot_lanes_refusal());
    r.add("launcher.takes", &["V"], "Takes of this slot", "Show the takes of this slot in lanes below the grid and give them the keys, or hide them", Run::Call(Studio::slot_lanes_toggle))
        .when(|a| a.knob_refusal(launch::Knob::Comp));
    r.add("launcher.overdub", &["O"], "Overdub notes", "Add the notes you play to the note clip that is playing, or stop adding", G(Clips::Overdub)).loose(SHIFT);

    r.section("Clip launcher: edit", here, 0);
    r.add("launcher.copy", &["Ctrl+C"], "Copy slot or scene", "Copy the clip in this slot, or the scene. On a folder, only what its tracks have in it", G(Clips::Copy)).loose(SHIFT);
    r.add("launcher.cut", &["Ctrl+X"], "Cut slot or scene", "Copy the slot or scene and remove it", G(Clips::Cut)).loose(SHIFT);
    r.add("launcher.paste", &["Ctrl+V"], "Paste slot or scene", "Put the copied clip here, or the copied scene after this one", G(Clips::Paste)).loose(SHIFT);
    r.add("launcher.duplicate", &["Ctrl+D"], "Duplicate slot or scene", "Copy the clip to the next free slot, or the scene after itself", G(Clips::Duplicate)).loose(SHIFT);
    r.add("launcher.clear", &["Delete", "Backspace"], "Clear slot or remove scene", "Empty this slot, or remove the scene if its name has the focus", G(Clips::Delete)).loose(SHIFT);
    r.add("launcher.carry-left", &["Alt+Left"], "Move slot or scene left", "Move the clip or the scene one place to the left", G(Clips::Carry(-1, 0))).loose(SHIFT);
    r.add("launcher.carry-right", &["Alt+Right"], "Move slot or scene right", "Move the clip or the scene one place to the right", G(Clips::Carry(1, 0))).loose(SHIFT);
    r.add("launcher.carry-up", &["Alt+Up"], "Move slot up", "Move the clip to the track above", G(Clips::Carry(0, -1))).loose(SHIFT);
    r.add("launcher.carry-down", &["Alt+Down"], "Move slot down", "Move the clip to the track below", G(Clips::Carry(0, 1))).loose(SHIFT);
    r.add("launcher.automation", &[], "Automation of this slot", "Show the automation clip of this slot, or put a new one into an empty slot of a track, folder or bus", Run::Call(Studio::sweep_open))
        .when(|a| a.sweep_refusal());
    r.add("launcher.alone", &[], "Launch a folder's automation alone", "Launch the automation clip in this scene of a folder without the clips of its tracks", Run::Call(Studio::sweep_alone))
        .when(|a| a.alone_refusal());
    r.add("launcher.insert", &["Insert"], "Insert scene here", "Add an empty scene before the chosen one", G(Clips::Insert(false)));
    r.add("launcher.append", &["Shift+Insert"], "Add scene at the end", "Add an empty scene after the last one", G(Clips::Insert(true)));
    r.add("launcher.name", &["N"], "Name clip or scene", "Type a name for the clip in this slot, or for the scene", G(Clips::Name)).loose(SHIFT);
    r.add("launcher.color-next", &["C"], "Next clip color", "Give the clip or scene its next color", G(Clips::Color(1)));
    r.add("launcher.color-previous", &["Shift+C"], "Previous clip color", "Give the clip or scene the color before", G(Clips::Color(-1)));
    r.add("launcher.rest", &["M"], "Deactivate slot", "Leave the clip in this slot out, or bring it back", Run::Call(Studio::clips_turn_here))
        .loose(SHIFT)
        .when(|a| a.clips_turn_refusal());
    r.add("launcher.comment", &["Y"], "Comment on slot or scene", "Write about the clip in this slot, or about the scene", Run::Call(Studio::comment_edit))
        .loose(SHIFT)
        .when(|a| a.comment_refusal(&a.comment_here()));
    r.add("launcher.arrange", &["P"], "Slot to arrangement", "Write one pass of this slot, or of the scene of a folder, into the arrangement at the playhead", G(Clips::Arrange)).loose(SHIFT);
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
const KNOBS: [Setting; 28] = [
    ("launcher.set.take", Some("launcher.set.take.lower"), Knob::Which, "Slot take", "Which of the takes in this slot plays"),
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
    ("launcher.set.after-bars", Some("launcher.set.after-bars.lower"), Knob::Bars, "Bars before next action", "Bars until the next action, in place of plays. No bars and beats counts plays"),
    ("launcher.set.after-beats", Some("launcher.set.after-beats.lower"), Knob::Beats, "Beats before next action", "Beats until the next action, on top of the bars"),
    ("launcher.set.chance", Some("launcher.set.chance.lower"), Knob::Chance, "Chance of next action", "How often the next action happens. Otherwise the second one does"),
    ("launcher.set.else", Some("launcher.set.else.lower"), Knob::Second, "Second next action", "What happens when the next action does not"),
    ("launcher.set.scene-then", Some("launcher.set.scene-then.lower"), Knob::SceneThen, "Scene next action", "What follows after this scene has played for its bars. Empty scenes are passed over"),
    ("launcher.set.scene-after", Some("launcher.set.scene-after.lower"), Knob::SceneBars, "Bars before scene next action", "How many bars this scene plays before what follows"),
    ("launcher.set.seed", Some("launcher.set.seed.lower"), Knob::Seed, "Order of random actions", "Another number draws another order. The same one always draws the same"),
    ("launcher.set.ending", Some("launcher.set.ending.lower"), Knob::Ending, "After an automation clip", "What an automation clip leaves behind: its settings on their lanes, at the last value, or as they were before"),
    ("launcher.set.default", Some("launcher.set.default.lower"), Knob::Global, "Default launch point", "Where launches wait for, unless a clip says otherwise"),
    ("launcher.set.record-for", Some("launcher.set.record-for.lower"), Knob::TakeBars, "Slot recording length", "Length of a recording. An open end stops on the next launch"),
    ("launcher.set.rounds", Some("launcher.set.rounds.lower"), Knob::Rounds, "Rounds of a slot recording", "How often a recording goes round. Every round is kept as a take"),
    ("launcher.set.then-play", None, Knob::Keeps, "Take that plays after recording", "The last round plays on, or the one with the most marks"),
    ("launcher.set.edits", None, Knob::Edits, "Edits of playing slots", "Hear edits of a clip that plays from a slot at once, or from its next round on"),
    ("launcher.set.track-then", Some("launcher.set.track-then.lower"), Knob::TrackThen, "Track next action", "What clips of this track do at their end: go on, return to the arrangement, or launch the next one"),
    ("launcher.set.pads", None, Knob::Pads, "Launch scenes from MIDI keys", "Launch the scenes with the keys 36 to 51 of a MIDI input"),
    ("launcher.set.clock", None, Knob::Clock, "Clock of the launcher", "Follow the clock and transport of a MIDI input, and show its tempo"),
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
    r.add("automation.owner-next", &["Ctrl+Page Down"], "Curves of the next owner", "Go from the track to its selected clip, to the slot of the launcher and on to the buses", C(Curves::Owner(1))).loose(SHIFT_ALT);
    r.add("automation.owner-previous", &["Ctrl+Page Up"], "Curves of the previous owner", "Go through the track, its selected clip and the buses the other way", C(Curves::Owner(-1))).loose(SHIFT_ALT);
    r.add("automation.focus-next", &["Tab"], "Next automation control", "Go through the controls of this page. Enter raises, Shift+Enter lowers", C(Curves::Focus(1)));
    r.add("automation.focus-previous", &["Shift+Tab"], "Previous automation control", "Go through the controls of this page the other way", C(Curves::Focus(-1)));
    r.add("automation.raise", &["Enter", "Keypad Enter"], "Raise automation control", "Use the control with the focus, or list what it can be. Without one this changes the mode", C(Curves::Adjust(1)));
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
    r.add("automation.range-wider", &["Y"], "Wider random ranges", "Let the selected points land further from their values, each time they are played", C(Curves::Range(1)));
    r.add("automation.range-narrower", &["Shift+Y"], "Narrower random ranges", "Keep the selected points closer to their values, down to no range at all", C(Curves::Range(-1)));
    r.add("automation.range-dice", &["E"], "New dice for points", "Throw the selected points anew inside their ranges, or the whole curve", C(Curves::Dice));
    r.add("automation.copy", &["Ctrl+C"], "Copy points", "Copy the selected points", C(Curves::Copy));
    r.add("automation.cut", &["Ctrl+X"], "Cut points", "Copy the selected points and delete them", C(Curves::Cut));
    r.add("automation.paste", &["Ctrl+V"], "Paste points", "Put the copied points at the playhead", C(Curves::Paste));

    r.section("Automation: controls", here, 0);
    let control = |c| Do(Auto(Piece::Do(c)));
    r.add("automation.mode", &[], "Automation write mode", "Cycle read, touch, latch and write", control(Control::Mode));
    r.add("automation.shape", &[], "Shape after points", "Line, hold, curve or S-shape after the selected points", control(Control::Shape));
    r.add("automation.kind", &[], "Kind of curve", "Whether this curve is the value itself, moves it up and down, or scales it", control(Control::Kind));
    r.add("automation.flatten", &[], "Flatten the curves of this setting", "Put the curves over this setting into its own", control(Control::Flatten));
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

    r.add("audio.sampler", &["Y"], "Slice to sampler at onsets", "Make a sampler track with a key for each attack, and notes that replay the clip", Run::Call(|a| a.slice_to_sampler(Slices::Onsets)))
        .when(|a| a.wave_refusal(Audio::Kit(Slices::Onsets)));
    r.add("audio.sampler-grid", &["Alt+Y"], "Slice to sampler on the grid", "Make a sampler track with a key for each grid step", Run::Call(|a| a.slice_to_sampler(Slices::Grid)))
        .when(|a| a.wave_refusal(Audio::Kit(Slices::Grid)));
    r.add("audio.sampler-markers", &["Shift+Y"], "Slice to sampler at markers", "Make a sampler track with a key for each part between markers", Run::Call(|a| a.slice_to_sampler(Slices::Markers)))
        .when(|a| a.wave_refusal(Audio::Kit(Slices::Markers)));

    r.add("audio.waves", &["Alt+W"], "Wavetable from clip", "Make a wavetable synth track from this clip or its marked region, cut at its pitch", Run::Call(Studio::wave_table))
        .when(|a| recording_or_live(a).or_else(|| a.wave_table_refusal()));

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
    r.add("patch.follow-cable", &["J"], "Other end of the cable", "Go along the picked cable, or the first one here, to the port at its other end", P(Nodes::Follow));
    r.add("patch.whole", &["T"], "Settings of the whole patch", "Move the focus to voices, stack, glide and macro knobs, or back", P(Nodes::Settings)).loose(SHIFT);
    r.add("patch.escape", &["Esc"], "Drop, close or choose nothing", "Drop a cable or drag, close the key list, or choose no nodes", P(Nodes::Escape)).loose(SHIFT);

    r.section("Patch: edit", here, 0);
    r.add("patch.add", &["A", "Insert"], "Add module", "Search all modules and add one to the patch", P(Nodes::Add)).loose(SHIFT);
    r.add("patch.insert", &["I"], "Put module into cable", "Search a module and put it into the picked cable, or the cable of this port", P(Nodes::Insert)).loose(SHIFT);
    r.add("patch.swap", &["Q"], "Swap module", "Put another module in the place of this one and keep its cables", P(Nodes::Swap)).loose(SHIFT);
    r.add("patch.follow-key", &["K"], "Follow key of project", "Let the modules with a scale take root and scale from the project, or have their own", P(Nodes::Tonal)).loose(SHIFT);
    r.add("patch.text", &["E"], "Write text on canvas", "Add a text to the canvas", P(Nodes::Write));
    r.add("patch.frame", &["Shift+E"], "Frame nodes", "Put a coloured frame around the chosen nodes. It moves them along", P(Nodes::Frame));
    r.add("patch.next-mark", &["M"], "Next text or frame", "Go through the texts and frames of the canvas", P(Nodes::Mark(1)));
    r.add("patch.previous-mark", &["Shift+M"], "Previous text or frame", "Go through the texts and frames the other way", P(Nodes::Mark(-1)));
    r.add("patch.enter", &["Enter", "Keypad Enter"], "Connect port or choose setting", "Start or finish a cable at a port, or list the choices of a setting", P(Nodes::Enter));
    r.add("patch.raise", &["Alt+Up", "Alt+Right"], "Raise setting or cable", "Turn up the setting with the focus, or the amount of a cable", P(Nodes::Adjust(1, false)));
    r.add("patch.lower", &["Alt+Down", "Alt+Left"], "Lower setting or cable", "Turn down the setting with the focus, or the amount of a cable", P(Nodes::Adjust(-1, false)));
    r.add("patch.raise-fine", &["Alt+Shift+Up", "Alt+Shift+Right"], "Raise setting or cable slightly", "The same in small steps", P(Nodes::Adjust(1, true)));
    r.add("patch.lower-fine", &["Alt+Shift+Down", "Alt+Shift+Left"], "Lower setting or cable slightly", "The same in small steps", P(Nodes::Adjust(-1, true)));
    r.add("patch.reset", &["0", "Keypad 0"], "Reset setting or cable", "Put the setting back to its default, or the cable to 100%", P(Nodes::Reset)).loose(SHIFT);
    r.add("patch.automate", &["Shift+A"], "Automate this setting", "Show the curve of the setting with the focus, or choose a parameter", Do(Auto(Piece::Focused)));
    r.add("patch.unplug", &["X"], "Unplug", "Remove the picked cable, or every cable of this port", P(Nodes::Unplug)).loose(SHIFT);
    r.add("patch.power", &["B"], "Bypass nodes", "Switch the chosen nodes off, or on again", P(Nodes::Power)).loose(SHIFT);
    r.add("patch.name", &["N"], "Name node", "Give the node with the focus a name of its own", P(Nodes::Rename)).loose(SHIFT);
    r.add("patch.record", &["W"], "Take audio or waves into a module", "Choose a clip for a Sample module, or a table for one that reads tables", P(Nodes::Record)).loose(SHIFT);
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
    r.add("patch.save", &["Shift+P"], "Save patch", "Keep this patch in your library under a name", P(Nodes::Save));
    r.add("patch.home", &["Y"], "Note patch or track patch", "Show the patch among the track's note effects, which makes and changes notes, or the track's own", P(Nodes::Home)).loose(SHIFT);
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
        "With a single voice, a new key moves the note on instead of striking it again",
        "The envelope that ends a note once it has closed, or all of them",
        "Rate the patch runs at. Higher ones make distortion cleaner",
    ];
    for (k, (name, about)) in WHOLE.into_iter().zip(about).enumerate() {
        for d in [1, -1] {
            // Power and legato go around with one click.
            if d < 0 && matches!(k, 0 | 6) {
                continue;
            }
            let row = r.add("", &[], "", about, P(Nodes::Set(k, d)));
            let id = name.to_lowercase();
            (row.id, row.name) = match (k, d) {
                (0, _) => ("patch.set.power".into(), "Patch on or off".into()),
                (6, _) => (
                    "patch.set.legato".into(),
                    "Let a one-voice patch play legato, on or off".into(),
                ),
                (_, 1) => (format!("patch.set.{id}").into(), format!("Patch {id}").into()),
                _ => (format!("patch.set.{id}.lower").into(), format!("Patch {id}, lower").into()),
            };
        }
    }
}
/// The row of modulators, and knobs while one is assigned to them. What each
/// key does is in `modulation.rs`, and so are the reasons why it cannot.
#[rustfmt::skip]
fn modulators(r: &mut Rows) {
    use Run::Call;
    macro_rules! key {
        ($id:literal, $keys:expr, $name:literal, $about:literal, $key:expr) => {
            r.add($id, &$keys, $name, $about, Call(|a| a.sway_key($key))).when(|a| a.sway_refusal($key))
        };
    }
    r.section("Modulators", Context::Modulators, 0);
    key!("modulator.assign", ["U"], "Assign modulator", "Choose knobs on this page that the chosen modulator moves", Sway::Assign);
    key!("modulator.add", ["Shift+U"], "Add modulator", "Add a modulator to the device of this page", Sway::Add);
    key!("modulator.next", ["]"], "Next modulator", "Choose the next modulator of this device", Sway::Next(1)).repeats();
    key!("modulator.previous", ["["], "Previous modulator", "Choose the modulator before", Sway::Next(-1)).repeats();
    key!("modulator.kind-next", ["D"], "Next kind of modulator", "Turn it into the next kind. Its routes stay", Sway::Kind(1));
    key!("modulator.kind-previous", ["Shift+D"], "Previous kind of modulator", "Turn it into the kind before", Sway::Kind(-1));
    key!("modulator.home-next", ["Shift+]"], "Modulators of next device", "Show the modulators of the next device of this track or bus", Sway::Home(1));
    key!("modulator.home-previous", ["Shift+["], "Modulators of previous device", "Show the modulators of the device before", Sway::Home(-1));
    key!("modulator.later", ["Alt+Shift+]"], "Move modulator later", "Move the chosen modulator to the right in its row", Sway::Move(1));
    key!("modulator.earlier", ["Alt+Shift+["], "Move modulator earlier", "Move the chosen modulator to the left in its row", Sway::Move(-1));
    key!("modulator.power", ["Alt+U"], "Modulator on or off", "Stop the chosen modulator, or let it move again", Sway::Power);
    key!("modulator.output", ["Alt+Shift+P"], "Next value of modulator", "Assign the next value of a modulator that gives several", Sway::Output);
    r.add("modulator.around", &[], "Route comes round or stops", "Let the chosen route of a modulator go on around the ends of a phase or a root, or stop there", Call(Studio::sway_around)).when(Studio::sway_around_refusal);
    r.add("modulator.down", &[], "Route only turns down, or both ways", "Let the chosen route of an LFO take a level down from where it stands, or move it up and down", Call(Studio::sway_down)).when(Studio::sway_down_refusal);
    r.add("modulator.gently", &[], "Route moves gently, or at once", "Let a device ease towards what the chosen route asks for, or be there at once", Call(Studio::sway_gently)).when(Studio::sway_gently_refusal);
    r.add("modulator.keys-line", &[], "Key curve: straight line", "Let the modulator Keys rise evenly from the lowest key to the highest", Call(|a| a.sway_layout(Some(0), 1))).when(Studio::sway_layout_refusal);
    r.add("modulator.keys-split", &[], "Key curve: split at centre", "Let the modulator Keys jump from its lowest value to its highest at the key Centre", Call(|a| a.sway_layout(Some(1), 1))).when(Studio::sway_layout_refusal);
    r.add("modulator.keys-octaves", &[], "Key curve: octave steps", "Let the modulator Keys go up one step with every octave", Call(|a| a.sway_layout(Some(2), 1))).when(Studio::sway_layout_refusal);
    r.add("modulator.numbers", &[], "Type polynomial", "Type the numbers of all powers of a polynomial in one line", Call(Studio::sway_numbers_ask)).when(Studio::sway_numbers_refusal);
    r.add("modulator.name-knob", &[], "Name project knob", "Name the knob of the project that this modulator reads", Call(Studio::sway_knob_ask)).when(Studio::sway_knob_refusal);
    for kind in crate::audio::modulation::Kind::ALL {
        // One action for each kind, to be found by name.
        let row = r.add("", &[], "", kind.about(), Run::Mover(kind)).when(|a| a.sway_refusal(Sway::Add));
        let slug: Vec<_> = kind.name().split(|c: char| !c.is_alphanumeric()).collect();
        row.id = format!("modulator.new.{}", slug.join("-").to_lowercase()).into();
        row.name = format!("Add modulator: {}", kind.name()).into();
    }
    key!("modulator.remove", ["Alt+Shift+U"], "Remove modulator", "Delete the chosen modulator and its routes", Sway::Remove);
    // Where a curve is on show, and nowhere else: N is taken in the mixer and on
    // the patch canvas, which have the row as well.
    r.section("Drawing a modulator", Context::Drawn, 0);
    key!("modulator.point-add", ["N"], "Add point to drawn curve", "Add a point behind the chosen one of a drawn modulator", Sway::Point(true));
    key!("modulator.point-remove", ["Shift+N"], "Remove point of drawn curve", "Take the chosen point of a drawn modulator away", Sway::Point(false));
    r.section("Assigning a modulator", Context::Assigning, 0);
    key!("modulator.target-next", ["Tab"], "Next knob to modulate", "Go to the next knob that can be modulated", Sway::Target(1)).repeats();
    key!("modulator.target-previous", ["Shift+Tab"], "Previous knob to modulate", "Go to the knob before", Sway::Target(-1)).repeats();
    key!("modulator.more", ["Enter", "Keypad Enter", "Up"], "Modulate more", "Move the knob with the focus further, by five percent", Sway::Amount(1, false)).repeats();
    key!("modulator.less", ["Shift+Enter", "Shift+Keypad Enter", "Down"], "Modulate less", "Move the knob with the focus less, or the other way", Sway::Amount(-1, false)).repeats();
    key!("modulator.more-fine", ["Shift+Up"], "Modulate slightly more", "Move the knob with the focus further, by one percent", Sway::Amount(1, true)).repeats();
    key!("modulator.less-fine", ["Shift+Down"], "Modulate slightly less", "Move the knob with the focus less, by one percent", Sway::Amount(-1, true)).repeats();
    key!("modulator.unassign", ["Delete", "Backspace"], "Stop modulating knob", "Take the route to the knob with the focus away", Sway::Unassign);
    key!("modulator.leave", ["Esc"], "Done assigning", "Let the knobs be turned again", Sway::Leave);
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
    r.add("instrument.patch", &["Ctrl+Shift+2"], "Turn instrument into a patch", "Put a patch that sounds the same in the place of the parts synth, ready to be wired in other ways", Call(|a| a.unfold_instrument()))
        .when(|a| recording_or_live(a).or_else(|| a.unfold_refusal()));
    r.add("instrument.export", &[], "Write sampler for other programs", "Write the samples with their keys, velocities and loops into an open multisample file", Call(|a| a.sampler_export()))
        .when(|a| a.sampler_export_refusal());
}
/// Pictures of the sampler. See `sampler.rs`.
#[rustfmt::skip]
fn sampler(r: &mut Rows) {
    use sampler::{Key as K, Mark, Side};
    use Run::Call;
    r.section("Zone map", Context::ZoneMap, 0);
    r.add("zones.left", &["Left"], "Move zone down a key", "The root key goes along, so it sounds the same", Call(|a| a.more_key(K::Shift(-1)))).repeats();
    r.add("zones.right", &["Right"], "Move zone up a key", "The root key goes along, so it sounds the same", Call(|a| a.more_key(K::Shift(1)))).repeats();
    r.add("zones.up", &["Up"], "Move zone to harder notes", "Raise both velocities of the chosen zone", Call(|a| a.more_key(K::Lift(1)))).repeats();
    r.add("zones.down", &["Down"], "Move zone to softer notes", "Lower both velocities of the chosen zone", Call(|a| a.more_key(K::Lift(-1)))).repeats();
    r.add("zones.high-down", &["Shift+Left"], "Highest key down", "Make the zone end a key lower", Call(|a| a.more_key(K::Edge(Side::High, -1)))).repeats();
    r.add("zones.high-up", &["Shift+Right"], "Highest key up", "Make the zone end a key higher", Call(|a| a.more_key(K::Edge(Side::High, 1)))).repeats();
    r.add("zones.low-down", &["Ctrl+Left"], "Lowest key down", "Make the zone begin a key lower", Call(|a| a.more_key(K::Edge(Side::Low, -1)))).repeats();
    r.add("zones.low-up", &["Ctrl+Right"], "Lowest key up", "Make the zone begin a key higher", Call(|a| a.more_key(K::Edge(Side::Low, 1)))).repeats();
    r.add("zones.loud-up", &["Shift+Up"], "Loudest velocity up", "Let harder notes play the zone", Call(|a| a.more_key(K::Edge(Side::Loud, 1)))).repeats();
    r.add("zones.loud-down", &["Shift+Down"], "Loudest velocity down", "Keep the hardest notes out of the zone", Call(|a| a.more_key(K::Edge(Side::Loud, -1)))).repeats();
    r.add("zones.soft-up", &["Ctrl+Up"], "Softest velocity up", "Keep the softest notes out of the zone", Call(|a| a.more_key(K::Edge(Side::Soft, 1)))).repeats();
    r.add("zones.soft-down", &["Ctrl+Down"], "Softest velocity down", "Let softer notes play the zone", Call(|a| a.more_key(K::Edge(Side::Soft, -1)))).repeats();
    r.add("zones.root-down", &["Alt+Left"], "Root key down", "Play the sample a semitone higher on every key", Call(|a| a.more_key(K::Root(-1)))).repeats();
    r.add("zones.root-up", &["Alt+Right"], "Root key up", "Play the sample a semitone lower on every key", Call(|a| a.more_key(K::Root(1)))).repeats();
    r.add("zones.next", &["Page Down"], "Next zone", "Choose the next zone and hear it", Call(|a| a.more_key(K::Next(1)))).repeats();
    r.add("zones.previous", &["Page Up"], "Previous zone", "Choose the zone before and hear it", Call(|a| a.more_key(K::Next(-1)))).repeats();
    r.add("zones.copy", &["Insert"], "Double zone", "Add another zone that plays the same sample", Call(|a| a.more_key(K::Copy)));
    r.add("zones.remove", &["Delete"], "Remove zone", "Take the chosen zone away", Call(|a| a.more_key(K::Remove)));
    r.add("zones.fill", &["F"], "Fill gaps between zones", "Let zones reach half way to their neighbours", Call(|a| a.more_key(K::Fill)));
    r.add("zones.pitch", &["P"], "Map zones by pitch", "Listen for the pitch of every sample. Once more sets the root keys and lays the zones out", Call(|a| a.more_key(K::Tuned)));
    r.add("zones.choose", &["C"], "Choose zone with others", "Work on several zones together, or take this one out again", Call(|a| a.more_key(K::Choose)));
    r.add("zones.all", &["A"], "Choose all zones", "Work on all zones together, or only on the one on show", Call(|a| a.more_key(K::All)));
    r.add("zones.hear", &["H"], "Hear zone", "Play the chosen zone", Call(|a| a.more_key(K::Hear)));

    r.section("Waveform of a sample", Context::Sample, 0);
    r.add("sample.left", &["Left"], "Cursor left", "Move the cursor by a hundredth of the view", Call(|a| a.more_key(K::Go(-1)))).repeats();
    r.add("sample.right", &["Right"], "Cursor right", "Move the cursor by a hundredth of the view", Call(|a| a.more_key(K::Go(1)))).repeats();
    r.add("sample.frame-left", &["Shift+Left"], "Cursor left by a frame", "Move the cursor by a single frame", Call(|a| a.more_key(K::Step(-1)))).repeats();
    r.add("sample.frame-right", &["Shift+Right"], "Cursor right by a frame", "Move the cursor by a single frame", Call(|a| a.more_key(K::Step(1)))).repeats();
    r.add("sample.carry-left", &["Ctrl+Left"], "Move marker left", "Move the chosen marker by a hundredth of the view", Call(|a| a.more_key(K::Carry(-1)))).repeats();
    r.add("sample.carry-right", &["Ctrl+Right"], "Move marker right", "Move the chosen marker by a hundredth of the view", Call(|a| a.more_key(K::Carry(1)))).repeats();
    r.add("sample.carry-frame-left", &["Ctrl+Shift+Left"], "Move marker left by a frame", "Move the chosen marker by a single frame, without snapping", Call(|a| a.more_key(K::CarryStep(-1)))).repeats();
    r.add("sample.carry-frame-right", &["Ctrl+Shift+Right"], "Move marker right by a frame", "Move the chosen marker by a single frame, without snapping", Call(|a| a.more_key(K::CarryStep(1)))).repeats();
    r.add("sample.next-marker", &["."], "Next marker of the sample", "Choose the next marker: start, loop, end or a cut", Call(|a| a.more_key(K::Pick(1)))).repeats();
    r.add("sample.previous-marker", &[","], "Previous marker of the sample", "Choose the marker before", Call(|a| a.more_key(K::Pick(-1)))).repeats();
    r.add("sample.start", &["S"], "Start here", "The zone starts to play at the cursor", Call(|a| a.more_key(K::Put(Mark::Start))));
    r.add("sample.end", &["E"], "End here", "The zone ends at the cursor", Call(|a| a.more_key(K::Put(Mark::End))));
    r.add("sample.loop-start", &["Shift+S"], "Loop from here", "The loop begins at the cursor", Call(|a| a.more_key(K::Put(Mark::LoopStart))));
    r.add("sample.loop-end", &["Shift+E"], "Loop to here", "The loop ends at the cursor", Call(|a| a.more_key(K::Put(Mark::LoopEnd))));
    r.add("sample.fade", &["F"], "Crossfade from here", "The end of the loop starts to blend into its beginning at the cursor", Call(|a| a.more_key(K::Put(Mark::Fade))));
    r.add("sample.loop", &["B"], "Loop mode", "No loop, one way round, or back and forth", Call(|a| a.more_key(K::Turns)));
    r.add("sample.find-loop", &["W"], "Find a loop", "Look for ends that fit together", Call(|a| a.more_key(K::FindLoop)));
    r.add("sample.cut", &["C", "Insert"], "Cut the sample here", "Begin a slice at the cursor", Call(|a| a.more_key(K::Slice)));
    r.add("sample.remove", &["Delete", "Backspace"], "Remove marker of the sample", "Take the chosen cut or the loop away", Call(|a| a.more_key(K::Unslice)));
    r.add("sample.snap", &["X"], "Snap to zero crossings", "Move markers to where the sound crosses zero, or to any frame", Call(|a| a.more_key(K::Snap)));
    r.add("sample.zoom-in", &["=", "Keypad +"], "Zoom into the sample", "Show less of the sample around the cursor", Call(|a| a.more_key(K::Zoom(1)))).loose(SHIFT).repeats();
    r.add("sample.zoom-out", &["-", "Keypad -"], "Zoom out of the sample", "Show more of the sample", Call(|a| a.more_key(K::Zoom(-1)))).repeats();
    r.add("sample.fit", &["Z"], "Show the whole sample", "Fit all of the sample in the picture", Call(|a| a.more_key(K::Fit)));
    r.add("sample.next", &["Page Down"], "Waveform of the next zone", "Choose the next zone and hear it", Call(|a| a.more_key(K::Next(1)))).repeats();
    r.add("sample.previous", &["Page Up"], "Waveform of the previous zone", "Choose the zone before and hear it", Call(|a| a.more_key(K::Next(-1)))).repeats();
    r.add("sample.hear", &["H"], "Hear the sample", "Play the chosen zone", Call(|a| a.more_key(K::Hear)));
}
/// Every named control on a tool page is an action too. None has a key until
/// the user gives it one.
fn page_controls(r: &mut Rows) {
    let mut all: Vec<_> = controls::all().collect();
    let place = |c: &controls::Control| {
        let own = matches!(c.sheet, Sheet::Instrument | Sheet::Engine) || c.sheet == Sheet::Wires;
        (c.sheet.page(), own)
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
            Sheet::Instrument => INSTRUMENT,
            Sheet::Engine => "Engine page",
            Sheet::Wires => "Audio device page",
            Sheet::Container => "Container page",
            s => match s.page() {
                0 => "Session page",
                1 => "Takes page",
                2 => "Clip page",
                3 => "MIDI page",
                5 if s == Sheet::Buses => "Bus pages",
                5 => "Inserts page",
                6 if s == Sheet::Hosted => "Plug-in pages",
                6 => "Sound page",
                8 => "Time page",
                modulation::PAGE => "Modulator page",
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
    r.add("text.add", &["Ctrl+Enter", "Ctrl+Keypad Enter"], "Add typed amount to each", "In a field for a number of several things, add what was typed to the value of each. Elsewhere like Enter", Text(entry::ADD)).loose(0);
    r.add("text.cancel", &["Esc"], "Cancel typing", "Leave the field and change nothing", Text("\u{1b}")).repeats();
    r.add("text.erase", &["Backspace"], "Delete a character", "Delete the last character", Text("\u{8}")).repeats();
    r.section("Lists on the patch canvas", Context::Modules, ANY);
    r.add("modules.up", &["Up"], "Module above", "Mark the row above", Run::Patch(Nodes::Pick(-1)));
    r.add("modules.down", &["Down"], "Module below", "Mark the row below", Run::Patch(Nodes::Pick(1)));
    r.add("modules.page-up", &["Page Up"], "Module list up", "Move up by a page", Run::Patch(Nodes::Pick(-8)));
    r.add("modules.page-down", &["Page Down"], "Module list down", "Move down by a page", Run::Patch(Nodes::Pick(8)));
    r.add("modules.family-back", &["Left"], "Previous family of modules", "Show only the family before", Run::Patch(Nodes::Family(-1)));
    r.add("modules.family-next", &["Right"], "Next family of modules", "Show only the next family", Run::Patch(Nodes::Family(1)));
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
    r.add("list.accept", &["Enter", "Keypad Enter"], "Use row", "Run the action, take the choice, or change a key on the shortcuts page", List(Step::Accept));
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
    r.add("list.pin", &["Insert"], "Pin row", "Put the command on the bar of pinned commands, or take it off", List(Step::Pin));
    r.add("list.close", &["Esc"], "Close", "Close the palette, a list of choices or the shortcuts page", List(Step::Close));
}

/// What the keys of the start page do not reach: it covers the project.
const EDITS: [&str; 9] = [
    "Edit",
    "Track",
    "Markers",
    "Tempo and meter",
    "Key of the project",
    "Presets",
    "Bounce",
    "View",
    "Plug-ins",
];
/// What the help does everywhere, also over a window that takes every key.
const HELP: [&str; 6] = [
    "help.focus",
    "help.manual",
    "help.keys",
    "help.tour-next",
    "help.tour-back",
    "help.tour-leave",
];
/// Commands that stand on a control with the value of a choice.
const CHOICES: [&str; 8] = [
    "keys.strike",
    "snap.division",
    "stretch.cycle-follow",
    "stretch.formants",
    "stretch.gaps",
    "stretch.tail",
    "stretch.usual",
    "view.note-colors",
];
/// Whether a command uses a control as a click does, and so asks for the list
/// of what that can be. Its key is Enter, or one that somebody gave it. Those
/// beside Enter go one step, as Right does. `None` is a button.
fn asks(c: &Command, chord: Option<Chord>) -> bool {
    use sdl2::keyboard::Keycode as K;
    let enter = |k: &Chord| matches!(k.key, K::RETURN | K::KP_ENTER) && k.mods == 0;
    if matches!(c.run, Run::Control(_, _, _, d) if d > 0) || c.id == "mixer.add-send" {
        return true;
    }
    if CHOICES.contains(&&*c.id) {
        return chord.is_none_or(|k| !c.defaults.contains(&k));
    }
    c.defaults.iter().any(enter)
        && chord.is_none_or(|k| enter(&k) || !c.defaults.contains(&k))
}
/// Whether such a command is for one choice alone. The others are for the
/// control that has the keys.
fn named(c: &Command) -> bool {
    matches!(c.run, Run::Control(..)) || c.id == "mixer.add-send" || CHOICES.contains(&&*c.id)
}
pub(super) const NO_TRACKS: &str = "Record or import a track first";
/// A curve belongs to something that plays ahead of the master.
pub(super) const WHOLE_SONG: &str =
    "The master has no curve. “Effects on the whole mix” puts a bus before it, whose fader has one";
/// The bar numbers of the ruler move the playhead, so it says where.
pub(super) const MARK: &str = "Mark some time first: drag along the seconds under the bar numbers";
pub(super) const TAKING: &str = "Stop recording first";
pub(super) const LIVE: &str = "Stop the performance first";
pub(super) const BUSY: &str = "Wait for the current file to finish";
pub(super) fn recording_or_live(a: &Studio) -> Option<&'static str> {
    let live = a.live.running.then_some(LIVE);
    live.or_else(|| a.capturing().then_some(TAKING))
}
/// The library and its prompts.
fn prompts(a: &Studio) -> Option<&'static str> {
    recording_or_live(a)
}

/// Exports need something to write, and one runs at a time.
fn writable(a: &Studio) -> Option<&'static str> {
    let none = a.now.session.tracks.is_empty().then_some(NO_TRACKS);
    let busy = (a.busy() || a.exchange_pending()).then_some(BUSY);
    recording_or_live(a).or(none).or(busy)
}

/// Actions on the F8 page, in cards by category.
pub(super) const QUICK: [&str; 44] = [
    "help.palette",
    "help.shortcuts",
    "help.explain",
    "help.focus",
    "help.manual",
    "help.keys",
    "help.tour",
    "pins.show",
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
    "help.speak",
    "file.new",
    "file.browse",
    "file.library",
    "file.save",
    "file.save-as",
    "file.export",
    "project.page",
    "edit.undo",
    "edit.redo",
    "edit.history",
    "edit.split",
    "edit.duplicate",
    "edit.delete",
    "view.zoom-in",
    "view.zoom-out",
    "view.fit",
    "view.mix",
    "view.edit",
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
    /// The command whose list is asked for, where it is for one choice alone.
    pub(super) asking: Option<usize>,
    pub palette: Option<palette::Palette>,
    /// What a control can be, over everything else.
    pub choices: Option<choices::Choices>,
    /// Whoever presses something now gets its list.
    pub(super) hand: Option<choices::Hand>,
    /// A text being typed, or a question, over the workspace.
    pub entry: Option<entry::Entry>,
    pub ask: Option<entry::Ask>,
    /// A form over the workspace.
    pub dialog: Option<dialog::Dialog>,
    pub editor: Option<palette::Editor>,
    /// Show a card about whatever is under the pointer or has the focus.
    pub explain: bool,
    /// The help panel, the manual, hints and the tour.
    pub help: help::Guide,
    /// Palette choices, latest first.
    pub(super) recent: Vec<usize>,
    /// Window height at the last frame, in logical pixels.
    pub(super) height: f32,
    /// The key that holds down a launcher slot.
    held: Option<sdl2::keyboard::Keycode>,
    /// A comment being written, and words copied from one.
    pub comment: Option<comment::Writing>,
    /// A colour that is being chosen.
    pub mixing: Option<crate::studio::colors::Mixing>,
    /// The window for drawn curves.
    pub board: Option<crate::studio::curves::Board>,
    /// The window for wavetables.
    pub bench: Option<crate::studio::tables::Bench>,
    /// How it was used last in this window.
    pub(super) sketch: displays::Sketch,
    /// Commands that the user has as buttons in this window.
    pub pins: pins::Bar,
    pub(super) copied: Option<String>,
    /// They were copied just now, and the shared clipboard has yet to get them.
    pub(super) lends: bool,
}
impl Desk {
    /// It is held down in one window.
    pub(super) fn holds(&mut self) -> &mut Option<sdl2::keyboard::Keycode> {
        &mut self.held
    }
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
            0 if self.exchange.active => Sheet::Exchange,
            0 if self.mastering.active => Sheet::Master,
            0 if self.front.open || self.stock.open => return None,
            0 if self.shelf.page => Sheet::Project,
            0 if self.engine.open => Sheet::Engine,
            0 if self.wires.open => Sheet::Wires,
            0 if self.prefs.display.open => Sheet::Display,
            0 if self.prefs.page => Sheet::Settings,
            0 if self.touch.page => Sheet::Touch,
            0 if self.phones.open => Sheet::Cue,
            0 if self.out.page => Sheet::Outgoing,
            0 if self.sync.open && self.sync.midi => Sheet::SyncMidi,
            0 if self.sync.open => Sheet::Sync,
            0 => Sheet::Session,
            1 if self.tape.page => Sheet::Recording,
            1 => Sheet::Takes,
            2 if self.printer.page => Sheet::Bounce,
            2 if self.elastic.active => Sheet::Stretch,
            2 => Sheet::Clip,
            3 if self.control_page().is_some() => match self.control_page()? {
                control::pages::Kind::Ports => Sheet::Ports,
                control::pages::Kind::Mappings => Sheet::Mappings,
                control::pages::Kind::Remote => Sheet::Remotes,
                control::pages::Kind::Track => Sheet::TrackMidi,
                control::pages::Kind::Controllers => Sheet::Controllers,
                control::pages::Kind::Network => Sheet::Network,
            },
            3 => match first {
                Some("Note effects") => Sheet::NoteFx,
                Some("Instrument") if self.panel.tools[0].label == "Page" => Sheet::Instrument,
                Some("Container") => Sheet::Container,
                Some("Detail") => Sheet::Detail,
                _ => Sheet::Midi,
            },
            5 if self.routes => Sheet::Buses,
            5 => Sheet::Inserts,
            6 if self.hosted_open() => Sheet::Hosted,
            6 => Sheet::Sound,
            8 => Sheet::Time,
            // Otherwise the canvas is on show, with a context of its own.
            11 if !self.patch_ready() => Sheet::Patch,
            modulation::PAGE => Sheet::Modulators,
            _ => return None,
        })
    }
    /// Contexts whose keys work now, strongest first. The last is `Global`.
    pub fn layers(&self) -> Vec<Context> {
        if self.overlay() {
            return vec![Context::List, Context::Global];
        }
        if self.commenting() {
            return vec![Context::Comment, Context::Global];
        }
        if self.tinting() {
            return vec![Context::Mixing, Context::Global];
        }
        // Whichever of the help and the browser was given the keys last has
        // them. The help lies on top, so its own focus counts first.
        let front = self.help_layer();
        let front = front.or_else(|| {
            let mine = self.browsing() && !self.entering();
            mine.then_some(Context::Browser)
        });
        if let Some(front) = front {
            // Nothing behind the window of the browser can be reached.
            return match self.browser_over() && !self.entering() {
                true => vec![front],
                false => vec![front, Context::Global],
            };
        }
        if self.patch_typing() {
            return vec![Context::Modules, Context::Global];
        }
        if self.entering() {
            return vec![Context::Text, Context::Global];
        }
        if self.choosing() {
            return vec![Context::Chooser, Context::Global];
        }
        if self.starting() {
            return vec![Context::Start, Context::Global];
        }
        if self.stocking() {
            return vec![Context::Stock, Context::Global];
        }
        self.layers_below()
    }
    /// The same without the palette and text fields.
    pub(super) fn layers_below(&self) -> Vec<Context> {
        match self.pins_focused() {
            true => vec![Context::Pins, Context::Global],
            false => self.layers_behind(),
        }
    }
    /// The same if the bar of pinned commands had not got the keys. Its buttons
    /// are about whatever had them before.
    pub(super) fn layers_behind(&self) -> Vec<Context> {
        if self.drawing() {
            return vec![Context::Board, Context::Global];
        }
        if self.milling() {
            return vec![Context::Bench, Context::Global];
        }
        if self.lanes_ready() && !self.inspector.focus {
            // Everything else in the arrangement stays in reach.
            return vec![Context::Takes, Context::Arrange, Context::Global];
        }
        if self.events_focused() && !self.inspector.focus {
            return vec![Context::Events, Context::Arrange, Context::Global];
        }
        if self.blocks_ready() && !self.inspector.focus {
            let below = [Context::Strands, self.strand_ground(), Context::Global];
            return [&[Context::Blocks][..], &below].concat();
        }
        if self.strands_ready() && !self.inspector.focus {
            return vec![Context::Strands, self.strand_ground(), Context::Global];
        }
        let own = match self.tab {
            _ if self.inspector.focus => Some(Context::Inspector),
            _ if self.arrange.focus => Some(Context::Arrange),
            _ if self.mixer_ready() => Some(Context::Mixer),
            _ if self.start_shown() => Some(Context::Start),
            _ if self.stock_shown() => Some(Context::Stock),
            _ if self.tree_ready() => Some(Context::Tree),
            _ if self.rows_ready() => Some(Context::Rows),
            Page::Notes if self.roll_ready() => Some(Context::Notes),
            Page::Notes if self.events_shown() => Some(Context::Events),
            Page::Notes if self.wave_ready() => Some(Context::Audio),
            _ if self.grid_ready() => Some(Context::Launcher),
            _ if self.curve_ready() => Some(Context::Curve),
            _ if self.device_ready_for_keys() => Some(Context::Device),
            _ if self.more_shown().is_some() => match self.more_shown() {
                Some(InstrumentPage::Map) => Some(Context::ZoneMap),
                _ => Some(Context::Sample),
            },
            Page::Devices => Some(Context::Devices),
            Page::Tools(modulation::PAGE) if self.sway_strip() => Some(Context::Drawn),
            _ if self.patch_ready() => Some(Context::Canvas),
            _ => None,
        };
        // The note tools and step input go before the notes while they have the
        // keys. At other times they can only be run by name.
        let (before, after) = self.tool_layers(own);
        let sheet = self.sheet().map(Context::Sheet);
        // While the arrangement or the inspector has the keys, theirs go first.
        let away = self.arrange.focus || self.inspector.focus;
        // A histogram has a few keys of its own, before those of all rows.
        let drawn = self.spread_ready().then_some(Context::Spread);
        let before: Vec<_> = drawn.into_iter().chain(before).collect();
        let assigning = (self.sway.assign && !away).then_some(Context::Assigning);
        let row = self.sway_strip().then_some(Context::Modulators);
        let mine = assigning.filter(|_| row.is_some()).into_iter();
        let shape = (self.stretch_focus() && !away).then_some(Context::Stretch);
        // So do the curves of notes and events.
        let (first, then) = match self.carried_shown() {
            true if self.carried_focused() => (Some(Context::Carried), None),
            shown => (None, shown.then_some(Context::Carried)),
        };
        // And so do the takes of a slot, before the grid that they lie under.
        let takes = own == Some(Context::Launcher) && self.slot_lanes_ready();
        let mine = mine.chain(takes.then_some(Context::Takes));
        let mine = mine.chain(shape).chain(first).chain(before);
        let mine = mine.chain(own).chain(after).chain(then);
        mine.chain(sheet)
            .chain(row)
            .chain([Context::Global])
            .collect()
    }
    /// Contexts of the note tools whose keys work, and those that wait.
    fn tool_layers(&self, own: Option<Context>) -> (Vec<Context>, Vec<Context>) {
        let t = &self.midi.roll.tools;
        let all = [
            (Context::NoteSteps, t.steps.on),
            (Context::NoteTools, t.open && t.focus),
        ];
        let notes = own == Some(Context::Notes);
        let all = all.into_iter().filter(|_| notes);
        let (before, after): (Vec<_>, Vec<_>) = all.partition(|c| c.1);
        let names = |l: Vec<(Context, bool)>| l.into_iter().map(|c| c.0).collect();
        (names(before), names(after))
    }
    /// Text input belongs to a field while this is true.
    pub fn typing(&self) -> bool {
        match &self.desk.editor {
            _ if self.desk.choices.is_some() => true,
            _ if self.desk.palette.is_some() => true,
            _ if self.desk.dialog.is_some() => true,
            Some(e) => e.typing(),
            None if self.help_layer().is_some() => self.help_typing(),
            None => {
                self.commenting()
                    || self.entering()
                    || self.patch_typing()
                    || self.choosing()
                    || self.browsing()
                    || self.starting()
                    || self.stocking()
            }
        }
    }
    pub fn type_text(&mut self, text: &str) -> Result<()> {
        if self.overlay() {
            self.overlay_text(text);
            return Ok(());
        }
        if self.commenting() {
            self.comment_type(text);
            return Ok(());
        }
        if self.entering() {
            return self.entry_type(text);
        }
        if self.help_layer().is_some() {
            self.help_type(text);
            return Ok(());
        }
        if self.browsing() {
            return self.browser_type(text);
        }
        if self.choosing() && !self.patch_typing() {
            return self.choose_text(text);
        }
        if self.starting() {
            self.start_type(text);
            return Ok(());
        }
        if self.stocking() {
            self.stock_type(text);
            return Ok(());
        }
        if self.patch_typing() {
            self.patch_text(text);
        }
        Ok(())
    }
    /// The action a key runs on the page now on show.
    pub(super) fn resolve(&self, chord: Chord) -> Option<usize> {
        let (map, mut layers) = (&self.desk.map, self.layers());
        // What stands behind the notes has no keys now.
        let behind = |l: &Context| matches!(l, Context::Notes | Context::Events);
        if let Some(at) = layers.iter().position(behind) {
            let waits = |l: &Context| {
                matches!(l, Context::NoteTools | Context::NoteSteps | Context::Carried)
            };
            let rest = layers.split_off(at);
            layers.extend(rest.into_iter().filter(|l| !waits(l)));
        }
        if layers.last() != Some(&Context::Global) {
            // Over the window of the browser, the help is still there.
            return map.find(&layers, chord).or_else(|| {
                let i = map.find(&[Context::Global], chord);
                i.filter(|i| HELP.contains(&&*registry().list[*i].id))
            });
        }
        if matches!(layers[0], Context::Board | Context::Bench | Context::Mixing) {
            // Nothing behind the window changes by a key that is meant for it.
            return map.find(&layers[..1], chord).or_else(|| {
                let i = map.find(&layers[1..], chord);
                i.filter(|i| drawn::through(&registry().list[*i]))
            });
        }
        if !layers[0].fixed() {
            return map.find(&layers, chord);
        }
        // Fields and lists come first, and let only a few actions through.
        map.find(&layers[..1], chord).or_else(|| {
            let i = map.find(&layers[1..], chord);
            let i = i.filter(|i| registry().list[*i].typing || layers[0].passes(chord));
            // The start page covers the project, so nothing there is edited.
            let covers = matches!(layers[0], Context::Start | Context::Stock);
            i.filter(|i| !covers || !EDITS.contains(&registry().list[*i].category))
        })
    }
    /// One key press, from any page.
    pub fn key(&mut self, chord: Chord, repeat: bool) -> Result<()> {
        if self.capture(chord, repeat) {
            return Ok(());
        }
        if let Some(done) = self.ring_key(chord.key) {
            return done;
        }
        // Whatever key holds the gesture is still down.
        let escape = chord.key == sdl2::keyboard::Keycode::Escape;
        if escape && (self.tool_cancel() || self.pull_cancel() || self.strips_dismiss()) {
            return Ok(());
        }
        let found = self.resolve(chord);
        // The key that asks for help may still mean what the pointer is on.
        if !chord.bare() && found != Some(index("help.focus")) {
            self.help_keyed();
        }
        let Some(i) = found else {
            return Ok(());
        };
        let c = &registry().list[i];
        self.spread_yields(c.context)?;
        // Playing does not take the keys from the bar, other commands do.
        if c.context == Context::Global && c.category != "Transport" {
            self.desk.pins.focus = None;
        }
        let own = matches!(
            c.run,
            Run::Note(_)
                | Run::Grid(_)
                | Run::Curve(_)
                | Run::Wave(_)
                | Run::Event(_)
                | Run::Carried(_)
                | Run::Patch(_)
                | Run::Arrange(_)
                | Run::Mixer(_)
        );
        if repeat && !c.repeats && !own {
            return Ok(());
        }
        if tools::lent::lends(c) {
            let by = tools::lent::By::Key(chord.key);
            return self.tool_borrow(by, |a| match c.run {
                Run::Note(k) => a.roll_key(k, repeat),
                _ => a.perform(i),
            });
        }
        if !repeat && asks(c, Some(chord)) {
            self.desk.asking = named(c).then_some(i);
            let done = self.by_hand(choices::Hand::Keys, |a| match c.run {
                // The list itself stays open until it is known what is taken.
                Run::List(_) | Run::Text(_) => a.key_run(i, chord, false),
                _ => a.by_choice(move |a| a.key_run(i, chord, false)),
            });
            self.desk.asking = None;
            return done;
        }
        self.key_run(i, chord, repeat)
    }
    fn key_run(&mut self, i: usize, chord: Chord, repeat: bool) -> Result<()> {
        let c = &registry().list[i];
        match c.run {
            Run::Note(k) => self.roll_key(k, repeat),
            Run::Curve(k) => self.curve_key(k, repeat),
            Run::Wave(k) => self.wave_key(k, repeat),
            Run::Event(k) => self.events_key(k, repeat),
            Run::Carried(k) => self.carried_key(k, repeat),
            Run::Patch(k) => self.patch_key(k, repeat),
            Run::Grid(k) => {
                if let (Clips::Enter(_), false) = (k, repeat) {
                    self.desk.held = Some(chord.key);
                }
                self.grid_key(k, repeat)
            }
            Run::Text(t) if self.entering() => self.entry_key(t),
            Run::List(step) => self.overlay_step(step),
            _ => {
                let done = self.perform(i);
                if c.id.starts_with("tool.use") {
                    self.tool_sounds(chord.key);
                }
                done
            }
        }
    }
    /// A key was let go, whatever it had done.
    pub fn key_up(&mut self, key: Option<sdl2::keyboard::Keycode>) -> Result<()> {
        if let Some(key) = key {
            self.tool_let_go(tools::lent::By::Key(key), None);
        }
        let notes = self.wave_key_up().and(self.roll_key_up());
        let notes = self.events_key_up().and(notes);
        let notes = self.carried_key_up().and(notes);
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
    /// Run it for a button or a row that was chosen by hand. What works a
    /// control shows the list of it then, and what goes one on still does.
    pub(super) fn command_by_hand(&mut self, i: usize) -> Result<()> {
        let c = &registry().list[i];
        match asks(c, None) {
            true => {
                self.desk.asking = named(c).then_some(i);
                let done = self.by_choice(move |a| a.perform(i));
                self.desk.asking = None;
                done
            }
            false => choices::by_steps(|| self.perform(i)),
        }
    }
    /// Run one action as a single complete gesture.
    pub fn perform(&mut self, i: usize) -> Result<()> {
        let done = self.perform_now(i);
        self.strand_say_left();
        done
    }
    fn perform_now(&mut self, i: usize) -> Result<()> {
        self.spread_yields(registry().list[i].context)?;
        match registry().list[i].run {
            Run::Do(a) => self.action(a),
            Run::Note(k) => self.roll_command(k),
            Run::Curve(k) => {
                // From the palette, over a parameter list that is still open.
                self.envelope.finder = None;
                self.curve_key(k, false)
            }
            Run::Wave(k) => self.wave_command(k),
            Run::Event(k) => self.events_command(k),
            Run::Carried(k) => self.carried_command(k),
            Run::Device(k) => self.device_key(k),
            Run::Patch(k) => self.patch_key(k, false),
            Run::Arrange(k) => self.arrange_do(k),
            Run::Mixer(k) => self.mixer_do(k),
            Run::Grid(k) => self.grid_command(k),
            Run::Knob(knob, d) => self.grid_knob(knob, d),
            Run::Call(f) => f(self),
            Run::Mover(kind) => self.sway_new(kind),
            Run::Control(sheet, group, label, d) => {
                // Its pages are turned on the way, which asks for nothing.
                let k = choices::by_steps(|| self.show_control(sheet, group, label))?;
                self.adjust(k, d)
            }
            Run::Write(k) => self.comment_key(k),
            Run::Board(k) => self.curves_key(k),
            Run::Bench(k) => self.tables_key(k),
            Run::Tint(k) => self.color_key(k),
            Run::Help(k) => self.help_key(k),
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
            Run::Event(k) => self.events_refusal(k),
            Run::Carried(k) => self.carried_refusal(k),
            Run::Device(k) => self.device_refusal(k),
            Run::Patch(k) => self.patch_refusal(k),
            Run::Arrange(k) => self.arrange_refusal(k),
            Run::Mixer(k) => self.mixer_refusal(k),
            Run::Note(k) => self.refusal_note(k),
            Run::Grid(Clips::Help | Clips::Escape) => None,
            Run::Grid(_) | Run::Knob(..) if self.capturing() => Some(TAKING),
            Run::Grid(k) => self.grid_refusal(k),
            Run::Knob(k, _) => self.knob_refusal(k),
            Run::Board(k) => self.curves_block(k),
            Run::Bench(k) => self.tables_block(k),
            Run::Control(sheet, group, label, _) => self.missing(sheet, group, label),
            _ => None,
        };
        kind.or_else(|| c.when.and_then(|why| why(self)))
    }
    pub(super) fn refusal(&self, a: Action) -> Option<&'static str> {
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
            Undo => self.live_can_restore(self.undo.last().as_ref()),
            Redo => self.live_can_restore(self.redo.last().as_ref()),
            _ => false,
        };
        let tempo = matches!(a, Action::Tempo(_)) && self.tempo_bound().is_none();
        if self.live.running && !live && !back && !tempo {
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
            New | Export | Record if self.busy() => Some(BUSY),
            // Pressed while the project is written, it saves right after.
            Save if self.filing() && !self.writes() => Some(BUSY),
            Split if self.grouped() => self.split_refusal(),
            Duplicate if self.grouped() => None,
            Delete if self.grouped() => None,
            Split => match clip {
                Some((_, c)) if c.start < self.cursor && self.cursor < c.end() => None,
                _ => Some("Move the playhead inside the selected clip"),
            },
            Duplicate | Delete if clip.is_none_or(|(_, c)| c.is_blank()) => {
                Some("Select a clip first")
            }
            Activate(_) if !matches!(self.tab, Page::Tools(_)) || self.panel.focus.is_none() => {
                Some("Move the focus to a control first")
            }
            _ => None,
        }
    }
    /// The selected track has no instrument with pages of its own.
    pub fn unplayed(&self) -> Option<&'static str> {
        let t = self.now.session.tracks.get(self.now.track);
        let own = self.lane().filter(|l| l.rigged().is_none());
        let patch = own.and_then(|l| l.sequence.as_ref()?.patch.as_ref());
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
                    let patch = self.lane()?.sequence.as_ref()?.patch.as_ref()?;
                    if !controls::plays(patch.kind, group, label) {
                        return Some("The instrument of this track has no such control");
                    }
                    if patch.kind == audio::instruments::Kind::Parts {
                        let id = controls::setting(patch.kind, group, label)?;
                        return (!audio::instruments::shows(patch, &id))
                            .then_some("The chosen type has no such setting");
                    }
                    let knob = group == "Sound" && !matches!(label, "Tune" | "Decay");
                    let pad = self.midi.inst.pad;
                    (knob && !patch.pad_knobs(pad).contains(&label))
                        .then_some("The chosen pad has no such control")
                })
            }
            (Sheet::NoteFx, ..) => return self.notefx_missing(group, label),
            (Sheet::Hosted, ..) => return self.hosted_missing(group, label),
            (Sheet::Container, ..) => return self.container_missing(group, label),
            (Sheet::Stretch, "Sound", "Fill gaps" | "Formants") => {
                use crate::session::stretch::Mode;
                let slices = |c: &session::Clip| {
                    let warp = c.stretch();
                    warp.is_some_and(|w| matches!(w.style().mode, Mode::Slice | Mode::Hits))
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
            (Sheet::Wires, ..) => return self.set_missing(group, label),
            (Sheet::Exchange, "Results", _) => {
                let none = self.exchange.last.is_none();
                return none.then_some("Nothing was imported or exported yet");
            }
            (Sheet::Modulators, ..) => return self.sway_missing(group, label),
            (Sheet::Takes, "Track", "Channel" | "Heard") => {
                let t = self.now.session.tracks.get(self.now.track)?;
                let notes = t.lane.records(session::mixed::Kind::Notes);
                let none = label == "Channel" && !notes;
                return none.then_some("This track records audio. Choose notes under Kind");
            }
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
    pub(super) fn refusal_note(&self, k: Note) -> Option<&'static str> {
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
            Note::Desk(act, way) => self.desk_refusal(act, way),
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
        self.reveal_row(session::folders::Row::Track(i));
        Ok(())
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
    pub(super) fn step_clip(&mut self, d: i32) -> Result<()> {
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
        match sheet {
            Sheet::Files => self.action(Browse)?,
            Sheet::Master => self.open_mastering()?,
            Sheet::Exchange => self.open_exchange()?,
            Sheet::Engine => self.open_engine()?,
            Sheet::Wires => self.open_audio()?,
            Sheet::NoteFx => self.open_note_effects()?,
            Sheet::Instrument => self.open_instrument()?,
            Sheet::Container => self.open_container()?,
            Sheet::Ports => self.open_control(control::pages::Kind::Ports)?,
            Sheet::Mappings => self.open_control(control::pages::Kind::Mappings)?,
            Sheet::Remotes => self.open_control(control::pages::Kind::Remote)?,
            Sheet::TrackMidi => self.open_control(control::pages::Kind::Track)?,
            Sheet::Controllers => self.open_control(control::pages::Kind::Controllers)?,
            Sheet::Network => self.open_control(control::pages::Kind::Network)?,
            Sheet::Buses => self.open_routing()?,
            Sheet::Hosted => self.open_plugins()?,
            Sheet::Project => self.open_project_page()?,
            Sheet::Settings => self.open_settings()?,
            Sheet::Display => self.open_display()?,
            Sheet::Touch => self.open_touch()?,
            Sheet::Cue => self.open_cue()?,
            Sheet::Outgoing => self.open_outgoing()?,
            Sheet::Sync => self.open_sync()?,
            Sheet::SyncMidi => self.open_sync_midi()?,
            Sheet::Recording => self.open_recording()?,
            Sheet::Bounce => self.open_bounce()?,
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
        if sheet == Sheet::Exchange {
            self.exchange.results = group == "Results";
            self.refresh_tools(self.desk.height);
        }
        let page = |a: &Self| {
            let first = a.panel.tools.first();
            first.filter(|t| t.label == "Page").map(|t| t.value.clone())
        };
        let from = page(self);
        // Or what stands for it where there is nothing yet.
        let id = controls::find(sheet, group, label).map(|c| c.id());
        let stands = |c: &controls::Control| c.sheet == sheet && id.as_deref() == c.alias();
        let other = id.as_ref().and_then(|_| controls::all().find(stands));
        let k = loop {
            let other = || other.and_then(|c| self.control(sheet, c.group, c.label));
            if let Some(k) = self.control(sheet, group, label).or_else(other) {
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
        self.status = format!("{} • {}   Enter uses it   Shift+Enter −", t.label, t.value);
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
            let card = match *id {
                // Beside the keys that move the focus. The card of the help is full.
                "help.speak" => "Transport",
                "pins.show" => "Help",
                "view.mix" | "view.edit" => "Pages",
                "help.write-keys" | "help.notes" | "help.launcher" | "help.audio" => "Key lists",
                "help.automation" | "help.patch" => "Key lists",
                _ => quick_card(c.category),
            };
            tool(card, &name, self.key_text(id), on)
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
        "Projects" => "Files",
        "Edit" | "View" => "Edit and view",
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
pub(super) fn action_at(a: Action) -> Option<usize> {
    action_of(a)
}
pub(super) fn action_of(a: Action) -> Option<usize> {
    use launch::Part as Spot;
    let clips = match a {
        Grid(Spot::Arm(_)) => Some(Clips::Arm),
        Grid(Spot::Stop(_)) => Some(Clips::Stop(false)),
        Grid(Spot::GroupStop(_)) => Some(Clips::Stop(false)),
        Grid(Spot::GroupBack(_)) => Some(Clips::Back(false)),
        Grid(Spot::RailStop(_)) => Some(Clips::Stop(false)),
        Grid(Spot::RailBack(_)) => Some(Clips::Back(false)),
        Grid(Spot::GroupFold(_)) => return registry().find("track.fold"),
        Grid(Spot::StopAll) => Some(Clips::Stop(true)),
        Grid(Spot::Back(_)) => Some(Clips::Back(false)),
        Grid(Spot::BackAll) => Some(Clips::Back(true)),
        Grid(Spot::AddScene) => Some(Clips::Insert(true)),
        Grid(Spot::Help) => Some(Clips::Help),
        _ => None,
    };
    if let Action::Sway(part) = a {
        return modulation::action_of(part).and_then(|id| registry().find(id));
    }
    if let Action::Library(part) = a {
        return part.command().and_then(|id| registry().find(id));
    }
    if let Action::Start(part) = a {
        return part.command().and_then(|id| registry().find(id));
    }
    if let Action::Stock(part) = a {
        return part.command().and_then(|id| registry().find(id));
    }
    if let Action::Nest(nest::Part::Do(b)) = a {
        return registry().find(b.command());
    }
    use mixer::Part as M;
    let strip = match a {
        Strip(M::Mute(_)) => Some(Desk_::Mute),
        Strip(M::Solo(_)) => Some(Desk_::Solo),
        Strip(M::Arm(_)) => Some(Desk_::Arm),
        Strip(M::Cue(_)) => Some(Desk_::Cue),
        Strip(M::Side(_)) => Some(Desk_::Side(1)),
        Strip(M::Fold(_)) => Some(Desk_::Fold),
        Strip(M::AddSend(_)) => Some(Desk_::AddSend),
        Strip(M::More(..)) => Some(Desk_::Spot(1)),
        Strip(M::Insert(..)) => Some(Desk_::Open),
        Strip(M::Power(..)) => Some(Desk_::Bypass),
        _ => None,
    };
    let named = match a {
        Strip(M::Stems) => Some("view.stems"),
        Strip(part @ (M::Auto(..) | M::View(_))) => beside::of(part),
        Action::Window(windows::Part::Panel) => Some("window.panels"),
        Action::Project(projects::Part::New) => Some("file.new"),
        Action::Project(projects::Part::Close(_)) => Some("project.close"),
        Action::Project(projects::Part::Recent) => Some("project.recent"),
        Action::Piano(piano::Part::Letters) => Some("keys.piano"),
        Action::Piano(piano::Part::Latch) => Some("keys.latch"),
        Action::Piano(piano::Part::Close) => Some("keys.panel"),
        Action::Inspect(inspector::Part::Fold) => Some("view.inspector"),
        Action::Arrange(arrange::Part::Fold(_)) => Some("track.fold"),
        _ => None,
    };
    if named.is_some() {
        return named.and_then(|id| registry().find(id));
    }
    // Controls of the automation page and the clip editor turn both ways. The
    // table of controls names the action that a left click gives.
    let turned = controls::action_of(a);
    if turned.is_some() {
        return turned.and_then(|id| registry().find(id));
    }
    let same = |c: &Command| match c.run {
        Run::Do(b) => a == b,
        Run::Wave(k) => a == Wave(clip::Part::Do(k)),
        Run::Event(k) => a == Action::Event(events::Part::Do(k)),
        Run::Carried(k) => a == Action::Carried(carried::Part::Do(k)),
        Run::Patch(k) => a == Action::Patch(patch::Part::Do(k)),
        Run::Mixer(k) => strip == Some(k),
        Run::Note(k) => a == Roll(Part::Do(k)),
        Run::Grid(k) => clips == Some(k),
        _ => false,
    };
    match a {
        Action::Command(i) | Action::Step(i) => Some(i as usize),
        Action::Pins(pins::Part::Button(i)) => Some(i as usize),
        Action::Pins(pins::Part::Add) => registry().find("pins.add"),
        Action::Pins(_) => None,
        Action::Hand(super::tools::Part::Pick(_, tool)) => registry().find(tool.command()),
        Action::Hand(super::tools::Part::Layer(_, s)) => registry().find(s.command()),
        Action::Hand(super::tools::Part::Back) => registry().find("view.zoom-back"),
        Action::Hand(super::tools::Part::Strip) => None,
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
        Knob::Again => return registry().find("launcher.again"),
        Knob::Mark => return registry().find("launcher.mark"),
        Knob::Automate | Knob::Curves => return registry().find("launcher.automation"),
        Knob::Alone => return registry().find("launcher.alone"),
        Knob::Pattern => return registry().find("launcher.pattern"),
        Knob::Equal => return registry().find("launcher.same"),
        Knob::Mix => return registry().find("color.edit"),
        Knob::Comp => return registry().find("launcher.takes"),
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

#[path = "command_cue.rs"]
mod ahead;
#[path = "command_tables.rs"]
mod tabled;
#[path = "command_curves.rs"]
mod drawn;
#[path = "outgoing/keys.rs"]
mod leaving;
#[path = "nest/keys.rs"]
mod nested;
#[path = "commands/blocks.rs"]
mod blocks;
#[path = "clips/keys.rs"]
mod contents;
#[path = "carried/keys.rs"]
mod curves;
#[path = "tools/keys.rs"]
mod hands;
#[path = "events/keys.rs"]
mod inside;
#[path = "touch/keys.rs"]
mod glass;
#[path = "strips/keys.rs"]
mod beside;
#[path = "commands/lanes.rs"]
mod lanes;
#[path = "commands/rows.rs"]
mod rows;
#[path = "commands/spread.rs"]
mod spread;
#[path = "command_sync.rs"]
mod sync;
#[path = "start/keys.rs"]
mod start;
#[path = "templates/keys.rs"]
mod templates;
#[path = "newtracks/keys.rs"]
mod newtracks;
#[cfg(test)]
#[path = "command_tests.rs"]
pub(super) mod tests;
