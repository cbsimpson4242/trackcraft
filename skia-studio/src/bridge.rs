// SPDX-License-Identifier: GPL-3.0-or-later
use crate::{
    session::{interchange::Fate, Session},
    studio::{
        arrange, browser, carried, clip,
        commands::Desk,
        controls::Sheet,
        curves, device, envelope, events, help, inspector, launch, layout, mixer, modulation, nest,
        pace, patch, piano, pins, projects,
        roll::{self, Part},
        rows, sampler, start, tables, templates, tools, touch, windows,
    },
};
use std::borrow::Cow;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Devices,
    Mixer,
    Notes,
    Tools(usize),
}
/// Parts of the command palette and the shortcuts page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    /// Outside the panel, and the panel where nothing else is.
    Backdrop,
    Panel,
    Field,
    /// Counted from the first row in view.
    Row(u16),
    /// Whether the command of a row is on the bar of pinned ones.
    Pin(u16),
    Category(u16),
    /// The column of the categories, between their rows.
    Shelf,
    Button(u8),
    Choice(u8),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Any registered action, by its position in the registry.
    Command(u16),
    Overlay(Spot),
    Help(help::Part),       // the panel, the manual and the tour
    Grid(launch::Part),     // clip launcher
    Device(device::Part),   // sound devices
    Patch(patch::Part),     // patch canvas
    Sway(modulation::Part), // modulators
    Nest(nest::Part),       // the list of all devices, and layers of containers
    Curve,
    /// The automation page around the graph.
    Auto(envelope::Part),
    /// The strips of tools and of snapping.
    Hand(tools::Part),
    /// The arrangement around its clips, the panel at the left, the mixer, and
    /// the row of open projects.
    Arrange(arrange::Part),
    Inspect(inspector::Part),
    Strip(mixer::Part),
    Project(projects::Part),
    Pins(pins::Part), // the bar with pinned commands
    Start(start::Part), // the page with all projects
    Stock(templates::Part), // the page with all templates
    Piano(piano::Part),
    /// The window for drawn curves.
    Curves(curves::Part),
    /// The window for wavetables.
    Tables(tables::Part),
    /// What is only there for fingers.
    Touch(touch::Part),
    Tempo(pace::Part),
    /// What is around the panels where a program has several windows.
    Window(windows::Part),
    Tool(usize),
    /// A pad or zone on an instrument page.
    Cell(usize),
    Sampler(sampler::Part), // pictures of the sampler and the pad mixer
    Rows(rows::Part),       // steps of a generator
    Record,
    Resize,
    New,
    Browse,
    /// The browser, as a panel or a window.
    Library(browser::Part),
    Focus(i32),
    Activate(i32),
    Play,
    Stop,
    Loop,
    Save,
    Export,
    Undo,
    Redo,
    Snap,
    ZoomIn,
    ZoomOut,
    Fit,
    Split,
    Duplicate,
    Delete,
    Tab(Tab),
    Select(usize),
    Mute(usize),
    Solo(usize),
    Volume(usize),
    Pan(usize),
    Master,
    ToggleFx(usize),
    Amount(usize),
    Feedback(usize),
    Mix(usize), // all 4 by device index on selected track
    Seek,
    Clip(usize, usize),
    Left(usize, usize),
    Right(usize, usize), // track, clip
    Roll(Part),          // piano roll
    Wave(clip::Part),    // audio clip editor
    Event(events::Part), // events inside a clip
    Carried(carried::Part), // curves that notes and events carry
    FadeIn(usize, usize),
    FadeOut(usize, usize), // handles on a clip
    ScrollUp,
    ScrollDown,
    Previous,
    Next, // first track up/down, scroll time left/right
}
#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub action: Action,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
pub struct Tool {
    pub group: &'static str,
    /// The page's own word for it in English, by which the program knows it, or
    /// a name that somebody gave.
    pub label: Cow<'static, str>,
    /// As it is shown.
    pub value: String,
    pub active: bool,
    /// Drawn as a bar along the control, from 0 to 1.
    pub level: f32,
}
pub struct View<'a> {
    /// For what is worked out only where it is drawn.
    pub studio: &'a crate::studio::Studio,
    pub desk: &'a Desk,
    pub arrange: &'a arrange::Arrange,
    pub inspector: &'a inspector::Inspector,
    pub mixer: &'a mixer::Mixer,
    pub layout: &'a layout::Layout,
    pub look: crate::theme::Look,
    pub piano: &'a piano::Piano,
    pub settings: &'a crate::studio::settings::Settings,
    /// Audio devices in use, output and input. None is the default one.
    pub devices: [Option<&'a str>; 2],
    /// The rate of the device, where that is another than that of the project.
    pub converted: Option<u32>,
    pub tabs: Vec<projects::Label>,
    pub sheet: Option<Sheet>,
    pub live: &'a launch::Live,
    pub auto: &'a envelope::Page,
    pub tempo: &'a pace::Lane,
    pub device: &'a device::Viewer,
    pub patch: &'a patch::Canvas,
    pub roll: &'a roll::Roll,
    pub wave: &'a clip::Wave,
    pub instrument: Option<crate::studio::Shown<'a>>,
    /// How hard the engine works, while something plays.
    pub load: Option<crate::audio::load::Reading>,
    /// The note effect on the F4 page.
    pub note: Option<crate::studio::NoteDevice<'a>>,
    pub recording: bool,
    pub input_peak: f32,
    pub dock_height: f32,
    pub pages: &'a [&'a str],
    pub tools: &'a [Tool],
    /// What an import or export said, in place of a page's empty space.
    pub results: Option<(&'a str, &'a [(Fate, String)])>,
    pub focus: Option<usize>,
    pub session: &'a Session,
    pub title: &'a str,
    pub status: &'a str,
    pub selected: usize,
    pub clip: usize,
    pub tab: Tab,
    pub playing: bool,
    pub looping: bool,
    pub snap: bool,
    pub dirty: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    pub cursor: u64,
    pub start: u64,
    pub span: u64,    // timeline frames, absolute playhead, viewport start & length
    pub first: usize, // top visible track
    pub peaks: &'a [f32],
    pub master_peak: f32, // linear, pre-smoothed
    pub hover: Option<Action>,
    pub active: Option<Action>,
}
