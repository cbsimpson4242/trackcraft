// SPDX-License-Identifier: GPL-3.0-or-later
//! Several windows on one program. A window holds one to three panes, one below
//! the other, and a pane shows the arrangement, the mixer, a page, or the
//! arrangement with a page below it.
//!
//! `Studio` always has the view of one pane, the seat: its page, its sizes, its
//! focus and what was drawn there. The views of the other panes wait in
//! `State` and change places with it when they are drawn or used. So nothing
//! that draws a panel or answers to it knows how many windows there are.
//!
//! The help is for each window by itself. The browser is there once, beside the
//! arrangement or the mixer of one pane, or over one window.
use super::{
    displays::{Mode, Place, Screen},
    wires::Face,
    *,
};
use crate::{
    paint::{Draw, Fonts},
    session::folders::Row,
    workspace::{self, FOOT, PIANO, TOP},
};
use std::mem::{replace, swap, take};

/// Main window and two more.
pub const MOST: usize = 3;
/// Panes of one window.
pub const PANES: usize = 3;
/// The page of a pane that has no room for one.
pub const NOWHERE: Tab = Tab::Tools(usize::MAX);
/// Between the panes, and a pane that is folded into its name.
pub const GAP: f32 = 6.;
pub const BAR: f32 = 30.;
/// What a finger needs.
pub const TOUCH: f32 = 44.;
/// The bars of the touch layout: transport above, keys and pages below.
pub const DECK: f32 = 52.;
/// Lists are drawn this much larger there, so that a finger finds their rows.
pub const LISTS: f32 = 1.32;

/// Parts of a window around its panels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The button on a panel that says where else it can go.
    Panel,
    /// The name of a folded pane.
    Pane(u8),
    /// Between a pane and the one above it.
    Divider(u8),
    /// Buttons of the touch layout.
    Key(u8),
    Latch(u8),
    Page(u8),
}
pub fn describe(part: Part) -> &'static str {
    match part {
        Part::Panel => {
            "Move this panel to another window, bring it back, or choose a display profile"
        }
        Part::Pane(_) => "Unfold this panel",
        Part::Divider(_) => "Drag to share the height between these panels",
        Part::Key(_) => "Press this key",
        Part::Latch(0) => "The next touch works like a right click",
        Part::Latch(_) => "Hold this key for the next touch or key",
        Part::Page(_) => "Show this page",
    }
}
/// Keys under a finger: label and chord.
pub const PADS: [(&str, &str); 11] = [
    ("Back", "Shift+Tab"),
    ("Next", "Tab"),
    ("Left", "Left"),
    ("Up", "Up"),
    ("Down", "Down"),
    ("Right", "Right"),
    ("Less", "Shift+Enter"),
    ("More", "Enter"),
    ("Delete", "Delete"),
    ("Keys to", "`"),
    ("Esc", "Esc"),
];
pub const LATCHES: [&str; 3] = ["Right-click", "Shift", "Ctrl"];

/// What a pane has room for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Show {
    /// The arrangement or the mixer, with a page below the arrangement.
    #[default]
    Both,
    /// Without a page.
    Upper,
    /// Only a page.
    Lower,
}

/// The page of a pane with everything that says what is open on it.
struct Page {
    tab: Tab,
    /// Open pages in place of the usual one, see `Studio::sheet`.
    open: [bool; 23],
    /// What the Bounce page is about, if not what is selected.
    bounced: bounce::Meant,
    note: Option<midi::notefx::Page>,
    /// The part of the audio page, and the page of its list.
    audio: (Face, usize),
    /// The step that is chosen there, a drag over them and the play heads.
    steps: rows::Rows,
    /// The page of the instrument, and the oscillator on that of wavetables.
    instrument: (usize, usize),
    control: Option<control::pages::Kind>,
    /// The script that is looked at, and how far its messages are scrolled.
    station: control::station_pages::Chosen,
    tools: Vec<crate::bridge::Tool>,
    focus: Option<usize>,
    browser: Option<Browser>,
    viewer: device::Viewer,
    sway: modulation::Rig,
    patch: patch::Sight,
    nest: nest::Sight,
    /// The side input and the list of listeners on show.
    sources: sources::Sight,
    grid: (usize, usize, Option<launch::Chosen>),
    /// The takes of a slot are on show below the grid, and their lanes.
    comp: (bool, takes::Lanes),
}
/// Places in `Page::open` that a window is named after.
const SETTINGS: usize = 6;
const AUDIO: usize = 10;
const CUE: usize = 12;
const BOUNCE: usize = 13;
const PLUGINS: usize = 9;
const SYNC: usize = 14;
const SYNC_MIDI: usize = 15;
const EVENTS: usize = 16;
const DISPLAY: usize = 17;
/// Not one of them: the layout says it, which each window has for itself.
const STEMS: usize = usize::MAX;
const START: usize = 18;
const TEMPLATES: usize = 19;
/// Not one either, as the page of a note effect says it.
const STEPS: usize = usize::MAX - 1;
/// The page with every way to stretch, beside the audio or the events of a clip.
const STRETCH: usize = 20;
/// Settings of fingers and pens.
const FINGERS: usize = 21;
/// What is dragged out as files.
const OUT: usize = 22;
/// Pages in place of a usual one that are worth a screen of their own, and are
/// kept with the windows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Inset {
    #[default]
    None,
    /// The audio page with the part of it that is on show.
    Audio(Face),
    Cue,
    /// What goes out to other programs.
    Out,
    Bounce,
    Sync,
    /// The part of the Sync page that is about MIDI ports.
    Clock,
    /// Which display system is in use, and every display and window.
    Display,
    Plugins,
    /// Clips of audio are shown as events in the editor.
    Events,
    /// The mixer with a strip for each stem type.
    Stems,
    /// All projects.
    Start,
    /// All templates.
    Templates,
    /// The steps of a note effect.
    Steps,
    /// The stretch modes, beside the audio of a clip or beside its events.
    Stretch,
    Stretches,
    /// Ports, mappings, controllers and the others of their kind.
    Control(control::pages::Kind),
    /// The window for drawn curves, and its list of pictures while that has the
    /// keys. They lie over any page, which stays the one that is kept. What a
    /// window remembers of them is a `Sketch`.
    Curve,
    Pictures,
    /// The window for wavetables, which lies over them in the same way.
    Table,
}
impl Inset {
    /// The page that it is shown in place of.
    pub fn tab(self) -> Option<Tab> {
        match self {
            Self::None | Self::Curve | Self::Pictures | Self::Table => None,
            Self::Audio(_)
            | Self::Cue
            | Self::Out
            | Self::Sync
            | Self::Clock
            | Self::Display
            | Self::Start
            | Self::Templates => Some(Tab::Tools(0)),
            Self::Plugins => Some(Tab::Tools(6)),
            Self::Events | Self::Stretch | Self::Stretches => Some(Tab::Notes),
            Self::Stems => Some(Tab::Mixer),
            Self::Bounce => Some(Tab::Tools(2)),
            Self::Control(_) | Self::Steps => Some(Tab::Tools(3)),
        }
    }
    pub fn name(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            // The first one has the name that all of them had.
            Self::Audio(face) => Some(match face {
                Face::Device => "Audio",
                Face::Set => "Audio several devices",
                Face::Monitors => "Audio monitors",
                Face::Connectors => "Audio connectors",
                Face::Hardware => "Audio hardware",
                Face::Check => "Audio system check",
                Face::Used => "Audio in use",
                Face::Missing => "Audio missing routes",
            }),
            Self::Cue => Some("Cue"),
            Self::Out => Some("Files out"),
            Self::Bounce => Some("Bounce"),
            Self::Sync => Some("Sync"),
            Self::Clock => Some("MIDI clock"),
            Self::Display => Some("Display system"),
            Self::Plugins => Some("Plug-ins"),
            Self::Events => Some("Events"),
            Self::Stems => Some("Stems"),
            Self::Start => Some("Start"),
            Self::Templates => Some("Templates"),
            Self::Steps => Some("Steps"),
            Self::Stretch => Some("Stretch modes"),
            Self::Stretches => Some("Stretch modes of events"),
            Self::Control(kind) => Some(kind.title()),
            Self::Curve => Some("Curve window"),
            Self::Pictures => Some("Pictures of curves"),
            Self::Table => Some("Wavetable window"),
        }
    }
    /// Those that take the place of a page.
    pub fn all() -> impl Iterator<Item = Self> {
        let control = control::pages::KINDS.map(Self::Control);
        let own = [
            Self::Cue,
            Self::Out,
            Self::Bounce,
            Self::Sync,
            Self::Clock,
            Self::Display,
            Self::Plugins,
            Self::Events,
            Self::Stems,
            Self::Start,
            Self::Templates,
            Self::Steps,
            Self::Stretch,
            Self::Stretches,
        ];
        let audio = Face::ALL.map(Self::Audio);
        audio.into_iter().chain(own).chain(control)
    }
    /// The one on show, by the flags of the pages that are open. Others may lie
    /// above it for a moment.
    fn of(
        tab: Tab,
        control: Option<control::pages::Kind>,
        face: Face,
        open: impl Fn(usize) -> bool,
    ) -> Self {
        match tab {
            Tab::Tools(3) if control.is_none() && open(STEPS) => Self::Steps,
            Tab::Tools(3) => control.map_or(Self::None, Self::Control),
            Tab::Tools(0) if open(START) => Self::Start,
            Tab::Tools(0) if open(TEMPLATES) => Self::Templates,
            Tab::Tools(0) if open(AUDIO) => Self::Audio(face),
            Tab::Tools(0) if open(DISPLAY) => Self::Display,
            Tab::Tools(0) if open(SETTINGS) || open(FINGERS) => Self::None,
            Tab::Tools(0) if open(CUE) => Self::Cue,
            Tab::Tools(0) if open(OUT) => Self::Out,
            Tab::Tools(0) if open(SYNC) && open(SYNC_MIDI) => Self::Clock,
            Tab::Tools(0) if open(SYNC) => Self::Sync,
            Tab::Tools(6) if open(PLUGINS) => Self::Plugins,
            Tab::Notes if open(STRETCH) && open(EVENTS) => Self::Stretches,
            Tab::Notes if open(STRETCH) => Self::Stretch,
            Tab::Notes if open(EVENTS) => Self::Events,
            Tab::Mixer if open(STEMS) => Self::Stems,
            Tab::Tools(2) if open(BOUNCE) => Self::Bounce,
            _ => Self::None,
        }
    }
    /// What lies over the pages of a window.
    fn above(board: Option<&curves::Board>) -> Self {
        match board {
            None => Self::None,
            Some(b) if b.listing => Self::Pictures,
            Some(_) => Self::Curve,
        }
    }
    /// The flags that open it.
    fn places(self) -> &'static [usize] {
        match self {
            Self::None
            | Self::Steps
            | Self::Control(_)
            | Self::Curve
            | Self::Pictures
            | Self::Table
            | Self::Stems => &[],
            Self::Audio(_) => &[AUDIO],
            Self::Cue => &[CUE],
            Self::Out => &[OUT],
            Self::Bounce => &[BOUNCE],
            Self::Sync => &[SYNC],
            Self::Clock => &[SYNC, SYNC_MIDI],
            Self::Display => &[DISPLAY],
            Self::Plugins => &[PLUGINS],
            Self::Events => &[EVENTS],
            Self::Start => &[START],
            Self::Templates => &[TEMPLATES],
            Self::Stretch => &[STRETCH],
            Self::Stretches => &[STRETCH, EVENTS],
        }
    }
}
impl Page {
    fn inset(&self, layout: &layout::Layout) -> Inset {
        Inset::of(self.tab, self.control, self.audio.0, |k| match k {
            STEMS => layout.stems,
            STEPS => self.note == Some(midi::notefx::Page::Pattern),
            k => self.open[k],
        })
    }
    /// Looked at and left again. The audio page and the cue are some to keep on
    /// a screen.
    fn passing(&self, layout: &layout::Layout) -> bool {
        matches!(self.tab, NOWHERE | Tab::Tools(0 | 7)) && self.inset(layout) == Inset::None
    }
}
impl Default for Page {
    fn default() -> Self {
        Self {
            tab: NOWHERE,
            open: [false; 23],
            bounced: None,
            note: None,
            audio: Default::default(),
            steps: Default::default(),
            instrument: (0, 0),
            control: None,
            station: Default::default(),
            tools: vec![],
            focus: None,
            browser: None,
            viewer: Default::default(),
            sway: Default::default(),
            patch: Default::default(),
            nest: Default::default(),
            sources: Default::default(),
            grid: (0, 0, None),
            comp: Default::default(),
        }
    }
}
/// The view of one pane.
pub(super) struct State {
    page: Page,
    layout: layout::Layout,
    /// Height of the lower panel: wanted, shown and at most.
    dock: [f32; 3],
    resize: Option<(f32, f32)>,
    focus: bool,
    /// The lanes below the rows, and whether they or events have the keys.
    lanes: strands::Sight,
    events: bool,
    rows: Vec<session::folders::Line>,
    heights: Vec<f32>,
    own: Vec<f32>,
    room: f32,
    zoom: f32,
    first: usize,
    inspector: inspector::Inspector,
    strips: (usize, usize),
    /// What its mixer looks at beside the strips.
    beside: strips::Own,
    height: f32,
    hits: Vec<Hit>,
    hover: Option<Action>,
    /// What the help points at.
    mark: Option<Action>,
    /// The browser is here, and has the keys.
    browser: Option<browser::Place>,
    browsed: bool,
}
impl Default for State {
    fn default() -> Self {
        Self {
            page: Default::default(),
            layout: Default::default(),
            dock: [0.; 3],
            resize: None,
            focus: false,
            lanes: Default::default(),
            events: false,
            rows: vec![],
            heights: vec![],
            own: vec![],
            room: 240.,
            zoom: 1.,
            first: 0,
            inspector: Default::default(),
            strips: (0, 0),
            beside: Default::default(),
            height: 0.,
            hits: vec![],
            hover: None,
            mark: None,
            browser: None,
            browsed: false,
        }
    }
}
impl State {
    /// The part of the audio page that is on show, with the page of its list.
    pub fn listens(&self) -> Option<(Face, usize)> {
        matches!(self.page.inset(&self.layout), Inset::Audio(_)).then_some(self.page.audio)
    }
    pub fn mixes(&self) -> bool {
        self.layout.mixing() || self.page.tab == Tab::Mixer
    }
    /// The page with the patch canvas is on show, and still finds its place.
    pub fn patch(&self) -> (bool, bool) {
        let on = self.page.tab == patch::PAGE;
        (on, on && self.page.patch.settles())
    }
    pub fn beside(&self) -> &strips::Own {
        &self.beside
    }
    pub fn viewer(&self) -> &device::Viewer {
        &self.page.viewer
    }
}

/// Where a pane is in its window, in logical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub y: f32,
    pub h: f32,
    /// There is only room for its name.
    pub folded: bool,
}
#[derive(Default)]
struct Pane {
    own: State,
    show: Show,
    /// Part of the height, against that of the others.
    share: f32,
    /// Lowest height, as of the last drawing.
    low: f32,
    rect: Rect,
    /// The page to go back to while none is on show.
    last: Option<Tab>,
    /// It showed the mixer when there was no page on show the last time.
    mixed: bool,
    /// Its latest page that is not one for a moment, like the settings.
    usual: Option<(Tab, Inset)>,
}
impl Pane {
    fn new(show: Show, kind: layout::Kind, tab: Tab) -> Self {
        let mut p = Self {
            show,
            share: 1.,
            ..Self::default()
        };
        p.own.layout.kind = kind;
        p.own.page.tab = tab;
        p.own.focus = show == Show::Upper && kind != layout::Kind::Mix;
        p
    }
    fn classic() -> Self {
        Self::new(Show::Both, layout::Kind::Arrange, Tab::Devices)
    }
    /// Lowest height that still holds all of it.
    fn least(&self) -> f32 {
        match self.show {
            Show::Lower => 210.,
            // Some rows, and a page with all of its knobs.
            Show::Both if !self.own.layout.mixing() => 464.,
            _ => 230.,
        }
    }
}

/// What belongs to a window and not to one of its panes.
#[derive(Default)]
struct Shell {
    palette: Option<palette::Palette>,
    choices: Option<choices::Choices>,
    editor: Option<palette::Editor>,
    entry: Option<entry::Entry>,
    /// A comment that is being written.
    comment: Option<comment::Writing>,
    /// A colour that is being chosen.
    mixing: Option<colors::Mixing>,
    /// The window for drawn curves.
    board: Option<curves::Board>,
    bench: Option<tables::Bench>,
    sketch: displays::Sketch,
    tools: displays::InHand,
    pins: pins::Bar,
    look: notelook::NoteLook,
    held: Option<sdl2::keyboard::Keycode>,
    piano: bool,
    scale: f32,
    help: Option<help::Panel>,
    manual: Option<help::Manual>,
    /// The browser lies over this window, or its form does.
    popup: bool,
    form: Option<browser::Form>,
}
pub(super) struct Window {
    pub id: u32,
    panes: Vec<Pane>,
    /// The pane with the keys.
    pane: usize,
    shell: Shell,
    /// What was drawn around and above the panes.
    over: Vec<Hit>,
    /// What was written in it, while somebody listens.
    words: crate::paint::words::Page,
    pub size: (f32, f32),
    pub place: Option<Place>,
    /// Where the window should go next.
    go: Option<Place>,
    /// Minimised, or nothing of it is in sight.
    hidden: bool,
}
impl Window {
    fn new(id: u32, panes: Vec<Pane>) -> Self {
        Self {
            id,
            panes,
            pane: 0,
            shell: Shell {
                scale: 1.,
                ..Shell::default()
            },
            over: vec![],
            words: Default::default(),
            size: (1440., 900.),
            place: None,
            go: None,
            hidden: false,
        }
    }
    /// Ask the program to put it there.
    pub fn want(&mut self, to: Option<Place>) {
        (self.go, self.place) = (to, to);
    }
    fn stacked(&self) -> bool {
        self.panes.len() > 1
    }
    /// Shares the height between `top` and `end` among the panes. Those
    /// farthest from the one with the keys fold up where there is not enough.
    fn arrange(&mut self, top: f32, end: f32) {
        let n = self.panes.len();
        for p in &mut self.panes {
            p.low = p.least();
        }
        let room = end - top - GAP * (n - 1) as f32;
        let mut open = vec![true; n];
        loop {
            let need: f32 = (0..n)
                .map(|k| if open[k] { self.panes[k].low } else { BAR })
                .sum();
            let far = (0..n).filter(|k| open[*k] && *k != self.pane);
            let far = far.max_by_key(|k| (k.abs_diff(self.pane), *k));
            match far {
                Some(k) if need > room => open[k] = false,
                _ => break,
            }
        }
        let folded = open.iter().filter(|o| !**o).count() as f32;
        let mut free = room - folded * BAR;
        let mut high = vec![BAR; n];
        let mut left: Vec<usize> = (0..n).filter(|k| open[*k]).collect();
        // Those that would be too low get what they need, the others the rest.
        loop {
            let sum: f32 = left.iter().map(|k| self.panes[*k].share).sum();
            let of = |k: usize| free * self.panes[k].share / sum.max(0.01);
            let low = left
                .iter()
                .position(|k| left.len() > 1 && of(*k) < self.panes[*k].low);
            match low {
                Some(i) => {
                    let k = left.remove(i);
                    high[k] = self.panes[k].low;
                    free -= high[k];
                }
                None => {
                    left.iter().for_each(|k| high[*k] = of(*k).max(1.));
                    break;
                }
            }
        }
        let mut y = top;
        for (k, p) in self.panes.iter_mut().enumerate() {
            p.rect = Rect {
                y: y.round(),
                h: high[k].round(),
                folded: !open[k],
            };
            y += high[k] + GAP;
        }
        if let Some(p) = self.panes.last_mut().filter(|p| !p.rect.folded) {
            p.rect.h = end - p.rect.y;
        }
    }
}

/// A part of a window that the pointer holds or is over.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Area {
    /// Around the panes, and lists above them.
    Shell,
    Pane(usize),
}
/// The selection when a text field was opened, which the text is meant for.
#[derive(Clone, PartialEq)]
struct Meant {
    id: u64,
    at: (usize, usize),
    clips: Vec<(usize, usize)>,
    tracks: Vec<usize>,
    folder: Option<u16>,
}
pub struct Windows {
    pub(super) list: Vec<Window>,
    /// Window and pane whose view `Studio` has now. None in between.
    seat: Option<(usize, usize)>,
    /// The window with the keys.
    pub(super) focus: usize,
    next: u32,
    pub(super) mode: Mode,
    /// The arrangement of windows on show, see `displays.rs`.
    pub(super) name: String,
    pub(super) screens: Vec<Screen>,
    /// There were fewer displays than windows, so some are not there.
    pub(super) folded: bool,
    pub(super) kept: Option<Instant>,
    /// Pointer that is held down: window, part, and how far it was moved to
    /// meet its target.
    grab: Option<(usize, Area, (f32, f32))>,
    /// Where something that is dragged is now, if not where it began.
    away: Option<(usize, usize)>,
    /// Window and pane under the pointer.
    under: Option<(usize, usize)>,
    split: Option<(usize, f32, [f32; 2])>,
    /// A layout was asked for by name.
    asked: Option<layout::Kind>,
    raise: Option<u32>,
    /// Right-click, Shift and Ctrl for the next touch.
    latch: [bool; 3],
    /// The place of a press is what is meant already.
    pub(super) exact: bool,
    /// What is around the panes is asked now, and not one of them.
    shell: bool,
    meant: Option<Meant>,
    /// Closed or lost while it had something to say.
    note: Option<String>,
}
impl Default for Windows {
    fn default() -> Self {
        Self {
            list: vec![Window::new(0, vec![Pane::classic()])],
            seat: Some((0, 0)),
            focus: 0,
            next: 1,
            mode: Mode::Normal,
            name: String::new(),
            screens: vec![],
            folded: false,
            kept: None,
            grab: None,
            away: None,
            under: None,
            split: None,
            asked: None,
            raise: None,
            latch: [false; 3],
            exact: false,
            shell: false,
            meant: None,
            note: None,
        }
    }
}
impl Windows {
    /// One window that shows what it always did.
    pub(super) fn plain(&self) -> bool {
        self.mode == Mode::Normal && self.list.len() == 1 && self.whole()
    }
    fn whole(&self) -> bool {
        let w = &self.list[0];
        w.panes.len() == 1 && w.panes[0].show == Show::Both
    }
    pub(super) fn here(&self) -> (usize, usize) {
        self.seat.unwrap_or((self.focus, 0))
    }
    fn pane(&self) -> &Pane {
        let (w, p) = self.here();
        &self.list[w].panes[p]
    }
    fn pane_mut(&mut self) -> &mut Pane {
        let (w, p) = self.here();
        &mut self.list[w].panes[p]
    }
    /// Views that wait in windows which can be seen.
    pub(super) fn others(&self) -> impl Iterator<Item = &State> {
        let seat = self.seat;
        self.list.iter().enumerate().flat_map(move |(w, win)| {
            let all = win.panes.iter().enumerate();
            all.filter(move |(p, pane)| !win.hidden && Some((w, *p)) != seat && !pane.rect.folded)
                .map(|(_, pane)| &pane.own)
        })
    }
    /// Height that the pane leaves to its page, if that is not a choice.
    pub(super) fn dock(&self) -> Option<f32> {
        match self.pane().show {
            Show::Both => None,
            Show::Upper => Some(f32::NEG_INFINITY),
            Show::Lower => Some(f32::INFINITY),
        }
    }
    /// The panes of this window share it, so the piano has its own room.
    pub(super) fn shared(&self) -> bool {
        self.mode == Mode::Tablet || self.list[self.here().0].stacked()
    }
    /// How much larger those lists are than everything else.
    pub(super) fn lists(&self) -> f32 {
        if self.mode == Mode::Tablet { LISTS } else { 1. }
    }
    /// Height of the window for the lists above it.
    pub(super) fn tall(&self, pane: f32) -> f32 {
        match self.mode {
            Mode::Tablet => (self.list[self.here().0].size.1 - 2. * DECK) / LISTS,
            _ if self.shared() => self.list[self.here().0].size.1,
            _ => pane,
        }
    }
    /// Height for the browser and the help, which are over all of the window
    /// and not larger in the touch layout.
    pub(super) fn whole_height(&self, pane: f32) -> f32 {
        match self.mode {
            Mode::Tablet => self.list[self.here().0].size.1 - 2. * DECK,
            _ => self.tall(pane),
        }
    }
    /// The pane has work that the browser can stand beside, and not only a page.
    pub(super) fn works(&self) -> bool {
        self.pane().show != Show::Lower
    }
    /// Some other window or pane has the browser.
    pub(super) fn browses(&self) -> bool {
        let has = |p: &Pane| p.own.browser.is_some();
        self.list
            .iter()
            .any(|w| w.shell.popup || w.panes.iter().any(has))
    }
    pub(super) fn asks(&mut self, kind: layout::Kind) {
        self.asked = Some(kind);
    }
    pub(super) fn at(&self, id: u32) -> Option<usize> {
        self.list.iter().position(|w| w.id == id)
    }
    fn fresh(&mut self) -> u32 {
        self.next += 1;
        self.next - 1
    }
}

impl Studio {
    // -------------------------------------------------------- changing seats

    fn trade_page(&mut self, o: &mut Page) {
        swap(&mut self.tab, &mut o.tab);
        let (instrument, container) = self.midi.inst.opened();
        for (a, b) in [
            &mut self.routes,
            &mut self.elastic.active,
            &mut self.mastering.active,
            &mut self.exchange.active,
            &mut self.engine.open,
            &mut self.shelf.page,
            &mut self.prefs.page,
            &mut self.tape.page,
            instrument,
            self.hosted.opened(),
            &mut self.wires.open,
            container,
            &mut self.phones.open,
            &mut self.printer.page,
            &mut self.sync.open,
            &mut self.sync.midi,
            &mut self.events.open,
            &mut self.prefs.display.open,
            &mut self.front.open,
            &mut self.stock.open,
            &mut self.shape.open,
            &mut self.touch.page,
            &mut self.out.page,
        ]
        .into_iter()
        .zip(&mut o.open)
        {
            swap(a, b);
        }
        swap(&mut self.printer.about, &mut o.bounced);
        swap(&mut self.midi.fx.page, &mut o.note);
        let (face, leaf) = self.wires.seen();
        swap(face, &mut o.audio.0);
        swap(leaf, &mut o.audio.1);
        swap(&mut self.midi.fx.rows, &mut o.steps);
        let (page, oscillator) = self.midi.inst.seen();
        swap(page, &mut o.instrument.0);
        swap(oscillator, &mut o.instrument.1);
        swap(&mut self.control.page.open, &mut o.control);
        swap(&mut self.control.page.station, &mut o.station);
        swap(&mut self.panel.tools, &mut o.tools);
        swap(&mut self.panel.focus, &mut o.focus);
        swap(&mut self.panel.browser, &mut o.browser);
        swap(&mut self.viewer, &mut o.viewer);
        swap(&mut self.sway, &mut o.sway);
        // These are the keyboards' and stay.
        swap(&mut self.sway.wheels, &mut o.sway.wheels);
        self.patch.trade(&mut o.patch);
        self.nest.trade(&mut o.nest);
        swap(&mut self.sources.sight, &mut o.sources);
        swap(&mut self.live.left, &mut o.grid.0);
        swap(&mut self.live.top, &mut o.grid.1);
        swap(&mut self.live.shown, &mut o.grid.2);
        swap(&mut self.live.comp, &mut o.comp.0);
        swap(&mut self.live.lanes, &mut o.comp.1);
        // All windows hear the same.
        swap(&mut self.live.lanes.alone, &mut o.comp.1.alone);
    }
    fn trade(&mut self, o: &mut State) {
        self.trade_page(&mut o.page);
        swap(&mut self.layout, &mut o.layout);
        swap(&mut self.panel.dock, &mut o.dock[0]);
        swap(&mut self.panel.effective, &mut o.dock[1]);
        swap(&mut self.panel.limit, &mut o.dock[2]);
        swap(&mut self.panel.resize, &mut o.resize);
        swap(&mut self.arrange.focus, &mut o.focus);
        self.arrange.strands.trade(&mut o.lanes);
        swap(&mut self.events.focus, &mut o.events);
        swap(&mut self.arrange.rows, &mut o.rows);
        swap(&mut self.arrange.heights, &mut o.heights);
        swap(&mut self.arrange.own, &mut o.own);
        swap(&mut self.arrange.room, &mut o.room);
        swap(&mut self.arrange.zoom, &mut o.zoom);
        swap(&mut self.first, &mut o.first);
        swap(&mut self.inspector, &mut o.inspector);
        swap(&mut self.mixer.left, &mut o.strips.0);
        swap(&mut self.mixer.shown, &mut o.strips.1);
        swap(&mut self.mixer.own, &mut o.beside);
        swap(&mut self.desk.height, &mut o.height);
        swap(&mut self.hits, &mut o.hits);
        swap(&mut self.hover, &mut o.hover);
        swap(&mut self.desk.help.mark, &mut o.mark);
        swap(&mut self.browser.shown, &mut o.browser);
        swap(&mut self.browser.keys, &mut o.browsed);
    }
    fn trade_shell(&mut self, o: &mut Shell) {
        swap(&mut self.desk.palette, &mut o.palette);
        swap(&mut self.desk.choices, &mut o.choices);
        swap(&mut self.desk.editor, &mut o.editor);
        swap(&mut self.desk.entry, &mut o.entry);
        swap(&mut self.desk.comment, &mut o.comment);
        swap(&mut self.desk.mixing, &mut o.mixing);
        swap(&mut self.desk.board, &mut o.board);
        swap(&mut self.desk.bench, &mut o.bench);
        swap(&mut self.desk.sketch, &mut o.sketch);
        swap(&mut self.desk.pins, &mut o.pins);
        self.trade_tools(&mut o.tools);
        swap(&mut self.midi.roll.tools.look, &mut o.look);
        swap(self.desk.holds(), &mut o.held);
        swap(&mut self.playing.panel, &mut o.piano);
        swap(&mut self.prefs.shown, &mut o.scale);
        swap(&mut self.desk.help.panel, &mut o.help);
        swap(&mut self.desk.help.manual, &mut o.manual);
        swap(&mut self.browser.form, &mut o.form);
    }
    /// Give the seat back, so that all views are in their panes.
    fn rise(&mut self) {
        let Some((w, p)) = self.windows.seat.take() else {
            return;
        };
        let mut own = State::default();
        self.trade(&mut own);
        let mut shell = Shell::default();
        self.trade_shell(&mut shell);
        shell.popup = own.browser == Some(browser::Place::Popup);
        own.browser = own.browser.filter(|_| !shell.popup);
        self.windows.list[w].panes[p].own = own;
        self.windows.list[w].shell = shell;
    }
    fn sit(&mut self, w: usize, p: usize) {
        if self.windows.seat == Some((w, p)) {
            return;
        }
        self.rise();
        let mut own = take(&mut self.windows.list[w].panes[p].own);
        self.trade(&mut own);
        let mut shell = take(&mut self.windows.list[w].shell);
        if take(&mut shell.popup) {
            self.browser.shown = Some(browser::Place::Popup);
        }
        self.trade_shell(&mut shell);
        self.windows.seat = Some((w, p));
        // Its mixer may have other strips.
        if self.mixer.stems.on != self.layout.stems || self.mixer.built != self.strips_built() {
            self.mixer_refresh();
        }
    }
    /// The pane with the keys, or the one that something is dragged over.
    fn settle_down(&mut self) {
        let w = self.windows.focus.min(self.windows.list.len() - 1);
        self.windows.focus = w;
        let own = (w, self.windows.list[w].pane);
        let (w, p) = self.windows.away.unwrap_or(own);
        self.sit(w, p);
    }

    // -------------------------------------------------------------- projects

    /// Another project comes. Its own view gives way to that of the windows,
    /// unless there is only the one.
    pub(super) fn windows_pass(&mut self, next: &mut Self) {
        self.windows.grab = None;
        self.windows.away = None;
        self.windows.meant = None;
        if !self.windows.plain() {
            let (tab, layout) = (self.tab, self.layout.clone());
            let shell = (self.playing.panel, self.prefs.shown);
            self.rise();
            // They go along with the desk and the settings.
            (self.playing.panel, self.prefs.shown) = shell;
            self.layout = layout;
            self.tab = if tab == NOWHERE { Tab::Devices } else { tab };
        }
        swap(&mut next.windows, &mut self.windows);
    }
    /// It is here. Nothing that was drawn before is about it.
    pub(super) fn windows_arrive(&mut self) {
        for w in &mut self.windows.list {
            w.over.clear();
            w.shell.entry = None;
            w.shell.comment = None;
            w.shell.mixing = None;
            w.shell.board = None;
            w.shell.bench = None;
            w.shell.manual = None;
            w.shell.form = None;
            w.shell.popup = false;
            for p in &mut w.panes {
                p.own.hits.clear();
                p.own.hover = None;
                p.own.page.tools.clear();
                p.own.page.bounced = None;
                p.own.page.viewer.rest();
                p.own.page.nest = Default::default();
                p.own.beside = Default::default();
                p.own.mark = None;
            }
        }
        if self.windows.seat.is_none() {
            let w = self.windows.focus;
            let p = self.windows.list[w].pane;
            let mut own = take(&mut self.windows.list[w].panes[p].own);
            self.trade(&mut own);
            let list = &mut self.windows.list[w];
            list.shell.palette = None;
            list.shell.editor = None;
            swap(&mut self.desk.help.panel, &mut list.shell.help);
            self.windows.seat = Some((w, p));
        }
    }

    // ------------------------------------------------- what a pane is asked

    /// Look after what the last event has asked of a pane that cannot show it:
    /// a page beside the mixer opens where there are pages, and the
    /// arrangement gets the keys where it is.
    pub fn windows_settle(&mut self) {
        let asked = self.windows.asked.take();
        if self.windows.plain() {
            return;
        }
        self.note_meaning();
        self.settle_pane(asked);
        let mixed = self.layout.mixing();
        let pane = self.windows.pane_mut();
        if pane.show != Show::Lower {
            pane.mixed = mixed;
        }
    }
    /// The page on show that is there in place of a usual one, if it is one to
    /// keep on a screen.
    fn inset(&self) -> Inset {
        let face = self.wires_face();
        Inset::of(self.tab, self.control.page.open, face, |k| match k {
            AUDIO => self.wires.open,
            SETTINGS => self.prefs.page,
            DISPLAY => self.prefs.display.open,
            CUE => self.phones.open,
            OUT => self.out.page,
            BOUNCE => self.printer.page,
            SYNC => self.sync.open,
            SYNC_MIDI => self.sync.midi,
            PLUGINS => self.hosted.shown(),
            EVENTS => self.events.open,
            STEMS => self.layout.stems,
            START => self.front.open,
            TEMPLATES => self.stock.open,
            STEPS => self.midi.fx.page == Some(midi::notefx::Page::Pattern),
            STRETCH => self.shape.open,
            FINGERS => self.touch.page,
            _ => false,
        })
    }
    fn settle_pane(&mut self, asked: Option<layout::Kind>) {
        let inset = self.inset();
        if inset != Inset::None || !matches!(self.tab, NOWHERE | Tab::Tools(0 | 7)) {
            self.windows.pane_mut().usual = Some((self.tab, inset));
        }
        if !self.windows.works() && self.browser.shown == Some(browser::Place::Panel) {
            // It waits behind the page.
            self.browser.keys = false;
        }
        let mixing = self.layout.mixing();
        let paged = self.tab != NOWHERE;
        let show = self.windows.pane().show;
        if self.windows.mode != Mode::Normal {
            return self.settle_single(asked, mixing, paged, show);
        }
        match (show, asked) {
            (Show::Both, _) => {
                if self.tab == NOWHERE {
                    self.tab = Tab::Devices;
                }
            }
            (Show::Upper, Some(layout::Kind::Edit)) if paged => self.unfold(),
            (Show::Upper, _) if mixing && self.tab == Tab::Mixer => self.tab = NOWHERE,
            (Show::Upper, _) if paged => {
                // The page has turned the mixer into an arrangement.
                if self.windows.pane().last == Some(Tab::Mixer) {
                    self.layout.kind = layout::Kind::Mix;
                }
                self.page_elsewhere();
            }
            (Show::Upper, Some(layout::Kind::Arrange)) => self.unfold(),
            (Show::Upper, _) => {
                self.windows.pane_mut().last = mixing.then_some(Tab::Mixer);
                if !mixing && !self.inspector.focus {
                    self.arrange.focus = true;
                }
            }
            (Show::Lower, _) if mixing => {
                self.tab = NOWHERE;
                let p = self.windows.pane_mut();
                (p.show, p.last) = (Show::Upper, Some(Tab::Mixer));
            }
            (Show::Lower, Some(_)) => self.unfold(),
            (Show::Lower, _) if self.arrange.focus || self.inspector.focus => {
                self.arrangement_elsewhere()
            }
            (Show::Lower, _) if !paged => {
                let usual = self.windows.pane().usual;
                let (tab, inset) = usual.unwrap_or((Tab::Devices, Inset::None));
                self.tab = tab;
                self.wires.open = matches!(inset, Inset::Audio(_));
                if let Inset::Audio(face) = inset {
                    *self.wires.seen().0 = face;
                }
                self.phones.open = inset == Inset::Cue;
                self.out.page = inset == Inset::Out;
                self.printer.page = inset == Inset::Bounce;
                self.sync.open = matches!(inset, Inset::Sync | Inset::Clock);
                self.sync.midi = inset == Inset::Clock;
                self.prefs.display.open = inset == Inset::Display;
                *self.hosted.opened() = inset == Inset::Plugins;
                self.events.open = matches!(inset, Inset::Events | Inset::Stretches);
                self.shape.open = matches!(inset, Inset::Stretch | Inset::Stretches);
                self.layout.stems |= inset == Inset::Stems;
                self.front.open = inset == Inset::Start;
                self.stock.open = inset == Inset::Templates;
                if inset == Inset::Steps {
                    self.midi.fx.page = Some(midi::notefx::Page::Pattern);
                }
                self.control.page.open = match inset {
                    Inset::Control(kind) => Some(kind),
                    _ => None,
                };
            }
            (Show::Lower, _) => {}
        }
    }
    /// One panel at a time has the whole window.
    fn settle_single(
        &mut self,
        asked: Option<layout::Kind>,
        mixing: bool,
        paged: bool,
        show: Show,
    ) {
        let upper = |a: &mut Self| {
            if a.tab != NOWHERE {
                a.windows.pane_mut().last = Some(a.tab);
                a.tab = NOWHERE;
            }
            a.windows.pane_mut().show = Show::Upper;
        };
        if mixing {
            return upper(self);
        }
        self.layout.kind = layout::Kind::Arrange;
        let wants = self.arrange.focus || self.inspector.focus;
        if show == Show::Lower && !paged {
            // The page has closed itself. Before it was what is above.
            upper(self);
            if self.windows.pane().mixed {
                self.layout.kind = layout::Kind::Mix;
            } else {
                self.arrange.focus = !self.inspector.focus;
            }
            return;
        }
        if show == Show::Upper && paged {
            self.windows.pane_mut().show = Show::Lower;
            self.arrange.focus = false;
            self.inspector.focus = false;
        } else if show != Show::Upper && (asked == Some(layout::Kind::Arrange) || wants) {
            upper(self);
            self.arrange.focus = !self.inspector.focus;
        } else if show == Show::Both {
            self.windows.pane_mut().show = Show::Lower;
        } else if show == Show::Upper && !wants {
            self.arrange.focus = true;
        }
    }
    /// The arrangement with a page below it, in this pane.
    fn unfold(&mut self) {
        let p = self.windows.pane_mut();
        p.show = Show::Both;
        let last = p.last.take().filter(|t| *t != Tab::Mixer);
        if self.tab == NOWHERE {
            self.tab = last.unwrap_or(Tab::Devices);
        }
    }
    /// The pane that shows this page, or could.
    fn page_place(&self, tab: Tab) -> Option<(usize, usize)> {
        let here = self.windows.here();
        let all = self.windows.list.iter().enumerate().flat_map(|(w, win)| {
            let panes = win.panes.iter().enumerate();
            panes.map(move |(p, pane)| ((w, p), pane))
        });
        let best = all
            .filter(|(at, p)| *at != here && p.show != Show::Upper && !p.own.layout.mixing())
            .map(|(at, p)| {
                let same = p.own.page.tab == tab;
                let beside = at.0 == here.0;
                let own = p.show == Show::Lower;
                (at, (same, beside, own, std::cmp::Reverse(at)))
            })
            .max_by_key(|x| x.1);
        best.map(|x| x.0)
    }
    fn page_elsewhere(&mut self) {
        let Some((w, p)) = self.page_place(self.tab) else {
            return self.unfold();
        };
        let mut page = Page::default();
        self.trade_page(&mut page);
        // The stems view was asked for here and is seen there.
        let stems = page.tab == Tab::Mixer && take(&mut self.layout.stems);
        self.go_to(w, p);
        self.layout.stems |= stems;
        self.trade_page(&mut page);
        self.arrange.focus = false;
        self.inspector.focus = false;
        self.refresh_tools(self.desk.height);
    }
    fn arrangement_elsewhere(&mut self) {
        let here = self.windows.here();
        let side = self.inspector.focus;
        let all = self.windows.list.iter().enumerate().flat_map(|(w, win)| {
            let panes = win.panes.iter().enumerate();
            panes.map(move |(p, pane)| ((w, p), pane))
        });
        let found = all
            .filter(|(_, p)| p.show != Show::Lower && (side || !p.own.layout.mixing()))
            .map(|(at, _)| at)
            .min_by_key(|at| (at.0 != here.0, *at));
        let Some((w, p)) = found else {
            return self.unfold();
        };
        (self.arrange.focus, self.inspector.focus) = (false, false);
        self.go_to(w, p);
        (self.arrange.focus, self.inspector.focus) = (!side, side);
        if side {
            self.layout.show_side(true);
        } else {
            self.reveal_row(Row::Track(self.now.track));
        }
    }
    /// A pane gets the keys, and its window comes to the front.
    fn go_to(&mut self, w: usize, p: usize) {
        let win = &mut self.windows.list[w];
        win.pane = p;
        if self.windows.focus != w {
            self.windows.raise = Some(self.windows.list[w].id);
        }
        self.windows.focus = w;
        self.settle_down();
    }
    fn selection(&self) -> Meant {
        Meant {
            id: self.now.id,
            at: (self.now.track, self.now.clip),
            clips: self.arrange.clips.clone(),
            tracks: self.arrange.tracks.clone(),
            folder: self.arrange.folder,
        }
    }
    /// Keep in mind what a text that was just begun is for.
    fn note_meaning(&mut self) {
        if self.windows.list.len() < 2 {
            return;
        }
        let waits = self.windows.list.iter().any(|w| w.shell.entry.is_some());
        match (self.entering() || waits, &self.windows.meant) {
            (true, None) => self.windows.meant = Some(self.selection()),
            (false, Some(_)) => self.windows.meant = None,
            _ => {}
        }
    }
    /// Another window may have selected something else while a name was typed.
    /// The text still goes to what it was begun for.
    fn mean_it(&mut self) -> Result<()> {
        if !self.entering() {
            return Ok(());
        }
        let Some(m) = self
            .windows
            .meant
            .clone()
            .filter(|m| *m != self.selection())
        else {
            return Ok(());
        };
        ensure!(
            m.id == self.now.id,
            "The project was changed in another window. Copy the text or press Esc"
        );
        (self.now.track, self.now.clip) = m.at;
        self.arrange.clips = m.clips;
        self.arrange.tracks = m.tracks;
        self.arrange.folder = m.folder;
        Ok(())
    }

    /// Everything that only a pane on show can keep going, for all the others.
    pub(super) fn windows_tick(&mut self) {
        self.windows_settle();
        if self.windows.list.len() > 1 || self.windows.list[0].stacked() {
            let seat = self.windows.here();
            let owner = self.sway_strip().then(|| self.sway_owner()).flatten();
            for w in 0..self.windows.list.len() {
                if self.windows.list[w].hidden {
                    continue;
                }
                for p in 0..self.windows.list[w].panes.len() {
                    if (w, p) == seat || self.windows.list[w].panes[p].rect.folded {
                        continue;
                    }
                    self.sit(w, p);
                    self.device_tick();
                    self.tree_tick();
                    // The engine reports on the modulators of one owner.
                    let mine = self.sway_strip().then(|| self.sway_owner()).flatten();
                    if owner.is_none() || mine.is_none() || mine == owner {
                        self.sway_tick();
                    }
                    if self.tab == patch::PAGE {
                        self.patch_tick();
                    }
                }
            }
            self.sit(seat.0, seat.1);
            self.windows_help(seat.0);
        }
        if let Some(note) = self.windows.note.take() {
            self.status = note;
        }
        self.windows_keep_soon();
    }

    /// The help of the other windows. One that is pinned follows the focus,
    /// wherever that is.
    fn windows_help(&mut self, here: usize) {
        let mut place = None;
        for w in (0..self.windows.list.len()).filter(|w| *w != here) {
            let there = &mut self.windows.list[w].shell;
            let (mut panel, mut manual) = (there.help.take(), there.manual.take());
            if panel.is_none() && manual.is_none() {
                continue;
            }
            if panel.as_ref().is_some_and(|p| p.pinned) && self.drag.is_none() {
                place = place.or_else(|| Some(self.help_place()));
            }
            let g = &mut self.desk.help;
            swap(&mut g.panel, &mut panel);
            swap(&mut g.manual, &mut manual);
            self.help_beside(place.as_ref());
            let g = &mut self.desk.help;
            swap(&mut g.panel, &mut panel);
            swap(&mut g.manual, &mut manual);
            let there = &mut self.windows.list[w].shell;
            (there.help, there.manual) = (panel, manual);
        }
    }
    /// Ask something of the pane under the pointer, unless the keys were used
    /// last.
    pub(super) fn windows_pointed<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        if self.windows.plain() || self.desk.help.keys_last() {
            return f(self);
        }
        self.window_under();
        let out = f(self);
        self.window_back();
        out
    }
    /// The pane that a note about a control belongs to.
    fn pointed(&self) -> (usize, usize) {
        let w = self.windows.focus;
        let keys = (w, self.windows.list[w].pane);
        let there = |at: &(usize, usize)| {
            let w = self.windows.list.get(at.0);
            w.is_some_and(|w| at.1 < w.panes.len())
        };
        let under = self.windows.under.filter(there);
        under
            .filter(|_| !self.desk.help.keys_last())
            .unwrap_or(keys)
    }

    // --------------------------------------------------------- the browser

    /// Make this the only place with the browser. In a window that has only
    /// pages the panel has no work to stand beside, so the window over it opens
    /// there instead.
    pub(super) fn browser_seat(&mut self, place: browser::Place) -> browser::Place {
        use browser::Place;
        let here = self.windows.here();
        let mut place = place;
        if place == Place::Panel && !self.windows.works() {
            let all = &self.windows.list[here.0].panes;
            match all.iter().position(|p| p.show != Show::Lower) {
                Some(p) => self.go_to(here.0, p),
                None => place = Place::Popup,
            }
        }
        for w in &mut self.windows.list {
            w.shell.popup = false;
            for p in &mut w.panes {
                (p.own.browser, p.own.browsed) = (None, false);
            }
        }
        place
    }
    /// Width that the browser takes from the window, whichever pane has it.
    pub fn browser_side(&self) -> f32 {
        let own = self.browser_width();
        let (w, p) = self.windows.here();
        let panes = self.windows.list[w].panes.iter().enumerate();
        let there = panes
            .filter(|(k, _)| *k != p)
            .any(|(_, p)| p.own.browser.is_some() && p.show != Show::Lower && !p.rect.folded);
        match there {
            true => crate::workspace::browser::PANEL,
            false => own,
        }
    }
    /// The result that is carried is over this pane.
    pub fn carried_here(&self) -> bool {
        let from = self.windows.grab.map(|(w, area, _)| match area {
            Area::Pane(p) => (w, p),
            Area::Shell => (w, self.windows.list[w].pane),
        });
        let at = self.windows.away.or(from);
        at.is_none_or(|at| at == self.windows.here() || self.simple(at.0))
    }

    // ---------------------------------------------------- what the program asks

    /// Windows that should be there, the main one first.
    pub fn window_ids(&self) -> Vec<u32> {
        self.windows.list.iter().map(|w| w.id).collect()
    }
    pub fn window_focus(&self) -> u32 {
        self.windows.list[self.windows.focus].id
    }
    /// A window that should come to the front.
    pub fn window_raise(&mut self) -> Option<u32> {
        self.windows.raise.take()
    }
    /// Where a window should go, once.
    pub fn window_go(&mut self, id: u32) -> Option<Place> {
        let w = self.windows.at(id)?;
        let go = self.windows.list[w].go.take();
        if go.is_some() {
            self.windows.list[w].place = go;
        }
        go
    }
    /// Where it is.
    pub fn window_placed(&mut self, id: u32, place: Place) {
        if let Some(w) = self.windows.at(id) {
            self.windows.list[w].place = Some(place);
        }
    }
    pub fn window_hidden(&mut self, id: u32, hidden: bool) {
        if let Some(w) = self.windows.at(id) {
            self.windows.list[w].hidden = hidden;
        }
    }
    /// Smallest size of the interface at a scale of one.
    pub fn window_least(&self) -> Option<(f32, f32)> {
        (self.windows.mode != Mode::Normal).then_some((990., 560.))
    }
    /// The scale a window is drawn at.
    pub fn window_scaled(&mut self, id: u32, scale: f32) {
        let Some(w) = self.windows.at(id) else { return };
        if self.windows.here().0 == w {
            self.scaled(scale);
        } else {
            self.windows.list[w].shell.scale = scale;
        }
    }
    fn names(&self, w: usize) -> Vec<&'static str> {
        let seat = self.windows.seat;
        let all = self.windows.list[w].panes.iter().enumerate();
        let mut out = vec![];
        for (p, pane) in all {
            let here = seat == Some((w, p));
            let (layout, tab, open, inset, files) = match here {
                true => (
                    &self.layout,
                    self.tab,
                    self.prefs.page,
                    self.inset(),
                    self.panel.browser.is_some(),
                ),
                false => (
                    &pane.own.layout,
                    pane.own.page.tab,
                    pane.own.page.open[SETTINGS],
                    pane.own.page.inset(&pane.own.layout),
                    pane.own.page.browser.is_some(),
                ),
            };
            if layout.mixing() {
                out.push(if layout.stems { "Stems" } else { "Mixer" });
                continue;
            }
            if pane.show != Show::Lower {
                out.push("Arrangement");
            }
            if pane.show != Show::Upper {
                out.push(match tab {
                    Tab::Devices => "Devices",
                    Tab::Mixer => inset.name().unwrap_or("Mixer"),
                    Tab::Notes if matches!(inset, Inset::Stretch | Inset::Stretches) => {
                        inset.name().unwrap_or("Notes")
                    }
                    Tab::Notes => "Notes",
                    Tab::Tools(0) if files => "Files",
                    Tab::Tools(0) if open => "Settings",
                    Tab::Tools(_) if inset != Inset::None => inset.name().unwrap_or("Page"),
                    Tab::Tools(n) => PAGES.get(n).copied().unwrap_or("Page"),
                });
            }
        }
        let board = match seat {
            Some((at, _)) if at == w => &self.desk.board,
            _ => &self.windows.list[w].shell.board,
        };
        let board = board.as_ref().filter(|b| self.curves_there(b));
        out.extend(Inset::above(board).name());
        let bench = match seat {
            Some((at, _)) if at == w => &self.desk.bench,
            _ => &self.windows.list[w].shell.bench,
        };
        if bench.as_ref().is_some_and(|b| self.tables_there(b)) {
            out.extend(Inset::Table.name());
        }
        out
    }
    /// The panels of a window, for its title and for whoever reads it aloud.
    pub fn window_name(&self, id: u32) -> String {
        let w = self.windows.at(id).unwrap_or(0);
        self.names(w).join(", ")
    }
    /// The title of a window says what it shows once there are several.
    pub fn window_label(&self, id: u32) -> String {
        match self.windows.list.len() {
            1 => self.window_title(),
            _ => format!("{} • {}", self.window_name(id), self.window_title()),
        }
    }

    // -------------------------------------------------------------- drawing

    /// Draw one window. A single one takes the way it always took.
    #[allow(clippy::too_many_arguments)]
    pub fn window_paint(
        &mut self,
        id: u32,
        canvas: &skia_safe::Canvas,
        fonts: &Fonts,
        (sx, sy): (f32, f32),
        (w, h): (f32, f32),
    ) {
        let Some(at) = self.windows.at(id) else {
            return;
        };
        self.windows.list[at].size = (w, h);
        // Questions are in the window with the keys.
        let keys = at == self.windows.focus;
        let ask = self.desk.ask.take_if(|_| !keys);
        let dialog = self.desk.dialog.take_if(|_| !keys);
        let tour = self.desk.help.tour.take_if(|_| !keys);
        // The note about a control is where that is.
        let noted = self.pointed().0;
        let shown = &mut self.desk.help.hint.shown;
        let note = shown.take_if(|_| noted != at);
        let stacked = self.windows.list[at].stacked();
        crate::paint::words::watch(self.access_reading());
        if !stacked && self.windows.mode != Mode::Tablet {
            self.sit(at, 0);
            self.refresh_tools(h);
            let mut hits = take(&mut self.hits);
            hits.clear();
            let mut d = Draw {
                canvas,
                fonts,
                hits: &mut hits,
                sx,
                sy,
            };
            workspace::draw(&mut d, &self.view(), w, h);
            self.hits = hits;
        } else {
            self.paint_stack(at, canvas, fonts, (sx, sy), (w, h), noted == at);
            self.paint_glass(at, canvas, fonts, (sx, sy), (w, h), noted == at);
        }
        self.windows.list[at].words = crate::paint::words::taken();
        if ask.is_some() {
            self.desk.ask = ask;
        }
        if dialog.is_some() {
            self.desk.dialog = dialog;
        }
        if tour.is_some() {
            self.desk.help.tour = tour;
        }
        if note.is_some() {
            self.desk.help.hint.shown = note;
        }
        self.settle_down();
    }
    /// The same window once more, larger, in the glass that a finger opened.
    fn paint_glass(
        &mut self,
        at: usize,
        canvas: &skia_safe::Canvas,
        fonts: &Fonts,
        (sx, sy): (f32, f32),
        size: (f32, f32),
        noted: bool,
    ) {
        let Some(g) = self.touch_glass().copied().filter(|_| self.touch_here()) else {
            return;
        };
        // What can be pointed at is where it was.
        self.rise();
        let win = &self.windows.list[at];
        let over = win.over.clone();
        let hits: Vec<_> = win.panes.iter().map(|p| p.own.hits.clone()).collect();
        let mut none = vec![];
        let mut d = Draw {
            canvas,
            fonts,
            hits: &mut none,
            sx,
            sy,
        };
        workspace::lens(&mut d, &g, |d| {
            self.paint_stack(at, d.canvas, d.fonts, (d.sx, d.sy), size, noted);
        });
        self.rise();
        let win = &mut self.windows.list[at];
        win.over = over;
        for (p, hits) in win.panes.iter_mut().zip(hits) {
            p.own.hits = hits;
        }
    }
    /// A window with several panes, or that of the touch layout.
    fn paint_stack(
        &mut self,
        at: usize,
        canvas: &skia_safe::Canvas,
        fonts: &Fonts,
        (sx, sy): (f32, f32),
        (w, h): (f32, f32),
        noted: bool,
    ) {
        let active = self.windows.list[at].pane;
        let pane = self.pointed().1;
        self.sit(at, active);
        let touch = self.windows.mode == Mode::Tablet;
        let piano = if self.playing.panel { PIANO } else { 0. };
        let (top, end) = match touch {
            true => (DECK, h - 2. * DECK - piano - self.pins_room()),
            false => (TOP, h - FOOT - piano - self.pins_room() - self.touch_strip()),
        };
        self.rise();
        self.windows.list[at].arrange(top, end);
        self.sit(at, active);
        let mut over = take(&mut self.windows.list[at].over);
        over.clear();
        {
            let mut d = Draw {
                canvas,
                fonts,
                hits: &mut over,
                sx,
                sy,
            };
            workspace::window::ground(&mut d, &self.view(), w, h);
        }
        for p in 0..self.windows.list[at].panes.len() {
            let rect = self.windows.list[at].panes[p].rect;
            if rect.folded {
                continue;
            }
            self.sit(at, p);
            let (up, vh) = self.shifted(rect);
            self.refresh_tools(vh);
            let mut hits = take(&mut self.hits);
            hits.clear();
            let mut d = Draw {
                canvas,
                fonts,
                hits: &mut hits,
                sx,
                sy,
            };
            d.clip(0., rect.y, w, rect.h);
            canvas.save();
            // Between whole pixels everything in it would be soft.
            canvas.translate((0., d.py(up)));
            workspace::window::pane(&mut d, &self.view(), w, vh);
            canvas.restore();
            d.restore();
            self.hits = hits;
        }
        // What is pointed at comes last, so that it is found first.
        let last = if noted { pane } else { active };
        let mut seen = vec![];
        for p in (0..self.windows.list[at].panes.len()).filter(|p| *p != last) {
            seen.extend(self.pane_hits(at, p));
        }
        seen.extend(self.pane_hits(at, last));
        self.sit(at, active);
        let list: Vec<(Rect, String)> = {
            let win = &self.windows.list[at];
            let rects = win.panes.iter().map(|p| p.rect);
            rects.zip(self.pane_names(at)).collect()
        };
        let mut d = Draw {
            canvas,
            fonts,
            hits: &mut over,
            sx,
            sy,
        };
        workspace::window::frame(&mut d, &self.view(), &list, &seen, (w, h), end);
        self.windows.list[at].over = over;
    }
    /// What can be pointed at in a pane, in the coordinates of its window.
    fn pane_hits(&mut self, w: usize, p: usize) -> Vec<Hit> {
        if self.windows.list[w].panes[p].rect.folded {
            return vec![];
        }
        self.sit(w, p);
        if self.simple(w) {
            return self.hits.clone();
        }
        let rect = self.windows.pane().rect;
        let up = self.shifted(rect).0;
        let inside = |h: &Hit| {
            // Only what is inside can be reached.
            let y = h.y + up;
            let (a, b) = (y.max(rect.y), (y + h.h).min(rect.y + rect.h));
            (b > a).then_some(Hit {
                y: a,
                h: b - a,
                ..*h
            })
        };
        self.hits.iter().filter_map(inside).collect()
    }
    fn pane_names(&self, w: usize) -> Vec<String> {
        // One name for each, also for the arrangement with a page.
        let mut names = self.names(w).into_iter();
        let panes = self.windows.list[w].panes.iter().enumerate();
        panes
            .map(|(p, pane)| {
                let here = self.windows.seat == Some((w, p));
                let mixing = match here {
                    true => self.layout.mixing(),
                    false => pane.own.layout.mixing(),
                };
                let first = names.next().unwrap_or_default().to_string();
                match pane.show {
                    Show::Both if !mixing => {
                        format!("{first}, {}", names.next().unwrap_or_default())
                    }
                    _ => first,
                }
            })
            .collect()
    }
    /// How far a pane is moved, by whole pixels, and the height of the window
    /// that it believes to be in. The rows it would draw around itself fall
    /// outside of what is shown.
    fn shifted(&self, r: Rect) -> (f32, f32) {
        // Its divider and its row of tabs, which are higher for fingers.
        let (grip, bar) = match self.touch_mode() {
            true => (14., 37.),
            false => (GAP, 31.),
        };
        let above = match self.windows.pane().show {
            // The touch layout has keys for its pages in place of the tabs.
            Show::Lower if self.windows.mode == Mode::Tablet => TOP + grip + bar,
            Show::Lower => TOP + grip,
            _ => TOP,
        };
        (r.y - above, r.h + above + FOOT)
    }
    pub fn touch_layout(&self) -> bool {
        self.windows.mode == Mode::Tablet
    }
    // For fingers, see `touch/panes.rs`.

    pub(super) fn window_area(&self, w: usize, x: f32, y: f32) -> Area {
        self.area(w, x, y)
    }
    pub(super) fn window_simple(&self, w: usize) -> bool {
        self.simple(w)
    }
    pub(super) fn window_within<R>(
        &mut self,
        w: usize,
        area: Area,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        // Panes may have gone since.
        let area = match area {
            Area::Pane(p) if p >= self.windows.list[w].panes.len() => Area::Shell,
            area => area,
        };
        self.within(w, area, (0., 0.), |a, _, _| f(a))
    }
    /// The window that is asked now.
    pub(super) fn window_id(&self) -> u32 {
        self.windows.list[self.windows.here().0].id
    }
    /// How far down in its window the pane lies that is asked now.
    pub(super) fn pane_up(&self) -> f32 {
        let w = self.windows.here().0;
        match self.windows.shell || self.simple(w) {
            true => 0.,
            false => self.shifted(self.windows.pane().rect).0,
        }
    }
    /// Whether a place in the pane can be seen.
    pub(super) fn pane_shows(&self, y: f32) -> bool {
        let w = self.windows.here().0;
        let r = self.windows.pane().rect;
        let y = y + self.pane_up();
        self.windows.shell || self.simple(w) || (r.y..r.y + r.h).contains(&y)
    }
    /// It gets the keys.
    pub(super) fn pane_leads(&mut self) {
        let (w, p) = self.windows.here();
        self.windows.list[w].pane = p;
    }
    /// The pane that the pointer went down in, while it is held.
    pub(super) fn pane_grabbed(&self) -> bool {
        let (w, p) = self.windows.here();
        let at = self.windows.grab.map(|g| (g.0, g.1));
        self.simple(w) && at.is_none_or(|g| g.0 == w) || at.is_none_or(|g| g == (w, Area::Pane(p)))
    }
    /// Where the pointer is, as this pane counts it. Its middle while the
    /// pointer is elsewhere.
    pub(super) fn pane_pointer(&self) -> (f32, f32) {
        let (w, p) = self.windows.here();
        let own = self.windows.under.is_none_or(|u| u == (w, p));
        if self.windows.plain() || own {
            return self.hands_at();
        }
        let win = &self.windows.list[w];
        let (y, h) = match self.simple(w) {
            true => (0., win.size.1),
            false => (win.panes[p].rect.y, win.panes[p].rect.h),
        };
        (win.size.0 / 2., y + h / 2. - self.pane_up())
    }
    pub fn latched(&self) -> [bool; 3] {
        self.windows.latch
    }
    /// Which pane of the window that is drawn has the keys.
    pub fn pane_at(&self) -> usize {
        self.windows.here().1
    }
    /// Pages of the touch layout, with the one on show.
    pub fn touch_pages(&self) -> Vec<(&'static str, bool)> {
        let upper = self.windows.pane().show == Show::Upper;
        let mixing = self.layout.mixing();
        let mut all = vec![("Arrange", upper && !mixing), ("Mixer", mixing)];
        all.push(("Devices", self.tab == Tab::Devices));
        all.push(("Notes", self.tab == Tab::Notes));
        let pages = PAGES.iter().enumerate();
        all.extend(pages.map(|(n, name)| (*name, self.tab == Tab::Tools(n))));
        all
    }

    // -------------------------------------------------------------- pointer

    /// The window that an event is for gets the keys.
    pub fn window_enter(&mut self, id: u32) {
        let Some(w) = self.windows.at(id) else { return };
        if self.windows.focus != w {
            self.windows.focus = w;
            self.settle_down();
        }
    }
    /// Take the view that the pointer is over, to see what it points at.
    /// `window_enter` or anything else that is done to a window ends it.
    pub fn window_under(&mut self) {
        if let Some((w, p)) = self.windows.under.filter(|_| self.windows.away.is_none()) {
            if self.windows.list.get(w).is_some_and(|w| p < w.panes.len()) {
                self.sit(w, p);
            }
        }
    }
    pub fn window_back(&mut self) {
        self.settle_down();
    }
    fn area(&self, w: usize, x: f32, y: f32) -> Area {
        let win = &self.windows.list[w];
        let shell = win.over.iter();
        if shell
            .rev()
            .any(|h| x >= h.x && x < h.x + h.w && y >= h.y && y < h.y + h.h)
        {
            return Area::Shell;
        }
        let pane = win
            .panes
            .iter()
            .position(|p| !p.rect.folded && y >= p.rect.y && y < p.rect.y + p.rect.h);
        pane.map_or(Area::Shell, Area::Pane)
    }
    fn simple(&self, w: usize) -> bool {
        self.windows.mode != Mode::Tablet && !self.windows.list[w].stacked()
    }
    /// Do something in one part of a window, with coordinates as it knows them.
    fn within<R>(
        &mut self,
        w: usize,
        area: Area,
        (x, y): (f32, f32),
        f: impl FnOnce(&mut Self, f32, f32) -> R,
    ) -> R {
        let shell = !self.simple(w) && area == Area::Shell;
        let was = replace(&mut self.windows.shell, shell);
        let done = self.within_area(w, area, (x, y), f);
        self.windows.shell = was;
        done
    }
    fn within_area<R>(
        &mut self,
        w: usize,
        area: Area,
        (x, y): (f32, f32),
        f: impl FnOnce(&mut Self, f32, f32) -> R,
    ) -> R {
        match area {
            _ if self.simple(w) => {
                self.sit(w, 0);
                f(self, x, y)
            }
            Area::Pane(p) => {
                self.sit(w, p);
                let (up, _) = self.shifted(self.windows.pane().rect);
                f(self, x, y - up)
            }
            Area::Shell => {
                self.sit(w, self.windows.list[w].pane);
                let over = self.windows.list[w].over.clone();
                let own = replace(&mut self.hits, over);
                let id = self.windows.list[w].id;
                let done = f(self, x, y);
                // The pane may have gone elsewhere meanwhile. What it draws
                // next has new places in any case.
                let same = self.windows.at(id) == Some(self.windows.here().0);
                self.hits = if same { own } else { vec![] };
                done
            }
        }
    }
    /// A finger is less exact than a pointer. A small target close by is meant
    /// where there is nothing else.
    fn near(&self, x: f32, y: f32) -> (f32, f32) {
        let ground = |a: Action| {
            use crate::bridge::Spot;
            matches!(
                a,
                Action::Arrange(arrange::Part::Field)
                    | Grid(launch::Part::Area)
                    | Action::Inspect(inspector::Part::Panel)
                    | Strip(mixer::Part::Select(_))
                    | Overlay(Spot::Panel | Spot::Backdrop)
                    | Action::Patch(patch::Part::Canvas)
            )
        };
        // The head of a track is a target of its own, except at the very edge
        // of a button.
        let most = match self.hit(x, y).map(|h| h.action) {
            Some(Select(_)) => 5.,
            Some(a) if !ground(a) => return (0., 0.),
            _ => TOUCH,
        };
        let mut best: Option<(f32, (f32, f32))> = None;
        for h in self
            .hits
            .iter()
            .filter(|h| !ground(h.action) && !matches!(h.action, Select(_)))
        {
            let reach = |size: f32| ((TOUCH - size) / 2.).clamp(0., most);
            let to = |at: f32, from: f32, size: f32| {
                let inside = at.clamp(from + 0.5, (from + size - 0.5).max(from + 0.5));
                inside - at
            };
            let (dx, dy) = (to(x, h.x, h.w), to(y, h.y, h.h));
            if dx.abs() > reach(h.w) + 0.5 || dy.abs() > reach(h.h) + 0.5 {
                continue;
            }
            let far = dx.hypot(dy);
            if best.is_none_or(|b| far < b.0) {
                best = Some((far, (dx, dy)));
            }
        }
        best.map_or((0., 0.), |b| b.1)
    }
    pub fn window_press(&mut self, x: f32, y: f32) -> Result<()> {
        let w = self.windows.focus;
        let area = self.area(w, x, y);
        if let Area::Pane(p) = area {
            self.windows.list[w].pane = p;
        }
        let touch = self.touch_layout() && !self.windows.exact;
        let [other, shift, ctrl] = self.windows.latch;
        let mut by = (0., 0.);
        let done = self.within(w, area, (x, y), |a, x, y| {
            if touch {
                by = a.near(x, y);
            }
            let (x, y) = (x + by.0, y + by.1);
            let latch = matches!(
                a.hit(x, y).map(|h| h.action),
                Some(Action::Window(Part::Latch(_) | Part::Key(_)))
            );
            if latch || !(other || shift || ctrl) {
                return a.press(x, y);
            }
            a.windows.latch = [false; 3];
            let m = a.midi.roll.mods;
            a.modifiers(m.shift || shift, m.ctrl || ctrl, m.alt);
            if other {
                return a.secondary(x, y);
            }
            a.press(x, y)
        });
        self.windows.grab = Some((self.windows.focus, area, by));
        self.windows_settle();
        self.settle_down();
        done
    }
    pub fn window_secondary(&mut self, x: f32, y: f32) -> Result<()> {
        let w = self.windows.focus;
        let area = self.area(w, x, y);
        if let Area::Pane(p) = area {
            self.windows.list[w].pane = p;
        }
        let done = self.within(w, area, (x, y), |a, x, y| a.secondary(x, y));
        self.windows_settle();
        self.settle_down();
        done
    }
    pub fn window_middle(&mut self, x: f32, y: f32) -> Result<()> {
        let w = self.windows.focus;
        let area = self.area(w, x, y);
        if let Area::Pane(p) = area {
            self.windows.list[w].pane = p;
        }
        self.windows.grab = Some((w, area, (0., 0.)));
        let done = self.within(w, area, (x, y), |a, x, y| a.patch_middle(x, y));
        self.settle_down();
        done
    }
    /// The pointer has moved over window `id`, or with a button held down
    /// that went down there.
    pub fn window_motion(&mut self, id: u32, x: f32, y: f32) {
        let Some(at) = self.windows.at(id) else {
            return;
        };
        if let Some((k, from, base)) = self.windows.split {
            return self.divide(k, y - from, base);
        }
        let Some((w, area, by)) = self.windows.grab else {
            // Only hovering, so the keys stay where they are.
            let area = self.area(at, x, y);
            let pane = match area {
                Area::Pane(p) if !self.simple(at) => p,
                _ => self.windows.list[at].pane,
            };
            self.windows.under = Some((at, pane));
            for w in 0..self.windows.list.len() {
                for p in 0..self.windows.list[w].panes.len() {
                    if w != at || area != Area::Pane(p) && !self.simple(w) {
                        self.unhover(w, p);
                    }
                }
            }
            self.within(at, area, (x, y), |a, x, y| a.motion(x, y));
            return self.settle_down();
        };
        // Where the pointer is not held by the window that it was pressed in.
        let (x, y) = match at == w {
            true => (x, y),
            false => self.across(at, w, x, y).unwrap_or((x, y)),
        };
        let (x, y) = (x + by.0, y + by.1);
        if self.carries() {
            if let Some((w2, p, x, y)) = self.over(w, x, y) {
                let same = Area::Pane(p) == area || self.simple(w);
                self.windows.away = (w2 != w || !same).then_some((w2, p));
                self.within(w2, Area::Pane(p), (x, y), |a, x, y| a.motion(x, y));
                return self.settle_down();
            }
        }
        self.windows.away = None;
        self.within(w, area, (x, y), |a, x, y| a.motion(x, y));
        self.settle_down();
    }
    fn unhover(&mut self, w: usize, p: usize) {
        match self.windows.seat == Some((w, p)) {
            true => self.hover = None,
            false => self.windows.list[w].panes[p].own.hover = None,
        }
    }
    /// Something is dragged that can be let go in another pane: clips, tracks,
    /// what is in the launcher, or a device of the mixer.
    fn carries(&self) -> bool {
        let clip = |d: &Drag| matches!(d.hit.action, Clip(..));
        let cell = self.live.grab.is_some_and(|g| {
            g.moved && matches!(g.part, launch::Part::Cell(..) | launch::Part::Rail(..) | launch::Part::Scene(_))
        });
        let inside = self.browser.inside.as_ref();
        let found = self.browser.carry.as_ref().is_some_and(|c| c.begun)
            || inside.is_some_and(|i| i.carried().is_some());
        cell || found
            || self.drag.as_ref().is_some_and(clip)
            || self.drag.is_none() && self.arrange.carries_row()
            || self.mixer.carried().is_some()
            || self.mixer.borne().is_some()
    }
    /// The pane of this program under a point of window `w`, in the same
    /// window or in another, if what is dragged can be let go there.
    fn over(&self, w: usize, x: f32, y: f32) -> Option<(usize, usize, f32, f32)> {
        let takes = |w: usize, p: usize| {
            let inside = self.browser.inside.as_ref();
            if self.browser.carry.is_some() || inside.is_some_and(|i| i.carried().is_some()) {
                // It says by itself what it can be put on.
                return true;
            }
            let own = self.windows.seat == Some((w, p));
            let hits = match own {
                true => &self.hits,
                false => &self.windows.list[w].panes[p].own.hits,
            };
            let slot = self.live.grab.is_some();
            let strip = self.mixer.carried().is_some() || self.mixer.borne().is_some();
            hits.iter().any(|h| match h.action {
                Action::Arrange(arrange::Part::Field) => !strip,
                Grid(launch::Part::Area) => slot,
                Strip(_) => strip,
                _ => false,
            })
        };
        let inside = |w: usize, x: f32, y: f32| {
            let (width, height) = self.windows.list[w].size;
            x >= 0. && y >= 0. && x < width && y < height
        };
        let pane = |w: usize, x: f32, y: f32| match self.area(w, x, y) {
            _ if self.simple(w) => Some(0),
            Area::Pane(p) => Some(p),
            Area::Shell => None,
        };
        if inside(w, x, y) {
            let p = pane(w, x, y)?;
            return takes(w, p).then_some((w, p, x, y));
        }
        // The one that had the keys last is the one in front.
        let others = (0..self.windows.list.len()).filter(|o| *o != w);
        others
            .filter(|o| !self.windows.list[*o].hidden)
            .find_map(|o| {
                let (x, y) = self.across(w, o, x, y)?;
                let p = pane(o, x, y).filter(|_| inside(o, x, y))?;
                takes(o, p).then_some((o, p, x, y))
            })
    }
    /// A point of one window as another one counts it.
    fn across(&self, from: usize, to: usize, x: f32, y: f32) -> Option<(f32, f32)> {
        if !self.display_positions() {
            // Nobody knows where the windows are, so the pointer stays in one.
            return None;
        }
        let place = |w: usize| self.windows.list[w].place.map(|p| (p.x as f32, p.y as f32));
        let ((ax, ay), (bx, by)) = (place(from)?, place(to)?);
        let (a, b) = (self.scale_of(from), self.scale_of(to));
        Some(((ax + x * a - bx) / b, (ay + y * a - by) / b))
    }
    /// Units in which windows are placed, for one of the interface.
    fn scale_of(&self, w: usize) -> f32 {
        let drawn = self.units_of(self.windows.list[w].id);
        match self.windows.here().0 == w {
            _ if drawn.is_some() => drawn.unwrap_or(1.),
            true => self.prefs.shown,
            false => self.windows.list[w].shell.scale,
        }
        .max(0.01)
    }
    pub fn window_release(&mut self) -> Result<()> {
        self.windows.split = None;
        let grab = self.windows.grab.take();
        let done = match (grab, self.windows.away) {
            (_, Some(_)) => self.release(),
            (Some((w, area, _)), None) if w < self.windows.list.len() => {
                self.within(w, area, (0., 0.), |a, _, _| a.release())
            }
            _ => self.release(),
        };
        self.windows.away = None;
        self.settle_down();
        self.windows_settle();
        done
    }
    /// Let go of what is dragged and leave everything as it was.
    pub(super) fn window_abandon(&mut self) {
        self.windows.split = None;
        let grab = self.windows.grab.take();
        match grab {
            Some((w, area, _)) if w < self.windows.list.len() => {
                self.within(w, area, (0., 0.), |a, _, _| a.out_let_go())
            }
            _ => self.out_let_go(),
        }
        self.windows.away = None;
        self.settle_down();
        self.windows_settle();
    }
    /// The window that the pointer went down in, while it is held.
    pub fn window_held(&self) -> Option<u32> {
        let (w, ..) = self.windows.grab?;
        Some(self.windows.list.get(w)?.id)
    }
    /// Ask about what is under the pointer in a window.
    pub(super) fn window_look<R: Default>(
        &mut self,
        id: u32,
        (x, y): (f32, f32),
        f: impl FnOnce(&mut Self, f32, f32) -> R,
    ) -> R {
        let Some(w) = self.windows.at(id) else {
            return R::default();
        };
        let area = self.area(w, x, y);
        self.within(w, area, (x, y), f)
    }
    pub fn window_wheel(
        &mut self,
        id: u32,
        (x, y): (f32, f32),
        (across, up): (f32, f32),
    ) -> Result<()> {
        let Some(w) = self.windows.at(id) else {
            return Ok(());
        };
        let area = self.area(w, x, y);
        let done = self.within(w, area, (x, y), |a, x, y| {
            if a.overlay() {
                a.overlay_wheel(up);
                return Ok(());
            }
            if a.help_wheel(x, y, up)
                || a.browser_wheel(x, y, up)
                || a.curves_wheel(x, y, up)
                || a.tables_wheel(x, y, up)
                || a.wave_wheel(x, y, across, up)
                || a.shell_wheel(x, y, across, up)
            {
                return Ok(());
            }
            a.wheel(x, y, across, up)
        });
        self.settle_down();
        done
    }
    pub fn window_pinch(&mut self, x: f32, y: f32, spread: f32) -> Result<()> {
        let w = self.windows.focus;
        let area = self.area(w, x, y);
        let done = self.within(w, area, (x, y), |a, x, y| a.pinch(x, y, spread));
        self.settle_down();
        done
    }
    /// A file was let go over a window.
    pub fn window_drop(&mut self, x: f32, y: f32, path: &Path) -> Result<()> {
        let w = self.windows.focus;
        let area = self.area(w, x, y);
        if let Area::Pane(p) = area {
            self.windows.list[w].pane = p;
        }
        let done = self.within(w, area, (x, y), |a, x, y| {
            a.motion(x, y);
            a.waves_over(Some((x, y)));
            let done = a.offer(path);
            a.waves_over(None);
            done
        });
        self.windows_settle();
        self.settle_down();
        done
    }
    pub fn window_key(&mut self, chord: keymap::Chord, repeat: bool) -> Result<()> {
        if chord.key == sdl2::keyboard::Keycode::Escape && self.out_escape() {
            return Ok(());
        }
        if self.out.holds() {
            // The keys that make it go out at once.
            self.out_follow(false);
        }
        self.mean_it()?;
        let done = self.key(chord, repeat);
        self.windows_settle();
        self.settle_down();
        done
    }

    /// The pointer went down in another window than this one, and is held.
    /// Going there takes the focus away here, which must not end that.
    pub fn window_held_beside(&self, id: u32) -> bool {
        let held = self.windows.grab.and_then(|g| self.windows.list.get(g.0));
        held.is_some_and(|w| w.id != id)
    }
    /// A key is let go, maybe in another window than it went down in.
    pub fn window_key_up(&mut self, key: Option<sdl2::keyboard::Keycode>) -> Result<()> {
        let held = |w: &Window| key.is_some() && w.shell.held == key;
        if let Some(w) = self.windows.list.iter().position(held) {
            self.sit(w, self.windows.list[w].pane);
        }
        // So may one that lent a tool to the editors of that window.
        let lent = key.and_then(|k| self.hands.loans.window(k));
        if let Some(w) = lent.and_then(|id| self.windows.list.iter().position(|w| w.id == id)) {
            self.sit(w, self.windows.list[w].pane);
        }
        let done = self.key_up(key);
        self.settle_down();
        done
    }

    // ------------------------------------------------------ the parts around

    pub(super) fn window_part(&mut self, part: Part, y: f32) -> Result<()> {
        match part {
            Part::Panel => self.show_list(lists::Scope::Panels),
            Part::Pane(k) => {
                let w = self.windows.here().0;
                if (k as usize) < self.windows.list[w].panes.len() {
                    self.go_to(w, k as usize);
                }
                Ok(())
            }
            Part::Divider(k) => {
                let win = &self.windows.list[self.windows.here().0];
                let k = k as usize;
                if k > 0 && k < win.panes.len() {
                    let base = [win.panes[k - 1].rect.h, win.panes[k].rect.h];
                    self.windows.split = Some((k, y, base));
                }
                Ok(())
            }
            Part::Key(k) => {
                let Some(chord) = PADS.get(k as usize).and_then(|p| keymap::Chord::parse(p.1))
                else {
                    return Ok(());
                };
                let [other, shift, ctrl] = take(&mut self.windows.latch);
                self.windows.latch[0] = other;
                use touch::held::Mod;
                let on = |m| self.touch_held(m).0;
                let (shift, ctrl) = (shift || on(Mod::Shift), ctrl || on(Mod::Ctrl));
                self.key(chord.with(shift, ctrl), false)
            }
            Part::Latch(k) => {
                if let Some(l) = self.windows.latch.get_mut(k as usize) {
                    *l = !*l;
                }
                Ok(())
            }
            Part::Page(_) if self.overlay() => {
                (self.desk.palette, self.desk.editor) = (None, None);
                self.desk.choices = None;
                self.window_part(part, y)
            }
            Part::Page(0) => self.layout_show(layout::Kind::Arrange),
            Part::Page(1) => self.layout_show(layout::Kind::Mix),
            Part::Page(2) => self.action(Tab(crate::bridge::Tab::Devices)),
            Part::Page(3) => self.action(Tab(crate::bridge::Tab::Notes)),
            Part::Page(n) => self.action(Tab(crate::bridge::Tab::Tools(n as usize - 4))),
        }
    }
    fn divide(&mut self, k: usize, by: f32, base: [f32; 2]) {
        let w = self.windows.focus;
        let win = &mut self.windows.list[w];
        if k >= win.panes.len() {
            return;
        }
        let sum = base[0] + base[1];
        let (a, b) = (win.panes[k - 1].low, win.panes[k].low);
        if a + b > sum {
            return;
        }
        // The shares become heights, so that the other panes stay as they are.
        for p in &mut win.panes {
            p.share = if p.rect.folded { p.share } else { p.rect.h };
        }
        let first = (base[0] + by).clamp(a, sum - b);
        win.panes[k - 1].share = first;
        win.panes[k].share = sum - first;
    }
    /// The divider by keys: the pane with the keys grows or shrinks. False
    /// where the window has only one.
    pub(super) fn pane_grow(&mut self, d: i32) -> bool {
        let (w, p) = self.windows.here();
        let win = &self.windows.list[w];
        if !win.stacked() {
            return false;
        }
        let other = if p + 1 < win.panes.len() {
            p + 1
        } else {
            p - 1
        };
        let k = p.max(other);
        let base = [win.panes[k - 1].rect.h, win.panes[k].rect.h];
        let by = d as f32 * 24. * if p < k { 1. } else { -1. };
        if win.panes[p].rect.folded || win.panes[other].rect.folded {
            self.status = "There is no room to share between these panels".into();
        } else {
            self.divide(k, by, base);
            let name = self.pane_names(w).swap_remove(p);
            self.status = format!("{name} {}", if d > 0 { "taller" } else { "shorter" });
        }
        true
    }
    /// The arrangement is on show in the pane that has the keys, above a page.
    pub(super) fn arrangement_beside(&self) -> bool {
        self.windows.mode == Mode::Normal
            && self.windows.pane().show == Show::Both
            && !self.layout.mixing()
    }
    /// Move the keys on within the window. False where there is nowhere to go.
    pub(super) fn pane_next(&mut self) -> bool {
        let (w, p) = self.windows.here();
        let win = &self.windows.list[w];
        let both = win.panes[p].show == Show::Both && !self.layout.mixing();
        if self.windows.mode != Mode::Normal {
            if self.windows.pane().show == Show::Upper {
                let last = self.windows.pane().last.unwrap_or(Tab::Devices);
                self.layout.kind = layout::Kind::Arrange;
                self.tab = last;
                self.windows_settle();
            } else {
                self.arrange.focus = true;
                self.windows_settle();
            }
            self.status = format!("Keys go to {}", self.names(w).join(", "));
            return true;
        }
        if !win.stacked() || both && self.arrange.focus {
            return false;
        }
        let next = (p + 1) % win.panes.len();
        self.go_to(w, next);
        if self.windows.pane().show == Show::Both && !self.layout.mixing() {
            self.arrange.focus = true;
        }
        let name = self.pane_names(w).swap_remove(next);
        self.status = format!("Keys go to {name}");
        true
    }

    // ------------------------------------------------------- moving panels

    fn ensure_free(&self) -> Result<()> {
        ensure!(self.drag.is_none(), "Let go of what is dragged first");
        Ok(())
    }
    /// Profiles with one panel at a time become an ordinary window first.
    fn loosen(&mut self) {
        if self.windows.mode == Mode::Normal {
            return;
        }
        self.rise();
        self.windows.mode = Mode::Normal;
        for p in &mut self.windows.list[0].panes {
            p.show = Show::Both;
            let last = p.last.take().filter(|t| *t != Tab::Mixer);
            if p.own.page.tab == NOWHERE {
                p.own.page.tab = last.unwrap_or(Tab::Devices);
            }
        }
        self.settle_down();
    }
    /// Take the panel with the keys out of its pane. The window may be left
    /// without any.
    fn lift(&mut self) -> Pane {
        let (w, p) = self.windows.here();
        self.rise();
        let win = &mut self.windows.list[w];
        let from = &mut win.panes[p];
        if from.show != Show::Both {
            let out = win.panes.remove(p);
            win.pane = p.min(win.panes.len().saturating_sub(1));
            return out;
        }
        let mut out = Pane {
            share: 1.,
            ..Pane::default()
        };
        if from.own.layout.mixing() {
            out.show = Show::Upper;
            out.last = Some(Tab::Mixer);
            out.own.layout = from.own.layout.clone();
            out.own.strips = from.own.strips;
            out.own.beside = take(&mut from.own.beside);
            from.own.layout.kind = layout::Kind::Arrange;
        } else if from.own.focus || from.own.inspector.focus {
            out.show = Show::Upper;
            swap(&mut out.own, &mut from.own);
            swap(&mut out.own.page, &mut from.own.page);
            out.own.layout.kind = layout::Kind::Arrange;
            from.show = Show::Lower;
            (from.own.layout, from.own.zoom) = (out.own.layout.clone(), out.own.zoom);
        } else {
            out.show = Show::Lower;
            swap(&mut out.own.page, &mut from.own.page);
            (out.own.layout, out.own.zoom) = (from.own.layout.clone(), from.own.zoom);
            out.own.layout.kind = layout::Kind::Arrange;
            from.show = Show::Upper;
            from.own.layout.kind = layout::Kind::Arrange;
            from.own.focus = true;
        }
        out
    }
    /// Put a panel into a window: with its other half, in place of the same
    /// panel, or below the others. Nobody has the seat meanwhile.
    fn put_panel(&mut self, w: usize, mut new: Pane) {
        let browser = new.own.browser.take();
        let win = &mut self.windows.list[w];
        let mixer = new.own.layout.mixing();
        let tab = (new.own.page.tab, new.own.page.inset(&new.own.layout));
        let same = |p: &Pane| match new.show {
            Show::Both => false,
            Show::Upper => p.own.layout.mixing() == mixer && (mixer || p.show != Show::Lower),
            Show::Lower => {
                let own = (p.own.page.tab, p.own.page.inset(&p.own.layout));
                p.show != Show::Upper && !p.own.layout.mixing() && own == tab
            }
        };
        let half = |p: &Pane| match new.show {
            Show::Lower => p.show == Show::Upper && !p.own.layout.mixing(),
            Show::Upper => !mixer && p.show == Show::Lower,
            Show::Both => false,
        };
        // Any page can be shown below an arrangement, the mixer as well.
        let page = |p: &Pane| {
            (new.show == Show::Lower || mixer) && p.show == Show::Both && !p.own.layout.mixing()
        };
        let at = |f: &dyn Fn(&Pane) -> bool| win.panes.iter().position(f);
        if let Some(k) = at(&same) {
            win.pane = k;
            if new.show == Show::Lower {
                win.panes[k].own.page = new.own.page;
            }
            win.panes[k].own.focus = new.show == Show::Upper && !mixer;
        } else if let Some(k) = at(&half) {
            let p = &mut win.panes[k];
            if new.show == Show::Upper {
                swap(&mut new.own.page, &mut p.own.page);
                p.own = new.own;
                p.own.focus = true;
            } else {
                p.own.page = new.own.page;
                p.own.focus = false;
            }
            p.own.inspector.focus = false;
            (p.show, p.last) = (Show::Both, None);
            win.pane = k;
        } else if let Some(k) = at(&page) {
            let p = &mut win.panes[k];
            match mixer {
                true => {
                    p.own.page = Page {
                        tab: Tab::Mixer,
                        ..Page::default()
                    }
                }
                false => p.own.page = new.own.page,
            }
            (p.own.focus, p.own.inspector.focus) = (false, false);
            win.pane = k;
        } else if win.panes.len() < PANES {
            win.panes.push(new);
            win.pane = win.panes.len() - 1;
        } else {
            // The last page gives way. All of them are a key away.
            let k = win.panes.iter().rposition(|p| p.show == new.show);
            let k = k.unwrap_or(win.panes.len() - 1);
            win.panes[k] = new;
            win.pane = k;
        }
        if browser.is_some() {
            self.browser_put(w);
        }
    }
    /// The browser goes beside the panel with the keys, or the first that has
    /// room for it. In a window that has only pages it closes.
    fn browser_put(&mut self, w: usize) {
        let win = &mut self.windows.list[w];
        let works = |p: &Pane| p.show != Show::Lower;
        let k = match win.panes.get(win.pane).is_some_and(works) {
            true => Some(win.pane),
            false => win.panes.iter().position(works),
        };
        if let Some(k) = k {
            win.panes[k].own.browser = Some(browser::Place::Panel);
        }
    }
    /// Remove windows without panels, and never leave the main one empty.
    fn sweep(&mut self) {
        let main = &mut self.windows.list[0];
        if main.panes.is_empty() {
            main.panes.push(Pane::classic());
            main.pane = 0;
        }
        let focus = self.windows.list[self.windows.focus].id;
        self.windows.list.retain(|w| !w.panes.is_empty());
        self.windows.focus = self.windows.at(focus).unwrap_or(0);
    }
    fn moved(&mut self, focus: usize) {
        // Whatever it was called, it is an arrangement of its own now.
        self.windows.name = self.own_name();
        self.windows.folded = false;
        self.windows.focus = focus.min(self.windows.list.len() - 1);
        self.windows.raise = Some(self.windows.list[self.windows.focus].id);
        self.settle_down();
        self.refresh_tools(self.desk.height);
        self.windows_settle();
        self.windows_keep();
    }
    /// Open another window with what is not on show yet.
    pub fn window_open(&mut self, want: usize) -> Result<()> {
        ensure!(
            self.windows.list.len() < want.min(MOST),
            "This window is open already"
        );
        self.ensure_free()?;
        self.release()?;
        self.loosen();
        self.rise();
        while self.windows.list.len() < want.min(MOST) {
            let has =
                |f: &dyn Fn(&Pane) -> bool| self.windows.list.iter().any(|w| w.panes.iter().any(f));
            let mixer = has(&|p| p.own.layout.mixing());
            let panes = match mixer {
                false => vec![Pane::mixer(), Pane::page(Tab::Tools(9))],
                true => vec![Pane::page(Tab::Notes), Pane::page(Tab::Devices)],
            };
            let n = self.windows.list.len();
            let id = self.windows.fresh();
            let mut w = Window::new(id, panes);
            w.go = Some(self.place_for(n));
            w.place = w.go;
            self.windows.list.push(w);
        }
        let last = self.windows.list.len() - 1;
        self.moved(last);
        self.status = format!("Window {} shows {}", last + 1, self.names(last).join(", "));
        Ok(())
    }
    /// Send the panel with the keys to the next window, which opens if there
    /// is only one.
    pub fn window_send(&mut self, to: Option<usize>) -> Result<()> {
        self.ensure_free()?;
        self.release()?;
        self.loosen();
        let from = self.windows.focus;
        let count = self.windows.list.len();
        let to = to.unwrap_or(if count > 1 { (from + 1) % count } else { 1 });
        ensure!(to != from, "The panel is in this window already");
        ensure!(to < MOST, "There are three windows at most");
        ensure!(to <= count, "Open the second window first");
        let new = self.lift();
        let name = piece_name(&new);
        let target = if to < self.windows.list.len() {
            let id = self.windows.list[to].id;
            self.put_panel(to, new);
            id
        } else {
            let n = self.windows.list.len();
            let id = self.windows.fresh();
            let mut w = Window::new(id, vec![new]);
            w.go = Some(self.place_for(n));
            w.place = w.go;
            self.windows.list.push(w);
            id
        };
        self.sweep();
        let at = self.windows.at(target).unwrap_or(0);
        self.moved(at);
        self.status = match at {
            0 => format!("{name} is in the main window"),
            n => format!("{name} is in window {}", n + 1),
        };
        Ok(())
    }
    /// Bring the panel with the keys back to the main window. From there, the
    /// last window gives one back.
    pub fn window_bring(&mut self) -> Result<()> {
        ensure!(self.windows.list.len() > 1, "No other window is open");
        if self.windows.focus == 0 {
            let last = self.windows.list.len() - 1;
            self.go_to(last, self.windows.list[last].pane);
        }
        self.window_send(Some(0))
    }
    pub fn window_swap(&mut self) -> Result<()> {
        ensure!(self.windows.list.len() > 1, "No other window is open");
        self.ensure_free()?;
        self.release()?;
        let a = self.windows.focus;
        let b = (a + 1) % self.windows.list.len();
        self.rise();
        let mut one = take(&mut self.windows.list[a].panes);
        swap(&mut one, &mut self.windows.list[b].panes);
        self.windows.list[a].panes = one;
        let pane = self.windows.list[a].pane;
        self.windows.list[a].pane = replace(&mut self.windows.list[b].pane, pane);
        // The keys go along with the panel that had them.
        self.moved(b);
        self.status = format!("Windows {} and {} have changed places", a + 1, b + 1);
        Ok(())
    }
    /// Close an extra window. Its panels return to the main one.
    pub fn window_close(&mut self, id: u32) -> Result<()> {
        let Some(w) = self.windows.at(id).filter(|w| *w > 0) else {
            anyhow::bail!("The main window closes the program");
        };
        // A drag ends where it is, as it would at the edge.
        let let_go = self.window_release();
        if self.windows.list[w].shell.popup || self.windows.here().0 == w && self.browser_over() {
            // A preset that is only tried goes back. A form stays with its text.
            self.sit(w, self.windows.list[w].pane);
            let form = self.browser.form.take();
            self.browser_make_way()?;
            self.browser.form = form;
        }
        self.rise();
        let mut gone = self.windows.list.remove(w);
        let held = self.windows.focus == w;
        let active = gone.pane;
        let mut last = None;
        let browser = gone
            .panes
            .iter_mut()
            .any(|p| p.own.browser.take().is_some());
        for (k, p) in gone.panes.into_iter().enumerate() {
            match k == active && held {
                // The one with the keys goes last, so that it is the one to see.
                true => last = Some(p),
                false => self.put_back(p),
            }
        }
        if let Some(p) = last {
            self.put_panel(0, p);
        }
        if browser {
            self.browser_put(0);
        }
        // A text that was being typed goes on in the main window.
        let main = &mut self.windows.list[0].shell;
        if main.entry.is_none() {
            main.entry = gone.shell.entry;
        }
        if main.comment.is_none() {
            main.comment = gone.shell.comment;
        }
        if main.mixing.is_none() {
            main.mixing = gone.shell.mixing;
        }
        // So does the help, and a form with what was typed.
        main.help = main.help.take().or(gone.shell.help);
        main.form = main.form.take().or(gone.shell.form);
        if self.windows.focus >= w {
            self.windows.focus -= usize::from(!held);
            if held {
                self.windows.focus = 0;
            }
        }
        self.windows.grab = None;
        self.windows.away = None;
        let focus = self.windows.focus;
        self.moved(focus);
        self.status = "Window closed. Its panels are in the main window".into();
        let_go
    }
    /// The same without taking the page from the main window. All pages of an
    /// ordinary window are there already.
    fn put_back(&mut self, p: Pane) {
        let main = &self.windows.list[0];
        let pane = main.pane;
        if main.panes.iter().any(|p| p.show == Show::Both) {
            return;
        }
        self.put_panel(0, p);
        let main = &mut self.windows.list[0];
        main.pane = pane.min(main.panes.len() - 1);
    }
    pub fn window_close_here(&mut self) -> Result<()> {
        ensure!(
            self.windows.focus > 0,
            "This is the main window. It closes with the program"
        );
        self.window_close(self.window_focus())
    }
    /// A window could not be drawn any more.
    pub fn window_lost(&mut self, id: u32) {
        if self.window_close(id).is_ok() {
            self.windows.note = Some("A window was lost. Its panels are in the main window".into());
        }
    }
    pub fn window_next(&mut self) -> Result<()> {
        let n = self.windows.list.len();
        ensure!(n > 1, "No other window is open");
        self.release()?;
        let w = (self.windows.focus + 1) % n;
        self.go_to(w, self.windows.list[w].pane);
        self.windows.raise = Some(self.windows.list[w].id);
        self.status = format!("Window {}   •   {}", w + 1, self.names(w).join(", "));
        Ok(())
    }
    /// Whether a page about controllers is on show anywhere.
    pub(super) fn controls_shown(&self, kind: control::pages::Kind) -> bool {
        let there = self.windows.others().any(|s| s.page.control == Some(kind));
        there || self.control.page.open == Some(kind)
    }
    /// The number of the window with the keys, from 0 for the main one.
    pub(super) fn window_at(&self) -> usize {
        self.windows.focus
    }
    /// Give the keys to a window, by its number. For a `page` they go to a pane
    /// there that shows pages, if there is one.
    pub(super) fn window_to(&mut self, w: usize, page: bool) -> Result<()> {
        ensure!(w < self.windows.list.len(), "This window is not open");
        let (here, mixing) = (self.windows.here(), self.layout.mixing());
        let win = &self.windows.list[w];
        let shows = |k: usize| {
            let p = &win.panes[k];
            let mixes = match (w, k) == here {
                true => mixing,
                false => p.own.layout.mixing(),
            };
            p.show != Show::Upper && !mixes
        };
        let p = match page && !shows(win.pane) {
            true => (0..win.panes.len()).find(|k| shows(*k)),
            false => None,
        };
        let to = (w, p.unwrap_or(win.pane));
        if to
            != (
                self.windows.focus,
                self.windows.list[self.windows.focus].pane,
            )
        {
            self.release()?;
            self.go_to(to.0, to.1);
        }
        Ok(())
    }
    pub(super) fn window_unplaced(&self) -> bool {
        self.windows.list[self.windows.focus].place.is_none()
    }
    pub fn window_full(&mut self) -> Result<()> {
        let win = &mut self.windows.list[self.windows.focus];
        let mut p = win.place.context("The window has no place yet")?;
        p.full = !p.full;
        win.go = Some(p);
        self.status = if p.full {
            "Full screen   •   The same key leaves it"
        } else {
            "Ordinary window"
        }
        .into();
        Ok(())
    }
    pub(super) fn windows_each(&mut self, f: impl FnMut(&mut Window)) {
        self.windows.list.iter_mut().for_each(f);
    }
    /// How every window shows notes.
    pub(super) fn looks_each(&mut self, mut f: impl FnMut(&mut notelook::NoteLook)) {
        let all = self.windows.list.iter_mut();
        all.for_each(|w| f(&mut w.shell.look));
    }
    pub(super) fn window_count(&self) -> usize {
        self.windows.list.len()
    }
    /// Where the window of a plug-in goes: on the display of the window that
    /// asked, unless it was somewhere that can still be seen.
    pub(super) fn window_corner(&self, kept: Option<(i32, i32)>) -> Option<(i32, i32)> {
        let screens = &self.windows.screens;
        let alone = screens.len() < 2 && self.windows.list.len() < 2;
        if alone || !self.display_positions() {
            return kept;
        }
        let seen = |s: &Screen, (x, y): (i32, i32)| {
            x >= s.x && y >= s.y && x < s.x + s.w as i32 - 40 && y < s.y + s.h as i32 - 40
        };
        let place = self.windows.list[self.windows.focus].place;
        let at = place.map(|p| (p.x + 60, p.y + 60));
        kept.filter(|k| screens.iter().any(|s| seen(s, *k))).or(at)
    }
}
fn piece_name(p: &Pane) -> &'static str {
    match (p.show, p.own.page.tab) {
        _ if p.own.layout.mixing() && p.own.layout.stems => "Stems",
        _ if p.own.layout.mixing() => "Mixer",
        (Show::Lower, Tab::Devices) => "Devices",
        (Show::Lower, Tab::Mixer) => p.own.page.inset(&p.own.layout).name().unwrap_or("Mixer"),
        (Show::Lower, Tab::Notes) => "Notes",
        (Show::Lower, Tab::Tools(n)) => {
            let usual = PAGES.get(n).copied().unwrap_or("The page");
            p.own.page.inset(&p.own.layout).name().unwrap_or(usual)
        }
        _ => "Arrangement",
    }
}

// ------------------------------------------------- to and from what is kept

impl Pane {
    fn mixer() -> Self {
        let mut p = Self::new(Show::Upper, layout::Kind::Mix, NOWHERE);
        p.own.layout.show_side(false);
        p.last = Some(Tab::Mixer);
        p
    }
    fn page(tab: Tab) -> Self {
        Self::new(Show::Lower, layout::Kind::Arrange, tab)
    }
    fn plan(&self) -> displays::Panel {
        displays::Panel {
            show: self.show,
            page: match (self.show, self.own.layout.mixing()) {
                (Show::Upper, _) | (_, true) => None,
                _ => {
                    let own = &self.own.page;
                    let at = &self.own.layout;
                    let usual = self.usual.filter(|_| own.passing(at));
                    let (tab, inset) = usual.unwrap_or((own.tab, own.inset(at)));
                    Some(displays::page_name(tab, inset))
                }
            },
            share: self.share,
            dock: self.own.dock[0],
            layout: self.own.layout.clone(),
            browser: self.own.browser.is_some(),
        }
    }
    fn planned(p: &displays::Panel) -> Self {
        let tab = p.page.as_deref().and_then(displays::page_of);
        let (tab, inset) = match p.show {
            Show::Upper => (NOWHERE, Inset::None),
            _ => tab.unwrap_or((Tab::Devices, Inset::None)),
        };
        let mut out = Self::new(p.show, p.layout.kind, tab);
        for k in inset.places() {
            out.own.page.open[*k] = true;
        }
        if let Inset::Control(kind) = inset {
            out.own.page.control = Some(kind);
        }
        if let Inset::Audio(face) = inset {
            out.own.page.audio = (face, 0);
        }
        if inset == Inset::Steps {
            out.own.page.note = Some(midi::notefx::Page::Pattern);
        }
        // Settings can be on top of it when it is kept again.
        out.usual = (p.show != Show::Upper).then_some((tab, inset));
        let works = p.browser && p.show != Show::Lower;
        out.own.browser = works.then_some(browser::Place::Panel);
        out.own.layout = p.layout.clone();
        out.own.layout.stems |= inset == Inset::Stems;
        out.own.dock[0] = p.dock;
        out.share = p.share;
        if p.show == Show::Upper && p.layout.mixing() {
            out.last = Some(Tab::Mixer);
        }
        out
    }
}
impl Studio {
    /// The windows as they are, to be kept.
    pub(super) fn windows_plan(&mut self) -> Vec<displays::Glass> {
        let seat = self.windows.seat;
        self.rise();
        let all = self.windows.list.iter();
        let all = all.map(|w| displays::Glass {
            place: w.place,
            pane: w.pane,
            piano: w.shell.piano,
            help: w.shell.help.as_ref().map(help::Panel::kept),
            sketch: Some(&w.shell.sketch)
                .filter(|s| **s != displays::Sketch::default())
                .cloned(),
            tools: Some(w.shell.tools).filter(|t| *t != displays::InHand::default()),
            pins: Some(&w.shell.pins.kept).filter(|p| **p != pins::Kept::default()).cloned(),
            look: Some(&w.shell.look)
                .filter(|l| **l != notelook::NoteLook::default())
                .cloned(),
            panels: w.panes.iter().map(Pane::plan).collect(),
        });
        let out = all.collect();
        if let Some((w, p)) = seat {
            self.sit(w, p);
        }
        out
    }
    /// Put up windows that were kept. Those that are there are used again. The
    /// browser and the help are where they were, or where the keys are if these
    /// windows are new.
    pub(super) fn windows_build(
        &mut self,
        mode: Mode,
        all: &[displays::Glass],
        room: usize,
        new: bool,
    ) {
        // The settings and the display system stay with whoever is choosing there.
        let choosing = self.prefs.page || self.prefs.display.open;
        let settings = choosing && self.tab == Tab::Tools(0) && !self.arrange.focus;
        let mut page = Page::default();
        if settings {
            self.trade_page(&mut page);
        }
        let zoom = self.arrange.zoom;
        let first = self.first;
        self.rise();
        let browser = new && self.windows.browses();
        let main = &mut self.windows.list[self.windows.focus];
        let entry = main.shell.entry.take();
        let mut comment = main.shell.comment.take();
        let mixing = main.shell.mixing.take();
        let form = main.shell.form.take();
        let mut board = main.shell.board.take();
        let mut bench = main.shell.bench.take();
        let sketch = main.shell.sketch.clone();
        let tools = main.shell.tools;
        let mut pins = Some(main.shell.pins.kept.clone());
        let look = main.shell.look.clone();
        let mut reads = main.shell.help.take().filter(|_| new);
        let scale = main.shell.scale;
        let others = self.windows.list.iter_mut();
        comment = others.fold(comment, |c, w| c.or(w.shell.comment.take()));
        let mut old: Vec<(u32, (f32, f32), Option<Place>)> = self
            .windows
            .list
            .drain(..)
            .map(|w| (w.id, w.size, w.place))
            .collect();
        old.reverse();
        for g in all.iter().take(room.max(1)) {
            let mut panes: Vec<Pane> = g.panels.iter().map(Pane::planned).collect();
            for p in &mut panes {
                (p.own.zoom, p.own.first) = (zoom, first);
            }
            let was = old.pop();
            let id = was.as_ref().map(|w| w.0);
            let id = id.unwrap_or_else(|| self.windows.fresh());
            let mut w = Window::new(id, panes);
            w.pane = g.pane.min(w.panes.len() - 1);
            w.shell.piano = g.piano;
            w.shell.scale = scale;
            w.shell.sketch = g.sketch.clone().unwrap_or_else(|| sketch.clone());
            w.shell.tools = g.tools.unwrap_or(tools);
            // The main window keeps its bar where these windows had none.
            let mine = pins.take().unwrap_or_default();
            w.shell.pins = pins::Bar::again(g.pins.as_ref().unwrap_or(&mine));
            w.shell.look = g.look.clone().unwrap_or_else(|| look.clone());
            w.shell.help = g.help.as_ref().map(help::Panel::again).or(reads.take());
            if let Some((_, size, place)) = &was {
                (w.size, w.place) = (*size, *place);
            }
            self.windows.list.push(w);
        }
        for (n, g) in all.iter().enumerate().take(room.max(1)) {
            let many = all.len().min(room.max(1)) > 1;
            let there = self.windows.list[n].place.is_some();
            let go = match g.place {
                Some(p) => Some(displays::fit(p, &self.windows.screens)),
                // A single window stays where it is.
                None if n == 0 && !many => None,
                None if n == 0 && there && self.windows.screens.len() < 2 => None,
                None => Some(self.place_for(n)),
            };
            let w = &mut self.windows.list[n];
            w.go = go;
            w.place = go.or(w.place);
        }
        self.windows.mode = mode;
        self.windows.focus = 0;
        self.windows.grab = None;
        self.windows.away = None;
        self.windows.latch = [false; 3];
        self.windows.under = None;
        if self.windows.list.len() > 1 {
            self.windows.raise = Some(self.windows.list[0].id);
        }
        self.windows.list[0].shell.entry = entry;
        self.windows.list[0].shell.comment = comment;
        self.windows.list[0].shell.mixing = mixing;
        self.windows.list[0].shell.board = board.take();
        self.windows.list[0].shell.bench = bench.take();
        self.windows.list[0].shell.form = form;
        // There is one browser, whatever a file says.
        let mut one = false;
        for p in self.windows.list.iter_mut().flat_map(|w| &mut w.panes) {
            let has = p.own.browser.is_some();
            p.own.browser = p.own.browser.take().filter(|_| !one);
            one |= has;
        }
        if browser && !one {
            self.browser_put(0);
        }
        // What finds no window comes to the main one.
        for g in all.iter().skip(room.max(1)) {
            for p in &g.panels {
                self.put_back(Pane::planned(p));
            }
        }
        self.settle_down();
        if settings {
            // As if the page was opened again, wherever that is now.
            if self.windows.pane().show == Show::Upper && mode == Mode::Normal {
                self.trade_page(&mut page);
                self.page_elsewhere();
            } else {
                self.trade_page(&mut page);
                self.arrange.focus = false;
            }
        }
        self.refresh_tools(self.desk.height);
        self.windows_settle();
    }
}

#[cfg(test)]
impl Studio {
    pub(super) fn window_seat(&self) -> (usize, usize) {
        self.windows.here()
    }
    pub(super) fn window_pane(&mut self, w: usize, p: usize) {
        self.go_to(w, p);
    }
    pub(super) fn window_rects(&self, w: usize) -> Vec<Rect> {
        self.windows.list[w].panes.iter().map(|p| p.rect).collect()
    }
    /// What can be pointed at in a window, in its own coordinates.
    pub(super) fn window_hits(&mut self, w: usize) -> Vec<Hit> {
        let seat = self.windows.here();
        let all = 0..self.windows.list[w].panes.len();
        let mut out: Vec<Hit> = all.flat_map(|p| self.pane_hits(w, p)).collect();
        out.extend(self.windows.list[w].over.iter().copied());
        self.sit(seat.0, seat.1);
        out
    }
}

#[path = "access/windows.rs"]
mod shown;
#[cfg(test)]
#[path = "windows_tests.rs"]
mod tests;
