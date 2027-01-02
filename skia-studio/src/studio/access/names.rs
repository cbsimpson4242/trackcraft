// SPDX-License-Identifier: GPL-3.0-or-later
//! What every spot on the screen that does something is called, what kind of
//! control it is and where it belongs. The match over the actions has no arm
//! for "everything else", so a new kind of control cannot be drawn without
//! somebody deciding here what is said about it.
use super::{
    say,
    tree::{Number, Role},
    *,
};
use crate::{
    audio::automation::{self as auto, Owner, Param},
    bridge::Spot,
};

/// A panel or list that things are in. The same key is the same place.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Room {
    pub key: String,
    pub role: Role,
    pub name: String,
}
pub(super) fn room(key: impl Into<String>, role: Role, name: impl Into<String>) -> Room {
    Room {
        key: key.into(),
        role,
        name: name.into(),
    }
}
/// What is known about a control.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Card {
    pub role: Role,
    pub name: String,
    pub value: String,
    pub number: Option<Number>,
    /// Switched on or off, for a switch.
    pub on: Option<bool>,
    /// The chosen one in a list or a row of tabs.
    pub chosen: bool,
    /// It holds things that can be hidden, and whether they are.
    pub folded: Option<bool>,
    /// It goes up and down in steps.
    pub steps: bool,
    /// Its row and column in a table, and how many of them that has.
    pub cell: Option<[usize; 2]>,
    pub grid: [usize; 2],
    pub rooms: Vec<Room>,
    /// What it is for, where the help has only a text about all of its kind.
    pub about: String,
}
impl Card {
    pub fn new(role: Role, name: impl Into<String>, rooms: Vec<Room>) -> Self {
        Self {
            role,
            name: name.into(),
            value: String::new(),
            number: None,
            on: None,
            chosen: false,
            about: String::new(),
            folded: None,
            steps: false,
            cell: None,
            grid: [0; 2],
            rooms,
        }
    }
    pub fn on(mut self, on: bool) -> Self {
        (self.on, self.role) = (Some(on), Role::Toggle);
        self
    }
    pub fn value(mut self, text: &str) -> Self {
        self.value = say::value(text);
        self
    }
    pub(super) fn chosen(mut self, yes: bool) -> Self {
        self.chosen = yes;
        self
    }
}

/// The master fader is silent from here down, in decibels.
pub(super) const QUIET: f64 = -60.;

/// What kind of control a tool page draws, from its value and from whether the
/// right button turns it back. A button does something, a switch is on or off,
/// a slider has a range, and the rest go through a few choices, which may be
/// off as well.
pub(super) fn sort(value: &str, lowers: bool, smooth: bool) -> Role {
    match value {
        "On" | "Off" if !smooth && !lowers => Role::Toggle,
        "" if !smooth && !lowers => Role::Button,
        _ if smooth => Role::Slider,
        _ if lowers => Role::Spin,
        _ => Role::Button,
    }
}

/// The same for rows of the inspector that have no topic of their own. The
/// others are told by the device, the ports or the plug-in that they show.
pub(super) fn field(f: inspector::Field) -> Option<&'static str> {
    use inspector::Field as F;
    Some(match f {
        F::Name | F::ClipName => "What it is called",
        F::Color | F::ClipColor => "Its color in all views",
        F::Channel => "Which MIDI channel the track listens to",
        F::Arm => "The track records when recording begins",
        F::Group => "A group of an older project",
        F::Volume => "Its level in the mix. At 0 decibels it plays as it is",
        F::Pan => "Its place between left and right",
        F::Mute | F::Silent | F::NoteMute => "Silences it",
        F::Solo => "Silences all that is not on solo",
        F::Height => "How much room its row takes",
        F::Bus => "Whether the tracks of this folder are mixed together first",
        F::Cue => "It is heard on the cue as well, for headphones",
        F::Side => "Which side of the crossfader it is on",
        F::Active | F::ClipActive | F::SlotActive => {
            "What is not active stays in the project, makes no sound and takes no computing"
        }
        F::Through => "Off, it comes in behind the devices, as a clip that was bounced with them does",
        F::Kind => "Whether it records notes, audio or both, each into a clip of its own",
        F::Comment => "A text of your own about it",
        F::Follow(_) => "What the launcher does when it has played",
        F::Desk(0) => "Goes from the tracks on side A to those on side B",
        F::Desk(1) => "Level of the cue",
        F::Desk(_) => "From the mix alone to the cue alone, where they share an output",
        F::Law => "How the two sides are mixed on the way",
        F::Pattern => "Choose what it plays among all patterns of the project",
        F::Equal => "Link it with the clips of its track that are equal note for note",
        F::Start => "Where it begins in the song",
        F::Length => "How long it is",
        F::Offset => "Where in its recording it begins",
        F::Gain => "Level of this clip alone",
        F::FadeIn => "How long it takes to come up at its beginning",
        F::FadeOut => "How long it takes to go down at its end",
        F::Stretch => "How it is stretched when the tempo is not its own",
        F::LoopOn => "In the launcher it plays over and over",
        F::LaunchAt => "The launcher waits for this place to start it",
        F::LaunchMode => {
            "Whether the launcher starts it, plays it while held, or stops it with a second press"
        }
        F::Pitch => "Which key it is",
        F::Velocity => "How hard it is played",
        F::At => "Where it begins",
        F::For => "How long it is held",
        F::Chance => "How often it plays",
        F::Repeats => "How many times it plays within its length",
        F::When => "In which rounds of the loop it plays",
        F::Stem => "What part of the music it is, for one file and one strip per type",
        F::Spread(..) => "Where these values lie. Raising it moves all of them together",
        F::Histograms => "Whether the values of what is selected are shown as histograms",
        F::Seed => "Another number lets chance fall differently",
        F::Remotes => "Its own pages of remote controls. Opening this shows them",
        F::Ear(_) => "What it listens to. Raising it lists the sources, and opening shows its page",
        F::Listener(_) => "This listens to the channel. Opening shows its page",
        F::Remote(_) => "One of its pages of remote controls. Raising it puts the knobs there",
        _ => return None,
    })
}
/// Faders and buttons that are there again for every track, strip and device
/// have no row of their own in the help, and its texts about all of them are
/// long to hear at every step.
pub(super) fn brief(a: Action) -> Option<&'static str> {
    use mixer::Part as M;
    Some(match a {
        Volume(_) | Strip(M::Volume(_)) => "Its level in the mix. At 0 decibels it plays as it is",
        Master | Strip(M::Master) => "Level of the whole mix",
        Pan(_) | Strip(M::Pan(_)) => "Its place between left and right",
        Mute(_) | Strip(M::Mute(_)) => "Silences it",
        Solo(_) | Strip(M::Solo(_)) => "Silences all that is not on solo",
        Strip(part) => match part {
            M::Arm(_) => "Empty slots of this track in the launcher record",
            M::Cue(_) => "It is heard on the cue as well, for headphones",
            M::Side(_) => "Which side of the crossfader it is on",
            M::Desk(0) => "Goes from the tracks on side A to those on side B",
            M::Desk(1) => "Level of the cue",
            M::Desk(_) => "From the mix alone to the cue alone, where they share an output",
            M::Law => "How the two sides are mixed on the way",
            M::Output(_) => "Where it plays to: the master, a bus or an output of the audio device",
            M::Group(_) => "A group of an older project",
            M::Send(..) => "How much of it goes there",
            M::Knob(..) => "A setting of the page of remote controls that this strip shows",
            M::Page(..) => "Which remote controls the strip shows",
            M::AddSend(_) => "Sends some of it to another bus",
            M::Insert(..) => "Opens this device",
            M::Power(..) => "Turns this device on or off",
            M::More(..) => "There is no room to show all of them at once",
            M::Loud => "Begins to measure the loudness of the mix again",
            M::Clip(_) => "The marks say that the level went over 0 decibels",
            M::Select(_) => "Chooses it, for the pages and the inspector",
            M::Fold(_) => "Hides or shows the strips in it",
            M::Device(_) => "Lists the others",
            M::Stems => "Shows one strip for each stem type, or for each track again",
            M::Auto(..) | M::View(_) => return None,
            _ => return None,
        },
        Grid(part) => match part {
            launch::Part::Play(..) => "Starts this clip, or stops the track if the slot is empty",
            launch::Part::Label(_) => "Chooses it, for the pages and the inspector",
            launch::Part::Arm(_) => "Its empty slots record",
            launch::Part::Turn(_) => "Shows other scenes",
            launch::Part::Stop(_) => "Stops the clip of this track",
            launch::Part::Back(_) => "The track plays the arrangement again",
            launch::Part::StopAll => "Stops the clips of all tracks",
            launch::Part::BackAll => "All tracks play the arrangement again",
            _ => return None,
        },
        Action::Arrange(arrange::Part::Takes(takes::Part::Arm(_))) => {
            "The track records when recording begins"
        }
        Action::Arrange(arrange::Part::Strand(strands::Part::Open(_))) => {
            "Shows or hides the automation lanes below it"
        }
        Action::Window(windows::Part::Panel) => "How this window is divided, and others to open",
        Action::Tempo(pace::Part::Speed | pace::Part::Signature) => "Of the song at the playhead",
        Action::Project(part) => match part {
            projects::Part::Tab(_) => "A project that is open",
            projects::Part::Close(_) => "Closes the project",
            projects::Part::New => "Opens a new project in a tab of its own",
            projects::Part::Recent => "A list to open one of them again",
        },
        Action::Device(device::Part::Power(_))
        | Action::Nest(nest::Part::Power(_))
        | ToggleFx(_) => "Turns this device on or off",
        Action::Device(device::Part::Open(_)) => "Shows all of its settings",
        Action::Device(device::Part::Scroll(_)) => "Shows other devices of the track",
        Action::Nest(nest::Part::Fold(_)) => "Hides or shows what is in it",
        _ => return None,
    })
}

impl Studio {
    /// Range, step and present value of a setting that can be automated, and
    /// whether it moves smoothly.
    pub(super) fn gauge(&self, owner: Owner, p: &Param) -> Option<(Number, bool)> {
        let s = &self.now.session;
        let scale = auto::info(s, owner, p)?.scale;
        let now = scale.plain(auto::read(s, owner, p)?);
        let (a, b) = (scale.plain(0.), scale.plain(1.));
        let (low, high) = (a.min(b), a.max(b));
        let steps = scale.steps();
        let n = Number {
            low,
            high,
            step: (high - low) / if steps == 0 { 100. } else { f64::from(steps) },
            now: now.clamp(low, high),
        };
        Some((n, steps == 0 || steps > 24))
    }
    /// A control that stands for a setting.
    fn gauged(&self, a: Action, mut c: Card) -> Card {
        if c.value.is_empty() {
            c.value = say::value(&self.value_of(a).unwrap_or_default());
        }
        let Some((owner, p)) = self.parameter(a) else {
            return c;
        };
        if let Some((n, smooth)) = self.gauge(owner, &p) {
            if c.on.is_none() {
                c.role = if smooth { Role::Slider } else { Role::Spin };
                c.steps = true;
            }
            c.number = Some(n);
        }
        c
    }
    /// The same on a strip, with how it stands to its curve.
    fn strip_gauge(&self, a: Action, c: Card) -> Card {
        let mut c = self.gauged(a, c);
        if let Some(told) = self.strip_told(a) {
            c.value = format!("{}, {told}", c.value);
        }
        c
    }
    /// The master fader, which has no curve.
    fn master_card(&self, name: &str, rooms: Vec<Room>) -> Card {
        let level = f64::from(self.now.session.master);
        let db = 20. * level.max(1e-5).log10();
        let mut c = Card::new(Role::Slider, name, rooms).value(&match level > 1e-4 {
            true => format!("{db:.1} dB"),
            false => "-inf dB".into(),
        });
        c.steps = true;
        c.number = Some(Number {
            low: QUIET,
            high: 20. * 1.5f64.log10(),
            step: 1.,
            now: db.max(QUIET),
        });
        c
    }
    /// The name an action has in the list of commands.
    fn titled(&self, a: Action) -> Option<String> {
        let i = commands::action_at(a)?;
        Some(commands::registry().list[i].name.to_string())
    }
    /// What a control is called, for the list of what it can be.
    pub(in crate::studio) fn title_of(&self, a: Action) -> Option<String> {
        self.card(&self.view(), a).map(|c| c.name)
    }
    pub(super) fn page_title(&self) -> String {
        if self.start_shown() {
            return "Start page".into();
        }
        if self.stock_shown() {
            return "Page of templates".into();
        }
        if let Some(sheet) = self.sheet() {
            return sheet.name().into();
        }
        match self.tab {
            Tab::Devices => "Devices page".into(),
            Tab::Mixer => "Mixer".into(),
            Tab::Notes if self.events_shown() => "Audio events".into(),
            Tab::Notes if self.wave_clip().is_some() => "Audio clip editor".into(),
            Tab::Notes => "Piano roll".into(),
            Tab::Tools(n) => format!("{} page", PAGES.get(n).unwrap_or(&"Tool")),
        }
    }
    pub(super) fn page_room(&self) -> Room {
        let title = self.page_title();
        if title == "Mixer" {
            return room("mixer", Role::Panel, title);
        }
        room(format!("page: {title}"), Role::Panel, title)
    }
    pub(super) fn browser_room(&self) -> Room {
        match self.browser_over() {
            true => room("browser", Role::Dialog, "Browser"),
            false => room("browser", Role::Panel, "Browser"),
        }
    }
    pub(super) fn group(&self, name: &str) -> Vec<Room> {
        let group = room(format!("page {name}"), Role::Panel, name);
        vec![self.page_room(), group]
    }
    pub(super) fn track_name(&self, i: usize) -> String {
        let t = self.now.session.tracks.get(i);
        t.map_or(String::new(), |t| t.lane.name.clone())
    }
    /// The same where a row or strip of its own goes by it, so that two tracks of
    /// one name can be told apart.
    pub(super) fn track_title(&self, i: usize) -> String {
        let all = &self.now.session.tracks;
        let name = self.track_name(i);
        match all.iter().filter(|t| t.lane.name == name).nth(1) {
            Some(_) => format!("{name}, track {}", i + 1),
            None => name,
        }
    }
    fn strip_of(&self, i: usize) -> Option<usize> {
        let mut all = self.mixer.strips.iter();
        let n = all.position(|s| s.lane == mixer::Lane::Track(i))?;
        // Behind a stem type that is closed it is on no strip.
        self.mixer.place(n).map(|_| n)
    }
    pub(super) fn strip_room(&self, n: usize) -> Vec<Room> {
        let name = match self.mixer.strips.get(n) {
            Some(s) => match s.lane {
                mixer::Lane::Track(i) => self.track_title(i),
                mixer::Lane::Folder(..) => format!("{}, folder", s.name),
                mixer::Lane::Bus(_) => format!("{}, bus", s.name),
                mixer::Lane::Stem(_) => format!("{}, stem type", s.name),
                mixer::Lane::Layer(i, _) => {
                    format!("{}, layer of {}", s.name, self.track_name(i))
                }
                mixer::Lane::Pad(i, ..) => format!("{}, pad of {}", s.name, self.track_name(i)),
            },
            None => "Master".into(),
        };
        vec![
            room("mixer", Role::Panel, "Mixer"),
            room(format!("strip {n}"), Role::Panel, name),
        ]
    }
    /// Where the fader and the buttons of a track are: on its strip, or beside
    /// its name.
    fn track_room(&self, i: usize) -> Vec<Room> {
        let mixer = self.layout.mixing() || self.tab == Tab::Mixer;
        if let (true, Some(n)) = (mixer, self.strip_of(i)) {
            return self.strip_room(n);
        }
        self.row_room(i)
    }
    /// Its row in the arrangement.
    pub(super) fn row_room(&self, i: usize) -> Vec<Room> {
        let item = room(format!("track {i}"), Role::ListItem, self.track_name(i));
        vec![room("tracks", Role::List, "Tracks"), item]
    }

    /// What is said about a spot, or nothing for a field that only holds other
    /// things. What is in those is told by `things.rs`.
    pub(super) fn card(&self, v: &View<'_>, a: Action) -> Option<Card> {
        let bar = || vec![room("bar", Role::Panel, "Transport")];
        let page = || vec![self.page_room()];
        let plain = |name: &str| Card::new(Role::Button, name, bar());
        let titled = |rooms: Vec<Room>| {
            let name = self.titled(a)?;
            Some(Card::new(Role::Button, name, rooms))
        };
        let spoken = || say::name(&crate::workspace::said(v, a));
        Some(match a {
            Action::Command(i) | Action::Step(i) => {
                self.command_card(i as usize)?
            }
            Play => plain("Play").on(self.play.is_some()),
            Stop => plain("Stop"),
            Loop => plain("Loop").on(self.looping),
            Record => plain("Record").on(v.recording),
            Snap => plain("Snap").on(self.snap),
            Save | Export | Undo | Redo | ZoomIn | ZoomOut | Fit | Split | Duplicate | Delete => {
                return titled(bar())
            }
            Action::New => plain("New project"),
            Browse => plain("Open files"),
            ScrollUp => plain("Earlier tracks"),
            ScrollDown => plain("Later tracks"),
            Previous => plain("Earlier in time"),
            Next => plain("Later in time"),
            Focus(d) => plain(if d < 0 {
                "Control before"
            } else {
                "Next control"
            }),
            Activate(d) => plain(if d < 0 { "Lower" } else { "Use or raise" }),
            Tab(tab) => {
                let name = match tab {
                    Tab::Devices => "Devices",
                    Tab::Mixer => "Mixer",
                    Tab::Notes => "Notes",
                    Tab::Tools(n) => PAGES.get(n)?,
                };
                let here = match tab {
                    Tab::Mixer => self.layout.mixing(),
                    _ => tab == self.tab && !self.layout.mixing(),
                };
                let rooms = vec![room("pages", Role::Tabs, "Pages")];
                Card::new(Role::Tab, name, rooms).chosen(here)
            }
            Action::Project(part) => self.project_card(part)?,
            Action::Pins(part) => {
                let rooms = vec![room("pins", Role::Panel, "Pinned commands")];
                let name = match part {
                    pins::Part::Button(i) => {
                        let c = &commands::registry().list[usize::from(i)];
                        let why = self.command_blocked(i.into());
                        let why = why.map_or(String::new(), |w| format!("not now, {w}"));
                        say::list([&*c.name, &why])
                    }
                    pins::Part::Add => "Pin a command".into(),
                    pins::Part::More(true) => "Buttons after these".into(),
                    pins::Part::More(false) => "Buttons before these".into(),
                    pins::Part::Ground => return None,
                };
                Card::new(Role::Button, name, rooms)
            }

            Select(i) => {
                let mut rooms = self.track_room(i);
                if self.layout.mixing() {
                    return Some(Card::new(Role::Button, "Select this track", rooms));
                }
                rooms.truncate(1);
                Card::new(Role::ListItem, self.track_name(i), rooms)
            }
            Mute(i) => {
                let on = self.now.session.tracks.get(i)?.lane.mute;
                Card::new(Role::Toggle, "Mute", self.track_room(i)).on(on)
            }
            Solo(i) => {
                let on = self.now.session.tracks.get(i)?.lane.solo;
                Card::new(Role::Toggle, "Solo", self.track_room(i)).on(on)
            }
            Volume(i) => self.strip_gauge(a, Card::new(Role::Slider, "Volume", self.track_room(i))),
            Pan(i) => self.strip_gauge(a, Card::new(Role::Slider, "Pan", self.track_room(i))),
            Master => self.master_card("Master volume", bar()),
            Strip(part) => self.strip_card(v, a, part)?,

            ToggleFx(i) | Amount(i) | Feedback(i) | Mix(i) => {
                let lane = &self.now.session.tracks.get(self.now.track)?.lane;
                let d = lane.chain.get(i)?;
                let mut rooms = page();
                let name = crate::workspace::fx_name(d.fx);
                rooms.push(room(format!("device {i}"), Role::Panel, name));
                let label = match a {
                    ToggleFx(_) => {
                        return Some(Card::new(Role::Toggle, "Power", rooms).on(d.enabled))
                    }
                    Amount(_) => {
                        let long = self.name_of(a).unwrap_or_default();
                        long.rsplit(" • ").next().unwrap_or("Amount").to_string()
                    }
                    Feedback(_) => "Feedback".into(),
                    _ => "Mix".into(),
                };
                self.gauged(a, Card::new(Role::Slider, label, rooms))
            }
            Tool(i) => self.tool_card(i)?,
            Inspect(part) => match part {
                inspector::Part::Row(n) => self.field_card(n)?,
                inspector::Part::Dial(k, dial) => self.dial_card(k, dial)?,
                inspector::Part::Fold => plain("Inspector").on(self.layout.side_open()),
                inspector::Part::Panel | inspector::Part::Edge => return None,
            },
            Grid(part) => self.grid_card(v, a, part)?,
            Device(part) => {
                let name = |i: usize| {
                    let s = self.viewer.module(i);
                    s.map(|s| s.module.kind.name().to_string())
                };
                match part {
                    device::Part::Handle(i) => {
                        let mut c = Card::new(Role::Slider, spoken(), self.group("Graph"));
                        if let Some((owner, p)) = self.device_param(part) {
                            let info = auto::info(&self.now.session, owner, &p)?;
                            c.name = format!("Point {}, {}", i + 1, info.name);
                            c = self.gauged(a, c);
                        }
                        c
                    }
                    device::Part::Open(i) => {
                        let name = format!("Open {}", name(i)?);
                        Card::new(Role::Button, name, self.group("Devices"))
                    }
                    device::Part::Power(i) => {
                        let on = self.viewer.module(i)?.module.on;
                        let name = format!("{} power", name(i)?);
                        Card::new(Role::Toggle, name, self.group("Devices")).on(on)
                    }
                    device::Part::Scroll(_) => {
                        Card::new(Role::Button, spoken(), self.group("Devices"))
                    }
                    device::Part::Plot | device::Part::Row => return None,
                }
            }
            Action::Patch(part) => match part {
                patch::Part::Setting(k) => {
                    let p = self.patch_shown()?;
                    let name = *patch::SETTINGS.get(k)?;
                    let text = patch::setting(p, k, self.now.session.chosen);
                    let mut c =
                        Card::new(sort(&text, true, false), name, self.group("Patch settings"))
                            .value(&text);
                    c.steps = true;
                    if c.role == Role::Toggle {
                        c.on = Some(text == "On");
                    }
                    c
                }
                patch::Part::Macro(k) => {
                    let p = self.patch_shown()?;
                    let n = patch::macros(p).nth(k)?;
                    let (name, rooms) = (n.title().to_string(), self.group("Macro knobs"));
                    match n.kind {
                        crate::audio::modular::Kind::Macro => {
                            let mut c =
                                Card::new(Role::Slider, name, rooms).value(&patch::knob_text(n, 0));
                            c.steps = true;
                            self.gauged(a, c)
                        }
                        _ => Card::new(Role::Toggle, name, rooms).on(patch::lit(&self.patch, p, n)),
                    }
                }
                patch::Part::Do(_) => return titled(self.group("Patch")),
                patch::Part::Canvas | patch::Part::Popup => return None,
            },
            Sway(part) => self.sway_card_of(v, a, part)?,
            Action::Nest(part) => self.nest_card(a, part)?,
            Auto(part) => self.curve_card(v, a, part)?,
            Action::Cell(i) => {
                let s = self.inst()?;
                use InstrumentPage::{Mixer, PadStretch, Pads};
                let pads = matches!(s.page, Pads | Mixer | PadStretch);
                let (list, at) = match pads {
                    true => (room("pads", Role::List, "Pads"), s.pad),
                    false => (room("zones", Role::List, "Zones"), s.zone),
                };
                let name = spoken();
                Card::new(Role::ListItem, name, vec![self.page_room(), list]).chosen(i == at)
            }
            Action::Sampler(part) => match part {
                sampler::Part::Strip(pad, fader) => {
                    let s = self.inst()?;
                    let name = s.patch.pad_name(pad as usize);
                    let name = name.unwrap_or(format!("Pad {}", pad + 1));
                    let mut rooms = page();
                    rooms.push(room(format!("pad {pad}"), Role::Panel, name));
                    let label = match fader {
                        sampler::Fader::Name => "Hear this pad",
                        sampler::Fader::Level => "Level",
                        sampler::Fader::Pan => "Pan",
                        sampler::Fader::Mute => "Mute",
                        sampler::Fader::Solo => "Solo",
                    };
                    self.gauged(a, Card::new(Role::Button, label, rooms))
                }
                // The values of the chosen slice are controls of the page.
                sampler::Part::Cut(_)
                | sampler::Part::Worth(..)
                | sampler::Part::Map
                | sampler::Part::Zone(_)
                | sampler::Part::Edge(..)
                | sampler::Part::Root(_)
                | sampler::Part::Keys
                | sampler::Part::Wave
                | sampler::Part::Mark(_)
                | sampler::Part::Whole => return None,
            },
            Roll(part) => match part {
                roll::Part::Do(k) => self.roll_card(a, k)?,
                roll::Part::Tools(n) => {
                    let name = roll::tools::desk::PAGES.get(n as usize)?;
                    let rooms = vec![
                        self.page_room(),
                        room("note tools", Role::Tabs, "Note tools"),
                    ];
                    let here = self.midi.roll.tools.page == n as usize;
                    Card::new(Role::Tab, *name, rooms).chosen(here)
                }
                roll::Part::RowMute(_) => Card::new(Role::Button, spoken(), self.group("Rows")),
                roll::Part::Grid
                | roll::Part::Velocity
                | roll::Part::Release
                | roll::Part::Feel
                | roll::Part::Keys
                | roll::Part::Ruler
                | roll::Part::TimeBar
                | roll::Part::PitchBar
                | roll::Part::Keyboard
                | roll::Part::Panel => return None,
            },
            Wave(part) => match part {
                clip::Part::Knob(_) | clip::Part::Do(_) => self.wave_card(v, a, part)?,
                clip::Part::Ruler
                | clip::Part::Markers
                | clip::Part::Brace
                | clip::Part::Wave
                | clip::Part::Bar
                | clip::Part::Keyboard => return None,
            },
            Action::Event(part) => match part {
                events::Part::Knob(_) => {
                    let text = spoken();
                    let name = text.split(':').next().unwrap_or_default();
                    Card::new(Role::Button, name, self.group("Events"))
                }
                events::Part::Do(_) => return titled(self.group("Events")),
                events::Part::Clip(..)
                | events::Part::Area
                | events::Part::Ruler
                | events::Part::Marks
                | events::Part::Bar
                | events::Part::Keyboard => return None,
            },
            Action::Arrange(part) => self.arrange_card(v, a, part)?,
            Action::Tempo(part) => match part {
                pace::Part::Speed => {
                    let s = &self.now.session;
                    let bpm = s.section(self.cursor).bpm.f64();
                    let mut c = Card::new(Role::Button, "Tempo", bar());
                    c.value = say::value(&format!("{bpm:.2} BPM"));
                    c = self.gauged(a, c);
                    c.value = say::value(&format!("{bpm:.2} BPM"));
                    c
                }
                pace::Part::Signature => {
                    let s = self.now.session.section(self.cursor);
                    let name = format!("{}/{}", s.meter, s.under);
                    Card::new(Role::Button, format!("Meter {name}"), bar())
                }
                pace::Part::Meter(k) => {
                    let (at, name) = self.tempo_lane().meters.get(k as usize)?;
                    let at = say::frame(&self.now.session, *at);
                    let rooms = vec![room("tempo", Role::Panel, "Tempo lane")];
                    Card::new(Role::Button, format!("Meter {name} at {at}"), rooms)
                }
                pace::Part::Head => {
                    let rooms = vec![room("tempo", Role::Panel, "Tempo lane")];
                    Card::new(Role::Button, "Tempo", rooms)
                }
                pace::Part::Graph | pace::Part::Strip => return None,
            },
            Action::Window(part) => match part {
                windows::Part::Panel => {
                    let rooms = vec![room("pane", Role::Panel, "Place of this panel")];
                    Card::new(Role::Button, "Panels and windows", rooms)
                }
                windows::Part::Pane(_) => Card::new(Role::Button, spoken(), bar()),
                windows::Part::Key(k) => {
                    let name = windows::PADS.get(k as usize)?.0;
                    let rooms = vec![room("touch", Role::Panel, "Touch keys")];
                    Card::new(Role::Button, name, rooms)
                }
                windows::Part::Latch(k) => {
                    let name = ["Right click", "Shift", "Control"].get(k as usize)?;
                    let rooms = vec![room("touch", Role::Panel, "Touch keys")];
                    let on = *self.latched().get(k as usize)?;
                    Card::new(Role::Toggle, *name, rooms).on(on)
                }
                windows::Part::Page(k) => {
                    let pages = self.touch_pages();
                    let (name, here) = pages.get(k as usize)?;
                    let rooms = vec![room("pages", Role::Tabs, "Pages")];
                    Card::new(Role::Tab, *name, rooms).chosen(*here)
                }
                windows::Part::Divider(_) => return None,
            },
            Action::Piano(part) => {
                let rooms = vec![room("piano", Role::Panel, "Piano keys")];
                match part {
                    piano::Part::Letters => {
                        Card::new(Role::Toggle, "Letters play notes", rooms).on(self.playing.on)
                    }
                    piano::Part::Latch => {
                        Card::new(Role::Toggle, "Latch", rooms).on(self.playing.latch)
                    }
                    piano::Part::Low(_)
                    | piano::Part::Wide(_)
                    | piano::Part::Octave(_)
                    | piano::Part::Loud(_)
                    | piano::Part::Close => Card::new(Role::Button, spoken(), rooms),
                    piano::Part::Keys => return None,
                }
            }
            Action::Help(part) => {
                use help::Key::{Leave, Step};
                let manual = self.desk.help.manual.is_some();
                let rooms = vec![match part {
                    help::Part::Do(Step(_) | Leave) => room("tour", Role::Panel, "Tour"),
                    _ if manual => room("manual", Role::Dialog, "Manual"),
                    _ => room("help", Role::Panel, "Help"),
                }];
                match part {
                    help::Part::Do(k) => Card::new(Role::Button, help_key(k)?, rooms),
                    // The article, its links and the list are told as a whole.
                    help::Part::Link(_)
                    | help::Part::Row(_)
                    | help::Part::Panel
                    | help::Part::Shade
                    | help::Part::Edge
                    | help::Part::Card => return None,
                }
            }
            // Told from what they are about, with their lists.
            Overlay(
                Spot::Backdrop
                | Spot::Panel
                | Spot::Field
                | Spot::Row(_)
                | Spot::Pin(_)
                | Spot::Category(_)
                | Spot::Shelf
                | Spot::Button(_)
                | Spot::Choice(_),
            ) => return None,
            Action::Curves(part) => match part {
                curves::Part::Do(k) => {
                    let mut all = commands::registry().list.iter();
                    let own = all.find(|c| matches!(c.run, commands::Run::Board(b) if b == k));
                    let name = own.map_or_else(spoken, |c| c.name.to_string());
                    Card::new(Role::Button, name, vec![room("board", Role::Dialog, "")])
                }
                curves::Part::Back
                | curves::Part::Panel
                | curves::Part::Canvas
                | curves::Part::Row(_) => return None,
            },
            Action::Tables(part) => match part {
                tables::Part::Do(k) => {
                    let mut all = commands::registry().list.iter();
                    let own = all.find(|c| matches!(c.run, commands::Run::Bench(b) if b == k));
                    let name = own.map_or_else(spoken, |c| c.name.to_string());
                    Card::new(Role::Button, name, vec![room("bench", Role::Dialog, "")])
                }
                _ => return None,
            },
            Action::Rows(part) => self.steps_card(part)?,
            Action::Hand(part) => self.hand_card(part, &spoken())?,
            Action::Touch(part) => self.touch_card(part)?,
            Action::Carried(part) => self.carried_card(v, part)?,
            Action::Start(part) => self.start_card(part, self.titled(a))?,
            Action::Stock(part) => self.stock_card(part, self.titled(a))?,
            Action::Library(part) => match part {
                browser::Part::Look(n) => {
                    let found = self.browser.found.as_ref()?;
                    let item = found.item(self.browser.top + n as usize)?;
                    let name = format!("Look inside {}", item.about.name);
                    Card::new(Role::Button, name, vec![self.browser_room()])
                }
                browser::Part::Do(_) => {
                    let (name, rooms) = (spoken(), vec![self.browser_room()]);
                    let name = self.titled(a).unwrap_or(name);
                    Card::new(Role::Button, name, rooms)
                }
                browser::Part::Backdrop
                | browser::Part::Panel
                | browser::Part::Field
                | browser::Part::Column(_)
                | browser::Part::Value(..)
                | browser::Part::Row(_)
                | browser::Part::Star(_)
                | browser::Part::Bar
                | browser::Part::Input(_)
                | browser::Part::Turn(..) => return None,
            },
            // Fields with things in them, and handles of those. The things are
            // told by themselves, and their handles have keys.
            Curve | Resize | Seek | Clip(..) | Left(..) | Right(..) | FadeIn(..) | FadeOut(..) => {
                return None
            }
        })
    }
    fn roll_card(&self, a: Action, k: roll::Key) -> Option<Card> {
        use roll::{tools::desk, Key as K};
        let r = &self.midi.roll;
        let name = self.titled(a);
        let own = |name: &str| Card::new(Role::Button, name, self.group("Note editing"));
        let value = |name: &str, text: &str| {
            let mut c = own(name).value(text);
            (c.role, c.steps) = (Role::Spin, true);
            c
        };
        Some(match k {
            K::Desk(act, way) => {
                let Some(item) = desk::item_of(act, way) else {
                    return Some(own(&name?));
                };
                let c = Card::new(Role::Button, item.label, self.group("Note tools"));
                match item.look {
                    desk::Look::Do => c,
                    desk::Look::Switch => c.on(r.desk_value(act) == "On"),
                    desk::Look::Value => {
                        let mut c = c.value(&r.desk_value(act));
                        (c.role, c.steps) = (Role::Spin, true);
                        c
                    }
                }
            }
            K::Tool => value("Tool", if r.select { "Select" } else { "Draw" }),
            K::Grid(_) => {
                let grid = midi::GRIDS.iter().find(|g| g.0 == r.grid);
                value("Note grid", grid.map_or("", |g| g.1))
            }
            K::Audition => own("Preview").on(r.audition),
            K::Help => own("List of keys").on(r.help),
            _ => own(&name?),
        })
    }
    fn wave_card(&self, v: &View<'_>, a: Action, part: clip::Part) -> Option<Card> {
        use clip::{Key as K, Part as P};
        let c = self.wave_clip()?;
        let w = self.wave.settled(c).ok()?;
        let rows = crate::workspace::audio::rows(v, c, &w);
        let row = rows.into_iter().find(|r| r.0 == part);
        let Some((_, label, value, on)) = row else {
            return Some(Card::new(Role::Button, self.titled(a)?, self.group("Clip")));
        };
        let own = Card::new(Role::Button, label, self.group("Clip"));
        Some(match part {
            P::Knob(_) => {
                let mut c = own.value(&value);
                (c.role, c.steps) = (Role::Spin, true);
                self.gauged(a, c)
            }
            P::Do(K::Lane(_) | K::Mode(_) | K::Option(_) | K::Grid(_)) => {
                let mut c = own.value(&value);
                (c.role, c.steps) = (Role::Spin, true);
                c
            }
            P::Do(K::Loop | K::Reverse | K::Follow) => own.on(on),
            _ => own,
        })
    }
    fn project_card(&self, part: projects::Part) -> Option<Card> {
        let rooms = vec![room("projects", Role::Tabs, "Open projects")];
        let tabs = self.tabs();
        Some(match part {
            projects::Part::Tab(i) => {
                let t = tabs.get(i)?;
                let unsaved = if t.dirty { ", not saved" } else { "" };
                Card::new(Role::Tab, format!("{}{unsaved}", t.title), rooms).chosen(t.shown)
            }
            projects::Part::Close(i) => {
                let name = format!("Close {}", tabs.get(i)?.title);
                Card::new(
                    Role::Button,
                    name,
                    vec![room("bar", Role::Panel, "Transport")],
                )
            }
            projects::Part::New => Card::new(
                Role::Button,
                "New project",
                vec![room("bar", Role::Panel, "Transport")],
            ),
            projects::Part::Recent => Card::new(
                Role::Button,
                "Projects that were open lately",
                vec![room("bar", Role::Panel, "Transport")],
            ),
        })
    }
    /// A control of a tool page.
    pub(super) fn tool_card(&self, i: usize) -> Option<Card> {
        let t = self.panel.tools.get(i)?;
        let sheet = self.sheet();
        let known = sheet.and_then(|s| controls::find(s, t.group, &t.label));
        let lowers = known.is_some_and(|c| c.lowers());
        let gauge = self.parameter(Tool(i));
        let gauge = gauge.and_then(|(o, p)| self.gauge(o, &p));
        let smooth = gauge.as_ref().is_some_and(|g| g.1);
        // Two steps are a switch, if they are called on and off.
        let two = |g: &(Number, bool)| g.0.step == g.0.high - g.0.low;
        let back = known.is_some_and(|c| c.turns());
        let turns = gauge.as_ref().map_or(back, |g| !two(g));
        let mut c = Card::new(
            sort(&t.value, turns, smooth),
            t.label.clone(),
            self.group(t.group),
        );
        match c.role {
            Role::Toggle => c.on = Some(t.value == "On"),
            // What a button says about itself is a part of its name.
            Role::Button if t.value.contains(char::is_alphanumeric) => {
                // "+ / Detail" is a picture and a word.
                let value = t.value.trim_start_matches(|c: char| "+−/ ".contains(c));
                c.name = format!("{}: {}", t.label, say::value(value));
            }
            Role::Button => {}
            _ => c.value = say::value(&t.value),
        }
        if matches!(t.label.as_str(), "-" | "—") {
            // Keeps its place among the settings of a device that has fewer.
            let group = self.panel.tools[..i].iter().filter(|x| x.group == t.group);
            c.name = format!("No setting in place {}", group.count() + 1);
        }
        c.steps = matches!(c.role, Role::Slider | Role::Spin) || lowers;
        c.number = gauge.map(|g| g.0);
        Some(c)
    }
    /// A row of the inspector, by its place in the whole list.
    pub(super) fn field_card(&self, at: usize) -> Option<Card> {
        let r = self.inspector.rows.get(at)?;
        let rooms = vec![
            room("side", Role::Panel, "Inspector"),
            room(format!("side {}", r.section), Role::Panel, r.section),
        ];
        let a = Inspect(inspector::Part::Row(at));
        let text = match r.mixed {
            true => "Several values",
            false => r.value.as_str(),
        };
        use inspector::Field;
        if matches!(r.field, Field::Name | Field::ClipName | Field::Comment) {
            return Some(Card::new(Role::Button, &*r.label, rooms).value(text));
        }
        let role = if r.switch() { Role::Toggle } else { Role::Spin };
        // Two of a kind are told apart by their place. What is inside of another
        // one is only drawn further in.
        let label = r.label.trim();
        let like = |k: &usize| {
            let o = &self.inspector.rows[*k];
            *k != at && o.section == r.section && o.label.trim() == label
        };
        let name = match (0..self.inspector.rows.len()).any(|k| like(&k)) {
            true => format!("{label}, number {}", (0..at).filter(like).count() + 1),
            false => label.to_string(),
        };
        let mut c = Card::new(role, name, rooms).value(text);
        c.steps = true;
        if r.switch() {
            c.on = Some(text == "On");
            return Some(c);
        }
        Some(self.gauged(a, c))
    }
    fn strip_card(&self, v: &View<'_>, a: Action, part: mixer::Part) -> Option<Card> {
        use mixer::Part as M;
        let strips = &self.mixer.strips;
        let own = |n: u16| Some((strips.get(n as usize)?, self.strip_room(n as usize)));
        let master = || self.strip_room(strips.len());
        let said = || say::name(&crate::workspace::said(v, a));
        Some(match part {
            M::Select(n) => Card::new(Role::Button, "Select this strip", own(n)?.1),
            M::Volume(n) => self.strip_gauge(a, Card::new(Role::Slider, "Volume", own(n)?.1)),
            M::Pan(n) => self.strip_gauge(a, Card::new(Role::Slider, "Pan", own(n)?.1)),
            M::Mute(n) => {
                let (s, r) = own(n)?;
                Card::new(Role::Toggle, "Mute", r).on(s.mute)
            }
            M::Solo(n) => {
                let (s, r) = own(n)?;
                Card::new(Role::Toggle, "Solo", r).on(s.solo)
            }
            M::Arm(n) => {
                let (s, r) = own(n)?;
                let on = match s.lane {
                    mixer::Lane::Track(i) => self.live.armed(i),
                    _ => false,
                };
                Card::new(Role::Toggle, "Arm", r).on(on)
            }
            M::Cue(n) => {
                let (s, r) = own(n)?;
                Card::new(Role::Toggle, "Cue", r).on(s.cue)
            }
            M::Side(n) => {
                let (s, r) = own(n)?;
                let mut c = Card::new(Role::Spin, "Crossfader side", r);
                c.value = s.side.map_or("Both", |s| s.name()).into();
                c.steps = true;
                c
            }
            M::Desk(k) => {
                let name = ["Crossfader", "Cue level", "Cue mix"].get(k as usize)?;
                self.gauged(a, Card::new(Role::Slider, *name, master()))
            }
            M::Law => {
                let mut c = Card::new(Role::Spin, "Crossfader curve", master());
                c.value = self.now.session.routing.master.law.name().into();
                c.steps = true;
                c
            }
            M::Output(n) => {
                let (s, r) = own(n)?;
                let mut c = Card::new(Role::Spin, "Output", r).value(&s.output);
                c.steps = true;
                c
            }
            M::Group(n) => {
                let (s, r) = own(n)?;
                let mut c = Card::new(Role::Spin, "Older group", r).value(&s.group);
                c.steps = true;
                c
            }
            M::Send(n, k) => {
                let (s, r) = own(n)?;
                let (_, name, _, early) = s.sends.get(k as usize)?;
                let early = if *early { ", before the fader" } else { "" };
                self.strip_gauge(
                    a,
                    Card::new(Role::Slider, format!("Send to {name}{early}"), r),
                )
            }
            M::Knob(n, k) => {
                let (s, r) = own(n)?;
                let knob = self.strip_knob(s.lane, k.into())?;
                self.strip_gauge(a, Card::new(Role::Slider, knob.name, r))
            }
            M::Page(n, leaf) => {
                use strips::knobs::Leaf as L;
                let (s, r) = own(n)?;
                let h = self.knobs_head(s.lane)?;
                match leaf {
                    L::Back => Card::new(Role::Button, "Previous page of remote controls", r),
                    L::On => Card::new(Role::Button, "Next page of remote controls", r),
                    L::Name => {
                        let name = format!("Remote controls: {}, {}", h.of, h.name);
                        let mut c = Card::new(Role::Spin, name, r);
                        c.value = format!("{} of {}", h.at + 1, h.count);
                        c.steps = true;
                        c
                    }
                    L::Rest(k) => {
                        let name = format!("Show the remote controls from {} on", k + 1);
                        Card::new(Role::Button, name, r)
                    }
                }
            }
            M::AddSend(n) => Card::new(Role::Button, "Add a send", own(n)?.1),
            M::Insert(n, k) => {
                let (s, r) = own(n)?;
                let i = s.inserts.get(k as usize)?;
                let state = match (i.off, i.on) {
                    (true, _) => ", deactivated",
                    (_, false) => ", off",
                    _ => "",
                };
                let place = say::count(s.inserts.len(), "insert");
                let key = match i.key.as_str() {
                    "" => String::new(),
                    key => format!(", listens to {key}"),
                };
                let name = format!("{}{state}{key}, {} of {place}", i.name, k + 1);
                let mut c = Card::new(Role::Button, name, r);
                // What its picture is about, if that is a number.
                let which = i.pic.and_then(|p| self.strip_device(n.into(), p));
                let seen = which.and_then(|w| self.mixer.pool.find(w));
                let told = |s: &&device::pool::Seen| {
                    i.on && device::pool::reports(s.shown.module.kind).is_some()
                };
                if let Some(s) = seen.filter(told) {
                    c.value = format!("{:.1} decibels turned down", s.cut());
                }
                c
            }
            M::Power(n, k) => {
                let (s, r) = own(n)?;
                let i = s.inserts.get(k as usize)?;
                Card::new(Role::Toggle, format!("{} power", i.name), r).on(i.on)
            }
            M::More(n, sends, k) => {
                let (s, r) = own(n)?;
                let all = match sends {
                    true => say::count(s.sends.len(), "send"),
                    false => say::count(s.inserts.len(), "insert"),
                };
                Card::new(Role::Button, format!("Show those from {} on, of {all}", k + 1), r)
            }
            M::Fold(n) => {
                let (s, r) = own(n)?;
                let what = match s.lane {
                    mixer::Lane::Stem(_) => "Strips of this stem type",
                    mixer::Lane::Folder(..) => "Fold this folder",
                    _ => "Layers or pads of this instrument",
                };
                let mut c = Card::new(Role::Button, what, r);
                c.folded = s.folded;
                c
            }
            M::Clip(n) => Card::new(
                Role::Button,
                "Clear the clip marks",
                self.strip_room(n as usize),
            ),
            M::Loud => Card::new(Role::Button, "Measure loudness again", master()),
            M::Device(_) => Card::new(Role::Button, said(), master()),
            M::Master => self.master_card("Volume", master()),
            M::Stems => {
                Card::new(Role::Toggle, "One strip for each stem type", master())
                    .on(self.mixer.stems.on)
            }
            M::Auto(n, piece) => {
                let room = own(n)?.1;
                let owner = self.strip_owner(n as usize)?;
                let mode = self.strand_own_mode(owner);
                match piece {
                    strips::Piece::Mode => {
                        let mut c = Card::new(Role::Spin, "Write mode", room);
                        c.value = if mode == 0 { "Off" } else { envelope::MODES[mode] }.into();
                        c.steps = true;
                        c
                    }
                    strips::Piece::Read => {
                        let on = !self.now.session.shelf(owner).deaf;
                        Card::new(Role::Toggle, "Follow automation", room).on(on)
                    }
                    strips::Piece::Back => {
                        Card::new(Role::Button, "Hand back to automation", room)
                    }
                }
            }
            M::View(part) => {
                use strips::View as W;
                let rooms = vec![room("mixer", Role::Panel, "Mixer")];
                let list = self.strips_list();
                if let Some((_, name, on)) = list.into_iter().find(|x| x.0 == part) {
                    return Some(Card::new(Role::Toggle, name, rooms).on(on));
                }
                match part {
                    W::Menu => {
                        let mut c = Card::new(Role::Button, "What the mixer shows", rooms);
                        c.folded = Some(!self.mixer.own.menu);
                        c
                    }
                    W::Row(of) => {
                        let on = of.is(&self.mixer.own.row.0);
                        let name = format!("Lanes: {}", of.name());
                        Card::new(Role::Toggle, name, rooms).on(on)
                    }
                    _ => return None,
                }
            }
            M::Bar => return None,
        })
    }
    fn grid_card(&self, v: &View<'_>, a: Action, part: launch::Part) -> Option<Card> {
        use launch::{groups::Row as Line, Part as G};
        let said = || say::name(&crate::workspace::said(v, a));
        let head = |i: usize| {
            let name = format!("{}, launcher", self.track_title(i));
            vec![
                self.page_room(),
                room(format!("column {i}"), Role::Panel, name),
            ]
        };
        Some(match part {
            G::Cell(i, j) => {
                if self.sweep_at(i, j).is_some() {
                    return self.rail_card(v, part);
                }
                let own = self.slot_name(i, j);
                let text = match self.now.session.tracks.get(i)?.lane.slot(j) {
                    Some(c) => {
                        let kind = super::things::holds(&self.now.session.tracks[i].lane, c);
                        say::list([&*format!("Scene {}", j + 1), &own, kind])
                    }
                    None => format!("Scene {}, empty", j + 1),
                };
                let state = match self.live.state(i, j) {
                    launch::Now::Idle => String::new(),
                    now => format!("{now:?}").to_lowercase(),
                };
                let here = (self.now.track, self.live.slot) == (i, j) && !self.live.head;
                let name = say::list([text.as_str(), state.as_str()]);
                let mut card = self.in_grid(name, Some(Line::Track(i)), Some(j));
                card.about = self.live.read_out(i, j).unwrap_or_default();
                card.chosen(here)
            }
            G::Play(i, j) => {
                let name = format!("Launch scene {} here", j + 1);
                Card::new(Role::Button, name, head(i))
            }
            G::Scene(j) => {
                let own = self.now.session.scene(j).name;
                let text = format!("Scene {}", j + 1);
                let name = say::list([text.as_str(), &own]);
                let here = self.live.whole() && self.live.slot == j;
                let mut card = self.in_grid(name, None, Some(j));
                let all = launch::groups::numbers(&self.now.session, None);
                card.about = self.live.read_first(all, j).unwrap_or_default();
                card.chosen(here)
            }
            G::Label(i) => {
                let here = self.now.track == i && !self.live.head;
                self.in_grid(self.track_title(i), Some(Line::Track(i)), None).chosen(here)
            }
            G::Arm(i) => Card::new(Role::Toggle, "Arm", head(i)).on(self.live.armed(i)),
            G::Stop(i) => Card::new(Role::Button, "Stop the clip", head(i)),
            G::Back(i) => Card::new(Role::Button, "Back to the arrangement", head(i)),
            G::Chip(k) => {
                let c = self.live.chips.get(k)?;
                let mut card = Card::new(
                    sort(&c.value, true, false),
                    c.label,
                    self.group("Slot settings"),
                )
                .value(&c.value);
                if card.role == Role::Toggle {
                    card.on = Some(c.value == "On");
                }
                card.steps = true;
                // It says its name and its value first.
                let all = crate::workspace::said(v, a);
                let own = all.strip_prefix(&format!("{}: {}. ", c.label, c.value));
                card.about = own.unwrap_or_default().into();
                card
            }
            G::Turn(d) => {
                let name = if d < 0 { "Earlier scenes" } else { "Later scenes" };
                Card::new(Role::Button, name, self.group("Launcher"))
            }
            G::StopAll | G::BackAll | G::AddScene | G::More(_) | G::Help => {
                Card::new(Role::Button, said(), self.group("Launcher"))
            }
            G::Group(..) | G::GroupLabel(_) | G::GroupFold(_) | G::GroupStop(_) | G::GroupBack(_) => {
                self.group_card(v, part)?
            }
            G::Rail(..) | G::RailLabel(_) | G::RailStop(_) | G::RailBack(_) => {
                self.rail_card(v, part)?
            }
            G::Comp(part) => {
                let (takes::Part::Take(i, j, k) | takes::Part::Alone(i, j, k) | takes::Part::Mark(i, j, k)) = part
                else {
                    return None;
                };
                let t = self.now.session.tracks.get(i)?.lane.slot(j)?.takes.as_ref()?;
                let list = room(format!("slot takes {i} {j}"), Role::List, "Takes of the slot");
                match part {
                    takes::Part::Mark(..) => {
                        mark_card(t, k, vec![self.page_room(), beside(t, k)?])?
                    }
                    takes::Part::Alone(..) => {
                        let on = self.live.lanes.alone == Some((i, j, k));
                        let name = format!("Hear take {} alone", k + 1);
                        Card::new(Role::Toggle, name, vec![self.page_room(), beside(t, k)?]).on(on)
                    }
                    _ => {
                        let l = &self.live.lanes;
                        let name = things::take_name(l, t, k);
                        let rooms = vec![self.page_room(), list];
                        Card::new(Role::ListItem, name, rooms).chosen(l.focus && l.take == k)
                    }
                }
            }
            G::Area | G::Lanes | G::Across | G::Down => return None,
        })
    }
    fn sway_card_of(&self, v: &View<'_>, a: Action, part: modulation::Part) -> Option<Card> {
        use modulation::Part as S;
        let said = say::name(&crate::workspace::said(v, a));
        let row = || {
            let name = format!("Modulators of {}", self.sway_name());
            vec![self.page_room(), room("modulators", Role::List, name)]
        };
        let line = |id: u16| self.sway_lines().into_iter().find(|l| l.id == id);
        let route = |id: u16| {
            let name = line(id).map(|l| l.name).unwrap_or_default();
            let mut rooms = self.group("Routes");
            rooms.push(room(format!("route {id}"), Role::Panel, name));
            rooms
        };
        let strip = |name: String| Card::new(Role::Button, name, self.group("Modulators"));
        Some(match part {
            S::Chip(id) => {
                let c = self.sway_chips().into_iter().find(|c| c.id == id)?;
                let off = if c.on { "" } else { ", off" };
                Card::new(Role::ListItem, format!("{}{off}", c.title), row()).chosen(c.chosen)
            }
            S::Handle(id) => {
                let c = self.sway_chips().into_iter().find(|c| c.id == id)?;
                strip(format!("Assign {}", c.title)).on(c.assigning)
            }
            S::Home | S::Scroll(_) | S::Add | S::Kind | S::Open => strip(said),
            S::Line(id) => Card::new(Role::Button, "Choose this route", route(id)),
            S::Amount(id) => self.gauged(a, Card::new(Role::Slider, "Amount", route(id))),
            S::Switch(id) => Card::new(Role::Toggle, "On or off", route(id)).on(line(id)?.on),
            S::Drop(id) => Card::new(Role::Button, "Remove this route", route(id)),
            S::Card(..) => {
                let name = self.name_of(a).map(|n| say::line(&n)).unwrap_or(said);
                self.gauged(a, Card::new(Role::Slider, name, self.group("Settings")))
            }
            // Drawn values. The rows of the page have keys for them.
            S::Picture | S::Cell(..) => return None,
        })
    }
    fn nest_card(&self, a: Action, part: nest::Part) -> Option<Card> {
        use nest::{page::Knob, tree::Item, Part as N};
        let list = || vec![self.page_room(), room("devices", Role::Tree, "Devices")];
        let row = |i: usize| {
            let r = self.tree().into_iter().nth(i)?;
            let item = room(format!("device row {i}"), Role::TreeItem, r.name.clone());
            let mut rooms = list();
            rooms.push(item);
            Some((r, rooms))
        };
        Some(match part {
            N::Row(i) => {
                let rows = self.tree();
                let r = rows.get(i)?;
                let state = match (r.off || r.rests, r.on) {
                    (true, _) => "deactivated",
                    (_, false) => "off",
                    _ => "",
                };
                let deep = match r.depth {
                    0 => String::new(),
                    n => format!("level {}", n + 1),
                };
                let name = say::list([r.name.as_str(), &r.note, state, &deep]);
                let mut c = Card::new(Role::TreeItem, name, list());
                c.folded = r.folded;
                c.chosen(self.tree_at(&rows) == i)
            }
            N::Fold(i) => {
                let (r, rooms) = row(i)?;
                let mut c = Card::new(Role::Button, "Fold", rooms);
                c.folded = r.folded;
                c
            }
            N::Power(i) => {
                let (r, rooms) = row(i)?;
                Card::new(Role::Toggle, "Power", rooms).on(r.on)
            }
            N::Do(b) => Card::new(Role::Button, b.name(), self.group("Device list")),
            N::PadAdd => Card::new(Role::Button, "Add to this pad", self.group("Pad")),
            N::Strip(i, k) => {
                let s = self.strips().into_iter().nth(i)?;
                let mut rooms = self.group("Layers");
                rooms.push(room(format!("layer {i}"), Role::Panel, s.name.clone()));
                match k {
                    Knob::Name => Card::new(Role::Button, "Choose this layer", rooms),
                    Knob::Level => self.gauged(a, Card::new(Role::Slider, "Level", rooms)),
                    Knob::Pan => self.gauged(a, Card::new(Role::Slider, "Pan", rooms)),
                    Knob::Mute => {
                        let on = s.mute.as_ref().is_some_and(|p| self.nest_value(p) >= 0.5);
                        Card::new(Role::Toggle, "Mute", rooms).on(on)
                    }
                    Knob::Solo => Card::new(Role::Toggle, "Solo", rooms).on(s.soloed),
                }
            }
            N::Card(i) => {
                let plan = self.plan();
                let r = plan.rows.get(i)?;
                let name = match r.item {
                    Item::Cell(_) if plan.lead && i == 0 => format!("Out of {}", r.name),
                    Item::Cell(_) => format!("Devices of {}", r.name),
                    Item::Chain(..) | Item::Insert(_) => format!("Choose {}", r.name),
                    _ => format!("Open {}", r.name),
                };
                let state = match (r.off || r.rests, r.on) {
                    (true, _) => "deactivated",
                    (_, false) => "off",
                    _ => "",
                };
                let chosen = self.card_at(&plan) == Some(i);
                let name = say::list([name.as_str(), state]);
                Card::new(Role::Button, name, self.group("Devices")).chosen(chosen)
            }
            N::Tool(i, t) => {
                let r = self.plan().rows.into_iter().nth(i)?;
                let rooms = self.group("Devices");
                use nest::cards::Tool as T;
                match t {
                    T::Power => {
                        let name = format!("{} power", r.name);
                        Card::new(Role::Toggle, name, rooms).on(r.on)
                    }
                    T::Fold => {
                        let mut c = Card::new(Role::Button, format!("Fold {}", r.name), rooms);
                        c.folded = Some(r.folded.unwrap_or(self.slim(&r)));
                        c
                    }
                    _ => Card::new(Role::Button, format!("{} {}", t.name(), r.name), rooms),
                }
            }
            N::Gap(i) => {
                let plan = self.plan();
                let g = plan.gaps.get(i)?;
                let name = format!("Add {}", self.seat_name(&g.seat));
                let mut c = Card::new(Role::Button, name, self.group("Devices"));
                c.about = match &g.why {
                    Some(why) => why.clone(),
                    None => g.takes(),
                };
                c
            }
            N::List | N::Pad => return None,
        })
    }
    fn curve_card(&self, v: &View<'_>, a: Action, part: envelope::Part) -> Option<Card> {
        use envelope::{Control as C, Part as P};
        let p = self.curve_page();
        let said = || say::name(&crate::workspace::said(v, a));
        Some(match part {
            P::Do(c) => {
                let row = controls::row_of(a);
                let name = row.map_or("Automation", |r| r.label);
                let text = match c {
                    C::Owner => p.owner.clone(),
                    C::Lanes => p.name.clone(),
                    C::Shape => p.shape.clone(),
                    C::Bend => p.bend.clone(),
                    C::Value => p.value.clone(),
                    C::Mode => envelope::MODES[p.mode].to_string(),
                    C::Learn => p.learn.clone(),
                    C::Kind => p.kind.map_or(String::new(), |k| k.name().into()),
                    C::Range => p.random.clone(),
                    C::Add | C::Remove | C::Scale | C::Flatten | C::Dice | C::Graph => String::new(),
                };
                let lowers = row.is_some_and(|r| r.turns());
                let rooms = self.group("Automation curve");
                let mut card = Card::new(sort(&text, lowers, false), name, rooms).value(&text);
                card.steps = lowers;
                card
            }
            P::Lane(i) => {
                let r = p.rows.get(i)?;
                let list = room("curve list", Role::List, "Automation curves");
                let name = say::line(&r.name);
                Card::new(Role::ListItem, name, vec![self.page_room(), list]).chosen(p.lane == i)
            }
            P::Pick(i) => {
                let c = p.chooser.as_ref()?;
                let r = c.items.get(i)?;
                let list = room("curve choice", Role::List, "Settings to automate");
                let name = say::list([r.group.as_str(), &r.name, &say::value(&r.value)]);
                Card::new(Role::ListItem, name, vec![self.page_room(), list]).chosen(c.at == i)
            }
            P::Turn(_) | P::Focused => Card::new(Role::Button, said(), self.group("Settings")),
        })
    }
    fn arrange_card(&self, v: &View<'_>, a: Action, part: arrange::Part) -> Option<Card> {
        use arrange::Part as A;
        let said = || say::name(&crate::workspace::said(v, a));
        let s = &self.now.session;
        let ruler = || vec![room("ruler", Role::Panel, "Ruler")];
        Some(match part {
            A::Flag(i) => {
                let f = s.cues.get(i)?;
                let list = room("markers", Role::List, "Markers");
                let name = format!("{}, {}", f.name, say::frame(s, f.frame));
                Card::new(Role::ListItem, name, vec![list])
                    .chosen(self.arrange.flag == Some(f.frame))
            }
            A::KeyMark(_) => Card::new(Role::Button, "Key of the project", ruler()),
            A::Folder(i) => {
                let row = self.arrange.rows.get(i)?;
                let session::folders::Row::Folder(k) = row.row else {
                    return None;
                };
                let f = s.folders.get(k)?;
                let rooms = vec![room("tracks", Role::List, "Tracks")];
                let mut c = Card::new(Role::ListItem, format!("{}, folder", f.name), rooms);
                c.folded = Some(f.folded);
                c.chosen(self.arrange.folder == Some(f.id))
            }
            A::Clear => Card::new(Role::Button, said(), ruler()),
            A::Takes(p) => match p {
                takes::Part::Open(i, _) => Card::new(Role::Button, "Takes", self.row_room(i)),
                takes::Part::Arm(i) => {
                    Card::new(Role::Toggle, "Arm", self.row_room(i)).on(self.live.armed(i))
                }
                takes::Part::Take(i, j, k) => {
                    let clip = s.tracks.get(i)?.lane.clips.get(j)?;
                    let t = clip.takes.as_ref()?.takes.get(k)?;
                    let list = room(format!("takes {i} {j}"), Role::List, "Takes");
                    let here = self.arrange.lanes_of.focus && self.arrange.lanes_of.take == k;
                    Card::new(Role::ListItem, t.name.clone(), vec![list]).chosen(here)
                }
                takes::Part::Mark(i, j, k) => {
                    let t = s.tracks.get(i)?.lane.clips.get(j)?.takes.as_ref()?;
                    mark_card(t, k, vec![beside(t, k)?])?
                }
                takes::Part::Alone(i, j, k) => {
                    let t = s.tracks.get(i)?.lane.clips.get(j)?.takes.as_ref()?;
                    let on = self.arrange.lanes_of.alone == Some((i, j, k));
                    let name = format!("Hear take {} alone", k + 1);
                    Card::new(Role::Toggle, name, vec![beside(t, k)?]).on(on)
                }
            },
            A::Strand(p) => self.strand_card(p, said())?,
            A::Block(row, n) => self.block_card(row, n)?,
            A::Field | A::Time | A::Edge(_) | A::Flags | A::Height(_) | A::Fold(_) => return None,
        })
    }
    fn strand_card(&self, part: strands::Part, said: String) -> Option<Card> {
        use strands::Part as P;
        let l = &self.arrange.strands;
        let of = |o: Owner| {
            let name = format!("Automation lanes of {}", self.strand_owner(o));
            vec![room(format!("lanes {o:?}"), Role::Panel, name)]
        };
        let lane = |n: u16| {
            let p = &l.seen.get(n as usize)?.place;
            let (group, name) = self.strand_name(p.owner, &p.param);
            let mut rooms = of(p.owner);
            let key = format!("lane {:?} {:?}", p.owner, p.param);
            let name = format!("{group}, {name}, automation lane");
            rooms.push(room(key, Role::Panel, name));
            Some(rooms)
        };
        let own = |name: &str, rooms: Vec<Room>| Card::new(Role::Button, name, rooms);
        Some(match part {
            P::Open(o) => own("Automation lanes", of(o)),
            P::Add(o) => own("Find a setting", of(o)),
            P::Reads(o) => own("Follow the automation curves", of(o)),
            P::Mode(o) => own("Write mode", of(o)),
            P::Back(o) => own("Hand back to the automation curves", of(o)),
            P::Fold(n) => own("Fold this lane", lane(n)?),
            P::Shut(n) => own("Remove this lane", lane(n)?),
            P::Power(n) => own("Switch this automation curve", lane(n)?),
            P::Device(n) => own("Open what this belongs to", lane(n)?),
            P::Name(n) => own("Give this lane the keys", lane(n)?),
            P::Kind(n) => own("Kind of curve", lane(n)?),
            P::Into(n) => own("Let the control write into this curve", lane(n)?),
            P::Blocks(n) => own("Automation clips", lane(n)?),
            P::Rule(n) => {
                let p = &l.seen.get(n as usize)?.place;
                let rule = self.strand_rule_name(p.owner, &p.param).0;
                own(&format!("When clips move: {rule}"), lane(n)?)
            }
            P::Tool(t) => {
                let rooms = vec![room("lane tools", Role::Panel, "Lane tools")];
                own(t.name(), rooms).on(self.strand_hand_tool() == t)
            }
            P::Do(_) | P::Turn(_) | P::Used | P::Last | P::Every => {
                own(&said, vec![room("lane tools", Role::Panel, "Lane tools")])
            }
            // The list of settings is told as a whole.
            P::Pick(_) | P::List => return None,
            P::Bar(_) | P::Edge(_) | P::Graph(_) => return None,
        })
    }
}

/// Names of the buttons of the help. What only keys do has none.
fn help_key(k: help::Key) -> Option<&'static str> {
    use help::Key as K;
    Some(match k {
        K::Back => "Back",
        K::Forward => "Forward",
        K::Close => "Close",
        K::Pin => "Keep open",
        K::Side => "Other side",
        K::Show => "Show the control",
        K::Keys(true) => "Key reference",
        K::Keys(false) => "Contents",
        K::Here => "Only keys of this page",
        K::Step(d) if d < 0 => "Back one step",
        K::Step(_) => "Next step",
        K::Leave => "End the tour",
        K::Wipe | K::Erase => "Clear the search",
        K::Follow => "Follow the link",
        K::Wider(_) => "Change the width",
        K::Link(_)
        | K::Scroll(_)
        | K::Leaf(_)
        | K::Top
        | K::End
        | K::Move(_)
        | K::First
        | K::Last
        | K::Fold(_) => return None,
    })
}

/// Where the marks and the key of a take are, so that its lane is one item of
/// the list and not three.
fn beside(t: &session::takes::Takes, k: usize) -> Option<Room> {
    let name = format!("Controls of {}", t.takes.get(k)?.name);
    Some(room(format!("take head {k}"), Role::Panel, name))
}
/// The marks of a take, as a value that goes up and down.
fn mark_card(t: &session::takes::Takes, k: usize, rooms: Vec<Room>) -> Option<Card> {
    let take = t.takes.get(k)?;
    let text = looper::rounds::marks_text(take.mark);
    let mut c = Card::new(Role::Spin, format!("Marks of {}", take.name), rooms);
    c = c.value(&text);
    c.steps = true;
    Some(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_control_is_told_by_what_it_does() {
        for (value, lowers, smooth, role) in [
            ("", false, false, Role::Button),
            ("On", false, false, Role::Toggle),
            ("Off", false, false, Role::Toggle),
            // One choice of a few.
            ("Off", true, false, Role::Spin),
            ("1.20 kHz", true, true, Role::Slider),
            ("Saw", true, false, Role::Spin),
            ("", true, false, Role::Spin),
            ("3 files", false, false, Role::Button),
        ] {
            assert_eq!(sort(value, lowers, smooth), role, "{value:?} {lowers}");
        }
    }
}
